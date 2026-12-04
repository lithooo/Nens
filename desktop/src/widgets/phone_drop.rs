//! Bidirectional PC <-> Android Phone File Drop (LAN Wi-Fi + Tailscale Hybrid Routing):
//! 1) Standard ISO/IEC 18004 QR Code generator (`qrcode` crate) for One-Time Pairing & legacy fallback.
//! 2) Persistent background authenticated HTTP/1.1 + UDP receiver (`0.0.0.0:<port>`) streaming multi-GB files
//!    into `%USERPROFILE%\Downloads\MyNotch\Received\` with zero full-file RAM buffering.
//! 3) Smart Hybrid Sender: probes Phone LAN IP (400ms timeout) first, automatically falling back to
//!    Tailscale (`100.x.y.z`) when away from home or on 4G/5G.
//! 4) Native Windows Share Sheet (`IDataTransferManagerInterop`) & Bluetooth (`fsquirt.exe`).

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::widgets::media::MediaSessionItem;

use serde::{Deserialize, Serialize};
use windows::ApplicationModel::DataTransfer::{
    DataRequestedEventArgs, DataTransferManager,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, HWND, LPARAM, NO_ERROR, WPARAM};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::WinRT::{
    RoInitialize, RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY, VK_BACK, VK_CONTROL,
    VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F5, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{IDataTransferManagerInterop, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, PostMessageW, SetCursorPos, SetForegroundWindow, HWND_BROADCAST,
    SC_MONITORPOWER, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SW_SHOWNORMAL, WM_SYSCOMMAND,
};
use windows_collections::IIterable;
use windows_core::{Interface, HSTRING, PCWSTR};

use crate::config::{PairedPhoneDevice, PhoneDropConfig};
use crate::logger;

pub const WM_APP_PHONE_DROP_FILE: u32 = 0x8000 + 52;
pub const WM_APP_PHONE_PAIR_UPDATE: u32 = 0x8000 + 56;
pub const WM_APP_PHONE_PROGRESS: u32 = 0x8000 + 57;
pub const WM_APP_PHONE_CONTINUITY: u32 = 0x8000 + 61;
pub const WM_APP_PHONE_GALLERY_READY: u32 = 0x8000 + 62;
pub const WM_APP_PHONE_PHOTO_READY: u32 = 0x8000 + 63;
pub const WM_APP_PHONE_REPLY_DONE: u32 = 0x8000 + 64;

#[derive(Debug, Clone)]
pub struct ReceivedPhoneFile {
    pub path: PathBuf,
    pub file_name: String,
    pub phone_name: String,
    pub size_bytes: u64,
    pub via_route: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemotePcStatusSnapshot {
    pub pc_name: String,
    pub track_title: String,
    pub track_artist: String,
    pub is_playing: bool,
    pub has_media: bool,
    pub volume_pct: u32,
    pub muted: bool,
    pub ambient_rgb: [u8; 3],
    pub sessions: Vec<MediaSessionItem>,
    pub tunnel_url: String,
    pub battery_pct: u8,
    pub battery_charging: bool,
    pub has_battery: bool,
    pub focus_dnd: bool,
}

#[derive(Debug, Clone)]
pub enum ContinuityEvent {
    ClipboardText {
        text: String,
        phone_name: String,
        via_route: String,
    },
    ClipboardImage {
        file_name: String,
        bytes: Vec<u8>,
        phone_name: String,
        via_route: String,
    },
    OpenUrl {
        url: String,
        phone_name: String,
        via_route: String,
    },
    ContinuityPhoto {
        path: PathBuf,
        file_name: String,
        phone_name: String,
        via_route: String,
        target_ai: bool,
    },
    PhoneNotification {
        phone_name: String,
        app_name: String,
        title: String,
        body: String,
        is_call: bool,
        can_reply: bool,
        reply_key: String,
        via_route: String,
    },
    RemoteMedia {
        action: String,
        session_id: String,
        seek_ms: i64,
    },
    RemoteVolume {
        volume_pct: Option<u32>,
        toggle_mute: bool,
    },
    RemoteLockPc,
    RemoteSleepPc,
    RemoteMonitorOff,
    StatusToast {
        title: String,
        subtitle: String,
        is_error: bool,
    },
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PhoneGalleryItem {
    pub id: u64,
    pub name: String,
    pub mime: String,
    pub size_bytes: u64,
    pub date_sec: u64,
    pub thumb_bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PhoneGalleryFetchResult {
    pub items: Result<Vec<PhoneGalleryItem>, String>,
    pub permission_granted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhonePhotoAction {
    QuickLook,
    DownloadCopy,
    SendToAi,
}

#[derive(Debug, Clone)]
pub struct PhonePhotoDownloadResult {
    pub action: PhonePhotoAction,
    pub result: Result<PathBuf, String>,
}

#[derive(Debug, Clone)]
pub struct PhoneReplyResult {
    pub result: Result<String, String>,
}

pub type PhoneGalleryMailbox = Arc<Mutex<Option<PhoneGalleryFetchResult>>>;
pub type PhonePhotoMailbox = Arc<Mutex<Option<PhonePhotoDownloadResult>>>;
pub type PhoneReplyMailbox = Arc<Mutex<Option<PhoneReplyResult>>>;

pub type PhoneDropMailbox = Arc<Mutex<Vec<ReceivedPhoneFile>>>;
pub type PhonePairMailbox = Arc<Mutex<Option<PhonePairUpdate>>>;
pub type PhoneContinuityMailbox = Arc<Mutex<Vec<ContinuityEvent>>>;
pub type SharedRemotePcStatus = Arc<Mutex<RemotePcStatusSnapshot>>;

#[derive(Debug, Clone)]
pub struct PhonePairUpdate {
    pub device: PairedPhoneDevice,
    pub battery_pct: Option<u8>,
    pub charging: Option<bool>,
    pub plugged_usb: Option<bool>,
    pub via_route: PhoneConnectionRoute,
    pub is_new_pair: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneConnectionRoute {
    Unpaired,
    Offline,
    LocalWifi,
    Tailscale,
}

impl PhoneConnectionRoute {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unpaired => "Not Paired",
            Self::Offline => "Offline",
            Self::LocalWifi => "Connected · Local Wi-Fi",
            Self::Tailscale => "Connected · Remote (Tailscale)",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PhoneTransferProgress {
    pub active: bool,
    pub finished: bool,
    pub success: bool,
    pub sending: bool,
    pub file_name: String,
    pub phone_name: String,
    pub file_idx: usize,
    pub total_files: usize,
    pub bytes_done: u64,
    pub total_bytes: u64,
    pub via_route: String,
    pub error: Option<String>,
    pub updated_tick_ms: u64,
}

impl PhoneTransferProgress {
    pub fn pct(&self) -> u32 {
        if self.total_bytes == 0 {
            if self.finished && self.success {
                100
            } else {
                0
            }
        } else {
            ((self.bytes_done as f64 / self.total_bytes as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u32
        }
    }

    pub fn pill_text(&self) -> String {
        if self.active {
            let verb = if self.sending { "Sending to Phone" } else { "Receiving from Phone" };
            if self.total_files > 1 {
                format!("{verb} ({}/{}) · {}%", self.file_idx + 1, self.total_files, self.pct())
            } else {
                format!("{verb} · {}%", self.pct())
            }
        } else if self.finished && self.success {
            let target = if self.phone_name.trim().is_empty() {
                "Phone"
            } else {
                self.phone_name.trim()
            };
            if self.sending {
                if self.total_files > 1 {
                    format!("Sent {} files to {target} ✓", self.total_files)
                } else {
                    format!("Sent to {target} ✓")
                }
            } else {
                format!("Received from {target}: {}", self.file_name)
            }
        } else if let Some(ref e) = self.error {
            format!("Phone Drop failed: {e}")
        } else {
            "Phone Drop".into()
        }
    }
}

pub type PhoneProgressState = Arc<Mutex<PhoneTransferProgress>>;

static ACTIVE_CLOUDFLARE_URL: OnceLock<Mutex<String>> = OnceLock::new();

fn cloudflare_url_cell() -> &'static Mutex<String> {
    ACTIVE_CLOUDFLARE_URL.get_or_init(|| Mutex::new(String::new()))
}

pub fn current_cloudflare_tunnel_url() -> String {
    cloudflare_url_cell()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

fn set_cloudflare_tunnel_url(url: &str) {
    if let Ok(mut g) = cloudflare_url_cell().lock() {
        *g = url.to_string();
    }
}

fn resolve_cloudflared_binary() -> Option<PathBuf> {
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local_app).join("MyNotch").join("bin").join("cloudflared.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("cloudflared.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    Some(PathBuf::from("cloudflared"))
}

fn extract_trycloudflare_url(line: &str) -> Option<String> {
    let idx = line.find("https://")?;
    let rest = &line[idx..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == ':' || c == '/'))
        .unwrap_or(rest.len());
    let candidate = rest[..end].trim_end_matches('/');
    if candidate.starts_with("https://") && candidate.ends_with(".trycloudflare.com") && candidate.len() <= 90 {
        Some(candidate.to_string())
    } else {
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingQrPayload {
    pub pc_name: String,
    pub lan_ip: String,
    pub tailscale_ip: String,
    pub port: u16,
    pub token: String,
    #[serde(default)]
    pub tunnel_url: String,
}

pub fn build_pairing_qr_payload(cfg: &PhoneDropConfig) -> (String, Option<Vec<Vec<bool>>>) {
    let payload = PairingQrPayload {
        pc_name: detect_pc_name(),
        lan_ip: detect_lan_ip().unwrap_or_default(),
        tailscale_ip: detect_tailscale_ip().unwrap_or_default(),
        port: cfg.listen_port,
        token: cfg.pair_token.clone(),
        tunnel_url: current_cloudflare_tunnel_url(),
    };
    let json = serde_json::to_string(&payload).unwrap_or_default();
    let qr = encode_qr(&json);
    (json, qr)
}

#[derive(Debug, Clone)]
pub struct PhoneDaemonRuntime {
    pub pair_token: String,
    pub receive_dir: PathBuf,
    pub paired_device: Option<PairedPhoneDevice>,
    pub listen_port: u16,
}

pub struct PhoneDropDaemon {
    stop: Arc<AtomicBool>,
    tunnel_enabled: Arc<AtomicBool>,
    listen_port: u16,
    runtime: Arc<Mutex<PhoneDaemonRuntime>>,
    tcp_handle: Option<std::thread::JoinHandle<()>>,
    udp_handle: Option<std::thread::JoinHandle<()>>,
    tunnel_handle: Option<std::thread::JoinHandle<()>>,
    tunnel_child: Arc<Mutex<Option<Child>>>,
}

impl PhoneDropDaemon {
    pub fn start(
        hwnd: HWND,
        cfg: &PhoneDropConfig,
        drop_mailbox: PhoneDropMailbox,
        pair_mailbox: PhonePairMailbox,
        progress: PhoneProgressState,
        continuity_mailbox: PhoneContinuityMailbox,
        remote_status: SharedRemotePcStatus,
    ) -> Result<Self, String> {
        let port = cfg.listen_port.max(1024);
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port))
            .map_err(|e| format!("Failed binding Phone Drop TCP on 0.0.0.0:{port}: {e}"))?;
        let bound_port = listener
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(port);

        let runtime = Arc::new(Mutex::new(PhoneDaemonRuntime {
            pair_token: cfg.pair_token.clone(),
            receive_dir: cfg.effective_receive_dir(),
            paired_device: cfg.paired_device.clone(),
            listen_port: bound_port,
        }));

        let stop = Arc::new(AtomicBool::new(false));
        let hwnd_raw = hwnd.0 as usize;

        let tcp_stop = Arc::clone(&stop);
        let tcp_rt = Arc::clone(&runtime);
        let tcp_drops = Arc::clone(&drop_mailbox);
        let tcp_pairs = Arc::clone(&pair_mailbox);
        let tcp_prog = Arc::clone(&progress);
        let tcp_cont = Arc::clone(&continuity_mailbox);
        let tcp_rem = Arc::clone(&remote_status);
        let tcp_handle = std::thread::Builder::new()
            .name("MyNotchPhoneDaemonTCP".into())
            .spawn(move || {
                // Blocking accept uses 0.00% CPU while idle; shutdown nudges localhost:port.
                for incoming in listener.incoming() {
                    if tcp_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(stream) = incoming {
                        if tcp_stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let rt = Arc::clone(&tcp_rt);
                        let dm = Arc::clone(&tcp_drops);
                        let pm = Arc::clone(&tcp_pairs);
                        let pg = Arc::clone(&tcp_prog);
                        let cm = Arc::clone(&tcp_cont);
                        let rs = Arc::clone(&tcp_rem);
                        std::thread::Builder::new()
                            .name("MyNotchPhoneWorker".into())
                            .spawn(move || {
                                handle_daemon_tcp_client(stream, hwnd_raw, rt, dm, pm, pg, cm, rs);
                            })
                            .ok();
                    }
                }
            })
            .ok();

        let udp_stop = Arc::clone(&stop);
        let udp_rt = Arc::clone(&runtime);
        let udp_handle = std::thread::Builder::new()
            .name("MyNotchPhoneBeaconUDP".into())
            .spawn(move || {
                run_udp_discovery_beacon(bound_port, udp_stop, udp_rt);
            })
            .ok();

        let tunnel_enabled = Arc::new(AtomicBool::new(cfg.cloudflare_tunnel_enabled));
        let tunnel_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let tunnel_handle = if cfg!(not(test)) {
            let t_stop = Arc::clone(&stop);
            let t_enabled = Arc::clone(&tunnel_enabled);
            let t_child = Arc::clone(&tunnel_child);
            let t_rt = Arc::clone(&runtime);
            std::thread::Builder::new()
                .name("MyNotchCloudflared".into())
                .spawn(move || {
                    run_cloudflare_tunnel_supervisor(bound_port, t_stop, t_enabled, t_child, t_rt);
                })
                .ok()
        } else {
            None
        };

        logger::event(&format!(
            "[phone-drop] persistent daemon listening on 0.0.0.0:{bound_port} (lan={:?}, tailscale={:?}, dir={})",
            detect_lan_ip(),
            detect_tailscale_ip(),
            cfg.effective_receive_dir().display()
        ));

        Ok(Self {
            stop,
            tunnel_enabled,
            listen_port: bound_port,
            runtime,
            tcp_handle,
            udp_handle,
            tunnel_handle,
            tunnel_child,
        })
    }

    pub fn listen_port(&self) -> u16 {
        self.listen_port
    }

    pub fn sync_config(&self, cfg: &PhoneDropConfig) {
        if let Ok(mut g) = self.runtime.lock() {
            g.pair_token = cfg.pair_token.clone();
            g.receive_dir = cfg.effective_receive_dir();
            g.paired_device = cfg.paired_device.clone();
        }
        let prev = self.tunnel_enabled.swap(cfg.cloudflare_tunnel_enabled, Ordering::SeqCst);
        if prev && !cfg.cloudflare_tunnel_enabled {
            set_cloudflare_tunnel_url("");
            if let Ok(mut g) = self.tunnel_child.lock() {
                if let Some(mut ch) = g.take() {
                    let _ = ch.kill();
                    let _ = ch.wait();
                }
            }
        }
    }

    pub fn stop_now(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        set_cloudflare_tunnel_url("");
        if let Ok(mut g) = self.tunnel_child.lock() {
            if let Some(mut ch) = g.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], self.listen_port)),
            Duration::from_millis(120),
        );
        if let Some(h) = self.tcp_handle.take() {
            let _ = h.join();
        }
        if let Some(h) = self.udp_handle.take() {
            let _ = h.join();
        }
        if let Some(h) = self.tunnel_handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PhoneDropDaemon {
    fn drop(&mut self) {
        self.stop_now();
    }
}

fn push_pc_network_update(runtime: &Arc<Mutex<PhoneDaemonRuntime>>) {
    let Ok(snap) = runtime.lock().map(|g| g.clone()) else {
        return;
    };
    let Some(dev) = snap.paired_device else {
        return;
    };
    let token = snap.pair_token;
    let port = snap.listen_port;
    let tunnel_url = current_cloudflare_tunnel_url();
    let lan_ip = detect_lan_ip().unwrap_or_default();
    let tailscale_ip = detect_tailscale_ip().unwrap_or_default();
    std::thread::Builder::new()
        .name("MyNotchNetPush".into())
        .spawn(move || {
            let Ok((mut stream, _, _)) = connect_phone_hybrid(&dev) else {
                return;
            };
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let payload = serde_json::json!({
                "pc_name": detect_pc_name(),
                "lan_ip": lan_ip,
                "tailscale_ip": tailscale_ip,
                "port": port,
                "tunnel_url": tunnel_url,
            })
            .to_string();
            let req = format!(
                "POST /pc-network-update HTTP/1.1\r\nHost: phone\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
            let _ = stream.write_all(req.as_bytes());
        })
        .ok();
}

fn run_cloudflare_tunnel_supervisor(
    port: u16,
    stop: Arc<AtomicBool>,
    enabled: Arc<AtomicBool>,
    child_slot: Arc<Mutex<Option<Child>>>,
    runtime: Arc<Mutex<PhoneDaemonRuntime>>,
) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    while !stop.load(Ordering::Relaxed) {
        if !enabled.load(Ordering::Relaxed) {
            set_cloudflare_tunnel_url("");
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        let Some(bin) = resolve_cloudflared_binary() else {
            std::thread::sleep(Duration::from_secs(5));
            continue;
        };
        let target_url = format!("http://127.0.0.1:{port}");
        let spawned = Command::new(&bin)
            .args([
                "tunnel",
                "--url",
                &target_url,
                "--no-autoupdate",
                "--protocol",
                "http2",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();

        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                logger::warn(&format!("[cloudflare] spawn failed ({}): {e}", bin.display()));
                std::thread::sleep(Duration::from_secs(8));
                continue;
            }
        };

        let stderr_pipe = child.stderr.take();
        let stdout_pipe = child.stdout.take();
        if let Ok(mut g) = child_slot.lock() {
            *g = Some(child);
        }

        let stop_out = Arc::clone(&stop);
        let en_out = Arc::clone(&enabled);
        let rt_out = Arc::clone(&runtime);
        let out_thread = stdout_pipe.map(|out| {
            std::thread::spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().map_while(Result::ok) {
                    if stop_out.load(Ordering::Relaxed) || !en_out.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Some(u) = extract_trycloudflare_url(&line) {
                        set_cloudflare_tunnel_url(&u);
                        push_pc_network_update(&rt_out);
                        logger::event(&format!("[cloudflare] tunnel active: {u}"));
                    }
                }
            })
        });

        if let Some(err) = stderr_pipe {
            let reader = BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                if stop.load(Ordering::Relaxed) || !enabled.load(Ordering::Relaxed) {
                    break;
                }
                if let Some(u) = extract_trycloudflare_url(&line) {
                    set_cloudflare_tunnel_url(&u);
                    push_pc_network_update(&runtime);
                    logger::event(&format!("[cloudflare] tunnel active: {u}"));
                }
            }
        }

        if let Some(h) = out_thread {
            let _ = h.join();
        }
        if let Ok(mut g) = child_slot.lock() {
            if let Some(mut ch) = g.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
        set_cloudflare_tunnel_url("");
        if !stop.load(Ordering::Relaxed) && enabled.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(4));
        }
    }
}

fn run_udp_discovery_beacon(port: u16, stop: Arc<AtomicBool>, runtime: Arc<Mutex<PhoneDaemonRuntime>>) {
    let Ok(sock) = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port)) else {
        return;
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));
    let mut buf = [0u8; 512];
    while !stop.load(Ordering::Relaxed) {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                let msg = std::str::from_utf8(&buf[..n]).unwrap_or("").trim();
                if msg.starts_with("MYNOTCH_DISCOVER") {
                    let actual_port = runtime.lock().map(|g| g.listen_port).unwrap_or(port);
                    let reply = serde_json::json!({
                        "pc_name": detect_pc_name(),
                        "lan_ip": detect_lan_ip().unwrap_or_default(),
                        "tailscale_ip": detect_tailscale_ip().unwrap_or_default(),
                        "port": actual_port,
                        "tunnel_url": current_cloudflare_tunnel_url(),
                    })
                    .to_string();
                    let _ = sock.send_to(reply.as_bytes(), src);
                }
            }
            Err(ref e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.is_empty() || ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Default, Deserialize)]
struct PhoneHelloBody {
    #[serde(default)]
    token: String,
    #[serde(default)]
    phone_name: String,
    #[serde(default)]
    lan_ip: String,
    #[serde(default)]
    tailscale_ip: String,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    battery_pct: Option<u8>,
    #[serde(default)]
    charging: Option<bool>,
    #[serde(default)]
    plugged_usb: Option<bool>,
}

fn push_continuity_event(
    mailbox: &PhoneContinuityMailbox,
    hwnd_raw: usize,
    ev: ContinuityEvent,
) {
    if let Ok(mut g) = mailbox.lock() {
        g.push(ev);
    }
    post_window_msg(hwnd_raw, WM_APP_PHONE_CONTINUITY);
}

fn read_request_body_capped(stream: &mut TcpStream, content_len: u64, max_bytes: usize) -> Result<Vec<u8>, String> {
    if content_len as usize > max_bytes {
        return Err(format!("payload too large ({content_len} > {max_bytes})"));
    }
    let mut buf = vec![0u8; content_len as usize];
    if !buf.is_empty() {
        stream.read_exact(&mut buf).map_err(|e| format!("incomplete body: {e}"))?;
    }
    Ok(buf)
}

fn query_param(query: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix(&prefix))
        .map(percent_decode)
        .filter(|v| !v.is_empty())
}

