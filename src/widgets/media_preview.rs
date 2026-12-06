//! Native Windows Quick Look Preview Engines:
//! - Video & Audio playback via Windows Media Foundation (`IMFMediaEngine`) with Play/Pause, Stop,
//!   Seekbar, Timestamps, Volume/Mute, and live video frame -> Direct2D bitmap transfer.
//! - PDF page rendering via native WinRT `Windows.Data.Pdf.PdfDocument` -> PNG -> Direct2D bitmap.
//! - Safe bounded UTF-8 text/code file reader for instant Quick Look scrolling.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use windows::core::{implement, BSTR, HSTRING};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1RenderTarget, D2D1_BITMAP_PROPERTIES,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnDemand,
};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFMediaEngine, IMFMediaEngineClassFactory,
    IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, MFARGB, MFCreateAttributes, MFStartup,
    MFSTARTUP_NOSOCKET, MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_EVENT_CANPLAY,
    MF_MEDIA_ENGINE_EVENT_DURATIONCHANGE, MF_MEDIA_ENGINE_EVENT_ENDED,
    MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA,
    MF_MEDIA_ENGINE_EVENT_PAUSE, MF_MEDIA_ENGINE_EVENT_PLAY, MF_MEDIA_ENGINE_EVENT_PLAYING,
    MF_MEDIA_ENGINE_EVENT_TIMEUPDATE, MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_VERSION,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, CLSCTX_INPROC_SERVER};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::logger;

pub const WM_APP_MEDIA_PREVIEW_EVENT: u32 = 0x8000 + 42;
pub const WM_APP_PDF_PAGE_READY: u32 = 0x8000 + 43;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    Image,
    Video,
    Audio,
    TextCode,
    Pdf,
    Unsupported,
}

pub fn classify_preview_path(path: &Path) -> PreviewKind {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "ico" => PreviewKind::Image,
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "wmv" => PreviewKind::Video,
        "mp3" | "wav" | "m4a" | "flac" | "ogg" | "aac" | "wma" => PreviewKind::Audio,
        "pdf" => PreviewKind::Pdf,
        "txt" | "md" | "json" | "xml" | "csv" | "log" | "rs" | "py" | "js" | "ts" | "tsx"
        | "jsx" | "cpp" | "cc" | "c" | "h" | "hpp" | "cs" | "go" | "java" | "kt" | "html"
        | "htm" | "css" | "toml" | "yaml" | "yml" | "ini" | "cfg" | "sh" | "ps1" | "sql"
        | "bat" | "cmd" => PreviewKind::TextCode,
        _ => {
            if let Ok(bytes) = fs::read(path) {
                let sample = &bytes[..bytes.len().min(4096)];
                if !sample.is_empty() && std::str::from_utf8(sample).is_ok() {
                    return PreviewKind::TextCode;
                }
            }
            PreviewKind::Unsupported
        }
    }
}

pub fn format_time_secs(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "0:00".to_string();
    }
    let total = secs.floor() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}

// =================================================================================================
// Media Foundation Player (`IMFMediaEngine`) for Native Video & Audio Playback inside Lightbox
// =================================================================================================

#[implement(IMFMediaEngineNotify)]
struct EngineNotify {
    hwnd_raw: usize,
    shared: Arc<Mutex<MediaEventState>>,
}

#[derive(Default)]
struct MediaEventState {
    ended: bool,
    error_msg: Option<String>,
    metadata_ready: bool,
}

impl IMFMediaEngineNotify_Impl for EngineNotify_Impl {
    fn EventNotify(
        &self,
        event: u32,
        param1: usize,
        _param2: u32,
    ) -> windows_core::Result<()> {
        if let Ok(mut g) = self.shared.lock() {
            let ev = windows::Win32::Media::MediaFoundation::MF_MEDIA_ENGINE_EVENT(event as i32);
            if ev == MF_MEDIA_ENGINE_EVENT_ENDED {
                g.ended = true;
            } else if ev == MF_MEDIA_ENGINE_EVENT_ERROR {
                g.error_msg = Some(format!("Media playback error (code {param1})"));
            } else if ev == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA
                || ev == MF_MEDIA_ENGINE_EVENT_CANPLAY
                || ev == MF_MEDIA_ENGINE_EVENT_DURATIONCHANGE
            {
                g.metadata_ready = true;
            }
            let _ = (MF_MEDIA_ENGINE_EVENT_PLAY, MF_MEDIA_ENGINE_EVENT_PLAYING, MF_MEDIA_ENGINE_EVENT_PAUSE, MF_MEDIA_ENGINE_EVENT_TIMEUPDATE);
        }
        let hwnd = HWND(self.hwnd_raw as _);
        if !hwnd.is_invalid() {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_MEDIA_PREVIEW_EVENT, WPARAM(event as usize), LPARAM(0));
            }
        }
        Ok(())
    }
}

