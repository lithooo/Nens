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

/// Draws emerald Camera / amber Mic Privacy Guardian dots along the right edge of the closed pill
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
    let mut priv_reserve = 0.0_f32;
    if show_mic {
        let px = left + pw - 14.0 - priv_reserve;
        draw_mic_privacy_dot(dc, app, cx, sc, px, ph * 0.5, 3.0, app.privacy.mic_muted, fade);
        priv_reserve += 11.0;
    }
    if show_cam {
        let px = left + pw - 14.0 - priv_reserve;
        paint_radial_glow(dc, px, ph * 0.5, 6.5, 6.5, rgba(48, 209, 88, 0.30 * fade));
        fill_rounded(
            dc,
            rect(px - 3.0, ph * 0.5 - 3.0, px + 3.0, ph * 0.5 + 3.0),
            3.0,
            rgba(48, 209, 88, fade),
        );
        push_hit(app, cx, sc, px - 9.0, ph * 0.5 - 9.0, 18.0, 18.0, UiAction::TogglePrivacyTooltip);
        priv_reserve += 11.0;
    }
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
    left: f32,
    pw: f32,
    ph: f32,
    fade: f32,
) {
    let now = get_tick_ms();
    let is_notif_pill = app.has_active_notification(now)
        || (app.is_hud_active(now)
            && app.hud_kind == Some(HudKind::PhoneContinuity)
            && app.phone_notif_banner.is_some());
    if is_notif_pill {
        push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::OpenNotifInbox);
    } else {
        let expand_target = if app.has_prayer_reminder(now) {
            CarouselPage::Prayer
        } else if app.rec_banner_until_ms.is_some_and(|u| now < u) {
            CarouselPage::Record
        } else if app.ai_busy || app.voice_visual.active {
            CarouselPage::Ai
        } else {
            app.default_open_page()
        };
        push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::ExpandTo(expand_target));
    }

    let is_eyes_isolated = app.lifecycle == NotchLifecycle::EyesPeek
        || (app.lifecycle == NotchLifecycle::Hidden && app.eyes_peek_isolated);

    // Standalone Eyes-Only Peek Pill: ONLY expressive cute mascot eyes across enter/dwell/exit
    if is_eyes_isolated {
        let eye_scale = 1.24 * app.config.mascot_eye_size.clamp(0.6, 1.6);
        draw_mascot_eyes(gpu, dc, app, cx, ph * 0.5 + 0.5, fade, eye_scale);
        return;
    }

    let (acc_r, acc_g, acc_b) = harmonized_accent(app);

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

    // Live Windows Toast Notification Pill (Pure OLED + Crisp App Avatar + BiDi RTL/LTR + Inline Reply)
    if app.has_active_notification(now) {
        if let Some(notif) = app.active_notification.clone() {
            let row_h = if app.notif_reply_open { 52.0 } else { ph };
            let brand_rgb = notif_app_brand_rgb(&notif.app_name);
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
            if notif.body.is_empty() {
                draw_text_content_bidi(
                    dc,
                    &gpu.styles.bold,
                    &hdr_str,
                    rect(text_left, 4.0, text_right, row_h - 4.0),
                    rgba(248, 250, 252, 0.98 * fade),
                    true,
                );
            } else {
                draw_text_content_bidi(
                    dc,
                    &gpu.styles.bold,
                    &hdr_str,
                    rect(text_left, 5.0, text_right, row_h * 0.50),
                    rgba(248, 250, 252, 0.98 * fade),
                    true,
                );
                draw_text_content_bidi(
                    dc,
                    &gpu.styles.small,
                    &notif.body,
                    rect(text_left, row_h * 0.48, text_right, row_h - 5.0),
                    rgba(226, 232, 240, 0.88 * fade),
                    true,
                );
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
            if let Some(bmp) = &gpu.media_art_bmp {
                draw_rounded_bitmap(dc, bmp, rect(art_x, art_y, art_x + art_size, art_y + art_size), 5.0, fade);
            } else {
                draw_vector_note(dc, rect(art_x, art_y, art_x + art_size, art_y + art_size), rgba_f(acc_r, acc_g, acc_b, fade));
            }
        }

        let eq_x = left + pw - 32.0;
        if app.config.visualizer_enabled {
            draw_mini_spectrum(dc, &app.spectrum, eq_x, ph * 0.5 + 5.5, true, rgba_f(acc_r, acc_g, acc_b, fade), fade);
        }

        let fallback = format!("{} — {}", app.media.title, app.media.artist);
        let cur_line = if app.float_lyric_cur.is_empty() {
            app.current_lyric_line().unwrap_or(&fallback)
        } else {
            app.float_lyric_cur.as_str()
        };

        let tx_rect = rect(art_x + art_size + 8.0, 0.0, eq_x - 8.0, ph);
        dc.PushAxisAlignedClip(&rect(tx_rect.left, 2.0, tx_rect.right, ph - 2.0), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        let lt = app.float_lyric_t.value.clamp(0.0, 1.0);
        let line_prog = if app.current_lyrics.state == LyricsState::Synced {
            if let Some(ci) = app.lyric_active_idx {
                let lines = &app.current_lyrics.lines;
                let t0 = lines.get(ci).map(|l| l.time_ms).unwrap_or(0);
                let t1 = lines
                    .get(ci + 1)
                    .map(|l| l.time_ms)
                    .unwrap_or_else(|| t0 + 3_200);
                let span = (t1 - t0).max(800) as f32;
                ((app.media.live_position_ms() - t0) as f32 / span).clamp(0.0, 1.0)
            } else {
                lt
            }
        } else {
            ((now % 3_200) as f32 / 3_200.0).clamp(0.0, 1.0)
        };
        draw_floating_lyrics_styled(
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
        );
        dc.PopAxisAlignedClip();
        let _ = draw_compact_privacy_dots(gpu, dc, app, cx, sc, left, pw, ph, fade);
        return;
    }

    // Standard Compact Pill
    let art_size = (ph - 12.0).clamp(16.0, 22.0);
    let art_x = left + 14.0;
    let art_y = (ph - art_size) * 0.5;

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
            rect(art_x + 14.0, 0.0, left + pw - 34.0, ph),
            rgba(254, 205, 211, fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        let _ = draw_compact_privacy_dots(gpu, dc, app, cx, sc, left, pw, ph, fade);
        return;
    }

    let priv_reserve = draw_compact_privacy_dots(gpu, dc, app, cx, sc, left, pw, ph, fade);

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
            paint_radial_glow(dc, art_x + 5.0, ph * 0.5, 10.0, 10.0, rgba_f(dot_col.r, dot_col.g, dot_col.b, 0.38 * pulse * fade));
            fill_rounded(dc, rect(art_x + 1.0, ph * 0.5 - 4.0, art_x + 9.0, ph * 0.5 + 4.0), 4.0, dot_col);
            let secs = app.rec_state.elapsed_secs as u64;
            let prefix = if is_paused { "PAUSED" } else { app.rec_state.format_label.as_str() };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                prefix,
                rect(art_x + 15.0, 0.0, art_x + 68.0, ph),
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
            let dot_cx = art_x + 5.0;
            let accent = if !is_running {
                rgba(148, 163, 184, 0.88 * fade)
            } else if is_break {
                rgba(251, 191, 36, 0.96 * fade)
            } else if t_mode == FocusTimerMode::Timer {
                rgba(56, 189, 248, 0.96 * fade)
            } else {
                rgba(52, 211, 153, 0.96 * fade)
            };
            stroke_rounded(
                dc,
                rect(dot_cx - 4.5, dot_cy - 4.5, dot_cx + 4.5, dot_cy + 4.5),
                4.5,
                accent,
                1.6,
            );
            if is_running {
                fill_rounded(
                    dc,
                    rect(dot_cx - 2.0, dot_cy - 2.0, dot_cx + 2.0, dot_cy + 2.0),
                    2.0,
                    accent,
                );
            }
            let lbl = if is_break { "Break" } else { t_mode.label() };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                lbl,
                rect(art_x + 15.0, 0.0, left + pw - 96.0 - priv_reserve, ph),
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
            if let Some(bmp) = &gpu.media_art_bmp {
                draw_rounded_bitmap(dc, bmp, rect(art_x, art_y, art_x + art_size, art_y + art_size), 5.0, fade);
            } else {
                draw_vector_note(dc, rect(art_x, art_y, art_x + art_size, art_y + art_size), rgba_f(acc_r, acc_g, acc_b, fade));
            }
        }
        let eq_x = left + pw - 34.0 - priv_reserve;
        if app.config.visualizer_enabled {
            draw_mini_spectrum(
                dc,
                &app.spectrum,
                eq_x,
                ph * 0.5 + 5.5,
                app.media.is_playing,
                rgba_f(acc_r, acc_g, acc_b, fade),
                fade,
            );
        }

        let title = if app.media.title.is_empty() { "Media" } else { &app.media.title };
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            title,
            rect(art_x + art_size + 8.0, 0.0, eq_x - 8.0, ph),
            rgba(244, 244, 245, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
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
            draw_text_aligned(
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
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &format!("{} done · {}s", kind.label(), elapsed),
                rect(art_x + 15.0, 0.0, left + pw - 14.0 - priv_reserve, ph),
                rgba(167, 243, 208, fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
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

pub(super) unsafe fn draw_mascot_eyes(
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
        MascotContextOverride::PomodoroFocused => (MascotExpression::SoftBlink, 0.0),
        MascotContextOverride::NotificationPeek => (MascotExpression::CuriousLook, 0.0),
        MascotContextOverride::LateNightSleepy => (MascotExpression::SleepyDoze, 0.0),
        MascotContextOverride::None => (
            app.mascot_eyes.active_expr,
            app.mascot_eyes.happy_squint_t.value,
        ),
    };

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
        ex_cy,
        fade,
        eye_scale,
        eff_tint,
        eff_expr,
        app.mascot_eyes.expr_phase,
        app.mascot_eyes.gaze_x.value,
        app.mascot_eyes.gaze_y.value,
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
        let capsule_alpha = (1.0 - ((arc_amt - 0.15) / 0.45).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let arc_alpha = ((arc_amt - 0.12) / 0.48).clamp(0.0, 1.0);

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
            draw_dir(
                cur_line,
                rect(tx_rect.left, tx_rect.top + y_in, tx_rect.right, tx_rect.bottom + y_in),
                rgba(255, 255, 255, 0.96 * lt * fade),
                f_body,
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
            // Base un-highlighted lyric text
            draw_dir(cur_line, tx_rect, rgba(255, 255, 255, 0.34 * fade), f_body);
            let line_w = measure_single_line_w(dwrite, f_body, cur_line, h).min(tx_rect.right - tx_rect.left);
            let p = line_prog.clamp(0.0, 1.0);
            let clip_r = if rtl {
                rect(tx_rect.right - line_w * p, tx_rect.top, tx_rect.right, tx_rect.bottom)
            } else {
                rect(tx_rect.left, tx_rect.top, tx_rect.left + line_w * p, tx_rect.bottom)
            };
            dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let hi_r = lerp(1.0, accent.0, 0.22);
            let hi_g = lerp(1.0, accent.1, 0.22);
            let hi_b = lerp(1.0, accent.2, 0.22);
            draw_dir(cur_line, tx_rect, rgba_f(hi_r, hi_g, hi_b, fade), f_body);
            dc.PopAxisAlignedClip();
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


pub(super) unsafe fn draw_split_activity_bubble(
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

    let br = rect(bx, by, bx + bw, by + bh);
    fill_rounded(dc, br, brad, rgba(ts.bg_rgb[0], ts.bg_rgb[1], ts.bg_rgb[2], vis * split_t));
    stroke_rounded(
        dc,
        br,
        brad,
        rgba(ts.rim_rgb[0], ts.rim_rgb[1], ts.rim_rgb[2], ts.rim_solid_a * vis * split_t),
        1.05,
    );

    let fade = vis * split_t;
    let b_cx = bx + bw * 0.5;
    let b_cy = by + bh * 0.5;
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
            draw_mini_spectrum(dc, &app.spectrum, b_cx - 9.0, b_cy + 5.0, true, rgba_f(acc_r, acc_g, acc_b, fade), fade);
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

fn notif_app_brand_rgb(app_name: &str) -> (u8, u8, u8) {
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

pub(super) unsafe fn draw_compact_hud(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    left: f32,
    pw: f32,
    ph: f32,
    fade: f32,
    hud: HudKind,
) {
    match hud {
        HudKind::Volume => {
            let shake_t = app.mute_shake_t.value;
            let shake_dx = if app.volume.muted {
                (shake_t * std::f32::consts::PI * 3.0).sin() * 3.5
            } else {
                0.0
            };
            draw_vector_speaker(
                dc,
                left + 22.0 + shake_dx,
                ph * 0.5,
                app.volume.muted,
                rgba(244, 244, 245, 0.9 * fade),
            );
            let vol_pct = app.volume_bar_t.value.clamp(0.0, 1.0) * 100.0;
            let bx = left + 38.0;
            let bw = (pw - 94.0).max(60.0);
            let by = ph * 0.5 - 3.0;
            fill_rounded(dc, rect(bx, by, bx + bw, by + 6.0), 3.0, rgba(255, 255, 255, 0.16 * fade));
            let fill_w = (bw * app.volume_bar_t.value.clamp(0.0, 1.0)).max(5.0);
            let col = if app.volume.muted { rgba(248, 113, 113, fade) } else { rgba(255, 255, 255, 0.92 * fade) };
            fill_rounded(dc, rect(bx, by, bx + fill_w, by + 6.0), 3.0, col);
            let num_r = rect(left + pw - 50.0, 0.0, left + pw - 12.0, ph);
            if app.volume.muted {
                draw_text_tabular(
                    gpu,
                    dc,
                    &gpu.styles.small,
                    "Mute",
                    num_r,
                    rgba(248, 113, 113, 0.95 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            } else {
                draw_per_digit_odometer(
                    gpu,
                    dc,
                    app,
                    101,
                    &gpu.styles.small,
                    &format!("{}%", vol_pct.round() as i32),
                    num_r,
                    rgba(255, 255, 255, 0.94 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                );
            }
            push_hit_special(app, cx, sc, bx - 4.0, 2.0, bw + 8.0, ph - 4.0, UiAction::SetVolumeRatio(app.volume.level), None, true, false);
        }
        HudKind::Battery => {
            let status = if app.battery.charging {
                "Charging".to_string()
            } else if app.battery.on_ac {
                "Plugged In".to_string()
            } else {
                "Battery".to_string()
            };
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &status,
                rect(left + 16.0, 0.0, left + pw - 106.0, ph),
                rgba(255, 255, 255, 0.95 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                102,
                &gpu.styles.small,
                &format!("{}%", app.battery.percent),
                rect(left + pw - 104.0, 0.0, left + pw - 64.0, ph),
                rgba(255, 255, 255, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
            let bx = left + pw - 58.0;
            let by = ph * 0.5 - 6.5;
            fill_rounded(dc, rect(bx, by, bx + 38.0, by + 13.0), 3.5, rgba(255, 255, 255, 0.16 * fade));
            fill_rounded(dc, rect(bx + 39.0, by + 3.5, bx + 42.0, by + 9.5), 1.5, rgba(255, 255, 255, 0.3 * fade));
            let pct = app.battery.percent as f32 / 100.0;
            let col = if app.battery.percent <= 20 && !app.battery.charging {
                rgba(248, 113, 113, fade)
            } else {
                rgba(52, 211, 153, fade)
            };
            fill_rounded(dc, rect(bx + 2.0, by + 2.0, bx + 2.0 + 34.0 * pct, by + 11.0), 2.5, col);
        }
        HudKind::Brightness => {
            let b_t = app.brightness_bar_t.value.clamp(0.0, 1.0);
            let base_tx = notch_base_tx(app, cx, sc);
            dc.SetTransform(&(scale_around_point(left + 22.0, ph * 0.5, lerp(0.84, 1.12, b_t)) * base_tx));
            draw_vector_sun(dc, left + 22.0, ph * 0.5, rgba(254, 240, 138, fade));
            dc.SetTransform(&base_tx);
            let bx = left + 38.0;
            let bw = (pw - 94.0).max(60.0);
            let by = ph * 0.5 - 3.0;
            fill_rounded(dc, rect(bx, by, bx + bw, by + 6.0), 3.0, rgba(255, 255, 255, 0.16 * fade));
            fill_rounded(dc, rect(bx, by, bx + (bw * b_t).max(6.0), by + 6.0), 3.0, rgba(255, 255, 255, 0.92 * fade));
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                103,
                &gpu.styles.small,
                &format!("{}%", (b_t * 100.0).round() as i32),
                rect(left + pw - 50.0, 0.0, left + pw - 12.0, ph),
                rgba(255, 255, 255, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
        }
        HudKind::KeyboardLayout => {
            let pill = rect(left + 12.0, ph * 0.5 - 10.5, left + 52.0, ph * 0.5 + 10.5);
            fill_rounded(dc, pill, 7.0, rgba(255, 255, 255, 0.14 * fade));
            let ft = app.kbd_flip_t.value.clamp(0.0, 1.0);
            let roll = 1.0 - (1.0 - ft).powi(3);
            let travel = 16.0;
            dc.PushAxisAlignedClip(&pill, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            if roll < 0.99 && !app.kbd_prev_short.is_empty() && app.kbd_prev_short != app.kbd_short {
                let out_y = -roll * travel;
                draw_text_aligned(
                    dc,
                    &gpu.styles.bold,
                    &app.kbd_prev_short,
                    rect(pill.left, pill.top + out_y, pill.right, pill.bottom + out_y),
                    rgba(255, 255, 255, (1.0 - roll) * 0.90 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
            }
            let in_y = (1.0 - roll) * travel;
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &app.kbd_short,
                rect(pill.left, pill.top + in_y, pill.right, pill.bottom + in_y),
                rgba(255, 255, 255, lerp(0.35, 1.0, roll) * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            dc.PopAxisAlignedClip();

            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &app.kbd_full,
                rect(left + 60.0, 0.0, left + pw - 14.0, ph),
                rgba(244, 244, 245, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
        HudKind::CapsLock => {
            let on = app.caps_lock_on;
            let badge = rect(left + 14.0, ph * 0.5 - 10.0, left + 58.0, ph * 0.5 + 10.0);
            fill_rounded(
                dc,
                badge,
                6.0,
                if on { rgba(255, 255, 255, 0.22 * fade) } else { rgba(255, 255, 255, 0.09 * fade) },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                if on { "CAPS" } else { "abc" },
                badge,
                if on { rgba(255, 255, 255, fade) } else { rgba(161, 161, 170, fade) },
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                if on { "Caps Lock On" } else { "Caps Lock Off" },
                rect(left + 66.0, 0.0, left + pw - 14.0, ph),
                rgba(255, 255, 255, 0.95 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
        HudKind::DeviceEvent => {
            if let Some(ev) = app.device_event.as_ref() {
                let accent = if ev.connected {
                    match ev.kind {
                        DeviceKind::Bluetooth => rgba(96, 165, 250, fade),
                        DeviceKind::Charger | DeviceKind::WiredPhone => rgba(52, 211, 153, fade),
                        DeviceKind::Usb => rgba(167, 243, 208, fade),
                    }
                } else {
                    rgba(248, 113, 113, fade)
                };
                let ic_cx = left + 22.0;
                let ic_cy = ph * 0.5;
                let halo = D2D1_COLOR_F { a: accent.a * 0.16, ..accent };
                fill_rounded(dc, rect(ic_cx - 11.0, ic_cy - 11.0, ic_cx + 11.0, ic_cy + 11.0), 11.0, halo);
                draw_vector_device(dc, ic_cx, ic_cy, ev.kind, accent);

                let friendly_name = if ev.kind == DeviceKind::WiredPhone {
                    friendly_phone_display_name(&ev.name)
                } else {
                    ev.name.clone()
                };
                let status_txt = if ev.kind == DeviceKind::WiredPhone {
                    if let Some(pct) = ev.battery_pct {
                        if ev.charging {
                            format!("{friendly_name} · Charging · {pct}% ⚡")
                        } else {
                            format!("{friendly_name} · USB · {pct}%")
                        }
                    } else if ev.connected {
                        format!("{friendly_name} · USB Connected")
                    } else {
                        format!("{friendly_name} · Unplugged")
                    }
                } else if ev.kind == DeviceKind::Bluetooth && ev.connected {
                    if let Some(pct) = ev.battery_pct {
                        format!("{friendly_name} · Connected · {pct}%")
                    } else {
                        format!("{friendly_name} · Connected")
                    }
                } else {
                    let verb = if ev.connected { "Connected" } else { "Disconnected" };
                    format!("{friendly_name} · {verb}")
                };

                let right_res = if ev.battery_pct.is_some() { 54.0 } else { 42.0 };
                draw_text_aligned(
                    dc,
                    &gpu.styles.bold,
                    &status_txt,
                    rect(left + 39.0, 0.0, left + pw - right_res, ph),
                    rgba(255, 255, 255, 0.96 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );

                if let Some(pct) = ev.battery_pct {
                    let ring_cx = left + pw - 24.0;
                    let ring_cy = ph * 0.5;
                    let ring_r = 9.0;
                    let ring_col = if ev.charging || ev.kind == DeviceKind::WiredPhone {
                        rgba(52, 211, 153, fade)
                    } else if pct <= 20 {
                        rgba(248, 113, 113, fade)
                    } else {
                        rgba(167, 243, 208, fade)
                    };
                    if let Ok(bg_b) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.14 * fade), None) {
                        dc.DrawEllipse(
                            &D2D1_ELLIPSE { point: Vector2::new(ring_cx, ring_cy), radiusX: ring_r, radiusY: ring_r },
                            &bg_b,
                            2.1,
                            None,
                        );
                    }
                    let sweep = (pct.clamp(4, 100) as f32 / 100.0) * std::f32::consts::TAU;
                    let steps = 22usize;
                    if let Ok(path) = gpu.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = path.Open() {
                            let start_a = -std::f32::consts::FRAC_PI_2;
                            sink.BeginFigure(
                                Vector2::new(ring_cx + ring_r * start_a.cos(), ring_cy + ring_r * start_a.sin()),
                                D2D1_FIGURE_BEGIN_HOLLOW,
                            );
                            for si in 1..=steps {
                                let a = start_a + sweep * (si as f32 / steps as f32);
                                sink.AddLine(Vector2::new(ring_cx + ring_r * a.cos(), ring_cy + ring_r * a.sin()));
                            }
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                            let _ = sink.Close();
                            if let Ok(arc_b) = dc.CreateSolidColorBrush(&ring_col, None) {
                                dc.DrawGeometry(&path, &arc_b, 2.2, gpu.round_stroke.as_ref());
                            }
                        }
                    }
                    if ev.charging {
                        let bolt = if ((app.phase_radians * 2.0).sin() as f32 * 0.5 + 0.5) > 0.25 { fade } else { fade * 0.68 };
                        draw_vector_device(dc, ring_cx, ring_cy, DeviceKind::Charger, rgba(167, 243, 208, bolt));
                    } else {
                        draw_text_aligned(
                            dc,
                            &gpu.styles.caption,
                            &format!("{pct}"),
                            rect(ring_cx - 10.0, ring_cy - 8.0, ring_cx + 10.0, ring_cy + 8.0),
                            ring_col,
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                    }
                } else {
                    let tag = match ev.kind {
                        DeviceKind::Bluetooth => "BT",
                        DeviceKind::Charger => "PWR",
                        DeviceKind::Usb | DeviceKind::WiredPhone => "USB",
                    };
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        tag,
                        rect(left + pw - 42.0, 0.0, left + pw - 12.0, ph),
                        accent,
                        DWRITE_TEXT_ALIGNMENT_TRAILING,
                        true,
                    );
                }
            }
        }
        HudKind::OcrCopied => {
            let badge = rect(left + 12.0, ph * 0.5 - 9.5, left + 48.0, ph * 0.5 + 9.5);
            fill_rounded(dc, badge, 7.0, rgba(52, 211, 153, 0.22 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "OCR",
                badge,
                rgba(110, 231, 183, fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            let msg = if app.ocr_copied_preview.is_empty() {
                "Text copied".to_string()
            } else {
                format!("Text copied  ·  {}", app.ocr_copied_preview)
            };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &msg,
                rect(left + 56.0, 0.0, left + pw - 12.0, ph),
                rgba(255, 255, 255, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
        HudKind::TrackChange => {
            let (acc_r, acc_g, acc_b) = harmonized_accent(app);
            let art_sz = (ph - 12.0).clamp(22.0, 28.0);
            let art_r = rect(left + 12.0, (ph - art_sz) * 0.5, left + 12.0 + art_sz, (ph + art_sz) * 0.5);
            if let Some(bmp) = &gpu.media_art_bmp {
                draw_rounded_bitmap(dc, bmp, art_r, 6.0, fade);
            } else {
                fill_rounded(dc, art_r, 6.0, rgba_f(acc_r, acc_g, acc_b, 0.22 * fade));
                draw_vector_note(dc, art_r, rgba_f(acc_r, acc_g, acc_b, fade));
            }
            let tx_l = art_r.right + 10.0;
            let eq_x = left + pw - 34.0;
            let title = if app.media.title.is_empty() { "Now Playing" } else { &app.media.title };
            let sub = if app.media.artist.is_empty() { "Media" } else { &app.media.artist };
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                title,
                rect(tx_l, 4.0, eq_x - 8.0, 21.0),
                rgba(255, 255, 255, 0.97 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                sub,
                rect(tx_l, 20.0, eq_x - 8.0, 36.0),
                rgba_f(acc_r, acc_g, acc_b, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if app.config.visualizer_enabled {
                draw_mini_spectrum(
                    dc,
                    &app.spectrum,
                    eq_x,
                    ph * 0.5 + 5.5,
                    app.media.is_playing,
                    rgba_f(acc_r, acc_g, acc_b, fade),
                    fade,
                );
            }
        }
        HudKind::DailyGlance => {
            let st = GetLocalTime();
            let hijri = gregorian_to_hijri(st.wYear as i32, st.wMonth as u32, st.wDay as u32);
            let greg = format_gregorian_short(st.wMonth as u32, st.wDay as u32);
            let greeting = match st.wHour {
                5..=11 => "Good Morning",
                12..=17 => "Good Afternoon",
                _ => "Good Evening",
            };
            draw_vector_crescent(dc, left + 22.0, ph * 0.5, rgba(110, 231, 183, fade));
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &format!("{greeting} · {greg}"),
                rect(left + 35.0, 5.5, left + pw * 0.60, 22.0),
                rgba(255, 255, 255, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let sub_line = if let Some(w) = &app.local_weather {
                format!("{:.0}°C {} · {}", w.temp_c, w.label, hijri.format_short())
            } else {
                hijri.format_short()
            };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &sub_line,
                rect(left + 35.0, 21.5, left + pw * 0.64, 37.0),
                rgba(167, 243, 208, 0.88 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if let Some(dev) = &app.config.phone_drop.paired_device {
                let route_lbl = match app.phone_live_route {
                    PhoneConnectionRoute::LocalWifi => "Wi-Fi",
                    PhoneConnectionRoute::Tailscale => "Tailscale",
                    PhoneConnectionRoute::Offline => "Offline",
                    PhoneConnectionRoute::Unpaired => "Unpaired",
                };
                let bat_str = match app.phone_battery_pct {
                    Some(b) if app.phone_charging => format!("{b}%⚡"),
                    Some(b) => format!("{b}%"),
                    None => dev.phone_name.chars().take(10).collect(),
                };
                draw_text_tabular(
                    gpu,
                    dc,
                    &gpu.styles.bold,
                    &format!("{bat_str} · {route_lbl}"),
                    rect(left + pw * 0.56, 0.0, left + pw - 14.0, ph),
                    if app.phone_live_route == PhoneConnectionRoute::Offline {
                        rgba(251, 191, 36, 0.92 * fade)
                    } else {
                        rgba(125, 211, 252, fade)
                    },
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            } else if let Some(snap) = &app.prayer.snapshot {
                draw_text_tabular(
                    gpu,
                    dc,
                    &gpu.styles.bold,
                    &format!("{} {}", snap.next_prayer.label(), snap.next_entry.format_12h()),
                    rect(left + pw * 0.54, 0.0, left + pw - 14.0, ph),
                    rgba(52, 211, 153, fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            }
        }
        HudKind::Dictation => {
            let dot_col = if app.dictation_processing {
                rgba(96, 165, 250, fade)
            } else {
                rgba(244, 63, 94, fade)
            };
            fill_rounded(dc, rect(left + 14.0, ph * 0.5 - 4.5, left + 23.0, ph * 0.5 + 4.5), 4.5, dot_col);
            let lbl = if app.dictation_processing {
                "Transcribing AR / EN...".to_string()
            } else {
                format!("Dictating {:.1}s", app.voice_visual.duration_secs)
            };
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.bold,
                &lbl,
                rect(left + 29.0, 0.0, left + pw - 116.0, ph),
                rgba(255, 255, 255, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            // Live amplitude bars
            let wave_x = left + pw - 114.0;
            let n_lvl = app.voice_visual.levels.len();
            for i in 0..5 {
                let raw_lvl = if n_lvl > 0 {
                    app.voice_visual.levels[n_lvl.saturating_sub(5 - i).min(n_lvl - 1)]
                } else {
                    0.25
                };
                let amp = (raw_lvl * 1.35 + ((i as f32 * 1.3 + app.edge_glow_phase * 2.5).sin().abs()) * 0.25).clamp(0.18, 1.0);
                let bh = 4.0 + amp * 12.0;
                let bx = wave_x + i as f32 * 5.0;
                fill_rounded(dc, rect(bx, ph * 0.5 - bh * 0.5, bx + 2.8, ph * 0.5 + bh * 0.5), 1.4, dot_col);
            }
            if !app.dictation_processing {
                let dr = rect(left + pw - 80.0, ph * 0.5 - 10.0, left + pw - 36.0, ph * 0.5 + 10.0);
                fill_rounded(dc, dr, 10.0, rgba(255, 255, 255, 0.16 * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Done", dr, rgba(255, 255, 255, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                push_hit(app, cx, sc, dr.left, dr.top, 44.0, 20.0, UiAction::DictationToggle);
            }
            let cr = rect(left + pw - 30.0, ph * 0.5 - 9.0, left + pw - 12.0, ph * 0.5 + 9.0);
            fill_rounded(dc, cr, 9.0, rgba(255, 255, 255, 0.12 * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "×", cr, rgba(255, 255, 255, 0.90 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            push_hit(app, cx, sc, cr.left, cr.top, 18.0, 18.0, UiAction::DictationCancel);
        }
        HudKind::PhoneTransfer => {
            let now = crate::app::get_tick_ms();
            if let Some((info, exp)) = app.phone_recv_banner.clone() {
                if now < exp && !app.phone_progress_snap.active {
                    let thumb_sz = (ph - 10.0).clamp(22.0, 30.0);
                    let tx0 = left + 10.0;
                    let ty0 = (ph - thumb_sz) * 0.5;
                    let tr = rect(tx0, ty0, tx0 + thumb_sz, ty0 + thumb_sz);
                    let ext_up = info
                        .path
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_uppercase())
                        .unwrap_or_default();
                    if let Some(bmp) = gpu
                        .get_or_load_shelf_thumb(&info.path, &ext_up)
                        .or_else(|| gpu.get_or_load_file_icon(&info.path))
                    {
                        draw_rounded_bitmap(dc, &bmp, tr, 6.0, fade);
                    } else {
                        fill_rounded(dc, tr, 6.0, rgba(52, 211, 153, 0.20 * fade));
                        draw_vector_device(dc, tx0 + thumb_sz * 0.5, ph * 0.5, DeviceKind::WiredPhone, rgba(167, 243, 208, fade));
                    }

                    let fbtn_r = rect(left + pw - 58.0, ph * 0.5 - 10.5, left + pw - 10.0, ph * 0.5 + 10.5);
                    let pbtn_r = rect(fbtn_r.left - 58.0, ph * 0.5 - 10.5, fbtn_r.left - 5.0, ph * 0.5 + 10.5);
                    let from_name = friendly_phone_display_name(&info.phone_name);
                    let msg_x = tr.right + 8.0;
                    let msg_r = (pbtn_r.left - 8.0).max(msg_x + 40.0);
                    draw_text_aligned(
                        dc,
                        &gpu.styles.bold,
                        &info.file_name,
                        rect(msg_x, 3.0, msg_r, ph * 0.54),
                        rgba(248, 250, 252, 0.98 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        &format!("Received from {from_name}"),
                        rect(msg_x, ph * 0.48, msg_r, ph - 3.0),
                        rgba(167, 243, 208, 0.88 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );

                    fill_rounded(dc, pbtn_r, 10.5, rgba(56, 189, 248, 0.26 * fade));
                    draw_text_aligned(dc, &gpu.styles.caption, "Preview", pbtn_r, rgba(224, 242, 254, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    push_hit(app, cx, sc, pbtn_r.left, pbtn_r.top, pbtn_r.right - pbtn_r.left, 21.0, UiAction::PhoneRecvPreview);

                    fill_rounded(dc, fbtn_r, 10.5, rgba(255, 255, 255, 0.14 * fade));
                    draw_text_aligned(dc, &gpu.styles.caption, "Folder", fbtn_r, rgba(255, 255, 255, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    push_hit(app, cx, sc, fbtn_r.left, fbtn_r.top, fbtn_r.right - fbtn_r.left, 21.0, UiAction::PhoneRecvOpenFolder);
                    return;
                }
            }

            let snap = app.phone_progress_snap.clone();
            let bar_frac = (snap.pct() as f32 / 100.0).clamp(0.0, 1.0);
            let tint = if snap.finished && !snap.success {
                rgba(248, 113, 113, fade)
            } else if snap.finished && snap.success {
                rgba(52, 211, 153, fade)
            } else {
                rgba(56, 189, 248, fade)
            };
            if snap.active {
                draw_circular_progress_ring(
                    dc,
                    left + 19.0,
                    ph * 0.5,
                    7.5,
                    bar_frac.max(0.03),
                    2.0,
                    tint,
                    rgba(255, 255, 255, 0.16 * fade),
                );
            } else {
                fill_rounded(dc, rect(left + 12.0, ph * 0.5 - 4.0, left + 20.0, ph * 0.5 + 4.0), 4.0, tint);
            }
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.bold,
                &snap.pill_text(),
                rect(left + 32.0, 0.0, left + pw - 118.0, ph),
                rgba(248, 250, 252, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if snap.active {
                draw_per_digit_odometer(
                    gpu,
                    dc,
                    app,
                    118,
                    &gpu.styles.bold,
                    &format!("{}%", snap.pct()),
                    rect(left + pw - 116.0, 0.0, left + pw - 74.0, ph),
                    tint,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                );
            }
            let route_lbl = if snap.via_route.is_empty() { "Phone Drop" } else { snap.via_route.as_str() };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                route_lbl,
                rect(left + pw - 72.0, 0.0, left + pw - 14.0, ph),
                tint,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
            if snap.active {
                let track = rect(left + 26.0, ph - 5.0, left + pw - 16.0, ph - 2.5);
                fill_rounded(dc, track, 1.5, rgba(255, 255, 255, 0.12 * fade));
                let fill_w = ((track.right - track.left) * bar_frac).max(4.0);
                fill_rounded(dc, rect(track.left, track.top, track.left + fill_w, track.bottom), 1.5, tint);
            }
        }
        HudKind::PhoneContinuity => {
            let now = crate::app::get_tick_ms();
            if let Some(b) = app.phone_notif_banner.clone() {
                if now < b.expires_ms {
                    let row1_h = if app.phone_notif_reply_open { 52.0 } else { ph };
                    let brand_rgb = if b.is_call {
                        (52, 211, 153)
                    } else {
                        notif_app_brand_rgb(&b.app_name)
                    };
                    let av_sz = 28.0_f32;
                    let av_x = left + 14.0;
                    let av_y = (row1_h - av_sz) * 0.5;
                    draw_notif_app_avatar(
                        gpu,
                        dc,
                        &b.app_name,
                        b.is_call,
                        brand_rgb,
                        rect(av_x, av_y, av_x + av_sz, av_y + av_sz),
                        fade,
                    );

                    let btn_y = (row1_h - 22.0) * 0.5;
                    let close_r = rect(left + pw - 32.0, btn_y, left + pw - 10.0, btn_y + 22.0);
                    let mut right_edge = close_r.left - 8.0;
                    if b.can_reply && !b.is_call && !app.phone_notif_reply_open {
                        let rep_r = rect(right_edge - 46.0, btn_y, right_edge, btn_y + 22.0);
                        let (rh, _) = app.control_anim(action_control_id(&UiAction::PhoneNotifStartReply));
                        fill_rounded(dc, rep_r, 11.0, rgba(26, 26, 29, lerp(0.88, 1.0, rh) * fade));
                        draw_text_aligned(dc, &gpu.styles.caption, "Reply", rep_r, rgba(248, 250, 252, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        push_hit(app, cx, sc, rep_r.left, rep_r.top, 46.0, 22.0, UiAction::PhoneNotifStartReply);
                        right_edge = rep_r.left - 10.0;
                    }

                    let (dh, _) = app.control_anim(action_control_id(&UiAction::PhoneNotifDismiss));
                    fill_rounded(dc, close_r, 11.0, rgba(26, 26, 29, lerp(0.85, 1.0, dh) * fade));
                    draw_text_aligned(dc, &gpu.styles.small, "×", close_r, rgba(226, 232, 240, lerp(0.76, 0.98, dh) * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    push_hit(app, cx, sc, close_r.left, close_r.top, 22.0, 22.0, UiAction::PhoneNotifDismiss);

                    let from_name = friendly_phone_display_name(&b.phone_name);
                    let msg_l = av_x + av_sz + 10.0;
                    let top_hdr = if b.is_call {
                        if b.title.is_empty() {
                            format!("Incoming Call · {}", b.app_name)
                        } else {
                            format!("Incoming Call · {}", b.title)
                        }
                    } else if b.title.is_empty() {
                        format!("{} · {}", b.app_name, from_name)
                    } else {
                        format!("{} · {}", b.title, b.app_name)
                    };
                    let sub_line = if b.body.is_empty() {
                        from_name.to_string()
                    } else {
                        b.body.clone()
                    };
                    draw_text_content_bidi(
                        dc,
                        &gpu.styles.bold,
                        &top_hdr,
                        rect(msg_l, 5.0, right_edge, row1_h * 0.50),
                        rgba(248, 250, 252, 0.98 * fade),
                        true,
                    );
                    draw_text_content_bidi(
                        dc,
                        &gpu.styles.small,
                        &sub_line,
                        rect(msg_l, row1_h * 0.48, right_edge, row1_h - 5.0),
                        rgba(226, 232, 240, 0.88 * fade),
                        true,
                    );

                    if app.phone_notif_reply_open && ph > 64.0 {
                        let bar_top = row1_h + 4.0;
                        let bar_bot = ph - 8.0;
                        let send_r = rect(left + pw - 74.0, bar_top, left + pw - 12.0, bar_bot);
                        let inp_r = rect(left + 14.0, bar_top, send_r.left - 8.0, bar_bot);
                        fill_rounded(dc, inp_r, 11.0, rgba(18, 18, 20, 0.98 * fade));
                        let caret = if (now / 480) % 2 == 0 && app.focused_field == FocusedField::NotificationReply { "|" } else { "" };
                        let (disp, col) = if app.notif_reply_text.is_empty() {
                            (format!("Reply to {}...{caret}", if b.title.is_empty() { &b.app_name } else { &b.title }), rgba(161, 161, 175, 0.72 * fade))
                        } else {
                            (format!("{}{}", app.notif_reply_text, caret), rgba(248, 250, 252, 0.98 * fade))
                        };
                        draw_text_content_bidi(
                            dc,
                            &gpu.styles.small,
                            &disp,
                            rect(inp_r.left + 10.0, inp_r.top, inp_r.right - 10.0, inp_r.bottom),
                            col,
                            true,
                        );
                        push_hit(app, cx, sc, inp_r.left, inp_r.top, (inp_r.right - inp_r.left).max(40.0), (inp_r.bottom - inp_r.top).max(22.0), UiAction::PhoneNotifStartReply);
                        let has_txt = !app.notif_reply_text.trim().is_empty();
                        fill_rounded(
                            dc,
                            send_r,
                            11.0,
                            if has_txt { rgba(248, 250, 252, 0.96 * fade) } else { rgba(26, 26, 29, 0.96 * fade) },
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
                        push_hit(app, cx, sc, send_r.left, send_r.top, send_r.right - send_r.left, send_r.bottom - send_r.top, UiAction::PhoneNotifSendReply);
                    }
                    return;
                }
            }

            if let Some(banner) = app.phone_continuity_banner.clone() {
                if now < banner.expires_ms() {
                    match banner {
                        PhoneContinuityBanner::ClipboardText { phone_name, preview, via_route, .. } => {
                            let ic_cx = left + 20.0;
                            let ic_cy = ph * 0.5;
                            fill_rounded(dc, rect(ic_cx - 10.0, ic_cy - 10.0, ic_cx + 10.0, ic_cy + 10.0), 10.0, rgba(52, 211, 153, 0.18 * fade));
                            draw_vector_device(dc, ic_cx, ic_cy, DeviceKind::WiredPhone, rgba(167, 243, 208, fade));
                            let friendly = friendly_phone_display_name(&phone_name);
                            let sub_l = if via_route.is_empty() {
                                format!("Copied from {friendly}")
                            } else {
                                format!("Copied from {friendly} · {via_route}")
                            };
                            draw_text_aligned(
                                dc,
                                &gpu.styles.bold,
                                &preview,
                                rect(left + 36.0, 3.0, left + pw - 14.0, ph * 0.54),
                                rgba(248, 250, 252, 0.97 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            draw_text_aligned(
                                dc,
                                &gpu.styles.caption,
                                &sub_l,
                                rect(left + 36.0, ph * 0.48, left + pw - 14.0, ph - 3.0),
                                rgba(167, 243, 208, 0.86 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                        }
                        PhoneContinuityBanner::ClipboardImage { phone_name, image_id, bytes, via_route, .. } => {
                            let th_sz = (ph - 10.0).clamp(22.0, 30.0);
                            let tr = rect(left + 10.0, (ph - th_sz) * 0.5, left + 10.0 + th_sz, (ph + th_sz) * 0.5);
                            if let Some(bmp) = gpu.get_or_load_phone_clip_thumb(image_id, &bytes) {
                                draw_rounded_bitmap(dc, &bmp, tr, 6.0, fade);
                            } else {
                                fill_rounded(dc, tr, 6.0, rgba(52, 211, 153, 0.22 * fade));
                            }
                            let friendly = friendly_phone_display_name(&phone_name);
                            draw_text_aligned(
                                dc,
                                &gpu.styles.bold,
                                &format!("Image copied from {friendly}"),
                                rect(tr.right + 8.0, 3.0, left + pw - 14.0, ph * 0.54),
                                rgba(248, 250, 252, 0.97 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            draw_text_aligned(
                                dc,
                                &gpu.styles.caption,
                                if via_route.is_empty() { "Synced to PC Clipboard" } else { via_route.as_str() },
                                rect(tr.right + 8.0, ph * 0.48, left + pw - 14.0, ph - 3.0),
                                rgba(167, 243, 208, 0.86 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                        }
                        PhoneContinuityBanner::Generic { title, subtitle, is_err, .. } => {
                            let dot_c = if is_err { rgba(251, 146, 60, fade) } else { rgba(52, 211, 153, fade) };
                            fill_rounded(dc, rect(left + 12.0, ph * 0.5 - 4.0, left + 20.0, ph * 0.5 + 4.0), 4.0, dot_c);
                            draw_text_aligned(
                                dc,
                                &gpu.styles.bold,
                                &title,
                                rect(left + 26.0, 0.0, left + pw - 104.0, ph),
                                rgba(248, 250, 252, 0.96 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            draw_text_aligned(
                                dc,
                                &gpu.styles.caption,
                                &subtitle,
                                rect(left + pw - 108.0, 0.0, left + pw - 12.0, ph),
                                dot_c,
                                DWRITE_TEXT_ALIGNMENT_TRAILING,
                                true,
                            );
                        }
                    }
                }
            }
        }
    }
}

