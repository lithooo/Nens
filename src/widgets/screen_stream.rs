//! Live Monitor Screen Stream (DXGI Desktop Duplication + Hardware MF H.264 + WIC JPEG + GDI fallback)
//! Zero idle overhead: capture starts ONLY while a remote client is actively connected.

use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;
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
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, GetObjectW, ReleaseDC, SelectObject,
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFO,
    SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::Media::MediaFoundation::{
    eAVEncCommonRateControlMode_CBR, CMSH264EncoderMFT, ICodecAPI, IMFActivate,
    IMFMediaEventGenerator, IMFTransform, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFMediaType_Video, MFStartup, MFTEnumEx, MFVideoFormat_H264,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive, METransformHaveOutput,
    METransformNeedInput, MFSampleExtension_CleanPoint, MFSTARTUP_NOSOCKET,
    MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_END_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MF_EVENT_FLAG_NONE,
    MF_EVENT_FLAG_NO_WAIT, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
    MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE, MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION,
    CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonRateControlMode,
    CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize,
    CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVLowLatencyMode,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::WindowsAndMessaging::{
    DrawIconEx, GetCursorInfo, GetIconInfo, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, ICONINFO,
};

use crate::logger;

static ACTIVE_STREAMS: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_STREAM_GEN: AtomicU64 = AtomicU64::new(0);
static LAST_REMOTE_INPUT_MS: AtomicU64 = AtomicU64::new(0);
static MONOTONIC_EPOCH: OnceLock<Instant> = OnceLock::new();

fn monotonic_ms() -> u64 {
    let base = MONOTONIC_EPOCH.get_or_init(Instant::now);
    base.elapsed().as_millis() as u64
}

pub fn active_stream_count() -> usize {
    ACTIVE_STREAMS.load(Ordering::Relaxed)
}

/// Advances the global screen-stream generation token so any superseded prior stream exits cleanly.
pub fn next_stream_generation() -> u64 {
    ACTIVE_STREAM_GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
}

pub fn is_stream_generation_active(gen: u64) -> bool {
    ACTIVE_STREAM_GEN.load(Ordering::Acquire) == gen
}

/// Records remote trackpad/keyboard activity so adaptive FPS immediately wakes to full speed.
pub fn notify_remote_input_activity() {
    LAST_REMOTE_INPUT_MS.store(monotonic_ms(), Ordering::Release);
}

pub fn ms_since_last_remote_input() -> u64 {
    let last = LAST_REMOTE_INPUT_MS.load(Ordering::Acquire);
    if last == 0 {
        return u64::MAX;
    }
    monotonic_ms().saturating_sub(last)
}

/// Adaptive FPS controller: runs at `active_fps` (1..=60) during screen/cursor/trackpad motion,
/// ramps down smoothly after 1.0s of static content, and settles at `1 FPS` at `>= 1.5s`.
#[derive(Debug, Clone)]
pub struct AdaptiveFpsController {
    active_fps: u32,
    idle_fps: u32,
    ramp_start: Duration,
    idle_threshold: Duration,
    last_motion_at: Instant,
    current_fps: u32,
}

impl AdaptiveFpsController {
    pub fn new(active_fps: u32, now: Instant) -> Self {
        let active = active_fps.clamp(1, 60);
        Self {
            active_fps: active,
            idle_fps: 1,
            ramp_start: Duration::from_millis(1000),
            idle_threshold: Duration::from_millis(1500),
            last_motion_at: now,
            current_fps: active,
        }
    }

    pub fn current_fps(&self) -> u32 {
        self.current_fps
    }

    pub fn frame_period(&self) -> Duration {
        Duration::from_micros(1_000_000 / self.current_fps.max(1) as u64)
    }

    pub fn update(&mut self, has_motion: bool, now: Instant) -> u32 {
        if has_motion {
            self.last_motion_at = now;
            self.current_fps = self.active_fps;
            return self.current_fps;
        }
        let elapsed = now.saturating_duration_since(self.last_motion_at);
        if elapsed >= self.idle_threshold {
            self.current_fps = self.idle_fps;
        } else if elapsed >= self.ramp_start && self.active_fps > self.idle_fps {
            let span = (self.idle_threshold - self.ramp_start).as_secs_f32().max(0.001);
            let t = ((elapsed - self.ramp_start).as_secs_f32() / span).clamp(0.0, 1.0);
            let f = self.active_fps as f32 + (self.idle_fps as f32 - self.active_fps as f32) * t;
            self.current_fps = (f.round() as u32).clamp(self.idle_fps, self.active_fps);
        } else {
            self.current_fps = self.active_fps;
        }
        self.current_fps
    }
}

pub const H264_FRAME_HEADER_LEN: usize = 10;
pub const H264_FLAG_KEYFRAME: u8 = 0x01;
pub const H264_FLAG_CONFIG: u8 = 0x02;

/// Encodes the 10-byte H.264 access unit frame header:
/// `[u32_be payload_len][u8 flags][u16_be width][u16_be height][u8 current_fps]`.
pub fn encode_h264_frame_header(
    payload_len: u32,
    flags: u8,
    width: u16,
    height: u16,
    current_fps: u8,
) -> [u8; H264_FRAME_HEADER_LEN] {
    let mut out = [0u8; H264_FRAME_HEADER_LEN];
    out[0..4].copy_from_slice(&payload_len.to_be_bytes());
    out[4] = flags;
    out[5..7].copy_from_slice(&width.to_be_bytes());
    out[7..9].copy_from_slice(&height.to_be_bytes());
    out[9] = current_fps;
    out
}

#[cfg(test)]
pub fn decode_h264_frame_header(hdr: &[u8; H264_FRAME_HEADER_LEN]) -> (u32, u8, u16, u16, u8) {
    let payload_len = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let flags = hdr[4];
    let width = u16::from_be_bytes([hdr[5], hdr[6]]);
    let height = u16::from_be_bytes([hdr[7], hdr[8]]);
    let current_fps = hdr[9];
    (payload_len, flags, width, height, current_fps)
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

fn draw_fallback_arrow_cursor(bgra: &mut [u8], w: u32, h: u32, px: i32, py: i32) {
    // Crisp 12x18 standard pointer shape (0=transparent, 1=black outline, 2=white fill)
    const SPRITE: [&str; 18] = [
        "1...........",
        "11..........",
        "121.........",
        "1221........",
        "12221.......",
        "122221......",
        "1222221.....",
        "12222221....",
        "122222221...",
        "1222222221..",
        "12222211111.",
        "1221221.....",
        "121.1221....",
        "11..1221....",
        "1....1221...",
        ".....1221...",
        "......11....",
        "............",
    ];
    for (dy, row) in SPRITE.iter().enumerate() {
        let yy = py + dy as i32;
        if yy < 0 || yy >= h as i32 {
            continue;
        }
        for (dx, ch) in row.bytes().enumerate() {
            if ch == b'.' {
                continue;
            }
            let xx = px + dx as i32;
            if xx < 0 || xx >= w as i32 {
                continue;
            }
            let off = ((yy as usize * w as usize) + xx as usize) * 4;
            if off + 3 < bgra.len() {
                if ch == b'1' {
                    bgra[off] = 10;
                    bgra[off + 1] = 10;
                    bgra[off + 2] = 12;
                } else {
                    bgra[off] = 250;
                    bgra[off + 1] = 250;
                    bgra[off + 2] = 252;
                }
                bgra[off + 3] = 255;
            }
        }
    }
}

/// Composites the live Windows mouse cursor directly onto a full-res monitor BGRA buffer.
unsafe fn composite_cursor_onto_bgra(mon: &MonitorDesc, bgra: &mut [u8], w: u32, h: u32) {
    if w == 0 || h == 0 || bgra.len() < (w as usize * h as usize * 4) {
        return;
    }
    let mut ci = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    if GetCursorInfo(&mut ci).is_err() || (ci.flags.0 & CURSOR_SHOWING.0) == 0 || ci.hCursor.is_invalid() {
        return;
    }

    let mut ii = ICONINFO::default();
    let mut hot_x = 0i32;
    let mut hot_y = 0i32;
    let mut cw = 32i32;
    let mut ch = 32i32;
    let has_info = GetIconInfo(ci.hCursor.into(), &mut ii).is_ok();
    if has_info {
        hot_x = ii.xHotspot as i32;
        hot_y = ii.yHotspot as i32;
        let bmp_probe = if !ii.hbmColor.is_invalid() { ii.hbmColor } else { ii.hbmMask };
        if !bmp_probe.is_invalid() {
            let mut bm = BITMAP::default();
            if GetObjectW(bmp_probe.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) > 0 {
                cw = bm.bmWidth.clamp(16, 64);
                let raw_h = if ii.hbmColor.is_invalid() && bm.bmHeight >= 2 * cw {
                    bm.bmHeight / 2
                } else {
                    bm.bmHeight
                };
                ch = raw_h.clamp(16, 64);
            }
        }
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor.into());
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask.into());
        }
    }

    let origin_x = ci.ptScreenPos.x - mon.x - hot_x;
    let origin_y = ci.ptScreenPos.y - mon.y - hot_y;
    if origin_x >= w as i32 || origin_y >= h as i32 || origin_x + cw <= 0 || origin_y + ch <= 0 {
        return;
    }

    // Render cursor onto black AND white 32bpp DIBs to recover accurate alpha even for XOR/monochrome I-beams.
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: cw,
            biHeight: -ch,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let screen_dc = GetDC(None);
    let mem_dc = CreateCompatibleDC(Some(screen_dc));
    if mem_dc.is_invalid() {
        let _ = ReleaseDC(None, screen_dc);
        draw_fallback_arrow_cursor(bgra, w, h, ci.ptScreenPos.x - mon.x, ci.ptScreenPos.y - mon.y);
        return;
    }

    let mut blk_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut wht_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let blk_bmp = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut blk_ptr, None, 0);
    let wht_bmp = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut wht_ptr, None, 0);

    let mut blended_any = false;
    if let (Ok(hb), Ok(hw)) = (&blk_bmp, &wht_bmp) {
        if !blk_ptr.is_null() && !wht_ptr.is_null() {
            let px_count = (cw * ch) as usize;
            let blk_slice = std::slice::from_raw_parts_mut(blk_ptr as *mut u8, px_count * 4);
            let wht_slice = std::slice::from_raw_parts_mut(wht_ptr as *mut u8, px_count * 4);
            blk_slice.fill(0);
            wht_slice.fill(255);

            let old = SelectObject(mem_dc, (*hb).into());
            let ok_blk = DrawIconEx(mem_dc, 0, 0, ci.hCursor.into(), cw, ch, 0, None, DI_NORMAL).is_ok();
            SelectObject(mem_dc, (*hw).into());
            let ok_wht = DrawIconEx(mem_dc, 0, 0, ci.hCursor.into(), cw, ch, 0, None, DI_NORMAL).is_ok();
            SelectObject(mem_dc, old);

            if ok_blk && ok_wht {
                for py in 0..ch {
                    let dy = origin_y + py;
                    if dy < 0 || dy >= h as i32 {
                        continue;
                    }
                    for px in 0..cw {
                        let dx = origin_x + px;
                        if dx < 0 || dx >= w as i32 {
                            continue;
                        }
                        let si = ((py * cw + px) * 4) as usize;
                        let bb = blk_slice[si] as i32;
                        let bg = blk_slice[si + 1] as i32;
                        let br = blk_slice[si + 2] as i32;
                        let ba = blk_slice[si + 3] as i32;

                        let wb = wht_slice[si] as i32;
                        let wg = wht_slice[si + 1] as i32;
                        let wr = wht_slice[si + 2] as i32;

                        // Diff across white vs black backdrop yields background transmittance.
                        let avg_diff = ((wb - bb) + (wg - bg) + (wr - br)) / 3;
                        let a = if ba > 0 {
                            ba.clamp(0, 255)
                        } else {
                            (255 - avg_diff).clamp(0, 255)
                        };
                        if a == 0 {
                            continue;
                        }
                        blended_any = true;
                        let di = ((dy as usize * w as usize) + dx as usize) * 4;
                        let inv_a = 255 - a;
                        // Source on black already equals (rgb * a / 255) for alpha cursors or straight RGB for opaque parts
                        let src_b = if ba > 0 { bb } else { (bb * a / 255).clamp(0, 255) };
                        let src_g = if ba > 0 { bg } else { (bg * a / 255).clamp(0, 255) };
                        let src_r = if ba > 0 { br } else { (br * a / 255).clamp(0, 255) };
                        bgra[di] = (src_b + (bgra[di] as i32 * inv_a) / 255).clamp(0, 255) as u8;
                        bgra[di + 1] = (src_g + (bgra[di + 1] as i32 * inv_a) / 255).clamp(0, 255) as u8;
                        bgra[di + 2] = (src_r + (bgra[di + 2] as i32 * inv_a) / 255).clamp(0, 255) as u8;
                    }
                }
            }
        }
    }

    if let Ok(hb) = blk_bmp {
        let _ = DeleteObject(hb.into());
    }
    if let Ok(hw) = wht_bmp {
        let _ = DeleteObject(hw.into());
    }
    let _ = DeleteDC(mem_dc);
    let _ = ReleaseDC(None, screen_dc);

    if !blended_any {
        draw_fallback_arrow_cursor(bgra, w, h, ci.ptScreenPos.x - mon.x, ci.ptScreenPos.y - mon.y);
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
        composite_cursor_onto_bgra(&mon, &mut raw_bgra, gw, gh);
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
    chunked_enc_key: Option<[u8; 32]>,
) {
    let my_gen = next_stream_generation();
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

        let hdr = if chunked_enc_key.is_some() {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nX-Nens-Orig-Content-Type: multipart/x-mixed-replace; boundary=nensframe\r\nX-Nens-Stream-Enc: {}\r\nCache-Control: no-cache, no-store\r\nConnection: close\r\n\r\n",
                crate::widgets::phone_drop::STREAM_ENC_HEADER_VALUE
            )
        } else {
            "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=nensframe\r\nCache-Control: no-cache, no-store\r\nConnection: close\r\n\r\n".to_string()
        };
        if stream.write_all(hdr.as_bytes()).is_err() {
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
            composite_cursor_onto_bgra(&mon, &mut raw_bgra, gw, gh);
            let (dw, dh) = downscale_bgra_to_bgr24(&raw_bgra, gw, gh, max_w, &mut bgr_buf);
            if let Ok(jpg) = encode_bgr24_jpeg(&wic, dw, dh, &bgr_buf, q) {
                last_jpeg = Some(jpg);
            }
        }

        loop {
            if !is_stream_generation_active(my_gen) {
                logger::event(&format!("[screen-stream] mjpeg gen={my_gen} superseded"));
                break;
            }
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
                composite_cursor_onto_bgra(&mon, &mut raw_bgra, last_dims.0, last_dims.1);
                let (dw, dh) =
                    downscale_bgra_to_bgr24(&raw_bgra, last_dims.0, last_dims.1, max_w, &mut bgr_buf);
                if let Ok(jpg) = encode_bgr24_jpeg(&wic, dw, dh, &bgr_buf, q) {
                    last_jpeg = Some(jpg);
                }
            }

            if let Some(ref jpg) = last_jpeg {
                if !is_stream_generation_active(my_gen) {
                    break;
                }
                let part_hdr = format!(
                    "--nensframe\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                    jpg.len()
                );
                if let Some(ref key) = chunked_enc_key {
                    let mut frame_buf = Vec::with_capacity(part_hdr.len() + jpg.len() + 2);
                    frame_buf.extend_from_slice(part_hdr.as_bytes());
                    frame_buf.extend_from_slice(jpg);
                    frame_buf.extend_from_slice(b"\r\n");
                    let mut write_ok = true;
                    for chunk in frame_buf.chunks(65_536) {
                        if crate::widgets::phone_drop::write_chunked_aes_gcm_frame(stream, key, chunk).is_err() {
                            write_ok = false;
                            break;
                        }
                    }
                    if !write_ok || stream.flush().is_err() {
                        break;
                    }
                } else if stream.write_all(part_hdr.as_bytes()).is_err()
                    || stream.write_all(jpg).is_err()
                    || stream.write_all(b"\r\n").is_err()
                    || stream.flush().is_err()
                {
                    break;
                }
            }

            let elapsed = t0.elapsed();
            if elapsed < frame_period {
                let mut rem = frame_period - elapsed;
                while !rem.is_zero() && is_stream_generation_active(my_gen) {
                    let step = rem.min(Duration::from_millis(25));
                    std::thread::sleep(step);
                    rem = rem.saturating_sub(step);
                }
            }
        }
        logger::event("[screen-stream] client disconnected");
    }
}

