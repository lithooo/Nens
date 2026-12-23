//! Ultra-lightweight monitors for Keyboard Layout/Language, Caps Lock, Brightness,
//! iOS Privacy Indicators (Camera & Microphone), Event-Driven Device Connections (USB / Bluetooth),
//! and gated Live Mini System & Network Monitor (CPU %, RAM %, Network Down/Up).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Devices::Bluetooth::{
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindNextDevice,
    BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS,
};
use windows::Win32::Devices::Display::{
    DISPLAY_BRIGHTNESS, IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS, IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::Globalization::GetLocaleInfoW;
use windows::Win32::Media::Audio::{
    eCapture, eMultimedia, AudioSessionStateActive, IAudioSessionManager2, IMMDeviceEnumerator,
    MMDeviceEnumerator,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetVolumeInformationW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, K32EmptyWorkingSet, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Memory::SetProcessWorkingSetSizeEx;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_QWORD, REG_SZ,
};
use windows::Win32::System::SystemInformation::{
    GetSystemInfo, GetSystemTimeAsFileTime, GetTickCount, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    SYSTEM_INFO,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetProcessTimes, GetSystemTimes, OpenProcess,
    TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, GetLastInputInfo, LASTINPUTINFO, VK_CAPITAL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, RegisterDeviceNotificationW,
    UnregisterDeviceNotification, DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE, DBT_DEVNODES_CHANGED,
    DBT_DEVTYP_DEVICEINTERFACE, DBT_DEVTYP_VOLUME, DEVICE_NOTIFY_ALL_INTERFACE_CLASSES,
    DEVICE_NOTIFY_WINDOW_HANDLE, DEV_BROADCAST_DEVICEINTERFACE_W, DEV_BROADCAST_HDR,
    DEV_BROADCAST_VOLUME, HDEVNOTIFY,
};

use crate::logger;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardLayoutInfo {
    pub raw_hkl: usize,
    pub short: String,
    pub full: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrivacyState {
    pub camera_active: bool,
    pub mic_active: bool,
    pub mic_muted: bool,
    pub camera_app: Option<String>,
    pub mic_app: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemVitals {
    pub cpu_pct: u8,
    pub ram_pct: u8,
    pub gpu_pct: Option<u8>,
    pub battery_pct: Option<u8>,
    pub charging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceSpikeKind {
    Cpu,
    Ram,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceSpikeAlert {
    pub kind: ResourceSpikeKind,
    pub value_pct: u8,
    pub top_process: String,
}

pub const SPIKE_CPU_THRESHOLD_PCT: f32 = 95.0;
pub const SPIKE_RAM_THRESHOLD_PCT: f32 = 92.0;
pub const SPIKE_SUSTAINED_MS: u64 = 30_000;
pub const SPIKE_COOLDOWN_MS: u64 = 180_000;

/// Pure threshold, 30s sustained-window, and cooldown tracker for sustained resource spikes.
#[derive(Debug, Clone, Default)]
pub struct ResourceSpikeMonitor {
    pub high_since_ms: Option<u64>,
    pub last_alert_ms: Option<u64>,
}

impl ResourceSpikeMonitor {
    pub fn update(
        &mut self,
        enabled: bool,
        now_ms: u64,
        cpu_pct: f32,
        ram_pct: f32,
    ) -> Option<ResourceSpikeKind> {
        if !enabled {
            self.high_since_ms = None;
            return None;
        }
        let cpu_high = cpu_pct >= SPIKE_CPU_THRESHOLD_PCT;
        let ram_high = ram_pct >= SPIKE_RAM_THRESHOLD_PCT;
        let kind = if cpu_high {
            Some(ResourceSpikeKind::Cpu)
        } else if ram_high {
            Some(ResourceSpikeKind::Ram)
        } else {
            self.high_since_ms = None;
            return None;
        };
        let since = *self.high_since_ms.get_or_insert(now_ms);
        if now_ms.saturating_sub(since) < SPIKE_SUSTAINED_MS {
            return None;
        }
        if let Some(last) = self.last_alert_ms {
            if now_ms.saturating_sub(last) < SPIKE_COOLDOWN_MS {
                return None;
            }
        }
        self.last_alert_ms = Some(now_ms);
        kind
    }
}

/// Identifies the top CPU or RAM process when a sustained 30s resource spike occurs.
/// Called strictly off the UI thread inside `TelemetryWorker` only when an alert fires.
pub fn find_top_resource_culprit(kind: ResourceSpikeKind) -> String {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return "System".to_string();
        };
        let self_pid = GetCurrentProcessId();
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut procs: Vec<(u32, String)> = Vec::new();
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                if pe.th32ProcessID > 4 && pe.th32ProcessID != self_pid {
                    let end = pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                    if !name.is_empty() {
                        procs.push((pe.th32ProcessID, name));
                    }
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        let read_time = |pid: u32| -> Option<u64> {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut c = FILETIME::default();
            let mut e = FILETIME::default();
            let mut k = FILETIME::default();
            let mut u = FILETIME::default();
            let ok = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok();
            let _ = CloseHandle(h);
            if !ok {
                return None;
            }
            let kt = ((k.dwHighDateTime as u64) << 32) | k.dwLowDateTime as u64;
            let ut = ((u.dwHighDateTime as u64) << 32) | u.dwLowDateTime as u64;
            Some(kt.saturating_add(ut))
        };

        match kind {
            ResourceSpikeKind::Ram => {
                let mut best: (usize, String) = (0, "System".to_string());
                for (pid, name) in procs {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        let mut pmc = PROCESS_MEMORY_COUNTERS {
                            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                            ..Default::default()
                        };
                        if GetProcessMemoryInfo(h, &mut pmc, pmc.cb).is_ok()
                            && pmc.WorkingSetSize > best.0
                        {
                            best = (pmc.WorkingSetSize, name);
                        }
                        let _ = CloseHandle(h);
                    }
                }
                best.1
            }
            ResourceSpikeKind::Cpu => {
                let mut t0: HashMap<u32, u64> = HashMap::new();
                for &(pid, _) in &procs {
                    if let Some(t) = read_time(pid) {
                        t0.insert(pid, t);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(180));
                let mut best: (u64, String) = (0, "System".to_string());
                for (pid, name) in procs {
                    if let (Some(&prev), Some(cur)) = (t0.get(&pid), read_time(pid)) {
                        let delta = cur.saturating_sub(prev);
                        if delta > best.0 {
                            best = (delta, name);
                        }
                    }
                }
                best.1
            }
        }
    }
}

/// Pure gating helper for Meeting Auto-DND: suppresses transient notification popups
/// only when both the user's setting is enabled AND an active meeting is detected.
#[must_use]
pub fn should_suppress_notif_for_meeting(enabled: bool, meeting_active: bool) -> bool {
    enabled && meeting_active
}

/// Heuristic active-meeting detector combining Privacy Mic/Cam state and foreground title.
#[must_use]
pub fn detect_active_meeting(privacy: &PrivacyState, fg_title: &str) -> bool {
    if privacy.mic_active && privacy.camera_active {
        return true;
    }
    let is_meeting_name = |s: &str| {
        let low = s.to_ascii_lowercase();
        low.contains("zoom")
            || low.contains("teams")
            || low.contains("discord")
            || low.contains("webex")
            || low.contains("google meet")
            || low.contains("meet.google")
            || low.contains("slack")
            || low.contains("skype")
    };
    if privacy.mic_active {
        if privacy.mic_app.as_deref().is_some_and(is_meeting_name) || is_meeting_name(fg_title) {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemStats {
    /// MyNotch (`Nens`) process CPU usage in tenths of a percent (e.g. `1` => `0.1%`).
    pub cpu_tenths: u16,
    /// MyNotch (`Nens`) process private working set RAM in MiB.
    pub ram_mb: u32,
    /// MyNotch (`Nens`) process GPU engine utilization in tenths of a percent (e.g. `5` => `0.5%`).
    pub proc_gpu_tenths: u16,
    pub net_down_bps: u64,
    pub net_up_bps: u64,
}

impl SystemStats {
    #[allow(dead_code)]
    pub fn format_cpu(&self) -> String {
        format!("{:.1}%", self.cpu_tenths as f32 / 10.0)
    }

    #[allow(dead_code)]
    pub fn format_gpu(&self) -> String {
        format!("{:.1}%", self.proc_gpu_tenths as f32 / 10.0)
    }

    #[allow(dead_code)]
    pub fn format_rate(bps: u64) -> String {
        if bps >= 1_048_576 {
            format!("{:.1}M/s", bps as f64 / 1_048_576.0)
        } else if bps >= 1024 {
            format!("{}K/s", bps / 1024)
        } else {
            format!("{bps}B/s")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Usb,
    Bluetooth,
    Charger,
    WiredPhone,
}

#[derive(Debug, Clone)]
pub struct DeviceEventInfo {
    pub kind: DeviceKind,
    pub name: String,
    pub connected: bool,
    pub battery_pct: Option<u8>,
    pub charging: bool,
}

pub struct SmartHudMonitors {
    last_foreground_hwnd: Option<usize>,
    last_hkl: Option<usize>,
    last_caps: Option<bool>,
    lcd_handle: Option<HANDLE>,
    lcd_probed: bool,
    last_brightness: Option<u8>,
    #[allow(dead_code)]
    privacy_state: PrivacyState,
    #[allow(dead_code)]
    last_privacy_ms: u64,
    last_vitals_ms: u64,
    prev_vitals_cpu: Option<(u64, u64, u64)>,
    system_vitals: SystemVitals,
    vitals_pdh_gpu: Option<(PdhApi, isize, isize, bool)>,
    // App-only resource monitor baseline (only populated while enabled & visible)
    last_sys_ms: u64,
    prev_proc_cpu: Option<(u64, u64)>, // (wall_100ns, proc_kernel_plus_user_100ns)
    num_cpus: u32,
    proc_gpu: ProcessGpuMonitor,
    // Event-driven device notifications & Bluetooth state diff
    dev_notify: Option<HDEVNOTIFY>,
    connected_bt: HashSet<String>,
    bt_seeded: bool,
    last_device_event_ms: u64,
}

/// Zero-hook predicate for the Keyboard Language Pill: returns `true` ONLY when
/// the active foreground window stayed the same (`prev_hwnd == Some(cur_hwnd)`)
/// and its input language layout (`HKL`) changed — preventing spurious popups
/// when switching between different application windows.
#[must_use]
pub fn should_trigger_lang_pill_zero_hook(
    prev_hwnd: Option<usize>,
    prev_hkl: Option<usize>,
    cur_hwnd: usize,
    cur_hkl: usize,
) -> bool {
    if cur_hwnd == 0 || cur_hkl == 0 {
        return false;
    }
    prev_hwnd == Some(cur_hwnd) && prev_hkl.is_some() && prev_hkl != Some(cur_hkl)
}

impl SmartHudMonitors {
    pub fn new() -> Self {
        let initial_caps = read_caps_lock();
        let (initial_hwnd, initial_hkl) = match read_foreground_hwnd_and_hkl() {
            Some((hwnd, hkl)) => (Some(hwnd), Some(hkl)),
            None => (None, None),
        };
        let mon = Self {
            last_foreground_hwnd: initial_hwnd,
            last_hkl: initial_hkl,
            last_caps: Some(initial_caps),
            lcd_handle: None,
            lcd_probed: false,
            last_brightness: None,
            privacy_state: PrivacyState::default(),
            last_privacy_ms: 0,
            last_vitals_ms: 0,
            prev_vitals_cpu: None,
            system_vitals: SystemVitals::default(),
            vitals_pdh_gpu: None,
            last_sys_ms: 0,
            prev_proc_cpu: None,
            num_cpus: read_logical_cpu_count(),
            proc_gpu: ProcessGpuMonitor::default(),
            dev_notify: None,
            connected_bt: HashSet::new(),
            bt_seeded: false,
            last_device_event_ms: 0,
        };
        mon
    }

    /// Seeds the initial connected Bluetooth device set computed asynchronously on the telemetry worker.
    pub fn seed_connected_bt(&mut self, set: HashSet<String>) {
        self.connected_bt = set;
        self.bt_seeded = true;
    }

    pub fn register_device_notifications(&mut self, hwnd: HWND) {
        if self.dev_notify.is_some() {
            return;
        }
        unsafe {
            let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
                dbcc_size: std::mem::size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
                dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
                ..Default::default()
            };
            let flags = windows::Win32::UI::WindowsAndMessaging::REGISTER_NOTIFICATION_FLAGS(
                DEVICE_NOTIFY_WINDOW_HANDLE.0 | DEVICE_NOTIFY_ALL_INTERFACE_CLASSES.0,
            );
            match RegisterDeviceNotificationW(
                HANDLE(hwnd.0),
                &filter as *const _ as *const _,
                flags,
            ) {
                Ok(h) => {
                    self.dev_notify = Some(h);
                    logger::info("[devices] RegisterDeviceNotificationW active (USB/BT/PnP)");
                }
                Err(e) => logger::warn(&format!("[devices] RegisterDeviceNotificationW failed: {e}")),
            }
        }
    }

    pub fn poll_caps_changed(&mut self) -> Option<bool> {
        let cur = read_caps_lock();
        if self.last_caps != Some(cur) {
            self.last_caps = Some(cur);
            return Some(cur);
        }
        None
    }

    pub fn poll_keyboard_layout_changed(&mut self) -> Option<KeyboardLayoutInfo> {
        let (hwnd, raw) = read_foreground_hwnd_and_hkl()?;
        self.poll_keyboard_layout_changed_for_window(hwnd, raw)
    }

    pub fn poll_keyboard_layout_changed_for_window(
        &mut self,
        cur_hwnd: usize,
        raw: usize,
    ) -> Option<KeyboardLayoutInfo> {
        if cur_hwnd == 0 || raw == 0 {
            return None;
        }
        let trigger = should_trigger_lang_pill_zero_hook(
            self.last_foreground_hwnd,
            self.last_hkl,
            cur_hwnd,
            raw,
        );
        self.last_foreground_hwnd = Some(cur_hwnd);
        self.last_hkl = Some(raw);
        if !trigger {
            return None;
        }
        let lang_id = (raw & 0xFFFF) as u32;
        if lang_id == 0 {
            return None;
        }
        let short = query_locale_str(lang_id, 0x0059)
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| format!("{lang_id:04X}"));
        let full = query_locale_str(lang_id, 0x006F)
            .or_else(|| query_locale_str(lang_id, 0x1001))
            .unwrap_or_else(|| short.clone());
        Some(KeyboardLayoutInfo { raw_hkl: raw, short, full })
    }

    pub fn poll_brightness_changed(&mut self) -> Option<u8> {
        let cur = self.read_brightness()?;
        if let Some(prev) = self.last_brightness {
            if prev != cur {
                self.last_brightness = Some(cur);
                return Some(cur);
            }
        } else {
            self.last_brightness = Some(cur);
        }
        None
    }

    pub fn sync_last_brightness(&mut self, pct: u8) {
        self.last_brightness = Some(pct.min(100));
    }

    /// Lightweight privacy poll (~0.1ms): checks camera + microphone ConsentStore and CoreAudio eCapture sessions.
    pub fn poll_privacy_if_enabled(&mut self, enabled: bool, now_ms: u64) -> Option<PrivacyState> {
        if !enabled {
            if self.privacy_state != PrivacyState::default() {
                self.privacy_state = PrivacyState::default();
                return Some(self.privacy_state.clone());
            }
            return None;
        }
        if now_ms.saturating_sub(self.last_privacy_ms) < 850 {
            return None;
        }
        self.last_privacy_ms = now_ms;
        let camera_app = find_active_consent_app("webcam");
        let mic_consent_app = find_active_consent_app("microphone");
        let mic_audio_app = find_active_capture_app();
        let mic_app = mic_consent_app.or(mic_audio_app);
        let next = PrivacyState {
            camera_active: camera_app.is_some(),
            mic_active: mic_app.is_some(),
            mic_muted: crate::widgets::audio_power::is_default_mic_muted(),
            camera_app,
            mic_app,
        };
        if next != self.privacy_state {
            self.privacy_state = next.clone();
            logger::event(&format!(
                "[privacy] indicator changed: camera={} ({:?}), mic={} ({:?}), mic_muted={}",
                next.camera_active, next.camera_app, next.mic_active, next.mic_app, next.mic_muted
            ));
            Some(next)
        } else {
            None
        }
    }

    /// Lightweight system vitals poll for the Widgets bento page (ZERO cost when `!active_and_visible`).
    pub fn poll_system_vitals(&mut self, active_and_visible: bool, now_ms: u64) -> Option<SystemVitals> {
        if !active_and_visible {
            self.last_vitals_ms = 0;
            self.prev_vitals_cpu = None;
            return None;
        }
        if self.last_vitals_ms != 0 && now_ms.saturating_sub(self.last_vitals_ms) < 1000 {
            return None;
        }
        self.last_vitals_ms = now_ms;
        let cur_cpu = read_system_cpu_times();
        let cpu_pct = match (self.prev_vitals_cpu, cur_cpu) {
            (Some(prev), Some(cur)) => compute_system_cpu_pct(prev, cur).round().clamp(0.0, 100.0) as u8,
            _ => self.system_vitals.cpu_pct,
        };
        if cur_cpu.is_some() {
            self.prev_vitals_cpu = cur_cpu;
        }
        let (_, _, ram_f) = read_system_ram_gb_and_pct();
        let ram_pct = ram_f.round().clamp(0.0, 100.0) as u8;
        let bat = crate::widgets::audio_power::query_battery_state();
        let battery_pct = if bat.has_battery { Some(bat.percent.min(100)) } else { None };

        if self.vitals_pdh_gpu.is_none() {
            if let Some(pdh) = PdhApi::load() {
                if let Some((q, c)) = unsafe { pdh.open_counter("\\GPU Engine(*)\\Utilization Percentage\0") } {
                    unsafe {
                        let _ = (pdh.collect_data)(q);
                    }
                    self.vitals_pdh_gpu = Some((pdh, q, c, false));
                }
            }
        }
        let gpu_pct = if let Some((ref pdh, q, c, ref mut ready)) = self.vitals_pdh_gpu {
            unsafe {
                if (pdh.collect_data)(q) == 0 {
                    if !*ready {
                        *ready = true;
                        None
                    } else {
                        let entries = pdh.collect_array(c);
                        let mut buckets: HashMap<String, f64> = HashMap::new();
                        for (name, val) in entries {
                            let bucket = parse_gpu_engine_bucket(&name);
                            *buckets.entry(bucket).or_insert(0.0) += val.max(0.0);
                        }
                        let max_p = buckets.values().copied().fold(0.0f64, f64::max);
                        Some(max_p.round().clamp(0.0, 100.0) as u8)
                    }
                } else {
                    None
                }
            }
        } else {
            None
        };

        let next = SystemVitals {
            cpu_pct,
            ram_pct,
            gpu_pct,
            battery_pct,
            charging: bat.charging,
        };
        if next != self.system_vitals {
            self.system_vitals = next;
            Some(next)
        } else {
            None
        }
    }

    /// Gated Nens-process-only CPU, RAM & GPU poll (ZERO cost when `!enabled_and_visible`).
    pub fn poll_system_stats(
        &mut self,
        enabled_and_visible: bool,
        _include_network: bool,
        now_ms: u64,
    ) -> Option<SystemStats> {
        if !enabled_and_visible {
            self.last_sys_ms = 0;
            self.prev_proc_cpu = None;
            self.proc_gpu.reset();
            return None;
        }
        if self.last_sys_ms != 0 && now_ms.saturating_sub(self.last_sys_ms) < 900 {
            return None;
        }
        self.last_sys_ms = now_ms;

        let cur_cpu = read_process_cpu_times();
        let cpu_tenths = match (self.prev_proc_cpu, cur_cpu) {
            (Some((pw, pp)), Some((cw, cp))) => {
                compute_process_cpu_tenths((pw, pp), (cw, cp), self.num_cpus)
            }
            _ => 0,
        };
        self.prev_proc_cpu = cur_cpu;

        let ram_mb = read_process_ram_mb();
        let proc_gpu_tenths = self.proc_gpu.sample_tenths();

        Some(SystemStats {
            cpu_tenths,
            ram_mb,
            proc_gpu_tenths,
            net_down_bps: 0,
            net_up_bps: 0,
        })
    }

    /// Interprets `WM_DEVICECHANGE` (USB drives, PnP USB interfaces, Bluetooth connect/disconnect).
    pub fn handle_device_change(
        &mut self,
        wparam: WPARAM,
        lparam: LPARAM,
        now_ms: u64,
    ) -> Option<DeviceEventInfo> {
        let code = wparam.0 as u32;
        if code != DBT_DEVICEARRIVAL && code != DBT_DEVICEREMOVECOMPLETE && code != DBT_DEVNODES_CHANGED {
            return None;
        }
        let connected = code == DBT_DEVICEARRIVAL;

        // 1. Check Bluetooth connected device state diff once initial baseline has been seeded
        if self.bt_seeded {
            let cur_bt_map = query_connected_bt_devices();
            let cur_bt: HashSet<String> = cur_bt_map.keys().cloned().collect();
            if cur_bt != self.connected_bt {
                let added = cur_bt.difference(&self.connected_bt).next().cloned();
                let removed = self.connected_bt.difference(&cur_bt).next().cloned();
                self.connected_bt = cur_bt;
                if let Some(name) = added {
                    let bt_addr = cur_bt_map.get(&name).copied().unwrap_or(0);
                    let battery_pct = query_bluetooth_device_battery_pct(&name, bt_addr);
                    self.last_device_event_ms = now_ms;
                    return Some(DeviceEventInfo {
                        kind: DeviceKind::Bluetooth,
                        name,
                        connected: true,
                        battery_pct,
                        charging: false,
                    });
                }
                if let Some(name) = removed {
                    self.last_device_event_ms = now_ms;
                    return Some(DeviceEventInfo {
                        kind: DeviceKind::Bluetooth,
                        name,
                        connected: false,
                        battery_pct: None,
                        charging: false,
                    });
                }
            }
        }

        if lparam.0 == 0 || (code != DBT_DEVICEARRIVAL && code != DBT_DEVICEREMOVECOMPLETE) {
            return None;
        }

        // Debounce rapid burst notifications from composite USB devices
        if now_ms.saturating_sub(self.last_device_event_ms) < 550 {
            return None;
        }

        unsafe {
            let hdr = &*(lparam.0 as *const DEV_BROADCAST_HDR);
            if hdr.dbch_devicetype == DBT_DEVTYP_VOLUME {
                let vol = &*(lparam.0 as *const DEV_BROADCAST_VOLUME);
                if let Some(letter) = first_drive_letter(vol.dbcv_unitmask) {
                    let root: Vec<u16> = format!("{letter}:\\\0").encode_utf16().collect();
                    let mut vol_name = [0u16; 128];
                    let name = if connected
                        && GetVolumeInformationW(
                            PCWSTR(root.as_ptr()),
                            Some(&mut vol_name),
                            None,
                            None,
                            None,
                            None,
                        )
                        .is_ok()
                    {
                        let n = slice_z_to_string(&vol_name);
                        if n.is_empty() {
                            format!("USB Drive ({letter}:)")
                        } else {
                            format!("{n} ({letter}:)")
                        }
                    } else {
                        format!("USB Drive ({letter}:)")
                    };
                    self.last_device_event_ms = now_ms;
                    return Some(DeviceEventInfo {
                        kind: DeviceKind::Usb,
                        name,
                        connected,
                        battery_pct: None,
                        charging: false,
                    });
                }
            } else if hdr.dbch_devicetype == DBT_DEVTYP_DEVICEINTERFACE {
                let dev = &*(lparam.0 as *const DEV_BROADCAST_DEVICEINTERFACE_W);
                let name_ptr = dev.dbcc_name.as_ptr();
                let iface_path = pwstr_to_string_lossy(name_ptr, 260);
                if let Some((kind, friendly)) = parse_device_interface_friendly_name(&iface_path) {
                    self.last_device_event_ms = now_ms;
                    return Some(DeviceEventInfo {
                        kind,
                        name: friendly,
                        connected,
                        battery_pct: None,
                        charging: kind == DeviceKind::WiredPhone && connected,
                    });
                }
            }
        }
        None
    }

    pub fn read_brightness(&mut self) -> Option<u8> {
        if !self.lcd_probed {
            self.lcd_probed = true;
            let path: Vec<u16> = "\\\\.\\LCD\0".encode_utf16().collect();
            unsafe {
                if let Ok(h) = CreateFileW(
                    PCWSTR(path.as_ptr()),
                    0x8000_0000 | 0x4000_0000,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                ) {
                    self.lcd_handle = Some(h);
                } else if let Ok(h) = CreateFileW(
                    PCWSTR(path.as_ptr()),
                    0x8000_0000,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                ) {
                    self.lcd_handle = Some(h);
                }
            }
        }
        let h = self.lcd_handle?;
        read_lcd_handle_brightness(h)
    }
}

fn open_lcd_device_handle(writable: bool) -> Option<HANDLE> {
    let path: Vec<u16> = "\\\\.\\LCD\0".encode_utf16().collect();
    let access = if writable {
        0x8000_0000 | 0x4000_0000
    } else {
        0x8000_0000
    };
    unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()
    }
}

fn read_lcd_handle_brightness(h: HANDLE) -> Option<u8> {
    let mut db = DISPLAY_BRIGHTNESS::default();
    let mut bytes_ret = 0u32;
    unsafe {
        if DeviceIoControl(
            h,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            None,
            0,
            Some(&mut db as *mut _ as *mut _),
            std::mem::size_of::<DISPLAY_BRIGHTNESS>() as u32,
            Some(&mut bytes_ret),
            None,
        )
        .is_ok()
        {
            let level = if (db.ucDisplayPolicy & 2) != 0 {
                db.ucDCBrightness
            } else {
                db.ucACBrightness
            };
            Some(level.min(100))
        } else {
            None
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DdcPhysicalMonitor {
    h_physical: HANDLE,
    sz_desc: [u16; 128],
}

fn with_primary_ddc_monitor<T, F>(f: F) -> Result<T, String>
where
    F: FnOnce(windows::Win32::Foundation::HINSTANCE, HANDLE) -> Result<T, String>,
{
    unsafe {
        let dll: Vec<u16> = "dxva2.dll\0".encode_utf16().collect();
        let hmod = LoadLibraryW(PCWSTR(dll.as_ptr())).map_err(|_| "dxva2.dll unavailable".to_string())?;
        let p_num = GetProcAddress(hmod, PCSTR(b"GetNumberOfPhysicalMonitorsFromHMONITOR\0".as_ptr()))
            .ok_or_else(|| "DDC/CI API unavailable".to_string())?;
        let p_get = GetProcAddress(hmod, PCSTR(b"GetPhysicalMonitorsFromHMONITOR\0".as_ptr()))
            .ok_or_else(|| "DDC/CI API unavailable".to_string())?;
        let p_destroy = GetProcAddress(hmod, PCSTR(b"DestroyPhysicalMonitors\0".as_ptr()))
            .ok_or_else(|| "DDC/CI API unavailable".to_string())?;

        type FnGetCount = unsafe extern "system" fn(isize, *mut u32) -> i32;
        type FnGetMons = unsafe extern "system" fn(isize, u32, *mut DdcPhysicalMonitor) -> i32;
        type FnDestroy = unsafe extern "system" fn(u32, *const DdcPhysicalMonitor) -> i32;

        let get_count: FnGetCount = std::mem::transmute(p_num);
        let get_mons: FnGetMons = std::mem::transmute(p_get);
        let destroy_mons: FnDestroy = std::mem::transmute(p_destroy);

        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        if hmon.0.is_null() {
            return Err("Primary monitor handle missing".into());
        }
        let mut count = 0u32;
        if get_count(hmon.0 as isize, &mut count) == 0 || count == 0 {
            return Err("No physical monitors for DDC/CI".into());
        }
        let mut mons = vec![
            DdcPhysicalMonitor {
                h_physical: HANDLE::default(),
                sz_desc: [0u16; 128],
            };
            count as usize
        ];
        if get_mons(hmon.0 as isize, count, mons.as_mut_ptr()) == 0 {
            return Err("GetPhysicalMonitorsFromHMONITOR failed".into());
        }
        let res = f(hmod.into(), mons[0].h_physical);
        let _ = destroy_mons(count, mons.as_ptr());
        res
    }
}

/// Queries the primary laptop LCD (or DDC/CI external monitor) brightness percentage (`0..=100`).
pub fn query_display_brightness() -> Option<u8> {
    if let Some(h) = open_lcd_device_handle(false) {
        let res = read_lcd_handle_brightness(h);
        unsafe { let _ = CloseHandle(h); }
        if res.is_some() {
            return res;
        }
    }
    with_primary_ddc_monitor(|hmod, phys| unsafe {
        let p_get = GetProcAddress(hmod.into(), PCSTR(b"GetMonitorBrightness\0".as_ptr()))
            .ok_or_else(|| "GetMonitorBrightness unavailable".to_string())?;
        type FnGetBr = unsafe extern "system" fn(HANDLE, *mut u32, *mut u32, *mut u32) -> i32;
        let get_br: FnGetBr = std::mem::transmute(p_get);
        let (mut min_v, mut cur_v, mut max_v) = (0u32, 0u32, 0u32);
        if get_br(phys, &mut min_v, &mut cur_v, &mut max_v) == 0 || max_v <= min_v {
            return Err("DDC/CI GetMonitorBrightness unsupported".into());
        }
        let pct = (((cur_v.saturating_sub(min_v)) as f32 / (max_v - min_v) as f32) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8;
        Ok(pct)
    })
    .ok()
}

/// Sets the primary laptop LCD (or DDC/CI external monitor) brightness (`0..=100`).
pub fn set_display_brightness(pct: u8) -> Result<u8, String> {
    let clamped = pct.min(100);
    if let Some(h) = open_lcd_device_handle(true) {
        let mut db = DISPLAY_BRIGHTNESS {
            ucDisplayPolicy: 3, // apply to both AC and DC profiles
            ucACBrightness: clamped,
            ucDCBrightness: clamped,
        };
        let mut bytes_ret = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                h,
                IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
                Some(&mut db as *mut _ as *const _),
                std::mem::size_of::<DISPLAY_BRIGHTNESS>() as u32,
                None,
                0,
                Some(&mut bytes_ret),
                None,
            )
            .is_ok()
        };
        unsafe { let _ = CloseHandle(h); }
        if ok {
            return Ok(clamped);
        }
    }
    with_primary_ddc_monitor(|hmod, phys| unsafe {
        let p_get = GetProcAddress(hmod.into(), PCSTR(b"GetMonitorBrightness\0".as_ptr()))
            .ok_or_else(|| "Brightness control not supported on this display".to_string())?;
        let p_set = GetProcAddress(hmod.into(), PCSTR(b"SetMonitorBrightness\0".as_ptr()))
            .ok_or_else(|| "Brightness control not supported on this display".to_string())?;
        type FnGetBr = unsafe extern "system" fn(HANDLE, *mut u32, *mut u32, *mut u32) -> i32;
        type FnSetBr = unsafe extern "system" fn(HANDLE, u32) -> i32;
        let get_br: FnGetBr = std::mem::transmute(p_get);
        let set_br: FnSetBr = std::mem::transmute(p_set);
        let (mut min_v, mut _cur_v, mut max_v) = (0u32, 0u32, 0u32);
        if get_br(phys, &mut min_v, &mut _cur_v, &mut max_v) == 0 || max_v <= min_v {
            return Err("Monitor does not support DDC/CI brightness control".into());
        }
        let target = min_v + (((max_v - min_v) as f32 * (clamped as f32 / 100.0)).round() as u32);
        if set_br(phys, target.clamp(min_v, max_v)) == 0 {
            return Err("DDC/CI SetMonitorBrightness rejected".into());
        }
        Ok(clamped)
    })
}

impl Drop for SmartHudMonitors {
    fn drop(&mut self) {
        if let Some(h) = self.lcd_handle.take() {
            unsafe { let _ = CloseHandle(h); }
        }
        if let Some(dn) = self.dev_notify.take() {
            unsafe { let _ = UnregisterDeviceNotification(dn); }
        }
    }
}

fn read_logical_cpu_count() -> u32 {
    let mut info = SYSTEM_INFO::default();
    unsafe { GetSystemInfo(&mut info) };
    info.dwNumberOfProcessors.max(1)
}

pub fn compute_process_cpu_tenths(prev: (u64, u64), cur: (u64, u64), num_cpus: u32) -> u16 {
    let dw = cur.0.saturating_sub(prev.0);
    let dp = cur.1.saturating_sub(prev.1);
    if dw == 0 || num_cpus == 0 {
        return 0;
    }
    let pct = (dp as f64 / (dw as f64 * num_cpus as f64)) * 100.0;
    (pct * 10.0).round().clamp(0.0, 1000.0) as u16
}

fn read_process_cpu_times() -> Option<(u64, u64)> {
    let mut create = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
    unsafe {
        let proc_h = GetCurrentProcess();
        GetProcessTimes(proc_h, &mut create, &mut exit, &mut kernel, &mut user).ok()?;
        let wall = GetSystemTimeAsFileTime();
        Some((to_u64(wall), to_u64(kernel).saturating_add(to_u64(user))))
    }
}

type PdhOpenQueryW = unsafe extern "system" fn(PCWSTR, usize, *mut isize) -> i32;
type PdhAddEnglishCounterW =
    unsafe extern "system" fn(isize, PCWSTR, usize, *mut isize) -> i32;
type PdhCollectQueryData = unsafe extern "system" fn(isize) -> i32;
type PdhGetFormattedCounterArrayW =
    unsafe extern "system" fn(isize, u32, *mut u32, *mut u32, *mut u8) -> i32;
type PdhCloseQuery = unsafe extern "system" fn(isize) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct PdhFmtCountervalue {
    c_status: u32,
    _pad: u32,
    double_value: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PdhFmtCountervalueItemW {
    sz_name: *mut u16,
    fmt_value: PdhFmtCountervalue,
}

#[derive(Default)]
struct ProcessGpuMonitor {
    unavailable: bool,
    open_query: Option<PdhOpenQueryW>,
    add_counter: Option<PdhAddEnglishCounterW>,
    collect_data: Option<PdhCollectQueryData>,
    get_array: Option<PdhGetFormattedCounterArrayW>,
    close_query: Option<PdhCloseQuery>,
    query: isize,
    counter: isize,
    has_baseline: bool,
}

impl ProcessGpuMonitor {
    fn ensure_loaded(&mut self) -> bool {
        if self.unavailable {
            return false;
        }
        if self.open_query.is_some() {
            return true;
        }
        unsafe {
            let dll: Vec<u16> = "pdh.dll\0".encode_utf16().collect();
            let Ok(hmod) = LoadLibraryW(PCWSTR(dll.as_ptr())) else {
                self.unavailable = true;
                return false;
            };
            let Some(p_open) = GetProcAddress(hmod, PCSTR(b"PdhOpenQueryW\0".as_ptr())) else {
                self.unavailable = true;
                return false;
            };
            let Some(p_add) = GetProcAddress(hmod, PCSTR(b"PdhAddEnglishCounterW\0".as_ptr())) else {
                self.unavailable = true;
                return false;
            };
            let Some(p_collect) = GetProcAddress(hmod, PCSTR(b"PdhCollectQueryData\0".as_ptr())) else {
                self.unavailable = true;
                return false;
            };
            let Some(p_arr) =
                GetProcAddress(hmod, PCSTR(b"PdhGetFormattedCounterArrayW\0".as_ptr()))
            else {
                self.unavailable = true;
                return false;
            };
            let Some(p_close) = GetProcAddress(hmod, PCSTR(b"PdhCloseQuery\0".as_ptr())) else {
                self.unavailable = true;
                return false;
            };
            self.open_query = Some(std::mem::transmute(p_open));
            self.add_counter = Some(std::mem::transmute(p_add));
            self.collect_data = Some(std::mem::transmute(p_collect));
            self.get_array = Some(std::mem::transmute(p_arr));
            self.close_query = Some(std::mem::transmute(p_close));
            true
        }
    }

    fn reset(&mut self) {
        if self.query != 0 {
            if let Some(close_fn) = self.close_query {
                unsafe {
                    let _ = close_fn(self.query);
                }
            }
        }
        self.query = 0;
        self.counter = 0;
        self.has_baseline = false;
    }

    fn sample_tenths(&mut self) -> u16 {
        if !self.ensure_loaded() {
            return 0;
        }
        let (Some(open_fn), Some(add_fn), Some(collect_fn), Some(arr_fn)) = (
            self.open_query,
            self.add_counter,
            self.collect_data,
            self.get_array,
        ) else {
            return 0;
        };
        unsafe {
            if self.query == 0 {
                let mut q: isize = 0;
                if open_fn(PCWSTR::null(), 0, &mut q) != 0 || q == 0 {
                    return 0;
                }
                let pid = GetCurrentProcessId();
                let path = format!("\\GPU Engine(pid_{pid}_*)\\Utilization Percentage\0");
                let path_w: Vec<u16> = path.encode_utf16().collect();
                let mut c: isize = 0;
                if add_fn(q, PCWSTR(path_w.as_ptr()), 0, &mut c) != 0 || c == 0 {
                    if let Some(close_fn) = self.close_query {
                        let _ = close_fn(q);
                    }
                    return 0;
                }
                self.query = q;
                self.counter = c;
                let _ = collect_fn(self.query);
                self.has_baseline = true;
                return 0;
            }

            if collect_fn(self.query) != 0 {
                self.reset();
                return 0;
            }
            if !self.has_baseline {
                self.has_baseline = true;
                return 0;
            }

            const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
            const PDH_MORE_DATA: i32 = 0x8000_07D2u32 as i32;
            let mut buf_size = 0u32;
            let mut count = 0u32;
            let st = arr_fn(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut count,
                std::ptr::null_mut(),
            );
            if st != PDH_MORE_DATA || buf_size == 0 || count == 0 {
                return 0;
            }
            let item_size = std::mem::size_of::<PdhFmtCountervalueItemW>();
            let min_bytes = (count as usize).saturating_mul(item_size);
            let alloc_len = (buf_size as usize).max(min_bytes);
            let mut buf = vec![0u8; alloc_len];
            let st2 = arr_fn(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut count,
                buf.as_mut_ptr(),
            );
            if st2 != 0 || count == 0 {
                return 0;
            }
            let items = std::slice::from_raw_parts(
                buf.as_ptr() as *const PdhFmtCountervalueItemW,
                (count as usize).min(buf.len() / item_size),
            );
            let mut sum = 0.0f64;
            for item in items {
                // PDH_CSTATUS_VALID_DATA (0) or PDH_CSTATUS_NEW_DATA (1)
                if item.fmt_value.c_status <= 1 && item.fmt_value.double_value.is_finite() {
                    sum += item.fmt_value.double_value.max(0.0);
                }
            }
            (sum.clamp(0.0, 100.0) * 10.0).round() as u16
        }
    }
}

impl Drop for ProcessGpuMonitor {
    fn drop(&mut self) {
        self.reset();
    }
}

pub fn read_process_ram_mb() -> u32 {
    unsafe {
        let proc_h = GetCurrentProcess();
        let mut pmc2 = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
            ..Default::default()
        };
        if GetProcessMemoryInfo(
            proc_h,
            &mut pmc2 as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            pmc2.cb,
        )
        .is_ok()
            && pmc2.PrivateWorkingSetSize > 0
        {
            return ((pmc2.PrivateWorkingSetSize as f64) / (1024.0 * 1024.0))
                .round()
                .max(1.0) as u32;
        }
        let mut pmc_ex = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        if GetProcessMemoryInfo(
            proc_h,
            &mut pmc_ex as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            pmc_ex.cb,
        )
        .is_ok()
        {
            let bytes = if pmc_ex.PrivateUsage > 0 {
                pmc_ex.PrivateUsage
            } else {
                pmc_ex.WorkingSetSize
            };
            return ((bytes as f64) / (1024.0 * 1024.0)).round().max(1.0) as u32;
        }
        0
    }
}

/// Releases cold working-set pages back to the OS standby list after extended idle/hidden periods.
pub fn trim_process_working_set() {
    unsafe {
        let proc_h = GetCurrentProcess();
        let _ = SetProcessWorkingSetSizeEx(proc_h, usize::MAX, usize::MAX, Default::default());
        let _ = K32EmptyWorkingSet(proc_h);
    }
}

fn clean_consent_app_name(raw_subkey: &str) -> String {
    let trimmed = raw_subkey.trim();
    let leaf = if trimmed.contains('#') {
        trimmed.rsplit('#').next().unwrap_or(trimmed)
    } else {
        trimmed.split('_').next().unwrap_or(trimmed)
    };
    let no_ext = leaf
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .trim();
    if no_ext.is_empty() {
        "App".to_string()
    } else {
        let short: String = no_ext.chars().take(24).collect();
        let mut cs = short.chars();
        match cs.next() {
            Some(c) => format!("{}{}", c.to_uppercase(), cs.as_str()),
            None => "App".to_string(),
        }
    }
}

fn find_active_consent_app(cap: &str) -> Option<String> {
    let non_pkg = format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{cap}\\NonPackaged\0"
    );
    if let Some(app) = scan_consent_key(HKEY_CURRENT_USER, &non_pkg)
        .or_else(|| scan_consent_key(HKEY_LOCAL_MACHINE, &non_pkg))
    {
        return Some(app);
    }
    let base_path = format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{cap}\0"
    );
    scan_consent_key(HKEY_CURRENT_USER, &base_path)
        .or_else(|| scan_consent_key(HKEY_LOCAL_MACHINE, &base_path))
}

fn scan_consent_key(root: HKEY, subkey_nul: &str) -> Option<String> {
    unsafe {
        let w: Vec<u16> = subkey_nul.encode_utf16().collect();
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(w.as_ptr()), Some(0), KEY_READ, &mut hkey).0 != 0 {
            return None;
        }
        let mut active_app = None;
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let err = RegEnumKeyExW(
                hkey,
                idx,
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                None,
                None,
            );
            if err.0 != 0 {
                break;
            }
            idx += 1;
            let sub_slice = &name_buf[..name_len as usize];
            let sub_name = String::from_utf16_lossy(sub_slice);
            if sub_name.eq_ignore_ascii_case("NonPackaged") {
                continue;
            }
            let mut sub_nul = sub_slice.to_vec();
            sub_nul.push(0);
            let mut child = HKEY::default();
            if RegOpenKeyExW(hkey, PCWSTR(sub_nul.as_ptr()), Some(0), KEY_READ, &mut child).0 == 0 {
                let start = read_reg_qword(child, "LastUsedTimeStart\0");
                let stop = read_reg_qword(child, "LastUsedTimeStop\0");
                let _ = RegCloseKey(child);
                if matches!((start, stop), (Some(st), Some(sp)) if st > 0 && sp == 0) {
                    active_app = Some(clean_consent_app_name(&sub_name));
                    break;
                }
            }
        }
        let _ = RegCloseKey(hkey);
        active_app
    }
}

unsafe fn read_reg_qword(hkey: HKEY, name_nul: &str) -> Option<u64> {
    let nw: Vec<u16> = name_nul.encode_utf16().collect();
    let mut ty = 0u32;
    let mut buf = [0u8; 8];
    let mut len = 8u32;
    let rc = RegQueryValueExW(
        hkey,
        PCWSTR(nw.as_ptr()),
        None,
        Some(&mut ty as *mut _ as *mut _),
        Some(buf.as_mut_ptr()),
        Some(&mut len),
    );
    if rc.0 == 0 && ty == REG_QWORD.0 && len == 8 {
        Some(u64::from_le_bytes(buf))
    } else {
        None
    }
}

fn find_active_capture_app() -> Option<String> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::IAudioSessionControl2;
    use windows::Win32::System::ProcessStatus::GetModuleBaseNameW;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eCapture, eMultimedia).ok()?;
        let mgr: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).ok()?;
        let session_enum = mgr.GetSessionEnumerator().ok()?;
        let count = session_enum.GetCount().unwrap_or(0);
        for i in 0..count {
            if let Ok(ctrl) = session_enum.GetSession(i) {
                if let Ok(state) = ctrl.GetState() {
                    if state == AudioSessionStateActive {
                        if let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() {
                            if let Ok(pid) = ctrl2.GetProcessId() {
                                if pid != 0 {
                                    if let Ok(proc_h) = OpenProcess(
                                        PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
                                        false,
                                        pid,
                                    ) {
                                        let mut buf = [0u16; 128];
                                        let n = GetModuleBaseNameW(proc_h, None, &mut buf);
                                        let _ = CloseHandle(proc_h);
                                        if n > 0 {
                                            let s = String::from_utf16_lossy(&buf[..n as usize]);
                                            return Some(clean_consent_app_name(&s));
                                        }
                                    }
                                }
                            }
                        }
                        return Some("Microphone".to_string());
                    }
                }
            }
        }
        None
    }
}

