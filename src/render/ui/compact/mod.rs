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
    HitTarget, HudKind, LightboxTarget, LiveActivity, MainNotchOwner, MascotContextOverride,
    NotchLifecycle, PhoneContinuityBanner, PillContentKey, ShelfMode, UiAction, CANVAS_LOGICAL_H,
    CANVAS_LOGICAL_W,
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

// =================================================================================================
// Compact Collapsed Pill & Smart HUD Popups
// =================================================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompactRightLaneLayout {
    pub dot_count: u8,
    pub priv_reserve: f32,
    pub eq_x: f32,
    pub text_max_right: f32,
}

/// Computes a dedicated outer-right padded lane for Privacy Guardian dots so visualizer bars,
/// track titles, and floating lyrics never overlap Mic/Camera dots across any compact pill state.
#[must_use]
pub fn compute_compact_right_lane(
    left: f32,
    pw: f32,
    show_mic: bool,
    show_cam: bool,
    has_visualizer: bool,
    extra_right_reserve: f32,
) -> CompactRightLaneLayout {
    let dot_count = u8::from(show_mic) + u8::from(show_cam);
    let base_priv_reserve = if dot_count == 0 {
        0.0
    } else {
        (dot_count as f32) * 12.0 + 8.0
    };
    let priv_reserve = base_priv_reserve + extra_right_reserve.max(0.0);
    let eq_x = left + pw - 32.0 - priv_reserve;
    let text_max_right = if has_visualizer {
        eq_x - 8.0
    } else {
        left + pw - 14.0 - priv_reserve
    };
    CompactRightLaneLayout {
        dot_count,
        priv_reserve,
        eq_x,
        text_max_right,
    }
}

