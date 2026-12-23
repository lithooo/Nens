//! Mini-Wave 15.1 Unit Tests
//! Covers: sticky header hit-test precedence, flexible Notch-body docking, Side Widget Tray
//! smart placement avoiding side islands, Sports team matching (Al Ahly / egy.1 / caf.champions)
//! & scoreboard parsing, all 5 VisualizerStyle dispatch paths, System Vitals horizontal bars,
//! and snug Weather unit formatting.

use crate::app::{action_control_id, AppState, CarouselPage, HitTarget, NotchLifecycle, UiAction};
use crate::config::{AppConfig, VisualizerStyle, WidgetId};
use crate::render::ui::widgets_page::{
    clip_hit_rect_y, compute_system_vitals_layout, compute_widget_tray_placement,
    format_weather_temp_with_unit, hidden_tray_widgets, SystemVitalsVisualMode, WidgetLayoutTier,
    WidgetTraySide,
};
use crate::render::ui::evaluate_visualizer_style;
use crate::widgets::live_ticker::{
    canonical_sports_aliases, format_espn_kickoff_local, is_live_ticker_polling_allowed,
    known_espn_soccer_team_id, parse_espn_sports_json_with_tz, parse_espn_team_schedule_json,
    resolve_club_primary_color, SportsMatchState,
};
use crate::win32::floating_widget::{
    is_in_flexible_notch_dock_zone, resolve_float_drag_end, FloatDragEndAction, NotchDockTargetInfo,
};
use crate::win32::fullscreen::MonitorRect;
use windows::Win32::Foundation::RECT;

fn dummy_monitor() -> Vec<MonitorRect> {
    vec![MonitorRect {
        name: "Primary".into(),
        rect: RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        is_primary: true,
    }]
}

fn push_test_hit(app: &mut AppState, x: f32, y: f32, w: f32, h: f32, action: UiAction) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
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
    });
}

#[test]
fn wave15_1_sticky_header_hit_test_precedence_over_scrolled_widgets() {
    // 1. clip_hit_rect_y rejects rects fully scrolled above sticky header boundary
    assert_eq!(clip_hit_rect_y(20.0, 10.0, 80.0, 24.0, 40.0, 240.0), None);
    // Partially scrolled under sticky header clamps strictly to grid top
    let clipped = clip_hit_rect_y(20.0, 28.0, 80.0, 30.0, 40.0, 240.0).unwrap();
    assert!((clipped.1 - 40.0).abs() < 0.01);
    assert!((clipped.3 - 18.0).abs() < 0.01);

    // 2. Reverse hit-testing gives sticky header Edit/Float/NoOp precedence over Quick Actions Mic/Mute
    let mut app = AppState::new(AppConfig::default(), String::new(), dummy_monitor(), 1.0);
    app.lifecycle = NotchLifecycle::Expanded;
    app.active_page = CarouselPage::Widgets;
    app.widgets_header_bounds_dip = Some((280.0, 30.0, 840.0, 60.0));

    // Simulate scrolled Quick Actions button underneath header zone (would have leaked before fix)
    push_test_hit(&mut app, 700.0, 25.0, 100.0, 40.0, UiAction::ToggleSystemMicMute);
    // Sticky header background consumes clicks (NoOp)
    push_test_hit(&mut app, 280.0, 30.0, 560.0, 30.0, UiAction::NoOp);
    // Sticky header Edit & Float buttons pushed last
    push_test_hit(&mut app, 770.0, 32.0, 60.0, 22.0, UiAction::WidgetsToggleCustomize);
    push_test_hit(&mut app, 700.0, 32.0, 64.0, 22.0, UiAction::WidgetsToggleFloatMode);

    let hit_edit = app.hit_targets.iter().rev().find(|t| t.contains(790.0, 42.0)).unwrap();
    assert!(matches!(hit_edit.action, UiAction::WidgetsToggleCustomize));

    let hit_float = app.hit_targets.iter().rev().find(|t| t.contains(720.0, 42.0)).unwrap();
    assert!(matches!(hit_float.action, UiAction::WidgetsToggleFloatMode));

    let hit_hdr_bg = app.hit_targets.iter().rev().find(|t| t.contains(400.0, 42.0)).unwrap();
    assert!(matches!(hit_hdr_bg.action, UiAction::NoOp));
    assert!(crate::win32::window::is_in_widgets_sticky_header(&app, 790.0, 42.0));
    assert!(!crate::win32::window::is_in_widgets_sticky_header(&app, 790.0, 120.0));
}