pub fn compute_even_scaled_dimensions(src_w: u32, src_h: u32, max_w: u32) -> (u32, u32) {
    let sw = src_w.max(64);
    let sh = src_h.max(64);
    let target_w = if max_w >= 64 { max_w.clamp(320, 1920) } else { sw.min(1920) };
    let (dw, dh) = if sw > target_w {
        let ratio = target_w as f64 / sw as f64;
        let nh = ((sh as f64 * ratio).round() as u32).max(64);
        (target_w, nh)
    } else {
        (sw, sh)
    };
    (((dw / 2) * 2).max(64), ((dh / 2) * 2).max(64))
}

/// Downscales BGRA32 into tightly packed NV12 (`w * h * 3 / 2`) using BT.601 integer math.
pub fn downscale_bgra_to_nv12(
    src_bgra: &[u8],
    src_w: u32,
    src_h: u32,
    max_w: u32,
    nv12_out: &mut Vec<u8>,
) -> (u32, u32) {
    let sw = src_w.max(64) as usize;
    let sh = src_h.max(64) as usize;
    let (dw_u, dh_u) = compute_even_scaled_dimensions(src_w, src_h, max_w);
    let dw = dw_u as usize;
    let dh = dh_u as usize;
    let y_plane_len = dw * dh;
    let total_len = y_plane_len + y_plane_len / 2;
    nv12_out.resize(total_len, 0);
    if src_bgra.len() < sw * sh * 4 {
        return (dw_u, dh_u);
    }

    let (y_plane, uv_plane) = nv12_out.split_at_mut(y_plane_len);
    for dy in 0..dh {
        let sy = (dy * sh / dh).min(sh - 1);
        let srow = sy * sw * 4;
        let yrow = dy * dw;
        let sample_uv_row = (dy & 1) == 0;
        let uvrow = (dy >> 1) * dw;
        for dx in 0..dw {
            let sx = (dx * sw / dw).min(sw - 1);
            let sp = srow + sx * 4;
            let b = src_bgra[sp] as i32;
            let g = src_bgra[sp + 1] as i32;
            let r = src_bgra[sp + 2] as i32;
            let y_val = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[yrow + dx] = y_val;

            if sample_uv_row && (dx & 1) == 0 {
                let u_val = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
                let v_val = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
                uv_plane[uvrow + dx] = u_val;
                uv_plane[uvrow + dx + 1] = v_val;
            }
        }
    }
    (dw_u, dh_u)
}

