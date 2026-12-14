use crate::app::{get_tick_ms, AppState, CarouselPage, HudKind, NotchLifecycle, StoredNotificationSource, CANVAS_LOGICAL_W};
use crate::config::AppConfig;
use crate::widgets::audio_power::{
    decode_wasapi_frame_to_stereo, decode_wasapi_sample, WasapiFormatSpec,
};
use crate::widgets::hud_monitors::should_trigger_lang_pill;
use crate::widgets::phone_drop::NotifThreadMsg;
use crate::widgets::prayer::{PrayerKind, PrayerManager};
use crate::win32::fullscreen::MonitorRect;
use crate::win32::hooks::{last_manual_lang_hotkey_ms, record_manual_lang_hotkey_for_test};
use crate::win32::window::is_point_inside_base_notch;
use windows::Win32::Foundation::RECT;

fn dummy_monitors() -> Vec<MonitorRect> {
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

#[test]
fn wave8a_pixel_exact_hit_test_and_side_island_gaps() {
    let mut cfg = AppConfig::default();
    cfg.scale_auto = false;
    cfg.notch_scale = 1.0;
    let mut app = AppState::new(cfg, String::new(), dummy_monitors(), 1.0);
    let cx = CANVAS_LOGICAL_W * 0.5;

    // 1. Closed Notch with active Left & Right Side Islands
    app.lifecycle = NotchLifecycle::Collapsed;
    app.visibility_t.snap(1.0);
    app.expand_t.snap(0.0);
    app.pill_w.snap(240.0);
    app.pill_h.snap(36.0);
    app.bottom_r.snap(16.0);
    app.notch_top_y_dip = 0.0;
    app.edge_bulge_y.snap(10.0);
    app.side_focus.vis_t.snap(1.0);
    app.side_focus.base_bounds_dip = Some((cx - 210.0, 0.0, cx - 140.0, 36.0));
    app.side_rec.vis_t.snap(1.0);
    app.side_rec.base_bounds_dip = Some((cx + 140.0, 0.0, cx + 210.0, 36.0));

    // Strictly inside Notch & Side Islands -> hit-testable
    assert!(is_point_inside_base_notch(&app, cx, 18.0, false));
    assert!(is_point_inside_base_notch(&app, cx - 175.0, 18.0, false));
    assert!(is_point_inside_base_notch(&app, cx + 175.0, 18.0, false));

    // Empty gaps between Notch & Side Islands -> HTTRANSPARENT!
    assert!(!is_point_inside_base_notch(&app, cx - 130.0, 18.0, false));
    assert!(!is_point_inside_base_notch(&app, cx + 130.0, 18.0, false));

    // Outside far sides & 2px below closed Notch -> never swallows Chrome tab clicks!
    assert!(!is_point_inside_base_notch(&app, cx - 260.0, 18.0, false));
    assert!(!is_point_inside_base_notch(&app, cx + 260.0, 18.0, false));
    assert!(!is_point_inside_base_notch(&app, cx, 38.0, false));

    // 2. Expanded Notch -> still pixel-exact to expanded pill rect
    app.lifecycle = NotchLifecycle::Expanded;
    app.expand_t.snap(1.0);
    app.pill_w.snap(540.0);
    app.pill_h.snap(240.0);
    assert!(is_point_inside_base_notch(&app, cx + 200.0, 120.0, false));
    assert!(!is_point_inside_base_notch(&app, cx + 275.0, 120.0, false));
    assert!(!is_point_inside_base_notch(&app, cx, 243.0, false));
}

#[test]
fn wave8a_infinite_wrap_around_tab_scroll() {
    let mut app = AppState::new(AppConfig::default(), String::new(), dummy_monitors(), 1.0);
    let pages = app.enabled_pages();
    assert!(pages.len() >= 3);
    let last = *pages.last().unwrap();
    let first = pages[0];

    app.expand_page(last);
    assert_eq!(app.active_page, last);

    // Scrolling forward past last tab wraps cleanly to first tab (slot 0)
    app.step_page_by(1);
    assert_eq!(app.active_page, first);

    // Scrolling backward past first tab wraps cleanly to last tab
    app.step_page_by(-1);
    assert_eq!(app.active_page, last);
}

#[test]
fn wave8a_prayer_one_shot_media_pause() {
    let mut mgr = PrayerManager::new();
    let mut cfg = AppConfig::default().prayer;
    cfg.pause_media_at_prayer = true;
    let date = (2026, 12, 14);

    // Fires once at prayer arrival while media is playing
    assert!(mgr.should_pause_media_once(&cfg, date, PrayerKind::Asr, true));
    // Never re-pauses if user manually resumes during the same prayer event
    assert!(!mgr.should_pause_media_once(&cfg, date, PrayerKind::Asr, true));
    // Sunrise is non-fard -> never pauses
    assert!(!mgr.should_pause_media_once(&cfg, date, PrayerKind::Sunrise, true));
    // Next fard prayer on same date fires once cleanly
    assert!(mgr.should_pause_media_once(&cfg, date, PrayerKind::Maghrib, true));
    assert!(!mgr.should_pause_media_once(&cfg, date, PrayerKind::Maghrib, true));

    // Disabled toggle never pauses
    cfg.pause_media_at_prayer = false;
    assert!(!mgr.should_pause_media_once(&cfg, date, PrayerKind::Isha, true));
}

#[test]
fn wave8a_language_pill_manual_hotkey_only() {
    let us_hkl = 0x0409_0409usize;
    let eg_hkl = 0x0C01_0C01usize;

    // Passive focus change at startup or without hotkey -> suppressed
    assert!(!should_trigger_lang_pill(None, eg_hkl, 10_000, 9_900));
    assert!(!should_trigger_lang_pill(Some(us_hkl), eg_hkl, 10_000, 0));
    assert!(!should_trigger_lang_pill(Some(us_hkl), eg_hkl, 10_000, 8_500));

    // Same layout even after hotkey -> suppressed
    assert!(!should_trigger_lang_pill(Some(us_hkl), us_hkl, 10_000, 9_800));

    // Manual hotkey within 950ms window + layout changed -> allowed
    record_manual_lang_hotkey_for_test(9_750);
    assert_eq!(last_manual_lang_hotkey_ms(), 9_750);
    assert!(should_trigger_lang_pill(Some(us_hkl), eg_hkl, 10_000, last_manual_lang_hotkey_ms()));
}

#[test]
fn wave8a_quick_reply_preserves_contact_name() {
    let mut app = AppState::new(AppConfig::default(), String::new(), dummy_monitors(), 1.0);
    let sbn_key = "0|com.whatsapp.w4b|42|mimi|0".to_string();

    app.push_rich_inbox_notification(
        StoredNotificationSource::Phone,
        "WhatsApp Business".into(),
        "Mimi - WhatsApp Business".into(),
        "Are you free tonight?".into(),
        true,
        sbn_key.clone(),
        false,
        sbn_key.clone(),
        "mimi_group".into(),
        vec![NotifThreadMsg {
            sender: "Mimi".into(),
            text: "Are you free tonight?".into(),
            ts_ms: 1_000,
            is_self: false,
        }],
        None,
        None,
        false,
        None,
    );

    // Simulate notification repost after Quick Reply where OS reports "You - WhatsApp Business"
    app.push_rich_inbox_notification(
        StoredNotificationSource::Phone,
        "WhatsApp Business".into(),
        "You - WhatsApp Business".into(),
        "On my way!".into(),
        true,
        sbn_key.clone(),
        false,
        sbn_key.clone(),
        "mimi_group".into(),
        vec![
            NotifThreadMsg {
                sender: "Mimi".into(),
                text: "Are you free tonight?".into(),
                ts_ms: 1_000,
                is_self: false,
            },
            NotifThreadMsg {
                sender: "You".into(),
                text: "On my way!".into(),
                ts_ms: 2_000,
                is_self: true,
            },
        ],
        None,
        None,
        false,
        None,
    );

    let card = app.notif_inbox.front().expect("conversation card must exist");
    assert_eq!(card.title, "Mimi - WhatsApp Business");
    assert_eq!(card.messages.len(), 2);
}

#[test]
fn wave8a_wasapi_format_decode_and_wave8_serde_defaults() {
    // 1. Packed 24-bit PCM (common on USB/BT headphones): +0.5 & -0.5 full-scale
    let pos_24: [u8; 3] = [0x00, 0x00, 0x40]; // +0x400000 / 8388608 = +0.5
    let neg_24: [u8; 3] = [0x00, 0x00, 0xC0]; // -0x400000 / 8388608 = -0.5
    assert!((decode_wasapi_sample(&pos_24, 0, 24, false) - 0.5).abs() < 1e-4);
    assert!((decode_wasapi_sample(&neg_24, 0, 24, false) + 0.5).abs() < 1e-4);

    // 2. Mono PCM16 duplicates cleanly to stereo
    let mono16 = 16384i16.to_le_bytes();
    let mono_fmt = WasapiFormatSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        is_float: false,
    };
    let (ml, mr) = decode_wasapi_frame_to_stereo(&mono16, 0, mono_fmt);
    assert!((ml - 0.5).abs() < 1e-3 && (mr - 0.5).abs() < 1e-3);

    // 3. 5.1 surround Float32 headphone mix (L=0.2, R=0.3, C=0.4, LFE=0.0, SL=0.2, SR=0.1)
    let mut surr_bytes = Vec::with_capacity(24);
    for v in [0.2f32, 0.3, 0.4, 0.0, 0.2, 0.1] {
        surr_bytes.extend_from_slice(&v.to_le_bytes());
    }
    let surr_fmt = WasapiFormatSpec {
        channels: 6,
        sample_rate: 48_000,
        bits_per_sample: 32,
        is_float: true,
    };
    let (sl, sr) = decode_wasapi_frame_to_stereo(&surr_bytes, 0, surr_fmt);
    assert!((sl - (0.2 + 0.707 * 0.4 + 0.5 * 0.2)).abs() < 1e-3);
    assert!((sr - (0.3 + 0.707 * 0.4 + 0.5 * 0.1)).abs() < 1e-3);

    // 4. Backward-compatible serde defaults for Wave 8 config additions
    let legacy_prayer_json = r#"{
        "city": "Cairo, Egypt",
        "latitude": 30.0444,
        "longitude": 31.2357,
        "offsets_minutes": [0, 0, 0, 0, 0, 0],
        "reminders_enabled": true,
        "chime_enabled": true,
        "show_countdown_in_pill": false
    }"#;
    let p_cfg: crate::config::PrayerConfig =
        serde_json::from_str(legacy_prayer_json).expect("v0.88 PrayerConfig JSON must deserialize");
    assert!(!p_cfg.pre_reminder_10m_enabled);
    assert!(!p_cfg.pause_media_at_prayer);
    let r_cfg: crate::config::RecorderConfig =
        serde_json::from_str("{}").expect("empty RecorderConfig JSON must deserialize");
    assert!(r_cfg.audio_output_device_id.is_none());
    assert!(r_cfg.audio_input_device_id.is_none());
}