fn classify_peer_route(peer_ip: IpAddr, paired_tailscale_ip: &str) -> PhoneConnectionRoute {
    match peer_ip {
        IpAddr::V4(v4) if is_tailscale_ipv4(v4) => PhoneConnectionRoute::Tailscale,
        IpAddr::V4(v4) if !paired_tailscale_ip.is_empty() && v4.to_string() == paired_tailscale_ip => {
            PhoneConnectionRoute::Tailscale
        }
        _ => PhoneConnectionRoute::LocalWifi,
    }
}

fn handle_daemon_tcp_client(
    mut stream: TcpStream,
    hwnd_raw: usize,
    runtime: Arc<Mutex<PhoneDaemonRuntime>>,
    drop_mailbox: PhoneDropMailbox,
    pair_mailbox: PhonePairMailbox,
    progress: PhoneProgressState,
    continuity_mailbox: PhoneContinuityMailbox,
    remote_status: SharedRemotePcStatus,
) {
    let peer_addr = stream.peer_addr().ok();
    let peer_ip = peer_addr.map(|a| a.ip()).unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    loop {
        let mut hdr_buf = Vec::with_capacity(2048);
        let mut byte = [0u8; 1];
        let mut found_end = false;
        while hdr_buf.len() < 32_768 {
            match stream.read(&mut byte) {
                Ok(0) => break,
                Ok(_) => {
                    hdr_buf.push(byte[0]);
                    if hdr_buf.ends_with(b"\r\n\r\n") {
                        found_end = true;
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        if !found_end {
            return;
        }

        let hdr_str = String::from_utf8_lossy(&hdr_buf);
        let mut lines = hdr_str.lines();
        let req_line = lines.next().unwrap_or("");
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let target = parts.next().unwrap_or("");
        let (path_only, query) = target.split_once('?').unwrap_or((target, ""));

        let mut content_len: u64 = 0;
        let mut content_type = String::new();
        let mut auth_bearer = String::new();
        let mut hdr_file_name = String::new();
        let mut hdr_phone_name = String::new();
        let mut hdr_battery_pct: Option<u8> = None;
        let mut hdr_charging: Option<bool> = None;
        let mut hdr_continuity_target = String::new();
        let mut hdr_clip_type = String::new();
        let mut expect_100 = false;
        let mut is_chunked = false;
        let mut keep_alive = false;

        for l in lines {
            if let Some((k, v)) = l.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                match key.as_str() {
                    "content-length" => content_len = val.parse::<u64>().unwrap_or(0),
                    "content-type" => content_type = val.to_ascii_lowercase(),
                    "authorization" => {
                        if let Some(tok) = val.strip_prefix("Bearer ").or_else(|| val.strip_prefix("bearer ")) {
                            auth_bearer = tok.trim().to_string();
                        }
                    }
                    "x-file-name" => hdr_file_name = percent_decode(val),
                    "x-phone-name" => hdr_phone_name = percent_decode(val),
                    "x-battery-pct" => hdr_battery_pct = val.parse::<u8>().ok().filter(|&b| b <= 100),
                    "x-battery-charging" => {
                        hdr_charging = Some(val == "1" || val.eq_ignore_ascii_case("true"));
                    }
                    "x-continuity-target" => hdr_continuity_target = val.to_ascii_lowercase(),
                    "x-clipboard-type" => hdr_clip_type = val.to_ascii_lowercase(),
                    "expect" => expect_100 = val.eq_ignore_ascii_case("100-continue"),
                    "transfer-encoding" => {
                        is_chunked = val.to_ascii_lowercase().contains("chunked");
                    }
                    "connection" => {
                        keep_alive = val.eq_ignore_ascii_case("keep-alive");
                    }
                    _ => {}
                }
            }
        }

        let rt_snap = match runtime.lock() {
            Ok(g) => g.clone(),
            Err(_) => return,
        };

        if method == "POST" && path_only == "/remote/input" {
            if !constant_time_eq(&auth_bearer, &rt_snap.pair_token) {
                let _ = write_json_response(&mut stream, 401, r#"{"ok":false,"error":"unauthorized"}"#);
                return;
            }
            let Ok(body) = read_request_body_capped(&mut stream, content_len, 16 * 1024) else {
                let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid input"}"#);
                return;
            };
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) {
                dispatch_remote_trackpad_input(&v);
            }
            if keep_alive {
                if write_json_keepalive(&mut stream, 200, r#"{"ok":true}"#).is_err() {
                    return;
                }
                continue;
            } else {
                let _ = write_json_response(&mut stream, 200, r#"{"ok":true}"#);
                return;
            }
        }

    if method == "POST" && (path_only == "/pair" || path_only == "/ping") {
        let mut body_bytes = vec![0u8; (content_len as usize).min(64 * 1024)];
        if !body_bytes.is_empty() && stream.read_exact(&mut body_bytes).is_err() {
            let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"incomplete body"}"#);
            return;
        }
        let body: PhoneHelloBody = if body_bytes.is_empty() {
            PhoneHelloBody::default()
        } else {
            serde_json::from_slice(&body_bytes).unwrap_or_default()
        };
        let candidate_tok = if !auth_bearer.is_empty() {
            auth_bearer.as_str()
        } else {
            body.token.as_str()
        };
        if !constant_time_eq(candidate_tok, &rt_snap.pair_token) {
            logger::warn(&format!("[phone-drop] rejected unauthenticated {path_only} from {peer_ip}"));
            let _ = write_json_response(&mut stream, 401, r#"{"ok":false,"error":"unauthorized"}"#);
            return;
        }

        let prev = rt_snap.paired_device.clone();
        let phone_name = if !body.phone_name.trim().is_empty() {
            body.phone_name.trim().to_string()
        } else {
            prev.as_ref().map(|d| d.phone_name.clone()).unwrap_or_else(|| "Android Phone".into())
        };
        let mut phone_lan_ip = if !body.lan_ip.trim().is_empty() {
            body.lan_ip.trim().to_string()
        } else {
            prev.as_ref().map(|d| d.phone_lan_ip.clone()).unwrap_or_default()
        };
        let mut phone_ts_ip = if !body.tailscale_ip.trim().is_empty() {
            body.tailscale_ip.trim().to_string()
        } else {
            prev.as_ref().map(|d| d.phone_tailscale_ip.clone()).unwrap_or_default()
        };
        if let IpAddr::V4(v4) = peer_ip {
            if is_tailscale_ipv4(v4) {
                phone_ts_ip = v4.to_string();
            } else if is_usable_lan_ipv4(v4) && phone_lan_ip.is_empty() {
                phone_lan_ip = v4.to_string();
            }
        }
        let phone_port = body
            .port
            .filter(|&p| p >= 1024)
            .or_else(|| prev.as_ref().map(|d| d.phone_port))
            .unwrap_or(rt_snap.listen_port);
        let now_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let dev = PairedPhoneDevice {
            phone_name: phone_name.clone(),
            phone_lan_ip,
            phone_tailscale_ip: phone_ts_ip.clone(),
            phone_port,
            paired_at_epoch: prev.map(|p| p.paired_at_epoch).filter(|&t| t > 0).unwrap_or(now_epoch),
        };
        if let Ok(mut g) = runtime.lock() {
            g.paired_device = Some(dev.clone());
        }
        let via_route = classify_peer_route(peer_ip, &phone_ts_ip);
        if let Ok(mut pm) = pair_mailbox.lock() {
            *pm = Some(PhonePairUpdate {
                device: dev,
                battery_pct: body.battery_pct,
                charging: body.charging,
                plugged_usb: body.plugged_usb,
                via_route,
                is_new_pair: path_only == "/pair",
            });
        }
        post_window_msg(hwnd_raw, WM_APP_PHONE_PAIR_UPDATE);
        logger::event(&format!(
            "[phone-drop] {path_only} ok from '{}' ({peer_ip}, route={:?}, bat={:?}, chg={:?})",
            phone_name, via_route, body.battery_pct, body.charging
        ));
        let resp = serde_json::json!({
            "ok": true,
            "pc_name": detect_pc_name(),
            "lan_ip": detect_lan_ip().unwrap_or_default(),
            "tailscale_ip": detect_tailscale_ip().unwrap_or_default(),
            "port": rt_snap.listen_port,
            "tunnel_url": current_cloudflare_tunnel_url(),
        })
        .to_string();
        let _ = write_json_response(&mut stream, 200, &resp);
        return;
    }

    if !constant_time_eq(&auth_bearer, &rt_snap.pair_token) {
        logger::warn(&format!("[phone-drop] rejected unauthorized request {method} {path_only} from {peer_ip}"));
        let _ = write_json_response(&mut stream, 401, r#"{"ok":false,"error":"unauthorized"}"#);
        return;
    }

    if method == "GET" && path_only == "/ping" {
        let resp = serde_json::json!({
            "ok": true,
            "pc_name": detect_pc_name(),
            "lan_ip": detect_lan_ip().unwrap_or_default(),
            "tailscale_ip": detect_tailscale_ip().unwrap_or_default(),
            "port": rt_snap.listen_port,
            "tunnel_url": current_cloudflare_tunnel_url(),
        })
        .to_string();
        let _ = write_json_response(&mut stream, 200, &resp);
        return;
    }

    if method == "POST" && path_only == "/upload" {
        if expect_100 {
            let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
            let _ = stream.flush();
        }
        let q_name = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("name="))
            .map(percent_decode)
            .unwrap_or_default();
        let raw_name = if !q_name.trim().is_empty() {
            q_name
        } else if !hdr_file_name.trim().is_empty() {
            hdr_file_name
        } else {
            "phone_upload.bin".into()
        };
        let clean_name = sanitize_upload_name(&raw_name);
        let phone_name = if !hdr_phone_name.trim().is_empty() {
            hdr_phone_name
        } else {
            rt_snap
                .paired_device
                .as_ref()
                .map(|d| d.phone_name.clone())
                .unwrap_or_else(|| "Phone".into())
        };
        let ts_ip = rt_snap
            .paired_device
            .as_ref()
            .map(|d| d.phone_tailscale_ip.as_str())
            .unwrap_or("");
        let via_route = match classify_peer_route(peer_ip, ts_ip) {
            PhoneConnectionRoute::Tailscale => "Tailscale",
            _ => "Local Wi-Fi",
        };
        if let Some(bat) = hdr_battery_pct {
            if let Some(dev) = rt_snap.paired_device.clone() {
                if let Ok(mut pm) = pair_mailbox.lock() {
                    *pm = Some(PhonePairUpdate {
                        device: dev,
                        battery_pct: Some(bat),
                        charging: hdr_charging,
                        plugged_usb: None,
                        via_route: classify_peer_route(peer_ip, ts_ip),
                        is_new_pair: false,
                    });
                }
                post_window_msg(hwnd_raw, WM_APP_PHONE_PAIR_UPDATE);
            }
        }
        let continuity_target = query_param(query, "continuity_target")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_else(|| hdr_continuity_target.clone());

        let _ = fs::create_dir_all(&rt_snap.receive_dir);
        let dst_path = unique_receive_path(&rt_snap.receive_dir, &clean_name);
        let saved_name = dst_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&clean_name)
            .to_string();

        update_progress(
            &progress,
            hwnd_raw,
            PhoneTransferProgress {
                active: true,
                finished: false,
                success: false,
                sending: false,
                file_name: saved_name.clone(),
                phone_name: phone_name.clone(),
                file_idx: 0,
                total_files: 1,
                bytes_done: 0,
                total_bytes: content_len,
                via_route: via_route.into(),
                error: None,
                updated_tick_ms: now_tick_u64(),
            },
        );

        let stream_res = if is_chunked {
            stream_chunked_body_to_file(&mut stream, &dst_path, &progress, hwnd_raw)
        } else {
            stream_fixed_body_to_file(&mut stream, &dst_path, content_len, &progress, hwnd_raw)
        };

        match stream_res {
            Ok(written) => {
                update_progress(
                    &progress,
                    hwnd_raw,
                    PhoneTransferProgress {
                        active: false,
                        finished: true,
                        success: true,
                        sending: false,
                        file_name: saved_name.clone(),
                        phone_name: phone_name.clone(),
                        file_idx: 0,
                        total_files: 1,
                        bytes_done: written,
                        total_bytes: written,
                        via_route: via_route.into(),
                        error: None,
                        updated_tick_ms: now_tick_u64(),
                    },
                );
                if continuity_target == "ai" || continuity_target == "shelf" {
                    push_continuity_event(
                        &continuity_mailbox,
                        hwnd_raw,
                        ContinuityEvent::ContinuityPhoto {
                            path: dst_path.clone(),
                            file_name: saved_name.clone(),
                            phone_name: phone_name.clone(),
                            via_route: via_route.into(),
                            target_ai: continuity_target == "ai",
                        },
                    );
                } else {
                    if let Ok(mut g) = drop_mailbox.lock() {
                        g.push(ReceivedPhoneFile {
                            path: dst_path.clone(),
                            file_name: saved_name.clone(),
                            phone_name: phone_name.clone(),
                            size_bytes: written,
                            via_route: via_route.into(),
                        });
                    }
                    post_window_msg(hwnd_raw, WM_APP_PHONE_DROP_FILE);
                }
                logger::event(&format!(
                    "[phone-drop] received '{}' ({} bytes via {via_route}) from '{}' -> {}",
                    saved_name,
                    written,
                    phone_name,
                    dst_path.display()
                ));
                let body = serde_json::json!({
                    "ok": true,
                    "saved_as": saved_name,
                    "bytes": written,
                    "via": via_route,
                })
                .to_string();
                let _ = write_json_response(&mut stream, 200, &body);
            }
            Err(e) => {
                let _ = fs::remove_file(&dst_path);
                update_progress(
                    &progress,
                    hwnd_raw,
                    PhoneTransferProgress {
                        active: false,
                        finished: true,
                        success: false,
                        sending: false,
                        file_name: saved_name,
                        phone_name,
                        file_idx: 0,
                        total_files: 1,
                        bytes_done: 0,
                        total_bytes: content_len,
                        via_route: via_route.into(),
                        error: Some(e.clone()),
                        updated_tick_ms: now_tick_u64(),
                    },
                );
                logger::error(&format!("[phone-drop] upload failed: {e}"));
                let _ = write_json_response(&mut stream, 500, r#"{"ok":false,"error":"write failed"}"#);
            }
        }
        return;
    }

    let default_phone_name = rt_snap
        .paired_device
        .as_ref()
        .map(|d| d.phone_name.clone())
        .unwrap_or_else(|| "Phone".into());
    let ts_ip_route = rt_snap
        .paired_device
        .as_ref()
        .map(|d| d.phone_tailscale_ip.as_str())
        .unwrap_or("");
    let via_route_str = match classify_peer_route(peer_ip, ts_ip_route) {
        PhoneConnectionRoute::Tailscale => "Tailscale",
        _ => "Local Wi-Fi",
    }
    .to_string();

    if method == "POST" && path_only == "/clipboard" {
        let Ok(body) = read_request_body_capped(&mut stream, content_len, 16 * 1024 * 1024) else {
            let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid clipboard body"}"#);
            return;
        };
        let kind_q = query_param(query, "type").unwrap_or_default().to_ascii_lowercase();
        let is_image = kind_q == "image"
            || hdr_clip_type == "image"
            || content_type.starts_with("image/")
            || body.starts_with(b"\x89PNG\r\n\x1a\n")
            || body.starts_with(b"\xFF\xD8\xFF")
            || body.starts_with(b"GIF87a")
            || body.starts_with(b"GIF89a");
        let phone_name = if !hdr_phone_name.trim().is_empty() {
            hdr_phone_name
        } else {
            default_phone_name
        };
        if is_image {
            let file_name = query_param(query, "name")
                .or_else(|| (!hdr_file_name.is_empty()).then_some(hdr_file_name))
                .unwrap_or_else(|| "phone_clipboard.png".to_string());
            push_continuity_event(
                &continuity_mailbox,
                hwnd_raw,
                ContinuityEvent::ClipboardImage {
                    file_name: sanitize_upload_name(&file_name),
                    bytes: body,
                    phone_name,
                    via_route: via_route_str,
                },
            );
            let _ = write_json_response(&mut stream, 200, r#"{"ok":true,"kind":"image"}"#);
        } else {
            let (text, pname) = if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) {
                (
                    v.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    v.get("phone_name")
                        .and_then(|x| x.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(&phone_name)
                        .to_string(),
                )
            } else {
                (String::from_utf8_lossy(&body).into_owned(), phone_name)
            };
            if looks_like_binary_clipboard_garbage(&text) {
                logger::warn("[continuity] rejected binary/corrupted PNG payload posted as clipboard text");
                let _ = write_json_response(
                    &mut stream,
                    400,
                    r#"{"ok":false,"error":"binary data rejected as text"}"#,
                );
                return;
            }
            push_continuity_event(
                &continuity_mailbox,
                hwnd_raw,
                ContinuityEvent::ClipboardText {
                    text,
                    phone_name: pname,
                    via_route: via_route_str,
                },
            );
            let _ = write_json_response(&mut stream, 200, r#"{"ok":true,"kind":"text"}"#);
        }
        return;
    }

    if method == "POST" && path_only == "/open-url" {
        let Ok(body) = read_request_body_capped(&mut stream, content_len, 64 * 1024) else {
            let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid url payload"}"#);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let url = v.get("url").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        if !is_safe_http_url(&url) {
            let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid url"}"#);
            return;
        }
        let pname = v
            .get("phone_name")
            .and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&default_phone_name)
            .to_string();
        push_continuity_event(
            &continuity_mailbox,
            hwnd_raw,
            ContinuityEvent::OpenUrl {
                url,
                phone_name: pname,
                via_route: via_route_str,
            },
        );
        let _ = write_json_response(&mut stream, 200, r#"{"ok":true}"#);
        return;
    }

    if method == "POST" && path_only == "/phone-notification" {
        let Ok(body) = read_request_body_capped(&mut stream, content_len, 64 * 1024) else {
            let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid notification payload"}"#);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let pname = v
            .get("phone_name")
            .and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&default_phone_name)
            .to_string();
        let app_name = v.get("app_name").and_then(|x| x.as_str()).unwrap_or("Phone").trim().to_string();
        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let msg_body = v.get("body").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let is_call = v.get("is_call").and_then(|x| x.as_bool()).unwrap_or(false);
        let can_reply = v.get("can_reply").and_then(|x| x.as_bool()).unwrap_or(false);
        let reply_key = v.get("reply_key").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        push_continuity_event(
            &continuity_mailbox,
            hwnd_raw,
            ContinuityEvent::PhoneNotification {
                phone_name: pname,
                app_name,
                title,
                body: msg_body,
                is_call,
                can_reply,
                reply_key,
                via_route: via_route_str,
            },
        );
        let _ = write_json_response(&mut stream, 200, r#"{"ok":true}"#);
        return;
    }

    if method == "GET" && path_only == "/remote/status" {
        let snap = remote_status.lock().map(|g| g.clone()).unwrap_or_default();
        let tunnel_url = current_cloudflare_tunnel_url();
        let bat = crate::widgets::audio_power::query_battery_state();
        let (b_pct, b_chg, b_has) = if bat.has_battery {
            (bat.percent, bat.charging, true)
        } else {
            (snap.battery_pct, snap.battery_charging, snap.has_battery)
        };
        let resp = serde_json::json!({
            "ok": true,
            "pc_name": if snap.pc_name.is_empty() { detect_pc_name() } else { snap.pc_name },
            "track_title": snap.track_title,
            "track_artist": snap.track_artist,
            "is_playing": snap.is_playing,
            "has_media": snap.has_media,
            "volume_pct": snap.volume_pct,
            "muted": snap.muted,
            "ambient_rgb": snap.ambient_rgb,
            "sessions": snap.sessions,
            "lan_ip": detect_lan_ip().unwrap_or_default(),
            "tailscale_ip": detect_tailscale_ip().unwrap_or_default(),
            "port": rt_snap.listen_port,
            "tunnel_url": tunnel_url,
            "battery_pct": b_pct,
            "battery_charging": b_chg,
            "has_battery": b_has,
            "focus_dnd": snap.focus_dnd,
        })
        .to_string();
        let _ = write_json_response(&mut stream, 200, &resp);
        return;
    }

    if method == "GET" && path_only == "/remote/files" {
        let root_name = query_param(query, "root").unwrap_or_else(|| "downloads".into());
        let rel_path = query_param(query, "path").unwrap_or_default();
        match list_sandboxed_pc_dir(&root_name, &rel_path) {
            Ok((norm_root, norm_rel, entries)) => {
                let resp = serde_json::json!({
                    "ok": true,
                    "root": norm_root,
                    "path": norm_rel,
                    "entries": entries,
                })
                .to_string();
                let _ = write_json_response(&mut stream, 200, &resp);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response(&mut stream, 400, &err);
            }
        }
        return;
    }

    if method == "GET" && path_only == "/remote/file" {
        let root_name = query_param(query, "root").unwrap_or_else(|| "downloads".into());
        let rel_path = query_param(query, "path").unwrap_or_default();
        if rel_path.trim().is_empty() {
            let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"missing path"}"#);
            return;
        }
        match resolve_sandboxed_pc_path(&root_name, &rel_path) {
            Ok(target_path) => {
                stream_file_download(&mut stream, &target_path);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response(&mut stream, 403, &err);
            }
        }
        return;
    }

    if method == "GET" && path_only == "/remote/sessions" {
        let sessions = remote_status
            .lock()
            .map(|g| g.sessions.clone())
            .unwrap_or_default();
        let resp = serde_json::json!({
            "ok": true,
            "sessions": sessions,
        })
        .to_string();
        let _ = write_json_response(&mut stream, 200, &resp);
        return;
    }

    if method == "GET" && path_only == "/remote/screenshot" {
        let mon_idx = query_param(query, "monitor")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let quality = query_param(query, "q")
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(85);
        let max_w = query_param(query, "w")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1920);
        match crate::widgets::screen_stream::capture_monitor_screenshot_jpeg(mon_idx, quality, max_w) {
            Ok(jpg) => {
                let _ = write_binary_response(&mut stream, 200, "image/jpeg", &jpg);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response(&mut stream, 500, &err);
            }
        }
        return;
    }

    if method == "GET" && path_only == "/remote/monitors" {
        let mons = crate::widgets::screen_stream::enumerate_monitors();
        let resp = serde_json::json!({
            "ok": true,
            "monitors": mons,
        })
        .to_string();
        let _ = write_json_response(&mut stream, 200, &resp);
        return;
    }

    if method == "GET" && path_only == "/remote/screen/health" {
        let (ok, backend, mons) = crate::widgets::screen_stream::probe_dxgi_health();
        let active = crate::widgets::screen_stream::active_stream_count();
        let resp = serde_json::json!({
            "ok": ok,
            "backend": backend,
            "monitors": mons,
            "active_streams": active,
        })
        .to_string();
        let _ = write_json_response(&mut stream, 200, &resp);
        return;
    }

    if method == "GET" && (path_only == "/remote/screen" || path_only == "/api/screen/stream") {
        let mon_idx = query_param(&query, "monitor")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let fps = query_param(&query, "fps")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(15);
        let quality = query_param(&query, "q")
            .or_else(|| query_param(&query, "quality"))
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(65);
        let max_w = query_param(&query, "w")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(960);
        crate::widgets::screen_stream::stream_monitor_mjpeg(
            &mut stream,
            mon_idx,
            fps,
            quality,
            max_w,
        );
        return;
    }

    if method == "POST"
        && (path_only == "/remote/action"
            || path_only == "/remote/volume"
            || path_only == "/remote/mute"
            || path_only == "/remote/media")
    {
        let Ok(body) = read_request_body_capped(&mut stream, content_len, 16 * 1024) else {
            let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid remote action"}"#);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let explicit_action = v
            .get("action")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let action = if !explicit_action.is_empty() {
            explicit_action
        } else if path_only == "/remote/volume" {
            "volume".into()
        } else if path_only == "/remote/mute" {
            "mute".into()
        } else {
            "".into()
        };
        let session_id = v
            .get("session_id")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let seek_ms = v
            .get("seek_ms")
            .or_else(|| v.get("position_ms"))
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
        match action.as_str() {
            "play" | "pause" | "play_pause" | "next" | "prev" | "seek" => {
                push_continuity_event(
                    &continuity_mailbox,
                    hwnd_raw,
                    ContinuityEvent::RemoteMedia {
                        action,
                        session_id,
                        seek_ms,
                    },
                );
                let _ = write_json_response(&mut stream, 200, r#"{"ok":true}"#);
            }
            "volume" => {
                let vol = v.get("volume").and_then(|x| x.as_u64()).unwrap_or(50).min(100) as u32;
                let applied = crate::widgets::audio_power::set_default_endpoint_volume_mt(
                    Some(vol as f32 / 100.0),
                    false,
                );
                let (actual_pct, actual_muted) = match applied {
                    Ok(st) => ((st.level.clamp(0.0, 1.0) * 100.0).round() as u32, st.muted),
                    Err(_) => (vol, false),
                };
                if let Ok(mut g) = remote_status.lock() {
                    g.volume_pct = actual_pct;
                    g.muted = actual_muted;
                }
                push_continuity_event(
                    &continuity_mailbox,
                    hwnd_raw,
                    ContinuityEvent::RemoteVolume {
                        volume_pct: Some(actual_pct),
                        toggle_mute: false,
                    },
                );
                let resp = serde_json::json!({
                    "ok": true,
                    "volume_pct": actual_pct,
                    "muted": actual_muted,
                })
                .to_string();
                let _ = write_json_response(&mut stream, 200, &resp);
            }
            "mute" => {
                let applied =
                    crate::widgets::audio_power::set_default_endpoint_volume_mt(None, true);
                let (actual_pct, actual_muted) = match applied {
                    Ok(st) => ((st.level.clamp(0.0, 1.0) * 100.0).round() as u32, st.muted),
                    Err(_) => (50, true),
                };
                if let Ok(mut g) = remote_status.lock() {
                    g.volume_pct = actual_pct;
                    g.muted = actual_muted;
                }
                push_continuity_event(
                    &continuity_mailbox,
                    hwnd_raw,
                    ContinuityEvent::RemoteVolume {
                        volume_pct: Some(actual_pct),
                        toggle_mute: false,
                    },
                );
                let resp = serde_json::json!({
                    "ok": true,
                    "volume_pct": actual_pct,
                    "muted": actual_muted,
                })
                .to_string();
                let _ = write_json_response(&mut stream, 200, &resp);
            }
            "lock" => {
                push_continuity_event(&continuity_mailbox, hwnd_raw, ContinuityEvent::RemoteLockPc);
                let _ = write_json_response(&mut stream, 200, r#"{"ok":true}"#);
            }
            "sleep" => {
                push_continuity_event(&continuity_mailbox, hwnd_raw, ContinuityEvent::RemoteSleepPc);
                let _ = write_json_response(&mut stream, 200, r#"{"ok":true}"#);
            }
            "monitor_off" => {
                push_continuity_event(&continuity_mailbox, hwnd_raw, ContinuityEvent::RemoteMonitorOff);
                let _ = write_json_response(&mut stream, 200, r#"{"ok":true}"#);
            }
            _ => {
                let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"unknown remote action"}"#);
            }
        }
        return;
    }

    let _ = write_json_response(&mut stream, 404, r#"{"ok":false,"error":"not found"}"#);
    break;
    }
}

fn write_json_keepalive(stream: &mut TcpStream, status: u16, json_body: &str) -> std::io::Result<()> {
    let reason = if status == 200 { "OK" } else { "Error" };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{json_body}",
        json_body.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()
}

fn dispatch_remote_trackpad_input(v: &serde_json::Value) {
    let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    match kind {
        "move" => {
            let dx = v.get("dx").and_then(|x| x.as_i64()).unwrap_or(0).clamp(-400, 400) as i32;
            let dy = v.get("dy").and_then(|x| x.as_i64()).unwrap_or(0).clamp(-400, 400) as i32;
            if dx != 0 || dy != 0 {
                send_mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE);
            }
        }
        "click" => {
            let btn = v.get("button").and_then(|x| x.as_str()).unwrap_or("left");
            match btn {
                "right" => {
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_RIGHTDOWN);
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_RIGHTUP);
                }
                "double" => {
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTDOWN);
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTUP);
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTDOWN);
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTUP);
                }
                _ => {
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTDOWN);
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTUP);
                }
            }
        }
        "mouse_down" => {
            let btn = v.get("button").and_then(|x| x.as_str()).unwrap_or("left");
            let flag = if btn == "right" {
                MOUSEEVENTF_RIGHTDOWN
            } else {
                MOUSEEVENTF_LEFTDOWN
            };
            send_mouse_input(0, 0, 0, flag);
        }
        "mouse_up" => {
            let btn = v.get("button").and_then(|x| x.as_str()).unwrap_or("left");
            let flag = if btn == "right" {
                MOUSEEVENTF_RIGHTUP
            } else {
                MOUSEEVENTF_LEFTUP
            };
            send_mouse_input(0, 0, 0, flag);
        }
        "abs_move" | "abs_down" | "abs_up" | "abs_click" => {
            let mon_idx = v.get("monitor").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
            let nx = v
                .get("nx")
                .or_else(|| v.get("x"))
                .or_else(|| v.get("u"))
                .and_then(|x| x.as_f64())
                .unwrap_or(0.5)
                .clamp(0.0, 1.0);
            let ny = v
                .get("ny")
                .or_else(|| v.get("y"))
                .or_else(|| v.get("v"))
                .and_then(|x| x.as_f64())
                .unwrap_or(0.5)
                .clamp(0.0, 1.0);
            if let Some((px, py, ax, ay)) = map_monitor_norm_to_virtual(mon_idx, nx, ny) {
                unsafe {
                    let _ = SetCursorPos(px, py);
                }
                send_mouse_input(
                    ax,
                    ay,
                    0,
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                );
                let btn = v.get("button").and_then(|x| x.as_str()).unwrap_or("left");
                match kind {
                    "abs_down" => {
                        let f = if btn == "right" { MOUSEEVENTF_RIGHTDOWN } else { MOUSEEVENTF_LEFTDOWN };
                        send_mouse_input(0, 0, 0, f);
                    }
                    "abs_up" => {
                        let f = if btn == "right" { MOUSEEVENTF_RIGHTUP } else { MOUSEEVENTF_LEFTUP };
                        send_mouse_input(0, 0, 0, f);
                    }
                    "abs_click" => {
                        let (df, uf) = if btn == "right" {
                            (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
                        } else {
                            (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
                        };
                        send_mouse_input(0, 0, 0, df);
                        send_mouse_input(0, 0, 0, uf);
                    }
                    _ => {}
                }
            }
        }
        "scroll" => {
            let dy = v.get("dy").and_then(|x| x.as_i64()).unwrap_or(0).clamp(-1200, 1200) as i32;
            if dy != 0 {
                send_mouse_input(0, 0, dy as u32, MOUSEEVENTF_WHEEL);
            }
        }
        "text" => {
            if let Some(txt) = v.get("text").and_then(|x| x.as_str()) {
                send_unicode_text(txt);
            }
        }
        "combo" => {
            let c = v.get("combo").and_then(|x| x.as_str()).unwrap_or("");
            if let Some((mods, key)) = parse_key_combo(c) {
                send_vk_combo(&mods, key);
            }
        }
        "key" => {
            let k = v.get("key").and_then(|x| x.as_str()).unwrap_or("");
            if k.contains('+') {
                if let Some((mods, key)) = parse_key_combo(k) {
                    send_vk_combo(&mods, key);
                }
            } else if let Some(code) = parse_virtual_key(k) {
                send_vk_tap(code);
            }
        }
        _ => {}
    }
}

fn parse_virtual_key(name: &str) -> Option<VIRTUAL_KEY> {
    let low = name.trim().to_ascii_lowercase();
    match low.as_str() {
        "left" => Some(VK_LEFT),
        "right" => Some(VK_RIGHT),
        "up" => Some(VK_UP),
        "down" => Some(VK_DOWN),
        "space" => Some(VK_SPACE),
        "esc" | "escape" => Some(VK_ESCAPE),
        "tab" => Some(VK_TAB),
        "enter" | "return" => Some(VK_RETURN),
        "backspace" | "back" => Some(VK_BACK),
        "delete" | "del" => Some(VK_DELETE),
        "home" => Some(VK_HOME),
        "end" => Some(VK_END),
        "pageup" | "pgup" | "prior" => Some(VK_PRIOR),
        "pagedown" | "pgdn" | "next" => Some(VK_NEXT),
        "win" | "meta" | "super" | "lwin" => Some(VK_LWIN),
        "ctrl" | "control" => Some(VK_CONTROL),
        "alt" | "menu" => Some(VK_MENU),
        "shift" => Some(VK_SHIFT),
        "f1" => Some(VIRTUAL_KEY(0x70)),
        "f2" => Some(VIRTUAL_KEY(0x71)),
        "f3" => Some(VIRTUAL_KEY(0x72)),
        "f4" => Some(VIRTUAL_KEY(0x73)),
        "f5" => Some(VK_F5),
        "f6" => Some(VIRTUAL_KEY(0x75)),
        "f7" => Some(VIRTUAL_KEY(0x76)),
        "f8" => Some(VIRTUAL_KEY(0x77)),
        "f9" => Some(VIRTUAL_KEY(0x78)),
        "f10" => Some(VIRTUAL_KEY(0x79)),
        "f11" => Some(VIRTUAL_KEY(0x7A)),
        "f12" => Some(VIRTUAL_KEY(0x7B)),
        s if s.len() == 1 => {
            let b = s.as_bytes()[0];
            if b.is_ascii_alphanumeric() {
                Some(VIRTUAL_KEY(b.to_ascii_uppercase() as u16))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn parse_key_combo(combo: &str) -> Option<(Vec<VIRTUAL_KEY>, VIRTUAL_KEY)> {
    let parts: Vec<&str> = combo
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    let key = parse_virtual_key(parts.last()?)?;
    let mut mods = Vec::with_capacity(parts.len().saturating_sub(1));
    for &m in &parts[..parts.len() - 1] {
        let mv = parse_virtual_key(m)?;
        mods.push(mv);
    }
    Some((mods, key))
}

fn encode_unicode_units(text: &str) -> Vec<u16> {
    let mut out = Vec::new();
    for ch in text.chars().take(4096) {
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            out.push('\r' as u16);
        } else {
            let mut buf = [0u16; 2];
            out.extend_from_slice(ch.encode_utf16(&mut buf));
        }
    }
    out
}

fn send_unicode_text(text: &str) {
    let units = encode_unicode_units(text);
    if units.is_empty() {
        return;
    }
    let mut inputs = Vec::with_capacity(units.len() * 2);
    for u in units {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: u,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: u,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn send_vk_combo(mods: &[VIRTUAL_KEY], key: VIRTUAL_KEY) {
    let mut inputs = Vec::with_capacity((mods.len() + 1) * 2);
    for &vk in mods {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: KEYBD_EVENT_FLAGS(0),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    inputs.push(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS(0),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    });
    inputs.push(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    });
    for &vk in mods.iter().rev() {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn map_monitor_norm_to_virtual(monitor_idx: usize, nx: f64, ny: f64) -> Option<(i32, i32, i32, i32)> {
    let mons = crate::widgets::screen_stream::enumerate_monitors();
    let mon = mons.get(monitor_idx).or_else(|| mons.first())?;
    let px = mon.x as f64 + nx.clamp(0.0, 1.0) * (mon.width.max(1) - 1) as f64;
    let py = mon.y as f64 + ny.clamp(0.0, 1.0) * (mon.height.max(1) - 1) as f64;
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN) as f64;
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN) as f64;
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as f64;
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as f64;
        let ax = (((px - vx) * 65535.0) / (vw - 1.0).max(1.0))
            .round()
            .clamp(0.0, 65535.0) as i32;
        let ay = (((py - vy) * 65535.0) / (vh - 1.0).max(1.0))
            .round()
            .clamp(0.0, 65535.0) as i32;
        Some((px.round() as i32, py.round() as i32, ax, ay))
    }
}

fn send_mouse_input(dx: i32, dy: i32, mouse_data: u32, flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS) {
    let inp = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: mouse_data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        let _ = SendInput(&[inp], std::mem::size_of::<INPUT>() as i32);
    }
}

fn send_vk_tap(vk: VIRTUAL_KEY) {
    let down = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS(0),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let up = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        let _ = SendInput(&[down, up], std::mem::size_of::<INPUT>() as i32);
    }
}

fn stream_fixed_body_to_file(
    stream: &mut TcpStream,
    dst_path: &Path,
    content_len: u64,
    progress: &PhoneProgressState,
    hwnd_raw: usize,
) -> Result<u64, String> {
    let f = File::create(dst_path).map_err(|e| format!("create failed: {e}"))?;
    let mut out = BufWriter::with_capacity(65_536, f);
    let mut buf = [0u8; 65_536];
    let mut rem = content_len;
    let mut written = 0u64;
    let mut last_notify = Instant::now();

    while rem > 0 {
        let want = (rem as usize).min(buf.len());
        match stream.read(&mut buf[..want]) {
            Ok(0) => return Err("unexpected EOF while reading upload".into()),
            Ok(n) => {
                out.write_all(&buf[..n]).map_err(|e| format!("disk write failed: {e}"))?;
                rem -= n as u64;
                written += n as u64;
                if last_notify.elapsed() >= Duration::from_millis(80) {
                    last_notify = Instant::now();
                    if let Ok(mut pg) = progress.lock() {
                        pg.bytes_done = written;
                        pg.updated_tick_ms = now_tick_u64();
                    }
                    post_window_msg(hwnd_raw, WM_APP_PHONE_PROGRESS);
                }
            }
            Err(e) => return Err(format!("socket read failed: {e}")),
        }
    }
    out.flush().map_err(|e| format!("flush failed: {e}"))?;
    Ok(written)
}

fn stream_chunked_body_to_file(
    stream: &mut TcpStream,
    dst_path: &Path,
    progress: &PhoneProgressState,
    hwnd_raw: usize,
) -> Result<u64, String> {
    let f = File::create(dst_path).map_err(|e| format!("create failed: {e}"))?;
    let mut out = BufWriter::with_capacity(65_536, f);
    let mut written = 0u64;
    let mut last_notify = Instant::now();
    let mut buf = [0u8; 65_536];

    loop {
        let mut line = Vec::with_capacity(32);
        let mut b = [0u8; 1];
        loop {
            stream.read_exact(&mut b).map_err(|e| format!("chunk header read failed: {e}"))?;
            line.push(b[0]);
            if line.ends_with(b"\n") || line.len() > 256 {
                break;
            }
        }
        let line_str = String::from_utf8_lossy(&line);
        let size_hex = line_str.trim().split(';').next().unwrap_or("").trim();
        let chunk_sz = u64::from_str_radix(size_hex, 16)
            .map_err(|_| format!("invalid chunk length: {size_hex}"))?;
        if chunk_sz == 0 {
            let mut crlf = [0u8; 2];
            let _ = stream.read_exact(&mut crlf);
            break;
        }
        let mut rem = chunk_sz;
        while rem > 0 {
            let want = (rem as usize).min(buf.len());
            let n = stream.read(&mut buf[..want]).map_err(|e| format!("chunk read failed: {e}"))?;
            if n == 0 {
                return Err("unexpected EOF inside chunk".into());
            }
            out.write_all(&buf[..n]).map_err(|e| format!("disk write failed: {e}"))?;
            rem -= n as u64;
            written += n as u64;
            if last_notify.elapsed() >= Duration::from_millis(80) {
                last_notify = Instant::now();
                if let Ok(mut pg) = progress.lock() {
                    pg.bytes_done = written;
                    pg.updated_tick_ms = now_tick_u64();
                }
                post_window_msg(hwnd_raw, WM_APP_PHONE_PROGRESS);
            }
        }
        let mut crlf = [0u8; 2];
        stream.read_exact(&mut crlf).map_err(|e| format!("chunk CRLF missing: {e}"))?;
    }
    out.flush().map_err(|e| format!("flush failed: {e}"))?;
    Ok(written)
}

#[derive(Debug, Clone, Serialize)]
struct SandboxedFileEntry {
    name: String,
    rel_path: String,
    size: u64,
    modified: u64,
    is_dir: bool,
    ext: String,
}

fn resolve_sandboxed_pc_root(root_name: &str) -> Result<(String, PathBuf), String> {
    let key = root_name.trim().to_ascii_lowercase();
    let base = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or_else(|| "USERPROFILE not set".to_string())?;
    let (norm, known_id, fallback_sub) = match key.as_str() {
        "desktop" => (
            "desktop".to_string(),
            &windows::Win32::UI::Shell::FOLDERID_Desktop,
            base.join("Desktop"),
        ),
        "downloads" => (
            "downloads".to_string(),
            &windows::Win32::UI::Shell::FOLDERID_Downloads,
            base.join("Downloads"),
        ),
        _ => return Err("Invalid root; only desktop or downloads allowed".into()),
    };
    let sub = unsafe {
        match windows::Win32::UI::Shell::SHGetKnownFolderPath(
            known_id,
            windows::Win32::UI::Shell::KNOWN_FOLDER_FLAG(0),
            None,
        ) {
            Ok(pwstr) => {
                let s = pwstr.to_string().unwrap_or_default();
                windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.as_ptr() as *const _));
                let p = PathBuf::from(s);
                if p.is_dir() { p } else { fallback_sub }
            }
            Err(_) => fallback_sub,
        }
    };
    if !sub.is_dir() {
        return Err(format!("{norm} folder unavailable"));
    }
    Ok((norm, sub))
}

fn sanitize_sandboxed_rel_path(rel_path: &str) -> Result<String, String> {
    let clean = rel_path.trim();
    if clean.is_empty() {
        return Ok(String::new());
    }
    if clean.contains('\0')
        || clean.contains(':')
        || clean.starts_with('/')
        || clean.starts_with('\\')
    {
        return Err("Forbidden path characters".into());
    }
    let mut parts: Vec<String> = Vec::new();
    for seg in clean.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err("Path traversal rejected".into());
        }
        parts.push(seg.to_string());
    }
    Ok(parts.join("/"))
}

