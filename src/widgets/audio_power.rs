//! System Volume (CoreAudio IAudioEndpointVolume + real-time callback) and Battery monitoring.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use windows::core::{implement, GUID, HRESULT, HSTRING, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, HLOCAL, HWND, LPARAM, LocalFree, PROPERTYKEY, RPC_E_CHANGED_MODE, S_OK, WPARAM,
};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
    IAudioMeterInformation,
};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateActive,
    AudioSessionStateExpired, AudioSessionStateInactive, IAudioCaptureClient, IAudioClient,
    IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIO_VOLUME_NOTIFICATION_DATA,
    DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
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
    GetSystemPowerStatus, PowerGetActiveScheme, PowerSetActiveScheme,
    RegisterPowerSettingNotification, UnregisterPowerSettingNotification, HPOWERNOTIFY,
    POWERBROADCAST_SETTING, SYSTEM_POWER_STATUS,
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
            let device = match enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .or_else(|_| enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia))
            {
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
        match set_default_endpoint_volume_mt(Some(clamped), false) {
            Ok(st) => {
                if let Ok(mut g) = self.state.lock() {
                    *g = st;
                }
                return;
            }
            Err(e) => {
                crate::logger::warn(&format!("[audio] set_default_endpoint_volume_mt({clamped:.2}) failed: {e}"));
            }
        }
        if let Some(ep) = self.handles.lock().ok().and_then(|h| h.endpoint.clone()) {
            unsafe {
                if let Err(e) = ep.SetMasterVolumeLevelScalar(clamped, std::ptr::null::<GUID>()) {
                    crate::logger::warn(&format!("[audio] cached SetMasterVolumeLevelScalar failed: {e}"));
                } else {
                    let lvl = ep.GetMasterVolumeLevelScalar().ok().unwrap_or(clamped);
                    let muted = ep.GetMute().ok().map(|b| b.as_bool()).unwrap_or(false);
                    if let Ok(mut g) = self.state.lock() {
                        *g = VolumeState { level: lvl.clamp(0.0, 1.0), muted };
                    }
                }
            }
        }
    }

    pub fn toggle_mute(&self) {
        match set_default_endpoint_volume_mt(None, true) {
            Ok(st) => {
                if let Ok(mut g) = self.state.lock() {
                    *g = st;
                }
                return;
            }
            Err(e) => {
                crate::logger::warn(&format!("[audio] toggle_mute failed: {e}"));
            }
        }
        if let Some(ep) = self.handles.lock().ok().and_then(|h| h.endpoint.clone()) {
            unsafe {
                if let Ok(m) = ep.GetMute() {
                    let cur = m.as_bool();
                    let _ = ep.SetMute(!cur, std::ptr::null::<GUID>());
                    let lvl = ep.GetMasterVolumeLevelScalar().ok().unwrap_or(0.5);
                    if let Ok(mut g) = self.state.lock() {
                        *g = VolumeState { level: lvl.clamp(0.0, 1.0), muted: !cur };
                    }
                }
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

const GUID_CONSOLE_DISPLAY_STATE_VAL: windows::core::GUID =
    windows::core::GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);

pub struct PowerMonitor {
    notify_handle: Option<HPOWERNOTIFY>,
    notify_display_handle: Option<HPOWERNOTIFY>,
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
        let display_handle = unsafe {
            RegisterPowerSettingNotification(
                windows::Win32::Foundation::HANDLE(hwnd.0),
                &GUID_CONSOLE_DISPLAY_STATE_VAL,
                REGISTER_NOTIFICATION_FLAGS(0),
            )
            .ok()
        };
        Self {
            notify_handle: handle,
            notify_display_handle: display_handle,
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
        if let Some(h) = self.notify_display_handle.take() {
            unsafe {
                let _ = UnregisterPowerSettingNotification(h);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BatteryPowerDetails {
    pub power_watts: Option<f32>,
    pub is_charging_rate: bool,
    pub remaining_secs: Option<u32>,
}

#[must_use]
pub fn format_battery_remaining(secs: u32) -> String {
    let mins = (secs + 30) / 60;
    if mins >= 60 {
        format!("{}h {}m", mins / 60, mins % 60)
    } else {
        format!("{}m", mins.max(1))
    }
}

#[must_use]
pub fn format_battery_watts(details: &BatteryPowerDetails) -> Option<String> {
    let w = details.power_watts?;
    if !w.is_finite() || w <= 0.05 {
        return None;
    }
    let sign = if details.is_charging_rate { "+" } else { "-" };
    Some(format!("{sign}{w:.1}W"))
}

pub fn query_battery_power_details() -> BatteryPowerDetails {
    let mut details = BatteryPowerDetails::default();
    let mut sps = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut sps).is_ok() } {
        let has_bat = sps.BatteryFlag != 128 && sps.BatteryFlag != 255;
        if !has_bat {
            return details;
        }
        if sps.BatteryLifeTime != u32::MAX && sps.BatteryLifeTime > 0 && sps.BatteryLifeTime < 86_400 * 7 {
            details.remaining_secs = Some(sps.BatteryLifeTime);
        }
    }

    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
        SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
        SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct BatteryWaitStatus {
        battery_tag: u32,
        timeout: u32,
        power_state: u32,
        low_capacity: u32,
        high_capacity: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct BatteryStatusIoctl {
        power_state: u32,
        capacity: u32,
        voltage: u32,
        rate: i32,
    }

    const GUID_DEVCLASS_BATTERY: GUID = GUID::from_u128(0x72631e54_78a4_11d0_bcf7_00aa00b7b32a);
    const IOCTL_BATTERY_QUERY_TAG: u32 = 0x0029_4040;
    const IOCTL_BATTERY_QUERY_STATUS: u32 = 0x0029_404C;
    const BATTERY_CHARGING_FLAG: u32 = 0x0000_0004;
    const BATTERY_UNKNOWN_RATE: i32 = 0x8000_0000u32 as i32;

    let Ok(dev_info) = (unsafe {
        SetupDiGetClassDevsW(
            Some(&GUID_DEVCLASS_BATTERY),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }) else {
        return details;
    };

    let mut total_mw: i64 = 0;
    let mut any_rate = false;
    let mut any_charging = false;

    let mut idx = 0u32;
    loop {
        let mut did = SP_DEVICE_INTERFACE_DATA {
            cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInterfaces(dev_info, None, &GUID_DEVCLASS_BATTERY, idx, &mut did) }.is_err() {
            break;
        }
        idx += 1;

        let mut req_bytes = 0u32;
        unsafe {
            let _ = SetupDiGetDeviceInterfaceDetailW(dev_info, &did, None, 0, Some(&mut req_bytes), None);
        }
        if req_bytes < std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 || req_bytes > 4096 {
            continue;
        }
        let mut buf = vec![0u8; req_bytes as usize];
        let detail_ptr = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        unsafe {
            (*detail_ptr).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        }
        if unsafe {
            SetupDiGetDeviceInterfaceDetailW(dev_info, &did, Some(detail_ptr), req_bytes, None, None)
        }
        .is_err()
        {
            continue;
        }
        let offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        if buf.len() <= offset + 2 {
            continue;
        }
        let path_w = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr().add(offset) as *const u16,
                (buf.len() - offset) / 2,
            )
        };
        let Ok(h_bat) = (unsafe {
            CreateFileW(
                PCWSTR(path_w.as_ptr()),
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }) else {
            continue;
        };

        let wait_timeout: u32 = 0;
        let mut bat_tag: u32 = 0;
        let mut bytes_ret: u32 = 0;
        let got_tag = unsafe {
            DeviceIoControl(
                h_bat,
                IOCTL_BATTERY_QUERY_TAG,
                Some(&wait_timeout as *const _ as *const _),
                4,
                Some(&mut bat_tag as *mut _ as *mut _),
                4,
                Some(&mut bytes_ret),
                None,
            )
            .is_ok()
        };
        if got_tag && bat_tag != 0 {
            let bws = BatteryWaitStatus {
                battery_tag: bat_tag,
                timeout: 0,
                power_state: 0,
                low_capacity: 0,
                high_capacity: 0,
            };
            let mut bst = BatteryStatusIoctl::default();
            let got_st = unsafe {
                DeviceIoControl(
                    h_bat,
                    IOCTL_BATTERY_QUERY_STATUS,
                    Some(&bws as *const _ as *const _),
                    std::mem::size_of::<BatteryWaitStatus>() as u32,
                    Some(&mut bst as *mut _ as *mut _),
                    std::mem::size_of::<BatteryStatusIoctl>() as u32,
                    Some(&mut bytes_ret),
                    None,
                )
                .is_ok()
            };
            if got_st && bst.rate != BATTERY_UNKNOWN_RATE && bst.rate != 0 {
                any_rate = true;
                total_mw += bst.rate.abs() as i64;
                if (bst.power_state & BATTERY_CHARGING_FLAG) != 0 || bst.rate > 0 {
                    any_charging = true;
                }
            }
        }
        unsafe {
            let _ = CloseHandle(h_bat);
        }
    }

    unsafe {
        let _ = SetupDiDestroyDeviceInfoList(dev_info);
    }

    if any_rate && total_mw > 0 {
        details.power_watts = Some(total_mw as f32 / 1000.0);
        details.is_charging_rate = any_charging;
    }
    details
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

/// Extracts console display state from `WM_POWERBROADCAST` (`PBT_POWERSETTINGCHANGE`):
/// `0 = Display Off`, `1 = Display On`, `2 = Display Dimmed`.
pub fn extract_display_state(lparam: LPARAM) -> Option<u32> {
    if lparam.0 == 0 {
        return None;
    }
    unsafe {
        let pbs = &*(lparam.0 as *const POWERBROADCAST_SETTING);
        if pbs.PowerSetting == GUID_CONSOLE_DISPLAY_STATE_VAL && pbs.DataLength >= 4 {
            let ptr = pbs.Data.as_ptr() as *const u32;
            Some(*ptr)
        } else {
            None
        }
    }
}

/// Active Windows Power Plan profile mapped to standard Win32 scheme GUIDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowsPowerPlan {
    PowerSaver,
    #[default]
    Balanced,
    HighPerformance,
    Custom,
}

impl WindowsPowerPlan {
    pub const SELECTABLE: [Self; 3] = [Self::PowerSaver, Self::Balanced, Self::HighPerformance];

    pub fn label(self) -> &'static str {
        match self {
            Self::PowerSaver => "Power Saver",
            Self::Balanced => "Balanced",
            Self::HighPerformance => "High Perf",
            Self::Custom => "Custom",
        }
    }

    pub fn guid(self) -> Option<GUID> {
        match self {
            Self::PowerSaver => Some(GUID::from_u128(0xa1841308_3541_4fab_bc81_f71556f20b4a)),
            Self::Balanced => Some(GUID::from_u128(0x381b4222_f694_41f0_9685_ff5bb260df2e)),
            Self::HighPerformance => Some(GUID::from_u128(0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c)),
            Self::Custom => None,
        }
    }

    pub fn from_guid(guid: GUID) -> Self {
        if guid == GUID::from_u128(0xa1841308_3541_4fab_bc81_f71556f20b4a) {
            Self::PowerSaver
        } else if guid == GUID::from_u128(0x381b4222_f694_41f0_9685_ff5bb260df2e) {
            Self::Balanced
        } else if guid == GUID::from_u128(0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c) {
            Self::HighPerformance
        } else {
            Self::Custom
        }
    }
}

/// Queries the currently active Windows power scheme GUID via `PowerGetActiveScheme`.
pub fn query_active_power_plan() -> WindowsPowerPlan {
    unsafe {
        let mut scheme_ptr: *mut GUID = std::ptr::null_mut();
        let err = PowerGetActiveScheme(None, &mut scheme_ptr);
        if err.is_ok() && !scheme_ptr.is_null() {
            let guid = *scheme_ptr;
            let _ = LocalFree(Some(HLOCAL(scheme_ptr as *mut _)));
            WindowsPowerPlan::from_guid(guid)
        } else {
            WindowsPowerPlan::Balanced
        }
    }
}

/// Switches the active Windows power scheme via `PowerSetActiveScheme`.
pub fn set_active_power_plan(plan: WindowsPowerPlan) -> Result<(), String> {
    let Some(guid) = plan.guid() else {
        return Err("Custom power plan cannot be set directly".into());
    };
    unsafe {
        let err = PowerSetActiveScheme(None, Some(&guid));
        if err.is_ok() {
            Ok(())
        } else {
            Err(format!("PowerSetActiveScheme failed: {err:?}"))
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

/// Queries the active Windows default render endpoint (`eConsole`, falling back to `eMultimedia`).
pub fn query_default_endpoint_volume_mt() -> Result<VolumeState, String> {
    with_default_endpoint_mt(eRender, eConsole, |ep| unsafe {
        let lvl = ep
            .GetMasterVolumeLevelScalar()
            .map_err(|e| format!("GetMasterVolumeLevelScalar failed: {e}"))?;
        let muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        Ok(VolumeState {
            level: lvl.clamp(0.0, 1.0),
            muted,
        })
    })
    .or_else(|_| {
        with_default_endpoint_mt(eRender, eMultimedia, |ep| unsafe {
            let lvl = ep
                .GetMasterVolumeLevelScalar()
                .map_err(|e| format!("GetMasterVolumeLevelScalar failed: {e}"))?;
            let muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            Ok(VolumeState {
                level: lvl.clamp(0.0, 1.0),
                muted,
            })
        })
    })
}

/// Thread-safe direct Core Audio (`COINIT_MULTITHREADED` / existing STA) volume/mute setter.
/// Updates both `eConsole` (system master slider) and `eMultimedia` endpoints cleanly.
pub fn set_default_endpoint_volume_mt(
    level: Option<f32>,
    toggle_mute: bool,
) -> Result<VolumeState, String> {
    let apply_role = |role: ERole| -> Result<VolumeState, String> {
        with_default_endpoint_mt(eRender, role, |ep| unsafe {
            let cur_mute = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            if toggle_mute {
                ep.SetMute(!cur_mute, std::ptr::null::<GUID>())
                    .map_err(|e| format!("SetMute failed: {e}"))?;
            } else if let Some(lvl) = level {
                if cur_mute && lvl > 0.001 {
                    let _ = ep.SetMute(false, std::ptr::null::<GUID>());
                }
            }
            if let Some(lvl) = level {
                ep.SetMasterVolumeLevelScalar(lvl.clamp(0.0, 1.0), std::ptr::null::<GUID>())
                    .map_err(|e| format!("SetMasterVolumeLevelScalar failed: {e}"))?;
            }

            let final_lvl = ep
                .GetMasterVolumeLevelScalar()
                .map_err(|e| format!("GetMasterVolumeLevelScalar failed: {e}"))?;
            let final_mute = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);

            Ok(VolumeState {
                level: final_lvl.clamp(0.0, 1.0),
                muted: final_mute,
            })
        })
    };

    let console_res = apply_role(eConsole);
    let multi_res = apply_role(eMultimedia);
    console_res.or(multi_res)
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

fn friendly_process_display_name(exe_name: &str, _pid: u32) -> String {
    let stem = exe_name
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .trim();
    if stem.is_empty() {
        return String::new();
    }
    match stem.to_ascii_lowercase().as_str() {
        "chrome" => "Chrome".into(),
        "msedge" => "Edge".into(),
        "firefox" => "Firefox".into(),
        "brave" => "Brave".into(),
        "opera" | "opera_gx" => "Opera".into(),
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
                None => String::new(),
            }
        }
    }
}

fn is_ignored_background_audio_exe(exe_name: &str, is_active: bool, peak: f32) -> bool {
    let stem = exe_name
        .trim()
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .to_ascii_lowercase();
    if stem.is_empty() {
        return false;
    }
    if matches!(
        stem.as_str(),
        "svchost"
            | "system"
            | "idle"
            | "audiodg"
            | "dwm"
            | "csrss"
            | "services"
            | "lsass"
            | "wininit"
            | "fontdrvhost"
            | "wudfhost"
            | "sihost"
            | "taskhostw"
            | "ctfmon"
            | "conhost"
            | "dllhost"
            | "runtimebroker"
            | "backgroundtaskhost"
            | "searchhost"
            | "shellexperiencehost"
            | "startmenuexperiencehost"
            | "smartscreen"
            | "crashpad_handler"
            | "msedgewebview2"
            | "webview2"
    ) {
        return true;
    }
    if stem == "explorer" && (!is_active || peak <= 0.001) {
        return true;
    }
    false
}

pub(crate) fn should_filter_audio_session(
    exe_name: &str,
    raw_display_name: &str,
    is_active: bool,
    is_expired: bool,
    peak: f32,
) -> bool {
    if is_expired {
        return true;
    }
    if !is_active && peak <= 0.001 {
        return true;
    }
    if is_ignored_background_audio_exe(exe_name, is_active, peak) {
        return true;
    }
    let clean_raw = raw_display_name.trim();
    let has_valid_raw = !clean_raw.is_empty() && !clean_raw.starts_with('@');
    if exe_name.trim().is_empty() && !has_valid_raw {
        return true;
    }
    false
}

pub(crate) fn deduplicate_app_audio_sessions(sessions: Vec<AppAudioSession>) -> Vec<AppAudioSession> {
    let mut by_name: BTreeMap<String, AppAudioSession> = BTreeMap::new();
    for ses in sessions {
        let key = ses.display_name.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        by_name
            .entry(key)
            .and_modify(|existing| {
                let replace_primary = ses.peak_level > existing.peak_level + 0.001;
                if replace_primary {
                    let max_peak = existing.peak_level.max(ses.peak_level);
                    let any_unmuted = !existing.muted || !ses.muted;
                    *existing = ses.clone();
                    existing.peak_level = max_peak;
                    existing.muted = !any_unmuted;
                } else {
                    existing.peak_level = existing.peak_level.max(ses.peak_level);
                    if !ses.muted {
                        existing.muted = false;
                    }
                }
            })
            .or_insert(ses);
    }
    let mut out: Vec<AppAudioSession> = by_name.into_values().collect();
    out.sort_by(|a, b| a.display_name.to_ascii_lowercase().cmp(&b.display_name.to_ascii_lowercase()));
    out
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
            let state = ctrl.GetState().unwrap_or(AudioSessionStateInactive);
            let is_active = state == AudioSessionStateActive;
            let is_expired = state == AudioSessionStateExpired;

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
            if should_filter_audio_session(&exe, &raw_disp, is_active, is_expired, peak) {
                continue;
            }
            let clean_disp = if !raw_disp.trim().is_empty() && !raw_disp.trim().starts_with('@') {
                raw_disp.trim().to_string()
            } else {
                friendly_process_display_name(&exe, pid)
            };
            if clean_disp.trim().is_empty() {
                continue;
            }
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
        Ok(deduplicate_app_audio_sessions(by_pid.into_values().collect()))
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

/// Enumerates all active Windows audio endpoints for `flow` (`eRender` or `eCapture`).
fn enumerate_audio_endpoints_by_flow(flow: EDataFlow, fallback_prefix: &str) -> Vec<AudioOutputDevice> {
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
            .GetDefaultAudioEndpoint(flow, eConsole)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(flow, eMultimedia))
            .ok()
            .and_then(|dev| {
                let pw = dev.GetId().ok()?;
                let s = pw.to_string().ok();
                CoTaskMemFree(Some(pw.0 as *const _));
                s
            })
            .unwrap_or_default();

        let Ok(coll) = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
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
                friendly = format!("{fallback_prefix} #{}", i + 1);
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

/// Enumerates all active Windows audio playback endpoints with friendly names and default status.
pub fn enumerate_audio_outputs() -> Vec<AudioOutputDevice> {
    enumerate_audio_endpoints_by_flow(eRender, "Output Device")
}

/// Enumerates all active Windows audio capture (microphone) endpoints with friendly names.
pub fn enumerate_audio_inputs() -> Vec<AudioOutputDevice> {
    enumerate_audio_endpoints_by_flow(eCapture, "Microphone")
}

/// Cycles `current` through `[None (Default / Follow Windows), dev0, dev1, ...]`.
pub fn cycle_audio_device_id(current: Option<&str>, devices: &[AudioOutputDevice]) -> Option<String> {
    if devices.is_empty() {
        return None;
    }
    match current.map(str::trim).filter(|s| !s.is_empty()) {
        None => Some(devices[0].id.clone()),
        Some(cur) => match devices.iter().position(|d| d.id == cur) {
            Some(idx) if idx + 1 < devices.len() => Some(devices[idx + 1].id.clone()),
            _ => None,
        },
    }
}

/// Returns a human-readable label for a configured device ID (`"Default (Follow Windows)"` when `None`).
pub fn audio_device_label(current: Option<&str>, devices: &[AudioOutputDevice]) -> String {
    let Some(cur) = current.map(str::trim).filter(|s| !s.is_empty()) else {
        return "Default (Follow Windows)".to_string();
    };
    devices
        .iter()
        .find(|d| d.id == cur)
        .map(|d| d.name.clone())
        .unwrap_or_else(|| "Custom Device".to_string())
}

static CONFIGURED_LOOPBACK_DEVICE_ID: Mutex<Option<String>> = Mutex::new(None);

pub fn set_configured_loopback_device_id(id: Option<String>) {
    if let Ok(mut g) = CONFIGURED_LOOPBACK_DEVICE_ID.lock() {
        *g = id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    }
}

pub fn configured_loopback_device_id() -> Option<String> {
    CONFIGURED_LOOPBACK_DEVICE_ID.lock().ok().and_then(|g| g.clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WasapiFormatSpec {
    pub channels: usize,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub is_float: bool,
}

#[inline]
pub fn is_wasapi_unsupported_format_hresult(code: i32) -> bool {
    const AUDCLNT_E_UNSUPPORTED_FORMAT: i32 = 0x8889_0008_u32 as i32;
    code == AUDCLNT_E_UNSUPPORTED_FORMAT
}
#[inline]
pub fn is_wasapi_device_lost_hresult(code: i32) -> bool {
    const AUDCLNT_E_NOT_INITIALIZED: i32 = 0x8889_0001_u32 as i32;
    const AUDCLNT_E_DEVICE_INVALIDATED: i32 = 0x8889_0004_u32 as i32;
    const AUDCLNT_E_ENDPOINT_CREATE_FAILED: i32 = 0x8889_000F_u32 as i32;
    const AUDCLNT_E_SERVICE_NOT_RUNNING: i32 = 0x8889_0010_u32 as i32;
    matches!(
        code,
        AUDCLNT_E_NOT_INITIALIZED
            | AUDCLNT_E_DEVICE_INVALIDATED
            | AUDCLNT_E_ENDPOINT_CREATE_FAILED
            | AUDCLNT_E_SERVICE_NOT_RUNNING
    )
}

/// Decodes a single scalar sample from a WASAPI packet byte buffer.
/// Supports IEEE Float32/64, PCM16, packed 24-bit PCM (`bits == 24`, common on USB/Bluetooth headphones),
/// 32-bit integer PCM, and unsigned 8-bit PCM.
#[inline]
pub fn decode_wasapi_sample(bytes: &[u8], offset: usize, bits: u16, is_float: bool) -> f32 {
    if is_float && bits == 32 && offset + 4 <= bytes.len() {
        let v = f32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]]);
        if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 }
    } else if is_float && bits == 64 && offset + 8 <= bytes.len() {
        let v = f64::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]);
        if v.is_finite() { (v as f32).clamp(-1.0, 1.0) } else { 0.0 }
    } else if !is_float && bits == 16 && offset + 2 <= bytes.len() {
        i16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as f32 / 32768.0
    } else if !is_float && bits == 24 && offset + 3 <= bytes.len() {
        let raw = (bytes[offset] as i32)
            | ((bytes[offset + 1] as i32) << 8)
            | (((bytes[offset + 2] as i8) as i32) << 16);
        (raw as f32 / 8_388_608.0).clamp(-1.0, 1.0)
    } else if !is_float && bits == 32 && offset + 4 <= bytes.len() {
        let raw = i32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]]);
        (raw as f32 / 2_147_483_648.0).clamp(-1.0, 1.0)
    } else if !is_float && bits == 8 && offset < bytes.len() {
        ((bytes[offset] as f32 - 128.0) / 128.0).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Decodes frame `frame_idx` into normalized `[-1.0, 1.0]` stereo `(left, right)`,
/// properly downmixing mono and 5.1/7.1 surround headphone endpoints.
#[inline]
pub fn decode_wasapi_frame_to_stereo(bytes: &[u8], frame_idx: usize, fmt: WasapiFormatSpec) -> (f32, f32) {
    let ch = fmt.channels.max(1);
    let bps = (fmt.bits_per_sample as usize / 8).max(1);
    let base = frame_idx * ch * bps;
    let s0 = decode_wasapi_sample(bytes, base, fmt.bits_per_sample, fmt.is_float);
    if ch == 1 {
        return (s0, s0);
    }
    let s1 = decode_wasapi_sample(bytes, base + bps, fmt.bits_per_sample, fmt.is_float);
    if ch == 2 {
        return (s0, s1);
    }
    let center = decode_wasapi_sample(bytes, base + 2 * bps, fmt.bits_per_sample, fmt.is_float);
    let mut l = s0 + 0.707 * center;
    let mut r = s1 + 0.707 * center;
    if ch >= 6 {
        let sl = decode_wasapi_sample(bytes, base + 4 * bps, fmt.bits_per_sample, fmt.is_float);
        let sr = decode_wasapi_sample(bytes, base + 5 * bps, fmt.bits_per_sample, fmt.is_float);
        l += 0.5 * sl;
        r += 0.5 * sr;
    }
    (l.clamp(-1.0, 1.0), r.clamp(-1.0, 1.0))
}

#[implement(IMMNotificationClient)]
pub struct WasapiDefaultDeviceWatcher {
    pub flow: EDataFlow,
    pub changed: Arc<AtomicBool>,
}

impl IMMNotificationClient_Impl for WasapiDefaultDeviceWatcher_Impl {
    fn OnDeviceStateChanged(&self, _pwstrdeviceid: &PCWSTR, _dwnewstate: DEVICE_STATE) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _pwstrdefaultdeviceid: &PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == self.flow && (role == eMultimedia || role == eConsole || role == eCommunications) {
            self.changed.store(true, Ordering::Release);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _pwstrdeviceid: &PCWSTR, _key: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

pub unsafe fn default_render_endpoint_id(enumerator: &IMMDeviceEnumerator) -> Option<String> {
    let dev = enumerator
        .GetDefaultAudioEndpoint(eRender, eMultimedia)
        .or_else(|_| enumerator.GetDefaultAudioEndpoint(eRender, eConsole))
        .ok()?;
    let pw = dev.GetId().ok()?;
    let s = pw.to_string().ok();
    CoTaskMemFree(Some(pw.0 as *const _));
    s.filter(|id| !id.is_empty())
}

pub unsafe fn is_waveformatex_float(pwfx: *const WAVEFORMATEX) -> bool {
    let wfx = *pwfx;
    if wfx.wFormatTag == 3 {
        return true;
    }
    if wfx.wFormatTag == 0xFFFE && wfx.cbSize >= 22 {
        let ext = pwfx as *const WAVEFORMATEXTENSIBLE;
        let sub = std::ptr::addr_of!((*ext).SubFormat).read_unaligned();
        return sub == GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
    }
    false
}

unsafe fn format_spec_from_pwfx(pwfx: *const WAVEFORMATEX) -> WasapiFormatSpec {
    let wfx = *pwfx;
    WasapiFormatSpec {
        channels: wfx.nChannels.max(1) as usize,
        sample_rate: wfx.nSamplesPerSec.max(8_000),
        bits_per_sample: wfx.wBitsPerSample,
        is_float: is_waveformatex_float(pwfx),
    }
}

unsafe fn try_initialize_with_format(
    client: &IAudioClient,
    flags: u32,
    buffer_hns: i64,
    pwfx: *const WAVEFORMATEX,
) -> Result<WasapiFormatSpec, windows::core::Error> {
    client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, buffer_hns, 0, pwfx, None)?;
    Ok(format_spec_from_pwfx(pwfx))
}

unsafe fn initialize_shared_capture_with_fallback(
    client: &IAudioClient,
    flags: u32,
    buffer_hns: i64,
    mix_pwfx: *const WAVEFORMATEX,
) -> Result<WasapiFormatSpec, String> {
    match try_initialize_with_format(client, flags, buffer_hns, mix_pwfx) {
        Ok(spec) => return Ok(spec),
        Err(e) if !is_wasapi_unsupported_format_hresult(e.code().0) => {
            return Err(format!("IAudioClient::Initialize: {e}"));
        }
        Err(_) => {}
    }

    // 1. Ask WASAPI for closest supported shared-mode format
    let mut closest: *mut WAVEFORMATEX = std::ptr::null_mut();
    let hr_sup = client.IsFormatSupported(AUDCLNT_SHAREMODE_SHARED, mix_pwfx, Some(&mut closest));
    if !closest.is_null() {
        let res = try_initialize_with_format(client, flags, buffer_hns, closest);
        CoTaskMemFree(Some(closest as *const _));
        if let Ok(spec) = res {
            return Ok(spec);
        }
    } else if hr_sup == S_OK {
        if let Ok(spec) = try_initialize_with_format(client, flags, buffer_hns, mix_pwfx) {
            return Ok(spec);
        }
    }

    // 2. Fallback standard PCM / IEEE Float formats (helps virtual spatial / Sonar / BT endpoints)
    let candidates = [
        (3u16, 2u16, 48_000u32, 32u16),
        (1u16, 2u16, 48_000u32, 16u16),
        (3u16, 2u16, 44_100u32, 32u16),
        (1u16, 2u16, 44_100u32, 16u16),
        (1u16, 1u16, 48_000u32, 16u16),
    ];
    for (tag, ch, sr, bits) in candidates {
        let block_align = ch * (bits / 8);
        let wfx = WAVEFORMATEX {
            wFormatTag: tag,
            nChannels: ch,
            nSamplesPerSec: sr,
            nAvgBytesPerSec: sr * block_align as u32,
            nBlockAlign: block_align,
            wBitsPerSample: bits,
            cbSize: 0,
        };
        let mut cand_closest: *mut WAVEFORMATEX = std::ptr::null_mut();
        let hr = client.IsFormatSupported(AUDCLNT_SHAREMODE_SHARED, &wfx, Some(&mut cand_closest));
        if hr == S_OK {
            if let Ok(spec) = try_initialize_with_format(client, flags, buffer_hns, &wfx) {
                return Ok(spec);
            }
        }
        if !cand_closest.is_null() {
            let res = try_initialize_with_format(client, flags, buffer_hns, cand_closest);
            CoTaskMemFree(Some(cand_closest as *const _));
            if let Ok(spec) = res {
                return Ok(spec);
            }
        }
    }

    Err("IAudioClient::Initialize: AUDCLNT_E_UNSUPPORTED_FORMAT (0x88890008)".to_string())
}

/// Opens and starts a shared-mode WASAPI `IAudioCaptureClient` for either system loopback (`eRender`)
/// or microphone capture (`eCapture`), honoring an explicit device ID or falling back cleanly across
/// `eMultimedia` and `eConsole` default endpoints, with `0x88890008` format fallback.
pub unsafe fn open_wasapi_capture_client(
    enumerator: &IMMDeviceEnumerator,
    is_loopback: bool,
    explicit_device_id: Option<&str>,
    buffer_hns: i64,
) -> Result<(IAudioClient, IAudioCaptureClient, WasapiFormatSpec), String> {
    let flow = if is_loopback { eRender } else { eCapture };
    let device: IMMDevice = if let Some(id) = explicit_device_id.map(str::trim).filter(|s| !s.is_empty()) {
        enumerator
            .GetDevice(&HSTRING::from(id))
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(flow, eMultimedia))
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(flow, eConsole))
            .map_err(|e| format!("GetDevice/DefaultAudioEndpoint: {e}"))?
    } else {
        enumerator
            .GetDefaultAudioEndpoint(flow, eMultimedia)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(flow, eConsole))
            .map_err(|e| format!("GetDefaultAudioEndpoint: {e}"))?
    };

    let client: IAudioClient = device
        .Activate(CLSCTX_ALL, None)
        .map_err(|e| format!("IAudioClient::Activate: {e}"))?;
    let pwfx = client
        .GetMixFormat()
        .map_err(|e| format!("GetMixFormat: {e}"))?;
    if pwfx.is_null() {
        return Err("null mix format".into());
    }
    let flags = if is_loopback {
        AUDCLNT_STREAMFLAGS_LOOPBACK
    } else {
        0
    };
    let init_res = initialize_shared_capture_with_fallback(&client, flags, buffer_hns, pwfx);
    CoTaskMemFree(Some(pwfx as *const _));
    let spec = init_res?;

    let cap: IAudioCaptureClient = client
        .GetService()
        .map_err(|e| format!("IAudioCaptureClient::GetService: {e}"))?;
    client.Start().map_err(|e| format!("IAudioClient::Start: {e}"))?;
    Ok((client, cap, spec))
}

