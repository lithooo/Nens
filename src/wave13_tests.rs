//! Mini-Wave 13.1 unit tests:
//! - Startup Welcome pill deduplication (strictly once per launch, zero flip/replay)
//! - Cursor hygiene (`UiAction::NoOp` -> Arrow, interactive -> Hand, inputs -> IBeam, resize -> SizeNS)
//! - Calendar smooth springs across Normal / Light / UltraBatterySaver + zero colliding hover IDs.

use std::collections::HashSet;

use windows::Win32::Foundation::{HWND, RECT};

use crate::app::{
    action_control_id, AppState, CarouselPage, FocusedField, HitTarget, HudKind, NotchLifecycle,
    PillContentKey, UiAction,
};
use crate::config::{AppConfig, NotchPowerMode};
use crate::render::ui::{
    compute_calendar_editor_transition, compute_calendar_month_transition,
};
use crate::win32::fullscreen::MonitorRect;
use crate::win32::window::{
    resolve_cursor_for_action, resolve_cursor_for_point, NotchCursorKind,
};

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
    cfg.daily_glance_enabled = true;
    cfg.smart_greeting_on_wake = true;
    cfg.daily_glance_last_date.clear();
    AppState::new(cfg, String::new(), mons, 1.0)
}

fn make_hit(x: f32, y: f32, w: f32, h: f32, action: UiAction) -> HitTarget {
    let control_id = action_control_id(&action);
    HitTarget {
        x,
        y,
        w,
        h,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    }
}

#[test]
fn wave13_1_startup_welcome_pill_triggers_strictly_once_without_flip() {
    let mut app = make_test_app();
    assert!(!app.startup_welcome_shown);
    assert_eq!(app.hud_event_rev, 0);

    // 1. First cold-launch trigger succeeds cleanly and syncs active_pill_key with zero flip.
    assert!(app.trigger_startup_welcome(HWND::default()));
    assert!(app.startup_welcome_shown);
    assert_eq!(app.hud_kind, Some(HudKind::DailyGlance));
    assert!(!app.pill_trans_active);
    let rev_after_first = app.hud_event_rev;
    assert_eq!(
        app.active_pill_key,
        PillContentKey::Hud(HudKind::DailyGlance, rev_after_first)
    );
    assert_eq!(app.config.daily_glance_last_date, AppState::today_date_string());

    // 2. Second launch call is strictly ignored and does NOT bump hud_event_rev.
    assert!(!app.trigger_startup_welcome(HWND::default()));
    assert_eq!(app.hud_event_rev, rev_after_first);

    // 3. Follow-up TIMER_PRAYER_TICK daily glance check is deduplicated (zero second play).
    assert!(!app.maybe_trigger_daily_glance(false));
    assert_eq!(app.hud_event_rev, rev_after_first);

    // 4. Follow-up non-forced smart greeting while active/within cooldown is deduplicated.
    assert!(!app.trigger_smart_greeting_with_force(HWND::default(), false));
    assert_eq!(app.hud_event_rev, rev_after_first);

    // 5. Explicit Settings Preview / Test Lab force trigger still works on demand.
    assert!(app.trigger_smart_greeting_with_force(HWND::default(), true));
    assert_eq!(app.hud_kind, Some(HudKind::DailyGlance));
}

