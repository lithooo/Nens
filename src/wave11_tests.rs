use std::fs;
use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::RECT;

use crate::app::{AppState, CarouselPage, HudKind, NotchLifecycle};
use crate::config::{
    detect_hotkey_conflicts, AppConfig, ConfigSectionId, HotkeySpec, HoverBypassModifier,
    NotchPowerMode, PageId,
};
use crate::render::ui::{
    compute_compact_right_lane, compute_marquee_offset, compute_top_edge_hint_rect_dip,
    should_render_top_edge_hint,
};
use crate::widgets::audio_power::BatteryState;
use crate::widgets::clipboard_history::{
    clean_tracking_url, extract_otp_code, is_browser_pm_window,
};
use crate::widgets::shelf::prune_cache_dir;
use crate::win32::fullscreen::{
    is_monitor_excluded, monitor_stable_id, pick_non_excluded_monitor, MonitorRect,
};
use crate::win32::window::{should_bypass_hover_open, WindowContext};

fn dummy_monitors() -> Vec<MonitorRect> {
    vec![MonitorRect {
        name: r"\\.\DISPLAY1".into(),
        rect: RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
        is_primary: true,
    }]
}

#[test]
fn top_edge_hint_hidden_when_any_side_island_visible() {
    let mut app = AppState::new(AppConfig::default(), String::new(), dummy_monitors(), 1.0);
    app.config.top_edge_hint = true;
    app.lifecycle = NotchLifecycle::Hidden;
    app.visibility_t.snap(0.0);
    app.side_rec.vis_t.snap(0.0);
    app.side_focus.vis_t.snap(0.0);
    app.side_split.vis_t.snap(0.0);
    app.split_gap_t.snap(0.0);

    assert!(should_render_top_edge_hint(&app));
    let (hl, ht, hr, hb) = compute_top_edge_hint_rect_dip(&app.config);
    assert!(hr > hl && ht == 0.0 && hb == 2.0);

    // Focus or Recording or Split visible -> strip must NEVER render behind them.
    app.side_focus.vis_t.snap(0.8);
    assert!(!should_render_top_edge_hint(&app));
    app.side_focus.vis_t.snap(0.0);

    app.side_rec.vis_t.snap(0.5);
    assert!(!should_render_top_edge_hint(&app));
    app.side_rec.vis_t.snap(0.0);

    app.split_gap_t.snap(0.6);
    assert!(!should_render_top_edge_hint(&app));
    app.split_gap_t.snap(0.0);

    // Collapsed/Expanded Notch never renders hidden hint
    app.lifecycle = NotchLifecycle::Collapsed;
    app.visibility_t.snap(1.0);
    assert!(!should_render_top_edge_hint(&app));
}

#[test]
fn privacy_dots_never_overlap_visualizer_or_text() {
    let left = 400.0;
    let pw = 280.0;
    // Visualizer uses [eq_x .. eq_x + 18.0]; Mic dot at left + pw - 13.0 (r=3 -> [pw-16..pw-10])
    // Cam dot at left + pw - 25.0 (r=3 -> [pw-28..pw-22])
    let l1 = compute_compact_right_lane(left, pw, true, false, true, 0.0);
    let bars_right_1 = l1.eq_x + 18.0;
    let mic_left = left + pw - 16.0;
    assert!(bars_right_1 + 8.0 <= mic_left);
    assert!(l1.text_max_right + 8.0 <= l1.eq_x + 0.01);

    let l2 = compute_compact_right_lane(left, pw, true, true, true, 0.0);
    let bars_right_2 = l2.eq_x + 18.0;
    let cam_left = left + pw - 28.0;
    assert!(bars_right_2 + 8.0 <= cam_left);
    assert!(l2.text_max_right + 8.0 <= l2.eq_x + 0.01);

    let l_no_viz = compute_compact_right_lane(left, pw, true, true, false, 0.0);
    assert!(l_no_viz.text_max_right <= cam_left);
}

