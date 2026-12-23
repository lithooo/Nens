//! Detachable Floating Desktop Widgets (`Nens` Windows)
//! Spawns lightweight frameless pure-OLED DirectComposition/Direct2D squircle windows
//! (`WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP`) for any widget detached onto the desktop.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::{Interface, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory1,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTypography,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromWindow,
    HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW,
    GetWindowRect, KillTimer, LoadCursorW, PostMessageW, RegisterClassW, SetCursor, SetTimer,
    SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW,
    GWLP_USERDATA, HTCLIENT, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_SIZEALL,
    MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_SHOWNA,
    WINDOW_DISPLAY_AFFINITY, WM_CAPTURECHANGED, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_EXITSIZEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_PAINT,
    WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_numerics::Matrix3x2;

use crate::app::{get_tick_ms, AppState, UiAction};
use crate::config::{WidgetId, WidgetSlotConfig, WidgetSpan};
use crate::logger;
use crate::render::geometry::{rgba, rgba_f};
use crate::render::ui::widgets_page::{
    draw_dock_in_glyph, draw_pin_tiny_glyph, draw_widget_card_core, FloatingWidgetHit,
    WidgetCardSnapshot, WidgetFonts,
};
use crate::render::ui::{fill_rounded, stroke_rounded};
use crate::util::spring::SymmetricWindowAnim;

pub const WM_APP_FLOATING_WIDGET_EVENT: u32 = 0x8000 + 73;
pub const WM_APP_WIDGET_DRAG_HOVER: u32 = 0x8000 + 90;
pub const WM_APP_WIDGET_DRAG_LEAVE: u32 = 0x8000 + 91;
pub const WM_APP_WIDGET_DRAG_DROP: u32 = 0x8000 + 92;

const FLOAT_HEADER_H: f32 = 22.0;
const TIMER_FLOAT_REFRESH: usize = 9201;
const TIMER_FLOAT_ANIM: usize = 9202;
const WM_MOUSELEAVE_VAL: u32 = 0x02A3;
const WDA_NONE_VAL: WINDOW_DISPLAY_AFFINITY = WINDOW_DISPLAY_AFFINITY(0);
const WDA_EXCLUDE_VAL: WINDOW_DISPLAY_AFFINITY = WINDOW_DISPLAY_AFFINITY(0x0000_0011);

/// Sensible per-widget logical dimensions `(w, h)` including the dedicated `22px` top chrome strip.
#[must_use]
pub const fn floating_widget_dimensions(id: WidgetId) -> (f32, f32) {
    match id {
        WidgetId::Clock => (224.0, 122.0),
        WidgetId::Weather => (248.0, 128.0),
        WidgetId::SystemVitals => (268.0, 136.0),
        WidgetId::QuickActions => (264.0, 138.0),
        WidgetId::PowerPerformance => (266.0, 132.0),
        WidgetId::ConnectedDevicesBattery => (252.0, 134.0),
        WidgetId::CodingAgentsDevStatus => (264.0, 136.0),
        WidgetId::QuickNotesScratchpad => (256.0, 138.0),
        WidgetId::LiveTicker => (270.0, 118.0),
    }
}

/// Logical dimensions `(w, h)` for a floating desktop widget matching its `WidgetSpan`.
#[must_use]
pub fn floating_widget_dimensions_for_span(id: WidgetId, span: WidgetSpan) -> (f32, f32) {
    let (base_w, base_h) = floating_widget_dimensions(id);
    let w = match span.cols() {
        1 => base_w.min(238.0),
        2 => base_w.max(304.0),
        _ => base_w.max(418.0),
    };
    let h = match span.rows() {
        1 => base_h.min(138.0),
        2 => 224.0,
        _ => 300.0,
    };
    (w, h)
}

fn rects_overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32), pad: i32) -> bool {
    a.0 < b.2 + pad && a.2 + pad > b.0 && a.1 < b.3 + pad && a.3 + pad > b.1
}

