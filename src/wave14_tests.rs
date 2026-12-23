use crate::config::{
    export_nens_profile_to, parse_and_validate_nens_profile, AppConfig, HotkeySpec, WidgetId,
    WidgetSlotConfig, WidgetSpan, NENS_PROFILE_SCHEMA_VERSION,
};
use crate::widgets::calendar::{
    CalendarCategory, CalendarColorTag, CalendarEvent, CalendarEventSource, CalendarRecurrence,
};
use crate::widgets::command_palette::{
    eval_math_expression, format_math_result, search_command_palette, PaletteResultKind,
};
use crate::widgets::focus_guard::{
    match_distraction_keyword, should_suppress_focus_notifications, FocusDistractionGuard,
    FOCUS_GUARD_DWELL_MS, FOCUS_GUARD_SNOOZE_MS,
};
use crate::widgets::pdf_merge::{
    build_pdf_from_jpeg_pages, format_wifi_qr_payload, generate_qr_matrix, is_pdf_mergeable_path,
    render_qr_matrix_to_bgra,
};
use crate::widgets::phone_drop::notes::{NoteChecklistItem, NotesDocument};

#[test]
fn wave14_1_command_palette_math_evaluator_and_ranking() {
    let res = eval_math_expression("1450 * 0.15").expect("multiplication should evaluate");
    assert!((res - 217.5).abs() < 1e-6);
    assert_eq!(format_math_result(res), "217.5");

    assert_eq!(eval_math_expression("2 + 3 * 4"), Some(14.0));
    assert_eq!(eval_math_expression("(2 + 3) * 4"), Some(20.0));
    assert_eq!(eval_math_expression("2 ^ 3 + 1"), Some(9.0));
    assert_eq!(eval_math_expression("-5 + 8"), Some(3.0));
    assert_eq!(eval_math_expression("10 % 3"), Some(1.0));
    assert!(eval_math_expression("10 / 0").is_none());
    assert!(eval_math_expression("not_math").is_none());
    assert!(eval_math_expression("").is_none());

    let math_hits = search_command_palette("1450 * 0.15", &[], 8);
    assert!(!math_hits.is_empty());
    assert!(matches!(
        &math_hits[0].kind,
        PaletteResultKind::Math { formatted, .. } if formatted == "217.5"
    ));

    let focus_hits = search_command_palette("focus", &[], 10);
    assert!(!focus_hits.is_empty());
    assert!(focus_hits
        .iter()
        .any(|h| matches!(h.kind, PaletteResultKind::Action(_))));
    assert!(focus_hits
        .iter()
        .any(|h| matches!(h.kind, PaletteResultKind::Setting { .. })));

    let setting_hits = search_command_palette("command palette", &[], 8);
    assert!(setting_hits.iter().any(|h| matches!(
        h.kind,
        PaletteResultKind::Setting {
            id: "sd_cmd_palette_enabled" | "sd_hk_cmd_palette",
            ..
        }
    )));
}

#[test]
fn wave14_1_focus_distraction_guard_matching_dwell_snooze_and_quiet() {
    let keywords = vec![
        "youtube".to_string(),
        "reddit".to_string(),
        "discord".to_string(),
    ];

    assert_eq!(
        match_distraction_keyword("chrome.exe", "YouTube - Google Chrome", &keywords).as_deref(),
        Some("YouTube")
    );
    assert_eq!(
        match_distraction_keyword("Discord.exe", "General", &keywords).as_deref(),
        Some("Discord")
    );
    assert_eq!(
        match_distraction_keyword("Code.exe", "main.rs - Visual Studio Code", &keywords),
        None
    );

    let mut guard = FocusDistractionGuard::new();
    assert_eq!(
        guard.poll_sample(1_000, true, true, "chrome.exe", "YouTube", &keywords),
        None
    );
    assert_eq!(
        guard.poll_sample(2_500, true, true, "chrome.exe", "YouTube", &keywords),
        None
    );
    let nudged = guard.poll_sample(
        1_000 + FOCUS_GUARD_DWELL_MS,
        true,
        true,
        "chrome.exe",
        "YouTube",
        &keywords,
    );
    assert_eq!(nudged.as_deref(), Some("YouTube"));
    assert_eq!(guard.active_nudge(), Some("YouTube"));

    let snooze_at = 5_000;
    guard.snooze_5m(snooze_at);
    assert!(guard.is_snoozed(snooze_at + 10_000));
    assert_eq!(
        guard.poll_sample(
            snooze_at + 10_000,
            true,
            true,
            "chrome.exe",
            "YouTube",
            &keywords
        ),
        None
    );

    let after_snooze = snooze_at + FOCUS_GUARD_SNOOZE_MS + 100;
    assert!(!guard.is_snoozed(after_snooze));
    assert_eq!(
        guard.poll_sample(after_snooze, true, true, "chrome.exe", "YouTube", &keywords),
        None
    );
    assert_eq!(
        guard
            .poll_sample(
                after_snooze + FOCUS_GUARD_DWELL_MS,
                true,
                true,
                "chrome.exe",
                "YouTube",
                &keywords
            )
            .as_deref(),
        Some("YouTube")
    );

    assert!(should_suppress_focus_notifications(true, true));
    assert!(!should_suppress_focus_notifications(false, true));
    assert!(!should_suppress_focus_notifications(true, false));
}

