use super::*;


pub(in crate::render::ui) unsafe fn draw_mini_spinner(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    r: f32,
    angle: f32,
    color: D2D1_COLOR_F,
) {
    if let Some(b) = solid_brush(dc, color) {
        for i in 0..4 {
            let a = angle + i as f32 * std::f32::consts::FRAC_PI_2;
            let (s, c) = a.sin_cos();
            let alpha = 1.0 - i as f32 * 0.22;
            let _ = b.SetOpacity(alpha);
            dc.DrawLine(
                Vector2::new(cx + c * (r * 0.45), cy + s * (r * 0.45)),
                Vector2::new(cx + c * r, cy + s * r),
                &*b,
                1.5,
                None,
            );
        }
    }
}


/// Clamps circular progress ring sweep angle cleanly to `[0.0, 360.0]` degrees.
#[must_use]
pub fn progress_ring_sweep_deg(frac: f32) -> f32 {
    (frac.clamp(0.0, 1.0) * 360.0).clamp(0.0, 360.0)
}

/// Resolves app-specific 2px notification accent strip color (`WhatsApp`, `Telegram`, `YouTube`,
/// `Discord`, `Gmail`/`Mail`, `Slack`), falling back to `fallback_rgb`.
#[must_use]
pub fn resolve_notification_app_accent_rgb(
    app_name: &str,
    fallback_rgb: (u8, u8, u8),
) -> (u8, u8, u8) {
    let low = app_name.trim().to_ascii_lowercase();
    if low.contains("whatsapp") {
        (37, 211, 102)
    } else if low.contains("telegram") {
        (56, 189, 248)
    } else if low.contains("youtube") {
        (239, 68, 68)
    } else if low.contains("discord") {
        (129, 140, 248)
    } else if low.contains("gmail") || low.contains("mail") || low.contains("outlook") {
        (251, 113, 133)
    } else if low.contains("slack") {
        (217, 70, 239)
    } else {
        fallback_rgb
    }
}

pub(in crate::render::ui) unsafe fn draw_circular_progress_ring(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    r: f32,
    frac: f32,
    stroke_w: f32,
    fg: D2D1_COLOR_F,
    bg: D2D1_COLOR_F,
) {
    if let Some(bg_b) = solid_brush(dc, bg) {
        dc.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: r,
                radiusY: r,
            },
            &*bg_b,
            stroke_w,
            None,
        );
    }
    let sweep_rad = progress_ring_sweep_deg(frac).to_radians();
    let f = sweep_rad / std::f32::consts::TAU;
    if f <= 0.01 {
        return;
    }
    if let Some(fg_b) = solid_brush(dc, fg) {
        let steps = 28usize;
        let max_step = ((steps as f32) * f).ceil() as usize;
        for i in 0..max_step {
            let a0 = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * (i as f32 / steps as f32);
            let a1 = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::TAU * (((i + 1) as f32 / steps as f32).min(f));
            let p0 = Vector2::new(cx + r * a0.cos(), cy + r * a0.sin());
            let p1 = Vector2::new(cx + r * a1.cos(), cy + r * a1.sin());
            dc.DrawLine(p0, p1, &*fg_b, stroke_w, None);
        }
    }
}

/// Pure summary of the geometry produced by a `VisualizerStyle`, useful for verification tests.
#[derive(Debug, Clone, PartialEq)]
pub struct VisualizerGeometrySummary {
    pub style: crate::config::VisualizerStyle,
    pub primitive_kind: &'static str,
    pub count: usize,
    pub primary_metric: f32,
    pub frozen: bool,
}

#[inline]
fn visualizer_effective_band(spectrum: &[f32; 5], i: usize, playing: bool, static_mode: bool) -> f32 {
    if static_mode {
        match i % 5 {
            0 => 0.36,
            1 => 0.68,
            2 => 0.54,
            3 => 0.34,
            _ => 0.48,
        }
    } else if playing {
        spectrum[i.min(4)].clamp(0.06, 1.0)
    } else {
        0.16
    }
}

/// Evaluates the distinct geometric signature for any of the 5 `VisualizerStyle` variants.
#[must_use]
pub fn evaluate_visualizer_style(
    style: crate::config::VisualizerStyle,
    spectrum: &[f32; 5],
    playing: bool,
    phase: f32,
    static_mode: bool,
) -> VisualizerGeometrySummary {
    let eff = |i: usize| visualizer_effective_band(spectrum, i, playing, static_mode);
    let avg = (0..4).map(eff).sum::<f32>() * 0.25;
    match style {
        crate::config::VisualizerStyle::ClassicBars => VisualizerGeometrySummary {
            style,
            primitive_kind: "bottom_bars",
            count: 4,
            primary_metric: (4.0 + eff(1) * 10.0).min(14.0),
            frozen: static_mode,
        },
        crate::config::VisualizerStyle::LiquidWave => {
            let ph = if static_mode || !playing {
                0.0
            } else {
                (phase * 1.4).sin() * 1.2
            };
            VisualizerGeometrySummary {
                style,
                primitive_kind: "bezier_wave",
                count: 5,
                primary_metric: (2.0 + eff(1) * 5.2 + ph).clamp(1.2, 6.8),
                frozen: static_mode,
            }
        }
        crate::config::VisualizerStyle::DotMatrixOled => {
            let lit_total: usize = (0..4)
                .map(|c| ((eff(c) * 4.0).ceil() as usize).clamp(1, 4))
                .sum();
            VisualizerGeometrySummary {
                style,
                primitive_kind: "dot_matrix",
                count: 16,
                primary_metric: lit_total as f32,
                frozen: static_mode,
            }
        }
        crate::config::VisualizerStyle::MirroredCenterBars => VisualizerGeometrySummary {
            style,
            primitive_kind: "mirrored_bars",
            count: 4,
            primary_metric: (2.0 + eff(1) * 5.2).min(6.8) * 2.0,
            frozen: static_mode,
        },
        crate::config::VisualizerStyle::MinimalPulse => VisualizerGeometrySummary {
            style,
            primitive_kind: "pulse_orb_halo",
            count: 3,
            primary_metric: 2.6 + avg * 2.4,
            frozen: static_mode,
        },
    }
}

pub(in crate::render::ui) unsafe fn draw_mini_spectrum(
    dc: &ID2D1DeviceContext,
    spectrum: &[f32; 5],
    x: f32,
    base_y: f32,
    playing: bool,
    active_col: D2D1_COLOR_F,
    fade: f32,
) {
    draw_mini_spectrum_styled(
        dc,
        spectrum,
        x,
        base_y,
        playing,
        crate::config::VisualizerStyle::ClassicBars,
        0.0,
        false,
        active_col,
        fade,
    );
}

#[allow(clippy::too_many_arguments)]
pub(in crate::render::ui) unsafe fn draw_mini_spectrum_styled(
    dc: &ID2D1DeviceContext,
    spectrum: &[f32; 5],
    x: f32,
    base_y: f32,
    playing: bool,
    style: crate::config::VisualizerStyle,
    phase: f32,
    static_mode: bool,
    active_col: D2D1_COLOR_F,
    fade: f32,
) {
    draw_visualizer_styled(
        dc,
        spectrum,
        rect(x, base_y - 14.0, x + 20.0, base_y),
        playing,
        style,
        phase,
        static_mode,
        active_col,
        fade,
    );
}

