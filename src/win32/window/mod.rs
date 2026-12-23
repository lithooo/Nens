//! Win32 NotchWindow creation, WndProc, anti-aliased WS_EX_TRANSPARENT click-through,
//! lightweight hover/HUD monitor, selective keyboard focus, clipboard listener,
//! and carousel/snip message routing.

use std::cell::RefCell;
use std::rc::Rc;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_HIT_TEST_METRICS, DWRITE_READING_DIRECTION_LEFT_TO_RIGHT,
    DWRITE_READING_DIRECTION_RIGHT_TO_LEFT, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient, SetWindowRgn};
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent,
    TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_LBUTTON, VK_MBUTTON, VK_MENU, VK_RBUTTON, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, FindWindowW, GetCursorPos,
    GetForegroundWindow, GetGUIThreadInfo, GetWindowLongPtrW, GetWindowThreadProcessId,
    IsWindowVisible, LoadCursorW, PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow,
    SetLayeredWindowAttributes, SetTimer, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, CS_DBLCLKS, GUITHREADINFO, GUI_INMOVESIZE, GWL_EXSTYLE, HTCLIENT, HTTRANSPARENT,
    HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS,
    IDC_SIZENWSE, IDC_SIZEWE, LWA_ALPHA, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNA,
    WINDOW_DISPLAY_AFFINITY, WM_CAPTURECHANGED, WM_CHAR, WM_CLIPBOARDUPDATE, WM_CREATE,
    WM_DESTROY, WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN,
    WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCHITTEST, WM_POWERBROADCAST, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SYSKEYDOWN,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::app::{
    get_tick_ms, resolve_closed_notch_scroll, AiTextSelection, AppState, CarouselPage,
    ClosedNotchWheelOutcome, FocusedField, HudKind, LightboxTarget, MonitorSwitchPhase,
    NotchLifecycle, PhoneContinuityBanner, PhoneNotifBanner, ShelfMode,
    StoredNotificationSource, UiAction, WheelZone, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W,
};
use crate::config::{ExpandedSizePreset, FocusSoundKind, NotchShapeMode};
use crate::logger;
use crate::render::gpu::GpuRenderer;
use crate::util::clipboard;
use crate::widgets::audio_capture::WM_APP_VOICE_TICK;
use crate::widgets::audio_power::{
    extract_display_state, extract_power_setting_percent, query_battery_state,
    WM_APP_VOLUME_CHANGED,
};
use crate::widgets::clipboard_history::{drain_url_meta_updates, WM_APP_CLIP_URL_META};
use crate::widgets::dictation::{inject_text_into_active_app, WM_APP_DICTATION_DONE};
use crate::widgets::gemini::{
    discovered_live_models, WM_APP_AI_CHUNK, WM_APP_AI_DONE, WM_APP_MODELS_DONE,
};
use crate::widgets::gemini_live::WM_APP_LIVE_EVENT;
use crate::widgets::hud_monitors::{
    query_system_idle_ms, take_weather_update, DeviceEventInfo, DeviceKind, SmartHudMonitors,
    TelemetryDemand, TelemetryWorker, WM_APP_WEATHER_UPDATED,
};
use crate::widgets::lyrics::WM_APP_LYRICS_DONE;
use crate::widgets::media::WM_APP_MEDIA_CHANGED;
use crate::widgets::media_preview::{WM_APP_MEDIA_PREVIEW_EVENT, WM_APP_PDF_PAGE_READY};
use crate::widgets::notifications::WM_APP_WIN_NOTIFICATION;
use crate::widgets::phone_drop::{
    download_phone_photo_cached, friendly_phone_display_name, open_url_in_default_browser,
    sleep_workstation, spawn_probe_phone_status, spawn_send_clipboard_image_to_phone,
    spawn_send_clipboard_text_to_phone, turn_off_monitor, ContinuityEvent, PhoneConnectionRoute,
    PhoneDropDaemon, PhonePhotoAction, WM_APP_PHONE_CONTINUITY, WM_APP_PHONE_DROP_FILE,
    WM_APP_PHONE_GALLERY_READY, WM_APP_PHONE_PAIR_UPDATE, WM_APP_PHONE_PHOTO_READY,
    WM_APP_PHONE_PROGRESS, WM_APP_PHONE_REPLY_DONE,
};
use crate::widgets::ui_sounds::UiSoundKind;
pub const WM_APP_PHONE_PROBE_REQ: u32 = 0x8000 + 58;
pub const WM_APP_PHONE_RING_REQ: u32 = 0x8000 + 60;
pub const WM_APP_TEST_LAB_ACTION: u32 = 0x8000 + 68;
pub const WM_APP_AUDIO_WARM_DONE: u32 = 0x8000 + 70;

