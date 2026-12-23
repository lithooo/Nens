//! Core application state, 3-state auto-hide lifecycle, damped spring physics,
//! carousel navigation, ambient color transitions, and event-driven actions.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::config::{
    AiMode, AppConfig, ExpandedSizePreset, FocusCustomMix, FocusSoundKind, MascotExpression,
    MotionPreset, NotchPowerMode, NotchShapeMode, PageId, RecFormat, RecFps, RecQuality,
    RecResolution, RecTarget,
};
use crate::logger;
use crate::render::markdown::{parse_markdown_blocks, MdBlock};
use crate::util::clipboard;
use crate::util::spring::{exp_lerp, Spring};
use crate::util::text_editor::MultilineEditor;
use crate::widgets::audio_capture::{RecordingVisualState, VoiceRecorder};
use crate::widgets::audio_power::{
    enumerate_app_audio_sessions, enumerate_audio_outputs, query_battery_state,
    set_default_audio_output, AppAudioSession, AudioEndpointMonitor, AudioOutputDevice,
    BatteryState, VolumeState,
};
use crate::widgets::audio_visualizer::AudioLoopbackVisualizer;
use crate::widgets::clipboard_history::{ClipboardHistory, ClipboardPayload, SmartClipKind};
use crate::widgets::dictation::{
    spawn_dictate_audio, DictationMailbox,
};
use crate::widgets::focus_sounds::FocusSoundEngine;
use crate::widgets::gemini::{
    load_saved_ai_chats, load_universal_file, make_chat_title, save_saved_ai_chats,
    spawn_fetch_models, spawn_gemini_request, spawn_instant_translate, AiMailbox, AiModelsMailbox,
    AiStreamMailbox, AiTurn, AudioAttachment, ImageAttachment, SavedAiChat, TranslateResult,
    UniversalAttachment,
};
use crate::widgets::gemini_live::{GeminiLiveSession, LiveUiSnapshot};
use crate::widgets::hud_monitors::{
    spawn_fetch_local_weather, DeviceEventInfo, LocalWeatherSnapshot, PrivacyState,
    ResourceSpikeAlert, SystemStats,
};
use crate::widgets::lyrics::{
    active_line_index, make_track_key, spawn_lyrics_fetch, LyricsCache, LyricsMailbox, LyricsState,
    TrackLyrics,
};
use crate::widgets::media::{MediaCommand, MediaController, MediaSnapshot};
use crate::widgets::media_preview::{classify_preview_path, MediaPreviewPlayer, PdfPreviewState, PreviewKind};
use crate::widgets::notifications::{send_quick_reply, NotchNotification, NotificationMonitor};
use crate::widgets::phone_drop::{
    detect_pc_name, encode_qr, extract_first_http_url, launch_bluetooth_send,
    open_url_in_default_browser, spawn_download_phone_photo,
    spawn_fetch_phone_gallery, spawn_open_url_on_phone, spawn_probe_phone_status,
    spawn_reply_phone_notification, spawn_request_continuity_camera, spawn_ring_phone,
    spawn_send_clipboard_image_to_phone, spawn_send_clipboard_text_to_phone,
    spawn_send_files_to_phone, PhoneConnectionRoute, PhoneContinuityMailbox,
    PhoneDropDaemon,
    PhoneDropMailbox, PhoneDropServer, PhoneGalleryItem, PhoneGalleryMailbox, PhonePairMailbox,
    PhonePhotoAction, PhonePhotoMailbox, PhoneProgressState, PhoneReplyMailbox,
    PhoneTransferProgress, ReceivedPhoneFile, RemoteBatteryHealthSnapshot,
    RemoteClipboardItem, RemoteClipboardLatestSnapshot, RemoteFocusGuardSnapshot,
    RemoteLiveTickerItemSnapshot, RemoteLiveTickerSnapshot, RemotePcStatusSnapshot,
    RemoteRecorderSnapshot, SharedRemotePcStatus,
};
use crate::widgets::update_checker::AvailableUpdate;
use crate::widgets::prayer::{PrayerKind, PrayerManager};
use crate::widgets::process_monitor::ProcessMonitorState;
use crate::widgets::screen_recorder::{RecordJobOptions, ScreenRecorder, ScreenRecorderState};
use crate::widgets::shelf::ShelfStore;
use crate::widgets::tts::{TtsEngine, TtsPlaybackState};
use crate::widgets::ui_sounds::{play_ui_sound_profile, UiSoundKind};
use crate::widgets::webcam::{WebcamFrameState, WebcamMirror};
use crate::win32::fullscreen::MonitorRect;
use crate::win32::hooks::{
    pick_any_attachment_file, play_prayer_chime, save_image_file_dialog, TrayAction,
};
use crate::win32::settings_window::SettingsSection;


mod actions;
mod frame;
mod odometer;
mod side_islands;
mod state;

#[cfg(test)]
pub use actions::{clamp_lyrics_offset_ms, composite_snip_annotations_onto_bgra};

pub use frame::{resolve_closed_notch_scroll, ClosedNotchWheelOutcome, WheelZone};
pub use odometer::*;
pub use side_islands::*;
pub use state::*;

#[inline]
pub fn get_tick_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

pub fn next_epoch_session_id() -> u64 {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_else(|_| get_tick_ms());
    let bump = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ms.saturating_add(bump).max(1)
}

