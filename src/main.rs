//! MyNotch — Ultra-lightweight native Rust floating notch for Windows 10/11.

#![windows_subsystem = "windows"]

mod app;
mod config;
mod i18n;
mod logger;
mod render;
mod util;
mod widgets;
mod win32;

use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, LPARAM, WPARAM};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, GetMessageW, PeekMessageW, PostMessageW, TranslateMessage, MSG,
    PM_REMOVE, WM_QUIT,
};

use crate::app::{get_tick_ms, AppState};
use crate::config::load_config_and_key;
use crate::render::ui::render_app;
use crate::widgets::audio_power::{AudioEndpointMonitor, PowerMonitor};
use crate::widgets::media::MediaController;
use crate::win32::fullscreen::{enumerate_monitors, FullscreenWatcher};
use crate::win32::settings_window;
use crate::win32::window::{clear_tls_context, register_and_create_window, WM_APP_WAKE_EXISTING};

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        logger::init_logging();

        let mutex_name: Vec<u16> = "Local\\MyNotch.SingleInstance\0".encode_utf16().collect();
        let _mutex = match CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) {
            Ok(h) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let class_w: Vec<u16> = "MyNotchWindow\0".encode_utf16().collect();
                    if let Ok(existing) = FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR::null()) {
                        let _ = PostMessageW(
                            Some(existing),
                            WM_APP_WAKE_EXISTING,
                            WPARAM(0),
                            LPARAM(0),
                        );
                        logger::info("Another MyNotch instance is already running; sent wake signal and exiting");
                    } else {
                        logger::warn("Another MyNotch instance is already running (window not found); exiting");
                    }
                    logger::flush_sync(150);
                    return;
                }
                Some(h)
            }
            Err(e) => {
                logger::warn(&format!("CreateMutexW failed: {e}"));
                None
            }
        };

        let ole_ok = OleInitialize(None).is_ok();
        logger::info(&format!("OleInitialize ok={ole_ok}"));

        if let Err(err) = run_app() {
            logger::fatal(&format!("Fatal startup error: {err}"));
        } else {
            logger::info("MyNotch event loop exited cleanly");
        }

        clear_tls_context();
        if ole_ok {
            OleUninitialize();
        }
        logger::flush_sync(150);
    }
}

