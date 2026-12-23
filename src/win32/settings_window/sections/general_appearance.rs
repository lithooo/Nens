use super::*;

pub(super) unsafe fn draw_general(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
    cy_base: f32,
) -> f32 {
    let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;

    // 1. Language & Startup
    y = draw_card_header(dc, r, x, y, w, "Language & Startup");
    let lang_sub = "Switch the Notch and Settings Studio between English and Arabic (RTL).";
    let lang_sub_h = measure_wrapped_text_h(&r.dwrite, &r.f_small, lang_sub, (w - 224.0).max(140.0));
    let lang_h = (12.0 + 20.0 + 3.0 + lang_sub_h + 12.0).max(62.0);
    let lang_r = rect(x, y, x + w, y + lang_h);
    draw_card_box(dc, lang_r);
    g.record_anchor("gen_language", y - cy_base, lang_h);
    draw_card_highlight_if_active(dc, g, "gen_language", lang_r, 14.0);

    draw_text_aligned(
        dc,
        &r.f_body,
        "Interface Language",
        rect(x + 16.0, y + 11.0, x + w - 210.0, y + 32.0),
        rgba(244, 244, 248, 0.98),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    draw_text_aligned(
        dc,
        &r.f_small,
        lang_sub,
        rect(x + 16.0, y + 33.0, x + w - 210.0, y + lang_h - 8.0),
        rgba(148, 154, 174, 0.92),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        false,
    );
    let seg_w = 176.0_f32;
    let seg_x = x + w - seg_w - 16.0;
    let seg_y = y + (lang_h - 32.0) * 0.5;
    let seg_track = rect(seg_x, seg_y, seg_x + seg_w, seg_y + 32.0);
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
    y += lang_h + CARD_GAP;

    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Toggle {
                id: "gen_startup",
                title: "Launch Nens at Windows Login",
                subtitle: "Automatically start Nens in the background when you sign in to Windows.",
                on: g.config.launch_at_startup,
                action: SettingsAction::ToggleStartup,
            },
            CardRow::Toggle {
                id: "gen_daily_glance",
                title: "Daily Glance Welcome Pill",
                subtitle: "Show a brief greeting pill with date and next prayer on your first unlock each day.",
                on: g.config.daily_glance_enabled,
                action: SettingsAction::ToggleDailyGlance,
            },
            CardRow::Toggle {
                id: "gen_smart_greeting",
                title: "Wake & Startup Weather Greeting",
                subtitle: "Show a quick weather and greeting banner after waking from sleep.",
                on: g.config.smart_greeting_on_wake,
                action: SettingsAction::ToggleSmartGreetingOnWake,
            },
            CardRow::Button {
                id: "gen_preview_glance",
                title: "Preview Daily Glance Pill",
                subtitle: "Trigger the welcome pill right now to preview how it looks.",
                btn_label: "Preview".into(),
                action: SettingsAction::PreviewDailyGlance,
            },
        ],
    );

    // 2. Target Monitor & Multi-Display
    y = draw_card_header(dc, r, x, y, w, "Target Monitor & Multi-Display");
    let mons: Vec<_> = g.monitors.iter().take(4).cloned().collect();
    let diag_h = 148.0_f32;
    let excl_h = if mons.len() > 1 { 74.0 } else { 0.0 };
    let mon_card_h = diag_h + excl_h;
    let mon_box = rect(x, y, x + w, y + mon_card_h);
    draw_card_box(dc, mon_box);
    g.record_anchor("gen_monitor", y - cy_base, mon_card_h);
    draw_card_highlight_if_active(dc, g, "gen_monitor", mon_box, 14.0);

    let stage_r = rect(x + 12.0, y + 12.0, x + w - 12.0, y + diag_h - 6.0);
    fill_rounded(dc, stage_r, 12.0, rgba(10, 10, 13, 1.0));
    let count = mons.len().max(1);
    let gap = 14.0_f32;
    let avail_w = (stage_r.right - stage_r.left - 32.0 - gap * (count as f32 - 1.0)).max(80.0);
    let box_w = (avail_w / count as f32).clamp(96.0, 210.0);
    let box_h = 80.0_f32;
    let total_w = box_w * count as f32 + gap * (count as f32 - 1.0);
    let start_mx = (stage_r.left + stage_r.right - total_w) * 0.5;
    let top_my = stage_r.top + 10.0;

    for (i, m) in mons.iter().enumerate() {
        let mx = start_mx + i as f32 * (box_w + gap);
        let mr = rect(mx, top_my, mx + box_w, top_my + box_h);
        let sel = g.config.monitor_index == i;
        let excl = crate::win32::fullscreen::is_monitor_excluded(m, i, &g.config.excluded_monitors);
        fill_rounded(
            dc,
            mr,
            10.0,
            if excl {
                rgba(244, 63, 94, 0.10)
            } else if sel {
                rgba(14, 165, 233, 0.14)
            } else {
                rgba(24, 25, 32, 1.0)
            },
        );
        stroke_rounded(
            dc,
            mr,
            10.0,
            if excl {
                rgba(244, 63, 94, 0.72)
            } else if sel {
                rgba(56, 189, 248, 0.90)
            } else {
                rgba(255, 255, 255, 0.12)
            },
            if sel || excl { 1.8 } else { 1.0 },
        );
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
            let top_gap = if g.config.shape_mode.is_floating() {
                3.5 + (g.config.top_offset_px * 0.18).min(5.0)
            } else {
                1.5
            };
            let base_nw = (box_w * 0.28 * g.config.notch_width_scale.clamp(0.85, 1.25)).max(24.0);
            let nw = base_nw + 14.0 * reveal;
            let nh = 4.0 + 5.5 * reveal;
            fill_rounded(
                dc,
                rect(mcx - nw * 0.5, mr.top + top_gap, mcx + nw * 0.5, mr.top + top_gap + nh),
                4.5,
                rgba(0, 0, 0, 1.0),
            );
        }
        fill_rounded(dc, rect(mcx - 14.0, mr.bottom + 3.0, mcx + 14.0, mr.bottom + 6.0), 1.5, rgba(255, 255, 255, if sel { 0.42 } else { 0.18 }));
        let mw = m.rect.right - m.rect.left;
        let mh = m.rect.bottom - m.rect.top;
        draw_text_aligned(dc, &r.f_h1, &format!("{}", i + 1), rect(mr.left, mr.top + 14.0, mr.right, mr.top + 44.0), if sel { rgba(125, 211, 252, 1.0) } else { rgba(244, 244, 248, 0.90) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
        let res_lbl = if m.is_primary { format!("{mw} × {mh} · Primary") } else { format!("{mw} × {mh}") };
        draw_text_aligned(dc, &r.f_small, &res_lbl, rect(mr.left + 4.0, mr.top + 46.0, mr.right - 4.0, mr.bottom - 4.0), rgba(176, 184, 202, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: mr.left, y: mr.top, w: box_w, h: box_h + 8.0, action: SettingsAction::SelectDisplay(i), slider: None });
    }
    draw_text_aligned(
        dc,
        &r.f_small,
        "Click a display above to pin the Notch there, or exclude screens below from auto-follow.",
        rect(stage_r.left + 12.0, stage_r.bottom - 22.0, stage_r.right - 12.0, stage_r.bottom - 4.0),
        rgba(148, 154, 174, 0.90),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    if mons.len() > 1 {
        let ex_y = y + diag_h;
        draw_row_divider(dc, x, ex_y, w);
        draw_text_aligned(
            dc,
            &r.f_small,
            "Exclude displays from Follow Active Monitor:",
            rect(x + 16.0, ex_y + 8.0, x + w - 16.0, ex_y + 26.0),
            rgba(182, 190, 210, 0.92),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        let ex_gap = 8.0_f32;
        let ex_n = mons.len().clamp(1, 4);
        let ex_w = (w - 32.0 - ex_gap * (ex_n as f32 - 1.0)) / ex_n as f32;
        for (mi, mon) in mons.iter().enumerate() {
            let is_ex = crate::win32::fullscreen::is_monitor_excluded(mon, mi, &g.config.excluded_monitors);
            let bx = x + 16.0 + mi as f32 * (ex_w + ex_gap);
            let br = rect(bx, ex_y + 30.0, bx + ex_w, ex_y + 62.0);
            fill_rounded(dc, br, 8.0, if is_ex { rgba(244, 63, 94, 0.24) } else { rgba(26, 26, 29, 1.0) });
            if is_ex {
                stroke_rounded(dc, br, 8.0, rgba(244, 63, 94, 0.78), 1.0);
            }
            let lbl = if is_ex { format!("Display {} Excluded", mi + 1) } else { format!("Allow Display {}", mi + 1) };
            draw_text_aligned(dc, &r.f_small, &lbl, br, if is_ex { rgba(254, 202, 202, 1.0) } else { rgba(212, 216, 228, 0.90) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: ex_w, h: 32.0, action: SettingsAction::ToggleMonitorExcluded(mi), slider: None });
        }
    }
    y += mon_card_h + CARD_GAP;

    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Toggle {
                id: "gen_follow_monitor",
                title: "Follow Active Monitor Automatically",
                subtitle: "Move the Notch to whichever screen your cursor or active window moves to.",
                on: g.config.follow_active_monitor,
                action: SettingsAction::ToggleFollowMonitor,
            },
            CardRow::Toggle {
                id: "gen_monitor_droplet",
                title: "Elastic Droplet Monitor Transition",
                subtitle: "Animate a fluid droplet morph when the Notch shifts between screens.",
                on: g.config.monitor_droplet_transition,
                action: SettingsAction::ToggleMonitorDroplet,
            },
        ],
    );

    // 3. Power Mode & Battery
    y = draw_card_header(dc, r, x, y, w, "Power Mode & Battery");
    let pm_sub = g.config.notch_power_mode.description();
    let pm_sub_h = measure_wrapped_text_h(&r.dwrite, &r.f_small, pm_sub, w - 32.0).max(16.0);
    let pm_h = 12.0 + 22.0 + 8.0 + 36.0 + 8.0 + pm_sub_h + 12.0;
    let pm_r = rect(x, y, x + w, y + pm_h);
    draw_card_box(dc, pm_r);
    g.record_anchor("gen_power_mode", y - cy_base, pm_h);
    draw_card_highlight_if_active(dc, g, "gen_power_mode", pm_r, 14.0);

    draw_text_aligned(dc, &r.f_body, "Notch Power Mode", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 32.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let pm_gap = 8.0_f32;
    let pm_w = (w - 32.0 - pm_gap * 2.0) / 3.0;
    for (idx, pm) in NotchPowerMode::ALL.into_iter().enumerate() {
        let bx = x + 16.0 + idx as f32 * (pm_w + pm_gap);
        let br = rect(bx, y + 38.0, bx + pm_w, y + 74.0);
        let sel = g.config.notch_power_mode == pm;
        fill_rounded(
            dc,
            br,
            9.0,
            if sel {
                if pm == NotchPowerMode::UltraBatterySaver { rgba(16, 185, 129, 0.86) } else { rgba(10, 132, 255, 0.90) }
            } else {
                rgba(26, 26, 29, 1.0)
            },
        );
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, pm.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: pm_w, h: 36.0, action: SettingsAction::SetNotchPowerMode(pm), slider: None });
    }
    draw_text_aligned(dc, &r.f_small, pm_sub, rect(x + 16.0, y + 82.0, x + w - 16.0, y + pm_h - 8.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, false);
    y += pm_h + CARD_GAP;

    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[CardRow::Toggle {
            id: "gen_auto_dc_saver",
            title: "Auto Ultra Saver on Laptop Battery",
            subtitle: "Automatically switch to Ultra Battery Saver whenever your laptop is unplugged.",
            on: g.config.auto_battery_saver_on_dc,
            action: SettingsAction::ToggleAutoBatterySaverDc,
        }],
    );

    // 4. Auto-Hide, Edge Reveal & Gestures
    y = draw_card_header(dc, r, x, y, w, "Auto-Hide, Edge Reveal & Gestures");
    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Toggle {
                id: "gen_top_edge_hint",
                title: "Subtle Top-Edge Indicator Line",
                subtitle: "Show a faint horizontal line at the top center when the Notch is hidden.",
                on: g.config.top_edge_hint,
                action: SettingsAction::ToggleTopEdgeHint,
            },
            CardRow::Slider {
                id: "gen_top_edge_opacity",
                title: "Top-Edge Indicator Opacity",
                subtitle: "Adjust how bright or subtle the top-edge reveal line appears when idle.",
                ratio: ((g.config.top_edge_hint_opacity - 0.05) / 0.95).clamp(0.0, 1.0),
                val_label: format!("{}%", (g.config.top_edge_hint_opacity * 100.0).round() as i32),
                kind: SliderKind::TopEdgeHintOpacity,
            },
            CardRow::Toggle {
                id: "gen_hide_fullscreen",
                title: "Hide Behind Fullscreen Apps",
                subtitle: "Automatically hide the Notch when watching fullscreen videos or presentations.",
                on: g.config.hide_in_fullscreen,
                action: SettingsAction::ToggleHideFullscreen,
            },
            CardRow::Toggle {
                id: "gen_gaming_mode",
                title: "Gaming Mode Auto-Hide",
                subtitle: "Suppress the Notch, popups, and side islands automatically while playing fullscreen games.",
                on: g.config.gaming_mode_enabled,
                action: SettingsAction::ToggleGamingMode,
            },
            CardRow::Toggle {
                id: "gen_exclude_capture",
                title: "Exclude Notch From Screen Capture",
                subtitle: "Keep the Notch invisible in screenshots, screen shares, and video recordings.",
                on: g.config.exclude_from_capture,
                action: SettingsAction::ToggleExcludeFromCapture,
            },
        ],
    );

    // Hover-Bypass & Scroll Gesture Card
    let gest_h = 192.0_f32;
    let gest_r = rect(x, y, x + w, y + gest_h);
    draw_card_box(dc, gest_r);
    g.record_anchor("gen_hover_bypass", y - cy_base, 94.0);
    g.record_anchor("gen_closed_scroll", y + 96.0 - cy_base, 94.0);
    draw_card_highlight_if_active(dc, g, "gen_hover_bypass", rect(x + 2.0, y + 2.0, x + w - 2.0, y + 92.0), 12.0);
    draw_card_highlight_if_active(dc, g, "gen_closed_scroll", rect(x + 2.0, y + 96.0, x + w - 2.0, y + gest_h - 2.0), 12.0);

    draw_text_aligned(dc, &r.f_body, "Hover-Bypass Modifier Key", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Hold this key near the top edge to click browser tabs without opening the Notch.", rect(x + 16.0, y + 30.0, x + w - 16.0, y + 48.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let hbm_gap = 8.0_f32;
    let hbm_w = (w - 32.0 - hbm_gap * 3.0) / 4.0;
    for (idx, bm) in HoverBypassModifier::ALL.into_iter().enumerate() {
        let bx = x + 16.0 + idx as f32 * (hbm_w + hbm_gap);
        let br = rect(bx, y + 52.0, bx + hbm_w, y + 84.0);
        let sel = g.config.hover_bypass_modifier == bm;
        fill_rounded(dc, br, 9.0, if sel { rgba(10, 132, 255, 0.90) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, bm.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: hbm_w, h: 32.0, action: SettingsAction::SetHoverBypassModifier(bm), slider: None });
    }
    draw_row_divider(dc, x, y + 95.0, w);
    draw_text_aligned(dc, &r.f_body, "Closed-Notch Scroll Wheel Gesture", rect(x + 16.0, y + 102.0, x + w - 16.0, y + 122.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Choose what scrolling the mouse wheel over the closed Notch adjusts.", rect(x + 16.0, y + 122.0, x + w - 16.0, y + 140.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let scr_gap = 6.0_f32;
    let scr_w = (w - 32.0 - scr_gap * 4.0) / 5.0;
    for (idx, act) in ClosedNotchScrollAction::ALL.into_iter().enumerate() {
        let bx = x + 16.0 + idx as f32 * (scr_w + scr_gap);
        let br = rect(bx, y + 144.0, bx + scr_w, y + 178.0);
        let sel = g.config.closed_notch_scroll_action == act;
        fill_rounded(dc, br, 9.0, if sel { rgba(10, 132, 255, 0.90) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, act.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: scr_w, h: 34.0, action: SettingsAction::SetClosedNotchScrollAction(act), slider: None });
    }
    y += gest_h + CARD_GAP;

    // Per-App Auto-Hide (.exe Blocklist)
    let cols = 3usize;
    let n_chips = g.config.hidden_apps.len();
    let chip_rows = if n_chips == 0 { 1 } else { n_chips.div_ceil(cols) };
    let app_card_h = 104.0 + chip_rows as f32 * 34.0;
    let app_r = rect(x, y, x + w, y + app_card_h);
    draw_card_box(dc, app_r);
    g.record_anchor("gen_hidden_apps", y - cy_base, app_card_h);
    draw_card_highlight_if_active(dc, g, "gen_hidden_apps", app_r, 14.0);

    draw_text_aligned(dc, &r.f_body, "Per-App Auto-Hide (.exe Blocklist)", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Automatically hide the Notch whenever any listed application window is focused.", rect(x + 16.0, y + 30.0, x + w - 16.0, y + 48.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let inp_w = (w - 122.0).max(120.0);
    let inp_r = rect(x + 16.0, y + 54.0, x + 16.0 + inp_w, y + 88.0);
    let inp_foc = g.focused == EditField::HiddenAppInput;
    fill_rounded(dc, inp_r, 8.0, rgba(10, 10, 13, 1.0));
    stroke_rounded(dc, inp_r, 8.0, if inp_foc { rgba(56, 189, 248, 0.90) } else { rgba(255, 255, 255, 0.10) }, if inp_foc { 1.4 } else { 1.0 });
    let inp_txt = if g.hidden_app_buf.is_empty() { "Type process name (e.g. vlc.exe, obs64.exe)" } else { g.hidden_app_buf.as_str() };
    draw_text_aligned(dc, &r.f_small, inp_txt, rect(inp_r.left + 10.0, inp_r.top, inp_r.right - 10.0, inp_r.bottom), if g.hidden_app_buf.is_empty() { rgba(130, 136, 154, 0.80) } else { rgba(244, 244, 248, 0.96) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: inp_r.left, y: inp_r.top, w: inp_r.right - inp_r.left, h: 34.0, action: SettingsAction::FocusField(EditField::HiddenAppInput), slider: None });
    let add_r = rect(inp_r.right + 10.0, y + 54.0, x + w - 16.0, y + 88.0);
    fill_rounded(dc, add_r, 8.0, rgba(10, 132, 255, 0.88));
    draw_text_aligned(dc, &r.f_bold, "Add App", add_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: add_r.left, y: add_r.top, w: add_r.right - add_r.left, h: 34.0, action: SettingsAction::AddHiddenApp, slider: None });
    let chips_y = y + 98.0;
    if g.config.hidden_apps.is_empty() {
        draw_text_aligned(dc, &r.f_small, "No hidden apps configured yet. Notch stays visible everywhere except fullscreen apps.", rect(x + 16.0, chips_y, x + w - 16.0, chips_y + 28.0), rgba(148, 163, 184, 0.82), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    } else {
        let chip_gap = 8.0_f32;
        let chip_w = ((w - 32.0 - chip_gap * (cols as f32 - 1.0)) / cols as f32).max(80.0);
        for idx in 0..g.config.hidden_apps.len() {
            let row = idx / cols;
            let col = idx % cols;
            let cx0 = x + 16.0 + col as f32 * (chip_w + chip_gap);
            let cy0 = chips_y + row as f32 * 34.0;
            let cr = rect(cx0, cy0, cx0 + chip_w, cy0 + 28.0);
            fill_rounded(dc, cr, 8.0, rgba(26, 26, 30, 1.0));
            stroke_rounded(dc, cr, 8.0, rgba(255, 255, 255, 0.12), 1.0);
            draw_text_aligned(dc, &r.f_small, &format!("×  {}", g.config.hidden_apps[idx]), cr, rgba(244, 244, 248, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: cr.left, y: cr.top, w: chip_w, h: 28.0, action: SettingsAction::RemoveHiddenApp(idx), slider: None });
        }
    }
    y += app_card_h + CARD_GAP;

    // Collapsible Advanced Drawer: Fine-Tune Auto-Hide Timers & Trigger
    let (ny, timers_visible) = draw_collapsible_drawer(
        dc,
        r,
        g,
        x,
        y,
        w,
        AdvancedDrawerId::AutoHideTimers,
        "Fine-Tune Auto-Hide Timers & Trigger",
        "Customize hover dwell milliseconds, top-edge trigger dimensions, and collapse/hide delays.",
        "gen_hover_delay",
        cy_base,
    );
    y = ny;
    if timers_visible {
        y = draw_animated_drawer_body(
            dc,
            r,
            g,
            x,
            y,
            w,
            cy_base,
            AdvancedDrawerId::AutoHideTimers,
            |dc, r, g, x, y, w, cy_base| {
                draw_settings_card(
                    dc,
                    r,
                    g,
                    x,
                    y,
                    w,
                    cy_base,
                    &[
                        CardRow::Stepper {
                            id: "gen_hover_delay",
                            title: "Hover-to-Open Dwell Delay",
                            subtitle: "How long your cursor must rest on the top edge before opening.",
                            val_label: format!("{}ms", g.config.hover_open_delay_ms),
                            dec: SettingsAction::AdjustHoverOpenDelay(-20),
                            inc: SettingsAction::AdjustHoverOpenDelay(20),
                        },
                        CardRow::Stepper {
                            id: "gen_trigger_width",
                            title: "Hidden Trigger Zone Width",
                            subtitle: "Horizontal width of the invisible top-edge hover target when hidden.",
                            val_label: format!("{:.0}px", g.config.hidden_trigger_width_px),
                            dec: SettingsAction::AdjustHiddenTriggerWidth(-8.0),
                            inc: SettingsAction::AdjustHiddenTriggerWidth(8.0),
                        },
                        CardRow::Stepper {
                            id: "gen_trigger_height",
                            title: "Hidden Trigger Zone Height",
                            subtitle: "Vertical thickness in pixels of the top-edge hover target.",
                            val_label: format!("{:.0}px", g.config.hidden_trigger_height_px),
                            dec: SettingsAction::AdjustHiddenTriggerHeight(-1.0),
                            inc: SettingsAction::AdjustHiddenTriggerHeight(1.0),
                        },
                        CardRow::Stepper {
                            id: "gen_collapse_delay",
                            title: "Expanded Collapse Delay",
                            subtitle: "Seconds after your cursor leaves before the expanded Notch collapses.",
                            val_label: format!("{:.1}s", g.config.collapse_delay_secs),
                            dec: SettingsAction::AdjustCollapseDelay(-0.5),
                            inc: SettingsAction::AdjustCollapseDelay(0.5),
                        },
                        CardRow::Stepper {
                            id: "gen_pill_hide_delay",
                            title: "Idle Pill Hide Delay",
                            subtitle: "Seconds before an inactive closed pill slides away above the screen.",
                            val_label: format!("{:.1}s", g.config.hide_delay_secs),
                            dec: SettingsAction::AdjustHideDelay(-0.5),
                            inc: SettingsAction::AdjustHideDelay(0.5),
                        },
                        CardRow::Stepper {
                            id: "gen_outside_hide_delay",
                            title: "Outside-Click Hide Delay",
                            subtitle: "Delay before hiding after you click outside an unpinned Notch.",
                            val_label: format!("{:.1}s", g.config.outside_click_hide_delay_secs),
                            dec: SettingsAction::AdjustOutsideClickHideDelay(-0.5),
                            inc: SettingsAction::AdjustOutsideClickHideDelay(0.5),
                        },
                    ],
                )
            },
        );
    }

    // 5. UI Sounds, Updates & Backup
    y = draw_card_header(dc, r, x, y, w, "UI Sounds, Updates & Backup");
    let snd_h = 98.0_f32;
    let snd_r = rect(x, y, x + w, y + snd_h);
    draw_card_box(dc, snd_r);
    g.record_anchor("gen_sound_profile", y - cy_base, snd_h);
    draw_card_highlight_if_active(dc, g, "gen_sound_profile", snd_r, 14.0);

    draw_text_aligned(dc, &r.f_body, "UI Sound Profile (Live Preview)", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Choose subtle tactile micro-sounds for expanding, switching tabs, and phone transfers.", rect(x + 16.0, y + 30.0, x + w - 16.0, y + 48.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let prof_gap = 6.0_f32;
    let prof_w = (w - 32.0 - prof_gap * 4.0) / 5.0;
    for (idx, prof) in UiSoundProfile::ALL.into_iter().enumerate() {
        let bx = x + 16.0 + idx as f32 * (prof_w + prof_gap);
        let br = rect(bx, y + 52.0, bx + prof_w, y + 86.0);
        let sel = g.config.ui_sound_profile == prof;
        fill_rounded(dc, br, 9.0, if sel { rgba(10, 132, 255, 0.90) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, prof.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: prof_w, h: 34.0, action: SettingsAction::SetUiSoundProfile(prof), slider: None });
    }
    y += snd_h + CARD_GAP;

    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Slider {
                id: "gen_sound_volume",
                title: "UI Sound Volume",
                subtitle: "Adjust the loudness of Nens interface feedback micro-sounds.",
                ratio: g.config.ui_sound_volume.clamp(0.0, 1.0),
                val_label: format!("{}%", (g.config.ui_sound_volume * 100.0).round() as i32),
                kind: SliderKind::UiSoundVolume,
            },
            CardRow::Button {
                id: "gen_test_sound",
                title: "Preview Active Sound Profile",
                subtitle: "Play a sample sound right now using the selected profile and volume.",
                btn_label: "Test Sound".into(),
                action: SettingsAction::TestUiMicroSound,
            },
            CardRow::Toggle {
                id: "gen_updates_startup",
                title: "Check GitHub Updates on Startup",
                subtitle: "Automatically check GitHub Releases for newer versions when Nens launches.",
                on: g.config.check_updates_on_startup,
                action: SettingsAction::ToggleCheckUpdatesOnStartup,
            },
            CardRow::Button {
                id: "gen_check_updates",
                title: "Check for Updates Now",
                subtitle: "Immediately check if a newer Nens release is available on GitHub.",
                btn_label: "Check Updates".into(),
                action: SettingsAction::CheckUpdatesNow,
            },
            CardRow::Button {
                id: "gen_onboarding",
                title: "Replay Onboarding Wizard",
                subtitle: "Re-open the 3-step intro wizard (Shape & Look, Monitor, Favorite Tabs).",
                btn_label: "Replay Intro".into(),
                action: SettingsAction::ReplayOnboarding,
            },
            CardRow::Button {
                id: "gen_backup_export_import",
                title: "Export Settings Backup (.json)",
                subtitle: "Save all settings, hotkeys, and widgets layout into a portable JSON file.",
                btn_label: "Export Backup".into(),
                action: SettingsAction::ExportBackupJson,
            },
            CardRow::Button {
                id: "gen_backup_import",
                title: "Import Settings Backup (.json)",
                subtitle: "Restore your configuration from a previously exported Nens JSON backup.",
                btn_label: "Import Backup".into(),
                action: SettingsAction::ImportBackupJson,
            },
            CardRow::Button {
                id: "gen_profile_export",
                title: "Export Profile (.nensprofile)",
                subtitle: "Bundle config, widgets, calendar feeds & clipboard snippets (secrets stripped).",
                btn_label: "Export Profile".into(),
                action: SettingsAction::ExportNensProfile,
            },
            CardRow::Button {
                id: "gen_profile_import",
                title: "Import Profile (.nensprofile)",
                subtitle: "Restore a portable .nensprofile bundle and live-reload Nens immediately.",
                btn_label: "Import Profile".into(),
                action: SettingsAction::ImportNensProfile,
            },
        ],
    );

    y
}

unsafe fn draw_live_notch_preview_card(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
    cy_base: f32,
    anchor_id: &'static str,
) -> f32 {
    y = draw_card_header(dc, r, x, y, w, "Live Notch Desktop Preview");
    let card_h = 152.0_f32;
    let card_r = rect(x, y, x + w, y + card_h);
    draw_card_box(dc, card_r);
    g.record_anchor(anchor_id, y - cy_base, card_h);
    draw_card_highlight_if_active(dc, g, anchor_id, card_r, 14.0);

    let mode = g.config.shape_mode;
    let theme = g.config.theme;
    let corner_preset = g.config.notch_corner_preset;
    let font_preset = g.config.font_preset;
    let exp_style = g.config.notch_expansion_style;

    let (ar, ag, ab) = if theme == config::ThemeKind::MonochromeInk {
        (0.93_f32, 0.94_f32, 0.96_f32)
    } else if let Some(ref hx) = g.config.custom_accent_hex {
        if let Some([cr, cg, cb]) = config::parse_hex_rgb(hx) {
            (cr as f32 / 255.0, cg as f32 / 255.0, cb as f32 / 255.0)
        } else {
            (0.55, 0.36, 0.96)
        }
    } else if let AccentColorMode::Custom([cr, cg, cb]) = g.config.accent_override {
        (cr as f32 / 255.0, cg as f32 / 255.0, cb as f32 / 255.0)
    } else {
        (0.55, 0.36, 0.96)
    };

    let bezel = rect(x + 14.0, y + 10.0, x + w - 14.0, y + 114.0);
    fill_rounded(dc, bezel, 12.0, rgba(8, 8, 11, 1.0));
    stroke_rounded(dc, bezel, 12.0, rgba(255, 255, 255, 0.08), 1.0);
    // Subtle desktop horizon glow inside monitor bezel preview
    fill_rounded(
        dc,
        rect(bezel.left + 12.0, bezel.bottom - 10.0, bezel.right - 12.0, bezel.bottom - 4.0),
        3.0,
        rgba((ar * 255.0) as u8, (ag * 255.0) as u8, (ab * 255.0) as u8, 0.14),
    );

    let t = g.preview_expand_t.value.clamp(0.0, 1.12);
    let t_c = t.clamp(0.0, 1.0);
    let b_cx = (bezel.left + bezel.right) * 0.5;
    let base_w = match mode {
        NotchShapeMode::MinimalSlimCapsule => 136.0,
        NotchShapeMode::FlushTopBar => 176.0,
        _ => 152.0,
    };
    let base_h = match mode {
        NotchShapeMode::MinimalSlimCapsule => 18.0,
        NotchShapeMode::FlushTopBar => 16.0,
        _ => 22.0,
    };
    let exp_w = 276.0_f32;
    let exp_h = 84.0_f32;
    let cur_w = match exp_style {
        config::NotchExpansionStyle::VerticalDrop => base_w + (exp_w - base_w) * t_c.min(1.0),
        config::NotchExpansionStyle::CalmFadeScale => (base_w + (exp_w - base_w) * t_c) * (0.94 + 0.06 * t_c),
        config::NotchExpansionStyle::ElasticStretch => base_w + (exp_w - base_w) * t,
    };
    let cur_h = match exp_style {
        config::NotchExpansionStyle::VerticalDrop => base_h + (exp_h - base_h) * (t_c * t_c),
        config::NotchExpansionStyle::CalmFadeScale => (base_h + (exp_h - base_h) * t_c) * (0.94 + 0.06 * t_c),
        config::NotchExpansionStyle::ElasticStretch => base_h + (exp_h - base_h) * t,
    };
    let top_y = bezel.top + if mode.is_floating() { mode.top_gap_dip() * (1.0 - t_c * 0.2) } else { 0.0 };
    let corner_scale = corner_preset.roundness_multiplier();
    let rad = match mode {
        NotchShapeMode::FlushTopBar => (6.0 + 10.0 * t_c) * corner_scale,
        NotchShapeMode::MacBookNotch => (9.0 + 9.0 * t_c) * corner_scale,
        _ => ((base_h * 0.5) + (16.0 - base_h * 0.5) * t_c) * corner_scale,
    }
    .clamp(4.0, 22.0);
    let rim_col = match theme {
        config::ThemeKind::PureStealth => rgba(0, 0, 0, 0.0),
        config::ThemeKind::MonochromeInk => rgba(244, 244, 248, 0.28),
        config::ThemeKind::ClassicSolidBlack => rgba(255, 255, 255, 0.16),
    };
    let acc_col = rgba((ar * 255.0) as u8, (ag * 255.0) as u8, (ab * 255.0) as u8, 0.96);

    if mode == NotchShapeMode::PermanentSplitDualPill && t_c < 0.25 {
        let split_a = 1.0 - t_c * 4.0;
        let lw = cur_w * 0.65;
        let rw = cur_w * 0.28;
        let gap = 7.0;
        let lx = b_cx - (lw + gap + rw) * 0.5;
        let rx = lx + lw + gap;
        let lr = rect(lx, top_y, lx + lw, top_y + cur_h);
        let rr = rect(rx, top_y, rx + rw, top_y + cur_h);
        fill_rounded(dc, lr, rad, rgba(0, 0, 0, split_a));
        fill_rounded(dc, rr, rad, rgba(0, 0, 0, split_a));
        if theme != config::ThemeKind::PureStealth {
            stroke_rounded(dc, lr, rad, rim_col, 1.0);
            stroke_rounded(dc, rr, rad, rim_col, 1.0);
        }
        fill_rounded(dc, rect(lx + 8.0, top_y + cur_h * 0.5 - 3.0, lx + 14.0, top_y + cur_h * 0.5 + 3.0), 3.0, acc_col);
        fill_rounded(dc, rect(rx + 8.0, top_y + cur_h * 0.5 - 2.0, rx + rw - 8.0, top_y + cur_h * 0.5 + 2.0), 2.0, rgba(255, 255, 255, 0.48 * split_a));
    } else {
        let nr = rect(b_cx - cur_w * 0.5, top_y, b_cx + cur_w * 0.5, top_y + cur_h);
        fill_rounded(dc, nr, rad, rgba(0, 0, 0, 1.0));
        if theme != config::ThemeKind::PureStealth {
            stroke_rounded(dc, nr, rad, rim_col, if theme == config::ThemeKind::MonochromeInk { 1.15 } else { 0.95 });
        }
        let lbl_fmt = if font_preset == config::FontPreset::TechMono { &r.f_mono } else { &r.f_bold };
        if t_c < 0.45 {
            let ca = 1.0 - t_c / 0.45;
            fill_rounded(dc, rect(nr.left + 9.0, top_y + cur_h * 0.5 - 3.0, nr.left + 15.0, top_y + cur_h * 0.5 + 3.0), 3.0, acc_col);
            draw_text_aligned(
                dc,
                lbl_fmt,
                "Nens Live",
                rect(nr.left + 20.0, top_y, nr.right - 20.0, top_y + cur_h),
                rgba(244, 244, 248, 0.90 * ca),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        } else {
            let ea = ((t_c - 0.35) / 0.65).clamp(0.0, 1.0);
            draw_text_aligned(
                dc,
                lbl_fmt,
                &format!("Nens · {}", mode.short_label()),
                rect(nr.left + 12.0, nr.top + 6.0, nr.right - 12.0, nr.top + 24.0),
                rgba(248, 250, 252, 0.96 * ea),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            fill_rounded(
                dc,
                rect(nr.left + 12.0, nr.top + 28.0, nr.left + 114.0, nr.bottom - 10.0),
                8.0,
                rgba(18, 18, 22, 0.96 * ea),
            );
            fill_rounded(
                dc,
                rect(nr.left + 122.0, nr.top + 28.0, nr.right - 12.0, nr.bottom - 10.0),
                8.0,
                rgba(26, 26, 30, 0.96 * ea),
            );
            fill_rounded(
                dc,
                rect(nr.left + 20.0, nr.top + 38.0, nr.left + 50.0, nr.top + 64.0),
                6.0,
                rgba((ar * 255.0) as u8, (ag * 255.0) as u8, (ab * 255.0) as u8, 0.32 * ea),
            );
            draw_text_aligned(
                dc,
                &r.f_small,
                &format!("{} · {}", font_preset.label(), exp_style.label()),
                rect(nr.left + 128.0, nr.top + 34.0, nr.right - 18.0, nr.bottom - 14.0),
                rgba(214, 218, 232, 0.88 * ea),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        }
    }

    let summary = format!(
        "{} · {} · {} · {} · {}",
        mode.short_label(),
        theme.label(),
        corner_preset.label(),
        font_preset.label(),
        exp_style.label(),
    );
    draw_text_aligned(
        dc,
        &r.f_small,
        &summary,
        rect(x + 16.0, y + 118.0, x + w - 128.0, y + 144.0),
        rgba(165, 172, 190, 0.92),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let btn_r = rect(x + w - 120.0, y + 118.0, x + w - 14.0, y + 144.0);
    fill_rounded(
        dc,
        btn_r,
        9.0,
        if g.preview_expanded {
            rgba((ar * 255.0) as u8, (ag * 255.0) as u8, (ab * 255.0) as u8, 0.86)
        } else {
            rgba(28, 28, 34, 1.0)
        },
    );
    stroke_rounded(dc, btn_r, 9.0, rgba(255, 255, 255, 0.14), 0.9);
    draw_text_aligned(
        dc,
        &r.f_bold,
        if g.preview_expanded { "Collapse" } else { "Test Expand" },
        btn_r,
        rgba(255, 255, 255, 0.98),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    g.hit_boxes.push(HitBox {
        x: btn_r.left,
        y: btn_r.top,
        w: btn_r.right - btn_r.left,
        h: 26.0,
        action: SettingsAction::ToggleLiveNotchPreviewExpand,
        slider: None,
    });

    y + card_h + CARD_GAP
}

pub(super) unsafe fn draw_appearance(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
    cy_base: f32,
) -> f32 {
    let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
    y = draw_live_notch_preview_card(dc, r, g, x, y, w, cy_base, "app_live_preview");

    // 1. Notch Shape Live Preview Cards (all 5 OLED silhouettes)
    y = draw_card_header(dc, r, x, y, w, "Notch Shape · Live Preview");
    let shape_h = 114.0_f32;
    let gap_s = 10.0_f32;
    let total_shapes_h = shape_h * 2.0 + gap_s;
    g.record_anchor("app_shape_mode", y - cy_base, total_shapes_h);

    let draw_shape_preview = |dc: &ID2D1DeviceContext,
                              g: &mut SettingsBridge,
                              mode: NotchShapeMode,
                              cx0: f32,
                              cy0: f32,
                              cw: f32,
                              idx: usize| {
        let cr = rect(cx0, cy0, cx0 + cw, cy0 + shape_h);
        let sel = g.config.shape_mode == mode;
        fill_rounded(dc, cr, 14.0, if sel { rgba(24, 24, 30, 1.0) } else { rgba(18, 18, 21, 1.0) });
        stroke_rounded(dc, cr, 14.0, if sel { rgba(139, 92, 246, 0.92) } else { rgba(255, 255, 255, 0.08) }, if sel { 1.8 } else { 1.0 });
        draw_card_highlight_if_active(dc, g, "app_shape_mode", cr, 14.0);

        let bezel = rect(cx0 + 12.0, cy0 + 10.0, cx0 + cw - 12.0, cy0 + 60.0);
        fill_rounded(dc, bezel, 10.0, rgba(10, 10, 13, 1.0));
        let ncx = (bezel.left + bezel.right) * 0.5;
        let morph = 0.5 - 0.5 * (anim_s * 1.55 + idx as f32 * 0.65).cos();
        let nw = (cw * 0.42 + 24.0 * morph).min(cw - 36.0);
        let nh = match mode {
            NotchShapeMode::MinimalSlimCapsule => 13.0 + 2.0 * morph,
            NotchShapeMode::FlushTopBar => 12.0 + 2.0 * morph,
            _ => 16.0 + 3.0 * morph,
        };
        let is_float = mode.is_floating();
        let nt = if is_float {
            bezel.top + mode.top_gap_dip() - 1.2 * morph
        } else {
            bezel.top
        };
        if mode == NotchShapeMode::PermanentSplitDualPill {
            let lw = nw * 0.66;
            let rw = nw * 0.26;
            let gap = 5.0_f32;
            let lx = ncx - (lw + gap + rw) * 0.5;
            let rx = lx + lw + gap;
            fill_rounded(dc, rect(lx, nt, lx + lw, nt + nh), nh * 0.49, rgba(0, 0, 0, 1.0));
            fill_rounded(dc, rect(rx, nt, rx + rw, nt + nh), nh * 0.49, rgba(0, 0, 0, 1.0));
            stroke_rounded(dc, rect(lx, nt, lx + lw, nt + nh), nh * 0.49, rgba(255, 255, 255, 0.14), 0.8);
            stroke_rounded(dc, rect(rx, nt, rx + rw, nt + nh), nh * 0.49, rgba(255, 255, 255, 0.14), 0.8);
        } else {
            let cr_rad = match mode {
                NotchShapeMode::FlushTopBar => 5.0,
                NotchShapeMode::MacBookNotch => 8.0,
                _ => nh * 0.49,
            };
            fill_rounded(dc, rect(ncx - nw * 0.5, nt, ncx + nw * 0.5, nt + nh), cr_rad, rgba(0, 0, 0, 1.0));
            if is_float {
                stroke_rounded(dc, rect(ncx - nw * 0.5, nt, ncx + nw * 0.5, nt + nh), cr_rad, rgba(255, 255, 255, 0.14), 0.8);
            }
        }
        draw_text_aligned(dc, &r.f_bold, mode.short_label(), rect(cx0 + 12.0, cy0 + 66.0, cx0 + cw - 12.0, cy0 + 86.0), rgba(248, 250, 252, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(dc, &r.f_small, mode.subtitle(), rect(cx0 + 12.0, cy0 + 86.0, cx0 + cw - 12.0, cy0 + 106.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        g.hit_boxes.push(HitBox { x: cr.left, y: cr.top, w: cw, h: shape_h, action: SettingsAction::SetShapeMode(mode), slider: None });
    };

    let row1_w = (w - 12.0) * 0.5;
    for (idx, mode) in [NotchShapeMode::MacBookNotch, NotchShapeMode::DynamicIsland]
        .into_iter()
        .enumerate()
    {
        draw_shape_preview(dc, g, mode, x + idx as f32 * (row1_w + 12.0), y, row1_w, idx);
    }
    let row2_w = (w - 20.0) / 3.0;
    let row2_y = y + shape_h + gap_s;
    for (idx, mode) in [
        NotchShapeMode::MinimalSlimCapsule,
        NotchShapeMode::PermanentSplitDualPill,
        NotchShapeMode::FlushTopBar,
    ]
    .into_iter()
    .enumerate()
    {
        draw_shape_preview(dc, g, mode, x + idx as f32 * (row2_w + 10.0), row2_y, row2_w, idx + 2);
    }
    y += total_shapes_h + CARD_GAP;

    // 2. OLED Theme & Custom Accent Color
    y = draw_card_header(dc, r, x, y, w, "OLED Theme & Accent Color");
    let theme_card_h = 276.0_f32;
    let theme_box = rect(x, y, x + w, y + theme_card_h);
    draw_card_box(dc, theme_box);

    // Row 1: OLED Theme
    g.record_anchor("app_theme", y - cy_base, 86.0);
    draw_card_highlight_if_active(dc, g, "app_theme", rect(x + 2.0, y + 2.0, x + w - 2.0, y + 84.0), 12.0);
    draw_text_aligned(dc, &r.f_body, "OLED Theme Palette", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Switch between Classic Solid Black, zero-rim Pure Stealth, and high-contrast Monochrome Ink.", rect(x + 16.0, y + 29.0, x + w - 16.0, y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let th_w = (w - 32.0 - 12.0) / 3.0;
    for (ti, th) in config::ThemeKind::ALL.into_iter().enumerate() {
        let bx = x + 16.0 + ti as f32 * (th_w + 6.0);
        let br = rect(bx, y + 50.0, bx + th_w, y + 80.0);
        let sel = g.config.theme == th;
        fill_rounded(dc, br, 8.0, if sel { rgba(139, 92, 246, 0.88) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, th.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: th_w, h: 30.0, action: SettingsAction::SetThemeKind(th), slider: None });
    }
    draw_row_divider(dc, x, y + 88.0, w);

    // Row 2: Curated Accent Swatches + #RRGGBB Input + Reset
    let hx_y = y + 96.0;
    g.record_anchor("app_accent_hex", hx_y - cy_base, 112.0);
    draw_card_highlight_if_active(dc, g, "app_accent_hex", rect(x + 2.0, hx_y - 4.0, x + w - 2.0, hx_y + 110.0), 12.0);
    draw_text_aligned(dc, &r.f_body, "Custom Accent Color (#RRGGBB)", rect(x + 16.0, hx_y, x + w - 260.0, hx_y + 22.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Pick a swatch or enter any custom #RRGGBB hex color for active badges and highlights.", rect(x + 16.0, hx_y + 21.0, x + w - 16.0, hx_y + 39.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    for (si, (_name, hex_s)) in config::OLED_ACCENT_SWATCHES.iter().enumerate() {
        if let Some(rgb) = config::parse_hex_rgb(hex_s) {
            let cx_s = x + w - 242.0 + si as f32 * 28.0;
            let cy_s = hx_y + 11.0;
            let sel = g.config.custom_accent_hex.as_deref().is_some_and(|cur| cur.eq_ignore_ascii_case(hex_s));
            if let Some(br) = solid_brush(dc, rgba(rgb[0], rgb[1], rgb[2], 1.0)) {
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 9.0, radiusY: 9.0 }, &*br);
            }
            if sel {
                if let Some(ring) = solid_brush(dc, rgba(255, 255, 255, 0.96)) {
                    dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 11.5, radiusY: 11.5 }, &*ring, 1.6, None);
                }
            }
            g.hit_boxes.push(HitBox { x: cx_s - 12.0, y: cy_s - 12.0, w: 24.0, h: 24.0, action: SettingsAction::SetCustomAccentHex(Some((*hex_s).to_string())), slider: None });
        }
    }
    let hex_in_r = rect(x + 16.0, hx_y + 44.0, x + 220.0, hx_y + 78.0);
    let hex_foc = g.focused == EditField::CustomAccentHex;
    fill_rounded(dc, hex_in_r, 8.0, rgba(10, 10, 13, 1.0));
    stroke_rounded(dc, hex_in_r, 8.0, if hex_foc { rgba(139, 92, 246, 0.92) } else { rgba(255, 255, 255, 0.12) }, if hex_foc { 1.4 } else { 1.0 });
    let hex_disp = if g.custom_accent_hex_buf.is_empty() { "#RRGGBB (e.g. #3B82F6)" } else { g.custom_accent_hex_buf.as_str() };
    draw_text_aligned(dc, &r.f_small, hex_disp, rect(hex_in_r.left + 10.0, hex_in_r.top, hex_in_r.right - 10.0, hex_in_r.bottom), if g.custom_accent_hex_buf.is_empty() { rgba(130, 136, 154, 0.80) } else { rgba(244, 244, 248, 0.96) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: hex_in_r.left, y: hex_in_r.top, w: 204.0, h: 34.0, action: SettingsAction::FocusField(EditField::CustomAccentHex), slider: None });
    let apply_r = rect(x + 230.0, hx_y + 44.0, x + 316.0, hx_y + 78.0);
    fill_rounded(dc, apply_r, 8.0, rgba(139, 92, 246, 0.88));
    draw_text_aligned(dc, &r.f_bold, "Apply", apply_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: apply_r.left, y: apply_r.top, w: 86.0, h: 34.0, action: SettingsAction::ApplyCustomAccentHex, slider: None });
    let rst_hex_r = rect(x + 326.0, hx_y + 44.0, x + 440.0, hx_y + 78.0);
    fill_rounded(dc, rst_hex_r, 8.0, rgba(28, 29, 34, 0.95));
    draw_text_aligned(dc, &r.f_small, "Reset", rst_hex_r, rgba(220, 224, 236, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: rst_hex_r.left, y: rst_hex_r.top, w: 114.0, h: 34.0, action: SettingsAction::SetCustomAccentHex(None), slider: None });
    draw_row_divider(dc, x, y + 188.0, w);

    // Row 3: Album-Art vs Fixed Accent Tint Override
    let ay = y + 196.0;
    g.record_anchor("app_accent_override", ay - cy_base, 76.0);
    draw_card_highlight_if_active(dc, g, "app_accent_override", rect(x + 2.0, ay - 4.0, x + w - 2.0, y + theme_card_h - 2.0), 12.0);
    draw_text_aligned(dc, &r.f_body, "Dynamic Accent Tint", rect(x + 16.0, ay + 4.0, x + w - 280.0, ay + 24.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Match playing album art automatically or lock to a preset tint.", rect(x + 16.0, ay + 26.0, x + w - 280.0, ay + 64.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, false);
    let auto_sel = matches!(g.config.accent_override, AccentColorMode::AutoAlbumArt);
    let auto_r = rect(x + w - 266.0, ay + 18.0, x + w - 186.0, ay + 48.0);
    fill_rounded(dc, auto_r, 8.0, if auto_sel { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.08) });
    draw_text_aligned(dc, &r.f_small, "Auto", auto_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: auto_r.left, y: auto_r.top, w: 80.0, h: 30.0, action: SettingsAction::SetAccentAuto, slider: None });
    for (si, (_name, rgb)) in ACCENT_PRESETS.iter().enumerate() {
        let cx_s = x + w - 160.0 + si as f32 * 30.0;
        let cy_s = ay + 33.0;
        let sel = g.config.accent_override == AccentColorMode::Custom(*rgb);
        if let Some(br) = solid_brush(dc, rgba(rgb[0], rgb[1], rgb[2], 1.0)) {
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 10.0, radiusY: 10.0 }, &*br);
        }
        if sel {
            if let Some(ring) = solid_brush(dc, rgba(255, 255, 255, 0.96)) {
                dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 12.5, radiusY: 12.5 }, &*ring, 1.8, None);
            }
        }
        g.hit_boxes.push(HitBox { x: cx_s - 13.0, y: cy_s - 13.0, w: 26.0, h: 26.0, action: SettingsAction::SetAccentCustom(*rgb), slider: None });
    }
    y += theme_card_h + CARD_GAP;

    // 3. Size, Corner & Density Presets
    y = draw_card_header(dc, r, x, y, w, "Size, Corner & Density Presets");
    let preset_h = 276.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + preset_h));

    // Notch Size Preset
    g.record_anchor("app_size_preset", y - cy_base, 90.0);
    draw_card_highlight_if_active(dc, g, "app_size_preset", rect(x + 2.0, y + 2.0, x + w - 2.0, y + 88.0), 12.0);
    draw_text_aligned(dc, &r.f_body, "Notch Size Preset", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Scale the closed and expanded Notch between Compact Hardware, Standard, and Wide Studio.", rect(x + 16.0, y + 29.0, x + w - 16.0, y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let sp_w = (w - 32.0 - 12.0) / 3.0;
    for (idx, sp) in config::NotchSizePreset::ALL.into_iter().enumerate() {
        let bx = x + 16.0 + idx as f32 * (sp_w + 6.0);
        let br = rect(bx, y + 50.0, bx + sp_w, y + 82.0);
        let sel = g.config.notch_size_preset == sp;
        fill_rounded(dc, br, 8.0, if sel { rgba(10, 132, 255, 0.90) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, sp.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: sp_w, h: 32.0, action: SettingsAction::SetNotchSizePreset(sp), slider: None });
    }
    draw_row_divider(dc, x, y + 90.0, w);

    // Corner Preset
    let cp_y = y + 94.0;
    g.record_anchor("app_corner_preset", cp_y - cy_base, 90.0);
    draw_card_highlight_if_active(dc, g, "app_corner_preset", rect(x + 2.0, cp_y, x + w - 2.0, cp_y + 88.0), 12.0);
    draw_text_aligned(dc, &r.f_body, "Notch Corner Preset", rect(x + 16.0, cp_y + 8.0, x + w - 16.0, cp_y + 28.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Choose Pill, Apple-style Squircle, or sharp Architectural corner geometry.", rect(x + 16.0, cp_y + 27.0, x + w - 16.0, cp_y + 44.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    for (ci, cp) in config::NotchCornerPreset::ALL.into_iter().enumerate() {
        let bx = x + 16.0 + ci as f32 * (sp_w + 6.0);
        let br = rect(bx, cp_y + 48.0, bx + sp_w, cp_y + 80.0);
        let sel = g.config.notch_corner_preset == cp;
        fill_rounded(dc, br, 8.0, if sel { rgba(10, 132, 255, 0.88) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, cp.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: sp_w, h: 32.0, action: SettingsAction::SetNotchCornerPreset(cp), slider: None });
    }
    draw_row_divider(dc, x, cp_y + 88.0, w);

    // Display Density
    let dn_y = cp_y + 92.0;
    g.record_anchor("app_ui_density", dn_y - cy_base, 88.0);
    draw_card_highlight_if_active(dc, g, "app_ui_density", rect(x + 2.0, dn_y, x + w - 2.0, y + preset_h - 2.0), 12.0);
    draw_text_aligned(dc, &r.f_body, "Display Density", rect(x + 16.0, dn_y + 8.0, x + w - 16.0, dn_y + 28.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Switch between Comfortable padding and Compact spacing for denser views.", rect(x + 16.0, dn_y + 27.0, x + w - 16.0, dn_y + 44.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let dn_w = (w - 32.0 - 8.0) * 0.5;
    for (di, dn) in config::UiDensity::ALL.into_iter().enumerate() {
        let bx = x + 16.0 + di as f32 * (dn_w + 8.0);
        let br = rect(bx, dn_y + 48.0, bx + dn_w, dn_y + 80.0);
        let sel = g.config.ui_density == dn;
        fill_rounded(dc, br, 8.0, if sel { rgba(16, 185, 129, 0.86) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, dn.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: dn_w, h: 32.0, action: SettingsAction::SetUiDensity(dn), slider: None });
    }
    y += preset_h + CARD_GAP;

    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Toggle {
                id: "app_dot_grid",
                title: "Subtle Architectural Dot Grid",
                subtitle: "Adds a faint geometric dot pattern behind Widgets and Ask AI cards.",
                on: g.config.subtle_dot_grid_enabled,
                action: SettingsAction::ToggleSubtleDotGrid,
            },
            CardRow::Toggle {
                id: "app_pixel_shift",
                title: "OLED Burn-In Pixel Shift",
                subtitle: "Slowly shifts idle Notch pixels by 1–2 px on a circular orbit to protect OLED displays.",
                on: g.config.oled_pixel_shift_enabled,
                action: SettingsAction::ToggleOledPixelShift,
            },
            CardRow::Slider {
                id: "app_font_scale",
                title: "UI Font Size Scale",
                subtitle: "Adjust text readability across Notch tabs, widgets, and calendar views.",
                ratio: ((g.config.font_scale - 0.85) / (1.25 - 0.85)).clamp(0.0, 1.0),
                val_label: format!("{}%", (g.config.font_scale * 100.0).round() as i32),
                kind: SliderKind::FontScale,
            },
        ],
    );

    // Typography & Bottom Dock Style
    y = draw_card_header(dc, r, x, y, w, "Font Personality & Dock Bar Style");
    let td_h = 184.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + td_h));
    g.record_anchor("app_font_preset", y - cy_base, 90.0);
    g.record_anchor("app_dock_bar_style", y + 92.0 - cy_base, 90.0);
    draw_card_highlight_if_active(dc, g, "app_font_preset", rect(x + 2.0, y + 2.0, x + w - 2.0, y + 88.0), 12.0);
    draw_card_highlight_if_active(dc, g, "app_dock_bar_style", rect(x + 2.0, y + 92.0, x + w - 2.0, y + td_h - 2.0), 12.0);

    draw_text_aligned(dc, &r.f_body, "Font Personality Preset", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Choose clean Geometric Modern, monospace Tech Mono, or high-clarity Editorial Clean typography.", rect(x + 16.0, y + 29.0, x + w - 16.0, y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let fp_w = (w - 32.0 - 12.0) / 3.0;
    for (fi, &fp) in config::FontPreset::ALL.iter().enumerate() {
        let bx = x + 16.0 + fi as f32 * (fp_w + 6.0);
        let br = rect(bx, y + 50.0, bx + fp_w, y + 80.0);
        let sel = g.config.font_preset == fp;
        fill_rounded(dc, br, 8.0, if sel { rgba(139, 92, 246, 0.88) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, fp.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: fp_w, h: 30.0, action: SettingsAction::SetFontPreset(fp), slider: None });
    }
    draw_row_divider(dc, x, y + 90.0, w);

    let db_y = y + 92.0;
    draw_text_aligned(dc, &r.f_body, "Bottom Dock Bar Style", rect(x + 16.0, db_y + 10.0, x + w - 16.0, db_y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Show Icons Only, expand an Active Label pill beside the current tab, or use Minimal Dots.", rect(x + 16.0, db_y + 29.0, x + w - 16.0, db_y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    for (di, &db) in config::DockBarStyle::ALL.iter().enumerate() {
        let bx = x + 16.0 + di as f32 * (fp_w + 6.0);
        let br = rect(bx, db_y + 50.0, bx + fp_w, db_y + 80.0);
        let sel = g.config.dock_bar_style == db;
        fill_rounded(dc, br, 8.0, if sel { rgba(59, 130, 246, 0.88) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, db.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: fp_w, h: 30.0, action: SettingsAction::SetDockBarStyle(db), slider: None });
    }
    y += td_h + CARD_GAP;

    // 4. Collapsible Drawer: Fine-Tune Dimensions & Corners (collapsed by default)
    let (ny, fine_visible) = draw_collapsible_drawer(
        dc,
        r,
        g,
        x,
        y,
        w,
        AdvancedDrawerId::DimensionsAndCorners,
        "Fine-Tune Dimensions & Corners",
        "Manual scale overrides, exact pixel widths/heights, corner roundness, and rim intensity.",
        "app_scale_preset",
        cy_base,
    );
    y = ny;
    if fine_visible {
        y = draw_animated_drawer_body(
            dc,
            r,
            g,
            x,
            y,
            w,
            cy_base,
            AdvancedDrawerId::DimensionsAndCorners,
            |dc, r, g, x, mut y, w, cy_base| {
                // Scale & Expanded Preset selectors
                let sc_h = 190.0_f32;
                draw_card_box(dc, rect(x, y, x + w, y + sc_h));
                g.record_anchor("app_scale_preset", y - cy_base, 92.0);
                g.record_anchor("app_expanded_preset", y + 96.0 - cy_base, 92.0);
                draw_card_highlight_if_active(dc, g, "app_scale_preset", rect(x + 2.0, y + 2.0, x + w - 2.0, y + 90.0), 12.0);
                draw_card_highlight_if_active(dc, g, "app_expanded_preset", rect(x + 2.0, y + 96.0, x + w - 2.0, y + sc_h - 2.0), 12.0);

                draw_text_aligned(dc, &r.f_body, "Global DPI Scale Override", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &r.f_small, "Keep automatic per-display scaling or force a fixed Notch scale factor.", rect(x + 16.0, y + 29.0, x + w - 16.0, y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let presets: [(&str, Option<f32>); 5] = [("Auto", None), ("100%", Some(1.0)), ("115%", Some(1.15)), ("130%", Some(1.30)), ("150%", Some(1.50))];
                let bw = (w - 32.0 - 24.0) / 5.0;
                for (idx, (lbl, val)) in presets.into_iter().enumerate() {
                    let bx = x + 16.0 + idx as f32 * (bw + 6.0);
                    let br = rect(bx, y + 50.0, bx + bw, y + 82.0);
                    let active = match val {
                        None => g.config.scale_auto,
                        Some(v) => !g.config.scale_auto && (g.config.notch_scale - v).abs() < 0.03,
                    };
                    fill_rounded(dc, br, 8.0, if active { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.06) });
                    draw_text_aligned(dc, &r.f_bold, lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: bw, h: 32.0, action: SettingsAction::SetScalePreset(val), slider: None });
                }
                draw_row_divider(dc, x, y + 92.0, w);

                let ep_y = y + 98.0;
                draw_text_aligned(dc, &r.f_body, "Expanded Notch Size Preset", rect(x + 16.0, ep_y + 6.0, x + w - 16.0, ep_y + 26.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &r.f_small, "Choose the default opened panel dimensions (overridden if custom width/height is set below).", rect(x + 16.0, ep_y + 25.0, x + w - 16.0, ep_y + 42.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let ep_w = (w - 32.0 - 12.0) / 3.0;
                for (idx, preset) in ExpandedSizePreset::all().into_iter().enumerate() {
                    let bx = x + 16.0 + idx as f32 * (ep_w + 6.0);
                    let br = rect(bx, ep_y + 46.0, bx + ep_w, ep_y + 78.0);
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
                    g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: ep_w, h: 32.0, action: SettingsAction::SetExpandedSizePreset(preset), slider: None });
                }
                y += sc_h + CARD_GAP;

                draw_settings_card(
                    dc,
                    r,
                    g,
                    x,
                    y,
                    w,
                    cy_base,
                    &[
                        CardRow::Slider {
                            id: "app_width_scale",
                            title: "Notch Width Factor",
                            subtitle: "Fine-tune the horizontal width of the closed Notch pill.",
                            ratio: ((g.config.notch_width_scale - 0.85) / (1.25 - 0.85)).clamp(0.0, 1.0),
                            val_label: format!("{}%", (g.config.notch_width_scale * 100.0).round() as i32),
                            kind: SliderKind::WidthScale,
                        },
                        CardRow::Slider {
                            id: "app_expanded_width",
                            title: "Custom Expanded Width Override",
                            subtitle: "Set a manual pixel width for the opened Notch, or drag left for Auto preset.",
                            ratio: if g.config.expanded_width_override < 420.0 { 0.0 } else { ((g.config.expanded_width_override - 440.0) / (880.0 - 440.0)).clamp(0.0, 1.0) },
                            val_label: if g.config.expanded_width_override < 420.0 { "Auto".into() } else { format!("{}px", g.config.expanded_width_override.round() as i32) },
                            kind: SliderKind::ExpandedWidthOverride,
                        },
                        CardRow::Slider {
                            id: "app_expanded_height",
                            title: "Custom Expanded Height Override",
                            subtitle: "Set a manual pixel height for the opened Notch, or drag left for Auto preset.",
                            ratio: if g.config.expanded_height_override < 180.0 { 0.0 } else { ((g.config.expanded_height_override - 220.0) / (460.0 - 220.0)).clamp(0.0, 1.0) },
                            val_label: if g.config.expanded_height_override < 180.0 { "Auto".into() } else { format!("{}px", g.config.expanded_height_override.round() as i32) },
                            kind: SliderKind::ExpandedHeightOverride,
                        },
                        CardRow::Slider {
                            id: "app_corner_roundness",
                            title: "Outer Corner Roundness",
                            subtitle: "Manually adjust how rounded the Notch outer corners appear.",
                            ratio: ((g.config.corner_roundness - 0.65) / (1.35 - 0.65)).clamp(0.0, 1.0),
                            val_label: format!("{}%", (g.config.corner_roundness * 100.0).round() as i32),
                            kind: SliderKind::CornerRoundness,
                        },
                        CardRow::Slider {
                            id: "app_top_offset",
                            title: "Top Bezel Gap Offset",
                            subtitle: "Control how far the floating Dynamic Island sits below the top screen edge.",
                            ratio: (g.config.top_offset_px / 24.0).clamp(0.0, 1.0),
                            val_label: format!("{}px", g.config.top_offset_px.round() as i32),
                            kind: SliderKind::TopOffsetPx,
                        },
                        CardRow::Slider {
                            id: "app_specular_rim",
                            title: "Specular Rim Highlight Intensity",
                            subtitle: "Adjust the subtle top-edge light rim on the OLED shell.",
                            ratio: (g.config.specular_rim_intensity / 2.0).clamp(0.0, 1.0),
                            val_label: format!("{}%", (g.config.specular_rim_intensity * 100.0).round() as i32),
                            kind: SliderKind::SpecularRim,
                        },
                        CardRow::Slider {
                            id: "app_ambient_glow",
                            title: "Ambient Glow Strength",
                            subtitle: "Scale the overall softness of accent and media ambient glows.",
                            ratio: (g.config.ambient_glow_strength / 1.50).clamp(0.0, 1.0),
                            val_label: format!("{}%", (g.config.ambient_glow_strength * 100.0).round() as i32),
                            kind: SliderKind::AmbientGlow,
                        },
                        CardRow::Button {
                            id: "app_reset_preset",
                            title: "Reset Dimensions & Corners to Preset",
                            subtitle: "Restore scale, dimensions, corner roundness, and rim sliders to preset defaults.",
                            btn_label: "Reset to Preset".into(),
                            action: SettingsAction::ResetAppearanceTuningToPreset,
                        },
                    ],
                )
            },
        );
    }

    y
}

pub(super) unsafe fn draw_motion_and_feel(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
    cy_base: f32,
) -> f32 {
    y = draw_live_notch_preview_card(dc, r, g, x, y, w, cy_base, "mot_live_preview");

    // 1. Motion Presets & Live Spring Preview
    y = draw_card_header(dc, r, x, y, w, "Motion Presets & Live Spring Preview");
    let mp_h = 148.0_f32;
    let mp_box = rect(x, y, x + w, y + mp_h);
    draw_card_box(dc, mp_box);
    g.record_anchor("mot_preset", y - cy_base, mp_h);
    draw_card_highlight_if_active(dc, g, "mot_preset", mp_box, 14.0);

    draw_text_aligned(dc, &r.f_body, "Motion Physics Preset", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Pick Fluid iOS, Snappy, Silky, or instant Reduced Motion across all Notch animations.", rect(x + 16.0, y + 29.0, x + w - 16.0, y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let mw4 = (w - 32.0 - 18.0) / 4.0;
    for (idx, mp) in MotionPreset::all().into_iter().enumerate() {
        let bx = x + 16.0 + idx as f32 * (mw4 + 6.0);
        let br = rect(bx, y + 50.0, bx + mw4, y + 82.0);
        let sel = g.config.motion_preset == mp;
        fill_rounded(dc, br, 8.0, if sel { rgba(236, 72, 153, 0.86) } else { rgba(255, 255, 255, 0.06) });
        draw_text_aligned(dc, &r.f_bold, mp.label(), br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: mw4, h: 32.0, action: SettingsAction::SetMotionPreset(mp), slider: None });
    }
    let bar_r = rect(x + 16.0, y + 90.0, x + w - 16.0, y + 136.0);
    fill_rounded(dc, bar_r, 12.0, rgba(0, 0, 0, 1.0));
    let rail_y = (bar_r.top + bar_r.bottom) * 0.5;
    fill_rounded(dc, rect(bar_r.left + 16.0, rail_y - 2.0, bar_r.right - 16.0, rail_y + 2.0), 2.0, rgba(255, 255, 255, 0.08));
    let sp_val = g.motion_preview_spring.value;
    let pill_w = 54.0 + 36.0 * sp_val.clamp(0.0, 1.15);
    let travel_w = ((bar_r.right - bar_r.left) - 32.0 - 92.0).max(40.0);
    let pill_x = (bar_r.left + 16.0 + travel_w * sp_val).clamp(bar_r.left + 8.0, bar_r.right - pill_w - 8.0);
    let pill_r = rect(pill_x, rail_y - 11.0, pill_x + pill_w, rail_y + 11.0);
    let pill_col = match g.config.motion_preset {
        MotionPreset::FluidIos => rgba(99, 102, 241, 0.94),
        MotionPreset::Snappy => rgba(255, 55, 95, 0.92),
        MotionPreset::Silky => rgba(56, 189, 248, 0.90),
        MotionPreset::ReducedMotion => rgba(161, 161, 175, 0.82),
    };
    fill_rounded(dc, pill_r, 11.0, pill_col);
    let preset_desc = match g.config.motion_preset {
        MotionPreset::FluidIos => "Fluid · Elastic iOS",
        MotionPreset::Snappy => "Snappy · Crisp",
        MotionPreset::Silky => "Silky · Gentle",
        MotionPreset::ReducedMotion => "Reduced · Instant",
    };
    draw_text_aligned(dc, &r.f_small, preset_desc, rect(bar_r.left + 16.0, bar_r.top + 2.0, bar_r.right - 14.0, bar_r.top + 20.0), rgba(168, 176, 198, 0.86), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
    g.hit_boxes.push(HitBox { x: bar_r.left, y: bar_r.top, w: bar_r.right - bar_r.left, h: 46.0, action: SettingsAction::SetMotionPreset(g.config.motion_preset), slider: None });
    y += mp_h + CARD_GAP;

    // 1b. Notch Expansion Style
    let ex_h = 94.0_f32;
    let ex_box = rect(x, y, x + w, y + ex_h);
    draw_card_box(dc, ex_box);
    g.record_anchor("mot_expansion_style", y - cy_base, ex_h);
    draw_card_highlight_if_active(dc, g, "mot_expansion_style", ex_box, 14.0);
    draw_text_aligned(dc, &r.f_body, "Notch Expansion Style", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Choose Elastic Stretch morphing, a Vertical Drop curtain, or Calm Fade Scale.", rect(x + 16.0, y + 29.0, x + w - 16.0, y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let es_w = (w - 32.0 - 12.0) / 3.0;
    for (ei, &es) in config::NotchExpansionStyle::ALL.iter().enumerate() {
        let bx = x + 16.0 + ei as f32 * (es_w + 6.0);
        let br = rect(bx, y + 50.0, bx + es_w, y + 80.0);
        let sel = g.config.notch_expansion_style == es;
        fill_rounded(dc, br, 8.0, if sel { rgba(236, 72, 153, 0.86) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, es.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: es_w, h: 30.0, action: SettingsAction::SetNotchExpansionStyle(es), slider: None });
    }
    y += ex_h + CARD_GAP;

    // 2. Animation Speed & Interactive Feel
    y = draw_card_header(dc, r, x, y, w, "Animation Speed & Interactive Feel");
    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Slider {
                id: "mot_speed_scale",
                title: "Overall Animation Speed",
                subtitle: "Make all Notch opening, closing, and morph springs faster or calmer.",
                ratio: ((g.config.spring_speed_scale - 0.50) / (2.00 - 0.50)).clamp(0.0, 1.0),
                val_label: format!("{:.2}x", g.config.spring_speed_scale),
                kind: SliderKind::SpringSpeedScale,
            },
            CardRow::Toggle {
                id: "mot_bouncy",
                title: "Bouncy Spring Overshoot & Elastic Pull",
                subtitle: "Allow gentle spring bounce and elastic cursor edge-pull on main and side islands.",
                on: g.config.bouncy_animations_enabled,
                action: SettingsAction::ToggleBouncyAnimations,
            },
            CardRow::Toggle {
                id: "mot_tab_icons",
                title: "Animated Dock Tab Micro-Icons",
                subtitle: "Subtly animate active icons in the bottom navigation dock.",
                on: g.config.animated_tab_icons_enabled,
                action: SettingsAction::ToggleAnimatedTabIcons,
            },
            CardRow::Toggle {
                id: "mot_magnetic_buttons",
                title: "Magnetic Hover Attraction on Buttons",
                subtitle: "Let action buttons subtly lean toward your cursor on hover.",
                on: g.config.magnetic_hover_buttons_enabled,
                action: SettingsAction::ToggleMagneticHoverButtons,
            },
            CardRow::Toggle {
                id: "mot_gooey_merge",
                title: "Gooey Liquid Merge for Sub-Notch Pills",
                subtitle: "Smoothly bridge detached toast and media pills with an organic neck curve.",
                on: g.config.gooey_liquid_merge_enabled,
                action: SettingsAction::ToggleGooeyLiquidMerge,
            },
        ],
    );

    // 3. Collapsible Drawer: Advanced Physics Tuning (collapsed by default)
    let (ny, phys_visible) = draw_collapsible_drawer(
        dc,
        r,
        g,
        x,
        y,
        w,
        AdvancedDrawerId::PhysicsTuning,
        "Advanced Physics Tuning",
        "Raw spring damping, dock morph speed, magnetic pull strength, snap distance, and ripple amplitude.",
        "mot_damping",
        cy_base,
    );
    y = ny;
    if phys_visible {
        y = draw_animated_drawer_body(
            dc,
            r,
            g,
            x,
            y,
            w,
            cy_base,
            AdvancedDrawerId::PhysicsTuning,
            |dc, r, g, x, y, w, cy_base| {
                draw_settings_card(
                    dc,
                    r,
                    g,
                    x,
                    y,
                    w,
                    cy_base,
                    &[
                        CardRow::Slider {
                            id: "mot_damping",
                            title: "Spring Damping Multiplier",
                            subtitle: "Higher values reduce spring oscillation; lower values feel bouncier.",
                            ratio: ((g.config.spring_damping_scale - 0.75) / (1.35 - 0.75)).clamp(0.0, 1.0),
                            val_label: format!("{:.2}x", g.config.spring_damping_scale),
                            kind: SliderKind::SpringDampingScale,
                        },
                        CardRow::Slider {
                            id: "mot_dock_speed",
                            title: "Dock Hover Reveal Speed",
                            subtitle: "Control how quickly the bottom pagination dots morph into the icon dock.",
                            ratio: ((g.config.dock_reveal_speed - 0.50) / (2.50 - 0.50)).clamp(0.0, 1.0),
                            val_label: format!("{:.2}x", g.config.dock_reveal_speed),
                            kind: SliderKind::DockRevealSpeed,
                        },
                        CardRow::Slider {
                            id: "mot_mag_pull",
                            title: "Magnetic Edge Pull Strength",
                            subtitle: "Control how strongly the Notch perimeter stretches toward your cursor.",
                            ratio: (g.config.magnetic_edge_pull_strength / 2.50).clamp(0.0, 1.0),
                            val_label: format!("{}%", (g.config.magnetic_edge_pull_strength * 100.0).round() as i32),
                            kind: SliderKind::MagneticPullStrength,
                        },
                        CardRow::Slider {
                            id: "mot_snap_break",
                            title: "Elastic Snap-Break Distance",
                            subtitle: "Distance in pixels before a stretched Notch edge snaps back cleanly.",
                            ratio: ((g.config.snap_break_distance_px - 10.0) / (100.0 - 10.0)).clamp(0.0, 1.0),
                            val_label: format!("{}px", g.config.snap_break_distance_px.round() as i32),
                            kind: SliderKind::SnapBreakDistance,
                        },
                        CardRow::Slider {
                            id: "mot_ripple",
                            title: "Droplet & Ripple Intensity",
                            subtitle: "Adjust the elastic ripple amplitude when dropping files or switching displays.",
                            ratio: (g.config.droplet_ripple_intensity / 2.00).clamp(0.0, 1.0),
                            val_label: format!("{}%", (g.config.droplet_ripple_intensity * 100.0).round() as i32),
                            kind: SliderKind::DropletRippleIntensity,
                        },
                        CardRow::Button {
                            id: "mot_reset_preset",
                            title: "Reset Physics to Preset",
                            subtitle: "Restore all damping, pull, speed, and ripple tuning sliders to preset defaults.",
                            btn_label: "Reset to Preset".into(),
                            action: SettingsAction::ResetMotionTuningToPreset,
                        },
                    ],
                )
            },
        );
    }

    y
}