/// Renders any of the 5 visually distinct audio visualizer styles fitted cleanly into `dst`.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn draw_visualizer_styled(
    dc: &ID2D1DeviceContext,
    spectrum: &[f32; 5],
    dst: D2D_RECT_F,
    playing: bool,
    style: crate::config::VisualizerStyle,
    phase: f32,
    static_mode: bool,
    active_col: D2D1_COLOR_F,
    fade: f32,
) {
    let w = (dst.right - dst.left).max(16.0);
    let h = (dst.bottom - dst.top).max(10.0);
    let cy = (dst.top + dst.bottom) * 0.5;
    let col = if playing {
        active_col
    } else {
        rgba(255, 255, 255, 0.42 * fade)
    };
    let eff = |i: usize| visualizer_effective_band(spectrum, i, playing, static_mode);
    let bar_count: usize = if w >= 30.0 { 5 } else { 4 };

    match style {
        crate::config::VisualizerStyle::ClassicBars => {
            let gap = if bar_count == 5 { 2.4 } else { 2.0 };
            let bw = ((w - gap * (bar_count.saturating_sub(1) as f32)) / bar_count as f32)
                .clamp(2.4, 4.2);
            let total_w = bw * bar_count as f32 + gap * (bar_count.saturating_sub(1) as f32);
            let start_x = dst.left + (w - total_w) * 0.5;
            for i in 0..bar_count {
                let bh = (h * 0.24 + eff(i) * h * 0.74).min(h);
                let bx = start_x + i as f32 * (bw + gap);
                fill_rounded(dc, rect(bx, dst.bottom - bh, bx + bw, dst.bottom), bw * 0.5, col);
            }
        }
        crate::config::VisualizerStyle::LiquidWave => {
            let wave_pts: usize = if w >= 30.0 { 7 } else { 5 };
            let dx = w / (wave_pts.saturating_sub(1) as f32);
            let max_amp = (h * 0.44).max(3.0);
            if let Ok(factory) = dc.GetFactory() {
                if let Ok(path) = factory.CreatePathGeometry() {
                    if let Ok(sink) = path.Open() {
                        let mut pts = Vec::with_capacity(wave_pts);
                        for i in 0..wave_pts {
                            let px = dst.left + i as f32 * dx;
                            let dir = if i % 2 == 0 { -1.0 } else { 1.0 };
                            let env = if i == 0 || i == wave_pts - 1 {
                                0.35
                            } else {
                                1.0
                            };
                            let ph = if static_mode || !playing {
                                0.0
                            } else {
                                (phase * 1.65 + i as f32 * 0.95).sin() * (max_amp * 0.28)
                            };
                            let amp = (eff(i % 5) * max_amp * 0.85 * env + ph * env)
                                .clamp(1.0, max_amp);
                            pts.push((px, cy + dir * amp));
                        }
                        sink.BeginFigure(Vector2::new(pts[0].0, pts[0].1), D2D1_FIGURE_BEGIN_HOLLOW);
                        for pair in pts.windows(2) {
                            let mx = (pair[0].0 + pair[1].0) * 0.5;
                            sink.AddBezier(
                                &windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                                    point1: Vector2::new(mx, pair[0].1),
                                    point2: Vector2::new(mx, pair[1].1),
                                    point3: Vector2::new(pair[1].0, pair[1].1),
                                },
                            );
                        }
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        let _ = sink.Close();
                        if !static_mode && playing {
                            if let Some(glow_br) =
                                solid_brush(dc, rgba_f(col.r, col.g, col.b, col.a * 0.34))
                            {
                                dc.DrawGeometry(&path, &*glow_br, 2.8, None);
                            }
                        }
                        if let Some(br) = solid_brush(dc, col) {
                            dc.DrawGeometry(&path, &*br, 1.55, None);
                        }
                    }
                }
            }
        }
        crate::config::VisualizerStyle::DotMatrixOled => {
            let rows = 4usize;
            let gap_x = if bar_count == 5 { 2.2 } else { 1.9 };
            let gap_y = 1.4_f32;
            let dot_w = ((w - gap_x * (bar_count.saturating_sub(1) as f32)) / bar_count as f32)
                .clamp(2.2, 4.0);
            let dot_h = ((h - gap_y * (rows.saturating_sub(1) as f32)) / rows as f32)
                .clamp(1.8, 3.0);
            let total_w = dot_w * bar_count as f32 + gap_x * (bar_count.saturating_sub(1) as f32);
            let total_h = dot_h * rows as f32 + gap_y * (rows.saturating_sub(1) as f32);
            let start_x = dst.left + (w - total_w) * 0.5;
            let base_y = dst.bottom - (h - total_h) * 0.5;
            for col_i in 0..bar_count {
                let lit = ((eff(col_i) * rows as f32).ceil() as usize).clamp(1, rows);
                let bx = start_x + col_i as f32 * (dot_w + gap_x);
                for row_i in 0..rows {
                    let dy_bot = base_y - row_i as f32 * (dot_h + gap_y);
                    let dot_c = if row_i < lit {
                        col
                    } else {
                        rgba(255, 255, 255, 0.14 * fade)
                    };
                    fill_rounded(
                        dc,
                        rect(bx, dy_bot - dot_h, bx + dot_w, dy_bot),
                        dot_h.min(dot_w) * 0.45,
                        dot_c,
                    );
                }
            }
        }
        crate::config::VisualizerStyle::MirroredCenterBars => {
            if let Some(axis_br) = solid_brush(dc, rgba_f(col.r, col.g, col.b, col.a * 0.30)) {
                dc.DrawLine(
                    Vector2::new(dst.left, cy),
                    Vector2::new(dst.right, cy),
                    &*axis_br,
                    0.75,
                    None,
                );
            }
            let gap = if bar_count == 5 { 2.4 } else { 2.0 };
            let bw = ((w - gap * (bar_count.saturating_sub(1) as f32)) / bar_count as f32)
                .clamp(2.4, 4.2);
            let total_w = bw * bar_count as f32 + gap * (bar_count.saturating_sub(1) as f32);
            let start_x = dst.left + (w - total_w) * 0.5;
            let max_half = (h * 0.48).max(3.0);
            for i in 0..bar_count {
                let half_h = (max_half * 0.22 + eff(i) * max_half * 0.78).min(max_half);
                let bx = start_x + i as f32 * (bw + gap);
                fill_rounded(dc, rect(bx, cy - half_h, bx + bw, cy + half_h), bw * 0.5, col);
            }
        }
        crate::config::VisualizerStyle::MinimalPulse => {
            let avg = (0..bar_count).map(eff).sum::<f32>() / bar_count as f32;
            let cx_p = (dst.left + dst.right) * 0.5;
            let line_half = (w * 0.24 + avg * w * 0.24).min(w * 0.48);
            if let Some(br) = solid_brush(dc, rgba_f(col.r, col.g, col.b, col.a * 0.52)) {
                dc.DrawLine(
                    Vector2::new(cx_p - line_half, cy),
                    Vector2::new(cx_p + line_half, cy),
                    &*br,
                    1.3,
                    None,
                );
            }
            let orb_r = ((h * 0.16) + avg * (h * 0.18)).clamp(2.4, h * 0.34);
            let halo_r = (orb_r + 1.8 + avg * 2.2).min(h * 0.48);
            if let Some(ring_br) = solid_brush(
                dc,
                rgba_f(col.r, col.g, col.b, if playing { 0.45 * fade } else { 0.20 * fade }),
            ) {
                dc.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2::new(cx_p, cy),
                        radiusX: halo_r,
                        radiusY: halo_r,
                    },
                    &*ring_br,
                    1.15,
                    None,
                );
            }
            if !static_mode && playing {
                paint_radial_glow(
                    dc,
                    cx_p,
                    cy,
                    halo_r * 1.65,
                    halo_r * 1.65,
                    rgba_f(col.r, col.g, col.b, 0.28 * fade),
                );
            }
            fill_rounded(
                dc,
                rect(cx_p - orb_r, cy - orb_r, cx_p + orb_r, cy + orb_r),
                orb_r,
                col,
            );
        }
    }
}