pub fn bt_addr_hex_u64(addr: u64) -> String {
    format!("{addr:012X}")
}

/// Queries Windows PnP `DEVPKEY_Bluetooth_Battery` (`{104EA319-6EE2-4701-BD47-8DDBF425BBE5}`, pid 2)
/// across present devices, matching by 12-hex BT MAC in instance ID or friendly device name.
pub fn query_bluetooth_device_battery_pct(device_name: &str, bt_addr: u64) -> Option<u8> {
    use windows::core::GUID;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
        SetupDiGetDeviceInstanceIdW, SetupDiGetDevicePropertyW, DIGCF_ALLCLASSES, DIGCF_PRESENT,
        HDEVINFO, SP_DEVINFO_DATA,
    };
    use windows::Win32::Devices::Properties::{
        DEVPROPTYPE, DEVPROP_TYPE_BYTE, DEVPROP_TYPE_UINT32,
    };
    use windows::Win32::Foundation::DEVPROPKEY;

    // DEVPKEY_Bluetooth_Battery = {104EA319-6EE2-4701-BD47-8DDBF425BBE5}, 2
    const DEVPKEY_BT_BATTERY: DEVPROPKEY = DEVPROPKEY {
        fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5),
        pid: 2,
    };
    // DEVPKEY_Device_FriendlyName = {A45C254E-DF1C-4EFD-8020-67D146A850E0}, 14
    const DEVPKEY_FRIENDLY_NAME: DEVPROPKEY = DEVPROPKEY {
        fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
        pid: 14,
    };
    // DEVPKEY_Device_DeviceDesc = {A45C254E-DF1C-4EFD-8020-67D146A850E0}, 2
    const DEVPKEY_DEV_DESC: DEVPROPKEY = DEVPROPKEY {
        fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
        pid: 2,
    };

    let addr_hex = if bt_addr != 0 { Some(bt_addr_hex_u64(bt_addr)) } else { None };
    let name_low = device_name.trim().to_ascii_lowercase();

    unsafe {
        let Ok(dev_info) = SetupDiGetClassDevsW(None, None, None, DIGCF_ALLCLASSES | DIGCF_PRESENT) else {
            return None;
        };
        struct InfoGuard(HDEVINFO);
        impl Drop for InfoGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = SetupDiDestroyDeviceInfoList(self.0);
                }
            }
        }
        let _guard = InfoGuard(dev_info);

        let mut idx = 0u32;
        loop {
            let mut dev_data = SP_DEVINFO_DATA {
                cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(dev_info, idx, &mut dev_data).is_err() {
                break;
            }
            idx += 1;

            let mut prop_type = DEVPROPTYPE(0);
            let mut bat_buf = [0u8; 8];
            let mut req_sz = 0u32;
            if SetupDiGetDevicePropertyW(
                dev_info,
                &dev_data,
                &DEVPKEY_BT_BATTERY,
                &mut prop_type,
                Some(&mut bat_buf),
                Some(&mut req_sz),
                0,
            )
            .is_err()
            {
                continue;
            }
            let pct_opt = if prop_type == DEVPROP_TYPE_BYTE && req_sz >= 1 {
                Some(bat_buf[0].min(100))
            } else if prop_type == DEVPROP_TYPE_UINT32 && req_sz >= 4 {
                let v = u32::from_le_bytes([bat_buf[0], bat_buf[1], bat_buf[2], bat_buf[3]]);
                Some(v.min(100) as u8)
            } else {
                None
            };
            let Some(pct) = pct_opt else {
                continue;
            };

            let mut id_w = [0u16; 256];
            let mut id_len = 0u32;
            let inst_id = if SetupDiGetDeviceInstanceIdW(
                dev_info,
                &dev_data,
                Some(&mut id_w),
                Some(&mut id_len),
            )
            .is_ok()
            {
                slice_z_to_string(&id_w)
            } else {
                String::new()
            };

            let read_prop_str = |key: &DEVPROPKEY| -> String {
                let mut wbuf = [0u16; 256];
                let mut ptype = DEVPROPTYPE(0);
                let mut rsz = 0u32;
                let byte_slice = std::slice::from_raw_parts_mut(
                    wbuf.as_mut_ptr() as *mut u8,
                    std::mem::size_of_val(&wbuf),
                );
                if SetupDiGetDevicePropertyW(
                    dev_info,
                    &dev_data,
                    key,
                    &mut ptype,
                    Some(byte_slice),
                    Some(&mut rsz),
                    0,
                )
                .is_ok()
                {
                    slice_z_to_string(&wbuf)
                } else {
                    String::new()
                }
            };

            let inst_up = inst_id.to_ascii_uppercase();
            if let Some(ref hex) = addr_hex {
                if inst_up.contains(hex) {
                    return Some(pct);
                }
            }
            if !name_low.is_empty() {
                let fname = read_prop_str(&DEVPKEY_FRIENDLY_NAME).to_ascii_lowercase();
                let desc = read_prop_str(&DEVPKEY_DEV_DESC).to_ascii_lowercase();
                if (!fname.is_empty() && (fname.contains(&name_low) || name_low.contains(&fname)))
                    || (!desc.is_empty() && (desc.contains(&name_low) || name_low.contains(&desc)))
                {
                    return Some(pct);
                }
            }
        }
    }
    None
}