#[test]
fn wave14_1_local_pdf_merger_and_qr_generator() {
    assert!(is_pdf_mergeable_path(std::path::Path::new("photo.PNG")));
    assert!(is_pdf_mergeable_path(std::path::Path::new("scan.jpg")));
    assert!(is_pdf_mergeable_path(std::path::Path::new("doc.pdf")));
    assert!(!is_pdf_mergeable_path(std::path::Path::new("notes.txt")));

    let pdf = build_pdf_from_jpeg_pages(&[
        (640, 480, b"\xFF\xD8\xFF\xD9".to_vec()),
        (800, 600, b"\xFF\xD8\xFF\xD9".to_vec()),
    ])
    .expect("PDF builder should succeed with pages");
    assert!(pdf.starts_with(b"%PDF-1.4"));
    let pdf_str = String::from_utf8_lossy(&pdf);
    assert!(pdf_str.contains("/Type /Page"));
    assert!(pdf_str.contains("/Subtype /Image"));
    assert!(pdf_str.trim_end().ends_with("%%EOF"));

    let mat = generate_qr_matrix("https://nens.local/test").expect("QR matrix should generate");
    assert!(mat.len() >= 21);
    assert_eq!(mat.len(), mat[0].len());
    assert!(mat.iter().flatten().any(|&dark| dark));
    assert!(mat.iter().flatten().any(|&dark| !dark));

    let (w, h, bgra) = render_qr_matrix_to_bgra(&mat, 220);
    assert_eq!(w, h);
    assert!(w >= 100);
    assert_eq!(bgra.len(), (w as usize) * (h as usize) * 4);

    assert_eq!(
        format_wifi_qr_payload("Studio_5G", "pass;123", "WPA"),
        "WIFI:T:WPA;S:Studio_5G;P:pass\\;123;;"
    );
}

#[test]
fn wave14_1_nensprofile_export_import_round_trip_and_secret_stripping() {
    let mut cfg = AppConfig::default();
    cfg.gemini_api_key = "AIza-SECRET-DO-NOT-EXPORT".into();
    cfg.phone_drop.pair_token = "pair-secret-token-999".into();
    cfg.recorder_include_nens = true;
    cfg.command_palette_enabled = false;
    cfg.command_palette_hotkey = HotkeySpec {
        modifiers: 0x0002,
        vk: b'P' as u32,
    };
    cfg.focus_distraction_keywords = vec!["youtube".into(), "twitch".into()];
    cfg.widgets = vec![
        WidgetSlotConfig {
            id: WidgetId::SystemVitals,
            enabled: true,
            detached: false,
            floating_x: Some(120),
            floating_y: Some(40),
            always_on_top: true,
            span: Some(WidgetSpan::Large2x2),
        },
        WidgetSlotConfig {
            id: WidgetId::QuickActions,
            enabled: true,
            detached: false,
            floating_x: None,
            floating_y: None,
            always_on_top: true,
            span: Some(WidgetSpan::Small1x1),
        },
    ];

    let events = vec![CalendarEvent {
        id: "ev-1".into(),
        uid: "ev-uid-1".into(),
        title: "Deep Work Sprint".into(),
        date_ymd: (2026, 12, 22),
        start_min: Some(600),
        end_min: Some(660),
        notes: "No distractions".into(),
        location: "Desk".into(),
        color: CalendarColorTag::Blue,
        reminder_mins: Some(10),
        source: CalendarEventSource::Local,
        recurrence: CalendarRecurrence::None,
        category: CalendarCategory::Work,
    }];
    let snippets = vec!["cargo test -- --skip visual_".to_string()];
    let mut notes = NotesDocument::default();
    notes.quick_note = "Verify Wave 14.1".into();
    notes.items.push(NoteChecklistItem {
        id: "t1".into(),
        text: "Ship clean build".into(),
        checked: false,
        updated_at: 42,
        deleted: false,
    });

    let tmp = std::env::temp_dir().join(format!(
        "nens_wave14_profile_{}.nensprofile",
        std::process::id()
    ));
    let exported = export_nens_profile_to(&cfg, &events, &snippets, Some(&notes), &tmp)
        .expect("export_nens_profile_to should succeed");
    assert_eq!(exported.schema_version, NENS_PROFILE_SCHEMA_VERSION);
    assert!(exported.config.gemini_api_key.is_empty());
    assert!(exported.config.phone_drop.pair_token.is_empty());

    let raw = std::fs::read_to_string(&tmp).expect("read exported .nensprofile");
    let _ = std::fs::remove_file(&tmp);
    assert!(!raw.contains("AIza-SECRET-DO-NOT-EXPORT"));
    assert!(!raw.contains("pair-secret-token-999"));

    let restored = parse_and_validate_nens_profile(&raw, "local-machine-token")
        .expect("parse_and_validate_nens_profile should succeed");
    assert_eq!(restored.config.phone_drop.pair_token, "local-machine-token");
    assert!(restored.config.gemini_api_key.is_empty());
    assert!(restored.config.recorder_include_nens);
    assert!(!restored.config.command_palette_enabled);
    assert_eq!(restored.config.command_palette_hotkey, cfg.command_palette_hotkey);
    assert_eq!(
        restored.config.focus_distraction_keywords,
        vec!["youtube".to_string(), "twitch".to_string()]
    );
    assert_eq!(restored.config.widgets.len(), WidgetId::ALL.len());
    assert_eq!(restored.config.widgets[0].id, WidgetId::SystemVitals);
    assert_eq!(restored.config.widgets[0].span, Some(WidgetSpan::Large2x2));
    assert_eq!(restored.calendar_events.len(), 1);
    assert_eq!(restored.calendar_events[0].title, "Deep Work Sprint");
    assert_eq!(restored.pinned_snippets, snippets);
    assert_eq!(
        restored.notes.as_ref().map(|n| n.quick_note.as_str()),
        Some("Verify Wave 14.1")
    );
}

