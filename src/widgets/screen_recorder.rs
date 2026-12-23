//! Native Screen & Video Recorder Studio Engine:
//! - Targets: Full Screen, Drag Region, or Active Window.
//! - Scaling: High-quality HALFTONE scaling to 480p / 720p / 1080p / Native.
//! - Cursor: Optional real mouse cursor composite (`GetCursorInfo` + `DrawIconEx`).
//! - Notch Exclusion: `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` while recording.
//! - Audio: Optional WASAPI System Loopback + Microphone mixing encoded to AAC in MP4 (`IMFSinkWriter`).
//! - Formats: H.264 MP4 (24/30/60 FPS, Compact/Balanced/High bitrate) or lightweight 232-color GIF89a.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HALFTONE, HDC, HGDIOBJ, SRCCOPY,
};
use windows::Win32::Media::Audio::{
    eCapture, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
};
use windows::Win32::Media::MediaFoundation::{
    IMFSinkWriter, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateAttributes, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL, MFMediaType_Audio,
    MFMediaType_Video, MFShutdown, MFStartup, MFVideoFormat_H264, MFVideoFormat_RGB32,
    MFVideoInterlace_Progressive, MFSTARTUP_NOSOCKET, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    DrawIconEx, GetCursorInfo, GetCursorPos, GetIconInfo, PostMessageW, SetWindowDisplayAffinity,
    CURSORINFO, CURSOR_SHOWING, DI_NORMAL, ICONINFO, WINDOW_DISPLAY_AFFINITY,
};

pub use crate::config::RecFormat as RecordFormat;
use crate::config::{RecQuality, RecResolution, RecorderConfig};

pub const WM_APP_REC_TICK: u32 = 0x8000 + 46;
pub const WM_APP_REC_DONE: u32 = 0x8000 + 47;
pub const WM_APP_REC_TRIM_DONE: u32 = 0x8000 + 83;

static REC_TRIM_MAILBOX: Mutex<Option<Result<PathBuf, String>>> = Mutex::new(None);

pub fn set_rec_trim_result(res: Result<PathBuf, String>) {
    if let Ok(mut g) = REC_TRIM_MAILBOX.lock() {
        *g = Some(res);
    }
}

pub fn take_rec_trim_result() -> Option<Result<PathBuf, String>> {
    REC_TRIM_MAILBOX.lock().ok().and_then(|mut g| g.take())
}
const WDA_NONE_VAL: WINDOW_DISPLAY_AFFINITY = WINDOW_DISPLAY_AFFINITY(0);
const WDA_EXCLUDEFROMCAPTURE_VAL: WINDOW_DISPLAY_AFFINITY = WINDOW_DISPLAY_AFFINITY(0x0000_0011);

#[derive(Debug, Clone)]
pub struct RecordJobOptions {
    pub x: i32,
    pub y: i32,
    pub src_w: i32,
    pub src_h: i32,
    pub format: RecordFormat,
    pub resolution: RecResolution,
    pub fps: u32,
    pub bitrate_bps: u32,
    pub show_cursor: bool,
    pub record_system_audio: bool,
    pub record_mic_audio: bool,
    pub audio_output_device_id: Option<String>,
    pub audio_input_device_id: Option<String>,
    pub exclude_notch: bool,
    pub max_duration_secs: u32,
    pub click_ripple_enabled: bool,
}

impl RecordJobOptions {
    pub fn from_config(x: i32, y: i32, w: i32, h: i32, cfg: &RecorderConfig) -> Self {
        Self {
            x,
            y,
            src_w: w.max(64),
            src_h: h.max(64),
            format: cfg.format,
            resolution: cfg.resolution,
            fps: cfg.fps.value(),
            bitrate_bps: cfg.quality.bitrate_bps(),
            show_cursor: cfg.show_cursor,
            record_system_audio: cfg.record_system_audio,
            record_mic_audio: cfg.record_mic_audio,
            audio_output_device_id: cfg.audio_output_device_id.clone(),
            audio_input_device_id: cfg.audio_input_device_id.clone(),
            exclude_notch: cfg.exclude_notch,
            max_duration_secs: cfg.max_duration_secs,
            click_ripple_enabled: cfg.click_ripple_enabled,
        }
    }

    pub fn with_include_nens(mut self, include_nens: bool) -> Self {
        self.exclude_notch = !include_nens;
        self
    }
}

/// Computes output even pixel dimensions matching target preset while preserving source aspect ratio.
pub fn compute_scaled_dimensions(src_w: i32, src_h: i32, res: RecResolution) -> (i32, i32) {
    let sw = src_w.max(32);
    let sh = src_h.max(32);
    let (mw, mh) = match res.max_box() {
        Some((bx, by)) => {
            if sw <= bx && sh <= by && (sw * 16 == sh * 9 || res == RecResolution::Native) {
                (sw, sh)
            } else {
                let scale_x = bx as f64 / sw as f64;
                let scale_y = by as f64 / sh as f64;
                let s = scale_x.min(scale_y);
                let ow = ((sw as f64 * s / 2.0).round() as i32 * 2).clamp(64, 1920);
                let oh = ((sh as f64 * s / 2.0).round() as i32 * 2).clamp(64, 1200);
                (ow, oh)
            }
        }
        None => (sw.min(2560), sh.min(1440)),
    };
    let even_w = ((mw / 2) * 2).max(64);
    let even_h = ((mh / 2) * 2).max(64);
    (even_w, even_h)
}

#[derive(Debug, Clone, Default)]
pub struct ScreenRecorderState {
    pub active: bool,
    pub paused: bool,
    pub format_label: String,
    pub elapsed_secs: f32,
    pub completed_path: Option<PathBuf>,
    pub last_error: Option<String>,
}

/// Tracks recent mouse button press transitions and renders anti-aliased expanding click ripples onto BGRA frames.
struct ClickRippleTracker {
    prev_lmb: bool,
    prev_rmb: bool,
    ripples: Vec<(f32, f32, u64)>,
}

impl ClickRippleTracker {
    fn new() -> Self {
        Self {
            prev_lmb: false,
            prev_rmb: false,
            ripples: Vec::with_capacity(8),
        }
    }

    fn step_and_draw(
        &mut self,
        bgra: &mut [u8],
        vid_w: i32,
        vid_h: i32,
        src_x: i32,
        src_y: i32,
        src_w: i32,
        src_h: i32,
        now_ms: u64,
    ) {
        if vid_w <= 0 || vid_h <= 0 || src_w <= 0 || src_h <= 0 || bgra.len() < (vid_w as usize) * (vid_h as usize) * 4 {
            return;
        }
        unsafe {
            let lmb = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
            let rmb = (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0;
            if (lmb && !self.prev_lmb) || (rmb && !self.prev_rmb) {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok()
                    && pt.x >= src_x
                    && pt.x < src_x + src_w
                    && pt.y >= src_y
                    && pt.y < src_y + src_h
                {
                    let vx = (pt.x - src_x) as f32 * (vid_w as f32 / src_w as f32);
                    let vy = (pt.y - src_y) as f32 * (vid_h as f32 / src_h as f32);
                    self.ripples.push((vx, vy, now_ms));
                }
            }
            self.prev_lmb = lmb;
            self.prev_rmb = rmb;
        }

        const RIPPLE_DUR_MS: u64 = 450;
        self.ripples.retain(|r| now_ms.saturating_sub(r.2) < RIPPLE_DUR_MS);
        for &(rx, ry, t0) in &self.ripples {
            let t = (now_ms.saturating_sub(t0) as f32 / RIPPLE_DUR_MS as f32).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t).powi(3);
            let rad = 7.0 + 24.0 * ease;
            let alpha = (1.0 - t) * 0.78;
            let x0 = ((rx - rad - 2.5).floor() as i32).max(0);
            let x1 = ((rx + rad + 2.5).ceil() as i32).min(vid_w - 1);
            let y0 = ((ry - rad - 2.5).floor() as i32).max(0);
            let y1 = ((ry + rad + 2.5).ceil() as i32).min(vid_h - 1);
            for py in y0..=y1 {
                for px in x0..=x1 {
                    let dist = ((px as f32 - rx).powi(2) + (py as f32 - ry).powi(2)).sqrt();
                    let ring_d = (dist - rad).abs();
                    if ring_d < 2.2 {
                        let cov = (1.0 - ring_d / 2.2).clamp(0.0, 1.0) * alpha;
                        let idx = ((py as usize) * (vid_w as usize) + (px as usize)) * 4;
                        let inv = 1.0 - cov;
                        bgra[idx] = (bgra[idx] as f32 * inv + 245.0 * cov).min(255.0) as u8;
                        bgra[idx + 1] = (bgra[idx + 1] as f32 * inv + 215.0 * cov).min(255.0) as u8;
                        bgra[idx + 2] = (bgra[idx + 2] as f32 * inv + 255.0 * cov).min(255.0) as u8;
                    }
                }
            }
        }
    }
}

