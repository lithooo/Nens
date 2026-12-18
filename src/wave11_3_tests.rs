//! Wave 11.3 unit tests — Calendar CRUD persistence, RFC 5545 `.ics` parsing & RRULE
//! expansion, Live Calendar upcoming pill countdown & Media priority gating, `PageId::Calendar`,
//! `AppConfig` backward-compat defaults, and `"Off Switch = Off"` sync gating.

use std::path::PathBuf;

use windows::Win32::Foundation::{HWND, RECT};

use crate::app::{AppState, CarouselPage, FocusedField, PillContentKey, UiAction};
use crate::config::{AppConfig, CalendarSubscription, ConfigSectionId, PageConfig, PageId};
use crate::widgets::calendar::{
    add_days_ymd, days_in_month, find_active_or_upcoming_event, format_event_time_range,
    is_calendar_feature_active, parse_hhmm, parse_ics_events, parse_ymd, weekday_of_ymd,
    CalendarColorTag, CalendarStore,
};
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

fn test_temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("MyNotch_UnitTests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn calendar_local_crud_and_persistence_roundtrip() {
    let dir = test_temp_dir("wave11_3_crud");
    let path = dir.join("calendar.json");

    let mut store = CalendarStore::default();
    let created = store.add_local_event(
        "Design Review".to_string(),
        (2026, 12, 20),
        Some(10 * 60 + 30),
        Some(11 * 60 + 15),
        "Bring dark OLED screenshots".to_string(),
        CalendarColorTag::Purple,
        Some(15),
    );
    assert!(created.is_local());
    assert_eq!(created.title, "Design Review");
    assert_eq!(created.start_min, Some(630));
    assert_eq!(created.end_min, Some(675));

    store.save_to(&path).expect("save_to should succeed");
    let mut loaded = CalendarStore::load_from(&path);
    assert_eq!(loaded.events.len(), 1);
    assert_eq!(loaded.events[0].title, "Design Review");
    assert_eq!(loaded.events[0].color, CalendarColorTag::Purple);

    let updated = loaded.update_local_event(
        &created.id,
        "Final Design Review".to_string(),
        (2026, 12, 21),
        Some(14 * 60),
        Some(15 * 60),
        "Updated notes".to_string(),
        CalendarColorTag::Emerald,
        Some(30),
    );
    assert!(updated);
    assert_eq!(loaded.events[0].title, "Final Design Review");
    assert_eq!(loaded.events[0].date_ymd, (2026, 12, 21));

    assert!(loaded.delete_local_event(&created.id));
    assert!(loaded.events.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn calendar_ics_rfc5545_unfolding_tz_all_day_and_rrule_expansion() {
    let raw_ics = concat!(
        "BEGIN:VCALENDAR\r\n",
        "VERSION:2.0\r\n",
        "BEGIN:VTIMEZONE\r\n",
        "TZID:America/New_York\r\n",
        "BEGIN:STANDARD\r\n",
        "TZOFFSETFROM:-0400\r\n",
        "TZOFFSETTO:-0500\r\n",
        "END:STANDARD\r\n",
        "END:VTIMEZONE\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:standup-1@example.com\r\n",
        "SUMMARY:Daily Team\\n\r\n",
        "  Standup\\, Q4\r\n",
        "LOCATION:Room 4B\r\n",
        "DTSTART:20261218T080000Z\r\n",
        "DTEND:20261218T083000Z\r\n",
        "RRULE:FREQ=DAILY;COUNT=4\r\n",
        "END:VEVENT\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:weekly-sync@example.com\r\n",
        "SUMMARY:Weekly Review\r\n",
        "DTSTART;TZID=America/New_York:20261218T090000\r\n",
        "DURATION:PT45M\r\n",
        "RRULE:FREQ=WEEKLY;BYDAY=FR,SU;UNTIL=20261231T235959Z\r\n",
        "END:VEVENT\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:holiday@example.com\r\n",
        "SUMMARY:Company Holiday\r\n",
        "DTSTART;VALUE=DATE:20261225\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n"
    );

    // Local offset = UTC+2 (+120 mins): 08:00Z -> 10:00 local; 09:00 NY (-05:00) -> 16:00 local
    let events = parse_ics_events(
        raw_ics,
        "Work",
        CalendarColorTag::Blue,
        (2026, 12, 18),
        14,
        120,
    );

    let standups: Vec<_> = events
        .iter()
        .filter(|e| e.uid == "standup-1@example.com")
        .collect();
    assert_eq!(standups.len(), 4);
    assert!(standups[0].title.contains("Daily Team"));
    assert!(standups[0].title.contains("Standup, Q4"));
    assert_eq!(standups[0].location, "Room 4B");
    assert_eq!(standups[0].date_ymd, (2026, 12, 18));
    assert_eq!(standups[0].start_min, Some(10 * 60));
    assert_eq!(standups[0].end_min, Some(10 * 60 + 30));
    assert_eq!(standups[3].date_ymd, (2026, 12, 21));

    let reviews: Vec<_> = events
        .iter()
        .filter(|e| e.uid == "weekly-sync@example.com")
        .collect();
    assert!(
        reviews.len() >= 4,
        "Expected >= 4 FR/SU occurrences in 14d window, got {}",
        reviews.len()
    );
    assert_eq!(reviews[0].start_min, Some(16 * 60));
    assert_eq!(reviews[0].end_min, Some(16 * 60 + 45));

    let holiday = events
        .iter()
        .find(|e| e.uid == "holiday@example.com")
        .expect("all-day holiday should be parsed");
    assert_eq!(holiday.date_ymd, (2026, 12, 25));
    assert_eq!(holiday.start_min, None);
    assert_eq!(
        format_event_time_range(holiday.start_min, holiday.end_min, true),
        "All day"
    );
}

#[test]
fn calendar_live_pill_timing_and_media_priority_rules() {
    let mut store = CalendarStore::default();
    store.add_local_event(
        "Product Sync".to_string(),
        (2026, 12, 18),
        Some(14 * 60 + 12),
        Some(14 * 60 + 45),
        String::new(),
        CalendarColorTag::Blue,
        Some(15),
    );

    // 14:00 with 30m lead -> "in 12m"
    let up = find_active_or_upcoming_event(&store.events, &[], (2026, 12, 18), 14 * 60, 30)
        .expect("upcoming event within 30m lead");
    assert!(!up.is_in_progress);
    assert_eq!(up.mins_until_start, 12);
    assert_eq!(up.badge_text(), "in 12m");

    // 14:27 -> In progress ("Now · 18m left")
    let running =
        find_active_or_upcoming_event(&store.events, &[], (2026, 12, 18), 14 * 60 + 27, 30)
            .expect("in-progress event");
    assert!(running.is_in_progress);
    assert_eq!(running.mins_remaining, 18);
    assert_eq!(running.badge_text(), "Now · 18m left");

    // Verify PillContentKey::MediaTrack retains priority over CalendarUpcoming when media active
    let mut app = AppState::new(AppConfig::default(), String::new(), dummy_monitors(), 1.0);
    app.calendar_store = store;
    app.config.calendar_live_pill_enabled = true;
    app.media.has_session = true;
    app.media.is_playing = true;
    assert_eq!(
        app.current_pill_content_key(1000),
        PillContentKey::MediaTrack(app.media.artwork_revision)
    );
}

#[test]
fn calendar_page_registration_and_app_config_defaults_and_off_switch() {
    // Legacy JSON without Wave 11.3 fields deserializes safely and adds Calendar page via normalize_pages
    let mut val = serde_json::to_value(AppConfig::default()).expect("default AppConfig serializes");
    let obj = val.as_object_mut().unwrap();
    obj.remove("calendar_live_pill_enabled");
    obj.remove("calendar_lead_mins");
    obj.remove("calendar_sync_interval_mins");
    obj.remove("calendar_subscriptions");
    obj.insert("pages".into(), serde_json::json!([{"id": "Music", "enabled": true}]));
    let mut cfg: AppConfig = serde_json::from_value(val).expect("legacy AppConfig parses");
    assert!(cfg.calendar_live_pill_enabled);
    assert_eq!(cfg.calendar_lead_mins, 30);
    assert_eq!(cfg.calendar_sync_interval_mins, 30);
    assert!(cfg.calendar_subscriptions.is_empty());

    cfg.normalize_pages();
    assert_eq!(cfg.pages.len(), PageId::ALL.len());
    assert!(cfg
        .pages
        .iter()
        .any(|p| p.id == PageId::Calendar && p.enabled));
    assert_eq!(
        CarouselPage::from_page_id(PageId::Calendar),
        CarouselPage::Calendar
    );

    // Off Switch = Off: disabling both Calendar tab & Live Calendar pill disables sync
    assert!(is_calendar_feature_active(&cfg));
    for p in &mut cfg.pages {
        if p.id == PageId::Calendar {
            p.enabled = false;
        }
    }
    cfg.calendar_live_pill_enabled = false;
    assert!(!is_calendar_feature_active(&cfg));

    // Per-section reset restores Calendar fields without disturbing unrelated config
    cfg.calendar_subscriptions.push(CalendarSubscription {
        id: "s1".into(),
        label: "Work".into(),
        url_or_path: "https://example.com/cal.ics".into(),
        enabled: true,
    });
    cfg.calendar_lead_mins = 60;
    cfg.notch_scale = 1.15;
    cfg.reset_section(ConfigSectionId::Calendar);
    assert!(cfg.calendar_live_pill_enabled);
    assert_eq!(cfg.calendar_lead_mins, 30);
    assert!(cfg.calendar_subscriptions.is_empty());
    assert!((cfg.notch_scale - 1.15).abs() < 0.001);
}

#[test]
fn calendar_date_math_and_inline_form_actions() {
    assert_eq!(days_in_month(2024, 2), 29);
    assert_eq!(days_in_month(2026, 2), 28);
    assert_eq!(add_days_ymd((2026, 12, 31), 1), (2027, 1, 1));
    assert_eq!(weekday_of_ymd(2026, 12, 18), 5); // Friday
    assert_eq!(parse_ymd("2026-02-29"), None);
    assert_eq!(parse_ymd("2024-02-29"), Some((2024, 2, 29)));
    assert_eq!(parse_hhmm("2:30 PM"), Some(14 * 60 + 30));
    assert_eq!(parse_hhmm("09:05"), Some(9 * 60 + 5));

    let mut app = AppState::new(AppConfig::default(), String::new(), dummy_monitors(), 1.0);
    app.execute_action(HWND::default(), UiAction::SelectPage(CarouselPage::Calendar));
    assert_eq!(app.active_page, CarouselPage::Calendar);

    app.execute_action(HWND::default(), UiAction::CalendarOpenNewForm);
    assert!(app.calendar_form_open);
    assert_eq!(app.focused_field, FocusedField::CalendarTitle);

    app.calendar_form_title = "Quick Sync".into();
    app.calendar_form_date = "2026-12-22".into();
    app.calendar_form_start = "15:00".into();
    app.calendar_form_end = "15:45".into();
    app.execute_action(HWND::default(), UiAction::CalendarSaveForm);
    assert!(!app.calendar_form_open);
    assert_eq!(app.calendar_selected_ymd, (2026, 12, 22));
    assert!(app
        .calendar_store
        .events
        .iter()
        .any(|e| e.title == "Quick Sync" && e.date_ymd == (2026, 12, 22)));
    assert!(PageConfig {
        id: PageId::Calendar,
        enabled: true
    }
    .enabled);
}