static WARMED_AUDIO_CACHE: std::sync::Mutex<
    Option<(
        Vec<crate::widgets::audio_power::AudioOutputDevice>,
        Vec<crate::widgets::audio_power::AudioOutputDevice>,
    )>,
> = std::sync::Mutex::new(None);

static AUDIO_WARM_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn spawn_warm_audio_devices(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    if AUDIO_WARM_IN_FLIGHT.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let raw_hwnd = hwnd.0 as usize;
    let res = std::thread::Builder::new()
        .name("NensAudioWarm".into())
        .spawn(move || {
            let outs = crate::widgets::audio_power::enumerate_audio_outputs();
            let ins = crate::widgets::audio_power::enumerate_audio_inputs();
            if let Ok(mut g) = WARMED_AUDIO_CACHE.lock() {
                *g = Some((outs, ins));
            }
            AUDIO_WARM_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(HWND(raw_hwnd as *mut std::ffi::c_void)),
                    WM_APP_AUDIO_WARM_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    if res.is_err() {
        AUDIO_WARM_IN_FLIGHT.store(false, std::sync::atomic::Ordering::Release);
    }
}

pub(super) fn take_warmed_audio_devices() -> Option<(
    Vec<crate::widgets::audio_power::AudioOutputDevice>,
    Vec<crate::widgets::audio_power::AudioOutputDevice>,
)> {
    WARMED_AUDIO_CACHE.lock().ok().and_then(|mut g| g.take())
}
use crate::win32::basket_window::{self, BasketTileIntent, WM_APP_BASKET_ACTION};
use crate::win32::transform_window::{self, WM_APP_TRANSFORM_DONE};
use crate::widgets::screen_recorder::{WM_APP_REC_DONE, WM_APP_REC_TICK};
use crate::widgets::shelf::{
    DownloadsShelfMailbox, DownloadsWatcher, WM_APP_DOWNLOADS_SHELF_ADDED,
};
use crate::widgets::tts::WM_APP_TTS_EVENT;
use crate::widgets::webcam::WM_APP_WEBCAM_FRAME;
use crate::win32::drag_drop::{
    begin_file_drag_out, NotchDropTarget, WM_APP_DRAG_ENTER, WM_APP_DRAG_LEAVE,
    WM_APP_DRAG_OVER, WM_APP_FILES_DROPPED,
};
use crate::win32::fullscreen::{
    enumerate_monitors, evaluate_monitor_fullscreen, WM_APP_FOREGROUND_CHANGED,
};
use crate::win32::hooks::{
    add_tray_icon, capture_selected_text_non_destructive, play_prayer_chime, register_ai_hotkey,
    register_command_palette_hotkey, register_dictation_hotkey, register_ocr_hotkey,
    register_quick_ai_hotkey, register_recorder_hotkey, register_snip_hotkey,
    register_translate_hotkey, remove_tray_icon, set_outside_click_hook_enabled, show_tray_menu,
    unregister_all_hotkeys, unregister_command_palette_hotkey, update_notch_screen_bounds,
    HOTKEY_AI_ID, HOTKEY_COMMAND_PALETTE_ID, HOTKEY_DICTATION_ID, HOTKEY_OCR_ID,
    HOTKEY_QUICK_AI_ID, HOTKEY_RECORDER_ID, HOTKEY_SNIP_ID, HOTKEY_TRANSLATE_ID,
    WM_APP_OUTSIDE_CLICK, WM_APP_TRAY,
};
use crate::widgets::gemini::{take_translate_result, WM_APP_TRANSLATE_DONE};
use crate::win32::ocr::{self, WM_APP_OCR_DONE};
use crate::win32::settings_window::{
    self, SettingsSection, WM_APP_PREVIEW_DAILY_GLANCE, WM_APP_SETTINGS_UPDATED,
};
use crate::win32::snip::{self, WM_APP_RECORD_REGION_SELECTED, WM_APP_SNIP_DONE};

use crate::widgets::update_checker::{
    self, AvailableUpdate, UpdateDownloadProgress, UpdateMailbox, UpdateProgressSlot,
    WM_APP_UPDATE_CHECK_DONE, WM_APP_UPDATE_PROGRESS,
};
pub const WM_APP_OPEN_SETTINGS: u32 = 0x8000 + 36;
pub const WM_APP_REFRESH_MODELS: u32 = 0x8000 + 38;
pub const WM_APP_WAKE_EXISTING: u32 = 0x8000 + 75;
pub const WM_APP_WALLPAPER_PALETTE: u32 = 0x8000 + 76;
pub const WM_APP_CHECK_UPDATES_NOW: u32 = 0x8000 + 77;
pub const WM_APP_TELEMETRY_UPDATED: u32 = 0x8000 + 84;
pub const WM_APP_CALENDAR_SYNC_REQ: u32 = 0x8000 + 88;
pub const WM_APP_PROFILE_IMPORTED: u32 = 0x8000 + 93;

pub(super) static UPDATE_CHECK_MAILBOX: std::sync::OnceLock<UpdateMailbox> = std::sync::OnceLock::new();
pub(super) static UPDATE_PROGRESS_SLOT: std::sync::OnceLock<UpdateProgressSlot> = std::sync::OnceLock::new();

pub fn shared_update_mailbox() -> UpdateMailbox {
    UPDATE_CHECK_MAILBOX
        .get_or_init(|| std::sync::Arc::new(std::sync::Mutex::new(None)))
        .clone()
}

pub fn shared_update_progress() -> UpdateProgressSlot {
    UPDATE_PROGRESS_SLOT
        .get_or_init(|| std::sync::Arc::new(std::sync::Mutex::new(UpdateDownloadProgress::default())))
        .clone()
}

pub(super) static WALLPAPER_PALETTE_MAILBOX: std::sync::OnceLock<
    std::sync::Mutex<Option<[(u8, u8, u8); 4]>>,
> = std::sync::OnceLock::new();

pub(super) fn spawn_sample_wallpaper_palette(hwnd_raw: usize) {
    std::thread::Builder::new()
        .name("MyNotchWallpaper".into())
        .spawn(move || {
            if let Some(pal) = crate::render::geometry::sample_desktop_wallpaper_palette() {
                if let Ok(mut g) = WALLPAPER_PALETTE_MAILBOX
                    .get_or_init(|| std::sync::Mutex::new(None))
                    .lock()
                {
                    *g = Some(pal);
                }
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(HWND(hwnd_raw as _)),
                        WM_APP_WALLPAPER_PALETTE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        })
        .ok();
}
pub const TIMER_PRAYER_TICK: usize = 1;
pub const TIMER_INTERACT_POLL: usize = 2;

pub(super) const PBT_APMPOWERSTATUSCHANGE: usize = 0x000A;
pub(super) const PBT_APMRESUMESUSPEND: usize = 0x0007;
pub(super) const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
pub(super) const PBT_POWERSETTINGCHANGE: usize = 0x8013;

pub struct WindowContext {
    pub hwnd: HWND,
    pub app: AppState,
    pub gpu: GpuRenderer,
    pub hud_monitors: SmartHudMonitors,
    pub telemetry_worker: TelemetryWorker,
    pub interact_poll_ms: u32,
    pub drop_target: Option<IDropTarget>,
    pub prev_foreground: Option<HWND>,
    pub typing_active: bool,
    pub mouse_tracking: bool,
    pub taskbar_created_msg: u32,
    pub last_window_pos: (i32, i32, i32, i32),
    pub last_prayer_minute: i32,
    pub last_header_minute: u16,
    pub poll_tick_count: u64,
    pub last_wheel_tab_tick: u64,
    pub suppress_lbuttonup: bool,
    pub hover_trigger_since: Option<u64>,
    pub last_cursor_sample: Option<(i32, i32, u64)>,
    pub last_smtc_summary: (bool, bool, String, String),
    pub last_hook_enabled: Option<bool>,
    pub jiggle_samples: Vec<(i32, i32, u64)>,
    pub jiggle_last_pop_ms: u64,
    pub island_dragging: Option<(i32, i32, f32, f32, bool)>,
    pub prev_lbtn_for_drop_wake: bool,
    pub click_through_active: bool,
    pub dragging_focus_mix_sound: Option<FocusSoundKind>,
    pub dragging_app_vol_pid: Option<u32>,
    pub downloads_mailbox: DownloadsShelfMailbox,
    pub downloads_watcher: Option<DownloadsWatcher>,
    pub clipboard_listener_active: bool,
}


mod context;
mod input;
mod messages;

#[cfg(test)]
pub(crate) use context::{compute_hidden_trigger_center_x, should_bypass_hover_open};

use input::*;
#[cfg(test)]
pub(crate) use input::{
    is_in_widgets_sticky_header, is_point_inside_base_notch, resolve_cursor_for_action,
    resolve_cursor_for_point, should_be_click_through, NotchCursorKind,
};

type SharedCtx = Rc<RefCell<WindowContext>>;

thread_local! {
    static CTX_TLS: RefCell<Option<SharedCtx>> = const { RefCell::new(None) };
}

pub fn register_and_create_window(app_state: AppState) -> Result<SharedCtx, String> {
    let class_name: Vec<u16> = "MyNotchWindow\0".encode_utf16().collect();
    let title_name: Vec<u16> = "Nens\0".encode_utf16().collect();

    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hIcon: crate::win32::hooks::load_app_icon(false),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let mon = app_state.active_monitor();
        let scale = app_state.dpi_scale;
        let win_w = (CANVAS_LOGICAL_W * scale).ceil() as i32;
        let win_h = (CANVAS_LOGICAL_H * scale).ceil() as i32;
        let mon_w = mon.rect.right - mon.rect.left;
        let x = mon.rect.left + (mon_w - win_w) / 2;
        let y = mon.rect.top + (app_state.config.top_offset_px.clamp(0.0, 24.0) * scale).round() as i32;

        let ex_style = WS_EX_LAYERED
            | WS_EX_NOACTIVATE
            | WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST
            | WS_EX_TRANSPARENT;

        let hwnd = CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title_name.as_ptr()),
            WS_POPUP,
            x,
            y,
            win_w,
            win_h,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        let dpi = GetDpiForWindow(hwnd);
        let actual_scale = if dpi > 0 {
            (dpi as f32 / 96.0).clamp(1.0, 3.5)
        } else {
            scale
        };

        let mut app = app_state;
        app.dpi_scale = actual_scale;
        app.notch_hwnd_raw = hwnd.0 as usize;
        // Clear any legacy GDI clip region so DirectComposition / Direct2D keeps crisp anti-aliased edges.
        let _ = SetWindowRgn(hwnd, None, true);
        apply_capture_exclusion(hwnd, app.config.exclude_from_capture);
        let mut gpu = GpuRenderer::new(hwnd, CANVAS_LOGICAL_W, CANVAS_LOGICAL_H, actual_scale)?;
        gpu.prewarm_shelf_items(&app.shelf.items);
        let drop_mb = app.drop_mailbox.clone();

        let drop_target: Option<IDropTarget> = {
            let dt: IDropTarget = NotchDropTarget::new(hwnd, drop_mb).into();
            match RegisterDragDrop(hwnd, &dt) {
                Ok(()) => {
                    logger::info("RegisterDragDrop succeeded on NotchWindow");
                    Some(dt)
                }
                Err(e) => {
                    logger::error(&format!("RegisterDragDrop failed: {e}"));
                    None
                }
            }
        };

        let clipboard_listener_active = if WindowContext::should_listen_clipboard(&app.config) {
            if let Err(e) = AddClipboardFormatListener(hwnd) {
                logger::warn(&format!("AddClipboardFormatListener failed: {e}"));
                false
            } else {
                logger::info("AddClipboardFormatListener registered for Clipboard History");
                true
            }
        } else {
            false
        };

        let taskbar_msg = crate::win32::hooks::register_taskbar_created_msg();
        add_tray_icon(hwnd);
        let _ = register_ai_hotkey(hwnd, app.config.ai_hotkey);
        let _ = register_snip_hotkey(hwnd, app.config.snip_hotkey);
        let _ = register_ocr_hotkey(hwnd, app.config.ocr_hotkey);
        let _ = register_quick_ai_hotkey(hwnd, app.config.ai_quick_action_hotkey);
        let _ = register_recorder_hotkey(hwnd, app.config.recorder_hotkey);
        let _ = register_dictation_hotkey(hwnd, app.config.dictation_hotkey);
        let _ = register_translate_hotkey(hwnd, app.config.translate_hotkey);
        if app.config.command_palette_enabled {
            let _ = register_command_palette_hotkey(hwnd, app.config.command_palette_hotkey);
        }
        if app.config.shelf_auto_clean_mins > 0 {
            app.shelf.prune_expired(
                app.config.shelf_auto_clean_mins,
                crate::widgets::shelf::current_epoch_secs(),
            );
        }
        if app.config.downloads_auto_shelf_ttl_mins > 0 {
            app.shelf.prune_expired_downloads(
                app.config.downloads_auto_shelf_ttl_mins,
                crate::widgets::shelf::current_epoch_secs(),
            );
        }
        crate::widgets::audio_power::set_configured_loopback_device_id(
            app.config.recorder.audio_output_device_id.clone(),
        );
        ocr::set_ocr_runtime_config(
            app.config.ocr_language,
            app.config.ocr_use_gemini_vision,
            app.config.ocr_vision_fallback,
            app.api_key.clone(),
        );
        crate::widgets::gemini::set_active_ai_provider_config(
            app.config.ai_provider,
            app.config.effective_local_ai_base_url(),
            app.config.local_ai_model.clone(),
        );
        let _ = app.trigger_startup_welcome(hwnd);
        if app.lifecycle == NotchLifecycle::Hidden {
            app.wake_collapsed();
        }
        spawn_sample_wallpaper_palette(hwnd.0 as usize);
        app.sync_remote_pc_status();
        match PhoneDropDaemon::start(
            hwnd,
            &app.config.phone_drop,
            app.phone_drop_mailbox.clone(),
            app.phone_pair_mailbox.clone(),
            app.phone_progress.clone(),
            app.phone_continuity_mailbox.clone(),
            app.phone_remote_status.clone(),
        ) {
            Ok(daemon) => app.phone_drop_daemon = Some(daemon),
            Err(e) => logger::warn(&format!("[phone-drop] daemon startup failed: {e}")),
        }
        crate::widgets::virtual_cam::sync_virtual_cam_bridge(
            app.config.phone_drop.virtual_cam_enabled,
            app.config.phone_drop.virtual_cam_port,
        );
        settings_window::set_phone_status_snapshot(
            app.phone_live_route,
            app.phone_battery_pct,
            Some(app.phone_charging),
        );
        if let Some(dev) = app.config.phone_drop.paired_device.clone() {
            spawn_probe_phone_status(
                hwnd,
                dev,
                app.config.phone_drop.pair_token.clone(),
                app.phone_pair_mailbox.clone(),
            );
        }
        // Warm COM audio endpoint device cache off the UI thread so first expand to Record/Media is instant.
        spawn_warm_audio_devices(hwnd);
        let _ = SetTimer(Some(hwnd), TIMER_PRAYER_TICK, 1000, None);
        let _ = SetTimer(Some(hwnd), TIMER_INTERACT_POLL, 25, None);

        let mut hud_monitors = SmartHudMonitors::new();
        hud_monitors.register_device_notifications(hwnd);
        let telemetry_worker = TelemetryWorker::spawn(hwnd, WM_APP_TELEMETRY_UPDATED);

        let downloads_mailbox: DownloadsShelfMailbox =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let downloads_watcher = if app.config.downloads_auto_shelf_enabled {
            Some(DownloadsWatcher::start(
                hwnd,
                downloads_mailbox.clone(),
                true,
                app.config.phone_drop.effective_receive_dir(),
            ))
        } else {
            None
        };

        let ctx = Rc::new(RefCell::new(WindowContext {
            hwnd,
            app,
            gpu,
            hud_monitors,
            telemetry_worker,
            interact_poll_ms: 25,
            drop_target,
            prev_foreground: None,
            typing_active: false,
            mouse_tracking: false,
            taskbar_created_msg: taskbar_msg,
            last_window_pos: (x, y, win_w, win_h),
            last_prayer_minute: -1,
            last_header_minute: u16::MAX,
            poll_tick_count: 0,
            last_wheel_tab_tick: 0,
            suppress_lbuttonup: false,
            hover_trigger_since: None,
            last_cursor_sample: None,
            last_smtc_summary: (false, false, String::new(), String::new()),
            last_hook_enabled: None,
            jiggle_samples: Vec::new(),
            jiggle_last_pop_ms: 0,
            island_dragging: None,
            prev_lbtn_for_drop_wake: false,
            click_through_active: true,
            dragging_focus_mix_sound: None,
            dragging_app_vol_pid: None,
            downloads_mailbox,
            downloads_watcher,
            clipboard_listener_active,
        }));

        CTX_TLS.with(|slot| {
            *slot.borrow_mut() = Some(ctx.clone());
        });

        ctx.borrow_mut().sync_window_geometry();
        ctx.borrow_mut().sync_fullscreen_visibility();
        ctx.borrow_mut().push_telemetry_demand();
        {
            let mut g = ctx.borrow_mut();
            crate::win32::floating_widget::sync_floating_widgets(hwnd, &g.app);
            g.app.maybe_sync_calendar_background(hwnd.0 as isize, true);
        }
        ctx.borrow_mut().sync_interact_timer();
        let _ = ShowWindow(hwnd, SW_SHOWNA);
        let _ = InvalidateRect(Some(hwnd), None, false);
        logger::info(&format!(
            "NotchWindow created & shown: hwnd=0x{:X} pos=({},{}) size={}x{} dpi_scale={:.2} lifecycle={:?}",
            hwnd.0 as usize,
            x,
            y,
            win_w,
            win_h,
            actual_scale,
            ctx.borrow().app.lifecycle
        ));

        Ok(ctx)
    }
}

pub fn apply_capture_exclusion(hwnd: HWND, exclude: bool) {
    if hwnd.is_invalid() {
        return;
    }
    let aff = WINDOW_DISPLAY_AFFINITY(if exclude { 0x11 } else { 0x00 });
    unsafe {
        let _ = SetWindowDisplayAffinity(hwnd, aff);
    }
}

pub fn clear_tls_context() {
    CTX_TLS.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

pub(super) fn with_ctx<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&mut WindowContext) -> R,
{
    CTX_TLS.with(|slot| {
        let maybe_rc = slot.borrow().as_ref().cloned();
        if let Some(rc) = maybe_rc {
            if let Ok(mut guard) = rc.try_borrow_mut() {
                return Some(f(&mut guard));
            }
        }
        None
    })
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let is_taskbar_created = with_ctx(|c| msg != 0 && msg == c.taskbar_created_msg).unwrap_or(false);
    if is_taskbar_created {
        add_tray_icon(hwnd);
        return LRESULT(0);
    }

    match msg {
        WM_CREATE => LRESULT(0),
        WM_DESTROY => {
            set_outside_click_hook_enabled(hwnd, false);
            crate::win32::floating_widget::destroy_all_floating_widgets();
            with_ctx(|c| {
                let _ = RemoveClipboardFormatListener(hwnd);
                let _ = RevokeDragDrop(hwnd);
                c.drop_target = None;
                if let Some(mut d) = c.app.phone_drop_daemon.take() {
                    d.stop_now();
                }
                if let Some(mut w) = c.downloads_watcher.take() {
                    w.stop();
                }
                unregister_all_hotkeys(hwnd);
                remove_tray_icon(hwnd);
                crate::widgets::focus_guard::set_windows_toast_quiet(false);
            });
            crate::config::flush_debounced_config_save();
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            let inside_base = with_ctx(|c| {
                let mut client_pt = POINT { x: sx, y: sy };
                let _ = unsafe { ScreenToClient(hwnd, &mut client_pt) };
                let scale = c.app.dpi_scale.max(1.0);
                let lx = client_pt.x as f32 / scale;
                let ly = client_pt.y as f32 / scale;
                is_point_inside_base_notch(&c.app, lx, ly, lbtn_down)
            })
            .unwrap_or(false);
            if inside_base {
                LRESULT(HTCLIENT as isize)
            } else {
                LRESULT(HTTRANSPARENT as isize)
            }
        }
        // Delegated input / system / app handlers
        _ => {
            if let Some(res) = input::try_handle_input_msg(hwnd, msg, wparam, lparam) {
                return res;
            }
            if let Some(res) = messages::try_handle_system_or_app_msg(hwnd, msg, wparam, lparam) {
                return res;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

#[allow(dead_code)]
fn _unused_layered_imports() {
    let _ = (
        WS_EX_LAYERED,
        LWA_ALPHA,
        SetLayeredWindowAttributes,
        COLORREF(0),
        POINT::default(),
        RECT::default(),
    );
}