#[test]
fn wave13_1_cursor_hygiene_returns_arrow_for_noop_and_hand_or_ibeam_for_controls() {
    assert_eq!(
        resolve_cursor_for_action(&UiAction::NoOp),
        NotchCursorKind::Arrow
    );
    assert_eq!(
        resolve_cursor_for_action(&UiAction::SelectPage(CarouselPage::Widgets)),
        NotchCursorKind::Hand
    );
    assert_eq!(
        resolve_cursor_for_action(&UiAction::CalendarOpenNewForm),
        NotchCursorKind::Hand
    );
    assert_eq!(
        resolve_cursor_for_action(&UiAction::CalendarEditLocal("ev1".into())),
        NotchCursorKind::Hand
    );
    assert_eq!(
        resolve_cursor_for_action(&UiAction::CalendarFocusField(FocusedField::CalendarTitle)),
        NotchCursorKind::IBeam
    );
    assert_eq!(
        resolve_cursor_for_action(&UiAction::AiFocusPrompt),
        NotchCursorKind::IBeam
    );

    let mut app = make_test_app();
    app.lifecycle = NotchLifecycle::Expanded;
    app.resize_grip_bounds_dip = Some((500.0, 330.0, 620.0, 344.0));
    // Backdrop NoOp pushed first (lowest z-order), interactive button & text input on top
    app.hit_targets.push(make_hit(100.0, 40.0, 600.0, 280.0, UiAction::NoOp));
    app.hit_targets
        .push(make_hit(620.0, 50.0, 54.0, 22.0, UiAction::CalendarOpenNewForm));
    app.hit_targets.push(make_hit(
        420.0,
        100.0,
        180.0,
        22.0,
        UiAction::CalendarFocusField(FocusedField::CalendarTitle),
    ));

    // Blank card background inside NoOp container -> Arrow (never Hand!)
    assert_eq!(resolve_cursor_for_point(&app, 250.0, 160.0), NotchCursorKind::Arrow);
    // Interactive "+ Add" button -> Hand
    assert_eq!(resolve_cursor_for_point(&app, 645.0, 60.0), NotchCursorKind::Hand);
    // Text input box -> IBeam
    assert_eq!(resolve_cursor_for_point(&app, 480.0, 110.0), NotchCursorKind::IBeam);
    // Bottom resize grip -> SizeNS
    assert_eq!(resolve_cursor_for_point(&app, 560.0, 338.0), NotchCursorKind::SizeNS);
    // Outside all hit targets -> Arrow
    assert_eq!(resolve_cursor_for_point(&app, 10.0, 10.0), NotchCursorKind::Arrow);
}

