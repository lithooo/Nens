//! Win32 NotchWindow creation, WndProc, dynamic SetWindowRgn hit/clip shaping,
//! 85ms lightweight hover/HUD monitor, selective keyboard focus, clipboard listener,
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
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, DeleteObject, InvalidateRect, ScreenToClient, SetWindowRgn,
};
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_LBUTTON,
    VK_MBUTTON, VK_RBUTTON, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW,
    LoadCursorW, PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, CS_DBLCLKS, GWL_EXSTYLE, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST,
    IDC_ARROW, IDC_HAND, IDC_IBEAM, IDC_SIZENS, LWA_ALPHA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNA, WM_CHAR, WM_CLIPBOARDUPDATE, WM_CREATE,
    WM_DESTROY, WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN,
    WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCHITTEST, WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETCURSOR, WM_SYSKEYDOWN,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::app::{
    get_tick_ms, AiTextSelection, AppState, CarouselPage, FocusedField, HudKind, LightboxTarget,
    MonitorSwitchPhase, NotchLifecycle, PhoneContinuityBanner, PhoneNotifBanner, ShelfMode,
    StoredNotificationSource, UiAction, WheelZone, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W,
};
use crate::config::{ExpandedSizePreset, FocusSoundKind, NotchShapeMode};
use crate::logger;
use crate::render::gpu::GpuRenderer;
use crate::util::clipboard;
use crate::widgets::audio_capture::WM_APP_VOICE_TICK;
use crate::widgets::audio_power::{
    extract_power_setting_percent, query_battery_state, WM_APP_VOLUME_CHANGED,
};
use crate::widgets::clipboard_history::{drain_url_meta_updates, WM_APP_CLIP_URL_META};
use crate::widgets::dictation::{inject_text_into_active_app, WM_APP_DICTATION_DONE};
use crate::widgets::gemini::{
    discovered_live_models, WM_APP_AI_CHUNK, WM_APP_AI_DONE, WM_APP_MODELS_DONE,
};
use crate::widgets::gemini_live::WM_APP_LIVE_EVENT;
use crate::widgets::hud_monitors::{
    query_system_idle_ms, take_weather_update, DeviceEventInfo, DeviceKind, SmartHudMonitors,
    WM_APP_WEATHER_UPDATED,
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
use crate::win32::basket_window::{self, BasketTileIntent, WM_APP_BASKET_ACTION};
use crate::win32::transform_window::{self, WM_APP_TRANSFORM_DONE};
use crate::widgets::screen_recorder::{WM_APP_REC_DONE, WM_APP_REC_TICK};
use crate::widgets::tts::WM_APP_TTS_EVENT;
use crate::widgets::webcam::WM_APP_WEBCAM_FRAME;
use crate::win32::drag_drop::{
    begin_file_drag_out, NotchDropTarget, WM_APP_DRAG_ENTER, WM_APP_DRAG_LEAVE,
    WM_APP_DRAG_OVER, WM_APP_FILES_DROPPED,
};
use crate::win32::fullscreen::{
    enumerate_monitors, is_fullscreen_covering_monitor, WM_APP_FOREGROUND_CHANGED,
};
use crate::win32::hooks::{
    add_tray_icon, capture_selected_text_non_destructive, play_prayer_chime, register_ai_hotkey,
    register_dictation_hotkey, register_ocr_hotkey, register_quick_ai_hotkey,
    register_recorder_hotkey, register_snip_hotkey, register_translate_hotkey, remove_tray_icon,
    set_outside_click_hook_enabled, show_tray_menu, unregister_all_hotkeys,
    update_notch_screen_bounds, HOTKEY_AI_ID, HOTKEY_DICTATION_ID, HOTKEY_OCR_ID,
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
    self, AvailableUpdate, UpdateMailbox, WM_APP_UPDATE_CHECK_DONE,
};
pub const WM_APP_OPEN_SETTINGS: u32 = 0x8000 + 36;
pub const WM_APP_REFRESH_MODELS: u32 = 0x8000 + 38;
pub const WM_APP_WAKE_EXISTING: u32 = 0x8000 + 75;
pub const WM_APP_WALLPAPER_PALETTE: u32 = 0x8000 + 76;
pub const WM_APP_CHECK_UPDATES_NOW: u32 = 0x8000 + 77;

static UPDATE_CHECK_MAILBOX: std::sync::OnceLock<UpdateMailbox> = std::sync::OnceLock::new();

pub fn shared_update_mailbox() -> UpdateMailbox {
    UPDATE_CHECK_MAILBOX
        .get_or_init(|| std::sync::Arc::new(std::sync::Mutex::new(None)))
        .clone()
}

static WALLPAPER_PALETTE_MAILBOX: std::sync::OnceLock<
    std::sync::Mutex<Option<[(u8, u8, u8); 4]>>,
> = std::sync::OnceLock::new();

fn spawn_sample_wallpaper_palette(hwnd_raw: usize) {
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

const PBT_APMPOWERSTATUSCHANGE: usize = 0x000A;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
const PBT_POWERSETTINGCHANGE: usize = 0x8013;

pub struct WindowContext {
    pub hwnd: HWND,
    pub app: AppState,
    pub gpu: GpuRenderer,
    pub hud_monitors: SmartHudMonitors,
    pub drop_target: Option<IDropTarget>,
    pub prev_foreground: Option<HWND>,
    pub typing_active: bool,
    pub mouse_tracking: bool,
    pub taskbar_created_msg: u32,
    pub last_rgn_px: (i32, i32, i32, i32),
    pub last_window_pos: (i32, i32, i32, i32),
    pub last_prayer_minute: i32,
    pub last_header_minute: u16,
    pub poll_tick_count: u64,
    pub last_hwheel_tick: u64,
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
}

impl WindowContext {
    pub fn focus_for_typing(&mut self, enable: bool) {
        self.focus_for_typing_opt(enable, true);
    }

    pub fn focus_for_typing_opt(&mut self, enable: bool, restore_prev: bool) {
        if self.typing_active == enable {
            return;
        }
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
            if enable {
                let fg = GetForegroundWindow();
                if !fg.is_invalid() && fg != self.hwnd {
                    self.prev_foreground = Some(fg);
                }
                let new_ex = ex & !WS_EX_NOACTIVATE.0;
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, new_ex as isize);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
                );
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(Some(self.hwnd));
                self.typing_active = true;
            } else {
                let new_ex = ex | WS_EX_NOACTIVATE.0;
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, new_ex as isize);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                let prev = self.prev_foreground.take();
                if restore_prev {
                    if let Some(prev) = prev {
                        if windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(prev)).as_bool() {
                            let _ = SetForegroundWindow(prev);
                        }
                    }
                }
                self.typing_active = false;
            }
        }
    }

    pub fn hit_test_ai_editor(&self, lx: f32, ly: f32) -> Option<usize> {
        let (l, t, r, b) = self.app.ai_editor.last_rect;
        if r <= l + 4.0 || b <= t + 4.0 {
            return Some(self.app.ai_editor.text.len());
        }
        let max_w = (r - l).max(20.0);
        let max_h = (b - t).max(20.0);
        let rel_x = (lx - l).clamp(0.0, max_w);
        let rel_y = (ly - t + self.app.ai_editor.scroll_y).max(0.0);
        let utf16: Vec<u16> = self.app.ai_editor.text.encode_utf16().collect();
        unsafe {
            let layout = self
                .gpu
                .dwrite
                .CreateTextLayout(&utf16, &self.gpu.styles.body, max_w, max_h)
                .ok()?;
            let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            let _ = layout.SetReadingDirection(if self.app.ai_editor.last_rtl {
                DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
            } else {
                DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
            });
            let _ = layout.SetTextAlignment(if self.app.ai_editor.last_rtl {
                DWRITE_TEXT_ALIGNMENT_TRAILING
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            let mut trailing = windows::core::BOOL::default();
            let mut inside = windows::core::BOOL::default();
            let mut metrics = DWRITE_HIT_TEST_METRICS::default();
            if layout
                .HitTestPoint(rel_x, rel_y, &mut trailing, &mut inside, &mut metrics)
                .is_err()
            {
                return None;
            }
            let utf16_pos = metrics.textPosition as usize + if trailing.as_bool() { 1 } else { 0 };
            let mut u16_acc = 0usize;
            for (bidx, ch) in self.app.ai_editor.text.char_indices() {
                if u16_acc >= utf16_pos {
                    return Some(bidx);
                }
                u16_acc += ch.len_utf16();
            }
            Some(self.app.ai_editor.text.len())
        }
    }

    /// DirectWrite point hit-testing across rendered Ask AI response blocks (supports RTL Arabic + LTR English).
    pub fn hit_test_ai_response(&self, lx: f32, ly: f32) -> Option<(usize, u32)> {
        if self.app.ai_selectable_blocks.is_empty() {
            return None;
        }
        let mut chosen_idx: Option<usize> = None;
        let mut best_dist = f32::MAX;
        for (i, blk) in self.app.ai_selectable_blocks.iter().enumerate() {
            if lx >= blk.x - 10.0 && lx <= blk.x + blk.w + 10.0 && ly >= blk.y - 4.0 && ly <= blk.y + blk.h + 4.0 {
                chosen_idx = Some(i);
                break;
            }
            let dy = if ly < blk.y {
                blk.y - ly
            } else if ly > blk.y + blk.h {
                ly - (blk.y + blk.h)
            } else {
                0.0
            };
            if dy < best_dist {
                best_dist = dy;
                chosen_idx = Some(i);
            }
        }
        let idx = chosen_idx?;
        let blk = &self.app.ai_selectable_blocks[idx];
        let sc = self.app.effective_scale().max(0.5);
        let rel_x = ((lx - blk.x) / sc).clamp(0.0, blk.max_w);
        let rel_y = ((ly - blk.y) / sc).clamp(0.0, (blk.h / sc).max(16.0));
        let fmt = if blk.is_code {
            &self.gpu.styles.mono
        } else if blk.is_bold {
            &self.gpu.styles.bold
        } else {
            &self.gpu.styles.body
        };
        let utf16: Vec<u16> = blk.text.encode_utf16().collect();
        unsafe {
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            let _ = fmt.SetReadingDirection(if blk.rtl {
                DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
            } else {
                DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
            });
            let _ = fmt.SetTextAlignment(if blk.rtl {
                DWRITE_TEXT_ALIGNMENT_TRAILING
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            let layout = self
                .gpu
                .dwrite
                .CreateTextLayout(&utf16, fmt, blk.max_w.max(40.0), (blk.h / sc).max(20.0))
                .ok()?;
            let mut trailing = windows::core::BOOL::default();
            let mut inside = windows::core::BOOL::default();
            let mut metrics = DWRITE_HIT_TEST_METRICS::default();
            let res = layout.HitTestPoint(rel_x, rel_y, &mut trailing, &mut inside, &mut metrics);
            let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
            res.ok()?;
            let u16_pos = (metrics.textPosition + if trailing.as_bool() { 1 } else { 0 })
                .min(utf16.len() as u32);
            Some((idx, u16_pos))
        }
    }

    pub fn run_test_lab_action(&mut self, code: u32) {
        let now = get_tick_ms();
        self.app.fullscreen_hidden = false;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNA);
        }
        match code {
            1 => {
                // Volume HUD + animated rolling digit sweep
                let cur = self.app.volume.level;
                let next = if cur > 0.72 { 0.28 } else { (cur + 0.22).min(0.96) };
                self.app.volume.level = next;
                self.app.volume.muted = false;
                self.app.volume_bar_t.set_target(next);
                self.app.show_hud(HudKind::Volume, 2600);
                self.app.set_status(format!("Test Lab: Volume HUD → {:.0}%", next * 100.0));
            }
            2 => {
                // Mute shake HUD
                self.app.mute_shake_t.snap(0.0);
                self.app.mute_shake_t.velocity = 16.0;
                self.app.mute_shake_t.set_target(0.0);
                self.app.volume.muted = !self.app.volume.muted;
                self.app.show_hud(HudKind::Volume, 2400);
                self.app.set_status("Test Lab: Mute Shake HUD");
            }
            3 => {
                // Brightness sweep HUD
                let next_b = if self.app.brightness_level > 70 { 42 } else { 88 };
                self.app.brightness_level = next_b;
                self.app.brightness_bar_t.set_target(next_b as f32 / 100.0);
                self.app.show_hud(HudKind::Brightness, 2400);
                self.app.set_status(format!("Test Lab: Brightness HUD → {next_b}%"));
            }
            4 => {
                // Keyboard Language Switch (AR <-> EN)
                self.app.kbd_prev_short = self.app.kbd_short.clone();
                if self.app.kbd_short == "EN" {
                    self.app.kbd_short = "AR".into();
                    self.app.kbd_full = "Arabic (Egypt)".into();
                } else {
                    self.app.kbd_short = "EN".into();
                    self.app.kbd_full = "English (US)".into();
                }
                self.app.kbd_flip_t.snap(0.0);
                self.app.kbd_flip_t.set_target(1.0);
                self.app.show_hud(HudKind::KeyboardLayout, 2600);
            }
            5 => {
                // Caps Lock HUD
                self.app.caps_lock_on = !self.app.caps_lock_on;
                self.app.show_hud(HudKind::CapsLock, 2200);
            }
            6 => {
                // Slide-Up + Motion Blur pill swap demo
                self.app.ocr_copied_preview = "Smooth Upward Motion-Blur Transition".into();
                self.app.hud_event_rev = self.app.hud_event_rev.wrapping_add(1);
                self.app.show_hud(HudKind::OcrCopied, 3000);
            }
            7 => {
                // Incoming Phone Clipboard toast
                let pname = self
                    .app
                    .config
                    .phone_drop
                    .paired_device
                    .as_ref()
                    .map(|d| friendly_phone_display_name(&d.phone_name))
                    .unwrap_or_else(|| "Phone".into());
                self.app.phone_notif_banner = None;
                self.app.phone_continuity_banner = Some(PhoneContinuityBanner::ClipboardText {
                    phone_name: pname,
                    preview: "Sample synced clipboard snippet from Phone".into(),
                    via_route: "Local Wi-Fi".into(),
                    expires_ms: now + 4500,
                });
                self.app.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                self.app.show_hud(HudKind::PhoneContinuity, 4500);
            }
            8 => {
                // Incoming Phone Photo/File toast
                let sample = crate::config::default_phone_drop_receive_dir().join("TestLab_Sample.png");
                let _ = crate::widgets::transform_studio::write_sample_studio_png(&sample);
                let pname = self
                    .app
                    .config
                    .phone_drop
                    .paired_device
                    .as_ref()
                    .map(|d| friendly_phone_display_name(&d.phone_name))
                    .unwrap_or_else(|| "Phone".into());
                self.app.phone_recv_banner = Some((
                    crate::widgets::phone_drop::ReceivedPhoneFile {
                        path: sample,
                        file_name: "TestLab_Sample.png".into(),
                        phone_name: pname,
                        size_bytes: 18_420,
                        via_route: "Local Wi-Fi".into(),
                    },
                    now + 5500,
                ));
                self.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                self.app.show_hud(HudKind::PhoneTransfer, 5500);
            }
            9 => {
                // USB / Phone Charging toast
                let pname = self
                    .app
                    .config
                    .phone_drop
                    .paired_device
                    .as_ref()
                    .map(|d| friendly_phone_display_name(&d.phone_name))
                    .unwrap_or_else(|| "Phone".into());
                self.app.device_event = Some(DeviceEventInfo {
                    kind: DeviceKind::WiredPhone,
                    name: pname,
                    connected: true,
                    charging: true,
                    battery_pct: self.app.phone_battery_pct.or(Some(84)),
                });
                self.app.show_hud(HudKind::DeviceEvent, 3800);
            }
            10 => {
                // Media Track Change toast
                if !self.app.media.has_session {
                    self.app.media.title = "Midnight City (Test Lab)".into();
                    self.app.media.artist = "Nens Audio Preview".into();
                }
                self.app.show_hud(HudKind::TrackChange, 3200);
            }
            11 => {
                // Drag-and-Drop Overlay toggle demo
                self.app.drag_hover = !self.app.drag_hover;
                if self.app.drag_hover {
                    self.app.shelf_mode = ShelfMode::Files;
                    self.app.seg_shelf_t.snap(0.0);
                    self.app.expand_page(CarouselPage::Shelf);
                    self.app.set_status("Drag overlay active — click again for exit spring");
                } else {
                    self.app.collapsed_via_outside_click = true;
                    self.app.collapse_to_pill();
                }
            }
            12 => {
                // Floating Mouse-Jiggle Basket demo near center of active monitor
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                }
                let pname = self
                    .app
                    .config
                    .phone_drop
                    .paired_device
                    .as_ref()
                    .map(|d| friendly_phone_display_name(&d.phone_name));
                basket_window::show_basket_near_cursor(self.hwnd, pname.as_deref(), pt.x, pt.y);
            }
            13 => {
                // Transform Studio with generated sample PNG
                let sample = std::env::temp_dir().join("Nens_TestLab_Studio.png");
                if crate::widgets::transform_studio::write_sample_studio_png(&sample).is_ok() {
                    transform_window::open_with_files(
                        self.hwnd,
                        vec![sample],
                        self.app.config.transform_presets.clone(),
                    );
                }
            }
            14 => {
                // Dynamic Island drag / snap demo
                self.app.config.island_custom_x_frac = None;
                self.app.config.island_custom_y_px = None;
                self.app.droplet_y_scale.snap(1.18);
                self.app.droplet_y_scale.set_target(1.0);
                self.app.wake_collapsed();
                self.app.set_status("Island snapped to top-center (drag any spot to move)");
            }
            15 => {
                // Eyes / Idle animation trigger
                self.app.hud_kind = None;
                self.app.active_notification = None;
                self.app.trigger_eyes_peek(now);
            }
            16 => {
                // Clipboard OCR test (sample EN+AR PNG)
                let sample = std::env::temp_dir().join("Nens_OCR_Test.png");
                if crate::widgets::transform_studio::write_sample_studio_png(&sample).is_ok() {
                    if let Ok(bytes) = std::fs::read(&sample) {
                        ocr::spawn_offline_ocr_image_bytes(self.hwnd.0 as usize, bytes);
                        self.app.set_status("Running Test Lab OCR...");
                    }
                }
            }
            17 => {
                // Rich URL Preview test
                let url = "https://github.com/rust-lang/rust".to_string();
                let id = self.app.clipboard_history.push_url_entry(&url);
                crate::widgets::clipboard_history::spawn_fetch_url_preview(
                    self.hwnd.0 as usize,
                    id,
                    url.clone(),
                );
                self.app.shelf_mode = ShelfMode::Clipboard;
                self.app.seg_shelf_t.snap(1.0);
                self.app.expand_page(CarouselPage::Shelf);
                self.app.set_status(format!("Fetching rich URL preview: {url}"));
            }
            18 => {
                // Connected Phone Ping & Latency
                if let Some(dev) = self.app.config.phone_drop.paired_device.clone() {
                    spawn_probe_phone_status(
                        self.hwnd,
                        dev,
                        self.app.config.phone_drop.pair_token.clone(),
                        self.app.phone_pair_mailbox.clone(),
                    );
                    self.app.set_status("Pinging paired phone...");
                } else {
                    self.app.set_status("No phone paired — scan QR in Phone Drop");
                }
            }
            19 => {
                // DXGI Screen Stream health
                let (_ok, backend, mons) = crate::widgets::screen_stream::probe_dxgi_health();
                let active = crate::widgets::screen_stream::active_stream_count();
                self.app.set_status(format!(
                    "Screen Stream: {backend} · {mons} monitor(s) · {active} active"
                ));
            }
            20 => {
                // Lightshot Smart Snip & Annotate overlay
                snip::start_screen_snip(self.hwnd);
                return;
            }
            21 => {
                // Instant Floating Translator (AR <-> EN) pill
                self.app.start_instant_translate(
                    self.hwnd,
                    "Hello! Welcome to Nens AI Workspace.".to_string(),
                );
            }
            22 => {
                // Smart Shelf Auto-Clean prune check
                let ttl = self.app.config.shelf_auto_clean_mins;
                let now_s = crate::widgets::shelf::current_epoch_secs();
                let removed = self.app.shelf.prune_expired(ttl, now_s);
                self.app.shelf_mode = ShelfMode::Files;
                self.app.expand_page(CarouselPage::Shelf);
                if ttl == 0 {
                    self.app.set_status("Shelf Auto-Clean is Off (enable in Settings -> Shelf)");
                } else {
                    self.app.set_status(format!("Shelf Auto-Clean ({ttl}m): removed {removed} temporary item(s)"));
                }
            }
            23 => {
                // Toggle Deep Focus Mode + Pomodoro + DND Sync
                let next = !self.app.deep_focus_active;
                self.app.expand_page(CarouselPage::Focus);
                self.app.set_deep_focus(next);
            }
            24 => {
                // Preview Video Controls (-10s/+10s & 1x/1.5x/2x) in Media Tab
                if !self.app.media.has_session {
                    self.app.media.has_session = true;
                    self.app.media.is_playing = true;
                    self.app.media.title = "YouTube Video Preview".into();
                    self.app.media.artist = "Chrome".into();
                    self.app.media.app_id = "chrome.exe".into();
                    self.app.media.duration_ms = 240_000;
                    self.app.media.position_ms = 65_000;
                    self.app.media.playback_rate = 1.5;
                }
                self.app.media.is_video = true;
                self.app.expand_page(CarouselPage::Music);
                self.app.set_status("Video quick controls (-10s / +10s · 1x / 1.5x / 2x)");
            }
            25 => {
                // App-Only Resource Telemetry Rolling Odometer sweep (Nens RAM / CPU / GPU)
                self.app.config.show_telemetry_pill = true;
                self.app.system_stats = Some(crate::widgets::hud_monitors::SystemStats {
                    cpu_tenths: 24,
                    ram_mb: 64,
                    proc_gpu_tenths: 18,
                    net_down_bps: 0,
                    net_up_bps: 0,
                });
                self.app.tele_cpu_anim = 0.6;
                self.app.tele_ram_anim = 48.0;
                self.app.tele_gpu_anim = 0.4;
                self.app.set_status("Nens Telemetry odometer sweep (RAM / CPU / GPU)");
            }
            26 => {
                // Gooey Metaball Liquid Merge Pill demo
                self.app.config.gooey_liquid_merge_enabled = true;
                self.app.set_status("Gooey liquid metaball merge · ink-drop physics");
            }
            27 => {
                // Beat-Reactive Album Art Glow demo
                if !self.app.media.has_session {
                    self.app.media.has_session = true;
                    self.app.media.title = "Midnight City (Test Lab)".into();
                    self.app.media.artist = "Nens Audio Preview".into();
                }
                self.app.media.is_playing = true;
                self.app.config.beat_reactive_glow_enabled = true;
                self.app.beat_glow_env = 0.92;
                self.app.expand_page(CarouselPage::Music);
                self.app.set_status("Beat-reactive album glow · bass energy pulse");
            }
            28 => {
                // Animated Tab Micro-Icons demo
                self.app.config.animated_tab_icons_enabled = true;
                self.app.expand_page(CarouselPage::Music);
                self.app.set_status("Animated dock micro-icons active across all 7 tabs");
            }
            30 => {
                // Smart Daily Greeting + Live Weather Pill
                self.app.trigger_smart_greeting(self.hwnd);
            }
            31 => {
                // Per-Digit Rolling Odometer Volume sweep demo
                self.app.volume.level = 0.50;
                self.app.volume.muted = false;
                self.app.volume_bar_t.set_target(0.50);
                self.app.update_odometer(101, "49%", now);
                self.app.show_hud(HudKind::Volume, 2400);
                self.app.set_status("Per-digit odometer rolling · 49% -> 50%");
            }
            32 => {
                // Context Eyes: 5m Idle Sleep Mode
                self.app.config.mascot_eyes_enabled = true;
                self.app.config.mascot_context_aware_enabled = true;
                self.app.mascot_demo_sleep_until_ms = now + 5000;
                self.app.hud_kind = None;
                self.app.active_notification = None;
                self.app.trigger_eyes_peek(now);
            }
            33 => {
                // Test Detached GitHub Releases Update Pill
                self.app.available_update = Some(AvailableUpdate {
                    version_tag: "v0.69.0-preview".into(),
                    title: "Nens 0.69.0".into(),
                    html_url: "https://github.com/lithooo/Nens/releases".into(),
                    download_url: "https://github.com/lithooo/Nens/releases".into(),
                });
                self.app.update_pill_dismissed = false;
                self.app.update_pill_t.set_target(1.0);
                self.app.collapse_to_pill();
                self.app.set_status("Test Lab: Update Pill Preview");
            }
            34 => {
                // Test 3-Step First-Run Onboarding Wizard
                self.app.onboarding_active = true;
                self.app.onboarding_step = 0;
                self.app.refresh_onboarding_qr();
                self.app.expand_page(self.app.default_open_page());
                self.app.set_status("Test Lab: 3-Step Onboarding");
            }
            35 => {
                // Test Per-App Volume Mixer Drawer (WASAPI)
                self.app.app_audio_sessions = crate::widgets::audio_power::enumerate_app_audio_sessions();
                self.app.last_app_audio_poll_ms = now;
                self.app.app_volume_drawer_open = true;
                self.app.expand_page(CarouselPage::Music);
                self.app.set_status("Test Lab: Per-App Mixer");
            }
            36 => {
                // Test Multi-Sound Ambient Mixer (Rain Indoor + Fireplace + Thunder)
                self.app.config.focus_custom_audio_enabled = false;
                self.app.config.focus_mixer_active = [false; 9];
                self.app.config.focus_mixer_active[FocusSoundKind::RainIndoor.index()] = true;
                self.app.config.focus_mixer_active[FocusSoundKind::Fireplace.index()] = true;
                self.app.config.focus_mixer_active[FocusSoundKind::Thunder.index()] = true;
                self.app.config.focus_mixer_volumes[FocusSoundKind::RainIndoor.index()] = 0.72;
                self.app.config.focus_mixer_volumes[FocusSoundKind::Fireplace.index()] = 0.45;
                self.app.config.focus_mixer_volumes[FocusSoundKind::Thunder.index()] = 0.28;
                self.app.sync_focus_sound_mix();
                if !self.app.focus_sounds.is_playing() {
                    let _ = self.app.focus_sounds.start();
                }
                self.app.expand_page(CarouselPage::Focus);
                self.app.set_status("Test Lab: Cozy Storm 3-Layer Mix");
            }
            _ => {}
        }
        self.app.recompute_targets();
        self.sync_window_geometry();
        self.app.dirty = true;
    }

    pub fn sync_window_geometry(&mut self) {
        self.app.sync_webcam_activation(self.hwnd);
        self.gpu.set_font_scale(self.app.config.font_scale);
        self.gpu.set_lyrics_font_scale(self.app.config.lyrics_font_scale);

        let mon = self.app.active_monitor();
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        let scale = if dpi > 0 {
            (dpi as f32 / 96.0).clamp(1.0, 3.5)
        } else {
            self.app.dpi_scale
        };
        if (scale - self.app.dpi_scale).abs() > 0.01 {
            self.app.dpi_scale = scale;
            self.gpu
                .resize_if_needed(CANVAS_LOGICAL_W, CANVAS_LOGICAL_H, scale);
        }

        let win_w = (CANVAS_LOGICAL_W * scale).ceil() as i32;
        let win_h = (CANVAS_LOGICAL_H * scale).ceil() as i32;
        let mon_w = mon.rect.right - mon.rect.left;
        let is_island = self.app.config.shape_mode == NotchShapeMode::DynamicIsland;
        let x = if is_island {
            if let Some(xf) = self.app.config.island_custom_x_frac {
                mon.rect.left + ((mon_w - win_w) as f32 * xf.clamp(0.05, 0.95)).round() as i32
            } else {
                mon.rect.left + (mon_w - win_w) / 2
            }
        } else {
            mon.rect.left + (mon_w - win_w) / 2
        };
        let top_dip = if is_island {
            self.app
                .config
                .island_custom_y_px
                .unwrap_or_else(|| self.app.config.top_offset_px.clamp(0.0, 24.0))
        } else {
            self.app.config.top_offset_px.clamp(0.0, 24.0)
        };
        let y = mon.rect.top + (top_dip * scale).round() as i32;

        if self.last_window_pos != (x, y, win_w, win_h) {
            self.last_window_pos = (x, y, win_w, win_h);
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    win_w,
                    win_h,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        }

        if self.app.monitor_just_switched {
            self.app.monitor_just_switched = false;
            self.sync_fullscreen_visibility();
        }

        // Strict click/hit region matching the visible notch, exact thin top-edge trigger strip,
        // drag-wake strip while mouse is held, or empty 0x0 when hidden without hint / fullscreen hidden.
        let vis = self.app.visibility_t.value;
        let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };

        let new_rgn = {
            let mut rgn = if self.app.lifecycle == NotchLifecycle::Hidden && vis < 0.015 {
                if (self.app.config.top_edge_hint || lbtn_down || self.app.drag_hover) && !self.app.fullscreen_hidden {
                    let cx = CANVAS_LOGICAL_W * 0.5;
                    let half_trig = self.app.config.hidden_trigger_width_px.clamp(36.0, 180.0) * 0.5;
                    let trig_h = self.app.config.hidden_trigger_height_px.clamp(3.0, 10.0);
                    let l_px = ((cx - half_trig) * scale).floor().max(0.0) as i32;
                    let r_px = ((cx + half_trig) * scale).ceil().min(win_w as f32) as i32;
                    let h_px = (trig_h * scale).ceil().clamp(2.0, 14.0) as i32;
                    (l_px, 0, r_px, h_px)
                } else {
                    (0, 0, 0, 0)
                }
            } else {
                let center_x = CANVAS_LOGICAL_W * 0.5;
                let snap_pad = (self.app.config.snap_break_distance_px.clamp(10.0, 100.0) * 0.90 + 26.0).ceil();
                let island_x_pad = if self.app.config.shape_mode == NotchShapeMode::DynamicIsland {
                    18.0
                } else {
                    0.0
                };
                let island_y_dip = if self.app.config.shape_mode == NotchShapeMode::DynamicIsland {
                    8.0 * self.app.effective_scale() * vis.clamp(0.0, 1.0) + 28.0
                } else {
                    0.0
                };
                let pull_x_extra = snap_pad + island_x_pad;
                let pull_y_extra = snap_pad * 0.85 + island_y_dip;
                let toast_t = self.app.toast_pill_t.value.clamp(0.0, 1.0);
                let tr_t = self.app.translation_pill.pill_t.value.clamp(0.0, 1.0);
                let toast_pad_y = (if toast_t > 0.01 { 38.0 * toast_t } else { 0.0 })
                    .max(if tr_t > 0.01 { 84.0 * tr_t } else { 0.0 });
                let mut half_w = self.app.pill_w.value * 0.5 + self.app.ear_r.value + 6.0 + pull_x_extra;
                if toast_t > 0.01 {
                    half_w = half_w.max(200.0 * toast_t + 16.0);
                }
                if tr_t > 0.01 {
                    half_w = half_w.max(216.0 * tr_t + 16.0);
                }
                let split_extra = if self.app.expand_t.value < 0.15 && self.app.split_gap_t.value > 0.01 {
                    (64.0 * self.app.effective_scale() * self.app.split_gap_t.value) + 8.0
                } else {
                    0.0
                };
                let l_px = ((center_x - half_w) * scale).floor().max(0.0) as i32;
                let r_px = ((center_x + half_w + split_extra) * scale).ceil().min(win_w as f32) as i32;
                let pour_drop_boost = if self.app.visibility_t.value < 0.98
                    && self.app.lifecycle != NotchLifecycle::Expanded
                {
                    1.28
                } else {
                    1.0
                };
                let visible_h = (self.app.pill_h.value
                    * self.app.droplet_y_scale.value.max(1.0)
                    * pour_drop_boost
                    + pull_y_extra
                    + toast_pad_y
                    + 8.0)
                    * scale;
                let b_px = visible_h.ceil().clamp(2.0, win_h as f32) as i32;
                (l_px, 0, r_px, b_px)
            };

            if !self.app.fullscreen_hidden
                && self.app.lifecycle != NotchLifecycle::Hidden
                && self.app.lifecycle != NotchLifecycle::EyesPeek
                && vis >= 0.015
                && (self.app.side_rec.vis_t.value > 0.015
                    || self.app.side_focus.vis_t.value > 0.015
                    || self.app.side_rec_active()
                    || self.app.side_focus_active())
            {
                let mut isl_l = i32::MAX;
                let mut isl_r = 0i32;
                let mut isl_b = 0i32;
                for bounds in [
                    self.app.side_rec.base_bounds_dip,
                    self.app.side_focus.base_bounds_dip,
                ]
                .into_iter()
                .flatten()
                {
                    isl_l = isl_l.min(((bounds.0 - 24.0) * scale).floor().max(0.0) as i32);
                    isl_r = isl_r.max(((bounds.2 + 24.0) * scale).ceil().min(win_w as f32) as i32);
                    isl_b = isl_b.max(((bounds.3 + 24.0) * scale).ceil().min(win_h as f32) as i32);
                }
                if isl_r > 0 {
                    rgn.0 = rgn.0.min(isl_l);
                    rgn.2 = rgn.2.max(isl_r);
                    rgn.3 = rgn.3.max(isl_b);
                } else {
                    // Ensure newly spawned left/right side island can paint its very first frame
                    rgn.0 = 0;
                    rgn.2 = win_w;
                    rgn.3 = rgn.3.max((100.0 * scale).ceil() as i32);
                }
            }
            rgn
        };

        if self.last_rgn_px != new_rgn {
            self.last_rgn_px = new_rgn;
            unsafe {
                let hrgn = CreateRectRgn(new_rgn.0, new_rgn.1, new_rgn.2, new_rgn.3);
                if !hrgn.is_invalid() && SetWindowRgn(self.hwnd, Some(hrgn), false) == 0 {
                    let _ = DeleteObject(hrgn.into());
                }
            }
        }

        update_notch_screen_bounds(
            self.hwnd,
            x + new_rgn.0,
            y + new_rgn.1,
            x + new_rgn.2,
            y + new_rgn.3,
        );
        let should_hook = self.app.lifecycle == NotchLifecycle::Expanded
            && !self.app.pinned
            && !snip::is_snip_active();
        if self.last_hook_enabled != Some(should_hook) {
            self.last_hook_enabled = Some(should_hook);
            set_outside_click_hook_enabled(self.hwnd, should_hook);
        }
    }

    pub fn sync_fullscreen_visibility(&mut self) {
        if !self.app.config.hide_in_fullscreen
            || self.app.pinned
            || self.app.lifecycle == NotchLifecycle::Expanded
            || self.typing_active
        {
            if self.app.fullscreen_hidden {
                self.app.fullscreen_hidden = false;
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                }
            }
            return;
        }

        let mon = self.app.active_monitor().rect;
        let should_hide = is_fullscreen_covering_monitor(self.hwnd, mon);
        if should_hide != self.app.fullscreen_hidden {
            self.app.fullscreen_hidden = should_hide;
            logger::event(&format!(
                "Fullscreen visibility change: fullscreen_hidden={should_hide}"
            ));
            unsafe {
                if should_hide {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                } else {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    self.app.dirty = true;
                }
            }
        }
    }

    pub fn handle_action(&mut self, action: UiAction) {
        let wants_focus = self.app.execute_action(self.hwnd, action);
        if wants_focus {
            self.focus_for_typing(true);
        } else if self.app.focused_field == FocusedField::None {
            self.focus_for_typing(false);
        }
        self.sync_window_geometry();
    }

    pub fn sync_click_through(&mut self, pt: POINT) {
        let scale = self.app.dpi_scale.max(1.0);
        let lx = (pt.x - self.last_window_pos.0) as f32 / scale;
        let ly = (pt.y - self.last_window_pos.1) as f32 / scale;
        let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        let inside_base = is_point_inside_base_notch(&self.app, lx, ly, lbtn_down);
        let active_drag = self.app.dragging_volume
            || self.app.dragging_seek
            || self.app.dragging_preview_seek
            || self.app.dragging_preview_vol
            || self.app.dragging_focus_vol
            || self.dragging_focus_mix_sound.is_some()
            || self.dragging_app_vol_pid.is_some()
            || self.app.ai_selecting
            || self.island_dragging.is_some()
            || self.app.notch_resizing
            || self.app.drag_hover
            || self.app.ai_editor.dragging;
        let want_click_through = !inside_base && !active_drag;
        if want_click_through != self.click_through_active {
            unsafe {
                let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
                let next = if want_click_through {
                    ex | WS_EX_TRANSPARENT.0
                } else {
                    ex & !WS_EX_TRANSPARENT.0
                };
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next as isize);
            }
            self.click_through_active = want_click_through;
        }
    }

    pub fn sample_cursor_for_edge_pull(&mut self) {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt).is_ok() } {
            self.sync_click_through(pt);
            let scale = self.app.dpi_scale.max(1.0);
            let lx = (pt.x - self.last_window_pos.0) as f32 / scale;
            let ly = (pt.y - self.last_window_pos.1) as f32 / scale;
            self.app.update_side_islands_cursor(lx, ly);
            if matches!(
                self.app.lifecycle,
                NotchLifecycle::Hidden | NotchLifecycle::EyesPeek
            ) {
                return;
            }
            self.app.update_localized_edge_pull(lx, ly);
        }
    }

    pub fn poll_cursor_and_smart_huds(&mut self, now: u64) {
        self.poll_tick_count += 1;
        if self.app.config.mascot_eyes_enabled
            && self.app.config.mascot_context_aware_enabled
            && self.poll_tick_count % 5 == 0
        {
            self.app.pc_idle_ms = query_system_idle_ms();
        }

        // 1. Check physical cursor position vs top-center trigger edge / visible notch bounds
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt).is_ok() } {
            self.sync_click_through(pt);
            // Optional Follow Active Monitor (sustained 220ms hover hysteresis -> droplet transition)
            if self.app.config.follow_active_monitor
                && self.app.monitors.len() > 1
                && matches!(self.app.monitor_switch_phase, MonitorSwitchPhase::Idle)
                && !self.app.pinned
                && !self.typing_active
                && !self.app.voice_visual.active
                && !self.app.drag_hover
            {
                let cursor_mon = self.app.monitors.iter().position(|m| {
                    pt.x >= m.rect.left
                        && pt.x < m.rect.right
                        && pt.y >= m.rect.top
                        && pt.y < m.rect.bottom
                });
                if let Some(cm) = cursor_mon {
                    if cm != self.app.config.monitor_index {
                        match self.app.monitor_candidate {
                            Some((prev_m, since)) if prev_m == cm => {
                                if now.saturating_sub(since) >= 220 {
                                    self.app.monitor_candidate = None;
                                    self.app.begin_monitor_switch(cm);
                                    self.sync_window_geometry();
                                }
                            }
                            _ => {
                                self.app.monitor_candidate = Some((cm, now));
                            }
                        }
                    } else {
                        self.app.monitor_candidate = None;
                    }
                }
            }

            let mon = self.app.active_monitor().rect;
            let mon_cx = mon.left + (mon.right - mon.left) / 2;
            let scale = self.app.dpi_scale;

            if !self.app.fullscreen_hidden
                && matches!(self.app.monitor_switch_phase, MonitorSwitchPhase::Idle)
            {
                let dpi = self.app.dpi_scale.max(1.0);
                let any_btn_down = is_any_mouse_button_down();
                if self.app.lifecycle == NotchLifecycle::Hidden && any_btn_down != self.prev_lbtn_for_drop_wake {
                    self.prev_lbtn_for_drop_wake = any_btn_down;
                    self.sync_window_geometry();
                }

                // Floating Mouse-Jiggle File Basket detection while dragging with left mouse button
                let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                let in_win_bounds = pt.x >= self.last_window_pos.0
                    && pt.x <= self.last_window_pos.0 + self.last_window_pos.2
                    && pt.y >= self.last_window_pos.1
                    && pt.y <= self.last_window_pos.1 + self.last_window_pos.3
                    && self.app.mouse_inside_notch;
                if lbtn_down && !in_win_bounds && self.island_dragging.is_none() && self.app.pressed_control_id.is_none() {
                    self.jiggle_samples.push((pt.x, pt.y, now));
                    self.jiggle_samples.retain(|&(_, _, t)| now.saturating_sub(t) <= 440);
                    if self.jiggle_samples.len() >= 6
                        && !basket_window::is_basket_open()
                        && now.saturating_sub(self.jiggle_last_pop_ms) > 1000
                    {
                        let mut dir = 0i32;
                        let mut reversals = 0u32;
                        let mut min_y = i32::MAX;
                        let mut max_y = i32::MIN;
                        let mut total_dx = 0i32;
                        let mut last_x = self.jiggle_samples[0].0;
                        for &(sx, sy, _) in &self.jiggle_samples {
                            min_y = min_y.min(sy);
                            max_y = max_y.max(sy);
                            let dx = sx - last_x;
                            if dx.abs() >= 14 {
                                total_dx += dx.abs();
                                let sgn = dx.signum();
                                if dir != 0 && sgn != dir {
                                    reversals += 1;
                                }
                                dir = sgn;
                                last_x = sx;
                            }
                        }
                        if reversals >= 3 && total_dx >= 110 && (max_y - min_y) <= 100 {
                            self.jiggle_last_pop_ms = now;
                            self.jiggle_samples.clear();
                            let p_name = self
                                .app
                                .config
                                .phone_drop
                                .paired_device
                                .as_ref()
                                .map(|d| crate::widgets::phone_drop::friendly_phone_display_name(&d.phone_name));
                            basket_window::show_basket_near_cursor(
                                self.hwnd,
                                p_name.as_deref(),
                                pt.x,
                                pt.y,
                            );
                        }
                    }
                } else if !self.jiggle_samples.is_empty() {
                    self.jiggle_samples.clear();
                }

                let half_trig_w = (self.app.config.hidden_trigger_width_px.clamp(36.0, 180.0) * 0.5 * dpi).round() as i32;
                let trig_h = (self.app.config.hidden_trigger_height_px.clamp(3.0, 10.0) * dpi).ceil() as i32;
                let top_y = self.last_window_pos.1;
                let in_top_trigger = pt.x >= mon_cx - half_trig_w
                    && pt.x <= mon_cx + half_trig_w
                    && pt.y >= top_y
                    && pt.y <= top_y + trig_h;

                // Instantaneous physical cursor speed (screen px/ms) to ignore rapid pass-through sweeps
                let speed_px_per_ms = if let Some((px0, py0, t0)) = self.last_cursor_sample {
                    let dt = now.saturating_sub(t0).max(1) as f32;
                    let dist = (((pt.x - px0) as f32).hypot((pt.y - py0) as f32)) / scale.max(1.0);
                    dist / dt
                } else {
                    0.0
                };
                self.last_cursor_sample = Some((pt.x, pt.y, now));
                let fast_sweep = speed_px_per_ms > 0.85;

                let win_x = self.last_window_pos.0;
                let win_y = self.last_window_pos.1;
                let side_lx = (pt.x - win_x) as f32 / dpi;
                let side_ly = (pt.y - win_y) as f32 / dpi;
                self.app.update_side_islands_cursor(side_lx, side_ly);

                if self.app.lifecycle == NotchLifecycle::Hidden {
                    if any_btn_down && !self.app.drag_hover {
                        // Never open while dragging tabs/windows or holding mouse buttons
                        self.hover_trigger_since = None;
                    } else if in_top_trigger && !fast_sweep {
                        let delay_ms = self.app.config.hover_open_delay_ms.min(800) as u64;
                        let ready = if delay_ms == 0 {
                            true
                        } else {
                            let since = *self.hover_trigger_since.get_or_insert(now);
                            now.saturating_sub(since) >= delay_ms
                        };
                        if ready {
                            self.hover_trigger_since = None;
                            let win_x = self.last_window_pos.0;
                            let win_y = self.last_window_pos.1;
                            self.app.cursor_pos = (
                                (pt.x - win_x) as f32 / scale,
                                (pt.y - win_y) as f32 / scale,
                            );
                            self.app.mouse_inside_notch = true;
                            self.app.hovered = true;
                            self.app.wake_collapsed();
                            self.sync_window_geometry();
                        }
                    } else {
                        self.hover_trigger_since = None;
                    }
                } else {
                    self.hover_trigger_since = None;
                    let win_x = self.last_window_pos.0;
                    let win_y = self.last_window_pos.1;
                    let lx = (pt.x - win_x) as f32 / dpi;
                    let ly = (pt.y - win_y) as f32 / dpi;
                    let (bx, _by, bw, bh) = self.app.last_pill_bounds;
                    let top_dip = self.app.notch_top_y_dip / self.app.effective_scale().max(0.5);
                    let pad = if self.app.lifecycle == NotchLifecycle::Expanded { 5.0 } else { 4.0 };
                    let inside = bw > 4.0
                        && lx >= bx - pad
                        && lx <= bx + bw + pad
                        && ly >= top_dip - 2.0
                        && ly <= top_dip + bh + pad;

                    self.app.update_localized_edge_pull(lx, ly);
                    if self.app.edge_approach_active || self.app.edge_pull_engaged || !self.app.edge_bulge_x.is_settled() || !self.app.edge_bulge_y.is_settled() {
                        self.app.dirty = true;
                    }

                    if inside != self.app.mouse_inside_notch {
                        self.app.mouse_inside_notch = inside;
                        self.app.hovered = inside;
                        if inside {
                            self.app.cursor_pos = (lx, ly);
                            if self.app.lifecycle == NotchLifecycle::EyesPeek && (!any_btn_down || self.app.drag_hover) {
                                self.app.wake_collapsed();
                                self.sync_window_geometry();
                            }
                        }
                        self.app.recompute_targets();
                        self.app.dirty = true;
                    }
                }
            }
        }

        // 2. Lightweight Smart HUD Checks (Caps Lock, Keyboard Layout) + Async Luminance Readout
        if let Some(caps) = self.hud_monitors.poll_caps_changed() {
            self.app.caps_lock_on = caps;
            logger::event(&format!("Caps Lock state changed: on={caps}"));
            self.app.show_hud(HudKind::CapsLock, 1800);
            self.sync_window_geometry();
        }
        if let Some(kbd) = self.hud_monitors.poll_keyboard_layout_changed() {
            let changed_from = self.app.kbd_short.clone();
            self.app.kbd_prev_short = changed_from.clone();
            self.app.kbd_short = kbd.short.clone();
            self.app.kbd_full = kbd.full.clone();
            if self.app.config.motion_preset != crate::config::MotionPreset::ReducedMotion {
                self.app.kbd_flip_t.snap(0.0);
                self.app.kbd_flip_t.set_target(1.0);
            } else {
                self.app.kbd_flip_t.snap(1.0);
            }
            logger::event(&format!(
                "Keyboard layout changed: {} -> {} ({})",
                changed_from, kbd.short, kbd.full
            ));
            self.app.show_hud(HudKind::KeyboardLayout, 2000);
            self.sync_window_geometry();
        }
        if self.poll_tick_count % 5 == 0 {
            if let Some(br) = self.hud_monitors.poll_brightness_changed() {
                self.app.brightness_level = br;
                logger::event(&format!("Display brightness changed: {br}%"));
                self.app.show_hud(HudKind::Brightness, 2000);
                self.sync_window_geometry();
            }
        }
        if self.poll_tick_count % 6 == 0 {
            let fg = unsafe { GetForegroundWindow() };
            if !fg.0.is_null() && fg != self.hwnd {
                self.app.prev_foreground_hwnd = fg.0 as usize;
            }
        }

        // 3. Evaluate 3-state Auto-Collapse and Auto-Hide timers
        if self.app.evaluate_auto_hide(now) {
            self.sync_window_geometry();
        }

        // 4. Hold-to-Talk Global Dictation release detection
        if self.app.dictation_active && self.app.config.dictation_hold_mode {
            let vk = self.app.config.dictation_hotkey.vk as i32;
            let vk_down = vk != 0 && unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
            if !vk_down {
                self.app.finish_dictation(self.hwnd);
                self.sync_window_geometry();
            }
        }
    }
}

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

        let ex_style = WS_EX_NOACTIVATE
            | WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST;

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
        let gpu = GpuRenderer::new(hwnd, CANVAS_LOGICAL_W, CANVAS_LOGICAL_H, actual_scale)?;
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

        if let Err(e) = AddClipboardFormatListener(hwnd) {
            logger::warn(&format!("AddClipboardFormatListener failed: {e}"));
        } else {
            logger::info("AddClipboardFormatListener registered for Clipboard History");
        }

        let taskbar_msg = crate::win32::hooks::register_taskbar_created_msg();
        add_tray_icon(hwnd);
        let _ = register_ai_hotkey(hwnd, app.config.ai_hotkey);
        let _ = register_snip_hotkey(hwnd, app.config.snip_hotkey);
        let _ = register_ocr_hotkey(hwnd, app.config.ocr_hotkey);
        let _ = register_quick_ai_hotkey(hwnd, app.config.ai_quick_action_hotkey);
        let _ = register_recorder_hotkey(hwnd, app.config.recorder_hotkey);
        let _ = register_dictation_hotkey(hwnd, app.config.dictation_hotkey);
        let _ = register_translate_hotkey(hwnd, app.config.translate_hotkey);
        if app.config.shelf_auto_clean_mins > 0 {
            app.shelf.prune_expired(
                app.config.shelf_auto_clean_mins,
                crate::widgets::shelf::current_epoch_secs(),
            );
        }
        ocr::set_ocr_runtime_config(
            app.config.ocr_language,
            app.config.ocr_use_gemini_vision,
            app.config.ocr_vision_fallback,
            app.api_key.clone(),
        );
        if app.config.daily_glance_enabled && app.config.smart_greeting_on_wake {
            app.trigger_smart_greeting(hwnd);
        } else {
            app.maybe_trigger_daily_glance(false);
        }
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
        let _ = SetTimer(Some(hwnd), TIMER_PRAYER_TICK, 1000, None);
        let _ = SetTimer(Some(hwnd), TIMER_INTERACT_POLL, 50, None);

        let mut hud_monitors = SmartHudMonitors::new();
        hud_monitors.register_device_notifications(hwnd);

        let ctx = Rc::new(RefCell::new(WindowContext {
            hwnd,
            app,
            gpu,
            hud_monitors,
            drop_target,
            prev_foreground: None,
            typing_active: false,
            mouse_tracking: false,
            taskbar_created_msg: taskbar_msg,
            last_rgn_px: (0, 0, 0, 0),
            last_window_pos: (x, y, win_w, win_h),
            last_prayer_minute: -1,
            last_header_minute: u16::MAX,
            poll_tick_count: 0,
            last_hwheel_tick: 0,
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
            click_through_active: false,
            dragging_focus_mix_sound: None,
            dragging_app_vol_pid: None,
        }));

        CTX_TLS.with(|slot| {
            *slot.borrow_mut() = Some(ctx.clone());
        });

        ctx.borrow_mut().sync_window_geometry();
        ctx.borrow_mut().sync_fullscreen_visibility();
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