pub struct ScreenRecorder {
    stop: Option<Arc<AtomicBool>>,
    paused: Arc<AtomicBool>,
    excluded_hwnd: Option<usize>,
    handle: Option<JoinHandle<()>>,
    pub state: Arc<Mutex<ScreenRecorderState>>,
}

impl ScreenRecorder {
    pub fn new() -> Self {
        Self {
            stop: None,
            paused: Arc::new(AtomicBool::new(false)),
            excluded_hwnd: None,
            handle: None,
            state: Arc::new(Mutex::new(ScreenRecorderState::default())),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.handle.is_some()
    }

    pub fn toggle_pause(&mut self) -> bool {
        if !self.is_recording() {
            return false;
        }
        let next = !self.paused.load(Ordering::SeqCst);
        self.paused.store(next, Ordering::SeqCst);
        if let Ok(mut g) = self.state.lock() {
            g.paused = next;
        }
        crate::logger::event(&format!("[recorder] paused={next}"));
        next
    }

    pub fn start_with_options(&mut self, hwnd: HWND, opts: RecordJobOptions) {
        if self.is_recording() {
            return;
        }
        let (out_w, out_h) = compute_scaled_dimensions(opts.src_w, opts.src_h, opts.resolution);
        let out_path = make_recording_output_path(opts.format);
        self.paused.store(false, Ordering::SeqCst);

        if !hwnd.0.is_null() {
            let target_aff = if opts.exclude_notch {
                WDA_EXCLUDEFROMCAPTURE_VAL
            } else {
                WDA_NONE_VAL
            };
            let aff_res = unsafe { SetWindowDisplayAffinity(hwnd, target_aff) };
            self.excluded_hwnd = Some(hwnd.0 as usize);
            match aff_res {
                Ok(()) => {
                    crate::logger::event(&format!(
                        "[recorder] SetWindowDisplayAffinity(exclude_notch={}) applied",
                        opts.exclude_notch
                    ));
                }
                Err(e) => {
                    crate::logger::warn(&format!("[recorder] SetWindowDisplayAffinity unavailable: {e}"));
                }
            }
            crate::win32::floating_widget::set_all_floating_capture_excluded(opts.exclude_notch);
        }

        if let Ok(mut g) = self.state.lock() {
            *g = ScreenRecorderState {
                active: true,
                paused: false,
                format_label: opts.format.short_label().to_string(),
                elapsed_secs: 0.0,
                completed_path: None,
                last_error: None,
            };
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let paused_bg = self.paused.clone();
        let st_bg = self.state.clone();
        let hwnd_raw = hwnd.0 as usize;

        crate::logger::event(&format!(
            "[recorder] starting {} {}fps ({}x{} -> {out_w}x{out_h} at {},{}, cursor={}, sys_aud={}, mic_aud={}, exclude_notch={}, quality={:?}) -> {}",
            opts.format.short_label(),
            opts.fps,
            opts.src_w,
            opts.src_h,
            opts.x,
            opts.y,
            opts.show_cursor,
            opts.record_system_audio,
            opts.record_mic_audio,
            opts.exclude_notch,
            RecQuality::from_bitrate(opts.bitrate_bps),
            out_path.display()
        ));

        let handle = std::thread::spawn(move || {
            let res = match opts.format {
                RecordFormat::Gif => record_gif_loop(
                    hwnd_raw,
                    &opts,
                    out_w,
                    out_h,
                    &out_path,
                    &stop_bg,
                    &paused_bg,
                    &st_bg,
                ),
                RecordFormat::Mp4 => record_mp4_loop(
                    hwnd_raw,
                    &opts,
                    out_w,
                    out_h,
                    &out_path,
                    &stop_bg,
                    &paused_bg,
                    &st_bg,
                ),
            };
            if let Ok(mut g) = st_bg.lock() {
                g.active = false;
                g.paused = false;
                match res {
                    Ok(()) => {
                        crate::logger::event(&format!(
                            "[recorder] saved {} ({:.1}s, {out_w}x{out_h})",
                            out_path.display(),
                            g.elapsed_secs
                        ));
                        g.completed_path = Some(out_path);
                    }
                    Err(e) => {
                        crate::logger::error(&format!("[recorder] failed: {e}"));
                        g.last_error = Some(e);
                    }
                }
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_REC_DONE, WPARAM(0), LPARAM(0));
            }
        });

        self.stop = Some(stop);
        self.handle = Some(handle);
    }

    pub fn stop(&mut self) {
        self.stop_with_capture_policy(false);
    }

    pub fn stop_with_capture_policy(&mut self, keep_exclude_from_capture: bool) {
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::SeqCst);
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        if let Some(hwnd_raw) = self.excluded_hwnd.take() {
            let hwnd = HWND(hwnd_raw as _);
            if !hwnd.0.is_null() {
                let target_aff = if keep_exclude_from_capture {
                    WDA_EXCLUDEFROMCAPTURE_VAL
                } else {
                    WDA_NONE_VAL
                };
                let _ = unsafe { SetWindowDisplayAffinity(hwnd, target_aff) };
                crate::win32::floating_widget::set_all_floating_capture_excluded(
                    keep_exclude_from_capture,
                );
                crate::logger::event(&format!(
                    "[recorder] restored display affinity keep_excluded={keep_exclude_from_capture}"
                ));
            }
        }
    }
}

trait QualityHelper {
    fn from_bitrate(b: u32) -> Self;
}
impl QualityHelper for RecQuality {
    fn from_bitrate(b: u32) -> Self {
        if b <= 3_000_000 {
            RecQuality::Compact
        } else if b >= 8_000_000 {
            RecQuality::High
        } else {
            RecQuality::Balanced
        }
    }
}

impl Drop for ScreenRecorder {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn make_recording_output_path(format: RecordFormat) -> PathBuf {
    let dir = crate::logger::log_dir().join("Recordings");
    let _ = fs::create_dir_all(&dir);
    let st = unsafe { GetLocalTime() };
    dir.join(format!(
        "Nens_Rec_{:04}{:02}{:02}_{:02}{:02}{:02}.{}",
        st.wYear,
        st.wMonth,
        st.wDay,
        st.wHour,
        st.wMinute,
        st.wSecond,
        format.ext()
    ))
}

struct DibSurface {
    hdc: HDC,
    hbmp: windows::Win32::Graphics::Gdi::HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
}

impl DibSurface {
    unsafe fn new(hdc_screen: HDC, w: i32, h: i32, top_down: bool) -> Result<Self, String> {
        let hdc = CreateCompatibleDC(Some(hdc_screen));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: if top_down { -h } else { h },
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(Some(hdc_screen), &bmi, DIB_RGB_COLORS, &mut ptr, None, 0)
            .map_err(|e| format!("CreateDIBSection failed: {e}"))?;
        if ptr.is_null() {
            let _ = DeleteDC(hdc);
            return Err("CreateDIBSection returned null".into());
        }
        let old_obj = SelectObject(hdc, hbmp.into());
        Ok(Self {
            hdc,
            hbmp,
            old_obj,
            bits: ptr as *mut u8,
        })
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.hdc, self.old_obj);
            let _ = DeleteObject(self.hbmp.into());
            let _ = DeleteDC(self.hdc);
        }
    }
}

struct GdiCapture {
    hdc_screen: HDC,
    src_surf: DibSurface,
    out_surf: Option<DibSurface>,
    src_w: i32,
    src_h: i32,
    out_w: i32,
    out_h: i32,
}

