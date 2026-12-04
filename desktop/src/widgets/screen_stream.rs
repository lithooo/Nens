//! Live Monitor Screen Stream (DXGI Desktop Duplication + WIC JPEG downscale + GDI BitBlt fallback)
//! Zero idle overhead: capture starts ONLY while a remote client is actively connected to `/remote/screen`.

use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::core::{Interface, BOOL};
use windows::Win32::Foundation::{HGLOBAL, LPARAM, RECT, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFO, SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::VARIANT;

use crate::logger;

static ACTIVE_STREAMS: AtomicUsize = AtomicUsize::new(0);

pub fn active_stream_count() -> usize {
    ACTIVE_STREAMS.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitorDesc {
    pub index: usize,
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub x: i32,
    pub y: i32,
    pub primary: bool,
}

pub fn enumerate_monitors() -> Vec<MonitorDesc> {
    struct EnumCtx {
        list: Vec<(i32, i32, i32, i32, bool)>,
    }
    unsafe extern "system" fn proc_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumCtx);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let r = mi.rcMonitor;
            let primary = (mi.dwFlags & 1) != 0; // MONITORINFOF_PRIMARY = 1
            ctx.list.push((
                r.left,
                r.top,
                (r.right - r.left).max(1),
                (r.bottom - r.top).max(1),
                primary,
            ));
        }
        BOOL(1)
    }

    let mut ctx = EnumCtx { list: Vec::new() };
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(proc_cb),
            LPARAM(&mut ctx as *mut EnumCtx as isize),
        );
    }
    ctx.list.sort_by_key(|m| (!m.4, m.0, m.1));
    ctx.list
        .into_iter()
        .enumerate()
        .map(|(i, (x, y, width, height, primary))| MonitorDesc {
            index: i,
            name: if primary {
                format!("Display {} (Primary)", i + 1)
            } else {
                format!("Display {}", i + 1)
            },
            width,
            height,
            x,
            y,
            primary,
        })
        .collect()
}

struct DxgiDuplicator {
    _device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    dupl: IDXGIOutputDuplication,
    staging: Option<ID3D11Texture2D>,
    width: u32,
    height: u32,
    monitor_rect: (i32, i32, i32, i32),
}

impl DxgiDuplicator {
    fn open_for_monitor(mon: &MonitorDesc) -> Result<Self, String> {
        unsafe {
            let factory: IDXGIFactory1 =
                CreateDXGIFactory1().map_err(|e| format!("CreateDXGIFactory1 failed: {e}"))?;
            let mut a_idx = 0u32;
            while let Ok(adapter1) = factory.EnumAdapters1(a_idx) {
                let mut o_idx = 0u32;
                while let Ok(out) = adapter1.EnumOutputs(o_idx) {
                    if let Ok(desc) = out.GetDesc() {
                        let r = desc.DesktopCoordinates;
                        if r.left == mon.x && r.top == mon.y {
                            let adapter_base: IDXGIAdapter = adapter1
                                .cast()
                                .map_err(|e| format!("IDXGIAdapter cast failed: {e}"))?;
                            let mut device = None;
                            let mut ctx = None;
                            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
                            D3D11CreateDevice(
                                Some(&adapter_base),
                                D3D_DRIVER_TYPE_UNKNOWN,
                                windows::Win32::Foundation::HMODULE::default(),
                                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                                Some(&levels),
                                D3D11_SDK_VERSION,
                                Some(&mut device),
                                None,
                                Some(&mut ctx),
                            )
                            .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;

                            let device = device.ok_or_else(|| "No D3D11 device".to_string())?;
                            let ctx = ctx.ok_or_else(|| "No D3D11 context".to_string())?;
                            let out1: IDXGIOutput1 = out
                                .cast()
                                .map_err(|e| format!("IDXGIOutput1 cast failed: {e}"))?;
                            let dupl = out1
                                .DuplicateOutput(&device)
                                .map_err(|e| format!("DuplicateOutput failed: {e}"))?;

                            return Ok(Self {
                                _device: device,
                                ctx,
                                dupl,
                                staging: None,
                                width: mon.width.max(1) as u32,
                                height: mon.height.max(1) as u32,
                                monitor_rect: (mon.x, mon.y, mon.width.max(1), mon.height.max(1)),
                            });
                        }
                    }
                    o_idx += 1;
                }
                a_idx += 1;
            }
            Err(format!("No matching DXGI output for monitor at ({}, {})", mon.x, mon.y))
        }
    }

