use crate::app::{AppState, CarouselPage, NotchLifecycle, UiAction};
use crate::config::{save_config_if_dirty_to, AppConfig, MotionPreset, NotchPowerMode};
use crate::render::ui::compute_direct_page_transition_frames;
use crate::widgets::audio_power::is_wasapi_unsupported_format_hresult;
use crate::widgets::diagnostics::build_system_info_report;
use crate::win32::fullscreen::MonitorRect;
use windows::Win32::Foundation::{HWND, RECT};

fn w12_test_monitors() -> Vec<MonitorRect> {
    vec![
        MonitorRect {
            name: "\\\\.\\DISPLAY1".into(),
            rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            is_primary: true,
        },
        MonitorRect {
            name: "\\\\.\\DISPLAY2".into(),
            rect: RECT {
                left: 1920,
                top: 0,
                right: 3840,
                bottom: 1080,
            },
            is_primary: false,
        },
    ]
}

#[test]
fn wave12_direct_two_page_transition_never_leaks_intermediate_tabs() {
    let mut cfg = AppConfig::default();
    cfg.motion_preset = MotionPreset::FluidIos;
    cfg.notch_power_mode = NotchPowerMode::Normal;
    let mut app = AppState::new(cfg, String::new(), w12_test_monitors(), 1.0);
    let pages = app.enabled_pages();
    assert!(pages.len() >= 9, "expected 9 enabled dock tabs");
    let first = pages[0];
    let last = pages[pages.len() - 1];

    app.expand_page(first);
    assert_eq!(app.active_page, first);
    assert_eq!(app.prev_page, None);

    // Jump 0 -> 8: only first (outgoing) and last (incoming) appear; zero intermediate pages!
    app.execute_action(HWND::default(), UiAction::SelectPage(last));
    assert_eq!(app.active_page, last);
    assert_eq!(app.prev_page, Some(first));
    assert_eq!(app.page_transition_t.value, 0.0);

    for step in 0..8 {
        let frames = compute_direct_page_transition_frames(
            app.active_page,
            app.prev_page,
            app.page_transition_t.value,
            app.page_transition_dir,
            app.page_transition_distance,
        );
        assert!(
            frames.len() <= 2,
            "step {step}: expected at most 2 rendered pages, got {}",
            frames.len()
        );
        for &(p, _, _, is_in) in &frames {
            assert!(
                p == first || p == last,
                "intermediate tab {p:?} leaked during 0 -> 8 jump!"
            );
            assert_eq!(is_in, p == last);
        }
        app.page_transition_t.step(0.016);
    }

    // Jump 8 -> 0: only last (outgoing) and first (incoming) appear!
    app.execute_action(HWND::default(), UiAction::SelectPage(first));
    assert_eq!(app.active_page, first);
    assert_eq!(app.prev_page, Some(last));
    let frames_back = compute_direct_page_transition_frames(
        app.active_page,
        app.prev_page,
        0.45,
        app.page_transition_dir,
        app.page_transition_distance,
    );
    assert_eq!(frames_back.len(), 2);
    assert_eq!(frames_back[0].0, last);
    assert!(!frames_back[0].3);
    assert_eq!(frames_back[1].0, first);
    assert!(frames_back[1].3);

    // Rapid mid-transition retarget (0 -> 4): cleanly retargets without intermediate leak
    let mid = pages[4];
    app.execute_action(HWND::default(), UiAction::SelectPage(mid));
    assert_eq!(app.active_page, mid);
    assert_eq!(app.prev_page, Some(first));
    let frames_rapid = compute_direct_page_transition_frames(
        app.active_page,
        app.prev_page,
        0.35,
        app.page_transition_dir,
        app.page_transition_distance,
    );
    assert_eq!(frames_rapid.len(), 2);
    assert!(frames_rapid.iter().all(|(p, _, _, _)| *p == first || *p == mid));
    // Adjacent vs non-adjacent glide amplitudes
    let adj = compute_direct_page_transition_frames(pages[1], Some(pages[0]), 0.0, 1.0, 1);
    assert!((adj[1].1 - 28.0).abs() < 0.01);
    let jump = compute_direct_page_transition_frames(pages[5], Some(pages[0]), 0.0, 1.0, 5);
    assert!((jump[1].1 - 16.0).abs() < 0.01);
}