pub(in crate::render::ui) unsafe fn draw_mic_privacy_dot(
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    px: f32,
    py: f32,
    r: f32,
    muted: bool,
    fade: f32,
) {
    let dot_col = if muted {
        rgba(255, 159, 10, 0.38 * fade)
    } else {
        rgba(255, 159, 10, fade)
    };
    if !muted {
        paint_radial_glow(dc, px, py, r * 2.3, r * 2.3, rgba(255, 159, 10, 0.32 * fade));
    }
    fill_rounded(dc, rect(px - r, py - r, px + r, py + r), r, dot_col);
    if muted {
        if let Some(b) = solid_brush(dc, rgba(254, 202, 202, 0.95 * fade)) {
            dc.DrawLine(
                Vector2::new(px - r - 1.5, py + r + 1.5),
                Vector2::new(px + r + 1.5, py - r - 1.5),
                &*b,
                1.35,
                None,
            );
        }
    }
    push_hit(app, cx, sc, px - 9.0, py - 9.0, 18.0, 18.0, UiAction::ToggleSystemMicMute);
}

/// Apple Music-style speech-bubble outline with quotation marks glyph for Synced Lyrics
pub(in crate::render::ui) unsafe fn draw_vector_lyrics_quote(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    if let (Ok(path), Some(b)) = (factory.CreatePathGeometry(), solid_brush(dc, color)) {
        if let Ok(sink) = path.Open() {
            // Rounded speech bubble silhouette + crisp lower-left tail
            let l = cx - 7.5;
            let r = cx + 7.5;
            let t = cy - 6.5;
            let bot = cy + 4.5;
            sink.BeginFigure(Vector2::new(l + 3.0, t), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLine(Vector2::new(r - 3.0, t));
            sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                point1: Vector2::new(r - 1.2, t),
                point2: Vector2::new(r, t + 1.2),
                point3: Vector2::new(r, t + 3.0),
            });
            sink.AddLine(Vector2::new(r, bot - 3.0));
            sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                point1: Vector2::new(r, bot - 1.2),
                point2: Vector2::new(r - 1.2, bot),
                point3: Vector2::new(r - 3.0, bot),
            });
            sink.AddLine(Vector2::new(cx - 1.2, bot));
            sink.AddLine(Vector2::new(cx - 5.2, bot + 3.2));
            sink.AddLine(Vector2::new(cx - 4.5, bot));
            sink.AddLine(Vector2::new(l + 3.0, bot));
            sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                point1: Vector2::new(l + 1.2, bot),
                point2: Vector2::new(l, bot - 1.2),
                point3: Vector2::new(l, bot - 3.0),
            });
            sink.AddLine(Vector2::new(l, t + 3.0));
            sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                point1: Vector2::new(l, t + 1.2),
                point2: Vector2::new(l + 1.2, t),
                point3: Vector2::new(l + 3.0, t),
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            dc.DrawGeometry(&path, &*b, 1.35, None);
        }

        // Crisp double quotation marks (" ") centered inside the bubble
        for qx in [cx - 2.4, cx + 2.4] {
            dc.FillEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2::new(qx, cy - 2.0),
                    radiusX: 1.35,
                    radiusY: 1.35,
                },
                &*b,
            );
            dc.DrawLine(
                Vector2::new(qx + 0.8, cy - 1.8),
                Vector2::new(qx - 0.8, cy + 1.4),
                &*b,
                1.35,
                None,
            );
        }
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_note(dc: &ID2D1DeviceContext, box_r: D2D_RECT_F, color: D2D1_COLOR_F) {
    let cx = (box_r.left + box_r.right) * 0.5;
    let cy = (box_r.top + box_r.bottom) * 0.5;
    if let Some(b) = solid_brush(dc, color) {
        dc.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx - 3.0, cy + 5.0),
                radiusX: 4.5,
                radiusY: 3.4,
            },
            &*b,
        );
        dc.DrawLine(Vector2::new(cx + 1.0, cy + 5.0), Vector2::new(cx + 1.0, cy - 8.0), &*b, 2.0, None);
        dc.DrawLine(Vector2::new(cx + 1.0, cy - 8.0), Vector2::new(cx + 8.0, cy - 5.5), &*b, 2.4, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_play(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(path) = factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx - 4.0, cy - 6.0), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx + 6.0, cy));
    sink.AddLine(Vector2::new(cx - 4.0, cy + 6.0));
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    if let Some(b) = solid_brush(dc, color) {
        dc.FillGeometry(&path, &*b, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_pause(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx - 5.0, cy - 5.5, cx - 1.5, cy + 5.5), 1.0, color);
    fill_rounded(dc, rect(cx + 1.5, cy - 5.5, cx + 5.0, cy + 5.5), 1.0, color);
}