pub struct MediaPreviewPlayer {
    mf_started: bool,
    engine: Option<IMFMediaEngine>,
    _notify_cb: Option<IMFMediaEngineNotify>,
    shared: Arc<Mutex<MediaEventState>>,
    wic_factory: Option<IWICImagingFactory>,
    wic_frame: Option<IWICBitmap>,
    wic_size: (u32, u32),
    pub d2d_frame: Option<ID2D1Bitmap>,
    pub is_video: bool,
    pub path: Option<PathBuf>,
    pub title: String,
    pub playing: bool,
    pub duration_secs: f64,
    pub position_secs: f64,
    pub volume: f64,
    pub muted: bool,
    pub error: Option<String>,
}

impl MediaPreviewPlayer {
    pub fn new() -> Self {
        Self {
            mf_started: false,
            engine: None,
            _notify_cb: None,
            shared: Arc::new(Mutex::new(MediaEventState::default())),
            wic_factory: None,
            wic_frame: None,
            wic_size: (0, 0),
            d2d_frame: None,
            is_video: false,
            path: None,
            title: String::new(),
            playing: false,
            duration_secs: 0.0,
            position_secs: 0.0,
            volume: 0.85,
            muted: false,
            error: None,
        }
    }

    pub fn close(&mut self) {
        if let Some(eng) = self.engine.take() {
            unsafe {
                let _ = eng.Pause();
                let _ = eng.Shutdown();
            }
        }
        self._notify_cb = None;
        self.wic_frame = None;
        self.wic_size = (0, 0);
        self.d2d_frame = None;
        self.path = None;
        self.title.clear();
        self.playing = false;
        self.duration_secs = 0.0;
        self.position_secs = 0.0;
        self.error = None;
    }

