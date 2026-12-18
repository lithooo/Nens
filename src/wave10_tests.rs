use std::path::PathBuf;

use windows::Win32::Foundation::RECT;

use crate::app::{
    get_tick_ms, AppState, CarouselPage, FocusedField, NotchLifecycle, OledScrollId, ScrollbarTrack,
};
use crate::config::AppConfig;
use crate::win32::fullscreen::MonitorRect;

fn make_test_app() -> AppState {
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
    let mut cfg = AppConfig::default();
    cfg.onboarding_completed = true;
    AppState::new(cfg, String::new(), mons, 1.0)
}

#[test]
fn clock_12h_format_defaults_true_when_omitted() {
    let def_json = serde_json::to_string(&AppConfig::default()).expect("serialize default config");
    let mut val: serde_json::Value = serde_json::from_str(&def_json).expect("parse json");
    val.as_object_mut().unwrap().remove("clock_12h_format");
    let parsed: AppConfig = serde_json::from_value(val).expect("deserialize without clock_12h_format");
    assert!(parsed.clock_12h_format);
}

#[test]
fn smart_auto_collapse_skips_media_pill_from_non_media_tab_unless_newly_started() {
    let mut app = make_test_app();
    app.config.lyrics_mode = false;
    app.config.collapse_delay_secs = 1.0;
    app.config.hide_delay_secs = 4.0;
    app.media.has_session = true;
    app.media.is_playing = true;
    app.media.title = "Existing Video".into();

    // Already playing earlier when user leaves Widgets -> skip mini Media pill -> Hidden directly
    app.media_newly_started_for_pill = false;
    app.expand_page(CarouselPage::Widgets);
    app.mouse_inside_notch = false;
    let t0 = get_tick_ms();
    assert!(!app.evaluate_auto_hide(t0));
    assert!(app.evaluate_auto_hide(t0 + 1_100));
    assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

    // Newly started playing track -> lingers once on Collapsed mini pill, then hides cleanly
    app.expand_page(CarouselPage::Widgets);
    app.media_newly_started_for_pill = true;
    app.mouse_inside_notch = false;
    let t1 = t0 + 5_000;
    assert!(!app.evaluate_auto_hide(t1));
    assert!(app.evaluate_auto_hide(t1 + 1_100));
    assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);
    app.hide_offscreen_at(t1 + 5_200);
    assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
    assert!(!app.media_newly_started_for_pill);
}

#[test]
fn oled_scrollbar_track_hit_and_drag_math() {
    let trk = ScrollbarTrack {
        id: OledScrollId::NotifInbox,
        track_x: 700.0,
        track_y: 100.0,
        track_w: 4.0,
        track_h: 200.0,
        scroll: 0.0,
        max_scroll: 400.0,
        view_h: 200.0,
    };
    let (ty, th, travel) = trk.thumb_metrics();
    assert!((ty - 100.0).abs() < 0.01);
    assert!(th >= 20.0 && th < 200.0);
    assert!(travel > 10.0);
    // 14px expanded grab strip around center 702.0 allows comfortable dragging
    assert!(trk.hit_contains(697.0, 150.0));
    assert!(!trk.hit_contains(680.0, 150.0));
    // Dragging halfway down travel maps to halfway max_scroll
    let mid = trk.scroll_for_drag_y(100.0 + travel * 0.5, 0.0);
    assert!((mid - 200.0).abs() < 1.0);
    assert!((trk.scroll_for_drag_y(999.0, 0.0) - 400.0).abs() < 0.01);
}

#[test]
fn error_log_notification_stores_full_error_and_retry_paths() {
    let mut app = make_test_app();
    let p = PathBuf::from("sample.png");
    let eid = app.push_error_notification(
        "Phone Drop Failed (sample.png)",
        "Summary",
        "Local Wi-Fi (192.168.1.50:9999): timed out | Tailscale (100.80.1.2:9999): PC Tailscale interface inactive",
        Some(vec![p.clone()]),
    );
    assert_eq!(app.last_error_notif_id, Some(eid));
    let item = app.notif_inbox.front().expect("error item pushed");
    assert_eq!(item.id, eid);
    assert!(!item.can_reply);
    assert!(item.full_error.as_deref().unwrap().contains("Tailscale"));
    assert_eq!(item.retry_paths.as_ref().unwrap(), &vec![p]);
}