impl GdiCapture {
    unsafe fn new(
        src_w: i32,
        src_h: i32,
        out_w: i32,
        out_h: i32,
        top_down: bool,
    ) -> Result<Self, String> {
        let hdc_screen = GetDC(None);
        let src_surf = DibSurface::new(hdc_screen, src_w, src_h, top_down)?;
        let out_surf = if src_w != out_w || src_h != out_h {
            let os = DibSurface::new(hdc_screen, out_w, out_h, top_down)?;
            SetStretchBltMode(os.hdc, HALFTONE);
            let _ = SetBrushOrgEx(os.hdc, 0, 0, None);
            Some(os)
        } else {
            None
        };
        Ok(Self {
            hdc_screen,
            src_surf,
            out_surf,
            src_w,
            src_h,
            out_w,
            out_h,
        })
    }

    unsafe fn grab_into(&self, sx: i32, sy: i32, draw_cursor: bool, dst: &mut Vec<u8>) {
        let _ = BitBlt(
            self.src_surf.hdc,
            0,
            0,
            self.src_w,
            self.src_h,
            Some(self.hdc_screen),
            sx,
            sy,
            SRCCOPY,
        );
        if draw_cursor {
            draw_cursor_onto_hdc(self.src_surf.hdc, sx, sy, self.src_w, self.src_h);
        }
        let need = (self.out_w * self.out_h * 4) as usize;
        dst.resize(need, 0);
        let src_ptr = if let Some(os) = &self.out_surf {
            let _ = StretchBlt(
                os.hdc,
                0,
                0,
                self.out_w,
                self.out_h,
                Some(self.src_surf.hdc),
                0,
                0,
                self.src_w,
                self.src_h,
                SRCCOPY,
            );
            os.bits
        } else {
            self.src_surf.bits
        };
        std::ptr::copy_nonoverlapping(src_ptr, dst.as_mut_ptr(), need);
    }

    unsafe fn grab(&self, sx: i32, sy: i32, draw_cursor: bool) -> &[u8] {
        let _ = BitBlt(
            self.src_surf.hdc,
            0,
            0,
            self.src_w,
            self.src_h,
            Some(self.hdc_screen),
            sx,
            sy,
            SRCCOPY,
        );
        if draw_cursor {
            draw_cursor_onto_hdc(self.src_surf.hdc, sx, sy, self.src_w, self.src_h);
        }
        if let Some(os) = &self.out_surf {
            let _ = StretchBlt(
                os.hdc,
                0,
                0,
                self.out_w,
                self.out_h,
                Some(self.src_surf.hdc),
                0,
                0,
                self.src_w,
                self.src_h,
                SRCCOPY,
            );
            std::slice::from_raw_parts(os.bits, (self.out_w * self.out_h * 4) as usize)
        } else {
            std::slice::from_raw_parts(self.src_surf.bits, (self.src_w * self.src_h * 4) as usize)
        }
    }
}

impl Drop for GdiCapture {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseDC(None, self.hdc_screen);
        }
    }
}

unsafe fn draw_cursor_onto_hdc(hdc: HDC, cap_x: i32, cap_y: i32, cap_w: i32, cap_h: i32) {
    let mut ci = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    if GetCursorInfo(&mut ci).is_err() || (ci.flags.0 & CURSOR_SHOWING.0) == 0 || ci.hCursor.is_invalid() {
        return;
    }
    let rx = ci.ptScreenPos.x - cap_x;
    let ry = ci.ptScreenPos.y - cap_y;
    if rx < -32 || ry < -32 || rx > cap_w + 32 || ry > cap_h + 32 {
        return;
    }
    let mut ii = ICONINFO::default();
    let (hx, hy) = if GetIconInfo(ci.hCursor.into(), &mut ii).is_ok() {
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask.into());
        }
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor.into());
        }
        (ii.xHotspot as i32, ii.yHotspot as i32)
    } else {
        (0, 0)
    };
    let _ = DrawIconEx(
        hdc,
        rx - hx,
        ry - hy,
        ci.hCursor.into(),
        0,
        0,
        0,
        None,
        DI_NORMAL,
    );
}

#[allow(clippy::too_many_arguments)]
fn record_gif_loop(
    hwnd_raw: usize,
    opts: &RecordJobOptions,
    out_w: i32,
    out_h: i32,
    out_path: &PathBuf,
    stop: &AtomicBool,
    paused: &AtomicBool,
    state: &Mutex<ScreenRecorderState>,
) -> Result<(), String> {
    let (gw, gh) = if opts.resolution == RecResolution::Native && (out_w > 960 || out_h > 640) {
        let s = (960.0 / out_w as f64).min(640.0 / out_h as f64);
        (((out_w as f64 * s) as i32 / 2) * 2, ((out_h as f64 * s) as i32 / 2) * 2)
    } else {
        ((out_w / 2) * 2, (out_h / 2) * 2)
    };
    let gw = gw.max(32);
    let gh = gh.max(32);

    let file = File::create(out_path).map_err(|e| format!("Create GIF file: {e}"))?;
    let mut writer = BufWriter::new(file);
    let palette = build_232_palette();
    write_gif_header(&mut writer, gw as u16, gh as u16, &palette)
        .map_err(|e| format!("Write GIF header: {e}"))?;

    let cap = unsafe { GdiCapture::new(opts.src_w, opts.src_h, gw, gh, true)? };
    let mut indexed = vec![0u8; (gw * gh) as usize];
    let gif_fps = opts.fps.clamp(12, 15);
    let frame_period_ns = 1_000_000_000u64 / gif_fps as u64;
    let clock = RecClock::new();
    let max_secs = if opts.max_duration_secs > 0 {
        (opts.max_duration_secs as f32).min(120.0)
    } else {
        60.0_f32
    };
    let mut next_frame_ns: u64 = 0;
    let mut prev_frame_ms: u64 = 0;

    while !stop.load(Ordering::SeqCst) && clock.elapsed_secs() < max_secs {
        if paused.load(Ordering::Relaxed) {
            clock.set_paused(true);
            std::thread::sleep(Duration::from_millis(40));
            continue;
        }
        clock.set_paused(false);
        let now_ns = clock.elapsed_ns();
        if now_ns < next_frame_ns {
            let rem_ns = next_frame_ns - now_ns;
            std::thread::sleep(Duration::from_nanos(rem_ns.min(frame_period_ns)));
            continue;
        }
        next_frame_ns = now_ns + frame_period_ns;
        let cur_ms = clock.elapsed_ns() / 1_000_000;
        let delay_cs = if prev_frame_ms == 0 {
            (100 / gif_fps).max(4) as u16
        } else {
            ((cur_ms.saturating_sub(prev_frame_ms)) / 10).clamp(2, 50) as u16
        };
        prev_frame_ms = cur_ms;

        let bgra = unsafe { cap.grab(opts.x, opts.y, opts.show_cursor) };
        quantize_bgra_to_232(bgra, gw as usize, gh as usize, 1, gw as usize, gh as usize, &mut indexed);
        write_gif_frame(&mut writer, gw as u16, gh as u16, delay_cs, &indexed)
            .map_err(|e| format!("Write GIF frame: {e}"))?;

        if let Ok(mut g) = state.lock() {
            g.elapsed_secs = clock.elapsed_secs();
        }
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_REC_TICK, WPARAM(0), LPARAM(0));
        }
    }

    writer.write_all(&[0x3B]).map_err(|e| format!("GIF trailer: {e}"))?;
    writer.flush().map_err(|e| format!("GIF flush: {e}"))?;
    Ok(())
}

/// Shared high-resolution pause-aware monotonic clock backing video, audio, and elapsed UI readout.
struct RecClock {
    start: Instant,
    pause_state: Mutex<(bool, Option<Instant>, u64)>,
}