fn resolve_sandboxed_in_dir(root_dir: &Path, rel_path: &str) -> Result<PathBuf, String> {
    let safe_rel = sanitize_sandboxed_rel_path(rel_path)?;
    let canon_root = fs::canonicalize(root_dir).map_err(|e| format!("Root canonicalize failed: {e}"))?;
    let mut candidate = root_dir.to_path_buf();
    if !safe_rel.is_empty() {
        for seg in safe_rel.split('/') {
            candidate.push(seg);
        }
    }
    let canon_target = fs::canonicalize(&candidate).map_err(|e| format!("Path not found: {e}"))?;
    if !canon_target.starts_with(&canon_root) {
        return Err("Path escapes sandboxed root".into());
    }
    Ok(canon_target)
}

fn resolve_sandboxed_pc_path(root_name: &str, rel_path: &str) -> Result<PathBuf, String> {
    let (_norm, root_dir) = resolve_sandboxed_pc_root(root_name)?;
    resolve_sandboxed_in_dir(&root_dir, rel_path)
}

fn list_sandboxed_pc_dir(
    root_name: &str,
    rel_path: &str,
) -> Result<(String, String, Vec<SandboxedFileEntry>), String> {
    let (norm_root, _) = resolve_sandboxed_pc_root(root_name)?;
    let safe_rel = sanitize_sandboxed_rel_path(rel_path)?;
    let dir_path = resolve_sandboxed_pc_path(&norm_root, &safe_rel)?;
    if !dir_path.is_dir() {
        return Err("Requested path is not a directory".into());
    }
    let mut entries = Vec::new();
    let rd = fs::read_dir(&dir_path).map_err(|e| format!("Cannot read directory: {e}"))?;
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("desktop.ini") || name.eq_ignore_ascii_case("thumbs.db") {
            continue;
        }
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let is_dir = meta.is_dir();
        let size = if is_dir { 0 } else { meta.len() };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let ext = if is_dir {
            String::new()
        } else {
            item.path()
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default()
        };
        let item_rel = if safe_rel.is_empty() {
            name.clone()
        } else {
            format!("{safe_rel}/{name}")
        };
        entries.push(SandboxedFileEntry {
            name,
            rel_path: item_rel,
            size,
            modified,
            is_dir,
            ext,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| b.modified.cmp(&a.modified))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    entries.truncate(200);
    Ok((norm_root, safe_rel, entries))
}

fn stream_file_download(stream: &mut TcpStream, file_path: &Path) {
    let Ok(meta) = fs::metadata(file_path) else {
        let _ = write_json_response(stream, 404, r#"{"ok":false,"error":"file not found"}"#);
        return;
    };
    if !meta.is_file() {
        let _ = write_json_response(stream, 400, r#"{"ok":false,"error":"not a file"}"#);
        return;
    }
    let Ok(mut f) = File::open(file_path) else {
        let _ = write_json_response(stream, 403, r#"{"ok":false,"error":"cannot open file"}"#);
        return;
    };
    let fname = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download.bin")
        .replace('"', "");
    let total = meta.len();
    let hdr = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {total}\r\nContent-Disposition: attachment; filename=\"{fname}\"\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(hdr.as_bytes()).is_err() {
        return;
    }
    let mut buf = [0u8; 64 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if stream.write_all(&buf[..n]).is_err() {
                    return;
                }
            }
            Err(_) => return,
        }
    }
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

fn write_json_response(stream: &mut TcpStream, status: u16, json_body: &str) -> std::io::Result<()> {
    write_binary_response(stream, status, "application/json", json_body.as_bytes())
}

fn write_binary_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let hdr = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(hdr.as_bytes())?;
    stream.write_all(body)?;
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
    Ok(())
}

/// Connects via Smart Hybrid Routing:
/// 1) `phone_lan_ip:phone_port` (400ms fast local Wi-Fi probe),
/// 2) `phone_tailscale_ip:phone_port` (7000ms remote Tailscale fallback).
pub fn connect_phone_hybrid(device: &PairedPhoneDevice) -> Result<(TcpStream, &'static str, String), String> {
    let mut attempts: Vec<(String, Duration, &'static str)> = Vec::new();
    let port = device.phone_port.max(1024);
    if !device.phone_lan_ip.trim().is_empty() {
        attempts.push((
            format!("{}:{}", device.phone_lan_ip.trim(), port),
            Duration::from_millis(400),
            "Local Wi-Fi",
        ));
    }
    if !device.phone_tailscale_ip.trim().is_empty() {
        attempts.push((
            format!("{}:{}", device.phone_tailscale_ip.trim(), port),
            Duration::from_millis(7000),
            "Tailscale",
        ));
    }
    if attempts.is_empty() {
        return Err("No phone LAN or Tailscale IP saved yet. Open Settings -> Phone Drop to pair.".into());
    }

    let mut last_err = String::new();
    for (addr_str, timeout, route_label) in attempts {
        if let Ok(sock_addr) = addr_str.parse::<SocketAddr>() {
            match TcpStream::connect_timeout(&sock_addr, timeout) {
                Ok(stream) => return Ok((stream, route_label, addr_str)),
                Err(e) => {
                    last_err = format!("{route_label} ({addr_str}): {e}");
                }
            }
        }
    }
    Err(if last_err.is_empty() {
        "Paired phone unreachable over Wi-Fi and Tailscale".into()
    } else {
        last_err
    })
}

/// Streams a single local file cleanly in 64KB chunks directly to the paired phone.
pub fn send_file_to_phone_hybrid(
    device: &PairedPhoneDevice,
    token: &str,
    path: &Path,
    mut on_chunk: impl FnMut(u64, u64, &str),
) -> Result<(u64, &'static str), String> {
    let meta = fs::metadata(path).map_err(|e| format!("Cannot read file {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let total_size = meta.len();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file.bin");

    let (mut stream, route_label, host_hdr) = connect_phone_hybrid(device)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(45)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(45)));

    let encoded_name = percent_encode_component(file_name);
    let hdr = format!(
        "POST /upload?name={encoded_name} HTTP/1.1\r\n\
         Host: {host_hdr}\r\n\
         Authorization: Bearer {token}\r\n\
         X-File-Name: {encoded_name}\r\n\
         X-File-Size: {total_size}\r\n\
         X-Pc-Name: {}\r\n\
         Content-Type: application/octet-stream\r\n\
         Content-Length: {total_size}\r\n\
         Connection: close\r\n\r\n",
        percent_encode_component(&detect_pc_name())
    );
    stream
        .write_all(hdr.as_bytes())
        .map_err(|e| format!("Failed sending HTTP header ({route_label}): {e}"))?;

    let f = File::open(path).map_err(|e| format!("Failed opening file: {e}"))?;
    let mut reader = BufReader::with_capacity(65_536, f);
    let mut buf = [0u8; 65_536];
    let mut sent = 0u64;
    let mut last_cb = Instant::now();
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Disk read error: {e}"))?;
        if n == 0 {
            break;
        }
        stream
            .write_all(&buf[..n])
            .map_err(|e| format!("Upload write failed ({route_label}): {e}"))?;
        sent += n as u64;
        if last_cb.elapsed() >= Duration::from_millis(65) || sent == total_size {
            last_cb = Instant::now();
            on_chunk(sent, total_size, route_label);
        }
    }
    let _ = stream.flush();

    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    let status_ok = resp
        .lines()
        .next()
        .is_some_and(|l| l.contains(" 200 ") || l.contains(" 201 "));
    if !status_ok {
        return Err(format!(
            "Phone rejected upload ({route_label}): {}",
            resp.lines().next().unwrap_or("no response")
        ));
    }
    Ok((sent, route_label))
}

