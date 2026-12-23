//! Focus Distraction Guard & Notification Quiet Helper:
//! 1) Suppresses distracting Nens notification banners during active Focus sessions.
//! 2) Safely manages per-user Windows Toast quiet flag (`HKCU\...\Notifications\Settings`) without elevation.
//! 3) Polls active foreground window process + title via `GetForegroundWindow` + `QueryFullProcessImageNameW`
//!    (NO `WH_KEYBOARD_LL`) and triggers a gentle OLED nudge pill when a distracting keyword stays active > 3s.

use std::path::Path;
#[cfg(not(test))]
use std::sync::Mutex;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};

pub const FOCUS_GUARD_DWELL_MS: u64 = 3_000;
pub const FOCUS_GUARD_SNOOZE_MS: u64 = 300_000; // 5 minutes
pub const FOCUS_GUARD_DISMISS_COOLDOWN_MS: u64 = 20_000;

#[inline]
pub fn should_suppress_focus_notifications(focus_running: bool, focus_mute_notifications: bool) -> bool {
    focus_running && focus_mute_notifications
}

fn prettify_distraction_label(kw: &str) -> String {
    match kw.trim().to_ascii_lowercase().as_str() {
        "youtube" => "YouTube".into(),
        "reddit" => "Reddit".into(),
        "discord" => "Discord".into(),
        "steam" => "Steam".into(),
        "twitter" => "Twitter / X".into(),
        "tiktok" => "TikTok".into(),
        "twitch" => "Twitch".into(),
        "netflix" => "Netflix".into(),
        "instagram" => "Instagram".into(),
        "facebook" => "Facebook".into(),
        other => {
            let clean = other.strip_suffix(".exe").unwrap_or(other);
            let mut chars = clean.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => "Distraction".into(),
            }
        }
    }
}

pub fn match_distraction_keyword(
    process_name: &str,
    window_title: &str,
    keywords: &[String],
) -> Option<String> {
    let proc_low = process_name.trim().to_ascii_lowercase();
    let proc_stem = proc_low.strip_suffix(".exe").unwrap_or(&proc_low);
    let title_low = window_title.trim().to_ascii_lowercase();
    if proc_low.is_empty() && title_low.is_empty() {
        return None;
    }
    // Never flag Nens itself
    if proc_stem == "nens" || proc_stem == "my_notch" {
        return None;
    }
    for raw_kw in keywords {
        let kw = raw_kw.trim().to_ascii_lowercase();
        if kw.is_empty() {
            continue;
        }
        let kw_stem = kw.strip_suffix(".exe").unwrap_or(&kw);
        if proc_stem == kw_stem
            || proc_low.contains(&kw)
            || (!title_low.is_empty() && title_low.contains(kw_stem))
        {
            return Some(prettify_distraction_label(&kw));
        }
    }
    None
}

#[derive(Debug, Clone, Default)]
pub struct FocusDistractionGuard {
    candidate_label: Option<String>,
    candidate_since_ms: u64,
    active_nudge_label: Option<String>,
    snoozed_until_ms: u64,
    dismissed_until_ms: u64,
}

