use super::*;

mod general_appearance;
mod media_ai_prayer;
mod phone_hud_lab;

pub(super) unsafe fn render_settings(g: &mut SettingsBridge) {
    let Some(r) = g.renderer.take() else { return };
    g.hit_boxes.clear();
    g.page_drag_slots.clear();
    g.search_anchors.clear();
    g.main_scroll_track = None;
    g.dd_scroll_track = None;

    let dc = r.dc.clone();
    let w = (r.w_px as f32 / r.dpi_scale).max(400.0);
    let h = (r.h_px as f32 / r.dpi_scale).max(320.0);
    crate::i18n::set_active_language(g.config.language);
    let sidebar_w = 240.0;
    let is_searching = !g.search_query.trim().is_empty();

    dc.BeginDraw();
    dc.SetTransform(&Matrix3x2::identity());
    // Pure #000000 OLED Studio background
    dc.Clear(Some(&rgba(0, 0, 0, 1.0)));

    let win_sc = g.window_anim.scale(0.94);
    let win_dy = g.window_anim.y_offset(8.0);
    if (win_sc - 1.0).abs() > 0.001 || win_dy.abs() > 0.1 {
        let win_tx = Matrix3x2::translation(-w * 0.5, -h * 0.5)
            * Matrix3x2::scale(win_sc, win_sc)
            * Matrix3x2::translation(w * 0.5, h * 0.5 + win_dy);
        dc.SetTransform(&win_tx);
    }

    // Left frameless OLED Sidebar with pinned Search Bar + 8 non-scrolling categories
    fill_rounded(&dc, rect(0.0, 0.0, sidebar_w, h), 0.0, rgba(10, 10, 13, 1.0));
    if let Some(div) = solid_brush(&dc, rgba(255, 255, 255, 0.06)) {
        dc.DrawLine(Vector2::new(sidebar_w, 0.0), Vector2::new(sidebar_w, h), &*div, 1.0, None);
    }

    if let Some(ref ico) = r.brand_icon {
        let ir = rect(18.0, 15.0, 54.0, 51.0);
        windows::Win32::Graphics::Direct2D::ID2D1RenderTarget::DrawBitmap(
            &dc,
            ico,
            Some(&ir),
            1.0,
            windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        draw_text_aligned(&dc, &r.f_h2, "Nens", rect(64.0, 14.0, sidebar_w - 14.0, 36.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(&dc, &r.f_small, "Control Studio · v1.5.1", rect(64.0, 35.0, sidebar_w - 14.0, 52.0), rgba(142, 142, 160, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    } else {
        draw_text_aligned(&dc, &r.f_h2, "Nens", rect(18.0, 15.0, sidebar_w - 14.0, 38.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(&dc, &r.f_small, "Control Studio · v1.5.1", rect(18.0, 36.0, sidebar_w - 14.0, 53.0), rgba(142, 142, 160, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    }

    // Pinned OLED Search Box at top of sidebar
    let sr_r = rect(12.0, SIDEBAR_SEARCH_TOP, sidebar_w - 12.0, SIDEBAR_SEARCH_TOP + 32.0);
    let sr_focused = g.focused == EditField::SearchSettings;
    fill_rounded(&dc, sr_r, 10.0, rgba(20, 20, 25, 1.0));
    stroke_rounded(
        &dc,
        sr_r,
        10.0,
        if sr_focused { rgba(56, 189, 248, 0.90) } else { rgba(255, 255, 255, 0.08) },
        if sr_focused { 1.3 } else { 1.0 },
    );
    // Magnifying glass vector icon
    if let Some(sb) = solid_brush(&dc, if sr_focused { rgba(125, 211, 252, 0.95) } else { rgba(142, 148, 168, 0.88) }) {
        let gcx = sr_r.left + 14.0;
        let gcy = sr_r.top + 14.5;
        dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(gcx, gcy), radiusX: 4.3, radiusY: 4.3 }, &*sb, 1.4, None);
        dc.DrawLine(Vector2::new(gcx + 3.1, gcy + 3.1), Vector2::new(gcx + 6.4, gcy + 6.4), &*sb, 1.5, None);
    }
    let sr_text_r = rect(
        sr_r.left + 26.0,
        sr_r.top,
        if g.search_query.is_empty() && !sr_focused { sr_r.right - 46.0 } else { sr_r.right - 26.0 },
        sr_r.bottom,
    );
    let sr_disp = if g.search_query.is_empty() {
        if sr_focused { "|".to_string() } else { "Search settings...".to_string() }
    } else if sr_focused {
        format!("{}|", g.search_query)
    } else {
        g.search_query.clone()
    };
    draw_text_aligned(
        &dc,
        &r.f_small,
        &sr_disp,
        sr_text_r,
        if g.search_query.is_empty() && !sr_focused { rgba(130, 136, 154, 0.85) } else { rgba(244, 244, 248, 0.96) },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    g.hit_boxes.push(HitBox {
        x: sr_r.left,
        y: sr_r.top,
        w: (sr_r.right - sr_r.left) - if g.search_query.is_empty() { 0.0 } else { 24.0 },
        h: 32.0,
        action: SettingsAction::FocusField(EditField::SearchSettings),
        slider: None,
    });
    if !g.search_query.is_empty() {
        let clr_r = rect(sr_r.right - 26.0, sr_r.top + 4.0, sr_r.right - 4.0, sr_r.bottom - 4.0);
        draw_text_aligned(&dc, &r.f_bold, "×", clr_r, rgba(182, 188, 206, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox {
            x: clr_r.left,
            y: clr_r.top,
            w: 22.0,
            h: 24.0,
            action: SettingsAction::ClearSearch,
            slider: None,
        });
    } else if !sr_focused {
        let kbd_r = rect(sr_r.right - 44.0, sr_r.top + 6.0, sr_r.right - 8.0, sr_r.bottom - 6.0);
        fill_rounded(dc_ref(&dc), kbd_r, 5.0, rgba(255, 255, 255, 0.06));
        draw_text_aligned(&dc, &r.f_small, "Ctrl+F", kbd_r, rgba(142, 148, 168, 0.78), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    }

    // 8 Non-Scrolling Sidebar Categories
    let (cur_x, cur_y) = g.cursor_dip;
    let active_idx = SettingsSection::ALL.iter().position(|&s| s == g.section).unwrap_or(0);
    let target_pill_y = SIDEBAR_LIST_TOP + active_idx as f32 * SIDEBAR_ROW_PITCH;
    if (g.sidebar_pill_y.target - target_pill_y).abs() > 0.5 {
        g.sidebar_pill_y.target = target_pill_y;
        if g.config.motion_preset == MotionPreset::ReducedMotion {
            g.sidebar_pill_y.snap(target_pill_y);
        }
    }
    let max_pill_y = SIDEBAR_LIST_TOP + (SettingsSection::ALL.len() as f32 - 1.0) * SIDEBAR_ROW_PITCH;
    let pill_y = g.sidebar_pill_y.value.clamp(SIDEBAR_LIST_TOP - 2.0, max_pill_y);
    if !is_searching {
        fill_rounded(&dc, rect(12.0, pill_y, sidebar_w - 12.0, pill_y + SIDEBAR_ROW_H), 10.0, rgba(28, 30, 38, 1.0));
    }

    let mut sy = SIDEBAR_LIST_TOP;
    for sec in SettingsSection::ALL {
        let row_r = rect(12.0, sy, sidebar_w - 12.0, sy + SIDEBAR_ROW_H);
        let active = !is_searching && g.section == sec;
        let hovered = cur_x >= row_r.left && cur_x <= row_r.right && cur_y >= row_r.top && cur_y <= row_r.bottom;
        if !active && hovered {
            fill_rounded(&dc, row_r, 10.0, rgba(255, 255, 255, 0.045));
        }
        let icon_r = rect(20.0, sy + 6.5, 43.0, sy + 29.5);
        fill_rounded(&dc, icon_r, 7.0, sec.badge_color());
        draw_sidebar_glyph(&dc, sec, 31.5, sy + 18.0);

        draw_text_aligned(
            &dc,
            if active { &r.f_bold } else { &r.f_body },
            sec.title(),
            rect(52.0, sy, sidebar_w - 14.0, sy + SIDEBAR_ROW_H),
            if active { rgba(255, 255, 255, 1.0) } else { rgba(212, 214, 224, 0.88) },
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        g.hit_boxes.push(HitBox {
            x: 12.0,
            y: sy,
            w: sidebar_w - 24.0,
            h: SIDEBAR_ROW_H,
            action: SettingsAction::SelectSection(sec),
            slider: None,
        });
        sy += SIDEBAR_ROW_PITCH;
    }

    // Subtle status footer at bottom of sidebar
    draw_text_aligned(
        &dc,
        &r.f_small,
        &g.status_msg,
        rect(16.0, h - 34.0, sidebar_w - 16.0, h - 12.0),
        rgba(130, 136, 154, 0.78),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    // Right Content Pane Header (Category Title + 1-line Description + Reset Section)
    let px = sidebar_w + 24.0;
    let pw = (w - px - 24.0).max(260.0);
    let btn_w = 108.0_f32;
    let btn_x = px + pw - btn_w;
    let btn_r = rect(btn_x, 18.0, btn_x + btn_w, 46.0);
    let btn_hov = cur_x >= btn_r.left && cur_x <= btn_r.right && cur_y >= btn_r.top && cur_y <= btn_r.bottom;

    if is_searching {
        let matches = search_settings_entries(&g.search_query);
        let match_lbl = format!(
            "Search Results  ·  {} {}",
            matches.len(),
            if matches.len() == 1 { "match" } else { "matches" }
        );
        draw_text_aligned(&dc, &r.f_h1, &match_lbl, rect(px, 14.0, btn_x - 12.0, 40.0), rgba(255, 255, 255, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(&dc, &r.f_small, "Click any result to jump straight to its setting and auto-expand Advanced sections if needed.", rect(px, 41.0, btn_x - 12.0, 60.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);

        fill_rounded(&dc, btn_r, 10.0, if btn_hov { rgba(56, 189, 248, 0.22) } else { rgba(22, 22, 26, 1.0) });
        stroke_rounded(&dc, btn_r, 10.0, rgba(255, 255, 255, 0.08), 1.0);
        draw_text_aligned(&dc, &r.f_small, "Clear Search", btn_r, rgba(226, 232, 240, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox {
            x: btn_r.left,
            y: btn_r.top,
            w: btn_w,
            h: 28.0,
            action: SettingsAction::ClearSearch,
            slider: None,
        });
    } else {
        draw_text_aligned(&dc, &r.f_h1, g.section.title(), rect(px, 14.0, btn_x - 12.0, 40.0), rgba(255, 255, 255, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(&dc, &r.f_small, g.section.subtitle(), rect(px, 41.0, btn_x - 12.0, 60.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);

        fill_rounded(&dc, btn_r, 10.0, if btn_hov { rgba(244, 63, 94, 0.22) } else { rgba(22, 22, 26, 1.0) });
        stroke_rounded(&dc, btn_r, 10.0, rgba(255, 255, 255, 0.08), 1.0);
        draw_text_aligned(&dc, &r.f_small, "Reset Section", btn_r, if btn_hov { rgba(254, 205, 211, 1.0) } else { rgba(203, 213, 225, 0.92) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox {
            x: btn_r.left,
            y: btn_r.top,
            w: btn_w,
            h: 28.0,
            action: SettingsAction::ResetCurrentSection,
            slider: None,
        });
    }

    let body_top = 68.0;
    let body_bot = h - 14.0;
    let view_h = (body_bot - body_top).max(120.0);
    dc.PushAxisAlignedClip(&rect(px - 2.0, body_top, px + pw + 8.0, body_bot), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    let sec_u = g.section_trans_t.value.clamp(0.0, 1.0);
    let sec_ease = sec_u * sec_u * (3.0 - 2.0 * sec_u);
    let cy = body_top - g.scroll_y + (1.0 - sec_ease) * 7.0;
    let end_y = if is_searching {
        draw_search_results(&dc, &r, g, px, cy, pw - 4.0)
    } else {
        draw_active_section(&dc, &r, g, px, cy, pw - 4.0, cy)
    };
    dc.PopAxisAlignedClip();

    // Floating Gemini Model Dropdown Popover (drawn above clipped body when open)
    if !is_searching && g.ai_model_dropdown_open && g.section == SettingsSection::AiPhoneMascot {
        if let Some(trig_r) = g.ai_model_dropdown_rect {
            let models = g.config.effective_models();
            let row_h = 30.0_f32;
            let visible_rows = models.len().clamp(1, 7) as f32;
            let dd_h = visible_rows * row_h + 10.0;
            let space_below = body_bot - (trig_r.bottom + 4.0);
            let dd_top = if space_below >= dd_h || space_below >= 120.0 {
                trig_r.bottom + 4.0
            } else {
                (trig_r.top - dd_h - 4.0).max(body_top)
            };
            let dd_bot = (dd_top + dd_h).min(body_bot);
            let dd_r = rect(trig_r.left, dd_top, trig_r.right, dd_bot);
            g.ai_model_dropdown_rect = Some(dd_r);

            fill_rounded(&dc, dd_r, 12.0, rgba(16, 17, 22, 0.98));
            stroke_rounded(&dc, dd_r, 12.0, rgba(255, 255, 255, 0.14), 1.0);
            let inner_dd = rect(dd_r.left + 4.0, dd_r.top + 5.0, dd_r.right - 4.0, dd_r.bottom - 5.0);
            dc.PushAxisAlignedClip(&inner_dd, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let max_scroll = (models.len() as f32 * row_h - (inner_dd.bottom - inner_dd.top)).max(0.0);
            g.ai_model_dropdown_scroll = g.ai_model_dropdown_scroll.clamp(0.0, max_scroll);
            for (idx, m) in models.into_iter().enumerate() {
                let ry = inner_dd.top + idx as f32 * row_h - g.ai_model_dropdown_scroll;
                let rr = rect(inner_dd.left + 2.0, ry, inner_dd.right - 2.0, ry + row_h - 2.0);
                if rr.bottom < inner_dd.top || rr.top > inner_dd.bottom {
                    continue;
                }
                let sel = g.config.ai_model == m;
                let hov = cur_x >= rr.left && cur_x <= rr.right && cur_y >= rr.top && cur_y <= rr.bottom;
                if sel {
                    fill_rounded(&dc, rr, 7.0, rgba(99, 102, 241, 0.85));
                } else if hov {
                    fill_rounded(&dc, rr, 7.0, rgba(255, 255, 255, 0.08));
                }
                let lbl = if sel { format!("✓  {m}") } else { m.clone() };
                draw_text_aligned(&dc, &r.f_small, &lbl, rect(rr.left + 10.0, rr.top, rr.right - 10.0, rr.bottom), rgba(248, 250, 252, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                if rr.top >= inner_dd.top - 4.0 && rr.bottom <= inner_dd.bottom + 4.0 {
                    g.hit_boxes.push(HitBox { x: rr.left, y: rr.top.max(inner_dd.top), w: rr.right - rr.left, h: (rr.bottom - rr.top).max(16.0), action: SettingsAction::SetModelName(m), slider: None });
                }
            }
            dc.PopAxisAlignedClip();
            if max_scroll > 1.0 {
                let trk = SettingsScrollTrack {
                    right_x: dd_r.right - 3.0,
                    top_y: inner_dd.top + 2.0,
                    bot_y: inner_dd.bottom - 2.0,
                    view_h: inner_dd.bottom - inner_dd.top,
                    scroll: g.ai_model_dropdown_scroll,
                    max_scroll,
                };
                let drag = g.dragging_settings_scroll.is_some_and(|(is_dd, _)| is_dd);
                let hov = trk.hit_contains(cur_x, cur_y);
                crate::render::ui::oled_controls::draw_oled_scrollbar_visual(
                    &dc,
                    trk.right_x,
                    trk.top_y,
                    trk.bot_y,
                    trk.scroll,
                    trk.max_scroll,
                    trk.view_h,
                    if hov { 0.9 } else { 0.0 },
                    drag,
                    1.0,
                    None,
                );
                g.dd_scroll_track = Some(trk);
            }
        }
    }

    let total_h = (end_y - cy).max(0.0);
    g.max_scroll_y = (total_h - view_h + 16.0).max(0.0);
    g.scroll_y = g.scroll_y.clamp(0.0, g.max_scroll_y);

    // Resolve pending search jump scroll target once layout anchors are recorded
    if let Some(target_id) = g.pending_scroll_id.take() {
        if let Some(&(_, anchor_y, anchor_h)) = g.search_anchors.iter().find(|&&(id, _, _)| id == target_id) {
            let desired = (anchor_y - (view_h - anchor_h) * 0.30).clamp(0.0, g.max_scroll_y);
            g.target_scroll_y = Some(desired);
        }
    }

    if g.max_scroll_y > 4.0 {
        let trk = SettingsScrollTrack {
            right_x: w - 6.0,
            top_y: body_top + 6.0,
            bot_y: h - 6.0,
            view_h,
            scroll: g.scroll_y,
            max_scroll: g.max_scroll_y,
        };
        let drag = g.dragging_settings_scroll.is_some_and(|(is_dd, _)| !is_dd);
        let hov = trk.hit_contains(g.cursor_dip.0, g.cursor_dip.1);
        crate::render::ui::oled_controls::draw_oled_scrollbar_visual(
            &dc,
            trk.right_x,
            trk.top_y,
            trk.bot_y,
            trk.scroll,
            trk.max_scroll,
            trk.view_h,
            if hov { 0.9 } else { 0.0 },
            drag,
            1.0,
            None,
        );
        g.main_scroll_track = Some(trk);
    }

    dc.SetTransform(&Matrix3x2::identity());
    let _ = dc.EndDraw(None, None);
    let _ = r.swap_chain.Present(0, Default::default());
    g.renderer = Some(r);
}

#[inline]
fn dc_ref(dc: &ID2D1DeviceContext) -> &ID2D1DeviceContext {
    dc
}

unsafe fn draw_search_results(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
    let matches = search_settings_entries(&g.search_query);
    if matches.is_empty() {
        let empty_r = rect(x, y + 14.0, x + w, y + 132.0);
        draw_card_box(dc, empty_r);
        draw_text_aligned(
            dc,
            &r.f_h2,
            "No matching settings",
            rect(empty_r.left + 20.0, empty_r.top + 28.0, empty_r.right - 20.0, empty_r.top + 56.0),
            rgba(244, 244, 248, 0.94),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        draw_text_aligned(
            dc,
            &r.f_small,
            "Try another keyword such as theme, damping, ics, ocr, battery, hotkey, or monitor.",
            rect(empty_r.left + 24.0, empty_r.top + 60.0, empty_r.right - 24.0, empty_r.bottom - 20.0),
            rgba(148, 154, 174, 0.90),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            false,
        );
        return y + 146.0;
    }

    let (cur_x, cur_y) = g.cursor_dip;
    for entry in matches {
        let cat_title = entry.category.title();
        let cat_w = (cat_title.chars().count() as f32 * 6.4 + 20.0).clamp(72.0, 148.0);
        let adv_w = if entry.in_advanced_drawer.is_some() { 76.0 } else { 0.0 };
        let sub_h = measure_wrapped_text_h(&r.dwrite, &r.f_small, entry.subtitle, (w - 48.0).max(160.0)).max(16.0);
        let card_h = 12.0 + 22.0 + 5.0 + sub_h + 12.0;

        let card_r = rect(x, y, x + w, y + card_h);
        let hov = cur_x >= card_r.left && cur_x <= card_r.right && cur_y >= card_r.top && cur_y <= card_r.bottom;
        fill_rounded(
            dc,
            card_r,
            12.0,
            if hov { rgba(26, 27, 33, 1.0) } else { rgba(18, 18, 21, 1.0) },
        );
        stroke_rounded(
            dc,
            card_r,
            12.0,
            if hov { rgba(56, 189, 248, 0.45) } else { rgba(255, 255, 255, 0.055) },
            1.0,
        );

        // Category pill badge
        let cat_col = entry.category.badge_color();
        let cat_r = rect(x + 14.0, y + 11.0, x + 14.0 + cat_w, y + 32.0);
        fill_rounded(dc, cat_r, 7.0, rgba((cat_col.r * 255.0) as u8, (cat_col.g * 255.0) as u8, (cat_col.b * 255.0) as u8, 0.24));
        draw_text_aligned(dc, &r.f_small, cat_title, cat_r, rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);

        // Setting Title + optional Advanced pill
        let title_right = x + w - 16.0 - if adv_w > 0.0 { adv_w + 8.0 } else { 0.0 };
        draw_text_aligned(
            dc,
            &r.f_bold,
            entry.label,
            rect(cat_r.right + 10.0, y + 10.0, title_right, y + 33.0),
            rgba(248, 250, 252, 0.98),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );

        if entry.in_advanced_drawer.is_some() {
            let adv_r = rect(x + w - 14.0 - adv_w, y + 11.0, x + w - 14.0, y + 32.0);
            fill_rounded(dc, adv_r, 7.0, rgba(139, 92, 246, 0.20));
            stroke_rounded(dc, adv_r, 7.0, rgba(139, 92, 246, 0.36), 0.8);
            draw_text_aligned(dc, &r.f_small, "Advanced", adv_r, rgba(216, 180, 254, 0.98), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        }

        // 1-line explanatory subtitle
        draw_text_aligned(
            dc,
            &r.f_small,
            entry.subtitle,
            rect(x + 14.0, y + 38.0, x + w - 14.0, y + card_h - 10.0),
            rgba(148, 154, 174, 0.92),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            false,
        );

        g.hit_boxes.push(HitBox {
            x: card_r.left,
            y: card_r.top,
            w,
            h: card_h,
            action: SettingsAction::JumpSearchResult {
                category: entry.category,
                id: entry.id,
                drawer: entry.in_advanced_drawer,
            },
            slider: None,
        });

        y += card_h + 10.0;
    }
    y
}

pub(super) unsafe fn draw_active_section(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    cy_base: f32,
) -> f32 {
    match g.section {
        SettingsSection::General => general_appearance::draw_general(dc, r, g, x, y, w, cy_base),
        SettingsSection::Appearance => general_appearance::draw_appearance(dc, r, g, x, y, w, cy_base),
        SettingsSection::MotionAndFeel => general_appearance::draw_motion_and_feel(dc, r, g, x, y, w, cy_base),
        SettingsSection::MediaAndHud => media_ai_prayer::draw_media_and_hud(dc, r, g, x, y, w, cy_base),
        SettingsSection::WidgetsAndCalendar => media_ai_prayer::draw_widgets_and_calendar(dc, r, g, x, y, w, cy_base),
        SettingsSection::Productivity => phone_hud_lab::draw_productivity(dc, r, g, x, y, w, cy_base),
        SettingsSection::AiPhoneMascot => phone_hud_lab::draw_ai_phone_mascot(dc, r, g, x, y, w, cy_base),
        SettingsSection::ShortcutsDiagnostics => phone_hud_lab::draw_shortcuts_diagnostics(dc, r, g, x, y, w, cy_base),
    }
}
