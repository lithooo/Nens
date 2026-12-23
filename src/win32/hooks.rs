//! Global hotkeys, system tray icon & context menu, native file pickers, and gentle prayer chime.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SendInput, UnregisterHotKey, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD,
    KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MOD_NOREPEAT, VIRTUAL_KEY, VK_CONTROL, VK_LWIN,
    VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, Shell_NotifyIconW,
    FOS_FILEMUSTEXIST, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, NIF_ICON,
    NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CreatePopupMenu, DestroyMenu, DispatchMessageW, GetCursorPos,
    GetMessageW, GetSystemMetrics, LoadIconW, LoadImageW, PeekMessageW, PostMessageW,
    PostThreadMessageW, RegisterWindowMessageW, SetForegroundWindow, SetWindowsHookExW,
    TrackPopupMenu, TranslateMessage, UnhookWindowsHookEx, HICON, IDI_APPLICATION, IMAGE_ICON,
    LR_DEFAULTCOLOR, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, MSLLHOOKSTRUCT,
    PM_NOREMOVE, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RETURNCMD, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_NCLBUTTONDOWN, WM_NCRBUTTONDOWN,
    WM_QUIT, WM_RBUTTONDOWN,
};

use crate::config::{AppConfig, HotkeySpec};
use crate::logger;
use crate::util::clipboard;
use crate::win32::fullscreen::MonitorRect;

pub const HOTKEY_AI_ID: i32 = 0x4E41;
pub const HOTKEY_SNIP_ID: i32 = 0x4E42;
pub const HOTKEY_OCR_ID: i32 = 0x4E43;
pub const HOTKEY_QUICK_AI_ID: i32 = 0x4E44;
pub const HOTKEY_RECORDER_ID: i32 = 0x4E45;
pub const HOTKEY_DICTATION_ID: i32 = 0x4E46;
pub const HOTKEY_TRANSLATE_ID: i32 = 0x4E47;
pub const HOTKEY_COMMAND_PALETTE_ID: i32 = 0x4E48;
pub const WM_APP_TRAY: u32 = 0x8000 + 30;
pub const WM_APP_OUTSIDE_CLICK: u32 = 0x8000 + 37;

static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);
static NOTCH_HWND_RAW: AtomicUsize = AtomicUsize::new(0);
static NOTCH_RECT_L: AtomicI32 = AtomicI32::new(0);
static NOTCH_RECT_T: AtomicI32 = AtomicI32::new(0);
static NOTCH_RECT_R: AtomicI32 = AtomicI32::new(0);
static NOTCH_RECT_B: AtomicI32 = AtomicI32::new(0);

pub fn update_notch_screen_bounds(hwnd: HWND, l: i32, t: i32, r: i32, b: i32) {
    NOTCH_HWND_RAW.store(hwnd.0 as usize, Ordering::Relaxed);
    NOTCH_RECT_L.store(l, Ordering::Relaxed);
    NOTCH_RECT_T.store(t, Ordering::Relaxed);
    NOTCH_RECT_R.store(r, Ordering::Relaxed);
    NOTCH_RECT_B.store(b, Ordering::Relaxed);
}

