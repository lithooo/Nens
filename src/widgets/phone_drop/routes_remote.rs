#![allow(unused_imports, dead_code)]
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::widgets::media::MediaSessionItem;

use serde::{Deserialize, Serialize};
use windows::ApplicationModel::DataTransfer::{
    DataRequestedEventArgs, DataTransferManager,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, HWND, LPARAM, NO_ERROR, WPARAM};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::WinRT::{
    RoInitialize, RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY, VK_BACK, VK_CONTROL,
    VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F5, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{IDataTransferManagerInterop, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, PostMessageW, SetCursorPos, SetForegroundWindow, HWND_BROADCAST,
    SC_MONITORPOWER, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SW_SHOWNORMAL, WM_SYSCOMMAND,
};
use windows_collections::IIterable;
use windows_core::{Interface, HSTRING, PCWSTR};

use crate::config::{PairedPhoneDevice, PhoneDropConfig};
use crate::logger;

use super::*;

pub(super) fn dispatch_remote_trackpad_input(v: &serde_json::Value) {
    crate::widgets::screen_stream::notify_remote_input_activity();
    let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    match kind {
        "move" => {
            let dx = v.get("dx").and_then(|x| x.as_i64()).unwrap_or(0).clamp(-400, 400) as i32;
            let dy = v.get("dy").and_then(|x| x.as_i64()).unwrap_or(0).clamp(-400, 400) as i32;
            if dx != 0 || dy != 0 {
                send_mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE);
            }
        }
        "click" => {
            let btn = v.get("button").and_then(|x| x.as_str()).unwrap_or("left");
            match btn {
                "right" => {
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_RIGHTDOWN);
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_RIGHTUP);
                }
                "double" => {
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTDOWN);
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTUP);
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTDOWN);
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTUP);
                }
                _ => {
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTDOWN);
                    send_mouse_input(0, 0, 0, MOUSEEVENTF_LEFTUP);
                }
            }
        }
        "mouse_down" => {
            let btn = v.get("button").and_then(|x| x.as_str()).unwrap_or("left");
            let flag = if btn == "right" {
                MOUSEEVENTF_RIGHTDOWN
            } else {
                MOUSEEVENTF_LEFTDOWN
            };
            send_mouse_input(0, 0, 0, flag);
        }
        "mouse_up" => {
            let btn = v.get("button").and_then(|x| x.as_str()).unwrap_or("left");
            let flag = if btn == "right" {
                MOUSEEVENTF_RIGHTUP
            } else {
                MOUSEEVENTF_LEFTUP
            };
            send_mouse_input(0, 0, 0, flag);
        }
        "abs_move" | "abs_down" | "abs_up" | "abs_click" => {
            let mon_idx = v.get("monitor").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
            let nx = v
                .get("nx")
                .or_else(|| v.get("x"))
                .or_else(|| v.get("u"))
                .and_then(|x| x.as_f64())
                .unwrap_or(0.5)
                .clamp(0.0, 1.0);
            let ny = v
                .get("ny")
                .or_else(|| v.get("y"))
                .or_else(|| v.get("v"))
                .and_then(|x| x.as_f64())
                .unwrap_or(0.5)
                .clamp(0.0, 1.0);
            if let Some((px, py, ax, ay)) = map_monitor_norm_to_virtual(mon_idx, nx, ny) {
                unsafe {
                    let _ = SetCursorPos(px, py);
                }
                send_mouse_input(
                    ax,
                    ay,
                    0,
                    MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                );
                let btn = v.get("button").and_then(|x| x.as_str()).unwrap_or("left");
                match kind {
                    "abs_down" => {
                        let f = if btn == "right" { MOUSEEVENTF_RIGHTDOWN } else { MOUSEEVENTF_LEFTDOWN };
                        send_mouse_input(0, 0, 0, f);
                    }
                    "abs_up" => {
                        let f = if btn == "right" { MOUSEEVENTF_RIGHTUP } else { MOUSEEVENTF_LEFTUP };
                        send_mouse_input(0, 0, 0, f);
                    }
                    "abs_click" => {
                        let (df, uf) = if btn == "right" {
                            (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
                        } else {
                            (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
                        };
                        send_mouse_input(0, 0, 0, df);
                        send_mouse_input(0, 0, 0, uf);
                    }
                    _ => {}
                }
            }
        }
        "scroll" => {
            let dy = v.get("dy").and_then(|x| x.as_i64()).unwrap_or(0).clamp(-1200, 1200) as i32;
            if dy != 0 {
                send_mouse_input(0, 0, dy as u32, MOUSEEVENTF_WHEEL);
            }
        }
        "text" => {
            if let Some(txt) = v.get("text").and_then(|x| x.as_str()) {
                send_unicode_text(txt);
            }
        }
        "combo" => {
            let c = v.get("combo").and_then(|x| x.as_str()).unwrap_or("");
            if let Some((mods, key)) = parse_key_combo(c) {
                send_vk_combo(&mods, key);
            }
        }
        "key" => {
            let k = v.get("key").and_then(|x| x.as_str()).unwrap_or("");
            if k.contains('+') {
                if let Some((mods, key)) = parse_key_combo(k) {
                    send_vk_combo(&mods, key);
                }
            } else if let Some(code) = parse_virtual_key(k) {
                send_vk_tap(code);
            }
        }
        _ => {}
    }
}

