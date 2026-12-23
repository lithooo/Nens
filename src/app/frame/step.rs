use super::*;

impl AppState {
    pub fn step_frame(&mut self) -> bool {
        let now = get_tick_ms();
        let was_animating = self.should_animate();
        let dt_ms = now.saturating_sub(self.last_tick_ms).min(50);
        let dt = (dt_ms as f32) / 1000.0;
        self.last_tick_ms = now;

        if self.hud_kind.is_some() && now >= self.hud_until_tick {
            if self.hud_kind == Some(HudKind::OtpDetected) {
                self.otp_pending_code = None;
                self.otp_copied_flash_until_ms = 0;
            }
            self.hud_kind = None;
            self.recompute_targets();
        }
        if self.otp_copied_flash_until_ms > 0 && now >= self.otp_copied_flash_until_ms {
            self.otp_copied_flash_until_ms = 0;
            self.otp_pending_code = None;
            if self.hud_kind == Some(HudKind::OtpDetected) {
                self.hud_kind = None;
                self.recompute_targets();
            }
            self.dirty = true;
        }
        if self.shelf_ctx_menu.is_some()
            && (self.lifecycle != NotchLifecycle::Expanded
                || self.active_page != CarouselPage::Shelf
                || self.lightbox_target.is_some())
        {
            self.shelf_ctx_menu = None;
            self.shelf_ctx_menu_t.set_target(0.0);
        }
        if let Some((_, until)) = self.status_toast {
            if now >= until {
                self.status_toast = None;
                self.toast_pill_t.set_target(0.0);
                self.dirty = true;
            }
        } else if self.toast_pill_t.target > 0.01 {
            self.toast_pill_t.set_target(0.0);
        }
        if let Some(snap) = &self.prayer.snapshot {
            if snap.active_reminder.is_some() && now >= snap.reminder_expires_tick {
                self.prayer.dismiss_reminder();
                self.recompute_targets();
            }
        }
        if self.translation_pill.visible && !self.translation_pill.loading && now >= self.translation_pill.expires_ms {
            self.translation_pill.visible = false;
            self.translation_pill.pill_t.set_target(0.0);
            self.dirty = true;
        }
        if let Some(st) = &self.system_stats {
            let k = (1.0 - (-11.0 * dt).exp()).clamp(0.0, 1.0);
            self.tele_cpu_anim += ((st.cpu_tenths as f32 / 10.0) - self.tele_cpu_anim) * k;
            self.tele_ram_anim += (st.ram_mb as f32 - self.tele_ram_anim) * k;
            self.tele_gpu_anim += ((st.proc_gpu_tenths as f32 / 10.0) - self.tele_gpu_anim) * k;
        }
        if self.active_notification.is_some()
            && !self.notif_reply_open
            && now >= self.notif_expires_ms
        {
            self.active_notification = None;
            self.notif_reply_text.clear();
            if self.focused_field == FocusedField::NotificationReply {
                self.focused_field = FocusedField::None;
            }
            self.recompute_targets();
            self.dirty = true;
        }

        // Gate WASAPI Loopback capture strictly to active playback while visible & display on
        let power_mode = self.effective_power_mode();
        let want_loopback = (self.config.visualizer_enabled
            || self.config.album_liquid_bg_enabled
            || self.config.beat_reactive_glow_enabled)
            && !self.fullscreen_hidden
            && !self.display_off
            && power_mode != NotchPowerMode::UltraBatterySaver
            && (power_mode != NotchPowerMode::Light || self.lifecycle == NotchLifecycle::Expanded)
            && self.lifecycle != NotchLifecycle::Hidden
            && self.lifecycle != NotchLifecycle::EyesPeek
            && self.media.has_session
            && self.media.is_playing;
        self.audio_visualizer.set_active(want_loopback);

        // Clipboard / QR Code Modal spring
        let qr_open = (self.clipboard_qr_text.is_some() || self.qr_generator_open)
            && self.lifecycle == NotchLifecycle::Expanded;
        self.clipboard_qr_t.set_target(if qr_open { 1.0 } else { 0.0 });
        if self.clipboard_qr_t.step(dt) {
            self.dirty = true;
        }
        if (self.clipboard_qr_text.is_some() || self.qr_generator_open)
            && self.clipboard_qr_t.value <= 0.01
            && self.clipboard_qr_t.target == 0.0
        {
            self.clipboard_qr_text = None;
            self.qr_generator_open = false;
        }

        // Command Palette & Focus Guard Nudge springs
        self.cmd_palette_t.set_target(
            if self.cmd_palette_open && self.lifecycle == NotchLifecycle::Expanded {
                1.0
            } else {
                0.0
            },
        );
        if self.cmd_palette_t.step(dt) {
            self.dirty = true;
        }
        self.focus_nudge_t
            .set_target(if self.focus_nudge_label.is_some() { 1.0 } else { 0.0 });
        if self.focus_nudge_t.step(dt) {
            self.dirty = true;
        }

        // Synced lyrics active line transition + auto-scroll centering + Floating pill line animation
        let active_idx_now = if self.current_lyrics.state == LyricsState::Synced {
            let pos_ms = (self.media.live_position_ms() + self.lyrics_offset_ms).max(0);
            active_line_index(&self.current_lyrics.lines, pos_ms)
        } else {
            None
        };

        if active_idx_now != self.lyric_active_idx {
            self.lyric_prev_idx = self.lyric_active_idx;
            self.lyric_active_idx = active_idx_now;
            self.lyric_line_t.snap(0.0);
            self.lyric_line_t.set_target(1.0);
        }

        if self.media.has_session && self.config.lyrics_mode {
            let fallback = format!("{} — {}", self.media.title, self.media.artist);
            let next_txt = self.current_lyric_line().unwrap_or(&fallback).to_string();
            if next_txt != self.float_lyric_cur {
                if !self.float_lyric_cur.is_empty() {
                    self.float_lyric_prev = std::mem::take(&mut self.float_lyric_cur);
                    self.float_lyric_t.snap(0.0);
                    self.float_lyric_t.set_target(1.0);
                } else {
                    self.float_lyric_t.snap(1.0);
                }
                self.float_lyric_cur = next_txt;
                self.float_lyric_anim_s = 0.0;
                let est = 104.0 + (self.float_lyric_cur.chars().count() as f32 * 6.5).clamp(136.0, 560.0);
                let max_w = self.config.float_lyrics_max_width.clamp(320.0, 720.0);
                self.float_lyric_target_w = est.clamp(240.0, max_w);
                self.recompute_targets();
            }
        }

        if self.media.has_session && self.config.lyrics_mode && self.float_lyric_anim_s < 3.0 {
            self.float_lyric_anim_s += dt;
        }

        let mut moved = false;
        moved |= self.update_phone_transfer_anim(now, dt);
        moved |= self.pill_w.step(dt);
        moved |= self.pill_h.step(dt);
        moved |= self.expand_t.step(dt);
        moved |= self.visibility_t.step(dt);
        moved |= self.page_pos.step(dt);
        moved |= self.page_transition_t.step(dt);
        if self.page_transition_t.is_settled() && self.page_transition_t.value >= 0.995 {
            self.prev_page = None;
            self.page_transition_distance = 0;
        }
        moved |= self.shelf_ctx_menu_t.step(dt);
        moved |= self.lyrics_morph_t.step(dt);
        moved |= self.ear_r.step(dt);
        moved |= self.bottom_r.step(dt);
        moved |= self.hover_t.step(dt);
        moved |= self.volume_bar_t.step(dt);
        moved |= self.brightness_bar_t.step(dt);
        moved |= self.mute_shake_t.step(dt);
        moved |= self.drag_overlay_t.step(dt);
        moved |= self.shelf_drop_bounce_t.step(dt);
        if self.focus_timer_running {
            self.focus_timer_rem_secs = (self.focus_timer_rem_secs - dt).max(0.0);
            moved = true;
            if self.focus_timer_rem_secs <= 0.0 {
                self.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                self.completion_pulse_t.snap(1.0);
                self.completion_pulse_t.set_target(0.0);
                if !self.focus_is_break {
                    let completed_secs = self.focus_timer_total_secs.max(1);
                    self.record_completed_focus_session(completed_secs);
                    if self.config.focus_auto_cycle {
                        self.focus_is_break = true;
                        let break_secs = self.config.focus_break_mins.clamp(1, 60) * 60;
                        self.focus_timer_rem_secs = break_secs as f32;
                        self.focus_timer_running = true;
                        self.set_status(format!(
                            "Focus complete ✓ · Break ({}m) started",
                            self.config.focus_break_mins.clamp(1, 60)
                        ));
                    } else {
                        self.focus_timer_running = false;
                        self.focus_side_paused = false;
                        self.set_status("Focus session complete ✓");
                    }
                } else {
                    self.focus_is_break = false;
                    self.focus_timer_rem_secs = self.focus_timer_total_secs.max(1) as f32;
                    if self.config.focus_auto_cycle {
                        self.focus_timer_running = true;
                        self.set_status("Break done · Next Focus cycle started");
                    } else {
                        self.focus_timer_running = false;
                        self.focus_side_paused = false;
                        self.set_status("Break complete");
                    }
                }
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                if let Some(dev) = self.config.phone_drop.paired_device.clone() {
                    crate::widgets::phone_drop::spawn_send_pc_event_to_phone(
                        dev,
                        self.config.phone_drop.pair_token.clone(),
                        "focus",
                        "Focus Timer Done",
                        &self.last_toast_text,
                    );
                }
            }
        }
        if self.quick_timer_running {
            self.quick_timer_rem_secs = (self.quick_timer_rem_secs - dt).max(0.0);
            moved = true;
            if self.quick_timer_rem_secs <= 0.0 {
                self.quick_timer_running = false;
                self.quick_timer_side_paused = false;
                self.quick_timer_rem_secs = self.quick_timer_total_secs.max(1) as f32;
                self.play_ui_sound_kind(UiSoundKind::TimerComplete);
                self.completion_pulse_t.snap(1.0);
                self.completion_pulse_t.set_target(0.0);
                let mins = self.quick_timer_total_secs / 60;
                let secs = self.quick_timer_total_secs % 60;
                let done_msg = format!("Timer Done · {:02}:{:02}", mins, secs);
                self.set_status(done_msg.clone());
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                if let Some(dev) = self.config.phone_drop.paired_device.clone() {
                    crate::widgets::phone_drop::spawn_send_pc_event_to_phone(
                        dev,
                        self.config.phone_drop.pair_token.clone(),
                        "focus",
                        "Quick Timer Complete",
                        &done_msg,
                    );
                }
                self.recompute_targets();
                self.dirty = true;
            }
        }
        if self.stopwatch_running {
            self.stopwatch_elapsed_secs += dt;
            moved = true;
        }
        moved |= self.translation_pill.pill_t.step(dt);
        moved |= self.lyrics_scroll.step(dt);
        moved |= self.lyric_line_t.step(dt);
        moved |= self.float_lyric_t.step(dt);
        moved |= self.ambient_r.step(dt);
        moved |= self.ambient_g.step(dt);
        moved |= self.ambient_b.step(dt);
        moved |= self.ambient_alpha.step(dt);
        moved |= self.droplet_stretch.step(dt);
        moved |= self.droplet_y_scale.step(dt);
        if self.lifecycle == NotchLifecycle::Expanded {
            if let Some(leave_t0) = self.dock_leave_at_ms {
                if !self.dock_hover {
                    self.dock_leave_at_ms = None;
                } else if now.saturating_sub(leave_t0) >= 180 {
                    self.dock_hover = false;
                    self.dock_leave_at_ms = None;
                    self.recompute_targets();
                    self.dirty = true;
                } else {
                    moved = true;
                }
            }
        } else {
            self.dock_leave_at_ms = None;
        }
        moved |= self.dock_t.step(dt);
        moved |= self.dock_capsule_x.step(dt);
        moved |= self.dock_pill_w.step(dt);
        for kick in &mut self.dock_icon_kicks {
            moved |= kick.step(dt);
        }
        moved |= self.gear_nudge_spring.step(dt);
        moved |= self.bell_swing_spring.step(dt);
        moved |= self.vol_popover_t.step(dt);
        moved |= self.art_scale.step(dt);
        moved |= self.split_gap_t.step(dt);
        moved |= self.mag_pull_x.step(dt);
        moved |= self.mag_pull_y.step(dt);
        moved |= self.press_recoil_t.step(dt);
        moved |= self.seg_shelf_t.step(dt);
        moved |= self.seg_shelf_filter_t.step(dt);
        moved |= self.seg_phone_filter_t.step(dt);
        moved |= self.seg_mirror_t.step(dt);
        moved |= self.seg_rec_target_t.step(dt);
        moved |= self.seg_rec_format_t.step(dt);
        moved |= self.seg_ai_mode_t.step(dt);
        moved |= self.seg_focus_mode_t.step(dt);
        moved |= self.seg_focus_tab_t.step(dt);
        moved |= self.focus_sub_trans_t.step(dt);
        moved |= self.shelf_filter_trans_t.step(dt);
        self.calendar_editor_t
            .set_target(if self.calendar_form_open { 1.0 } else { 0.0 });
        moved |= self.calendar_editor_t.step(dt);
        moved |= self.calendar_month_t.step(dt);
        if self.calendar_month_t.is_settled() && self.calendar_month_t.value >= 0.995 {
            self.calendar_prev_ym = None;
        }
        moved |= self.calendar_sel_col.step(dt);
        moved |= self.calendar_sel_row.step(dt);
        moved |= self.calendar_sel_vis.step(dt);
        moved |= self.calendar_agenda_t.step(dt);
        moved |= self.widgets_edit_t.step(dt);
        moved |= self.widget_tray_t.step(dt);
        moved |= self.widgets_float_mode_t.step(dt);
        moved |= self.widget_dock_hover_t.step(dt);
        for anim in self.widget_card_anims.values_mut() {
            moved |= anim.step(dt);
        }
        moved |= self.toast_pill_t.step(dt);
        moved |= self.phone_send_anim_t.step(dt);
        if self.phone_send_anim_t.target > 0.5 && self.phone_send_anim_t.is_settled() {
            self.phone_send_anim_t.set_target(0.0);
        }
        let sb_rate = 1.0 - (-18.0 * dt).exp();
        let sb_ultra = self.is_ultra_battery_saver();
        for (idx, val) in self.scrollbar_anims.iter_mut().enumerate() {
            let hovered = self.hovered_scrollbar.is_some_and(|s| s.index() == idx);
            let dragging = self.dragging_scrollbar.is_some_and(|(s, _)| s.index() == idx);
            let active = hovered || dragging;
            if active {
                self.scrollbar_last_active_ms[idx] = now;
            }
            let target = if active { 1.0 } else { 0.0 };
            if (*val - target).abs() > 0.002 {
                *val += (target - *val) * sb_rate;
                moved = true;
            } else {
                *val = target;
            }
            let vis_target = crate::render::ui::compute_auto_fade_scrollbar_alpha(
                now,
                self.scrollbar_last_active_ms[idx],
                hovered,
                dragging,
            );
            let cur_vis = self.scrollbar_vis_alpha[idx];
            if sb_ultra {
                if (cur_vis - vis_target).abs() > 0.002 {
                    self.scrollbar_vis_alpha[idx] = vis_target;
                    moved = true;
                }
            } else if (cur_vis - vis_target).abs() > 0.004 {
                self.scrollbar_vis_alpha[idx] += (vis_target - cur_vis) * sb_rate;
                moved = true;
            } else {
                self.scrollbar_vis_alpha[idx] = vis_target;
                if vis_target <= 0.002 && !active {
                    self.scrollbar_last_active_ms[idx] = 0;
                }
            }
            if vis_target > 0.004 && !active {
                moved = true;
            }
        }
        moved |= self.completion_pulse_t.step(dt);
        self.play_pause_t.set_target(if self.media.is_playing { 1.0 } else { 0.0 });
        moved |= self.play_pause_t.step(dt);
        moved |= self.media_prev_kick.step(dt);
        moved |= self.media_next_kick.step(dt);
        self.update_side_island_targets();
        moved |= self.side_rec.step(dt);
        moved |= self.side_focus.step(dt);
        moved |= self.side_split.step(dt);
        let idle_for_shift = self.lifecycle == NotchLifecycle::Collapsed
            && self.visibility_t.is_settled()
            && self.expand_t.is_settled()
            && !self.any_island_hovered();
        let next_shift = compute_pixel_shift_offset(now, self.config.oled_pixel_shift_enabled, idle_for_shift);
        if (next_shift.0 - self.pixel_shift_offset.0).abs() > 0.05
            || (next_shift.1 - self.pixel_shift_offset.1).abs() > 0.05
        {
            self.pixel_shift_offset = next_shift;
            moved = true;
        }
        moved |= self.hover_edge_pull_x.step(dt);
        moved |= self.hover_edge_pull_y.step(dt);
        moved |= self.edge_bulge_x.step(dt);
        moved |= self.edge_bulge_y.step(dt);
        moved |= self.edge_ripple_amp.step(dt);
        if self.edge_ripple_amp.value.abs() > 0.04 {
            self.edge_ripple_phase += dt;
            moved = true;
        } else {
            self.edge_ripple_phase = 0.0;
        }
        if self.pinch_drop_active {
            self.pinch_drop_x += self.pinch_drop_vx * dt;
            self.pinch_drop_y += self.pinch_drop_vy * dt;
            let drag = (1.0 - 5.2 * dt).max(0.0);
            self.pinch_drop_vx *= drag;
            self.pinch_drop_vy *= drag;
            self.pinch_drop_t = (self.pinch_drop_t - dt * 4.9).max(0.0);
            if self.pinch_drop_t <= 0.0 {
                self.pinch_drop_active = false;
            }
            moved = true;
        }
        moved |= self.expand_origin_x.step(dt);
        moved |= self.expand_origin_y.step(dt);
        moved |= self.expand_bias_x.step(dt);
        moved |= self.expand_lead_pull.step(dt);
        moved |= self.expand_trail_pull.step(dt);
        moved |= self.touch_ripple_t.step(dt);
        moved |= self.model_menu_t.step(dt);
        moved |= self.history_menu_t.step(dt);
        moved |= self.content_sharpness_t.step(dt);
        moved |= self.art_crossfade_t.step(dt);
        moved |= self.edge_glow_t.step(dt);
        moved |= self.pill_trans_t.step(dt);
        if self.pill_trans_active && self.pill_trans_t.is_settled() && self.pill_trans_t.value > 0.985 {
            self.pill_trans_active = false;
        }
        moved |= self.expanded_sub_trans_t.step(dt);
        moved |= self.kbd_flip_t.step(dt);

        // Detached GitHub Update Pill spring
        let want_upd_pill = (self.available_update.is_some()
            && !self.update_pill_dismissed
            && self.lifecycle == NotchLifecycle::Collapsed
            && !self.fullscreen_hidden)
            || !matches!(
                self.update_download.phase,
                crate::widgets::update_checker::UpdateInstallPhase::Idle
            ) && self.lifecycle == NotchLifecycle::Collapsed && !self.fullscreen_hidden;
        self.update_pill_t.set_target(if want_upd_pill { 1.0 } else { 0.0 });
        moved |= self.update_pill_t.step(dt);

        // New v0.75-alpha Panel / Drawer / Popover / Step Springs
        let music_visible = self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Music;
        self.app_mixer_t.set_target(if self.app_volume_drawer_open && music_visible { 1.0 } else { 0.0 });
        moved |= self.app_mixer_t.step(dt);

        self.audio_output_t.set_target(if self.audio_output_popover_open && music_visible { 1.0 } else { 0.0 });
        moved |= self.audio_output_t.step(dt);

        let rec_visible = self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Record;
        self.rec_out_menu_t.set_target(if self.rec_out_menu_open && rec_visible { 1.0 } else { 0.0 });
        moved |= self.rec_out_menu_t.step(dt);
        self.rec_in_menu_t.set_target(if self.rec_in_menu_open && rec_visible { 1.0 } else { 0.0 });
        moved |= self.rec_in_menu_t.step(dt);

        self.notif_inbox_t.set_target(if self.notif_inbox_open && self.lifecycle == NotchLifecycle::Expanded { 1.0 } else { 0.0 });
        moved |= self.notif_inbox_t.step(dt);

        if !self.reply_sent_until_ms.is_empty() {
            let before = self.reply_sent_until_ms.len();
            self.reply_sent_until_ms.retain(|_, &mut until| now < until);
            if self.reply_sent_until_ms.len() != before {
                moved = true;
            }
        }
        if !self.notif_dismiss_anims.is_empty() {
            let mut finished_ids = Vec::new();
            for (&id, anim) in &mut self.notif_dismiss_anims {
                if anim.step(dt) {
                    finished_ids.push(id);
                }
            }
            if !finished_ids.is_empty() {
                for id in &finished_ids {
                    self.notif_dismiss_anims.remove(id);
                    self.reply_sent_until_ms.remove(id);
                    if self.inbox_reply_id == Some(*id) {
                        self.inbox_reply_id = None;
                        self.inbox_reply_text.clear();
                        if self.focused_field == FocusedField::NotificationReply {
                            self.focused_field = FocusedField::None;
                        }
                    }
                }
                self.notif_inbox.retain(|n| !finished_ids.contains(&n.id));
            }
            moved = true;
        }
        if !self.shelf_dismiss_anims.is_empty() {
            let mut finished_paths = Vec::new();
            for (path, anim) in &mut self.shelf_dismiss_anims {
                if anim.step(dt) {
                    finished_paths.push(path.clone());
                }
            }
            if !finished_paths.is_empty() {
                for p in &finished_paths {
                    self.shelf_dismiss_anims.remove(p);
                }
                let mut idx = self.shelf.items.len();
                while idx > 0 {
                    idx -= 1;
                    if finished_paths.contains(&self.shelf.items[idx].path) {
                        self.shelf.remove_at(idx);
                    }
                }
                self.selected_shelf_idx = None;
            }
            moved = true;
        }

        self.onboarding_step_t.set_target(1.0);
        moved |= self.onboarding_step_t.step(dt);

        let want_focus_strip = !self.config.focus_custom_audio_enabled
            && self.config.focus_mixer_active.iter().any(|&b| b);
        self.focus_mixer_strip_t.set_target(if want_focus_strip { 1.0 } else { 0.0 });
        moved |= self.focus_mixer_strip_t.step(dt);

        // Drain async Per-App VU/Volume mailbox and refresh every 120ms ONLY while Apps drawer is open
        if let Ok(mut mb) = self.app_audio_mailbox.lock() {
            if let Some(fresh) = mb.take() {
                // Smooth VU peaks cleanly across refreshes while preserving any active volume edits
                let prev_peaks: HashMap<u32, f32> = self
                    .app_audio_sessions
                    .iter()
                    .map(|s| (s.pid, s.peak_level))
                    .collect();
                self.app_audio_sessions = fresh
                    .into_iter()
                    .map(|mut s| {
                        let prev = prev_peaks.get(&s.pid).copied().unwrap_or(0.0);
                        s.peak_level = (prev * 0.45 + s.peak_level * 0.55).clamp(0.0, 1.0);
                        s
                    })
                    .collect();
                moved = true;
            }
        }
        if self.app_volume_drawer_open && music_visible && now.saturating_sub(self.last_app_audio_poll_ms) >= 120 {
            self.trigger_app_audio_poll_async();
        }
        if self.audio_output_popover_open && music_visible && now.saturating_sub(self.last_audio_outputs_poll_ms) >= 2500 {
            crate::win32::window::spawn_warm_audio_devices(windows::Win32::Foundation::HWND(
                self.notch_hwnd_raw as _,
            ));
            self.last_audio_outputs_poll_ms = now;
        }

        // Advance phase_radians continuously during async shimmer states so shimmer sweeps smoothly
        let shimmer_active = (self.lifecycle == NotchLifecycle::Expanded
            && self.active_page == CarouselPage::Music
            && self.config.lyrics_mode
            && self.media.has_session
            && self.current_lyrics.state == LyricsState::Loading)
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Shelf
                && self.shelf_mode == ShelfMode::Phone
                && self.phone_gallery_loading)
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Ai
                && self.ai_busy);
        if shimmer_active {
            self.phase_radians = (self.phase_radians + (dt as f64) * 3.2) % std::f64::consts::TAU;
            moved = true;
        }

        // iOS-style circular split-wrap pagination pill spring (ω0 = 26, ζ = 0.82)
        let n_pages = self.enabled_pages().len().max(1) as f32;
        let worm_target = self.page_slot(self.active_page).unwrap_or(0) as f32;
        let mut worm_diff = worm_target - self.page_worm_pos;
        if worm_diff > n_pages * 0.5 {
            worm_diff -= n_pages;
        } else if worm_diff < -n_pages * 0.5 {
            worm_diff += n_pages;
        }
        if worm_diff.abs() > 0.0015 || self.page_worm_vel.abs() > 0.004 {
            let accel = worm_diff * 676.0 - self.page_worm_vel * 42.64;
            self.page_worm_vel += accel * dt;
            self.page_worm_pos = (self.page_worm_pos + self.page_worm_vel * dt).rem_euclid(n_pages);
            self.page_worm_stretch = (self.page_worm_vel.abs() * 0.08).clamp(0.0, 0.45);
            moved = true;
        } else {
            self.page_worm_pos = worm_target;
            self.page_worm_vel = 0.0;
            self.page_worm_stretch = 0.0;
        }

        for i in 0..4 {
            for c in 0..3 {
                let (nv, m) = exp_lerp(self.liquid_palette_rgb[i][c], self.liquid_target_rgb[i][c], 4.5, dt);
                self.liquid_palette_rgb[i][c] = nv;
                moved |= m;
            }
        }
        if self.edge_glow_t.value > 0.02 {
            self.edge_glow_phase = (self.edge_glow_phase + dt * 1.85) % std::f32::consts::TAU;
            moved = true;
        }
        if !self.dragging_volume && self.vol_rubber_band.abs() > 0.0005 {
            let (nv, mv) = exp_lerp(self.vol_rubber_band, 0.0, 22.0, dt);
            self.vol_rubber_band = nv;
            moved |= mv;
        }
        if !self.dragging_focus_vol && self.focus_vol_rubber_band.abs() > 0.0005 {
            let (nf, mf) = exp_lerp(self.focus_vol_rubber_band, 0.0, 22.0, dt);
            self.focus_vol_rubber_band = nf;
            moved |= mf;
        }
        if !self.dragging_seek && self.seek_rubber_band.abs() > 0.0005 {
            let (ns, ms) = exp_lerp(self.seek_rubber_band, 0.0, 22.0, dt);
            self.seek_rubber_band = ns;
            moved |= ms;
        }
        if self.ai_scroll_overscroll.abs() > 0.05 {
            let (na, ma) = exp_lerp(self.ai_scroll_overscroll, 0.0, 18.0, dt);
            self.ai_scroll_overscroll = na;
            moved |= ma;
        } else {
            self.ai_scroll_overscroll = 0.0;
        }
        if self.shelf_scroll_overscroll.abs() > 0.05 {
            let (ns, ms) = exp_lerp(self.shelf_scroll_overscroll, 0.0, 18.0, dt);
            self.shelf_scroll_overscroll = ns;
            moved |= ms;
        } else {
            self.shelf_scroll_overscroll = 0.0;
        }
        if self.lifecycle == NotchLifecycle::Hidden && self.visibility_t.value <= 0.015 && self.eyes_peek_isolated {
            self.eyes_peek_isolated = false;
        }
        moved |= self.lightbox_t.step(dt);

        if let Some(until) = self.rec_banner_until_ms {
            if now >= until {
                self.rec_banner_until_ms = None;
                self.dirty = true;
            }
        }
        if self.rec_countdown_until_ms.is_some() {
            if let Some(until) = self.rec_countdown_until_ms {
                if now >= until {
                    self.rec_countdown_until_ms = None;
                    if let Some((rx, ry, rw, rh)) = self.rec_pending_target_rect.take() {
                        let hwnd = windows::Win32::Foundation::HWND(self.notch_hwnd_raw as _);
                        let opts = RecordJobOptions::from_config(rx, ry, rw, rh, &self.config.recorder)
                            .with_include_nens(self.config.recorder_include_nens);
                        self.screen_recorder.start_with_options(hwnd, opts);
                        if let Ok(st) = self.screen_recorder.state.lock() {
                            self.rec_state = st.clone();
                        }
                        self.rec_banner_until_ms = Some(now + 2_600);
                        self.recompute_targets();
                    }
                }
            }
            moved = true;
        }
        if self.tts_state.playing || self.tts_state.loading {
            moved = true;
        }
        let visible_now = !(self.lifecycle == NotchLifecycle::Hidden && self.visibility_t.value < 0.02);
        if self.ai_busy
            || self.voice_visual.active
            || self.dictation_active
            || (visible_now && self.rec_state.active)
        {
            self.spinner_radians = (self.spinner_radians + dt * 3.5) % std::f32::consts::TAU;
            moved = true;
        }

        // Mascot eyes: 20 smooth animated expressions with non-rushed neutral settling bridge
        if (self.lifecycle == NotchLifecycle::Collapsed || self.lifecycle == NotchLifecycle::EyesPeek)
            && self.config.mascot_eyes_enabled
        {
            let is_peek = self.lifecycle == NotchLifecycle::EyesPeek;
            self.mascot_eyes.expr_phase = (self.mascot_eyes.expr_phase + dt * 2.4) % 100.0;
            moved = true;

            if self.mouse_inside_notch {
                self.mascot_eyes.active_expr = MascotExpression::SoftBlink;
                self.mascot_eyes.current_expression = 0;
                self.mascot_eyes.expr_settle_until_ms = 0;
            } else if is_peek && self.config.mascot_single_expr_per_peek {
                // Single-expression mode: play the initial expression smoothly without interrupting or switching.
                if now >= self.mascot_eyes.expression_timer_ms {
                    self.mascot_eyes.active_expr = MascotExpression::SoftBlink;
                    self.mascot_eyes.current_expression = 0;
                }
            } else if self.mascot_eyes.expr_settle_until_ms > 0 {
                // Smooth neutral resting gap before seamlessly starting next expression
                if now >= self.mascot_eyes.expr_settle_until_ms {
                    self.mascot_eyes.expr_settle_until_ms = 0;
                    let (next_expr, next_count) = pick_enabled_mascot_expression_anti_repeat(
                        &self.config.mascot_expr_enabled,
                        now ^ self.peek_started_ms,
                        self.mascot_eyes.last_picked_expr,
                        self.mascot_eyes.consecutive_expr_count,
                    );
                    self.mascot_eyes.last_picked_expr = Some(next_expr);
                    self.mascot_eyes.consecutive_expr_count = next_count;
                    if matches!(
                        next_expr,
                        MascotExpression::PlayfulWink | MascotExpression::CheekyWink
                    ) && !matches!(
                        self.mascot_eyes.active_expr,
                        MascotExpression::PlayfulWink | MascotExpression::CheekyWink
                    ) {
                        self.mascot_eyes.wink_right = !self.mascot_eyes.wink_right;
                    }
                    self.mascot_eyes.active_expr = next_expr;
                    self.mascot_eyes.current_expression = next_expr.index() as u8;
                    self.mascot_eyes.expr_started_ms = now;
                    if next_expr == MascotExpression::DoubleBlink {
                        self.mascot_eyes.blink_active = true;
                        self.mascot_eyes.blink_closing = true;
                        self.mascot_eyes.double_blink_pending = true;
                    }
                    self.mascot_eyes.expression_timer_ms = now + mascot_expr_duration_ms(next_expr);
                }
            } else if now >= self.mascot_eyes.expression_timer_ms {
                // Expression completed 100%: transition cleanly to neutral rest bridge (~420ms) first!
                self.mascot_eyes.active_expr = MascotExpression::SoftBlink;
                self.mascot_eyes.current_expression = 0;
                self.mascot_eyes.expr_settle_until_ms = now + 420;
            }

            let cur_expr = self.mascot_eyes.active_expr;
            let ctx_enabled = self.config.mascot_context_aware_enabled;
            let drag_near = ctx_enabled
                && (self.drag_hover || self.drag_overlay_t.value > 0.02)
                && self.cursor_pos.0 >= 0.0;
            let transfer_joy = ctx_enabled
                && (now < self.mascot_transfer_joy_until_ms
                    || (self.hud_kind == Some(HudKind::PhoneTransfer) && now < self.hud_until_tick));
            let battery_low = self.battery.has_battery
                && !self.battery.on_ac
                && !self.battery.charging
                && self.battery.percent > 0
                && self.battery.percent < 15;
            let focus_timer_active =
                (self.focus_timer_running && !self.focus_is_break) || self.quick_timer_running;
            let notif_peek = ctx_enabled
                && (now < self.mascot_notif_peek_until_ms
                    || self.has_active_notification(now)
                    || self.phone_notif_banner.is_some());
            let local_hour = self.local_hour_override.unwrap_or_else(|| unsafe {
                windows::Win32::System::SystemInformation::GetLocalTime().wHour
            });
            self.mascot_context_override = if ctx_enabled {
                classify_mascot_context_wave4(
                    drag_near,
                    transfer_joy,
                    battery_low,
                    focus_timer_active,
                    notif_peek,
                    local_hour,
                )
            } else {
                MascotContextOverride::None
            };
            let idle_sleep_now = ctx_enabled
                && !self.mouse_inside_notch
                && !drag_near
                && (self.pc_idle_ms >= 300_000 || now < self.mascot_demo_sleep_until_ms);

            if idle_sleep_now && !self.mascot_idle_sleeping {
                self.mascot_idle_sleeping = true;
            } else if !idle_sleep_now && self.mascot_idle_sleeping {
                self.mascot_idle_sleeping = false;
                // Calm wake blink + gentle perk on mouse/keyboard resume
                self.mascot_eyes.blink_active = true;
                self.mascot_eyes.blink_closing = false;
                self.mascot_eyes.blink_t = 0.85;
                self.mascot_eyes.wake_perk_t.snap(0.72);
                self.mascot_eyes.wake_perk_t.set_target(0.0);
            }

            let idle_drowsy_now = ctx_enabled
                && !self.mouse_inside_notch
                && !drag_near
                && self.pc_idle_ms >= 120_000
                && self.pc_idle_ms < 300_000;
            let midnight_drowsy = self.mascot_context_override == MascotContextOverride::LateNightSleepy;
            let want_sleep = idle_sleep_now
                || idle_drowsy_now
                || (!self.mouse_inside_notch
                    && !drag_near
                    && (midnight_drowsy
                        || matches!(
                            cur_expr,
                            MascotExpression::SleepyDoze | MascotExpression::CozyDrowsy
                        )
                        || (now.saturating_sub(self.mascot_eyes.last_activity_ms) >= 18_000
                            && self.config.mascot_expr_enabled[MascotExpression::SleepyDoze.index()])));
            self.mascot_eyes.sleep_t.set_target(if idle_sleep_now {
                1.0
            } else if idle_drowsy_now {
                0.58
            } else if want_sleep {
                if cur_expr == MascotExpression::CozyDrowsy {
                    0.56
                } else if midnight_drowsy {
                    0.62
                } else {
                    0.85
                }
            } else {
                0.0
            });
            moved |= self.mascot_eyes.sleep_t.step(dt);
            moved |= self.mascot_eyes.wake_perk_t.step(dt);

            if drag_near || (self.config.mascot_cursor_tracking && self.mouse_inside_notch && self.cursor_pos.0 >= 0.0) {
                let (pl, _, pw, ph) = self.last_pill_bounds;
                let tx = ((self.cursor_pos.0 - (pl + pw * 0.5)) / (pw * 0.45).max(30.0)).clamp(-1.0, 1.0);
                let ty = ((self.cursor_pos.1 - (ph * 0.5)) / 18.0).clamp(-1.0, 1.0);
                self.mascot_eyes.gaze_x.set_target(tx);
                self.mascot_eyes.gaze_y.set_target(ty);
            } else {
                let phase = self.mascot_eyes.expr_phase;
                let (gx_t, gy_t) = match cur_expr {
                    MascotExpression::CuriousLook => {
                        if (phase * 0.5) as u32 % 2 == 0 {
                            (-0.78, -0.16)
                        } else {
                            (0.78, 0.12)
                        }
                    }
                    MascotExpression::CuriousLookAround => {
                        let sweep = (phase * 1.15).sin();
                        (sweep * 0.88, (phase * 2.3).cos() * 0.24)
                    }
                    MascotExpression::ShyGlance | MascotExpression::ShyPeek => (-0.54, 0.48),
                    MascotExpression::CheekySideEye => {
                        let s = (phase * 1.4).sin().signum();
                        (0.86 * s, -0.06)
                    }
                    MascotExpression::BouncyJoy | MascotExpression::HappyBounce => {
                        (0.0, -(phase * 3.8).sin().abs() * 0.45)
                    }
                    _ => (0.0, 0.0),
                };
                self.mascot_eyes.gaze_x.set_target(gx_t);
                self.mascot_eyes.gaze_y.set_target(gy_t);
            }
            moved |= self.mascot_eyes.gaze_x.step(dt);
            moved |= self.mascot_eyes.gaze_y.step(dt);

            let want_wink = if !want_sleep
                && matches!(
                    cur_expr,
                    MascotExpression::PlayfulWink | MascotExpression::CheekyWink
                ) {
                let rem = self.mascot_eyes.expression_timer_ms.saturating_sub(now);
                if rem > 160 { 1.0 } else { 0.0 }
            } else {
                0.0
            };
            let (nw, mw) = exp_lerp(self.mascot_eyes.wink_t, want_wink, 20.0, dt);
            self.mascot_eyes.wink_t = nw;
            moved |= mw;

            let want_squint = if !want_sleep
                && matches!(
                    cur_expr,
                    MascotExpression::HappyArcs
                        | MascotExpression::CozySquint
                        | MascotExpression::ZenCalm
                ) {
                1.0
            } else {
                0.0
            };
            self.mascot_eyes.happy_squint_t.set_target(want_squint);
            moved |= self.mascot_eyes.happy_squint_t.step(dt);

            if !want_sleep && want_wink < 0.15 && want_squint < 0.25 {
                if !self.mascot_eyes.blink_active && now >= self.mascot_eyes.next_blink_ms {
                    self.mascot_eyes.blink_active = true;
                    self.mascot_eyes.blink_closing = true;
                    moved = true;
                }
                if self.mascot_eyes.blink_active {
                    if self.mascot_eyes.blink_closing {
                        self.mascot_eyes.blink_t = (self.mascot_eyes.blink_t + dt * 11.5).min(1.0);
                        if self.mascot_eyes.blink_t >= 1.0 {
                            self.mascot_eyes.blink_closing = false;
                        }
                    } else {
                        self.mascot_eyes.blink_t = (self.mascot_eyes.blink_t - dt * 9.5).max(0.0);
                        if self.mascot_eyes.blink_t <= 0.0 {
                            self.mascot_eyes.blink_active = false;
                            if self.mascot_eyes.double_blink_pending {
                                self.mascot_eyes.double_blink_pending = false;
                                self.mascot_eyes.next_blink_ms = now + 180;
                            } else {
                                let jitter = (now % 2400) + 2900;
                                self.mascot_eyes.double_blink_pending =
                                    cur_expr == MascotExpression::DoubleBlink || (now % 5) == 0;
                                self.mascot_eyes.next_blink_ms = now + jitter;
                            }
                        }
                    }
                    moved = true;
                }
            } else if self.mascot_eyes.blink_t > 0.005 {
                self.mascot_eyes.blink_t = (self.mascot_eyes.blink_t - dt * 12.0).max(0.0);
                if self.mascot_eyes.blink_t <= 0.0 {
                    self.mascot_eyes.blink_active = false;
                }
                moved = true;
            }
        } else {
            // Ensure mascot eye springs settle cleanly once hidden/expanded so idle CPU drops to ~0%.
            self.mascot_eyes.sleep_t.set_target(0.0);
            self.mascot_eyes.gaze_x.set_target(0.0);
            self.mascot_eyes.gaze_y.set_target(0.0);
            self.mascot_eyes.wake_perk_t.set_target(0.0);
            self.mascot_eyes.happy_squint_t.set_target(0.0);
            if self.lifecycle == NotchLifecycle::Hidden && self.visibility_t.value <= 0.02 {
                self.mascot_eyes.sleep_t.snap(0.0);
                self.mascot_eyes.gaze_x.snap(0.0);
                self.mascot_eyes.gaze_y.snap(0.0);
                self.mascot_eyes.wake_perk_t.snap(0.0);
                self.mascot_eyes.happy_squint_t.snap(0.0);
                self.mascot_eyes.wink_t = 0.0;
                self.mascot_eyes.blink_t = 0.0;
                self.mascot_eyes.blink_active = false;
                self.mascot_eyes.blink_closing = false;
            } else {
                moved |= self.mascot_eyes.sleep_t.step(dt);
                moved |= self.mascot_eyes.gaze_x.step(dt);
                moved |= self.mascot_eyes.gaze_y.step(dt);
                moved |= self.mascot_eyes.wake_perk_t.step(dt);
                moved |= self.mascot_eyes.happy_squint_t.step(dt);
                if self.mascot_eyes.wink_t > 0.0 {
                    let (nw, mw) = exp_lerp(self.mascot_eyes.wink_t, 0.0, 20.0, dt);
                    self.mascot_eyes.wink_t = if nw <= 0.004 { 0.0 } else { nw };
                    moved |= mw;
                }
                if self.mascot_eyes.blink_t > 0.0 || self.mascot_eyes.blink_active {
                    self.mascot_eyes.blink_t = (self.mascot_eyes.blink_t - dt * 12.0).max(0.0);
                    if self.mascot_eyes.blink_t <= 0.0 {
                        self.mascot_eyes.blink_active = false;
                        self.mascot_eyes.blink_closing = false;
                    }
                    moved = true;
                }
            }
        }

        // Normalize infinite carousel page_pos once settled so large wrap counts stay bounded
        let page_cnt = self.enabled_pages().len().max(1) as f32;
        if self.page_pos.is_settled()
            && (self.page_pos.target < 0.0 || self.page_pos.target >= page_cnt)
        {
            let norm = self.page_pos.target.rem_euclid(page_cnt);
            self.page_pos.snap(norm);
        }

        // Advance liquid droplet monitor switch phases
        match self.monitor_switch_phase {
            MonitorSwitchPhase::PullingUp {
                target_monitor,
                return_lifecycle,
            } => {
                if self.visibility_t.value <= 0.06 {
                    let s = self.effective_scale();
                    self.config.monitor_index = target_monitor;
                    self.monitor_switch_phase = MonitorSwitchPhase::DroppingIn { started_ms: now };
                    self.monitor_just_switched = true;
                    self.lifecycle = return_lifecycle;
                    self.pill_w.snap(52.0 * s);
                    self.pill_h.snap(48.0 * s);
                    self.visibility_t.snap(0.08);
                    self.droplet_stretch.snap(0.95);
                    self.droplet_stretch.set_target(0.0);
                    self.droplet_y_scale.snap(1.30);
                    self.droplet_y_scale.set_target(1.0);
                    self.recompute_targets();
                    moved = true;
                }
            }
            MonitorSwitchPhase::DroppingIn { started_ms } => {
                if (self.droplet_stretch.is_settled() && self.droplet_y_scale.is_settled())
                    || now.saturating_sub(started_ms) > 900
                {
                    self.monitor_switch_phase = MonitorSwitchPhase::Idle;
                    self.droplet_stretch.snap(0.0);
                    self.droplet_y_scale.snap(1.0);
                }
            }
            MonitorSwitchPhase::Idle => {}
        }

        // Tactile per-control hover glow & press-down micro-springs
        if let Some(id) = self.hovered_control_id {
            self.control_anims.entry(id).or_default();
        }
        if let Some(id) = self.pressed_control_id {
            self.control_anims.entry(id).or_default();
        }
        let hov_id = self.hovered_control_id;
        let prs_id = self.pressed_control_id;
        let ultra_ctrl = self.is_ultra_battery_saver();
        self.control_anims.retain(|&id, anim| {
            let th = if hov_id == Some(id) { 1.0 } else { 0.0 };
            let is_pressed = prs_id == Some(id);
            let tp = if is_pressed { 1.0 } else { 0.0 };
            if ultra_ctrl {
                if anim.hover != th || anim.press != tp || !anim.bounce.is_settled() {
                    moved = true;
                }
                anim.hover = th;
                anim.press = tp;
                anim.bounce.snap(1.0);
                return is_pressed || hov_id == Some(id);
            }
            if is_pressed {
                anim.bounce.set_target(0.96);
            } else if anim.bounce.target < 0.98 {
                anim.bounce.set_target(1.0);
                anim.bounce.impulse(0.55);
            }
            // Unified ~120ms ease-out hover & press curve
            let (nh, mh) = exp_lerp(anim.hover, th, 25.0, dt);
            let (np, mp) = exp_lerp(anim.press, tp, 28.0, dt);
            let mb = anim.bounce.step(dt);
            anim.hover = nh;
            anim.press = np;
            moved |= mh || mp || mb;
            is_pressed || hov_id == Some(id) || nh > 0.002 || np > 0.002 || !anim.bounce.is_settled()
        });

        // Smooth per-card Shelf hover progress (independent of child icon hover so icons never flicker)
        let active_shelf = self.lifecycle == NotchLifecycle::Expanded
            && self.active_page == CarouselPage::Shelf
            && self.lightbox_target.is_none();
        if !active_shelf {
            self.hovered_shelf_key = None;
        }
        if let Some(key) = self.hovered_shelf_key {
            self.shelf_card_anims.entry(key).or_insert(0.0);
        }
        let hov_key = self.hovered_shelf_key;
        self.shelf_card_anims.retain(|&key, val| {
            let target = if hov_key == Some(key) { 1.0 } else { 0.0 };
            let (nv, mv) = exp_lerp(*val, target, 16.0, dt);
            *val = nv;
            moved |= mv;
            hov_key == Some(key) || nv > 0.002
        });
        for odo in self.odometers.values_mut() {
            for d in &mut odo.digits {
                if d.progress < 1.0 {
                    d.progress = (d.progress + dt * 5.8).min(1.0);
                    moved = true;
                }
            }
        }
        self.odometers.retain(|_, v| {
            let settling = v.digits.iter().any(|d| d.progress < 1.0);
            settling || now.saturating_sub(v.last_used_ms) < 15_000
        });

        let power_mode = self.effective_power_mode();
        if !self.display_off
            && power_mode != NotchPowerMode::UltraBatterySaver
            && (power_mode != NotchPowerMode::Light || self.lifecycle == NotchLifecycle::Expanded)
            && self.visibility_t.value > 0.02
            && self.media.has_session
            && self.media.is_playing
            && self.config.album_art_style == crate::config::AlbumArtStyle::SpinningVinyl
        {
            self.vinyl_angle_rad = (self.vinyl_angle_rad + dt * 0.95) % std::f32::consts::TAU;
        }
        if !self.display_off
            && power_mode != NotchPowerMode::UltraBatterySaver
            && (power_mode != NotchPowerMode::Light || self.lifecycle == NotchLifecycle::Expanded)
            && (self.config.visualizer_enabled
                || self.config.album_liquid_bg_enabled
                || self.config.beat_reactive_glow_enabled)
            && self.visibility_t.value > 0.02
            && self.media.has_session
            && self.media.is_playing
        {
            self.phase_radians += dt as f64 * 5.2;
            self.liquid_mesh_phase += dt as f64 * 0.42;
            let sens = self.config.visualizer_sensitivity.clamp(0.3, 2.5);
            let live_bands = self.audio_visualizer.latest_bands();
            let raw_bass = if let Some(bands) = live_bands {
                (bands[0] * 0.65 + bands[1] * 0.35).clamp(0.0, 1.0)
            } else {
                0.28 + 0.35 * (0.5 + 0.5 * (self.phase_radians * 0.7).sin() as f32)
            };
            let (nb_avg, _) = exp_lerp(self.bass_avg, raw_bass, 3.2, dt);
            self.bass_avg = nb_avg;
            let beat_target = ((raw_bass - 0.14) * 1.45 * sens).clamp(0.0, 1.0);
            let beat_rate = if beat_target > self.beat_energy { 22.0 } else { 7.5 };
            let (nbe, _) = exp_lerp(self.beat_energy, beat_target, beat_rate, dt);
            self.beat_energy = nbe;
            if raw_bass > self.bass_avg * 1.24 && raw_bass > 0.34 {
                self.bass_pulse = ((raw_bass - self.bass_avg) * 2.8).clamp(self.bass_pulse, 1.0);
            } else {
                let (np, _) = exp_lerp(self.bass_pulse, 0.0, 9.0, dt);
                self.bass_pulse = np;
            }
            for (i, bar) in self.spectrum.iter_mut().enumerate() {
                let raw_target = if let Some(bands) = live_bands {
                    bands[i]
                } else {
                    0.28
                        + 0.65
                            * (0.5
                                + 0.5
                                    * (self.phase_radians * (1.2 + i as f64 * 0.37)
                                        + i as f64 * 1.1)
                                        .sin() as f32)
                };
                let target = (raw_target * sens).clamp(0.08, 1.0);
                let (val, _) = exp_lerp(*bar, target, 18.0, dt);
                *bar = val;
            }
            let beat_raw = (self.beat_energy * 0.55 + self.bass_pulse * 0.65).clamp(0.0, 1.0);
            let beat_rate = if beat_raw > self.beat_glow_env { 7.0 } else { 3.2 };
            let (nbg, _) = exp_lerp(self.beat_glow_env, beat_raw, beat_rate, dt);
            self.beat_glow_env = nbg;
            moved = true;
        } else {
            let (nbe, mbe) = exp_lerp(self.beat_energy, 0.0, 6.0, dt);
            let (np, mp) = exp_lerp(self.bass_pulse, 0.0, 8.0, dt);
            let (nbg, mbg) = exp_lerp(self.beat_glow_env, 0.0, 3.8, dt);
            self.beat_energy = nbe;
            self.bass_pulse = np;
            self.beat_glow_env = nbg;
            moved |= mbe || mp || mbg;
            for bar in &mut self.spectrum {
                let (val, m) = exp_lerp(*bar, 0.16, 12.0, dt);
                *bar = val;
                moved |= m;
            }
        }

        if self.ai_busy
            || self.voice_visual.active
            || self.rec_countdown_until_ms.is_some()
            || self.tts_state.loading
            || (self.visibility_t.value > 0.02
                && (self.rec_state.active
                    || (self.config.process_monitor_enabled
                        && self.process_monitor.active.is_some())))
        {
            self.spinner_radians = (self.spinner_radians + dt * 6.0) % std::f32::consts::TAU;
            moved = true;
        }

        let remote_focus_actions = crate::widgets::phone_drop::take_pending_focus_actions();
        for act in remote_focus_actions {
            self.apply_remote_focus_action(act);
            moved = true;
        }
        if crate::widgets::phone_drop::notes::take_notes_ui_dirty() {
            self.refresh_notes_from_disk();
            moved = true;
        }
        if self.notes_edit_target != NotesEditTarget::None
            && self.focused_field != FocusedField::NotificationReply
        {
            self.notes_edit_target = NotesEditTarget::None;
        }
        let shutdown_active = crate::widgets::phone_drop::current_shutdown_target_epoch_ms().is_some();
        if self.focus_timer_running
            || self.quick_timer_running
            || self.stopwatch_running
            || shutdown_active
        {
            if now.saturating_sub(self.last_remote_focus_sync_ms) >= 1000 {
                self.last_remote_focus_sync_ms = now;
                self.sync_remote_pc_status();
                if shutdown_active && self.active_page == CarouselPage::Focus {
                    moved = true;
                }
            }
        }

        if self.is_ultra_battery_saver() {
            moved |= self.snap_all_instant_transitions();
        } else if was_animating && !self.should_animate() {
            // Guarantee the final settled frame always paints once springs converge.
            moved = true;
        }

        let need_draw = self.dirty || moved;
        self.dirty = false;
        need_draw
    }
}