#[test]
fn wave13_1_calendar_springs_obey_power_modes_and_ids_never_collide() {
    // 1. Normal mode: smooth editor, month, and selected-day spring transitions
    let mut app = make_test_app();
    app.config.notch_power_mode = NotchPowerMode::Normal;
    app.apply_motion_preset();
    app.calendar_view_ym = (2026, 12);
    app.calendar_selected_ymd = (2026, 12, 10);
    app.sync_calendar_selection_spring(true);

    app.execute_action(HWND::default(), UiAction::CalendarOpenNewForm);
    assert!(app.calendar_form_open);
    assert!((app.calendar_editor_t.target - 1.0).abs() < 1e-4);
    assert!(app.calendar_editor_t.value < 0.05);
    assert!(app.should_animate());
    for _ in 0..90 {
        app.calendar_editor_t.step(1.0 / 60.0);
    }
    assert!(app.calendar_editor_t.is_settled());
    assert!((app.calendar_editor_t.value - 1.0).abs() < 0.01);

    // Crossfade helper has no zero-alpha dead frames mid-transition
    let (ag_a, _ag_dy, ed_a, _ed_dy) = compute_calendar_editor_transition(0.5);
    assert!(ag_a + ed_a >= 0.90, "ag_a={ag_a}, ed_a={ed_a}");

    // Month transition glides smoothly and clears prev_ym
    app.execute_action(HWND::default(), UiAction::CalendarNextMonth);
    assert_eq!(app.calendar_view_ym, (2027, 1));
    assert_eq!(app.calendar_prev_ym, Some((2026, 12)));
    assert_eq!(app.calendar_month_dir, 1.0);
    assert!(app.calendar_month_t.value < 0.05);
    let (out_a, out_dx, in_a, in_dx) = compute_calendar_month_transition(0.5, 1.0);
    assert!(out_a + in_a >= 0.90);
    assert!(out_dx < 0.0 && in_dx > 0.0);

    // Day selection animates (col, row) smoothly in same month
    app.calendar_view_ym = (2026, 12);
    app.calendar_selected_ymd = (2026, 12, 1);
    app.sync_calendar_selection_spring(true);
    let col0 = app.calendar_sel_col.value;
    let row0 = app.calendar_sel_row.value;
    app.execute_action(HWND::default(), UiAction::CalendarSelectDay(2026, 12, 22));
    assert!(
        (app.calendar_sel_col.target - col0).abs() > 0.01
            || (app.calendar_sel_row.target - row0).abs() > 0.01
    );
    assert!(app.calendar_agenda_t.value < 0.05);

    // 2. Light mode: critically damped (zeta >= 1.0, zero overshoot at 30Hz)
    app.config.notch_power_mode = NotchPowerMode::Light;
    app.apply_motion_preset();
    for sp in [
        app.calendar_editor_t,
        app.calendar_month_t,
        app.calendar_agenda_t,
        app.calendar_sel_col,
        app.calendar_sel_row,
        app.calendar_sel_vis,
    ] {
        let crit = 2.0 * sp.stiffness.sqrt();
        assert!(
            sp.damping >= crit - 0.05,
            "Light mode spring must be critically damped: d={}, crit={}",
            sp.damping,
            crit
        );
    }

    // 3. UltraBatterySaver: instant snap on editor open/close, month switch, and day select
    app.config.notch_power_mode = NotchPowerMode::UltraBatterySaver;
    app.apply_motion_preset();
    app.execute_action(HWND::default(), UiAction::CalendarCancelForm);
    assert!(!app.calendar_form_open);
    assert_eq!(app.calendar_editor_t.value, 0.0);
    assert!(app.calendar_editor_t.is_settled());

    app.execute_action(HWND::default(), UiAction::CalendarOpenNewForm);
    assert_eq!(app.calendar_editor_t.value, 1.0);
    assert!(app.calendar_editor_t.is_settled());

    app.execute_action(HWND::default(), UiAction::CalendarPrevMonth);
    assert_eq!(app.calendar_month_t.value, 1.0);
    assert_eq!(app.calendar_prev_ym, None);

    app.execute_action(HWND::default(), UiAction::CalendarSelectDay(2026, 11, 15));
    assert!(app.calendar_sel_col.is_settled());
    assert!(app.calendar_sel_row.is_settled());
    assert_eq!(app.calendar_agenda_t.value, 1.0);

    // 4. Calendar interactive control IDs are strictly collision-free (no colliding hover IDs)
    let mut actions = vec![
        UiAction::CalendarPrevMonth,
        UiAction::CalendarNextMonth,
        UiAction::CalendarJumpToday,
        UiAction::CalendarJumpToUpcoming,
        UiAction::CalendarOpenNewForm,
        UiAction::CalendarSaveForm,
        UiAction::CalendarCancelForm,
        UiAction::CalendarCycleColor,
        UiAction::CalendarCycleReminder,
        UiAction::CalendarSyncNow,
        UiAction::CalendarFocusField(FocusedField::CalendarTitle),
        UiAction::CalendarFocusField(FocusedField::CalendarDate),
        UiAction::CalendarFocusField(FocusedField::CalendarStart),
        UiAction::CalendarFocusField(FocusedField::CalendarEnd),
        UiAction::CalendarFocusField(FocusedField::CalendarNotes),
    ];
    for d in 1..=31 {
        actions.push(UiAction::CalendarSelectDay(2026, 12, d));
    }
    let mut seen = HashSet::new();
    for act in &actions {
        let id = action_control_id(act);
        assert!(id != 0, "interactive calendar action {act:?} must not use NoOp id 0");
        assert!(
            seen.insert(id),
            "duplicate/colliding calendar control_id {id} for {act:?}"
        );
    }
}


mod wave13_2_tests {
    use super::*;
    use crate::app::WidgetResizeAxis;
    use crate::config::{supported_spans, AppConfig, WidgetId, WidgetSlotConfig, WidgetSpan};
    use crate::render::ui::widgets_page::{
        compute_bento_grid_layout, WIDGET_MIN_LABEL_FONT_PX, WIDGET_MIN_META_FONT_PX,
    };
    use crate::win32::floating_widget::{
        clamp_float_origin_to_work_area, is_in_notch_dock_zone, resolve_float_spawn_origin,
    };

