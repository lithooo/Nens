/// Smooth damped spring and exponential easing utilities for frame-rate-independent animations.

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    pub fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness,
            damping,
        }
    }

    /// Construct a spring parameterized by natural angular frequency `omega` (rad/s)
    /// and damping ratio `zeta` (`< 1.0` underdamped bouncy, `~1.0` critical).
    #[inline]
    pub fn from_freq_damping(initial: f32, omega: f32, zeta: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness: omega * omega,
            damping: 2.0 * zeta * omega,
        }
    }

    /// Retune frequency and damping mid-flight while preserving position & velocity momentum.
    #[inline]
    pub fn tune_freq_damping(&mut self, omega: f32, zeta: f32) {
        self.stiffness = omega * omega;
        self.damping = 2.0 * zeta * omega;
    }

    #[inline]
    pub fn impulse(&mut self, dv: f32) {
        self.velocity += dv;
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Advances the spring using semi-implicit Euler integration with sub-stepping for stability.
    /// Returns `true` if the spring is still actively moving.
    pub fn step(&mut self, dt_secs: f32) -> bool {
        let dt = dt_secs.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return !self.is_settled();
        }

        // Sub-step to prevent overshoot/divergence at high stiffness or dropped frames (incl. 30Hz Light mode).
        let sub_steps = if dt > 0.025 {
            4
        } else if dt > 0.012 {
            3
        } else {
            2
        };
        let sub_dt = dt / sub_steps as f32;
        for _ in 0..sub_steps {
            let force = -self.stiffness * (self.value - self.target);
            let drag = -self.damping * self.velocity;
            self.velocity += (force + drag) * sub_dt;
            self.value += self.velocity * sub_dt;
        }

        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 0.0015 && self.velocity.abs() < 0.01
    }
}

#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

#[inline]
pub fn smooth_step_01(edge0: f32, edge1: f32, x: f32) -> f32 {
    let span = (edge1 - edge0).max(1e-5);
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

/// Computes cohesive `(outgoing_alpha, incoming_alpha)` for direct two-page / sub-tab
/// crossfades so there are zero blank/zero-alpha dead frames mid-transition.
#[inline]
pub fn crossfade_pair(t: f32) -> (f32, f32) {
    let tc = t.clamp(0.0, 1.0);
    let out_a = (1.0 - smooth_step_01(0.06, 0.88, tc)).clamp(0.0, 1.0);
    let in_a = smooth_step_01(0.04, 0.90, tc).clamp(0.0, 1.0);
    (out_a, in_a)
}

/// Scales `spring_speed_scale` (`0.5..=2.0`) gracefully for tab switches and popovers
/// so low morph speeds (e.g. `0.5`) never make tab switches or popovers feel sluggish.
#[inline]
pub fn crisp_ui_speed_scale(spring_speed_scale: f32) -> f32 {
    let s = spring_speed_scale.clamp(0.5, 2.0);
    if s < 1.0 {
        lerp(0.86, 1.0, (s - 0.5) / 0.5)
    } else {
        lerp(1.0, 1.45, (s - 1.0) / 1.0)
    }
}

/// Unified motion physics profile derived from `MotionPreset`, speed multiplier, damping scale,
/// bouncy toggle, and power mode so each preset feels genuinely distinct.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionPhysicsParams {
    pub stiffness_mul: f32,
    pub damping_ratio: f32,
    pub page_omega: f32,
    pub popover_omega: f32,
    pub snap_instant: bool,
}

#[inline]
pub fn resolve_motion_physics(
    preset_id: u8,
    spring_speed_scale: f32,
    spring_damping_scale: f32,
    bouncy: bool,
    is_light: bool,
    is_ultra: bool,
) -> MotionPhysicsParams {
    if is_ultra || preset_id == 3 {
        return MotionPhysicsParams {
            stiffness_mul: 16.0,
            damping_ratio: 1.30,
            page_omega: 120.0,
            popover_omega: 120.0,
            snap_instant: true,
        };
    }
    let speed = spring_speed_scale.clamp(0.5, 2.0);
    let damp = spring_damping_scale.clamp(0.75, 1.35);
    let crisp = crisp_ui_speed_scale(speed);
    let (base_stiff, base_zeta, base_page_w, base_pop_w) = match preset_id {
        1 => (2.45, if bouncy { 0.94 } else { 1.05 }, 56.0, 34.0), // Snappy
        2 => (0.42, 1.06, 26.0, 15.5),                            // Silky
        _ => (1.00, if bouncy { 0.70 } else { 0.95 }, 38.0, 23.0), // FluidIos
    };
    let mut damping_ratio = (base_zeta * damp).clamp(0.45, 1.50);
    if is_light {
        damping_ratio = damping_ratio.max(1.0);
    }
    MotionPhysicsParams {
        stiffness_mul: base_stiff * speed,
        damping_ratio,
        page_omega: base_page_w * crisp.sqrt(),
        popover_omega: base_pop_w * crisp.sqrt(),
        snap_instant: false,
    }
}