impl RecClock {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            pause_state: Mutex::new((false, None, 0)),
        }
    }

    fn set_paused(&self, paused: bool) {
        if let Ok(mut g) = self.pause_state.lock() {
            if paused && !g.0 {
                g.0 = true;
                g.1 = Some(Instant::now());
            } else if !paused && g.0 {
                if let Some(t0) = g.1.take() {
                    g.2 = g.2.saturating_add(t0.elapsed().as_nanos() as u64);
                }
                g.0 = false;
            }
        }
    }

    fn elapsed_ns(&self) -> u64 {
        let total = self.start.elapsed().as_nanos() as u64;
        if let Ok(g) = self.pause_state.lock() {
            let ongoing = g.1.map(|t| t.elapsed().as_nanos() as u64).unwrap_or(0);
            total.saturating_sub(g.2.saturating_add(ongoing))
        } else {
            total
        }
    }

    #[inline]
    fn elapsed_100ns(&self) -> i64 {
        (self.elapsed_ns() / 100) as i64
    }

    #[inline]
    fn elapsed_secs(&self) -> f32 {
        (self.elapsed_ns() as f64 / 1_000_000_000.0) as f32
    }
}

enum MediaPacket {
    Video { pts_100ns: i64, buf: Vec<u8> },
    Audio { pts_100ns: i64, dur_100ns: i64, pcm: Vec<i16> },
}

/// Mixes optional system loopback + mic f32 48kHz stereo deques into interleaved i16 PCM with smooth clipping.
fn drain_mixed_pcm_chunk(
    sys: Option<&Mutex<VecDeque<f32>>>,
    mic: Option<&Mutex<VecDeque<f32>>>,
    chunk_frames: usize,
    out_pcm: &mut Vec<i16>,
) {
    let need_samples = chunk_frames * 2;
    out_pcm.clear();
    out_pcm.resize(need_samples, 0);
    let mut sys_buf = vec![0.0_f32; need_samples];
    let mut mic_buf = vec![0.0_f32; need_samples];

    // Keep latency tight by shedding stale backlog above ~360ms before draining the current slice.
    let max_backlog_samples = 48_000 * 2 * 36 / 100;
    if let Some(m) = sys {
        if let Ok(mut g) = m.lock() {
            while g.len() > max_backlog_samples {
                g.pop_front();
            }
            let take = g.len().min(need_samples);
            for (i, v) in g.drain(..take).enumerate() {
                sys_buf[i] = v;
            }
        }
    }
    if let Some(m) = mic {
        if let Ok(mut g) = m.lock() {
            while g.len() > max_backlog_samples {
                g.pop_front();
            }
            let take = g.len().min(need_samples);
            for (i, v) in g.drain(..take).enumerate() {
                mic_buf[i] = v;
            }
        }
    }

    for i in 0..need_samples {
        let sum = sys_buf[i] + mic_buf[i];
        let soft = if sum.abs() > 0.92 {
            sum.signum() * (0.92 + 0.08 * ((sum.abs() - 0.92) / 1.15).tanh())
        } else {
            sum
        };
        out_pcm[i] = (soft.clamp(-1.0, 1.0) * 32767.0) as i16;
    }
}

#[allow(clippy::too_many_arguments)]
fn record_mp4_loop(
    hwnd_raw: usize,
    opts: &RecordJobOptions,
    out_w: i32,
    out_h: i32,
    out_path: &PathBuf,
    stop: &AtomicBool,
    paused: &Arc<AtomicBool>,
    state: &Mutex<ScreenRecorderState>,
) -> Result<(), String> {
    unsafe {
        let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        let res = record_mp4_inner(
            hwnd_raw, opts, out_w, out_h, out_path, stop, paused, state,
        );
        if mf_ok {
            let _ = MFShutdown();
        }
        if co_ok {
            CoUninitialize();
        }
        res
    }
}

struct WasapiAudioFeed {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    samples: Arc<Mutex<VecDeque<f32>>>,
}

impl WasapiAudioFeed {
    fn spawn(is_loopback: bool, paused: Arc<AtomicBool>, device_id: Option<String>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let samples = Arc::new(Mutex::new(VecDeque::with_capacity(48_000 * 4)));
        let buf_bg = samples.clone();
        let handle = std::thread::spawn(move || unsafe {
            let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Err(e) = capture_wasapi_48k_stereo(
                is_loopback,
                device_id.as_deref(),
                &stop_bg,
                &paused,
                &buf_bg,
            ) {
                let kind = if is_loopback { "system_loopback" } else { "mic" };
                crate::logger::warn(&format!("[recorder] {kind} audio unavailable: {e}"));
            }
            if co_ok {
                CoUninitialize();
            }
        });
        Self {
            stop,
            handle: Some(handle),
            samples,
        }
    }
}

impl Drop for WasapiAudioFeed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