impl FocusDistractionGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.candidate_label = None;
        self.candidate_since_ms = 0;
        self.active_nudge_label = None;
        self.snoozed_until_ms = 0;
        self.dismissed_until_ms = 0;
    }

    pub fn active_nudge(&self) -> Option<&str> {
        self.active_nudge_label.as_deref()
    }

    #[cfg(test)]
    pub fn is_snoozed(&self, now_ms: u64) -> bool {
        now_ms < self.snoozed_until_ms
    }

    pub fn snooze_5m(&mut self, now_ms: u64) {
        self.snoozed_until_ms = now_ms.saturating_add(FOCUS_GUARD_SNOOZE_MS);
        self.active_nudge_label = None;
        self.candidate_label = None;
        self.candidate_since_ms = 0;
    }

    pub fn dismiss(&mut self, now_ms: u64) {
        self.dismissed_until_ms = now_ms.saturating_add(FOCUS_GUARD_DISMISS_COOLDOWN_MS);
        self.active_nudge_label = None;
        self.candidate_label = None;
        self.candidate_since_ms = 0;
    }

    /// Evaluates a foreground sample. Returns `Some(label)` when the active distraction nudge changes or triggers.
    pub fn poll_sample(
        &mut self,
        now_ms: u64,
        focus_active: bool,
        guard_enabled: bool,
        process_name: &str,
        window_title: &str,
        keywords: &[String],
    ) -> Option<String> {
        if !focus_active || !guard_enabled {
            self.reset();
            return None;
        }
        if now_ms < self.snoozed_until_ms || now_ms < self.dismissed_until_ms {
            self.active_nudge_label = None;
            self.candidate_label = None;
            self.candidate_since_ms = 0;
            return None;
        }

        let matched = match_distraction_keyword(process_name, window_title, keywords);
        match matched {
            Some(label) => {
                if self.candidate_label.as_deref() != Some(label.as_str()) {
                    self.candidate_label = Some(label);
                    self.candidate_since_ms = now_ms;
                    self.active_nudge_label = None;
                    None
                } else if now_ms.saturating_sub(self.candidate_since_ms) >= FOCUS_GUARD_DWELL_MS {
                    let changed = self.active_nudge_label.as_deref() != Some(label.as_str());
                    self.active_nudge_label = Some(label.clone());
                    if changed {
                        Some(label)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            None => {
                self.candidate_label = None;
                self.candidate_since_ms = 0;
                self.active_nudge_label = None;
                None
            }
        }
    }
}

pub fn sample_foreground_app() -> Option<(String, String)> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let mut title_buf = [0u16; 256];
        let tlen = GetWindowTextW(fg, &mut title_buf);
        let title = if tlen > 0 {
            String::from_utf16_lossy(&title_buf[..tlen as usize])
        } else {
            String::new()
        };

        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 {
            return Some((String::new(), title));
        }

        let mut proc_name = String::new();
        if let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut path_buf = [0u16; 520];
            let mut len = path_buf.len() as u32;
            if QueryFullProcessImageNameW(
                proc_h,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(path_buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok()
            {
                let full = String::from_utf16_lossy(&path_buf[..len as usize]);
                if let Some(fname) = Path::new(&full).file_name().and_then(|s| s.to_str()) {
                    proc_name = fname.to_string();
                }
            }
            let _ = CloseHandle(proc_h);
        }
        Some((proc_name, title))
    }
}

#[cfg(not(test))]
static PRIOR_TOAST_ENABLED: Mutex<Option<u32>> = Mutex::new(None);
#[cfg(not(test))]
static QUIET_APPLIED: Mutex<bool> = Mutex::new(false);

/// Cleanly toggles Windows user notification toast banners during Focus without admin elevation,
/// preserving and restoring the user's exact prior registry setting when Focus ends.
pub fn set_windows_toast_quiet(enable: bool) {
    #[cfg(test)]
    {
        let _ = enable;
        return;
    }
    #[cfg(not(test))]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY_CURRENT_USER,
            KEY_READ, KEY_SET_VALUE, REG_DWORD,
        };
        const SUBKEY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings";
        const VALUE: &str = "NOC_GLOBAL_SETTING_TOASTS_ENABLED";

        let Ok(mut applied_guard) = QUIET_APPLIED.lock() else {
            return;
        };
        if *applied_guard == enable {
            return;
        }

        let sub_w: Vec<u16> = SUBKEY.encode_utf16().chain(std::iter::once(0)).collect();
        let val_w: Vec<u16> = VALUE.encode_utf16().chain(std::iter::once(0)).collect();

        unsafe {
            let mut hkey = Default::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub_w.as_ptr()),
                Some(0),
                KEY_READ | KEY_SET_VALUE,
                &mut hkey,
            )
            .is_err()
            {
                return;
            }

            if enable {
                let mut cur_val = 1u32;
                let mut sz = std::mem::size_of::<u32>() as u32;
                let ok = RegQueryValueExW(
                    hkey,
                    PCWSTR(val_w.as_ptr()),
                    None,
                    None,
                    Some(&mut cur_val as *mut u32 as *mut u8),
                    Some(&mut sz),
                )
                .is_ok();
                if let Ok(mut prev) = PRIOR_TOAST_ENABLED.lock() {
                    *prev = Some(if ok { cur_val } else { 1 });
                }
                let zero = 0u32.to_le_bytes();
                if RegSetValueExW(
                    hkey,
                    PCWSTR(val_w.as_ptr()),
                    Some(0),
                    REG_DWORD,
                    Some(&zero),
                )
                .is_ok()
                {
                    *applied_guard = true;
                }
            } else {
                let restore = PRIOR_TOAST_ENABLED
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take())
                    .unwrap_or(1);
                let bytes = restore.to_le_bytes();
                let _ = RegSetValueExW(
                    hkey,
                    PCWSTR(val_w.as_ptr()),
                    Some(0),
                    REG_DWORD,
                    Some(&bytes),
                );
                *applied_guard = false;
            }
            let _ = RegCloseKey(hkey);
        }
    }
}
