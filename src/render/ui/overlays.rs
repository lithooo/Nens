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
    ShelfMode, StoredNotificationSource, UiAction, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W,
};
use crate::config::{
    AccentColorMode, AiMode, FloatingLyricsStyle, FocusSoundKind, MascotExpression, MediaBgMode,
    MediaBgPreset, MotionPreset, NotchShapeMode, PageId, RecFormat, RecFps, RecResolution,
    RecTarget, ThemeKind,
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

pub(super) unsafe fn draw_fitted_bitmap(
    dc: &ID2D1DeviceContext,
    bmp: &ID2D1Bitmap,
    box_r: D2D_RECT_F,
    radius: f32,
    vis_a: f32,
    paper_bg: bool,
) {
    let sz = bmp.GetSize();
    let bw = sz.width.max(1.0);
    let bh = sz.height.max(1.0);
    let av_w = (box_r.right - box_r.left - 8.0).max(40.0);
    let av_h = (box_r.bottom - box_r.top - 8.0).max(40.0);
    let ratio = (av_w / bw).min(av_h / bh);
    let draw_w = bw * ratio;
    let draw_h = bh * ratio;
    let ix = box_r.left + 4.0 + (av_w - draw_w) * 0.5;
    let iy = box_r.top + 4.0 + (av_h - draw_h) * 0.5;
    let fit_r = rect(ix, iy, ix + draw_w, iy + draw_h);
    if paper_bg {
        fill_rounded(dc, fit_r, radius, rgba(248, 250, 252, 0.98 * vis_a));
    }
    draw_rounded_bitmap(dc, bmp, fit_r, radius, vis_a);
}

pub(super) unsafe fn draw_media_transport_bar(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    active: bool,
    bar_r: D2D_RECT_F,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    vis_a: f32,
) {
    let playing = app.media_preview.playing;
    let pos = app.media_preview.position_secs;
    let dur = app.media_preview.duration_secs;
    let vol = app.media_preview.volume as f32;
    let muted = app.media_preview.muted;

    fill_rounded(dc, bar_r, 10.0, rgba(255, 255, 255, 0.055 * vis_a));
    let cy = (bar_r.top + bar_r.bottom) * 0.5;

    // Play/Pause
    let pp_r = rect(bar_r.left + 6.0, cy - 12.0, bar_r.left + 32.0, cy + 12.0);
    let (pph, _) = app.control_anim(action_control_id(&UiAction::LightboxPreviewPlayPause));
    fill_rounded(dc, pp_r, 8.0, rgba_f(acc_r, acc_g, acc_b, lerp(0.24, 0.42, pph) * vis_a));
    if playing {
        draw_vector_pause(dc, (pp_r.left + pp_r.right) * 0.5, cy, rgba(255, 255, 255, 0.96 * vis_a));
    } else {
        draw_vector_play(dc, (pp_r.left + pp_r.right) * 0.5, cy, rgba(255, 255, 255, 0.96 * vis_a));
    }
    if active {
        push_hit(app, cx, sc, pp_r.left, pp_r.top, 26.0, 24.0, UiAction::LightboxPreviewPlayPause);
    }

    // Stop button
    let st_r = rect(pp_r.right + 5.0, cy - 12.0, pp_r.right + 29.0, cy + 12.0);
    let (sth, _) = app.control_anim(action_control_id(&UiAction::LightboxPreviewStop));
    fill_rounded(dc, st_r, 8.0, rgba(255, 255, 255, lerp(0.08, 0.20, sth) * vis_a));
    let scx = (st_r.left + st_r.right) * 0.5;
    fill_rounded(dc, rect(scx - 4.0, cy - 4.0, scx + 4.0, cy + 4.0), 1.5, rgba(255, 255, 255, 0.90 * vis_a));
    if active {
        push_hit(app, cx, sc, st_r.left, st_r.top, 24.0, 24.0, UiAction::LightboxPreviewStop);
    }

    // Time Elapsed
    let t_cur = format_time_secs(pos);
    let t_tot = format_time_secs(dur);
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &t_cur,
        rect(st_r.right + 6.0, bar_r.top, st_r.right + 42.0, bar_r.bottom),
        rgba(255, 255, 255, 0.80 * vis_a),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    // Seekbar + Volume cluster
    let vol_bar_w = 46.0;
    let vol_end = bar_r.right - 10.0;
    let vol_start = vol_end - vol_bar_w;
    let mute_r = rect(vol_start - 26.0, cy - 11.0, vol_start - 4.0, cy + 11.0);
    let tot_l = mute_r.left - 40.0;
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &t_tot,
        rect(tot_l, bar_r.top, mute_r.left - 4.0, bar_r.bottom),
        rgba(255, 255, 255, 0.58 * vis_a),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    let seek_l = st_r.right + 46.0;
    let seek_r = (tot_l - 6.0).max(seek_l + 40.0);
    let seek_w = seek_r - seek_l;
    let ratio = if dur > 0.05 { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
    fill_rounded(dc, rect(seek_l, cy - 2.5, seek_r, cy + 2.5), 2.5, rgba(255, 255, 255, 0.16 * vis_a));
    if ratio > 0.005 {
        fill_rounded(dc, rect(seek_l, cy - 2.5, seek_l + seek_w * ratio, cy + 2.5), 2.5, rgba_f(acc_r, acc_g, acc_b, 0.95 * vis_a));
    }
    let knob_x = seek_l + seek_w * ratio;
    fill_rounded(dc, rect(knob_x - 4.5, cy - 4.5, knob_x + 4.5, cy + 4.5), 4.5, rgba(255, 255, 255, 0.96 * vis_a));
    if active {
        push_hit_preview_drag(app, cx, sc, seek_l - 3.0, bar_r.top + 2.0, seek_w + 6.0, bar_r.bottom - bar_r.top - 4.0, UiAction::LightboxPreviewSeekRatio(ratio), true);
    }

    // Mute toggle
    let (mh, _) = app.control_anim(action_control_id(&UiAction::LightboxPreviewToggleMute));
    if mh > 0.02 {
        fill_rounded(dc, mute_r, 7.0, rgba(255, 255, 255, 0.12 * mh * vis_a));
    }
    draw_vector_speaker(dc, (mute_r.left + mute_r.right) * 0.5 - 1.5, cy, muted, rgba(255, 255, 255, 0.88 * vis_a));
    if active {
        push_hit(app, cx, sc, mute_r.left, mute_r.top, 22.0, 22.0, UiAction::LightboxPreviewToggleMute);
    }

    // Volume slider
    let eff_v = if muted { 0.0 } else { vol.clamp(0.0, 1.0) };
    fill_rounded(dc, rect(vol_start, cy - 2.0, vol_end, cy + 2.0), 2.0, rgba(255, 255, 255, 0.16 * vis_a));
    if eff_v > 0.01 {
        fill_rounded(dc, rect(vol_start, cy - 2.0, vol_start + vol_bar_w * eff_v, cy + 2.0), 2.0, rgba(255, 255, 255, 0.90 * vis_a));
    }
    if active {
        push_hit_preview_drag(app, cx, sc, vol_start - 3.0, bar_r.top + 2.0, vol_bar_w + 6.0, bar_r.bottom - bar_r.top - 4.0, UiAction::LightboxPreviewVolRatio(eff_v), false);
    }
}

pub(super) unsafe fn draw_scrolled_text_preview(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    text: &str,
    box_r: D2D_RECT_F,
    vis_a: f32,
) {
    let pad = 10.0;
    let text_w = (box_r.right - box_r.left - pad * 2.0 - 8.0).max(80.0);
    let vis_h = (box_r.bottom - box_r.top - pad * 2.0).max(40.0);
    let ar_count = text.chars().filter(|c| ('\u{0600}'..='\u{06FF}').contains(c)).count();
    let en_count = text.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let rtl = ar_count > 0 && ar_count >= en_count;
    let fmt = if rtl { &gpu.styles.body } else { &gpu.styles.mono };
    let total_h = measure_wrapped_height(gpu, fmt, text, text_w);
    app.lightbox_max_scroll = (total_h - vis_h).max(0.0);
    app.lightbox_scroll = app.lightbox_scroll.clamp(0.0, app.lightbox_max_scroll);

    let clip = rect(box_r.left + 4.0, box_r.top + 4.0, box_r.right - 4.0, box_r.bottom - 4.0);
    dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    let draw_r = rect(
        box_r.left + pad,
        box_r.top + pad - app.lightbox_scroll,
        box_r.left + pad + text_w,
        box_r.top + pad - app.lightbox_scroll + total_h + 24.0,
    );
    if rtl {
        draw_styled_layout_rtl(gpu, dc, fmt, text, &[], draw_r, rgba(240, 244, 250, 0.94 * vis_a), true);
    } else {
        draw_text_scrolled(dc, fmt, text, draw_r, rgba(232, 238, 248, 0.94 * vis_a));
    }
    dc.PopAxisAlignedClip();

    if app.lightbox_max_scroll > 1.0 && vis_h > 24.0 {
        draw_oled_scrollbar(
            dc,
            app,
            cx,
            sc,
            OledScrollId::LightboxText,
            box_r.right - 3.0,
            box_r.top + pad,
            box_r.bottom - pad,
            app.lightbox_scroll,
            app.lightbox_max_scroll,
            vis_h,
            vis_a,
            None,
        );
    }
}

pub(super) unsafe fn draw_lightbox_action_bar(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    active: bool,
    btn_y: f32,
    buttons: &[(&str, UiAction, bool)],
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    vis_a: f32,
) {
    if buttons.is_empty() {
        return;
    }
    let btn_w = 96.0;
    let btn_gap = 10.0;
    let total_bw = btn_w * buttons.len() as f32 + btn_gap * (buttons.len().saturating_sub(1)) as f32;
    let start_bx = cx - total_bw * 0.5;
    for (bi, (lbl, act, accented)) in buttons.iter().enumerate() {
        let bx = start_bx + bi as f32 * (btn_w + btn_gap);
        let br = rect(bx, btn_y, bx + btn_w, btn_y + 26.0);
        let (bh, _) = app.control_anim(action_control_id(act));
        let bg = if *accented {
            rgba_f(acc_r, acc_g, acc_b, lerp(0.32, 0.48, bh) * vis_a)
        } else {
            rgba(255, 255, 255, lerp(0.10, 0.22, bh) * vis_a)
        };
        fill_rounded(dc, br, 10.0, bg);
        draw_text_aligned(dc, &gpu.styles.small, lbl, br, rgba(255, 255, 255, 0.96 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if active {
            push_hit(app, cx, sc, bx, btn_y, btn_w, 26.0, act.clone());
        }
    }
}

pub(super) unsafe fn draw_clipboard_lightbox(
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
    app.lightbox_has_animated_media = false;
    let Some(target) = app.lightbox_target.clone().or_else(|| app.last_lightbox_target.clone()) else {
        return;
    };
    let active = app.lightbox_target.is_some();
    let lb = app.lightbox_t.value.clamp(0.0, 1.0);
    let vis_a = fade * lb;
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);

    // Pure #000000 OLED lightbox dim backdrop
    fill_rounded(dc, rect(left, 0.0, left + pw, ph), 22.0, rgba(0, 0, 0, 0.88 * vis_a));
    if active {
        push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::LightboxClose);
    }

    let target_mx = left + 34.0;
    let target_my = 14.0;
    let target_mw = (pw - 68.0).max(280.0);
    let target_mh = (ph - 28.0).max(190.0);
    let morph = smooth_step(0.0, 1.0, lb);
    let (mx, my, mw, mh, modal_rad) = if let Some((sl, st, sr, sb)) = app.lightbox_source_rect {
        let sw = (sr - sl).max(24.0);
        let sh = (sb - st).max(24.0);
        (
            lerp(sl, target_mx, morph),
            lerp(st, target_my, morph),
            lerp(sw, target_mw, morph),
            lerp(sh, target_mh, morph),
            lerp(12.0, 16.0, morph),
        )
    } else {
        let zoom = lerp(0.92, 1.0, morph);
        let w_z = target_mw * zoom;
        let h_z = target_mh * zoom;
        (
            target_mx + (target_mw - w_z) * 0.5,
            target_my + (target_mh - h_z) * 0.5,
            w_z,
            h_z,
            16.0,
        )
    };
    dc.SetTransform(&notch_base_tx(app, cx, sc));

    let mr = rect(mx, my, mx + mw, my + mh);
    fill_rounded(dc, rect(mx - 4.0, my + 4.0, mx + mw + 4.0, my + mh + 10.0), modal_rad + 2.0, rgba(0, 0, 0, 0.38 * vis_a));
    fill_rounded(dc, mr, modal_rad, rgba(18, 18, 20, 0.98 * vis_a));
    if active {
        // Clicking modal interior shouldn't dismiss overlay
        let keep_act = match &target {
            LightboxTarget::Clipboard(id) => UiAction::ClipSelect(*id),
            LightboxTarget::Shelf(idx) => UiAction::ShelfSelect(*idx),
            LightboxTarget::PhonePhoto(_) => UiAction::ShelfScrollDelta(0.0),
        };
        push_hit(app, cx, sc, mx, my, mw, mh, keep_act);
    }

    let ui_a = vis_a * smooth_step(0.30, 0.85, lb);
    let header_r = rect(mx + 14.0, my + 6.0, (mx + mw - 42.0).max(mx + 40.0), my + 28.0);
    let close_r = rect(mx + mw - 34.0, my + 6.0, mx + mw - 10.0, my + 28.0);
    if ui_a > 0.02 {
        let (clh, _) = app.control_anim(action_control_id(&UiAction::LightboxClose));
        fill_rounded(dc, close_r, 8.0, rgba(255, 255, 255, lerp(0.08, 0.20, clh) * ui_a));
        draw_text_aligned(dc, &gpu.styles.bold, "×", close_r, rgba(255, 255, 255, 0.95 * ui_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    }
    if active {
        push_hit(app, cx, sc, close_r.left, close_r.top, 24.0, 22.0, UiAction::LightboxClose);
    }

    let pad_lr = lerp(4.0, 14.0, morph);
    let pad_t = lerp(4.0, 34.0, morph);
    let pad_b = lerp(4.0, 46.0, morph);
    let box_r = rect(mx + pad_lr, my + pad_t, (mx + mw - pad_lr).max(mx + pad_lr + 16.0), (my + mh - pad_b).max(my + pad_t + 16.0));
    fill_rounded(dc, box_r, lerp(10.0, 12.0, morph), rgba(255, 255, 255, 0.03 * vis_a));
    let btn_y = my + mh - 38.0;

    match target {
        LightboxTarget::Clipboard(target_id) => {
            enum ClipPreviewKind {
                Image,
                Text,
            }
            let clip_info = app.clipboard_history.items.iter().find(|e| e.id == target_id).map(|entry| {
                match &entry.payload {
                    ClipboardPayload::Image(img) => (
                        ClipPreviewKind::Image,
                        format!("{}×{}  ·  {}  ·  Esc / Space to close", img.width, img.height, entry.time_label),
                        gpu.get_or_load_clipboard_thumb(target_id, &img.bytes),
                    ),
                    ClipboardPayload::Text(txt) => (
                        ClipPreviewKind::Text,
                        format!("Clipboard Text  ·  {} chars  ·  {}  ·  Esc / Space", txt.chars().count(), entry.time_label),
                        None,
                    ),
                }
            });
            if let Some((kind, info, bmp_opt)) = clip_info {
                draw_text_aligned(dc, &gpu.styles.small, &info, header_r, rgba(255, 255, 255, 0.72 * vis_a), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                match kind {
                    ClipPreviewKind::Image => {
                        if let Some(bmp) = bmp_opt {
                            draw_fitted_bitmap(dc, &bmp, box_r, 8.0, vis_a, false);
                        }
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("OCR", UiAction::LightboxImageOcr, false),
                                ("Compress", UiAction::LightboxImageCompress, false),
                                ("Transform", UiAction::LightboxImageTransform, false),
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Save As...", UiAction::LightboxSaveAs, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                    ClipPreviewKind::Text => {
                        let txt_opt = app.clipboard_history.items.iter().find(|e| e.id == target_id).and_then(|e| match &e.payload {
                            ClipboardPayload::Text(t) => Some((t.clone(), matches!(e.smart_kind(), SmartClipKind::Url { .. }))),
                            _ => None,
                        });
                        let is_url = txt_opt.as_ref().is_some_and(|(_, u)| *u);
                        if let Some((txt, _)) = txt_opt {
                            draw_scrolled_text_preview(gpu, dc, app, cx, sc, &txt, box_r, vis_a);
                        }
                        if is_url {
                            draw_lightbox_action_bar(
                                gpu,
                                dc,
                                app,
                                cx,
                                sc,
                                active,
                                btn_y,
                                &[
                                    ("Open URL", UiAction::LightboxLinkOpen, true),
                                    ("Copy Clean URL", UiAction::LightboxLinkCopyClean, false),
                                    ("Copy Text", UiAction::LightboxCopy, false),
                                ],
                                acc_r,
                                acc_g,
                                acc_b,
                                vis_a,
                            );
                        } else {
                            draw_lightbox_action_bar(
                                gpu,
                                dc,
                                app,
                                cx,
                                sc,
                                active,
                                btn_y,
                                &[
                                    ("Copy Text", UiAction::LightboxCopy, false),
                                    ("Send to AI", UiAction::LightboxSendToAi, true),
                                ],
                                acc_r,
                                acc_g,
                                acc_b,
                                vis_a,
                            );
                        }
                    }
                }
            }
        }
        LightboxTarget::Shelf(idx) => {
            if let Some((kind, title_hdr, path, item_name)) = app.active_shelf_items().get(idx).map(|item| {
                (
                    classify_preview_path(&item.path),
                    format!("{}  ·  {}  ·  Esc / Space", item.name, item.formatted_size()),
                    item.path.clone(),
                    item.name.clone(),
                )
            }) {
                draw_text_aligned(dc, &gpu.styles.small, &title_hdr, header_r, rgba(255, 255, 255, 0.74 * vis_a), DWRITE_TEXT_ALIGNMENT_LEADING, true);

                match kind {
                    PreviewKind::Image => {
                        let now_ms = get_tick_ms();
                        if let Some((anim_bmp, is_multi)) = gpu.get_or_load_animated_frame(&path, now_ms) {
                            draw_fitted_bitmap(dc, &anim_bmp, box_r, 8.0, vis_a, false);
                            if is_multi {
                                app.lightbox_has_animated_media = true;
                                app.dirty = true;
                            }
                        } else if let Some(bmp) = gpu.get_or_load_lightbox_file_image(&path) {
                            draw_fitted_bitmap(dc, &bmp, box_r, 8.0, vis_a, false);
                        }
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("OCR", UiAction::LightboxImageOcr, false),
                                ("Compress", UiAction::LightboxImageCompress, false),
                                ("Transform", UiAction::LightboxImageTransform, false),
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Open App", UiAction::LightboxOpenExternal, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                    PreviewKind::Video => {
                        if active {
                            let rt = gpu.render_target();
                            app.media_preview.tick_and_sync_video(&rt);
                        }
                        let vid_r = rect(box_r.left, box_r.top, box_r.right, box_r.bottom - 48.0);
                        fill_rounded(dc, vid_r, 8.0, rgba(7, 9, 15, 0.95 * vis_a));
                        if let Some(err) = &app.media_preview.error {
                            draw_text_aligned(dc, &gpu.styles.small, err, vid_r, rgba(252, 165, 165, vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, false);
                        } else if let Some(frame) = &app.media_preview.d2d_frame {
                            draw_fitted_bitmap(dc, frame, vid_r, 6.0, vis_a, false);
                        } else {
                            draw_text_aligned(dc, &gpu.styles.small, "Preparing video frame...", vid_r, rgba(255, 255, 255, 0.62 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        }
                        let bar_r = rect(box_r.left + 4.0, box_r.bottom - 42.0, box_r.right - 4.0, box_r.bottom - 4.0);
                        draw_media_transport_bar(gpu, dc, app, cx, sc, active, bar_r, acc_r, acc_g, acc_b, vis_a);
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Open App", UiAction::LightboxOpenExternal, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                    PreviewKind::Audio => {
                        if active {
                            let rt = gpu.render_target();
                            app.media_preview.tick_and_sync_video(&rt);
                        }
                        let vis_r = rect(box_r.left, box_r.top, box_r.right, box_r.bottom - 48.0);
                        draw_text_aligned(
                            dc,
                            &gpu.styles.bold,
                            &item_name,
                            rect(vis_r.left + 16.0, vis_r.top + 14.0, vis_r.right - 16.0, vis_r.top + 38.0),
                            rgba(255, 255, 255, 0.94 * vis_a),
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                        // Animated minimalist audio visualizer bars
                        let bars = 26usize;
                        let bw = 5.0;
                        let bgap = 5.0;
                        let total_vw = bars as f32 * bw + (bars - 1) as f32 * bgap;
                        let vx0 = cx - total_vw * 0.5;
                        let vcy = (vis_r.top + 42.0 + vis_r.bottom) * 0.5;
                        let playing = app.media_preview.playing;
                        for bi in 0..bars {
                            let wave = if playing {
                                0.30 + 0.70 * ((app.phase_radians * 2.2 + bi as f64 * 0.55).sin() as f32 * 0.5 + 0.5)
                            } else {
                                0.16 + 0.10 * ((bi as f32 * 0.8).cos() * 0.5 + 0.5)
                            };
                            let bh = (wave * 56.0).clamp(6.0, 62.0);
                            let bx = vx0 + bi as f32 * (bw + bgap);
                            fill_rounded(
                                dc,
                                rect(bx, vcy - bh * 0.5, bx + bw, vcy + bh * 0.5),
                                2.5,
                                rgba_f(acc_r, acc_g, acc_b, if playing { 0.86 } else { 0.42 } * vis_a),
                            );
                        }
                        if let Some(err) = &app.media_preview.error {
                            draw_text_aligned(dc, &gpu.styles.caption, err, rect(vis_r.left + 12.0, vis_r.bottom - 22.0, vis_r.right - 12.0, vis_r.bottom), rgba(252, 165, 165, vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        }
                        let bar_r = rect(box_r.left + 4.0, box_r.bottom - 42.0, box_r.right - 4.0, box_r.bottom - 4.0);
                        draw_media_transport_bar(gpu, dc, app, cx, sc, active, bar_r, acc_r, acc_g, acc_b, vis_a);
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Open App", UiAction::LightboxOpenExternal, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                    PreviewKind::Pdf => {
                        let (rev, page_index, page_count, loading, err, new_png) =
                            if let Ok(g) = app.pdf_preview.shared.lock() {
                                let png = if g.rev != app.pdf_preview.cached_rev {
                                    g.png_bytes.clone()
                                } else {
                                    None
                                };
                                (g.rev, g.page_index, g.page_count, g.loading, g.error.clone(), png)
                            } else {
                                (0, 0, 0, false, None, None)
                            };
                        if rev != app.pdf_preview.cached_rev {
                            app.pdf_preview.cached_rev = rev;
                            if let Some(bytes) = new_png {
                                app.pdf_preview.cached_bmp = gpu.decode_png_bitmap(&bytes);
                            }
                        }

                        let pdf_r = rect(box_r.left, box_r.top, box_r.right, box_r.bottom - 34.0);
                        if let Some(bmp) = &app.pdf_preview.cached_bmp {
                            draw_fitted_bitmap(dc, bmp, pdf_r, 6.0, vis_a, true);
                        } else if let Some(e) = &err {
                            draw_text_aligned(dc, &gpu.styles.small, e, pdf_r, rgba(252, 165, 165, vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, false);
                        } else if loading {
                            draw_text_aligned(dc, &gpu.styles.small, "Rendering PDF page...", pdf_r, rgba(255, 255, 255, 0.70 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        }

                        // Inline page switcher (< Prev  Page X / Y  Next >)
                        let pnav_y = box_r.bottom - 30.0;
                        let prev_r = rect(cx - 110.0, pnav_y, cx - 50.0, pnav_y + 24.0);
                        let next_r = rect(cx + 50.0, pnav_y, cx + 110.0, pnav_y + 24.0);
                        fill_rounded(dc, prev_r, 7.0, rgba(255, 255, 255, 0.10 * vis_a));
                        fill_rounded(dc, next_r, 7.0, rgba(255, 255, 255, 0.10 * vis_a));
                        draw_text_aligned(dc, &gpu.styles.caption, "< Prev", prev_r, rgba(255, 255, 255, if page_index > 0 { 0.92 } else { 0.35 } * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        draw_text_aligned(dc, &gpu.styles.caption, "Next >", next_r, rgba(255, 255, 255, if page_index + 1 < page_count { 0.92 } else { 0.35 } * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        let pg_lbl = format!("{} / {}", page_index + 1, page_count.max(1));
                        draw_text_aligned(dc, &gpu.styles.caption, &pg_lbl, rect(cx - 46.0, pnav_y, cx + 46.0, pnav_y + 24.0), rgba(255, 255, 255, 0.85 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        if active {
                            push_hit(app, cx, sc, prev_r.left, prev_r.top, 60.0, 24.0, UiAction::LightboxPdfPrevPage);
                            push_hit(app, cx, sc, next_r.left, next_r.top, 60.0, 24.0, UiAction::LightboxPdfNextPage);
                        }

                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Open App", UiAction::LightboxOpenExternal, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                    PreviewKind::TextCode | PreviewKind::Unsupported => {
                        let txt = app.text_preview.clone();
                        draw_scrolled_text_preview(gpu, dc, app, cx, sc, &txt, box_r, vis_a);
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Copy", UiAction::LightboxCopy, false),
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Open App", UiAction::LightboxOpenExternal, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                }
            }
        }
        LightboxTarget::PhonePhoto(path) => {
            let fname = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Phone Photo");
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &format!("{fname} · Phone Gallery · Esc / Space to close"),
                header_r,
                rgba(255, 255, 255, 0.78 * vis_a),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let now_ms = get_tick_ms();
            if let Some((anim_bmp, is_multi)) = gpu.get_or_load_animated_frame(&path, now_ms) {
                draw_fitted_bitmap(dc, &anim_bmp, box_r, 8.0, vis_a, false);
                if is_multi {
                    app.lightbox_has_animated_media = true;
                    app.dirty = true;
                }
            } else if let Some(bmp) = gpu.get_or_load_lightbox_file_image(&path) {
                draw_fitted_bitmap(dc, &bmp, box_r, 8.0, vis_a, false);
            } else {
                draw_text_aligned(dc, &gpu.styles.small, "Preparing photo...", box_r, rgba(255, 255, 255, 0.62 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            }
            draw_lightbox_action_bar(
                gpu,
                dc,
                app,
                cx,
                sc,
                active,
                btn_y,
                &[
                    ("OCR", UiAction::LightboxImageOcr, false),
                    ("Compress", UiAction::LightboxImageCompress, false),
                    ("Transform", UiAction::LightboxImageTransform, false),
                    ("Send to AI", UiAction::LightboxSendToAi, true),
                    ("Open App", UiAction::LightboxOpenExternal, false),
                ],
                acc_r,
                acc_g,
                acc_b,
                vis_a,
            );
        }
    }

    dc.SetTransform(&notch_base_tx(app, cx, sc));
}


pub(super) unsafe fn draw_detached_translation_pill(
    dc: &ID2D1DeviceContext,
    gpu: &GpuRenderer,
    app: &mut AppState,
    cx: f32,
    _sc: f32,
    pill_cx: f32,
    y: f32,
    alpha: f32,
) {
    let w = 408.0_f32;
    let h = 68.0_f32;
    let l = pill_cx - w * 0.5;
    let r = rect(l, y, l + w, y + h);
    paint_radial_glow(dc, pill_cx, y + h * 0.5, w * 0.54, h * 0.72, rgba(0, 0, 0, 0.64 * alpha));
    fill_rounded(dc, r, 16.0, rgba(0, 0, 0, 0.98 * alpha));
    stroke_rounded(dc, r, 16.0, rgba(255, 255, 255, 0.12 * alpha), 1.0);

    // Top row: Direction badge + source preview + 1-click Copy Translation + Dismiss X
    let dir_r = rect(l + 10.0, y + 7.0, l + 78.0, y + 23.0);
    fill_rounded(dc, dir_r, 8.0, rgba(56, 189, 248, 0.22 * alpha));
    let dir_lbl = if app.translation_pill.direction.is_empty() {
        "AR <-> EN"
    } else {
        app.translation_pill.direction.as_str()
    };
    draw_text_aligned(dc, &gpu.styles.small, dir_lbl, dir_r, rgba(186, 230, 253, 0.96 * alpha), DWRITE_TEXT_ALIGNMENT_CENTER, true);

    let copy_r = rect(l + w - 134.0, y + 7.0, l + w - 34.0, y + 23.0);
    let close_r = rect(l + w - 28.0, y + 7.0, l + w - 10.0, y + 23.0);
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        &app.translation_pill.source_preview,
        rect(dir_r.right + 6.0, y + 7.0, copy_r.left - 6.0, y + 23.0),
        rgba(255, 255, 255, 0.48 * alpha),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    if !app.translation_pill.loading && app.translation_pill.error.is_none() {
        fill_rounded(dc, copy_r, 8.0, rgba(52, 211, 153, 0.24 * alpha));
        draw_text_aligned(dc, &gpu.styles.small, "Copy Translation", copy_r, rgba(167, 243, 208, 0.98 * alpha), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        push_hit(
            app,
            cx,
            1.0,
            copy_r.left,
            copy_r.top - app.notch_top_y_dip,
            copy_r.right - copy_r.left,
            copy_r.bottom - copy_r.top,
            UiAction::TranslateCopy,
        );
    }

    fill_rounded(dc, close_r, 8.0, rgba(26, 26, 29, 0.92 * alpha));
    draw_vector_close_x(dc, (close_r.left + close_r.right) * 0.5, (close_r.top + close_r.bottom) * 0.5, rgba(226, 232, 240, 0.86 * alpha));
    push_hit(
        app,
        cx,
        1.0,
        close_r.left,
        close_r.top - app.notch_top_y_dip,
        close_r.right - close_r.left,
        close_r.bottom - close_r.top,
        UiAction::TranslateDismiss,
    );

    let body_col = if app.translation_pill.error.is_some() {
        rgba(252, 165, 165, 0.94 * alpha)
    } else if app.translation_pill.loading {
        rgba(255, 255, 255, 0.65 * alpha)
    } else {
        rgba(248, 250, 252, 0.96 * alpha)
    };
    let rtl = contains_arabic_rtl(&app.translation_pill.translated);
    draw_wrapped_text_rtl(
        dc,
        &gpu.styles.body,
        &app.translation_pill.translated,
        rect(l + 12.0, y + 26.0, l + w - 12.0, y + h - 6.0),
        body_col,
        rtl,
    );
}

pub fn compute_metaball_neck(pill_w: f32, t: f32) -> (f32, f32) {
    let tt = t.clamp(0.0, 1.0);
    let end_hw = (pill_w * 0.14 * (1.0 - tt * 0.45)).clamp(8.0, 34.0);
    let bridge_tension = (1.0 - tt * 0.85).clamp(0.10, 1.0);
    let pinch_hw = (end_hw * 0.36 * bridge_tension).clamp(2.5, end_hw);
    (end_hw, pinch_hw)
}

pub(super) unsafe fn draw_vertical_metaball_bridge(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    cx: f32,
    top_y: f32,
    bot_y: f32,
    pill_w: f32,
    t: f32,
    fill_col: D2D1_COLOR_F,
    rim_col: D2D1_COLOR_F,
) {
    if bot_y <= top_y + 0.8 {
        return;
    }
    let (end_hw, pinch_hw) = compute_metaball_neck(pill_w, t);
    let mid_y = (top_y + bot_y) * 0.5;
    let Ok(path) = gpu.d2d_factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx - end_hw * 1.15, top_y), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx + end_hw * 1.15, top_y));
    sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
        point1: Vector2::new(cx + end_hw * 0.45, lerp(top_y, mid_y, 0.60)),
        point2: Vector2::new(cx + pinch_hw, mid_y),
        point3: Vector2::new(cx + end_hw * 0.95, bot_y),
    });
    sink.AddLine(Vector2::new(cx - end_hw * 0.95, bot_y));
    sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
        point1: Vector2::new(cx - pinch_hw, mid_y),
        point2: Vector2::new(cx - end_hw * 0.45, lerp(top_y, mid_y, 0.60)),
        point3: Vector2::new(cx - end_hw * 1.15, top_y),
    });
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    if sink.Close().is_ok() {
        if let Ok(br) = dc.CreateSolidColorBrush(&fill_col, None) {
            dc.FillGeometry(&path, &br, None);
        }
        if rim_col.a > 0.01 {
            if let Ok(rbr) = dc.CreateSolidColorBrush(&rim_col, None) {
                dc.DrawGeometry(&path, &rbr, 0.9, None);
            }
        }
    }
}

pub(super) unsafe fn draw_detached_toast_pill(
    dc: &ID2D1DeviceContext,
    gpu: &GpuRenderer,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    y: f32,
    msg: &str,
    alpha: f32,
) {
    let is_err = msg.to_ascii_lowercase().contains("failed");
    let err_id = if is_err { app.last_error_notif_id } else { None };
    let w = (msg.chars().count() as f32 * 6.4 + 34.0).clamp(118.0, 400.0);
    let r = rect(cx - w * 0.5, y, cx + w * 0.5, y + 24.0);
    paint_radial_glow(dc, cx, y + 12.0, w * 0.52, 16.0, rgba(0, 0, 0, 0.55 * alpha));
    fill_rounded(dc, r, 12.0, rgba(0, 0, 0, 0.98 * alpha));
    stroke_rounded(
        dc,
        r,
        12.0,
        if is_err { rgba(248, 113, 113, 0.55 * alpha) } else { rgba(255, 255, 255, 0.14 * alpha) },
        1.0,
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        msg,
        r,
        if is_err { rgba(254, 202, 202, 0.98 * alpha) } else { rgba(248, 250, 252, 0.96 * alpha) },
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if let Some(eid) = err_id {
        if alpha > 0.3 {
            push_hit(app, cx, sc, r.left, r.top, w, 24.0, UiAction::OpenErrorInInbox(eid));
        }
    }
}

/// Sleek detached OLED pill shown below the closed Notch when a newer GitHub Release exists.
pub(super) unsafe fn draw_detached_update_pill(
    dc: &ID2D1DeviceContext,
    gpu: &GpuRenderer,
    app: &mut AppState,
    cx: f32,
    y: f32,
    _sc: f32,
    alpha: f32,
) {
    let Some(upd) = app.available_update.clone() else {
        app.update_pill_bounds_dip = None;
        return;
    };
    use crate::widgets::update_checker::UpdateInstallPhase;
    let phase = app.update_download.phase;
    let in_progress = matches!(
        phase,
        UpdateInstallPhase::Downloading
            | UpdateInstallPhase::Verifying
            | UpdateInstallPhase::Extracting
            | UpdateInstallPhase::Restarting
    );
    let label = match phase {
        UpdateInstallPhase::Idle => {
            format!("Update v{} Available · Install", upd.version_tag.trim_start_matches('v'))
        }
        UpdateInstallPhase::Failed => format!(
            "{} · Retry",
            if app.update_download.status.is_empty() {
                "Update failed"
            } else {
                &app.update_download.status
            }
        ),
        _ => app.update_download.status.clone(),
    };
    let ring_pad = if in_progress { 22.0 } else { 0.0 };
    let w = (label.chars().count() as f32 * 6.4 + 46.0 + ring_pad).clamp(192.0, 310.0);
    let h = 25.0;
    let left = cx - w * 0.5;
    let r = rect(left, y, left + w, y + h);
    let base_tx = Matrix3x2::identity();
    let pill_scale = lerp(0.94, 1.0, app.update_pill_t.value.clamp(0.0, 1.0));
    dc.SetTransform(&scale_around_point(cx, y + h * 0.5, pill_scale));
    let (glow_c, border_c, text_c) = if phase == UpdateInstallPhase::Failed {
        (
            rgba(244, 63, 94, 0.22 * alpha),
            rgba(244, 63, 94, 0.55 * alpha),
            rgba(254, 205, 211, 0.96 * alpha),
        )
    } else {
        (
            rgba(52, 211, 153, 0.22 * alpha),
            rgba(52, 211, 153, 0.45 * alpha),
            rgba(167, 243, 208, 0.96 * alpha),
        )
    };
    paint_radial_glow(dc, cx, y + h * 0.5, w * 0.52, 16.0, glow_c);
    fill_rounded(dc, r, 12.5, rgba(0, 0, 0, 0.98 * alpha));
    stroke_rounded(dc, r, 12.5, border_c, 1.0);

    if in_progress {
        draw_circular_progress_ring(
            dc,
            left + 14.0,
            y + h * 0.5,
            6.5,
            app.update_download.progress.clamp(0.02, 1.0),
            1.8,
            rgba(52, 211, 153, 0.95 * alpha),
            rgba(255, 255, 255, 0.16 * alpha),
        );
    }

    let open_left = left + if in_progress { 24.0 } else { 8.0 };
    let open_w = w - if in_progress { 30.0 } else { 28.0 };
    let open_r = rect(open_left, y, open_left + open_w, y + h);
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &label,
        open_r,
        text_c,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    let hit_top = y - app.notch_top_y_dip;
    push_hit(app, cx, 1.0, left, hit_top, w - if in_progress { 0.0 } else { 24.0 }, h, UiAction::OpenUpdateUrl);

    if !in_progress {
        let cls_r = rect(left + w - 24.0, y + 3.0, left + w - 4.0, y + h - 3.0);
        draw_vector_close_x(
            dc,
            (cls_r.left + cls_r.right) * 0.5,
            (cls_r.top + cls_r.bottom) * 0.5,
            rgba(148, 163, 184, 0.88 * alpha),
        );
        push_hit(app, cx, 1.0, cls_r.left, hit_top, 22.0, h, UiAction::DismissUpdatePill);
    }
    dc.SetTransform(&base_tx);

    app.update_pill_bounds_dip = Some((
        left - 4.0,
        y - 4.0,
        w + 8.0,
        h + 8.0,
    ));
}

fn format_rel_age(now_ms: u64, then_ms: u64) -> String {
    let secs = now_ms.saturating_sub(then_ms) / 1000;
    if secs < 15 {
        "Just now".into()
    } else if secs < 60 {
        format!("{secs}s ago")
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else {
        format!("{}h ago", secs / 3600)
    }
}

struct InboxGroup<'a> {
    lead: &'a crate::app::StoredNotification,
    items: Vec<&'a crate::app::StoredNotification>,
}

fn notif_accent_rgb_u8(app_name: &str, is_call: bool) -> (u8, u8, u8) {
    if is_call {
        return (52, 211, 153);
    }
    let l = app_name.to_ascii_lowercase();
    if l.contains("whatsapp") || l.contains("line") {
        (37, 211, 102)
    } else if l.contains("telegram") || l.contains("signal") || l.contains("messages") {
        (56, 189, 248)
    } else if l.contains("discord") || l.contains("slack") || l.contains("teams") {
        (129, 140, 248)
    } else if l.contains("instagram") || l.contains("mail") || l.contains("gmail") || l.contains("outlook") {
        (244, 63, 94)
    } else if l.contains("spotify") {
        (29, 185, 84)
    } else {
        (148, 163, 184)
    }
}

/// Groups consecutive notifications belonging to the same conversation (`(app_name, title)`, or
/// `group_key` fallback only when titles are empty) so distinct senders never merge.
fn group_inbox_notifications<'a>(
    items: &'a std::collections::VecDeque<crate::app::StoredNotification>,
) -> Vec<InboxGroup<'a>> {
    let mut groups: Vec<InboxGroup<'a>> = Vec::new();
    for it in items.iter() {
        if let Some(last) = groups.last_mut() {
            let same_group = if !last.lead.title.is_empty() || !it.title.is_empty() {
                last.lead.app_name.eq_ignore_ascii_case(&it.app_name)
                    && last.lead.title.eq_ignore_ascii_case(&it.title)
            } else if !last.lead.group_key.is_empty() && !it.group_key.is_empty() {
                last.lead.app_name.eq_ignore_ascii_case(&it.app_name)
                    && last.lead.group_key == it.group_key
            } else {
                last.lead.app_name.eq_ignore_ascii_case(&it.app_name)
                    && last.lead.title == it.title
            };
            if same_group && last.items.len() < 4 {
                last.items.push(it);
                continue;
            }
        }
        groups.push(InboxGroup {
            lead: it,
            items: vec![it],
        });
    }
    groups
}

/// Spring-animated pure OLED Notification Inbox Drawer with crisp app avatars, larger
/// high-contrast typography, proper per-line Arabic RTL & English LTR layout, zero
/// timestamp squishing, and a polished inline Quick Reply bar.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_notif_inbox_drawer(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    left: f32,
    pw: f32,
    ph: f32,
    fade: f32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
) {
    app.notif_inbox_has_animated_media = false;
    let t = app.notif_inbox_t.value.clamp(0.0, 1.0);
    if t <= 0.015 {
        app.notif_inbox_bounds_dip = None;
        return;
    }
    let inbox_interactive = t > 0.55 && app.lightbox_target.is_none();
    let hdr_interactive = t > 0.25 && app.lightbox_target.is_none();
    let a = t * fade;
    let slide_y = lerp(12.0, 0.0, t);
    let dr = rect(left + 4.0, 36.0, left + pw - 4.0, (ph - 4.0).max(160.0));
    let base_tx = notch_base_tx(app, cx, sc);
    let drawer_tx = Matrix3x2::translation(0.0, slide_y) * base_tx;
    dc.SetTransform(&drawer_tx);
    if app.notif_inbox_open && app.lightbox_target.is_none() {
        app.notif_inbox_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            left,
            0.0,
            left + pw,
            ph.max(160.0),
        ));
    } else {
        app.notif_inbox_bounds_dip = None;
    }

    // Exclusive 100% opaque #000000 OLED drawer backdrop — completely isolates background tabs
    fill_rounded(dc, dr, 18.0, rgba(0, 0, 0, a));
    if let Some(spec) = solid_brush(dc, rgba(255, 255, 255, 0.07 * a)) {
        dc.DrawLine(Vector2::new(dr.left + 20.0, dr.top + 0.5), Vector2::new(dr.right - 20.0, dr.top + 0.5), &*spec, 1.0, None);
    }

    let items = app.notif_inbox.clone();
    let unread_cnt = items.iter().filter(|n| !n.is_read).count();
    draw_text_aligned(
        dc,
        &gpu.styles.title,
        "Notifications",
        rect(dr.left + 14.0, dr.top + 8.0, dr.left + 150.0, dr.top + 34.0),
        rgba(248, 250, 252, 0.98 * a),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    if unread_cnt > 0 {
        let ur = rect(dr.left + 142.0, dr.top + 12.0, dr.left + 168.0, dr.top + 30.0);
        fill_rounded(dc, ur, 9.0, rgba(26, 26, 29, a));
        draw_text_aligned(dc, &gpu.styles.caption, &unread_cnt.to_string(), ur, rgba(248, 250, 252, 0.96 * a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    }

    let cls_r = rect(dr.right - 34.0, dr.top + 10.0, dr.right - 10.0, dr.top + 32.0);
    let clr_r = rect(cls_r.left - 56.0, dr.top + 10.0, cls_r.left - 6.0, dr.top + 32.0);
    let read_r = rect(clr_r.left - 68.0, dr.top + 10.0, clr_r.left - 6.0, dr.top + 32.0);
    fill_rounded(dc, read_r, 10.0, rgba(18, 18, 20, a));
    fill_rounded(dc, clr_r, 10.0, rgba(18, 18, 20, a));
    fill_rounded(dc, cls_r, 11.0, rgba(26, 26, 29, a));
    draw_text_aligned(dc, &gpu.styles.caption, "Read All", read_r, rgba(203, 213, 225, 0.94 * a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    draw_text_aligned(dc, &gpu.styles.caption, "Clear", clr_r, rgba(248, 113, 113, 0.94 * a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    draw_text_aligned(dc, &gpu.styles.small, "×", cls_r, rgba(248, 250, 252, 0.96 * a), DWRITE_TEXT_ALIGNMENT_CENTER, true);

    if hdr_interactive {
        push_hit(app, cx, sc, dr.left, dr.top, dr.right - dr.left, dr.bottom - dr.top, UiAction::NoOp);
        push_hit(app, cx, sc, read_r.left, read_r.top, read_r.right - read_r.left, 22.0, UiAction::NotifInboxMarkAllRead);
        push_hit(app, cx, sc, clr_r.left, clr_r.top, clr_r.right - clr_r.left, 22.0, UiAction::NotifInboxClearAll);
        push_hit(app, cx, sc, cls_r.left, cls_r.top, 24.0, 22.0, UiAction::ToggleNotifInbox);
    }

    let vp = rect(dr.left + 8.0, dr.top + 40.0, dr.right - 10.0, dr.bottom - 8.0);
    let vp_h = (vp.bottom - vp.top).max(40.0);
    if items.is_empty() {
        app.notif_inbox_max_scroll = 0.0;
        draw_empty_state(
            gpu,
            dc,
            vp,
            EmptyStateKind::NotifInbox,
            "All Caught Up",
            "Phone & Windows alerts appear here in real time.",
            (acc_r, acc_g, acc_b),
            a,
        );
        dc.SetTransform(&base_tx);
        return;
    }

    let now_ms = get_tick_ms();
    let groups = group_inbox_notifications(&items);
    let row_heights: Vec<(f32, f32)> = groups
        .iter()
        .map(|grp| {
            let body_h = if !grp.lead.messages.is_empty() {
                (grp.lead.messages.len().min(3) as f32) * 20.0
            } else if grp.items.len() > 1 {
                40.0
            } else if grp.lead.body.chars().count() > 48 {
                38.0
            } else {
                22.0
            };
            let has_voice = grp.lead.is_voice_note
                || grp.lead.voice_note_secs.is_some()
                || grp.lead.audio_path.is_some();
            let voice_extra = if has_voice { 30.0 } else { 0.0 };
            let error_extra = if let Some(ref ferr) = grp.lead.full_error {
                let err_w = (vp.right - vp.left - 84.0).max(160.0);
                let mh = measure_wrapped_height(gpu, &gpu.styles.caption, ferr, err_w).clamp(24.0, 120.0);
                mh + 40.0
            } else {
                0.0
            };
            let reply_extra = if grp.items.iter().any(|n| app.inbox_reply_id == Some(n.id)) {
                40.0
            } else {
                0.0
            };
            let content_slot_h = if grp.lead.image_path.is_some() {
                body_h.max(48.0)
            } else {
                body_h
            };
            let h: f32 = (38.0 + content_slot_h + voice_extra + error_extra + reply_extra + 10.0).max(66.0);
            let collapse = app
                .notif_dismiss_anims
                .get(&grp.lead.id)
                .map(|da| da.collapse_t.value.clamp(0.0, 1.0))
                .unwrap_or(1.0);
            (h, collapse)
        })
        .collect();
    let card_gap = 8.0_f32;
    let total_h: f32 = row_heights.iter().map(|(h, c)| (*h + card_gap) * *c).sum::<f32>() + 6.0;
    app.notif_inbox_max_scroll = (total_h - vp_h).max(0.0);
    app.notif_inbox_scroll = app.notif_inbox_scroll.clamp(0.0, app.notif_inbox_max_scroll);

    dc.PushAxisAlignedClip(&vp, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    let mut cy = vp.top + 2.0 - app.notif_inbox_scroll;
    for (idx, grp) in groups.iter().enumerate() {
        let it = grp.lead;
        let (rh, collapse) = row_heights[idx];
        let eff_h = rh * collapse;
        let dismiss_slide = app
            .notif_dismiss_anims
            .get(&it.id)
            .map(|da| da.slide_t.value.clamp(0.0, 1.0))
            .unwrap_or(0.0);
        let swipe_dx = app.swipe_card_offsets.get(&it.id).copied().unwrap_or(0.0);
        let swipe_fade = (1.0 - (swipe_dx.abs() / 160.0)).clamp(0.18, 1.0);
        let card_a = a * (1.0 - dismiss_slide).clamp(0.0, 1.0) * swipe_fade;
        let card_dx = dismiss_slide * 110.0 + swipe_dx;
        let dismissing = app.notif_dismiss_anims.contains_key(&it.id);

        if eff_h > 4.0 && card_a > 0.02 && cy + eff_h >= vp.top && cy <= vp.bottom {
            dc.SetTransform(&(Matrix3x2::translation(card_dx, 0.0) * drawer_tx));
            let rr = rect(vp.left + 2.0, cy, vp.right - 6.0, cy + rh);
            // Borderless #121214 OLED squircle card
            fill_rounded(dc, rr, 16.0, rgba(18, 18, 20, 0.98 * card_a));
            // 2px crisp app-specific vertical accent strip on card left edge
            let fallback_u8 = (
                (acc_r * 255.0).round().clamp(0.0, 255.0) as u8,
                (acc_g * 255.0).round().clamp(0.0, 255.0) as u8,
                (acc_b * 255.0).round().clamp(0.0, 255.0) as u8,
            );
            let (sr, sg, sb) = if it.is_call {
                (52, 211, 153)
            } else {
                resolve_notification_app_accent_rgb(&it.app_name, fallback_u8)
            };
            fill_rounded(
                dc,
                rect(rr.left + 2.0, rr.top + 10.0, rr.left + 4.0, rr.bottom - 10.0),
                1.0,
                rgba(sr, sg, sb, 0.92 * card_a),
            );
            if inbox_interactive && !dismissing {
                push_hit_swipe_card(
                    app,
                    cx,
                    sc,
                    rr.left,
                    rr.top,
                    rr.right - rr.left,
                    rh,
                    it.id,
                    false,
                    UiAction::NoOp,
                );
            }

            // Crisp 32x32 App Icon / Avatar badge
            let brand_rgb = notif_accent_rgb_u8(&it.app_name, it.is_call);
            let av_r = rect(rr.left + 12.0, rr.top + 12.0, rr.left + 44.0, rr.top + 44.0);
            draw_notif_app_avatar(gpu, dc, &it.app_name, it.is_call, brand_rgb, av_r, card_a);

            // Top Row Right Controls (Dismiss ×, Sent ✓ flash, Reply button, Timestamp, Unread/Group Count)
            let d_r = rect(rr.right - 30.0, rr.top + 10.0, rr.right - 10.0, rr.top + 30.0);
            fill_rounded(dc, d_r, 10.0, rgba(26, 26, 29, 0.90 * card_a));
            draw_text_aligned(dc, &gpu.styles.small, "×", d_r, rgba(186, 194, 210, 0.92 * card_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if inbox_interactive && !dismissing {
                push_hit(app, cx, sc, d_r.left, d_r.top, 20.0, 20.0, UiAction::NotifInboxDismiss(it.id));
            }

            let mut meta_right = d_r.left - 8.0;
            if it.can_reply {
                let rep_r = rect(meta_right - 50.0, rr.top + 10.0, meta_right, rr.top + 30.0);
                fill_rounded(dc, rep_r, 10.0, rgba(26, 26, 29, card_a));
                draw_text_aligned(dc, &gpu.styles.caption, "Reply", rep_r, rgba(248, 250, 252, 0.96 * card_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if inbox_interactive && !dismissing {
                    push_hit(app, cx, sc, rep_r.left, rep_r.top, 50.0, 20.0, UiAction::NotifInboxOpenReply(it.id));
                }
                meta_right = rep_r.left - 6.0;
            }
            if app.reply_sent_until_ms.get(&it.id).is_some_and(|&u| now_ms < u) {
                let sent_r = rect(meta_right - 48.0, rr.top + 10.0, meta_right, rr.top + 30.0);
                fill_rounded(dc, sent_r, 10.0, rgba(16, 185, 129, 0.16 * card_a));
                draw_text_aligned(dc, &gpu.styles.caption, "Sent ✓", sent_r, rgba(110, 231, 183, 0.98 * card_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                meta_right = sent_r.left - 6.0;
            }

            let age = format_rel_age(now_ms, it.received_at_ms);
            let age_w = (age.chars().count() as f32 * 6.5 + 8.0).clamp(38.0, 66.0);
            let age_r = rect(meta_right - age_w, rr.top + 10.0, meta_right, rr.top + 30.0);
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &age,
                age_r,
                rgba(161, 161, 175, 0.88 * card_a),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
            meta_right = age_r.left - 8.0;

            let badge_cnt = (it.unread_count as usize).max(grp.items.len());
            if badge_cnt > 1 {
                let cnt_r = rect(meta_right - 28.0, rr.top + 11.0, meta_right, rr.top + 29.0);
                fill_rounded(dc, cnt_r, 9.0, rgba(26, 26, 29, card_a));
                draw_text_aligned(dc, &gpu.styles.caption, &format!("×{badge_cnt}"), cnt_r, rgba(226, 232, 240, 0.94 * card_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                meta_right = cnt_r.left - 8.0;
            }

            // Sender / App Title — bounded strictly left of `meta_right - 6.0` with BiDi RTL/LTR support
            let hdr_txt = if it.title.is_empty() {
                it.app_name.clone()
            } else if it.app_name.is_empty()
                || it.title.to_ascii_lowercase().contains(&it.app_name.to_ascii_lowercase())
            {
                it.title.clone()
            } else {
                format!("{} · {}", it.title, it.app_name)
            };
            let content_left = av_r.right + 12.0;
            let hdr_r = rect(content_left, rr.top + 10.0, (meta_right - 6.0).max(content_left + 40.0), rr.top + 31.0);
            draw_text_content_bidi(
                dc,
                &gpu.styles.bold,
                &hdr_txt,
                hdr_r,
                rgba(248, 250, 252, 0.98 * card_a),
                true,
            );

            // Rich media attachment preview (Animated GIF/WebP, Video card, or Image thumbnail)
            let mut body_right = rr.right - 14.0;
            if let Some(ref img_p) = it.image_path {
                let th_r = rect(rr.right - 58.0, rr.top + 36.0, rr.right - 14.0, rr.top + 80.0);
                body_right = th_r.left - 10.0;
                let kind = classify_preview_path(img_p);
                if kind == PreviewKind::Video {
                    fill_rounded(dc, th_r, 10.0, rgba(26, 26, 29, card_a));
                    let p_cx = (th_r.left + th_r.right) * 0.5;
                    let p_cy = (th_r.top + th_r.bottom) * 0.5 - 4.0;
                    draw_vector_play(dc, p_cx, p_cy, rgba(248, 250, 252, 0.95 * card_a));
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        "Video",
                        rect(th_r.left, th_r.bottom - 14.0, th_r.right, th_r.bottom - 2.0),
                        rgba(161, 161, 175, 0.92 * card_a),
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        true,
                    );
                } else if let Some((anim_bmp, is_multi)) = gpu.get_or_load_animated_frame(img_p, now_ms) {
                    draw_rounded_bitmap(dc, &anim_bmp, th_r, 10.0, card_a);
                    if is_multi {
                        app.notif_inbox_has_animated_media = true;
                        app.dirty = true;
                    }
                } else if let Some(bmp) = gpu.get_or_load_lightbox_file_image(img_p) {
                    draw_rounded_bitmap(dc, &bmp, th_r, 10.0, card_a);
                } else {
                    fill_rounded(dc, th_r, 10.0, rgba(26, 26, 29, card_a));
                }
                let (tdl, tdt, tdr, tdb) =
                    scale_bounds_dip(app.notch_top_y_dip, cx, sc, th_r.left, th_r.top + slide_y, th_r.right, th_r.bottom + slide_y);
                app.shelf_card_bounds_dip
                    .push((0x2000_0000_0000_0000u64 | it.id, tdl, tdt, tdr, tdb));
                if inbox_interactive && !dismissing {
                    push_hit(app, cx, sc, th_r.left, th_r.top, 44.0, 44.0, UiAction::NotifInboxPreviewImage(it.id));
                }
            }

            // Message thread / body (High-contrast `styles.small`, proper Arabic RTL & English LTR)
            let body_top = rr.top + 35.0;
            let msg_h = if !it.messages.is_empty() {
                let start = it.messages.len().saturating_sub(3);
                let tail = &it.messages[start..];
                for (mi, msg) in tail.iter().enumerate() {
                    let y0 = body_top + mi as f32 * 20.0;
                    let line_txt = if !msg.sender.is_empty()
                        && (msg.is_self || tail.len() > 1 || msg.sender != it.title)
                    {
                        format!("{}: {}", msg.sender, msg.text)
                    } else {
                        msg.text.clone()
                    };
                    let col = if msg.is_self {
                        rgba(125, 211, 252, 0.96 * card_a)
                    } else if mi + 1 == tail.len() {
                        rgba(244, 244, 248, 0.94 * card_a)
                    } else {
                        rgba(186, 194, 210, 0.84 * card_a)
                    };
                    draw_text_content_bidi(
                        dc,
                        &gpu.styles.small,
                        &line_txt,
                        rect(content_left, y0, body_right, y0 + 20.0),
                        col,
                        true,
                    );
                }
                tail.len() as f32 * 20.0
            } else if grp.items.len() > 1 {
                let line1 = grp.items[0].body.as_str();
                let line2 = grp.items[1].body.as_str();
                draw_text_content_bidi(dc, &gpu.styles.small, line1, rect(content_left, body_top, body_right, body_top + 20.0), rgba(244, 244, 248, 0.94 * card_a), true);
                draw_text_content_bidi(dc, &gpu.styles.small, line2, rect(content_left, body_top + 20.0, body_right, body_top + 40.0), rgba(186, 194, 210, 0.84 * card_a), true);
                40.0
            } else {
                let is_long = it.body.chars().count() > 48;
                let h_b = if is_long { 38.0 } else { 22.0 };
                draw_text_content_bidi(
                    dc,
                    &gpu.styles.small,
                    &it.body,
                    rect(content_left, body_top, body_right, body_top + h_b),
                    rgba(228, 228, 236, 0.92 * card_a),
                    !is_long,
                );
                h_b
            };

            // Full wrapped error log + Retry / Copy Error buttons for Activity/Error cards
            if let Some(ref ferr) = it.full_error {
                let err_box_w = (body_right - content_left).max(160.0);
                let err_txt_h = measure_wrapped_height(gpu, &gpu.styles.caption, ferr, err_box_w - 14.0).clamp(24.0, 120.0);
                let ey = body_top + msg_h + 4.0;
                let err_r = rect(content_left, ey, body_right, ey + err_txt_h + 10.0);
                fill_rounded(dc, err_r, 9.0, rgba(26, 26, 29, 0.96 * card_a));
                stroke_rounded(dc, err_r, 9.0, rgba(248, 113, 113, 0.34 * card_a), 0.75);
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    ferr,
                    rect(err_r.left + 7.0, err_r.top + 5.0, err_r.right - 7.0, err_r.bottom - 5.0),
                    rgba(254, 202, 202, 0.94 * card_a),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    false,
                );
                let act_y = err_r.bottom + 6.0;
                let mut bx = content_left;
                if it.retry_paths.is_some() {
                    let ret_r = rect(bx, act_y, bx + 66.0, act_y + 22.0);
                    fill_rounded(dc, ret_r, 8.0, rgba(248, 250, 252, 0.94 * card_a));
                    draw_text_aligned(dc, &gpu.styles.caption, "↻ Retry", ret_r, rgba(10, 10, 12, card_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    if inbox_interactive && !dismissing {
                        push_hit(app, cx, sc, ret_r.left, ret_r.top, 66.0, 22.0, UiAction::RetryErrorNotif(it.id));
                    }
                    bx += 72.0;
                }
                let cp_r = rect(bx, act_y, bx + 80.0, act_y + 22.0);
                fill_rounded(dc, cp_r, 8.0, rgba(26, 26, 29, 0.96 * card_a));
                stroke_rounded(dc, cp_r, 8.0, rgba(255, 255, 255, 0.14 * card_a), 0.6);
                draw_text_aligned(dc, &gpu.styles.caption, "Copy Error", cp_r, rgba(226, 232, 240, 0.94 * card_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if inbox_interactive && !dismissing {
                    push_hit(app, cx, sc, cp_r.left, cp_r.top, 80.0, 22.0, UiAction::CopyErrorNotif(it.id));
                }
            }

            // Rich visual slot: interactive inline voice-note / audio attachment player + waveform scrubbing
            if it.is_voice_note || it.voice_note_secs.is_some() || it.audio_path.is_some() {
                let vy = body_top + msg_h + 4.0;
                let has_audio = it.audio_path.is_some();
                let is_this_audio = (app.active_voice_notif_id.is_none()
                    || app.active_voice_notif_id == Some(it.id))
                    && it
                        .audio_path
                        .as_ref()
                        .is_some_and(|ap| app.media_preview.path.as_ref() == Some(ap));
                let is_playing = is_this_audio && app.media_preview.playing;
                let play_frac = if is_this_audio && app.media_preview.duration_secs > 0.05 {
                    (app.media_preview.position_secs / app.media_preview.duration_secs).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let pill_w = if has_audio { 196.0 } else { 184.0 };
                let vr = rect(content_left, vy, (content_left + pill_w).min(body_right), vy + 24.0);
                fill_rounded(
                    dc,
                    vr,
                    12.0,
                    if is_playing {
                        rgba_f(acc_r, acc_g, acc_b, 0.22 * card_a)
                    } else {
                        rgba(26, 26, 29, card_a)
                    },
                );
                let icon_col = if is_playing {
                    rgba(110, 231, 183, 0.98 * card_a)
                } else if has_audio {
                    rgba(248, 250, 252, 0.96 * card_a)
                } else {
                    rgba(161, 161, 175, 0.86 * card_a)
                };
                if is_playing {
                    draw_vector_pause(dc, vr.left + 13.0, vy + 12.0, icon_col);
                } else {
                    draw_vector_play(dc, vr.left + 13.0, vy + 12.0, icon_col);
                }
                let bars = [5.0f32, 10.0, 7.0, 12.0, 8.0, 11.0, 6.0, 13.0, 9.0, 7.0, 11.0, 6.0];
                let wave_left = vr.left + 26.0;
                let wave_right = (vr.right - 38.0).max(wave_left + 48.0);
                let step = (wave_right - wave_left) / (bars.len() as f32);
                for (bi, bh) in bars.iter().enumerate() {
                    let bx = wave_left + bi as f32 * step;
                    let bar_frac = (bi as f32 + 0.5) / (bars.len() as f32);
                    let lit = is_this_audio && bar_frac <= (play_frac as f32);
                    let bcol = if lit {
                        rgba(110, 231, 183, 0.96 * card_a)
                    } else if is_playing {
                        rgba(226, 232, 240, 0.52 * card_a)
                    } else {
                        rgba(226, 232, 240, 0.72 * card_a)
                    };
                    fill_rounded(
                        dc,
                        rect(bx, vy + 12.0 - bh * 0.5, bx + 2.6, vy + 12.0 + bh * 0.5),
                        1.3,
                        bcol,
                    );
                }
                let dur_lbl = match it.voice_note_secs {
                    Some(secs) => format!("{}:{:02}", secs / 60, secs % 60),
                    None if has_audio => "Audio".to_string(),
                    None => "Voice".to_string(),
                };
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    &dur_lbl,
                    rect(wave_right + 2.0, vy, vr.right - 7.0, vy + 24.0),
                    rgba(203, 213, 225, 0.92 * card_a),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
                if inbox_interactive && !dismissing {
                    push_hit(
                        app,
                        cx,
                        sc,
                        vr.left,
                        vr.top,
                        25.0,
                        24.0,
                        UiAction::NotifInboxToggleVoice(it.id),
                    );
                    push_hit_voice_scrub(
                        app,
                        cx,
                        sc,
                        wave_left,
                        vr.top,
                        (wave_right - wave_left).max(32.0),
                        24.0,
                        it.id,
                    );
                }
            }

            if app.inbox_reply_id == Some(it.id) {
                let ry = rr.bottom - 38.0;
                let send_r = rect(rr.right - 76.0, ry, rr.right - 12.0, ry + 28.0);
                let box_r = rect(rr.left + 12.0, ry, send_r.left - 8.0, ry + 28.0);
                fill_rounded(dc, box_r, 11.0, rgba(26, 26, 29, card_a));
                let caret = if (now_ms / 480) % 2 == 0 && app.focused_field == FocusedField::NotificationReply { "|" } else { "" };
                let txt = if app.inbox_reply_text.is_empty() {
                    format!("Type quick reply & press Enter...{caret}")
                } else {
                    format!("{}{}", app.inbox_reply_text, caret)
                };
                draw_text_content_bidi(
                    dc,
                    &gpu.styles.small,
                    &txt,
                    rect(box_r.left + 10.0, box_r.top, box_r.right - 10.0, box_r.bottom),
                    if app.inbox_reply_text.is_empty() { rgba(161, 161, 175, 0.72 * card_a) } else { rgba(248, 250, 252, 0.98 * card_a) },
                    true,
                );
                if t > 0.55 && !dismissing {
                    push_hit(app, cx, sc, box_r.left, box_r.top, (box_r.right - box_r.left).max(40.0), 28.0, UiAction::NotifInboxFocusReply(it.id));
                }
                let has_txt = !app.inbox_reply_text.trim().is_empty();
                fill_rounded(
                    dc,
                    send_r,
                    11.0,
                    if has_txt { rgba(248, 250, 252, 0.96 * card_a) } else { rgba(26, 26, 29, card_a) },
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.bold,
                    "Send",
                    send_r,
                    if has_txt { rgba(10, 10, 12, card_a) } else { rgba(226, 232, 240, 0.80 * card_a) },
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                if inbox_interactive && !dismissing {
                    push_hit(app, cx, sc, send_r.left, send_r.top, 64.0, 28.0, UiAction::NotifInboxSendReply(it.id));
                }
            }
            dc.SetTransform(&drawer_tx);
        }
        cy += (rh + card_gap) * collapse;
    }
    if app.notif_inbox_max_scroll > 1.0 {
        draw_vertical_edge_fades(
            dc,
            vp.left,
            vp.top,
            vp.right - vp.left,
            vp_h,
            12.0,
            (0, 0, 0),
            a,
            app.notif_inbox_scroll > 2.0,
            app.notif_inbox_scroll < app.notif_inbox_max_scroll - 2.0,
        );
        draw_oled_scrollbar(
            dc,
            app,
            cx,
            sc,
            OledScrollId::NotifInbox,
            vp.right,
            vp.top + 4.0,
            vp.bottom - 4.0,
            app.notif_inbox_scroll,
            app.notif_inbox_max_scroll,
            vp_h,
            a,
            Some((acc_r, acc_g, acc_b)),
        );
    }
    dc.PopAxisAlignedClip();

    dc.SetTransform(&base_tx);
}

/// Clean 3-step first-run OLED onboarding flow inside the expanded Notch:
/// 1) Shape & Look (5 Notch silhouettes + 3 OLED Themes),
/// 2) Target Monitor selector from live detected monitors,
/// 3) Favorite Dock Tabs customization (`PageId::ALL`).
pub(super) unsafe fn draw_onboarding_wizard(
    dc: &ID2D1DeviceContext,
    gpu: &GpuRenderer,
    app: &mut AppState,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cx: f32,
    sc: f32,
    alpha: f32,
    accent: D2D1_COLOR_F,
) {
    let pad = 20.0;
    let inner_x = x + pad;
    let inner_w = w - pad * 2.0;

    // Header + 3 Step Dots + Skip Button
    let titles = [
        "1 · Shape & Look",
        "2 · Choose Monitor",
        "3 · Favorite Dock Tabs",
    ];
    let step = app.onboarding_step.min(2) as usize;
    draw_text_aligned(
        dc,
        &gpu.styles.title,
        titles[step],
        rect(inner_x, y + 10.0, inner_x + inner_w - 86.0, y + 36.0),
        rgba(255, 255, 255, 0.96 * alpha),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    for i in 0..3 {
        let dot_x = cx - 18.0 + i as f32 * 14.0;
        let active = i == step;
        let dot_r = rect(dot_x - if active { 7.0 } else { 3.0 }, y + 40.0, dot_x + if active { 7.0 } else { 3.0 }, y + 45.0);
        fill_rounded(
            dc,
            dot_r,
            2.5,
            if active {
                D2D1_COLOR_F { a: alpha, ..accent }
            } else {
                rgba(63, 63, 70, 0.85 * alpha)
            },
        );
    }

    let skip_r = rect(inner_x + inner_w - 72.0, y + 12.0, inner_x + inner_w, y + 34.0);
    let (sk_h, sk_p) = app.control_anim(action_control_id(&UiAction::OnboardingSkip));
    let base_tx = notch_base_tx(app, cx, sc);
    dc.SetTransform(&(scale_around_point((skip_r.left + skip_r.right) * 0.5, (skip_r.top + skip_r.bottom) * 0.5, button_tactile_scale(sk_h, sk_p)) * base_tx));
    fill_rounded(dc, skip_r, 11.0, rgba(24, 24, 28, (0.90 + 0.10 * sk_h) * alpha));
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        "Skip",
        skip_r,
        rgba(186, 192, 206, 0.94 * alpha),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    dc.SetTransform(&base_tx);
    push_hit(app, cx, sc, skip_r.left, skip_r.top, 72.0, 22.0, UiAction::OnboardingSkip);

    let step_t = app.onboarding_step_t.value.clamp(0.0, 1.0);
    let step_a = alpha * step_t;
    let step_dx = lerp(18.0 * app.onboarding_step_dir, 0.0, step_t);
    let step_tx = Matrix3x2::translation(step_dx, 0.0) * base_tx;
    dc.SetTransform(&step_tx);

    let body_y = y + 52.0;
    let body_h = (h - 104.0).max(112.0);
    let alpha = step_a;

    match step {
        0 => {
            // Top section: active closed Notch silhouettes (Classic, Floating, Dual Pill)
            let shape_h = (body_h * 0.56).clamp(58.0, 92.0);
            let s_gap = 10.0_f32;
            let shapes = NotchShapeMode::UI_OPTIONS;
            let s_w = (inner_w - s_gap * (shapes.len() as f32 - 1.0)) / shapes.len() as f32;
            for (idx, &st) in shapes.iter().enumerate() {
                let sx = inner_x + idx as f32 * (s_w + s_gap);
                let sr = rect(sx, body_y, sx + s_w, body_y + shape_h);
                let sel = app.config.shape_mode == st;
                let (sh, sp) = app.control_anim(action_control_id(&UiAction::OnboardingSelectStyle(st)));
                dc.SetTransform(&(scale_around_point(sx + s_w * 0.5, body_y + shape_h * 0.5, button_tactile_scale(sh, sp)) * step_tx));
                fill_rounded(
                    dc,
                    sr,
                    12.0,
                    if sel {
                        rgba(26, 28, 36, alpha)
                    } else {
                        rgba(18, 18, 21, (0.92 + 0.08 * sh) * alpha)
                    },
                );
                if sel {
                    stroke_rounded(dc, sr, 12.0, D2D1_COLOR_F { a: 0.92 * alpha, ..accent }, 1.4);
                }
                let p_cx = sx + s_w * 0.5;
                let p_top = body_y + 12.0;
                match st {
                    NotchShapeMode::MacBookNotch => {
                        fill_rounded(dc, rect(p_cx - 24.0, p_top - 4.0, p_cx + 24.0, p_top + 10.0), 6.0, rgba(0, 0, 0, alpha));
                    }
                    NotchShapeMode::DynamicIsland => {
                        fill_rounded(dc, rect(p_cx - 22.0, p_top + 2.0, p_cx + 22.0, p_top + 15.0), 6.5, rgba(0, 0, 0, alpha));
                        stroke_rounded(dc, rect(p_cx - 22.0, p_top + 2.0, p_cx + 22.0, p_top + 15.0), 6.5, rgba(255, 255, 255, 0.16 * alpha), 0.7);
                    }
                    NotchShapeMode::MinimalSlimCapsule => {
                        fill_rounded(dc, rect(p_cx - 22.0, p_top + 4.0, p_cx + 22.0, p_top + 13.0), 4.5, rgba(0, 0, 0, alpha));
                        stroke_rounded(dc, rect(p_cx - 22.0, p_top + 4.0, p_cx + 22.0, p_top + 13.0), 4.5, rgba(255, 255, 255, 0.16 * alpha), 0.7);
                    }
                    NotchShapeMode::PermanentSplitDualPill => {
                        fill_rounded(dc, rect(p_cx - 24.0, p_top + 2.0, p_cx + 6.0, p_top + 14.0), 6.0, rgba(0, 0, 0, alpha));
                        fill_rounded(dc, rect(p_cx + 10.0, p_top + 2.0, p_cx + 24.0, p_top + 14.0), 6.0, rgba(0, 0, 0, alpha));
                    }
                    NotchShapeMode::FlushTopBar => {
                        fill_rounded(dc, rect(p_cx - 28.0, p_top - 4.0, p_cx + 28.0, p_top + 7.0), 4.0, rgba(0, 0, 0, alpha));
                    }
                }
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    st.short_label(),
                    rect(sx + 4.0, body_y + shape_h - 24.0, sx + s_w - 4.0, body_y + shape_h - 4.0),
                    rgba(244, 246, 252, if sel { 0.98 } else { 0.84 } * alpha),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                dc.SetTransform(&step_tx);
                push_hit(app, cx, sc, sr.left, sr.top, s_w, shape_h, UiAction::OnboardingSelectStyle(st));
            }

            // Bottom section: 3 OLED Themes
            let theme_y = body_y + shape_h + 10.0;
            let theme_h = (body_y + body_h - theme_y).clamp(38.0, 56.0);
            let t_gap = 10.0_f32;
            let themes = ThemeKind::ALL;
            let t_w = (inner_w - t_gap * (themes.len() as f32 - 1.0)) / themes.len() as f32;
            for (ti, &th) in themes.iter().enumerate() {
                let tx0 = inner_x + ti as f32 * (t_w + t_gap);
                let tr = rect(tx0, theme_y, tx0 + t_w, theme_y + theme_h);
                let sel = app.config.theme == th;
                let (thh, thp) = app.control_anim(action_control_id(&UiAction::OnboardingSelectTheme(th)));
                dc.SetTransform(&(scale_around_point(tx0 + t_w * 0.5, theme_y + theme_h * 0.5, button_tactile_scale(thh, thp)) * step_tx));
                fill_rounded(
                    dc,
                    tr,
                    12.0,
                    if sel {
                        rgba(26, 28, 36, alpha)
                    } else {
                        rgba(18, 18, 21, (0.92 + 0.08 * thh) * alpha)
                    },
                );
                if sel {
                    stroke_rounded(dc, tr, 12.0, D2D1_COLOR_F { a: 0.92 * alpha, ..accent }, 1.3);
                }
                let rim_swatch = match th {
                    ThemeKind::ClassicSolidBlack => rgba(255, 255, 255, 0.25 * alpha),
                    ThemeKind::PureStealth => rgba(0, 0, 0, 0.0),
                    ThemeKind::MonochromeInk => rgba(244, 244, 248, 0.55 * alpha),
                };
                let sw_r = rect(tx0 + 12.0, theme_y + (theme_h - 14.0) * 0.5, tx0 + 26.0, theme_y + (theme_h + 14.0) * 0.5);
                fill_rounded(dc, sw_r, 5.0, rgba(0, 0, 0, alpha));
                stroke_rounded(dc, sw_r, 5.0, rim_swatch, 1.1);
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    th.label(),
                    rect(tx0 + 32.0, theme_y, tx0 + t_w - 8.0, theme_y + theme_h),
                    rgba(244, 246, 252, if sel { 0.98 } else { 0.86 } * alpha),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                dc.SetTransform(&step_tx);
                push_hit(app, cx, sc, tr.left, tr.top, t_w, theme_h, UiAction::OnboardingSelectTheme(th));
            }
        }
        1 => {
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "Pick which display hosts Nens (you can switch or enable Follow Active Monitor anytime in Settings).",
                rect(inner_x, body_y, inner_x + inner_w, body_y + 22.0),
                rgba(165, 174, 192, 0.92 * alpha),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let mon_count = app.monitors.len().max(1);
            let row_y = body_y + 28.0;
            let row_h = (body_h - 32.0).clamp(56.0, 96.0);
            let m_gap = 10.0_f32;
            let cols = mon_count.min(3);
            let m_w = (inner_w - m_gap * (cols as f32 - 1.0)) / cols as f32;
            for idx in 0..cols {
                let mx = inner_x + idx as f32 * (m_w + m_gap);
                let mr = rect(mx, row_y, mx + m_w, row_y + row_h);
                let sel = app.config.monitor_index == idx || (app.config.monitor_index >= mon_count && idx == 0);
                let (mh, mp) = app.control_anim(action_control_id(&UiAction::OnboardingSelectMonitor(idx)));
                dc.SetTransform(&(scale_around_point(mx + m_w * 0.5, row_y + row_h * 0.5, button_tactile_scale(mh, mp)) * step_tx));
                fill_rounded(
                    dc,
                    mr,
                    14.0,
                    if sel { rgba(26, 28, 36, alpha) } else { rgba(18, 18, 21, (0.92 + 0.08 * mh) * alpha) },
                );
                if sel {
                    stroke_rounded(dc, mr, 14.0, D2D1_COLOR_F { a: 0.92 * alpha, ..accent }, 1.4);
                }
                let (title_s, res_s, is_pri) = if let Some(m) = app.monitors.get(idx) {
                    let mw = (m.rect.right - m.rect.left).max(1);
                    let mh_px = (m.rect.bottom - m.rect.top).max(1);
                    (
                        format!("Display {}", idx + 1),
                        format!("{mw} × {mh_px}"),
                        m.is_primary,
                    )
                } else {
                    ("Display 1".to_string(), "Primary Screen".to_string(), true)
                };
                draw_text_aligned(
                    dc,
                    &gpu.styles.bold,
                    &title_s,
                    rect(mx + 12.0, row_y + 10.0, mx + m_w - 12.0, row_y + 32.0),
                    rgba(248, 250, 252, 0.98 * alpha),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    &res_s,
                    rect(mx + 12.0, row_y + 32.0, mx + m_w - 12.0, row_y + 50.0),
                    rgba(165, 174, 192, 0.90 * alpha),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                if is_pri {
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        "Primary",
                        rect(mx + 12.0, row_y + row_h - 22.0, mx + m_w - 12.0, row_y + row_h - 6.0),
                        D2D1_COLOR_F { a: 0.95 * alpha, ..accent },
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        true,
                    );
                }
                dc.SetTransform(&step_tx);
                push_hit(app, cx, sc, mr.left, mr.top, m_w, row_h, UiAction::OnboardingSelectMonitor(idx));
            }
        }
        _ => {
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "Choose which tabs live in your Nens Dock (at least one tab stays active).",
                rect(inner_x, body_y, inner_x + inner_w, body_y + 20.0),
                rgba(165, 174, 192, 0.92 * alpha),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let cols = 3usize;
            let rows = 3usize;
            let g_gap = 8.0_f32;
            let grid_top = body_y + 24.0;
            let avail_h = (body_h - 26.0).max(78.0);
            let cell_w = (inner_w - g_gap * (cols as f32 - 1.0)) / cols as f32;
            let cell_h = ((avail_h - g_gap * (rows as f32 - 1.0)) / rows as f32).clamp(24.0, 36.0);
            for (ti, &pid) in PageId::ALL.iter().enumerate() {
                let r_i = ti / cols;
                let c_i = ti % cols;
                let tx0 = inner_x + c_i as f32 * (cell_w + g_gap);
                let ty0 = grid_top + r_i as f32 * (cell_h + g_gap);
                let tr = rect(tx0, ty0, tx0 + cell_w, ty0 + cell_h);
                let enabled = app.config.pages.iter().any(|p| p.id == pid && p.enabled);
                let (th, tp) = app.control_anim(action_control_id(&UiAction::OnboardingToggleTab(pid)));
                dc.SetTransform(&(scale_around_point(tx0 + cell_w * 0.5, ty0 + cell_h * 0.5, button_tactile_scale(th, tp)) * step_tx));
                fill_rounded(
                    dc,
                    tr,
                    10.0,
                    if enabled {
                        rgba(26, 28, 36, alpha)
                    } else {
                        rgba(18, 18, 21, 0.88 * alpha)
                    },
                );
                if enabled {
                    stroke_rounded(dc, tr, 10.0, D2D1_COLOR_F { a: 0.85 * alpha, ..accent }, 1.15);
                }
                let lbl = if enabled {
                    format!("✓  {}", pid.label())
                } else {
                    pid.label().to_string()
                };
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    &lbl,
                    tr,
                    rgba(244, 246, 252, if enabled { 0.98 } else { 0.54 } * alpha),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                dc.SetTransform(&step_tx);
                push_hit(app, cx, sc, tr.left, tr.top, cell_w, cell_h, UiAction::OnboardingToggleTab(pid));
            }
        }
    }

    dc.SetTransform(&base_tx);

    // Footer Back / Next / Finish buttons
    let foot_y = y + h - 42.0;
    if step > 0 {
        let back_r = rect(inner_x, foot_y, inner_x + 92.0, foot_y + 30.0);
        let (bh, bp) = app.control_anim(action_control_id(&UiAction::OnboardingPrevStep));
        dc.SetTransform(&(scale_around_point((back_r.left + back_r.right) * 0.5, (back_r.top + back_r.bottom) * 0.5, button_tactile_scale(bh, bp)) * base_tx));
        fill_rounded(dc, back_r, 11.0, rgba(24, 24, 28, alpha));
        draw_text_aligned(dc, &gpu.styles.bold, "← Back", back_r, rgba(226, 232, 240, 0.94 * alpha), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        dc.SetTransform(&base_tx);
        push_hit(app, cx, sc, back_r.left, back_r.top, 92.0, 30.0, UiAction::OnboardingPrevStep);
    }

    let next_r = rect(inner_x + inner_w - 118.0, foot_y, inner_x + inner_w, foot_y + 30.0);
    let next_act = if step < 2 { UiAction::OnboardingNextStep } else { UiAction::OnboardingFinish };
    let (nh, np) = app.control_anim(action_control_id(&next_act));
    dc.SetTransform(&(scale_around_point((next_r.left + next_r.right) * 0.5, (next_r.top + next_r.bottom) * 0.5, button_tactile_scale(nh, np)) * base_tx));
    fill_rounded(dc, next_r, 11.0, D2D1_COLOR_F { a: 0.95 * alpha, ..accent });
    let next_lbl = if step < 2 { "Next →" } else { "Finish ✓" };
    draw_text_aligned(dc, &gpu.styles.bold, next_lbl, next_r, rgba(255, 255, 255, alpha), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    dc.SetTransform(&base_tx);
    push_hit(
        app,
        cx,
        sc,
        next_r.left,
        next_r.top,
        118.0,
        30.0,
        next_act,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_clipboard_qr_modal(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    left: f32,
    pw: f32,
    ph: f32,
    fade: f32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
) {
    let qt = app.clipboard_qr_t.value.clamp(0.0, 1.0);
    if qt <= 0.02 {
        return;
    }
    let alpha = (fade * qt).clamp(0.0, 1.0);
    let qr_payload = app.active_qr_payload();
    let modal_r = rect(left + 12.0, 34.0, left + pw - 12.0, ph - 14.0);
    let modal_w = (modal_r.right - modal_r.left).max(180.0);
    let modal_h = (modal_r.bottom - modal_r.top).max(120.0);
    let base_tx = notch_base_tx(app, cx, sc);
    let anim_tx = scale_around_point(
        (modal_r.left + modal_r.right) * 0.5,
        (modal_r.top + modal_r.bottom) * 0.5,
        lerp(0.88, 1.0, qt),
    ) * base_tx;
    dc.SetTransform(&anim_tx);

    fill_rounded(dc, modal_r, 18.0, rgba(12, 12, 14, 0.98 * alpha));

    // Close button top-right
    let close_r = rect(modal_r.right - 34.0, modal_r.top + 10.0, modal_r.right - 12.0, modal_r.top + 32.0);
    fill_rounded(dc, close_r, 11.0, rgba(26, 26, 29, alpha));
    draw_vector_close_x(dc, (close_r.left + close_r.right) * 0.5, (close_r.top + close_r.bottom) * 0.5, rgba(248, 250, 252, 0.94 * alpha));

    // Left: Crisp white-padded scannable QR code
    let qr_sz = (modal_h - 28.0).clamp(96.0, 186.0);
    let qr_x = modal_r.left + 18.0;
    let qr_y = modal_r.top + (modal_h - qr_sz) * 0.5;
    let qr_outer = rect(qr_x, qr_y, qr_x + qr_sz, qr_y + qr_sz);
    fill_rounded(dc, qr_outer, 12.0, rgba(255, 255, 255, 0.99 * alpha));

    if let Some(ref payload) = qr_payload {
        if let Some(matrix) = crate::widgets::pdf_merge::generate_qr_matrix(payload) {
            let n = matrix.len().max(1);
            let pad = 10.0_f32;
            let cell = ((qr_sz - pad * 2.0) / n as f32).max(1.2);
            let qr_draw = cell * n as f32;
            let ox = qr_x + (qr_sz - qr_draw) * 0.5;
            let oy = qr_y + (qr_sz - qr_draw) * 0.5;
            if let Ok(dark) = dc.CreateSolidColorBrush(&rgba(0, 0, 0, alpha), None) {
                for (ri, row) in matrix.iter().enumerate() {
                    for (ci, &bit) in row.iter().enumerate() {
                        if bit {
                            let mx = ox + ci as f32 * cell;
                            let my = oy + ri as f32 * cell;
                            dc.FillRectangle(&rect(mx, my, mx + cell + 0.2, my + cell + 0.2), &dark);
                        }
                    }
                }
            }
        } else {
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "QR too long",
                qr_outer,
                rgba(24, 24, 28, alpha),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        }
    } else {
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            if app.qr_wifi_mode { "Enter SSID" } else { "Type text/URL" },
            qr_outer,
            rgba(63, 63, 70, alpha),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    }

    // Right: Header + optional Generator fields + Copy Image / Close actions
    let tx = qr_x + qr_sz + 18.0;
    let tr = (modal_r.right - 16.0).max(tx + 120.0);
    draw_text_aligned(
        dc,
        &gpu.styles.title,
        if app.qr_generator_open { "QR Generator" } else { "Scan QR with Phone" },
        rect(tx, qr_y + 2.0, tr - 32.0, qr_y + 26.0),
        rgba(255, 255, 255, 0.96 * alpha),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    if app.qr_generator_open {
        let mode_r = rect(tx, qr_y + 29.0, (tx + 152.0).min(tr), qr_y + 51.0);
        fill_rounded(dc, mode_r, 10.5, rgba(26, 26, 30, alpha));
        let half_w = (mode_r.right - mode_r.left) * 0.5;
        let left_m = rect(mode_r.left + 2.0, mode_r.top + 2.0, mode_r.left + half_w - 1.0, mode_r.bottom - 2.0);
        let right_m = rect(mode_r.left + half_w + 1.0, mode_r.top + 2.0, mode_r.right - 2.0, mode_r.bottom - 2.0);
        fill_rounded(
            dc,
            if app.qr_wifi_mode { right_m } else { left_m },
            8.5,
            rgba_f(acc_r, acc_g, acc_b, 0.34 * alpha),
        );
        draw_text_aligned(dc, &gpu.styles.caption, "Text / Link", left_m, rgba(248, 250, 252, 0.96 * alpha), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        draw_text_aligned(dc, &gpu.styles.caption, "Wi-Fi", right_m, rgba(248, 250, 252, 0.96 * alpha), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if qt > 0.45 {
            push_hit(app, cx, sc, modal_r.left, modal_r.top, modal_w, modal_h, UiAction::NoOp);
            push_hit(app, cx, sc, mode_r.left, mode_r.top, mode_r.right - mode_r.left, 22.0, UiAction::ClipboardQrToggleWifiMode);
        }

        let caret_on = (app.phase_radians * 2.5).sin() > -0.1;
        if app.qr_wifi_mode {
            let ssid_r = rect(tx, qr_y + 57.0, tr, qr_y + 82.0);
            let pass_r = rect(tx, qr_y + 88.0, tr, qr_y + 113.0);
            let s_foc = app.focused_field == FocusedField::QrWifiSsid;
            let p_foc = app.focused_field == FocusedField::QrWifiPass;
            fill_rounded(dc, ssid_r, 9.0, rgba(24, 24, 28, alpha));
            fill_rounded(dc, pass_r, 9.0, rgba(24, 24, 28, alpha));
            if s_foc {
                stroke_rounded(dc, ssid_r, 9.0, rgba_f(acc_r, acc_g, acc_b, 0.72 * alpha), 1.1);
            }
            if p_foc {
                stroke_rounded(dc, pass_r, 9.0, rgba_f(acc_r, acc_g, acc_b, 0.72 * alpha), 1.1);
            }
            let s_disp = if app.qr_wifi_ssid.is_empty() && !s_foc {
                "Wi-Fi Network Name (SSID)".to_string()
            } else if s_foc && caret_on {
                format!("{}|", app.qr_wifi_ssid)
            } else {
                app.qr_wifi_ssid.clone()
            };
            let p_disp = if app.qr_wifi_pass.is_empty() && !p_foc {
                "Wi-Fi Password (optional)".to_string()
            } else if p_foc && caret_on {
                format!("{}|", app.qr_wifi_pass)
            } else {
                app.qr_wifi_pass.clone()
            };
            draw_text_aligned(dc, &gpu.styles.small, &s_disp, rect(ssid_r.left + 8.0, ssid_r.top, ssid_r.right - 8.0, ssid_r.bottom), rgba(244, 244, 248, if app.qr_wifi_ssid.is_empty() && !s_foc { 0.45 } else { 0.96 } * alpha), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &gpu.styles.small, &p_disp, rect(pass_r.left + 8.0, pass_r.top, pass_r.right - 8.0, pass_r.bottom), rgba(244, 244, 248, if app.qr_wifi_pass.is_empty() && !p_foc { 0.45 } else { 0.96 } * alpha), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            if qt > 0.45 {
                push_hit(app, cx, sc, ssid_r.left, ssid_r.top, ssid_r.right - ssid_r.left, 25.0, UiAction::ClipboardQrFocusField(FocusedField::QrWifiSsid));
                push_hit(app, cx, sc, pass_r.left, pass_r.top, pass_r.right - pass_r.left, 25.0, UiAction::ClipboardQrFocusField(FocusedField::QrWifiPass));
            }
        } else {
            let inp_r = rect(tx, qr_y + 58.0, tr, qr_y + 106.0);
            let foc = app.focused_field == FocusedField::QrCustomInput;
            fill_rounded(dc, inp_r, 10.0, rgba(24, 24, 28, alpha));
            if foc {
                stroke_rounded(dc, inp_r, 10.0, rgba_f(acc_r, acc_g, acc_b, 0.72 * alpha), 1.1);
            }
            let disp = if app.qr_custom_text.is_empty() && !foc {
                "Paste or type any URL / text...".to_string()
            } else if foc && caret_on {
                format!("{}|", app.qr_custom_text)
            } else {
                app.qr_custom_text.clone()
            };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &disp,
                rect(inp_r.left + 9.0, inp_r.top + 6.0, inp_r.right - 9.0, inp_r.bottom - 6.0),
                rgba(244, 244, 248, if app.qr_custom_text.is_empty() && !foc { 0.45 } else { 0.96 } * alpha),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
            );
            if qt > 0.45 {
                push_hit(app, cx, sc, inp_r.left, inp_r.top, inp_r.right - inp_r.left, 48.0, UiAction::ClipboardQrFocusField(FocusedField::QrCustomInput));
            }
        }
    } else {
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            qr_payload.as_deref().unwrap_or(""),
            rect(tx, qr_y + 32.0, tr, (qr_y + qr_sz - 34.0).max(qr_y + 64.0)),
            rgba_f(acc_r, acc_g, acc_b, 0.90 * alpha),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            false,
        );
        if qt > 0.45 {
            push_hit(app, cx, sc, modal_r.left, modal_r.top, modal_w, modal_h, UiAction::NoOp);
        }
    }

    let btn_top = qr_y + qr_sz - 28.0;
    let copy_r = rect(tx, btn_top, (tx + 104.0).min(tr - 84.0), qr_y + qr_sz);
    let done_r = rect(copy_r.right + 8.0, btn_top, (copy_r.right + 84.0).min(tr), qr_y + qr_sz);
    fill_rounded(dc, copy_r, 11.0, rgba_f(acc_r, acc_g, acc_b, 0.28 * alpha));
    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        "Copy Image",
        copy_r,
        rgba(248, 250, 252, 0.98 * alpha),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    fill_rounded(dc, done_r, 11.0, rgba(26, 26, 29, alpha));
    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        "Close",
        done_r,
        rgba(248, 250, 252, 0.96 * alpha),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    dc.SetTransform(&base_tx);
    if qt > 0.45 {
        push_hit(app, cx, sc, close_r.left, close_r.top, 22.0, 22.0, UiAction::ClipboardCloseQr);
        push_hit(app, cx, sc, copy_r.left, copy_r.top, copy_r.right - copy_r.left, 28.0, UiAction::ClipboardCopyQrImage);
        push_hit(app, cx, sc, done_r.left, done_r.top, done_r.right - done_r.left, 28.0, UiAction::ClipboardCloseQr);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_command_palette_overlay(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    left: f32,
    pw: f32,
    ph: f32,
    fade: f32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
) {
    let pt = app.cmd_palette_t.value.clamp(0.0, 1.0);
    let alpha = fade * pt;
    if alpha <= 0.02 {
        return;
    }

    let modal_r = rect(left + 12.0, 34.0, left + pw - 12.0, ph - 12.0);
    let modal_w = (modal_r.right - modal_r.left).max(240.0);
    let modal_h = (modal_r.bottom - modal_r.top).max(160.0);
    let base_tx = notch_base_tx(app, cx, sc);
    let anim_tx = scale_around_point(
        (modal_r.left + modal_r.right) * 0.5,
        modal_r.top + 36.0,
        lerp(0.95, 1.0, pt),
    ) * base_tx;
    dc.SetTransform(&anim_tx);

    fill_rounded(dc, modal_r, 18.0, rgba(13, 13, 16, 0.99 * alpha));
    stroke_rounded(dc, modal_r, 18.0, rgba(255, 255, 255, 0.08 * alpha), 1.0);

    // Search Input Row
    let bar_r = rect(modal_r.left + 12.0, modal_r.top + 10.0, modal_r.right - 12.0, modal_r.top + 44.0);
    fill_rounded(dc, bar_r, 12.0, rgba(22, 22, 26, alpha));
    stroke_rounded(dc, bar_r, 12.0, rgba_f(acc_r, acc_g, acc_b, 0.55 * alpha), 1.1);

    let caret_on = (app.phase_radians * 2.6).sin() > -0.1;
    let q_disp = if app.cmd_palette_query.is_empty() {
        if caret_on {
            "|  Type math (1450 * 0.15), action, setting, or app...".to_string()
        } else {
            "Type math (1450 * 0.15), action, setting, or app...".to_string()
        }
    } else if caret_on {
        format!("{}|", app.cmd_palette_query)
    } else {
        app.cmd_palette_query.clone()
    };
    draw_text_aligned(
        dc,
        &gpu.styles.body,
        &q_disp,
        rect(bar_r.left + 14.0, bar_r.top, bar_r.right - 64.0, bar_r.bottom),
        rgba(
            248,
            250,
            252,
            if app.cmd_palette_query.is_empty() { 0.48 } else { 0.98 } * alpha,
        ),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let esc_r = rect(bar_r.right - 52.0, bar_r.top + 6.0, bar_r.right - 8.0, bar_r.bottom - 6.0);
    fill_rounded(dc, esc_r, 7.0, rgba(34, 34, 40, alpha));
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        "ESC",
        esc_r,
        rgba(161, 161, 175, 0.92 * alpha),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    // Results List
    let list_top = bar_r.bottom + 8.0;
    let list_bot = modal_r.bottom - 10.0;
    let row_h = 34.0_f32;
    let row_gap = 4.0_f32;
    let max_rows = (((list_bot - list_top) / (row_h + row_gap)).floor() as usize).clamp(1, 7);

    if pt > 0.35 {
        push_hit(app, cx, sc, modal_r.left, modal_r.top, modal_w, modal_h, UiAction::NoOp);
        push_hit(app, cx, sc, esc_r.left, esc_r.top, 44.0, 22.0, UiAction::CommandPaletteClose);
    }

    if app.cmd_palette_results.is_empty() {
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            "No matching commands, settings, or apps.",
            rect(bar_r.left, list_top + 12.0, bar_r.right, list_top + 48.0),
            rgba(148, 163, 184, 0.78 * alpha),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    } else {
        let items = app.cmd_palette_results.clone();
        for (idx, item) in items.iter().take(max_rows).enumerate() {
            let ry = list_top + idx as f32 * (row_h + row_gap);
            let rr = rect(bar_r.left, ry, bar_r.right, ry + row_h);
            let is_sel = idx == app.cmd_palette_selected;
            let is_math = item.badge == "Math";
            let act = UiAction::CommandPaletteExecute(idx);
            let (hov, _) = app.control_anim(action_control_id(&act));
            fill_rounded(
                dc,
                rr,
                10.0,
                if is_sel {
                    rgba_f(acc_r, acc_g, acc_b, if is_math { 0.28 } else { 0.20 } * alpha)
                } else if hov > 0.04 {
                    rgba(26, 26, 30, 0.96 * hov * alpha)
                } else {
                    rgba(18, 18, 20, 0.92 * alpha)
                },
            );
            let badge_w = 56.0_f32;
            let badge_r = rect(rr.right - badge_w - 8.0, ry + 7.0, rr.right - 8.0, ry + row_h - 7.0);
            let badge_col = match item.badge {
                "Math" => rgba(52, 211, 153, 0.22 * alpha),
                "Action" => rgba(56, 189, 248, 0.20 * alpha),
                "Setting" => rgba(167, 139, 250, 0.20 * alpha),
                _ => rgba(255, 255, 255, 0.10 * alpha),
            };
            fill_rounded(dc, badge_r, 6.0, badge_col);
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                item.badge,
                badge_r,
                rgba(228, 228, 235, 0.94 * alpha),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &item.title,
                rect(rr.left + 12.0, ry + 2.0, badge_r.left - 8.0, ry + 19.0),
                if is_math {
                    rgba(167, 243, 208, 0.98 * alpha)
                } else {
                    rgba(248, 250, 252, 0.96 * alpha)
                },
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &item.subtitle,
                rect(rr.left + 12.0, ry + 17.0, badge_r.left - 8.0, ry + row_h - 2.0),
                rgba(148, 163, 184, 0.88 * alpha),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if pt > 0.35 {
                push_hit(app, cx, sc, rr.left, rr.top, rr.right - rr.left, row_h, act);
            }
        }
    }

    dc.SetTransform(&base_tx);
}