#[test]
fn wave12_ultra_battery_saver_and_low_spring_speed_tab_transitions() {
    // 1. UltraBatterySaver snaps immediately with zero prev_page
    let mut cfg = AppConfig::default();
    cfg.notch_power_mode = NotchPowerMode::UltraBatterySaver;
    let mut app = AppState::new(cfg, String::new(), w12_test_monitors(), 1.0);
    app.expand_page(CarouselPage::Music);
    assert_eq!(app.lifecycle, NotchLifecycle::Expanded);
    app.execute_action(HWND::default(), UiAction::SelectPage(CarouselPage::Calendar));
    assert_eq!(app.active_page, CarouselPage::Calendar);
    assert_eq!(app.prev_page, None);
    assert_eq!(app.page_transition_t.value, 1.0);
    assert!(app.page_transition_t.is_settled());

    // 2. spring_speed_scale = 0.5 keeps page_transition_t crisp (~200-260ms) and critically damped
    let mut cfg2 = AppConfig::default();
    cfg2.spring_speed_scale = 0.5;
    cfg2.notch_power_mode = NotchPowerMode::Normal;
    let mut app2 = AppState::new(cfg2, String::new(), w12_test_monitors(), 1.0);
    let crit = 2.0 * app2.page_transition_t.stiffness.sqrt();
    assert!(
        app2.page_transition_t.damping + 0.01 >= crit,
        "page_transition_t must stay critically damped"
    );
    app2.expand_page(CarouselPage::Music);
    app2.execute_action(HWND::default(), UiAction::SelectPage(CarouselPage::Ai));
    let mut settled = false;
    let mut val_at_240ms = 0.0_f32;
    for step in 1..=22 {
        let active = app2.page_transition_t.step(0.016);
        if step == 15 {
            val_at_240ms = app2.page_transition_t.value;
        }
        if !active {
            settled = true;
            break;
        }
    }
    assert!(
        val_at_240ms >= 0.985,
        "tab transition should reach >=98.5% by 240ms even at spring_speed_scale=0.5 (got {val_at_240ms})"
    );
    assert!(
        settled,
        "tab transition should fully settle within ~350ms even at spring_speed_scale=0.5: {:?} (active={:?}, prev={:?})",
        app2.page_transition_t,
        app2.active_page,
        app2.prev_page
    );
}

