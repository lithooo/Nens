//! Automatic fullscreen & Gaming Mode detection and multi-monitor enumeration using
//! SetWinEventHook, SHQueryUserNotificationState, window class heuristics, and monitor bounds checks.

use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW,
    ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, SHQueryUserNotificationState, ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA,
    QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, PostMessageW,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MOVESIZEEND, GWL_EXSTYLE, GWL_STYLE,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_CAPTION, WS_EX_TOPMOST, WS_THICKFRAME,
};

pub const WM_APP_FOREGROUND_CHANGED: u32 = 0x8000 + 8;

#[derive(Debug, Clone)]
pub struct MonitorRect {
    pub name: String,
    pub rect: RECT,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FullscreenProbe {
    pub quns_d3d_fullscreen: bool,
    pub quns_busy: bool,
    pub is_shell: bool,
    pub is_browser_class: bool,
    pub is_game_class: bool,
    pub has_chrome: bool,
    pub is_zoomed: bool,
    pub is_topmost: bool,
    pub covers_target_monitor: bool,
    pub exact_monitor_cover: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullscreenDecision {
    pub hide_for_fullscreen: bool,
    pub is_game_fullscreen: bool,
}

/// Pure classifier deciding whether Gaming Mode and/or general fullscreen hiding should suppress
/// the Notch, top-edge hint, detached toasts, and Side Dynamic Islands.
pub fn evaluate_fullscreen_suppression(
    probe: FullscreenProbe,
    gaming_mode_enabled: bool,
    hide_in_fullscreen: bool,
) -> FullscreenDecision {
    if probe.is_shell {
        return FullscreenDecision {
            hide_for_fullscreen: false,
            is_game_fullscreen: false,
        };
    }

    let is_game = gaming_mode_enabled
        && (probe.quns_d3d_fullscreen
            || (probe.quns_busy && probe.covers_target_monitor)
            || (probe.covers_target_monitor
                && (probe.is_game_class
                    || (!probe.is_browser_class
                        && (!probe.has_chrome || !probe.is_zoomed || probe.is_topmost || probe.exact_monitor_cover)))));

    let general_fs = hide_in_fullscreen
        && (probe.quns_d3d_fullscreen
            || (probe.quns_busy && probe.covers_target_monitor)
            || (probe.covers_target_monitor && (!probe.has_chrome || !probe.is_zoomed || probe.exact_monitor_cover)));

    FullscreenDecision {
        hide_for_fullscreen: is_game || general_fs,
        is_game_fullscreen: is_game,
    }
}

pub fn is_known_game_window_class(class_name: &str) -> bool {
    let low = class_name.trim().to_ascii_lowercase();
    matches!(
        low.as_str(),
        "unitywndclass"
            | "unrealwindow"
            | "launchunrealuwindowsclient"
            | "sdl_app"
            | "glfw30"
            | "cryengine"
            | "direct3dwindowclass"
            | "valve001"
            | "riotwindowclass"
            | "respawn001"
            | "frostbite"
            | "dunia"
            | "rage"
            | "grcwindow64"
    ) || low.contains("direct3d")
        || low.contains("unreal")
        || low.contains("godot")
}

pub fn is_known_browser_window_class(class_name: &str) -> bool {
    let low = class_name.trim().to_ascii_lowercase();
    matches!(
        low.as_str(),
        "chrome_widgetwin_1" | "mozillawindowclass" | "applicationframewindow"
    )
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

/// Inspects `SHQueryUserNotificationState` and the active foreground window to decide whether
/// Gaming Mode or general fullscreen hiding should suppress the Notch on `target_monitor`.
pub fn evaluate_monitor_fullscreen(
    notch_hwnd: HWND,
    target_monitor: RECT,
    gaming_mode_enabled: bool,
    hide_in_fullscreen: bool,
) -> FullscreenDecision {
    if !gaming_mode_enabled && !hide_in_fullscreen {
        return FullscreenDecision {
            hide_for_fullscreen: false,
            is_game_fullscreen: false,
        };
    }

    unsafe {
        let mut quns_d3d_fullscreen = false;
        let mut quns_busy = false;
        if let Ok(state) = SHQueryUserNotificationState() {
            quns_d3d_fullscreen = state == QUNS_RUNNING_D3D_FULL_SCREEN;
            quns_busy = state == QUNS_BUSY;
        }

        let fg = GetForegroundWindow();
        if fg.is_invalid() || fg == notch_hwnd || !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return evaluate_fullscreen_suppression(
                FullscreenProbe {
                    quns_d3d_fullscreen,
                    ..Default::default()
                },
                gaming_mode_enabled,
                hide_in_fullscreen,
            );
        }

        let class_name = read_window_class_name(fg);
        let is_shell = is_shell_window_class(&class_name);
        let is_game_class = is_known_game_window_class(&class_name);
        let is_browser_class = is_known_browser_window_class(&class_name);

        let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
        let ex_style = GetWindowLongPtrW(fg, GWL_EXSTYLE) as u32;
        let has_chrome = (style & (WS_CAPTION.0 | WS_THICKFRAME.0)) == (WS_CAPTION.0 | WS_THICKFRAME.0);
        let is_zoomed = IsZoomed(fg).as_bool();
        let is_topmost = (ex_style & WS_EX_TOPMOST.0) != 0;

        let (covers_target_monitor, exact_monitor_cover) =
            window_monitor_coverage(fg, target_monitor);

        evaluate_fullscreen_suppression(
            FullscreenProbe {
                quns_d3d_fullscreen,
                quns_busy,
                is_shell,
                is_browser_class,
                is_game_class,
                has_chrome,
                is_zoomed,
                is_topmost,
                covers_target_monitor,
                exact_monitor_cover,
            },
            gaming_mode_enabled,
            hide_in_fullscreen,
        )
    }
}

/// Checks whether a fullscreen app is covering the notch's target monitor.
#[allow(dead_code)]
pub fn is_fullscreen_covering_monitor(notch_hwnd: HWND, target_monitor: RECT) -> bool {
    evaluate_monitor_fullscreen(notch_hwnd, target_monitor, true, true).hide_for_fullscreen
}

fn window_monitor_coverage(fg: HWND, target_monitor: RECT) -> (bool, bool) {
    unsafe {
        let mut wr = RECT::default();
        if GetWindowRect(fg, &mut wr).is_err() {
            return (false, false);
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return (false, false);
        }
        if !monitors_overlap(mi.rcMonitor, target_monitor) {
            return (false, false);
        }
        let mr = mi.rcMonitor;
        // Tolerance of 2px for DPI rounding on borderless fullscreen windows.
        let covers_tol = wr.left <= mr.left + 2
            && wr.top <= mr.top + 2
            && wr.right >= mr.right - 2
            && wr.bottom >= mr.bottom - 2;
        let exact = wr.left <= mr.left
            && wr.top <= mr.top
            && wr.right >= mr.right
            && wr.bottom >= mr.bottom;
        (covers_tol, exact)
    }
}

fn monitors_overlap(a: RECT, b: RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

fn read_window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if len == 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len])
    }
}

