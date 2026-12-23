use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainNotchOwner {
    Media,
    Focus,
    Recording,
    Idle,
}

#[derive(Debug, Clone)]
pub struct SideIslandState {
    pub vis_t: Spring,
    pub expand_t: Spring,
    pub slot_y: Spring,
    pub hovered: bool,
    pub edge_bulge_x: Spring,
    pub edge_bulge_y: Spring,
    pub edge_anchor: (f32, f32),
    pub base_bounds_dip: Option<(f32, f32, f32, f32)>,
}

impl SideIslandState {
    pub fn new(initial_slot_y: f32) -> Self {
        Self {
            vis_t: Spring::from_freq_damping(0.0, 20.0, 0.72),
            expand_t: Spring::from_freq_damping(0.0, 22.0, 0.78),
            slot_y: Spring::from_freq_damping(initial_slot_y, 18.0, 0.78),
            hovered: false,
            edge_bulge_x: Spring::from_freq_damping(0.0, 22.0, 0.55),
            edge_bulge_y: Spring::from_freq_damping(0.0, 22.0, 0.55),
            edge_anchor: (CANVAS_LOGICAL_W * 0.5 + 160.0, initial_slot_y + 16.0),
            base_bounds_dip: None,
        }
    }

    pub fn is_settled(&self) -> bool {
        self.vis_t.is_settled()
            && self.expand_t.is_settled()
            && self.slot_y.is_settled()
            && self.edge_bulge_x.is_settled()
            && self.edge_bulge_y.is_settled()
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut m = self.vis_t.step(dt);
        m |= self.expand_t.step(dt);
        m |= self.slot_y.step(dt);
        m |= self.edge_bulge_x.step(dt);
        m |= self.edge_bulge_y.step(dt);
        m
    }
}

impl AppState {
    /// Authoritative priority resolver for which activity owns the main central closed Notch:
    /// `Media > Focus > Recording > Idle`.
    pub fn main_notch_owner(&self) -> MainNotchOwner {
        if self.media.has_session && self.media.is_playing {
            MainNotchOwner::Media
        } else if self.left_island_timer_snapshot().is_some() {
            MainNotchOwner::Focus
        } else if self.rec_state.active || self.rec_countdown_until_ms.is_some() {
            MainNotchOwner::Recording
        } else {
            MainNotchOwner::Idle
        }
    }

    pub fn side_rec_active(&self) -> bool {
        (self.rec_state.active || self.rec_countdown_until_ms.is_some())
            && !self.fullscreen_hidden
            && !matches!(self.lifecycle, NotchLifecycle::Hidden | NotchLifecycle::EyesPeek)
            && !matches!(self.monitor_switch_phase, MonitorSwitchPhase::PullingUp { .. })
            && !(self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Record)
            && !(self.lifecycle == NotchLifecycle::Collapsed
                && self.main_notch_owner() == MainNotchOwner::Recording)
    }

    /// Returns active or paused timer snapshot for the left Side Dynamic Island:
    /// `(mode, formatted_time, is_running, is_break_phase)`.
    pub fn left_island_timer_snapshot(&self) -> Option<(FocusTimerMode, String, bool, bool)> {
        let fmt_mm_ss = |secs_f: f32| -> String {
            let s = secs_f.ceil().max(0.0) as u32;
            format!("{:02}:{:02}", s / 60, s % 60)
        };
        let fmt_sw = |secs_f: f32| -> String {
            let tenths = (secs_f * 10.0).floor().max(0.0) as u32;
            let s = tenths / 10;
            format!("{:02}:{:02}.{}", s / 60, s % 60, tenths % 10)
        };
        if self.focus_timer_running {
            return Some((FocusTimerMode::Pomodoro, fmt_mm_ss(self.focus_timer_rem_secs), true, self.focus_is_break));
        }
        if self.quick_timer_running {
            return Some((FocusTimerMode::Timer, fmt_mm_ss(self.quick_timer_rem_secs), true, false));
        }
        if self.stopwatch_running {
            return Some((FocusTimerMode::Stopwatch, fmt_sw(self.stopwatch_elapsed_secs), true, false));
        }
        if self.focus_side_paused {
            return Some((FocusTimerMode::Pomodoro, fmt_mm_ss(self.focus_timer_rem_secs), false, self.focus_is_break));
        }
        if self.quick_timer_side_paused {
            return Some((FocusTimerMode::Timer, fmt_mm_ss(self.quick_timer_rem_secs), false, false));
        }
        if self.stopwatch_side_paused {
            return Some((FocusTimerMode::Stopwatch, fmt_sw(self.stopwatch_elapsed_secs), false, false));
        }
        None
    }

