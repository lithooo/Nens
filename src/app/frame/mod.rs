use super::*;

mod input_routing;
mod lifecycle;
mod step;
pub use input_routing::*;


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
        if !self.config.bouncy_animations_enabled
            || self.config.motion_preset == MotionPreset::ReducedMotion
        {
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
            || !self.config.bouncy_animations_enabled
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
            && self.config.bouncy_animations_enabled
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
        if self.config.motion_preset != MotionPreset::ReducedMotion
            && !self.is_ultra_battery_saver()
            && !self.is_light_power_mode()
        {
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

}