/// Connected Bluetooth peripheral with a readable battery percentage (`DEVPKEY_Bluetooth_Battery`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtDeviceBattery {
    pub name: String,
    pub percent: u8,
}

/// One-shot per-device cooldown & hysteresis tracker for `< 15%` Bluetooth peripheral battery alerts.
#[derive(Debug, Clone)]
pub struct BtLowBatteryTracker {
    last_alerted_ms: HashMap<String, u64>,
    cooldown_ms: u64,
}

impl Default for BtLowBatteryTracker {
    fn default() -> Self {
        Self {
            last_alerted_ms: HashMap::new(),
            cooldown_ms: 30 * 60 * 1000,
        }
    }
}

impl BtLowBatteryTracker {
    #[cfg_attr(not(test), allow(dead_code))]
    #[must_use]
    pub fn with_cooldown_ms(cooldown_ms: u64) -> Self {
        Self {
            last_alerted_ms: HashMap::new(),
            cooldown_ms,
        }
    }

    pub fn evaluate(
        &mut self,
        devices: &[BtDeviceBattery],
        enabled: bool,
        now_ms: u64,
    ) -> Option<(String, u8)> {
        if !enabled {
            return None;
        }
        let mut alert_match: Option<(String, u8)> = None;
        for dev in devices {
            let key = dev.name.trim().to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            if dev.percent >= 20 {
                self.last_alerted_ms.remove(&key);
                continue;
            }
            if dev.percent < 15 && alert_match.is_none() {
                let on_cooldown = self
                    .last_alerted_ms
                    .get(&key)
                    .is_some_and(|&prev| now_ms.saturating_sub(prev) < self.cooldown_ms);
                if !on_cooldown {
                    self.last_alerted_ms.insert(key, now_ms);
                    alert_match = Some((dev.name.clone(), dev.percent));
                }
            }
        }
        alert_match
    }
}