    #[test]
    fn bento_grid_spans_reflow_without_stretching_detached_neighbors() {
        let items_all = vec![
            (WidgetId::Clock, WidgetSpan::Wide2x1),
            (WidgetId::Weather, WidgetSpan::Small1x1),
            (WidgetId::SystemVitals, WidgetSpan::Tall1x2),
            (WidgetId::QuickActions, WidgetSpan::Small1x1),
            (WidgetId::PowerPerformance, WidgetSpan::Wide2x1),
        ];
        let (slots_all, _, metrics_all) =
            compute_bento_grid_layout(&items_all, 16.0, 56.0, 520.0, 320.0, 0.0);
        assert_eq!(metrics_all.cols, 3);
        assert_eq!(slots_all.len(), 5);

        for i in 0..slots_all.len() {
            for j in (i + 1)..slots_all.len() {
                let a = slots_all[i];
                let b = slots_all[j];
                let overlap = a.x < b.x + b.w - 0.5
                    && a.x + a.w - 0.5 > b.x
                    && a.y < b.y + b.h - 0.5
                    && a.y + a.h - 0.5 > b.y;
                assert!(!overlap, "Bento slots {:?} and {:?} overlapped", a.id, b.id);
            }
        }

        let items_with_large = vec![
            (WidgetId::QuickNotesScratchpad, WidgetSpan::Large2x2),
            (WidgetId::Weather, WidgetSpan::Small1x1),
            (WidgetId::Clock, WidgetSpan::Small1x1),
        ];
        let (slots_large, _, metrics_large) =
            compute_bento_grid_layout(&items_with_large, 16.0, 56.0, 520.0, 320.0, 0.0);
        let large_w_expected = 2.0 * metrics_large.cell_w + metrics_large.gap;
        assert!((slots_large[0].w - large_w_expected).abs() < 0.01);
        assert!(
            (slots_large[0].h - (2.0 * metrics_large.cell_h + metrics_large.gap)).abs() < 0.01
        );

        let single_items = vec![(WidgetId::Clock, WidgetSpan::Small1x1)];
        let (single_slots, _, single_metrics) =
            compute_bento_grid_layout(&single_items, 16.0, 56.0, 520.0, 320.0, 0.0);
        assert_eq!(single_slots.len(), 1);
        assert_eq!(single_slots[0].span, WidgetSpan::Small1x1);
        assert!((single_slots[0].w - single_metrics.cell_w).abs() < 0.01);
        assert!((single_slots[0].h - single_metrics.cell_h).abs() < 0.01);
    }

    #[test]
    fn widget_span_serde_roundtrip_and_legacy_config_compat() {
        for &span in &WidgetSpan::ALL {
            let json = serde_json::to_string(&span).expect("serialize WidgetSpan");
            let parsed: WidgetSpan = serde_json::from_str(&json).expect("deserialize WidgetSpan");
            assert_eq!(parsed, span);
        }

        let legacy_json = r#"{
            "id": "SystemVitals",
            "enabled": true,
            "detached": false,
            "always_on_top": false,
            "floating_x": 120,
            "floating_y": 80
        }"#;
        let legacy_slot: WidgetSlotConfig =
            serde_json::from_str(legacy_json).expect("legacy widget slot deserialization");
        assert_eq!(legacy_slot.span, None);
        assert_eq!(
            legacy_slot.effective_span(),
            WidgetSpan::default_for(WidgetId::SystemVitals)
        );

        let mut cfg = AppConfig::default();
        cfg.widget_slot_mut(WidgetId::Weather).span = Some(WidgetSpan::Tall1x2);
        cfg.normalize_widgets();
        assert!(supported_spans(WidgetId::Weather)
            .contains(&cfg.widget_slot(WidgetId::Weather).effective_span()));