/// Runs WH_MOUSE_LL on a dedicated zero-contention OS hook thread so main UI rendering,
/// VSync, or sleeps NEVER stall Windows global mouse cursor responsiveness.
pub fn set_outside_click_hook_enabled(hwnd: HWND, enable: bool) {
    NOTCH_HWND_RAW.store(hwnd.0 as usize, Ordering::Relaxed);
    HOOK_ACTIVE.store(enable, Ordering::Release);
    if enable {
        if HOOK_THREAD_ID.load(Ordering::Acquire) == 0 {
            let _ = std::thread::Builder::new()
                .name("MyNotchMouseHook".to_string())
                .spawn(|| {
                    unsafe {
                        let mut msg = MSG::default();
                        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                        let tid = GetCurrentThreadId();
                        HOOK_THREAD_ID.store(tid, Ordering::Release);
                        let hhk = SetWindowsHookExW(
                            WH_MOUSE_LL,
                            Some(low_level_mouse_proc),
                            None,
                            0,
                        );
                        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                        if let Ok(h) = hhk {
                            let _ = UnhookWindowsHookEx(h);
                        }
                        HOOK_THREAD_ID.store(0, Ordering::Release);
                    }
                });
        }
    } else {
        let tid = HOOK_THREAD_ID.swap(0, Ordering::AcqRel);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

unsafe extern "system" fn low_level_mouse_proc(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    // Strictly lock-free, <2µs fast-path: ignore WM_MOUSEMOVE completely,
    // process only button-down outside notch bounds via async PostMessageW.
    if n_code >= 0 && HOOK_ACTIVE.load(Ordering::Relaxed) {
        let msg = w_param.0 as u32;
        if matches!(
            msg,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN
        ) {
            let info = &*(l_param.0 as *const MSLLHOOKSTRUCT);
            let l = NOTCH_RECT_L.load(Ordering::Relaxed);
            let t = NOTCH_RECT_T.load(Ordering::Relaxed);
            let r = NOTCH_RECT_R.load(Ordering::Relaxed);
            let b = NOTCH_RECT_B.load(Ordering::Relaxed);
            let pt = info.pt;
            let inside = r > l && pt.x >= l && pt.x <= r && pt.y >= t && pt.y <= b;
            if !inside {
                let raw = NOTCH_HWND_RAW.load(Ordering::Relaxed);
                if raw != 0 {
                    let _ = PostMessageW(
                        Some(HWND(raw as _)),
                        WM_APP_OUTSIDE_CLICK,
                        WPARAM(pt.x as isize as usize),
                        LPARAM(pt.y as isize),
                    );
                }
            }
        }
    }
    CallNextHookEx(None, n_code, w_param, l_param)
}

pub const MENU_TOGGLE_EXPAND: u32 = 1001;
pub const MENU_OPEN_AI: u32 = 1002;
pub const MENU_SNIP_AI: u32 = 1004;
pub const MENU_OCR_SCREEN: u32 = 1005;
pub const MENU_QUICK_AI: u32 = 1006;
pub const MENU_OPEN_PRAYER: u32 = 1003;
pub const MENU_FIND_PHONE: u32 = 1007;
pub const MENU_STARTUP: u32 = 1020;
pub const MENU_SETTINGS: u32 = 1030;
pub const MENU_EXPORT_DIAGNOSTICS: u32 = 1031;
pub const MENU_EXIT: u32 = 1099;
pub const MENU_DISPLAY_BASE: u32 = 1200;

pub fn register_ai_hotkey(hwnd: HWND, spec: HotkeySpec) -> Result<(), String> {
    register_hotkey_id(hwnd, HOTKEY_AI_ID, "AI", spec)
}

pub fn register_snip_hotkey(hwnd: HWND, spec: HotkeySpec) -> Result<(), String> {
    register_hotkey_id(hwnd, HOTKEY_SNIP_ID, "Snip-to-AI", spec)
}

pub fn register_ocr_hotkey(hwnd: HWND, spec: HotkeySpec) -> Result<(), String> {
    register_hotkey_id(hwnd, HOTKEY_OCR_ID, "Screen OCR", spec)
}

pub fn register_quick_ai_hotkey(hwnd: HWND, spec: HotkeySpec) -> Result<(), String> {
    register_hotkey_id(hwnd, HOTKEY_QUICK_AI_ID, "Instant AI Translate/Explain", spec)
}

pub fn register_recorder_hotkey(hwnd: HWND, spec: HotkeySpec) -> Result<(), String> {
    register_hotkey_id(hwnd, HOTKEY_RECORDER_ID, "Recorder Studio", spec)
}

pub fn register_dictation_hotkey(hwnd: HWND, spec: HotkeySpec) -> Result<(), String> {
    register_hotkey_id(hwnd, HOTKEY_DICTATION_ID, "Global Voice Dictation", spec)
}

pub fn register_translate_hotkey(hwnd: HWND, spec: HotkeySpec) -> Result<(), String> {
    register_hotkey_id(hwnd, HOTKEY_TRANSLATE_ID, "Instant AR/EN Translator", spec)
}

pub fn register_command_palette_hotkey(hwnd: HWND, spec: HotkeySpec) -> Result<(), String> {
    register_hotkey_id(hwnd, HOTKEY_COMMAND_PALETTE_ID, "Command Palette", spec)
}

pub fn unregister_command_palette_hotkey(hwnd: HWND) {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_COMMAND_PALETTE_ID);
    }
}

