use super::*;


#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_floating_lyrics_styled(
    dwrite: &IDWriteFactory,
    dc: &ID2D1DeviceContext,
    f_body: &IDWriteTextFormat,
    f_pixel: &IDWriteTextFormat,
    tx_rect: D2D_RECT_F,
    cur_line: &str,
    prev_line: &str,
    style: FloatingLyricsStyle,
    lt: f32,
    line_prog: f32,
    anim_s: f32,
    fade: f32,
    accent: (f32, f32, f32),
) {
    draw_floating_lyrics_styled_opts(
        dwrite, dc, f_body, f_pixel, tx_rect, cur_line, prev_line, style, lt, line_prog, anim_s,
        fade, accent, true,
    );
}

/// Renders styled floating lyrics with optional smooth progressive Karaoke highlight sweep
/// (or static active highlight when `karaoke_sweep == false` in `UltraBatterySaver`).
#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_floating_lyrics_styled_opts(
    dwrite: &IDWriteFactory,
    dc: &ID2D1DeviceContext,
    f_body: &IDWriteTextFormat,
    f_pixel: &IDWriteTextFormat,
    tx_rect: D2D_RECT_F,
    cur_line: &str,
    prev_line: &str,
    style: FloatingLyricsStyle,
    lt: f32,
    line_prog: f32,
    anim_s: f32,
    fade: f32,
    accent: (f32, f32, f32),
    karaoke_sweep: bool,
) {
    let rtl = contains_arabic_rtl(cur_line);
    let align = if rtl {
        DWRITE_TEXT_ALIGNMENT_TRAILING
    } else {
        DWRITE_TEXT_ALIGNMENT_LEADING
    };
    let h = tx_rect.bottom - tx_rect.top;
    let draw_dir = |text: &str, r: D2D_RECT_F, col: D2D1_COLOR_F, fmt: &IDWriteTextFormat| {
        if contains_arabic_rtl(text) {
            draw_text_aligned_rtl(dc, fmt, text, r, col, align, true);
        } else {
            draw_text_aligned(dc, fmt, text, r, col, align, true);
        }
    };
    let draw_karaoke_text = |text: &str, r: D2D_RECT_F, base_alpha: f32| {
        if !karaoke_sweep {
            let hi_r = lerp(1.0, accent.0, 0.22);
            let hi_g = lerp(1.0, accent.1, 0.22);
            let hi_b = lerp(1.0, accent.2, 0.22);
            draw_dir(text, r, rgba_f(hi_r, hi_g, hi_b, base_alpha), f_body);
            return;
        }
        draw_dir(text, r, rgba(255, 255, 255, 0.36 * base_alpha), f_body);
        let max_w = (r.right - r.left).max(1.0);
        let line_w = measure_single_line_w(dwrite, f_body, text, h).min(max_w);
        let p = line_prog.clamp(0.0, 1.0);
        let feather = (line_w * 0.16).clamp(10.0, 26.0);
        let (x0, x1) = if contains_arabic_rtl(text) {
            let front = r.right - p * (line_w + feather);
            (front + feather, front)
        } else {
            let front = r.left + p * (line_w + feather);
            (front - feather, front)
        };
        let hi_r = lerp(1.0, accent.0, 0.24);
        let hi_g = lerp(1.0, accent.1, 0.24);
        let hi_b = lerp(1.0, accent.2, 0.24);
        if let Some(mask) = create_horizontal_alpha_mask(dc, &[(0.0, base_alpha), (1.0, 0.0)], x0, x1) {
            let mut lp = D2D1_LAYER_PARAMETERS1 {
                contentBounds: r,
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(Some(mask.into())),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&lp, None);
            std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
            draw_dir(text, r, rgba_f(hi_r, hi_g, hi_b, 1.0), f_body);
            dc.PopLayer();
        } else {
            let clip_r = if contains_arabic_rtl(text) {
                rect(r.right - line_w * p, r.top, r.right, r.bottom)
            } else {
                rect(r.left, r.top, r.left + line_w * p, r.bottom)
            };
            dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            draw_dir(text, r, rgba_f(hi_r, hi_g, hi_b, base_alpha), f_body);
            dc.PopAxisAlignedClip();
        }
    };

    if !karaoke_sweep {
        draw_karaoke_text(cur_line, tx_rect, 0.96 * fade);
        return;
    }

    match style {
        FloatingLyricsStyle::ClassicGlide => {
            if lt < 0.99 && !prev_line.is_empty() {
                let y_out = -14.0 * lt;
                draw_dir(
                    prev_line,
                    rect(tx_rect.left, tx_rect.top + y_out, tx_rect.right, tx_rect.bottom + y_out),
                    rgba(255, 255, 255, 0.92 * (1.0 - lt) * fade),
                    f_body,
                );
            }
            let y_in = 14.0 * (1.0 - lt);
            draw_karaoke_text(
                cur_line,
                rect(tx_rect.left, tx_rect.top + y_in, tx_rect.right, tx_rect.bottom + y_in),
                lt * fade,
            );
        }
        FloatingLyricsStyle::RetroArcadePixelPop => {
            if rtl {
                let u = (anim_s / 0.40).clamp(0.0, 1.0);
                let dy = if u < 0.34 {
                    lerp(12.0, -6.5, u / 0.34)
                } else if u < 0.62 {
                    lerp(-6.5, 0.0, (u - 0.34) / 0.28)
                } else {
                    0.0
                }
                .round();
                let shadow_r = rect(tx_rect.left + 1.5, tx_rect.top + dy + 1.5, tx_rect.right + 1.5, tx_rect.bottom + dy + 1.5);
                let main_r = rect(tx_rect.left, tx_rect.top + dy, tx_rect.right, tx_rect.bottom + dy);
                draw_text_aligned_rtl(dc, f_pixel, cur_line, shadow_r, rgba(0, 0, 0, 0.92 * fade), align, true);
                draw_text_aligned_rtl(dc, f_pixel, cur_line, main_r, rgba(255, 224, 92, 0.98 * fade), align, true);
                return;
            }
            let up = cur_line.to_ascii_uppercase();
            let words: Vec<&str> = up.split_whitespace().collect();
            if words.is_empty() {
                return;
            }
            let sp_w = measure_single_line_w(dwrite, f_pixel, " ", h).max(5.0);
            let mut x_cur = tx_rect.left;
            for (i, w) in words.iter().enumerate() {
                let w_adv = measure_single_line_w(dwrite, f_pixel, w, h);
                let start_s = i as f32 * 0.11;
                if anim_s >= start_s && x_cur < tx_rect.right {
                    let u = ((anim_s - start_s) / 0.44).clamp(0.0, 1.0);
                    // Rapid launch -> crisp ceiling bonk near top of pill -> bouncy recoil to center
                    let dy = if u < 0.30 {
                        lerp(8.5, -4.6, (u / 0.30).powf(0.75))
                    } else if u < 0.54 {
                        let k = (u - 0.30) / 0.24;
                        lerp(-4.6, 1.8, k)
                    } else if u < 0.78 {
                        let k = (u - 0.54) / 0.24;
                        lerp(1.8, 0.0, k)
                    } else {
                        0.0
                    }
                    .round();
                    let w_alpha = (u / 0.14).clamp(0.0, 1.0) * fade;

                    let is_impact = (0.26..0.66).contains(&u);
                    let w_col = if is_impact {
                        rgba(255, 214, 10, w_alpha)
                    } else {
                        rgba(255, 248, 224, 0.98 * w_alpha)
                    };
                    let s_r = rect(x_cur + 1.5, tx_rect.top + dy + 1.5, tx_rect.right + 1.5, tx_rect.bottom + dy + 1.5);
                    let m_r = rect(x_cur, tx_rect.top + dy, tx_rect.right, tx_rect.bottom + dy);
                    draw_text_aligned(dc, f_pixel, w, s_r, rgba(16, 12, 4, 0.94 * w_alpha), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    draw_text_aligned(dc, f_pixel, w, m_r, w_col, DWRITE_TEXT_ALIGNMENT_LEADING, true);

                    // Top-impact pixel spark burst (Mario question-block style!)
                    if u >= 0.27 && u < 0.94 {
                        let pt = ((u - 0.27) / 0.67).clamp(0.0, 1.0);
                        let impact_x = x_cur + (w_adv * 0.5).min(24.0);
                        let impact_y = tx_rect.top + 5.5;
                        const SPARK_DIRS: [(f32, f32); 6] = [
                            (-18.0, 4.0),
                            (-11.0, 9.0),
                            (-4.0, 11.0),
                            (5.0, 11.0),
                            (12.0, 8.5),
                            (19.0, 4.0),
                        ];
                        let spark_a = (1.0 - pt * pt) * fade;
                        for (si, &(vx, vy)) in SPARK_DIRS.iter().enumerate() {
                            let sx = (impact_x + vx * pt).round();
                            let sy = (impact_y + vy * pt + 12.0 * pt * pt).round();
                            let p_sz = if pt < 0.45 { 2.6 } else { 1.9 };
                            let scol = if (si + (u * 10.0) as usize) % 2 == 0 {
                                rgba(255, 224, 64, spark_a)
                            } else {
                                rgba(255, 255, 255, spark_a * 0.95)
                            };
                            if let Ok(br) = dc.CreateSolidColorBrush(&scol, None) {
                                dc.FillRectangle(&rect(sx, sy, sx + p_sz, sy + p_sz), &br);
                            }
                        }
                    }
                }
                x_cur += w_adv + sp_w;
            }
        }
        FloatingLyricsStyle::LeftToRightSweep => {
            if lt < 0.24 && !prev_line.is_empty() {
                draw_dir(
                    prev_line,
                    tx_rect,
                    rgba(255, 255, 255, 0.28 * (1.0 - lt / 0.24) * fade),
                    f_body,
                );
            }
            // Paced ~680-950ms directional wipe scaled naturally to line length
            let dur = (0.65 + cur_line.chars().count() as f32 * 0.008).clamp(0.68, 0.96);
            let raw_t = (anim_s / dur).clamp(0.0, 1.0);
            let sweep = 1.0 - (1.0 - raw_t) * (1.0 - raw_t);
            let line_w = measure_single_line_w(dwrite, f_body, cur_line, h).clamp(60.0, tx_rect.right - tx_rect.left);
            let feather = (line_w * 0.28).clamp(22.0, 52.0);
            let (x0, x1) = if rtl {
                let front = tx_rect.right - sweep * (line_w + feather);
                (front + feather, front)
            } else {
                let front = tx_rect.left + sweep * (line_w + feather);
                (front - feather, front)
            };
            if let Some(mask) = create_horizontal_alpha_mask(dc, &[(0.0, fade), (1.0, 0.0)], x0, x1) {
                let mut lp = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: tx_rect,
                    geometricMask: std::mem::ManuallyDrop::new(None),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: std::mem::ManuallyDrop::new(Some(mask.into())),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                dc.PushLayer(&lp, None);
                std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
                draw_dir(cur_line, tx_rect, rgba(255, 255, 255, 0.98), f_body);
                dc.PopLayer();
            } else {
                draw_dir(cur_line, tx_rect, rgba(255, 255, 255, 0.96 * sweep * fade), f_body);
            }
        }
        FloatingLyricsStyle::KaraokeSpotlightFill => {
            draw_karaoke_text(cur_line, tx_rect, fade);
        }
        FloatingLyricsStyle::BlurMaterialize => {
            if lt < 0.92 && !prev_line.is_empty() {
                let b = lt * 4.6;
                let ga = 0.22 * (1.0 - lt) * fade;
                for (dx, dy) in [(-b, 0.0), (b, 0.0), (0.0, -b * 0.75)] {
                    draw_dir(
                        prev_line,
                        rect(tx_rect.left + dx, tx_rect.top + dy, tx_rect.right + dx, tx_rect.bottom + dy),
                        rgba(255, 255, 255, ga),
                        f_body,
                    );
                }
            }
            let inv = (1.0 - lt).clamp(0.0, 1.0);
            if inv > 0.04 {
                let sp = inv * 5.8;
                let ga = 0.24 * inv * fade;
                for (dx, dy) in [(-sp, 0.0), (sp, 0.0), (0.0, -sp * 0.75), (0.0, sp * 0.75)] {
                    draw_dir(
                        cur_line,
                        rect(tx_rect.left + dx, tx_rect.top + dy, tx_rect.right + dx, tx_rect.bottom + dy),
                        rgba(255, 255, 255, ga),
                        f_body,
                    );
                }
            }
            draw_dir(
                cur_line,
                tx_rect,
                rgba(255, 255, 255, (0.24 + 0.74 * lt * lt) * fade),
                f_body,
            );
        }
        FloatingLyricsStyle::KineticWavePop => {
            if rtl {
                let p = (anim_s / 0.78).clamp(0.0, 1.0);
                let wave_y = (1.0 - p) * 11.0 - (p * std::f32::consts::PI).sin() * 2.8;
                draw_text_aligned_rtl(
                    dc,
                    f_body,
                    cur_line,
                    rect(tx_rect.left, tx_rect.top + wave_y, tx_rect.right, tx_rect.bottom + wave_y),
                    rgba(255, 255, 255, 0.96 * p * fade),
                    align,
                    true,
                );
                return;
            }
            let words: Vec<&str> = cur_line.split_whitespace().collect();
            if words.is_empty() {
                return;
            }
            let dur = (0.68 + words.len() as f32 * 0.045).clamp(0.72, 0.98);
            let p = (anim_s / dur).clamp(0.0, 1.0);
            let sp_w = measure_single_line_w(dwrite, f_body, " ", h).max(4.5);
            let mut x_cur = tx_rect.left;
            let count = words.len().max(1) as f32;
            for (i, w) in words.iter().enumerate() {
                let w_adv = measure_single_line_w(dwrite, f_body, w, h);
                let t0 = (i as f32 / count) * 0.62;
                let wt = ((p - t0) / 0.38).clamp(0.0, 1.0);
                if wt > 0.01 && x_cur < tx_rect.right {
                    let wy = (1.0 - wt) * 12.5 - (wt * std::f32::consts::PI).sin() * 3.4;
                    let r_w = rect(x_cur, tx_rect.top + wy, tx_rect.right, tx_rect.bottom + wy);
                    draw_text_aligned(dc, f_body, w, r_w, rgba(255, 255, 255, 0.98 * wt * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                }
                x_cur += w_adv + sp_w;
            }
        }
        FloatingLyricsStyle::AppleGlowCascade => {
            if lt < 0.20 && !prev_line.is_empty() {
                let y_out = -8.0 * (lt / 0.20);
                draw_dir(
                    prev_line,
                    rect(tx_rect.left, tx_rect.top + y_out, tx_rect.right, tx_rect.bottom + y_out),
                    rgba(255, 255, 255, 0.35 * (1.0 - lt / 0.20) * fade),
                    f_body,
                );
            }
            if rtl {
                let p = (anim_s / 0.72).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - p) * (1.0 - p);
                let dy = (1.0 - ease) * 5.0;
                draw_text_aligned_rtl(
                    dc,
                    f_body,
                    cur_line,
                    rect(tx_rect.left, tx_rect.top + dy, tx_rect.right, tx_rect.bottom + dy),
                    rgba(255, 255, 255, lerp(0.30, 0.98, ease) * fade),
                    align,
                    true,
                );
                return;
            }
            let words: Vec<&str> = cur_line.split_whitespace().collect();
            if words.is_empty() {
                return;
            }
            let dur = (0.64 + words.len() as f32 * 0.05).clamp(0.68, 0.98);
            let p = (anim_s / dur).clamp(0.0, 1.0);
            let sp_w = measure_single_line_w(dwrite, f_body, " ", h).max(4.5);
            let mut x_cur = tx_rect.left;
            let count = words.len().max(1) as f32;
            for (i, w) in words.iter().enumerate() {
                let w_adv = measure_single_line_w(dwrite, f_body, w, h);
                let t0 = (i as f32 / count) * 0.58;
                let wt = ((p - t0) / 0.42).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - wt).powi(3);
                if x_cur < tx_rect.right {
                    let dy = (1.0 - ease) * 4.2;
                    let crest = (wt * std::f32::consts::PI).sin() * 0.28;
                    let col = rgba_f(
                        lerp(1.0, accent.0, crest * 0.5),
                        lerp(1.0, accent.1, crest * 0.5),
                        lerp(1.0, accent.2, crest * 0.5),
                        lerp(0.24, 0.98, ease) * fade,
                    );
                    draw_text_aligned(
                        dc,
                        f_body,
                        w,
                        rect(x_cur, tx_rect.top + dy, tx_rect.right, tx_rect.bottom + dy),
                        col,
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                }
                x_cur += w_adv + sp_w;
            }
        }
        FloatingLyricsStyle::ElasticSpringRise => {
            if lt < 0.14 && !prev_line.is_empty() {
                let k = lt / 0.14;
                draw_dir(
                    prev_line,
                    rect(tx_rect.left, tx_rect.top - 13.0 * k, tx_rect.right, tx_rect.bottom - 13.0 * k),
                    rgba(255, 255, 255, 0.28 * (1.0 - k) * fade),
                    f_body,
                );
            }
            if rtl {
                let u = (anim_s / 0.58).clamp(0.0, 1.0);
                let dy = (1.0 - u) * 11.0 - (u * 2.2 * std::f32::consts::PI).sin() * 2.2 * (1.0 - u);
                draw_text_aligned_rtl(
                    dc,
                    f_body,
                    cur_line,
                    rect(tx_rect.left, tx_rect.top + dy, tx_rect.right, tx_rect.bottom + dy),
                    rgba(255, 255, 255, (u / 0.25).clamp(0.0, 1.0) * fade),
                    align,
                    true,
                );
                return;
            }
            let words: Vec<&str> = cur_line.split_whitespace().collect();
            if words.is_empty() {
                return;
            }
            let sp_w = measure_single_line_w(dwrite, f_body, " ", h).max(4.5);
            let mut x_cur = tx_rect.left;
            for (i, w) in words.iter().enumerate() {
                let w_adv = measure_single_line_w(dwrite, f_body, w, h);
                let start_s = i as f32 * 0.08;
                if anim_s >= start_s && x_cur < tx_rect.right {
                    let u = ((anim_s - start_s) / 0.46).clamp(0.0, 1.0);
                    let spring_dy = if u < 0.45 {
                        lerp(13.0, -2.6, u / 0.45)
                    } else if u < 0.78 {
                        lerp(-2.6, 0.8, (u - 0.45) / 0.33)
                    } else {
                        lerp(0.8, 0.0, (u - 0.78) / 0.22)
                    };
                    let wa = (u / 0.18).clamp(0.0, 1.0) * fade;
                    draw_text_aligned(
                        dc,
                        f_body,
                        w,
                        rect(x_cur, tx_rect.top + spring_dy, tx_rect.right, tx_rect.bottom + spring_dy),
                        rgba(255, 255, 255, 0.98 * wa),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                }
                x_cur += w_adv + sp_w;
            }
        }
        FloatingLyricsStyle::CrispTypewriterReveal => {
            let chars: Vec<char> = cur_line.chars().collect();
            let total_c = chars.len().max(1);
            let dur = (0.48 + total_c as f32 * 0.011).clamp(0.48, 0.88);
            let p = (anim_s / dur).clamp(0.0, 1.0);
            let shown_c = ((p * total_c as f32).ceil() as usize).clamp(1, total_c);
            let slice_str: String = chars[..shown_c].iter().collect();
            draw_dir(&slice_str, tx_rect, rgba(255, 255, 255, 0.98 * fade), f_body);
            if p < 0.98 {
                let w_shown = measure_single_line_w(dwrite, f_body, &slice_str, h);
                let caret_x = if rtl {
                    (tx_rect.right - w_shown - 3.0).max(tx_rect.left)
                } else {
                    (tx_rect.left + w_shown + 2.5).min(tx_rect.right - 3.0)
                };
                let cy = (tx_rect.top + tx_rect.bottom) * 0.5;
                let ca = (1.0 - p).clamp(0.35, 1.0) * fade;
                fill_rounded(dc, rect(caret_x, cy - 6.5, caret_x + 2.0, cy + 6.5), 1.0, rgba(255, 255, 255, ca));
            }
        }
        FloatingLyricsStyle::BeatSpotlightPulse => {
            if rtl {
                let focus_a = (0.55 + 0.45 * (line_prog * std::f32::consts::PI).sin()) * fade;
                draw_text_aligned_rtl(dc, f_body, cur_line, tx_rect, rgba(255, 255, 255, focus_a), align, true);
                return;
            }
            let words: Vec<&str> = cur_line.split_whitespace().collect();
            if words.is_empty() {
                return;
            }
            let sp_w = measure_single_line_w(dwrite, f_body, " ", h).max(4.5);
            let count = words.len();
            let focal = line_prog.clamp(0.0, 1.0) * (count.saturating_sub(1) as f32);
            let mut x_cur = tx_rect.left;
            for (i, w) in words.iter().enumerate() {
                let w_adv = measure_single_line_w(dwrite, f_body, w, h);
                let dist = (i as f32 - focal).abs();
                let spot = (-dist * dist * 0.95).exp().clamp(0.0, 1.0);
                if x_cur < tx_rect.right {
                    let dy = -spot * 1.8;
                    let col = rgba_f(
                        lerp(1.0, accent.0, spot * 0.25),
                        lerp(1.0, accent.1, spot * 0.25),
                        lerp(1.0, accent.2, spot * 0.25),
                        lerp(0.36, 0.99, spot) * fade,
                    );
                    draw_text_aligned(
                        dc,
                        f_body,
                        w,
                        rect(x_cur, tx_rect.top + dy, tx_rect.right, tx_rect.bottom + dy),
                        col,
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                }
                x_cur += w_adv + sp_w;
            }
        }
    }
}


pub(in crate::render::ui) unsafe fn draw_split_activity_bubble(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    main_right_px: f32,
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
    brad: f32,
    split_t: f32,
    vis: f32,
    activity: LiveActivity,
) {
    // Fluid neck bridge while separating (split_t in 0.04..0.62)
    let ts = resolve_theme_spec(app);
    if split_t > 0.04 && split_t < 0.62 {
        let neck_a = ((0.62 - split_t) / 0.58) * vis;
        let nx0 = (main_right_px - 4.0).min(bx + 2.0);
        let nx1 = bx + bw * 0.3;
        let nh = bh * 0.44 * (1.0 - split_t * 0.8);
        let ny = by + (bh - nh) * 0.5;
        fill_rounded(
            dc,
            rect(nx0, ny, nx1, ny + nh),
            nh * 0.5,
            rgba(ts.bg_rgb[0], ts.bg_rgb[1], ts.bg_rgb[2], neck_a),
        );
    }

    let exp = app.side_split.expand_t.value.clamp(0.0, 1.0);
    let draw_w = bw + lerp(0.0, 6.0 * sc, exp);
    let draw_x = bx;
    app.side_split.base_bounds_dip = Some((draw_x, by, draw_x + draw_w, by + bh));
    let icx = draw_x + draw_w * 0.5;
    let icy = by + bh * 0.5;
    let split_fade = vis * split_t;
    let bouncy_border = app.config.bouncy_animations_enabled
        && app.config.motion_preset != MotionPreset::ReducedMotion;
    let deform = if bouncy_border {
        ElasticNotchDeform {
            anchor_x: app.side_split.edge_anchor.0,
            anchor_y: app.side_split.edge_anchor.1,
            vec_x: app.side_split.edge_bulge_x.value,
            vec_y: app.side_split.edge_bulge_y.value,
            sigma: 22.0 * sc,
            ripple_anchor_x: icx,
            ripple_anchor_y: icy,
            ripple_amp: 0.0,
            ripple_phase: 0.0,
        }
    } else {
        ElasticNotchDeform::default()
    };
    let accent = match activity {
        LiveActivity::ProcessActive => (0.51, 0.55, 0.97),
        LiveActivity::FocusSoundPlaying => (0.20, 0.83, 0.60),
        LiveActivity::WebcamActive => (0.19, 0.82, 0.35),
        LiveActivity::VoiceRecording => (0.96, 0.25, 0.37),
        LiveActivity::MediaPlaying => harmonized_accent(app),
    };
    crate::render::ui::side_islands::draw_side_island_chrome(
        gpu,
        dc,
        icx,
        by,
        draw_w,
        bh,
        brad,
        deform,
        split_fade,
        exp,
        app.config.specular_rim_intensity.clamp(0.0, 2.0),
        app.spinner_radians * 0.65,
        accent,
    );

    let fade = split_fade;
    let b_cx = icx;
    let b_cy = icy;
    let target_page = match activity {
        LiveActivity::ProcessActive => {
            draw_mini_spinner(dc, bx + 13.0, b_cy, 4.5, app.spinner_radians, rgba(129, 140, 248, fade));
            let lbl = match app.process_monitor.active.map(|a| a.0) {
                Some(crate::widgets::process_monitor::TrackedProcKind::Agy) => "agy",
                Some(crate::widgets::process_monitor::TrackedProcKind::CargoBuild) => "cargo",
                None => "done",
            };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                lbl,
                rect(bx + 20.0, by, bx + bw - 6.0, by + bh),
                rgba(224, 231, 255, fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            CarouselPage::Ai
        }
        LiveActivity::FocusSoundPlaying => {
            draw_vector_headphones(dc, b_cx, b_cy, rgba(167, 243, 208, fade));
            CarouselPage::Focus
        }
        LiveActivity::WebcamActive => {
            fill_rounded(dc, rect(b_cx - 4.0, b_cy - 4.0, b_cx + 4.0, b_cy + 4.0), 4.0, rgba(48, 209, 88, fade));
            CarouselPage::Mirror
        }
        LiveActivity::VoiceRecording => {
            fill_rounded(dc, rect(b_cx - 4.0, b_cy - 4.0, b_cx + 4.0, b_cy + 4.0), 4.0, rgba(244, 63, 94, fade));
            CarouselPage::Ai
        }
        LiveActivity::MediaPlaying => {
            let (acc_r, acc_g, acc_b) = harmonized_accent(app);
            draw_mini_spectrum_styled(
                dc,
                &app.spectrum,
                b_cx - 9.0,
                b_cy + 5.0,
                true,
                app.config.visualizer_style,
                app.phase_radians as f32,
                app.is_ultra_battery_saver()
                    || app.config.motion_preset == MotionPreset::ReducedMotion,
                rgba_f(acc_r, acc_g, acc_b, fade),
                fade,
            );
            CarouselPage::Music
        }
    };

    // Hit target in logical coordinates (split_bubble is in physical DIPs matching canvas center)
    let log_x = cx + (bx - cx) / sc;
    let log_y = (by - app.notch_top_y_dip) / sc;
    let log_w = bw / sc;
    let log_h = bh / sc;
    push_hit(app, cx, sc, log_x, log_y, log_w, log_h, UiAction::ExpandTo(target_page));
}

pub(in crate::render::ui) fn notif_app_brand_rgb(app_name: &str) -> (u8, u8, u8) {
    let low = app_name.trim().to_ascii_lowercase();
    if low.contains("whatsapp") {
        (37, 211, 102)
    } else if low.contains("telegram") {
        (56, 189, 248)
    } else if low.contains("discord") {
        (99, 102, 241)
    } else if low.contains("messenger") {
        (0, 132, 255)
    } else if low.contains("instagram") {
        (236, 72, 153)
    } else if low.contains("slack") {
        (168, 85, 247)
    } else if low.contains("gmail") || low.contains("mail") || low.contains("outlook") {
        (239, 68, 68)
    } else if low.contains("teams") {
        (99, 102, 241)
    } else if low.contains("spotify") {
        (29, 185, 84)
    } else if low.contains("twitter") || low == "x" {
        (56, 189, 248)
    } else {
        (59, 130, 246)
    }
}

