//! Pure OLED Black Direct2D Transform Studio Window (`Nens Transform Studio`)
//! Split Studio layout with instant OLED shimmer opening, background MTA probing/decoding,
//! real-time before/after preview & video scrubber, fixed odometer layout, and job cancellation.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory, ID2D1Factory1,
    ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES, D2D1_BITMAP_PROPERTIES1,
    D2D1_CAP_STYLE_ROUND, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_GAMMA_2_2, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_UNSPECIFIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromWindow,
    ScreenToClient, SetWindowRgn, ValidateRect, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_PATHMUSTEXIST,
    FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, KillTimer, LoadCursorW,
    PostMessageW, RegisterClassW, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer,
    ShowWindow, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, HTCAPTION, IDC_ARROW, LWA_ALPHA, SW_MINIMIZE,
    SW_SHOW, WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT, WM_TIMER,
    WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_MINIMIZEBOX, WS_POPUP,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::config::TransformPreset;
use crate::render::geometry::create_squircle_rect_path;
use crate::util::spring::{Spring, SymmetricWindowAnim};
use crate::widgets::transform_studio::{
    build_batch_queue, classify_files, estimate_output_size, execute_transform_job_with_batch,
    format_human_size, generate_live_image_preview_bgra, install_portable_ffmpeg,
    is_needs_ffmpeg_error, probe_and_decode_preview_mta, AudioTargetFormat, BatchItemStatus,
    BatchProgressUpdate, BatchQueueItem, ConvertFormat, FileCategory, MediaProbeInfo,
    PreviewResult, RotateOp, SaveTarget, TargetSizePreset, TransformOptions, TransformOutcome,
    TransformTool, VideoResolution, VideoTargetFormat, NEEDS_FFMPEG_PREFIX,
};
use crate::win32::drag_drop::{DropMailbox, NotchDropTarget, WM_APP_FILES_DROPPED};

pub const WM_APP_TRANSFORM_DONE: u32 = 0x8000 + 67;
const WM_APP_TRANSFORM_PREVIEW_READY: u32 = 0x8000 + 66;
const WM_APP_TRANSFORM_JOB_PROGRESS: u32 = 0x8000 + 71;
const WM_APP_TRANSFORM_JOB_COMPLETE: u32 = 0x8000 + 72;
const WM_APP_FFMPEG_INSTALL_PROGRESS: u32 = 0x8000 + 73;
const WM_APP_FFMPEG_INSTALL_DONE: u32 = 0x8000 + 74;
const TIMER_STUDIO_ANIM: usize = 9103;
const STUDIO_ANIM_INTERVAL_MS: u32 = 8;

const WIN_W_DIP: f32 = 780.0;
const WIN_H_DIP: f32 = 560.0;

#[derive(Debug, Clone)]
pub struct TransformDoneResult {
    pub outcome: Result<TransformOutcome, String>,
    pub updated_presets: Option<Vec<TransformPreset>>,
    pub updated_custom_dir: Option<String>,
}

#[derive(Default)]
struct PreviewMailbox {
    gen: u64,
    after_gen: u64,
    orig: Option<PreviewResult>,
    after: Option<(u32, u32, Vec<u8>)>,
    is_seek_only: bool,
    seek_frame: Option<(u32, u32, Vec<u8>)>,
}

#[derive(Debug, Clone, Copy)]
enum DragControl {
    SplitSlider(D2D_RECT_F),
    TrimStart(D2D_RECT_F),
    TrimEnd(D2D_RECT_F),
}

#[derive(Debug, Clone)]
enum StudioAct {
    SelectTool(TransformTool),
    SelectFormat(ConvertFormat),
    ToggleSaveMenu,
    CloseSaveMenu,
    SelectSaveTarget(SaveTarget),
    PickCustomFolder,
    AdjustQuality(i16),
    AdjustResizePct(i32),
    SelectRotate(RotateOp),
    AdjustBgTolerance(i16),
    CycleRenamePrefix,
    ApplyPreset(usize),
    SaveNewPreset,
    AddFiles,
    RemoveFile(usize),
    BatchSwapLeft(usize),
    PdfOrderMoveLeft(usize),
    PdfOrderMoveRight(usize),
    PdfOrderRemove(usize),
    PdfOrderReset,
    RunJob,
    CancelJob,
    RunSendPhone,
    InstallFfmpeg,
    MinimizeWin,
    CloseWin,
    CyclePageRange,
    CyclePdfRotateDeg,
    TogglePdfImgFormat,
    ToggleVideoFormat,
    CycleVideoRes,
    AdjustTrimStart(i32),
    AdjustTrimEnd(i32),
    ToggleAudioFormat,
    CycleAudioBitrate,
    SetTargetSize(TargetSizePreset),
    AdjustCustomTargetMb(f32),
    ToggleHoldOriginal,
    DragControlStart(DragControl),
}

