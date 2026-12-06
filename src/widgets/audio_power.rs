//! System Volume (CoreAudio IAudioEndpointVolume + real-time callback) and Battery monitoring.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use windows::core::{implement, GUID, HRESULT, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, PROPERTYKEY, RPC_E_CHANGED_MODE, S_OK, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
    IAudioMeterInformation,
};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, IAudioSessionControl2,
    IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE_ACTIVE, EDataFlow, ERole,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
    HPOWERNOTIFY, POWERBROADCAST_SETTING, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::GUID_BATTERY_PERCENTAGE_REMAINING;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, REGISTER_NOTIFICATION_FLAGS};

pub const WM_APP_VOLUME_CHANGED: u32 = 0x8000 + 6;

#[derive(Debug, Clone, Copy)]
pub struct VolumeState {
    pub level: f32,
    pub muted: bool,
}

impl Default for VolumeState {
    fn default() -> Self {
        Self {
            level: 0.5,
            muted: false,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct BatteryState {
    pub percent: u8,
    pub on_ac: bool,
    pub charging: bool,
    pub has_battery: bool,
}

impl Default for BatteryState {
    fn default() -> Self {
        Self {
            percent: 100,
            on_ac: true,
            charging: false,
            has_battery: false,
        }
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    hwnd_raw: usize,
    shared: Arc<Mutex<VolumeState>>,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        if !pnotify.is_null() {
            unsafe {
                let data = &*pnotify;
                if let Ok(mut g) = self.shared.lock() {
                    g.level = data.fMasterVolume.clamp(0.0, 1.0);
                    g.muted = data.bMuted.as_bool();
                }
            }
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.hwnd_raw as _)),
                    WM_APP_VOLUME_CHANGED,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        Ok(())
    }
}

struct EndpointHandles {
    endpoint: Option<IAudioEndpointVolume>,
    callback: Option<IAudioEndpointVolumeCallback>,
}

pub struct AudioEndpointMonitor {
    hwnd_raw: usize,
    handles: Mutex<EndpointHandles>,
    pub state: Arc<Mutex<VolumeState>>,
}

impl AudioEndpointMonitor {
    pub fn new(hwnd: HWND) -> Self {
        let state = Arc::new(Mutex::new(VolumeState::default()));
        let monitor = Self {
            hwnd_raw: hwnd.0 as usize,
            handles: Mutex::new(EndpointHandles {
                endpoint: None,
                callback: None,
            }),
            state,
        };
        monitor.attach(hwnd);
        monitor
    }

    pub fn attach(&self, hwnd: HWND) {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                    Ok(v) => v,
                    Err(e) => {
                        crate::logger::warn(&format!(
                            "[audio] CoCreateInstance(MMDeviceEnumerator) failed: {e}"
                        ));
                        return;
                    }
                };
            let device = match enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                Ok(v) => v,
                Err(e) => {
                    crate::logger::warn(&format!("[audio] GetDefaultAudioEndpoint failed: {e}"));
                    return;
                }
            };
            let ep: IAudioEndpointVolume = match device.Activate(CLSCTX_ALL, None) {
                Ok(v) => v,
                Err(e) => {
                    crate::logger::warn(&format!(
                        "[audio] Activate(IAudioEndpointVolume) failed: {e}"
                    ));
                    return;
                }
            };

            if let (Ok(lvl), Ok(muted)) = (ep.GetMasterVolumeLevelScalar(), ep.GetMute()) {
                if let Ok(mut g) = self.state.lock() {
                    g.level = lvl.clamp(0.0, 1.0);
                    g.muted = muted.as_bool();
                }
                crate::logger::info(&format!(
                    "[audio] attached endpoint volume ({:.0}%, muted={})",
                    lvl * 100.0,
                    muted.as_bool()
                ));
            }

            let cb: IAudioEndpointVolumeCallback = VolumeCallback {
                hwnd_raw: hwnd.0 as usize,
                shared: self.state.clone(),
            }
            .into();
            let cb_opt = match ep.RegisterControlChangeNotify(&cb) {
                Ok(()) => Some(cb),
                Err(e) => {
                    crate::logger::warn(&format!(
                        "[audio] RegisterControlChangeNotify failed: {e}"
                    ));
                    None
                }
            };
            if let Ok(mut h) = self.handles.lock() {
                h.endpoint = Some(ep);
                h.callback = cb_opt;
            }
        }
    }

    pub fn set_volume(&self, scalar: f32) {
        let clamped = scalar.clamp(0.0, 1.0);
        let try_apply = || -> Option<VolumeState> {
            let ep = self.handles.lock().ok()?.endpoint.clone()?;
            unsafe {
                ep.SetMasterVolumeLevelScalar(clamped, std::ptr::null::<GUID>())
                    .ok()?;
                let lvl = ep.GetMasterVolumeLevelScalar().ok().unwrap_or(clamped);
                let muted = ep.GetMute().ok().map(|b| b.as_bool()).unwrap_or(false);
                Some(VolumeState {
                    level: lvl.clamp(0.0, 1.0),
                    muted,
                })
            }
        };

        let applied = try_apply().or_else(|| {
            if self.hwnd_raw != 0 {
                self.attach(HWND(self.hwnd_raw as _));
                try_apply()
            } else {
                None
            }
        });

        if let Some(st) = applied {
            if let Ok(mut g) = self.state.lock() {
                *g = st;
            }
        }
    }

    pub fn toggle_mute(&self) {
        let try_toggle = || -> Option<VolumeState> {
            let ep = self.handles.lock().ok()?.endpoint.clone()?;
            unsafe {
                let muted = ep.GetMute().ok()?.as_bool();
                ep.SetMute(!muted, std::ptr::null::<GUID>()).ok()?;
                let lvl = ep.GetMasterVolumeLevelScalar().ok().unwrap_or(0.5);
                let next_muted = ep.GetMute().ok().map(|b| b.as_bool()).unwrap_or(!muted);
                Some(VolumeState {
                    level: lvl.clamp(0.0, 1.0),
                    muted: next_muted,
                })
            }
        };

        let applied = try_toggle().or_else(|| {
            if self.hwnd_raw != 0 {
                self.attach(HWND(self.hwnd_raw as _));
                try_toggle()
            } else {
                None
            }
        });

        if let Some(st) = applied {
            if let Ok(mut g) = self.state.lock() {
                *g = st;
            }
        }
    }

    #[allow(dead_code)]
    pub fn refresh_from_endpoint(&self) -> VolumeState {
        let ok = if let Some(ep) = self.handles.lock().ok().and_then(|h| h.endpoint.clone()) {
            unsafe {
                if let (Ok(lvl), Ok(muted)) = (ep.GetMasterVolumeLevelScalar(), ep.GetMute()) {
                    if let Ok(mut g) = self.state.lock() {
                        g.level = lvl.clamp(0.0, 1.0);
                        g.muted = muted.as_bool();
                    }
                    true
                } else {
                    false
                }
            }
        } else {
            false
        };
        if !ok && self.hwnd_raw != 0 {
            self.attach(HWND(self.hwnd_raw as _));
        }
        self.current()
    }

    pub fn current(&self) -> VolumeState {
        self.state.lock().map(|g| *g).unwrap_or_default()
    }
}