#[test]
fn smart_marquee_scrolls_overflow_and_disables_in_battery_saver() {
    // Fits comfortably -> no scroll
    assert_eq!(compute_marquee_offset(80.0, 120.0, 5000, true), (0.0, false));
    // Ultra Battery Saver (enabled = false) -> disabled
    assert_eq!(compute_marquee_offset(240.0, 120.0, 5000, false), (0.0, false));
    // Start pause -> 0 offset, active=true
    let (dx0, act0) = compute_marquee_offset(240.0, 120.0, 500, true);
    assert!(act0 && dx0 == 0.0);
    // Mid scroll -> negative horizontal shift
    let (dx1, act1) = compute_marquee_offset(240.0, 120.0, 2800, true);
    assert!(act1 && dx1 < -10.0);
}

#[test]
fn strict_cache_pruning_enforces_file_count_and_byte_caps() {
    let dir = std::env::temp_dir().join("mynotch_wave11_cache_prune_test");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    for i in 0..5 {
        let p = dir.join(format!("item_{i}.bin"));
        fs::write(&p, vec![b'x'; 200]).unwrap();
        std::thread::sleep(Duration::from_millis(12));
    }
    let removed = prune_cache_dir(&dir, 3, 500);
    assert!(removed >= 3); // 3 * 200 = 600 > 500, so max 2 files (400B) survive
    let rem_count = fs::read_dir(&dir).unwrap().count();
    assert!(rem_count <= 2);
    let _ = fs::remove_dir_all(&dir);
    let _ = SystemTime::now();
}

#[test]
fn hotkey_conflict_detection_catches_browser_system_and_siblings() {
    let siblings = [
        ("Ask Gemini", HotkeySpec { modifiers: 0x0002 | 0x0004, vk: 0x54 }), // Ctrl+Shift+T
        ("Recorder", HotkeySpec { modifiers: 0x0002 | 0x0001, vk: 0x52 }),   // Ctrl+Alt+R
    ];
    let conf = detect_hotkey_conflicts(
        HotkeySpec { modifiers: 0x0002 | 0x0004, vk: 0x54 },
        &siblings,
        "Snip to AI",
    );
    assert!(conf.iter().any(|c| c.contains("Reopen Closed Tab")));
    assert!(conf.iter().any(|c| c.contains("Ask Gemini")));

    let clean = detect_hotkey_conflicts(
        HotkeySpec { modifiers: 0x0002 | 0x0001, vk: 0x20 },
        &siblings,
        "Ask Gemini",
    );
    assert!(clean.is_empty());
}

#[test]
fn hover_bypass_and_excluded_monitor_helpers_work() {
    assert!(!should_bypass_hover_open(HoverBypassModifier::Off, true, true, true));
    assert!(should_bypass_hover_open(HoverBypassModifier::Alt, true, false, false));
    assert!(should_bypass_hover_open(HoverBypassModifier::Shift, false, true, false));
    assert!(should_bypass_hover_open(HoverBypassModifier::Ctrl, false, false, true));

    let mons = vec![
        MonitorRect {
            name: r"\\.\DISPLAY1".into(),
            rect: RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
            is_primary: true,
        },
        MonitorRect {
            name: r"\\.\DISPLAY2".into(),
            rect: RECT { left: 0, top: -1080, right: 1920, bottom: 0 },
            is_primary: false,
        },
        MonitorRect {
            name: r"\\.\DISPLAY3".into(),
            rect: RECT { left: 1920, top: 0, right: 3840, bottom: 1080 },
            is_primary: false,
        },
    ];
    let excluded = vec![monitor_stable_id(&mons[1], 1)];
    assert!(is_monitor_excluded(&mons[1], 1, &excluded));
    assert!(!is_monitor_excluded(&mons[2], 2, &excluded));
    assert_eq!(pick_non_excluded_monitor(&mons, 1, &excluded), 0);
}