#[test]
fn wave15_1_flexible_notch_body_dock_zone_and_config_default() {
    // Legacy JSON without dock_on_notch_body defaults to true
    let legacy: AppConfig = serde_json::from_str(&serde_json::to_string(&AppConfig::default()).unwrap())
        .unwrap();
    assert!(legacy.dock_on_notch_body);

    let mut val = serde_json::to_value(AppConfig::default()).unwrap();
    if let Some(obj) = val.as_object_mut() {
        obj.remove("dock_on_notch_body");
    }
    let decoded: AppConfig = serde_json::from_value(val).unwrap();
    assert!(decoded.dock_on_notch_body);

    let mon = (0, 0, 1920, 1080);
    let body_rect = (675, 0, 1245, 310);

    // Closed Notch -> top strip docks, lower body does NOT
    let closed_target = NotchDockTargetInfo {
        notch_expanded: false,
        dock_on_notch_body: true,
        notch_body_screen_rect: None,
    };
    assert!(is_in_flexible_notch_dock_zone(mon, 1.0, (960, 20), (880, 10, 1080, 120), closed_target));
    assert!(!is_in_flexible_notch_dock_zone(mon, 1.0, (960, 220), (880, 180, 1080, 300), closed_target));

    // Expanded Notch + dock_on_notch_body = false -> lower body does NOT dock (only top strip)
    let top_only = NotchDockTargetInfo {
        notch_expanded: true,
        dock_on_notch_body: false,
        notch_body_screen_rect: Some(body_rect),
    };
    assert!(is_in_flexible_notch_dock_zone(mon, 1.0, (960, 20), (880, 10, 1080, 120), top_only));
    assert!(!is_in_flexible_notch_dock_zone(mon, 1.0, (960, 220), (880, 180, 1080, 300), top_only));

    // Expanded Notch + dock_on_notch_body = true -> touching anywhere on open Notch body docks!
    let flex = NotchDockTargetInfo {
        notch_expanded: true,
        dock_on_notch_body: true,
        notch_body_screen_rect: Some(body_rect),
    };
    assert!(is_in_flexible_notch_dock_zone(mon, 1.0, (960, 220), (880, 180, 1080, 300), flex));
    assert!(is_in_flexible_notch_dock_zone(mon, 1.0, (1240, 280), (1180, 220, 1420, 340), flex));
    assert!(!is_in_flexible_notch_dock_zone(mon, 1.0, (1500, 500), (1400, 460, 1640, 580), flex));

    // v1.5.1 release decision invariant remains intact
    assert_eq!(resolve_float_drag_end(true, false, true), FloatDragEndAction::DockToNotch);
    assert_eq!(resolve_float_drag_end(true, true, false), FloatDragEndAction::DockToNotch);
    assert_eq!(resolve_float_drag_end(true, false, false), FloatDragEndAction::SavePosition);
    assert_eq!(resolve_float_drag_end(false, true, true), FloatDragEndAction::IgnoreClick);
}

