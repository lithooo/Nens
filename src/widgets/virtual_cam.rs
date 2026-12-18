#![allow(dead_code)]
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_READ,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_core::{PCSTR, PCWSTR};

use crate::logger;

pub const DEFAULT_VIRTUAL_CAM_PORT: u16 = 47822;

#[derive(Debug, Clone)]
pub struct VirtualCamStatus {
    pub running: bool,
    pub port: u16,
    pub mjpeg_url: String,
    pub preview_url: String,
    pub clients: usize,
    pub frames_pushed: u64,
    pub fps: f32,
    pub has_mf_vcam_api: bool,
    pub detected_vcam_bridge: Option<String>,
}

struct FrameSlot {
    seq: u64,
    jpeg: Vec<u8>,
    window_start: Instant,
    window_frames: u32,
    fps: f32,
}

impl Default for FrameSlot {
    fn default() -> Self {
        Self {
            seq: 0,
            jpeg: Vec::new(),
            window_start: Instant::now(),
            window_frames: 0,
            fps: 0.0,
        }
    }
}

pub struct FrameHub {
    slot: Mutex<FrameSlot>,
    cv: Condvar,
    clients: AtomicUsize,
    frames_pushed: AtomicU64,
}

impl FrameHub {
    pub fn new() -> Self {
        Self {
            slot: Mutex::new(FrameSlot::default()),
            cv: Condvar::new(),
            clients: AtomicUsize::new(0),
            frames_pushed: AtomicU64::new(0),
        }
    }

    pub fn push_jpeg(&self, jpeg: &[u8]) {
        if jpeg.is_empty() {
            return;
        }
        if let Ok(mut g) = self.slot.lock() {
            g.seq = g.seq.wrapping_add(1);
            g.jpeg.clear();
            g.jpeg.extend_from_slice(jpeg);
            g.window_frames += 1;
            let elapsed = g.window_start.elapsed().as_secs_f32();
            if elapsed >= 1.0 {
                g.fps = (g.window_frames as f32) / elapsed.max(0.001);
                g.window_frames = 0;
                g.window_start = Instant::now();
            }
            self.frames_pushed.store(g.seq, Ordering::Relaxed);
            self.cv.notify_all();
        }
    }

    pub fn snapshot(&self) -> (u64, Vec<u8>, f32) {
        if let Ok(g) = self.slot.lock() {
            (g.seq, g.jpeg.clone(), g.fps)
        } else {
            (0, Vec::new(), 0.0)
        }
    }

    pub fn snapshot_fps(&self) -> f32 {
        self.slot.lock().map(|g| g.fps).unwrap_or(0.0)
    }
}

static GLOBAL_HUB: OnceLock<Arc<FrameHub>> = OnceLock::new();

fn global_hub() -> Arc<FrameHub> {
    GLOBAL_HUB.get_or_init(|| Arc::new(FrameHub::new())).clone()
}

struct BridgeRuntime {
    stop: Arc<AtomicBool>,
    port: u16,
    thread: Option<std::thread::JoinHandle<()>>,
}

static BRIDGE_RT: OnceLock<Mutex<Option<BridgeRuntime>>> = OnceLock::new();
static ACTIVE_PORT: AtomicU16 = AtomicU16::new(DEFAULT_VIRTUAL_CAM_PORT);
static BRIDGE_RUNNING: AtomicBool = AtomicBool::new(false);
static CACHED_CAPS: OnceLock<(bool, Option<String>)> = OnceLock::new();

pub fn probe_virtual_cam_capabilities() -> (bool, Option<String>) {
    CACHED_CAPS
        .get_or_init(|| unsafe {
            let mf_name: Vec<u16> = "mf.dll\0".encode_utf16().collect();
            let has_mf = match LoadLibraryW(PCWSTR(mf_name.as_ptr())) {
                Ok(hmod) => {
                    let ok = GetProcAddress(hmod, PCSTR(c"MFCreateVirtualCamera".as_ptr() as *const u8)).is_some();
                    let _ = FreeLibrary(hmod);
                    ok
                }
                Err(_) => false,
            };
            let bridge = detect_directshow_virtual_cam_name();
            (has_mf, bridge)
        })
        .clone()
}