#[test]
fn wave12_config_save_if_dirty_skips_redundant_disk_writes() {
    let mut cfg = AppConfig::default();
    cfg.notch_scale = 1.12;
    let path = std::env::temp_dir().join(format!(
        "mynotch_wave12_dirty_test_{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);

    // First save writes to disk
    let wrote1 = save_config_if_dirty_to(&cfg, &path).expect("initial save");
    assert!(wrote1, "initial save must write to disk");

    // Second save with identical config must skip redundant disk write
    let wrote2 = save_config_if_dirty_to(&cfg, &path).expect("duplicate save");
    assert!(!wrote2, "identical config must NOT rewrite config.json");

    // Mutating a persisted field writes once, then skips again
    cfg.notch_scale = 1.18;
    let wrote3 = save_config_if_dirty_to(&cfg, &path).expect("modified save");
    assert!(wrote3, "modified config must write to disk");
    let wrote4 = save_config_if_dirty_to(&cfg, &path).expect("second duplicate save");
    assert!(!wrote4, "unmodified config after edit must skip disk write");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn wave12_diagnostics_summary_formats_live_monitors_and_wasapi_hresult() {
    let cfg = AppConfig::default();
    let mons = w12_test_monitors();
    let report = build_system_info_report(&cfg, &mons);
    assert!(
        report.contains("Monitors (2):"),
        "expected Monitors (2) header, got:\n{report}"
    );
    assert!(report.contains("DISPLAY1"));
    assert!(report.contains("DISPLAY2"));
    assert!(report.contains("(Primary) 1920x1080 @ (0, 0)"));
    assert!(report.contains("(Secondary) 1920x1080 @ (1920, 0)"));
    assert!(report.contains("DPI "));

    assert!(is_wasapi_unsupported_format_hresult(0x8889_0008_u32 as i32));
    assert!(!is_wasapi_unsupported_format_hresult(0));
}

#[test]
fn wave12_2_settings_studio_eight_categories_and_unique_search_registry() {
    use crate::win32::settings_window::{
        search_settings_entries, AdvancedDrawerId, SettingSearchEntry, SettingsSection,
        SETTING_SEARCH_INDEX,
    };
    use std::collections::HashSet;

    assert_eq!(
        SettingsSection::ALL.len(),
        8,
        "Settings Studio must have exactly 8 top-level categories"
    );
    let expected_titles = [
        "General",
        "Appearance",
        "Motion & Feel",
        "Media & HUD",
        "Widgets & Calendar",
        "Productivity",
        "AI, Phone & Mascot",
        "Shortcuts & Diagnostics",
    ];
    for (sec, title) in SettingsSection::ALL.iter().zip(expected_titles.iter()) {
        assert_eq!(sec.title(), *title);
        assert!(
            !sec.subtitle().trim().is_empty(),
            "Category {} must have a concise 1-line description",
            sec.title()
        );
    }

    let mut seen_ids = HashSet::new();
    let mut covered_cats = HashSet::new();
    let mut advanced_count = 0usize;
    let index: &[SettingSearchEntry] = SETTING_SEARCH_INDEX;
    for entry in index {
        assert!(
            seen_ids.insert(entry.id),
            "Duplicate SettingSearchEntry id detected: {}",
            entry.id
        );
        assert!(
            SettingsSection::ALL.contains(&entry.category),
            "Entry {} maps to invalid category {:?}",
            entry.id,
            entry.category
        );
        assert!(
            !entry.label.trim().is_empty() && !entry.subtitle.trim().is_empty(),
            "Entry {} must have non-empty label and plain-language subtitle",
            entry.id
        );
        assert!(
            !entry.keywords.is_empty(),
            "Entry {} must have search keywords",
            entry.id
        );
        covered_cats.insert(entry.category);
        if entry.in_advanced_drawer.is_some() {
            advanced_count += 1;
        }
    }
    assert_eq!(
        covered_cats.len(),
        8,
        "Every one of the 8 Settings Studio categories must have search entries"
    );
    assert!(
        advanced_count >= 10,
        "Collapsed Advanced drawers must also be indexed in search (found {advanced_count})"
    );

    // Case-insensitive multi-token search across titles, subtitles, keywords, and advanced drawers
    for q in [
        "ocr",
        "DAMPING",
        "ics",
        "battery",
        "monitor",
        "accent",
        "hotkey",
        "power",
        "dot grid",
        "corner roundness",
    ] {
        let hits = search_settings_entries(q);
        assert!(
            !hits.is_empty(),
            "Expected search query '{q}' to match at least one setting"
        );
    }

    let damping_hits = search_settings_entries("damping");
    assert!(
        damping_hits
            .iter()
            .any(|e| e.in_advanced_drawer == Some(AdvancedDrawerId::PhysicsTuning)),
        "Searching 'damping' must surface the entry inside Advanced Physics Tuning drawer"
    );

    let corner_hits = search_settings_entries("corner roundness");
    assert!(
        corner_hits
            .iter()
            .any(|e| e.in_advanced_drawer == Some(AdvancedDrawerId::DimensionsAndCorners)),
        "Searching 'corner roundness' must surface the entry inside Fine-Tune Dimensions & Corners drawer"
    );

    assert!(
        search_settings_entries("   ").is_empty(),
        "Blank search query must return empty matches"
    );
    assert!(
        search_settings_entries("zzzz_nonexistent_xyz").is_empty(),
        "Unmatched query must return empty matches"
    );
}

#[test]
fn wave12_2_config_serde_backward_compatibility_and_category_reset() {
    use crate::win32::settings_window::SettingsSection;

    let legacy_json = r#"{
        "theme": "ClassicSolidBlack",
        "ai_hotkey": { "modifiers": 3, "vk": 78 },
        "show_prayer_in_idle_pill": true,
        "notch_scale": 1.15,
        "monitor_index": 0,
        "prayer": {
            "city": "Cairo, Egypt",
            "latitude": 30.0444,
            "longitude": 31.2357,
            "offsets_minutes": [0, 0, 0, 0, 0, 0],
            "reminders_enabled": true,
            "chime_enabled": false,
            "pre_reminder_10m_enabled": true,
            "pause_media_at_prayer": false,
            "show_countdown_in_pill": true
        }
    }"#;
    let parsed: AppConfig =
        serde_json::from_str(legacy_json).expect("legacy config.json must still deserialize cleanly");
    assert_eq!(parsed.notch_scale, 1.15);
    assert_eq!(parsed.prayer.city, "Cairo, Egypt");
    assert_eq!(parsed.pages.len(), 9);

    let mut roundtrip = parsed.clone();
    roundtrip.spring_damping_scale = 1.22;
    roundtrip.custom_accent_hex = Some("#3B82F6".to_string());
    let serialized = serde_json::to_string_pretty(&roundtrip).expect("serialize AppConfig");
    let decoded: AppConfig = serde_json::from_str(&serialized).expect("re-deserialize AppConfig");
    assert!((decoded.spring_damping_scale - 1.22).abs() < 0.001);
    assert_eq!(decoded.custom_accent_hex.as_deref(), Some("#3B82F6"));

    // Verify per-category reset scopes cleanly
    let mut cfg = AppConfig::default();
    cfg.spring_damping_scale = 1.30;
    cfg.notch_scale = 1.40;
    SettingsSection::MotionAndFeel.reset_category(&mut cfg);
    assert!((cfg.spring_damping_scale - AppConfig::default().spring_damping_scale).abs() < 0.001);
    assert!(
        (cfg.notch_scale - 1.40).abs() < 0.001,
        "Resetting Motion & Feel must NOT reset Appearance notch_scale"
    );
}

#[test]
fn wave12_3_smart_marquee_resets_stabilizes_and_supports_rtl_and_battery_saver() {
    use crate::render::ui::{compute_marquee_offset, MarqueeTracker};

    let mut trk = MarqueeTracker::default();
    let title = "Atsovy - Medusa (Extended Mix)";

    // While container_moving == true, marquee holds at 0.0 without advancing timer
    let (dx0, act0, rtl0) = trk.update(title, 10, 260.0, 120.0, 1000, true, true);
    assert_eq!((dx0, act0, rtl0), (0.0, false, false));

    // Once container stops moving, holds during 150ms settle window
    let (dx1, act1, _) = trk.update(title, 10, 260.0, 120.0, 1050, false, true);
    assert_eq!((dx1, act1), (0.0, false));
    let (dx2, act2, _) = trk.update(title, 10, 260.0, 120.0, 1180, false, true);
    assert_eq!((dx2, act2), (0.0, false));

    // After >= 150ms settle, starts deterministic 1.4s hold at 0.0 then scrolls smoothly at 28 px/s
    let (dx3, act3, _) = trk.update(title, 10, 260.0, 120.0, 1210, false, true);
    assert_eq!((dx3, act3), (0.0, true));
    let (dx4, act4, _) = trk.update(title, 10, 260.0, 120.0, 3610, false, true);
    assert!(act4 && dx4 < -20.0, "Marquee must scroll after 1.4s initial pause: got {dx4}");

    // Minor <=1.0px avail_w jitter during active scroll must NOT cause modulo jump
    let (dx5, act5, _) = trk.update(title, 10, 260.0, 120.6, 3620, false, true);
    assert!(act5 && (dx5 - dx4).abs() < 2.0, "Subpixel jitter caused jump: {dx4} -> {dx5}");

    // Track/context change resets timer back to initial pause (0.0)
    let (dx_rst, act_rst, _) = trk.update("New Track Title That Overflows Easily", 10, 260.0, 120.0, 4000, false, true);
    assert_eq!((dx_rst, act_rst), (0.0, false));
    let (dx_ctx, act_ctx, _) = trk.update("New Track Title That Overflows Easily", 11, 260.0, 120.0, 5000, false, true);
    assert_eq!((dx_ctx, act_ctx), (0.0, false));

    // Arabic RTL string preserves rtl == true consistently across the cycle without flipping
    let ar = "عمرو دياب - تملي معاك يا حبيبي";
    let (ar_dx0, _, ar_rtl0) = trk.update(ar, 20, 260.0, 120.0, 6000, false, true);
    let (ar_dx1, _, ar_rtl1) = trk.update(ar, 20, 260.0, 120.0, 6200, false, true);
    let (ar_dx2, ar_act2, ar_rtl2) = trk.update(ar, 20, 260.0, 120.0, 8600, false, true);
    assert!(ar_rtl0 && ar_rtl1 && ar_rtl2);
    assert_eq!(ar_dx0, 0.0);
    assert_eq!(ar_dx1, 0.0);
    assert!(ar_act2 && ar_dx2 < -20.0);

    // UltraBatterySaver (`enabled = false`) always stays static at (0.0, false)
    assert_eq!(compute_marquee_offset(260.0, 120.0, 3000, false), (0.0, false));
    let (dx_bs, act_bs, _) = trk.update(ar, 20, 260.0, 120.0, 9000, false, false);
    assert_eq!((dx_bs, act_bs), (0.0, false));
}

#[test]
fn wave12_3_floating_widget_non_overlapping_spawn_and_weather_units() {
    use crate::config::WidgetId;
    use crate::render::ui::{format_weather_card_texts, widgets_page::compute_widget_grid_slots};
    use crate::win32::floating_widget::{
        compute_non_overlapping_float_origin, floating_widget_dimensions,
    };

    let work = (0, 0, 1920, 1040);
    let mut placed: Vec<(i32, i32, i32, i32)> = Vec::new();
    for id in [
        WidgetId::Clock,
        WidgetId::Weather,
        WidgetId::SystemVitals,
        WidgetId::QuickActions,
    ] {
        let (fw, fh) = floating_widget_dimensions(id);
        let w = fw.round() as i32;
        let h = fh.round() as i32;
        let (x, y) = compute_non_overlapping_float_origin(work, &placed, w, h);
        let r = (x, y, x + w, y + h);
        assert!(
            r.0 >= work.0 && r.1 >= work.1 && r.2 <= work.2 && r.3 <= work.3,
            "Floating widget {id:?} out of monitor work bounds: {r:?}"
        );
        for prev in &placed {
            let overlap = r.0 < prev.2 && r.2 > prev.0 && r.1 < prev.3 && r.3 > prev.1;
            assert!(!overlap, "Floating widgets overlapped: {r:?} vs {prev:?}");
        }
        placed.push(r);
    }

    // Bento auto-balance for 3 widgets spans the bottom card cleanly with zero half-row hole
    let (slots3, _) = compute_widget_grid_slots(
        &[WidgetId::Clock, WidgetId::Weather, WidgetId::SystemVitals],
        10.0,
        10.0,
        540.0,
        210.0,
        0.0,
    );
    assert_eq!(slots3.len(), 3);
    assert!(
        (slots3[2].w - 540.0).abs() < 0.5,
        "3-widget Bento final row should span full 540px width, got {}",
        slots3[2].w
    );

    // Weather formatting never produces orphaned "· C" or "· F"
    let (temp_c, unit_c, cond_c) = format_weather_card_texts(20.2, "Partly Cloudy", false);
    assert_eq!(temp_c, "20°");
    assert_eq!(unit_c, "°C");
    assert_eq!(cond_c, "Partly Cloudy");
    assert!(!cond_c.contains("· C") && !cond_c.contains("· F"));

    let (temp_f, unit_f, cond_f) = format_weather_card_texts(20.0, "Clear", true);
    assert_eq!(temp_f, "68°");
    assert_eq!(unit_f, "°F");
    assert_eq!(cond_f, "Clear");
}

#[test]
fn wave12_3_calendar_grid_fits_five_and_six_week_months_with_bottom_padding() {
    use crate::render::ui::compute_calendar_grid_layout;

    // 5-week month: December 2026 (Dec 1 = Tuesday -> 5 rows)
    let card_top = 40.0_f32;
    for card_h in [168.0_f32, 196.0_f32, 232.0_f32] {
        let dec = compute_calendar_grid_layout(card_top, card_h, 2026, 12);
        assert_eq!(dec.rows_needed, 5);
        let dec_last_bot =
            dec.grid_top + (dec.rows_needed as f32 - 0.5) * dec.row_pitch + dec.cell_h * 0.5;
        assert!(
            dec_last_bot <= card_top + card_h - dec.bottom_pad + 0.01,
            "Dec 2026 bottom row ({dec_last_bot:.1}) breached bottom padding inside {card_h}"
        );

        // 6-week month: August 2026 (Aug 1 = Saturday, 31 days -> 6 rows)
        let aug = compute_calendar_grid_layout(card_top, card_h, 2026, 8);
        assert_eq!(aug.rows_needed, 6);
        let aug_last_bot =
            aug.grid_top + (aug.rows_needed as f32 - 0.5) * aug.row_pitch + aug.cell_h * 0.5;
        assert!(
            aug_last_bot <= card_top + card_h - aug.bottom_pad + 0.01,
            "Aug 2026 6-week bottom row ({aug_last_bot:.1}) breached bottom padding inside {card_h}"
        );
    }
}
