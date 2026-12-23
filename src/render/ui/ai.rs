#![allow(unused_imports, dead_code)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D_RECT_F,
};
use windows_core::{Interface, IUnknown};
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
    action_control_id, get_tick_ms, AiSelectableBlock, AppState, CarouselPage, FocusedField,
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

// =================================================================================================
// Page 2: Frameless Ask Gemini AI (Streaming, Markdown, Code Copy, Arabic RTL, Models & History)
// =================================================================================================

pub(super) unsafe fn draw_page_ai(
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
    if app.config.subtle_dot_grid_enabled {
        draw_subtle_dot_grid(dc, x, y, w, h, fade);
    }
    let menus_open = app.ai_show_history_menu || app.ai_show_model_menu;
    let allow_ui_hits = interactive && app.lightbox_target.is_none() && !menus_open;

    // 1. Quiet Apple Intelligence / Spotlight Header: Model & Persona on left, [Chat | Live] center, utilities on right
    let hdr_m = tab_header_metrics(CarouselPage::Ai);
    let act_top = y + hdr_m.action_top_offset_dip;
    let act_bot = act_top + hdr_m.action_h_dip;
    let inner_l = x + 6.0;
    let inner_r = x + w - 6.0;
    let active_mode = app.ai_mode;
    let is_local_provider = active_mode == AiMode::Chat
        && !matches!(app.config.ai_provider, crate::config::AiProvider::GeminiCloud);
    let active_model_id = match active_mode {
        AiMode::Chat => match app.config.ai_provider {
            crate::config::AiProvider::GeminiCloud => app.config.ai_model.as_str(),
            crate::config::AiProvider::OllamaLocal => {
                let m = app.config.local_ai_model.trim();
                if m.is_empty() { "Ollama" } else { m }
            }
            crate::config::AiProvider::LmStudioLocal => {
                let m = app.config.local_ai_model.trim();
                if m.is_empty() { "LM Studio" } else { m }
            }
        },
        AiMode::Live => app.config.ai_live_model.as_str(),
    };
    let mod_lbl = format!("{} ⌄", shorten_model_name(active_model_id));
    let dot_pad = if is_local_provider { 12.0 } else { 0.0 };
    let mod_w = (mod_lbl.chars().count() as f32 * 5.6 + 12.0 + dot_pad).clamp(74.0, 132.0);
    let mod_r = rect(inner_l, act_top, inner_l + mod_w, act_bot);
    let (mh_a, _) = app.control_anim(action_control_id(&UiAction::AiToggleModelMenu));
    if app.ai_show_model_menu || mh_a > 0.04 {
        fill_rounded(
            dc,
            mod_r,
            11.0,
            rgba(26, 26, 29, if app.ai_show_model_menu { 0.96 } else { 0.72 * mh_a } * fade),
        );
    }
    if is_local_provider {
        fill_rounded(
            dc,
            rect(mod_r.left + 6.0, act_top + 8.0, mod_r.left + 12.0, act_top + 14.0),
            3.0,
            rgba(52, 211, 153, 0.96 * fade),
        );
    }
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        &mod_lbl,
        rect(mod_r.left + dot_pad, mod_r.top, mod_r.right, mod_r.bottom),
        rgba(255, 255, 255, lerp(0.76, 0.96, mh_a) * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    if interactive && app.lightbox_target.is_none() {
        push_hit(app, cx, sc, mod_r.left, mod_r.top, mod_w, hdr_m.action_h_dip, UiAction::AiToggleModelMenu);
    }

    // Centered 2-segment OLED mode switcher: Chat · Live
    let sw_w = 112.0_f32;
    let sw_l = (x + (w - sw_w) * 0.5).max(mod_r.right + 8.0);
    let sw_r_box = rect(sw_l, act_top, sw_l + sw_w, act_bot);
    let live_dot = if app.live_state.active {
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
        sw_r_box,
        app.seg_ai_mode_t.value,
        &[
            (AiMode::ALL[0].label(), UiAction::AiSetMode(AiMode::ALL[0])),
            (AiMode::ALL[1].label(), UiAction::AiSetMode(AiMode::ALL[1])),
        ],
        None,
        live_dot,
        fade,
        allow_ui_hits,
    );

    // Quiet right utility icons in Chat & Live modes: [Copy] [History] [+ New]
    let base_tx = notch_base_tx(app, cx, sc);
    let plus_cx = inner_r - 12.0;
    let plus_cy = y + hdr_m.height_dip * 0.5;
    let hist_cx = plus_cx - 26.0;
    if active_mode == AiMode::Chat {
        let (hh_a, hp_a) = app.control_anim(action_control_id(&UiAction::AiToggleHistoryMenu));
        dc.SetTransform(&(scale_around_point(hist_cx, plus_cy, button_tactile_scale(hh_a, hp_a)) * base_tx));
        draw_vector_history(
            dc,
            hist_cx,
            plus_cy,
            rgba(255, 255, 255, if app.ai_show_history_menu { 0.98 } else { lerp(0.56, 0.92, hh_a) } * fade),
        );
        dc.SetTransform(&base_tx);
        if interactive && app.lightbox_target.is_none() {
            push_hit(app, cx, sc, hist_cx - 12.0, act_top, 24.0, hdr_m.action_h_dip, UiAction::AiToggleHistoryMenu);
        }

        if !app.ai_history.is_empty() {
            let (nwh, nwp) = app.control_anim(action_control_id(&UiAction::AiNewChat));
            dc.SetTransform(&(scale_around_point(plus_cx, plus_cy, button_tactile_scale(nwh, nwp)) * base_tx));
            draw_vector_plus(dc, plus_cx, plus_cy, rgba(255, 255, 255, lerp(0.58, 0.96, nwh) * fade));
            dc.SetTransform(&base_tx);
            if allow_ui_hits {
                push_hit(app, cx, sc, plus_cx - 12.0, act_top, 24.0, hdr_m.action_h_dip, UiAction::AiNewChat);
            }

            let cp_r = rect(hist_cx - 52.0, act_top, hist_cx - 16.0, act_bot);
            let (cph, cpp) = app.control_anim(action_control_id(&UiAction::AiCopyResponse));
            dc.SetTransform(&(scale_around_point((cp_r.left + cp_r.right) * 0.5, plus_cy, button_tactile_scale(cph, cpp)) * base_tx));
            draw_text_aligned(dc, &gpu.styles.caption, "Copy", cp_r, rgba(255, 255, 255, lerp(0.48, 0.88, cph) * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            dc.SetTransform(&base_tx);
            if allow_ui_hits {
                push_hit(app, cx, sc, cp_r.left, cp_r.top, 36.0, hdr_m.action_h_dip, UiAction::AiCopyResponse);
            }
        }
    }

    // Sub-tab upward entrance (Chat | Live) with zero-dead-frame crossfade
    let sub_t = smooth_step(0.0, 1.0, app.expanded_sub_trans_t.value.clamp(0.0, 1.0));
    let sub_dy = (1.0 - sub_t) * 12.0;
    let body_fade = if sub_t < 0.99 { fade * lerp(0.18, 1.0, sub_t) } else { fade };

    // Dispatch Live Screen Share + Voice mode
    if active_mode == AiMode::Live {
        draw_ai_live_panel(gpu, dc, app, cx, sc, x, y + sub_dy, w, h, body_fade, allow_ui_hits, (acc_r, acc_g, acc_b));
        draw_ai_model_popover(gpu, dc, app, cx, sc, x, y, w, h, fade, interactive, (acc_r, acc_g, acc_b));
        return;
    }

    let fade = body_fade;
    // Compute Bottom Composer Stack (Auto-growing Multiline Capsule + optional attachments + optional Cancel Edit banner)
    let has_atts = !app.ai_attachments.is_empty();
    let has_img_att = app.ai_attachments.iter().any(|a| a.kind == crate::widgets::gemini::AttachmentKind::Image);
    let annot_open = has_img_att && app.ai_snip_annotate_open;
    let annot_panel_h = if annot_open { 92.0 } else { 0.0 };
    let img_tools_h = if has_img_att { 22.0 } else { 0.0 };
    if allow_ui_hits && !annot_open {
        app.ai_snip_canvas_rect = None;
    }
    let is_editing = app.ai_editing_idx.is_some();
    let mic_w_est = if app.voice_visual.active { 62.0 } else { 24.0 };
    let est_edit_w = ((inner_r - 36.0 - mic_w_est - 8.0) - (inner_l + 140.0)).max(80.0);
    let cap_h = compute_ai_editor_height(gpu, app, est_edit_w);
    let inp_y = y + h - cap_h - 2.0 + sub_dy;
    let mid_y = inp_y - 24.0;
    let att_y = inp_y - 26.0;
    let img_tools_y = att_y - img_tools_h;
    let annot_box_y = img_tools_y - annot_panel_h - if annot_open { 4.0 } else { 0.0 };
    let stack_top_y = if annot_open {
        annot_box_y
    } else if has_img_att {
        img_tools_y
    } else if has_atts {
        att_y
    } else {
        inp_y
    };
    let edit_bar_y = stack_top_y - 24.0;
    let chat_top = y + 26.0 + sub_dy;
    let chat_bot = if is_editing {
        edit_bar_y - 4.0
    } else if has_atts {
        stack_top_y - 4.0
    } else {
        inp_y - 6.0
    };

    if is_editing {
        let ed_r = rect(inner_l, edit_bar_y, inner_r, edit_bar_y + 20.0);
        fill_rounded(dc, ed_r, 8.0, rgba_f(acc_r, acc_g, acc_b, 0.14 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Editing previous message · Enter to resend or Esc to cancel",
            rect(ed_r.left + 8.0, ed_r.top, ed_r.right - 66.0, ed_r.bottom),
            rgba(255, 255, 255, 0.88 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        let c_r = rect(ed_r.right - 60.0, ed_r.top + 2.0, ed_r.right - 4.0, ed_r.bottom - 2.0);
        let (ch, _) = app.control_anim(action_control_id(&UiAction::AiCancelEdit));
        fill_rounded(dc, c_r, 6.0, rgba(255, 255, 255, lerp(0.12, 0.24, ch) * fade));
        draw_text_aligned(dc, &gpu.styles.caption, "Cancel", c_r, rgba(255, 255, 255, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if allow_ui_hits {
            push_hit(app, cx, sc, c_r.left, c_r.top, 56.0, 16.0, UiAction::AiCancelEdit);
        }
    }

    // 2. Frameless Airy Chat Canvas (maintains strict scroll isolation inside margins with zero boxed chrome)
    let min_chat_h = if annot_open { 8.0 } else { 72.0 };
    let chat_r = rect(inner_l, chat_top, inner_r, chat_bot.max(chat_top + min_chat_h));
    if app.drag_hover {
        stroke_rounded_style(dc, chat_r, 12.0, rgba(147, 197, 253, 0.36 * fade), 1.1, gpu.dashed_stroke.as_ref());
    }
    if allow_ui_hits {
        app.ai_scroll_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            chat_r.left,
            chat_r.top,
            chat_r.right,
            chat_r.bottom,
        ));
    }

    let body_r = rect(chat_r.left + 6.0, chat_r.top + 4.0, chat_r.right - 6.0, chat_r.bottom - 4.0);
    let body_w = (body_r.right - body_r.left).max(120.0);
    if allow_ui_hits {
        app.ai_selectable_blocks.clear();
    }

    if app.ai_history.is_empty() {
        app.ai_max_scroll = 0.0;
        if annot_open || (chat_r.bottom - chat_r.top) < 52.0 {
            // Keep inline annotation canvas completely unobstructed by empty-state copy
        } else if app.api_key.is_empty() {
            draw_text_aligned(
                dc,
                &gpu.styles.title,
                "Ask Gemini",
                rect(body_r.left, body_r.top + 8.0, body_r.right, body_r.top + 32.0),
                rgba(255, 255, 255, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.body,
                "Add your Gemini API key in Settings to ask questions with Web Search, Snip, OCR, any file, or voice.",
                rect(body_r.left, body_r.top + 36.0, body_r.right, body_r.bottom - 38.0),
                rgba(255, 255, 255, 0.56 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
            );
            let cta = rect(body_r.left, body_r.bottom - 34.0, body_r.left + 168.0, body_r.bottom - 6.0);
            fill_rounded(dc, cta, 14.0, rgba(255, 255, 255, 0.14 * fade));
            draw_text_aligned(dc, &gpu.styles.small, "Configure API Key", cta, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if allow_ui_hits {
                push_hit(app, cx, sc, cta.left, cta.top, 168.0, 28.0, UiAction::OpenSettingsSection(SettingsSection::AiPhoneMascot));
            }
        } else {
            draw_text_aligned(
                dc,
                &gpu.styles.body,
                &format!(
                    "{} ready  ·  Ask anything, drop PDF/code/media, or press {} to Snip.",
                    shorten_model_name(&app.config.ai_model),
                    app.config.snip_hotkey.display_string(),
                ),
                rect(body_r.left, body_r.top + 16.0, body_r.right, body_r.bottom - 10.0),
                rgba(255, 255, 255, 0.50 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
            );
        }
    } else {
        // Measure conversation stream accurately without cloning AiTurn history
        let last_turn_idx = app.ai_history.len().saturating_sub(1);
        let mut total_h = 2.0_f32;
        let mut block_idx_global = 0usize;
        struct TurnRender {
            prompt_line: String,
            p_rtl: bool,
            parsed_resp: Option<Result<Vec<MdBlock>, String>>,
            footer_meta: String,
            has_footer: bool,
        }
        let mut turn_layouts: Vec<TurnRender> = Vec::with_capacity(app.ai_history.len());

        for (ti, t) in app.ai_history.iter().enumerate() {
            let mut prefix = String::new();
            if !t.attachment_labels.is_empty() {
                prefix.push_str(&format!("[{}] ", t.attachment_labels.join(" · ")));
            } else if t.has_image {
                prefix.push_str("[Image] ");
            }
            if t.has_voice {
                prefix.push_str("[Voice] ");
            }
            let prompt_line = format!("You: {prefix}{}", t.prompt);
            let p_rtl = contains_arabic_rtl(&t.prompt);
            total_h += measure_wrapped_height(gpu, &gpu.styles.small, &prompt_line, body_w - 50.0) + 12.0;

            let parsed_resp = match &t.response {
                Some(Ok(ans)) => {
                    let mut blocks = parse_markdown_blocks(ans);
                    for b in &mut blocks {
                        if let MdBlock::Code { block_idx, .. } = b {
                            *block_idx = block_idx_global;
                            block_idx_global += 1;
                        }
                    }
                    Some(Ok(blocks))
                }
                Some(Err(e)) => Some(Err(e.clone())),
                None => None,
            };

            match &parsed_resp {
                Some(Ok(blocks)) if !blocks.is_empty() => {
                    for blk in blocks {
                        total_h += measure_md_block_height(gpu, blk, body_w);
                    }
                    total_h += 4.0;
                }
                Some(Ok(_)) => total_h += 24.0,
                Some(Err(err_txt)) => {
                    total_h += measure_wrapped_height(gpu, &gpu.styles.body, err_txt, body_w) + 8.0;
                }
                None => total_h += 24.0,
            }

            let is_last = ti == last_turn_idx;
            let has_footer = t.response.is_some() && !(is_last && app.ai_busy);
            if has_footer {
                total_h += 24.0;
            } else if is_last && app.ai_busy {
                total_h += 14.0;
            }

            let mut meta_parts: Vec<String> = Vec::new();
            if let Some(orig) = &t.fallback_from {
                meta_parts.push(format!(
                    "{} (fallback from {})",
                    shorten_model_name(&t.model_used),
                    shorten_model_name(orig)
                ));
            } else if !t.model_used.is_empty() {
                meta_parts.push(shorten_model_name(&t.model_used));
            }
            if let Some(ms) = t.latency_ms {
                meta_parts.push(format!("{:.1}s", ms as f32 / 1000.0));
            }
            match (t.input_tokens, t.output_tokens) {
                (Some(inp), Some(out)) => meta_parts.push(format!("{inp}/{out} tok")),
                (None, Some(out)) => meta_parts.push(format!("{out} tok")),
                _ => {}
            }
            if t.web_grounded {
                if !t.sources.is_empty() {
                    meta_parts.push(format!("Web ({})", t.sources.len()));
                } else {
                    meta_parts.push("Web".into());
                }
            }
            turn_layouts.push(TurnRender {
                prompt_line,
                p_rtl,
                parsed_resp,
                footer_meta: meta_parts.join(" · "),
                has_footer,
            });
        }

        let view_h = (body_r.bottom - body_r.top).max(40.0);
        app.ai_max_scroll = (total_h - view_h).max(0.0);
        if app.ai_pin_to_bottom {
            app.ai_scroll = app.ai_max_scroll;
        } else {
            app.ai_scroll = app.ai_scroll.clamp(0.0, app.ai_max_scroll);
        }

        if app.ai_max_scroll > 2.0 {
            let mask = create_vertical_fade_mask(dc, body_r.top, body_r.bottom, 0.08);
            let mut lp = D2D1_LAYER_PARAMETERS1 {
                contentBounds: body_r,
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(mask.map(|b| b.into())),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&lp, None);
            std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
        } else {
            dc.PushAxisAlignedClip(&body_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }

        let mut cur_y = body_r.top - app.ai_scroll - app.ai_scroll_overscroll;
        for (ti, tr) in turn_layouts.into_iter().enumerate() {
            let ph_est = measure_wrapped_height(gpu, &gpu.styles.small, &tr.prompt_line, body_w - 50.0);
            let prompt_box_h = ph_est + 8.0;
            if cur_y + prompt_box_h >= body_r.top - 10.0 && cur_y <= body_r.bottom + 10.0 {
                fill_rounded(
                    dc,
                    rect(body_r.left, cur_y, body_r.left + body_w, cur_y + prompt_box_h),
                    8.0,
                    rgba(255, 255, 255, 0.065 * fade),
                );
                draw_wrapped_text_rtl(
                    dc,
                    &gpu.styles.small,
                    &tr.prompt_line,
                    rect(
                        body_r.left + 8.0,
                        cur_y + 4.0,
                        body_r.left + body_w - 42.0,
                        cur_y + prompt_box_h,
                    ),
                    rgba(255, 255, 255, 0.78 * fade),
                    tr.p_rtl,
                );
                // Edit Turn action pill inside user bubble
                let ed_act = UiAction::AiEditTurn(ti);
                let (eh, _) = app.control_anim(action_control_id(&ed_act));
                let ed_r = rect(body_r.left + body_w - 38.0, cur_y + 3.0, body_r.left + body_w - 4.0, cur_y + 19.0);
                fill_rounded(dc, ed_r, 6.0, rgba(255, 255, 255, lerp(0.05, 0.16, eh) * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Edit", ed_r, rgba(255, 255, 255, lerp(0.55, 0.94, eh) * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if allow_ui_hits && cur_y + 19.0 >= body_r.top && cur_y <= body_r.bottom {
                    push_hit(app, cx, sc, ed_r.left, ed_r.top, 34.0, 16.0, ed_act);
                }
            }
            cur_y += prompt_box_h + 4.0;

            let is_last = ti == last_turn_idx;
            match tr.parsed_resp {
                Some(Ok(blocks)) if !blocks.is_empty() => {
                    for blk in blocks {
                        let bh = measure_md_block_height(gpu, &blk, body_w);
                        if cur_y + bh >= body_r.top - 12.0 && cur_y <= body_r.bottom + 12.0 {
                            draw_md_block(
                                gpu,
                                dc,
                                app,
                                cx,
                                sc,
                                ti,
                                body_r.left,
                                cur_y,
                                body_w,
                                &blk,
                                body_r.top,
                                body_r.bottom,
                                fade,
                                acc_r,
                                acc_g,
                                acc_b,
                                allow_ui_hits,
                            );
                        }
                        cur_y += bh;
                    }
                    if is_last && app.ai_busy {
                        let pulse = if app.config.motion_preset == MotionPreset::ReducedMotion {
                            0.85
                        } else {
                            0.4 + 0.55 * (app.spinner_radians * 1.4).sin().abs()
                        };
                        draw_text_aligned(
                            dc,
                            &gpu.styles.small,
                            "▍ streaming",
                            rect(body_r.left, cur_y - 2.0, body_r.left + 120.0, cur_y + 14.0),
                            rgba_f(acc_r, acc_g, acc_b, pulse * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                        cur_y += 14.0;
                    } else {
                        cur_y += 4.0;
                    }
                }
                Some(Ok(_)) | None => {
                    if cur_y + 44.0 >= body_r.top && cur_y <= body_r.bottom {
                        let widths = [0.88_f32, 0.74_f32, 0.52_f32];
                        for (i, wf) in widths.iter().enumerate() {
                            let sy = cur_y + i as f32 * 13.0;
                            let sw = (body_w * *wf).max(40.0);
                            draw_oled_shimmer_rect(
                                dc,
                                rect(body_r.left + 2.0, sy, body_r.left + 2.0 + sw, sy + 9.0),
                                4.5,
                                app.phase_radians as f32 + i as f32 * 0.45,
                                fade,
                            );
                        }
                    }
                    cur_y += 44.0;
                }
                Some(Err(err_txt)) => {
                    let eh = measure_wrapped_height(gpu, &gpu.styles.body, &err_txt, body_w);
                    if cur_y + eh >= body_r.top && cur_y <= body_r.bottom {
                        draw_wrapped_text_rtl(
                            dc,
                            &gpu.styles.body,
                            &err_txt,
                            rect(body_r.left + 2.0, cur_y, body_r.left + body_w, cur_y + eh + 6.0),
                            rgba(252, 165, 165, fade),
                            contains_arabic_rtl(&err_txt),
                        );
                    }
                    cur_y += eh + 8.0;
                }
            }

            // Per-turn Speed / Tokens Metadata Footer + Read Aloud (TTS) / Copy / Regen buttons
            if tr.has_footer {
                if cur_y + 18.0 >= body_r.top && cur_y <= body_r.bottom {
                    let is_this_tts = app.tts_state.turn_idx == Some(ti);
                    let tts_active_bars = is_this_tts && app.tts_state.playing && !app.tts_state.paused;
                    let right_controls_w = if is_this_tts && (app.tts_state.playing || app.tts_state.loading) {
                        162.0
                    } else {
                        136.0
                    };
                    if !tr.footer_meta.is_empty() {
                        draw_text_aligned(
                            dc,
                            &gpu.styles.caption,
                            &tr.footer_meta,
                            rect(body_r.left, cur_y, body_r.left + body_w - right_controls_w, cur_y + 18.0),
                            rgba(255, 255, 255, 0.42 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                    }

                    // Speaker / Read Aloud button with live animated equalizer bars
                    let spk_act = UiAction::AiSpeakTurn(ti);
                    let (sh, _) = app.control_anim(action_control_id(&spk_act));
                    let spk_w = if is_this_tts && app.tts_state.loading { 54.0 } else { 36.0 };
                    let spk_x = body_r.left + body_w - 94.0 - spk_w;
                    let spk_r = rect(spk_x, cur_y + 1.0, spk_x + spk_w, cur_y + 17.0);
                    fill_rounded(
                        dc,
                        spk_r,
                        6.0,
                        if is_this_tts {
                            rgba_f(acc_r, acc_g, acc_b, lerp(0.22, 0.34, sh) * fade)
                        } else {
                            rgba(255, 255, 255, lerp(0.05, 0.16, sh) * fade)
                        },
                    );
                    if is_this_tts && app.tts_state.loading {
                        draw_text_aligned(dc, &gpu.styles.caption, "...", spk_r, rgba(255, 255, 255, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    } else if is_this_tts && (app.tts_state.playing || app.tts_state.paused) {
                        let bars = app.tts_state.bars;
                        for (bi, &val) in bars.iter().enumerate() {
                            let bh = if tts_active_bars { (2.5 + val * 8.5).min(11.0) } else { 3.0 };
                            let bx = spk_x + 7.0 + bi as f32 * 4.0;
                            let by = cur_y + 9.0 - bh * 0.5;
                            fill_rounded(dc, rect(bx, by, bx + 2.2, by + bh), 1.0, rgba(255, 255, 255, fade));
                        }
                        if app.tts_state.paused {
                            draw_vector_play(dc, spk_x + 29.0, cur_y + 9.0, rgba(255, 255, 255, fade));
                        } else {
                            draw_vector_pause(dc, spk_x + 29.0, cur_y + 9.0, rgba(255, 255, 255, fade));
                        }
                    } else {
                        draw_vector_speaker(dc, spk_x + spk_w * 0.5, cur_y + 9.0, false, rgba(255, 255, 255, lerp(0.62, 0.96, sh) * fade));
                    }
                    if allow_ui_hits {
                        push_hit(app, cx, sc, spk_x, cur_y + 1.0, spk_w, 16.0, spk_act);
                    }

                    if is_this_tts && (app.tts_state.playing || app.tts_state.loading) {
                        let stp_x = spk_x - 24.0;
                        let stp_r = rect(stp_x, cur_y + 1.0, stp_x + 20.0, cur_y + 17.0);
                        fill_rounded(dc, stp_r, 6.0, rgba(244, 63, 94, 0.30 * fade));
                        fill_rounded(dc, rect(stp_x + 7.0, cur_y + 6.0, stp_x + 13.0, cur_y + 12.0), 1.0, rgba(254, 205, 211, fade));
                        if allow_ui_hits {
                            push_hit(app, cx, sc, stp_x, cur_y + 1.0, 20.0, 16.0, UiAction::AiStopSpeak);
                        }
                    }

                    for (fx, fw, flbl, fact) in [
                        (body_r.left + body_w - 90.0, 38.0, "Copy", UiAction::AiCopyTurn(ti)),
                        (body_r.left + body_w - 48.0, 48.0, "↻ Regen", UiAction::AiRegenerateTurn(ti)),
                    ] {
                        let (fh, _) = app.control_anim(action_control_id(&fact));
                        let fr = rect(fx, cur_y + 1.0, fx + fw, cur_y + 17.0);
                        fill_rounded(dc, fr, 6.0, rgba(255, 255, 255, lerp(0.05, 0.16, fh) * fade));
                        draw_text_aligned(dc, &gpu.styles.caption, flbl, fr, rgba(255, 255, 255, lerp(0.58, 0.94, fh) * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        if allow_ui_hits {
                            push_hit(app, cx, sc, fx, cur_y + 1.0, fw, 16.0, fact);
                        }
                    }
                }
                cur_y += 24.0;
            }
        }

        if app.ai_max_scroll > 2.0 {
            dc.PopLayer();
            draw_oled_scrollbar(
                dc,
                app,
                cx,
                sc,
                OledScrollId::AiChat,
                chat_r.right - 2.0,
                chat_r.top + 8.0,
                chat_r.bottom - 8.0,
                app.ai_scroll,
                app.ai_max_scroll,
                view_h,
                fade,
                Some((acc_r, acc_g, acc_b)),
            );
        } else {
            dc.PopAxisAlignedClip();
        }
    }

    // 4. Optional Removable Attachment Chips Row (Images, PDF, DOCX, TXT/Code, Audio, Video)
    if has_atts {
        let mut chip_x = inner_l;
        let shown_len = app.ai_attachments.len();
        for ai in 0..shown_len {
            let (att_id, att_kind, att_label, att_mime) = {
                let att = &app.ai_attachments[ai];
                (att.id, att.kind, att.label.clone(), att.mime_type.clone())
            };
            let cw = (att_label.chars().count() as f32 * 5.6 + 46.0).clamp(74.0, 150.0);
            if chip_x + cw > inner_r - 24.0 {
                let rem = shown_len.saturating_sub(ai);
                let more_r = rect(chip_x, att_y, (chip_x + 34.0).min(inner_r), att_y + 22.0);
                fill_rounded(dc, more_r, 11.0, rgba(255, 255, 255, 0.10 * fade));
                draw_text_aligned(dc, &gpu.styles.caption, &format!("+{rem}"), more_r, rgba(255, 255, 255, 0.86 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                break;
            }
            let cr = rect(chip_x, att_y, chip_x + cw, att_y + 22.0);
            fill_rounded(dc, cr, 11.0, rgba(255, 255, 255, 0.11 * fade));
            if att_kind == crate::widgets::gemini::AttachmentKind::Image {
                if let Some(bmp) = gpu.get_or_load_attachment_thumb(att_id, &app.ai_attachments[ai].bytes) {
                    draw_rounded_bitmap(dc, &bmp, rect(chip_x + 3.0, att_y + 2.0, chip_x + 21.0, att_y + 20.0), 4.0, fade);
                } else {
                    fill_rounded(dc, rect(chip_x + 3.0, att_y + 2.0, chip_x + 21.0, att_y + 20.0), 4.0, rgba(255, 255, 255, 0.16 * fade));
                }
            } else {
                let is_docx = att_mime.contains("wordprocessingml") || att_label.to_ascii_lowercase().ends_with(".docx");
                let badge_col = match att_kind {
                    crate::widgets::gemini::AttachmentKind::Document if is_docx => rgba(59, 130, 246, 0.42 * fade),
                    crate::widgets::gemini::AttachmentKind::Document => rgba(239, 68, 68, 0.42 * fade),
                    crate::widgets::gemini::AttachmentKind::Audio => rgba(236, 72, 153, 0.42 * fade),
                    crate::widgets::gemini::AttachmentKind::Video => rgba(168, 85, 247, 0.42 * fade),
                    _ => rgba(148, 163, 184, 0.35 * fade),
                };
                let tag_lbl = if is_docx { "DOC" } else { att_kind.short_tag() };
                let br_tag = rect(chip_x + 3.0, att_y + 3.0, chip_x + 27.0, att_y + 19.0);
                fill_rounded(dc, br_tag, 6.0, badge_col);
                draw_text_aligned(dc, &gpu.styles.caption, tag_lbl, br_tag, rgba(255, 255, 255, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            }
            let lbl_start = if att_kind == crate::widgets::gemini::AttachmentKind::Image {
                chip_x + 24.0
            } else {
                chip_x + 30.0
            };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &att_label,
                rect(lbl_start, att_y, chip_x + cw - 18.0, att_y + 22.0),
                rgba(255, 255, 255, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "×",
                rect(chip_x + cw - 18.0, att_y, chip_x + cw - 2.0, att_y + 22.0),
                rgba(255, 255, 255, 0.85 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if allow_ui_hits {
                push_hit(app, cx, sc, chip_x + cw - 19.0, att_y, 19.0, 22.0, UiAction::AiRemoveAttachment(att_id));
            }
            chip_x += cw + 5.0;
        }
    }

    // 4b. Image Attachment Action Chips (Annotate / OCR / Translate) & Inline Snip Annotation Canvas
    if has_img_att {
        let chips: [(&str, bool, UiAction); 3] = [
            ("Annotate", annot_open, UiAction::AiToggleSnipAnnotate),
            ("Extract Text", false, UiAction::AiExtractImageOcr),
            ("Translate AR/EN", false, UiAction::AiTranslateImage),
        ];
        let mut tx = inner_l;
        for (lbl, active_chip, act) in chips {
            let tw = (lbl.chars().count() as f32 * 5.8 + 16.0).max(58.0);
            if tx + tw > inner_r {
                break;
            }
            let cr = rect(tx, img_tools_y + 1.0, tx + tw, img_tools_y + 19.0);
            let bg = if active_chip {
                rgba_f(acc_r, acc_g, acc_b, 0.30 * fade)
            } else {
                rgba(26, 26, 29, 0.94 * fade)
            };
            fill_rounded(dc, cr, 9.0, bg);
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                lbl,
                cr,
                rgba(244, 244, 245, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if allow_ui_hits {
                push_hit(app, cx, sc, cr.left, cr.top, tw, 18.0, act);
            }
            tx += tw + 5.0;
        }
        if !app.ai_snip_annotations.is_empty() && tx + 54.0 <= inner_r {
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &format!("{} mark(s)", app.ai_snip_annotations.len()),
                rect(tx + 2.0, img_tools_y + 1.0, inner_r, img_tools_y + 19.0),
                rgba(161, 161, 170, 0.85 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
    }

    if annot_open {
        let panel_r = rect(inner_l, annot_box_y, inner_r, annot_box_y + annot_panel_h);
        fill_rounded(dc, panel_r, 12.0, rgba(18, 18, 20, 0.96 * fade));
        let bar_y = annot_box_y + 4.0;
        let mut bx = inner_l + 6.0;
        let tools = [
            ("Red", crate::app::SnipAnnotTool::PenRed),
            ("Amber", crate::app::SnipAnnotTool::PenAmber),
            ("Mark", crate::app::SnipAnnotTool::Highlight),
            ("Arrow", crate::app::SnipAnnotTool::Arrow),
            ("Blur", crate::app::SnipAnnotTool::Blur),
        ];
        for (lbl, tool) in tools {
            let bw = (lbl.chars().count() as f32 * 5.8 + 14.0).max(34.0);
            let br = rect(bx, bar_y, bx + bw, bar_y + 17.0);
            let is_sel = app.ai_snip_tool == tool;
            fill_rounded(
                dc,
                br,
                8.5,
                if is_sel {
                    rgba_f(acc_r, acc_g, acc_b, 0.34 * fade)
                } else {
                    rgba(255, 255, 255, 0.08 * fade)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                lbl,
                br,
                rgba(255, 255, 255, 0.92 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if allow_ui_hits {
                push_hit(app, cx, sc, br.left, br.top, bw, 17.0, UiAction::AiSetSnipAnnotTool(tool));
            }
            bx += bw + 4.0;
        }
        let undo_r = rect(inner_r - 82.0, bar_y, inner_r - 45.0, bar_y + 17.0);
        let clr_r = rect(inner_r - 41.0, bar_y, inner_r - 6.0, bar_y + 17.0);
        fill_rounded(dc, undo_r, 8.5, rgba(255, 255, 255, 0.08 * fade));
        fill_rounded(dc, clr_r, 8.5, rgba(255, 255, 255, 0.08 * fade));
        draw_text_aligned(dc, &gpu.styles.caption, "Undo", undo_r, rgba(228, 228, 231, 0.9 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        draw_text_aligned(dc, &gpu.styles.caption, "Clear", clr_r, rgba(244, 114, 182, 0.9 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if allow_ui_hits {
            push_hit(app, cx, sc, undo_r.left, undo_r.top, 37.0, 17.0, UiAction::AiUndoSnipAnnot);
            push_hit(app, cx, sc, clr_r.left, clr_r.top, 35.0, 17.0, UiAction::AiClearSnipAnnots);
        }

        let slot = rect(inner_l + 6.0, bar_y + 20.0, inner_r - 6.0, annot_box_y + annot_panel_h - 4.0);
        fill_rounded(dc, slot, 8.0, rgba(6, 6, 8, 0.96 * fade));
        let mut draw_r = slot;
        if let Some(img_att) = app.ai_attachments.iter().rev().find(|a| a.kind == crate::widgets::gemini::AttachmentKind::Image) {
            if let Some(bmp) = gpu.get_or_load_attachment_thumb(img_att.id, &img_att.bytes) {
                let sz = bmp.GetSize();
                let sw = (slot.right - slot.left).max(1.0);
                let sh = (slot.bottom - slot.top).max(1.0);
                let aspect = if sz.height > 0.0 { sz.width / sz.height } else { sw / sh };
                let (dw, dh) = if sw / sh > aspect {
                    (sh * aspect, sh)
                } else {
                    (sw, sw / aspect.max(0.1))
                };
                let dl = slot.left + (sw - dw) * 0.5;
                let dt = slot.top + (sh - dh) * 0.5;
                draw_r = rect(dl, dt, dl + dw, dt + dh);
                draw_rounded_bitmap(dc, &bmp, draw_r, 6.0, fade);
            }
        }
        if allow_ui_hits {
            app.ai_snip_canvas_rect = Some(scale_bounds_dip(
                app.notch_top_y_dip,
                cx,
                sc,
                draw_r.left,
                draw_r.top,
                draw_r.right,
                draw_r.bottom,
            ));
        }
        let cw = (draw_r.right - draw_r.left).max(1.0);
        let ch = (draw_r.bottom - draw_r.top).max(1.0);
        for ann in &app.ai_snip_annotations {
            match ann {
                crate::app::SnipAnnotation::Freehand { tool, pts } => {
                    let (col, sw) = match tool {
                        crate::app::SnipAnnotTool::PenRed => (rgba(244, 63, 94, 0.96 * fade), 2.2),
                        crate::app::SnipAnnotTool::PenAmber => (rgba(245, 158, 11, 0.96 * fade), 2.2),
                        crate::app::SnipAnnotTool::Highlight => (rgba(250, 204, 21, 0.42 * fade), 7.5),
                        _ => (rgba(244, 63, 94, 0.96 * fade), 2.2),
                    };
                    if let Some(br) = solid_brush(dc, col) {
                        for pair in pts.windows(2) {
                            let p0 = Vector2::new(draw_r.left + pair[0].0 * cw, draw_r.top + pair[0].1 * ch);
                            let p1 = Vector2::new(draw_r.left + pair[1].0 * cw, draw_r.top + pair[1].1 * ch);
                            dc.DrawLine(p0, p1, &*br, sw, None);
                        }
                    }
                }
                crate::app::SnipAnnotation::Arrow { start, end } => {
                    let x0 = draw_r.left + start.0 * cw;
                    let y0 = draw_r.top + start.1 * ch;
                    let x1 = draw_r.left + end.0 * cw;
                    let y1 = draw_r.top + end.1 * ch;
                    if let Some(br) = solid_brush(dc, rgba(244, 63, 94, 0.96 * fade)) {
                        dc.DrawLine(Vector2::new(x0, y0), Vector2::new(x1, y1), &*br, 2.2, None);
                        let ang = (y1 - y0).atan2(x1 - x0);
                        let hl = 8.0_f32;
                        for delta in [-0.45_f32, 0.45_f32] {
                            let hx = x1 - hl * (ang + delta).cos();
                            let hy = y1 - hl * (ang + delta).sin();
                            dc.DrawLine(Vector2::new(x1, y1), Vector2::new(hx, hy), &*br, 2.2, None);
                        }
                    }
                }
                crate::app::SnipAnnotation::BlurBox { x0, y0, x1, y1 } => {
                    let bx0 = draw_r.left + x0.min(*x1) * cw;
                    let bx1 = draw_r.left + x0.max(*x1) * cw;
                    let by0 = draw_r.top + y0.min(*y1) * ch;
                    let by1 = draw_r.top + y0.max(*y1) * ch;
                    fill_rounded(dc, rect(bx0, by0, bx1, by1), 4.0, rgba(39, 39, 46, 0.88 * fade));
                }
            }
        }
    }

    // 5. Single Unified Floating Auto-Grow Multiline Input Capsule
    let _ = mid_y;
    let cap_r = rect(inner_l, inp_y, inner_r, inp_y + cap_h);
    let focused = app.focused_field == FocusedField::AiPrompt;
    fill_rounded(dc, cap_r, 18.0, rgba(18, 18, 22, if focused { 0.98 } else { 0.90 } * fade));

    let cap_cy = inp_y + cap_h - 18.0;
    let mut icon_x = inner_l + 18.0;
    for (kind, act) in [
        (0u8, UiAction::AiPickAnyFile),
        (1u8, UiAction::AiStartSnip),
        (2u8, UiAction::AiStartOcr),
        (3u8, UiAction::AiContinuityCamera),
    ] {
        let id = action_control_id(&act);
        let (hov, prs) = app.control_anim(id);
        let col = if kind == 3 && app.config.phone_drop.paired_device.is_some() {
            rgba(125, 211, 252, lerp(0.68, 0.98, hov) * fade)
        } else {
            rgba(255, 255, 255, lerp(0.56, 0.96, hov) * fade)
        };
        dc.SetTransform(&(scale_around_point(icon_x, cap_cy, button_tactile_scale(hov, prs)) * base_tx));
        match kind {
            0 => draw_vector_plus(dc, icon_x, cap_cy, col),
            1 => draw_vector_snip(dc, icon_x, cap_cy, col),
            2 => draw_vector_ocr(dc, icon_x, cap_cy, col),
            _ => draw_vector_camera(dc, icon_x, cap_cy, col),
        }
        dc.SetTransform(&base_tx);
        if allow_ui_hits {
            push_hit(app, cx, sc, icon_x - 11.0, cap_cy - 16.0, 22.0, 32.0, act);
        }
        icon_x += 24.0;
    }

    if let Some(db) = solid_brush(dc, rgba(255, 255, 255, 0.10 * fade)) {
        dc.DrawLine(Vector2::new(icon_x - 5.0, cap_cy - 8.0), Vector2::new(icon_x - 5.0, cap_cy + 8.0), &*db, 0.9, None);
    }

    // Circular ↑ Send button cleanly nested inside right end of Input Capsule
    let send_cx = inner_r - 18.0;
    let (sh, sp) = app.control_anim(action_control_id(&UiAction::AiSend));
    let send_btn_r = rect(send_cx - 13.0, cap_cy - 13.0, send_cx + 13.0, cap_cy + 13.0);
    dc.SetTransform(&(scale_around_point(send_cx, cap_cy, button_tactile_scale(sh, sp)) * base_tx));
    let has_text = !app.ai_editor.text.trim().is_empty() || !app.ai_attachments.is_empty();
    fill_rounded(
        dc,
        send_btn_r,
        13.0,
        rgba(
            255,
            255,
            255,
            if app.ai_busy {
                0.24
            } else if has_text {
                lerp(0.90, 1.0, sh)
            } else {
                lerp(0.32, 0.52, sh)
            } * fade,
        ),
    );
    if app.ai_busy {
        fill_rounded(dc, rect(send_cx - 3.5, cap_cy - 3.5, send_cx + 3.5, cap_cy + 3.5), 1.5, rgba(14, 14, 16, fade));
    } else {
        draw_vector_arrow_up(dc, send_cx, cap_cy, rgba(14, 14, 16, fade));
    }
    dc.SetTransform(&base_tx);
    if allow_ui_hits {
        push_hit(app, cx, sc, send_btn_r.left - 2.0, cap_cy - 16.0, 30.0, 32.0, UiAction::AiSend);
    }

    // Voice Mic trigger beside Send button (shows live crimson timer wave inside capsule when recording)
    let mic_active = app.voice_visual.active;
    let mic_w = if mic_active { 62.0 } else { 24.0 };
    let mic_r_x = send_btn_r.left - 6.0;
    let mic_l_x = mic_r_x - mic_w;
    let mic_cx = (mic_l_x + mic_r_x) * 0.5;
    let (mh, mp) = app.control_anim(action_control_id(&UiAction::AiToggleVoice));
    if mic_active {
        fill_rounded(dc, rect(mic_l_x, cap_cy - 11.0, mic_r_x, cap_cy + 11.0), 11.0, rgba(225, 29, 72, 0.42 * fade));
        fill_rounded(dc, rect(mic_l_x + 7.0, cap_cy - 3.5, mic_l_x + 14.0, cap_cy + 3.5), 1.5, rgba(255, 255, 255, fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            &format!("{:.1}s", app.voice_visual.duration_secs),
            rect(mic_l_x + 16.0, cap_cy - 18.0, mic_r_x - 4.0, cap_cy + 18.0),
            rgba(255, 255, 255, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    } else {
        dc.SetTransform(&(scale_around_point(mic_cx, cap_cy, button_tactile_scale(mh, mp)) * base_tx));
        draw_vector_mic(dc, mic_cx, cap_cy, rgba(255, 255, 255, lerp(0.58, 0.96, mh) * fade));
        dc.SetTransform(&base_tx);
    }
    if allow_ui_hits {
        push_hit(app, cx, sc, mic_l_x, cap_cy - 16.0, mic_w, 32.0, UiAction::AiToggleVoice);
    }

    let prompt_l = icon_x + 2.0;
    let prompt_r = (mic_l_x - 6.0).max(prompt_l + 60.0);
    let placeholder = if focused { "Ask anything..." } else { "Ask Gemini..." };
    draw_ai_multiline_editor(
        gpu,
        dc,
        app,
        cx,
        sc,
        prompt_l,
        inp_y,
        prompt_r,
        cap_h,
        placeholder,
        focused,
        fade,
        (acc_r, acc_g, acc_b),
        allow_ui_hits,
    );

    // 7. Floating Quick Switcher Popovers (Mode-Filtered Model Picker & Saved History with Delete)
    draw_ai_model_popover(gpu, dc, app, cx, sc, x, y, w, h, fade, interactive, (acc_r, acc_g, acc_b));
    draw_ai_history_popover(gpu, dc, app, cx, sc, x, y, w, h, inner_l, inner_r, hist_cx, fade, interactive, active_mode);

    // 8. Right-click Floating Matte [ Copy ] Context Pill for AI Selection
    if let Some((mx_scr, my_scr)) = app.ai_ctx_menu_pt {
        if interactive && app.selected_ai_text().is_some() {
            let ml_x = (cx + (mx_scr - cx) / sc).clamp(inner_l + 4.0, (inner_r - 78.0).max(inner_l + 4.0));
            let ml_y = ((my_scr - app.notch_top_y_dip) / sc).clamp(chat_top + 4.0, (chat_bot - 28.0).max(chat_top + 4.0));
            let copy_r = rect(ml_x, ml_y, ml_x + 74.0, ml_y + 24.0);
            fill_rounded(dc, copy_r, 11.0, rgba(22, 22, 26, 0.97 * fade));
            stroke_rounded(dc, copy_r, 11.0, rgba(255, 255, 255, 0.16 * fade), 1.0);
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "Copy",
                copy_r,
                rgba(248, 250, 252, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            push_hit(app, cx, sc, copy_r.left, copy_r.top, 74.0, 24.0, UiAction::CopyAiSelection);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_ai_history_popover(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    _x: f32,
    y: f32,
    w: f32,
    _h: f32,
    inner_l: f32,
    inner_r: f32,
    hist_cx: f32,
    fade: f32,
    interactive: bool,
    active_mode: AiMode,
) {
    let hist_bloom = app.history_menu_t.value.clamp(0.0, 1.0);
    let show_chat = active_mode == AiMode::Chat && app.ai_show_history_menu;
    if !interactive || app.lightbox_target.is_some() || (!show_chat && hist_bloom <= 0.015) {
        return;
    }

    let row_h = 22.0_f32;
    let pop_w = 298.0_f32.min(w - 12.0);
    let hf = fade * hist_bloom;
    let pop_l = (hist_cx - pop_w + 16.0).max(inner_l).min(inner_r - pop_w);

    let chats: Vec<_> = app.ai_saved_chats.iter().take(10).cloned().collect();
    let footer_h = if chats.is_empty() { 0.0 } else { 24.0 };
    let full_pop_h = ((chats.len().max(1) as f32) * row_h) + 12.0 + footer_h;
    let pop_h = full_pop_h.max(20.0);
    let pop_r = rect(pop_l, y + 26.0, pop_l + pop_w, y + 26.0 + pop_h);
    let base_tx = notch_base_tx(app, cx, sc);
    let pop_tx = scale_around_point(hist_cx, y + 26.0, lerp(0.95, 1.0, hist_bloom)) * base_tx;
    dc.SetTransform(&pop_tx);
    fill_rounded(dc, rect(pop_r.left - 3.0, pop_r.top + 4.0, pop_r.right + 3.0, pop_r.bottom + 8.0), 16.0, rgba(0, 0, 0, 0.52 * hf));
    fill_rounded(dc, pop_r, 14.0, rgba(20, 20, 24, 0.98 * hf));
    stroke_rounded(dc, pop_r, 14.0, rgba(255, 255, 255, 0.10 * hf), 1.0);

    dc.PushAxisAlignedClip(&pop_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    if chats.is_empty() {
        draw_empty_state(
            gpu,
            dc,
            pop_r,
            EmptyStateKind::AiHistory,
            "No Saved Chats",
            "Past Gemini & local AI conversations appear here.",
            harmonized_accent(app),
            hf,
        );
    } else {
        for (ci, chat) in chats.into_iter().enumerate() {
            let ry = pop_r.top + 6.0 + ci as f32 * row_h;
            if ry > pop_r.bottom - footer_h {
                break;
            }
            let rr = rect(pop_r.left + 6.0, ry, pop_r.right - 6.0, ry + row_h - 2.0);
            if chat.id == app.ai_current_chat_id {
                fill_rounded(dc, rr, 7.0, rgba(255, 255, 255, 0.12 * hf));
            }
            let del_act = UiAction::AiDeleteChat(chat.id);
            let (dh, _) = app.control_anim(action_control_id(&del_act));
            let trash_r = rect(rr.right - 22.0, rr.top + 1.0, rr.right - 2.0, rr.bottom - 1.0);
            if dh > 0.04 {
                fill_rounded(dc, trash_r, 5.0, rgba(244, 63, 94, 0.24 * dh * hf));
            }
            draw_vector_trash(dc, (trash_r.left + trash_r.right) * 0.5, (trash_r.top + trash_r.bottom) * 0.5, rgba(255, 160, 170, lerp(0.45, 0.96, dh) * hf));
            draw_text_aligned(dc, &gpu.styles.caption, &chat.title, rect(rr.left + 8.0, rr.top, rr.right - 76.0, rr.bottom), rgba(255, 255, 255, 0.90 * hf), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_tabular(gpu, dc, &gpu.styles.caption, &chat.timestamp_label, rect(rr.right - 74.0, rr.top, rr.right - 26.0, rr.bottom), rgba(255, 255, 255, 0.45 * hf), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
            if app.ai_show_history_menu && rr.bottom <= pop_r.bottom - footer_h {
                push_hit(app, cx, sc, rr.left, rr.top, (rr.right - rr.left - 24.0).max(40.0), row_h - 2.0, UiAction::AiLoadChat(chat.id));
                push_hit(app, cx, sc, trash_r.left, trash_r.top, 20.0, row_h - 2.0, del_act);
            }
        }
        if pop_h > 42.0 {
            let clr_r = rect(pop_r.left + 6.0, pop_r.bottom - 24.0, pop_r.right - 6.0, pop_r.bottom - 4.0);
            let (ch, _) = app.control_anim(action_control_id(&UiAction::AiDeleteAllSavedChats));
            fill_rounded(dc, clr_r, 7.0, if app.ai_confirm_clear_history { rgba(244, 63, 94, 0.42 * hf) } else { rgba(255, 255, 255, lerp(0.06, 0.14, ch) * hf) });
            let clr_lbl = if app.ai_confirm_clear_history { "Click Again to Confirm Clear All History" } else { "Clear All Saved History" };
            draw_text_aligned(dc, &gpu.styles.caption, clr_lbl, clr_r, rgba(254, 205, 211, 0.92 * hf), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if app.ai_show_history_menu {
                push_hit(app, cx, sc, clr_r.left, clr_r.top, clr_r.right - clr_r.left, 20.0, UiAction::AiDeleteAllSavedChats);
            }
        }
    }
    dc.PopAxisAlignedClip();
    dc.SetTransform(&notch_base_tx(app, cx, sc));
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_ai_model_popover(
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
    accent: (f32, f32, f32),
) {
    let (acc_r, acc_g, acc_b) = accent;
    let inner_l = x + 6.0;
    let model_bloom = app.model_menu_t.value.clamp(0.0, 1.0);
    if interactive && app.lightbox_target.is_none() && (app.ai_show_model_menu || model_bloom > 0.015) {
        let (models, active_id) = match app.ai_mode {
            AiMode::Chat => (app.config.effective_chat_models(), app.config.ai_model.clone()),
            AiMode::Live => (app.config.effective_live_models(), app.config.ai_live_model.clone()),
        };
        let row_h = 24.0;
        let max_list_h = (h - 68.0).clamp(112.0, 224.0);
        let total_list_h = (models.len() as f32 * row_h).max(row_h);
        let vis_list_h = total_list_h.min(max_list_h);
        let footer_h = 28.0;
        let full_pop_h = 8.0 + vis_list_h + footer_h;
        let cur_pop_h = full_pop_h.max(20.0);
        let mf = fade * model_bloom;
        let pop_w = 276.0_f32.min(w - 12.0);
        let pop_r = rect(inner_l, y + 26.0, inner_l + pop_w, y + 26.0 + cur_pop_h);
        let base_tx = notch_base_tx(app, cx, sc);
        let pop_tx = scale_around_point(inner_l + 32.0, y + 26.0, lerp(0.95, 1.0, model_bloom)) * base_tx;
        dc.SetTransform(&pop_tx);
        fill_rounded(dc, rect(pop_r.left - 3.0, pop_r.top + 4.0, pop_r.right + 3.0, pop_r.bottom + 8.0), 16.0, rgba(0, 0, 0, 0.52 * mf));
        fill_rounded(dc, pop_r, 14.0, rgba(24, 24, 28, 0.98 * mf));
        stroke_rounded(dc, pop_r, 14.0, rgba(255, 255, 255, 0.10 * mf), 1.0);

        app.ai_model_menu_max_scroll = (total_list_h - vis_list_h).max(0.0);
        app.ai_model_menu_scroll = app.ai_model_menu_scroll.clamp(0.0, app.ai_model_menu_max_scroll);
        app.ai_model_menu_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            pop_r.left,
            pop_r.top,
            pop_r.right,
            pop_r.bottom,
        ));

        let cur_list_h = (cur_pop_h - footer_h - 8.0).max(1.0);
        let list_vp = rect(pop_r.left + 4.0, pop_r.top + 4.0, pop_r.right - 4.0, pop_r.top + 4.0 + cur_list_h);
        dc.PushAxisAlignedClip(&list_vp, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        for (mi, m) in models.into_iter().enumerate() {
            let ry = list_vp.top + mi as f32 * row_h - app.ai_model_menu_scroll;
            if ry + row_h < list_vp.top || ry > list_vp.bottom {
                continue;
            }
            let rr = rect(list_vp.left + 2.0, ry, list_vp.right - 8.0, ry + row_h - 2.0);
            let sel = m == active_id;
            if sel {
                fill_rounded(dc, rr, 7.0, rgba_f(acc_r, acc_g, acc_b, 0.24 * mf));
            }
            let disp_name = m.trim();
            let badge = crate::widgets::gemini::model_health_badge(&m);
            let lbl_row = if sel {
                format!("✓ {disp_name}")
            } else {
                disp_name.to_string()
            };
            let lbl_right = if badge.is_some() { rr.right - 56.0 } else { rr.right - 6.0 };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &lbl_row,
                rect(rr.left + 8.0, rr.top, lbl_right, rr.bottom),
                if sel {
                    rgba(255, 255, 255, mf)
                } else if badge.is_some() {
                    rgba(156, 163, 175, 0.72 * mf)
                } else {
                    rgba(226, 226, 232, 0.88 * mf)
                },
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if let Some(b_txt) = badge {
                let b_col = if b_txt == "Quota 0" {
                    rgba(251, 191, 36, 0.88 * mf)
                } else {
                    rgba(248, 113, 113, 0.88 * mf)
                };
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    b_txt,
                    rect(rr.right - 56.0, rr.top, rr.right - 6.0, rr.bottom),
                    b_col,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            }
            let hit_top = rr.top.max(list_vp.top);
            let hit_bot = rr.bottom.min(list_vp.bottom);
            if app.ai_show_model_menu && hit_bot - hit_top >= 6.0 {
                push_hit(app, cx, sc, rr.left, hit_top, rr.right - rr.left, hit_bot - hit_top, UiAction::AiSelectModel(m));
            }
        }
        if app.ai_model_menu_max_scroll > 1.0 && vis_list_h > 20.0 {
            draw_oled_scrollbar(
                dc,
                app,
                cx,
                sc,
                OledScrollId::AiModelDropdown,
                pop_r.right - 2.5,
                list_vp.top + 2.0,
                list_vp.bottom - 2.0,
                app.ai_model_menu_scroll,
                app.ai_model_menu_max_scroll,
                vis_list_h,
                mf,
                Some((acc_r, acc_g, acc_b)),
            );
        }
        dc.PopAxisAlignedClip();

        if cur_pop_h > 44.0 {
            let ref_y = pop_r.bottom - 26.0;
            let ref_r = rect(pop_r.left + 6.0, ref_y, pop_r.right - 6.0, pop_r.bottom - 5.0);
            fill_rounded(dc, ref_r, 7.0, rgba(255, 255, 255, 0.08 * mf));
            let ref_lbl = if app.ai_models_busy {
                "Fetching All Live Models..."
            } else {
                "↻ Refresh Live Gemini Models"
            };
            draw_text_aligned(dc, &gpu.styles.caption, ref_lbl, ref_r, rgba_f(acc_r, acc_g, acc_b, 0.95 * mf), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if app.ai_show_model_menu {
                push_hit(app, cx, sc, ref_r.left, ref_r.top, ref_r.right - ref_r.left, 21.0, UiAction::AiRefreshModels);
            }
        }
        dc.SetTransform(&base_tx);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_ai_live_panel(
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
    accent: (f32, f32, f32),
) {
    let (_acc_r, _acc_g, _acc_b) = accent;
    let inner_l = x + 8.0;
    let inner_r = x + w - 8.0;
    let top = y + 30.0;
    let bot_controls_y = y + h - 40.0;
    let ls = &app.live_state;
    let ls_active = ls.active;
    let ls_mic_muted = ls.mic_muted;
    let amp = ls.voice_amp.clamp(0.0, 1.0);

    // Top Status & Voice Pulse Card + Screen Share Preview Thumbnail
    let card_r = rect(inner_l, top, inner_r, top + 84.0);
    fill_rounded(
        dc,
        card_r,
        16.0,
        if ls.active {
            rgba(52, 211, 153, (0.08 + 0.06 * amp) * fade)
        } else {
            rgba(255, 255, 255, 0.075 * fade)
        },
    );

    let orb_cx = card_r.left + 42.0;
    let orb_cy = (card_r.top + card_r.bottom) * 0.5;
    let orb_col = match ls.conn_state {
        LiveConnectionState::Speaking => rgba(56, 189, 248, fade),
        LiveConnectionState::Listening => rgba(52, 211, 153, fade),
        LiveConnectionState::Connecting => rgba(251, 191, 36, fade),
        LiveConnectionState::Error => rgba(244, 63, 94, fade),
        LiveConnectionState::Idle => rgba(160, 174, 192, 0.72 * fade),
    };
    let ring_r = 19.0 + amp * 9.0;
    paint_radial_glow(
        dc,
        orb_cx,
        orb_cy,
        ring_r + 6.0,
        ring_r + 6.0,
        rgba_f(orb_col.r, orb_col.g, orb_col.b, if ls.active { 0.36 + 0.30 * amp } else { 0.14 } * fade),
    );
    fill_rounded(
        dc,
        rect(orb_cx - 14.0, orb_cy - 14.0, orb_cx + 14.0, orb_cy + 14.0),
        14.0,
        rgba_f(orb_col.r, orb_col.g, orb_col.b, if ls.active { 0.90 } else { 0.25 } * fade),
    );
    draw_vector_mic(dc, orb_cx, orb_cy, rgba(14, 18, 22, fade));

    let has_prev = ls.active && app.live_screen_pref && gpu.live_preview_bmp.is_some();
    let prev_w = 120.0_f32;
    let txt_r = if has_prev || app.live_screen_pref {
        card_r.right - prev_w - 16.0
    } else {
        card_r.right - 12.0
    };
    draw_text_aligned(
        dc,
        &gpu.styles.title,
        ls.conn_state.label(),
        rect(orb_cx + 26.0, card_r.top + 14.0, txt_r, card_r.top + 38.0),
        rgba(255, 255, 255, 0.96 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    let sub_msg = if let Some(err) = &ls.last_error {
        err.clone()
    } else if ls.active {
        format!(
            "{} · Audio{} · Frames sent: {}",
            shorten_model_name(&ls.model_used),
            if ls.mic_muted { " (Muted)" } else { " (AR + EN)" },
            ls.frames_sent
        )
    } else {
        "Real-time voice + screen share over Gemini Live WebSocket.".into()
    };
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &sub_msg,
        rect(orb_cx + 26.0, card_r.top + 40.0, txt_r, card_r.bottom - 10.0),
        if ls.last_error.is_some() {
            rgba(252, 165, 165, fade)
        } else {
            rgba(255, 255, 255, 0.60 * fade)
        },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        false,
    );

    if has_prev || app.live_screen_pref {
        let pv_r = rect(card_r.right - prev_w - 8.0, card_r.top + 8.0, card_r.right - 8.0, card_r.bottom - 8.0);
        fill_rounded(dc, pv_r, 8.0, rgba(12, 14, 18, 0.9 * fade));
        if let Some(bmp) = &gpu.live_preview_bmp {
            draw_rounded_bitmap(dc, bmp, pv_r, 8.0, fade);
            let badge = rect(pv_r.left + 4.0, pv_r.top + 4.0, pv_r.left + 58.0, pv_r.top + 18.0);
            fill_rounded(dc, badge, 4.0, rgba(16, 185, 129, 0.85 * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "LIVE SCR", badge, rgba(10, 20, 14, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        } else {
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Screen Share\nReady",
                pv_r,
                rgba(255, 255, 255, 0.52 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
            );
        }
    }

    // Live Captions Stream Box
    let cap_box = rect(inner_l, card_r.bottom + 10.0, inner_r, bot_controls_y - 10.0);
    fill_rounded(dc, cap_box, 12.0, rgba(255, 255, 255, 0.03 * fade));
    if ls.user_transcript.is_empty() && ls.ai_transcript.is_empty() {
        draw_text_aligned(
            dc,
            &gpu.styles.body,
            if ls.active {
                "Speak naturally in Arabic or English — interrupt anytime."
            } else {
                "Click Start Live to talk with Gemini about whatever is on your screen."
            },
            cap_box,
            rgba(255, 255, 255, 0.45 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            false,
        );
    } else {
        let mut cy = cap_box.top + 10.0;
        if !ls.user_transcript.is_empty() {
            let u_txt = format!("You: {}", ls.user_transcript);
            let uh = measure_wrapped_height(gpu, &gpu.styles.small, &u_txt, w - 36.0);
            draw_wrapped_text_rtl(
                dc,
                &gpu.styles.small,
                &u_txt,
                rect(cap_box.left + 10.0, cy, cap_box.right - 10.0, cy + uh + 4.0),
                rgba(167, 243, 208, 0.90 * fade),
                contains_arabic_rtl(&ls.user_transcript),
            );
            cy += uh + 8.0;
        }
        if !ls.ai_transcript.is_empty() {
            let a_txt = format!("Gemini: {}", ls.ai_transcript);
            draw_wrapped_text_rtl(
                dc,
                &gpu.styles.body,
                &a_txt,
                rect(cap_box.left + 10.0, cy, cap_box.right - 10.0, cap_box.bottom - 8.0),
                rgba(255, 255, 255, 0.95 * fade),
                contains_arabic_rtl(&ls.ai_transcript),
            );
        }
    }

    // Bottom Action Bar: Start/End Live, Screen Share ON/OFF, Mute Mic
    let btn_gap = 8.0;
    let total_bw = inner_r - inner_l;
    let w_main = (total_bw * 0.40).max(120.0);
    let w_scr = (total_bw * 0.34).max(110.0);
    let w_mute = (total_bw - w_main - w_scr - btn_gap * 2.0).max(80.0);

    let r_main = rect(inner_l, bot_controls_y, inner_l + w_main, bot_controls_y + 34.0);
    let (mh, _) = app.control_anim(action_control_id(&UiAction::AiLiveToggle));
    fill_rounded(
        dc,
        r_main,
        17.0,
        if ls_active {
            rgba(244, 63, 94, lerp(0.76, 0.92, mh) * fade)
        } else {
            rgba(16, 185, 129, lerp(0.72, 0.90, mh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        if ls_active { "End Live" } else { "Start Live" },
        r_main,
        rgba(255, 255, 255, fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if allow_hits {
        push_hit(app, cx, sc, r_main.left, r_main.top, w_main, 34.0, UiAction::AiLiveToggle);
    }

    let r_scr = rect(r_main.right + btn_gap, bot_controls_y, r_main.right + btn_gap + w_scr, bot_controls_y + 34.0);
    let (sh, _) = app.control_anim(action_control_id(&UiAction::AiLiveToggleScreenShare));
    fill_rounded(
        dc,
        r_scr,
        17.0,
        if app.live_screen_pref {
            rgba(56, 189, 248, lerp(0.22, 0.34, sh) * fade)
        } else {
            rgba(255, 255, 255, lerp(0.08, 0.16, sh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        if app.live_screen_pref { "Screen Share: ON" } else { "Screen Share: OFF" },
        r_scr,
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if allow_hits {
        push_hit(app, cx, sc, r_scr.left, r_scr.top, w_scr, 34.0, UiAction::AiLiveToggleScreenShare);
    }

    let r_mute = rect(r_scr.right + btn_gap, bot_controls_y, inner_r, bot_controls_y + 34.0);
    let (muh, _) = app.control_anim(action_control_id(&UiAction::AiLiveToggleMicMute));
    fill_rounded(
        dc,
        r_mute,
        17.0,
        if ls_mic_muted {
            rgba(251, 191, 36, lerp(0.32, 0.48, muh) * fade)
        } else {
            rgba(255, 255, 255, lerp(0.08, 0.16, muh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        if ls_mic_muted { "Unmute Mic" } else { "Mute Mic" },
        r_mute,
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if allow_hits {
        push_hit(app, cx, sc, r_mute.left, r_mute.top, w_mute, 34.0, UiAction::AiLiveToggleMicMute);
    }
}

pub(super) fn shorten_model_name(m: &str) -> String {
    m.trim().trim_start_matches("models/").to_string()
}

pub(super) unsafe fn measure_md_block_height(gpu: &GpuRenderer, blk: &MdBlock, max_w: f32) -> f32 {
    match blk {
        MdBlock::Heading { text, .. } => {
            let (plain, _) = parse_inline_styles(text);
            measure_wrapped_height(gpu, &gpu.styles.bold, &plain, max_w) + 8.0
        }
        MdBlock::Bullet { text, .. } => {
            let (plain, _) = parse_inline_styles(text);
            measure_wrapped_height(gpu, &gpu.styles.body, &plain, (max_w - 16.0).max(60.0)) + 5.0
        }
        MdBlock::Paragraph { text, .. } => {
            let (plain, _) = parse_inline_styles(text);
            measure_wrapped_height(gpu, &gpu.styles.body, &plain, max_w) + 7.0
        }
        MdBlock::MathBlock { expr } => {
            let mh = measure_wrapped_height(gpu, &gpu.styles.bold, expr, (max_w - 24.0).max(80.0));
            (mh + 14.0).max(28.0) + 8.0
        }
        MdBlock::Code { code, .. } => {
            let code_h = measure_wrapped_height(gpu, &gpu.styles.mono, code, (max_w - 16.0).max(80.0));
            (code_h + 30.0).max(42.0) + 8.0
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn record_and_draw_selection_block(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    turn_idx: usize,
    fmt: &IDWriteTextFormat,
    font_size: f32,
    plain_text: &str,
    dst: D2D_RECT_F,
    rtl: bool,
    is_bold: bool,
    is_code: bool,
    fade: f32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    interactive: bool,
) {
    if !interactive || plain_text.is_empty() {
        return;
    }
    let blk_idx = app.ai_selectable_blocks.len();
    let max_w = (dst.right - dst.left).max(40.0);
    let max_h = (dst.bottom - dst.top).max(16.0);
    app.ai_selectable_blocks.push(AiSelectableBlock {
        turn_idx,
        text: plain_text.to_string(),
        x: cx + (dst.left - cx) * sc,
        y: dst.top * sc + app.notch_top_y_dip,
        w: max_w * sc,
        h: max_h * sc,
        max_w,
        font_size,
        rtl,
        is_bold,
        is_code,
    });

    let Some(sel) = app.ai_selection else {
        return;
    };
    let (lo_b, lo_u, hi_b, hi_u) = if sel.anchor_block < sel.focus_block
        || (sel.anchor_block == sel.focus_block && sel.anchor_utf16 <= sel.focus_utf16)
    {
        (sel.anchor_block, sel.anchor_utf16, sel.focus_block, sel.focus_utf16)
    } else {
        (sel.focus_block, sel.focus_utf16, sel.anchor_block, sel.anchor_utf16)
    };
    if blk_idx < lo_b || blk_idx > hi_b {
        return;
    }

    let w_u16: Vec<u16> = plain_text.encode_utf16().collect();
    let s = if blk_idx == lo_b { (lo_u as usize).min(w_u16.len()) } else { 0 };
    let e = if blk_idx == hi_b { (hi_u as usize).min(w_u16.len()) } else { w_u16.len() };
    if e <= s {
        return;
    }

    let _ = fmt.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let _ = fmt.SetTextAlignment(if rtl {
        DWRITE_TEXT_ALIGNMENT_TRAILING
    } else {
        DWRITE_TEXT_ALIGNMENT_LEADING
    });
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
    let Ok(layout) = gpu.dwrite.CreateTextLayout(&w_u16, fmt, max_w, max_h) else {
        let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
        return;
    };
    let mut actual = 0u32;
    let mut buf = vec![DWRITE_HIT_TEST_METRICS::default(); 16];
    let _ = layout.HitTestTextRange(s as u32, (e - s) as u32, dst.left, dst.top, Some(&mut buf), &mut actual);
    if actual as usize > buf.len() {
        buf.resize(actual as usize, DWRITE_HIT_TEST_METRICS::default());
        let _ = layout.HitTestTextRange(s as u32, (e - s) as u32, dst.left, dst.top, Some(&mut buf), &mut actual);
    }
    if let Ok(hbr) = dc.CreateSolidColorBrush(&rgba_f(acc_r, acc_g, acc_b, 0.36 * fade), None) {
        for m in buf.iter().take(actual as usize) {
            dc.FillRectangle(
                &rect(m.left, m.top, m.left + m.width.max(2.0), m.top + m.height.max(12.0)),
                &hbr,
            );
        }
    }
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

#[derive(Clone, Copy)]
enum CodeTokKind {
    Comment,
    StringLit,
    Keyword,
    Number,
}

fn collect_code_syntax_spans(code: &str) -> Vec<(u32, u32, CodeTokKind)> {
    const KEYWORDS: &[&str] = &[
        "fn", "let", "pub", "const", "mut", "if", "else", "match", "for", "while", "loop",
        "return", "async", "await", "struct", "enum", "impl", "trait", "use", "mod", "def",
        "class", "import", "from", "function", "val", "var", "true", "false", "None", "Some",
        "Ok", "Err", "null", "self", "Self",
    ];
    let bytes = code.as_bytes();
    let mut utf16_at = vec![0u32; code.len() + 1];
    let mut u16_pos = 0u32;
    for (bi, ch) in code.char_indices() {
        utf16_at[bi] = u16_pos;
        u16_pos += ch.len_utf16() as u32;
    }
    utf16_at[code.len()] = u16_pos;

    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if (bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/')) || bytes[i] == b'#' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            spans.push((utf16_at[start], utf16_at[i] - utf16_at[start], CodeTokKind::Comment));
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                let ch = bytes[i];
                i += 1;
                if ch == q {
                    break;
                }
            }
            spans.push((utf16_at[start], utf16_at[i] - utf16_at[start], CodeTokKind::StringLit));
            continue;
        }
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_') {
                i += 1;
            }
            spans.push((utf16_at[start], utf16_at[i] - utf16_at[start], CodeTokKind::Number));
            continue;
        }
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &code[start..i];
            if KEYWORDS.contains(&word) {
                spans.push((utf16_at[start], utf16_at[i] - utf16_at[start], CodeTokKind::Keyword));
            }
            continue;
        }
        i += 1;
    }
    spans
}

unsafe fn draw_code_syntax_highlighted(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    code: &str,
    dst: D2D_RECT_F,
    fade: f32,
) {
    let fmt = &gpu.styles.mono;
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
    let w_u16: Vec<u16> = code.encode_utf16().collect();
    let max_w = (dst.right - dst.left).max(40.0);
    let max_h = (dst.bottom - dst.top).max(16.0);
    let Ok(layout) = gpu.dwrite.CreateTextLayout(&w_u16, fmt, max_w, max_h) else {
        return;
    };
    let br_kw = dc.CreateSolidColorBrush(&rgba(165, 180, 252, 0.98 * fade), None).ok().and_then(|b| b.cast::<IUnknown>().ok());
    let br_str = dc.CreateSolidColorBrush(&rgba(252, 211, 77, 0.96 * fade), None).ok().and_then(|b| b.cast::<IUnknown>().ok());
    let br_cmt = dc.CreateSolidColorBrush(&rgba(110, 231, 183, 0.72 * fade), None).ok().and_then(|b| b.cast::<IUnknown>().ok());
    let br_num = dc.CreateSolidColorBrush(&rgba(103, 232, 249, 0.96 * fade), None).ok().and_then(|b| b.cast::<IUnknown>().ok());
    for (s, len, kind) in collect_code_syntax_spans(code) {
        let br = match kind {
            CodeTokKind::Keyword => br_kw.as_ref(),
            CodeTokKind::StringLit => br_str.as_ref(),
            CodeTokKind::Comment => br_cmt.as_ref(),
            CodeTokKind::Number => br_num.as_ref(),
        };
        if let Some(u) = br {
            let _ = layout.SetDrawingEffect(u, DWRITE_TEXT_RANGE { startPosition: s, length: len });
        }
    }
    if let Ok(base_br) = dc.CreateSolidColorBrush(&rgba(226, 236, 250, 0.94 * fade), None) {
        dc.DrawTextLayout(
            Vector2::new(dst.left, dst.top),
            &layout,
            &base_br,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_md_block(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    turn_idx: usize,
    x: f32,
    y: f32,
    w: f32,
    blk: &MdBlock,
    clip_t: f32,
    clip_b: f32,
    fade: f32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    interactive: bool,
) {
    match blk {
        MdBlock::Heading { text, rtl, .. } => {
            let (plain, _) = parse_inline_styles(text);
            let h = measure_wrapped_height(gpu, &gpu.styles.bold, &plain, w);
            let dst = rect(x, y, x + w, y + h + 4.0);
            record_and_draw_selection_block(gpu, dc, app, cx, sc, turn_idx, &gpu.styles.bold, 12.2, &plain, dst, *rtl, true, false, fade, acc_r, acc_g, acc_b, interactive);
            draw_wrapped_text_rtl(
                dc,
                &gpu.styles.bold,
                &plain,
                dst,
                rgba_f(lerp(1.0, acc_r, 0.25), lerp(1.0, acc_g, 0.25), lerp(1.0, acc_b, 0.25), 0.98 * fade),
                *rtl,
            );
        }
        MdBlock::Bullet { text, rtl } => {
            let (plain, bold_spans) = parse_inline_styles(text);
            let inner_w = (w - 16.0).max(60.0);
            let h = measure_wrapped_height(gpu, &gpu.styles.body, &plain, inner_w);
            let dot_x = if *rtl { x + w - 7.0 } else { x + 6.0 };
            dc.FillEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2::new(dot_x, y + 8.0),
                    radiusX: 2.0,
                    radiusY: 2.0,
                },
                &dc.CreateSolidColorBrush(&rgba_f(acc_r, acc_g, acc_b, 0.85 * fade), None).unwrap(),
            );
            let text_r = if *rtl {
                rect(x, y, x + w - 16.0, y + h + 4.0)
            } else {
                rect(x + 16.0, y, x + w, y + h + 4.0)
            };
            record_and_draw_selection_block(gpu, dc, app, cx, sc, turn_idx, &gpu.styles.body, 12.5, &plain, text_r, *rtl, false, false, fade, acc_r, acc_g, acc_b, interactive);
            draw_styled_layout_rtl(
                gpu,
                dc,
                &gpu.styles.body,
                &plain,
                &bold_spans,
                text_r,
                rgba(255, 255, 255, 0.93 * fade),
                *rtl,
            );
        }
        MdBlock::Paragraph { text, rtl } => {
            let (plain, bold_spans) = parse_inline_styles(text);
            let h = measure_wrapped_height(gpu, &gpu.styles.body, &plain, w);
            let dst = rect(x, y, x + w, y + h + 4.0);
            record_and_draw_selection_block(gpu, dc, app, cx, sc, turn_idx, &gpu.styles.body, 12.5, &plain, dst, *rtl, false, false, fade, acc_r, acc_g, acc_b, interactive);
            draw_styled_layout_rtl(
                gpu,
                dc,
                &gpu.styles.body,
                &plain,
                &bold_spans,
                dst,
                rgba(255, 255, 255, 0.92 * fade),
                *rtl,
            );
        }
        MdBlock::MathBlock { expr } => {
            let mh = measure_wrapped_height(gpu, &gpu.styles.bold, expr, (w - 24.0).max(80.0));
            let box_h = (mh + 14.0).max(28.0);
            let mr = rect(x, y, x + w, y + box_h);
            fill_rounded(dc, mr, 9.0, rgba(255, 255, 255, 0.065 * fade));
            fill_rounded(dc, rect(x + 2.0, y + 6.0, x + 5.0, y + box_h - 6.0), 1.5, rgba_f(acc_r, acc_g, acc_b, 0.85 * fade));
            let dst = rect(x + 12.0, y + 7.0, x + w - 10.0, y + box_h - 5.0);
            record_and_draw_selection_block(gpu, dc, app, cx, sc, turn_idx, &gpu.styles.bold, 12.2, expr, dst, false, true, false, fade, acc_r, acc_g, acc_b, interactive);
            draw_wrapped_text_rtl(
                dc,
                &gpu.styles.bold,
                expr,
                dst,
                rgba(240, 248, 255, 0.96 * fade),
                false,
            );
        }
        MdBlock::Code { lang, code, block_idx } => {
            let code_h = measure_wrapped_height(gpu, &gpu.styles.mono, code, (w - 16.0).max(80.0));
            let box_h = (code_h + 30.0).max(42.0);
            let cr = rect(x, y, x + w, y + box_h);
            fill_rounded(dc, cr, 11.0, rgba(255, 255, 255, 0.070 * fade));

            // Top bar with language + Copy Code / Copied ✓ button
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                lang,
                rect(x + 10.0, y + 3.0, x + 120.0, y + 20.0),
                rgba(255, 255, 255, 0.50 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            let copied_flash = app.ai_copied_code_idx == Some(*block_idx)
                && crate::app::get_tick_ms() < app.ai_copied_code_flash_ms;
            let btn_w = if copied_flash { 62.0 } else { 48.0 };
            let copy_r = rect(x + w - btn_w - 6.0, y + 3.0, x + w - 6.0, y + 20.0);
            let (ch, _) = app.control_anim(action_control_id(&UiAction::AiCopyCodeBlock(*block_idx)));
            fill_rounded(
                dc,
                copy_r,
                6.0,
                if copied_flash {
                    rgba(16, 185, 129, 0.34 * fade)
                } else {
                    rgba(255, 255, 255, lerp(0.08, 0.20, ch) * fade)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                if copied_flash { "Copied ✓" } else { "Copy Code" },
                copy_r,
                if copied_flash {
                    rgba(167, 243, 208, 0.98 * fade)
                } else {
                    rgba(255, 255, 255, lerp(0.76, 0.98, ch) * fade)
                },
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive && copy_r.bottom > clip_t && copy_r.top < clip_b {
                let ht = copy_r.top.max(clip_t);
                let hb = copy_r.bottom.min(clip_b);
                if hb > ht {
                    push_hit(app, cx, sc, copy_r.left, ht, btn_w, hb - ht, UiAction::AiCopyCodeBlock(*block_idx));
                }
            }

            let code_dst = rect(x + 10.0, y + 23.0, x + w - 8.0, y + box_h - 4.0);
            record_and_draw_selection_block(gpu, dc, app, cx, sc, turn_idx, &gpu.styles.mono, 11.5, code, code_dst, false, false, true, fade, acc_r, acc_g, acc_b, interactive);
            draw_code_syntax_highlighted(gpu, dc, code, code_dst, fade);
        }
    }
}


pub(super) unsafe fn compute_ai_editor_height(gpu: &GpuRenderer, app: &mut AppState, edit_w: f32) -> f32 {
    if app.ai_editor.text.is_empty() {
        return 36.0;
    }
    let utf16: Vec<u16> = app.ai_editor.text.encode_utf16().collect();
    let rtl = contains_arabic_rtl(&app.ai_editor.text);
    let _ = gpu.styles.body.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
    let _ = gpu.styles.body.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let Ok(layout) = gpu.dwrite.CreateTextLayout(&utf16, &gpu.styles.body, edit_w.max(40.0), 600.0) else {
        return 36.0;
    };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    let h = if layout.GetMetrics(&mut metrics).is_ok() {
        (metrics.height + 16.0).clamp(36.0, 84.0)
    } else {
        36.0
    };
    let _ = gpu.styles.body.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    h
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_ai_multiline_editor(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    edit_l: f32,
    edit_top: f32,
    edit_r: f32,
    edit_h: f32,
    placeholder: &str,
    focused: bool,
    fade: f32,
    accent: (f32, f32, f32),
    allow_hits: bool,
) {
    let rtl = !app.ai_editor.text.is_empty() && contains_arabic_rtl(&app.ai_editor.text);
    app.ai_editor.last_rect = (edit_l, edit_top, edit_r, edit_top + edit_h);
    app.ai_editor.last_rtl = rtl;
    if allow_hits {
        push_hit(app, cx, sc, edit_l - 2.0, edit_top, (edit_r - edit_l + 4.0).max(40.0), edit_h, UiAction::AiFocusPrompt);
    }

    let blink_on = !focused || ((get_tick_ms() / 530) % 2 == 0);
    if app.ai_editor.text.is_empty() {
        draw_text_aligned(
            dc,
            &gpu.styles.body,
            placeholder,
            rect(edit_l, edit_top, edit_r, edit_top + edit_h),
            rgba(255, 255, 255, 0.40 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        if focused && blink_on {
            fill_rounded(dc, rect(edit_l + 1.0, edit_top + 10.0, edit_l + 2.5, edit_top + edit_h - 10.0), 0.75, rgba_f(accent.0, accent.1, accent.2, 0.95 * fade));
        }
        app.ai_editor.max_scroll_y = 0.0;
        app.ai_editor.scroll_y = 0.0;
        return;
    }

    let max_w = (edit_r - edit_l - 6.0).max(40.0);
    let view_h = (edit_h - 14.0).max(18.0);
    let utf16: Vec<u16> = app.ai_editor.text.encode_utf16().collect();
    let _ = gpu.styles.body.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let _ = gpu.styles.body.SetTextAlignment(if rtl {
        DWRITE_TEXT_ALIGNMENT_TRAILING
    } else {
        DWRITE_TEXT_ALIGNMENT_LEADING
    });
    let _ = gpu.styles.body.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    let _ = gpu.styles.body.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);

    let Ok(layout) = gpu.dwrite.CreateTextLayout(&utf16, &gpu.styles.body, max_w, 1200.0) else {
        let _ = gpu.styles.body.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
        return;
    };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    let total_h = if layout.GetMetrics(&mut metrics).is_ok() {
        metrics.height
    } else {
        18.0
    };
    app.ai_editor.max_scroll_y = (total_h - view_h).max(0.0);
    app.ai_editor.scroll_y = app.ai_editor.scroll_y.clamp(0.0, app.ai_editor.max_scroll_y);

    let text_top = edit_top + if total_h <= view_h {
        (edit_h - total_h) * 0.5
    } else {
        7.0 - app.ai_editor.scroll_y
    };

    let clip_box = rect(edit_l - 2.0, edit_top + 5.0, edit_r, edit_top + edit_h - 5.0);
    dc.PushAxisAlignedClip(&clip_box, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

    if let Some((sel_s, sel_len)) = app.ai_editor.selection_utf16_range() {
        let mut buf = vec![DWRITE_HIT_TEST_METRICS::default(); 16];
        let mut actual = 0u32;
        let _ = layout.HitTestTextRange(sel_s, sel_len, edit_l, text_top, Some(&mut buf), &mut actual);
        if actual as usize > buf.len() {
            buf.resize(actual as usize, DWRITE_HIT_TEST_METRICS::default());
            let _ = layout.HitTestTextRange(sel_s, sel_len, edit_l, text_top, Some(&mut buf), &mut actual);
        }
        let sel_col = rgba_f(accent.0, accent.1, accent.2, 0.34 * fade);
        for hm in buf.into_iter().take(actual as usize) {
            fill_rounded(dc, rect(hm.left, hm.top, hm.left + hm.width.max(2.0), hm.top + hm.height.max(14.0)), 3.0, sel_col);
        }
    }

    if let Ok(br) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.96 * fade), None) {
        dc.DrawTextLayout(Vector2::new(edit_l, text_top), &layout, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    }

    if focused && blink_on {
        let c_u16 = app.ai_editor.caret_utf16();
        let mut cx_p = 0.0f32;
        let mut cy_p = 0.0f32;
        let mut hm = DWRITE_HIT_TEST_METRICS::default();
        if layout.HitTestTextPosition(c_u16, false, &mut cx_p, &mut cy_p, &mut hm).is_ok() {
            let abs_x = edit_l + cx_p;
            let abs_y = text_top + cy_p;
            let ch = hm.height.clamp(13.0, 20.0);
            fill_rounded(dc, rect(abs_x - 0.75, abs_y + 1.0, abs_x + 0.75, abs_y + ch - 1.0), 0.75, rgba_f(accent.0, accent.1, accent.2, 0.98 * fade));
        }
    }

    dc.PopAxisAlignedClip();

    if app.ai_editor.max_scroll_y > 1.0 {
        draw_oled_scrollbar_visual(
            dc,
            edit_r,
            edit_top + 7.0,
            edit_top + edit_h - 7.0,
            app.ai_editor.scroll_y,
            app.ai_editor.max_scroll_y,
            view_h,
            0.0,
            false,
            fade,
            Some(accent),
        );
    }
    let _ = gpu.styles.body.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