fn run_app() -> Result<(), String> {
    let (config, api_key) = load_config_and_key();
    let monitors = enumerate_monitors();
    for (idx, m) in monitors.iter().enumerate() {
        logger::info(&format!(
            "Monitor[{idx}]: {} rect=({},{}..{},{}) primary={}",
            m.name, m.rect.left, m.rect.top, m.rect.right, m.rect.bottom, m.is_primary
        ));
    }
    let app = AppState::new(config, api_key, monitors, 1.0);

    let ctx = register_and_create_window(app)?;
    let hwnd = ctx.borrow().hwnd;

    let audio_monitor = AudioEndpointMonitor::new(hwnd);
    let initial_vol = audio_monitor.current();
    let _power_monitor = PowerMonitor::register(hwnd);
    let media_ctrl = MediaController::start(hwnd);
    let _fullscreen_watcher = FullscreenWatcher::start(hwnd);
    let _ = &settings_window::active_settings_hwnd;

    {
        let mut guard = ctx.borrow_mut();
        guard.app.volume = initial_vol;
        guard.app.volume_bar_t.snap(if initial_vol.muted {
            0.0
        } else {
            initial_vol.level
        });
        guard.app.audio_endpoint = Some(audio_monitor);
        guard.app.media_ctrl = Some(media_ctrl);
        guard.app.last_tick_ms = get_tick_ms();
        let notif_on = guard.app.config.notifications_in_notch_enabled;
        guard.app.notification_monitor.set_enabled(hwnd, notif_on);
        if !guard.app.api_key.is_empty() {
            guard.app.ai_models_busy = true;
            crate::widgets::gemini::spawn_fetch_models(
                hwnd.0 as usize,
                guard.app.ai_models_mailbox.clone(),
                guard.app.api_key.clone(),
            );
        }
        if guard.app.config.check_updates_on_startup {
            crate::widgets::update_checker::spawn_check_github_updates(
                hwnd,
                crate::win32::window::shared_update_mailbox(),
                2800,
            );
        }
    }

    // Perform an initial paint immediately
    {
        let mut guard = ctx.borrow_mut();
        guard.sync_window_geometry();
        let _ = guard.app.step_frame();
        let g = &mut *guard;
        render_app(&mut g.gpu, &mut g.app);
    }

    let mut msg = MSG::default();

    loop {
        let animate = ctx.borrow().app.should_animate();

        if animate {
            let frame_start = Instant::now();
            let target_frame_dt = if ctx.borrow().app.needs_high_freq_frame() {
                Duration::from_micros(8_000) // 125Hz active physics/springs/drag/stream
            } else {
                Duration::from_millis(33) // 30Hz steady playback/clock/eyes -> low CPU
            };
            let mut quit = false;
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if quit {
                break;
            }

            {
                let mut guard = ctx.borrow_mut();
                guard.sample_cursor_for_edge_pull();
                if guard.app.step_frame() {
                    guard.sync_window_geometry();
                    let g = &mut *guard;
                    render_app(&mut g.gpu, &mut g.app);
                }
            }

            let elapsed = frame_start.elapsed();
            if elapsed < target_frame_dt && ctx.borrow().app.should_animate() {
                std::thread::sleep(target_frame_dt - elapsed);
            }
        } else {
            // Event-driven idle wait: sleeps in kernel at ~0% CPU until the next event or 1s timer tick.
            let has_msg = unsafe { GetMessageW(&mut msg, None, 0, 0).as_bool() };
            if !has_msg {
                break;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            // Flush any follow-up queued messages right away, then paint if dirty
            let mut quit = false;
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if quit {
                break;
            }

            let mut guard = ctx.borrow_mut();
            if guard.app.step_frame() {
                guard.sync_window_geometry();
                let g = &mut *guard;
                render_app(&mut g.gpu, &mut g.app);
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod visual_verify {
    use super::*;
    use std::path::PathBuf;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
    };
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNA};

    #[link(name = "user32")]
    extern "system" {
        fn PrintWindow(hwnd: HWND, hdc_blt: HDC, n_flags: u32) -> i32;
    }

    fn pump_messages(ms: u64) {
        let start = Instant::now();
        let mut msg = MSG::default();
        while start.elapsed() < Duration::from_millis(ms) {
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn capture_hwnd_png_threaded(hwnd: HWND, w: i32, h: i32, out_path: PathBuf) {
        let raw = hwnd.0 as usize;
        let handle = std::thread::spawn(move || unsafe {
            let h_win = HWND(raw as _);
            let hdc = CreateCompatibleDC(None);
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .expect("CreateDIBSection failed");
            if !bits.is_null() {
                let slice = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
                slice.fill(0xFF161A26);
            }
            let old = SelectObject(hdc, hbmp.into());
            let ok = PrintWindow(h_win, hdc, 2);
            assert!(ok != 0, "PrintWindow failed");
            SelectObject(hdc, old);
            let _ = DeleteDC(hdc);

            let png = crate::util::clipboard::encode_hbitmap_to_png(hbmp)
                .expect("encode_hbitmap_to_png failed");
            let _ = DeleteObject(hbmp.into());
            std::fs::write(&out_path, &png.bytes).expect("write PNG failed");
            println!("Saved {} ({w}x{h}, {} bytes)", out_path.display(), png.bytes.len());
        });
        while !handle.is_finished() {
            pump_messages(10);
        }
        handle.join().expect("capture thread panicked");
    }

    #[test]
    #[ignore]
    fn visual_lyrics_and_motion_showcase() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let shot_dir = std::env::temp_dir().join("nens_visual_shots");
        let _ = std::fs::create_dir_all(&shot_dir);

        let key = crate::widgets::lyrics::make_track_key("Blinding Lights", "The Weeknd");
        let track_lyrics = crate::widgets::lyrics::fetch_lrclib(
            &key,
            "Blinding Lights",
            "The Weeknd",
            "After Hours",
            200_040,
        );
        println!(
            "Fetched LRCLIB: state={:?}, synced_lines={}",
            track_lyrics.state,
            track_lyrics.lines.len()
        );
        assert_eq!(
            track_lyrics.state,
            crate::widgets::lyrics::LyricsState::Synced,
            "Expected synced lyrics from LRCLIB"
        );
        assert!(track_lyrics.lines.len() >= 10);

        let art_bytes = std::fs::read(std::env::temp_dir().join("nens_test_art.jpg")).unwrap_or_default();

        let mut cfg = crate::config::AppConfig::default();
        cfg.theme = crate::config::ThemeKind::ClassicSolidBlack;
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.lyrics_mode = true;

        let monitors = enumerate_monitors();
        let mut app = AppState::new(cfg, String::new(), monitors, 1.0);
        app.media.has_session = true;
        app.media.is_playing = true;
        app.media.title = "Blinding Lights".into();
        app.media.artist = "The Weeknd".into();
        app.media.album = "After Hours".into();
        app.media.duration_ms = 200_040;
        app.media.position_ms = 43_000;
        app.media.artwork_revision = 1;
        app.media.thumbnail_bytes = art_bytes;
        app.current_lyrics = track_lyrics;
        app.recompute_targets();

        let ctx = register_and_create_window(app).expect("register_and_create_window");
        let hwnd = ctx.borrow().hwnd;
        unsafe { let _ = ShowWindow(hwnd, SW_SHOWNA); }

        // 1. Capture Hidden -> Collapsed mid-bezel glide frame (~160ms into spring)
        {
            let mut g = ctx.borrow_mut();
            g.app.wake_collapsed();
            g.sync_window_geometry();
        }
        for _ in 0..8 {
            pump_messages(16);
            let mut g = ctx.borrow_mut();
            g.app.step_frame();
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        pump_messages(24);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("13_real_hidden_to_collapsed_glide.png"));

        // 2. Expand into Music + Split Synced Lyrics (`680x276`), settle springs, capture Apple Music Fade Mask view
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = true;
            g.app.expand_page(crate::app::CarouselPage::Music);
            g.sync_window_geometry();
        }
        for _ in 0..55 {
            pump_messages(16);
            let mut g = ctx.borrow_mut();
            g.app.step_frame();
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        pump_messages(40);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("10_real_lyrics_expanded_fade_mask.png"));

        // 3. Collapse to Floating Lyrics Pill while playing, settle pill, capture Floating Lyrics Pill
        {
            let mut g = ctx.borrow_mut();
            g.app.collapse_to_pill();
            g.sync_window_geometry();
        }
        for _ in 0..50 {
            pump_messages(16);
            let mut g = ctx.borrow_mut();
            g.app.step_frame();
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        pump_messages(40);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("11_real_floating_lyrics_pill.png"));

        // 4. Advance playback timeline to trigger next lyric line swap and capture mid-transition upward glide + width morph!
        {
            let mut g = ctx.borrow_mut();
            let next_pos = g
                .app
                .lyric_active_idx
                .and_then(|idx| g.app.current_lyrics.lines.get(idx + 1))
                .map(|l| l.time_ms + 120)
                .unwrap_or(52_000);
            g.app.media.position_ms = next_pos;
            g.app.media.last_updated_filetime = 0;
        }
        for _ in 0..7 {
            pump_messages(16);
            let mut g = ctx.borrow_mut();
            g.app.step_frame();
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        pump_messages(24);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("12_real_floating_lyrics_swap_midframe.png"));

        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
        }
        pump_messages(20);
        drop(ctx);
        clear_tls_context();
        unsafe {
            OleUninitialize();
        }
    }

    #[test]
    #[ignore]
    fn visual_pass8_full_showcase() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let shot_dir = std::env::temp_dir().join("nens_visual_shots");
        let _ = std::fs::create_dir_all(&shot_dir);

        let art_path = std::env::temp_dir().join("nens_test_art.jpg");
        let art_bytes = std::fs::read(&art_path).unwrap_or_default();

        let mut cfg = crate::config::AppConfig::default();
        cfg.theme = crate::config::ThemeKind::ClassicSolidBlack;
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.lyrics_mode = true;
        cfg.top_edge_hint = true;

        let monitors = enumerate_monitors();
        let mut app = AppState::new(cfg, "TEST_DUMMY_API_KEY".into(), monitors, 1.0);
        app.media.has_session = true;
        app.media.is_playing = true;
        app.media.app_id = "Spotify.exe".into();
        app.media.title = "Blinding Lights".into();
        app.media.artist = "The Weeknd".into();
        app.media.album = "After Hours".into();
        app.media.duration_ms = 200_040;
        app.media.position_ms = 43_000;
        app.media.artwork_revision = 1;
        app.media.thumbnail_bytes = art_bytes;

        // Provide realistic synced lyrics including a long multi-line lyric line to verify wrapping
        app.current_lyrics = crate::widgets::lyrics::TrackLyrics {
            key: "blinding_lights".into(),
            state: crate::widgets::lyrics::LyricsState::Synced,
            lines: vec![
                crate::widgets::lyrics::LrcLine { time_ms: 35_000, text: "I look around and Sin City's cold and empty".into() },
                crate::widgets::lyrics::LrcLine { time_ms: 42_000, text: "No one's around to judge me, I can't see clearly when you're gone — long lyric test wrapping cleanly across lines".into() },
                crate::widgets::lyrics::LrcLine { time_ms: 49_000, text: "I said, ooh, I'm blinded by the lights".into() },
                crate::widgets::lyrics::LrcLine { time_ms: 56_000, text: "No, I can't sleep until I feel your touch".into() },
            ],
            plain_lines: vec![],
        };

        // Preload Shelf with image file to test WIC scaled thumbnail + hover actions
        app.shelf.items = vec![crate::widgets::shelf::ShelfEntry::from_path(art_path.clone())];

        // Preload Ask AI with rich Markdown, code block Copy button, Arabic RTL, metadata footer, and saved history chats
        let ai_ans = "# Quick Summary\n- Native **Direct2D** & **WinUI3** glass\n```rust\nfn notch_fps() -> u32 { 120 }\n```\nمرحبا بك في **القاهرة**، هذه تجربة للكتابة العربية!";
        app.config.ai_web_search = true;
        app.config.cached_ai_models = vec![
            "gemini-4-neon".into(),
            "gemini-4-carbon".into(),
            "gemini-4-hydrogen".into(),
            "gemini-4-argon".into(),
            "gemini-3.8-flash".into(),
            "gemini-3.6-flash".into(),
            "gemini-3.5-flash-lite".into(),
            "gemini-3.1-pro-preview".into(),
            "gemini-2.5-flash".into(),
            "gemini-2.5-flash-lite".into(),
            "gemini-2.0-flash".into(),
        ];
        app.ai_attachments.push(crate::widgets::gemini::UniversalAttachment {
            id: 501,
            label: "spec.pdf".into(),
            mime_type: "application/pdf".into(),
            kind: crate::widgets::gemini::AttachmentKind::Document,
            bytes: vec![1, 2, 3, 4],
            text_content: String::new(),
            size_bytes: 420_000,
        });
        app.ai_attachments.push(crate::widgets::gemini::UniversalAttachment {
            id: 502,
            label: "main.rs".into(),
            mime_type: "text/plain".into(),
            kind: crate::widgets::gemini::AttachmentKind::TextCode,
            bytes: vec![],
            text_content: "fn main() {}".into(),
            size_bytes: 1200,
        });
        app.ai_history.push_back(crate::widgets::gemini::AiTurn {
            prompt: "Summarize MyNotch in Rust + greet me in Arabic".into(),
            attachment_labels: vec!["notes.md".into()],
            has_image: false,
            has_voice: false,
            response: Some(Ok(ai_ans.to_string())),
            model_used: "gemini-4-neon".into(),
            fallback_from: None,
            web_grounded: true,
            latency_ms: Some(1280),
            input_tokens: Some(412),
            output_tokens: Some(285),
            sources: vec![("Google AI".into(), "https://ai.google.dev".into())],
        });
        app.refresh_ai_code_snippets();
        app.ai_saved_chats.push(crate::widgets::gemini::SavedAiChat {
            id: 999,
            title: "Summarize MyNotch architecture".into(),
            timestamp_label: "11:42 PM".into(),
            turns: app.ai_history.iter().cloned().collect(),
        });

        // Preload Clipboard History with pinned image + text item for Pinning & Quick Look showcase
        app.clipboard_history.items.push_front(crate::widgets::clipboard_history::ClipboardEntry {
            id: 778,
            preview: "SELECT * FROM telemetry WHERE idle_cpu < 0.5;".into(),
            time_label: "11:44 PM".into(),
            pinned: false,
            created_epoch_secs: 0,
            url_meta: None,
            cached_smart_kind: Default::default(),
            payload: crate::widgets::clipboard_history::ClipboardPayload::Text(
                "// Native Rust Quick Look Text/Code Preview\nfn measure_idle_cpu() -> f32 {\n    0.0 // 0% CPU when hidden/idle\n}\n\nArabic greeting sample: أهلاً بك في Nens"
                    .into(),
            ),
        });
        if let Ok(art_for_clip) = std::fs::read(&art_path) {
            app.clipboard_history.items.push_front(crate::widgets::clipboard_history::ClipboardEntry {
                id: 777,
                preview: "AlbumArtwork_360x360.jpg".into(),
                time_label: "11:43 PM".into(),
                pinned: true,
                created_epoch_secs: 0,
                url_meta: None,
                cached_smart_kind: Default::default(),
                payload: crate::widgets::clipboard_history::ClipboardPayload::Image(
                    crate::widgets::gemini::ImageAttachment {
                        bytes: art_for_clip,
                        mime_type: "image/jpeg".into(),
                        label: "AlbumArtwork.jpg".into(),
                        width: 360,
                        height: 360,
                    },
                ),
            });
            app.selected_clip_id = Some(777);
        }
        app.config.show_system_monitor = true;
        app.privacy.camera_active = true;
        app.privacy.mic_active = true;
        app.system_stats = Some(crate::widgets::hud_monitors::SystemStats {
            cpu_tenths: 2,
            ram_mb: 24,
            net_down_bps: 245_760,
            net_up_bps: 38_912,
            ..Default::default()
        });

        let ctx = register_and_create_window(app).expect("register_and_create_window");
        let hwnd = ctx.borrow().hwnd;
        unsafe { let _ = ShowWindow(hwnd, SW_SHOWNA); }

        let settle_frames = |n: usize| {
            for _ in 0..n {
                pump_messages(16);
                let mut g = ctx.borrow_mut();
                g.app.step_frame();
                g.sync_window_geometry();
                let gr = &mut *g;
                render_app(&mut gr.gpu, &mut gr.app);
            }
            pump_messages(24);
        };

        // Shot 20: Music + Split Lyrics (Volume bar visible, Speech-bubble icon, Spotify badge, wrapped lyrics)
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = true;
            g.app.expand_page(crate::app::CarouselPage::Music);
            g.sync_window_geometry();
        }
        settle_frames(55);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("20_music_lyrics_volume_badge.png"));

        // Shot 21: Ask AI with Markdown (Headings, Bold, Bullet, Code Block Copy, Arabic RTL)
        {
            let mut g = ctx.borrow_mut();
            g.app.expand_page(crate::app::CarouselPage::Ai);
            g.app.page_pos.snap(2.0);
            g.sync_window_geometry();
        }
        settle_frames(55);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("21_ask_ai_markdown_rtl.png"));

        // Shot 22: Ask AI with Model Switcher popover open
        {
            let mut g = ctx.borrow_mut();
            g.app.ai_show_model_menu = true;
            g.app.dirty = true;
        }
        settle_frames(6);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("22_ai_model_switcher_popover.png"));

        // Shot 23: Shelf thumbnails + simulated cursor hover over card #0 to reveal Open / Copy / Remove
        {
            let mut g = ctx.borrow_mut();
            g.app.ai_show_model_menu = false;
            g.app.expand_page(crate::app::CarouselPage::Shelf);
            g.app.page_pos.snap(1.0);
            g.app.mouse_inside_notch = true;
            g.sync_window_geometry();
        }
        settle_frames(50);
        {
            let mut g = ctx.borrow_mut();
            let bounds = g.app.last_pill_bounds;
            g.app.cursor_pos = (bounds.0 + 90.0, 96.0);
            g.app.dirty = true;
        }
        settle_frames(4);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("23_shelf_thumbnails_hover.png"));

        // Shot 23b / 29 / 33: Shelf -> Clipboard Pinning + Quick Look Image & Text Lightbox overlays
        {
            let mut g = ctx.borrow_mut();
            g.app.shelf_mode = crate::app::ShelfMode::Clipboard;
            g.app.dirty = true;
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle_frames(12);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("31_clipboard_pinned_items.png"));
        {
            let mut g = ctx.borrow_mut();
            g.app.open_lightbox(hwnd, crate::app::LightboxTarget::Clipboard(777));
            g.sync_window_geometry();
        }
        settle_frames(38);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("29_clipboard_image_lightbox.png"));
        {
            let mut g = ctx.borrow_mut();
            g.app.open_lightbox(hwnd, crate::app::LightboxTarget::Clipboard(778));
            g.sync_window_geometry();
        }
        settle_frames(38);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("33_quick_look_text.png"));
        {
            let mut g = ctx.borrow_mut();
            g.app.close_lightbox();
            g.app.last_lightbox_target = None;
            g.app.lightbox_t.snap(0.0);
            g.app.shelf_mode = crate::app::ShelfMode::Files;
            g.app.recompute_targets();
        }

        // Shot 24: Infinite Loop Carousel mid-wrap transition (Prayer -> Music across wrap boundary)
        {
            let mut g = ctx.borrow_mut();
            g.app.expand_page(crate::app::CarouselPage::Prayer);
            g.app.page_pos.snap(3.0);
            g.app.execute_action(hwnd, crate::app::UiAction::NextPage);
            g.app.page_pos.snap(3.45);
            g.sync_window_geometry();
        }
        settle_frames(1);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("24_carousel_infinite_wrap_midframe.png"));

        // Shot 32: Compact Pill with Privacy Dots + Device Connection HUD
        {
            let mut g = ctx.borrow_mut();
            g.app.collapse_to_pill();
            g.app.device_event = Some(crate::widgets::hud_monitors::DeviceEventInfo {
                kind: crate::widgets::hud_monitors::DeviceKind::Bluetooth,
                name: "AirPods Pro 2".into(),
                connected: true,
                battery_pct: Some(92),
                charging: false,
            });
            g.app.show_hud(crate::app::HudKind::DeviceEvent, 3000);
            g.sync_window_geometry();
        }
        settle_frames(35);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("32_device_connection_hud.png"));

        // Shot 25: Liquid Glassy Droplet transition mid-stretch frame
        {
            let mut g = ctx.borrow_mut();
            g.app.collapse_to_pill();
            g.app.droplet_stretch.snap(0.75);
            g.app.droplet_y_scale.snap(1.32);
            g.app.visibility_t.snap(0.72);
            g.app.pill_w.snap(96.0);
            g.app.pill_h.snap(48.0);
            g.app.bottom_r.snap(26.0);
            g.app.dirty = true;
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        pump_messages(20);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("25_droplet_monitor_transition.png"));

        // Shot 26: Top-Edge 2px Bezel Hint when Hidden
        {
            let mut g = ctx.borrow_mut();
            g.app.droplet_stretch.snap(0.0);
            g.app.droplet_y_scale.snap(1.0);
            g.app.hide_offscreen_at(crate::app::get_tick_ms());
            g.app.visibility_t.snap(0.0);
            g.app.dirty = true;
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        pump_messages(20);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("26_top_edge_hint_hidden.png"));

        // Shot 27 & 28: Dark Mode Settings Studio (Appearance & Display sections)
        {
            let g = ctx.borrow();
            settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                settings_window::SettingsSection::Appearance,
            );
        }
        pump_messages(120);
        if let Some(shwnd) = settings_window::active_settings_hwnd() {
            let mut wr = windows::Win32::Foundation::RECT::default();
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(shwnd, &mut wr);
            }
            let sw = (wr.right - wr.left).max(850);
            let sh = (wr.bottom - wr.top).max(570);
            capture_hwnd_png_threaded(shwnd, sw, sh, shot_dir.join("27_settings_appearance_studio.png"));
            {
                let g = ctx.borrow();
                settings_window::open_or_focus(
                    hwnd,
                    &g.app.config,
                    &g.app.api_key,
                    &g.app.monitors,
                    settings_window::SettingsSection::DisplayAutoHide,
                );
            }
            pump_messages(100);
            capture_hwnd_png_threaded(shwnd, sw, sh, shot_dir.join("28_settings_display_studio.png"));
            {
                let g = ctx.borrow();
                settings_window::open_or_focus(
                    hwnd,
                    &g.app.config,
                    &g.app.api_key,
                    &g.app.monitors,
                    settings_window::SettingsSection::Ai,
                );
            }
            pump_messages(100);
            capture_hwnd_png_threaded(shwnd, sw, sh, shot_dir.join("30_settings_ai_custom_studio.png"));
            {
                let g = ctx.borrow();
                settings_window::open_or_focus(
                    hwnd,
                    &g.app.config,
                    &g.app.api_key,
                    &g.app.monitors,
                    settings_window::SettingsSection::HudPopups,
                );
            }
            pump_messages(100);
            capture_hwnd_png_threaded(shwnd, sw, sh, shot_dir.join("34_settings_hud_studio.png"));
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(shwnd);
            }
            pump_messages(20);
        }

        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
        }
        pump_messages(20);
        drop(ctx);
        clear_tls_context();
        unsafe {
            OleUninitialize();
        }
    }

    #[test]
    #[ignore]
    fn visual_upgrade_v2_showcase() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let shot_dir = std::env::temp_dir().join("nens_visual_v2");
        let _ = std::fs::create_dir_all(&shot_dir);

        let art_path = std::env::temp_dir().join("nens_test_art.jpg");
        let art_bytes = std::fs::read(&art_path).unwrap_or_default();

        let mut cfg = crate::config::AppConfig::default();
        cfg.theme = crate::config::ThemeKind::ClassicSolidBlack;
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.lyrics_mode = false;
        cfg.top_edge_hint = true;
        cfg.mascot_eyes_enabled = true;
        cfg.show_system_monitor = true;
        cfg.show_network_in_monitor = true;
        cfg.notifications_in_notch_enabled = true;
        cfg.process_monitor_enabled = true;
        cfg.prayer.reminders_enabled = false;

        let monitors = enumerate_monitors();
        let mut app = AppState::new(cfg, "TEST_DUMMY_API_KEY".into(), monitors, 1.0);
        app.media.has_session = true;
        app.media.is_playing = true;
        app.media.app_id = "Spotify.exe".into();
        app.media.title = "Midnight City".into();
        app.media.artist = "M83".into();
        app.media.album = "Hurry Up, We're Dreaming".into();
        app.media.duration_ms = 243_000;
        app.media.position_ms = 84_000;
        app.media.artwork_revision = 1;
        app.media.thumbnail_bytes = art_bytes;
        app.spectrum = [0.72, 0.94, 0.61, 0.85, 0.48];
        app.system_stats = Some(crate::widgets::hud_monitors::SystemStats {
            cpu_tenths: 1,
            ram_mb: 22,
            net_down_bps: 312_400,
            net_up_bps: 42_100,
            ..Default::default()
        });

        app.hud_kind = None;

        let ctx = register_and_create_window(app).expect("register_and_create_window");
        let hwnd = ctx.borrow().hwnd;
        unsafe { let _ = ShowWindow(hwnd, SW_SHOWNA); }

        let settle_frames = |n: usize| {
            for _ in 0..n {
                pump_messages(16);
                let mut g = ctx.borrow_mut();
                g.app.step_frame();
                g.sync_window_geometry();
                let gr = &mut *g;
                render_app(&mut gr.gpu, &mut gr.app);
            }
            pump_messages(24);
        };

        // 1. Collapsed Pill: Pure Liquid Glass + Music + Dual Live Activities Split Pill (`cargo build` bubble)
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = false;
            g.app.wake_collapsed();
            g.app.process_monitor.active = Some((
                crate::widgets::process_monitor::TrackedProcKind::CargoBuild,
                crate::app::get_tick_ms().saturating_sub(14_000),
            ));
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle_frames(45);
        capture_hwnd_png_threaded(
            hwnd,
            1120,
            540,
            shot_dir.join("01_collapsed_liquid_glass_dual_split_eyes.png"),
        );

        // 1b. Collapsed Pill (No Music): Cute Living Mascot Eyes + Gaze Tracking
        {
            let mut g = ctx.borrow_mut();
            g.app.process_monitor.active = None;
            g.app.config.process_monitor_enabled = false;
            g.app.media.has_session = false;
            g.app.cursor_glow_x = 610.0;
            g.app.cursor_glow_y = 22.0;
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle_frames(40);
        capture_hwnd_png_threaded(
            hwnd,
            1120,
            540,
            shot_dir.join("01b_collapsed_mascot_eyes_idle.png"),
        );

        // 1c. Standalone Eyes-Only Peek Mode (Playful Wink, ZERO extra text)
        {
            let mut g = ctx.borrow_mut();
            let now = crate::app::get_tick_ms();
            g.app.trigger_eyes_peek(now);
            g.app.mascot_eyes.current_expression = 3;
            g.app.mascot_eyes.expression_timer_ms = now + 5000;
            g.app.mascot_eyes.wink_t = 1.0;
            g.app.mascot_eyes.wink_right = true;
            g.app.mascot_eyes.sleep_t.snap(0.0);
            g.app.mascot_eyes.gaze_x.snap(0.35);
            g.app.mascot_eyes.gaze_y.snap(-0.15);
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle_frames(35);
        capture_hwnd_png_threaded(
            hwnd,
            1120,
            540,
            shot_dir.join("01c_eyes_only_peek_wink.png"),
        );

        // Restore music & process monitor for subsequent shots
        {
            let mut g = ctx.borrow_mut();
            g.app.config.process_monitor_enabled = true;
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
        }

        // 2. Collapsed Pill: Live Windows Notification Pill
        {
            let mut g = ctx.borrow_mut();
            g.app.process_monitor.active = None;
            g.app.active_notification = Some(crate::widgets::notifications::NotchNotification {
                id: 1,
                app_name: "WhatsApp".into(),
                title: "Sarah".into(),
                body: "Just pushed the build — grabbing coffee now!".into(),
                received_tick_ms: crate::app::get_tick_ms(),
            });
            g.app.notif_expires_ms = crate::app::get_tick_ms() + 10_000;
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle_frames(35);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("02_collapsed_notification_pill.png"));

        // 3. Collapsed Pill: Classic Solid Black for comparison
        {
            let mut g = ctx.borrow_mut();
            g.app.active_notification = None;
            g.app.rec_state.active = true;
            g.app.rec_state.format_label = "GIF".into();
            g.app.rec_state.elapsed_secs = 14.0;
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle_frames(45);
        capture_hwnd_png_threaded(
            hwnd,
            1120,
            540,
            shot_dir.join("03_collapsed_solid_black_rec_split.png"),
        );

        // 4. Expanded Music (Exact Clean Media Layout + Classic Solid Black + Mascot Eyes + Monitor Pill)
        {
            let mut g = ctx.borrow_mut();
            g.app.rec_state.active = false;
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.pinned = true;
            g.app.mouse_inside_notch = true;
            g.app.hovered = true;
            g.app.cursor_glow_x = 410.0;
            g.app.cursor_glow_y = 65.0;
            g.app.cursor_glow_t.snap(1.0);
            g.app.expand_page(crate::app::CarouselPage::Music);
            g.app.page_pos.snap(0.0);
            g.sync_window_geometry();
        }
        settle_frames(55);
        capture_hwnd_png_threaded(
            hwnd,
            1120,
            540,
            shot_dir.join("04_music_liquid_glass_clean_layout.png"),
        );

        // 5. Expanded Music: Bottom Hover -> Floating Icon Dock Pill + Open Volume Popover Slider
        {
            let mut g = ctx.borrow_mut();
            g.app.dock_hover = true;
            g.app.vol_popover_open = true;
            g.app.vol_popover_hover = true;
            g.app.cursor_glow_x = 560.0;
            g.app.cursor_glow_y = 205.0;
            g.app.dirty = true;
        }
        settle_frames(35);
        capture_hwnd_png_threaded(
            hwnd,
            1120,
            540,
            shot_dir.join("05_music_dock_hover_and_volume_popover.png"),
        );

        // 5b. Expanded Music: Classic Solid Black + Live Waveform
        {
            let mut g = ctx.borrow_mut();
            g.app.dock_hover = false;
            g.app.vol_popover_open = false;
            g.app.vol_popover_hover = false;
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.media.is_playing = true;
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle_frames(45);
        capture_hwnd_png_threaded(
            hwnd,
            1120,
            540,
            shot_dir.join("05b_music_modern_immersive.png"),
        );

        // 5c. Expanded Music: Split Lyrics + Seamless Morphed Bottom Icons
        {
            let mut g = ctx.borrow_mut();
            g.app.config.lyrics_mode = true;
            g.app.dock_hover = true;
            g.app.current_lyrics = crate::widgets::lyrics::TrackLyrics {
                key: crate::widgets::lyrics::make_track_key("Midnight City", "M83"),
                state: crate::widgets::lyrics::LyricsState::Synced,
                lines: vec![
                    crate::widgets::lyrics::LrcLine { time_ms: 40_000, text: "Waiting in a car".into() },
                    crate::widgets::lyrics::LrcLine { time_ms: 82_000, text: "Waiting for a ride in the dark".into() },
                    crate::widgets::lyrics::LrcLine { time_ms: 92_000, text: "The night city grows".into() },
                ],
                plain_lines: vec![],
            };
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle_frames(45);
        capture_hwnd_png_threaded(
            hwnd,
            1120,
            540,
            shot_dir.join("05c_music_immersive_lyrics_seamless_dock.png"),
        );

        // 6. Expanded Music: Classic Solid Black + Paused Living Album Art (scaled ~0.92 & dimmed glow)
        {
            let mut g = ctx.borrow_mut();
            g.app.config.lyrics_mode = false;
            g.app.dock_hover = false;
            g.app.vol_popover_open = false;
            g.app.vol_popover_hover = false;
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.media.is_playing = false;
            g.app.dirty = true;
        }
        settle_frames(40);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("06_music_solid_black_paused.png"));

        // 7. Expanded Record Page
        {
            let mut g = ctx.borrow_mut();
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.media.is_playing = true;
            g.app.expand_page(crate::app::CarouselPage::Record);
            g.app.page_pos.snap(5.0);
            g.sync_window_geometry();
        }
        settle_frames(50);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("07_studio_focus_sounds_recorder.png"));

        // 8. Expanded Webcam Mirror Page
        {
            let mut g = ctx.borrow_mut();
            g.app.expand_page(crate::app::CarouselPage::Mirror);
            g.app.page_pos.snap(6.0);
            g.sync_window_geometry();
        }
        settle_frames(45);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("08_webcam_mirror_page.png"));

        // 9. Dark Mode Settings Studio: Appearance, Pages Manager, HUD & Popups
        {
            let g = ctx.borrow();
            settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                settings_window::SettingsSection::Appearance,
            );
        }
        pump_messages(120);
        if let Some(shwnd) = settings_window::active_settings_hwnd() {
            let mut wr = windows::Win32::Foundation::RECT::default();
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(shwnd, &mut wr);
            }
            let sw = (wr.right - wr.left).max(850);
            let sh = (wr.bottom - wr.top).max(570);
            capture_hwnd_png_threaded(shwnd, sw, sh, shot_dir.join("09_settings_appearance.png"));

            {
                let g = ctx.borrow();
                settings_window::open_or_focus(
                    hwnd,
                    &g.app.config,
                    &g.app.api_key,
                    &g.app.monitors,
                    settings_window::SettingsSection::Pages,
                );
            }
            pump_messages(120);
            capture_hwnd_png_threaded(shwnd, sw, sh, shot_dir.join("10_settings_pages_manager.png"));

            {
                let g = ctx.borrow();
                settings_window::open_or_focus(
                    hwnd,
                    &g.app.config,
                    &g.app.api_key,
                    &g.app.monitors,
                    settings_window::SettingsSection::HudPopups,
                );
            }
            pump_messages(120);
            capture_hwnd_png_threaded(shwnd, sw, sh, shot_dir.join("11_settings_hud_popups.png"));

            {
                let g = ctx.borrow();
                settings_window::open_or_focus(
                    hwnd,
                    &g.app.config,
                    &g.app.api_key,
                    &g.app.monitors,
                    settings_window::SettingsSection::DisplayAutoHide,
                );
            }
            pump_messages(120);
            capture_hwnd_png_threaded(shwnd, sw, sh, shot_dir.join("12_settings_display_layout.png"));

            {
                let g = ctx.borrow();
                settings_window::open_or_focus(
                    hwnd,
                    &g.app.config,
                    &g.app.api_key,
                    &g.app.monitors,
                    settings_window::SettingsSection::MusicLyrics,
                );
            }
            pump_messages(120);
            capture_hwnd_png_threaded(shwnd, sw, sh, shot_dir.join("13_settings_music_focus.png"));

            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(shwnd);
            }
            pump_messages(20);
        }

        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
        }
        pump_messages(20);
        drop(ctx);
        clear_tls_context();
        unsafe {
            OleUninitialize();
        }
    }

    #[test]
    #[ignore]
    fn visual_v3_verification() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let shot_dir = std::env::temp_dir().join("nens_visual_v3");
        let _ = std::fs::create_dir_all(&shot_dir);

        let art_path = std::env::temp_dir().join("nens_test_art.jpg");
        let art_bytes = std::fs::read(&art_path).unwrap_or_default();

        let mut cfg = crate::config::AppConfig::default();
        cfg.theme = crate::config::ThemeKind::ClassicSolidBlack;
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.lyrics_mode = false;
        cfg.prayer.reminders_enabled = false;
        cfg.recorder.resolution = crate::config::RecResolution::R480p;
        cfg.recorder.fps = crate::config::RecFps::Fps30;
        cfg.recorder.show_cursor = true;
        cfg.recorder.record_system_audio = true;
        cfg.recorder.exclude_notch = true;

        let monitors = enumerate_monitors();
        let mut app = AppState::new(cfg, "TEST_DUMMY_API_KEY".into(), monitors, 1.0);
        app.media.has_session = true;
        app.media.is_playing = true;
        app.media.app_id = "Spotify.exe".into();
        app.media.title = "Midnight City".into();
        app.media.artist = "M83".into();
        app.media.duration_ms = 243_000;
        app.media.position_ms = 84_000;
        app.media.artwork_revision = 1;
        app.media.thumbnail_bytes = art_bytes;
        app.spectrum = [0.72, 0.94, 0.61, 0.85, 0.48];
        app.hud_kind = None;

        let ctx = register_and_create_window(app).expect("register_and_create_window");
        let hwnd = ctx.borrow().hwnd;
        unsafe { let _ = ShowWindow(hwnd, SW_SHOWNA); }

        let settle = |n: usize| {
            for _ in 0..n {
                pump_messages(16);
                let mut g = ctx.borrow_mut();
                g.app.step_frame();
                g.sync_window_geometry();
                let gr = &mut *g;
                render_app(&mut gr.gpu, &mut gr.app);
            }
            pump_messages(24);
        };

        // 1. Track Change Toast Pill
        {
            let mut g = ctx.borrow_mut();
            g.app.hide_offscreen_at(crate::app::get_tick_ms());
            g.app.show_hud(crate::app::HudKind::TrackChange, 5000);
            g.sync_window_geometry();
        }
        settle(45);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("07_track_change_toast.png"));

        // 2. Daily Glance Welcome Pill
        {
            let mut g = ctx.borrow_mut();
            g.app.show_hud(crate::app::HudKind::DailyGlance, 5000);
            g.sync_window_geometry();
        }
        settle(45);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("08_daily_glance_pill.png"));

        // 3. Recorder Countdown Pill + Active Recording Pill
        {
            let mut g = ctx.borrow_mut();
            g.app.hud_kind = None;
            g.app.rec_countdown_until_ms = Some(crate::app::get_tick_ms() + 2400);
            g.app.wake_collapsed();
            g.sync_window_geometry();
        }
        settle(35);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("03_recorder_countdown_pill.png"));
        {
            let mut g = ctx.borrow_mut();
            g.app.rec_countdown_until_ms = None;
            g.app.rec_state.active = true;
            g.app.rec_state.format_label = "MP4".into();
            g.app.rec_state.elapsed_secs = 14.0;
            g.app.media.is_playing = false;
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(40);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("04_recorder_active_pill.png"));

        // Functional live 1.3s 480p MP4 screen recording test + Shelf drop verification
        {
            let mon = ctx.borrow().app.active_monitor().rect;
            let opts = crate::widgets::screen_recorder::RecordJobOptions::from_config(
                mon.left,
                mon.top,
                (mon.right - mon.left).min(1920),
                (mon.bottom - mon.top).min(1080),
                &ctx.borrow().app.config.recorder,
            );
            ctx.borrow_mut().app.rec_state.active = false;
            ctx.borrow_mut().app.screen_recorder.start_with_options(hwnd, opts);
        }
        for _ in 0..80 {
            pump_messages(18);
        }
        ctx.borrow_mut().app.screen_recorder.stop();
        for _ in 0..8 {
            pump_messages(25);
            let done = ctx
                .borrow()
                .app
                .screen_recorder
                .state
                .lock()
                .map(|s| !s.active)
                .unwrap_or(true);
            if done {
                break;
            }
        }
        pump_messages(30);
        // WM_APP_REC_DONE may already consume `completed_path` and auto-drop it onto Shelf at index 0
        let shelf_added = ctx
            .borrow()
            .app
            .shelf
            .items
            .iter()
            .find(|it| {
                it.path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .starts_with("MyNotch_Rec_")
                    && it.path.exists()
            })
            .map(|it| it.path.clone());
        let recorded_path = ctx
            .borrow_mut()
            .app
            .screen_recorder
            .state
            .lock()
            .ok()
            .and_then(|mut s| s.completed_path.take())
            .or(shelf_added)
            .expect("Expected real 480p MP4 recording file to finish and auto-drop onto Shelf");
        let rec_meta = std::fs::metadata(&recorded_path).expect("recording file exists");
        assert!(rec_meta.len() > 2048, "MP4 too small: {}", rec_meta.len());
        println!("[verify_v3] Real 480p MP4 captured: {} ({} bytes)", recorded_path.display(), rec_meta.len());
        ctx.borrow_mut().app.shelf.items.retain(|it| it.path != recorded_path && it.path.exists());
        ctx.borrow().app.shelf.save();
        let _ = std::fs::remove_file(&recorded_path);

        // 4. Redesigned Prayer Times Tab (Zero Solar Arc, Hijri + Qibla + Vertical Schedule)
        {
            let mut g = ctx.borrow_mut();
            g.app.rec_state.active = false;
            g.app.status_toast = None;
            g.app.pinned = true;
            g.app.expand_page(crate::app::CarouselPage::Prayer);
            g.app.page_pos.snap(3.0);
            g.sync_window_geometry();
        }
        settle(50);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("01_prayer_redesigned.png"));

        // 5. Modern Bouncy Record Panel
        {
            let mut g = ctx.borrow_mut();
            g.app.expand_page(crate::app::CarouselPage::Record);
            g.app.page_pos.snap(5.0);
            g.sync_window_geometry();
        }
        settle(50);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("02_studio_recorder_panel.png"));

        // 6. AI Math Rendering + Arabic/English + TTS Animated Equalizer
        {
            let mut g = ctx.borrow_mut();
            g.app.ai_history.clear();
            g.app.ai_history.push_back(crate::widgets::gemini::AiTurn {
                prompt: "Explain quadratic roots & Euler's identity cleanly".into(),
                attachment_labels: vec![],
                has_image: false,
                has_voice: false,
                response: Some(Ok(
                    "For $a x^2 + b x + c = 0$, the solutions follow:\n$$x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}$$\nAnd Euler's identity relates $e^{i\\pi} + 1 = 0$ where $\\theta \\in \\mathbb{R}$. المعادلة واضحة ومبسطة.".into()
                )),
                model_used: "gemini-4-neon".into(),
                fallback_from: None,
                web_grounded: false,
                latency_ms: Some(410),
                input_tokens: Some(24),
                output_tokens: Some(48),
                sources: vec![],
            });
            g.app.tts_state = crate::widgets::tts::TtsPlaybackState {
                turn_idx: Some(0),
                loading: false,
                playing: true,
                paused: false,
                bars: [0.48, 0.92, 0.65, 0.82],
                last_error: None,
            };
            g.app.expand_page(crate::app::CarouselPage::Ai);
            g.app.page_pos.snap(2.0);
            g.sync_window_geometry();
        }
        settle(50);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("05_ai_math_and_tts.png"));

        // 7. Smart Clipboard Intelligence (Color Swatch, Math, Unit, YouTube URL, JSON)
        {
            let mut g = ctx.borrow_mut();
            g.app.clipboard_history.items.clear();
            for (cid, txt, pin) in [
                (101u64, "#3B82F6", true),
                (102, "125 * 48", false),
                (103, "200 km to miles", false),
                (104, "https://www.youtube.com/watch?v=dQw4w9WgXcQ", false),
                (105, r#"{"app":"MyNotch","fps":60,"ok":true}"#, false),
            ] {
                g.app.clipboard_history.items.push_back(crate::widgets::clipboard_history::ClipboardEntry {
                    id: cid,
                    payload: crate::widgets::clipboard_history::ClipboardPayload::Text(txt.into()),
                    time_label: "5:30 PM".into(),
                    preview: txt.into(),
                    pinned: pin,
                    created_epoch_secs: 0,
                    url_meta: None,
                    cached_smart_kind: Default::default(),
                });
            }
            g.app.shelf_mode = crate::app::ShelfMode::Clipboard;
            g.app.expand_page(crate::app::CarouselPage::Shelf);
            g.app.page_pos.snap(1.0);
            g.sync_window_geometry();
        }
        settle(50);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("06_clipboard_smart_chips.png"));

        // 8. Theme Presets: Classic Solid Black
        {
            let mut g = ctx.borrow_mut();
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.expand_page(crate::app::CarouselPage::Prayer);
            g.app.page_pos.snap(3.0);
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(45);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("09_theme_frosted_aurora.png"));

        {
            let mut g = ctx.borrow_mut();
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(45);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("10_theme_warm_night_amber.png"));

        {
            let mut g = ctx.borrow_mut();
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(45);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("11_theme_adaptive_bright_backdrop.png"));

        // 9. Settings Studio New Tabs
        {
            let g = ctx.borrow();
            settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                settings_window::SettingsSection::Appearance,
            );
        }
        pump_messages(100);
        if let Some(shwnd) = settings_window::active_settings_hwnd() {
            capture_hwnd_png_threaded(shwnd, 850, 570, shot_dir.join("12_settings_appearance_themes.png"));
            {
                let g = ctx.borrow();
                settings_window::open_or_focus(
                    hwnd,
                    &g.app.config,
                    &g.app.api_key,
                    &g.app.monitors,
                    settings_window::SettingsSection::ShelfClipboard,
                );
            }
            pump_messages(100);
            capture_hwnd_png_threaded(shwnd, 850, 570, shot_dir.join("13_settings_clipboard_recorder.png"));
            unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(shwnd); }
            pump_messages(20);
        }

        unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd); }
        pump_messages(20);
        drop(ctx);
        clear_tls_context();
        unsafe { OleUninitialize(); }
    }

    #[test]
    #[ignore]
    fn visual_v4_apple_overhaul() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let shot_dir = std::env::temp_dir().join("nens_visual_v4");
        let _ = std::fs::create_dir_all(&shot_dir);

        let mut cfg = crate::config::AppConfig::default();
        cfg.theme = crate::config::ThemeKind::ClassicSolidBlack;
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.daily_glance_enabled = false;
        cfg.mascot_eyes_enabled = true;
        cfg.mascot_peek_enabled = true;
        cfg.lyrics_mode = false;
        cfg.recorder.resolution = crate::config::RecResolution::R720p;

        let monitors = enumerate_monitors();
        let app = AppState::new(cfg, String::new(), monitors, 1.0);
        let ctx = register_and_create_window(app).expect("window init failed");
        let hwnd = ctx.borrow().hwnd;
        unsafe { let _ = ShowWindow(hwnd, SW_SHOWNA); }

        let settle = |steps: usize| {
            for _ in 0..steps {
                let mut g = ctx.borrow_mut();
                let _ = g.app.step_frame();
                g.sync_window_geometry();
                let gr = &mut *g;
                render_app(&mut gr.gpu, &mut gr.app);
                drop(g);
                pump_messages(10);
            }
        };

        // 1. Arabic RTL Prayer Times Redesign (Sakkal Majalla + Segoe UI Variable RTL)
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = true;
            g.app.expand_page(crate::app::CarouselPage::Prayer);
            g.app.page_pos.snap(3.0);
            g.sync_window_geometry();
        }
        settle(55);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("01_prayer_arabic_rtl.png"));

        // 2. Music Player with Inline Morphing Apple Volume Capsule
        {
            let mut g = ctx.borrow_mut();
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
            g.app.media.title = "Midnight City".into();
            g.app.media.artist = "M83 · Hurry Up, We're Dreaming".into();
            g.app.media.album = "Hurry Up, We're Dreaming".into();
            g.app.media.duration_ms = 243_000;
            g.app.media.position_ms = 94_000;
            g.app.expand_page(crate::app::CarouselPage::Music);
            g.app.page_pos.snap(0.0);
            g.app.vol_popover_open = true;
            g.app.recompute_targets();
            g.app.vol_popover_t.snap(1.0);
            g.sync_window_geometry();
        }
        settle(40);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("02_music_inline_volume_morph.png"));

        // 3. Shelf Tab (iOS Segmented Control + Quiet Trash Clear + Bottom Liquid Icon Dock Magnetic Hover)
        {
            let mut g = ctx.borrow_mut();
            g.app.vol_popover_open = false;
            g.app.vol_popover_t.snap(0.0);
            g.app.shelf_mode = crate::app::ShelfMode::Files;
            g.app.seg_shelf_t.snap(0.0);
            g.app.expand_page(crate::app::CarouselPage::Shelf);
            g.app.page_pos.snap(1.0);
            g.app.dock_hover = true;
            g.app.recompute_targets();
            g.app.dock_t.snap(1.0);
            // Position cursor over Shelf/AI icon in the bottom dock to verify magnetic magnification
            g.app.cursor_pos = (crate::app::CANVAS_LOGICAL_W * 0.5 - 22.0, 326.0);
            g.sync_window_geometry();
        }
        settle(40);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("03_dock_magnetic_and_shelf_ios.png"));

        // 4. Ask AI Tab (Spotlight / Apple Intelligence Minimalism + Bottom Input Capsule)
        {
            let mut g = ctx.borrow_mut();
            g.app.dock_hover = false;
            g.app.dock_t.snap(0.0);
            g.app.ai_history.clear();
            g.app.ai_history.push_back(crate::widgets::gemini::AiTurn {
                prompt: "Summarize Fourier transform concisely".into(),
                attachment_labels: vec![],
                has_image: false,
                has_voice: false,
                response: Some(Ok(
                    "Converts a signal $f(t)$ into its frequency spectrum:\n$$\\hat{f}(\\xi) = \\int_{-\\infty}^{\\infty} f(t)\\,e^{-2\\pi i\\xi t}\\,dt$$".into(),
                )),
                model_used: "gemini-4-hydrogen".into(),
                fallback_from: None,
                web_grounded: false,
                latency_ms: Some(320),
                input_tokens: Some(12),
                output_tokens: Some(38),
                sources: vec![],
            });
            g.app.expand_page(crate::app::CarouselPage::Ai);
            g.app.page_pos.snap(2.0);
            g.sync_window_geometry();
        }
        settle(45);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("04_ai_spotlight_minimal.png"));

        // 5. Recorder (iOS Control Center Minimalism)
        {
            let mut g = ctx.borrow_mut();
            g.app.expand_page(crate::app::CarouselPage::Record);
            g.app.page_pos.snap(5.0);
            g.sync_window_geometry();
        }
        settle(45);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("05_recorder_control_center.png"));

        // 6. Focus Sounds (Sculptural Ambient Tiles + Ripple Glow)
        {
            let mut g = ctx.borrow_mut();
            g.app.expand_page(crate::app::CarouselPage::Focus);
            g.app.page_pos.snap(4.0);
            g.app.spinner_radians = 1.4;
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(40);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("06_focus_sounds_ripple.png"));

        // 7. Standalone EyesPeek Isolation (While YouTube SMTC Session Is Playing + During Hide Glide)
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = false;
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
            g.app.media.title = "YouTube Video — Do Not Bleed".into();
            g.app.trigger_eyes_peek(crate::app::get_tick_ms());
            g.sync_window_geometry();
        }
        settle(35);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("07_eyes_peek_isolated_with_youtube.png"));
        {
            let mut g = ctx.borrow_mut();
            let t = crate::app::get_tick_ms();
            g.app.hide_offscreen_at(t);
            g.app.visibility_t.snap(0.55);
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
            assert!(g.app.eyes_peek_isolated);
        }
        pump_messages(10);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("08_eyes_peek_closing_glide_isolated.png"));

        // 8. Directional Magnetic Cursor Pull From Left
        {
            let mut g = ctx.borrow_mut();
            let cx = crate::app::CANVAS_LOGICAL_W * 0.5;
            g.app.cursor_pos = (cx - 110.0, 5.0);
            g.app.mouse_inside_notch = true;
            g.app.hovered = true;
            g.app.wake_collapsed();
            g.sync_window_geometry();
        }
        settle(4); // Capture mid-flight magnetic pull!
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("09_magnetic_pull_left_entry.png"));

        // 9. Settings Studio Display & Auto-Hide Thin-Line Controls
        {
            let g = ctx.borrow();
            settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                settings_window::SettingsSection::DisplayAutoHide,
            );
        }
        pump_messages(100);
        if let Some(shwnd) = settings_window::active_settings_hwnd() {
            capture_hwnd_png_threaded(shwnd, 850, 570, shot_dir.join("10_settings_thin_line_intent.png"));
            unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(shwnd); }
            pump_messages(20);
        }

        unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd); }
        pump_messages(20);
        drop(ctx);
        clear_tls_context();
        unsafe { OleUninitialize(); }
    }

    #[test]
    fn visual_v6_unified_polish() {
        let shot_dir = std::env::temp_dir().join("nens_visual_v6");
        let _ = std::fs::create_dir_all(&shot_dir);
        unsafe { let _ = OleInitialize(None); }

        let mut cfg = crate::config::AppConfig::default();
        cfg.theme = crate::config::ThemeKind::ClassicSolidBlack;
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.daily_glance_enabled = false;
        cfg.lyrics_mode = false;
        cfg.specular_rim_intensity = 0.85;
        cfg.ambient_glow_strength = 0.80;

        let monitors = enumerate_monitors();
        let app = AppState::new(cfg, String::new(), monitors, 1.0);
        let ctx = register_and_create_window(app).expect("window init failed");
        let hwnd = ctx.borrow().hwnd;
        unsafe { let _ = ShowWindow(hwnd, SW_SHOWNA); }

        let settle = |steps: usize| {
            for _ in 0..steps {
                let mut g = ctx.borrow_mut();
                let _ = g.app.step_frame();
                g.sync_window_geometry();
                let gr = &mut *g;
                render_app(&mut gr.gpu, &mut gr.app);
                drop(g);
                pump_messages(10);
            }
        };

        // 1. Collapsed Pill with directional elastic pull toward cursor on RIGHT edge
        {
            let mut g = ctx.borrow_mut();
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
            g.app.media.app_id = "Spotify.exe".into();
            g.app.media.title = "Starlight".into();
            g.app.media.artist = "Muse".into();
            g.app.wake_collapsed();
            g.app.hovered = true;
            g.app.mouse_inside_notch = true;
            let cx = crate::app::CANVAS_LOGICAL_W * 0.5;
            g.app.update_collapsed_hover_pull(cx + 110.0, 24.0);
            g.app.hover_edge_pull_x.snap(1.10);
            g.app.hover_edge_pull_y.snap(0.75);
            g.app.mag_pull_x.snap(8.5);
            g.sync_window_geometry();
        }
        settle(4);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("01_v6_collapsed_directional_pull_right.png"));

        // 2. Click-to-Expand mid-flight from LEFT edge (left ear leads outward while right trails!)
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = true;
            let cx = crate::app::CANVAS_LOGICAL_W * 0.5;
            g.app.begin_origin_expand(crate::app::CarouselPage::Music, cx - 105.0, 18.0);
            g.sync_window_geometry();
        }
        settle(4);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("02_v6_expand_midflight_left_click.png"));

        // 3. Expanded Classic Solid Black (inspect seamless top-left & top-right concave ears)
        {
            let mut g = ctx.borrow_mut();
            g.app.media.duration_ms = 310_000;
            g.app.media.position_ms = 128_000;
            g.app.expand_page(crate::app::CarouselPage::Music);
            g.app.page_pos.snap(0.0);
            g.app.config.lyrics_mode = false;
            g.app.lyrics_morph_t.snap(0.0);
            g.sync_window_geometry();
        }
        settle(40);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("03_v6_expanded_corners_classic_black.png"));

        // 4. Lyrics Split View with Volume Slider Open (zero overlap with transport/lyrics!)
        {
            let mut g = ctx.borrow_mut();
            g.app.config.lyrics_mode = true;
            g.app.recompute_targets();
            g.app.lyrics_morph_t.snap(1.0);
            g.app.current_lyrics = crate::widgets::lyrics::TrackLyrics {
                key: "starlight".into(),
                state: crate::widgets::lyrics::LyricsState::Synced,
                lines: vec![
                    crate::widgets::lyrics::LrcLine { time_ms: 115_000, text: "Far away, this ship is taking me far away".into() },
                    crate::widgets::lyrics::LrcLine { time_ms: 126_000, text: "Hold you in my arms, I just wanted to hold".into() },
                    crate::widgets::lyrics::LrcLine { time_ms: 135_000, text: "You in my arms — my life, you electrify my life".into() },
                ],
                plain_lines: Vec::new(),
            };
            g.app.vol_popover_open = true;
            g.app.volume.level = 0.68;
            g.app.volume_bar_t.snap(0.68);
            g.app.recompute_targets();
            g.app.vol_popover_t.snap(1.0);
            g.sync_window_geometry();
        }
        settle(35);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("04_v6_lyrics_split_volume_open.png"));

        // 5. Borderless Bottom Icon Dock (no capsule border, lively bounce + Settings gear after divider)
        {
            let mut g = ctx.borrow_mut();
            g.app.config.lyrics_mode = false;
            g.app.lyrics_morph_t.snap(0.0);
            g.app.vol_popover_open = false;
            g.app.vol_popover_t.snap(0.0);
            g.app.dock_hover = true;
            g.app.cursor_pos = (crate::app::CANVAS_LOGICAL_W * 0.5 - 22.0, 290.0);
            g.app.recompute_targets();
            g.app.dock_t.snap(1.06);
            g.sync_window_geometry();
        }
        settle(12);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("05_v6_borderless_bottom_dock_hover.png"));

        // 6. Reworked Frameless Shelf -> Files (At Rest: ZERO border box, FULL readable filenames)
        {
            let mut g = ctx.borrow_mut();
            g.app.dock_hover = false;
            g.app.dock_t.snap(0.0);
            let f1 = std::env::temp_dir().join("Quarterly_Architecture_Review_2026_Final.pdf");
            let f2 = std::env::temp_dir().join("MyNotch_Showcase_Notes.txt");
            let _ = std::fs::write(&f1, b"%PDF-1.4\n%Demo\n");
            let _ = std::fs::write(&f2, b"Notes");
            g.app.shelf.add_paths(vec![f1, f2]);
            g.app.shelf_mode = crate::app::ShelfMode::Files;
            g.app.seg_shelf_t.snap(0.0);
            g.app.hovered_shelf_key = None;
            g.app.shelf_card_anims.clear();
            g.app.expand_page(crate::app::CarouselPage::Shelf);
            g.app.page_pos.snap(1.0);
            g.sync_window_geometry();
        }
        settle(35);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("06_v6_shelf_files_rest.png"));

        // 7. Reworked Shelf -> Files Hovered (Scale lift + borderless revealed action icons)
        {
            let mut g = ctx.borrow_mut();
            g.app.hovered_shelf_key = Some(1);
            g.app.shelf_card_anims.insert(1, 1.0);
            g.app.dirty = true;
        }
        settle(18);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("07_v6_shelf_files_hover.png"));

        // 8. Reworked Shelf -> Clipboard Rest & Hover
        {
            let mut g = ctx.borrow_mut();
            g.app.shelf_mode = crate::app::ShelfMode::Clipboard;
            g.app.seg_shelf_t.snap(1.0);
            g.app.clipboard_history.items.clear();
            for (cid, txt, pin) in [
                (201u64, "fn seamless_squircle_outline() -> Pure Native Rust Precision! Full preview legible at rest.", false),
                (202u64, "#34D399", true),
            ] {
                g.app.clipboard_history.items.push_back(crate::widgets::clipboard_history::ClipboardEntry {
                    id: cid,
                    payload: crate::widgets::clipboard_history::ClipboardPayload::Text(txt.into()),
                    time_label: "6:12 PM".into(),
                    preview: txt.into(),
                    pinned: pin,
                    created_epoch_secs: 0,
                    url_meta: None,
                    cached_smart_kind: Default::default(),
                });
            }
            g.app.hovered_shelf_key = None;
            g.app.shelf_card_anims.clear();
            g.app.dirty = true;
        }
        settle(25);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("08_v6_shelf_clipboard_rest.png"));

        {
            let mut g = ctx.borrow_mut();
            if let Some(first) = g.app.clipboard_history.items.front().map(|e| 0x8000_0000_0000_0000u64 | e.id) {
                g.app.hovered_shelf_key = Some(first);
                g.app.shelf_card_anims.insert(first, 1.0);
            }
            g.app.dirty = true;
        }
        settle(18);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("09_v6_shelf_clipboard_hover.png"));

        // 9. Arabic Prayer Times + Classic Solid Black Studio Unified Check
        {
            let mut g = ctx.borrow_mut();
            g.app.hovered_shelf_key = None;
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.expand_page(crate::app::CarouselPage::Prayer);
            g.app.page_pos.snap(3.0);
            g.sync_window_geometry();
        }
        settle(30);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("10_v6_prayer_midnight_obsidian.png"));

        {
            let mut g = ctx.borrow_mut();
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.expand_page(crate::app::CarouselPage::Record);
            g.app.page_pos.snap(5.0);
            g.sync_window_geometry();
        }
        settle(30);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("11_v6_studio_recorder_unified.png"));

        unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd); }
        pump_messages(20);
        drop(ctx);
        clear_tls_context();
        unsafe { OleUninitialize(); }
    }

    #[test]
    fn visual_v7_overhaul() {
        use crate::render::ui::render_app;
        use crate::win32::fullscreen::enumerate_monitors;
        use crate::win32::settings_window;
        use crate::win32::window::{clear_tls_context, register_and_create_window};
        use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNA};

        let shot_dir = std::env::temp_dir().join("nens_visual_v7");
        let _ = std::fs::create_dir_all(&shot_dir);
        unsafe { let _ = OleInitialize(None); }

        let mut cfg = crate::config::AppConfig::default();
        cfg.theme = crate::config::ThemeKind::ClassicSolidBlack;
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.daily_glance_enabled = false;
        cfg.lyrics_mode = false;
        cfg.specular_rim_intensity = 0.85;
        cfg.ambient_glow_strength = 0.75;
        cfg.magnetic_edge_pull_strength = 0.85;
        cfg.snap_break_distance_px = 32.0;

        let monitors = enumerate_monitors();
        let app = AppState::new(cfg, String::new(), monitors, 1.0);
        let ctx = register_and_create_window(app).expect("window init failed");
        let hwnd = ctx.borrow().hwnd;
        unsafe { let _ = ShowWindow(hwnd, SW_SHOWNA); }

        let settle_with_backdrop = |steps: usize, _seed_opt: Option<bool>| {
            for _ in 0..steps {
                let mut g = ctx.borrow_mut();
                let _ = g.app.step_frame();
                g.sync_window_geometry();
                let gr = &mut *g;
                render_app(&mut gr.gpu, &mut gr.app);
                drop(g);
                pump_messages(8);
            }
        };

        // Setup demo Spotify media + 64x64 BGRA BMP art (decoded natively by WIC)
        {
            let mut g = ctx.borrow_mut();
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
                    bmp[i + 2] = (45 + x * 3).min(255) as u8;
                    bmp[i + 3] = 255;
                }
            }
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
            g.app.media.app_id = "Spotify.exe".into();
            g.app.media.title = "Midnight City".into();
            g.app.media.artist = "M83".into();
            g.app.media.duration_ms = 244_000;
            g.app.media.position_ms = 82_000;
            g.app.media.thumbnail_bytes = bmp;
            g.app.media.artwork_revision = 1;
            g.app.pinned = true;
            g.app.expand_page(crate::app::CarouselPage::Music);
            g.app.page_pos.snap(0.0);
        }

        // 1. Classic Solid Black (with warm ambient glow from album art)
        {
            let mut g = ctx.borrow_mut();
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.dirty = true;
        }
        settle_with_backdrop(32, None);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("05_classic_solid_black.png"));

        // 6. Collapsed Pill Localized Elastic Edge Bulge (body & border anchored; right perimeter bulged!)
        {
            let mut g = ctx.borrow_mut();
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.pinned = false;
            g.app.collapse_to_pill();
            g.app.expand_t.snap(0.0);
            g.app.wake_collapsed();
            g.app.recompute_targets();
            let pw_t = g.app.pill_w.target;
            let ph_t = g.app.pill_h.target;
            g.app.pill_w.snap(pw_t);
            g.app.pill_h.snap(ph_t);
            g.app.hovered = true;
            g.app.mouse_inside_notch = true;
            let right_edge = crate::app::CANVAS_LOGICAL_W * 0.5 + pw_t * 0.5;
            g.app.edge_pull_engaged = true;
            g.app.edge_anchor = (right_edge, ph_t * 0.58);
            g.app.edge_bulge_x.snap(20.0);
            g.app.edge_bulge_y.snap(3.0);
            g.sync_window_geometry();
            g.app.dirty = true;
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("06_collapsed_localized_edge_bulge.png"));

        // 7. Expanded Notch Snap-Break Pinch-Off Droplet + Inward Concave Surface Tension Dent
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = true;
            g.app.expand_page(crate::app::CarouselPage::Music);
            g.app.expand_t.snap(1.0);
            g.app.page_pos.snap(0.0);
            g.app.recompute_targets();
            let pw_t = g.app.pill_w.target;
            let ph_t = g.app.pill_h.target;
            g.app.pill_w.snap(pw_t);
            g.app.pill_h.snap(ph_t);
            let right_edge = crate::app::CANVAS_LOGICAL_W * 0.5 + pw_t * 0.5;
            g.app.edge_pull_engaged = true;
            g.app.edge_anchor = (right_edge, 130.0);
            g.app.edge_bulge_x.snap(26.0);
            g.app.edge_bulge_y.snap(3.0);
            g.app.release_edge_pull(true);
            g.app.edge_bulge_x.snap(0.0);
            g.app.edge_bulge_y.snap(0.0);
            g.app.edge_ripple_amp.snap(12.0);
            g.app.edge_ripple_phase = 0.0;
            g.app.pinch_drop_x = right_edge + 24.0;
            g.app.pinch_drop_y = 132.0;
            g.app.pinch_drop_t = 0.92;
            g.sync_window_geometry();
            g.app.dirty = true;
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("07_expanded_pinch_droplet_and_inward_recoil.png"));

        // 8. Smaller Borderless Metaball Dock (No Settings icon!) — mid-morph & settled
        {
            let mut g = ctx.borrow_mut();
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.edge_ripple_amp.snap(0.0);
            g.app.edge_bulge_x.snap(0.0);
            g.app.edge_bulge_y.snap(0.0);
            g.app.dock_hover = true;
            g.app.dock_t.snap(0.58);
            g.app.cursor_pos = (crate::app::CANVAS_LOGICAL_W * 0.5, 290.0);
            g.app.dirty = true;
        }
        {
            let mut g = ctx.borrow_mut();
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("08_smaller_metaball_dock_midmorph.png"));

        {
            let mut g = ctx.borrow_mut();
            g.app.dock_t.snap(1.0);
            g.app.dirty = true;
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("09_smaller_metaball_dock_settled.png"));

        // 9. Synced Lyrics Vertical Center-Locking (Top line & long multi-line bottom line!)
        {
            let mut g = ctx.borrow_mut();
            g.app.dock_hover = false;
            g.app.dock_t.snap(0.0);
            g.app.config.lyrics_mode = true;
            g.app.recompute_targets();
            g.app.lyrics_morph_t.snap(1.0);
            g.app.current_lyrics = crate::widgets::lyrics::TrackLyrics {
                key: "center_lock".into(),
                state: crate::widgets::lyrics::LyricsState::Synced,
                lines: vec![
                    crate::widgets::lyrics::LrcLine { time_ms: 10_000, text: "First opening line locked dead center".into() },
                    crate::widgets::lyrics::LrcLine { time_ms: 30_000, text: "Second short lyric line".into() },
                    crate::widgets::lyrics::LrcLine { time_ms: 60_000, text: "Third wrapped lyric line that stretches across two clean lines in the split panel".into() },
                    crate::widgets::lyrics::LrcLine { time_ms: 90_000, text: "Final closing wrapped line still locked right on the vertical center horizon".into() },
                ],
                plain_lines: Vec::new(),
            };
            g.app.media.position_ms = 12_000;
            g.app.lyrics_scroll.snap(0.0);
            g.app.dirty = true;
        }
        settle_with_backdrop(35, None);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("10_lyrics_center_lock_first_line.png"));

        {
            let mut g = ctx.borrow_mut();
            g.app.media.position_ms = 92_000;
            g.app.dirty = true;
        }
        settle_with_backdrop(45, None);
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("11_lyrics_center_lock_multiline_last.png"));

        // 10. Settings Studio Live Galleries (12-Expression Mascot Grid + 6-Style Lyrics Gallery)
        {
            let g = ctx.borrow();
            settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                settings_window::SettingsSection::Appearance,
            );
        }
        pump_messages(110);
        if let Some(shwnd) = settings_window::active_settings_hwnd() {
            settings_window::set_scroll_for_capture(70.0);
            pump_messages(60);
            capture_hwnd_png_threaded(shwnd, 850, 570, shot_dir.join("12_settings_mascot_12_gallery.png"));

            let g = ctx.borrow();
            settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                settings_window::SettingsSection::MusicLyrics,
            );
            drop(g);
            pump_messages(90);
            settings_window::set_scroll_for_capture(145.0);
            pump_messages(60);
            capture_hwnd_png_threaded(shwnd, 850, 570, shot_dir.join("13_settings_lyrics_6_gallery.png"));

            let g = ctx.borrow();
            settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                settings_window::SettingsSection::General,
            );
            drop(g);
            pump_messages(80);
            capture_hwnd_png_threaded(shwnd, 850, 570, shot_dir.join("15_settings_general_open_tab.png"));
            unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(shwnd); }
        }

        // 11. Floating Collapsed Lyrics Pill Styles (Retro Arcade Ceiling Bonk + L->R Sweep)
        {
            let mut g = ctx.borrow_mut();
            g.app.config.theme = crate::config::ThemeKind::ClassicSolidBlack;
            g.app.config.lyrics_mode = true;
            g.app.config.floating_lyrics_style = crate::config::FloatingLyricsStyle::RetroArcadePixelPop;
            g.app.pinned = false;
            g.app.collapse_to_pill();
            g.app.expand_t.snap(0.0);
            g.app.lyrics_morph_t.snap(0.0);
            g.app.wake_collapsed();
            g.app.float_lyric_prev.clear();
            g.app.float_lyric_cur = "Waiting for a ride in the dark".into();
            g.app.float_lyric_t.snap(0.95);
            g.app.float_lyric_anim_s = 0.62;
            g.app.media.position_ms = 83_200;
            g.app.recompute_targets();
            let pw_t = g.app.pill_w.target;
            let ph_t = g.app.pill_h.target;
            g.app.pill_w.snap(pw_t);
            g.app.pill_h.snap(ph_t);
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("14_collapsed_floating_lyrics_mario_pixel.png"));

        {
            let mut g = ctx.borrow_mut();
            g.app.config.floating_lyrics_style = crate::config::FloatingLyricsStyle::LeftToRightSweep;
            g.app.float_lyric_prev.clear();
            g.app.float_lyric_cur = "Starlight fading through the neon night".into();
            g.app.float_lyric_t.snap(0.68);
            g.app.float_lyric_anim_s = 0.44;
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("16_collapsed_floating_lyrics_ltr_sweep.png"));

        // 12. Shelf Cards (Open Folder + Corner Close `x`) & Phone Drop QR + Windows Share
        let temp_drop_file = std::env::temp_dir().join("Launch_Brief.pdf");
        let _ = std::fs::write(&temp_drop_file, b"%PDF-1.4\nMyNotch Visual Test");
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = true;
            g.app.expand_page(crate::app::CarouselPage::Shelf);
            g.app.expand_t.snap(1.0);
            g.app.page_pos.snap(crate::app::CarouselPage::Shelf as usize as f32);
            g.app.execute_action(hwnd, crate::app::UiAction::SetShelfMode(crate::app::ShelfMode::Files));
            g.app.shelf.items = vec![crate::widgets::shelf::ShelfEntry::from_path(temp_drop_file.clone())];
            g.app.clipboard_history.items.push_front(crate::widgets::clipboard_history::ClipboardEntry {
                id: 901,
                payload: crate::widgets::clipboard_history::ClipboardPayload::Text(
                    "Meeting notes: Ship QR quiet zone + Windows Share today".into(),
                ),
                time_label: "Just now".into(),
                preview: "Meeting notes: Ship QR quiet zone + Windows Share today".into(),
                pinned: false,
                created_epoch_secs: 0,
                url_meta: None,
                cached_smart_kind: Default::default(),
            });
            g.app.hovered_shelf_key = Some(1);
            g.app.shelf_card_anims.insert(1, 1.0);
            g.app.recompute_targets();
            let pw_t = g.app.pill_w.target;
            let ph_t = g.app.pill_h.target;
            g.app.pill_w.snap(pw_t);
            g.app.pill_h.snap(ph_t);
            g.sync_window_geometry();
            for _ in 0..16 {
                g.app.step_frame();
            }
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("17_shelf_folder_corner_x.png"));

        {
            let mut g = ctx.borrow_mut();
            g.app.hovered_shelf_key = None;
            g.app.execute_action(hwnd, crate::app::UiAction::ShelfSharePhone(0));
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("18_phone_drop_qr_windows_share.png"));

        // 13. Expanded Music Tab with Active Screen Recording (Must show ZERO red glow bleed!)
        {
            let mut g = ctx.borrow_mut();
            if let Some(mut srv) = g.app.phone_drop_server.take() {
                srv.stop_now();
            }
            g.app.rec_state.active = true;
            g.app.expand_page(crate::app::CarouselPage::Music);
            g.app.expand_t.snap(1.0);
            g.app.page_pos.snap(0.0);
            g.app.config.lyrics_mode = false;
            g.app.lyrics_morph_t.snap(0.0);
            g.app.recompute_targets();
            let pw_t = g.app.pill_w.target;
            let ph_t = g.app.pill_h.target;
            g.app.pill_w.snap(pw_t);
            g.app.pill_h.snap(ph_t);
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("19_no_red_glow_bleed_on_music.png"));

        // 14. Settings Appearance Physics (250% pull / 100px break / 200% ripple) & Single Expression Toggle
        {
            let mut g = ctx.borrow_mut();
            g.app.rec_state.active = false;
            g.app.config.magnetic_edge_pull_strength = 2.15;
            g.app.config.snap_break_distance_px = 88.0;
            g.app.config.droplet_ripple_intensity = 1.65;
            g.app.config.mascot_single_expr_per_peek = true;
            settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                settings_window::SettingsSection::Appearance,
            );
        }
        pump_messages(110);
        if let Some(shwnd) = settings_window::active_settings_hwnd() {
            settings_window::set_scroll_for_capture(380.0);
            pump_messages(70);
            capture_hwnd_png_threaded(shwnd, 850, 570, shot_dir.join("20_settings_physics_single_expr.png"));
            settings_window::set_scroll_for_capture(720.0);
            pump_messages(70);
            capture_hwnd_png_threaded(shwnd, 850, 570, shot_dir.join("21_settings_physics_sliders.png"));
            let g = ctx.borrow();
            settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                settings_window::SettingsSection::Ai,
            );
            drop(g);
            pump_messages(90);
            settings_window::set_scroll_for_capture(1050.0);
            pump_messages(70);
            capture_hwnd_png_threaded(shwnd, 850, 570, shot_dir.join("26_settings_ocr_vision_card.png"));
            unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(shwnd); }
        }
        let _ = std::fs::remove_file(&temp_drop_file);

        // 15. Ask AI UX: Cancel Edit Banner + History Trash Popover (`Chat` mode)
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = true;
            g.app.expand_page(crate::app::CarouselPage::Ai);
            g.app.expand_t.snap(1.0);
            g.app.page_pos.snap(crate::app::CarouselPage::Ai as usize as f32);
            g.app.ai_mode = crate::config::AiMode::Chat;
            g.app.ai_history.clear();
            g.app.ai_history.push_back(crate::widgets::gemini::AiTurn {
                prompt: "Explain Rust ownership cleanly".into(),
                attachment_labels: vec![],
                has_image: false,
                has_voice: false,
                response: Some(Ok("Ownership enforces **single owner** memory safety with zero GC overhead.".into())),
                model_used: "gemini-4-neon".into(),
                fallback_from: None,
                web_grounded: false,
                latency_ms: Some(410),
                input_tokens: Some(12),
                output_tokens: Some(24),
                sources: vec![],
            });
            g.app.ai_editing_idx = Some(0);
            g.app.ai_prompt = "Explain Rust lifetimes cleanly".into();
            g.app.ai_saved_chats = vec![
                crate::widgets::gemini::SavedAiChat {
                    id: 101,
                    title: "Rust Ownership Deep Dive".into(),
                    timestamp_label: "05:10 AM".into(),
                    turns: vec![],
                },
                crate::widgets::gemini::SavedAiChat {
                    id: 102,
                    title: "Direct2D Shader Notes".into(),
                    timestamp_label: "04:42 AM".into(),
                    turns: vec![],
                },
            ];
            g.app.ai_show_history_menu = true;
            g.app.history_menu_t.snap(1.0);
            g.app.recompute_targets();
            let pw_t = g.app.pill_w.target;
            let ph_t = g.app.pill_h.target;
            g.app.pill_w.snap(pw_t);
            g.app.pill_h.snap(ph_t);
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("22_ai_chat_cancel_edit_and_history_trash.png"));

        // 16. Ask AI Mode 2: Gemini Live Expanded & Collapsed Live Pill
        {
            let mut g = ctx.borrow_mut();
            g.app.ai_show_history_menu = false;
            g.app.history_menu_t.snap(0.0);
            g.app.ai_editing_idx = None;
            g.app.ai_mode = crate::config::AiMode::Live;
            g.app.live_screen_pref = true;
            g.app.live_state = crate::widgets::gemini_live::LiveUiSnapshot {
                active: true,
                conn_state: crate::widgets::gemini_live::LiveConnectionState::Speaking,
                model_used: "gemini-3.8-live".into(),
                screen_share_on: true,
                mic_muted: false,
                user_transcript: "What error is shown in the terminal right now?".into(),
                ai_transcript: "You have a type mismatch on line 42; wrap `id` cleanly in Some().".into(),
                last_error: None,
                voice_amp: 0.78,
                screen_preview_bgra: None,
                frames_sent: 14,
                audio_chunks_sent: 82,
            };
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("24_ai_live_panel.png"));

        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = false;
            g.app.status_toast = None;
            g.app.collapse_to_pill();
            g.app.expand_t.snap(0.0);
            g.app.recompute_targets();
            let pw_t = g.app.pill_w.target;
            let ph_t = g.app.pill_h.target;
            g.app.pill_w.snap(pw_t);
            g.app.pill_h.snap(ph_t);
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("25_collapsed_live_pill.png"));

        // 18. Liquid Water-Droplet Pour/Retract (Solid Black, ZERO fade-out!) + Phone Transfer Pill + Settings Phone Drop
        {
            let mut g = ctx.borrow_mut();
            g.app.live_state.active = false;
            g.app.hud_kind = None;
            g.app.collapse_to_pill();
            g.app.wake_collapsed();
            g.app.droplet_dir_opening = true;
            g.app.expand_t.snap(0.0);
            g.app.visibility_t.snap(0.42);
            g.app.droplet_y_scale.snap(1.18);
            g.app.recompute_targets();
            let pw_t = g.app.pill_w.target;
            let ph_t = g.app.pill_h.target;
            g.app.pill_w.snap(pw_t);
            g.app.pill_h.snap(ph_t);
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("27_liquid_droplet_pour_collapsed.png"));

        {
            let mut g = ctx.borrow_mut();
            let now = crate::app::get_tick_ms();
            g.app.visibility_t.snap(0.0);
            g.app.trigger_eyes_peek(now);
            g.app.hide_offscreen_at(now + 4100);
            g.app.droplet_dir_opening = false;
            g.app.visibility_t.snap(0.46);
            g.app.pill_w.snap(88.0);
            g.app.pill_h.snap(32.0);
            g.app.droplet_y_scale.snap(1.14);
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("28_liquid_droplet_eyes_retract.png"));

        {
            let mut g = ctx.borrow_mut();
            g.app.eyes_peek_isolated = false;
            g.app.wake_collapsed();
            g.app.visibility_t.snap(1.0);
            g.app.droplet_y_scale.snap(1.0);
            g.app.droplet_stretch.snap(0.0);
            g.app.phone_progress_snap = crate::widgets::phone_drop::PhoneTransferProgress {
                active: true,
                finished: false,
                success: false,
                sending: true,
                file_name: "Demo_Clip.mp4".into(),
                phone_name: "Demo Phone".into(),
                file_idx: 0,
                total_files: 1,
                bytes_done: 68,
                total_bytes: 100,
                via_route: "Tailscale".into(),
                error: None,
                updated_tick_ms: crate::app::get_tick_ms(),
            };
            g.app.show_hud(crate::app::HudKind::PhoneTransfer, 60_000);
            g.app.recompute_targets();
            let pw_t = g.app.pill_w.target;
            let ph_t = g.app.pill_h.target;
            g.app.pill_w.snap(pw_t);
            g.app.pill_h.snap(ph_t);
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("29_phone_drop_progress_pill.png"));

        {
            let mut g = ctx.borrow_mut();
            g.app.config.phone_drop.pair_token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into();
            g.app.config.phone_drop.paired_device = Some(crate::config::PairedPhoneDevice {
                phone_name: "Demo Phone".into(),
                phone_lan_ip: "192.168.1.33".into(),
                phone_tailscale_ip: "100.64.0.2".into(),
                phone_port: 47821,
                paired_at_epoch: 1700000000,
            });
            settings_window::set_phone_status_snapshot(
                crate::widgets::phone_drop::PhoneConnectionRoute::Tailscale,
                Some(86),
                Some(true),
            );
            settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                settings_window::SettingsSection::PhoneDrop,
            );
        }
        pump_messages(110);
        if let Some(shwnd) = settings_window::active_settings_hwnd() {
            settings_window::set_scroll_for_capture(0.0);
            pump_messages(70);
            capture_hwnd_png_threaded(shwnd, 850, 570, shot_dir.join("30_settings_phone_drop_qr_card.png"));
            unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(shwnd); }
        }

        unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd); }
        pump_messages(20);
        drop(ctx);
        clear_tls_context();
        unsafe { OleUninitialize(); }
    }

    #[test]
    #[ignore]
    fn visual_alpha67_side_islands_showcase() {
        use crate::render::ui::render_app;
        use crate::win32::fullscreen::enumerate_monitors;
        use crate::win32::window::{clear_tls_context, register_and_create_window};
        use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNA};

        let shot_dir = std::env::temp_dir().join("nens_alpha67_showcase");
        let _ = std::fs::create_dir_all(&shot_dir);
        unsafe { let _ = OleInitialize(None); }

        let mut cfg = crate::config::AppConfig::default();
        cfg.theme = crate::config::ThemeKind::ClassicSolidBlack;
        cfg.shape_mode = crate::config::NotchShapeMode::DynamicIsland;
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.daily_glance_enabled = false;
        cfg.lyrics_mode = false;
        cfg.specular_rim_intensity = 0.90;
        cfg.ambient_glow_strength = 0.85;

        let monitors = enumerate_monitors();
        let mut app = AppState::new(cfg, String::new(), monitors, 1.0);
        app.lifecycle = crate::app::NotchLifecycle::Collapsed;
        app.media.has_session = true;
        app.media.is_playing = true;
        app.media.app_id = "Spotify.exe".into();
        app.media.title = "Midnight City".into();
        app.media.artist = "M83".into();
        app.spectrum = [0.68, 0.92, 0.58, 0.84, 0.45];
        app.focus_timer_running = true;
        app.focus_timer_rem_secs = 24.0 * 60.0 + 42.0;
        app.rec_state.active = true;
        app.rec_state.elapsed_secs = 26.0;
        app.recompute_targets();

        let ctx = register_and_create_window(app).expect("window init");
        let hwnd = ctx.borrow().hwnd;
        unsafe { let _ = ShowWindow(hwnd, SW_SHOWNA); }
        {
            let mut g = ctx.borrow_mut();
            g.app.lifecycle = crate::app::NotchLifecycle::Collapsed;
            g.app.recompute_targets();
            let pw_t = g.app.pill_w.target;
            let ph_t = g.app.pill_h.target;
            g.app.visibility_t.snap(1.0);
            g.app.pill_w.snap(pw_t);
            g.app.pill_h.snap(ph_t);
            g.app.side_rec.vis_t.snap(1.0);
            g.app.side_focus.vis_t.snap(1.0);
            g.app.side_rec.expand_t.snap(1.0);
            g.app.side_focus.expand_t.snap(0.0);
            g.app.ambient_r.snap(88.0);
            g.app.ambient_g.snap(164.0);
            g.app.ambient_b.snap(248.0);
            g.app.ambient_alpha.snap(1.0);
            g.sync_window_geometry();
            let gr = &mut *g;
            render_app(&mut gr.gpu, &mut gr.app);
        }
        capture_hwnd_png_threaded(hwnd, 1120, 540, shot_dir.join("alpha67_side_islands.png"));

        unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd); }
        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        unsafe {
            while windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
                &mut msg,
                None,
                0,
                0,
                windows::Win32::UI::WindowsAndMessaging::PM_REMOVE,
            )
            .as_bool()
            {
                let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
                windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
            }
        }
        drop(ctx);
        clear_tls_context();
        unsafe { OleUninitialize(); }
    }
}