pub(super) fn parse_virtual_key(name: &str) -> Option<VIRTUAL_KEY> {
    let low = name.trim().to_ascii_lowercase();
    match low.as_str() {
        "left" => Some(VK_LEFT),
        "right" => Some(VK_RIGHT),
        "up" => Some(VK_UP),
        "down" => Some(VK_DOWN),
        "space" => Some(VK_SPACE),
        "esc" | "escape" => Some(VK_ESCAPE),
        "tab" => Some(VK_TAB),
        "enter" | "return" => Some(VK_RETURN),
        "backspace" | "back" => Some(VK_BACK),
        "delete" | "del" => Some(VK_DELETE),
        "home" => Some(VK_HOME),
        "end" => Some(VK_END),
        "pageup" | "pgup" | "prior" => Some(VK_PRIOR),
        "pagedown" | "pgdn" | "next" => Some(VK_NEXT),
        "win" | "meta" | "super" | "lwin" => Some(VK_LWIN),
        "ctrl" | "control" => Some(VK_CONTROL),
        "alt" | "menu" => Some(VK_MENU),
        "shift" => Some(VK_SHIFT),
        "f1" => Some(VIRTUAL_KEY(0x70)),
        "f2" => Some(VIRTUAL_KEY(0x71)),
        "f3" => Some(VIRTUAL_KEY(0x72)),
        "f4" => Some(VIRTUAL_KEY(0x73)),
        "f5" => Some(VK_F5),
        "f6" => Some(VIRTUAL_KEY(0x75)),
        "f7" => Some(VIRTUAL_KEY(0x76)),
        "f8" => Some(VIRTUAL_KEY(0x77)),
        "f9" => Some(VIRTUAL_KEY(0x78)),
        "f10" => Some(VIRTUAL_KEY(0x79)),
        "f11" => Some(VIRTUAL_KEY(0x7A)),
        "f12" => Some(VIRTUAL_KEY(0x7B)),
        s if s.len() == 1 => {
            let b = s.as_bytes()[0];
            if b.is_ascii_alphanumeric() {
                Some(VIRTUAL_KEY(b.to_ascii_uppercase() as u16))
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(super) fn parse_key_combo(combo: &str) -> Option<(Vec<VIRTUAL_KEY>, VIRTUAL_KEY)> {
    let parts: Vec<&str> = combo
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return None;
    }
    let key = parse_virtual_key(parts.last()?)?;
    let mut mods = Vec::with_capacity(parts.len().saturating_sub(1));
    for &m in &parts[..parts.len() - 1] {
        let mv = parse_virtual_key(m)?;
        mods.push(mv);
    }
    Some((mods, key))
}

pub(super) fn encode_unicode_units(text: &str) -> Vec<u16> {
    let mut out = Vec::new();
    for ch in text.chars().take(4096) {
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            out.push('\r' as u16);
        } else {
            let mut buf = [0u16; 2];
            out.extend_from_slice(ch.encode_utf16(&mut buf));
        }
    }
    out
}

pub(super) fn send_unicode_text(text: &str) {
    let units = encode_unicode_units(text);
    if units.is_empty() {
        return;
    }
    let mut inputs = Vec::with_capacity(units.len() * 2);
    for u in units {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: u,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: u,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub(super) fn send_vk_combo(mods: &[VIRTUAL_KEY], key: VIRTUAL_KEY) {
    let mut inputs = Vec::with_capacity((mods.len() + 1) * 2);
    for &vk in mods {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: KEYBD_EVENT_FLAGS(0),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    inputs.push(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS(0),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    });
    inputs.push(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    });
    for &vk in mods.iter().rev() {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub(super) fn map_monitor_norm_to_virtual(monitor_idx: usize, nx: f64, ny: f64) -> Option<(i32, i32, i32, i32)> {
    let mons = crate::widgets::screen_stream::enumerate_monitors();
    let mon = mons.get(monitor_idx).or_else(|| mons.first())?;
    let px = mon.x as f64 + nx.clamp(0.0, 1.0) * (mon.width.max(1) - 1) as f64;
    let py = mon.y as f64 + ny.clamp(0.0, 1.0) * (mon.height.max(1) - 1) as f64;
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN) as f64;
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN) as f64;
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as f64;
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as f64;
        let ax = (((px - vx) * 65535.0) / (vw - 1.0).max(1.0))
            .round()
            .clamp(0.0, 65535.0) as i32;
        let ay = (((py - vy) * 65535.0) / (vh - 1.0).max(1.0))
            .round()
            .clamp(0.0, 65535.0) as i32;
        Some((px.round() as i32, py.round() as i32, ax, ay))
    }
}

pub(super) fn send_mouse_input(dx: i32, dy: i32, mouse_data: u32, flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS) {
    let inp = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: mouse_data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        let _ = SendInput(&[inp], std::mem::size_of::<INPUT>() as i32);
    }
}

pub(super) fn send_vk_tap(vk: VIRTUAL_KEY) {
    let down = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS(0),
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let up = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        let _ = SendInput(&[down, up], std::mem::size_of::<INPUT>() as i32);
    }
}


pub fn is_safe_http_url(url: &str) -> bool {
    let u = url.trim();
    if u.is_empty() || u.len() > 2048 {
        return false;
    }
    let low = u.to_ascii_lowercase();
    if !(low.starts_with("http://") || low.starts_with("https://")) {
        return false;
    }
    !u.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '<' || c == '>')
}

pub fn extract_first_http_url(text: &str) -> Option<String> {
    for tok in text.split_whitespace() {
        let cleaned = tok.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | ';'));
        if is_safe_http_url(cleaned) {
            return Some(cleaned.to_string());
        }
    }
    None
}

pub fn open_url_in_default_browser(url: &str) -> Result<(), String> {
    if !is_safe_http_url(url) {
        return Err("Rejected non-HTTP(S) URL".into());
    }
    #[cfg(windows)]
    {
        let op = HSTRING::from("open");
        let file = HSTRING::from(url.trim());
        let rc = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (rc.0 as isize) <= 32 {
            return Err("Failed opening URL in default browser".into());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = url;
        Ok(())
    }
}

pub fn lock_workstation() -> bool {
    #[cfg(windows)]
    unsafe {
        LockWorkStation().is_ok()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub fn sleep_workstation() -> bool {
    unsafe { SetSuspendState(false, false, false) }
}

pub fn turn_off_monitor() {
    unsafe {
        let _ = PostMessageW(
            Some(HWND_BROADCAST),
            WM_SYSCOMMAND,
            WPARAM(SC_MONITORPOWER as usize),
            LPARAM(2),
        );
    }
}

pub(super) fn resolve_remote_action_name(path_only: &str, v: &serde_json::Value) -> String {
    let explicit_action = v
        .get("action")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !explicit_action.is_empty() {
        explicit_action
    } else if path_only == "/remote/volume" {
        "volume".into()
    } else if path_only == "/remote/mute" {
        "mute".into()
    } else if path_only == "/remote/brightness" {
        "brightness".into()
    } else {
        "".into()
    }
}

pub(super) fn parse_brightness_value(v: &serde_json::Value) -> Option<u8> {
    v.get("brightness")
        .or_else(|| v.get("brightness_pct"))
        .or_else(|| v.get("level"))
        .and_then(|x| x.as_u64())
        .map(|n| n.min(100) as u8)
}

#[cfg(not(test))]
fn enable_shutdown_privilege() -> Result<(), String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
        SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .map_err(|e| format!("OpenProcessToken failed: {e}"))?;

        let mut luid = LUID::default();
        let lookup_res = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid);
        if let Err(e) = lookup_res {
            let _ = CloseHandle(token);
            return Err(format!("LookupPrivilegeValueW(SE_SHUTDOWN_NAME) failed: {e}"));
        }

        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let adj_res = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
        let _ = CloseHandle(token);
        adj_res.map_err(|e| format!("AdjustTokenPrivileges failed: {e}"))
    }
}

