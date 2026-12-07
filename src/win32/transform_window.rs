//! Pure OLED Black Direct2D Transform Studio Window (`Nens Transform Studio`)
//! Local batch file transformation with 9 tools, live size estimator, presets, and drag-and-drop.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory, ID2D1Factory1,
    ID2D1RenderTarget, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES, D2D1_BITMAP_PROPERTIES1, D2D1_CAP_STYLE_ROUND,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_GAMMA_2_2, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LINE_JOIN_ROUND,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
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
    ScreenToClient, SetWindowRgn, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_PATHMUSTEXIST,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, KillTimer, LoadCursorW,
    PostMessageW, RegisterClassW, SetForegroundWindow, SetTimer, ShowWindow, CS_DBLCLKS,
    CS_HREDRAW, CS_VREDRAW, HTCAPTION, IDC_ARROW, SW_MINIMIZE, SW_SHOW, WM_DESTROY,
    WM_DPICHANGED, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW, WS_MINIMIZEBOX, WS_POPUP, WS_VISIBLE,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::config::TransformPreset;
use crate::render::geometry::{create_squircle_rect_path, decode_scaled_thumbnail_file, is_image_extension};
use crate::util::spring::Spring;
use crate::widgets::transform_studio::{
    classify_files, decode_any_preview_thumbnail_bgra, estimate_output_size, execute_transform_job,
    format_human_size, install_portable_ffmpeg, is_needs_ffmpeg_error, AudioTargetFormat,
    ConvertFormat, FileCategory, RotateOp, SaveTarget, TransformOptions, TransformOutcome,
    TransformTool, VideoResolution, VideoTargetFormat, NEEDS_FFMPEG_PREFIX,
};
use crate::win32::drag_drop::{DropMailbox, NotchDropTarget, WM_APP_FILES_DROPPED};

pub const WM_APP_TRANSFORM_DONE: u32 = 0x8000 + 67;
const WM_APP_TRANSFORM_JOB_PROGRESS: u32 = 0x8000 + 71;
const WM_APP_TRANSFORM_JOB_COMPLETE: u32 = 0x8000 + 72;
const WM_APP_FFMPEG_INSTALL_PROGRESS: u32 = 0x8000 + 73;
const WM_APP_FFMPEG_INSTALL_DONE: u32 = 0x8000 + 74;
const TIMER_STUDIO_ANIM: usize = 9103;

const WIN_W_DIP: f32 = 620.0;
const WIN_H_DIP: f32 = 616.0;

#[derive(Debug, Clone)]
pub struct TransformDoneResult {
    pub outcome: Result<TransformOutcome, String>,
    pub updated_presets: Option<Vec<TransformPreset>>,
}

#[derive(Debug, Clone)]
enum StudioAct {
    SelectTool(TransformTool),
    SelectFormat(ConvertFormat),
    CycleSaveTarget,
    AdjustQuality(i16),
    AdjustResizePct(i32),
    SelectRotate(RotateOp),
    AdjustBgTolerance(i16),
    CycleRenamePrefix,
    ApplyPreset(usize),
    SaveNewPreset,
    AddFiles,
    RemoveFile(usize),
    RunJob,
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
    _f_body: IDWriteTextFormat,
    f_small: IDWriteTextFormat,
    f_mono: IDWriteTextFormat,
    thumbs: HashMap<PathBuf, Option<ID2D1Bitmap>>,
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
    busy: bool,
    ffmpeg_installing: bool,
    needs_ffmpeg_cta: bool,
    status_kind: u8,
    progress: f32,
    status_msg: String,
    scroll_y: f32,
    hover_pt: (f32, f32),
    hits: Vec<HitBox>,
    scale_t: Spring,
    tool_hl_x: Spring,
    tool_hl_y: Spring,
    tool_hl_w: Spring,
    tool_hl_h: Spring,
    tile_hover: [Spring; 9],
    progress_anim: Spring,
    odo_digits: Vec<(u8, Spring)>,
    last_odo_text: String,
    drop_mailbox: Arc<Mutex<DropMailbox>>,
    _drop_target: Option<IDropTarget>,
    renderer: Option<StudioRenderer>,
}

unsafe impl Send for StudioRenderer {}
unsafe impl Send for StudioBridge {}

static STUDIO_BRIDGE: OnceLock<Arc<Mutex<StudioBridge>>> = OnceLock::new();
static STUDIO_RESULT: OnceLock<Arc<Mutex<Option<TransformDoneResult>>>> = OnceLock::new();
static CLASS_REG: OnceLock<()> = OnceLock::new();

fn bridge() -> &'static Arc<Mutex<StudioBridge>> {
    STUDIO_BRIDGE.get_or_init(|| {
        Arc::new(Mutex::new(StudioBridge {
            hwnd: 0,
            notch_hwnd: 0,
            files: Vec::new(),
            opts: TransformOptions::default(),
            presets: crate::config::default_transform_presets(),
            presets_dirty: false,
            busy: false,
            ffmpeg_installing: false,
            needs_ffmpeg_cta: false,
            status_kind: 0,
            progress: 0.0,
            status_msg: "Drop files here or pick a local tool".into(),
            scroll_y: 0.0,
            hover_pt: (-1.0, -1.0),
            hits: Vec::new(),
            scale_t: Spring::from_freq_damping(0.90, 26.0, 0.78),
            tool_hl_x: Spring::from_freq_damping(18.0, 26.0, 0.76),
            tool_hl_y: Spring::from_freq_damping(134.0, 26.0, 0.76),
            tool_hl_w: Spring::from_freq_damping(184.0, 26.0, 0.76),
            tool_hl_h: Spring::from_freq_damping(48.0, 26.0, 0.76),
            tile_hover: std::array::from_fn(|_| Spring::from_freq_damping(0.0, 22.0, 0.76)),
            progress_anim: Spring::from_freq_damping(0.0, 18.0, 0.85),
            odo_digits: Vec::new(),
            last_odo_text: String::new(),
            drop_mailbox: Arc::new(Mutex::new(DropMailbox::default())),
            _drop_target: None,
            renderer: None,
        }))
    })
}

fn result_box() -> &'static Arc<Mutex<Option<TransformDoneResult>>> {
    STUDIO_RESULT.get_or_init(|| Arc::new(Mutex::new(None)))
}

