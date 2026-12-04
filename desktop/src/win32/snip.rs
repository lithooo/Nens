//! Lightshot-style interactive Win32 virtual-screen snip & annotate overlay
//! + instant region selection for Screen OCR and Screen Recorder.
//! Captures the desktop frame in memory, lets the user drag-select a rectangle,
//! annotate (Arrow, Rectangle, Highlighter, Privacy Blur/Pixelate, Pen, Undo),
//! and output with 1 click: Copy (Enter/Ctrl+C), Save PNG (Ctrl+S), Send to Phone, or Ask AI.

use std::sync::{Arc, Mutex, OnceLock};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection,
    CreateFontW, CreatePen, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint,
    FillRect, GetDC, GetDIBits, InvalidateRect, ReleaseDC, RoundRect, SelectObject, SetBkMode,
    SetDIBitsToDevice, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    DT_CENTER, DT_SINGLELINE, DT_VCENTER, HBITMAP, HDC, PAINTSTRUCT, PS_SOLID, SRCCOPY,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_CONTROL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetSystemMetrics, IsWindow, LoadCursorW,
    PostMessageW, RegisterClassW, SetForegroundWindow, ShowWindow, IDC_CROSS, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE, SW_SHOWNA, WM_CREATE,
    WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

use crate::logger;
use crate::util::clipboard;
use crate::widgets::gemini::ImageAttachment;
use crate::win32::ocr;

pub const WM_APP_SNIP_DONE: u32 = 0x8000 + 29;
pub const WM_APP_RECORD_REGION_SELECTED: u32 = 0x8000 + 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnipMode {
    AskAi,
    Ocr,
    RecordRegionGif,
    RecordRegionMp4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SnipPhase {
    Selecting,
    Annotating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnipTool {
    Arrow,
    Rect,
    Highlight,
    Blur,
    Pen,
}

#[derive(Debug, Clone)]
pub enum SnipAnnotation {
    Arrow { x0: i32, y0: i32, x1: i32, y1: i32 },
    Rect { x0: i32, y0: i32, x1: i32, y1: i32 },
    Highlight { x0: i32, y0: i32, x1: i32, y1: i32 },
    Blur { x0: i32, y0: i32, x1: i32, y1: i32 },
    Pen { points: Vec<(i32, i32)> },
}

#[derive(Debug, Clone)]
pub enum SnipOutcome {
    AskAi(ImageAttachment),
    CopyImage(ImageAttachment),
    SavePng(ImageAttachment),
    SendToPhone(ImageAttachment),
    Cancelled,
}

#[derive(Debug, Clone, Copy)]
enum ToolbarCmd {
    Tool(SnipTool),
    Undo,
    Copy,
    Save,
    Phone,
    AskAi,
    Cancel,
}

#[derive(Debug, Clone, Copy)]
pub struct RecordRegionResult {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub format: crate::widgets::screen_recorder::RecordFormat,
}

static RECORD_REGION_RESULT: OnceLock<Mutex<Option<RecordRegionResult>>> = OnceLock::new();

pub fn take_record_region_result() -> Option<RecordRegionResult> {
    RECORD_REGION_RESULT
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()?
        .take()
}

struct SnipSession {
    notch_hwnd: usize,
    overlay_hwnd: usize,
    mode: SnipMode,
    phase: SnipPhase,
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
    orig_bmp: usize,
    dim_bmp: usize,
    orig_bits: Vec<u32>,
    dragging: bool,
    drawing_ann: bool,
    start: (i32, i32),
    cur: (i32, i32),
    sel_rect: (i32, i32, i32, i32),
    active_tool: SnipTool,
    annotations: Vec<SnipAnnotation>,
    active_ann: Option<SnipAnnotation>,
    hover_btn: Option<usize>,
    buttons: Vec<(RECT, &'static str, ToolbarCmd)>,
    result: Option<SnipOutcome>,
}

static SNIP_STATE: OnceLock<Arc<Mutex<Option<SnipSession>>>> = OnceLock::new();
static SNIP_CLASS_REG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn state_lock() -> &'static Arc<Mutex<Option<SnipSession>>> {
    SNIP_STATE.get_or_init(|| Arc::new(Mutex::new(None)))
}

pub fn is_snip_active() -> bool {
    state_lock()
        .lock()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .map(|s| unsafe { IsWindow(Some(HWND(s.overlay_hwnd as _))).as_bool() })
        })
        .unwrap_or(false)
}

pub fn take_snip_result() -> Option<SnipOutcome> {
    let mut g = state_lock().lock().ok()?;
    let res = g.as_mut()?.result.take();
    if res.is_some() {
        cleanup_bitmaps(g.as_mut());
        *g = None;
    }
    res
}

fn cleanup_bitmaps(sess_opt: Option<&mut SnipSession>) {
    if let Some(s) = sess_opt {
        unsafe {
            if s.orig_bmp != 0 {
                let _ = DeleteObject(HBITMAP(s.orig_bmp as _).into());
                s.orig_bmp = 0;
            }
            if s.dim_bmp != 0 {
                let _ = DeleteObject(HBITMAP(s.dim_bmp as _).into());
                s.dim_bmp = 0;
            }
        }
    }
}

pub fn start_screen_snip(notch_hwnd: HWND) {
    start_screen_snip_mode(notch_hwnd, SnipMode::AskAi);
}