#[derive(Clone)]
struct HitBox {
    r: D2D_RECT_F,
    act: StudioAct,
}

struct StudioRenderer {
    _d3d: ID3D11Device,
    swap_chain: IDXGISwapChain1,
    d2d_factory: ID2D1Factory1,
    dc: ID2D1DeviceContext,
    _target_bmp: Option<ID2D1Bitmap1>,
    _dwrite: IDWriteFactory,
    f_h1: IDWriteTextFormat,
    f_bold: IDWriteTextFormat,
    f_small: IDWriteTextFormat,
    f_mono: IDWriteTextFormat,
    round_stroke: Option<ID2D1StrokeStyle>,
    br_fill: ID2D1SolidColorBrush,
    br_text: ID2D1SolidColorBrush,
    br_rim: ID2D1SolidColorBrush,
    orig_bmp: Option<ID2D1Bitmap>,
    after_bmp: Option<ID2D1Bitmap>,
    w_px: u32,
    h_px: u32,
    dpi_scale: f32,
}

struct StudioBridge {
    hwnd: usize,
    notch_hwnd: usize,
    files: Vec<PathBuf>,
    opts: TransformOptions,
    presets: Vec<TransformPreset>,
    presets_dirty: bool,
    custom_dir_dirty: bool,
    save_menu_open: bool,
    save_menu_t: Spring,
    save_btn_rect: D2D_RECT_F,
    busy: bool,
    ffmpeg_installing: bool,
    needs_ffmpeg_cta: bool,
    status_kind: u8,
    progress: f32,
    status_msg: String,
    scroll_y: f32,
    hover_pt: (f32, f32),
    last_hover_hit_idx: Option<usize>,
    hits: Vec<HitBox>,
    window_anim: SymmetricWindowAnim,
    tool_hl_x: Spring,
    tool_hl_y: Spring,
    tool_hl_w: Spring,
    tool_hl_h: Spring,
    tile_hover: [Spring; 9],
    progress_anim: Spring,
    odo_digits: Vec<(u8, Spring)>,
    last_odo_text: String,
    ctrl_slide_y: Spring,
    ctrl_fade: Spring,
    preview_gen: u64,
    after_gen: u64,
    preview_loading: bool,
    shimmer_phase: f32,
    probe_info: Option<MediaProbeInfo>,
    cached_orig_raw: Option<(u32, u32, Vec<u8>)>,
    split_ratio: f32,
    hold_original: bool,
    drag_ctrl: Option<DragControl>,
    timer_running: bool,
    cancel_flag: Arc<AtomicBool>,
    batch_items: Vec<BatchQueueItem>,
    batch_current: usize,
    batch_total: usize,
    target_size_preset: TargetSizePreset,
    custom_target_mb: f32,
    drop_mailbox: Arc<Mutex<DropMailbox>>,
    _drop_target: Option<IDropTarget>,
    renderer: Option<StudioRenderer>,
}

unsafe impl Send for StudioRenderer {}
unsafe impl Send for StudioBridge {}

static STUDIO_BRIDGE: OnceLock<Arc<Mutex<StudioBridge>>> = OnceLock::new();
static STUDIO_RESULT: OnceLock<Arc<Mutex<Option<TransformDoneResult>>>> = OnceLock::new();
static PREVIEW_MAILBOX: OnceLock<Arc<Mutex<PreviewMailbox>>> = OnceLock::new();
static BATCH_MAILBOX: OnceLock<Arc<Mutex<Vec<BatchProgressUpdate>>>> = OnceLock::new();
static CLASS_REG: OnceLock<()> = OnceLock::new();

fn batch_mailbox() -> &'static Arc<Mutex<Vec<BatchProgressUpdate>>> {
    BATCH_MAILBOX.get_or_init(|| Arc::new(Mutex::new(Vec::new())))
}

