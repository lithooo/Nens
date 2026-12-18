//! Detachable Floating Desktop Widgets (`Nens` Windows)
//! Spawns lightweight frameless pure-OLED DirectComposition/Direct2D squircle windows
//! (`WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP`) for any widget detached onto the desktop.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::{Interface, PCWSTR};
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
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW,
    GetWindowRect, KillTimer, PostMessageW, RegisterClassW, SetTimer, SetWindowDisplayAffinity,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
    HWND_NOTOPMOST, HWND_TOPMOST, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_SHOWNA, WINDOW_DISPLAY_AFFINITY, WM_CAPTURECHANGED,
    WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_numerics::Matrix3x2;

use crate::app::{AppState, UiAction};
use crate::config::{WidgetId, WidgetSlotConfig};
use crate::render::geometry::rgba;
use crate::render::ui::widgets_page::{
    draw_dock_in_glyph, draw_pin_tiny_glyph, draw_widget_card_core, FloatingWidgetHit,
    WidgetCardSnapshot,
};
use crate::render::ui::{fill_rounded, stroke_rounded};

pub const WM_APP_FLOATING_WIDGET_EVENT: u32 = 0x8000 + 73;

const FLOAT_HEADER_H: f32 = 22.0;
const TIMER_FLOAT_REFRESH: usize = 9201;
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
    }
}