#[test]
fn wave14_1_recorder_include_nens_and_config_serde_defaults() {
    let mut obj = serde_json::to_value(AppConfig::default()).expect("serialize default config");
    if let Some(map) = obj.as_object_mut() {
        for key in [
            "recorder_include_nens",
            "command_palette_enabled",
            "command_palette_hotkey",
            "focus_mute_notifications",
            "focus_distraction_guard_enabled",
            "focus_distraction_keywords",
        ] {
            map.remove(key);
        }
    }
    let legacy: AppConfig =
        serde_json::from_value(obj).expect("pre-14.1 config JSON should deserialize with defaults");
    assert!(!legacy.recorder_include_nens);
    assert!(legacy.command_palette_enabled);
    assert_eq!(
        legacy.command_palette_hotkey,
        crate::config::default_command_palette_hotkey()
    );
    assert!(legacy.focus_mute_notifications);
    assert!(legacy.focus_distraction_guard_enabled);
    assert!(legacy
        .focus_distraction_keywords
        .iter()
        .any(|k| k == "youtube"));
}

#[test]
fn wave14_2_live_ticker_parsers_and_off_switch() {
    use crate::widgets::live_ticker::{
        is_live_ticker_polling_allowed, parse_coingecko_json, parse_crypto_symbols,
        parse_espn_sports_json, parse_fx_json, parse_fx_pairs, parse_sports_keywords,
        parse_stock_tickers, parse_yahoo_stocks_json,
    };

    // Off switch = off: disabled by default in AppConfig.
    let mut cfg = AppConfig::default();
    assert!(!cfg.widget_slot(WidgetId::LiveTicker).enabled);
    assert!(!is_live_ticker_polling_allowed(&cfg));
    cfg.widget_slot_mut(WidgetId::LiveTicker).enabled = true;
    assert!(is_live_ticker_polling_allowed(&cfg));

    // Watchlist parsers
    assert_eq!(
        parse_fx_pairs("usd/egp, EUR/EGP"),
        vec![("USD".into(), "EGP".into()), ("EUR".into(), "EGP".into())]
    );
    let crypto_syms = parse_crypto_symbols("BTC, ETH");
    assert_eq!(
        crypto_syms,
        vec![
            ("BTC".into(), "bitcoin".into()),
            ("ETH".into(), "ethereum".into())
        ]
    );
    assert_eq!(
        parse_stock_tickers("nvda, aapl"),
        vec!["NVDA".to_string(), "AAPL".to_string()]
    );
    assert_eq!(
        parse_sports_keywords("Real Madrid, Al Ahly"),
        vec!["Real Madrid".to_string(), "Al Ahly".to_string()]
    );

    // FX JSON
    let fx_body = r#"{"rates":{"EGP":49.35,"EUR":0.92}}"#;
    let fx = parse_fx_json("USD", &["EGP".into()], fx_body);
    assert_eq!(fx.len(), 1);
    assert_eq!(fx[0].symbol, "USD/EGP");
    assert_eq!(fx[0].primary, "49.35");

    // CoinGecko JSON
    let cg_body =
        r#"{"bitcoin":{"usd":84500.0,"usd_24h_change":2.45},"ethereum":{"usd":2150.25,"usd_24h_change":-1.1}}"#;
    let cg = parse_coingecko_json(&crypto_syms, cg_body);
    assert_eq!(cg.len(), 2);
    assert_eq!(cg[0].symbol, "BTC");
    assert_eq!(cg[0].primary, "$84500");
    assert_eq!(cg[0].secondary, "+2.5%");

    // Yahoo Finance chart JSON
    let yh_body = r#"{"chart":{"result":[{"meta":{"regularMarketPrice":142.50,"chartPreviousClose":140.00}}]}}"#;
    let st = parse_yahoo_stocks_json("nvda", yh_body).expect("stock should parse");
    assert_eq!(st.symbol, "NVDA");
    assert_eq!(st.primary, "$142.50");
    assert!(st.change_pct.unwrap() > 1.7);

    // ESPN scoreboard JSON
    let espn_body = r#"{
        "leagues":[{"abbreviation":"UCL"}],
        "events":[{
            "name":"Real Madrid at Liverpool",
            "shortName":"LIV vs RMA",
            "status":{"type":{"state":"in","shortDetail":"74'"}},
            "competitions":[{"competitors":[
                {"homeAway":"home","score":"2","team":{"abbreviation":"LIV","displayName":"Liverpool"}},
                {"homeAway":"away","score":"1","team":{"abbreviation":"RMA","displayName":"Real Madrid"}}
            ]}]
        }]
    }"#;
    let sp = parse_espn_sports_json(&["Real Madrid".into()], espn_body);
    assert_eq!(sp.len(), 1);
    assert_eq!(sp[0].symbol, "LIV vs RMA");
    assert_eq!(sp[0].primary, "2-1");
    assert_eq!(sp[0].secondary, "74'");
    assert!(sp[0].is_live);
}