#[test]
fn single_line_buf_routing_covers_all_notch_inputs() {
    let mut app = make_test_app();
    app.focused_field = FocusedField::ClipSearch;
    *app.active_single_line_buf_mut().unwrap() = "hello".into();
    assert_eq!(app.clip_search_query, "hello");

    app.focused_field = FocusedField::FocusCustomDuration;
    *app.active_single_line_buf_mut().unwrap() = "12:30".into();
    assert_eq!(app.focus_custom_input, "12:30");

    app.focused_field = FocusedField::NotificationReply;
    app.inbox_reply_id = Some(42);
    *app.active_single_line_buf_mut().unwrap() = "inbox reply".into();
    assert_eq!(app.inbox_reply_text, "inbox reply");

    app.inbox_reply_id = None;
    *app.active_single_line_buf_mut().unwrap() = "quick reply".into();
    assert_eq!(app.notif_reply_text, "quick reply");
}

#[test]
fn wave10a3_config_defaults_and_legacy_deserialization() {
    let mut val: serde_json::Value =
        serde_json::to_value(AppConfig::default()).expect("serialize config");
    let obj = val.as_object_mut().unwrap();
    for key in [
        "bouncy_animations_enabled",
        "clipboard_ignore_passwords",
        "caps_lock_notice_enabled",
        "hidden_apps",
        "exclude_from_capture",
        "oled_pixel_shift_enabled",
        "resource_spike_alert_enabled",
    ] {
        obj.remove(key);
    }
    let parsed: AppConfig = serde_json::from_value(val).expect("deserialize legacy config");
    assert!(parsed.bouncy_animations_enabled);
    assert!(parsed.clipboard_ignore_passwords);
    assert!(parsed.caps_lock_notice_enabled);
    assert!(parsed.hidden_apps.is_empty());
    assert!(parsed.exclude_from_capture);
    assert!(!parsed.oled_pixel_shift_enabled);
    assert!(parsed.resource_spike_alert_enabled);
}

#[test]
fn closed_notch_scroll_volume_targeting_logic() {
    use crate::app::{resolve_closed_notch_scroll, ClosedNotchWheelOutcome};
    use crate::config::ClosedNotchScrollAction;
    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::Volume, 1.0, true),
        ClosedNotchWheelOutcome::AdjustVolume { delta_ratio: 0.04 }
    );
    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::Volume, -1.0, true),
        ClosedNotchWheelOutcome::AdjustVolume { delta_ratio: -0.04 }
    );
    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::Volume, 1.0, false),
        ClosedNotchWheelOutcome::None
    );
    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::Disabled, 1.0, true),
        ClosedNotchWheelOutcome::None
    );
}

#[test]
fn bouncy_animations_toggle_gates_main_and_side_island_elastic_pull() {
    let mut app = make_test_app();
    app.wake_collapsed();
    let cx = crate::app::CANVAS_LOGICAL_W * 0.5;
    app.last_pill_bounds = (cx - 120.0, 0.0, 240.0, 34.0);
    app.side_rec.vis_t.snap(1.0);
    app.side_rec.vis_t.set_target(1.0);
    app.side_rec.base_bounds_dip = Some((cx + 150.0, 0.0, cx + 296.0, 34.0));
    app.side_split.vis_t.snap(1.0);
    app.side_split.vis_t.set_target(1.0);
    app.side_split.base_bounds_dip = Some((cx + 128.0, 0.0, cx + 196.0, 34.0));

    // When disabled: magnetic edge bulge stays zeroed on main Notch and side islands
    app.config.bouncy_animations_enabled = false;
    app.edge_bulge_x.snap(9.0);
    app.update_localized_edge_pull(cx + 148.0, 18.0);
    app.update_side_islands_cursor(cx + 146.0, 18.0);
    assert_eq!(app.edge_bulge_x.target, 0.0);
    assert_eq!(app.side_rec.edge_bulge_x.target, 0.0);
    assert_eq!(app.side_split.edge_bulge_x.target, 0.0);

    // When enabled: approaching right edge triggers elastic bulge on both side_rec and side_split
    app.config.bouncy_animations_enabled = true;
    app.update_localized_edge_pull(cx + 148.0, 18.0);
    app.update_side_islands_cursor(cx + 146.0, 18.0);
    assert!(app.edge_bulge_x.target > 1.5);
    assert!(app.side_rec.edge_bulge_x.target.abs() > 0.2 || app.side_rec.edge_bulge_y.target.abs() > 0.0);
    assert!(app.side_split.hovered);
}