fn register_hotkey_id(hwnd: HWND, id: i32, label: &str, spec: HotkeySpec) -> Result<(), String> {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), id);
        let mods = HOT_KEY_MODIFIERS(spec.modifiers | MOD_NOREPEAT.0);
        match RegisterHotKey(Some(hwnd), id, mods, spec.vk) {
            Ok(()) => {
                logger::info(&format!(
                    "Registered global {label} hotkey: {} (mods=0x{:X}, vk=0x{:X})",
                    spec.display_string(),
                    spec.modifiers,
                    spec.vk
                ));
                Ok(())
            }
            Err(e) => {
                let msg = format!("RegisterHotKey {label} ({}) failed: {e}", spec.display_string());
                logger::error(&msg);
                Err(msg)
            }
        }
    }
}

pub fn unregister_all_hotkeys(hwnd: HWND) {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_AI_ID);
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_SNIP_ID);
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_OCR_ID);
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_QUICK_AI_ID);
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_RECORDER_ID);
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_DICTATION_ID);
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_TRANSLATE_ID);
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY_COMMAND_PALETTE_ID);
    }
}

pub fn register_taskbar_created_msg() -> u32 {
    let name: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
    unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) }
}

pub fn load_app_icon(small: bool) -> HICON {
    unsafe {
        if let Ok(hinst) = GetModuleHandleW(None) {
            let (cx, cy) = if small {
                (GetSystemMetrics(SM_CXSMICON).max(16), GetSystemMetrics(SM_CYSMICON).max(16))
            } else {
                (GetSystemMetrics(SM_CXICON).max(32), GetSystemMetrics(SM_CYICON).max(32))
            };
            if let Ok(handle) = LoadImageW(
                Some(hinst.into()),
                PCWSTR(1usize as *const u16),
                IMAGE_ICON,
                cx,
                cy,
                LR_DEFAULTCOLOR,
            ) {
                if !handle.is_invalid() {
                    return HICON(handle.0);
                }
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

pub fn add_tray_icon(hwnd: HWND) {
    unsafe {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: load_app_icon(true),
            ..Default::default()
        };
        let tip = "Nens — Adaptive Floating Notch\0";
        for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16()) {
            *dst = src;
        }
        if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            logger::info("System tray icon added (NIM_ADD)");
        } else {
            logger::warn("Shell_NotifyIconW(NIM_ADD) returned FALSE");
        }
    }
}

pub fn remove_tray_icon(hwnd: HWND) {
    unsafe {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

#[derive(Debug, Clone, Copy)]
pub enum TrayAction {
    ToggleExpand,
    OpenAi,
    SnipToAi,
    ScreenOcr,
    QuickAiSelection,
    OpenPrayer,
    FindMyPhone,
    ToggleStartup,
    SelectDisplay(usize),
    OpenSettings,
    ExportDiagnostics,
    Exit,
}

pub fn show_tray_menu(
    hwnd: HWND,
    cfg: &AppConfig,
    monitors: &[MonitorRect],
) -> Option<TrayAction> {
    unsafe {
        let Ok(hmenu) = CreatePopupMenu() else {
            return None;
        };
        let h_disp_sub = CreatePopupMenu().ok();

        let add_str = |menu, id: u32, label: &str, checked: bool| {
            let w: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
            let flags = if checked {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(w.as_ptr()));
        };

        add_str(hmenu, MENU_TOGGLE_EXPAND, "Toggle Notch", false);
        add_str(
            hmenu,
            MENU_OPEN_AI,
            &format!("Ask Gemini ({})", cfg.ai_hotkey.display_string()),
            false,
        );
        add_str(
            hmenu,
            MENU_SNIP_AI,
            &format!("Snip Screen to AI ({})", cfg.snip_hotkey.display_string()),
            false,
        );
        add_str(
            hmenu,
            MENU_OCR_SCREEN,
            &format!("Screen OCR AR/EN ({})", cfg.ocr_hotkey.display_string()),
            false,
        );
        add_str(
            hmenu,
            MENU_QUICK_AI,
            &format!(
                "Instant AI {} ({})",
                cfg.ai_quick_action_mode.label(),
                cfg.ai_quick_action_hotkey.display_string()
            ),
            false,
        );
        add_str(hmenu, MENU_OPEN_PRAYER, "Prayer Times (Egypt)", false);
        if let Some(ref dev) = cfg.phone_drop.paired_device {
            add_str(
                hmenu,
                MENU_FIND_PHONE,
                &format!("Find My Phone — Ring ({})", dev.phone_name),
                false,
            );
        }
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

        if let Some(sub) = h_disp_sub {
            for (idx, m) in monitors.iter().enumerate() {
                let w_px = m.rect.right - m.rect.left;
                let h_px = m.rect.bottom - m.rect.top;
                let tag = if m.is_primary { "Primary" } else { "Display" };
                add_str(
                    sub,
                    MENU_DISPLAY_BASE + idx as u32,
                    &format!("{idx}: {tag} ({w_px}x{h_px})"),
                    cfg.monitor_index == idx,
                );
            }
            let w: Vec<u16> = "Display\0".encode_utf16().collect();
            let _ = AppendMenuW(hmenu, MF_POPUP, sub.0 as usize, PCWSTR(w.as_ptr()));
        }

        add_str(
            hmenu,
            MENU_STARTUP,
            "Start with Windows",
            cfg.launch_at_startup,
        );
        add_str(hmenu, MENU_SETTINGS, "Settings...", false);
        add_str(hmenu, MENU_EXPORT_DIAGNOSTICS, "Export Diagnostics ZIP", false);
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
        add_str(hmenu, MENU_EXIT, "Exit Nens", false);

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);

        let cmd = TrackPopupMenu(
            hmenu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            pt.x,
            pt.y,
            Some(0),
            hwnd,
            None,
        );

        let _ = PostMessageW(Some(hwnd), 0, WPARAM(0), LPARAM(0));
        if let Some(sub) = h_disp_sub {
            let _ = DestroyMenu(sub);
        }
        let _ = DestroyMenu(hmenu);

        let cid = cmd.0 as u32;
        match cid {
            MENU_TOGGLE_EXPAND => Some(TrayAction::ToggleExpand),
            MENU_OPEN_AI => Some(TrayAction::OpenAi),
            MENU_SNIP_AI => Some(TrayAction::SnipToAi),
            MENU_OCR_SCREEN => Some(TrayAction::ScreenOcr),
            MENU_QUICK_AI => Some(TrayAction::QuickAiSelection),
            MENU_OPEN_PRAYER => Some(TrayAction::OpenPrayer),
            MENU_FIND_PHONE => Some(TrayAction::FindMyPhone),
            MENU_STARTUP => Some(TrayAction::ToggleStartup),
            MENU_SETTINGS => Some(TrayAction::OpenSettings),
            MENU_EXPORT_DIAGNOSTICS => Some(TrayAction::ExportDiagnostics),
            MENU_EXIT => Some(TrayAction::Exit),
            x if x >= MENU_DISPLAY_BASE && x < MENU_DISPLAY_BASE + 32 => {
                Some(TrayAction::SelectDisplay((x - MENU_DISPLAY_BASE) as usize))
            }
            _ => None,
        }
    }
}

pub fn play_prayer_chime() {
    unsafe {
        let alias: Vec<u16> = "SystemNotification\0".encode_utf16().collect();
        let _ = PlaySoundW(
            PCWSTR(alias.as_ptr()),
            None,
            SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

/// Captures currently highlighted text in the active Windows app by sending `Ctrl+C`
/// and restores the user's prior clipboard snapshot cleanly so existing clipboard contents are not lost.
pub fn capture_selected_text_non_destructive(
    hwnd: HWND,
    suppress_next_clip_update: &mut bool,
) -> Option<String> {
    let backup_text = clipboard::read_text(hwnd);
    let backup_img = if backup_text.is_none() {
        clipboard::read_image(hwnd)
    } else {
        None
    };

    *suppress_next_clip_update = true;
    let seq_before = unsafe { GetClipboardSequenceNumber() };

    let key_ev = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };

    // Release Alt/Shift/Win modifiers from the global hotkey, then send Ctrl+C
    let seq = [
        key_ev(VK_MENU, KEYEVENTF_KEYUP),
        key_ev(VK_SHIFT, KEYEVENTF_KEYUP),
        key_ev(VK_LWIN, KEYEVENTF_KEYUP),
        key_ev(VK_RWIN, KEYEVENTF_KEYUP),
        key_ev(VK_CONTROL, KEYBD_EVENT_FLAGS(0)),
        key_ev(VIRTUAL_KEY(b'C' as u16), KEYBD_EVENT_FLAGS(0)),
        key_ev(VIRTUAL_KEY(b'C' as u16), KEYEVENTF_KEYUP),
        key_ev(VK_CONTROL, KEYEVENTF_KEYUP),
    ];
    unsafe {
        let _ = SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
    }

    let mut copied: Option<String> = None;
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(16));
        let cur_seq = unsafe { GetClipboardSequenceNumber() };
        if cur_seq != seq_before {
            if let Some(txt) = clipboard::read_text(hwnd) {
                let tr = txt.trim().to_string();
                if !tr.is_empty() {
                    copied = Some(tr);
                    break;
                }
            }
        }
    }

    if copied.is_some() {
        *suppress_next_clip_update = true;
        if let Some(prev) = backup_text {
            let _ = clipboard::write_text(hwnd, &prev);
        } else if let Some(img) = backup_img {
            let _ = clipboard::write_image(hwnd, &img);
        }
    } else {
        *suppress_next_clip_update = false;
    }
    copied
}

pub fn pick_any_attachment_file(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog
            .SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)
            .ok()?;

        let all_n: Vec<u16> = "Supported AI Files\0".encode_utf16().collect();
        let all_s: Vec<u16> = "*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif;*.pdf;*.txt;*.md;*.csv;*.json;*.xml;*.docx;*.rs;*.py;*.js;*.ts;*.cpp;*.c;*.h;*.html;*.css;*.mp3;*.wav;*.m4a;*.ogg;*.mp4;*.mov;*.webm\0"
            .encode_utf16()
            .collect();
        let any_n: Vec<u16> = "All Files\0".encode_utf16().collect();
        let any_s: Vec<u16> = "*.*\0".encode_utf16().collect();
        let filters = [
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(all_n.as_ptr()),
                pszSpec: PCWSTR(all_s.as_ptr()),
            },
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(any_n.as_ptr()),
                pszSpec: PCWSTR(any_s.as_ptr()),
            },
        ];
        let _ = dialog.SetFileTypes(&filters);
        let _ = dialog.Show(Some(owner));
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok()?;
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

