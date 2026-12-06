//! Live Windows Toast Notification listener (`Windows.UI.Notifications.Management.UserNotificationListener`)
//! with reply support (window focus + text injection), mark-read/dismiss, and per-app muting.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use windows::core::BOOL;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{
    KnownNotificationBindings, NotificationKinds, UserNotificationChangedEventArgs,
    UserNotificationChangedKind,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible, PostMessageW,
    SetForegroundWindow, ShowWindow, SW_RESTORE,
};

use crate::logger;
use crate::widgets::dictation::inject_text_into_active_app;

pub const WM_APP_WIN_NOTIFICATION: u32 = 0x8000 + 44;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct NotchNotification {
    pub id: u32,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub received_tick_ms: u64,
}

pub type NotificationMailbox = Arc<Mutex<Vec<NotchNotification>>>;

enum NotifCmd {
    Remove(u32),
}

pub struct NotificationMonitor {
    enabled: bool,
    stop: Option<Arc<AtomicBool>>,
    cmd_tx: Option<mpsc::Sender<NotifCmd>>,
    pub muted_apps: Arc<Mutex<Vec<String>>>,
    pub mailbox: NotificationMailbox,
}

impl NotificationMonitor {
    pub fn new() -> Self {
        Self {
            enabled: false,
            stop: None,
            cmd_tx: None,
            muted_apps: Arc::new(Mutex::new(Vec::new())),
            mailbox: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn set_muted_apps(&self, apps: &[String]) {
        if let Ok(mut g) = self.muted_apps.lock() {
            *g = apps.to_vec();
        }
    }

    pub fn dismiss_os_notification(&self, id: u32) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(NotifCmd::Remove(id));
        }
    }

    pub fn set_enabled(&mut self, hwnd: HWND, enable: bool) {
        if enable == self.enabled {
            return;
        }
        if enable {
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = stop.clone();
            let mb = self.mailbox.clone();
            let muted = self.muted_apps.clone();
            let (cmd_tx, cmd_rx) = mpsc::channel();
            let hwnd_raw = hwnd.0 as usize;
            std::thread::spawn(move || unsafe {
                let init = RoInitialize(RO_INIT_MULTITHREADED).is_ok();
                run_notification_listener(hwnd_raw, stop_bg, mb, muted, cmd_rx);
                if init {
                    RoUninitialize();
                }
            });
            self.stop = Some(stop);
            self.cmd_tx = Some(cmd_tx);
            self.enabled = true;
        } else {
            self.stop_now();
        }
    }

    pub fn stop_now(&mut self) {
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::SeqCst);
        }
        self.cmd_tx = None;
        self.enabled = false;
    }
}

impl Drop for NotificationMonitor {
    fn drop(&mut self) {
        self.stop_now();
    }
}

/// Focuses the messaging app matching `sender_title` or `app_name` and injects the Quick Reply
/// cleanly (pressing Enter automatically if the sender-specific chat window was matched).
pub fn send_quick_reply(
    notch_hwnd: HWND,
    app_name: &str,
    sender_title: &str,
    reply_text: &str,
) -> Result<bool, String> {
    let trimmed = reply_text.trim();
    if trimmed.is_empty() {
        return Err("Reply is empty".into());
    }
    let (target_opt, exact_chat) = find_app_window(app_name, sender_title);
    if let Some(win) = target_opt {
        unsafe {
            if IsIconic(win).as_bool() {
                let _ = ShowWindow(win, SW_RESTORE);
            }
            let _ = SetForegroundWindow(win);
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
        inject_text_into_active_app(notch_hwnd, trimmed)?;
        if exact_chat {
            std::thread::sleep(std::time::Duration::from_millis(45));
            send_enter_key();
        }
        logger::event(&format!(
            "[notifications] quick reply injected into '{}' (exact_chat={exact_chat})",
            app_name
        ));
        Ok(exact_chat)
    } else {
        let _ = crate::util::clipboard::write_text(notch_hwnd, trimmed);
        Err(format!("Open {app_name} to paste reply (copied)"))
    }
}

fn send_enter_key() {
    let make = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_RETURN,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [make(false), make(true)];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

struct WindowSearchCtx {
    app_low: String,
    sender_low: String,
    sender_match: Option<HWND>,
    app_match: Option<HWND>,
}

fn find_app_window(app_name: &str, sender_title: &str) -> (Option<HWND>, bool) {
    let mut ctx = WindowSearchCtx {
        app_low: app_name.trim().to_ascii_lowercase(),
        sender_low: sender_title.trim().to_ascii_lowercase(),
        sender_match: None,
        app_match: None,
    };
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut WindowSearchCtx);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return BOOL(1);
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let got = GetWindowTextW(hwnd, &mut buf);
        if got <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..got as usize]).to_ascii_lowercase();
        if !ctx.sender_low.is_empty() && title.contains(&ctx.sender_low) {
            ctx.sender_match = Some(hwnd);
            return BOOL(0);
        }
        if ctx.app_match.is_none() && !ctx.app_low.is_empty() && title.contains(&ctx.app_low) {
            ctx.app_match = Some(hwnd);
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
    }
    if ctx.sender_match.is_some() {
        (ctx.sender_match, true)
    } else {
        (ctx.app_match, false)
    }
}