pub fn schedule_delayed_power_action(reboot: bool) {
    let label = if reboot { "restart" } else { "shutdown" };
    #[cfg(test)]
    {
        logger::info(&format!("[phone-drop] test mode: skipped delayed OS {label}"));
    }
    #[cfg(not(test))]
    {
        std::thread::Builder::new()
            .name("MyNotchPowerAction".into())
            .spawn(move || {
                std::thread::sleep(Duration::from_millis(1500));
                if let Err(e) = enable_shutdown_privilege() {
                    logger::error(&format!("[phone-drop] {label} privilege failed: {e}"));
                    return;
                }
                unsafe {
                    use windows::Win32::System::Shutdown::{
                        InitiateSystemShutdownExW, SHTDN_REASON_MAJOR_APPLICATION,
                        SHTDN_REASON_MINOR_OTHER,
                    };
                    if let Err(e) = InitiateSystemShutdownExW(
                        PCWSTR::null(),
                        PCWSTR::null(),
                        0,
                        false,
                        reboot,
                        SHTDN_REASON_MAJOR_APPLICATION | SHTDN_REASON_MINOR_OTHER,
                    ) {
                        logger::error(&format!(
                            "[phone-drop] InitiateSystemShutdownExW({label}) failed: {e}"
                        ));
                    } else {
                        logger::event(&format!("[phone-drop] OS {label} initiated from Phone"));
                    }
                }
            })
            .ok();
    }
}

static ACTIVE_SHUTDOWN_TARGET_EPOCH_MS: AtomicU64 = AtomicU64::new(0);

pub fn current_shutdown_target_epoch_ms() -> Option<u64> {
    let target = ACTIVE_SHUTDOWN_TARGET_EPOCH_MS.load(Ordering::Acquire);
    if target == 0 {
        return None;
    }
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if now_ms >= target {
        ACTIVE_SHUTDOWN_TARGET_EPOCH_MS.store(0, Ordering::Release);
        None
    } else {
        Some(target)
    }
}