/// Draws emerald Camera / amber Mic Privacy Guardian dots along the outer right margin of the closed pill
/// and returns the reserved horizontal width so adjacent text/visualizers never overlap them.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_compact_privacy_dots(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    left: f32,
    pw: f32,
    ph: f32,
    fade: f32,
) -> f32 {
    let show_cam = app.config.privacy_indicators_enabled && app.privacy.camera_active;
    let show_mic = app.config.privacy_indicators_enabled && app.privacy.mic_active;
    let mut dot_offset = 0.0_f32;
    if show_mic {
        let px = left + pw - 13.0 - dot_offset;
        draw_mic_privacy_dot(dc, app, cx, sc, px, ph * 0.5, 3.0, app.privacy.mic_muted, fade);
        dot_offset += 12.0;
    }
    if show_cam {
        let px = left + pw - 13.0 - dot_offset;
        paint_radial_glow(dc, px, ph * 0.5, 6.5, 6.5, rgba(48, 209, 88, 0.30 * fade));
        fill_rounded(
            dc,
            rect(px - 3.0, ph * 0.5 - 3.0, px + 3.0, ph * 0.5 + 3.0),
            3.0,
            rgba(48, 209, 88, fade),
        );
        push_hit(app, cx, sc, px - 9.0, ph * 0.5 - 9.0, 18.0, 18.0, UiAction::TogglePrivacyTooltip);
        dot_offset += 12.0;
    }
    let mut priv_reserve = if dot_offset > 0.0 { dot_offset + 8.0 } else { 0.0 };
    if (show_mic || show_cam) && app.privacy_tooltip_open {
        let mut tip_parts: Vec<String> = Vec::new();
        if show_mic {
            tip_parts.push(app.privacy.mic_app.clone().unwrap_or_else(|| "Mic".to_string()));
        }
        if show_cam {
            let cam_n = app.privacy.camera_app.clone().unwrap_or_else(|| "Cam".to_string());
            if !tip_parts.iter().any(|p| p == &cam_n) {
                tip_parts.push(cam_n);
            }
        }
        let tip_txt = tip_parts.join(" · ");
        let tip_w = (tip_txt.chars().count() as f32 * 5.8).clamp(32.0, (pw * 0.36).max(40.0)) + 12.0;
        let tip_r = rect(
            (left + pw - 12.0 - priv_reserve - tip_w).max(left + 44.0),
            ph * 0.5 - 9.0,
            left + pw - 12.0 - priv_reserve,
            ph * 0.5 + 9.0,
        );
        if tip_r.right - tip_r.left >= 28.0 {
            fill_rounded(dc, tip_r, 9.0, rgba(26, 26, 29, 0.96 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &tip_txt,
                rect(tip_r.left + 5.0, tip_r.top, tip_r.right - 5.0, tip_r.bottom),
                rgba(244, 244, 245, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            push_hit(app, cx, sc, tip_r.left, tip_r.top, tip_r.right - tip_r.left, 18.0, UiAction::TogglePrivacyTooltip);
            priv_reserve += (tip_r.right - tip_r.left) + 5.0;
        }
    }
    priv_reserve
}

pub(super) unsafe fn draw_compact_content(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    raw_left: f32,
    raw_pw: f32,
    ph: f32,
    fade: f32,
) {
    let now = get_tick_ms();
    let is_eyes_isolated = app.lifecycle == NotchLifecycle::EyesPeek
        || (app.lifecycle == NotchLifecycle::Hidden && app.eyes_peek_isolated);

    let is_dual_pill = !is_eyes_isolated
        && app.config.shape_mode == crate::config::NotchShapeMode::PermanentSplitDualPill
        && app.expand_t.value < 0.20
        && !app.notif_reply_open
        && !app.phone_notif_reply_open;

    let (left, pw, dual_right_opt) = if is_dual_pill {
        let (dlx, dlw, drx, drw) = crate::render::geometry::compute_dual_pill_rects(cx, raw_pw, 10.0);
        (dlx, dlw, Some((drx, drw)))
    } else {
        (raw_left, raw_pw, None)
    };

    let is_notif_pill = app.has_active_notification(now)
        || (app.is_hud_active(now)
            && app.hud_kind == Some(HudKind::PhoneContinuity)
            && app.phone_notif_banner.is_some());
    let expand_target = if app.has_prayer_reminder(now) {
        CarouselPage::Prayer
    } else if app.rec_banner_until_ms.is_some_and(|u| now < u) {
        CarouselPage::Record
    } else if app.ai_busy || app.voice_visual.active {
        CarouselPage::Ai
    } else {
        app.default_open_page()
    };
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);

    if let Some((drx, drw)) = dual_right_opt {
        if is_notif_pill {
            push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::OpenNotifInbox);
            push_hit(app, cx, sc, drx, 0.0, drw, ph, UiAction::OpenNotifInbox);
        } else {
            push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::ExpandTo(expand_target));
            push_hit(app, cx, sc, drx, 0.0, drw, ph, UiAction::ExpandTo(expand_target));
        }
        let r_priv = draw_compact_privacy_dots(gpu, dc, app, cx, sc, drx, drw, ph, fade);
        let r_right_lim = drx + drw - 10.0 - r_priv;
        if app.config.visualizer_enabled && app.media.has_session && r_right_lim - (drx + 10.0) >= 18.0 {
            draw_mini_spectrum_styled(
                dc,
                &app.spectrum,
                drx + 10.0,
                ph * 0.5 + 5.5,
                app.media.is_playing,
                app.config.visualizer_style,
                app.phase_radians as f32,
                app.is_ultra_battery_saver()
                    || app.config.motion_preset == MotionPreset::ReducedMotion,
                rgba_f(acc_r, acc_g, acc_b, fade),
                fade,
            );
        } else if r_right_lim - (drx + 8.0) >= 24.0 {
            let st = unsafe { GetLocalTime() };
            let time_s = if app.config.clock_12h_format {
                let h12 = match st.wHour % 12 { 0 => 12, v => v };
                format!("{h12}:{:02}", st.wMinute)
            } else {
                format!("{:02}:{:02}", st.wHour, st.wMinute)
            };
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.small,
                &time_s,
                rect(drx + 8.0, 0.0, r_right_lim, ph),
                rgba(244, 244, 248, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        }
    } else if is_notif_pill {
        push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::OpenNotifInbox);
    } else {
        push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::ExpandTo(expand_target));
    }

    // Standalone Eyes-Only Peek Pill: ONLY expressive cute mascot eyes across enter/dwell/exit
    if is_eyes_isolated {
        let eye_scale = 1.24 * app.config.mascot_eye_size.clamp(0.6, 1.6);
        draw_mascot_eyes(gpu, dc, app, cx, ph * 0.5 + 0.5, fade, eye_scale);
        return;
    }

    if let Some(wid) = app.widget_dock_hover {
        let dh = app.widget_dock_hover_t.value.clamp(0.15, 1.0);
        let pill_r = rect(left + 6.0, 6.0, left + pw - 6.0, ph - 6.0);
        stroke_rounded(
            dc,
            pill_r,
            (ph - 12.0).max(8.0) * 0.5,
            rgba_f(acc_r, acc_g, acc_b, 0.85 * dh * fade),
            1.35,
        );
        widgets_page::draw_dock_in_glyph(
            dc,
            left + 26.0,
            ph * 0.5,
            rgba_f(acc_r, acc_g, acc_b, 0.98 * fade),
        );
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            &format!("Drop to Dock {}", wid.short_label()),
            rect(left + 38.0, 0.0, left + pw - 14.0, ph),
            rgba(244, 246, 252, 0.98 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        return;
    }

    if app.drag_hover {
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            "Drop onto Shelf or onto Ask AI",
            rect(left + 14.0, 0.0, left + pw - 14.0, ph),
            rgba(186, 230, 253, fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        return;
    }

    if let Some(snap) = &app.prayer.snapshot {
        if let Some(kind) = snap.active_reminder.filter(|_| now < snap.reminder_expires_tick) {
            fill_rounded(
                dc,
                rect(left + 14.0, ph * 0.5 - 4.0, left + 22.0, ph * 0.5 + 4.0),
                4.0,
                rgba(52, 211, 153, fade),
            );
            let msg = if snap.reminder_is_pre_10m {
                format!("{} in 10m  ·  {}", kind.label(), app.config.prayer.city)
            } else {
                format!("{} Time  ·  {}", kind.label(), app.config.prayer.city)
            };
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &msg,
                rect(left + 28.0, 0.0, left + pw - 42.0, ph),
                rgba(167, 243, 208, fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let bx = left + pw - 34.0;
            let by = ph * 0.5 - 10.0;
            fill_rounded(dc, rect(bx, by, bx + 22.0, by + 20.0), 10.0, rgba(255, 255, 255, 0.14 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "OK",
                rect(bx, by, bx + 22.0, by + 20.0),
                rgba(255, 255, 255, fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            push_hit(app, cx, sc, bx, by, 22.0, 20.0, UiAction::PrayerDismissAlert);
            return;
        }
    }

    if let Some(ref label) = app.focus_nudge_label.clone() {
        fill_rounded(
            dc,
            rect(left + 13.0, ph * 0.5 - 4.0, left + 21.0, ph * 0.5 + 4.0),
            4.0,
            rgba(251, 191, 36, fade),
        );
        let msg = format!("Stay focused — {label} detected");
        let snz_r = rect(left + pw - 74.0, ph * 0.5 - 11.0, left + pw - 10.0, ph * 0.5 + 11.0);
        let foc_r = rect(snz_r.left - 80.0, ph * 0.5 - 11.0, snz_r.left - 4.0, ph * 0.5 + 11.0);
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            &msg,
            rect(left + 27.0, 0.0, foc_r.left - 6.0, ph),
            rgba(254, 243, 199, 0.96 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        fill_rounded(dc, foc_r, 11.0, rgba(52, 211, 153, 0.24 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Back to Focus",
            foc_r,
            rgba(167, 243, 208, 0.98 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        fill_rounded(dc, snz_r, 11.0, rgba(255, 255, 255, 0.12 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Snooze 5m",
            snz_r,
            rgba(244, 244, 248, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        push_hit(app, cx, sc, foc_r.left, foc_r.top, foc_r.right - foc_r.left, 22.0, UiAction::FocusGuardBackToFocus);
        push_hit(app, cx, sc, snz_r.left, snz_r.top, snz_r.right - snz_r.left, 22.0, UiAction::FocusGuardSnooze5m);
        return;
    }

    // Live Windows Toast Notification Pill (Pure OLED + Crisp App Avatar + BiDi RTL/LTR + Inline Reply)
    if app.has_active_notification(now) {
        if let Some(notif) = app.active_notification.clone() {
            let row_h = if app.notif_reply_open { 52.0 } else { ph };
            let brand_rgb = notif_app_brand_rgb(&notif.app_name);
            let strip_fallback = (
                (acc_r * 255.0).round().clamp(0.0, 255.0) as u8,
                (acc_g * 255.0).round().clamp(0.0, 255.0) as u8,
                (acc_b * 255.0).round().clamp(0.0, 255.0) as u8,
            );
            let (sr, sg, sb) = resolve_notification_app_accent_rgb(&notif.app_name, strip_fallback);
            fill_rounded(
                dc,
                rect(left + 7.0, 8.0, left + 9.0, row_h - 8.0),
                1.0,
                rgba(sr, sg, sb, 0.94 * fade),
            );
            let av_sz = 28.0_f32;
            let av_x = left + 14.0;
            let av_y = (row_h - av_sz) * 0.5;
            draw_notif_app_avatar(
                gpu,
                dc,
                &notif.app_name,
                false,
                brand_rgb,
                rect(av_x, av_y, av_x + av_sz, av_y + av_sz),
                fade,
            );

            // Right-aligned action controls (Reply, Mute App, Dismiss) with generous breathing room
            let btn_y = (row_h - 22.0) * 0.5;
            let bx = left + pw - 32.0;
            let dis_act = if notif.id != 0 {
                UiAction::NotificationDismissOs(notif.id)
            } else {
                UiAction::NotificationDismiss
            };
            let (dh, _) = app.control_anim(action_control_id(&dis_act));
            fill_rounded(
                dc,
                rect(bx, btn_y, bx + 22.0, btn_y + 22.0),
                11.0,
                rgba(26, 26, 29, lerp(0.85, 1.0, dh) * fade),
            );
            draw_vector_close_x(
                dc,
                bx + 11.0,
                btn_y + 11.0,
                rgba(226, 232, 240, lerp(0.76, 0.98, dh) * fade),
            );
            push_hit(app, cx, sc, bx, btn_y, 22.0, 22.0, dis_act);

            let mut text_right = bx - 8.0;
            if !app.notif_reply_open {
                let mx = bx - 28.0;
                let m_act = UiAction::NotificationMuteApp(notif.app_name.clone());
                let (mh, _) = app.control_anim(action_control_id(&m_act));
                fill_rounded(
                    dc,
                    rect(mx, btn_y, mx + 22.0, btn_y + 22.0),
                    11.0,
                    rgba(26, 26, 29, lerp(0.75, 1.0, mh) * fade),
                );
                let mb_cx = mx + 11.0;
                let mb_cy = btn_y + 11.0;
                draw_vector_bell(dc, mb_cx, mb_cy, rgba(203, 213, 225, lerp(0.70, 0.96, mh) * fade));
                if let Ok(sb) = dc.CreateSolidColorBrush(&rgba(248, 113, 113, lerp(0.75, 0.96, mh) * fade), None) {
                    dc.DrawLine(Vector2::new(mb_cx - 4.5, mb_cy + 4.5), Vector2::new(mb_cx + 4.5, mb_cy - 4.5), &sb, 1.35, None);
                }
                push_hit(app, cx, sc, mx, btn_y, 22.0, 22.0, m_act);

                let rx = mx - 48.0;
                let (rh, _) = app.control_anim(action_control_id(&UiAction::NotificationStartReply));
                fill_rounded(
                    dc,
                    rect(rx, btn_y, rx + 42.0, btn_y + 22.0),
                    11.0,
                    rgba(26, 26, 29, lerp(0.88, 1.0, rh) * fade),
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    "Reply",
                    rect(rx, btn_y, rx + 42.0, btn_y + 22.0),
                    rgba(248, 250, 252, 0.96 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                push_hit(app, cx, sc, rx, btn_y, 42.0, 22.0, UiAction::NotificationStartReply);
                text_right = rx - 10.0;
            }

            let text_left = av_x + av_sz + 10.0;
            let hdr_str = if notif.title.is_empty() {
                notif.app_name.clone()
            } else if notif.app_name.is_empty() {
                notif.title.clone()
            } else {
                format!("{} · {}", notif.title, notif.app_name)
            };
            let marquee_on = !app.is_ultra_battery_saver();
            let container_moving = !app.pill_w.is_settled()
                || app.pill_trans_active
                || !app.pill_trans_t.is_settled()
                || !app.expand_t.is_settled();
            let marquee_speed = app.config.marquee_speed_px_s;
            let cursor_in_pill = app.mouse_inside_notch || app.hovered;
            let ctx_key = 0x1000_u64.wrapping_add(u64::from(notif.id));
            if notif.body.is_empty() {
                let dst = rect(text_left, 4.0, text_right, row_h - 4.0);
                let hov = cursor_in_pill && cursor_in_logical_rect(app.cursor_pos, app.notch_top_y_dip, cx, sc, dst);
                let mut trk = std::mem::take(&mut app.compact_marquee);
                draw_text_marquee_tracked(
                    gpu,
                    dc,
                    &gpu.styles.bold,
                    &mut trk,
                    &hdr_str,
                    ctx_key,
                    dst,
                    rgba(248, 250, 252, 0.98 * fade),
                    now,
                    container_moving,
                    marquee_on,
                    marquee_speed,
                    hov,
                );
                app.compact_marquee = trk;
            } else {
                let body_str = notif.body.clone();
                let dst_h = rect(text_left, 5.0, text_right, row_h * 0.50);
                let hov_h = cursor_in_pill && cursor_in_logical_rect(app.cursor_pos, app.notch_top_y_dip, cx, sc, dst_h);
                let mut trk_h = std::mem::take(&mut app.compact_marquee);
                draw_text_marquee_tracked(
                    gpu,
                    dc,
                    &gpu.styles.bold,
                    &mut trk_h,
                    &hdr_str,
                    ctx_key,
                    dst_h,
                    rgba(248, 250, 252, 0.98 * fade),
                    now,
                    container_moving,
                    marquee_on,
                    marquee_speed,
                    hov_h,
                );
                app.compact_marquee = trk_h;
                let dst_b = rect(text_left, row_h * 0.48, text_right, row_h - 5.0);
                let hov_b = cursor_in_pill && cursor_in_logical_rect(app.cursor_pos, app.notch_top_y_dip, cx, sc, dst_b);
                let mut trk_b = std::mem::take(&mut app.compact_sub_marquee);
                draw_text_marquee_tracked(
                    gpu,
                    dc,
                    &gpu.styles.small,
                    &mut trk_b,
                    &body_str,
                    ctx_key,
                    dst_b,
                    rgba(226, 232, 240, 0.88 * fade),
                    now,
                    container_moving,
                    marquee_on,
                    marquee_speed,
                    hov_b,
                );
                app.compact_sub_marquee = trk_b;
            }

            // Row 2: Polished Inline Quick Reply Bar
            if app.notif_reply_open && ph > 64.0 {
                let bar_top = row_h + 4.0;
                let bar_bot = ph - 8.0;
                let send_r = rect(left + pw - 74.0, bar_top, left + pw - 12.0, bar_bot);
                let ir = rect(left + 14.0, bar_top, send_r.left - 8.0, bar_bot);
                fill_rounded(dc, ir, 11.0, rgba(18, 18, 20, 0.98 * fade));
                let caret = if (now / 480) % 2 == 0 && app.focused_field == FocusedField::NotificationReply { "|" } else { "" };
                let (txt, tcol) = if app.notif_reply_text.is_empty() {
                    (format!("Reply to {}...{caret}", if notif.title.is_empty() { &notif.app_name } else { &notif.title }), rgba(161, 161, 175, 0.72 * fade))
                } else {
                    (format!("{}{}", app.notif_reply_text, caret), rgba(248, 250, 252, 0.98 * fade))
                };
                draw_text_content_bidi(
                    dc,
                    &gpu.styles.small,
                    &txt,
                    rect(ir.left + 10.0, ir.top, ir.right - 10.0, ir.bottom),
                    tcol,
                    true,
                );
                push_hit(app, cx, sc, ir.left, ir.top, (ir.right - ir.left).max(40.0), (ir.bottom - ir.top).max(22.0), UiAction::NotificationStartReply);
                let (sh, _) = app.control_anim(action_control_id(&UiAction::NotificationSendReply));
                let has_txt = !app.notif_reply_text.trim().is_empty();
                fill_rounded(
                    dc,
                    send_r,
                    11.0,
                    if has_txt {
                        rgba(248, 250, 252, lerp(0.90, 1.0, sh) * fade)
                    } else {
                        rgba(26, 26, 29, lerp(0.90, 1.0, sh) * fade)
                    },
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.bold,
                    "Send",
                    send_r,
                    if has_txt { rgba(10, 10, 12, fade) } else { rgba(226, 232, 240, 0.80 * fade) },
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                push_hit(app, cx, sc, send_r.left, send_r.top, send_r.right - send_r.left, send_r.bottom - send_r.top, UiAction::NotificationSendReply);
            }
            return;
        }
    }

    // Zero-Flicker Dedicated Phone Transfer Pill (active progress + 1.2s emerald completion hold)
    if app.is_phone_transfer_pill_active(now) {
        let smooth_p = app.phone_progress_smooth.value.clamp(0.0, 1.0);
        let snap = app.phone_progress_snap.clone();
        let is_done_hold = !snap.active && snap.finished && snap.success;
        let file_lbl = if !snap.file_name.is_empty() {
            snap.file_name.as_str()
        } else if !app.phone_transfer_last_filename.is_empty() {
            app.phone_transfer_last_filename.as_str()
        } else {
            "File transfer"
        };
        let is_sending = if snap.active { snap.sending } else { app.phone_transfer_last_sending };
        if is_done_hold {
            let emerald = rgba(52, 211, 153, fade);
            draw_circular_progress_ring(
                dc,
                left + 20.0,
                ph * 0.5,
                8.0,
                1.0,
                2.2,
                emerald,
                rgba(52, 211, 153, 0.22 * fade),
            );
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                if is_sending { "Sent ✓" } else { "Received ✓" },
                rect(left + 35.0, 0.0, left + 128.0, ph),
                rgba(110, 231, 183, 0.98 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                file_lbl,
                rect(left + 128.0, 0.0, left + pw - 16.0, ph),
                rgba(244, 244, 248, 0.92 * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
        } else {
            let tint = rgba(56, 189, 248, fade);
            draw_circular_progress_ring(
                dc,
                left + 20.0,
                ph * 0.5,
                7.5,
                smooth_p.max(0.03),
                2.0,
                tint,
                rgba(255, 255, 255, 0.16 * fade),
            );
            let action_txt = if snap.total_files > 1 {
                format!(
                    "{} ({}/{}) · {}",
                    if is_sending { "Sending" } else { "Receiving" },
                    snap.file_idx.max(1),
                    snap.total_files,
                    file_lbl
                )
            } else {
                format!("{} {}", if is_sending { "Sending" } else { "Receiving" }, file_lbl)
            };
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.bold,
                &action_txt,
                rect(left + 35.0, 0.0, left + pw - 118.0, ph - 4.0),
                rgba(248, 250, 252, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let pct_num = (smooth_p * 100.0).round().clamp(0.0, 100.0) as u32;
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                118,
                &gpu.styles.bold,
                &format!("{pct_num}%"),
                rect(left + pw - 116.0, 0.0, left + pw - 74.0, ph - 4.0),
                tint,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
            let route_lbl = if snap.via_route.is_empty() { "Phone Drop" } else { snap.via_route.as_str() };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                route_lbl,
                rect(left + pw - 72.0, 0.0, left + pw - 14.0, ph - 4.0),
                tint,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
            let track = rect(left + 26.0, ph - 5.5, left + pw - 16.0, ph - 3.0);
            fill_rounded(dc, track, 1.5, rgba(255, 255, 255, 0.12 * fade));
            let fill_w = ((track.right - track.left) * smooth_p).max(4.0);
            fill_rounded(dc, rect(track.left, track.top, track.left + fill_w, track.bottom), 1.5, tint);
        }
        return;
    }

    if let Some(hud) = app.hud_kind.filter(|_| now < app.hud_until_tick) {
        draw_compact_hud(gpu, dc, app, cx, sc, left, pw, ph, fade, hud);
        return;
    }

    // Floating Collapsed Lyrics Pill (animated vertical lyric cross-glide + dynamic pill width)
    app.float_lyrics_bounds_dip = None;
    if app.is_floating_lyrics_pill(now) {
        app.float_lyrics_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            left,
            0.0,
            left + pw,
            ph,
        ));
        let art_size = (ph - 12.0).clamp(18.0, 24.0);
        let art_x = left + 12.0;
        let art_y = (ph - art_size) * 0.5;
        app.last_compact_art_rect = Some((art_x, art_y, art_size, art_size, 5.0));
        let morphing_music_art = app.expand_t.value > 0.02
            && app.expand_t.value < 0.98
            && app.active_page == CarouselPage::Music
            && gpu.media_art_bmp.is_some();
        if !morphing_music_art {
            if app.config.compact_album_progress_ring && app.media.duration_ms > 0 {
                let ratio = (app.media.live_position_ms() as f32 / app.media.duration_ms.max(1) as f32)
                    .clamp(0.0, 1.0);
                let ring_cx = art_x + art_size * 0.5;
                let ring_cy = art_y + art_size * 0.5;
                let ring_r = art_size * 0.5 + 3.0;
                if app.config.theme != crate::config::ThemeKind::PureStealth {
                    paint_radial_glow(
                        dc,
                        ring_cx,
                        ring_cy,
                        ring_r + 3.5,
                        ring_r + 3.5,
                        rgba_f(acc_r, acc_g, acc_b, 0.28 * fade),
                    );
                }
                draw_circular_progress_ring(
                    dc,
                    ring_cx,
                    ring_cy,
                    ring_r,
                    ratio.max(0.02),
                    1.6,
                    rgba_f(acc_r, acc_g, acc_b, 0.95 * fade),
                    rgba(255, 255, 255, 0.14 * fade),
                );
            }
            if let Some(bmp) = &gpu.media_art_bmp {
                draw_rounded_bitmap(dc, bmp, rect(art_x, art_y, art_x + art_size, art_y + art_size), 5.0, fade);
            } else {
                draw_vector_note(dc, rect(art_x, art_y, art_x + art_size, art_y + art_size), rgba_f(acc_r, acc_g, acc_b, fade));
            }
        }

        let show_cam = !is_dual_pill && app.config.privacy_indicators_enabled && app.privacy.camera_active;
        let show_mic = !is_dual_pill && app.config.privacy_indicators_enabled && app.privacy.mic_active;
        let priv_reserve = if is_dual_pill {
            0.0
        } else {
            draw_compact_privacy_dots(gpu, dc, app, cx, sc, left, pw, ph, fade)
        };
        let lane = compute_compact_right_lane(
            left,
            pw,
            show_mic,
            show_cam,
            app.config.visualizer_enabled && !is_dual_pill,
            0.0,
        );
        let effective_priv = priv_reserve.max(lane.priv_reserve);
        let eq_x = left + pw - 32.0 - effective_priv;
        if app.config.visualizer_enabled && !is_dual_pill {
            draw_mini_spectrum_styled(
                dc,
                &app.spectrum,
                eq_x,
                ph * 0.5 + 5.5,
                true,
                app.config.visualizer_style,
                app.phase_radians as f32,
                app.is_ultra_battery_saver()
                    || app.config.motion_preset == MotionPreset::ReducedMotion,
                rgba_f(acc_r, acc_g, acc_b, fade),
                fade,
            );
        }

        let fallback: String;
        let cur_line = if app.float_lyric_cur.is_empty() {
            if let Some(line) = app.current_lyric_line() {
                line
            } else {
                fallback = format!("{} — {}", app.media.title, app.media.artist);
                &fallback
            }
        } else {
            app.float_lyric_cur.as_str()
        };

        let tx_right = if is_dual_pill {
            left + pw - 12.0
        } else if app.config.visualizer_enabled {
            eq_x - 8.0
        } else {
            left + pw - 14.0 - effective_priv
        };
        let tx_rect = rect(art_x + art_size + 8.0, 0.0, tx_right.max(art_x + art_size + 24.0), ph);
        dc.PushAxisAlignedClip(&rect(tx_rect.left, 2.0, tx_rect.right, ph - 2.0), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        let lt = app.float_lyric_t.value.clamp(0.0, 1.0);
        let line_prog = if app.current_lyrics.state == LyricsState::Synced {
            if let Some(ci) = app.lyric_active_idx {
                crate::widgets::lyrics::compute_lyric_line_progress(
                    &app.current_lyrics.lines,
                    ci,
                    (app.media.live_position_ms() + app.lyrics_offset_ms).max(0),
                )
            } else {
                lt
            }
        } else {
            ((now % 3_200) as f32 / 3_200.0).clamp(0.0, 1.0)
        };
        draw_floating_lyrics_styled_opts(
            &gpu.dwrite,
            dc,
            &gpu.styles.bold,
            &gpu.styles.pixel,
            tx_rect,
            cur_line,
            &app.float_lyric_prev,
            app.config.floating_lyrics_style,
            lt,
            line_prog,
            app.float_lyric_anim_s,
            fade,
            (acc_r, acc_g, acc_b),
            !app.is_ultra_battery_saver(),
        );
        dc.PopAxisAlignedClip();
        return;
    }

    // Standard Compact Pill
    let art_size = (ph - 12.0).clamp(16.0, 22.0);
    let art_x = left + 14.0;
    let art_y = (ph - art_size) * 0.5;

    let priv_reserve = if is_dual_pill {
        0.0
    } else {
        draw_compact_privacy_dots(gpu, dc, app, cx, sc, left, pw, ph, fade)
    };

    if app.voice_visual.active {
        fill_rounded(
            dc,
            rect(art_x, ph * 0.5 - 4.0, art_x + 8.0, ph * 0.5 + 4.0),
            4.0,
            rgba(244, 63, 94, fade),
        );
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            &format!("Listening {:.1}s", app.voice_visual.duration_secs),
            rect(art_x + 14.0, 0.0, left + pw - 20.0 - priv_reserve, ph),
            rgba(254, 205, 211, fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        return;
    }

    // Main Central Closed Notch Ownership: Media > Focus > Recording > Idle
    let owner = app.main_notch_owner();

    // Recorder 3-second Countdown inside compact pill (only when Recording owns main Notch)
    if owner == MainNotchOwner::Recording {
        if let Some(until) = app.rec_countdown_until_ms {
            let rem_ms = until.saturating_sub(now);
            let digit = ((rem_ms + 999) / 1000).clamp(1, 3);
            let sub_frac = ((rem_ms % 1000) as f32 / 1000.0).clamp(0.0, 1.0);
            let pulse = 0.75 + 0.35 * sub_frac;
            paint_radial_glow(dc, art_x + 6.0, ph * 0.5, 10.0, 10.0, rgba(244, 63, 94, 0.45 * fade));
            fill_rounded(dc, rect(art_x + 2.0, ph * 0.5 - 4.0, art_x + 10.0, ph * 0.5 + 4.0), 4.0, rgba(244, 63, 94, fade));
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &format!("Starting {} in", app.config.recorder.format.short_label()),
                rect(art_x + 16.0, 0.0, left + pw - 96.0, ph),
                rgba(255, 255, 255, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let num_r = rect(left + pw - 96.0, 0.0, left + pw - 62.0, ph);
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                105,
                &gpu.styles.title,
                &format!("{digit}"),
                num_r,
                rgba(251, 113, 133, (0.80 + 0.20 * pulse).min(1.0) * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
            );
            let cancel_r = rect(left + pw - 58.0, ph * 0.5 - 10.0, left + pw - 10.0, ph * 0.5 + 10.0);
            fill_rounded(dc, cancel_r, 10.0, rgba(255, 255, 255, 0.14 * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "Cancel", cancel_r, rgba(255, 255, 255, 0.92 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            push_hit(app, cx, sc, cancel_r.left, cancel_r.top, 48.0, 20.0, UiAction::RecorderCancelCountdown);
            return;
        }
        if app.rec_state.active {
            let is_paused = app.rec_state.paused;
            let pulse = if is_paused { 0.85 } else { 0.55 + 0.45 * (app.spinner_radians * 1.1).sin() };
            let dot_col = if is_paused { rgba(251, 191, 36, fade) } else { rgba(244, 63, 94, fade) };
            let rec_ring_frac = if app.config.recorder.max_duration_secs > 0 {
                (app.rec_state.elapsed_secs / app.config.recorder.max_duration_secs as f32).clamp(0.02, 1.0)
            } else {
                ((app.rec_state.elapsed_secs % 60.0) / 60.0).clamp(0.04, 1.0)
            };
            paint_radial_glow(dc, art_x + 7.5, ph * 0.5, 10.0, 10.0, rgba_f(dot_col.r, dot_col.g, dot_col.b, 0.32 * pulse * fade));
            draw_circular_progress_ring(
                dc,
                art_x + 7.5,
                ph * 0.5,
                7.2,
                rec_ring_frac,
                1.8,
                rgba(244, 63, 94, 0.94 * fade),
                rgba(255, 255, 255, 0.14 * fade),
            );
            fill_rounded(dc, rect(art_x + 4.0, ph * 0.5 - 3.5, art_x + 11.0, ph * 0.5 + 3.5), 3.5, dot_col);
            let secs = app.rec_state.elapsed_secs as u64;
            let prefix = if is_paused { "PAUSED" } else { app.rec_state.format_label.as_str() };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                prefix,
                rect(art_x + 19.0, 0.0, art_x + 70.0, ph),
                rgba(254, 205, 211, fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                106,
                &gpu.styles.small,
                &format!("{:02}:{:02}", secs / 60, secs % 60),
                rect(art_x + 66.0, 0.0, left + pw - 90.0 - priv_reserve, ph),
                rgba(254, 205, 211, fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
            );
            let pause_r = rect(left + pw - 86.0 - priv_reserve, ph * 0.5 - 10.0, left + pw - 56.0 - priv_reserve, ph * 0.5 + 10.0);
            fill_rounded(dc, pause_r, 10.0, rgba(255, 255, 255, 0.16 * fade));
            if is_paused {
                draw_vector_play(dc, (pause_r.left + pause_r.right) * 0.5, ph * 0.5, rgba(255, 255, 255, fade));
            } else {
                draw_vector_pause(dc, (pause_r.left + pause_r.right) * 0.5, ph * 0.5, rgba(255, 255, 255, fade));
            }
            push_hit(app, cx, sc, pause_r.left, pause_r.top, 30.0, 20.0, UiAction::RecorderTogglePause);

            let stop_r = rect(left + pw - 52.0 - priv_reserve, ph * 0.5 - 10.0, left + pw - 12.0 - priv_reserve, ph * 0.5 + 10.0);
            fill_rounded(dc, stop_r, 10.0, rgba(244, 63, 94, 0.88 * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "Stop", stop_r, rgba(255, 255, 255, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            push_hit(app, cx, sc, stop_r.left, stop_r.top, 40.0, 20.0, UiAction::RecorderStop);
            return;
        }
    }

    if owner == MainNotchOwner::Focus {
        if let Some((t_mode, time_str, is_running, is_break)) = app.left_island_timer_snapshot() {
            push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::ExpandTo(CarouselPage::Focus));
            let dot_cy = ph * 0.5;
            let dot_cx = art_x + 7.5;
            let accent = if !is_running {
                rgba(148, 163, 184, 0.88 * fade)
            } else if is_break {
                rgba(251, 191, 36, 0.96 * fade)
            } else if t_mode == FocusTimerMode::Timer {
                rgba(56, 189, 248, 0.96 * fade)
            } else {
                rgba(52, 211, 153, 0.96 * fade)
            };
            let foc_ring_frac = app.left_island_progress_frac().max(0.03);
            draw_circular_progress_ring(
                dc,
                dot_cx,
                dot_cy,
                7.2,
                foc_ring_frac,
                1.8,
                accent,
                rgba(255, 255, 255, 0.14 * fade),
            );
            if is_running {
                fill_rounded(
                    dc,
                    rect(dot_cx - 2.6, dot_cy - 2.6, dot_cx + 2.6, dot_cy + 2.6),
                    2.6,
                    accent,
                );
            }
            let lbl = if is_break { "Break" } else { t_mode.label() };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                lbl,
                rect(art_x + 19.0, 0.0, left + pw - 96.0 - priv_reserve, ph),
                rgba(244, 244, 248, 0.92 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let text_col = if !is_running {
                rgba(203, 213, 225, 0.92 * fade)
            } else if is_break {
                rgba(253, 230, 138, 0.98 * fade)
            } else if t_mode == FocusTimerMode::Timer {
                rgba(186, 230, 253, 0.98 * fade)
            } else {
                rgba(209, 250, 229, 0.98 * fade)
            };
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                117,
                &gpu.styles.bold,
                &time_str,
                rect(left + pw - 92.0 - priv_reserve, 0.0, left + pw - 14.0 - priv_reserve, ph),
                text_col,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
            return;
        }
    }

    if app.live_state.active {
        let speaking = app.live_state.conn_state == LiveConnectionState::Speaking;
        let dot_col = match app.live_state.conn_state {
            LiveConnectionState::Speaking => rgba(56, 189, 248, fade),
            LiveConnectionState::Listening => rgba(52, 211, 153, fade),
            _ => rgba(251, 191, 36, fade),
        };
        let amp = app.live_state.voice_amp.clamp(0.0, 1.0);
        paint_radial_glow(
            dc,
            art_x + 5.0,
            ph * 0.5,
            9.0 + amp * 5.0,
            9.0 + amp * 5.0,
            rgba_f(dot_col.r, dot_col.g, dot_col.b, 0.42 * fade),
        );
        fill_rounded(
            dc,
            rect(art_x + 1.0, ph * 0.5 - 4.0, art_x + 9.0, ph * 0.5 + 4.0),
            4.0,
            dot_col,
        );
        let status_txt = if speaking {
            "Live · Speaking"
        } else if app.live_state.mic_muted {
            "Live · Muted"
        } else {
            app.live_state.conn_state.label()
        };
        let end_r = rect(
            left + pw - 52.0 - priv_reserve,
            ph * 0.5 - 10.0,
            left + pw - 10.0 - priv_reserve,
            ph * 0.5 + 10.0,
        );
        let mute_r = rect(end_r.left - 44.0, ph * 0.5 - 10.0, end_r.left - 4.0, ph * 0.5 + 10.0);
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            status_txt,
            rect(art_x + 15.0, 0.0, mute_r.left - 6.0, ph),
            rgba(240, 253, 250, 0.95 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        fill_rounded(
            dc,
            mute_r,
            10.0,
            if app.live_state.mic_muted {
                rgba(251, 191, 36, 0.28 * fade)
            } else {
                rgba(255, 255, 255, 0.14 * fade)
            },
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            if app.live_state.mic_muted { "Unmute" } else { "Mute" },
            mute_r,
            rgba(255, 255, 255, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        push_hit(app, cx, sc, mute_r.left, mute_r.top, 40.0, 20.0, UiAction::AiLiveToggleMicMute);

        fill_rounded(dc, end_r, 10.0, rgba(244, 63, 94, 0.80 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "End",
            end_r,
            rgba(255, 255, 255, fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        push_hit(app, cx, sc, end_r.left, end_r.top, 42.0, 20.0, UiAction::AiLiveStop);
        return;
    }

    if app.media.has_session {
        app.last_compact_art_rect = Some((art_x, art_y, art_size, art_size, 5.0));
        let morphing_music_art = app.expand_t.value > 0.02
            && app.expand_t.value < 0.98
            && app.active_page == CarouselPage::Music
            && gpu.media_art_bmp.is_some();
        if !morphing_music_art {
            if app.config.compact_album_progress_ring && app.media.duration_ms > 0 {
                let ratio = (app.media.live_position_ms() as f32 / app.media.duration_ms.max(1) as f32)
                    .clamp(0.0, 1.0);
                let ring_cx = art_x + art_size * 0.5;
                let ring_cy = art_y + art_size * 0.5;
                let ring_r = art_size * 0.5 + 3.0;
                if app.config.theme != crate::config::ThemeKind::PureStealth {
                    paint_radial_glow(
                        dc,
                        ring_cx,
                        ring_cy,
                        ring_r + 3.5,
                        ring_r + 3.5,
                        rgba_f(acc_r, acc_g, acc_b, 0.28 * fade),
                    );
                }
                draw_circular_progress_ring(
                    dc,
                    ring_cx,
                    ring_cy,
                    ring_r,
                    ratio.max(0.02),
                    1.6,
                    rgba_f(acc_r, acc_g, acc_b, 0.95 * fade),
                    rgba(255, 255, 255, 0.14 * fade),
                );
            }
            if let Some(bmp) = &gpu.media_art_bmp {
                draw_rounded_bitmap(dc, bmp, rect(art_x, art_y, art_x + art_size, art_y + art_size), 5.0, fade);
            } else {
                draw_vector_note(dc, rect(art_x, art_y, art_x + art_size, art_y + art_size), rgba_f(acc_r, acc_g, acc_b, fade));
            }
        }
        let show_cam = !is_dual_pill && app.config.privacy_indicators_enabled && app.privacy.camera_active;
        let show_mic = !is_dual_pill && app.config.privacy_indicators_enabled && app.privacy.mic_active;
        let lane = compute_compact_right_lane(
            left,
            pw,
            show_mic,
            show_cam,
            app.config.visualizer_enabled && !is_dual_pill,
            if is_dual_pill {
                0.0
            } else {
                (priv_reserve - if show_mic || show_cam {
                    (u8::from(show_mic) + u8::from(show_cam)) as f32 * 12.0 + 8.0
                } else {
                    0.0
                }).max(0.0)
            },
        );
        let eq_x = lane.eq_x;
        if app.config.visualizer_enabled && !is_dual_pill {
            draw_mini_spectrum_styled(
                dc,
                &app.spectrum,
                eq_x,
                ph * 0.5 + 5.5,
                app.media.is_playing,
                app.config.visualizer_style,
                app.phase_radians as f32,
                app.is_ultra_battery_saver()
                    || app.config.motion_preset == MotionPreset::ReducedMotion,
                rgba_f(acc_r, acc_g, acc_b, fade),
                fade,
            );
        }

        let title = if app.media.title.is_empty() {
            "Media".to_string()
        } else {
            app.media.title.clone()
        };
        let marquee_on = !app.is_ultra_battery_saver();
        let container_moving = !app.pill_w.is_settled()
            || app.pill_trans_active
            || !app.pill_trans_t.is_settled()
            || !app.expand_t.is_settled();
        let ctx_key = 0x2000_u64
            .wrapping_add(app.media.artwork_revision)
            .wrapping_mul(31)
            .wrapping_add(u64::from(app.media.is_playing));
        let title_dst = rect(art_x + art_size + 8.0, 0.0, lane.text_max_right.max(art_x + art_size + 24.0), ph);
        let title_hov = (app.mouse_inside_notch || app.hovered)
            && cursor_in_logical_rect(app.cursor_pos, app.notch_top_y_dip, cx, sc, title_dst);
        let mut trk = std::mem::take(&mut app.compact_marquee);
        draw_text_marquee_tracked(
            gpu,
            dc,
            &gpu.styles.small,
            &mut trk,
            &title,
            ctx_key,
            title_dst,
            rgba(244, 244, 245, 0.94 * fade),
            now,
            container_moving,
            marquee_on,
            app.config.marquee_speed_px_s,
            title_hov,
        );
        app.compact_marquee = trk;
    } else if app.config.process_monitor_enabled
        && (app.process_monitor.active.is_some()
            || app
                .process_monitor
                .finished_banner
                .is_some_and(|(_, _, exp)| now < exp))
    {
        if let Some((kind, started)) = app.process_monitor.active {
            let el = now.saturating_sub(started) / 1000;
            draw_mini_spinner(dc, art_x + 6.0, ph * 0.5, 5.5, app.spinner_radians, rgba(129, 140, 248, fade));
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &format!("{} running", kind.label()),
                rect(art_x + 17.0, 0.0, left + pw - 60.0 - priv_reserve, ph),
                rgba(224, 231, 255, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.caption,
                &format!("{}:{:02}", el / 60, el % 60),
                rect(left + pw - 58.0 - priv_reserve, 0.0, left + pw - 14.0 - priv_reserve, ph),
                rgba(165, 180, 252, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
        } else if let Some((kind, elapsed, _)) = app.process_monitor.finished_banner {
            fill_rounded(dc, rect(art_x + 2.0, ph * 0.5 - 3.5, art_x + 9.0, ph * 0.5 + 3.5), 3.5, rgba(52, 211, 153, fade));
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.small,
                &format!("{} done · {}s", kind.label(), elapsed),
                rect(art_x + 15.0, 0.0, left + pw - 14.0 - priv_reserve, ph),
                rgba(167, 243, 208, fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
    } else if let Some(prayer_cd_lbl) = app.active_prayer_pre_countdown() {
        let ic_cx = art_x + 8.0;
        let ic_cy = ph * 0.5;
        let emerald = rgba(52, 211, 153, 0.96 * fade);
        if let Some(br) = solid_brush(dc, emerald) {
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(ic_cx, ic_cy),
                    radiusX: 5.5,
                    radiusY: 5.5,
                },
                &*br,
            );
        }
        if let Some(cut) = solid_brush(dc, rgba(13, 13, 16, fade)) {
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(ic_cx + 2.6, ic_cy - 1.4),
                    radiusX: 4.3,
                    radiusY: 4.3,
                },
                &*cut,
            );
        }
        let right_lim = left + pw - 14.0 - priv_reserve;
        draw_text_tabular(
            gpu,
            dc,
            &gpu.styles.small,
            &prayer_cd_lbl,
            rect(art_x + 20.0, 0.0, right_lim, ph),
            rgba(167, 243, 208, 0.96 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        push_hit(
            app,
            cx,
            sc,
            left,
            0.0,
            pw,
            ph,
            UiAction::ExpandTo(CarouselPage::Prayer),
        );
    } else if let Some(upcoming) = app.active_upcoming_calendar_event() {
        // Live Closed-Notch Upcoming Event Pill (only when Media / Focus / Recording / ProcessMonitor don't own it)
        let (cr, cg, cb) = upcoming.event.color.rgb();
        let badge_txt = upcoming.badge_text();
        let badge_w = (badge_txt.len() as f32 * 5.8 + 14.0).clamp(48.0, 92.0);
        let right_lim = left + pw - 12.0 - priv_reserve;
        let icon_cx = art_x + 8.0;
        let icon_cy = ph * 0.5;
        let r = rect(icon_cx - 5.2, icon_cy - 4.8, icon_cx + 5.2, icon_cy + 5.2);
        stroke_rounded(dc, r, 2.0, rgba(cr, cg, cb, 0.96 * fade), 1.3);
        fill_rounded(
            dc,
            rect(icon_cx - 4.4, icon_cy - 2.4, icon_cx + 4.4, icon_cy - 1.2),
            0.6,
            rgba(cr, cg, cb, 0.96 * fade),
        );
        fill_rounded(
            dc,
            rect(icon_cx - 1.4, icon_cy + 0.6, icon_cx + 1.4, icon_cy + 3.2),
            1.2,
            rgba(cr, cg, cb, 0.96 * fade),
        );

        let title_left = art_x + 19.0;
        let title_right = (right_lim - badge_w - 6.0).max(title_left + 32.0);
        let marquee_on = !app.is_ultra_battery_saver();
        let container_moving = !app.pill_w.is_settled()
            || app.pill_trans_active
            || !app.pill_trans_t.is_settled()
            || !app.expand_t.is_settled();
        let ev_title = upcoming.event.title.clone();
        let badge_txt = upcoming.badge_text();
        let is_in_prog = upcoming.is_in_progress;
        let title_dst = rect(title_left, 0.0, title_right, ph);
        let title_hov = (app.mouse_inside_notch || app.hovered)
            && cursor_in_logical_rect(app.cursor_pos, app.notch_top_y_dip, cx, sc, title_dst);
        let mut trk = std::mem::take(&mut app.compact_marquee);
        draw_text_marquee_tracked(
            gpu,
            dc,
            &gpu.styles.small,
            &mut trk,
            &ev_title,
            0x3000_u64,
            title_dst,
            rgba(244, 246, 252, 0.95 * fade),
            now,
            container_moving,
            marquee_on,
            app.config.marquee_speed_px_s,
            title_hov,
        );
        app.compact_marquee = trk;

        let badge_r = rect(right_lim - badge_w, ph * 0.5 - 9.0, right_lim, ph * 0.5 + 9.0);
        fill_rounded(
            dc,
            badge_r,
            7.0,
            rgba(cr, cg, cb, if is_in_prog { 0.24 * fade } else { 0.16 * fade }),
        );
        draw_text_tabular(
            gpu,
            dc,
            &gpu.styles.caption,
            &badge_txt,
            badge_r,
            rgba(cr, cg, cb, 0.98 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        push_hit(
            app,
            cx,
            sc,
            left,
            0.0,
            pw,
            ph,
            UiAction::CalendarJumpToUpcoming,
        );
    } else {
        // Idle Compact Pill: Optional Cute Living Mascot Eyes + MyNotch / System Stats / Prayer
        let mut text_start = art_x + 14.0;
        if app.config.mascot_eyes_enabled {
            let eye_scale = 0.88 * app.config.mascot_eye_size.clamp(0.6, 1.6);
            draw_mascot_eyes(gpu, dc, app, art_x + 17.0, ph * 0.5, fade, eye_scale);
            text_start = art_x + 38.0;
        } else {
            fill_rounded(
                dc,
                rect(art_x + 2.0, ph * 0.5 - 3.5, art_x + 9.0, ph * 0.5 + 3.5),
                3.5,
                if app.ai_busy { rgba(165, 180, 252, fade) } else { rgba(52, 211, 153, 0.88 * fade) },
            );
        }
        let right_lim = left + pw - 14.0 - priv_reserve;
        if (app.config.show_system_monitor || app.config.show_telemetry_pill) && app.system_stats.is_some() {
            if let Some(st) = app.system_stats {
                let ram_disp = (if app.tele_ram_anim > 0.5 { app.tele_ram_anim.round() as u32 } else { st.ram_mb }).max(1);
                let cpu_disp = format!("{:.1}%", (st.cpu_tenths as f32 / 10.0).max(0.0));
                let gpu_disp = format!("{:.1}%", (st.proc_gpu_tenths as f32 / 10.0).max(0.0));
                let cy_mid = ph * 0.5;
                if app.config.show_telemetry_pill {
                    let rx0 = text_start;
                    draw_text_aligned(dc, &gpu.styles.small, "RAM", rect(rx0, 0.0, rx0 + 28.0, ph), rgba(244, 244, 248, 0.58 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    draw_per_digit_odometer(gpu, dc, app, 110, &gpu.styles.small, &format!("{ram_disp}M"), rect(rx0 + 28.0, cy_mid - 9.0, rx0 + 72.0, cy_mid + 9.0), rgba(167, 243, 208, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
                    let cx0 = rx0 + 74.0;
                    draw_text_aligned(dc, &gpu.styles.small, "CPU", rect(cx0, 0.0, cx0 + 26.0, ph), rgba(244, 244, 248, 0.58 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    draw_per_digit_odometer(gpu, dc, app, 111, &gpu.styles.small, &cpu_disp, rect(cx0 + 26.0, cy_mid - 9.0, cx0 + 66.0, cy_mid + 9.0), rgba(125, 211, 252, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
                    let gx0 = cx0 + 68.0;
                    draw_text_aligned(dc, &gpu.styles.small, "GPU", rect(gx0, 0.0, gx0 + 26.0, ph), rgba(244, 244, 248, 0.58 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    draw_per_digit_odometer(gpu, dc, app, 112, &gpu.styles.small, &gpu_disp, rect(gx0 + 26.0, cy_mid - 9.0, right_lim, cy_mid + 9.0), rgba(251, 191, 36, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
                    return;
                }
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    if app.ai_busy { "Gemini" } else { "Nens" },
                    rect(text_start, 0.0, text_start + 52.0, ph),
                    rgba(244, 244, 248, 0.88 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                draw_per_digit_odometer(
                    gpu,
                    dc,
                    app,
                    110,
                    &gpu.styles.small,
                    &format!("{ram_disp} MB · {cpu_disp} CPU · {gpu_disp} GPU"),
                    rect(text_start + 46.0, cy_mid - 9.0, right_lim, cy_mid + 9.0),
                    rgba(186, 214, 248, 0.92 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                );
                return;
            }
        }
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            if app.ai_busy { "Gemini..." } else { "Nens" },
            rect(text_start, 0.0, left + pw * 0.54, ph),
            rgba(238, 238, 244, 0.90 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        if app.config.show_prayer_in_idle_pill {
            if let Some(snap) = &app.prayer.snapshot {
                let mins = (snap.seconds_remaining.max(0)) / 60;
                let label = format!("{} in {}h{:02}m", snap.next_prayer.label(), mins / 60, mins % 60);
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    &label,
                    rect(left + pw * 0.46, 0.0, right_lim, ph),
                    rgba(167, 243, 208, 0.90 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            }
        }
    }
}


mod eyes;
mod hud;
mod lyrics_pill;
pub use eyes::*;
pub(in crate::render::ui) use hud::*;
pub use lyrics_pill::*;