/// Enumerates ONLY connected Bluetooth devices that expose a real readable battery percentage.
/// Returns an empty list if none are detected so UI never shows empty placeholders.
pub fn query_connected_bt_battery_devices() -> Vec<BtDeviceBattery> {
    let connected = query_connected_bt_devices();
    let mut out = Vec::new();
    for (name, addr) in connected {
        if let Some(pct) = query_bluetooth_device_battery_pct(&name, addr) {
            out.push(BtDeviceBattery {
                name,
                percent: pct.min(100),
            });
        }
    }
    out.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    out
}

fn query_connected_bt_devices() -> HashMap<String, u64> {
    let mut out = HashMap::new();
    unsafe {
        let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: true.into(),
            fReturnRemembered: true.into(),
            fReturnConnected: true.into(),
            fReturnUnknown: false.into(),
            fIssueInquiry: false.into(),
            cTimeoutMultiplier: 0,
            hRadio: HANDLE::default(),
        };
        let mut info = BLUETOOTH_DEVICE_INFO {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        if let Ok(hfind) = BluetoothFindFirstDevice(&params, &mut info) {
            loop {
                if info.fConnected.as_bool() {
                    let name = slice_z_to_string(&info.szName);
                    if !name.is_empty() {
                        let addr = info.Address.Anonymous.ullLong;
                        out.insert(name, addr);
                    }
                }
                info = BLUETOOTH_DEVICE_INFO {
                    dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
                    ..Default::default()
                };
                if BluetoothFindNextDevice(hfind, &mut info).is_err() {
                    break;
                }
            }
            let _ = BluetoothFindDeviceClose(hfind);
        }
    }
    out
}