fn is_shell_window_class(name: &str) -> bool {
    matches!(
        name,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "SecondaryTrayWnd"
    )
}

/// Case-insensitive basename matcher for Per-App Auto-Hide rules (accepts `app` or `app.exe`).
#[must_use]
pub fn is_app_hidden(exe_name: &str, hidden_apps: &[String]) -> bool {
    let fg = exe_name
        .trim()
        .trim_matches('"')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if fg.is_empty() || hidden_apps.is_empty() {
        return false;
    }
    let fg_stem = fg.strip_suffix(".exe").unwrap_or(&fg);
    hidden_apps.iter().any(|rule| {
        let r = rule
            .trim()
            .trim_matches('"')
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if r.is_empty() {
            return false;
        }
        let r_stem = r.strip_suffix(".exe").unwrap_or(&r);
        fg == r || fg_stem == r_stem
    })
}

/// Reads the executable filename (`foo.exe`) owning `hwnd` without UI-blocking IPC.
pub fn read_window_process_exe(hwnd: HWND) -> Option<String> {
    if hwnd.is_invalid() {
        return None;
    }
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let proc_h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc_h,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(proc_h);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let name = full.rsplit(['\\', '/']).next().unwrap_or(&full).trim();
        (!name.is_empty()).then(|| name.to_string())
    }
}

/// Reads the active external foreground window's executable filename (skips Nens windows itself).
pub fn read_foreground_process_exe(notch_hwnd: HWND) -> Option<String> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() || fg == notch_hwnd || !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return None;
        }
        read_window_process_exe(fg)
    }
}