fn bridge() -> &'static Arc<Mutex<StudioBridge>> {
    STUDIO_BRIDGE.get_or_init(|| {
        Arc::new(Mutex::new(StudioBridge {
            hwnd: 0,
            notch_hwnd: 0,
            files: Vec::new(),
            opts: TransformOptions::default(),
            presets: crate::config::default_transform_presets(),
            presets_dirty: false,
            custom_dir_dirty: false,
            save_menu_open: false,
            save_menu_t: Spring::from_freq_damping(0.0, 26.0, 0.84),
            save_btn_rect: D2D_RECT_F { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 },
            busy: false,
            ffmpeg_installing: false,
            needs_ffmpeg_cta: false,
            status_kind: 0,
            progress: 0.0,
            status_msg: "Drop files here or pick a local tool".into(),
            scroll_y: 0.0,
            hover_pt: (-1.0, -1.0),
            last_hover_hit_idx: None,
            hits: Vec::new(),
            window_anim: SymmetricWindowAnim::new_opening(),
            tool_hl_x: Spring::from_freq_damping(18.0, 26.0, 0.76),
            tool_hl_y: Spring::from_freq_damping(106.0, 26.0, 0.76),
            tool_hl_w: Spring::from_freq_damping(140.0, 26.0, 0.76),
            tool_hl_h: Spring::from_freq_damping(30.0, 26.0, 0.76),
            tile_hover: std::array::from_fn(|_| Spring::from_freq_damping(0.0, 22.0, 0.76)),
            progress_anim: Spring::from_freq_damping(0.0, 18.0, 0.85),
            odo_digits: Vec::new(),
            last_odo_text: String::new(),
            ctrl_slide_y: Spring::from_freq_damping(0.0, 26.0, 0.94),
            ctrl_fade: Spring::from_freq_damping(1.0, 22.0, 0.96),
            preview_gen: 0,
            after_gen: 0,
            preview_loading: false,
            shimmer_phase: 0.0,
            probe_info: None,
            cached_orig_raw: None,
            split_ratio: 0.52,
            hold_original: false,
            drag_ctrl: None,
            timer_running: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            batch_items: Vec::new(),
            batch_current: 0,
            batch_total: 0,
            target_size_preset: TargetSizePreset::Off,
            custom_target_mb: 5.0,
            drop_mailbox: Arc::new(Mutex::new(DropMailbox::default())),
            _drop_target: None,
            renderer: None,
        }))
    })
}

fn result_box() -> &'static Arc<Mutex<Option<TransformDoneResult>>> {
    STUDIO_RESULT.get_or_init(|| Arc::new(Mutex::new(None)))
}

fn preview_mailbox() -> &'static Arc<Mutex<PreviewMailbox>> {
    PREVIEW_MAILBOX.get_or_init(|| Arc::new(Mutex::new(PreviewMailbox::default())))
}

pub fn take_transform_result() -> Option<TransformDoneResult> {
    result_box().lock().ok()?.take()
}

unsafe fn ensure_studio_timer(hwnd: HWND, g: &mut StudioBridge) {
    if !g.timer_running && !hwnd.is_invalid() {
        let _ = SetTimer(Some(hwnd), TIMER_STUDIO_ANIM, STUDIO_ANIM_INTERVAL_MS, None);
        g.timer_running = true;
    }
}

fn schedule_full_preview_probe(hwnd: HWND, g: &mut StudioBridge) {
    g.preview_gen = g.preview_gen.wrapping_add(1);
    g.after_gen = g.after_gen.wrapping_add(1);
    g.probe_info = None;
    g.cached_orig_raw = None;
    g.hold_original = false;
    if let Some(ref mut r) = g.renderer {
        r.orig_bmp = None;
        r.after_bmp = None;
    }
    let Some(first) = g.files.first().cloned() else {
        g.preview_loading = false;
        return;
    };
    g.preview_loading = true;
    g.shimmer_phase = 0.0;
    unsafe { ensure_studio_timer(hwnd, g); }

    let gen = g.preview_gen;
    let agen = g.after_gen;
    let opts = g.opts.clone();
    let cat = classify_files(&g.files);
    let seek_secs = if cat == FileCategory::Video {
        g.opts.trim_start_sec as f64
    } else {
        0.0
    };
    let studio_raw = hwnd.0 as usize;

    std::thread::spawn(move || {
        let orig = probe_and_decode_preview_mta(&first, seek_secs, 440);
        let after = if cat == FileCategory::Image {
            orig.as_ref()
                .and_then(|res| generate_live_image_preview_bgra(res.width, res.height, &res.bgra, &opts))
        } else {
            None
        };
        if let Ok(mut mb) = preview_mailbox().lock() {
            mb.gen = gen;
            mb.after_gen = agen;
            mb.orig = orig;
            mb.after = after;
            mb.is_seek_only = false;
            mb.seek_frame = None;
        }
        unsafe {
            let h = HWND(studio_raw as _);
            if !h.is_invalid() {
                let _ = PostMessageW(Some(h), WM_APP_TRANSFORM_PREVIEW_READY, WPARAM(0), LPARAM(0));
            }
        }
    });
}