    /// Returns `[0.0, 1.0]` normalized completion fraction for the active Focus/Timer/Stopwatch session.
    #[must_use]
    pub fn left_island_progress_frac(&self) -> f32 {
        if self.focus_timer_running || self.focus_side_paused {
            let total = (self.focus_timer_total_secs.max(1)) as f32;
            (1.0 - self.focus_timer_rem_secs / total).clamp(0.0, 1.0)
        } else if self.quick_timer_running || self.quick_timer_side_paused {
            let total = (self.quick_timer_total_secs.max(1)) as f32;
            (1.0 - self.quick_timer_rem_secs / total).clamp(0.0, 1.0)
        } else if self.stopwatch_running || self.stopwatch_side_paused {
            ((self.stopwatch_elapsed_secs % 60.0) / 60.0).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn side_focus_active(&self) -> bool {
        self.left_island_timer_snapshot().is_some()
            && !self.fullscreen_hidden
            && !matches!(self.lifecycle, NotchLifecycle::Hidden | NotchLifecycle::EyesPeek)
            && !matches!(self.monitor_switch_phase, MonitorSwitchPhase::PullingUp { .. })
            && !(self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Focus)
            && !(self.lifecycle == NotchLifecycle::Collapsed
                && self.main_notch_owner() == MainNotchOwner::Focus)
    }

    pub fn side_split_active(&self) -> bool {
        !self.fullscreen_hidden
            && !matches!(self.lifecycle, NotchLifecycle::Hidden | NotchLifecycle::EyesPeek)
            && self.expand_t.value < 0.20
            && self.split_gap_t.value > 0.015
            && self.live_activities(get_tick_ms()).len() >= 2
    }

    pub fn any_island_hovered(&self) -> bool {
        self.mouse_inside_notch
            || self.side_rec.hovered
            || self.side_focus.hovered
            || self.side_split.hovered
    }

    /// Returns `true` if cursor logical DIP `(lx, ly)` lies inside the main Notch bounds OR any
    /// currently visible detached side island / split pill / sub-notch toast.
    pub fn is_cursor_inside_any_island(&self, lx: f32, ly: f32, pad: f32) -> bool {
        if self.fullscreen_hidden {
            return false;
        }
        let (bx, _by, bw, bh) = self.last_pill_bounds;
        let top_dip = self.notch_top_y_dip / self.effective_scale().max(0.5);
        if bw > 4.0
            && lx >= bx - pad
            && lx <= bx + bw + pad
            && ly >= top_dip - 2.0
            && ly <= top_dip + bh + pad
        {
            return true;
        }
        if self.lifecycle != NotchLifecycle::EyesPeek {
            let sc = self.effective_scale().max(0.5);
            for (active_vis, bounds) in [
                (self.side_rec.vis_t.value, self.side_rec.base_bounds_dip),
                (self.side_focus.vis_t.value, self.side_focus.base_bounds_dip),
                (self.split_gap_t.value, self.side_split.base_bounds_dip),
            ] {
                if active_vis > 0.05 {
                    if let Some((l, t, r, b)) = bounds {
                        let dl = l / sc;
                        let dt = t / sc;
                        let dr = r / sc;
                        let db = b / sc;
                        if lx >= dl - pad && lx <= dr + pad && ly >= dt - 2.0 && ly <= db + pad {
                            return true;
                        }
                    }
                }
            }
            if self.widget_tray_t.value > 0.05 {
                if let Some((tl, tt, tr, tb)) = self.widget_tray_bounds_dip {
                    let dl = tl / sc;
                    let dt = tt / sc;
                    let dr = tr / sc;
                    let db = tb / sc;
                    if lx >= dl - pad && lx <= dr + pad && ly >= dt - 2.0 && ly <= db + pad {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn update_side_island_targets(&mut self) {
        let base_y = self.notch_top_y_dip;
        let rec_on = self.side_rec_active();
        let foc_on = self.side_focus_active();
        let split_on = self.side_split_active();
        self.side_rec.vis_t.set_target(if rec_on { 1.0 } else { 0.0 });
        if !rec_on {
            self.side_rec.hovered = false;
            self.side_rec.expand_t.set_target(0.0);
            self.side_rec.edge_bulge_x.set_target(0.0);
            self.side_rec.edge_bulge_y.set_target(0.0);
        }
        self.side_rec.slot_y.set_target(base_y);

        self.side_focus.vis_t.set_target(if foc_on { 1.0 } else { 0.0 });
        if !foc_on {
            self.side_focus.hovered = false;
            self.side_focus.expand_t.set_target(0.0);
            self.side_focus.edge_bulge_x.set_target(0.0);
            self.side_focus.edge_bulge_y.set_target(0.0);
        }
        self.side_focus.slot_y.set_target(base_y);

        self.side_split.vis_t.set_target(if split_on { 1.0 } else { 0.0 });
        if !split_on {
            self.side_split.hovered = false;
            self.side_split.expand_t.set_target(0.0);
            self.side_split.edge_bulge_x.set_target(0.0);
            self.side_split.edge_bulge_y.set_target(0.0);
        }
        self.side_split.slot_y.set_target(base_y);
    }

    pub fn update_side_islands_cursor(&mut self, cursor_x: f32, cursor_y: f32) {
        let strength = self.config.magnetic_edge_pull_strength.clamp(0.0, 2.50);
        let elastic_enabled = self.config.bouncy_animations_enabled
            && self.config.motion_preset != MotionPreset::ReducedMotion
            && strength > 0.01;
        fn update_one(isl: &mut SideIslandState, cx: f32, cy: f32, strength: f32, elastic_enabled: bool, min_vis: f32) {
            if isl.vis_t.target < 0.5 && isl.vis_t.value < min_vis {
                isl.hovered = false;
                isl.expand_t.set_target(0.0);
                isl.edge_bulge_x.set_target(0.0);
                isl.edge_bulge_y.set_target(0.0);
                return;
            }
            let Some((l, t, r, b)) = isl.base_bounds_dip else {
                isl.hovered = false;
                isl.expand_t.set_target(0.0);
                isl.edge_bulge_x.set_target(0.0);
                isl.edge_bulge_y.set_target(0.0);
                return;
            };
            let inside = cx >= l && cx <= r && cy >= t && cy <= b;
            isl.hovered = inside;
            isl.expand_t.set_target(if inside { 1.0 } else { 0.0 });
            if !elastic_enabled {
                isl.edge_bulge_x.set_target(0.0);
                isl.edge_bulge_y.set_target(0.0);
                return;
            }
            let approach_r = 28.0;
            let max_pull = (6.0 * strength).clamp(0.0, 14.0);
            if inside {
                let dl = cx - l;
                let dr = r - cx;
                let dt = cy - t;
                let db = b - cy;
                let min_d = dl.min(dr).min(dt).min(db);
                if min_d < 11.0 {
                    let tension = ((1.0 - min_d / 11.0) * 3.8 * strength).clamp(0.0, max_pull);
                    let (ux, uy, anchor) = if dl <= dr && dl <= dt && dl <= db {
                        (-1.0, 0.0, (l, cy.clamp(t + 4.0, b - 4.0)))
                    } else if dr <= dl && dr <= dt && dr <= db {
                        (1.0, 0.0, (r, cy.clamp(t + 4.0, b - 4.0)))
                    } else if dt <= db {
                        (0.0, -1.0, (cx.clamp(l + 6.0, r - 6.0), t))
                    } else {
                        (0.0, 1.0, (cx.clamp(l + 6.0, r - 6.0), b))
                    };
                    isl.edge_anchor = anchor;
                    isl.edge_bulge_x.set_target(ux * tension);
                    isl.edge_bulge_y.set_target(uy * tension);
                } else {
                    isl.edge_bulge_x.set_target(0.0);
                    isl.edge_bulge_y.set_target(0.0);
                }
            } else {
                let ax = cx.clamp(l, r);
                let ay = cy.clamp(t, b);
                let dx = cx - ax;
                let dy = cy - ay;
                let dist = dx.hypot(dy);
                if dist > 0.5 && dist < approach_r {
                    let prox = (1.0 - dist / approach_r).powi(2);
                    let mag = ((dist * 0.4).min(max_pull) * prox).clamp(0.0, max_pull);
                    isl.edge_anchor = (ax, ay);
                    isl.edge_bulge_x.set_target((dx / dist) * mag);
                    isl.edge_bulge_y.set_target((dy / dist) * mag);
                } else {
                    isl.edge_bulge_x.set_target(0.0);
                    isl.edge_bulge_y.set_target(0.0);
                }
            }
        }
        update_one(&mut self.side_rec, cursor_x, cursor_y, strength, elastic_enabled, 0.05);
        update_one(&mut self.side_focus, cursor_x, cursor_y, strength, elastic_enabled, 0.05);
        update_one(&mut self.side_split, cursor_x, cursor_y, strength, elastic_enabled, 0.02);
    }

}
