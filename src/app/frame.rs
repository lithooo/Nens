use super::*;

impl AppState {
    pub fn begin_monitor_switch(&mut self, target_monitor: usize) {
        if target_monitor >= self.monitors.len() || target_monitor == self.config.monitor_index {
            return;
        }
        if !self.config.monitor_droplet_transition
            || self.config.motion_preset == MotionPreset::ReducedMotion
            || self.lifecycle == NotchLifecycle::Hidden
        {
            self.config.monitor_index = target_monitor;
            self.monitor_switch_phase = MonitorSwitchPhase::Idle;
            self.monitor_just_switched = true;
            self.recompute_targets();
            self.dirty = true;
            logger::event(&format!("Monitor switched directly to index {target_monitor}"));
            return;
        }
        logger::event(&format!(
            "Monitor droplet transition: {} -> {} (lifecycle={:?})",
            self.config.monitor_index, target_monitor, self.lifecycle
        ));
        let ret = self.lifecycle;
        self.monitor_switch_phase = MonitorSwitchPhase::PullingUp {
            target_monitor,
            return_lifecycle: ret,
        };
        self.visibility_t.set_target(0.0);
        self.droplet_stretch.set_target(1.0);
        self.droplet_y_scale.set_target(1.36);
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn trigger_eyes_peek(&mut self, now: u64) {
        logger::event(&format!(
            "Lifecycle: {:?} -> EyesPeek (standalone mascot peek, media_playing={}, lyrics_mode={})",
            self.lifecycle, self.media.is_playing, self.config.lyrics_mode
        ));
        self.set_peek_blocker(None);
        self.set_auto_hide_blocker("Hidden", None);
        self.lifecycle = NotchLifecycle::EyesPeek;
        self.eyes_peek_isolated = true;
        self.droplet_dir_opening = true;
        if self.config.motion_preset != MotionPreset::ReducedMotion && self.visibility_t.value < 0.25 {
            self.droplet_y_scale.impulse(0.85);
            self.droplet_stretch.snap(0.28);
            self.droplet_stretch.set_target(0.0);
        }
        self.peek_started_ms = now;
        let interval_ms = (self.config.mascot_peek_interval_secs.clamp(5.0, 300.0) * 1000.0) as u64;
        self.peek_next_ms = now + interval_ms;
        self.mascot_eyes.last_activity_ms = now;
        self.mascot_eyes.wink_t = 0.0;
        self.mascot_eyes.happy_squint_t.set_target(0.0);
        let (picked, next_count) = pick_enabled_mascot_expression_anti_repeat(
            &self.config.mascot_expr_enabled,
            now,
            self.mascot_eyes.last_picked_expr,
            self.mascot_eyes.consecutive_expr_count,
        );
        self.mascot_eyes.last_picked_expr = Some(picked);
        self.mascot_eyes.consecutive_expr_count = next_count;
        self.mascot_eyes.active_expr = picked;
        self.mascot_eyes.expr_phase = 0.0;
        self.mascot_eyes.sleep_t.set_target(if matches!(
            picked,
            MascotExpression::SleepyDoze | MascotExpression::CozyDrowsy
        ) {
            0.78
        } else {
            0.0
        });
        // Warm opening wake perk & greeting blink
        self.mascot_eyes.wake_perk_t.snap(0.70);
        self.mascot_eyes.wake_perk_t.set_target(0.0);
        self.mascot_eyes.blink_t = 0.35;
        self.mascot_eyes.blink_active = true;
        self.mascot_eyes.blink_closing = false;
        self.mascot_eyes.expr_started_ms = now;
        self.mascot_eyes.expr_settle_until_ms = 0;
        self.mascot_eyes.current_expression = picked.index() as u8;
        self.mascot_eyes.expression_timer_ms = now + mascot_expr_duration_ms(picked);
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn apply_magnetic_cursor_impulse(&mut self, cursor_x: f32, cursor_y: f32, opening: bool) {
        if self.config.motion_preset == MotionPreset::ReducedMotion {
            return;
        }
        let cx = CANVAS_LOGICAL_W * 0.5;
        let bx = ((cursor_x - cx) / 150.0).clamp(-1.0, 1.0);
        let speed = self.config.spring_speed_scale.clamp(0.5, 2.0);
        self.mag_pull_x.impulse(bx * 155.0 * speed);
        let vert = if opening { 92.0 } else { 118.0 };
        let y_bias = ((cursor_y - 16.0) / 48.0).clamp(-0.5, 1.0);
        self.mag_pull_y.impulse((vert + y_bias * 42.0) * speed);
        self.droplet_y_scale.impulse(if opening { 0.45 } else { 0.65 });
    }

    pub fn trigger_press_recoil(&mut self, cursor_x: f32, cursor_y: f32) {
        self.last_press_pos = (cursor_x, cursor_y);
        self.touch_ripple_pos = (cursor_x, cursor_y);
        if self.config.motion_preset != MotionPreset::ReducedMotion {
            self.touch_ripple_t.snap(0.0);
            self.touch_ripple_t.set_target(1.0);
        } else {
            self.touch_ripple_t.snap(1.0);
        }
        self.dirty = true;
    }

    pub fn update_collapsed_hover_pull(&mut self, cursor_x: f32, cursor_y: f32) {
        self.update_localized_edge_pull(cursor_x, cursor_y);
    }
}

/// Exact 2D line segment intersection against active notch walls so fast mouse flicks never skip edge pull.
fn segment_crosses_notch_border(
    p0: (f32, f32),
    p1: (f32, f32),
    lx: f32,
    rx: f32,
    top_min: f32,
    bot: f32,
    skip_bottom: bool,
) -> Option<(f32, f32, f32, f32)> {
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let mut best: Option<(f32, f32, f32, f32, f32)> = None;
    let mut consider = |t: f32, ix: f32, iy: f32, ux: f32, uy: f32| {
        if (0.0..=1.0).contains(&t) {
            if best.map_or(true, |(bt, _, _, _, _)| t >= bt) {
                best = Some((t, ix, iy, ux, uy));
            }
        }
    };

    if dx.abs() > 0.05 {
        let tl = (lx - p0.0) / dx;
        let yl = p0.1 + tl * dy;
        if yl >= -4.0 && yl <= bot + 4.0 {
            consider(tl, lx, yl.clamp(top_min, bot), -1.0, 0.0);
        }
        let tr = (rx - p0.0) / dx;
        let yr = p0.1 + tr * dy;
        if yr >= -4.0 && yr <= bot + 4.0 {
            consider(tr, rx, yr.clamp(top_min, bot), 1.0, 0.0);
        }
    }
    if !skip_bottom && dy.abs() > 0.05 {
        let tb = (bot - p0.1) / dy;
        let xb = p0.0 + tb * dx;
        if xb >= lx - 4.0 && xb <= rx + 4.0 {
            consider(tb, xb.clamp(lx + 8.0, rx - 8.0), bot, 0.0, 1.0);
        }
    }

    best.map(|(_, ix, iy, ux, uy)| (ix, iy, ux, uy))
}

impl AppState {
    /// Computes localized magnetic surface-tension bulge along the nearest perimeter point on
    /// outside approach (Collapsed & Expanded) OR inside exit pull up to `snap_break_distance_px`,
    /// launching an underdamped rubber snap-back (`ω₀ ≈ 22, ζ ≈ 0.55`) and perimeter ripple wave on break.
    pub fn update_localized_edge_pull(&mut self, cursor_x: f32, cursor_y: f32) {
        let strength = self.config.magnetic_edge_pull_strength.clamp(0.0, 2.50);
        if matches!(self.lifecycle, NotchLifecycle::Hidden | NotchLifecycle::EyesPeek)
            || self.config.motion_preset == MotionPreset::ReducedMotion
            || strength <= 0.01
        {
            self.release_edge_pull(false);
            return;
        }

        let (bx, _by, bw, bh) = self.last_pill_bounds;
        let top_dip = self.notch_top_y_dip / self.effective_scale().max(0.5);
        let lx = bx;
        let rx = bx + bw.max(40.0);
        let bot = top_dip + bh.max(20.0);
        let top_min = top_dip + if self.lifecycle == NotchLifecycle::Expanded { 14.0 } else { 8.0 };

        let dock_zone_active = self.lifecycle == NotchLifecycle::Expanded
            && (self.dock_hover
                || self.dock_t.value > 0.04
                || self.dock_bounds_dip.is_some_and(|(l, t, r, b)| {
                    cursor_x >= l - 16.0 && cursor_x <= r + 16.0 && cursor_y >= t - 8.0 && cursor_y <= b + 28.0
                }));

        let prev_pt = self.prev_edge_cursor_dip;
        self.prev_edge_cursor_dip = Some((cursor_x, cursor_y));

        let dl_raw = (cursor_x - lx).abs();
        let dr_raw = (rx - cursor_x).abs();
        let snap_break = self.config.snap_break_distance_px.clamp(10.0, 100.0);

        let is_inside = cursor_x >= lx && cursor_x <= rx && cursor_y >= top_dip && cursor_y <= bot;
        if is_inside {
            let dl = cursor_x - lx;
            let dr = rx - cursor_x;
            let db = if dock_zone_active { f32::MAX } else { bot - cursor_y };
            let wall_dist = dl.min(dr).min(db).max(0.0);
            let engage_zone = if self.lifecycle == NotchLifecycle::Expanded { 32.0 } else { 18.0 };
            if wall_dist < engage_zone && self.mouse_inside_notch {
                self.edge_pull_engaged = true;
                self.edge_approach_active = false;
                let anchor_pt = if dl <= dr && dl <= db {
                    (lx, cursor_y.clamp(top_min, bot))
                } else if dr <= dl && dr <= db {
                    (rx, cursor_y.clamp(top_min, bot))
                } else {
                    (cursor_x.clamp(lx + 10.0, rx - 10.0), bot)
                };
                self.edge_anchor = anchor_pt;
                let tension = ((1.0 - wall_dist / engage_zone) * 5.2 * strength).clamp(0.0, 28.0);
                let (ux, uy) = if dl <= dr && dl <= db {
                    (-1.0, 0.0)
                } else if dr <= dl && dr <= db {
                    (1.0, 0.0)
                } else {
                    (0.0, 1.0)
                };
                self.edge_bulge_x.set_target(ux * tension);
                self.edge_bulge_y.set_target(uy * tension);
            } else if self.edge_pull_engaged || self.edge_approach_active {
                self.release_edge_pull(false);
            }
            return;
        }

        // Compute nearest allowed border point cleanly
        let (bx_edge, by_edge) = if cursor_x < lx {
            (lx, cursor_y.clamp(top_min, bot))
        } else if cursor_x > rx {
            (rx, cursor_y.clamp(top_min, bot))
        } else if dock_zone_active {
            let side_x = if dl_raw <= dr_raw { lx } else { rx };
            (side_x, cursor_y.clamp(top_min, bot))
        } else {
            (cursor_x.clamp(lx + 8.0, rx - 8.0), bot)
        };

        let out_dx = cursor_x - bx_edge;
        let out_dy = cursor_y - by_edge;
        let out_dist = (out_dx * out_dx + out_dy * out_dy).sqrt();
        let approach_radius = (snap_break + 38.0).clamp(48.0, 140.0);

        // Continuous line-segment border crossing check: even fast mouse flicks trigger pull & pinch-off cleanly!
        let seg_hit = prev_pt.and_then(|p0| {
            segment_crosses_notch_border(
                p0,
                (cursor_x, cursor_y),
                lx,
                rx,
                top_min,
                bot,
                dock_zone_active,
            )
        });
        let crossed_bottom = cursor_y > bot && prev_pt.is_some_and(|(_, py)| py <= bot);

        if let Some((ix, iy, ux, uy)) = seg_hit {
            if !self.edge_pull_engaged && !(crossed_bottom && dock_zone_active) {
                self.edge_pull_engaged = true;
                self.edge_approach_active = false;
                self.edge_anchor = (ix, iy);
                if out_dist > snap_break {
                    // Single-frame fast flick already crossed snap_break -> peak stretch + immediate droplet pinch-off!
                    let peak = (snap_break * 0.65 * strength).clamp(6.0, 88.0);
                    self.edge_bulge_x.snap(ux * peak);
                    self.edge_bulge_y.snap(uy * peak);
                    self.release_edge_pull(true);
                    return;
                }
            }
        }

        if self.edge_pull_engaged {
            // Suppress bottom dock conflict dynamically if cursor sweeps into bottom dock area
            if crossed_bottom && dock_zone_active {
                self.release_edge_pull(false);
                return;
            }
            if out_dist <= snap_break {
                let pull_scale = 0.78 * strength;
                self.edge_anchor = (bx_edge, by_edge);
                let tx = (out_dx * pull_scale).clamp(-96.0, 96.0);
                let ty = (out_dy * pull_scale).clamp(-96.0, 96.0);
                self.edge_bulge_x.set_target(tx);
                self.edge_bulge_y.set_target(ty);
            } else {
                // Crossed Snap-Break Distance -> organic droplet recoil + water-surface ripple!
                self.release_edge_pull(true);
            }
        } else if !(dock_zone_active && cursor_y > bot)
            && out_dist > 0.5
            && out_dist < approach_radius
            && cursor_y <= bot + approach_radius
        {
            // Outside Approach magnetic pull: wide droplet meniscus reaches gently toward cursor
            self.edge_approach_active = true;
            self.edge_anchor = (bx_edge, by_edge);
            let prox = (1.0 - out_dist / approach_radius).powi(2);
            let pull_mag = ((out_dist * 0.45).min(24.0) * prox * strength).clamp(0.0, 64.0);
            self.edge_bulge_x.set_target((out_dx / out_dist) * pull_mag);
            self.edge_bulge_y.set_target((out_dy / out_dist) * pull_mag);
        } else if self.edge_approach_active {
            self.release_edge_pull(false);
        }
    }

    pub fn release_edge_pull(&mut self, launch_ripple: bool) {
        let was_engaged = self.edge_pull_engaged;
        let bx = self.edge_bulge_x.value;
        let by = self.edge_bulge_y.value;
        let cur_mag = (bx * bx + by * by).sqrt();
        let rip_int = self.config.droplet_ripple_intensity.clamp(0.0, 2.0);
        self.edge_pull_engaged = false;
        self.edge_approach_active = false;
        self.edge_bulge_x.set_target(0.0);
        self.edge_bulge_y.set_target(0.0);
        if launch_ripple
            && cur_mag > 1.2
            && rip_int > 0.02
            && self.config.motion_preset != MotionPreset::ReducedMotion
        {
            if was_engaged && cur_mag > 2.2 {
                // Pinch-off micro-droplet detaching from stretched meniscus tip toward cursor
                let nx = bx / cur_mag;
                let ny = by / cur_mag;
                let speed = ((cur_mag * 2.4) * (0.65 + 0.35 * rip_int)).clamp(24.0, 96.0);
                self.pinch_drop_active = true;
                self.pinch_drop_x = self.edge_anchor.0 + bx * 0.88;
                self.pinch_drop_y = self.edge_anchor.1 + by * 0.88;
                self.pinch_drop_vx = nx * speed;
                self.pinch_drop_vy = ny * speed;
                self.pinch_drop_r = ((3.4 + cur_mag * 0.14) * (0.55 + 0.45 * rip_int)).clamp(2.4, 10.5);
                self.pinch_drop_t = 1.0;
                // Snap stretched neck inward past equilibrium so concave crater forms at anchor
                self.edge_bulge_x.snap(bx * 0.14);
                self.edge_bulge_y.snap(by * 0.14);
                self.edge_bulge_x.set_target(0.0);
                self.edge_bulge_y.set_target(0.0);
            }
            self.edge_ripple_anchor = self.edge_anchor;
            self.edge_ripple_amp.snap(((cur_mag * 0.72) * rip_int).clamp(3.0, 24.0));
            self.edge_ripple_amp.set_target(0.0);
            self.edge_ripple_phase = 0.0;
        }
    }

    pub fn begin_origin_expand(&mut self, page: CarouselPage, click_x: f32, click_y: f32) {
        if self.config.motion_preset != MotionPreset::ReducedMotion {
            let (bx, _by, bw, _bh) = self.last_pill_bounds;
            let cx = bx + bw * 0.5;
            let bias = ((click_x - cx) / (bw * 0.5).max(24.0)).clamp(-1.0, 1.0);
            self.expand_origin_x.snap(click_x.clamp(120.0, CANVAS_LOGICAL_W - 120.0));
            self.expand_origin_y.snap(click_y.clamp(0.0, 72.0));
            self.expand_origin_x.set_target(CANVAS_LOGICAL_W * 0.5);
            self.expand_origin_y.set_target(0.0);
            self.expand_bias_x.snap(bias);
            self.expand_bias_x.set_target(0.0);
            self.expand_lead_pull.snap(1.0);
            self.expand_lead_pull.set_target(0.0);
            self.expand_trail_pull.snap(1.0);
            self.expand_trail_pull.set_target(0.0);
        }
        self.trigger_press_recoil(click_x, click_y);
        self.expand_page(page);
    }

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
            battery_pct: if bat.has_battery { bat.percent } else { self.battery.percent },
            battery_charging: if bat.has_battery { bat.charging } else { self.battery.charging },
            has_battery: bat.has_battery || self.battery.has_battery,
            focus_dnd: self.deep_focus_active,
            clipboard_items,
            focus,
            shutdown_target_epoch_ms: crate::widgets::phone_drop::current_shutdown_target_epoch_ms(),
            album_art_bytes: art_bytes,
            album_art_mime: art_mime,
            brightness_pct: crate::widgets::hud_monitors::query_display_brightness()
                .or(Some(self.brightness_level)),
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
            if from_hidden && self.config.motion_preset != MotionPreset::ReducedMotion {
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
        let page_changed = !was_expanded || self.active_page != resolved;
        if !was_expanded {
            self.play_ui_sound_kind(UiSoundKind::NotchExpand);
        } else if self.active_page != resolved {
            self.play_ui_sound_kind(UiSoundKind::TabSwitch);
        }
        self.lifecycle = NotchLifecycle::Expanded;
        self.eyes_peek_isolated = false;
        self.droplet_dir_opening = true;
        self.active_page = resolved;
        self.notif_reply_open = false;
        self.phone_notif_reply_open = false;
        self.hover_edge_pull_x.set_target(0.0);
        self.hover_edge_pull_y.set_target(0.0);
        if page_changed {
            if self.config.motion_preset == MotionPreset::ReducedMotion {
                self.content_sharpness_t.snap(1.0);
            } else {
                self.content_sharpness_t.snap(0.0);
                self.content_sharpness_t.set_target(1.0);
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
        if resolved == CarouselPage::Record {
            self.rec_output_devices = crate::widgets::audio_power::enumerate_audio_outputs();
            self.rec_input_devices = crate::widgets::audio_power::enumerate_audio_inputs();
        }
        if resolved != CarouselPage::Shelf {
            self.close_lightbox();
        }
        if resolved != CarouselPage::Ai
            && !(resolved == CarouselPage::Focus
                && self.focused_field == FocusedField::FocusCustomDuration)
        {
            self.focused_field = FocusedField::None;
        }
        if resolved == CarouselPage::Music {
            self.maybe_fetch_lyrics(self.notch_hwnd_raw);
        }
        if let Some(slot) = self.page_slot(resolved) {
            let n = self.enabled_pages().len().max(1) as f32;
            let norm = slot as f32;
            if (self.page_pos.target.rem_euclid(n) - norm).abs() > 0.01 {
                self.set_carousel_target_shortest(resolved);
                if self.config.motion_preset != MotionPreset::ReducedMotion {
                    self.pill_w.impulse(24.0);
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
        let page_changed = self.active_page != target_page;
        self.active_page = target_page;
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
                && self.focused_field == FocusedField::ClipSearch);
        if !keep_focus {
            self.focused_field = FocusedField::None;
        }
        if target_page == CarouselPage::Music {
            self.maybe_fetch_lyrics(self.notch_hwnd_raw);
        }
        if page_changed {
            self.play_ui_sound_kind(UiSoundKind::TabSwitch);
            if self.config.motion_preset != MotionPreset::ReducedMotion {
                self.content_sharpness_t.snap(0.0);
                self.content_sharpness_t.set_target(1.0);
                self.dock_icon_kicks[target_page as usize].impulse(11.5);
                self.pill_w.impulse(28.0);
            }
        }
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
        self.notch_resizing = false;
        self.notch_resize_live_h = None;
        self.notch_resize_preview_preset = None;
        if let Some(mut srv) = self.phone_drop_server.take() {
            srv.stop_now();
        }
        self.close_lightbox();
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn collapse_from_outside_click(&mut self) {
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
        self.notch_resizing = false;
        self.notch_resize_live_h = None;
        self.notch_resize_preview_preset = None;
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
        if self.config.motion_preset != MotionPreset::ReducedMotion {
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
        self.notch_resizing = false;
        self.notch_resize_live_h = None;
        self.notch_resize_preview_preset = None;
        self.mascot_eyes.sleep_t.set_target(0.0);
        self.mascot_eyes.gaze_x.set_target(0.0);
        self.mascot_eyes.gaze_y.set_target(0.0);
        self.mascot_eyes.wake_perk_t.set_target(0.0);
        self.mascot_eyes.happy_squint_t.set_target(0.0);
        self.hovered_shelf_key = None;
        self.close_lightbox();
        self.recompute_targets();
        self.dirty = true;
    }

    fn set_auto_hide_blocker(&mut self, stage: &str, reason: Option<&'static str>) {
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

    fn set_peek_blocker(&mut self, reason: Option<&'static str>) {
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

    /// Evaluates auto-collapse and auto-hide timers. Returns `true` if lifecycle transitioned.
    pub fn evaluate_auto_hide(&mut self, now: u64) -> bool {
        let expanded_blocker: Option<&'static str> = if self.mouse_inside_notch {
            Some("mouse_inside_notch")
        } else if self.drag_hover || self.drag_overlay_t.value > 0.08 {
            Some("drag_hover")
        } else if self.pinned {
            Some("pinned")
        } else if self.focused_field != FocusedField::None {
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

        // Strict rule: playing or paused media NEVER keeps Collapsed visible unless Synced Lyrics
        // mode is explicitly ON and audio is actively playing. Ongoing monitored processes (e.g.
        // agy/cargo) decorate the pill while visible but must not block auto-hide; only the brief
        // completion banner (4.5s) holds it up transiently.
        let lyrics_playing = self.config.lyrics_mode && self.media.has_session && self.media.is_playing;
        let proc_banner_active = self.config.process_monitor_enabled
            && self
                .process_monitor
                .finished_banner
                .is_some_and(|(_, _, exp)| now < exp);

        let rec_banner_active = self.rec_countdown_until_ms.is_some()
            || self.rec_banner_until_ms.is_some_and(|until| now < until);

        let pill_blocker: Option<&'static str> = if self.mouse_inside_notch {
            Some("mouse_inside_notch")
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
        };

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
                    self.collapse_to_pill_at(now);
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
                    || self.mouse_inside_notch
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
        let s = self.effective_scale();
        let ws = self.config.notch_width_scale.clamp(0.85, 1.25);
        let cr = self.config.corner_roundness.clamp(0.65, 1.35);
        let now = get_tick_ms();
        let has_prayer_banner = self.has_prayer_reminder(now);
        let has_notif = self.has_active_notification(now);
        let hud_active = self.is_hud_active(now);
        let floating_lyrics = self.is_floating_lyrics_pill(now);
        let activities = self.live_activities(now);

        let (vis, tw, th, te, tb, tex) = if matches!(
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
                    if self.drag_hover {
                        (1.0, 340.0 * s * ws, 52.0 * s, 12.0 * s, 20.0 * s * cr, 0.0)
                    } else if has_prayer_banner {
                        (1.0, 348.0 * s * ws, 44.0 * s, 11.0 * s, 18.0 * s * cr, 0.0)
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
                            Some(HudKind::DailyGlance) => 428.0,
                            Some(HudKind::Dictation) => 340.0,
                            Some(HudKind::PhoneTransfer) => 418.0,
                            Some(HudKind::PhoneContinuity) => {
                                if self.phone_notif_reply_open {
                                    424.0
                                } else {
                                    412.0
                                }
                            }
                            _ => 296.0,
                        };
                        let hud_h = match self.hud_kind {
                            Some(HudKind::PhoneContinuity) if self.phone_notif_reply_open => 94.0,
                            Some(HudKind::PhoneTransfer) => 50.0,
                            Some(HudKind::DeviceEvent) => 48.0,
                            Some(HudKind::PhoneContinuity) => 54.0,
                            Some(HudKind::TrackChange) => 46.0,
                            _ => 42.0,
                        };
                        (1.0, hud_w * s * ws, hud_h * s, 11.0 * s, 18.0 * s * cr, 0.0)
                    } else if floating_lyrics {
                        (
                            1.0,
                            (self.float_lyric_target_w * s * ws).clamp(240.0 * s, 560.0 * s),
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
                        };
                        if self.hovered || self.mouse_inside_notch {
                            (1.0, (base_w + 16.0) * s * ws, 38.0 * s, 11.0 * s, 17.0 * s * cr, 0.0)
                        } else {
                            (1.0, base_w * s * ws, 34.0 * s, 10.0 * s, 16.0 * s * cr, 0.0)
                        }
                    }
                }
            }
        };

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
        let (omega, raw_zeta) = match self.config.motion_preset {
            MotionPreset::ReducedMotion => (28.0, 1.0),
            MotionPreset::Snappy => if opening_or_expanding { (20.0, 0.70) } else { (22.0, 0.88) },
            MotionPreset::Silky => if opening_or_expanding { (15.5, 0.68) } else { (17.5, 0.85) },
            MotionPreset::FluidIos => if opening_or_expanding { (17.5, 0.68) } else { (19.5, 0.86) },
        };
        let zeta = if self.config.motion_preset == MotionPreset::ReducedMotion {
            1.0
        } else {
            (raw_zeta * damp).clamp(0.54, 1.05)
        };
        let eff_omega = omega * spd.sqrt();
        let drop_zeta: f32 = if opening_or_expanding && self.config.motion_preset != MotionPreset::ReducedMotion {
            (zeta - 0.04_f32).clamp(0.54, 1.05)
        } else {
            (0.90 * damp).clamp(0.68, 1.05)
        };
        self.pill_w.tune_freq_damping(eff_omega, drop_zeta);
        self.pill_h.tune_freq_damping(eff_omega * 1.06, drop_zeta);
        self.expand_t.tune_freq_damping(eff_omega, zeta);
        self.visibility_t.tune_freq_damping(
            if opening_or_expanding { eff_omega * 1.10 } else { eff_omega * 1.18 },
            if opening_or_expanding { drop_zeta } else { 0.88 },
        );
        self.ear_r.tune_freq_damping(eff_omega, zeta);
        self.bottom_r.tune_freq_damping(eff_omega, zeta);
        self.dock_t.tune_freq_damping(12.0 * dock_spd * spd.sqrt(), (0.80 * damp).clamp(0.55, 1.02));
        self.edge_bulge_x.tune_freq_damping(22.0 * spd.sqrt(), 0.55);
        self.edge_bulge_y.tune_freq_damping(22.0 * spd.sqrt(), 0.55);
        self.edge_ripple_amp.tune_freq_damping(12.0 * spd.sqrt(), 0.48);
        self.vol_popover_t.tune_freq_damping(18.0 * spd.sqrt(), 0.74);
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
    }

    pub fn should_animate(&self) -> bool {
        if self.fullscreen_hidden {
            return false;
        }
        let springs_moving = !self.pill_w.is_settled()
            || !self.pill_h.is_settled()
            || !self.expand_t.is_settled()
            || !self.visibility_t.is_settled()
            || !self.page_pos.is_settled()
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
            || !self.side_rec.is_settled()
            || !self.side_focus.is_settled()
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
            || self.has_active_odometer()
            || self.live_state.active;

        // When completely hidden & settled, stop the render loop so idle CPU drops to ~0%.
        if self.lifecycle == NotchLifecycle::Hidden && !springs_moving && !self.dirty {
            return false;
        }

        let now = get_tick_ms();
        let visible_now = self.visibility_t.value > 0.02;
        let reduced = self.config.motion_preset == MotionPreset::ReducedMotion;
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

        self.dirty
            || springs_moving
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
    }

    /// True when any high-frequency spring physics, edge pull, drag, or active UI stream needs 125Hz frames.
    /// Steady background animations (Music waveform, Mascot idle gaze) drop gracefully to 30Hz (~33ms)
    /// to keep open-notch CPU near zero.
    pub fn needs_high_freq_frame(&self) -> bool {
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

    pub fn step_frame(&mut self) -> bool {
        let now = get_tick_ms();
        let dt_ms = now.saturating_sub(self.last_tick_ms).min(50);
        let dt = (dt_ms as f32) / 1000.0;
        self.last_tick_ms = now;

        if self.hud_kind.is_some() && now >= self.hud_until_tick {
            self.hud_kind = None;
            self.recompute_targets();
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

        // Gate WASAPI Loopback capture strictly to active playback while visible
        let want_loopback = (self.config.visualizer_enabled
            || self.config.album_liquid_bg_enabled
            || self.config.beat_reactive_glow_enabled)
            && !self.fullscreen_hidden
            && self.lifecycle != NotchLifecycle::Hidden
            && self.lifecycle != NotchLifecycle::EyesPeek
            && self.media.has_session
            && self.media.is_playing;
        self.audio_visualizer.set_active(want_loopback);

        // Clipboard QR Code Modal spring
        self.clipboard_qr_t.set_target(
            if self.clipboard_qr_text.is_some() && self.lifecycle == NotchLifecycle::Expanded {
                1.0
            } else {
                0.0
            },
        );
        if self.clipboard_qr_t.step(dt) {
            self.dirty = true;
        }
        if self.clipboard_qr_text.is_some()
            && self.clipboard_qr_t.value <= 0.01
            && self.clipboard_qr_t.target == 0.0
        {
            self.clipboard_qr_text = None;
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
        moved |= self.toast_pill_t.step(dt);
        moved |= self.completion_pulse_t.step(dt);
        self.play_pause_t.set_target(if self.media.is_playing { 1.0 } else { 0.0 });
        moved |= self.play_pause_t.step(dt);
        moved |= self.media_prev_kick.step(dt);
        moved |= self.media_next_kick.step(dt);
        self.update_side_island_targets();
        moved |= self.side_rec.step(dt);
        moved |= self.side_focus.step(dt);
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
            self.audio_output_devices = enumerate_audio_outputs();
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
                        let opts = RecordJobOptions::from_config(rx, ry, rw, rh, &self.config.recorder);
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

            let midnight_drowsy = self.mascot_context_override == MascotContextOverride::LateNightSleepy;
            let want_sleep = idle_sleep_now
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
        self.control_anims.retain(|&id, anim| {
            let th = if hov_id == Some(id) { 1.0 } else { 0.0 };
            let is_pressed = prs_id == Some(id);
            let tp = if is_pressed { 1.0 } else { 0.0 };
            if is_pressed {
                anim.bounce.set_target(0.95);
            } else if anim.bounce.target < 0.98 {
                anim.bounce.set_target(1.0);
                anim.bounce.impulse(0.65);
            }
            let (nh, mh) = exp_lerp(anim.hover, th, 14.5, dt);
            let (np, mp) = exp_lerp(anim.press, tp, 17.5, dt);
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

        if (self.config.visualizer_enabled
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

        let need_draw = self.dirty || moved;
        self.dirty = false;
        need_draw
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClosedNotchWheelOutcome {
    None,
    AdjustVolume { delta_ratio: f32 },
    AdjustBrightness { delta_pct: i32 },
    MediaNext,
    MediaPrev,
    SwitchTabNext,
    SwitchTabPrev,
}

/// Pure dispatcher for mouse-wheel events over the closed Notch / Side-Island bounds.
pub fn resolve_closed_notch_scroll(
    action: crate::config::ClosedNotchScrollAction,
    wheel_delta: f32,
    inside_base_notch: bool,
) -> ClosedNotchWheelOutcome {
    use crate::config::ClosedNotchScrollAction;
    if !inside_base_notch || !wheel_delta.is_finite() || wheel_delta.abs() < 0.01 {
        return ClosedNotchWheelOutcome::None;
    }
    match action {
        ClosedNotchScrollAction::Disabled => ClosedNotchWheelOutcome::None,
        ClosedNotchScrollAction::Volume => ClosedNotchWheelOutcome::AdjustVolume {
            delta_ratio: wheel_delta * 0.04,
        },
        ClosedNotchScrollAction::Brightness => ClosedNotchWheelOutcome::AdjustBrightness {
            delta_pct: (wheel_delta * 5.0).round() as i32,
        },
        ClosedNotchScrollAction::MediaTrack => {
            if wheel_delta > 0.0 {
                ClosedNotchWheelOutcome::MediaNext
            } else {
                ClosedNotchWheelOutcome::MediaPrev
            }
        }
        ClosedNotchScrollAction::SwitchTab => {
            if wheel_delta > 0.0 {
                ClosedNotchWheelOutcome::SwitchTabPrev
            } else {
                ClosedNotchWheelOutcome::SwitchTabNext
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelZone {
    Ignore,
    ScrollLightbox,
    ScrollNotifInbox,
    ScrollAppMixer,
    ScrollModelMenu,
    ScrollAiChat,
    ScrollShelfList,
    ScrollFocusMixer,
    ScrollLyrics,
    SwitchTab,
}

#[inline]
fn point_in_opt_rect(r: Option<(f32, f32, f32, f32)>, lx: f32, ly: f32) -> bool {
    if let Some((l, t, right, b)) = r {
        lx >= l && lx <= right && ly >= t && ly <= b
    } else {
        false
    }
}

impl AppState {
    pub fn classify_wheel_zone(&self, lx: f32, ly: f32, shift_down: bool) -> WheelZone {
        if self.lightbox_target.is_some() {
            if !self.text_preview.is_empty() {
                return WheelZone::ScrollLightbox;
            }
            return WheelZone::Ignore;
        }
        if self.notif_inbox_open {
            if point_in_opt_rect(self.notif_inbox_bounds_dip, lx, ly) {
                return WheelZone::ScrollNotifInbox;
            }
            return WheelZone::Ignore;
        }
        if self.app_volume_drawer_open
            && self.active_page == CarouselPage::Music
            && point_in_opt_rect(self.app_mixer_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollAppMixer;
        }
        if self.active_page == CarouselPage::Focus
            && point_in_opt_rect(self.focus_mixer_bounds_dip, lx, ly)
            && self.focus_mixer_max_scroll_x > 1.0
        {
            return WheelZone::ScrollFocusMixer;
        }
        if self.ai_show_model_menu && point_in_opt_rect(self.ai_model_menu_bounds_dip, lx, ly) {
            return WheelZone::ScrollModelMenu;
        }
        if self.active_page == CarouselPage::Ai
            && !shift_down
            && point_in_opt_rect(self.ai_scroll_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollAiChat;
        }
        if self.active_page == CarouselPage::Shelf
            && !shift_down
            && point_in_opt_rect(self.shelf_scroll_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollShelfList;
        }
        let (pl, _pt, pw, ph) = self.last_pill_bounds;
        if self.active_page == CarouselPage::Music
            && self.config.lyrics_mode
            && !shift_down
            && self.lyrics_max_scroll > 1.0
            && lx >= (pl + pw * 0.44)
            && lx <= (pl + pw - 32.0)
            && ly >= 38.0
            && ly <= (ph - 26.0)
        {
            return WheelZone::ScrollLyrics;
        }
        WheelZone::SwitchTab
    }

    pub fn handle_dropped_files_at(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        paths: Vec<PathBuf>,
        client_dip: Option<(f32, f32)>,
    ) {
        let on_phone_target = self.drag_over_phone_drop
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Shelf
                && self.shelf_mode == ShelfMode::Files
                && client_dip.is_some_and(|(dx, dy)| {
                    self.shelf_phone_drop_bounds_dip
                        .is_some_and(|(l, t, r, b)| dx >= l && dx <= r && dy >= t && dy <= b)
                }));
        self.drag_hover = false;
        self.drag_over_phone_drop = false;
        logger::event(&format!(
            "Dropped {} file(s) (phone_target={}): {:?}",
            paths.len(),
            on_phone_target,
            paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>()
        ));
        self.mascot_transfer_joy_until_ms = get_tick_ms() + 2_600;
        if on_phone_target {
            self.shelf.add_paths(paths.clone());
            self.send_files_to_paired_phone(hwnd, paths);
            self.recompute_targets();
            self.dirty = true;
            return;
        }
        if self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Ai {
            let mut ok_count = 0usize;
            let mut single_desc = None;
            let mut last_err = None;
            for p in &paths {
                let nid = self.next_attach_id();
                match load_universal_file(nid, p) {
                    Ok(att) => {
                        single_desc = Some(format!("Attached {} ({})", att.label, att.formatted_size()));
                        self.attach_universal(att);
                        ok_count += 1;
                    }
                    Err(e) => {
                        last_err = Some(e);
                    }
                }
            }
            if ok_count == 1 {
                if let Some(msg) = single_desc {
                    self.set_status(msg);
                }
            } else if ok_count > 1 {
                self.set_status(format!("Attached {ok_count} files to Gemini"));
            } else if let Some(err) = last_err {
                self.set_status(err);
            }
            self.recompute_targets();
            self.dirty = true;
            return;
        }
        let added = self.shelf.add_paths(paths);
        self.shelf_mode = ShelfMode::Files;
        self.seg_shelf_t.snap(0.0);
        self.shelf_drop_bounce_t.snap(0.72);
        self.shelf_drop_bounce_t.set_target(1.0);
        self.expand_page(CarouselPage::Shelf);
        if added > 0 {
            self.set_status(format!("Added {added} item(s) to Shelf (paths only)"));
        } else {
            self.set_status("Item(s) already in Shelf");
        }
    }
}