    fn capture_bgra(&mut self, timeout_ms: u32, dst_bgra: &mut Vec<u8>) -> Result<Option<(u32, u32)>, String> {
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res_opt: Option<IDXGIResourceLike> = None;
            let mut desktop_res = None;
            let hr = self.dupl.AcquireNextFrame(timeout_ms, &mut info, &mut desktop_res);
            let _ = &mut res_opt;
            if let Err(e) = hr {
                if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                    return Ok(None);
                }
                if e.code() == DXGI_ERROR_ACCESS_LOST {
                    return Err("DXGI_ERROR_ACCESS_LOST".into());
                }
                return Err(format!("AcquireNextFrame failed: {e}"));
            }

            struct FrameRelease<'a>(&'a IDXGIOutputDuplication);
            impl<'a> Drop for FrameRelease<'a> {
                fn drop(&mut self) {
                    unsafe {
                        let _ = self.0.ReleaseFrame();
                    }
                }
            }
            let _rel = FrameRelease(&self.dupl);

            let res = desktop_res.ok_or_else(|| "Empty DXGI desktop resource".to_string())?;
            let tex: ID3D11Texture2D = res
                .cast()
                .map_err(|e| format!("Desktop texture cast failed: {e}"))?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            self.width = desc.Width.max(1);
            self.height = desc.Height.max(1);

            let need_new = self.staging.as_ref().is_none_or(|st| {
                let mut sd = D3D11_TEXTURE2D_DESC::default();
                st.GetDesc(&mut sd);
                sd.Width != desc.Width || sd.Height != desc.Height
            });
            if need_new {
                let mut sdesc = desc;
                sdesc.Usage = D3D11_USAGE_STAGING;
                sdesc.BindFlags = 0;
                sdesc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                sdesc.MiscFlags = 0;
                let mut st_opt = None;
                self._device
                    .CreateTexture2D(&sdesc, None, Some(&mut st_opt))
                    .map_err(|e| format!("CreateTexture2D staging failed: {e}"))?;
                self.staging = st_opt;
            }
            let staging = self.staging.as_ref().unwrap();
            let src_res: ID3D11Resource = tex.cast().map_err(|e| format!("src cast: {e}"))?;
            let dst_res: ID3D11Resource = staging.cast().map_err(|e| format!("dst cast: {e}"))?;
            self.ctx.CopyResource(&dst_res, &src_res);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx
                .Map(&dst_res, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| format!("Map staging failed: {e}"))?;

            let w = self.width as usize;
            let h = self.height as usize;
            let row_bytes = w * 4;
            dst_bgra.resize(row_bytes * h, 0);
            let src_ptr = mapped.pData as *const u8;
            let pitch = mapped.RowPitch as usize;
            for y in 0..h {
                let srow = std::slice::from_raw_parts(src_ptr.add(y * pitch), row_bytes);
                let drow = &mut dst_bgra[y * row_bytes..(y + 1) * row_bytes];
                drow.copy_from_slice(srow);
            }
            self.ctx.Unmap(&dst_res, 0);
            Ok(Some((self.width, self.height)))
        }
    }
}

struct IDXGIResourceLike;

fn capture_gdi_monitor_bgra(mon: &MonitorDesc, dst_bgra: &mut Vec<u8>) -> Result<(u32, u32), String> {
    let w = mon.width.max(1);
    let h = mon.height.max(1);
    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return Err("GetDC(None) failed".into());
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, w, h);
        let old = SelectObject(mem_dc, bmp.into());
        let blit_ok = BitBlt(mem_dc, 0, 0, w, h, Some(screen_dc), mon.x, mon.y, SRCCOPY).is_ok();

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;

        dst_bgra.resize((w as usize) * (h as usize) * 4, 0);
        if blit_ok {
            let _ = GetDIBits(
                mem_dc,
                bmp,
                0,
                h as u32,
                Some(dst_bgra.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            );
        }
        let _ = SelectObject(mem_dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
        if !blit_ok {
            return Err("GDI BitBlt failed".into());
        }
        Ok((w as u32, h as u32))
    }
}