/// Strictly clamps a floating window origin `(x, y)` inside `work_rect = (wl, wt, wr, wb)`
/// so windows never spawn off-screen even on negative-X secondary monitors.
#[must_use]
pub fn clamp_float_origin_to_work_area(
    work_rect: (i32, i32, i32, i32),
    x: i32,
    y: i32,
    win_w: i32,
    win_h: i32,
) -> (i32, i32) {
    let (wl, wt, wr, wb) = work_rect;
    let min_x = wl + 8;
    let max_x = (wr - win_w - 8).max(min_x);
    let min_y = wt + 8;
    let max_y = (wb - win_h - 8).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

/// Computes a non-overlapping `(x, y)` origin inside `work_rect = (wl, wt, wr, wb)` given
/// existing floating widget rectangles `existing_rects`. Scans structured work-area columns
/// from the top-right downward before falling back to a clamped diagonal stagger.
#[must_use]
pub fn compute_non_overlapping_float_origin(
    work_rect: (i32, i32, i32, i32),
    existing_rects: &[(i32, i32, i32, i32)],
    win_w: i32,
    win_h: i32,
) -> (i32, i32) {
    let (wl, wt, wr, wb) = work_rect;
    let margin = 18;
    let gap = 14;
    let min_x = wl + 12;
    let max_x = (wr - win_w - 12).max(min_x);
    let min_y = wt + 56;
    let max_y = (wb - win_h - 12).max(min_y);

    let step_x = (win_w + gap).max(160);
    let step_y = (win_h + gap).max(96);

    let mut col_idx = 0;
    loop {
        let cand_x = wr - win_w - margin - col_idx * step_x;
        if cand_x < wl + 12 && col_idx > 0 {
            break;
        }
        let x = cand_x.clamp(min_x, max_x);
        let mut y = min_y;
        while y <= max_y {
            let cand_rect = (x, y, x + win_w, y + win_h);
            if !existing_rects.iter().any(|&r| rects_overlap(cand_rect, r, 8)) {
                return (x, y);
            }
            y += step_y;
        }
        col_idx += 1;
        if col_idx >= 8 {
            break;
        }
    }

    let n = existing_rects.len() as i32;
    let sx = (wr - win_w - margin - (n % 4) * 32).clamp(min_x, max_x);
    let sy = (min_y + (n % 5) * 32).clamp(min_y, max_y);
    (sx, sy)
}

/// Resolves a guaranteed-visible `(x, y)` spawn origin across single or multi-monitor setups
/// (including negative-X secondary monitors), checking saved positions against all visible
/// monitor `rcWork` areas and clamping inside the target monitor's `rcWork`.
#[must_use]
pub fn resolve_float_spawn_origin(
    saved_pos: Option<(i32, i32)>,
    all_work_rects: &[(i32, i32, i32, i32)],
    preferred_work: (i32, i32, i32, i32),
    existing_rects: &[(i32, i32, i32, i32)],
    win_w: i32,
    win_h: i32,
) -> (i32, i32) {
    if let Some((sx, sy)) = saved_pos {
        let cx = sx + win_w / 2;
        let cy = sy + win_h / 2;
        let matching_work = all_work_rects
            .iter()
            .copied()
            .find(|&(wl, wt, wr, wb)| cx >= wl && cx <= wr && cy >= wt && cy <= wb);
        if let Some(work) = matching_work {
            let (clamped_x, clamped_y) = clamp_float_origin_to_work_area(work, sx, sy, win_w, win_h);
            let cand = (clamped_x, clamped_y, clamped_x + win_w, clamped_y + win_h);
            if !existing_rects.iter().any(|&r| rects_overlap(cand, r, 4)) {
                return (clamped_x, clamped_y);
            }
            return compute_non_overlapping_float_origin(work, existing_rects, win_w, win_h);
        }
    }
    compute_non_overlapping_float_origin(preferred_work, existing_rects, win_w, win_h)
}

/// Returns `true` when the dragged floating widget (or cursor) enters the top-edge
/// Notch Dock Zone on `mon_rect = (ml, mt, mr, mb)`, even when the Notch is hidden/closed.
#[must_use]
pub fn is_in_notch_dock_zone(
    mon_rect: (i32, i32, i32, i32),
    dpi: f32,
    cursor_pt: (i32, i32),
    widget_rect: (i32, i32, i32, i32),
) -> bool {
    let (ml, mt, mr, _mb) = mon_rect;
    let d = dpi.clamp(1.0, 3.5);
    let center_x = (ml + mr) / 2;
    let half_zone_w = (220.0 * d).round() as i32;
    let zone_l = center_x - half_zone_w;
    let zone_r = center_x + half_zone_w;
    let zone_b = mt + (84.0 * d).round() as i32;

    let cursor_in = cursor_pt.0 >= zone_l
        && cursor_pt.0 <= zone_r
        && cursor_pt.1 >= mt - 12
        && cursor_pt.1 <= zone_b;
    let w_cx = (widget_rect.0 + widget_rect.2) / 2;
    let widget_top_in = w_cx >= zone_l
        && w_cx <= zone_r
        && widget_rect.1 <= mt + (42.0 * d).round() as i32
        && widget_rect.3 >= mt;
    cursor_in || widget_top_in
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NotchDockTargetInfo {
    pub notch_expanded: bool,
    pub dock_on_notch_body: bool,
    pub notch_body_screen_rect: Option<(i32, i32, i32, i32)>,
}

/// Flexible dock zone resolver: always supports the top "Drop to Dock" strip, and when
/// `dock_on_notch_body == true` and the Notch is expanded, also docks on touching the open Notch body.
#[must_use]
pub fn is_in_flexible_notch_dock_zone(
    mon_rect: (i32, i32, i32, i32),
    dpi: f32,
    cursor_pt: (i32, i32),
    widget_rect: (i32, i32, i32, i32),
    target: NotchDockTargetInfo,
) -> bool {
    if is_in_notch_dock_zone(mon_rect, dpi, cursor_pt, widget_rect) {
        return true;
    }
    if target.dock_on_notch_body && target.notch_expanded {
        if let Some((nl, nt, nr, nb)) = target.notch_body_screen_rect {
            let cursor_in_body = cursor_pt.0 >= nl - 12
                && cursor_pt.0 <= nr + 12
                && cursor_pt.1 >= nt - 8
                && cursor_pt.1 <= nb + 12;
            let w_cx = (widget_rect.0 + widget_rect.2) / 2;
            let w_cy = (widget_rect.1 + widget_rect.3) / 2;
            let center_in_body = w_cx >= nl && w_cx <= nr && w_cy >= nt && w_cy <= nb;
            return cursor_in_body || center_in_body;
        }
    }
    false
}

/// Updates the shared Notch body dock target metadata read during floating widget drags.
pub fn update_notch_dock_target(info: NotchDockTargetInfo) {
    if let Ok(mut g) = mgr().lock() {
        g.notch_dock_target = info;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatDragEndAction {
    DockToNotch,
    SavePosition,
    IgnoreClick,
}

/// Pure state-machine decision when a floating widget mouse drag ends.
#[must_use]
pub fn resolve_float_drag_end(
    drag_moved: bool,
    was_dock_hover: bool,
    in_dock_zone_now: bool,
) -> FloatDragEndAction {
    if !drag_moved {
        FloatDragEndAction::IgnoreClick
    } else if was_dock_hover || in_dock_zone_now {
        FloatDragEndAction::DockToNotch
    } else {
        FloatDragEndAction::SavePosition
    }
}

#[derive(Debug, Clone)]
pub enum FloatingWidgetEvent {
    Action(UiAction),
    Moved(WidgetId, i32, i32),
}

struct WidgetTextStyles {
    meta: IDWriteTextFormat,
    label: IDWriteTextFormat,
    bold: IDWriteTextFormat,
    title: IDWriteTextFormat,
    hero: IDWriteTextFormat,
}

struct FloatingRenderer {
    _d3d: ID3D11Device,
    dcomp: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    swap_chain: IDXGISwapChain1,
    dc: ID2D1DeviceContext,
    dwrite: IDWriteFactory,
    tnum_typography: Option<IDWriteTypography>,
    styles: WidgetTextStyles,
    px_w: u32,
    px_h: u32,
}

impl Drop for FloatingRenderer {
    fn drop(&mut self) {
        unsafe {
            crate::render::ui::clear_brush_pool_for_dc(&self.dc);
        }
    }
}

struct FloatingHost {
    hwnd: usize,
    owner_hwnd: usize,
    span: WidgetSpan,
    always_on_top: bool,
    exclude_from_capture: bool,
    dpi_scale: f32,
    hovered: bool,
    drag: Option<(i32, i32, i32, i32, bool)>,
    dock_zone_hover: bool,
    docking_out: bool,
    ultra_mode: bool,
    anim: SymmetricWindowAnim,
    hits: Vec<FloatingWidgetHit>,
    timer_active: bool,
    anim_timer_active: bool,
}

thread_local! {
    static FLOAT_RENDERERS: RefCell<HashMap<WidgetId, FloatingRenderer>> = RefCell::new(HashMap::new());
}

struct FloatingManager {
    snapshot: Option<WidgetCardSnapshot>,
    hosts: HashMap<WidgetId, FloatingHost>,
    events: VecDeque<FloatingWidgetEvent>,
    class_registered: bool,
    notch_dock_target: NotchDockTargetInfo,
}

static FLOAT_MGR: OnceLock<Arc<Mutex<FloatingManager>>> = OnceLock::new();

fn mgr() -> &'static Arc<Mutex<FloatingManager>> {
    FLOAT_MGR.get_or_init(|| {
        Arc::new(Mutex::new(FloatingManager {
            snapshot: None,
            hosts: HashMap::new(),
            events: VecDeque::new(),
            class_registered: false,
            notch_dock_target: NotchDockTargetInfo::default(),
        }))
    })
}

fn push_event_and_notify(owner_raw: usize, ev: FloatingWidgetEvent) {
    if let Ok(mut g) = mgr().lock() {
        g.events.push_back(ev);
    }
    if owner_raw != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(owner_raw as _)),
                WM_APP_FLOATING_WIDGET_EVENT,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

pub fn take_floating_widget_events() -> Vec<FloatingWidgetEvent> {
    let Ok(mut g) = mgr().lock() else {
        return Vec::new();
    };
    g.events.drain(..).collect()
}

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn make_text_fmt(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
) -> Option<IDWriteTextFormat> {
    let family = wide_z("Segoe UI Variable Text");
    let locale = wide_z("en-US");
    let fmt = dwrite
        .CreateTextFormat(
            PCWSTR(family.as_ptr()),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            PCWSTR(locale.as_ptr()),
        )
        .ok()?;
    if let Ok(ellipsis) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
        let trim = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let _ = fmt.SetTrimming(&trim, &ellipsis);
    }
    Some(fmt)
}

unsafe fn create_renderer(hwnd: HWND, px_w: u32, px_h: u32) -> Option<FloatingRenderer> {
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_0,
    ];
    let mut d3d = None;
    let ok_hw = D3D11CreateDevice(
        None,
        D3D_DRIVER_TYPE_HARDWARE,
        Default::default(),
        flags,
        Some(&levels),
        D3D11_SDK_VERSION,
        Some(&mut d3d),
        None,
        None,
    )
    .is_ok();
    if !ok_hw {
        let _ = D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            Default::default(),
            flags,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut d3d),
            None,
            None,
        );
    }
    let d3d = d3d?;
    let dxgi_dev: IDXGIDevice = d3d.cast().ok()?;
    let adapter = dxgi_dev.GetAdapter().ok()?;
    let factory2: IDXGIFactory2 = adapter.GetParent().ok()?;
    let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_dev).ok()?;

    let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: px_w.max(16),
        Height: px_h.max(16),
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        ..Default::default()
    };
    let swap_chain = factory2
        .CreateSwapChainForComposition(&d3d, &sc_desc, None)
        .ok()?;
    let target = dcomp.CreateTargetForHwnd(hwnd, true).ok()?;
    let visual = dcomp.CreateVisual().ok()?;
    visual.SetContent(&swap_chain).ok()?;
    target.SetRoot(&visual).ok()?;
    dcomp.Commit().ok()?;

    let d2d_factory: ID2D1Factory1 = D2D1CreateFactory(
        D2D1_FACTORY_TYPE_SINGLE_THREADED,
        Some(&D2D1_FACTORY_OPTIONS::default()),
    )
    .ok()?;
    let d2d_dev = d2d_factory.CreateDevice(&dxgi_dev).ok()?;
    let dc = d2d_dev
        .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
        .ok()?;
    bind_swap_chain_target(&dc, &swap_chain)?;

    let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
    let tnum_typography = dwrite.CreateTypography().ok().and_then(|typo| {
        let feat = DWRITE_FONT_FEATURE {
            nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
            parameter: 1,
        };
        if typo.AddFontFeature(feat).is_ok() {
            Some(typo)
        } else {
            None
        }
    });
    let styles = WidgetTextStyles {
        meta: make_text_fmt(&dwrite, 10.6, DWRITE_FONT_WEIGHT_MEDIUM)?,
        label: make_text_fmt(&dwrite, 12.0, DWRITE_FONT_WEIGHT_REGULAR)?,
        bold: make_text_fmt(&dwrite, 12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
        title: make_text_fmt(&dwrite, 14.5, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
        hero: make_text_fmt(&dwrite, 22.0, DWRITE_FONT_WEIGHT_BOLD)?,
    };

    Some(FloatingRenderer {
        _d3d: d3d,
        dcomp,
        _dcomp_target: target,
        _dcomp_visual: visual,
        swap_chain,
        dc,
        dwrite,
        tnum_typography,
        styles,
        px_w: px_w.max(16),
        px_h: px_h.max(16),
    })
}

unsafe fn bind_swap_chain_target(
    dc: &ID2D1DeviceContext,
    swap_chain: &IDXGISwapChain1,
) -> Option<()> {
    let surf: IDXGISurface = swap_chain.GetBuffer(0).ok()?;
    let bp = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: windows::Win32::Graphics::Direct2D::Common::D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        ..Default::default()
    };
    let bmp: ID2D1Bitmap1 = dc.CreateBitmapFromDxgiSurface(&surf, Some(&bp)).ok()?;
    dc.SetTarget(&bmp);
    Some(())
}