#[test]
fn wave14_2_battery_hysteresis_and_bt_low_battery_cooldown() {
    use crate::app::{AppState, HudKind};
    use crate::widgets::audio_power::{BatteryPowerDetails, BatteryState};
    use crate::widgets::hud_monitors::{BtDeviceBattery, BtLowBatteryTracker};
    use crate::win32::fullscreen::MonitorRect;
    use windows::Win32::Foundation::RECT;

    let mut app = AppState::new(
        AppConfig::default(),
        String::new(),
        vec![MonitorRect {
            name: r"\\.\DISPLAY1".into(),
            rect: RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
            is_primary: true,
        }],
        1.0,
    );
    app.battery_80_alerted = false;
    app.battery_20_alerted = false;

    let details_chg = BatteryPowerDetails {
        power_watts: Some(45.2),
        is_charging_rate: true,
        remaining_secs: Some(3600),
    };
    let details_dischg = BatteryPowerDetails {
        power_watts: Some(18.4),
        is_charging_rate: false,
        remaining_secs: Some(4200),
    };

    // 80% fires once, stays suppressed at 78%, resets at 74%, fires again at 81%
    assert!(app.evaluate_battery_health_alerts_with_details(
        BatteryState { percent: 80, on_ac: true, charging: true, has_battery: true },
        details_chg
    ));
    assert_eq!(
        app.battery_health_msg,
        "Battery at 80% — Unplug to preserve health"
    );
    assert!(!app.evaluate_battery_health_alerts_with_details(
        BatteryState { percent: 78, on_ac: true, charging: true, has_battery: true },
        details_chg
    ));
    assert!(!app.evaluate_battery_health_alerts_with_details(
        BatteryState { percent: 74, on_ac: true, charging: true, has_battery: true },
        details_chg
    ));
    assert!(!app.battery_80_alerted);
    assert!(app.evaluate_battery_health_alerts_with_details(
        BatteryState { percent: 81, on_ac: true, charging: true, has_battery: true },
        details_chg
    ));

    // 20% warning includes live Watts & remaining time, resets above 25%
    assert!(app.evaluate_battery_health_alerts_with_details(
        BatteryState { percent: 19, on_ac: false, charging: false, has_battery: true },
        details_dischg
    ));
    assert_eq!(app.hud_kind, Some(HudKind::BatteryHealth));
    assert!(app.battery_health_msg.contains("18.4W") || app.battery_health_msg.contains("-18.4W"));
    assert!(app.battery_health_msg.contains("1h 10m"));
    assert!(!app.evaluate_battery_health_alerts_with_details(
        BatteryState { percent: 15, on_ac: false, charging: false, has_battery: true },
        details_dischg
    ));
    assert!(!app.evaluate_battery_health_alerts_with_details(
        BatteryState { percent: 26, on_ac: false, charging: false, has_battery: true },
        details_dischg
    ));
    assert!(!app.battery_20_alerted);

    // Bluetooth <15% tracker: disabled -> None; <15% triggers once, cooldown suppresses, >=20% resets
    let mut bt = BtLowBatteryTracker::with_cooldown_ms(10_000);
    let low = vec![BtDeviceBattery {
        name: "MX Master 3S".into(),
        percent: 12,
    }];
    assert_eq!(bt.evaluate(&low, false, 1_000), None);
    assert_eq!(bt.evaluate(&low, true, 1_000), Some(("MX Master 3S".into(), 12)));
    assert_eq!(bt.evaluate(&low, true, 5_000), None);
    assert_eq!(
        bt.evaluate(&low, true, 12_000),
        Some(("MX Master 3S".into(), 12))
    );
    let recharged = vec![BtDeviceBattery {
        name: "MX Master 3S".into(),
        percent: 25,
    }];
    assert_eq!(bt.evaluate(&recharged, true, 13_000), None);
    assert_eq!(bt.evaluate(&low, true, 14_000), Some(("MX Master 3S".into(), 12)));
}

#[test]
fn wave14_2_calendar_recurrence_and_category_defaults() {
    use crate::widgets::calendar::{
        event_occurs_on_ymd, CalendarCategory, CalendarRecurrence,
    };

    // Legacy JSON without recurrence/category deserializes cleanly with defaults
    let legacy_json = r#"{
        "id": "loc_legacy",
        "uid": "u1",
        "title": "Standup",
        "date_ymd": [2026, 4, 6],
        "start_min": 540
    }"#;
    let mut ev: CalendarEvent =
        serde_json::from_str(legacy_json).expect("legacy event should deserialize");
    assert_eq!(ev.recurrence, CalendarRecurrence::None);
    assert_eq!(ev.category, CalendarCategory::Personal);
    assert!(event_occurs_on_ymd(&ev, (2026, 4, 6)));
    assert!(!event_occurs_on_ymd(&ev, (2026, 4, 7)));

    // Daily recurrence
    ev.recurrence = CalendarRecurrence::Daily;
    assert!(!event_occurs_on_ymd(&ev, (2026, 4, 5)));
    assert!(event_occurs_on_ymd(&ev, (2026, 4, 7)));
    assert!(event_occurs_on_ymd(&ev, (2026, 5, 1)));

    // Weekly recurrence
    ev.recurrence = CalendarRecurrence::Weekly;
    assert!(event_occurs_on_ymd(&ev, (2026, 4, 13)));
    assert!(!event_occurs_on_ymd(&ev, (2026, 4, 14)));
    assert!(event_occurs_on_ymd(&ev, (2026, 4, 20)));

    // Monthly recurrence (including end-of-month clamping e.g. Jan 31 -> Feb 28)
    ev.date_ymd = (2026, 1, 31);
    ev.recurrence = CalendarRecurrence::Monthly;
    assert!(event_occurs_on_ymd(&ev, (2026, 2, 28)));
    assert!(event_occurs_on_ymd(&ev, (2026, 3, 31)));
    assert!(!event_occurs_on_ymd(&ev, (2026, 3, 30)));
}

