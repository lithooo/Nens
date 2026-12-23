use std::path::PathBuf;

use windows::Win32::Foundation::{HWND, RECT};

use crate::app::{
    AppState, CarouselPage, NotchLifecycle, ShelfCtxTarget, ShelfFileFilter, ShelfMode, UiAction,
    CANVAS_LOGICAL_W,
};
use crate::config::{AppConfig, ConfigSectionId, NotchPowerMode, WidgetId};
use crate::render::ui::widgets_page::{
    compute_widget_grid_slots, snap_grid_columns_for_count, visible_docked_widgets,
};
use crate::render::ui::{compute_top_edge_hint_rect_dip, should_render_top_edge_hint};
use crate::widgets::audio_power::WindowsPowerPlan;
use crate::widgets::clipboard_history::{classify_smart_text, ClipboardEntry, ClipboardPayload};
use crate::widgets::hud_monitors::BtDeviceBattery;
use crate::widgets::process_monitor::resolve_dev_status_note;
use crate::widgets::shelf::ShelfEntry;
use crate::win32::fullscreen::MonitorRect;

fn dummy_monitors() -> Vec<MonitorRect> {
    vec![MonitorRect {
        name: r"\\.\DISPLAY1".into(),
        rect: RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        is_primary: true,
    }]
}

fn make_test_app() -> AppState {
    let mut cfg = AppConfig::default();
    cfg.notch_power_mode = NotchPowerMode::Normal;
    cfg.onboarding_completed = true;
    AppState::new(cfg, String::new(), dummy_monitors(), 1.0)
}

#[test]
fn top_edge_hint_strictly_gated_at_threshold_and_hidden_behind_islands() {
    let mut app = make_test_app();
    app.config.top_edge_hint = true;
    app.lifecycle = NotchLifecycle::Hidden;
    app.fullscreen_hidden = false;
    app.visibility_t.snap(0.0);
    app.side_rec.vis_t.snap(0.0);
    app.side_focus.vis_t.snap(0.0);
    app.side_split.vis_t.snap(0.0);
    app.split_gap_t.snap(0.0);
    assert!(should_render_top_edge_hint(&app));

    // Must not render if visibility_t > 0.001
    app.visibility_t.snap(0.004);
    assert!(!should_render_top_edge_hint(&app));
    app.visibility_t.snap(0.0);

    // Must never render while any side island / split bubble is active or animating
    app.side_rec.vis_t.snap(0.005);
    assert!(!should_render_top_edge_hint(&app));
    app.side_rec.vis_t.snap(0.0);

    app.side_focus.vis_t.snap(0.5);
    assert!(!should_render_top_edge_hint(&app));
    app.side_focus.vis_t.snap(0.0);

    app.split_gap_t.snap(0.01);
    assert!(!should_render_top_edge_hint(&app));
    app.split_gap_t.snap(0.0);
    assert!(should_render_top_edge_hint(&app));

    let (l, t, r, b) = compute_top_edge_hint_rect_dip(&app.config);
    assert_eq!(t, 0.0);
    assert_eq!(b, 2.0);
    assert!(((l + r) * 0.5 - CANVAS_LOGICAL_W * 0.5).abs() < 0.01);
}

#[test]
fn ultra_battery_saver_snaps_all_springs_synchronously_zero_blank_frames() {
    let mut app = make_test_app();
    app.config.notch_power_mode = NotchPowerMode::UltraBatterySaver;
    app.apply_motion_preset();

    // Expand from hidden -> must snap instantly with content_sharpness_t == 1.0
    app.expand_page(CarouselPage::Shelf);
    assert_eq!(app.visibility_t.value, 1.0);
    assert_eq!(app.expand_t.value, 1.0);
    assert_eq!(app.content_sharpness_t.value, 1.0);
    assert!(!app.pill_trans_active);
    assert!(app.pill_w.is_settled());
    assert!(app.pill_h.is_settled());

    // Switch pages and Shelf sub-tabs / filters -> never leaves sharpness or sub_trans at 0.0
    app.execute_action(HWND::default(), UiAction::SelectPage(CarouselPage::Widgets));
    assert_eq!(app.active_page, CarouselPage::Widgets);
    assert_eq!(app.content_sharpness_t.value, 1.0);
    assert!(app.page_pos.is_settled());

    app.execute_action(HWND::default(), UiAction::SelectPage(CarouselPage::Shelf));
    app.execute_action(HWND::default(), UiAction::SetShelfMode(ShelfMode::Files));
    app.execute_action(
        HWND::default(),
        UiAction::SetShelfFileFilter(ShelfFileFilter::Images),
    );
    assert_eq!(app.expanded_sub_trans_t.value, 1.0);
    assert_eq!(app.shelf_filter_trans_t.value, 1.0);
    assert_eq!(app.content_sharpness_t.value, 1.0);

    // Collapse & hide -> snaps synchronously and settles completely after 1 paint frame
    app.collapse_to_pill();
    assert_eq!(app.expand_t.value, 0.0);
    assert!(app.pill_w.is_settled());
    app.hide_offscreen_at(app.last_tick_ms + 5000);
    assert_eq!(app.visibility_t.value, 0.0);
    assert!(app.step_frame(), "must paint settled hidden frame once");
    assert!(!app.should_animate(), "must drop to 0% idle after hidden frame paints");
}