pub fn spawn_send_files_to_phone(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    paths: Vec<PathBuf>,
    progress: PhoneProgressState,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchPhoneSend".into())
        .spawn(move || {
            let valid_paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
            if valid_paths.is_empty() {
                update_progress(
                    &progress,
                    hwnd_raw,
                    PhoneTransferProgress {
                        active: false,
                        finished: true,
                        success: false,
                        sending: true,
                        error: Some("No readable files selected".into()),
                        updated_tick_ms: now_tick_u64(),
                        ..Default::default()
                    },
                );
                return;
            }
            let total_all: u64 = valid_paths
                .iter()
                .filter_map(|p| fs::metadata(p).ok().map(|m| m.len()))
                .sum();
            let total_files = valid_paths.len();
            let mut sent_before: u64 = 0;
            let mut last_route = String::from("Local Wi-Fi");
            let mut last_name = String::new();

            for (idx, path) in valid_paths.iter().enumerate() {
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_string();
                last_name = fname.clone();
                update_progress(
                    &progress,
                    hwnd_raw,
                    PhoneTransferProgress {
                        active: true,
                        finished: false,
                        success: false,
                        sending: true,
                        file_name: fname.clone(),
                        phone_name: device.phone_name.clone(),
                        file_idx: idx,
                        total_files,
                        bytes_done: sent_before,
                        total_bytes: total_all,
                        via_route: last_route.clone(),
                        error: None,
                        updated_tick_ms: now_tick_u64(),
                    },
                );

                match send_file_to_phone_hybrid(&device, &token, path, |done, _ftot, route| {
                    last_route = route.to_string();
                    if let Ok(mut pg) = progress.lock() {
                        pg.bytes_done = sent_before + done;
                        pg.via_route = route.to_string();
                        pg.updated_tick_ms = now_tick_u64();
                    }
                    post_window_msg(hwnd_raw, WM_APP_PHONE_PROGRESS);
                }) {
                    Ok((written, route)) => {
                        sent_before += written;
                        last_route = route.to_string();
                        logger::event(&format!(
                            "[phone-drop] sent '{}' ({written} bytes via {route}) -> '{}'",
                            fname, device.phone_name
                        ));
                    }
                    Err(e) => {
                        logger::error(&format!("[phone-drop] failed sending '{}': {e}", fname));
                        update_progress(
                            &progress,
                            hwnd_raw,
                            PhoneTransferProgress {
                                active: false,
                                finished: true,
                                success: false,
                                sending: true,
                                file_name: fname,
                                phone_name: device.phone_name.clone(),
                                file_idx: idx,
                                total_files,
                                bytes_done: sent_before,
                                total_bytes: total_all,
                                via_route: last_route,
                                error: Some(e),
                                updated_tick_ms: now_tick_u64(),
                            },
                        );
                        return;
                    }
                }
            }

            update_progress(
                &progress,
                hwnd_raw,
                PhoneTransferProgress {
                    active: false,
                    finished: true,
                    success: true,
                    sending: true,
                    file_name: last_name,
                    phone_name: device.phone_name,
                    file_idx: total_files.saturating_sub(1),
                    total_files,
                    bytes_done: total_all,
                    total_bytes: total_all,
                    via_route: last_route,
                    error: None,
                    updated_tick_ms: now_tick_u64(),
                },
            );
        })
        .ok();
}