#[test]
fn wave14_2_weather_extended_and_protected_processes() {
    use crate::widgets::hud_monitors::{
        is_protected_process, parse_open_meteo_weather_json, safe_terminate_process,
    };

    let wx_json = r#"{
        "current": {
            "temperature_2m": 24.6,
            "weather_code": 2,
            "is_day": 1,
            "relative_humidity_2m": 48,
            "wind_speed_10m": 14.3
        },
        "hourly": {
            "time": ["2026-04-06T13:00","2026-04-06T14:00","2026-04-06T15:00","2026-04-06T16:00","2026-04-06T17:00","2026-04-06T18:00","2026-04-06T19:00"],
            "temperature_2m": [25.0, 26.0, 26.5, 25.0, 23.0, 21.0, 20.0],
            "weather_code": [1, 2, 2, 3, 61, 0, 0],
            "precipitation_probability": [0, 10, 15, 30, 75, 20, 5]
        }
    }"#;
    let snap = parse_open_meteo_weather_json(wx_json).expect("Open-Meteo JSON should parse");
    assert!((snap.temp_c - 24.6).abs() < 0.05);
    assert_eq!(snap.humidity_pct, Some(48));
    assert!((snap.wind_kmh.unwrap() - 14.3).abs() < 0.05);
    assert_eq!(snap.hourly.len(), 6);
    assert_eq!(snap.hourly[4].precip_prob, Some(75));

    // Protected Windows / Nens guard
    for critical in [
        "Nens.exe",
        "nens.exe",
        r"C:\Program Files\Nens\Nens.exe",
        "System",
        "Idle",
        "csrss.exe",
        "wininit.exe",
        "winlogon.exe",
        "lsass.exe",
        "services.exe",
        "smss.exe",
        "svchost.exe",
        "dwm.exe",
        "explorer.exe",
    ] {
        assert!(
            is_protected_process(critical),
            "{critical} must be protected"
        );
        assert!(safe_terminate_process(999999, critical).is_err());
    }
    assert!(!is_protected_process("notepad.exe"));
    assert!(!is_protected_process("cargo.exe"));
}

#[test]
fn wave14_2_hijri_date_and_prayer_pre_countdown() {
    use crate::widgets::prayer::{gregorian_to_hijri, prayer_pre_countdown_text, PrayerKind};

    let hijri = gregorian_to_hijri(2026, 4, 6);
    assert!(hijri.year >= 1447);
    assert!((1..=12).contains(&hijri.month));
    assert!((1..=30).contains(&hijri.day));
    let full = hijri.format_full();
    let full_ar = hijri.format_full_ar();
    assert!(full.ends_with("AH"));
    assert!(full_ar.contains("هـ"));

    // 15-minute window (1..=900s) only for Fard prayers when enabled
    assert_eq!(
        prayer_pre_countdown_text(PrayerKind::Maghrib, 720, true),
        Some("Maghrib in 12m".to_string())
    );
    assert_eq!(
        prayer_pre_countdown_text(PrayerKind::Maghrib, 900, true),
        Some("Maghrib in 15m".to_string())
    );
    assert_eq!(prayer_pre_countdown_text(PrayerKind::Maghrib, 901, true), None);
    assert_eq!(prayer_pre_countdown_text(PrayerKind::Maghrib, 0, true), None);
    assert_eq!(prayer_pre_countdown_text(PrayerKind::Sunrise, 300, true), None);
    assert_eq!(prayer_pre_countdown_text(PrayerKind::Fajr, 300, false), None);
}

