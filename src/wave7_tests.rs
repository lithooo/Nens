use std::path::PathBuf;

use crate::app::{
    get_tick_ms, normalized_notif_conversation_key, AppState, CarouselPage, DismissAnim,
    FocusedField, MainNotchOwner, NotchLifecycle, PillContentKey, StoredNotificationSource,
    TabSwipeVelocityTracker, UiAction,
};
use crate::config::{AppConfig, MotionPreset};
use crate::render::geometry::select_animated_frame_index;
use crate::util::spring::SymmetricWindowAnim;
use crate::widgets::phone_drop::PhoneTransferProgress;
use crate::win32::fullscreen::MonitorRect;

fn w7_test_monitors() -> Vec<MonitorRect> {
    vec![MonitorRect {
        name: "Primary".into(),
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
fn wave7a_main_notch_owner_priority_and_strict_side_island_mutual_exclusion() {
    let mut cfg = AppConfig::default();
    cfg.phone_drop.paired_device = Some(crate::config::PairedPhoneDevice {
        phone_name: "TestPhone".into(),
        phone_lan_ip: "127.0.0.1".into(),
        phone_tailscale_ip: String::new(),
        phone_port: 1,
        paired_at_epoch: 1,
    });
    cfg.phone_drop.pair_token = "test_token".into();
    let mut app = AppState::new(cfg, String::new(), w7_test_monitors(), 1.0);
    app.lifecycle = NotchLifecycle::Collapsed;

    // 1. Idle baseline
    assert_eq!(app.main_notch_owner(), MainNotchOwner::Idle);
    assert!(!app.side_focus_active());
    assert!(!app.side_rec_active());

    // 2. Recording only -> Recording owns main Notch, RIGHT Side Island is suppressed (never duplicated)
    app.rec_state.active = true;
    assert_eq!(app.main_notch_owner(), MainNotchOwner::Recording);
    assert!(!app.side_rec_active());
    assert!(!app.side_focus_active());

    // 3. Focus + Recording (Media idle) -> Focus owns main Notch, Recording moves to RIGHT Side Island
    app.focus_timer_running = true;
    assert_eq!(app.main_notch_owner(), MainNotchOwner::Focus);
    assert!(!app.side_focus_active());
    assert!(app.side_rec_active());

    // 4. Media + Focus + Recording -> Media owns main Notch, promoting BOTH Focus (LEFT) and Recording (RIGHT)
    app.media.has_session = true;
    app.media.is_playing = true;
    assert_eq!(app.main_notch_owner(), MainNotchOwner::Media);
    assert!(app.side_focus_active());
    assert!(app.side_rec_active());

    // 5. Hidden / Fullscreen hides all side islands
    app.lifecycle = NotchLifecycle::Hidden;
    assert!(!app.side_focus_active());
    assert!(!app.side_rec_active());
}

#[test]
fn wave7a_phone_transfer_pill_key_smooth_progress_and_1200ms_completion_hold() {
    let mut cfg = AppConfig::default();
    cfg.phone_drop.paired_device = Some(crate::config::PairedPhoneDevice {
        phone_name: "TestPhone".into(),
        phone_lan_ip: "127.0.0.1".into(),
        phone_tailscale_ip: String::new(),
        phone_port: 1,
        paired_at_epoch: 1,
    });
    cfg.phone_drop.pair_token = "test_token".into();
    let mut app = AppState::new(cfg, String::new(), w7_test_monitors(), 1.0);
    app.lifecycle = NotchLifecycle::Collapsed;
    let t0 = 50_000u64;

    app.phone_progress_snap = PhoneTransferProgress {
        active: true,
        finished: false,
        success: false,
        sending: true,
        file_name: "wave7a_demo.zip".into(),
        phone_name: "Pixel".into(),
        file_idx: 1,
        total_files: 1,
        bytes_done: 250,
        total_bytes: 1000,
        via_route: "LAN".into(),
        error: None,
        updated_tick_ms: t0,
    };
    assert!(app.is_phone_transfer_pill_active(t0));
    assert_eq!(app.current_pill_content_key(t0), PillContentKey::PhoneTransfer);

    let _ = app.update_phone_transfer_anim(t0, 0.016);
    assert!(app.phone_progress_smooth.target > 0.24 && app.phone_progress_smooth.target < 0.26);

    // Mid-transfer progress update keeps exact same PillContentKey (zero crossfade flicker!)
    app.phone_progress_snap.bytes_done = 750;
    assert_eq!(app.current_pill_content_key(t0 + 100), PillContentKey::PhoneTransfer);
    for _ in 0..30 {
        let _ = app.update_phone_transfer_anim(t0 + 200, 0.016);
    }
    assert!(app.phone_progress_smooth.value > 0.55);

    // Transfer finishes -> starts 1,200ms emerald completion hold
    app.phone_progress_snap.active = false;
    app.phone_progress_snap.finished = true;
    app.phone_progress_snap.success = true;
    app.phone_progress_snap.bytes_done = 1000;
    let _ = app.update_phone_transfer_anim(t0 + 500, 0.016);
    assert_eq!(app.phone_transfer_hold_until_ms, t0 + 500 + 1_200);
    assert!(app.is_phone_transfer_pill_active(t0 + 1_000));
    assert_eq!(app.current_pill_content_key(t0 + 1_000), PillContentKey::PhoneTransfer);

    // At +1,200ms hold expiration, cleanly exits PhoneTransfer back to Idle
    let _ = app.update_phone_transfer_anim(t0 + 500 + 1_200, 0.016);
    assert!(!app.is_phone_transfer_pill_active(t0 + 500 + 1_200));
    assert_eq!(app.current_pill_content_key(t0 + 500 + 1_200), PillContentKey::Idle);
}

#[test]
fn wave7a_tab_swipe_velocity_tracker_flick_and_boundary_rubber_band() {
    assert_eq!(TabSwipeVelocityTracker::compute_flick_steps(8.0, 1.0, 3), 1);
    assert_eq!(TabSwipeVelocityTracker::compute_flick_steps(22.0, 2.0, 3), 2);
    assert_eq!(TabSwipeVelocityTracker::compute_flick_steps(-40.0, -3.0, 3), -3);
    assert_eq!(TabSwipeVelocityTracker::compute_flick_steps(2.0, 0.2, 3), 0);

    // Rubber-band resistance is strictly odd, monotonic, and sub-linear
    let rb_small = TabSwipeVelocityTracker::rubber_band_offset(0.5);
    let rb_large = TabSwipeVelocityTracker::rubber_band_offset(3.0);
    assert!(rb_small > 0.0 && rb_small < 0.5);
    assert!(rb_large > rb_small && rb_large < 3.0);
    assert!((TabSwipeVelocityTracker::rubber_band_offset(-2.0) + TabSwipeVelocityTracker::rubber_band_offset(2.0)).abs() < 1e-5);

    // High-frequency swipe samples accumulate & commit cleanly without overshoot panic
    let mut tracker = TabSwipeVelocityTracker::default();
    assert_eq!(tracker.consume_wheel_event(0.25, 1000, 3), None);
    let step = tracker.consume_wheel_event(2.2, 1050, 3);
    assert!(step.is_some_and(|s| s >= 2));

    let mut cfg = AppConfig::default();
    cfg.motion_preset = MotionPreset::FluidIos;
    let mut app = AppState::new(cfg, String::new(), w7_test_monitors(), 1.0);
    app.expand_page(CarouselPage::Music);
    app.page_pos.snap(0.0);

    // Infinite wrap-around from first tab backward wraps smoothly to last tab
    let enabled_cnt = app.enabled_pages().len();
    app.step_page_by(-2);
    assert_ne!(app.active_page, CarouselPage::Music);
    assert!((app.page_pos.target - (-2.0)).abs() < 0.001);
    assert_eq!(app.page_slot(app.active_page), Some(enabled_cnt - 2));

    // Multi-tab forward step wraps cleanly back to Music
    app.step_page_by(2);
    assert_eq!(app.active_page, CarouselPage::Music);
    assert!((app.page_pos.target - 0.0).abs() < 0.001);
}

#[test]
fn wave7a_notif_conversation_dedup_unread_count_and_multi_send_reply() {
    let k1 = normalized_notif_conversation_key(
        StoredNotificationSource::Phone,
        "WhatsApp",
        "Mom (3 messages)",
        "",
        "sbn_1",
    );
    let k2 = normalized_notif_conversation_key(
        StoredNotificationSource::Phone,
        "  whatsapp ",
        "Mom (4 messages)",
        "",
        "sbn_2",
    );
    assert_eq!(k1, k2);

    let mut cfg = AppConfig::default();
    cfg.phone_drop.paired_device = Some(crate::config::PairedPhoneDevice {
        phone_name: "TestPhone".into(),
        phone_lan_ip: "127.0.0.1".into(),
        phone_tailscale_ip: String::new(),
        phone_port: 1,
        paired_at_epoch: 1,
    });
    cfg.phone_drop.pair_token = "test_token".into();
    let mut app = AppState::new(cfg, String::new(), w7_test_monitors(), 1.0);
    let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
    app.notif_inbox_open = false;

    app.push_rich_inbox_notification(
        StoredNotificationSource::Phone,
        "WhatsApp".into(),
        "Mom".into(),
        "Hey!".into(),
        true,
        "rep_mom".into(),
        false,
        "sbn_mom".into(),
        String::new(),
        Vec::new(),
        None,
        None,
        false,
        None,
    );
    app.push_rich_inbox_notification(
        StoredNotificationSource::Phone,
        "WhatsApp".into(),
        "Mom (2 messages)".into(),
        "Call me when free".into(),
        true,
        "rep_mom".into(),
        false,
        "sbn_mom_2".into(),
        String::new(),
        Vec::new(),
        None,
        None,
        false,
        None,
    );

    assert_eq!(app.notif_inbox.len(), 1);
    assert_eq!(app.notif_inbox[0].unread_count, 2);
    assert_eq!(app.unread_inbox_count(), 2);

    // Open inbox -> marks read & resets unread badge
    app.expand_page(CarouselPage::Music);
    app.execute_action(hwnd, UiAction::ToggleNotifInbox);
    assert!(app.notif_inbox_open);
    assert_eq!(app.unread_inbox_count(), 0);

    // Multi-send quick reply keeps reply bar & NotificationReply focus open
    let id = app.notif_inbox[0].id;
    app.execute_action(hwnd, UiAction::NotifInboxOpenReply(id));
    app.inbox_reply_text = "On my way!".into();
    app.execute_action(hwnd, UiAction::NotifInboxSendReply(id));

    assert_eq!(app.inbox_reply_id, Some(id));
    assert_eq!(app.focused_field, FocusedField::NotificationReply);
    assert!(app.inbox_reply_text.is_empty());
    assert!(app
        .reply_sent_until_ms
        .get(&id)
        .is_some_and(|&u| u > get_tick_ms()));
}

#[test]
fn wave7a_symmetric_window_anim_open_close_and_interruptible_reopen() {
    let mut anim = SymmetricWindowAnim::new_opening();
    assert!(!anim.closing);
    assert_eq!(anim.alpha(), 0.0);

    for _ in 0..90 {
        let (_, closed) = anim.step(0.016);
        assert!(!closed);
    }
    assert!(anim.is_settled_open());
    assert!((anim.alpha() - 1.0).abs() < 0.01);
    assert!((anim.scale(0.88) - 1.0).abs() < 0.01);
    assert!(anim.y_offset(10.0).abs() < 0.05);

    // Begin symmetric close and interrupt mid-flight to reopen
    anim.begin_close();
    assert!(anim.closing);
    for _ in 0..6 {
        let (_, closed) = anim.step(0.016);
        assert!(!closed);
    }
    let mid_alpha = anim.alpha();
    assert!(mid_alpha > 0.1 && mid_alpha < 0.95);

    anim.begin_open();
    assert!(!anim.closing);
    assert!((anim.alpha() - mid_alpha).abs() < 0.001);
    for _ in 0..90 {
        let (_, closed) = anim.step(0.016);
        assert!(!closed);
    }
    assert!(anim.is_settled_open());

    // Complete full close
    anim.begin_close();
    let mut finished = false;
    for _ in 0..90 {
        let (_, closed) = anim.step(0.016);
        if closed {
            finished = true;
            break;
        }
    }
    assert!(finished);
    assert_eq!(anim.alpha(), 0.0);
}

#[test]
fn wave7a_animated_frame_timing_and_dismiss_spring_convergence() {
    assert_eq!(select_animated_frame_index(&[], 500), 0);
    let delays = [80u32, 120, 200]; // total 400ms
    assert_eq!(select_animated_frame_index(&delays, 0), 0);
    assert_eq!(select_animated_frame_index(&delays, 79), 0);
    assert_eq!(select_animated_frame_index(&delays, 80), 1);
    assert_eq!(select_animated_frame_index(&delays, 199), 1);
    assert_eq!(select_animated_frame_index(&delays, 200), 2);
    assert_eq!(select_animated_frame_index(&delays, 480), 1); // wraps cleanly

    let mut d = DismissAnim::new();
    let mut done = false;
    for _ in 0..120 {
        if d.step(0.016) {
            done = true;
            break;
        }
    }
    assert!(done);
    assert!(d.slide_t.value > 0.9);
    assert!(d.collapse_t.value <= 0.02);

    // Shelf dismiss removes item only once spring completes
    let mut cfg = AppConfig::default();
    cfg.phone_drop.paired_device = Some(crate::config::PairedPhoneDevice {
        phone_name: "TestPhone".into(),
        phone_lan_ip: "127.0.0.1".into(),
        phone_tailscale_ip: String::new(),
        phone_port: 1,
        paired_at_epoch: 1,
    });
    cfg.phone_drop.pair_token = "test_token".into();
    let mut app = AppState::new(cfg, String::new(), w7_test_monitors(), 1.0);
    let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
    let temp_p = std::env::temp_dir().join("wave7a_dismiss_dummy.txt");
    let _ = std::fs::write(&temp_p, b"ok");
    let now_s = crate::widgets::shelf::current_epoch_secs();
    app.shelf.items = vec![crate::widgets::shelf::ShelfEntry::from_path_with_meta(
        temp_p.clone(),
        now_s,
        false,
    )];
    app.execute_action(hwnd, UiAction::ShelfRemove(0));
    assert_eq!(app.shelf.items.len(), 1);
    assert!(app.shelf_dismiss_anims.contains_key(&temp_p));

    for _ in 0..120 {
        app.last_tick_ms = app.last_tick_ms.saturating_sub(16);
        let _ = app.step_frame();
        if app.shelf_dismiss_anims.is_empty() {
            break;
        }
    }
    assert!(app.shelf.items.is_empty());
    assert!(app.shelf_dismiss_anims.is_empty());
    let _ = std::fs::remove_file(&temp_p);
}

#[cfg(test)]
mod visual_wave7a {
    use super::*;
    use windows::core::PCWSTR;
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
        DestroyWindow, FindWindowW, GetWindowRect, PeekMessageW, ShowWindow, MSG, PM_REMOVE,
        SW_SHOWNA,
    };

    extern "system" {
        fn PrintWindow(hwnd: HWND, hdc_blt: windows::Win32::Graphics::Gdi::HDC, n_flags: u32)
            -> i32;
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
                bmp[i] = 240;
                bmp[i + 1] = (100 + y * 2).min(255) as u8;
                bmp[i + 2] = (50 + x * 3).min(255) as u8;
                bmp[i + 3] = 255;
            }
        }
        bmp
    }

    #[test]
    #[ignore]
    fn visual_wave7a_showcase() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let shot_dir = std::env::temp_dir().join("mynotch_wave7a_audit");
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

        // 1. Closed Notch with Focus Owner (zero duplicate Left Side Island)
        {
            let mut g = ctx.borrow_mut();
            g.app.media.has_session = false;
            g.app.media.is_playing = false;
            g.app.rec_state.active = false;
            g.app.focus_timer_running = true;
            g.app.focus_timer_rem_secs = 24.0 * 60.0 + 12.0;
            g.app.wake_collapsed();
            g.app.visibility_t.snap(1.0);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(18);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7a_01_closed_focus_owner.png"));

        // 2. Side Islands with Strict Mutual Exclusion (Media Center + Focus LEFT + Recording RIGHT)
        {
            let mut g = ctx.borrow_mut();
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
            g.app.media.title = "Midnight City".into();
            g.app.media.artist = "M83".into();
            g.app.media.artwork_revision = 1;
            g.app.media.thumbnail_bytes = make_test_bmp_bytes();
            g.app.rec_state.active = true;
            g.app.rec_state.elapsed_secs = 42.0;
            g.app.recompute_targets();
            g.app.side_focus.vis_t.snap(1.0);
            g.app.side_rec.vis_t.snap(1.0);
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(18);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7a_02_side_islands_mutual_exclusion.png"));

        // 3. PhoneTransfer Active + Emerald Completion Hold
        {
            let mut g = ctx.borrow_mut();
            let now = get_tick_ms();
            g.app.rec_state.active = false;
            g.app.focus_timer_running = false;
            g.app.media.is_playing = false;
            g.app.media.has_session = false;
            g.app.side_focus.vis_t.snap(0.0);
            g.app.side_rec.vis_t.snap(0.0);
            g.app.phone_progress_snap = PhoneTransferProgress {
                active: true,
                finished: false,
                success: false,
                sending: true,
                file_name: "Project_Presentation.pdf".into(),
                phone_name: "Pixel".into(),
                file_idx: 1,
                total_files: 1,
                bytes_done: 680,
                total_bytes: 1000,
                via_route: "LAN".into(),
                error: None,
                updated_tick_ms: now,
            };
            g.app.phone_progress_smooth.snap(0.68);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(16);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7a_03_phone_transfer_active.png"));

        {
            let mut g = ctx.borrow_mut();
            let now = get_tick_ms();
            g.app.phone_progress_snap.active = false;
            g.app.phone_progress_snap.finished = true;
            g.app.phone_progress_snap.success = true;
            g.app.phone_transfer_hold_until_ms = now + 2_500;
            g.app.phone_progress_smooth.snap(1.0);
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(10);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7a_04_phone_transfer_done.png"));

        // 4. Expanded Notch w/ Locked Header + Sliding Dock Capsule
        {
            let mut g = ctx.borrow_mut();
            g.app.phone_progress_snap.finished = false;
            g.app.phone_transfer_hold_until_ms = 0;
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
            g.app.expand_page(CarouselPage::Music);
            g.app.expand_t.snap(1.0);
            g.app.page_pos.snap(0.0);
            g.app.dock_hover = true;
            g.app.dock_t.snap(1.0);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(18);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7a_05_expanded_locked_header_dock_capsule.png"));

        // 5. Notification Inbox Opaque Layer + Grouped Card + Multi-Send Quick Reply + Media Attachment
        let att_img = shot_dir.join("sample_attach.bmp");
        let _ = std::fs::write(&att_img, make_test_bmp_bytes());
        {
            let mut g = ctx.borrow_mut();
            let now = get_tick_ms();
            g.app.dock_hover = false;
            g.app.dock_t.snap(0.0);
            g.app.notif_inbox.clear();
            g.app.push_rich_inbox_notification(
                StoredNotificationSource::Phone,
                "WhatsApp".into(),
                "Design Team".into(),
                "Updated Wave 7A motion specs attached".into(),
                true,
                "rep_design".into(),
                false,
                "sbn_design".into(),
                String::new(),
                Vec::new(),
                Some(att_img.clone()),
                None,
                false,
                None,
            );
            g.app.push_rich_inbox_notification(
                StoredNotificationSource::Phone,
                "WhatsApp".into(),
                "Design Team (2 messages)".into(),
                "Looks super fluid on OLED!".into(),
                true,
                "rep_design".into(),
                false,
                "sbn_design_2".into(),
                String::new(),
                Vec::new(),
                None,
                None,
                false,
                None,
            );
            g.app.notif_inbox_open = true;
            g.app.notif_inbox_t.snap(1.0);
            let nid = g.app.notif_inbox[0].id;
            g.app.inbox_reply_id = Some(nid);
            g.app.inbox_reply_text = "Shipping v0.87.0 now!".into();
            g.app.focused_field = FocusedField::NotificationReply;
            g.app.reply_sent_until_ms.insert(nid, now + 5_000);
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(16);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7a_06_notif_inbox_opaque_quick_reply.png"));

        // 6. Floating Basket Window
        crate::win32::basket_window::show_basket_near_cursor(hwnd, Some("Pixel 9"), 400, 400);
        crate::win32::basket_window::snap_open_for_audit();
        pump_messages(10);
        let b_cls: Vec<u16> = "NensFloatingBasketWindow\0".encode_utf16().collect();
        if let Ok(bhwnd) = unsafe { FindWindowW(PCWSTR(b_cls.as_ptr()), PCWSTR::null()) } {
            if !bhwnd.is_invalid() {
                crate::win32::basket_window::snap_open_for_audit();
                pump_messages(4);
                let mut br = windows::Win32::Foundation::RECT::default();
                unsafe {
                    let _ = GetWindowRect(bhwnd, &mut br);
                }
                capture_hwnd_png(
                    bhwnd,
                    (br.right - br.left).max(1),
                    (br.bottom - br.top).max(1),
                    shot_dir.join("wave7a_07_floating_basket.png"),
                );
                unsafe {
                    let _ = DestroyWindow(bhwnd);
                }
                pump_messages(20);
            }
        }

        // 7. Transform Studio Window
        crate::win32::transform_window::open_with_files(hwnd, vec![att_img.clone()], Vec::new());
        pump_messages(110);
        let t_cls: Vec<u16> = "NensTransformStudioWindow\0".encode_utf16().collect();
        if let Ok(thwnd) = unsafe { FindWindowW(PCWSTR(t_cls.as_ptr()), PCWSTR::null()) } {
            if !thwnd.is_invalid() {
                let mut tr = windows::Win32::Foundation::RECT::default();
                unsafe {
                    let _ = GetWindowRect(thwnd, &mut tr);
                }
                capture_hwnd_png(
                    thwnd,
                    (tr.right - tr.left).max(1),
                    (tr.bottom - tr.top).max(1),
                    shot_dir.join("wave7a_08_transform_studio.png"),
                );
                unsafe {
                    let _ = DestroyWindow(thwnd);
                }
                pump_messages(20);
            }
        }

        // 8. Settings Studio Window
        {
            let g = ctx.borrow();
            crate::win32::settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                crate::win32::settings_window::SettingsSection::Appearance,
            );
        }
        pump_messages(100);
        if let Some(shwnd) = crate::win32::settings_window::active_settings_hwnd() {
            let mut wr = windows::Win32::Foundation::RECT::default();
            unsafe {
                let _ = GetWindowRect(shwnd, &mut wr);
            }
            capture_hwnd_png(
                shwnd,
                (wr.right - wr.left).max(1),
                (wr.bottom - wr.top).max(1),
                shot_dir.join("wave7a_09_settings_studio.png"),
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
        println!("Saved Wave 7A audit PNGs to {}", shot_dir.display());
    }

    #[test]
    fn wave7c_mascot_anti_repeat_randomizer_never_repeats_more_than_twice() {
        // Test with all 20 enabled across 1,000 draws
        let enabled_all = [true; 20];
        let mut last = None;
        let mut streak = 0u8;
        let mut prev_run_expr = None;
        let mut run_len = 0usize;
        for step in 0..1000u64 {
            let seed = step.wrapping_mul(2654435761).wrapping_add(17);
            let (picked, next_count) = crate::app::pick_enabled_mascot_expression_anti_repeat(
                &enabled_all,
                seed,
                last,
                streak,
            );
            last = Some(picked);
            streak = next_count;
            if prev_run_expr == Some(picked) {
                run_len += 1;
            } else {
                prev_run_expr = Some(picked);
                run_len = 1;
            }
            assert!(
                run_len <= 2,
                "Expression {picked:?} repeated {run_len} times consecutively at draw {step}"
            );
        }

        // Stress test with only 2 expressions enabled and constant seed (worst-case RNG collisions!)
        let mut enabled_two = [false; 20];
        enabled_two[crate::config::MascotExpression::HeartGlow.index()] = true;
        enabled_two[crate::config::MascotExpression::ZenCalm.index()] = true;
        let mut last2 = None;
        let mut streak2 = 0u8;
        let mut prev2 = None;
        let mut run2 = 0usize;
        for step in 0..1000u64 {
            let (picked, next_count) = crate::app::pick_enabled_mascot_expression_anti_repeat(
                &enabled_two,
                42,
                last2,
                streak2,
            );
            last2 = Some(picked);
            streak2 = next_count;
            if prev2 == Some(picked) {
                run2 += 1;
            } else {
                prev2 = Some(picked);
                run2 = 1;
            }
            assert!(run2 <= 2, "2-expr stress test exceeded 2 repeats at draw {step}");
        }
    }

    #[test]
    fn wave7c_legacy_mascot_12_bool_migrates_to_20_and_preserves_tint() {
        let json = r#"{
            "mascot_eye_tint": [255, 255, 255],
            "mascot_expr_enabled": [true, false, true, true, false, true, true, true, true, false, true, true]
        }"#;
        let cfg: AppConfig = serde_json::from_str(json).expect("legacy 12-bool config should parse");
        assert_eq!(cfg.mascot_eye_tint, [255, 255, 255]);
        assert_eq!(cfg.mascot_expr_enabled.len(), 20);
        assert_eq!(cfg.mascot_expr_enabled[0], true);
        assert_eq!(cfg.mascot_expr_enabled[1], false);
        assert_eq!(cfg.mascot_expr_enabled[12], true);
        assert_eq!(cfg.mascot_expr_enabled[19], true);
        assert_eq!(crate::config::MascotExpression::ALL.len(), 20);
        assert_eq!(crate::config::FloatingLyricsStyle::ALL.len(), 10);
    }

    #[test]
    fn wave7c_focus_sub_tabs_and_transform_studio_defaults() {
        let mut app = AppState::new(AppConfig::default(), String::new(), w7_test_monitors(), 1.0);
        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        assert_eq!(app.focus_sub_tab, crate::app::FocusSubTab::Timer);
        app.execute_action(
            hwnd,
            crate::app::UiAction::FocusSetSubTab(crate::app::FocusSubTab::Sounds),
        );
        assert_eq!(app.focus_sub_tab, crate::app::FocusSubTab::Sounds);
        assert!((app.seg_focus_tab_t.target - 1.0).abs() < 0.01);

        let mut opts = crate::widgets::transform_studio::TransformOptions::default();
        assert_eq!(
            opts.save_target,
            crate::widgets::transform_studio::SaveTarget::Desktop
        );
        assert_eq!(
            crate::widgets::transform_studio::SaveTarget::ALL.len(),
            6
        );
        opts.save_target = crate::widgets::transform_studio::SaveTarget::CustomFolder;
        opts.custom_output_dir = Some(std::path::PathBuf::from("C:\\Temp\\Exports"));
        assert_eq!(opts.display_save_target(), "Exports");
    }

    #[test]
    #[ignore]
    fn visual_wave7c_showcase() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let shot_dir = std::env::current_dir()
            .unwrap_or_else(|_| std::env::temp_dir())
            .join("target")
            .join("wave7c_audit");
        let _ = std::fs::remove_dir_all(&shot_dir);
        let _ = std::fs::create_dir_all(&shot_dir);

        let mut cfg = AppConfig::default();
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.daily_glance_enabled = false;
        cfg.lyrics_mode = false;
        cfg.mascot_eyes_enabled = true;
        cfg.mascot_eye_tint = [255, 255, 255];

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

        // 1. Redesigned Bottom Dock (Music inline-expanding #1C1C20 active pill, zero glow, zero tooltip)
        {
            let mut g = ctx.borrow_mut();
            g.app.pinned = true;
            g.app.hovered = true;
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
            g.app.media.title = "Midnight City".into();
            g.app.media.artist = "M83".into();
            g.app.media.artwork_revision = 1;
            g.app.media.thumbnail_bytes = make_test_bmp_bytes();
            g.app.expand_page(CarouselPage::Music);
            g.app.expand_t.snap(1.0);
            g.app.page_pos.snap(0.0);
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
        settle(22);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7c_01_dock_redesigned_inline.png"));

        // 2. Focus Sub-Tab 1: Timer
        {
            let mut g = ctx.borrow_mut();
            g.app.dock_hover = false;
            g.app.dock_t.snap(0.0);
            g.app.focus_sub_tab = crate::app::FocusSubTab::Timer;
            g.app.seg_focus_tab_t.snap(0.0);
            g.app.focus_sub_trans_t.snap(1.0);
            g.app.expand_page(CarouselPage::Focus);
            g.app.expand_t.snap(1.0);
            let idx = g.app.page_slot(g.app.active_page).unwrap_or(0);
            g.app.page_pos.snap(idx as f32);
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(22);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7c_02_focus_timer_subtab.png"));

        // 3. Focus Sub-Tab 2: Sounds
        {
            let mut g = ctx.borrow_mut();
            g.app.focus_sub_tab = crate::app::FocusSubTab::Sounds;
            g.app.seg_focus_tab_t.snap(1.0);
            g.app.focus_sub_trans_t.snap(1.0);
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(22);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7c_03_focus_sounds_subtab.png"));

        // 4. Prayer Times Tab (Unified Sakkal Majalla Arabic + Celestial Day-Progression Arc on OLED)
        {
            let mut g = ctx.borrow_mut();
            g.app.expand_page(CarouselPage::Prayer);
            g.app.expand_t.snap(1.0);
            let idx = g.app.page_slot(g.app.active_page).unwrap_or(0);
            g.app.page_pos.snap(idx as f32);
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(22);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7c_04_prayer_times_arabic_oled.png"));

        // 5. Ask AI Cleaned (no Persona chip, no Web Search globe button)
        {
            let mut g = ctx.borrow_mut();
            g.app.expand_page(CarouselPage::Ai);
            g.app.expand_t.snap(1.0);
            let idx = g.app.page_slot(g.app.active_page).unwrap_or(0);
            g.app.page_pos.snap(idx as f32);
            g.app.recompute_targets();
            g.sync_window_geometry();
        }
        settle(22);
        capture_hwnd_png(hwnd, 1120, 540, shot_dir.join("wave7c_05_ask_ai_cleaned.png"));

        // 6. Borderless DirectComposition 4-Tile Basket Overlay
        crate::win32::basket_window::show_basket_near_cursor(hwnd, Some("Pixel 9"), 400, 400);
        crate::win32::basket_window::snap_open_for_audit();
        pump_messages(14);
        let b_cls: Vec<u16> = "NensFloatingBasketWindow\0".encode_utf16().collect();
        if let Ok(bhwnd) = unsafe { FindWindowW(PCWSTR(b_cls.as_ptr()), PCWSTR::null()) } {
            if !bhwnd.is_invalid() {
                crate::win32::basket_window::snap_open_for_audit();
                pump_messages(6);
                let mut br = windows::Win32::Foundation::RECT::default();
                unsafe {
                    let _ = GetWindowRect(bhwnd, &mut br);
                }
                capture_hwnd_png(
                    bhwnd,
                    (br.right - br.left).max(1),
                    (br.bottom - br.top).max(1),
                    shot_dir.join("wave7c_06_basket_borderless_60fps.png"),
                );
                unsafe {
                    let _ = DestroyWindow(bhwnd);
                }
                pump_messages(20);
            }
        }

        // 7. Transform Studio with Open Destination Dropdown Popover
        let att_img = shot_dir.join("sample_studio.bmp");
        let _ = std::fs::write(&att_img, make_test_bmp_bytes());
        crate::win32::transform_window::open_with_files(hwnd, vec![att_img.clone()], Vec::new());
        pump_messages(95);
        crate::win32::transform_window::snap_save_menu_for_audit(true);
        pump_messages(20);
        let t_cls: Vec<u16> = "NensTransformStudioWindow\0".encode_utf16().collect();
        if let Ok(thwnd) = unsafe { FindWindowW(PCWSTR(t_cls.as_ptr()), PCWSTR::null()) } {
            if !thwnd.is_invalid() {
                let mut tr = windows::Win32::Foundation::RECT::default();
                unsafe {
                    let _ = GetWindowRect(thwnd, &mut tr);
                }
                capture_hwnd_png(
                    thwnd,
                    (tr.right - tr.left).max(1),
                    (tr.bottom - tr.top).max(1),
                    shot_dir.join("wave7c_07_transform_studio_dropdown.png"),
                );
                unsafe {
                    let _ = DestroyWindow(thwnd);
                }
                pump_messages(20);
            }
        }

        // 8. Settings Appearance (20 Mascot Eyes Grid w/ White Tint Verified)
        {
            let g = ctx.borrow();
            crate::win32::settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                crate::win32::settings_window::SettingsSection::Appearance,
            );
        }
        pump_messages(100);
        crate::win32::settings_window::set_scroll_for_capture(115.0);
        pump_messages(15);
        if let Some(shwnd) = crate::win32::settings_window::active_settings_hwnd() {
            let mut wr = windows::Win32::Foundation::RECT::default();
            unsafe {
                let _ = GetWindowRect(shwnd, &mut wr);
            }
            capture_hwnd_png(
                shwnd,
                (wr.right - wr.left).max(1),
                (wr.bottom - wr.top).max(1),
                shot_dir.join("wave7c_08_settings_20_mascot_eyes.png"),
            );
            unsafe {
                let _ = DestroyWindow(shwnd);
            }
            pump_messages(20);
        }

        // 9. Settings Music & Lyrics (10 Floating Lyrics Styles Grid)
        {
            let g = ctx.borrow();
            crate::win32::settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                crate::win32::settings_window::SettingsSection::MediaAndHud,
            );
        }
        pump_messages(100);
        crate::win32::settings_window::set_scroll_for_capture(165.0);
        pump_messages(15);
        if let Some(shwnd) = crate::win32::settings_window::active_settings_hwnd() {
            let mut wr = windows::Win32::Foundation::RECT::default();
            unsafe {
                let _ = GetWindowRect(shwnd, &mut wr);
            }
            capture_hwnd_png(
                shwnd,
                (wr.right - wr.left).max(1),
                (wr.bottom - wr.top).max(1),
                shot_dir.join("wave7c_09_settings_10_lyrics_styles.png"),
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
        println!("Saved Wave 7C audit PNGs to {}", shot_dir.display());
    }
}