pub fn schedule_shutdown_timer(minutes: u32) -> Result<(u32, u64), String> {
    if !(1..=480).contains(&minutes) {
        return Err("minutes must be between 1 and 480".into());
    }
    let secs = minutes.saturating_mul(60);
    #[cfg(not(test))]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("shutdown.exe")
            .args(["/a"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let secs_str = secs.to_string();
        let out = Command::new("shutdown.exe")
            .args(["/s", "/t", &secs_str])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed invoking shutdown.exe: {e}"))?;
        if !out.status.success() {
            let code = out.status.code().unwrap_or(-1);
            return Err(format!("shutdown.exe /s /t {secs} failed (exit {code})"));
        }
    }
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let target_ms = now_ms.saturating_add((secs as u64).saturating_mul(1000));
    ACTIVE_SHUTDOWN_TARGET_EPOCH_MS.store(target_ms, Ordering::Release);
    logger::event(&format!(
        "[phone-drop] scheduled PC shutdown timer for {minutes}m ({secs}s, target_ms={target_ms})"
    ));
    Ok((secs, target_ms))
}

pub fn cancel_shutdown_timer() -> Result<(), String> {
    #[cfg(not(test))]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = Command::new("shutdown.exe")
            .args(["/a"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Failed invoking shutdown.exe /a: {e}"))?;
        // Exit code 1116 = ERROR_NO_SHUTDOWN_IN_PROGRESS; treat as harmlessly cleared
        if !out.status.success() && out.status.code() != Some(1116) {
            let code = out.status.code().unwrap_or(-1);
            return Err(format!("shutdown.exe /a failed (exit {code})"));
        }
    }
    ACTIVE_SHUTDOWN_TARGET_EPOCH_MS.store(0, Ordering::Release);
    logger::event("[phone-drop] cancelled PC shutdown timer");
    Ok(())
}

// =================================================================================================
// Sandboxed PC File Thumbnails (WIC Image Downscale + Windows Shell Thumbnail Fallback, LRU Cache)
// =================================================================================================

#[derive(Hash, PartialEq, Eq, Clone)]
struct ThumbCacheKey {
    path: PathBuf,
    modified_sec: u64,
    size: u64,
    max_dim: u32,
}

static FILE_THUMB_CACHE: OnceLock<Mutex<Vec<(ThumbCacheKey, Vec<u8>)>>> = OnceLock::new();

pub(super) const FILE_THUMB_MIN_DIM: u32 = 64;
pub(super) const FILE_THUMB_MAX_DIM: u32 = 1280;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileThumbKind {
    Image,
    Video,
    Pdf,
    Other,
}

pub(super) fn clamp_file_thumb_dim(max_dim: u32) -> u32 {
    max_dim.clamp(FILE_THUMB_MIN_DIM, FILE_THUMB_MAX_DIM)
}

pub(super) fn classify_file_thumb_ext(ext: &str) -> FileThumbKind {
    match ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "ico" | "tif" | "tiff" => {
            FileThumbKind::Image
        }
        "mp4" | "mov" | "mkv" | "webm" | "m4v" | "avi" | "wmv" => FileThumbKind::Video,
        "pdf" => FileThumbKind::Pdf,
        _ => FileThumbKind::Other,
    }
}

pub(crate) fn extract_file_thumbnail_jpeg(path: &Path, max_dim: u32) -> Result<Vec<u8>, String> {
    let dim = clamp_file_thumb_dim(max_dim);
    let meta = fs::metadata(path).map_err(|e| format!("stat failed: {e}"))?;
    let modified_sec = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = ThumbCacheKey {
        path: path.to_path_buf(),
        modified_sec,
        size: meta.len(),
        max_dim: dim,
    };

    let cache = FILE_THUMB_CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(g) = cache.lock() {
        if let Some((_, bytes)) = g.iter().find(|(k, _)| k == &key) {
            return Ok(bytes.clone());
        }
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let kind = classify_file_thumb_ext(ext);

    let bytes = match kind {
        FileThumbKind::Image => unsafe {
            let _cg = ComMtaGuard::enter();
            extract_wic_thumbnail_jpeg(path, dim)
                .or_else(|_| extract_shell_thumbnail_jpeg(path, dim))?
        },
        FileThumbKind::Video => extract_video_thumbnail_jpeg(path, dim)
            .or_else(|_| unsafe {
                let _cg = ComMtaGuard::enter();
                extract_shell_thumbnail_jpeg(path, dim)
            })?,
        FileThumbKind::Pdf => extract_pdf_thumbnail_jpeg(path, dim)
            .or_else(|_| unsafe {
                let _cg = ComMtaGuard::enter();
                extract_shell_thumbnail_jpeg(path, dim)
            })?,
        FileThumbKind::Other => unsafe {
            let _cg = ComMtaGuard::enter();
            extract_shell_thumbnail_jpeg(path, dim)?
        },
    };

    if let Ok(mut g) = cache.lock() {
        if g.len() >= 128 {
            g.remove(0);
        }
        g.push((key, bytes.clone()));
    }
    Ok(bytes)
}

pub(crate) fn clear_file_thumb_cache() {
    if let Some(cache) = FILE_THUMB_CACHE.get() {
        if let Ok(mut g) = cache.lock() {
            g.clear();
            g.shrink_to_fit();
        }
    }
}

struct ComMtaGuard(bool);

impl ComMtaGuard {
    unsafe fn enter() -> Self {
        let hr = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
        Self(hr.is_ok())
    }
}

impl Drop for ComMtaGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

unsafe fn wic_encode_bgra_jpeg(w: u32, h: u32, bgra: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if w == 0 || h == 0 || bgra.len() < expected {
        return Err("Invalid BGRA frame buffer".into());
    }
    let stride = (w * 3 + 3) & !3;
    let mut bgr24 = vec![0u8; (stride * h) as usize];
    let wu = w as usize;
    for y in 0..h as usize {
        let src_row = &bgra[y * wu * 4..(y + 1) * wu * 4];
        let dst_row = &mut bgr24[y * stride as usize..y * stride as usize + wu * 3];
        for (src_px, dst_px) in src_row.chunks_exact(4).zip(dst_row.chunks_exact_mut(3)) {
            dst_px[0] = src_px[0];
            dst_px[1] = src_px[1];
            dst_px[2] = src_px[2];
        }
    }
    let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
        .map_err(|e| format!("WIC factory: {e}"))?;
    wic_encode_jpeg(&wic, w, h, stride, &bgr24)
}

fn extract_video_thumbnail_jpeg(path: &Path, dim: u32) -> Result<Vec<u8>, String> {
    if let Some(prev) = crate::widgets::transform_studio::probe_and_decode_preview_mta(path, 0.5, dim) {
        let encoded = unsafe {
            let _cg = ComMtaGuard::enter();
            wic_encode_bgra_jpeg(prev.width, prev.height, &prev.bgra)
        };
        if encoded.is_ok() {
            return encoded;
        }
    }
    if let Some(ff) = crate::widgets::transform_studio::find_ffmpeg_binary() {
        if let Ok(jpg) = extract_video_thumbnail_ffmpeg(&ff, path, dim) {
            return Ok(jpg);
        }
    }
    Err("Video thumbnail decode unavailable".into())
}

fn extract_video_thumbnail_ffmpeg(ffmpeg: &Path, path: &Path, dim: u32) -> Result<Vec<u8>, String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let vf = format!("scale='min({dim},iw)':'min({dim},ih)':force_original_aspect_ratio=decrease");
    let path_str = path.to_string_lossy();
    for seek in [Some("0.5"), None] {
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-y", "-loglevel", "error"]);
        if let Some(ss) = seek {
            cmd.args(["-ss", ss]);
        }
        cmd.arg("-i")
            .arg(path_str.as_ref())
            .args([
                "-frames:v",
                "1",
                "-vf",
                &vf,
                "-q:v",
                "4",
                "-f",
                "image2pipe",
                "-vcodec",
                "mjpeg",
                "pipe:1",
            ])
            .creation_flags(CREATE_NO_WINDOW);
        if let Ok(out) = cmd.output() {
            if out.status.success() && out.stdout.len() >= 4 && out.stdout[0] == 0xFF && out.stdout[1] == 0xD8 {
                return Ok(out.stdout);
            }
        }
    }
    Err("FFmpeg frame extract failed".into())
}

fn extract_pdf_thumbnail_jpeg(path: &Path, dim: u32) -> Result<Vec<u8>, String> {
    let prev = crate::widgets::transform_studio::probe_and_decode_preview_mta(path, 0.0, dim)
        .ok_or_else(|| "WinRT PDF page 1 render unavailable".to_string())?;
    unsafe {
        let _cg = ComMtaGuard::enter();
        wic_encode_bgra_jpeg(prev.width, prev.height, &prev.bgra)
    }
}

unsafe fn wic_encode_jpeg(
    wic: &windows::Win32::Graphics::Imaging::IWICImagingFactory,
    w: u32,
    h: u32,
    stride: u32,
    bgr24: &[u8],
) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::Graphics::Imaging::{
        GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR, WICBitmapEncoderNoCache,
    };
    use windows::Win32::System::Com::IStream;
    use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    let stream: IStream = CreateStreamOnHGlobal(HGLOBAL::default(), true).map_err(|e| e.to_string())?;
    let encoder = wic
        .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
        .map_err(|e| e.to_string())?;
    encoder
        .Initialize(&stream, WICBitmapEncoderNoCache)
        .map_err(|e| e.to_string())?;
    let mut frame = None;
    let mut bag = None;
    encoder
        .CreateNewFrame(&mut frame, &mut bag)
        .map_err(|e| e.to_string())?;
    let frame = frame.ok_or_else(|| "WIC CreateNewFrame null".to_string())?;
    frame.Initialize(bag.as_ref()).map_err(|e| e.to_string())?;
    frame.SetSize(w, h).map_err(|e| e.to_string())?;
    let mut pf = GUID_WICPixelFormat24bppBGR;
    frame.SetPixelFormat(&mut pf).map_err(|e| e.to_string())?;
    frame
        .WritePixels(h, stride, bgr24)
        .map_err(|e| format!("WritePixels failed: {e}"))?;
    frame.Commit().map_err(|e| e.to_string())?;
    encoder.Commit().map_err(|e| e.to_string())?;

    let hglobal = GetHGlobalFromStream(&stream).map_err(|e| e.to_string())?;
    let sz = GlobalSize(hglobal);
    let ptr = GlobalLock(hglobal) as *const u8;
    if ptr.is_null() || sz == 0 {
        return Err("Empty encoded JPEG".into());
    }
    let out = std::slice::from_raw_parts(ptr, sz).to_vec();
    let _ = GlobalUnlock(hglobal);
    Ok(out)
}

unsafe fn extract_wic_thumbnail_jpeg(path: &Path, max_dim: u32) -> Result<Vec<u8>, String> {
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat24bppBGR, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnLoad,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::WindowsAndMessaging::IMAGE_FLAGS;

    let _ = IMAGE_FLAGS(0);
    let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
        .map_err(|e| format!("WIC factory: {e}"))?;
    let hpath = HSTRING::from(path.to_string_lossy().as_ref());
    let dec = wic
        .CreateDecoderFromFilename(
            &hpath,
            None,
            windows::Win32::Foundation::GENERIC_READ,
            WICDecodeMetadataCacheOnLoad,
        )
        .map_err(|e| format!("WIC decode: {e}"))?;
    let frame = dec.GetFrame(0).map_err(|e| e.to_string())?;
    let mut ow = 0u32;
    let mut oh = 0u32;
    frame.GetSize(&mut ow, &mut oh).map_err(|e| e.to_string())?;
    if ow == 0 || oh == 0 {
        return Err("Zero image size".into());
    }
    let scale = (max_dim as f32 / ow.max(oh) as f32).min(1.0);
    let nw = ((ow as f32 * scale).round() as u32).max(1);
    let nh = ((oh as f32 * scale).round() as u32).max(1);

    let scaler = wic.CreateBitmapScaler().map_err(|e| e.to_string())?;
    scaler
        .Initialize(&frame, nw, nh, WICBitmapInterpolationModeFant)
        .map_err(|e| e.to_string())?;

    let conv = wic.CreateFormatConverter().map_err(|e| e.to_string())?;
    conv.Initialize(
        &scaler,
        &GUID_WICPixelFormat24bppBGR,
        WICBitmapDitherTypeNone,
        None,
        0.0,
        WICBitmapPaletteTypeCustom,
    )
    .map_err(|e| e.to_string())?;

    let stride = (nw * 3 + 3) & !3;
    let mut buf = vec![0u8; (stride * nh) as usize];
    conv.CopyPixels(std::ptr::null(), stride, &mut buf)
        .map_err(|e| e.to_string())?;
    wic_encode_jpeg(&wic, nw, nh, stride, &buf)
}