pub(in crate::render::ui) unsafe fn draw_vector_play_pause_morph(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    t: f32,
    color: D2D1_COLOR_F,
) {
    let tt = t.clamp(0.0, 1.0);
    if tt < 0.02 {
        draw_vector_play(dc, cx, cy, color);
        return;
    }
    if tt > 0.98 {
        draw_vector_pause(dc, cx, cy, color);
        return;
    }
    let Ok(factory) = dc.GetFactory() else { return };
    let Some(b) = solid_brush(dc, color) else { return };

    // Left quad morphs from left half of Play triangle into left Pause bar
    if let Ok(p1) = factory.CreatePathGeometry() {
        if let Ok(s1) = p1.Open() {
            s1.BeginFigure(
                Vector2::new(lerp(cx - 4.0, cx - 5.0, tt), lerp(cy - 6.0, cy - 5.5, tt)),
                D2D1_FIGURE_BEGIN_FILLED,
            );
            s1.AddLine(Vector2::new(
                lerp(cx + 1.0, cx - 1.5, tt),
                lerp(cy - 3.0, cy - 5.5, tt),
            ));
            s1.AddLine(Vector2::new(
                lerp(cx + 1.0, cx - 1.5, tt),
                lerp(cy + 3.0, cy + 5.5, tt),
            ));
            s1.AddLine(Vector2::new(
                lerp(cx - 4.0, cx - 5.0, tt),
                lerp(cy + 6.0, cy + 5.5, tt),
            ));
            s1.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = s1.Close();
            dc.FillGeometry(&p1, &*b, None);
        }
    }

    // Right quad morphs from Play triangle tip into right Pause bar
    if let Ok(p2) = factory.CreatePathGeometry() {
        if let Ok(s2) = p2.Open() {
            s2.BeginFigure(
                Vector2::new(lerp(cx + 0.9, cx + 1.5, tt), lerp(cy - 3.0, cy - 5.5, tt)),
                D2D1_FIGURE_BEGIN_FILLED,
            );
            s2.AddLine(Vector2::new(
                lerp(cx + 6.0, cx + 5.0, tt),
                lerp(cy, cy - 5.5, tt),
            ));
            s2.AddLine(Vector2::new(
                lerp(cx + 6.0, cx + 5.0, tt),
                lerp(cy, cy + 5.5, tt),
            ));
            s2.AddLine(Vector2::new(
                lerp(cx + 0.9, cx + 1.5, tt),
                lerp(cy + 3.0, cy + 5.5, tt),
            ));
            s2.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = s2.Close();
            dc.FillGeometry(&p2, &*b, None);
        }
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_prev(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx - 6.0, cy - 5.0, cx - 4.2, cy + 5.0), 0.5, color);
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(path) = factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx + 5.5, cy - 5.0), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx - 2.5, cy));
    sink.AddLine(Vector2::new(cx + 5.5, cy + 5.0));
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    if let Some(b) = solid_brush(dc, color) {
        dc.FillGeometry(&path, &*b, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_next(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx + 4.2, cy - 5.0, cx + 6.0, cy + 5.0), 0.5, color);
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(path) = factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx - 5.5, cy - 5.0), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx + 2.5, cy));
    sink.AddLine(Vector2::new(cx - 5.5, cy + 5.0));
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    if let Some(b) = solid_brush(dc, color) {
        dc.FillGeometry(&path, &*b, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_mic(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx - 2.4, cy - 5.5, cx + 2.4, cy + 1.5), 2.4, color);
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx - 4.2, cy), Vector2::new(cx - 4.2, cy + 2.5), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx + 4.2, cy), Vector2::new(cx + 4.2, cy + 2.5), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx - 4.2, cy + 2.5), Vector2::new(cx + 4.2, cy + 2.5), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx, cy + 2.5), Vector2::new(cx, cy + 5.8), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx - 2.8, cy + 5.8), Vector2::new(cx + 2.8, cy + 5.8), &*b, 1.3, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_snip(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx - 3.8, cy - 4.5), Vector2::new(cx - 3.8, cy + 2.8), &*b, 1.4, None);
        dc.DrawLine(Vector2::new(cx - 5.5, cy - 2.8), Vector2::new(cx + 2.8, cy - 2.8), &*b, 1.4, None);
        dc.DrawLine(Vector2::new(cx - 3.8, cy + 2.8), Vector2::new(cx + 4.5, cy + 2.8), &*b, 1.4, None);
        dc.DrawLine(Vector2::new(cx + 2.8, cy - 2.8), Vector2::new(cx + 2.8, cy + 4.5), &*b, 1.4, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_pin(dc: &ID2D1DeviceContext, cx: f32, cy: f32, pinned: bool, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx - 3.2, cy - 3.8), Vector2::new(cx + 3.2, cy - 3.8), &*b, if pinned { 1.8 } else { 1.3 }, None);
        dc.DrawLine(Vector2::new(cx - 1.8, cy - 3.8), Vector2::new(cx - 3.2, cy + 1.3), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx + 1.8, cy - 3.8), Vector2::new(cx + 3.2, cy + 1.3), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 1.3), Vector2::new(cx + 4.0, cy + 1.3), &*b, 1.4, None);
        dc.DrawLine(Vector2::new(cx, cy + 1.3), Vector2::new(cx, cy + 5.0), &*b, 1.5, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_gear(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 3.1,
                radiusY: 3.1,
            },
            &*b,
            1.35,
            None,
        );
        for i in 0..6 {
            let ang = (i as f32) * std::f32::consts::FRAC_PI_3;
            let (s, c) = ang.sin_cos();
            dc.DrawLine(Vector2::new(cx + c * 3.5, cy + s * 3.5), Vector2::new(cx + c * 5.2, cy + s * 5.2), &*b, 1.45, None);
        }
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_speaker(dc: &ID2D1DeviceContext, cx: f32, cy: f32, muted: bool, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    if let Ok(path) = factory.CreatePathGeometry() {
        if let Ok(sink) = path.Open() {
            sink.BeginFigure(Vector2::new(cx - 4.5, cy - 2.3), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(Vector2::new(cx - 1.8, cy - 2.3));
            sink.AddLine(Vector2::new(cx + 1.8, cy - 5.0));
            sink.AddLine(Vector2::new(cx + 1.8, cy + 5.0));
            sink.AddLine(Vector2::new(cx - 1.8, cy + 2.3));
            sink.AddLine(Vector2::new(cx - 4.5, cy + 2.3));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            if let Some(b) = solid_brush(dc, color) {
                dc.FillGeometry(&path, &*b, None);
                if muted {
                    dc.DrawLine(Vector2::new(cx + 3.8, cy - 2.8), Vector2::new(cx + 7.4, cy + 2.8), &*b, 1.35, None);
                    dc.DrawLine(Vector2::new(cx + 7.4, cy - 2.8), Vector2::new(cx + 3.8, cy + 2.8), &*b, 1.35, None);
                } else {
                    dc.DrawLine(Vector2::new(cx + 4.2, cy - 2.2), Vector2::new(cx + 4.2, cy + 2.2), &*b, 1.35, None);
                    dc.DrawLine(Vector2::new(cx + 6.5, cy - 4.0), Vector2::new(cx + 6.5, cy + 4.0), &*b, 1.35, None);
                }
            }
        }
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_sun(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 3.0,
                radiusY: 3.0,
            },
            &*b,
        );
        for i in 0..8 {
            let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
            let (s, c) = ang.sin_cos();
            dc.DrawLine(Vector2::new(cx + c * 4.3, cy + s * 4.3), Vector2::new(cx + c * 6.1, cy + s * 6.1), &*b, 1.25, None);
        }
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_zoom(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx - 1.2, cy - 1.2),
                radiusX: 3.8,
                radiusY: 3.8,
            },
            &*b,
            1.25,
            None,
        );
        dc.DrawLine(
            Vector2::new(cx + 1.6, cy + 1.6),
            Vector2::new(cx + 4.8, cy + 4.8),
            &*b,
            1.4,
            None,
        );
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_globe(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &*b,
            1.15,
            None,
        );
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 2.3,
                radiusY: 5.0,
            },
            &*b,
            1.0,
            None,
        );
        dc.DrawLine(Vector2::new(cx - 4.8, cy), Vector2::new(cx + 4.8, cy), &*b, 1.0, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_chevron(dc: &ID2D1DeviceContext, cx: f32, cy: f32, left: bool, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        let dir = if left { -1.0 } else { 1.0 };
        dc.DrawLine(Vector2::new(cx - dir * 2.8, cy - 4.5), Vector2::new(cx + dir * 2.2, cy), &*b, 1.5, None);
        dc.DrawLine(Vector2::new(cx + dir * 2.2, cy), Vector2::new(cx - dir * 2.8, cy + 4.5), &*b, 1.5, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_device(dc: &ID2D1DeviceContext, cx: f32, cy: f32, kind: DeviceKind, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        match kind {
            DeviceKind::Usb => {
                dc.DrawLine(Vector2::new(cx - 5.0, cy), Vector2::new(cx + 5.0, cy), &b, 1.35, None);
                dc.DrawLine(Vector2::new(cx - 1.5, cy), Vector2::new(cx + 1.5, cy - 3.5), &b, 1.2, None);
                dc.DrawLine(Vector2::new(cx + 1.5, cy - 3.5), Vector2::new(cx + 3.5, cy - 3.5), &b, 1.2, None);
                dc.DrawLine(Vector2::new(cx - 0.5, cy), Vector2::new(cx + 2.0, cy + 3.5), &b, 1.2, None);
                dc.FillEllipse(&windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE { point: Vector2::new(cx - 5.2, cy), radiusX: 1.6, radiusY: 1.6 }, &b);
                dc.FillEllipse(&windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE { point: Vector2::new(cx + 5.2, cy), radiusX: 1.4, radiusY: 1.4 }, &b);
            }
            DeviceKind::Bluetooth => {
                dc.DrawLine(Vector2::new(cx, cy - 5.5), Vector2::new(cx, cy + 5.5), &b, 1.35, None);
                dc.DrawLine(Vector2::new(cx, cy - 5.5), Vector2::new(cx + 3.5, cy - 2.5), &b, 1.25, None);
                dc.DrawLine(Vector2::new(cx + 3.5, cy - 2.5), Vector2::new(cx - 3.0, cy + 2.5), &b, 1.25, None);
                dc.DrawLine(Vector2::new(cx, cy + 5.5), Vector2::new(cx + 3.5, cy + 2.5), &b, 1.25, None);
                dc.DrawLine(Vector2::new(cx + 3.5, cy + 2.5), Vector2::new(cx - 3.0, cy - 2.5), &b, 1.25, None);
            }
            DeviceKind::Charger => {
                dc.DrawLine(Vector2::new(cx + 1.5, cy - 5.5), Vector2::new(cx - 2.5, cy + 0.3), &b, 1.5, None);
                dc.DrawLine(Vector2::new(cx - 2.5, cy + 0.3), Vector2::new(cx + 1.2, cy + 0.3), &b, 1.4, None);
                dc.DrawLine(Vector2::new(cx + 1.2, cy + 0.3), Vector2::new(cx - 1.5, cy + 5.5), &b, 1.5, None);
            }
            DeviceKind::WiredPhone => {
                stroke_rounded(dc, rect(cx - 4.0, cy - 6.5, cx + 4.0, cy + 6.5), 1.8, color, 1.35);
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2::new(cx, cy - 4.2),
                        radiusX: 0.75,
                        radiusY: 0.75,
                    },
                    &b,
                );
                dc.DrawLine(Vector2::new(cx - 1.8, cy + 4.4), Vector2::new(cx + 1.8, cy + 4.4), &b, 1.2, None);
            }
        }
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_refresh(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &b,
            1.35,
            None,
        );
        dc.DrawLine(Vector2::new(cx + 2.8, cy - 4.4), Vector2::new(cx + 5.2, cy - 2.2), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 5.2, cy - 2.2), Vector2::new(cx + 2.4, cy - 1.4), &b, 1.35, None);
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::render::ui) unsafe fn sf_round_stroke_style(dc: &ID2D1DeviceContext) -> Option<ID2D1StrokeStyle> {
    let dc_key = dc.as_raw() as usize;
    if let Some(cached) = ROUND_STROKE_CACHE.with(|c| {
        c.borrow()
            .as_ref()
            .filter(|(k, _)| *k == dc_key)
            .map(|(_, s)| s.clone())
    }) {
        return Some(cached);
    }
    let factory = dc.GetFactory().ok()?;
    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 2.0,
        dashStyle: D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
    };
    let created = factory.CreateStrokeStyle(&props, None).ok()?;
    ROUND_STROKE_CACHE.with(|c| {
        *c.borrow_mut() = Some((dc_key, created.clone()));
    });
    Some(created)
}

