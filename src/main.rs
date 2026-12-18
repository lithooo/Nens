//! MyNotch — Ultra-lightweight native Rust floating notch for Windows 10/11.

#![windows_subsystem = "windows"]

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod app;
mod config;
mod i18n;
mod logger;
mod render;
mod util;
mod widgets;
mod win32;
#[cfg(test)]
mod wave2_tests;
#[cfg(test)]
mod wave8_tests;
#[cfg(test)]
mod wave8b_tests;
#[cfg(test)]
mod wave9_tests;
#[cfg(test)]
mod wave10_tests;
#[cfg(test)]
mod visual_verify;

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
                let hz = ctx.borrow().app.display_refresh_hz.clamp(60, 144) as f64;
                Duration::from_secs_f64(1.0 / hz) // VRR-friendly 60/120/144Hz active pacing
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