unsafe fn extract_shell_thumbnail_jpeg(path: &Path, max_dim: u32) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
    };
    use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
    };

    let hpath = HSTRING::from(path.to_string_lossy().as_ref());
    let item_fac: IShellItemImageFactory =
        SHCreateItemFromParsingName(&hpath, None).map_err(|e| format!("ShellItem: {e}"))?;
    let sz = SIZE {
        cx: max_dim as i32,
        cy: max_dim as i32,
    };
    let hbmp: HBITMAP = item_fac
        .GetImage(sz, SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY)
        .or_else(|_| item_fac.GetImage(sz, SIIGBF_RESIZETOFIT))
        .map_err(|e| format!("GetImage: {e}"))?;

    struct BmpGuard(HBITMAP);
    impl Drop for BmpGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }
    let _bg = BmpGuard(hbmp);

    let mut bm = BITMAP::default();
    if GetObjectW(hbmp.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
        return Err("GetObjectW failed".into());
    }
    let w = bm.bmWidth.max(1) as u32;
    let h = bm.bmHeight.abs().max(1) as u32;
    let stride = (w * 3 + 3) & !3;
    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; (stride * h) as usize];
    let hdc = CreateCompatibleDC(None);
    let got = GetDIBits(
        hdc,
        hbmp,
        0,
        h,
        Some(pixels.as_mut_ptr() as *mut _),
        &mut bi,
        DIB_RGB_COLORS,
    );
    let _ = DeleteDC(hdc);
    if got == 0 {
        return Err("GetDIBits failed".into());
    }

    let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
        .map_err(|e| format!("WIC factory: {e}"))?;
    wic_encode_jpeg(&wic, w, h, stride, &pixels)
}

// =================================================================================================
// Active-Only WASAPI Loopback Stream (48 kHz Stereo IMA-ADPCM + 24 kHz Legacy PCM Fallback)
// =================================================================================================

const ADPCM_FRAME_SAMPLES: usize = 960; // 20 ms @ 48 kHz

const IMA_INDEX_TABLE: [i8; 16] = [
    -1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8,
];

const IMA_STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408,
    449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066,
    2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630,
    9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];

#[derive(Clone, Copy, Default)]
pub(super) struct ImaAdpcmState {
    pub(super) predictor: i32,
    pub(super) index: usize,
}

impl ImaAdpcmState {
    fn encode_sample(&mut self, sample: i16) -> u8 {
        let step = IMA_STEP_TABLE[self.index.min(88)];
        let mut diff = sample as i32 - self.predictor;
        let mut nibble: u8 = if diff < 0 {
            diff = -diff;
            8
        } else {
            0
        };
        let mut vpdiff = step >> 3;
        if diff >= step {
            nibble |= 4;
            diff -= step;
            vpdiff += step;
        }
        let step2 = step >> 1;
        if diff >= step2 {
            nibble |= 2;
            diff -= step2;
            vpdiff += step2;
        }
        let step4 = step >> 2;
        if diff >= step4 {
            nibble |= 1;
            vpdiff += step4;
        }
        if (nibble & 8) != 0 {
            self.predictor -= vpdiff;
        } else {
            self.predictor += vpdiff;
        }
        self.predictor = self.predictor.clamp(-32768, 32767);
        self.index = (self.index as i32 + IMA_INDEX_TABLE[(nibble & 0x0F) as usize] as i32)
            .clamp(0, 88) as usize;
        nibble & 0x0F
    }

    fn decode_sample(&mut self, nibble: u8) -> i16 {
        let n = (nibble & 0x0F) as usize;
        let step = IMA_STEP_TABLE[self.index.min(88)];
        let mut vpdiff = step >> 3;
        if (n & 4) != 0 {
            vpdiff += step;
        }
        if (n & 2) != 0 {
            vpdiff += step >> 1;
        }
        if (n & 1) != 0 {
            vpdiff += step >> 2;
        }
        if (n & 8) != 0 {
            self.predictor -= vpdiff;
        } else {
            self.predictor += vpdiff;
        }
        self.predictor = self.predictor.clamp(-32768, 32767);
        self.index = (self.index as i32 + IMA_INDEX_TABLE[n] as i32).clamp(0, 88) as usize;
        self.predictor as i16
    }
}

/// Encodes one self-contained 48 kHz stereo IMA-ADPCM frame (`NENS_ADPCM_48K_V1`).
/// Empty slices emit a 10-byte silence keepalive frame (`samples_per_ch == 0`).
pub(super) fn encode_adpcm_stereo_frame(
    pcm_l: &[i16],
    pcm_r: &[i16],
    st_l: &mut ImaAdpcmState,
    st_r: &mut ImaAdpcmState,
) -> Vec<u8> {
    let count = pcm_l.len().min(pcm_r.len()).min(u16::MAX as usize);
    if count == 0 {
        st_l.predictor = 0;
        st_r.predictor = 0;
        st_l.index = 0;
        st_r.index = 0;
        return vec![b'N', b'A', 0, 0, 0, 0, 0, 0, 0, 0];
    }
    let mut out = Vec::with_capacity(10 + count.saturating_sub(1));
    out.push(b'N');
    out.push(b'A');
    out.extend_from_slice(&(count as u16).to_le_bytes());
    out.extend_from_slice(&pcm_l[0].to_le_bytes());
    out.push(st_l.index.min(88) as u8);
    out.extend_from_slice(&pcm_r[0].to_le_bytes());
    out.push(st_r.index.min(88) as u8);

    st_l.predictor = pcm_l[0] as i32;
    st_r.predictor = pcm_r[0] as i32;
    for i in 1..count {
        let nl = st_l.encode_sample(pcm_l[i]);
        let nr = st_r.encode_sample(pcm_r[i]);
        out.push((nl & 0x0F) | ((nr & 0x0F) << 4));
    }
    out
}

