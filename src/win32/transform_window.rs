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

pub fn open_with_files(notch_hwnd: HWND, files: Vec<PathBuf>, presets: Vec<TransformPreset>) {
    {
        let mut g = match bridge().lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        g.notch_hwnd = notch_hwnd.0 as usize;
        if !files.is_empty() {
            g.files = files;
            g.batch_items = build_batch_queue(&g.files);
            g.batch_current = 0;
            g.batch_total = g.files.len();
            let cat = classify_files(&g.files);
            let allowed = TransformTool::for_category(cat);
            if !allowed.contains(&g.opts.tool) {
                g.opts.tool = TransformTool::default_for_category(cat);
            }
            g.status_msg = format!("{} detected · {} ready", cat.label(), g.opts.tool.label());
        }
        if !presets.is_empty() {
            g.presets = presets;
        }
        if g.opts.custom_output_dir.is_none() {
            let (cfg, _) = crate::config::load_config_and_key();
            if !cfg.transform_custom_dir.trim().is_empty() {
                g.opts.custom_output_dir = Some(PathBuf::from(cfg.transform_custom_dir));
            }
        }
        g.save_menu_open = false;
        g.save_menu_t.snap(0.0);
        g.progress = 0.0;
        g.progress_anim.snap(0.0);
        g.busy = false;
        g.ffmpeg_installing = false;
        g.needs_ffmpeg_cta = false;
        g.status_kind = 0;
        g.window_anim.begin_open();
        let existing = HWND(g.hwnd as _);
        if g.hwnd != 0 && !existing.is_invalid() {
            schedule_full_preview_probe(existing, &mut g);
            unsafe {
                let a_u8 = (g.window_anim.alpha() * 255.0).round().clamp(16.0, 255.0) as u8;
                let _ = SetLayeredWindowAttributes(existing, COLORREF(0), a_u8, LWA_ALPHA);
                ensure_studio_timer(existing, &mut g);
                let _ = ShowWindow(existing, SW_SHOW);
                let _ = SetForegroundWindow(existing);
                let _ = InvalidateRect(Some(existing), None, false);
            }
            return;
        }
    }

    unsafe {
        let hinst = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(_) => return,
        };
        let cls_w = w("NensTransformStudioWindow");
        CLASS_REG.get_or_init(|| {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfnWndProc: Some(studio_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let mut pt = POINT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mx, my, mw, mh) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let r = mi.rcWork;
            (r.left, r.top, r.right - r.left, r.bottom - r.top)
        } else {
            (0, 0, 1920, 1080)
        };
        let dpi_est = 1.0f32;
        let ww = (WIN_W_DIP * dpi_est).round() as i32;
        let wh = (WIN_H_DIP * dpi_est).round() as i32;
        let wx = mx + ((mw - ww) / 2).max(20);
        let wy = my + ((mh - wh) / 2).max(20);

        let title_w = w("Nens Transform Studio");
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_APPWINDOW | WS_EX_LAYERED,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_MINIMIZEBOX,
            wx,
            wy,
            ww,
            wh,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            return;
        };
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 20, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);

        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            4,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            4,
        );

        let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
        let adj_w = ((WIN_W_DIP * dpi).round() as i32).min((mw - 24).max(460));
        let adj_h = ((WIN_H_DIP * dpi).round() as i32).min((mh - 28).max(420));
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
            hwnd,
            None,
            mx + ((mw - adj_w) / 2).max(12),
            my + ((mh - adj_h) / 2).max(12),
            adj_w,
            adj_h,
            windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
        );
        let rgn = CreateRoundRectRgn(0, 0, adj_w + 1, adj_h + 1, (48.0 * dpi) as i32, (48.0 * dpi) as i32);
        let _ = SetWindowRgn(hwnd, Some(rgn), true);

        let mut cr = RECT::default();
        let _ = GetClientRect(hwnd, &mut cr);
        let cw = (cr.right - cr.left).max(320) as u32;
        let ch = (cr.bottom - cr.top).max(320) as u32;
        let renderer = StudioRenderer::new(hwnd, cw, ch, dpi).ok();

        if let Ok(mut g) = bridge().lock() {
            g.hwnd = hwnd.0 as usize;
            g.renderer = renderer;
            let mb = g.drop_mailbox.clone();
            let dt: IDropTarget = NotchDropTarget::new(hwnd, mb).into();
            if RegisterDragDrop(hwnd, &dt).is_ok() {
                g._drop_target = Some(dt);
            }
            schedule_full_preview_probe(hwnd, &mut g);
            ensure_studio_timer(hwnd, &mut g);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

unsafe fn upload_bgra_bitmap(dc: &ID2D1DeviceContext, w: u32, h: u32, bgra: &[u8]) -> Option<ID2D1Bitmap> {
    if w == 0 || h == 0 || bgra.len() < (w as usize) * (h as usize) * 4 {
        return None;
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let rt: &ID2D1RenderTarget = dc;
    ID2D1RenderTarget::CreateBitmap(
        rt,
        D2D_SIZE_U { width: w, height: h },
        Some(bgra.as_ptr() as *const _),
        w * 4,
        &props,
    )
    .ok()
}

unsafe fn handle_drag_motion(hwnd: HWND, lx: f32) {
    let mut seek_req: Option<f64> = None;
    if let Ok(mut g) = bridge().lock() {
        let Some(ctrl) = g.drag_ctrl else { return };
        match ctrl {
            DragControl::SplitSlider(r) => {
                let t = ((lx - r.left) / (r.right - r.left).max(1.0)).clamp(0.05, 0.95);
                g.split_ratio = t;
            }
            DragControl::TrimStart(r) => {
                let dur = g.probe_info.as_ref().map(|p| p.duration_secs).unwrap_or(60.0).max(2.0);
                let frac = ((lx - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 0.95);
                let sec = (frac as f64 * dur).round() as u32;
                let max_start = (dur.ceil() as u32).saturating_sub(1);
                g.opts.trim_start_sec = sec.min(max_start);
                if g.opts.trim_end_sec <= g.opts.trim_start_sec {
                    g.opts.trim_end_sec = (g.opts.trim_start_sec + 1).min(dur.ceil().max(1.0) as u32);
                }
                seek_req = Some(g.opts.trim_start_sec as f64);
            }
            DragControl::TrimEnd(r) => {
                let dur = g.probe_info.as_ref().map(|p| p.duration_secs).unwrap_or(60.0).max(2.0);
                let frac = ((lx - r.left) / (r.right - r.left).max(1.0)).clamp(0.05, 1.0);
                let sec = ((frac as f64 * dur).round() as u32).max(g.opts.trim_start_sec + 1);
                g.opts.trim_end_sec = sec.min(dur.ceil().max(1.0) as u32);
                seek_req = Some((g.opts.trim_end_sec as f64 - 0.1).max(0.0));
            }
        }
        if let Some(seek) = seek_req {
            schedule_after_or_seek_preview(hwnd, &mut g, Some(seek));
        }
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
}

unsafe extern "system" fn studio_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE => {
            if let Ok(mut g) = bridge().lock() {
                if !g.window_anim.closing {
                    g.window_anim.begin_close();
                    ensure_studio_timer(hwnd, &mut g);
                }
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = ScreenToClient(hwnd, &mut pt);
            let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
            let lx = pt.x as f32 / dpi;
            let ly = pt.y as f32 / dpi;
            let w_dip = bridge()
                .lock()
                .ok()
                .and_then(|g| g.renderer.as_ref().map(|r| r.w_px as f32 / r.dpi_scale))
                .unwrap_or(WIN_W_DIP);
            if ly < 42.0 && lx < w_dip - 88.0 {
                LRESULT(HTCAPTION as isize)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_TIMER if wparam.0 == TIMER_STUDIO_ANIM => {
            let mut active_anim = false;
            let mut destroy = false;
            let dt = STUDIO_ANIM_INTERVAL_MS as f32 / 1000.0;
            if let Ok(mut g) = bridge().lock() {
                let (win_moving, finished_closing) = g.window_anim.step(dt);
                if finished_closing {
                    destroy = true;
                    g.timer_running = false;
                } else {
                    let a_u8 = (g.window_anim.alpha() * 255.0).round().clamp(4.0, 255.0) as u8;
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), a_u8, LWA_ALPHA);
                    if win_moving || g.window_anim.closing {
                        active_anim = true;
                    }
                }
                g.tool_hl_x.step(dt);
                g.tool_hl_y.step(dt);
                g.tool_hl_w.step(dt);
                g.tool_hl_h.step(dt);
                g.ctrl_slide_y.step(dt);
                g.ctrl_fade.step(dt);
                g.save_menu_t.target = if g.save_menu_open { 1.0 } else { 0.0 };
                g.save_menu_t.step(dt);
                g.progress_anim.target = if g.busy || g.ffmpeg_installing {
                    g.progress.clamp(0.04, 1.0)
                } else {
                    0.0
                };
                g.progress_anim.step(dt);
                for sp in &mut g.tile_hover {
                    sp.step(dt);
                    if !sp.is_settled() {
                        active_anim = true;
                    }
                }
                for (_, sp) in &mut g.odo_digits {
                    sp.step(dt);
                    if !sp.is_settled() {
                        active_anim = true;
                    }
                }
                if g.preview_loading {
                    g.shimmer_phase = (g.shimmer_phase + dt * 1.45) % 1.0;
                    active_anim = true;
                }
                if g.busy
                    || g.ffmpeg_installing
                    || g.drag_ctrl.is_some()
                    || !g.window_anim.is_settled_open()
                    || !g.tool_hl_x.is_settled()
                    || !g.tool_hl_y.is_settled()
                    || !g.tool_hl_w.is_settled()
                    || !g.ctrl_slide_y.is_settled()
                    || !g.ctrl_fade.is_settled()
                    || !g.save_menu_t.is_settled()
                    || !g.progress_anim.is_settled()
                {
                    active_anim = true;
                }
                if !active_anim || destroy {
                    g.timer_running = false;
                }
            }
            if destroy {
                let _ = KillTimer(Some(hwnd), TIMER_STUDIO_ANIM);
                let _ = DestroyWindow(hwnd);
            } else if active_anim {
                let _ = InvalidateRect(Some(hwnd), None, false);
            } else {
                let _ = KillTimer(Some(hwnd), TIMER_STUDIO_ANIM);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            if let Ok(mut g) = bridge().lock() {
                render_studio(&mut g);
            }
            let _ = ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
            let lx = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
            let (is_dragging, hover_changed) = if let Ok(mut g) = bridge().lock() {
                g.hover_pt = (lx, ly);
                let dragging = g.drag_ctrl.is_some();
                let cur_hit = g.hits.iter().rposition(|h| hit((lx, ly), h.r));
                let changed = cur_hit != g.last_hover_hit_idx;
                if changed || dragging {
                    g.last_hover_hit_idx = cur_hit;
                    ensure_studio_timer(hwnd, &mut g);
                }
                (dragging, changed)
            } else {
                (false, false)
            };
            if is_dragging {
                handle_drag_motion(hwnd, lx);
            } else if hover_changed {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
            let lx = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
            let act_opt = bridge().lock().ok().and_then(|g| {
                g.hits.iter().rev().find_map(|h| {
                    if lx >= h.r.left && lx <= h.r.right && ly >= h.r.top && ly <= h.r.bottom {
                        Some(h.act.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(act) = act_opt {
                if let StudioAct::DragControlStart(ctrl) = act {
                    if let Ok(mut g) = bridge().lock() {
                        g.drag_ctrl = Some(ctrl);
                        ensure_studio_timer(hwnd, &mut g);
                    }
                    let _ = SetCapture(hwnd);
                    handle_drag_motion(hwnd, lx);
                } else {
                    handle_studio_action(hwnd, act);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if let Ok(mut g) = bridge().lock() {
                g.drag_ctrl = None;
            }
            let _ = ReleaseCapture();
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            if let Ok(mut g) = bridge().lock() {
                g.scroll_y = (g.scroll_y - delta * 28.0).clamp(0.0, 120.0);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_FILES_DROPPED => {
            if let Ok(mut g) = bridge().lock() {
                let dropped = g
                    .drop_mailbox
                    .lock()
                    .ok()
                    .map(|mut mb| std::mem::take(&mut mb.paths))
                    .unwrap_or_default();
                for p in dropped {
                    if !g.files.contains(&p) {
                        g.files.push(p);
                    }
                }
                g.opts.pdf_page_order.clear();
                g.batch_items = build_batch_queue(&g.files);
                g.batch_current = 0;
                g.batch_total = g.files.len();
                let cat = classify_files(&g.files);
                let allowed = TransformTool::for_category(cat);
                if !allowed.contains(&g.opts.tool) {
                    g.opts.tool = TransformTool::default_for_category(cat);
                }
                g.status_msg = format!("Loaded {} · {}", g.files.len(), cat.label());
                schedule_full_preview_probe(hwnd, &mut g);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_TRANSFORM_PREVIEW_READY => {
            let mb_snap = preview_mailbox().lock().ok().map(|mut m| {
                (
                    m.gen,
                    m.after_gen,
                    m.orig.take(),
                    m.after.take(),
                    m.is_seek_only,
                    m.seek_frame.take(),
                )
            });
            if let Some((gen, _agen, orig_opt, after_opt, is_seek_only, seek_opt)) = mb_snap {
                if let Ok(mut g) = bridge().lock() {
                    if gen == g.preview_gen {
                        g.preview_loading = false;
                        let mut new_trim_end: Option<u32> = None;
                        if let Some(res) = orig_opt {
                            if res.probe.duration_secs > 1.0 && g.opts.trim_end_sec == 15 {
                                new_trim_end = Some((res.probe.duration_secs.ceil() as u32).max(2));
                            }
                            g.probe_info = Some(res.probe);
                            if classify_files(&g.files) == FileCategory::Image {
                                g.cached_orig_raw = Some((res.width, res.height, res.bgra.clone()));
                            }
                            if let Some(ref mut r) = g.renderer {
                                r.orig_bmp = upload_bgra_bitmap(&r.dc, res.width, res.height, &res.bgra);
                            }
                        }
                        if let Some(te) = new_trim_end {
                            g.opts.trim_end_sec = te;
                        }
                        if is_seek_only {
                            if let Some((sw, sh, sbgra)) = seek_opt {
                                if let Some(ref mut r) = g.renderer {
                                    r.orig_bmp = upload_bgra_bitmap(&r.dc, sw, sh, &sbgra);
                                }
                            }
                        } else if let Some((aw, ah, abgra)) = after_opt {
                            if let Some(ref mut r) = g.renderer {
                                r.after_bmp = upload_bgra_bitmap(&r.dc, aw, ah, &abgra);
                            }
                        }
                    }
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_TRANSFORM_JOB_PROGRESS => {
            let pct = (wparam.0.min(100) as f32) / 100.0;
            let updates: Vec<BatchProgressUpdate> = batch_mailbox()
                .lock()
                .map(|mut q| q.drain(..).collect())
                .unwrap_or_default();
            if let Ok(mut g) = bridge().lock() {
                g.progress = pct;
                for u in updates {
                    g.batch_total = u.total.max(g.batch_items.len());
                    g.batch_current = (u.current_idx + 1).min(g.batch_total.max(1));
                    if let Some(item) = g.batch_items.get_mut(u.current_idx) {
                        item.status = u.item_status;
                        item.detail = u.message.clone();
                    }
                    if !u.message.is_empty() {
                        g.status_msg = format!("[{}/{}] {}", g.batch_current, g.batch_total, u.message);
                    }
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_TRANSFORM_JOB_COMPLETE => {
            let notch_raw = if let Ok(mut g) = bridge().lock() {
                g.busy = false;
                g.progress = 1.0;
                let was_cancelled = g.cancel_flag.load(Ordering::Relaxed);
                if let Some(res) = result_box().lock().ok().and_then(|g| g.as_ref().cloned()) {
                    match &res.outcome {
                        Ok(o) => {
                            g.needs_ffmpeg_cta = false;
                            g.status_kind = 1;
                            g.batch_current = g.batch_total;
                            for item in &mut g.batch_items {
                                if matches!(item.status, BatchItemStatus::Queued | BatchItemStatus::Processing) {
                                    item.status = BatchItemStatus::Done;
                                }
                            }
                            g.status_msg = format!("Done ✓ — {}", o.summary);
                        }
                        Err(e) => {
                            g.needs_ffmpeg_cta = is_needs_ffmpeg_error(e);
                            g.status_kind = 2;
                            for item in &mut g.batch_items {
                                if item.status == BatchItemStatus::Processing {
                                    item.status = if was_cancelled || e.contains("Cancelled") {
                                        BatchItemStatus::Cancelled
                                    } else {
                                        BatchItemStatus::Failed
                                    };
                                } else if item.status == BatchItemStatus::Queued && (was_cancelled || e.contains("Cancelled")) {
                                    item.status = BatchItemStatus::Cancelled;
                                }
                            }
                            g.status_msg = e.replace(NEEDS_FFMPEG_PREFIX, "");
                        }
                    }
                }
                g.notch_hwnd
            } else {
                0
            };
            let notch = HWND(notch_raw as _);
            if !notch.is_invalid() {
                let _ = PostMessageW(Some(notch), WM_APP_TRANSFORM_DONE, WPARAM(0), LPARAM(0));
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_FFMPEG_INSTALL_PROGRESS => {
            let pct = (wparam.0.min(100) as f32) / 100.0;
            if let Ok(mut g) = bridge().lock() {
                g.progress = pct;
                g.status_kind = 0;
                g.status_msg = if pct < 0.84 {
                    format!("Downloading portable FFmpeg... {:.0}%", pct * 100.0)
                } else {
                    "Extracting portable FFmpeg into MyNotch\\bin...".into()
                };
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_FFMPEG_INSTALL_DONE => {
            let ok = wparam.0 == 1;
            if let Ok(mut g) = bridge().lock() {
                g.ffmpeg_installing = false;
                if ok {
                    g.needs_ffmpeg_cta = false;
                    g.status_kind = 1;
                    g.status_msg = "Portable FFmpeg installed ✓ — running job...".into();
                } else {
                    g.status_kind = 2;
                    g.status_msg = "FFmpeg download failed — check connection and retry".into();
                }
            }
            if ok {
                handle_studio_action(hwnd, StudioAct::RunJob);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = ((wparam.0 & 0xFFFF) as f32 / 96.0).max(1.0);
            let sug = *(lparam.0 as *const RECT);
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (mw, mh) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                (mi.rcWork.right - mi.rcWork.left, mi.rcWork.bottom - mi.rcWork.top)
            } else {
                (1920, 1080)
            };
            let nw = (sug.right - sug.left).min((mw - 24).max(460)).max(460);
            let nh = (sug.bottom - sug.top).min((mh - 28).max(420)).max(420);
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                hwnd,
                None,
                sug.left,
                sug.top,
                nw,
                nh,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
            );
            let rgn = CreateRoundRectRgn(0, 0, nw + 1, nh + 1, (48.0 * new_dpi) as i32, (48.0 * new_dpi) as i32);
            let _ = SetWindowRgn(hwnd, Some(rgn), true);
            if let Ok(mut g) = bridge().lock() {
                if let Some(ref mut r) = g.renderer {
                    let _ = r.resize(nw as u32, nh as u32, new_dpi);
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_STUDIO_ANIM);
            let _ = RevokeDragDrop(hwnd);
            if let Ok(mut g) = bridge().lock() {
                g.cancel_flag.store(true, Ordering::Relaxed);
                g.hwnd = 0;
                g.timer_running = false;
                g._drop_target = None;
                g.renderer = None;
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn handle_studio_action(hwnd: HWND, act: StudioAct) {
    match act {
        StudioAct::MinimizeWin => {
            let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
            return;
        }
        StudioAct::CloseWin => {
            if let Ok(mut g) = bridge().lock() {
                if !g.window_anim.closing {
                    g.window_anim.begin_close();
                    unsafe { ensure_studio_timer(hwnd, &mut g); }
                }
            }
            return;
        }
        StudioAct::CancelJob => {
            if let Ok(mut g) = bridge().lock() {
                g.cancel_flag.store(true, Ordering::Relaxed);
                for item in &mut g.batch_items {
                    if item.status == BatchItemStatus::Queued {
                        item.status = BatchItemStatus::Cancelled;
                    }
                }
                g.status_kind = 0;
                g.status_msg = "Cancelling batch job...".into();
                unsafe { ensure_studio_timer(hwnd, &mut g); }
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            return;
        }
        StudioAct::AddFiles => {
            let picked = pick_multiple_files(hwnd);
            if !picked.is_empty() {
                if let Ok(mut g) = bridge().lock() {
                    let was_empty = g.files.is_empty();
                    for p in picked {
                        if !g.files.contains(&p) {
                            g.files.push(p);
                        }
                    }
                    g.opts.pdf_page_order.clear();
                    g.batch_items = build_batch_queue(&g.files);
                    g.batch_current = 0;
                    g.batch_total = g.files.len();
                    let cat = classify_files(&g.files);
                    if !TransformTool::for_category(cat).contains(&g.opts.tool) {
                        g.opts.tool = TransformTool::default_for_category(cat);
                    }
                    if was_empty || g.probe_info.is_none() {
                        schedule_full_preview_probe(hwnd, &mut g);
                    }
                }
            }
        }
        StudioAct::PickCustomFolder => {
            if let Some(folder) = pick_custom_folder(hwnd) {
                let path_str = folder.to_string_lossy().to_string();
                let (mut cfg, _) = crate::config::load_config_and_key();
                cfg.transform_custom_dir = path_str;
                let _ = crate::config::save_config(&cfg);
                if let Ok(mut g) = bridge().lock() {
                    g.opts.custom_output_dir = Some(folder);
                    g.opts.save_target = SaveTarget::CustomFolder;
                    g.custom_dir_dirty = true;
                    g.save_menu_open = false;
                    g.save_menu_t.target = 0.0;
                    g.status_kind = 0;
                    g.status_msg = format!("Output folder: {}", g.opts.display_save_target());
                    unsafe { ensure_studio_timer(hwnd, &mut g); }
                }
            }
        }
        StudioAct::RunSendPhone => {
            if let Ok(mut g) = bridge().lock() {
                if g.busy || g.ffmpeg_installing {
                    return;
                }
                g.opts.save_target = SaveTarget::SendToPhone;
                g.needs_ffmpeg_cta = false;
                g.status_kind = 0;
                g.status_msg = "Preparing phone transfer...".into();
            }
            handle_studio_action(hwnd, StudioAct::RunJob);
            return;
        }
        StudioAct::InstallFfmpeg => {
            {
                let mut g = match bridge().lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                if g.ffmpeg_installing || g.busy {
                    return;
                }
                g.ffmpeg_installing = true;
                g.needs_ffmpeg_cta = false;
                g.status_kind = 0;
                g.progress = 0.04;
                g.status_msg = "Downloading portable FFmpeg...".into();
                unsafe { ensure_studio_timer(hwnd, &mut g); }
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            let studio_raw = hwnd.0 as usize;
            std::thread::spawn(move || {
                let res = install_portable_ffmpeg(|pct, _lbl| unsafe {
                    let h = HWND(studio_raw as _);
                    if !h.is_invalid() {
                        let _ = PostMessageW(
                            Some(h),
                            WM_APP_FFMPEG_INSTALL_PROGRESS,
                            WPARAM((pct.clamp(0.0, 1.0) * 100.0).round() as usize),
                            LPARAM(0),
                        );
                    }
                });
                unsafe {
                    let h = HWND(studio_raw as _);
                    if !h.is_invalid() {
                        let _ = PostMessageW(
                            Some(h),
                            WM_APP_FFMPEG_INSTALL_DONE,
                            WPARAM(if res.is_ok() { 1 } else { 0 }),
                            LPARAM(0),
                        );
                    }
                }
            });
            return;
        }
        StudioAct::RunJob => {
            let (files, opts, presets_opt, custom_dir_opt, cancel_arc) = {
                let mut g = match bridge().lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                if g.busy || g.ffmpeg_installing {
                    return;
                }
                if g.files.is_empty() {
                    g.status_kind = 2;
                    g.status_msg = "Add at least one file first".into();
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    return;
                }
                let cancel_arc = Arc::new(AtomicBool::new(false));
                g.cancel_flag = cancel_arc.clone();
                g.batch_items = build_batch_queue(&g.files);
                g.batch_current = 0;
                g.batch_total = g.files.len();
                if let Ok(mut bq) = batch_mailbox().lock() {
                    bq.clear();
                }
                g.busy = true;
                g.needs_ffmpeg_cta = false;
                g.status_kind = 0;
                g.progress = 0.05;
                g.status_msg = if g.opts.save_target == SaveTarget::SendToPhone {
                    format!("Preparing {} & sending to Phone...", g.opts.tool.label())
                } else if g.files.len() > 1 {
                    format!("Batch 1/{} · {}...", g.files.len(), g.opts.tool.label())
                } else {
                    format!("Running {}...", g.opts.tool.label())
                };
                let po = if g.presets_dirty {
                    g.presets_dirty = false;
                    Some(g.presets.clone())
                } else {
                    None
                };
                let cdo = if g.custom_dir_dirty {
                    g.custom_dir_dirty = false;
                    g.opts.custom_output_dir.as_ref().map(|p| p.to_string_lossy().to_string())
                } else {
                    None
                };
                unsafe { ensure_studio_timer(hwnd, &mut g); }
                (g.files.clone(), g.opts.clone(), po, cdo, cancel_arc)
            };
            let studio_raw = hwnd.0 as usize;
            std::thread::spawn(move || {
                let outcome = execute_transform_job_with_batch(&files, &opts, &cancel_arc, |upd| {
                    let pct = (upd.overall_fraction.clamp(0.0, 1.0) * 100.0).round() as usize;
                    if let Ok(mut bq) = batch_mailbox().lock() {
                        bq.push(upd);
                    }
                    unsafe {
                        let h = HWND(studio_raw as _);
                        if !h.is_invalid() {
                            let _ = PostMessageW(
                                Some(h),
                                WM_APP_TRANSFORM_JOB_PROGRESS,
                                WPARAM(pct),
                                LPARAM(0),
                            );
                        }
                    }
                });
                if let Ok(mut rb) = result_box().lock() {
                    *rb = Some(TransformDoneResult {
                        outcome,
                        updated_presets: presets_opt,
                        updated_custom_dir: custom_dir_opt,
                    });
                }
                unsafe {
                    let h = HWND(studio_raw as _);
                    if !h.is_invalid() {
                        let _ = PostMessageW(Some(h), WM_APP_TRANSFORM_JOB_COMPLETE, WPARAM(0), LPARAM(0));
                    }
                }
            });
        }
        other => {
            if let Ok(mut g) = bridge().lock() {
                let mut need_full_probe = false;
                let mut need_after_refresh = false;
                let mut need_video_seek: Option<f64> = None;

                match other {
                    StudioAct::SelectTool(t) => {
                        if g.opts.tool != t {
                            g.ctrl_slide_y.snap(7.0);
                            g.ctrl_slide_y.target = 0.0;
                            g.ctrl_fade.snap(0.28);
                            g.ctrl_fade.target = 1.0;
                        }
                        g.opts.tool = t;
                        if !matches!(
                            t,
                            TransformTool::Compress | TransformTool::Convert | TransformTool::VideoCompress
                        ) {
                            g.target_size_preset = TargetSizePreset::Off;
                            g.opts.max_target_mb = None;
                        }
                        need_after_refresh = true;
                    }
                    StudioAct::SelectFormat(f) => {
                        g.opts.format = f;
                        need_after_refresh = true;
                    }
                    StudioAct::ToggleSaveMenu => {
                        g.save_menu_open = !g.save_menu_open;
                        g.save_menu_t.target = if g.save_menu_open { 1.0 } else { 0.0 };
                        unsafe { ensure_studio_timer(hwnd, &mut g); }
                    }
                    StudioAct::CloseSaveMenu => {
                        g.save_menu_open = false;
                        g.save_menu_t.target = 0.0;
                        unsafe { ensure_studio_timer(hwnd, &mut g); }
                    }
                    StudioAct::SelectSaveTarget(t) => {
                        g.opts.save_target = t;
                        g.save_menu_open = false;
                        g.save_menu_t.target = 0.0;
                        unsafe { ensure_studio_timer(hwnd, &mut g); }
                    }
                    StudioAct::PickCustomFolder => {}
                    StudioAct::AdjustQuality(d) => {
                        let next = (g.opts.quality as i16 + d).clamp(20, 98) as u8;
                        g.opts.quality = next;
                        need_after_refresh = true;
                    }
                    StudioAct::AdjustResizePct(d) => {
                        let next = (g.opts.resize_pct as i32 + d).clamp(15, 200) as u32;
                        g.opts.resize_pct = next;
                        need_after_refresh = true;
                    }
                    StudioAct::SelectRotate(op) => {
                        g.opts.rotate_op = op;
                        need_after_refresh = true;
                    }
                    StudioAct::AdjustBgTolerance(d) => {
                        let next = (g.opts.bg_tolerance as i16 + d).clamp(12, 95) as u8;
                        g.opts.bg_tolerance = next;
                        need_after_refresh = true;
                    }
                    StudioAct::CycleRenamePrefix => {
                        g.opts.rename_prefix = match g.opts.rename_prefix.as_str() {
                            "nens_" => "export_".into(),
                            "export_" => "clean_".into(),
                            _ => "nens_".into(),
                        };
                    }
                    StudioAct::ApplyPreset(idx) => {
                        if let Some(p) = g.presets.get(idx).cloned() {
                            g.opts.apply_preset(&p);
                            g.status_msg = format!("Applied preset '{}'", p.name);
                            need_after_refresh = true;
                        }
                    }
                    StudioAct::SaveNewPreset => {
                        let n = g.presets.len() + 1;
                        let p = g.opts.to_preset(&format!("Custom #{n}"));
                        g.presets.push(p);
                        if g.presets.len() > 6 {
                            g.presets.remove(2);
                        }
                        g.presets_dirty = true;
                        g.status_msg = "Saved preset to Nens config ✓".into();
                    }
                    StudioAct::RemoveFile(idx) => {
                        if !g.busy && idx < g.files.len() {
                            g.files.remove(idx);
                            g.opts.pdf_page_order.clear();
                            g.opts.pdf_page_order.clear();
                    g.batch_items = build_batch_queue(&g.files);
                            g.batch_current = 0;
                            g.batch_total = g.files.len();
                            let cat = classify_files(&g.files);
                            if !TransformTool::for_category(cat).contains(&g.opts.tool) {
                                g.opts.tool = TransformTool::default_for_category(cat);
                            }
                            if idx == 0 {
                                need_full_probe = true;
                            }
                        }
                    }
                    StudioAct::BatchSwapLeft(idx) => {
                        if !g.busy && idx > 0 && idx < g.files.len() {
                            g.files.swap(idx - 1, idx);
                            g.opts.pdf_page_order.clear();
                            g.opts.pdf_page_order.clear();
                    g.batch_items = build_batch_queue(&g.files);
                            if idx <= 1 {
                                need_full_probe = true;
                            }
                        }
                    }
                    StudioAct::PdfOrderMoveLeft(pos) => {
                        let pc = g.probe_info.as_ref().map(|p| p.page_count.max(1) as usize).unwrap_or_else(|| g.files.len().max(1));
                        if g.opts.pdf_page_order.is_empty() && pc > 1 {
                            g.opts.pdf_page_order = (1..=pc).collect();
                        }
                        if pos > 0 && pos < g.opts.pdf_page_order.len() {
                            g.opts.pdf_page_order.swap(pos - 1, pos);
                        }
                    }
                    StudioAct::PdfOrderMoveRight(pos) => {
                        let pc = g.probe_info.as_ref().map(|p| p.page_count.max(1) as usize).unwrap_or_else(|| g.files.len().max(1));
                        if g.opts.pdf_page_order.is_empty() && pc > 1 {
                            g.opts.pdf_page_order = (1..=pc).collect();
                        }
                        if pos + 1 < g.opts.pdf_page_order.len() {
                            g.opts.pdf_page_order.swap(pos, pos + 1);
                        }
                    }
                    StudioAct::PdfOrderRemove(pos) => {
                        let pc = g.probe_info.as_ref().map(|p| p.page_count.max(1) as usize).unwrap_or_else(|| g.files.len().max(1));
                        if g.opts.pdf_page_order.is_empty() && pc > 1 {
                            g.opts.pdf_page_order = (1..=pc).collect();
                        }
                        if g.opts.pdf_page_order.len() > 1 && pos < g.opts.pdf_page_order.len() {
                            g.opts.pdf_page_order.remove(pos);
                        }
                    }
                    StudioAct::PdfOrderReset => {
                        g.opts.pdf_page_order.clear();
                    }
                    StudioAct::CyclePageRange => {
                        g.opts.page_range = match g.opts.page_range.as_str() {
                            "1-3" => "1".into(),
                            "1" => "1-5".into(),
                            "1-5" => "2-4".into(),
                            _ => "1-3".into(),
                        };
                    }
                    StudioAct::CyclePdfRotateDeg => {
                        g.opts.pdf_rotate_deg = match g.opts.pdf_rotate_deg {
                            90 => 180,
                            180 => 270,
                            _ => 90,
                        };
                    }
                    StudioAct::TogglePdfImgFormat => {
                        g.opts.pdf_img_format = match g.opts.pdf_img_format {
                            ConvertFormat::Png => ConvertFormat::Jpeg,
                            _ => ConvertFormat::Png,
                        };
                    }
                    StudioAct::ToggleVideoFormat => {
                        g.opts.video_format = match g.opts.video_format {
                            VideoTargetFormat::Mp4 => VideoTargetFormat::Gif,
                            VideoTargetFormat::Gif => VideoTargetFormat::Mp4,
                        };
                    }
                    StudioAct::CycleVideoRes => {
                        let cur = VideoResolution::ALL.iter().position(|&v| v == g.opts.video_res).unwrap_or(1);
                        g.opts.video_res = VideoResolution::ALL[(cur + 1) % VideoResolution::ALL.len()];
                    }
                    StudioAct::AdjustTrimStart(d) => {
                        let next = (g.opts.trim_start_sec as i32 + d).max(0) as u32;
                        g.opts.trim_start_sec = next;
                        if g.opts.trim_end_sec <= next {
                            g.opts.trim_end_sec = next + 5;
                        }
                        if classify_files(&g.files) == FileCategory::Video {
                            need_video_seek = Some(g.opts.trim_start_sec as f64);
                        }
                    }
                    StudioAct::AdjustTrimEnd(d) => {
                        let min_end = g.opts.trim_start_sec + 1;
                        g.opts.trim_end_sec = (g.opts.trim_end_sec as i32 + d).max(min_end as i32) as u32;
                        if classify_files(&g.files) == FileCategory::Video {
                            need_video_seek = Some((g.opts.trim_end_sec as f64 - 0.1).max(0.0));
                        }
                    }
                    StudioAct::ToggleAudioFormat => {
                        let cur = AudioTargetFormat::ALL.iter().position(|&v| v == g.opts.audio_format).unwrap_or(0);
                        g.opts.audio_format = AudioTargetFormat::ALL[(cur + 1) % AudioTargetFormat::ALL.len()];
                    }
                    StudioAct::CycleAudioBitrate => {
                        g.opts.audio_bitrate_kbps = match g.opts.audio_bitrate_kbps {
                            96 => 128,
                            128 => 192,
                            192 => 320,
                            _ => 96,
                        };
                    }
                    StudioAct::SetTargetSize(preset) => {
                        g.target_size_preset = preset;
                        g.opts.max_target_mb = preset.target_mb();
                        if let TargetSizePreset::CustomMb(v) = preset {
                            g.custom_target_mb = v.clamp(0.5, 500.0);
                        }
                        g.status_msg = format!("Target Size: {}", preset.label());
                        need_after_refresh = true;
                    }
                    StudioAct::AdjustCustomTargetMb(delta) => {
                        g.custom_target_mb = (g.custom_target_mb + delta).clamp(0.5, 500.0);
                        let preset = TargetSizePreset::CustomMb(g.custom_target_mb);
                        g.target_size_preset = preset;
                        g.opts.max_target_mb = preset.target_mb();
                        g.status_msg = format!("Target Size: {}", preset.label());
                        need_after_refresh = true;
                    }
                    StudioAct::ToggleHoldOriginal => {
                        g.hold_original = !g.hold_original;
                    }
                    StudioAct::AddFiles
                    | StudioAct::RunJob
                    | StudioAct::CancelJob
                    | StudioAct::RunSendPhone
                    | StudioAct::InstallFfmpeg
                    | StudioAct::MinimizeWin
                    | StudioAct::CloseWin
                    | StudioAct::DragControlStart(_) => {}
                }

                unsafe { ensure_studio_timer(hwnd, &mut g); }
                if need_full_probe {
                    schedule_full_preview_probe(hwnd, &mut g);
                } else if let Some(seek) = need_video_seek {
                    schedule_after_or_seek_preview(hwnd, &mut g, Some(seek));
                } else if need_after_refresh && classify_files(&g.files) == FileCategory::Image {
                    schedule_after_or_seek_preview(hwnd, &mut g, None);
                }
            }
        }
    }
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

fn pick_multiple_files(owner: HWND) -> Vec<PathBuf> {
    unsafe {
        let Ok(dlg) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) else {
            return Vec::new();
        };
        let _ = dlg.SetOptions(FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST);
        if dlg.Show(Some(owner)).is_err() {
            return Vec::new();
        }
        let Ok(items) = dlg.GetResults() else {
            return Vec::new();
        };
        let count = items.GetCount().unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..count {
            if let Ok(it) = items.GetItemAt(i) {
                if let Ok(pw) = it.GetDisplayName(SIGDN_FILESYSPATH) {
                    if let Ok(s) = pw.to_string() {
                        out.push(PathBuf::from(s));
                    }
                    CoTaskMemFree(Some(pw.0 as *const _));
                }
            }
        }
        out
    }
}

fn pick_custom_folder(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dlg = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetOptions(FOS_PICKFOLDERS | FOS_PATHMUSTEXIST);
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let pw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = pw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(pw.0 as *const _));
        out
    }
}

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

pub(crate) fn compute_odometer_layout(txt: &str, right_x: f32) -> (f32, Vec<(char, f32, f32)>) {
    let mut cells: Vec<(char, f32)> = Vec::with_capacity(txt.chars().count());
    let mut total_w = 0.0f32;
    for ch in txt.chars() {
        let cw = match ch {
            ' ' => 4.6,
            '→' => 11.6,
            '·' => 7.4,
            '%' => 8.4,
            c if c.is_ascii_digit() || c == '.' => 7.2,
            _ => 7.0,
        };
        cells.push((ch, cw));
        total_w += cw;
    }
    let start_x = right_x - total_w;
    let mut cx = start_x;
    let mut spans = Vec::with_capacity(cells.len());
    for (ch, cw) in cells {
        let left = cx;
        let right = cx + cw;
        spans.push((ch, left, right));
        cx = right;
    }
    (start_x, spans)
}

unsafe fn draw_odometer_text(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    br: &ID2D1SolidColorBrush,
    txt: &str,
    right_x: f32,
    top_y: f32,
    bot_y: f32,
    col: D2D1_COLOR_F,
    digits: &mut Vec<(u8, Spring)>,
    prev_txt: &mut String,
) {
    if *prev_txt != txt {
        let old_chars: Vec<char> = prev_txt.chars().collect();
        let new_chars: Vec<char> = txt.chars().collect();
        digits.resize_with(new_chars.len(), || (b' ', Spring::from_freq_damping(0.0, 24.0, 0.78)));
        for (i, &nc) in new_chars.iter().enumerate() {
            let b = if nc.is_ascii() { nc as u8 } else { b'?' };
            if digits[i].0 != b && nc.is_ascii_digit() {
                let oc = old_chars.get(i).copied().unwrap_or('0');
                let dir = if oc.is_ascii_digit() && nc < oc { -1.0 } else { 1.0 };
                digits[i].1.snap(dir * 9.0);
                digits[i].1.target = 0.0;
            }
            digits[i].0 = b;
        }
        *prev_txt = txt.to_string();
    }

    let (start_x, spans) = compute_odometer_layout(txt, right_x);
    br.SetColor(&col);
    dc.PushAxisAlignedClip(
        &D2D_RECT_F {
            left: start_x - 3.0,
            top: top_y - 1.0,
            right: right_x + 2.0,
            bottom: bot_y + 1.0,
        },
        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    );
    for (i, &(ch, left, right)) in spans.iter().enumerate() {
        let dy = if ch.is_ascii_digit() {
            digits.get(i).map(|d| d.1.value).unwrap_or(0.0)
        } else {
            0.0
        };
        let mut s = [0u8; 4];
        let gs = ch.encode_utf8(&mut s);
        draw_text_brush(
            dc,
            fmt,
            gs,
            rect(left - 0.5, top_y + dy, right + 0.5, bot_y + dy),
            br,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        );
    }
    dc.PopAxisAlignedClip();
}

unsafe fn draw_progress_ring(
    dc: &ID2D1DeviceContext,
    br: &ID2D1SolidColorBrush,
    round_stroke: Option<&ID2D1StrokeStyle>,
    cx: f32,
    cy: f32,
    radius: f32,
    pct: f32,
    col: D2D1_COLOR_F,
) {
    br.SetColor(&rgba(255, 255, 255, 0.22));
    dc.DrawEllipse(
        &D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: radius, radiusY: radius },
        br,
        2.0,
        None,
    );
    let steps = 28usize;
    let active_steps = ((pct.clamp(0.02, 1.0)) * steps as f32).round() as usize;
    br.SetColor(&col);
    for s in 0..active_steps {
        let a0 = -std::f32::consts::FRAC_PI_2 + (s as f32 / steps as f32) * std::f32::consts::TAU;
        let a1 = -std::f32::consts::FRAC_PI_2 + ((s + 1) as f32 / steps as f32) * std::f32::consts::TAU;
        dc.DrawLine(
            Vector2 { X: cx + radius * a0.cos(), Y: cy + radius * a0.sin() },
            Vector2 { X: cx + radius * a1.cos(), Y: cy + radius * a1.sin() },
            br,
            2.2,
            round_stroke,
        );
    }
}

fn fit_rect_aspect(src_w: f32, src_h: f32, bounds: D2D_RECT_F) -> D2D_RECT_F {
    let bw = (bounds.right - bounds.left).max(16.0);
    let bh = (bounds.bottom - bounds.top).max(16.0);
    let sw = src_w.max(1.0);
    let sh = src_h.max(1.0);
    let s = (bw / sw).min(bh / sh);
    let dw = sw * s;
    let dh = sh * s;
    let l = bounds.left + (bw - dw) * 0.5;
    let t = bounds.top + (bh - dh) * 0.5;
    rect(l, t, l + dw, t + dh)
}

unsafe fn draw_oled_checkerboard(
    dc: &ID2D1DeviceContext,
    br: &ID2D1SolidColorBrush,
    bounds: D2D_RECT_F,
    fade: f32,
) {
    let tile = 14.0f32;
    let cols = ((bounds.right - bounds.left) / tile).ceil() as i32;
    let rows = ((bounds.bottom - bounds.top) / tile).ceil() as i32;
    br.SetColor(&rgba(18, 18, 22, fade));
    dc.FillRectangle(&bounds, br);
    br.SetColor(&rgba(28, 28, 34, fade));
    for ry in 0..rows {
        let start_col = (ry & 1) as i32;
        let mut rx = start_col;
        while rx < cols {
            let x0 = (bounds.left + rx as f32 * tile).min(bounds.right);
            let y0 = (bounds.top + ry as f32 * tile).min(bounds.bottom);
            let x1 = (x0 + tile).min(bounds.right);
            let y1 = (y0 + tile).min(bounds.bottom);
            dc.FillRectangle(&rect(x0, y0, x1, y1), br);
            rx += 2;
        }
    }
}

unsafe fn draw_tool_micro_icon(
    dc: &ID2D1DeviceContext,
    br: &ID2D1SolidColorBrush,
    ss: Option<&ID2D1StrokeStyle>,
    tool: TransformTool,
    cx: f32,
    cy: f32,
    col: D2D1_COLOR_F,
) {
    br.SetColor(&col);
    match tool {
        TransformTool::Compress | TransformTool::PdfCompress | TransformTool::VideoCompress | TransformTool::AudioCompress => {
            dc.DrawLine(Vector2 { X: cx - 5.0, Y: cy }, Vector2 { X: cx - 1.5, Y: cy }, br, 1.4, ss);
            dc.DrawLine(Vector2 { X: cx + 5.0, Y: cy }, Vector2 { X: cx + 1.5, Y: cy }, br, 1.4, ss);
            dc.DrawLine(Vector2 { X: cx, Y: cy - 4.5 }, Vector2 { X: cx, Y: cy + 4.5 }, br, 1.2, ss);
        }
        TransformTool::Rotate | TransformTool::PdfRotate => {
            dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: 4.2, radiusY: 4.2 }, br, 1.4, ss);
        }
        TransformTool::RemoveBg => {
            dc.DrawLine(Vector2 { X: cx, Y: cy - 4.5 }, Vector2 { X: cx, Y: cy + 4.5 }, br, 1.4, ss);
            dc.DrawLine(Vector2 { X: cx - 4.5, Y: cy }, Vector2 { X: cx + 4.5, Y: cy }, br, 1.4, ss);
        }
        TransformTool::VideoTrim | TransformTool::AudioTrim | TransformTool::PdfSplit => {
            dc.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: rect(cx - 4.5, cy - 3.5, cx + 4.5, cy + 3.5), radiusX: 1.5, radiusY: 1.5 },
                br,
                1.3,
                ss,
            );
            dc.DrawLine(Vector2 { X: cx, Y: cy - 4.5 }, Vector2 { X: cx, Y: cy + 4.5 }, br, 1.3, ss);
        }
        _ => {
            dc.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: rect(cx - 4.0, cy - 4.0, cx + 4.0, cy + 4.0), radiusX: 2.0, radiusY: 2.0 },
                br,
                1.4,
                ss,
            );
        }
    }
}

unsafe fn render_studio(g: &mut StudioBridge) {
    let Some(r) = g.renderer.take() else { return };
    g.hits.clear();

    let dc = r.dc.clone();
    let w_dip = (r.w_px as f32 / r.dpi_scale).max(460.0);
    let h_dip = (r.h_px as f32 / r.dpi_scale).max(420.0);
    let pad = 16.0f32;
    let cw = w_dip - pad * 2.0;
    let sc = g.window_anim.scale(0.92);
    let fade = g.window_anim.alpha();
    let y_off = g.window_anim.y_offset(10.0);

    dc.BeginDraw();
    dc.SetTransform(&Matrix3x2::identity());
    dc.Clear(Some(&rgba(0, 0, 0, 1.0)));

    let win_tx = Matrix3x2::translation(-w_dip * 0.5, -h_dip * 0.5)
        * Matrix3x2::scale(sc, sc)
        * Matrix3x2::translation(w_dip * 0.5, h_dip * 0.5 + y_off);
    dc.SetTransform(&win_tx);

    // Pure OLED rim + subtle top specular rim-light
    let rim_col = if g.busy || g.ffmpeg_installing {
        rgba(99, 102, 241, 0.34 * fade)
    } else if g.status_kind == 1 {
        rgba(52, 211, 153, 0.34 * fade)
    } else if g.status_kind == 2 {
        rgba(244, 63, 94, 0.34 * fade)
    } else {
        rgba(255, 255, 255, 0.09 * fade)
    };
    r.br_rim.SetColor(&rim_col);
    if let Ok(rim) = create_squircle_rect_path(&r.d2d_factory, 0.75, 0.75, w_dip - 0.75, h_dip - 0.75, 24.0) {
        dc.DrawGeometry(&rim, &r.br_rim, 1.0, None);
    }
    r.br_rim.SetColor(&rgba(255, 255, 255, 0.10 * fade));
    dc.DrawLine(Vector2 { X: 26.0, Y: 1.0 }, Vector2 { X: w_dip - 26.0, Y: 1.0 }, &r.br_rim, 1.0, None);

    let cat = classify_files(&g.files);

    // Header (y: 10..50)
    let hdr_icon = rect(pad, 11.0, pad + 34.0, 45.0);
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, hdr_icon, 10.0, rgba(22, 24, 34, fade));
    draw_text_brush(&dc, &r.f_bold, "N", hdr_icon, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);

    let hdr_tx = pad + 44.0;
    r.br_text.SetColor(&rgba(255, 255, 255, 0.96 * fade));
    draw_text_brush(&dc, &r.f_h1, "Transform Studio", rect(hdr_tx, 8.0, hdr_tx + 170.0, 31.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
    let badge_r = rect(hdr_tx + 172.0, 10.0, hdr_tx + 272.0, 29.0);
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, badge_r, 9.0, rgba(24, 24, 30, fade));
    r.br_text.SetColor(&rgba(165, 180, 252, 0.94 * fade));
    draw_text_brush(&dc, &r.f_small, cat.label(), badge_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);

    let first_summary = if let Some(p) = g.files.first() {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("file");
        let total: u64 = g.files.iter().map(|f| fs::metadata(f).map(|m| m.len()).unwrap_or(0)).sum();
        let meta_extra = if let Some(ref pr) = g.probe_info {
            if pr.duration_secs > 0.1 {
                format!(" · {}×{} · {:.1}s", pr.width, pr.height, pr.duration_secs)
            } else if pr.page_count > 1 {
                format!(" · {} pages", pr.page_count)
            } else if pr.width > 0 && pr.height > 0 {
                format!(" · {}×{}", pr.width, pr.height)
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        if g.files.len() > 1 {
            format!("{} files · {}{meta_extra}", g.files.len(), format_human_size(total))
        } else {
            format!("{name} · {}{meta_extra}", format_human_size(total))
        }
    } else {
        "Drop files below to start".into()
    };
    r.br_text.SetColor(&rgba(161, 161, 175, 0.88 * fade));
    draw_text_brush(&dc, &r.f_small, &first_summary, rect(hdr_tx, 30.0, w_dip - 92.0, 48.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);

    let min_r = rect(w_dip - 76.0, 12.0, w_dip - 48.0, 36.0);
    let cls_r = rect(w_dip - 42.0, 12.0, w_dip - 14.0, 36.0);
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, min_r, 9.0, rgba(24, 24, 28, if hit(g.hover_pt, min_r) { 1.0 } else { 0.85 } * fade));
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, cls_r, 9.0, rgba(44, 20, 26, if hit(g.hover_pt, cls_r) { 1.0 } else { 0.85 } * fade));
    r.br_text.SetColor(&rgba(226, 232, 240, 0.92 * fade));
    draw_text_brush(&dc, &r.f_bold, "−", min_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    r.br_text.SetColor(&rgba(251, 113, 133, 0.96 * fade));
    draw_text_brush(&dc, &r.f_bold, "×", cls_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    g.hits.push(HitBox { r: min_r, act: StudioAct::MinimizeWin });
    g.hits.push(HitBox { r: cls_r, act: StudioAct::CloseWin });

    // Visible Batch Queue Strip (y: 54..90)
    let strip_y = 54.0f32;
    let strip_h = 36.0f32;
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, rect(pad, strip_y, w_dip - pad, strip_y + strip_h), 12.0, rgba(16, 16, 19, fade));
    let total_files = g.files.len();
    let add_r = rect(w_dip - pad - 70.0, strip_y + 5.0, w_dip - pad - 6.0, strip_y + strip_h - 5.0);
    let queue_badge_w = if total_files > 0 { 72.0 } else { 0.0 };
    let chips_limit_x = add_r.left - queue_badge_w - 6.0;
    if total_files > 0 {
        let q_r = rect(add_r.left - queue_badge_w, strip_y + 5.0, add_r.left - 5.0, strip_y + strip_h - 5.0);
        let done_cnt = g.batch_items.iter().filter(|b| b.status == BatchItemStatus::Done).count();
        let q_lbl = if g.busy {
            format!("{}/{}", g.batch_current.max(1), g.batch_total.max(total_files))
        } else if done_cnt > 0 {
            format!("{done_cnt}/{total_files} ✓")
        } else {
            format!("0/{total_files}")
        };
        let q_bg = if g.busy {
            rgba(44, 48, 88, 0.95 * fade)
        } else if done_cnt == total_files && total_files > 0 {
            rgba(16, 52, 40, 0.95 * fade)
        } else {
            rgba(26, 26, 32, 0.95 * fade)
        };
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, q_r, 8.0, q_bg);
        r.br_text.SetColor(&rgba(226, 232, 240, 0.95 * fade));
        draw_text_brush(&dc, &r.f_mono, &q_lbl, q_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    }

    let max_chips = 4usize;
    let win_start = if total_files > max_chips && g.busy && g.batch_current > 2 {
        (g.batch_current - 2).min(total_files.saturating_sub(max_chips))
    } else {
        0
    };
    let mut fx = pad + 6.0;
    for (idx, item) in g.batch_items.iter().enumerate().skip(win_start).take(max_chips) {
        let chip_w = 132.0f32;
        if fx + chip_w > chips_limit_x {
            break;
        }
        let chip_r = rect(fx, strip_y + 5.0, fx + chip_w, strip_y + strip_h - 5.0);
        let hov = hit(g.hover_pt, chip_r);
        let status = item.status;
        let (badge_bg, badge_fg, badge_txt) = match status {
            BatchItemStatus::Queued => (rgba(36, 36, 44, fade), rgba(161, 161, 175, 0.92 * fade), "Q"),
            BatchItemStatus::Processing => (rgba(99, 102, 241, fade), rgba(255, 255, 255, fade), "⋯"),
            BatchItemStatus::Done => (rgba(16, 110, 74, fade), rgba(167, 243, 208, fade), "✓"),
            BatchItemStatus::Failed => (rgba(120, 28, 44, fade), rgba(254, 202, 202, fade), "!"),
            BatchItemStatus::Cancelled => (rgba(110, 72, 20, fade), rgba(253, 230, 138, fade), "×"),
        };
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, chip_r, 8.0, rgba(28, 28, 34, if hov && !g.busy { 1.0 } else { 0.86 } * fade));
        let st_r = rect(fx + 4.0, strip_y + 8.0, fx + 24.0, strip_y + strip_h - 8.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, st_r, 6.0, badge_bg);
        r.br_text.SetColor(&badge_fg);
        draw_text_brush(&dc, &r.f_mono, badge_txt, st_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        let nm = item.name.as_str();
        r.br_text.SetColor(&rgba(235, 235, 245, 0.90 * fade));
        let txt_r = if !g.busy && idx > 0 { chip_w - 20.0 } else { chip_w - 6.0 };
        draw_text_brush(&dc, &r.f_small, nm, rect(fx + 28.0, strip_y + 5.0, fx + txt_r, strip_y + strip_h - 5.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        if !g.busy {
            if idx > 0 {
                let sw_r = rect(fx + chip_w - 20.0, strip_y + 6.0, fx + chip_w - 3.0, strip_y + strip_h - 6.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, sw_r, 5.0, rgba(55, 55, 68, 0.92 * fade));
                r.br_text.SetColor(&rgba(165, 180, 252, 0.95 * fade));
                draw_text_brush(&dc, &r.f_small, "‹", sw_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                g.hits.push(HitBox { r: sw_r, act: StudioAct::BatchSwapLeft(idx) });
            }
            let rm_r = rect(fx, strip_y + 5.0, fx + if idx > 0 { chip_w - 22.0 } else { chip_w }, strip_y + strip_h - 5.0);
            g.hits.push(HitBox { r: rm_r, act: StudioAct::RemoveFile(idx) });
        }
        fx += chip_w + 5.0;
    }
    let add_hov = hit(g.hover_pt, add_r);
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, add_r, 8.0, rgba(32, 32, 40, if add_hov { 1.0 } else { 0.85 } * fade));
    r.br_text.SetColor(&rgba(165, 180, 252, 0.96 * fade));
    draw_text_brush(&dc, &r.f_bold, "+ Add", add_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    g.hits.push(HitBox { r: add_r, act: StudioAct::AddFiles });

    // Compact Tool Pills Strip (5 per row max, sliding spring active pill)
    let tools = TransformTool::for_category(cat);
    let shown_tools: Vec<TransformTool> = tools.iter().copied().take(9).collect();
    let per_row = 5usize;
    let tool_gap = 7.0f32;
    let pills_y = strip_y + strip_h + 9.0;
    let pill_h = 28.0f32;
    let row_cnt = ((shown_tools.len() + per_row - 1) / per_row).max(1);
    let pill_w = (cw - tool_gap * (per_row as f32 - 1.0)) / per_row as f32;

    if let Some((sel_idx, _)) = shown_tools.iter().enumerate().find(|(_, t)| **t == g.opts.tool) {
        let col = (sel_idx % per_row) as f32;
        let row = (sel_idx / per_row) as f32;
        g.tool_hl_x.target = pad + col * (pill_w + tool_gap);
        g.tool_hl_y.target = pills_y + row * (pill_h + 6.0);
        g.tool_hl_w.target = pill_w;
        g.tool_hl_h.target = pill_h;
    }

    for (idx, _) in shown_tools.iter().enumerate() {
        let col = (idx % per_row) as f32;
        let row = (idx / per_row) as f32;
        let tr = rect(
            pad + col * (pill_w + tool_gap),
            pills_y + row * (pill_h + 6.0),
            pad + col * (pill_w + tool_gap) + pill_w,
            pills_y + row * (pill_h + 6.0) + pill_h,
        );
        let hov = hit(g.hover_pt, tr);
        g.tile_hover[idx].target = if hov { 1.0 } else { 0.0 };
        let hv = g.tile_hover[idx].value.clamp(0.0, 1.1);
        let bg = rgba((16.0 + 12.0 * hv) as u8, (16.0 + 12.0 * hv) as u8, (20.0 + 14.0 * hv) as u8, fade);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, tr, 10.0, bg);
    }

    let hl_r = rect(
        g.tool_hl_x.value,
        g.tool_hl_y.value,
        g.tool_hl_x.value + g.tool_hl_w.value,
        g.tool_hl_y.value + g.tool_hl_h.value,
    );
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, hl_r, 10.0, rgba(99, 102, 241, 0.92 * fade));

    for (idx, &tool) in shown_tools.iter().enumerate() {
        let col = (idx % per_row) as f32;
        let row = (idx / per_row) as f32;
        let tr = rect(
            pad + col * (pill_w + tool_gap),
            pills_y + row * (pill_h + 6.0),
            pad + col * (pill_w + tool_gap) + pill_w,
            pills_y + row * (pill_h + 6.0) + pill_h,
        );
        let active = g.opts.tool == tool;
        let fg = if active { rgba(255, 255, 255, fade) } else { rgba(212, 214, 224, 0.90 * fade) };
        draw_tool_micro_icon(&dc, &r.br_text, r.round_stroke.as_ref(), tool, tr.left + 15.0, (tr.top + tr.bottom) * 0.5, fg);
        r.br_text.SetColor(&fg);
        draw_text_brush(&dc, &r.f_small, tool.label(), rect(tr.left + 26.0, tr.top, tr.right - 6.0, tr.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        g.hits.push(HitBox { r: tr, act: StudioAct::SelectTool(tool) });
    }

    // Split Workspace (Left: Large Before/After Live Preview, Right: Controls & Readout)
    let split_top = pills_y + (row_cnt as f32) * (pill_h + 6.0) + 6.0;
    let footer_top = (h_dip - 90.0).max(split_top + 220.0);
    let split_bot = footer_top - 10.0;
    let left_w = (cw * 0.54).round();
    let prev_pane = rect(pad, split_top, pad + left_w, split_bot);
    let ctrl_pane = rect(prev_pane.right + 12.0, split_top, w_dip - pad, split_bot);

    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, prev_pane, 16.0, rgba(12, 12, 15, fade));
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, ctrl_pane, 16.0, rgba(18, 18, 21, fade));

    // --- LEFT PANE: Live Preview Canvas ---
    let inner_pad = 12.0f32;
    let footer_h = if cat == FileCategory::Video { 42.0 } else if cat == FileCategory::Image { 30.0 } else { 22.0 };
    let canvas_r = rect(
        prev_pane.left + inner_pad,
        prev_pane.top + inner_pad,
        prev_pane.right - inner_pad,
        prev_pane.bottom - footer_h - 6.0,
    );

    if g.preview_loading {
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, canvas_r, 12.0, rgba(18, 18, 24, fade));
        let sweep_x = canvas_r.left - 80.0 + ((canvas_r.right - canvas_r.left) + 160.0) * g.shimmer_phase;
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(255, 255, 255, 0.0) },
            D2D1_GRADIENT_STOP { position: 0.5, color: rgba(255, 255, 255, 0.09 * fade) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(255, 255, 255, 0.0) },
        ];
        if let Ok(col) = ID2D1RenderTarget::CreateGradientStopCollection(&dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let lprops = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: sweep_x - 70.0, Y: canvas_r.top },
                endPoint: Vector2 { X: sweep_x + 70.0, Y: canvas_r.bottom },
            };
            if let Ok(shimmer_br) = dc.CreateLinearGradientBrush(&lprops, None, &col) {
                if let Ok(p) = create_squircle_rect_path(&r.d2d_factory, canvas_r.left, canvas_r.top, canvas_r.right, canvas_r.bottom, 12.0) {
                    dc.FillGeometry(&p, &shimmer_br, None);
                }
            }
        }
        r.br_text.SetColor(&rgba(165, 180, 252, 0.85 * fade));
        draw_text_brush(&dc, &r.f_small, "Loading live preview...", canvas_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    } else if g.files.is_empty() {
        r.br_text.SetColor(&rgba(148, 163, 184, 0.78 * fade));
        draw_text_brush(&dc, &r.f_small, "Drop images, videos, PDFs, or audio here", canvas_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    } else {
        match cat {
            FileCategory::Image => {
                let (iw, ih) = g
                    .probe_info
                    .as_ref()
                    .filter(|p| p.width > 0 && p.height > 0)
                    .map(|p| (p.width as f32, p.height as f32))
                    .unwrap_or((16.0, 9.0));
                let draw_r = fit_rect_aspect(iw, ih, canvas_r);
                let show_compare = matches!(
                    g.opts.tool,
                    TransformTool::Compress | TransformTool::Convert | TransformTool::Resize
                );
                if g.opts.tool == TransformTool::RemoveBg && !g.hold_original {
                    draw_oled_checkerboard(&dc, &r.br_fill, draw_r, fade);
                }
                if g.hold_original {
                    if let Some(ref obmp) = r.orig_bmp {
                        dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                    }
                } else if show_compare {
                    if let (Some(ref obmp), Some(ref abmp)) = (&r.orig_bmp, &r.after_bmp) {
                        let split_x = draw_r.left + (draw_r.right - draw_r.left) * g.split_ratio.clamp(0.05, 0.95);
                        dc.PushAxisAlignedClip(&rect(draw_r.left, draw_r.top, split_x, draw_r.bottom), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                        dc.PopAxisAlignedClip();

                        dc.PushAxisAlignedClip(&rect(split_x, draw_r.top, draw_r.right, draw_r.bottom), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        dc.DrawBitmap(abmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                        dc.PopAxisAlignedClip();

                        r.br_rim.SetColor(&rgba(255, 255, 255, 0.85 * fade));
                        dc.DrawLine(Vector2 { X: split_x, Y: draw_r.top }, Vector2 { X: split_x, Y: draw_r.bottom }, &r.br_rim, 1.5, None);
                        let knob_y = (draw_r.top + draw_r.bottom) * 0.5;
                        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, rect(split_x - 11.0, knob_y - 11.0, split_x + 11.0, knob_y + 11.0), 11.0, rgba(24, 24, 30, 0.95 * fade));
                        r.br_text.SetColor(&rgba(255, 255, 255, 0.95 * fade));
                        draw_text_brush(&dc, &r.f_small, "⇄", rect(split_x - 11.0, knob_y - 11.0, split_x + 11.0, knob_y + 11.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                        g.hits.push(HitBox { r: draw_r, act: StudioAct::DragControlStart(DragControl::SplitSlider(draw_r)) });
                    } else if let Some(ref obmp) = r.orig_bmp {
                        dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                    }
                } else if let Some(ref abmp) = r.after_bmp {
                    dc.DrawBitmap(abmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                } else if let Some(ref obmp) = r.orig_bmp {
                    dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                }

                // Bottom preview bar: Before/After labels + Hold Original toggle
                let pb_y = prev_pane.bottom - 28.0;
                r.br_text.SetColor(&rgba(161, 161, 175, 0.85 * fade));
                let mode_lbl = if g.hold_original {
                    "Showing: Original"
                } else if show_compare {
                    "Drag split bar · Before / After"
                } else {
                    "Live Tool Preview"
                };
                draw_text_brush(&dc, &r.f_small, mode_lbl, rect(prev_pane.left + 12.0, pb_y, prev_pane.right - 110.0, pb_y + 22.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                let hold_r = rect(prev_pane.right - 104.0, pb_y, prev_pane.right - 10.0, pb_y + 22.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, hold_r, 7.0, if g.hold_original { rgba(99, 102, 241, 0.88 * fade) } else { rgba(28, 28, 34, fade) });
                r.br_text.SetColor(&rgba(244, 244, 248, 0.95 * fade));
                draw_text_brush(&dc, &r.f_small, if g.hold_original { "Viewing Orig" } else { "View Orig" }, hold_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                g.hits.push(HitBox { r: hold_r, act: StudioAct::ToggleHoldOriginal });
            }
            FileCategory::Video => {
                let (vw, vh) = g
                    .probe_info
                    .as_ref()
                    .filter(|p| p.width > 0 && p.height > 0)
                    .map(|p| (p.width as f32, p.height as f32))
                    .unwrap_or((16.0, 9.0));
                let draw_r = fit_rect_aspect(vw, vh, canvas_r);
                if let Some(ref obmp) = r.orig_bmp {
                    dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                } else {
                    r.br_text.SetColor(&rgba(148, 163, 184, 0.85 * fade));
                    draw_text_brush(&dc, &r.f_small, "Video ready", canvas_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                if let Some(ref pr) = g.probe_info {
                    let badge = rect(canvas_r.left + 6.0, canvas_r.top + 6.0, canvas_r.left + 178.0, canvas_r.top + 26.0);
                    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, badge, 7.0, rgba(0, 0, 0, 0.72 * fade));
                    r.br_text.SetColor(&rgba(226, 232, 240, 0.95 * fade));
                    draw_text_brush(&dc, &r.f_mono, &format!("{}×{} {:.0}fps", pr.width, pr.height, pr.fps), badge, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                    if g.opts.tool == TransformTool::VideoMute {
                        let mb = rect(canvas_r.right - 68.0, canvas_r.top + 6.0, canvas_r.right - 6.0, canvas_r.top + 26.0);
                        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, mb, 7.0, rgba(54, 20, 28, 0.88 * fade));
                        r.br_text.SetColor(&rgba(253, 164, 175, 0.96 * fade));
                        draw_text_brush(&dc, &r.f_small, "Muted", mb, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                    }
                }
                // Interactive Timeline Trim Scrubber
                let dur = g.probe_info.as_ref().map(|p| p.duration_secs).unwrap_or(15.0).max(2.0);
                let scrub_track = rect(prev_pane.left + 14.0, prev_pane.bottom - 24.0, prev_pane.right - 14.0, prev_pane.bottom - 16.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, scrub_track, 4.0, rgba(32, 32, 40, fade));
                let s_frac = (g.opts.trim_start_sec as f64 / dur).clamp(0.0, 0.96) as f32;
                let e_frac = (g.opts.trim_end_sec as f64 / dur).clamp((s_frac + 0.04) as f64, 1.0) as f32;
                let tw = scrub_track.right - scrub_track.left;
                let sx = scrub_track.left + tw * s_frac;
                let ex = scrub_track.left + tw * e_frac;
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, rect(sx, scrub_track.top, ex, scrub_track.bottom), 4.0, rgba(99, 102, 241, 0.85 * fade));
                let sh_r = rect(sx - 7.0, scrub_track.top - 4.0, sx + 7.0, scrub_track.bottom + 4.0);
                let eh_r = rect(ex - 7.0, scrub_track.top - 4.0, ex + 7.0, scrub_track.bottom + 4.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, sh_r, 6.0, rgba(165, 180, 252, fade));
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, eh_r, 6.0, rgba(110, 231, 183, fade));
                g.hits.push(HitBox { r: sh_r, act: StudioAct::DragControlStart(DragControl::TrimStart(scrub_track)) });
                g.hits.push(HitBox { r: eh_r, act: StudioAct::DragControlStart(DragControl::TrimEnd(scrub_track)) });

                r.br_text.SetColor(&rgba(161, 161, 175, 0.88 * fade));
                draw_text_brush(
                    &dc,
                    &r.f_mono,
                    &format!("Trim {}s → {}s / {:.1}s", g.opts.trim_start_sec, g.opts.trim_end_sec, dur),
                    rect(prev_pane.left + 14.0, prev_pane.bottom - 42.0, prev_pane.right - 14.0, prev_pane.bottom - 26.0),
                    &r.br_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                );
            }
            FileCategory::Pdf => {
                let (pw, ph) = g
                    .probe_info
                    .as_ref()
                    .filter(|p| p.width > 0 && p.height > 0)
                    .map(|p| (p.width as f32, p.height as f32))
                    .unwrap_or((8.5, 11.0));
                let draw_r = fit_rect_aspect(pw, ph, canvas_r);
                if let Some(ref obmp) = r.orig_bmp {
                    dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                } else {
                    r.br_text.SetColor(&rgba(148, 163, 184, 0.85 * fade));
                    draw_text_brush(&dc, &r.f_small, "PDF Document ready", canvas_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                let pc = g.probe_info.as_ref().map(|p| p.page_count.max(1)).unwrap_or(1);
                r.br_text.SetColor(&rgba(165, 180, 252, 0.92 * fade));
                draw_text_brush(&dc, &r.f_small, &format!("Page 1 of {pc}"), rect(prev_pane.left + 12.0, prev_pane.bottom - 24.0, prev_pane.right - 12.0, prev_pane.bottom - 4.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            }
            _ => {
                let ext = g.files.first().and_then(|p| p.extension()).and_then(|e| e.to_str()).unwrap_or("FILE").to_ascii_uppercase();
                let emblem = rect((canvas_r.left + canvas_r.right) * 0.5 - 40.0, (canvas_r.top + canvas_r.bottom) * 0.5 - 32.0, (canvas_r.left + canvas_r.right) * 0.5 + 40.0, (canvas_r.top + canvas_r.bottom) * 0.5 + 32.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, emblem, 16.0, rgba(28, 30, 44, fade));
                r.br_text.SetColor(&rgba(165, 180, 252, 0.95 * fade));
                draw_text_brush(&dc, &r.f_h1, &ext, emblem, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                r.br_text.SetColor(&rgba(161, 161, 175, 0.88 * fade));
                draw_text_brush(&dc, &r.f_small, "Local private processing", rect(prev_pane.left + 12.0, prev_pane.bottom - 24.0, prev_pane.right - 12.0, prev_pane.bottom - 4.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            }
        }
    }

    // --- RIGHT PANE: Strictly Context-Aware Controls + Save To + Odometer ---
    let vis = settings_visibility_for_tool(g.opts.tool);
    let c_fade = fade * g.ctrl_fade.value.clamp(0.0, 1.0);
    let slide_dy = g.ctrl_slide_y.value.clamp(-12.0, 12.0);
    let rx0 = ctrl_pane.left + 14.0;
    let rx1 = ctrl_pane.right - 14.0;
    let odo_y = ctrl_pane.bottom - 34.0;

    dc.PushAxisAlignedClip(
        &ctrl_pane,
        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    );
    let mut cy = ctrl_pane.top + 13.0 + slide_dy;

    r.br_text.SetColor(&rgba(186, 198, 255, 0.96 * c_fade));
    draw_text_brush(
        &dc,
        &r.f_bold,
        &format!("{} Settings", g.opts.tool.label()),
        rect(rx0, cy, rx1 - 74.0, cy + 20.0),
        &r.br_text,
        DWRITE_TEXT_ALIGNMENT_LEADING,
    );
    let local_pill = rect(rx1 - 68.0, cy + 1.0, rx1, cy + 19.0);
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, local_pill, 7.0, rgba(26, 26, 30, c_fade));
    r.br_text.SetColor(&rgba(165, 180, 252, 0.88 * c_fade));
    draw_text_brush(&dc, &r.f_small, "Local", local_pill, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    cy += 28.0;

    let chip_bg = |hovered: bool| -> D2D1_COLOR_F {
        if hovered {
            rgba(38, 38, 46, c_fade)
        } else {
            rgba(26, 26, 30, c_fade)
        }
    };

    if vis.show_quality {
        r.br_text.SetColor(&rgba(203, 213, 225, 0.92 * c_fade));
        draw_text_brush(&dc, &r.f_small, "Quality", rect(rx0, cy, rx0 + 64.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        let m_r = rect(rx0 + 68.0, cy, rx0 + 100.0, cy + 28.0);
        let p_r = rect(rx1 - 32.0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, m_r, 8.0, chip_bg(hit(g.hover_pt, m_r)));
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, p_r, 8.0, chip_bg(hit(g.hover_pt, p_r)));
        r.br_text.SetColor(&rgba(248, 250, 252, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_bold, "−", m_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_mono, &format!("{}%", g.opts.quality), rect(rx0 + 104.0, cy, rx1 - 36.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "+", p_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustQuality(-8) });
        g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustQuality(8) });
        cy += 36.0;
    } else if vis.show_resize_scale {
        r.br_text.SetColor(&rgba(203, 213, 225, 0.92 * c_fade));
        draw_text_brush(&dc, &r.f_small, "Scale", rect(rx0, cy, rx0 + 64.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        let m_r = rect(rx0 + 68.0, cy, rx0 + 100.0, cy + 28.0);
        let p_r = rect(rx1 - 32.0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, m_r, 8.0, chip_bg(hit(g.hover_pt, m_r)));
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, p_r, 8.0, chip_bg(hit(g.hover_pt, p_r)));
        r.br_text.SetColor(&rgba(248, 250, 252, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_bold, "−", m_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_mono, &format!("{}%", g.opts.resize_pct), rect(rx0 + 104.0, cy, rx1 - 36.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "+", p_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustResizePct(-10) });
        g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustResizePct(10) });
        cy += 36.0;
    } else if vis.show_rotate_ops {
        let bw = ((rx1 - rx0) - 18.0) / 4.0;
        let mut x = rx0;
        for op in RotateOp::ALL {
            let b = rect(x, cy, x + bw, cy + 28.0);
            let active = g.opts.rotate_op == op;
            let bg = if active {
                rgba(99, 102, 241, 0.92 * c_fade)
            } else {
                chip_bg(hit(g.hover_pt, b))
            };
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, bg);
            r.br_text.SetColor(&rgba(255, 255, 255, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_small, op.label(), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: b, act: StudioAct::SelectRotate(op) });
            x += bw + 6.0;
        }
        cy += 36.0;
    } else if vis.show_bg_tolerance {
        r.br_text.SetColor(&rgba(203, 213, 225, 0.92 * c_fade));
        draw_text_brush(&dc, &r.f_small, "Tolerance", rect(rx0, cy, rx0 + 68.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        let m_r = rect(rx0 + 72.0, cy, rx0 + 104.0, cy + 28.0);
        let p_r = rect(rx1 - 32.0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, m_r, 8.0, chip_bg(hit(g.hover_pt, m_r)));
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, p_r, 8.0, chip_bg(hit(g.hover_pt, p_r)));
        r.br_text.SetColor(&rgba(248, 250, 252, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_bold, "−", m_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_mono, &format!("{}", g.opts.bg_tolerance), rect(rx0 + 108.0, cy, rx1 - 36.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "+", p_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustBgTolerance(-6) });
        g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustBgTolerance(6) });
        cy += 34.0;
        r.br_text.SetColor(&rgba(161, 168, 186, 0.88 * c_fade));
        draw_text_brush(&dc, &r.f_small, tool_context_summary(g.opts.tool), rect(rx0, cy, rx1, cy + 20.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        cy += 28.0;
    } else if vis.show_rename_prefix {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Prefix: '{}'  (click to cycle)", g.opts.rename_prefix), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::CycleRenamePrefix });
        cy += 36.0;
    } else if vis.show_pdf_page_range {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Page Range: {}", g.opts.page_range), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::CyclePageRange });
        cy += 36.0;
    } else if vis.show_pdf_rotate_deg {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Rotate: {}° CW", g.opts.pdf_rotate_deg), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::CyclePdfRotateDeg });
        cy += 36.0;
    } else if vis.show_pdf_img_format {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Page Output: {}", g.opts.pdf_img_format.label()), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::TogglePdfImgFormat });
        cy += 36.0;
    }

    // PDF Page Reorder & Single-Page Removal strip (for multi-page / merged PDFs)
    if matches!(
        g.opts.tool,
        TransformTool::PdfMerge | TransformTool::PdfCompress | TransformTool::PdfRotate | TransformTool::PdfSplit
    ) {
        let pc = g.probe_info.as_ref().map(|p| p.page_count.max(1) as usize).unwrap_or_else(|| g.files.len().max(1));
        if pc > 1 || g.files.len() > 1 {
            let pages: Vec<usize> = if g.opts.pdf_page_order.is_empty() {
                (1..=pc.max(g.files.len())).collect()
            } else {
                g.opts.pdf_page_order.clone()
            };
            let hdr_r = rect(rx0, cy, rx1 - 46.0, cy + 16.0);
            r.br_text.SetColor(&rgba(161, 161, 175, 0.88 * c_fade));
            draw_text_brush(&dc, &r.f_small, &format!("Pages Order ({}):", pages.len()), hdr_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
            if !g.opts.pdf_page_order.is_empty() {
                let rst_r = rect(rx1 - 44.0, cy, rx1, cy + 16.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, rst_r, 5.0, chip_bg(hit(g.hover_pt, rst_r)));
                r.br_text.SetColor(&rgba(165, 180, 252, 0.94 * c_fade));
                draw_text_brush(&dc, &r.f_small, "Reset", rst_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                g.hits.push(HitBox { r: rst_r, act: StudioAct::PdfOrderReset });
            }
            cy += 19.0;
            let mut px = rx0;
            for (pos, pno) in pages.iter().copied().enumerate().take(4) {
                let cw = 68.0f32;
                if px + cw > rx1 {
                    break;
                }
                let pr = rect(px, cy, px + cw, cy + 24.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, pr, 7.0, rgba(28, 28, 36, 0.94 * c_fade));
                let l_r = rect(px + 1.0, cy + 2.0, px + 16.0, cy + 22.0);
                let mid_r = rect(px + 16.0, cy + 2.0, px + 38.0, cy + 22.0);
                let r_r = rect(px + 38.0, cy + 2.0, px + 53.0, cy + 22.0);
                let x_r = rect(px + 53.0, cy + 2.0, px + 67.0, cy + 22.0);
                r.br_text.SetColor(&rgba(165, 180, 252, 0.92 * c_fade));
                draw_text_brush(&dc, &r.f_small, "‹", l_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
                draw_text_brush(&dc, &r.f_small, &format!("P{pno}"), mid_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                r.br_text.SetColor(&rgba(165, 180, 252, 0.92 * c_fade));
                draw_text_brush(&dc, &r.f_small, "›", r_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                r.br_text.SetColor(&rgba(251, 113, 133, 0.92 * c_fade));
                draw_text_brush(&dc, &r.f_small, "×", x_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                g.hits.push(HitBox { r: l_r, act: StudioAct::PdfOrderMoveLeft(pos) });
                g.hits.push(HitBox { r: r_r, act: StudioAct::PdfOrderMoveRight(pos) });
                g.hits.push(HitBox { r: x_r, act: StudioAct::PdfOrderRemove(pos) });
                px += cw + 4.0;
            }
            cy += 29.0;
        }
    }
    if vis.show_trim_range {
        let half = ((rx1 - rx0) - 8.0) * 0.5;
        let s_m = rect(rx0, cy, rx0 + 24.0, cy + 28.0);
        let s_p = rect(rx0 + half - 24.0, cy, rx0 + half, cy + 28.0);
        let e_x0 = rx0 + half + 8.0;
        let e_m = rect(e_x0, cy, e_x0 + 24.0, cy + 28.0);
        let e_p = rect(rx1 - 24.0, cy, rx1, cy + 28.0);
        for &b in &[s_m, s_p, e_m, e_p] {
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 7.0, chip_bg(hit(g.hover_pt, b)));
        }
        r.br_text.SetColor(&rgba(248, 250, 252, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_bold, "−", s_m, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_mono, &format!("Start {}s", g.opts.trim_start_sec), rect(s_m.right + 2.0, cy, s_p.left - 2.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "+", s_p, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "−", e_m, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_mono, &format!("End {}s", g.opts.trim_end_sec), rect(e_m.right + 2.0, cy, e_p.left - 2.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "+", e_p, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: s_m, act: StudioAct::AdjustTrimStart(-2) });
        g.hits.push(HitBox { r: s_p, act: StudioAct::AdjustTrimStart(2) });
        g.hits.push(HitBox { r: e_m, act: StudioAct::AdjustTrimEnd(-2) });
        g.hits.push(HitBox { r: e_p, act: StudioAct::AdjustTrimEnd(2) });
        cy += 34.0;
        r.br_text.SetColor(&rgba(161, 168, 186, 0.88 * c_fade));
        draw_text_brush(&dc, &r.f_small, tool_context_summary(g.opts.tool), rect(rx0, cy, rx1, cy + 20.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        cy += 28.0;
    } else if !vis.show_video_format && !vis.show_video_resolution && !vis.show_audio_format && !vis.show_audio_bitrate {
        let info_r = rect(rx0, cy, rx1, cy + 32.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, info_r, 9.0, rgba(24, 24, 28, c_fade));
        r.br_text.SetColor(&rgba(186, 196, 214, 0.92 * c_fade));
        draw_text_brush(
            &dc,
            &r.f_small,
            tool_context_summary(g.opts.tool),
            rect(info_r.left + 10.0, info_r.top, info_r.right - 10.0, info_r.bottom),
            &r.br_text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        cy += 40.0;
    }

    if vis.show_image_formats {
        let fw = ((rx1 - rx0) - 20.0) / 5.0;
        let mut x = rx0;
        for fmt in ConvertFormat::ALL.iter().take(5) {
            let fr = rect(x, cy, x + fw, cy + 26.0);
            let active = g.opts.format == *fmt;
            let bg = if active {
                rgba(99, 102, 241, 0.90 * c_fade)
            } else {
                chip_bg(hit(g.hover_pt, fr))
            };
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, fr, 7.0, bg);
            r.br_text.SetColor(&rgba(255, 255, 255, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_small, fmt.label(), fr, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: fr, act: StudioAct::SelectFormat(*fmt) });
            x += fw + 5.0;
        }
        cy += 33.0;
    }

    if vis.show_target_size {
        let presets = [
            ("Off", TargetSizePreset::Off),
            ("<8MB", TargetSizePreset::Under8Mb),
            ("<25MB", TargetSizePreset::Under25Mb),
            ("Custom", TargetSizePreset::CustomMb(g.custom_target_mb)),
        ];
        let tw = ((rx1 - rx0) - 15.0) / 4.0;
        let mut tx = rx0;
        for (lbl, preset) in presets {
            let tr = rect(tx, cy, tx + tw, cy + 26.0);
            let active = matches!(
                (g.target_size_preset, preset),
                (TargetSizePreset::Off, TargetSizePreset::Off)
                    | (TargetSizePreset::Under8Mb, TargetSizePreset::Under8Mb)
                    | (TargetSizePreset::Under25Mb, TargetSizePreset::Under25Mb)
                    | (TargetSizePreset::CustomMb(_), TargetSizePreset::CustomMb(_))
            );
            let bg = if active {
                rgba(99, 102, 241, 0.90 * c_fade)
            } else {
                chip_bg(hit(g.hover_pt, tr))
            };
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, tr, 7.0, bg);
            r.br_text.SetColor(&rgba(255, 255, 255, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_small, lbl, tr, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: tr, act: StudioAct::SetTargetSize(preset) });
            tx += tw + 5.0;
        }
        cy += 32.0;

        if matches!(g.target_size_preset, TargetSizePreset::CustomMb(_)) && cy + 28.0 < odo_y - 36.0 {
            r.br_text.SetColor(&rgba(203, 213, 225, 0.92 * c_fade));
            draw_text_brush(&dc, &r.f_small, "Max Size", rect(rx0, cy, rx0 + 64.0, cy + 26.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
            let m_r = rect(rx0 + 68.0, cy, rx0 + 100.0, cy + 26.0);
            let p_r = rect(rx1 - 32.0, cy, rx1, cy + 26.0);
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, m_r, 8.0, chip_bg(hit(g.hover_pt, m_r)));
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, p_r, 8.0, chip_bg(hit(g.hover_pt, p_r)));
            r.br_text.SetColor(&rgba(248, 250, 252, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_bold, "−", m_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text_brush(&dc, &r.f_mono, &format!("{:.1} MB", g.custom_target_mb), rect(rx0 + 104.0, cy, rx1 - 36.0, cy + 26.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text_brush(&dc, &r.f_bold, "+", p_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustCustomTargetMb(-1.0) });
            g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustCustomTargetMb(1.0) });
            cy += 32.0;
        }
    }

    if vis.show_video_format {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Output Format: {}", g.opts.video_format.label()), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::ToggleVideoFormat });
        cy += 36.0;
    }

    if vis.show_video_resolution {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Target Resolution: {}", g.opts.video_res.label()), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::CycleVideoRes });
        cy += 36.0;
    }

    if vis.show_audio_format || vis.show_audio_bitrate {
        if vis.show_audio_format && vis.show_audio_bitrate {
            let hw = ((rx1 - rx0) - 6.0) * 0.5;
            let af_r = rect(rx0, cy, rx0 + hw, cy + 28.0);
            let br_r = rect(af_r.right + 6.0, cy, rx1, cy + 28.0);
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, af_r, 8.0, chip_bg(hit(g.hover_pt, af_r)));
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, br_r, 8.0, chip_bg(hit(g.hover_pt, br_r)));
            r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_small, &format!("Format: {}", g.opts.audio_format.label()), af_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            let br_lbl = if g.opts.audio_format == AudioTargetFormat::Wav {
                "PCM Lossless".to_string()
            } else {
                format!("{} kbps", g.opts.audio_bitrate_kbps)
            };
            draw_text_brush(&dc, &r.f_small, &br_lbl, br_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: af_r, act: StudioAct::ToggleAudioFormat });
            if g.opts.audio_format != AudioTargetFormat::Wav {
                g.hits.push(HitBox { r: br_r, act: StudioAct::CycleAudioBitrate });
            }
        } else if vis.show_audio_bitrate {
            let br_r = rect(rx0, cy, rx1, cy + 28.0);
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, br_r, 8.0, chip_bg(hit(g.hover_pt, br_r)));
            r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_small, &format!("Audio Bitrate: {} kbps", g.opts.audio_bitrate_kbps), br_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: br_r, act: StudioAct::CycleAudioBitrate });
        }
        cy += 36.0;
    }

    if vis.show_save_target {
        let save_r = rect(rx0, cy, rx1, cy + 28.0);
        g.save_btn_rect = save_r;
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, save_r, 8.0, chip_bg(hit(g.hover_pt, save_r)));
        r.br_text.SetColor(&rgba(226, 232, 240, 0.96 * c_fade));
        let chev = if g.save_menu_open { "▴" } else { "▾" };
        draw_text_brush(
            &dc,
            &r.f_small,
            &format!("Save to: {}  {chev}", g.opts.display_save_target()),
            save_r,
            &r.br_text,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        );
        g.hits.push(HitBox { r: save_r, act: StudioAct::ToggleSaveMenu });
        cy += 36.0;
    }

    if vis.show_presets && cy + 26.0 < odo_y - 4.0 {
        let pre_limit_x = rx1 - 92.0;
        let mut px = rx0;
        for (idx, pr) in g.presets.iter().enumerate().take(2) {
            let pw = (pr.name.len() as f32 * 6.8 + 18.0).clamp(64.0, 108.0);
            if px + pw > pre_limit_x {
                break;
            }
            let br = rect(px, cy, px + pw, cy + 26.0);
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, br, 8.0, chip_bg(hit(g.hover_pt, br)));
            r.br_text.SetColor(&rgba(226, 232, 240, 0.94 * c_fade));
            draw_text_brush(&dc, &r.f_small, &pr.name, br, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: br, act: StudioAct::ApplyPreset(idx) });
            px += pw + 6.0;
        }
        let save_pr_r = rect(rx1 - 88.0, cy, rx1, cy + 26.0);
        let sp_hov = hit(g.hover_pt, save_pr_r);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, save_pr_r, 8.0, if sp_hov { rgba(40, 44, 60, c_fade) } else { rgba(30, 32, 42, c_fade) });
        r.br_text.SetColor(&rgba(165, 180, 252, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, "+ Preset", save_pr_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: save_pr_r, act: StudioAct::SaveNewPreset });
    }

    dc.PopAxisAlignedClip();

    // Live Odometer Size Readout (tabular monospace non-overlapping layout at bottom of right pane)
    let (orig_b, est_b) = estimate_output_size(&g.files, &g.opts);
    let est_str = if orig_b == 0 {
        "Drop files for size".into()
    } else if est_b < orig_b {
        let pct = ((1.0 - est_b as f64 / orig_b as f64) * 100.0).round() as u32;
        format!("{} → {} · {}% smaller", format_human_size(orig_b), format_human_size(est_b), pct)
    } else {
        format!("{} → {}", format_human_size(orig_b), format_human_size(est_b))
    };
    draw_odometer_text(
        &dc,
        &r.f_mono,
        &r.br_text,
        &est_str,
        rx1,
        odo_y,
        odo_y + 24.0,
        rgba(110, 231, 183, 0.96 * fade),
        &mut g.odo_digits,
        &mut g.last_odo_text,
    );

    // Status Capsule + Real Progress Bar (footer_top..footer_top+30)
    let cap_r = rect(pad, footer_top, w_dip - pad, footer_top + 30.0);
    let cap_bg = match g.status_kind {
        1 => rgba(16, 48, 36, 0.95 * fade),
        2 => rgba(54, 20, 28, 0.95 * fade),
        _ => rgba(18, 18, 22, 0.96 * fade),
    };
    let cap_fg = match g.status_kind {
        1 => rgba(110, 231, 183, 0.98 * fade),
        2 => rgba(253, 164, 175, 0.98 * fade),
        _ => rgba(203, 213, 225, 0.94 * fade),
    };
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, cap_r, 10.0, cap_bg);
    if (g.busy || g.ffmpeg_installing) && g.progress_anim.value > 0.01 {
        let pval = g.progress_anim.value.clamp(0.03, 1.0);
        let fill_r = rect(cap_r.left, cap_r.top, cap_r.left + (cap_r.right - cap_r.left) * pval, cap_r.bottom);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, fill_r, 10.0, rgba(99, 102, 241, 0.30 * fade));
    }
    let mut cap_text_left = cap_r.left + 12.0;
    if g.busy || g.ffmpeg_installing {
        let ring_x = cap_r.left + 18.0;
        let ring_y = (cap_r.top + cap_r.bottom) * 0.5;
        draw_progress_ring(&dc, &r.br_text, r.round_stroke.as_ref(), ring_x, ring_y, 7.0, g.progress_anim.value.clamp(0.05, 1.0), rgba(129, 140, 248, 0.98 * fade));
        cap_text_left += 20.0;
    }
    let cap_text_right = if g.needs_ffmpeg_cta && !g.busy && !g.ffmpeg_installing {
        let ff_r = rect(cap_r.right - 122.0, cap_r.top + 3.0, cap_r.right - 4.0, cap_r.bottom - 3.0);
        let ff_hov = hit(g.hover_pt, ff_r);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, ff_r, 8.0, rgba(56, 189, 248, if ff_hov { 0.98 } else { 0.86 } * fade));
        r.br_text.SetColor(&rgba(6, 10, 16, 0.98 * fade));
        draw_text_brush(&dc, &r.f_bold, "Install FFmpeg", ff_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: ff_r, act: StudioAct::InstallFfmpeg });
        ff_r.left - 8.0
    } else {
        cap_r.right - 12.0
    };
    r.br_text.SetColor(&cap_fg);
    draw_text_brush(&dc, &r.f_small, &g.status_msg, rect(cap_text_left, cap_r.top, cap_text_right, cap_r.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);

    // Primary Action Row (footer_top+38 .. footer_top+76)
    let act_y = footer_top + 38.0;
    let send_w = 128.0f32;
    let btn_r = rect(pad, act_y, (w_dip - pad - send_w - 8.0).max(pad + 200.0), act_y + 38.0);
    let send_r = rect(btn_r.right + 8.0, act_y, w_dip - pad, act_y + 38.0);

    if g.busy {
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, btn_r, 12.0, rgba(44, 48, 86, fade));
        let pval = g.progress_anim.value.clamp(0.04, 1.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, rect(btn_r.left, btn_r.top, btn_r.left + (btn_r.right - btn_r.left) * pval, btn_r.bottom), 12.0, rgba(99, 102, 241, 0.72 * fade));
        r.br_text.SetColor(&rgba(255, 255, 255, 0.98 * fade));
        draw_text_brush(&dc, &r.f_bold, &format!("Processing... {:.0}%", g.progress * 100.0), btn_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);

        let cancel_hov = hit(g.hover_pt, send_r);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, send_r, 12.0, if cancel_hov { rgba(110, 26, 40, fade) } else { rgba(78, 20, 32, fade) });
        r.br_text.SetColor(&rgba(253, 164, 175, 0.98 * fade));
        draw_text_brush(&dc, &r.f_bold, "Cancel", send_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: send_r, act: StudioAct::CancelJob });
    } else {
        let btn_hov = hit(g.hover_pt, btn_r);
        fill_squircle_brush(
            &dc,
            &r.d2d_factory,
            &r.br_fill,
            btn_r,
            12.0,
            if g.ffmpeg_installing {
                rgba(48, 52, 92, fade)
            } else if btn_hov {
                rgba(110, 114, 248, fade)
            } else {
                rgba(99, 102, 241, fade)
            },
        );
        let btn_lbl = if g.ffmpeg_installing {
            format!("Installing FFmpeg... {:.0}%", g.progress * 100.0)
        } else {
            format!("Run {}", g.opts.tool.label())
        };
        r.br_text.SetColor(&rgba(255, 255, 255, 0.98 * fade));
        draw_text_brush(&dc, &r.f_bold, &btn_lbl, btn_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: btn_r, act: StudioAct::RunJob });

        let send_hov = hit(g.hover_pt, send_r);
        fill_squircle_brush(
            &dc,
            &r.d2d_factory,
            &r.br_fill,
            send_r,
            12.0,
            if send_hov { rgba(22, 62, 48, fade) } else { rgba(16, 44, 34, fade) },
        );
        r.br_text.SetColor(&rgba(110, 231, 183, 0.98 * fade));
        draw_text_brush(&dc, &r.f_bold, "Send Phone", send_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: send_r, act: StudioAct::RunSendPhone });
    }

    // Animated OLED Destination Dropdown Popover (above "Save to:" trigger)
    let menu_t = g.save_menu_t.value.clamp(0.0, 1.0);
    if menu_t > 0.02 && g.save_btn_rect.right > g.save_btn_rect.left {
        let anchor = g.save_btn_rect;
        let row_h = 26.0f32;
        let div_h = 7.0f32;
        let pad_v = 6.0f32;
        let menu_h = SaveTarget::PRESET_TARGETS.len() as f32 * row_h + div_h + row_h + pad_v * 2.0;
        let menu_w = (anchor.right - anchor.left).max(206.0);
        let menu_l = (anchor.right - menu_w).max(pad);
        let menu_b = (anchor.top - 6.0).max(menu_h + 12.0);
        let cur_h = menu_h * menu_t;
        let menu_r = rect(menu_l, menu_b - cur_h, menu_l + menu_w, menu_b);
        if g.save_menu_open {
            g.hits.push(HitBox {
                r: rect(0.0, 0.0, w_dip, h_dip),
                act: StudioAct::CloseSaveMenu,
            });
        }
        let ma = menu_t * fade;
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, menu_r, 12.0, rgba(14, 14, 18, ma));
        stroke_squircle_brush(&dc, &r.d2d_factory, &r.br_rim, menu_r, 12.0, rgba(255, 255, 255, 0.14 * ma), 1.0);

        if menu_t > 0.28 {
            dc.PushAxisAlignedClip(
                &menu_r,
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            let mut my = menu_b - menu_h + pad_v;
            for &target in &SaveTarget::PRESET_TARGETS {
                let ir = rect(menu_l + 5.0, my, menu_l + menu_w - 5.0, my + row_h - 2.0);
                let sel = g.opts.save_target == target;
                let ihov = hit(g.hover_pt, ir);
                if sel || ihov {
                    fill_squircle_brush(
                        &dc,
                        &r.d2d_factory,
                        &r.br_fill,
                        ir,
                        7.0,
                        if sel {
                            rgba(99, 102, 241, 0.24 * ma)
                        } else {
                            rgba(255, 255, 255, 0.07 * ma)
                        },
                    );
                }
                r.br_text.SetColor(&rgba(244, 244, 248, if sel { 0.99 } else { 0.88 } * ma));
                draw_text_brush(&dc, &r.f_small, target.label(), rect(ir.left + 10.0, ir.top, ir.right - 24.0, ir.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                if sel {
                    r.br_text.SetColor(&rgba(165, 180, 252, 0.98 * ma));
                    draw_text_brush(&dc, &r.f_bold, "✓", rect(ir.right - 22.0, ir.top, ir.right - 6.0, ir.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                if g.save_menu_open {
                    g.hits.push(HitBox { r: ir, act: StudioAct::SelectSaveTarget(target) });
                }
                my += row_h;
            }
            // Hairline separator before Choose Folder...
            r.br_rim.SetColor(&rgba(255, 255, 255, 0.08 * ma));
            dc.DrawLine(
                Vector2 { X: menu_l + 10.0, Y: my + 3.0 },
                Vector2 { X: menu_l + menu_w - 10.0, Y: my + 3.0 },
                &r.br_rim,
                0.8,
                None,
            );
            my += div_h;

            let pick_r = rect(menu_l + 5.0, my, menu_l + menu_w - 5.0, my + row_h - 2.0);
            let sel_cust = g.opts.save_target == SaveTarget::CustomFolder;
            let phov = hit(g.hover_pt, pick_r);
            if sel_cust || phov {
                fill_squircle_brush(
                    &dc,
                    &r.d2d_factory,
                    &r.br_fill,
                    pick_r,
                    7.0,
                    if sel_cust {
                        rgba(99, 102, 241, 0.24 * ma)
                    } else {
                        rgba(255, 255, 255, 0.07 * ma)
                    },
                );
            }
            let folder_lbl = if let Some(ref p) = g.opts.custom_output_dir {
                let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("Custom");
                format!("Choose Folder... ({n})")
            } else {
                "Choose Folder...".into()
            };
            r.br_text.SetColor(&rgba(165, 180, 252, 0.96 * ma));
            draw_text_brush(&dc, &r.f_small, &folder_lbl, rect(pick_r.left + 10.0, pick_r.top, pick_r.right - 22.0, pick_r.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
            if sel_cust {
                r.br_text.SetColor(&rgba(165, 180, 252, 0.98 * ma));
                draw_text_brush(&dc, &r.f_bold, "✓", rect(pick_r.right - 22.0, pick_r.top, pick_r.right - 6.0, pick_r.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            }
            if g.save_menu_open {
                g.hits.push(HitBox { r: pick_r, act: StudioAct::PickCustomFolder });
            }
            dc.PopAxisAlignedClip();
        }
    }

    dc.SetTransform(&Matrix3x2::identity());
    let _ = dc.EndDraw(None, None);
    let _ = r.swap_chain.Present(0, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0));
    g.renderer = Some(r);
}

impl StudioRenderer {
    fn new(hwnd: HWND, w_px: u32, h_px: u32, dpi_scale: f32) -> Result<Self, String> {
        unsafe {
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
            let mut dev = None;
            if D3D11CreateDevice(
                None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels), D3D11_SDK_VERSION, Some(&mut dev), None, None,
            ).is_err() {
                D3D11CreateDevice(
                    None, D3D_DRIVER_TYPE_WARP, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels), D3D11_SDK_VERSION, Some(&mut dev), None, None,
                ).map_err(|e| format!("D3D11CreateDevice: {e}"))?;
            }
            let d3d = dev.ok_or("null d3d")?;
            let dxgi_dev: IDXGIDevice = d3d.cast().map_err(|e| e.to_string())?;
            let adapter = dxgi_dev.GetAdapter().map_err(|e| e.to_string())?;
            let factory: IDXGIFactory2 = adapter.GetParent().map_err(|e| e.to_string())?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w_px,
                Height: h_px,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_UNSPECIFIED,
                Flags: 0,
            };
            let swap_chain = factory
                .CreateSwapChainForHwnd(&d3d, hwnd, &desc, None, None)
                .map_err(|e| e.to_string())?;
            let d2d_factory: ID2D1Factory1 = D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            ).map_err(|e| e.to_string())?;
            let d2d_dev = d2d_factory.CreateDevice(&dxgi_dev).map_err(|e| e.to_string())?;
            let dc = d2d_dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).map_err(|e| e.to_string())?;
            let back: IDXGISurface = swap_chain.GetBuffer(0).map_err(|e| e.to_string())?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0 * dpi_scale,
                dpiY: 96.0 * dpi_scale,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let target_bmp = dc.CreateBitmapFromDxgiSurface(&back, Some(&props)).map_err(|e| e.to_string())?;
            dc.SetTarget(&target_bmp);
            dc.SetDpi(96.0 * dpi_scale, 96.0 * dpi_scale);

            let dwrite: IDWriteFactory = DWriteCreateFactory(windows::Win32::Graphics::DirectWrite::DWRITE_FACTORY_TYPE_SHARED).map_err(|e| e.to_string())?;
            let mk = |fam: &str, wt, sz: f32| -> Result<IDWriteTextFormat, String> {
                let fw = w(fam);
                let lw = w("en-us");
                let fmt = dwrite.CreateTextFormat(PCWSTR(fw.as_ptr()), None, wt, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, sz, PCWSTR(lw.as_ptr())).map_err(|e| e.to_string())?;
                if let Ok(el) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                    let _ = fmt.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &el);
                }
                Ok(fmt)
            };

            let round_stroke = ID2D1Factory::CreateStrokeStyle(
                &d2d_factory,
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 4.0,
                    ..Default::default()
                },
                None,
            ).ok();
            let br_fill = dc.CreateSolidColorBrush(&rgba(18, 18, 22, 1.0), None).map_err(|e| e.to_string())?;
            let br_text = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None).map_err(|e| e.to_string())?;
            let br_rim = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.1), None).map_err(|e| e.to_string())?;

            let f_h1 = mk("Segoe UI", DWRITE_FONT_WEIGHT_BOLD, 17.0)?;
            let f_bold = mk("Segoe UI", DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.0)?;
            let f_small = mk("Segoe UI", DWRITE_FONT_WEIGHT_MEDIUM, 11.0)?;
            let f_mono = mk("Consolas", DWRITE_FONT_WEIGHT_REGULAR, 11.4)?;

            Ok(Self {
                _d3d: d3d,
                swap_chain,
                d2d_factory,
                dc,
                _target_bmp: Some(target_bmp),
                _dwrite: dwrite,
                f_h1,
                f_bold,
                f_small,
                f_mono,
                round_stroke,
                br_fill,
                br_text,
                br_rim,
                orig_bmp: None,
                after_bmp: None,
                w_px,
                h_px,
                dpi_scale,
            })
        }
    }

    fn resize(&mut self, w_px: u32, h_px: u32, dpi_scale: f32) -> Result<(), String> {
        unsafe {
            let nw = w_px.max(100);
            let nh = h_px.max(100);
            self._target_bmp = None;
            self.dc.SetTarget(None);
            self.swap_chain
                .ResizeBuffers(0, nw, nh, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))
                .map_err(|e| e.to_string())?;
            let back: IDXGISurface = self.swap_chain.GetBuffer(0).map_err(|e| e.to_string())?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0 * dpi_scale,
                dpiY: 96.0 * dpi_scale,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let target_bmp = self
                .dc
                .CreateBitmapFromDxgiSurface(&back, Some(&props))
                .map_err(|e| e.to_string())?;
            self.dc.SetTarget(&target_bmp);
            self.dc.SetDpi(96.0 * dpi_scale, 96.0 * dpi_scale);
            self._target_bmp = Some(target_bmp);
            self.w_px = nw;
            self.h_px = nh;
            self.dpi_scale = dpi_scale;
            Ok(())
        }
    }
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F { left, top, right, bottom }
}

fn hit(pt: (f32, f32), r: D2D_RECT_F) -> bool {
    pt.0 >= r.left && pt.0 <= r.right && pt.1 >= r.top && pt.1 <= r.bottom
}

unsafe fn fill_squircle_brush(
    dc: &ID2D1DeviceContext,
    _fac: &ID2D1Factory1,
    br: &ID2D1SolidColorBrush,
    r: D2D_RECT_F,
    radius: f32,
    col: D2D1_COLOR_F,
) {
    br.SetColor(&col);
    dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, br);
}

unsafe fn stroke_squircle_brush(
    dc: &ID2D1DeviceContext,
    _fac: &ID2D1Factory1,
    br: &ID2D1SolidColorBrush,
    r: D2D_RECT_F,
    radius: f32,
    col: D2D1_COLOR_F,
    width: f32,
) {
    br.SetColor(&col);
    dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, br, width, None);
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

unsafe fn draw_text_brush(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    txt: &str,
    r: D2D_RECT_F,
    br: &ID2D1SolidColorBrush,
    align: DWRITE_TEXT_ALIGNMENT,
) {
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    let tw: Vec<u16> = txt.encode_utf16().collect();
    dc.DrawText(&tw, fmt, &r, br, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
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
