use super::*;

mod general_appearance;
mod media_ai_prayer;
mod phone_hud_lab;


pub(super) unsafe fn render_settings(g: &mut SettingsBridge) {
    let Some(r) = g.renderer.take() else { return };
    g.hit_boxes.clear();
    g.page_drag_slots.clear();
    g.main_scroll_track = None;
    g.dd_scroll_track = None;

    let dc = r.dc.clone();
    let w = (r.w_px as f32 / r.dpi_scale).max(400.0);
    let h = (r.h_px as f32 / r.dpi_scale).max(320.0);
    crate::i18n::set_active_language(g.config.language);
    let sidebar_w = 226.0;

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

    // Left frameless OLED Sidebar with crisp colored rounded icon badges
    fill_rounded(&dc, rect(0.0, 0.0, sidebar_w, h), 0.0, rgba(10, 10, 13, 1.0));
    if let Some(div) = solid_brush(&dc, rgba(255, 255, 255, 0.06)) {
        dc.DrawLine(Vector2::new(sidebar_w, 0.0), Vector2::new(sidebar_w, h), &*div, 1.0, None);
    }

    if let Some(ref ico) = r.brand_icon {
        let ir = rect(20.0, 18.0, 56.0, 54.0);
        windows::Win32::Graphics::Direct2D::ID2D1RenderTarget::DrawBitmap(
            &dc,
            ico,
            Some(&ir),
            1.0,
            windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        draw_text_aligned(&dc, &r.f_h2, "Nens", rect(66.0, 17.0, sidebar_w - 14.0, 40.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(&dc, &r.f_small, "Control Studio · v1.3.0", rect(66.0, 38.0, sidebar_w - 14.0, 56.0), rgba(142, 142, 160, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    } else {
        draw_text_aligned(&dc, &r.f_h2, "Nens", rect(20.0, 18.0, sidebar_w - 16.0, 42.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(&dc, &r.f_small, "Control Studio · v1.3.0", rect(20.0, 40.0, sidebar_w - 16.0, 58.0), rgba(142, 142, 160, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    }

    let (cur_x, cur_y) = g.cursor_dip;
    let active_idx = SettingsSection::ALL.iter().position(|&s| s == g.section).unwrap_or(0);
    let target_pill_y = 72.0 + active_idx as f32 * 34.0;
    if (g.sidebar_pill_y.target - target_pill_y).abs() > 0.5 {
        g.sidebar_pill_y.target = target_pill_y;
        if g.config.motion_preset == MotionPreset::ReducedMotion {
            g.sidebar_pill_y.snap(target_pill_y);
        }
    }
    let pill_y = g.sidebar_pill_y.value.clamp(70.0, 72.0 + (SettingsSection::ALL.len() as f32 - 1.0) * 34.0);
    fill_rounded(&dc, rect(12.0, pill_y, sidebar_w - 12.0, pill_y + 31.5), 10.0, rgba(28, 30, 38, 1.0));

    let mut sy = 72.0;
    for sec in SettingsSection::ALL {
        let row_r = rect(12.0, sy, sidebar_w - 12.0, sy + 31.5);
        let active = g.section == sec;
        let hovered = cur_x >= row_r.left && cur_x <= row_r.right && cur_y >= row_r.top && cur_y <= row_r.bottom;
        if !active && hovered {
            fill_rounded(&dc, row_r, 10.0, rgba(255, 255, 255, 0.045));
        }
        // Colored rounded squircle icon badge (22x22)
        let icon_r = rect(20.0, sy + 4.5, 43.0, sy + 27.5);
        fill_rounded(&dc, icon_r, 7.0, sec.badge_color());
        draw_sidebar_glyph(&dc, sec, 31.5, sy + 16.0);

        draw_text_aligned(
            &dc,
            if active { &r.f_bold } else { &r.f_body },
            sec.title(),
            rect(53.0, sy, sidebar_w - 18.0, sy + 31.5),
            if active { rgba(255, 255, 255, 1.0) } else { rgba(212, 214, 224, 0.88) },
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        g.hit_boxes.push(HitBox {
            x: 12.0,
            y: sy,
            w: sidebar_w - 24.0,
            h: 31.5,
            action: SettingsAction::SelectSection(sec),
            slider: None,
        });
        sy += 34.0;
    }

    // Right Content Pane + Live Top Search Settings Bar + Per-Section Reset across tabs
    let px = sidebar_w + 24.0;
    let pw = (w - px - 24.0).max(260.0);
    let has_reset = g.section.to_config_section().is_some();
    let rst_w = if has_reset { 108.0 } else { 0.0 };
    let sr_w = 240.0f32.min((pw - 220.0 - rst_w).max(150.0));
    let sr_x = px + pw - sr_w - (if has_reset { rst_w + 8.0 } else { 0.0 });
    draw_text_aligned(&dc, &r.f_h1, g.section.title(), rect(px, 20.0, sr_x - 10.0, 50.0), rgba(255, 255, 255, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    if has_reset {
        let rst_x = px + pw - rst_w;
        let rst_r = rect(rst_x, 19.0, rst_x + rst_w, 47.0);
        let hov = cur_x >= rst_r.left && cur_x <= rst_r.right && cur_y >= rst_r.top && cur_y <= rst_r.bottom;
        fill_rounded(&dc, rst_r, 11.0, if hov { rgba(244, 63, 94, 0.22) } else { rgba(22, 22, 26, 1.0) });
        stroke_rounded(&dc, rst_r, 11.0, rgba(255, 255, 255, 0.08), 1.0);
        draw_text_aligned(&dc, &r.f_small, "Reset Section", rst_r, if hov { rgba(254, 205, 211, 1.0) } else { rgba(203, 213, 225, 0.92) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox {
            x: rst_r.left,
            y: rst_r.top,
            w: rst_w,
            h: 28.0,
            action: SettingsAction::ResetCurrentSection,
            slider: None,
        });
    }
    let sr_r = rect(sr_x, 19.0, sr_x + sr_w, 47.0);
    let sr_focused = g.focused == EditField::SearchSettings;
    fill_rounded(&dc, sr_r, 12.0, rgba(22, 22, 26, 1.0));
    stroke_rounded(
        &dc,
        sr_r,
        12.0,
        if sr_focused { rgba(10, 132, 255, 0.90) } else { rgba(255, 255, 255, 0.08) },
        if sr_focused { 1.3 } else { 1.0 },
    );
    let sr_disp = if g.search_query.is_empty() {
        "Search Settings..."
    } else {
        g.search_query.as_str()
    };
    draw_text_aligned(
        &dc,
        &r.f_small,
        sr_disp,
        rect(sr_r.left + 12.0, sr_r.top, sr_r.right - 26.0, sr_r.bottom),
        if g.search_query.is_empty() { rgba(130, 136, 154, 0.85) } else { rgba(244, 244, 248, 0.96) },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    g.hit_boxes.push(HitBox {
        x: sr_r.left,
        y: sr_r.top,
        w: sr_w - 24.0,
        h: 28.0,
        action: SettingsAction::FocusField(EditField::SearchSettings),
        slider: None,
    });
    if !g.search_query.is_empty() {
        let clr_r = rect(sr_r.right - 24.0, sr_r.top + 4.0, sr_r.right - 4.0, sr_r.bottom - 4.0);
        draw_text_aligned(&dc, &r.f_small, "×", clr_r, rgba(161, 161, 175, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: clr_r.left, y: clr_r.top, w: 20.0, h: 20.0, action: SettingsAction::ClearSearch, slider: None });
    }

    let body_top = 60.0;
    let body_bot = h - 14.0;

    // Section Body (clipped) with dynamic scroll height — no heavy footer bar (instant auto-save)
    let view_h = (body_bot - body_top).max(120.0);
    dc.PushAxisAlignedClip(&rect(px - 2.0, body_top, px + pw + 8.0, body_bot), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    let sec_u = g.section_trans_t.value.clamp(0.0, 1.0);
    let sec_ease = sec_u * sec_u * (3.0 - 2.0 * sec_u);
    let cy = body_top - g.scroll_y + (1.0 - sec_ease) * 7.0;
    let end_y = draw_active_section(&dc, &r, g, px, cy, pw - 4.0);
    dc.PopAxisAlignedClip();

    // Floating Gemini Model Dropdown Popover (drawn above clipped body when open)
    if g.ai_model_dropdown_open && g.section == SettingsSection::Ai {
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
            dc.PushAxisAlignedClip(&inner_dd, windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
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

    if !g.search_query.trim().is_empty() {
        let matches = search_settings_matches(&g.search_query);
        let row_h = 32.0f32;
        let pop_w = 320.0f32.min(pw);
        let pop_x = px + pw - pop_w;
        let pop_y = 52.0f32;
        let rows_n = matches.len().min(6).max(1);
        let pop_h = rows_n as f32 * row_h + 12.0;
        let pop_r = rect(pop_x, pop_y, pop_x + pop_w, pop_y + pop_h);
        fill_rounded(&dc, pop_r, 13.0, rgba(16, 16, 20, 0.98));
        stroke_rounded(&dc, pop_r, 13.0, rgba(255, 255, 255, 0.14), 1.0);
        if matches.is_empty() {
            draw_text_aligned(&dc, &r.f_small, "No matching settings", pop_r, rgba(142, 148, 168, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        } else {
            for (mi, (title, _kw, sec)) in matches.iter().take(6).enumerate() {
                let ry = pop_y + 6.0 + mi as f32 * row_h;
                let rr = rect(pop_x + 6.0, ry, pop_x + pop_w - 6.0, ry + row_h - 2.0);
                fill_rounded(&dc, rr, 8.0, rgba(26, 26, 32, 0.94));
                draw_text_aligned(&dc, &r.f_small, title, rect(rr.left + 10.0, ry, rr.right - 98.0, ry + row_h - 2.0), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(&dc, &r.f_small, sec.title(), rect(rr.right - 96.0, ry, rr.right - 8.0, ry + row_h - 2.0), rgba(125, 211, 252, 0.92), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
                g.hit_boxes.push(HitBox {
                    x: rr.left,
                    y: rr.top,
                    w: rr.right - rr.left,
                    h: row_h - 2.0,
                    action: SettingsAction::JumpSearchResult(*sec),
                    slider: None,
                });
            }
        }
    }

    let total_h = (end_y - cy).max(0.0);
    g.max_scroll_y = (total_h - view_h + 16.0).max(0.0);
    g.scroll_y = g.scroll_y.clamp(0.0, g.max_scroll_y);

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

pub(super) unsafe fn draw_active_section(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
) -> f32 {
    match g.section {
        SettingsSection::General => general_appearance::draw_general(dc, r, g, x, y, w),
        SettingsSection::DisplayAutoHide => general_appearance::draw_display_auto_hide(dc, r, g, x, y, w),
        SettingsSection::Appearance => general_appearance::draw_appearance(dc, r, g, x, y, w),
        SettingsSection::Pages => general_appearance::draw_pages(dc, r, g, x, y, w),
        SettingsSection::Widgets => general_appearance::draw_widgets(dc, r, g, x, y, w),
        SettingsSection::Calendar => phone_hud_lab::draw_calendar(dc, r, g, x, y, w),
        SettingsSection::MusicLyrics => media_ai_prayer::draw_music_lyrics(dc, r, g, x, y, w),
        SettingsSection::Ai => media_ai_prayer::draw_ai(dc, r, g, x, y, w),
        SettingsSection::Prayer => media_ai_prayer::draw_prayer(dc, r, g, x, y, w),
        SettingsSection::ShelfClipboard => media_ai_prayer::draw_shelf_clipboard(dc, r, g, x, y, w),
        SettingsSection::Recorder => media_ai_prayer::draw_recorder(dc, r, g, x, y, w),
        SettingsSection::PhoneDrop => phone_hud_lab::draw_phone_drop(dc, r, g, x, y, w),
        SettingsSection::HudPopups => phone_hud_lab::draw_hud_popups(dc, r, g, x, y, w),
        SettingsSection::Diagnostics => phone_hud_lab::draw_diagnostics(dc, r, g, x, y, w),
        SettingsSection::TestLab => phone_hud_lab::draw_test_lab(dc, r, g, x, y, w),
    }
}