pub fn clear_tls_context() {
    CTX_TLS.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

fn with_ctx<F, R>(f: F) -> Option<R>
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
            with_ctx(|c| {
                let _ = RemoveClipboardFormatListener(hwnd);
                let _ = RevokeDragDrop(hwnd);
                c.drop_target = None;
                if let Some(mut d) = c.app.phone_drop_daemon.take() {
                    d.stop_now();
                }
                unregister_all_hotkeys(hwnd);
                remove_tray_icon(hwnd);
            });
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            let inside_base = with_ctx(|c| {
                let scale = c.app.dpi_scale.max(1.0);
                let lx = (sx - c.last_window_pos.0) as f32 / scale;
                let ly = (sy - c.last_window_pos.1) as f32 / scale;
                is_point_inside_base_notch(&c.app, lx, ly, lbtn_down)
            })
            .unwrap_or(false);
            if inside_base {
                LRESULT(HTCLIENT as isize)
            } else {
                LRESULT(HTTRANSPARENT as isize)
            }
        }
        WM_APP_OUTSIDE_CLICK => {
            with_ctx(|c| {
                if c.app.lifecycle == NotchLifecycle::Expanded
                    && !c.app.pinned
                    && !snip::is_snip_active()
                {
                    c.app.collapse_from_outside_click();
                    c.focus_for_typing_opt(false, false);
                    c.sync_window_geometry();
                }
            });
            LRESULT(0)
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_ctx(|c| {
                c.app.monitors = enumerate_monitors();
                c.app.recompute_targets();
                c.sync_window_geometry();
                c.sync_fullscreen_visibility();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE => {
            with_ctx(|c| {
                let now = get_tick_ms();
                let skip_phone_sync = std::mem::take(&mut c.app.suppress_next_auto_sync_to_phone);
                if c.app.config.clipboard_history_enabled && c.app.clipboard_history.capture_current(hwnd) {
                    if !skip_phone_sync && c.app.config.phone_drop.auto_sync_clipboard_to_phone {
                        if let Some(dev) = c.app.config.phone_drop.paired_device.clone() {
                            if let Some(newest) = c.app.clipboard_history.items.iter().find(|e| !e.pinned).cloned() {
                                let tok = c.app.config.phone_drop.pair_token.clone();
                                match newest.payload {
                                    crate::widgets::clipboard_history::ClipboardPayload::Text(t) => {
                                        if c.app.is_suppressed_remote_clip_text(&t, now) {
                                            logger::info("[continuity] suppressed echo/binary text clipboard sync");
                                        } else {
                                            spawn_send_clipboard_text_to_phone(
                                                c.hwnd,
                                                dev,
                                                tok,
                                                t,
                                                c.app.phone_continuity_mailbox.clone(),
                                                true,
                                            );
                                        }
                                    }
                                    crate::widgets::clipboard_history::ClipboardPayload::Image(img)
                                        if img.bytes.len() <= 4 * 1024 * 1024 =>
                                    {
                                        if c.app.is_suppressed_remote_clip_image(&img.bytes, now) {
                                            logger::info("[continuity] suppressed echo image clipboard sync");
                                        } else {
                                            spawn_send_clipboard_image_to_phone(
                                                c.hwnd,
                                                dev,
                                                tok,
                                                img.label,
                                                img.bytes,
                                                c.app.phone_continuity_mailbox.clone(),
                                                true,
                                            );
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    if c.app.lifecycle == NotchLifecycle::Expanded
                        && c.app.active_page == CarouselPage::Shelf
                    {
                        c.app.dirty = true;
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let drag_launch = with_ctx(|c| {
                if !c.mouse_tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut tme).is_ok() {
                        c.mouse_tracking = true;
                    }
                }
                if c.app.lifecycle == NotchLifecycle::Hidden {
                    // Never wake immediately inside WM_MOUSEMOVE: enforce thin-line dwell & drag-suppression
                    let x = x_px / c.app.dpi_scale;
                    let y = y_px / c.app.dpi_scale;
                    c.app.cursor_pos = (x, y);
                    c.app.update_side_islands_cursor(x, y);
                    let new_hov = c.app.hit_targets.iter().rev().find(|t| t.contains(x, y)).map(|t| t.control_id);
                    if new_hov != c.app.hovered_control_id {
                        c.app.hovered_control_id = new_hov;
                        c.app.dirty = true;
                    }
                    return None;
                }

                let x = x_px / c.app.dpi_scale;
                let y = y_px / c.app.dpi_scale;
                c.app.cursor_pos = (x, y);
                c.app.mouse_inside_notch = true;
                c.app.mouse_left_expanded_at = None;
                c.app.mascot_eyes.last_activity_ms = get_tick_ms();
                c.app.update_side_islands_cursor(x, y);
                c.app.update_collapsed_hover_pull(x, y);
                if c.app.edge_pull_engaged || c.app.edge_approach_active {
                    c.app.dirty = true;
                }

                // Hover detection for bottom Morphing Liquid Icon Dock & Inline Music Volume Capsule
                let dock_hit = c.app.dock_bounds_dip.is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b);
                if dock_hit != c.app.dock_hover {
                    c.app.dock_hover = dock_hit;
                    c.app.recompute_targets();
                    c.app.dirty = true;
                } else if dock_hit || c.app.dock_t.value > 0.02 {
                    // Smooth macOS Dock cursor magnification updates cleanly while gliding over icons
                    c.app.dirty = true;
                }

                let spk_id = crate::app::action_control_id(&UiAction::ToggleVolumePopover);
                let over_vol_btn = c.app.hit_targets.iter().any(|t| t.control_id == spk_id && t.contains(x, y));
                let over_vol_pop = c.app.vol_popover_bounds_dip.is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b);
                let want_vol_hov = over_vol_btn || over_vol_pop;
                if want_vol_hov != c.app.vol_popover_hover {
                    c.app.vol_popover_hover = want_vol_hov;
                    c.app.recompute_targets();
                    c.app.dirty = true;
                }
                if !want_vol_hov && c.app.vol_popover_open && !c.app.dragging_volume {
                    c.app.vol_popover_open = false;
                    c.app.recompute_targets();
                    c.app.dirty = true;
                }

                let new_hov = c.app.hit_targets.iter().rev().find(|t| t.contains(x, y)).map(|t| t.control_id);
                if new_hov != c.app.hovered_control_id {
                    c.app.hovered_control_id = new_hov;
                    c.app.dirty = true;
                }
                let new_shelf_hov = c
                    .app
                    .shelf_card_bounds_dip
                    .iter()
                    .rev()
                    .find(|&&(_, l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
                    .map(|&(k, ..)| k);
                if new_shelf_hov != c.app.hovered_shelf_key {
                    c.app.hovered_shelf_key = new_shelf_hov;
                    c.app.dirty = true;
                }

                if c.app.lifecycle == NotchLifecycle::EyesPeek {
                    if !is_any_mouse_button_down() || c.app.drag_hover {
                        c.app.wake_collapsed();
                    }
                } else if !c.app.hovered {
                    c.app.hovered = true;
                    c.app.recompute_targets();
                    c.app.dirty = true;
                }

                if c.app.notch_resizing {
                    let dy = y - c.app.notch_resize_start_y;
                    let base_h = match c.app.config.expanded_size_preset {
                        ExpandedSizePreset::Compact => 288.0_f32,
                        ExpandedSizePreset::Standard => 340.0_f32,
                        ExpandedSizePreset::Spacious => 404.0_f32,
                    };
                    let eff_h = base_h + dy;
                    let next_preset = if eff_h < 314.0 {
                        ExpandedSizePreset::Compact
                    } else if eff_h < 372.0 {
                        ExpandedSizePreset::Standard
                    } else {
                        ExpandedSizePreset::Spacious
                    };
                    if c.app.notch_resize_preview_preset != Some(next_preset) {
                        c.app.notch_resize_preview_preset = Some(next_preset);
                        c.app.recompute_targets();
                        c.sync_window_geometry();
                    }
                    c.app.dirty = true;
                    return None;
                }

                if let Some((sx0, sy0, xf0, yp0, moved)) = c.island_dragging {
                    let mut pt = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut pt);
                    }
                    let dist = ((pt.x - sx0) as f32).hypot((pt.y - sy0) as f32);
                    if moved || dist > 5.0 {
                        let mon = c.app.active_monitor();
                        let scale = c.app.dpi_scale.max(1.0);
                        let mon_w = (mon.rect.right - mon.rect.left).max(400) as f32;
                        let mon_h = (mon.rect.bottom - mon.rect.top).max(300) as f32;
                        let win_w = (CANVAS_LOGICAL_W * scale).ceil();
                        let travel_w = (mon_w - win_w).max(1.0);
                        let next_xf = (xf0 + (pt.x - sx0) as f32 / travel_w).clamp(0.05, 0.95);
                        let next_yp = (yp0 + (pt.y - sy0) as f32 / scale).clamp(0.0, (mon_h / scale) - 90.0);
                        // Gentle magnetic snap back to top-center
                        let center_dx = (next_xf - 0.5) * travel_w;
                        let center_dy = (next_yp - c.app.config.top_offset_px).abs() * scale;
                        if center_dx.abs() < 28.0 && center_dy < 28.0 {
                            c.app.config.island_custom_x_frac = None;
                            c.app.config.island_custom_y_px = None;
                        } else {
                            c.app.config.island_custom_x_frac = Some(next_xf);
                            c.app.config.island_custom_y_px = Some(next_yp);
                        }
                        c.island_dragging = Some((sx0, sy0, xf0, yp0, true));
                        c.sync_window_geometry();
                        c.app.dirty = true;
                        return None;
                    }
                }

                if c.app.ai_editor.dragging && c.app.focused_field == FocusedField::AiPrompt {
                    if let Some(byte_pos) = c.hit_test_ai_editor(x, y) {
                        c.app.ai_editor.set_caret_from_click(byte_pos, true);
                        c.app.dirty = true;
                    }
                }

                if c.app.ai_selecting {
                    if let Some((fb, fu)) = c.hit_test_ai_response(x, y) {
                        if let Some(ref mut sel) = c.app.ai_selection {
                            sel.focus_block = fb;
                            sel.focus_utf16 = fu;
                            c.app.dirty = true;
                        }
                    }
                }

                if c.app.lifecycle == NotchLifecycle::Expanded
                    && c.app.active_page == CarouselPage::Music
                    && !c.app.dragging_seek
                {
                    let next_hover = c
                        .app
                        .hit_targets
                        .iter()
                        .find(|h| h.seek_drag && h.contains(x, y))
                        .map(|h| ((x - h.x) / h.w.max(1.0)).clamp(0.0, 1.0));
                    if next_hover != c.app.media_scrub_hover_frac {
                        c.app.media_scrub_hover_frac = next_hover;
                        c.app.media_scrub_hover_x = x;
                        c.app.dirty = true;
                    } else if next_hover.is_some() && (c.app.media_scrub_hover_x - x).abs() > 1.0 {
                        c.app.media_scrub_hover_x = x;
                        c.app.dirty = true;
                    }
                } else if c.app.media_scrub_hover_frac.take().is_some() {
                    c.app.dirty = true;
                }

                if let Some(snd) = c.dragging_focus_mix_sound {
                    if let Some(t) = c
                        .app
                        .hit_targets
                        .iter()
                        .find(|h| h.focus_mix_vol_sound == Some(snd))
                    {
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.app.config.focus_mixer_volumes[snd.index()] = ratio;
                        c.app.focus_sounds.set_mix(
                            &c.app.config.focus_mixer_active,
                            &c.app.config.focus_mixer_volumes,
                        );
                        c.app.dirty = true;
                    }
                }

                if let Some(pid) = c.dragging_app_vol_pid {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.app_vol_pid == Some(pid)) {
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        let pct = (ratio * 100.0).round() as u32;
                        if let Ok((actual_v, actual_m)) =
                            crate::widgets::audio_power::set_app_audio_volume(pid, Some(pct), Some(false))
                        {
                            if let Some(ses) = c.app.app_audio_sessions.iter_mut().find(|a| a.pid == pid) {
                                ses.volume_pct = actual_v;
                                ses.muted = actual_m;
                            }
                        }
                        c.app.dirty = true;
                    }
                }

                if c.app.dragging_volume {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.volume_drag) {
                        let raw = (x - t.x) / t.w.max(1.0);
                        c.app.vol_rubber_band = if raw < 0.0 {
                            (raw * 0.25).max(-0.14)
                        } else if raw > 1.0 {
                            ((raw - 1.0) * 0.25).min(0.14)
                        } else {
                            0.0
                        };
                        c.handle_action(UiAction::SetVolumeRatio(raw.clamp(0.0, 1.0)));
                    }
                }

                if c.app.dragging_seek {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.seek_drag) {
                        let raw = (x - t.x) / t.w.max(1.0);
                        c.app.seek_rubber_band = if raw < 0.0 {
                            (raw * 0.25).max(-0.14)
                        } else if raw > 1.0 {
                            ((raw - 1.0) * 0.25).min(0.14)
                        } else {
                            0.0
                        };
                        let ratio = raw.clamp(0.0, 1.0);
                        c.app.seek_preview_ratio = Some(ratio);
                        c.app.dirty = true;
                    }
                }

                if c.app.dragging_preview_seek {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.preview_seek_drag) {
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::LightboxPreviewSeekRatio(ratio));
                    }
                }

                if c.app.dragging_preview_vol {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.preview_vol_drag) {
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::LightboxPreviewVolRatio(ratio));
                    }
                }

                if c.app.dragging_focus_vol {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.focus_vol_drag) {
                        let raw = (x - t.x) / t.w.max(1.0);
                        c.app.focus_vol_rubber_band = if raw < 0.0 {
                            (raw * 0.25).max(-0.14)
                        } else if raw > 1.0 {
                            ((raw - 1.0) * 0.25).min(0.14)
                        } else {
                            0.0
                        };
                        c.handle_action(UiAction::FocusSetVolume(raw.clamp(0.0, 1.0)));
                    }
                }

                if let Some((idx, sx, sy)) = c.app.pressed_shelf_drag {
                    if (x - sx).hypot(y - sy) >= 6.0 {
                        c.app.pressed_shelf_drag = None;
                        return c.app.shelf.items.get(idx).map(|item| item.path.clone());
                    }
                }
                if let Some((pid, pname, sx, sy)) = c.app.pressed_phone_photo_drag.clone() {
                    if (x - sx).hypot(y - sy) >= 6.0 {
                        c.app.pressed_phone_photo_drag = None;
                        if let Some(dev) = c.app.config.phone_drop.paired_device.clone() {
                            let tok = c.app.config.phone_drop.pair_token.clone();
                            if let Ok(path) = download_phone_photo_cached(&dev, &tok, pid, &pname) {
                                return Some(path);
                            }
                        }
                    }
                }
                None
            })
            .flatten();

            if let Some(path) = drag_launch {
                begin_file_drag_out(vec![path]);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with_ctx(|c| {
                c.mouse_tracking = false;
                c.app.mouse_inside_notch = false;
                c.app.hovered = false;
                c.app.dock_hover = false;
                c.app.vol_popover_hover = false;
                c.app.vol_popover_open = false;
                c.app.hover_edge_pull_x.set_target(0.0);
                c.app.hover_edge_pull_y.set_target(0.0);
                if !c.app.edge_pull_engaged {
                    c.app.release_edge_pull(true);
                }
                c.app.hovered_control_id = None;
                c.app.hovered_shelf_key = None;
                c.app.pressed_control_id = None;
                c.app.dragging_volume = false;
                c.app.dragging_seek = false;
                c.app.dragging_preview_seek = false;
                c.app.dragging_preview_vol = false;
                c.app.dragging_focus_vol = false;
                c.dragging_focus_mix_sound = None;
                c.dragging_app_vol_pid = None;
                c.app.ai_selecting = false;
                c.app.media_scrub_hover_frac = None;
                c.app.seek_preview_ratio = None;
                c.app.pressed_shelf_drag = None;
                c.app.pressed_phone_photo_drag = None;
                c.app.cursor_pos = (-1.0, -1.0);
                c.app.recompute_targets();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let cursor_kind = with_ctx(|c| {
                let (x, y) = c.app.cursor_pos;
                if c.app.notch_resizing
                    || (c.app.lifecycle == NotchLifecycle::Expanded
                        && c.app.resize_grip_bounds_dip.is_some_and(|(l, t, r, b)| {
                            x >= l && x <= r && y >= t && y <= b
                        }))
                {
                    return 3;
                }
                for t in c.app.hit_targets.iter().rev() {
                    if t.contains(x, y) {
                        return match t.action {
                            UiAction::AiFocusPrompt => 2,
                            _ => 1,
                        };
                    }
                }
                0
            })
            .unwrap_or(0);
            if cursor_kind > 0 {
                let id = match cursor_kind {
                    3 => IDC_SIZENS,
                    2 => IDC_IBEAM,
                    _ => IDC_HAND,
                };
                if let Ok(hcur) = LoadCursorW(None, id) {
                    SetCursor(Some(hcur));
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_ctx(|c| {
                let x = x_px / c.app.dpi_scale;
                let y = y_px / c.app.dpi_scale;
                c.app.cursor_pos = (x, y);
                c.app.mouse_inside_notch = true;
                c.app.trigger_press_recoil(x, y);

                if c.app.lifecycle == NotchLifecycle::Expanded
                    && c.app.resize_grip_bounds_dip.is_some_and(|(l, t, r, b)| {
                        x >= l && x <= r && y >= t && y <= b
                    })
                {
                    c.app.notch_resizing = true;
                    c.app.notch_resize_start_y = y;
                    c.app.notch_resize_preview_preset = Some(c.app.config.expanded_size_preset);
                    c.app.dirty = true;
                    return;
                }

                if let Some(t) = c.app.hit_targets.iter().rev().find(|t| t.contains(x, y)).cloned()
                {
                    c.app.pressed_control_id = Some(t.control_id);
                    c.app.dirty = true;
                    if matches!(t.action, UiAction::AiFocusPrompt) {
                        let shift = unsafe { (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };
                        c.app.focused_field = FocusedField::AiPrompt;
                        if let Some(bp) = c.hit_test_ai_editor(x, y) {
                            c.app.ai_editor.set_caret_from_click(bp, shift);
                        }
                        c.app.ai_editor.dragging = true;
                        c.focus_for_typing(true);
                        return;
                    }
                    if t.volume_drag {
                        c.app.dragging_volume = true;
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::SetVolumeRatio(ratio));
                        return;
                    }
                    if t.seek_drag {
                        c.app.dragging_seek = true;
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.app.seek_preview_ratio = Some(ratio);
                        c.app.dirty = true;
                        return;
                    }
                    if t.preview_seek_drag {
                        c.app.dragging_preview_seek = true;
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::LightboxPreviewSeekRatio(ratio));
                        return;
                    }
                    if t.preview_vol_drag {
                        c.app.dragging_preview_vol = true;
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::LightboxPreviewVolRatio(ratio));
                        return;
                    }
                    if t.focus_vol_drag {
                        c.app.dragging_focus_vol = true;
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::FocusSetVolume(ratio));
                        return;
                    }
                    if let Some(snd) = t.focus_mix_vol_sound {
                        c.dragging_focus_mix_sound = Some(snd);
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.app.config.focus_mixer_volumes[snd.index()] = ratio;
                        c.app.sync_focus_sound_mix();
                        c.app.dirty = true;
                        return;
                    }
                    if let Some(pid) = t.app_vol_pid {
                        c.dragging_app_vol_pid = Some(pid);
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        let pct = (ratio * 100.0).round() as u32;
                        if let Ok((v, m)) =
                            crate::widgets::audio_power::set_app_audio_volume(pid, Some(pct), Some(false))
                        {
                            if let Some(ses) = c.app.app_audio_sessions.iter_mut().find(|a| a.pid == pid) {
                                ses.volume_pct = v;
                                ses.muted = m;
                            }
                        }
                        c.app.dirty = true;
                        return;
                    }
                    if let Some(idx) = t.shelf_drag_index {
                        c.app.pressed_shelf_drag = Some((idx, x, y));
                        return;
                    }
                    if let Some(pid) = t.phone_photo_drag_id {
                        let pname = c
                            .app
                            .phone_gallery_items
                            .iter()
                            .find(|p| p.id == pid)
                            .map(|p| p.name.clone())
                            .unwrap_or_else(|| format!("photo_{pid}.jpg"));
                        c.app.pressed_phone_photo_drag = Some((pid, pname, x, y));
                        return;
                    }
                    c.app.ai_ctx_menu_pt = None;
                } else {
                    c.app.ai_ctx_menu_pt = None;
                    if c.app.lifecycle == NotchLifecycle::Expanded
                        && c.app.active_page == CarouselPage::Ai
                        && c.app.ai_scroll_bounds_dip.is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
                    {
                        if let Some((ab, au)) = c.hit_test_ai_response(x, y) {
                            c.app.ai_selecting = true;
                            c.app.ai_selection = Some(AiTextSelection {
                                anchor_block: ab,
                                anchor_utf16: au,
                                focus_block: ab,
                                focus_utf16: au,
                            });
                            c.app.dirty = true;
                            return;
                        }
                    } else if c.app.ai_selection.take().is_some() {
                        c.app.dirty = true;
                    }
                    if c.app.config.shape_mode == NotchShapeMode::DynamicIsland
                        && c.app.lifecycle != NotchLifecycle::Hidden
                    {
                        let (bx, _by, bw, bh) = c.app.last_pill_bounds;
                        let top_dip = c.app.notch_top_y_dip / c.app.effective_scale().max(0.5);
                        if x >= bx && x <= bx + bw && y >= top_dip && y <= top_dip + bh {
                            let mut pt = POINT::default();
                            unsafe {
                                let _ = GetCursorPos(&mut pt);
                            }
                            let xf = c.app.config.island_custom_x_frac.unwrap_or(0.5);
                            let yp = c.app.config.island_custom_y_px.unwrap_or(c.app.config.top_offset_px);
                            c.island_dragging = Some((pt.x, pt.y, xf, yp, false));
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_ctx(|c| {
                if c.suppress_lbuttonup {
                    c.suppress_lbuttonup = false;
                    return;
                }
                c.app.ai_editor.dragging = false;
                if c.app.notch_resizing {
                    c.app.notch_resizing = false;
                    if let Some(p) = c.app.notch_resize_preview_preset.take() {
                        c.app.config.expanded_size_preset = p;
                        c.app.config.expanded_width_override = 0.0;
                        c.app.config.expanded_height_override = 0.0;
                        let _ = crate::config::save_config(&c.app.config);
                        let lbl = match p {
                            ExpandedSizePreset::Compact => "Compact",
                            ExpandedSizePreset::Standard => "Standard",
                            ExpandedSizePreset::Spacious => "Wide",
                        };
                        c.app.set_status(format!("Notch Size: {lbl}"));
                        c.app.recompute_targets();
                        c.sync_window_geometry();
                        c.app.dirty = true;
                    }
                    return;
                }
                if let Some((_, _, _, _, moved)) = c.island_dragging.take() {
                    if moved {
                        let _ = crate::config::save_config(&c.app.config);
                        return;
                    }
                }
                let x = x_px / c.app.dpi_scale;
                let y = y_px / c.app.dpi_scale;
                if c.app.pressed_control_id.take().is_some() {
                    c.app.dirty = true;
                }
                c.app.dragging_volume = false;
                c.app.dragging_preview_vol = false;
                if c.app.dragging_focus_vol {
                    c.app.dragging_focus_vol = false;
                    let _ = crate::config::save_config(&c.app.config);
                }
                if c.dragging_focus_mix_sound.take().is_some() {
                    let _ = crate::config::save_config(&c.app.config);
                    c.app.sync_remote_pc_status();
                }
                c.dragging_app_vol_pid = None;
                if c.app.ai_selecting {
                    c.app.ai_selecting = false;
                    if let Some(sel) = c.app.ai_selection {
                        if sel.anchor_block == sel.focus_block && sel.anchor_utf16 == sel.focus_utf16 {
                            c.app.ai_selection = None;
                        }
                    }
                    c.app.dirty = true;
                    return;
                }
                if c.app.dragging_preview_seek {
                    c.app.dragging_preview_seek = false;
                    return;
                }
                if c.app.dragging_seek {
                    c.app.dragging_seek = false;
                    let ratio = c.app.seek_preview_ratio.take().unwrap_or(0.0);
                    c.handle_action(UiAction::MediaSeekRatio(ratio));
                    return;
                }
                let pressed_idx = c.app.pressed_shelf_drag.take().map(|v| v.0);
                c.app.pressed_phone_photo_drag = None;

                if let Some(t) = c.app.hit_targets.iter().rev().find(|t| t.contains(x, y)).cloned()
                {
                    logger::event(&format!(
                        "Mouse click LBUTTONUP at ({x:.1}, {y:.1}) -> {:?}",
                        t.action
                    ));
                    if !t.volume_drag && !t.seek_drag && !t.preview_seek_drag && !t.preview_vol_drag && !t.focus_vol_drag && t.focus_mix_vol_sound.is_none() && t.app_vol_pid.is_none() {
                        let keep_focus = matches!(
                            t.action,
                            UiAction::AiFocusPrompt
                                | UiAction::ClipFocusSearch
                                | UiAction::NotificationStartReply
                                | UiAction::PhoneNotifStartReply
                                | UiAction::NotifInboxOpenReply(_)
                        );
                        if !keep_focus {
                            c.app.focused_field = FocusedField::None;
                        }
                        // Allow normal click on Shelf card (when not dragged) to open
                        let act = if pressed_idx.is_some() && t.shelf_drag_index == pressed_idx {
                            t.action
                        } else {
                            t.action
                        };
                        c.handle_action(act);
                    }
                } else {
                    if c.app.focused_field != FocusedField::None {
                        c.app.focused_field = FocusedField::None;
                        c.focus_for_typing(false);
                        c.app.dirty = true;
                    }
                    logger::event(&format!(
                        "Mouse click LBUTTONUP at ({x:.1}, {y:.1}) -> no hit target (count={})",
                        c.app.hit_targets.len()
                    ));
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_ctx(|c| {
                let x = x_px / c.app.dpi_scale;
                let y = y_px / c.app.dpi_scale;
                if c.app.lifecycle == NotchLifecycle::Expanded
                    && c.app.active_page == CarouselPage::Ai
                    && c.app.selected_ai_text().is_some()
                    && c.app.ai_scroll_bounds_dip.is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
                {
                    c.app.ai_ctx_menu_pt = Some((x, y));
                } else {
                    c.app.ai_ctx_menu_pt = None;
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_ctx(|c| {
                let x = x_px / c.app.dpi_scale;
                let y = y_px / c.app.dpi_scale;
                c.app.pressed_control_id = None;
                c.app.pressed_shelf_drag = None;
                c.app.pressed_phone_photo_drag = None;
                if let Some(t) = c
                    .app
                    .hit_targets
                    .iter()
                    .rev()
                    .find(|t| t.contains(x, y) && t.dblclick_action.is_some())
                    .cloned()
                {
                    if let Some(act) = t.dblclick_action {
                        logger::event(&format!(
                            "Mouse LBUTTONDBLCLK at ({x:.1}, {y:.1}) -> {:?}",
                            act
                        ));
                        c.suppress_lbuttonup = true;
                        c.handle_action(act);
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            with_ctx(|c| {
                let now = get_tick_ms();
                let lx = (sx - c.last_window_pos.0) as f32 / c.app.dpi_scale.max(1.0);
                let ly = (sy - c.last_window_pos.1) as f32 / c.app.dpi_scale.max(1.0);
                if ctrl_down
                    && c.app.float_lyrics_bounds_dip.is_some_and(|(l, t, r, b)| lx >= l && lx <= r && ly >= t && ly <= b)
                {
                    c.app.config.lyrics_font_scale =
                        (c.app.config.lyrics_font_scale + delta * 0.08).clamp(0.70, 1.80);
                    c.gpu.set_lyrics_font_scale(c.app.config.lyrics_font_scale);
                    let _ = crate::config::save_config(&c.app.config);
                    c.app.set_status(format!(
                        "Lyrics Size {:.0}%",
                        c.app.config.lyrics_font_scale * 100.0
                    ));
                    c.app.dirty = true;
                    return;
                }
                if c.app.lifecycle == NotchLifecycle::Expanded {
                    let (el, et, er, eb) = c.app.ai_editor.last_rect;
                    if c.app.active_page == CarouselPage::Ai
                        && c.app.ai_editor.max_scroll_y > 1.0
                        && lx >= el
                        && lx <= er
                        && ly >= et
                        && ly <= eb
                    {
                        c.app.ai_editor.scroll_by(-delta * 22.0);
                        c.app.dirty = true;
                        return;
                    }
                    match c.app.classify_wheel_zone(lx, ly, shift_down) {
                        WheelZone::Ignore => {}
                        WheelZone::ScrollLightbox => {
                            c.handle_action(UiAction::LightboxScrollDelta(-delta * 28.0));
                        }
                        WheelZone::ScrollNotifInbox => {
                            c.app.notif_inbox_scroll = (c.app.notif_inbox_scroll - delta * 26.0)
                                .clamp(0.0, c.app.notif_inbox_max_scroll);
                            c.app.dirty = true;
                        }
                        WheelZone::ScrollAppMixer => {
                            c.app.app_mixer_scroll = (c.app.app_mixer_scroll - delta * 26.0)
                                .clamp(0.0, c.app.app_mixer_max_scroll);
                            c.app.dirty = true;
                        }
                        WheelZone::ScrollFocusMixer => {
                            c.app.focus_mixer_scroll_x = (c.app.focus_mixer_scroll_x - delta * 44.0)
                                .clamp(0.0, c.app.focus_mixer_max_scroll_x);
                            c.app.dirty = true;
                        }
                        WheelZone::ScrollModelMenu => {
                            c.handle_action(UiAction::AiModelScrollDelta(-delta * 26.0));
                        }
                        WheelZone::ScrollAiChat => {
                            c.handle_action(UiAction::AiScrollDelta(-delta * 30.0));
                        }
                        WheelZone::ScrollShelfList => {
                            c.handle_action(UiAction::ShelfScrollDelta(-delta * 30.0));
                        }
                        WheelZone::ScrollLyrics => {
                            c.handle_action(UiAction::LyricsScrollDelta(-delta * 26.0));
                        }
                        WheelZone::SwitchTab => {
                            if now.saturating_sub(c.last_wheel_tab_tick) >= 150 {
                                c.last_wheel_tab_tick = now;
                                if delta > 0.0 {
                                    c.handle_action(UiAction::PrevPage);
                                } else if delta < 0.0 {
                                    c.handle_action(UiAction::NextPage);
                                }
                            }
                        }
                    }
                } else if c.app.is_hud_active(now) && c.app.hud_kind == Some(HudKind::Volume) {
                    let new_vol = (c.app.volume.level + delta * 0.04).clamp(0.0, 1.0);
                    c.handle_action(UiAction::SetVolumeRatio(new_vol));
                    c.app.show_hud(HudKind::Volume, 2200);
                }
            });
            LRESULT(0)
        }
        WM_MOUSEHWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32;
            with_ctx(|c| {
                let now = get_tick_ms();
                if c.app.lifecycle == NotchLifecycle::Expanded && now.saturating_sub(c.last_hwheel_tick) >= 220 {
                    c.last_hwheel_tick = now;
                    if delta > 0.0 {
                        c.handle_action(UiAction::NextPage);
                    } else if delta < 0.0 {
                        c.handle_action(UiAction::PrevPage);
                    }
                }
            });
            LRESULT(0)
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            if id == HOTKEY_AI_ID {
                with_ctx(|c| {
                    logger::event(&format!(
                        "Global AI hotkey triggered ({})",
                        c.app.config.ai_hotkey.display_string()
                    ));
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.app.expand_page(CarouselPage::Ai);
                    c.app.focused_field = FocusedField::AiPrompt;
                    c.sync_window_geometry();
                    c.focus_for_typing(true);
                });
            } else if id == HOTKEY_SNIP_ID {
                logger::event("Global Snip-to-AI hotkey triggered");
                snip::start_screen_snip(hwnd);
            } else if id == HOTKEY_OCR_ID {
                logger::event("Global Screen OCR hotkey triggered");
                with_ctx(|c| {
                    ocr::set_ocr_runtime_config(
                        c.app.config.ocr_language,
                        c.app.config.ocr_use_gemini_vision,
                        c.app.config.ocr_vision_fallback,
                        c.app.api_key.clone(),
                    );
                });
                snip::start_screen_snip_mode(hwnd, snip::SnipMode::Ocr);
            } else if id == HOTKEY_QUICK_AI_ID {
                logger::event("Global Instant AI Translate/Explain hotkey triggered");
                with_ctx(|c| {
                    let mut suppress = c.app.clipboard_history.suppress_next_update;
                    let captured = capture_selected_text_non_destructive(hwnd, &mut suppress);
                    c.app.clipboard_history.suppress_next_update = suppress;
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    if let Some(sel_txt) = captured {
                        c.app.run_instant_quick_ai(c.hwnd, sel_txt);
                        c.sync_window_geometry();
                        c.focus_for_typing(true);
                    } else {
                        c.app.set_status("Select text in any app first");
                        c.app.expand_page(CarouselPage::Ai);
                        c.app.focused_field = FocusedField::AiPrompt;
                        c.sync_window_geometry();
                        c.focus_for_typing(true);
                    }
                });
            } else if id == HOTKEY_RECORDER_ID {
                logger::event("Global Recorder hotkey triggered");
                with_ctx(|c| {
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.app.expand_page(CarouselPage::Record);
                    c.sync_window_geometry();
                });
            } else if id == HOTKEY_DICTATION_ID {
                logger::event("Global Voice Dictation hotkey triggered");
                with_ctx(|c| {
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    if c.app.config.dictation_hold_mode {
                        if !c.app.dictation_active && !c.app.dictation_processing {
                            c.app.start_dictation(c.hwnd);
                        }
                    } else if c.app.dictation_active {
                        c.app.finish_dictation(c.hwnd);
                    } else if !c.app.dictation_processing {
                        c.app.start_dictation(c.hwnd);
                    }
                    c.sync_window_geometry();
                });
            } else if id == HOTKEY_TRANSLATE_ID {
                logger::event("Global Instant Translator hotkey triggered");
                with_ctx(|c| {
                    let mut suppress = c.app.clipboard_history.suppress_next_update;
                    let captured = capture_selected_text_non_destructive(hwnd, &mut suppress)
                        .or_else(|| crate::util::clipboard::read_text(hwnd));
                    c.app.clipboard_history.suppress_next_update = suppress;
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    if let Some(txt) = captured {
                        c.app.start_instant_translate(c.hwnd, txt);
                    } else {
                        c.app.set_status("Copy or highlight text to translate (AR <-> EN)");
                    }
                    c.sync_window_geometry();
                });
            }
            LRESULT(0)
        }
        WM_APP_SNIP_DONE => {
            let captured = snip::take_snip_result();
            with_ctx(|c| {
                c.app.fullscreen_hidden = false;
                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                match captured {
                    Some(snip::SnipOutcome::AskAi(img)) => {
                        let lbl = img.label.clone();
                        c.app.attach_image(img);
                        c.app.set_status(format!("Snipped {lbl} — ask Gemini"));
                        c.app.expand_page(CarouselPage::Ai);
                        c.app.focused_field = FocusedField::AiPrompt;
                        c.sync_window_geometry();
                        c.focus_for_typing(true);
                    }
                    Some(snip::SnipOutcome::CopyImage(img)) => {
                        if let Err(e) = crate::util::clipboard::write_image(c.hwnd, &img) {
                            c.app.set_status(format!("Copy failed: {e}"));
                        } else {
                            c.app.set_status("Copied annotated snip to clipboard ✓");
                        }
                        c.app.dirty = true;
                        c.sync_window_geometry();
                    }
                    Some(snip::SnipOutcome::SavePng(img)) => {
                        let ts = crate::widgets::shelf::current_epoch_secs();
                        let dir = std::env::var_os("USERPROFILE")
                            .map(std::path::PathBuf::from)
                            .map(|u| {
                                let pics = u.join("Pictures").join("Nens Snips");
                                if std::fs::create_dir_all(&pics).is_ok() {
                                    pics
                                } else {
                                    u.join("Desktop")
                                }
                            })
                            .unwrap_or_else(std::env::temp_dir);
                        let file_name = format!("nens_snip_{ts}.png");
                        let dst = dir.join(&file_name);
                        match crate::util::clipboard::save_image_to_disk(&img, &dst) {
                            Ok(()) => {
                                c.app.shelf.add_paths(vec![dst]);
                                c.app.set_status(format!("Saved {file_name} + added to Shelf ✓"));
                            }
                            Err(e) => c.app.set_status(format!("Save PNG failed: {e}")),
                        }
                        c.app.dirty = true;
                        c.sync_window_geometry();
                    }
                    Some(snip::SnipOutcome::SendToPhone(img)) => {
                        let ts = crate::widgets::shelf::current_epoch_secs();
                        if let Some((dev, tok)) = c.app.require_paired_phone(c.hwnd) {
                            let pname = dev.phone_name.clone();
                            crate::widgets::phone_drop::spawn_send_clipboard_image_to_phone(
                                c.hwnd,
                                dev,
                                tok,
                                format!("nens_snip_{ts}.png"),
                                img.bytes,
                                c.app.phone_continuity_mailbox.clone(),
                                false,
                            );
                            c.app.set_status(format!("Sending snip to {pname}…"));
                        }
                        c.app.dirty = true;
                        c.sync_window_geometry();
                    }
                    Some(snip::SnipOutcome::Cancelled) | None => {
                        c.app.dirty = true;
                        c.sync_window_geometry();
                    }
                }
            });
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            with_ctx(|c| {
                c.app.focused_field = FocusedField::None;
                c.focus_for_typing_opt(false, false);
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            with_ctx(|c| {
                let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;

                if c.app.focused_field == FocusedField::AiPrompt {
                    if ctrl_down {
                        match vk {
                            0x41 => {
                                c.app.ai_editor.select_all();
                                c.app.dirty = true;
                                return;
                            }
                            0x43 => {
                                if let Some(sel) = c.app.ai_editor.selected_text() {
                                    let _ = clipboard::write_text(c.hwnd, sel);
                                }
                                return;
                            }
                            0x58 => {
                                if let Some(cut) = c.app.ai_editor.cut_selection() {
                                    let _ = clipboard::write_text(c.hwnd, &cut);
                                    c.app.ai_prompt = c.app.ai_editor.text.clone();
                                    c.app.dirty = true;
                                }
                                return;
                            }
                            0x5A => {
                                if c.app.ai_editor.undo() {
                                    c.app.ai_prompt = c.app.ai_editor.text.clone();
                                    c.app.dirty = true;
                                }
                                return;
                            }
                            0x59 => {
                                if c.app.ai_editor.redo() {
                                    c.app.ai_prompt = c.app.ai_editor.text.clone();
                                    c.app.dirty = true;
                                }
                                return;
                            }
                            _ => {}
                        }
                    }
                    match vk {
                        0x08 => {
                            if ctrl_down {
                                c.app.ai_editor.delete_word_backward();
                            } else {
                                c.app.ai_editor.backspace();
                            }
                            c.app.ai_prompt = c.app.ai_editor.text.clone();
                            c.app.dirty = true;
                            return;
                        }
                        0x2E => {
                            if ctrl_down {
                                c.app.ai_editor.delete_word_forward();
                            } else {
                                c.app.ai_editor.delete_forward();
                            }
                            c.app.ai_prompt = c.app.ai_editor.text.clone();
                            c.app.dirty = true;
                            return;
                        }
                        0x25 => {
                            if ctrl_down {
                                c.app.ai_editor.move_word_left(shift_down);
                            } else {
                                c.app.ai_editor.move_left(shift_down);
                            }
                            c.app.dirty = true;
                            return;
                        }
                        0x27 => {
                            if ctrl_down {
                                c.app.ai_editor.move_word_right(shift_down);
                            } else {
                                c.app.ai_editor.move_right(shift_down);
                            }
                            c.app.dirty = true;
                            return;
                        }
                        0x24 => {
                            c.app.ai_editor.move_home(shift_down, ctrl_down);
                            c.app.dirty = true;
                            return;
                        }
                        0x23 => {
                            c.app.ai_editor.move_end(shift_down, ctrl_down);
                            c.app.dirty = true;
                            return;
                        }
                        0x0D => {
                            if shift_down {
                                c.app.ai_editor.insert_newline();
                                c.app.ai_prompt = c.app.ai_editor.text.clone();
                                c.app.dirty = true;
                            } else {
                                c.app.ai_prompt = c.app.ai_editor.text.clone();
                                c.app.dispatch_gemini_request(c.hwnd);
                            }
                            return;
                        }
                        _ => {}
                    }
                }

                if ctrl_down && vk == b'C' as u32 && c.app.focused_field != FocusedField::AiPrompt {
                    if let Some(txt) = c.app.selected_ai_text() {
                        let _ = clipboard::write_text(c.hwnd, &txt);
                        c.app.set_status(format!("Copied {} chars", txt.chars().count()));
                        c.app.ai_ctx_menu_pt = None;
                        c.app.dirty = true;
                        return;
                    }
                }

                if ctrl_down && vk == b'V' as u32 {
                    if c.app.focused_field == FocusedField::OnboardingApiKey {
                        if let Some(txt) = clipboard::read_text(c.hwnd) {
                            let clean = txt.trim();
                            let space = 160usize.saturating_sub(c.app.onboarding_api_input.len());
                            c.app.onboarding_api_input.extend(clean.chars().take(space));
                            c.app.dirty = true;
                        }
                        return;
                    } else if c.app.focused_field == FocusedField::AiPrompt {
                        if let Some(txt) = clipboard::read_text(c.hwnd) {
                            c.app.ai_editor.insert_str(&txt);
                            c.app.ai_prompt = c.app.ai_editor.text.clone();
                            c.app.dirty = true;
                        } else if let Some(img) = clipboard::read_image(c.hwnd) {
                            let lbl = img.label.clone();
                            c.app.attach_image(img);
                            c.app.set_status(format!("Attached {lbl}"));
                        }
                    } else if c.app.focused_field == FocusedField::ClipSearch {
                        if let Some(txt) = clipboard::read_text(c.hwnd) {
                            c.app.clip_search_query.push_str(txt.trim());
                            c.app.clip_scroll_x = 0.0;
                            c.app.dirty = true;
                        }
                    } else if c.app.focused_field == FocusedField::NotificationReply {
                        if let Some(txt) = clipboard::read_text(c.hwnd) {
                            if c.app.inbox_reply_id.is_some() {
                                c.app.inbox_reply_text.push_str(&txt);
                            } else {
                                c.app.notif_reply_text.push_str(&txt);
                            }
                            c.app.dirty = true;
                        }
                    }
                    return;
                }

                match vk {
                    0x1B => {
                        if c.app.focused_field == FocusedField::ClipSearch {
                            c.app.clip_search_query.clear();
                            c.app.clip_scroll_x = 0.0;
                            c.app.focused_field = FocusedField::None;
                            c.focus_for_typing(false);
                            c.app.dirty = true;
                        } else if c.app.focused_field == FocusedField::NotificationReply {
                            c.app.notif_reply_open = false;
                            c.app.phone_notif_reply_open = false;
                            c.app.inbox_reply_id = None;
                            c.app.inbox_reply_text.clear();
                            c.app.notif_reply_text.clear();
                            c.app.focused_field = FocusedField::None;
                            c.focus_for_typing(false);
                            c.app.recompute_targets();
                            c.sync_window_geometry();
                            c.app.dirty = true;
                        } else if c.app.lightbox_target.is_some() {
                            c.handle_action(UiAction::LightboxClose);
                        } else if c.app.ai_editing_idx.is_some() {
                            c.app.cancel_ai_edit();
                        } else if c.app.ai_show_model_menu || c.app.ai_show_history_menu {
                            c.app.ai_show_model_menu = false;
                            c.app.ai_show_history_menu = false;
                            c.app.dirty = true;
                        } else {
                            c.app.focused_field = FocusedField::None;
                            c.focus_for_typing(false);
                            c.app.collapse_to_pill();
                        }
                    }
                    0x20 => {
                        // Spacebar = Quick Look ONLY when on Shelf/Clipboard (or closing Quick Look).
                        // NEVER triggers Music Play/Pause under any circumstance.
                        if c.app.focused_field != FocusedField::None {
                            // Handled normally by WM_CHAR
                        } else if c.app.lightbox_target.is_some() {
                            c.handle_action(UiAction::LightboxClose);
                        } else if c.app.active_page == CarouselPage::Shelf {
                            match c.app.shelf_mode {
                                crate::app::ShelfMode::Clipboard => {
                                    let target_id = c
                                        .app
                                        .selected_clip_id
                                        .filter(|id| {
                                            c.app.clipboard_history.items.iter().any(|e| e.id == *id)
                                        })
                                        .or_else(|| c.app.clipboard_history.items.front().map(|e| e.id));
                                    if let Some(id) = target_id {
                                        c.handle_action(UiAction::LightboxOpenClip(id));
                                    }
                                }
                                crate::app::ShelfMode::Files => {
                                    let target_idx = c
                                        .app
                                        .selected_shelf_idx
                                        .filter(|i| *i < c.app.shelf.items.len())
                                        .or_else(|| if c.app.shelf.items.is_empty() { None } else { Some(0) });
                                    if let Some(idx) = target_idx {
                                        c.handle_action(UiAction::LightboxOpenShelf(idx));
                                    }
                                }
                                crate::app::ShelfMode::Phone => {
                                    if let Some(first) = c.app.phone_gallery_items.first() {
                                        c.handle_action(UiAction::PhonePhotoQuickLook(first.id));
                                    }
                                }
                            }
                        }
                    }
                    0x25..=0x28 => {
                        // Arrow keys navigate PDF pages inside Lightbox OR Shelf/Clipboard card focus
                        if c.app.lightbox_target.is_some() {
                            if vk == 0x25 {
                                c.handle_action(UiAction::LightboxPdfPrevPage);
                            } else if vk == 0x27 {
                                c.handle_action(UiAction::LightboxPdfNextPage);
                            }
                        } else if c.app.active_page == CarouselPage::Shelf
                            && c.app.focused_field == FocusedField::None
                        {
                            let step: isize = if vk == 0x25 || vk == 0x26 { -1 } else { 1 };
                            match c.app.shelf_mode {
                                crate::app::ShelfMode::Files => {
                                    let len = c.app.shelf.items.len();
                                    if len > 0 {
                                        let cur = c.app.selected_shelf_idx.unwrap_or(0) as isize;
                                        let next = (cur + step).rem_euclid(len as isize) as usize;
                                        c.handle_action(UiAction::ShelfSelect(next));
                                    }
                                }
                                crate::app::ShelfMode::Clipboard => {
                                    let len = c.app.clipboard_history.items.len();
                                    if len > 0 {
                                        let cur = c
                                            .app
                                            .selected_clip_id
                                            .and_then(|id| {
                                                c.app
                                                    .clipboard_history
                                                    .items
                                                    .iter()
                                                    .position(|e| e.id == id)
                                            })
                                            .unwrap_or(0) as isize;
                                        let next = (cur + step).rem_euclid(len as isize) as usize;
                                        let next_id = c.app.clipboard_history.items[next].id;
                                        c.handle_action(UiAction::ClipSelect(next_id));
                                    }
                                }
                                crate::app::ShelfMode::Phone => {}
                            }
                        }
                    }
                    0x08 => {
                        if c.app.focused_field == FocusedField::OnboardingApiKey {
                            c.app.onboarding_api_input.pop();
                            c.app.dirty = true;
                        } else if c.app.focused_field == FocusedField::ClipSearch {
                            c.app.clip_search_query.pop();
                            c.app.clip_scroll_x = 0.0;
                            c.app.dirty = true;
                        } else if c.app.focused_field == FocusedField::NotificationReply {
                            if c.app.inbox_reply_id.is_some() {
                                c.app.inbox_reply_text.pop();
                            } else {
                                c.app.notif_reply_text.pop();
                            }
                            c.app.dirty = true;
                        }
                    }
                    0x0D => {
                        if c.app.focused_field == FocusedField::OnboardingApiKey {
                            c.handle_action(UiAction::OnboardingNextStep);
                        } else if c.app.focused_field == FocusedField::ClipSearch {
                            c.app.focused_field = FocusedField::None;
                            c.focus_for_typing(false);
                            c.app.dirty = true;
                        } else if c.app.focused_field == FocusedField::NotificationReply {
                            if let Some(inbox_id) = c.app.inbox_reply_id {
                                c.handle_action(UiAction::NotifInboxSendReply(inbox_id));
                            } else if c.app.phone_notif_reply_open {
                                c.handle_action(UiAction::PhoneNotifSendReply);
                            } else {
                                c.handle_action(UiAction::NotificationSendReply);
                            }
                            c.focus_for_typing(false);
                        }
                    }
                    _ => {}
                }
            });
            LRESULT(0)
        }
        WM_SYSKEYDOWN => {
            if wparam.0 as u32 == 0x20 {
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_CHAR => {
            let code = wparam.0 as u32;
            with_ctx(|c| {
                if let Some(ch) = char::from_u32(code) {
                    if !ch.is_control() && c.app.focused_field == FocusedField::AiPrompt {
                        let mut buf = [0u8; 4];
                        let s = ch.encode_utf8(&mut buf);
                        c.app.ai_editor.insert_str(s);
                        c.app.ai_prompt = c.app.ai_editor.text.clone();
                        c.app.dirty = true;
                    } else if !ch.is_control() && c.app.focused_field == FocusedField::ClipSearch {
                        if c.app.clip_search_query.len() < 80 {
                            c.app.clip_search_query.push(ch);
                            c.app.clip_scroll_x = 0.0;
                            c.app.dirty = true;
                        }
                    } else if !ch.is_control() && c.app.focused_field == FocusedField::NotificationReply {
                        if c.app.inbox_reply_id.is_some() {
                            if c.app.inbox_reply_text.len() < 400 {
                                c.app.inbox_reply_text.push(ch);
                                c.app.dirty = true;
                            }
                        } else if c.app.notif_reply_text.len() < 400 {
                            c.app.notif_reply_text.push(ch);
                            c.app.dirty = true;
                        }
                    } else if !ch.is_control() && c.app.focused_field == FocusedField::OnboardingApiKey {
                        if c.app.onboarding_api_input.len() < 160 {
                            c.app.onboarding_api_input.push(ch);
                            c.app.dirty = true;
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            with_ctx(|c| {
                let prev = c.app.battery;
                let mut updated = query_battery_state();
                if wparam.0 == PBT_POWERSETTINGCHANGE {
                    if let Some(pct) = extract_power_setting_percent(lparam) {
                        updated.percent = pct;
                    }
                }
                let changed = updated.on_ac != prev.on_ac
                    || updated.charging != prev.charging
                    || updated.percent != prev.percent;
                c.app.battery = updated;
                if updated.on_ac != prev.on_ac && c.app.config.hud.device_connections {
                    let ev = DeviceEventInfo {
                        kind: DeviceKind::Charger,
                        name: if updated.on_ac {
                            "AC Power Charger".into()
                        } else {
                            "Charger Unplugged".into()
                        },
                        connected: updated.on_ac,
                        battery_pct: Some(updated.percent),
                        charging: updated.on_ac,
                    };
                    logger::event(&format!(
                        "[devices] Charger event: connected={}, battery={}%",
                        ev.connected, updated.percent
                    ));
                    c.app.device_event = Some(ev);
                    c.app.show_hud(HudKind::DeviceEvent, 2800);
                    c.sync_window_geometry();
                } else if (wparam.0 == PBT_APMRESUMEAUTOMATIC || wparam.0 == PBT_APMRESUMESUSPEND)
                    && c.app.config.daily_glance_enabled
                    && c.app.config.smart_greeting_on_wake
                {
                    logger::event("Power resume detected -> Smart Daily Greeting Pill");
                    c.app.trigger_smart_greeting(c.hwnd);
                    c.sync_window_geometry();
                } else if wparam.0 == PBT_APMPOWERSTATUSCHANGE
                    || wparam.0 == PBT_APMRESUMEAUTOMATIC
                    || (wparam.0 == PBT_POWERSETTINGCHANGE
                        && changed
                        && (updated.on_ac != prev.on_ac || updated.percent % 5 == 0))
                {
                    logger::event(&format!(
                        "Power/Battery HUD triggered: percent={}%, on_ac={}, charging={}",
                        updated.percent, updated.on_ac, updated.charging
                    ));
                    c.app.show_hud(HudKind::Battery, 2400);
                    c.sync_window_geometry();
                } else if changed {
                    c.app.dirty = true;
                }
            });
            LRESULT(1)
        }
        WM_DEVICECHANGE => {
            with_ctx(|c| {
                if !c.app.config.hud.device_connections {
                    return;
                }
                let now = get_tick_ms();
                if let Some(mut ev) = c.hud_monitors.handle_device_change(wparam, lparam, now) {
                    let paired_match = c.app.config.phone_drop.paired_device.as_ref().is_some_and(|d| {
                        let pn = d.phone_name.to_ascii_lowercase();
                        let en = ev.name.to_ascii_lowercase();
                        let token_hit = pn.split_whitespace().any(|w| w.len() >= 3 && en.contains(w));
                        en.contains("android")
                            || en.contains("iphone")
                            || en.contains("mtp")
                            || en.contains("adb")
                            || en.contains("phone")
                            || token_hit
                            || (!pn.is_empty() && (en.contains(&pn) || pn.contains(&en)))
                    });
                    if (ev.kind == DeviceKind::WiredPhone || (ev.kind == DeviceKind::Usb && paired_match))
                        && ev.connected
                    {
                        if now.saturating_sub(c.app.phone_last_usb_hud_ms) < 4000 {
                            return;
                        }
                        c.app.phone_last_usb_hud_ms = now;
                        c.app.phone_usb_plugged = true;
                        ev.kind = DeviceKind::WiredPhone;
                        ev.charging = true;
                        if let Some(ref d) = c.app.config.phone_drop.paired_device {
                            ev.name = friendly_phone_display_name(&d.phone_name);
                            ev.battery_pct = c.app.phone_battery_pct;
                            spawn_probe_phone_status(
                                c.hwnd,
                                d.clone(),
                                c.app.config.phone_drop.pair_token.clone(),
                                c.app.phone_pair_mailbox.clone(),
                            );
                        } else {
                            ev.name = friendly_phone_display_name(&ev.name);
                        }
                        logger::event(&format!(
                            "[devices] Wired phone connected: '{}' bat={:?}",
                            ev.name, ev.battery_pct
                        ));
                        c.app.device_event = Some(ev);
                        c.app.show_hud(HudKind::DeviceEvent, 3800);
                        c.sync_window_geometry();
                        return;
                    }
                    if ev.kind == DeviceKind::WiredPhone && !ev.connected {
                        c.app.phone_usb_plugged = false;
                    }
                    logger::event(&format!(
                        "[devices] {:?} event: name='{}' connected={} bat={:?}",
                        ev.kind, ev.name, ev.connected, ev.battery_pct
                    ));
                    c.app.device_event = Some(ev);
                    c.app.show_hud(HudKind::DeviceEvent, 2800);
                    c.sync_window_geometry();
                }
            });
            LRESULT(1)
        }
        WM_TIMER => {
            let tid = wparam.0;
            if tid == TIMER_INTERACT_POLL {
                with_ctx(|c| {
                    c.poll_cursor_and_smart_huds(get_tick_ms());
                });
            } else if tid == TIMER_PRAYER_TICK {
                with_ctx(|c| {
                    let now = get_tick_ms();
                    let st = windows::Win32::System::SystemInformation::GetLocalTime();
                    if st.wMinute != c.last_header_minute
                        && c.app.lifecycle == NotchLifecycle::Expanded
                    {
                        c.last_header_minute = st.wMinute;
                        c.app.dirty = true;
                    }
                    let arrived = c.app.prayer.update(&c.app.config.prayer, now);
                    if let Some(kind) = arrived {
                        logger::event(&format!(
                            "Prayer arrival reminder triggered: {} ({})",
                            kind.label(),
                            c.app.config.prayer.city
                        ));
                        if c.app.config.prayer.chime_enabled {
                            play_prayer_chime();
                        }
                        c.app.wake_collapsed();
                        c.app.recompute_targets();
                        c.sync_window_geometry();
                    } else if let Some(snap) = &c.app.prayer.snapshot {
                        let cur_min = snap.seconds_remaining / 60;
                        let visible_prayer = (c.app.lifecycle == NotchLifecycle::Expanded
                            && c.app.active_page == CarouselPage::Prayer)
                            || (c.app.lifecycle == NotchLifecycle::Collapsed
                                && c.app.config.show_prayer_in_idle_pill
                                && cur_min != c.last_prayer_minute);
                        if visible_prayer {
                            c.last_prayer_minute = cur_min;
                            c.app.dirty = true;
                        }
                    }

                    if c.app.hud_kind.is_some() && now >= c.app.hud_until_tick {
                        c.app.hud_kind = None;
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }
                    if let Some((_, until)) = c.app.status_toast {
                        if now >= until {
                            c.app.status_toast = None;
                            c.app.toast_pill_t.set_target(0.0);
                            c.app.dirty = true;
                        }
                    } else if c.app.toast_pill_t.target > 0.01 {
                        c.app.toast_pill_t.set_target(0.0);
                    }

                    let sys_visible = (c.app.config.show_system_monitor
                        || c.app.config.show_telemetry_pill)
                        && c.app.lifecycle != NotchLifecycle::Hidden
                        && c.app.lifecycle != NotchLifecycle::EyesPeek
                        && !c.app.fullscreen_hidden;
                    if let Some(stats) = c.hud_monitors.poll_system_stats(
                        sys_visible,
                        c.app.config.show_network_in_monitor || c.app.config.show_telemetry_pill,
                        now,
                    ) {
                        c.app.system_stats = Some(stats);
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    } else if !sys_visible && c.app.system_stats.is_some() {
                        c.app.system_stats = None;
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }

                    if c.app.config.shelf_auto_clean_mins > 0 && (now / 1000) % 60 == 0 {
                        let removed = c.app.shelf.prune_expired(
                            c.app.config.shelf_auto_clean_mins,
                            crate::widgets::shelf::current_epoch_secs(),
                        );
                        if removed > 0 {
                            c.app.dirty = true;
                        }
                    }

                    // 1s Passive `agy` & `cargo` build process monitor
                    let (proc_changed, just_finished) =
                        c.app.process_monitor.poll(c.app.config.process_monitor_enabled, now);
                    if let Some(kind) = just_finished {
                        if c.app.config.process_monitor_chime {
                            play_prayer_chime();
                        }
                        if c.app.lifecycle == NotchLifecycle::Hidden || c.app.lifecycle == NotchLifecycle::EyesPeek {
                            if !c.app.fullscreen_hidden {
                                c.app.wake_collapsed();
                            }
                        }
                        logger::event(&format!("[proc] showing completion pill for {}", kind.label()));
                    }
                    if proc_changed {
                        c.app.recompute_targets();
                        c.sync_window_geometry();
                        c.app.dirty = true;
                    }

                    // Trigger Daily Glance once per calendar day when desktop session is unlocked & active
                    if !unsafe { GetForegroundWindow() }.0.is_null() && !c.app.fullscreen_hidden {
                        if c.app.maybe_trigger_daily_glance(false) {
                            c.sync_window_geometry();
                        }
                    }

                    // 30s self-health RAM monitor: automatically trim non-visible decode/cache buffers
                    if (now / 1000) % 30 == 0 {
                        let ram_mb = crate::widgets::hud_monitors::read_process_ram_mb();
                        let keep_webcam =
                            c.app.webcam_overlay_open || c.app.lifecycle == NotchLifecycle::Expanded;
                        let keep_lightbox = c.app.lightbox_target.is_some();
                        if ram_mb > 140
                            || (ram_mb > 110 && c.app.lifecycle != NotchLifecycle::Expanded)
                        {
                            c.gpu.trim_caches(keep_webcam, keep_lightbox);
                            c.app.trim_memory_caches();
                            let after_mb = crate::widgets::hud_monitors::read_process_ram_mb();
                            logger::info(&format!(
                                "[health] self-trim caches: RAM {ram_mb} MB -> {after_mb} MB"
                            ));
                        }
                    }

                    // Periodic lightweight Phone Drop reachability & battery probe (~every 45s if paired)
                    if let Some(dev) = c.app.config.phone_drop.paired_device.clone() {
                        if now.saturating_sub(c.app.phone_last_seen_ms) >= 45_000
                            && (now / 1000) % 45 == 0
                        {
                            spawn_probe_phone_status(
                                c.hwnd,
                                dev,
                                c.app.config.phone_drop.pair_token.clone(),
                                c.app.phone_pair_mailbox.clone(),
                            );
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_APP_MEDIA_CHANGED => {
            with_ctx(|c| {
                if let Some(ctrl) = &c.app.media_ctrl {
                    c.app.media = ctrl.snapshot();
                    let next_sum = (
                        c.app.media.has_session,
                        c.app.media.is_playing,
                        c.app.media.title.clone(),
                        c.app.media.artist.clone(),
                    );
                    if next_sum != c.last_smtc_summary {
                        c.last_smtc_summary = next_sum;
                        logger::event(&format!(
                            "SMTC update: has_session={}, playing={}, title={:?}, artist={:?}, dur_ms={}",
                            c.app.media.has_session,
                            c.app.media.is_playing,
                            c.app.media.title,
                            c.app.media.artist,
                            c.app.media.duration_ms
                        ));
                    }
                    c.gpu.sync_cached_bitmaps(
                        c.app.media.artwork_revision,
                        &c.app.media.thumbnail_bytes,
                        0,
                        None,
                    );
                    c.app.update_ambient_from_rgb(c.gpu.media_ambient_rgb);
                    c.app.update_liquid_palette(c.gpu.media_palette);
                    c.app.sync_remote_pc_status();
                    c.app.maybe_fetch_lyrics(c.hwnd.0 as usize);
                    if !c.app.config.onboarding_completed && !c.app.onboarding_active {
                        c.app.onboarding_active = true;
                        c.app.onboarding_step = 0;
                        c.app.onboarding_api_input = c.app.api_key.clone();
                        c.app.refresh_onboarding_qr();
                        c.app.expand_page(c.app.default_open_page());
                    }
                    c.app.sync_focus_sound_mix();
                    if c.app.config.lyrics_mode && c.app.media.has_session && c.app.media.is_playing {
                        c.app.wake_collapsed();
                    } else {
                        c.app.check_track_change_toast();
                    }
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_LYRICS_DONE => {
            with_ctx(|c| {
                let items: Vec<_> = c
                    .app
                    .lyrics_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                for item in items {
                    c.app.lyrics_cache.insert(item.clone());
                    let cur_key = crate::widgets::lyrics::make_track_key(
                        &c.app.media.title,
                        &c.app.media.artist,
                    );
                    if item.key == cur_key {
                        c.app.current_lyrics = item;
                        c.app.lyrics_manual_offset = 0.0;
                        c.app.lyrics_scroll.snap(0.0);
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_VOLUME_CHANGED => {
            with_ctx(|c| {
                if let Some(ep) = &c.app.audio_endpoint {
                    c.app.volume = ep.current();
                    logger::event(&format!(
                        "Volume changed: {:.0}% muted={}",
                        c.app.volume.level * 100.0,
                        c.app.volume.muted
                    ));
                    c.app.sync_remote_pc_status();
                    c.app.show_hud(HudKind::Volume, 2200);
                    c.sync_window_geometry();
                }
            });
            LRESULT(0)
        }
        WM_APP_FOREGROUND_CHANGED => {
            with_ctx(|c| {
                c.sync_fullscreen_visibility();
            });
            LRESULT(0)
        }
        WM_APP_AI_CHUNK => {
            with_ctx(|c| {
                let chunks: Vec<_> = c
                    .app
                    .ai_stream_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                let mut changed = false;
                for ch in chunks {
                    if ch.request_id == c.app.ai_request_seq {
                        if let Some(turn) = c.app.ai_history.back_mut() {
                            match &mut turn.response {
                                Some(Ok(s)) => s.push_str(&ch.delta),
                                _ => turn.response = Some(Ok(ch.delta)),
                            }
                            changed = true;
                        }
                    }
                }
                if changed {
                    c.app.refresh_ai_code_snippets();
                    if c.app.ai_pin_to_bottom {
                        c.app.ai_scroll = c.app.ai_max_scroll;
                    }
                    c.app.recompute_targets();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_AI_DONE => {
            with_ctx(|c| {
                let items: Vec<_> = c
                    .app
                    .ai_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                for item in items {
                    if item.request_id == c.app.ai_request_seq {
                        c.app.ai_busy = false;
                        match &item.result {
                            Ok(txt) => logger::event(&format!(
                                "Gemini request #{} succeeded ({} chars)",
                                item.request_id,
                                txt.len()
                            )),
                            Err(err) => logger::error(&format!(
                                "Gemini request #{} failed: {err}",
                                item.request_id
                            )),
                        }
                        if let Some(turn) = c.app.ai_history.back_mut() {
                            turn.response = Some(item.result);
                            turn.model_used = item.model_used;
                            turn.fallback_from = item.fallback_from;
                            turn.web_grounded = item.web_grounded;
                            turn.latency_ms = Some(item.latency_ms);
                            turn.input_tokens = item.input_tokens;
                            turn.output_tokens = item.output_tokens;
                            turn.sources = item.sources;
                        }
                        c.app.refresh_ai_code_snippets();
                        c.app.sync_saved_chat_history();
                        if c.app.ai_pin_to_bottom {
                            c.app.ai_scroll = c.app.ai_max_scroll;
                        }
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_MODELS_DONE => {
            with_ctx(|c| {
                c.app.ai_models_busy = false;
                let items: Vec<_> = c
                    .app
                    .ai_models_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                for res in items {
                    match res {
                        Ok(list) => {
                            let n = list.len();
                            c.app.config.cached_ai_models = list;
                            let live_list = discovered_live_models();
                            if !live_list.is_empty() {
                                c.app.config.cached_live_models = live_list;
                                if !c
                                    .app
                                    .config
                                    .cached_live_models
                                    .iter()
                                    .any(|m| m == &c.app.config.ai_live_model)
                                {
                                    c.app.config.ai_live_model =
                                        c.app.config.cached_live_models[0].clone();
                                }
                            }
                            if !c
                                .app
                                .config
                                .cached_ai_models
                                .iter()
                                .any(|m| m == &c.app.config.ai_model)
                                || crate::config::is_deprecated_model(&c.app.config.ai_model)
                            {
                                let pref = crate::widgets::gemini::pick_preferred_default_model(
                                    &c.app.config.cached_ai_models,
                                );
                                if !pref.is_empty() {
                                    c.app.config.ai_model = pref;
                                }
                            }
                            let _ = crate::config::save_config(&c.app.config);
                            logger::event(&format!(
                                "Refreshed {n} live Gemini models via API (active={})",
                                c.app.config.ai_model
                            ));
                            c.app.set_status(format!("Discovered {n} Gemini models"));
                            settings_window::notify_models_refreshed(&c.app.config);
                        }
                        Err(err) => {
                            logger::warn(&format!("Gemini ListModels failed: {err}"));
                            c.app.set_status(err);
                            settings_window::notify_models_failed();
                        }
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_VOICE_TICK => {
            with_ctx(|c| {
                let rec = if c.app.dictation_active {
                    &c.app.dictation_audio
                } else {
                    &c.app.voice_recorder
                };
                if let Ok(vis) = rec.visual.lock() {
                    c.app.voice_visual = vis.clone();
                }
                c.app.recompute_targets();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_DRAG_ENTER => {
            with_ctx(|c| {
                logger::event("OLE DragEnter over Notch");
                c.app.drag_woke_notch = matches!(
                    c.app.lifecycle,
                    NotchLifecycle::Hidden | NotchLifecycle::EyesPeek
                );
                c.app.drag_hover = true;
                c.app.fullscreen_hidden = false;
                if !(c.app.lifecycle == NotchLifecycle::Expanded && c.app.active_page == CarouselPage::Ai) {
                    c.app.shelf_mode = ShelfMode::Files;
                    c.app.seg_shelf_t.snap(0.0);
                    c.app.expand_page(CarouselPage::Shelf);
                }
                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                c.app.recompute_targets();
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_DRAG_LEAVE => {
            with_ctx(|c| {
                logger::event("OLE DragLeave from Notch");
                c.app.drag_hover = false;
                c.app.drag_over_phone_drop = false;
                if c.app.drag_woke_notch {
                    c.app.drag_woke_notch = false;
                    c.app.collapsed_via_outside_click = true;
                    c.app.collapse_to_pill();
                } else {
                    c.app.recompute_targets();
                }
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_DRAG_OVER => {
            with_ctx(|c| {
                let pt_opt = c.app.drop_mailbox.lock().ok().and_then(|g| g.hover_screen_pt);
                if let Some((sx, sy)) = pt_opt {
                    let mut pt = POINT { x: sx, y: sy };
                    unsafe {
                        let _ = ScreenToClient(c.hwnd, &mut pt);
                    }
                    let dx = pt.x as f32 / c.app.dpi_scale.max(1.0);
                    let dy = pt.y as f32 / c.app.dpi_scale.max(1.0);
                    c.app.cursor_pos = (dx, dy);
                    c.app.dirty = true;
                }
                let over_phone = pt_opt.is_some_and(|(sx, sy)| {
                    if c.app.lifecycle != NotchLifecycle::Expanded
                        || c.app.active_page != CarouselPage::Shelf
                        || c.app.shelf_mode != crate::app::ShelfMode::Files
                    {
                        return false;
                    }
                    let mut pt = POINT { x: sx, y: sy };
                    unsafe {
                        let _ = ScreenToClient(c.hwnd, &mut pt);
                    }
                    let dx = pt.x as f32 / c.app.dpi_scale.max(1.0);
                    let dy = pt.y as f32 / c.app.dpi_scale.max(1.0);
                    c.app
                        .shelf_phone_drop_bounds_dip
                        .is_some_and(|(l, t, r, b)| dx >= l && dx <= r && dy >= t && dy <= b)
                });
                if c.app.drag_over_phone_drop != over_phone {
                    c.app.drag_over_phone_drop = over_phone;
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_FILES_DROPPED => {
            with_ctx(|c| {
                let sx = (wparam.0 & 0xFFFF) as i16 as i32;
                let sy = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut pt = POINT { x: sx, y: sy };
                unsafe {
                    let _ = ScreenToClient(c.hwnd, &mut pt);
                }
                let client_dip = (
                    pt.x as f32 / c.app.dpi_scale.max(1.0),
                    pt.y as f32 / c.app.dpi_scale.max(1.0),
                );
                let paths = c
                    .app
                    .drop_mailbox
                    .lock()
                    .map(|mut g| g.paths.drain(..).collect::<Vec<_>>())
                    .unwrap_or_default();
                if !paths.is_empty() {
                    c.app.handle_dropped_files_at(c.hwnd, paths, Some(client_dip));
                    c.sync_window_geometry();
                }
            });
            LRESULT(0)
        }
        WM_APP_SETTINGS_UPDATED => {
            if let Some(upd) = settings_window::take_pending_update() {
                with_ctx(|c| {
                    let prev_hk = c.app.config.ai_hotkey;
                    let prev_snip = c.app.config.snip_hotkey;
                    let prev_ocr = c.app.config.ocr_hotkey;
                    let prev_qai = c.app.config.ai_quick_action_hotkey;
                    let prev_rec = c.app.config.recorder_hotkey;
                    let prev_dict = c.app.config.dictation_hotkey;
                    let prev_tr = c.app.config.translate_hotkey;
                    c.app.config = upd.config;
                    c.app.api_key = upd.api_key;
                    if matches!(
                        c.app.config.media_bg_mode,
                        crate::config::MediaBgMode::DesktopWallpaperAdaptive
                    ) {
                        spawn_sample_wallpaper_palette(c.hwnd.0 as usize);
                    }
                    ocr::set_ocr_runtime_config(
                        c.app.config.ocr_language,
                        c.app.config.ocr_use_gemini_vision,
                        c.app.config.ocr_vision_fallback,
                        c.app.api_key.clone(),
                    );
                    if c.app.config.ai_hotkey != prev_hk {
                        let _ = register_ai_hotkey(c.hwnd, c.app.config.ai_hotkey);
                    }
                    if c.app.config.snip_hotkey != prev_snip {
                        let _ = register_snip_hotkey(c.hwnd, c.app.config.snip_hotkey);
                    }
                    if c.app.config.ocr_hotkey != prev_ocr {
                        let _ = register_ocr_hotkey(c.hwnd, c.app.config.ocr_hotkey);
                    }
                    if c.app.config.ai_quick_action_hotkey != prev_qai {
                        let _ = register_quick_ai_hotkey(c.hwnd, c.app.config.ai_quick_action_hotkey);
                    }
                    if c.app.config.recorder_hotkey != prev_rec {
                        let _ = register_recorder_hotkey(c.hwnd, c.app.config.recorder_hotkey);
                    }
                    if c.app.config.dictation_hotkey != prev_dict {
                        let _ = register_dictation_hotkey(c.hwnd, c.app.config.dictation_hotkey);
                    }
                    if c.app.config.translate_hotkey != prev_tr {
                        let _ = register_translate_hotkey(c.hwnd, c.app.config.translate_hotkey);
                    }
                    c.app
                        .notification_monitor
                        .set_muted_apps(&c.app.config.muted_notification_apps);
                    if !c.app.config.show_system_monitor {
                        c.app.system_stats = None;
                    }
                    if !c.app.config.privacy_indicators_enabled {
                        c.app.privacy = Default::default();
                    }
                    c.app.ensure_valid_active_page();
                    c.app.notification_monitor.set_enabled(
                        c.hwnd,
                        c.app.config.notifications_in_notch_enabled,
                    );
                    if !c.app.config.notifications_in_notch_enabled {
                        c.app.active_notification = None;
                    }
                    if !c.app.config.process_monitor_enabled {
                        let _ = c.app.process_monitor.poll(false, get_tick_ms());
                    }
                    let _ = c.app.prayer.update(&c.app.config.prayer, get_tick_ms());
                    c.app.focus_sounds.set_volume(c.app.config.focus_sound_volume);
                    if c.app.config.focus_custom_audio_enabled
                        && !c.app.config.focus_custom_audio_path.trim().is_empty()
                    {
                        c.app.focus_sounds.set_custom_audio(
                            &c.app.config.focus_custom_audio_path,
                            true,
                        );
                    } else {
                        c.app.focus_sounds.set_preset(c.app.config.focus_sound_preset);
                    }
                    let peek_iv_ms =
                        (c.app.config.mascot_peek_interval_secs.clamp(5.0, 300.0) * 1000.0) as u64;
                    let now_tick = get_tick_ms();
                    if c.app.peek_next_ms > now_tick + peek_iv_ms {
                        c.app.peek_next_ms = now_tick + peek_iv_ms;
                    }
                    c.app.apply_motion_preset();
                    let need_rebind = c
                        .app
                        .phone_drop_daemon
                        .as_ref()
                        .is_none_or(|d| d.listen_port() != c.app.config.phone_drop.listen_port);
                    if need_rebind {
                        if let Some(mut old) = c.app.phone_drop_daemon.take() {
                            old.stop_now();
                        }
                        match PhoneDropDaemon::start(
                            c.hwnd,
                            &c.app.config.phone_drop,
                            c.app.phone_drop_mailbox.clone(),
                            c.app.phone_pair_mailbox.clone(),
                            c.app.phone_progress.clone(),
                            c.app.phone_continuity_mailbox.clone(),
                            c.app.phone_remote_status.clone(),
                        ) {
                            Ok(d) => c.app.phone_drop_daemon = Some(d),
                            Err(e) => logger::warn(&format!("[phone-drop] rebind failed: {e}")),
                        }
                    } else if let Some(ref d) = c.app.phone_drop_daemon {
                        d.sync_config(&c.app.config.phone_drop);
                    }
                    if c.app.config.phone_drop.paired_device.is_none() {
                        c.app.phone_live_route = PhoneConnectionRoute::Unpaired;
                        c.app.phone_battery_pct = None;
                        c.app.phone_charging = false;
                        c.app.phone_last_battery_alert = None;
                        crate::widgets::phone_drop::clear_replay_cache();
                        crate::widgets::phone_drop::set_peer_aes_gcm_supported(false);
                        c.app.refresh_onboarding_qr();
                    }
                    settings_window::set_phone_status_snapshot(
                        c.app.phone_live_route,
                        c.app.phone_battery_pct,
                        Some(c.app.phone_charging),
                    );
                    c.app.maybe_fetch_lyrics(c.hwnd.0 as usize);
                    if !c.app.config.onboarding_completed && !c.app.onboarding_active {
                        c.app.onboarding_active = true;
                        c.app.onboarding_step = 0;
                        c.app.onboarding_api_input = c.app.api_key.clone();
                        c.app.refresh_onboarding_qr();
                        c.app.expand_page(c.app.default_open_page());
                    }
                    c.app.sync_focus_sound_mix();
                    c.app.set_status("Settings updated");
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.sync_fullscreen_visibility();
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        WM_APP_OCR_DONE => {
            let ocr_res = ocr::take_ocr_result();
            with_ctx(|c| {
                c.app.fullscreen_hidden = false;
                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                match ocr_res {
                    Some(Ok(txt)) => {
                        let _ = clipboard::write_text(c.hwnd, &txt);
                        let clean: String = txt.split_whitespace().collect::<Vec<_>>().join(" ");
                        c.app.ocr_copied_preview = clean.chars().take(44).collect();
                        c.app.show_hud(HudKind::OcrCopied, 2600);
                        c.app.set_status("Text copied");
                        c.sync_window_geometry();
                    }
                    Some(Err(err)) => {
                        c.app.set_status(err);
                        c.sync_window_geometry();
                    }
                    None => {}
                }
            });
            LRESULT(0)
        }
        WM_APP_MEDIA_PREVIEW_EVENT | WM_APP_PDF_PAGE_READY => {
            with_ctx(|c| {
                c.app.recompute_targets();
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_WIN_NOTIFICATION => {
            with_ctx(|c| {
                let batch: Vec<_> = c
                    .app
                    .notification_monitor
                    .mailbox
                    .lock()
                    .ok()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                for item in &batch {
                    c.app.push_inbox_notification(
                        StoredNotificationSource::Windows,
                        item.app_name.clone(),
                        item.title.clone(),
                        item.body.clone(),
                        true,
                        String::new(),
                        false,
                    );
                }
                if let Some(n) = batch.into_iter().last() {
                    if !c.app.deep_focus_active
                        && c.app.config.notifications_in_notch_enabled
                        && !c.app.fullscreen_hidden
                    {
                        c.app.active_notification = Some(n);
                        c.app.notif_expires_ms = get_tick_ms() + 4500;
                        c.app.notif_reply_open = false;
                        c.app.notif_reply_text.clear();
                        if c.app.lifecycle == NotchLifecycle::Hidden || c.app.lifecycle == NotchLifecycle::EyesPeek {
                            c.app.wake_collapsed();
                        } else {
                            c.app.recompute_targets();
                        }
                        c.sync_window_geometry();
                        c.app.dirty = true;
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_WEBCAM_FRAME => {
            with_ctx(|c| {
                if let Ok(st) = c.app.webcam.state.lock() {
                    c.app.webcam_frame = st.clone();
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_RECORD_REGION_SELECTED => {
            if let Some(rr) = snip::take_record_region_result() {
                with_ctx(|c| {
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.app.config.recorder.format = rr.format;
                    c.app.begin_recording_at_rect(c.hwnd, rr.x, rr.y, rr.w, rr.h);
                    c.sync_window_geometry();
                });
            }
            LRESULT(0)
        }
        WM_APP_REC_TICK => {
            with_ctx(|c| {
                if let Ok(st) = c.app.screen_recorder.state.lock() {
                    c.app.rec_state = st.clone();
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_REC_DONE => {
            with_ctx(|c| {
                c.app.screen_recorder.stop();
                let (completed, err_opt) = if let Ok(mut st) = c.app.screen_recorder.state.lock() {
                    let p = st.completed_path.take();
                    let e = st.last_error.take();
                    st.active = false;
                    st.paused = false;
                    c.app.rec_state = st.clone();
                    (p, e)
                } else {
                    (None, None)
                };
                if let Some(path) = completed {
                    let fname = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("recording")
                        .to_string();
                    if c.app.config.recorder.auto_add_shelf {
                        c.app.shelf.add_paths(vec![path]);
                        c.app.shelf_mode = crate::app::ShelfMode::Files;
                        c.app.expand_page(CarouselPage::Shelf);
                        c.app.set_status(format!("Saved {fname} -> Shelf"));
                    } else {
                        c.app.set_status(format!("Saved {fname}"));
                    }
                } else if let Some(err) = err_opt {
                    c.app.set_status(err);
                }
                c.app.recompute_targets();
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_TRANSLATE_DONE => {
            if let Some(res) = take_translate_result() {
                with_ctx(|c| {
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.app.apply_translation_result(res);
                    c.sync_window_geometry();
                });
            }
            LRESULT(0)
        }
        WM_APP_WEATHER_UPDATED => {
            if let Some(snap) = take_weather_update() {
                with_ctx(|c| {
                    c.app.local_weather = Some(snap);
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        WM_APP_WALLPAPER_PALETTE => {
            let pal = WALLPAPER_PALETTE_MAILBOX
                .get_or_init(|| std::sync::Mutex::new(None))
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            if let Some(p) = pal {
                with_ctx(|c| {
                    c.app.wallpaper_palette = Some(p);
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        WM_APP_TTS_EVENT => {
            with_ctx(|c| {
                c.app.tts_state = c.app.tts.snapshot();
                if let Some(err) = &c.app.tts_state.last_error {
                    c.app.set_status(err.clone());
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_LIVE_EVENT => {
            with_ctx(|c| {
                c.app.refresh_live_state();
            });
            LRESULT(0)
        }
        WM_APP_PHONE_PAIR_UPDATE => {
            with_ctx(|c| {
                if let Some(upd) = c.app.phone_pair_mailbox.lock().ok().and_then(|mut g| g.take()) {
                    let now = get_tick_ms();
                    let prev_dev = c.app.config.phone_drop.paired_device.clone();
                    let changed_dev = upd.via_route != PhoneConnectionRoute::Offline
                        && prev_dev.as_ref() != Some(&upd.device);
                    c.app.phone_live_route = upd.via_route;
                    if let Some(b) = upd.battery_pct {
                        c.app.phone_battery_pct = Some(b);
                        if c.app.hud_kind == Some(HudKind::DeviceEvent) {
                            if let Some(ref mut dev_ev) = c.app.device_event {
                                if dev_ev.kind == DeviceKind::WiredPhone {
                                    dev_ev.battery_pct = Some(b);
                                }
                            }
                        }
                    }
                    if let Some(chg) = upd.charging {
                        c.app.phone_charging = chg;
                    }
                    let was_usb = c.app.phone_usb_plugged;
                    if let Some(usb) = upd.plugged_usb {
                        c.app.phone_usb_plugged = usb;
                        if usb && !was_usb && c.app.config.hud.device_connections
                            && now.saturating_sub(c.app.phone_last_usb_hud_ms) >= 4000
                            && !c.app.fullscreen_hidden
                        {
                            c.app.phone_last_usb_hud_ms = now;
                            c.app.device_event = Some(DeviceEventInfo {
                                kind: DeviceKind::WiredPhone,
                                name: friendly_phone_display_name(&upd.device.phone_name),
                                connected: true,
                                battery_pct: c.app.phone_battery_pct,
                                charging: true,
                            });
                            let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                            c.app.show_hud(HudKind::DeviceEvent, 3800);
                            c.sync_window_geometry();
                        }
                    }
                    if upd.via_route != PhoneConnectionRoute::Offline {
                        c.app.phone_last_seen_ms = get_tick_ms();
                        c.app.config.phone_drop.paired_device = Some(upd.device.clone());
                    }
                    if upd.is_new_pair || changed_dev {
                        let _ = crate::config::save_config(&c.app.config);
                        if let Some(ref d) = c.app.phone_drop_daemon {
                            d.sync_config(&c.app.config.phone_drop);
                        }
                    }
                    settings_window::set_phone_status_snapshot(
                        c.app.phone_live_route,
                        c.app.phone_battery_pct,
                        Some(c.app.phone_charging),
                    );
                    if upd.is_new_pair {
                        c.app.set_status(format!("Paired with {} ✓", upd.device.phone_name));
                        if !c.app.fullscreen_hidden {
                            c.app.fullscreen_hidden = false;
                            let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                            c.app.show_hud(HudKind::PhoneTransfer, 3800);
                            c.sync_window_geometry();
                        }
                    } else if c.app.config.phone_drop.phone_battery_alerts
                        && upd.via_route != PhoneConnectionRoute::Offline
                        && !c.app.fullscreen_hidden
                    {
                        if let Some(bat) = upd.battery_pct {
                            if bat == 100 && c.app.phone_charging && c.app.phone_last_battery_alert != Some(100) {
                                c.app.phone_last_battery_alert = Some(100);
                                let now = get_tick_ms();
                                c.app.phone_notif_banner = None;
                                c.app.phone_continuity_banner = Some(PhoneContinuityBanner::Generic {
                                    title: format!("{} Fully Charged (100%)", upd.device.phone_name),
                                    subtitle: "Unplug charger".into(),
                                    is_err: false,
                                    expires_ms: now + 4500,
                                });
                                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                c.app.show_hud(HudKind::PhoneContinuity, 4500);
                                c.sync_window_geometry();
                            } else if bat <= 15 && !c.app.phone_charging && c.app.phone_last_battery_alert != Some(15) {
                                c.app.phone_last_battery_alert = Some(15);
                                let now = get_tick_ms();
                                c.app.phone_notif_banner = None;
                                c.app.phone_continuity_banner = Some(PhoneContinuityBanner::Generic {
                                    title: format!("{} Low Battery ({bat}%)", upd.device.phone_name),
                                    subtitle: "Connect charger soon".into(),
                                    is_err: true,
                                    expires_ms: now + 5200,
                                });
                                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                c.app.show_hud(HudKind::PhoneContinuity, 5200);
                                c.sync_window_geometry();
                            } else if (20..=95).contains(&bat) {
                                c.app.phone_last_battery_alert = None;
                            }
                        }
                    }
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_PHONE_PROGRESS => {
            with_ctx(|c| {
                if let Ok(pg) = c.app.phone_progress.lock() {
                    c.app.phone_progress_snap = pg.clone();
                }
                let snap = c.app.phone_progress_snap.clone();
                let dur = if snap.active { 60_000 } else { 4_200 };
                if !c.app.fullscreen_hidden {
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.app.show_hud(HudKind::PhoneTransfer, dur);
                    c.sync_window_geometry();
                }
                if snap.finished && !snap.success {
                    if let Some(ref e) = snap.error {
                        c.app.set_status(format!("Phone transfer failed: {e}"));
                    }
                } else if snap.finished && snap.success && snap.sending {
                    c.app.set_status(snap.pill_text());
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PHONE_PROBE_REQ => {
            with_ctx(|c| {
                if let Some(dev) = c.app.config.phone_drop.paired_device.clone() {
                    spawn_probe_phone_status(
                        c.hwnd,
                        dev,
                        c.app.config.phone_drop.pair_token.clone(),
                        c.app.phone_pair_mailbox.clone(),
                    );
                }
            });
            LRESULT(0)
        }
        WM_APP_PHONE_DROP_FILE => {
            with_ctx(|c| {
                let files = c
                    .app
                    .phone_drop_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect::<Vec<_>>())
                    .unwrap_or_default();
                if let Some(last) = files.last().cloned() {
                    let paths: Vec<std::path::PathBuf> =
                        files.iter().map(|f| f.path.clone()).collect();
                    c.app.shelf.add_paths(paths);
                    c.app.shelf_mode = crate::app::ShelfMode::Files;
                    c.app.seg_shelf_t.snap(0.0);
                    let now = get_tick_ms();
                    c.app.phone_recv_banner = Some((last.clone(), now + 7000));
                    c.app.fullscreen_hidden = false;
                    c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.app.show_hud(HudKind::PhoneTransfer, 7000);
                    c.app.set_status(format!(
                        "Received {} ({}) from {} ({})",
                        last.file_name,
                        crate::widgets::phone_drop::format_human_bytes(last.size_bytes),
                        last.phone_name,
                        last.via_route
                    ));
                    c.sync_window_geometry();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_PHONE_RING_REQ => {
            with_ctx(|c| {
                c.app.trigger_find_my_phone(c.hwnd);
            });
            LRESULT(0)
        }
        WM_APP_PHONE_CONTINUITY => {
            with_ctx(|c| {
                let events = c
                    .app
                    .phone_continuity_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect::<Vec<_>>())
                    .unwrap_or_default();
                for ev in events {
                    let now = get_tick_ms();
                    match ev {
                        ContinuityEvent::ClipboardText { text, phone_name, via_route } => {
                            if crate::widgets::phone_drop::looks_like_binary_clipboard_garbage(&text) {
                                logger::warn("[continuity] ignored binary/corrupted text clipboard from phone");
                            } else {
                                c.app.record_remote_clip_text(&text, now);
                                let _ = clipboard::write_text(c.hwnd, &text);
                                c.app.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                                let fname = friendly_phone_display_name(&phone_name);
                                let preview: String = text.trim().replace('\n', " ").chars().take(72).collect();
                                c.app.phone_notif_banner = None;
                                c.app.phone_notif_reply_open = false;
                                c.app.phone_continuity_banner = Some(PhoneContinuityBanner::ClipboardText {
                                    phone_name: fname.clone(),
                                    preview,
                                    via_route,
                                    expires_ms: now + 4400,
                                });
                                c.app.set_status(format!("Clipboard synced from {fname}"));
                                if !c.app.fullscreen_hidden {
                                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                    c.app.show_hud(HudKind::PhoneContinuity, 4400);
                                    c.sync_window_geometry();
                                }
                            }
                        }
                        ContinuityEvent::ClipboardImage { file_name, bytes, phone_name, via_route } => {
                            let mime = crate::widgets::phone_drop::detect_clipboard_image_mime(&bytes);
                            let att = crate::widgets::gemini::ImageAttachment {
                                bytes: bytes.clone(),
                                mime_type: mime.into(),
                                label: file_name,
                                width: 0,
                                height: 0,
                            };
                            c.app.record_remote_clip_image(&bytes, now);
                            if let Err(e) = clipboard::write_image(c.hwnd, &att) {
                                logger::warn(&format!("[continuity] clipboard write_image failed: {e}"));
                            }
                            c.app.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                            let fname = friendly_phone_display_name(&phone_name);
                            c.app.phone_notif_banner = None;
                            c.app.phone_notif_reply_open = false;
                            c.app.phone_continuity_banner = Some(PhoneContinuityBanner::ClipboardImage {
                                phone_name: fname.clone(),
                                image_id: now,
                                bytes,
                                via_route,
                                expires_ms: now + 4400,
                            });
                            c.app.set_status(format!("Image synced to clipboard from {fname}"));
                            if !c.app.fullscreen_hidden {
                                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                c.app.show_hud(HudKind::PhoneContinuity, 4400);
                                c.sync_window_geometry();
                            }
                        }
                        ContinuityEvent::OpenUrl { url, phone_name, via_route } => {
                            match open_url_in_default_browser(&url) {
                                Ok(()) => {
                                    logger::event(&format!("[continuity] opened URL '{url}' from '{phone_name}' ({via_route})"));
                                    c.app.phone_notif_banner = None;
                                    c.app.phone_notif_reply_open = false;
                                    c.app.phone_continuity_banner = Some(PhoneContinuityBanner::Generic {
                                        title: format!("Opened link from {}", friendly_phone_display_name(&phone_name)),
                                        subtitle: format!("{via_route} · {url}"),
                                        is_err: false,
                                        expires_ms: now + 4200,
                                    });
                                    c.app.set_status(format!("Opened link from {phone_name}"));
                                    if !c.app.fullscreen_hidden {
                                        let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                        c.app.show_hud(HudKind::PhoneContinuity, 4200);
                                        c.sync_window_geometry();
                                    }
                                }
                                Err(e) => c.app.set_status(e),
                            }
                        }
                        ContinuityEvent::ContinuityPhoto { path, file_name, phone_name, via_route, target_ai } => {
                            if target_ai {
                                let id = c.app.next_attach_id();
                                match crate::widgets::gemini::load_universal_file(id, &path) {
                                    Ok(att) => {
                                        c.app.attach_universal(att);
                                        c.app.expand_page(CarouselPage::Ai);
                                        c.app.focused_field = crate::app::FocusedField::AiPrompt;
                                        c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                                        c.app.set_status(format!("Camera photo from {phone_name} attached to AI"));
                                    }
                                    Err(e) => c.app.set_status(e),
                                }
                            } else {
                                let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                                c.app.shelf.add_paths(vec![path.clone()]);
                                c.app.shelf_mode = crate::app::ShelfMode::Files;
                                c.app.seg_shelf_t.snap(0.0);
                                c.app.phone_recv_banner = Some((
                                    crate::widgets::phone_drop::ReceivedPhoneFile {
                                        path,
                                        file_name: file_name.clone(),
                                        phone_name: friendly_phone_display_name(&phone_name),
                                        size_bytes,
                                        via_route: via_route.clone(),
                                    },
                                    now + 7000,
                                ));
                                c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                                c.app.set_status(format!("Photo from {phone_name} added to Shelf"));
                                if !c.app.fullscreen_hidden {
                                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                    c.app.show_hud(HudKind::PhoneTransfer, 7000);
                                }
                            }
                            c.sync_window_geometry();
                        }
                        ContinuityEvent::PhoneNotification { phone_name, app_name, title, body, is_call, can_reply, reply_key, via_route } => {
                            c.app.push_inbox_notification(
                                StoredNotificationSource::Phone,
                                app_name.clone(),
                                title.clone(),
                                body.clone(),
                                can_reply,
                                reply_key.clone(),
                                is_call,
                            );
                            if !c.app.deep_focus_active
                                && c.app.config.phone_drop.phone_notifications_in_notch
                                && !c.app.fullscreen_hidden
                            {
                                logger::event(&format!("[continuity] phone notif from '{phone_name}' ({app_name}, call={is_call}, reply={can_reply}, via={via_route})"));
                                let dur = if is_call { 10_000 } else { 6_500 };
                                c.app.phone_notif_reply_open = false;
                                c.app.phone_notif_banner = Some(PhoneNotifBanner {
                                    phone_name: friendly_phone_display_name(&phone_name),
                                    app_name,
                                    title,
                                    body,
                                    is_call,
                                    can_reply,
                                    reply_key,
                                    expires_ms: now + dur,
                                });
                                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                c.app.show_hud(HudKind::PhoneContinuity, dur);
                                c.sync_window_geometry();
                            }
                        }
                        ContinuityEvent::RemoteMedia { action, session_id, seek_ms } => {
                            if let Some(ctrl) = &c.app.media_ctrl {
                                ctrl.send(crate::widgets::media::MediaCommand::SessionControl {
                                    session_id,
                                    action,
                                    seek_ms,
                                });
                                c.app.media = ctrl.snapshot();
                                c.app.sync_remote_pc_status();
                            }
                        }
                        ContinuityEvent::RemoteVolume { volume_pct, toggle_mute } => {
                            if let Some(ep) = &c.app.audio_endpoint {
                                if toggle_mute {
                                    ep.toggle_mute();
                                } else if let Some(v) = volume_pct {
                                    ep.set_volume((v.min(100) as f32) / 100.0);
                                }
                                c.app.volume = ep.current();
                                c.app.sync_remote_pc_status();
                                if !c.app.fullscreen_hidden {
                                    c.app.show_hud(HudKind::Volume, 2000);
                                    c.sync_window_geometry();
                                }
                            }
                        }
                        ContinuityEvent::RemoteBrightness { brightness_pct } => {
                            c.app.brightness_level = brightness_pct;
                            c.app.brightness_bar_t.set_target(brightness_pct as f32 / 100.0);
                            c.hud_monitors.sync_last_brightness(brightness_pct);
                            c.app.sync_remote_pc_status();
                            if !c.app.fullscreen_hidden {
                                c.app.show_hud(HudKind::Brightness, 2000);
                                c.sync_window_geometry();
                            }
                        }
                        ContinuityEvent::RemoteLockPc => {
                            logger::event("[continuity] Remote Lock PC executed from Phone");
                            crate::widgets::phone_drop::lock_workstation();
                        }
                        ContinuityEvent::RemoteSleepPc => {
                            logger::event("[continuity] Remote Sleep PC executed from Phone");
                            let _ = sleep_workstation();
                        }
                        ContinuityEvent::RemoteMonitorOff => {
                            logger::event("[continuity] Remote Screen Off executed from Phone");
                            turn_off_monitor();
                        }
                        ContinuityEvent::RemoteFocusAction(v) => {
                            let act = v
                                .get("action")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_ascii_lowercase();
                            match act.as_str() {
                                "toggle_play" => c.handle_action(UiAction::FocusTogglePlayPause),
                                "toggle_timer" => c.handle_action(UiAction::FocusTimerToggle),
                                "reset_timer" => c.handle_action(UiAction::FocusTimerReset),
                                "toggle_dnd" => c.handle_action(UiAction::FocusToggleDeepMode),
                                "set_minutes" => {
                                    if let Some(m) = v.get("minutes").and_then(|x| x.as_u64()) {
                                        c.handle_action(UiAction::FocusTimerPreset(m.clamp(1, 180) as u32));
                                    }
                                }
                                "toggle_sound" => {
                                    if let Some(sid) = v.get("sound_id").and_then(|x| x.as_str()) {
                                        if let Some(kind) = FocusSoundKind::from_id(sid) {
                                            c.handle_action(UiAction::ToggleFocusSoundMix(kind));
                                        }
                                    }
                                }
                                "set_sound_volume" => {
                                    if let Some(sid) = v.get("sound_id").and_then(|x| x.as_str()) {
                                        if let Some(kind) = FocusSoundKind::from_id(sid) {
                                            let vol = v.get("volume").and_then(|x| x.as_f64()).unwrap_or(0.75) as f32;
                                            c.app.config.focus_mixer_volumes[kind.index()] = vol.clamp(0.0, 1.0);
                                            c.app.sync_focus_sound_mix();
                                        }
                                    }
                                }
                                "master_volume" => {
                                    let vol = v.get("volume").and_then(|x| x.as_f64()).unwrap_or(0.7) as f32;
                                    c.handle_action(UiAction::FocusSetVolume(vol));
                                }
                                "apply_mix" => {
                                    if let Some(nm) = v.get("name").and_then(|x| x.as_str()) {
                                        c.handle_action(UiAction::ApplyFocusCustomMix(nm.to_string()));
                                    }
                                }
                                "save_mix" => c.handle_action(UiAction::SaveFocusCustomMix),
                                "delete_mix" => {
                                    if let Some(nm) = v.get("name").and_then(|x| x.as_str()) {
                                        c.handle_action(UiAction::DeleteFocusCustomMix(nm.to_string()));
                                    }
                                }
                                _ => {}
                            }
                        }
                        ContinuityEvent::RemoteWebcamFrame { jpeg } => {
                            c.app.phone_webcam_jpeg = Some(jpeg);
                            c.app.phone_webcam_seq = c.app.phone_webcam_seq.wrapping_add(1);
                            c.app.phone_webcam_last_rx_ms = now;
                            if !c.app.mirror_use_phone_cam {
                                c.app.mirror_use_phone_cam = true;
                                c.app.sync_webcam_activation(c.hwnd);
                            }
                        }
                        ContinuityEvent::StatusToast { title, subtitle, is_error } => {
                            c.app.phone_notif_banner = None;
                            c.app.phone_notif_reply_open = false;
                            c.app.phone_continuity_banner = Some(PhoneContinuityBanner::Generic {
                                title: title.clone(),
                                subtitle: subtitle.clone(),
                                is_err: is_error,
                                expires_ms: now + 3600,
                            });
                            c.app.set_status(if is_error { format!("{title}: {subtitle}") } else { title });
                            if !c.app.fullscreen_hidden {
                                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                c.app.show_hud(HudKind::PhoneContinuity, 3600);
                                c.sync_window_geometry();
                            }
                        }
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PHONE_GALLERY_READY => {
            with_ctx(|c| {
                c.app.phone_gallery_loading = false;
                if let Some(res) = c.app.phone_gallery_mailbox.lock().ok().and_then(|mut g| g.take()) {
                    c.app.phone_gallery_perm_missing = !res.permission_granted;
                    match res.items {
                        Ok(items) => {
                            c.app.phone_gallery_items = items;
                            c.app.phone_gallery_error = None;
                        }
                        Err(e) => {
                            c.app.phone_gallery_error = Some(e);
                        }
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PHONE_PHOTO_READY => {
            with_ctx(|c| {
                if let Some(dl) = c.app.phone_photo_mailbox.lock().ok().and_then(|mut g| g.take()) {
                    match dl.result {
                        Ok(path) => match dl.action {
                            PhonePhotoAction::QuickLook => {
                                c.app.open_lightbox(c.hwnd, LightboxTarget::PhonePhoto(path));
                            }
                            PhonePhotoAction::DownloadCopy => {
                                let dst_dir = c.app.config.phone_drop.effective_receive_dir();
                                let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("phone_photo.jpg");
                                let dst = dst_dir.join(fname);
                                let _ = std::fs::copy(&path, &dst);
                                if let Some(att) = clipboard::load_image_file(&path) {
                                    let _ = clipboard::write_image(c.hwnd, &att);
                                }
                                c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                                c.app.set_status(format!("Saved & copied {fname}"));
                            }
                            PhonePhotoAction::SendToAi => {
                                let id = c.app.next_attach_id();
                                match crate::widgets::gemini::load_universal_file(id, &path) {
                                    Ok(att) => {
                                        c.app.attach_universal(att);
                                        c.app.expand_page(CarouselPage::Ai);
                                        c.app.focused_field = FocusedField::AiPrompt;
                                        c.focus_for_typing(true);
                                        c.app.set_status("Attached phone photo to Ask AI");
                                    }
                                    Err(e) => c.app.set_status(e),
                                }
                            }
                        },
                        Err(e) => c.app.set_status(e),
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PHONE_REPLY_DONE => {
            with_ctx(|c| {
                if let Some(r) = c.app.phone_reply_mailbox.lock().ok().and_then(|mut g| g.take()) {
                    match r.result {
                        Ok(route) => {
                            c.app.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                            c.app.set_status(format!("Reply sent ({route}) ✓"));
                        }
                        Err(e) => c.app.set_status(format!("Reply failed: {e}")),
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_DICTATION_DONE => {
            with_ctx(|c| {
                let res_opt = c
                    .app
                    .dictation_mailbox
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take());
                c.app.dictation_processing = false;
                if c.app.hud_kind == Some(HudKind::Dictation) {
                    c.app.hud_kind = None;
                }
                if let Some(res) = res_opt {
                    match res.text {
                        Ok(txt) => {
                            let cnt = txt.chars().count();
                            match inject_text_into_active_app(c.hwnd, &txt) {
                                Ok(()) => c.app.set_status(format!("Dictated {cnt} chars")),
                                Err(e) => c.app.set_status(e),
                            }
                        }
                        Err(e) => c.app.set_status(e),
                    }
                }
                c.app.recompute_targets();
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PREVIEW_DAILY_GLANCE => {
            with_ctx(|c| {
                c.app.fullscreen_hidden = false;
                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                c.app.trigger_smart_greeting(c.hwnd);
                c.sync_window_geometry();
            });
            LRESULT(0)
        }
        WM_APP_OPEN_SETTINGS => {
            with_ctx(|c| {
                settings_window::open_or_focus(
                    c.hwnd,
                    &c.app.config,
                    &c.app.api_key,
                    &c.app.monitors,
                    SettingsSection::General,
                );
            });
            LRESULT(0)
        }
        WM_APP_REFRESH_MODELS => {
            with_ctx(|c| {
                c.handle_action(UiAction::AiRefreshModels);
            });
            LRESULT(0)
        }
        WM_APP_WAKE_EXISTING => {
            with_ctx(|c| {
                logger::info("Received WM_APP_WAKE_EXISTING from secondary launch; waking notch");
                c.app.fullscreen_hidden = false;
                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                if c.app.lifecycle == NotchLifecycle::Hidden
                    || c.app.lifecycle == NotchLifecycle::EyesPeek
                {
                    c.app.wake_collapsed();
                } else {
                    c.app.recompute_targets();
                }
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_CLIP_URL_META => {
            with_ctx(|c| {
                let updates = drain_url_meta_updates();
                if !updates.is_empty() {
                    for u in updates {
                        if let Some(entry) = c.app.clipboard_history.items.iter_mut().find(|e| e.id == u.entry_id) {
                            entry.url_meta = Some(u.meta);
                        }
                    }
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_TRANSFORM_DONE => {
            with_ctx(|c| {
                if let Some(res) = transform_window::take_transform_result() {
                    if let Some(presets) = res.updated_presets {
                        c.app.config.transform_presets = presets;
                        let _ = crate::config::save_config(&c.app.config);
                    }
                    match res.outcome {
                        Ok(out) => {
                            c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                            match out.save_target {
                                crate::widgets::transform_studio::SaveTarget::Shelf => {
                                    c.app.shelf.add_paths(out.outputs);
                                    c.app.shelf_mode = ShelfMode::Files;
                                    c.app.expand_page(CarouselPage::Shelf);
                                }
                                crate::widgets::transform_studio::SaveTarget::SendToPhone => {
                                    c.app.shelf.add_paths(out.outputs.clone());
                                    c.app.send_files_to_paired_phone(c.hwnd, out.outputs);
                                }
                                _ => {}
                            }
                            c.app.set_status(out.summary);
                        }
                        Err(e) => c.app.set_status(format!("Transform error: {e}")),
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_BASKET_ACTION => {
            with_ctx(|c| {
                if let Some(payload) = basket_window::take_basket_drop() {
                    match payload.intent {
                        BasketTileIntent::ShelfDrop => {
                            let added = c.app.shelf.add_paths(payload.paths);
                            c.app.shelf_mode = ShelfMode::Files;
                            c.app.seg_shelf_t.snap(0.0);
                            c.app.shelf_drop_bounce_t.snap(0.72);
                            c.app.shelf_drop_bounce_t.set_target(1.0);
                            c.app.expand_page(CarouselPage::Shelf);
                            c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                            c.app.set_status(format!("Added {added} item(s) via Basket"));
                        }
                        BasketTileIntent::TransformStudio => {
                            transform_window::open_with_files(
                                c.hwnd,
                                payload.paths,
                                c.app.config.transform_presets.clone(),
                            );
                        }
                        BasketTileIntent::SendToPhone => {
                            c.app.shelf.add_paths(payload.paths.clone());
                            c.app.send_files_to_paired_phone(c.hwnd, payload.paths);
                        }
                        BasketTileIntent::AskAi => {
                            let mut attached = 0usize;
                            for p in payload.paths {
                                let nid = c.app.next_attach_id();
                                if let Ok(att) = crate::widgets::gemini::load_universal_file(nid, &p) {
                                    c.app.attach_universal(att);
                                    attached += 1;
                                }
                            }
                            c.app.expand_page(CarouselPage::Ai);
                            c.app.focused_field = FocusedField::AiPrompt;
                            c.focus_for_typing(true);
                            c.app.set_status(format!("Attached {attached} item(s) to Ask AI"));
                        }
                    }
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_CHECK_UPDATES_NOW => {
            update_checker::spawn_check_github_updates(hwnd, shared_update_mailbox(), 0);
            with_ctx(|c| {
                c.app.set_status("Checking GitHub Releases...");
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_UPDATE_CHECK_DONE => {
            if let Some(res) = shared_update_mailbox().lock().ok().and_then(|mut g| g.take()) {
                with_ctx(|c| {
                    if let Some(upd) = res.update {
                        let ver = upd.version_tag.clone();
                        c.app.available_update = Some(upd);
                        c.app.update_pill_dismissed = false;
                        c.app.update_pill_t.set_target(1.0);
                        c.app.set_status(format!("Update {ver} available"));
                        c.app.recompute_targets();
                        c.sync_window_geometry();
                    } else if let Some(err) = res.error {
                        logger::warn(&format!("[update] check failed: {err}"));
                    }
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        WM_APP_TEST_LAB_ACTION => {
            let code = wparam.0 as u32;
            with_ctx(|c| {
                c.run_test_lab_action(code);
            });
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let sub_msg = (lparam.0 & 0xFFFF) as u32;
            if sub_msg == WM_RBUTTONUP {
                logger::event("Tray icon right-clicked -> opening menu");
                let snap_opt = with_ctx(|c| {
                    (c.hwnd, c.app.config.clone(), c.app.monitors.clone())
                });
                if let Some((thwnd, tcfg, tmons)) = snap_opt {
                    let action_opt = show_tray_menu(thwnd, &tcfg, &tmons);
                    if let Some(act) = action_opt {
                        with_ctx(|c| {
                            let wants_focus = c.app.apply_tray_action(c.hwnd, act);
                            if wants_focus {
                                c.focus_for_typing(true);
                            }
                            c.sync_window_geometry();
                        });
                    }
                }
            } else if sub_msg == WM_LBUTTONUP {
                with_ctx(|c| {
                    logger::event("Tray icon left-clicked -> toggle expand");
                    if c.app.lifecycle == NotchLifecycle::Expanded {
                        c.app.collapse_to_pill();
                        c.focus_for_typing(false);
                    } else {
                        c.app.expand_page(c.app.default_open_page());
                    }
                    c.sync_window_geometry();
                });
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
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

#[inline]
fn is_point_inside_rounded_rect(
    px: f32,
    py: f32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    r_top: f32,
    r_bot: f32,
) -> bool {
    if px < left || px > right || py < top || py > bottom {
        return false;
    }
    let hw = ((right - left) * 0.5).max(0.0);
    let hh = ((bottom - top) * 0.5).max(0.0);
    let rt = r_top.clamp(0.0, hw.min(hh));
    let rb = r_bot.clamp(0.0, hw.min(hh));

    if rt > 0.0 && py < top + rt {
        if px < left + rt {
            let dx = (left + rt) - px;
            let dy = (top + rt) - py;
            return dx * dx + dy * dy <= rt * rt;
        }
        if px > right - rt {
            let dx = px - (right - rt);
            let dy = (top + rt) - py;
            return dx * dx + dy * dy <= rt * rt;
        }
    }
    if rb > 0.0 && py > bottom - rb {
        if px < left + rb {
            let dx = (left + rb) - px;
            let dy = py - (bottom - rb);
            return dx * dx + dy * dy <= rb * rb;
        }
        if px > right - rb {
            let dx = px - (right - rb);
            let dy = py - (bottom - rb);
            return dx * dx + dy * dy <= rb * rb;
        }
    }
    true
}

/// Returns `true` ONLY when `(lx, ly)` in canvas DIPs is strictly inside the
/// **unstretched** base Notch silhouette (or an interactive detached pill),
/// excluding any outer transparent margin, drop shadow, or outward magnetic
/// edge-stretch bulge so clicks in the hover/stretch zone always pass through.
fn is_point_inside_base_notch(app: &AppState, lx: f32, ly: f32, lbtn_down: bool) -> bool {
    if app.lifecycle == NotchLifecycle::Hidden && app.visibility_t.value < 0.02 {
        if (app.config.top_edge_hint || lbtn_down || app.drag_hover) && !app.fullscreen_hidden {
            let cx = CANVAS_LOGICAL_W * 0.5;
            let half_trig = app.config.hidden_trigger_width_px.clamp(36.0, 180.0) * 0.5;
            let trig_h = app.config.hidden_trigger_height_px.clamp(3.0, 10.0);
            return lx >= cx - half_trig && lx <= cx + half_trig && ly >= 0.0 && ly <= trig_h;
        }
        return false;
    }

    if !app.fullscreen_hidden && app.lifecycle != NotchLifecycle::EyesPeek {
        for (vis_val, bounds) in [
            (app.side_rec.vis_t.value, app.side_rec.base_bounds_dip),
            (app.side_focus.vis_t.value, app.side_focus.base_bounds_dip),
        ] {
            if vis_val > 0.05 {
                if let Some((l, t, r, b)) = bounds {
                    let rad = (b - t) * 0.49;
                    if is_point_inside_rounded_rect(lx, ly, l, t, r, b, rad, rad) {
                        return true;
                    }
                }
            }
        }
    }

    let sc = app.effective_scale();
    let pw = app.pill_w.value.max(16.0);
    let ph = app.pill_h.value.max(2.0);
    let cx = CANVAS_LOGICAL_W * 0.5;
    let left = cx - pw * 0.5;
    let right = cx + pw * 0.5;
    let top = app.notch_top_y_dip;
    let bottom = top + ph;

    let is_island = app.lifecycle != NotchLifecycle::EyesPeek
        && app.config.shape_mode == NotchShapeMode::DynamicIsland;
    let r_bot = app.bottom_r.value.clamp(0.0, (pw * 0.5).min(ph * 0.5));
    let r_top = if is_island {
        let ex = app.expand_t.value.clamp(0.0, 1.0);
        (ph * 0.49 + (app.bottom_r.value.max(22.0) - ph * 0.49) * ex)
            .min(ph * 0.49)
            .max(6.0)
    } else {
        0.0
    };
    let eff_r_bot = if is_island { r_top } else { r_bot };
    if is_point_inside_rounded_rect(lx, ly, left, top, right, bottom, r_top, eff_r_bot) {
        return true;
    }

    // Detached interactive Translation pill below Notch (when visible)
    let tr_t = app.translation_pill.pill_t.value.clamp(0.0, 1.0);
    if tr_t > 0.05 && app.visibility_t.value > 0.05 {
        let tr_y = top + ph + (-18.0 + 27.0 * tr_t);
        if is_point_inside_rounded_rect(lx, ly, cx - 204.0, tr_y, cx + 204.0, tr_y + 68.0, 16.0, 16.0) {
            return true;
        }
    }

    // Detached interactive GitHub Update pill below Notch
    if app.update_pill_t.value > 0.05 && app.visibility_t.value > 0.05 && !app.update_pill_dismissed {
        if let Some((ul, ut, uw, uh)) = app.update_pill_bounds_dip {
            if lx >= ul && lx <= ul + uw && ly >= ut && ly <= ut + uh {
                return true;
            }
        }
    }

    // Dual Live Activities detached right bubble (when split in compact mode)
    let split_t = app.split_gap_t.value.clamp(0.0, 1.0);
    if app.lifecycle != NotchLifecycle::EyesPeek && app.expand_t.value < 0.20 && split_t > 0.05 {
        let acts = app.live_activities(get_tick_ms());
        if let Some(sec_act) = acts.get(1) {
            let bw = match sec_act {
                crate::app::LiveActivity::ProcessActive => 68.0 * sc,
                _ => 38.0 * sc,
            };
            let ear = app.ear_r.value * app.visibility_t.value.clamp(0.18, 1.0);
            let gap = 8.0 * sc * split_t;
            let bx = right + ear * 0.35 + gap - bw * (1.0 - split_t) * 0.5;
            if is_point_inside_rounded_rect(lx, ly, bx, top, bx + bw, bottom, ph * 0.49, ph * 0.49) {
                return true;
            }
        }
    }

    false
}

#[inline]
fn is_any_mouse_button_down() -> bool {
    unsafe {
        let bits = GetAsyncKeyState(VK_LBUTTON.0 as i32)
            | GetAsyncKeyState(VK_RBUTTON.0 as i32)
            | GetAsyncKeyState(VK_MBUTTON.0 as i32);
        (bits as u16 & 0x8000) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::win32::fullscreen::MonitorRect;
    use windows::Win32::Foundation::RECT;

    #[test]
    fn base_notch_hit_test_excludes_outer_stretch_zone_and_corners() {
        let mons = vec![MonitorRect {
            name: "Primary".into(),
            rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            is_primary: true,
        }];
        let mut app = AppState::new(AppConfig::default(), String::new(), mons, 1.0);
        app.lifecycle = NotchLifecycle::Collapsed;
        app.pill_w.snap(240.0);
        app.pill_h.snap(36.0);
        app.bottom_r.snap(16.0);
        app.notch_top_y_dip = 0.0;
        // Simulate active outward bottom stretch bulge
        app.edge_bulge_y.snap(14.0);

        let cx = CANVAS_LOGICAL_W * 0.5;
        // Strictly inside base Notch
        assert!(is_point_inside_base_notch(&app, cx, 18.0, false));
        // 1.5px below unstretched base Notch (inside magnetic stretch zone) -> click-through!
        assert!(!is_point_inside_base_notch(&app, cx, 37.5, false));
        // 1px left of unstretched left wall -> click-through!
        assert!(!is_point_inside_base_notch(&app, cx - 121.0, 18.0, false));
        // Outer bottom-left corner outside radius 16 -> click-through!
        assert!(!is_point_inside_base_notch(&app, cx - 119.5, 35.5, false));
    }
}