impl Drop for AudioEndpointMonitor {
    fn drop(&mut self) {
        if let Ok(mut h) = self.handles.lock() {
            if let (Some(ep), Some(cb)) = (h.endpoint.take(), h.callback.take()) {
                unsafe {
                    let _ = ep.UnregisterControlChangeNotify(&cb);
                }
            }
        }
    }
}

pub struct PowerMonitor {
    notify_handle: Option<HPOWERNOTIFY>,
}

impl PowerMonitor {
    pub fn register(hwnd: HWND) -> Self {
        let handle = unsafe {
            RegisterPowerSettingNotification(
                windows::Win32::Foundation::HANDLE(hwnd.0),
                &GUID_BATTERY_PERCENTAGE_REMAINING,
                REGISTER_NOTIFICATION_FLAGS(0),
            )
            .ok()
        };
        Self {
            notify_handle: handle,
        }
    }
}

impl Drop for PowerMonitor {
    fn drop(&mut self) {
        if let Some(h) = self.notify_handle.take() {
            unsafe {
                let _ = UnregisterPowerSettingNotification(h);
            }
        }
    }
}

pub fn query_battery_state() -> BatteryState {
    let mut sps = SYSTEM_POWER_STATUS::default();
    let ok = unsafe { GetSystemPowerStatus(&mut sps).is_ok() };
    if !ok {
        return BatteryState::default();
    }
    let has_battery = sps.BatteryFlag != 128 && sps.BatteryFlag != 255;
    let percent = if sps.BatteryLifePercent <= 100 {
        sps.BatteryLifePercent
    } else {
        100
    };
    let on_ac = sps.ACLineStatus == 1;
    let charging = (sps.BatteryFlag & 8) != 0;
    BatteryState {
        percent,
        on_ac,
        charging,
        has_battery,
    }
}