#[test]
fn light_power_mode_enforces_critical_damping_zero_overshoot() {
    let mut app = make_test_app();
    app.config.notch_power_mode = NotchPowerMode::Light;
    app.apply_motion_preset();
    app.expand_page(CarouselPage::Widgets);

    // All primary springs must be critically damped or overdamped (damping >= 2 * sqrt(stiffness))
    for sp in [
        &app.pill_w,
        &app.pill_h,
        &app.expand_t,
        &app.visibility_t,
        &app.page_pos,
        &app.dock_t,
    ] {
        let crit = 2.0 * sp.stiffness.sqrt();
        assert!(
            sp.damping + 0.01 >= crit,
            "Light mode spring damping {} < critical {}",
            sp.damping,
            crit
        );
    }

    // Stepping at 30Hz (33ms) must never overshoot > 1.02 or drop negative on expand_t
    let mut max_ex = 0.0_f32;
    for _ in 0..90 {
        app.expand_t.step(0.033);
        max_ex = max_ex.max(app.expand_t.value);
        assert!(app.expand_t.value >= -0.001);
    }
    assert!(max_ex <= 1.005);
}

#[test]
fn shelf_context_menu_works_across_all_filters_phone_and_clipboard() {
    let mut app = make_test_app();
    app.lifecycle = NotchLifecycle::Expanded;
    app.active_page = CarouselPage::Shelf;
    app.shelf.items = vec![
        ShelfEntry::from_path(PathBuf::from("photo_one.png")),
        ShelfEntry::from_path(PathBuf::from("clip_two.mp4")),
        ShelfEntry::from_path(PathBuf::from("notes_three.pdf")),
    ];
    app.phone_received_items = vec![ShelfEntry::from_path(PathBuf::from("phone_shot.jpg"))];
    let clip_url = "https://example.com/a?utm_source=x";
    app.clipboard_history.items.push_back(ClipboardEntry {
        id: 42,
        preview: clip_url.into(),
        created_epoch_secs: 100,
        pinned: false,
        payload: ClipboardPayload::Text(clip_url.into()),
        cached_smart_kind: classify_smart_text(clip_url),
        url_meta: None,
        time_label: String::new(),
    });

    // Shelf::All filter with Image (idx 0 -> key 1), Video (idx 1 -> key 2), PDF (idx 2 -> key 3)
    app.shelf_mode = ShelfMode::Files;
    app.shelf_file_filter = ShelfFileFilter::All;
    app.shelf_card_bounds_dip = vec![
        (1, 100.0, 100.0, 180.0, 180.0),
        (2, 200.0, 100.0, 280.0, 180.0),
        (3, 300.0, 100.0, 380.0, 180.0),
    ];

    let img_menu = app
        .resolve_shelf_context_menu_for_point(140.0, 140.0)
        .expect("Image card in All filter must open context menu");
    assert_eq!(img_menu.target, ShelfCtxTarget::File(0));
    assert!(img_menu.is_image);
    assert!(img_menu.is_transformable);

    let vid_menu = app
        .resolve_shelf_context_menu_for_point(240.0, 140.0)
        .expect("Video card in All filter must open context menu");
    assert_eq!(vid_menu.target, ShelfCtxTarget::File(1));
    assert!(!vid_menu.is_image);
    assert!(vid_menu.is_transformable);

    let pdf_menu = app
        .resolve_shelf_context_menu_for_point(340.0, 140.0)
        .expect("PDF card in All filter must open context menu");
    assert_eq!(pdf_menu.target, ShelfCtxTarget::File(2));
    assert!(pdf_menu.is_transformable);

    // Same image card in ShelfFileFilter::Images still maps to orig_idx 0 (card_key 1)
    app.shelf_file_filter = ShelfFileFilter::Images;
    let img_only = app
        .resolve_shelf_context_menu_for_point(140.0, 140.0)
        .expect("Image card in Images filter must work");
    assert_eq!(img_only.target, ShelfCtxTarget::File(0));

    // Phone mode card (0x4000_0000_0000_0000 | 1) must also resolve
    app.shelf_mode = ShelfMode::Phone;
    app.shelf_card_bounds_dip = vec![(0x4000_0000_0000_0000u64 | 1, 100.0, 100.0, 180.0, 180.0)];
    let phone_menu = app
        .resolve_shelf_context_menu_for_point(140.0, 140.0)
        .expect("Phone card must open context menu");
    assert_eq!(phone_menu.target, ShelfCtxTarget::PhoneFile(0));
    assert!(phone_menu.is_image);

    // Clipboard Link card
    app.shelf_mode = ShelfMode::Clipboard;
    app.shelf_card_bounds_dip = vec![(0x8000_0000_0000_0000u64 | 42, 100.0, 100.0, 260.0, 180.0)];
    let clip_menu = app
        .resolve_shelf_context_menu_for_point(160.0, 140.0)
        .expect("Clipboard URL card must open context menu");
    assert_eq!(clip_menu.target, ShelfCtxTarget::Clip(42));
    assert!(clip_menu.is_link);
}