#[test]
fn wave14_2_smart_marquee_hover_pause_and_karaoke_progress() {
    use crate::render::ui::{compute_marquee_offset_with_speed, MarqueeTracker};
    use crate::widgets::lyrics::{compute_lyric_line_progress, LrcLine};

    // Speed clamping (16.0..=64.0)
    let (_, a_slow) = compute_marquee_offset_with_speed(280.0, 140.0, 2000, 16.0, true);
    let (_, a_fast) = compute_marquee_offset_with_speed(280.0, 140.0, 2000, 64.0, true);
    assert!(a_slow && a_fast);
    let (dx_min, _) = compute_marquee_offset_with_speed(280.0, 140.0, 2500, 2.0, true);
    let (dx_clamped, _) = compute_marquee_offset_with_speed(280.0, 140.0, 2500, 16.0, true);
    assert!((dx_min - dx_clamped).abs() < 1e-4);

    // Hover-pause freezes offset and resumes smoothly without jump
    let mut tracker = MarqueeTracker::default();
    let _ = tracker.update_with_speed("Very Long Song Title — Artist", 1, 300.0, 140.0, 1000, false, true, 40.0, false);
    let _ = tracker.update_with_speed("Very Long Song Title — Artist", 1, 300.0, 140.0, 1200, false, true, 40.0, false);
    // Advance past 1.4s initial hold
    let mut t = 1200;
    for _ in 0..20 {
        t += 100;
        let _ = tracker.update_with_speed("Very Long Song Title — Artist", 1, 300.0, 140.0, t, false, true, 40.0, false);
    }
    let (dx_before_hover, _, _) =
        tracker.update_with_speed("Very Long Song Title — Artist", 1, 300.0, 140.0, t + 100, false, true, 40.0, false);
    assert!(dx_before_hover.abs() > 1.0);

    // Hovering freezes offset across time steps
    let (dx_hover_1, _, _) =
        tracker.update_with_speed("Very Long Song Title — Artist", 1, 300.0, 140.0, t + 200, false, true, 40.0, true);
    let (dx_hover_2, _, _) =
        tracker.update_with_speed("Very Long Song Title — Artist", 1, 300.0, 140.0, t + 800, false, true, 40.0, true);
    assert!((dx_hover_1 - dx_before_hover).abs() < 1e-3);
    assert!((dx_hover_2 - dx_before_hover).abs() < 1e-3);
    assert!(!tracker.is_pending_or_active());

    // Karaoke progress interpolation + fallback 3200ms on final line
    let lines = vec![
        LrcLine { time_ms: 1000, text: "Line one".into() },
        LrcLine { time_ms: 5000, text: "Line two".into() },
    ];
    assert!((compute_lyric_line_progress(&lines, 0, 1000) - 0.0).abs() < 1e-4);
    assert!((compute_lyric_line_progress(&lines, 0, 3000) - 0.5).abs() < 1e-4);
    assert!((compute_lyric_line_progress(&lines, 0, 6000) - 1.0).abs() < 1e-4);
    assert!((compute_lyric_line_progress(&lines, 1, 6600) - 0.5).abs() < 1e-4);

    // Wave 14.2 config serde backward compatibility
    let mut obj = serde_json::to_value(AppConfig::default()).expect("serialize default config");
    if let Some(map) = obj.as_object_mut() {
        for key in [
            "live_ticker_mode",
            "live_ticker_fx_pairs",
            "battery_80_alert_enabled",
            "battery_low_20_alert_enabled",
            "bt_low_battery_alert_enabled",
            "prayer_pre_countdown_enabled",
            "phone_drop_instant_clipboard_sync",
            "marquee_speed_px_s",
        ] {
            map.remove(key);
        }
    }
    let legacy_cfg: AppConfig =
        serde_json::from_value(obj).expect("pre-14.2 config JSON should deserialize with defaults");
    assert!(legacy_cfg.battery_80_alert_enabled);
    assert!(legacy_cfg.battery_low_20_alert_enabled);
    assert!(legacy_cfg.bt_low_battery_alert_enabled);
    assert!(legacy_cfg.prayer_pre_countdown_enabled);
    assert!(legacy_cfg.phone_drop_instant_clipboard_sync);
    assert!((legacy_cfg.marquee_speed_px_s - 28.0).abs() < 1e-4);
    assert_eq!(legacy_cfg.live_ticker_fx_pairs, "USD/EGP, EUR/EGP");
}

#[test]
fn wave14_3_serde_defaults_roundtrip_and_silhouettes() {
    use crate::config::{
        AlbumArtStyle, DockBarStyle, FontPreset, NotchExpansionStyle, NotchShapeMode,
        VisualizerStyle,
    };
    use crate::render::ui::compute_dual_pill_rects;

    let mut cfg = AppConfig::default();
    assert_eq!(cfg.shape_mode, NotchShapeMode::MacBookNotch);
    assert_eq!(cfg.visualizer_style, VisualizerStyle::ClassicBars);
    assert_eq!(cfg.album_art_style, AlbumArtStyle::Squircle);
    assert_eq!(cfg.font_preset, FontPreset::GeometricModern);
    assert_eq!(cfg.notch_expansion_style, NotchExpansionStyle::ElasticStretch);
    assert_eq!(cfg.dock_bar_style, DockBarStyle::IconsOnly);
    assert!(!cfg.clock_analog_face);
    assert!(cfg.weather_ambient_motion);

    // Round-trip every new variant
    for shape in NotchShapeMode::ALL {
        cfg.shape_mode = shape;
        let json = serde_json::to_string(&cfg).expect("serialize shape_mode");
        let back: AppConfig = serde_json::from_str(&json).expect("deserialize shape_mode");
        assert_eq!(back.shape_mode, shape);
    }
    cfg.visualizer_style = VisualizerStyle::LiquidWave;
    cfg.album_art_style = AlbumArtStyle::SpinningVinyl;
    cfg.font_preset = FontPreset::TechMono;
    cfg.notch_expansion_style = NotchExpansionStyle::CalmFadeScale;
    cfg.dock_bar_style = DockBarStyle::IconsWithActiveLabel;
    cfg.clock_analog_face = true;
    cfg.weather_ambient_motion = false;
    let json = serde_json::to_string(&cfg).expect("serialize 14.3 fields");
    let back: AppConfig = serde_json::from_str(&json).expect("deserialize 14.3 fields");
    assert_eq!(back.visualizer_style, VisualizerStyle::LiquidWave);
    assert_eq!(back.album_art_style, AlbumArtStyle::SpinningVinyl);
    assert_eq!(back.font_preset, FontPreset::TechMono);
    assert_eq!(back.notch_expansion_style, NotchExpansionStyle::CalmFadeScale);
    assert_eq!(back.dock_bar_style, DockBarStyle::IconsWithActiveLabel);
    assert!(back.clock_analog_face);
    assert!(!back.weather_ambient_motion);

    // Pre-14.3 legacy JSON missing all 14.3 keys loads cleanly with defaults
    let mut obj = serde_json::to_value(AppConfig::default()).expect("serialize default");
    if let Some(map) = obj.as_object_mut() {
        for key in [
            "visualizer_style",
            "album_art_style",
            "font_preset",
            "notch_expansion_style",
            "dock_bar_style",
            "clock_analog_face",
            "weather_ambient_motion",
        ] {
            map.remove(key);
        }
    }
    let legacy: AppConfig = serde_json::from_value(obj).expect("pre-14.3 config loads");
    assert_eq!(legacy.visualizer_style, VisualizerStyle::ClassicBars);
    assert_eq!(legacy.album_art_style, AlbumArtStyle::Squircle);
    assert_eq!(legacy.font_preset, FontPreset::GeometricModern);
    assert_eq!(legacy.notch_expansion_style, NotchExpansionStyle::ElasticStretch);
    assert_eq!(legacy.dock_bar_style, DockBarStyle::IconsOnly);
    assert!(!legacy.clock_analog_face);
    assert!(legacy.weather_ambient_motion);

    // Silhouette helpers & dual-pill gap invariance
    assert!(!NotchShapeMode::MacBookNotch.is_floating());
    assert!(!NotchShapeMode::FlushTopBar.is_floating());
    assert!(NotchShapeMode::MinimalSlimCapsule.is_floating());
    assert!(NotchShapeMode::PermanentSplitDualPill.is_floating());
    let (lx, lw, rx, rw) = compute_dual_pill_rects(500.0, 320.0, 10.0);
    assert!((rx - (lx + lw) - 10.0).abs() < 1e-3);
    assert!(lw > rw && rw >= 58.0);
}