    pub fn open(&mut self, hwnd: HWND, path: &Path, is_video: bool) {
        self.close();
        self.is_video = is_video;
        self.path = Some(path.to_path_buf());
        self.title = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Media")
            .to_string();

        if let Ok(mut g) = self.shared.lock() {
            *g = MediaEventState::default();
        }

        unsafe {
            if !self.mf_started {
                if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                    let msg = format!("MFStartup failed: {e}");
                    logger::warn(&format!("[preview] {msg}"));
                    self.error = Some(msg);
                    return;
                }
                self.mf_started = true;
            }

            let mut attrs_opt = None;
            if let Err(e) = MFCreateAttributes(&mut attrs_opt, 2) {
                self.error = Some(format!("MFCreateAttributes failed: {e}"));
                return;
            }
            let Some(attrs) = attrs_opt else {
                self.error = Some("Missing IMFAttributes".into());
                return;
            };

            let cb: IMFMediaEngineNotify = EngineNotify {
                hwnd_raw: hwnd.0 as usize,
                shared: self.shared.clone(),
            }
            .into();
            let _ = attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &cb);
            if is_video {
                let _ = attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32);
            }

            let factory: IMFMediaEngineClassFactory =
                match CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_ALL) {
                    Ok(f) => f,
                    Err(e) => {
                        self.error = Some(format!("MediaEngine factory failed: {e}"));
                        return;
                    }
                };

            let eng = match factory.CreateInstance(0, &attrs) {
                Ok(e) => e,
                Err(e) => {
                    self.error = Some(format!("MediaEngine CreateInstance failed: {e}"));
                    return;
                }
            };

            let _ = eng.SetVolume(self.volume);
            let _ = eng.SetMuted(self.muted);
            let url = BSTR::from(path.to_string_lossy().as_ref());
            if let Err(e) = eng.SetSource(&url) {
                self.error = Some(format!("Cannot load media: {e}"));
                return;
            }
            let _ = eng.Play();
            self.playing = true;
            self._notify_cb = Some(cb);
            self.engine = Some(eng);
            logger::event(&format!(
                "[preview] started MediaFoundation {} playback: {}",
                if is_video { "video" } else { "audio" },
                path.display()
            ));
        }
    }

    pub fn toggle_play_pause(&mut self) {
        let Some(eng) = &self.engine else { return };
        unsafe {
            if self.playing {
                let _ = eng.Pause();
                self.playing = false;
            } else {
                if self.duration_secs > 0.0 && self.position_secs >= self.duration_secs - 0.15 {
                    let _ = eng.SetCurrentTime(0.0);
                    self.position_secs = 0.0;
                }
                let _ = eng.Play();
                self.playing = true;
            }
        }
    }

    pub fn stop(&mut self) {
        let Some(eng) = &self.engine else { return };
        unsafe {
            let _ = eng.Pause();
            let _ = eng.SetCurrentTime(0.0);
            self.playing = false;
            self.position_secs = 0.0;
        }
    }

    pub fn seek_ratio(&mut self, ratio: f32) {
        let Some(eng) = &self.engine else { return };
        if self.duration_secs <= 0.0 || !self.duration_secs.is_finite() {
            return;
        }
        let target = (ratio.clamp(0.0, 1.0) as f64) * self.duration_secs;
        unsafe {
            let _ = eng.SetCurrentTime(target);
        }
        self.position_secs = target;
    }

    pub fn set_volume(&mut self, ratio: f32) {
        self.volume = (ratio as f64).clamp(0.0, 1.0);
        if self.volume > 0.01 && self.muted {
            self.muted = false;
        }
        if let Some(eng) = &self.engine {
            unsafe {
                let _ = eng.SetMuted(self.muted);
                let _ = eng.SetVolume(self.volume);
            }
        }
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(eng) = &self.engine {
            unsafe {
                let _ = eng.SetMuted(self.muted);
            }
        }
    }

    /// Polls current timeline + transfers any new decoded video frame onto `d2d_frame`.
    pub fn tick_and_sync_video(&mut self, rt: &ID2D1RenderTarget) {
        if let Ok(mut g) = self.shared.lock() {
            if let Some(err) = g.error_msg.take() {
                self.error = Some(err);
                self.playing = false;
            }
            if g.ended {
                g.ended = false;
                self.playing = false;
            }
        }
        let Some(eng) = &self.engine else { return };
        unsafe {
            let dur = eng.GetDuration();
            if dur.is_finite() && dur > 0.0 {
                self.duration_secs = dur;
            }
            let pos = eng.GetCurrentTime();
            if pos.is_finite() && pos >= 0.0 {
                self.position_secs = pos;
            }

            if self.is_video && eng.OnVideoStreamTick().is_ok() {
                let (mut nw, mut nh) = (0u32, 0u32);
                if eng.GetNativeVideoSize(Some(&mut nw), Some(&mut nh)).is_ok() && nw > 0 && nh > 0 {
                    // Scale transfer surface cleanly up to 768x432 max for instant D2D upload
                    let max_w = 768.0_f32;
                    let max_h = 432.0_f32;
                    let scale = (max_w / nw as f32).min(max_h / nh as f32).min(1.0);
                    let tw = ((nw as f32 * scale).round() as u32).max(2);
                    let th = ((nh as f32 * scale).round() as u32).max(2);

                    if self.wic_factory.is_none() {
                        self.wic_factory = CoCreateInstance(
                            &CLSID_WICImagingFactory,
                            None,
                            CLSCTX_INPROC_SERVER,
                        )
                        .ok();
                    }
                    if self.wic_frame.is_none() || self.wic_size != (tw, th) {
                        if let Some(wic) = &self.wic_factory {
                            self.wic_frame = wic
                                .CreateBitmap(
                                    tw,
                                    th,
                                    &GUID_WICPixelFormat32bppBGRA,
                                    WICBitmapCacheOnDemand,
                                )
                                .ok();
                            self.wic_size = (tw, th);
                        }
                    }

                    if let Some(wic_bmp) = &self.wic_frame {
                        let dst_rect = RECT {
                            left: 0,
                            top: 0,
                            right: tw as i32,
                            bottom: th as i32,
                        };
                        let bg = MFARGB {
                            rgbRed: 8,
                            rgbGreen: 10,
                            rgbBlue: 15,
                            rgbAlpha: 255,
                        };
                        if eng.TransferVideoFrame(wic_bmp, None, &dst_rect, Some(&bg)).is_ok() {
                            let props = D2D1_BITMAP_PROPERTIES {
                                pixelFormat: D2D1_PIXEL_FORMAT {
                                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                                },
                                dpiX: 96.0,
                                dpiY: 96.0,
                            };
                            if let Ok(d2d_bmp) = rt.CreateBitmapFromWicBitmap(wic_bmp, Some(&props)) {
                                self.d2d_frame = Some(d2d_bmp);
                            }
                        }
                    }
                }
            }
        }
    }
}

// =================================================================================================
// Native WinRT PDF Preview (`Windows.Data.Pdf.PdfDocument`)
// =================================================================================================

#[derive(Default)]
pub struct PdfRenderSlot {
    pub path: Option<PathBuf>,
    pub page_index: u32,
    pub page_count: u32,
    pub png_bytes: Option<Vec<u8>>,
    pub rev: u64,
    pub loading: bool,
    pub error: Option<String>,
}