#[test]
fn wave15_1_side_widget_tray_placement_avoids_active_side_islands() {
    let rects_overlap = |a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)| -> bool {
        a.0 < b.2 && a.2 > b.0 && a.1 < b.3 && a.3 > b.1
    };
    let cw = 1120.0;
    let ch = 540.0;
    let ml = 275.0;
    let mr = 845.0;
    let mt = 0.0;
    let mb = 288.0;

    // (a) No side islands -> Right side, level with Notch
    let p_none = compute_widget_tray_placement(cw, ch, ml, mr, mt, mb, 1.0, None, None, 3);
    assert_eq!(p_none.side, WidgetTraySide::Right);
    assert!(!p_none.below_side_island);
    assert!(p_none.x > mr);

    // (b) Recording active on Right -> flips to opposite free Left side
    let right_isl = (859.0, 2.0, 1005.0, 36.0);
    let p_rec = compute_widget_tray_placement(cw, ch, ml, mr, mt, mb, 1.0, None, Some(right_isl), 3);
    assert_eq!(p_rec.side, WidgetTraySide::Left);
    assert!(!p_rec.below_side_island);
    assert!(p_rec.x + p_rec.w < ml);
    assert!(!rects_overlap((p_rec.x, p_rec.y, p_rec.x + p_rec.w, p_rec.y + p_rec.h), right_isl));

    // (c) Focus active on Left -> uses free Right side
    let left_isl = (115.0, 2.0, 261.0, 36.0);
    let p_foc = compute_widget_tray_placement(cw, ch, ml, mr, mt, mb, 1.0, Some(left_isl), None, 2);
    assert_eq!(p_foc.side, WidgetTraySide::Right);
    assert!(!p_foc.below_side_island);
    assert!(!rects_overlap((p_foc.x, p_foc.y, p_foc.x + p_foc.w, p_foc.y + p_foc.h), left_isl));

    // (d) BOTH Focus (Left) + Recording (Right) active -> placed strictly BELOW active island, ZERO overlap
    let p_both = compute_widget_tray_placement(cw, ch, ml, mr, mt, mb, 1.0, Some(left_isl), Some(right_isl), 4);
    assert!(p_both.below_side_island);
    let tray_box = (p_both.x, p_both.y, p_both.x + p_both.w, p_both.y + p_both.h);
    assert!(!rects_overlap(tray_box, left_isl));
    assert!(!rects_overlap(tray_box, right_isl));
    assert!(p_both.y > right_isl.3);

    // Hidden widgets helper + auto-close on tab switch / collapse
    let mut cfg = AppConfig::default();
    cfg.widget_slot_mut(WidgetId::Clock).enabled = false;
    let hidden = hidden_tray_widgets(&cfg.widgets);
    assert!(hidden.contains(&WidgetId::Clock));

    let mut app = AppState::new(cfg, String::new(), dummy_monitor(), 1.0);
    app.lifecycle = NotchLifecycle::Expanded;
    app.active_page = CarouselPage::Widgets;
    app.set_widgets_edit_mode(true);
    assert!(app.is_widget_tray_open());

    app.active_page = CarouselPage::Music;
    assert!(!app.is_widget_tray_open());

    app.active_page = CarouselPage::Widgets;
    app.collapse_to_pill();
    assert!(!app.is_widget_tray_open());
    assert!(!app.widgets_customize_mode);
}