pub fn start_screen_snip_mode(notch_hwnd: HWND, mode: SnipMode) {
    if is_snip_active() {
        return;
    }

    unsafe {
        let _ = ShowWindow(notch_hwnd, SW_HIDE);
        std::thread::sleep(std::time::Duration::from_millis(45));

        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(640);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(360);

        let hdc_screen = GetDC(None);
        let hdc_orig = CreateCompatibleDC(Some(hdc_screen));
        let orig_bmp = CreateCompatibleBitmap(hdc_screen, vw, vh);
        let old_orig = SelectObject(hdc_orig, orig_bmp.into());

        let blt_ok = BitBlt(hdc_orig, 0, 0, vw, vh, Some(hdc_screen), vx, vy, SRCCOPY).is_ok();
        if !blt_ok {
            let dark_br = CreateSolidBrush(COLORREF(0x001E1915));
            let r = RECT {
                left: 0,
                top: 0,
                right: vw,
                bottom: vh,
            };
            FillRect(hdc_orig, &r, dark_br);
            let _ = DeleteObject(dark_br.into());
            logger::warn("[snip] BitBlt(screen) failed; using fallback backdrop for snip overlay");
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: vw,
                biHeight: -vh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        // Read crisp top-down BGRA pixels into memory once so software annotations + PNG export share the exact buffer.
        let mut orig_bits = vec![0u32; (vw as usize) * (vh as usize)];
        let _ = GetDIBits(
            hdc_orig,
            orig_bmp,
            0,
            vh as u32,
            Some(orig_bits.as_mut_ptr() as *mut _),
            &mut bmi.clone(),
            DIB_RGB_COLORS,
        );
        for px in orig_bits.iter_mut() {
            *px |= 0xFF00_0000;
        }

        // Build dimmed 32-bit DIB copy for outer darkened scrim.
        let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let dim_bmp = CreateDIBSection(
            Some(hdc_screen),
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            None,
            0,
        )
        .unwrap_or_default();

        if !dim_bmp.is_invalid() && !bits_ptr.is_null() {
            let px_slice =
                std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (vw * vh) as usize);
            for (dst, &src) in px_slice.iter_mut().zip(orig_bits.iter()) {
                let r = ((src >> 16) & 0xFF) * 42 / 100;
                let g = ((src >> 8) & 0xFF) * 42 / 100;
                let b = (src & 0xFF) * 42 / 100;
                *dst = 0xFF00_0000 | (r << 16) | (g << 8) | b;
            }
        }

        SelectObject(hdc_orig, old_orig);
        let _ = DeleteDC(hdc_orig);
        let _ = ReleaseDC(None, hdc_screen);

        let Ok(hinst) = GetModuleHandleW(None) else {
            let _ = DeleteObject(orig_bmp.into());
            let _ = DeleteObject(dim_bmp.into());
            let _ = ShowWindow(notch_hwnd, SW_SHOWNA);
            return;
        };

        let cls_w: Vec<u16> = "MyNotchSnipOverlay\0".encode_utf16().collect();
        if !SNIP_CLASS_REG.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(snip_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
        }

        if let Ok(mut g) = state_lock().lock() {
            cleanup_bitmaps(g.as_mut());
            *g = Some(SnipSession {
                notch_hwnd: notch_hwnd.0 as usize,
                overlay_hwnd: 0,
                mode,
                phase: SnipPhase::Selecting,
                vx,
                vy,
                vw,
                vh,
                orig_bmp: orig_bmp.0 as usize,
                dim_bmp: dim_bmp.0 as usize,
                orig_bits,
                dragging: false,
                drawing_ann: false,
                start: (0, 0),
                cur: (0, 0),
                sel_rect: (0, 0, 0, 0),
                active_tool: SnipTool::Arrow,
                annotations: Vec::new(),
                active_ann: None,
                hover_btn: None,
                buttons: Vec::new(),
                result: None,
            });
        }

        let title_w: Vec<u16> = "Nens Screen Snip\0".encode_utf16().collect();
        match CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_VISIBLE,
            vx,
            vy,
            vw,
            vh,
            None,
            None,
            Some(hinst.into()),
            None,
        ) {
            Ok(hwnd) => {
                if let Ok(mut g) = state_lock().lock() {
                    if let Some(s) = g.as_mut() {
                        s.overlay_hwnd = hwnd.0 as usize;
                    }
                }
                let _ = SetForegroundWindow(hwnd);
                logger::event(&format!(
                    "[snip] launched {:?} overlay ({vw}x{vh} at {vx},{vy})",
                    mode
                ));
            }
            Err(e) => {
                logger::error(&format!("[snip] CreateWindowExW failed: {e}"));
                if let Ok(mut g) = state_lock().lock() {
                    cleanup_bitmaps(g.as_mut());
                    *g = None;
                }
                let _ = ShowWindow(notch_hwnd, SW_SHOWNA);
            }
        }
    }
}