#[test]
fn snap_grid_slots_and_conditional_bt_battery_visibility() {
    let mut cfg = AppConfig::default();
    cfg.normalize_widgets();

    // Critical rule: 0 BT battery devices => ConnectedDevicesBattery MUST be excluded
    let docked_no_bt = visible_docked_widgets(&cfg.widgets, 0);
    assert!(!docked_no_bt.contains(&WidgetId::ConnectedDevicesBattery));
    assert_eq!(docked_no_bt.len(), 7);

    // With >= 1 BT battery device => ConnectedDevicesBattery appears in its grid slot
    let bt_sample = [BtDeviceBattery {
        name: "MX Master 3S".into(),
        percent: 82,
    }];
    let docked_with_bt = visible_docked_widgets(&cfg.widgets, bt_sample.len());
    assert!(docked_with_bt.contains(&WidgetId::ConnectedDevicesBattery));
    assert_eq!(docked_with_bt.len(), 8);

    // Detached widget leaves grid without empty gaps
    cfg.widget_slot_mut(WidgetId::Weather).detached = true;
    let after_detach = visible_docked_widgets(&cfg.widgets, 1);
    assert!(!after_detach.contains(&WidgetId::Weather));
    assert_eq!(after_detach.len(), 7);

    // Check aligned Snap-Grid non-overlapping invariants for all counts 1..=8
    for n in 1..=WidgetId::ALL.len() {
        let slice = &WidgetId::ALL[..n];
        let (slots, _) = compute_widget_grid_slots(slice, 10.0, 10.0, 540.0, 220.0, 0.0);
        assert_eq!(slots.len(), n);
        let cols = snap_grid_columns_for_count(n);
        for (i, s) in slots.iter().enumerate() {
            assert_eq!(s.index, i);
            assert!(s.w > 0.0 && s.h > 0.0);
            if i % cols > 0 {
                // Strictly aligned horizontally next to previous cell in same row (no gap jump)
                let prev = slots[i - 1];
                assert!((s.y - prev.y).abs() < 0.01);
                assert!(s.x > prev.x + prev.w);
            }
        }
    }

    // Swapping slots swaps exact order and preserves all widgets
    let before = cfg.widgets[0].id;
    let target = cfg.widgets[3].id;
    assert!(cfg.swap_widget_slots(before, target));
    assert_eq!(cfg.widgets[0].id, target);
    assert_eq!(cfg.widgets[3].id, before);
}

#[test]
fn widgets_config_serde_defaults_and_section_reset() {
    // Legacy JSON without Wave 11.2 fields deserializes cleanly with defaults
    let mut json_val = serde_json::to_value(AppConfig::default()).unwrap();
    let obj = json_val.as_object_mut().unwrap();
    obj.remove("widgets");
    obj.remove("dev_status_custom_note");
    obj.remove("dev_status_file_path");
    let mut legacy: AppConfig =
        serde_json::from_value(json_val).expect("legacy config JSON must deserialize");
    legacy.normalize_widgets();
    assert_eq!(legacy.widgets.len(), WidgetId::ALL.len());
    assert!(legacy
        .widgets
        .iter()
        .all(|w| w.enabled == (w.id != WidgetId::LiveTicker) && !w.detached));

    let mut cfg = AppConfig::default();
    cfg.notch_power_mode = NotchPowerMode::Light;
    cfg.widget_slot_mut(WidgetId::Clock).detached = true;
    cfg.widget_slot_mut(WidgetId::Clock).floating_x = Some(420);
    cfg.dev_status_custom_note = "Sprint 4 active".into();
    cfg.swap_widget_slots(WidgetId::Weather, WidgetId::QuickActions);

    cfg.reset_section(ConfigSectionId::Widgets);
    assert_eq!(cfg.widgets[0].id, WidgetId::Weather);
    assert!(!cfg.widget_slot(WidgetId::Clock).detached);
    assert!(cfg.dev_status_custom_note.is_empty());
    // Other sections preserved
    assert_eq!(cfg.notch_power_mode, NotchPowerMode::Light);
}

#[test]
fn power_plan_guid_roundtrip_and_dev_note_resolution() {
    for plan in WindowsPowerPlan::SELECTABLE {
        let g = plan.guid().expect("selectable plan must have GUID");
        assert_eq!(WindowsPowerPlan::from_guid(g), plan);
    }

    assert_eq!(resolve_dev_status_note("  Building Nens  ", ""), "Building Nens");
    let mut tmp = std::env::temp_dir();
    tmp.push(format!("nens_dev_note_{}.txt", std::process::id()));
    std::fs::write(&tmp, "\n  Live agent: Wave 11.2 tests  \nsecond line").unwrap();
    let res = resolve_dev_status_note("fallback", &tmp.to_string_lossy());
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(res, "Live agent: Wave 11.2 tests");
}