pub fn extract_power_setting_percent(lparam: LPARAM) -> Option<u8> {
    if lparam.0 == 0 {
        return None;
    }
    unsafe {
        let pbs = &*(lparam.0 as *const POWERBROADCAST_SETTING);
        if pbs.PowerSetting == GUID_BATTERY_PERCENTAGE_REMAINING && pbs.DataLength >= 4 {
            let ptr = pbs.Data.as_ptr() as *const u32;
            Some((*ptr).min(100) as u8)
        } else {
            None
        }
    }
}

#[allow(dead_code)]
fn _hresult_unused(_: HRESULT) {}

fn with_default_endpoint_mt<T, F>(flow: EDataFlow, role: ERole, f: F) -> Result<T, String>
where
    F: FnOnce(&IAudioEndpointVolume) -> Result<T, String>,
{
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Err(format!("CoInitializeEx failed: {hr:?}"));
        }
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let _guard = ComGuard(should_uninit);

        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("MMDeviceEnumerator failed: {e}"))?;
        let device = enumerator
            .GetDefaultAudioEndpoint(flow, role)
            .map_err(|e| format!("GetDefaultAudioEndpoint failed: {e}"))?;
        let ep: IAudioEndpointVolume = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("Activate(IAudioEndpointVolume) failed: {e}"))?;
        f(&ep)
    }
}

/// Thread-safe direct Core Audio (`COINIT_MULTITHREADED`) volume/mute setter for remote HTTP handlers.
pub fn set_default_endpoint_volume_mt(
    level: Option<f32>,
    toggle_mute: bool,
) -> Result<VolumeState, String> {
    with_default_endpoint_mt(eRender, eMultimedia, |ep| unsafe {
        if toggle_mute {
            let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            ep.SetMute(!cur, std::ptr::null::<GUID>())
                .map_err(|e| format!("SetMute failed: {e}"))?;
        }
        if let Some(lvl) = level {
            ep.SetMasterVolumeLevelScalar(lvl.clamp(0.0, 1.0), std::ptr::null::<GUID>())
                .map_err(|e| format!("SetMasterVolumeLevelScalar failed: {e}"))?;
        }

        let final_lvl = ep
            .GetMasterVolumeLevelScalar()
            .map_err(|e| format!("GetMasterVolumeLevelScalar failed: {e}"))?;
        let final_mute = ep
            .GetMute()
            .map(|b| b.as_bool())
            .unwrap_or(false);

        Ok(VolumeState {
            level: final_lvl.clamp(0.0, 1.0),
            muted: final_mute,
        })
    })
}