fn build_toolbar_buttons(sel: (i32, i32, i32, i32), vw: i32, vh: i32) -> Vec<(RECT, &'static str, ToolbarCmd)> {
    let items: [(&str, i32, ToolbarCmd); 11] = [
        ("Arrow", 56, ToolbarCmd::Tool(SnipTool::Arrow)),
        ("Rect", 48, ToolbarCmd::Tool(SnipTool::Rect)),
        ("HiLite", 56, ToolbarCmd::Tool(SnipTool::Highlight)),
        ("Blur", 48, ToolbarCmd::Tool(SnipTool::Blur)),
        ("Pen", 44, ToolbarCmd::Tool(SnipTool::Pen)),
        ("Undo", 48, ToolbarCmd::Undo),
        ("Copy", 52, ToolbarCmd::Copy),
        ("Save", 50, ToolbarCmd::Save),
        ("Phone", 56, ToolbarCmd::Phone),
        ("Ask AI", 62, ToolbarCmd::AskAi),
        ("Esc", 38, ToolbarCmd::Cancel),
    ];
    let gap = 4;
    let pad = 8;
    let total_w: i32 = items.iter().map(|i| i.1).sum::<i32>() + gap * (items.len() as i32 - 1) + pad * 2;
    let bar_h = 34;

    let (l, t, r, b) = sel;
    let bar_x = (l + ((r - l) - total_w) / 2).clamp(10, (vw - total_w - 10).max(10));
    let bar_y = if b + bar_h + 12 <= vh - 8 {
        b + 10
    } else if t - bar_h - 10 >= 8 {
        t - bar_h - 10
    } else {
        (b - bar_h - 10).clamp(8, (vh - bar_h - 8).max(8))
    };

    let mut cx = bar_x + pad;
    let mut out = Vec::with_capacity(items.len());
    for (label, w, cmd) in items {
        out.push((
            RECT {
                left: cx,
                top: bar_y + 4,
                right: cx + w,
                bottom: bar_y + bar_h - 4,
            },
            label,
            cmd,
        ));
        cx += w + gap;
    }
    out
}

fn pt_in_rect(x: i32, y: i32, r: &RECT) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

fn pt_in_sel(x: i32, y: i32, sel: (i32, i32, i32, i32)) -> bool {
    x >= sel.0 && x <= sel.2 && y >= sel.1 && y <= sel.3
}