fn first_drive_letter(mask: u32) -> Option<char> {
    for bit in 0..26u32 {
        if (mask & (1 << bit)) != 0 {
            return Some((b'A' + bit as u8) as char);
        }
    }
    None
}

fn parse_device_interface_friendly_name(iface: &str) -> Option<(DeviceKind, String)> {
    // Typical interface path: \\?\USB#VID_...&PID_...#serial#{guid} or \\?\BTHENUM#... or \\?\SWD#WPDBUSENUM#...
    let clean = iface.trim_start_matches("\\\\?\\").trim_start_matches("\\??\\");
    let parts: Vec<&str> = clean.split('#').collect();
    if parts.len() < 3 {
        return None;
    }
    let bus = parts[0].to_ascii_uppercase();
    let hw = parts[1].to_ascii_uppercase();
    let is_wpd_phone = bus == "SWD" && (hw.contains("WPD") || iface.to_ascii_uppercase().contains("6AC27878-A6FA-4155-BA85-F98F491D4F33"));
    if bus != "USB" && bus != "HID" && !bus.starts_with("BTH") && !is_wpd_phone {
        return None;
    }
    let enum_sub = format!("SYSTEM\\CurrentControlSet\\Enum\\{}\\{}\\{}\0", parts[0], parts[1], parts[2]);
    let friendly = read_reg_string_hklm(&enum_sub, "FriendlyName\0")
        .or_else(|| read_reg_string_hklm(&enum_sub, "DeviceDesc\0"))
        .map(|s| {
            // Trim resource prefixes like "@usb.inf,%usbhub.svc%;USB Root Hub"
            s.rsplit(';').next().unwrap_or(&s).trim().to_string()
        })
        .filter(|s| !s.is_empty());

    let friendly_low = friendly.as_deref().unwrap_or("").to_ascii_lowercase();
    let is_phone_hw = is_wpd_phone
        || (hw.contains("MI_00") && friendly_low.contains("mtp"))
        || friendly_low.contains("android")
        || friendly_low.contains("iphone")
        || friendly_low.contains("adb")
        || friendly_low.contains("mtp")
        || friendly_low.contains("phone");

    let kind = if bus.starts_with("BTH") {
        DeviceKind::Bluetooth
    } else if is_phone_hw {
        DeviceKind::WiredPhone
    } else {
        DeviceKind::Usb
    };

    let label = friendly.unwrap_or_else(|| {
        match kind {
            DeviceKind::Bluetooth => "Bluetooth Device".to_string(),
            DeviceKind::WiredPhone => "Android Phone".to_string(),
            _ => "USB Device".to_string(),
        }
    });
    Some((kind, label))
}

fn read_reg_string_hklm(subkey_nul: &str, val_nul: &str) -> Option<String> {
    unsafe {
        let sk: Vec<u16> = subkey_nul.encode_utf16().collect();
        let vn: Vec<u16> = val_nul.encode_utf16().collect();
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(sk.as_ptr()), Some(0), KEY_READ, &mut hkey).0 != 0 {
            return None;
        }
        let mut ty = 0u32;
        let mut len = 512u32;
        let mut buf = vec![0u8; len as usize];
        let rc = RegQueryValueExW(
            hkey,
            PCWSTR(vn.as_ptr()),
            None,
            Some(&mut ty as *mut _ as *mut _),
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        );
        let _ = RegCloseKey(hkey);
        if rc.0 == 0 && ty == REG_SZ.0 && len >= 2 {
            let u16s: Vec<u16> = buf[..len as usize]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            Some(slice_z_to_string(&u16s))
        } else {
            None
        }
    }
}

unsafe fn pwstr_to_string_lossy(ptr: *const u16, max_chars: usize) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let slice = std::slice::from_raw_parts(ptr, max_chars);
    slice_z_to_string(slice)
}

fn slice_z_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn read_caps_lock() -> bool {
    unsafe { (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0 }
}

fn read_foreground_hwnd_and_hkl() -> Option<(usize, usize)> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return None;
        }
        let tid = GetWindowThreadProcessId(fg, None);
        if tid == 0 {
            return None;
        }
        Some((fg.0 as usize, GetKeyboardLayout(tid).0 as usize))
    }
}

fn query_locale_str(lcid: u32, lctype: u32) -> Option<String> {
    let mut buf = [0u16; 96];
    let len = unsafe { GetLocaleInfoW(lcid, lctype, Some(&mut buf)) };
    if len <= 1 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..(len as usize - 1)]))
}

pub const WM_APP_WEATHER_UPDATED: u32 = 0x8000 + 74;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct HourlyWeatherPoint {
    pub hour_label: String,
    pub temp_c: f32,
    pub weather_code: i64,
    pub precip_prob: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LocalWeatherSnapshot {
    pub temp_c: f32,
    pub label: String,
    pub humidity_pct: Option<u8>,
    pub wind_kmh: Option<f32>,
    pub hourly: Vec<HourlyWeatherPoint>,
}

#[must_use]
pub fn wmo_weather_icon_char(code: i64) -> &'static str {
    match code {
        0 => "☀",
        1..=3 => "⛅",
        45 | 48 => "🌫",
        51..=67 | 80..=82 => "🌧",
        71..=77 | 85 | 86 => "❄",
        95..=99 => "⛈",
        _ => "☁",
    }
}

fn format_open_meteo_hour(raw: &str) -> String {
    if let Some(t_pos) = raw.find('T') {
        let rest = &raw[t_pos + 1..];
        if rest.len() >= 2 {
            return format!("{}:00", &rest[..2]);
        }
    }
    raw.to_string()
}

/// Parses Open-Meteo current + 6h hourly forecast JSON cleanly.
#[must_use]
pub fn parse_open_meteo_weather_json(raw: &str) -> Option<LocalWeatherSnapshot> {
    let val = serde_json::from_str::<serde_json::Value>(raw).ok()?;
    let cur = val.get("current")?;
    let temp_c = cur.get("temperature_2m")?.as_f64()? as f32;
    let code = cur
        .get("weather_code")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let is_night = cur
        .get("is_day")
        .and_then(|v| v.as_i64())
        .map(|d| d == 0)
        .unwrap_or(false);
    let humidity_pct = cur
        .get("relative_humidity_2m")
        .and_then(|v| v.as_f64())
        .map(|h| h.round().clamp(0.0, 100.0) as u8);
    let wind_kmh = cur
        .get("wind_speed_10m")
        .and_then(|v| v.as_f64())
        .map(|w| w.max(0.0) as f32);

    let mut hourly = Vec::new();
    if let Some(hr) = val.get("hourly") {
        let times = hr.get("time").and_then(|v| v.as_array());
        let temps = hr.get("temperature_2m").and_then(|v| v.as_array());
        let codes = hr.get("weather_code").and_then(|v| v.as_array());
        let precips = hr.get("precipitation_probability").and_then(|v| v.as_array());
        if let (Some(ts), Some(t2ms)) = (times, temps) {
            for idx in 0..ts.len().min(t2ms.len()).min(6) {
                let Some(t_str) = ts[idx].as_str() else { continue };
                let Some(htemp) = t2ms[idx].as_f64() else { continue };
                let hcode = codes
                    .and_then(|c| c.get(idx))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(code);
                let hpop = precips
                    .and_then(|p| p.get(idx))
                    .and_then(|v| v.as_f64())
                    .map(|v| v.round().clamp(0.0, 100.0) as u8);
                hourly.push(HourlyWeatherPoint {
                    hour_label: format_open_meteo_hour(t_str),
                    temp_c: htemp as f32,
                    weather_code: hcode,
                    precip_prob: hpop,
                });
            }
        }
    }

    Some(LocalWeatherSnapshot {
        temp_c,
        label: wmo_weather_label(code, is_night).to_string(),
        humidity_pct,
        wind_kmh,
        hourly,
    })
}