fn downscale_bgra_to_bgr24(
    src_bgra: &[u8],
    src_w: u32,
    src_h: u32,
    max_w: u32,
    bgr_out: &mut Vec<u8>,
) -> (u32, u32) {
    let sw = src_w.max(1);
    let sh = src_h.max(1);
    let (dw, dh) = if sw > max_w && max_w >= 64 {
        let ratio = max_w as f64 / sw as f64;
        let nh = ((sh as f64 * ratio).round() as u32).max(2) & !1;
        (max_w & !1, nh)
    } else {
        (sw, sh)
    };
    bgr_out.resize((dw as usize) * (dh as usize) * 3, 0);
    for dy in 0..dh as usize {
        let sy = ((dy * sh as usize) / dh as usize).min(sh as usize - 1);
        let srow = sy * sw as usize * 4;
        let drow = dy * dw as usize * 3;
        for dx in 0..dw as usize {
            let sx = ((dx * sw as usize) / dw as usize).min(sw as usize - 1);
            let sp = srow + sx * 4;
            let dp = drow + dx * 3;
            bgr_out[dp] = src_bgra[sp];
            bgr_out[dp + 1] = src_bgra[sp + 1];
            bgr_out[dp + 2] = src_bgra[sp + 2];
        }
    }
    (dw, dh)
}

fn encode_bgr24_jpeg(
    factory: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgr: &[u8],
    quality: u8,
) -> Result<Vec<u8>, String> {
    if w == 0 || h == 0 || bgr.len() < (w as usize * h as usize * 3) {
        return Err("Invalid BGR24 dimensions".into());
    }
    unsafe {
        let bmp = factory
            .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat24bppBGR, w * 3, bgr)
            .map_err(|e| format!("WIC CreateBitmapFromMemory: {e}"))?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
            .map_err(|e| format!("CreateStreamOnHGlobal: {e}"))?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
            .map_err(|e| format!("CreateEncoder JPEG: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("Encoder Init: {e}"))?;

        let mut frame = None;
        let mut props: Option<IPropertyBag2> = None;
        encoder
            .CreateNewFrame(&mut frame, &mut props)
            .map_err(|e| format!("CreateNewFrame: {e}"))?;
        let frame = frame.ok_or_else(|| "No JPEG frame".to_string())?;
        if let Some(bag) = props {
            let q_f = (quality.clamp(25, 95) as f32) / 100.0;
            let name_w: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let pb = PROPBAG2 {
                pstrName: windows::core::PWSTR(name_w.as_ptr() as *mut _),
                ..Default::default()
            };
            let val = VARIANT::from(q_f);
            let _ = bag.Write(1, &pb, &val);
            let _ = frame.Initialize(Some(&bag));
        } else {
            frame.Initialize(None).map_err(|e| format!("Frame Init: {e}"))?;
        }
        frame.SetSize(w, h).map_err(|e| format!("SetSize: {e}"))?;
        frame
            .WriteSource(&bmp, std::ptr::null())
            .map_err(|e| format!("WriteSource: {e}"))?;
        frame.Commit().map_err(|e| format!("Frame Commit: {e}"))?;
        encoder
            .Commit()
            .map_err(|e| format!("Encoder Commit: {e}"))?;

        stream
            .Seek(0, STREAM_SEEK_SET, None)
            .map_err(|e| format!("Seek: {e}"))?;
        let mut stat = STATSTG::default();
        stream
            .Stat(&mut stat, STATFLAG_NONAME)
            .map_err(|e| format!("Stat: {e}"))?;
        let sz = stat.cbSize as usize;
        let mut out = vec![0u8; sz];
        let mut read = 0u32;
        let _ = stream
            .Read(out.as_mut_ptr() as *mut _, sz as u32, Some(&mut read))
            .ok();
        out.truncate(read as usize);
        Ok(out)
    }
}

pub fn probe_dxgi_health() -> (bool, String, usize) {
    let mons = enumerate_monitors();
    let count = mons.len();
    let Some(first) = mons.first() else {
        return (false, "No displays detected".into(), 0);
    };
    match DxgiDuplicator::open_for_monitor(first) {
        Ok(_) => (true, "DXGI Desktop Duplication".into(), count),
        Err(e) => (true, format!("GDI Fallback ({e})"), count),
    }
}

struct ComInitGuard(bool);
impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Captures a single clean JPEG screenshot of `monitor_idx` using DXGI (with GDI fallback).
pub fn capture_monitor_screenshot_jpeg(
    monitor_idx: usize,
    quality: u8,
    max_width: u32,
) -> Result<Vec<u8>, String> {
    let mons = enumerate_monitors();
    let mon = mons
        .get(monitor_idx)
        .or_else(|| mons.first())
        .cloned()
        .ok_or_else(|| "No monitor found".to_string())?;
    let q = quality.clamp(35, 95);
    let max_w = if max_width == 0 {
        0
    } else {
        max_width.clamp(320, 3840)
    };

    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Err(format!("COM init failed: {hr:?}"));
        }
        let _com_guard = ComInitGuard(should_uninit);
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory failed: {e}"))?;

        let mut raw_bgra = Vec::<u8>::new();
        let (gw, gh) = capture_gdi_monitor_bgra(&mon, &mut raw_bgra)?;
        let mut bgr_buf = Vec::<u8>::new();
        let (dw, dh) = downscale_bgra_to_bgr24(&raw_bgra, gw, gh, max_w, &mut bgr_buf);
        encode_bgr24_jpeg(&wic, dw, dh, &bgr_buf, q)
    }
}