mod visual_wave8 {
    use super::*;
    use crate::widgets::lyrics::{LrcLine, LyricsState, TrackLyrics};
    use std::path::PathBuf;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyWindow, GetWindowRect, PeekMessageW, ShowWindow, MSG, PM_REMOVE, SW_SHOWNA,
    };

    extern "system" {
        fn PrintWindow(
            hwnd: HWND,
            hdc_blt: windows::Win32::Graphics::Gdi::HDC,
            n_flags: u32,
        ) -> i32;
    }

    fn pump_messages(cycles: usize) {
        unsafe {
            let mut msg = MSG::default();
            for _ in 0..cycles {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
                    windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
        }
    }

    fn capture_hwnd_png(hwnd: HWND, w: i32, h: i32, out_path: PathBuf) {
        let hwnd_raw = hwnd.0 as usize;
        let handle = std::thread::spawn(move || unsafe {
            let h_win = HWND(hwnd_raw as *mut _);
            let hdc_mem = CreateCompatibleDC(None);
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w;
            bmi.bmiHeader.biHeight = -h;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0;
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(Some(hdc_mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .expect("CreateDIBSection");
            let old = SelectObject(hdc_mem, hbmp.into());
            let _ = PrintWindow(h_win, hdc_mem, 2);
            SelectObject(hdc_mem, old);
            let _ = DeleteDC(hdc_mem);
            let png = crate::util::clipboard::encode_hbitmap_to_png(hbmp)
                .expect("encode_hbitmap_to_png");
            let _ = DeleteObject(hbmp.into());
            std::fs::write(&out_path, &png.bytes).expect("write PNG");
        });
        while !handle.is_finished() {
            pump_messages(10);
        }
        handle.join().expect("capture thread panicked");
    }

    fn make_test_bmp_bytes() -> Vec<u8> {
        let w: u32 = 64;
        let h: u32 = 64;
        let pixel_bytes = w * h * 4;
        let file_size = 54 + pixel_bytes;
        let mut bmp = vec![0u8; file_size as usize];
        bmp[0] = b'B';
        bmp[1] = b'M';
        bmp[2..6].copy_from_slice(&file_size.to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&w.to_le_bytes());
        bmp[22..26].copy_from_slice(&(h as i32).to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&32u16.to_le_bytes());
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = 54 + (y * w as usize + x) * 4;
                bmp[i] = 225;
                bmp[i + 1] = (110 + y * 2).min(255) as u8;
                bmp[i + 2] = (70 + x * 2).min(255) as u8;
                bmp[i + 3] = 255;
            }
        }
        bmp
    }

    #[test]
    #[ignore]
    fn visual_wave8_showcase() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let shot_dir = std::env::temp_dir().join("nens_wave8_audit");
        let _ = std::fs::remove_dir_all(&shot_dir);
        let _ = std::fs::create_dir_all(&shot_dir);

        let mut cfg = AppConfig::default();
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.daily_glance_enabled = false;
        cfg.lyrics_mode = false;
        cfg.mascot_eyes_enabled = true;

        let monitors = crate::win32::fullscreen::enumerate_monitors();
        let app = AppState::new(cfg, String::new(), monitors, 1.0);
        let ctx = crate::win32::window::register_and_create_window(app).expect("window init");
        let hwnd = ctx.borrow().hwnd;
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNA);
        }

        let settle = |steps: usize| {
            for _ in 0..steps {
                let mut g = ctx.borrow_mut();
                let _ = g.app.step_frame();
                g.sync_window_geometry();
                let gr = &mut *g;
                crate::render::ui::render_app(&mut gr.gpu, &mut gr.app);
                drop(g);
                pump_messages(10);
            }
        };

        // 1. Icon-Only Downward-Expanded Dock over Shelf (zero overlap)
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = true;
            g.app.hovered = true;
            g.app.clipboard_history
                .push_url_entry("https://github.com/lithooo/Nens");
            g.app.clipboard_history
                .push_url_entry("https://developer.apple.com/design/");
            g.app.expand_page(CarouselPage::Shelf);
            g.app.expand_t.snap(1.0);
            let slot = g.app.page_slot(CarouselPage::Shelf).unwrap_or(0) as f32;
            g.app.page_pos.snap(slot);
            g.app.dock_hover = true;
            g.app.dock_t.snap(1.0);
            g.app.dock_capsule_initialized = false;
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(24);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("wave8_01_dock_downward_shelf.png"));

        // 2. Nusa Media + Lyrics Split-View (Real Synced Lyrics + Transport + Soft Glow)
        {
            let mut g = ctx.borrow_mut();
            g.app.dock_hover = false;
            g.app.dock_t.snap(0.0);
            g.app.expand_page(CarouselPage::Music);
            g.app.expand_t.snap(1.0);
            g.app.page_pos.snap(0.0);
            g.app.config.lyrics_mode = true;
            g.app.lyrics_morph_t.snap(1.0);
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
            g.app.media.title = "Midnight City".into();
            g.app.media.artist = "M83".into();
            g.app.media.duration_ms = 244_000;
            g.app.media.position_ms = 64_000;
            g.app.media.artwork_revision = 1;
            g.app.media.thumbnail_bytes = make_test_bmp_bytes();
            g.app.current_lyrics = TrackLyrics {
                key: crate::widgets::lyrics::make_track_key("Midnight City", "M83"),
                state: LyricsState::Synced,
                lines: vec![
                    LrcLine { time_ms: 58_000, text: "Waiting in a car".into() },
                    LrcLine { time_ms: 63_000, text: "Waiting for a ride in the dark".into() },
                    LrcLine { time_ms: 68_000, text: "The night city grows".into() },
                    LrcLine { time_ms: 73_000, text: "Look and see her eyes, they glow".into() },
                ],
                plain_lines: vec![],
            };
            g.app.lyric_active_idx = Some(1);
            g.app.vol_popover_open = false;
            g.app.vol_popover_t.snap(0.0);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(24);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("wave8_02_media_lyrics_split_volume.png"));

        // 2b. Inline Expanding Volume Slider alongside Transport Controls
        {
            let mut g = ctx.borrow_mut();
            g.app.config.lyrics_mode = false;
            g.app.lyrics_morph_t.snap(0.0);
            g.app.vol_popover_open = true;
            g.app.vol_popover_t.snap(1.0);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(16);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("wave8_02b_media_inline_volume.png"));

        // 3. Nusa Prayer Times Celestial Arc + Sakkal Majalla + 5-Prayer Row
        {
            let mut g = ctx.borrow_mut();
            g.app.vol_popover_open = false;
            g.app.vol_popover_t.snap(0.0);
            g.app.config.lyrics_mode = false;
            g.app.lyrics_morph_t.snap(0.0);
            let pcfg = g.app.config.prayer.clone();
            let _ = g.app.prayer.update(&pcfg, 10_000);
            g.app.expand_page(CarouselPage::Prayer);
            g.app.expand_t.snap(1.0);
            let slot = g.app.page_slot(CarouselPage::Prayer).unwrap_or(0) as f32;
            g.app.page_pos.snap(slot);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(24);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("wave8_03_prayer_nusa_celestial.png"));

        // 4. Notification Inbox with Color Emojis & Preserved Contact Title
        {
            let mut g = ctx.borrow_mut();
            let sbn = "0|com.whatsapp.w4b|99|mimi|0".to_string();
            g.app.push_rich_inbox_notification(
                StoredNotificationSource::Phone,
                "WhatsApp Business".into(),
                "Mimi - WhatsApp Business".into(),
                "See you soon! 🎉🔥❤️✨".into(),
                true,
                sbn.clone(),
                false,
                sbn.clone(),
                "mimi_g".into(),
                vec![NotifThreadMsg {
                    sender: "Mimi".into(),
                    text: "See you soon! 🎉🔥❤️✨".into(),
                    ts_ms: 1_000,
                    is_self: false,
                }],
                None,
                None,
                true,
                Some(18),
            );
            g.app.notif_inbox_open = true;
            g.app.notif_inbox_t.snap(1.0);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(20);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("wave8_04_notif_inbox_emoji_reply.png"));

        // 5. Odometer Language Pill (Collapsed HUD, zero stray dot)
        {
            let mut g = ctx.borrow_mut();
            g.app.notif_inbox_open = false;
            g.app.notif_inbox_t.snap(0.0);
            g.app.media.has_session = false;
            g.app.media.is_playing = false;
            g.app.pinned = false;
            g.app.hovered = false;
            g.app.expand_t.snap(0.0);
            g.app.lifecycle = NotchLifecycle::Collapsed;
            g.app.kbd_prev_short = "EN".into();
            g.app.kbd_short = "AR".into();
            g.app.kbd_full = "Arabic (Egypt)".into();
            g.app.kbd_flip_t.snap(0.55);
            g.app.hud_kind = Some(HudKind::KeyboardLayout);
            g.app.hud_until_tick = get_tick_ms() + 15_000;
            g.app.visibility_t.snap(1.0);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(6);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("wave8_05_lang_pill_odometer.png"));

        // 6. Updated Settings Studio (Prayer section w/ Search & Backup & new toggles)
        {
            let g = ctx.borrow();
            crate::win32::settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                crate::win32::settings_window::SettingsSection::Prayer,
            );
        }
        pump_messages(100);
        if let Some(shwnd) = crate::win32::settings_window::active_settings_hwnd() {
            let mut wr = RECT::default();
            unsafe {
                let _ = GetWindowRect(shwnd, &mut wr);
            }
            capture_hwnd_png(
                shwnd,
                (wr.right - wr.left).max(1),
                (wr.bottom - wr.top).max(1),
                shot_dir.join("wave8_06_settings_prayer_studio.png"),
            );
            unsafe {
                let _ = DestroyWindow(shwnd);
            }
            pump_messages(20);
        }

        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        pump_messages(20);
        drop(ctx);
        crate::win32::window::clear_tls_context();
        unsafe {
            OleUninitialize();
        }
        println!("Saved Wave 8 audit PNGs to {}", shot_dir.display());
    }
}