fn run_notification_listener(
    hwnd_raw: usize,
    stop: Arc<AtomicBool>,
    mailbox: NotificationMailbox,
    muted_apps: Arc<Mutex<Vec<String>>>,
    cmd_rx: mpsc::Receiver<NotifCmd>,
) {
    let Ok(listener) = UserNotificationListener::Current() else {
        logger::info("[notifications] UserNotificationListener::Current unavailable");
        return;
    };

    let access = match listener.RequestAccessAsync().and_then(|op| op.join()) {
        Ok(st) => st,
        Err(e) => {
            logger::warn(&format!("[notifications] RequestAccessAsync failed: {e}"));
            return;
        }
    };

    if access != UserNotificationListenerAccessStatus::Allowed {
        logger::info(&format!(
            "[notifications] Windows notification access status={:?}; live notch banners disabled by OS permission",
            access
        ));
        return;
    }

    logger::info("[notifications] UserNotificationListener allowed and active");

    let mut seen_ids: HashSet<u32> = HashSet::new();
    if let Ok(op) = listener.GetNotificationsAsync(NotificationKinds::Toast) {
        if let Ok(list) = op.join() {
            if let Ok(cnt) = list.Size() {
                for i in 0..cnt {
                    if let Ok(n) = list.GetAt(i) {
                        if let Ok(id) = n.Id() {
                            seen_ids.insert(id);
                        }
                    }
                }
            }
        }
    }

    let (tx, rx) = mpsc::channel::<u32>();
    let token = listener.NotificationChanged(&TypedEventHandler::<
        UserNotificationListener,
        UserNotificationChangedEventArgs,
    >::new(move |_, args| {
        if let Some(a) = args.as_ref() {
            if let Ok(kind) = a.ChangeKind() {
                if kind == UserNotificationChangedKind::Added {
                    if let Ok(id) = a.UserNotificationId() {
                        let _ = tx.send(id);
                    }
                }
            }
        }
        Ok(())
    }));

    while !stop.load(Ordering::SeqCst) {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                NotifCmd::Remove(id) => {
                    let _ = listener.RemoveNotification(id);
                }
            }
        }
        match rx.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(id) => {
                if seen_ids.contains(&id) {
                    continue;
                }
                seen_ids.insert(id);
                if seen_ids.len() > 256 {
                    seen_ids.clear();
                    seen_ids.insert(id);
                }
                if let Ok(notif) = listener.GetNotification(id) {
                    if let Some(parsed) = extract_notification(id, &notif) {
                        let is_muted = muted_apps
                            .lock()
                            .map(|list| {
                                let app_l = parsed.app_name.to_ascii_lowercase();
                                list.iter().any(|m| {
                                    let ml = m.trim().to_ascii_lowercase();
                                    !ml.is_empty() && (app_l == ml || app_l.contains(&ml))
                                })
                            })
                            .unwrap_or(false);
                        if is_muted {
                            continue;
                        }
                        logger::event(&format!(
                            "[notifications] received toast app='{}' title='{}'",
                            parsed.app_name, parsed.title
                        ));
                        if let Ok(mut g) = mailbox.lock() {
                            g.push(parsed);
                            if g.len() > 8 {
                                g.remove(0);
                            }
                        }
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(hwnd_raw as _)),
                                WM_APP_WIN_NOTIFICATION,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    if let Ok(tok) = token {
        let _ = listener.RemoveNotificationChanged(tok);
    }
}

fn extract_notification(
    id: u32,
    notif: &windows::UI::Notifications::UserNotification,
) -> Option<NotchNotification> {
    let app_name = notif
        .AppInfo()
        .ok()
        .and_then(|ai| ai.DisplayInfo().ok())
        .and_then(|di| di.DisplayName().ok())
        .map(|s| s.to_string_lossy())
        .unwrap_or_else(|| "Notification".to_string());

    let toast_binding = KnownNotificationBindings::ToastGeneric().ok()?;
    let visual = notif.Notification().ok()?.Visual().ok()?;
    let binding = visual.GetBinding(&toast_binding).ok()?;
    let text_elems = binding.GetTextElements().ok()?;
    let count = text_elems.Size().ok()?;

    let mut lines: Vec<String> = Vec::new();
    for i in 0..count {
        if let Ok(elem) = text_elems.GetAt(i) {
            if let Ok(t) = elem.Text() {
                let s = t.to_string_lossy().trim().to_string();
                if !s.is_empty() {
                    lines.push(s);
                }
            }
        }
    }

    let title = lines.first().cloned().unwrap_or_else(|| app_name.clone());
    let body = if lines.len() > 1 {
        lines[1..].join(" · ")
    } else {
        String::new()
    };

    Some(NotchNotification {
        id,
        app_name,
        title,
        body,
        received_tick_ms: unsafe { windows::Win32::System::SystemInformation::GetTickCount64() },
    })
}