#[test]
fn wave15_1_sports_al_ahly_alias_matching_and_scoreboard_parsing() {
    // Aliases & known ESPN team IDs
    assert!(canonical_sports_aliases("Al Ahly").iter().any(|a| a == "ahly"));
    assert!(canonical_sports_aliases("Al-Ahly").iter().any(|a| a == "al ahly"));
    assert_eq!(known_espn_soccer_team_id("Al Ahly"), Some("10207"));
    assert_eq!(known_espn_soccer_team_id("Ahly"), Some("10207"));
    assert_eq!(known_espn_soccer_team_id("Al-Ahly"), Some("10207"));
    assert_eq!(known_espn_soccer_team_id("Zamalek"), Some("8392"));
    assert_eq!(known_espn_soccer_team_id("Real Madrid"), Some("86"));
    assert_eq!(resolve_club_primary_color("Al Ahly", "AHL", Some("000000"), None), [200, 16, 46]);
    assert_eq!(format_espn_kickoff_local("2026-12-23T18:00Z", 120), "20:00");

    // Off Switch = Off gate
    let mut cfg = AppConfig::default();
    cfg.widget_slot_mut(WidgetId::LiveTicker).enabled = false;
    assert!(!is_live_ticker_polling_allowed(&cfg));
    cfg.widget_slot_mut(WidgetId::LiveTicker).enabled = true;
    assert!(is_live_ticker_polling_allowed(&cfg));

    // Mock Egyptian Premier League scoreboard with live Al Ahly match
    let egy_json = r#"{
      "leagues": [{"name": "Egyptian Premier League", "abbreviation": "EGY.1"}],
      "events": [{
        "date": "2026-12-23T18:00Z",
        "name": "Al Ahly vs Zamalek",
        "shortName": "AHL vs ZAM",
        "status": {"displayClock": "67'", "type": {"state": "in", "shortDetail": "67'"}},
        "competitions": [{
          "competitors": [
            {"homeAway": "home", "score": "2", "team": {"displayName": "Al Ahly", "shortDisplayName": "Al Ahly", "abbreviation": "AHL", "color": "C8102E"}},
            {"homeAway": "away", "score": "1", "team": {"displayName": "Zamalek", "shortDisplayName": "Zamalek", "abbreviation": "ZAM", "color": "FFFFFF"}}
          ]
        }]
      }]
    }"#;
    let kw = vec!["al-ahly".to_string()];
    let parsed = parse_espn_sports_json_with_tz(&kw, egy_json, 120);
    assert_eq!(parsed.len(), 1);
    let m = &parsed[0];
    assert!(m.is_live);
    assert_eq!(m.primary, "2-1");
    let sp = m.sports.as_ref().unwrap();
    assert_eq!(sp.state, SportsMatchState::Live);
    assert_eq!(sp.status_label, "67'");
    assert_eq!(sp.home_abbr, "AHL");
    assert_eq!(sp.away_abbr, "ZAM");
    assert_eq!(sp.home_color, [200, 16, 46]);
    assert_eq!(sp.competition, "Egyptian Premier League");

    // Mock CAF Champions League scoreboard with upcoming match
    let caf_json = r#"{
      "leagues": [{"name": "CAF Champions League"}],
      "events": [{
        "date": "2026-12-25T18:00Z",
        "name": "Pyramids FC vs Al Ahly",
        "status": {"type": {"state": "pre", "shortDetail": "Scheduled"}},
        "competitions": [{
          "competitors": [
            {"homeAway": "home", "team": {"displayName": "Pyramids FC", "abbreviation": "PYR"}},
            {"homeAway": "away", "team": {"displayName": "Al Ahly", "abbreviation": "AHL"}}
          ]
        }]
      }]
    }"#;
    let caf_parsed = parse_espn_sports_json_with_tz(&["Ahly".into()], caf_json, 120);
    assert_eq!(caf_parsed.len(), 1);
    assert_eq!(caf_parsed[0].sports.as_ref().unwrap().state, SportsMatchState::Upcoming);
    assert_eq!(caf_parsed[0].sports.as_ref().unwrap().kickoff_local, "20:00");

    // Team schedule JSON prioritizes Live > Upcoming > Finished and parses object displayValue scores
    let sched_json = r#"{
      "season": {"displayName": "2026-27 CAF Champions League"},
      "events": [
        {
          "date": "2026-10-25T16:00Z",
          "name": "Al Ahly vs Kitara FC",
          "status": {"type": {"state": "post", "shortDetail": "FT"}},
          "competitions": [{"competitors": [
            {"homeAway": "home", "score": {"displayValue": "4"}, "team": {"displayName": "Al Ahly", "abbreviation": "AHL"}},
            {"homeAway": "away", "score": {"displayValue": "0"}, "team": {"displayName": "Kitara FC", "abbreviation": "KIT"}}
          ]}]
        },
        {
          "date": "2026-12-29T18:00Z",
          "name": "Al Ahly vs Orlando Pirates",
          "status": {"type": {"state": "pre", "shortDetail": "Scheduled"}},
          "competitions": [{"competitors": [
            {"homeAway": "home", "team": {"displayName": "Al Ahly", "abbreviation": "AHL"}},
            {"homeAway": "away", "team": {"displayName": "Orlando Pirates", "abbreviation": "ORL"}}
          ]}]
        }
      ]
    }"#;
    let best = parse_espn_team_schedule_json(sched_json, 120).unwrap();
    assert_eq!(best.sports.as_ref().unwrap().state, SportsMatchState::Upcoming);
    assert_eq!(best.sports.as_ref().unwrap().away_abbr, "ORL");
    assert_eq!(best.primary, "20:00");
}