pub fn save_image_file_dialog(owner: HWND, default_name: &str) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetOptions(FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST);
        let name_w: Vec<u16> = format!("{default_name}\0").encode_utf16().collect();
        let _ = dialog.SetFileName(PCWSTR(name_w.as_ptr()));
        let ext_w: Vec<u16> = "png\0".encode_utf16().collect();
        let _ = dialog.SetDefaultExtension(PCWSTR(ext_w.as_ptr()));
        let png_n: Vec<u16> = "PNG Image\0".encode_utf16().collect();
        let png_s: Vec<u16> = "*.png\0".encode_utf16().collect();
        let all_n: Vec<u16> = "All Images\0".encode_utf16().collect();
        let all_s: Vec<u16> = "*.png;*.jpg;*.jpeg;*.webp;*.bmp\0".encode_utf16().collect();
        let filters = [
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(png_n.as_ptr()),
                pszSpec: PCWSTR(png_s.as_ptr()),
            },
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(all_n.as_ptr()),
                pszSpec: PCWSTR(all_s.as_ptr()),
            },
        ];
        let _ = dialog.SetFileTypes(&filters);
        if dialog.Show(Some(owner)).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok()?;
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

#[allow(dead_code)]
pub fn pick_image_file(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog
            .SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)
            .ok()?;

        let name: Vec<u16> = "Images\0".encode_utf16().collect();
        let spec: Vec<u16> = "*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif\0"
            .encode_utf16()
            .collect();
        let filters = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(spec.as_ptr()),
        }];
        let _ = dialog.SetFileTypes(&filters);
        let _ = dialog.Show(Some(owner));
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok()?;
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

