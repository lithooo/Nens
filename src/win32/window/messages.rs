use super::*;

pub(super) unsafe fn try_handle_system_or_app_msg(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    let res = match msg {
        WM_POWERBROADCAST => {
            with_ctx(|c| {
                if wparam.0 == PBT_POWERSETTINGCHANGE {
                    if let Some(disp_state) = extract_display_state(lparam) {
                        let now_off = disp_state == 0;
                        if now_off != c.app.display_off {
                            c.app.display_off = now_off;
                            if now_off {
                                c.app.audio_visualizer.set_active(false);
                            } else {
                                c.app.monitors = enumerate_monitors();
                                c.app.config.monitor_index = crate::win32::fullscreen::pick_non_excluded_monitor(
                                    &c.app.monitors,
                                    c.app.config.monitor_index,
                                    &c.app.config.excluded_monitors,
                                );
                                c.app.display_refresh_hz =
                                    crate::win32::fullscreen::query_display_refresh_hz();
                                c.sync_window_geometry();
                                c.app.dirty = true;
                            }
                            c.push_telemetry_demand();
                            c.sync_interact_timer();
                        }
                        return;
                    }
                }
                let is_resume = wparam.0 == PBT_APMRESUMEAUTOMATIC || wparam.0 == PBT_APMRESUMESUSPEND;
                if is_resume {
                    c.app.display_off = false;
                    c.app.monitors = enumerate_monitors();
                    c.app.config.monitor_index = crate::win32::fullscreen::pick_non_excluded_monitor(
                        &c.app.monitors,
                        c.app.config.monitor_index,
                        &c.app.config.excluded_monitors,
                    );
                    c.app.monitor_candidate = None;
                    c.app.display_refresh_hz = crate::win32::fullscreen::query_display_refresh_hz();
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.sync_window_geometry();
                    c.sync_fullscreen_visibility();
                    c.push_telemetry_demand();
                    c.sync_interact_timer();
                }
                let prev = c.app.battery;
                let mut updated = query_battery_state();
                if wparam.0 == PBT_POWERSETTINGCHANGE {
                    if let Some(pct) = extract_power_setting_percent(lparam) {
                        updated.percent = pct;
                    }
                }
                let changed = updated.on_ac != prev.on_ac
                    || updated.charging != prev.charging
                    || updated.percent != prev.percent;
                c.app.battery = updated;
                let next_dc = !updated.on_ac && updated.has_battery;
                if next_dc != c.app.on_dc_battery {
                    c.app.on_dc_battery = next_dc;
                    c.app.apply_motion_preset();
                    c.push_telemetry_demand();
                    c.sync_interact_timer();
                }
                let health_triggered = c.app.evaluate_battery_health_alerts(updated);
                if health_triggered {
                    c.sync_window_geometry();
                } else if updated.on_ac != prev.on_ac && c.app.config.hud.device_connections {
                    let ev = DeviceEventInfo {
                        kind: DeviceKind::Charger,
                        name: if updated.on_ac {
                            "AC Power Charger".into()
                        } else {
                            "Charger Unplugged".into()
                        },
                        connected: updated.on_ac,
                        battery_pct: Some(updated.percent),
                        charging: updated.on_ac,
                    };
                    logger::event(&format!(
                        "[devices] Charger event: connected={}, battery={}%",
                        ev.connected, updated.percent
                    ));
                    let dur_ms = if ev.kind == DeviceKind::Bluetooth { 3500 } else { 2800 };
                    c.app.device_event = Some(ev);
                    c.app.show_hud(HudKind::DeviceEvent, dur_ms);
                    c.sync_window_geometry();
                } else if is_resume
                    && c.app.config.daily_glance_enabled
                    && c.app.config.smart_greeting_on_wake
                {
                    logger::event("Power resume detected -> Smart Daily Greeting Pill");
                    c.app.trigger_smart_greeting(c.hwnd);
                    c.sync_window_geometry();
                } else if wparam.0 == PBT_APMPOWERSTATUSCHANGE
                    || wparam.0 == PBT_APMRESUMEAUTOMATIC
                    || (wparam.0 == PBT_POWERSETTINGCHANGE
                        && changed
                        && (updated.on_ac != prev.on_ac || updated.percent % 5 == 0))
                {
                    logger::event(&format!(
                        "Power/Battery HUD triggered: percent={}%, on_ac={}, charging={}",
                        updated.percent, updated.on_ac, updated.charging
                    ));
                    c.app.show_hud(HudKind::Battery, 2400);
                    c.sync_window_geometry();
                } else if changed {
                    c.app.dirty = true;
                }
            });
            LRESULT(1)
        }
        WM_DEVICECHANGE => {
            with_ctx(|c| {
                if !c.app.config.hud.device_connections {
                    return;
                }
                let now = get_tick_ms();
                if let Some(mut ev) = c.hud_monitors.handle_device_change(wparam, lparam, now) {
                    let paired_match = c.app.config.phone_drop.paired_device.as_ref().is_some_and(|d| {
                        let pn = d.phone_name.to_ascii_lowercase();
                        let en = ev.name.to_ascii_lowercase();
                        let token_hit = pn.split_whitespace().any(|w| w.len() >= 3 && en.contains(w));
                        en.contains("android")
                            || en.contains("iphone")
                            || en.contains("mtp")
                            || en.contains("adb")
                            || en.contains("phone")
                            || token_hit
                            || (!pn.is_empty() && (en.contains(&pn) || pn.contains(&en)))
                    });
                    if (ev.kind == DeviceKind::WiredPhone || (ev.kind == DeviceKind::Usb && paired_match))
                        && ev.connected
                    {
                        if now.saturating_sub(c.app.phone_last_usb_hud_ms) < 4000 {
                            return;
                        }
                        c.app.phone_last_usb_hud_ms = now;
                        c.app.phone_usb_plugged = true;
                        ev.kind = DeviceKind::WiredPhone;
                        ev.charging = true;
                        if let Some(ref d) = c.app.config.phone_drop.paired_device {
                            ev.name = friendly_phone_display_name(&d.phone_name);
                            ev.battery_pct = c.app.phone_battery_pct;
                            spawn_probe_phone_status(
                                c.hwnd,
                                d.clone(),
                                c.app.config.phone_drop.pair_token.clone(),
                                c.app.phone_pair_mailbox.clone(),
                            );
                        } else {
                            ev.name = friendly_phone_display_name(&ev.name);
                        }
                        logger::event(&format!(
                            "[devices] Wired phone connected: '{}' bat={:?}",
                            ev.name, ev.battery_pct
                        ));
                        c.app.device_event = Some(ev);
                        c.app.show_hud(HudKind::DeviceEvent, 3800);
                        c.sync_window_geometry();
                        return;
                    }
                    if ev.kind == DeviceKind::WiredPhone && !ev.connected {
                        c.app.phone_usb_plugged = false;
                    }
                    logger::event(&format!(
                        "[devices] {:?} event: name='{}' connected={} bat={:?}",
                        ev.kind, ev.name, ev.connected, ev.battery_pct
                    ));
                    let dur_ms = if ev.kind == DeviceKind::Bluetooth { 3500 } else { 2800 };
                    c.app.device_event = Some(ev);
                    c.app.show_hud(HudKind::DeviceEvent, dur_ms);
                    c.sync_window_geometry();
                }
            });
            LRESULT(1)
        }
        WM_TIMER => {
            let tid = wparam.0;
            if tid == TIMER_INTERACT_POLL {
                with_ctx(|c| {
                    c.poll_cursor_and_smart_huds(get_tick_ms());
                });
            } else if tid == TIMER_PRAYER_TICK {
                with_ctx(|c| {
                    let now = get_tick_ms();
                    let st = windows::Win32::System::SystemInformation::GetLocalTime();
                    if st.wMinute != c.last_header_minute {
                        if c.app.lifecycle == NotchLifecycle::Expanded {
                            c.last_header_minute = st.wMinute;
                            c.app.dirty = true;
                        } else if c.app.config.calendar_live_pill_enabled
                            && c.app.lifecycle != NotchLifecycle::Hidden
                        {
                            // Keep closed-Notch Live Calendar pill countdown text fresh minute-by-minute.
                            c.app.recompute_targets();
                            c.sync_window_geometry();
                            c.app.dirty = true;
                        }
                    }
                    c.app.maybe_sync_calendar_background(c.hwnd.0 as isize, false);
                    crate::config::poll_debounced_config_save();
                    let prev_pre = c.app.prayer.snapshot.as_ref().is_some_and(|s| s.reminder_is_pre_10m && s.active_reminder.is_some());
                    let arrived = c.app.prayer.update(&c.app.config.prayer, now);
                    let now_pre = c.app.prayer.snapshot.as_ref().is_some_and(|s| s.reminder_is_pre_10m && s.active_reminder.is_some());
                    if let Some(kind) = arrived {
                        logger::event(&format!(
                            "Prayer arrival reminder triggered: {} ({})",
                            kind.label(),
                            c.app.config.prayer.city
                        ));
                        if c.app.config.prayer.chime_enabled {
                            play_prayer_chime();
                        }
                        let date = (st.wYear as i32, st.wMonth as u32, st.wDay as u32);
                        if c.app.prayer.should_pause_media_once(
                            &c.app.config.prayer,
                            date,
                            kind,
                            c.app.media.is_playing,
                        ) {
                            if let Some(mc) = &c.app.media_ctrl {
                                mc.send(crate::widgets::media::MediaCommand::Pause);
                            }
                            logger::event(&format!(
                                "[prayer] one-shot media pause executed for {}",
                                kind.label()
                            ));
                        }
                        if !c.app.fullscreen_hidden && c.app.config.prayer.reminders_enabled {
                            c.app.wake_collapsed();
                            c.app.recompute_targets();
                            c.sync_window_geometry();
                        }
                    } else if !prev_pre && now_pre && !c.app.fullscreen_hidden {
                        c.app.wake_collapsed();
                        c.app.recompute_targets();
                        c.sync_window_geometry();
                    } else if let Some(snap) = &c.app.prayer.snapshot {
                        let cur_min = snap.seconds_remaining / 60;
                        let visible_prayer = (c.app.lifecycle == NotchLifecycle::Expanded
                            && c.app.active_page == CarouselPage::Prayer)
                            || (c.app.lifecycle == NotchLifecycle::Collapsed
                                && (c.app.config.show_prayer_in_idle_pill
                                    || c.app.config.prayer_pre_countdown_enabled)
                                && cur_min != c.last_prayer_minute);
                        if visible_prayer {
                            c.last_prayer_minute = cur_min;
                            c.app.recompute_targets();
                            c.sync_window_geometry();
                            c.app.dirty = true;
                        }
                    }

                    if c.app.hud_kind.is_some() && now >= c.app.hud_until_tick {
                        c.app.hud_kind = None;
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }
                    if c.app.active_notification.is_some() && now >= c.app.notif_expires_ms {
                        c.app.active_notification = None;
                        c.app.recompute_targets();
                        c.sync_window_geometry();
                        c.app.dirty = true;
                    }
                    if let Some((_, until)) = c.app.status_toast {
                        if now >= until {
                            c.app.status_toast = None;
                            c.app.toast_pill_t.set_target(0.0);
                            c.app.dirty = true;
                        }
                    } else if c.app.toast_pill_t.target > 0.01 {
                        c.app.toast_pill_t.set_target(0.0);
                    }

                    // Keep Windows per-user toast quiet synced + poll Focus Distraction Guard (~1.5s)
                    let focus_quiet = crate::widgets::focus_guard::should_suppress_focus_notifications(
                        c.app.focus_timer_running,
                        c.app.config.focus_mute_notifications,
                    );
                    crate::widgets::focus_guard::set_windows_toast_quiet(focus_quiet);
                    if c.app.focus_timer_running && c.app.config.focus_distraction_guard_enabled {
                        if now.saturating_sub(c.app.last_focus_guard_poll_ms) >= 1500 {
                            c.app.last_focus_guard_poll_ms = now;
                            let sampled = crate::widgets::focus_guard::sample_foreground_app()
                                .unwrap_or_default();
                            let _ = c.app.focus_guard.poll_sample(
                                now,
                                true,
                                true,
                                &sampled.0,
                                &sampled.1,
                                &c.app.config.focus_distraction_keywords,
                            );
                            let next_label = c.app.focus_guard.active_nudge().map(|s| s.to_string());
                            if next_label != c.app.focus_nudge_label {
                                let show = next_label.is_some();
                                c.app.focus_nudge_label = next_label;
                                c.app.focus_nudge_t.set_target(if show { 1.0 } else { 0.0 });
                                if show {
                                    c.app.wake_collapsed();
                                }
                                c.app.recompute_targets();
                                c.sync_window_geometry();
                                c.app.dirty = true;
                            }
                        }
                    } else {
                        c.app.focus_guard.reset();
                        if c.app.focus_nudge_label.is_some() {
                            c.app.focus_nudge_label = None;
                            c.app.focus_nudge_t.set_target(0.0);
                            c.app.recompute_targets();
                            c.sync_window_geometry();
                            c.app.dirty = true;
                        }
                    }

                    let widgets_open = c.app.lifecycle == NotchLifecycle::Expanded
                        && c.app.active_page == CarouselPage::Widgets;
                    let header_stats_active = c.app.config.show_header_system_stats
                        && (c.app.config.show_system_monitor || c.app.config.show_telemetry_pill);
                    let sys_visible = (header_stats_active || widgets_open)
                        && c.app.lifecycle != NotchLifecycle::Hidden
                        && c.app.lifecycle != NotchLifecycle::EyesPeek
                        && !c.app.fullscreen_hidden;
                    if !sys_visible && c.app.system_stats.is_some() {
                        c.app.system_stats = None;
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }
                    c.push_telemetry_demand();

                    if c.app.config.shelf_auto_clean_mins > 0 && (now / 1000) % 60 == 0 {
                        let removed = c.app.shelf.prune_expired(
                            c.app.config.shelf_auto_clean_mins,
                            crate::widgets::shelf::current_epoch_secs(),
                        );
                        if removed > 0 {
                            c.app.dirty = true;
                        }
                    }
                    if c.app.config.downloads_auto_shelf_ttl_mins > 0 && (now / 1000) % 60 == 0 {
                        let removed = c.app.shelf.prune_expired_downloads(
                            c.app.config.downloads_auto_shelf_ttl_mins,
                            crate::widgets::shelf::current_epoch_secs(),
                        );
                        if removed > 0 {
                            c.app.dirty = true;
                        }
                    }

                    // Trigger Daily Glance once per calendar day when desktop session is unlocked & active
                    if !unsafe { GetForegroundWindow() }.0.is_null() && !c.app.fullscreen_hidden {
                        if c.app.maybe_trigger_daily_glance(false) {
                            c.sync_window_geometry();
                        }
                    }

                    // Live Ticker 60s off-thread polling — strictly gated by WidgetId::LiveTicker enabled ("Off Switch = Off").
                    if crate::widgets::live_ticker::is_live_ticker_polling_allowed(&c.app.config)
                        && !c.app.display_off
                    {
                        let due = c.app.live_ticker.as_ref().is_none_or(|s| s.mode != c.app.config.live_ticker_mode)
                            || now.saturating_sub(c.app.live_ticker_last_poll_ms) >= 60_000;
                        if due {
                            c.app.live_ticker_last_poll_ms = now;
                            let query = crate::widgets::live_ticker::LiveTickerQuery::from_config(&c.app.config);
                            crate::widgets::live_ticker::spawn_live_ticker_fetch(
                                c.hwnd.0 as usize,
                                query,
                                c.app.live_ticker.clone(),
                            );
                        }
                    } else if c.app.live_ticker.is_some() {
                        c.app.live_ticker = None;
                    }

                    // Extended idle/hidden (>10s closed): release disposable thumbnail caches and trim OS working set once
                    if !c.app.idle_trimmed_for_close
                        && c.app.lifecycle != NotchLifecycle::Expanded
                        && !c.app.notif_inbox_open
                        && c.app.lightbox_target.is_none()
                        && !c.app.webcam_overlay_open
                        && !c.app.rec_state.active
                        && c.app
                            .closed_since_ms
                            .is_some_and(|t| now.saturating_sub(t) >= 10_000)
                    {
                        c.gpu.trim_caches(false, false);
                        c.app.trim_memory_caches();
                        crate::widgets::phone_drop::clear_file_thumb_cache();
                        crate::widgets::hud_monitors::trim_process_working_set();
                        c.app.idle_trimmed_for_close = true;
                    }

                    // 30s self-health RAM + cache cap monitor
                    if (now / 1000) % 30 == 0 {
                        c.gpu.enforce_thumb_cache_caps();
                        if (now / 1000) % 60 == 0 {
                            let notif_dir = crate::logger::log_dir().join("notif_media_cache");
                            let _ = crate::widgets::shelf::prune_cache_dir(&notif_dir, 24, 12 * 1024 * 1024);
                            let gal_dir = crate::widgets::phone_drop::phone_gallery_cache_dir();
                            let _ = crate::widgets::shelf::prune_cache_dir(&gal_dir, 36, 40 * 1024 * 1024);
                            let bat = query_battery_state();
                            c.app.battery = bat;
                            let next_dc = !bat.on_ac && bat.has_battery;
                            if next_dc != c.app.on_dc_battery {
                                c.app.on_dc_battery = next_dc;
                                c.app.apply_motion_preset();
                            }
                            if c.app.evaluate_battery_health_alerts(bat) {
                                c.sync_window_geometry();
                            }
                        }
                        let ram_mb = crate::widgets::hud_monitors::read_process_ram_mb();
                        let keep_webcam =
                            c.app.webcam_overlay_open || c.app.lifecycle == NotchLifecycle::Expanded;
                        let keep_lightbox = c.app.lightbox_target.is_some();
                        if ram_mb > 140
                            || (ram_mb > 110 && c.app.lifecycle != NotchLifecycle::Expanded)
                        {
                            c.gpu.trim_caches(keep_webcam, keep_lightbox);
                            c.app.trim_memory_caches();
                            if c.app.lifecycle != NotchLifecycle::Expanded {
                                crate::widgets::hud_monitors::trim_process_working_set();
                            }
                            let after_mb = crate::widgets::hud_monitors::read_process_ram_mb();
                            logger::info(&format!(
                                "[health] self-trim caches: RAM {ram_mb} MB -> {after_mb} MB"
                            ));
                        }
                    }

                    // Periodic lightweight Phone Drop reachability & battery probe (~every 45s if paired)
                    if let Some(dev) = c.app.config.phone_drop.paired_device.clone() {
                        if now.saturating_sub(c.app.phone_last_seen_ms) >= 45_000
                            && (now / 1000) % 45 == 0
                        {
                            spawn_probe_phone_status(
                                c.hwnd,
                                dev,
                                c.app.config.phone_drop.pair_token.clone(),
                                c.app.phone_pair_mailbox.clone(),
                            );
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_APP_MEDIA_CHANGED => {
            with_ctx(|c| {
                if let Some(ctrl) = &c.app.media_ctrl {
                    c.app.media = ctrl.snapshot();
                    c.app.media_unavailable = c.app.media.smtc_unavailable;
                    let next_sum = (
                        c.app.media.has_session,
                        c.app.media.is_playing,
                        c.app.media.title.clone(),
                        c.app.media.artist.clone(),
                    );
                    if next_sum != c.last_smtc_summary {
                        let (_, was_playing, prev_title, prev_artist) = &c.last_smtc_summary;
                        let resumed = !*was_playing && next_sum.1;
                        let track_changed = *prev_title != next_sum.2 || *prev_artist != next_sum.3;
                        if track_changed || resumed {
                            c.app.compact_marquee.reset();
                            c.app.expanded_media_marquee.reset();
                        }
                        c.last_smtc_summary = next_sum;
                        logger::event(&format!(
                            "SMTC update: has_session={}, playing={}, title={:?}, artist={:?}, dur_ms={}",
                            c.app.media.has_session,
                            c.app.media.is_playing,
                            c.app.media.title,
                            c.app.media.artist,
                            c.app.media.duration_ms
                        ));
                    }
                    c.gpu.sync_cached_bitmaps(
                        c.app.media.artwork_revision,
                        &c.app.media.thumbnail_bytes,
                        0,
                        None,
                    );
                    c.app.update_ambient_from_rgb(c.gpu.media_ambient_rgb);
                    c.app.update_liquid_palette(c.gpu.media_palette);
                    c.app.sync_remote_pc_status();
                    c.app.maybe_fetch_lyrics(c.hwnd.0 as usize);
                    if crate::widgets::live_ticker::is_live_ticker_polling_allowed(&c.app.config) {
                        c.app.live_ticker_last_poll_ms = get_tick_ms();
                        let query = crate::widgets::live_ticker::LiveTickerQuery::from_config(&c.app.config);
                        crate::widgets::live_ticker::spawn_live_ticker_fetch(
                            c.hwnd.0 as usize,
                            query,
                            c.app.live_ticker.clone(),
                        );
                    } else {
                        c.app.live_ticker = None;
                    }
                    c.sync_fullscreen_visibility();
                    if !c.app.config.onboarding_completed && !c.app.onboarding_active {
                        c.app.onboarding_active = true;
                        c.app.onboarding_step = 0;
                        c.app.onboarding_api_input = c.app.api_key.clone();
                        c.app.refresh_onboarding_qr();
                        c.app.expand_page(c.app.default_open_page());
                    }
                    if c.app.config.lyrics_mode && c.app.media.has_session && c.app.media.is_playing {
                        c.app.wake_collapsed();
                    } else {
                        c.app.check_track_change_toast();
                    }
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_LYRICS_DONE => {
            with_ctx(|c| {
                let items: Vec<_> = c
                    .app
                    .lyrics_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                for item in items {
                    c.app.lyrics_cache.insert(item.clone());
                    let cur_key = crate::widgets::lyrics::make_track_key(
                        &c.app.media.title,
                        &c.app.media.artist,
                    );
                    if item.key == cur_key {
                        c.app.current_lyrics = item;
                        c.app.lyrics_manual_offset = 0.0;
                        c.app.lyrics_scroll.snap(0.0);
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_VOLUME_CHANGED => {
            with_ctx(|c| {
                if let Some(ep) = &c.app.audio_endpoint {
                    c.app.volume = ep.current();
                    logger::event(&format!(
                        "Volume changed: {:.0}% muted={}",
                        c.app.volume.level * 100.0,
                        c.app.volume.muted
                    ));
                    c.app.sync_remote_pc_status();
                    c.app.show_hud(HudKind::Volume, 2200);
                    c.sync_window_geometry();
                }
            });
            LRESULT(0)
        }
        WM_APP_FOREGROUND_CHANGED => {
            with_ctx(|c| {
                c.sync_fullscreen_visibility();
            });
            LRESULT(0)
        }
        WM_APP_AI_CHUNK => {
            with_ctx(|c| {
                let chunks: Vec<_> = c
                    .app
                    .ai_stream_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                let mut changed = false;
                for ch in chunks {
                    if ch.request_id == c.app.ai_request_seq {
                        if let Some(turn) = c.app.ai_history.back_mut() {
                            match &mut turn.response {
                                Some(Ok(s)) => s.push_str(&ch.delta),
                                _ => turn.response = Some(Ok(ch.delta)),
                            }
                            changed = true;
                        }
                    }
                }
                if changed {
                    c.app.refresh_ai_code_snippets();
                    if c.app.ai_pin_to_bottom {
                        c.app.ai_scroll = c.app.ai_max_scroll;
                    }
                    c.app.recompute_targets();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_AI_DONE => {
            with_ctx(|c| {
                let items: Vec<_> = c
                    .app
                    .ai_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                for item in items {
                    if item.request_id == c.app.ai_request_seq {
                        c.app.ai_busy = false;
                        match &item.result {
                            Ok(txt) => logger::event(&format!(
                                "Gemini request #{} succeeded ({} chars)",
                                item.request_id,
                                txt.len()
                            )),
                            Err(err) => logger::error(&format!(
                                "Gemini request #{} failed: {err}",
                                item.request_id
                            )),
                        }
                        if let Some(turn) = c.app.ai_history.back_mut() {
                            turn.response = Some(item.result);
                            turn.model_used = item.model_used;
                            turn.fallback_from = item.fallback_from;
                            turn.web_grounded = item.web_grounded;
                            turn.latency_ms = Some(item.latency_ms);
                            turn.input_tokens = item.input_tokens;
                            turn.output_tokens = item.output_tokens;
                            turn.sources = item.sources;
                        }
                        c.app.refresh_ai_code_snippets();
                        c.app.sync_saved_chat_history();
                        if c.app.ai_pin_to_bottom {
                            c.app.ai_scroll = c.app.ai_max_scroll;
                        }
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_MODELS_DONE => {
            with_ctx(|c| {
                c.app.ai_models_busy = false;
                let items: Vec<_> = c
                    .app
                    .ai_models_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                for res in items {
                    match res {
                        Ok(list) => {
                            let n = list.len();
                            if matches!(c.app.config.ai_provider, crate::config::AiProvider::GeminiCloud) {
                                c.app.config.cached_ai_models = list;
                                let live_list = discovered_live_models();
                                if !live_list.is_empty() {
                                    c.app.config.cached_live_models = live_list;
                                    if !c
                                        .app
                                        .config
                                        .cached_live_models
                                        .iter()
                                        .any(|m| m == &c.app.config.ai_live_model)
                                    {
                                        c.app.config.ai_live_model =
                                            c.app.config.cached_live_models[0].clone();
                                    }
                                }
                                if !c
                                    .app
                                    .config
                                    .cached_ai_models
                                    .iter()
                                    .any(|m| m == &c.app.config.ai_model)
                                    || crate::config::is_deprecated_model(&c.app.config.ai_model)
                                {
                                    let pref = crate::widgets::gemini::pick_preferred_default_model(
                                        &c.app.config.cached_ai_models,
                                    );
                                    if !pref.is_empty() {
                                        c.app.config.ai_model = pref;
                                    }
                                }
                                let _ = crate::config::save_config(&c.app.config);
                                logger::event(&format!(
                                    "Refreshed {n} live Gemini models via API (active={})",
                                    c.app.config.ai_model
                                ));
                                let show_toast = c.app.ai_models_manual_refresh
                                    || (c.app.lifecycle == NotchLifecycle::Expanded
                                        && c.app.active_page == CarouselPage::Ai);
                                c.app.ai_models_manual_refresh = false;
                                if show_toast {
                                    c.app.set_status(format!("Discovered {n} Gemini models"));
                                }
                                settings_window::notify_models_refreshed(&c.app.config);
                            } else {
                                if c.app.config.local_ai_model.trim().is_empty() {
                                    if let Some(first) = list.first() {
                                        c.app.config.local_ai_model = first.clone();
                                    }
                                }
                                crate::widgets::gemini::set_active_ai_provider_config(
                                    c.app.config.ai_provider,
                                    c.app.config.effective_local_ai_base_url(),
                                    c.app.config.local_ai_model.clone(),
                                );
                                let _ = crate::config::save_config(&c.app.config);
                                logger::event(&format!(
                                    "Refreshed {n} local {:?} models (active={})",
                                    c.app.config.ai_provider,
                                    c.app.config.local_ai_model
                                ));
                                let show_toast = c.app.ai_models_manual_refresh
                                    || (c.app.lifecycle == NotchLifecycle::Expanded
                                        && c.app.active_page == CarouselPage::Ai);
                                c.app.ai_models_manual_refresh = false;
                                if show_toast {
                                    c.app.set_status(format!("Discovered {n} local models"));
                                }
                                settings_window::notify_models_refreshed(&c.app.config);
                            }
                        }
                        Err(err) => {
                            logger::warn(&format!("Gemini ListModels failed: {err}"));
                            c.app.set_status(err);
                            settings_window::notify_models_failed();
                        }
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_VOICE_TICK => {
            with_ctx(|c| {
                let rec = if c.app.dictation_active {
                    &c.app.dictation_audio
                } else {
                    &c.app.voice_recorder
                };
                if let Ok(vis) = rec.visual.lock() {
                    c.app.voice_visual = vis.clone();
                }
                c.app.recompute_targets();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_DRAG_ENTER => {
            with_ctx(|c| {
                logger::event("OLE DragEnter over Notch");
                c.app.drag_woke_notch = matches!(
                    c.app.lifecycle,
                    NotchLifecycle::Hidden | NotchLifecycle::EyesPeek
                );
                c.app.drag_hover = true;
                c.app.fullscreen_hidden = false;
                if !(c.app.lifecycle == NotchLifecycle::Expanded && c.app.active_page == CarouselPage::Ai) {
                    c.app.shelf_mode = ShelfMode::Files;
                    c.app.seg_shelf_t.snap(0.0);
                    c.app.drag_overlay_t.snap(1.0);
                    c.app.expand_page(CarouselPage::Shelf);
                    c.app.prev_page = None;
                    c.app.page_transition_t.snap(1.0);
                    c.app.page_transition_distance = 0;
                    if let Some(slot) = c.app.page_slot(CarouselPage::Shelf) {
                        c.app.page_pos.snap(slot as f32);
                    }
                    c.app.dock_hover = false;
                }
                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                c.app.recompute_targets();
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_DRAG_LEAVE => {
            with_ctx(|c| {
                logger::event("OLE DragLeave from Notch");
                c.app.drag_hover = false;
                c.app.drag_over_phone_drop = false;
                if c.app.drag_woke_notch {
                    c.app.drag_woke_notch = false;
                    c.app.collapsed_via_outside_click = true;
                    c.app.collapse_to_pill();
                } else {
                    c.app.recompute_targets();
                }
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_DRAG_OVER => {
            with_ctx(|c| {
                let pt_opt = c.app.drop_mailbox.lock().ok().and_then(|g| g.hover_screen_pt);
                if let Some((sx, sy)) = pt_opt {
                    let mut pt = POINT { x: sx, y: sy };
                    unsafe {
                        let _ = ScreenToClient(c.hwnd, &mut pt);
                    }
                    let dx = pt.x as f32 / c.app.dpi_scale.max(1.0);
                    let dy = pt.y as f32 / c.app.dpi_scale.max(1.0);
                    c.app.cursor_pos = (dx, dy);
                    c.app.dirty = true;
                }
                let over_phone = pt_opt.is_some_and(|(sx, sy)| {
                    if c.app.lifecycle != NotchLifecycle::Expanded
                        || c.app.active_page != CarouselPage::Shelf
                        || c.app.shelf_mode != crate::app::ShelfMode::Files
                    {
                        return false;
                    }
                    let mut pt = POINT { x: sx, y: sy };
                    unsafe {
                        let _ = ScreenToClient(c.hwnd, &mut pt);
                    }
                    let dx = pt.x as f32 / c.app.dpi_scale.max(1.0);
                    let dy = pt.y as f32 / c.app.dpi_scale.max(1.0);
                    c.app
                        .shelf_phone_drop_bounds_dip
                        .is_some_and(|(l, t, r, b)| dx >= l && dx <= r && dy >= t && dy <= b)
                });
                if c.app.drag_over_phone_drop != over_phone {
                    c.app.drag_over_phone_drop = over_phone;
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_FILES_DROPPED => {
            with_ctx(|c| {
                let sx = (wparam.0 & 0xFFFF) as i16 as i32;
                let sy = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut pt = POINT { x: sx, y: sy };
                unsafe {
                    let _ = ScreenToClient(c.hwnd, &mut pt);
                }
                let client_dip = (
                    pt.x as f32 / c.app.dpi_scale.max(1.0),
                    pt.y as f32 / c.app.dpi_scale.max(1.0),
                );
                let paths = c
                    .app
                    .drop_mailbox
                    .lock()
                    .map(|mut g| g.paths.drain(..).collect::<Vec<_>>())
                    .unwrap_or_default();
                if !paths.is_empty() {
                    c.app.handle_dropped_files_at(c.hwnd, paths, Some(client_dip));
                    c.sync_window_geometry();
                }
            });
            LRESULT(0)
        }
        WM_APP_SETTINGS_UPDATED => {
            if let Some(upd) = settings_window::take_pending_update() {
                with_ctx(|c| {
                    let prev_hk = c.app.config.ai_hotkey;
                    let prev_snip = c.app.config.snip_hotkey;
                    let prev_ocr = c.app.config.ocr_hotkey;
                    let prev_qai = c.app.config.ai_quick_action_hotkey;
                    let prev_rec = c.app.config.recorder_hotkey;
                    let prev_dict = c.app.config.dictation_hotkey;
                    let prev_tr = c.app.config.translate_hotkey;
                    let prev_cp_en = c.app.config.command_palette_enabled;
                    let prev_cp_hk = c.app.config.command_palette_hotkey;
                    let prev_vis_style = c.app.config.visualizer_style;
                    let prev_vis_en = c.app.config.visualizer_enabled;
                    c.app.config = upd.config;
                    if c.app.config.visualizer_style != prev_vis_style
                        || c.app.config.visualizer_enabled != prev_vis_en
                    {
                        c.app.pill_trans_active = false;
                        c.app.pill_snapshot_valid = false;
                        c.app.dirty = true;
                    }
                    c.app.api_key = upd.api_key;
                    apply_capture_exclusion(c.hwnd, c.app.config.exclude_from_capture);
                    crate::widgets::audio_power::set_configured_loopback_device_id(
                        c.app.config.recorder.audio_output_device_id.clone(),
                    );
                    if matches!(
                        c.app.config.media_bg_mode,
                        crate::config::MediaBgMode::DesktopWallpaperAdaptive
                    ) {
                        spawn_sample_wallpaper_palette(c.hwnd.0 as usize);
                    }
                    ocr::set_ocr_runtime_config(
                        c.app.config.ocr_language,
                        c.app.config.ocr_use_gemini_vision,
                        c.app.config.ocr_vision_fallback,
                        c.app.api_key.clone(),
                    );
                    crate::widgets::gemini::set_active_ai_provider_config(
                        c.app.config.ai_provider,
                        c.app.config.effective_local_ai_base_url(),
                        c.app.config.local_ai_model.clone(),
                    );
                    if c.app.config.ai_hotkey != prev_hk {
                        let _ = register_ai_hotkey(c.hwnd, c.app.config.ai_hotkey);
                    }
                    if c.app.config.snip_hotkey != prev_snip {
                        let _ = register_snip_hotkey(c.hwnd, c.app.config.snip_hotkey);
                    }
                    if c.app.config.ocr_hotkey != prev_ocr {
                        let _ = register_ocr_hotkey(c.hwnd, c.app.config.ocr_hotkey);
                    }
                    if c.app.config.ai_quick_action_hotkey != prev_qai {
                        let _ = register_quick_ai_hotkey(c.hwnd, c.app.config.ai_quick_action_hotkey);
                    }
                    if c.app.config.recorder_hotkey != prev_rec {
                        let _ = register_recorder_hotkey(c.hwnd, c.app.config.recorder_hotkey);
                    }
                    if c.app.config.dictation_hotkey != prev_dict {
                        let _ = register_dictation_hotkey(c.hwnd, c.app.config.dictation_hotkey);
                    }
                    if c.app.config.translate_hotkey != prev_tr {
                        let _ = register_translate_hotkey(c.hwnd, c.app.config.translate_hotkey);
                    }
                    if c.app.config.command_palette_enabled != prev_cp_en
                        || c.app.config.command_palette_hotkey != prev_cp_hk
                    {
                        if c.app.config.command_palette_enabled {
                            let _ = register_command_palette_hotkey(
                                c.hwnd,
                                c.app.config.command_palette_hotkey,
                            );
                        } else {
                            unregister_command_palette_hotkey(c.hwnd);
                        }
                    }
                    crate::widgets::focus_guard::set_windows_toast_quiet(
                        crate::widgets::focus_guard::should_suppress_focus_notifications(
                            c.app.focus_timer_running,
                            c.app.config.focus_mute_notifications,
                        ),
                    );
                    if c.app.screen_recorder.is_recording() {
                        let exclude = c.app.config.exclude_from_capture && !c.app.config.recorder_include_nens;
                        apply_capture_exclusion(c.hwnd, exclude);
                        crate::win32::floating_widget::set_all_floating_capture_excluded(exclude);
                    }
                    c.app
                        .notification_monitor
                        .set_muted_apps(&c.app.config.muted_notification_apps);
                    if !c.app.config.show_system_monitor {
                        c.app.system_stats = None;
                    }
                    if !c.app.config.privacy_indicators_enabled {
                        c.app.privacy = Default::default();
                    }
                    c.app.ensure_valid_active_page();
                    c.app.notification_monitor.set_enabled(
                        c.hwnd,
                        c.app.config.notifications_in_notch_enabled,
                    );
                    if !c.app.config.notifications_in_notch_enabled {
                        c.app.active_notification = None;
                    }
                    if !c.app.config.process_monitor_enabled {
                        let _ = c.app.process_monitor.poll(false, get_tick_ms());
                    }
                    let _ = c.app.prayer.update(&c.app.config.prayer, get_tick_ms());
                    c.app.focus_sounds.set_volume(c.app.config.focus_sound_volume);
                    if c.app.config.focus_custom_audio_enabled
                        && !c.app.config.focus_custom_audio_path.trim().is_empty()
                    {
                        c.app.focus_sounds.set_custom_audio(
                            &c.app.config.focus_custom_audio_path,
                            true,
                        );
                    } else {
                        c.app.focus_sounds.set_preset(c.app.config.focus_sound_preset);
                    }
                    let peek_iv_ms =
                        (c.app.config.mascot_peek_interval_secs.clamp(5.0, 300.0) * 1000.0) as u64;
                    let now_tick = get_tick_ms();
                    if c.app.peek_next_ms > now_tick + peek_iv_ms {
                        c.app.peek_next_ms = now_tick + peek_iv_ms;
                    }
                    c.app.apply_motion_preset();
                    c.sync_clipboard_listener();
                    if c.app.config.downloads_auto_shelf_enabled {
                        if let Some(ref w) = c.downloads_watcher {
                            w.set_enabled(true);
                        } else {
                            c.downloads_watcher = Some(DownloadsWatcher::start(
                                c.hwnd,
                                c.downloads_mailbox.clone(),
                                true,
                                c.app.config.phone_drop.effective_receive_dir(),
                            ));
                        }
                    } else if let Some(mut w) = c.downloads_watcher.take() {
                        w.stop();
                    }
                    let need_rebind = c
                        .app
                        .phone_drop_daemon
                        .as_ref()
                        .is_none_or(|d| d.listen_port() != c.app.config.phone_drop.listen_port);
                    if need_rebind {
                        if let Some(mut old) = c.app.phone_drop_daemon.take() {
                            old.stop_now();
                        }
                        match PhoneDropDaemon::start(
                            c.hwnd,
                            &c.app.config.phone_drop,
                            c.app.phone_drop_mailbox.clone(),
                            c.app.phone_pair_mailbox.clone(),
                            c.app.phone_progress.clone(),
                            c.app.phone_continuity_mailbox.clone(),
                            c.app.phone_remote_status.clone(),
                        ) {
                            Ok(d) => c.app.phone_drop_daemon = Some(d),
                            Err(e) => logger::warn(&format!("[phone-drop] rebind failed: {e}")),
                        }
                    } else if let Some(ref d) = c.app.phone_drop_daemon {
                        d.sync_config(&c.app.config.phone_drop);
                    }
                    if c.app.config.phone_drop.paired_device.is_none() {
                        c.app.phone_live_route = PhoneConnectionRoute::Unpaired;
                        c.app.phone_battery_pct = None;
                        c.app.phone_charging = false;
                        c.app.phone_last_battery_alert = None;
                        crate::widgets::phone_drop::clear_replay_cache();
                        crate::widgets::phone_drop::set_peer_aes_gcm_supported(false);
                        c.app.refresh_onboarding_qr();
                    }
                    settings_window::set_phone_status_snapshot(
                        c.app.phone_live_route,
                        c.app.phone_battery_pct,
                        Some(c.app.phone_charging),
                    );
                    c.app.maybe_fetch_lyrics(c.hwnd.0 as usize);
                    if crate::widgets::live_ticker::is_live_ticker_polling_allowed(&c.app.config) {
                        c.app.live_ticker_last_poll_ms = get_tick_ms();
                        let query = crate::widgets::live_ticker::LiveTickerQuery::from_config(&c.app.config);
                        crate::widgets::live_ticker::spawn_live_ticker_fetch(
                            c.hwnd.0 as usize,
                            query,
                            c.app.live_ticker.clone(),
                        );
                    } else {
                        c.app.live_ticker = None;
                    }
                    c.sync_fullscreen_visibility();
                    if !c.app.config.onboarding_completed && !c.app.onboarding_active {
                        c.app.onboarding_active = true;
                        c.app.onboarding_step = 0;
                        c.app.onboarding_api_input = c.app.api_key.clone();
                        c.app.refresh_onboarding_qr();
                        c.app.expand_page(c.app.default_open_page());
                    }
                    c.app.sync_focus_sound_mix();
                    crate::widgets::virtual_cam::sync_virtual_cam_bridge(
                        c.app.config.phone_drop.virtual_cam_enabled,
                        c.app.config.phone_drop.virtual_cam_port,
                    );
                    if let Some(ref w) = c.downloads_watcher {
                        w.set_enabled(c.app.config.downloads_auto_shelf_enabled);
                    }
                    c.app.set_status("Settings updated");
                    c.app.maybe_sync_calendar_background(c.hwnd.0 as isize, true);
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.sync_fullscreen_visibility();
                    crate::win32::floating_widget::sync_floating_widgets(c.hwnd, &c.app);
                    c.push_telemetry_demand();
                    c.sync_interact_timer();
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        x if x == crate::win32::floating_widget::WM_APP_FLOATING_WIDGET_EVENT => {
            let events = crate::win32::floating_widget::take_floating_widget_events();
            with_ctx(|c| {
                for ev in events {
                    match ev {
                        crate::win32::floating_widget::FloatingWidgetEvent::Moved(id, nx, ny) => {
                            let slot = c.app.config.widget_slot_mut(id);
                            slot.floating_x = Some(nx);
                            slot.floating_y = Some(ny);
                            crate::config::request_debounced_config_save(&c.app.config, 350);
                        }
                        crate::win32::floating_widget::FloatingWidgetEvent::Action(act) => {
                            c.handle_action(act);
                        }
                    }
                }
                crate::win32::floating_widget::sync_floating_widgets(c.hwnd, &c.app);
                c.push_telemetry_demand();
                c.sync_interact_timer();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        x if x == crate::win32::floating_widget::WM_APP_WIDGET_DRAG_HOVER => {
            if let Some(id) = crate::config::WidgetId::ALL.get(wparam.0).copied() {
                with_ctx(|c| {
                    c.app.on_floating_widget_drag_hover(id);
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.sync_window_geometry();
                    c.sync_interact_timer();
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        x if x == crate::win32::floating_widget::WM_APP_WIDGET_DRAG_LEAVE => {
            if let Some(id) = crate::config::WidgetId::ALL.get(wparam.0).copied() {
                with_ctx(|c| {
                    c.app.on_floating_widget_drag_leave(id);
                    c.sync_window_geometry();
                    c.sync_interact_timer();
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        x if x == crate::win32::floating_widget::WM_APP_WIDGET_DRAG_DROP => {
            if let Some(id) = crate::config::WidgetId::ALL.get(wparam.0).copied() {
                with_ctx(|c| {
                    c.app.on_floating_widget_drag_drop(id);
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.sync_window_geometry();
                    crate::win32::floating_widget::sync_floating_widgets(c.hwnd, &c.app);
                    c.push_telemetry_demand();
                    c.sync_interact_timer();
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        WM_APP_OCR_DONE => {
            let ocr_res = ocr::take_ocr_result();
            with_ctx(|c| {
                c.app.fullscreen_hidden = false;
                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                match ocr_res {
                    Some(Ok(txt)) => {
                        let _ = clipboard::write_text(c.hwnd, &txt);
                        let clean: String = txt.split_whitespace().collect::<Vec<_>>().join(" ");
                        c.app.ocr_copied_preview = clean.chars().take(44).collect();
                        c.app.show_hud(HudKind::OcrCopied, 2600);
                        c.app.set_status("Text copied");
                        c.sync_window_geometry();
                    }
                    Some(Err(err)) => {
                        c.app.set_status(err);
                        c.sync_window_geometry();
                    }
                    None => {}
                }
            });
            LRESULT(0)
        }
        WM_APP_MEDIA_PREVIEW_EVENT | WM_APP_PDF_PAGE_READY => {
            with_ctx(|c| {
                c.app.recompute_targets();
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_WIN_NOTIFICATION => {
            with_ctx(|c| {
                let batch: Vec<_> = c
                    .app
                    .notification_monitor
                    .mailbox
                    .lock()
                    .ok()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                for item in &batch {
                    c.app.push_inbox_notification(
                        StoredNotificationSource::Windows,
                        item.app_name.clone(),
                        item.title.clone(),
                        item.body.clone(),
                        true,
                        String::new(),
                        false,
                    );
                }
                if let Some(n) = batch.into_iter().last() {
                    if !c.app.deep_focus_active
                        && !crate::widgets::focus_guard::should_suppress_focus_notifications(
                            c.app.focus_timer_running,
                            c.app.config.focus_mute_notifications,
                        )
                        && !crate::widgets::hud_monitors::should_suppress_notif_for_meeting(
                            c.app.config.meeting_auto_dnd_enabled,
                            c.app.meeting_active,
                        )
                        && c.app.config.notifications_in_notch_enabled
                        && !c.app.fullscreen_hidden
                    {
                        c.app.mascot_notif_peek_until_ms = get_tick_ms() + 3_200;
                        c.app.active_notification = Some(n);
                        c.app.notif_expires_ms = get_tick_ms() + 4500;
                        c.app.notif_reply_open = false;
                        c.app.notif_reply_text.clear();
                        if c.app.lifecycle == NotchLifecycle::Hidden || c.app.lifecycle == NotchLifecycle::EyesPeek {
                            c.app.wake_collapsed();
                        } else {
                            c.app.recompute_targets();
                        }
                        c.sync_window_geometry();
                        c.app.dirty = true;
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_WEBCAM_FRAME => {
            with_ctx(|c| {
                if let Ok(st) = c.app.webcam.state.lock() {
                    c.app.webcam_frame = st.clone();
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_RECORD_REGION_SELECTED => {
            if let Some(rr) = snip::take_record_region_result() {
                with_ctx(|c| {
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.app.config.recorder.format = rr.format;
                    c.app.begin_recording_at_rect(c.hwnd, rr.x, rr.y, rr.w, rr.h);
                    c.sync_window_geometry();
                });
            }
            LRESULT(0)
        }
        WM_APP_REC_TICK => {
            with_ctx(|c| {
                if let Ok(st) = c.app.screen_recorder.state.lock() {
                    c.app.rec_state = st.clone();
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_REC_DONE => {
            with_ctx(|c| {
                c.app.screen_recorder
                    .stop_with_capture_policy(c.app.config.exclude_from_capture);
                let (completed, err_opt) = if let Ok(mut st) = c.app.screen_recorder.state.lock() {
                    let p = st.completed_path.take();
                    let e = st.last_error.take();
                    st.active = false;
                    st.paused = false;
                    c.app.rec_state = st.clone();
                    (p, e)
                } else {
                    (None, None)
                };
                if let Some(path) = completed {
                    c.app.rec_last_path = Some(path.clone());
                    c.app.rec_trim_start_frac = 0.0;
                    c.app.rec_trim_end_frac = 1.0;
                    let fname = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("recording")
                        .to_string();
                    if c.app.config.recorder.auto_add_shelf {
                        c.app.shelf.add_paths(vec![path]);
                        c.app.shelf_mode = crate::app::ShelfMode::Files;
                        c.app.expand_page(CarouselPage::Shelf);
                        c.app.set_status(format!("Saved {fname} -> Shelf"));
                    } else {
                        c.app.set_status(format!("Saved {fname}"));
                    }
                    if let Some(dev) = c.app.config.phone_drop.paired_device.clone() {
                        crate::widgets::phone_drop::spawn_send_pc_event_to_phone(
                            dev,
                            c.app.config.phone_drop.pair_token.clone(),
                            "recording",
                            "Screen Recording Saved",
                            &format!("{fname} saved on PC"),
                        );
                    }
                } else if let Some(err) = err_opt {
                    c.app.set_status(err);
                }
                c.app.recompute_targets();
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_TRANSLATE_DONE => {
            if let Some(res) = take_translate_result() {
                with_ctx(|c| {
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.app.apply_translation_result(res);
                    c.sync_window_geometry();
                });
            }
            LRESULT(0)
        }
        WM_APP_WEATHER_UPDATED => {
            if let Some(snap) = take_weather_update() {
                with_ctx(|c| {
                    c.app.local_weather = Some(snap);
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        x if x == crate::widgets::live_ticker::WM_APP_LIVE_TICKER_UPDATED => {
            if let Some(snap) = crate::widgets::live_ticker::take_live_ticker_update() {
                with_ctx(|c| {
                    c.app.live_ticker = Some(snap);
                    crate::win32::floating_widget::sync_floating_widgets(c.hwnd, &c.app);
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        WM_APP_WALLPAPER_PALETTE => {
            let pal = WALLPAPER_PALETTE_MAILBOX
                .get_or_init(|| std::sync::Mutex::new(None))
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            if let Some(p) = pal {
                with_ctx(|c| {
                    c.app.wallpaper_palette = Some(p);
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        WM_APP_TTS_EVENT => {
            with_ctx(|c| {
                c.app.tts_state = c.app.tts.snapshot();
                if let Some(err) = &c.app.tts_state.last_error {
                    c.app.set_status(err.clone());
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_LIVE_EVENT => {
            with_ctx(|c| {
                c.app.refresh_live_state();
            });
            LRESULT(0)
        }
        WM_APP_PHONE_PAIR_UPDATE => {
            with_ctx(|c| {
                if let Some(upd) = c.app.phone_pair_mailbox.lock().ok().and_then(|mut g| g.take()) {
                    let now = get_tick_ms();
                    let prev_dev = c.app.config.phone_drop.paired_device.clone();
                    let changed_dev = upd.via_route != PhoneConnectionRoute::Offline
                        && prev_dev.as_ref().is_none_or(|p| {
                            p.phone_name != upd.device.phone_name
                                || p.phone_lan_ip != upd.device.phone_lan_ip
                                || p.phone_tailscale_ip != upd.device.phone_tailscale_ip
                                || p.phone_port != upd.device.phone_port
                        });
                    c.app.phone_live_route = upd.via_route;
                    if let Some(b) = upd.battery_pct {
                        c.app.phone_battery_pct = Some(b);
                        if c.app.hud_kind == Some(HudKind::DeviceEvent) {
                            if let Some(ref mut dev_ev) = c.app.device_event {
                                if dev_ev.kind == DeviceKind::WiredPhone {
                                    dev_ev.battery_pct = Some(b);
                                }
                            }
                        }
                    }
                    if let Some(chg) = upd.charging {
                        c.app.phone_charging = chg;
                    }
                    let was_usb = c.app.phone_usb_plugged;
                    if let Some(usb) = upd.plugged_usb {
                        c.app.phone_usb_plugged = usb;
                        if usb && !was_usb && c.app.config.hud.device_connections
                            && now.saturating_sub(c.app.phone_last_usb_hud_ms) >= 4000
                            && !c.app.fullscreen_hidden
                        {
                            c.app.phone_last_usb_hud_ms = now;
                            c.app.device_event = Some(DeviceEventInfo {
                                kind: DeviceKind::WiredPhone,
                                name: friendly_phone_display_name(&upd.device.phone_name),
                                connected: true,
                                battery_pct: c.app.phone_battery_pct,
                                charging: true,
                            });
                            let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                            c.app.show_hud(HudKind::DeviceEvent, 3800);
                            c.sync_window_geometry();
                        }
                    }
                    if upd.via_route != PhoneConnectionRoute::Offline {
                        c.app.phone_last_seen_ms = get_tick_ms();
                        if upd.is_new_pair || changed_dev {
                            c.app.config.phone_drop.upsert_paired_device(upd.device.clone());
                        }
                    }
                    if upd.is_new_pair || changed_dev {
                        let _ = crate::config::save_config(&c.app.config);
                        if let Some(ref d) = c.app.phone_drop_daemon {
                            d.sync_config(&c.app.config.phone_drop);
                        }
                    }
                    settings_window::set_phone_status_snapshot(
                        c.app.phone_live_route,
                        c.app.phone_battery_pct,
                        Some(c.app.phone_charging),
                    );
                    if upd.is_new_pair {
                        c.app.set_status(format!("Paired with {} ✓", upd.device.phone_name));
                        if !c.app.fullscreen_hidden {
                            c.app.fullscreen_hidden = false;
                            let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                            c.app.show_hud(HudKind::PhoneTransfer, 3800);
                            c.sync_window_geometry();
                        }
                    } else if c.app.config.phone_drop.phone_battery_alerts
                        && upd.via_route != PhoneConnectionRoute::Offline
                        && !c.app.fullscreen_hidden
                    {
                        if let Some(bat) = upd.battery_pct {
                            if bat == 100 && c.app.phone_charging && c.app.phone_last_battery_alert != Some(100) {
                                c.app.phone_last_battery_alert = Some(100);
                                let now = get_tick_ms();
                                c.app.phone_notif_banner = None;
                                c.app.phone_continuity_banner = Some(PhoneContinuityBanner::Generic {
                                    title: format!("{} Fully Charged (100%)", upd.device.phone_name),
                                    subtitle: "Unplug charger".into(),
                                    is_err: false,
                                    expires_ms: now + 4500,
                                });
                                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                c.app.show_hud(HudKind::PhoneContinuity, 4500);
                                c.sync_window_geometry();
                            } else if bat <= 15 && !c.app.phone_charging && c.app.phone_last_battery_alert != Some(15) {
                                c.app.phone_last_battery_alert = Some(15);
                                let now = get_tick_ms();
                                c.app.phone_notif_banner = None;
                                c.app.phone_continuity_banner = Some(PhoneContinuityBanner::Generic {
                                    title: format!("{} Low Battery ({bat}%)", upd.device.phone_name),
                                    subtitle: "Connect charger soon".into(),
                                    is_err: true,
                                    expires_ms: now + 5200,
                                });
                                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                c.app.show_hud(HudKind::PhoneContinuity, 5200);
                                c.sync_window_geometry();
                            } else if (20..=95).contains(&bat) {
                                c.app.phone_last_battery_alert = None;
                            }
                        }
                    }
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_PHONE_PROGRESS => {
            with_ctx(|c| {
                let now = get_tick_ms();
                if let Ok(pg) = c.app.phone_progress.lock() {
                    c.app.phone_progress_snap = pg.clone();
                }
                let snap = c.app.phone_progress_snap.clone();
                if !c.app.fullscreen_hidden {
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    if c.app.lifecycle == NotchLifecycle::Hidden
                        || c.app.lifecycle == NotchLifecycle::EyesPeek
                    {
                        c.app.wake_collapsed();
                    } else {
                        c.app.recompute_targets();
                    }
                    c.sync_window_geometry();
                }
                if snap.active {
                    c.app.last_error_notif_id = None;
                    let _ = c.app.update_phone_transfer_anim(now, 0.0);
                } else if snap.finished && !snap.success {
                    c.app.phone_transfer_hold_until_ms = now + 4500;
                    if let Some(ref e) = snap.error {
                        let retry_paths = if c.app.last_phone_drop_paths.is_empty() {
                            None
                        } else {
                            Some(c.app.last_phone_drop_paths.clone())
                        };
                        let eid = c.app.push_error_notification(
                            format!("Phone Drop Failed ({})", snap.file_name),
                            "Transfer could not complete — click Details or Retry below.".to_string(),
                            e.clone(),
                            retry_paths,
                        );
                        c.app.last_error_notif_id = Some(eid);
                        c.app.set_status("Phone Drop failed — click for details");
                    }
                } else if snap.finished && snap.success {
                    c.app.last_error_notif_id = None;
                    let _ = c.app.update_phone_transfer_anim(now, 0.0);
                    if snap.sending {
                        c.app.mascot_transfer_joy_until_ms = now + 2_600;
                        c.app.set_status(snap.pill_text());
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PHONE_PROBE_REQ => {
            with_ctx(|c| {
                if let Some(dev) = c.app.config.phone_drop.paired_device.clone() {
                    spawn_probe_phone_status(
                        c.hwnd,
                        dev,
                        c.app.config.phone_drop.pair_token.clone(),
                        c.app.phone_pair_mailbox.clone(),
                    );
                }
            });
            LRESULT(0)
        }
        WM_APP_PHONE_DROP_FILE => {
            with_ctx(|c| {
                let files = c
                    .app
                    .phone_drop_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect::<Vec<_>>())
                    .unwrap_or_default();
                if let Some(last) = files.last().cloned() {
                    let paths: Vec<std::path::PathBuf> =
                        files.iter().map(|f| f.path.clone()).collect();
                    c.app.shelf.add_paths(paths);
                    c.app.refresh_phone_received_files();
                    c.app.shelf_mode = crate::app::ShelfMode::Files;
                    c.app.seg_shelf_t.snap(0.0);
                    let now = get_tick_ms();
                    c.app.phone_recv_banner = Some((last.clone(), now + 7000));
                    c.app.mascot_transfer_joy_until_ms = now + 2_600;
                    c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                    if !c.app.fullscreen_hidden {
                        let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                        c.app.show_hud(HudKind::PhoneTransfer, 7000);
                    }
                    c.app.set_status(format!(
                        "Received {} ({}) from {} ({})",
                        last.file_name,
                        crate::widgets::phone_drop::format_human_bytes(last.size_bytes),
                        last.phone_name,
                        last.via_route
                    ));
                    c.sync_window_geometry();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_PHONE_RING_REQ => {
            with_ctx(|c| {
                c.app.trigger_find_my_phone(c.hwnd);
            });
            LRESULT(0)
        }
        WM_APP_PHONE_CONTINUITY => {
            with_ctx(|c| {
                let events = c
                    .app
                    .phone_continuity_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect::<Vec<_>>())
                    .unwrap_or_default();
                for ev in events {
                    let now = get_tick_ms();
                    match ev {
                        ContinuityEvent::ClipboardText { text, phone_name, via_route, pin } => {
                            if crate::widgets::phone_drop::looks_like_binary_clipboard_garbage(&text) {
                                logger::warn("[continuity] ignored binary/corrupted text clipboard from phone");
                            } else if c.app.config.phone_drop_instant_clipboard_sync {
                                let prev_clip = clipboard::read_text(c.hwnd)
                                    .filter(|p| !p.is_empty() && p != &text);
                                c.app.phone_clip_undo_prev = prev_clip;
                                c.app.record_remote_clip_text(&text, now);
                                if pin {
                                    c.app.clipboard_history.pin_text_snippet(c.hwnd, &text);
                                }
                                let _ = clipboard::write_text(c.hwnd, &text);
                                c.app.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                                let fname = friendly_phone_display_name(&phone_name);
                                let preview: String = text.trim().replace('\n', " ").chars().take(72).collect();
                                c.app.phone_notif_banner = None;
                                c.app.phone_notif_reply_open = false;
                                c.app.phone_continuity_banner = Some(PhoneContinuityBanner::ClipboardText {
                                    phone_name: fname.clone(),
                                    preview,
                                    via_route,
                                    expires_ms: now + 5500,
                                });
                                c.app.set_status(if pin {
                                    format!("Pinned snippet from {fname}")
                                } else {
                                    "Copied from Phone".into()
                                });
                                if !c.app.fullscreen_hidden {
                                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                    c.app.show_hud(HudKind::PhoneContinuity, 5500);
                                    c.sync_window_geometry();
                                }
                            } else {
                                c.app.phone_clip_undo_prev = None;
                                if c.app.config.clipboard_history_enabled {
                                    c.app.record_remote_clip_text(&text, now);
                                    if pin {
                                        c.app.clipboard_history.pin_text_snippet(c.hwnd, &text);
                                    } else {
                                        c.app.clipboard_history.push_text_snippet(&text);
                                    }
                                    c.app.set_status("Saved phone snippet to Shelf History");
                                }
                            }
                        }
                        ContinuityEvent::ClipboardImage { file_name, bytes, phone_name, via_route } => {
                            let mime = crate::widgets::phone_drop::detect_clipboard_image_mime(&bytes);
                            let att = crate::widgets::gemini::ImageAttachment {
                                bytes: bytes.clone(),
                                mime_type: mime.into(),
                                label: file_name,
                                width: 0,
                                height: 0,
                            };
                            c.app.record_remote_clip_image(&bytes, now);
                            if let Err(e) = clipboard::write_image(c.hwnd, &att) {
                                logger::warn(&format!("[continuity] clipboard write_image failed: {e}"));
                            }
                            c.app.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                            let fname = friendly_phone_display_name(&phone_name);
                            c.app.phone_notif_banner = None;
                            c.app.phone_notif_reply_open = false;
                            c.app.phone_continuity_banner = Some(PhoneContinuityBanner::ClipboardImage {
                                phone_name: fname.clone(),
                                image_id: now,
                                bytes,
                                via_route,
                                expires_ms: now + 4400,
                            });
                            c.app.set_status(format!("Image synced to clipboard from {fname}"));
                            if !c.app.fullscreen_hidden {
                                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                c.app.show_hud(HudKind::PhoneContinuity, 4400);
                                c.sync_window_geometry();
                            }
                        }
                        ContinuityEvent::OpenUrl { url, phone_name, via_route } => {
                            match open_url_in_default_browser(&url) {
                                Ok(()) => {
                                    logger::event(&format!("[continuity] opened URL '{url}' from '{phone_name}' ({via_route})"));
                                    c.app.phone_notif_banner = None;
                                    c.app.phone_notif_reply_open = false;
                                    c.app.phone_continuity_banner = Some(PhoneContinuityBanner::Generic {
                                        title: format!("Opened link from {}", friendly_phone_display_name(&phone_name)),
                                        subtitle: format!("{via_route} · {url}"),
                                        is_err: false,
                                        expires_ms: now + 4200,
                                    });
                                    c.app.set_status(format!("Opened link from {phone_name}"));
                                    if !c.app.fullscreen_hidden {
                                        let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                        c.app.show_hud(HudKind::PhoneContinuity, 4200);
                                        c.sync_window_geometry();
                                    }
                                }
                                Err(e) => c.app.set_status(e),
                            }
                        }
                        ContinuityEvent::TransformFiles { paths, phone_name, via_route } => {
                            let fname = friendly_phone_display_name(&phone_name);
                            c.app.mascot_transfer_joy_until_ms = get_tick_ms() + 2_600;
                            c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                            c.app.set_status(format!("Transform Studio opened from {fname} ({via_route})"));
                            transform_window::open_with_files(
                                c.hwnd,
                                paths,
                                c.app.config.transform_presets.clone(),
                            );
                        }
                        ContinuityEvent::ContinuityPhoto { path, file_name, phone_name, via_route, target_ai } => {
                            if target_ai {
                                let id = c.app.next_attach_id();
                                match crate::widgets::gemini::load_universal_file(id, &path) {
                                    Ok(att) => {
                                        c.app.attach_universal(att);
                                        c.app.expand_page(CarouselPage::Ai);
                                        c.app.focused_field = crate::app::FocusedField::AiPrompt;
                                        c.app.mascot_transfer_joy_until_ms = get_tick_ms() + 2_600;
                                c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                                        c.app.set_status(format!("Camera photo from {phone_name} attached to AI"));
                                    }
                                    Err(e) => c.app.set_status(e),
                                }
                            } else {
                                let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                                c.app.shelf.add_paths(vec![path.clone()]);
                                c.app.shelf_mode = crate::app::ShelfMode::Files;
                                c.app.seg_shelf_t.snap(0.0);
                                c.app.phone_recv_banner = Some((
                                    crate::widgets::phone_drop::ReceivedPhoneFile {
                                        path,
                                        file_name: file_name.clone(),
                                        phone_name: friendly_phone_display_name(&phone_name),
                                        size_bytes,
                                        via_route: via_route.clone(),
                                    },
                                    now + 7000,
                                ));
                                c.app.mascot_transfer_joy_until_ms = get_tick_ms() + 2_600;
                                c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                                c.app.set_status(format!("Photo from {phone_name} added to Shelf"));
                                if !c.app.fullscreen_hidden {
                                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                    c.app.show_hud(HudKind::PhoneTransfer, 7000);
                                }
                            }
                            c.sync_window_geometry();
                        }
                        ContinuityEvent::PhoneNotification {
                            phone_name,
                            app_name,
                            title,
                            body,
                            is_call,
                            can_reply,
                            reply_key,
                            sbn_key,
                            group_key,
                            messages,
                            image_path,
                            audio_path,
                            is_voice_note,
                            voice_note_secs,
                            via_route,
                        } => {
                            c.app.push_rich_inbox_notification(
                                StoredNotificationSource::Phone,
                                app_name.clone(),
                                title.clone(),
                                body.clone(),
                                can_reply,
                                reply_key.clone(),
                                is_call,
                                sbn_key.clone(),
                                group_key,
                                messages,
                                image_path,
                                audio_path,
                                is_voice_note,
                                voice_note_secs,
                            );
                            if !c.app.deep_focus_active
                                && !crate::widgets::focus_guard::should_suppress_focus_notifications(
                                    c.app.focus_timer_running,
                                    c.app.config.focus_mute_notifications,
                                )
                                && !crate::widgets::hud_monitors::should_suppress_notif_for_meeting(
                                    c.app.config.meeting_auto_dnd_enabled,
                                    c.app.meeting_active,
                                )
                                && c.app.config.phone_drop.phone_notifications_in_notch
                                && !c.app.fullscreen_hidden
                            {
                                c.app.mascot_notif_peek_until_ms = now + 3_200;
                                logger::event(&format!("[continuity] phone notif from '{phone_name}' ({app_name}, call={is_call}, reply={can_reply}, via={via_route})"));
                                let dur = if is_call { 10_000 } else { 6_500 };
                                c.app.phone_notif_reply_open = false;
                                c.app.phone_notif_banner = Some(PhoneNotifBanner {
                                    phone_name: friendly_phone_display_name(&phone_name),
                                    app_name,
                                    title,
                                    body,
                                    is_call,
                                    can_reply,
                                    reply_key,
                                    sbn_key,
                                    expires_ms: now + dur,
                                });
                                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                c.app.show_hud(HudKind::PhoneContinuity, dur);
                                c.sync_window_geometry();
                            }
                        }
                        ContinuityEvent::RemoteMedia { action, session_id, seek_ms } => {
                            if let Some(ctrl) = &c.app.media_ctrl {
                                ctrl.send(crate::widgets::media::MediaCommand::SessionControl {
                                    session_id,
                                    action,
                                    seek_ms,
                                });
                                c.app.media = ctrl.snapshot();
                                c.app.sync_remote_pc_status();
                            }
                        }
                        ContinuityEvent::RemoteVolume { volume_pct, toggle_mute } => {
                            if let Some(ep) = &c.app.audio_endpoint {
                                if toggle_mute {
                                    ep.toggle_mute();
                                } else if let Some(v) = volume_pct {
                                    ep.set_volume((v.min(100) as f32) / 100.0);
                                }
                                c.app.volume = ep.current();
                                c.app.sync_remote_pc_status();
                                if !c.app.fullscreen_hidden {
                                    c.app.show_hud(HudKind::Volume, 2000);
                                    c.sync_window_geometry();
                                }
                            }
                        }
                        ContinuityEvent::RemoteBrightness { brightness_pct } => {
                            c.app.brightness_level = brightness_pct;
                            c.app.brightness_bar_t.set_target(brightness_pct as f32 / 100.0);
                            c.hud_monitors.sync_last_brightness(brightness_pct);
                            c.app.sync_remote_pc_status();
                            if !c.app.fullscreen_hidden {
                                c.app.show_hud(HudKind::Brightness, 2000);
                                c.sync_window_geometry();
                            }
                        }
                        ContinuityEvent::RemoteLockPc => {
                            logger::event("[continuity] Remote Lock PC executed from Phone");
                            crate::widgets::phone_drop::lock_workstation();
                        }
                        ContinuityEvent::RemoteSleepPc => {
                            logger::event("[continuity] Remote Sleep PC executed from Phone");
                            let _ = sleep_workstation();
                        }
                        ContinuityEvent::RemoteMonitorOff => {
                            logger::event("[continuity] Remote Screen Off executed from Phone");
                            turn_off_monitor();
                        }
                        ContinuityEvent::RemoteFocusAction(v) => {
                            let act = v
                                .get("action")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_ascii_lowercase();
                            match act.as_str() {
                                "toggle_play" => c.handle_action(UiAction::FocusTogglePlayPause),
                                "toggle_timer" => c.handle_action(UiAction::FocusTimerToggle),
                                "reset_timer" => c.handle_action(UiAction::FocusTimerReset),
                                "toggle_dnd" => c.handle_action(UiAction::FocusToggleDeepMode),
                                "set_minutes" => {
                                    if let Some(m) = v.get("minutes").and_then(|x| x.as_u64()) {
                                        c.handle_action(UiAction::FocusTimerPreset(m.clamp(1, 180) as u32));
                                    }
                                }
                                "toggle_sound" => {
                                    if let Some(sid) = v.get("sound_id").and_then(|x| x.as_str()) {
                                        if let Some(kind) = FocusSoundKind::from_id(sid) {
                                            c.handle_action(UiAction::ToggleFocusSoundMix(kind));
                                        }
                                    }
                                }
                                "set_sound_volume" => {
                                    if let Some(sid) = v.get("sound_id").and_then(|x| x.as_str()) {
                                        if let Some(kind) = FocusSoundKind::from_id(sid) {
                                            let vol = v.get("volume").and_then(|x| x.as_f64()).unwrap_or(0.75) as f32;
                                            c.app.config.focus_mixer_volumes[kind.index()] = vol.clamp(0.0, 1.0);
                                            c.app.sync_focus_sound_mix();
                                        }
                                    }
                                }
                                "master_volume" => {
                                    let vol = v.get("volume").and_then(|x| x.as_f64()).unwrap_or(0.7) as f32;
                                    c.handle_action(UiAction::FocusSetVolume(vol));
                                }
                                "apply_mix" => {
                                    if let Some(nm) = v.get("name").and_then(|x| x.as_str()) {
                                        c.handle_action(UiAction::ApplyFocusCustomMix(nm.to_string()));
                                    }
                                }
                                "save_mix" => c.handle_action(UiAction::SaveFocusCustomMix),
                                "delete_mix" => {
                                    if let Some(nm) = v.get("name").and_then(|x| x.as_str()) {
                                        c.handle_action(UiAction::DeleteFocusCustomMix(nm.to_string()));
                                    }
                                }
                                _ => {}
                            }
                        }
                        ContinuityEvent::RemoteFocusGuardAction(v) => {
                            let act = v
                                .get("action")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_ascii_lowercase();
                            match act.as_str() {
                                "toggle" => {
                                    c.app.config.focus_distraction_guard_enabled =
                                        !c.app.config.focus_distraction_guard_enabled;
                                    let _ = crate::config::save_config(&c.app.config);
                                }
                                "toggle_mute_notifications" => {
                                    c.app.config.focus_mute_notifications =
                                        !c.app.config.focus_mute_notifications;
                                    let _ = crate::config::save_config(&c.app.config);
                                }
                                "snooze_5m" => {
                                    c.app.focus_guard.snooze_5m(now);
                                    c.app.focus_nudge_label = None;
                                    c.app.focus_nudge_t.set_target(0.0);
                                    c.app.recompute_targets();
                                    c.sync_window_geometry();
                                }
                                "dismiss" => {
                                    c.app.focus_guard.dismiss(now);
                                    c.app.focus_nudge_label = None;
                                    c.app.focus_nudge_t.set_target(0.0);
                                    c.app.recompute_targets();
                                    c.sync_window_geometry();
                                }
                                _ => {}
                            }
                            c.app.sync_remote_pc_status();
                        }
                        ContinuityEvent::RemoteRecorderAction(v) => {
                            let act = v
                                .get("action")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_ascii_lowercase();
                            match act.as_str() {
                                "start" => {
                                    if !c.app.rec_state.active {
                                        c.handle_action(UiAction::RecorderStart);
                                    }
                                }
                                "stop" => {
                                    if c.app.rec_state.active {
                                        c.handle_action(UiAction::RecorderStop);
                                    }
                                }
                                "toggle" => {
                                    if c.app.rec_state.active {
                                        c.handle_action(UiAction::RecorderStop);
                                    } else {
                                        c.handle_action(UiAction::RecorderStart);
                                    }
                                }
                                "pause" => {
                                    if c.app.rec_state.active {
                                        c.handle_action(UiAction::RecorderTogglePause);
                                    }
                                }
                                "toggle_include_nens" => {
                                    c.handle_action(UiAction::RecorderToggleIncludeNens);
                                }
                                "toggle_gif_mode" => {
                                    let next = if c.app.config.recorder.format
                                        == crate::config::RecFormat::Gif
                                    {
                                        crate::config::RecFormat::Mp4
                                    } else {
                                        crate::config::RecFormat::Gif
                                    };
                                    c.handle_action(UiAction::RecorderSetFormat(next));
                                }
                                _ => {}
                            }
                            c.app.sync_remote_pc_status();
                        }
                        ContinuityEvent::RemoteTickerAction(v) => {
                            let act = v
                                .get("action")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .trim()
                                .to_ascii_lowercase();
                            match act.as_str() {
                                "cycle_mode" => c.handle_action(UiAction::LiveTickerCycleMode),
                                "set_mode" => {
                                    if let Some(m) = v.get("mode").and_then(|x| x.as_str()) {
                                        let parsed = match m.trim().to_ascii_lowercase().as_str() {
                                            "currencies" | "fx" => {
                                                Some(crate::config::LiveTickerMode::Currencies)
                                            }
                                            "crypto" => Some(crate::config::LiveTickerMode::Crypto),
                                            "stocks" => Some(crate::config::LiveTickerMode::Stocks),
                                            "sports" => Some(crate::config::LiveTickerMode::Sports),
                                            _ => None,
                                        };
                                        if let Some(mode) = parsed {
                                            c.app.config.live_ticker_mode = mode;
                                            let _ = crate::config::save_config(&c.app.config);
                                            c.handle_action(UiAction::LiveTickerRefreshNow);
                                        }
                                    }
                                }
                                "refresh" => c.handle_action(UiAction::LiveTickerRefreshNow),
                                _ => {}
                            }
                            c.app.sync_remote_pc_status();
                        }
                        ContinuityEvent::RemoteClipboardUndo => {
                            c.handle_action(UiAction::PhoneClipboardUndo);
                            c.app.sync_remote_pc_status();
                        }
                        ContinuityEvent::RemoteWebcamFrame { jpeg } => {
                            crate::widgets::virtual_cam::push_phone_webcam_frame(&jpeg);
                            c.app.phone_webcam_jpeg = Some(jpeg);
                            c.app.phone_webcam_seq = c.app.phone_webcam_seq.wrapping_add(1);
                            c.app.phone_webcam_last_rx_ms = now;
                            if !c.app.mirror_use_phone_cam {
                                c.app.mirror_use_phone_cam = true;
                                c.app.sync_webcam_activation(c.hwnd);
                            }
                        }
                        ContinuityEvent::StatusToast { title, subtitle, is_error } => {
                            c.app.phone_notif_banner = None;
                            c.app.phone_notif_reply_open = false;
                            c.app.phone_continuity_banner = Some(PhoneContinuityBanner::Generic {
                                title: title.clone(),
                                subtitle: subtitle.clone(),
                                is_err: is_error,
                                expires_ms: now + 3600,
                            });
                            c.app.set_status(if is_error { format!("{title}: {subtitle}") } else { title });
                            if !c.app.fullscreen_hidden {
                                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                                c.app.show_hud(HudKind::PhoneContinuity, 3600);
                                c.sync_window_geometry();
                            }
                        }
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PHONE_GALLERY_READY => {
            with_ctx(|c| {
                c.app.phone_gallery_loading = false;
                if let Some(res) = c.app.phone_gallery_mailbox.lock().ok().and_then(|mut g| g.take()) {
                    c.app.phone_gallery_perm_missing = !res.permission_granted;
                    match res.items {
                        Ok(items) => {
                            c.app.phone_gallery_items = items;
                            c.app.phone_gallery_error = None;
                        }
                        Err(e) => {
                            c.app.phone_gallery_error = Some(e);
                        }
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PHONE_PHOTO_READY => {
            with_ctx(|c| {
                if let Some(dl) = c.app.phone_photo_mailbox.lock().ok().and_then(|mut g| g.take()) {
                    match dl.result {
                        Ok(path) => match dl.action {
                            PhonePhotoAction::QuickLook => {
                                c.app.open_lightbox(c.hwnd, LightboxTarget::PhonePhoto(path));
                            }
                            PhonePhotoAction::DownloadCopy => {
                                let dst_dir = c.app.config.phone_drop.effective_receive_dir();
                                let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("phone_photo.jpg");
                                let dst = dst_dir.join(fname);
                                let _ = std::fs::copy(&path, &dst);
                                if let Some(att) = clipboard::load_image_file(&path) {
                                    let _ = clipboard::write_image(c.hwnd, &att);
                                }
                                c.app.mascot_transfer_joy_until_ms = get_tick_ms() + 2_600;
                                c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                                c.app.set_status(format!("Saved & copied {fname}"));
                            }
                            PhonePhotoAction::SendToAi => {
                                let id = c.app.next_attach_id();
                                match crate::widgets::gemini::load_universal_file(id, &path) {
                                    Ok(att) => {
                                        c.app.attach_universal(att);
                                        c.app.expand_page(CarouselPage::Ai);
                                        c.app.focused_field = FocusedField::AiPrompt;
                                        c.focus_for_typing(true);
                                        c.app.set_status("Attached phone photo to Ask AI");
                                    }
                                    Err(e) => c.app.set_status(e),
                                }
                            }
                        },
                        Err(e) => c.app.set_status(e),
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PHONE_REPLY_DONE => {
            with_ctx(|c| {
                if let Some(r) = c.app.phone_reply_mailbox.lock().ok().and_then(|mut g| g.take()) {
                    match r.result {
                        Ok(route) => {
                            c.app.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                            c.app.set_status(format!("Reply sent ({route}) ✓"));
                        }
                        Err(e) => c.app.set_status(format!("Reply failed: {e}")),
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_DICTATION_DONE => {
            with_ctx(|c| {
                let res_opt = c
                    .app
                    .dictation_mailbox
                    .lock()
                    .ok()
                    .and_then(|mut g| g.take());
                c.app.dictation_processing = false;
                if c.app.hud_kind == Some(HudKind::Dictation) {
                    c.app.hud_kind = None;
                }
                if let Some(res) = res_opt {
                    match res.text {
                        Ok(txt) => {
                            let cnt = txt.chars().count();
                            match inject_text_into_active_app(c.hwnd, &txt) {
                                Ok(()) => c.app.set_status(format!("Dictated {cnt} chars")),
                                Err(e) => c.app.set_status(e),
                            }
                        }
                        Err(e) => c.app.set_status(e),
                    }
                }
                c.app.recompute_targets();
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PREVIEW_DAILY_GLANCE => {
            with_ctx(|c| {
                c.app.fullscreen_hidden = false;
                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                let _ = c.app.trigger_smart_greeting_with_force(c.hwnd, true);
                c.sync_window_geometry();
            });
            LRESULT(0)
        }
        WM_APP_OPEN_SETTINGS => {
            with_ctx(|c| {
                settings_window::open_or_focus(
                    c.hwnd,
                    &c.app.config,
                    &c.app.api_key,
                    &c.app.monitors,
                    SettingsSection::General,
                );
            });
            LRESULT(0)
        }
        WM_APP_REFRESH_MODELS => {
            with_ctx(|c| {
                c.handle_action(UiAction::AiRefreshModels);
            });
            LRESULT(0)
        }
        WM_APP_WAKE_EXISTING => {
            with_ctx(|c| {
                logger::info("Received WM_APP_WAKE_EXISTING from secondary launch; waking notch");
                c.app.fullscreen_hidden = false;
                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                if c.app.lifecycle == NotchLifecycle::Hidden
                    || c.app.lifecycle == NotchLifecycle::EyesPeek
                {
                    c.app.wake_collapsed();
                } else {
                    c.app.recompute_targets();
                }
                c.sync_window_geometry();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_DOWNLOADS_SHELF_ADDED => {
            with_ctx(|c| {
                if !c.app.config.downloads_auto_shelf_enabled {
                    if let Ok(mut g) = c.downloads_mailbox.lock() {
                        g.clear();
                    }
                    return;
                }
                let paths: Vec<std::path::PathBuf> = c
                    .downloads_mailbox
                    .lock()
                    .map(|mut g| g.drain(..).collect())
                    .unwrap_or_default();
                if !paths.is_empty() {
                    let added = c.app.shelf.add_download_paths(paths);
                    if added > 0 {
                        c.app.mascot_transfer_joy_until_ms = get_tick_ms() + 2_600;
                        if !c.app.fullscreen_hidden {
                            c.app.set_status(format!("Auto-shelfed {added} download(s)"));
                            c.sync_window_geometry();
                        }
                        c.app.dirty = true;
                    }
                }
            });
            LRESULT(0)
        }
        WM_APP_CLIP_URL_META => {
            with_ctx(|c| {
                let updates = drain_url_meta_updates();
                if !updates.is_empty() {
                    for u in updates {
                        if let Some(entry) = c.app.clipboard_history.items.iter_mut().find(|e| e.id == u.entry_id) {
                            entry.url_meta = Some(u.meta);
                        }
                    }
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_TRANSFORM_DONE => {
            with_ctx(|c| {
                if let Some(res) = transform_window::take_transform_result() {
                    if let Some(presets) = res.updated_presets {
                        c.app.config.transform_presets = presets;
                        let _ = crate::config::save_config(&c.app.config);
                    }
                    if let Some(custom_dir) = res.updated_custom_dir {
                        c.app.config.transform_custom_dir = custom_dir;
                        let _ = crate::config::save_config(&c.app.config);
                    }
                    match res.outcome {
                        Ok(out) => {
                            c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                            match out.save_target {
                                crate::widgets::transform_studio::SaveTarget::Shelf => {
                                    c.app.shelf.add_paths(out.outputs);
                                    c.app.shelf_mode = ShelfMode::Files;
                                    c.app.expand_page(CarouselPage::Shelf);
                                }
                                crate::widgets::transform_studio::SaveTarget::SendToPhone => {
                                    c.app.shelf.add_paths(out.outputs.clone());
                                    c.app.send_files_to_paired_phone(c.hwnd, out.outputs);
                                }
                                _ => {}
                            }
                            c.app.set_status(out.summary.clone());
                            if let Some(dev) = c.app.config.phone_drop.paired_device.clone() {
                                crate::widgets::phone_drop::spawn_send_pc_event_to_phone(
                                    dev,
                                    c.app.config.phone_drop.pair_token.clone(),
                                    "transform",
                                    "Transform Complete",
                                    &out.summary,
                                );
                            }
                        }
                        Err(e) => c.app.set_status(format!("Transform error: {e}")),
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        crate::widgets::screen_recorder::WM_APP_REC_TRIM_DONE => {
            with_ctx(|c| {
                c.app.rec_trim_busy = false;
                if let Some(res) = crate::widgets::screen_recorder::take_rec_trim_result() {
                    match res {
                        Ok(out_path) => {
                            let fname = out_path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("trimmed.mp4")
                                .to_string();
                            c.app.rec_last_path = Some(out_path.clone());
                            c.app.rec_trim_start_frac = 0.0;
                            c.app.rec_trim_end_frac = 1.0;
                            c.app.shelf.add_paths(vec![out_path]);
                            c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                            c.app.set_status(format!("Saved {fname} -> Shelf"));
                        }
                        Err(e) => c.app.set_status(format!("Trim failed: {e}")),
                    }
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_BASKET_ACTION => {
            with_ctx(|c| {
                if let Some(payload) = basket_window::take_basket_drop() {
                    match payload.intent {
                        BasketTileIntent::ShelfDrop => {
                            let added = c.app.shelf.add_paths(payload.paths);
                            c.app.shelf_mode = ShelfMode::Files;
                            c.app.seg_shelf_t.snap(0.0);
                            c.app.shelf_drop_bounce_t.snap(0.72);
                            c.app.shelf_drop_bounce_t.set_target(1.0);
                            c.app.expand_page(CarouselPage::Shelf);
                            c.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                            c.app.set_status(format!("Added {added} item(s) via Basket"));
                        }
                        BasketTileIntent::TransformStudio => {
                            transform_window::open_with_files(
                                c.hwnd,
                                payload.paths,
                                c.app.config.transform_presets.clone(),
                            );
                        }
                        BasketTileIntent::SendToPhone => {
                            c.app.shelf.add_paths(payload.paths.clone());
                            c.app.send_files_to_paired_phone(c.hwnd, payload.paths);
                        }
                        BasketTileIntent::AskAi => {
                            let mut attached = 0usize;
                            for p in payload.paths {
                                let nid = c.app.next_attach_id();
                                if let Ok(att) = crate::widgets::gemini::load_universal_file(nid, &p) {
                                    c.app.attach_universal(att);
                                    attached += 1;
                                }
                            }
                            c.app.expand_page(CarouselPage::Ai);
                            c.app.focused_field = FocusedField::AiPrompt;
                            c.focus_for_typing(true);
                            c.app.set_status(format!("Attached {attached} item(s) to Ask AI"));
                        }
                    }
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_CHECK_UPDATES_NOW => {
            update_checker::spawn_check_github_updates(hwnd, shared_update_mailbox(), 0);
            with_ctx(|c| {
                c.app.set_status("Checking GitHub Releases...");
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_UPDATE_CHECK_DONE => {
            if let Some(res) = shared_update_mailbox().lock().ok().and_then(|mut g| g.take()) {
                with_ctx(|c| {
                    if let Some(upd) = res.update {
                        let ver = upd.version_tag.clone();
                        c.app.available_update = Some(upd);
                        c.app.update_pill_dismissed = false;
                        c.app.update_pill_t.set_target(1.0);
                        c.app.set_status(format!("Update {ver} available"));
                        c.app.recompute_targets();
                        c.sync_window_geometry();
                    } else if let Some(err) = res.error {
                        logger::warn(&format!("[update] check failed: {err}"));
                    }
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        WM_APP_UPDATE_PROGRESS => {
            if let Ok(prog) = shared_update_progress().lock().map(|g| g.clone()) {
                with_ctx(|c| {
                    let is_err = prog.phase == crate::widgets::update_checker::UpdateInstallPhase::Failed;
                    let status = prog.status.clone();
                    c.app.update_download = prog;
                    if !status.is_empty() {
                        c.app.set_status(status);
                    }
                    if is_err {
                        c.app.update_pill_dismissed = false;
                    }
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.app.dirty = true;
                });
            }
            LRESULT(0)
        }
        WM_APP_TEST_LAB_ACTION => {
            let code = wparam.0 as u32;
            with_ctx(|c| {
                c.run_test_lab_action(code);
            });
            LRESULT(0)
        }
        WM_APP_TELEMETRY_UPDATED => {
            with_ctx(|c| {
                let mut snap = c.telemetry_worker.take_snapshot();
                if let Some(bt_set) = snap.initial_bt.take() {
                    c.hud_monitors.seed_connected_bt(bt_set);
                }
                if let Some(priv_st) = snap.privacy.take() {
                    c.app.privacy = priv_st;
                    if !c.app.privacy.mic_active && !c.app.privacy.camera_active {
                        c.app.privacy_tooltip_open = false;
                    }
                    let fg_title_for_meeting = if c.app.config.meeting_auto_dnd_enabled && c.app.privacy.mic_active {
                        unsafe {
                            let fg = GetForegroundWindow();
                            if !fg.0.is_null() {
                                let mut buf = [0u16; 128];
                                let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(fg, &mut buf);
                                if len > 0 {
                                    String::from_utf16_lossy(&buf[..len as usize])
                                } else {
                                    String::new()
                                }
                            } else {
                                String::new()
                            }
                        }
                    } else {
                        String::new()
                    };
                    c.app.meeting_active = crate::widgets::hud_monitors::detect_active_meeting(
                        &c.app.privacy,
                        &fg_title_for_meeting,
                    );
                    c.app.dirty = true;
                }
                if let Some(v) = snap.vitals.take() {
                    c.app.system_vitals = v;
                    c.app.dirty = true;
                }
                if let Some(tp) = snap.top_processes.take() {
                    c.app.vitals_top_processes = tp;
                    c.app.dirty = true;
                }
                if let Some(bt_bats) = snap.bt_batteries.take() {
                    let now_bt = crate::app::get_tick_ms();
                    if let Some((dev_name, pct)) = c.app.bt_low_battery_tracker.evaluate(
                        &bt_bats,
                        c.app.config.bt_low_battery_alert_enabled,
                        now_bt,
                    ) {
                        c.app.battery_health_msg = format!("Low Battery: {dev_name} ({pct}%)");
                        c.app.show_hud(HudKind::BatteryHealth, 5200);
                        c.sync_window_geometry();
                    }
                    if c.app.bt_battery_devices != bt_bats {
                        c.app.bt_battery_devices = bt_bats;
                        c.app.dirty = true;
                    }
                }
                if let Some(plan) = snap.power_plan.take() {
                    if c.app.windows_power_plan != plan {
                        c.app.windows_power_plan = plan;
                        c.app.dirty = true;
                    }
                }
                if let Some(bd) = snap.battery_details.take() {
                    if c.app.battery_details != bd {
                        c.app.battery_details = bd;
                        c.app.dirty = true;
                    }
                }
                if let Some((agy_on, cargo_on)) = snap.dev_flags.take() {
                    let now_tick = crate::app::get_tick_ms();
                    let note = crate::widgets::process_monitor::resolve_dev_status_note(
                        &c.app.config.dev_status_custom_note,
                        &c.app.config.dev_status_file_path,
                    );
                    let active_tool = c.app.process_monitor.active.map(|(k, _)| k);
                    let active_elapsed_secs = c
                        .app
                        .process_monitor
                        .active
                        .map(|(_, s)| now_tick.saturating_sub(s) / 1000)
                        .unwrap_or(0);
                    let session_elapsed_secs =
                        now_tick.saturating_sub(c.app.app_session_start_ms) / 1000;
                    c.app.dev_agent_status = crate::widgets::process_monitor::DevAgentStatusSnapshot {
                        agy_running: agy_on,
                        cargo_running: cargo_on,
                        active_tool,
                        active_elapsed_secs,
                        session_elapsed_secs,
                        custom_note: note,
                    };
                    c.app.dirty = true;
                }
                if let Some(stats) = snap.stats.take() {
                    let widgets_open = c.app.lifecycle == NotchLifecycle::Expanded
                        && c.app.active_page == CarouselPage::Widgets;
                    let float_vitals = c
                        .app
                        .config
                        .widgets
                        .iter()
                        .any(|w| w.id == crate::config::WidgetId::SystemVitals && w.enabled && w.detached);
                    let header_stats_active = c.app.config.show_header_system_stats
                        && (c.app.config.show_system_monitor || c.app.config.show_telemetry_pill);
                    let sys_visible = float_vitals
                        || ((header_stats_active || widgets_open)
                            && c.app.lifecycle != NotchLifecycle::Hidden
                            && c.app.lifecycle != NotchLifecycle::EyesPeek
                            && !c.app.fullscreen_hidden);
                    if sys_visible {
                        c.app.system_stats = Some(stats);
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }
                }
                if let Some(br) = snap.brightness_changed.take() {
                    c.app.brightness_level = br;
                    logger::event(&format!("Display brightness changed: {br}%"));
                    c.app.show_hud(HudKind::Brightness, 2000);
                    c.sync_window_geometry();
                }
                if let Some(pu) = snap.process_update.take() {
                    c.app.process_monitor.active = pu.active;
                    c.app.process_monitor.finished_banner = pu.finished_banner;
                    if let Some(kind) = pu.just_finished {
                        if c.app.config.process_monitor_chime {
                            play_prayer_chime();
                        }
                        if c.app.lifecycle == NotchLifecycle::Hidden || c.app.lifecycle == NotchLifecycle::EyesPeek {
                            if !c.app.fullscreen_hidden {
                                c.app.wake_collapsed();
                            }
                        }
                        logger::event(&format!("[proc] showing completion pill for {}", kind.label()));
                    }
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.app.dirty = true;
                }
                if let Some(sp) = snap.resource_spike.take() {
                    logger::event(&format!(
                        "[telemetry] sustained resource spike: {:?} {}% (top: {})",
                        sp.kind, sp.value_pct, sp.top_process
                    ));
                    c.app.resource_spike_alert = Some(sp);
                    c.app.show_hud(HudKind::ResourceSpike, 5500);
                    c.sync_window_geometry();
                }
                if c.app.dirty {
                    crate::win32::floating_widget::sync_floating_widgets(c.hwnd, &c.app);
                }
            });
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let sub_msg = (lparam.0 & 0xFFFF) as u32;
            if sub_msg == WM_RBUTTONUP {
                logger::event("Tray icon right-clicked -> opening menu");
                let snap_opt = with_ctx(|c| {
                    (c.hwnd, c.app.config.clone(), c.app.monitors.clone())
                });
                if let Some((thwnd, tcfg, tmons)) = snap_opt {
                    let action_opt = show_tray_menu(thwnd, &tcfg, &tmons);
                    if let Some(act) = action_opt {
                        with_ctx(|c| {
                            let wants_focus = c.app.apply_tray_action(c.hwnd, act);
                            if wants_focus {
                                c.focus_for_typing(true);
                            }
                            c.sync_window_geometry();
                        });
                    }
                }
            } else if sub_msg == WM_LBUTTONUP {
                with_ctx(|c| {
                    logger::event("Tray icon left-clicked -> toggle expand");
                    if c.app.lifecycle == NotchLifecycle::Expanded {
                        c.app.collapse_to_pill();
                        c.focus_for_typing(false);
                    } else {
                        c.app.expand_page(c.app.default_open_page());
                    }
                    c.sync_window_geometry();
                });
            }
            LRESULT(0)
        }
        WM_APP_AUDIO_WARM_DONE => {
            with_ctx(|c| {
                if let Some((outs, ins)) = super::take_warmed_audio_devices() {
                    if !outs.is_empty() || c.app.audio_output_devices.is_empty() {
                        c.app.audio_output_devices = outs.clone();
                        c.app.rec_output_devices = outs;
                    }
                    if !ins.is_empty() || c.app.rec_input_devices.is_empty() {
                        c.app.rec_input_devices = ins;
                    }
                    if c.app.lifecycle == NotchLifecycle::Expanded
                        && (c.app.active_page == CarouselPage::Record
                            || c.app.audio_output_popover_open)
                    {
                        c.app.dirty = true;
                    }
                }
            });
            LRESULT(0)
        }
        x if x == crate::render::gpu::WM_APP_SHELF_THUMB_READY => {
            with_ctx(|c| {
                if c.gpu.drain_shelf_thumb_results() {
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_APP_CALENDAR_SYNC_REQ => {
            with_ctx(|c| {
                c.app.maybe_sync_calendar_background(c.hwnd.0 as isize, true);
            });
            LRESULT(0)
        }
        x if x == crate::widgets::calendar::WM_APP_CALENDAR_SYNC_DONE => {
            let res = crate::widgets::calendar::take_pending_sync_result();
            with_ctx(|c| {
                c.app.calendar_sync_busy = false;
                if let Some(r) = res {
                    c.app.calendar_synced_events = r.events;
                    c.app.calendar_last_sync_epoch_secs = r.synced_at_epoch_secs;
                    c.app.calendar_last_sync_err = r.error.clone();
                    if let Some(err) = r.error {
                        c.app.set_status(format!("Calendar sync error: {err}"));
                    } else if r.source_count > 0 {
                        c.app.set_status(format!(
                            "Synced {} calendar feed{}",
                            r.source_count,
                            if r.source_count == 1 { "" } else { "s" }
                        ));
                    }
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        x if x == crate::widgets::command_palette::WM_APP_CMD_PALETTE_INDEX_READY => {
            with_ctx(|c| {
                if c.app.cmd_palette_open {
                    c.app.refresh_command_palette_results();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        x if x == crate::widgets::pdf_merge::WM_APP_PDF_MERGE_DONE => {
            let res = crate::widgets::pdf_merge::take_pdf_merge_result();
            with_ctx(|c| {
                c.app.pdf_merge_busy = false;
                if let Some(r) = res {
                    match r {
                        Ok((path, pages)) => {
                            let fname = path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("merged.pdf")
                                .to_string();
                            c.app.shelf.add_paths(vec![path]);
                            c.app.shelf_selected_paths.clear();
                            c.app.set_status(format!(
                                "Merged {pages} page{} -> {fname}",
                                if pages == 1 { "" } else { "s" }
                            ));
                        }
                        Err(err) => {
                            c.app.set_status(format!("PDF merge failed: {err}"));
                        }
                    }
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_APP_PROFILE_IMPORTED => {
            with_ctx(|c| {
                let (cfg, key) = crate::config::load_config_and_key();
                c.app.config = cfg;
                c.app.api_key = key;
                c.app.calendar_store = crate::widgets::calendar::CalendarStore::load();
                c.app.clipboard_history = crate::widgets::clipboard_history::ClipboardHistory::new();
                c.app.notes_doc = crate::widgets::phone_drop::notes::load_notes_doc();
                let _ = register_ai_hotkey(c.hwnd, c.app.config.ai_hotkey);
                let _ = register_snip_hotkey(c.hwnd, c.app.config.snip_hotkey);
                let _ = register_ocr_hotkey(c.hwnd, c.app.config.ocr_hotkey);
                let _ = register_quick_ai_hotkey(c.hwnd, c.app.config.ai_quick_action_hotkey);
                let _ = register_recorder_hotkey(c.hwnd, c.app.config.recorder_hotkey);
                let _ = register_dictation_hotkey(c.hwnd, c.app.config.dictation_hotkey);
                let _ = register_translate_hotkey(c.hwnd, c.app.config.translate_hotkey);
                if c.app.config.command_palette_enabled {
                    let _ = register_command_palette_hotkey(c.hwnd, c.app.config.command_palette_hotkey);
                } else {
                    unregister_command_palette_hotkey(c.hwnd);
                }
                apply_capture_exclusion(c.hwnd, c.app.config.exclude_from_capture);
                crate::win32::floating_widget::sync_floating_widgets(c.hwnd, &c.app);
                c.app.ensure_valid_active_page();
                c.app.apply_motion_preset();
                c.app.recompute_targets();
                c.sync_window_geometry();
                c.app.set_status("Profile imported & applied!");
            });
            LRESULT(0)
        }
        _ => return None,
    };
    Some(res)
}