fn schedule_after_or_seek_preview(hwnd: HWND, g: &mut StudioBridge, seek_secs: Option<f64>) {
    let Some(first) = g.files.first().cloned() else { return };
    g.after_gen = g.after_gen.wrapping_add(1);
    let gen = g.preview_gen;
    let agen = g.after_gen;
    let studio_raw = hwnd.0 as usize;

    if let Some(seek) = seek_secs {
        std::thread::spawn(move || {
            let frame = probe_and_decode_preview_mta(&first, seek, 440)
                .map(|r| (r.width, r.height, r.bgra));
            if let Ok(mut mb) = preview_mailbox().lock() {
                if mb.gen == gen {
                    mb.after_gen = agen;
                    mb.is_seek_only = true;
                    mb.seek_frame = frame;
                }
            }
            unsafe {
                let h = HWND(studio_raw as _);
                if !h.is_invalid() {
                    let _ = PostMessageW(Some(h), WM_APP_TRANSFORM_PREVIEW_READY, WPARAM(0), LPARAM(0));
                }
            }
        });
    } else if let Some((w, h, ref bgra)) = g.cached_orig_raw {
        let src_bgra = bgra.clone();
        let opts = g.opts.clone();
        std::thread::spawn(move || {
            let after = generate_live_image_preview_bgra(w, h, &src_bgra, &opts);
            if let Ok(mut mb) = preview_mailbox().lock() {
                if mb.gen == gen {
                    mb.after_gen = agen;
                    mb.is_seek_only = false;
                    mb.after = after;
                }
            }
            unsafe {
                let h = HWND(studio_raw as _);
                if !h.is_invalid() {
                    let _ = PostMessageW(Some(h), WM_APP_TRANSFORM_PREVIEW_READY, WPARAM(0), LPARAM(0));
                }
            }
        });
    }
}


mod d2d;
mod render;
mod wndproc;
use d2d::*;
use render::*;
pub use wndproc::open_with_files;


/// Deterministic, strictly non-overlapping right-aligned tabular glyph spans for `f_mono` odometer readouts.
/// Declares which right-hand Settings pane controls are relevant for a given [`TransformTool`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransformSettingsVisibility {
    pub show_quality: bool,
    pub show_target_size: bool,
    pub show_resize_scale: bool,
    pub show_rotate_ops: bool,
    pub show_bg_tolerance: bool,
    pub show_rename_prefix: bool,
    pub show_pdf_page_range: bool,
    pub show_pdf_rotate_deg: bool,
    pub show_pdf_img_format: bool,
    pub show_trim_range: bool,
    pub show_image_formats: bool,
    pub show_video_format: bool,
    pub show_video_resolution: bool,
    pub show_audio_format: bool,
    pub show_audio_bitrate: bool,
    pub show_save_target: bool,
    pub show_presets: bool,
}

impl TransformSettingsVisibility {
    const NONE: Self = Self {
        show_quality: false,
        show_target_size: false,
        show_resize_scale: false,
        show_rotate_ops: false,
        show_bg_tolerance: false,
        show_rename_prefix: false,
        show_pdf_page_range: false,
        show_pdf_rotate_deg: false,
        show_pdf_img_format: false,
        show_trim_range: false,
        show_image_formats: false,
        show_video_format: false,
        show_video_resolution: false,
        show_audio_format: false,
        show_audio_bitrate: false,
        show_save_target: false,
        show_presets: false,
    };
}