static WEATHER_MAILBOX: OnceLock<Mutex<Option<LocalWeatherSnapshot>>> = OnceLock::new();
static WEATHER_IN_FLIGHT: AtomicU64 = AtomicU64::new(0);

pub fn take_weather_update() -> Option<LocalWeatherSnapshot> {
    WEATHER_MAILBOX
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()?
        .take()
}

pub fn wmo_weather_label(code: i64, is_night: bool) -> &'static str {
    match code {
        0 => if is_night { "Clear Night" } else { "Clear" },
        1..=3 => "Partly Cloudy",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61..=67 => "Rain",
        71..=77 => "Snow",
        80..=82 => "Showers",
        85 | 86 => "Snow Showers",
        95..=99 => "Thunderstorm",
        _ => "Cloudy",
    }
}

pub fn spawn_fetch_local_weather(hwnd: HWND, lat: f64, lon: f64, now_ms: u64) {
    let prev = WEATHER_IN_FLIGHT.load(Ordering::Relaxed);
    if prev != 0 && now_ms.saturating_sub(prev) < 15_000 {
        return;
    }
    WEATHER_IN_FLIGHT.store(now_ms.max(1), Ordering::Relaxed);
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchWeather".into())
        .spawn(move || {
            let path = format!(
                "/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,relative_humidity_2m,wind_speed_10m,weather_code,is_day&hourly=temperature_2m,weather_code,precipitation_probability&forecast_hours=6&timezone=auto",
                lat, lon
            );
            match crate::widgets::gemini::winhttp_request(
                "GET",
                "api.open-meteo.com",
                &path,
                "",
                &[],
            ) {
                Ok((status, raw)) if (200..300).contains(&status) => {
                    if let Some(snap) = parse_open_meteo_weather_json(&raw) {
                        logger::info(&format!(
                            "[weather] fetched {:.1}C ({}, hum={:?}%, wind={:?}km/h, {}h hourly) from Open-Meteo",
                            snap.temp_c,
                            snap.label,
                            snap.humidity_pct,
                            snap.wind_kmh,
                            snap.hourly.len()
                        ));
                        if let Ok(mut g) = WEATHER_MAILBOX.get_or_init(|| Mutex::new(None)).lock() {
                            *g = Some(snap);
                        }
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(hwnd_raw as _)),
                                WM_APP_WEATHER_UPDATED,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    } else {
                        logger::warn("[weather] Failed to parse Open-Meteo JSON payload");
                    }
                }
                Ok((status, _)) => {
                    logger::warn(&format!("[weather] Open-Meteo returned HTTP {status}"));
                }
                Err(e) => {
                    logger::warn(&format!("[weather] Open-Meteo request failed: {e}"));
                }
            }
            WEATHER_IN_FLIGHT.store(0, Ordering::Relaxed);
        })
        .ok();
}

/// Returns milliseconds since the last OS keyboard/mouse input (`GetLastInputInfo`).
pub fn query_system_idle_ms() -> u64 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii).as_bool() {
            let now_tick = GetTickCount();
            now_tick.wrapping_sub(lii.dwTime) as u64
        } else {
            0
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct LiveSystemStatsSnapshot {
    pub cpu_pct: f32,
    pub gpu_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_pct: f32,
    pub cpu_temp_c: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub sampled_at_ms: u64,
}

fn round1(v: f64) -> f32 {
    ((v * 10.0).round() / 10.0) as f32
}

pub(crate) fn compute_ram_gb_and_pct(total_bytes: u64, avail_bytes: u64) -> (f32, f32, f32) {
    if total_bytes == 0 {
        return (0.0, 0.0, 0.0);
    }
    const GIB: f64 = 1_073_741_824.0;
    let used_bytes = total_bytes.saturating_sub(avail_bytes);
    let total_gb = total_bytes as f64 / GIB;
    let used_gb = used_bytes as f64 / GIB;
    let pct = (used_bytes as f64 / total_bytes as f64) * 100.0;
    (round1(used_gb), round1(total_gb), round1(pct.clamp(0.0, 100.0)))
}

pub(crate) fn compute_system_cpu_pct(prev: (u64, u64, u64), cur: (u64, u64, u64)) -> f32 {
    let idle_d = cur.0.saturating_sub(prev.0);
    let kernel_d = cur.1.saturating_sub(prev.1);
    let user_d = cur.2.saturating_sub(prev.2);
    let total_d = kernel_d.saturating_add(user_d);
    if total_d == 0 {
        return 0.0;
    }
    let busy_d = total_d.saturating_sub(idle_d);
    let pct = (busy_d as f64 / total_d as f64) * 100.0;
    round1(pct.clamp(0.0, 100.0))
}

fn read_system_cpu_times() -> Option<(u64, u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
    unsafe {
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
    }
    Some((to_u64(idle), to_u64(kernel), to_u64(user)))
}

fn read_system_ram_gb_and_pct() -> (f32, f32, f32) {
    let mut ms = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut ms).is_ok() };
    if !ok {
        return (0.0, 0.0, 0.0);
    }
    compute_ram_gb_and_pct(ms.ullTotalPhys, ms.ullAvailPhys)
}

pub(crate) fn parse_gpu_engine_bucket(instance_name: &str) -> String {
    let mut luid = "default";
    if let Some(idx) = instance_name.find("luid_") {
        let rest = &instance_name[idx + 5..];
        luid = rest.split("_phys_").next().unwrap_or(rest);
    }
    let engtype = instance_name
        .rsplit("engtype_")
        .next()
        .filter(|s| !s.is_empty() && *s != instance_name)
        .unwrap_or("all");
    format!("{luid}:{engtype}")
}

pub(crate) fn kelvin_raw_to_celsius(raw: f64) -> Option<f32> {
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let c = if raw > 1000.0 {
        (raw / 10.0) - 273.15
    } else {
        raw - 273.15
    };
    if (10.0..=125.0).contains(&c) {
        Some(((c * 100.0).round() / 100.0) as f32)
    } else {
        None
    }
}

struct PdhApi {
    open_query: PdhOpenQueryW,
    add_counter: PdhAddEnglishCounterW,
    collect_data: PdhCollectQueryData,
    get_array: PdhGetFormattedCounterArrayW,
    close_query: PdhCloseQuery,
}

impl PdhApi {
    fn load() -> Option<Self> {
        unsafe {
            let dll: Vec<u16> = "pdh.dll\0".encode_utf16().collect();
            let hmod = LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
            let p_open = GetProcAddress(hmod, PCSTR(b"PdhOpenQueryW\0".as_ptr()))?;
            let p_add = GetProcAddress(hmod, PCSTR(b"PdhAddEnglishCounterW\0".as_ptr()))?;
            let p_collect = GetProcAddress(hmod, PCSTR(b"PdhCollectQueryData\0".as_ptr()))?;
            let p_arr = GetProcAddress(hmod, PCSTR(b"PdhGetFormattedCounterArrayW\0".as_ptr()))?;
            let p_close = GetProcAddress(hmod, PCSTR(b"PdhCloseQuery\0".as_ptr()))?;
            Some(Self {
                open_query: std::mem::transmute(p_open),
                add_counter: std::mem::transmute(p_add),
                collect_data: std::mem::transmute(p_collect),
                get_array: std::mem::transmute(p_arr),
                close_query: std::mem::transmute(p_close),
            })
        }
    }

    unsafe fn open_counter(&self, path_nul: &str) -> Option<(isize, isize)> {
        let mut q: isize = 0;
        if (self.open_query)(PCWSTR::null(), 0, &mut q) != 0 || q == 0 {
            return None;
        }
        let path_w: Vec<u16> = path_nul.encode_utf16().collect();
        let mut c: isize = 0;
        if (self.add_counter)(q, PCWSTR(path_w.as_ptr()), 0, &mut c) != 0 || c == 0 {
            let _ = (self.close_query)(q);
            return None;
        }
        Some((q, c))
    }

    unsafe fn collect_array(&self, counter: isize) -> Vec<(String, f64)> {
        const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
        const PDH_MORE_DATA: i32 = 0x8000_07D2u32 as i32;
        let mut buf_size = 0u32;
        let mut count = 0u32;
        let st = (self.get_array)(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut count,
            std::ptr::null_mut(),
        );
        if st != PDH_MORE_DATA || buf_size == 0 || count == 0 {
            return Vec::new();
        }
        let item_size = std::mem::size_of::<PdhFmtCountervalueItemW>();
        let min_bytes = (count as usize).saturating_mul(item_size);
        let alloc_len = (buf_size as usize).max(min_bytes);
        let mut buf = vec![0u8; alloc_len];
        let st2 = (self.get_array)(counter, PDH_FMT_DOUBLE, &mut buf_size, &mut count, buf.as_mut_ptr());
        if st2 != 0 || count == 0 {
            return Vec::new();
        }
        let items = std::slice::from_raw_parts(
            buf.as_ptr() as *const PdhFmtCountervalueItemW,
            (count as usize).min(buf.len() / item_size),
        );
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            if item.fmt_value.c_status <= 1 && item.fmt_value.double_value.is_finite() {
                let name = pwstr_to_string_lossy(item.sz_name, 160);
                out.push((name, item.fmt_value.double_value));
            }
        }
        out
    }
}

struct SystemWideStatsSampler {
    pdh: Option<PdhApi>,
    pdh_probed: bool,
    gpu_query: isize,
    gpu_counter: isize,
    gpu_baseline: bool,
    temp_query: isize,
    temp_counter: isize,
    temp_unavailable: bool,
    prev_cpu: Option<(u64, u64, u64)>,
    last_sampled_ms: u64,
    cached: Option<LiveSystemStatsSnapshot>,
}

impl Default for SystemWideStatsSampler {
    fn default() -> Self {
        Self {
            pdh: None,
            pdh_probed: false,
            gpu_query: 0,
            gpu_counter: 0,
            gpu_baseline: false,
            temp_query: 0,
            temp_counter: 0,
            temp_unavailable: false,
            prev_cpu: None,
            last_sampled_ms: 0,
            cached: None,
        }
    }
}

impl Drop for SystemWideStatsSampler {
    fn drop(&mut self) {
        if let Some(ref pdh) = self.pdh {
            unsafe {
                if self.gpu_query != 0 {
                    let _ = (pdh.close_query)(self.gpu_query);
                }
                if self.temp_query != 0 {
                    let _ = (pdh.close_query)(self.temp_query);
                }
            }
        }
    }
}

impl SystemWideStatsSampler {
    fn ensure_pdh(&mut self) {
        if !self.pdh_probed {
            self.pdh_probed = true;
            self.pdh = PdhApi::load();
        }
        let Some(ref pdh) = self.pdh else {
            return;
        };
        unsafe {
            if self.gpu_query == 0 {
                if let Some((q, c)) = pdh.open_counter("\\GPU Engine(*)\\Utilization Percentage\0") {
                    self.gpu_query = q;
                    self.gpu_counter = c;
                    let _ = (pdh.collect_data)(q);
                    self.gpu_baseline = true;
                }
            }
            if !self.temp_unavailable && self.temp_query == 0 {
                if let Some((q, c)) = pdh.open_counter("\\Thermal Zone Information(*)\\Temperature\0") {
                    self.temp_query = q;
                    self.temp_counter = c;
                    let _ = (pdh.collect_data)(q);
                } else {
                    self.temp_unavailable = true;
                }
            }
        }
    }

    fn sample_gpu_pct(&mut self) -> f32 {
        let Some(ref pdh) = self.pdh else {
            return 0.0;
        };
        if self.gpu_query == 0 {
            return 0.0;
        }
        unsafe {
            if (pdh.collect_data)(self.gpu_query) != 0 {
                let _ = (pdh.close_query)(self.gpu_query);
                self.gpu_query = 0;
                self.gpu_counter = 0;
                self.gpu_baseline = false;
                return 0.0;
            }
            if !self.gpu_baseline {
                self.gpu_baseline = true;
                return 0.0;
            }
            let entries = pdh.collect_array(self.gpu_counter);
            if entries.is_empty() {
                return 0.0;
            }
            let mut buckets: HashMap<String, f64> = HashMap::new();
            for (name, val) in entries {
                let bucket = parse_gpu_engine_bucket(&name);
                *buckets.entry(bucket).or_insert(0.0) += val.max(0.0);
            }
            let max_pct = buckets.values().copied().fold(0.0f64, f64::max);
            round1(max_pct.clamp(0.0, 100.0))
        }
    }