/// Scans an Annex-B H.264 access unit for IDR slice (type 5) and SPS/PPS (types 7/8).
pub fn annexb_scan_flags(annexb: &[u8]) -> u8 {
    let mut flags = 0u8;
    let len = annexb.len();
    let mut i = 0usize;
    while i + 3 < len {
        let start_len = if i + 4 <= len
            && annexb[i] == 0
            && annexb[i + 1] == 0
            && annexb[i + 2] == 0
            && annexb[i + 3] == 1
        {
            4
        } else if annexb[i] == 0 && annexb[i + 1] == 0 && annexb[i + 2] == 1 {
            3
        } else {
            i += 1;
            continue;
        };
        let nal_pos = i + start_len;
        if nal_pos < len {
            let nal_type = annexb[nal_pos] & 0x1F;
            match nal_type {
                5 => flags |= H264_FLAG_KEYFRAME,
                7 | 8 => flags |= H264_FLAG_CONFIG,
                _ => {}
            }
        }
        i = nal_pos + 1;
    }
    flags
}

fn current_cursor_pos() -> Option<(i32, i32)> {
    unsafe {
        let mut ci = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if GetCursorInfo(&mut ci).is_ok() && (ci.flags.0 & CURSOR_SHOWING.0) != 0 {
            Some((ci.ptScreenPos.x, ci.ptScreenPos.y))
        } else {
            None
        }
    }
}

