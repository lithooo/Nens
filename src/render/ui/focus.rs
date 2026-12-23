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
    action_control_id, get_tick_ms, AppState, CarouselPage, FocusSubTab, FocusTimerMode,
    FocusedField, HitTarget, HudKind, LightboxTarget, LiveActivity, NotchLifecycle,
    PhoneContinuityBanner, PillContentKey, ShelfMode, UiAction, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W,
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
    h: f32,
    fade: f32,
    interactive: bool,
) {
    let base_tx = notch_base_tx(app, cx, sc);
    let hdr_m = tab_header_metrics(CarouselPage::Focus);
    let bar_h = hdr_m.height_dip;
    let act_top = y_in + hdr_m.action_top_offset_dip;
    let act_bot = act_top + hdr_m.action_h_dip;

    draw_text_aligned(
        dc,
        &gpu.styles.title,
        "Focus",
        rect(x, y_in + hdr_m.title_y_offset_dip, x + 76.0, y_in + bar_h),
        rgba(248, 250, 252, 0.96 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let focus_playing = app.focus_sounds.is_playing();
    let deep_on = app.deep_focus_active;
    let shutdown_rem_secs = crate::widgets::phone_drop::current_shutdown_target_epoch_ms().map(|t| {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        t.saturating_sub(now_ms) / 1000
    });
    let deep_w = if deep_on { 82.0 } else { 80.0 };
    let fbadge_w = if focus_playing { 74.0 } else { 64.0 };
    let deep_r = rect(x + w - deep_w, act_top, x + w, act_bot);
    let fbadge_r = rect(deep_r.left - 6.0 - fbadge_w, act_top, deep_r.left - 6.0, act_bot);
    let shut_w = if shutdown_rem_secs.is_some() { 94.0 } else { 0.0 };
    let shut_r = rect(fbadge_r.left - 6.0 - shut_w, act_top, fbadge_r.left - 6.0, act_bot);
    let seg_l = x + 66.0;
    let seg_max_w = 152.0_f32;
    let seg_right_limit = if shutdown_rem_secs.is_some() {
        shut_r.left - 8.0
    } else {
        fbadge_r.left - 10.0
    };
    let seg_r = rect(seg_l, act_top, seg_right_limit.min(seg_l + seg_max_w), act_bot);
    if seg_r.right - seg_r.left >= 96.0 {
        let timer_lbl = crate::i18n::tr(app.config.language, FocusSubTab::Timer.label());
        let sounds_lbl = crate::i18n::tr(app.config.language, FocusSubTab::Sounds.label());
        let sounds_dot = if focus_playing {
            Some((1usize, rgba(52, 211, 153, fade)))
        } else {
            None
        };
        draw_ios_segmented_control_n(
            gpu,
            dc,
            app,
            cx,
            sc,
            seg_r,
            app.seg_focus_tab_t.value,
            &[
                (timer_lbl, UiAction::FocusSetSubTab(FocusSubTab::Timer)),
                (sounds_lbl, UiAction::FocusSetSubTab(FocusSubTab::Sounds)),
            ],
            Some((0.20, 0.83, 0.60)),
            sounds_dot,
            fade,
            interactive,
        );
    }
    if let Some(rem_s) = shutdown_rem_secs {
        let (sh_h, _) = app.control_anim(action_control_id(&UiAction::CancelShutdownTimer));
        fill_rounded(
            dc,
            shut_r,
            12.0,
            rgba(245, 158, 11, lerp(0.20, 0.34, sh_h) * fade),
        );
        let shut_lbl = if rem_s >= 3600 {
            format!("Off {}h{:02}m ✕", rem_s / 3600, (rem_s % 3600) / 60)
        } else {
            format!("Off {:02}:{:02} ✕", rem_s / 60, rem_s % 60)
        };
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            &shut_lbl,
            shut_r,
            rgba(254, 243, 199, 0.96 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(
                app,
                cx,
                sc,
                shut_r.left,
                shut_r.top,
                shut_w,
                25.0,
                UiAction::CancelShutdownTimer,
            );
        }
    }

    let (fh, _) = app.control_anim(action_control_id(&UiAction::FocusTogglePlayPause));
    fill_rounded(
        dc,
        fbadge_r,
        12.0,
        if focus_playing {
            rgba(52, 211, 153, lerp(0.22, 0.34, fh) * fade)
        } else {
            rgba(18, 18, 20, lerp(0.90, 1.0, fh) * fade)
        },
    );
    let fbadge_lbl = if focus_playing { "♫ Pause" } else { "♫ Play" };
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        fbadge_lbl,
        fbadge_r,
        rgba(248, 250, 252, if focus_playing { 0.98 } else { 0.78 } * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(app, cx, sc, fbadge_r.left, fbadge_r.top, fbadge_w, 25.0, UiAction::FocusTogglePlayPause);
    }

    let (dh, _) = app.control_anim(action_control_id(&UiAction::FocusToggleDeepMode));
    fill_rounded(
        dc,
        deep_r,
        12.0,
        if deep_on {
            rgba(16, 185, 129, lerp(0.32, 0.46, dh) * fade)
        } else {
            rgba(18, 18, 20, lerp(0.90, 1.0, dh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        if deep_on { "Deep ON" } else { "Deep Focus" },
        deep_r,
        rgba(248, 250, 252, if deep_on { 0.98 } else { 0.86 } * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(app, cx, sc, deep_r.left, deep_r.top, deep_w, 25.0, UiAction::FocusToggleDeepMode);
    }

    // Clean 2-Sub-Tab Architecture (Timer | Sounds) with iOS spring crossfade
    let body_y = y_in + bar_h + 9.0;
    let avail_h = (h - bar_h - 12.0).max(168.0);
    let now_ms = get_tick_ms();
    let ft = smooth_step(0.0, 1.0, app.focus_sub_trans_t.value.clamp(0.0, 1.0));
    let fade = fade * lerp(0.18, 1.0, ft);
    let sub_dx = (1.0 - ft) * 10.0 * if app.focus_sub_tab == FocusSubTab::Sounds { 1.0 } else { -1.0 };

    if app.focus_sub_tab == FocusSubTab::Timer {
    let left_w = (w - 28.0).clamp(260.0, 396.0);
    let x = x + (w - left_w) * 0.5 + sub_dx;
    let mode_r = rect(x, body_y, x + left_w, body_y + 23.0);
    draw_ios_segmented_control_3(
        gpu,
        dc,
        app,
        cx,
        sc,
        mode_r,
        app.seg_focus_mode_t.value,
        (FocusTimerMode::Pomodoro.label(), UiAction::FocusSetMode(FocusTimerMode::Pomodoro)),
        (FocusTimerMode::Timer.label(), UiAction::FocusSetMode(FocusTimerMode::Timer)),
        (FocusTimerMode::Stopwatch.label(), UiAction::FocusSetMode(FocusTimerMode::Stopwatch)),
        fade,
        interactive,
    );

    let t_body_y = body_y + 29.0;
    let t_avail_h = (avail_h - 29.0).max(142.0);
    let hero_y = t_body_y + ((t_avail_h - 154.0).max(0.0) * 0.25);
    let ring_cx = x + 26.0;
    let ring_cy = hero_y + 26.0;
    let ring_r = 21.0_f32;
    let btn_y = t_body_y + t_avail_h - 31.0;

    match app.focus_timer_mode {
        FocusTimerMode::Pomodoro => {
            let denom_secs = if app.focus_is_break {
                (app.config.focus_break_mins.clamp(1, 60) * 60) as f32
            } else {
                app.focus_timer_total_secs.max(1) as f32
            };
            let ring_frac = (app.focus_timer_rem_secs / denom_secs).clamp(0.0, 1.0);
            let ring_col = if app.focus_is_break {
                rgba(56, 189, 248, 0.96 * fade)
            } else if app.focus_timer_running {
                rgba(52, 211, 153, 0.96 * fade)
            } else {
                rgba(226, 232, 240, 0.92 * fade)
            };
            draw_circular_progress_ring(
                dc,
                ring_cx,
                ring_cy,
                ring_r,
                ring_frac,
                3.0,
                ring_col,
                rgba(255, 255, 255, 0.12 * fade),
            );

            let rem_s = app.focus_timer_rem_secs.ceil().max(0.0) as u32;
            let timer_str = format!("{:02}:{:02}", rem_s / 60, rem_s % 60);
            let auto_r = rect(x + left_w - 44.0, hero_y + 6.0, x + left_w, hero_y + 28.0);
            let readout_l = x + 56.0;
            let readout_r = auto_r.left - 6.0;
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                109,
                &gpu.styles.title,
                &timer_str,
                rect(readout_l, hero_y + 2.0, readout_r, hero_y + 30.0),
                if app.focus_timer_running { ring_col } else { rgba(248, 250, 252, 0.98 * fade) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            let today_str = AppState::today_date_string();
            let today_mins = if app.config.focus_stats_date == today_str {
                app.config.focus_today_secs / 60
            } else {
                0
            };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &if app.focus_is_break {
                    "BREAK".into()
                } else {
                    format!("POMODORO · {}m today", today_mins)
                },
                rect(readout_l, hero_y + 30.0, x + left_w, hero_y + 48.0),
                rgba(161, 161, 175, 0.88 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            let (ah, _) = app.control_anim(action_control_id(&UiAction::FocusToggleAutoCycle));
            fill_rounded(
                dc,
                auto_r,
                10.0,
                if app.config.focus_auto_cycle {
                    rgba(56, 189, 248, lerp(0.20, 0.34, ah) * fade)
                } else {
                    rgba(26, 26, 29, lerp(0.85, 1.0, ah) * fade)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Auto",
                auto_r,
                rgba(248, 250, 252, if app.config.focus_auto_cycle { 0.96 } else { 0.62 } * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive {
                push_hit(app, cx, sc, auto_r.left, auto_r.top, 44.0, 22.0, UiAction::FocusToggleAutoCycle);
            }

            // Custom MM:SS Free-Input Bar
            draw_focus_custom_duration_row(
                gpu,
                dc,
                app,
                cx,
                sc,
                x,
                hero_y + 57.0,
                left_w,
                now_ms,
                fade,
                interactive,
            );

            // Quick Presets (15m, 25m, 45m)
            let pre_y = hero_y + 91.0;
            let pre_gap = 6.0_f32;
            let pre_w = (left_w - pre_gap * 2.0) / 3.0;
            for (pi, mins) in [15u32, 25, 45].iter().enumerate() {
                let px_c = x + pi as f32 * (pre_w + pre_gap);
                let act = UiAction::FocusTimerPreset(*mins);
                let (mh, _) = app.control_anim(action_control_id(&act));
                let active_p = !app.focus_is_break && app.focus_timer_total_secs == mins * 60;
                let pr = rect(px_c, pre_y, px_c + pre_w, pre_y + 24.0);
                fill_rounded(
                    dc,
                    pr,
                    9.0,
                    if active_p {
                        rgba(255, 255, 255, 0.16 * fade)
                    } else {
                        rgba(18, 18, 20, lerp(0.88, 1.0, mh) * fade)
                    },
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    &format!("{mins}m"),
                    pr,
                    rgba(248, 250, 252, if active_p { 0.98 } else { 0.76 } * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                if interactive {
                    push_hit(app, cx, sc, pr.left, pr.top, pre_w, 24.0, act);
                }
            }

            // Bottom Start/Pause + Reset CTA Row
            let rst_w = 68.0_f32;
            let tog_r = rect(x, btn_y, x + left_w - rst_w - 8.0, btn_y + 30.0);
            let (th, _) = app.control_anim(action_control_id(&UiAction::FocusTimerToggle));
            fill_rounded(
                dc,
                tog_r,
                11.0,
                if app.focus_timer_running {
                    rgba(251, 191, 36, lerp(0.24, 0.38, th) * fade)
                } else {
                    rgba(52, 211, 153, lerp(0.24, 0.38, th) * fade)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                if app.focus_timer_running { "Pause" } else { "Start" },
                tog_r,
                rgba(248, 250, 252, 0.98 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive {
                push_hit(app, cx, sc, tog_r.left, tog_r.top, tog_r.right - tog_r.left, 30.0, UiAction::FocusTimerToggle);
            }
            let rst_r = rect(x + left_w - rst_w, btn_y, x + left_w, btn_y + 30.0);
            let (rh, _) = app.control_anim(action_control_id(&UiAction::FocusTimerReset));
            fill_rounded(dc, rst_r, 11.0, rgba(26, 26, 29, lerp(0.86, 1.0, rh) * fade));
            draw_text_aligned(dc, &gpu.styles.small, "Reset", rst_r, rgba(226, 232, 240, 0.88 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, rst_r.left, rst_r.top, rst_w, 30.0, UiAction::FocusTimerReset);
            }
        }
        FocusTimerMode::Timer => {
            let denom = app.quick_timer_total_secs.max(1) as f32;
            let ring_frac = (app.quick_timer_rem_secs / denom).clamp(0.0, 1.0);
            let ring_col = if app.quick_timer_running {
                rgba(56, 189, 248, 0.96 * fade)
            } else {
                rgba(226, 232, 240, 0.92 * fade)
            };
            draw_circular_progress_ring(
                dc,
                ring_cx,
                ring_cy,
                ring_r,
                ring_frac,
                3.0,
                ring_col,
                rgba(255, 255, 255, 0.12 * fade),
            );

            let rem_s = app.quick_timer_rem_secs.ceil().max(0.0) as u32;
            let timer_str = format!("{:02}:{:02}", rem_s / 60, rem_s % 60);
            let m1_r = rect(x + left_w - 58.0, hero_y + 6.0, x + left_w - 31.0, hero_y + 28.0);
            let p1_r = rect(x + left_w - 27.0, hero_y + 6.0, x + left_w, hero_y + 28.0);
            let readout_l = x + 56.0;
            let readout_r = m1_r.left - 6.0;
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                110,
                &gpu.styles.title,
                &timer_str,
                rect(readout_l, hero_y + 2.0, readout_r, hero_y + 30.0),
                if app.quick_timer_running { ring_col } else { rgba(248, 250, 252, 0.98 * fade) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "TIMER",
                rect(readout_l, hero_y + 30.0, x + left_w, hero_y + 48.0),
                rgba(161, 161, 175, 0.88 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            fill_rounded(dc, m1_r, 9.0, rgba(26, 26, 29, fade));
            fill_rounded(dc, p1_r, 9.0, rgba(26, 26, 29, fade));
            draw_text_aligned(dc, &gpu.styles.caption, "-1", m1_r, rgba(226, 232, 240, 0.92 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            draw_text_aligned(dc, &gpu.styles.caption, "+1", p1_r, rgba(226, 232, 240, 0.92 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, m1_r.left, m1_r.top, 27.0, 22.0, UiAction::QuickTimerNudge(-60));
                push_hit(app, cx, sc, p1_r.left, p1_r.top, 27.0, 22.0, UiAction::QuickTimerNudge(60));
            }

            // Custom MM:SS Free-Input Bar
            draw_focus_custom_duration_row(
                gpu,
                dc,
                app,
                cx,
                sc,
                x,
                hero_y + 57.0,
                left_w,
                now_ms,
                fade,
                interactive,
            );

            // Quick Presets (30s, 1m, 5m, 10m, 15m)
            let pre_y = hero_y + 91.0;
            let pre_gap = 5.0_f32;
            let presets: [(&str, u32, UiAction); 5] = [
                ("30s", 30, UiAction::QuickTimerPresetSecs(30)),
                ("1m", 60, UiAction::QuickTimerPreset(1)),
                ("5m", 300, UiAction::QuickTimerPreset(5)),
                ("10m", 600, UiAction::QuickTimerPreset(10)),
                ("15m", 900, UiAction::QuickTimerPreset(15)),
            ];
            let pre_w = (left_w - pre_gap * 4.0) / 5.0;
            for (pi, (lbl, target_s, act)) in presets.into_iter().enumerate() {
                let px_c = x + pi as f32 * (pre_w + pre_gap);
                let (mh, _) = app.control_anim(action_control_id(&act));
                let active_p = app.quick_timer_total_secs == target_s;
                let pr = rect(px_c, pre_y, px_c + pre_w, pre_y + 24.0);
                fill_rounded(
                    dc,
                    pr,
                    9.0,
                    if active_p {
                        rgba(56, 189, 248, 0.26 * fade)
                    } else {
                        rgba(18, 18, 20, lerp(0.88, 1.0, mh) * fade)
                    },
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    lbl,
                    pr,
                    rgba(248, 250, 252, if active_p { 0.98 } else { 0.76 } * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                if interactive {
                    push_hit(app, cx, sc, pr.left, pr.top, pre_w, 24.0, act);
                }
            }

            // Bottom Start/Pause + Reset CTA Row
            let rst_w = 68.0_f32;
            let tog_r = rect(x, btn_y, x + left_w - rst_w - 8.0, btn_y + 30.0);
            fill_rounded(
                dc,
                tog_r,
                11.0,
                if app.quick_timer_running {
                    rgba(251, 191, 36, 0.30 * fade)
                } else {
                    rgba(52, 211, 153, 0.30 * fade)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                if app.quick_timer_running { "Pause" } else { "Start" },
                tog_r,
                rgba(248, 250, 252, 0.98 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive {
                push_hit(app, cx, sc, tog_r.left, tog_r.top, tog_r.right - tog_r.left, 30.0, UiAction::QuickTimerToggle);
            }
            let rst_r = rect(x + left_w - rst_w, btn_y, x + left_w, btn_y + 30.0);
            fill_rounded(dc, rst_r, 11.0, rgba(26, 26, 29, 0.92 * fade));
            draw_text_aligned(dc, &gpu.styles.small, "Reset", rst_r, rgba(226, 232, 240, 0.88 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, rst_r.left, rst_r.top, rst_w, 30.0, UiAction::QuickTimerReset);
            }
        }
        FocusTimerMode::Stopwatch => {
            let sw_col = if app.stopwatch_running {
                rgba(52, 211, 153, 0.96 * fade)
            } else {
                rgba(161, 161, 175, 0.88 * fade)
            };
            let sweep = if app.stopwatch_running {
                ((app.stopwatch_elapsed_secs % 60.0) / 60.0).clamp(0.02, 1.0)
            } else if app.stopwatch_elapsed_secs > 0.05 {
                ((app.stopwatch_elapsed_secs % 60.0) / 60.0).clamp(0.02, 1.0)
            } else {
                0.0
            };
            draw_circular_progress_ring(
                dc,
                ring_cx,
                ring_cy,
                ring_r,
                sweep,
                3.0,
                sw_col,
                rgba(255, 255, 255, 0.12 * fade),
            );
            let tenths = (app.stopwatch_elapsed_secs * 10.0).floor().max(0.0) as u32;
            let s = tenths / 10;
            let sw_str = format!("{:02}:{:02}.{}", s / 60, s % 60, tenths % 10);
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                111,
                &gpu.styles.title,
                &sw_str,
                rect(x + 56.0, hero_y + 2.0, x + left_w, hero_y + 30.0),
                if app.stopwatch_running { sw_col } else { rgba(248, 250, 252, 0.98 * fade) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "STOPWATCH",
                rect(x + 56.0, hero_y + 30.0, x + left_w, hero_y + 48.0),
                rgba(161, 161, 175, 0.88 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            // Laps Area
            let laps_top = hero_y + 62.0;
            let laps_bot = (btn_y - 8.0).max(laps_top + 26.0);
            if app.stopwatch_laps.is_empty() {
                fill_rounded(dc, rect(x, laps_top, x + left_w, laps_top + 28.0), 10.0, rgba(18, 18, 20, fade));
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    "Tap Lap to record split times",
                    rect(x + 10.0, laps_top, x + left_w - 10.0, laps_top + 28.0),
                    rgba(161, 161, 175, 0.78 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
            } else {
                let max_laps = ((laps_bot - laps_top) / 22.0).floor().max(1.0) as usize;
                for (li, v) in app.stopwatch_laps.iter().take(max_laps.min(3)).enumerate() {
                    let ly = laps_top + li as f32 * 22.0;
                    let lt = (*v * 10.0).floor().max(0.0) as u32;
                    let ls = lt / 10;
                    let row_r = rect(x, ly, x + left_w, ly + 19.0);
                    fill_rounded(dc, row_r, 8.0, rgba(18, 18, 20, fade));
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        &format!("Lap {}", app.stopwatch_laps.len() - li),
                        rect(x + 10.0, ly, x + left_w * 0.5, ly + 19.0),
                        rgba(161, 161, 175, 0.88 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                    draw_text_tabular(
                        gpu,
                        dc,
                        &gpu.styles.small,
                        &format!("{:02}:{:02}.{}", ls / 60, ls % 60, lt % 10),
                        rect(x + left_w * 0.5, ly, x + left_w - 10.0, ly + 19.0),
                        rgba(248, 250, 252, 0.94 * fade),
                        DWRITE_TEXT_ALIGNMENT_TRAILING,
                        true,
                    );
                }
            }

            // Bottom Lap / Start-Pause / Reset Row
            let lap_w = 54.0_f32;
            let rst_w = 58.0_f32;
            let lap_r = rect(x, btn_y, x + lap_w, btn_y + 30.0);
            fill_rounded(dc, lap_r, 11.0, rgba(56, 189, 248, 0.22 * fade));
            draw_text_aligned(dc, &gpu.styles.small, "Lap", lap_r, rgba(186, 230, 253, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, lap_r.left, lap_r.top, lap_w, 30.0, UiAction::StopwatchLap);
            }
            let tog_r = rect(lap_r.right + 6.0, btn_y, x + left_w - rst_w - 6.0, btn_y + 30.0);
            fill_rounded(
                dc,
                tog_r,
                11.0,
                if app.stopwatch_running { rgba(251, 191, 36, 0.30 * fade) } else { rgba(52, 211, 153, 0.30 * fade) },
            );
            draw_text_aligned(dc, &gpu.styles.bold, if app.stopwatch_running { "Pause" } else { "Start" }, tog_r, rgba(248, 250, 252, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, tog_r.left, tog_r.top, tog_r.right - tog_r.left, 30.0, UiAction::StopwatchToggle);
            }
            let rst_r = rect(x + left_w - rst_w, btn_y, x + left_w, btn_y + 30.0);
            fill_rounded(dc, rst_r, 11.0, rgba(26, 26, 29, 0.92 * fade));
            draw_text_aligned(dc, &gpu.styles.small, "Reset", rst_r, rgba(226, 232, 240, 0.88 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive {
                push_hit(app, cx, sc, rst_r.left, rst_r.top, rst_w, 30.0, UiAction::StopwatchReset);
            }
        }
    }
    return;
    }

    // =========================================================================
    // SOUNDS SUB-TAB: Spacious Full-Width 3x3 Ambient Grid + Active Mixer + Vol
    // =========================================================================
    let right_w = (w - 8.0).max(260.0);
    let right_x = x + 4.0 + sub_dx;
    let use_custom = app.config.focus_custom_audio_enabled
        && !app.config.focus_custom_audio_path.trim().is_empty();
    let active_mask = app.config.focus_mixer_active;
    let active_vols = app.config.focus_mixer_volumes;

    let col_gap = 6.0_f32;
    let row_gap = 6.0_f32;
    let grid_h_budget = (avail_h - 82.0).max(88.0);
    let tile_h = ((grid_h_budget - row_gap * 2.0) / 3.0).clamp(27.0, 44.0);
    let tile_w = (right_w - col_gap * 2.0) / 3.0;
    let wave_t = (app.spinner_radians * 0.65) % std::f32::consts::TAU;

    for (idx, preset) in FocusSoundKind::ALL.iter().enumerate() {
        let row = idx / 3;
        let col = idx % 3;
        let bx = right_x + col as f32 * (tile_w + col_gap);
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
                paint_radial_glow(dc, bcx, bcy, rad_x, rad_y, rgba(52, 211, 153, ra));
            }
        }

        let aid = action_control_id(&act);
        dc.SetTransform(&(scale_around_point(bcx, bcy, button_tactile_scale_bounce(app, aid, hov, prs)) * base_tx));
        fill_rounded(
            dc,
            br,
            11.0,
            if sel && focus_playing {
                rgba(52, 211, 153, 0.22 * fade)
            } else if sel {
                rgba(26, 26, 29, fade)
            } else {
                rgba(18, 18, 20, lerp(0.88, 1.0, hov) * fade)
            },
        );
        let icon_col = if sel && focus_playing {
            rgba(110, 231, 183, 0.98 * fade)
        } else if sel {
            rgba(248, 250, 252, 0.96 * fade)
        } else {
            rgba(186, 192, 206, lerp(0.68, 0.94, hov) * fade)
        };
        draw_focus_sound_icon(dc, *preset, bx + 13.0, bcy, icon_col);
        draw_text_aligned(
            dc,
            if sel { &gpu.styles.bold } else { &gpu.styles.caption },
            preset.label(),
            rect(bx + 23.0, by, bx + tile_w - 10.0, by + tile_h),
            rgba(248, 250, 252, if sel { 0.98 } else { lerp(0.74, 0.95, hov) } * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        if sel {
            fill_rounded(
                dc,
                rect(bx + tile_w - 9.0, bcy - 2.5, bx + tile_w - 4.0, bcy + 2.5),
                2.5,
                rgba(52, 211, 153, fade),
            );
        }
        dc.SetTransform(&base_tx);
        if interactive {
            push_hit(app, cx, sc, bx, by, tile_w, tile_h, act);
        }
    }

    // Active Layer Independent Horizontal Scrollable Mixer Strip
    let grid_bot = body_y + tile_h * 3.0 + row_gap * 2.0;
    let mix_y = grid_bot + 7.0;
    let strip_t = app.focus_mixer_strip_t.value.clamp(0.0, 1.0);
    let active_layers: Vec<FocusSoundKind> = FocusSoundKind::ALL
        .iter()
        .copied()
        .filter(|k| active_mask[k.index()])
        .collect();
    if strip_t > 0.015 && !active_layers.is_empty() && !use_custom {
        let strip_h = 22.0;
        let strip_a = fade * strip_t;
        let card_w = 112.0_f32;
        let gap = 6.0_f32;
        let n_active = active_layers.len();
        let content_w = n_active as f32 * card_w + (n_active.saturating_sub(1) as f32) * gap;
        let mut chev_pad = if content_w > right_w { 16.0_f32 } else { 0.0_f32 };
        let vp_w = (right_w - chev_pad * 2.0).max(80.0);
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
                right_x,
                mix_y,
                right_x + right_w,
                mix_y + strip_h,
            ));
        }

        let vp_r = rect(right_x + chev_pad, mix_y, right_x + right_w - chev_pad, mix_y + strip_h);
        dc.PushAxisAlignedClip(&vp_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        for (li, kind) in active_layers.iter().enumerate() {
            let lx = vp_r.left + li as f32 * (card_w + gap) - app.focus_mixer_scroll_x;
            if lx + card_w < vp_r.left - 4.0 || lx > vp_r.right + 4.0 {
                continue;
            }
            let lr = rect(lx, mix_y, lx + card_w, mix_y + strip_h);
            let frac = active_vols[kind.index()].clamp(0.0, 1.0);
            fill_rounded(dc, lr, 9.5, rgba(18, 18, 20, strip_a));
            let fill_max_w = card_w - 22.0;
            let fw = (fill_max_w * frac).clamp(6.0, fill_max_w);
            fill_rounded(
                dc,
                rect(lx + 2.0, mix_y + 2.0, lx + 2.0 + fw, mix_y + strip_h - 2.0),
                7.5,
                rgba(52, 211, 153, 0.26 * strip_a),
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                kind.label(),
                rect(lx + 7.0, mix_y, lx + card_w - 44.0, mix_y + strip_h),
                rgba(244, 244, 248, 0.96 * strip_a),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.caption,
                &format!("{}%", (frac * 100.0).round() as u32),
                rect(lx + card_w - 46.0, mix_y, lx + card_w - 19.0, mix_y + strip_h),
                rgba(203, 213, 225, 0.90 * strip_a),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
            let close_r = rect(lx + card_w - 18.0, mix_y + 2.0, lx + card_w - 2.0, mix_y + strip_h - 2.0);
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "×",
                close_r,
                rgba(161, 161, 175, 0.88 * strip_a),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive && strip_t > 0.45 {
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
            12.0,
            (0, 0, 0),
            strip_a,
            app.focus_mixer_scroll_x > 2.0,
            app.focus_mixer_scroll_x < max_scroll - 2.0,
        );
        dc.PopAxisAlignedClip();

        if max_scroll > 2.0 {
            let l_chev = rect(right_x, mix_y + 1.0, right_x + 14.0, mix_y + strip_h - 1.0);
            fill_rounded(dc, l_chev, 7.0, rgba(26, 26, 29, if app.focus_mixer_scroll_x > 2.0 { 0.96 } else { 0.40 } * strip_a));
            draw_text_aligned(dc, &gpu.styles.caption, "‹", l_chev, rgba(226, 232, 240, strip_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            let r_chev = rect(right_x + right_w - 14.0, mix_y + 1.0, right_x + right_w, mix_y + strip_h - 1.0);
            fill_rounded(dc, r_chev, 7.0, rgba(26, 26, 29, if app.focus_mixer_scroll_x < max_scroll - 2.0 { 0.96 } else { 0.40 } * strip_a));
            draw_text_aligned(dc, &gpu.styles.caption, "›", r_chev, rgba(226, 232, 240, strip_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if interactive && strip_t > 0.45 {
                push_hit(app, cx, sc, l_chev.left, mix_y, 15.0, strip_h, UiAction::FocusMixerScroll(-1));
                push_hit(app, cx, sc, r_chev.left, mix_y, 15.0, strip_h, UiAction::FocusMixerScroll(1));
            }
        }
    } else {
        app.focus_mixer_max_scroll_x = 0.0;
        app.focus_mixer_bounds_dip = None;
        let has_cust = !app.config.focus_custom_audio_path.trim().is_empty();
        let cust_lbl = if has_cust { "♫ Custom Track — Tap to Toggle" } else { "Tap sounds above to mix · Custom Track" };
        let cust_act = if has_cust { UiAction::FocusToggleCustomAudio } else { UiAction::FocusPickCustomAudio };
        fill_rounded(dc, rect(right_x, mix_y, right_x + right_w, mix_y + 22.0), 9.0, rgba(18, 18, 20, fade));
        draw_text_aligned(dc, &gpu.styles.caption, cust_lbl, rect(right_x + 8.0, mix_y, right_x + right_w - 8.0, mix_y + 22.0), rgba(180, 186, 200, 0.86 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if interactive {
            push_hit(app, cx, sc, right_x, mix_y, right_w, 22.0, cust_act);
        }
    }

    // Saved Mixes + File Strip
    let cust_y = mix_y + 27.0;
    let save_mix_r = rect(right_x, cust_y, right_x + 54.0, cust_y + 21.0);
    fill_rounded(dc, save_mix_r, 9.0, rgba(26, 26, 29, fade));
    draw_text_aligned(dc, &gpu.styles.caption, "+ Save", save_mix_r, rgba(203, 213, 225, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    if interactive {
        push_hit(app, cx, sc, save_mix_r.left, cust_y, 54.0, 21.0, UiAction::SaveFocusCustomMix);
    }

    let browse_w = 52.0;
    let br_r = rect(right_x + right_w - browse_w, cust_y, right_x + right_w, cust_y + 21.0);
    fill_rounded(dc, br_r, 9.0, rgba(18, 18, 20, fade));
    draw_text_aligned(dc, &gpu.styles.caption, "♫ File", br_r, rgba(248, 250, 252, 0.80 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    if interactive {
        push_hit(app, cx, sc, br_r.left, cust_y, browse_w, 21.0, UiAction::FocusPickCustomAudio);
    }

    let mixes_snap = app.config.focus_custom_mixes.clone();
    let mut mx = save_mix_r.right + 5.0;
    let max_mx = br_r.left - 5.0;
    for mix in mixes_snap.iter().take(3) {
        let mw = (mix.name.chars().count() as f32 * 5.6 + 26.0).clamp(54.0, 108.0);
        if mx + mw > max_mx {
            break;
        }
        let mr = rect(mx, cust_y, mx + mw, cust_y + 21.0);
        let is_cur = mix.active == active_mask;
        fill_rounded(dc, mr, 9.0, if is_cur { rgba(52, 211, 153, 0.22 * fade) } else { rgba(18, 18, 20, fade) });
        draw_text_aligned(dc, &gpu.styles.caption, &mix.name, rect(mx + 6.0, cust_y, mx + mw - 16.0, cust_y + 21.0), rgba(235, 238, 246, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        let del_r = rect(mx + mw - 15.0, cust_y, mx + mw, cust_y + 21.0);
        draw_text_aligned(dc, &gpu.styles.caption, "×", del_r, rgba(161, 161, 175, 0.80 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if interactive {
            push_hit(app, cx, sc, mx, cust_y, mw - 15.0, 21.0, UiAction::ApplyFocusCustomMix(mix.name.clone()));
            push_hit(app, cx, sc, del_r.left, cust_y, 15.0, 21.0, UiAction::DeleteFocusCustomMix(mix.name.clone()));
        }
        mx += mw + 5.0;
    }

    // Master Focus Volume Slider (unified Pure-OLED slider with hover/drag thumb)
    let fvol_y = (body_y + avail_h - 12.0).max(cust_y + 30.0);
    draw_vector_speaker(dc, right_x + 10.0, fvol_y, false, rgba(248, 250, 252, 0.78 * fade));
    let rb = app.focus_vol_rubber_band;
    let vx = right_x + 26.0;
    let vw = (right_w - 74.0).max(90.0);
    let vol_ratio = app.config.focus_sound_volume.clamp(0.0, 1.0);
    let (h_fvol, _) = app.control_anim(action_control_id(&UiAction::FocusSetVolume(0.0)));
    draw_oled_slider(
        dc,
        vx,
        vw,
        fvol_y,
        vol_ratio,
        h_fvol,
        app.dragging_focus_vol,
        false,
        fade,
        None,
        rb,
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &format!("{}%", (vol_ratio * 100.0).round() as u32),
        rect(right_x + right_w - 42.0, fvol_y - 10.0, right_x + right_w, fvol_y + 10.0),
        rgba(203, 213, 225, 0.80 * fade),
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );
    if interactive {
        push_hit_focus_vol(app, cx, sc, right_x + 24.0, fvol_y - 12.0, (right_w - 70.0).max(90.0), 24.0, UiAction::FocusSetVolume(vol_ratio));
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_focus_custom_duration_row(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    now_ms: u64,
    fade: f32,
    interactive: bool,
) {
    let set_w = 44.0_f32;
    let inp_r = rect(x, y, x + w - set_w - 6.0, y + 28.0);
    let set_r = rect(inp_r.right + 6.0, y, x + w, y + 28.0);
    let focused = app.focused_field == FocusedField::FocusCustomDuration;
    fill_rounded(
        dc,
        inp_r,
        10.0,
        if focused {
            rgba(26, 26, 29, fade)
        } else {
            rgba(18, 18, 20, fade)
        },
    );
    let caret = if focused && (now_ms / 480) % 2 == 0 { "|" } else { "" };
    let (txt, tcol) = if app.focus_custom_input.is_empty() {
        (
            format!("Custom MM:SS (e.g. 00:30){caret}"),
            rgba(161, 161, 175, if focused { 0.88 } else { 0.68 } * fade),
        )
    } else {
        (
            format!("{}{}", app.focus_custom_input, caret),
            rgba(248, 250, 252, 0.98 * fade),
        )
    };
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        &txt,
        rect(inp_r.left + 10.0, inp_r.top, inp_r.right - 8.0, inp_r.bottom),
        tcol,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    if interactive {
        push_hit(
            app,
            cx,
            sc,
            inp_r.left,
            inp_r.top,
            (inp_r.right - inp_r.left).max(40.0),
            28.0,
            UiAction::FocusCustomDurationFocus,
        );
    }

    let valid = crate::app::parse_custom_duration_mm_ss(&app.focus_custom_input).is_some();
    let (sh, _) = app.control_anim(action_control_id(&UiAction::FocusCustomDurationApply));
    fill_rounded(
        dc,
        set_r,
        10.0,
        if valid {
            rgba(248, 250, 252, lerp(0.90, 1.0, sh) * fade)
        } else {
            rgba(26, 26, 29, lerp(0.86, 1.0, sh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        "Set",
        set_r,
        if valid {
            rgba(10, 10, 12, fade)
        } else {
            rgba(203, 213, 225, 0.78 * fade)
        },
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(
            app,
            cx,
            sc,
            set_r.left,
            set_r.top,
            set_w,
            28.0,
            UiAction::FocusCustomDurationApply,
        );
    }
}

