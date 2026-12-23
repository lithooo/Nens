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
    ShelfCtxAction, ShelfFileFilter, ShelfMode, UiAction, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W,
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
// Page 1: Frameless Shelf & Clipboard History
// =================================================================================================

pub(super) unsafe fn draw_page_shelf(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    interactive: bool,
) {
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);
    let phone_open = app.phone_drop_server.is_some();
    let allow_hits = interactive && app.lightbox_target.is_none() && !phone_open;

    // Clean Apple Header: "Shelf" + iOS Liquid Segmented Control [Files | Clipboard] + quiet borderless Clear icon
    let hdr_m = tab_header_metrics(CarouselPage::Shelf);
    let act_top = y + hdr_m.action_top_offset_dip;
    let act_bot = act_top + hdr_m.action_h_dip;
    let rtl = crate::i18n::is_rtl(app.config.language);
    let title_r = mirror_rect_x(rect(x + 6.0, y + hdr_m.title_y_offset_dip, x + 94.0, y + hdr_m.height_dip), x + w * 0.5, rtl);
    draw_text_aligned(
        dc,
        &gpu.styles.title,
        "Shelf",
        title_r,
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let seg_w = 224.0;
    let notes_w = 54.0;
    let notes_r = rect(x + w - 88.0, act_top, x + w - 34.0, act_bot);
    let seg_x = (x + (w - seg_w) * 0.5).min(notes_r.left - 8.0 - seg_w).max(x + 66.0);
    draw_ios_segmented_control_3(
        gpu,
        dc,
        app,
        cx,
        sc,
        rect(seg_x, act_top, seg_x + seg_w, act_bot),
        app.seg_shelf_t.value,
        ("Files", UiAction::SetShelfMode(ShelfMode::Files)),
        ("Clipboard", UiAction::SetShelfMode(ShelfMode::Clipboard)),
        ("Phone", UiAction::SetShelfMode(ShelfMode::Phone)),
        fade,
        allow_hits,
    );

    let (nh, np) = app.control_anim(action_control_id(&UiAction::ShelfToggleNotes));
    let base_tx_hdr = notch_base_tx(app, cx, sc);
    dc.SetTransform(&(scale_around_point((notes_r.left + notes_r.right) * 0.5, (notes_r.top + notes_r.bottom) * 0.5, button_tactile_scale(nh, np)) * base_tx_hdr));
    fill_rounded(
        dc,
        notes_r,
        11.0,
        if app.shelf_notes_open {
            rgba_f(acc_r, acc_g, acc_b, lerp(0.24, 0.34, nh) * fade)
        } else {
            rgba(18, 18, 20, lerp(0.86, 1.0, nh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        "Notes",
        notes_r,
        rgba(248, 250, 252, if app.shelf_notes_open { 0.98 } else { lerp(0.70, 0.94, nh) } * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    dc.SetTransform(&base_tx_hdr);
    if allow_hits {
        push_hit(app, cx, sc, notes_r.left, notes_r.top, notes_w, hdr_m.action_h_dip, UiAction::ShelfToggleNotes);
    }

    let clr_id = action_control_id(&UiAction::PhoneGalleryRefresh);
    let (ch, cp) = app.control_anim(clr_id);
    let clr_cx = x + w - 18.0;
    let clr_cy = y + 13.0;
    if app.shelf_notes_open {
        let sync_id = action_control_id(&UiAction::NotesSyncNow);
        let (syh, syp) = app.control_anim(sync_id);
        if syh > 0.03 {
            paint_radial_glow(dc, clr_cx, clr_cy, 12.0, 12.0, rgba(56, 189, 248, 0.22 * syh * fade));
        }
        let ref_col = rgba(125, 211, 252, lerp(0.60, 0.98, syh) * fade);
        let base_tx_hdr = notch_base_tx(app, cx, sc);
        dc.SetTransform(&(scale_around_point(clr_cx, clr_cy, button_tactile_scale(syh, syp)) * base_tx_hdr));
        draw_vector_refresh(dc, clr_cx, clr_cy, ref_col);
        dc.SetTransform(&base_tx_hdr);
        if allow_hits {
            push_hit(app, cx, sc, clr_cx - 13.0, y, 26.0, 26.0, UiAction::NotesSyncNow);
        }
    } else if app.shelf_mode == ShelfMode::Phone {
        if ch > 0.03 {
            paint_radial_glow(dc, clr_cx, clr_cy, 12.0, 12.0, rgba(56, 189, 248, 0.24 * ch * fade));
        }
        let ref_col = rgba(125, 211, 252, lerp(0.60, 0.98, ch) * fade);
        let base_tx_hdr = notch_base_tx(app, cx, sc);
        dc.SetTransform(&(scale_around_point(clr_cx, clr_cy, button_tactile_scale(ch, cp)) * base_tx_hdr));
        if app.phone_gallery_loading {
            draw_mini_spinner(dc, clr_cx, clr_cy, 5.5, app.spinner_radians, ref_col);
        } else {
            draw_vector_refresh(dc, clr_cx, clr_cy, ref_col);
        }
        dc.SetTransform(&base_tx_hdr);
        if allow_hits {
            push_hit(app, cx, sc, clr_cx - 13.0, y, 26.0, 26.0, UiAction::PhoneGalleryRefresh);
        }
    } else if app.shelf_mode == ShelfMode::Files && !app.shelf.items.is_empty() {
        let clr_files_id = action_control_id(&UiAction::ShelfClear);
        let (cfh, cfp) = app.control_anim(clr_files_id);
        if cfh > 0.03 {
            paint_radial_glow(dc, clr_cx, clr_cy, 12.0, 12.0, rgba(248, 113, 113, 0.22 * cfh * fade));
        }
        let clr_col = if cfh > 0.1 {
            rgba(252, 165, 165, lerp(0.56, 0.96, cfh) * fade)
        } else {
            rgba(255, 255, 255, lerp(0.46, 0.88, cfh) * fade)
        };
        let base_tx_hdr = notch_base_tx(app, cx, sc);
        dc.SetTransform(&(scale_around_point(clr_cx, clr_cy, button_tactile_scale(cfh, cfp)) * base_tx_hdr));
        draw_vector_trash(dc, clr_cx, clr_cy, clr_col);
        dc.SetTransform(&base_tx_hdr);
        if allow_hits {
            push_hit(app, cx, sc, clr_cx - 13.0, y, 26.0, 26.0, UiAction::ShelfClear);
        }
    }

    // Sub-tab upward entrance (Files / Clipboard / Phone) with zero-dead-frame crossfade
    let sub_t = smooth_step(0.0, 1.0, app.expanded_sub_trans_t.value.clamp(0.0, 1.0));
    let sub_dy = (1.0 - sub_t) * 12.0;
    let fade = if sub_t < 0.99 { fade * lerp(0.18, 1.0, sub_t) } else { fade };
    let base_tx = notch_base_tx(app, cx, sc) * Matrix3x2::translation(0.0, sub_dy * sc);

    // Frameless Scroll Region matching AI / Prayer / Studio (wheel outside switches tabs, inside scrolls list ONLY)
    let raw_body_y = y + 32.0;
    dc.PushAxisAlignedClip(&rect(x - 2.0, raw_body_y - 2.0, x + w + 2.0, y + h), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    dc.SetTransform(&base_tx);
    let mut body_y = raw_body_y;
    let body_full_h = (y + h - 2.0 - raw_body_y).max(60.0);

    if app.shelf_notes_open {
        draw_shelf_notes_view(
            gpu,
            dc,
            app,
            cx,
            sc,
            x + 6.0,
            raw_body_y,
            w - 12.0,
            body_full_h,
            fade,
            allow_hits,
            acc_r,
            acc_g,
            acc_b,
        );
        dc.SetTransform(&notch_base_tx(app, cx, sc));
        dc.PopAxisAlignedClip();
        return;
    }

    // Spring-animated Split Drag-Drop Overlay when dragging files onto Shelf Files view:
    let drag_t = app.drag_overlay_t.value.clamp(0.0, 1.0);
    if app.shelf_mode == ShelfMode::Files && (app.drag_hover || drag_t > 0.02) {
        let gap = 12.0;
        let split_w = (w - 16.0 - gap) * 0.5;
        let left_r = rect(x + 8.0, raw_body_y + 4.0, x + 8.0 + split_w, raw_body_y + body_full_h - 4.0);
        let right_r = rect(left_r.right + gap, raw_body_y + 4.0, x + w - 8.0, raw_body_y + body_full_h - 4.0);
        if interactive && app.lightbox_target.is_none() && !phone_open && app.drag_hover {
            app.shelf_phone_drop_bounds_dip = Some(scale_bounds_dip(
                app.notch_top_y_dip,
                cx,
                sc,
                right_r.left,
                right_r.top,
                right_r.right,
                right_r.bottom,
            ));
        }
        let ov_fade = fade * drag_t;
        let ov_scale = lerp(0.92, 1.0, drag_t);
        let ov_cx = x + w * 0.5;
        let ov_cy = raw_body_y + body_full_h * 0.5;
        let ov_tx = scale_around_point(ov_cx, ov_cy, ov_scale) * base_tx;
        dc.SetTransform(&ov_tx);

        let lit_tray = !app.drag_over_phone_drop;
        let lit_phone = app.drag_over_phone_drop;
        let (lmx, lmy) = button_magnetic_offset(app, cx, sc, left_r.left, left_r.top, split_w, body_full_h - 8.0, if lit_tray && app.drag_hover { 0.85 } else { 0.0 });
        let (rmx, rmy) = button_magnetic_offset(app, cx, sc, right_r.left, right_r.top, split_w, body_full_h - 8.0, if lit_phone { 1.0 } else { 0.0 });
        let left_r_mag = rect(left_r.left + lmx, left_r.top + lmy, left_r.right + lmx, left_r.bottom + lmy);
        let right_r_mag = rect(right_r.left + rmx, right_r.top + rmy, right_r.right + rmx, right_r.bottom + rmy);

        fill_rounded(
            dc,
            left_r_mag,
            16.0,
            rgba(56, 189, 248, if lit_tray { 0.14 } else { 0.06 } * ov_fade),
        );
        let lcx = (left_r_mag.left + left_r_mag.right) * 0.5;
        let lcy = (left_r_mag.top + left_r_mag.bottom) * 0.5 - 12.0;
        dc.SetTransform(&(scale_around_point(lcx, lcy, 1.55) * ov_tx));
        draw_vector_folder(dc, lcx, lcy, rgba(186, 230, 253, if lit_tray { 0.98 } else { 0.72 } * ov_fade));
        dc.SetTransform(&ov_tx);
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            "Files Tray",
            rect(left_r_mag.left + 10.0, lcy + 18.0, left_r_mag.right - 10.0, lcy + 38.0),
            rgba(248, 250, 252, if lit_tray { 0.98 } else { 0.78 } * ov_fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Release to add",
            rect(left_r_mag.left + 10.0, lcy + 38.0, left_r_mag.right - 10.0, lcy + 56.0),
            rgba(148, 163, 184, 0.88 * ov_fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );

        let r_bg = if lit_phone {
            rgba(56, 189, 248, 0.28 * ov_fade)
        } else {
            rgba(56, 189, 248, 0.12 * ov_fade)
        };
        fill_rounded(dc, right_r_mag, 16.0, r_bg);
        let rcx = (right_r_mag.left + right_r_mag.right) * 0.5;
        let rcy = (right_r_mag.top + right_r_mag.bottom) * 0.5 - 12.0;
        dc.SetTransform(&(scale_around_point(rcx, rcy, 1.55) * ov_tx));
        draw_vector_phone(dc, rcx, rcy, rgba(125, 211, 252, if lit_phone { 1.0 } else { 0.85 } * ov_fade));
        dc.SetTransform(&ov_tx);
        let phone_title = if let Some(ref dev) = app.config.phone_drop.paired_device {
            format!("Send to {}", friendly_phone_display_name(&dev.phone_name))
        } else {
            "Send to Phone".to_string()
        };
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            &phone_title,
            rect(right_r_mag.left + 10.0, rcy + 18.0, right_r_mag.right - 10.0, rcy + 38.0),
            rgba(224, 242, 254, 0.98 * ov_fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            if lit_phone { "Release to transfer now" } else { "Wi-Fi + Tailscale beam" },
            rect(right_r_mag.left + 10.0, rcy + 38.0, right_r_mag.right - 10.0, rcy + 56.0),
            rgba(186, 230, 253, 0.86 * ov_fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );

        if app.drag_hover || drag_t > 0.45 {
            app.shelf_max_scroll = 0.0;
            app.shelf_scroll_bounds_dip = None;
            dc.SetTransform(&notch_base_tx(app, cx, sc));
            dc.PopAxisAlignedClip();
            return;
        }
        dc.SetTransform(&base_tx);
    }

    if app.shelf_mode == ShelfMode::Files || app.shelf_mode == ShelfMode::Phone {
        let drop_bar = rect(x + 8.0, body_y, x + w - 8.0, body_y + 24.0);
        if allow_hits && app.shelf_mode == ShelfMode::Files {
            app.shelf_phone_drop_bounds_dip = Some(scale_bounds_dip(
                app.notch_top_y_dip,
                cx,
                sc,
                drop_bar.left,
                drop_bar.top,
                drop_bar.right,
                drop_bar.bottom,
            ));
        }
        draw_vector_phone(dc, drop_bar.left + 12.0, body_y + 12.0, rgba(125, 211, 252, fade));

        let label = if let Some(ref dev) = app.config.phone_drop.paired_device {
            let route_tag = match app.phone_live_route {
                crate::widgets::phone_drop::PhoneConnectionRoute::LocalWifi => "Wi-Fi",
                crate::widgets::phone_drop::PhoneConnectionRoute::Tailscale => "Tailscale",
                _ => "Ready",
            };
            let bat_tag = app
                .phone_battery_pct
                .map(|b| {
                    if app.phone_charging {
                        format!(" · {b}% ⚡")
                    } else {
                        format!(" · {b}%")
                    }
                })
                .unwrap_or_default();
            format!("{} · {route_tag}{bat_tag}", friendly_phone_display_name(&dev.phone_name))
        } else {
            "Connect a Phone (Wi-Fi + Tailscale)".to_string()
        };
        let paired = app.config.phone_drop.paired_device.is_some();
        let text_right = if paired { drop_bar.right - 150.0 } else { drop_bar.right - 10.0 };
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            &label,
            rect(drop_bar.left + 24.0, drop_bar.top, text_right, drop_bar.bottom),
            rgba(203, 213, 225, 0.90 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        if allow_hits && !paired {
            push_hit(app, cx, sc, drop_bar.left, drop_bar.top, w - 16.0, 24.0, UiAction::ShelfPhoneOpenSettings);
        } else if paired {
            for (r_l, r_r, lbl, col, act) in [
                (drop_bar.right - 144.0, drop_bar.right - 90.0, "Camera", rgba(186, 230, 253, 0.96 * fade), UiAction::ShelfContinuityCamera),
                (drop_bar.right - 86.0, drop_bar.right - 45.0, "Ring", rgba(254, 240, 138, 0.96 * fade), UiAction::FindMyPhoneRing),
                (drop_bar.right - 41.0, drop_bar.right - 4.0, "Pair", rgba(226, 232, 240, 0.86 * fade), UiAction::ShelfPhoneOpenSettings),
            ] {
                let (bh, _) = app.control_anim(action_control_id(&act));
                let br = rect(r_l, drop_bar.top + 2.5, r_r, drop_bar.bottom - 2.5);
                if bh > 0.04 {
                    fill_rounded(dc, br, 9.5, rgba(255, 255, 255, 0.11 * bh * fade));
                }
                draw_text_aligned(dc, &gpu.styles.caption, lbl, br, col, DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if allow_hits {
                    push_hit(app, cx, sc, r_l, drop_bar.top, r_r - r_l, 24.0, act);
                }
            }
        }
        if let Ok(hl) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.06 * fade), None) {
            dc.DrawLine(
                Vector2::new(drop_bar.left, drop_bar.bottom + 2.0),
                Vector2::new(drop_bar.right, drop_bar.bottom + 2.0),
                &hl,
                0.75,
                None,
            );
        }
        body_y += 29.0;
    }

    if app.shelf_mode == ShelfMode::Files || app.shelf_mode == ShelfMode::Phone {
        let is_phone = app.shelf_mode == ShelfMode::Phone;
        let active_filter = if is_phone {
            app.phone_file_filter
        } else {
            app.shelf_file_filter
        };
        let seg_val = if is_phone {
            app.seg_phone_filter_t.value
        } else {
            app.seg_shelf_filter_t.value
        };
        let select_mode = if is_phone {
            app.phone_select_mode
        } else {
            app.shelf_select_mode
        };
        let selected_count = if is_phone {
            app.phone_selected_paths.len()
        } else {
            app.shelf_selected_paths.len()
        };

        let bar_y = body_y;
        if selected_count > 0 {
            let sel_vec = if is_phone {
                &app.phone_selected_paths
            } else {
                &app.shelf_selected_paths
            };
            let mergeable_cnt = sel_vec
                .iter()
                .filter(|p| crate::widgets::pdf_merge::is_pdf_mergeable_path(p))
                .count();
            let batch_r = rect(x + 8.0, bar_y, x + w - 8.0, bar_y + 21.0);
            fill_rounded(dc, batch_r, 10.5, rgba(18, 18, 22, 0.96 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &format!("{selected_count} selected"),
                rect(batch_r.left + 8.0, bar_y, batch_r.left + 90.0, bar_y + 21.0),
                rgba_f(acc_r, acc_g, acc_b, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let mut bx_r = batch_r.right - 4.0;
            let mut btns: Vec<(&str, f32, D2D1_COLOR_F, UiAction)> = Vec::new();
            btns.push(("Delete", 48.0, rgba(244, 63, 94, 0.24 * fade), UiAction::ShelfRemoveSelected));
            if mergeable_cnt >= 2 {
                btns.push((
                    if app.pdf_merge_busy { "Merging..." } else { "Merge PDF" },
                    68.0,
                    rgba_f(acc_r, acc_g, acc_b, 0.30 * fade),
                    UiAction::ShelfMergeSelectedPdf,
                ));
            }
            btns.push(("Zip", 36.0, rgba(48, 209, 88, 0.26 * fade), UiAction::ShelfPackSelectedZip));
            btns.push(("Copy", 42.0, rgba(255, 255, 255, 0.10 * fade), UiAction::ShelfCopySelectedPaths));
            btns.push(("Clear", 44.0, rgba(255, 255, 255, 0.08 * fade), UiAction::ShelfClearSelection));
            for (lbl, bw, bg, act) in btns {
                let bl = bx_r - bw;
                if bl <= batch_r.left + 84.0 {
                    break;
                }
                let br = rect(bl, bar_y + 2.0, bx_r, bar_y + 19.0);
                fill_rounded(dc, br, 8.5, bg);
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    lbl,
                    br,
                    rgba(248, 250, 252, 0.96 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                if allow_hits {
                    push_hit(app, cx, sc, br.left, br.top, bw, 17.0, act);
                }
                bx_r = bl - 4.0;
            }
        } else {
            let filter_slice: &[ShelfFileFilter] = if is_phone {
                &ShelfFileFilter::ALL_PHONE
            } else {
                &ShelfFileFilter::ALL
            };
            let mut filter_buf: [(&'static str, UiAction); 5] = [
                ("", UiAction::NoOp),
                ("", UiAction::NoOp),
                ("", UiAction::NoOp),
                ("", UiAction::NoOp),
                ("", UiAction::NoOp),
            ];
            let filter_n = filter_slice.len().min(5);
            for (fi, &f) in filter_slice[..filter_n].iter().enumerate() {
                filter_buf[fi] = (f.label(), UiAction::SetShelfFileFilter(f));
            }
            let filter_items = &filter_buf[..filter_n];
            let filter_right = x + w - 62.0;
            draw_ios_segmented_control_n(
                gpu,
                dc,
                app,
                cx,
                sc,
                rect(x + 8.0, bar_y, filter_right.max(x + 120.0), bar_y + 21.0),
                seg_val,
                &filter_items,
                Some((acc_r, acc_g, acc_b)),
                None,
                fade,
                allow_hits,
            );
            let sel_l = filter_right.max(x + 120.0) + 4.0;
            let sel_w = 48.0_f32;
            let sel_r = rect(sel_l, bar_y, sel_l + sel_w, bar_y + 21.0);
            fill_rounded(
                dc,
                sel_r,
                10.5,
                if select_mode {
                    rgba_f(acc_r, acc_g, acc_b, 0.30 * fade)
                } else {
                    rgba(26, 26, 29, 0.94 * fade)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                if select_mode { "Done" } else { "Select" },
                sel_r,
                rgba(244, 244, 245, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if allow_hits {
                push_hit(app, cx, sc, sel_r.left, sel_r.top, sel_w, 21.0, UiAction::ShelfToggleSelectMode);
            }
        }
        let _ = active_filter;
        body_y += 25.0;
    }

    let body_h = (y + h - 2.0 - body_y).max(60.0);
    let list_r = rect(x + 6.0, body_y, x + w - 6.0, body_y + body_h);
    if allow_hits && app.shelf_mode != ShelfMode::Clipboard {
        app.shelf_scroll_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            list_r.left,
            list_r.top,
            list_r.right,
            list_r.bottom,
        ));
    }

    let gx = list_r.left + 6.0;
    let gy = list_r.top + 6.0;
    let gw = (list_r.right - list_r.left - 14.0).max(160.0);
    let gh = (list_r.bottom - list_r.top - 12.0).max(40.0);

    match app.shelf_mode {
        ShelfMode::Files | ShelfMode::Phone => {
            let is_phone = app.shelf_mode == ShelfMode::Phone;
            let active_filter = if is_phone {
                app.phone_file_filter
            } else {
                app.shelf_file_filter
            };
            let select_mode = if is_phone {
                app.phone_select_mode
            } else {
                app.shelf_select_mode
            };
            let (is_empty_all, filtered_indices): (bool, Vec<usize>) = {
                let items = app.active_shelf_items();
                let mut snap = Vec::with_capacity(items.len());
                for (orig_idx, i) in items.iter().enumerate() {
                    if active_filter.matches(&i.ext, i.pinned) {
                        snap.push(orig_idx);
                    }
                }
                (items.is_empty(), snap)
            };

            if is_empty_all {
                app.shelf_max_scroll = 0.0;
                let (e_kind, e_title, e_hint) = if is_phone {
                    (
                        EmptyStateKind::ShelfPhone,
                        "No Received Phone Files",
                        "Send photos, videos, PDFs, or files from Nens Companion or tap Refresh.",
                    )
                } else {
                    (
                        EmptyStateKind::ShelfFiles,
                        "Files Tray Empty",
                        "Drag & drop files onto Nens to store or beam straight to Phone.",
                    )
                };
                draw_empty_state(
                    gpu,
                    dc,
                    rect(gx + 16.0, gy + 4.0, gx + gw - 16.0, gy + gh - 4.0),
                    e_kind,
                    e_title,
                    e_hint,
                    (acc_r, acc_g, acc_b),
                    fade,
                );
                dc.SetTransform(&notch_base_tx(app, cx, sc));
                dc.PopAxisAlignedClip();
                return;
            }

            let cols = 4;
            let gap = 8.0;
            let card_w = (gw - gap * (cols as f32 - 1.0)) / cols as f32;
            let card_h = 84.0;

            let ft = smooth_step(0.0, 1.0, app.shelf_filter_trans_t.value.clamp(0.0, 1.0));
            let filter_fade = fade * lerp(0.18, 1.0, ft);
            let filter_dy = (1.0 - ft) * 4.5;

            if filtered_indices.is_empty() {
                app.shelf_max_scroll = 0.0;
                let (e_kind, e_title, empty_filter_msg) = if is_phone {
                    (
                        EmptyStateKind::ShelfPhone,
                        "No Matching Phone Files",
                        format!("No {} files received from Phone.", active_filter.label()),
                    )
                } else {
                    (
                        EmptyStateKind::ShelfFiles,
                        "No Matching Files",
                        format!("No {} files in Shelf.", active_filter.label()),
                    )
                };
                draw_empty_state(
                    gpu,
                    dc,
                    rect(gx + 16.0, gy + filter_dy + 4.0, gx + gw - 16.0, gy + gh + filter_dy - 4.0),
                    e_kind,
                    e_title,
                    &empty_filter_msg,
                    (acc_r, acc_g, acc_b),
                    filter_fade,
                );
                dc.SetTransform(&notch_base_tx(app, cx, sc));
                dc.PopAxisAlignedClip();
                return;
            }

            let total_rows = filtered_indices.len().div_ceil(cols);
            let total_h = total_rows as f32 * (card_h + 6.0);
            app.shelf_max_scroll = (total_h - gh).max(0.0);
            app.shelf_scroll = app.shelf_scroll.clamp(0.0, app.shelf_max_scroll);

            let drop_pop = if is_phone {
                1.0
            } else {
                app.shelf_drop_bounce_t.value.clamp(0.72, 1.15)
            };
            let clip_box = rect(list_r.left - 2.0, list_r.top, list_r.right + 2.0, list_r.bottom);
            dc.PushAxisAlignedClip(&clip_box, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            for (slot_idx, idx) in filtered_indices.into_iter().enumerate() {
                let row = slot_idx / cols;
                let col = slot_idx % cols;
                let cx_c = gx + col as f32 * (card_w + gap);
                let cy_c = gy + filter_dy + row as f32 * (card_h + 6.0) - app.shelf_scroll - app.shelf_scroll_overscroll;
                if cy_c + card_h < list_r.top || cy_c > list_r.bottom {
                    continue;
                }

                let card_key = if is_phone {
                    0x4000_0000_0000_0000u64 | (idx as u64 + 1)
                } else {
                    idx as u64 + 1
                };
                if allow_hits || (interactive && app.lightbox_target.is_none() && !phone_open) {
                    let (dl, dt, dr, db) = scale_bounds_dip(app.notch_top_y_dip, cx, sc, cx_c, cy_c, cx_c + card_w, cy_c + card_h);
                    app.shelf_card_bounds_dip.push((card_key, dl, dt, dr, db));
                }

                let item_pinned = app.active_shelf_items()[idx].pinned;
                let dismiss_t = if is_phone {
                    0.0
                } else {
                    let p = &app.active_shelf_items()[idx].path;
                    app.shelf_dismiss_anims
                        .get(p)
                        .map(|da| da.slide_t.value.clamp(0.0, 1.0))
                        .unwrap_or(0.0)
                };
                let card_fade = filter_fade * (1.0 - dismiss_t).clamp(0.0, 1.0);
                let dismiss_sc = lerp(1.0, 0.78, dismiss_t);
                if card_fade <= 0.02 {
                    continue;
                }
                let hov = app.shelf_card_hover(card_key).clamp(0.0, 1.0);
                let is_sel = app.selected_shelf_idx == Some(idx);
                let pop_s = if idx == 0 { drop_pop } else { 1.0 };
                let lift_tx = scale_around_point(cx_c + card_w * 0.5, cy_c + card_h * 0.5, lerp(1.0, 1.022, hov) * pop_s * dismiss_sc) * base_tx;
                dc.SetTransform(&lift_tx);

                let is_multi_checked = if is_phone {
                    app.phone_selected_paths.iter().any(|p| p == &app.active_shelf_items()[idx].path)
                } else {
                    app.shelf_selected_paths.iter().any(|p| p == &app.active_shelf_items()[idx].path)
                };
                let cr = rect(cx_c, cy_c, cx_c + card_w, cy_c + card_h);
                if is_multi_checked || is_sel || hov > 0.02 {
                    fill_rounded(
                        dc,
                        cr,
                        14.0,
                        if is_multi_checked || is_sel {
                            rgba_f(acc_r, acc_g, acc_b, 0.16 * card_fade)
                        } else {
                            rgba(18, 18, 20, hov * card_fade)
                        },
                    );
                    if is_multi_checked {
                        stroke_rounded(
                            dc,
                            cr,
                            14.0,
                            rgba_f(acc_r, acc_g, acc_b, 0.92 * card_fade),
                            1.5,
                        );
                    }
                }

                let icon_sz = 40.0;
                let icon_x = cx_c + (card_w - icon_sz) * 0.5;
                let icon_y = cy_c + 7.0;
                let thumb_r = rect(icon_x, icon_y, icon_x + icon_sz, icon_y + icon_sz);
                let now_ms = get_tick_ms();
                let mut animated_multi = false;
                let (is_multi_sel, select_path_opt) = {
                    let item = &app.active_shelf_items()[idx];
                    let preview_kind = classify_preview_path(&item.path);
                    match gpu.request_or_get_shelf_visual(&item.path, &item.ext, now_ms) {
                        crate::render::gpu::ShelfVisual::Animated(anim_bmp, is_multi) => {
                            draw_rounded_bitmap(dc, &anim_bmp, thumb_r, 8.0, card_fade);
                            if is_multi {
                                animated_multi = true;
                            }
                        }
                        crate::render::gpu::ShelfVisual::Thumb(thumb) => {
                            draw_rounded_bitmap(dc, &thumb, thumb_r, 8.0, card_fade);
                            if preview_kind == PreviewKind::Video {
                                let play_r = rect(
                                    thumb_r.right - 15.0,
                                    thumb_r.bottom - 15.0,
                                    thumb_r.right - 2.0,
                                    thumb_r.bottom - 2.0,
                                );
                                fill_rounded(dc, play_r, 6.5, rgba(0, 0, 0, 0.72 * card_fade));
                                draw_vector_play(
                                    dc,
                                    (play_r.left + play_r.right) * 0.5,
                                    (play_r.top + play_r.bottom) * 0.5,
                                    rgba(255, 255, 255, 0.96 * card_fade),
                                );
                            }
                        }
                        crate::render::gpu::ShelfVisual::Icon(bmp) => {
                            if preview_kind == PreviewKind::Video {
                                fill_rounded(dc, thumb_r, 8.0, rgba(26, 26, 29, card_fade));
                                draw_vector_play(
                                    dc,
                                    icon_x + icon_sz * 0.5,
                                    icon_y + icon_sz * 0.5 - 3.0,
                                    rgba(248, 250, 252, 0.94 * card_fade),
                                );
                                draw_text_aligned(
                                    dc,
                                    &gpu.styles.caption,
                                    "VID",
                                    rect(
                                        thumb_r.left,
                                        thumb_r.bottom - 13.0,
                                        thumb_r.right,
                                        thumb_r.bottom - 1.0,
                                    ),
                                    rgba(161, 161, 175, 0.88 * card_fade),
                                    DWRITE_TEXT_ALIGNMENT_CENTER,
                                    true,
                                );
                            } else {
                                draw_fitted_bitmap(dc, &bmp, thumb_r, 4.0, card_fade, false);
                            }
                        }
                        crate::render::gpu::ShelfVisual::None => {
                            if preview_kind == PreviewKind::Video {
                                fill_rounded(dc, thumb_r, 8.0, rgba(26, 26, 29, card_fade));
                                draw_vector_play(
                                    dc,
                                    icon_x + icon_sz * 0.5,
                                    icon_y + icon_sz * 0.5 - 3.0,
                                    rgba(248, 250, 252, 0.94 * card_fade),
                                );
                                draw_text_aligned(
                                    dc,
                                    &gpu.styles.caption,
                                    "VID",
                                    rect(
                                        thumb_r.left,
                                        thumb_r.bottom - 13.0,
                                        thumb_r.right,
                                        thumb_r.bottom - 1.0,
                                    ),
                                    rgba(161, 161, 175, 0.88 * card_fade),
                                    DWRITE_TEXT_ALIGNMENT_CENTER,
                                    true,
                                );
                            } else {
                                draw_vector_folder(
                                    dc,
                                    icon_x + icon_sz * 0.5,
                                    icon_y + icon_sz * 0.5,
                                    rgba(255, 255, 255, 0.72 * card_fade),
                                );
                            }
                        }
                    }

                    // Neat 2-line centered filename below the large icon (with BiDi RTL/LTR awareness)
                    let lbl_bot = if hov > 0.25 { cy_c + card_h - 19.0 } else { cy_c + card_h - 4.0 };
                    draw_text_bidi_aligned(
                        dc,
                        &gpu.styles.caption,
                        &item.name,
                        rect(cx_c + 4.0, icon_y + icon_sz + 3.0, cx_c + card_w - 4.0, lbl_bot),
                        rgba(255, 255, 255, lerp(0.86, 0.98, hov) * card_fade),
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        false,
                    );

                    let multi_sel = if is_phone {
                        app.phone_selected_paths.iter().any(|p| p == &item.path)
                    } else {
                        app.shelf_selected_paths.iter().any(|p| p == &item.path)
                    };
                    let sp = if select_mode && allow_hits && dismiss_t <= 0.05 {
                        Some(item.path.clone())
                    } else {
                        None
                    };
                    (multi_sel, sp)
                };
                if animated_multi {
                    app.dirty = true;
                }

                let single_click_act = if let Some(sp) = select_path_opt {
                    UiAction::ShelfToggleSelectPath(sp)
                } else {
                    UiAction::ShelfSelect(idx)
                };
                if allow_hits && dismiss_t <= 0.05 {
                    let hit_h = if hov > 0.30 { card_h - 20.0 } else { card_h };
                    push_hit_special_dblclick(
                        app,
                        cx,
                        sc,
                        cx_c,
                        cy_c,
                        card_w,
                        hit_h,
                        single_click_act,
                        UiAction::LightboxOpenShelf(idx),
                        Some(idx),
                    );
                }

                if select_mode || is_multi_sel {
                    let chk_r = rect(cx_c + card_w - 19.0, cy_c + 5.0, cx_c + card_w - 5.0, cy_c + 19.0);
                    fill_rounded(
                        dc,
                        chk_r,
                        7.0,
                        if is_multi_sel {
                            rgba(48, 209, 88, 0.96 * card_fade)
                        } else {
                            rgba(255, 255, 255, 0.14 * card_fade)
                        },
                    );
                    if is_multi_sel {
                        draw_text_aligned(
                            dc,
                            &gpu.styles.caption,
                            "✓",
                            chk_r,
                            rgba(0, 0, 0, 0.96 * card_fade),
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                    }
                }

                if item_pinned && hov <= 0.04 {
                    draw_vector_pin(
                        dc,
                        cx_c + 11.0,
                        cy_c + 11.0,
                        true,
                        rgba_f(acc_r, acc_g, acc_b, 0.90 * card_fade),
                    );
                }

                if hov > 0.04 && dismiss_t <= 0.05 {
                    let tray_a = hov * card_fade;
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        cx_c + 11.0,
                        cy_c + 11.0,
                        ShelfHoverIcon::Pin(item_pinned),
                        UiAction::ShelfTogglePin(idx),
                        item_pinned,
                        (acc_r, acc_g, acc_b),
                        tray_a,
                        allow_hits && hov > 0.28,
                    );
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        cx_c + card_w - 11.0,
                        cy_c + 11.0,
                        ShelfHoverIcon::Close,
                        UiAction::ShelfRemove(idx),
                        false,
                        (acc_r, acc_g, acc_b),
                        tray_a,
                        allow_hits && hov > 0.28,
                    );
                    let icy = cy_c + card_h - 11.0;
                    let step_x = (card_w - 14.0) / 5.0;
                    let base_ix = cx_c + 7.0 + step_x * 0.5;
                    let icons = [
                        (base_ix, ShelfHoverIcon::Zoom, UiAction::LightboxOpenShelf(idx), false),
                        (base_ix + step_x, ShelfHoverIcon::Transform, UiAction::ShelfOpenTransform(idx), true),
                        (base_ix + step_x * 2.0, ShelfHoverIcon::Phone, UiAction::ShelfSharePhone(idx), true),
                        (base_ix + step_x * 3.0, ShelfHoverIcon::Ai, UiAction::ShelfSendToAi(idx), true),
                        (base_ix + step_x * 4.0, ShelfHoverIcon::Folder, UiAction::ShelfReveal(idx), false),
                    ];
                    for (ix, kind, act, accent_tint) in icons {
                        draw_shelf_borderless_icon(
                            dc,
                            app,
                            cx,
                            sc,
                            ix,
                            icy,
                            kind,
                            act,
                            accent_tint,
                            (acc_r, acc_g, acc_b),
                            tray_a,
                            allow_hits && hov > 0.28,
                        );
                    }
                }
                dc.SetTransform(&base_tx);
            }
            if app.shelf_max_scroll > 1.0 {
                draw_vertical_edge_fades(
                    dc,
                    list_r.left,
                    list_r.top,
                    list_r.right - list_r.left - 2.0,
                    list_r.bottom - list_r.top,
                    16.0,
                    (0, 0, 0),
                    fade,
                    app.shelf_scroll > 2.0,
                    app.shelf_scroll < app.shelf_max_scroll - 2.0,
                );
            }
            dc.PopAxisAlignedClip();

            // Instant Phone File Drop QR + Native Windows Share & Bluetooth Overlay
            if let Some(srv) = &app.phone_drop_server {
                let ov_r = rect(list_r.left + 8.0, list_r.top + 6.0, list_r.right - 8.0, list_r.bottom - 6.0);
                fill_rounded(dc, ov_r, 14.0, rgba(20, 20, 24, 0.98 * fade));

                // ISO-18004 compliant QR code inside pure-white background with exact 4-module Quiet Zone
                let qr_box_sz = (ov_r.bottom - ov_r.top - 18.0).clamp(90.0, 134.0);
                let qr_x = ov_r.left + 12.0;
                let qr_y = ov_r.top + (ov_r.bottom - ov_r.top - qr_box_sz) * 0.5;
                let qr_outer = rect(qr_x, qr_y, qr_x + qr_box_sz, qr_y + qr_box_sz);
                fill_rounded(dc, qr_outer, 9.0, rgba(255, 255, 255, fade));
                let n = srv.qr_matrix.len().max(1);
                let cell = (qr_box_sz / (n as f32 + 8.0)).max(1.4);
                let qr_draw_w = cell * n as f32;
                let pad_x = qr_x + (qr_box_sz - qr_draw_w) * 0.5;
                let pad_y = qr_y + (qr_box_sz - qr_draw_w) * 0.5;
                if let Some(dark_br) = solid_brush(dc, rgba(0, 0, 0, fade)) {
                    for (r_i, row) in srv.qr_matrix.iter().enumerate() {
                        for (c_i, &bit) in row.iter().enumerate() {
                            if bit {
                                let mx = pad_x + c_i as f32 * cell;
                                let my = pad_y + r_i as f32 * cell;
                                dc.FillRectangle(&rect(mx, my, mx + cell + 0.25, my + cell + 0.25), &*dark_br);
                            }
                        }
                    }
                }

                // Right column: file info + LAN URL + Windows Share + Bluetooth + Close
                let tx = qr_x + qr_box_sz + 16.0;
                let tr = ov_r.right - 14.0;
                draw_text_aligned(dc, &gpu.styles.bold, "Instant Phone Drop (LAN QR & Share)", rect(tx, qr_y, tr - 26.0, qr_y + 20.0), rgba(255, 255, 255, 0.97 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &gpu.styles.small, &format!("Sharing: {}", srv.file_name), rect(tx, qr_y + 21.0, tr, qr_y + 39.0), rgba_f(acc_r, acc_g, acc_b, 0.95 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let hint = if srv.url.contains("127.0.0.1") {
                    "No LAN IP detected — use Windows Share / Bluetooth or connect same Wi-Fi:"
                } else {
                    "Scan QR from phone (same Wi-Fi) to download or upload into Shelf:"
                };
                draw_text_aligned(dc, &gpu.styles.caption, hint, rect(tx, qr_y + 40.0, tr, qr_y + 68.0), rgba(255, 255, 255, 0.62 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, false);
                draw_text_tabular(gpu, dc, &gpu.styles.caption, &srv.url, rect(tx, qr_y + 68.0, tr, qr_y + 86.0), rgba(255, 255, 255, 0.90 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);

                let btn_y = (qr_y + qr_box_sz - 24.0).max(qr_y + 90.0);
                let sel_idx = app.selected_shelf_idx.unwrap_or(0);
                let ws_w = 108.0_f32;
                let bt_w = 88.0_f32;
                let ws_r = rect(tx, btn_y, (tx + ws_w).min(tr - bt_w - 66.0), btn_y + 24.0);
                let ws_act = UiAction::ShelfWindowsShare(sel_idx);
                let (wsh, _) = app.control_anim(action_control_id(&ws_act));
                fill_rounded(dc, ws_r, 8.0, rgba_f(acc_r, acc_g, acc_b, lerp(0.24, 0.42, wsh) * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Windows Share", ws_r, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if interactive {
                    push_hit(app, cx, sc, ws_r.left, ws_r.top, ws_r.right - ws_r.left, 24.0, ws_act);
                }

                let bt_x = ws_r.right + 6.0;
                let bt_r = rect(bt_x, btn_y, (bt_x + bt_w).min(tr - 62.0), btn_y + 24.0);
                let bt_act = UiAction::ShelfBluetoothSend(sel_idx);
                let (bth, _) = app.control_anim(action_control_id(&bt_act));
                fill_rounded(dc, bt_r, 8.0, rgba(255, 255, 255, lerp(0.11, 0.22, bth) * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Bluetooth", bt_r, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if interactive {
                    push_hit(app, cx, sc, bt_r.left, bt_r.top, bt_r.right - bt_r.left, 24.0, bt_act);
                }

                let cl_r = rect(tr - 54.0, btn_y, tr, btn_y + 24.0);
                fill_rounded(dc, cl_r, 8.0, rgba(255, 255, 255, 0.14 * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Close", cl_r, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if interactive {
                    push_hit(app, cx, sc, cl_r.left, cl_r.top, 54.0, 24.0, UiAction::ShelfClosePhoneShare);
                }
            }
        }
        ShelfMode::Clipboard => {
            app.shelf_max_scroll = 0.0;
            let top_bar_h = 26.0;
            let qr_btn_w = 48.0;
            let clear_w = 126.0;
            let search_w = (gw - qr_btn_w - clear_w - 14.0).max(110.0);
            let search_r = rect(gx, list_r.top + 2.0, gx + search_w, list_r.top + top_bar_h);
            let search_focused = app.focused_field == FocusedField::ClipSearch;
            fill_rounded(
                dc,
                search_r,
                12.0,
                if search_focused { rgba(28, 28, 34, fade) } else { rgba(18, 18, 20, fade) },
            );
            if search_focused {
                stroke_rounded(dc, search_r, 12.0, rgba(56, 189, 248, 0.55 * fade), 1.0);
            }
            let has_q = !app.clip_search_query.is_empty();
            let q_lower = app.clip_search_query.trim().to_ascii_lowercase();
            let total_clip_cnt = app.clipboard_history.items.len();
            let mut item_indices: Vec<usize> = Vec::with_capacity(total_clip_cnt);
            for (ci, item) in app.clipboard_history.items.iter().enumerate() {
                let matched = if q_lower.is_empty() {
                    true
                } else {
                    item.preview.to_ascii_lowercase().contains(&q_lower)
                        || matches!(&item.payload, ClipboardPayload::Text(t) if t.to_ascii_lowercase().contains(&q_lower))
                        || item
                            .url_meta
                            .as_ref()
                            .map(|m| {
                                m.title.to_ascii_lowercase().contains(&q_lower)
                                    || m.domain.to_ascii_lowercase().contains(&q_lower)
                            })
                            .unwrap_or(false)
                };
                if matched {
                    item_indices.push(ci);
                }
            }

            let s_txt = if has_q {
                app.clip_search_query.clone()
            } else if search_focused {
                String::new()
            } else {
                "Search clipboard... (Ctrl+F)".to_string()
            };
            let s_rtl = has_q && contains_arabic_rtl(&app.clip_search_query);
            let caret_show = search_focused && ((app.phase_radians * 2.5).sin() > -0.1);
            let disp_txt = if caret_show { format!("{s_txt}|") } else { s_txt };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &disp_txt,
                rect(search_r.left + 10.0, search_r.top, search_r.right - if has_q { 52.0 } else { 8.0 }, search_r.bottom),
                rgba(255, 255, 255, if has_q || search_focused { 0.94 } else { 0.44 } * fade),
                if s_rtl { DWRITE_TEXT_ALIGNMENT_TRAILING } else { DWRITE_TEXT_ALIGNMENT_LEADING },
                true,
            );
            if has_q {
                let cnt_r = rect(search_r.right - 52.0, search_r.top, search_r.right - 20.0, search_r.bottom);
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    &format!("{}/{}", item_indices.len(), total_clip_cnt),
                    cnt_r,
                    rgba(148, 163, 184, 0.85 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            }
            if allow_hits {
                push_hit(app, cx, sc, search_r.left, search_r.top, search_w - if has_q { 20.0 } else { 0.0 }, top_bar_h - 2.0, UiAction::ClipFocusSearch);
                if has_q {
                    let cx_r = rect(search_r.right - 20.0, search_r.top + 2.0, search_r.right - 2.0, search_r.bottom - 2.0);
                    draw_text_aligned(dc, &gpu.styles.caption, "×", cx_r, rgba(255, 255, 255, 0.78 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    push_hit(app, cx, sc, cx_r.left, cx_r.top, 18.0, 20.0, UiAction::ClipClearSearch);
                }
            }

            let qr_r = rect(search_r.right + 6.0, list_r.top + 2.0, search_r.right + 6.0 + qr_btn_w, list_r.top + top_bar_h);
            let (qrh, _) = app.control_anim(action_control_id(&UiAction::ClipboardOpenQrGenerator));
            fill_rounded(dc, qr_r, 12.0, rgba_f(acc_r, acc_g, acc_b, lerp(0.16, 0.28, qrh) * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "QR",
                qr_r,
                rgba(248, 250, 252, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if allow_hits {
                push_hit(app, cx, sc, qr_r.left, qr_r.top, qr_btn_w, top_bar_h - 2.0, UiAction::ClipboardOpenQrGenerator);
            }

            let clr_r = rect(gx + gw - clear_w, list_r.top + 2.0, gx + gw, list_r.top + top_bar_h);
            let (clrh, _) = app.control_anim(action_control_id(&UiAction::ShelfClear));
            if clrh > 0.04 {
                fill_rounded(dc, clr_r, 12.0, rgba(244, 63, 94, 0.16 * clrh * fade));
            }
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Clear Clipboard History",
                clr_r,
                rgba(252, 165, 165, lerp(0.55, 0.96, clrh) * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if allow_hits && !app.clipboard_history.items.is_empty() {
                push_hit(app, cx, sc, clr_r.left, clr_r.top, clear_w, top_bar_h - 2.0, UiAction::ShelfClear);
            }

            let strip_top = list_r.top + top_bar_h + 6.0;
            let strip_bot = list_r.bottom - 4.0;
            let card_h = (strip_bot - strip_top).max(64.0);

            if allow_hits {
                app.shelf_scroll_bounds_dip = Some(scale_bounds_dip(
                    app.notch_top_y_dip,
                    cx,
                    sc,
                    gx,
                    strip_top,
                    gx + gw,
                    strip_bot,
                ));
            }

            if item_indices.is_empty() {
                app.clip_max_scroll_x = 0.0;
                let (c_title, c_hint) = if app.clipboard_history.items.is_empty() {
                    (
                        "Clipboard History Empty",
                        "Copied text, links, OTP codes, and images appear here automatically.",
                    )
                } else {
                    ("No Matching Clips", "Try a different search keyword in Ctrl+F.")
                };
                draw_empty_state(
                    gpu,
                    dc,
                    rect(gx + 10.0, strip_top, gx + gw - 10.0, strip_bot),
                    EmptyStateKind::ShelfClipboard,
                    c_title,
                    c_hint,
                    (acc_r, acc_g, acc_b),
                    fade,
                );
                dc.SetTransform(&notch_base_tx(app, cx, sc));
                dc.PopAxisAlignedClip();
                return;
            }

            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let card_w = 176.0_f32;
            let gap = 10.0_f32;
            let total_w = item_indices.len() as f32 * (card_w + gap) - gap;
            app.clip_max_scroll_x = (total_w - gw).max(0.0);
            app.clip_scroll_x = app.clip_scroll_x.clamp(0.0, app.clip_max_scroll_x);

            let clip_box = rect(gx - 2.0, strip_top - 2.0, gx + gw + 2.0, strip_bot + 2.0);
            dc.PushAxisAlignedClip(&clip_box, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            for (idx, orig_idx) in item_indices.into_iter().enumerate() {
                let cx_c = gx + idx as f32 * (card_w + gap) - app.clip_scroll_x;
                let cy_c = strip_top;
                if cx_c + card_w < gx - 8.0 || cx_c > gx + gw + 8.0 {
                    continue;
                }

                let (item_id, item_pinned, is_img, smart, rel_time) = {
                    let item = &app.clipboard_history.items[orig_idx];
                    (
                        item.id,
                        item.pinned,
                        matches!(&item.payload, ClipboardPayload::Image(_)),
                        item.smart_kind(),
                        item.relative_time_label(now_secs),
                    )
                };
                let card_key = 0x8000_0000_0000_0000u64 | item_id;
                if allow_hits {
                    let (dl, dt, dr, db) = scale_bounds_dip(app.notch_top_y_dip, cx, sc, cx_c, cy_c, cx_c + card_w, cy_c + card_h);
                    app.shelf_card_bounds_dip.push((card_key, dl, dt, dr, db));
                }

                let hov = app.shelf_card_hover(card_key).clamp(0.0, 1.0);
                let is_sel = app.selected_clip_id == Some(item_id);
                let rest_id = action_control_id(&UiAction::ClipRestore(item_id));
                let (rh, _) = app.control_anim(rest_id);
                let swipe_dx = app.swipe_card_offsets.get(&item_id).copied().unwrap_or(0.0);
                let swipe_fade = (1.0 - (swipe_dx.abs() / 160.0)).clamp(0.18, 1.0);
                let card_fade = fade * swipe_fade;
                let lift_tx = Matrix3x2::translation(swipe_dx, 0.0)
                    * scale_around_point(cx_c + card_w * 0.5, cy_c + card_h * 0.5, lerp(1.0, 1.018, hov))
                    * base_tx;
                dc.SetTransform(&lift_tx);

                let cr = rect(cx_c, cy_c, cx_c + card_w, cy_c + card_h);
                let fill_col = if is_sel {
                    rgba_f(acc_r, acc_g, acc_b, lerp(0.20, 0.28, hov.max(rh)) * card_fade)
                } else if item_pinned {
                    rgba_f(acc_r, acc_g, acc_b, lerp(0.11, 0.17, hov.max(rh)) * card_fade)
                } else {
                    rgba(18 + (8.0 * hov.max(rh)) as u8, 18 + (8.0 * hov.max(rh)) as u8, 20 + (10.0 * hov.max(rh)) as u8, card_fade)
                };
                fill_rounded(dc, cr, 14.0, fill_col);

                // Top metadata bar inside card: Smart tag + relative timestamp
                let tag_lbl = if item_pinned {
                    "PIN"
                } else if is_img {
                    "IMG"
                } else {
                    match &smart {
                        SmartClipKind::Color { .. } => "COLOR",
                        SmartClipKind::MathResult { .. } => "MATH",
                        SmartClipKind::Url { .. } => "LINK",
                        SmartClipKind::CodeJson { lang, .. } => lang,
                        SmartClipKind::FilePath { .. } => "PATH",
                        SmartClipKind::Plain => "TEXT",
                    }
                };
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    tag_lbl,
                    rect(cx_c + 10.0, cy_c + 6.0, cx_c + 68.0, cy_c + 20.0),
                    if item_pinned { rgba_f(acc_r, acc_g, acc_b, 0.94 * fade) } else { rgba(255, 255, 255, 0.52 * fade) },
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    &rel_time,
                    rect(cx_c + 68.0, cy_c + 6.0, cx_c + card_w - 10.0, cy_c + 20.0),
                    rgba(255, 255, 255, 0.40 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );

                let body_top = cy_c + 22.0;
                let body_bot = cy_c + card_h - 24.0;
                {
                    let item = &app.clipboard_history.items[orig_idx];
                    match &item.payload {
                        ClipboardPayload::Image(img) => {
                            let tr = rect(cx_c + 10.0, body_top + 1.0, cx_c + card_w - 10.0, body_bot);
                            if let Some(bmp) = gpu.get_or_load_clipboard_thumb(item.id, &img.bytes) {
                                draw_fitted_bitmap(dc, &bmp, tr, 8.0, fade, false);
                            } else {
                                fill_rounded(dc, tr, 8.0, rgba(255, 255, 255, 0.08 * fade));
                            }
                        }
                        ClipboardPayload::Text(_) => {
                            if let SmartClipKind::Color { rgb, .. } = &smart {
                                let sw_r = rect(cx_c + 10.0, body_top + 4.0, cx_c + 34.0, body_top + 28.0);
                                fill_rounded(dc, sw_r, 8.0, rgba(rgb[0], rgb[1], rgb[2], fade));
                                draw_text_aligned(
                                    dc,
                                    &gpu.styles.small,
                                    &item.preview,
                                    rect(cx_c + 40.0, body_top + 2.0, cx_c + card_w - 10.0, body_bot),
                                    rgba(255, 255, 255, 0.92 * fade),
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    false,
                                );
                            } else if matches!(smart, SmartClipKind::Url { .. }) {
                                let mut txt_l = cx_c + 10.0;
                                if let Some(meta) = &item.url_meta {
                                    if let Some(fav_bytes) = &meta.favicon_bytes {
                                        if let Some(fbmp) = gpu.get_or_load_attachment_thumb(item.id ^ 0xFA01_0000, fav_bytes) {
                                            draw_rounded_bitmap(dc, &fbmp, rect(cx_c + 10.0, body_top + 3.0, cx_c + 26.0, body_top + 19.0), 4.0, fade);
                                            txt_l = cx_c + 31.0;
                                        }
                                    }
                                    let title_str = if !meta.title.trim().is_empty() {
                                        meta.title.as_str()
                                    } else {
                                        item.preview.as_str()
                                    };
                                    draw_text_aligned(
                                        dc,
                                        &gpu.styles.small,
                                        title_str,
                                        rect(txt_l, body_top + 1.0, cx_c + card_w - 10.0, body_bot - 14.0),
                                        rgba(255, 255, 255, 0.94 * fade),
                                        DWRITE_TEXT_ALIGNMENT_LEADING,
                                        false,
                                    );
                                    draw_text_aligned(
                                        dc,
                                        &gpu.styles.caption,
                                        &meta.domain,
                                        rect(cx_c + 10.0, body_bot - 14.0, cx_c + card_w - 10.0, body_bot),
                                        rgba(147, 197, 253, 0.78 * fade),
                                        DWRITE_TEXT_ALIGNMENT_LEADING,
                                        true,
                                    );
                                } else {
                                    draw_text_aligned(
                                        dc,
                                        &gpu.styles.small,
                                        &item.preview,
                                        rect(cx_c + 10.0, body_top + 1.0, cx_c + card_w - 10.0, body_bot),
                                        rgba(255, 255, 255, 0.92 * fade),
                                        DWRITE_TEXT_ALIGNMENT_LEADING,
                                        false,
                                    );
                                }
                            } else {
                                let rtl = contains_arabic_rtl(&item.preview);
                                draw_wrapped_text_rtl(
                                    dc,
                                    &gpu.styles.small,
                                    &item.preview,
                                    rect(cx_c + 10.0, body_top + 1.0, cx_c + card_w - 10.0, body_bot),
                                    rgba(255, 255, 255, 0.92 * fade),
                                    rtl,
                                );
                            }
                        }
                    }
                }

                // Primary left action pill stays visible & clickable at all times (rest AND hover):
                // Open (URLs), Preview (Images/Text), or Smart action chip.
                let left_action: (&str, D2D1_COLOR_F, UiAction) = if is_img {
                    ("Preview", rgba(147, 197, 253, 0.95 * fade), UiAction::LightboxOpenClip(item_id))
                } else {
                    match &smart {
                        SmartClipKind::Url { .. } => (
                            "Open Link",
                            rgba(147, 197, 253, 0.96 * fade),
                            UiAction::ClipSmartAction(item_id),
                        ),
                        SmartClipKind::Color { .. } => (
                            "Convert",
                            rgba(196, 181, 253, 0.95 * fade),
                            UiAction::ClipSmartAction(item_id),
                        ),
                        SmartClipKind::MathResult { .. } => (
                            "Copy =",
                            rgba(110, 231, 183, 0.96 * fade),
                            UiAction::ClipSmartAction(item_id),
                        ),
                        SmartClipKind::CodeJson { pretty_json, .. } => (
                            if pretty_json.is_some() { "Format" } else { "Preview" },
                            rgba(253, 224, 71, 0.94 * fade),
                            if pretty_json.is_some() {
                                UiAction::ClipSmartAction(item_id)
                            } else {
                                UiAction::LightboxOpenClip(item_id)
                            },
                        ),
                        SmartClipKind::FilePath { .. } => (
                            "Reveal",
                            rgba(165, 180, 252, 0.95 * fade),
                            UiAction::ClipSmartAction(item_id),
                        ),
                        SmartClipKind::Plain => (
                            "Preview",
                            rgba(226, 232, 240, 0.88 * fade),
                            UiAction::LightboxOpenClip(item_id),
                        ),
                    }
                };
                let (chip_txt, chip_col, chip_act) = left_action;
                let cw = (chip_txt.chars().count() as f32 * 5.6 + 12.0).clamp(44.0, 72.0);
                let ch_r = rect(cx_c + 8.0, cy_c + card_h - 21.0, cx_c + 8.0 + cw, cy_c + card_h - 5.0);
                let (chip_h, _) = app.control_anim(action_control_id(&chip_act));
                fill_rounded(
                    dc,
                    ch_r,
                    6.0,
                    rgba_f(chip_col.r, chip_col.g, chip_col.b, lerp(0.14, 0.28, chip_h) * fade),
                );
                draw_text_aligned(dc, &gpu.styles.caption, chip_txt, ch_r, chip_col, DWRITE_TEXT_ALIGNMENT_CENTER, true);

                let is_url_card = !is_img && matches!(smart, SmartClipKind::Url { .. });
                let handoff_act = UiAction::ClipOpenUrlOnPhone(item_id);
                let handoff_r = rect(ch_r.right + 5.0, ch_r.top, ch_r.right + 58.0, ch_r.bottom);
                if is_url_card && handoff_r.right <= cx_c + card_w - 64.0 {
                    let (hh, _) = app.control_anim(action_control_id(&handoff_act));
                    fill_rounded(
                        dc,
                        handoff_r,
                        6.0,
                        rgba(56, 189, 248, lerp(0.14, 0.28, hh) * fade),
                    );
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        "↗ Phone",
                        handoff_r,
                        rgba(125, 211, 252, 0.96 * fade),
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        true,
                    );
                }

                if allow_hits {
                    push_hit_swipe_card(
                        app,
                        cx,
                        sc,
                        cx_c,
                        cy_c,
                        card_w,
                        (card_h - 24.0).max(32.0),
                        item_id,
                        true,
                        UiAction::ClipRestore(item_id),
                    );
                    push_hit_dblclick(
                        app,
                        cx,
                        sc,
                        cx_c,
                        cy_c,
                        card_w,
                        (card_h - 24.0).max(32.0),
                        UiAction::ClipRestore(item_id),
                        UiAction::LightboxOpenClip(item_id),
                    );
                    if is_url_card {
                        push_hit(
                            app,
                            cx,
                            sc,
                            cx_c + 8.0,
                            body_bot - 15.0,
                            card_w - 16.0,
                            15.0,
                            UiAction::ClipSmartAction(item_id),
                        );
                        if handoff_r.right <= cx_c + card_w - 64.0 {
                            push_hit(app, cx, sc, handoff_r.left, handoff_r.top, 53.0, 16.0, handoff_act);
                        }
                    }
                    push_hit(app, cx, sc, ch_r.left, ch_r.top, cw, 16.0, chip_act);
                }

                // Bottom-right hover micro-icons: Pin, Copy, [OCR], Phone, Red Trash
                if hov > 0.04 {
                    let tray_a = hov * fade;
                    let icy = cy_c + card_h - 13.0;
                    let mut x_cursor = cx_c + card_w - 13.0;
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        x_cursor,
                        icy,
                        ShelfHoverIcon::Trash,
                        UiAction::ClipRemove(item_id),
                        false,
                        (0.98, 0.45, 0.45),
                        tray_a,
                        allow_hits && hov > 0.30,
                    );
                    x_cursor -= 17.5;
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        x_cursor,
                        icy,
                        ShelfHoverIcon::Phone,
                        UiAction::ClipSendToPhone(item_id),
                        true,
                        (acc_r, acc_g, acc_b),
                        tray_a,
                        allow_hits && hov > 0.30,
                    );
                    if is_img {
                        x_cursor -= 17.5;
                        draw_shelf_borderless_icon(
                            dc,
                            app,
                            cx,
                            sc,
                            x_cursor,
                            icy,
                            ShelfHoverIcon::Ocr,
                            UiAction::ClipOcrImage(item_id),
                            false,
                            (acc_r, acc_g, acc_b),
                            tray_a,
                            allow_hits && hov > 0.30,
                        );
                    } else {
                        // 1-Tap QR button on text/URL clipboard items
                        let qr_interactive = allow_hits && hov > 0.30;
                        let qr_payload = if qr_interactive {
                            let item = &app.clipboard_history.items[orig_idx];
                            match &item.payload {
                                ClipboardPayload::Text(t) => t.clone(),
                                _ => item.preview.clone(),
                            }
                        } else {
                            String::new()
                        };
                        x_cursor -= 17.5;
                        draw_shelf_borderless_icon(
                            dc,
                            app,
                            cx,
                            sc,
                            x_cursor,
                            icy,
                            ShelfHoverIcon::Qr,
                            UiAction::ClipboardShowQr(qr_payload),
                            false,
                            (acc_r, acc_g, acc_b),
                            tray_a,
                            qr_interactive,
                        );
                        x_cursor -= 17.5;
                        draw_shelf_borderless_icon(
                            dc,
                            app,
                            cx,
                            sc,
                            x_cursor,
                            icy,
                            ShelfHoverIcon::Translate,
                            UiAction::ClipTranslate(item_id),
                            true,
                            (acc_r, acc_g, acc_b),
                            tray_a,
                            allow_hits && hov > 0.30,
                        );
                    }
                    x_cursor -= 17.5;
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        x_cursor,
                        icy,
                        ShelfHoverIcon::Copy,
                        UiAction::ClipRestore(item_id),
                        false,
                        (acc_r, acc_g, acc_b),
                        tray_a,
                        allow_hits && hov > 0.30,
                    );
                    x_cursor -= 17.5;
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        x_cursor,
                        icy,
                        ShelfHoverIcon::Pin(item_pinned),
                        UiAction::ClipTogglePin(item_id),
                        item_pinned,
                        (acc_r, acc_g, acc_b),
                        tray_a,
                        allow_hits && hov > 0.30,
                    );
                }
                dc.SetTransform(&base_tx);
            }
            if app.clip_max_scroll_x > 1.0 {
                draw_horizontal_edge_fades(
                    dc,
                    gx - 2.0,
                    strip_top,
                    gw + 4.0,
                    strip_bot - strip_top,
                    20.0,
                    (0, 0, 0),
                    fade,
                    app.clip_scroll_x > 2.0,
                    app.clip_scroll_x < app.clip_max_scroll_x - 2.0,
                );
            }
            dc.PopAxisAlignedClip();
            if app.clip_max_scroll_x > 1.0 && gw > 40.0 {
                let thumb_w = (gw * (gw / (gw + app.clip_max_scroll_x))).clamp(28.0, gw);
                let tx = gx + (app.clip_scroll_x / app.clip_max_scroll_x) * (gw - thumb_w);
                fill_rounded(dc, rect(tx, strip_bot + 1.0, tx + thumb_w, strip_bot + 3.2), 1.1, rgba(255, 255, 255, 0.22 * fade));
            }
        }
    }

    // Unified draggable Pure-OLED scrollbar when list overflows
    if app.shelf_max_scroll > 1.0 && gh > 20.0 {
        draw_oled_scrollbar(
            dc,
            app,
            cx,
            sc,
            OledScrollId::ShelfList,
            list_r.right - 1.0,
            list_r.top + 8.0,
            list_r.bottom - 8.0,
            app.shelf_scroll,
            app.shelf_max_scroll,
            gh,
            fade,
            None,
        );
    }
    dc.SetTransform(&notch_base_tx(app, cx, sc));
    if let Some(menu) = app.shelf_ctx_menu.clone() {
        let mut items: Vec<(&'static str, ShelfCtxAction)> = Vec::new();
        if menu.is_batch {
            items.push(("Compress to ZIP", ShelfCtxAction::BatchZip));
            if menu.can_merge_pdf {
                items.push(("Merge to PDF", ShelfCtxAction::BatchMergePdf));
            }
            items.push(("Copy Paths", ShelfCtxAction::BatchCopyPaths));
            items.push(("Remove Selected", ShelfCtxAction::BatchRemove));
        } else if menu.is_image {
            items.push(("Copy Text (OCR)", ShelfCtxAction::ImageOcr));
            items.push(("Quick Compress", ShelfCtxAction::ImageCompress));
            items.push(("Open in Transform", ShelfCtxAction::ImageOpenTransform));
            if menu.is_clip {
                items.push(("Quick Look", ShelfCtxAction::ClipQuickLook));
                items.push(("Copy / Restore", ShelfCtxAction::ClipRestore));
            } else {
                items.push(("Quick Look", ShelfCtxAction::FileQuickLook));
                items.push(("Copy Path", ShelfCtxAction::FileCopyPath));
                items.push(("Reveal in Explorer", ShelfCtxAction::FileReveal));
                items.push(("Show QR Code", ShelfCtxAction::ShowQr));
            }
        } else if menu.is_link {
            items.push(("Open URL", ShelfCtxAction::LinkOpenUrl));
            items.push(("Copy Clean URL", ShelfCtxAction::LinkCopyCleanUrl));
            items.push(("Show QR Code", ShelfCtxAction::ShowQr));
            items.push(("Copy / Restore", ShelfCtxAction::ClipRestore));
        } else if menu.is_clip {
            items.push(("Copy / Restore", ShelfCtxAction::ClipRestore));
            items.push(("Quick Look", ShelfCtxAction::ClipQuickLook));
            items.push(("Show QR Code", ShelfCtxAction::ShowQr));
        } else {
            items.push(("Quick Look", ShelfCtxAction::FileQuickLook));
            if menu.is_transformable {
                items.push(("Open in Transform", ShelfCtxAction::FileOpenTransform));
            }
            items.push(("Copy Path", ShelfCtxAction::FileCopyPath));
            items.push(("Reveal in Explorer", ShelfCtxAction::FileReveal));
            items.push(("Show QR Code", ShelfCtxAction::ShowQr));
        }
        if !items.is_empty() {
            let ctx_t = app.shelf_ctx_menu_t.value.clamp(0.0, 1.0);
            let ctx_a = fade * ctx_t;
            let menu_w = 148.0_f32;
            let row_h = 26.0_f32;
            let menu_h = items.len() as f32 * row_h + 10.0;
            let local_x = cx + (menu.x - cx) / sc.max(0.5);
            let local_y = (menu.y - app.notch_top_y_dip) / sc.max(0.5);
            let mx = local_x.clamp(x + 4.0, (x + w - menu_w - 4.0).max(x + 4.0));
            let my = local_y.clamp(y + 4.0, (y + h - menu_h - 4.0).max(y + 4.0));
            if interactive {
                push_hit(app, cx, sc, x, y, w, h, UiAction::ShelfCtxClose);
            }
            let ctx_tx = scale_around_point(mx, my, lerp(0.95, 1.0, ctx_t))
                * notch_base_tx(app, cx, sc);
            dc.SetTransform(&ctx_tx);
            fill_rounded(
                dc,
                rect(mx - 2.0, my + 2.0, mx + menu_w + 2.0, my + menu_h + 6.0),
                12.0,
                rgba(0, 0, 0, 0.52 * ctx_a),
            );
            fill_rounded(
                dc,
                rect(mx, my, mx + menu_w, my + menu_h),
                11.0,
                rgba(18, 18, 20, 0.98 * ctx_a),
            );
            stroke_rounded(
                dc,
                rect(mx, my, mx + menu_w, my + menu_h),
                11.0,
                rgba(255, 255, 255, 0.10 * ctx_a),
                1.0,
            );
            for (i, &(label, act)) in items.iter().enumerate() {
                let ry = my + 5.0 + i as f32 * row_h;
                let rr = rect(mx + 4.0, ry, mx + menu_w - 4.0, ry + row_h - 2.0);
                let ui_act = UiAction::ShelfCtxInvoke(menu.target, act);
                let (ih, _) = app.control_anim(action_control_id(&ui_act));
                if ih > 0.04 {
                    fill_rounded(dc, rr, 7.0, rgba(255, 255, 255, 0.08 * ih * ctx_a));
                }
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    label,
                    rect(rr.left + 8.0, rr.top, rr.right - 8.0, rr.bottom),
                    rgba(244, 244, 248, 0.95 * ctx_a),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                if interactive && ctx_t > 0.35 {
                    push_hit(app, cx, sc, rr.left, rr.top, rr.right - rr.left, row_h - 2.0, ui_act);
                }
            }
            dc.SetTransform(&notch_base_tx(app, cx, sc));
        }
    }
    dc.PopAxisAlignedClip();
}

#[derive(Clone, Copy)]
pub(super) enum ShelfHoverIcon {
    Zoom,
    Folder,
    #[allow(dead_code)]
    Qr,
    Phone,
    WinShare,
    Ai,
    #[allow(dead_code)]
    Open,
    Pin(bool),
    Close,
    Transform,
    Copy,
    Ocr,
    Translate,
    Trash,
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_shelf_borderless_icon(
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    ix: f32,
    iy: f32,
    kind: ShelfHoverIcon,
    act: UiAction,
    accent_tint: bool,
    accent_rgb: (f32, f32, f32),
    alpha: f32,
    push_interactive: bool,
) {
    let (bh, _bp) = app.control_anim(action_control_id(&act));
    if bh > 0.04 {
        let glow_c = if matches!(kind, ShelfHoverIcon::Trash) {
            rgba(244, 63, 94, 0.28 * bh * alpha)
        } else if accent_tint {
            rgba_f(accent_rgb.0, accent_rgb.1, accent_rgb.2, 0.24 * bh * alpha)
        } else {
            rgba(255, 255, 255, 0.16 * bh * alpha)
        };
        paint_radial_glow(dc, ix, iy, 12.0, 12.0, glow_c);
    }
    let ic_col = if matches!(kind, ShelfHoverIcon::Trash) {
        rgba(252, 165, 165, lerp(0.70, 1.0, bh) * alpha)
    } else if accent_tint {
        rgba_f(
            lerp(accent_rgb.0, 1.0, bh * 0.35),
            lerp(accent_rgb.1, 1.0, bh * 0.35),
            lerp(accent_rgb.2, 1.0, bh * 0.35),
            lerp(0.86, 1.0, bh) * alpha,
        )
    } else {
        rgba(255, 255, 255, lerp(0.68, 1.0, bh) * alpha)
    };
    match kind {
        ShelfHoverIcon::Zoom => draw_vector_zoom(dc, ix, iy, ic_col),
        ShelfHoverIcon::Folder => draw_vector_folder(dc, ix, iy, ic_col),
        ShelfHoverIcon::Qr => draw_vector_qr(dc, ix, iy, ic_col),
        ShelfHoverIcon::Phone => draw_vector_phone(dc, ix, iy, ic_col),
        ShelfHoverIcon::WinShare => draw_vector_win_share(dc, ix, iy, ic_col),
        ShelfHoverIcon::Ai => draw_vector_sparkle(dc, ix, iy, ic_col),
        ShelfHoverIcon::Open => draw_vector_ext_open(dc, ix, iy, ic_col),
        ShelfHoverIcon::Pin(pinned) => draw_vector_pin(dc, ix, iy, pinned, ic_col),
        ShelfHoverIcon::Close => draw_vector_close_x(dc, ix, iy, ic_col),
        ShelfHoverIcon::Transform => draw_vector_wand(dc, ix, iy, ic_col),
        ShelfHoverIcon::Copy => draw_vector_copy(dc, ix, iy, ic_col),
        ShelfHoverIcon::Ocr => draw_vector_ocr(dc, ix, iy, ic_col),
        ShelfHoverIcon::Translate => draw_vector_translate(dc, ix, iy, ic_col),
        ShelfHoverIcon::Trash => draw_vector_trash(dc, ix, iy, ic_col),
    }
    if push_interactive {
        push_hit(app, cx, sc, ix - 8.5, iy - 12.0, 17.0, 24.0, act);
    }
}

pub(super) unsafe fn draw_vector_phone(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    stroke_rounded(dc, rect(cx - 3.6, cy - 5.4, cx + 3.6, cy + 5.4), 1.4, color, 1.35);
    if let Some(b) = solid_brush(dc, color) {
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy + 3.4), radiusX: 0.9, radiusY: 0.9 }, &*b);
    }
}

pub(super) unsafe fn draw_vector_win_share(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx, cy + 1.0), Vector2::new(cx, cy - 5.0), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 2.6, cy - 2.4), Vector2::new(cx, cy - 5.0), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 2.6, cy - 2.4), Vector2::new(cx, cy - 5.0), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 4.4, cy + 1.5), Vector2::new(cx - 4.4, cy + 4.8), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 4.4, cy + 4.8), Vector2::new(cx + 4.4, cy + 4.8), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 4.4, cy + 4.8), Vector2::new(cx + 4.4, cy + 1.5), &*b, 1.35, None);
    }
}

pub(super) unsafe fn draw_vector_folder(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    // Minimalist rounded folder silhouette for Reveal in Explorer
    fill_rounded(dc, rect(cx - 5.4, cy - 4.4, cx - 0.6, cy - 2.0), 1.0, color);
    stroke_rounded(dc, rect(cx - 5.4, cy - 2.6, cx + 5.4, cy + 4.4), 1.4, color, 1.3);
}

pub(super) unsafe fn draw_vector_qr(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    stroke_rounded(dc, rect(cx - 5.2, cy - 5.2, cx - 1.0, cy - 1.0), 0.9, color, 1.2);
    stroke_rounded(dc, rect(cx + 1.0, cy - 5.2, cx + 5.2, cy - 1.0), 0.9, color, 1.2);
    stroke_rounded(dc, rect(cx - 5.2, cy + 1.0, cx - 1.0, cy + 5.2), 0.9, color, 1.2);
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.FillRectangle(&rect(cx + 1.2, cy + 1.2, cx + 3.0, cy + 3.0), &b);
        dc.FillRectangle(&rect(cx + 3.4, cy + 3.4, cx + 5.2, cy + 5.2), &b);
        dc.FillRectangle(&rect(cx + 1.2, cy + 3.6, cx + 2.8, cy + 5.2), &b);
    }
}

pub(super) unsafe fn draw_vector_ext_open(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 4.0), Vector2::new(cx + 4.0, cy - 4.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 0.5, cy - 4.0), Vector2::new(cx + 4.0, cy - 4.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 4.0, cy - 4.0), Vector2::new(cx + 4.0, cy + 0.5), &b, 1.35, None);
    }
}

pub(super) unsafe fn draw_vector_close_x(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx - 3.6, cy - 3.6), Vector2::new(cx + 3.6, cy + 3.6), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 3.6, cy - 3.6), Vector2::new(cx - 3.6, cy + 3.6), &b, 1.35, None);
    }
}

pub(super) unsafe fn draw_vector_translate(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        // Minimal glyph suggesting language swap (top bar + stem + curved cross)
        dc.DrawLine(Vector2::new(cx - 4.8, cy - 3.0), Vector2::new(cx + 4.8, cy - 3.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx, cy - 5.2), Vector2::new(cx, cy - 3.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 2.8, cy - 2.6), Vector2::new(cx + 2.2, cy + 3.4), &b, 1.25, None);
        dc.DrawLine(Vector2::new(cx + 2.8, cy - 2.6), Vector2::new(cx - 2.8, cy + 4.0), &b, 1.25, None);
        dc.DrawLine(Vector2::new(cx + 1.5, cy + 4.4), Vector2::new(cx + 4.6, cy + 4.4), &b, 1.25, None);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_shelf_notes_view(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    allow_hits: bool,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
) {
    use crate::app::NotesEditTarget;

    let gap = 10.0_f32;
    let left_w = ((w - gap) * 0.54).max(160.0);
    let right_w = (w - gap - left_w).max(140.0);
    let left_r = rect(x, y + 2.0, x + left_w, y + h - 4.0);
    let right_r = rect(left_r.right + gap, y + 2.0, x + w, y + h - 4.0);

    // Pure OLED #121214 borderless squircles for Tasks (left) and Scratchpad (right)
    fill_rounded(dc, left_r, 15.0, rgba(18, 18, 20, 0.98 * fade));
    fill_rounded(dc, right_r, 15.0, rgba(18, 18, 20, 0.98 * fade));

    // ---- LEFT COLUMN: Checklist / To-Do ----
    let lx = left_r.left + 12.0;
    let lw = left_w - 24.0;
    let hdr_y = left_r.top + 10.0;
    let pending_cnt = app.notes_doc.items.iter().filter(|i| !i.checked).count();
    let has_done = app.notes_doc.items.iter().any(|i| i.checked);
    let todo_hdr = if pending_cnt > 0 {
        format!("Tasks · {pending_cnt}")
    } else {
        "Tasks".to_string()
    };
    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        &todo_hdr,
        rect(lx, hdr_y, lx + lw - 66.0, hdr_y + 20.0),
        rgba(248, 250, 252, 0.95 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    if has_done {
        let (cdh, _) = app.control_anim(action_control_id(&UiAction::NotesClearDone));
        let clr_r = rect(lx + lw - 64.0, hdr_y + 1.0, lx + lw, hdr_y + 20.0);
        fill_rounded(dc, clr_r, 9.0, rgba(26, 26, 29, lerp(0.85, 1.0, cdh) * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Clear done",
            clr_r,
            rgba(252, 165, 165, lerp(0.75, 0.98, cdh) * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if allow_hits {
            push_hit(app, cx, sc, clr_r.left, clr_r.top, 64.0, 19.0, UiAction::NotesClearDone);
        }
    }

    // Inline Add bar (#1A1A1D borderless squircle)
    let add_y = hdr_y + 24.0;
    let add_h = 26.0;
    let editing_todo = app.notes_edit_target == NotesEditTarget::TodoAdd
        && app.focused_field == FocusedField::NotificationReply;
    let add_btn_w = if editing_todo { 44.0 } else { 0.0 };
    let input_r = rect(lx, add_y, lx + lw - if editing_todo { add_btn_w + 6.0 } else { 0.0 }, add_y + add_h);
    fill_rounded(
        dc,
        input_r,
        10.0,
        if editing_todo {
            rgba(26, 26, 29, 0.98 * fade)
        } else {
            rgba(26, 26, 29, 0.78 * fade)
        },
    );
    let add_label = if editing_todo {
        if app.notif_reply_text.is_empty() {
            "Type task & press Enter…|".to_string()
        } else {
            format!("{}|", app.notif_reply_text)
        }
    } else {
        "+ Add a task…".to_string()
    };
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &add_label,
        rect(input_r.left + 10.0, input_r.top, input_r.right - 10.0, input_r.bottom),
        if editing_todo && !app.notif_reply_text.is_empty() {
            rgba(248, 250, 252, 0.96 * fade)
        } else {
            rgba(255, 255, 255, 0.46 * fade)
        },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    if allow_hits {
        push_hit(
            app,
            cx,
            sc,
            input_r.left,
            input_r.top,
            input_r.right - input_r.left,
            add_h,
            UiAction::NotesFocusTodoInput,
        );
    }
    if editing_todo {
        let save_r = rect(input_r.right + 6.0, add_y, lx + lw, add_y + add_h);
        fill_rounded(dc, save_r, 10.0, rgba_f(acc_r, acc_g, acc_b, 0.30 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Add",
            save_r,
            rgba(248, 250, 252, 0.96 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if allow_hits {
            push_hit(app, cx, sc, save_r.left, save_r.top, add_btn_w, add_h, UiAction::NotesSaveDraft);
        }
    }

    // Checklist items viewport
    let list_top = add_y + add_h + 8.0;
    let list_bot = left_r.bottom - 10.0;
    let list_h = (list_bot - list_top).max(20.0);
    if allow_hits {
        app.shelf_scroll_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            left_r.left,
            list_top,
            left_r.right,
            list_bot,
        ));
    }
    let row_h = 26.0_f32;
    let row_gap = 4.0_f32;
    let total_h = if app.notes_doc.items.is_empty() {
        0.0
    } else {
        app.notes_doc.items.len() as f32 * (row_h + row_gap) - row_gap
    };
    app.shelf_max_scroll = (total_h - list_h).max(0.0);
    app.shelf_scroll = app.shelf_scroll.clamp(0.0, app.shelf_max_scroll);

    let clip_r = rect(left_r.left + 4.0, list_top, left_r.right - 4.0, list_bot);
    dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    if app.notes_doc.items.is_empty() {
        draw_empty_state(
            gpu,
            dc,
            rect(lx, list_top, lx + lw, list_bot),
            EmptyStateKind::ShelfNotes,
            "No Tasks Yet",
            "Add checklist items here or sync from Phone.",
            (acc_r, acc_g, acc_b),
            fade,
        );
    } else {
        let items_clone = app.notes_doc.items.clone();
        for (idx, item) in items_clone.iter().enumerate() {
            let ry = list_top + idx as f32 * (row_h + row_gap) - app.shelf_scroll;
            if ry + row_h < list_top - 4.0 || ry > list_bot + 4.0 {
                continue;
            }
            let row_r = rect(lx, ry, lx + lw, ry + row_h);
            let tog_act = UiAction::NotesToggleItem(item.id.clone());
            let del_act = UiAction::NotesDeleteItem(item.id.clone());
            let (th, _) = app.control_anim(action_control_id(&tog_act));
            let (dh, _) = app.control_anim(action_control_id(&del_act));
            if th > 0.04 || dh > 0.04 {
                fill_rounded(dc, row_r, 9.0, rgba(26, 26, 29, 0.90 * th.max(dh) * fade));
            }
            let dot_r = rect(row_r.left + 5.0, ry + 6.0, row_r.left + 19.0, ry + 20.0);
            fill_rounded(
                dc,
                dot_r,
                7.0,
                if item.checked {
                    rgba(52, 211, 153, 0.92 * fade)
                } else {
                    rgba(26, 26, 29, fade)
                },
            );
            if item.checked {
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    "✓",
                    dot_r,
                    rgba(0, 0, 0, 0.95 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
            }
            draw_text_bidi_auto(
                dc,
                &gpu.styles.caption,
                &item.text,
                rect(row_r.left + 26.0, ry, row_r.right - 24.0, ry + row_h),
                if item.checked {
                    rgba(255, 255, 255, 0.42 * fade)
                } else {
                    rgba(248, 250, 252, 0.92 * fade)
                },
                true,
            );
            let del_r = rect(row_r.right - 22.0, ry + 3.0, row_r.right - 2.0, ry + row_h - 3.0);
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "×",
                del_r,
                rgba(248, 113, 113, lerp(0.32, 0.95, dh) * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if allow_hits {
                push_hit(
                    app,
                    cx,
                    sc,
                    row_r.left,
                    ry,
                    (row_r.right - row_r.left - 24.0).max(20.0),
                    row_h,
                    tog_act,
                );
                push_hit(app, cx, sc, del_r.left, ry, 22.0, row_h, del_act);
            }
        }
    }
    if app.shelf_max_scroll > 1.0 && list_h > 20.0 {
        draw_oled_scrollbar(
            dc,
            app,
            cx,
            sc,
            OledScrollId::ShelfList,
            left_r.right - 2.0,
            list_top + 4.0,
            list_bot - 4.0,
            app.shelf_scroll,
            app.shelf_max_scroll,
            list_h,
            fade,
            None,
        );
    }
    dc.PopAxisAlignedClip();

    // ---- RIGHT COLUMN: Quick Scratchpad ----
    let rx = right_r.left + 12.0;
    let rw = right_w - 24.0;
    let editing_note = app.notes_edit_target == NotesEditTarget::QuickNote
        && app.focused_field == FocusedField::NotificationReply;

    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        "Scratchpad",
        rect(rx, hdr_y, rx + rw - 92.0, hdr_y + 20.0),
        rgba(248, 250, 252, 0.95 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    if editing_note {
        let paste_r = rect(rx + rw - 90.0, hdr_y + 1.0, rx + rw - 46.0, hdr_y + 20.0);
        let save_r = rect(rx + rw - 42.0, hdr_y + 1.0, rx + rw, hdr_y + 20.0);
        fill_rounded(dc, paste_r, 9.0, rgba(26, 26, 29, 0.95 * fade));
        fill_rounded(dc, save_r, 9.0, rgba_f(acc_r, acc_g, acc_b, 0.30 * fade));
        draw_text_aligned(dc, &gpu.styles.caption, "Paste", paste_r, rgba(226, 232, 240, 0.92 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        draw_text_aligned(dc, &gpu.styles.caption, "Save", save_r, rgba(248, 250, 252, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if allow_hits {
            push_hit(app, cx, sc, paste_r.left, paste_r.top, 44.0, 19.0, UiAction::NotesPasteDraft);
            push_hit(app, cx, sc, save_r.left, save_r.top, 42.0, 19.0, UiAction::NotesSaveDraft);
        }
    } else {
        let copy_r = rect(rx + rw - 88.0, hdr_y + 1.0, rx + rw - 44.0, hdr_y + 20.0);
        let edit_r = rect(rx + rw - 40.0, hdr_y + 1.0, rx + rw, hdr_y + 20.0);
        let (ch2, _) = app.control_anim(action_control_id(&UiAction::NotesCopyQuickNote));
        let (eh2, _) = app.control_anim(action_control_id(&UiAction::NotesFocusQuickNote));
        fill_rounded(dc, copy_r, 9.0, rgba(26, 26, 29, lerp(0.82, 1.0, ch2) * fade));
        fill_rounded(dc, edit_r, 9.0, rgba(26, 26, 29, lerp(0.82, 1.0, eh2) * fade));
        draw_text_aligned(dc, &gpu.styles.caption, "Copy", copy_r, rgba(226, 232, 240, 0.88 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        draw_text_aligned(dc, &gpu.styles.caption, "Edit", edit_r, rgba(125, 211, 252, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if allow_hits {
            push_hit(app, cx, sc, copy_r.left, copy_r.top, 44.0, 19.0, UiAction::NotesCopyQuickNote);
            push_hit(app, cx, sc, edit_r.left, edit_r.top, 40.0, 19.0, UiAction::NotesFocusQuickNote);
        }
    }

    let pad_r = rect(rx, add_y, rx + rw, list_bot);
    fill_rounded(
        dc,
        pad_r,
        12.0,
        if editing_note {
            rgba(26, 26, 29, 0.98 * fade)
        } else {
            rgba(26, 26, 29, 0.56 * fade)
        },
    );
    let pad_text_r = rect(pad_r.left + 10.0, pad_r.top + 8.0, pad_r.right - 10.0, pad_r.bottom - 8.0);
    let pad_txt = if editing_note {
        if app.notif_reply_text.is_empty() {
            "Type scratchpad note (Enter to save)…|".to_string()
        } else {
            format!("{}|", app.notif_reply_text)
        }
    } else if app.notes_doc.quick_note.trim().is_empty() {
        "Click to jot a quick note (syncs two-way with Phone)…".to_string()
    } else {
        app.notes_doc.quick_note.clone()
    };
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &pad_txt,
        pad_text_r,
        if editing_note || !app.notes_doc.quick_note.trim().is_empty() {
            rgba(241, 245, 249, 0.92 * fade)
        } else {
            rgba(255, 255, 255, 0.38 * fade)
        },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        false,
    );
    if allow_hits && !editing_note {
        push_hit(
            app,
            cx,
            sc,
            pad_r.left,
            pad_r.top,
            rw,
            (pad_r.bottom - pad_r.top).max(24.0),
            UiAction::NotesFocusQuickNote,
        );
    }
}