unsafe fn detect_directshow_virtual_cam_name() -> Option<String> {
    let subkey: Vec<u16> = "SOFTWARE\\Classes\\CLSID\\{860BB310-5D01-11D0-BD3B-00A0C911CE86}\\Instance\0"
        .encode_utf16()
        .collect();
    let mut root = HKEY::default();
    if RegOpenKeyExW(
        HKEY_LOCAL_MACHINE,
        PCWSTR(subkey.as_ptr()),
        Some(0),
        KEY_READ,
        &mut root,
    )
    .is_err()
    {
        return None;
    }
    struct KeyGuard(HKEY);
    impl Drop for KeyGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
    let _rg = KeyGuard(root);

    let mut preferred: Option<String> = None;
    let mut idx = 0u32;
    loop {
        let mut name_buf = [0u16; 256];
        let mut name_len = name_buf.len() as u32;
        let res = RegEnumKeyExW(
            root,
            idx,
            Some(windows_core::PWSTR(name_buf.as_mut_ptr())),
            &mut name_len,
            None,
            None,
            None,
            None,
        );
        idx += 1;
        if res.is_err() {
            break;
        }
        let clsid_str = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let mut item_key = HKEY::default();
        let sub: Vec<u16> = clsid_str.encode_utf16().chain(std::iter::once(0)).collect();
        if RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut item_key).is_ok() {
            let mut val_buf = [0u8; 512];
            let mut val_len = val_buf.len() as u32;
            let fn_w: Vec<u16> = "FriendlyName\0".encode_utf16().collect();
            if RegQueryValueExW(
                item_key,
                PCWSTR(fn_w.as_ptr()),
                None,
                None,
                Some(val_buf.as_mut_ptr()),
                Some(&mut val_len),
            )
            .is_ok()
            {
                let u16s: Vec<u16> = val_buf[..(val_len as usize).min(val_buf.len())]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|&v| v != 0)
                    .collect();
                let friendly = String::from_utf16_lossy(&u16s).trim().to_string();
                let low = friendly.to_ascii_lowercase();
                if low.contains("obs") || low.contains("nens") || low.contains("virtual") {
                    let _ = RegCloseKey(item_key);
                    preferred = Some(friendly);
                    break;
                }
            }
            let _ = RegCloseKey(item_key);
        }
    }
    preferred
}

pub fn push_phone_webcam_frame(jpeg: &[u8]) {
    global_hub().push_jpeg(jpeg);
}

pub fn sync_virtual_cam_bridge(enabled: bool, port: u16) {
    let port = if port < 1024 { DEFAULT_VIRTUAL_CAM_PORT } else { port };
    let lock = BRIDGE_RT.get_or_init(|| Mutex::new(None));
    let Ok(mut g) = lock.lock() else {
        return;
    };

    if !enabled {
        if let Some(mut rt) = g.take() {
            rt.stop.store(true, Ordering::Relaxed);
            let _ = TcpStream::connect(format!("127.0.0.1:{}", rt.port));
            if let Some(j) = rt.thread.take() {
                let _ = j.join();
            }
        }
        BRIDGE_RUNNING.store(false, Ordering::Relaxed);
        ACTIVE_PORT.store(port, Ordering::Relaxed);
        return;
    }

    if let Some(ref rt) = *g {
        if rt.port == port && BRIDGE_RUNNING.load(Ordering::Relaxed) {
            return;
        }
    }
    if let Some(mut rt) = g.take() {
        rt.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(format!("127.0.0.1:{}", rt.port));
        if let Some(j) = rt.thread.take() {
            let _ = j.join();
        }
    }

    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            logger::warn(&format!("[virtual-cam] bind 127.0.0.1:{port} failed: {e}"));
            BRIDGE_RUNNING.store(false, Ordering::Relaxed);
            return;
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop);
    let hub = global_hub();
    ACTIVE_PORT.store(port, Ordering::Relaxed);
    BRIDGE_RUNNING.store(true, Ordering::Relaxed);

    let handle = std::thread::Builder::new()
        .name("NensVirtualCamBridge".into())
        .spawn(move || {
            run_bridge_loop(listener, port, stop_c, hub);
            BRIDGE_RUNNING.store(false, Ordering::Relaxed);
        })
        .ok();

    logger::info(&format!(
        "[virtual-cam] MJPEG Virtual Camera Bridge running at http://127.0.0.1:{port}/nens-webcam.mjpeg"
    ));

    *g = Some(BridgeRuntime {
        stop,
        port,
        thread: handle,
    });
}