pub struct PdfPreviewState {
    pub shared: Arc<Mutex<PdfRenderSlot>>,
    pub cached_rev: u64,
    pub cached_bmp: Option<ID2D1Bitmap>,
}

impl PdfPreviewState {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Mutex::new(PdfRenderSlot::default())),
            cached_rev: 0,
            cached_bmp: None,
        }
    }

    pub fn clear(&mut self) {
        if let Ok(mut g) = self.shared.lock() {
            *g = PdfRenderSlot::default();
        }
        self.cached_rev = 0;
        self.cached_bmp = None;
    }

    pub fn request_page(&mut self, hwnd: HWND, path: PathBuf, page_idx: u32) {
        let rev_next = {
            let Ok(mut g) = self.shared.lock() else { return };
            g.path = Some(path.clone());
            g.page_index = page_idx;
            g.loading = true;
            g.error = None;
            g.rev += 1;
            g.rev
        };
        let slot = self.shared.clone();
        let hwnd_raw = hwnd.0 as usize;
        std::thread::spawn(move || unsafe {
            let ro_init = RoInitialize(RO_INIT_MULTITHREADED).is_ok();
            let res = render_pdf_page_winrt(&path, page_idx);
            if ro_init {
                RoUninitialize();
            }
            if let Ok(mut g) = slot.lock() {
                if g.rev == rev_next {
                    g.loading = false;
                    match res {
                        Ok((total, bytes)) => {
                            g.page_count = total;
                            g.png_bytes = Some(bytes);
                            g.rev += 1;
                        }
                        Err(e) => {
                            g.error = Some(e);
                        }
                    }
                }
            }
            let h = HWND(hwnd_raw as _);
            if !h.is_invalid() {
                let _ = PostMessageW(Some(h), WM_APP_PDF_PAGE_READY, WPARAM(0), LPARAM(0));
            }
        });
    }
}

fn render_pdf_page_winrt(path: &Path, page_idx: u32) -> Result<(u32, Vec<u8>), String> {
    let hpath = HSTRING::from(path.to_string_lossy().as_ref());
    let file = StorageFile::GetFileFromPathAsync(&hpath)
        .map_err(|e| format!("StorageFile failed: {e}"))?
        .join()
        .map_err(|e| format!("Cannot open PDF file: {e}"))?;
    let doc = PdfDocument::LoadFromFileAsync(&file)
        .map_err(|e| format!("PdfDocument load failed: {e}"))?
        .join()
        .map_err(|e| format!("Invalid or encrypted PDF: {e}"))?;

    let count = doc.PageCount().unwrap_or(1).max(1);
    let idx = page_idx.min(count - 1);
    let page = doc.GetPage(idx).map_err(|e| format!("PDF GetPage failed: {e}"))?;

    let opts = PdfPageRenderOptions::new().map_err(|e| format!("PdfPageRenderOptions: {e}"))?;
    let _ = opts.SetDestinationWidth(840);
    let _ = opts.SetBackgroundColor(windows::UI::Color {
        A: 255,
        R: 248,
        G: 249,
        B: 252,
    });

    let stream = InMemoryRandomAccessStream::new().map_err(|e| format!("InMemoryStream: {e}"))?;
    page.RenderWithOptionsToStreamAsync(&stream, &opts)
        .map_err(|e| format!("RenderWithOptionsToStreamAsync: {e}"))?
        .join()
        .map_err(|e| format!("PDF render failed: {e}"))?;

    let sz = stream.Size().unwrap_or(0) as usize;
    let _ = stream.Seek(0);
    let input = stream.GetInputStreamAt(0).map_err(|e| format!("GetInputStreamAt: {e}"))?;
    let reader = DataReader::CreateDataReader(&input).map_err(|e| format!("CreateDataReader: {e}"))?;
    let loaded = reader
        .LoadAsync(sz as u32)
        .map_err(|e| format!("LoadAsync: {e}"))?
        .join()
        .map_err(|e| format!("DataReader Load: {e}"))?;
    let mut bytes = vec![0u8; loaded as usize];
    reader
        .ReadBytes(&mut bytes)
        .map_err(|e| format!("ReadBytes: {e}"))?;
    Ok((count, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_all_quick_look_extensions() {
        assert_eq!(classify_preview_path(Path::new("clip.png")), PreviewKind::Image);
        assert_eq!(classify_preview_path(Path::new("movie.mp4")), PreviewKind::Video);
        assert_eq!(classify_preview_path(Path::new("song.mp3")), PreviewKind::Audio);
        assert_eq!(classify_preview_path(Path::new("main.rs")), PreviewKind::TextCode);
        assert_eq!(classify_preview_path(Path::new("spec.pdf")), PreviewKind::Pdf);
        assert_eq!(format_time_secs(125.4), "2:05");
    }
}