pub(crate) unsafe fn draw_page_dock_icon(
    dc: &ID2D1DeviceContext,
    icon_tx: &Matrix3x2,
    page: CarouselPage,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
    anim_enabled: bool,
    kick: f32,
    spectrum: &[f32; 5],
    playing: bool,
) {
    let k = if anim_enabled { kick.clamp(-1.2, 1.8) } else { 0.0 };
    let round_style = sf_round_stroke_style(dc);
    let ss = round_style.as_ref();
    let Ok(factory) = dc.GetFactory() else { return };
    let Some(brush) = solid_brush(dc, color) else { return };

    match page {
        CarouselPage::Music => {
            if anim_enabled && playing {
                // Crisp 3-bar SF-style audio visualizer with rounded capsule ends
                let hop = -k.abs() * 0.9;
                for (i, xoff) in [-3.8_f32, 0.0, 3.8].iter().enumerate() {
                    let level = spectrum[(i + 1) % 5].clamp(0.28, 1.0);
                    let bh = lerp(4.2, 10.6, level);
                    fill_rounded(
                        dc,
                        rect(cx + xoff - 1.15, cy + 5.2 - bh + hop, cx + xoff + 1.15, cy + 5.2 + hop),
                        1.15,
                        color,
                    );
                }
            } else {
                // Balanced SF-Symbols double eighth-note glyph with spring hop + gentle tilt
                let tilt = k * 0.14;
                let hop = -k.abs() * 1.45;
                if tilt.abs() > 0.005 {
                    dc.SetTransform(&(rotate_around_point(cx, cy + hop, tilt) * *icon_tx));
                }
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx - 3.6, cy + 3.6 + hop), radiusX: 2.2, radiusY: 1.65 }, &*brush);
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx + 3.4, cy + 2.4 + hop), radiusX: 2.2, radiusY: 1.65 }, &*brush);
                dc.DrawLine(Vector2::new(cx - 1.8, cy + 3.4 + hop), Vector2::new(cx - 1.8, cy - 4.4 + hop), &*brush, 1.4, ss);
                dc.DrawLine(Vector2::new(cx + 5.2, cy + 2.2 + hop), Vector2::new(cx + 5.2, cy - 5.6 + hop), &*brush, 1.4, ss);
                dc.DrawLine(Vector2::new(cx - 1.8, cy - 4.4 + hop), Vector2::new(cx + 5.2, cy - 5.6 + hop), &*brush, 1.65, ss);
                dc.SetTransform(icon_tx);
            }
        }
        CarouselPage::Shelf => {
            // Crisp unified SF folder outline; tab shoulder pops open cleanly on selection
            let lift = k.abs() * 1.4;
            if let (Ok(path), Ok(lid)) = (factory.CreatePathGeometry(), factory.CreatePathGeometry()) {
                if let Ok(sink) = path.Open() {
                    sink.BeginFigure(Vector2::new(cx - 5.8, cy - 2.6), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddLine(Vector2::new(cx - 5.8, cy - 4.3));
                    sink.AddLine(Vector2::new(cx - 1.4, cy - 4.3));
                    sink.AddLine(Vector2::new(cx + 0.3, cy - 2.6));
                    sink.AddLine(Vector2::new(cx + 5.8, cy - 2.6));
                    sink.AddLine(Vector2::new(cx + 5.8, cy + 4.4));
                    sink.AddLine(Vector2::new(cx - 5.8, cy + 4.4));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    dc.DrawGeometry(&path, &*brush, 1.38, ss);
                }
                if let Ok(lsink) = lid.Open() {
                    lsink.BeginFigure(Vector2::new(cx - 5.6, cy - 1.0 - lift * 0.5), D2D1_FIGURE_BEGIN_HOLLOW);
                    lsink.AddLine(Vector2::new(cx + 5.6, cy - 1.0 - lift * 0.5));
                    lsink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = lsink.Close();
                    dc.DrawGeometry(&lid, &*brush, 1.2, ss);
                }
            }
        }
        CarouselPage::Ai => {
            // Concave 4-point sparkle with subtle companion starlet (one-shot bloom + 25deg tilt)
            let rot = k * 0.45;
            let bloom = 1.0 + k.abs() * 0.19;
            if rot.abs() > 0.005 || (bloom - 1.0).abs() > 0.005 {
                dc.SetTransform(
                    &(scale_around_point(cx, cy, bloom)
                        * rotate_around_point(cx, cy, rot)
                        * *icon_tx),
                );
            }
            draw_vector_sparkle(dc, cx, cy, color);
            dc.SetTransform(icon_tx);
        }
        CarouselPage::Prayer => {
            // Crisp geometric crescent moon + subtle starlet rocking on selection
            let tilt = k * 0.28;
            if tilt.abs() > 0.005 {
                dc.SetTransform(&(rotate_around_point(cx, cy, tilt) * *icon_tx));
            }
            draw_vector_crescent(dc, cx, cy, color);
            dc.SetTransform(icon_tx);
        }
        CarouselPage::Focus => {
            // Sleek semicircular SF-style headphones arch + spring bounce
            let hop = -k.abs() * 1.4;
            let pop = 1.0 + k.abs() * 0.13;
            if (pop - 1.0).abs() > 0.005 {
                dc.SetTransform(&(scale_around_point(cx, cy + hop, pop) * *icon_tx));
            }
            draw_vector_headphones(dc, cx, cy + hop, color);
            dc.SetTransform(icon_tx);
        }
        CarouselPage::Record => {
            // Crisp minimalist concentric shutter-record ring (one-shot core squeeze)
            dc.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy),
                    radiusX: 5.5,
                    radiusY: 5.5,
                },
                &*brush,
                1.38,
                ss,
            );
            let core_r = (2.45 + k * 0.72).clamp(1.5, 3.6);
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy),
                    radiusX: core_r,
                    radiusY: core_r,
                },
                &*brush,
            );
        }
        CarouselPage::Mirror => {
            // Sleek SF camera silhouette + responsive aperture pulse on selection
            let lens_r = (2.15 * (1.0 - k.abs() * 0.24)).clamp(1.25, 2.35);
            if let Ok(path) = factory.CreatePathGeometry() {
                if let Ok(sink) = path.Open() {
                    sink.BeginFigure(Vector2::new(cx - 5.8, cy - 1.6), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddLine(Vector2::new(cx - 5.8, cy + 4.3));
                    sink.AddLine(Vector2::new(cx + 5.8, cy + 4.3));
                    sink.AddLine(Vector2::new(cx + 5.8, cy - 1.6));
                    sink.AddLine(Vector2::new(cx + 3.0, cy - 1.6));
                    sink.AddLine(Vector2::new(cx + 1.8, cy - 3.8));
                    sink.AddLine(Vector2::new(cx - 1.8, cy - 3.8));
                    sink.AddLine(Vector2::new(cx - 3.0, cy - 1.6));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    dc.DrawGeometry(&path, &*brush, 1.35, ss);
                }
            }
            dc.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy + 1.2),
                    radiusX: lens_r,
                    radiusY: lens_r,
                },
                &*brush,
                1.35,
                ss,
            );
        }
        CarouselPage::Widgets => {
            // Crisp 2x2 OLED Bento grid icon with subtle spring pop
            let s = 4.4_f32;
            let gap = 1.4_f32;
            let pop = 1.0 + k.abs() * 0.14;
            if (pop - 1.0).abs() > 0.005 {
                dc.SetTransform(&(scale_around_point(cx, cy, pop) * *icon_tx));
            }
            for row in 0..2 {
                for col in 0..2 {
                    let bx = cx - s - gap * 0.5 + (col as f32) * (s + gap);
                    let by = cy - s - gap * 0.5 + (row as f32) * (s + gap);
                    fill_rounded(dc, rect(bx, by, bx + s, by + s), 1.35, color);
                }
            }
            dc.SetTransform(icon_tx);
        }
        CarouselPage::Calendar => {
            // Crisp SF-style Calendar vector icon (rounded frame + header bar + date dot)
            let pop = 1.0 + k.abs() * 0.14;
            if (pop - 1.0).abs() > 0.005 {
                dc.SetTransform(&(scale_around_point(cx, cy, pop) * *icon_tx));
            }
            let r = rect(cx - 5.8, cy - 5.2, cx + 5.8, cy + 5.8);
            stroke_rounded(dc, r, 2.3, color, 1.35);
            if let Some(ref b) = brush.brush {
                // Top binding pins
                dc.DrawLine(
                    Vector2::new(cx - 2.6, cy - 6.6),
                    Vector2::new(cx - 2.6, cy - 4.4),
                    b,
                    1.35,
                    ss,
                );
                dc.DrawLine(
                    Vector2::new(cx + 2.6, cy - 6.6),
                    Vector2::new(cx + 2.6, cy - 4.4),
                    b,
                    1.35,
                    ss,
                );
                // Top divider bar
                dc.DrawLine(
                    Vector2::new(cx - 5.4, cy - 2.0),
                    Vector2::new(cx + 5.4, cy - 2.0),
                    b,
                    1.2,
                    ss,
                );
                // Today accent dot inside lower grid
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2::new(cx - 2.0, cy + 1.8),
                        radiusX: 1.45,
                        radiusY: 1.45,
                    },
                    b,
                );
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2::new(cx + 2.2, cy + 1.8),
                        radiusX: 1.05,
                        radiusY: 1.05,
                    },
                    b,
                );
            }
            dc.SetTransform(icon_tx);
        }
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_recorder(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    recording: bool,
    color: D2D1_COLOR_F,
) {
    let round_style = sf_round_stroke_style(dc);
    let ss = round_style.as_ref();
    let Ok(b) = dc.CreateSolidColorBrush(&color, None) else { return };
    dc.DrawEllipse(
        &D2D1_ELLIPSE {
            point: Vector2::new(cx, cy),
            radiusX: 5.6,
            radiusY: 5.6,
        },
        &b,
        1.35,
        ss,
    );
    let inner_col = if recording {
        rgba(244, 63, 94, color.a)
    } else {
        color
    };
    if recording {
        fill_rounded(dc, rect(cx - 2.3, cy - 2.3, cx + 2.3, cy + 2.3), 1.0, inner_col);
    } else if let Ok(ib) = dc.CreateSolidColorBrush(&inner_col, None) {
        dc.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 2.5,
                radiusY: 2.5,
            },
            &ib,
        );
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_camera(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let round_style = sf_round_stroke_style(dc);
    let ss = round_style.as_ref();
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(b) = dc.CreateSolidColorBrush(&color, None) else { return };
    if let Ok(path) = factory.CreatePathGeometry() {
        if let Ok(sink) = path.Open() {
            sink.BeginFigure(Vector2::new(cx - 5.8, cy - 1.6), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLine(Vector2::new(cx - 5.8, cy + 4.3));
            sink.AddLine(Vector2::new(cx + 5.8, cy + 4.3));
            sink.AddLine(Vector2::new(cx + 5.8, cy - 1.6));
            sink.AddLine(Vector2::new(cx + 3.0, cy - 1.6));
            sink.AddLine(Vector2::new(cx + 1.8, cy - 3.8));
            sink.AddLine(Vector2::new(cx - 1.8, cy - 3.8));
            sink.AddLine(Vector2::new(cx - 3.0, cy - 1.6));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            dc.DrawGeometry(&path, &b, 1.35, ss);
        }
    }
    dc.DrawEllipse(
        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: Vector2::new(cx, cy + 1.2),
            radiusX: 2.1,
            radiusY: 2.1,
        },
        &b,
        1.35,
        ss,
    );
}