        cfg.move_widget_slot_before(WidgetId::QuickNotesScratchpad, WidgetId::Weather);
        assert_eq!(cfg.widgets[0].id, WidgetId::QuickNotesScratchpad);
        cfg.reset_widgets_layout();
        assert_eq!(cfg.widgets[0].id, WidgetId::ALL[0]);
        for &id in &WidgetId::ALL {
            assert_eq!(
                cfg.widget_slot(id).effective_span(),
                WidgetSpan::default_for(id)
            );
        }
    }

    #[test]
    fn dual_monitor_and_negative_x_rc_work_clamping_prevents_offscreen_spawn() {
        let left_neg_mon = (-1920, 0, 0, 1080);
        let primary_mon = (0, 0, 1920, 1040);
        let all_work = [left_neg_mon, primary_mon];

        let (cx, cy) = clamp_float_origin_to_work_area(left_neg_mon, -2500, -120, 260, 140);
        assert!(cx >= left_neg_mon.0 + 8);
        assert!(cx + 260 <= left_neg_mon.2 - 8);
        assert!(cy >= left_neg_mon.1 + 8);
        assert!(cy + 140 <= left_neg_mon.3 - 8);

        let (sx, sy) =
            resolve_float_spawn_origin(Some((-1400, 320)), &all_work, primary_mon, &[], 260, 140);
        assert!(sx >= -1920 && sx + 260 <= 0);
        assert!(sy >= 0 && sy + 140 <= 1080);

        let (fx, fy) =
            resolve_float_spawn_origin(Some((9800, 4200)), &all_work, primary_mon, &[], 260, 140);
        assert!(fx >= primary_mon.0 && fx + 260 <= primary_mon.2);
        assert!(fy >= primary_mon.1 && fy + 140 <= primary_mon.3);
    }

    #[test]
    fn drag_to_notch_dock_zone_and_state_machine() {
        let primary_mon = (0, 0, 1920, 1080);
        let neg_mon = (-1920, 0, 0, 1080);

        assert!(is_in_notch_dock_zone(
            primary_mon,
            1.0,
            (960, 24),
            (820, 18, 1080, 154)
        ));
        assert!(!is_in_notch_dock_zone(
            primary_mon,
            1.0,
            (960, 360),
            (820, 340, 1080, 476)
        ));
        assert!(is_in_notch_dock_zone(
            neg_mon,
            1.25,
            (-960, 30),
            (-1090, 20, -830, 150)
        ));

        let mut app = make_test_app();
        app.lifecycle = NotchLifecycle::Hidden;
        app.config.widget_slot_mut(WidgetId::Clock).detached = true;

        app.on_floating_widget_drag_hover(WidgetId::Clock);
        assert_eq!(app.widget_dock_hover, Some(WidgetId::Clock));
        assert!(app.widget_dock_woke_notch);
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);

        app.on_floating_widget_drag_leave(WidgetId::Clock);
        assert_eq!(app.widget_dock_hover, None);
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        app.on_floating_widget_drag_hover(WidgetId::Clock);
        app.on_floating_widget_drag_drop(WidgetId::Clock);
        assert_eq!(app.widget_dock_hover, None);
        assert!(!app.config.widget_slot(WidgetId::Clock).detached);
        assert_eq!(app.widget_pop_in_id, Some(WidgetId::Clock));
        assert_eq!(app.active_page, CarouselPage::Widgets);
    }

    #[test]
    fn edit_float_cursor_hygiene_and_typography_floors() {
        assert!(WIDGET_MIN_META_FONT_PX >= 10.5);
        assert!(WIDGET_MIN_LABEL_FONT_PX >= 12.0);

        let mut app = make_test_app();
        app.lifecycle = NotchLifecycle::Expanded;
        app.active_page = CarouselPage::Widgets;
        app.widgets_customize_mode = true;
        app.widget_resize_handles_dip
            .push((WidgetId::Clock, WidgetResizeAxis::Right, 200.0, 90.0, 212.0, 160.0));
        app.widget_resize_handles_dip
            .push((WidgetId::Clock, WidgetResizeAxis::Bottom, 80.0, 166.0, 198.0, 178.0));
        app.widget_resize_handles_dip
            .push((WidgetId::Clock, WidgetResizeAxis::BottomRight, 196.0, 164.0, 212.0, 178.0));
        app.widget_resize_handles_dip
            .push((WidgetId::Clock, WidgetResizeAxis::TopRight, 196.0, 66.0, 212.0, 82.0));
        app.widget_resize_handles_dip
            .push((WidgetId::Clock, WidgetResizeAxis::BottomLeft, 66.0, 164.0, 82.0, 178.0));
        app.widget_slot_bounds_dip
            .push((WidgetId::Clock, 70.0, 70.0, 210.0, 176.0));
        app.hit_targets
            .push(make_hit(10.0, 10.0, 80.0, 28.0, UiAction::NoOp));
        app.hit_targets.push(make_hit(
            260.0,
            14.0,
            52.0,
            24.0,
            UiAction::WidgetDetach(WidgetId::Weather),
        ));

        assert_eq!(resolve_cursor_for_point(&app, 206.0, 120.0), NotchCursorKind::SizeWE);
        assert_eq!(resolve_cursor_for_point(&app, 140.0, 172.0), NotchCursorKind::SizeNS);
        assert_eq!(resolve_cursor_for_point(&app, 204.0, 170.0), NotchCursorKind::SizeNWSE);
        assert_eq!(resolve_cursor_for_point(&app, 204.0, 74.0), NotchCursorKind::SizeNESW);
        assert_eq!(resolve_cursor_for_point(&app, 74.0, 170.0), NotchCursorKind::SizeNESW);
        assert_eq!(resolve_cursor_for_point(&app, 120.0, 120.0), NotchCursorKind::SizeAll);
        assert_eq!(resolve_cursor_for_point(&app, 40.0, 20.0), NotchCursorKind::Arrow);
        assert_eq!(resolve_cursor_for_point(&app, 280.0, 24.0), NotchCursorKind::Hand);
    }
}