/// Asynchronous lightweight reachability + battery probe (`GET /ping`) to paired Android phone.
pub fn spawn_probe_phone_status(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    pair_mailbox: PhonePairMailbox,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchPhoneProbe".into())
        .spawn(move || {
            let (mut stream, route_label, host_hdr) = match connect_phone_hybrid(&device) {
                Ok(v) => v,
                Err(_) => {
                    if let Ok(mut g) = pair_mailbox.lock() {
                        *g = Some(PhonePairUpdate {
                            device,
                            battery_pct: None,
                            charging: None,
                            plugged_usb: None,
                            via_route: PhoneConnectionRoute::Offline,
                            is_new_pair: false,
                        });
                    }
                    post_window_msg(hwnd_raw, WM_APP_PHONE_PAIR_UPDATE);
                    return;
                }
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let req = format!(
                "GET /ping HTTP/1.1\r\nHost: {host_hdr}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
            );
            let mut raw = String::new();
            let ok = stream.write_all(req.as_bytes()).is_ok()
                && stream.read_to_string(&mut raw).is_ok()
                && raw.lines().next().is_some_and(|l| l.contains(" 200 "));
            let mut updated_dev = device.clone();
            let mut bat = None;
            let mut chg = None;
            let mut usb_plugged = None;
            let route = if ok {
                if let Some((_, body)) = raw.split_once("\r\n\r\n") {
                    if let Ok(v) = serde_json::from_str::<PhoneHelloBody>(body) {
                        if !v.phone_name.trim().is_empty() {
                            updated_dev.phone_name = v.phone_name.trim().to_string();
                        }
                        if !v.lan_ip.trim().is_empty() {
                            updated_dev.phone_lan_ip = v.lan_ip.trim().to_string();
                        }
                        if !v.tailscale_ip.trim().is_empty() {
                            updated_dev.phone_tailscale_ip = v.tailscale_ip.trim().to_string();
                        }
                        bat = v.battery_pct;
                        chg = v.charging;
                        usb_plugged = v.plugged_usb;
                    }
                }
                if route_label == "Tailscale" {
                    PhoneConnectionRoute::Tailscale
                } else {
                    PhoneConnectionRoute::LocalWifi
                }
            } else {
                PhoneConnectionRoute::Offline
            };
            if let Ok(mut g) = pair_mailbox.lock() {
                *g = Some(PhonePairUpdate {
                    device: updated_dev,
                    battery_pct: bat,
                    charging: chg,
                    plugged_usb: usb_plugged,
                    via_route: route,
                    is_new_pair: false,
                });
            }
            post_window_msg(hwnd_raw, WM_APP_PHONE_PAIR_UPDATE);
        })
        .ok();
}

pub fn is_safe_http_url(url: &str) -> bool {
    let u = url.trim();
    if u.is_empty() || u.len() > 2048 {
        return false;
    }
    let low = u.to_ascii_lowercase();
    if !(low.starts_with("http://") || low.starts_with("https://")) {
        return false;
    }
    !u.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '<' || c == '>')
}

pub fn extract_first_http_url(text: &str) -> Option<String> {
    for tok in text.split_whitespace() {
        let cleaned = tok.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | ';'));
        if is_safe_http_url(cleaned) {
            return Some(cleaned.to_string());
        }
    }
    None
}

pub fn open_url_in_default_browser(url: &str) -> Result<(), String> {
    if !is_safe_http_url(url) {
        return Err("Rejected non-HTTP(S) URL".into());
    }
    #[cfg(windows)]
    {
        let op = HSTRING::from("open");
        let file = HSTRING::from(url.trim());
        let rc = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (rc.0 as isize) <= 32 {
            return Err("Failed opening URL in default browser".into());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = url;
        Ok(())
    }
}

pub fn lock_workstation() -> bool {
    #[cfg(windows)]
    unsafe {
        LockWorkStation().is_ok()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub fn sleep_workstation() -> bool {
    unsafe { SetSuspendState(false, false, false) }
}

pub fn turn_off_monitor() {
    unsafe {
        let _ = PostMessageW(
            Some(HWND_BROADCAST),
            WM_SYSCOMMAND,
            WPARAM(SC_MONITORPOWER as usize),
            LPARAM(2),
        );
    }
}

pub fn friendly_phone_display_name(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return "Phone".to_string();
    }
    t.to_string()
}

pub fn send_http_binary_to_phone_hybrid(
    device: &PairedPhoneDevice,
    token: &str,
    method: &str,
    path_and_query: &str,
) -> Result<(u16, Vec<u8>, &'static str), String> {
    let (mut stream, route_label, host_hdr) = connect_phone_hybrid(device)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(12)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(8)));
    let hdr = format!(
        "{method} {path_and_query} HTTP/1.1\r\n\
         Host: {host_hdr}\r\n\
         Authorization: Bearer {token}\r\n\
         Connection: close\r\n\r\n"
    );
    stream
        .write_all(hdr.as_bytes())
        .map_err(|e| format!("Send header failed ({route_label}): {e}"))?;
    let _ = stream.flush();
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| format!("Malformed HTTP response from phone via {route_label}"))?;
    let hdr_txt = String::from_utf8_lossy(&raw[..split]);
    let status_line = hdr_txt.lines().next().unwrap_or("");
    let code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let body = raw[split + 4..].to_vec();
    if !(200..300).contains(&code) {
        return Err(format!("Phone HTTP {code} via {route_label}"));
    }
    Ok((code, body, route_label))
}

pub fn phone_gallery_cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("MyNotch").join("phone_gallery_cache");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn spawn_fetch_phone_gallery(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    mailbox: PhoneGalleryMailbox,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchPhoneGallery".into())
        .spawn(move || {
            let res = fetch_phone_gallery_blocking(&device, &token);
            if let Ok(mut g) = mailbox.lock() {
                *g = Some(res);
            }
            post_window_msg(hwnd_raw, WM_APP_PHONE_GALLERY_READY);
        })
        .ok();
}

fn fetch_phone_gallery_blocking(device: &PairedPhoneDevice, token: &str) -> PhoneGalleryFetchResult {
    let (_, resp_body, _) = match send_http_to_phone_hybrid(
        device,
        token,
        "GET",
        "/recent-photos?limit=12",
        "application/json",
        "",
        &[],
    ) {
        Ok(v) => v,
        Err(e) => {
            return PhoneGalleryFetchResult {
                items: Err(e),
                permission_granted: true,
            };
        }
    };
    let parsed: serde_json::Value = match serde_json::from_str(&resp_body) {
        Ok(v) => v,
        Err(e) => {
            return PhoneGalleryFetchResult {
                items: Err(format!("Invalid gallery JSON: {e}")),
                permission_granted: true,
            };
        }
    };
    let perm = parsed
        .get("permission_granted")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let arr = parsed
        .get("photos")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut items = Vec::with_capacity(arr.len());
    for entry in arr.into_iter().take(12) {
        let id = entry.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        if id == 0 {
            continue;
        }
        let name = entry
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("photo.jpg")
            .to_string();
        let mime = entry
            .get("mime")
            .and_then(|v| v.as_str())
            .unwrap_or("image/jpeg")
            .to_string();
        let size_bytes = entry.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let date_sec = entry.get("date").and_then(|v| v.as_u64()).unwrap_or(0);
        let thumb_bytes = send_http_binary_to_phone_hybrid(
            device,
            token,
            "GET",
            &format!("/photo-thumb?id={id}&size=240"),
        )
        .map(|(_, b, _)| b)
        .unwrap_or_default();
        items.push(PhoneGalleryItem {
            id,
            name,
            mime,
            size_bytes,
            date_sec,
            thumb_bytes,
        });
    }
    PhoneGalleryFetchResult {
        items: Ok(items),
        permission_granted: perm,
    }
}

pub fn download_phone_photo_cached(
    device: &PairedPhoneDevice,
    token: &str,
    photo_id: u64,
    file_name: &str,
) -> Result<PathBuf, String> {
    let clean = sanitize_upload_name(file_name);
    let path = phone_gallery_cache_dir().join(format!("{photo_id}_{clean}"));
    if path.exists() && fs::metadata(&path).map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(path);
    }
    let (_, bytes, _) = send_http_binary_to_phone_hybrid(
        device,
        token,
        "GET",
        &format!("/photo-full?id={photo_id}"),
    )?;
    if bytes.is_empty() {
        return Err("Phone returned empty photo".into());
    }
    fs::write(&path, bytes).map_err(|e| format!("Cache write failed: {e}"))?;
    Ok(path)
}