pub fn current_virtual_cam_status() -> VirtualCamStatus {
    let hub = global_hub();
    let fps = hub.snapshot_fps();
    let port = ACTIVE_PORT.load(Ordering::Relaxed);
    let (has_mf, detected) = probe_virtual_cam_capabilities();
    VirtualCamStatus {
        running: BRIDGE_RUNNING.load(Ordering::Relaxed),
        port,
        mjpeg_url: format!("http://127.0.0.1:{port}/nens-webcam.mjpeg"),
        preview_url: format!("http://127.0.0.1:{port}/"),
        clients: hub.clients.load(Ordering::Relaxed),
        frames_pushed: hub.frames_pushed.load(Ordering::Relaxed),
        fps,
        has_mf_vcam_api: has_mf,
        detected_vcam_bridge: detected,
    }
}

pub fn open_virtual_cam_preview() {
    let url = current_virtual_cam_status().preview_url;
    let url_w: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            None,
            PCWSTR(url_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

fn run_bridge_loop(
    listener: TcpListener,
    port: u16,
    stop: Arc<AtomicBool>,
    hub: Arc<FrameHub>,
) {
    let _ = listener.set_nonblocking(true);
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let h = Arc::clone(&hub);
                let s = Arc::clone(&stop);
                std::thread::Builder::new()
                    .name("NensVirtualCamClient".into())
                    .spawn(move || handle_bridge_client(stream, port, s, h))
                    .ok();
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn handle_bridge_client(
    mut stream: TcpStream,
    port: u16,
    stop: Arc<AtomicBool>,
    hub: Arc<FrameHub>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));
    let _ = stream.set_nodelay(true);

    let mut req_buf = [0u8; 2048];
    let n = match stream.read(&mut req_buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };
    let req_str = String::from_utf8_lossy(&req_buf[..n]);
    let first_line = req_str.lines().next().unwrap_or("");
    let path = first_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/");

    match path {
        "/nens-webcam.mjpeg" | "/stream" => {
            struct ClientGuard(Arc<FrameHub>);
            impl Drop for ClientGuard {
                fn drop(&mut self) {
                    self.0.clients.fetch_sub(1, Ordering::Relaxed);
                }
            }
            hub.clients.fetch_add(1, Ordering::Relaxed);
            let _cg = ClientGuard(Arc::clone(&hub));

            let hdr = "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=nenscam\r\nCache-Control: no-store, no-cache\r\nPragma: no-cache\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n";
            if stream.write_all(hdr.as_bytes()).is_err() || stream.flush().is_err() {
                return;
            }

            let mut last_seq = 0u64;
            while !stop.load(Ordering::Relaxed) {
                let jpeg_opt: Option<Vec<u8>> = {
                    let Ok(mut g) = hub.slot.lock() else {
                        break;
                    };
                    if g.seq == last_seq {
                        let (guard, _) = hub.cv.wait_timeout(g, Duration::from_millis(800)).unwrap_or_else(|e| e.into_inner());
                        g = guard;
                    }
                    if g.seq != last_seq && !g.jpeg.is_empty() {
                        last_seq = g.seq;
                        Some(g.jpeg.clone())
                    } else {
                        None
                    }
                };

                if let Some(jpeg) = jpeg_opt {
                    let part_hdr = format!(
                        "--nenscam\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                        jpeg.len()
                    );
                    if stream.write_all(part_hdr.as_bytes()).is_err()
                        || stream.write_all(&jpeg).is_err()
                        || stream.write_all(b"\r\n").is_err()
                        || stream.flush().is_err()
                    {
                        break;
                    }
                }
            }
        }
        "/snapshot.jpg" => {
            let (_, jpeg, _) = hub.snapshot();
            if jpeg.is_empty() {
                let body = b"No phone webcam frame received yet";
                let resp = format!(
                    "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.write_all(body);
            } else {
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    jpeg.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.write_all(&jpeg);
            }
            let _ = stream.flush();
        }
        "/status.json" => {
            let (has_mf, detected) = probe_virtual_cam_capabilities();
            let (seq, _, fps) = hub.snapshot();
            let body = serde_json::json!({
                "ok": true,
                "name": "Nens Virtual Camera",
                "running": true,
                "port": port,
                "mjpeg_url": format!("http://127.0.0.1:{port}/nens-webcam.mjpeg"),
                "clients": hub.clients.load(Ordering::Relaxed),
                "frames_pushed": seq,
                "fps": (fps * 10.0).round() / 10.0,
                "has_mf_vcam_api": has_mf,
                "detected_vcam_bridge": detected,
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
        _ => {
            let (_, detected) = probe_virtual_cam_capabilities();
            let detected_label = detected.as_deref().unwrap_or("OBS Virtual Camera / Browser Source");
            let html = format!(
                "<!doctype html><html><head><meta charset='utf-8'><title>Nens Virtual Camera</title><style>body{{margin:0;background:#000;color:#f8fafc;font-family:system-ui,sans-serif;display:flex;flex-direction:column;align-items:center;justify-content:center;min-height:100vh;gap:14px}}img{{max-width:92vw;max-height:72vh;border-radius:16px;background:#121214}}.card{{background:#121214;padding:14px 20px;border-radius:16px;max-width:680px;font-size:14px;color:#94a3b8}}code{{color:#38bdf8}}</style></head><body><img src='/nens-webcam.mjpeg' alt='Waiting for phone Wireless Webcam stream...'/><div class='card'><strong style='color:#f8fafc'>Nens Virtual Camera Bridge</strong> ({detected_label})<br/>1. In OBS Studio, add <b>Browser</b> or <b>Media Source</b> &rarr; <code>http://127.0.0.1:{port}/nens-webcam.mjpeg</code>.<br/>2. Click <b>Start Virtual Camera</b> in OBS, then choose <b>OBS Virtual Camera</b> in Zoom, Discord, or Meet.</div></body></html>"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_cam_mjpeg_bridge_serves_pushed_frames_and_status() {
        let hub = Arc::new(FrameHub::new());
        let listener = TcpListener::bind("127.0.0.1:0").expect("ephemeral bind");
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let hub_bg = Arc::clone(&hub);
        let th = std::thread::spawn(move || run_bridge_loop(listener, port, stop_bg, hub_bg));

        let fake_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x4E, 0x45, 0xFF, 0xD9];
        hub.push_jpeg(&fake_jpeg);

        // 1) Check /status.json
        let mut s1 = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s1.write_all(b"GET /status.json HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut status_resp = String::new();
        s1.read_to_string(&mut status_resp).unwrap();
        assert!(status_resp.contains("200 OK"));
        assert!(status_resp.contains("\"frames_pushed\":1"));
        assert!(status_resp.contains("/nens-webcam.mjpeg"));

        // 2) Check /nens-webcam.mjpeg streams the multipart frame
        let mut s2 = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s2.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s2.write_all(b"GET /nens-webcam.mjpeg HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut stream_buf = [0u8; 512];
        let mut total = Vec::new();
        while total.len() < 400 {
            let n = s2.read(&mut stream_buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            total.extend_from_slice(&stream_buf[..n]);
            if total.windows(fake_jpeg.len()).any(|w| w == fake_jpeg.as_slice()) {
                break;
            }
        }
        let text = String::from_utf8_lossy(&total);
        assert!(text.contains("multipart/x-mixed-replace; boundary=nenscam"));
        assert!(text.contains("--nenscam"));
        assert!(total.windows(fake_jpeg.len()).any(|w| w == fake_jpeg.as_slice()));

        stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(("127.0.0.1", port));
        let _ = th.join();
    }
}
