//! System Volume (CoreAudio IAudioEndpointVolume + real-time callback) and Battery monitoring.

use std::sync::{Arc, Mutex};

use windows::core::{implement, GUID, HRESULT};
use windows::Win32::Foundation::{HWND, LPARAM, RPC_E_CHANGED_MODE, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDIO_VOLUME_NOTIFICATION_DATA, ERole, EDataFlow,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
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