static AUDIO_OUTPUT_SWITCH_EPOCH: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
static AUDIO_OUTPUT_SWITCH_ID: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Signals `stream_loopback_audio` and any endpoint watchers immediately that Windows default
/// audio output was switched cleanly to `device_id`.
pub fn notify_audio_output_switched(device_id: &str) {
    if let Ok(mut guard) = AUDIO_OUTPUT_SWITCH_ID.lock() {
        *guard = Some(device_id.trim().to_string());
    }
    AUDIO_OUTPUT_SWITCH_EPOCH.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
}

/// Returns `(switch_epoch, last_switched_endpoint_id)` so `stream_loopback_audio` detects
/// Realtek/Sonar switches within 10ms without waiting for polling or COM invalidation callbacks.
pub fn current_audio_output_switch_state() -> (u64, Option<String>) {
    let epoch = AUDIO_OUTPUT_SWITCH_EPOCH.load(std::sync::atomic::Ordering::Acquire);
    let id = AUDIO_OUTPUT_SWITCH_ID
        .lock()
        .ok()
        .and_then(|g| g.clone());
    (epoch, id)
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
    }
    notify_audio_output_switched(trimmed);
    Ok(())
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

    #[test]
    fn app_audio_session_filtering_removes_system_inactive_and_raw_pids() {
        // Inactive session with 0 peak is dropped
        assert!(should_filter_audio_session("chrome.exe", "", false, false, 0.0));
        // Expired session is dropped
        assert!(should_filter_audio_session("spotify.exe", "Spotify", true, true, 0.5));
        // Background system/helper EXEs are dropped even if active
        for sys in ["svchost.exe", "System", "Idle", "audiodg.exe", "msedgewebview2.exe", "crashpad_handler.exe"] {
            assert!(
                should_filter_audio_session(sys, "", true, false, 0.25),
                "{sys} should be filtered out"
            );
        }
        // Missing exe + missing/resource display name is dropped (never emits App #<PID>)
        assert!(should_filter_audio_session("", "", true, false, 0.4));
        assert!(should_filter_audio_session("", "@%SystemRoot%\\System32\\AudioSrv.Dll,-202", true, false, 0.4));
        assert_eq!(friendly_process_display_name("", 1234), "");

        // Active real app passes
        assert!(!should_filter_audio_session("spotify.exe", "", true, false, 0.3));
        assert_eq!(friendly_process_display_name("spotify.exe", 99), "Spotify");
    }

    #[test]
    fn app_audio_session_deduplicates_helper_pids_by_display_name() {
        let raw = vec![
            AppAudioSession {
                pid: 101,
                process_name: "chrome.exe".into(),
                display_name: "Chrome".into(),
                volume_pct: 80,
                muted: true,
                peak_level: 0.0,
            },
            AppAudioSession {
                pid: 202,
                process_name: "chrome.exe".into(),
                display_name: "Chrome".into(),
                volume_pct: 100,
                muted: false,
                peak_level: 0.65,
            },
            AppAudioSession {
                pid: 303,
                process_name: "Spotify.exe".into(),
                display_name: "Spotify".into(),
                volume_pct: 90,
                muted: false,
                peak_level: 0.4,
            },
        ];
        let dedup = deduplicate_app_audio_sessions(raw);
        assert_eq!(dedup.len(), 2);
        assert_eq!(dedup[0].display_name, "Chrome");
        assert_eq!(dedup[0].pid, 202);
        assert!((dedup[0].peak_level - 0.65).abs() < 0.001);
        assert!(!dedup[0].muted);
        assert_eq!(dedup[1].display_name, "Spotify");
    }
}