static MF_PROCESS_INIT: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
#[cfg(test)]
pub(crate) static MF_TEST_OR_CODEC_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn ensure_mf_started() -> Result<(), String> {
    MF_PROCESS_INIT
        .get_or_init(|| unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|e| format!("MFStartup failed: {e}"))
        })
        .clone()
}

struct MfSessionGuard;
impl Drop for MfSessionGuard {
    fn drop(&mut self) {
        // Keep Media Foundation active for the process lifetime to avoid parallel MFShutdown COM races.
    }
}

struct MfH264Encoder {
    transform: IMFTransform,
    codec_api: Option<ICodecAPI>,
    event_gen: Option<IMFMediaEventGenerator>,
    is_async: bool,
    provides_output_samples: bool,
    width: u32,
    height: u32,
    seq_header: Vec<u8>,
    backend_name: &'static str,
    _mf_guard: MfSessionGuard,
}

impl MfH264Encoder {
    unsafe fn try_configure(
        transform: IMFTransform,
        is_async: bool,
        backend_name: &'static str,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u32,
        mf_guard: MfSessionGuard,
    ) -> Result<Self, String> {
        let event_gen = if is_async {
            Some(
                transform
                    .cast::<IMFMediaEventGenerator>()
                    .map_err(|e| format!("Async MFT missing IMFMediaEventGenerator: {e}"))?,
            )
        } else {
            None
        };

        let codec_api = transform.cast::<ICodecAPI>().ok();
        if let Some(ref api) = codec_api {
            let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
            let _ = api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &VARIANT::from(0u32));
            let _ = api.SetValue(
                &CODECAPI_AVEncCommonRateControlMode,
                &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
            );
            let _ = api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(bitrate_bps));
            let _ = api.SetValue(
                &CODECAPI_AVEncMPVGOPSize,
                &VARIANT::from((fps.saturating_mul(2)).clamp(15, 120)),
            );
        }

        let frame_size = ((width as u64) << 32) | (height as u64);
        let frame_rate = ((fps as u64) << 32) | 1u64;
        let par = (1u64 << 32) | 1u64;

        let mut set_out_ok = false;
        for profile in [Some(66u32), Some(77u32), None] {
            let out_mt = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType out: {e}"))?;
            out_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|e| e.to_string())?;
            out_mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(|e| e.to_string())?;
            let _ = out_mt.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps);
            let _ = out_mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
            let _ = out_mt.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
            let _ = out_mt.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
            let _ = out_mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, par);
            if let Some(p) = profile {
                let _ = out_mt.SetUINT32(&MF_MT_MPEG2_PROFILE, p);
            }
            if transform.SetOutputType(0, &out_mt, 0).is_ok() {
                set_out_ok = true;
                break;
            }
        }
        if !set_out_ok {
            return Err("SetOutputType(H264) failed".into());
        }

        let mut set_in_ok = false;
        let in_mt = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType in: {e}"))?;
        let _ = in_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        let _ = in_mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12);
        let _ = in_mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
        let _ = in_mt.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
        let _ = in_mt.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
        let _ = in_mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, par);
        if transform.SetInputType(0, &in_mt, 0).is_ok() {
            set_in_ok = true;
        } else {
            let mut idx = 0u32;
            while let Ok(avail) = transform.GetInputAvailableType(0, idx) {
                if avail.GetGUID(&MF_MT_SUBTYPE).is_ok_and(|g| g == MFVideoFormat_NV12) {
                    let _ = avail.SetUINT64(&MF_MT_FRAME_SIZE, frame_size);
                    let _ = avail.SetUINT64(&MF_MT_FRAME_RATE, frame_rate);
                    let _ = avail.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, par);
                    if transform.SetInputType(0, &avail, 0).is_ok() {
                        set_in_ok = true;
                        break;
                    }
                }
                idx += 1;
            }
        }
        if !set_in_ok {
            return Err("SetInputType(NV12) failed".into());
        }

        let out_info = transform
            .GetOutputStreamInfo(0)
            .map_err(|e| format!("GetOutputStreamInfo: {e}"))?;
        let provides_output_samples =
            (out_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;

        let seq_header = Self::read_seq_header(&transform);
        transform
            .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
            .map_err(|e| format!("MFT BEGIN_STREAMING: {e}"))?;
        transform
            .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
            .map_err(|e| format!("MFT START_OF_STREAM: {e}"))?;

        Ok(Self {
            transform,
            codec_api,
            event_gen,
            is_async,
            provides_output_samples,
            width,
            height,
            seq_header,
            backend_name,
            _mf_guard: mf_guard,
        })
    }

    unsafe fn read_seq_header(transform: &IMFTransform) -> Vec<u8> {
        let Ok(cur) = transform.GetOutputCurrentType(0) else {
            return Vec::new();
        };
        let Ok(len) = cur.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) else {
            return Vec::new();
        };
        if len == 0 || len > 4096 {
            return Vec::new();
        }
        let mut buf = vec![0u8; len as usize];
        if cur.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut buf, None).is_ok() {
            buf
        } else {
            Vec::new()
        }
    }

    fn new(width: u32, height: u32, fps: u32, bitrate_bps: u32) -> Result<Self, String> {
        let w = ((width / 2) * 2).max(64);
        let h = ((height / 2) * 2).max(64);
        let fps = fps.clamp(1, 60);
        let bitrate_bps = bitrate_bps.clamp(250_000, 20_000_000);

        ensure_mf_started()?;
        unsafe {

            // 1. Prefer hardware H.264 encoder MFT via MFTEnumEx (production builds; tests use deterministic SW MFT)
            if !cfg!(test) {
                let out_type = MFT_REGISTER_TYPE_INFO {
                    guidMajorType: MFMediaType_Video,
                    guidSubtype: MFVideoFormat_H264,
                };
                let mut activates_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
                let mut count = 0u32;
                if MFTEnumEx(
                    MFT_CATEGORY_VIDEO_ENCODER,
                    MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                    None,
                    Some(&out_type),
                    &mut activates_ptr,
                    &mut count,
                )
                .is_ok()
                    && !activates_ptr.is_null()
                {
                    let slice = std::slice::from_raw_parts_mut(activates_ptr, count as usize);
                    let mut chosen: Option<Self> = None;
                    for slot in slice.iter_mut() {
                        let Some(act) = slot.take() else {
                            continue;
                        };
                        if chosen.is_some() {
                            continue;
                        }
                        if let Ok(mft) = act.ActivateObject::<IMFTransform>() {
                            let mut is_async = false;
                            if let Ok(attrs) = mft.GetAttributes() {
                                if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                                    is_async = true;
                                    let _ = attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1);
                                }
                            }
                            if ensure_mf_started().is_ok() {
                                if let Ok(enc) = Self::try_configure(
                                    mft,
                                    is_async,
                                    "MF-HW-H264",
                                    w,
                                    h,
                                    fps,
                                    bitrate_bps,
                                    MfSessionGuard,
                                ) {
                                    chosen = Some(enc);
                                }
                            }
                        }
                    }
                    CoTaskMemFree(Some(activates_ptr as *const _));
                    if let Some(enc) = chosen {
                        return Ok(enc);
                    }
                }
            }

            // 2. Clean fallback to Microsoft Software H.264 Encoder MFT
            let sw_mft: IMFTransform = CoCreateInstance(&CMSH264EncoderMFT, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance(CMSH264EncoderMFT): {e}"))?;
            Self::try_configure(
                sw_mft,
                false,
                "MF-SW-H264",
                w,
                h,
                fps,
                bitrate_bps,
                MfSessionGuard,
            )
        }
    }

    unsafe fn drain_one_output(&mut self) -> Result<Option<(Vec<u8>, bool)>, windows::core::Error> {
        let out_sample_opt = if self.provides_output_samples {
            None
        } else {
            let out_info = self.transform.GetOutputStreamInfo(0)?;
            let sz = out_info.cbSize.max(512 * 1024);
            let s = MFCreateSample()?;
            let b = MFCreateMemoryBuffer(sz)?;
            s.AddBuffer(&b)?;
            Some(s)
        };
        let mut out_buf = [MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: 0,
            pSample: std::mem::ManuallyDrop::new(out_sample_opt),
            dwStatus: 0,
            pEvents: std::mem::ManuallyDrop::new(None),
        }];
        let mut status = 0u32;
        let res = self.transform.ProcessOutput(0, &mut out_buf, &mut status);
        let taken_sample = std::mem::ManuallyDrop::take(&mut out_buf[0].pSample);
        let _taken_events = std::mem::ManuallyDrop::take(&mut out_buf[0].pEvents);
        match res {
            Ok(()) => {
                if let Some(sample) = taken_sample {
                    let clean_pt = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
                    let buf = sample.ConvertToContiguousBuffer()?;
                    let mut ptr: *mut u8 = std::ptr::null_mut();
                    let mut cur_len = 0u32;
                    buf.Lock(&mut ptr, None, Some(&mut cur_len))?;
                    let data = if !ptr.is_null() && cur_len > 0 {
                        std::slice::from_raw_parts(ptr, cur_len as usize).to_vec()
                    } else {
                        Vec::new()
                    };
                    let _ = buf.Unlock();
                    Ok(Some((data, clean_pt)))
                } else {
                    Ok(None)
                }
            }
            Err(e) => Err(e),
        }
    }

    fn encode_nv12(
        &mut self,
        nv12: &[u8],
        pts_100ns: i64,
        dur_100ns: i64,
        force_idr: bool,
    ) -> Result<Vec<(Vec<u8>, u8)>, String> {
        let expected = (self.width as usize) * (self.height as usize) * 3 / 2;
        if nv12.len() < expected {
            return Err("NV12 buffer too small".into());
        }
        unsafe {
            if force_idr {
                if let Some(ref api) = self.codec_api {
                    let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
                }
            }

            let in_sample = MFCreateSample().map_err(|e| format!("MFCreateSample: {e}"))?;
            let in_buf =
                MFCreateMemoryBuffer(expected as u32).map_err(|e| format!("MFCreateMemoryBuffer: {e}"))?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            in_buf
                .Lock(&mut ptr, None, None)
                .map_err(|e| format!("Lock input buffer: {e}"))?;
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), ptr, expected);
            let _ = in_buf.Unlock();
            in_buf
                .SetCurrentLength(expected as u32)
                .map_err(|e| format!("SetCurrentLength: {e}"))?;
            in_sample
                .AddBuffer(&in_buf)
                .map_err(|e| format!("AddBuffer: {e}"))?;
            let _ = in_sample.SetSampleTime(pts_100ns);
            let _ = in_sample.SetSampleDuration(dur_100ns);

            let mut outputs = Vec::new();
            if self.is_async {
                let eg = self.event_gen.clone().ok_or("Missing event generator")?;
                let mut fed = false;
                let deadline = Instant::now() + Duration::from_millis(500);
                while Instant::now() < deadline {
                    let flags = if fed {
                        MF_EVENT_FLAG_NO_WAIT
                    } else {
                        MF_EVENT_FLAG_NONE
                    };
                    let Ok(ev) = eg.GetEvent(flags) else {
                        if fed {
                            break;
                        }
                        continue;
                    };
                    let ev_type = ev.GetType().unwrap_or(0);
                    if ev_type == METransformNeedInput.0 as u32 && !fed {
                        self.transform
                            .ProcessInput(0, &in_sample, 0)
                            .map_err(|e| format!("Async ProcessInput: {e}"))?;
                        fed = true;
                    } else if ev_type == METransformHaveOutput.0 as u32 {
                        match self.drain_one_output() {
                            Ok(Some((bytes, clean_pt))) if !bytes.is_empty() => {
                                let mut f = annexb_scan_flags(&bytes);
                                if clean_pt {
                                    f |= H264_FLAG_KEYFRAME;
                                }
                                outputs.push((bytes, f));
                            }
                            Ok(_) => {}
                            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                                if let Ok(avail) = self.transform.GetOutputAvailableType(0, 0) {
                                    let _ = self.transform.SetOutputType(0, &avail, 0);
                                    self.seq_header = Self::read_seq_header(&self.transform);
                                }
                            }
                            Err(e) => return Err(format!("Async ProcessOutput: {e}")),
                        }
                    }
                }
            } else {
                self.transform
                    .ProcessInput(0, &in_sample, 0)
                    .map_err(|e| format!("ProcessInput: {e}"))?;
                loop {
                    match self.drain_one_output() {
                        Ok(Some((bytes, clean_pt))) => {
                            if !bytes.is_empty() {
                                let mut f = annexb_scan_flags(&bytes);
                                if clean_pt {
                                    f |= H264_FLAG_KEYFRAME;
                                }
                                outputs.push((bytes, f));
                            }
                        }
                        Ok(None) => break,
                        Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                        Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                            if let Ok(avail) = self.transform.GetOutputAvailableType(0, 0) {
                                let _ = self.transform.SetOutputType(0, &avail, 0);
                                self.seq_header = Self::read_seq_header(&self.transform);
                            }
                        }
                        Err(e) => return Err(format!("ProcessOutput: {e}")),
                    }
                }
            }
            Ok(outputs)
        }
    }
}

