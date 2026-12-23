use super::*;

impl AppState {
    pub fn sync_remote_pc_status(&self) {
        let bat = crate::widgets::audio_power::query_battery_state();
        let clipboard_items: Vec<RemoteClipboardItem> = self
            .clipboard_history
            .items
            .iter()
            .take(15)
            .map(|e| {
                let (kind, text) = match &e.payload {
                    ClipboardPayload::Text(t) => ("text".to_string(), t.clone()),
                    ClipboardPayload::Image(_) => ("image".to_string(), e.preview.clone()),
                };
                RemoteClipboardItem {
                    id: e.id,
                    kind,
                    preview: e.preview.clone(),
                    text,
                    pinned: e.pinned,
                    timestamp_secs: e.created_epoch_secs,
                }
            })
            .collect();

        let focus = self.build_remote_focus_snapshot();

        let art_bytes = self.media.thumbnail_bytes.clone();
        let art_mime = if art_bytes.starts_with(b"\x89PNG") {
            "image/png".to_string()
        } else if !art_bytes.is_empty() {
            "image/jpeg".to_string()
        } else {
            String::new()
        };

        let (latest_clip, latest_clip_img) = self
            .clipboard_history
            .items
            .iter()
            .find(|e| !e.pinned)
            .or_else(|| self.clipboard_history.items.front())
            .map(|e| {
                let (kind, text, has_image, iw, ih, img_opt) = match &e.payload {
                    ClipboardPayload::Text(t) => {
                        ("text".to_string(), t.clone(), false, 0, 0, None)
                    }
                    ClipboardPayload::Image(img) => (
                        "image".to_string(),
                        String::new(),
                        true,
                        img.width,
                        img.height,
                        Some((e.id, img.bytes.clone(), img.mime_type.clone())),
                    ),
                };
                (
                    RemoteClipboardLatestSnapshot {
                        id: e.id,
                        kind,
                        preview: e.preview.clone(),
                        text,
                        has_image,
                        image_width: iw,
                        image_height: ih,
                        can_undo: self.phone_clip_undo_prev.is_some(),
                        timestamp_secs: e.created_epoch_secs,
                    },
                    img_opt,
                )
            })
            .unwrap_or_default();

        let bat_pct = if bat.has_battery { bat.percent } else { self.battery.percent };
        let bat_chg = if bat.has_battery { bat.charging } else { self.battery.charging };
        let bat_ac = if bat.has_battery { bat.on_ac } else { self.battery.on_ac };
        let bat_has = bat.has_battery || self.battery.has_battery;
        let bat_health = RemoteBatteryHealthSnapshot {
            percent: bat_pct,
            is_charging: bat_chg,
            on_ac: bat_ac,
            has_battery: bat_has,
            watts: self.battery_details.power_watts,
            remaining_minutes: self
                .battery_details
                .remaining_secs
                .map(|s| s.div_ceil(60)),
            alert_80_enabled: self.config.battery_80_alert_enabled,
            alert_20_enabled: self.config.battery_low_20_alert_enabled,
            active_alert: if self.hud_kind == Some(HudKind::BatteryHealth)
                && !self.battery_health_msg.is_empty()
            {
                Some(self.battery_health_msg.clone())
            } else {
                None
            },
        };

        let focus_guard_snap = RemoteFocusGuardSnapshot {
            enabled: self.config.focus_distraction_guard_enabled,
            mute_notifications: self.config.focus_mute_notifications,
            focus_active: self.focus_timer_running,
            snoozed: self.focus_guard.is_snoozed(get_tick_ms()),
            active_nudge: self.focus_nudge_label.clone(),
        };

        let recorder_snap = RemoteRecorderSnapshot {
            active: self.rec_state.active,
            paused: self.rec_state.paused,
            elapsed_secs: self.rec_state.elapsed_secs.max(0.0) as u64,
            format: self.config.recorder.format.ext().to_string(),
            gif_mode: self.config.recorder.format == crate::config::RecFormat::Gif,
            include_nens: self.config.recorder_include_nens,
        };

        let ticker_mode = self.config.live_ticker_mode;
        let ticker_items: Vec<RemoteLiveTickerItemSnapshot> = self
            .live_ticker
            .as_ref()
            .map(|t| {
                t.items
                    .iter()
                    .take(8)
                    .map(|it| RemoteLiveTickerItemSnapshot {
                        symbol: it.symbol.clone(),
                        primary: it.primary.clone(),
                        secondary: it.secondary.clone(),
                        is_live: it.is_live,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let ticker_summary = self
            .live_ticker
            .as_ref()
            .and_then(|t| t.items.first())
            .map(|it| format!("{} {}", it.symbol, it.primary))
            .unwrap_or_default();
        let live_ticker_snap = RemoteLiveTickerSnapshot {
            enabled: crate::widgets::live_ticker::is_live_ticker_polling_allowed(&self.config),
            mode: format!("{ticker_mode:?}").to_ascii_lowercase(),
            mode_label: ticker_mode.label().to_string(),
            summary: ticker_summary,
            updated_at_epoch: self
                .live_ticker
                .as_ref()
                .map(|t| t.updated_epoch_secs)
                .unwrap_or(0),
            items: ticker_items,
        };

        let snap = RemotePcStatusSnapshot {
            pc_name: detect_pc_name(),
            track_title: self.media.title.clone(),
            track_artist: self.media.artist.clone(),
            is_playing: self.media.is_playing,
            has_media: self.media.has_session && !self.media.title.trim().is_empty(),
            volume_pct: (self.volume.level.clamp(0.0, 1.0) * 100.0).round() as u32,
            muted: self.volume.muted,
            ambient_rgb: [
                (self.ambient_r.value.clamp(0.0, 1.0) * 255.0).round() as u8,
                (self.ambient_g.value.clamp(0.0, 1.0) * 255.0).round() as u8,
                (self.ambient_b.value.clamp(0.0, 1.0) * 255.0).round() as u8,
            ],
            sessions: self.media.sessions.clone(),
            tunnel_url: crate::widgets::phone_drop::current_cloudflare_tunnel_url(),
            battery_pct: bat_pct,
            battery_charging: bat_chg,
            has_battery: bat_has,
            focus_dnd: self.deep_focus_active,
            clipboard_items,
            focus,
            shutdown_target_epoch_ms: crate::widgets::phone_drop::current_shutdown_target_epoch_ms(),
            album_art_bytes: art_bytes,
            album_art_mime: art_mime,
            brightness_pct: Some(self.brightness_level),
            battery_health: bat_health,
            focus_guard: focus_guard_snap,
            recorder: recorder_snap,
            live_ticker: live_ticker_snap,
            clipboard_latest: latest_clip,
            latest_clipboard_image: latest_clip_img,
        };
        if let Ok(mut g) = self.phone_remote_status.lock() {
            *g = snap;
        }
    }

    pub fn wake_collapsed(&mut self) {
        if self.lifecycle == NotchLifecycle::Hidden || self.lifecycle == NotchLifecycle::EyesPeek {
            let from_hidden = self.lifecycle == NotchLifecycle::Hidden;
            logger::event(&format!(
                "Lifecycle: {:?} -> Collapsed (hover={}, drag={}, hud={:?}, lyrics_playing={}, notif={}, rec={})",
                self.lifecycle,
                self.mouse_inside_notch,
                self.drag_hover,
                self.hud_kind,
                self.config.lyrics_mode && self.media.has_session && self.media.is_playing,
                self.active_notification.is_some(),
                self.rec_state.active
            ));
            self.lifecycle = NotchLifecycle::Collapsed;
            self.eyes_peek_isolated = false;
            self.droplet_dir_opening = true;
            if from_hidden
                && self.config.bouncy_animations_enabled
                && self.config.motion_preset != MotionPreset::ReducedMotion
                && !self.is_ultra_battery_saver()
                && !self.is_light_power_mode()
            {
                self.droplet_y_scale.impulse(0.75);
                self.droplet_stretch.snap(0.22);
                self.droplet_stretch.set_target(0.0);
            }
            self.last_auto_hide_blocker = None;
            self.last_peek_blocker = None;
            self.mascot_eyes.sleep_t.set_target(0.0);
            self.mascot_eyes.happy_squint_t.set_target(0.0);
            self.mascot_eyes.wake_perk_t.snap(1.0);
            self.mascot_eyes.wake_perk_t.set_target(0.0);
            self.mascot_eyes.last_activity_ms = get_tick_ms();
            if from_hidden && (self.mouse_inside_notch || self.hovered) {
                self.apply_magnetic_cursor_impulse(self.cursor_pos.0, self.cursor_pos.1, true);
            }
        }
        self.collapsed_since = None;
        self.collapsed_via_outside_click = false;
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn expand_page(&mut self, page: CarouselPage) {
        let resolved = if self.page_slot(page).is_some() {
            page
        } else {
            self.enabled_pages().into_iter().next().unwrap_or(CarouselPage::Music)
        };
        if self.lifecycle != NotchLifecycle::Expanded || self.active_page != resolved {
            logger::event(&format!("Notch expand -> page={}", resolved.label()));
        }
        let was_expanded = self.lifecycle == NotchLifecycle::Expanded;
        let prev_active = self.active_page;
        let page_changed = !was_expanded || prev_active != resolved;
        if !was_expanded {
            self.play_ui_sound_kind(UiSoundKind::NotchExpand);
        } else if prev_active != resolved {
            self.play_ui_sound_kind(UiSoundKind::TabSwitch);
        }
        self.lifecycle = NotchLifecycle::Expanded;
        self.eyes_peek_isolated = false;
        self.droplet_dir_opening = true;
        self.active_page = resolved;
        if resolved != CarouselPage::Widgets {
            self.set_widgets_edit_mode(false);
            self.set_widgets_float_mode(false);
        }
        if !was_expanded {
            self.prev_page = None;
            self.page_transition_t.snap(1.0);
            self.page_transition_distance = 0;
        } else {
            self.begin_page_transition(prev_active, resolved, None);
        }
        self.notif_reply_open = false;
        self.phone_notif_reply_open = false;
        self.hover_edge_pull_x.set_target(0.0);
        self.hover_edge_pull_y.set_target(0.0);
        if !was_expanded {
            self.pill_snapshot_valid = false;
            self.pill_trans_active = false;
        }
        if resolved == CarouselPage::Music {
            self.media_newly_started_for_pill = false;
        }
        if page_changed {
            if !was_expanded
                && self.config.motion_preset != MotionPreset::ReducedMotion
                && !self.is_ultra_battery_saver()
                && !self.is_light_power_mode()
            {
                self.content_sharpness_t.snap(0.45);
                self.content_sharpness_t.set_target(1.0);
            } else {
                self.content_sharpness_t.snap(1.0);
            }
            if self.config.bouncy_animations_enabled
                && self.config.motion_preset != MotionPreset::ReducedMotion
                && !self.is_ultra_battery_saver()
                && !self.is_light_power_mode()
            {
                self.dock_icon_kicks[resolved as usize].impulse(11.5);
            }
        }
        if !was_expanded && (self.mouse_inside_notch || self.hovered) {
            self.apply_magnetic_cursor_impulse(self.cursor_pos.0, self.cursor_pos.1, false);
        }
        self.hovered = true;
        self.mouse_left_expanded_at = None;
        self.collapsed_since = None;
        self.collapsed_via_outside_click = false;
        self.ai_show_history_menu = false;
        self.ai_show_model_menu = false;
        self.app_volume_drawer_open = false;
        self.audio_output_popover_open = false;
        self.rec_out_menu_open = false;
        self.rec_in_menu_open = false;
        self.notif_inbox_open = false;
        self.inbox_reply_id = None;
        self.inbox_reply_text.clear();
        self.notch_resizing = false;
        self.notch_resize_live_h = None;
        self.notch_resize_preview_preset = None;
        self.mascot_eyes.last_activity_ms = get_tick_ms();
        if resolved == CarouselPage::Shelf && self.shelf_mode == ShelfMode::Phone {
            self.refresh_phone_received_files();
        }
        if resolved == CarouselPage::Record && self.rec_output_devices.is_empty() {
            crate::win32::window::spawn_warm_audio_devices(windows::Win32::Foundation::HWND(
                self.notch_hwnd_raw as _,
            ));
        }
        if resolved != CarouselPage::Shelf {
            self.close_lightbox();
        }
        if resolved != CarouselPage::Ai
            && !(resolved == CarouselPage::Focus
                && self.focused_field == FocusedField::FocusCustomDuration)
            && !(resolved == CarouselPage::Calendar && self.focused_field.is_calendar_form())
        {
            self.focused_field = FocusedField::None;
        }
        if resolved == CarouselPage::Music {
            self.maybe_fetch_lyrics(self.notch_hwnd_raw);
        }
        if let Some(slot) = self.page_slot(resolved) {
            if !was_expanded {
                self.page_pos.snap(slot as f32);
            } else {
                let n = self.enabled_pages().len().max(1) as f32;
                let norm = slot as f32;
                if (self.page_pos.target.rem_euclid(n) - norm).abs() > 0.01 {
                    self.set_carousel_target_shortest(resolved);
                }
            }
        }
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn set_carousel_target_shortest(&mut self, page: CarouselPage) {
        let n = self.enabled_pages().len().max(1) as isize;
        let cur_i = self.page_pos.target.round() as isize;
        let cur_mod = cur_i.rem_euclid(n);
        let dst = self.page_slot(page).unwrap_or(0) as isize;
        let diff = (dst - cur_mod).rem_euclid(n);
        let signed = if diff * 2 > n { diff - n } else { diff };
        self.page_pos.set_target((cur_i + signed) as f32);
    }

    /// Velocity-sensitive multi-tab step with smooth infinite wrap-around across all enabled tabs.
    pub fn step_page_by(&mut self, delta_steps: isize) {
        let pages = self.enabled_pages();
        if pages.len() <= 1 || delta_steps == 0 {
            return;
        }
        let n = pages.len() as isize;
        let cur_slot = self.page_slot(self.active_page).unwrap_or(0) as isize;
        let wrapped_slot = (cur_slot + delta_steps).rem_euclid(n) as usize;
        let cur_i = self.page_pos.target.round() as isize;

        let target_page = pages[wrapped_slot];
        let prev_active = self.active_page;
        let page_changed = prev_active != target_page;
        self.active_page = target_page;
        self.shelf_ctx_menu = None;
        self.webcam_overlay_open = false;
        self.vol_popover_open = false;
        self.vol_popover_hover = false;
        self.ai_show_history_menu = false;
        self.ai_show_model_menu = false;
        self.rec_out_menu_open = false;
        self.rec_in_menu_open = false;
        let keep_focus = (target_page == CarouselPage::Ai && self.focused_field == FocusedField::AiPrompt)
            || (target_page == CarouselPage::Focus
                && self.focused_field == FocusedField::FocusCustomDuration)
            || (target_page == CarouselPage::Shelf
                && self.focused_field == FocusedField::ClipSearch)
            || (target_page == CarouselPage::Calendar && self.focused_field.is_calendar_form());
        if !keep_focus {
            self.focused_field = FocusedField::None;
        }
        if target_page == CarouselPage::Music {
            self.media_newly_started_for_pill = false;
            self.maybe_fetch_lyrics(self.notch_hwnd_raw);
        }
        if page_changed {
            self.play_ui_sound_kind(UiSoundKind::TabSwitch);
            self.content_sharpness_t.snap(1.0);
            if self.config.bouncy_animations_enabled
                && self.config.motion_preset != MotionPreset::ReducedMotion
                && !self.is_ultra_battery_saver()
                && !self.is_light_power_mode()
            {
                self.dock_icon_kicks[target_page as usize].impulse(11.5);
            }
        }
        if target_page != CarouselPage::Widgets {
            self.set_widgets_edit_mode(false);
            self.set_widgets_float_mode(false);
        }
        self.begin_page_transition(
            prev_active,
            target_page,
            Some(if delta_steps >= 0 { 1.0 } else { -1.0 }),
        );
        self.page_pos.set_target((cur_i + delta_steps) as f32);
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn collapse_to_pill(&mut self) {
        self.collapse_to_pill_at(get_tick_ms());
    }

    pub fn collapse_to_pill_at(&mut self, now: u64) {
        if self.lifecycle == NotchLifecycle::Expanded {
            logger::event(&format!(
                "Lifecycle: Expanded -> Collapsed (auto-collapse, hide_delay={:.1}s, media_playing={}, lyrics_mode={})",
                self.config.hide_delay_secs, self.media.is_playing, self.config.lyrics_mode
            ));
        }
        self.lifecycle = NotchLifecycle::Collapsed;
        self.last_auto_hide_blocker = None;
        self.pinned = false;
        self.webcam_overlay_open = false;
        self.vol_popover_open = false;
        self.vol_popover_hover = false;
        self.dock_hover = false;
        self.dock_leave_at_ms = None;
        self.focused_field = FocusedField::None;
        self.mouse_left_expanded_at = None;
        self.collapsed_via_outside_click = false;
        self.collapsed_since = Some(now);
        self.ai_show_history_menu = false;
        self.ai_show_model_menu = false;
        self.app_volume_drawer_open = false;
        self.audio_output_popover_open = false;
        self.rec_out_menu_open = false;
        self.rec_in_menu_open = false;
        self.notif_inbox_open = false;
        self.inbox_reply_id = None;
        self.inbox_reply_text.clear();
        self.cmd_palette_open = false;
        self.cmd_palette_t.set_target(0.0);
        self.qr_generator_open = false;
        self.clipboard_qr_text = None;
        self.notch_resizing = false;
        self.notch_resize_live_h = None;
        self.notch_resize_preview_preset = None;
        self.set_widgets_edit_mode(false);
        self.set_widgets_float_mode(false);
        if let Some(mut srv) = self.phone_drop_server.take() {
            srv.stop_now();
        }
        self.close_lightbox();
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn collapse_from_outside_click(&mut self) {
        let now = get_tick_ms();
        let leave_non_media_directly = self.active_page != CarouselPage::Music
            && !self.media_newly_started_for_pill
            && self.current_pill_blocker(now, false).is_none();
        if leave_non_media_directly {
            if self.lifecycle == NotchLifecycle::Expanded {
                logger::event(&format!(
                    "Lifecycle: Expanded -> Hidden directly (outside click from {:?}, no new media)",
                    self.active_page
                ));
            }
            self.pinned = false;
            if let Some(mut srv) = self.phone_drop_server.take() {
                srv.stop_now();
            }
            self.hide_offscreen_at(now);
            return;
        }
        if self.lifecycle == NotchLifecycle::Expanded {
            logger::event(&format!(
                "Lifecycle: Expanded -> Collapsed (outside click, outside_hide_delay={:.1}s, media_playing={}, lyrics_mode={})",
                self.config.outside_click_hide_delay_secs, self.media.is_playing, self.config.lyrics_mode
            ));
        }
        self.lifecycle = NotchLifecycle::Collapsed;
        self.last_auto_hide_blocker = None;
        self.pinned = false;
        self.hovered = false;
        self.mouse_inside_notch = false;
        self.release_edge_pull(false);
        self.edge_bulge_x.snap(0.0);
        self.edge_bulge_y.snap(0.0);
        self.edge_ripple_amp.snap(0.0);
        self.webcam_overlay_open = false;
        self.vol_popover_open = false;
        self.vol_popover_hover = false;
        self.dock_hover = false;
        self.dock_leave_at_ms = None;
        self.focused_field = FocusedField::None;
        self.mouse_left_expanded_at = None;
        self.collapsed_via_outside_click = true;
        self.collapsed_since = Some(get_tick_ms());
        self.ai_show_history_menu = false;
        self.ai_show_model_menu = false;
        self.app_volume_drawer_open = false;
        self.audio_output_popover_open = false;
        self.notif_inbox_open = false;
        self.inbox_reply_id = None;
        self.inbox_reply_text.clear();
        self.cmd_palette_open = false;
        self.cmd_palette_t.set_target(0.0);
        self.qr_generator_open = false;
        self.clipboard_qr_text = None;
        self.notch_resizing = false;
        self.notch_resize_live_h = None;
        self.notch_resize_preview_preset = None;
        self.set_widgets_edit_mode(false);
        self.set_widgets_float_mode(false);
        if let Some(mut srv) = self.phone_drop_server.take() {
            srv.stop_now();
        }
        self.close_lightbox();
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn hide_offscreen_at(&mut self, now: u64) {
        let was_eyes_peek = self.lifecycle == NotchLifecycle::EyesPeek;
        if self.lifecycle != NotchLifecycle::Hidden {
            logger::event(&format!(
                "Lifecycle: {:?} -> Hidden (next_peek_in={:.1}s, media_playing={}, lyrics_mode={})",
                self.lifecycle,
                self.config.mascot_peek_interval_secs.clamp(5.0, 300.0),
                self.media.is_playing,
                self.config.lyrics_mode
            ));
        }
        self.lifecycle = NotchLifecycle::Hidden;
        self.eyes_peek_isolated = was_eyes_peek;
        self.droplet_dir_opening = false;
        if self.config.bouncy_animations_enabled
            && self.config.motion_preset != MotionPreset::ReducedMotion
            && !self.is_ultra_battery_saver()
            && !self.is_light_power_mode()
        {
            self.mag_pull_y.impulse(-60.0);
            // Smooth liquid water-droplet upward suction into top bezel (elongated neck, no fade)
            self.droplet_y_scale.impulse(0.62);
            self.droplet_stretch.impulse(0.42);
        }
        self.last_auto_hide_blocker = None;
        self.last_peek_blocker = None;
        self.peek_next_ms =
            now + (self.config.mascot_peek_interval_secs.clamp(5.0, 300.0) * 1000.0) as u64;
        self.hovered = false;
        self.mouse_inside_notch = false;
        self.release_edge_pull(false);
        self.edge_bulge_x.snap(0.0);
        self.edge_bulge_y.snap(0.0);
        self.edge_ripple_amp.snap(0.0);
        self.webcam_overlay_open = false;
        self.vol_popover_open = false;
        self.vol_popover_hover = false;
        self.dock_hover = false;
        self.dock_leave_at_ms = None;
        self.mouse_left_expanded_at = None;
        self.collapsed_since = None;
        self.collapsed_via_outside_click = false;
        self.focused_field = FocusedField::None;
        self.ai_show_history_menu = false;
        self.ai_show_model_menu = false;
        self.app_volume_drawer_open = false;
        self.audio_output_popover_open = false;
        self.notif_inbox_open = false;
        self.inbox_reply_id = None;
        self.inbox_reply_text.clear();
        self.cmd_palette_open = false;
        self.cmd_palette_t.set_target(0.0);
        self.qr_generator_open = false;
        self.clipboard_qr_text = None;
        self.notch_resizing = false;
        self.notch_resize_live_h = None;
        self.notch_resize_preview_preset = None;
        self.set_widgets_edit_mode(false);
        self.set_widgets_float_mode(false);
        self.mascot_eyes.sleep_t.set_target(0.0);
        self.mascot_eyes.gaze_x.set_target(0.0);
        self.mascot_eyes.gaze_y.set_target(0.0);
        self.mascot_eyes.wake_perk_t.set_target(0.0);
        self.mascot_eyes.happy_squint_t.set_target(0.0);
        self.pill_snapshot_valid = false;
        self.pill_trans_active = false;
        self.media_newly_started_for_pill = false;
        self.hovered_shelf_key = None;
        self.close_lightbox();
        self.recompute_targets();
        self.dirty = true;
    }

    pub(super) fn set_auto_hide_blocker(&mut self, stage: &str, reason: Option<&'static str>) {
        if self.last_auto_hide_blocker != reason {
            match reason {
                Some(r) => logger::event(&format!("[auto-hide] {stage} held visible: blocker={r}")),
                None => {
                    if let Some(prev) = self.last_auto_hide_blocker {
                        logger::event(&format!(
                            "[auto-hide] {stage} blocker cleared: prev={prev}"
                        ));
                    }
                }
            }
            self.last_auto_hide_blocker = reason;
        }
    }

    pub(super) fn set_peek_blocker(&mut self, reason: Option<&'static str>) {
        if self.last_peek_blocker != reason {
            match reason {
                Some(r) => logger::event(&format!("[mascot-peek] waiting/blocked: reason={r}")),
                None => {
                    if let Some(prev) = self.last_peek_blocker {
                        logger::event(&format!("[mascot-peek] blocker cleared: prev={prev}"));
                    }
                }
            }
            self.last_peek_blocker = reason;
        }
    }

    /// Returns active reason keeping Collapsed mini-pill visible, or None if free to hide.
    pub fn current_pill_blocker(&self, now: u64, include_mouse_inside: bool) -> Option<&'static str> {
        let lyrics_playing = self.config.lyrics_mode && self.media.has_session && self.media.is_playing;
        let proc_banner_active = self.config.process_monitor_enabled
            && self
                .process_monitor
                .finished_banner
                .is_some_and(|(_, _, exp)| now < exp);

        let rec_banner_active = self.rec_countdown_until_ms.is_some()
            || self.rec_banner_until_ms.is_some_and(|until| now < until);

        if include_mouse_inside && self.any_island_hovered() {
            Some("mouse_inside_notch")
        } else if self.widget_dock_hover.is_some() {
            Some("widget_dock_hover")
        } else if self.drag_hover {
            Some("drag_hover")
        } else if self.notif_reply_open
            || self.phone_notif_reply_open
            || self.focused_field == FocusedField::NotificationReply
        {
            Some("notif_reply_open")
        } else if self.dictation_active || self.dictation_processing {
            Some("dictation_active")
        } else if self.is_hud_active(now) {
            Some("hud_active")
        } else if self.has_prayer_reminder(now) {
            Some("prayer_reminder")
        } else if self.focus_nudge_label.is_some() {
            Some("focus_distraction_nudge")
        } else if self.has_active_notification(now) {
            Some("active_notification")
        } else if rec_banner_active {
            Some("screen_recording_banner")
        } else if self.is_phone_transfer_pill_active(now) {
            Some("phone_transfer_active")
        } else if proc_banner_active {
            Some("process_finished_banner")
        } else if self.live_state.active {
            Some("gemini_live_active")
        } else if lyrics_playing {
            Some("lyrics_mode_playing")
        } else {
            None
        }
    }

    /// Evaluates auto-collapse and auto-hide timers. Returns `true` if lifecycle transitioned.
    pub fn evaluate_auto_hide(&mut self, now: u64) -> bool {
        let expanded_blocker: Option<&'static str> = if self.any_island_hovered() {
            Some("mouse_inside_notch")
        } else if self.widget_dock_hover.is_some() {
            Some("widget_dock_hover")
        } else if self.widget_resize.is_some() || self.widget_drag.as_ref().is_some_and(|d| d.dragging) {
            Some("widget_editing")
        } else if self.drag_hover || self.drag_overlay_t.value > 0.08 {
            Some("drag_hover")
        } else if self.pinned {
            Some("pinned")
        } else if self.focused_field != FocusedField::None
            || self.cmd_palette_open
            || self.qr_generator_open
        {
            Some("focused_input")
        } else if self.ai_busy {
            Some("ai_busy")
        } else if self.voice_visual.active {
            Some("voice_recording")
        } else if self.ai_show_history_menu {
            Some("ai_history_menu")
        } else if self.ai_show_model_menu {
            Some("ai_model_menu")
        } else if self.lightbox_target.is_some() {
            Some("lightbox_open")
        } else if self.webcam_overlay_open {
            Some("webcam_overlay")
        } else if self.active_page == CarouselPage::Mirror {
            Some("mirror_tab_active")
        } else if crate::win32::snip::is_snip_active() {
            Some("snip_active")
        } else {
            None
        };

        let lyrics_playing = self.config.lyrics_mode && self.media.has_session && self.media.is_playing;
        let rec_banner_active = self.rec_countdown_until_ms.is_some()
            || self.rec_banner_until_ms.is_some_and(|until| now < until);
        let pill_blocker = self.current_pill_blocker(now, true);

        match self.lifecycle {
            NotchLifecycle::Expanded => {
                if let Some(reason) = expanded_blocker {
                    self.set_auto_hide_blocker("Expanded", Some(reason));
                    self.mouse_left_expanded_at = None;
                    return false;
                }
                self.set_auto_hide_blocker("Expanded", None);
                let delay_secs = self.config.collapse_delay_secs.clamp(0.5, 60.0);
                let left_at = match self.mouse_left_expanded_at {
                    Some(t) => t,
                    None => {
                        self.mouse_left_expanded_at = Some(now);
                        logger::event(&format!(
                            "[auto-hide] Expanded -> Collapse timer started ({delay_secs:.1}s, media_playing={}, lyrics_mode={})",
                            self.media.is_playing, self.config.lyrics_mode
                        ));
                        return false;
                    }
                };
                let delay_ms = (delay_secs * 1000.0) as u64;
                if now.saturating_sub(left_at) >= delay_ms {
                    // Leaving a non-Media tab goes straight back offscreen unless a NEW
                    // playing track just arrived or another active pill blocker needs the pill.
                    let skip_mini_pill = self.active_page != CarouselPage::Music
                        && !self.media_newly_started_for_pill
                        && self.current_pill_blocker(now, false).is_none();
                    if skip_mini_pill {
                        logger::event(&format!(
                            "Lifecycle: Expanded -> Hidden directly (left {:?}, no newly-started media)",
                            self.active_page
                        ));
                        self.pinned = false;
                        if let Some(mut srv) = self.phone_drop_server.take() {
                            srv.stop_now();
                        }
                        self.hide_offscreen_at(now);
                    } else {
                        self.collapse_to_pill_at(now);
                    }
                    return true;
                }
            }
            NotchLifecycle::Collapsed => {
                if let Some(reason) = pill_blocker {
                    self.set_auto_hide_blocker("Collapsed", Some(reason));
                    self.collapsed_since = None;
                    return false;
                }
                self.set_auto_hide_blocker("Collapsed", None);
                let target_secs = if self.collapsed_via_outside_click {
                    self.config.outside_click_hide_delay_secs.clamp(0.3, 60.0)
                } else {
                    self.config.hide_delay_secs.clamp(0.5, 60.0)
                };
                let since = match self.collapsed_since {
                    Some(t) => t,
                    None => {
                        self.collapsed_since = Some(now);
                        logger::event(&format!(
                            "[auto-hide] Collapsed -> Hidden timer started ({target_secs:.1}s, outside_click={}, media_playing={}, lyrics_mode={})",
                            self.collapsed_via_outside_click, self.media.is_playing, self.config.lyrics_mode
                        ));
                        return false;
                    }
                };
                let delay_ms = (target_secs * 1000.0) as u64;
                if now.saturating_sub(since) >= delay_ms {
                    self.hide_offscreen_at(now);
                    return true;
                }
            }
            NotchLifecycle::EyesPeek => {
                if lyrics_playing
                    || self.has_prayer_reminder(now)
                    || self.has_active_notification(now)
                    || rec_banner_active
                    || self.is_hud_active(now)
                    || self.drag_hover
                    || self.any_island_hovered()
                {
                    self.wake_collapsed();
                    return true;
                }
                let dur_ms = (self.config.mascot_peek_duration_secs.clamp(1.0, 15.0) * 1000.0) as u64;
                let ceiling_ms = dur_ms + 1_200;
                let elapsed_peek = now.saturating_sub(self.peek_started_ms);
                let active_done = now >= self.mascot_eyes.expression_timer_ms;
                if elapsed_peek >= ceiling_ms || (elapsed_peek >= dur_ms && active_done) {
                    self.hide_offscreen_at(now);
                    return true;
                }
            }
            NotchLifecycle::Hidden => {
                if !self.fullscreen_hidden
                    && (lyrics_playing
                        || self.has_prayer_reminder(now)
                        || self.has_active_notification(now)
                        || self.is_phone_transfer_pill_active(now)
                        || rec_banner_active
                        || self.is_hud_active(now)
                        || self.drag_hover)
                {
                    self.wake_collapsed();
                    return true;
                }
                let peek_blocker: Option<&'static str> = if !self.config.mascot_eyes_enabled {
                    Some("mascot_eyes_disabled")
                } else if !self.config.mascot_peek_enabled {
                    Some("mascot_peek_disabled")
                } else if self.fullscreen_hidden {
                    Some("fullscreen_hidden")
                } else if self.ai_busy {
                    Some("ai_busy")
                } else if self.voice_visual.active {
                    Some("voice_recording")
                } else {
                    None
                };
                self.set_peek_blocker(peek_blocker);
                if peek_blocker.is_none() && now >= self.peek_next_ms {
                    self.trigger_eyes_peek(now);
                    return true;
                }
            }
        }
        false
    }

    /// Returns the unified `(width, height)` in base DIPs shared across ALL expanded tabs.
    pub fn unified_expanded_dims(&self) -> (f32, f32) {
        if let Some(live_h) = self.notch_resize_live_h {
            let h = live_h.clamp(260.0, 424.0);
            let t = ((h - 288.0) / (404.0 - 288.0)).clamp(0.0, 1.0);
            let w = 570.0 + (740.0 - 570.0) * t;
            return (w, h);
        }
        let active_preset = self
            .notch_resize_preview_preset
            .unwrap_or(self.config.expanded_size_preset);
        let (pw, ph) = match active_preset {
            ExpandedSizePreset::Compact => (570.0_f32, 288.0_f32),
            ExpandedSizePreset::Standard => (660.0_f32, 340.0_f32),
            ExpandedSizePreset::Spacious => (740.0_f32, 404.0_f32),
        };
        if self.notch_resize_preview_preset.is_some() {
            return (pw, ph);
        }
        let w = if self.config.expanded_width_override >= 420.0 {
            self.config.expanded_width_override.clamp(420.0, 920.0)
        } else {
            pw
        };
        let h = if self.config.expanded_height_override >= 180.0 {
            self.config.expanded_height_override.clamp(180.0, 480.0)
        } else {
            ph
        };
        (w, h)
    }

    /// Returns the uniform expanded `(width, height)` in base DIPs across every Notch tab,
    /// honoring the user's size preset, drag-resize live height, and explicit overrides.
    pub fn expanded_dims_for_page(&self, _page: CarouselPage) -> (f32, f32) {
        self.unified_expanded_dims()
    }

    pub fn recompute_targets(&mut self) {
        self.update_side_island_targets();
        let tray_tgt = if self.is_widget_tray_open() { 1.0 } else { 0.0 };
        if self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver()
        {
            self.widget_tray_t.snap(tray_tgt);
        } else {
            self.widget_tray_t.set_target(tray_tgt);
        }
        let s = self.effective_scale();
        let ws = (self.config.notch_width_scale.clamp(0.85, 1.25)
            * self.config.notch_size_preset.width_multiplier())
        .clamp(0.68, 1.50);
        let cr = (self.config.corner_roundness.clamp(0.65, 1.35)
            * self.config.notch_corner_preset.roundness_multiplier())
        .clamp(0.32, 1.55);
        let now = get_tick_ms();
        let has_prayer_banner = self.has_prayer_reminder(now);
        let has_notif = self.has_active_notification(now);
        let hud_active = self.is_hud_active(now);
        let floating_lyrics = self.is_floating_lyrics_pill(now);
        let activities = self.live_activities(now);

        let (vis, mut tw, mut th, mut te, mut tb, tex) = if matches!(
            self.monitor_switch_phase,
            MonitorSwitchPhase::PullingUp { .. }
        ) {
            (0.0, 56.0 * s, 10.0 * s, 5.0 * s, 20.0 * s, 0.0)
        } else {
            match self.lifecycle {
                NotchLifecycle::Hidden => (0.0, 28.0 * s, 2.0 * s, 2.0 * s, 14.0 * s, 0.0),
                NotchLifecycle::EyesPeek => {
                    let es = self.config.mascot_eye_size.clamp(0.6, 1.6);
                    let peek_w = 92.0 + (es - 1.0).max(0.0) * 24.0;
                    let peek_h = 34.0 + (es - 1.0).max(0.0) * 8.0;
                    (1.0, peek_w * s * ws, peek_h * s, 10.0 * s, 16.0 * s * cr, 0.0)
                }
                NotchLifecycle::Expanded => {
                    let (ew, eh) = self.expanded_dims_for_page(self.active_page);
                    let dock_extra_h = if self.dock_hover
                        && self.lightbox_target.is_none()
                        && !self.webcam_overlay_open
                    {
                        34.0
                    } else {
                        0.0
                    };
                    (1.0, ew * s * ws, (eh + dock_extra_h) * s, 14.0 * s, 26.0 * s * cr, 1.0)
                }
                NotchLifecycle::Collapsed => {
                    let priv_dot_count = if self.config.privacy_indicators_enabled {
                        u8::from(self.privacy.mic_active) + u8::from(self.privacy.camera_active)
                    } else {
                        0
                    };
                    let priv_extra_w = (priv_dot_count as f32) * 14.0;
                    if self.widget_dock_hover.is_some() {
                        (1.0, 348.0 * s * ws, 52.0 * s, 12.0 * s, 20.0 * s * cr, 0.0)
                    } else if self.drag_hover {
                        (1.0, 340.0 * s * ws, 52.0 * s, 12.0 * s, 20.0 * s * cr, 0.0)
                    } else if has_prayer_banner {
                        (1.0, (348.0 + priv_extra_w) * s * ws, 44.0 * s, 11.0 * s, 18.0 * s * cr, 0.0)
                    } else if self.focus_nudge_label.is_some() {
                        (1.0, 412.0 * s * ws, 48.0 * s, 11.0 * s, 19.0 * s * cr, 0.0)
                    } else if has_notif {
                        if self.notif_reply_open {
                            (1.0, 420.0 * s * ws, 94.0 * s, 12.0 * s, 22.0 * s * cr, 0.0)
                        } else {
                            (1.0, 392.0 * s * ws, 54.0 * s, 12.0 * s, 20.0 * s * cr, 0.0)
                        }
                    } else if self.is_phone_transfer_pill_active(now) {
                        (1.0, 384.0 * s * ws, 46.0 * s, 11.0 * s, 19.0 * s * cr, 0.0)
                    } else if hud_active {
                        let hud_w = match self.hud_kind {
                            Some(HudKind::KeyboardLayout) => 274.0,
                            Some(HudKind::CapsLock) => 242.0,
                            Some(HudKind::DeviceEvent) => {
                                if self.device_event.as_ref().is_some_and(|e| {
                                    matches!(
                                        e.kind,
                                        crate::widgets::hud_monitors::DeviceKind::WiredPhone
                                    )
                                }) {
                                    356.0
                                } else {
                                    340.0
                                }
                            }
                            Some(HudKind::OcrCopied) => 316.0,
                            Some(HudKind::TrackChange) => 334.0,
                            Some(HudKind::DailyGlance) => 312.0,
                            Some(HudKind::Dictation) => 340.0,
                            Some(HudKind::PhoneTransfer) => 418.0,
                            Some(HudKind::PhoneContinuity) => {
                                if self.phone_notif_reply_open {
                                    424.0
                                } else {
                                    412.0
                                }
                            }
                            Some(HudKind::ResourceSpike) => 364.0,
                            Some(HudKind::OtpDetected) => 364.0,
                            Some(HudKind::BatteryHealth) => 388.0,
                            _ => 296.0,
                        };
                        let hud_h = match self.hud_kind {
                            Some(HudKind::PhoneContinuity) if self.phone_notif_reply_open => 94.0,
                            Some(HudKind::PhoneTransfer) => 50.0,
                            Some(HudKind::DeviceEvent) => 48.0,
                            Some(HudKind::PhoneContinuity) => 54.0,
                            Some(HudKind::TrackChange) | Some(HudKind::OtpDetected) => 46.0,
                            Some(HudKind::BatteryHealth) => 44.0,
                            Some(HudKind::DailyGlance) => 36.0,
                            _ => 42.0,
                        };
                        (1.0, hud_w * s * ws, hud_h * s, 11.0 * s, 18.0 * s * cr, 0.0)
                    } else if floating_lyrics {
                        (
                            1.0,
                            ((self.float_lyric_target_w + priv_extra_w) * s * ws).clamp(240.0 * s, 580.0 * s),
                            36.0 * s,
                            11.0 * s,
                            17.0 * s * cr,
                            0.0,
                        )
                    } else {
                        let proc_active = self.config.process_monitor_enabled
                            && (self.process_monitor.active.is_some()
                                || self
                                    .process_monitor
                                    .finished_banner
                                    .is_some_and(|(_, _, exp)| now < exp));
                        let base_w = match self.main_notch_owner() {
                            MainNotchOwner::Media => {
                                if self.config.show_prayer_in_idle_pill {
                                    284.0
                                } else {
                                    248.0
                                }
                            }
                            MainNotchOwner::Focus => 224.0,
                            MainNotchOwner::Recording => {
                                if self.rec_countdown_until_ms.is_some() {
                                    236.0
                                } else {
                                    282.0
                                }
                            }
                            MainNotchOwner::Idle => {
                                if self.live_state.active {
                                    304.0
                                } else if self.media.has_session {
                                    if self.config.show_prayer_in_idle_pill {
                                        284.0
                                    } else {
                                        248.0
                                    }
                                } else if proc_active {
                                    246.0
                                } else if self.active_prayer_pre_countdown().is_some() {
                                    226.0
                                } else if self.active_upcoming_calendar_event().is_some() {
                                    278.0
                                } else if (self.config.show_telemetry_pill
                                    || self.config.show_system_monitor)
                                    && self.system_stats.is_some()
                                {
                                    if self.config.show_telemetry_pill {
                                        352.0
                                    } else if self.config.show_network_in_monitor {
                                        320.0
                                    } else {
                                        256.0
                                    }
                                } else if self.config.show_prayer_in_idle_pill {
                                    252.0
                                } else {
                                    204.0
                                }
                            }
                        } + priv_extra_w;
                        if self.hovered || self.mouse_inside_notch {
                            (1.0, (base_w + 16.0) * s * ws, 38.0 * s, 11.0 * s, 17.0 * s * cr, 0.0)
                        } else {
                            (1.0, base_w * s * ws, 34.0 * s, 10.0 * s, 16.0 * s * cr, 0.0)
                        }
                    }
                }
            }
        };

        if self.lifecycle == NotchLifecycle::Collapsed
            && !self.notif_reply_open
            && !self.phone_notif_reply_open
        {
            match self.config.shape_mode {
                crate::config::NotchShapeMode::MinimalSlimCapsule => {
                    th = (th - 5.0 * s).max(26.0 * s);
                    te = 0.0;
                    tb = (th * 0.49).max(12.0 * s);
                }
                crate::config::NotchShapeMode::FlushTopBar => {
                    th = (th - 6.0 * s).max(24.0 * s);
                    tw = (tw + 14.0 * s).min(580.0 * s);
                    te = 0.0;
                    tb = 8.0 * s;
                }
                crate::config::NotchShapeMode::PermanentSplitDualPill => {
                    tw = (tw + 76.0 * s).min(590.0 * s);
                    te = 0.0;
                    tb = (th * 0.49).max(14.0 * s);
                }
                crate::config::NotchShapeMode::DynamicIsland => {
                    te = 0.0;
                }
                crate::config::NotchShapeMode::MacBookNotch => {}
            }
        }

        let show_split = self.lifecycle == NotchLifecycle::Collapsed
            && !self.drag_hover
            && !has_prayer_banner
            && !has_notif
            && !hud_active
            && !floating_lyrics
            && activities.len() >= 2;
        self.split_gap_t.set_target(if show_split { 1.0 } else { 0.0 });
        self.dock_t.set_target(
            if self.lifecycle == NotchLifecycle::Expanded
                && self.dock_hover
                && self.lightbox_target.is_none()
                && !self.webcam_overlay_open
            {
                1.0
            } else {
                0.0
            },
        );
        self.vol_popover_t.set_target(
            if self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Music
                && (self.vol_popover_open || self.vol_popover_hover || self.dragging_volume)
            {
                1.0
            } else {
                0.0
            },
        );
        self.art_scale.set_target(if self.media.has_session && self.media.is_playing {
            1.0
        } else {
            0.92
        });

        self.visibility_t.set_target(vis);
        self.pill_w.set_target(tw);
        self.pill_h.set_target(th);
        self.ear_r.set_target(te);
        self.bottom_r.set_target(tb);
        self.expand_t.set_target(tex);

        // Calibrated Liquid Water-Droplet & Dynamic Island spring curves:
        // Opening/appearing gets juicy underdamped water-droplet bounce; hiding sucks crisp up into bezel
        let spd = self.config.spring_speed_scale.clamp(0.5, 2.0);
        let damp = self.config.spring_damping_scale.clamp(0.75, 1.35);
        let dock_spd = self.config.dock_reveal_speed.clamp(0.5, 2.5);
        let opening_or_expanding = self.lifecycle == NotchLifecycle::Expanded
            || (self.lifecycle != NotchLifecycle::Hidden && vis > 0.5);
        let light_mode = self.is_light_power_mode();
        let (omega, raw_zeta) = if light_mode {
            (22.0_f32, 1.0_f32)
        } else {
            match self.config.motion_preset {
                MotionPreset::ReducedMotion => (28.0, 1.0),
                MotionPreset::Snappy => if opening_or_expanding { (20.0, 0.70) } else { (22.0, 0.88) },
                MotionPreset::Silky => if opening_or_expanding { (15.5, 0.68) } else { (17.5, 0.85) },
                MotionPreset::FluidIos => if opening_or_expanding { (17.5, 0.68) } else { (19.5, 0.86) },
            }
        };
        let zeta = if light_mode
            || !self.config.bouncy_animations_enabled
            || self.config.motion_preset == MotionPreset::ReducedMotion
        {
            1.0
        } else {
            (raw_zeta * damp).clamp(0.54, 1.05)
        };
        let eff_omega = if light_mode { omega } else { omega * spd.sqrt() };
        let drop_zeta: f32 = if light_mode
            || !self.config.bouncy_animations_enabled
            || self.config.motion_preset == MotionPreset::ReducedMotion
        {
            1.0
        } else if opening_or_expanding {
            (zeta - 0.04_f32).clamp(0.54, 1.05)
        } else {
            (0.90 * damp).clamp(0.68, 1.05)
        };
        let dock_zeta = if light_mode {
            1.0
        } else {
            (0.80 * damp).clamp(0.55, 1.02)
        };
        self.pill_w.tune_freq_damping(eff_omega, zeta);
        self.pill_h.tune_freq_damping(eff_omega, zeta);
        self.expand_t.tune_freq_damping(eff_omega, zeta);
        self.visibility_t.tune_freq_damping(
            if light_mode {
                eff_omega
            } else if opening_or_expanding {
                eff_omega * 1.10
            } else {
                eff_omega * 1.18
            },
            if light_mode {
                1.0
            } else if opening_or_expanding {
                drop_zeta
            } else {
                0.88
            },
        );
        self.ear_r.tune_freq_damping(eff_omega, zeta);
        self.bottom_r.tune_freq_damping(eff_omega, zeta);
        let crisp_spd = crate::util::spring::crisp_ui_speed_scale(spd);
        let preset_id = match self.config.motion_preset {
            MotionPreset::FluidIos => 0,
            MotionPreset::Snappy => 1,
            MotionPreset::Silky => 2,
            MotionPreset::ReducedMotion => 3,
        };
        let (pop_w, pop_z) = crate::util::spring::popover_curve(
            preset_id,
            spd,
            light_mode,
            self.is_ultra_battery_saver(),
            self.config.bouncy_animations_enabled,
        );
        self.dock_t.tune_freq_damping(14.5 * dock_spd * crisp_spd.sqrt(), dock_zeta);
        self.edge_bulge_x.tune_freq_damping(22.0 * spd.sqrt(), 0.55);
        self.edge_bulge_y.tune_freq_damping(22.0 * spd.sqrt(), 0.55);
        self.edge_ripple_amp.tune_freq_damping(12.0 * spd.sqrt(), 0.48);
        self.vol_popover_t.tune_freq_damping(pop_w, pop_z);
        self.shelf_ctx_menu_t
            .set_target(if self.shelf_ctx_menu.is_some() { 1.0 } else { 0.0 });
        self.model_menu_t
            .set_target(if self.ai_show_model_menu { 1.0 } else { 0.0 });
        self.history_menu_t
            .set_target(if self.ai_show_history_menu { 1.0 } else { 0.0 });
        let glow_active = self.dictation_active
            || self.dictation_processing
            || self.voice_visual.active
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Ai
                && self.ai_busy);
        self.edge_glow_t
            .set_target(if glow_active { 1.0 } else { 0.0 });
        self.hover_edge_pull_x.set_target(0.0);
        self.hover_edge_pull_y.set_target(0.0);
        if matches!(self.lifecycle, NotchLifecycle::Hidden | NotchLifecycle::EyesPeek) {
            self.release_edge_pull(false);
        }
        self.lyrics_morph_t
            .set_target(if self.config.lyrics_mode { 1.0 } else { 0.0 });
        self.hover_t
            .set_target(if self.hovered || self.mouse_inside_notch || self.drag_hover {
                1.0
            } else {
                0.0
            });
        self.volume_bar_t.set_target(if self.volume.muted {
            0.0
        } else {
            self.volume.level
        });
        self.brightness_bar_t
            .set_target((self.brightness_level as f32 / 100.0).clamp(0.0, 1.0));
        self.drag_overlay_t
            .set_target(if self.drag_hover { 1.0 } else { 0.0 });
        let is_eyes_isolated = self.lifecycle == NotchLifecycle::EyesPeek
            || (self.lifecycle == NotchLifecycle::Hidden && self.eyes_peek_isolated);
        let overlay_active = is_eyes_isolated
            || self.webcam_overlay_open
            || self.notif_inbox_open
            || self.onboarding_active
            || self.lightbox_target.is_some();
        let is_open_now = self.lifecycle == NotchLifecycle::Expanded
            || self.notif_inbox_open
            || self.lightbox_target.is_some()
            || self.webcam_overlay_open;
        if is_open_now {
            self.closed_since_ms = None;
            self.idle_trimmed_for_close = false;
        } else if self.closed_since_ms.is_none() {
            self.closed_since_ms = Some(get_tick_ms());
        }
        let base_alpha = if self.media.is_playing { 1.0 } else { 0.45 };
        self.ambient_alpha.set_target(
            crate::render::ui::effective_media_ambient_glow(
                self.lifecycle,
                self.active_page,
                self.config.media_ambient_glow,
                self.config.ambient_glow_strength,
                self.media.has_session,
                base_alpha,
                overlay_active,
            ),
        );
        if self.is_ultra_battery_saver() {
            self.snap_all_instant_transitions();
        }
    }

    pub fn should_animate(&self) -> bool {
        if self.fullscreen_hidden || self.display_off {
            return false;
        }
        let ultra = self.is_ultra_battery_saver();
        let springs_moving = !self.pill_w.is_settled()
            || !self.pill_h.is_settled()
            || !self.expand_t.is_settled()
            || !self.visibility_t.is_settled()
            || !self.page_pos.is_settled()
            || !self.page_transition_t.is_settled()
            || !self.shelf_ctx_menu_t.is_settled()
            || !self.lyrics_morph_t.is_settled()
            || !self.ear_r.is_settled()
            || !self.bottom_r.is_settled()
            || !self.hover_t.is_settled()
            || !self.volume_bar_t.is_settled()
            || !self.brightness_bar_t.is_settled()
            || !self.seg_shelf_t.is_settled()
            || !self.seg_shelf_filter_t.is_settled()
            || !self.seg_phone_filter_t.is_settled()
            || !self.rec_out_menu_t.is_settled()
            || !self.rec_in_menu_t.is_settled()
            || !self.seg_mirror_t.is_settled()
            || !self.seg_rec_target_t.is_settled()
            || !self.seg_rec_format_t.is_settled()
            || !self.seg_ai_mode_t.is_settled()
            || !self.lightbox_t.is_settled()
            || !self.expanded_sub_trans_t.is_settled()
            || !self.focus_sub_trans_t.is_settled()
            || !self.shelf_filter_trans_t.is_settled()
            || !self.calendar_editor_t.is_settled()
            || !self.calendar_month_t.is_settled()
            || !self.calendar_sel_col.is_settled()
            || !self.calendar_sel_row.is_settled()
            || !self.calendar_sel_vis.is_settled()
            || !self.calendar_agenda_t.is_settled()
            || !self.widgets_edit_t.is_settled()
            || !self.widget_tray_t.is_settled()
            || !self.widgets_float_mode_t.is_settled()
            || !self.widget_dock_hover_t.is_settled()
            || self.widget_resize.is_some()
            || self.widget_drag.as_ref().is_some_and(|d| d.dragging)
            || self.tray_drag.as_ref().is_some_and(|d| d.dragging)
            || self.widget_card_anims.values().any(|a| !a.is_settled())
            || !self.content_sharpness_t.is_settled()
            || self.page_worm_vel.abs() > 0.004
            || self.page_worm_stretch > 0.004
            || !self.mute_shake_t.is_settled()
            || !self.drag_overlay_t.is_settled()
            || !self.shelf_drop_bounce_t.is_settled()
            || !self.seg_focus_mode_t.is_settled()
            || !self.seg_focus_tab_t.is_settled()
            || self.focus_timer_running
            || self.quick_timer_running
            || self.stopwatch_running
            || !self.lyrics_scroll.is_settled()
            || !self.lyric_line_t.is_settled()
            || !self.float_lyric_t.is_settled()
            || !self.ambient_r.is_settled()
            || !self.ambient_g.is_settled()
            || !self.ambient_b.is_settled()
            || !self.ambient_alpha.is_settled()
            || !self.droplet_stretch.is_settled()
            || !self.droplet_y_scale.is_settled()
            || !self.dock_t.is_settled()
            || !self.dock_capsule_x.is_settled()
            || !self.dock_pill_w.is_settled()
            || self.dock_icon_kicks.iter().any(|s| !s.is_settled())
            || !self.gear_nudge_spring.is_settled()
            || !self.bell_swing_spring.is_settled()
            || !self.vol_popover_t.is_settled()
            || !self.art_scale.is_settled()
            || !self.split_gap_t.is_settled()
            || !self.mag_pull_x.is_settled()
            || !self.mag_pull_y.is_settled()
            || !self.press_recoil_t.is_settled()
            || !self.seg_shelf_t.is_settled()
            || !self.seg_shelf_filter_t.is_settled()
            || !self.seg_phone_filter_t.is_settled()
            || !self.rec_out_menu_t.is_settled()
            || !self.rec_in_menu_t.is_settled()
            || !self.seg_mirror_t.is_settled()
            || !self.seg_rec_target_t.is_settled()
            || !self.seg_rec_format_t.is_settled()
            || !self.seg_ai_mode_t.is_settled()
            || !self.toast_pill_t.is_settled()
            || !self.phone_send_anim_t.is_settled()
            || !self.side_rec.is_settled()
            || !self.side_focus.is_settled()
            || !self.side_split.is_settled()
            || self.side_rec_active()
            || self.side_focus_active()
            || !self.hover_edge_pull_x.is_settled()
            || !self.hover_edge_pull_y.is_settled()
            || !self.edge_bulge_x.is_settled()
            || !self.edge_bulge_y.is_settled()
            || !self.edge_ripple_amp.is_settled()
            || self.pinch_drop_active
            || self.has_active_odometer()
            || !self.expand_origin_x.is_settled()
            || !self.expand_origin_y.is_settled()
            || !self.expand_bias_x.is_settled()
            || !self.expand_lead_pull.is_settled()
            || !self.expand_trail_pull.is_settled()
            || !self.touch_ripple_t.is_settled()
            || !self.model_menu_t.is_settled()
            || !self.history_menu_t.is_settled()
            || !self.content_sharpness_t.is_settled()
            || !self.art_crossfade_t.is_settled()
            || !self.edge_glow_t.is_settled()
            || !self.pill_trans_t.is_settled()
            || !self.expanded_sub_trans_t.is_settled()
            || !self.kbd_flip_t.is_settled()
            || !self.update_pill_t.is_settled()
            || !self.app_mixer_t.is_settled()
            || !self.audio_output_t.is_settled()
            || !self.notif_inbox_t.is_settled()
            || !self.clipboard_qr_t.is_settled()
            || !self.cmd_palette_t.is_settled()
            || !self.focus_nudge_t.is_settled()
            || !self.onboarding_step_t.is_settled()
            || !self.focus_mixer_strip_t.is_settled()
            || self.notch_resizing
            || self.app_volume_drawer_open
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Music
                && self.config.lyrics_mode
                && self.media.has_session
                && self.current_lyrics.state == LyricsState::Loading)
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Shelf
                && self.shelf_mode == ShelfMode::Phone
                && self.phone_gallery_loading)
            || self.page_worm_stretch.abs() > 0.005
            || self.page_worm_vel.abs() > 0.005
            || get_tick_ms() < self.ai_copied_code_flash_ms
            || self.pill_trans_active
            || self.vol_rubber_band.abs() > 0.002
            || self.focus_vol_rubber_band.abs() > 0.002
            || self.seek_rubber_band.abs() > 0.002
            || self.ai_scroll_overscroll.abs() > 0.1
            || self.shelf_scroll_overscroll.abs() > 0.1
            || !self.mascot_eyes.sleep_t.is_settled()
            || !self.mascot_eyes.gaze_x.is_settled()
            || !self.mascot_eyes.gaze_y.is_settled()
            || !self.mascot_eyes.wake_perk_t.is_settled()
            || !self.mascot_eyes.happy_squint_t.is_settled()
            || self.mascot_eyes.wink_t > 0.005
            || self.mascot_eyes.blink_active
            || !self.lightbox_t.is_settled()
            || !self.phone_progress_smooth.is_settled()
            || !self.completion_pulse_t.is_settled()
            || !self.play_pause_t.is_settled()
            || !self.media_prev_kick.is_settled()
            || !self.media_next_kick.is_settled()
            || self.is_phone_transfer_pill_active(get_tick_ms())
            || !matches!(self.monitor_switch_phase, MonitorSwitchPhase::Idle)
            || !self.control_anims.is_empty()
            || !self.shelf_card_anims.is_empty()
            || !self.notif_dismiss_anims.is_empty()
            || !self.shelf_dismiss_anims.is_empty()
            || self.scrollbar_vis_alpha.iter().any(|&a| a > 0.01)
            || self.has_active_odometer()
            || self.live_state.active;

        // When completely hidden & settled, stop the render loop so idle CPU drops to ~0%.
        if self.lifecycle == NotchLifecycle::Hidden && !springs_moving && !self.dirty {
            return false;
        }

        let now = get_tick_ms();
        let visible_now = self.visibility_t.value > 0.02;
        let reduced = ultra || self.config.motion_preset == MotionPreset::ReducedMotion;
        let media_visible = self.lifecycle == NotchLifecycle::Collapsed
            || self.config.lyrics_mode
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Music
                && !self.webcam_overlay_open);
        let live_media_anim = !reduced
            && visible_now
            && self.media.has_session
            && self.media.is_playing
            && media_visible
            && (self.lifecycle != NotchLifecycle::Collapsed || !self.drag_hover);
        let mascot_expr_animated = matches!(
            self.mascot_eyes.active_expr,
            MascotExpression::CuriousLook
                | MascotExpression::CuriousLookAround
                | MascotExpression::CheekySideEye
                | MascotExpression::BouncyJoy
                | MascotExpression::HappyBounce
        );
        let mascot_eyes_visible = self.lifecycle == NotchLifecycle::EyesPeek
            || (self.lifecycle == NotchLifecycle::Collapsed
                && !self.media.has_session
                && !self.rec_state.active
                && !self.drag_hover
                && !self.is_hud_active(now)
                && !self.has_prayer_reminder(now)
                && !self.has_active_notification(now));
        let mascot_needs_step = mascot_expr_animated
            || self.mascot_eyes.blink_active
            || now >= self.mascot_eyes.next_blink_ms
            || (self.mascot_eyes.expr_settle_until_ms > 0
                && now >= self.mascot_eyes.expr_settle_until_ms)
            || (self.mascot_eyes.active_expr != MascotExpression::SoftBlink
                && now >= self.mascot_eyes.expression_timer_ms)
            || (self.config.mascot_cursor_tracking && self.mouse_inside_notch)
            || self.drag_hover;
        let live_mascot_anim =
            !reduced && visible_now && self.config.mascot_eyes_enabled && mascot_eyes_visible && mascot_needs_step;
        let live_ai_anim = self.ai_busy
            || self.voice_visual.active
            || self.dictation_active
            || self.dictation_processing;
        let live_proc_anim = self.config.process_monitor_enabled
            && visible_now
            && self.process_monitor.active.is_some();
        let live_rec_anim = (visible_now && self.rec_state.active)
            || self.rec_countdown_until_ms.is_some()
            || self.rec_banner_until_ms.is_some_and(|u| now < u);
        let live_tts_anim = self.tts_state.playing || self.tts_state.loading;
        let live_webcam_anim = self.webcam.is_active();
        let live_preview_anim = self.lightbox_target.is_some()
            && (self.media_preview.playing || self.lightbox_has_animated_media);
        let live_notif_inbox_anim = self.notif_inbox_open && self.notif_inbox_has_animated_media;
        let active_toast = !self.toast_pill_t.is_settled();
        let widgets_page_open =
            visible_now && self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Widgets;
        let live_weather_clock_anim = widgets_page_open
            && (crate::render::ui::is_weather_ambient_motion_active(
                self.config.weather_ambient_motion,
                self.effective_power_mode(),
            ) || (self.config.clock_analog_face && !ultra));
        let long_marquee_active = !reduced
            && visible_now
            && (self.compact_marquee.is_pending_or_active()
                || self.compact_sub_marquee.is_pending_or_active()
                || self.expanded_media_marquee.is_pending_or_active()
                || (self.media.has_session
                    && self.media.title.chars().count() >= 18
                    && !self.compact_marquee.paused_on_hover
                    && !self.expanded_media_marquee.paused_on_hover
                    && (self.lifecycle == NotchLifecycle::Collapsed
                        || (self.lifecycle == NotchLifecycle::Expanded
                            && self.active_page == CarouselPage::Music)))
                || self.active_notification.as_ref().is_some_and(|n| {
                    now < self.notif_expires_ms
                        && (n.title.chars().count() >= 20 || n.body.chars().count() >= 28)
                })
                || self.phone_notif_banner.as_ref().is_some_and(|b| {
                    now < b.expires_ms
                        && (b.title.chars().count() >= 20 || b.body.chars().count() >= 28)
                }));

        self.dirty
            || springs_moving
            || self.dragging_scrollbar.is_some()
            || self.pinch_drop_active
            || live_media_anim
            || live_mascot_anim
            || live_ai_anim
            || live_proc_anim
            || live_rec_anim
            || live_tts_anim
            || live_webcam_anim
            || live_preview_anim
            || live_notif_inbox_anim
            || active_toast
            || live_weather_clock_anim
            || long_marquee_active
    }

    /// True when any high-frequency spring physics, edge pull, drag, or active UI stream needs 125Hz frames.
    /// Steady background animations (Music waveform, Mascot idle gaze) drop gracefully to 30Hz (~33ms)
    /// to keep open-notch CPU near zero.
    pub fn needs_high_freq_frame(&self) -> bool {
        if self.effective_power_mode() != NotchPowerMode::Normal {
            return false;
        }
        let springs_moving = self.dirty
            || self.ai_busy
            || self.notch_resizing
            || self.app_volume_drawer_open
            || self.edge_pull_engaged
            || self.edge_approach_active
            || self.dragging_volume
            || self.dragging_seek
            || self.dragging_focus_vol
            || self.dragging_preview_seek
            || self.dragging_preview_vol
            || !self.pill_w.is_settled()
            || !self.pill_h.is_settled()
            || !self.expand_t.is_settled()
            || !self.visibility_t.is_settled()
            || !self.page_pos.is_settled()
            || !self.page_transition_t.is_settled()
            || !self.shelf_ctx_menu_t.is_settled()
            || !self.lyrics_morph_t.is_settled()
            || !self.dock_t.is_settled()
            || !self.dock_capsule_x.is_settled()
            || !self.dock_pill_w.is_settled()
            || self.dock_icon_kicks.iter().any(|s| !s.is_settled())
            || !self.gear_nudge_spring.is_settled()
            || !self.bell_swing_spring.is_settled()
            || !self.side_rec.is_settled()
            || !self.side_focus.is_settled()
            || !self.edge_bulge_x.is_settled()
            || !self.edge_bulge_y.is_settled()
            || !self.edge_ripple_amp.is_settled()
            || self.pinch_drop_active
            || self.has_active_odometer()
            || !self.vol_popover_t.is_settled()
            || !self.hover_t.is_settled()
            || !self.volume_bar_t.is_settled()
            || !self.brightness_bar_t.is_settled()
            || !self.seg_shelf_t.is_settled()
            || !self.seg_shelf_filter_t.is_settled()
            || !self.seg_phone_filter_t.is_settled()
            || !self.rec_out_menu_t.is_settled()
            || !self.rec_in_menu_t.is_settled()
            || !self.seg_mirror_t.is_settled()
            || !self.seg_rec_target_t.is_settled()
            || !self.seg_rec_format_t.is_settled()
            || !self.seg_ai_mode_t.is_settled()
            || !self.lightbox_t.is_settled()
            || !self.expanded_sub_trans_t.is_settled()
            || !self.focus_sub_trans_t.is_settled()
            || !self.shelf_filter_trans_t.is_settled()
            || !self.calendar_editor_t.is_settled()
            || !self.calendar_month_t.is_settled()
            || !self.calendar_sel_col.is_settled()
            || !self.calendar_sel_row.is_settled()
            || !self.calendar_sel_vis.is_settled()
            || !self.calendar_agenda_t.is_settled()
            || !self.widgets_edit_t.is_settled()
            || !self.widget_tray_t.is_settled()
            || !self.widgets_float_mode_t.is_settled()
            || !self.widget_dock_hover_t.is_settled()
            || self.widget_resize.is_some()
            || self.widget_drag.as_ref().is_some_and(|d| d.dragging)
            || self.tray_drag.as_ref().is_some_and(|d| d.dragging)
            || self.widget_card_anims.values().any(|a| !a.is_settled())
            || !self.content_sharpness_t.is_settled()
            || self.page_worm_vel.abs() > 0.004
            || self.page_worm_stretch > 0.004
            || !self.mute_shake_t.is_settled()
            || !self.drag_overlay_t.is_settled()
            || !self.shelf_drop_bounce_t.is_settled()
            || !self.seg_focus_mode_t.is_settled()
            || !self.seg_focus_tab_t.is_settled()
            || self.focus_timer_running
            || self.quick_timer_running
            || self.stopwatch_running
            || !self.lyrics_scroll.is_settled()
            || !self.app_mixer_t.is_settled()
            || !self.audio_output_t.is_settled()
            || !self.notif_inbox_t.is_settled()
            || !self.clipboard_qr_t.is_settled()
            || !self.cmd_palette_t.is_settled()
            || !self.focus_nudge_t.is_settled()
            || !self.onboarding_step_t.is_settled()
            || !self.focus_mixer_strip_t.is_settled()
            || !self.update_pill_t.is_settled()
            || !self.phone_progress_smooth.is_settled()
            || !self.completion_pulse_t.is_settled()
            || !self.play_pause_t.is_settled()
            || !self.media_prev_kick.is_settled()
            || !self.media_next_kick.is_settled()
            || self.is_phone_transfer_pill_active(get_tick_ms())
            || !self.control_anims.is_empty()
            || !self.shelf_card_anims.is_empty()
            || !self.notif_dismiss_anims.is_empty()
            || !self.shelf_dismiss_anims.is_empty()
            || !matches!(self.monitor_switch_phase, MonitorSwitchPhase::Idle);
        springs_moving
    }

    pub fn update_phone_transfer_anim(&mut self, now: u64, dt: f32) -> bool {
        if self.phone_progress_snap.active {
            let pct = (self.phone_progress_snap.pct() as f32 / 100.0).clamp(0.0, 1.0);
            if self.phone_transfer_hold_until_ms != 0 && pct < 0.08 {
                self.phone_progress_smooth.snap(0.0);
            }
            self.phone_transfer_hold_until_ms = 0;
            self.phone_transfer_last_sending = self.phone_progress_snap.sending;
            if !self.phone_progress_snap.file_name.is_empty() {
                self.phone_transfer_last_filename = self.phone_progress_snap.file_name.clone();
            }
            self.phone_progress_smooth.set_target(pct);
        } else if self.phone_progress_snap.finished && self.phone_progress_snap.success {
            if self.phone_transfer_hold_until_ms == 0 {
                self.phone_transfer_hold_until_ms = now + 1_200;
                self.phone_transfer_last_sending = self.phone_progress_snap.sending;
                if !self.phone_progress_snap.file_name.is_empty() {
                    self.phone_transfer_last_filename = self.phone_progress_snap.file_name.clone();
                }
                self.phone_progress_smooth.set_target(1.0);
                self.completion_pulse_t.snap(1.0);
                self.completion_pulse_t.set_target(0.0);
                self.recompute_targets();
            } else if now >= self.phone_transfer_hold_until_ms {
                self.phone_progress_snap.finished = false;
                self.phone_transfer_hold_until_ms = 0;
                self.phone_progress_smooth.set_target(0.0);
                self.recompute_targets();
            }
        } else if self.phone_transfer_hold_until_ms != 0 {
            self.phone_transfer_hold_until_ms = 0;
            self.phone_progress_smooth.set_target(0.0);
            self.recompute_targets();
        }
        self.phone_progress_smooth.step(dt)
    }

}