#[test]
fn top_edge_reveal_locked_to_main_notch_center_and_width() {
    use crate::render::ui::compute_top_edge_hint_rect_dip;
    use crate::win32::window::compute_hidden_trigger_center_x;

    let mut app = make_test_app();
    app.config.hidden_trigger_width_px = 88.0;
    let base_rect = compute_top_edge_hint_rect_dip(&app.config);
    let cx = crate::app::CANVAS_LOGICAL_W * 0.5;
    assert!(((base_rect.0 + base_rect.2) * 0.5 - cx).abs() < 0.01);
    assert!(((base_rect.2 - base_rect.0) - (88.0 - 18.0)).abs() < 0.01);

    // Active side islands and split bubble must never shift the top-edge reveal strip
    app.side_rec.base_bounds_dip = Some((cx + 220.0, 0.0, cx + 366.0, 34.0));
    app.side_focus.base_bounds_dip = Some((cx - 380.0, 0.0, cx - 234.0, 34.0));
    app.side_split.base_bounds_dip = Some((cx + 130.0, 0.0, cx + 198.0, 34.0));
    assert_eq!(compute_top_edge_hint_rect_dip(&app.config), base_rect);

    // Trigger center tracks window X cleanly at arbitrary DPI
    assert_eq!(
        compute_hidden_trigger_center_x(100, 1.5),
        100 + (cx * 1.5).round() as i32
    );
}

#[test]
fn auto_hide_pauses_while_cursor_hovers_any_side_island() {
    let mut app = make_test_app();
    app.config.collapse_delay_secs = 1.0;
    app.config.hide_delay_secs = 1.0;
    app.wake_collapsed();
    let cx = crate::app::CANVAS_LOGICAL_W * 0.5;
    app.last_pill_bounds = (cx - 120.0, 0.0, 240.0, 34.0);
    app.side_rec.vis_t.snap(1.0);
    app.side_rec.vis_t.set_target(1.0);
    app.side_rec.base_bounds_dip = Some((cx + 160.0, 8.0, cx + 306.0, 42.0));
    app.split_gap_t.snap(1.0);
    app.side_split.vis_t.snap(1.0);
    app.side_split.base_bounds_dip = Some((cx + 126.0, 8.0, cx + 194.0, 42.0));

    // Cursor moved off main Notch onto right Recording side island
    app.mouse_inside_notch = false;
    app.update_side_islands_cursor(cx + 210.0, 24.0);
    assert!(app.is_cursor_inside_any_island(cx + 210.0, 24.0, 4.0));
    assert!(app.side_rec.hovered);

    let t0 = get_tick_ms();
    assert!(!app.evaluate_auto_hide(t0));
    assert!(!app.evaluate_auto_hide(t0 + 5_000));
    assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);

    // Move onto split activity bubble (`agy` / cargo) -> still keeps visible
    app.update_side_islands_cursor(cx + 145.0, 24.0);
    assert!(app.is_cursor_inside_any_island(cx + 145.0, 24.0, 4.0));
    assert!(!app.evaluate_auto_hide(t0 + 9_000));

    // Move off ALL islands -> auto-hide countdown starts and completes cleanly
    app.update_side_islands_cursor(cx + 600.0, 300.0);
    assert!(!app.is_cursor_inside_any_island(cx + 600.0, 300.0, 4.0));
    assert!(!app.evaluate_auto_hide(t0 + 10_000));
    assert!(app.evaluate_auto_hide(t0 + 11_200));
    assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
}