unsafe extern "system" fn enum_work_rects_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<(i32, i32, i32, i32)>);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        let r = mi.rcWork;
        list.push((r.left, r.top, r.right, r.bottom));
    }
    BOOL(1)
}

unsafe fn enumerate_all_work_areas() -> Vec<(i32, i32, i32, i32)> {
    let mut out: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(4);
    let _ = EnumDisplayMonitors(
        None,
        None,
        Some(enum_work_rects_cb),
        LPARAM(&mut out as *mut Vec<(i32, i32, i32, i32)> as isize),
    );
    if out.is_empty() {
        out.push((0, 0, 1920, 1040));
    }
    out
}

unsafe fn preferred_work_area(owner_hwnd: HWND) -> (i32, i32, i32, i32) {
    let hmon = if !owner_hwnd.is_invalid() {
        MonitorFromWindow(owner_hwnd, MONITOR_DEFAULTTONEAREST)
    } else {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
    };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        let r = mi.rcWork;
        (r.left, r.top, r.right, r.bottom)
    } else {
        (0, 0, 1920, 1040)
    }
}

unsafe fn monitor_bounds_at_point(pt: POINT) -> (i32, i32, i32, i32) {
    let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        let r = mi.rcMonitor;
        (r.left, r.top, r.right, r.bottom)
    } else {
        (0, 0, 1920, 1080)
    }
}