pub fn take_transform_result() -> Option<TransformDoneResult> {
    result_box().lock().ok()?.take()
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
        g.progress = 0.0;
        g.progress_anim.snap(0.0);
        g.busy = false;
        g.ffmpeg_installing = false;
        g.needs_ffmpeg_cta = false;
        g.status_kind = 0;
        g.scale_t.snap(0.90);
        g.scale_t.target = 1.0;
        let existing = HWND(g.hwnd as _);
        if g.hwnd != 0 && !existing.is_invalid() {
            unsafe {
                let _ = SetTimer(Some(existing), TIMER_STUDIO_ANIM, 16, None);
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
            WS_EX_APPWINDOW,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_MINIMIZEBOX | WS_VISIBLE,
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
        let adj_w = ((WIN_W_DIP * dpi).round() as i32).min((mw - 24).max(380));
        let adj_h = ((WIN_H_DIP * dpi).round() as i32).min((mh - 28).max(400));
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
        }
        let _ = SetTimer(Some(hwnd), TIMER_STUDIO_ANIM, 16, None);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

unsafe extern "system" fn studio_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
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
                windows::Win32::Foundation::LRESULT(HTCAPTION as isize)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_TIMER if wparam.0 == TIMER_STUDIO_ANIM => {
            let mut active_anim = false;
            if let Ok(mut g) = bridge().lock() {
                g.scale_t.step(0.016);
                g.tool_hl_x.step(0.016);
                g.tool_hl_y.step(0.016);
                g.tool_hl_w.step(0.016);
                g.tool_hl_h.step(0.016);
                g.progress_anim.target = if g.busy || g.ffmpeg_installing {
                    g.progress.clamp(0.04, 1.0)
                } else {
                    0.0
                };
                g.progress_anim.step(0.016);
                for sp in &mut g.tile_hover {
                    sp.step(0.016);
                    if !sp.is_settled() {
                        active_anim = true;
                    }
                }
                for (_, sp) in &mut g.odo_digits {
                    sp.step(0.016);
                    if !sp.is_settled() {
                        active_anim = true;
                    }
                }
                if g.busy
                    || g.ffmpeg_installing
                    || !g.scale_t.is_settled()
                    || !g.tool_hl_x.is_settled()
                    || !g.tool_hl_y.is_settled()
                    || !g.progress_anim.is_settled()
                {
                    active_anim = true;
                }
            }
            if active_anim {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_PAINT => {
            if let Ok(mut g) = bridge().lock() {
                render_studio(&mut g);
            }
            let _ = windows::Win32::Graphics::Gdi::ValidateRect(Some(hwnd), None);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
            let lx = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
            if let Ok(mut g) = bridge().lock() {
                g.hover_pt = (lx, ly);
            }
            let _ = SetTimer(Some(hwnd), TIMER_STUDIO_ANIM, 16, None);
            let _ = InvalidateRect(Some(hwnd), None, false);
            windows::Win32::Foundation::LRESULT(0)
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
                handle_studio_action(hwnd, act);
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            if let Ok(mut g) = bridge().lock() {
                g.scroll_y = (g.scroll_y - delta * 28.0).clamp(0.0, 120.0);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            windows::Win32::Foundation::LRESULT(0)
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
                let cat = classify_files(&g.files);
                let allowed = TransformTool::for_category(cat);
                if !allowed.contains(&g.opts.tool) {
                    g.opts.tool = TransformTool::default_for_category(cat);
                }
                g.status_msg = format!("Loaded {} · {}", g.files.len(), cat.label());
            }
            let _ = SetTimer(Some(hwnd), TIMER_STUDIO_ANIM, 16, None);
            let _ = InvalidateRect(Some(hwnd), None, false);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_APP_TRANSFORM_JOB_PROGRESS => {
            let pct = (wparam.0.min(100) as f32) / 100.0;
            if let Ok(mut g) = bridge().lock() {
                g.progress = pct;
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_APP_TRANSFORM_JOB_COMPLETE => {
            let notch_raw = if let Ok(mut g) = bridge().lock() {
                g.busy = false;
                g.progress = 1.0;
                if let Some(res) = result_box().lock().ok().and_then(|g| g.as_ref().cloned()) {
                    match &res.outcome {
                        Ok(o) => {
                            g.needs_ffmpeg_cta = false;
                            g.status_kind = 1;
                            g.status_msg = format!("Done ✓ — {}", o.summary);
                        }
                        Err(e) => {
                            g.needs_ffmpeg_cta = is_needs_ffmpeg_error(e);
                            g.status_kind = 2;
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
            windows::Win32::Foundation::LRESULT(0)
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
            windows::Win32::Foundation::LRESULT(0)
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
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = ((wparam.0 & 0xFFFF) as f32 / 96.0).max(1.0);
            let sug = unsafe { *(lparam.0 as *const RECT) };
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
            let nw = (sug.right - sug.left).min((mw - 24).max(380)).max(380);
            let nh = (sug.bottom - sug.top).min((mh - 28).max(400)).max(400);
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                hwnd,
                None,
                sug.left,
                sug.top,
                nw,
                nh,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
            );
            let rgn = CreateRoundRectRgn(0, 0, nw + 1, nh + 1, (48.0 * new_dpi) as i32, (48.0 * new_dpi) as i32);
            let _ = SetWindowRgn(hwnd, Some(rgn), true);
            if let Ok(mut g) = bridge().lock() {
                if let Some(ref mut r) = g.renderer {
                    let _ = r.resize(nw as u32, nh as u32, new_dpi);
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_STUDIO_ANIM);
            let _ = RevokeDragDrop(hwnd);
            if let Ok(mut g) = bridge().lock() {
                g.hwnd = 0;
                g._drop_target = None;
                g.renderer = None;
            }
            windows::Win32::Foundation::LRESULT(0)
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
            let _ = unsafe { DestroyWindow(hwnd) };
            return;
        }
        StudioAct::AddFiles => {
            let picked = pick_multiple_files(hwnd);
            if !picked.is_empty() {
                if let Ok(mut g) = bridge().lock() {
                    for p in picked {
                        if !g.files.contains(&p) {
                            g.files.push(p);
                        }
                    }
                    let cat = classify_files(&g.files);
                    if !TransformTool::for_category(cat).contains(&g.opts.tool) {
                        g.opts.tool = TransformTool::default_for_category(cat);
                    }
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
            }
            let _ = unsafe { SetTimer(Some(hwnd), TIMER_STUDIO_ANIM, 16, None) };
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
            let (files, opts, presets_opt, busy) = {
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
                g.busy = true;
                g.needs_ffmpeg_cta = false;
                g.status_kind = 0;
                g.progress = 0.05;
                g.status_msg = if g.opts.save_target == SaveTarget::SendToPhone {
                    format!("Preparing {} & sending to Phone...", g.opts.tool.label())
                } else {
                    format!("Running {}...", g.opts.tool.label())
                };
                let po = if g.presets_dirty {
                    g.presets_dirty = false;
                    Some(g.presets.clone())
                } else {
                    None
                };
                (g.files.clone(), g.opts.clone(), po, g.busy)
            };
            let _ = unsafe { SetTimer(Some(hwnd), TIMER_STUDIO_ANIM, 16, None) };
            let _ = busy;
            let studio_raw = hwnd.0 as usize;
            std::thread::spawn(move || {
                let outcome = execute_transform_job(&files, &opts, |pct, _label| unsafe {
                    let h = HWND(studio_raw as _);
                    if !h.is_invalid() {
                        let _ = PostMessageW(
                            Some(h),
                            WM_APP_TRANSFORM_JOB_PROGRESS,
                            WPARAM((pct.clamp(0.0, 1.0) * 100.0).round() as usize),
                            LPARAM(0),
                        );
                    }
                });
                if let Ok(mut rb) = result_box().lock() {
                    *rb = Some(TransformDoneResult {
                        outcome,
                        updated_presets: presets_opt,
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
                match other {
                    StudioAct::SelectTool(t) => {
                        g.opts.tool = t;
                        if t != TransformTool::Compress {
                            g.opts.max_target_mb = None;
                        }
                    }
                    StudioAct::SelectFormat(f) => g.opts.format = f,
                    StudioAct::CycleSaveTarget => {
                        let cur = SaveTarget::ALL.iter().position(|&s| s == g.opts.save_target).unwrap_or(0);
                        g.opts.save_target = SaveTarget::ALL[(cur + 1) % SaveTarget::ALL.len()];
                    }
                    StudioAct::AdjustQuality(d) => {
                        let next = (g.opts.quality as i16 + d).clamp(20, 98) as u8;
                        g.opts.quality = next;
                    }
                    StudioAct::AdjustResizePct(d) => {
                        let next = (g.opts.resize_pct as i32 + d).clamp(15, 200) as u32;
                        g.opts.resize_pct = next;
                    }
                    StudioAct::SelectRotate(op) => g.opts.rotate_op = op,
                    StudioAct::AdjustBgTolerance(d) => {
                        let next = (g.opts.bg_tolerance as i16 + d).clamp(12, 95) as u8;
                        g.opts.bg_tolerance = next;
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
                        if idx < g.files.len() {
                            g.files.remove(idx);
                            let cat = classify_files(&g.files);
                            if !TransformTool::for_category(cat).contains(&g.opts.tool) {
                                g.opts.tool = TransformTool::default_for_category(cat);
                            }
                        }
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
                    }
                    StudioAct::AdjustTrimEnd(d) => {
                        let min_end = g.opts.trim_start_sec + 1;
                        g.opts.trim_end_sec = (g.opts.trim_end_sec as i32 + d).max(min_end as i32) as u32;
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
                    StudioAct::AddFiles
                    | StudioAct::RunJob
                    | StudioAct::RunSendPhone
                    | StudioAct::InstallFfmpeg
                    | StudioAct::MinimizeWin
                    | StudioAct::CloseWin => {}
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

unsafe fn draw_odometer_text(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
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

    let chars: Vec<char> = txt.chars().collect();
    let total_w: f32 = chars
        .iter()
        .map(|c| if c.is_ascii_digit() { 7.6 } else if *c == ' ' { 4.2 } else { 7.0 })
        .sum();
    let mut cx = right_x - total_w;
    dc.PushAxisAlignedClip(
        &D2D_RECT_F { left: right_x - total_w - 6.0, top: top_y - 1.0, right: right_x + 2.0, bottom: bot_y + 1.0 },
        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    );
    for (i, &ch) in chars.iter().enumerate() {
        let cw = if ch.is_ascii_digit() { 7.6 } else if ch == ' ' { 4.2 } else { 7.0 };
        let dy = if ch.is_ascii_digit() {
            digits.get(i).map(|d| d.1.value).unwrap_or(0.0)
        } else {
            0.0
        };
        let mut s = [0u8; 4];
        let gs = ch.encode_utf8(&mut s);
        draw_text(
            dc,
            fmt,
            gs,
            rect(cx - 1.0, top_y + dy, cx + cw + 2.0, bot_y + dy),
            col,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        );
        cx += cw;
    }
    dc.PopAxisAlignedClip();
}

unsafe fn draw_progress_ring(
    dc: &ID2D1DeviceContext,
    fac: &ID2D1Factory1,
    cx: f32,
    cy: f32,
    radius: f32,
    pct: f32,
    col: D2D1_COLOR_F,
) {
    let track_col = rgba(255, 255, 255, 0.22);
    if let Ok(tbr) = dc.CreateSolidColorBrush(&track_col, None) {
        dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: radius, radiusY: radius }, &tbr, 2.0, None);
    }
    let steps = 28usize;
    let active_steps = ((pct.clamp(0.02, 1.0)) * steps as f32).round() as usize;
    let ss = ID2D1Factory::CreateStrokeStyle(
        fac,
        &D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 4.0,
            ..Default::default()
        },
        None,
    ).ok();
    if let Ok(br) = dc.CreateSolidColorBrush(&col, None) {
        for s in 0..active_steps {
            let a0 = -std::f32::consts::FRAC_PI_2 + (s as f32 / steps as f32) * std::f32::consts::TAU;
            let a1 = -std::f32::consts::FRAC_PI_2 + ((s + 1) as f32 / steps as f32) * std::f32::consts::TAU;
            dc.DrawLine(
                Vector2 { X: cx + radius * a0.cos(), Y: cy + radius * a0.sin() },
                Vector2 { X: cx + radius * a1.cos(), Y: cy + radius * a1.sin() },
                &br,
                2.2,
                ss.as_ref(),
            );
        }
    }
}

unsafe fn render_studio(g: &mut StudioBridge) {
    let Some(mut r) = g.renderer.take() else { return };
    g.hits.clear();

    let dc = r.dc.clone();
    let w_dip = (r.w_px as f32 / r.dpi_scale).max(400.0);
    let h_dip = (r.h_px as f32 / r.dpi_scale).max(400.0);
    let pad = 18.0f32;
    let cw = w_dip - pad * 2.0;
    let sc = g.scale_t.value.clamp(0.84, 1.04);
    let fade = ((sc - 0.86) / 0.14).clamp(0.0, 1.0);

    dc.BeginDraw();
    dc.SetTransform(&Matrix3x2::identity());
    dc.Clear(Some(&rgba(0, 0, 0, 1.0)));

    let win_tx = Matrix3x2::translation(-w_dip * 0.5, -h_dip * 0.5)
        * Matrix3x2::scale(sc, sc)
        * Matrix3x2::translation(w_dip * 0.5, h_dip * 0.5);
    dc.SetTransform(&win_tx);

    // Pure OLED rim sheen + delicate top specular rim-light
    let rim_col = if g.busy || g.ffmpeg_installing {
        rgba(99, 102, 241, 0.34 * fade)
    } else if g.status_kind == 1 {
        rgba(52, 211, 153, 0.34 * fade)
    } else if g.status_kind == 2 {
        rgba(244, 63, 94, 0.34 * fade)
    } else {
        rgba(255, 255, 255, 0.09 * fade)
    };
    if let Ok(rim) = create_squircle_rect_path(&r.d2d_factory, 0.75, 0.75, w_dip - 0.75, h_dip - 0.75, 24.0) {
        if let Ok(br) = dc.CreateSolidColorBrush(&rim_col, None) {
            dc.DrawGeometry(&rim, &br, 1.0, None);
        }
    }
    if let Ok(spec) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.09 * fade), None) {
        dc.DrawLine(Vector2 { X: 26.0, Y: 1.0 }, Vector2 { X: w_dip - 26.0, Y: 1.0 }, &spec, 1.0, None);
    }

    let cat = classify_files(&g.files);

    // Hero preview thumbnail in frameless draggable header
    let hero_r = rect(pad, 11.0, pad + 42.0, 53.0);
    fill_squircle(&dc, &r.d2d_factory, hero_r, 12.0, rgba(18, 18, 22, fade));
    if let Some(first_p) = g.files.first().cloned() {
        let bmp_opt = load_or_cache_preview(&dc, &mut r.thumbs, &first_p);
        if let Some(bmp) = bmp_opt {
            dc.DrawBitmap(&bmp, Some(&hero_r), 0.96 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
        } else {
            let ext_up = first_p.extension().and_then(|s| s.to_str()).unwrap_or("FILE").to_ascii_uppercase();
            draw_text(&dc, &r.f_mono, &ext_up.chars().take(4).collect::<String>(), hero_r, rgba(165, 180, 252, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
        }
    } else {
        draw_text(&dc, &r.f_bold, "N", hero_r, rgba(165, 180, 252, 0.85 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
    }

    let hdr_tx = pad + 52.0;
    draw_text(&dc, &r.f_h1, "Transform Studio", rect(hdr_tx, 9.0, hdr_tx + 170.0, 34.0), rgba(255, 255, 255, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
    let badge_r = rect(hdr_tx + 168.0, 12.0, hdr_tx + 266.0, 31.0);
    fill_squircle(&dc, &r.d2d_factory, badge_r, 9.0, rgba(24, 24, 30, fade));
    draw_text(&dc, &r.f_small, cat.label(), badge_r, rgba(165, 180, 252, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);

    let first_summary = if let Some(p) = g.files.first() {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("file");
        let total: u64 = g.files.iter().map(|f| fs::metadata(f).map(|m| m.len()).unwrap_or(0)).sum();
        if g.files.len() > 1 {
            format!("{} files · {}", g.files.len(), format_human_size(total))
        } else {
            format!("{name} · {}", format_human_size(total))
        }
    } else {
        "Drop files below to start".into()
    };
    draw_text(&dc, &r.f_small, &first_summary, rect(hdr_tx, 33.0, w_dip - 88.0, 52.0), rgba(161, 161, 175, 0.88 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);

    let min_r = rect(w_dip - 78.0, 12.0, w_dip - 50.0, 36.0);
    let cls_r = rect(w_dip - 44.0, 12.0, w_dip - 16.0, 36.0);
    fill_squircle(&dc, &r.d2d_factory, min_r, 9.0, rgba(24, 24, 28, if hit(g.hover_pt, min_r) { 1.0 } else { 0.85 } * fade));
    fill_squircle(&dc, &r.d2d_factory, cls_r, 9.0, rgba(44, 20, 26, if hit(g.hover_pt, cls_r) { 1.0 } else { 0.85 } * fade));
    draw_text(&dc, &r.f_bold, "−", min_r, rgba(226, 232, 240, 0.9 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
    draw_text(&dc, &r.f_bold, "×", cls_r, rgba(251, 113, 133, 0.95 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
    g.hits.push(HitBox { r: min_r, act: StudioAct::MinimizeWin });
    g.hits.push(HitBox { r: cls_r, act: StudioAct::CloseWin });

    // File thumbnail / file-type preview strip
    let strip_y = 60.0f32;
    let strip_h = 48.0f32;
    fill_squircle(&dc, &r.d2d_factory, rect(pad, strip_y, w_dip - pad, strip_y + strip_h), 14.0, rgba(18, 18, 20, fade));
    let mut fx = pad + 7.0;
    for (idx, p) in g.files.iter().enumerate().take(5) {
        if fx + 88.0 > w_dip - pad - 82.0 {
            break;
        }
        let chip_r = rect(fx, strip_y + 6.0, fx + 88.0, strip_y + strip_h - 6.0);
        let hov = hit(g.hover_pt, chip_r);
        fill_squircle(&dc, &r.d2d_factory, chip_r, 10.0, rgba(28, 28, 32, if hov { 1.0 } else { 0.86 } * fade));
        let ext_up = p.extension().and_then(|s| s.to_str()).unwrap_or("FILE").to_ascii_uppercase();
        if let Some(bmp) = load_or_cache_preview(&dc, &mut r.thumbs, p) {
            dc.DrawBitmap(
                &bmp,
                Some(&rect(fx + 5.0, strip_y + 10.0, fx + 33.0, strip_y + 38.0)),
                0.95 * fade,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        } else {
            let tag_r = rect(fx + 5.0, strip_y + 11.0, fx + 35.0, strip_y + 37.0);
            fill_squircle(&dc, &r.d2d_factory, tag_r, 7.0, rgba(44, 46, 68, 0.95 * fade));
            draw_text(&dc, &r.f_mono, &ext_up.chars().take(4).collect::<String>(), tag_r, rgba(165, 180, 252, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
        }
        let nm = p.file_name().and_then(|s| s.to_str()).unwrap_or("file");
        draw_text(&dc, &r.f_small, nm, rect(fx + 38.0, strip_y + 8.0, fx + 84.0, strip_y + 40.0), rgba(235, 235, 245, 0.90 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
        g.hits.push(HitBox { r: chip_r, act: StudioAct::RemoveFile(idx) });
        fx += 93.0;
    }
    let add_r = rect(w_dip - pad - 76.0, strip_y + 7.0, w_dip - pad - 7.0, strip_y + strip_h - 7.0);
    let add_hov = hit(g.hover_pt, add_r);
    fill_squircle(&dc, &r.d2d_factory, add_r, 10.0, rgba(34, 34, 40, if add_hov { 1.0 } else { 0.85 } * fade));
    draw_text(&dc, &r.f_bold, "+ Add", add_r, rgba(165, 180, 252, 0.95 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
    g.hits.push(HitBox { r: add_r, act: StudioAct::AddFiles });

    // Dynamic File-Category Tool Grid with Elastic Sliding Selection Pill & Cursor Spotlight
    let tools = TransformTool::for_category(cat);
    let row_count = ((tools.len().min(9) + 2) / 3).max(1) as f32;
    let grid_y = strip_y + strip_h + 10.0;
    let gap = 9.0f32;
    let tile_w = (cw - gap * 2.0) / 3.0;
    let tile_h = if row_count <= 2.0 { 46.0f32 } else { 42.0f32 };

    if let Some((sel_idx, _)) = tools.iter().enumerate().find(|(_, t)| **t == g.opts.tool) {
        let col = (sel_idx % 3) as f32;
        let row = (sel_idx / 3) as f32;
        g.tool_hl_x.target = pad + col * (tile_w + gap);
        g.tool_hl_y.target = grid_y + row * (tile_h + gap);
        g.tool_hl_w.target = tile_w;
        g.tool_hl_h.target = tile_h;
    }

    for (idx, _) in tools.iter().enumerate().take(9) {
        let col = (idx % 3) as f32;
        let row = (idx / 3) as f32;
        let tr = rect(
            pad + col * (tile_w + gap),
            grid_y + row * (tile_h + gap),
            pad + col * (tile_w + gap) + tile_w,
            grid_y + row * (tile_h + gap) + tile_h,
        );
        let hov = hit(g.hover_pt, tr);
        g.tile_hover[idx].target = if hov { 1.0 } else { 0.0 };
        let hv = g.tile_hover[idx].value.clamp(0.0, 1.1);
        let bg = rgba(
            (18.0 + 12.0 * hv) as u8,
            (18.0 + 12.0 * hv) as u8,
            (20.0 + 16.0 * hv) as u8,
            fade,
        );
        fill_squircle(&dc, &r.d2d_factory, tr, 13.0, bg);
        if hv > 0.03 {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: rgba(255, 255, 255, 0.06 * hv * fade) },
                D2D1_GRADIENT_STOP { position: 1.0, color: rgba(255, 255, 255, 0.0) },
            ];
            if let Ok(col) = ID2D1RenderTarget::CreateGradientStopCollection(&dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: Vector2 { X: g.hover_pt.0, Y: g.hover_pt.1 },
                    gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 },
                    radiusX: tile_w * 0.65,
                    radiusY: tile_h * 0.9,
                };
                if let Ok(sp) = dc.CreateRadialGradientBrush(&props, None, &col) {
                    if let Ok(path) = create_squircle_rect_path(&r.d2d_factory, tr.left, tr.top, tr.right, tr.bottom, 13.0) {
                        dc.FillGeometry(&path, &sp, None);
                    }
                }
            }
        }
    }

    let hl_r = rect(
        g.tool_hl_x.value,
        g.tool_hl_y.value,
        g.tool_hl_x.value + g.tool_hl_w.value,
        g.tool_hl_y.value + g.tool_hl_h.value,
    );
    fill_squircle(&dc, &r.d2d_factory, hl_r, 13.0, rgba(99, 102, 241, 0.94 * fade));

    for (idx, &tool) in tools.iter().enumerate().take(9) {
        let col = (idx % 3) as f32;
        let row = (idx / 3) as f32;
        let tr = rect(
            pad + col * (tile_w + gap),
            grid_y + row * (tile_h + gap),
            pad + col * (tile_w + gap) + tile_w,
            grid_y + row * (tile_h + gap) + tile_h,
        );
        let active = g.opts.tool == tool;
        let fg = if active { rgba(255, 255, 255, fade) } else { rgba(228, 228, 236, 0.90 * fade) };
        draw_text(&dc, &r.f_bold, tool.label(), tr, fg, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: tr, act: StudioAct::SelectTool(tool) });
    }

    // Category-Aware Options + Format + Save To + Live Odometer Panel
    let opt_y = grid_y + row_count * (tile_h + gap) + 6.0;
    let opt_h = 116.0f32;
    fill_squircle(&dc, &r.d2d_factory, rect(pad, opt_y, w_dip - pad, opt_y + opt_h), 16.0, rgba(18, 18, 20, 1.0));

    let mut row_x = pad + 14.0;
    let row1_y = opt_y + 12.0;
    match g.opts.tool {
        TransformTool::Compress | TransformTool::StripMeta | TransformTool::PdfCompress | TransformTool::VideoCompress => {
            draw_text(&dc, &r.f_small, "Quality", rect(row_x, row1_y, row_x + 70.0, row1_y + 24.0), rgba(161, 161, 175, 0.9), DWRITE_TEXT_ALIGNMENT_LEADING);
            let m_r = rect(row_x + 72.0, row1_y, row_x + 102.0, row1_y + 24.0);
            let p_r = rect(row_x + 158.0, row1_y, row_x + 188.0, row1_y + 24.0);
            fill_squircle(&dc, &r.d2d_factory, m_r, 8.0, rgba(32, 32, 38, 1.0));
            fill_squircle(&dc, &r.d2d_factory, p_r, 8.0, rgba(32, 32, 38, 1.0));
            draw_text(&dc, &r.f_bold, "−", m_r, rgba(255, 255, 255, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_mono, &format!("{}%", g.opts.quality), rect(row_x + 104.0, row1_y, row_x + 156.0, row1_y + 24.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_bold, "+", p_r, rgba(255, 255, 255, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustQuality(-8) });
            g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustQuality(8) });
        }
        TransformTool::Resize => {
            draw_text(&dc, &r.f_small, "Scale (Aspect Lock)", rect(row_x, row1_y, row_x + 128.0, row1_y + 24.0), rgba(161, 161, 175, 0.9), DWRITE_TEXT_ALIGNMENT_LEADING);
            let m_r = rect(row_x + 132.0, row1_y, row_x + 162.0, row1_y + 24.0);
            let p_r = rect(row_x + 218.0, row1_y, row_x + 248.0, row1_y + 24.0);
            fill_squircle(&dc, &r.d2d_factory, m_r, 8.0, rgba(32, 32, 38, 1.0));
            fill_squircle(&dc, &r.d2d_factory, p_r, 8.0, rgba(32, 32, 38, 1.0));
            draw_text(&dc, &r.f_bold, "−", m_r, rgba(255, 255, 255, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_mono, &format!("{}%", g.opts.resize_pct), rect(row_x + 164.0, row1_y, row_x + 216.0, row1_y + 24.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_bold, "+", p_r, rgba(255, 255, 255, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustResizePct(-10) });
            g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustResizePct(10) });
        }
        TransformTool::Rotate => {
            for op in RotateOp::ALL {
                let b = rect(row_x, row1_y, row_x + 68.0, row1_y + 24.0);
                let act = g.opts.rotate_op == op;
                fill_squircle(&dc, &r.d2d_factory, b, 8.0, if act { rgba(99, 102, 241, 0.9) } else { rgba(30, 30, 34, 1.0) });
                draw_text(&dc, &r.f_small, op.label(), b, rgba(255, 255, 255, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER);
                g.hits.push(HitBox { r: b, act: StudioAct::SelectRotate(op) });
                row_x += 73.0;
            }
        }
        TransformTool::RemoveBg => {
            draw_text(&dc, &r.f_small, "BG Cut Tolerance", rect(row_x, row1_y, row_x + 116.0, row1_y + 24.0), rgba(161, 161, 175, 0.9), DWRITE_TEXT_ALIGNMENT_LEADING);
            let m_r = rect(row_x + 120.0, row1_y, row_x + 150.0, row1_y + 24.0);
            let p_r = rect(row_x + 206.0, row1_y, row_x + 236.0, row1_y + 24.0);
            fill_squircle(&dc, &r.d2d_factory, m_r, 8.0, rgba(32, 32, 38, 1.0));
            fill_squircle(&dc, &r.d2d_factory, p_r, 8.0, rgba(32, 32, 38, 1.0));
            draw_text(&dc, &r.f_bold, "−", m_r, rgba(255, 255, 255, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_mono, &format!("{}", g.opts.bg_tolerance), rect(row_x + 152.0, row1_y, row_x + 204.0, row1_y + 24.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_bold, "+", p_r, rgba(255, 255, 255, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustBgTolerance(-6) });
            g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustBgTolerance(6) });
        }
        TransformTool::Rename => {
            let b = rect(row_x, row1_y, row_x + 180.0, row1_y + 24.0);
            fill_squircle(&dc, &r.d2d_factory, b, 8.0, rgba(30, 30, 36, 1.0));
            draw_text(&dc, &r.f_small, &format!("Prefix: '{}'", g.opts.rename_prefix), b, rgba(240, 240, 248, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: b, act: StudioAct::CycleRenamePrefix });
        }
        TransformTool::PdfSplit => {
            let b = rect(row_x, row1_y, row_x + 188.0, row1_y + 24.0);
            fill_squircle(&dc, &r.d2d_factory, b, 8.0, rgba(30, 30, 36, 1.0));
            draw_text(&dc, &r.f_small, &format!("Page Range: {}", g.opts.page_range), b, rgba(240, 240, 248, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: b, act: StudioAct::CyclePageRange });
        }
        TransformTool::PdfRotate => {
            let b = rect(row_x, row1_y, row_x + 168.0, row1_y + 24.0);
            fill_squircle(&dc, &r.d2d_factory, b, 8.0, rgba(30, 30, 36, 1.0));
            draw_text(&dc, &r.f_small, &format!("Rotate: {}° CW", g.opts.pdf_rotate_deg), b, rgba(240, 240, 248, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: b, act: StudioAct::CyclePdfRotateDeg });
        }
        TransformTool::PdfToImages => {
            let b = rect(row_x, row1_y, row_x + 178.0, row1_y + 24.0);
            fill_squircle(&dc, &r.d2d_factory, b, 8.0, rgba(30, 30, 36, 1.0));
            draw_text(&dc, &r.f_small, &format!("Page Output: {}", g.opts.pdf_img_format.label()), b, rgba(240, 240, 248, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: b, act: StudioAct::TogglePdfImgFormat });
        }
        TransformTool::VideoTrim | TransformTool::AudioTrim => {
            draw_text(&dc, &r.f_small, "Trim Window", rect(row_x, row1_y, row_x + 88.0, row1_y + 24.0), rgba(161, 161, 175, 0.9), DWRITE_TEXT_ALIGNMENT_LEADING);
            let s_m = rect(row_x + 92.0, row1_y, row_x + 116.0, row1_y + 24.0);
            let s_p = rect(row_x + 158.0, row1_y, row_x + 182.0, row1_y + 24.0);
            let e_m = rect(row_x + 206.0, row1_y, row_x + 230.0, row1_y + 24.0);
            let e_p = rect(row_x + 276.0, row1_y, row_x + 300.0, row1_y + 24.0);
            for &rbox in &[s_m, s_p, e_m, e_p] {
                fill_squircle(&dc, &r.d2d_factory, rbox, 7.0, rgba(32, 32, 38, 1.0));
            }
            draw_text(&dc, &r.f_bold, "−", s_m, rgba(255, 255, 255, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_mono, &format!("{}s", g.opts.trim_start_sec), rect(row_x + 118.0, row1_y, row_x + 156.0, row1_y + 24.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_bold, "+", s_p, rgba(255, 255, 255, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_bold, "−", e_m, rgba(255, 255, 255, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_mono, &format!("{}s", g.opts.trim_end_sec), rect(row_x + 232.0, row1_y, row_x + 274.0, row1_y + 24.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_bold, "+", e_p, rgba(255, 255, 255, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: s_m, act: StudioAct::AdjustTrimStart(-5) });
            g.hits.push(HitBox { r: s_p, act: StudioAct::AdjustTrimStart(5) });
            g.hits.push(HitBox { r: e_m, act: StudioAct::AdjustTrimEnd(-5) });
            g.hits.push(HitBox { r: e_p, act: StudioAct::AdjustTrimEnd(5) });
        }
        _ => {
            draw_text(&dc, &r.f_small, "Pure local processing · private & zero cloud upload", rect(row_x, row1_y, w_dip - pad - 14.0, row1_y + 24.0), rgba(145, 150, 165, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING);
        }
    }

    // Row 2 inside options: Category-Specific Format / Resolution / Bitrate Chips
    let row2_y = opt_y + 44.0;
    match cat {
        FileCategory::Image => {
            draw_text(&dc, &r.f_small, "Format", rect(pad + 14.0, row2_y, pad + 68.0, row2_y + 24.0), rgba(161, 161, 175, 0.9), DWRITE_TEXT_ALIGNMENT_LEADING);
            let mut fx2 = pad + 72.0;
            for fmt in ConvertFormat::ALL {
                let fr = rect(fx2, row2_y, fx2 + 52.0, row2_y + 24.0);
                let active = g.opts.format == fmt;
                fill_squircle(&dc, &r.d2d_factory, fr, 8.0, if active { rgba(99, 102, 241, 0.88) } else { rgba(30, 30, 35, 1.0) });
                draw_text(&dc, &r.f_small, fmt.label(), fr, rgba(255, 255, 255, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER);
                g.hits.push(HitBox { r: fr, act: StudioAct::SelectFormat(fmt) });
                fx2 += 57.0;
            }
        }
        FileCategory::Video => {
            let v_r = rect(pad + 14.0, row2_y, pad + 144.0, row2_y + 24.0);
            let res_r = rect(pad + 154.0, row2_y, pad + 278.0, row2_y + 24.0);
            let af_r = rect(pad + 288.0, row2_y, pad + 412.0, row2_y + 24.0);
            fill_squircle(&dc, &r.d2d_factory, v_r, 8.0, rgba(30, 30, 36, 1.0));
            fill_squircle(&dc, &r.d2d_factory, res_r, 8.0, rgba(30, 30, 36, 1.0));
            fill_squircle(&dc, &r.d2d_factory, af_r, 8.0, rgba(30, 30, 36, 1.0));
            draw_text(&dc, &r.f_small, &format!("Video: {}", g.opts.video_format.label()), v_r, rgba(240, 240, 248, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_small, &format!("Res: {}", g.opts.video_res.label()), res_r, rgba(240, 240, 248, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_small, &format!("Audio: {}", g.opts.audio_format.label()), af_r, rgba(240, 240, 248, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: v_r, act: StudioAct::ToggleVideoFormat });
            g.hits.push(HitBox { r: res_r, act: StudioAct::CycleVideoRes });
            g.hits.push(HitBox { r: af_r, act: StudioAct::ToggleAudioFormat });
        }
        FileCategory::Audio => {
            let af_r = rect(pad + 14.0, row2_y, pad + 156.0, row2_y + 24.0);
            let br_r = rect(pad + 166.0, row2_y, pad + 318.0, row2_y + 24.0);
            fill_squircle(&dc, &r.d2d_factory, af_r, 8.0, rgba(30, 30, 36, 1.0));
            fill_squircle(&dc, &r.d2d_factory, br_r, 8.0, rgba(30, 30, 36, 1.0));
            draw_text(&dc, &r.f_small, &format!("Format: {}", g.opts.audio_format.label()), af_r, rgba(240, 240, 248, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text(&dc, &r.f_small, &format!("Bitrate: {} kbps", g.opts.audio_bitrate_kbps), br_r, rgba(240, 240, 248, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: af_r, act: StudioAct::ToggleAudioFormat });
            g.hits.push(HitBox { r: br_r, act: StudioAct::CycleAudioBitrate });
        }
        FileCategory::Pdf => {
            draw_text(&dc, &r.f_small, "Powered by native Windows.Data.Pdf + WIC engine", rect(pad + 14.0, row2_y, w_dip - pad - 14.0, row2_y + 24.0), rgba(148, 163, 184, 0.88), DWRITE_TEXT_ALIGNMENT_LEADING);
        }
        FileCategory::Archive | FileCategory::General => {
            draw_text(&dc, &r.f_small, "Instant archive, rename, Shelf drop & Phone transfer", rect(pad + 14.0, row2_y, w_dip - pad - 14.0, row2_y + 24.0), rgba(148, 163, 184, 0.88), DWRITE_TEXT_ALIGNMENT_LEADING);
        }
    }

    // Row 3 inside options: Save to + Per-Digit Rolling Odometer Live Size Estimator
    let row3_y = opt_y + 80.0;
    let save_r = rect(pad + 14.0, row3_y, pad + 214.0, row3_y + 24.0);
    fill_squircle(&dc, &r.d2d_factory, save_r, 8.0, rgba(30, 30, 36, 1.0));
    draw_text(&dc, &r.f_small, &format!("Save to: {}", g.opts.save_target.label()), save_r, rgba(226, 232, 240, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER);
    g.hits.push(HitBox { r: save_r, act: StudioAct::CycleSaveTarget });

    let (orig_b, est_b) = estimate_output_size(&g.files, &g.opts);
    let est_str = if orig_b == 0 {
        "Size estimate ready on file drop".into()
    } else if est_b < orig_b {
        let pct = ((1.0 - est_b as f64 / orig_b as f64) * 100.0).round() as u32;
        format!("{} → {}   {}% smaller", format_human_size(orig_b), format_human_size(est_b), pct)
    } else {
        format!("{} → {}", format_human_size(orig_b), format_human_size(est_b))
    };
    draw_odometer_text(
        &dc,
        &r.f_bold,
        &est_str,
        w_dip - pad - 14.0,
        row3_y,
        row3_y + 24.0,
        rgba(110, 231, 183, 0.96),
        &mut g.odo_digits,
        &mut g.last_odo_text,
    );

    // Presets Row (width-clamped so presets never collide with '+ Save preset')
    let pre_y = opt_y + opt_h + 8.0;
    let mut px = pad;
    let pre_limit_x = w_dip - pad - 118.0;
    for (idx, pr) in g.presets.iter().enumerate().take(4) {
        let pw = (pr.name.len() as f32 * 7.2 + 24.0).clamp(74.0, 124.0);
        if px + pw > pre_limit_x {
            break;
        }
        let br = rect(px, pre_y, px + pw, pre_y + 26.0);
        fill_squircle(&dc, &r.d2d_factory, br, 9.0, rgba(24, 24, 28, fade));
        draw_text(&dc, &r.f_small, &pr.name, br, rgba(226, 232, 240, 0.92 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: br, act: StudioAct::ApplyPreset(idx) });
        px += pw + 7.0;
    }
    let save_pr_r = rect(w_dip - pad - 110.0, pre_y, w_dip - pad, pre_y + 26.0);
    fill_squircle(&dc, &r.d2d_factory, save_pr_r, 9.0, rgba(28, 28, 34, fade));
    draw_text(&dc, &r.f_small, "+ Save preset", save_pr_r, rgba(165, 180, 252, 0.95 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
    g.hits.push(HitBox { r: save_pr_r, act: StudioAct::SaveNewPreset });

    // Prominent Animated OLED Status / Progress Capsule + 1-Click Portable FFmpeg Installer
    let run_y = (h_dip - 54.0).max(pre_y + 72.0);
    let cap_r = rect(pad, run_y - 40.0, w_dip - pad, run_y - 8.0);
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
    fill_squircle(&dc, &r.d2d_factory, cap_r, 11.0, cap_bg);
    let mut cap_text_left = cap_r.left + 12.0;
    if g.busy || g.ffmpeg_installing {
        let ring_x = cap_r.left + 18.0;
        let ring_y = (cap_r.top + cap_r.bottom) * 0.5;
        draw_progress_ring(&dc, &r.d2d_factory, ring_x, ring_y, 7.5, g.progress_anim.value.clamp(0.05, 1.0), rgba(129, 140, 248, 0.98 * fade));
        cap_text_left += 20.0;
    }
    let cap_text_right = if g.needs_ffmpeg_cta && !g.busy && !g.ffmpeg_installing {
        let ff_r = rect(cap_r.right - 122.0, cap_r.top + 4.0, cap_r.right - 4.0, cap_r.bottom - 4.0);
        let ff_hov = hit(g.hover_pt, ff_r);
        fill_squircle(&dc, &r.d2d_factory, ff_r, 8.0, rgba(56, 189, 248, if ff_hov { 0.98 } else { 0.86 } * fade));
        draw_text(&dc, &r.f_bold, "Install FFmpeg", ff_r, rgba(6, 10, 16, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: ff_r, act: StudioAct::InstallFfmpeg });
        ff_r.left - 8.0
    } else {
        cap_r.right - 12.0
    };
    draw_text(&dc, &r.f_small, &g.status_msg, rect(cap_text_left, cap_r.top, cap_text_right, cap_r.bottom), cap_fg, DWRITE_TEXT_ALIGNMENT_LEADING);

    // Primary Footer: Run <Tool> + Quick Send Phone
    let send_w = 114.0f32;
    let btn_r = rect(pad, run_y, (w_dip - pad - send_w - 8.0).max(pad + 180.0), run_y + 40.0);
    let send_r = rect(btn_r.right + 8.0, run_y, w_dip - pad, run_y + 40.0);
    let btn_hov = hit(g.hover_pt, btn_r);
    fill_squircle(
        &dc,
        &r.d2d_factory,
        btn_r,
        14.0,
        if g.busy || g.ffmpeg_installing {
            rgba(48, 52, 92, fade)
        } else if btn_hov {
            rgba(110, 114, 248, fade)
        } else {
            rgba(99, 102, 241, fade)
        },
    );
    if (g.busy || g.ffmpeg_installing) && g.progress_anim.value > 0.01 {
        let pval = g.progress_anim.value.clamp(0.04, 1.0);
        let prog_r = rect(btn_r.left, btn_r.top, btn_r.left + (btn_r.right - btn_r.left) * pval, btn_r.bottom);
        fill_squircle(&dc, &r.d2d_factory, prog_r, 14.0, rgba(129, 140, 248, 0.65 * fade));
        draw_progress_ring(&dc, &r.d2d_factory, btn_r.right - 24.0, (btn_r.top + btn_r.bottom) * 0.5, 8.5, pval, rgba(255, 255, 255, 0.95 * fade));
    }
    let btn_lbl = if g.ffmpeg_installing {
        format!("Installing FFmpeg... {:.0}%", g.progress * 100.0)
    } else if g.busy {
        format!("Processing... {:.0}%", g.progress * 100.0)
    } else {
        format!("Run {}", g.opts.tool.label())
    };
    draw_text(&dc, &r.f_bold, &btn_lbl, btn_r, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
    g.hits.push(HitBox { r: btn_r, act: StudioAct::RunJob });

    let send_hov = hit(g.hover_pt, send_r);
    fill_squircle(
        &dc,
        &r.d2d_factory,
        send_r,
        14.0,
        if send_hov { rgba(22, 62, 48, fade) } else { rgba(16, 44, 34, fade) },
    );
    draw_text(&dc, &r.f_bold, "Send Phone", send_r, rgba(110, 231, 183, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_CENTER);
    g.hits.push(HitBox { r: send_r, act: StudioAct::RunSendPhone });

    dc.SetTransform(&Matrix3x2::identity());
    let _ = dc.EndDraw(None, None);
    let _ = r.swap_chain.Present(1, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0));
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
                pixelFormat: windows::Win32::Graphics::Direct2D::Common::D2D1_PIXEL_FORMAT {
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

            Ok(Self {
                _d3d: d3d,
                swap_chain,
                d2d_factory,
                dc,
                _target_bmp: Some(target_bmp),
                _dwrite: dwrite.clone(),
                f_h1: mk("Segoe UI", DWRITE_FONT_WEIGHT_BOLD, 17.5)?,
                f_bold: mk("Segoe UI", DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.2)?,
                _f_body: mk("Segoe UI", DWRITE_FONT_WEIGHT_REGULAR, 12.5)?,
                f_small: mk("Segoe UI", DWRITE_FONT_WEIGHT_MEDIUM, 11.2)?,
                f_mono: mk("Consolas", DWRITE_FONT_WEIGHT_REGULAR, 11.5)?,
                thumbs: HashMap::new(),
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

unsafe fn load_or_cache_preview(
    dc: &ID2D1DeviceContext,
    thumbs: &mut HashMap<PathBuf, Option<ID2D1Bitmap>>,
    p: &PathBuf,
) -> Option<ID2D1Bitmap> {
    if let Some(cached) = thumbs.get(p) {
        return cached.clone();
    }
    let ext_up = p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    let rt: &ID2D1RenderTarget = dc;
    let decoded = if is_image_extension(&ext_up) {
        decode_scaled_thumbnail_file(rt, p, 96)
    } else if let Some((w, h, bgra)) = decode_any_preview_thumbnail_bgra(p, 96) {
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        ID2D1RenderTarget::CreateBitmap(
            rt,
            D2D_SIZE_U { width: w, height: h },
            Some(bgra.as_ptr() as *const _),
            w * 4,
            &props,
        )
        .ok()
    } else {
        None
    };
    thumbs.insert(p.clone(), decoded.clone());
    decoded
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

unsafe fn fill_squircle(dc: &ID2D1DeviceContext, fac: &ID2D1Factory1, r: D2D_RECT_F, radius: f32, col: D2D1_COLOR_F) {
    if let Ok(br) = dc.CreateSolidColorBrush(&col, None) {
        if let Ok(path) = create_squircle_rect_path(fac, r.left, r.top, r.right, r.bottom, radius) {
            dc.FillGeometry(&path, &br, None);
        } else {
            dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &br);
        }
    }
}

unsafe fn draw_text(dc: &ID2D1DeviceContext, fmt: &IDWriteTextFormat, txt: &str, r: D2D_RECT_F, col: D2D1_COLOR_F, align: DWRITE_TEXT_ALIGNMENT) {
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    if let Ok(br) = dc.CreateSolidColorBrush(&col, None) {
        let tw: Vec<u16> = txt.encode_utf16().collect();
        dc.DrawText(&tw, fmt, &r, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
    }
}
