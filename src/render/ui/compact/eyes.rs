use super::*;

pub(in crate::render::ui) unsafe fn draw_mascot_eyes(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &AppState,
    cx: f32,
    cy: f32,
    fade: f32,
    eye_scale: f32,
) {
    let now = get_tick_ms();
    let ctx_on = app.config.mascot_context_aware_enabled;
    let idle_sleep = ctx_on && (app.mascot_idle_sleeping || now < app.mascot_demo_sleep_until_ms);
    let ex_cx = cx;
    let ex_cy = cy;

    if idle_sleep {
        // Serene closed sleeping eye arcs (`◡ ◡`) + subtle Zzz mark
        let [tr, tg, tb] = app.config.mascot_eye_tint;
        let spacing = 14.0 * eye_scale;
        let arc_w = 8.4 * eye_scale;
        let sleep_col = rgba(tr, tg, tb, 0.88 * fade);
        for side in [-1.0_f32, 1.0_f32] {
            let ex = ex_cx + side * (spacing * 0.5);
            if let (Ok(path), Ok(br)) = (
                gpu.d2d_factory.CreatePathGeometry(),
                dc.CreateSolidColorBrush(&sleep_col, None),
            ) {
                if let Ok(sink) = path.Open() {
                    let x0 = ex - arc_w * 0.5;
                    let x1 = ex + arc_w * 0.5;
                    let y0 = ex_cy + 1.0 * eye_scale;
                    let y_dip = ex_cy + 4.4 * eye_scale;
                    sink.BeginFigure(Vector2::new(x0, y0), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                        point1: Vector2::new(lerp(x0, x1, 0.30), y_dip),
                        point2: Vector2::new(lerp(x0, x1, 0.70), y_dip),
                        point3: Vector2::new(x1, y0),
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    dc.DrawGeometry(&path, &br, (2.0 * eye_scale).max(1.4), gpu.round_stroke.as_ref());
                }
            }
        }
        let z_drift = ((now % 2400) as f32 / 2400.0) * 2.2;
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            "z",
            rect(ex_cx + spacing * 0.82, ex_cy - 11.0 * eye_scale - z_drift, ex_cx + spacing * 1.4, ex_cy - 1.0 * eye_scale - z_drift),
            rgba(tr, tg, tb, (0.72 - z_drift * 0.12) * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        return;
    }

    let ctx_ov = if ctx_on {
        app.mascot_context_override
    } else {
        MascotContextOverride::None
    };
    let eff_tint = app.config.mascot_eye_tint;
    let (eff_expr, eff_squint) = match ctx_ov {
        MascotContextOverride::DragTrack => (MascotExpression::SurprisedWide, 0.0),
        MascotContextOverride::TransferJoy => (MascotExpression::SparkleStarry, 0.0),
        MascotContextOverride::LowBatteryAlert => (MascotExpression::SoftBlink, 0.0),
        MascotContextOverride::PomodoroFocused => (MascotExpression::SoftBlink, 0.34),
        MascotContextOverride::NotificationPeek => (MascotExpression::CuriousLook, 0.0),
        MascotContextOverride::LateNightSleepy => (MascotExpression::SleepyDoze, 0.0),
        MascotContextOverride::None => (
            app.mascot_eyes.active_expr,
            app.mascot_eyes.happy_squint_t.value,
        ),
    };

    let media_energy = if ctx_on && app.media.has_session && app.media.is_playing && !app.is_ultra_battery_saver() {
        (app.spectrum.iter().sum::<f32>() / 5.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let media_bounce_y = -(media_energy * (app.phase_radians.sin().abs() as f32) * 2.1 * eye_scale);
    let hover_curious_perk = if ctx_ov == MascotContextOverride::None
        && app.mouse_inside_notch
        && app.config.mascot_cursor_tracking
        && app.cursor_pos.0 >= 0.0
    {
        0.22
    } else {
        0.0
    };

    draw_mascot_eyes_expr(
        &gpu.d2d_factory,
        gpu.round_stroke.as_ref(),
        dc,
        ex_cx,
        ex_cy + media_bounce_y,
        fade,
        eye_scale * (1.0 + media_energy * 0.045),
        eff_tint,
        eff_expr,
        app.mascot_eyes.expr_phase,
        if ctx_ov == MascotContextOverride::PomodoroFocused {
            app.mascot_eyes.gaze_x.value * 0.25
        } else {
            app.mascot_eyes.gaze_x.value
        },
        if ctx_ov == MascotContextOverride::PomodoroFocused {
            0.05
        } else {
            app.mascot_eyes.gaze_y.value
        },
        app.mascot_eyes.blink_t,
        app.mascot_eyes.sleep_t.value,
        if ctx_ov == MascotContextOverride::None { app.mascot_eyes.wink_t } else { 0.0 },
        app.mascot_eyes.wink_right,
        eff_squint,
        app.mascot_eyes.wake_perk_t.value.max(hover_curious_perk),
    );

    // Subtle brow cues strictly matching user's Mascot Eye Glow Tint
    if matches!(ctx_ov, MascotContextOverride::PomodoroFocused | MascotContextOverride::LowBatteryAlert) {
        let spacing = 14.0 * eye_scale;
        let eye_w = 7.4 * eye_scale;
        let is_bat = ctx_ov == MascotContextOverride::LowBatteryAlert;
        let [tr, tg, tb] = eff_tint;
        let brow_col = rgba(tr, tg, tb, if is_bat { 0.84 } else { 0.88 } * fade);
        if let Ok(br) = dc.CreateSolidColorBrush(&brow_col, None) {
            for side in [-1.0_f32, 1.0_f32] {
                let ex = ex_cx + side * (spacing * 0.5);
                let inner_y = ex_cy - (if is_bat { 7.8 } else { 6.1 }) * eye_scale;
                let outer_y = ex_cy - (if is_bat { 5.8 } else { 8.0 }) * eye_scale;
                let inner_x = ex - side * (eye_w * 0.45);
                let outer_x = ex + side * (eye_w * 0.55);
                dc.DrawLine(
                    Vector2::new(inner_x, inner_y),
                    Vector2::new(outer_x, outer_y),
                    &br,
                    (1.7 * eye_scale).max(1.2),
                    gpu.round_stroke.as_ref(),
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_mascot_eyes_expr(
    d2d_factory: &ID2D1Factory1,
    round_stroke: Option<&ID2D1StrokeStyle>,
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    fade: f32,
    eye_scale: f32,
    tint: [u8; 3],
    expr: MascotExpression,
    phase: f32,
    gaze_x: f32,
    gaze_y: f32,
    blink_t: f32,
    sleep_t: f32,
    wink_t: f32,
    wink_right: bool,
    squint_t: f32,
    wake_perk_t: f32,
) {
    let sleep = sleep_t.clamp(0.0, 1.0);
    let blink = blink_t.clamp(0.0, 1.0);
    let perk = wake_perk_t.clamp(0.0, 1.0);
    let wink_val = wink_t.clamp(0.0, 1.0);
    let squint = squint_t.clamp(0.0, 1.0);
    let gx = gaze_x.clamp(-1.0, 1.0);
    let gy = gaze_y.clamp(-1.0, 1.0);

    let [tr, tg, tb] = tint;
    let base_w = 7.4 * eye_scale;
    let base_h = 11.8 * eye_scale;
    let spacing = 14.0 * eye_scale;
    let gaze_amp_x = 3.2 * eye_scale * (1.0 - sleep * 0.85);
    let gaze_amp_y = 2.0 * eye_scale * (1.0 - sleep * 0.85);
    let offset_x = gx * gaze_amp_x;
    let breath_scale = 1.0 + 0.025 * (phase * 1.4).sin();
    let bounce_dy = if expr == MascotExpression::BouncyJoy {
        -((phase * 3.8).sin().abs()) * 2.2 * eye_scale
    } else if expr == MascotExpression::HappyBounce {
        let s = (phase * 4.4).sin().abs();
        -(s * s) * 2.8 * eye_scale
    } else if expr == MascotExpression::ZenCalm {
        (phase * 1.2).sin() * 0.65 * eye_scale
    } else {
        0.0
    };
    let offset_y = gy * gaze_amp_y - perk * 1.1 * eye_scale + bounce_dy;

    let glow_col = rgba(tr, tg, tb, lerp(0.20, 0.07, sleep) * fade);
    let cozy_u = matches!(expr, MascotExpression::CozySquint | MascotExpression::ZenCalm) && squint > 0.35;

    for side in [-1.0_f32, 1.0_f32] {
        let is_right = side > 0.0;
        let eye_wink = if is_right == wink_right { wink_val } else { 0.0 };
        let other_perk = if is_right != wink_right { wink_val * 0.10 } else { 0.0 };

        // Strictly symmetric eyes across all curious / peek states (zero rogue asymmetry)
        let wide_boost = match expr {
            MascotExpression::SurprisedWide => 0.28,
            MascotExpression::SparkleStarry | MascotExpression::StarburstJoy => 0.16,
            MascotExpression::CuriousLookAround | MascotExpression::CuriousLook => 0.08,
            MascotExpression::HeartGlow => 0.10 + 0.08 * (phase * 3.6).sin().abs(),
            _ => 0.0,
        };

        let ex = cx + side * (spacing * 0.5) + offset_x;
        let ey = cy + offset_y;

        paint_radial_glow(dc, ex, ey, base_w * 1.32, base_h * 1.12, glow_col);

        let arc_amt = eye_wink.max(squint);
        let capsule_alpha = if expr == MascotExpression::SoftBlink && (squint - 0.34).abs() < 0.05 {
            1.0
        } else {
            (1.0 - ((arc_amt - 0.15) / 0.45).clamp(0.0, 1.0)).clamp(0.0, 1.0)
        };
        let arc_alpha = if expr == MascotExpression::SoftBlink && (squint - 0.34).abs() < 0.05 {
            0.0
        } else {
            ((arc_amt - 0.12) / 0.48).clamp(0.0, 1.0)
        };

        if capsule_alpha > 0.02 {
            let side_eye_squash = match expr {
                MascotExpression::CheekySideEye => 0.64,
                MascotExpression::ShyPeek => 0.72,
                _ => 1.0,
            };
            let effective_sleep = if matches!(expr, MascotExpression::SleepyDoze | MascotExpression::CozyDrowsy) {
                sleep * 0.38
            } else {
                sleep
            };
            let openness = ((1.0 - blink)
                * (1.0 - effective_sleep * 0.78)
                * (1.0 - arc_amt * 0.72)
                * side_eye_squash
                * breath_scale
                + perk * 0.14
                + other_perk
                + wide_boost)
                .clamp(0.10, 1.32);
            let cur_w = base_w * (1.0 + blink * 0.10 + perk * 0.06 + wide_boost * 0.60);
            let cur_h = (base_h * openness).max(1.9 * eye_scale);
            let corner_r = if expr == MascotExpression::CheekySideEye {
                (cur_w * 0.28).min(cur_h * 0.46)
            } else {
                (cur_w * 0.49).min(cur_h * 0.49)
            };
            let eye_col = rgba(tr, tg, tb, lerp(0.97, 0.78, sleep) * fade * capsule_alpha);
            let er = rect(ex - cur_w * 0.5, ey - cur_h * 0.5, ex + cur_w * 0.5, ey + cur_h * 0.5);
            if expr != MascotExpression::HeartGlow {
                fill_rounded(dc, er, corner_r, eye_col);
            } else {
                // Cute plump heart silhouette strictly in user's mascot_eye_tint
                let hr = cur_w * 0.64;
                if let (Ok(path), Ok(hbr)) = (
                    d2d_factory.CreatePathGeometry(),
                    dc.CreateSolidColorBrush(&eye_col, None),
                ) {
                    if let Ok(sink) = path.Open() {
                        sink.BeginFigure(Vector2::new(ex, ey + hr * 0.88), D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                            point1: Vector2::new(ex - hr * 1.12, ey + hr * 0.20),
                            point2: Vector2::new(ex - hr * 1.10, ey - hr * 0.90),
                            point3: Vector2::new(ex, ey - hr * 0.32),
                        });
                        sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                            point1: Vector2::new(ex + hr * 1.10, ey - hr * 0.90),
                            point2: Vector2::new(ex + hr * 1.12, ey + hr * 0.20),
                            point3: Vector2::new(ex, ey + hr * 0.88),
                        });
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = sink.Close();
                        dc.FillGeometry(&path, &hbr, None);
                    }
                }
                let hgl = (1.65 * eye_scale).max(1.1);
                fill_rounded(
                    dc,
                    rect(ex - hr * 0.42 - hgl * 0.5, ey - hr * 0.34 - hgl * 0.5, ex - hr * 0.42 + hgl * 0.5, ey - hr * 0.34 + hgl * 0.5),
                    hgl * 0.5,
                    rgba(255, 255, 255, 0.95 * fade * capsule_alpha),
                );
            }

            // Lid contours for cheeky, sleepy, drowsy, and shy-peek states
            if expr == MascotExpression::CheekySideEye {
                let lid_r = rect(er.left - 0.6, er.top - 0.6, er.right + 0.6, er.top + cur_h * 0.30);
                fill_rounded(dc, lid_r, 1.5, rgba(0, 0, 0, 0.94 * fade));
            } else if expr == MascotExpression::SleepyDoze {
                let lid_h = cur_h * (0.48 + 0.14 * sleep).clamp(0.45, 0.66);
                let lid_r = rect(er.left - 0.8, er.top - 0.8, er.right + 0.8, er.top + lid_h);
                fill_rounded(dc, lid_r, 2.5, rgba(0, 0, 0, 0.96 * fade));
            } else if expr == MascotExpression::CozyDrowsy {
                let lid_h = cur_h * (0.38 + 0.16 * (0.5 + 0.5 * (phase * 1.4).sin()));
                let lid_r = rect(er.left - 0.8, er.top - 0.8, er.right + 0.8, er.top + lid_h);
                fill_rounded(dc, lid_r, 3.0, rgba(0, 0, 0, 0.94 * fade));
            } else if expr == MascotExpression::ShyPeek {
                let bot_lid_h = cur_h * 0.24;
                let lid_r = rect(er.left - 0.6, er.bottom - bot_lid_h, er.right + 0.6, er.bottom + 0.6);
                fill_rounded(dc, lid_r, 2.5, rgba(0, 0, 0, 0.92 * fade));
            }

            if openness > 0.42
                && !matches!(expr, MascotExpression::SleepyDoze | MascotExpression::CozyDrowsy | MascotExpression::HeartGlow)
            {
                if matches!(expr, MascotExpression::SparkleStarry | MascotExpression::StarburstJoy) {
                    // Rich dark iris contrast center + crisp starlet strictly harmonized with user's eye tint
                    let iris_r = rect(
                        ex - cur_w * 0.34,
                        ey - cur_h * 0.30,
                        ex + cur_w * 0.34,
                        ey + cur_h * 0.30,
                    );
                    fill_rounded(
                        dc,
                        iris_r,
                        cur_w * 0.34,
                        rgba(16, 16, 20, 0.84 * fade * capsule_alpha),
                    );
                    let pulse = 0.84 + 0.24 * (phase * 4.2 + side).sin();
                    let arm = 2.9 * eye_scale * pulse;
                    let sx = ex + gx * 0.4 * eye_scale;
                    let sy = ey - 0.2 * eye_scale + gy * 0.4 * eye_scale;
                    let star_col = rgba(
                        lerp(tr as f32, 255.0, 0.45) as u8,
                        lerp(tg as f32, 255.0, 0.45) as u8,
                        lerp(tb as f32, 255.0, 0.45) as u8,
                        fade * capsule_alpha,
                    );
                    if let Ok(sb) = dc.CreateSolidColorBrush(&star_col, None) {
                        dc.DrawLine(Vector2::new(sx - arm, sy), Vector2::new(sx + arm, sy), &sb, (1.4 * eye_scale).max(1.1), round_stroke);
                        dc.DrawLine(Vector2::new(sx, sy - arm), Vector2::new(sx, sy + arm), &sb, (1.4 * eye_scale).max(1.1), round_stroke);
                        if expr == MascotExpression::StarburstJoy {
                            let d_arm = arm * 0.68;
                            dc.DrawLine(Vector2::new(sx - d_arm, sy - d_arm), Vector2::new(sx + d_arm, sy + d_arm), &sb, (1.15 * eye_scale).max(0.95), round_stroke);
                            dc.DrawLine(Vector2::new(sx + d_arm, sy - d_arm), Vector2::new(sx - d_arm, sy + d_arm), &sb, (1.15 * eye_scale).max(0.95), round_stroke);
                        }
                    }
                    let gem_sz = (1.65 * eye_scale).max(1.1);
                    let gx2 = ex + cur_w * 0.16;
                    let gy2 = ey + cur_h * 0.18;
                    fill_rounded(
                        dc,
                        rect(gx2 - gem_sz * 0.5, gy2 - gem_sz * 0.5, gx2 + gem_sz * 0.5, gy2 + gem_sz * 0.5),
                        gem_sz * 0.5,
                        rgba(255, 255, 255, 0.98 * fade * capsule_alpha),
                    );
                } else if expr == MascotExpression::SurprisedWide {
                    // Wide eye dark pupil dot + intense top specular glint
                    let pup_r = (2.1 * eye_scale).max(1.6);
                    fill_rounded(
                        dc,
                        rect(ex - pup_r, ey - pup_r, ex + pup_r, ey + pup_r),
                        pup_r,
                        rgba(18, 18, 22, 0.74 * fade * capsule_alpha),
                    );
                    let gl_sz = (1.8 * eye_scale).max(1.2);
                    let gx2 = ex - cur_w * 0.14;
                    let gy2 = ey - cur_h * 0.22;
                    fill_rounded(
                        dc,
                        rect(gx2 - gl_sz * 0.5, gy2 - gl_sz * 0.5, gx2 + gl_sz * 0.5, gy2 + gl_sz * 0.5),
                        gl_sz * 0.5,
                        rgba(255, 255, 255, 0.98 * fade * capsule_alpha),
                    );
                } else {
                    let gl_sz = (2.1 * eye_scale).max(1.4);
                    let glint_x = ex - cur_w * 0.18 + gx * 0.9 * eye_scale;
                    let glint_y = ey - cur_h * 0.23 + gy * 0.5 * eye_scale;
                    fill_rounded(
                        dc,
                        rect(glint_x - gl_sz * 0.5, glint_y - gl_sz * 0.5, glint_x + gl_sz * 0.5, glint_y + gl_sz * 0.5),
                        gl_sz * 0.5,
                        rgba(255, 255, 255, 0.98 * fade * capsule_alpha),
                    );

                    let micro_sz = (1.15 * eye_scale).max(0.9);
                    let mx = ex + cur_w * 0.18 + gx * 0.7 * eye_scale;
                    let my = ey + cur_h * 0.16 + gy * 0.4 * eye_scale;
                    fill_rounded(
                        dc,
                        rect(mx - micro_sz * 0.5, my - micro_sz * 0.5, mx + micro_sz * 0.5, my + micro_sz * 0.5),
                        micro_sz * 0.5,
                        rgba(26, 26, 28, 0.24 * fade * capsule_alpha),
                    );
                }
            }
        }

        // Smooth cute curved smile (`^` / wink) OR Cozy / Zen crescent (`◡`)
        if arc_alpha > 0.02 {
            let arc_w = if expr == MascotExpression::ZenCalm {
                base_w * 1.30
            } else {
                base_w * 1.16
            };
            let is_cheeky_wink = expr == MascotExpression::CheekyWink && eye_wink > 0.2;
            let lift = if cozy_u {
                if expr == MascotExpression::ZenCalm { -2.7 } else { -3.3 }
            } else if is_cheeky_wink {
                4.2
            } else {
                3.8
            } * eye_scale
                * arc_alpha;
            if let (Ok(path), Ok(br)) = (
                d2d_factory.CreatePathGeometry(),
                dc.CreateSolidColorBrush(&rgba(tr, tg, tb, 0.98 * fade * arc_alpha), None),
            ) {
                if let Ok(sink) = path.Open() {
                    let x0 = ex - arc_w * 0.5;
                    let x1 = ex + arc_w * 0.5;
                    let y_base = ey + lift * 0.35;
                    let y_peak = y_base - lift * 1.15;
                    sink.BeginFigure(Vector2::new(x0, y_base), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                        point1: Vector2::new(lerp(x0, x1, 0.32), y_peak),
                        point2: Vector2::new(lerp(x0, x1, 0.68), y_peak),
                        point3: Vector2::new(x1, y_base),
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    dc.DrawGeometry(&path, &br, (2.2 * eye_scale).max(1.5), round_stroke);
                }
            }
        }
    }
}