impl Drop for MfH264Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }
}

fn write_h264_packet(
    stream: &mut TcpStream,
    chunked_enc_key: Option<[u8; 32]>,
    payload: &[u8],
    flags: u8,
    width: u16,
    height: u16,
    current_fps: u8,
) -> Result<(), String> {
    let hdr = encode_h264_frame_header(payload.len() as u32, flags, width, height, current_fps);
    if let Some(ref key) = chunked_enc_key {
        let mut combined = Vec::with_capacity(H264_FRAME_HEADER_LEN + payload.len());
        combined.extend_from_slice(&hdr);
        combined.extend_from_slice(payload);
        for chunk in combined.chunks(65_536) {
            crate::widgets::phone_drop::write_chunked_aes_gcm_frame(stream, key, chunk)?;
        }
    } else {
        stream
            .write_all(&hdr)
            .map_err(|e| format!("write h264 hdr: {e}"))?;
        stream
            .write_all(payload)
            .map_err(|e| format!("write h264 payload: {e}"))?;
    }
    stream.flush().map_err(|e| format!("flush h264: {e}"))?;
    Ok(())
}

/// Streams hardware-accelerated (or software fallback) Annex-B H.264 with adaptive 1..60 FPS.
pub fn stream_monitor_h264(
    stream: &mut TcpStream,
    monitor_idx: usize,
    max_fps: u32,
    max_width: u32,
    bitrate_bps: u32,
    chunked_enc_key: Option<[u8; 32]>,
) {
    let my_gen = next_stream_generation();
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

    let target_fps = max_fps.clamp(1, 60);
    let max_w = max_width.clamp(320, 1920);
    let (enc_w, enc_h) =
        compute_even_scaled_dimensions(mon.width.max(64) as u32, mon.height.max(64) as u32, max_w);
    let bitrate = bitrate_bps.clamp(250_000, 16_000_000);

    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return;
        }
        let _com_guard = ComInitGuard(should_uninit);

        let mut encoder = match MfH264Encoder::new(enc_w, enc_h, target_fps, bitrate) {
            Ok(e) => e,
            Err(err) => {
                logger::error(&format!("[screen-h264] encoder init failed: {err}"));
                let _ = stream.write_all(
                    b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                return;
            }
        };

        let mut dupl = DxgiDuplicator::open_for_monitor(&mon).ok();
        logger::event(&format!(
            "[screen-h264] started gen={my_gen} monitor {} ({}x{} -> {}x{}, capture={}, encoder={}, max_fps={}, bitrate={})",
            mon.index,
            mon.width,
            mon.height,
            enc_w,
            enc_h,
            if dupl.is_some() { "DXGI" } else { "GDI" },
            encoder.backend_name,
            target_fps,
            bitrate
        ));

        let hdr = if chunked_enc_key.is_some() {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nX-Nens-Orig-Content-Type: application/vnd.nens.h264-stream\r\nX-Nens-Stream-Enc: {}\r\nX-Nens-Codec: h264\r\nX-Nens-Encoder: {}\r\nCache-Control: no-cache, no-store\r\nConnection: close\r\n\r\n",
                crate::widgets::phone_drop::STREAM_ENC_HEADER_VALUE,
                encoder.backend_name
            )
        } else {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.nens.h264-stream\r\nX-Nens-Codec: h264\r\nX-Nens-Encoder: {}\r\nCache-Control: no-cache, no-store\r\nConnection: close\r\n\r\n",
                encoder.backend_name
            )
        };
        if stream.write_all(hdr.as_bytes()).is_err() {
            return;
        }
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

        let cap_bytes = (mon.width.max(1) * mon.height.max(1) * 4) as usize;
        let mut clean_bgra = Vec::<u8>::with_capacity(cap_bytes);
        let mut work_bgra = Vec::<u8>::with_capacity(cap_bytes);
        let mut nv12_buf = Vec::<u8>::with_capacity((enc_w as usize) * (enc_h as usize) * 3 / 2);
        let mut last_dims = (mon.width.max(1) as u32, mon.height.max(1) as u32);
        let mut last_cursor = current_cursor_pos();

        if let Ok((gw, gh)) = capture_gdi_monitor_bgra(&mon, &mut clean_bgra) {
            last_dims = (gw, gh);
        }

        let stream_start = Instant::now();
        let mut fps_ctrl = AdaptiveFpsController::new(target_fps, stream_start);
        let mut last_sent = stream_start - Duration::from_secs(10);
        let mut last_idr = stream_start - Duration::from_secs(10);
        let mut sent_any_frame = false;

        loop {
            if !is_stream_generation_active(my_gen) {
                logger::event(&format!("[screen-h264] gen={my_gen} superseded"));
                break;
            }
            let loop_t0 = Instant::now();
            let mut got_new_desktop = false;

            if let Some(ref mut d) = dupl {
                let wait_ms = if fps_ctrl.current_fps() <= 5 { 40 } else { 16 };
                match d.capture_bgra(wait_ms, &mut clean_bgra) {
                    Ok(Some((w, h))) => {
                        last_dims = (w, h);
                        got_new_desktop = true;
                    }
                    Ok(None) => {}
                    Err(_) => {
                        dupl = DxgiDuplicator::open_for_monitor(&mon).ok();
                    }
                }
            } else if let Ok((gw, gh)) = capture_gdi_monitor_bgra(&mon, &mut clean_bgra) {
                last_dims = (gw, gh);
                got_new_desktop = true;
            }

            let cur_cursor = current_cursor_pos();
            let cursor_moved = cur_cursor != last_cursor;
            if cursor_moved {
                last_cursor = cur_cursor;
            }
            let recent_remote_input = ms_since_last_remote_input() < 350;
            let has_motion = got_new_desktop || cursor_moved || recent_remote_input;
            let cur_fps = fps_ctrl.update(has_motion, Instant::now());
            let frame_period = fps_ctrl.frame_period();

            let due_for_frame = !sent_any_frame
                || got_new_desktop
                || cursor_moved
                || last_sent.elapsed() >= frame_period;

            if due_for_frame && !clean_bgra.is_empty() {
                work_bgra.clear();
                work_bgra.extend_from_slice(&clean_bgra);
                composite_cursor_onto_bgra(&mon, &mut work_bgra, last_dims.0, last_dims.1);
                let (ew, eh) = downscale_bgra_to_nv12(
                    &work_bgra,
                    last_dims.0,
                    last_dims.1,
                    max_w,
                    &mut nv12_buf,
                );
                let pts_100ns = (stream_start.elapsed().as_nanos() / 100) as i64;
                let dur_100ns = (10_000_000i64 / cur_fps.max(1) as i64).max(166_666);
                let force_idr = !sent_any_frame || last_idr.elapsed() >= Duration::from_secs(2);

                match encoder.encode_nv12(&nv12_buf, pts_100ns, dur_100ns, force_idr) {
                    Ok(packets) => {
                        for (mut payload, mut flags) in packets {
                            if !sent_any_frame
                                && (flags & H264_FLAG_CONFIG) == 0
                                && !encoder.seq_header.is_empty()
                            {
                                let mut prefixed =
                                    Vec::with_capacity(encoder.seq_header.len() + payload.len());
                                prefixed.extend_from_slice(&encoder.seq_header);
                                prefixed.extend_from_slice(&payload);
                                payload = prefixed;
                                flags |= H264_FLAG_CONFIG;
                            }
                            if (flags & H264_FLAG_KEYFRAME) != 0 {
                                last_idr = Instant::now();
                            }
                            if !is_stream_generation_active(my_gen) {
                                break;
                            }
                            if write_h264_packet(
                                stream,
                                chunked_enc_key,
                                &payload,
                                flags,
                                ew as u16,
                                eh as u16,
                                cur_fps.min(255) as u8,
                            )
                            .is_err()
                            {
                                logger::event("[screen-h264] client write closed");
                                return;
                            }
                            sent_any_frame = true;
                            last_sent = Instant::now();
                        }
                    }
                    Err(e) => {
                        logger::error(&format!("[screen-h264] encode error: {e}"));
                        break;
                    }
                }
            }

            let elapsed = loop_t0.elapsed();
            if elapsed < frame_period {
                let mut rem = frame_period - elapsed;
                while !rem.is_zero() && is_stream_generation_active(my_gen) {
                    let step = rem.min(Duration::from_millis(25));
                    std::thread::sleep(step);
                    rem = rem.saturating_sub(step);
                    if fps_ctrl.current_fps() <= 5
                        && (ms_since_last_remote_input() < 100
                            || current_cursor_pos() != last_cursor)
                    {
                        break;
                    }
                }
            }
        }
        logger::event(&format!("[screen-h264] gen={my_gen} stopped"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_fps_drops_to_1fps_after_idle_and_wakes_on_motion() {
        let t0 = Instant::now();
        let mut ctrl = AdaptiveFpsController::new(60, t0);
        assert_eq!(ctrl.current_fps(), 60);

        // Within 1.0s static remains at active FPS
        assert_eq!(ctrl.update(false, t0 + Duration::from_millis(900)), 60);

        // Between 1.0s and 1.5s ramps down smoothly
        let mid = ctrl.update(false, t0 + Duration::from_millis(1250));
        assert!(mid < 60 && mid > 1, "expected smooth ramp mid FPS, got {mid}");

        // >= 1.5s static settles at 1 FPS
        assert_eq!(ctrl.update(false, t0 + Duration::from_millis(1500)), 1);
        assert_eq!(ctrl.update(false, t0 + Duration::from_secs(4)), 1);

        // Motion immediately wakes back to 60 FPS
        assert_eq!(ctrl.update(true, t0 + Duration::from_secs(4) + Duration::from_millis(10)), 60);

        // Also test 30 FPS balanced profile
        let mut balanced = AdaptiveFpsController::new(30, t0);
        assert_eq!(balanced.update(false, t0 + Duration::from_millis(1600)), 1);
        assert_eq!(balanced.update(true, t0 + Duration::from_millis(1700)), 30);
    }

    #[test]
    fn stream_generation_preemption_supersedes_prior_token() {
        let g1 = next_stream_generation();
        assert!(is_stream_generation_active(g1));
        let g2 = next_stream_generation();
        assert!(g2 > g1);
        assert!(!is_stream_generation_active(g1));
        assert!(is_stream_generation_active(g2));
    }

    #[test]
    fn h264_binary_frame_header_roundtrips_and_scans_annexb() {
        let hdr = encode_h264_frame_header(
            65_432,
            H264_FLAG_KEYFRAME | H264_FLAG_CONFIG,
            1440,
            900,
            60,
        );
        let (len, flags, w, h, fps) = decode_h264_frame_header(&hdr);
        assert_eq!(len, 65_432);
        assert_eq!(flags, H264_FLAG_KEYFRAME | H264_FLAG_CONFIG);
        assert_eq!(w, 1440);
        assert_eq!(h, 900);
        assert_eq!(fps, 60);

        // Annex-B SPS (7) + PPS (8) + IDR (5)
        let sample = [
            0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1E,
            0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80,
            0, 0, 0, 1, 0x65, 0x88, 0x84, 0x21,
        ];
        assert_eq!(annexb_scan_flags(&sample), H264_FLAG_KEYFRAME | H264_FLAG_CONFIG);

        // P-frame slice (1) only
        let p_slice = [0, 0, 0, 1, 0x41, 0x9A, 0x22];
        assert_eq!(annexb_scan_flags(&p_slice), 0);
    }

    #[test]
    fn bgra_to_nv12_produces_even_dimensions_and_valid_plane_size() {
        let src = vec![128u8; 101 * 75 * 4];
        let mut nv12 = Vec::new();
        let (w, h) = downscale_bgra_to_nv12(&src, 101, 75, 1920, &mut nv12);
        assert_eq!(w % 2, 0);
        assert_eq!(h % 2, 0);
        assert_eq!(nv12.len(), (w as usize) * (h as usize) * 3 / 2);
    }

    #[test]
    fn mf_h264_encoder_produces_annexb_keyframe() {
        let _mf_guard = MF_TEST_OR_CODEC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _cg = unsafe { ComInitGuard(CoInitializeEx(None, COINIT_MULTITHREADED).is_ok()) };
        let mut enc = MfH264Encoder::new(320, 240, 30, 1_500_000).expect("MF H.264 encoder init");
        let nv12 = vec![128u8; 320 * 240 * 3 / 2];
        let mut got_bytes = 0usize;
        let mut got_key = false;
        for idx in 0..4 {
            let out = enc
                .encode_nv12(&nv12, idx * 333_333, 333_333, idx == 0)
                .expect("encode_nv12");
            for (bytes, flags) in out {
                got_bytes += bytes.len();
                if (flags & H264_FLAG_KEYFRAME) != 0 {
                    got_key = true;
                }
            }
            if got_bytes > 0 && got_key {
                break;
            }
        }
        assert!(got_bytes > 0, "expected encoded H.264 Annex-B bytes");
        assert!(got_key, "expected IDR keyframe flag on initial frames");
    }
}