    fn sample_cpu_temp_c(&mut self) -> Option<f32> {
        let pdh = self.pdh.as_ref()?;
        if self.temp_unavailable || self.temp_query == 0 {
            return None;
        }
        unsafe {
            if (pdh.collect_data)(self.temp_query) != 0 {
                let _ = (pdh.close_query)(self.temp_query);
                self.temp_query = 0;
                self.temp_counter = 0;
                self.temp_unavailable = true;
                return None;
            }
            let entries = pdh.collect_array(self.temp_counter);
            entries
                .into_iter()
                .filter_map(|(_, val)| kelvin_raw_to_celsius(val))
                .reduce(f32::max)
                .map(|c| round1(c as f64))
        }
    }

    fn sample_now(&mut self) -> LiveSystemStatsSnapshot {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if let Some(ref cached) = self.cached {
            if now_ms.saturating_sub(self.last_sampled_ms) < 350 {
                return cached.clone();
            }
        }

        self.ensure_pdh();
        if self.prev_cpu.is_none() {
            self.prev_cpu = read_system_cpu_times();
            std::thread::sleep(std::time::Duration::from_millis(110));
        }

        let cur_cpu = read_system_cpu_times();
        let cpu_pct = match (self.prev_cpu, cur_cpu) {
            (Some(prev), Some(cur)) => compute_system_cpu_pct(prev, cur),
            _ => 0.0,
        };
        if cur_cpu.is_some() {
            self.prev_cpu = cur_cpu;
        }

        let (ram_used_gb, ram_total_gb, ram_pct) = read_system_ram_gb_and_pct();
        let gpu_pct = self.sample_gpu_pct();
        let cpu_temp_c = self.sample_cpu_temp_c();

        let snap = LiveSystemStatsSnapshot {
            cpu_pct,
            gpu_pct,
            ram_used_gb,
            ram_total_gb,
            ram_pct,
            cpu_temp_c,
            gpu_temp_c: None,
            sampled_at_ms: now_ms,
        };
        self.last_sampled_ms = now_ms;
        self.cached = Some(snap.clone());
        snap
    }
}

static LIVE_SYSTEM_STATS_SAMPLER: OnceLock<Mutex<SystemWideStatsSampler>> = OnceLock::new();

