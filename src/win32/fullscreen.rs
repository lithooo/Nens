//! Automatic fullscreen detection and multi-monitor enumeration using SetWinEventHook,
//! SHQueryUserNotificationState, and foreground window bounds checks.

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
    MONITORINFOEXW, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, IsIconic,
    IsWindowVisible, IsZoomed, PostMessageW, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MOVESIZEEND,
    GWL_STYLE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_CAPTION, WS_THICKFRAME,
};

pub const WM_APP_FOREGROUND_CHANGED: u32 = 0x8000 + 8;

#[derive(Debug, Clone)]
pub struct MonitorRect {
    pub name: String,
    pub rect: RECT,
    pub is_primary: bool,
}

static NOTIFY_HWND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    let raw = NOTIFY_HWND.load(std::sync::atomic::Ordering::Relaxed);
    if raw != 0 {
        let _ = PostMessageW(
            Some(HWND(raw as _)),
            WM_APP_FOREGROUND_CHANGED,
            windows::Win32::Foundation::WPARAM(0),
            LPARAM(0),
        );
    }
}

pub struct FullscreenWatcher {
    hooks: Vec<HWINEVENTHOOK>,
}

impl FullscreenWatcher {
    pub fn start(hwnd: HWND) -> Self {
        NOTIFY_HWND.store(hwnd.0 as usize, std::sync::atomic::Ordering::SeqCst);
        let mut hooks = Vec::new();
        unsafe {
            let h1 = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if !h1.is_invalid() {
                hooks.push(h1);
            }
            let h2 = SetWinEventHook(
                EVENT_SYSTEM_MOVESIZEEND,
                EVENT_SYSTEM_MOVESIZEEND,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if !h2.is_invalid() {
                hooks.push(h2);
            }
        }
        Self { hooks }
    }
}

impl Drop for FullscreenWatcher {
    fn drop(&mut self) {
        NOTIFY_HWND.store(0, std::sync::atomic::Ordering::SeqCst);
        for h in self.hooks.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
    }
}

/// Checks whether a fullscreen app is covering the notch's target monitor.
pub fn is_fullscreen_covering_monitor(notch_hwnd: HWND, target_monitor: RECT) -> bool {
    unsafe {
        // 1. Check exclusive Direct3D fullscreen or presentation mode via Shell notification state.
        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN {
                return true;
            }
            if state == QUNS_BUSY {
                // Confirm foreground window isn't desktop/shell before hiding on QUNS_BUSY.
                let fg = GetForegroundWindow();
                if !fg.is_invalid() && fg != notch_hwnd && !is_shell_window(fg) {
                    return window_covers_monitor(fg, target_monitor);
                }
            }
        }

        // 2. Inspect active foreground window bounds & style for borderless fullscreen apps / video players.
        let fg = GetForegroundWindow();
        if fg.is_invalid() || fg == notch_hwnd || !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return false;
        }
        if is_shell_window(fg) {
            return false;
        }

        let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
        let has_chrome = (style & (WS_CAPTION.0 | WS_THICKFRAME.0)) == (WS_CAPTION.0 | WS_THICKFRAME.0);
        let zoomed = IsZoomed(fg).as_bool();

        // Borderless window OR non-framed maximized window covering the full monitor rect (not merely work area).
        if !has_chrome || !zoomed {
            if window_covers_monitor(fg, target_monitor) {
                return true;
            }
        } else {
            // Even with caption/thickframe, some games use fullscreen covering exact monitor bounds.
            let mut wr = RECT::default();
            if GetWindowRect(fg, &mut wr).is_ok() {
                let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(mon, &mut mi).as_bool() && monitors_overlap(mi.rcMonitor, target_monitor) {
                    if wr.left <= mi.rcMonitor.left
                        && wr.top <= mi.rcMonitor.top
                        && wr.right >= mi.rcMonitor.right
                        && wr.bottom >= mi.rcMonitor.bottom
                    {
                        return true;
                    }
                }
            }
        }

        false
    }
}

fn window_covers_monitor(fg: HWND, target_monitor: RECT) -> bool {
    unsafe {
        let mut wr = RECT::default();
        if GetWindowRect(fg, &mut wr).is_err() {
            return false;
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return false;
        }
        if !monitors_overlap(mi.rcMonitor, target_monitor) {
            return false;
        }
        let mr = mi.rcMonitor;
        // Tolerance of 2px for DPI rounding on borderless fullscreen windows.
        wr.left <= mr.left + 2
            && wr.top <= mr.top + 2
            && wr.right >= mr.right - 2
            && wr.bottom >= mr.bottom - 2
    }
}

fn monitors_overlap(a: RECT, b: RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

fn is_shell_window(hwnd: HWND) -> bool {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if len == 0 {
        return false;
    }
    let name = String::from_utf16_lossy(&buf[..len]);
    matches!(
        name.as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "SecondaryTrayWnd"
    )
}

unsafe extern "system" fn enum_mon_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _lprc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<MonitorRect>);
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut mi.monitorInfo).as_bool() {
        let end = mi
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(mi.szDevice.len());
        let name = String::from_utf16_lossy(&mi.szDevice[..end]);
        let is_primary = (mi.monitorInfo.dwFlags & 1) != 0;
        list.push(MonitorRect {
            name,
            rect: mi.monitorInfo.rcMonitor,
            is_primary,
        });
    }
    BOOL(1)
}

pub fn enumerate_monitors() -> Vec<MonitorRect> {
    let mut list: Vec<MonitorRect> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_mon_proc),
            LPARAM(&mut list as *mut _ as isize),
        );
    }
    if list.is_empty() {
        list.push(MonitorRect {
            name: "DISPLAY1".into(),
            rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            is_primary: true,
        });
    }
    // Primary monitor first
    list.sort_by_key(|m| !m.is_primary);
    list
}
