//! Droppy-Inspired Floating Mouse-Jiggle File Basket (`Nens` Windows)
//! Pops smoothly beside the cursor when jiggling dragged files horizontally, presenting 4 pure OLED matte tiles:
//! Drop (Shelf), Transform (Local Studio), Send to <Connected Phone>, and Ask AI.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory, ID2D1Factory1,
    ID2D1RenderTarget, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_CAP_STYLE_ROUND, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_LINE_JOIN_ROUND,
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
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_UNSPECIFIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, ScreenToClient,
    SetWindowRgn, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, KillTimer,
    PostMessageW, RegisterClassW, SetTimer, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW,
    HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNA, WM_DESTROY, WM_PAINT, WM_TIMER,
    WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::render::geometry::create_squircle_rect_path;
use crate::util::spring::Spring;
use crate::win32::drag_drop::{
    DropMailbox, NotchDropTarget, WM_APP_DRAG_ENTER, WM_APP_DRAG_LEAVE, WM_APP_DRAG_OVER,
    WM_APP_FILES_DROPPED,
};

pub const WM_APP_BASKET_ACTION: u32 = 0x8000 + 69;

const BASKET_W: f32 = 328.0;
const BASKET_H: f32 = 204.0;
const BASKET_PAD: f32 = 12.0;
const BASKET_GAP: f32 = 9.0;
const BASKET_TOP_Y: f32 = 32.0;
const TIMER_BASKET_ANIM: usize = 9102;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BasketTileIntent {
    ShelfDrop,
    TransformStudio,
    SendToPhone,
    AskAi,
}

#[derive(Debug, Clone)]
pub struct BasketDropPayload {
    pub intent: BasketTileIntent,
    pub paths: Vec<PathBuf>,
}

struct BasketRenderer {
    _d3d: ID3D11Device,
    swap_chain: IDXGISwapChain1,
    d2d_factory: ID2D1Factory1,
    dc: ID2D1DeviceContext,
    _target_bmp: ID2D1Bitmap1,
    f_title: IDWriteTextFormat,
    f_sub: IDWriteTextFormat,
    _w_px: u32,
    _h_px: u32,
}

struct BasketBridge {
    hwnd: usize,
    notch_hwnd: usize,
    dpi: f32,
    phone_label: String,
    hovered_tile: Option<BasketTileIntent>,
    drag_pt: (f32, f32),
    tile_hover: [Spring; 4],
    scale_t: Spring,
    closing: bool,
    opened_ms: u64,
    drag_seen: bool,
    drop_mailbox: Arc<Mutex<DropMailbox>>,
    _drop_target: Option<IDropTarget>,
    renderer: Option<BasketRenderer>,
}

unsafe impl Send for BasketRenderer {}
unsafe impl Send for BasketBridge {}

static BASKET_BRIDGE: OnceLock<Arc<Mutex<BasketBridge>>> = OnceLock::new();
static BASKET_MAILBOX: OnceLock<Arc<Mutex<Option<BasketDropPayload>>>> = OnceLock::new();
static BASKET_CLASS: OnceLock<()> = OnceLock::new();

fn bridge() -> &'static Arc<Mutex<BasketBridge>> {
    BASKET_BRIDGE.get_or_init(|| {
        Arc::new(Mutex::new(BasketBridge {
            hwnd: 0,
            notch_hwnd: 0,
            dpi: 1.0,
            phone_label: "Send to Phone".into(),
            hovered_tile: None,
            drag_pt: (BASKET_W * 0.5, BASKET_H * 0.5),
            tile_hover: [
                Spring::from_freq_damping(0.0, 22.0, 0.72),
                Spring::from_freq_damping(0.0, 22.0, 0.72),
                Spring::from_freq_damping(0.0, 22.0, 0.72),
                Spring::from_freq_damping(0.0, 22.0, 0.72),
            ],
            scale_t: Spring::from_freq_damping(0.88, 26.0, 0.78),
            closing: false,
            opened_ms: 0,
            drag_seen: false,
            drop_mailbox: Arc::new(Mutex::new(DropMailbox::default())),
            _drop_target: None,
            renderer: None,
        }))
    })
}

