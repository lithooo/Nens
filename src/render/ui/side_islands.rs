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

pub(super) fn push_side_hit(app: &mut AppState, x: f32, y: f32, w: f32, h: f32, action: UiAction) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x,
        y,
        w,
        h,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[allow(clippy::too_many_arguments)]
pub(in crate::render::ui) unsafe fn draw_side_island_chrome(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    icx: f32,
    top: f32,
    w: f32,
    h: f32,
    rad: f32,
    deform: ElasticNotchDeform,
    vis: f32,
    exp: f32,
    rim_int: f32,
    sheen_phase: f32,
    accent: (f32, f32, f32),
) {
    paint_radial_glow(
        dc,
        icx,
        top + h * 0.55,
        w * 0.56,
        h * 0.58,
        rgba(0, 0, 0, 0.48 * vis),
    );
    if exp > 0.04 {
        paint_radial_glow(
            dc,
            icx,
            top + h * 0.5,
            w * 0.52,
            h * 0.52,
            rgba_f(accent.0, accent.1, accent.2, 0.16 * exp * vis),
        );
    }
    if let Some(geom) = gpu.floating_island_path_dip(icx, top, w, h, rad, deform, true) {
        if let Ok(bg) = dc.CreateSolidColorBrush(&rgba(0, 0, 0, 0.98 * vis), None) {
            dc.FillGeometry(&geom, &bg, None);
        }
    }
    // Animated OLED border & specular top-edge sheen matching main Notch
    if let Some(out) = gpu.floating_island_path_dip(icx, top, w, h, rad, deform, false) {
        let base_a = (0.14 + 0.18 * exp + 0.04 * sheen_phase.sin().abs()) * rim_int.max(0.45) * vis;
        if let Ok(rbr) = dc.CreateSolidColorBrush(
            &rgba_f(
                lerp(1.0, accent.0, 0.25 + 0.35 * exp),
                lerp(1.0, accent.1, 0.25 + 0.35 * exp),
                lerp(1.0, accent.2, 0.25 + 0.35 * exp),
                base_a,
            ),
            None,
        ) {
            dc.DrawGeometry(&out, &rbr, lerp(0.95, 1.25, exp), None);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_side_dynamic_islands(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    _center_x: f32,
    sc: f32,
    main_left_dip: f32,
    main_right_dip: f32,
    notch_top_y_dip: f32,
    closed_notch_h: f32,
    main_vis: f32,
    rim_int: f32,
) {
    let bouncy_border = app.config.bouncy_animations_enabled
        && app.config.motion_preset != MotionPreset::ReducedMotion;
    let now_tick = crate::app::get_tick_ms();
    let h = 34.0 * sc;
    let aligned_top = notch_top_y_dip + ((closed_notch_h - h) * 0.5).max(0.0);

    // 1. Recording Side Dynamic Island -> strictly horizontally RIGHT of main Notch, exact Y baseline
    let rec_vis = (app.side_rec.vis_t.value.clamp(0.0, 1.0)) * main_vis.clamp(0.0, 1.0);
    if rec_vis > 0.015 {
        let exp = app.side_rec.expand_t.value.clamp(0.0, 1.0);
        let w = lerp(146.0 * sc, 168.0 * sc, exp);
        let top = aligned_top;
        let target_left = (main_right_dip + 14.0 * sc).min(CANVAS_LOGICAL_W - 10.0 * sc - w);
        let emerge_left = (main_right_dip - w * 0.55).max(10.0 * sc);
        let left = lerp(emerge_left, target_left, rec_vis);
        let isl_sc = lerp(0.86, 1.0, rec_vis);
        app.side_rec.base_bounds_dip = Some((target_left, top, target_left + w, top + h));
        let deform = if bouncy_border {
            crate::render::geometry::ElasticNotchDeform {
                anchor_x: app.side_rec.edge_anchor.0,
                anchor_y: app.side_rec.edge_anchor.1,
                vec_x: app.side_rec.edge_bulge_x.value,
                vec_y: app.side_rec.edge_bulge_y.value,
                sigma: 26.0 * sc,
                ripple_anchor_x: left + w * 0.5,
                ripple_anchor_y: top + h * 0.5,
                ripple_amp: 0.0,
                ripple_phase: 0.0,
            }
        } else {
            ElasticNotchDeform::default()
        };
        let icx = left + w * 0.5;
        let icy = top + h * 0.5;
        let isl_tx = scale_around_point(icx, icy, isl_sc);
        dc.SetTransform(&isl_tx);
        let rad = h * 0.49;
        draw_side_island_chrome(
            gpu,
            dc,
            icx,
            top,
            w,
            h,
            rad,
            deform,
            rec_vis,
            exp,
            rim_int,
            app.spinner_radians * 0.65,
            (0.96, 0.25, 0.37),
        );

        // Body click opens Record tab (pushed first so Pause/Stop buttons override)
        push_side_hit(app, left, top, w, h, UiAction::ExpandTo(CarouselPage::Record));

        let is_cd = app.rec_countdown_until_ms.is_some();
        let dot_cy = top + h * 0.5;
        let dot_cx = left + 15.0 * sc;
        let rec_ring_frac = if is_cd {
            app.rec_countdown_until_ms
                .map(|u| (1.0 - u.saturating_sub(now_tick) as f32 / 3000.0).clamp(0.05, 1.0))
                .unwrap_or(0.5)
        } else if app.config.recorder.max_duration_secs > 0 {
            (app.rec_state.elapsed_secs / app.config.recorder.max_duration_secs as f32).clamp(0.02, 1.0)
        } else {
            ((app.rec_state.elapsed_secs % 60.0) / 60.0).clamp(0.04, 1.0)
        };
        let dot_col = if is_cd {
            rgba(251, 191, 36, rec_vis)
        } else if app.rec_state.paused {
            rgba(251, 191, 36, rec_vis)
        } else {
            let pulse = 0.58 + 0.42 * (app.spinner_radians * 1.4).sin();
            rgba(244, 63, 94, rec_vis * pulse)
        };
        draw_circular_progress_ring(
            dc,
            dot_cx,
            dot_cy,
            7.2 * sc,
            rec_ring_frac,
            1.8,
            rgba(244, 63, 94, 0.92 * rec_vis),
            rgba(255, 255, 255, 0.14 * rec_vis),
        );
        fill_rounded(
            dc,
            rect(dot_cx - 3.6 * sc, dot_cy - 3.6 * sc, dot_cx + 3.6 * sc, dot_cy + 3.6 * sc),
            3.6 * sc,
            dot_col,
        );

        let timer_str = if let Some(until) = app.rec_countdown_until_ms {
            let rem_s = until.saturating_sub(now_tick).div_ceil(1000).clamp(1, 9);
            format!("0:0{rem_s}")
        } else {
            let secs = app.rec_state.elapsed_secs as u64;
            format!("{:02}:{:02}", secs / 60, secs % 60)
        };
        let timer_col = if is_cd || app.rec_state.paused {
            rgba(253, 230, 138, 0.96 * rec_vis)
        } else {
            rgba(254, 205, 211, 0.96 * rec_vis)
        };
        draw_per_digit_odometer(
            gpu,
            dc,
            app,
            116,
            &gpu.styles.bold,
            &timer_str,
            rect(left + 25.0 * sc, top, left + 92.0 * sc, top + h),
            timer_col,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );

        {
            let a = rec_vis * lerp(0.86, 1.0, exp);
            let btn_sz = 22.0 * sc;
            let btn_y = top + (h - btn_sz) * 0.5;
            if is_cd {
                let cx_b = left + w - 20.0 * sc;
                let r_b = rect(cx_b - btn_sz * 0.5, btn_y, cx_b + btn_sz * 0.5, btn_y + btn_sz);
                let cid = action_control_id(&UiAction::RecorderCancelCountdown);
                let (bh, bp) = app.control_anim(cid);
                let b_sc = button_tactile_scale_bounce(app, cid, bh, bp);
                dc.SetTransform(&(scale_around_point(cx_b, btn_y + btn_sz * 0.5, b_sc) * isl_tx));
                fill_rounded(dc, r_b, btn_sz * 0.5, rgba(26, 26, 29, lerp(0.88, 1.0, bh) * a));
                draw_vector_close_x(dc, cx_b, btn_y + btn_sz * 0.5, rgba(248, 250, 252, 0.94 * a));
                dc.SetTransform(&isl_tx);
                push_side_hit(app, r_b.left, r_b.top, btn_sz, btn_sz, UiAction::RecorderCancelCountdown);
            } else {
                let stop_x = left + w - 10.0 * sc - btn_sz;
                let pause_x = stop_x - 6.0 * sc - btn_sz;
                let r_pause = rect(pause_x, btn_y, pause_x + btn_sz, btn_y + btn_sz);
                let pid = action_control_id(&UiAction::RecorderTogglePause);
                let (ph, pp) = app.control_anim(pid);
                let p_sc = button_tactile_scale_bounce(app, pid, ph, pp);
                let p_cx = pause_x + btn_sz * 0.5;
                let p_cy = btn_y + btn_sz * 0.5;
                dc.SetTransform(&(scale_around_point(p_cx, p_cy, p_sc) * isl_tx));
                fill_rounded(dc, r_pause, btn_sz * 0.5, rgba(26, 26, 29, lerp(0.88, 1.0, ph) * a));
                if app.rec_state.paused {
                    draw_vector_play(dc, p_cx, p_cy, rgba(248, 250, 252, 0.96 * a));
                } else {
                    draw_vector_pause(dc, p_cx, p_cy, rgba(248, 250, 252, 0.96 * a));
                }
                dc.SetTransform(&isl_tx);
                push_side_hit(app, r_pause.left, r_pause.top, btn_sz, btn_sz, UiAction::RecorderTogglePause);

                let r_stop = rect(stop_x, btn_y, stop_x + btn_sz, btn_y + btn_sz);
                let sid = action_control_id(&UiAction::RecorderStop);
                let (sh, sp) = app.control_anim(sid);
                let s_sc = button_tactile_scale_bounce(app, sid, sh, sp);
                let s_cx = stop_x + btn_sz * 0.5;
                let s_cy = btn_y + btn_sz * 0.5;
                dc.SetTransform(&(scale_around_point(s_cx, s_cy, s_sc) * isl_tx));
                fill_rounded(dc, r_stop, btn_sz * 0.5, rgba(244, 63, 94, lerp(0.22, 0.34, sh) * a));
                fill_rounded(
                    dc,
                    rect(
                        stop_x + btn_sz * 0.34,
                        btn_y + btn_sz * 0.34,
                        stop_x + btn_sz * 0.66,
                        btn_y + btn_sz * 0.66,
                    ),
                    2.0,
                    rgba(251, 113, 133, 0.98 * a),
                );
                dc.SetTransform(&isl_tx);
                push_side_hit(app, r_stop.left, r_stop.top, btn_sz, btn_sz, UiAction::RecorderStop);
            }
        }
        dc.SetTransform(&Matrix3x2::identity());
    } else {
        app.side_rec.base_bounds_dip = None;
    }

    // 2. Focus / Timer / Stopwatch Side Dynamic Island -> strictly horizontally LEFT of main Notch, exact Y baseline
    let foc_vis = (app.side_focus.vis_t.value.clamp(0.0, 1.0)) * main_vis.clamp(0.0, 1.0);
    if foc_vis > 0.015 {
        let exp = app.side_focus.expand_t.value.clamp(0.0, 1.0);
        let w = lerp(146.0 * sc, 168.0 * sc, exp);
        let top = aligned_top;
        let target_left = (main_left_dip - 14.0 * sc - w).max(10.0 * sc);
        let emerge_left = (main_left_dip - w * 0.45).max(10.0 * sc);
        let left = lerp(emerge_left, target_left, foc_vis);
        let isl_sc = lerp(0.86, 1.0, foc_vis);
        app.side_focus.base_bounds_dip = Some((target_left, top, target_left + w, top + h));
        let deform = if bouncy_border {
            crate::render::geometry::ElasticNotchDeform {
                anchor_x: app.side_focus.edge_anchor.0,
                anchor_y: app.side_focus.edge_anchor.1,
                vec_x: app.side_focus.edge_bulge_x.value,
                vec_y: app.side_focus.edge_bulge_y.value,
                sigma: 26.0 * sc,
                ripple_anchor_x: left + w * 0.5,
                ripple_anchor_y: top + h * 0.5,
                ripple_amp: 0.0,
                ripple_phase: 0.0,
            }
        } else {
            ElasticNotchDeform::default()
        };
        let icx = left + w * 0.5;
        let icy = top + h * 0.5;
        let isl_tx = scale_around_point(icx, icy, isl_sc);
        dc.SetTransform(&isl_tx);
        let rad = h * 0.49;
        let (t_mode_c, _, _, is_brk_c) = app
            .left_island_timer_snapshot()
            .unwrap_or((FocusTimerMode::Pomodoro, "00:00".into(), false, false));
        let focus_acc = if is_brk_c {
            (0.98, 0.75, 0.14)
        } else if t_mode_c == FocusTimerMode::Timer {
            (0.22, 0.74, 0.97)
        } else {
            (0.20, 0.83, 0.60)
        };
        draw_side_island_chrome(
            gpu,
            dc,
            icx,
            top,
            w,
            h,
            rad,
            deform,
            foc_vis,
            exp,
            rim_int,
            app.spinner_radians * 0.65 + 1.2,
            focus_acc,
        );

        // Body click opens Focus tab (pushed first so Pause/Stop buttons override)
        push_side_hit(app, left, top, w, h, UiAction::ExpandTo(CarouselPage::Focus));

        let (t_mode, rem_str, is_running, is_break) = app
            .left_island_timer_snapshot()
            .unwrap_or((FocusTimerMode::Pomodoro, "00:00".into(), false, false));

        let dot_cy = top + h * 0.5;
        let dot_cx = left + 15.0 * sc;
        let accent = if !is_running {
            rgba(148, 163, 184, 0.85 * foc_vis)
        } else if is_break {
            rgba(251, 191, 36, 0.95 * foc_vis)
        } else if t_mode == FocusTimerMode::Timer {
            rgba(56, 189, 248, 0.96 * foc_vis)
        } else {
            rgba(52, 211, 153, 0.96 * foc_vis)
        };
        let ring_frac = app.left_island_progress_frac().max(0.03);
        draw_circular_progress_ring(
            dc,
            dot_cx,
            dot_cy,
            7.2 * sc,
            ring_frac,
            1.8,
            accent,
            rgba(255, 255, 255, 0.14 * foc_vis),
        );
        if is_running {
            fill_rounded(
                dc,
                rect(dot_cx - 2.6 * sc, dot_cy - 2.6 * sc, dot_cx + 2.6 * sc, dot_cy + 2.6 * sc),
                2.6 * sc,
                accent,
            );
        }

        let text_col = if !is_running {
            rgba(203, 213, 225, 0.90 * foc_vis)
        } else if is_break {
            rgba(253, 230, 138, 0.96 * foc_vis)
        } else if t_mode == FocusTimerMode::Timer {
            rgba(186, 230, 253, 0.96 * foc_vis)
        } else {
            rgba(209, 250, 229, 0.96 * foc_vis)
        };
        draw_per_digit_odometer(
            gpu,
            dc,
            app,
            117,
            &gpu.styles.bold,
            &rem_str,
            rect(left + 25.0 * sc, top, left + 96.0 * sc, top + h),
            text_col,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );

        {
            let a = foc_vis * lerp(0.86, 1.0, exp);
            let btn_sz = 22.0 * sc;
            let btn_y = top + (h - btn_sz) * 0.5;
            let stop_x = left + w - 10.0 * sc - btn_sz;
            let pause_x = stop_x - 6.0 * sc - btn_sz;

            let r_pause = rect(pause_x, btn_y, pause_x + btn_sz, btn_y + btn_sz);
            let pid = action_control_id(&UiAction::FocusIslandTogglePause);
            let (ph, pp) = app.control_anim(pid);
            let p_sc = button_tactile_scale_bounce(app, pid, ph, pp);
            let p_cx = pause_x + btn_sz * 0.5;
            let p_cy = btn_y + btn_sz * 0.5;
            dc.SetTransform(&(scale_around_point(p_cx, p_cy, p_sc) * isl_tx));
            fill_rounded(dc, r_pause, btn_sz * 0.5, rgba(26, 26, 29, lerp(0.88, 1.0, ph) * a));
            if is_running {
                draw_vector_pause(dc, p_cx, p_cy, rgba(248, 250, 252, 0.96 * a));
            } else {
                draw_vector_play(dc, p_cx, p_cy, rgba(248, 250, 252, 0.96 * a));
            }
            dc.SetTransform(&isl_tx);
            push_side_hit(app, r_pause.left, r_pause.top, btn_sz, btn_sz, UiAction::FocusIslandTogglePause);

            let r_stop = rect(stop_x, btn_y, stop_x + btn_sz, btn_y + btn_sz);
            let sid = action_control_id(&UiAction::FocusIslandStop);
            let (sh, sp) = app.control_anim(sid);
            let s_sc = button_tactile_scale_bounce(app, sid, sh, sp);
            let s_cx = stop_x + btn_sz * 0.5;
            let s_cy = btn_y + btn_sz * 0.5;
            dc.SetTransform(&(scale_around_point(s_cx, s_cy, s_sc) * isl_tx));
            fill_rounded(dc, r_stop, btn_sz * 0.5, rgba(52, 211, 153, lerp(0.18, 0.30, sh) * a));
            fill_rounded(
                dc,
                rect(
                    stop_x + btn_sz * 0.34,
                    btn_y + btn_sz * 0.34,
                    stop_x + btn_sz * 0.66,
                    btn_y + btn_sz * 0.66,
                ),
                2.0,
                rgba(110, 231, 183, 0.98 * a),
            );
            dc.SetTransform(&isl_tx);
            push_side_hit(app, r_stop.left, r_stop.top, btn_sz, btn_sz, UiAction::FocusIslandStop);
        }
        dc.SetTransform(&Matrix3x2::identity());
    } else {
        app.side_focus.base_bounds_dip = None;
    }
}