#[test]
fn browser_extension_password_managers_and_otp_and_clean_url_work() {
    assert!(is_browser_pm_window("chrome.exe", "Bitwarden - Google Chrome"));
    assert!(is_browser_pm_window("msedge.exe", "1Password Vault — Microsoft Edge"));
    assert!(is_browser_pm_window("firefox.exe", "KeePassXC-Browser Prompt"));
    assert!(!is_browser_pm_window("chrome.exe", "GitHub - Issues"));
    assert!(!is_browser_pm_window("notepad.exe", "Bitwarden notes.txt"));

    assert_eq!(extract_otp_code("482910").as_deref(), Some("482910"));
    assert_eq!(extract_otp_code("Your verification code is 914-208").as_deref(), Some("914208"));
    assert_eq!(extract_otp_code("2026"), None);
    assert_eq!(extract_otp_code("https://example.com/123456"), None);

    let dirty = "https://shop.example.com/item?id=42&utm_source=x&fbclid=abc#top";
    assert_eq!(clean_tracking_url(dirty), "https://shop.example.com/item?id=42#top");
}

#[test]
fn per_section_reset_default_open_tab_and_power_modes() {
    let mut cfg = AppConfig::default();
    cfg.notch_power_mode = NotchPowerMode::Light;
    cfg.auto_battery_saver_on_dc = true;
    cfg.drag_detect_margin_px = 72;
    cfg.otp_detector_enabled = false;
    cfg.ai_model = "custom-model".into();

    cfg.reset_section(ConfigSectionId::ShelfClipboard);
    assert_eq!(cfg.drag_detect_margin_px, 48);
    assert!(cfg.otp_detector_enabled);
    // Unrelated sections stay intact
    assert_eq!(cfg.notch_power_mode, NotchPowerMode::Light);
    assert_eq!(cfg.ai_model, "custom-model");

    cfg.remember_last_tab = false;
    cfg.default_open_tab = PageId::Shelf;
    let mut app = AppState::new(cfg, String::new(), dummy_monitors(), 1.0);
    assert_eq!(app.default_open_page(), CarouselPage::Shelf);

    app.on_dc_battery = true;
    assert_eq!(app.effective_power_mode(), NotchPowerMode::UltraBatterySaver);
    assert_eq!(app.target_frame_interval_ms(), 50);

    // Display-off forces should_animate() == false
    app.lifecycle = NotchLifecycle::Collapsed;
    app.dirty = true;
    app.display_off = true;
    assert!(!app.should_animate());

    // Off switch stops clipboard listener demand
    let mut off_cfg = AppConfig::default();
    off_cfg.clipboard_history_enabled = false;
    off_cfg.otp_detector_enabled = false;
    off_cfg.phone_drop.auto_sync_clipboard_to_phone = false;
    assert!(!WindowContext::should_listen_clipboard(&off_cfg));
}

#[test]
fn battery_health_alerts_fire_once_per_charge_cycle() {
    let mut app = AppState::new(AppConfig::default(), String::new(), dummy_monitors(), 1.0);
    app.battery_80_alerted = false;
    app.battery_20_alerted = false;

    let chg_80 = BatteryState {
        percent: 82,
        on_ac: true,
        charging: true,
        has_battery: true,
    };
    assert!(app.evaluate_battery_health_alerts(chg_80));
    assert_eq!(app.hud_kind, Some(HudKind::BatteryHealth));
    // Same cycle -> does not refire
    assert!(!app.evaluate_battery_health_alerts(chg_80));

    let low_20 = BatteryState {
        percent: 19,
        on_ac: false,
        charging: false,
        has_battery: true,
    };
    assert!(app.evaluate_battery_health_alerts(low_20));
    assert!(!app.evaluate_battery_health_alerts(low_20));
}