fn rects_overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32), pad: i32) -> bool {
    a.0 < b.2 + pad && a.2 + pad > b.0 && a.1 < b.3 + pad && a.3 + pad > b.1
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

#[derive(Debug, Clone)]
pub enum FloatingWidgetEvent {
    Action(UiAction),
    Moved(WidgetId, i32, i32),
}

struct WidgetTextStyles {
    caption: IDWriteTextFormat,
    small: IDWriteTextFormat,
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
    styles: WidgetTextStyles,
    px_w: u32,
    px_h: u32,
}

struct FloatingHost {
    hwnd: usize,
    owner_hwnd: usize,
    always_on_top: bool,
    exclude_from_capture: bool,
    dpi_scale: f32,
    hovered: bool,
    drag: Option<(i32, i32, i32, i32, bool)>,
    hits: Vec<FloatingWidgetHit>,
    timer_active: bool,
}

thread_local! {
    static FLOAT_RENDERERS: RefCell<HashMap<WidgetId, FloatingRenderer>> = RefCell::new(HashMap::new());
}

struct FloatingManager {
    snapshot: Option<WidgetCardSnapshot>,
    hosts: HashMap<WidgetId, FloatingHost>,
    events: VecDeque<FloatingWidgetEvent>,
    class_registered: bool,
}

static FLOAT_MGR: OnceLock<Arc<Mutex<FloatingManager>>> = OnceLock::new();

fn mgr() -> &'static Arc<Mutex<FloatingManager>> {
    FLOAT_MGR.get_or_init(|| {
        Arc::new(Mutex::new(FloatingManager {
            snapshot: None,
            hosts: HashMap::new(),
            events: VecDeque::new(),
            class_registered: false,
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
    dwrite
        .CreateTextFormat(
            PCWSTR(family.as_ptr()),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            PCWSTR(locale.as_ptr()),
        )
        .ok()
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
    let styles = WidgetTextStyles {
        caption: make_text_fmt(&dwrite, 10.6, DWRITE_FONT_WEIGHT_REGULAR)?,
        small: make_text_fmt(&dwrite, 12.2, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
        title: make_text_fmt(&dwrite, 15.6, DWRITE_FONT_WEIGHT_BOLD)?,
        hero: make_text_fmt(&dwrite, 22.0, DWRITE_FONT_WEIGHT_BOLD)?,
    };

    Some(FloatingRenderer {
        _d3d: d3d,
        dcomp,
        _dcomp_target: target,
        _dcomp_visual: visual,
        swap_chain,
        dc,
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

unsafe fn active_work_area() -> (i32, i32, i32, i32) {
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        let r = mi.rcWork;
        (r.left, r.top, r.right, r.bottom)
    } else {
        (0, 0, 1920, 1080)
    }
}

unsafe fn ensure_class_registered(g: &mut FloatingManager) {
    if g.class_registered {
        return;
    }
    let class_name = wide_z("NensFloatingWidgetWnd");
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(float_wnd_proc),
        hInstance: hinst.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    let _ = RegisterClassW(&wc);
    g.class_registered = true;
}

unsafe fn spawn_floating_host(
    owner_hwnd: HWND,
    slot: WidgetSlotConfig,
    occupied_rects: &mut Vec<(i32, i32, i32, i32)>,
    exclude_from_capture: bool,
    ultra_mode: bool,
) -> Option<FloatingHost> {
    let class_name = wide_z("NensFloatingWidgetWnd");
    let title = wide_z(slot.id.label());
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let owner_dpi = if !owner_hwnd.is_invalid() {
        (GetDpiForWindow(owner_hwnd) as f32 / 96.0).clamp(1.0, 3.0)
    } else {
        1.0
    };
    let (fw, fh) = floating_widget_dimensions(slot.id);
    let px_w = (fw * owner_dpi).round() as i32;
    let px_h = (fh * owner_dpi).round() as i32;
    let work_area = active_work_area();
    let (fx, fy) = match (slot.floating_x, slot.floating_y) {
        (Some(x), Some(y)) => {
            let cand = (x, y, x + px_w, y + px_h);
            if occupied_rects.iter().any(|&r| rects_overlap(cand, r, 4)) {
                compute_non_overlapping_float_origin(work_area, occupied_rects, px_w, px_h)
            } else {
                (x, y)
            }
        }
        _ => compute_non_overlapping_float_origin(work_area, occupied_rects, px_w, px_h),
    };
    let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE;
    if slot.always_on_top {
        ex_style |= WS_EX_TOPMOST;
    }
    let Ok(hwnd) = CreateWindowExW(
        ex_style,
        PCWSTR(class_name.as_ptr()),
        PCWSTR(title.as_ptr()),
        WS_POPUP,
        fx,
        fy,
        px_w,
        px_h,
        None,
        None,
        Some(hinst.into()),
        None,
    ) else {
        return None;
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
    let renderer = create_renderer(hwnd, real_w.max(16) as u32, real_h.max(16) as u32);
    if let Some(ren) = renderer {
        FLOAT_RENDERERS.with(|m| {
            m.borrow_mut().insert(slot.id, ren);
        });
    }
    let needs_timer = !ultra_mode
        && matches!(
            slot.id,
            WidgetId::Clock | WidgetId::SystemVitals | WidgetId::CodingAgentsDevStatus
        );
    if needs_timer {
        let _ = SetTimer(Some(hwnd), TIMER_FLOAT_REFRESH, 1000, None);
    }
    let _ = InvalidateRect(Some(hwnd), None, false);

    Some(FloatingHost {
        hwnd: hwnd.0 as usize,
        owner_hwnd: owner_hwnd.0 as usize,
        always_on_top: slot.always_on_top,
        exclude_from_capture,
        dpi_scale,
        hovered: false,
        drag: None,
        hits: Vec::new(),
        timer_active: needs_timer,
    })
}

/// Reconciles live floating desktop widget windows with `app.config.widgets` and updates snapshot data.
pub fn sync_floating_widgets(owner_hwnd: HWND, app: &AppState) {
    let snap = WidgetCardSnapshot::from_app(app);
    let ultra = app.is_ultra_battery_saver();
    let exclude = app.config.exclude_from_capture;
    let mut to_destroy: Vec<usize> = Vec::new();
    let mut to_invalidate: Vec<usize> = Vec::new();

    if let Ok(mut g) = mgr().lock() {
        g.snapshot = Some(snap);

        // Identify widgets that should be floating right now
        let mut desired: Vec<(usize, WidgetSlotConfig)> = Vec::new();
        for (idx, &w) in app.config.widgets.iter().enumerate() {
            if w.enabled && w.detached {
                if w.id == WidgetId::ConnectedDevicesBattery && app.bt_battery_devices.is_empty() {
                    continue;
                }
                desired.push((idx, w));
            }
        }

        let current_ids: Vec<WidgetId> = g.hosts.keys().copied().collect();
        for cid in current_ids {
            if !desired.iter().any(|(_, w)| w.id == cid) {
                if let Some(host) = g.hosts.remove(&cid) {
                    FLOAT_RENDERERS.with(|m| {
                        m.borrow_mut().remove(&cid);
                    });
                    to_destroy.push(host.hwnd);
                }
            }
        }

        unsafe {
            ensure_class_registered(&mut g);
        }

        let mut occupied_rects: Vec<(i32, i32, i32, i32)> = Vec::new();
        for host in g.hosts.values() {
            let mut wr = RECT::default();
            if unsafe { GetWindowRect(HWND(host.hwnd as _), &mut wr) }.is_ok() {
                occupied_rects.push((wr.left, wr.top, wr.right, wr.bottom));
            }
        }

        for (_, slot) in desired {
            if let Some(host) = g.hosts.get_mut(&slot.id) {
                let h = HWND(host.hwnd as _);
                if host.always_on_top != slot.always_on_top {
                    host.always_on_top = slot.always_on_top;
                    let after = if slot.always_on_top {
                        HWND_TOPMOST
                    } else {
                        HWND_NOTOPMOST
                    };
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
                if host.exclude_from_capture != exclude {
                    host.exclude_from_capture = exclude;
                    unsafe {
                        let _ = SetWindowDisplayAffinity(
                            h,
                            if exclude {
                                WDA_EXCLUDE_VAL
                            } else {
                                WDA_NONE_VAL
                            },
                        );
                    }
                }
                let want_timer = !ultra
                    && matches!(
                        slot.id,
                        WidgetId::Clock | WidgetId::SystemVitals | WidgetId::CodingAgentsDevStatus
                    );
                if want_timer != host.timer_active {
                    host.timer_active = want_timer;
                    unsafe {
                        if want_timer {
                            let _ = SetTimer(Some(h), TIMER_FLOAT_REFRESH, 1000, None);
                        } else {
                            let _ = KillTimer(Some(h), TIMER_FLOAT_REFRESH);
                        }
                    }
                }
                to_invalidate.push(host.hwnd);
            } else if let Some(host) =
                unsafe { spawn_floating_host(owner_hwnd, slot, &mut occupied_rects, exclude, ultra) }
            {
                to_invalidate.push(host.hwnd);
                g.hosts.insert(slot.id, host);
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
    for raw in to_invalidate {
        let h = HWND(raw as _);
        if !h.is_invalid() {
            unsafe {
                let _ = InvalidateRect(Some(h), None, false);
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
    let (snap, dpi, hovered, always_on_top) = {
        let Ok(g) = mgr().lock() else { return };
        let Some(snap) = g.snapshot.clone() else { return };
        let Some(host) = g.hosts.get(&id) else { return };
        (snap, host.dpi_scale.max(1.0), host.hovered, host.always_on_top)
    };
    let hits_opt = FLOAT_RENDERERS.with(|m| {
        let map = m.borrow();
        let ren = map.get(&id)?;
        let dc = ren.dc.clone();
        dc.BeginDraw();
        dc.SetTransform(&Matrix3x2::scale(dpi, dpi));
        dc.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }));

        let (fw, fh) = floating_widget_dimensions(id);
        let outer_r = D2D_RECT_F {
            left: 2.0,
            top: 2.0,
            right: fw - 2.0,
            bottom: fh - 2.0,
        };
        fill_rounded(&dc, outer_r, 18.0, rgba(0, 0, 0, 0.99));
        stroke_rounded(&dc, outer_r, 18.0, rgba(255, 255, 255, 0.10), 1.0);

        // Dedicated slim top micro-header chrome strip above card_r (never overlaps widget content)
        let grip_a = if hovered { 0.72 } else { 0.28 };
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
        let mut hits = draw_widget_card_core(
            &dc,
            &ren.styles.caption,
            &ren.styles.small,
            &ren.styles.title,
            &ren.styles.hero,
            &snap,
            id,
            card_r,
            1.0,
            hovered,
            true,
            always_on_top,
            None,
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
            let ctrl_fade = if hovered { 0.94 } else { 0.58 };
            let (ar, ag, ab) = snap.accent_rgb;
            fill_rounded(&dc, pin_r, 6.0, rgba(26, 26, 29, ctrl_fade));
            draw_pin_tiny_glyph(
                &dc,
                pin_x + 8.5,
                ctrl_y + 8.5,
                always_on_top,
                if always_on_top {
                    rgba(
                        (ar * 255.0).round() as u8,
                        (ag * 255.0).round() as u8,
                        (ab * 255.0).round() as u8,
                        0.96,
                    )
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
            fill_rounded(&dc, dock_r, 6.0, rgba(26, 26, 29, 0.94));
            draw_dock_in_glyph(&dc, dock_x + 8.5, ctrl_y + 8.5, rgba(244, 244, 248, 0.92));
            hits.push(FloatingWidgetHit {
                x: dock_x - 1.0,
                y: ctrl_y - 1.0,
                w: 19.0,
                h: 19.0,
                action: UiAction::WidgetDock(id),
            });
        }
        let _ = dc.EndDraw(None, None);
        let _ = ren.swap_chain.Present(1, Default::default());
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
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                let (fw, fh) = floating_widget_dimensions(id);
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
        WM_MOUSEMOVE => {
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                let mut need_paint = false;
                let mut move_pos: Option<(i32, i32)> = None;
                if let Ok(mut g) = mgr().lock() {
                    if let Some(host) = g.hosts.get_mut(&id) {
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
            let _ = ReleaseCapture();
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let mut emit: Option<(usize, FloatingWidgetEvent)> = None;
                if let Ok(mut g) = mgr().lock() {
                    if let Some(host) = g.hosts.get_mut(&id) {
                        let drag_info = host.drag.take();
                        if let Some((_, _, _, _, true)) = drag_info {
                            let mut wr = RECT::default();
                            let _ = GetWindowRect(hwnd, &mut wr);
                            emit = Some((
                                host.owner_hwnd,
                                FloatingWidgetEvent::Moved(id, wr.left, wr.top),
                            ));
                        } else {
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
                if let Some((owner, ev)) = emit {
                    push_event_and_notify(owner, ev);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Some(id) = widget_id_from_hwnd(hwnd) {
                if let Ok(mut g) = mgr().lock() {
                    if let Some(host) = g.hosts.get_mut(&id) {
                        host.drag = None;
                    }
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_FLOAT_REFRESH);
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
