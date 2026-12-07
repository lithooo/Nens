#![allow(unused_imports, dead_code)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D_RECT_F,
};
use windows_core::Interface;
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DeviceContext, ID2D1Factory1, ID2D1LinearGradientBrush, ID2D1RenderTarget,
    ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_WEIGHT_BOLD, DWRITE_HIT_TEST_METRICS,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_READING_DIRECTION_LEFT_TO_RIGHT,
    DWRITE_READING_DIRECTION_RIGHT_TO_LEFT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows_numerics::{Matrix3x2, Vector2};

use crate::app::{
    action_control_id, get_tick_ms, AppState, CarouselPage, FocusTimerMode, FocusedField,
    HitTarget, HudKind, LightboxTarget, LiveActivity, NotchLifecycle, PhoneContinuityBanner,
    PillContentKey, ShelfMode, UiAction, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W,
};
use crate::config::{
    AccentColorMode, AiMode, FloatingLyricsStyle, FocusSoundKind, MascotExpression, MediaBgMode,
    MediaBgPreset, MotionPreset, NotchShapeMode, RecFormat, RecFps, RecResolution, RecTarget,
};
use crate::widgets::phone_drop::{friendly_phone_display_name, PhoneConnectionRoute};
use crate::logger;
use crate::render::geometry::{create_squircle_rect_path, rgba, rgba_f, ElasticNotchDeform};
use crate::render::gpu::GpuRenderer;
use crate::render::markdown::{
    contains_arabic_rtl, parse_inline_styles, parse_markdown_blocks, MdBlock,
};
use crate::util::spring::lerp;
use crate::widgets::clipboard_history::{ClipboardPayload, SmartClipKind};
use crate::widgets::gemini_live::LiveConnectionState;
use crate::widgets::hud_monitors::DeviceKind;
use crate::widgets::lyrics::LyricsState;
use crate::widgets::media_preview::{classify_preview_path, format_time_secs, PreviewKind};
use crate::widgets::prayer::{
    format_gregorian_short, gregorian_to_hijri, localize_city_ar, qibla_bearing, qibla_dir_ar,
    to_arabic_digits, PrayerEntry, PrayerKind,
};
use crate::win32::settings_window::SettingsSection;

use super::*;

unsafe fn draw_focus_sound_icon(
    dc: &ID2D1DeviceContext,
    kind: FocusSoundKind,
    cx: f32,
    cy: f32,
    col: D2D1_COLOR_F,
) {
    let Ok(br) = dc.CreateSolidColorBrush(&col, None) else {
        return;
    };
    match kind {
        FocusSoundKind::RainLight | FocusSoundKind::RainHeavy | FocusSoundKind::RainIndoor | FocusSoundKind::RainForest => {
            // Slanted raindrop strokes
            dc.DrawLine(Vector2::new(cx - 2.5, cy - 3.5), Vector2::new(cx - 4.0, cy + 1.5), &br, 1.3, None);
            dc.DrawLine(Vector2::new(cx + 0.5, cy - 3.0), Vector2::new(cx - 1.0, cy + 3.5), &br, 1.4, None);
            dc.DrawLine(Vector2::new(cx + 3.5, cy - 3.5), Vector2::new(cx + 2.0, cy + 1.5), &br, 1.3, None);
        }
        FocusSoundKind::Fireplace => {
            // Warm flame triangle/teardrop
            dc.DrawLine(Vector2::new(cx, cy - 4.5), Vector2::new(cx - 3.5, cy + 2.5), &br, 1.4, None);
            dc.DrawLine(Vector2::new(cx, cy - 4.5), Vector2::new(cx + 3.5, cy + 2.5), &br, 1.4, None);
            dc.DrawLine(Vector2::new(cx - 3.5, cy + 2.5), Vector2::new(cx + 3.5, cy + 2.5), &br, 1.4, None);
        }
        FocusSoundKind::Thunder => {
            // Lightning bolt
            dc.DrawLine(Vector2::new(cx + 1.5, cy - 4.5), Vector2::new(cx - 2.0, cy + 0.5), &br, 1.5, None);
            dc.DrawLine(Vector2::new(cx - 2.0, cy + 0.5), Vector2::new(cx + 1.8, cy + 0.5), &br, 1.5, None);
            dc.DrawLine(Vector2::new(cx + 1.8, cy + 0.5), Vector2::new(cx - 1.5, cy + 4.8), &br, 1.5, None);
        }
        FocusSoundKind::Cafe => {
            // Coffee cup + handle
            dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx - 4.0, cy - 2.0, cx + 3.0, cy + 4.0), radiusX: 1.5, radiusY: 1.5 }, &br, 1.3, None);
            dc.DrawLine(Vector2::new(cx - 1.5, cy - 4.5), Vector2::new(cx - 1.5, cy - 3.0), &br, 1.1, None);
            dc.DrawLine(Vector2::new(cx + 1.0, cy - 4.5), Vector2::new(cx + 1.0, cy - 3.0), &br, 1.1, None);
        }
        FocusSoundKind::Ocean => {
            // Wave chevrons
            dc.DrawLine(Vector2::new(cx - 4.5, cy - 1.0), Vector2::new(cx - 1.5, cy - 3.0), &br, 1.3, None);
            dc.DrawLine(Vector2::new(cx - 1.5, cy - 3.0), Vector2::new(cx + 1.5, cy - 1.0), &br, 1.3, None);
            dc.DrawLine(Vector2::new(cx + 1.5, cy - 1.0), Vector2::new(cx + 4.5, cy - 3.0), &br, 1.3, None);
            dc.DrawLine(Vector2::new(cx - 4.5, cy + 2.8), Vector2::new(cx - 1.5, cy + 0.8), &br, 1.3, None);
            dc.DrawLine(Vector2::new(cx - 1.5, cy + 0.8), Vector2::new(cx + 1.5, cy + 2.8), &br, 1.3, None);
            dc.DrawLine(Vector2::new(cx + 1.5, cy + 2.8), Vector2::new(cx + 4.5, cy + 0.8), &br, 1.3, None);
        }
        FocusSoundKind::Wind => {
            // Smooth wind streamlines
            dc.DrawLine(Vector2::new(cx - 4.5, cy - 2.0), Vector2::new(cx + 4.0, cy - 2.0), &br, 1.3, None);
            dc.DrawLine(Vector2::new(cx - 3.5, cy + 1.5), Vector2::new(cx + 4.5, cy + 1.5), &br, 1.3, None);
        }
    }
}