/// Returns critically damped `(omega, zeta)` for direct two-page transitions across
/// `Normal` (~200-240ms), `Light` (~150ms @ 30fps), and `UltraBatterySaver` (instant).
#[inline]
#[allow(dead_code)]
pub fn page_transition_curve(
    preset_id: u8,
    spring_speed_scale: f32,
    is_light: bool,
    is_ultra: bool,
) -> (f32, f32) {
    if is_ultra {
        return (120.0, 1.0);
    }
    if is_light {
        return (46.0, 1.0);
    }
    let crisp = crisp_ui_speed_scale(spring_speed_scale);
    let base_omega = match preset_id {
        1 => 56.0, // Snappy (~145ms settle)
        2 => 26.0, // Silky (~310ms calm glide)
        3 => 120.0, // ReducedMotion (instant)
        _ => 38.0, // FluidIos (~220ms settle)
    };
    (base_omega * crisp.sqrt(), 1.0)
}

/// Returns unified `(omega, zeta)` for popovers, drawers, context menus, and lightbox overlays.
#[inline]
pub fn popover_curve(
    preset_id: u8,
    spring_speed_scale: f32,
    is_light: bool,
    is_ultra: bool,
    bouncy: bool,
) -> (f32, f32) {
    if is_ultra {
        return (120.0, 1.0);
    }
    if is_light {
        return (32.0, 1.0);
    }
    let crisp = crisp_ui_speed_scale(spring_speed_scale);
    let (base_omega, base_zeta): (f32, f32) = match preset_id {
        1 => (34.0, 0.92), // Snappy
        2 => (15.5, 1.02), // Silky
        3 => (120.0, 1.0), // ReducedMotion
        _ => (23.0, 0.74), // FluidIos
    };
    let zeta = if bouncy { base_zeta } else { base_zeta.max(1.0) };
    (base_omega * crisp.sqrt(), zeta)
}

#[inline]
pub fn exp_lerp(current: f32, target: f32, speed: f32, dt: f32) -> (f32, bool) {
    let diff = target - current;
    if diff.abs() < 0.001 {
        return (target, false);
    }
    let alpha = 1.0 - (-speed * dt.clamp(0.0, 0.05)).exp();
    (current + diff * alpha, true)
}

/// Unified symmetric open/close spring animation state for floating/secondary windows.
/// Interruptible mid-flight while preserving position and velocity momentum.
#[derive(Debug, Clone, Copy)]
pub struct SymmetricWindowAnim {
    pub open_t: Spring,
    pub closing: bool,
}

impl SymmetricWindowAnim {
    pub fn new_opening() -> Self {
        let mut open_t = Spring::from_freq_damping(0.0, 24.0, 0.82);
        open_t.set_target(1.0);
        Self {
            open_t,
            closing: false,
        }
    }

    /// Starts or reverses into an opening spring, preserving current value & velocity.
    pub fn begin_open(&mut self) {
        self.closing = false;
        self.open_t.tune_freq_damping(24.0, 0.82);
        self.open_t.set_target(1.0);
    }

    /// Starts or reverses into a clean symmetric closing spring (zero bounce).
    pub fn begin_close(&mut self) {
        self.closing = true;
        self.open_t.tune_freq_damping(28.0, 0.92);
        self.open_t.set_target(0.0);
    }

    /// Advances the spring and returns `(still_animating, finished_closing)`.
    pub fn step(&mut self, dt_secs: f32) -> (bool, bool) {
        let active = self.open_t.step(dt_secs);
        let finished_closing = self.closing && self.open_t.value <= 0.018;
        if finished_closing {
            self.open_t.snap(0.0);
        }
        (active && !finished_closing, finished_closing)
    }

    #[inline]
    pub fn scale(&self, min_scale: f32) -> f32 {
        lerp(min_scale, 1.0, self.open_t.value.clamp(0.0, 1.04))
    }

    #[inline]
    pub fn alpha(&self) -> f32 {
        self.open_t.value.clamp(0.0, 1.0)
    }

    #[inline]
    pub fn y_offset(&self, max_px: f32) -> f32 {
        (1.0 - self.open_t.value.clamp(0.0, 1.0)) * max_px
    }

    #[inline]
    pub fn is_settled_open(&self) -> bool {
        !self.closing && self.open_t.is_settled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_smoothly_to_target() {
        let mut s = Spring::new(0.0, 320.0, 28.0);
        s.set_target(100.0);
        let mut active = true;
        for _ in 0..240 {
            active = s.step(1.0 / 60.0);
            if !active {
                break;
            }
        }
        assert!(!active, "spring should settle within 4 seconds");
        assert!((s.value - 100.0).abs() < 0.01);
        assert!(s.velocity.abs() < 0.01);
    }

    #[test]
    fn spring_handles_large_dt_clamp_safely() {
        let mut s = Spring::new(10.0, 420.0, 30.0);
        s.set_target(250.0);
        for _ in 0..20 {
            s.step(5.0);
        }
        assert!(s.value.is_finite());
    }
}