/// Reads whether the default OS capture (microphone) endpoint is muted.
pub fn is_default_mic_muted() -> bool {
    with_default_endpoint_mt(eCapture, eConsole, |ep| unsafe {
        Ok(ep.GetMute().map(|b| b.as_bool()).unwrap_or(false))
    })
    .or_else(|_| {
        with_default_endpoint_mt(eCapture, eMultimedia, |ep| unsafe {
            Ok(ep.GetMute().map(|b| b.as_bool()).unwrap_or(false))
        })
    })
    .unwrap_or(false)
}

/// Toggles global mute state of the default OS microphone endpoint and returns the new muted state.
pub fn toggle_default_mic_mute() -> Result<bool, String> {
    let apply = |role: ERole| -> Result<bool, String> {
        with_default_endpoint_mt(eCapture, role, |ep| unsafe {
            let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            let next = !cur;
            ep.SetMute(next, std::ptr::null::<GUID>())
                .map_err(|e| format!("Mic SetMute failed: {e}"))?;
            Ok(next)
        })
    };
    apply(eConsole).or_else(|_| apply(eMultimedia))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppAudioSession {
    pub pid: u32,
    pub process_name: String,
    pub display_name: String,
    pub volume_pct: u32,
    pub muted: bool,
    #[serde(default)]
    pub peak_level: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioOutputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

fn friendly_process_display_name(exe_name: &str, pid: u32) -> String {
    let stem = exe_name
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .trim();
    if stem.is_empty() {
        return format!("App #{pid}");
    }
    match stem.to_ascii_lowercase().as_str() {
        "chrome" => "Chrome".into(),
        "msedge" => "Edge".into(),
        "firefox" => "Firefox".into(),
        "spotify" => "Spotify".into(),
        "discord" => "Discord".into(),
        "telegram" => "Telegram".into(),
        "whatsapp" => "WhatsApp".into(),
        "vlc" => "VLC".into(),
        "obs64" | "obs32" => "OBS Studio".into(),
        "code" => "VS Code".into(),
        "steamwebhelper" | "steam" => "Steam".into(),
        "zoom" => "Zoom".into(),
        "ms-teams" | "teams" => "Teams".into(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => format!("App #{pid}"),
            }
        }
    }
}

fn query_process_exe_name(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc_h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(proc_h);
        if !ok || len == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        std::path::Path::new(&full)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string()
    }
}

fn with_session_enumerator<T, F>(f: F) -> Result<T, String>
where
    F: FnOnce(&windows::Win32::Media::Audio::IAudioSessionEnumerator) -> Result<T, String>,
{
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Err(format!("CoInitializeEx failed: {hr:?}"));
        }
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let _guard = ComGuard(should_uninit);

        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("MMDeviceEnumerator failed: {e}"))?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia))
            .map_err(|e| format!("GetDefaultAudioEndpoint failed: {e}"))?;
        let mgr: IAudioSessionManager2 = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("Activate(IAudioSessionManager2) failed: {e}"))?;
        let ses_enum = mgr
            .GetSessionEnumerator()
            .map_err(|e| format!("GetSessionEnumerator failed: {e}"))?;
        f(&ses_enum)
    }
}

