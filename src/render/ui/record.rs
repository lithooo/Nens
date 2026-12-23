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
    action_control_id, get_tick_ms, AppState, CarouselPage, FocusedField, HitTarget, HudKind,
    LightboxTarget, LiveActivity, NotchLifecycle, PhoneContinuityBanner, PillContentKey,
    ShelfMode, UiAction, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W,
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
// Page 4: Studio (Ambient Focus Sounds + Quick Screen/GIF Recorder)
// =================================================================================================

pub(super) unsafe fn draw_inline_chip_row<T: Copy + PartialEq>(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    items: &[(T, &str, UiAction)],
    selected: T,
    fade: f32,
    interactive: bool,
) {
    let n = items.len().max(1) as f32;
    fill_rounded(dc, rect(x, y, x + w, y + h), h * 0.5, rgba(255, 255, 255, 0.055 * fade));
    let item_w = (w - 4.0) / n;
    let base_tx = notch_base_tx(app, cx, sc);
    for (idx, (val, lbl, act)) in items.iter().enumerate() {
        let ix = x + 2.0 + idx as f32 * item_w;
        let ir = rect(ix, y + 2.0, ix + item_w, y + h - 2.0);
        let sel = *val == selected;
        let cid = action_control_id(act);
        let (hov, prs) = app.control_anim(cid);
        dc.SetTransform(&(scale_around_point(ix + item_w * 0.5, y + h * 0.5, button_tactile_scale_bounce(app, cid, hov, prs)) * base_tx));
        if sel {
            fill_rounded(dc, ir, (h - 4.0) * 0.5, rgba(255, 255, 255, 0.16 * fade));
        } else if hov > 0.03 {
            fill_rounded(dc, ir, (h - 4.0) * 0.5, rgba(255, 255, 255, 0.06 * hov * fade));
        }
        draw_text_aligned(
            dc,
            if sel { &gpu.styles.bold } else { &gpu.styles.caption },
            lbl,
            ir,
            rgba(255, 255, 255, if sel { 0.96 } else { lerp(0.54, 0.88, hov) } * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        dc.SetTransform(&base_tx);
        if interactive {
            push_hit(app, cx, sc, ix, y, item_w, h, act.clone());
        }
    }
}

pub(super) unsafe fn draw_page_record(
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
    let acc = harmonized_accent(app);
    let (acc_r, acc_g, acc_b) = acc;
    let base_tx = notch_base_tx(app, cx, sc);
    let hdr_m = tab_header_metrics(CarouselPage::Record);
    let bar_h = hdr_m.height_dip;
    let act_top = y_in + hdr_m.action_top_offset_dip;
    let act_bot = act_top + hdr_m.action_h_dip;
    let rec = app.config.recorder.clone();

    draw_text_aligned(
        dc,
        &gpu.styles.title,
        "Screen & GIF Recorder",
        rect(x, y_in + hdr_m.title_y_offset_dip, x + w - 172.0, y_in + bar_h),
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    let effective_fps = if rec.format == RecFormat::Gif {
        rec.fps.value().clamp(12, 15)
    } else {
        rec.fps.value()
    };
    let rbadge_lbl = if app.rec_state.active {
        format!("● REC  {} · {}fps", rec.format.short_label(), effective_fps)
    } else {
        format!("{} · {} · {}fps", rec.format.short_label(), rec.resolution.short_label(), effective_fps)
    };
    let inc_act = UiAction::RecorderToggleIncludeNens;
    let inc_on = app.config.recorder_include_nens;
    let (ihov, iprs) = app.control_anim(action_control_id(&inc_act));
    let inc_r = rect(x + w - 166.0, act_top, x + w - 140.0, act_bot);
    dc.SetTransform(&(scale_around_point((inc_r.left + inc_r.right) * 0.5, (inc_r.top + inc_r.bottom) * 0.5, button_tactile_scale_bounce(app, action_control_id(&inc_act), ihov, iprs)) * base_tx));
    fill_rounded(
        dc,
        inc_r,
        11.0,
        if inc_on {
            rgba_f(acc_r, acc_g, acc_b, lerp(0.24, 0.34, ihov) * fade)
        } else {
            rgba(255, 255, 255, lerp(0.06, 0.12, ihov) * fade)
        },
    );
    let icx = (inc_r.left + inc_r.right) * 0.5;
    let icy = (inc_r.top + inc_r.bottom) * 0.5;
    let eye_col = if inc_on { rgba(255, 255, 255, 0.96 * fade) } else { rgba(161, 161, 170, 0.85 * fade) };
    stroke_rounded(dc, rect(icx - 5.5, icy - 3.2, icx + 5.5, icy + 3.2), 3.2, eye_col, 1.3);
    fill_rounded(dc, rect(icx - 1.6, icy - 1.6, icx + 1.6, icy + 1.6), 1.6, eye_col);
    dc.SetTransform(&base_tx);
    if interactive {
        push_hit(app, cx, sc, inc_r.left, inc_r.top, 26.0, hdr_m.action_h_dip, inc_act);
    }
    let rbadge_r = rect(x + w - 134.0, act_top, x + w, act_bot);
    fill_rounded(
        dc,
        rbadge_r,
        12.0,
        if app.rec_state.active {
            rgba(244, 63, 94, 0.24 * fade)
        } else {
            rgba(255, 255, 255, 0.06 * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &rbadge_lbl,
        rbadge_r,
        if app.rec_state.active {
            rgba(254, 205, 211, 0.98 * fade)
        } else {
            rgba(255, 255, 255, 0.68 * fade)
        },
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    let body_y = y_in + bar_h + 12.0;
    let body_h = (h - bar_h - 14.0).max(130.0);
    let left_w = 150.0_f32;
    let right_x = x + left_w + 18.0;
    let right_w = (x + w - right_x).max(220.0);

    // 1. Prominent Apple Record Ring Anchor (morphs cleanly circle -> rounded square on record)
    let btn_cx = x + left_w * 0.5;
    let btn_cy = body_y + body_h * 0.44;
    let is_counting = app.rec_countdown_until_ms.is_some();
    let is_rec = app.rec_state.active;
    let (rec_act, ring_col, inner_r, inner_rad) = if is_counting {
        (UiAction::RecorderCancelCountdown, rgba(251, 113, 133, 0.85 * fade), 11.0, 4.0)
    } else if is_rec {
        (UiAction::RecorderStop, rgba(244, 63, 94, 0.92 * fade), 11.5, 4.5)
    } else {
        (UiAction::RecorderStart, rgba(255, 255, 255, 0.34 * fade), 21.0, 21.0)
    };
    let rec_cid = action_control_id(&rec_act);
    let (rhov, rprs) = app.control_anim(rec_cid);
    paint_radial_glow(
        dc,
        btn_cx,
        btn_cy,
        42.0,
        42.0,
        rgba(244, 63, 94, if is_rec || is_counting { 0.28 } else { lerp(0.10, 0.24, rhov) } * fade),
    );
    dc.SetTransform(&(scale_around_point(btn_cx, btn_cy, button_tactile_scale_bounce(app, rec_cid, rhov, rprs)) * base_tx));
    stroke_rounded(
        dc,
        rect(btn_cx - 28.0, btn_cy - 28.0, btn_cx + 28.0, btn_cy + 28.0),
        28.0,
        ring_col,
        2.4,
    );
    fill_rounded(
        dc,
        rect(btn_cx - inner_r, btn_cy - inner_r, btn_cx + inner_r, btn_cy + inner_r),
        inner_rad,
        rgba(244, 63, 94, lerp(0.88, 1.0, rhov) * fade),
    );
    if is_counting {
        if let Some(until) = app.rec_countdown_until_ms {
            let d = ((until.saturating_sub(get_tick_ms()) + 999) / 1000).clamp(1, 3);
            draw_per_digit_odometer(gpu, dc, app, 107, &gpu.styles.title, &format!("{d}"), rect(btn_cx - 18.0, btn_cy - 18.0, btn_cx + 18.0, btn_cy + 18.0), rgba(255, 255, 255, fade), DWRITE_TEXT_ALIGNMENT_CENTER);
        }
    }
    dc.SetTransform(&base_tx);
    if interactive {
        push_hit(app, cx, sc, btn_cx - 30.0, btn_cy - 30.0, 60.0, 60.0, rec_act);
    }

    // Caption / Pause button below Apple Record ring
    let sub_y = btn_cy + 36.0;
    if is_rec {
        let secs = app.rec_state.elapsed_secs as u64;
        let p_act = UiAction::RecorderTogglePause;
        let (ph, _) = app.control_anim(action_control_id(&p_act));
        let pr = rect(btn_cx - 46.0, sub_y, btn_cx + 46.0, sub_y + 22.0);
        fill_rounded(dc, pr, 11.0, rgba(26, 26, 29, lerp(0.90, 1.0, ph) * fade));
        if app.rec_state.paused {
            draw_vector_play(dc, pr.left + 20.0, sub_y + 11.0, rgba(248, 250, 252, 0.96 * fade));
        } else {
            draw_vector_pause(dc, pr.left + 20.0, sub_y + 11.0, rgba(248, 250, 252, 0.96 * fade));
        }
        draw_per_digit_odometer(
            gpu,
            dc,
            app,
            107,
            &gpu.styles.caption,
            &format!("{:02}:{:02}", secs / 60, secs % 60),
            rect(pr.left + 30.0, pr.top, pr.right - 8.0, pr.bottom),
            rgba(255, 255, 255, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
        );
        if interactive {
            push_hit(app, cx, sc, pr.left, pr.top, 92.0, 22.0, p_act);
        }
    } else {
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            if is_counting {
                "Cancel"
            } else {
                match rec.target {
                    RecTarget::FullScreen => "Record Screen",
                    RecTarget::Region => "Select Region",
                    RecTarget::ActiveWindow => "Record Window",
                }
            },
            rect(x + 4.0, sub_y, x + left_w - 4.0, sub_y + 20.0),
            rgba(255, 255, 255, 0.62 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    }

    // Whisper hairline divider
    if let Ok(div) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.06 * fade), None) {
        dc.DrawLine(Vector2::new(right_x - 10.0, body_y + 6.0), Vector2::new(right_x - 10.0, body_y + body_h - 6.0), &div, 0.9, None);
    }

    // 2. Right Control Center Strip: Spring-Animated Target Segmented Bar + Format Pill
    let row1_y = body_y + 8.0;
    let fmt_w = 88.0;
    let tgt_w = (right_w - fmt_w - 10.0).max(150.0);
    draw_ios_segmented_control_n(
        gpu,
        dc,
        app,
        cx,
        sc,
        rect(right_x, row1_y, right_x + tgt_w, row1_y + 28.0),
        app.seg_rec_target_t.value,
        &[
            ("Screen", UiAction::RecorderSetTarget(RecTarget::FullScreen)),
            ("Region", UiAction::RecorderSetTarget(RecTarget::Region)),
            ("Window", UiAction::RecorderSetTarget(RecTarget::ActiveWindow)),
        ],
        None,
        None,
        fade,
        interactive,
    );
    draw_ios_segmented_control_n(
        gpu,
        dc,
        app,
        cx,
        sc,
        rect(right_x + tgt_w + 10.0, row1_y, right_x + tgt_w + 10.0 + fmt_w, row1_y + 28.0),
        app.seg_rec_format_t.value,
        &[
            ("MP4", UiAction::RecorderSetFormat(RecFormat::Mp4)),
            ("GIF", UiAction::RecorderSetFormat(RecFormat::Gif)),
        ],
        None,
        None,
        fade,
        interactive,
    );

    // 3. Minimal Borderless Option Chips (Cursor, Sys Audio, Mic, Hide Notch, 3s Timer, Auto Shelf, Ripple)
    let row2_y = body_y + 36.0;
    let toggles = [
        ("Cursor", rec.show_cursor, UiAction::RecorderToggleCursor),
        ("Sys Aud", rec.record_system_audio, UiAction::RecorderToggleSysAudio),
        ("Mic", rec.record_mic_audio, UiAction::RecorderToggleMicAudio),
        ("Show Nens", app.config.recorder_include_nens, UiAction::RecorderToggleIncludeNens),
        ("3s Timer", rec.countdown_enabled, UiAction::RecorderToggleCountdown),
        ("Auto Shelf", rec.auto_add_shelf, UiAction::RecorderToggleAutoShelf),
        ("Ripple", rec.click_ripple_enabled, UiAction::RecorderToggleClickRipple),
    ];
    let chip_cols = 4;
    let chip_w = (right_w - 18.0) / 4.0;
    for (idx, (lbl, on, act)) in toggles.into_iter().enumerate() {
        let col = idx % chip_cols;
        let row = idx / chip_cols;
        let tx = right_x + col as f32 * (chip_w + 6.0);
        let ty = row2_y + row as f32 * 27.0;
        let tr = rect(tx, ty, tx + chip_w, ty + 23.0);
        let tid = action_control_id(&act);
        let (thov, tprs) = app.control_anim(tid);
        dc.SetTransform(&(scale_around_point(tx + chip_w * 0.5, ty + 11.5, button_tactile_scale_bounce(app, tid, thov, tprs)) * base_tx));
        if on || thov > 0.03 {
            fill_rounded(
                dc,
                tr,
                11.5,
                if on {
                    rgba_f(acc_r, acc_g, acc_b, lerp(0.18, 0.28, thov) * fade)
                } else {
                    rgba(255, 255, 255, 0.06 * thov * fade)
                },
            );
        }
        fill_rounded(
            dc,
            rect(tx + 9.0, ty + 9.0, tx + 14.0, ty + 14.0),
            2.5,
            if on { rgba_f(acc_r, acc_g, acc_b, fade) } else { rgba(255, 255, 255, 0.24 * fade) },
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            lbl,
            rect(tx + 18.0, ty, tx + chip_w - 4.0, ty + 23.0),
            rgba(255, 255, 255, if on { 0.96 } else { lerp(0.46, 0.84, thov) } * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        dc.SetTransform(&base_tx);
        if interactive {
            push_hit(app, cx, sc, tx, ty, chip_w, 23.0, act);
        }
    }

    // 4. Clean Compact Inline Resolution & FPS Bar
    let row3_y = row2_y + 58.0;
    let fps_w = 114.0;
    let res_w = (right_w - fps_w - 10.0).max(140.0);
    draw_inline_chip_row(
        gpu,
        dc,
        app,
        cx,
        sc,
        right_x,
        row3_y,
        res_w,
        22.0,
        &[
            (RecResolution::R480p, "480p", UiAction::RecorderSetResolution(RecResolution::R480p)),
            (RecResolution::R720p, "720p", UiAction::RecorderSetResolution(RecResolution::R720p)),
            (RecResolution::R1080p, "1080p", UiAction::RecorderSetResolution(RecResolution::R1080p)),
            (RecResolution::Native, "Native", UiAction::RecorderSetResolution(RecResolution::Native)),
        ],
        rec.resolution,
        fade,
        interactive,
    );
    draw_inline_chip_row(
        gpu,
        dc,
        app,
        cx,
        sc,
        right_x + res_w + 10.0,
        row3_y,
        fps_w,
        22.0,
        &[
            (RecFps::Fps24, "24", UiAction::RecorderSetFps(RecFps::Fps24)),
            (RecFps::Fps30, "30", UiAction::RecorderSetFps(RecFps::Fps30)),
            (RecFps::Fps60, "60fps", UiAction::RecorderSetFps(RecFps::Fps60)),
        ],
        rec.fps,
        fade,
        interactive,
    );

    // 5. Audio Output & Microphone Device Selectors (OLED Dropdown Menus)
    let row4_y = row3_y + 27.0;
    let dev_w = (right_w - 8.0) * 0.5;
    let out_name = crate::widgets::audio_power::audio_device_label(
        rec.audio_output_device_id.as_deref(),
        &app.rec_output_devices,
    );
    let in_name = crate::widgets::audio_power::audio_device_label(
        rec.audio_input_device_id.as_deref(),
        &app.rec_input_devices,
    );
    let out_short = if rec.audio_output_device_id.is_none() {
        "Out: Default (Win) ▾".to_string()
    } else {
        format!("Out: {out_name} ▾")
    };
    let in_short = if rec.audio_input_device_id.is_none() {
        "Mic: Default (Win) ▾".to_string()
    } else {
        format!("Mic: {in_name} ▾")
    };
    let menu_blocking_hits = app.rec_out_menu_open || app.rec_in_menu_open;
    let out_btn_r = rect(right_x, row4_y, right_x + dev_w, row4_y + 22.0);
    let in_btn_r = rect(right_x + dev_w + 8.0, row4_y, right_x + dev_w * 2.0 + 8.0, row4_y + 22.0);
    for (dr, lbl, open, act) in [
        (out_btn_r, out_short, app.rec_out_menu_open, UiAction::RecorderToggleOutputMenu),
        (in_btn_r, in_short, app.rec_in_menu_open, UiAction::RecorderToggleInputMenu),
    ] {
        let cid = action_control_id(&act);
        let (hov, _) = app.control_anim(cid);
        fill_rounded(
            dc,
            dr,
            11.0,
            if open {
                rgba_f(acc_r, acc_g, acc_b, 0.24 * fade)
            } else {
                rgba(22, 22, 26, lerp(0.92, 1.0, hov) * fade)
            },
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            &lbl,
            rect(dr.left + 8.0, dr.top, dr.right - 8.0, dr.bottom),
            rgba(226, 232, 240, if open { 0.98 } else { lerp(0.76, 0.96, hov) } * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive && !menu_blocking_hits {
            push_hit(app, cx, sc, dr.left, dr.top, dev_w, 22.0, act);
        } else if interactive && open {
            push_hit(app, cx, sc, dr.left, dr.top, dev_w, 22.0, act);
        }
    }

    // 6. Post-Recording Quick Trim Bar (In / Out range + 1-tap Trim)
    if let Some(ref last_rec) = app.rec_last_path {
        if !is_rec && last_rec.exists() {
            let row5_y = row4_y + 26.0;
            let bar_r = rect(right_x, row5_y, right_x + right_w, row5_y + 22.0);
            fill_rounded(dc, bar_r, 11.0, rgba(18, 18, 20, 0.96 * fade));
            let s_pct = (app.rec_trim_start_frac * 100.0).round() as i32;
            let e_pct = (app.rec_trim_end_frac * 100.0).round() as i32;
            let btn_specs: [(&str, f32, UiAction, bool); 5] = [
                ("In-", 26.0, UiAction::RecorderTrimAdjustStart(-0.05), false),
                ("In+", 26.0, UiAction::RecorderTrimAdjustStart(0.05), false),
                ("Out-", 30.0, UiAction::RecorderTrimAdjustEnd(-0.05), false),
                ("Out+", 30.0, UiAction::RecorderTrimAdjustEnd(0.05), false),
                (
                    if app.rec_trim_busy { "..." } else { "Trim" },
                    44.0,
                    UiAction::RecorderQuickTrim,
                    true,
                ),
            ];
            let label_w = (right_w - 176.0).max(52.0);
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &format!("{s_pct}%–{e_pct}%"),
                rect(right_x + 8.0, row5_y, right_x + 8.0 + label_w, row5_y + 22.0),
                rgba(228, 228, 231, 0.88 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let mut bx = right_x + label_w + 10.0;
            for (lbl, bw, act, is_primary) in btn_specs {
                if bx + bw > bar_r.right - 2.0 {
                    break;
                }
                let br = rect(bx, row5_y + 2.0, bx + bw, row5_y + 20.0);
                fill_rounded(
                    dc,
                    br,
                    9.0,
                    if is_primary {
                        rgba(244, 63, 94, 0.84 * fade)
                    } else {
                        rgba(255, 255, 255, 0.09 * fade)
                    },
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    lbl,
                    br,
                    rgba(255, 255, 255, 0.94 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                if interactive && !menu_blocking_hits {
                    push_hit(app, cx, sc, br.left, br.top, bw, 18.0, act);
                }
                bx += bw + 3.0;
            }
        }
    }

    // 7. Spring-Animated OLED Audio Device Dropdown Popovers (Audio Output / Microphone)
    for (is_out, menu_t_val, anchor_r, selected_id, devs, toggle_act) in [
        (
            true,
            app.rec_out_menu_t.value.clamp(0.0, 1.0),
            out_btn_r,
            rec.audio_output_device_id.clone(),
            app.rec_output_devices.clone(),
            UiAction::RecorderToggleOutputMenu,
        ),
        (
            false,
            app.rec_in_menu_t.value.clamp(0.0, 1.0),
            in_btn_r,
            rec.audio_input_device_id.clone(),
            app.rec_input_devices.clone(),
            UiAction::RecorderToggleInputMenu,
        ),
    ] {
        if menu_t_val <= 0.015 {
            continue;
        }
        let m_a = menu_t_val * fade;
        let m_scale = lerp(0.95, 1.0, menu_t_val);
        let m_slide = lerp(6.0, 0.0, menu_t_val);
        let max_extra = devs.len().min(4);
        let row_h = 24.0_f32;
        let pop_w = (right_w * 0.66).clamp(210.0, 290.0);
        let pop_h = 34.0 + (1 + max_extra) as f32 * (row_h + 3.0) + 4.0;
        let pop_l = if is_out {
            anchor_r.left.min(x + w - pop_w - 4.0).max(x + 4.0)
        } else {
            (anchor_r.right - pop_w).max(x + 4.0)
        };
        let pop_b = (anchor_r.top - 4.0).max(y_in + pop_h + 4.0);
        let pop_t = (pop_b - pop_h).max(y_in + 2.0);
        let pop_r = rect(pop_l, pop_t, pop_l + pop_w, pop_b);
        let anchor_origin_x = (anchor_r.left + anchor_r.right) * 0.5;
        let pop_tx = scale_around_point(anchor_origin_x, pop_b, m_scale)
            * Matrix3x2::translation(0.0, m_slide)
            * base_tx;
        dc.SetTransform(&pop_tx);
        fill_rounded(dc, rect(pop_r.left - 3.0, pop_r.top + 3.0, pop_r.right + 3.0, pop_r.bottom + 7.0), 16.0, rgba(0, 0, 0, 0.52 * m_a));
        fill_rounded(dc, pop_r, 14.0, rgba(16, 16, 20, 0.98 * m_a));
        stroke_rounded(dc, pop_r, 14.0, rgba(255, 255, 255, 0.10 * m_a), 1.0);
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            if is_out { "System Audio Output" } else { "Microphone Input" },
            rect(pop_r.left + 12.0, pop_r.top + 6.0, pop_r.right - 34.0, pop_r.top + 26.0),
            rgba(248, 250, 252, 0.96 * m_a),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        let cls_r = rect(pop_r.right - 26.0, pop_r.top + 7.0, pop_r.right - 8.0, pop_r.top + 25.0);
        fill_rounded(dc, cls_r, 8.0, rgba(26, 26, 29, m_a));
        draw_vector_close_x(dc, (cls_r.left + cls_r.right) * 0.5, (cls_r.top + cls_r.bottom) * 0.5, rgba(226, 232, 240, 0.92 * m_a));
        if interactive && menu_t_val > 0.55 {
            push_hit(app, cx, sc, cls_r.left, cls_r.top, 18.0, 18.0, toggle_act);
        }

        let mut rows: Vec<(Option<String>, String)> = Vec::with_capacity(1 + max_extra);
        rows.push((None, "Default (Follow Windows)".to_string()));
        for d in devs.into_iter().take(4) {
            rows.push((Some(d.id), d.name));
        }
        for (ri, (dev_id, dev_label)) in rows.into_iter().enumerate() {
            let ry = pop_r.top + 30.0 + ri as f32 * (row_h + 3.0);
            let rr = rect(pop_r.left + 8.0, ry, pop_r.right - 8.0, ry + row_h);
            let is_sel = selected_id.as_deref() == dev_id.as_deref();
            let act = if is_out {
                UiAction::RecorderSelectOutputDevice(dev_id)
            } else {
                UiAction::RecorderSelectInputDevice(dev_id)
            };
            let (rhov, _) = app.control_anim(action_control_id(&act));
            fill_rounded(
                dc,
                rr,
                9.0,
                if is_sel {
                    rgba_f(acc_r, acc_g, acc_b, 0.24 * m_a)
                } else {
                    rgba(26, 26, 30, lerp(0.90, 1.0, rhov) * m_a)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &dev_label,
                rect(rr.left + 10.0, ry, rr.right - 22.0, ry + row_h),
                rgba(244, 244, 248, if is_sel { 0.98 } else { lerp(0.80, 0.96, rhov) } * m_a),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if is_sel {
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    "✓",
                    rect(rr.right - 22.0, ry, rr.right - 6.0, ry + row_h),
                    rgba(52, 211, 153, m_a),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
            }
            if interactive && menu_t_val > 0.55 {
                push_hit(app, cx, sc, rr.left, rr.top, rr.right - rr.left, row_h, act);
            }
        }
        dc.SetTransform(&base_tx);
    }
}