unsafe extern "system" fn snip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => LRESULT(0),
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            if vk == 0x1B {
                finish_outcome(hwnd, SnipOutcome::Cancelled);
                return LRESULT(0);
            }

            let in_annot = state_lock()
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|s| s.phase == SnipPhase::Annotating))
                .unwrap_or(false);

            if in_annot {
                if ctrl_down && vk == b'Z' as u32 {
                    if let Ok(mut g) = state_lock().lock() {
                        if let Some(s) = g.as_mut() {
                            s.annotations.pop();
                        }
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                } else if vk == 0x0D || (ctrl_down && vk == b'C' as u32) {
                    if let Some(att) = export_annotated_png() {
                        finish_outcome(hwnd, SnipOutcome::CopyImage(att));
                    }
                } else if ctrl_down && vk == b'S' as u32 {
                    if let Some(att) = export_annotated_png() {
                        finish_outcome(hwnd, SnipOutcome::SavePng(att));
                    }
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            finish_outcome(hwnd, SnipOutcome::Cancelled);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;

            let mut toolbar_cmd: Option<ToolbarCmd> = None;
            let mut need_capture = false;
            if let Ok(mut g) = state_lock().lock() {
                if let Some(s) = g.as_mut() {
                    if s.phase == SnipPhase::Annotating {
                        if let Some((_, _, cmd)) = s.buttons.iter().find(|(r, _, _)| pt_in_rect(x, y, r)) {
                            toolbar_cmd = Some(*cmd);
                        } else if pt_in_sel(x, y, s.sel_rect) {
                            let rx = x - s.sel_rect.0;
                            let ry = y - s.sel_rect.1;
                            s.drawing_ann = true;
                            s.active_ann = Some(match s.active_tool {
                                SnipTool::Arrow => SnipAnnotation::Arrow { x0: rx, y0: ry, x1: rx, y1: ry },
                                SnipTool::Rect => SnipAnnotation::Rect { x0: rx, y0: ry, x1: rx, y1: ry },
                                SnipTool::Highlight => SnipAnnotation::Highlight { x0: rx, y0: ry, x1: rx, y1: ry },
                                SnipTool::Blur => SnipAnnotation::Blur { x0: rx, y0: ry, x1: rx, y1: ry },
                                SnipTool::Pen => SnipAnnotation::Pen { points: vec![(rx, ry)] },
                            });
                            need_capture = true;
                        } else {
                            // Start a fresh selection drag outside existing box
                            s.phase = SnipPhase::Selecting;
                            s.annotations.clear();
                            s.active_ann = None;
                            s.buttons.clear();
                            s.dragging = true;
                            s.start = (x, y);
                            s.cur = (x, y);
                            need_capture = true;
                        }
                    } else {
                        s.dragging = true;
                        s.start = (x, y);
                        s.cur = (x, y);
                        need_capture = true;
                    }
                }
            }

            if let Some(cmd) = toolbar_cmd {
                handle_toolbar_command(hwnd, cmd);
                return LRESULT(0);
            }

            if need_capture {
                SetCapture(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut dirty = false;
            if let Ok(mut g) = state_lock().lock() {
                if let Some(s) = g.as_mut() {
                    if s.phase == SnipPhase::Selecting && s.dragging {
                        s.cur = (x, y);
                        dirty = true;
                    } else if s.phase == SnipPhase::Annotating {
                        if s.drawing_ann {
                            let cw = (s.sel_rect.2 - s.sel_rect.0).max(1);
                            let ch = (s.sel_rect.3 - s.sel_rect.1).max(1);
                            let rx = (x - s.sel_rect.0).clamp(0, cw - 1);
                            let ry = (y - s.sel_rect.1).clamp(0, ch - 1);
                            if let Some(ann) = s.active_ann.as_mut() {
                                match ann {
                                    SnipAnnotation::Arrow { x1, y1, .. }
                                    | SnipAnnotation::Rect { x1, y1, .. }
                                    | SnipAnnotation::Highlight { x1, y1, .. }
                                    | SnipAnnotation::Blur { x1, y1, .. } => {
                                        *x1 = rx;
                                        *y1 = ry;
                                    }
                                    SnipAnnotation::Pen { points } => {
                                        if points.last().copied() != Some((rx, ry)) {
                                            points.push((rx, ry));
                                        }
                                    }
                                }
                                dirty = true;
                            }
                        } else {
                            let next_hov = s.buttons.iter().position(|(r, _, _)| pt_in_rect(x, y, r));
                            if next_hov != s.hover_btn {
                                s.hover_btn = next_hov;
                                dirty = true;
                            }
                        }
                    }
                }
            }
            if dirty {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let _ = ReleaseCapture();

            let (mode, phase, was_drawing_ann) = state_lock()
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|s| (s.mode, s.phase, s.drawing_ann)))
                .unwrap_or((SnipMode::AskAi, SnipPhase::Selecting, false));

            if phase == SnipPhase::Annotating {
                if was_drawing_ann {
                    if let Ok(mut g) = state_lock().lock() {
                        if let Some(s) = g.as_mut() {
                            s.drawing_ann = false;
                            if let Some(ann) = s.active_ann.take() {
                                s.annotations.push(ann);
                            }
                        }
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return LRESULT(0);
            }

            match mode {
                SnipMode::AskAi => {
                    let mut entered_annot = false;
                    if let Ok(mut g) = state_lock().lock() {
                        if let Some(s) = g.as_mut() {
                            s.dragging = false;
                            let l = s.start.0.min(x).clamp(0, s.vw);
                            let t = s.start.1.min(y).clamp(0, s.vh);
                            let r = s.start.0.max(x).clamp(0, s.vw);
                            let b = s.start.1.max(y).clamp(0, s.vh);
                            if (r - l) >= 12 && (b - t) >= 12 {
                                s.sel_rect = (l, t, r, b);
                                s.phase = SnipPhase::Annotating;
                                s.buttons = build_toolbar_buttons(s.sel_rect, s.vw, s.vh);
                                entered_annot = true;
                            }
                        }
                    }
                    if entered_annot {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    } else {
                        finish_outcome(hwnd, SnipOutcome::Cancelled);
                    }
                }
                SnipMode::Ocr => {
                    let bgra = crop_selection_to_bgra(x, y);
                    finish_ocr(hwnd, bgra);
                }
                SnipMode::RecordRegionGif | SnipMode::RecordRegionMp4 => {
                    let fmt = if mode == SnipMode::RecordRegionGif {
                        crate::widgets::screen_recorder::RecordFormat::Gif
                    } else {
                        crate::widgets::screen_recorder::RecordFormat::Mp4
                    };
                    finish_record_region(hwnd, x, y, fmt);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            paint_overlay(hdc);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle_toolbar_command(hwnd: HWND, cmd: ToolbarCmd) {
    match cmd {
        ToolbarCmd::Tool(tool) => {
            if let Ok(mut g) = state_lock().lock() {
                if let Some(s) = g.as_mut() {
                    s.active_tool = tool;
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        ToolbarCmd::Undo => {
            if let Ok(mut g) = state_lock().lock() {
                if let Some(s) = g.as_mut() {
                    s.annotations.pop();
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        ToolbarCmd::Copy => {
            if let Some(att) = export_annotated_png() {
                finish_outcome(hwnd, SnipOutcome::CopyImage(att));
            }
        }
        ToolbarCmd::Save => {
            if let Some(att) = export_annotated_png() {
                finish_outcome(hwnd, SnipOutcome::SavePng(att));
            }
        }
        ToolbarCmd::Phone => {
            if let Some(att) = export_annotated_png() {
                finish_outcome(hwnd, SnipOutcome::SendToPhone(att));
            }
        }
        ToolbarCmd::AskAi => {
            if let Some(att) = export_annotated_png() {
                finish_outcome(hwnd, SnipOutcome::AskAi(att));
            }
        }
        ToolbarCmd::Cancel => {
            finish_outcome(hwnd, SnipOutcome::Cancelled);
        }
    }
}

unsafe fn paint_overlay(hdc: HDC) {
    let Ok(g) = state_lock().lock() else { return };
    let Some(s) = g.as_ref() else { return };

    let back_dc = CreateCompatibleDC(Some(hdc));
    let back_bmp = CreateCompatibleBitmap(hdc, s.vw, s.vh);
    let old_back = SelectObject(back_dc, back_bmp.into());

    // 1. Base dimmed screenshot
    let src_dc = CreateCompatibleDC(Some(hdc));
    if s.dim_bmp != 0 {
        let old_src = SelectObject(src_dc, HBITMAP(s.dim_bmp as _).into());
        let _ = BitBlt(back_dc, 0, 0, s.vw, s.vh, Some(src_dc), 0, 0, SRCCOPY);
        SelectObject(src_dc, old_src);
    }

    // 2. Highlighted region + live software-composited annotations
    let (has_sel, l, t, r, b) = if s.phase == SnipPhase::Annotating {
        (true, s.sel_rect.0, s.sel_rect.1, s.sel_rect.2, s.sel_rect.3)
    } else if s.dragging {
        let l = s.start.0.min(s.cur.0).clamp(0, s.vw);
        let t = s.start.1.min(s.cur.1).clamp(0, s.vh);
        let r = s.start.0.max(s.cur.0).clamp(0, s.vw);
        let b = s.start.1.max(s.cur.1).clamp(0, s.vh);
        (true, l, t, r, b)
    } else {
        (false, 0, 0, 0, 0)
    };

    if has_sel {
        let rw = r - l;
        let rh = b - t;

        if rw > 2 && rh > 2 {
            if s.phase == SnipPhase::Annotating && !s.orig_bits.is_empty() {
                let comp = render_annotations_onto_crop(
                    &s.orig_bits,
                    s.vw,
                    l,
                    t,
                    rw,
                    rh,
                    &s.annotations,
                    s.active_ann.as_ref(),
                );
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: rw,
                        biHeight: -rh,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let _ = SetDIBitsToDevice(
                    back_dc,
                    l,
                    t,
                    rw as u32,
                    rh as u32,
                    0,
                    0,
                    0,
                    rh as u32,
                    comp.as_ptr() as *const _,
                    &bmi,
                    DIB_RGB_COLORS,
                );
            } else if s.orig_bmp != 0 {
                let old_src = SelectObject(src_dc, HBITMAP(s.orig_bmp as _).into());
                let _ = BitBlt(back_dc, l, t, rw, rh, Some(src_dc), l, t, SRCCOPY);
                SelectObject(src_dc, old_src);
            }
        }

        let frame_col = match s.mode {
            SnipMode::Ocr => COLORREF(0x005EC522),
            SnipMode::RecordRegionGif | SnipMode::RecordRegionMp4 => COLORREF(0x005E3FF4),
            SnipMode::AskAi => COLORREF(0x00F8BD38),
        };
        let pen = CreatePen(PS_SOLID, 2, frame_col);
        let old_pen = SelectObject(back_dc, pen.into());
        let null_br = windows::Win32::Graphics::Gdi::GetStockObject(
            windows::Win32::Graphics::Gdi::NULL_BRUSH,
        );
        let old_br = SelectObject(back_dc, null_br);
        let _ = windows::Win32::Graphics::Gdi::Rectangle(back_dc, l, t, r, b);
        SelectObject(back_dc, old_br);
        SelectObject(back_dc, old_pen);
        let _ = DeleteObject(pen.into());

        // Corner handles for crisp Lightshot look
        for (hx, hy) in [(l, t), (r, t), (l, b), (r, b)] {
            let hb = CreateSolidBrush(frame_col);
            let hr = RECT {
                left: hx - 3,
                top: hy - 3,
                right: hx + 4,
                bottom: hy + 4,
            };
            FillRect(back_dc, &hr, hb);
            let _ = DeleteObject(hb.into());
        }

        let badge_y = if t >= 34 {
            t - 30
        } else {
            (b + 8).min(s.vh - 28)
        };
        let badge_r = RECT {
            left: l,
            top: badge_y,
            right: (l + 150).min(s.vw),
            bottom: badge_y + 24,
        };
        draw_pill_label(back_dc, badge_r, &format!("{rw} × {rh} px"));
    }

    // 3. Top instruction pill or OLED Lightshot floating toolbar
    if s.phase == SnipPhase::Annotating && !s.buttons.is_empty() {
        let first_r = s.buttons[0].0;
        let last_r = s.buttons[s.buttons.len() - 1].0;
        let bar_r = RECT {
            left: first_r.left - 8,
            top: first_r.top - 4,
            right: last_r.right + 8,
            bottom: first_r.bottom + 4,
        };
        let bg = CreateSolidBrush(COLORREF(0x00141212)); // #121214 matte OLED
        let border = CreatePen(PS_SOLID, 1, COLORREF(0x0034302E));
        let ob = SelectObject(back_dc, bg.into());
        let op = SelectObject(back_dc, border.into());
        let _ = RoundRect(back_dc, bar_r.left, bar_r.top, bar_r.right, bar_r.bottom, 16, 16);
        SelectObject(back_dc, ob);
        SelectObject(back_dc, op);
        let _ = DeleteObject(bg.into());
        let _ = DeleteObject(border.into());

        for (idx, (br_rect, label, cmd)) in s.buttons.iter().enumerate() {
            let selected = matches!(cmd, ToolbarCmd::Tool(t) if *t == s.active_tool);
            let hovered = s.hover_btn == Some(idx);
            let is_primary = matches!(cmd, ToolbarCmd::AskAi | ToolbarCmd::Copy);
            let fill_c = if selected {
                COLORREF(0x00F8BD38) // #38BDF8 sky cyan in COLORREF 0x00BBGGRR
            } else if is_primary && hovered {
                COLORREF(0x00664B20)
            } else if is_primary {
                COLORREF(0x00443218)
            } else if hovered {
                COLORREF(0x002B2726)
            } else {
                COLORREF(0x001D1A1A)
            };
            let btn_br = CreateSolidBrush(fill_c);
            let btn_pen = CreatePen(PS_SOLID, 1, if selected { fill_c } else { COLORREF(0x00322E2C) });
            let o1 = SelectObject(back_dc, btn_br.into());
            let o2 = SelectObject(back_dc, btn_pen.into());
            let _ = RoundRect(back_dc, br_rect.left, br_rect.top, br_rect.right, br_rect.bottom, 10, 10);
            SelectObject(back_dc, o1);
            SelectObject(back_dc, o2);
            let _ = DeleteObject(btn_br.into());
            let _ = DeleteObject(btn_pen.into());

            let txt_col = if selected {
                COLORREF(0x00080808)
            } else {
                COLORREF(0x00F4F4F5)
            };
            draw_button_text(back_dc, *br_rect, label, txt_col);
        }

        let hint_x = (s.vw / 2) - 245;
        draw_pill_label(
            back_dc,
            RECT {
                left: hint_x,
                top: 22,
                right: hint_x + 490,
                bottom: 52,
            },
            "Drag inside box to annotate  •  Enter Copy  •  Ctrl+S Save  •  Ctrl+Z Undo  •  Esc Cancel",
        );
    } else {
        let hint_x = (s.vw / 2) - 220;
        let hint_r = RECT {
            left: hint_x,
            top: 26,
            right: hint_x + 440,
            bottom: 58,
        };
        let hint_text = match s.mode {
            SnipMode::AskAi => "Drag region to snip & annotate  •  Esc to cancel",
            SnipMode::Ocr => "Drag region for Screen OCR (AR + EN / AI Vision)  •  Esc to cancel",
            SnipMode::RecordRegionGif => "Drag screen region to record Animated GIF  •  Esc to cancel",
            SnipMode::RecordRegionMp4 => "Drag screen region to record H.264 MP4  •  Esc to cancel",
        };
        draw_pill_label(back_dc, hint_r, hint_text);
    }

    let _ = DeleteDC(src_dc);
    let _ = BitBlt(hdc, 0, 0, s.vw, s.vh, Some(back_dc), 0, 0, SRCCOPY);
    SelectObject(back_dc, old_back);
    let _ = DeleteObject(back_bmp.into());
    let _ = DeleteDC(back_dc);
}

unsafe fn draw_button_text(hdc: HDC, mut r: RECT, text: &str, col: COLORREF) {
    let fam: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
    let font = CreateFontW(
        -12,
        0,
        0,
        0,
        600,
        0,
        0,
        0,
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        PCWSTR(fam.as_ptr()),
    );
    let old_f = SelectObject(hdc, font.into());
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, col);
    let mut wtxt: Vec<u16> = text.encode_utf16().collect();
    DrawTextW(hdc, &mut wtxt, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    SelectObject(hdc, old_f);
    let _ = DeleteObject(font.into());
}

unsafe fn draw_pill_label(hdc: HDC, r: RECT, text: &str) {
    let br = CreateSolidBrush(COLORREF(0x00141212));
    let pen = CreatePen(PS_SOLID, 1, COLORREF(0x00383330));
    let old_br = SelectObject(hdc, br.into());
    let old_pen = SelectObject(hdc, pen.into());
    let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, 16, 16);
    SelectObject(hdc, old_br);
    SelectObject(hdc, old_pen);
    let _ = DeleteObject(br.into());
    let _ = DeleteObject(pen.into());
    draw_button_text(hdc, r, text, COLORREF(0x00F5F2F0));
}

pub fn render_annotations_onto_crop(
    orig_bits: &[u32],
    stride_w: i32,
    l: i32,
    t: i32,
    cw: i32,
    ch: i32,
    annotations: &[SnipAnnotation],
    active: Option<&SnipAnnotation>,
) -> Vec<u32> {
    let w = cw.max(1) as usize;
    let h = ch.max(1) as usize;
    let mut out = vec![0xFF00_0000u32; w * h];
    let sw = stride_w.max(1) as usize;
    for row in 0..h {
        let sy = (t + row as i32).max(0) as usize;
        let src_start = sy.saturating_mul(sw).saturating_add(l.max(0) as usize);
        if src_start + w <= orig_bits.len() {
            out[row * w..(row + 1) * w].copy_from_slice(&orig_bits[src_start..src_start + w]);
        }
    }

    for ann in annotations.iter().chain(active.into_iter()) {
        apply_annotation(&mut out, cw, ch, ann);
    }
    out
}

fn apply_annotation(buf: &mut [u32], w: i32, h: i32, ann: &SnipAnnotation) {
    match ann {
        SnipAnnotation::Blur { x0, y0, x1, y1 } => {
            let bl = (*x0).min(*x1).clamp(0, w - 1);
            let bt = (*y0).min(*y1).clamp(0, h - 1);
            let br = (*x0).max(*x1).clamp(0, w - 1);
            let bb = (*y0).max(*y1).clamp(0, h - 1);
            let block = 10;
            let mut by = bt;
            while by <= bb {
                let mut bx = bl;
                while bx <= br {
                    let bx2 = (bx + block - 1).min(br);
                    let by2 = (by + block - 1).min(bb);
                    let (mut sr, mut sg, mut sb, mut cnt) = (0u64, 0u64, 0u64, 0u64);
                    for py in by..=by2 {
                        for px in bx..=bx2 {
                            let c = buf[(py * w + px) as usize];
                            sr += ((c >> 16) & 0xFF) as u64;
                            sg += ((c >> 8) & 0xFF) as u64;
                            sb += (c & 0xFF) as u64;
                            cnt += 1;
                        }
                    }
                    if cnt > 0 {
                        let avg = 0xFF00_0000
                            | (((sr / cnt) as u32) << 16)
                            | (((sg / cnt) as u32) << 8)
                            | ((sb / cnt) as u32);
                        for py in by..=by2 {
                            for px in bx..=bx2 {
                                buf[(py * w + px) as usize] = avg;
                            }
                        }
                    }
                    bx += block;
                }
                by += block;
            }
        }
        SnipAnnotation::Highlight { x0, y0, x1, y1 } => {
            let hl = (*x0).min(*x1).clamp(0, w - 1);
            let ht = (*y0).min(*y1).clamp(0, h - 1);
            let hr = (*x0).max(*x1).clamp(0, w - 1);
            let hb = (*y0).max(*y1).clamp(0, h - 1);
            // Warm yellow highlighter (#FACC15 @ 42% alpha)
            for py in ht..=hb {
                for px in hl..=hr {
                    blend_pixel(&mut buf[(py * w + px) as usize], 250, 204, 21, 0.42);
                }
            }
        }
        SnipAnnotation::Rect { x0, y0, x1, y1 } => {
            let rl = (*x0).min(*x1).clamp(0, w - 1);
            let rt = (*y0).min(*y1).clamp(0, h - 1);
            let rr = (*x0).max(*x1).clamp(0, w - 1);
            let rb = (*y0).max(*y1).clamp(0, h - 1);
            let col = 0xFFFF_3F5Eu32; // #FF3F5E crisp coral-red
            draw_thick_line(buf, w, h, rl, rt, rr, rt, 2, col);
            draw_thick_line(buf, w, h, rl, rb, rr, rb, 2, col);
            draw_thick_line(buf, w, h, rl, rt, rl, rb, 2, col);
            draw_thick_line(buf, w, h, rr, rt, rr, rb, 2, col);
        }
        SnipAnnotation::Arrow { x0, y0, x1, y1 } => {
            let col = 0xFFFF_3F5Eu32;
            draw_thick_line(buf, w, h, *x0, *y0, *x1, *y1, 2, col);
            let dx = (*x1 - *x0) as f32;
            let dy = (*y1 - *y0) as f32;
            let len = (dx * dx + dy * dy).sqrt();
            if len >= 4.0 {
                let ux = dx / len;
                let uy = dy / len;
                let px = -uy;
                let py = ux;
                let head = 13.0f32;
                let wing = 6.5f32;
                let ax = *x1 as f32 - ux * head + px * wing;
                let ay = *y1 as f32 - uy * head + py * wing;
                let bx = *x1 as f32 - ux * head - px * wing;
                let by = *y1 as f32 - uy * head - py * wing;
                draw_thick_line(buf, w, h, *x1, *y1, ax.round() as i32, ay.round() as i32, 2, col);
                draw_thick_line(buf, w, h, *x1, *y1, bx.round() as i32, by.round() as i32, 2, col);
            }
        }
        SnipAnnotation::Pen { points } => {
            let col = 0xFF38_BDF8u32; // #38BDF8 sky blue
            if points.len() == 1 {
                paint_disc(buf, w, h, points[0].0, points[0].1, 2, col);
            } else {
                for seg in points.windows(2) {
                    draw_thick_line(buf, w, h, seg[0].0, seg[0].1, seg[1].0, seg[1].1, 2, col);
                }
            }
        }
    }
}

fn blend_pixel(dst: &mut u32, r: u32, g: u32, b: u32, alpha: f32) {
    let dr = ((*dst >> 16) & 0xFF) as f32;
    let dg = ((*dst >> 8) & 0xFF) as f32;
    let db = (*dst & 0xFF) as f32;
    let nr = (dr * (1.0 - alpha) + r as f32 * alpha).round().clamp(0.0, 255.0) as u32;
    let ng = (dg * (1.0 - alpha) + g as f32 * alpha).round().clamp(0.0, 255.0) as u32;
    let nb = (db * (1.0 - alpha) + b as f32 * alpha).round().clamp(0.0, 255.0) as u32;
    *dst = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
}

fn paint_disc(buf: &mut [u32], w: i32, h: i32, cx: i32, cy: i32, radius: i32, col: u32) {
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= radius * radius {
                let px = cx + dx;
                let py = cy + dy;
                if px >= 0 && px < w && py >= 0 && py < h {
                    buf[(py * w + px) as usize] = col;
                }
            }
        }
    }
}

fn draw_thick_line(
    buf: &mut [u32],
    w: i32,
    h: i32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: i32,
    col: u32,
) {
    let dx = (x1 - x0).abs();
    let dy = (y1 - y0).abs();
    let steps = dx.max(dy).max(1);
    for i in 0..=steps {
        let fx = x0 + (x1 - x0) * i / steps;
        let fy = y0 + (y1 - y0) * i / steps;
        paint_disc(buf, w, h, fx, fy, radius, col);
    }
}

unsafe fn export_annotated_png() -> Option<ImageAttachment> {
    let (cw, ch, comp) = {
        let g = state_lock().lock().ok()?;
        let s = g.as_ref()?;
        let (l, t, r, b) = s.sel_rect;
        let cw = r - l;
        let ch = b - t;
        if cw < 10 || ch < 10 || s.orig_bits.is_empty() {
            return None;
        }
        let comp = render_annotations_onto_crop(
            &s.orig_bits,
            s.vw,
            l,
            t,
            cw,
            ch,
            &s.annotations,
            None,
        );
        (cw, ch, comp)
    };

    let hdc_screen = GetDC(None);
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
    let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let hbm = CreateDIBSection(Some(hdc_screen), &bmi, DIB_RGB_COLORS, &mut ptr, None, 0).ok()?;
    if !ptr.is_null() {
        std::ptr::copy_nonoverlapping(comp.as_ptr(), ptr as *mut u32, comp.len());
    }
    let _ = ReleaseDC(None, hdc_screen);
    let mut att = clipboard::encode_hbitmap_to_png(hbm);
    let _ = DeleteObject(hbm.into());
    if let Some(a) = &mut att {
        a.label = format!("snip ({cw}×{ch})");
        logger::event(&format!(
            "[snip] exported annotated PNG {cw}x{ch} ({} bytes)",
            a.bytes.len()
        ));
    }
    att
}

unsafe fn crop_selection_bitmap(end_x: i32, end_y: i32) -> Option<(HBITMAP, i32, i32)> {
    let (vw, vh, l, t, r, b, orig_bmp_raw) = {
        let g = state_lock().lock().ok()?;
        let s = g.as_ref()?;
        let l = s.start.0.min(end_x).clamp(0, s.vw);
        let t = s.start.1.min(end_y).clamp(0, s.vh);
        let r = s.start.0.max(end_x).clamp(0, s.vw);
        let b = s.start.1.max(end_y).clamp(0, s.vh);
        (s.vw, s.vh, l, t, r, b, s.orig_bmp)
    };
    let cw = r - l;
    let ch = b - t;
    if cw < 10 || ch < 10 || orig_bmp_raw == 0 || cw > vw || ch > vh {
        return None;
    }

    let hdc_screen = GetDC(None);
    let src_dc = CreateCompatibleDC(Some(hdc_screen));
    let dst_dc = CreateCompatibleDC(Some(hdc_screen));
    let crop_bmp = CreateCompatibleBitmap(hdc_screen, cw, ch);
    let old_src = SelectObject(src_dc, HBITMAP(orig_bmp_raw as _).into());
    let old_dst = SelectObject(dst_dc, crop_bmp.into());
    let _ = BitBlt(dst_dc, 0, 0, cw, ch, Some(src_dc), l, t, SRCCOPY);
    SelectObject(src_dc, old_src);
    SelectObject(dst_dc, old_dst);
    let _ = DeleteDC(src_dc);
    let _ = DeleteDC(dst_dc);
    let _ = ReleaseDC(None, hdc_screen);
    Some((crop_bmp, cw, ch))
}

unsafe fn crop_selection_to_bgra(end_x: i32, end_y: i32) -> Option<(u32, u32, Vec<u8>)> {
    let (crop_bmp, cw, ch) = crop_selection_bitmap(end_x, end_y)?;
    let hdc = GetDC(None);
    let mut bmi = BITMAPINFO {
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
    let mut buf = vec![0u8; (cw * ch * 4) as usize];
    let lines = GetDIBits(
        hdc,
        crop_bmp,
        0,
        ch as u32,
        Some(buf.as_mut_ptr() as *mut _),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    let _ = ReleaseDC(None, hdc);
    let _ = DeleteObject(crop_bmp.into());
    if lines <= 0 {
        None
    } else {
        Some((cw as u32, ch as u32, buf))
    }
}

unsafe fn finish_outcome(overlay_hwnd: HWND, outcome: SnipOutcome) {
    let notch_raw = if let Ok(mut g) = state_lock().lock() {
        if let Some(s) = g.as_mut() {
            s.result = Some(outcome);
            s.notch_hwnd
        } else {
            0
        }
    } else {
        0
    };

    let _ = DestroyWindow(overlay_hwnd);
    let notch = HWND(notch_raw as _);
    if !notch.is_invalid() {
        let _ = PostMessageW(Some(notch), WM_APP_SNIP_DONE, WPARAM(0), LPARAM(0));
    }
}

unsafe fn finish_ocr(overlay_hwnd: HWND, bgra_opt: Option<(u32, u32, Vec<u8>)>) {
    let notch_raw = if let Ok(mut g) = state_lock().lock() {
        let n = g.as_ref().map(|s| s.notch_hwnd).unwrap_or(0);
        cleanup_bitmaps(g.as_mut());
        *g = None;
        n
    } else {
        0
    };

    let _ = DestroyWindow(overlay_hwnd);
    let notch = HWND(notch_raw as _);
    if !notch.is_invalid() {
        let _ = ShowWindow(notch, SW_SHOWNA);
        if let Some((w, h, buf)) = bgra_opt {
            ocr::spawn_offline_ocr_bgra(notch_raw, w, h, buf);
        }
    }
}

unsafe fn finish_record_region(
    overlay_hwnd: HWND,
    end_x: i32,
    end_y: i32,
    format: crate::widgets::screen_recorder::RecordFormat,
) {
    let (notch_raw, rect_opt) = if let Ok(mut g) = state_lock().lock() {
        let res = if let Some(s) = g.as_ref() {
            let l = s.start.0.min(end_x).clamp(0, s.vw);
            let t = s.start.1.min(end_y).clamp(0, s.vh);
            let r = s.start.0.max(end_x).clamp(0, s.vw);
            let b = s.start.1.max(end_y).clamp(0, s.vh);
            let rw = r - l;
            let rh = b - t;
            if rw >= 32 && rh >= 32 {
                Some(RecordRegionResult {
                    x: s.vx + l,
                    y: s.vy + t,
                    w: rw,
                    h: rh,
                    format,
                })
            } else {
                None
            }
        } else {
            None
        };
        let n = g.as_ref().map(|s| s.notch_hwnd).unwrap_or(0);
        cleanup_bitmaps(g.as_mut());
        *g = None;
        (n, res)
    } else {
        (0, None)
    };

    let _ = DestroyWindow(overlay_hwnd);
    let notch = HWND(notch_raw as _);
    if !notch.is_invalid() {
        let _ = ShowWindow(notch, SW_SHOWNA);
        if let Some(rr) = rect_opt {
            if let Ok(mut slot) = RECORD_REGION_RESULT
                .get_or_init(|| Mutex::new(None))
                .lock()
            {
                *slot = Some(rr);
            }
            let _ = PostMessageW(Some(notch), WM_APP_RECORD_REGION_SELECTED, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightshot_annotations_modify_crop_pixels_cleanly() {
        let base = vec![0xFF20_4060u32; 40 * 40];
        let mut alt = base.clone();
        alt[0] = 0xFFFF_0000;
        let out = render_annotations_onto_crop(
            &alt,
            40,
            0,
            0,
            30,
            30,
            &[
                SnipAnnotation::Rect { x0: 2, y0: 2, x1: 12, y1: 12 },
                SnipAnnotation::Highlight { x0: 14, y0: 4, x1: 22, y1: 8 },
                SnipAnnotation::Blur { x0: 0, y0: 0, x1: 10, y1: 10 },
                SnipAnnotation::Arrow { x0: 4, y0: 20, x1: 26, y1: 20 },
            ],
            None,
        );
        assert_eq!(out.len(), 900);
        assert_ne!(out[14 + 6 * 30], 0xFF20_4060u32);
        assert_eq!(out[15 + 20 * 30], 0xFFFF_3F5Eu32);
    }
}