unsafe fn capture_wasapi_48k_stereo(
    is_loopback: bool,
    explicit_device_id: Option<&str>,
    stop: &AtomicBool,
    paused: &AtomicBool,
    out_samples: &Mutex<VecDeque<f32>>,
) -> Result<(), String> {
    use crate::widgets::audio_power::{
        decode_wasapi_frame_to_stereo, is_wasapi_device_lost_hresult, open_wasapi_capture_client,
        WasapiDefaultDeviceWatcher,
    };
    use windows::Win32::Media::Audio::IMMNotificationClient;

    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        .map_err(|e| format!("MMDeviceEnumerator: {e}"))?;

    let flow = if is_loopback { eRender } else { eCapture };
    let device_changed = Arc::new(AtomicBool::new(false));
    let follow_default = explicit_device_id.map(str::trim).is_none_or(|s| s.is_empty());
    let watcher: Option<IMMNotificationClient> = if follow_default {
        let w: IMMNotificationClient = WasapiDefaultDeviceWatcher {
            flow,
            changed: device_changed.clone(),
        }
        .into();
        if enumerator.RegisterEndpointNotificationCallback(&w).is_ok() {
            Some(w)
        } else {
            None
        }
    } else {
        None
    };

    struct WatcherGuard<'a> {
        enumerator: &'a IMMDeviceEnumerator,
        watcher: Option<IMMNotificationClient>,
    }
    impl Drop for WatcherGuard<'_> {
        fn drop(&mut self) {
            if let Some(ref w) = self.watcher {
                unsafe {
                    let _ = self.enumerator.UnregisterEndpointNotificationCallback(w);
                }
            }
        }
    }
    let _wguard = WatcherGuard {
        enumerator: &enumerator,
        watcher,
    };

    let mut active = Some(open_wasapi_capture_client(
        &enumerator,
        is_loopback,
        explicit_device_id,
        600_000,
    )?);
    let mut frac_pos = 0.0_f64;

    while !stop.load(Ordering::Relaxed) {
        if device_changed.swap(false, Ordering::AcqRel) || active.is_none() {
            if let Some((client, _, _)) = active.take() {
                let _ = client.Stop();
            }
            std::thread::sleep(Duration::from_millis(60));
            match open_wasapi_capture_client(&enumerator, is_loopback, explicit_device_id, 600_000) {
                Ok(reopened) => {
                    active = Some(reopened);
                    frac_pos = 0.0;
                    crate::logger::event("[recorder] hot-swapped WASAPI audio device seamlessly");
                }
                Err(e) => {
                    crate::logger::warn(&format!("[recorder] WASAPI hot-swap reopen pending: {e}"));
                    std::thread::sleep(Duration::from_millis(120));
                    continue;
                }
            }
        }

        let Some((ref _client, ref cap, spec)) = active else {
            continue;
        };
        let ratio = spec.sample_rate.max(8_000) as f64 / 48_000.0_f64;
        let mut need_reopen = false;

        loop {
            let pkt = match cap.GetNextPacketSize() {
                Ok(n) => n,
                Err(err) => {
                    if is_wasapi_device_lost_hresult(err.code().0) {
                        need_reopen = true;
                    }
                    break;
                }
            };
            if pkt == 0 {
                break;
            }
            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut pkt_flags = 0u32;
            if let Err(err) = cap.GetBuffer(&mut data_ptr, &mut frames, &mut pkt_flags, None, None) {
                if is_wasapi_device_lost_hresult(err.code().0) {
                    need_reopen = true;
                }
                break;
            }
            if !paused.load(Ordering::Relaxed) && frames > 0 {
                let silent = (pkt_flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null();
                let nf = frames as usize;
                let mut temp = Vec::with_capacity(nf * 2);
                if silent {
                    temp.resize(nf * 2, 0.0);
                } else {
                    let frame_bytes = spec.channels.max(1) * (spec.bits_per_sample as usize / 8).max(1);
                    let bytes = std::slice::from_raw_parts(data_ptr, nf * frame_bytes);
                    for f in 0..nf {
                        let (l, r) = decode_wasapi_frame_to_stereo(bytes, f, spec);
                        temp.push(l);
                        temp.push(r);
                    }
                }
                if let Ok(mut g) = out_samples.lock() {
                    if (spec.sample_rate as f64 - 48_000.0).abs() < 1.0 {
                        g.extend(temp);
                        frac_pos = 0.0;
                    } else if nf == 1 {
                        let out_f = ((1.0 / ratio).round().max(1.0)) as usize;
                        for _ in 0..out_f {
                            g.push_back(temp[0]);
                            g.push_back(temp[1]);
                        }
                        frac_pos = 0.0;
                    } else {
                        while (frac_pos + 1.0) < nf as f64 {
                            let idx = frac_pos.floor() as usize;
                            let frac = (frac_pos - idx as f64) as f32;
                            let l = temp[idx * 2] + (temp[(idx + 1) * 2] - temp[idx * 2]) * frac;
                            let r = temp[idx * 2 + 1] + (temp[(idx + 1) * 2 + 1] - temp[idx * 2 + 1]) * frac;
                            g.push_back(l);
                            g.push_back(r);
                            frac_pos += ratio;
                        }
                        frac_pos = (frac_pos - nf as f64).max(0.0);
                    }
                    // Cap backlog at 1.5 seconds of stereo audio
                    while g.len() > 48_000 * 3 {
                        g.pop_front();
                    }
                }
            }
            let _ = cap.ReleaseBuffer(frames);
        }

        if need_reopen {
            device_changed.store(true, Ordering::Release);
            continue;
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
    }

    if let Some((client, _, _)) = active.take() {
        let _ = client.Stop();
    }
    Ok(())
}

unsafe fn open_sink_writer_with_mode(
    url: &HSTRING,
    w: i32,
    h: i32,
    fps: u32,
    bitrate_bps: u32,
    want_audio: bool,
    enable_hw: bool,
) -> Result<(IMFSinkWriter, u32, Option<u32>), String> {
    let mut attrs = None;
    let _ = MFCreateAttributes(&mut attrs, 1);
    if let Some(ref a) = attrs {
        let _ = a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, if enable_hw { 1 } else { 0 });
    }

    let sink: IMFSinkWriter = MFCreateSinkWriterFromURL(url, None, attrs.as_ref())
        .map_err(|e| format!("MP4 SinkWriter open failed ({e})"))?;

    let out_type = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType out: {e}"))?;
    let _ = out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    let _ = out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264);
    let _ = out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps.clamp(1_500_000, 14_000_000));
    let _ = out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
    let _ = out_type.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | (h as u64));
    let _ = out_type.SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1);
    let stream_idx = sink
        .AddStream(&out_type)
        .map_err(|e| format!("SinkWriter AddStream(H264): {e}"))?;

    let in_type = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType in: {e}"))?;
    let _ = in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    let _ = in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
    let _ = in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
    let _ = in_type.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | (h as u64));
    let _ = in_type.SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1);
    sink.SetInputMediaType(stream_idx, &in_type, None)
        .map_err(|e| format!("SinkWriter SetInputMediaType: {e}"))?;

    // Optional Audio Stream (System Audio + Mic mixed at 48 kHz Stereo AAC)
    let mut audio_stream_idx: Option<u32> = None;
    if want_audio {
        if let (Ok(a_out), Ok(a_in)) = (MFCreateMediaType(), MFCreateMediaType()) {
            let _ = a_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
            let _ = a_out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC);
            let _ = a_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
            let _ = a_out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
            let _ = a_out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
            let _ = a_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000); // 192 kbps AAC

            let _ = a_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
            let _ = a_in.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM);
            let _ = a_in.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
            let _ = a_in.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
            let _ = a_in.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);

            if let Ok(a_idx) = sink.AddStream(&a_out) {
                if sink.SetInputMediaType(a_idx, &a_in, None).is_ok() {
                    audio_stream_idx = Some(a_idx);
                } else {
                    crate::logger::warn("[recorder] AAC SetInputMediaType failed; falling back to video-only MP4");
                }
            }
        }
    }

    sink.BeginWriting()
        .map_err(|e| format!("SinkWriter BeginWriting: {e}"))?;
    Ok((sink, stream_idx, audio_stream_idx))
}

unsafe fn write_mf_video_sample(
    sink: &IMFSinkWriter,
    stream_idx: u32,
    raw: &[u8],
    frame_bytes: u32,
    pts_100ns: i64,
    dur_100ns: i64,
) {
    if let (Ok(buf), Ok(sample)) = (MFCreateMemoryBuffer(frame_bytes), MFCreateSample()) {
        let mut dst_ptr: *mut u8 = std::ptr::null_mut();
        if buf.Lock(&mut dst_ptr, None, None).is_ok() && !dst_ptr.is_null() {
            std::ptr::copy_nonoverlapping(raw.as_ptr(), dst_ptr, frame_bytes as usize);
            let _ = buf.Unlock();
            let _ = buf.SetCurrentLength(frame_bytes);
            let _ = sample.AddBuffer(&buf);
            let _ = sample.SetSampleTime(pts_100ns);
            let _ = sample.SetSampleDuration(dur_100ns);
            let _ = sink.WriteSample(stream_idx, &sample);
        }
    }
}