pub fn pick_audio_file(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog
            .SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)
            .ok()?;

        let aud_n: Vec<u16> = "Audio Files (WAV, MP3, OGG, M4A, FLAC)\0".encode_utf16().collect();
        let aud_s: Vec<u16> = "*.wav;*.mp3;*.ogg;*.m4a;*.flac;*.aac;*.wma\0"
            .encode_utf16()
            .collect();
        let any_n: Vec<u16> = "All Files\0".encode_utf16().collect();
        let any_s: Vec<u16> = "*.*\0".encode_utf16().collect();
        let filters = [
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(aud_n.as_ptr()),
                pszSpec: PCWSTR(aud_s.as_ptr()),
            },
            COMDLG_FILTERSPEC {
                pszName: PCWSTR(any_n.as_ptr()),
                pszSpec: PCWSTR(any_s.as_ptr()),
            },
        ];
        let _ = dialog.SetFileTypes(&filters);
        if dialog.Show(Some(owner)).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok()?;
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

pub fn pick_folder_dialog(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog
            .SetOptions(FOS_PICKFOLDERS | FOS_PATHMUSTEXIST)
            .ok()?;
        if dialog.Show(Some(owner)).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok()?;
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

pub fn save_json_backup_dialog(owner: HWND, default_name: &str) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetOptions(FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST);
        let name_w: Vec<u16> = format!("{default_name}\0").encode_utf16().collect();
        let _ = dialog.SetFileName(PCWSTR(name_w.as_ptr()));
        let ext_w: Vec<u16> = "json\0".encode_utf16().collect();
        let _ = dialog.SetDefaultExtension(PCWSTR(ext_w.as_ptr()));
        let j_n: Vec<u16> = "Nens Backup (*.json)\0".encode_utf16().collect();
        let j_s: Vec<u16> = "*.json\0".encode_utf16().collect();
        let filters = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(j_n.as_ptr()),
            pszSpec: PCWSTR(j_s.as_ptr()),
        }];
        let _ = dialog.SetFileTypes(&filters);
        if dialog.Show(Some(owner)).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok()?;
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