/// Returns strictly context-aware control visibility for the selected Transform Studio tool.
pub const fn settings_visibility_for_tool(tool: TransformTool) -> TransformSettingsVisibility {
    let mut vis = TransformSettingsVisibility::NONE;
    match tool {
        TransformTool::Compress | TransformTool::Convert => {
            vis.show_quality = true;
            vis.show_target_size = true;
            vis.show_image_formats = true;
            vis.show_save_target = true;
            vis.show_presets = true;
        }
        TransformTool::Resize => {
            vis.show_resize_scale = true;
            vis.show_image_formats = true;
            vis.show_save_target = true;
            vis.show_presets = true;
        }
        TransformTool::Rotate => {
            vis.show_rotate_ops = true;
            vis.show_image_formats = true;
            vis.show_save_target = true;
            vis.show_presets = true;
        }
        TransformTool::RemoveBg => {
            vis.show_bg_tolerance = true;
            vis.show_save_target = true;
        }
        TransformTool::StripMeta | TransformTool::CombinePdf | TransformTool::PdfMerge | TransformTool::VideoMute | TransformTool::Unzip | TransformTool::Zip => {
            vis.show_save_target = true;
        }
        TransformTool::PdfCompress => {
            vis.show_quality = true;
            vis.show_save_target = true;
        }
        TransformTool::VideoCompress => {
            vis.show_quality = true;
            vis.show_target_size = true;
            vis.show_save_target = true;
        }
        TransformTool::PdfSplit => {
            vis.show_pdf_page_range = true;
            vis.show_save_target = true;
        }
        TransformTool::PdfToImages => {
            vis.show_pdf_img_format = true;
            vis.show_save_target = true;
        }
        TransformTool::PdfRotate => {
            vis.show_pdf_rotate_deg = true;
            vis.show_save_target = true;
        }
        TransformTool::VideoConvert => {
            vis.show_video_format = true;
            vis.show_save_target = true;
        }
        TransformTool::VideoExtractAudio | TransformTool::AudioConvert => {
            vis.show_audio_format = true;
            vis.show_audio_bitrate = true;
            vis.show_save_target = true;
        }
        TransformTool::VideoResize => {
            vis.show_video_resolution = true;
            vis.show_save_target = true;
        }
        TransformTool::VideoTrim | TransformTool::AudioTrim => {
            vis.show_trim_range = true;
            vis.show_save_target = true;
        }
        TransformTool::AudioCompress => {
            vis.show_audio_bitrate = true;
            vis.show_save_target = true;
        }
        TransformTool::Rename => {
            vis.show_rename_prefix = true;
            vis.show_save_target = true;
        }
        TransformTool::SendToPhone | TransformTool::AddToShelf => {}
    }
    vis
}

fn tool_context_summary(tool: TransformTool) -> &'static str {
    match tool {
        TransformTool::StripMeta => "Strips EXIF, GPS & camera metadata · Keeps original format",
        TransformTool::CombinePdf => "Combines selected images into one multi-page PDF",
        TransformTool::PdfMerge => "Merges selected PDF documents in order",
        TransformTool::VideoMute => "Removes audio stream losslessly without re-encoding video",
        TransformTool::Unzip => "Extracts archive contents to selected destination",
        TransformTool::Zip => "Packages selected items into a compressed .zip archive",
        TransformTool::SendToPhone => "Transfers selected items directly to paired Android phone",
        TransformTool::AddToShelf => "Drops selected items straight into your Nens Shelf",
        TransformTool::RemoveBg => "Exports transparent PNG using local edge matting",
        TransformTool::VideoTrim => "Lossless stream copy when FFmpeg is installed",
        TransformTool::AudioTrim => "Fast local trim without cloud upload",
        _ => "Zero cloud upload · 100% local",
    }
}

#[cfg(test)]
pub fn snap_save_menu_for_audit(open: bool) {
    if let Ok(mut g) = bridge().lock() {
        g.save_menu_open = open;
        g.save_menu_t.snap(if open { 1.0 } else { 0.0 });
        g.window_anim.open_t.snap(1.0);
        let h = HWND(g.hwnd as _);
        if !h.is_invalid() {
            unsafe {
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::compute_odometer_layout;

    #[test]
    fn test_odometer_layout_no_overlap() {
        for sample in [
            "56 KB → 28 KB · 50% smaller",
            "142.8 MB → 38.4 MB · 73% smaller",
            "890 B → 412 B · 54% smaller",
        ] {
            let (start_x, spans) = compute_odometer_layout(sample, 300.0);
            assert!(!spans.is_empty());
            assert!(start_x < 300.0);
            let mut prev_right = start_x;
            for (_ch, left, right) in &spans {
                assert!(*right > *left, "glyph width must be positive");
                assert!(*left >= prev_right - 0.001, "glyph intervals must not overlap");
                prev_right = *right;
            }
            assert!((prev_right - 300.0).abs() < 0.05, "last glyph must align to right_x");
        }
    }
}