mod wave13_3_tests {
    use super::*;
    use crate::app::WidgetResizeAxis;
    use crate::config::{supported_spans, AppConfig, WidgetId, WidgetSpan};
    use crate::render::ui::widgets_page::{
        apply_widget_resize_anchor, compute_8dir_resize_target, compute_bento_grid_layout,
        compute_system_vitals_layout, SystemVitalsVisualMode, WidgetLayoutTier,
    };
    use crate::win32::floating_widget::{resolve_float_drag_end, FloatDragEndAction};

    #[test]
    fn drag_to_notch_dock_end_unconditionally_docks_pinned_floating_widgets() {
        assert_eq!(resolve_float_drag_end(false, true, true), FloatDragEndAction::IgnoreClick);
        assert_eq!(resolve_float_drag_end(true, false, false), FloatDragEndAction::SavePosition);
        assert_eq!(resolve_float_drag_end(true, true, false), FloatDragEndAction::DockToNotch);
        assert_eq!(resolve_float_drag_end(true, false, true), FloatDragEndAction::DockToNotch);

        let mut app = make_test_app();
        app.lifecycle = NotchLifecycle::Hidden;
        {
            let slot = app.config.widget_slot_mut(WidgetId::Weather);
            slot.detached = true;
            slot.always_on_top = true;
            slot.floating_x = Some(420);
            slot.floating_y = Some(18);
        }

        app.on_floating_widget_drag_hover(WidgetId::Weather);
        app.on_floating_widget_drag_drop(WidgetId::Weather);
        let slot_after = app.config.widget_slot(WidgetId::Weather);
        assert!(!slot_after.detached);
        assert!(slot_after.always_on_top);
        assert_eq!(slot_after.floating_x, None);
        assert_eq!(slot_after.floating_y, None);
        assert_eq!(app.widget_pop_in_id, Some(WidgetId::Weather));
        assert_eq!(app.active_page, CarouselPage::Widgets);
    }