unsafe fn ensure_class_registered() {
    let need = mgr().lock().map(|g| !g.class_registered).unwrap_or(false);
    if !need {
        return;
    }
    let class_name = wide_z("NensFloatingWidgetWnd");
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(float_wnd_proc),
        hInstance: hinst.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
    };
    let _ = RegisterClassW(&wc);
    if let Ok(mut g) = mgr().lock() {
        g.class_registered = true;
    }
}

unsafe fn spawn_floating_host(
    owner_hwnd: HWND,
    slot: WidgetSlotConfig,
    occupied_rects: &mut Vec<(i32, i32, i32, i32)>,
    exclude_from_capture: bool,
    ultra_mode: bool,
) -> Option<(FloatingHost, FloatingRenderer)> {
    let class_name = wide_z("NensFloatingWidgetWnd");
    let title = wide_z(slot.id.label());
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let owner_dpi = if !owner_hwnd.is_invalid() {
        (GetDpiForWindow(owner_hwnd) as f32 / 96.0).clamp(1.0, 3.0)
    } else {
        1.0
    };
    let span = slot.effective_span();
    let (fw, fh) = floating_widget_dimensions_for_span(slot.id, span);
    let est_w = (fw * owner_dpi).round() as i32;
    let est_h = (fh * owner_dpi).round() as i32;
    let all_works = enumerate_all_work_areas();
    let pref_work = preferred_work_area(owner_hwnd);
    let saved = match (slot.floating_x, slot.floating_y) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => None,
    };
    let (fx0, fy0) =
        resolve_float_spawn_origin(saved, &all_works, pref_work, occupied_rects, est_w, est_h);

    let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE;
    if slot.always_on_top {
        ex_style |= WS_EX_TOPMOST;
    }
    let hwnd = match CreateWindowExW(
        ex_style,
        PCWSTR(class_name.as_ptr()),
        PCWSTR(title.as_ptr()),
        WS_POPUP,
        fx0,
        fy0,
        est_w,
        est_h,
        None,
        None,
        Some(hinst.into()),
        None,
    ) {
        Ok(h) => h,
        Err(e) => {
            logger::warn(&format!(
                "[float-widget] CreateWindowExW failed for {:?}: {e}",
                slot.id
            ));
            return None;
        }
    };
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, slot.id as usize as isize);
    let _ = SetWindowDisplayAffinity(
        hwnd,
        if exclude_from_capture {
            WDA_EXCLUDE_VAL
        } else {
            WDA_NONE_VAL
        },
    );
    let dpi_scale = (GetDpiForWindow(hwnd) as f32 / 96.0).clamp(1.0, 3.0);
    let real_w = (fw * dpi_scale).round() as i32;
    let real_h = (fh * dpi_scale).round() as i32;
    let target_work = all_works
        .iter()
        .copied()
        .find(|&(wl, wt, wr, wb)| {
            let cx = fx0 + real_w / 2;
            let cy = fy0 + real_h / 2;
            cx >= wl && cx <= wr && cy >= wt && cy <= wb
        })
        .unwrap_or(pref_work);
    let (fx, fy) = clamp_float_origin_to_work_area(target_work, fx0, fy0, real_w, real_h);
    occupied_rects.push((fx, fy, fx + real_w, fy + real_h));

    let insert_after = if slot.always_on_top {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    let _ = SetWindowPos(
        hwnd,
        Some(insert_after),
        fx,
        fy,
        real_w,
        real_h,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    let _ = ShowWindow(hwnd, SW_SHOWNA);

    let Some(ren) = create_renderer(hwnd, real_w.max(16) as u32, real_h.max(16) as u32) else {
        logger::warn(&format!(
            "[float-widget] D2D/DComp renderer init failed for {:?}",
            slot.id
        ));
        let _ = DestroyWindow(hwnd);
        return None;
    };

    let needs_timer = !ultra_mode
        && matches!(
            slot.id,
            WidgetId::Clock | WidgetId::SystemVitals | WidgetId::CodingAgentsDevStatus
        );
    if needs_timer {
        let _ = SetTimer(Some(hwnd), TIMER_FLOAT_REFRESH, 1000, None);
    }

    let mut anim = SymmetricWindowAnim::new_opening();
    let anim_timer_active = if ultra_mode {
        anim.open_t.snap(1.0);
        false
    } else {
        anim.open_t.snap(0.18);
        anim.open_t.set_target(1.0);
        let _ = SetTimer(Some(hwnd), TIMER_FLOAT_ANIM, 16, None);
        true
    };

    let host = FloatingHost {
        hwnd: hwnd.0 as usize,
        owner_hwnd: owner_hwnd.0 as usize,
        span,
        always_on_top: slot.always_on_top,
        exclude_from_capture,
        dpi_scale,
        hovered: false,
        drag: None,
        dock_zone_hover: false,
        docking_out: false,
        ultra_mode,
        anim,
        hits: Vec::new(),
        timer_active: needs_timer,
        anim_timer_active,
    };

    logger::event(&format!(
        "[float-widget] spawned {:?} ({:?}) at ({fx},{fy}) {}x{} dpi={dpi_scale:.2}",
        slot.id, span, real_w, real_h
    ));

    Some((host, ren))
}

/// Reconciles live floating desktop widget windows with `app.config.widgets` and updates snapshot data.
/// Never holds `mgr()` mutex across Win32 window creation/destruction or D2D painting.
pub fn sync_floating_widgets(owner_hwnd: HWND, app: &AppState) {
    let snap = WidgetCardSnapshot::from_app(app);
    let ultra = app.is_ultra_battery_saver();
    let exclude = app.config.exclude_from_capture
        && !(app.screen_recorder.is_recording() && app.config.recorder_include_nens);

    let mut desired: Vec<WidgetSlotConfig> = Vec::new();
    for &w in &app.config.widgets {
        if w.enabled && w.detached {
            if w.id == WidgetId::ConnectedDevicesBattery && app.bt_battery_devices.is_empty() {
                continue;
            }
            desired.push(w);
        }
    }

    unsafe {
        ensure_class_registered();
    }

    let mut to_destroy: Vec<usize> = Vec::new();
    let mut to_begin_dock: Vec<usize> = Vec::new();
    let mut to_zorder: Vec<(usize, bool)> = Vec::new();
    let mut to_affinity: Vec<(usize, bool)> = Vec::new();
    let mut to_timer: Vec<(usize, bool)> = Vec::new();
    let mut to_resize: Vec<(WidgetId, usize, f32, f32, f32)> = Vec::new();
    let mut to_spawn: Vec<WidgetSlotConfig> = Vec::new();
    let mut to_paint: Vec<usize> = Vec::new();
    let mut occupied_rects: Vec<(i32, i32, i32, i32)> = Vec::new();

    if let Ok(mut g) = mgr().lock() {
        g.snapshot = Some(snap);
        g.notch_dock_target.dock_on_notch_body = app.config.dock_on_notch_body;

        let current_ids: Vec<WidgetId> = g.hosts.keys().copied().collect();
        for cid in current_ids {
            if !desired.iter().any(|w| w.id == cid) {
                if ultra {
                    if let Some(host) = g.hosts.remove(&cid) {
                        to_destroy.push(host.hwnd);
                    }
                } else if let Some(host) = g.hosts.get_mut(&cid) {
                    if !host.docking_out {
                        host.docking_out = true;
                        host.anim.begin_close();
                        host.anim_timer_active = true;
                        to_begin_dock.push(host.hwnd);
                    }
                }
            } else if let Some(host) = g.hosts.get_mut(&cid) {
                if host.docking_out {
                    host.docking_out = false;
                    host.anim.begin_open();
                    host.anim_timer_active = true;
                    to_begin_dock.push(host.hwnd);
                }
            }
        }

        let live_hwnds: Vec<usize> = g.hosts.values().map(|h| h.hwnd).collect();
        for raw in live_hwnds {
            let mut wr = RECT::default();
            if unsafe { GetWindowRect(HWND(raw as _), &mut wr) }.is_ok() {
                occupied_rects.push((wr.left, wr.top, wr.right, wr.bottom));
            }
        }

        for slot in &desired {
            if let Some(host) = g.hosts.get_mut(&slot.id) {
                host.ultra_mode = ultra;
                let span = slot.effective_span();
                if host.span != span {
                    host.span = span;
                    let (fw, fh) = floating_widget_dimensions_for_span(slot.id, span);
                    to_resize.push((slot.id, host.hwnd, fw, fh, host.dpi_scale));
                }
                if host.always_on_top != slot.always_on_top {
                    host.always_on_top = slot.always_on_top;
                    to_zorder.push((host.hwnd, slot.always_on_top));
                }
                if host.exclude_from_capture != exclude {
                    host.exclude_from_capture = exclude;
                    to_affinity.push((host.hwnd, exclude));
                }
                let want_timer = !ultra
                    && matches!(
                        slot.id,
                        WidgetId::Clock | WidgetId::SystemVitals | WidgetId::CodingAgentsDevStatus
                    );
                if want_timer != host.timer_active {
                    host.timer_active = want_timer;
                    to_timer.push((host.hwnd, want_timer));
                }
                to_paint.push(host.hwnd);
            } else {
                to_spawn.push(*slot);
            }
        }
    }

    if ultra {
        for cid in WidgetId::ALL {
            if !desired.iter().any(|w| w.id == cid) {
                FLOAT_RENDERERS.with(|m| {
                    m.borrow_mut().remove(&cid);
                });
            }
        }
    }

    for raw in to_destroy {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }
    for raw in to_begin_dock {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            unsafe {
                let _ = SetTimer(Some(h), TIMER_FLOAT_ANIM, 16, None);
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }
    for (raw, top) in to_zorder {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            let after = if top { HWND_TOPMOST } else { HWND_NOTOPMOST };
            unsafe {
                let _ = SetWindowPos(
                    h,
                    Some(after),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
    for (raw, excl) in to_affinity {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            unsafe {
                let _ = SetWindowDisplayAffinity(
                    h,
                    if excl { WDA_EXCLUDE_VAL } else { WDA_NONE_VAL },
                );
            }
        }
    }
    for (raw, on) in to_timer {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            unsafe {
                if on {
                    let _ = SetTimer(Some(h), TIMER_FLOAT_REFRESH, 1000, None);
                } else {
                    let _ = KillTimer(Some(h), TIMER_FLOAT_REFRESH);
                }
            }
        }
    }
    for (id, raw, fw, fh, dpi) in to_resize {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            let nw = (fw * dpi).round().max(16.0) as i32;
            let nh = (fh * dpi).round().max(16.0) as i32;
            unsafe {
                let _ = SetWindowPos(
                    h,
                    None,
                    0,
                    0,
                    nw,
                    nh,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
                FLOAT_RENDERERS.with(|m| {
                    if let Some(ren) = m.borrow_mut().get_mut(&id) {
                        ren.px_w = nw as u32;
                        ren.px_h = nh as u32;
                        ren.dc.SetTarget(None);
                        let _ = ren.swap_chain.ResizeBuffers(
                            0,
                            ren.px_w,
                            ren.px_h,
                            DXGI_FORMAT_B8G8R8A8_UNORM,
                            Default::default(),
                        );
                        let _ = bind_swap_chain_target(&ren.dc, &ren.swap_chain);
                    }
                });
            }
        }
    }

    let mut newly_spawned_hwnds: Vec<usize> = Vec::new();
    for slot in to_spawn {
        if let Some((host, ren)) =
            unsafe { spawn_floating_host(owner_hwnd, slot, &mut occupied_rects, exclude, ultra) }
        {
            let h_raw = host.hwnd;
            FLOAT_RENDERERS.with(|m| {
                m.borrow_mut().insert(slot.id, ren);
            });
            if let Ok(mut g) = mgr().lock() {
                g.hosts.insert(slot.id, host);
            }
            newly_spawned_hwnds.push(h_raw);
        }
    }

    // Guarantee initial frame is presented immediately on newly spawned windows!
    for raw in newly_spawned_hwnds {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            unsafe {
                paint_floating_widget(h);
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }
    for raw in to_paint {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            unsafe {
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }
}

/// Applies capture exclusion (`WDA_EXCLUDEFROMCAPTURE` vs `WDA_NONE`) across all active
/// floating widget HWNDs without holding the `FLOAT_MGR` mutex across Win32 calls.
pub fn set_all_floating_capture_excluded(exclude: bool) {
    let hwnds: Vec<usize> = if let Ok(mut g) = mgr().lock() {
        g.hosts
            .values_mut()
            .map(|h| {
                h.exclude_from_capture = exclude;
                h.hwnd
            })
            .collect()
    } else {
        Vec::new()
    };
    let aff = if exclude { WDA_EXCLUDE_VAL } else { WDA_NONE_VAL };
    for raw in hwnds {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            unsafe {
                let _ = SetWindowDisplayAffinity(h, aff);
            }
        }
    }
}

pub fn destroy_all_floating_widgets() {
    FLOAT_RENDERERS.with(|m| m.borrow_mut().clear());
    let hwnds: Vec<usize> = if let Ok(mut g) = mgr().lock() {
        g.hosts.drain().map(|(_, h)| h.hwnd).collect()
    } else {
        Vec::new()
    };
    for raw in hwnds {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }
}

fn widget_id_from_hwnd(hwnd: HWND) -> Option<WidgetId> {
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize };
    WidgetId::ALL.into_iter().find(|&id| id as usize == raw)
}

unsafe fn paint_floating_widget(hwnd: HWND) {
    let Some(id) = widget_id_from_hwnd(hwnd) else {
        return;
    };
    let (snap, span, dpi, hovered, always_on_top, dock_hover, anim_scale, anim_alpha) = {
        let Ok(g) = mgr().lock() else { return };
        let Some(snap) = g.snapshot.clone() else { return };
        let Some(host) = g.hosts.get(&id) else { return };
        let min_sc = if host.docking_out { 0.88 } else { 0.92 };
        (
            snap,
            host.span,
            host.dpi_scale.max(1.0),
            host.hovered,
            host.always_on_top,
            host.dock_zone_hover,
            host.anim.scale(min_sc),
            host.anim.alpha().clamp(0.0, 1.0),
        )
    };
    let hits_opt = FLOAT_RENDERERS.with(|m| {
        let map = m.borrow();
        let ren = map.get(&id)?;
        let dc = ren.dc.clone();
        dc.BeginDraw();
        let (fw, fh) = floating_widget_dimensions_for_span(id, span);
        let cx = fw * 0.5;
        let cy = fh * 0.5;
        let anim_tx = Matrix3x2 {
            M11: anim_scale,
            M12: 0.0,
            M21: 0.0,
            M22: anim_scale,
            M31: cx * (1.0 - anim_scale),
            M32: cy * (1.0 - anim_scale),
        };
        dc.SetTransform(&(anim_tx * Matrix3x2::scale(dpi, dpi)));
        dc.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }));

        let a = anim_alpha;
        let (ar, ag, ab) = snap.accent_rgb;
        let outer_r = D2D_RECT_F {
            left: 2.0,
            top: 2.0,
            right: fw - 2.0,
            bottom: fh - 2.0,
        };
        fill_rounded(&dc, outer_r, 18.0, rgba(0, 0, 0, 0.99 * a));
        if dock_hover {
            stroke_rounded(&dc, outer_r, 18.0, rgba_f(ar, ag, ab, 0.92 * a), 1.6);
        } else {
            stroke_rounded(&dc, outer_r, 18.0, rgba(255, 255, 255, 0.10 * a), 1.0);
        }

        // Dedicated slim top micro-header chrome strip above card_r (never overlaps widget content)
        let grip_a = if hovered { 0.72 } else { 0.28 } * a;
        let grip_col = rgba(255, 255, 255, grip_a);
        for row in 0..2 {
            for col in 0..3 {
                let gx = 15.0 + col as f32 * 4.5;
                let gy = 11.5 + row as f32 * 4.0;
                fill_rounded(
                    &dc,
                    D2D_RECT_F {
                        left: gx,
                        top: gy,
                        right: gx + 2.2,
                        bottom: gy + 2.2,
                    },
                    1.1,
                    grip_col,
                );
            }
        }

        let card_r = D2D_RECT_F {
            left: 6.0,
            top: 4.0 + FLOAT_HEADER_H,
            right: fw - 6.0,
            bottom: fh - 6.0,
        };
        let fonts = WidgetFonts {
            meta: &ren.styles.meta,
            label: &ren.styles.label,
            bold: &ren.styles.bold,
            title: &ren.styles.title,
            hero: &ren.styles.hero,
        };
        let mut hits = draw_widget_card_core(
            &dc,
            fonts,
            &snap,
            id,
            Some(span),
            card_r,
            a,
            hovered,
            true,
            0.0,
            0.0,
            Some((&ren.dwrite, ren.tnum_typography.as_ref())),
        );

        let dock_x = fw - 25.0;
        let ctrl_y = 6.0;
        let pin_x = dock_x - 21.0;
        let dock_r = D2D_RECT_F {
            left: dock_x,
            top: ctrl_y,
            right: dock_x + 17.0,
            bottom: ctrl_y + 17.0,
        };
        let pin_r = D2D_RECT_F {
            left: pin_x,
            top: ctrl_y,
            right: pin_x + 17.0,
            bottom: ctrl_y + 17.0,
        };
        if hovered || always_on_top {
            let ctrl_fade = if hovered { 0.94 } else { 0.58 } * a;
            fill_rounded(&dc, pin_r, 6.0, rgba(26, 26, 29, ctrl_fade));
            draw_pin_tiny_glyph(
                &dc,
                pin_x + 8.5,
                ctrl_y + 8.5,
                always_on_top,
                if always_on_top {
                    rgba_f(ar, ag, ab, 0.96 * a)
                } else {
                    rgba(255, 255, 255, 0.72 * ctrl_fade)
                },
            );
            hits.push(FloatingWidgetHit {
                x: pin_x - 1.0,
                y: ctrl_y - 1.0,
                w: 19.0,
                h: 19.0,
                action: UiAction::WidgetToggleAlwaysOnTop(id),
            });
        }
        if hovered {
            fill_rounded(&dc, dock_r, 6.0, rgba(26, 26, 29, 0.94 * a));
            draw_dock_in_glyph(&dc, dock_x + 8.5, ctrl_y + 8.5, rgba(244, 244, 248, 0.92 * a));
            hits.push(FloatingWidgetHit {
                x: dock_x - 1.0,
                y: ctrl_y - 1.0,
                w: 19.0,
                h: 19.0,
                action: UiAction::WidgetDock(id),
            });
        }
        let _ = dc.EndDraw(None, None);
        let _ = ren.swap_chain.Present(0, Default::default());
        let _ = ren.dcomp.Commit();
        Some(hits)
    });
    if let Some(hits) = hits_opt {
        if let Ok(mut g) = mgr().lock() {
            if let Some(host) = g.hosts.get_mut(&id) {
                host.hits = hits;
            }
        }
    }
}