#[test]
fn password_manager_and_clipboard_exclusion_filtering() {
    use crate::widgets::clipboard_history::{
        is_password_manager_exe, should_skip_os_exclusion_flags,
    };

    for exe in [
        "Bitwarden.exe",
        "C:\\Program Files\\1Password\\1Password.exe",
        "KeePass.exe",
        "KeePassXC.exe",
        "LastPass.exe",
        "dashlane.exe",
    ] {
        assert!(is_password_manager_exe(exe), "expected PM match for {exe}");
    }
    assert!(!is_password_manager_exe("chrome.exe"));
    assert!(!is_password_manager_exe("notepad.exe"));

    assert!(should_skip_os_exclusion_flags(true, false, None, None));
    assert!(should_skip_os_exclusion_flags(false, true, None, None));
    assert!(should_skip_os_exclusion_flags(false, false, Some(0), None));
    assert!(should_skip_os_exclusion_flags(false, false, Some(1), Some(0)));
    assert!(!should_skip_os_exclusion_flags(false, false, Some(1), Some(1)));
}

#[test]
fn hidden_apps_matching_pixel_shift_and_resource_spike_cooldown() {
    use crate::app::compute_pixel_shift_offset;
    use crate::config::normalize_hidden_apps_list;
    use crate::widgets::hud_monitors::{
        ResourceSpikeKind, ResourceSpikeMonitor, SPIKE_COOLDOWN_MS, SPIKE_SUSTAINED_MS,
    };
    use crate::win32::fullscreen::is_app_hidden;

    let mut rules = vec![" VLC ".to_string(), "obs64.exe".to_string(), "vlc.exe".to_string()];
    normalize_hidden_apps_list(&mut rules);
    assert_eq!(rules, vec!["vlc.exe".to_string(), "obs64.exe".to_string()]);
    assert!(is_app_hidden("C:\\Program Files\\VideoLAN\\VLC\\vlc.exe", &rules));
    assert!(is_app_hidden("OBS64.EXE", &rules));
    assert!(!is_app_hidden("code.exe", &rules));

    assert_eq!(compute_pixel_shift_offset(60_000, false, true), (0.0, 0.0));
    assert_eq!(compute_pixel_shift_offset(60_000, true, false), (0.0, 0.0));
    let (dx, dy) = compute_pixel_shift_offset(60_000, true, true);
    assert!(dx.abs() <= 1.5 && dy.abs() <= 1.5 && (dx != 0.0 || dy != 0.0));

    let mut mon = ResourceSpikeMonitor::default();
    assert_eq!(mon.update(true, 1_000, 97.0, 50.0), None);
    assert_eq!(mon.update(true, 1_000 + SPIKE_SUSTAINED_MS - 1, 97.0, 50.0), None);
    // Transient dip resets 30s sustained window
    assert_eq!(mon.update(true, 1_000 + SPIKE_SUSTAINED_MS - 500, 40.0, 50.0), None);
    assert_eq!(mon.update(true, 31_000, 96.0, 50.0), None);
    assert_eq!(
        mon.update(true, 31_000 + SPIKE_SUSTAINED_MS, 96.0, 50.0),
        Some(ResourceSpikeKind::Cpu)
    );
    // Inside cooldown window -> suppressed
    assert_eq!(mon.update(true, 31_000 + SPIKE_SUSTAINED_MS + 10_000, 99.0, 95.0), None);
    // After cooldown expires -> fires RAM alert
    assert_eq!(
        mon.update(true, 31_000 + SPIKE_SUSTAINED_MS + SPIKE_COOLDOWN_MS, 40.0, 94.0),
        Some(ResourceSpikeKind::Ram)
    );
}