    #[test]
    fn all_widgets_support_full_3x3_spans_and_8dir_top_left_resize_shifts_anchors() {
        for &id in &WidgetId::ALL {
            let sups = supported_spans(id);
            assert_eq!(sups.len(), 9, "{id:?} must support all 9 spans");
            assert!(sups.contains(&WidgetSpan::FullWidth3x1));
            assert!(sups.contains(&WidgetSpan::WideTall3x2));
            assert!(sups.contains(&WidgetSpan::Tall1x3));
            assert!(sups.contains(&WidgetSpan::Wide2x3));
            assert!(sups.contains(&WidgetSpan::FullGrid3x3));
        }

        // Pulling Left edge from (col=1, row=0, 1x1) leftward shifts anchor col to 0 and expands to 2x1.
        let left_t = compute_8dir_resize_target(
            WidgetResizeAxis::Left,
            1,
            0,
            WidgetSpan::Small1x1,
            -120.0,
            0.0,
            150.0,
            110.0,
            8.0,
            3,
            3,
        );
        assert_eq!(left_t.col, 0);
        assert_eq!(left_t.row, 0);
        assert_eq!(left_t.span, WidgetSpan::Wide2x1);

        // Pulling Top edge from (col=0, row=1, 2x1) upward shifts anchor row to 0 and expands to 2x2.
        let top_t = compute_8dir_resize_target(
            WidgetResizeAxis::Top,
            0,
            1,
            WidgetSpan::Wide2x1,
            0.0,
            -105.0,
            150.0,
            110.0,
            8.0,
            3,
            3,
        );
        assert_eq!(top_t.col, 0);
        assert_eq!(top_t.row, 0);
        assert_eq!(top_t.span, WidgetSpan::Large2x2);

        // Pulling BottomRight edge from (col=0, row=0, 1x1) reaches full 3x3 grid span cleanly.
        let full_t = compute_8dir_resize_target(
            WidgetResizeAxis::BottomRight,
            0,
            0,
            WidgetSpan::Small1x1,
            340.0,
            240.0,
            150.0,
            110.0,
            8.0,
            3,
            3,
        );
        assert_eq!(full_t.col, 0);
        assert_eq!(full_t.row, 0);
        assert_eq!(full_t.span, WidgetSpan::FullGrid3x3);

        // Anchor shifting places resized widget cleanly at row 0 without overlapping neighbors.
        let mut cfg = AppConfig::default();
        for &id in &WidgetId::ALL {
            cfg.widget_slot_mut(id).span = Some(WidgetSpan::Small1x1);
        }
        let orig_order = WidgetId::ALL;
        apply_widget_resize_anchor(&mut cfg, 0, &orig_order, WidgetId::PowerPerformance, top_t, 3);
        let items: Vec<(WidgetId, WidgetSpan)> = cfg
            .widgets
            .iter()
            .filter(|w| w.id != WidgetId::ConnectedDevicesBattery)
            .map(|w| (w.id, w.effective_span()))
            .collect();
        let (slots, _, _) = compute_bento_grid_layout(&items, 0.0, 0.0, 480.0, 300.0, 0.0);
        let p_slot = slots.iter().find(|s| s.id == WidgetId::PowerPerformance).unwrap();
        assert_eq!(p_slot.row, 0);
        assert_eq!(p_slot.span, WidgetSpan::Large2x2);
    }

    #[test]
    fn system_vitals_layout_prevents_text_and_ring_overlap_across_all_sizes() {
        let cases = [
            (WidgetLayoutTier::Compact1x1, 132.0, 62.0),
            (WidgetLayoutTier::Wide2x1, 290.0, 62.0),
            (WidgetLayoutTier::FullWide3x1, 460.0, 62.0),
            (WidgetLayoutTier::Tall1x2, 132.0, 180.0),
            (WidgetLayoutTier::Large2x2, 290.0, 180.0),
            (WidgetLayoutTier::FeatureFull, 460.0, 260.0),
        ];
        for (tier, bw, bh) in cases {
            match compute_system_vitals_layout(tier, bw, bh) {
                SystemVitalsVisualMode::HorizontalBars { cols, row_h } => {
                    assert!(cols >= 1 && row_h >= 11.0, "invalid bar metrics at {tier:?}");
                }
                SystemVitalsVisualMode::CircularRings {
                    ring_r,
                    inner_clear_diameter,
                    max_text_w,
                    ..
                } => {
                    assert!(
                        ring_r >= 22.0,
                        "ring diameter ({:.1}px) < 44px at {tier:?}",
                        ring_r * 2.0
                    );
                    assert!(
                        inner_clear_diameter >= max_text_w + 8.0,
                        "ring inner clear ({inner_clear_diameter:.1}) too tight for {max_text_w:.1} at {tier:?}"
                    );
                }
            }
        }
    }
}