pub fn spawn_download_phone_photo(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    photo_id: u64,
    file_name: String,
    action: PhonePhotoAction,
    mailbox: PhonePhotoMailbox,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchPhonePhotoDl".into())
        .spawn(move || {
            let result = download_phone_photo_cached(&device, &token, photo_id, &file_name);
            if let Ok(mut g) = mailbox.lock() {
                *g = Some(PhonePhotoDownloadResult { action, result });
            }
            post_window_msg(hwnd_raw, WM_APP_PHONE_PHOTO_READY);
        })
        .ok();
}

pub fn spawn_reply_phone_notification(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    reply_key: String,
    reply_text: String,
    mailbox: PhoneReplyMailbox,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchPhoneReply".into())
        .spawn(move || {
            let body = serde_json::json!({
                "reply_key": reply_key,
                "text": reply_text,
            })
            .to_string();
            let result = match send_http_to_phone_hybrid(
                &device,
                &token,
                "POST",
                "/reply-notification",
                "application/json",
                "",
                body.as_bytes(),
            ) {
                Ok((_, _, route)) => Ok(route.to_string()),
                Err(e) => Err(e),
            };
            if let Ok(mut g) = mailbox.lock() {
                *g = Some(PhoneReplyResult { result });
            }
            post_window_msg(hwnd_raw, WM_APP_PHONE_REPLY_DONE);
        })
        .ok();
}

pub fn send_http_to_phone_hybrid(
    device: &PairedPhoneDevice,
    token: &str,
    method: &str,
    path_and_query: &str,
    content_type: &str,
    extra_headers: &str,
    body: &[u8],
) -> Result<(u16, String, &'static str), String> {
    let (mut stream, route_label, host_hdr) = connect_phone_hybrid(device)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(12)));
    let hdr = format!(
        "{method} {path_and_query} HTTP/1.1\r\n\
         Host: {host_hdr}\r\n\
         Authorization: Bearer {token}\r\n\
         X-Pc-Name: {}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         {extra_headers}Connection: close\r\n\r\n",
        percent_encode_component(&detect_pc_name()),
        body.len()
    );
    stream
        .write_all(hdr.as_bytes())
        .map_err(|e| format!("Send header failed ({route_label}): {e}"))?;
    if !body.is_empty() {
        stream
            .write_all(body)
            .map_err(|e| format!("Send body failed ({route_label}): {e}"))?;
    }
    let _ = stream.flush();
    let mut raw = String::new();
    let _ = stream.read_to_string(&mut raw);
    let status_line = raw.lines().next().unwrap_or("");
    let code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let resp_body = raw
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_string())
        .unwrap_or_default();
    if !(200..300).contains(&code) {
        return Err(format!("Phone HTTP {code} via {route_label}"));
    }
    Ok((code, resp_body, route_label))
}

fn spawn_phone_continuity_action(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    continuity_mailbox: PhoneContinuityMailbox,
    thread_name: &str,
    method: &'static str,
    path_and_query: String,
    content_type: &'static str,
    extra_headers: String,
    body: Vec<u8>,
    ok_title: String,
    err_prefix: &'static str,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name(thread_name.into())
        .spawn(move || {
            let ev = match send_http_to_phone_hybrid(
                &device,
                &token,
                method,
                &path_and_query,
                content_type,
                &extra_headers,
                &body,
            ) {
                Ok((_, _, route)) => {
                    logger::event(&format!("[continuity] {ok_title} via {route}"));
                    ContinuityEvent::StatusToast {
                        title: ok_title,
                        subtitle: format!("via {route}"),
                        is_error: false,
                    }
                }
                Err(e) => {
                    logger::warn(&format!("[continuity] {err_prefix}: {e}"));
                    ContinuityEvent::StatusToast {
                        title: err_prefix.to_string(),
                        subtitle: e,
                        is_error: true,
                    }
                }
            };
            push_continuity_event(&continuity_mailbox, hwnd_raw, ev);
        })
        .ok();
}

pub fn spawn_send_clipboard_text_to_phone(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    text: String,
    continuity_mailbox: PhoneContinuityMailbox,
    quiet_toast: bool,
) {
    let payload = serde_json::json!({
        "text": text,
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    if quiet_toast {
        std::thread::Builder::new()
            .name("MyNotchClipAutoSync".into())
            .spawn(move || {
                let _ = send_http_to_phone_hybrid(
                    &device,
                    &token,
                    "POST",
                    "/clipboard",
                    "application/json",
                    "",
                    &payload,
                );
            })
            .ok();
        return;
    }
    let phone = device.phone_name.clone();
    spawn_phone_continuity_action(
        hwnd,
        device,
        token,
        continuity_mailbox,
        "MyNotchClipSend",
        "POST",
        "/clipboard".into(),
        "application/json",
        String::new(),
        payload,
        format!("Sent clipboard to {phone}"),
        "Clipboard sync failed",
    );
}

pub fn looks_like_binary_clipboard_garbage(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if s.contains('\0') {
        return true;
    }
    let trimmed = s.trim_start();
    if trimmed.starts_with("\u{FFFD}PNG")
        || trimmed.starts_with("\u{FFFD}\u{FFFD}\u{FFFD}")
        || trimmed.starts_with("GIF87a")
        || trimmed.starts_with("GIF89a")
        || s.as_bytes().starts_with(b"\x89PNG")
        || s.as_bytes().starts_with(b"\xFF\xD8\xFF")
    {
        return true;
    }
    let mut total = 0usize;
    let mut bad = 0usize;
    for ch in s.chars().take(128) {
        total += 1;
        if ch == '\u{FFFD}' || ((ch as u32) < 0x20 && ch != '\r' && ch != '\n' && ch != '\t') {
            bad += 1;
        }
    }
    total >= 4 && bad * 8 > total
}

pub fn clipboard_fingerprint_sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn detect_clipboard_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\xFF\xD8\xFF") {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/png"
    }
}

pub fn spawn_send_clipboard_image_to_phone(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    file_name: String,
    bytes: Vec<u8>,
    continuity_mailbox: PhoneContinuityMailbox,
    quiet_toast: bool,
) {
    let enc_name = percent_encode_component(&file_name);
    let path = format!("/clipboard?type=image&name={enc_name}");
    let mime = detect_clipboard_image_mime(&bytes);
    let extra = "X-Clipboard-Type: image\r\n".to_string();
    if quiet_toast {
        std::thread::Builder::new()
            .name("MyNotchClipImgAutoSync".into())
            .spawn(move || {
                let _ = send_http_to_phone_hybrid(
                    &device,
                    &token,
                    "POST",
                    &path,
                    mime,
                    &extra,
                    &bytes,
                );
            })
            .ok();
        return;
    }
    let phone = device.phone_name.clone();
    spawn_phone_continuity_action(
        hwnd,
        device,
        token,
        continuity_mailbox,
        "MyNotchClipImgSend",
        "POST",
        path,
        mime,
        extra,
        bytes,
        format!("Sent image to {phone}"),
        "Image sync failed",
    );
}