pub(in crate::render::ui) unsafe fn draw_vector_sparkle(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(b) = dc.CreateSolidColorBrush(&color, None) else { return };
    // Smooth concave 4-point Apple Intelligence / Gemini star
    if let Ok(path) = factory.CreatePathGeometry() {
        if let Ok(sink) = path.Open() {
            let sx = cx - 0.6;
            let sy = cy + 0.4;
            let r = 5.4;
            sink.BeginFigure(Vector2::new(sx, sy - r), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(sx, sy),
                point2: Vector2::new(sx + r, sy),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(sx, sy),
                point2: Vector2::new(sx, sy + r),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(sx, sy),
                point2: Vector2::new(sx - r, sy),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(sx, sy),
                point2: Vector2::new(sx, sy - r),
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            dc.FillGeometry(&path, &b, None);
        }
    }
    // Crisp companion mini-starlet at top-right
    if let Ok(mini) = factory.CreatePathGeometry() {
        if let Ok(sink) = mini.Open() {
            let mx = cx + 4.3;
            let my = cy - 4.1;
            let mr = 2.0;
            sink.BeginFigure(Vector2::new(mx, my - mr), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(mx, my),
                point2: Vector2::new(mx + mr, my),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(mx, my),
                point2: Vector2::new(mx, my + mr),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(mx, my),
                point2: Vector2::new(mx - mr, my),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(mx, my),
                point2: Vector2::new(mx, my - mr),
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            dc.FillGeometry(&mini, &b, None);
        }
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_crescent(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(b) = dc.CreateSolidColorBrush(&color, None) else { return };
    // Crisp crescent formed by two opposing arcs + companion star dot
    if let Ok(path) = factory.CreatePathGeometry() {
        if let Ok(sink) = path.Open() {
            sink.BeginFigure(Vector2::new(cx + 0.6, cy - 5.3), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2::new(cx + 4.8, cy + 3.2),
                size: D2D_SIZE_F { width: 5.5, height: 5.5 },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2::new(cx + 0.6, cy - 5.3),
                size: D2D_SIZE_F { width: 4.5, height: 4.5 },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            dc.FillGeometry(&path, &b, None);
        }
    }
    dc.FillEllipse(
        &D2D1_ELLIPSE {
            point: Vector2::new(cx + 3.7, cy - 3.3),
            radiusX: 1.05,
            radiusY: 1.05,
        },
        &b,
    );
}

/// Soft OLED Skeleton Shimmer: subtle diagonal `#141418 -> #24242B -> #141418` sheen sweep.
pub(in crate::render::ui) unsafe fn draw_oled_shimmer_rect(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    corner_rad: f32,
    phase_rad: f32,
    alpha: f32,
) {
    if alpha <= 0.02 || r.right <= r.left || r.bottom <= r.top {
        return;
    }
    fill_rounded(dc, r, corner_rad, rgba(20, 20, 24, alpha));
    let w = (r.right - r.left).max(1.0);
    let sweep = ((phase_rad / std::f32::consts::TAU).rem_euclid(1.0) * 1.8) - 0.4;
    let sx = r.left + w * sweep;
    let ex = sx + w * 0.55;
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: rgba(20, 20, 24, 0.0) },
        D2D1_GRADIENT_STOP { position: 0.5, color: rgba(42, 42, 52, 0.85 * alpha) },
        D2D1_GRADIENT_STOP { position: 1.0, color: rgba(20, 20, 24, 0.0) },
    ];
    if let Ok(scol) = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    ) {
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: sx, Y: r.top },
            endPoint: Vector2 { X: ex, Y: r.bottom },
        };
        if let Ok(br) = dc.CreateLinearGradientBrush(&props, None, &scol) {
            let rr = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: corner_rad,
                radiusY: corner_rad,
            };
            dc.FillRoundedRectangle(&rr, &br);
        }
    }
}

