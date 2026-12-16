use std::path::PathBuf;

use crate::app::{
    normalized_notif_conversation_key, AppState, CarouselPage, LightboxTarget, ShelfMode,
    StoredNotificationSource, UiAction,
};
use crate::config::AppConfig;
use crate::widgets::hud_monitors::{SmartHudMonitors, TelemetryDemand, TelemetrySnapshot};
use crate::widgets::shelf::ShelfEntry;
use crate::win32::fullscreen::MonitorRect;

fn w9_test_monitors() -> Vec<MonitorRect> {
    vec![MonitorRect {
        name: "PRIMARY".into(),
        rect: windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        is_primary: true,
    }]
}

#[test]
fn wave9a_notif_conversation_key_keeps_distinct_senders_under_shared_group() {
    let ahmed = normalized_notif_conversation_key(
        StoredNotificationSource::Phone,
        "WhatsApp",
        "Ahmed (2 messages)",
        "group_summary_whatsapp",
        "sbn_a",
    );
    let sara = normalized_notif_conversation_key(
        StoredNotificationSource::Phone,
        "WhatsApp",
        "Sara",
        "group_summary_whatsapp",
        "sbn_b",
    );
    assert_ne!(ahmed, sara);

    let ahmed_next = normalized_notif_conversation_key(
        StoredNotificationSource::Phone,
        "WhatsApp",
        "Ahmed (4 msgs)",
        "group_summary_whatsapp",
        "sbn_c",
    );
    assert_eq!(ahmed, ahmed_next);
}

#[test]
fn wave9a_app_config_serde_defaults_include_dock_and_damping() {
    let mut val = serde_json::to_value(AppConfig::default()).expect("serialize default");
    let obj = val.as_object_mut().expect("config object");
    obj.remove("dock_reveal_speed");
    obj.remove("spring_damping_scale");
    let cfg: AppConfig = serde_json::from_value(val).expect("legacy json parses with defaults");
    assert!((cfg.dock_reveal_speed - 1.0).abs() < 0.001);
    assert!((cfg.spring_damping_scale - 1.0).abs() < 0.001);
}

#[test]
fn wave9a_telemetry_types_and_monitors_init_are_nonblocking() {
    let _mon = SmartHudMonitors::new();
    let demand = TelemetryDemand::default();
    assert!(!demand.vitals_active);
    let snap = TelemetrySnapshot::default();
    assert!(snap.privacy.is_none());
}

#[test]
fn wave9a_notif_inbox_preview_returns_to_inbox_and_phone_shelf_zoom_rect_resolves() {
    let mut app = AppState::new(AppConfig::default(), String::new(), w9_test_monitors(), 1.0);
    let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());

    app.push_rich_inbox_notification(
        StoredNotificationSource::Phone,
        "WhatsApp".into(),
        "Ahmed".into(),
        "Sent a photo".into(),
        true,
        "rep_1".into(),
        false,
        "sbn_1".into(),
        "grp_1".into(),
        Vec::new(),
        Some(PathBuf::from("sticker.webp")),
        Some(PathBuf::from("voice_ahmed.ogg")),
        true,
        Some(4),
    );
    let nid = app.notif_inbox.front().expect("notif pushed").id;
    app.notif_inbox_open = true;
    app.shelf_card_bounds_dip
        .push((0x2000_0000_0000_0000u64 | nid, 420.0, 90.0, 464.0, 134.0));
    app.execute_action(hwnd, UiAction::NotifInboxPreviewImage(nid));
    assert!(app.notif_inbox_open);
    assert!(app.lightbox_target.is_some());
    assert!(app.lightbox_source_rect.is_some());

    app.close_lightbox();
    assert!(app.lightbox_target.is_none());
    assert!(app.notif_inbox_open);

    // Phone Shelf shared-element zoom rect lookup uses the 0x4000_0000_0000_0000 prefix
    app.shelf_mode = ShelfMode::Phone;
    app.phone_received_items.push(ShelfEntry {
        path: PathBuf::from("IMG_11.jpg"),
        name: "IMG_11.jpg".into(),
        ext: "jpg".into(),
        size_bytes: 2048,
        is_dir: false,
        exists: true,
        added_epoch_secs: 100,
        pinned: false,
        from_downloads: false,
    });
    app.shelf_card_bounds_dip
        .push((0x4000_0000_0000_0001u64, 300.0, 120.0, 420.0, 180.0));
    app.open_lightbox(hwnd, LightboxTarget::Shelf(0));
    assert!(app.lightbox_source_rect.is_some());
}

#[test]
fn wave9a_side_island_origin_morph_and_idle_animation_gating() {
    let mut app = AppState::new(AppConfig::default(), String::new(), w9_test_monitors(), 1.0);
    app.begin_origin_expand(CarouselPage::Record, 830.0, 18.0);
    assert!(app.expand_origin_x.value >= 800.0);

    // Fresh AppState with Hidden lifecycle converges via real step_frame() ticks so idle CPU drops <1%
    let mut idle_app = AppState::new(AppConfig::default(), String::new(), w9_test_monitors(), 1.0);
    idle_app.lifecycle = crate::app::NotchLifecycle::Hidden;
    idle_app.recompute_targets();
    for _ in 0..180 {
        idle_app.last_tick_ms = crate::app::get_tick_ms().saturating_sub(25);
        idle_app.step_frame();
    }
    assert!(!idle_app.should_animate());

    // Even Collapsed with Mascot Eyes idle (between blinks) converges to settled idle
    idle_app.lifecycle = crate::app::NotchLifecycle::Collapsed;
    idle_app.mascot_eyes.blink_active = false;
    idle_app.mascot_eyes.next_blink_ms = u64::MAX;
    idle_app.mascot_eyes.expression_timer_ms = u64::MAX;
    idle_app.mascot_eyes.expr_settle_until_ms = 0;
    idle_app.mascot_eyes.active_expr = crate::config::MascotExpression::SoftBlink;
    idle_app.recompute_targets();
    for _ in 0..180 {
        idle_app.last_tick_ms = crate::app::get_tick_ms().saturating_sub(25);
        idle_app.step_frame();
    }
    assert!(!idle_app.should_animate());
}