#[test]
fn wave15_1_visualizer_style_all_five_variants_and_static_gating() {
    let low_spec = [0.20, 0.25, 0.22, 0.18, 0.15];
    let high_spec = [0.90, 0.95, 0.85, 0.78, 0.70];
    let mut kinds = Vec::new();
    for style in VisualizerStyle::ALL {
        let s_low = evaluate_visualizer_style(style, &low_spec, true, 0.4, false);
        let s_high = evaluate_visualizer_style(style, &high_spec, true, 1.2, false);
        let s_frozen_a = evaluate_visualizer_style(style, &low_spec, true, 0.0, true);
        let s_frozen_b = evaluate_visualizer_style(style, &high_spec, true, 3.1, true);
        assert_eq!(s_low.style, style);
        assert_ne!(
            s_low.primary_metric, s_high.primary_metric,
            "{style:?} must react live to spectrum changes"
        );
        assert!(s_frozen_a.frozen && s_frozen_b.frozen);
        assert_eq!(
            s_frozen_a.primary_metric, s_frozen_b.primary_metric,
            "{style:?} must freeze under static_mode"
        );
        assert!(!kinds.contains(&s_low.primitive_kind));
        kinds.push(s_low.primitive_kind);
    }
    assert_eq!(kinds.len(), 5);
}

#[test]
fn wave15_1_system_vitals_horizontal_bars_and_weather_snug_unit() {
    for tier in [
        WidgetLayoutTier::Compact1x1,
        WidgetLayoutTier::Wide2x1,
        WidgetLayoutTier::FullWide3x1,
        WidgetLayoutTier::Tall1x2,
        WidgetLayoutTier::Large2x2,
        WidgetLayoutTier::FeatureFull,
    ] {
        let SystemVitalsVisualMode::HorizontalBars { cols, row_h } =
            compute_system_vitals_layout(tier, 320.0, 200.0);
        assert!(cols == 1 || cols == 2);
        assert!(row_h >= 11.0);
    }

    assert_eq!(format_weather_temp_with_unit("17°", "°C"), "17°C");
    assert_eq!(format_weather_temp_with_unit("68°", "°F"), "68°F");
    assert_eq!(format_weather_temp_with_unit("22", "°C"), "22°C");
}

#[test]
fn wave15_2_clipboard_retry_dedup_and_dib_wrapper() {
    use crate::util::clipboard::{retry_clipboard_op, wrap_dib_bytes_as_bmp};
    use crate::widgets::clipboard_history::ClipboardHistory;
    use std::cell::Cell;

    // 1. Bounded retry succeeds after transient failures
    let attempts = Cell::new(0usize);
    let ok = retry_clipboard_op(5, 1, || {
        let n = attempts.get() + 1;
        attempts.set(n);
        if n < 3 { Err("locked") } else { Ok("captured") }
    });
    assert_eq!(ok, Ok("captured"));
    assert_eq!(attempts.get(), 3);

    // Exhausted retries propagate final error
    let fail_attempts = Cell::new(0usize);
    let err: Result<(), &str> = retry_clipboard_op(3, 0, || {
        fail_attempts.set(fail_attempts.get() + 1);
        Err("still locked")
    });
    assert_eq!(err, Err("still locked"));
    assert_eq!(fail_attempts.get(), 3);

    // 2. Ephemeral clipboard history sequence & SHA-256 content dedup
    let mut hist = ClipboardHistory::new_ephemeral();
    hist.last_captured_seq = 42;
    assert!(hist.should_skip_sequence(42));
    assert!(!hist.should_skip_sequence(43));

    assert!(hist.record_captured_text(windows::Win32::Foundation::HWND::default(), "Hello Nens 1.7.0".into()));
    assert!(!hist.record_captured_text(windows::Win32::Foundation::HWND::default(), "Hello Nens 1.7.0".into()));
    assert_eq!(hist.items.len(), 1);

    let fake_png = b"\x89PNG\r\n\x1a\nfakeimagepayload".to_vec();
    let img_att = crate::widgets::gemini::ImageAttachment {
        label: "clip.png".into(),
        mime_type: "image/png".into(),
        bytes: fake_png,
        width: 100,
        height: 50,
    };
    assert!(hist.record_captured_image(img_att.clone()));
    assert!(!hist.record_captured_image(img_att));
    assert_eq!(hist.items.len(), 2);

    // 3. DIB-to-BMP wrapper produces valid 14-byte BITMAPFILEHEADER + BI_BITFIELDS offset
    assert!(wrap_dib_bytes_as_bmp(&[0u8; 16]).is_none());
    let mut dib = vec![0u8; 40 + 12 + 4];
    dib[0..4].copy_from_slice(&40u32.to_le_bytes()); // biSize = 40
    dib[14..16].copy_from_slice(&32u16.to_le_bytes()); // 32 bpp
    dib[16..20].copy_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
    let bmp = wrap_dib_bytes_as_bmp(&dib).expect("valid DIB");
    assert_eq!(&bmp[0..2], b"BM");
    let total_size = u32::from_le_bytes([bmp[2], bmp[3], bmp[4], bmp[5]]);
    let bf_off = u32::from_le_bytes([bmp[10], bmp[11], bmp[12], bmp[13]]);
    assert_eq!(total_size as usize, 14 + dib.len());
    assert_eq!(bf_off, 14 + 40 + 12);
}