/// Decodes a framed `NENS_ADPCM_48K_V1` packet into interleaved stereo i16 PCM (`[L, R, ...]`).
pub(super) fn decode_adpcm_stereo_frame(frame: &[u8]) -> Option<Vec<i16>> {
    if frame.len() < 10 || frame[0] != b'N' || frame[1] != b'A' {
        return None;
    }
    let samples = u16::from_le_bytes([frame[2], frame[3]]) as usize;
    if samples == 0 {
        return Some(vec![0i16; ADPCM_FRAME_SAMPLES * 2]);
    }
    if frame.len() < 10 + (samples - 1) {
        return None;
    }
    let pred_l = i16::from_le_bytes([frame[4], frame[5]]);
    let idx_l = (frame[6] as usize).min(88);
    let pred_r = i16::from_le_bytes([frame[7], frame[8]]);
    let idx_r = (frame[9] as usize).min(88);
    let mut st_l = ImaAdpcmState {
        predictor: pred_l as i32,
        index: idx_l,
    };
    let mut st_r = ImaAdpcmState {
        predictor: pred_r as i32,
        index: idx_r,
    };
    let mut pcm = Vec::with_capacity(samples * 2);
    pcm.push(pred_l);
    pcm.push(pred_r);
    for &b in &frame[10..10 + (samples - 1)] {
        pcm.push(st_l.decode_sample(b & 0x0F));
        pcm.push(st_r.decode_sample((b >> 4) & 0x0F));
    }
    Some(pcm)
}

fn send_audio_stream_chunk(
    stream: &mut TcpStream,
    chunked_enc_key: Option<&[u8; 32]>,
    payload: &[u8],
) -> bool {
    if let Some(key) = chunked_enc_key {
        write_chunked_aes_gcm_frame(stream, key, payload).is_ok() && stream.flush().is_ok()
    } else {
        stream.write_all(payload).is_ok()
    }
}