unsafe fn write_mf_audio_sample(
    sink: &IMFSinkWriter,
    audio_idx: u32,
    pcm: &[i16],
    pts_100ns: i64,
    dur_100ns: i64,
) {
    let abytes = (pcm.len() * 2) as u32;
    if abytes == 0 {
        return;
    }
    if let (Ok(abuf), Ok(asample)) = (MFCreateMemoryBuffer(abytes), MFCreateSample()) {
        let mut dst_ptr: *mut u8 = std::ptr::null_mut();
        if abuf.Lock(&mut dst_ptr, None, None).is_ok() && !dst_ptr.is_null() {
            std::ptr::copy_nonoverlapping(pcm.as_ptr() as *const u8, dst_ptr, abytes as usize);
            let _ = abuf.Unlock();
            let _ = abuf.SetCurrentLength(abytes);
            let _ = asample.AddBuffer(&abuf);
            let _ = asample.SetSampleTime(pts_100ns);
            let _ = asample.SetSampleDuration(dur_100ns);
            let _ = sink.WriteSample(audio_idx, &asample);
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn record_mp4_inner(
    hwnd_raw: usize,
    opts: &RecordJobOptions,
    w: i32,
    h: i32,
    out_path: &PathBuf,
    stop: &AtomicBool,
    paused: &Arc<AtomicBool>,
    state: &Mutex<ScreenRecorderState>,
) -> Result<(), String> {
    let fps = opts.fps.clamp(15, 60);
    let nominal_frame_100ns: i64 = 10_000_000 / fps as i64;
    let url = HSTRING::from(out_path.to_string_lossy().as_ref());
    let want_audio = opts.record_system_audio || opts.record_mic_audio;

    let (sink, stream_idx, audio_stream_idx) =
        match open_sink_writer_with_mode(&url, w, h, fps, opts.bitrate_bps, want_audio, true) {
            Ok(res) => {
                crate::logger::event("[recorder] MediaFoundation H.264 encoder initialized (hardware transforms enabled)");
                res
            }
            Err(hw_err) => {
                crate::logger::warn(&format!("[recorder] HW H.264 unavailable ({hw_err}); falling back to software MFT"));
                open_sink_writer_with_mode(&url, w, h, fps, opts.bitrate_bps, want_audio, false)?
            }
        };

    let clock = Arc::new(RecClock::new());
    let frame_bytes = (w * h * 4) as usize;
    let frame_pool: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(
        (0..6).map(|_| vec![0u8; frame_bytes]).collect(),
    ));
    let video_in_flight = Arc::new(AtomicUsize::new(0));
    let capture_done = Arc::new(AtomicBool::new(false));
    let (pkt_tx, pkt_rx) = mpsc::sync_channel::<MediaPacket>(64);

    // 1. Dedicated Audio Capture & Mixer Thread (48kHz stereo continuous clock-locked 20ms packets)
    let audio_handle = if let Some(a_idx) = audio_stream_idx {
        let a_tx = pkt_tx.clone();
        let a_clock = clock.clone();
        let a_paused = paused.clone();
        let a_cap_done = capture_done.clone();
        let rec_sys = opts.record_system_audio;
        let rec_mic = opts.record_mic_audio;
        let out_dev_id = opts.audio_output_device_id.clone();
        let in_dev_id = opts.audio_input_device_id.clone();
        Some((
            a_idx,
            std::thread::spawn(move || {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
                let sys_feed = if rec_sys {
                    Some(WasapiAudioFeed::spawn(true, a_paused.clone(), out_dev_id))
                } else {
                    None
                };
                let mic_feed = if rec_mic {
                    Some(WasapiAudioFeed::spawn(false, a_paused.clone(), in_dev_id))
                } else {
                    None
                };

                const CHUNK_FRAMES: usize = 960; // exact 20ms at 48 kHz
                const CHUNK_DUR_100NS: i64 = (CHUNK_FRAMES as i64 * 10_000_000) / 48_000;
                let mut audio_frames_emitted: u64 = 0;

                loop {
                    let is_paused = a_paused.load(Ordering::Relaxed);
                    a_clock.set_paused(is_paused);
                    if is_paused {
                        if let Some(ref f) = sys_feed {
                            if let Ok(mut g) = f.samples.lock() {
                                g.clear();
                            }
                        }
                        if let Some(ref f) = mic_feed {
                            if let Ok(mut g) = f.samples.lock() {
                                g.clear();
                            }
                        }
                        if a_cap_done.load(Ordering::Acquire) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(12));
                        continue;
                    }

                    let active_ns = a_clock.elapsed_ns();
                    let target_frames = ((active_ns as u128 * 48_000) / 1_000_000_000) as u64;
                    while audio_frames_emitted + CHUNK_FRAMES as u64 <= target_frames {
                        let mut pcm = Vec::with_capacity(CHUNK_FRAMES * 2);
                        drain_mixed_pcm_chunk(
                            sys_feed.as_ref().map(|f| f.samples.as_ref()),
                            mic_feed.as_ref().map(|f| f.samples.as_ref()),
                            CHUNK_FRAMES,
                            &mut pcm,
                        );
                        let pts_100ns = (audio_frames_emitted as i64 * 10_000_000) / 48_000;
                        if a_tx
                            .send(MediaPacket::Audio {
                                pts_100ns,
                                dur_100ns: CHUNK_DUR_100NS,
                                pcm,
                            })
                            .is_err()
                        {
                            return;
                        }
                        audio_frames_emitted += CHUNK_FRAMES as u64;
                    }

                    if a_cap_done.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(6));
                }
            }),
        ))
    } else {
        None
    };

    // 2. Dedicated Video Screen Capture Thread (zero encode blocking, exact monotonic capture timestamps)
    let cap_stop = Arc::new(AtomicBool::new(false));
    let v_tx = pkt_tx.clone();
    let v_clock = clock.clone();
    let v_paused = paused.clone();
    let v_pool = frame_pool.clone();
    let v_in_flight = video_in_flight.clone();
    let v_cap_done = capture_done.clone();
    let v_stop = cap_stop.clone();
    let v_opts = opts.clone();

    let cap_handle = std::thread::spawn(move || -> Result<(), String> {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
        let cap = GdiCapture::new(v_opts.src_w, v_opts.src_h, w, h, false)?;
        let period_ns = 1_000_000_000u64 / fps as u64;
        let max_ns: Option<u64> = (v_opts.max_duration_secs > 0)
            .then(|| (v_opts.max_duration_secs as u64).saturating_mul(1_000_000_000));
        let mut next_slot_ns: u64 = 0;
        let mut last_pts_100ns: i64 = -100_000;
        let mut local_scratch = vec![0u8; frame_bytes];
        let mut ripples = ClickRippleTracker::new();

        while !v_stop.load(Ordering::Acquire) {
            if v_paused.load(Ordering::Relaxed) {
                v_clock.set_paused(true);
                std::thread::sleep(Duration::from_millis(24));
                continue;
            }
            v_clock.set_paused(false);

            let now_ns = v_clock.elapsed_ns();
            if max_ns.is_some_and(|lim| now_ns >= lim) {
                break;
            }
            if now_ns < next_slot_ns {
                let rem_ns = next_slot_ns - now_ns;
                if rem_ns > 1_500_000 {
                    std::thread::sleep(Duration::from_nanos(rem_ns - 1_000_000));
                } else {
                    std::thread::sleep(Duration::from_micros(250));
                }
                continue;
            }

            // Advance slot cleanly without accumulating burst debt across slow grabs
            next_slot_ns = now_ns + period_ns;
            let pts_100ns = ((now_ns / 100) as i64).max(last_pts_100ns + 10_000);
            last_pts_100ns = pts_100ns;

            if v_in_flight.load(Ordering::Acquire) < 5 {
                let mut buf = v_pool
                    .lock()
                    .ok()
                    .and_then(|mut p| p.pop())
                    .unwrap_or_else(|| vec![0u8; frame_bytes]);
                cap.grab_into(v_opts.x, v_opts.y, v_opts.show_cursor, &mut buf);
                if v_opts.click_ripple_enabled {
                    ripples.step_and_draw(
                        &mut buf,
                        w,
                        h,
                        v_opts.x,
                        v_opts.y,
                        v_opts.src_w,
                        v_opts.src_h,
                        (now_ns / 1_000_000) as u64,
                    );
                }
                v_in_flight.fetch_add(1, Ordering::AcqRel);
                if let Err(err) = v_tx.try_send(MediaPacket::Video { pts_100ns, buf }) {
                    v_in_flight.fetch_sub(1, Ordering::AcqRel);
                    if let mpsc::TrySendError::Full(MediaPacket::Video { buf: rb, .. }) = err {
                        if let Ok(mut p) = v_pool.lock() {
                            if p.len() < 8 {
                                p.push(rb);
                            }
                        }
                    }
                }
            } else {
                // Skip enqueuing if encoder saturated rather than stalling clock or growing latency
                cap.grab_into(v_opts.x, v_opts.y, v_opts.show_cursor, &mut local_scratch);
            }
        }
        v_cap_done.store(true, Ordering::Release);
        Ok(())
    });
    drop(pkt_tx);

    // 3. Encoder Thread (this thread): processes bounded MediaPacket stream with 1-frame lookahead exact durations
    let mut pending_video: Option<(i64, Vec<u8>)> = None;
    let mut last_ui_tick = Instant::now();
    let mut frames_written = 0u64;

    loop {
        if stop.load(Ordering::Acquire) && !cap_stop.load(Ordering::Relaxed) {
            cap_stop.store(true, Ordering::Release);
            capture_done.store(true, Ordering::Release);
        }

        match pkt_rx.recv_timeout(Duration::from_millis(40)) {
            Ok(MediaPacket::Video { pts_100ns, buf }) => {
                if let Some((cur_pts, cur_buf)) = pending_video.take() {
                    let exact_dur = (pts_100ns - cur_pts).clamp(50_000, 10_000_000);
                    write_mf_video_sample(
                        &sink,
                        stream_idx,
                        &cur_buf,
                        frame_bytes as u32,
                        cur_pts,
                        exact_dur,
                    );
                    frames_written += 1;
                    if let Ok(mut p) = frame_pool.lock() {
                        if p.len() < 8 {
                            p.push(cur_buf);
                        }
                    }
                    video_in_flight.fetch_sub(1, Ordering::AcqRel);
                }
                pending_video = Some((pts_100ns, buf));
            }
            Ok(MediaPacket::Audio {
                pts_100ns,
                dur_100ns,
                pcm,
            }) => {
                if let Some((a_idx, _)) = audio_handle.as_ref() {
                    write_mf_audio_sample(&sink, *a_idx, &pcm, pts_100ns, dur_100ns);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if last_ui_tick.elapsed() >= Duration::from_millis(120) {
            last_ui_tick = Instant::now();
            if let Ok(mut g) = state.lock() {
                g.elapsed_secs = clock.elapsed_secs();
            }
            let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_REC_TICK, WPARAM(0), LPARAM(0));
        }
    }

    cap_stop.store(true, Ordering::Release);
    capture_done.store(true, Ordering::Release);
    if let Ok(res) = cap_handle.join() {
        res?;
    }
    if let Some((_, ah)) = audio_handle {
        let _ = ah.join();
    }

    if let Some((last_pts, last_buf)) = pending_video.take() {
        let end_pts = clock.elapsed_100ns();
        let last_dur = (end_pts - last_pts).clamp(nominal_frame_100ns, 5_000_000);
        write_mf_video_sample(
            &sink,
            stream_idx,
            &last_buf,
            frame_bytes as u32,
            last_pts,
            last_dur,
        );
        frames_written += 1;
        video_in_flight.fetch_sub(1, Ordering::AcqRel);
    }

    if let Ok(mut g) = state.lock() {
        g.elapsed_secs = clock.elapsed_secs();
    }
    crate::logger::event(&format!(
        "[recorder] finalizing MP4 (frames={frames_written}, duration={:.2}s)",
        clock.elapsed_secs()
    ));

    sink.Finalize()
        .map_err(|e| format!("SinkWriter Finalize: {e}"))?;
    Ok(())
}

// =================================================================================================
// Pure-Rust GIF89a + LZW Encoder (0..215 = 6x6x6 RGB cube, 216..255 = 40 grayscale ramp)
// =================================================================================================

pub(crate) fn build_232_palette() -> [u8; 256 * 3] {
    let mut pal = [0u8; 256 * 3];
    let mut idx = 0usize;
    for r in 0..6 {
        for g in 0..6 {
            for b in 0..6 {
                pal[idx * 3] = (r * 51) as u8;
                pal[idx * 3 + 1] = (g * 51) as u8;
                pal[idx * 3 + 2] = (b * 51) as u8;
                idx += 1;
            }
        }
    }
    for i in 0..40 {
        let v = ((i * 255) / 39) as u8;
        pal[(216 + i) * 3] = v;
        pal[(216 + i) * 3 + 1] = v;
        pal[(216 + i) * 3 + 2] = v;
    }
    pal
}

#[inline]
pub(crate) fn quantize_bgra_to_232(
    bgra: &[u8],
    src_w: usize,
    src_h: usize,
    step: usize,
    dst_w: usize,
    dst_h: usize,
    out: &mut [u8],
) {
    for dy in 0..dst_h {
        let sy = (dy * step).min(src_h - 1);
        for dx in 0..dst_w {
            let sx = (dx * step).min(src_w - 1);
            let off = (sy * src_w + sx) * 4;
            let b = bgra[off] as i32;
            let g = bgra[off + 1] as i32;
            let r = bgra[off + 2] as i32;
            let maxc = r.max(g).max(b);
            let minc = r.min(g).min(b);
            let idx = if maxc - minc <= 10 {
                let lum = (r * 30 + g * 59 + b * 11) / 100;
                (216 + (lum * 39 / 255).clamp(0, 39)) as u8
            } else {
                let ri = (r * 5 + 127) / 255;
                let gi = (g * 5 + 127) / 255;
                let bi = (b * 5 + 127) / 255;
                (ri * 36 + gi * 6 + bi) as u8
            };
            out[dy * dst_w + dx] = idx;
        }
    }
}

pub(crate) fn write_gif_header<W: Write>(w: &mut W, width: u16, height: u16, pal: &[u8; 768]) -> std::io::Result<()> {
    w.write_all(b"GIF89a")?;
    w.write_all(&width.to_le_bytes())?;
    w.write_all(&height.to_le_bytes())?;
    // Global color table flag=1, color res=7 (8-bit), sort=0, size=7 (256 colors) -> 0xF7
    w.write_all(&[0xF7, 0x00, 0x00])?;
    w.write_all(pal)?;
    // NETSCAPE2.0 infinite loop extension
    w.write_all(&[0x21, 0xFF, 0x0B])?;
    w.write_all(b"NETSCAPE2.0")?;
    w.write_all(&[0x03, 0x01, 0x00, 0x00, 0x00])?;
    Ok(())
}

pub(crate) fn write_gif_frame<W: Write>(
    w: &mut W,
    width: u16,
    height: u16,
    delay_cs: u16,
    pixels: &[u8],
) -> std::io::Result<()> {
    // Graphic Control Extension
    w.write_all(&[0x21, 0xF9, 0x04, 0x04])?;
    w.write_all(&delay_cs.to_le_bytes())?;
    w.write_all(&[0x00, 0x00])?;
    // Image Descriptor
    w.write_all(&[0x2C])?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&width.to_le_bytes())?;
    w.write_all(&height.to_le_bytes())?;
    w.write_all(&[0x00])?; // No local color table

    // LZW Minimum Code Size = 8
    w.write_all(&[8])?;
    let lzw = lzw_encode_8bit(pixels);
    for chunk in lzw.chunks(255) {
        w.write_all(&[chunk.len() as u8])?;
        w.write_all(chunk)?;
    }
    w.write_all(&[0x00])?; // Block terminator
    Ok(())
}

/// Fast hash-table GIF LZW encoder for 8-bit color indices (`min_code_size = 8`).
pub fn lzw_encode_8bit(pixels: &[u8]) -> Vec<u8> {
    const CLEAR: u16 = 256;
    const EOI: u16 = 257;
    const TABLE_SIZE: usize = 8192;

    let mut keys = vec![u32::MAX; TABLE_SIZE];
    let mut vals = vec![0u16; TABLE_SIZE];

    let mut out = Vec::with_capacity(pixels.len() / 2 + 32);
    let mut bit_buf: u32 = 0;
    let mut bit_cnt: u8 = 0;

    let emit = |code: u16, width: u8, out: &mut Vec<u8>, bit_buf: &mut u32, bit_cnt: &mut u8| {
        *bit_buf |= (code as u32) << *bit_cnt;
        *bit_cnt += width;
        while *bit_cnt >= 8 {
            out.push((*bit_buf & 0xFF) as u8);
            *bit_buf >>= 8;
            *bit_cnt -= 8;
        }
    };

    let mut code_size: u8 = 9;
    let mut next_code: u16 = 258;
    emit(CLEAR, code_size, &mut out, &mut bit_buf, &mut bit_cnt);

    if pixels.is_empty() {
        emit(EOI, code_size, &mut out, &mut bit_buf, &mut bit_cnt);
        if bit_cnt > 0 {
            out.push((bit_buf & 0xFF) as u8);
        }
        return out;
    }

    let mut prefix: u16 = pixels[0] as u16;
    for &p in &pixels[1..] {
        let key = ((prefix as u32) << 8) | (p as u32);
        let mut h = ((key.wrapping_mul(2654435761)) >> 19) as usize & (TABLE_SIZE - 1);
        let mut found = None;
        while keys[h] != u32::MAX {
            if keys[h] == key {
                found = Some(vals[h]);
                break;
            }
            h = (h + 1) & (TABLE_SIZE - 1);
        }

        if let Some(code) = found {
            prefix = code;
        } else {
            emit(prefix, code_size, &mut out, &mut bit_buf, &mut bit_cnt);
            if next_code < 4096 {
                keys[h] = key;
                vals[h] = next_code;
                next_code += 1;
                if next_code > (1u16 << code_size) && code_size < 12 {
                    code_size += 1;
                }
            } else {
                emit(CLEAR, code_size, &mut out, &mut bit_buf, &mut bit_cnt);
                keys.fill(u32::MAX);
                code_size = 9;
                next_code = 258;
            }
            prefix = p as u16;
        }
    }

    emit(prefix, code_size, &mut out, &mut bit_buf, &mut bit_cnt);
    emit(EOI, code_size, &mut out, &mut bit_buf, &mut bit_cnt);
    if bit_cnt > 0 {
        out.push((bit_buf & 0xFF) as u8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_encoder_writes_valid_gif89a_stream() {
        let mut buf = Vec::new();
        let pal = build_232_palette();
        write_gif_header(&mut buf, 8, 8, &pal).unwrap();
        let pixels = vec![42u8; 64];
        write_gif_frame(&mut buf, 8, 8, 8, &pixels).unwrap();
        buf.push(0x3B);
        assert_eq!(&buf[..6], b"GIF89a");
        assert_eq!(*buf.last().unwrap(), 0x3B);
        assert!(buf.len() > 780);
    }

    #[test]
    fn resolution_scaling_preserves_even_bounds() {
        assert_eq!(compute_scaled_dimensions(1920, 1080, RecResolution::R480p), (854, 480));
        assert_eq!(compute_scaled_dimensions(1920, 1080, RecResolution::R720p), (1280, 720));
        assert_eq!(compute_scaled_dimensions(1920, 1080, RecResolution::R1080p), (1920, 1080));
        assert_eq!(compute_scaled_dimensions(1920, 1080, RecResolution::Native), (1920, 1080));
        let (w, h) = compute_scaled_dimensions(801, 601, RecResolution::R480p);
        assert_eq!(w % 2, 0);
        assert_eq!(h % 2, 0);
    }

    #[test]
    fn rec_clock_pause_excludes_paused_duration_and_stays_monotonic() {
        let clk = RecClock::new();
        std::thread::sleep(Duration::from_millis(25));
        let t1 = clk.elapsed_100ns();
        assert!(t1 >= 150_000, "elapsed {t1}");
        clk.set_paused(true);
        std::thread::sleep(Duration::from_millis(45));
        let t_paused = clk.elapsed_100ns();
        clk.set_paused(false);
        std::thread::sleep(Duration::from_millis(20));
        let t2 = clk.elapsed_100ns();
        assert!((t_paused - t1).abs() < 80_000, "clock drifted while paused: t1={t1} tp={t_paused}");
        assert!(t2 > t_paused);
    }

    #[test]
    fn audio_mixer_silence_pads_and_soft_saturates() {
        let sys = Mutex::new(VecDeque::from(vec![0.8_f32, -0.8, 0.9, -0.9]));
        let mic = Mutex::new(VecDeque::from(vec![0.8_f32, -0.8]));
        let mut pcm = Vec::new();
        drain_mixed_pcm_chunk(Some(&sys), Some(&mic), 4, &mut pcm);
        assert_eq!(pcm.len(), 8);
        // Saturated loudly without wrapping i16 sign
        assert!(pcm[0] > 28000);
        assert!(pcm[1] < -28000);
        // Remaining unread tail silence-padded cleanly to 0
        assert_eq!(pcm[4], 0);
        assert_eq!(pcm[7], 0);
    }

    #[test]
    #[ignore = "live GDI+WASAPI+MediaFoundation MP4 recording smoke check"]
    fn live_mp4_recording_av_sync_and_duration_smoke() {
        use windows::Win32::Media::MediaFoundation::{
            IMFSourceReader, MFCreateSourceReaderFromURL, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
            MF_SOURCE_READER_FIRST_VIDEO_STREAM,
        };

        unsafe {
            let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
            assert!(mf_ok, "MFStartup failed");

            let out_path = crate::logger::log_dir()
                .join("Recordings")
                .join("smoke_verify_sync.mp4");
            let _ = std::fs::create_dir_all(out_path.parent().unwrap());
            let _ = std::fs::remove_file(&out_path);

            let opts = RecordJobOptions {
                x: 0,
                y: 0,
                src_w: 640,
                src_h: 360,
                format: RecordFormat::Mp4,
                resolution: RecResolution::R480p,
                fps: 30,
                bitrate_bps: 3_000_000,
                show_cursor: true,
                record_system_audio: true,
                record_mic_audio: false,
                audio_output_device_id: None,
                audio_input_device_id: None,
                exclude_notch: false,
                max_duration_secs: 0,
                click_ripple_enabled: false,
            };
            let (out_w, out_h) = compute_scaled_dimensions(opts.src_w, opts.src_h, opts.resolution);
            let stop = Arc::new(AtomicBool::new(false));
            let paused = Arc::new(AtomicBool::new(false));
            let st = Arc::new(Mutex::new(ScreenRecorderState::default()));

            let stop_c = stop.clone();
            let paused_c = paused.clone();
            let st_c = st.clone();
            let path_c = out_path.clone();
            let opts_c = opts.clone();
            let rec_t = std::thread::spawn(move || {
                record_mp4_loop(0, &opts_c, out_w, out_h, &path_c, &stop_c, &paused_c, &st_c)
            });

            let wait_t0 = Instant::now();
            while wait_t0.elapsed() < Duration::from_secs(9) {
                if let Ok(g) = st.lock() {
                    if g.elapsed_secs >= 4.0 {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            stop.store(true, Ordering::SeqCst);
            let rec_res = rec_t.join().expect("recorder thread panicked");
            assert!(rec_res.is_ok(), "record_mp4_loop failed: {rec_res:?}");
            let reported_secs = st.lock().map(|g| g.elapsed_secs as f64).unwrap_or(0.0);

            let meta = std::fs::metadata(&out_path).expect("output MP4 missing");
            assert!(meta.len() > 25_000, "MP4 too small: {}", meta.len());

            // Inspect written MP4 streams directly with Media Foundation SourceReader
            let url = HSTRING::from(out_path.to_string_lossy().as_ref());
            let reader: IMFSourceReader =
                MFCreateSourceReaderFromURL(&url, None).expect("MFCreateSourceReaderFromURL failed");

            let count_stream = |stream_idx: u32| -> (usize, i64, i64) {
                let mut cnt = 0usize;
                let mut first_ts = -1i64;
                let mut last_ts = 0i64;
                loop {
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample = None;
                    if reader
                        .ReadSample(stream_idx, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                        .is_err()
                    {
                        break;
                    }
                    if (flags & 0x0000_0002) != 0 {
                        // MF_SOURCE_READERF_ENDOFSTREAM
                        break;
                    }
                    if sample.is_some() {
                        if first_ts < 0 {
                            first_ts = ts;
                        }
                        last_ts = ts;
                        cnt += 1;
                    }
                }
                (cnt, first_ts.max(0), last_ts)
            };

            let (v_cnt, v_t0, v_t1) = count_stream(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32);
            let (a_cnt, a_t0, a_t1) = count_stream(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32);
            let v_dur_s = (v_t1 - v_t0) as f64 / 10_000_000.0;
            let a_dur_s = (a_t1 - a_t0) as f64 / 10_000_000.0;

            println!(
                "MP4 INSPECT: size={} bytes | clock={reported_secs:.3}s | VIDEO frames={} span={v_dur_s:.3}s (t0={:.3}s..t1={:.3}s) | AUDIO packets={} span={a_dur_s:.3}s (t0={:.3}s..t1={:.3}s)",
                meta.len(),
                v_cnt,
                v_t0 as f64 / 10_000_000.0,
                v_t1 as f64 / 10_000_000.0,
                a_cnt,
                a_t0 as f64 / 10_000_000.0,
                a_t1 as f64 / 10_000_000.0,
            );

            assert!(v_cnt >= 110, "expected smooth >=110 frames over >=4.0s, got {v_cnt}");
            assert!((v_dur_s - reported_secs).abs() < 0.25, "video duration drift/speed-up: v={v_dur_s:.3}s clock={reported_secs:.3}s");
            assert!(a_cnt >= 175, "expected continuous AAC audio packets, got {a_cnt}");
            assert!((a_dur_s - v_dur_s).abs() < 0.25, "A/V duration mismatch: a={a_dur_s:.3}s v={v_dur_s:.3}s");

            drop(reader);
            let _ = std::fs::remove_file(&out_path);
            let _ = MFShutdown();
            if co_ok {
                CoUninitialize();
            }
        }
    }

    #[test]
    fn unlimited_recorder_default_removes_180s_cap() {
        let cfg = RecorderConfig::default();
        assert_eq!(cfg.max_duration_secs, 0);
        assert_eq!(cfg.max_duration_label(), "Unlimited");
        let opts = RecordJobOptions::from_config(0, 0, 1920, 1080, &cfg);
        assert_eq!(opts.max_duration_secs, 0);

        let mut custom = cfg.clone();
        custom.max_duration_secs = 300;
        assert_eq!(custom.max_duration_label(), "5 min");
        let opts_lim = RecordJobOptions::from_config(0, 0, 1920, 1080, &custom);
        assert_eq!(opts_lim.max_duration_secs, 300);
    }
}