#[test]
fn wave11_4_themes_accent_hex_size_corner_density_and_serde_defaults() {
    use crate::config::{
        format_hex_rgb, parse_hex_rgb, ConfigSectionId, NotchCornerPreset, NotchSizePreset,
        ThemeKind, UiDensity,
    };

    // Unknown future theme safely falls back to ClassicSolidBlack via #[serde(other)]
    let unknown_theme: ThemeKind = serde_json::from_str(r#""FutureNeonTheme""#).unwrap();
    assert_eq!(unknown_theme, ThemeKind::ClassicSolidBlack);

    // PureStealth & MonochromeInk roundtrip cleanly
    assert_eq!(
        serde_json::from_str::<ThemeKind>(r#""PureStealth""#).unwrap(),
        ThemeKind::PureStealth
    );
    assert_eq!(
        serde_json::from_str::<ThemeKind>(r#""MonochromeInk""#).unwrap(),
        ThemeKind::MonochromeInk
    );

    // HEX color parser + formatter
    assert_eq!(parse_hex_rgb("#3B82F6"), Some([0x3B, 0x82, 0xF6]));
    assert_eq!(parse_hex_rgb("ff9500"), Some([0xFF, 0x95, 0x00]));
    assert_eq!(parse_hex_rgb("#12345"), None);
    assert_eq!(parse_hex_rgb("ZZZZZZ"), None);
    assert_eq!(format_hex_rgb([0x34, 0xD3, 0x99]), "#34D399");

    // Layout & Typography preset multipliers
    assert!((NotchSizePreset::CompactHardware.width_multiplier() - 0.80).abs() < 0.001);
    assert!((NotchSizePreset::Standard.width_multiplier() - 1.00).abs() < 0.001);
    assert!((NotchSizePreset::WideStudio.width_multiplier() - 1.22).abs() < 0.001);

    assert!((NotchCornerPreset::Pill.roundness_multiplier() - 1.32).abs() < 0.001);
    assert!((NotchCornerPreset::Squircle.roundness_multiplier() - 1.00).abs() < 0.001);
    assert!((NotchCornerPreset::Architectural.roundness_multiplier() - 0.45).abs() < 0.001);

    assert!((UiDensity::Compact.pad_scale() - 0.78).abs() < 0.001);
    assert!((UiDensity::Compact.font_scale_mul() - 0.94).abs() < 0.001);
    assert_eq!(UiDensity::Compact.expanded_pad_dip(), 14.0);
    assert_eq!(UiDensity::Comfortable.expanded_pad_dip(), 20.0);

    // Legacy JSON omitting Wave 11.4 fields deserializes safely with defaults
    let mut val = serde_json::to_value(AppConfig::default()).unwrap();
    let obj = val.as_object_mut().unwrap();
    for k in [
        "custom_accent_hex",
        "notch_size_preset",
        "notch_corner_preset",
        "ui_density",
        "subtle_dot_grid_enabled",
        "compact_album_progress_ring",
    ] {
        obj.remove(k);
    }
    let mut cfg: AppConfig = serde_json::from_value(val).unwrap();
    assert_eq!(cfg.theme, ThemeKind::ClassicSolidBlack);
    assert_eq!(cfg.custom_accent_hex, None);
    assert_eq!(cfg.notch_size_preset, NotchSizePreset::Standard);
    assert_eq!(cfg.notch_corner_preset, NotchCornerPreset::Squircle);
    assert_eq!(cfg.ui_density, UiDensity::Comfortable);
    assert!(!cfg.subtle_dot_grid_enabled);
    assert!(!cfg.compact_album_progress_ring);

    // Scoped reset of Appearance restores new Wave 11.4 visual options cleanly
    cfg.theme = ThemeKind::PureStealth;
    cfg.custom_accent_hex = Some("#34D399".into());
    cfg.notch_corner_preset = NotchCornerPreset::Architectural;
    cfg.ui_density = UiDensity::Compact;
    cfg.subtle_dot_grid_enabled = true;
    cfg.reset_section(ConfigSectionId::Appearance);
    assert_eq!(cfg.theme, ThemeKind::ClassicSolidBlack);
    assert_eq!(cfg.custom_accent_hex, None);
    assert_eq!(cfg.notch_corner_preset, NotchCornerPreset::Squircle);
    assert_eq!(cfg.ui_density, UiDensity::Comfortable);
    assert!(!cfg.subtle_dot_grid_enabled);
}