/// Enumerates active non-system Windows audio playback sessions via `IAudioSessionManager2`.
pub fn enumerate_app_audio_sessions() -> Vec<AppAudioSession> {
    with_session_enumerator(|ses_enum| unsafe {
        let count = ses_enum.GetCount().unwrap_or(0).max(0);
        let my_pid = std::process::id();
        let mut by_pid: BTreeMap<u32, AppAudioSession> = BTreeMap::new();
        for i in 0..count {
            let Ok(ctrl) = ses_enum.GetSession(i) else { continue };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
            if ctrl2.IsSystemSoundsSession() == S_OK {
                continue;
            }
            let pid = ctrl2.GetProcessId().unwrap_or(0);
            if pid == 0 || pid == my_pid {
                continue;
            }
            let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() else { continue };
            let vol = simple.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
            let muted = simple.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            let peak = ctrl
                .cast::<IAudioMeterInformation>()
                .and_then(|m| m.GetPeakValue())
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            let exe = query_process_exe_name(pid);
            let raw_disp = ctrl2
                .GetDisplayName()
                .ok()
                .and_then(|pw| {
                    let s = pw.to_string().ok();
                    CoTaskMemFree(Some(pw.0 as *const _));
                    s
                })
                .unwrap_or_default();
            let clean_disp = if !raw_disp.trim().is_empty() && !raw_disp.trim().starts_with('@') {
                raw_disp.trim().to_string()
            } else {
                friendly_process_display_name(&exe, pid)
            };
            by_pid
                .entry(pid)
                .and_modify(|existing| {
                    if peak > existing.peak_level {
                        existing.peak_level = peak;
                    }
                })
                .or_insert_with(|| AppAudioSession {
                    pid,
                    process_name: if exe.is_empty() { clean_disp.clone() } else { exe },
                    display_name: clean_disp,
                    volume_pct: (vol * 100.0).round() as u32,
                    muted,
                    peak_level: peak,
                });
        }
        let mut out: Vec<AppAudioSession> = by_pid.into_values().collect();
        out.sort_by(|a, b| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()));
        Ok(out)
    })
    .unwrap_or_default()
}

/// Adjusts master volume (`0..=100`) and/or mute state for all WASAPI playback sessions belonging to `pid`.
pub fn set_app_audio_volume(
    pid: u32,
    volume_pct: Option<u32>,
    muted: Option<bool>,
) -> Result<(u32, bool), String> {
    with_session_enumerator(|ses_enum| unsafe {
        let count = ses_enum.GetCount().unwrap_or(0).max(0);
        let mut found = false;
        let mut final_vol = volume_pct.unwrap_or(100).min(100);
        let mut final_mute = muted.unwrap_or(false);
        for i in 0..count {
            let Ok(ctrl) = ses_enum.GetSession(i) else { continue };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
            if ctrl2.GetProcessId().unwrap_or(0) != pid {
                continue;
            }
            let Ok(simple) = ctrl.cast::<ISimpleAudioVolume>() else { continue };
            if let Some(pct) = volume_pct {
                let clamped = pct.min(100);
                let _ = simple.SetMasterVolume(clamped as f32 / 100.0, std::ptr::null::<GUID>());
                final_vol = clamped;
            } else {
                final_vol = (simple.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0) * 100.0).round() as u32;
            }
            if let Some(m) = muted {
                let _ = simple.SetMute(m, std::ptr::null::<GUID>());
                final_mute = m;
            } else {
                final_mute = simple.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            }
            found = true;
        }
        if found {
            Ok((final_vol, final_mute))
        } else {
            Err(format!("No active audio session for PID {pid}"))
        }
    })
}

const PKEY_DEVICE_FRIENDLY_NAME_KEY: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: windows::core::IUnknown {
    fn get_mix_format(&self, dev_id: PCWSTR, fmt: *mut *mut std::ffi::c_void) -> HRESULT;
    fn get_device_format(&self, dev_id: PCWSTR, default_flag: i32, fmt: *mut *mut std::ffi::c_void) -> HRESULT;
    fn reset_device_format(&self, dev_id: PCWSTR) -> HRESULT;
    fn set_device_format(&self, dev_id: PCWSTR, fmt1: *mut std::ffi::c_void, fmt2: *mut std::ffi::c_void) -> HRESULT;
    fn get_processing_period(&self, dev_id: PCWSTR, default_flag: i32, p1: *mut i64, p2: *mut i64) -> HRESULT;
    fn set_processing_period(&self, dev_id: PCWSTR, p: *mut i64) -> HRESULT;
    fn get_share_mode(&self, dev_id: PCWSTR, mode: *mut std::ffi::c_void) -> HRESULT;
    fn set_share_mode(&self, dev_id: PCWSTR, mode: *mut std::ffi::c_void) -> HRESULT;
    fn get_property_value(&self, dev_id: PCWSTR, b_fx_store: i32, key: *const std::ffi::c_void, pv: *mut std::ffi::c_void) -> HRESULT;
    fn set_property_value(&self, dev_id: PCWSTR, b_fx_store: i32, key: *const std::ffi::c_void, pv: *mut std::ffi::c_void) -> HRESULT;
    fn set_default_endpoint(&self, dev_id: PCWSTR, role: ERole) -> HRESULT;
    fn set_endpoint_visibility(&self, dev_id: PCWSTR, visible: i32) -> HRESULT;
}