#[test]
fn wave15_2_this_pc_drives_and_safe_path_validation() {
    use crate::widgets::phone_drop::{
        enumerate_logical_drives, enumerate_quick_access_shortcuts, is_restricted_system_folder,
        resolve_sandboxed_pc_root, sanitize_sandboxed_rel_path,
    };

    let drives = enumerate_logical_drives();
    assert!(!drives.is_empty(), "expected at least one logical drive on Windows");
    let c_drive = drives.iter().find(|d| d.letter == "C:" || d.letter == "C");
    assert!(c_drive.is_some(), "expected C: drive in enumeration");
    assert_eq!(c_drive.unwrap().root_id, "drive:C");
    assert!(c_drive.unwrap().total_bytes > 0);

    let shortcuts = enumerate_quick_access_shortcuts();
    assert!(shortcuts.iter().any(|s| s.id == "desktop"));
    assert!(shortcuts.iter().any(|s| s.id == "downloads"));
    assert!(shortcuts.iter().any(|s| s.id == "documents"));
    assert!(shortcuts.iter().any(|s| s.id == "pictures"));
    assert!(shortcuts.iter().any(|s| s.id == "user_profile"));

    let (root_norm, root_path) = resolve_sandboxed_pc_root("drive:C").expect("drive:C valid");
    assert_eq!(root_norm, "drive:C");
    assert!(root_path.is_dir());
    let (doc_norm, _) = resolve_sandboxed_pc_root("documents").expect("documents valid");
    assert_eq!(doc_norm, "documents");
    assert!(resolve_sandboxed_pc_root("invalid_root_xyz").is_err());

    assert_eq!(sanitize_sandboxed_rel_path("sub/dir").unwrap(), "sub/dir");
    assert!(sanitize_sandboxed_rel_path("../secret").is_err());
    assert!(sanitize_sandboxed_rel_path("foo\0bar").is_err());
    assert!(sanitize_sandboxed_rel_path("/abs/path").is_err());
    assert!(sanitize_sandboxed_rel_path("C:/Windows").is_err());

    assert!(is_restricted_system_folder("System Volume Information"));
    assert!(is_restricted_system_folder("$RECYCLE.BIN"));
    assert!(!is_restricted_system_folder("Projects"));
}