pub fn open_json_backup_dialog(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog
            .SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)
            .ok()?;
        let j_n: Vec<u16> = "Nens Backup (*.json)\0".encode_utf16().collect();
        let j_s: Vec<u16> = "*.json\0".encode_utf16().collect();
        let filters = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(j_n.as_ptr()),
            pszSpec: PCWSTR(j_s.as_ptr()),
        }];
        let _ = dialog.SetFileTypes(&filters);
        if dialog.Show(Some(owner)).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok()?;
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

pub fn save_nens_profile_dialog(owner: HWND, default_name: &str) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetOptions(FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST);
        let name_w: Vec<u16> = format!("{default_name}\0").encode_utf16().collect();
        let _ = dialog.SetFileName(PCWSTR(name_w.as_ptr()));
        let ext_w: Vec<u16> = "nensprofile\0".encode_utf16().collect();
        let _ = dialog.SetDefaultExtension(PCWSTR(ext_w.as_ptr()));
        let p_n: Vec<u16> = "Nens Profile (*.nensprofile)\0".encode_utf16().collect();
        let p_s: Vec<u16> = "*.nensprofile\0".encode_utf16().collect();
        let filters = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(p_n.as_ptr()),
            pszSpec: PCWSTR(p_s.as_ptr()),
        }];
        let _ = dialog.SetFileTypes(&filters);
        if dialog.Show(Some(owner)).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok()?;
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}

pub fn open_nens_profile_dialog(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog
            .SetOptions(FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)
            .ok()?;
        let p_n: Vec<u16> = "Nens Profile (*.nensprofile)\0".encode_utf16().collect();
        let p_s: Vec<u16> = "*.nensprofile;*.json\0".encode_utf16().collect();
        let filters = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(p_n.as_ptr()),
            pszSpec: PCWSTR(p_s.as_ptr()),
        }];
        let _ = dialog.SetFileTypes(&filters);
        if dialog.Show(Some(owner)).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok()?;
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        Some(PathBuf::from(path_str))
    }
}