pub fn take_basket_drop() -> Option<BasketDropPayload> {
    BASKET_MAILBOX
        .get_or_init(|| Arc::new(Mutex::new(None)))
        .lock()
        .ok()?
        .take()
}

pub fn is_basket_open() -> bool {
    bridge().lock().map(|g| g.hwnd != 0).unwrap_or(false)
}

unsafe fn clamp_basket_origin(cursor_x: i32, cursor_y: i32, win_w: i32, win_h: i32, dpi: f32) -> (i32, i32) {
    let pt = POINT { x: cursor_x, y: cursor_y };
    let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (wl, wt, wr, wb) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        let r = mi.rcWork;
        (r.left, r.top, r.right, r.bottom)
    } else {
        (0, 0, 1920, 1080)
    };
    let wx = (cursor_x + (22.0 * dpi) as i32).clamp(wl + 12, (wr - win_w - 12).max(wl + 12));
    let wy = (cursor_y - win_h / 2).clamp(wt + 12, (wb - win_h - 12).max(wt + 12));
    (wx, wy)
}

pub fn show_basket_near_cursor(notch_hwnd: HWND, phone_name: Option<&str>, cursor_x: i32, cursor_y: i32) {
    let phone_sub = phone_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| "Not paired".into());

    if let Ok(mut g) = bridge().lock() {
        g.notch_hwnd = notch_hwnd.0 as usize;
        g.phone_label = phone_sub;
        g.hovered_tile = None;
        for s in &mut g.tile_hover {
            s.snap(0.0);
            s.target = 0.0;
        }
        g.closing = false;
        g.drag_seen = false;
        g.opened_ms = crate::app::get_tick_ms();
        g.scale_t.snap(0.88);
        g.scale_t.target = 1.0;

        let existing = HWND(g.hwnd as _);
        if g.hwnd != 0 && !existing.is_invalid() {
            unsafe {
                let dpi = g.dpi.max(1.0);
                let (wx, wy) = clamp_basket_origin(cursor_x, cursor_y, (BASKET_W * dpi).round() as i32, (BASKET_H * dpi).round() as i32, dpi);
                let _ = SetWindowPos(
                    existing,
                    Some(HWND_TOPMOST),
                    wx,
                    wy,
                    0,
                    0,
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = InvalidateRect(Some(existing), None, false);
            }
            return;
        }
    }

    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else { return };
        let cls_w = w("NensFloatingBasketWindow");
        BASKET_CLASS.get_or_init(|| {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(basket_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let (wx, wy) = clamp_basket_origin(cursor_x, cursor_y, BASKET_W as i32, BASKET_H as i32, 1.0);
        let ww = BASKET_W as i32;
        let wh = BASKET_H as i32;

        let title_w = w("Nens Basket");
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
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

        let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
        let adj_w = (BASKET_W * dpi).round() as i32;
        let adj_h = (BASKET_H * dpi).round() as i32;
        let (adj_x, adj_y) = clamp_basket_origin(cursor_x, cursor_y, adj_w, adj_h, dpi);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), adj_x, adj_y, adj_w, adj_h, SWP_NOACTIVATE);

        let rgn = CreateRoundRectRgn(0, 0, adj_w + 1, adj_h + 1, (52.0 * dpi) as i32, (52.0 * dpi) as i32);
        let _ = SetWindowRgn(hwnd, Some(rgn), true);
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            4,
        );

        let mut cr = RECT::default();
        let _ = GetClientRect(hwnd, &mut cr);
        let cw = (cr.right - cr.left).max(100) as u32;
        let ch = (cr.bottom - cr.top).max(100) as u32;
        let renderer = BasketRenderer::new(hwnd, cw, ch, dpi).ok();

        if let Ok(mut g) = bridge().lock() {
            g.hwnd = hwnd.0 as usize;
            g.dpi = dpi;
            g.renderer = renderer;
            let mb = g.drop_mailbox.clone();
            let dt: IDropTarget = NotchDropTarget::new(hwnd, mb).into();
            if RegisterDragDrop(hwnd, &dt).is_ok() {
                g._drop_target = Some(dt);
            }
        }
        let _ = ShowWindow(hwnd, SW_SHOWNA);
        let _ = SetTimer(Some(hwnd), TIMER_BASKET_ANIM, 16, None);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

#[allow(dead_code)]
pub fn close_basket() {
    if let Ok(mut g) = bridge().lock() {
        g.closing = true;
        g.scale_t.target = 0.65;
    }
}

fn tile_for_point(lx: f32, ly: f32) -> BasketTileIntent {
    let tw = (BASKET_W - BASKET_PAD * 2.0 - BASKET_GAP) * 0.5;
    let th = (BASKET_H - BASKET_TOP_Y - BASKET_PAD - BASKET_GAP) * 0.5;
    let right = lx >= BASKET_PAD + tw + BASKET_GAP * 0.5;
    let bottom = ly >= BASKET_TOP_Y + th + BASKET_GAP * 0.5;
    match (right, bottom) {
        (false, false) => BasketTileIntent::ShelfDrop,
        (true, false) => BasketTileIntent::TransformStudio,
        (false, true) => BasketTileIntent::SendToPhone,
        (true, true) => BasketTileIntent::AskAi,
    }
}

unsafe extern "system" fn basket_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_TIMER if wparam.0 == TIMER_BASKET_ANIM => {
            let mut destroy = false;
            if let Ok(mut g) = bridge().lock() {
                g.scale_t.step(0.016);
                let active_idx = g.hovered_tile.map(|it| match it {
                    BasketTileIntent::ShelfDrop => 0,
                    BasketTileIntent::TransformStudio => 1,
                    BasketTileIntent::SendToPhone => 2,
                    BasketTileIntent::AskAi => 3,
                });
                for (i, sp) in g.tile_hover.iter_mut().enumerate() {
                    sp.target = if active_idx == Some(i) { 1.0 } else { 0.0 };
                    sp.step(0.016);
                }
                let lbtn_down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
                let now = crate::app::get_tick_ms();
                // Auto-dismiss if left button was released elsewhere or user didn't hover after 3.8s
                if !g.closing && !lbtn_down && now.saturating_sub(g.opened_ms) > 450 {
                    g.closing = true;
                    g.scale_t.target = 0.65;
                } else if !g.closing && !g.drag_seen && now.saturating_sub(g.opened_ms) > 3800 {
                    g.closing = true;
                    g.scale_t.target = 0.65;
                }
                if g.closing && g.scale_t.value <= 0.72 {
                    destroy = true;
                }
            }
            if destroy {
                let _ = KillTimer(Some(hwnd), TIMER_BASKET_ANIM);
                let _ = DestroyWindow(hwnd);
            } else {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_PAINT => {
            if let Ok(mut g) = bridge().lock() {
                render_basket(&mut g);
            }
            let _ = windows::Win32::Graphics::Gdi::ValidateRect(Some(hwnd), None);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_APP_DRAG_ENTER | WM_APP_DRAG_OVER => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = ScreenToClient(hwnd, &mut pt);
            if let Ok(mut g) = bridge().lock() {
                let lx = pt.x as f32 / g.dpi.max(1.0);
                let ly = pt.y as f32 / g.dpi.max(1.0);
                g.drag_seen = true;
                g.closing = false;
                g.scale_t.target = 1.0;
                g.drag_pt = (lx, ly);
                g.hovered_tile = Some(tile_for_point(lx, ly));
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_APP_DRAG_LEAVE => {
            if let Ok(mut g) = bridge().lock() {
                g.hovered_tile = None;
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_APP_FILES_DROPPED => {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = ScreenToClient(hwnd, &mut pt);
            let dpi = bridge().lock().map(|g| g.dpi.max(1.0)).unwrap_or(1.0);
            let intent = tile_for_point(pt.x as f32 / dpi, pt.y as f32 / dpi);
            let (paths, notch_raw) = if let Ok(mut g) = bridge().lock() {
                let paths = g
                    .drop_mailbox
                    .lock()
                    .map(|mut m| std::mem::take(&mut m.paths))
                    .unwrap_or_default();
                g.closing = true;
                g.scale_t.target = 0.65;
                (paths, g.notch_hwnd)
            } else {
                (Vec::new(), 0)
            };
            if !paths.is_empty() {
                if let Ok(mut mb) = BASKET_MAILBOX.get_or_init(|| Arc::new(Mutex::new(None))).lock() {
                    *mb = Some(BasketDropPayload { intent, paths });
                }
                let notch = HWND(notch_raw as _);
                if !notch.is_invalid() {
                    let _ = PostMessageW(Some(notch), WM_APP_BASKET_ACTION, WPARAM(0), LPARAM(0));
                }
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_BASKET_ANIM);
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

unsafe fn render_basket(g: &mut BasketBridge) {
    let Some(r) = g.renderer.take() else { return };
    let dc = &r.dc;
    let sc = g.scale_t.value.clamp(0.65, 1.08);
    let fade = ((sc - 0.65) / 0.35).clamp(0.0, 1.0);

    dc.BeginDraw();
    dc.SetTransform(&Matrix3x2::identity());
    dc.Clear(Some(&rgba(0, 0, 0, 1.0)));

    let cx_win = BASKET_W * 0.5;
    let cy_win = BASKET_H * 0.5;
    let scale_tx = Matrix3x2::translation(-cx_win, -cy_win)
        * Matrix3x2::scale(sc, sc)
        * Matrix3x2::translation(cx_win, cy_win);
    dc.SetTransform(&scale_tx);

    // Subtle outer OLED rim sheen tinted toward hovered tile accent + delicate top specular rim-light
    let sheen_col = match g.hovered_tile {
        Some(BasketTileIntent::ShelfDrop) => rgba(56, 189, 248, 0.36 * fade),
        Some(BasketTileIntent::TransformStudio) => rgba(129, 140, 248, 0.36 * fade),
        Some(BasketTileIntent::SendToPhone) => rgba(52, 211, 153, 0.36 * fade),
        Some(BasketTileIntent::AskAi) => rgba(192, 132, 252, 0.36 * fade),
        None => rgba(255, 255, 255, 0.09 * fade),
    };
    if let Ok(rim) = create_squircle_rect_path(&r.d2d_factory, 0.75, 0.75, BASKET_W - 0.75, BASKET_H - 0.75, 26.0) {
        if let Ok(br) = dc.CreateSolidColorBrush(&sheen_col, None) {
            dc.DrawGeometry(&rim, &br, 1.0, None);
        }
    }
    if let Ok(spec) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.09 * fade), None) {
        dc.DrawLine(Vector2 { X: 28.0, Y: 1.0 }, Vector2 { X: BASKET_W - 28.0, Y: 1.0 }, &spec, 1.0, None);
    }

    let hdr_r = D2D_RECT_F { left: 14.0, top: 8.0, right: BASKET_W - 14.0, bottom: 28.0 };
    draw_center_text(dc, &r.f_sub, "Drop to choose action", hdr_r, rgba(161, 161, 175, 0.85 * fade));

    let pad = BASKET_PAD;
    let gap = BASKET_GAP;
    let top_y = BASKET_TOP_Y;
    let tw = (BASKET_W - pad * 2.0 - gap) * 0.5;
    let th = (BASKET_H - top_y - pad - gap) * 0.5;

    let tiles = [
        (BasketTileIntent::ShelfDrop, "Drop", "Shelf Tray", rgba(56, 189, 248, 0.96), 0.0, 0.0),
        (BasketTileIntent::TransformStudio, "Transform", "Multi-Format", rgba(129, 140, 248, 0.96), 1.0, 0.0),
        (BasketTileIntent::SendToPhone, "Send to Phone", g.phone_label.as_str(), rgba(52, 211, 153, 0.96), 0.0, 1.0),
        (BasketTileIntent::AskAi, "Ask AI", "Attach & Chat", rgba(192, 132, 252, 0.96), 1.0, 1.0),
    ];

    let round_stroke = ID2D1Factory::CreateStrokeStyle(
        &r.d2d_factory,
        &D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 4.0,
            ..Default::default()
        },
        None,
    ).ok();

    for (idx, (intent, title, sub, accent, cx, cy)) in tiles.iter().enumerate() {
        let hv = g.tile_hover[idx].value.clamp(0.0, 1.15);
        let tr = D2D_RECT_F {
            left: pad + cx * (tw + gap),
            top: top_y + cy * (th + gap),
            right: pad + cx * (tw + gap) + tw,
            bottom: top_y + cy * (th + gap) + th,
        };
        let t_cx = (tr.left + tr.right) * 0.5;
        let t_cy = (tr.top + tr.bottom) * 0.5;
        // Magnetic pull toward drag cursor + spring lift
        let mag_x = ((g.drag_pt.0 - t_cx) * 0.04).clamp(-2.5, 2.5) * hv;
        let mag_y = ((g.drag_pt.1 - t_cy) * 0.04).clamp(-2.5, 2.5) * hv;
        let tile_sc = 1.0 + 0.042 * hv;
        let tile_tx = Matrix3x2::translation(-t_cx, -t_cy)
            * Matrix3x2::scale(tile_sc, tile_sc)
            * Matrix3x2::translation(t_cx + mag_x, t_cy + mag_y);
        dc.SetTransform(&(tile_tx * scale_tx));

        let fill = D2D1_COLOR_F {
            r: (18.0 / 255.0) * (1.0 - hv) + accent.r * 0.30 * hv,
            g: (18.0 / 255.0) * (1.0 - hv) + accent.g * 0.30 * hv,
            b: (20.0 / 255.0) * (1.0 - hv) + accent.b * 0.30 * hv,
            a: fade,
        };
        if let Ok(br) = dc.CreateSolidColorBrush(&fill, None) {
            if let Ok(p) = create_squircle_rect_path(&r.d2d_factory, tr.left, tr.top, tr.right, tr.bottom, 16.0) {
                dc.FillGeometry(&p, &br, None);
                if hv > 0.02 {
                    let stops = [
                        D2D1_GRADIENT_STOP { position: 0.0, color: rgba(255, 255, 255, 0.065 * hv * fade) },
                        D2D1_GRADIENT_STOP { position: 1.0, color: rgba(255, 255, 255, 0.0) },
                    ];
                    if let Ok(col) = ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                        let rprops = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                            center: Vector2 { X: g.drag_pt.0, Y: g.drag_pt.1 },
                            gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 },
                            radiusX: tw * 0.72,
                            radiusY: th * 0.72,
                        };
                        if let Ok(spot) = dc.CreateRadialGradientBrush(&rprops, None, &col) {
                            dc.FillGeometry(&p, &spot, None);
                        }
                    }
                    let ring_col = D2D1_COLOR_F { a: 0.52 * hv * fade, ..*accent };
                    if let Ok(rbr) = dc.CreateSolidColorBrush(&ring_col, None) {
                        dc.DrawGeometry(&p, &rbr, 1.15, None);
                    }
                }
            } else {
                dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tr, radiusX: 16.0, radiusY: 16.0 }, &br);
            }
        }

        // Crisp vector icon inside upper tile
        let ic_col = D2D1_COLOR_F { a: (0.85 + 0.15 * hv) * fade, ..*accent };
        if let Ok(ibr) = dc.CreateSolidColorBrush(&ic_col, None) {
            let iy = tr.top + 14.0;
            let ss = round_stroke.as_ref();
            match intent {
                BasketTileIntent::ShelfDrop => {
                    // Downward arrow into tray
                    dc.DrawLine(Vector2 { X: t_cx, Y: iy - 5.0 }, Vector2 { X: t_cx, Y: iy + 3.0 }, &ibr, 1.6, ss);
                    dc.DrawLine(Vector2 { X: t_cx - 3.5, Y: iy }, Vector2 { X: t_cx, Y: iy + 3.5 }, &ibr, 1.6, ss);
                    dc.DrawLine(Vector2 { X: t_cx + 3.5, Y: iy }, Vector2 { X: t_cx, Y: iy + 3.5 }, &ibr, 1.6, ss);
                    dc.DrawLine(Vector2 { X: t_cx - 6.0, Y: iy + 5.5 }, Vector2 { X: t_cx + 6.0, Y: iy + 5.5 }, &ibr, 1.6, ss);
                }
                BasketTileIntent::TransformStudio => {
                    // Two interlocking precision rings / sparkle
                    dc.DrawEllipse(&windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: Vector2 { X: t_cx - 3.0, Y: iy },
                        radiusX: 4.0,
                        radiusY: 4.0,
                    }, &ibr, 1.5, ss);
                    dc.DrawEllipse(&windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: Vector2 { X: t_cx + 3.5, Y: iy + 1.5 },
                        radiusX: 3.2,
                        radiusY: 3.2,
                    }, &ibr, 1.5, ss);
                }
                BasketTileIntent::SendToPhone => {
                    // Sleek phone rectangle + up arrow
                    dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: t_cx - 4.5, top: iy - 5.5, right: t_cx + 4.5, bottom: iy + 5.5 },
                        radiusX: 2.0,
                        radiusY: 2.0,
                    }, &ibr, 1.5, ss);
                    dc.DrawLine(Vector2 { X: t_cx, Y: iy + 2.0 }, Vector2 { X: t_cx, Y: iy - 2.0 }, &ibr, 1.4, ss);
                }
                BasketTileIntent::AskAi => {
                    // Crisp 4-point sparkle star
                    dc.DrawLine(Vector2 { X: t_cx, Y: iy - 5.5 }, Vector2 { X: t_cx, Y: iy + 5.5 }, &ibr, 1.6, ss);
                    dc.DrawLine(Vector2 { X: t_cx - 5.5, Y: iy }, Vector2 { X: t_cx + 5.5, Y: iy }, &ibr, 1.6, ss);
                    dc.DrawLine(Vector2 { X: t_cx - 2.8, Y: iy - 2.8 }, Vector2 { X: t_cx + 2.8, Y: iy + 2.8 }, &ibr, 1.1, ss);
                    dc.DrawLine(Vector2 { X: t_cx + 2.8, Y: iy - 2.8 }, Vector2 { X: t_cx - 2.8, Y: iy + 2.8 }, &ibr, 1.1, ss);
                }
            }
        }

        let title_r = D2D_RECT_F { left: tr.left + 10.0, top: tr.top + 24.0, right: tr.right - 10.0, bottom: tr.top + 46.0 };
        let sub_r = D2D_RECT_F { left: tr.left + 10.0, top: tr.top + 44.0, right: tr.right - 10.0, bottom: tr.bottom - 7.0 };
        draw_center_text(dc, &r.f_title, title, title_r, rgba(244, 244, 246, fade));
        draw_center_text(dc, &r.f_sub, sub, sub_r, rgba(168, 174, 190, 0.85 * fade));
    }

    dc.SetTransform(&Matrix3x2::identity());
    let _ = dc.EndDraw(None, None);
    let _ = r.swap_chain.Present(1, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0));
    g.renderer = Some(r);
}