pub fn sample_live_system_stats() -> LiveSystemStatsSnapshot {
    let m = LIVE_SYSTEM_STATS_SAMPLER.get_or_init(|| Mutex::new(SystemWideStatsSampler::default()));
    match m.lock() {
        Ok(mut g) => g.sample_now(),
        Err(_) => LiveSystemStatsSnapshot {
            cpu_pct: 0.0,
            gpu_pct: 0.0,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            ram_pct: 0.0,
            cpu_temp_c: None,
            gpu_temp_c: None,
            sampled_at_ms: 0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_cpu_and_formats_net_rates_cleanly() {
        assert_eq!(compute_process_cpu_tenths((0, 0), (1000, 1000), 4), 250);
        assert_eq!(compute_process_cpu_tenths((0, 0), (10_000, 10), 1), 1);
        assert_eq!(SystemStats { cpu_tenths: 1, ..Default::default() }.format_cpu(), "0.1%");
        assert_eq!(SystemStats { proc_gpu_tenths: 14, ..Default::default() }.format_gpu(), "1.4%");
        assert_eq!(SystemStats::format_rate(512), "512B/s");
        assert_eq!(SystemStats::format_rate(153_600), "150K/s");
        assert_eq!(SystemStats::format_rate(2_621_440), "2.5M/s");
        assert_eq!(first_drive_letter(0b10000), Some('E'));
    }

    #[test]
    fn disabled_system_monitor_performs_no_sampling_and_resets() {
        let mut mon = SmartHudMonitors::new();
        assert!(mon.poll_system_stats(false, true, 1000).is_none());
        let first = mon.poll_system_stats(true, false, 1000);
        assert!(first.is_some());
        assert!(mon.poll_system_stats(false, true, 2000).is_none());
        assert_eq!(mon.last_sys_ms, 0);
    }

    #[test]
    fn wmo_weather_code_maps_human_labels() {
        assert_eq!(wmo_weather_label(0, false), "Clear");
        assert_eq!(wmo_weather_label(0, true), "Clear Night");
        assert_eq!(wmo_weather_label(2, false), "Partly Cloudy");
        assert_eq!(wmo_weather_label(63, false), "Rain");
        assert_eq!(wmo_weather_label(95, false), "Thunderstorm");
    }

    #[test]
    fn system_stats_math_and_gpu_bucket_aggregation_work() {
        let (used_gb, total_gb, pct) = compute_ram_gb_and_pct(16 * 1024 * 1024 * 1024, 4 * 1024 * 1024 * 1024);
        assert!((total_gb - 16.0).abs() < 0.05);
        assert!((used_gb - 12.0).abs() < 0.05);
        assert!((pct - 75.0).abs() < 0.05);

        let cpu = compute_system_cpu_pct((1000, 2000, 1000), (1500, 2750, 1250));
        // total diff = 750 + 250 = 1000; idle diff = 500 -> 50.0%
        assert!((cpu - 50.0).abs() < 0.05);

        assert_eq!(
            parse_gpu_engine_bucket("pid_1234_luid_0x0_0x123_phys_0_eng_0_engtype_3D"),
            "0x0_0x123:3D"
        );
        assert_eq!(kelvin_raw_to_celsius(3150.0), Some(41.85));
        assert_eq!(kelvin_raw_to_celsius(320.15), Some(47.0));
        assert_eq!(kelvin_raw_to_celsius(0.0), None);
    }

    #[test]
    fn bluetooth_addr_hex_and_battery_clamp_work() {
        assert_eq!(bt_addr_hex_u64(0x001122AABBCC), "001122AABBCC");
        assert_eq!(bt_addr_hex_u64(0), "000000000000");
        // Safe on any machine even with no matching BT device attached
        assert!(query_bluetooth_device_battery_pct("__NonExistent_Nens_BT_Device__", 0).is_none());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProcessSortMode {
    #[default]
    Cpu,
    Ram,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TopProcessEntry {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f32,
    pub ram_mb: u32,
}

/// Strictly blocks terminating critical Windows system processes and Nens itself.
#[must_use]
pub fn is_protected_process(name: &str) -> bool {
    let base = name
        .trim()
        .trim_matches('"')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        base.as_str(),
        ""
            | "system"
            | "idle"
            | "system idle process"
            | "registry"
            | "csrss.exe"
            | "wininit.exe"
            | "winlogon.exe"
            | "lsass.exe"
            | "services.exe"
            | "smss.exe"
            | "svchost.exe"
            | "dwm.exe"
            | "explorer.exe"
            | "nens.exe"
            | "my_notch.exe"
    )
}

/// Safely terminates a user-space process, rejecting protected OS processes & Nens itself.
pub fn safe_terminate_process(pid: u32, name: &str) -> Result<(), String> {
    if pid <= 4 || pid == unsafe { GetCurrentProcessId() } || is_protected_process(name) {
        return Err(format!("Blocked terminating protected process: {name}"));
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return Err(format!("Access denied closing {name} ({pid})"));
        };
        let res = TerminateProcess(h, 1);
        let _ = CloseHandle(h);
        res.map_err(|e| format!("Failed closing {name}: {e}"))
    }
}

struct TopProcessSampler {
    prev_times_by_pid: HashMap<u32, u64>,
    prev_sample_ms: u64,
    cpu_cores: u64,
}

impl Default for TopProcessSampler {
    fn default() -> Self {
        let mut si = SYSTEM_INFO::default();
        unsafe {
            GetSystemInfo(&mut si);
        }
        Self {
            prev_times_by_pid: HashMap::new(),
            prev_sample_ms: 0,
            cpu_cores: (si.dwNumberOfProcessors as u64).max(1),
        }
    }
}

impl TopProcessSampler {
    fn sample(&mut self, sort: ProcessSortMode, now_ms: u64) -> Vec<TopProcessEntry> {
        let dt_100ns = if self.prev_sample_ms > 0 {
            now_ms.saturating_sub(self.prev_sample_ms).max(100) * 10_000
        } else {
            0
        };
        self.prev_sample_ms = now_ms;

        let mut next_times = HashMap::new();
        let mut entries = Vec::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return Vec::new();
            };
            let mut pe = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    if pid > 4 {
                        let name = slice_z_to_string(&pe.szExeFile);
                        if !name.is_empty() && !name.eq_ignore_ascii_case("System Idle Process") {
                            if let Ok(hproc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                                let mut c = FILETIME::default();
                                let mut e = FILETIME::default();
                                let mut k = FILETIME::default();
                                let mut u = FILETIME::default();
                                let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
                                let cpu_100ns = if GetProcessTimes(hproc, &mut c, &mut e, &mut k, &mut u).is_ok() {
                                    to_u64(k).saturating_add(to_u64(u))
                                } else {
                                    0
                                };
                                next_times.insert(pid, cpu_100ns);
                                let cpu_pct = if dt_100ns > 0 {
                                    if let Some(&prev_t) = self.prev_times_by_pid.get(&pid) {
                                        let diff = cpu_100ns.saturating_sub(prev_t);
                                        ((diff as f64 / (dt_100ns as f64 * self.cpu_cores as f64)) * 100.0)
                                            .clamp(0.0, 100.0) as f32
                                    } else {
                                        0.0
                                    }
                                } else {
                                    0.0
                                };
                                let mut pmc = PROCESS_MEMORY_COUNTERS::default();
                                pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                                let ram_mb = if GetProcessMemoryInfo(hproc, &mut pmc, pmc.cb).is_ok() {
                                    (pmc.WorkingSetSize / (1024 * 1024)) as u32
                                } else {
                                    0
                                };
                                let _ = CloseHandle(hproc);
                                entries.push(TopProcessEntry {
                                    pid,
                                    name,
                                    cpu_pct,
                                    ram_mb,
                                });
                            }
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        self.prev_times_by_pid = next_times;

        match sort {
            ProcessSortMode::Cpu => entries.sort_by(|a, b| {
                b.cpu_pct
                    .total_cmp(&a.cpu_pct)
                    .then_with(|| b.ram_mb.cmp(&a.ram_mb))
            }),
            ProcessSortMode::Ram => entries.sort_by(|a, b| {
                b.ram_mb
                    .cmp(&a.ram_mb)
                    .then_with(|| b.cpu_pct.total_cmp(&a.cpu_pct))
            }),
        }
        entries.truncate(3);
        entries
    }
}

/// Active telemetry demands pushed from the UI thread without blocking it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TelemetryDemand {
    pub privacy_enabled: bool,
    pub vitals_active: bool,
    pub vitals_top_procs_active: bool,
    pub vitals_proc_sort: ProcessSortMode,
    pub stats_active: bool,
    pub stats_net_enabled: bool,
    pub proc_mon_enabled: bool,
    pub widgets_bt_active: bool,
    pub bt_low_alert_enabled: bool,
    pub widgets_power_active: bool,
    pub bat_details_active: bool,
    pub widgets_dev_active: bool,
    pub brightness_enabled: bool,
    pub spike_alert_enabled: bool,
    pub power_tier: u8,
    pub display_off: bool,
}

/// Snapshot of updated background process monitor state pushed from `TelemetryWorker`.
#[derive(Clone, Debug)]
pub struct TelemetryProcessUpdate {
    pub active: Option<(crate::widgets::process_monitor::TrackedProcKind, u64)>,
    pub finished_banner: Option<(crate::widgets::process_monitor::TrackedProcKind, u64, u64)>,
    pub just_finished: Option<crate::widgets::process_monitor::TrackedProcKind>,
}

/// Latest hardware, COM privacy, PDH GPU, brightness, and process telemetry sampled off-thread.
#[derive(Clone, Debug, Default)]
pub struct TelemetrySnapshot {
    pub initial_bt: Option<HashSet<String>>,
    pub privacy: Option<PrivacyState>,
    pub vitals: Option<SystemVitals>,
    pub stats: Option<SystemStats>,
    pub bt_batteries: Option<Vec<BtDeviceBattery>>,
    pub power_plan: Option<crate::widgets::audio_power::WindowsPowerPlan>,
    pub battery_details: Option<crate::widgets::audio_power::BatteryPowerDetails>,
    pub top_processes: Option<Vec<TopProcessEntry>>,
    pub dev_flags: Option<(bool, bool)>,
    pub brightness_changed: Option<u8>,
    pub process_update: Option<TelemetryProcessUpdate>,
    pub resource_spike: Option<ResourceSpikeAlert>,
}

/// Dedicated background worker thread (`NensTelemetryWorker`) that owns blocking COM, PDH,
/// DXVA2/WMI, ToolHelp32, and Bluetooth SetupAPI queries so UI threads never stall.
pub struct TelemetryWorker {
    demand: std::sync::Arc<(std::sync::Mutex<TelemetryDemand>, std::sync::Condvar)>,
    snapshot: std::sync::Arc<std::sync::RwLock<TelemetrySnapshot>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl TelemetryWorker {
    pub fn spawn(hwnd: HWND, notify_msg: u32) -> Self {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Condvar, Mutex, RwLock,
        };
        let demand = Arc::new((Mutex::new(TelemetryDemand::default()), Condvar::new()));
        let snapshot = Arc::new(RwLock::new(TelemetrySnapshot::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let hwnd_raw = hwnd.0 as usize;

        let d_bg = demand.clone();
        let s_bg = snapshot.clone();
        let stop_bg = stop.clone();

        let join = std::thread::Builder::new()
            .name("NensTelemetryWorker".into())
            .spawn(move || {
                use windows::Win32::System::Com::{
                    CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED,
                };
                let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
                let mut monitors = SmartHudMonitors::new();
                let mut proc_mon = crate::widgets::process_monitor::ProcessMonitorState::new();
                let mut spike_mon = ResourceSpikeMonitor::default();
                let mut top_proc_sampler = TopProcessSampler::default();
                let mut prev_spike_cpu = read_system_cpu_times();
                let mut last_spike_poll_ms = 0u64;
                let mut last_top_procs_poll_ms = 0u64;

                // Populate expensive Bluetooth + DXVA2/WMI baselines off the UI thread.
                let init_bt: HashSet<String> = query_connected_bt_devices().into_keys().collect();
                monitors.last_brightness = monitors.read_brightness();
                if let Ok(mut snap) = s_bg.write() {
                    snap.initial_bt = Some(init_bt);
                }
                unsafe {
                    let target = HWND(hwnd_raw as *mut _);
                    let _ = PostMessageW(Some(target), notify_msg, WPARAM(0), LPARAM(0));
                }

                let mut prev_demand = TelemetryDemand::default();
                let mut last_proc_poll_ms = 0u64;
                let mut last_bt_bat_poll_ms = 0u64;
                let mut last_plan_poll_ms = 0u64;

                while !stop_bg.load(Ordering::Relaxed) {
                    let cur_demand = {
                        let (lock, cvar) = &*d_bg;
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            let any_enabled = !guard.display_off
                                && (guard.privacy_enabled
                                    || guard.vitals_active
                                    || guard.vitals_top_procs_active
                                    || guard.stats_active
                                    || guard.proc_mon_enabled
                                    || guard.widgets_bt_active
                                    || guard.bt_low_alert_enabled
                                    || guard.widgets_power_active
                                    || guard.bat_details_active
                                    || guard.widgets_dev_active
                                    || guard.brightness_enabled
                                    || guard.spike_alert_enabled);
                            if !any_enabled && !stop_bg.load(Ordering::Relaxed) {
                                // True Off Switch / Display Off: park worker on Condvar at 0% CPU until woken.
                                guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
                                continue;
                            }
                            let base_wait_ms = if guard.vitals_active
                                || guard.stats_active
                                || guard.privacy_enabled
                                || guard.brightness_enabled
                            {
                                150
                            } else {
                                450
                            };
                            let wait_ms = match guard.power_tier {
                                2 => base_wait_ms * 4,
                                1 => base_wait_ms * 2,
                                _ => base_wait_ms,
                            };
                            let (g2, _) = cvar
                                .wait_timeout(guard, std::time::Duration::from_millis(wait_ms))
                                .unwrap_or_else(|e| e.into_inner());
                            break *g2;
                        }
                    };
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    let slow_iv_ms: u64 = match cur_demand.power_tier {
                        2 => 4000,
                        1 => 2000,
                        _ => 950,
                    };

                    if cur_demand.vitals_active && !prev_demand.vitals_active {
                        monitors.last_vitals_ms = 0;
                    }
                    if (cur_demand.vitals_top_procs_active && !prev_demand.vitals_top_procs_active)
                        || cur_demand.vitals_proc_sort != prev_demand.vitals_proc_sort
                    {
                        last_top_procs_poll_ms = 0;
                    }
                    if cur_demand.stats_active && !prev_demand.stats_active {
                        monitors.last_sys_ms = 0;
                    }
                    if cur_demand.widgets_bt_active && !prev_demand.widgets_bt_active {
                        last_bt_bat_poll_ms = 0;
                    }
                    if cur_demand.widgets_power_active && !prev_demand.widgets_power_active {
                        last_plan_poll_ms = 0;
                    }
                    prev_demand = cur_demand;

                    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
                    let priv_upd = monitors.poll_privacy_if_enabled(cur_demand.privacy_enabled, now);
                    let vitals_upd = monitors.poll_system_vitals(cur_demand.vitals_active, now);
                    let stats_upd = monitors.poll_system_stats(
                        cur_demand.stats_active,
                        cur_demand.stats_net_enabled,
                        now,
                    );
                    let bt_bat_upd = if cur_demand.widgets_bt_active
                        && now.saturating_sub(last_bt_bat_poll_ms) >= (slow_iv_ms * 4).max(3500)
                    {
                        last_bt_bat_poll_ms = now;
                        Some(query_connected_bt_battery_devices())
                    } else if cur_demand.bt_low_alert_enabled
                        && (last_bt_bat_poll_ms == 0 || now.saturating_sub(last_bt_bat_poll_ms) >= 60_000)
                    {
                        last_bt_bat_poll_ms = now;
                        Some(query_connected_bt_battery_devices())
                    } else {
                        None
                    };
                    let mut bat_details_upd = None;
                    let power_plan_upd = if cur_demand.widgets_power_active
                        && now.saturating_sub(last_plan_poll_ms) >= (slow_iv_ms * 2).max(1800)
                    {
                        last_plan_poll_ms = now;
                        if cur_demand.bat_details_active {
                            bat_details_upd = Some(crate::widgets::audio_power::query_battery_power_details());
                        }
                        Some(crate::widgets::audio_power::query_active_power_plan())
                    } else if cur_demand.bat_details_active
                        && (last_plan_poll_ms == 0 || now.saturating_sub(last_plan_poll_ms) >= 60_000)
                    {
                        last_plan_poll_ms = now;
                        bat_details_upd = Some(crate::widgets::audio_power::query_battery_power_details());
                        None
                    } else {
                        None
                    };
                    let mut dev_flags_upd = None;
                    let br_upd = if cur_demand.brightness_enabled {
                        monitors.poll_brightness_changed()
                    } else {
                        None
                    };
                    let proc_upd = if now.saturating_sub(last_proc_poll_ms) >= slow_iv_ms {
                        last_proc_poll_ms = now;
                        if cur_demand.widgets_dev_active {
                            dev_flags_upd = Some(crate::widgets::process_monitor::scan_dev_tool_flags());
                        }
                        let (changed, just_finished) =
                            proc_mon.poll(cur_demand.proc_mon_enabled, now);
                        if changed || just_finished.is_some() {
                            Some(TelemetryProcessUpdate {
                                active: proc_mon.active,
                                finished_banner: proc_mon.finished_banner,
                                just_finished,
                            })
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let spike_upd = if !cur_demand.spike_alert_enabled {
                        spike_mon.update(false, now, 0.0, 0.0);
                        prev_spike_cpu = None;
                        None
                    } else if now.saturating_sub(last_spike_poll_ms) >= slow_iv_ms.max(1000) {
                        last_spike_poll_ms = now;
                        let cur_cpu = read_system_cpu_times();
                        let cpu_pct = match (prev_spike_cpu, cur_cpu) {
                            (Some(p), Some(c)) => compute_system_cpu_pct(p, c),
                            _ => 0.0,
                        };
                        if cur_cpu.is_some() {
                            prev_spike_cpu = cur_cpu;
                        }
                        let (_, _, ram_pct) = read_system_ram_gb_and_pct();
                        spike_mon.update(true, now, cpu_pct, ram_pct).map(|kind| {
                            let val = match kind {
                                ResourceSpikeKind::Cpu => cpu_pct.round().clamp(0.0, 100.0) as u8,
                                ResourceSpikeKind::Ram => ram_pct.round().clamp(0.0, 100.0) as u8,
                            };
                            let top_process = find_top_resource_culprit(kind);
                            ResourceSpikeAlert {
                                kind,
                                value_pct: val,
                                top_process,
                            }
                        })
                    } else {
                        None
                    };

                    let top_procs_upd = if cur_demand.vitals_top_procs_active {
                        if last_top_procs_poll_ms == 0
                            || now.saturating_sub(last_top_procs_poll_ms) >= (slow_iv_ms * 2).max(1800)
                        {
                            last_top_procs_poll_ms = now;
                            Some(top_proc_sampler.sample(cur_demand.vitals_proc_sort, now))
                        } else {
                            None
                        }
                    } else {
                        last_top_procs_poll_ms = 0;
                        top_proc_sampler.prev_times_by_pid.clear();
                        top_proc_sampler.prev_sample_ms = 0;
                        None
                    };
                    if priv_upd.is_some()
                        || vitals_upd.is_some()
                        || top_procs_upd.is_some()
                        || stats_upd.is_some()
                        || bt_bat_upd.is_some()
                        || power_plan_upd.is_some()
                        || bat_details_upd.is_some()
                        || dev_flags_upd.is_some()
                        || br_upd.is_some()
                        || proc_upd.is_some()
                        || spike_upd.is_some()
                    {
                        if let Ok(mut snap) = s_bg.write() {
                            if let Some(p) = priv_upd {
                                snap.privacy = Some(p);
                            }
                            if let Some(v) = vitals_upd {
                                snap.vitals = Some(v);
                            }
                            if let Some(tp) = top_procs_upd {
                                snap.top_processes = Some(tp);
                            }
                            if let Some(s) = stats_upd {
                                snap.stats = Some(s);
                            }
                            if let Some(bt) = bt_bat_upd {
                                snap.bt_batteries = Some(bt);
                            }
                            if let Some(pp) = power_plan_upd {
                                snap.power_plan = Some(pp);
                            }
                            if let Some(bd) = bat_details_upd {
                                snap.battery_details = Some(bd);
                            }
                            if let Some(df) = dev_flags_upd {
                                snap.dev_flags = Some(df);
                            }
                            if let Some(b) = br_upd {
                                snap.brightness_changed = Some(b);
                            }
                            if let Some(pu) = proc_upd {
                                snap.process_update = Some(pu);
                            }
                            if let Some(sp) = spike_upd {
                                snap.resource_spike = Some(sp);
                            }
                        }
                        unsafe {
                            let target = HWND(hwnd_raw as *mut _);
                            let _ = PostMessageW(Some(target), notify_msg, WPARAM(0), LPARAM(0));
                        }
                    }
                }
                if com_ok {
                    unsafe { CoUninitialize(); }
                }
            })
            .ok();

        Self {
            demand,
            snapshot,
            stop,
            join,
        }
    }

    pub fn update_demand(&self, next: TelemetryDemand) {
        let (lock, cvar) = &*self.demand;
        if let Ok(mut guard) = lock.lock() {
            if *guard != next {
                *guard = next;
                cvar.notify_one();
            }
        }
    }

    pub fn take_snapshot(&self) -> TelemetrySnapshot {
        match self.snapshot.write() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(e) => std::mem::take(&mut *e.into_inner()),
        }
    }
}

impl Drop for TelemetryWorker {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        self.demand.1.notify_one();
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