#[test]
fn wave15_2_companion_v170_status_and_ws_accept() {
    use crate::config::PhoneDropConfig;
    use crate::widgets::phone_drop::{
        compute_websocket_accept_key, PhoneDropDaemon, RemoteBatteryHealthSnapshot,
        RemoteClipboardLatestSnapshot, RemoteFocusGuardSnapshot, RemoteLiveTickerSnapshot,
        RemotePcStatusSnapshot, RemoteRecorderSnapshot,
    };
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use windows::Win32::Foundation::HWND;

    // 1. RFC 6455 official Sec-WebSocket-Accept test vector
    assert_eq!(
        compute_websocket_accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );

    // 2. v1.7.0 RemotePcStatusSnapshot JSON fields
    let snap = RemotePcStatusSnapshot {
        pc_name: "TEST-PC".into(),
        battery_health: RemoteBatteryHealthSnapshot {
            percent: 78,
            is_charging: true,
            watts: Some(42.5),
            remaining_minutes: Some(34),
            alert_80_enabled: true,
            alert_20_enabled: true,
            ..Default::default()
        },
        focus_guard: RemoteFocusGuardSnapshot {
            enabled: true,
            focus_active: true,
            snoozed: false,
            active_nudge: Some("YouTube".into()),
            ..Default::default()
        },
        recorder: RemoteRecorderSnapshot {
            active: true,
            paused: false,
            elapsed_secs: 12,
            format: "gif".into(),
            gif_mode: true,
            include_nens: false,
        },
        live_ticker: RemoteLiveTickerSnapshot {
            enabled: true,
            mode: "sports".into(),
            mode_label: "Live Sports".into(),
            summary: "AHL 2-1".into(),
            ..Default::default()
        },
        clipboard_latest: RemoteClipboardLatestSnapshot {
            id: 7,
            kind: "image".into(),
            has_image: true,
            image_width: 1920,
            image_height: 1080,
            can_undo: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let json = serde_json::to_value(&snap).unwrap();
    assert_eq!(json["battery_health"]["watts"], 42.5);
    assert_eq!(json["battery_health"]["remaining_minutes"], 34);
    assert_eq!(json["focus_guard"]["active_nudge"], "YouTube");
    assert_eq!(json["recorder"]["gif_mode"], true);
    assert_eq!(json["live_ticker"]["summary"], "AHL 2-1");
    assert_eq!(json["clipboard_latest"]["has_image"], true);

    // 3. Live loopback daemon probe: GET /health & GET /remote/files/roots
    let mut cfg = PhoneDropConfig::default();
    cfg.listen_port = 0; // bind ephemeral or fallback >=1024
    // PhoneDropDaemon clamps <1024 to 1024; pick a high free port safely.
    let free_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    cfg.listen_port = free_port;
    cfg.pair_token = "wave15-2-test-token-abcdef123456".into();
    cfg.strict_lan_encryption = true;

    let mut daemon = PhoneDropDaemon::start(
        HWND::default(),
        &cfg,
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(None)),
        Arc::new(Mutex::new(Default::default())),
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(snap)),
    )
    .expect("start loopback PhoneDropDaemon");
    let port = daemon.listen_port();

    let send_get = |req: &str| -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect daemon");
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    };

    // Unauthenticated /health must bypass strict_lan_encryption & return version 1.7.0
    let health = send_get(&format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"));
    assert!(health.starts_with("HTTP/1.1 200 OK"), "unexpected health: {health}");
    assert!(health.contains("\"version\":\"1.7.0\""), "health missing version 1.7.0: {health}");
    assert!(health.contains("this-pc-files"), "health missing capability: {health}");

    // Authenticated /remote/files/roots (with strict encryption off for plain GET test)
    cfg.strict_lan_encryption = false;
    daemon.sync_config(&cfg);
    let roots = send_get(&format!(
        "GET /remote/files/roots HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
        cfg.pair_token
    ));
    assert!(roots.starts_with("HTTP/1.1 200 OK"), "unexpected roots: {roots}");
    assert!(roots.contains("\"drives\""), "roots missing drives: {roots}");
    assert!(roots.contains("\"quick_access\""), "roots missing quick_access: {roots}");

    daemon.stop_now();
}