#[test]
fn wave14_3_weather_motion_gating_notif_accent_and_ring_sweep() {
    use crate::config::NotchPowerMode;
    use crate::render::ui::{
        is_weather_ambient_motion_active, progress_ring_sweep_deg,
        resolve_notification_app_accent_rgb,
    };

    // Weather ambient motion power gating
    assert!(is_weather_ambient_motion_active(true, NotchPowerMode::Normal));
    assert!(!is_weather_ambient_motion_active(true, NotchPowerMode::Light));
    assert!(!is_weather_ambient_motion_active(
        true,
        NotchPowerMode::UltraBatterySaver
    ));
    assert!(!is_weather_ambient_motion_active(
        false,
        NotchPowerMode::Normal
    ));

    // Notification app accent strip color mapping
    let fallback = (59, 130, 246);
    assert_eq!(
        resolve_notification_app_accent_rgb("WhatsApp Desktop", fallback),
        (37, 211, 102)
    );
    assert_eq!(
        resolve_notification_app_accent_rgb("Telegram", fallback),
        (56, 189, 248)
    );
    assert_eq!(
        resolve_notification_app_accent_rgb("YouTube", fallback),
        (239, 68, 68)
    );
    assert_eq!(
        resolve_notification_app_accent_rgb("Discord", fallback),
        (129, 140, 248)
    );
    assert_eq!(
        resolve_notification_app_accent_rgb("Gmail", fallback),
        (251, 113, 133)
    );
    assert_eq!(
        resolve_notification_app_accent_rgb("Slack", fallback),
        (217, 70, 239)
    );
    assert_eq!(
        resolve_notification_app_accent_rgb("Some Unknown App", fallback),
        fallback
    );

    // Circular progress ring sweep clamping (0.0..=360.0)
    assert!((progress_ring_sweep_deg(-0.25) - 0.0).abs() < 1e-4);
    assert!((progress_ring_sweep_deg(0.0) - 0.0).abs() < 1e-4);
    assert!((progress_ring_sweep_deg(0.5) - 180.0).abs() < 1e-4);
    assert!((progress_ring_sweep_deg(1.0) - 360.0).abs() < 1e-4);
    assert!((progress_ring_sweep_deg(1.75) - 360.0).abs() < 1e-4);
}

#[test]
fn wave14_4_auto_fade_scrollbar_visibility_and_900ms_fade_timing() {
    use crate::render::ui::{
        compute_auto_fade_scrollbar_alpha, SCROLLBAR_AUTO_FADE_HOLD_MS, SCROLLBAR_AUTO_FADE_OUT_MS,
    };

    assert_eq!(SCROLLBAR_AUTO_FADE_HOLD_MS, 900);
    // Never scrolled / idle -> invisible
    assert_eq!(compute_auto_fade_scrollbar_alpha(5_000, 0, false, false), 0.0);
    // Hovered or dragged -> always full visibility even with last_active_ms = 0
    assert_eq!(compute_auto_fade_scrollbar_alpha(5_000, 0, true, false), 1.0);
    assert_eq!(compute_auto_fade_scrollbar_alpha(5_000, 0, false, true), 1.0);
    // Within 900ms hold -> stays at 1.0
    assert_eq!(compute_auto_fade_scrollbar_alpha(1_000, 1_000, false, false), 1.0);
    assert_eq!(compute_auto_fade_scrollbar_alpha(1_900, 1_000, false, false), 1.0);
    // Mid fade-out window -> strictly inside (0.0, 1.0)
    let mid = compute_auto_fade_scrollbar_alpha(
        1_000 + SCROLLBAR_AUTO_FADE_HOLD_MS + SCROLLBAR_AUTO_FADE_OUT_MS / 2,
        1_000,
        false,
        false,
    );
    assert!(mid > 0.1 && mid < 0.9, "expected mid-fade alpha ~0.5, got {mid}");
    // Past hold + fade_out -> 0.0
    assert_eq!(
        compute_auto_fade_scrollbar_alpha(
            1_000 + SCROLLBAR_AUTO_FADE_HOLD_MS + SCROLLBAR_AUTO_FADE_OUT_MS + 10,
            1_000,
            false,
            false
        ),
        0.0
    );
}

