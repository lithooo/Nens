use crate::app::{
    clamp_lyrics_offset_ms, composite_snip_annotations_onto_bgra, AppState, CarouselPage,
    NotchLifecycle, SnipAnnotTool, SnipAnnotation, UiAction, CANVAS_LOGICAL_W,
};
use crate::config::{AppConfig, PageId, RecorderConfig};
use crate::widgets::hud_monitors::{
    should_suppress_notif_for_meeting, should_trigger_lang_pill_zero_hook,
};
use crate::widgets::transform_studio::build_zip_from_entries;
use crate::win32::fullscreen::MonitorRect;
use crate::win32::window::{is_point_inside_base_notch, should_be_click_through};

fn single_monitor() -> Vec<MonitorRect> {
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
fn wave8b_zero_hook_language_switch_state_machine() {
    // First observation initializes baseline silently
    assert!(!should_trigger_lang_pill_zero_hook(None, None, 100, 0x0409_0409));
    // Focusing a different window with a different HKL MUST NOT pop the pill
    assert!(!should_trigger_lang_pill_zero_hook(
        Some(100),
        Some(0x0409_0409),
        200,
        0x0C01_0401
    ));
    // Unchanged HKL in the same window MUST NOT pop the pill
    assert!(!should_trigger_lang_pill_zero_hook(
        Some(200),
        Some(0x0C01_0401),
        200,
        0x0C01_0401
    ));
    // Changing HKL inside the SAME active window MUST trigger the pill
    assert!(should_trigger_lang_pill_zero_hook(
        Some(200),
        Some(0x0409_0409),
        200,
        0x0C01_0401
    ));
}

#[test]
fn wave8b_ws_ex_transparent_hit_test_geometry() {
    let mut cfg = AppConfig::default();
    cfg.scale_auto = false;
    cfg.notch_scale = 1.0;
    let mut app = AppState::new(cfg, String::new(), single_monitor(), 1.0);
    app.lifecycle = NotchLifecycle::Collapsed;
    app.pill_w.snap(210.0);
    app.pill_h.snap(38.0);
    let cx = CANVAS_LOGICAL_W * 0.5;
    let top = app.notch_top_y_dip;

    // Inside closed Notch center -> interactive (not click-through)
    assert!(is_point_inside_base_notch(&app, cx, top + 19.0, false));
    // Far outside left/right wings -> click-through
    assert!(!is_point_inside_base_notch(&app, cx - 220.0, top + 19.0, false));
    assert!(!is_point_inside_base_notch(&app, cx + 220.0, top + 19.0, false));
    // Below closed Notch body -> click-through
    assert!(!is_point_inside_base_notch(&app, cx, top + 90.0, false));
}

#[test]
fn wave8b_meeting_auto_dnd_toggle_and_serde_defaults() {
    assert!(should_suppress_notif_for_meeting(true, true));
    assert!(!should_suppress_notif_for_meeting(false, true));
    assert!(!should_suppress_notif_for_meeting(true, false));

    let legacy_rec: RecorderConfig = serde_json::from_str("{}").expect("empty RecorderConfig");
    assert!(!legacy_rec.click_ripple_enabled);

    let mut val = serde_json::to_value(AppConfig::default()).expect("serialize default AppConfig");
    if let Some(obj) = val.as_object_mut() {
        obj.remove("meeting_auto_dnd_enabled");
        obj.remove("widgets_page_migrated");
    }
    let legacy_cfg: AppConfig = serde_json::from_value(val).expect("legacy AppConfig upgrades cleanly");
    assert!(!legacy_cfg.meeting_auto_dnd_enabled);
    assert!(legacy_cfg.pages.iter().any(|p| p.id == PageId::Widgets));
}

#[test]
fn wave8b_qr_generation_and_shelf_multi_select_zip() {
    let code = qrcode::QrCode::new("https://github.com/lithooo/Nens")
        .expect("QR code encoding must succeed");
    assert!(code.width() >= 21);

    let entries = [
        ("alpha.txt", b"hello nens".as_slice()),
        ("beta.txt", b"wave 8b zip".as_slice()),
    ];
    let zip_bytes = build_zip_from_entries(&entries).expect("ZIP creation must succeed");
    assert!(zip_bytes.starts_with(b"PK\x03\x04"));
    assert!(zip_bytes.windows(9).any(|w| w == b"alpha.txt"));
    assert!(zip_bytes.windows(8).any(|w| w == b"beta.txt"));

    let mut app = AppState::new(AppConfig::default(), String::new(), single_monitor(), 1.0);
    let p1 = std::path::PathBuf::from("a.txt");
    let p2 = std::path::PathBuf::from("b.txt");
    let dummy_hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
    app.execute_action(dummy_hwnd, UiAction::ShelfToggleSelectPath(p1.clone()));
    app.execute_action(dummy_hwnd, UiAction::ShelfToggleSelectPath(p2.clone()));
    assert_eq!(app.shelf_selected_paths.len(), 2);
    app.execute_action(dummy_hwnd, UiAction::ShelfToggleSelectPath(p1.clone()));
    assert_eq!(app.shelf_selected_paths, vec![p2]);
}

#[test]
fn wave8b_lyrics_offset_clamping() {
    assert_eq!(clamp_lyrics_offset_ms(-99_000), -15_000);
    assert_eq!(clamp_lyrics_offset_ms(99_000), 15_000);
    assert_eq!(clamp_lyrics_offset_ms(-250), -250);
    assert_eq!(clamp_lyrics_offset_ms(500), 500);
}

#[test]
fn wave8b_snip_annotation_compositing() {
    let w = 64u32;
    let h = 64u32;
    let mut bgra = vec![240u8; (w * h * 4) as usize];
    for px in bgra.chunks_exact_mut(4) {
        px[3] = 255;
    }
    let before = bgra.clone();
    let annots = vec![
        SnipAnnotation::Freehand {
            tool: SnipAnnotTool::PenRed,
            pts: vec![(0.15, 0.2), (0.8, 0.2)],
        },
        SnipAnnotation::Arrow {
            start: (0.2, 0.7),
            end: (0.8, 0.7),
        },
        SnipAnnotation::BlurBox {
            x0: 0.3,
            y0: 0.35,
            x1: 0.6,
            y1: 0.55,
        },
    ];
    composite_snip_annotations_onto_bgra(&mut bgra, w, h, &annots);
    assert_ne!(bgra, before);
}

#[test]
fn wave8b1_click_through_dead_zone_closed_and_open_notch() {
    let mut cfg = AppConfig::default();
    cfg.scale_auto = false;
    cfg.notch_scale = 1.0;
    let mut app = AppState::new(cfg, String::new(), single_monitor(), 1.0);
    let cx = CANVAS_LOGICAL_W * 0.5;
    let top = app.notch_top_y_dip;

    // 1. Closed Notch (210x38): 5px below & 10px left/right MUST be click-through
    app.lifecycle = NotchLifecycle::Collapsed;
    app.visibility_t.snap(1.0);
    app.expand_t.snap(0.0);
    app.pill_w.snap(210.0);
    app.pill_h.snap(38.0);
    assert!(!should_be_click_through(&app, cx, top + 19.0, false, false));
    assert!(should_be_click_through(&app, cx, top + 38.0 + 5.0, false, false));
    assert!(should_be_click_through(&app, cx - 105.0 - 10.0, top + 19.0, false, false));
    assert!(should_be_click_through(&app, cx + 105.0 + 10.0, top + 19.0, false, false));

    // 2. Open / Expanded Notch (660x228): 10px left, right, and below MUST be click-through
    app.lifecycle = NotchLifecycle::Expanded;
    app.visibility_t.snap(1.0);
    app.expand_t.snap(1.0);
    app.pill_w.snap(660.0);
    app.pill_h.snap(228.0);
    app.bottom_r.snap(26.0);
    assert!(!should_be_click_through(&app, cx, top + 114.0, false, false));
    assert!(should_be_click_through(&app, cx - 330.0 - 10.0, top + 114.0, false, false));
    assert!(should_be_click_through(&app, cx + 330.0 + 10.0, top + 114.0, false, false));
    assert!(should_be_click_through(&app, cx, top + 228.0 + 10.0, false, false));
}

#[test]
fn wave8b1_header_system_stats_serde_default() {
    let mut val = serde_json::to_value(AppConfig::default()).expect("serialize default AppConfig");
    if let Some(obj) = val.as_object_mut() {
        obj.remove("show_header_system_stats");
    }
    let upgraded: AppConfig =
        serde_json::from_value(val.clone()).expect("AppConfig missing show_header_system_stats");
    assert!(upgraded.show_header_system_stats);

    if let Some(obj) = val.as_object_mut() {
        obj.insert(
            "show_header_system_stats".to_string(),
            serde_json::Value::Bool(false),
        );
    }
    let disabled: AppConfig =
        serde_json::from_value(val).expect("disabled header stats");
    assert!(!disabled.show_header_system_stats);
}

mod visual_wave8b {
    use super::*;
    use crate::widgets::gemini::{AttachmentKind, UniversalAttachment};
    use crate::widgets::hud_monitors::LocalWeatherSnapshot;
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
        DestroyWindow, PeekMessageW, ShowWindow, MSG, PM_REMOVE, SW_SHOWNA,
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
        let w: u32 = 96;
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
                bmp[i] = (180 + x / 2).min(255) as u8;
                bmp[i + 1] = (90 + y * 2).min(255) as u8;
                bmp[i + 2] = (210 - y).min(255) as u8;
                bmp[i + 3] = 255;
            }
        }
        bmp
    }

    #[test]
    #[ignore]
    fn visual_wave8b_showcase() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let shot_dir = std::env::var_os("NENS_VISUAL_SHOT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("nens_wave8b_audit"));
        let _ = std::fs::create_dir_all(&shot_dir);

        let mut cfg = AppConfig::default();
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.daily_glance_enabled = false;
        cfg.media_ambient_glow = true;
        cfg.privacy_indicators_enabled = true;
        cfg.lyrics_mode = false;
        cfg.mascot_eyes_enabled = false;

        let monitors = single_monitor();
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

        // 1. Closed Notch + smooth anti-aliased MP4 recording pill + active Privacy dots
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = false;
            g.app.hovered = false;
            g.app.expand_t.snap(0.0);
            g.app.lifecycle = NotchLifecycle::Collapsed;
            g.app.visibility_t.snap(1.0);
            g.app.hud_kind = None;
            g.app.media.has_session = false;
            g.app.media.is_playing = false;
            g.app.rec_state.active = true;
            g.app.rec_state.format_label = "MP4".into();
            g.app.rec_state.elapsed_secs = 14.3;
            g.app.privacy.mic_active = true;
            g.app.privacy.mic_app = Some("Zoom".into());
            g.app.privacy.camera_active = true;
            g.app.privacy.camera_app = Some("Zoom".into());
            g.app.privacy_tooltip_open = true;
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(12);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("1_closed_mp4_privacy.png"));

        // 2. Media + Lyrics Split-View at fixed Y + sync offset controls
        {
            let mut g = ctx.borrow_mut();
            g.app.rec_state.active = false;
            g.app.privacy_tooltip_open = false;
            g.app.pinned = true;
            g.app.hovered = true;
            g.app.dock_hover = false;
            g.app.dock_t.snap(0.0);
            g.app.expand_page(CarouselPage::Music);
            g.app.expand_t.snap(1.0);
            let slot = g.app.page_slot(CarouselPage::Music).unwrap_or(0) as f32;
            g.app.page_pos.snap(slot);
            g.app.config.lyrics_mode = true;
            g.app.lyrics_morph_t.snap(1.0);
            g.app.lyrics_offset_ms = 250;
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
                ],
                plain_lines: Vec::new(),
            };
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(16);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("2_media_lyrics_split.png"));

        // 3. Expanded Bottom Dock with seamless unified media_ambient_glow
        {
            let mut g = ctx.borrow_mut();
            g.app.config.lyrics_mode = false;
            g.app.lyrics_morph_t.snap(0.0);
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
        settle(20);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("3_expanded_dock_glow.png"));

        // 4. Widgets Bento Page
        {
            let mut g = ctx.borrow_mut();
            g.app.dock_hover = false;
            g.app.dock_t.snap(0.0);
            g.app.expand_page(CarouselPage::Widgets);
            g.app.expand_t.snap(1.0);
            let slot = g.app.page_slot(CarouselPage::Widgets).unwrap_or(0) as f32;
            g.app.page_pos.snap(slot);
            g.app.config.prayer.city = "Cairo, Egypt".into();
            g.app.local_weather = Some(LocalWeatherSnapshot {
                temp_c: 24.0,
                label: "Clear".into(),
                ..Default::default()
            });
            g.app.system_vitals.cpu_pct = 28;
            g.app.system_vitals.ram_pct = 54;
            g.app.system_vitals.gpu_pct = Some(19);
            g.app.system_vitals.battery_pct = Some(86);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(16);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("4_widgets_bento.png"));

        // 5. Clipboard QR Modal
        {
            let mut g = ctx.borrow_mut();
            g.app.expand_page(CarouselPage::Shelf);
            g.app.expand_t.snap(1.0);
            let slot = g.app.page_slot(CarouselPage::Shelf).unwrap_or(0) as f32;
            g.app.page_pos.snap(slot);
            g.app.shelf_mode = crate::app::ShelfMode::Clipboard;
            g.app.clipboard_history.push_url_entry("https://github.com/lithooo/Nens");
            g.app.clipboard_qr_text = Some("https://github.com/lithooo/Nens".into());
            g.app.clipboard_qr_t.snap(1.0);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(14);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("5_clipboard_qr_modal.png"));

        // 6. Ask AI Snip Annotation Toolbar + Canvas + OCR/Translate chips
        {
            let mut g = ctx.borrow_mut();
            g.app.clipboard_qr_text = None;
            g.app.clipboard_qr_t.snap(0.0);
            g.app.expand_page(CarouselPage::Ai);
            g.app.expand_t.snap(1.0);
            let slot = g.app.page_slot(CarouselPage::Ai).unwrap_or(0) as f32;
            g.app.page_pos.snap(slot);
            let bytes = make_test_bmp_bytes();
            let size_bytes = bytes.len();
            g.app.ai_attachments = vec![UniversalAttachment {
                id: 9001,
                label: "snip.bmp".into(),
                mime_type: "image/bmp".into(),
                bytes,
                text_content: String::new(),
                size_bytes,
                kind: AttachmentKind::Image,
            }];
            g.app.ai_snip_annotate_open = true;
            g.app.ai_snip_tool = SnipAnnotTool::PenRed;
            g.app.ai_snip_annotations = vec![
                SnipAnnotation::Freehand {
                    tool: SnipAnnotTool::PenRed,
                    pts: vec![(0.15, 0.25), (0.45, 0.40), (0.65, 0.30)],
                },
                SnipAnnotation::Arrow {
                    start: (0.25, 0.75),
                    end: (0.75, 0.45),
                },
                SnipAnnotation::BlurBox {
                    x0: 0.58,
                    y0: 0.62,
                    x1: 0.85,
                    y1: 0.86,
                },
            ];
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(16);
        capture_hwnd_png(hwnd, 1120, 560, shot_dir.join("6_ai_snip_annotate.png"));

        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        pump_messages(20);
        drop(ctx);
        crate::win32::window::clear_tls_context();
        unsafe {
            OleUninitialize();
        }
        println!("Saved Wave 8B visual audit PNGs to {}", shot_dir.display());
    }
}