pub(super) fn stream_loopback_audio(
    stream: &mut TcpStream,
    stop: Arc<AtomicBool>,
    chunked_enc_key: Option<[u8; 32]>,
    use_adpcm_48k: bool,
) {
    use crate::widgets::audio_power::{
        configured_loopback_device_id, current_audio_output_switch_state,
        decode_wasapi_frame_to_stereo, default_render_endpoint_id, is_wasapi_device_lost_hresult,
        open_wasapi_capture_client, WasapiDefaultDeviceWatcher,
    };
    use windows::Win32::Media::Audio::{
        eRender, IMMDeviceEnumerator, IMMNotificationClient, MMDeviceEnumerator,
        AUDCLNT_BUFFERFLAGS_SILENT,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    let hdr = if use_adpcm_48k {
        if chunked_enc_key.is_some() {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nX-Nens-Orig-Content-Type: audio/nens-adpcm; rate=48000; channels=2\r\nX-Nens-Audio-Codec: adpcm48; rate=48000; channels=2\r\nX-Nens-Stream-Enc: {STREAM_ENC_HEADER_VALUE}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
            )
        } else {
            "HTTP/1.1 200 OK\r\nContent-Type: audio/nens-adpcm; rate=48000; channels=2\r\nX-Nens-Audio-Codec: adpcm48; rate=48000; channels=2\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n".to_string()
        }
    } else if chunked_enc_key.is_some() {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nX-Nens-Orig-Content-Type: audio/pcm; rate=24000; channels=2; bits=16\r\nX-Nens-Stream-Enc: {STREAM_ENC_HEADER_VALUE}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        )
    } else {
        "HTTP/1.1 200 OK\r\nContent-Type: audio/pcm; rate=24000; channels=2; bits=16\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n".to_string()
    };
    if stream.write_all(hdr.as_bytes()).is_err() || stream.flush().is_err() {
        return;
    }
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let did_com = hr.is_ok();
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let _cg = ComGuard(did_com);

        let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return;
        };

        let explicit_id = configured_loopback_device_id();
        let follow_default = explicit_id.is_none();
        let device_changed = Arc::new(AtomicBool::new(false));
        let watcher: Option<IMMNotificationClient> = if follow_default {
            let w: IMMNotificationClient = WasapiDefaultDeviceWatcher {
                flow: eRender,
                changed: Arc::clone(&device_changed),
            }
            .into();
            if enumerator.RegisterEndpointNotificationCallback(&w).is_ok() {
                Some(w)
            } else {
                None
            }
        } else {
            None
        };
        struct WatcherGuard<'a> {
            enumerator: &'a IMMDeviceEnumerator,
            watcher: Option<IMMNotificationClient>,
        }
        impl Drop for WatcherGuard<'_> {
            fn drop(&mut self) {
                if let Some(ref w) = self.watcher {
                    unsafe {
                        let _ = self.enumerator.UnregisterEndpointNotificationCallback(w);
                    }
                }
            }
        }
        let _wg = WatcherGuard {
            enumerator: &enumerator,
            watcher,
        };

        let mut active_device_id = if follow_default {
            default_render_endpoint_id(&enumerator)
        } else {
            explicit_id.clone()
        };
        let mut active = Some(
            match open_wasapi_capture_client(
                &enumerator,
                true,
                explicit_id.as_deref(),
                300_000,
            ) {
                Ok(c) => c,
                Err(_) => return,
            },
        );

        let target_hz = if use_adpcm_48k { 48_000.0 } else { 24_000.0 };
        let mut src_l = Vec::<f32>::with_capacity(4096);
        let mut src_r = Vec::<f32>::with_capacity(4096);
        let mut frac_pos = 0.0f64;
        let mut pcm_out = Vec::<u8>::with_capacity(4096);
        let mut ring_l = Vec::<i16>::with_capacity(ADPCM_FRAME_SAMPLES * 2);
        let mut ring_r = Vec::<i16>::with_capacity(ADPCM_FRAME_SAMPLES * 2);
        let mut st_l = ImaAdpcmState::default();
        let mut st_r = ImaAdpcmState::default();
        let mut idle_ticks = 0u32;
        let mut endpoint_poll_ticks = 0u32;

        let (mut last_switch_epoch, _) = current_audio_output_switch_state();
        let mut pending_switched_id: Option<String> = None;
        let mut reopen_fail_streak = 0u32;

        while !stop.load(Ordering::Relaxed) {
            let (cur_switch_epoch, switched_id_opt) = current_audio_output_switch_state();
            if cur_switch_epoch != last_switch_epoch {
                last_switch_epoch = cur_switch_epoch;
                pending_switched_id = switched_id_opt;
                reopen_fail_streak = 0;
                device_changed.store(true, Ordering::Release);
            }

            if follow_default {
                endpoint_poll_ticks += 1;
                if endpoint_poll_ticks >= 10 {
                    endpoint_poll_ticks = 0;
                    let cur_def = default_render_endpoint_id(&enumerator);
                    if cur_def.is_some() && cur_def != active_device_id {
                        active_device_id = cur_def.clone();
                        if pending_switched_id.is_none() {
                            pending_switched_id = cur_def;
                        }
                        device_changed.store(true, Ordering::Release);
                    }
                }
            }

            if device_changed.swap(false, Ordering::AcqRel) || active.is_none() {
                if let Some((client, _, _)) = active.take() {
                    let _ = client.Stop();
                }
                // Emit silence keepalive packets before & during switchover so Realtek/Sonar
                // re-initialization never starves or cuts out Android AudioTrack.
                let keepalive_ok = if use_adpcm_48k {
                    let silence = encode_adpcm_stereo_frame(&[], &[], &mut st_l, &mut st_r);
                    send_audio_stream_chunk(stream, chunked_enc_key.as_ref(), &silence)
                } else {
                    let silent_chunk = [0u8; 960];
                    send_audio_stream_chunk(stream, chunked_enc_key.as_ref(), &silent_chunk)
                };
                if !keepalive_ok {
                    break;
                }
                std::thread::sleep(Duration::from_millis(45));
                let target_id = if reopen_fail_streak < 2 {
                    pending_switched_id
                        .clone()
                        .or_else(configured_loopback_device_id)
                } else {
                    pending_switched_id = None;
                    configured_loopback_device_id()
                };
                match open_wasapi_capture_client(&enumerator, true, target_id.as_deref(), 300_000) {
                    Ok(reopened) => {
                        active = Some(reopened);
                        reopen_fail_streak = 0;
                        if follow_default {
                            active_device_id = pending_switched_id
                                .take()
                                .or_else(|| default_render_endpoint_id(&enumerator));
                        } else {
                            pending_switched_id = None;
                        }
                        frac_pos = 0.0;
                        src_l.clear();
                        src_r.clear();
                        ring_l.clear();
                        ring_r.clear();
                        st_l = ImaAdpcmState::default();
                        st_r = ImaAdpcmState::default();
                        logger::event("[phone-drop] hot-swapped PC loopback audio device seamlessly");
                    }
                    Err(e) => {
                        reopen_fail_streak = reopen_fail_streak.saturating_add(1);
                        if reopen_fail_streak == 1 || reopen_fail_streak % 10 == 0 {
                            logger::warn(&format!("[phone-drop] audio hot-swap reopen pending (attempt {}): {e}", reopen_fail_streak));
                        }
                        // Keep emitting silence keepalive frames across retry delay so playback stays continuous
                        if use_adpcm_48k {
                            let silence = encode_adpcm_stereo_frame(&[], &[], &mut st_l, &mut st_r);
                            if !send_audio_stream_chunk(stream, chunked_enc_key.as_ref(), &silence) {
                                break;
                            }
                        } else {
                            let silent_chunk = [0u8; 960];
                            if !send_audio_stream_chunk(stream, chunked_enc_key.as_ref(), &silent_chunk) {
                                break;
                            }
                        }
                        let backoff_ms = (75u64 << reopen_fail_streak.saturating_sub(1).min(3)).min(600);
                        std::thread::sleep(Duration::from_millis(backoff_ms));
                        continue;
                    }
                }
            }

            std::thread::sleep(Duration::from_millis(10));
            let Some((ref _client, ref cap, spec)) = active else {
                continue;
            };
            let ratio = spec.sample_rate.max(8_000) as f64 / target_hz;
            src_l.clear();
            src_r.clear();
            let mut need_reopen = false;

            loop {
                let pkt = match cap.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(err) => {
                        if is_wasapi_device_lost_hresult(err.code().0) {
                            need_reopen = true;
                        }
                        break;
                    }
                };
                if pkt == 0 {
                    break;
                }
                let mut ptr: *mut u8 = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                if let Err(err) = cap.GetBuffer(&mut ptr, &mut frames, &mut flags, None, None) {
                    if is_wasapi_device_lost_hresult(err.code().0) {
                        need_reopen = true;
                    }
                    break;
                }
                let silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || ptr.is_null();
                if silent {
                    for _ in 0..frames {
                        src_l.push(0.0);
                        src_r.push(0.0);
                    }
                } else {
                    let frame_bytes = spec.channels.max(1) * (spec.bits_per_sample as usize / 8).max(1);
                    let total_bytes = frames as usize * frame_bytes;
                    let bytes = std::slice::from_raw_parts(ptr, total_bytes);
                    for f in 0..frames as usize {
                        let (l, r) = decode_wasapi_frame_to_stereo(bytes, f, spec);
                        src_l.push(l);
                        src_r.push(r);
                    }
                }
                let _ = cap.ReleaseBuffer(frames);
            }

            if need_reopen {
                device_changed.store(true, Ordering::Release);
                continue;
            }

            if src_l.is_empty() {
                if use_adpcm_48k {
                    idle_ticks += 1;
                    if idle_ticks >= 2 {
                        idle_ticks = 0;
                        let silence = encode_adpcm_stereo_frame(&[], &[], &mut st_l, &mut st_r);
                        if !send_audio_stream_chunk(stream, chunked_enc_key.as_ref(), &silence) {
                            break;
                        }
                    }
                } else {
                    // Keepalive minimal 10ms silence when Windows renders zero audio packets
                    let silent_chunk = [0u8; 960];
                    if !send_audio_stream_chunk(stream, chunked_enc_key.as_ref(), &silent_chunk) {
                        break;
                    }
                }
                continue;
            }
            idle_ticks = 0;

            pcm_out.clear();
            let n_in = src_l.len();
            while (frac_pos + 1.0) < n_in as f64 {
                let i0 = frac_pos.floor() as usize;
                let t = (frac_pos - i0 as f64) as f32;
                let l = src_l[i0] + (src_l[i0 + 1] - src_l[i0]) * t;
                let r = src_r[i0] + (src_r[i0 + 1] - src_r[i0]) * t;
                let il = (l.clamp(-1.0, 1.0) * 32767.0) as i16;
                let ir = (r.clamp(-1.0, 1.0) * 32767.0) as i16;
                if use_adpcm_48k {
                    ring_l.push(il);
                    ring_r.push(ir);
                } else {
                    pcm_out.extend_from_slice(&il.to_le_bytes());
                    pcm_out.extend_from_slice(&ir.to_le_bytes());
                }
                frac_pos += ratio;
            }
            frac_pos -= n_in as f64;
            if frac_pos < 0.0 {
                frac_pos = 0.0;
            }

            if use_adpcm_48k {
                while ring_l.len() >= ADPCM_FRAME_SAMPLES {
                    let pkt = encode_adpcm_stereo_frame(
                        &ring_l[..ADPCM_FRAME_SAMPLES],
                        &ring_r[..ADPCM_FRAME_SAMPLES],
                        &mut st_l,
                        &mut st_r,
                    );
                    ring_l.drain(..ADPCM_FRAME_SAMPLES);
                    ring_r.drain(..ADPCM_FRAME_SAMPLES);
                    if !send_audio_stream_chunk(stream, chunked_enc_key.as_ref(), &pkt) {
                        if let Some((client, _, _)) = active.take() {
                            let _ = client.Stop();
                        }
                        return;
                    }
                }
            } else if !pcm_out.is_empty()
                && !send_audio_stream_chunk(stream, chunked_enc_key.as_ref(), &pcm_out)
            {
                break;
            }
        }
        if let Some((client, _, _)) = active.take() {
            let _ = client.Stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ima_adpcm_48khz_stereo_roundtrip_preserves_waveform() {
        let mut pcm_l = Vec::with_capacity(ADPCM_FRAME_SAMPLES * 2);
        let mut pcm_r = Vec::with_capacity(ADPCM_FRAME_SAMPLES * 2);
        for i in 0..(ADPCM_FRAME_SAMPLES * 2) {
            let t = i as f32 / 48_000.0;
            pcm_l.push((f32::sin(2.0 * std::f32::consts::PI * 440.0 * t) * 18_000.0) as i16);
            pcm_r.push((f32::cos(2.0 * std::f32::consts::PI * 660.0 * t) * 18_000.0) as i16);
        }

        let mut st_l = ImaAdpcmState::default();
        let mut st_r = ImaAdpcmState::default();
        // Frame 1 adapts step index from initial 0; Frame 2 represents steady-state streaming.
        let pkt1 = encode_adpcm_stereo_frame(
            &pcm_l[..ADPCM_FRAME_SAMPLES],
            &pcm_r[..ADPCM_FRAME_SAMPLES],
            &mut st_l,
            &mut st_r,
        );
        let pkt2 = encode_adpcm_stereo_frame(
            &pcm_l[ADPCM_FRAME_SAMPLES..],
            &pcm_r[ADPCM_FRAME_SAMPLES..],
            &mut st_l,
            &mut st_r,
        );
        assert_eq!(pkt1.len(), 10 + (ADPCM_FRAME_SAMPLES - 1));
        assert_eq!(pkt2.len(), 10 + (ADPCM_FRAME_SAMPLES - 1));
        assert_eq!(&pkt2[..2], b"NA");

        let decoded1 = decode_adpcm_stereo_frame(&pkt1).expect("valid adpcm frame 1");
        let decoded2 = decode_adpcm_stereo_frame(&pkt2).expect("valid adpcm frame 2");
        assert_eq!(decoded1.len(), ADPCM_FRAME_SAMPLES * 2);
        assert_eq!(decoded2.len(), ADPCM_FRAME_SAMPLES * 2);

        let mut max_err = 0i32;
        let mut sq_err = 0f64;
        for i in 0..ADPCM_FRAME_SAMPLES {
            let dl = (decoded2[i * 2] as i32 - pcm_l[ADPCM_FRAME_SAMPLES + i] as i32).abs();
            let dr = (decoded2[i * 2 + 1] as i32 - pcm_r[ADPCM_FRAME_SAMPLES + i] as i32).abs();
            max_err = max_err.max(dl).max(dr);
            sq_err += (dl as f64).powi(2) + (dr as f64).powi(2);
        }
        let rms = (sq_err / (ADPCM_FRAME_SAMPLES * 2) as f64).sqrt();
        assert!(max_err < 1800, "unexpectedly large steady-state ADPCM error: {max_err}");
        assert!(rms < 550.0, "unexpectedly high steady-state ADPCM RMS error: {rms:.1}");

        let silence = encode_adpcm_stereo_frame(&[], &[], &mut st_l, &mut st_r);
        assert_eq!(silence.len(), 10);
        let decoded_sil = decode_adpcm_stereo_frame(&silence).expect("valid silence frame");
        assert_eq!(decoded_sil.len(), ADPCM_FRAME_SAMPLES * 2);
        assert!(decoded_sil.iter().all(|&s| s == 0));
    }

    #[test]
    fn file_thumb_size_clamping_and_extension_dispatch() {
        // Size clamping supports fast high-res 1280px previews and floors at 64px.
        assert_eq!(clamp_file_thumb_dim(0), 64);
        assert_eq!(clamp_file_thumb_dim(32), 64);
        assert_eq!(clamp_file_thumb_dim(160), 160);
        assert_eq!(clamp_file_thumb_dim(512), 512);
        assert_eq!(clamp_file_thumb_dim(1280), 1280);
        assert_eq!(clamp_file_thumb_dim(4096), 1280);

        // Video, PDF, Image, and Other extension dispatch (case-insensitive & dot-tolerant).
        for ext in ["mp4", ".MP4", "mov", "MOV", "mkv", "webm", "m4v", "avi", "wmv"] {
            assert_eq!(classify_file_thumb_ext(ext), FileThumbKind::Video, "ext={ext}");
        }
        for ext in ["pdf", ".PDF", "Pdf"] {
            assert_eq!(classify_file_thumb_ext(ext), FileThumbKind::Pdf, "ext={ext}");
        }
        for ext in ["png", "jpg", "jpeg", "webp", "bmp", "gif", "ico", "tif", "tiff"] {
            assert_eq!(classify_file_thumb_ext(ext), FileThumbKind::Image, "ext={ext}");
        }
        for ext in ["", "txt", "zip", "docx", "exe"] {
            assert_eq!(classify_file_thumb_ext(ext), FileThumbKind::Other, "ext={ext}");
        }

        // Verify real 1280px image thumbnail generation and WinRT PDF page-1 thumbnail generation.
        let tmp_dir = std::env::temp_dir().join(format!("nens_thumb_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).unwrap();

        let img_path = tmp_dir.join("sample.png");
        let mut bgra = vec![0u8; 1600 * 900 * 4];
        for px in bgra.chunks_exact_mut(4) {
            px[0] = 0xF8;
            px[1] = 0xBD;
            px[2] = 0x38;
            px[3] = 0xFF;
        }
        let png = crate::win32::ocr::bgra_to_png_bytes(1600, 900, &bgra).expect("encode test png");
        fs::write(&img_path, png).unwrap();
        let jpg_1280 = extract_file_thumbnail_jpeg(&img_path, 1280).expect("1280px image thumb");
        assert!(jpg_1280.starts_with(&[0xFF, 0xD8]), "expected JPEG header");
        let (dw, dh) = crate::util::clipboard::probe_image_dimensions(&jpg_1280).expect("probe thumb dims");
        assert_eq!(dw, 1280);
        assert_eq!(dh, 720);

        let pdf_path = tmp_dir.join("sample.pdf");
        let page_jpg = extract_file_thumbnail_jpeg(&img_path, 400).expect("page jpeg");
        let pdf_bytes = crate::widgets::transform_studio::build_multi_image_pdf(&[(400, 225, page_jpg)]);
        fs::write(&pdf_path, pdf_bytes).unwrap();
        let pdf_thumb = extract_file_thumbnail_jpeg(&pdf_path, 320).expect("pdf page 1 thumb");
        assert!(pdf_thumb.starts_with(&[0xFF, 0xD8]), "expected JPEG header for PDF thumb");

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}