pub(super) unsafe fn draw_page_focus(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y_in: f32,
    w: f32,
    _h: f32,
    fade: f32,
    interactive: bool,
) {
    let acc = harmonized_accent(app);
    let (acc_r, acc_g, acc_b) = acc;
    let base_tx = notch_base_tx(app, cx, sc);
    let bar_h = 26.0;

    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        "Focus",
        rect(x, y_in + 2.0, x + 56.0, y_in + 2.0 + bar_h),
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let focus_playing = app.focus_sounds.is_playing();
    let deep_on = app.deep_focus_active;
    let deep_w = if deep_on { 86.0 } else { 82.0 };
    let fbadge_w = if focus_playing { 76.0 } else { 64.0 };
    let deep_r = rect(x + w - deep_w, y_in + 3.0, x + w, y_in + bar_h + 1.0);
    let fbadge_r = rect(deep_r.left - 6.0 - fbadge_w, y_in + 3.0, deep_r.left - 6.0, y_in + bar_h + 1.0);
    let seg_r = rect(x + 56.0, y_in + 3.0, (fbadge_r.left - 8.0).min(x + 286.0), y_in + bar_h + 1.0);
    if seg_r.right - seg_r.left >= 120.0 {
        draw_ios_segmented_control_3(
            gpu,
            dc,
            app,
            cx,
            sc,
            seg_r,
            app.seg_focus_mode_t.value,
            (FocusTimerMode::Pomodoro.label(), UiAction::FocusSetMode(FocusTimerMode::Pomodoro)),
            (FocusTimerMode::Timer.label(), UiAction::FocusSetMode(FocusTimerMode::Timer)),
            (FocusTimerMode::Stopwatch.label(), UiAction::FocusSetMode(FocusTimerMode::Stopwatch)),
            fade,
            interactive,
        );
    }

    let (fh, _) = app.control_anim(action_control_id(&UiAction::FocusTogglePlayPause));
    fill_rounded(
        dc,
        fbadge_r,
        12.0,
        if focus_playing {
            rgba_f(acc_r, acc_g, acc_b, lerp(0.22, 0.34, fh) * fade)
        } else {
            rgba(18, 18, 20, lerp(0.88, 1.0, fh) * fade)
        },
    );
    let fbadge_lbl = if focus_playing { "♫ Pause" } else { "♫ Play" };
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        fbadge_lbl,
        fbadge_r,
        rgba(255, 255, 255, if focus_playing { 0.96 } else { 0.74 } * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(app, cx, sc, fbadge_r.left, fbadge_r.top, fbadge_w, 24.0, UiAction::FocusTogglePlayPause);
    }

    let (dh, _) = app.control_anim(action_control_id(&UiAction::FocusToggleDeepMode));
    fill_rounded(
        dc,
        deep_r,
        12.0,
        if deep_on {
            rgba(16, 185, 129, lerp(0.32, 0.46, dh) * fade)
        } else {
            rgba(18, 18, 20, lerp(0.88, 1.0, dh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        if deep_on { "Deep ON" } else { "Deep Focus" },
        deep_r,
        rgba(255, 255, 255, if deep_on { 0.98 } else { 0.84 } * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(app, cx, sc, deep_r.left, deep_r.top, deep_w, 24.0, UiAction::FocusToggleDeepMode);
    }

    let body_y = y_in + bar_h + 10.0;

    // 9 Icon-Equipped Matte Ambient Chips (Tap any combination to layer & mix simultaneously!)
    // =========================================================================
    let use_custom = app.config.focus_custom_audio_enabled
        && !app.config.focus_custom_audio_path.trim().is_empty();
    let col_gap = 6.0_f32;
    let row_gap = 5.0_f32;
    let tile_h = 22.0_f32;
    let wave_t = (app.spinner_radians * 0.65) % std::f32::consts::TAU;
    let active_mask = app.config.focus_mixer_active;
    let active_vols = app.config.focus_mixer_volumes;
    for (idx, preset) in FocusSoundKind::ALL.iter().enumerate() {
        let (row, col, row_cols) = if idx < 5 {
            (0usize, idx, 5usize)
        } else {
            (1usize, idx - 5, 4usize)
        };
        let tile_w = (w - col_gap * (row_cols as f32 - 1.0)) / row_cols as f32;
        let bx = x + col as f32 * (tile_w + col_gap);
        let by = body_y + row as f32 * (tile_h + row_gap);
        let br = rect(bx, by, bx + tile_w, by + tile_h);
        let sel = !use_custom && active_mask[preset.index()];
        let act = UiAction::ToggleFocusSoundMix(*preset);
        let (hov, prs) = app.control_anim(action_control_id(&act));
        let bcx = bx + tile_w * 0.5;
        let bcy = by + tile_h * 0.5;

        if sel && focus_playing {
            let r1 = wave_t / std::f32::consts::TAU;
            let r2 = (r1 + 0.5).fract();
            for rr in [r1, r2] {
                let rad_x = lerp(16.0, tile_w * 0.60, rr);
                let rad_y = lerp(8.0, 20.0, rr);
                let ra = (1.0 - rr) * 0.14 * fade;
                paint_radial_glow(dc, bcx, bcy, rad_x, rad_y, rgba_f(acc_r, acc_g, acc_b, ra));
            }
        }

        let aid = action_control_id(&act);
        dc.SetTransform(&(scale_around_point(bcx, bcy, button_tactile_scale_bounce(app, aid, hov, prs)) * base_tx));
        fill_rounded(
            dc,
            br,
            10.0,
            if sel && focus_playing {
                rgba_f(acc_r, acc_g, acc_b, 0.30 * fade)
            } else if sel {
                rgba(255, 255, 255, 0.14 * fade)
            } else {
                rgba(18, 18, 20, lerp(0.85, 1.0, hov) * fade)
            },
        );
        let icon_col = if sel {
            rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
        } else {
            rgba(186, 192, 206, lerp(0.65, 0.94, hov) * fade)
        };
        draw_focus_sound_icon(dc, *preset, bx + 13.0, bcy, icon_col);
        draw_text_aligned(
            dc,
            if sel { &gpu.styles.bold } else { &gpu.styles.caption },
            preset.label(),
            rect(bx + 22.0, by, bx + tile_w - 6.0, by + tile_h),
            rgba(255, 255, 255, if sel { 0.98 } else { lerp(0.70, 0.95, hov) } * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        if sel {
            fill_rounded(
                dc,
                rect(bx + tile_w - 9.0, bcy - 2.0, bx + tile_w - 5.0, bcy + 2.0),
                2.0,
                rgba(52, 211, 153, fade),
            );
        }
        dc.SetTransform(&base_tx);
        if interactive {
            push_hit(app, cx, sc, bx, by, tile_w, tile_h, act);
        }
    }

    // Active Layer Independent Horizontal Scrollable Mixer Strip (supports all 1..9 active channels cleanly)
    let mix_y = body_y + 52.0;
    let strip_t = app.focus_mixer_strip_t.value.clamp(0.0, 1.0);
    let active_layers: Vec<FocusSoundKind> = FocusSoundKind::ALL
        .iter()
        .copied()
        .filter(|k| active_mask[k.index()])
        .collect();
    if strip_t > 0.015 && !active_layers.is_empty() && !use_custom {
        let strip_h = 22.0;
        let strip_a = fade * strip_t;
        let card_w = 118.0_f32;
        let gap = 6.0_f32;
        let n_active = active_layers.len();
        let content_w = n_active as f32 * card_w + (n_active.saturating_sub(1) as f32) * gap;
        let mut chev_pad = if content_w > w { 18.0_f32 } else { 0.0_f32 };
        let vp_w = (w - chev_pad * 2.0).max(80.0);
        let max_scroll = (content_w - vp_w).max(0.0);
        if max_scroll <= 1.0 {
            chev_pad = 0.0;
        }
        app.focus_mixer_max_scroll_x = max_scroll;
        app.focus_mixer_scroll_x = app.focus_mixer_scroll_x.clamp(0.0, max_scroll);
        if interactive {
            app.focus_mixer_bounds_dip = Some(scale_bounds_dip(
                app.notch_top_y_dip,
                cx,
                sc,
                x,
                mix_y,
                x + w,
                mix_y + strip_h,
            ));
        }

        let vp_r = rect(x + chev_pad, mix_y, x + w - chev_pad, mix_y + strip_h);
        dc.PushAxisAlignedClip(&vp_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        for (li, kind) in active_layers.iter().enumerate() {
            let lx = vp_r.left + li as f32 * (card_w + gap) - app.focus_mixer_scroll_x;
            if lx + card_w < vp_r.left - 4.0 || lx > vp_r.right + 4.0 {
                continue;
            }
            let lr = rect(lx, mix_y, lx + card_w, mix_y + strip_h);
            let frac = active_vols[kind.index()].clamp(0.0, 1.0);
            fill_rounded(dc, lr, 9.5, rgba(18, 18, 22, strip_a));
            let fill_max_w = card_w - 22.0;
            let fw = (fill_max_w * frac).clamp(6.0, fill_max_w);
            fill_rounded(
                dc,
                rect(lx + 2.0, mix_y + 2.0, lx + 2.0 + fw, mix_y + strip_h - 2.0),
                7.5,
                rgba_f(acc_r, acc_g, acc_b, 0.30 * strip_a),
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                kind.label(),
                rect(lx + 7.0, mix_y, lx + card_w - 46.0, mix_y + strip_h),
                rgba(244, 244, 248, 0.94 * strip_a),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.caption,
                &format!("{}%", (frac * 100.0).round() as u32),
                rect(lx + card_w - 48.0, mix_y, lx + card_w - 20.0, mix_y + strip_h),
                rgba(203, 213, 225, 0.88 * strip_a),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
            let close_r = rect(lx + card_w - 18.0, mix_y + 2.0, lx + card_w - 2.0, mix_y + strip_h - 2.0);
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "×",
                close_r,
                rgba(161, 161, 175, 0.85 * strip_a),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive && strip_t > 0.45 {
                // Drag slider covers label/fill without overlapping '×' toggle-off button
                push_hit_focus_mix_vol(app, cx, sc, lx, mix_y, card_w - 20.0, strip_h, *kind);
                push_hit(app, cx, sc, close_r.left, mix_y, 18.0, strip_h, UiAction::ToggleFocusSoundMix(*kind));
            }
        }
        draw_horizontal_edge_fades(
            dc,
            vp_r.left,
            vp_r.top,
            vp_r.right - vp_r.left,
            strip_h,
            14.0,
            (0, 0, 0),
            strip_a,
            app.focus_mixer_scroll_x > 2.0,
            app.focus_mixer_scroll_x < max_scroll - 2.0,
        );
        dc.PopAxisAlignedClip();

        if max_scroll > 2.0 {
            let l_chev = rect(x, mix_y + 1.0, x + 15.0, mix_y + strip_h - 1.0);
            fill_rounded(dc, l_chev, 7.0, rgba(22, 22, 28, if app.focus_mixer_scroll_x > 2.0 { 0.92 } else { 0.40 } * strip_a));
            draw_text_aligned(dc, &gpu.styles.caption, "‹", l_chev, rgba(226, 232, 240, strip_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            let r_chev = rect(x + w - 15.0, mix_y + 1.0, x + w, mix_y + strip_h - 1.0);
            fill_rounded(dc, r_chev, 7.0, rgba(22, 22, 28, if app.focus_mixer_scroll_x < max_scroll - 2.0 { 0.92 } else { 0.40 } * strip_a));
            draw_text_aligned(dc, &gpu.styles.caption, "›", r_chev, rgba(226, 232, 240, strip_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive && strip_t > 0.45 {
                push_hit(app, cx, sc, l_chev.left, mix_y, 16.0, strip_h, UiAction::FocusMixerScroll(-1));
                push_hit(app, cx, sc, r_chev.left, mix_y, 16.0, strip_h, UiAction::FocusMixerScroll(1));
            }
        }
    } else {
        app.focus_mixer_max_scroll_x = 0.0;
        app.focus_mixer_bounds_dip = None;
        let has_cust = !app.config.focus_custom_audio_path.trim().is_empty();
        let cust_lbl = if has_cust { "♫ Custom Track Active — Tap to Toggle" } else { "Tap any sound above to layer & mix · Custom Track" };
        let cust_act = if has_cust { UiAction::FocusToggleCustomAudio } else { UiAction::FocusPickCustomAudio };
        fill_rounded(dc, rect(x, mix_y, x + w, mix_y + 21.0), 9.0, rgba(18, 18, 20, fade));
        draw_text_aligned(dc, &gpu.styles.caption, cust_lbl, rect(x + 10.0, mix_y, x + w - 10.0, mix_y + 21.0), rgba(180, 186, 200, 0.82 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if interactive {
            push_hit(app, cx, sc, x, mix_y, w, 21.0, cust_act);
        }
    }

    // Custom Saved Mixes Strip (+ Save + Presets + Quick Custom Track)
    let cust_y = body_y + 77.0;
    let save_mix_r = rect(x, cust_y, x + 58.0, cust_y + 21.0);
    fill_rounded(dc, save_mix_r, 9.0, rgba(26, 26, 32, fade));
    draw_text_aligned(dc, &gpu.styles.caption, "+ Save", save_mix_r, rgba(165, 180, 252, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    if interactive {
        push_hit(app, cx, sc, save_mix_r.left, cust_y, 58.0, 21.0, UiAction::SaveFocusCustomMix);
    }

    let browse_w = 56.0;
    let br_r = rect(x + w - browse_w, cust_y, x + w, cust_y + 21.0);
    fill_rounded(dc, br_r, 9.0, rgba(18, 18, 20, fade));
    draw_text_aligned(dc, &gpu.styles.caption, "♫ File", br_r, rgba(255, 255, 255, 0.78 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    if interactive {
        push_hit(app, cx, sc, br_r.left, cust_y, browse_w, 21.0, UiAction::FocusPickCustomAudio);
    }

    let mixes_snap = app.config.focus_custom_mixes.clone();
    let mut mx = save_mix_r.right + 6.0;
    let max_mx = br_r.left - 6.0;
    for mix in mixes_snap.iter().take(4) {
        let mw = (mix.name.chars().count() as f32 * 5.8 + 30.0).clamp(62.0, 126.0);
        if mx + mw > max_mx {
            break;
        }
        let mr = rect(mx, cust_y, mx + mw, cust_y + 21.0);
        let is_cur = mix.active == active_mask;
        fill_rounded(dc, mr, 9.0, if is_cur { rgba_f(acc_r, acc_g, acc_b, 0.24 * fade) } else { rgba(18, 18, 20, fade) });
        draw_text_aligned(dc, &gpu.styles.caption, &mix.name, rect(mx + 6.0, cust_y, mx + mw - 18.0, cust_y + 21.0), rgba(235, 238, 246, 0.92 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        let del_r = rect(mx + mw - 16.0, cust_y, mx + mw, cust_y + 21.0);
        draw_text_aligned(dc, &gpu.styles.caption, "×", del_r, rgba(161, 161, 175, 0.78 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if interactive {
            push_hit(app, cx, sc, mx, cust_y, mw - 16.0, 21.0, UiAction::ApplyFocusCustomMix(mix.name.clone()));
            push_hit(app, cx, sc, del_r.left, cust_y, 16.0, 21.0, UiAction::DeleteFocusCustomMix(mix.name.clone()));
        }
        mx += mw + 5.0;
    }

    // Smart Pomodoro / Quick Timer / Stopwatch Strip
    let pom_y = body_y + 104.0;
    let pom_h = 34.0;
    let pom_r = rect(x, pom_y, x + w, pom_y + pom_h);
    fill_rounded(dc, pom_r, 15.0, rgba(18, 18, 20, fade));
    draw_card_cursor_spotlight(dc, pom_r, 15.0, app, cx, sc, fade);

    match app.focus_timer_mode {
        FocusTimerMode::Pomodoro => {
            let denom_secs = if app.focus_is_break {
                (app.config.focus_break_mins.clamp(1, 60) * 60) as f32
            } else {
                app.focus_timer_total_secs.max(60) as f32
            };
            let ring_frac = (app.focus_timer_rem_secs / denom_secs).clamp(0.0, 1.0);
            let ring_cx = x + 19.0;
            let ring_cy = pom_y + pom_h * 0.5;
            let ring_col = if app.focus_is_break {
                rgba(56, 189, 248, 0.96 * fade)
            } else if app.focus_timer_running {
                rgba(52, 211, 153, 0.96 * fade)
            } else {
                rgba_f(acc_r, acc_g, acc_b, 0.90 * fade)
            };
            draw_circular_progress_ring(dc, ring_cx, ring_cy, 10.5, ring_frac, 2.3, ring_col, rgba(255, 255, 255, 0.14 * fade));

            let rem_s = app.focus_timer_rem_secs.ceil().max(0.0) as u32;
            let timer_str = format!("{:02}:{:02}", rem_s / 60, rem_s % 60);
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                109,
                &gpu.styles.bold,
                &timer_str,
                rect(x + 35.0, pom_y + 2.0, x + 90.0, pom_y + 20.0),
                if app.focus_timer_running { ring_col } else { rgba(255, 255, 255, 0.94 * fade) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            let today_str = AppState::today_date_string();
            let today_mins = if app.config.focus_stats_date == today_str { app.config.focus_today_secs / 60 } else { 0 };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &if app.focus_is_break { "BREAK".into() } else { format!("FOCUS · {}m", today_mins) },
                rect(x + 35.0, pom_y + 18.0, x + 96.0, pom_y + 32.0),
                rgba(255, 255, 255, 0.52 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            let mut px_c = x + 96.0;
            for mins in [15u32, 25, 45] {
                let act = UiAction::FocusTimerPreset(mins);
                let (mh, _) = app.control_anim(action_control_id(&act));
                let active_p = !app.focus_is_break && app.focus_timer_total_secs == mins * 60;
                let pr = rect(px_c, pom_y + 6.0, px_c + 34.0, pom_y + 28.0);
                fill_rounded(
                    dc,
                    pr,
                    10.0,
                    if active_p {
                        rgba_f(acc_r, acc_g, acc_b, 0.28 * fade)
                    } else {
                        rgba(255, 255, 255, lerp(0.05, 0.13, mh) * fade)
                    },
                );
                draw_text_aligned(dc, &gpu.styles.caption, &format!("{mins}m"), pr, rgba(255, 255, 255, if active_p { 0.98 } else { 0.72 } * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if interactive {
                    push_hit(app, cx, sc, pr.left, pr.top, 34.0, 22.0, act);
                }
                px_c += 37.0;
            }

            let auto_r = rect(px_c + 2.0, pom_y + 6.0, px_c + 42.0, pom_y + 28.0);
            let (ah, _) = app.control_anim(action_control_id(&UiAction::FocusToggleAutoCycle));
            fill_rounded(
                dc,
                auto_r,
                10.0,
                if app.config.focus_auto_cycle {
                    rgba(56, 189, 248, lerp(0.20, 0.34, ah) * fade)
                } else {
                    rgba(255, 255, 255, lerp(0.05, 0.12, ah) * fade)
                },
            );
            draw_text_aligned(dc, &gpu.styles.small, "Auto", auto_r, rgba(255, 255, 255, if app.config.focus_auto_cycle { 0.96 } else { 0.56 } * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, auto_r.left, auto_r.top, 40.0, 22.0, UiAction::FocusToggleAutoCycle);
            }

            let tog_r = rect(x + w - 114.0, pom_y + 6.0, x + w - 58.0, pom_y + 28.0);
            let (th, _) = app.control_anim(action_control_id(&UiAction::FocusTimerToggle));
            fill_rounded(
                dc,
                tog_r,
                10.0,
                if app.focus_timer_running {
                    rgba(251, 191, 36, lerp(0.22, 0.36, th) * fade)
                } else {
                    rgba(52, 211, 153, lerp(0.22, 0.36, th) * fade)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                if app.focus_timer_running { "Pause" } else { "Start" },
                tog_r,
                rgba(255, 255, 255, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive {
                push_hit(app, cx, sc, tog_r.left, tog_r.top, 56.0, 22.0, UiAction::FocusTimerToggle);
            }
            let rst_r = rect(x + w - 54.0, pom_y + 6.0, x + w - 6.0, pom_y + 28.0);
            let (rh, _) = app.control_anim(action_control_id(&UiAction::FocusTimerReset));
            fill_rounded(dc, rst_r, 10.0, rgba(255, 255, 255, lerp(0.06, 0.14, rh) * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "Reset", rst_r, rgba(255, 255, 255, 0.80 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, rst_r.left, rst_r.top, 48.0, 22.0, UiAction::FocusTimerReset);
            }
        }
        FocusTimerMode::Timer => {
            let denom = app.quick_timer_total_secs.max(60) as f32;
            let ring_frac = (app.quick_timer_rem_secs / denom).clamp(0.0, 1.0);
            let ring_col = if app.quick_timer_running {
                rgba(56, 189, 248, 0.96 * fade)
            } else {
                rgba_f(acc_r, acc_g, acc_b, 0.90 * fade)
            };
            draw_circular_progress_ring(dc, x + 19.0, pom_y + pom_h * 0.5, 10.5, ring_frac, 2.3, ring_col, rgba(255, 255, 255, 0.14 * fade));

            let rem_s = app.quick_timer_rem_secs.ceil().max(0.0) as u32;
            let timer_str = format!("{:02}:{:02}", rem_s / 60, rem_s % 60);
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                110,
                &gpu.styles.bold,
                &timer_str,
                rect(x + 35.0, pom_y + 2.0, x + 90.0, pom_y + 20.0),
                if app.quick_timer_running { ring_col } else { rgba(255, 255, 255, 0.94 * fade) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            draw_text_aligned(dc, &gpu.styles.small, "TIMER", rect(x + 35.0, pom_y + 18.0, x + 88.0, pom_y + 32.0), rgba(255, 255, 255, 0.52 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);

            let mut px_c = x + 88.0;
            for mins in [1u32, 5, 10, 15, 30] {
                if px_c + 30.0 > x + w - 166.0 {
                    break;
                }
                let act = UiAction::QuickTimerPreset(mins);
                let (mh, _) = app.control_anim(action_control_id(&act));
                let active_p = app.quick_timer_total_secs == mins * 60;
                let pr = rect(px_c, pom_y + 6.0, px_c + 29.0, pom_y + 28.0);
                fill_rounded(
                    dc,
                    pr,
                    9.0,
                    if active_p { rgba(56, 189, 248, 0.28 * fade) } else { rgba(255, 255, 255, lerp(0.05, 0.13, mh) * fade) },
                );
                draw_text_aligned(dc, &gpu.styles.small, &format!("{mins}m"), pr, rgba(255, 255, 255, if active_p { 0.98 } else { 0.72 } * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if interactive {
                    push_hit(app, cx, sc, pr.left, pr.top, 29.0, 22.0, act);
                }
                px_c += 32.0;
            }
            let m1_r = rect(x + w - 166.0, pom_y + 6.0, x + w - 142.0, pom_y + 28.0);
            let p1_r = rect(x + w - 140.0, pom_y + 6.0, x + w - 116.0, pom_y + 28.0);
            fill_rounded(dc, m1_r, 8.0, rgba(255, 255, 255, 0.08 * fade));
            fill_rounded(dc, p1_r, 8.0, rgba(255, 255, 255, 0.08 * fade));
            draw_text_aligned(dc, &gpu.styles.small, "-1", m1_r, rgba(226, 232, 240, 0.90 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            draw_text_aligned(dc, &gpu.styles.small, "+1", p1_r, rgba(226, 232, 240, 0.90 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, m1_r.left, m1_r.top, 24.0, 22.0, UiAction::QuickTimerNudge(-60));
                push_hit(app, cx, sc, p1_r.left, p1_r.top, 24.0, 22.0, UiAction::QuickTimerNudge(60));
            }

            let tog_r = rect(x + w - 112.0, pom_y + 6.0, x + w - 58.0, pom_y + 28.0);
            fill_rounded(
                dc,
                tog_r,
                10.0,
                if app.quick_timer_running { rgba(251, 191, 36, 0.30 * fade) } else { rgba(52, 211, 153, 0.30 * fade) },
            );
            draw_text_aligned(dc, &gpu.styles.caption, if app.quick_timer_running { "Pause" } else { "Start" }, tog_r, rgba(255, 255, 255, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, tog_r.left, tog_r.top, 54.0, 22.0, UiAction::QuickTimerToggle);
            }
            let rst_r = rect(x + w - 54.0, pom_y + 6.0, x + w - 6.0, pom_y + 28.0);
            fill_rounded(dc, rst_r, 10.0, rgba(255, 255, 255, 0.09 * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "Reset", rst_r, rgba(255, 255, 255, 0.82 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, rst_r.left, rst_r.top, 48.0, 22.0, UiAction::QuickTimerReset);
            }
        }
        FocusTimerMode::Stopwatch => {
            let sw_col = if app.stopwatch_running { rgba(52, 211, 153, 0.96 * fade) } else { rgba(148, 163, 184, 0.86 * fade) };
            stroke_rounded(dc, rect(x + 12.0, pom_y + 10.0, x + 26.0, pom_y + 24.0), 7.0, sw_col, 1.8);
            if app.stopwatch_running {
                fill_rounded(dc, rect(x + 16.5, pom_y + 14.5, x + 21.5, pom_y + 19.5), 2.5, sw_col);
            }
            let tenths = (app.stopwatch_elapsed_secs * 10.0).floor().max(0.0) as u32;
            let s = tenths / 10;
            let sw_str = format!("{:02}:{:02}.{}", s / 60, s % 60, tenths % 10);
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                111,
                &gpu.styles.bold,
                &sw_str,
                rect(x + 34.0, pom_y + 2.0, x + 104.0, pom_y + 20.0),
                if app.stopwatch_running { sw_col } else { rgba(255, 255, 255, 0.94 * fade) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            draw_text_aligned(dc, &gpu.styles.small, "STOPWATCH", rect(x + 34.0, pom_y + 18.0, x + 106.0, pom_y + 32.0), rgba(255, 255, 255, 0.52 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);

            let lap_summary = if app.stopwatch_laps.is_empty() {
                "Tap Lap to split".to_string()
            } else {
                app.stopwatch_laps
                    .iter()
                    .take(2)
                    .enumerate()
                    .map(|(li, v)| {
                        let lt = (*v * 10.0).floor().max(0.0) as u32;
                        let ls = lt / 10;
                        format!("L{} {:02}:{:02}.{}", app.stopwatch_laps.len() - li, ls / 60, ls % 60, lt % 10)
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &lap_summary,
                rect(x + 110.0, pom_y + 5.0, (x + w - 166.0).max(x + 116.0), pom_y + 29.0),
                rgba(186, 200, 224, 0.84 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            let lap_r = rect(x + w - 162.0, pom_y + 6.0, x + w - 116.0, pom_y + 28.0);
            fill_rounded(dc, lap_r, 10.0, rgba(56, 189, 248, 0.22 * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "Lap", lap_r, rgba(186, 230, 253, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, lap_r.left, lap_r.top, 46.0, 22.0, UiAction::StopwatchLap);
            }
            let tog_r = rect(x + w - 112.0, pom_y + 6.0, x + w - 58.0, pom_y + 28.0);
            fill_rounded(
                dc,
                tog_r,
                10.0,
                if app.stopwatch_running { rgba(251, 191, 36, 0.30 * fade) } else { rgba(52, 211, 153, 0.30 * fade) },
            );
            draw_text_aligned(dc, &gpu.styles.caption, if app.stopwatch_running { "Pause" } else { "Start" }, tog_r, rgba(255, 255, 255, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, tog_r.left, tog_r.top, 54.0, 22.0, UiAction::StopwatchToggle);
            }
            let rst_r = rect(x + w - 54.0, pom_y + 6.0, x + w - 6.0, pom_y + 28.0);
            fill_rounded(dc, rst_r, 10.0, rgba(255, 255, 255, 0.09 * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "Reset", rst_r, rgba(255, 255, 255, 0.82 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, rst_r.left, rst_r.top, 48.0, 22.0, UiAction::StopwatchReset);
            }
        }
    }

    // Tactile Rubber-Banding Master Focus Volume Bar
    let fvol_y = body_y + 148.0;
    draw_vector_speaker(dc, x + 12.0, fvol_y, false, rgba(255, 255, 255, 0.72 * fade));
    let rb = app.focus_vol_rubber_band;
    let vx = x + 30.0 + rb.min(0.0) * 12.0;
    let vw = (w - 86.0).max(120.0) + rb.abs() * 12.0;
    let vol_ratio = app.config.focus_sound_volume.clamp(0.0, 1.0);
    let bar_h = if app.dragging_focus_vol { 7.0 } else { 5.2 };
    fill_rounded(dc, rect(vx, fvol_y - bar_h * 0.5, vx + vw, fvol_y + bar_h * 0.5), bar_h * 0.5, rgba(255, 255, 255, 0.13 * fade));
    fill_rounded(dc, rect(vx, fvol_y - bar_h * 0.5, vx + (vw * vol_ratio + rb * 10.0).clamp(bar_h, vw), fvol_y + bar_h * 0.5), bar_h * 0.5, rgba_f(acc_r, acc_g, acc_b, 0.94 * fade));
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &format!("{}%", (vol_ratio * 100.0).round() as u32),
        rect(x + w - 48.0, fvol_y - 10.0, x + w, fvol_y + 10.0),
        rgba(255, 255, 255, 0.68 * fade),
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );
    if interactive {
        push_hit_focus_vol(app, cx, sc, x + 28.0, fvol_y - 12.0, (w - 82.0).max(120.0), 24.0, UiAction::FocusSetVolume(vol_ratio));
    }
}