/// Queries whether the Windows 11 taskbar has auto-hide (`ABS_AUTOHIDE`) active.
pub fn is_taskbar_auto_hide_active() -> bool {
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        (SHAppBarMessage(ABM_GETSTATE, &mut abd) & (ABS_AUTOHIDE as usize)) != 0
    }
}

/// Returns `true` when the user is interacting with the Windows taskbar / tray flyouts
/// so Nens avoids re-asserting topmost Z-order on top of active shell taskbar menus.
pub fn is_foreground_shell_tray_or_popup() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return false;
        }
        let cls = read_window_class_name(fg);
        matches!(
            cls.as_str(),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "SecondaryTrayWnd"
        )
    }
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

pub fn query_display_refresh_hz() -> u32 {
    unsafe {
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut dm).as_bool()
            && dm.dmDisplayFrequency >= 48
            && dm.dmDisplayFrequency <= 360
        {
            return dm.dmDisplayFrequency;
        }
    }
    120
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
    // Primary monitor first, deterministic left-to-right tiebreak, cap up to 4 monitors for layout
    list.sort_by_key(|m| (!m.is_primary, m.rect.left, m.rect.top));
    if list.len() > 4 {
        list.truncate(4);
    }
    list
}

/// Stable identifier string for persisting per-monitor exclusions in `config.json`.
#[must_use]
pub fn monitor_stable_id(mon: &MonitorRect, idx: usize) -> String {
    let trimmed = mon.name.trim();
    if trimmed.is_empty() {
        format!("DISPLAY_{}", idx + 1)
    } else {
        trimmed.to_string()
    }
}

/// Returns `true` when `mon` (or its index token `"#idx"`) appears in `excluded`.
#[must_use]
pub fn is_monitor_excluded(mon: &MonitorRect, idx: usize, excluded: &[String]) -> bool {
    let stable = monitor_stable_id(mon, idx);
    let idx_tok = format!("#{idx}");
    excluded.iter().any(|e| {
        let t = e.trim();
        t.eq_ignore_ascii_case(&stable) || t == idx_tok
    })
}

/// Picks the best target monitor index matching `preferred` while avoiding `excluded` monitors.
#[must_use]
pub fn pick_non_excluded_monitor(
    monitors: &[MonitorRect],
    preferred: usize,
    excluded: &[String],
) -> usize {
    if monitors.is_empty() {
        return 0;
    }
    let clamped = preferred.min(monitors.len() - 1);
    if !is_monitor_excluded(&monitors[clamped], clamped, excluded) {
        return clamped;
    }
    if let Some(idx) = monitors
        .iter()
        .enumerate()
        .position(|(i, m)| m.is_primary && !is_monitor_excluded(m, i, excluded))
    {
        return idx;
    }
    monitors
        .iter()
        .enumerate()
        .position(|(i, m)| !is_monitor_excluded(m, i, excluded))
        .unwrap_or(clamped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaming_mode_suppresses_d3d_and_borderless_games_and_spares_shell() {
        let d3d = evaluate_fullscreen_suppression(
            FullscreenProbe {
                quns_d3d_fullscreen: true,
                ..Default::default()
            },
            true,
            false,
        );
        assert!(d3d.hide_for_fullscreen);
        assert!(d3d.is_game_fullscreen);

        let borderless_game = evaluate_fullscreen_suppression(
            FullscreenProbe {
                is_game_class: is_known_game_window_class("UnityWndClass"),
                covers_target_monitor: true,
                ..Default::default()
            },
            true,
            false,
        );
        assert!(borderless_game.hide_for_fullscreen);
        assert!(borderless_game.is_game_fullscreen);

        let shell_desktop = evaluate_fullscreen_suppression(
            FullscreenProbe {
                is_shell: true,
                covers_target_monitor: true,
                ..Default::default()
            },
            true,
            true,
        );
        assert!(!shell_desktop.hide_for_fullscreen);
        assert!(!shell_desktop.is_game_fullscreen);

        let disabled = evaluate_fullscreen_suppression(
            FullscreenProbe {
                quns_d3d_fullscreen: true,
                ..Default::default()
            },
            false,
            false,
        );
        assert!(!disabled.hide_for_fullscreen);
    }
}