/// Crisp vector Bell icon for Notification Inbox toggle in Notch header.
pub(in crate::render::ui) unsafe fn draw_vector_bell(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) {
    if let Some(b) = solid_brush(dc, color) {
        // Dome & body
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 2.5), Vector2::new(cx - 3.6, cy - 2.0), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 3.6, cy - 2.0), Vector2::new(cx - 1.8, cy - 4.6), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 1.8, cy - 4.6), Vector2::new(cx + 1.8, cy - 4.6), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 1.8, cy - 4.6), Vector2::new(cx + 3.6, cy - 2.0), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 3.6, cy - 2.0), Vector2::new(cx + 4.0, cy + 2.5), &*b, 1.35, None);
        // Bottom rim flare
        dc.DrawLine(Vector2::new(cx - 5.2, cy + 2.5), Vector2::new(cx + 5.2, cy + 2.5), &*b, 1.4, None);
        // Clapper dot
        dc.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy + 4.4),
                radiusX: 1.35,
                radiusY: 1.35,
            },
            &*b,
        );
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_headphones(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let round_style = sf_round_stroke_style(dc);
    let ss = round_style.as_ref();
    if let (Ok(factory), Ok(b)) = (dc.GetFactory(), dc.CreateSolidColorBrush(&color, None)) {
        if let Ok(path) = factory.CreatePathGeometry() {
            if let Ok(sink) = path.Open() {
                sink.BeginFigure(Vector2::new(cx - 5.2, cy + 1.8), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: Vector2::new(cx + 5.2, cy + 1.8),
                    size: D2D_SIZE_F { width: 5.2, height: 5.2 },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                dc.DrawGeometry(&path, &b, 1.38, ss);
            }
        }
    }
    fill_rounded(dc, rect(cx - 6.5, cy + 0.5, cx - 3.9, cy + 5.1), 1.3, color);
    fill_rounded(dc, rect(cx + 3.9, cy + 0.5, cx + 6.5, cy + 5.1), 1.3, color);
}


pub(in crate::render::ui) unsafe fn draw_vector_trash(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        // Lid + handle
        dc.DrawLine(Vector2::new(cx - 5.0, cy - 3.0), Vector2::new(cx + 5.0, cy - 3.0), &*b, 1.25, None);
        dc.DrawLine(Vector2::new(cx - 2.0, cy - 4.8), Vector2::new(cx + 2.0, cy - 4.8), &*b, 1.2, None);
        // Bucket
        stroke_rounded(dc, rect(cx - 3.8, cy - 2.6, cx + 3.8, cy + 5.0), 1.3, color, 1.2);
        dc.DrawLine(Vector2::new(cx - 1.3, cy - 0.5), Vector2::new(cx - 1.3, cy + 3.0), &*b, 0.95, None);
        dc.DrawLine(Vector2::new(cx + 1.3, cy - 0.5), Vector2::new(cx + 1.3, cy + 3.0), &*b, 0.95, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_plus(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx - 4.5, cy), Vector2::new(cx + 4.5, cy), &*b, 1.45, None);
        dc.DrawLine(Vector2::new(cx, cy - 4.5), Vector2::new(cx, cy + 4.5), &*b, 1.45, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_arrow_up(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx, cy - 4.5), Vector2::new(cx, cy + 4.5), &*b, 1.6, None);
        dc.DrawLine(Vector2::new(cx - 3.6, cy - 0.8), Vector2::new(cx, cy - 4.5), &*b, 1.6, None);
        dc.DrawLine(Vector2::new(cx + 3.6, cy - 0.8), Vector2::new(cx, cy - 4.5), &*b, 1.6, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_history(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &*b,
            1.2,
            None,
        );
        dc.DrawLine(Vector2::new(cx, cy - 2.6), Vector2::new(cx, cy + 0.4), &*b, 1.2, None);
        dc.DrawLine(Vector2::new(cx, cy + 0.4), Vector2::new(cx + 2.2, cy + 1.6), &*b, 1.2, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_ocr(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        // Minimal scan viewfinder corners + T stroke
        for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let x0 = cx + sx * 4.8;
            let y0 = cy + sy * 4.2;
            dc.DrawLine(Vector2::new(x0, y0), Vector2::new(x0 - sx * 2.2, y0), &*b, 1.15, None);
            dc.DrawLine(Vector2::new(x0, y0), Vector2::new(x0, y0 - sy * 2.0), &*b, 1.15, None);
        }
        dc.DrawLine(Vector2::new(cx - 2.2, cy - 1.8), Vector2::new(cx + 2.2, cy - 1.8), &*b, 1.15, None);
        dc.DrawLine(Vector2::new(cx, cy - 1.8), Vector2::new(cx, cy + 2.2), &*b, 1.15, None);
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_copy(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT { rect: rect(cx - 4.0, cy - 4.5, cx + 1.5, cy + 2.0), radiusX: 1.2, radiusY: 1.2 },
            &*b,
            1.1,
            None,
        );
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT { rect: rect(cx - 1.5, cy - 2.0, cx + 4.0, cy + 4.5), radiusX: 1.2, radiusY: 1.2 },
            &*b,
            1.1,
            None,
        );
    }
}

pub(in crate::render::ui) unsafe fn draw_vector_wand(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 4.0), Vector2::new(cx + 3.0, cy - 3.0), &*b, 1.5, None);
        dc.DrawLine(Vector2::new(cx + 2.5, cy - 5.2), Vector2::new(cx + 2.5, cy - 1.2), &*b, 1.1, None);
        dc.DrawLine(Vector2::new(cx + 0.5, cy - 3.2), Vector2::new(cx + 4.5, cy - 3.2), &*b, 1.1, None);
    }
}