/// Enumerates all active Windows audio playback endpoints with friendly names and default status.
pub fn enumerate_audio_outputs() -> Vec<AudioOutputDevice> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Vec::new();
        }
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let _guard = ComGuard(should_uninit);

        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return Vec::new();
        };

        let default_id = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia))
            .ok()
            .and_then(|dev| {
                let pw = dev.GetId().ok()?;
                let s = pw.to_string().ok();
                CoTaskMemFree(Some(pw.0 as *const _));
                s
            })
            .unwrap_or_default();

        let Ok(coll) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return Vec::new();
        };
        let count = coll.GetCount().unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..count {
            let Ok(dev) = coll.Item(i) else { continue };
            let Ok(pw) = dev.GetId() else { continue };
            let id = pw.to_string().unwrap_or_default();
            CoTaskMemFree(Some(pw.0 as *const _));
            if id.is_empty() {
                continue;
            }
            let mut friendly = String::new();
            if let Ok(store) = dev.OpenPropertyStore(STGM_READ) {
                if let Ok(mut pv) = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME_KEY) {
                    if let Ok(pws) = PropVariantToStringAlloc(&pv) {
                        if let Ok(s) = pws.to_string() {
                            friendly = s.trim().to_string();
                        }
                        CoTaskMemFree(Some(pws.0 as *const _));
                    }
                    let _ = PropVariantClear(&mut pv);
                }
            }
            if friendly.is_empty() {
                friendly = format!("Output Device #{}", i + 1);
            }
            let is_default = !default_id.is_empty() && id == default_id;
            out.push(AudioOutputDevice {
                id,
                name: friendly,
                is_default,
            });
        }
        out.sort_by(|a, b| {
            b.is_default
                .cmp(&a.is_default)
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });
        out
    }
}

/// Switches the default Windows audio output endpoint across Console, Multimedia, and Communications roles.
pub fn set_default_audio_output(device_id: &str) -> Result<(), String> {
    let trimmed = device_id.trim();
    if trimmed.is_empty() {
        return Err("Empty audio output id".into());
    }
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Err(format!("CoInitializeEx failed: {hr:?}"));
        }
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let _guard = ComGuard(should_uninit);

        let policy: IPolicyConfig =
            CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
                .map_err(|e| format!("IPolicyConfig failed: {e}"))?;
        let wide: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
        let pcw = PCWSTR(wide.as_ptr());
        policy
            .set_default_endpoint(pcw, eConsole)
            .ok()
            .map_err(|e| format!("SetDefaultEndpoint(eConsole) failed: {e}"))?;
        let _ = policy.set_default_endpoint(pcw, eMultimedia);
        let _ = policy.set_default_endpoint(pcw, eCommunications);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reapply_current_default_audio_output_succeeds() {
        let outputs = enumerate_audio_outputs();
        if let Some(def) = outputs.iter().find(|d| d.is_default) {
            set_default_audio_output(&def.id)
                .expect("IPolicyConfig::SetDefaultEndpoint should succeed on current default device");
        }
    }
}