impl BasketRenderer {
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
            let fw = w("Segoe UI");
            let lw = w("en-us");
            let f_title = dwrite.CreateTextFormat(PCWSTR(fw.as_ptr()), None, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 12.2, PCWSTR(lw.as_ptr())).map_err(|e| e.to_string())?;
            let f_sub = dwrite.CreateTextFormat(PCWSTR(fw.as_ptr()), None, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 10.4, PCWSTR(lw.as_ptr())).map_err(|e| e.to_string())?;
            let trim_cfg = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            if let Ok(sign_t) = dwrite.CreateEllipsisTrimmingSign(&f_title) {
                let _ = f_title.SetTrimming(&trim_cfg, Some(&sign_t));
            }
            if let Ok(sign_s) = dwrite.CreateEllipsisTrimmingSign(&f_sub) {
                let _ = f_sub.SetTrimming(&trim_cfg, Some(&sign_s));
            }
            Ok(Self {
                _d3d: d3d,
                swap_chain,
                d2d_factory,
                dc,
                _target_bmp: target_bmp,
                f_title,
                f_sub,
                _w_px: w_px,
                _h_px: h_px,
            })
        }
    }
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

unsafe fn draw_center_text(dc: &ID2D1DeviceContext, fmt: &IDWriteTextFormat, txt: &str, r: D2D_RECT_F, col: D2D1_COLOR_F) {
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    if let Ok(br) = dc.CreateSolidColorBrush(&col, None) {
        let tw: Vec<u16> = txt.encode_utf16().collect();
        dc.DrawText(&tw, fmt, &r, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
    }
}