unsafe extern "system" fn float_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            paint_floating_widget(hwnd);
            let _ = windows::Win32::Graphics::Gdi::ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_FLOAT_REFRESH {
                let _ = InvalidateRect(Some(hwnd), None, false);
            } else if wparam.0 == TIMER_FLOAT_ANIM {
                if let Some(id) = widget_id_from_hwnd(hwnd) {
                    let mut stop_anim = false;
                    let mut finish_destroy = false;
                    if let Ok(mut g) = mgr().lock() {
                        if let Some(host) = g.hosts.get_mut(&id) {
                            let (still_anim, finished_close) = host.anim.step(1.0 / 60.0);
                            if host.docking_out && (finished_close || !still_anim) {
                                finish_destroy = true;
                                stop_anim = true;
                            } else if !still_anim {
                                host.anim_timer_active = false;
                                stop_anim = true;
                            }
                        } else {
                            stop_anim = true;
                        }
                        if finish_destroy {
                            g.hosts.remove(&id);
                        }
                    }
                    if stop_anim {
                        let _ = KillTimer(Some(hwnd), TIMER_FLOAT_ANIM);
                    }
                    if finish_destroy {
                        FLOAT_RENDERERS.with(|m| {
                            m.borrow_mut().remove(&id);
                        });
                        let _ = DestroyWindow(hwnd);
                    } else {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                let span = mgr()
                    .lock()
                    .ok()
                    .and_then(|g| g.hosts.get(&id).map(|h| h.span))
                    .unwrap_or_else(|| WidgetSpan::default_for(id));
                let (fw, fh) = floating_widget_dimensions_for_span(id, span);
                let new_dpi = ((wparam.0 & 0xFFFF) as u16 as f32 / 96.0).clamp(1.0, 3.0);
                let suggested = &*(lparam.0 as *const RECT);
                let nw = (fw * new_dpi).round() as i32;
                let nh = (fh * new_dpi).round() as i32;
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    nw,
                    nh,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                if let Ok(mut g) = mgr().lock() {
                    if let Some(host) = g.hosts.get_mut(&id) {
                        host.dpi_scale = new_dpi;
                    }
                }
                FLOAT_RENDERERS.with(|m| {
                    if let Some(ren) = m.borrow_mut().get_mut(&id) {
                        ren.px_w = nw.max(16) as u32;
                        ren.px_h = nh.max(16) as u32;
                        ren.dc.SetTarget(None);
                        let _ = ren.swap_chain.ResizeBuffers(
                            0,
                            ren.px_w,
                            ren.px_h,
                            DXGI_FORMAT_B8G8R8A8_UNORM,
                            Default::default(),
                        );
                        let _ = bind_swap_chain_target(&ren.dc, &ren.swap_chain);
                    }
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                let cursor_id = widget_id_from_hwnd(hwnd)
                    .and_then(|id| {
                        let g = mgr().lock().ok()?;
                        let host = g.hosts.get(&id)?;
                        if host.drag.is_some_and(|d| d.4) {
                            return Some(IDC_SIZEALL);
                        }
                        let dpi = host.dpi_scale.max(1.0);
                        let lx = (pt.x - wr.left) as f32 / dpi;
                        let ly = (pt.y - wr.top) as f32 / dpi;
                        if let Some(hit) = host
                            .hits
                            .iter()
                            .rev()
                            .find(|h| lx >= h.x && lx <= h.x + h.w && ly >= h.y && ly <= h.y + h.h)
                        {
                            return Some(match hit.action {
                                UiAction::NoOp => IDC_ARROW,
                                _ => IDC_HAND,
                            });
                        }
                        if ly <= FLOAT_HEADER_H {
                            return Some(IDC_SIZEALL);
                        }
                        Some(IDC_ARROW)
                    })
                    .unwrap_or(IDC_ARROW);
                if let Ok(hcur) = LoadCursorW(None, cursor_id) {
                    SetCursor(Some(hcur));
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEMOVE => {
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                let mut need_paint = false;
                let mut move_pos: Option<(i32, i32)> = None;
                let mut drag_active = false;
                let mut owner_raw: usize = 0;
                let mut dpi_now = 1.0_f32;
                let mut prev_dock_hover = false;

                if let Ok(mut g) = mgr().lock() {
                    if let Some(host) = g.hosts.get_mut(&id) {
                        owner_raw = host.owner_hwnd;
                        dpi_now = host.dpi_scale.max(1.0);
                        prev_dock_hover = host.dock_zone_hover;
                        if !host.hovered {
                            host.hovered = true;
                            need_paint = true;
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            let _ = TrackMouseEvent(&mut tme);
                        }
                        if let Some((sx, sy, wx, wy, mut moved)) = host.drag {
                            let mut pt = POINT::default();
                            if GetCursorPos(&mut pt).is_ok() {
                                let dx = pt.x - sx;
                                let dy = pt.y - sy;
                                if !moved && (dx * dx + dy * dy) >= 36 {
                                    moved = true;
                                }
                                host.drag = Some((sx, sy, wx, wy, moved));
                                if moved {
                                    move_pos = Some((wx + dx, wy + dy));
                                    drag_active = true;
                                }
                            }
                        }
                    }
                }
                if let Some((nx, ny)) = move_pos {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                if drag_active {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let mut wr = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut wr);
                    let mon = monitor_bounds_at_point(pt);
                    let dock_target = mgr()
                        .lock()
                        .map(|g| g.notch_dock_target)
                        .unwrap_or_default();
                    let in_zone = is_in_flexible_notch_dock_zone(
                        mon,
                        dpi_now,
                        (pt.x, pt.y),
                        (wr.left, wr.top, wr.right, wr.bottom),
                        dock_target,
                    );
                    if in_zone != prev_dock_hover {
                        if let Ok(mut g) = mgr().lock() {
                            if let Some(host) = g.hosts.get_mut(&id) {
                                host.dock_zone_hover = in_zone;
                            }
                        }
                        need_paint = true;
                        if owner_raw != 0 {
                            let msg_id = if in_zone {
                                WM_APP_WIDGET_DRAG_HOVER
                            } else {
                                WM_APP_WIDGET_DRAG_LEAVE
                            };
                            let _ = PostMessageW(
                                Some(HWND(owner_raw as _)),
                                msg_id,
                                WPARAM(id as usize),
                                LPARAM(0),
                            );
                        }
                    }
                }
                if need_paint {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_VAL => {
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                if let Ok(mut g) = mgr().lock() {
                    if let Some(host) = g.hosts.get_mut(&id) {
                        if host.hovered {
                            host.hovered = false;
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                if let Ok(mut g) = mgr().lock() {
                    if let Some(host) = g.hosts.get_mut(&id) {
                        host.drag = Some((pt.x, pt.y, wr.left, wr.top, false));
                    }
                }
                SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                let mon = monitor_bounds_at_point(pt);

                let mut emit: Option<(usize, FloatingWidgetEvent)> = None;
                let mut dock_drop_owner: Option<(usize, bool)> = None;
                if let Ok(mut g) = mgr().lock() {
                    let dock_target = g.notch_dock_target;
                    if let Some(host) = g.hosts.get_mut(&id) {
                        let drag_info = host.drag.take();
                        let was_dock_hover = std::mem::take(&mut host.dock_zone_hover);
                        let moved = drag_info.is_some_and(|d| d.4);
                        let in_zone_now = is_in_flexible_notch_dock_zone(
                            mon,
                            host.dpi_scale.max(1.0),
                            (pt.x, pt.y),
                            (wr.left, wr.top, wr.right, wr.bottom),
                            dock_target,
                        );
                        match resolve_float_drag_end(moved, was_dock_hover, in_zone_now) {
                            FloatDragEndAction::DockToNotch => {
                                host.docking_out = true;
                                if host.ultra_mode {
                                    dock_drop_owner = Some((host.owner_hwnd, true));
                                } else {
                                    host.anim.begin_close();
                                    host.anim_timer_active = true;
                                    dock_drop_owner = Some((host.owner_hwnd, false));
                                }
                            }
                            FloatDragEndAction::SavePosition => {
                                emit = Some((
                                    host.owner_hwnd,
                                    FloatingWidgetEvent::Moved(id, wr.left, wr.top),
                                ));
                            }
                            FloatDragEndAction::IgnoreClick => {
                                let lx = x_px / host.dpi_scale.max(1.0);
                                let ly = y_px / host.dpi_scale.max(1.0);
                                if let Some(h) = host.hits.iter().rev().find(|h| {
                                    lx >= h.x && lx <= h.x + h.w && ly >= h.y && ly <= h.y + h.h
                                }) {
                                    emit = Some((
                                        host.owner_hwnd,
                                        FloatingWidgetEvent::Action(h.action.clone()),
                                    ));
                                }
                            }
                        }
                    }
                }
                // Release capture AFTER taking `host.drag` & `dock_zone_hover` so the synchronous
                // `WM_CAPTURECHANGED` inside `ReleaseCapture()` never clears hover or emits `DRAG_LEAVE`.
                let _ = ReleaseCapture();

                if let Some((owner_raw, ultra)) = dock_drop_owner {
                    if !ultra {
                        let _ = SetTimer(Some(hwnd), TIMER_FLOAT_ANIM, 16, None);
                    }
                    if owner_raw != 0 {
                        let _ = PostMessageW(
                            Some(HWND(owner_raw as _)),
                            WM_APP_WIDGET_DRAG_DROP,
                            WPARAM(id as usize),
                            LPARAM(0),
                        );
                    }
                } else if let Some((owner, ev)) = emit {
                    push_event_and_notify(owner, ev);
                }
            } else {
                let _ = ReleaseCapture();
            }
            let _ = get_tick_ms();
            LRESULT(0)
        }
        WM_CAPTURECHANGED | WM_EXITSIZEMOVE => {
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                let lbtn_down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                let mon = monitor_bounds_at_point(pt);

                let mut dock_drop_owner: Option<(usize, bool)> = None;
                let mut notify_leave: Option<usize> = None;
                let mut emit: Option<(usize, FloatingWidgetEvent)> = None;
                if let Ok(mut g) = mgr().lock() {
                    let dock_target = g.notch_dock_target;
                    if let Some(host) = g.hosts.get_mut(&id) {
                        if let Some((_, _, _, _, moved)) = host.drag.take() {
                            let was_dock_hover = std::mem::take(&mut host.dock_zone_hover);
                            let in_zone_now = is_in_flexible_notch_dock_zone(
                                mon,
                                host.dpi_scale.max(1.0),
                                (pt.x, pt.y),
                                (wr.left, wr.top, wr.right, wr.bottom),
                                dock_target,
                            );
                            if !lbtn_down
                                && resolve_float_drag_end(moved, was_dock_hover, in_zone_now)
                                    == FloatDragEndAction::DockToNotch
                            {
                                host.docking_out = true;
                                if host.ultra_mode {
                                    dock_drop_owner = Some((host.owner_hwnd, true));
                                } else {
                                    host.anim.begin_close();
                                    host.anim_timer_active = true;
                                    dock_drop_owner = Some((host.owner_hwnd, false));
                                }
                            } else {
                                if !lbtn_down && moved {
                                    emit = Some((
                                        host.owner_hwnd,
                                        FloatingWidgetEvent::Moved(id, wr.left, wr.top),
                                    ));
                                }
                                if was_dock_hover {
                                    notify_leave = Some(host.owner_hwnd);
                                }
                            }
                        } else if host.dock_zone_hover {
                            host.dock_zone_hover = false;
                            notify_leave = Some(host.owner_hwnd);
                        }
                    }
                }
                if let Some((owner_raw, ultra)) = dock_drop_owner {
                    if !ultra {
                        let _ = SetTimer(Some(hwnd), TIMER_FLOAT_ANIM, 16, None);
                    }
                    if owner_raw != 0 {
                        let _ = PostMessageW(
                            Some(HWND(owner_raw as _)),
                            WM_APP_WIDGET_DRAG_DROP,
                            WPARAM(id as usize),
                            LPARAM(0),
                        );
                    }
                } else {
                    if let Some((owner, ev)) = emit {
                        push_event_and_notify(owner, ev);
                    }
                    if let Some(owner_raw) = notify_leave {
                        if owner_raw != 0 {
                            let _ = PostMessageW(
                                Some(HWND(owner_raw as _)),
                                WM_APP_WIDGET_DRAG_LEAVE,
                                WPARAM(id as usize),
                                LPARAM(0),
                            );
                        }
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_FLOAT_REFRESH);
            let _ = KillTimer(Some(hwnd), TIMER_FLOAT_ANIM);
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                FLOAT_RENDERERS.with(|m| {
                    m.borrow_mut().remove(&id);
                });
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