#[test]
fn wave15_2_settings_dock_toggle_alert_tests_silhouette_fallback_and_distinct_motion() {
    use crate::config::{sanitize_loaded_config, NotchExpansionStyle, NotchShapeMode, ThemeKind};
    use crate::render::ui::compute_expansion_geometry;
    use crate::util::spring::resolve_motion_physics;

    // 1. Silhouette UI picker has strictly 3 choices; legacy variants fall back cleanly
    assert_eq!(NotchShapeMode::UI_OPTIONS.len(), 3);
    assert_eq!(
        NotchShapeMode::UI_OPTIONS,
        [
            NotchShapeMode::MacBookNotch,
            NotchShapeMode::DynamicIsland,
            NotchShapeMode::PermanentSplitDualPill,
        ]
    );
    assert_eq!(NotchShapeMode::MinimalSlimCapsule.normalize_legacy(), NotchShapeMode::DynamicIsland);
    assert_eq!(NotchShapeMode::FlushTopBar.normalize_legacy(), NotchShapeMode::DynamicIsland);

    let mut legacy_cfg = AppConfig::default();
    legacy_cfg.shape_mode = NotchShapeMode::FlushTopBar;
    legacy_cfg.dock_on_notch_body = false;
    let roundtrip: AppConfig =
        serde_json::from_str(&serde_json::to_string(&legacy_cfg).unwrap()).unwrap();
    assert!(!roundtrip.dock_on_notch_body);
    let mut sanitized = roundtrip;
    sanitize_loaded_config(&mut sanitized);
    assert_eq!(sanitized.shape_mode, NotchShapeMode::DynamicIsland);

    // 2. Theme descriptions clearly distinguish Pure Stealth vs Classic Solid Black
    assert_ne!(
        ThemeKind::PureStealth.short_desc(),
        ThemeKind::ClassicSolidBlack.short_desc()
    );
    assert_ne!(
        ThemeKind::PureStealth.subtitle(),
        ThemeKind::ClassicSolidBlack.subtitle()
    );

    // 3. Motion physics presets are genuinely distinct
    let p_fluid = resolve_motion_physics(0, 1.0, 1.0, true, false, false);
    let p_snappy = resolve_motion_physics(1, 1.0, 1.0, true, false, false);
    let p_silky = resolve_motion_physics(2, 1.0, 1.0, true, false, false);
    let p_reduced = resolve_motion_physics(3, 1.0, 1.0, true, false, false);
    assert!(p_snappy.stiffness_mul > p_fluid.stiffness_mul * 1.5);
    assert!(p_fluid.stiffness_mul > p_silky.stiffness_mul * 1.5);
    assert!(p_reduced.snap_instant);

    // 4. Expansion styles are distinct and VerticalDrop closes continuously without width snap
    let g_elastic = compute_expansion_geometry(
        NotchExpansionStyle::ElasticStretch, 0.5, true, 420.0, 160.0, 220.0, 620.0, 34.0, 300.0, false,
    );
    let g_drop = compute_expansion_geometry(
        NotchExpansionStyle::VerticalDrop, 0.5, true, 420.0, 160.0, 220.0, 620.0, 34.0, 300.0, false,
    );
    let g_calm = compute_expansion_geometry(
        NotchExpansionStyle::CalmFadeScale, 0.5, true, 420.0, 160.0, 220.0, 620.0, 34.0, 300.0, false,
    );
    assert_ne!(g_elastic.pw, g_drop.pw);
    assert!(g_calm.outer_opacity < 0.99);

    let mut prev_w = 0.0f32;
    for i in 1..=10 {
        let ex = i as f32 / 10.0;
        let base_pw = 220.0 + (620.0 - 220.0) * ex;
        let base_ph = 34.0 + (300.0 - 34.0) * ex;
        let g = compute_expansion_geometry(
            NotchExpansionStyle::VerticalDrop, ex, false, base_pw, base_ph, 220.0, 620.0, 34.0, 300.0, false,
        );
        if prev_w > 0.0 {
            assert!(
                g.pw + 0.01 >= prev_w,
                "VerticalDrop close must be monotonic in width (ex={ex}, prev={prev_w}, cur={})",
                g.pw
            );
        }
        prev_w = g.pw;
    }
}