pub fn spawn_open_url_on_phone(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    url: String,
    continuity_mailbox: PhoneContinuityMailbox,
) {
    let payload = serde_json::json!({
        "url": url,
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    let phone = device.phone_name.clone();
    spawn_phone_continuity_action(
        hwnd,
        device,
        token,
        continuity_mailbox,
        "MyNotchUrlHandoff",
        "POST",
        "/open-url".into(),
        "application/json",
        String::new(),
        payload,
        format!("Opened link on {phone}"),
        "Link handoff failed",
    );
}

pub fn spawn_request_continuity_camera(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    target_ai: bool,
    continuity_mailbox: PhoneContinuityMailbox,
) {
    let target = if target_ai { "ai" } else { "shelf" };
    let payload = serde_json::json!({
        "target": target,
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    let phone = device.phone_name.clone();
    spawn_phone_continuity_action(
        hwnd,
        device,
        token,
        continuity_mailbox,
        "MyNotchContCamera",
        "POST",
        "/continuity-camera".into(),
        "application/json",
        String::new(),
        payload,
        format!("Camera opened on {phone}"),
        "Continuity Camera failed",
    );
}

pub fn spawn_ring_phone(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    continuity_mailbox: PhoneContinuityMailbox,
) {
    let payload = serde_json::json!({
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    let phone = device.phone_name.clone();
    spawn_phone_continuity_action(
        hwnd,
        device,
        token,
        continuity_mailbox,
        "MyNotchRingPhone",
        "POST",
        "/ring".into(),
        "application/json",
        String::new(),
        payload,
        format!("Ringing {phone} (Find My Phone)"),
        "Find My Phone failed",
    );
}

pub fn spawn_sync_focus_dnd(
    device: PairedPhoneDevice,
    token: String,
    active: bool,
) {
    let payload = serde_json::json!({
        "active": active,
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    std::thread::Builder::new()
        .name("MyNotchFocusDndSync".into())
        .spawn(move || {
            let _ = send_http_to_phone_hybrid(
                &device,
                &token,
                "POST",
                "/dnd",
                "application/json",
                "",
                &payload,
            );
        })
        .ok();
}

pub fn launch_add_firewall_rule(port: u16) -> Result<(), String> {
    #[cfg(windows)]
    {
        let args = format!(
            "/c netsh advfirewall firewall delete rule name=\"MyNotch Phone Drop\" >nul 2>&1 & \
             netsh advfirewall firewall delete rule name=\"MyNotch Phone Drop UDP\" >nul 2>&1 & \
             netsh advfirewall firewall add rule name=\"MyNotch Phone Drop\" dir=in action=allow profile=domain,private,public protocol=TCP localport={port} & \
             netsh advfirewall firewall add rule name=\"MyNotch Phone Drop UDP\" dir=in action=allow profile=domain,private,public protocol=UDP localport={port}"
        );
        let op = HSTRING::from("runas");
        let file = HSTRING::from("cmd.exe");
        let params = HSTRING::from(args.as_str());
        let rc = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR(params.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (rc.0 as isize) <= 32 {
            return Err("Firewall elevation cancelled or denied".into());
        }
        logger::event(&format!("[phone-drop] requested Windows Firewall allow rule for port {port}"));
    }
    Ok(())
}

// =================================================================================================
// Legacy E2E Temporary QR Server + Windows Share / Bluetooth (Preserved as secondary fallback)
// =================================================================================================

pub struct PhoneDropServer {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    pub url: String,
    pub qr_matrix: Vec<Vec<bool>>,
    #[allow(dead_code)]
    pub file_path: PathBuf,
    pub file_name: String,
}

impl PhoneDropServer {
    #[cfg(test)]
    pub fn start(
        hwnd: HWND,
        file_path: PathBuf,
        mailbox: PhoneDropMailbox,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind("0.0.0.0:0")
            .map_err(|e| format!("Failed binding LAN server: {e}"))?;
        let _ = listener.set_nonblocking(true);
        let port = listener
            .local_addr()
            .map_err(|e| format!("local_addr failed: {e}"))?
            .port();
        let ip = detect_lan_ip().unwrap_or_else(|| "127.0.0.1".to_string());
        let token = generate_short_token();
        let url = format!("http://{ip}:{port}/d/{token}");
        let qr_matrix = encode_qr(&url).ok_or_else(|| "URL too long for QR".to_string())?;
        let file_name = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let fp_bg = file_path.clone();
        let fn_bg = file_name.clone();
        let tok_bg = token.clone();
        let hwnd_raw = hwnd.0 as usize;

        logger::event(&format!(
            "[phone-drop] started LAN HTTP server at {} for '{}'",
            url, fn_bg
        ));

        let handle = std::thread::Builder::new()
            .name("MyNotchPhoneDrop".to_string())
            .spawn(move || {
                let started = Instant::now();
                let timeout = Duration::from_secs(300);
                while !stop_bg.load(Ordering::Relaxed) && started.elapsed() < timeout {
                    match listener.accept() {
                        Ok((stream, _addr)) => {
                            let fp = fp_bg.clone();
                            let fnm = fn_bg.clone();
                            let tok = tok_bg.clone();
                            let mb = mailbox.clone();
                            std::thread::spawn(move || {
                                handle_http_client(stream, hwnd_raw, &tok, &fp, &fnm, &mb);
                            });
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(45));
                        }
                        Err(_) => break,
                    }
                }
                logger::info("[phone-drop] LAN HTTP server stopped");
            })
            .ok();

        Ok(Self {
            stop,
            handle,
            url,
            qr_matrix,
            file_path,
            file_name,
        })
    }

    pub fn stop_now(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PhoneDropServer {
    fn drop(&mut self) {
        self.stop_now();
    }
}

pub fn launch_bluetooth_send(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("Selected file no longer exists on disk".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("fsquirt.exe")
            .arg("-send")
            .arg(path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Could not open Windows Bluetooth transfer: {e}"))?;
        logger::event(&format!(
            "[phone-drop] launched fsquirt.exe Bluetooth transfer for '{}'",
            path.display()
        ));
    }
    #[cfg(not(windows))]
    {
        return Err("Bluetooth send is only supported on Windows".into());
    }
    #[allow(unreachable_code)]
    Ok(())
}

static LAST_SHARE_TOKEN: OnceLock<Mutex<Option<(isize, i64)>>> = OnceLock::new();

/// Invokes the native Windows Share dialog (`IDataTransferManagerInterop`) for the selected Shelf file.
pub fn launch_windows_share(hwnd: HWND, path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("Selected file no longer exists on disk".into());
    }
    if hwnd.0.is_null() {
        return Err("Window handle is invalid for Windows Share".into());
    }

    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw_str = canonical.to_string_lossy();
    let clean_path = raw_str
        .strip_prefix(r"\\?\")
        .unwrap_or(&raw_str)
        .to_string();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Shared File")
        .to_string();

    unsafe {
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
    }

    if !DataTransferManager::IsSupported().unwrap_or(false) {
        return Err("Windows Share Sheet is not supported in this session".into());
    }

    let interop: IDataTransferManagerInterop =
        windows_core::factory::<DataTransferManager, IDataTransferManagerInterop>()
            .map_err(|e| format!("DataTransferManager interop unavailable: {e}"))?;
    let dtm: DataTransferManager = unsafe { interop.GetForWindow(hwnd) }
        .map_err(|e| format!("GetForWindow failed for Share UI: {e}"))?;

    let token_slot = LAST_SHARE_TOKEN.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = token_slot.lock() {
        if let Some((prev_hwnd, prev_tok)) = guard.take() {
            if prev_hwnd == hwnd.0 as isize {
                let _ = dtm.RemoveDataRequested(prev_tok);
            }
        }
    }

    let path_for_handler = clean_path.clone();
    let name_for_handler = file_name.clone();
    let handler = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(
        move |_sender, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let request = args.Request()?;
            let deferral = request.GetDeferral()?;
            let p_str = path_for_handler.clone();
            let f_name = name_for_handler.clone();
            std::thread::Builder::new()
                .name("MyNotchWinShare".to_string())
                .spawn(move || {
                    unsafe {
                        let _ = RoInitialize(RO_INIT_MULTITHREADED);
                    }
                    let res = (|| -> windows_core::Result<()> {
                        let storage_file =
                            StorageFile::GetFileFromPathAsync(&HSTRING::from(p_str.as_str()))?
                                .join()?;
                        let item: IStorageItem = storage_file.cast()?;
                        let iterable = IIterable::<IStorageItem>::from(vec![Some(item)]);

                        let data = request.Data()?;
                        let props = data.Properties()?;
                        props.SetTitle(&HSTRING::from(f_name.as_str()))?;
                        props.SetDescription(&HSTRING::from("Shared from Nens Shelf"))?;
                        data.SetStorageItems(&iterable, true)?;
                        Ok(())
                    })();
                    if let Err(e) = res {
                        logger::error(&format!(
                            "[windows-share] failed preparing storage item: {e}"
                        ));
                    }
                    let _ = deferral.Complete();
                })
                .ok();
            Ok(())
        },
    );

    let tok = dtm
        .DataRequested(&handler)
        .map_err(|e| format!("Registering DataRequested failed: {e}"))?;
    if let Ok(mut guard) = token_slot.lock() {
        *guard = Some((hwnd.0 as isize, tok));
    }

    unsafe {
        let _ = SetForegroundWindow(hwnd);
        interop
            .ShowShareUIForWindow(hwnd)
            .map_err(|e| format!("ShowShareUIForWindow failed: {e}"))?;
    }
    logger::event(&format!(
        "[windows-share] opened Windows Share Sheet for '{}'",
        file_name
    ));
    Ok(())
}

// =================================================================================================
// Network Adapter Enumeration (Wi-Fi/Ethernet LAN + Tailscale CGNAT 100.64.0.0/10)
// =================================================================================================

pub fn detect_pc_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Nens-PC".into())
}

pub(crate) fn is_virtual_or_vpn_adapter_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const BLOCKED: &[&str] = &[
        "vethernet",
        "hyper-v",
        "wsl",
        "virtualbox",
        "vmware",
        "vbox",
        "docker",
        "wireguard",
        "zerotier",
        "tailscale",
        "openvpn",
        "nordlynx",
        "proton",
        "cloudflare",
        "hamachi",
        "radmin",
        "loopback",
        "npcap",
        "bluetooth",
        "teredo",
        "6to4",
        "isatap",
        "pseudo",
        "tap-",
        "wintun",
        "tunnel",
        "vpn",
    ];
    BLOCKED.iter().any(|pat| lower.contains(pat))
}

pub(crate) fn is_tailscale_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

fn is_usable_lan_ipv4(ip: Ipv4Addr) -> bool {
    if ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
    {
        return false;
    }
    let o = ip.octets();
    if is_tailscale_ipv4(ip) {
        return false;
    }
    if o[0] == 198 && (o[1] == 18 || o[1] == 19) {
        return false;
    }
    true
}

fn score_lan_candidate(ip: Ipv4Addr, if_type: u32, friendly: &str, has_gateway: bool) -> i32 {
    let mut score = 0i32;
    if has_gateway {
        score += 35;
    }
    match if_type {
        71 => score += 45,
        6 => score += 35,
        _ => score += 5,
    }
    let lower = friendly.to_ascii_lowercase();
    if lower.contains("wi-fi") || lower.contains("wifi") || lower.contains("wlan") {
        score += 12;
    } else if lower.contains("ethernet") {
        score += 6;
    }
    let o = ip.octets();
    if o[0] == 192 && o[1] == 168 {
        score += 50;
    } else if o[0] == 10 {
        score += 40;
    } else if o[0] == 172 && (16..=31).contains(&o[1]) {
        score += 22;
    } else {
        score += 5;
    }
    score
}

unsafe fn pwstr_to_string(p: windows_core::PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *p.0.add(len) != 0 && len < 512 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len))
}

fn scan_ipv4_adapters() -> (Option<String>, Option<String>) {
    let mut best_lan: Option<(i32, String)> = None;
    let mut best_ts: Option<(i32, String)> = None;
    let mut seen_ips: HashSet<Ipv4Addr> = HashSet::new();

    unsafe {
        let flags =
            GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut buf_len = 16_384u32;
        let mut buf: Vec<u8> = vec![0u8; buf_len as usize];
        for _ in 0..3 {
            let ret = GetAdaptersAddresses(
                AF_INET.0 as u32,
                flags,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut buf_len,
            );
            if ret == NO_ERROR.0 {
                let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
                while !cur.is_null() {
                    let ad = &*cur;
                    if ad.OperStatus == IfOperStatusUp && ad.IfType != 24 {
                        let friendly = pwstr_to_string(ad.FriendlyName);
                        let desc = pwstr_to_string(ad.Description);
                        let ts_named = friendly.to_ascii_lowercase().contains("tailscale")
                            || desc.to_ascii_lowercase().contains("tailscale");
                        let vpn_other = is_virtual_or_vpn_adapter_name(&friendly)
                            || is_virtual_or_vpn_adapter_name(&desc);
                        let has_gw = !ad.FirstGatewayAddress.is_null();

                        let mut ua = ad.FirstUnicastAddress;
                        while !ua.is_null() {
                            let ua_ref = &*ua;
                            let sa = ua_ref.Address.lpSockaddr;
                            if !sa.is_null() && (*sa).sa_family == AF_INET {
                                let sa_in = &*(sa as *const SOCKADDR_IN);
                                let bytes = sa_in.sin_addr.S_un.S_addr.to_ne_bytes();
                                let ipv4 = Ipv4Addr::from(bytes);
                                if seen_ips.insert(ipv4) {
                                    if is_tailscale_ipv4(ipv4) {
                                        let sc = if ts_named { 100 } else { 40 };
                                        if best_ts.as_ref().map_or(true, |(b, _)| sc > *b) {
                                            best_ts = Some((sc, ipv4.to_string()));
                                        }
                                    } else if ad.IfType != 131
                                        && !vpn_other
                                        && is_usable_lan_ipv4(ipv4)
                                    {
                                        let sc = score_lan_candidate(
                                            ipv4,
                                            ad.IfType,
                                            &friendly,
                                            has_gw,
                                        );
                                        if best_lan.as_ref().map_or(true, |(b, _)| sc > *b) {
                                            best_lan = Some((sc, ipv4.to_string()));
                                        }
                                    }
                                }
                            }
                            ua = ua_ref.Next;
                        }
                    }
                    cur = ad.Next;
                }
                break;
            } else if ret == ERROR_BUFFER_OVERFLOW.0 && buf_len <= 1024 * 1024 {
                buf.resize(buf_len as usize, 0);
            } else {
                break;
            }
        }
    }

    let lan = best_lan.map(|(_, ip)| ip).or_else(|| {
        let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
        sock.connect("8.8.8.8:80").ok()?;
        match sock.local_addr().ok()?.ip() {
            IpAddr::V4(v4) if is_usable_lan_ipv4(v4) => Some(v4.to_string()),
            _ => None,
        }
    });
    let ts = best_ts.map(|(_, ip)| ip);
    (lan, ts)
}

pub fn detect_lan_ip() -> Option<String> {
    scan_ipv4_adapters().0
}

pub fn detect_tailscale_ip() -> Option<String> {
    scan_ipv4_adapters().1
}

// =================================================================================================
// Utilities
// =================================================================================================

fn post_window_msg(hwnd_raw: usize, msg: u32) {
    if hwnd_raw != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd_raw as _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

fn update_progress(progress: &PhoneProgressState, hwnd_raw: usize, val: PhoneTransferProgress) {
    if let Ok(mut g) = progress.lock() {
        *g = val;
    }
    post_window_msg(hwnd_raw, WM_APP_PHONE_PROGRESS);
}

fn now_tick_u64() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn unique_receive_path(dir: &Path, clean_name: &str) -> PathBuf {
    let candidate = dir.join(clean_name);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(clean_name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = p.extension().and_then(|e| e.to_str());
    for i in 1..=999 {
        let alt = match ext {
            Some(ex) if !ex.is_empty() => format!("{stem} ({i}).{ex}"),
            _ => format!("{stem} ({i})"),
        };
        let path = dir.join(alt);
        if !path.exists() {
            return path;
        }
    }
    dir.join(format!("{}_{clean_name}", now_tick_u64()))
}

#[cfg(test)]
fn generate_short_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(987654321);
    let pid = std::process::id() as u64;
    let mut v = nanos ^ (pid.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    const ALPHA: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut s = String::with_capacity(8);
    for _ in 0..8 {
        v = v.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        s.push(ALPHA[((v >> 32) as usize) % ALPHA.len()] as char);
    }
    s
}

#[cfg(test)]
fn drops_dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("mynotch_test_drops_{}", std::process::id()));
    let _ = fs::create_dir_all(&d);
    d
}

#[cfg(test)]
fn handle_http_client(
    mut stream: TcpStream,
    hwnd_raw: usize,
    token: &str,
    file_path: &Path,
    file_name: &str,
    mailbox: &PhoneDropMailbox,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut hdr_buf = Vec::with_capacity(2048);
    let mut byte = [0u8; 1];
    let mut found_end = false;
    while hdr_buf.len() < 16_384 {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                hdr_buf.push(byte[0]);
                if hdr_buf.ends_with(b"\r\n\r\n") {
                    found_end = true;
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if !found_end {
        return;
    }

    let hdr_str = String::from_utf8_lossy(&hdr_buf);
    let mut lines = hdr_str.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    let mut content_len = 0usize;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }

    let (path_only, query) = target.split_once('?').unwrap_or((target, ""));

    if method == "GET" && path_only == format!("/d/{token}") {
        let size_str = fs::metadata(file_path)
            .map(|m| format_human_bytes(m.len()))
            .unwrap_or_else(|_| "Ready".into());
        let escaped_name = html_escape(file_name);
        let html = format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Nens Drop</title>
<style>
body{{margin:0;min-height:100vh;background:#0c0c0e;color:#f5f5f7;font-family:-apple-system,BlinkMacSystemFont,"SF Pro Display",sans-serif;display:flex;align-items:center;justify-content:center;padding:24px}}
.card{{width:100%;max-width:420px;background:rgba(255,255,255,0.06);border:1px solid rgba(255,255,255,0.12);border-radius:26px;padding:28px;backdrop-filter:blur(24px);box-shadow:0 24px 60px rgba(0,0,0,0.6)}}
h1{{margin:0 0 6px;font-size:20px;font-weight:600}}
.meta{{color:rgba(255,255,255,0.6);font-size:14px;margin-bottom:22px;word-break:break-all}}
.btn{{display:block;text-align:center;background:#fff;color:#0c0c0e;text-decoration:none;font-weight:600;padding:14px 18px;border-radius:16px;font-size:15px}}
.sep{{height:1px;background:rgba(255,255,255,0.1);margin:24px 0}}
.upbtn{{display:block;width:100%;background:rgba(255,255,255,0.12);color:#fff;border:1px solid rgba(255,255,255,0.16);border-radius:16px;padding:14px;font-size:15px;font-weight:500;cursor:pointer}}
#st{{margin-top:12px;font-size:13px;color:rgba(167,243,208,0.9);min-height:18px}}
</style></head><body><div class="card">
<h1>{escaped_name}</h1>
<div class="meta">{size_str} · Nens LAN Drop</div>
<a class="btn" href="/file/{token}" download>Download to Phone</a>
<div class="sep"></div>
<h1 style="font-size:17px">Send File to PC Shelf</h1>
<div class="meta">Upload photos, PDFs, or videos directly into Nens</div>
<input id="fi" type="file" multiple style="display:none">
<button class="upbtn" onclick="document.getElementById('fi').click()">Choose Files from Phone</button>
<div id="st"></div>
</div><script>
const fi=document.getElementById('fi'),st=document.getElementById('st');
fi.onchange=async()=>{{
  for(const f of fi.files){{
    st.textContent='Sending '+f.name+'...';
    const r=await fetch('/raw/{token}?name='+encodeURIComponent(f.name),{{method:'POST',body:f}});
    st.textContent=r.ok?('Sent '+f.name+' to Shelf ✓'):'Upload failed';
  }}
}};
</script></body></html>"#
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(resp.as_bytes());
    } else if method == "GET" && path_only == format!("/file/{token}") {
        if let (Ok(mut f), Ok(meta)) = (File::open(file_path), fs::metadata(file_path)) {
            let safe_fn = file_name.replace(['"', '\\', '\r', '\n'], "_");
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{safe_fn}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                meta.len()
            );
            if stream.write_all(hdr.as_bytes()).is_ok() {
                let mut buf = [0u8; 65_536];
                while let Ok(n) = f.read(&mut buf) {
                    if n == 0 || stream.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
            logger::event(&format!("[phone-drop] served '{}' to phone over LAN", file_name));
        } else {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    } else if method == "POST" && path_only == format!("/raw/{token}") && content_len <= 256 * 1024 * 1024 {
        let raw_name = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("name="))
            .unwrap_or("phone_upload.bin");
        let clean_name = sanitize_upload_name(&percent_decode(raw_name));
        let dst_path = unique_receive_path(&drops_dir(), &clean_name);
        if let Ok(mut out) = File::create(&dst_path) {
            let mut rem = content_len;
            let mut buf = [0u8; 32_768];
            let mut ok = true;
            while rem > 0 {
                let to_read = rem.min(buf.len());
                match stream.read(&mut buf[..to_read]) {
                    Ok(0) => {
                        ok = false;
                        break;
                    }
                    Ok(n) => {
                        if out.write_all(&buf[..n]).is_err() {
                            ok = false;
                            break;
                        }
                        rem -= n;
                    }
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let _ = out.flush();
                if let Ok(mut g) = mailbox.lock() {
                    g.push(ReceivedPhoneFile {
                        path: dst_path.clone(),
                        file_name: clean_name,
                        phone_name: "Phone".into(),
                        size_bytes: content_len as u64,
                        via_route: "Local Wi-Fi".into(),
                    });
                }
                post_window_msg(hwnd_raw, WM_APP_PHONE_DROP_FILE);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK");
                return;
            }
        }
        let _ = stream.write_all(b"HTTP/1.1 500 Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    } else {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
}

fn sanitize_upload_name(s: &str) -> String {
    let base = Path::new(s)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("upload.bin");
    let clean: String = base
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            _ => c,
        })
        .collect();
    if clean.is_empty() {
        "upload.bin".into()
    } else {
        clean
    }
}

fn percent_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn format_human_bytes(b: u64) -> String {
    if b >= 1_073_741_824 {
        format!("{:.2} GB", b as f64 / 1_073_741_824.0)
    } else if b >= 1_048_576 {
        format!("{:.1} MB", b as f64 / 1_048_576.0)
    } else if b >= 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else {
        format!("{b} B")
    }
}

// =================================================================================================
// Standard ISO/IEC 18004 QR Code Encoder (`qrcode` crate)
// =================================================================================================

pub fn encode_qr(text: &str) -> Option<Vec<Vec<bool>>> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::L).ok()?;
    let n = code.width();
    let colors = code.into_colors();
    let mut grid = Vec::with_capacity(n);
    for r in 0..n {
        let mut row = Vec::with_capacity(n);
        for c in 0..n {
            row.push(colors[r * n + c] == qrcode::Color::Dark);
        }
        grid.push(row);
    }
    Some(grid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_qr_matrix_with_valid_finders_for_lan_url() {
        let m = encode_qr("http://192.168.1.42:54321/d/A7K9M2P4").expect("QR encoding failed");
        let n = m.len();
        assert_eq!(n, 29);
        assert_eq!(m[0].len(), n);
        assert!(m[0][0] && m[3][3] && m[6][6] && !m[1][1]);
        assert!(m[0][n - 1] && m[3][n - 4] && !m[1][n - 2]);
        assert!(m[n - 1][0] && m[n - 4][3] && !m[n - 2][1]);

        let cfg = PhoneDropConfig {
            pair_token: crate::config::generate_pairing_token_256(),
            listen_port: 47821,
            receive_dir: String::new(),
            paired_device: None,
            ..Default::default()
        };
        let (pair_json, pair_qr) = build_pairing_qr_payload(&cfg);
        assert!(pair_json.contains("\"token\""));
        assert!(pair_json.contains("47821"));
        assert!(pair_qr.is_some());
    }

    #[test]
    fn filters_virtual_vpn_and_prefers_real_wifi_lan_ip() {
        assert!(is_virtual_or_vpn_adapter_name("vEthernet (WSL (Hyper-V firewall))"));
        assert!(is_virtual_or_vpn_adapter_name("VMware Virtual Ethernet Adapter for VMnet8"));
        assert!(is_virtual_or_vpn_adapter_name("Tailscale Tunnel"));
        assert!(is_virtual_or_vpn_adapter_name("WireGuard Tunnel"));
        assert!(!is_virtual_or_vpn_adapter_name("Wi-Fi"));
        assert!(!is_virtual_or_vpn_adapter_name("Ethernet"));

        assert!(!is_usable_lan_ipv4(Ipv4Addr::new(127, 0, 0, 1)));
        assert!(!is_usable_lan_ipv4(Ipv4Addr::new(169, 254, 10, 4)));
        assert!(!is_usable_lan_ipv4(Ipv4Addr::new(100, 100, 12, 3)));
        assert!(is_tailscale_ipv4(Ipv4Addr::new(100, 94, 172, 96)));
        assert!(is_tailscale_ipv4(Ipv4Addr::new(100, 100, 97, 4)));
        assert!(is_usable_lan_ipv4(Ipv4Addr::new(192, 168, 1, 25)));

        let wifi_score = score_lan_candidate(Ipv4Addr::new(192, 168, 1, 25), 71, "Wi-Fi", true);
        let eth_score = score_lan_candidate(Ipv4Addr::new(172, 24, 0, 1), 6, "Ethernet", false);
        assert!(wifi_score > eth_score);
    }

    #[test]
    fn bidirectional_authenticated_transfer_and_lan_to_tailscale_fallback() {
        let token = crate::config::generate_pairing_token_256();
        let recv_dir = std::env::temp_dir().join(format!("mynotch_pd_recv_{}", std::process::id()));
        let _ = fs::remove_dir_all(&recv_dir);
        fs::create_dir_all(&recv_dir).unwrap();

        // Bind daemon on an ephemeral OS port (passing port >= 1024)
        let probe_sock = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        let cfg = PhoneDropConfig {
            pair_token: token.clone(),
            listen_port: port,
            receive_dir: recv_dir.to_string_lossy().into_owned(),
            paired_device: None,
            ..Default::default()
        };
        let mb: PhoneDropMailbox = Arc::new(Mutex::new(Vec::new()));
        let pm: PhonePairMailbox = Arc::new(Mutex::new(None));
        let pg: PhoneProgressState = Arc::new(Mutex::new(PhoneTransferProgress::default()));
        let cm: PhoneContinuityMailbox = Arc::new(Mutex::new(Vec::new()));
        let rs: SharedRemotePcStatus = Arc::new(Mutex::new(RemotePcStatusSnapshot::default()));

        let mut daemon = PhoneDropDaemon::start(
            HWND(std::ptr::null_mut()),
            &cfg,
            mb.clone(),
            pm.clone(),
            pg.clone(),
            cm.clone(),
            rs.clone(),
        )
        .expect("start daemon");

        // 1. Reject unauthenticated request
        let mut bad = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        write!(bad, "POST /upload?name=evil.txt HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer wrongtoken\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        let mut bad_resp = String::new();
        let _ = bad.read_to_string(&mut bad_resp);
        assert!(bad_resp.contains("401"), "expected 401, got: {bad_resp:?}");

        // 2. Phone -> PC pairing + streaming 16MB upload test (low RAM streaming!)
        let mut pair_req = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        let pair_body = format!(
            r#"{{"token":"{token}","phone_name":"Demo Phone","lan_ip":"127.0.0.1","tailscale_ip":"100.64.0.2","port":{port},"battery_pct":84}}"#
        );
        write!(
            pair_req,
            "POST /pair HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{pair_body}",
            pair_body.len()
        )
        .unwrap();
        let mut pair_resp = String::new();
        pair_req.read_to_string(&mut pair_resp).unwrap();
        assert!(pair_resp.contains("200 OK"));
        let upd = pm.lock().unwrap().take().expect("pair update queued");
        assert_eq!(upd.device.phone_name, "Demo Phone");
        assert_eq!(upd.battery_pct, Some(84));

        // Simulate PC -> Phone with dead/unreachable LAN IP so it MUST fall back to tailscale_ip (`127.0.0.1` stand-in)
        let big_src = recv_dir.join("big_video_test.bin");
        let payload_len = 8 * 1024 * 1024usize;
        {
            let mut f = File::create(&big_src).unwrap();
            let block = vec![0xA5u8; 65_536];
            for _ in 0..(payload_len / block.len()) {
                f.write_all(&block).unwrap();
            }
        }
        let simulated_phone = PairedPhoneDevice {
            phone_name: "Demo Phone".into(),
            // TEST-NET-2 non-routable blackhole port on localhost-unreachable address? Use unused localhost port for instant ECONNREFUSED fallback!
            phone_lan_ip: "127.0.0.1".into(),
            phone_tailscale_ip: "127.0.0.1".into(),
            phone_port: port,
            paired_at_epoch: 1,
        };
        // First test direct hybrid upload into our daemon receiver
        let mut seen_progress = 0u64;
        let (sent_bytes, route_used) = send_file_to_phone_hybrid(
            &simulated_phone,
            &token,
            &big_src,
            |done, _tot, _r| seen_progress = done,
        )
        .expect("hybrid send succeeded");
        assert_eq!(sent_bytes as usize, payload_len);
        assert_eq!(seen_progress as usize, payload_len);
        assert_eq!(route_used, "Local Wi-Fi");

        // Now test LAN -> Tailscale automatic fallback: bind a Tailscale-route receiver on loopback port2 while LAN points to an unbound port
        let free_probe = TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_port = free_probe.local_addr().unwrap().port();
        drop(free_probe);
        // Set phone_port = closed_port? Wait: both share phone_port in prod; simulate dead LAN IP ("192.0.2.99") -> Tailscale ("127.0.0.1")!
        let fallback_phone = PairedPhoneDevice {
            phone_name: "Demo Phone".into(),
            phone_lan_ip: format!("192.0.2.{}", (closed_port % 250).max(1)),
            phone_tailscale_ip: "127.0.0.1".into(),
            phone_port: port,
            paired_at_epoch: 1,
        };
        let (fb_bytes, fb_route) = send_file_to_phone_hybrid(
            &fallback_phone,
            &token,
            &big_src,
            |_, _, _| {},
        )
        .expect("Tailscale fallback send succeeded");
        assert_eq!(fb_bytes as usize, payload_len);
        assert_eq!(fb_route, "Tailscale");

        let received = mb.lock().unwrap();
        assert_eq!(received.len(), 2);
        assert!(received[0].path.exists());
        assert_eq!(fs::metadata(&received[0].path).unwrap().len() as usize, payload_len);
        assert!(received[1].path.exists());
        assert_ne!(received[0].path, received[1].path); // auto-suffixed without clobbering!
        drop(received);

        daemon.stop_now();
        let _ = fs::remove_dir_all(&recv_dir);
    }

    #[test]
    fn phone_drop_http_serves_page_and_file_download() {
        let tmp = std::env::temp_dir().join("mynotch_phone_drop_test.txt");
        fs::write(&tmp, b"Hello Phone Drop!").unwrap();
        let mb: PhoneDropMailbox = Arc::new(Mutex::new(Vec::new()));
        let mut srv = PhoneDropServer::start(HWND(std::ptr::null_mut()), tmp.clone(), mb.clone())
            .expect("PhoneDropServer failed");
        assert_eq!(srv.file_path, tmp);

        let without_scheme = srv.url.trim_start_matches("http://");
        let (addr, path) = without_scheme.split_once('/').unwrap();
        let path_part = path.to_string();
        let req_addr = if addr.starts_with("127.") {
            addr.to_string()
        } else {
            let port = addr.split(':').nth(1).unwrap();
            format!("127.0.0.1:{port}")
        };

        let mut stream = TcpStream::connect(&req_addr).expect("TCP connect failed");
        write!(stream, "GET /{path_part} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.contains("200 OK"));
        assert!(resp.contains("mynotch_phone_drop_test.txt"));

        let tok = path_part.trim_start_matches("d/");
        let mut dl = TcpStream::connect(&req_addr).expect("TCP dl connect failed");
        write!(dl, "GET /file/{tok} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut dl_resp = String::new();
        dl.read_to_string(&mut dl_resp).unwrap();
        assert!(dl_resp.contains("Hello Phone Drop!"));

        let payload = b"UploadedFromPhone123";
        let mut up = TcpStream::connect(&req_addr).expect("TCP up connect failed");
        write!(
            up,
            "POST /raw/{tok}?name=test_phone_upload.txt HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        )
        .unwrap();
        up.write_all(payload).unwrap();
        let mut up_resp = String::new();
        up.read_to_string(&mut up_resp).unwrap();
        assert!(up_resp.contains("200 OK"));
        let uploaded = mb.lock().unwrap().pop().expect("Uploaded path in mailbox");
        assert_eq!(fs::read(&uploaded.path).unwrap(), payload);
        let _ = fs::remove_file(&uploaded.path);

        srv.stop_now();
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn continuity_endpoints_clipboard_url_camera_notif_and_remote_work_over_hybrid() {
        let token = crate::config::generate_pairing_token_256();
        let recv_dir = std::env::temp_dir().join(format!("mynotch_cont_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&recv_dir);
        fs::create_dir_all(&recv_dir).unwrap();

        let probe_sock = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        let cfg = PhoneDropConfig {
            pair_token: token.clone(),
            listen_port: port,
            receive_dir: recv_dir.to_string_lossy().into_owned(),
            paired_device: None,
            ..Default::default()
        };
        let mb: PhoneDropMailbox = Arc::new(Mutex::new(Vec::new()));
        let pm: PhonePairMailbox = Arc::new(Mutex::new(None));
        let pg: PhoneProgressState = Arc::new(Mutex::new(PhoneTransferProgress::default()));
        let cm: PhoneContinuityMailbox = Arc::new(Mutex::new(Vec::new()));
        let rs: SharedRemotePcStatus = Arc::new(Mutex::new(RemotePcStatusSnapshot {
            pc_name: "DESKTOP-TEST".into(),
            track_title: "Midnight City".into(),
            track_artist: "M83".into(),
            is_playing: true,
            has_media: true,
            volume_pct: 64,
            muted: false,
            ambient_rgb: [99, 102, 241],
            ..Default::default()
        }));

        let mut daemon = PhoneDropDaemon::start(
            HWND(std::ptr::null_mut()),
            &cfg,
            mb,
            pm.clone(),
            pg,
            cm.clone(),
            rs,
        )
        .expect("start continuity daemon");

        let dev = PairedPhoneDevice {
            phone_name: "Demo Phone".into(),
            phone_lan_ip: "127.0.0.1".into(),
            phone_tailscale_ip: "127.0.0.1".into(),
            phone_port: port,
            paired_at_epoch: 1,
        };

        // 1. Clipboard text + image
        let (st, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/clipboard",
            "application/json",
            "",
            br#"{"text":"Hello Continuity","phone_name":"Demo Phone"}"#,
        )
        .unwrap();
        assert_eq!(st, 200);

        let (st_img, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/clipboard?type=image&name=clip.png",
            "image/png",
            "",
            b"\x89PNGFAKECLIP",
        )
        .unwrap();
        assert_eq!(st_img, 200);

        // 2. Open URL
        let (st_url, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/open-url",
            "application/json",
            "",
            br#"{"url":"https://github.com","phone_name":"Demo Phone"}"#,
        )
        .unwrap();
        assert_eq!(st_url, 200);
        assert!(send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/open-url",
            "application/json",
            "",
            br#"{"url":"file:///C:/evil.exe"}"#,
        )
        .is_err());

        // 3. Phone Notification & Call
        let (st_notif, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/phone-notification",
            "application/json",
            "",
            br#"{"phone_name":"Demo Phone","app_name":"WhatsApp","title":"Contact","body":"On my way","is_call":false}"#,
        )
        .unwrap();
        assert_eq!(st_notif, 200);

        // 4. Continuity Camera callback -> AI target
        let (st_cam, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/upload?name=photo.jpg&continuity_target=ai",
            "application/octet-stream",
            "",
            b"\xFF\xD8\xFFFAKEJPEG",
        )
        .unwrap();
        assert_eq!(st_cam, 200);

        // 5. Remote PC Status & Actions + Keep-Alive Trackpad
        let (st_rem, rem_json, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "GET",
            "/remote/status",
            "application/json",
            "",
            &[],
        )
        .unwrap();
        assert_eq!(st_rem, 200);
        assert!(rem_json.contains("Midnight City"));
        assert!(rem_json.contains("64"));

        let (st_act, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/remote/action",
            "application/json",
            "",
            br#"{"action":"volume","volume":82}"#,
        )
        .unwrap();
        assert_eq!(st_act, 200);

        let (st_lock, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/remote/action",
            "application/json",
            "",
            br#"{"action":"lock"}"#,
        )
        .unwrap();
        assert_eq!(st_lock, 200);

        let (st_inp, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/remote/input",
            "application/json",
            "",
            br#"{"type":"move","dx":0,"dy":0}"#,
        )
        .unwrap();
        assert_eq!(st_inp, 200);

        let events = cm.lock().unwrap();
        assert_eq!(events.len(), 7);
        assert!(matches!(&events[0], ContinuityEvent::ClipboardText { text, .. } if text == "Hello Continuity"));
        assert!(matches!(&events[1], ContinuityEvent::ClipboardImage { bytes, .. } if bytes == b"\x89PNGFAKECLIP"));
        assert!(matches!(&events[2], ContinuityEvent::OpenUrl { url, .. } if url == "https://github.com"));
        assert!(matches!(&events[3], ContinuityEvent::PhoneNotification { app_name, .. } if app_name == "WhatsApp"));
        assert!(matches!(&events[4], ContinuityEvent::ContinuityPhoto { target_ai: true, .. }));
        assert!(matches!(&events[5], ContinuityEvent::RemoteVolume { .. }));
        assert!(matches!(&events[6], ContinuityEvent::RemoteLockPc));
        drop(events);

        daemon.stop_now();
        let _ = fs::remove_dir_all(&recv_dir);
    }

    #[test]
    fn binary_clipboard_guard_and_sha256_fingerprint_work() {
        assert!(looks_like_binary_clipboard_garbage("\u{FFFD}PNG\r\n\x1a\n"));
        assert!(looks_like_binary_clipboard_garbage("PNG\u{0000}IHDR"));
        assert!(!looks_like_binary_clipboard_garbage("Hello World — مرحبا https://example.com"));
        let abc = clipboard_fingerprint_sha256(b"abc");
        assert_eq!(abc[0], 0xba);
        assert_eq!(abc[1], 0x78);
        assert_eq!(abc[31], 0xad);
    }

    #[test]
    fn direct_touch_monitor_normalization_varies_across_coordinates_and_monitors() {
        let mons = crate::widgets::screen_stream::enumerate_monitors();
        assert!(!mons.is_empty());
        let (px0_a, py0_a, ax0_a, ay0_a) = map_monitor_norm_to_virtual(0, 0.20, 0.25).unwrap();
        let (px0_b, py0_b, ax0_b, ay0_b) = map_monitor_norm_to_virtual(0, 0.80, 0.75).unwrap();
        assert_ne!(px0_a, px0_b);
        assert_ne!(py0_a, py0_b);
        assert_ne!(ax0_a, ax0_b);
        assert_ne!(ay0_a, ay0_b);
        let m0 = &mons[0];
        assert!((px0_a - (m0.x + ((0.20 * (m0.width - 1) as f64).round() as i32))).abs() <= 1);
        assert!((py0_b - (m0.y + ((0.75 * (m0.height - 1) as f64).round() as i32))).abs() <= 1);
        if mons.len() > 1 {
            let (px1, py1, ax1, ay1) = map_monitor_norm_to_virtual(1, 0.25, 0.50).unwrap();
            assert_ne!((px1, py1), (px0_a, py0_a));
            assert_ne!((ax1, ay1), (ax0_a, ay0_a));
        }
    }

    #[test]
    fn sandboxed_pc_file_browser_rejects_traversal_and_invalid_roots() {
        assert!(resolve_sandboxed_pc_path("system32", "").is_err());
        assert!(resolve_sandboxed_pc_path("downloads", "../AppData").is_err());
        assert!(resolve_sandboxed_pc_path("desktop", "..\\Windows\\System32").is_err());
        assert!(resolve_sandboxed_pc_path("downloads", "C:\\Windows").is_err());
        assert!(resolve_sandboxed_pc_path("downloads", "/etc/passwd").is_err());
        assert!(resolve_sandboxed_pc_path("downloads", "foo\0bar").is_err());

        let base = std::env::temp_dir().join("mynotch_sandbox_browser_test");
        let sub = base.join("docs");
        let _ = fs::create_dir_all(&sub);
        let sample = sub.join("hello.txt");
        let _ = fs::write(&sample, b"nens");
        assert!(resolve_sandboxed_in_dir(&base, "").is_ok());
        assert!(resolve_sandboxed_in_dir(&base, "docs/hello.txt").is_ok());
        assert!(resolve_sandboxed_in_dir(&base, "../other").is_err());
        assert!(resolve_sandboxed_in_dir(&base, "docs/../../Windows").is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn remote_keyboard_unicode_and_shortcut_combos_parse_cleanly() {
        assert_eq!(parse_virtual_key("esc"), Some(VK_ESCAPE));
        assert_eq!(parse_virtual_key("escape"), Some(VK_ESCAPE));
        assert_eq!(parse_virtual_key("Tab"), Some(VK_TAB));
        assert_eq!(parse_virtual_key("enter"), Some(VK_RETURN));
        assert_eq!(parse_virtual_key("backspace"), Some(VK_BACK));
        assert_eq!(parse_virtual_key("win"), Some(VK_LWIN));
        assert_eq!(parse_virtual_key("up"), Some(VK_UP));
        assert_eq!(parse_virtual_key("c"), Some(VIRTUAL_KEY(b'C' as u16)));

        let (mods, key) = parse_key_combo("alt+tab").expect("alt+tab");
        assert_eq!(mods, vec![VK_MENU]);
        assert_eq!(key, VK_TAB);

        let (mods2, key2) = parse_key_combo("Ctrl+Shift+Z").expect("ctrl+shift+z");
        assert_eq!(mods2, vec![VK_CONTROL, VK_SHIFT]);
        assert_eq!(key2, VIRTUAL_KEY(b'Z' as u16));

        // Mixed English + Arabic + surrogate emoji UTF-16 encoding
        let units = encode_unicode_units("Hi مرحبا 😊\n");
        let decoded = String::from_utf16(&units).expect("valid utf16");
        assert_eq!(decoded, "Hi مرحبا 😊\r");
    }
}