/// Draws a crisp squircle app icon/avatar badge for notification toasts and inbox cards.
pub(in crate::render::ui) unsafe fn draw_notif_app_avatar(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app_name: &str,
    is_call: bool,
    brand_rgb: (u8, u8, u8),
    r: D2D_RECT_F,
    alpha: f32,
) {
    let w = (r.right - r.left).max(16.0);
    let h = (r.bottom - r.top).max(16.0);
    let rad = (w.min(h) * 0.32).clamp(6.0, 11.0);
    let (br, bg, bb) = if is_call { (52, 211, 153) } else { brand_rgb };
    fill_rounded(dc, r, rad, rgba(br, bg, bb, 0.22 * alpha));

    let fg = rgba(
        (br as f32 * 0.62 + 255.0 * 0.38).round() as u8,
        (bg as f32 * 0.62 + 255.0 * 0.38).round() as u8,
        (bb as f32 * 0.62 + 255.0 * 0.38).round() as u8,
        0.98 * alpha,
    );
    let cx = (r.left + r.right) * 0.5;
    let cy = (r.top + r.bottom) * 0.5;
    let low = app_name.trim().to_ascii_lowercase();

    if is_call {
        if let Some(pbr) = solid_brush(dc, fg) {
            dc.DrawLine(Vector2::new(cx - 4.5, cy - 4.0), Vector2::new(cx - 2.0, cy - 1.5), &*pbr, 1.8, None);
            dc.DrawLine(Vector2::new(cx - 2.0, cy - 1.5), Vector2::new(cx + 1.5, cy + 2.0), &*pbr, 2.0, None);
            dc.DrawLine(Vector2::new(cx + 1.5, cy + 2.0), Vector2::new(cx + 4.0, cy + 4.5), &*pbr, 1.8, None);
        }
    } else if low.contains("mail") || low.contains("gmail") || low.contains("outlook") {
        let er = rect(cx - 6.0, cy - 4.2, cx + 6.0, cy + 4.2);
        stroke_rounded(dc, er, 1.8, fg, 1.4);
        if let Some(ebr) = solid_brush(dc, fg) {
            dc.DrawLine(Vector2::new(er.left + 1.0, er.top + 1.0), Vector2::new(cx, cy + 0.6), &*ebr, 1.3, None);
            dc.DrawLine(Vector2::new(er.right - 1.0, er.top + 1.0), Vector2::new(cx, cy + 0.6), &*ebr, 1.3, None);
        }
    } else {
        let initial_ch = app_name
            .trim()
            .chars()
            .find(|c| c.is_alphanumeric())
            .unwrap_or('N')
            .to_ascii_uppercase();
        let mut ch_buf = [0u8; 4];
        let initial = initial_ch.encode_utf8(&mut ch_buf);
        let _ = gpu.styles.bold.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
        let _ = gpu.styles.bold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        let _ = gpu.styles.bold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = gpu.styles.bold.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        with_utf16_buf(initial, |w_u16| {
            if let Some(tbr) = solid_brush(dc, fg) {
                dc.DrawText(
                    w_u16,
                    &gpu.styles.bold,
                    &r,
                    &*tbr,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render::ui) enum EmptyStateKind {
    ShelfFiles,
    ShelfClipboard,
    ShelfPhone,
    ShelfNotes,
    NotifInbox,
    AiHistory,
    Calendar,
    WidgetsEmpty,
}

/// Renders a crisp OLED vector illustration + concise title & 1-line hint inside empty views.
#[allow(clippy::too_many_arguments)]
pub(in crate::render::ui) unsafe fn draw_empty_state(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    area: D2D_RECT_F,
    kind: EmptyStateKind,
    title: &str,
    hint: &str,
    acc_rgb: (f32, f32, f32),
    fade: f32,
) {
    if fade <= 0.02 {
        return;
    }
    let w = area.right - area.left;
    let h = area.bottom - area.top;
    let compact = h < 110.0 || w < 180.0;
    let cx = (area.left + area.right) * 0.5;
    let icon_cy = if compact {
        area.top + (h * 0.30).max(18.0)
    } else {
        area.top + (h * 0.36).max(26.0)
    };
    let badge_r = if compact { 14.0 } else { 19.0 };
    let badge_rect = rect(cx - badge_r, icon_cy - badge_r, cx + badge_r, icon_cy + badge_r);
    let badge_rad = if compact { 10.0 } else { 13.0 };
    fill_rounded(
        dc,
        badge_rect,
        badge_rad,
        rgba(22, 22, 26, 0.92 * fade),
    );
    stroke_rounded(
        dc,
        badge_rect,
        badge_rad,
        rgba(255, 255, 255, 0.08 * fade),
        0.9,
    );
    let icon_col = rgba_f(acc_rgb.0, acc_rgb.1, acc_rgb.2, 0.86 * fade);
    let ss_opt = sf_round_stroke_style(dc);
    let ss = ss_opt.as_ref();
    let br = solid_brush(dc, icon_col);

    match kind {
        EmptyStateKind::ShelfFiles => {
            stroke_rounded(dc, rect(cx - 8.0, icon_cy - 5.5, cx + 8.0, icon_cy + 6.5), 2.5, icon_col, 1.4);
            if let Some(ref b) = br {
                dc.DrawLine(Vector2::new(cx - 8.0, icon_cy - 2.0), Vector2::new(cx - 1.5, icon_cy - 2.0), &**b, 1.4, ss);
            }
        }
        EmptyStateKind::ShelfClipboard => {
            stroke_rounded(dc, rect(cx - 6.5, icon_cy - 7.5, cx + 6.5, icon_cy + 8.0), 2.2, icon_col, 1.4);
            fill_rounded(dc, rect(cx - 3.2, icon_cy - 9.2, cx + 3.2, icon_cy - 6.2), 1.4, icon_col);
        }
        EmptyStateKind::ShelfPhone => {
            stroke_rounded(dc, rect(cx - 5.2, icon_cy - 8.5, cx + 5.2, icon_cy + 8.5), 2.6, icon_col, 1.4);
            if let Some(ref b) = br {
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, icon_cy + 5.4), radiusX: 1.2, radiusY: 1.2 }, &**b);
            }
        }
        EmptyStateKind::ShelfNotes => {
            stroke_rounded(dc, rect(cx - 6.8, icon_cy - 7.8, cx + 6.8, icon_cy + 7.8), 2.2, icon_col, 1.35);
            if let Some(ref b) = br {
                dc.DrawLine(Vector2::new(cx - 3.8, icon_cy - 2.5), Vector2::new(cx + 3.8, icon_cy - 2.5), &**b, 1.2, ss);
                dc.DrawLine(Vector2::new(cx - 3.8, icon_cy + 1.5), Vector2::new(cx + 2.5, icon_cy + 1.5), &**b, 1.2, ss);
            }
        }
        EmptyStateKind::NotifInbox => {
            draw_vector_bell(dc, cx, icon_cy, icon_col);
        }
        EmptyStateKind::AiHistory => {
            stroke_rounded(dc, rect(cx - 8.0, icon_cy - 6.5, cx + 8.0, icon_cy + 4.5), 4.0, icon_col, 1.4);
            if let Some(ref b) = br {
                dc.DrawLine(Vector2::new(cx - 3.0, icon_cy + 4.5), Vector2::new(cx - 6.0, icon_cy + 8.0), &**b, 1.3, ss);
            }
        }
        EmptyStateKind::Calendar => {
            stroke_rounded(dc, rect(cx - 7.5, icon_cy - 6.5, cx + 7.5, icon_cy + 7.5), 2.5, icon_col, 1.4);
            if let Some(ref b) = br {
                dc.DrawLine(Vector2::new(cx - 7.0, icon_cy - 2.2), Vector2::new(cx + 7.0, icon_cy - 2.2), &**b, 1.25, ss);
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, icon_cy + 2.5), radiusX: 1.5, radiusY: 1.5 }, &**b);
            }
        }
        EmptyStateKind::WidgetsEmpty => {
            for r_i in 0..2 {
                for c_i in 0..2 {
                    let bx = cx - 6.5 + c_i as f32 * 7.2;
                    let by = icon_cy - 6.5 + r_i as f32 * 7.2;
                    stroke_rounded(dc, rect(bx, by, bx + 5.8, by + 5.8), 1.6, icon_col, 1.3);
                }
            }
        }
    }

    let title_top = icon_cy + badge_r + if compact { 6.0 } else { 10.0 };
    draw_text_aligned(
        dc,
        if compact { &gpu.styles.small } else { &gpu.styles.bold },
        title,
        rect(area.left + 12.0, title_top, area.right - 12.0, title_top + 18.0),
        rgba(236, 238, 246, 0.88 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if !hint.trim().is_empty() && area.bottom > title_top + 22.0 {
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            hint,
            rect(area.left + 16.0, title_top + 18.0, area.right - 16.0, (title_top + 48.0).min(area.bottom)),
            rgba(155, 162, 176, 0.72 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            false,
        );
    }
}