pub fn stream_monitor_mjpeg(
    stream: &mut TcpStream,
    monitor_idx: usize,
    fps: u32,
    quality: u8,
    max_width: u32,
) {
    struct StreamGuard;
    impl Drop for StreamGuard {
        fn drop(&mut self) {
            ACTIVE_STREAMS.fetch_sub(1, Ordering::Relaxed);
        }
    }
    ACTIVE_STREAMS.fetch_add(1, Ordering::Relaxed);
    let _active_guard = StreamGuard;

    let mons = enumerate_monitors();
    let Some(mon) = mons.get(monitor_idx).or_else(|| mons.first()).cloned() else {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };

    let fps_clamped = fps.clamp(3, 24);
    let frame_period = Duration::from_millis((1000 / fps_clamped) as u64);
    let q = quality.clamp(30, 92);
    let max_w = max_width.clamp(320, 1920);

    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return;
        }
        let _com_guard = ComInitGuard(should_uninit);

        let wic: IWICImagingFactory =
            match CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) {
                Ok(f) => f,
                Err(_) => return,
            };

        let mut dupl = DxgiDuplicator::open_for_monitor(&mon).ok();
        logger::event(&format!(
            "[screen-stream] started monitor {} ({}x{}, backend={}, fps={}, q={})",
            mon.index,
            mon.width,
            mon.height,
            if dupl.is_some() { "DXGI" } else { "GDI" },
            fps_clamped,
            q
        ));

        let hdr = b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=nensframe\r\nCache-Control: no-cache, no-store\r\nConnection: close\r\n\r\n";
        if stream.write_all(hdr).is_err() {
            return;
        }
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

        let mut raw_bgra = Vec::<u8>::with_capacity((mon.width.max(1) * mon.height.max(1) * 4) as usize);
        let mut last_dims = (mon.width.max(1) as u32, mon.height.max(1) as u32);
        let mut bgr_buf = Vec::<u8>::new();
        let mut last_jpeg: Option<Vec<u8>> = None;

        // Seed initial frame with GDI so client immediately gets frame #0 even on an idle DXGI desktop!
        if let Ok((gw, gh)) = capture_gdi_monitor_bgra(&mon, &mut raw_bgra) {
            last_dims = (gw, gh);
            let (dw, dh) = downscale_bgra_to_bgr24(&raw_bgra, gw, gh, max_w, &mut bgr_buf);
            if let Ok(jpg) = encode_bgr24_jpeg(&wic, dw, dh, &bgr_buf, q) {
                last_jpeg = Some(jpg);
            }
        }

        loop {
            let t0 = Instant::now();
            let mut got_new = false;

            if let Some(ref mut d) = dupl {
                let _ = d.monitor_rect;
                match d.capture_bgra(50, &mut raw_bgra) {
                    Ok(Some((w, h))) => {
                        last_dims = (w, h);
                        got_new = true;
                    }
                    Ok(None) => {}
                    Err(_) => {
                        dupl = DxgiDuplicator::open_for_monitor(&mon).ok();
                    }
                }
            }
            if !got_new && dupl.is_none() {
                if let Ok((gw, gh)) = capture_gdi_monitor_bgra(&mon, &mut raw_bgra) {
                    last_dims = (gw, gh);
                    got_new = true;
                }
            }

            if got_new && !raw_bgra.is_empty() {
                let (dw, dh) =
                    downscale_bgra_to_bgr24(&raw_bgra, last_dims.0, last_dims.1, max_w, &mut bgr_buf);
                if let Ok(jpg) = encode_bgr24_jpeg(&wic, dw, dh, &bgr_buf, q) {
                    last_jpeg = Some(jpg);
                }
            }

            if let Some(ref jpg) = last_jpeg {
                let part_hdr = format!(
                    "--nensframe\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                    jpg.len()
                );
                if stream.write_all(part_hdr.as_bytes()).is_err()
                    || stream.write_all(jpg).is_err()
                    || stream.write_all(b"\r\n").is_err()
                    || stream.flush().is_err()
                {
                    break;
                }
            }

            let elapsed = t0.elapsed();
            if elapsed < frame_period {
                std::thread::sleep(frame_period - elapsed);
            }
        }
        logger::event("[screen-stream] client disconnected");
    }
}