pub(super) fn open_shell_target(url: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::RECT;

    fn test_monitors() -> Vec<MonitorRect> {
        vec![
            MonitorRect {
                name: "Primary".into(),
                rect: RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
                is_primary: true,
            },
            MonitorRect {
                name: "Secondary".into(),
                rect: RECT { left: 1920, top: 0, right: 3840, bottom: 1080 },
                is_primary: false,
            },
        ]
    }

    #[test]
    fn outside_click_collapses_and_uses_dedicated_timer() {
        let mut cfg = AppConfig::default();
        cfg.hide_delay_secs = 8.0;
        cfg.outside_click_hide_delay_secs = 1.0;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.expand_page(CarouselPage::Music);
        assert_eq!(app.lifecycle, NotchLifecycle::Expanded);

        app.collapse_from_outside_click();
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);
        assert!(app.collapsed_via_outside_click);
        let since = app.collapsed_since.unwrap();

        // At 0.5s it should still stay Collapsed; by 1.2s (dedicated outside_click_hide_delay_secs) it hides!
        assert!(!app.evaluate_auto_hide(since + 500));
        assert!(app.evaluate_auto_hide(since + 1200));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
    }

    #[test]
    fn infinite_carousel_shortest_path_and_droplet_switch() {
        let mut cfg = AppConfig::default();
        cfg.motion_preset = MotionPreset::ReducedMotion;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        let last_idx = (app.enabled_pages().len() - 1) as f32;
        let last_page = *app.enabled_pages().last().unwrap();
        app.expand_page(last_page);
        app.page_pos.snap(last_idx);

        // Shortest path from last page to first page wraps +1 step forward rather than rewinding!
        app.set_carousel_target_shortest(CarouselPage::Music);
        assert!((app.page_pos.target - (last_idx + 1.0)).abs() < 0.01);

        // Monitor switch in ReducedMotion updates index directly and flags monitor_just_switched
        app.begin_monitor_switch(1);
        assert_eq!(app.config.monitor_index, 1);
        assert!(app.monitor_just_switched);
    }

    #[test]
    fn strict_wheel_zone_routing_isolated_inside_ai_and_shelf() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        app.expand_page(CarouselPage::Ai);
        app.ai_scroll_bounds_dip = Some((295.0, 90.0, 825.0, 290.0));
        app.ai_model_menu_bounds_dip = Some((295.0, 64.0, 560.0, 260.0));
        // Even at zero/min/max scroll boundaries, wheel INSIDE chat borders MUST scroll chat ONLY
        app.ai_scroll = 0.0;
        app.ai_max_scroll = 0.0;
        assert_eq!(app.classify_wheel_zone(560.0, 180.0, false), WheelZone::ScrollAiChat);
        assert_eq!(app.classify_wheel_zone(296.0, 91.0, false), WheelZone::ScrollAiChat);
        assert_eq!(app.classify_wheel_zone(824.0, 289.0, false), WheelZone::ScrollAiChat);

        // Outside chat borders (left/right outer margins before chevrons, top header, bottom page dots) switches tabs!
        assert_eq!(app.classify_wheel_zone(265.0, 180.0, false), WheelZone::SwitchTab);
        assert_eq!(app.classify_wheel_zone(855.0, 180.0, false), WheelZone::SwitchTab);
        assert_eq!(app.classify_wheel_zone(560.0, 22.0, false), WheelZone::SwitchTab);
        assert_eq!(app.classify_wheel_zone(560.0, 405.0, false), WheelZone::SwitchTab);

        // Model picker open intercepts wheel inside menu bounds
        app.ai_show_model_menu = true;
        assert_eq!(app.classify_wheel_zone(400.0, 150.0, false), WheelZone::ScrollModelMenu);
        app.ai_show_model_menu = false;

        // Shelf inner borders isolate scrolling strictly from outer margins
        app.expand_page(CarouselPage::Shelf);
        app.shelf_scroll_bounds_dip = Some((295.0, 72.0, 825.0, 220.0));
        assert_eq!(app.classify_wheel_zone(500.0, 140.0, false), WheelZone::ScrollShelfList);
        assert_eq!(app.classify_wheel_zone(268.0, 140.0, false), WheelZone::SwitchTab);

        // Lightbox active ignores wheel cleanly (or scrolls when previewing text)
        app.lightbox_target = Some(LightboxTarget::Clipboard(42));
        assert_eq!(app.classify_wheel_zone(500.0, 140.0, false), WheelZone::Ignore);
        app.text_preview = "Sample code\nline 2".into();
        assert_eq!(app.classify_wheel_zone(500.0, 140.0, false), WheelZone::ScrollLightbox);
    }

    #[test]
    fn ai_personas_web_toggle_edit_and_lightbox_transitions() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        app.expand_page(CarouselPage::Ai);
        assert!(!app.config.ai_web_search);
        app.execute_action(hwnd, UiAction::AiToggleWebSearch);
        assert!(app.config.ai_web_search);

        app.execute_action(hwnd, UiAction::AiSelectPersona("code".into()));
        assert_eq!(app.config.ai_active_persona, "code");
        assert!(!app.active_persona_instruction().is_empty());

        app.ai_history.push_back(crate::widgets::gemini::AiTurn {
            prompt: "Old question".into(),
            attachment_labels: vec![],
            has_image: false,
            has_voice: false,
            response: Some(Ok("Old answer".into())),
            model_used: "gemini-2.5-flash".into(),
            fallback_from: None,
            web_grounded: false,
            latency_ms: Some(900),
            input_tokens: Some(10),
            output_tokens: Some(20),
            sources: vec![],
        });
        app.execute_action(hwnd, UiAction::AiEditTurn(0));
        assert_eq!(app.ai_prompt, "Old question");
        assert_eq!(app.focused_field, FocusedField::AiPrompt);

        app.execute_action(hwnd, UiAction::LightboxOpenClip(7));
        assert_eq!(app.lightbox_target, Some(LightboxTarget::Clipboard(7)));
        assert_eq!(app.lightbox_t.target, 1.0);
        app.execute_action(hwnd, UiAction::LightboxClose);
        assert_eq!(app.lightbox_target, None);
        assert_eq!(app.lightbox_t.target, 0.0);
    }

    #[test]
    fn eyes_only_peek_lifecycle_and_auto_hide() {
        let mut cfg = AppConfig::default();
        cfg.mascot_eyes_enabled = true;
        cfg.mascot_peek_enabled = true;
        cfg.mascot_peek_interval_secs = 20.0;
        cfg.mascot_peek_duration_secs = 4.0;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
        let due = app.peek_next_ms;

        // Before peek interval -> stays Hidden
        assert!(!app.evaluate_auto_hide(due.saturating_sub(100)));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // At peek interval -> transitions to EyesPeek!
        assert!(app.evaluate_auto_hide(due));
        assert_eq!(app.lifecycle, NotchLifecycle::EyesPeek);
        assert_eq!(app.expand_t.target, 0.0);
        assert_eq!(app.visibility_t.target, 1.0);
        assert!(app.pill_w.target < 140.0);

        // Before duration finishes -> stays EyesPeek
        assert!(!app.evaluate_auto_hide(due + 2500));
        assert_eq!(app.lifecycle, NotchLifecycle::EyesPeek);

        // After peek duration -> smoothly glides back to Hidden
        assert!(app.evaluate_auto_hide(due + 4100));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
        assert_eq!(app.visibility_t.target, 0.0);
    }

    #[test]
    fn per_tab_expanded_size_morphs_cleanly_within_canvas_and_respects_overrides() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        app.expand_page(CarouselPage::Music);
        let (mw, mh) = (app.pill_w.target, app.pill_h.target);
        assert!(mw >= 440.0 && mw <= 760.0);
        assert!(mh >= 240.0 && mh <= 434.0);

        for &page in &CarouselPage::ALL {
            app.expand_page(page);
            assert!(
                (app.pill_w.target - mw).abs() < 0.01 && (app.pill_h.target - mh).abs() < 0.01,
                "Tab {:?} must match uniform expanded dims ({}, {}), got ({}, {})",
                page,
                mw,
                mh,
                app.pill_w.target,
                app.pill_h.target
            );
        }

        // Toggle lyrics mode keeps uniform expanded height across tabs
        app.config.lyrics_mode = true;
        app.expand_page(CarouselPage::Music);
        assert!((app.pill_h.target - mh).abs() < 0.01);

        // Explicit user overrides remain unified across all tabs
        app.config.expanded_width_override = 640.0;
        app.config.expanded_height_override = 330.0;
        for &page in &CarouselPage::ALL {
            app.expand_page(page);
            assert!((app.pill_w.target - 640.0).abs() < 0.01);
            assert!((app.pill_h.target - 330.0).abs() < 0.01);
        }
    }

    #[test]
    fn tab_swipes_keep_expanded_bottom_border_height_locked() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        app.expand_page(CarouselPage::Music);
        for _ in 0..120 {
            app.pill_h.step(0.016);
        }
        let locked_h = app.pill_h.target;
        assert!(app.pill_h.velocity.abs() < 0.01);

        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        app.execute_action(hwnd, UiAction::NextPage);
        assert!((app.pill_h.target - locked_h).abs() < 0.01);
        assert!(app.pill_h.velocity.abs() < 0.001, "pill_h must not bounce on NextPage");

        app.execute_action(hwnd, UiAction::PrevPage);
        assert!((app.pill_h.target - locked_h).abs() < 0.01);
        assert!(app.pill_h.velocity.abs() < 0.001, "pill_h must not bounce on PrevPage");

        app.execute_action(hwnd, UiAction::SelectPage(CarouselPage::Shelf));
        assert!((app.pill_h.target - locked_h).abs() < 0.01);
        assert!(app.pill_h.velocity.abs() < 0.001, "pill_h must not bounce on SelectPage");

        app.step_page_by(2);
        assert!((app.pill_h.target - locked_h).abs() < 0.01);
        assert!(app.pill_h.velocity.abs() < 0.001, "pill_h must not bounce on step_page_by");
    }

    #[test]
    fn media_playing_and_paused_with_lyrics_off_auto_hides_and_allows_peek() {
        let mut cfg = AppConfig::default();
        cfg.lyrics_mode = false;
        cfg.process_monitor_enabled = true;
        cfg.collapse_delay_secs = 2.0;
        cfg.hide_delay_secs = 2.0;
        cfg.outside_click_hide_delay_secs = 1.5;
        cfg.mascot_eyes_enabled = true;
        cfg.mascot_peek_enabled = true;
        cfg.mascot_peek_interval_secs = 10.0;
        cfg.mascot_peek_duration_secs = 3.0;

        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.media.has_session = true;
        app.media.is_playing = true;
        app.media.title = "YouTube Video".into();
        app.process_monitor.active = Some((crate::widgets::process_monitor::TrackedProcKind::Agy, 1));

        // Scenario A: Expanded + mouse leaves while media playing & agy active
        app.expand_page(CarouselPage::Music);
        app.mouse_inside_notch = false;
        let t0 = 100_000;
        assert!(!app.evaluate_auto_hide(t0)); // starts collapse timer
        assert_eq!(app.lifecycle, NotchLifecycle::Expanded);
        assert!(!app.evaluate_auto_hide(t0 + 1900));
        assert!(app.evaluate_auto_hide(t0 + 2050)); // collapses at 2.0s
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);

        let collapsed_t0 = app.collapsed_since.unwrap();
        assert!(!app.evaluate_auto_hide(collapsed_t0 + 1900));
        assert!(app.evaluate_auto_hide(collapsed_t0 + 2050)); // hides to Hidden at 2.0s
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // Scenario B: Expanded + outside click while media playing
        app.expand_page(CarouselPage::Music);
        app.collapse_from_outside_click();
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);
        let oc_t0 = app.collapsed_since.unwrap();
        assert!(!app.evaluate_auto_hide(oc_t0 + 1000));
        assert!(app.evaluate_auto_hide(oc_t0 + 1600));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // Scenario C: Paused media also auto-hides cleanly
        app.wake_collapsed();
        app.media.is_playing = false;
        let paused_t0 = oc_t0 + 2000;
        assert!(!app.evaluate_auto_hide(paused_t0)); // sets collapsed_since
        assert!(app.evaluate_auto_hide(paused_t0 + 2100));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // Scenario D: Standalone EyesPeek still fires even while media is actively playing (Lyrics OFF)
        app.media.is_playing = true;
        let peek_due = app.peek_next_ms;
        assert!(!app.evaluate_auto_hide(peek_due.saturating_sub(500)));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
        assert!(app.evaluate_auto_hide(peek_due));
        assert_eq!(app.lifecycle, NotchLifecycle::EyesPeek);
        assert!(!app.evaluate_auto_hide(peek_due + 2500));
        assert!(app.evaluate_auto_hide(peek_due + 3100));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
    }

    #[test]
    fn lyrics_mode_on_playing_keeps_collapsed_visible_until_paused_or_disabled() {
        let mut cfg = AppConfig::default();
        cfg.lyrics_mode = true;
        cfg.hide_delay_secs = 2.0;

        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.media.has_session = true;
        app.media.is_playing = true;

        // While Hidden with lyrics_mode ON & playing -> wakes into Collapsed pill
        assert!(app.evaluate_auto_hide(50_000));
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);

        // Stays persistently visible as floating lyrics pill even after long duration
        assert!(!app.evaluate_auto_hide(70_000));
        assert!(!app.evaluate_auto_hide(120_000));
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);
        assert_eq!(app.last_auto_hide_blocker, Some("lyrics_mode_playing"));

        // Pausing playback clears blocker and hides after hide_delay_secs
        app.media.is_playing = false;
        assert!(!app.evaluate_auto_hide(120_100)); // starts hide timer
        assert_eq!(app.last_auto_hide_blocker, None);
        assert!(app.evaluate_auto_hide(122_200));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // Resuming wakes it again while lyrics_mode is ON
        app.media.is_playing = true;
        assert!(app.evaluate_auto_hide(123_000));
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);

        // Turning lyrics_mode OFF lets it auto-hide even while audio keeps playing
        app.config.lyrics_mode = false;
        assert!(!app.evaluate_auto_hide(123_100)); // starts hide timer
        assert!(app.evaluate_auto_hide(125_200));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
    }

    #[test]
    fn eyes_peek_remains_isolated_until_hidden_settled_with_playing_media() {
        let mut cfg = AppConfig::default();
        cfg.lyrics_mode = false;
        cfg.mascot_eyes_enabled = true;
        cfg.mascot_peek_enabled = true;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.media.has_session = true;
        app.media.is_playing = true;
        app.media.title = "YouTube Video".into();

        app.trigger_eyes_peek(50_000);
        assert_eq!(app.lifecycle, NotchLifecycle::EyesPeek);
        assert!(app.eyes_peek_isolated);
        assert_eq!(app.ambient_alpha.target, 0.0);

        app.visibility_t.snap(0.85);
        app.hide_offscreen_at(54_500);
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
        // Must remain isolated while closing glide is still visible so media never bleeds through
        assert!(app.eyes_peek_isolated);

        app.visibility_t.snap(0.0);
        app.step_frame();
        assert!(!app.eyes_peek_isolated);
    }

    #[test]
    fn directional_magnetic_pull_and_segmented_controls() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        let cx = CANVAS_LOGICAL_W * 0.5;
        app.apply_magnetic_cursor_impulse(cx - 120.0, 4.0, true);
        assert!(app.mag_pull_x.velocity < -20.0);

        let mut app2 = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        app2.apply_magnetic_cursor_impulse(cx + 120.0, 4.0, true);
        assert!(app2.mag_pull_x.velocity > 20.0);

        // Mid-flight frequency tuning preserves momentum
        let mut spr = Spring::from_freq_damping(0.0, 17.0, 0.76);
        spr.set_target(100.0);
        spr.step(0.016);
        let prev_v = spr.velocity;
        spr.tune_freq_damping(18.0, 0.85);
        assert_eq!(spr.velocity, prev_v);

        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        app.execute_action(hwnd, UiAction::SetShelfMode(ShelfMode::Clipboard));
        assert_eq!(app.seg_shelf_t.target, 1.0);
        app.execute_action(hwnd, UiAction::SelectPage(CarouselPage::Focus));
        assert_eq!(app.active_page, CarouselPage::Focus);
        app.execute_action(hwnd, UiAction::SelectPage(CarouselPage::Record));
        assert_eq!(app.active_page, CarouselPage::Record);
    }

    #[test]
    fn directional_pull_origin_touch_and_notification_mute() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        app.wake_collapsed();
        let cx = CANVAS_LOGICAL_W * 0.5;
        app.last_pill_bounds = (cx - 120.0, 0.0, 240.0, 34.0);

        // Localized outside approach pulls only closest perimeter anchor toward cursor (body stays anchored)
        app.update_collapsed_hover_pull(cx + 148.0, 20.0);
        assert!(app.edge_bulge_x.target > 2.0);
        assert!((app.edge_anchor.0 - (cx + 120.0)).abs() < 0.5);

        // Inside exit pull engages near wall and snaps back + launches Edge Ripple Wave past Snap-Break Distance
        app.hovered = true;
        app.mouse_inside_notch = true;
        app.update_localized_edge_pull(cx + 114.0, 20.0);
        assert!(app.edge_pull_engaged);
        app.update_localized_edge_pull(cx + 138.0, 20.0);
        assert!(app.edge_pull_engaged);
        assert!(app.edge_bulge_x.target > 8.0);
        app.edge_bulge_x.snap(14.0);
        app.update_localized_edge_pull(cx + 185.0, 20.0);
        assert!(!app.edge_pull_engaged);
        assert_eq!(app.edge_bulge_x.target, 0.0);
        assert!(app.edge_ripple_amp.value > 2.0);
        assert!(app.pinch_drop_active);
        assert!(app.pinch_drop_r >= 3.6);

        // Click origin expansion anchors asymmetric stretch on clicked side then resolves centered
        app.begin_origin_expand(CarouselPage::Ai, cx - 72.0, 18.0);
        assert_eq!(app.lifecycle, NotchLifecycle::Expanded);
        assert!((app.expand_origin_x.value - (cx - 72.0)).abs() < 0.01);
        assert_eq!(app.expand_origin_x.target, cx);
        assert!(app.expand_bias_x.value < -0.4);
        assert_eq!(app.expand_lead_pull.value, 1.0);
        assert_eq!(app.expand_trail_pull.value, 1.0);
        assert_eq!(app.touch_ripple_t.target, 1.0);
        assert_eq!(app.touch_ripple_t.value, 0.0);

        // Instant inside-to-outside fast crossing catches seamlessly without hover-zone dwell,
        // and bottom edge pull suppresses itself cleanly over expanded Bottom Icon Dock.
        app.expand_page(CarouselPage::Music);
        app.last_pill_bounds = (cx - 330.0, 0.0, 660.0, 340.0);
        app.dock_bounds_dip = Some((cx - 85.0, 308.0, cx + 85.0, 342.0));
        app.dock_hover = false;
        app.dock_t.snap(0.0);
        app.prev_edge_cursor_dip = None;
        // Fast move from well inside right wall (cx+260) directly outside to (cx+348):
        app.update_localized_edge_pull(cx + 260.0, 140.0);
        app.update_localized_edge_pull(cx + 348.0, 140.0);
        assert!(app.edge_pull_engaged, "inside->outside crossing must latch cleanly");
        assert!(app.edge_bulge_x.target > 6.0);
        // Hovering Bottom Dock suppresses bottom bulge even near bottom wall:
        app.dock_hover = true;
        app.update_localized_edge_pull(cx, 355.0);
        assert!(!app.edge_pull_engaged);

        // AI chat send preserves bottom auto-scroll pin; manual upward wheel pauses it.
        app.ai_max_scroll = 280.0;
        app.ai_scroll = 280.0;
        app.ai_pin_to_bottom = true;
        app.execute_action(hwnd, UiAction::AiScrollDelta(-60.0));
        assert!(!app.ai_pin_to_bottom);
        assert_eq!(app.ai_scroll, 220.0);
        app.execute_action(hwnd, UiAction::AiScrollDelta(80.0));
        assert!(app.ai_pin_to_bottom);

        // Mute App from Notification pill persists into config
        app.active_notification = Some(crate::widgets::notifications::NotchNotification {
            id: 42,
            app_name: "Slack".into(),
            title: "Alice".into(),
            body: "Ping".into(),
            received_tick_ms: get_tick_ms(),
        });
        app.notif_expires_ms = get_tick_ms() + 10_000;
        app.execute_action(hwnd, UiAction::NotificationMuteApp("Slack".into()));
        assert!(app.active_notification.is_none());
        assert!(app.config.muted_notification_apps.iter().any(|s| s == "Slack"));
    }

    #[test]
    fn recording_auto_hides_after_brief_confirmation_banner() {
        let mut cfg = AppConfig::default();
        cfg.hide_delay_secs = 1.5;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        let t0 = 50_000;
        app.rec_state.active = true;
        app.rec_banner_until_ms = Some(t0 + 2_600);
        app.wake_collapsed();
        app.mouse_inside_notch = false;

        // While initial 2.6s confirmation banner is active -> stays collapsed
        assert!(!app.evaluate_auto_hide(t0 + 1_200));
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);

        // Once confirmation banner passes -> starts hide timer and auto-hides even while recording!
        assert!(!app.evaluate_auto_hide(t0 + 2_700));
        assert!(app.evaluate_auto_hide(t0 + 4_300));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // Must remain hidden cleanly while recording without forced waking
        assert!(!app.evaluate_auto_hide(t0 + 5_000));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
    }

    #[test]
    fn remember_last_tab_and_enabled_mascot_picker() {
        let mut cfg = AppConfig::default();
        assert!(cfg.remember_last_tab);
        cfg.remember_last_tab = false;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.active_page = CarouselPage::Prayer;
        assert_eq!(app.default_open_page(), CarouselPage::Music);

        app.config.remember_last_tab = true;
        assert_eq!(app.default_open_page(), CarouselPage::Prayer);

        // Enable only SparkleStarry (7) and CozySquint (11)
        let mut mask = [false; 20];
        mask[MascotExpression::SparkleStarry.index()] = true;
        mask[MascotExpression::CozySquint.index()] = true;
        for s in 0..32u64 {
            let picked = pick_enabled_mascot_expression(&mask, s * 997 + 13, MascotExpression::SoftBlink);
            assert!(
                picked == MascotExpression::SparkleStarry || picked == MascotExpression::CozySquint
            );
        }
    }

    #[test]
    fn ai_edit_cancel_and_history_delete_and_mode_filters() {
        let mut cfg = AppConfig::default();
        cfg.cached_ai_models = vec![
            "gemini-3.5-flash-lite".into(),
            "gemini-3.1-flash-image".into(),
            "gemini-2.5-flash-native-audio-latest".into(),
        ];
        let chat_models = cfg.effective_chat_models();
        let live_models = cfg.effective_live_models();
        assert_eq!(chat_models, vec!["gemini-3.5-flash-lite"]);
        assert!(live_models.iter().all(|m| crate::config::is_live_model_id(m)));

        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        app.ai_history.push_back(AiTurn {
            prompt: "First question".into(),
            attachment_labels: vec![],
            has_image: false,
            has_voice: false,
            response: Some(Ok("First answer".into())),
            model_used: "gemini-3.5-flash-lite".into(),
            fallback_from: None,
            web_grounded: false,
            latency_ms: Some(100),
            input_tokens: None,
            output_tokens: None,
            sources: vec![],
        });
        app.ai_history.push_back(AiTurn {
            prompt: "Second question".into(),
            attachment_labels: vec![],
            has_image: false,
            has_voice: false,
            response: Some(Ok("Second answer".into())),
            model_used: "gemini-3.5-flash-lite".into(),
            fallback_from: None,
            web_grounded: false,
            latency_ms: Some(120),
            input_tokens: None,
            output_tokens: None,
            sources: vec![],
        });

        // Edit message 0, then cancel -> conversation & backup restore intact
        app.execute_action(hwnd, UiAction::AiEditTurn(0));
        assert_eq!(app.ai_editing_idx, Some(0));
        assert_eq!(app.ai_prompt, "First question");
        assert_eq!(app.ai_history.len(), 0);
        assert!(app.cancel_ai_edit());
        assert_eq!(app.ai_editing_idx, None);
        assert!(app.ai_prompt.is_empty());
        assert_eq!(app.ai_history.len(), 2);
        assert_eq!(app.ai_history[1].prompt, "Second question");

        // Deleting active saved chat removes it cleanly without resurrection
        app.ai_saved_chats = vec![SavedAiChat {
            id: app.ai_current_chat_id,
            title: "First question".into(),
            timestamp_label: "12:00 PM".into(),
            turns: app.ai_history.iter().cloned().collect(),
        }];
        let del_id = app.ai_current_chat_id;
        app.execute_action(hwnd, UiAction::AiDeleteChat(del_id));
        assert!(!app.ai_saved_chats.iter().any(|c| c.id == del_id));
        assert!(app.ai_history.is_empty());
    }

    #[test]
    fn per_digit_odometer_diffs_right_aligned_and_keeps_unchanged_digits_stationary() {
        let step1 = diff_odometer_chars("24%", "25%", false);
        assert_eq!(step1.len(), 3);
        assert_eq!(step1[0].progress, 1.0, "tens digit '2' must stay stationary");
        assert!(step1[1].progress < 0.01, "ones digit '4' -> '5' must roll");
        assert!(step1[1].dir > 0.0);
        assert_eq!(step1[2].progress, 1.0, "suffix '%' must stay stationary");

        let step2 = diff_odometer_chars("29", "30", false);
        assert!(step2[0].progress < 0.01 && step2[1].progress < 0.01);

        let step3 = diff_odometer_chars("99", "100", false);
        assert_eq!(step3.len(), 3);
        assert_eq!(step3[0].prev_ch, ' ');
        assert_eq!(step3[0].next_ch, '1');
        assert!(step3[0].progress < 0.01 && step3[1].progress < 0.01 && step3[2].progress < 0.01);

        let countdown = diff_odometer_chars("01:00", "00:59", false);
        assert_eq!(countdown[0].progress, 1.0, "leading '0' unchanged");
        assert!(countdown[1].progress < 0.01 && countdown[1].dir < 0.0);
        assert_eq!(countdown[2].progress, 1.0, "colon ':' unchanged");
        assert!(countdown[3].progress < 0.01 && countdown[4].progress < 0.01);
    }

    #[test]
    fn context_eyes_idle_sleep_transition() {
        let mut cfg = AppConfig::default();
        cfg.mascot_context_aware_enabled = true;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.local_hour_override = Some(14);

        app.lifecycle = NotchLifecycle::Collapsed;
        app.pc_idle_ms = 305_000;
        app.last_tick_ms = get_tick_ms().saturating_sub(16);
        app.step_frame();
        assert!(app.mascot_idle_sleeping);
        assert!((app.mascot_eyes.sleep_t.target - 1.0).abs() < 0.01);

        app.pc_idle_ms = 0;
        app.last_tick_ms = get_tick_ms().saturating_sub(16);
        app.step_frame();
        assert!(!app.mascot_idle_sleeping);
        assert!(app.mascot_eyes.blink_active);
        assert!((app.mascot_eyes.sleep_t.target - 0.0).abs() < 0.01);
    }

    #[test]
    fn mascot_context_override_prioritizes_drag_battery_pomodoro_and_midnight() {
        assert_eq!(
            classify_mascot_context(true, true, true, 2),
            MascotContextOverride::DragTrack
        );
        assert_eq!(
            classify_mascot_context(false, true, true, 2),
            MascotContextOverride::LowBatteryAlert
        );
        assert_eq!(
            classify_mascot_context(false, false, true, 2),
            MascotContextOverride::PomodoroFocused
        );
        assert_eq!(
            classify_mascot_context(false, false, false, 3),
            MascotContextOverride::LateNightSleepy
        );
        assert_eq!(
            classify_mascot_context(false, false, false, 14),
            MascotContextOverride::None
        );
    }

    #[test]
    fn side_dynamic_islands_horizontal_sync_auto_hide_and_pause_stop() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        assert!(!app.side_rec_active());
        assert!(!app.side_focus_active());
        assert_eq!(app.main_notch_owner(), MainNotchOwner::Idle);

        // Start Focus timer while collapsed & idle media -> Focus owns main Notch (NO duplicate side island)
        app.lifecycle = NotchLifecycle::Collapsed;
        app.notch_top_y_dip = 8.0;
        app.execute_action(hwnd, UiAction::FocusTimerToggle);
        assert_eq!(app.main_notch_owner(), MainNotchOwner::Focus);
        assert!(!app.side_focus_active());

        // Recording active while Focus owns main Notch -> Recording moves to RIGHT Side Island
        app.rec_state.active = true;
        app.recompute_targets();
        assert_eq!(app.main_notch_owner(), MainNotchOwner::Focus);
        assert!(app.side_rec_active());
        assert!(!app.side_focus_active());
        assert!((app.side_rec.slot_y.target - 8.0).abs() < 0.1);

        // Media playing -> Media owns main Notch, promoting BOTH Focus (LEFT) and Recording (RIGHT) islands
        app.media.has_session = true;
        app.media.is_playing = true;
        app.recompute_targets();
        assert_eq!(app.main_notch_owner(), MainNotchOwner::Media);
        assert!(app.side_rec_active());
        assert!(app.side_focus_active());
        assert!((app.side_focus.vis_t.target - 1.0).abs() < 0.01);
        assert!((app.side_rec.slot_y.target - 8.0).abs() < 0.1);
        assert!((app.side_focus.slot_y.target - 8.0).abs() < 0.1);

        // Hiding main Notch hides ALL Side Dynamic Islands in sync
        app.lifecycle = NotchLifecycle::Hidden;
        app.recompute_targets();
        assert!(!app.side_rec_active());
        assert!(!app.side_focus_active());
        assert_eq!(app.side_rec.vis_t.target, 0.0);
        assert_eq!(app.side_focus.vis_t.target, 0.0);

        // Reappearing main Notch restores them; opening own tab hides only that tab's island
        app.lifecycle = NotchLifecycle::Collapsed;
        app.recompute_targets();
        assert!(app.side_rec_active());
        assert!(app.side_focus_active());
        app.expand_page(CarouselPage::Record);
        assert!(!app.side_rec_active());
        assert!(app.side_focus_active());

        app.expand_page(CarouselPage::Focus);
        assert!(!app.side_focus_active());

        // Pausing from Focus Side Island (while Media owns collapsed Notch) keeps Focus island visible until Stop
        app.lifecycle = NotchLifecycle::Collapsed;
        app.execute_action(hwnd, UiAction::FocusIslandTogglePause);
        assert!(!app.focus_timer_running);
        assert!(app.focus_side_paused);
        assert!(app.side_focus_active());
        app.execute_action(hwnd, UiAction::FocusIslandStop);
        assert!(!app.focus_side_paused);
        assert!(!app.side_focus_active());
    }

    #[test]
    fn quick_timer_and_stopwatch_drive_left_island_and_completion_toast() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        app.lifecycle = NotchLifecycle::Collapsed;
        app.last_tick_ms = 1000;
        app.media.has_session = true;
        app.media.is_playing = true;

        // Switch Focus mode to Quick Timer and configure 60s
        app.execute_action(hwnd, UiAction::FocusSetMode(FocusTimerMode::Timer));
        assert_eq!(app.focus_timer_mode, FocusTimerMode::Timer);
        app.execute_action(hwnd, UiAction::QuickTimerPreset(1));
        assert_eq!(app.quick_timer_total_secs, 60);
        assert!((app.quick_timer_rem_secs - 60.0).abs() < 0.01);

        // Start timer while Media owns main Notch -> Left Side Dynamic Island activates with running snapshot
        app.execute_action(hwnd, UiAction::QuickTimerToggle);
        assert!(app.quick_timer_running);
        assert_eq!(app.main_notch_owner(), MainNotchOwner::Media);
        assert!(app.side_focus_active());
        let (mode, time_str, running, is_break) =
            app.left_island_timer_snapshot().expect("timer snapshot");
        assert!(running);
        assert!(!is_break);
        assert_eq!(mode, FocusTimerMode::Timer);
        assert_eq!(time_str, "01:00");

        // Pause/Resume from Left Side Island works in Timer mode too
        app.execute_action(hwnd, UiAction::FocusIslandTogglePause);
        assert!(!app.quick_timer_running);
        assert!(app.quick_timer_side_paused);
        assert!(app.side_focus_active());
        app.execute_action(hwnd, UiAction::FocusIslandTogglePause);
        assert!(app.quick_timer_running);
        assert!(!app.quick_timer_side_paused);

        // Simulate final tick down to 0 -> triggers completion toast & resets cleanly
        app.quick_timer_rem_secs = 0.01;
        app.last_tick_ms = app.last_tick_ms.wrapping_sub(30);
        let _ = app.step_frame();
        assert!(!app.quick_timer_running);
        assert!(!app.side_focus_active());
        assert!(app.last_toast_text.contains("Timer Done"));
        assert!((app.toast_pill_t.target - 1.0).abs() < 0.01);

        // Switch to Stopwatch, start, advance, record lap, reset
        app.execute_action(hwnd, UiAction::FocusSetMode(FocusTimerMode::Stopwatch));
        assert_eq!(app.focus_timer_mode, FocusTimerMode::Stopwatch);
        app.execute_action(hwnd, UiAction::StopwatchToggle);
        assert!(app.stopwatch_running);
        assert!(app.side_focus_active());
        app.last_tick_ms = app.last_tick_ms.wrapping_sub(40);
        let _ = app.step_frame();
        assert!(app.stopwatch_elapsed_secs > 0.0);
        app.execute_action(hwnd, UiAction::StopwatchLap);
        assert_eq!(app.stopwatch_laps.len(), 1);
        app.execute_action(hwnd, UiAction::FocusIslandStop);
        assert!(!app.stopwatch_running);
        assert!(!app.side_focus_active());
        assert!(app.stopwatch_laps.is_empty());
    }

    #[test]
    fn notch_drag_resize_updates_live_dims_and_persists_preset() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        app.expand_page(CarouselPage::Music);
        app.notch_resizing = true;
        app.notch_resize_live_h = Some(404.0);
        app.notch_resize_preview_preset = Some(crate::config::ExpandedSizePreset::Spacious);
        let (w_wide, h_wide) = app.expanded_dims_for_page(CarouselPage::Music);
        assert!((w_wide - 740.0).abs() < 0.1);
        assert!((h_wide - 404.0).abs() < 0.1);

        app.notch_resize_live_h = Some(288.0);
        app.notch_resize_preview_preset = Some(crate::config::ExpandedSizePreset::Compact);
        let (w_cmp, h_cmp) = app.expanded_dims_for_page(CarouselPage::Music);
        assert!((w_cmp - 570.0).abs() < 0.1);
        assert!((h_cmp - 288.0).abs() < 0.1);
    }

    #[test]
    fn closed_notch_scroll_dispatches_all_modes_and_respects_bounds() {
        use crate::config::ClosedNotchScrollAction;
        assert_eq!(
            resolve_closed_notch_scroll(ClosedNotchScrollAction::Volume, 1.0, false),
            ClosedNotchWheelOutcome::None
        );
        assert_eq!(
            resolve_closed_notch_scroll(ClosedNotchScrollAction::Disabled, 1.0, true),
            ClosedNotchWheelOutcome::None
        );
        assert_eq!(
            resolve_closed_notch_scroll(ClosedNotchScrollAction::Volume, 1.0, true),
            ClosedNotchWheelOutcome::AdjustVolume { delta_ratio: 0.04 }
        );
        assert_eq!(
            resolve_closed_notch_scroll(ClosedNotchScrollAction::Brightness, -1.0, true),
            ClosedNotchWheelOutcome::AdjustBrightness { delta_pct: -5 }
        );
        assert_eq!(
            resolve_closed_notch_scroll(ClosedNotchScrollAction::MediaTrack, 1.0, true),
            ClosedNotchWheelOutcome::MediaNext
        );
        assert_eq!(
            resolve_closed_notch_scroll(ClosedNotchScrollAction::MediaTrack, -1.0, true),
            ClosedNotchWheelOutcome::MediaPrev
        );
        assert_eq!(
            resolve_closed_notch_scroll(ClosedNotchScrollAction::SwitchTab, 1.0, true),
            ClosedNotchWheelOutcome::SwitchTabPrev
        );
        assert_eq!(
            resolve_closed_notch_scroll(ClosedNotchScrollAction::SwitchTab, -1.0, true),
            ClosedNotchWheelOutcome::SwitchTabNext
        );
    }

    #[test]
    fn mascot_context_wave4_covers_transfer_joy_and_notification_peek() {
        assert_eq!(
            classify_mascot_context_wave4(false, true, true, true, true, 14),
            MascotContextOverride::TransferJoy
        );
        assert_eq!(
            classify_mascot_context_wave4(false, false, false, false, true, 14),
            MascotContextOverride::NotificationPeek
        );
        assert_eq!(
            classify_mascot_context_wave4(false, false, false, false, false, 23),
            MascotContextOverride::LateNightSleepy
        );
    }

    #[test]
    fn wave5_two_way_focus_sync_snapshot_and_remote_actions() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        app.apply_remote_focus_action(serde_json::json!({
            "mode": "timer",
            "duration_mins": 12,
            "action": "start",
            "preset": "rain",
            "deep_focus": false
        }));
        assert_eq!(app.focus_timer_mode, FocusTimerMode::Timer);
        assert!(app.quick_timer_running);
        assert_eq!(app.quick_timer_total_secs, 12 * 60);
        let snap = app.build_remote_focus_snapshot();
        assert_eq!(snap.mode, "timer");
        assert!(snap.timer_running);
        assert!(!snap.paused);
        assert_eq!(snap.total_secs, 12 * 60);

        app.apply_remote_focus_action(serde_json::json!({
            "action": "pause"
        }));
        let paused_snap = app.build_remote_focus_snapshot();
        assert!(!paused_snap.timer_running);
        assert!(paused_snap.paused);

        // Android FocusMixerActivity & #6 contract aliases
        app.apply_remote_focus_action(serde_json::json!({
            "mode": "pomodoro",
            "action": "set_minutes",
            "minutes": 35
        }));
        assert_eq!(app.focus_timer_mode, FocusTimerMode::Pomodoro);
        assert_eq!(app.focus_timer_total_secs, 35 * 60);

        app.apply_remote_focus_action(serde_json::json!({
            "action": "master_volume",
            "volume": 0.65
        }));
        assert!((app.config.focus_sound_volume - 0.65).abs() < 0.01);

        let first_sound = FocusSoundKind::ALL[0];
        let prev_active = app.config.focus_mixer_active[first_sound.index()];
        app.apply_remote_focus_action(serde_json::json!({
            "action": "toggle_sound",
            "sound_id": first_sound.id()
        }));
        assert_eq!(app.config.focus_mixer_active[first_sound.index()], !prev_active);

        app.apply_remote_focus_action(serde_json::json!({
            "action": "set_sound_volume",
            "sound_id": first_sound.id(),
            "volume": 0.42
        }));
        assert!((app.config.focus_mixer_volumes[first_sound.index()] - 0.42).abs() < 0.01);

        app.apply_remote_focus_action(serde_json::json!({ "action": "toggle_dnd" }));
        assert!(app.deep_focus_active);
        app.apply_remote_focus_action(serde_json::json!({ "action": "toggle_dnd" }));
        assert!(!app.deep_focus_active);

        let mix_name = app.config.focus_custom_mixes[0].name.clone();
        app.apply_remote_focus_action(serde_json::json!({
            "action": "apply_mix",
            "name": mix_name
        }));

        app.apply_remote_focus_action(serde_json::json!({
            "action": "sync_state",
            "mode": "timer",
            "total_secs": 900,
            "remaining_secs": 420,
            "timer_running": true,
            "paused": false,
            "deep_focus": false
        }));
        assert_eq!(app.focus_timer_mode, FocusTimerMode::Timer);
        assert_eq!(app.quick_timer_total_secs, 900);
        assert!((app.quick_timer_rem_secs - 420.0).abs() < 0.1);
        assert!(app.quick_timer_running);
        assert!(!app.quick_timer_side_paused);

        app.apply_remote_focus_action(serde_json::json!({ "action": "stop" }));
        assert!(!app.quick_timer_running);
        assert!(!app.focus_sounds.is_playing());
    }
}