#[test]
fn wave14_4_monochrome_ink_and_pure_stealth_contrast_floors() {
    use crate::config::ThemeKind;
    use crate::render::ui::theme_contrast_spec;

    for theme in ThemeKind::ALL {
        let spec = theme_contrast_spec(theme);
        assert!(spec.primary_text_alpha >= 0.94, "{theme:?} primary contrast too low");
        assert!(spec.secondary_text_alpha >= 0.72, "{theme:?} secondary contrast too low");
        assert!(spec.muted_text_alpha >= 0.56, "{theme:?} muted contrast too low");
        assert!(spec.disabled_text_alpha >= 0.38, "{theme:?} disabled contrast too low");
        assert!(
            spec.card_rgb[0] >= 18 && spec.card_rgb[1] >= 18 && spec.card_rgb[2] >= 20,
            "{theme:?} card surface too close to #000000"
        );
    }

    let ink = theme_contrast_spec(ThemeKind::MonochromeInk);
    let stealth = theme_contrast_spec(ThemeKind::PureStealth);
    assert!(ink.card_border_alpha > stealth.card_border_alpha);
    assert!(ink.active_pill_border_alpha >= 0.55);
}

#[test]
fn wave14_4_bidi_rtl_detection_arabic_english_and_mixed() {
    use crate::render::ui::{detect_bidi_reading_direction, BidiDirection};

    assert_eq!(detect_bidi_reading_direction("مرحبا بك في نينس"), BidiDirection::Rtl);
    assert_eq!(detect_bidi_reading_direction("Build passed 100%"), BidiDirection::Ltr);
    // Mixed Arabic-leading
    assert_eq!(detect_bidi_reading_direction("مرحبا Hello 123"), BidiDirection::Rtl);
    // Mixed English-leading
    assert_eq!(
        detect_bidi_reading_direction("Meeting مع أحمد 10:30"),
        BidiDirection::Ltr
    );
    // Leading digits/punctuation before Arabic still resolves RTL
    assert_eq!(detect_bidi_reading_direction("123 - إشعار مهم"), BidiDirection::Rtl);
    // Pure digits/symbols resolve LTR
    assert_eq!(detect_bidi_reading_direction("2026-12-23 · 10:45"), BidiDirection::Ltr);
}

#[test]
fn wave14_4_onboarding_step_transitions_and_existing_config_compat() {
    use crate::app::{advance_onboarding_step, retreat_onboarding_step};
    use crate::config::AppConfig;

    assert_eq!(advance_onboarding_step(0), (1, false));
    assert_eq!(advance_onboarding_step(1), (2, false));
    assert_eq!(advance_onboarding_step(2), (2, true));

    assert_eq!(retreat_onboarding_step(2), 1);
    assert_eq!(retreat_onboarding_step(1), 0);
    assert_eq!(retreat_onboarding_step(0), 0);

    // Existing config.json without onboarding_completed keeps existing users undisturbed (true)
    let mut legacy_val = serde_json::to_value(AppConfig::default()).expect("serialize default");
    legacy_val.as_object_mut().unwrap().remove("onboarding_completed");
    let parsed: AppConfig = serde_json::from_value(legacy_val).expect("valid legacy config");
    assert!(parsed.onboarding_completed);
}

#[test]
fn wave14_4_unified_header_baseline_across_all_nine_dock_pages() {
    use crate::app::CarouselPage;
    use crate::render::ui::{
        tab_header_metrics, TAB_HEADER_ACTION_H_DIP, TAB_HEADER_ACTION_TOP_OFFSET_DIP,
        TAB_HEADER_HEIGHT_DIP, TAB_HEADER_TITLE_Y_OFFSET_DIP,
    };

    let all_pages = [
        CarouselPage::Music,
        CarouselPage::Shelf,
        CarouselPage::Ai,
        CarouselPage::Prayer,
        CarouselPage::Focus,
        CarouselPage::Record,
        CarouselPage::Mirror,
        CarouselPage::Widgets,
        CarouselPage::Calendar,
    ];
    let baseline = tab_header_metrics(CarouselPage::Music);
    assert_eq!(baseline.height_dip, TAB_HEADER_HEIGHT_DIP);
    assert_eq!(baseline.title_y_offset_dip, TAB_HEADER_TITLE_Y_OFFSET_DIP);
    assert_eq!(baseline.action_top_offset_dip, TAB_HEADER_ACTION_TOP_OFFSET_DIP);
    assert_eq!(baseline.action_h_dip, TAB_HEADER_ACTION_H_DIP);

    for page in all_pages {
        assert_eq!(
            tab_header_metrics(page),
            baseline,
            "header metrics drifted for {page:?}"
        );
    }
}
