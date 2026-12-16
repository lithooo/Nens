use super::*;

pub(super) unsafe fn render_settings(g: &mut SettingsBridge) {
    let Some(r) = g.renderer.take() else { return };
    g.hit_boxes.clear();
    g.page_drag_slots.clear();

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
    if let Ok(div) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.06), None) {
        dc.DrawLine(Vector2::new(sidebar_w, 0.0), Vector2::new(sidebar_w, h), &div, 1.0, None);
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
        draw_text_aligned(&dc, &r.f_small, "Control Studio · v1.1.0", rect(66.0, 38.0, sidebar_w - 14.0, 56.0), rgba(142, 142, 160, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    } else {
        draw_text_aligned(&dc, &r.f_h2, "Nens", rect(20.0, 18.0, sidebar_w - 16.0, 42.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(&dc, &r.f_small, "Control Studio · v1.1.0", rect(20.0, 40.0, sidebar_w - 16.0, 58.0), rgba(142, 142, 160, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    }

    let (cur_x, cur_y) = g.cursor_dip;
    let active_idx = SettingsSection::ALL.iter().position(|&s| s == g.section).unwrap_or(0);
    let target_pill_y = 72.0 + active_idx as f32 * 38.0;
    if (g.sidebar_pill_y.target - target_pill_y).abs() > 0.5 {
        g.sidebar_pill_y.target = target_pill_y;
        if g.config.motion_preset == MotionPreset::ReducedMotion {
            g.sidebar_pill_y.snap(target_pill_y);
        }
    }
    let pill_y = g.sidebar_pill_y.value.clamp(70.0, 72.0 + (SettingsSection::ALL.len() as f32 - 1.0) * 38.0);
    fill_rounded(&dc, rect(12.0, pill_y, sidebar_w - 12.0, pill_y + 35.0), 10.0, rgba(28, 30, 38, 1.0));

    let mut sy = 72.0;
    for sec in SettingsSection::ALL {
        let row_r = rect(12.0, sy, sidebar_w - 12.0, sy + 35.0);
        let active = g.section == sec;
        let hovered = cur_x >= row_r.left && cur_x <= row_r.right && cur_y >= row_r.top && cur_y <= row_r.bottom;
        if !active && hovered {
            fill_rounded(&dc, row_r, 10.0, rgba(255, 255, 255, 0.045));
        }
        // Colored rounded squircle icon badge (24x24)
        let icon_r = rect(20.0, sy + 5.5, 44.0, sy + 29.5);
        fill_rounded(&dc, icon_r, 7.0, sec.badge_color());
        draw_sidebar_glyph(&dc, sec, 32.0, sy + 17.5);

        draw_text_aligned(
            &dc,
            if active { &r.f_bold } else { &r.f_body },
            sec.title(),
            rect(54.0, sy, sidebar_w - 18.0, sy + 35.0),
            if active { rgba(255, 255, 255, 1.0) } else { rgba(212, 214, 224, 0.88) },
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        g.hit_boxes.push(HitBox {
            x: 12.0,
            y: sy,
            w: sidebar_w - 24.0,
            h: 35.0,
            action: SettingsAction::SelectSection(sec),
            slider: None,
        });
        sy += 38.0;
    }

    // Right Content Pane + Live Top Search Settings Bar across all 13 tabs
    let px = sidebar_w + 24.0;
    let pw = (w - px - 24.0).max(260.0);
    draw_text_aligned(&dc, &r.f_h1, g.section.title(), rect(px, 20.0, px + 260.0, 50.0), rgba(255, 255, 255, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);

    let sr_w = 264.0f32.min((pw - 200.0).max(160.0));
    let sr_x = px + pw - sr_w;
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
        let track_h = view_h - 12.0;
        let thumb_h = ((view_h / (total_h + 16.0)) * track_h).clamp(26.0, track_h);
        let ratio = (g.scroll_y / g.max_scroll_y).clamp(0.0, 1.0);
        let ty = body_top + 6.0 + ratio * (track_h - thumb_h);
        let tx = w - 10.0;
        fill_rounded(&dc, rect(tx, ty, tx + 4.0, ty + thumb_h), 2.0, rgba(255, 255, 255, 0.24));
    }

    dc.SetTransform(&Matrix3x2::identity());
    let _ = dc.EndDraw(None, None);
    let _ = r.swap_chain.Present(1, Default::default());
    g.renderer = Some(r);
}

pub(super) unsafe fn draw_active_section(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
    match g.section {
        SettingsSection::General => {
            // Compact right-aligned Segmented Control for Language (English | العربية)
            draw_card_box(dc, rect(x, y, x + w, y + 50.0));
            draw_text_aligned(
                dc,
                &r.f_body,
                "Interface Language",
                rect(x + 16.0, y, x + w - 210.0, y + 50.0),
                rgba(244, 244, 248, 0.96),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let seg_w = 176.0_f32;
            let seg_x = x + w - seg_w - 14.0;
            let seg_track = rect(seg_x, y + 9.0, seg_x + seg_w, y + 41.0);
            fill_rounded(dc, seg_track, 10.0, rgba(26, 27, 34, 1.0));
            stroke_rounded(dc, seg_track, 10.0, rgba(255, 255, 255, 0.08), 1.0);
            let item_w = (seg_w - 4.0) * 0.5;
            for (idx, (lbl, target_lang)) in [("English", AppLanguage::En), ("العربية", AppLanguage::Ar)]
                .into_iter()
                .enumerate()
            {
                let bx = seg_track.left + 2.0 + idx as f32 * item_w;
                let br = rect(bx, seg_track.top + 2.0, bx + item_w, seg_track.bottom - 2.0);
                let sel = g.config.language == target_lang;
                if sel {
                    fill_rounded(dc, br, 8.0, rgba(10, 132, 255, 0.90));
                }
                draw_text_bi(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    lbl,
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.72 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                    target_lang == AppLanguage::Ar,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: item_w,
                    h: 28.0,
                    action: SettingsAction::SetLanguage(target_lang),
                    slider: None,
                });
            }
            y += 62.0;

            y = draw_card_header(dc, r, x, y, "Startup, Behavior & Quick Actions");
            let card_r = rect(x, y, x + w, y + 340.0);
            draw_card_box(dc, card_r);
            draw_toggle_row(dc, r, g, x, y, w, "Launch Nens at Windows Login", g.config.launch_at_startup, SettingsAction::ToggleStartup, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Remember Last Active Tab (Off = Always Open Media Tab)", g.config.remember_last_tab, SettingsAction::ToggleRememberLastTab, true);
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Daily Glance Welcome Pill (First Unlock / Launch of Day)", g.config.daily_glance_enabled, SettingsAction::ToggleDailyGlance, true);
            draw_button_row(dc, r, g, x, y + 144.0, w, "Preview Daily Glance Pill (Hijri + Date + Next Prayer)", "Preview", SettingsAction::PreviewDailyGlance, true);
            draw_info_row(dc, r, x, y + 192.0, w, "Open Ask Gemini Shortcut", &g.config.ai_hotkey.display_string(), true);
            draw_info_row(dc, r, x, y + 240.0, w, "Screen Snip to AI Shortcut", &g.config.snip_hotkey.display_string(), true);
            draw_info_row(dc, r, x, y + 288.0, w, "Recorder Studio Shortcut", &g.config.recorder_hotkey.display_string(), false);
            y += 356.0;

            y = draw_card_header(dc, r, x, y, "How Hover & Auto-Hide Work");
            let c2 = rect(x, y, x + w, y + 86.0);
            draw_card_box(dc, c2);
            draw_text_aligned(
                dc,
                &r.f_small,
                "Nens stays cleanly hidden above your screen top bezel at ~0% CPU until you hover the top-center edge, receive a Smart HUD/Prayer alert, drop files, or trigger a shortcut. Click outside anywhere when unpinned to collapse immediately, or tap the Pin icon inside to keep it open.",
                rect(x + 16.0, y + 12.0, x + w - 16.0, y + 76.0),
                rgba(165, 172, 190, 1.0),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
            );
            y += 96.0;

            y = draw_card_header(dc, r, x, y, "UI Sound Profile, Updates & Backup");
            let card4_h = 424.0_f32;
            draw_card_box(dc, rect(x, y, x + w, y + card4_h));
            draw_text_aligned(
                dc,
                &r.f_body,
                "UI Sound Profile (Live Preview)",
                rect(x + 16.0, y + 6.0, x + w - 16.0, y + 32.0),
                rgba(244, 244, 248, 1.0),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let prof_gap = 6.0_f32;
            let prof_w = (w - 32.0 - prof_gap * 4.0) / 5.0;
            for (idx, prof) in UiSoundProfile::ALL.into_iter().enumerate() {
                let bx = x + 16.0 + idx as f32 * (prof_w + prof_gap);
                let br = rect(bx, y + 38.0, bx + prof_w, y + 72.0);
                let sel = g.config.ui_sound_profile == prof;
                fill_rounded(
                    dc,
                    br,
                    9.0,
                    if sel {
                        rgba(10, 132, 255, 0.90)
                    } else {
                        rgba(26, 26, 29, 1.0)
                    },
                );
                draw_text_aligned(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    prof.label(),
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: prof_w,
                    h: 34.0,
                    action: SettingsAction::SetUiSoundProfile(prof),
                    slider: None,
                });
            }
            draw_row_divider(dc, x, y + 84.0, w);
            draw_slider_row(
                dc, r, g, x, y + 86.0, w,
                "UI Sound Volume",
                g.config.ui_sound_volume.clamp(0.0, 1.0),
                &format!("{}%", (g.config.ui_sound_volume * 100.0).round() as i32),
                SliderKind::UiSoundVolume,
                true,
            );
            draw_button_row(dc, r, g, x, y + 134.0, w, "Preview Active Sound Profile", "Test Sound", SettingsAction::TestUiMicroSound, true);
            draw_toggle_row(dc, r, g, x, y + 182.0, w, "Check GitHub Releases for Nens Updates on Startup", g.config.check_updates_on_startup, SettingsAction::ToggleCheckUpdatesOnStartup, true);
            draw_button_row(dc, r, g, x, y + 230.0, w, "Check GitHub Releases Now", "Check Updates", SettingsAction::CheckUpdatesNow, true);
            draw_button_row(dc, r, g, x, y + 278.0, w, "Launch 3-Step First-Run Onboarding Wizard", "Replay Intro", SettingsAction::ReplayOnboarding, true);
            draw_button_row(dc, r, g, x, y + 326.0, w, "Export Full Settings Backup (.json)", "Export Backup", SettingsAction::ExportBackupJson, true);
            draw_button_row(dc, r, g, x, y + 374.0, w, "Import Settings Backup (.json)", "Import Backup", SettingsAction::ImportBackupJson, false);
            y += card4_h + 16.0;
        }
        SettingsSection::DisplayAutoHide => {
            let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            y = draw_card_header(dc, r, x, y, "Target Display & Notch Placement Preview");
            let diag_h = 152.0_f32;
            let mon_card_h = diag_h + 98.0;
            draw_card_box(dc, rect(x, y, x + w, y + mon_card_h));
            let stage_r = rect(x + 12.0, y + 12.0, x + w - 12.0, y + diag_h - 6.0);
            fill_rounded(dc, stage_r, 12.0, rgba(10, 10, 13, 1.0));

            let mons = g.monitors.clone();
            let count = mons.len().max(1);
            let gap = 14.0_f32;
            let avail_w = (stage_r.right - stage_r.left - 32.0 - gap * (count as f32 - 1.0)).max(80.0);
            let box_w = (avail_w / count as f32).clamp(96.0, 210.0);
            let box_h = 84.0_f32;
            let total_w = box_w * count as f32 + gap * (count as f32 - 1.0);
            let start_mx = (stage_r.left + stage_r.right - total_w) * 0.5;
            let top_my = stage_r.top + 12.0;

            for (i, m) in mons.iter().enumerate() {
                let mx = start_mx + i as f32 * (box_w + gap);
                let mr = rect(mx, top_my, mx + box_w, top_my + box_h);
                let sel = g.config.monitor_index == i;
                fill_rounded(
                    dc,
                    mr,
                    10.0,
                    if sel { rgba(14, 165, 233, 0.14) } else { rgba(24, 25, 32, 1.0) },
                );
                stroke_rounded(
                    dc,
                    mr,
                    10.0,
                    if sel { rgba(56, 189, 248, 0.90) } else { rgba(255, 255, 255, 0.12) },
                    if sel { 1.8 } else { 1.0 },
                );
                // Live animated miniature Notch inside active monitor diagram
                let mcx = (mr.left + mr.right) * 0.5;
                if sel {
                    let cyc = (anim_s * 1.15) % 3.2;
                    let reveal = if cyc < 2.2 {
                        let u = (cyc / 0.55).clamp(0.0, 1.0);
                        0.5 - 0.5 * (std::f32::consts::PI * u).cos()
                    } else {
                        let u = ((cyc - 2.2) / 0.45).clamp(0.0, 1.0);
                        0.5 + 0.5 * (std::f32::consts::PI * u).cos()
                    };
                    let top_gap = if g.config.shape_mode == NotchShapeMode::DynamicIsland {
                        3.5 + (g.config.top_offset_px * 0.18).min(5.0)
                    } else {
                        1.5
                    };
                    if g.config.top_edge_hint && reveal < 0.25 {
                        let hw = (g.config.hidden_trigger_width_px * 0.24).clamp(16.0, box_w * 0.45);
                        fill_rounded(
                            dc,
                            rect(mcx - hw * 0.5, mr.top + 2.0, mcx + hw * 0.5, mr.top + 4.0),
                            1.0,
                            rgba(186, 230, 253, g.config.top_edge_hint_opacity.clamp(0.15, 0.95) * (1.0 - reveal * 3.0)),
                        );
                    }
                    let base_nw = (box_w * 0.28 * g.config.notch_width_scale.clamp(0.85, 1.25)).max(24.0);
                    let nw = base_nw + 14.0 * reveal;
                    let nh = 4.0 + 5.5 * reveal;
                    fill_rounded(
                        dc,
                        rect(mcx - nw * 0.5, mr.top + top_gap, mcx + nw * 0.5, mr.top + top_gap + nh),
                        4.5,
                        rgba(0, 0, 0, 1.0),
                    );
                    if reveal > 0.35 {
                        if let Ok(dot) = dc.CreateSolidColorBrush(&rgba(56, 189, 248, 0.9 * reveal), None) {
                            dc.FillEllipse(
                                &D2D1_ELLIPSE { point: Vector2::new(mcx + nw * 0.5 - 5.0, mr.top + top_gap + nh * 0.5), radiusX: 1.5, radiusY: 1.5 },
                                &dot,
                            );
                        }
                    }
                }
                // Monitor stand glyph
                fill_rounded(dc, rect(mcx - 14.0, mr.bottom + 3.0, mcx + 14.0, mr.bottom + 6.0), 1.5, rgba(255, 255, 255, if sel { 0.42 } else { 0.18 }));

                let mw = m.rect.right - m.rect.left;
                let mh = m.rect.bottom - m.rect.top;
                draw_text_aligned(
                    dc,
                    &r.f_h1,
                    &format!("{}", i + 1),
                    rect(mr.left, mr.top + 16.0, mr.right, mr.top + 46.0),
                    if sel { rgba(125, 211, 252, 1.0) } else { rgba(244, 244, 248, 0.90) },
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                let res_lbl = if m.is_primary {
                    format!("{mw} × {mh} · Primary")
                } else {
                    format!("{mw} × {mh}")
                };
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    &res_lbl,
                    rect(mr.left + 4.0, mr.top + 50.0, mr.right - 4.0, mr.bottom - 6.0),
                    rgba(176, 184, 202, 0.94),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: mr.left,
                    y: mr.top,
                    w: box_w,
                    h: box_h + 8.0,
                    action: SettingsAction::SelectDisplay(i),
                    slider: None,
                });
            }

            let hint_lbl = format!(
                "Expanded: {} · Width {}% · Bezel Gap {}px · Top-Edge Hint {}",
                g.config.expanded_size_preset.label(),
                (g.config.notch_width_scale * 100.0).round() as i32,
                g.config.top_offset_px.round() as i32,
                if g.config.top_edge_hint { "On" } else { "Off" }
            );
            draw_text_aligned(
                dc,
                &r.f_small,
                &hint_lbl,
                rect(stage_r.left + 12.0, stage_r.bottom - 22.0, stage_r.right - 12.0, stage_r.bottom - 4.0),
                rgba(156, 166, 186, 0.92),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );

            let fol_y = y + diag_h;
            draw_row_divider(dc, x, fol_y, w);
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                fol_y,
                w,
                "Follow Active Monitor Automatically",
                g.config.follow_active_monitor,
                SettingsAction::ToggleFollowMonitor,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                fol_y + 48.0,
                w,
                "Liquid Droplet Elastic Transition Across Monitors",
                g.config.monitor_droplet_transition,
                SettingsAction::ToggleMonitorDroplet,
                false,
            );
            y += mon_card_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Unified Expanded Notch Size (Consistent Across All Tabs)");
            draw_card_box(dc, rect(x, y, x + w, y + 150.0));
            let ep_w = (w - 30.0) / 3.0;
            for (idx, preset) in ExpandedSizePreset::all().into_iter().enumerate() {
                let bx = x + 12.0 + idx as f32 * (ep_w + 3.0);
                let br = rect(bx, y + 10.0, bx + ep_w, y + 44.0);
                let sel = g.config.expanded_size_preset == preset
                    && g.config.expanded_width_override < 420.0
                    && g.config.expanded_height_override < 180.0;
                fill_rounded(dc, br, 8.0, if sel { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.06) });
                let lbl = match preset {
                    ExpandedSizePreset::Compact => format!("{} (570×288)", preset.label()),
                    ExpandedSizePreset::Standard => format!("{} (660×340)", preset.label()),
                    ExpandedSizePreset::Spacious => format!("{} (740×404)", preset.label()),
                };
                draw_text_aligned(dc, &r.f_small, &lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: ep_w, h: 34.0, action: SettingsAction::SetExpandedSizePreset(preset), slider: None });
            }
            draw_row_divider(dc, x, y + 52.0, w);
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 54.0,
                w,
                "Custom Expanded Width (0 = Preset)",
                if g.config.expanded_width_override < 420.0 {
                    0.0
                } else {
                    ((g.config.expanded_width_override - 440.0) / (880.0 - 440.0)).clamp(0.0, 1.0)
                },
                &if g.config.expanded_width_override < 420.0 {
                    "Auto".to_string()
                } else {
                    format!("{}px", g.config.expanded_width_override.round() as i32)
                },
                SliderKind::ExpandedWidthOverride,
                true,
            );
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 102.0,
                w,
                "Custom Expanded Height (0 = Preset)",
                if g.config.expanded_height_override < 180.0 {
                    0.0
                } else {
                    ((g.config.expanded_height_override - 220.0) / (460.0 - 220.0)).clamp(0.0, 1.0)
                },
                &if g.config.expanded_height_override < 180.0 {
                    "Auto".to_string()
                } else {
                    format!("{}px", g.config.expanded_height_override.round() as i32)
                },
                SliderKind::ExpandedHeightOverride,
                false,
            );
            y += 166.0;

            y = draw_card_header(dc, r, x, y, "Global Scale, Offset & Typography");
            draw_card_box(dc, rect(x, y, x + w, y + 200.0));
            let presets: [(&str, Option<f32>); 5] = [
                ("Auto", None),
                ("100%", Some(1.0)),
                ("115%", Some(1.15)),
                ("130%", Some(1.30)),
                ("150%", Some(1.50)),
            ];
            let seg_x = x + 12.0;
            let seg_w = w - 24.0;
            let bw = seg_w / 5.0;
            for (idx, (lbl, val)) in presets.into_iter().enumerate() {
                let bx = seg_x + idx as f32 * bw;
                let br = rect(bx + 2.0, y + 10.0, bx + bw - 2.0, y + 44.0);
                let active = match val {
                    None => g.config.scale_auto,
                    Some(v) => !g.config.scale_auto && (g.config.notch_scale - v).abs() < 0.03,
                };
                fill_rounded(dc, br, 8.0, if active { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.06) });
                draw_text_aligned(dc, &r.f_bold, lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: bw - 4.0, h: 34.0, action: SettingsAction::SetScalePreset(val), slider: None });
            }
            draw_row_divider(dc, x, y + 54.0, w);
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 56.0,
                w,
                "Notch Width Factor",
                ((g.config.notch_width_scale - 0.85) / (1.25 - 0.85)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.notch_width_scale * 100.0).round() as i32),
                SliderKind::WidthScale,
                true,
            );
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 104.0,
                w,
                "UI Font Size Scale",
                ((g.config.font_scale - 0.85) / (1.25 - 0.85)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.font_scale * 100.0).round() as i32),
                SliderKind::FontScale,
                true,
            );
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 152.0,
                w,
                "Top Bezel Gap Offset",
                (g.config.top_offset_px / 24.0).clamp(0.0, 1.0),
                &format!("{}px", g.config.top_offset_px.round() as i32),
                SliderKind::TopOffsetPx,
                false,
            );
            y += 216.0;

            y = draw_card_header(dc, r, x, y, "Auto-Hide Timers & Thin-Line Intent Trigger");
            draw_card_box(dc, rect(x, y, x + w, y + 432.0));
            draw_stepper_row(
                dc, r, g, x, y, w,
                "Hover-to-Open Intent Dwell (Bezel Line)",
                &format!("{}ms", g.config.hover_open_delay_ms),
                SettingsAction::AdjustHoverOpenDelay(-20),
                SettingsAction::AdjustHoverOpenDelay(20),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 48.0, w,
                "Thin-Line Trigger Width (When Hidden)",
                &format!("{:.0}px", g.config.hidden_trigger_width_px),
                SettingsAction::AdjustHiddenTriggerWidth(-8.0),
                SettingsAction::AdjustHiddenTriggerWidth(8.0),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 96.0, w,
                "Thin-Line Trigger Height (Top Edge)",
                &format!("{:.0}px", g.config.hidden_trigger_height_px),
                SettingsAction::AdjustHiddenTriggerHeight(-1.0),
                SettingsAction::AdjustHiddenTriggerHeight(1.0),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 144.0, w,
                "Hover-Leave Collapse Delay (Expanded -> Pill)",
                &format!("{:.1}s", g.config.collapse_delay_secs),
                SettingsAction::AdjustCollapseDelay(-0.5),
                SettingsAction::AdjustCollapseDelay(0.5),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 192.0, w,
                "Normal Pill Hide Delay (Pill -> Hidden)",
                &format!("{:.1}s", g.config.hide_delay_secs),
                SettingsAction::AdjustHideDelay(-0.5),
                SettingsAction::AdjustHideDelay(0.5),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 240.0, w,
                "Outside-Click Hide Delay (Instant Collapse -> Hidden)",
                &format!("{:.1}s", g.config.outside_click_hide_delay_secs),
                SettingsAction::AdjustOutsideClickHideDelay(-0.5),
                SettingsAction::AdjustOutsideClickHideDelay(0.5),
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 288.0, w,
                "Subtle Top-Edge Bezel Indicator Line When Hidden",
                g.config.top_edge_hint,
                SettingsAction::ToggleTopEdgeHint,
                true,
            );
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 336.0,
                w,
                "Top-Edge Hint Opacity",
                ((g.config.top_edge_hint_opacity - 0.05) / 0.95).clamp(0.0, 1.0),
                &format!("{}%", (g.config.top_edge_hint_opacity * 100.0).round() as i32),
                SliderKind::TopEdgeHintOpacity,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 384.0, w,
                "Automatically Hide Behind Fullscreen Apps",
                g.config.hide_in_fullscreen,
                SettingsAction::ToggleHideFullscreen,
                false,
            );
            y += 448.0;

            y = draw_card_header(dc, r, x, y, "Closed-Notch Scroll Gesture & Gaming Mode");
            let gm_card_h = 134.0_f32;
            draw_card_box(dc, rect(x, y, x + w, y + gm_card_h));
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y,
                w,
                "Gaming Mode (Hide Notch, Toasts & Side Islands in Fullscreen Games)",
                g.config.gaming_mode_enabled,
                SettingsAction::ToggleGamingMode,
                true,
            );
            draw_text_aligned(
                dc,
                &r.f_body,
                "Closed-Notch Scroll Wheel Gesture",
                rect(x + 16.0, y + 52.0, x + w - 16.0, y + 78.0),
                rgba(244, 244, 248, 1.0),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let scr_gap = 6.0_f32;
            let scr_w = (w - 32.0 - scr_gap * 4.0) / 5.0;
            for (idx, act) in ClosedNotchScrollAction::ALL.into_iter().enumerate() {
                let bx = x + 16.0 + idx as f32 * (scr_w + scr_gap);
                let br = rect(bx, y + 84.0, bx + scr_w, y + 118.0);
                let sel = g.config.closed_notch_scroll_action == act;
                fill_rounded(
                    dc,
                    br,
                    9.0,
                    if sel {
                        rgba(10, 132, 255, 0.90)
                    } else {
                        rgba(26, 26, 29, 1.0)
                    },
                );
                draw_text_aligned(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    act.label(),
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: scr_w,
                    h: 34.0,
                    action: SettingsAction::SetClosedNotchScrollAction(act),
                    slider: None,
                });
            }
            y += gm_card_h + 16.0;
        }
        SettingsSection::Appearance => {
            let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            let (cur_x, cur_y) = g.cursor_dip;

            // Side-by-side Classic vs Floating Notch Shape Preview Cards (Live Animated)
            y = draw_card_header(dc, r, x, y, "Notch Shape · Live Preview");
            let shape_h = 128.0_f32;
            let card_w = (w - 12.0) * 0.5;
            for (idx, (mode, title_lbl, sub_lbl)) in [
                (NotchShapeMode::MacBookNotch, "Classic", "Attached to top screen bezel"),
                (NotchShapeMode::DynamicIsland, "Floating", "Detached island w/ soft shadow"),
            ]
            .into_iter()
            .enumerate()
            {
                let cx0 = x + idx as f32 * (card_w + 12.0);
                let cr = rect(cx0, y, cx0 + card_w, y + shape_h);
                let sel = g.config.shape_mode == mode;
                fill_rounded(dc, cr, 14.0, if sel { rgba(24, 24, 30, 1.0) } else { rgba(18, 18, 20, 1.0) });
                stroke_rounded(
                    dc,
                    cr,
                    14.0,
                    if sel { rgba(139, 92, 246, 0.92) } else { rgba(255, 255, 255, 0.08) },
                    if sel { 1.8 } else { 1.0 },
                );
                // Miniature desktop bezel illustration with live morphing Notch
                let bezel = rect(cx0 + 14.0, y + 12.0, cx0 + card_w - 14.0, y + 70.0);
                fill_rounded(dc, bezel, 10.0, rgba(10, 10, 13, 1.0));
                let ncx = (bezel.left + bezel.right) * 0.5;
                let morph = 0.5 - 0.5 * (anim_s * 1.55 + idx as f32 * 0.65).cos();
                let nw = 84.0 + 38.0 * morph;
                let nh = 17.0 + 3.0 * morph;
                let is_float = mode == NotchShapeMode::DynamicIsland;
                let nt = if is_float { bezel.top + 9.0 - 1.5 * morph } else { bezel.top };
                if is_float {
                    fill_rounded(dc, rect(ncx - nw * 0.5 - 3.0, nt + 3.0, ncx + nw * 0.5 + 3.0, nt + nh + 6.0), 10.0, rgba(0, 0, 0, 0.55));
                }
                fill_rounded(dc, rect(ncx - nw * 0.5, nt, ncx + nw * 0.5, nt + nh), if is_float { 10.0 } else { 8.0 }, rgba(0, 0, 0, 1.0));
                if is_float {
                    stroke_rounded(dc, rect(ncx - nw * 0.5, nt, ncx + nw * 0.5, nt + nh), 10.0, rgba(255, 255, 255, 0.14), 0.8);
                }
                // Tiny animated equalizer bars inside mini notch preview
                for b in 0..3usize {
                    let bh = 3.0 + 5.5 * ((anim_s * 5.2 + b as f32 * 1.4).sin().abs()) * morph;
                    let bx = ncx + nw * 0.5 - 18.0 + b as f32 * 3.8;
                    let by_mid = nt + nh * 0.5;
                    fill_rounded(dc, rect(bx, by_mid - bh * 0.5, bx + 2.0, by_mid + bh * 0.5), 1.0, rgba(139, 92, 246, 0.55 + 0.45 * morph));
                }
                if g.config.privacy_indicators_enabled {
                    if let Ok(cam_dot) = dc.CreateSolidColorBrush(&rgba(48, 209, 88, 0.88 + 0.12 * morph), None) {
                        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(ncx - nw * 0.5 + 10.0, nt + nh * 0.5), radiusX: 2.2, radiusY: 2.2 }, &cam_dot);
                    }
                    if let Ok(mic_dot) = dc.CreateSolidColorBrush(&rgba(255, 159, 10, 0.86), None) {
                        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(ncx - nw * 0.5 + 17.5, nt + nh * 0.5), radiusX: 2.2, radiusY: 2.2 }, &mic_dot);
                    }
                }
                draw_text_aligned(dc, &r.f_bold, title_lbl, rect(cx0 + 14.0, y + 76.0, cx0 + card_w - 14.0, y + 97.0), rgba(248, 250, 252, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &r.f_small, sub_lbl, rect(cx0 + 14.0, y + 97.0, cx0 + card_w - 14.0, y + 118.0), rgba(162, 168, 186, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                g.hit_boxes.push(HitBox { x: cr.left, y: cr.top, w: card_w, h: shape_h, action: SettingsAction::SetShapeMode(mode), slider: None });
            }
            y += shape_h + 16.0;

            y = draw_card_header(dc, r, x, y, "OLED Classic Solid Black & Media-Only Ambient Glow");
            draw_card_box(dc, rect(x, y, x + w, y + 102.0));
            let swatch_r = rect(x + 14.0, y + 11.0, x + 56.0, y + 43.0);
            fill_rounded(dc, swatch_r, 8.0, rgba(0, 0, 0, 1.0));
            stroke_rounded(dc, swatch_r, 8.0, rgba(255, 255, 255, 0.25), 1.0);
            draw_text_aligned(
                dc,
                &r.f_bold,
                "Classic Solid Black · Pure #000000 OLED Across Non-Media Tabs",
                rect(x + 70.0, y, x + w - 84.0, y + 54.0),
                rgba(244, 244, 248, 0.96),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let act_r = rect(x + w - 76.0, y + 14.0, x + w - 14.0, y + 40.0);
            fill_rounded(dc, act_r, 8.0, rgba(50, 215, 75, 0.20));
            stroke_rounded(dc, act_r, 8.0, rgba(50, 215, 75, 0.45), 1.0);
            draw_text_aligned(dc, &r.f_small, "Active", act_r, rgba(134, 239, 172, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            draw_row_divider(dc, x, y + 54.0, w);
            draw_toggle_row(
                dc, r, g, x, y + 54.0, w,
                "Media-Only Ambient Glow (Reactive Album Tint Strictly in Media Tab)",
                g.config.media_ambient_glow,
                SettingsAction::ToggleMediaAmbientGlow,
                false,
            );
            y += 118.0;

            let enabled_count = g.config.mascot_expr_enabled.iter().filter(|&&v| v).count();
            y = draw_card_header(
                dc,
                r,
                x,
                y,
                &format!(
                    "Mascot Eye Expressions · Live Preview ({enabled_count}/{} Enabled — Click to Toggle)",
                    MascotExpression::ALL.len()
                ),
            );
            let cols = 4usize;
            let rows = MascotExpression::ALL.len().div_ceil(cols);
            let gap_x = 8.0_f32;
            let gap_y = 8.0_f32;
            let pad_x = 10.0_f32;
            let pad_y = 10.0_f32;
            let tile_w = (w - pad_x * 2.0 - gap_x * (cols as f32 - 1.0)) / cols as f32;
            let tile_h = 66.0_f32;
            let gal_h = pad_y * 2.0 + rows as f32 * tile_h + (rows as f32 - 1.0) * gap_y;
            draw_card_box(dc, rect(x, y, x + w, y + gal_h));
            for (idx, expr) in MascotExpression::ALL.into_iter().enumerate() {
                let col = idx % cols;
                let row = idx / cols;
                let tx = x + pad_x + col as f32 * (tile_w + gap_x);
                let ty = y + pad_y + row as f32 * (tile_h + gap_y);
                let tr = rect(tx, ty, tx + tile_w, ty + tile_h);
                let enabled = g.config.mascot_expr_enabled[idx];
                fill_rounded(
                    dc,
                    tr,
                    10.0,
                    if enabled {
                        rgba(255, 255, 255, 0.055)
                    } else {
                        rgba(255, 255, 255, 0.015)
                    },
                );
                stroke_rounded(
                    dc,
                    tr,
                    10.0,
                    if enabled {
                        rgba(56, 189, 248, 0.36)
                    } else {
                        rgba(255, 255, 255, 0.08)
                    },
                    1.0,
                );
                // Live Animated Mini Black Pill
                let pill_r = rect(tx + 14.0, ty + 7.0, tx + tile_w - 14.0, ty + 39.0);
                fill_rounded(dc, pill_r, 15.0, rgba(0, 0, 0, if enabled { 1.0 } else { 0.55 }));
                stroke_rounded(dc, pill_r, 15.0, rgba(255, 255, 255, 0.14), 0.9);
                let ph = anim_s * 2.4 + idx as f32 * 0.55;
                let (gx, gy, blink, sleep, wink, squint, perk) = match expr {
                    MascotExpression::SoftBlink => {
                        let c = (anim_s * 1.4 + idx as f32 * 0.4) % 2.8;
                        let b = if c < 0.22 { (c / 0.11).min(2.0 - c / 0.11) } else { 0.0 };
                        (0.0, 0.0, b, 0.0, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::DoubleBlink => {
                        let c = (anim_s + idx as f32 * 0.2) % 2.4;
                        let b = if c < 0.18 {
                            (c / 0.09).min(2.0 - c / 0.09)
                        } else if c > 0.28 && c < 0.46 {
                            let d = c - 0.28;
                            (d / 0.09).min(2.0 - d / 0.09)
                        } else {
                            0.0
                        };
                        (0.0, 0.0, b, 0.0, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::PlayfulWink => {
                        let wv = ((anim_s * 1.9).sin() * 0.6 + 0.5).clamp(0.0, 1.0);
                        (0.0, 0.0, 0.0, 0.0, wv, 0.0, 0.0)
                    }
                    MascotExpression::HappyArcs => {
                        let sq = 0.65 + 0.35 * (anim_s * 2.1).sin().abs();
                        (0.0, 0.0, 0.0, 0.0, 0.0, sq, 0.0)
                    }
                    MascotExpression::CuriousLook => {
                        let s = (anim_s * 1.7).sin();
                        (s * 0.85, (anim_s * 1.7).cos() * 0.22, 0.0, 0.0, 0.0, 0.0, 0.15)
                    }
                    MascotExpression::SleepyDoze => {
                        let sl = 0.72 + 0.16 * (anim_s * 1.4).sin();
                        (0.0, 0.08, 0.0, sl, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::SurprisedWide => {
                        let pk = 0.5 + 0.5 * (anim_s * 3.0).sin().abs();
                        (0.0, -0.08, 0.0, 0.0, 0.0, 0.0, pk)
                    }
                    MascotExpression::SparkleStarry => {
                        let tw = 0.20 + 0.38 * (anim_s * 3.1).sin().abs();
                        (0.0, -0.06 * (anim_s * 2.2).sin(), 0.0, 0.0, 0.0, 0.0, tw)
                    }
                    MascotExpression::ShyGlance => {
                        (-0.52 + 0.18 * (anim_s * 1.3).sin(), 0.52, 0.0, 0.0, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::CheekySideEye => {
                        ((anim_s * 1.8).sin() * 0.88, -0.05, 0.0, 0.0, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::BouncyJoy => {
                        let pk = 0.22 + 0.30 * (anim_s * 3.8).sin().abs();
                        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, pk)
                    }
                    MascotExpression::CozySquint => {
                        let sq = 0.78 + 0.16 * (anim_s * 1.9).sin();
                        (0.0, 0.0, 0.0, 0.0, 0.0, sq, 0.0)
                    }
                    MascotExpression::HeartGlow => {
                        let pk = 0.20 + 0.32 * (anim_s * 3.6).sin().abs();
                        (0.0, -0.04, 0.0, 0.0, 0.0, 0.0, pk)
                    }
                    MascotExpression::CozyDrowsy => {
                        let sl = 0.56 + 0.12 * (anim_s * 1.3).sin();
                        (0.0, 0.05, 0.0, sl, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::HappyBounce => {
                        let pk = 0.28 + 0.32 * (anim_s * 4.4).sin().abs();
                        (0.0, -0.10, 0.0, 0.0, 0.0, 0.0, pk)
                    }
                    MascotExpression::CheekyWink => {
                        let wv = ((anim_s * 2.1).sin() * 0.65 + 0.55).clamp(0.0, 1.0);
                        (0.24, -0.04, 0.0, 0.0, wv, 0.0, 0.0)
                    }
                    MascotExpression::CuriousLookAround => {
                        let s = (anim_s * 1.9).sin();
                        (s * 0.88, (anim_s * 3.2).cos() * 0.24, 0.0, 0.0, 0.0, 0.0, 0.18)
                    }
                    MascotExpression::StarburstJoy => {
                        let tw = 0.24 + 0.36 * (anim_s * 3.5).sin().abs();
                        (0.0, -0.06 * (anim_s * 2.4).sin(), 0.0, 0.0, 0.0, 0.0, tw)
                    }
                    MascotExpression::ShyPeek => {
                        (-0.48 + 0.14 * (anim_s * 1.4).sin(), 0.48, 0.0, 0.0, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::ZenCalm => {
                        let sq = 0.84 + 0.10 * (anim_s * 1.4).sin();
                        (0.0, 0.0, 0.0, 0.0, 0.0, sq, 0.0)
                    }
                };
                let card_hov = cur_x >= tr.left && cur_x <= tr.right && cur_y >= tr.top && cur_y <= tr.bottom;
                let (gx_fin, gy_fin, perk_fin) = if card_hov {
                    let hgx = ((cur_x - (tx + tile_w * 0.5)) / (tile_w * 0.5)).clamp(-1.0, 1.0) * 0.75;
                    let hgy = ((cur_y - (ty + 23.0)) / 24.0).clamp(-1.0, 1.0) * 0.5;
                    ((gx + hgx * 0.55).clamp(-1.0, 1.0), (gy + hgy * 0.45).clamp(-1.0, 1.0), (perk + 0.24).min(1.0))
                } else {
                    (gx, gy, perk)
                };
                draw_mascot_eyes_expr(
                    &r.d2d_factory,
                    r.round_stroke.as_ref(),
                    dc,
                    tx + tile_w * 0.5,
                    ty + 23.0,
                    if enabled { 1.0 } else { 0.42 },
                    0.74,
                    g.config.mascot_eye_tint,
                    expr,
                    ph,
                    gx_fin,
                    gy_fin,
                    blink,
                    sleep,
                    wink,
                    idx % 2 == 0,
                    squint,
                    perk_fin,
                );
                // Label + Checkbox Badge
                let cb = rect(tx + 8.0, ty + 45.0, tx + 21.0, ty + 58.0);
                fill_rounded(
                    dc,
                    cb,
                    4.0,
                    if enabled { rgba(10, 132, 255, 0.92) } else { rgba(255, 255, 255, 0.09) },
                );
                if enabled {
                    draw_text_aligned(dc, &r.f_small, "✓", cb, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                }
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    expr.label(),
                    rect(tx + 25.0, ty + 42.0, tx + tile_w - 6.0, ty + 62.0),
                    rgba(244, 244, 248, if enabled { 0.95 } else { 0.46 }),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: tr.left,
                    y: tr.top,
                    w: tile_w,
                    h: tile_h,
                    action: SettingsAction::ToggleMascotExpression(idx),
                    slider: None,
                });
            }
            y += gal_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Autonomous Cute Mascot Eyes");
            draw_card_box(dc, rect(x, y, x + w, y + 440.0));
            draw_toggle_row(
                dc, r, g, x, y, w,
                "Enable Expressive Cute Mascot Eyes",
                g.config.mascot_eyes_enabled,
                SettingsAction::ToggleMascotEyes,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 48.0, w,
                "Standalone Eyes-Only Peek Mode When Hidden",
                g.config.mascot_peek_enabled,
                SettingsAction::ToggleMascotPeek,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 96.0, w,
                "Play Only One Expression Per Peek",
                g.config.mascot_single_expr_per_peek,
                SettingsAction::ToggleMascotSingleExprPerPeek,
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 144.0, w,
                "Eyes Peek Interval (When Hidden)",
                &format!("{}s", g.config.mascot_peek_interval_secs.round() as i32),
                SettingsAction::AdjustPeekInterval(-5.0),
                SettingsAction::AdjustPeekInterval(5.0),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 192.0, w,
                "Eyes Peek Duration",
                &format!("{:.1}s", g.config.mascot_peek_duration_secs),
                SettingsAction::AdjustPeekDuration(-0.5),
                SettingsAction::AdjustPeekDuration(0.5),
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 240.0, w,
                "Smooth Cursor Gaze Tracking",
                g.config.mascot_cursor_tracking,
                SettingsAction::ToggleMascotCursorTracking,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 288.0, w,
                "Context-Aware Eyes (Drag Gaze · 5m Sleep)",
                g.config.mascot_context_aware_enabled,
                SettingsAction::ToggleMascotContextAware,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 336.0, w,
                "Mascot Eye Size",
                ((g.config.mascot_eye_size - 0.60) / (1.60 - 0.60)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.mascot_eye_size * 100.0).round() as i32),
                SliderKind::MascotEyeSize,
                true,
            );
            // Eye Color Tint swatches
            let et_y = y + 388.0;
            draw_text_aligned(dc, &r.f_body, "Mascot Eye Glow Tint", rect(x + 16.0, et_y, x + 220.0, et_y + 50.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            for (ei, (_name, rgb)) in EYE_TINT_PRESETS.iter().enumerate() {
                let cx_s = x + w - 160.0 + ei as f32 * 30.0;
                let cy_s = et_y + 25.0;
                let sel = g.config.mascot_eye_tint == *rgb;
                if let Ok(br) = dc.CreateSolidColorBrush(&rgba(rgb[0], rgb[1], rgb[2], 1.0), None) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 10.0, radiusY: 10.0 }, &br);
                }
                if sel {
                    if let Ok(ring) = dc.CreateSolidColorBrush(&rgba(10, 132, 255, 1.0), None) {
                        dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 13.0, radiusY: 13.0 }, &ring, 1.8, None);
                    }
                }
                g.hit_boxes.push(HitBox {
                    x: cx_s - 13.0,
                    y: cy_s - 13.0,
                    w: 26.0,
                    h: 26.0,
                    action: SettingsAction::SetMascotEyeTint(*rgb),
                    slider: None,
                });
            }
            y += 456.0;

            y = draw_card_header(dc, r, x, y, "Motion, Physics & Live Spring Preview");
            draw_card_box(dc, rect(x, y, x + w, y + 410.0));
            let mw4 = (w - 36.0) / 4.0;
            for (idx, mp) in MotionPreset::all().into_iter().enumerate() {
                let bx = x + 12.0 + idx as f32 * (mw4 + 4.0);
                let br = rect(bx, y + 10.0, bx + mw4, y + 44.0);
                let sel = g.config.motion_preset == mp;
                fill_rounded(dc, br, 8.0, if sel { rgba(255, 55, 95, 0.85) } else { rgba(255, 255, 255, 0.06) });
                draw_text_aligned(dc, &r.f_bold, mp.label(), br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: mw4, h: 34.0, action: SettingsAction::SetMotionPreset(mp), slider: None });
            }

            // Live Spring Physics Motion Preview Bar (driven by actual Spring tuning of active preset)
            let bar_r = rect(x + 12.0, y + 54.0, x + w - 12.0, y + 104.0);
            fill_rounded(dc, bar_r, 12.0, rgba(0, 0, 0, 1.0));
            let rail_y = (bar_r.top + bar_r.bottom) * 0.5;
            fill_rounded(dc, rect(bar_r.left + 16.0, rail_y - 2.0, bar_r.right - 16.0, rail_y + 2.0), 2.0, rgba(255, 255, 255, 0.08));
            let sp_val = g.motion_preview_spring.value;
            let pill_w = 54.0 + 36.0 * sp_val.clamp(0.0, 1.15);
            let travel_w = ((bar_r.right - bar_r.left) - 32.0 - 92.0).max(40.0);
            let pill_x = (bar_r.left + 16.0 + travel_w * sp_val).clamp(bar_r.left + 8.0, bar_r.right - pill_w - 8.0);
            let pill_r = rect(pill_x, rail_y - 12.0, pill_x + pill_w, rail_y + 12.0);
            let pill_col = match g.config.motion_preset {
                MotionPreset::FluidIos => rgba(99, 102, 241, 0.94),
                MotionPreset::Snappy => rgba(255, 55, 95, 0.92),
                MotionPreset::Silky => rgba(56, 189, 248, 0.90),
                MotionPreset::ReducedMotion => rgba(161, 161, 175, 0.82),
            };
            fill_rounded(dc, pill_r, 12.0, pill_col);
            let preset_desc = match g.config.motion_preset {
                MotionPreset::FluidIos => "Fluid · Elastic iOS",
                MotionPreset::Snappy => "Snappy · Crisp",
                MotionPreset::Silky => "Silky · Gentle",
                MotionPreset::ReducedMotion => "Reduced · Instant",
            };
            draw_text_aligned(dc, &r.f_small, preset_desc, rect(bar_r.left + 16.0, bar_r.top, bar_r.right - 16.0, bar_r.top + 18.0), rgba(168, 176, 198, 0.86), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
            g.hit_boxes.push(HitBox { x: bar_r.left, y: bar_r.top, w: bar_r.right - bar_r.left, h: 50.0, action: SettingsAction::SetMotionPreset(g.config.motion_preset), slider: None });

            draw_row_divider(dc, x, y + 114.0, w);
            draw_slider_row(
                dc, r, g, x, y + 116.0, w,
                "Spring Physics Speed Multiplier",
                ((g.config.spring_speed_scale - 0.50) / (2.00 - 0.50)).clamp(0.0, 1.0),
                &format!("{:.2}x", g.config.spring_speed_scale),
                SliderKind::SpringSpeedScale,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 164.0, w,
                "Spring Damping Multiplier",
                ((g.config.spring_damping_scale - 0.75) / (1.35 - 0.75)).clamp(0.0, 1.0),
                &format!("{:.2}x", g.config.spring_damping_scale),
                SliderKind::SpringDampingScale,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 212.0, w,
                "Dock Hover Reveal Speed",
                ((g.config.dock_reveal_speed - 0.50) / (2.50 - 0.50)).clamp(0.0, 1.0),
                &format!("{:.2}x", g.config.dock_reveal_speed),
                SliderKind::DockRevealSpeed,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 260.0, w,
                "Magnetic Edge Pull Strength",
                (g.config.magnetic_edge_pull_strength / 2.50).clamp(0.0, 1.0),
                &format!("{}%", (g.config.magnetic_edge_pull_strength * 100.0).round() as i32),
                SliderKind::MagneticPullStrength,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 308.0, w,
                "Snap-Break Distance",
                ((g.config.snap_break_distance_px - 10.0) / (100.0 - 10.0)).clamp(0.0, 1.0),
                &format!("{}px", g.config.snap_break_distance_px.round() as i32),
                SliderKind::SnapBreakDistance,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 356.0, w,
                "Droplet / Ripple Intensity",
                (g.config.droplet_ripple_intensity / 2.00).clamp(0.0, 1.0),
                &format!("{}%", (g.config.droplet_ripple_intensity * 100.0).round() as i32),
                SliderKind::DropletRippleIntensity,
                false,
            );
            y += 426.0;

            y = draw_card_header(dc, r, x, y, "Dreamy Liquid-Blurred Album Background & Visual Polish");
            draw_card_box(dc, rect(x, y, x + w, y + 296.0));
            draw_toggle_row(
                dc, r, g, x, y, w,
                "Dreamy Beat-Reactive Liquid Album Background (Media Notch & Music Tab)",
                g.config.album_liquid_bg_enabled,
                SettingsAction::ToggleAlbumLiquidBg,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 48.0, w,
                "Liquid Album Background Intensity",
                (g.config.album_liquid_bg_intensity / 1.50).clamp(0.0, 1.0),
                &format!("{}%", (g.config.album_liquid_bg_intensity * 100.0).round() as i32),
                SliderKind::AlbumLiquidBgIntensity,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 96.0, w,
                "Specular Rim Highlight Intensity",
                (g.config.specular_rim_intensity / 2.0).clamp(0.0, 1.0),
                &format!("{}%", (g.config.specular_rim_intensity * 100.0).round() as i32),
                SliderKind::SpecularRim,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 144.0, w,
                "Ambient Glow Strength",
                (g.config.ambient_glow_strength / 1.50).clamp(0.0, 1.0),
                &format!("{}%", (g.config.ambient_glow_strength * 100.0).round() as i32),
                SliderKind::AmbientGlow,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 192.0, w,
                "Outer Corner Roundness",
                ((g.config.corner_roundness - 0.65) / (1.35 - 0.65)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.corner_roundness * 100.0).round() as i32),
                SliderKind::CornerRoundness,
                true,
            );

            // Accent Color Override Row (Auto Album Art vs Swatch Presets)
            let ay = y + 240.0;
            draw_text_aligned(dc, &r.f_body, "Accent Tint Override", rect(x + 16.0, ay, x + 210.0, ay + 54.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let auto_sel = matches!(g.config.accent_override, AccentColorMode::AutoAlbumArt);
            let auto_r = rect(x + w - 266.0, ay + 12.0, x + w - 186.0, ay + 42.0);
            fill_rounded(dc, auto_r, 8.0, if auto_sel { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.08) });
            draw_text_aligned(dc, &r.f_small, "Auto", auto_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: auto_r.left, y: auto_r.top, w: 80.0, h: 30.0, action: SettingsAction::SetAccentAuto, slider: None });

            for (si, (_name, rgb)) in ACCENT_PRESETS.iter().enumerate() {
                let cx_s = x + w - 160.0 + si as f32 * 30.0;
                let cy_s = ay + 27.0;
                let sel = g.config.accent_override == AccentColorMode::Custom(*rgb);
                if let Ok(br) = dc.CreateSolidColorBrush(&rgba(rgb[0], rgb[1], rgb[2], 1.0), None) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 10.0, radiusY: 10.0 }, &br);
                }
                if sel {
                    if let Ok(ring) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.96), None) {
                        dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 12.5, radiusY: 12.5 }, &ring, 1.8, None);
                    }
                }
                g.hit_boxes.push(HitBox {
                    x: cx_s - 13.0,
                    y: cy_s - 13.0,
                    w: 26.0,
                    h: 26.0,
                    action: SettingsAction::SetAccentCustom(*rgb),
                    slider: None,
                });
            }
            y += 312.0;

            y = draw_card_header(dc, r, x, y, "Media Tab Background Customization · Live Preview");
            let is_custom_bg = matches!(g.config.media_bg_mode, MediaBgMode::CustomColor);
            let bg_card_h = if is_custom_bg { 354.0 } else { 210.0 };
            draw_card_box(dc, rect(x, y, x + w, y + bg_card_h));

            // 1. Live animated Media Tab preview banner
            let prev_r = rect(x + 14.0, y + 12.0, x + w - 14.0, y + 96.0);
            fill_rounded(dc, prev_r, 14.0, rgba(2, 2, 4, 1.0));
            let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            let sample_album = [
                [88.0, 128.0, 224.0],
                [152.0, 92.0, 228.0],
                [58.0, 190.0, 178.0],
                [214.0, 108.0, 166.0],
            ];
            let wp_pal = get_or_spawn_settings_wallpaper_palette();
            if let Some(prev_geom) = crate::render::geometry::create_squircle_rect_path(
                &r.d2d_factory,
                prev_r.left,
                prev_r.top,
                prev_r.right,
                prev_r.bottom,
                14.0,
            )
            .ok()
            {
                let mut layer_p = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: prev_r,
                    geometricMask: std::mem::ManuallyDrop::new(Some(prev_geom.into())),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                dc.PushLayer(&layer_p, None);
                std::mem::ManuallyDrop::drop(&mut layer_p.geometricMask);
                if g.config.album_liquid_bg_enabled && g.config.media_ambient_glow {
                    if let Some(pal) = resolve_media_bg_palette(
                        g.config.media_bg_mode,
                        g.config.media_bg_custom_rgb,
                        sample_album,
                        wp_pal,
                    ) {
                        let beat_sim = (0.35 + 0.35 * (anim_s * 3.8).sin().abs()).clamp(0.0, 1.0);
                        draw_media_bg_backdrop_custom(
                            dc,
                            prev_r.left,
                            prev_r.top,
                            prev_r.right - prev_r.left,
                            prev_r.bottom - prev_r.top,
                            pal,
                            1.0,
                            g.config.album_liquid_bg_intensity,
                            anim_s as f64 * 0.65,
                            beat_sim,
                            beat_sim * 0.7,
                        );
                    }
                }
                // Mini simulated album art + track info inside live preview
                let art_r = rect(prev_r.left + 14.0, prev_r.top + 14.0, prev_r.left + 70.0, prev_r.bottom - 14.0);
                fill_rounded(dc, art_r, 10.0, rgba(32, 34, 46, 0.92));
                draw_text_aligned(dc, &r.f_bold, "♫", art_r, rgba(255, 255, 255, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                let mode_tag = if !g.config.media_ambient_glow {
                    "Media Ambient Glow Off · Pure #000000 OLED"
                } else {
                    match g.config.media_bg_mode {
                        MediaBgMode::AlbumArtAdaptive => "Album Art Adaptive",
                        MediaBgMode::DesktopWallpaperAdaptive => if wp_pal.is_some() { "Desktop Wallpaper Adaptive" } else { "Wallpaper (Sampling...)" },
                        MediaBgMode::Preset(p) => p.label(),
                        MediaBgMode::CustomColor => "Custom OLED Color",
                    }
                };
                draw_text_aligned(dc, &r.f_bold, "Blinding Lights · Live Media Preview", rect(art_r.right + 12.0, prev_r.top + 18.0, prev_r.right - 14.0, prev_r.top + 42.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &r.f_small, mode_tag, rect(art_r.right + 12.0, prev_r.top + 42.0, prev_r.right - 14.0, prev_r.top + 64.0), rgba(255, 255, 255, 0.72), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                fill_rounded(dc, rect(art_r.right + 12.0, prev_r.bottom - 18.0, prev_r.right - 14.0, prev_r.bottom - 14.0), 2.0, rgba(255, 255, 255, 0.18));
                fill_rounded(dc, rect(art_r.right + 12.0, prev_r.bottom - 18.0, art_r.right + 150.0, prev_r.bottom - 14.0), 2.0, rgba(255, 255, 255, 0.92));
                dc.PopLayer();
            }
            stroke_rounded(dc, prev_r, 14.0, rgba(255, 255, 255, 0.14), 1.0);

            // 2. Mode selector chips (Album Art | Wallpaper | Mood Preset | Custom Color)
            let my = y + 108.0;
            let m4_w = (w - 46.0) / 4.0;
            let modes: [(&str, bool, MediaBgMode); 4] = [
                ("Album Art", matches!(g.config.media_bg_mode, MediaBgMode::AlbumArtAdaptive), MediaBgMode::AlbumArtAdaptive),
                ("Wallpaper", matches!(g.config.media_bg_mode, MediaBgMode::DesktopWallpaperAdaptive), MediaBgMode::DesktopWallpaperAdaptive),
                ("Mood Presets", matches!(g.config.media_bg_mode, MediaBgMode::Preset(_)), MediaBgMode::Preset(MediaBgPreset::MidnightIndigo)),
                ("Custom Color", is_custom_bg, MediaBgMode::CustomColor),
            ];
            for (mi, (lbl, sel, target_mode)) in modes.into_iter().enumerate() {
                let bx = x + 14.0 + mi as f32 * (m4_w + 6.0);
                let br = rect(bx, my, bx + m4_w, my + 32.0);
                fill_rounded(dc, br, 8.0, if sel { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.07) });
                draw_text_aligned(dc, &r.f_small, lbl, br, rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: m4_w, h: 32.0, action: SettingsAction::SetMediaBgMode(target_mode), slider: None });
            }

            // 3. Curated OLED Mood Presets row
            let py = y + 152.0;
            let p5_w = (w - 52.0) / 5.0;
            for (pi, preset) in MediaBgPreset::ALL.into_iter().enumerate() {
                let px_s = x + 14.0 + pi as f32 * (p5_w + 6.0);
                let pr = rect(px_s, py, px_s + p5_w, py + 40.0);
                let sel = g.config.media_bg_mode == MediaBgMode::Preset(preset);
                fill_rounded(dc, pr, 9.0, if sel { rgba(255, 255, 255, 0.14) } else { rgba(255, 255, 255, 0.05) });
                if sel {
                    stroke_rounded(dc, pr, 9.0, rgba(255, 255, 255, 0.72), 1.3);
                }
                let sw = preset.swatch_rgb();
                if let Ok(br) = dc.CreateSolidColorBrush(&rgba(sw[0], sw[1], sw[2], 1.0), None) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(px_s + 14.0, py + 20.0), radiusX: 6.5, radiusY: 6.5 }, &br);
                }
                draw_text_aligned(dc, &r.f_small, preset.label(), rect(px_s + 24.0, py, pr.right - 4.0, pr.bottom), rgba(244, 244, 248, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                g.hit_boxes.push(HitBox { x: pr.left, y: pr.top, w: p5_w, h: 40.0, action: SettingsAction::SetMediaBgMode(MediaBgMode::Preset(preset)), slider: None });
            }

            // 4. Custom R/G/B picker + hex readout (when CustomColor selected)
            if is_custom_bg {
                let cy_row = y + 204.0;
                draw_row_divider(dc, x, cy_row, w);
                let [cr, cg, cb] = g.config.media_bg_custom_rgb;
                let hex_str = format!("#{:02X}{:02X}{:02X}", cr, cg, cb);
                draw_text_aligned(dc, &r.f_body, "Custom Color Swatches", rect(x + 16.0, cy_row + 4.0, x + 210.0, cy_row + 42.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                for (si, (_nm, rgb)) in ACCENT_PRESETS.iter().enumerate() {
                    let sx = x + w - 246.0 + si as f32 * 30.0;
                    let sy = cy_row + 23.0;
                    if let Ok(br) = dc.CreateSolidColorBrush(&rgba(rgb[0], rgb[1], rgb[2], 1.0), None) {
                        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(sx, sy), radiusX: 9.5, radiusY: 9.5 }, &br);
                    }
                    g.hit_boxes.push(HitBox { x: sx - 13.0, y: sy - 13.0, w: 26.0, h: 26.0, action: SettingsAction::SetMediaBgCustomRgb(*rgb), slider: None });
                }
                let hx_r = rect(x + w - 92.0, cy_row + 10.0, x + w - 14.0, cy_row + 36.0);
                fill_rounded(dc, hx_r, 7.0, rgba(cr, cg, cb, 0.85));
                draw_text_aligned(dc, &r.f_small, &hex_str, hx_r, rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);

                draw_slider_row(dc, r, g, x, cy_row + 44.0, w, "Red Channel", cr as f32 / 255.0, &cr.to_string(), SliderKind::MediaBgCustomR, true);
                draw_slider_row(dc, r, g, x, cy_row + 82.0, w, "Green Channel", cg as f32 / 255.0, &cg.to_string(), SliderKind::MediaBgCustomG, true);
                draw_slider_row(dc, r, g, x, cy_row + 120.0, w, "Blue Channel", cb as f32 / 255.0, &cb.to_string(), SliderKind::MediaBgCustomB, false);
            }
            y += bg_card_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Visual Craftsmanship & Interactions");
            draw_card_box(dc, rect(x, y, x + w, y + 192.0));
            draw_toggle_row(
                dc, r, g, x, y, w,
                "Gooey / Metaball Liquid Merge for Sub-Notch Pills",
                g.config.gooey_liquid_merge_enabled,
                SettingsAction::ToggleGooeyLiquidMerge,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 48.0, w,
                "Beat-Reactive Ambient Album Art Glow (WASAPI Bass)",
                g.config.beat_reactive_glow_enabled,
                SettingsAction::ToggleBeatReactiveGlow,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 96.0, w,
                "Animated Dock Tab Micro-Icons",
                g.config.animated_tab_icons_enabled,
                SettingsAction::ToggleAnimatedTabIcons,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 144.0, w,
                "Magnetic Hover Attraction on Notch Buttons",
                g.config.magnetic_hover_buttons_enabled,
                SettingsAction::ToggleMagneticHoverButtons,
                false,
            );
            y += 208.0;
        }
        SettingsSection::Pages => {
            let pages_snap = g.config.pages.clone();
            let enabled_pages: Vec<_> = pages_snap.iter().filter(|p| p.enabled).cloned().collect();
            let hidden_pages: Vec<_> = pages_snap.iter().filter(|p| !p.enabled).cloned().collect();
            let row_h = 54.0_f32;

            y = draw_card_header(dc, r, x, y, "IN YOUR NOTCH · Drag to Reorder");
            let en_h = (enabled_pages.len().max(1) as f32) * row_h + 4.0;
            draw_card_box(dc, rect(x, y, x + w, y + en_h));

            let drag_state = g.dragging_page;
            for (slot_idx, pc) in enabled_pages.iter().enumerate() {
                let ry = y + slot_idx as f32 * row_h;
                g.page_drag_slots.push((slot_idx, pc.id, ry, ry + row_h));
                let is_dragged = drag_state.is_some_and(|(dp, _, _)| dp == pc.id);
                if is_dragged {
                    fill_rounded(dc, rect(x + 4.0, ry + 2.0, x + w - 4.0, ry + row_h - 2.0), 10.0, rgba(56, 189, 248, 0.14));
                }
                if let Some((_, _, target_slot)) = drag_state {
                    if target_slot == slot_idx {
                        fill_rounded(dc, rect(x + 12.0, ry + 1.0, x + w - 12.0, ry + 3.0), 1.0, rgba(56, 189, 248, 0.95));
                    }
                }
                // Drag grip + Number badge
                draw_text_aligned(dc, &r.f_small, "⋮⋮", rect(x + 8.0, ry, x + 28.0, ry + row_h), rgba(150, 158, 178, 0.85), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                let num_r = rect(x + 30.0, ry + 15.0, x + 52.0, ry + 37.0);
                fill_rounded(dc, num_r, 6.0, rgba(34, 197, 94, 0.18));
                draw_text_aligned(dc, &r.f_small, &format!("{}", slot_idx + 1), num_r, rgba(134, 239, 172, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);

                draw_text_aligned(dc, &r.f_bold, pc.id.label(), rect(x + 62.0, ry + 6.0, x + w - 74.0, ry + 26.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &r.f_small, pc.id.description(), rect(x + 62.0, ry + 27.0, x + w - 74.0, ry + 48.0), rgba(155, 162, 182, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);

                g.hit_boxes.push(HitBox { x: x + 6.0, y: ry + 4.0, w: w - 78.0, h: row_h - 8.0, action: SettingsAction::StartDragPage(pc.id, slot_idx), slider: None });

                let sw_x = x + w - 58.0;
                let sw_y = ry + 15.0;
                fill_rounded(dc, rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0), 12.0, rgba(52, 199, 89, 1.0));
                fill_rounded(dc, rect(sw_x + 20.0, sw_y + 2.0, sw_x + 40.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
                g.hit_boxes.push(HitBox { x: sw_x - 6.0, y: ry + 4.0, w: 60.0, h: row_h - 8.0, action: SettingsAction::TogglePageEnabled(pc.id), slider: None });

                if slot_idx + 1 < enabled_pages.len() {
                    draw_row_divider(dc, x, ry + row_h, w);
                }
            }
            y += en_h + 16.0;

            if !hidden_pages.is_empty() {
                y = draw_card_header(dc, r, x, y, "HIDDEN");
                let hid_h = hidden_pages.len() as f32 * row_h + 4.0;
                draw_card_box(dc, rect(x, y, x + w, y + hid_h));
                for (hi, pc) in hidden_pages.iter().enumerate() {
                    let ry = y + hi as f32 * row_h;
                    draw_text_aligned(dc, &r.f_bold, pc.id.label(), rect(x + 18.0, ry + 6.0, x + w - 74.0, ry + 26.0), rgba(244, 244, 248, 0.50), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    draw_text_aligned(dc, &r.f_small, pc.id.description(), rect(x + 18.0, ry + 27.0, x + w - 74.0, ry + 48.0), rgba(155, 162, 182, 0.45), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    let sw_x = x + w - 58.0;
                    let sw_y = ry + 15.0;
                    fill_rounded(dc, rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0), 12.0, rgba(58, 61, 74, 1.0));
                    fill_rounded(dc, rect(sw_x + 2.0, sw_y + 2.0, sw_x + 22.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
                    g.hit_boxes.push(HitBox { x: sw_x - 6.0, y: ry + 4.0, w: 60.0, h: row_h - 8.0, action: SettingsAction::TogglePageEnabled(pc.id), slider: None });
                    if hi + 1 < hidden_pages.len() {
                        draw_row_divider(dc, x, ry + row_h, w);
                    }
                }
                y += hid_h + 14.0;
            }

            draw_card_box(dc, rect(x, y, x + w, y + 48.0));
            draw_button_row(dc, r, g, x, y, w, "Restore Default Page Order & Enable All", "Reset Pages", SettingsAction::ResetPageOrder, false);
            y += 64.0;

            let dock_anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            y = draw_card_header(dc, r, x, y, "Minimal Centered Bottom Dock & Focus Sub-Tabs · Live Preview");
            draw_card_box(dc, rect(x, y, x + w, y + 96.0));
            let pill_shell = rect(x + 14.0, y + 10.0, x + w - 14.0, y + 86.0);
            fill_rounded(dc, pill_shell, 18.0, rgba(0, 0, 0, 1.0));
            let shown_pages: Vec<_> = enabled_pages.iter().take(7).collect();
            let n_pages = shown_pages.len().max(1);
            let active_slot = ((dock_anim_s / 1.8) as usize) % n_pages;
            let dock_w = (n_pages as f32) * 34.0 + (n_pages.saturating_sub(1) as f32) * 8.0;
            let dock_start_x = (pill_shell.left + pill_shell.right) * 0.5 - dock_w * 0.5;
            let dock_cy = y + 32.0;
            let empty_spec = [0.45_f32, 0.80, 0.58, 0.90, 0.42];
            let id_tx = Matrix3x2::identity();
            for (slot_i, pc) in shown_pages.iter().enumerate() {
                let page = crate::app::CarouselPage::from_page_id(pc.id);
                let is_act = slot_i == active_slot;
                let sx = dock_start_x + slot_i as f32 * 42.0;
                if is_act {
                    fill_rounded(dc, rect(sx, dock_cy - 13.0, sx + 34.0, dock_cy + 13.0), 10.0, rgba(28, 28, 32, 0.98));
                    stroke_rounded(dc, rect(sx, dock_cy - 13.0, sx + 34.0, dock_cy + 13.0), 10.0, rgba(255, 255, 255, 0.12), 0.5);
                }
                draw_page_dock_icon(
                    dc,
                    &id_tx,
                    page,
                    sx + 17.0,
                    dock_cy,
                    if is_act { rgba(248, 250, 252, 0.98) } else { rgba(255, 255, 255, 0.50) },
                    g.config.animated_tab_icons_enabled,
                    0.0,
                    &empty_spec,
                    is_act && page == crate::app::CarouselPage::Music,
                );
            }
            let ft_r = rect(x + 28.0, y + 56.0, x + 236.0, y + 76.0);
            fill_rounded(dc, ft_r, 10.0, rgba(20, 20, 24, 1.0));
            let seg3_w = (ft_r.right - ft_r.left) / 3.0;
            fill_rounded(dc, rect(ft_r.left + 2.0, ft_r.top + 2.0, ft_r.left + seg3_w - 2.0, ft_r.bottom - 2.0), 8.0, rgba(52, 211, 153, 0.26));
            draw_text_aligned(dc, &r.f_small, "Pomodoro", rect(ft_r.left, ft_r.top, ft_r.left + seg3_w, ft_r.bottom), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            draw_text_aligned(dc, &r.f_small, "Timer", rect(ft_r.left + seg3_w, ft_r.top, ft_r.left + seg3_w * 2.0, ft_r.bottom), rgba(255, 255, 255, 0.62), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            draw_text_aligned(dc, &r.f_small, "Stopwatch", rect(ft_r.left + seg3_w * 2.0, ft_r.top, ft_r.right, ft_r.bottom), rgba(255, 255, 255, 0.62), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            draw_text_aligned(dc, &r.f_small, "Centered dock · Pomodoro, Timer, Stopwatch & 9-ch mixer", rect(ft_r.right + 12.0, y + 56.0, x + w - 24.0, y + 76.0), rgba(156, 164, 184, 0.88), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            y += 112.0;
        }
        SettingsSection::MusicLyrics => {
            let m_anim = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            y = draw_card_header(dc, r, x, y, "Media Tab, Transport & OLED Volume Capsule · Live Preview");
            draw_card_box(dc, rect(x, y, x + w, y + 114.0));
            let pv = rect(x + 12.0, y + 10.0, x + w - 12.0, y + 104.0);
            fill_rounded(dc, pv, 16.0, rgba(0, 0, 0, 1.0));
            let art_r = rect(pv.left + 12.0, pv.top + 12.0, pv.left + 82.0, pv.bottom - 12.0);
            fill_rounded(dc, art_r, 11.0, rgba(24, 24, 30, 1.0));
            draw_text_aligned(dc, &r.f_h2, "♫", art_r, rgba(248, 250, 252, 0.90), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            draw_text_aligned(dc, &r.f_bold, "Blinding Lights", rect(art_r.right + 14.0, pv.top + 12.0, pv.right - 130.0, pv.top + 32.0), rgba(248, 250, 252, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_small, "Locked transport · Pure #141418 volume pill", rect(art_r.right + 14.0, pv.top + 31.0, pv.right - 130.0, pv.top + 48.0), rgba(156, 164, 184, 0.86), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            // Visualizer bars reflecting config toggle
            for b in 0..5usize {
                let bh = if g.config.visualizer_enabled {
                    4.0 + 12.0 * ((m_anim * 5.8 + b as f32 * 1.1).sin().abs())
                } else {
                    4.0
                };
                let bx = pv.right - 38.0 + b as f32 * 5.0;
                fill_rounded(dc, rect(bx, pv.top + 28.0 - bh, bx + 2.6, pv.top + 28.0), 1.3, rgba(167, 139, 250, if g.config.visualizer_enabled { 0.92 } else { 0.35 }));
            }
            // Locked transport + #141418 volume slider pill
            let t_row_y = pv.bottom - 26.0;
            draw_text_aligned(dc, &r.f_small, "-10s   ◀◀    ▶    ▶▶   +10s", rect(art_r.right + 14.0, t_row_y - 11.0, art_r.right + 204.0, t_row_y + 11.0), rgba(244, 244, 248, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let vol_pill = rect(pv.right - 168.0, t_row_y - 12.0, pv.right - 12.0, t_row_y + 12.0);
            fill_rounded(dc, vol_pill, 12.0, rgba(20, 20, 24, 0.96));
            stroke_rounded(dc, vol_pill, 12.0, rgba(255, 255, 255, 0.14), 0.5);
            let vt_l = vol_pill.left + 14.0;
            let vt_r = vol_pill.right - 36.0;
            fill_rounded(dc, rect(vt_l, t_row_y - 1.5, vt_r, t_row_y + 1.5), 1.5, rgba(255, 255, 255, 0.14));
            let vfill = vt_l + (vt_r - vt_l) * 0.72;
            fill_rounded(dc, rect(vt_l, t_row_y - 1.5, vfill, t_row_y + 1.5), 1.5, rgba(255, 255, 255, 0.94));
            fill_rounded(dc, rect(vfill - 3.5, t_row_y - 3.5, vfill + 3.5, t_row_y + 3.5), 3.5, rgba(255, 255, 255, 0.98));
            draw_text_aligned(dc, &r.f_small, "72%", rect(vt_r + 4.0, t_row_y - 9.0, vol_pill.right - 8.0, t_row_y + 9.0), rgba(203, 213, 225, 0.90), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
            y += 130.0;

            y = draw_card_header(dc, r, x, y, "Media Player & Audio Visualizer");
            draw_card_box(dc, rect(x, y, x + w, y + 144.0));
            draw_toggle_row(dc, r, g, x, y, w, "Real-Time Audio Visualizer Bars (WASAPI Loopback)", g.config.visualizer_enabled, SettingsAction::ToggleVisualizerEnabled, true);
            draw_slider_row(
                dc, r, g, x, y + 48.0, w,
                "Visualizer Sensitivity",
                ((g.config.visualizer_sensitivity - 0.30) / (2.50 - 0.30)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.visualizer_sensitivity * 100.0).round() as i32),
                SliderKind::VisualizerSensitivity,
                true,
            );
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Enable Synced Lyrics Mode (Floating Lyrics Pill + Split View)", g.config.lyrics_mode, SettingsAction::ToggleLyricsDefault, false);
            y += 160.0;

            let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            y = draw_card_header(
                dc,
                r,
                x,
                y,
                "Floating Collapsed Lyrics Pill Style · Live Animated Gallery",
            );
            let cols = 2usize;
            let rows = FloatingLyricsStyle::ALL.len().div_ceil(cols);
            let pad_x = 12.0_f32;
            let pad_y = 12.0_f32;
            let gap_x = 10.0_f32;
            let gap_y = 10.0_f32;
            let cw = (w - pad_x * 2.0 - gap_x) / cols as f32;
            let ch = 84.0_f32;
            let box_h = pad_y * 2.0 + rows as f32 * ch + (rows as f32 - 1.0) * gap_y;
            draw_card_box(dc, rect(x, y, x + w, y + box_h));
            let lines = [
                "Dancing in the neon",
                "City lights tonight",
            ];
            for (idx, st) in FloatingLyricsStyle::ALL.into_iter().enumerate() {
                let col = idx % cols;
                let row = idx / cols;
                let cx0 = x + pad_x + col as f32 * (cw + gap_x);
                let cy0 = y + pad_y + row as f32 * (ch + gap_y);
                let card_r = rect(cx0, cy0, cx0 + cw, cy0 + ch);
                let sel = g.config.floating_lyrics_style == st;
                fill_rounded(
                    dc,
                    card_r,
                    10.0,
                    if sel {
                        rgba(10, 132, 255, 0.16)
                    } else {
                        rgba(255, 255, 255, 0.035)
                    },
                );
                stroke_rounded(
                    dc,
                    card_r,
                    10.0,
                    if sel {
                        rgba(10, 132, 255, 0.90)
                    } else {
                        rgba(255, 255, 255, 0.09)
                    },
                    if sel { 1.4 } else { 1.0 },
                );
                draw_text_aligned(
                    dc,
                    &r.f_bold,
                    st.label(),
                    rect(cx0 + 10.0, cy0 + 6.0, cx0 + cw - 72.0, cy0 + 24.0),
                    rgba(255, 255, 255, 0.96),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                if sel {
                    let bdg = rect(cx0 + cw - 66.0, cy0 + 6.0, cx0 + cw - 8.0, cy0 + 24.0);
                    fill_rounded(dc, bdg, 6.0, rgba(10, 132, 255, 0.90));
                    draw_text_aligned(dc, &r.f_small, "Selected", bdg, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                }
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    st.subtitle(),
                    rect(cx0 + 10.0, cy0 + 22.0, cx0 + cw - 10.0, cy0 + 38.0),
                    rgba(156, 164, 184, 0.92),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );

                // Live animated Floating Lyrics mini-pill inside card
                let pr = rect(cx0 + 10.0, cy0 + 42.0, cx0 + cw - 10.0, cy0 + 74.0);
                fill_rounded(dc, pr, 16.0, rgba(0, 0, 0, 1.0));
                stroke_rounded(dc, pr, 16.0, rgba(255, 255, 255, 0.16), 0.9);
                let art_r = rect(pr.left + 8.0, pr.top + 6.0, pr.left + 28.0, pr.top + 26.0);
                fill_rounded(dc, art_r, 5.0, rgba(99, 102, 241, 0.90));
                fill_rounded(dc, rect(art_r.left + 4.0, art_r.top + 4.0, art_r.right - 4.0, art_r.bottom - 4.0), 3.0, rgba(236, 72, 153, 0.72));
                // Mini spectrum bars on right
                for b in 0..4usize {
                    let bh = 4.0 + 10.0 * ((anim_s * 6.5 + b as f32 * 1.3 + idx as f32).sin().abs());
                    let bx = pr.right - 26.0 + b as f32 * 4.2;
                    fill_rounded(dc, rect(bx, pr.bottom - 9.0 - bh, bx + 2.4, pr.bottom - 9.0), 1.2, rgba(129, 140, 248, 0.95));
                }

                let t_stagger = anim_s + idx as f32 * 0.35;
                let cycle = t_stagger % 2.4;
                let lt = (cycle / 0.45).clamp(0.0, 1.0);
                let prog = (cycle / 1.90).clamp(0.0, 1.0);
                let line_i = (t_stagger / 2.4) as usize % 2;
                let prev_i = (line_i + 1) % 2;
                let tx_r = rect(art_r.right + 8.0, pr.top + 2.0, pr.right - 32.0, pr.bottom - 2.0);
                dc.PushAxisAlignedClip(&tx_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                draw_floating_lyrics_styled(
                    &r.dwrite,
                    dc,
                    &r.f_bold,
                    &r.f_pixel,
                    tx_r,
                    lines[line_i],
                    lines[prev_i],
                    st,
                    lt,
                    prog,
                    cycle,
                    1.0,
                    (0.51, 0.55, 0.97),
                );
                dc.PopAxisAlignedClip();

                g.hit_boxes.push(HitBox {
                    x: card_r.left,
                    y: card_r.top,
                    w: cw,
                    h: ch,
                    action: SettingsAction::SetFloatingLyricsStyle(st),
                    slider: None,
                });
            }
            y += box_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Track Change Toast & Lyrics Typography");
            draw_card_box(dc, rect(x, y, x + w, y + 194.0));
            draw_toggle_row(dc, r, g, x, y, w, "Bouncy Track Change Toast When Hidden (Lyrics OFF)", g.config.track_change_toast_enabled, SettingsAction::ToggleTrackChangeToast, true);
            draw_stepper_row(
                dc, r, g, x, y + 48.0, w,
                "Track Change Toast Duration",
                &format!("{:.1}s", g.config.track_change_toast_secs),
                SettingsAction::AdjustTrackChangeSecs(-0.5),
                SettingsAction::AdjustTrackChangeSecs(0.5),
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 96.0, w,
                "Synced Lyrics Font Size",
                ((g.config.lyrics_font_scale - 0.75) / (1.50 - 0.75)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.lyrics_font_scale * 100.0).round() as i32),
                SliderKind::LyricsFontScale,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 144.0, w,
                "Floating Lyrics Pill Max Width",
                ((g.config.float_lyrics_max_width - 320.0) / (720.0 - 320.0)).clamp(0.0, 1.0),
                &format!("{}px", g.config.float_lyrics_max_width.round() as i32),
                SliderKind::FloatLyricsMaxW,
                false,
            );
            y += 210.0;

            y = draw_card_header(dc, r, x, y, "Ambient Focus Sounds & Custom Loop Track");
            draw_card_box(dc, rect(x, y, x + w, y + 186.0));
            for (idx, fp) in FocusSoundKind::ALL.iter().enumerate() {
                let (row, col, cols) = if idx < 5 {
                    (0usize, idx, 5usize)
                } else {
                    (1usize, idx - 5, 4usize)
                };
                let fw = (w - 24.0 - 5.0 * (cols as f32 - 1.0)) / cols as f32;
                let bx = x + 12.0 + col as f32 * (fw + 5.0);
                let by = y + 10.0 + row as f32 * 34.0;
                let br = rect(bx, by, bx + fw, by + 29.0);
                let sel = !g.config.focus_custom_audio_enabled && g.config.focus_sound_preset == *fp;
                fill_rounded(dc, br, 8.0, if sel { rgba(50, 215, 75, 0.75) } else { rgba(255, 255, 255, 0.06) });
                draw_text_aligned(dc, &r.f_small, fp.label(), br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: fw, h: 29.0, action: SettingsAction::SetFocusPreset(*fp), slider: None });
            }
            draw_row_divider(dc, x, y + 82.0, w);
            let cust_fname = if g.config.focus_custom_audio_path.trim().is_empty() {
                "No custom audio file selected (.wav / .mp3 / .ogg)".to_string()
            } else {
                std::path::Path::new(&g.config.focus_custom_audio_path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Custom Track")
                    .to_string()
            };
            draw_button_row(dc, r, g, x, y + 86.0, w, &format!("Custom Loop: {cust_fname}"), "Pick Audio...", SettingsAction::PickFocusAudioFile, true);
            if !g.config.focus_custom_audio_path.trim().is_empty() {
                draw_toggle_row(dc, r, g, x, y + 132.0, w - 90.0, "Use Custom Looping Audio File", g.config.focus_custom_audio_enabled, SettingsAction::ToggleFocusCustomAudio, false);
                let clr_r = rect(x + w - 82.0, y + 142.0, x + w - 16.0, y + 170.0);
                fill_rounded(dc, clr_r, 7.0, rgba(239, 68, 68, 0.25));
                draw_text_aligned(dc, &r.f_small, "Clear", clr_r, rgba(254, 202, 202, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: clr_r.left, y: clr_r.top, w: 66.0, h: 28.0, action: SettingsAction::ClearFocusAudioFile, slider: None });
            } else {
                draw_text_aligned(dc, &r.f_small, "Supports 48kHz seamless equal-power looping WAV, MP3, M4A, or FLAC files.", rect(x + 16.0, y + 136.0, x + w - 16.0, y + 172.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            }
            y += 202.0;
        }
        SettingsSection::Ai => {
            y = draw_card_header(dc, r, x, y, "AI Provider (Cloud or 100% Offline Local)");
            draw_card_box(dc, rect(x, y, x + w, y + 54.0));
            let pv_gap = 8.0_f32;
            let pv_w = (w - 24.0 - pv_gap * 2.0) / 3.0;
            for (idx, prov) in AiProvider::ALL.into_iter().enumerate() {
                let bx = x + 12.0 + idx as f32 * (pv_w + pv_gap);
                let br = rect(bx, y + 10.0, bx + pv_w, y + 44.0);
                let sel = g.config.ai_provider == prov;
                fill_rounded(
                    dc,
                    br,
                    9.0,
                    if sel {
                        rgba(99, 102, 241, 0.90)
                    } else {
                        rgba(26, 26, 29, 1.0)
                    },
                );
                draw_text_aligned(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    prov.label(),
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: pv_w,
                    h: 34.0,
                    action: SettingsAction::SetAiProvider(prov),
                    slider: None,
                });
            }
            y += 68.0;

            if g.config.ai_provider == AiProvider::GeminiCloud {
                y = draw_card_header(dc, r, x, y, "Gemini API Credentials (Windows DPAPI Protected)");
                draw_card_box(dc, rect(x, y, x + w, y + 114.0));

                let key_focused = g.focused == EditField::ApiKey;
                let key_r = rect(x + 16.0, y + 14.0, x + w - 170.0, y + 48.0);
                fill_rounded(dc, key_r, 8.0, rgba(26, 26, 29, 1.0));
                if key_focused {
                    stroke_rounded(dc, key_r, 8.0, rgba(10, 132, 255, 0.9), 1.2);
                }

                let key_disp = if g.api_key.is_empty() {
                    if key_focused { "|".into() } else { "Click here to type or Paste Gemini API Key...".into() }
                } else if g.show_key || key_focused {
                    if key_focused { format!("{}|", g.api_key) } else { g.api_key.clone() }
                } else {
                    format!("••••••••••••{}", &g.api_key[g.api_key.len().saturating_sub(4)..])
                };
                draw_text_aligned(
                    dc, &r.f_mono, &key_disp,
                    rect(key_r.left + 10.0, key_r.top, key_r.right - 10.0, key_r.bottom),
                    if g.api_key.is_empty() && !key_focused { rgba(130, 136, 154, 1.0) } else { rgba(255, 255, 255, 1.0) },
                    DWRITE_TEXT_ALIGNMENT_LEADING, true,
                );
                g.hit_boxes.push(HitBox { x: key_r.left, y: key_r.top, w: key_r.right - key_r.left, h: 34.0, action: SettingsAction::FocusField(EditField::ApiKey), slider: None });

                for (bx, bw, lbl, act, bg) in [
                    (x + w - 160.0, 68.0, "Paste", SettingsAction::PasteApiKey, rgba(26, 26, 29, 1.0)),
                    (x + w - 84.0, 68.0, "Clear", SettingsAction::ClearApiKey, rgba(239, 68, 68, 0.22)),
                ] {
                    let br = rect(bx, y + 14.0, bx + bw, y + 48.0);
                    fill_rounded(dc, br, 8.0, bg);
                    draw_text_aligned(dc, &r.f_small, lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    g.hit_boxes.push(HitBox { x: bx, y: y + 14.0, w: bw, h: 34.0, action: act, slider: None });
                }

                draw_toggle_row(dc, r, g, x, y + 60.0, w, "Reveal Plaintext Key in Editor", g.show_key, SettingsAction::ToggleShowKey, false);
                y += 130.0;

                // Compact Gemini Model Dropdown Selector + Custom Model ID
                let models = g.config.effective_models();
                let hdr_y = y;
                let hdr_title = format!("Active Gemini Model ({} Available)", models.len());
                y = draw_card_header(dc, r, x, y, &hdr_title);
                let ref_r = rect(x + w - 134.0, hdr_y - 2.0, x + w, hdr_y + 20.0);
                fill_rounded(dc, ref_r, 6.0, rgba(99, 102, 241, 0.28));
                let ref_lbl = if g.models_busy { "Refreshing..." } else { "↻ Refresh All Models" };
                draw_text_aligned(dc, &r.f_small, ref_lbl, ref_r, rgba(224, 224, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: ref_r.left, y: ref_r.top, w: 134.0, h: 22.0, action: SettingsAction::RefreshModels, slider: None });

                let card_h = 104.0_f32;
                draw_card_box(dc, rect(x, y, x + w, y + card_h));

                let trig_r = rect(x + 14.0, y + 10.0, x + w - 14.0, y + 44.0);
                fill_rounded(dc, trig_r, 9.0, rgba(26, 26, 29, 1.0));
                if g.ai_model_dropdown_open {
                    stroke_rounded(dc, trig_r, 9.0, rgba(99, 102, 241, 0.90), 1.1);
                }
                draw_text_aligned(dc, &r.f_bold, &g.config.ai_model, rect(trig_r.left + 12.0, trig_r.top, trig_r.right - 34.0, trig_r.bottom), rgba(248, 250, 252, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &r.f_small, if g.ai_model_dropdown_open { "⌃" } else { "⌄" }, rect(trig_r.right - 30.0, trig_r.top, trig_r.right - 6.0, trig_r.bottom), rgba(165, 180, 252, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.ai_model_dropdown_rect = Some(trig_r);
                g.hit_boxes.push(HitBox { x: trig_r.left, y: trig_r.top, w: trig_r.right - trig_r.left, h: 34.0, action: SettingsAction::ToggleAiModelDropdown, slider: None });

                let cm_y = y + 58.0;
                draw_row_divider(dc, x, cm_y - 6.0, w);
                draw_text_aligned(dc, &r.f_small, "Custom Model ID:", rect(x + 14.0, cm_y, x + 136.0, cm_y + 34.0), rgba(185, 192, 210, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let cm_focused = g.focused == EditField::CustomModel;
                let cm_r = rect(x + 138.0, cm_y + 2.0, x + w - 108.0, cm_y + 32.0);
                fill_rounded(dc, cm_r, 8.0, rgba(26, 26, 29, 1.0));
                if cm_focused {
                    stroke_rounded(dc, cm_r, 8.0, rgba(10, 132, 255, 0.9), 1.1);
                }
                let cm_disp = if cm_focused {
                    format!("{}|", g.custom_model_buf)
                } else if g.custom_model_buf.is_empty() {
                    "Type any custom model id (e.g. gemini-3.5-flash-lite)...".into()
                } else {
                    g.custom_model_buf.clone()
                };
                draw_text_aligned(dc, &r.f_mono, &cm_disp, rect(cm_r.left + 8.0, cm_r.top, cm_r.right - 8.0, cm_r.bottom), rgba(255, 255, 255, 0.95), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                g.hit_boxes.push(HitBox { x: cm_r.left, y: cm_r.top, w: cm_r.right - cm_r.left, h: 30.0, action: SettingsAction::FocusField(EditField::CustomModel), slider: None });

                let set_r = rect(x + w - 98.0, cm_y + 2.0, x + w - 14.0, cm_y + 32.0);
                fill_rounded(dc, set_r, 8.0, rgba(10, 132, 255, 0.85));
                draw_text_aligned(dc, &r.f_small, "Use Model", set_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: set_r.left, y: set_r.top, w: 84.0, h: 30.0, action: SettingsAction::ApplyCustomModel, slider: None });
                y += card_h + 16.0;
            } else {
                let hdr_y = y;
                let prov_title = format!("{} Server & Model (100% Offline · No API Key)", g.config.ai_provider.label());
                y = draw_card_header(dc, r, x, y, &prov_title);
                let ref_r = rect(x + w - 150.0, hdr_y - 2.0, x + w, hdr_y + 20.0);
                fill_rounded(dc, ref_r, 6.0, rgba(99, 102, 241, 0.28));
                let ref_lbl = if g.local_models_busy {
                    "Discovering..."
                } else {
                    "↻ Refresh Local Models"
                };
                draw_text_aligned(dc, &r.f_small, ref_lbl, ref_r, rgba(224, 224, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox {
                    x: ref_r.left,
                    y: ref_r.top,
                    w: 150.0,
                    h: 22.0,
                    action: SettingsAction::RefreshLocalModels,
                    slider: None,
                });

                let has_chips = !g.local_ai_models.is_empty();
                let local_card_h = if has_chips { 156.0 } else { 142.0 };
                draw_card_box(dc, rect(x, y, x + w, y + local_card_h));

                // Base URL Row
                draw_text_aligned(dc, &r.f_small, "Base URL:", rect(x + 14.0, y + 12.0, x + 114.0, y + 44.0), rgba(185, 192, 210, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let url_focused = g.focused == EditField::LocalAiBaseUrl;
                let url_r = rect(x + 118.0, y + 12.0, x + w - 108.0, y + 44.0);
                fill_rounded(dc, url_r, 8.0, rgba(26, 26, 29, 1.0));
                if url_focused {
                    stroke_rounded(dc, url_r, 8.0, rgba(10, 132, 255, 0.9), 1.1);
                }
                let url_disp = if url_focused {
                    format!("{}|", g.local_ai_base_url_buf)
                } else if g.local_ai_base_url_buf.is_empty() {
                    g.config.ai_provider.default_base_url().to_string()
                } else {
                    g.local_ai_base_url_buf.clone()
                };
                draw_text_aligned(dc, &r.f_mono, &url_disp, rect(url_r.left + 10.0, url_r.top, url_r.right - 10.0, url_r.bottom), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                g.hit_boxes.push(HitBox { x: url_r.left, y: url_r.top, w: url_r.right - url_r.left, h: 32.0, action: SettingsAction::FocusField(EditField::LocalAiBaseUrl), slider: None });

                let def_r = rect(x + w - 98.0, y + 12.0, x + w - 14.0, y + 44.0);
                fill_rounded(dc, def_r, 8.0, rgba(26, 26, 29, 1.0));
                draw_text_aligned(dc, &r.f_small, "Default", def_r, rgba(203, 213, 225, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: def_r.left, y: def_r.top, w: 84.0, h: 32.0, action: SettingsAction::ResetLocalAiBaseUrl, slider: None });

                // Local Model Row
                let lm_y = y + 58.0;
                draw_row_divider(dc, x, lm_y - 6.0, w);
                draw_text_aligned(dc, &r.f_small, "Local Model:", rect(x + 14.0, lm_y, x + 114.0, lm_y + 32.0), rgba(185, 192, 210, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let lm_focused = g.focused == EditField::LocalAiModel;
                let lm_r = rect(x + 118.0, lm_y, x + w - 108.0, lm_y + 32.0);
                fill_rounded(dc, lm_r, 8.0, rgba(26, 26, 29, 1.0));
                if lm_focused {
                    stroke_rounded(dc, lm_r, 8.0, rgba(10, 132, 255, 0.9), 1.1);
                }
                let lm_disp = if lm_focused {
                    format!("{}|", g.local_ai_model_buf)
                } else if g.local_ai_model_buf.is_empty() {
                    if g.config.ai_provider == AiProvider::OllamaLocal {
                        "e.g. llama3.2:latest or qwen2.5:7b".into()
                    } else {
                        "e.g. qwen2.5-7b-instruct".into()
                    }
                } else {
                    g.local_ai_model_buf.clone()
                };
                draw_text_aligned(
                    dc,
                    &r.f_mono,
                    &lm_disp,
                    rect(lm_r.left + 10.0, lm_r.top, lm_r.right - 10.0, lm_r.bottom),
                    if g.local_ai_model_buf.is_empty() && !lm_focused {
                        rgba(130, 136, 154, 1.0)
                    } else {
                        rgba(244, 244, 248, 0.96)
                    },
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                g.hit_boxes.push(HitBox { x: lm_r.left, y: lm_r.top, w: lm_r.right - lm_r.left, h: 32.0, action: SettingsAction::FocusField(EditField::LocalAiModel), slider: None });

                let use_r = rect(x + w - 98.0, lm_y, x + w - 14.0, lm_y + 32.0);
                fill_rounded(dc, use_r, 8.0, rgba(10, 132, 255, 0.85));
                draw_text_aligned(dc, &r.f_small, "Use Model", use_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: use_r.left, y: use_r.top, w: 84.0, h: 32.0, action: SettingsAction::ApplyLocalAiModel, slider: None });

                // Discovered local model chips or helpful offline hint
                let chips_y = y + 104.0;
                draw_row_divider(dc, x, chips_y - 6.0, w);
                if g.local_ai_models.is_empty() {
                    let hint = if g.config.ai_provider == AiProvider::OllamaLocal {
                        "Click '↻ Refresh Local Models' to discover installed Ollama models (/api/tags)."
                    } else {
                        "Click '↻ Refresh Local Models' to discover loaded LM Studio models (/v1/models)."
                    };
                    draw_text_aligned(dc, &r.f_small, hint, rect(x + 14.0, chips_y, x + w - 14.0, chips_y + 30.0), rgba(155, 162, 182, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                } else {
                    let mut cx = x + 14.0;
                    let models_snap = g.local_ai_models.clone();
                    for m_name in models_snap {
                        let cw = (m_name.chars().count() as f32 * 6.8 + 20.0).clamp(68.0, 168.0);
                        if cx + cw > x + w - 14.0 {
                            break;
                        }
                        let cr = rect(cx, chips_y + 2.0, cx + cw, chips_y + 32.0);
                        let sel = g.config.local_ai_model == m_name;
                        fill_rounded(
                            dc,
                            cr,
                            8.0,
                            if sel {
                                rgba(99, 102, 241, 0.88)
                            } else {
                                rgba(26, 26, 29, 1.0)
                            },
                        );
                        draw_text_aligned(dc, &r.f_small, &m_name, rect(cr.left + 8.0, cr.top, cr.right - 8.0, cr.bottom), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        g.hit_boxes.push(HitBox {
                            x: cr.left,
                            y: cr.top,
                            w: cw,
                            h: 30.0,
                            action: SettingsAction::SelectLocalAiModel(m_name),
                            slider: None,
                        });
                        cx += cw + 6.0;
                    }
                }
                y += local_card_h + 16.0;
            }

            // Reliability & Auto-Fallback (Persona & Web Search removed in v0.88.0)
            y = draw_card_header(dc, r, x, y, "Reliability & Auto-Fallback");
            let p_card_h = 52.0;
            draw_card_box(dc, rect(x, y, x + w, y + p_card_h));
            draw_toggle_row(dc, r, g, x, y, w, "Auto-Fallback to Working Model on Quota / Busy (429 / 503)", g.config.ai_auto_fallback, SettingsAction::ToggleAutoFallbackSetting, false);
            y += p_card_h + 16.0;

            // Neural Read Aloud (Arabic + English TTS)
            y = draw_card_header(dc, r, x, y, "Neural Read Aloud (Arabic & English Auto-Detected)");
            draw_card_box(dc, rect(x, y, x + w, y + 54.0));
            let vw3 = (w - 36.0) / 3.0;
            for (idx, vp) in TtsVoicePref::ALL.iter().enumerate() {
                let bx = x + 12.0 + idx as f32 * (vw3 + 6.0);
                let br = rect(bx, y + 10.0, bx + vw3, y + 44.0);
                let active = g.config.tts_voice_pref == *vp;
                fill_rounded(dc, br, 8.0, if active { rgba(94, 92, 230, 0.86) } else { rgba(255, 255, 255, 0.06) });
                draw_text_aligned(dc, &r.f_small, vp.label(), br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: vw3, h: 34.0, action: SettingsAction::SetTtsVoicePref(*vp), slider: None });
            }
            y += 68.0;

            // Hotkeys & Instant Actions Card
            y = draw_card_header(dc, r, x, y, "Global Hotkeys & Instant Actions");
            draw_card_box(dc, rect(x, y, x + w, y + 466.0));
            draw_hotkey_row(dc, r, g, x, y, w, "Ask Gemini Hotkey", g.config.ai_hotkey.display_string(), g.recording == RecordTarget::AiHotkey, SettingsAction::StartRecordHotkey(RecordTarget::AiHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 46.0, w, "Snip Screen to AI Hotkey", g.config.snip_hotkey.display_string(), g.recording == RecordTarget::SnipHotkey, SettingsAction::StartRecordHotkey(RecordTarget::SnipHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 92.0, w, "Screen OCR Hotkey (AR + EN)", g.config.ocr_hotkey.display_string(), g.recording == RecordTarget::OcrHotkey, SettingsAction::StartRecordHotkey(RecordTarget::OcrHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 138.0, w, "Instant AI Action on Selection Hotkey", g.config.ai_quick_action_hotkey.display_string(), g.recording == RecordTarget::QuickAiHotkey, SettingsAction::StartRecordHotkey(RecordTarget::QuickAiHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 184.0, w, "Open Recorder Studio Hotkey", g.config.recorder_hotkey.display_string(), g.recording == RecordTarget::RecorderHotkey, SettingsAction::StartRecordHotkey(RecordTarget::RecorderHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 230.0, w, "Global Voice Dictation Hotkey (AR + EN)", g.config.dictation_hotkey.display_string(), g.recording == RecordTarget::DictationHotkey, SettingsAction::StartRecordHotkey(RecordTarget::DictationHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 276.0, w, "Instant AR <-> EN Translator Pill Hotkey", g.config.translate_hotkey.display_string(), g.recording == RecordTarget::TranslateHotkey, SettingsAction::StartRecordHotkey(RecordTarget::TranslateHotkey), true);
            draw_toggle_row(dc, r, g, x, y + 322.0, w, "Voice Dictation Hold-to-Talk Mode (release finishes)", g.config.dictation_hold_mode, SettingsAction::ToggleDictationHoldMode, true);
            draw_button_row(dc, r, g, x, y + 370.0, w, "Instant AI Default Action Mode", g.config.ai_quick_action_mode.label(), SettingsAction::CycleQuickAiMode, true);
            draw_button_row(dc, r, g, x, y + 416.0, w, "Restore Default Shortcuts", "Reset Hotkeys", SettingsAction::ResetHotkeys, false);
            y += 482.0;

            // Screen Region OCR Settings Card
            y = draw_card_header(dc, r, x, y, "Screen Region OCR (High-DPI Preprocessing + AI Vision)");
            draw_card_box(dc, rect(x, y, x + w, y + 144.0));
            draw_button_row(dc, r, g, x, y, w, "Screen OCR Language Mode", g.config.ocr_language.label(), SettingsAction::CycleOcrLanguage, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Use Gemini Vision for Screen OCR (Ultra-Accurate)", g.config.ocr_use_gemini_vision, SettingsAction::ToggleOcrGeminiVision, true);
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Auto Gemini Vision Fallback When Offline OCR Fails", g.config.ocr_vision_fallback, SettingsAction::ToggleOcrVisionFallback, false);
            y += 160.0;
        }
        SettingsSection::Prayer => {
            y = draw_card_header(dc, r, x, y, "Egypt City Preset (Egyptian General Authority of Survey 19.5°/17.5°)");
            draw_card_box(dc, rect(x, y, x + w, y + 54.0));
            let cw = (w - 36.0) / 5.0;
            for (idx, preset) in EGYPT_CITY_PRESETS.iter().enumerate() {
                let short = preset.name.split(',').next().unwrap_or(preset.name);
                let bx = x + 12.0 + idx as f32 * (cw + 3.0);
                let br = rect(bx, y + 10.0, bx + cw, y + 44.0);
                let sel = g.config.prayer.city == preset.name;
                fill_rounded(dc, br, 8.0, if sel { rgba(48, 209, 88, 0.30) } else { rgba(255, 255, 255, 0.06) });
                if sel { stroke_rounded(dc, br, 8.0, rgba(48, 209, 88, 0.7), 1.0); }
                draw_text_aligned(dc, &r.f_small, short, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: bx, y: br.top, w: cw, h: 34.0, action: SettingsAction::SelectCityPreset(idx), slider: None });
            }
            y += 68.0;

            y = draw_card_header(dc, r, x, y, "Coordinates, Adhan & Media Automation");
            draw_card_box(dc, rect(x, y, x + w, y + 294.0));
            draw_coord_inputs(dc, r, g, x, y, w);
            draw_toggle_row(dc, r, g, x, y + 54.0, w, "Show Non-Intrusive Prayer Arrival Reminders", g.config.prayer.reminders_enabled, SettingsAction::TogglePrayerReminders, true);
            draw_toggle_row(dc, r, g, x, y + 102.0, w, "Play Adhan / Soft Chime When Prayer Time Arrives", g.config.prayer.chime_enabled, SettingsAction::TogglePrayerChime, true);
            draw_toggle_row(dc, r, g, x, y + 150.0, w, "10-Minute Pre-Prayer Reminder Banner", g.config.prayer.pre_reminder_10m_enabled, SettingsAction::TogglePrayerPreReminder10m, true);
            draw_toggle_row(dc, r, g, x, y + 198.0, w, "Pause Media at Prayer Time (One-Shot; Respects Manual Resume)", g.config.prayer.pause_media_at_prayer, SettingsAction::TogglePrayerPauseMedia, true);
            draw_toggle_row(dc, r, g, x, y + 246.0, w, "Show Next Prayer Countdown in Collapsed Pill", g.config.show_prayer_in_idle_pill, SettingsAction::TogglePrayerIdlePill, false);
            y += 308.0;

            y = draw_card_header(dc, r, x, y, "Nens OLED Celestial Prayer Preview (Sakkal Majalla)");
            draw_card_box(dc, rect(x, y, x + w, y + 132.0));
            let pv_shell = rect(x + 12.0, y + 10.0, x + w - 12.0, y + 122.0);
            fill_rounded(dc, pv_shell, 16.0, rgba(0, 0, 0, 1.0));
            let pv_mid = pv_shell.left + (pv_shell.right - pv_shell.left) * 0.52;
            fill_rounded(dc, rect(pv_shell.left + 10.0, pv_shell.top + 8.0, pv_mid - 4.0, pv_shell.top + 66.0), 12.0, rgba(18, 18, 20, 1.0));
            let pa_l = pv_shell.left + 26.0;
            let pa_r = pv_mid - 20.0;
            let pa_y = pv_shell.top + 48.0;
            if let Ok(br) = dc.CreateSolidColorBrush(&rgba(52, 211, 153, 0.30), None) {
                dc.DrawLine(Vector2::new(pa_l, pa_y), Vector2::new(pa_r, pa_y), &br, 1.0, None);
            }
            if let Ok(arc_br) = dc.CreateSolidColorBrush(&rgba(52, 211, 153, 0.88), None) {
                let segs = 12usize;
                for s in 0..segs {
                    let t0 = s as f32 / segs as f32;
                    let t1 = (s + 1) as f32 / segs as f32;
                    let x0 = pa_l + (pa_r - pa_l) * t0;
                    let y0 = pa_y - 24.0 * (t0 * std::f32::consts::PI).sin();
                    let x1 = pa_l + (pa_r - pa_l) * t1;
                    let y1 = pa_y - 24.0 * (t1 * std::f32::consts::PI).sin();
                    dc.DrawLine(Vector2::new(x0, y0), Vector2::new(x1, y1), &arc_br, 1.8, None);
                }
            }
            fill_rounded(dc, rect((pa_l + pa_r) * 0.5 - 4.0, pa_y - 28.0, (pa_l + pa_r) * 0.5 + 4.0, pa_y - 20.0), 4.0, rgba(253, 224, 71, 0.96));
            draw_text_aligned_rtl(dc, &r.f_ar_title, "العشاء", rect(pv_mid + 8.0, pv_shell.top + 8.0, pv_shell.right - 14.0, pv_shell.top + 40.0), rgba(255, 255, 255, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned_rtl(dc, &r.f_ar_body, "٠٧:٢٨ م  ·  بعد ٤٢ دقيقة", rect(pv_mid + 8.0, pv_shell.top + 40.0, pv_shell.right - 14.0, pv_shell.top + 66.0), rgba(52, 211, 153, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let rows_ar = [("العشاء", "٠٧:٢٨ م", true), ("المغرب", "٠٦:٠٠ م", false), ("العصر", "٠٣:٢٢ م", false), ("الظهر", "١٢:٠٠ م", false), ("الفجر", "٠٥:٠٤ ص", false)];
            let pw5 = (pv_shell.right - pv_shell.left - 36.0) / 5.0;
            for (ri, (pnm, ptm, nxt)) in rows_ar.iter().enumerate() {
                let rx = pv_shell.left + 10.0 + ri as f32 * (pw5 + 4.0);
                let rr = rect(rx, pv_shell.top + 72.0, rx + pw5, pv_shell.bottom - 8.0);
                fill_rounded(dc, rr, 9.0, if *nxt { rgba(16, 42, 34, 1.0) } else { rgba(18, 18, 20, 0.95) });
                draw_text_aligned_rtl(dc, &r.f_small, &format!("{pnm} {ptm}"), rr, rgba(244, 244, 248, if *nxt { 0.98 } else { 0.78 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            }
            y += 146.0;
        }
        SettingsSection::ShelfClipboard => {
            let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            y = draw_card_header(dc, r, x, y, "Floating Basket & Smart Shelf Behavior · Live Preview");
            let prev_h = 148.0_f32;
            draw_card_box(dc, rect(x, y, x + w, y + prev_h));
            let half_w = (w - 34.0) * 0.5;

            // Left Preview: Mouse-Jiggle Floating Basket
            let left_r = rect(x + 12.0, y + 12.0, x + 12.0 + half_w, y + prev_h - 12.0);
            fill_rounded(dc, left_r, 12.0, rgba(0, 0, 0, 1.0));
            draw_text_aligned(dc, &r.f_bold, "Floating Basket (Jiggle Drag)", rect(left_r.left + 10.0, left_r.top + 6.0, left_r.right - 10.0, left_r.top + 24.0), rgba(226, 232, 240, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let jiggle_x = (anim_s * 5.2).sin() * 7.0;
            let file_chip = rect(left_r.left + 16.0 + jiggle_x, left_r.top + 48.0, left_r.left + 84.0 + jiggle_x, left_r.top + 74.0);
            fill_rounded(dc, file_chip, 8.0, rgba(28, 30, 40, 1.0));
            draw_text_aligned(dc, &r.f_small, "photo.png", file_chip, rgba(186, 230, 253, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            // Mini 4-tile basket
            let bk_r = rect(left_r.right - 114.0, left_r.top + 32.0, left_r.right - 12.0, left_r.bottom - 12.0);
            fill_rounded(dc, bk_r, 12.0, rgba(12, 12, 15, 1.0));
            stroke_rounded(dc, bk_r, 12.0, rgba(255, 255, 255, 0.16), 1.0);
            let active_tile = ((anim_s * 1.1) as usize) % 4;
            let tile_lbls = ["Drop", "Studio", "Phone", "AI"];
            let tile_cols = [
                rgba(56, 189, 248, 0.30),
                rgba(129, 140, 248, 0.30),
                rgba(52, 211, 153, 0.30),
                rgba(192, 132, 252, 0.30),
            ];
            let mtw = (bk_r.right - bk_r.left - 14.0) * 0.5;
            let mth = (bk_r.bottom - bk_r.top - 14.0) * 0.5;
            for ti in 0..4usize {
                let tc = (ti % 2) as f32;
                let tr_row = (ti / 2) as f32;
                let tr = rect(
                    bk_r.left + 5.0 + tc * (mtw + 4.0),
                    bk_r.top + 5.0 + tr_row * (mth + 4.0),
                    bk_r.left + 5.0 + tc * (mtw + 4.0) + mtw,
                    bk_r.top + 5.0 + tr_row * (mth + 4.0) + mth,
                );
                fill_rounded(dc, tr, 6.0, if ti == active_tile { tile_cols[ti] } else { rgba(24, 24, 28, 1.0) });
                draw_text_aligned(dc, &r.f_small, tile_lbls[ti], tr, rgba(244, 244, 248, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            }
            draw_text_aligned(dc, &r.f_small, "Shake dragged files for Basket · Spacebar to Quick Look", rect(left_r.left + 10.0, left_r.bottom - 24.0, left_r.right - 10.0, left_r.bottom - 6.0), rgba(148, 163, 184, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);

            // Right Preview: Smart Shelf & Clipboard
            let right_r = rect(left_r.right + 10.0, y + 12.0, x + w - 12.0, y + prev_h - 12.0);
            fill_rounded(dc, right_r, 12.0, rgba(0, 0, 0, 1.0));
            draw_text_aligned(dc, &r.f_bold, "Smart Shelf, Phone Files & Clipboard", rect(right_r.left + 10.0, right_r.top + 6.0, right_r.right - 10.0, right_r.top + 24.0), rgba(226, 232, 240, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let pin_r = rect(right_r.left + 12.0, right_r.top + 34.0, right_r.right - 12.0, right_r.top + 64.0);
            fill_rounded(dc, pin_r, 9.0, rgba(20, 20, 24, 1.0));
            draw_text_aligned(dc, &r.f_small, "📌  invoice.pdf · Quick Look Shared-Element Zoom", rect(pin_r.left + 10.0, pin_r.top, pin_r.right - 10.0, pin_r.bottom), rgba(244, 244, 248, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);

            let clip_r = rect(right_r.left + 12.0, right_r.top + 72.0, right_r.right - 12.0, right_r.top + 102.0);
            fill_rounded(dc, clip_r, 9.0, rgba(22, 24, 30, 1.0));
            fill_rounded(dc, rect(clip_r.left + 8.0, clip_r.top + 7.0, clip_r.left + 24.0, clip_r.bottom - 7.0), 4.0, rgba(99, 102, 241, if g.config.clipboard_history_enabled { 1.0 } else { 0.35 }));
            let clip_txt = if g.config.clipboard_history_enabled {
                "#6366F1 · Smart Color & Math"
            } else {
                "Clipboard Monitoring Paused"
            };
            draw_text_aligned(dc, &r.f_small, clip_txt, rect(clip_r.left + 32.0, clip_r.top, clip_r.right - 8.0, clip_r.bottom), rgba(186, 200, 224, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let clean_cap = if g.config.shelf_auto_clean_mins == 0 {
                "Auto-Clean: Off · Pinned always kept".to_string()
            } else {
                format!("Auto-Clean: {}m · Pinned protected", g.config.shelf_auto_clean_mins)
            };
            draw_text_aligned(dc, &r.f_small, &clean_cap, rect(right_r.left + 12.0, right_r.bottom - 22.0, right_r.right - 12.0, right_r.bottom - 4.0), rgba(148, 163, 184, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            y += prev_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Smart Clipboard Intelligence, Quick Look & File Shelf");
            draw_card_box(dc, rect(x, y, x + w, y + 128.0));
            draw_toggle_row(dc, r, g, x, y, w, "Monitor Windows Clipboard History (Smart Color / Math / URL / JSON / Paths)", g.config.clipboard_history_enabled, SettingsAction::ToggleClipboardHistory, true);
            draw_text_aligned(
                dc, &r.f_small,
                "Smart Clipboard detects Colors (#HEX/RGB/HSL with live swatches & converters), Math/Unit conversions, URLs, JSON/Code, and local Paths. Press Space or double-click any item for Quick Look preview.",
                rect(x + 16.0, y + 54.0, x + w - 16.0, y + 120.0),
                rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, false,
            );
            y += 144.0;

            y = draw_card_header(dc, r, x, y, "Downloads Watcher -> Auto-Shelf");
            let dl_card_h = 128.0_f32;
            draw_card_box(dc, rect(x, y, x + w, y + dl_card_h));
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y,
                w,
                "Auto-Add Completed Downloads to Shelf (Ignores .crdownload/.tmp/.part)",
                g.config.downloads_auto_shelf_enabled,
                SettingsAction::ToggleDownloadsAutoShelf,
                true,
            );
            let dl_ttl_lbl = if g.config.downloads_auto_shelf_ttl_mins == 0 {
                "Auto-Prune Downloads: Keep Forever (Pinned always protected)".to_string()
            } else {
                format!(
                    "Auto-Prune Downloads After: {}m (Default 5m · Pinned protected)",
                    g.config.downloads_auto_shelf_ttl_mins
                )
            };
            draw_text_aligned(
                dc,
                &r.f_small,
                &dl_ttl_lbl,
                rect(x + 16.0, y + 54.0, x + w - 16.0, y + 76.0),
                rgba(212, 214, 224, 1.0),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let dl_presets: [(&str, u32); 5] = [
                ("Off", 0),
                ("2m", 2),
                ("5m", 5),
                ("15m", 15),
                ("60m", 60),
            ];
            let dl_gap = 8.0_f32;
            let dl_pw = (w - 32.0 - dl_gap * 4.0) / 5.0;
            for (idx, (lbl, mins)) in dl_presets.into_iter().enumerate() {
                let bx = x + 16.0 + idx as f32 * (dl_pw + dl_gap);
                let br = rect(bx, y + 82.0, bx + dl_pw, y + 114.0);
                let active = g.config.downloads_auto_shelf_ttl_mins == mins;
                fill_rounded(
                    dc,
                    br,
                    8.0,
                    if active {
                        rgba(10, 132, 255, 0.88)
                    } else {
                        rgba(26, 26, 29, 1.0)
                    },
                );
                draw_text_aligned(
                    dc,
                    if active { &r.f_bold } else { &r.f_small },
                    lbl,
                    br,
                    rgba(255, 255, 255, 1.0),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: dl_pw,
                    h: 32.0,
                    action: SettingsAction::SetDownloadsAutoShelfTtl(mins),
                    slider: None,
                });
            }
            y += dl_card_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Smart Shelf Auto-Clean (Pin Protected)");
            draw_card_box(dc, rect(x, y, x + w, y + 114.0));
            let clean_lbl = if g.config.shelf_auto_clean_mins == 0 {
                "Auto-Clean Temporary Items: Off (Pinned items always kept)".to_string()
            } else {
                format!("Auto-Clean Temporary Items: Every {} min (Pinned items protected)", g.config.shelf_auto_clean_mins)
            };
            draw_text_aligned(dc, &r.f_small, &clean_lbl, rect(x + 16.0, y + 10.0, x + w - 16.0, y + 32.0), rgba(212, 214, 224, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let presets: [(&str, u32); 4] = [("Off", 0), ("1h", 60), ("6h", 360), ("24h", 1440)];
            let pw_b = 58.0;
            for (idx, (lbl, mins)) in presets.iter().enumerate() {
                let bx = x + 16.0 + idx as f32 * (pw_b + 8.0);
                let br = rect(bx, y + 40.0, bx + pw_b, y + 72.0);
                let active = g.config.shelf_auto_clean_mins == *mins;
                fill_rounded(dc, br, 8.0, if active { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.08) });
                draw_text_aligned(dc, &r.f_small, lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: pw_b, h: 32.0, action: SettingsAction::SetShelfAutoCleanMins(*mins), slider: None });
            }
            let cust_x = x + 16.0 + 4.0 * (pw_b + 8.0) + 12.0;
            let cust_box = rect(cust_x, y + 40.0, x + w - 98.0, y + 72.0);
            let cust_foc = g.focused == EditField::ShelfCleanCustom;
            fill_rounded(dc, cust_box, 7.0, rgba(12, 14, 20, 1.0));
            stroke_rounded(dc, cust_box, 7.0, if cust_foc { rgba(10, 132, 255, 0.9) } else { rgba(255, 255, 255, 0.14) }, 1.0);
            let cust_disp = if cust_foc { format!("{}|", g.shelf_clean_buf) } else { g.shelf_clean_buf.clone() };
            draw_text_aligned(dc, &r.f_mono, &cust_disp, rect(cust_box.left + 8.0, cust_box.top, cust_box.right - 8.0, cust_box.bottom), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            g.hit_boxes.push(HitBox { x: cust_box.left, y: cust_box.top, w: (cust_box.right - cust_box.left).max(40.0), h: 32.0, action: SettingsAction::FocusField(EditField::ShelfCleanCustom), slider: None });
            let app_r = rect(x + w - 90.0, y + 40.0, x + w - 16.0, y + 72.0);
            fill_rounded(dc, app_r, 8.0, rgba(52, 211, 153, 0.24));
            draw_text_aligned(dc, &r.f_small, "Apply", app_r, rgba(167, 243, 208, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: app_r.left, y: app_r.top, w: 74.0, h: 32.0, action: SettingsAction::ApplyShelfCleanCustom, slider: None });
            draw_text_aligned(dc, &r.f_small, "Custom example: 45m, 2h, or raw minutes (e.g. 90). Hover any Shelf item to Pin/Unpin.", rect(x + 16.0, y + 80.0, x + w - 16.0, y + 106.0), rgba(155, 162, 180, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            y += 130.0;
        }
        SettingsSection::Recorder => {
            let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            y = draw_card_header(dc, r, x, y, "Recorder Side-Island Indicator · Live Preview");
            let prev_h = 128.0_f32;
            draw_card_box(dc, rect(x, y, x + w, y + prev_h));
            let stage_r = rect(x + 12.0, y + 12.0, x + w - 12.0, y + 82.0);
            fill_rounded(dc, stage_r, 12.0, rgba(10, 10, 13, 1.0));
            let scx = (stage_r.left + stage_r.right) * 0.5;
            let pill_top = stage_r.top + 16.0;
            let pill_bot = pill_top + 32.0;

            // Left Focus Side Island + Center Notch + Right Recording Side Island (aligned baseline)
            let focus_r = rect(scx - 208.0, pill_top, scx - 98.0, pill_bot);
            fill_rounded(dc, focus_r, 16.0, rgba(0, 0, 0, 1.0));
            draw_text_aligned(dc, &r.f_small, "Focus  24:12", focus_r, rgba(52, 211, 153, 0.88), DWRITE_TEXT_ALIGNMENT_CENTER, true);

            let notch_r = rect(scx - 86.0, pill_top, scx + 86.0, pill_bot);
            fill_rounded(dc, notch_r, 16.0, rgba(0, 0, 0, 1.0));
            draw_text_aligned(dc, &r.f_small, "Nens Notch", notch_r, rgba(148, 163, 184, 0.72), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if g.config.privacy_indicators_enabled {
                if let Ok(cam_dot) = dc.CreateSolidColorBrush(&rgba(48, 209, 88, 0.95), None) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(notch_r.right - 14.0, (pill_top + pill_bot) * 0.5), radiusX: 3.0, radiusY: 3.0 }, &cam_dot);
                }
            }

            let rec_r = rect(notch_r.right + 12.0, pill_top, notch_r.right + 128.0, pill_bot);
            fill_rounded(dc, rec_r, 16.0, rgba(0, 0, 0, 1.0));
            let pulse = 0.45 + 0.55 * (anim_s * 3.4).sin().abs();
            if let Ok(dot) = dc.CreateSolidColorBrush(&rgba(239, 68, 68, pulse), None) {
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(rec_r.left + 15.0, (pill_top + pill_bot) * 0.5), radiusX: 4.5, radiusY: 4.5 }, &dot);
            }
            let secs = (anim_s as u32) % 60;
            draw_text_aligned(dc, &r.f_mono, &format!("00:{secs:02}"), rect(rec_r.left + 24.0, pill_top, rec_r.right - 38.0, pill_bot), rgba(248, 250, 252, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let audio_on = g.config.recorder.record_system_audio || g.config.recorder.record_mic_audio;
            for b in 0..4usize {
                let bh = if audio_on {
                    3.0 + 9.0 * ((anim_s * 6.0 + b as f32 * 1.1).sin().abs())
                } else {
                    2.5
                };
                let bx = rec_r.right - 30.0 + b as f32 * 4.5;
                let cy_b = (pill_top + pill_bot) * 0.5;
                fill_rounded(dc, rect(bx, cy_b - bh * 0.5, bx + 2.4, cy_b + bh * 0.5), 1.2, if audio_on { rgba(248, 113, 113, 0.92) } else { rgba(113, 113, 122, 0.45) });
            }

            let badges = [
                format!("Target: {}", g.config.recorder.target.label()),
                format!("{} · {} FPS · {}", g.config.recorder.resolution.short_label(), g.config.recorder.fps.value(), g.config.recorder.format.short_label()),
                if g.config.recorder.exclude_notch { "Notch Excluded".into() } else { "Notch Visible".into() },
                if g.config.recorder.countdown_enabled { "3s Countdown".into() } else { "Instant Start".into() },
            ];
            let bw = (w - 42.0) / 4.0;
            for (bi, bl) in badges.iter().enumerate() {
                let bx = x + 12.0 + bi as f32 * (bw + 6.0);
                let br = rect(bx, y + 90.0, bx + bw, y + 116.0);
                fill_rounded(dc, br, 8.0, rgba(26, 26, 30, 1.0));
                draw_text_aligned(dc, &r.f_small, bl, br, rgba(212, 216, 228, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            }
            y += prev_h + 16.0;

            let out_devs = crate::widgets::audio_power::enumerate_audio_outputs();
            let in_devs = crate::widgets::audio_power::enumerate_audio_inputs();
            let out_dev_lbl = crate::widgets::audio_power::audio_device_label(
                g.config.recorder.audio_output_device_id.as_deref(),
                &out_devs,
            );
            let in_dev_lbl = crate::widgets::audio_power::audio_device_label(
                g.config.recorder.audio_input_device_id.as_deref(),
                &in_devs,
            );

            y = draw_card_header(dc, r, x, y, "Screen & Video Recorder Studio Defaults");
            draw_card_box(dc, rect(x, y, x + w, y + 672.0));
            draw_button_row(dc, r, g, x, y, w, "Default Capture Target", g.config.recorder.target.label(), SettingsAction::CycleRecTarget, true);
            draw_button_row(dc, r, g, x, y + 48.0, w, "Output Resolution (HALFTONE Scaled)", g.config.recorder.resolution.detail_label(), SettingsAction::CycleRecResolution, true);
            draw_button_row(dc, r, g, x, y + 96.0, w, "Frame Rate (FPS)", &format!("{} FPS", g.config.recorder.fps.value()), SettingsAction::CycleRecFps, true);
            draw_button_row(dc, r, g, x, y + 144.0, w, "Video Format", g.config.recorder.format.label(), SettingsAction::CycleRecFormat, true);
            draw_button_row(dc, r, g, x, y + 192.0, w, "Bitrate / Quality Preset", g.config.recorder.quality.label(), SettingsAction::CycleRecQuality, true);
            draw_button_row(dc, r, g, x, y + 240.0, w, "Max Recording Duration (MP4 Default: Unlimited)", g.config.recorder.max_duration_label(), SettingsAction::CycleRecMaxDuration, true);
            draw_toggle_row(dc, r, g, x, y + 288.0, w, "Show Mouse Cursor in Capture", g.config.recorder.show_cursor, SettingsAction::ToggleRecCursor, true);
            draw_toggle_row(dc, r, g, x, y + 336.0, w, "Record System Audio (WASAPI Loopback & Headphones)", g.config.recorder.record_system_audio, SettingsAction::ToggleRecSysAudio, true);
            draw_button_row(dc, r, g, x, y + 384.0, w, "Audio Output Device (Loopback + Phone Audio Stream)", &out_dev_lbl, SettingsAction::CycleRecAudioOutputDevice, true);
            draw_toggle_row(dc, r, g, x, y + 432.0, w, "Record Microphone Audio (Mixed with System Audio)", g.config.recorder.record_mic_audio, SettingsAction::ToggleRecMicAudio, true);
            draw_button_row(dc, r, g, x, y + 480.0, w, "Microphone Input Device", &in_dev_lbl, SettingsAction::CycleRecAudioInputDevice, true);
            draw_toggle_row(dc, r, g, x, y + 528.0, w, "Exclude Notch Window From Capture (WDA_EXCLUDEFROMCAPTURE)", g.config.recorder.exclude_notch, SettingsAction::ToggleRecExcludeNotch, true);
            draw_toggle_row(dc, r, g, x, y + 576.0, w, "3-Second Countdown (3 · 2 · 1) Before Recording", g.config.recorder.countdown_enabled, SettingsAction::ToggleRecCountdown, true);
            draw_toggle_row(dc, r, g, x, y + 624.0, w, "Automatically Drop Finished Recording to Shelf", g.config.recorder.auto_add_shelf, SettingsAction::ToggleRecAutoShelf, false);
            y += 686.0;
        }
        SettingsSection::PhoneDrop => {
            let (live_route, live_bat, live_chg) = PHONE_STATUS_SNAPSHOT
                .get()
                .and_then(|m| m.lock().ok().map(|g| *g))
                .unwrap_or_else(|| {
                    if g.config.phone_drop.paired_device.is_some() {
                        (PhoneConnectionRoute::Offline, None, None)
                    } else {
                        (PhoneConnectionRoute::Unpaired, None, None)
                    }
                });

            // 1. Live Pairing Status & Battery Card
            y = draw_card_header(dc, r, x, y, "Paired Android Companion (Wi-Fi + Tailscale Hybrid)");
            let multi_devs = !g.config.phone_drop.paired_devices.is_empty();
            let status_card_h = if g.config.phone_drop.paired_device.is_some() {
                if multi_devs { 196.0 } else { 156.0 }
            } else {
                88.0
            };
            draw_card_box(dc, rect(x, y, x + w, y + status_card_h));

            let status_col = match live_route {
                PhoneConnectionRoute::LocalWifi => rgba(52, 211, 153, 1.0),
                PhoneConnectionRoute::Tailscale => rgba(56, 189, 248, 1.0),
                PhoneConnectionRoute::Offline => rgba(251, 191, 36, 1.0),
                PhoneConnectionRoute::Unpaired => rgba(156, 163, 175, 1.0),
            };
            let chg_bolt = if live_chg == Some(true) { " ⚡" } else { "" };
            let bat_suffix = live_bat.map(|b| format!("  ·  {b}%{chg_bolt}")).unwrap_or_default();
            if let Ok(dot_br) = dc.CreateSolidColorBrush(&status_col, None) {
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(x + 22.0, y + 23.0), radiusX: 4.5, radiusY: 4.5 }, &dot_br);
            }
            draw_text_aligned(
                dc,
                &r.f_bold,
                &format!("{}{}", live_route.label(), bat_suffix),
                rect(x + 34.0, y + 10.0, x + w - 306.0, y + 36.0),
                status_col,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            if let Some(dev) = g.config.phone_drop.paired_device.clone() {
                let ring_r = rect(x + w - 300.0, y + 10.0, x + w - 220.0, y + 38.0);
                fill_rounded(dc, ring_r, 8.0, rgba(251, 191, 36, 0.22));
                draw_text_aligned(dc, &r.f_small, "Ring Phone", ring_r, rgba(254, 240, 138, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: ring_r.left, y: ring_r.top, w: 80.0, h: 28.0, action: SettingsAction::PhoneRingNow, slider: None });

                let probe_r = rect(x + w - 214.0, y + 10.0, x + w - 134.0, y + 38.0);
                fill_rounded(dc, probe_r, 8.0, rgba(56, 189, 248, 0.20));
                draw_text_aligned(dc, &r.f_small, "Test Ping", probe_r, rgba(186, 230, 253, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: probe_r.left, y: probe_r.top, w: 80.0, h: 28.0, action: SettingsAction::PhoneProbeNow, slider: None });

                let unp_r = rect(x + w - 128.0, y + 10.0, x + w - 14.0, y + 38.0);
                fill_rounded(dc, unp_r, 8.0, rgba(244, 63, 94, 0.20));
                draw_text_aligned(dc, &r.f_small, "Unpair & Rotate", unp_r, rgba(254, 202, 202, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: unp_r.left, y: unp_r.top, w: 114.0, h: 28.0, action: SettingsAction::PhoneUnpair, slider: None });

                draw_row_divider(dc, x, y + 48.0, w);
                draw_text_aligned(dc, &r.f_body, "Device Name", rect(x + 16.0, y + 52.0, x + 170.0, y + 84.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &r.f_bold, &dev.phone_name, rect(x + 175.0, y + 52.0, x + w - 16.0, y + 84.0), rgba(248, 250, 252, 1.0), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
                draw_row_divider(dc, x, y + 86.0, w);
                draw_text_aligned(dc, &r.f_body, "Local Wi-Fi IP / Port", rect(x + 16.0, y + 88.0, x + 190.0, y + 120.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let lan_disp = if dev.phone_lan_ip.is_empty() { "Waiting for Wi-Fi".into() } else { format!("{}:{}", dev.phone_lan_ip, dev.phone_port) };
                draw_text_aligned(dc, &r.f_small, &lan_disp, rect(x + 195.0, y + 88.0, x + w - 16.0, y + 120.0), rgba(226, 232, 240, 1.0), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
                draw_row_divider(dc, x, y + 122.0, w);
                draw_text_aligned(dc, &r.f_body, "Remote Tailscale IP", rect(x + 16.0, y + 122.0, x + 190.0, y + 154.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let ts_disp = if dev.phone_tailscale_ip.is_empty() { "Not detected yet".into() } else { format!("{}:{}", dev.phone_tailscale_ip, dev.phone_port) };
                draw_text_aligned(dc, &r.f_small, &ts_disp, rect(x + 195.0, y + 122.0, x + w - 16.0, y + 154.0), rgba(125, 211, 252, 1.0), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
                if multi_devs {
                    draw_row_divider(dc, x, y + 156.0, w);
                    draw_text_aligned(dc, &r.f_small, "Saved Devices", rect(x + 16.0, y + 158.0, x + 122.0, y + 192.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    let mut cx_chip = x + 126.0;
                    for (idx, pdev) in g.config.phone_drop.paired_devices.iter().enumerate() {
                        if cx_chip + 78.0 > x + w - 12.0 {
                            break;
                        }
                        let is_act = idx == g.config.phone_drop.active_device_idx;
                        let chip_w = (pdev.phone_name.chars().count() as f32 * 6.8 + 44.0).clamp(84.0, 168.0);
                        if cx_chip + chip_w > x + w - 12.0 {
                            break;
                        }
                        let cr = rect(cx_chip, y + 162.0, cx_chip + chip_w, y + 188.0);
                        fill_rounded(
                            dc,
                            cr,
                            8.0,
                            if is_act { rgba(56, 189, 248, 0.24) } else { rgba(255, 255, 255, 0.08) },
                        );
                        draw_text_aligned(
                            dc,
                            &r.f_small,
                            &pdev.phone_name,
                            rect(cr.left + 6.0, cr.top, cr.right - 22.0, cr.bottom),
                            if is_act { rgba(186, 230, 253, 1.0) } else { rgba(203, 213, 225, 0.92) },
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                        g.hit_boxes.push(HitBox {
                            x: cr.left,
                            y: cr.top,
                            w: chip_w - 20.0,
                            h: 26.0,
                            action: SettingsAction::PhoneSelectDevice(idx),
                            slider: None,
                        });
                        let xr = rect(cr.right - 20.0, cr.top, cr.right - 2.0, cr.bottom);
                        draw_text_aligned(dc, &r.f_small, "×", xr, rgba(248, 113, 113, 0.85), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        g.hit_boxes.push(HitBox {
                            x: xr.left,
                            y: cr.top,
                            w: 20.0,
                            h: 26.0,
                            action: SettingsAction::PhoneRemoveDevice(idx),
                            slider: None,
                        });
                        cx_chip += chip_w + 8.0;
                    }
                }
            } else {
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    "Scan the One-Time Pairing QR below using Nens Companion on Android. Afterward, Wi-Fi & 4G/5G Tailscale transfers require zero QR scans.",
                    rect(x + 16.0, y + 40.0, x + w - 16.0, y + 84.0),
                    rgba(165, 172, 190, 1.0),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    false,
                );
            }
            y += status_card_h + 16.0;

            // 2. One-Time Pairing QR Code Card
            y = draw_card_header(dc, r, x, y, "One-Time Pairing QR Code (PC LAN + Tailscale + 256-Bit Token)");
            let qr_card_h = 178.0;
            draw_card_box(dc, rect(x, y, x + w, y + qr_card_h));
            let (_pair_json, qr_mat_opt) = build_pairing_qr_payload(&g.config.phone_drop);
            let qr_box_sz = 148.0;
            let qr_x = x + 14.0;
            let qr_y = y + (qr_card_h - qr_box_sz) * 0.5;
            fill_rounded(dc, rect(qr_x, qr_y, qr_x + qr_box_sz, qr_y + qr_box_sz), 10.0, rgba(255, 255, 255, 1.0));
            if let Some(mat) = qr_mat_opt {
                let n = mat.len().max(1);
                let cell = (qr_box_sz / (n as f32 + 6.0)).max(1.5);
                let draw_w = cell * n as f32;
                let px0 = qr_x + (qr_box_sz - draw_w) * 0.5;
                let py0 = qr_y + (qr_box_sz - draw_w) * 0.5;
                if let Ok(dark_br) = dc.CreateSolidColorBrush(&rgba(0, 0, 0, 1.0), None) {
                    for (ri, row) in mat.iter().enumerate() {
                        for (ci, &bit) in row.iter().enumerate() {
                            if bit {
                                let mx = px0 + ci as f32 * cell;
                                let my = py0 + ri as f32 * cell;
                                dc.FillRectangle(&rect(mx, my, mx + cell + 0.25, my + cell + 0.25), &dark_br);
                            }
                        }
                    }
                }
            }
            let info_x = qr_x + qr_box_sz + 18.0;
            let pc_name = detect_pc_name();
            let lan_ip = detect_lan_ip().unwrap_or_else(|| "Not connected".into());
            let ts_ip = detect_tailscale_ip().unwrap_or_else(|| "Not running".into());
            let cf_url = crate::widgets::phone_drop::current_cloudflare_tunnel_url();
            let cf_disp = if !g.config.phone_drop.cloudflare_tunnel_enabled {
                "Disabled".to_string()
            } else if cf_url.is_empty() {
                "Connecting...".to_string()
            } else {
                cf_url
            };
            draw_text_aligned(dc, &r.f_bold, &format!("{pc_name}  ·  Port {}", g.config.phone_drop.listen_port), rect(info_x, qr_y + 2.0, x + w - 14.0, qr_y + 22.0), rgba(248, 250, 252, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_small, &format!("Local Wi-Fi IP:  {lan_ip}"), rect(info_x, qr_y + 24.0, x + w - 14.0, qr_y + 42.0), rgba(209, 213, 219, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_small, &format!("Tailscale IP:    {ts_ip}"), rect(info_x, qr_y + 44.0, x + w - 14.0, qr_y + 62.0), rgba(125, 211, 252, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_small, &format!("Cloudflare 443:  {cf_disp}"), rect(info_x, qr_y + 64.0, x + w - 14.0, qr_y + 82.0), rgba(167, 243, 208, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_small, &format!("Auth Token:      {}", redact_secret(&g.config.phone_drop.pair_token)), rect(info_x, qr_y + 84.0, x + w - 14.0, qr_y + 102.0), rgba(156, 163, 175, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);

            let copy_r = rect(info_x, qr_y + 114.0, info_x + 126.0, qr_y + 146.0);
            fill_rounded(dc, copy_r, 8.0, rgba(255, 255, 255, 0.11));
            draw_text_aligned(dc, &r.f_small, "Copy Pairing JSON", copy_r, rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: copy_r.left, y: copy_r.top, w: 126.0, h: 32.0, action: SettingsAction::PhoneCopyPairJson, slider: None });

            let regen_r = rect(info_x + 136.0, qr_y + 114.0, info_x + 258.0, qr_y + 146.0);
            fill_rounded(dc, regen_r, 8.0, rgba(255, 255, 255, 0.08));
            draw_text_aligned(dc, &r.f_small, "Rotate Token", regen_r, rgba(252, 165, 165, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: regen_r.left, y: regen_r.top, w: 122.0, h: 32.0, action: SettingsAction::PhoneRegenerateToken, slider: None });
            y += qr_card_h + 16.0;

            // 3. Receive Folder & Windows Firewall
            y = draw_card_header(dc, r, x, y, "Received Files Destination, Tunnel, Encryption & Firewall");
            draw_card_box(dc, rect(x, y, x + w, y + 248.0));
            let recv_disp = g.config.phone_drop.effective_receive_dir().to_string_lossy().into_owned();
            draw_text_aligned(dc, &r.f_small, &recv_disp, rect(x + 16.0, y + 10.0, x + w - 16.0, y + 36.0), rgba(186, 230, 253, 0.95), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let chg_r = rect(x + 16.0, y + 40.0, x + 132.0, y + 68.0);
            fill_rounded(dc, chg_r, 8.0, rgba(255, 255, 255, 0.10));
            draw_text_aligned(dc, &r.f_small, "Change Folder", chg_r, rgba(255, 255, 255, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: chg_r.left, y: chg_r.top, w: 116.0, h: 28.0, action: SettingsAction::PhonePickReceiveDir, slider: None });

            let opn_r = rect(x + 140.0, y + 40.0, x + 250.0, y + 68.0);
            fill_rounded(dc, opn_r, 8.0, rgba(255, 255, 255, 0.08));
            draw_text_aligned(dc, &r.f_small, "Open Folder", opn_r, rgba(255, 255, 255, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: opn_r.left, y: opn_r.top, w: 110.0, h: 28.0, action: SettingsAction::PhoneOpenReceiveDir, slider: None });

            let rst_r = rect(x + 258.0, y + 40.0, x + 362.0, y + 68.0);
            fill_rounded(dc, rst_r, 8.0, rgba(255, 255, 255, 0.06));
            draw_text_aligned(dc, &r.f_small, "Default Path", rst_r, rgba(209, 213, 219, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: rst_r.left, y: rst_r.top, w: 104.0, h: 28.0, action: SettingsAction::PhoneResetReceiveDir, slider: None });

            draw_row_divider(dc, x, y + 82.0, w);
            draw_button_row(
                dc,
                r,
                g,
                x,
                y + 90.0,
                w,
                &format!("Allow Nens in Windows Firewall (Port {})", g.config.phone_drop.listen_port),
                "Allow Port",
                SettingsAction::PhoneAddFirewallRule,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y + 142.0,
                w,
                "Cloudflare Tunnel (HTTPS Port 443 Mobile Data Failover)",
                g.config.phone_drop.cloudflare_tunnel_enabled,
                SettingsAction::TogglePhoneCloudflareTunnel,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y + 194.0,
                w,
                "Strict LAN Encryption (Require AES-256-GCM)",
                g.config.phone_drop.strict_lan_encryption,
                SettingsAction::TogglePhoneStrictLanEncryption,
                false,
            );
            y += 264.0;

            // 3b. Optional Named Cloudflare Tunnel (Fixed Domain + Windows DPAPI Token)
            y = draw_card_header(dc, r, x, y, "Named Cloudflare Tunnel (Optional — Fixed Domain)");
            draw_card_box(dc, rect(x, y, x + w, y + 148.0));

            // Row 1: Fixed URL
            draw_text_aligned(
                dc,
                &r.f_small,
                "Fixed URL:",
                rect(x + 14.0, y + 12.0, x + 108.0, y + 44.0),
                rgba(185, 192, 210, 1.0),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let cf_url_focused = g.focused == EditField::CloudflareTunnelUrl;
            let cf_url_r = rect(x + 112.0, y + 12.0, x + w - 92.0, y + 44.0);
            fill_rounded(dc, cf_url_r, 8.0, rgba(26, 26, 29, 1.0));
            if cf_url_focused {
                stroke_rounded(dc, cf_url_r, 8.0, rgba(10, 132, 255, 0.9), 1.1);
            }
            let cf_url_disp = if cf_url_focused {
                format!("{}|", g.cf_tunnel_url_buf)
            } else if g.cf_tunnel_url_buf.is_empty() {
                "https://notch.example.com (blank = Quick Tunnel)".to_string()
            } else {
                g.cf_tunnel_url_buf.clone()
            };
            draw_text_aligned(
                dc,
                &r.f_mono,
                &cf_url_disp,
                rect(cf_url_r.left + 8.0, cf_url_r.top, cf_url_r.right - 8.0, cf_url_r.bottom),
                if cf_url_focused || !g.cf_tunnel_url_buf.is_empty() {
                    rgba(255, 255, 255, 0.95)
                } else {
                    rgba(148, 163, 184, 0.72)
                },
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            g.hit_boxes.push(HitBox {
                x: cf_url_r.left,
                y: cf_url_r.top,
                w: cf_url_r.right - cf_url_r.left,
                h: 32.0,
                action: SettingsAction::FocusField(EditField::CloudflareTunnelUrl),
                slider: None,
            });
            let cf_clr_r = rect(x + w - 84.0, y + 12.0, x + w - 14.0, y + 44.0);
            fill_rounded(dc, cf_clr_r, 8.0, rgba(255, 255, 255, 0.08));
            draw_text_aligned(dc, &r.f_small, "Clear", cf_clr_r, rgba(252, 165, 165, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox {
                x: cf_clr_r.left,
                y: cf_clr_r.top,
                w: 70.0,
                h: 32.0,
                action: SettingsAction::ClearCfNamedTunnel,
                slider: None,
            });

            // Row 2: DPAPI-encrypted Tunnel Token
            draw_row_divider(dc, x, y + 50.0, w);
            draw_text_aligned(
                dc,
                &r.f_small,
                "Tunnel Token:",
                rect(x + 14.0, y + 58.0, x + 108.0, y + 90.0),
                rgba(185, 192, 210, 1.0),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let cf_tok_focused = g.focused == EditField::CloudflareTunnelToken;
            let cf_tok_r = rect(x + 112.0, y + 58.0, x + w - 210.0, y + 90.0);
            fill_rounded(dc, cf_tok_r, 8.0, rgba(26, 26, 29, 1.0));
            if cf_tok_focused {
                stroke_rounded(dc, cf_tok_r, 8.0, rgba(10, 132, 255, 0.9), 1.1);
            }
            let cf_tok_disp = if !g.cf_tunnel_token_buf.is_empty() {
                if g.show_cf_token {
                    if cf_tok_focused {
                        format!("{}|", g.cf_tunnel_token_buf)
                    } else {
                        g.cf_tunnel_token_buf.clone()
                    }
                } else {
                    let stars = "•".repeat(g.cf_tunnel_token_buf.chars().count().min(28));
                    if cf_tok_focused { format!("{stars}|") } else { stars }
                }
            } else if cf_tok_focused {
                "|".to_string()
            } else if g.cf_token_saved {
                "•••••••••••••••• (DPAPI Encrypted)".to_string()
            } else {
                "Paste cloudflared token (DPAPI encrypted)...".to_string()
            };
            draw_text_aligned(
                dc,
                &r.f_mono,
                &cf_tok_disp,
                rect(cf_tok_r.left + 8.0, cf_tok_r.top, cf_tok_r.right - 8.0, cf_tok_r.bottom),
                if cf_tok_focused || !g.cf_tunnel_token_buf.is_empty() || g.cf_token_saved {
                    rgba(255, 255, 255, 0.95)
                } else {
                    rgba(148, 163, 184, 0.72)
                },
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            g.hit_boxes.push(HitBox {
                x: cf_tok_r.left,
                y: cf_tok_r.top,
                w: cf_tok_r.right - cf_tok_r.left,
                h: 32.0,
                action: SettingsAction::FocusField(EditField::CloudflareTunnelToken),
                slider: None,
            });

            let cf_paste_r = rect(x + w - 202.0, y + 58.0, x + w - 146.0, y + 90.0);
            fill_rounded(dc, cf_paste_r, 8.0, rgba(255, 255, 255, 0.09));
            draw_text_aligned(dc, &r.f_small, "Paste", cf_paste_r, rgba(255, 255, 255, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: cf_paste_r.left, y: cf_paste_r.top, w: 56.0, h: 32.0, action: SettingsAction::PasteCfTunnelToken, slider: None });

            let cf_eye_r = rect(x + w - 140.0, y + 58.0, x + w - 84.0, y + 90.0);
            fill_rounded(dc, cf_eye_r, 8.0, rgba(255, 255, 255, 0.08));
            draw_text_aligned(dc, &r.f_small, if g.show_cf_token { "Hide" } else { "Show" }, cf_eye_r, rgba(203, 213, 225, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: cf_eye_r.left, y: cf_eye_r.top, w: 56.0, h: 32.0, action: SettingsAction::ToggleShowCfToken, slider: None });

            let cf_save_r = rect(x + w - 78.0, y + 58.0, x + w - 14.0, y + 90.0);
            fill_rounded(dc, cf_save_r, 8.0, rgba(10, 132, 255, 0.85));
            draw_text_aligned(dc, &r.f_small, "Save", cf_save_r, rgba(255, 255, 255, 0.98), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: cf_save_r.left, y: cf_save_r.top, w: 64.0, h: 32.0, action: SettingsAction::SaveCfNamedTunnel, slider: None });

            // Row 3: Mode Status Caption
            let has_tok_now = g.cf_token_saved || !g.cf_tunnel_token_buf.trim().is_empty();
            let norm_preview_url = config::normalize_named_tunnel_url(&g.cf_tunnel_url_buf).unwrap_or_default();
            let (mode_msg, mode_col) = if !norm_preview_url.is_empty() && has_tok_now {
                (
                    format!("Mode: Named Tunnel -> {} (token stored via Windows DPAPI, never logged)", norm_preview_url),
                    rgba(110, 231, 183, 0.94),
                )
            } else if !g.cf_tunnel_url_buf.trim().is_empty() || has_tok_now {
                (
                    "Incomplete: provide BOTH a valid https:// URL and DPAPI token to activate Named Tunnel".to_string(),
                    rgba(253, 224, 71, 0.92),
                )
            } else {
                (
                    "Mode: Automatic Quick Tunnel (uses ephemeral trycloudflare.com URL when enabled)".to_string(),
                    rgba(148, 163, 184, 0.86),
                )
            };
            draw_text_aligned(
                dc,
                &r.f_small,
                &mode_msg,
                rect(x + 14.0, y + 100.0, x + w - 14.0, y + 140.0),
                mode_col,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
            );
            y += 164.0;

            // 4. Apple-Style Continuity Automation Card
            y = draw_card_header(dc, r, x, y, "Continuity Clipboard, Battery Alerts & Phone Notifications");
            draw_card_box(dc, rect(x, y, x + w, y + 144.0));
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y,
                w,
                "Auto-Sync PC Clipboard Copies to Phone (Text & Images)",
                g.config.phone_drop.auto_sync_clipboard_to_phone,
                SettingsAction::TogglePhoneAutoSyncClipboard,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y + 48.0,
                w,
                "Phone Battery & Charging Alerts in Notch (100% / <= 15%)",
                g.config.phone_drop.phone_battery_alerts,
                SettingsAction::TogglePhoneBatteryAlerts,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y + 96.0,
                w,
                "Show Incoming Phone Notifications & Calls in Notch",
                g.config.phone_drop.phone_notifications_in_notch,
                SettingsAction::TogglePhoneNotificationsInNotch,
                false,
            );
            y += 158.0;

            // 5. Virtual Camera Bridge (OBS / Zoom / Discord / Meet)
            let vcam = crate::widgets::virtual_cam::current_virtual_cam_status();
            y = draw_card_header(dc, r, x, y, "Virtual Camera Bridge (OBS / Zoom / Discord)");
            draw_card_box(dc, rect(x, y, x + w, y + 178.0));
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y,
                w,
                "Enable Local Virtual Camera MJPEG Bridge",
                g.config.phone_drop.virtual_cam_enabled,
                SettingsAction::ToggleVirtualCam,
                true,
            );
            let bridge_badge = vcam
                .detected_vcam_bridge
                .as_deref()
                .unwrap_or(if vcam.has_mf_vcam_api {
                    "Win11 MF VirtualCam API Ready"
                } else {
                    "OBS Virtual Camera Compatible"
                });
            let vcam_info = if vcam.running {
                format!(
                    "{} · {} clients · {} frames · {}",
                    vcam.mjpeg_url, vcam.clients, vcam.frames_pushed, bridge_badge
                )
            } else {
                format!("Bridge inactive ({bridge_badge})")
            };
            draw_text_aligned(
                dc,
                &r.f_small,
                &vcam_info,
                rect(x + 16.0, y + 54.0, x + w - 16.0, y + 76.0),
                if vcam.running { rgba(52, 211, 153, 0.92) } else { rgba(160, 160, 168, 0.78) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &r.f_small,
                "Add as Browser / Media Source in OBS -> Start Virtual Camera for Zoom/Discord.",
                rect(x + 16.0, y + 76.0, x + w - 16.0, y + 98.0),
                rgba(168, 174, 186, 0.75),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_row_divider(dc, x, y + 108.0, w);
            draw_button_row(
                dc,
                r,
                g,
                x,
                y + 114.0,
                w * 0.52,
                "OBS / Stream URL",
                "Copy Stream URL",
                SettingsAction::CopyVirtualCamUrl,
                false,
            );
            let prev_btn = rect(x + w - 168.0, y + 124.0, x + w - 16.0, y + 158.0);
            fill_rounded(dc, prev_btn, 10.0, rgba(56, 189, 248, 0.22));
            draw_text_aligned(
                dc,
                &r.f_bold,
                "Open Live Preview",
                prev_btn,
                rgba(56, 189, 248, 0.98),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            g.hit_boxes.push(HitBox {
                x: prev_btn.left,
                y: prev_btn.top,
                w: prev_btn.right - prev_btn.left,
                h: prev_btn.bottom - prev_btn.top,
                action: SettingsAction::OpenVirtualCamPreview,
                slider: None,
            });
            y += 192.0;
        }
        SettingsSection::HudPopups => {
            y = draw_card_header(dc, r, x, y, "Live Mini-HUD Previews · Click Any Capsule to Trigger");
            let anim_t = crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32 / 1000.0;
            let card_h = 148.0_f32;
            draw_card_box(dc, rect(x, y, x + w, y + card_h));
            let cell_w = (w - 36.0) * 0.5;
            let cell_h = 56.0_f32;

            // 1. Volume Mini-HUD (Top-Left)
            let vol_r = rect(x + 12.0, y + 12.0, x + 12.0 + cell_w, y + 12.0 + cell_h);
            let vol_a = if g.config.hud.volume { 1.0 } else { 0.42 };
            fill_rounded(dc, vol_r, 14.0, rgba(0, 0, 0, 1.0));
            let vol_lvl = 0.50 + 0.38 * (anim_t * 1.8).sin();
            draw_text_aligned(dc, &r.f_small, "VOL", rect(vol_r.left + 12.0, vol_r.top, vol_r.left + 50.0, vol_r.bottom), rgba(147, 197, 253, 0.95 * vol_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            let vbl = vol_r.left + 56.0;
            let vbr = vol_r.right - 56.0;
            fill_rounded(dc, rect(vbl, vol_r.top + 25.0, vbr, vol_r.top + 31.0), 3.0, rgba(255, 255, 255, 0.16 * vol_a));
            fill_rounded(dc, rect(vbl, vol_r.top + 25.0, vbl + (vbr - vbl) * vol_lvl, vol_r.top + 31.0), 3.0, rgba(96, 165, 250, 0.96 * vol_a));
            draw_text_aligned(dc, &r.f_bold, &format!("{}%", (vol_lvl * 100.0).round() as i32), rect(vbr + 4.0, vol_r.top, vol_r.right - 12.0, vol_r.bottom), rgba(255, 255, 255, 0.95 * vol_a), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
            g.hit_boxes.push(HitBox { x: vol_r.left, y: vol_r.top, w: cell_w, h: cell_h, action: SettingsAction::TriggerTestLab(1), slider: None });

            // 2. Brightness Mini-HUD (Top-Right)
            let bri_r = rect(vol_r.right + 12.0, y + 12.0, x + w - 12.0, y + 12.0 + cell_h);
            let bri_a = if g.config.hud.brightness { 1.0 } else { 0.42 };
            fill_rounded(dc, bri_r, 14.0, rgba(0, 0, 0, 1.0));
            let bri_lvl = 0.55 + 0.35 * (anim_t * 1.4 + 1.1).sin();
            draw_text_aligned(dc, &r.f_small, "BRT", rect(bri_r.left + 12.0, bri_r.top, bri_r.left + 50.0, bri_r.bottom), rgba(253, 224, 71, 0.95 * bri_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            let bbl = bri_r.left + 56.0;
            let bbr = bri_r.right - 56.0;
            fill_rounded(dc, rect(bbl, bri_r.top + 25.0, bbr, bri_r.top + 31.0), 3.0, rgba(255, 255, 255, 0.16 * bri_a));
            fill_rounded(dc, rect(bbl, bri_r.top + 25.0, bbl + (bbr - bbl) * bri_lvl, bri_r.top + 31.0), 3.0, rgba(250, 204, 21, 0.95 * bri_a));
            draw_text_aligned(dc, &r.f_bold, &format!("{}%", (bri_lvl * 100.0).round() as i32), rect(bbr + 4.0, bri_r.top, bri_r.right - 12.0, bri_r.bottom), rgba(255, 255, 255, 0.95 * bri_a), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
            g.hit_boxes.push(HitBox { x: bri_r.left, y: bri_r.top, w: cell_w, h: cell_h, action: SettingsAction::TriggerTestLab(3), slider: None });

            // 3. Battery Mini-HUD (Bottom-Left)
            let bat_r = rect(x + 12.0, vol_r.bottom + 10.0, x + 12.0 + cell_w, vol_r.bottom + 10.0 + cell_h);
            let bat_a = if g.config.hud.battery { 1.0 } else { 0.42 };
            fill_rounded(dc, bat_r, 14.0, rgba(0, 0, 0, 1.0));
            let bat_lvl = 0.72 + 0.22 * (anim_t * 1.2).sin().abs();
            draw_text_aligned(dc, &r.f_small, "BAT", rect(bat_r.left + 12.0, bat_r.top, bat_r.left + 50.0, bat_r.bottom), rgba(110, 231, 183, 0.95 * bat_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            let bt_box = rect(bat_r.left + 56.0, bat_r.top + 20.0, bat_r.left + 90.0, bat_r.top + 36.0);
            stroke_rounded(dc, bt_box, 4.0, rgba(110, 231, 183, 0.75 * bat_a), 1.3);
            fill_rounded(dc, rect(bt_box.left + 2.5, bt_box.top + 2.5, bt_box.left + 2.5 + (bt_box.right - bt_box.left - 5.0) * bat_lvl, bt_box.bottom - 2.5), 2.5, rgba(52, 211, 153, 0.95 * bat_a));
            draw_text_aligned(dc, &r.f_small, "Charging ⚡", rect(bt_box.right + 10.0, bat_r.top, bat_r.right - 52.0, bat_r.bottom), rgba(167, 243, 208, 0.92 * bat_a), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_bold, &format!("{}%", (bat_lvl * 100.0).round() as i32), rect(bat_r.right - 52.0, bat_r.top, bat_r.right - 12.0, bat_r.bottom), rgba(255, 255, 255, 0.95 * bat_a), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
            g.hit_boxes.push(HitBox { x: bat_r.left, y: bat_r.top, w: cell_w, h: cell_h, action: SettingsAction::TriggerTestLab(9), slider: None });

            // 4. Language Flip Mini-HUD (Bottom-Right)
            let lng_r = rect(vol_r.right + 12.0, vol_r.bottom + 10.0, x + w - 12.0, vol_r.bottom + 10.0 + cell_h);
            let lng_a = if g.config.hud.keyboard_layout { 1.0 } else { 0.42 };
            fill_rounded(dc, lng_r, 14.0, rgba(0, 0, 0, 1.0));
            let flip_cyc = (anim_t * 0.9) % 2.0;
            let show_ar = flip_cyc >= 1.0;
            let pill_t = (0.5 - 0.5 * ((flip_cyc % 1.0) * std::f32::consts::PI).cos()).clamp(0.0, 1.0);
            draw_text_aligned(dc, &r.f_small, "LANG", rect(lng_r.left + 12.0, lng_r.top, lng_r.left + 56.0, lng_r.bottom), rgba(196, 181, 253, 0.95 * lng_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            let en_badge = rect(lng_r.left + 64.0, lng_r.top + 14.0, lng_r.left + 114.0, lng_r.bottom - 14.0);
            let ar_badge = rect(lng_r.right - 74.0, lng_r.top + 14.0, lng_r.right - 14.0, lng_r.bottom - 14.0);
            fill_rounded(dc, en_badge, 8.0, if !show_ar { rgba(99, 102, 241, (0.5 + 0.4 * pill_t) * lng_a) } else { rgba(26, 26, 30, lng_a) });
            fill_rounded(dc, ar_badge, 8.0, if show_ar { rgba(16, 185, 129, (0.5 + 0.4 * pill_t) * lng_a) } else { rgba(26, 26, 30, lng_a) });
            draw_text_aligned(dc, &r.f_bold, "EN", en_badge, rgba(255, 255, 255, 0.96 * lng_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            draw_text_bi(dc, &r.f_bold, "العربية", ar_badge, rgba(255, 255, 255, 0.96 * lng_a), DWRITE_TEXT_ALIGNMENT_CENTER, true, true);
            draw_text_aligned(dc, &r.f_small, "⇄", rect(en_badge.right, lng_r.top, ar_badge.left, lng_r.bottom), rgba(148, 163, 184, 0.85 * lng_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: lng_r.left, y: lng_r.top, w: cell_w, h: cell_h, action: SettingsAction::TriggerTestLab(4), slider: None });

            y += card_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Daily Glance Welcome Pill");
            draw_card_box(dc, rect(x, y, x + w, y + 144.0));
            draw_toggle_row(dc, r, g, x, y, w, "Show Daily Glance Pill on Startup / First Unlock of Day", g.config.daily_glance_enabled, SettingsAction::ToggleDailyGlance, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Smart Greeting + Live Weather on Startup & Sleep Wake (3.5s)", g.config.smart_greeting_on_wake, SettingsAction::ToggleSmartGreetingOnWake, true);
            draw_button_row(dc, r, g, x, y + 96.0, w, "Test Daily Glance Pill (Greeting + Weather + Phone)", "Preview", SettingsAction::PreviewDailyGlance, false);
            y += 160.0;
            y = draw_card_header(dc, r, x, y, "Smart HUD Popups, Live Activities & Process Monitor");
            draw_card_box(dc, rect(x, y, x + w, y + 864.0));
            draw_toggle_row(dc, r, g, x, y, w, "Master Volume Changes (WASAPI Real-Time)", g.config.hud.volume, SettingsAction::ToggleHudVolume, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Battery & AC Charger State", g.config.hud.battery, SettingsAction::ToggleHudBattery, true);
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Built-in Display Brightness Changes", g.config.hud.brightness, SettingsAction::ToggleHudBrightness, true);
            draw_toggle_row(dc, r, g, x, y + 144.0, w, "Keyboard Language / Input Layout (AR / EN)", g.config.hud.keyboard_layout, SettingsAction::ToggleHudKeyboard, true);
            draw_toggle_row(dc, r, g, x, y + 192.0, w, "Caps Lock State Indicator", g.config.hud.caps_lock, SettingsAction::ToggleHudCaps, true);
            draw_toggle_row(dc, r, g, x, y + 240.0, w, "Smart Device Connection Pills (USB / Bluetooth / Charger)", g.config.hud.device_connections, SettingsAction::ToggleHudDeviceConnections, true);
            draw_toggle_row(dc, r, g, x, y + 288.0, w, "Privacy Indicator Dots (Green Camera / Orange Mic)", g.config.privacy_indicators_enabled, SettingsAction::TogglePrivacyIndicators, true);
            draw_toggle_row(dc, r, g, x, y + 336.0, w, "Meeting Auto-DND (Suppress Popups During Zoom/Teams/Meet)", g.config.meeting_auto_dnd_enabled, SettingsAction::ToggleMeetingAutoDnd, true);
            draw_toggle_row(dc, r, g, x, y + 384.0, w, "Process-Only CPU & RAM Monitor (Nens)", g.config.show_system_monitor, SettingsAction::ToggleSystemMonitor, true);
            draw_toggle_row(dc, r, g, x, y + 432.0, w, "Show Live Network Speed (↓ / ↑) Beside Process Stats", g.config.show_network_in_monitor, SettingsAction::ToggleNetworkInMonitor, true);
            draw_toggle_row(dc, r, g, x, y + 480.0, w, "App-Only Telemetry Pill (Nens RAM · CPU · GPU)", g.config.show_telemetry_pill, SettingsAction::ToggleTelemetryPill, true);
            draw_toggle_row(dc, r, g, x, y + 528.0, w, "Show RAM/CPU/GPU in Top Header", g.config.show_header_system_stats, SettingsAction::ToggleHeaderSystemStats, true);
            draw_toggle_row(dc, r, g, x, y + 576.0, w, "Sync Deep Focus DND State to Paired Android Phone", g.config.focus_deep_sync_dnd, SettingsAction::ToggleFocusDeepSyncDnd, true);
            draw_toggle_row(dc, r, g, x, y + 624.0, w, "Live Windows Toast Notifications in Notch", g.config.notifications_in_notch_enabled, SettingsAction::ToggleNotchNotifications, true);
            draw_toggle_row(dc, r, g, x, y + 672.0, w, "Live Phone Notifications & Calls in Notch", g.config.phone_drop.phone_notifications_in_notch, SettingsAction::TogglePhoneNotificationsInNotch, true);
            draw_button_row(dc, r, g, x, y + 720.0, w, "Muted Notification Apps List", &format!("Clear Muted ({})", g.config.muted_notification_apps.len()), SettingsAction::ClearMutedApps, true);
            draw_toggle_row(dc, r, g, x, y + 768.0, w, "Live agy & Cargo Build Process Activity Monitor", g.config.process_monitor_enabled, SettingsAction::ToggleProcessMonitor, true);
            draw_toggle_row(dc, r, g, x, y + 816.0, w, "Play Soft Chime When agy / Build Finishes", g.config.process_monitor_chime, SettingsAction::ToggleProcessMonitorChime, false);
            y += 878.0;
        }
        SettingsSection::Diagnostics => {
            y = draw_card_header(dc, r, x, y, "Settings Backup & Restore (.json)");
            draw_card_box(dc, rect(x, y, x + w, y + 96.0));
            draw_button_row(dc, r, g, x, y, w, "Save All Settings, Hotkeys, Personas & Pair Info", "Export Backup (.json)", SettingsAction::ExportBackupJson, true);
            draw_button_row(dc, r, g, x, y + 48.0, w, "Restore Settings From Backup File", "Import Backup (.json)", SettingsAction::ImportBackupJson, false);
            y += 110.0;

            y = draw_card_header(dc, r, x, y, "Diagnostic Log, Archive & Issue Reporting");
            draw_card_box(dc, rect(x, y, x + w, y + 240.0));
            draw_info_row(dc, r, x, y, w, "Log File", &logger::log_file_path().display().to_string(), true);
            draw_button_row(dc, r, g, x, y + 48.0, w, "Export Secret-Redacted .txt Log (Network, Crypto, FFmpeg, Recorder, AI) & Open Folder", "Export Full Diagnostic Log", SettingsAction::ExportFullDiagnosticLogTxt, true);
            draw_button_row(dc, r, g, x, y + 96.0, w, "View Full Log File or Refresh Tail", "Open Log File", SettingsAction::OpenDiagnosticLog, true);
            draw_button_row(dc, r, g, x, y + 144.0, w, "Bundle Redacted Log, Config & GPU/Monitor Info", "Export Diagnostics ZIP", SettingsAction::ExportDiagnosticsZip, true);
            draw_button_row(dc, r, g, x, y + 192.0, w, "Export ZIP + Open Pre-Filled GitHub Issue Form", "Report Issue on GitHub", SettingsAction::ReportGithubIssue, false);
            y += 254.0;

            let ref_r = rect(x + w - 88.0, y - 4.0, x + w, y + 18.0);
            draw_text_aligned(dc, &r.f_small, "Recent Events:", rect(x, y - 4.0, x + 200.0, y + 18.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            fill_rounded(dc, ref_r, 6.0, rgba(255, 255, 255, 0.08));
            draw_text_aligned(dc, &r.f_small, "Refresh", ref_r, rgba(228, 228, 231, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: ref_r.left, y: ref_r.top, w: 88.0, h: 22.0, action: SettingsAction::RefreshDiagnostics, slider: None });
            y += 24.0;

            let log_box = rect(x, y, x + w, y + 230.0);
            draw_card_box(dc, log_box);
            let mut ly = y + 10.0;
            for line in &g.log_tail_lines {
                draw_text_aligned(dc, &r.f_mono, line, rect(x + 12.0, ly, x + w - 12.0, ly + 20.0), rgba(180, 210, 235, 0.9), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                ly += 21.0;
            }
            y += 240.0;
        }
        SettingsSection::TestLab => {
            y = draw_card_header(dc, r, x, y, "1. HUDs, Motion & Notification Previews");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Volume Odometer HUD", 1),
                    ("Mute Shake HUD", 2),
                    ("Brightness Sweep HUD", 3),
                    ("AR <-> EN Keyboard Flip", 4),
                    ("Caps Lock HUD", 5),
                    ("Upward Motion-Blur Pill", 6),
                    ("Phone Charging HUD", 9),
                    ("Track Change Toast", 10),
                ],
            );

            y = draw_card_header(dc, r, x, y, "2. Transitions, Drag Shelf, Floating Basket & Transform Studio");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Toggle Drag-Drop Overlay", 11),
                    ("Open Floating File Basket", 12),
                    ("Launch Transform Studio", 13),
                    ("Snap Island to Top Center", 14),
                ],
            );

            y = draw_card_header(dc, r, x, y, "3. Mascot Eyes, Offline OCR & Rich URL Previews");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Trigger Mascot Peek", 15),
                    ("Run Sample Offline OCR", 16),
                    ("Fetch Rich URL Preview", 17),
                    ("Incoming Clipboard Toast", 7),
                ],
            );

            y = draw_card_header(dc, r, x, y, "4. Companion Phone Continuity & Live Screen Diagnostics");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Ping Connected Phone", 18),
                    ("Incoming Photo Banner", 8),
                    ("Check DXGI Screen Health", 19),
                ],
            );

            y = draw_card_header(dc, r, x, y, "5. Wave 2 Features & Quick Triggers");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Lightshot Snip & Annotate", 20),
                    ("Instant Translator (AR <-> EN)", 21),
                    ("Shelf Auto-Clean Prune Check", 22),
                    ("Toggle Deep Focus + Pomodoro", 23),
                    ("Preview Video Controls (-10s/+10s)", 24),
                    ("Telemetry Odometer Sweep", 25),
                ],
            );

            y = draw_card_header(dc, r, x, y, "6. Wave 3 Visual Craftsmanship & Live Previews");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Gooey Liquid Merge Pill", 26),
                    ("Beat-Reactive Album Glow", 27),
                    ("Animated Tab Micro-Icons", 28),
                    ("Smart Greeting + Weather Pill", 30),
                    ("Per-Digit Odometer (49% → 50%)", 31),
                    ("Context Eyes: Idle Sleep", 32),
                    ("GitHub Update Available Pill", 33),
                    ("3-Step Onboarding Wizard", 34),
                    ("Per-App Volume Mixer Drawer", 35),
                    ("Multi-Sound 3-Layer Mixer", 36),
                ],
            );
        }
    }
    y
}

