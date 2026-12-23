use super::*;

pub(super) unsafe fn draw_productivity(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
    cy_base: f32,
) -> f32 {
    let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;

    // ── Group 1: Shelf, Clipboard & Quick OCR ──────────────────────────────
    y = draw_card_header(dc, r, x, y, w, "Shelf & Clipboard · Live Preview");
    let prev_h = 160.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + prev_h));
    let half_w = (w - 34.0) * 0.5;

    let left_r = rect(x + 12.0, y + 12.0, x + 12.0 + half_w, y + prev_h - 12.0);
    fill_rounded(dc, left_r, 12.0, rgba(0, 0, 0, 1.0));
    draw_text_aligned(dc, &r.f_bold, "Floating Basket (Jiggle Drag)", rect(left_r.left + 10.0, left_r.top + 6.0, left_r.right - 10.0, left_r.top + 24.0), rgba(226, 232, 240, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let body_top = left_r.top + 28.0;
    let cap_top = left_r.bottom - 24.0;
    let bk_r = rect(left_r.right - 114.0, body_top, left_r.right - 12.0, (cap_top - 6.0).max(body_top + 48.0));
    let jiggle_x = (anim_s * 5.2).sin() * 6.0;
    let chip_mid_y = (body_top + bk_r.bottom) * 0.5;
    let chip_l = (left_r.left + 14.0 + jiggle_x).max(left_r.left + 8.0);
    let chip_r = (chip_l + 68.0).min(bk_r.left - 8.0);
    let file_chip = rect(chip_l, chip_mid_y - 13.0, chip_r.max(chip_l + 44.0), chip_mid_y + 13.0);
    fill_rounded(dc, file_chip, 8.0, rgba(28, 30, 40, 1.0));
    draw_text_aligned(dc, &r.f_small, "photo.png", file_chip, rgba(186, 230, 253, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    fill_rounded(dc, bk_r, 12.0, rgba(12, 12, 15, 1.0));
    stroke_rounded(dc, bk_r, 12.0, rgba(255, 255, 255, 0.16), 1.0);
    let active_tile = ((anim_s * 1.1) as usize) % 4;
    let tile_lbls = ["Drop", "Studio", "Phone", "AI"];
    let tile_cols = [rgba(56, 189, 248, 0.30), rgba(129, 140, 248, 0.30), rgba(52, 211, 153, 0.30), rgba(192, 132, 252, 0.30)];
    let mtw = (bk_r.right - bk_r.left - 14.0) * 0.5;
    let mth = (bk_r.bottom - bk_r.top - 14.0) * 0.5;
    for ti in 0..4usize {
        let tc = (ti % 2) as f32;
        let tr_row = (ti / 2) as f32;
        let tr = rect(bk_r.left + 5.0 + tc * (mtw + 4.0), bk_r.top + 5.0 + tr_row * (mth + 4.0), bk_r.left + 5.0 + tc * (mtw + 4.0) + mtw, bk_r.top + 5.0 + tr_row * (mth + 4.0) + mth);
        fill_rounded(dc, tr, 6.0, if ti == active_tile { tile_cols[ti] } else { rgba(24, 24, 28, 1.0) });
        draw_text_aligned(dc, &r.f_small, tile_lbls[ti], tr, rgba(244, 244, 248, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    }
    draw_text_aligned(dc, &r.f_small, "Shake dragged files for Basket · Space to Quick Look", rect(left_r.left + 10.0, cap_top, left_r.right - 10.0, left_r.bottom - 6.0), rgba(148, 163, 184, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);

    let right_r = rect(left_r.right + 10.0, y + 12.0, x + w - 12.0, y + prev_h - 12.0);
    fill_rounded(dc, right_r, 12.0, rgba(0, 0, 0, 1.0));
    draw_text_aligned(dc, &r.f_bold, "Smart Shelf, Phone Files & Clipboard", rect(right_r.left + 10.0, right_r.top + 6.0, right_r.right - 10.0, right_r.top + 24.0), rgba(226, 232, 240, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let pin_r = rect(right_r.left + 12.0, right_r.top + 34.0, right_r.right - 12.0, right_r.top + 64.0);
    fill_rounded(dc, pin_r, 9.0, rgba(20, 20, 24, 1.0));
    draw_text_aligned(dc, &r.f_small, "📌  invoice.pdf · Quick Look Shared-Element Zoom", rect(pin_r.left + 10.0, pin_r.top, pin_r.right - 10.0, pin_r.bottom), rgba(244, 244, 248, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let clip_r = rect(right_r.left + 12.0, right_r.top + 72.0, right_r.right - 12.0, right_r.top + 102.0);
    fill_rounded(dc, clip_r, 9.0, rgba(22, 24, 30, 1.0));
    fill_rounded(dc, rect(clip_r.left + 8.0, clip_r.top + 7.0, clip_r.left + 24.0, clip_r.bottom - 7.0), 4.0, rgba(99, 102, 241, if g.config.clipboard_history_enabled { 1.0 } else { 0.35 }));
    let clip_txt = if g.config.clipboard_history_enabled { "#6366F1 · Smart Color & Math" } else { "Clipboard Monitoring Paused" };
    draw_text_aligned(dc, &r.f_small, clip_txt, rect(clip_r.left + 32.0, clip_r.top, clip_r.right - 8.0, clip_r.bottom), rgba(186, 200, 224, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let clean_cap = if g.config.shelf_auto_clean_mins == 0 { "Auto-Clean: Off · Pinned always kept".to_string() } else { format!("Auto-Clean: {}m · Pinned protected", g.config.shelf_auto_clean_mins) };
    draw_text_aligned(dc, &r.f_small, &clean_cap, rect(right_r.left + 12.0, right_r.bottom - 22.0, right_r.right - 12.0, right_r.bottom - 4.0), rgba(148, 163, 184, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    y += prev_h + CARD_GAP;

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
                id: "prod_clip_history",
                title: "Monitor Windows Clipboard History",
                subtitle: "Capture copied text, colors, math, links, and images for quick pasting.",
                on: g.config.clipboard_history_enabled,
                action: SettingsAction::ToggleClipboardHistory,
            },
            CardRow::Toggle {
                id: "prod_clip_pw",
                title: "Ignore Password Managers & Private Copies",
                subtitle: "Automatically skip sensitive passwords from Bitwarden, 1Password, and browsers.",
                on: g.config.clipboard_ignore_passwords,
                action: SettingsAction::ToggleClipboardIgnorePasswords,
            },
            CardRow::Slider {
                id: "prod_drag_margin",
                title: "Shelf Drag-Detect Drop Margin",
                subtitle: "Adjust how generously the top screen zone detects dragged files.",
                ratio: ((g.config.drag_detect_margin_px.clamp(16, 96) as f32 - 16.0) / 80.0).clamp(0.0, 1.0),
                val_label: format!("{} px", g.config.drag_detect_margin_px.clamp(16, 96)),
                kind: SliderKind::DragDetectMargin,
            },
            CardRow::Toggle {
                id: "prod_dl_shelf",
                title: "Downloads Watcher Auto-Shelf",
                subtitle: "Automatically add newly finished browser downloads to the Shelf tray.",
                on: g.config.downloads_auto_shelf_enabled,
                action: SettingsAction::ToggleDownloadsAutoShelf,
            },
        ],
    );

    // Downloads Auto-Shelf TTL + Smart Shelf Auto-Clean + Quick OCR
    let dl_card_h = 104.0_f32;
    let dl_box = rect(x, y, x + w, y + dl_card_h);
    draw_card_box(dc, dl_box);
    g.record_anchor("prod_dl_ttl", y - cy_base, dl_card_h);
    draw_card_highlight_if_active(dc, g, "prod_dl_ttl", dl_box, 14.0);
    let dl_ttl_lbl = if g.config.downloads_auto_shelf_ttl_mins == 0 {
        "Downloads Auto-Shelf Expiry: Keep Forever".to_string()
    } else {
        format!("Downloads Auto-Shelf Expiry: {} min (Pinned protected)", g.config.downloads_auto_shelf_ttl_mins)
    };
    draw_text_aligned(dc, &r.f_body, &dl_ttl_lbl, rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Automatically remove unpinned downloaded files from Shelf after a set duration.", rect(x + 16.0, y + 30.0, x + w - 16.0, y + 48.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let dl_presets: [(&str, u32); 5] = [("Off", 0), ("2m", 2), ("5m", 5), ("15m", 15), ("60m", 60)];
    let dl_gap = 8.0_f32;
    let dl_pw = (w - 32.0 - dl_gap * 4.0) / 5.0;
    for (idx, (lbl, mins)) in dl_presets.into_iter().enumerate() {
        let bx = x + 16.0 + idx as f32 * (dl_pw + dl_gap);
        let br = rect(bx, y + 56.0, bx + dl_pw, y + 88.0);
        let active = g.config.downloads_auto_shelf_ttl_mins == mins;
        fill_rounded(dc, br, 8.0, if active { rgba(10, 132, 255, 0.88) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if active { &r.f_bold } else { &r.f_small }, lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: dl_pw, h: 32.0, action: SettingsAction::SetDownloadsAutoShelfTtl(mins), slider: None });
    }
    y += dl_card_h + CARD_GAP;

    let clean_h = 124.0_f32;
    let clean_box = rect(x, y, x + w, y + clean_h);
    draw_card_box(dc, clean_box);
    g.record_anchor("prod_shelf_clean", y - cy_base, clean_h);
    draw_card_highlight_if_active(dc, g, "prod_shelf_clean", clean_box, 14.0);
    let clean_lbl = if g.config.shelf_auto_clean_mins == 0 {
        "Smart Shelf Auto-Clean Timer: Off".to_string()
    } else {
        format!("Smart Shelf Auto-Clean Timer: Every {} min", g.config.shelf_auto_clean_mins)
    };
    draw_text_aligned(dc, &r.f_body, &clean_lbl, rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Periodically clear temporary unpinned Shelf items while keeping pinned ones safe.", rect(x + 16.0, y + 30.0, x + w - 16.0, y + 48.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let sc_presets: [(&str, u32); 4] = [("Off", 0), ("1h", 60), ("6h", 360), ("24h", 1440)];
    let pw_b = 58.0;
    for (idx, (lbl, mins)) in sc_presets.iter().enumerate() {
        let bx = x + 16.0 + idx as f32 * (pw_b + 8.0);
        let br = rect(bx, y + 54.0, bx + pw_b, y + 86.0);
        let active = g.config.shelf_auto_clean_mins == *mins;
        fill_rounded(dc, br, 8.0, if active { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.08) });
        draw_text_aligned(dc, &r.f_small, lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: pw_b, h: 32.0, action: SettingsAction::SetShelfAutoCleanMins(*mins), slider: None });
    }
    let cust_x = x + 16.0 + 4.0 * (pw_b + 8.0) + 12.0;
    let cust_box = rect(cust_x, y + 54.0, x + w - 98.0, y + 86.0);
    let cust_foc = g.focused == EditField::ShelfCleanCustom;
    fill_rounded(dc, cust_box, 7.0, rgba(12, 14, 20, 1.0));
    stroke_rounded(dc, cust_box, 7.0, if cust_foc { rgba(10, 132, 255, 0.9) } else { rgba(255, 255, 255, 0.14) }, 1.0);
    let cust_disp = if cust_foc { format!("{}|", g.shelf_clean_buf) } else { g.shelf_clean_buf.clone() };
    draw_text_aligned(dc, &r.f_mono, &cust_disp, rect(cust_box.left + 8.0, cust_box.top, cust_box.right - 8.0, cust_box.bottom), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: cust_box.left, y: cust_box.top, w: (cust_box.right - cust_box.left).max(40.0), h: 32.0, action: SettingsAction::FocusField(EditField::ShelfCleanCustom), slider: None });
    let app_r = rect(x + w - 90.0, y + 54.0, x + w - 16.0, y + 86.0);
    fill_rounded(dc, app_r, 8.0, rgba(52, 211, 153, 0.24));
    draw_text_aligned(dc, &r.f_small, "Apply", app_r, rgba(167, 243, 208, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: app_r.left, y: app_r.top, w: 74.0, h: 32.0, action: SettingsAction::ApplyShelfCleanCustom, slider: None });
    draw_text_aligned(dc, &r.f_small, "Examples: 45m, 2h, or raw minutes (e.g. 90). Hover any Shelf item to Pin/Unpin.", rect(x + 16.0, y + 94.0, x + w - 16.0, y + 116.0), rgba(148, 154, 174, 0.90), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    y += clean_h + CARD_GAP;

    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Button {
                id: "prod_ocr_lang",
                title: "Screen Region OCR Language",
                subtitle: "Choose Auto, English, or Arabic recognition for screen text capture.",
                btn_label: g.config.ocr_language.label().to_string(),
                action: SettingsAction::CycleOcrLanguage,
            },
            CardRow::Toggle {
                id: "prod_ocr_vision",
                title: "Use Gemini Vision for Screen OCR",
                subtitle: "Send OCR captures to Gemini Vision for high-accuracy Arabic and layout parsing.",
                on: g.config.ocr_use_gemini_vision,
                action: SettingsAction::ToggleOcrGeminiVision,
            },
            CardRow::Toggle {
                id: "prod_ocr_fallback",
                title: "Auto Vision Fallback When Offline OCR Fails",
                subtitle: "Fall back to Gemini Vision automatically if Windows offline OCR returns empty.",
                on: g.config.ocr_vision_fallback,
                action: SettingsAction::ToggleOcrVisionFallback,
            },
        ],
    );

    // ── Group 2: Focus & Ambient Sound Mixer ───────────────────────────────
    y = draw_card_header(dc, r, x, y, w, "Focus & Ambient Sound Mixer");
    let foc_h = 200.0_f32;
    let foc_box = rect(x, y, x + w, y + foc_h);
    draw_card_box(dc, foc_box);
    g.record_anchor("prod_focus_sounds", y - cy_base, 114.0);
    g.record_anchor("prod_focus_custom", y + 116.0 - cy_base, 84.0);
    draw_card_highlight_if_active(dc, g, "prod_focus_sounds", rect(x + 2.0, y + 2.0, x + w - 2.0, y + 114.0), 12.0);
    draw_card_highlight_if_active(dc, g, "prod_focus_custom", rect(x + 2.0, y + 116.0, x + w - 2.0, y + foc_h - 2.0), 12.0);

    draw_text_aligned(dc, &r.f_body, "Ambient Focus Sound Preset", rect(x + 16.0, y + 8.0, x + w - 16.0, y + 28.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Pick a looping rain, cafe, fireplace, or brown-noise soundscape for Focus sessions.", rect(x + 16.0, y + 27.0, x + w - 16.0, y + 44.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    for (idx, fp) in FocusSoundKind::ALL.iter().enumerate() {
        let (row, col, cols) = if idx < 5 { (0usize, idx, 5usize) } else { (1usize, idx - 5, 4usize) };
        let fw = (w - 32.0 - 5.0 * (cols as f32 - 1.0)) / cols as f32;
        let bx = x + 16.0 + col as f32 * (fw + 5.0);
        let by = y + 48.0 + row as f32 * 32.0;
        let br = rect(bx, by, bx + fw, by + 27.0);
        let sel = !g.config.focus_custom_audio_enabled && g.config.focus_sound_preset == *fp;
        fill_rounded(dc, br, 8.0, if sel { rgba(50, 215, 75, 0.75) } else { rgba(255, 255, 255, 0.06) });
        draw_text_aligned(dc, &r.f_small, fp.label(), br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: fw, h: 27.0, action: SettingsAction::SetFocusPreset(*fp), slider: None });
    }
    draw_row_divider(dc, x, y + 116.0, w);
    let cust_fname = if g.config.focus_custom_audio_path.trim().is_empty() {
        "No custom audio file selected (.wav / .mp3 / .ogg)".to_string()
    } else {
        std::path::Path::new(&g.config.focus_custom_audio_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Custom Track")
            .to_string()
    };
    draw_text_aligned(dc, &r.f_body, &format!("Custom Loop: {cust_fname}"), rect(x + 16.0, y + 124.0, x + w - 154.0, y + 144.0), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Supports 48kHz seamless equal-power looping WAV, MP3, M4A, or FLAC files.", rect(x + 16.0, y + 144.0, x + w - 154.0, y + 164.0), rgba(148, 154, 174, 0.90), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let pick_r = rect(x + w - 138.0, y + 128.0, x + w - 16.0, y + 158.0);
    fill_rounded(dc, pick_r, 8.0, rgba(255, 255, 255, 0.11));
    draw_text_aligned(dc, &r.f_small, "Pick Audio...", pick_r, rgba(255, 255, 255, 0.98), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: pick_r.left, y: pick_r.top, w: 122.0, h: 30.0, action: SettingsAction::PickFocusAudioFile, slider: None });
    if !g.config.focus_custom_audio_path.trim().is_empty() {
        let on = g.config.focus_custom_audio_enabled;
        let sw_x = x + w - 130.0;
        let sw_y = y + 166.0;
        draw_text_aligned(dc, &r.f_small, "Use Custom Track", rect(x + 16.0, sw_y, sw_x - 10.0, sw_y + 24.0), rgba(212, 214, 224, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        fill_rounded(dc, rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0), 12.0, if on { rgba(52, 199, 89, 1.0) } else { rgba(58, 61, 74, 1.0) });
        let knob_x = if on { sw_x + 20.0 } else { sw_x + 2.0 };
        fill_rounded(dc, rect(knob_x, sw_y + 2.0, knob_x + 20.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
        g.hit_boxes.push(HitBox { x: sw_x - 4.0, y: sw_y - 2.0, w: 50.0, h: 28.0, action: SettingsAction::ToggleFocusCustomAudio, slider: None });
        let clr_r = rect(x + w - 80.0, sw_y - 1.0, x + w - 16.0, sw_y + 25.0);
        fill_rounded(dc, clr_r, 7.0, rgba(239, 68, 68, 0.25));
        draw_text_aligned(dc, &r.f_small, "Clear", clr_r, rgba(254, 202, 202, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: clr_r.left, y: clr_r.top, w: 64.0, h: 26.0, action: SettingsAction::ClearFocusAudioFile, slider: None });
    }
    y += foc_h + CARD_GAP;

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
                id: "prod_focus_dnd",
                title: "Sync Deep Focus DND to Phone",
                subtitle: "Automatically enable Do Not Disturb on your paired Android phone during Focus.",
                on: g.config.focus_deep_sync_dnd,
                action: SettingsAction::ToggleFocusDeepSyncDnd,
            },
            CardRow::Toggle {
                id: "prod_focus_mute_notif",
                title: "Auto Quiet Notifications During Focus",
                subtitle: "Silence Nens notification banners & enable Windows toast quiet mode while Focus runs.",
                on: g.config.focus_mute_notifications,
                action: SettingsAction::ToggleFocusMuteNotifications,
            },
            CardRow::Toggle {
                id: "prod_focus_distraction_guard",
                title: "Focus Distraction Guard",
                subtitle: "Show a gentle OLED nudge if a distracting app or site stays focused over 3s.",
                on: g.config.focus_distraction_guard_enabled,
                action: SettingsAction::ToggleFocusDistractionGuard,
            },
        ],
    );

    // Focus Distraction Guard Keywords
    let fg_cols = 3usize;
    let fg_chips = g.config.focus_distraction_keywords.len();
    let fg_rows = if fg_chips == 0 { 1 } else { fg_chips.div_ceil(fg_cols) };
    let fg_card_h = 104.0 + fg_rows as f32 * 34.0;
    let fg_r = rect(x, y, x + w, y + fg_card_h);
    draw_card_box(dc, fg_r);
    g.record_anchor("prod_focus_distraction_keywords", y - cy_base, fg_card_h);
    draw_card_highlight_if_active(dc, g, "prod_focus_distraction_keywords", fg_r, 14.0);

    draw_text_aligned(dc, &r.f_body, "Distracting App / Site Keywords", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Matched case-insensitively against active process names and window titles during Focus.", rect(x + 16.0, y + 30.0, x + w - 16.0, y + 48.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let fg_inp_w = (w - 134.0).max(120.0);
    let fg_inp_r = rect(x + 16.0, y + 54.0, x + 16.0 + fg_inp_w, y + 88.0);
    let fg_inp_foc = g.focused == EditField::FocusGuardKeywordInput;
    fill_rounded(dc, fg_inp_r, 8.0, rgba(10, 10, 13, 1.0));
    stroke_rounded(dc, fg_inp_r, 8.0, if fg_inp_foc { rgba(56, 189, 248, 0.90) } else { rgba(255, 255, 255, 0.10) }, if fg_inp_foc { 1.4 } else { 1.0 });
    let fg_inp_txt = if g.focus_guard_input_buf.is_empty() { "Add keyword (e.g. youtube, reddit, discord)" } else { g.focus_guard_input_buf.as_str() };
    draw_text_aligned(dc, &r.f_small, fg_inp_txt, rect(fg_inp_r.left + 10.0, fg_inp_r.top, fg_inp_r.right - 10.0, fg_inp_r.bottom), if g.focus_guard_input_buf.is_empty() { rgba(130, 136, 154, 0.80) } else { rgba(244, 244, 248, 0.96) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: fg_inp_r.left, y: fg_inp_r.top, w: fg_inp_r.right - fg_inp_r.left, h: 34.0, action: SettingsAction::FocusField(EditField::FocusGuardKeywordInput), slider: None });
    let fg_add_r = rect(fg_inp_r.right + 10.0, y + 54.0, x + w - 16.0, y + 88.0);
    fill_rounded(dc, fg_add_r, 8.0, rgba(10, 132, 255, 0.88));
    draw_text_aligned(dc, &r.f_bold, "Add Keyword", fg_add_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: fg_add_r.left, y: fg_add_r.top, w: fg_add_r.right - fg_add_r.left, h: 34.0, action: SettingsAction::AddFocusGuardKeyword, slider: None });
    let fg_chips_y = y + 98.0;
    if g.config.focus_distraction_keywords.is_empty() {
        draw_text_aligned(dc, &r.f_small, "No distraction keywords configured.", rect(x + 16.0, fg_chips_y, x + w - 16.0, fg_chips_y + 28.0), rgba(148, 163, 184, 0.82), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    } else {
        let chip_gap = 8.0_f32;
        let chip_w = ((w - 32.0 - chip_gap * (fg_cols as f32 - 1.0)) / fg_cols as f32).max(80.0);
        for idx in 0..g.config.focus_distraction_keywords.len() {
            let row = idx / fg_cols;
            let col = idx % fg_cols;
            let cx0 = x + 16.0 + col as f32 * (chip_w + chip_gap);
            let cy0 = fg_chips_y + row as f32 * 34.0;
            let cr = rect(cx0, cy0, cx0 + chip_w, cy0 + 28.0);
            fill_rounded(dc, cr, 8.0, rgba(26, 26, 30, 1.0));
            stroke_rounded(dc, cr, 8.0, rgba(255, 255, 255, 0.12), 1.0);
            draw_text_aligned(dc, &r.f_small, &format!("×  {}", g.config.focus_distraction_keywords[idx]), cr, rgba(244, 244, 248, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: cr.left, y: cr.top, w: chip_w, h: 28.0, action: SettingsAction::RemoveFocusGuardKeyword(idx), slider: None });
        }
    }
    y += fg_card_h + CARD_GAP;

    // ── Group 3: Screen & Video Recorder ────────────────────────────────────
    y = draw_card_header(dc, r, x, y, w, "Screen & Video Recorder · Live Preview");
    let rec_prev_h = 128.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + rec_prev_h));
    let stage_r = rect(x + 12.0, y + 12.0, x + w - 12.0, y + 82.0);
    fill_rounded(dc, stage_r, 12.0, rgba(10, 10, 13, 1.0));
    let scx = (stage_r.left + stage_r.right) * 0.5;
    let pill_top = stage_r.top + 16.0;
    let pill_bot = pill_top + 32.0;
    let focus_r = rect(scx - 208.0, pill_top, scx - 98.0, pill_bot);
    fill_rounded(dc, focus_r, 16.0, rgba(0, 0, 0, 1.0));
    draw_text_aligned(dc, &r.f_small, "Focus  24:12", focus_r, rgba(52, 211, 153, 0.88), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    let notch_r = rect(scx - 86.0, pill_top, scx + 86.0, pill_bot);
    fill_rounded(dc, notch_r, 16.0, rgba(0, 0, 0, 1.0));
    draw_text_aligned(dc, &r.f_small, "Nens Notch", notch_r, rgba(148, 163, 184, 0.72), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    let rec_r = rect(notch_r.right + 12.0, pill_top, notch_r.right + 128.0, pill_bot);
    fill_rounded(dc, rec_r, 16.0, rgba(0, 0, 0, 1.0));
    let pulse = 0.45 + 0.55 * (anim_s * 3.4).sin().abs();
    if let Some(dot) = solid_brush(dc, rgba(239, 68, 68, pulse)) {
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(rec_r.left + 15.0, (pill_top + pill_bot) * 0.5), radiusX: 4.5, radiusY: 4.5 }, &*dot);
    }
    let secs = (anim_s as u32) % 60;
    draw_text_aligned(dc, &r.f_mono, &format!("00:{secs:02}"), rect(rec_r.left + 24.0, pill_top, rec_r.right - 38.0, pill_bot), rgba(248, 250, 252, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let audio_on = g.config.recorder.record_system_audio || g.config.recorder.record_mic_audio;
    for b in 0..4usize {
        let bh = if audio_on { 3.0 + 9.0 * ((anim_s * 6.0 + b as f32 * 1.1).sin().abs()) } else { 2.5 };
        let bx = rec_r.right - 30.0 + b as f32 * 4.5;
        let cy_b = (pill_top + pill_bot) * 0.5;
        fill_rounded(dc, rect(bx, cy_b - bh * 0.5, bx + 2.4, cy_b + bh * 0.5), 1.2, if audio_on { rgba(248, 113, 113, 0.92) } else { rgba(113, 113, 122, 0.45) });
    }
    let badges = [
        format!("Target: {}", g.config.recorder.target.label()),
        format!("{} · {} FPS · {}", g.config.recorder.resolution.short_label(), g.config.recorder.fps.value(), g.config.recorder.format.short_label()),
        if g.config.recorder_include_nens {
            "Nens Included".into()
        } else if g.config.recorder.exclude_notch {
            "Notch Excluded".into()
        } else {
            "Notch Visible".into()
        },
        if g.config.recorder.countdown_enabled { "3s Countdown".into() } else { "Instant Start".into() },
    ];
    let bw = (w - 42.0) / 4.0;
    for (bi, bl) in badges.iter().enumerate() {
        let bx = x + 12.0 + bi as f32 * (bw + 6.0);
        let br = rect(bx, y + 90.0, bx + bw, y + 116.0);
        fill_rounded(dc, br, 8.0, rgba(26, 26, 30, 1.0));
        draw_text_aligned(dc, &r.f_small, bl, br, rgba(212, 216, 228, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    }
    y += rec_prev_h + CARD_GAP;

    let out_dev_lbl = crate::widgets::audio_power::audio_device_label(g.config.recorder.audio_output_device_id.as_deref(), &g.cached_audio_outputs);
    let in_dev_lbl = crate::widgets::audio_power::audio_device_label(g.config.recorder.audio_input_device_id.as_deref(), &g.cached_audio_inputs);
    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Button {
                id: "prod_rec_target",
                title: "Default Capture Target",
                subtitle: "Record a custom screen region, full monitor, or specific window by default.",
                btn_label: g.config.recorder.target.label().to_string(),
                action: SettingsAction::CycleRecTarget,
            },
            CardRow::Button {
                id: "prod_rec_res",
                title: "Recording Resolution",
                subtitle: "Scale recordings to native monitor resolution, 1080p, or 720p.",
                btn_label: g.config.recorder.resolution.detail_label().to_string(),
                action: SettingsAction::CycleRecResolution,
            },
            CardRow::Button {
                id: "prod_rec_fps",
                title: "Recording Frame Rate (FPS)",
                subtitle: "Choose 24, 30, or 60 FPS for MP4 or GIF recordings.",
                btn_label: format!("{} FPS", g.config.recorder.fps.value()),
                action: SettingsAction::CycleRecFps,
            },
            CardRow::Button {
                id: "prod_rec_format",
                title: "Recording Output Format",
                subtitle: "Save recordings as H.264 MP4 video or animated GIF89a.",
                btn_label: g.config.recorder.format.label().to_string(),
                action: SettingsAction::CycleRecFormat,
            },
            CardRow::Button {
                id: "prod_rec_quality",
                title: "Recording Quality Preset",
                subtitle: "Balance file size and visual sharpness for MP4 recordings.",
                btn_label: g.config.recorder.quality.label().to_string(),
                action: SettingsAction::CycleRecQuality,
            },
            CardRow::Button {
                id: "prod_rec_max_dur",
                title: "Max Recording Duration",
                subtitle: "Keep recordings unlimited or automatically stop after a fixed time limit.",
                btn_label: g.config.recorder.max_duration_label().to_string(),
                action: SettingsAction::CycleRecMaxDuration,
            },
            CardRow::Toggle {
                id: "prod_rec_cursor",
                title: "Show Mouse Cursor in Capture",
                subtitle: "Include your Windows mouse pointer in recorded videos.",
                on: g.config.recorder.show_cursor,
                action: SettingsAction::ToggleRecCursor,
            },
            CardRow::Toggle {
                id: "prod_rec_sys_audio",
                title: "Record System Audio (Loopback)",
                subtitle: "Capture desktop and media audio playing through your speakers or headphones.",
                on: g.config.recorder.record_system_audio,
                action: SettingsAction::ToggleRecSysAudio,
            },
            CardRow::Button {
                id: "prod_rec_out_dev",
                title: "Audio Output Device (Loopback + Phone Audio)",
                subtitle: "Pick which playback device Nens captures for recordings and phone audio streaming.",
                btn_label: out_dev_lbl,
                action: SettingsAction::CycleRecAudioOutputDevice,
            },
            CardRow::Toggle {
                id: "prod_rec_mic_audio",
                title: "Record Microphone Audio",
                subtitle: "Mix your voice from the selected microphone into screen recordings.",
                on: g.config.recorder.record_mic_audio,
                action: SettingsAction::ToggleRecMicAudio,
            },
            CardRow::Button {
                id: "prod_rec_in_dev",
                title: "Microphone Input Device",
                subtitle: "Select which microphone Nens listens to for recordings and dictation.",
                btn_label: in_dev_lbl,
                action: SettingsAction::CycleRecAudioInputDevice,
            },
            CardRow::Toggle {
                id: "prod_rec_excl_notch",
                title: "Exclude Notch From Recording",
                subtitle: "Hide the Nens overlay from your recorded screen captures.",
                on: g.config.recorder.exclude_notch,
                action: SettingsAction::ToggleRecExcludeNotch,
            },
            CardRow::Toggle {
                id: "prod_rec_include_nens",
                title: "Include Nens in Screen Recording",
                subtitle: "Temporarily allow capturing the Notch & floating widgets while recording.",
                on: g.config.recorder_include_nens,
                action: SettingsAction::ToggleRecIncludeNens,
            },
            CardRow::Toggle {
                id: "prod_rec_countdown",
                title: "3-Second Recording Countdown",
                subtitle: "Show a 3 · 2 · 1 countdown before capture starts.",
                on: g.config.recorder.countdown_enabled,
                action: SettingsAction::ToggleRecCountdown,
            },
            CardRow::Toggle {
                id: "prod_rec_auto_shelf",
                title: "Auto-Add Recording to Shelf",
                subtitle: "Drop finished recordings straight into the Shelf for quick sharing or trimming.",
                on: g.config.recorder.auto_add_shelf,
                action: SettingsAction::ToggleRecAutoShelf,
            },
        ],
    );

    // ── Group 4: Prayer Times ───────────────────────────────────────────────
    y = draw_card_header(dc, r, x, y, w, "Prayer Times · Location & Coordinates");
    let pr_loc_h = 128.0_f32;
    let pr_loc_box = rect(x, y, x + w, y + pr_loc_h);
    draw_card_box(dc, pr_loc_box);
    g.record_anchor("prod_prayer_city", y - cy_base, pr_loc_h);
    draw_card_highlight_if_active(dc, g, "prod_prayer_city", pr_loc_box, 14.0);

    draw_text_aligned(dc, &r.f_small, "Choose an Egyptian city preset (19.5° / 17.5°) or enter custom coordinates below.", rect(x + 16.0, y + 8.0, x + w - 16.0, y + 26.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let cw = (w - 32.0 - 12.0) / 5.0;
    for (idx, preset) in EGYPT_CITY_PRESETS.iter().enumerate() {
        let short = preset.name.split(',').next().unwrap_or(preset.name);
        let bx = x + 16.0 + idx as f32 * (cw + 3.0);
        let br = rect(bx, y + 30.0, bx + cw, y + 64.0);
        let sel = g.config.prayer.city == preset.name;
        fill_rounded(dc, br, 8.0, if sel { rgba(48, 209, 88, 0.30) } else { rgba(255, 255, 255, 0.06) });
        if sel { stroke_rounded(dc, br, 8.0, rgba(48, 209, 88, 0.7), 1.0); }
        draw_text_aligned(dc, &r.f_small, short, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: bx, y: br.top, w: cw, h: 34.0, action: SettingsAction::SelectCityPreset(idx), slider: None });
    }
    draw_coord_inputs(dc, r, g, x, y + 70.0, w);
    y += pr_loc_h + CARD_GAP;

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
                id: "prod_prayer_reminders",
                title: "Prayer Arrival Reminders",
                subtitle: "Show a calm Notch banner when each daily prayer time arrives.",
                on: g.config.prayer.reminders_enabled,
                action: SettingsAction::TogglePrayerReminders,
            },
            CardRow::Toggle {
                id: "prod_prayer_chime",
                title: "Play Adhan / Soft Chime",
                subtitle: "Play a gentle audio chime when a prayer time arrives.",
                on: g.config.prayer.chime_enabled,
                action: SettingsAction::TogglePrayerChime,
            },
            CardRow::Toggle {
                id: "prod_prayer_pre10",
                title: "10-Minute Pre-Prayer Reminder",
                subtitle: "Show an advance heads-up 10 minutes before the next prayer.",
                on: g.config.prayer.pre_reminder_10m_enabled,
                action: SettingsAction::TogglePrayerPreReminder10m,
            },
            CardRow::Toggle {
                id: "prod_prayer_pause",
                title: "Pause Media at Prayer Time",
                subtitle: "Automatically pause playing music or video once when prayer time arrives.",
                on: g.config.prayer.pause_media_at_prayer,
                action: SettingsAction::TogglePrayerPauseMedia,
            },
            CardRow::Toggle {
                id: "prod_prayer_idle",
                title: "Show Next Prayer in Closed Pill",
                subtitle: "Display the upcoming prayer countdown in the idle Notch when nothing is playing.",
                on: g.config.show_prayer_in_idle_pill,
                action: SettingsAction::TogglePrayerIdlePill,
            },
            CardRow::Toggle {
                id: "pr_pre_15m",
                title: "15-Minute Pre-Adhan Countdown Pill",
                subtitle: "Show a subtle live countdown in the compact Notch during the final 15 minutes before the next prayer.",
                on: g.config.prayer_pre_countdown_enabled,
                action: SettingsAction::TogglePrayerPreCountdown,
            },
        ],
    );

    // Celestial Prayer Preview
    y = draw_card_header(dc, r, x, y, w, "Celestial Prayer Card · Live Preview");
    draw_card_box(dc, rect(x, y, x + w, y + 132.0));
    let pv_shell = rect(x + 12.0, y + 10.0, x + w - 12.0, y + 122.0);
    fill_rounded(dc, pv_shell, 16.0, rgba(0, 0, 0, 1.0));
    let pv_mid = pv_shell.left + (pv_shell.right - pv_shell.left) * 0.52;
    fill_rounded(dc, rect(pv_shell.left + 10.0, pv_shell.top + 8.0, pv_mid - 4.0, pv_shell.top + 66.0), 12.0, rgba(18, 18, 20, 1.0));
    let pa_l = pv_shell.left + 26.0;
    let pa_r = pv_mid - 20.0;
    let pa_y = pv_shell.top + 48.0;
    if let Some(br) = solid_brush(dc, rgba(52, 211, 153, 0.30)) {
        dc.DrawLine(Vector2::new(pa_l, pa_y), Vector2::new(pa_r, pa_y), &*br, 1.0, None);
    }
    if let Some(arc_br) = solid_brush(dc, rgba(52, 211, 153, 0.88)) {
        for s in 0..12usize {
            let t0 = s as f32 / 12.0;
            let t1 = (s + 1) as f32 / 12.0;
            let x0 = pa_l + (pa_r - pa_l) * t0;
            let y0 = pa_y - 24.0 * (t0 * std::f32::consts::PI).sin();
            let x1 = pa_l + (pa_r - pa_l) * t1;
            let y1 = pa_y - 24.0 * (t1 * std::f32::consts::PI).sin();
            dc.DrawLine(Vector2::new(x0, y0), Vector2::new(x1, y1), &*arc_br, 1.8, None);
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
    y += 132.0 + CARD_GAP;
    y
}

pub(super) unsafe fn draw_ai_phone_mascot(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
    cy_base: f32,
) -> f32 {
    let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
    let (cur_x, cur_y) = g.cursor_dip;

    // ── Group 1: AI & Voice ─────────────────────────────────────────────────
    y = draw_card_header(dc, r, x, y, w, "AI & Voice · Provider & Credentials");
    let prov_h = 84.0_f32;
    let prov_box = rect(x, y, x + w, y + prov_h);
    draw_card_box(dc, prov_box);
    g.record_anchor("apm_ai_provider", y - cy_base, prov_h);
    draw_card_highlight_if_active(dc, g, "apm_ai_provider", prov_box, 14.0);
    draw_text_aligned(dc, &r.f_small, "Choose Gemini Cloud or run 100% offline with Ollama or LM Studio on your PC.", rect(x + 16.0, y + 8.0, x + w - 16.0, y + 26.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let pv_gap = 8.0_f32;
    let pv_w = (w - 32.0 - pv_gap * 2.0) / 3.0;
    for (idx, prov) in AiProvider::ALL.into_iter().enumerate() {
        let bx = x + 16.0 + idx as f32 * (pv_w + pv_gap);
        let br = rect(bx, y + 34.0, bx + pv_w, y + 70.0);
        let sel = g.config.ai_provider == prov;
        fill_rounded(dc, br, 9.0, if sel { rgba(99, 102, 241, 0.90) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, prov.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: pv_w, h: 36.0, action: SettingsAction::SetAiProvider(prov), slider: None });
    }
    y += prov_h + CARD_GAP;

    if g.config.ai_provider == AiProvider::GeminiCloud {
        let cred_h = 248.0_f32;
        let cred_box = rect(x, y, x + w, y + cred_h);
        draw_card_box(dc, cred_box);
        g.record_anchor("apm_ai_creds", y - cy_base, cred_h);
        draw_card_highlight_if_active(dc, g, "apm_ai_creds", cred_box, 14.0);

        draw_text_aligned(dc, &r.f_body, "Gemini API Key (Windows DPAPI Encrypted)", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(dc, &r.f_small, "Stored locally using Windows DPAPI encryption; never logged or written to config.json.", rect(x + 16.0, y + 29.0, x + w - 16.0, y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);

        let key_focused = g.focused == EditField::ApiKey;
        let key_r = rect(x + 16.0, y + 52.0, x + w - 170.0, y + 86.0);
        fill_rounded(dc, key_r, 8.0, rgba(26, 26, 29, 1.0));
        if key_focused { stroke_rounded(dc, key_r, 8.0, rgba(10, 132, 255, 0.9), 1.2); }
        let key_disp = if g.api_key.is_empty() {
            if key_focused { "|".into() } else { "Click here to type or Paste Gemini API Key...".into() }
        } else if g.show_key || key_focused {
            if key_focused { format!("{}|", g.api_key) } else { g.api_key.clone() }
        } else {
            format!("••••••••••••{}", &g.api_key[g.api_key.len().saturating_sub(4)..])
        };
        draw_text_aligned(dc, &r.f_mono, &key_disp, rect(key_r.left + 10.0, key_r.top, key_r.right - 10.0, key_r.bottom), if g.api_key.is_empty() && !key_focused { rgba(130, 136, 154, 1.0) } else { rgba(255, 255, 255, 1.0) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
        g.hit_boxes.push(HitBox { x: key_r.left, y: key_r.top, w: key_r.right - key_r.left, h: 34.0, action: SettingsAction::FocusField(EditField::ApiKey), slider: None });
        for (bx, bw, lbl, act, bg) in [
            (x + w - 160.0, 68.0, "Paste", SettingsAction::PasteApiKey, rgba(26, 26, 29, 1.0)),
            (x + w - 84.0, 68.0, "Clear", SettingsAction::ClearApiKey, rgba(239, 68, 68, 0.22)),
        ] {
            let br = rect(bx, y + 52.0, bx + bw, y + 86.0);
            fill_rounded(dc, br, 8.0, bg);
            draw_text_aligned(dc, &r.f_small, lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: bx, y: y + 52.0, w: bw, h: 34.0, action: act, slider: None });
        }
        let rev_y = y + 92.0;
        draw_text_aligned(dc, &r.f_small, "Reveal plaintext key in editor", rect(x + 16.0, rev_y, x + w - 80.0, rev_y + 28.0), rgba(186, 194, 214, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        let sw_x = x + w - 58.0;
        fill_rounded(dc, rect(sw_x, rev_y + 2.0, sw_x + 42.0, rev_y + 26.0), 12.0, if g.show_key { rgba(52, 199, 89, 1.0) } else { rgba(58, 61, 74, 1.0) });
        let knob_x = if g.show_key { sw_x + 20.0 } else { sw_x + 2.0 };
        fill_rounded(dc, rect(knob_x, rev_y + 4.0, knob_x + 20.0, rev_y + 24.0), 10.0, rgba(255, 255, 255, 1.0));
        g.hit_boxes.push(HitBox { x: sw_x - 6.0, y: rev_y, w: 62.0, h: 28.0, action: SettingsAction::ToggleShowKey, slider: None });
        draw_row_divider(dc, x, y + 128.0, w);

        let models = g.config.effective_models();
        draw_text_aligned(dc, &r.f_body, &format!("Active Gemini Model ({} Available)", models.len()), rect(x + 16.0, y + 136.0, x + w - 160.0, y + 158.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        let ref_r = rect(x + w - 150.0, y + 134.0, x + w - 16.0, y + 156.0);
        fill_rounded(dc, ref_r, 6.0, rgba(99, 102, 241, 0.28));
        draw_text_aligned(dc, &r.f_small, if g.models_busy { "Refreshing..." } else { "↻ Refresh Models" }, ref_r, rgba(224, 224, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: ref_r.left, y: ref_r.top, w: 134.0, h: 22.0, action: SettingsAction::RefreshModels, slider: None });

        let trig_r = rect(x + 16.0, y + 164.0, x + w - 16.0, y + 196.0);
        fill_rounded(dc, trig_r, 9.0, rgba(26, 26, 29, 1.0));
        if g.ai_model_dropdown_open { stroke_rounded(dc, trig_r, 9.0, rgba(99, 102, 241, 0.90), 1.1); }
        draw_text_aligned(dc, &r.f_bold, &g.config.ai_model, rect(trig_r.left + 12.0, trig_r.top, trig_r.right - 34.0, trig_r.bottom), rgba(248, 250, 252, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(dc, &r.f_small, if g.ai_model_dropdown_open { "⌃" } else { "⌄" }, rect(trig_r.right - 30.0, trig_r.top, trig_r.right - 6.0, trig_r.bottom), rgba(165, 180, 252, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.ai_model_dropdown_rect = Some(trig_r);
        g.hit_boxes.push(HitBox { x: trig_r.left, y: trig_r.top, w: trig_r.right - trig_r.left, h: 32.0, action: SettingsAction::ToggleAiModelDropdown, slider: None });

        let cm_y = y + 206.0;
        draw_text_aligned(dc, &r.f_small, "Custom Model ID:", rect(x + 16.0, cm_y, x + 136.0, cm_y + 32.0), rgba(185, 192, 210, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        let cm_focused = g.focused == EditField::CustomModel;
        let cm_r = rect(x + 138.0, cm_y, x + w - 110.0, cm_y + 32.0);
        fill_rounded(dc, cm_r, 8.0, rgba(26, 26, 29, 1.0));
        if cm_focused { stroke_rounded(dc, cm_r, 8.0, rgba(10, 132, 255, 0.9), 1.1); }
        let cm_disp = if cm_focused { format!("{}|", g.custom_model_buf) } else if g.custom_model_buf.is_empty() { "e.g. gemini-3.5-flash-lite".into() } else { g.custom_model_buf.clone() };
        draw_text_aligned(dc, &r.f_mono, &cm_disp, rect(cm_r.left + 8.0, cm_r.top, cm_r.right - 8.0, cm_r.bottom), rgba(255, 255, 255, 0.95), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        g.hit_boxes.push(HitBox { x: cm_r.left, y: cm_r.top, w: cm_r.right - cm_r.left, h: 32.0, action: SettingsAction::FocusField(EditField::CustomModel), slider: None });
        let set_r = rect(x + w - 100.0, cm_y, x + w - 16.0, cm_y + 32.0);
        fill_rounded(dc, set_r, 8.0, rgba(10, 132, 255, 0.85));
        draw_text_aligned(dc, &r.f_small, "Use Model", set_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: set_r.left, y: set_r.top, w: 84.0, h: 32.0, action: SettingsAction::ApplyCustomModel, slider: None });
        y += cred_h + CARD_GAP;
    } else {
        let local_h = 178.0_f32;
        let local_box = rect(x, y, x + w, y + local_h);
        draw_card_box(dc, local_box);
        g.record_anchor("apm_ai_creds", y - cy_base, local_h);
        draw_card_highlight_if_active(dc, g, "apm_ai_creds", local_box, 14.0);

        draw_text_aligned(dc, &r.f_body, &format!("{} Server & Model (100% Offline)", g.config.ai_provider.label()), rect(x + 16.0, y + 10.0, x + w - 172.0, y + 32.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        let ref_r = rect(x + w - 166.0, y + 10.0, x + w - 16.0, y + 34.0);
        fill_rounded(dc, ref_r, 6.0, rgba(99, 102, 241, 0.28));
        draw_text_aligned(dc, &r.f_small, if g.local_models_busy { "Discovering..." } else { "↻ Refresh Local Models" }, ref_r, rgba(224, 224, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: ref_r.left, y: ref_r.top, w: 150.0, h: 24.0, action: SettingsAction::RefreshLocalModels, slider: None });

        draw_text_aligned(dc, &r.f_small, "Base URL:", rect(x + 16.0, y + 44.0, x + 114.0, y + 76.0), rgba(185, 192, 210, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        let url_focused = g.focused == EditField::LocalAiBaseUrl;
        let url_r = rect(x + 118.0, y + 44.0, x + w - 108.0, y + 76.0);
        fill_rounded(dc, url_r, 8.0, rgba(26, 26, 29, 1.0));
        if url_focused { stroke_rounded(dc, url_r, 8.0, rgba(10, 132, 255, 0.9), 1.1); }
        let url_disp = if url_focused { format!("{}|", g.local_ai_base_url_buf) } else if g.local_ai_base_url_buf.is_empty() { g.config.ai_provider.default_base_url().to_string() } else { g.local_ai_base_url_buf.clone() };
        draw_text_aligned(dc, &r.f_mono, &url_disp, rect(url_r.left + 10.0, url_r.top, url_r.right - 10.0, url_r.bottom), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        g.hit_boxes.push(HitBox { x: url_r.left, y: url_r.top, w: url_r.right - url_r.left, h: 32.0, action: SettingsAction::FocusField(EditField::LocalAiBaseUrl), slider: None });
        let def_r = rect(x + w - 98.0, y + 44.0, x + w - 16.0, y + 76.0);
        fill_rounded(dc, def_r, 8.0, rgba(26, 26, 29, 1.0));
        draw_text_aligned(dc, &r.f_small, "Default", def_r, rgba(203, 213, 225, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: def_r.left, y: def_r.top, w: 82.0, h: 32.0, action: SettingsAction::ResetLocalAiBaseUrl, slider: None });

        let lm_y = y + 86.0;
        draw_text_aligned(dc, &r.f_small, "Local Model:", rect(x + 16.0, lm_y, x + 114.0, lm_y + 32.0), rgba(185, 192, 210, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        let lm_focused = g.focused == EditField::LocalAiModel;
        let lm_r = rect(x + 118.0, lm_y, x + w - 108.0, lm_y + 32.0);
        fill_rounded(dc, lm_r, 8.0, rgba(26, 26, 29, 1.0));
        if lm_focused { stroke_rounded(dc, lm_r, 8.0, rgba(10, 132, 255, 0.9), 1.1); }
        let lm_disp = if lm_focused { format!("{}|", g.local_ai_model_buf) } else if g.local_ai_model_buf.is_empty() { "e.g. llama3.2:latest".into() } else { g.local_ai_model_buf.clone() };
        draw_text_aligned(dc, &r.f_mono, &lm_disp, rect(lm_r.left + 10.0, lm_r.top, lm_r.right - 10.0, lm_r.bottom), if g.local_ai_model_buf.is_empty() && !lm_focused { rgba(130, 136, 154, 1.0) } else { rgba(244, 244, 248, 0.96) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
        g.hit_boxes.push(HitBox { x: lm_r.left, y: lm_r.top, w: lm_r.right - lm_r.left, h: 32.0, action: SettingsAction::FocusField(EditField::LocalAiModel), slider: None });
        let use_r = rect(x + w - 98.0, lm_y, x + w - 16.0, lm_y + 32.0);
        fill_rounded(dc, use_r, 8.0, rgba(10, 132, 255, 0.85));
        draw_text_aligned(dc, &r.f_small, "Use Model", use_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: use_r.left, y: use_r.top, w: 82.0, h: 32.0, action: SettingsAction::ApplyLocalAiModel, slider: None });

        let chips_y = y + 130.0;
        draw_row_divider(dc, x, chips_y - 6.0, w);
        if g.local_ai_models.is_empty() {
            draw_text_aligned(dc, &r.f_small, "Click '↻ Refresh Local Models' to discover running Ollama or LM Studio models.", rect(x + 16.0, chips_y, x + w - 16.0, chips_y + 34.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        } else {
            let mut cx = x + 16.0;
            for m_name in g.local_ai_models.clone() {
                let cw = (m_name.chars().count() as f32 * 6.8 + 20.0).clamp(68.0, 168.0);
                if cx + cw > x + w - 16.0 { break; }
                let cr = rect(cx, chips_y + 2.0, cx + cw, chips_y + 32.0);
                let sel = g.config.local_ai_model == m_name;
                fill_rounded(dc, cr, 8.0, if sel { rgba(99, 102, 241, 0.88) } else { rgba(26, 26, 29, 1.0) });
                draw_text_aligned(dc, &r.f_small, &m_name, rect(cr.left + 8.0, cr.top, cr.right - 8.0, cr.bottom), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: cr.left, y: cr.top, w: cw, h: 30.0, action: SettingsAction::SelectLocalAiModel(m_name), slider: None });
                cx += cw + 6.0;
            }
        }
        y += local_h + CARD_GAP;
    }

    // TTS Voice + AI toggles
    let tts_h = 92.0_f32;
    let tts_box = rect(x, y, x + w, y + tts_h);
    draw_card_box(dc, tts_box);
    g.record_anchor("apm_tts_voice", y - cy_base, tts_h);
    draw_card_highlight_if_active(dc, g, "apm_tts_voice", tts_box, 14.0);
    draw_text_aligned(dc, &r.f_body, "Neural Read Aloud Voice (Arabic & English Auto-Detected)", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Choose Male or Female voice preference for bilingual AI Read Aloud.", rect(x + 16.0, y + 29.0, x + w - 16.0, y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let vw3 = (w - 32.0 - 12.0) / 3.0;
    for (idx, vp) in TtsVoicePref::ALL.iter().enumerate() {
        let bx = x + 16.0 + idx as f32 * (vw3 + 6.0);
        let br = rect(bx, y + 50.0, bx + vw3, y + 82.0);
        let active = g.config.tts_voice_pref == *vp;
        fill_rounded(dc, br, 8.0, if active { rgba(94, 92, 230, 0.86) } else { rgba(255, 255, 255, 0.06) });
        draw_text_aligned(dc, &r.f_small, vp.label(), br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: vw3, h: 32.0, action: SettingsAction::SetTtsVoicePref(*vp), slider: None });
    }
    y += tts_h + CARD_GAP;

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
                id: "apm_ai_fallback",
                title: "Auto-Fallback on Quota / Busy",
                subtitle: "Switch to another working Gemini model automatically if one hits rate limits (429 / 503).",
                on: g.config.ai_auto_fallback,
                action: SettingsAction::ToggleAutoFallbackSetting,
            },
            CardRow::Toggle {
                id: "apm_dictation_hold",
                title: "Voice Dictation Hold-to-Talk",
                subtitle: "Hold the dictation shortcut to speak and release to transcribe, or tap to toggle.",
                on: g.config.dictation_hold_mode,
                action: SettingsAction::ToggleDictationHoldMode,
            },
            CardRow::Button {
                id: "apm_quick_ai_mode",
                title: "Instant AI Selection Action",
                subtitle: "Pick the default prompt run when triggering Quick AI on selected text.",
                btn_label: g.config.ai_quick_action_mode.label().to_string(),
                action: SettingsAction::CycleQuickAiMode,
            },
        ],
    );

    // ── Group 2: Phone Drop & Virtual Camera ────────────────────────────────
    let (live_route, live_bat, live_chg) = PHONE_STATUS_SNAPSHOT
        .get()
        .and_then(|m| m.lock().ok().map(|g| *g))
        .unwrap_or_else(|| if g.config.phone_drop.paired_device.is_some() { (PhoneConnectionRoute::Offline, None, None) } else { (PhoneConnectionRoute::Unpaired, None, None) });

    y = draw_card_header(dc, r, x, y, w, "Phone Drop · Paired Android Companion & QR");
    let multi_devs = !g.config.phone_drop.paired_devices.is_empty();
    let status_card_h = if g.config.phone_drop.paired_device.is_some() { if multi_devs { 196.0 } else { 156.0 } } else { 88.0 };
    let st_box = rect(x, y, x + w, y + status_card_h);
    draw_card_box(dc, st_box);
    g.record_anchor("apm_phone_status", y - cy_base, status_card_h + 188.0);
    draw_card_highlight_if_active(dc, g, "apm_phone_status", st_box, 14.0);

    let status_col = match live_route {
        PhoneConnectionRoute::LocalWifi => rgba(52, 211, 153, 1.0),
        PhoneConnectionRoute::Tailscale => rgba(56, 189, 248, 1.0),
        PhoneConnectionRoute::Offline => rgba(251, 191, 36, 1.0),
        PhoneConnectionRoute::Unpaired => rgba(156, 163, 175, 1.0),
    };
    let chg_bolt = if live_chg == Some(true) { " ⚡" } else { "" };
    let bat_suffix = live_bat.map(|b| format!("  ·  {b}%{chg_bolt}")).unwrap_or_default();
    if let Some(dot_br) = solid_brush(dc, status_col) {
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(x + 22.0, y + 23.0), radiusX: 4.5, radiusY: 4.5 }, &*dot_br);
    }
    draw_text_aligned(dc, &r.f_bold, &format!("{}{}", live_route.label(), bat_suffix), rect(x + 34.0, y + 10.0, x + w - 306.0, y + 36.0), status_col, DWRITE_TEXT_ALIGNMENT_LEADING, true);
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
                let chip_w = (pdev.phone_name.chars().count() as f32 * 6.8 + 44.0).clamp(84.0, 168.0);
                if cx_chip + chip_w > x + w - 12.0 { break; }
                let is_act = idx == g.config.phone_drop.active_device_idx;
                let cr = rect(cx_chip, y + 162.0, cx_chip + chip_w, y + 188.0);
                fill_rounded(dc, cr, 8.0, if is_act { rgba(56, 189, 248, 0.24) } else { rgba(255, 255, 255, 0.08) });
                draw_text_aligned(dc, &r.f_small, &pdev.phone_name, rect(cr.left + 6.0, cr.top, cr.right - 22.0, cr.bottom), if is_act { rgba(186, 230, 253, 1.0) } else { rgba(203, 213, 225, 0.92) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
                g.hit_boxes.push(HitBox { x: cr.left, y: cr.top, w: chip_w - 20.0, h: 26.0, action: SettingsAction::PhoneSelectDevice(idx), slider: None });
                let xr = rect(cr.right - 20.0, cr.top, cr.right - 2.0, cr.bottom);
                draw_text_aligned(dc, &r.f_small, "×", xr, rgba(248, 113, 113, 0.85), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: xr.left, y: cr.top, w: 20.0, h: 26.0, action: SettingsAction::PhoneRemoveDevice(idx), slider: None });
                cx_chip += chip_w + 8.0;
            }
        }
    } else {
        draw_text_aligned(dc, &r.f_small, "Scan the One-Time Pairing QR below with Nens Companion on Android. Afterward, Wi-Fi & Tailscale connect automatically.", rect(x + 16.0, y + 40.0, x + w - 16.0, y + 84.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, false);
    }
    y += status_card_h + CARD_GAP;

    // QR Code Card
    let qr_card_h = 178.0;
    draw_card_box(dc, rect(x, y, x + w, y + qr_card_h));
    let qr_box_sz = 148.0;
    let qr_x = x + 14.0;
    let qr_y = y + (qr_card_h - qr_box_sz) * 0.5;
    fill_rounded(dc, rect(qr_x, qr_y, qr_x + qr_box_sz, qr_y + qr_box_sz), 10.0, rgba(255, 255, 255, 1.0));
    if let Some(ref mat) = g.cached_phone_qr_mat {
        let n = mat.len().max(1);
        let cell = (qr_box_sz / (n as f32 + 6.0)).max(1.5);
        let draw_w = cell * n as f32;
        let px0 = qr_x + (qr_box_sz - draw_w) * 0.5;
        let py0 = qr_y + (qr_box_sz - draw_w) * 0.5;
        if let Some(dark_br) = solid_brush(dc, rgba(0, 0, 0, 1.0)) {
            for (ri, row) in mat.iter().enumerate() {
                let my = py0 + ri as f32 * cell;
                let mut ci = 0usize;
                while ci < row.len() {
                    if !row[ci] { ci += 1; continue; }
                    let start = ci;
                    while ci < row.len() && row[ci] { ci += 1; }
                    dc.FillRectangle(&rect(px0 + start as f32 * cell, my, px0 + ci as f32 * cell + 0.25, my + cell + 0.25), &*dark_br);
                }
            }
        }
    }
    let info_x = qr_x + qr_box_sz + 18.0;
    let pc_name = if g.cached_phone_pc_name.is_empty() { "Detecting..." } else { g.cached_phone_pc_name.as_str() };
    let lan_ip = if g.cached_phone_lan_ip.is_empty() { "Checking..." } else { g.cached_phone_lan_ip.as_str() };
    let ts_ip = if g.cached_phone_ts_ip.is_empty() { "Checking..." } else { g.cached_phone_ts_ip.as_str() };
    let cf_url = crate::widgets::phone_drop::current_cloudflare_tunnel_url();
    let cf_disp = if !g.config.phone_drop.cloudflare_tunnel_enabled { "Disabled".to_string() } else if cf_url.is_empty() { "Connecting...".to_string() } else { cf_url };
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
    y += qr_card_h + CARD_GAP;

    // Receive Folder & Firewall
    let recv_h = 84.0_f32;
    let recv_box = rect(x, y, x + w, y + recv_h);
    draw_card_box(dc, recv_box);
    g.record_anchor("apm_phone_recv", y - cy_base, recv_h);
    draw_card_highlight_if_active(dc, g, "apm_phone_recv", recv_box, 14.0);
    let recv_disp = g.config.phone_drop.effective_receive_dir().to_string_lossy().into_owned();
    draw_text_aligned(dc, &r.f_small, &format!("Receive Folder: {recv_disp}"), rect(x + 16.0, y + 10.0, x + w - 16.0, y + 34.0), rgba(186, 230, 253, 0.95), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let chg_r = rect(x + 16.0, y + 40.0, x + 132.0, y + 70.0);
    fill_rounded(dc, chg_r, 8.0, rgba(255, 255, 255, 0.10));
    draw_text_aligned(dc, &r.f_small, "Change Folder", chg_r, rgba(255, 255, 255, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: chg_r.left, y: chg_r.top, w: 116.0, h: 30.0, action: SettingsAction::PhonePickReceiveDir, slider: None });
    let opn_r = rect(x + 140.0, y + 40.0, x + 250.0, y + 70.0);
    fill_rounded(dc, opn_r, 8.0, rgba(255, 255, 255, 0.08));
    draw_text_aligned(dc, &r.f_small, "Open Folder", opn_r, rgba(255, 255, 255, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: opn_r.left, y: opn_r.top, w: 110.0, h: 30.0, action: SettingsAction::PhoneOpenReceiveDir, slider: None });
    let rst_r = rect(x + 258.0, y + 40.0, x + 362.0, y + 70.0);
    fill_rounded(dc, rst_r, 8.0, rgba(255, 255, 255, 0.06));
    draw_text_aligned(dc, &r.f_small, "Default Path", rst_r, rgba(209, 213, 219, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: rst_r.left, y: rst_r.top, w: 104.0, h: 30.0, action: SettingsAction::PhoneResetReceiveDir, slider: None });
    let fw_r = rect(x + w - 150.0, y + 40.0, x + w - 16.0, y + 70.0);
    fill_rounded(dc, fw_r, 8.0, rgba(56, 189, 248, 0.20));
    draw_text_aligned(dc, &r.f_small, &format!("Allow Port {}", g.config.phone_drop.listen_port), fw_r, rgba(186, 230, 253, 0.98), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: fw_r.left, y: fw_r.top, w: 134.0, h: 30.0, action: SettingsAction::PhoneAddFirewallRule, slider: None });
    y += recv_h + CARD_GAP;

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
                id: "apm_phone_tunnel",
                title: "Cloudflare Tunnel (Remote 443)",
                subtitle: "Access your PC remotely from Android over mobile data when away from home.",
                on: g.config.phone_drop.cloudflare_tunnel_enabled,
                action: SettingsAction::TogglePhoneCloudflareTunnel,
            },
            CardRow::Toggle {
                id: "apm_phone_crypto",
                title: "Strict LAN AES-256-GCM Encryption",
                subtitle: "Require end-to-end AES-256-GCM encryption for all local Wi-Fi transfers.",
                on: g.config.phone_drop.strict_lan_encryption,
                action: SettingsAction::TogglePhoneStrictLanEncryption,
            },
            CardRow::Toggle {
                id: "apm_phone_clip",
                title: "Auto-Sync PC Clipboard to Phone",
                subtitle: "Push copied text and images from Windows straight to your paired phone.",
                on: g.config.phone_drop.auto_sync_clipboard_to_phone,
                action: SettingsAction::TogglePhoneAutoSyncClipboard,
            },
            CardRow::Toggle {
                id: "apm_phone_instant_clip",
                title: "Instant Clipboard Sync from Phone (with Undo)",
                subtitle: "Apply text/links sent from Nens Companion immediately to Windows clipboard with a 1-click Undo pill.",
                on: g.config.phone_drop_instant_clipboard_sync,
                action: SettingsAction::TogglePhoneInstantClipboardSync,
            },
            CardRow::Toggle {
                id: "apm_phone_bat",
                title: "Phone Battery & Charging Alerts",
                subtitle: "Show a Notch alert when your phone reaches 100% or drops to 15% or lower.",
                on: g.config.phone_drop.phone_battery_alerts,
                action: SettingsAction::TogglePhoneBatteryAlerts,
            },
        ],
    );

    // Collapsible Drawer: Named Cloudflare Tunnel (Optional)
    let (ny, cf_visible) = draw_collapsible_drawer(
        dc,
        r,
        g,
        x,
        y,
        w,
        AdvancedDrawerId::NamedTunnel,
        "Named Cloudflare Tunnel (Optional)",
        "Bind a permanent https:// custom domain and DPAPI-encrypted cloudflared token instead of Quick Tunnel.",
        "apm_cf_named",
        cy_base,
    );
    y = ny;
    if cf_visible {
        y = draw_animated_drawer_body(
            dc,
            r,
            g,
            x,
            y,
            w,
            cy_base,
            AdvancedDrawerId::NamedTunnel,
            |dc, r, g, x, y, w, cy_base| {
                let cf_h = 148.0_f32;
                let cf_box = rect(x, y, x + w, y + cf_h);
                draw_card_box(dc, cf_box);
                g.record_anchor("apm_cf_named", y - cy_base, cf_h);
                draw_card_highlight_if_active(dc, g, "apm_cf_named", cf_box, 14.0);

                draw_text_aligned(dc, &r.f_small, "Fixed URL:", rect(x + 14.0, y + 12.0, x + 108.0, y + 44.0), rgba(185, 192, 210, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let cf_url_focused = g.focused == EditField::CloudflareTunnelUrl;
                let cf_url_r = rect(x + 112.0, y + 12.0, x + w - 92.0, y + 44.0);
                fill_rounded(dc, cf_url_r, 8.0, rgba(26, 26, 29, 1.0));
                if cf_url_focused { stroke_rounded(dc, cf_url_r, 8.0, rgba(10, 132, 255, 0.9), 1.1); }
                let cf_url_disp = if cf_url_focused { format!("{}|", g.cf_tunnel_url_buf) } else if g.cf_tunnel_url_buf.is_empty() { "https://notch.example.com (blank = Quick Tunnel)".into() } else { g.cf_tunnel_url_buf.clone() };
                draw_text_aligned(dc, &r.f_mono, &cf_url_disp, rect(cf_url_r.left + 8.0, cf_url_r.top, cf_url_r.right - 8.0, cf_url_r.bottom), if cf_url_focused || !g.cf_tunnel_url_buf.is_empty() { rgba(255, 255, 255, 0.95) } else { rgba(148, 163, 184, 0.72) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
                g.hit_boxes.push(HitBox { x: cf_url_r.left, y: cf_url_r.top, w: cf_url_r.right - cf_url_r.left, h: 32.0, action: SettingsAction::FocusField(EditField::CloudflareTunnelUrl), slider: None });
                let cf_clr_r = rect(x + w - 84.0, y + 12.0, x + w - 14.0, y + 44.0);
                fill_rounded(dc, cf_clr_r, 8.0, rgba(255, 255, 255, 0.08));
                draw_text_aligned(dc, &r.f_small, "Clear", cf_clr_r, rgba(252, 165, 165, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: cf_clr_r.left, y: cf_clr_r.top, w: 70.0, h: 32.0, action: SettingsAction::ClearCfNamedTunnel, slider: None });

                draw_row_divider(dc, x, y + 50.0, w);
                draw_text_aligned(dc, &r.f_small, "Tunnel Token:", rect(x + 14.0, y + 58.0, x + 108.0, y + 90.0), rgba(185, 192, 210, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let cf_tok_focused = g.focused == EditField::CloudflareTunnelToken;
                let cf_tok_r = rect(x + 112.0, y + 58.0, x + w - 210.0, y + 90.0);
                fill_rounded(dc, cf_tok_r, 8.0, rgba(26, 26, 29, 1.0));
                if cf_tok_focused { stroke_rounded(dc, cf_tok_r, 8.0, rgba(10, 132, 255, 0.9), 1.1); }
                let cf_tok_disp = if !g.cf_tunnel_token_buf.is_empty() {
                    if g.show_cf_token {
                        if cf_tok_focused { format!("{}|", g.cf_tunnel_token_buf) } else { g.cf_tunnel_token_buf.clone() }
                    } else {
                        let stars = "•".repeat(g.cf_tunnel_token_buf.chars().count().min(28));
                        if cf_tok_focused { format!("{stars}|") } else { stars }
                    }
                } else if cf_tok_focused { "|".into() } else if g.cf_token_saved { "•••••••••••••••• (DPAPI Encrypted)".into() } else { "Paste cloudflared token (DPAPI encrypted)...".into() };
                draw_text_aligned(dc, &r.f_mono, &cf_tok_disp, rect(cf_tok_r.left + 8.0, cf_tok_r.top, cf_tok_r.right - 8.0, cf_tok_r.bottom), if cf_tok_focused || !g.cf_tunnel_token_buf.is_empty() || g.cf_token_saved { rgba(255, 255, 255, 0.95) } else { rgba(148, 163, 184, 0.72) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
                g.hit_boxes.push(HitBox { x: cf_tok_r.left, y: cf_tok_r.top, w: cf_tok_r.right - cf_tok_r.left, h: 32.0, action: SettingsAction::FocusField(EditField::CloudflareTunnelToken), slider: None });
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

                let has_tok_now = g.cf_token_saved || !g.cf_tunnel_token_buf.trim().is_empty();
                let norm_preview_url = config::normalize_named_tunnel_url(&g.cf_tunnel_url_buf).unwrap_or_default();
                let (mode_msg, mode_col) = if !norm_preview_url.is_empty() && has_tok_now {
                    (format!("Mode: Named Tunnel -> {} (token stored via DPAPI)", norm_preview_url), rgba(110, 231, 183, 0.94))
                } else if !g.cf_tunnel_url_buf.trim().is_empty() || has_tok_now {
                    ("Incomplete: provide BOTH a valid https:// URL and DPAPI token to activate Named Tunnel".into(), rgba(253, 224, 71, 0.92))
                } else {
                    ("Mode: Automatic Quick Tunnel (uses ephemeral trycloudflare.com URL when enabled)".into(), rgba(148, 163, 184, 0.86))
                };
                draw_text_aligned(dc, &r.f_small, &mode_msg, rect(x + 14.0, y + 100.0, x + w - 14.0, y + 140.0), mode_col, DWRITE_TEXT_ALIGNMENT_LEADING, false);
                y + cf_h + CARD_GAP
            },
        );
    }

    // Virtual Camera Bridge
    let vcam = crate::widgets::virtual_cam::current_virtual_cam_status();
    y = draw_card_header(dc, r, x, y, w, "Virtual Camera Bridge (OBS / Zoom / Discord)");
    let vcam_h = 148.0_f32;
    let vcam_box = rect(x, y, x + w, y + vcam_h);
    draw_card_box(dc, vcam_box);
    g.record_anchor("apm_vcam", y - cy_base, vcam_h);
    draw_card_highlight_if_active(dc, g, "apm_vcam", vcam_box, 14.0);
    draw_text_aligned(dc, &r.f_body, "Enable Local Virtual Camera MJPEG Bridge", rect(x + 16.0, y + 10.0, x + w - 80.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let bridge_badge = vcam.detected_vcam_bridge.as_deref().unwrap_or(if vcam.has_mf_vcam_api { "Win11 MF VirtualCam Ready" } else { "OBS Virtual Camera Compatible" });
    let vcam_info = if vcam.running {
        format!("{} · {} clients · {} frames · {}", vcam.mjpeg_url, vcam.clients, vcam.frames_pushed, bridge_badge)
    } else {
        format!("Stream your phone camera to OBS, Zoom, or Discord ({bridge_badge}).")
    };
    draw_text_aligned(dc, &r.f_small, &vcam_info, rect(x + 16.0, y + 31.0, x + w - 80.0, y + 58.0), if vcam.running { rgba(52, 211, 153, 0.92) } else { rgba(148, 154, 174, 0.92) }, DWRITE_TEXT_ALIGNMENT_LEADING, false);
    let sw_x = x + w - 58.0;
    let sw_y = y + 18.0;
    let vc_on = g.config.phone_drop.virtual_cam_enabled;
    fill_rounded(dc, rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0), 12.0, if vc_on { rgba(52, 199, 89, 1.0) } else { rgba(58, 61, 74, 1.0) });
    let vc_kx = if vc_on { sw_x + 20.0 } else { sw_x + 2.0 };
    fill_rounded(dc, rect(vc_kx, sw_y + 2.0, vc_kx + 20.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
    g.hit_boxes.push(HitBox { x: sw_x - 6.0, y: y + 4.0, w: 62.0, h: 50.0, action: SettingsAction::ToggleVirtualCam, slider: None });
    draw_row_divider(dc, x, y + 66.0, w);
    draw_text_aligned(dc, &r.f_small, "Add the MJPEG URL as a Browser or Media Source in OBS, then start OBS Virtual Camera.", rect(x + 16.0, y + 72.0, x + w - 16.0, y + 92.0), rgba(148, 154, 174, 0.88), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let copy_vc_r = rect(x + 16.0, y + 98.0, x + 166.0, y + 132.0);
    fill_rounded(dc, copy_vc_r, 9.0, rgba(255, 255, 255, 0.10));
    draw_text_aligned(dc, &r.f_small, "Copy Stream URL", copy_vc_r, rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: copy_vc_r.left, y: copy_vc_r.top, w: 150.0, h: 34.0, action: SettingsAction::CopyVirtualCamUrl, slider: None });
    let prev_vc_r = rect(x + 178.0, y + 98.0, x + 344.0, y + 132.0);
    fill_rounded(dc, prev_vc_r, 9.0, rgba(56, 189, 248, 0.22));
    draw_text_aligned(dc, &r.f_bold, "Open Live Preview", prev_vc_r, rgba(56, 189, 248, 0.98), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: prev_vc_r.left, y: prev_vc_r.top, w: 166.0, h: 34.0, action: SettingsAction::OpenVirtualCamPreview, slider: None });
    y += vcam_h + CARD_GAP;

    // ── Group 3: Mascot Eyes ────────────────────────────────────────────────
    let enabled_count = g.config.mascot_expr_enabled.iter().filter(|&&v| v).count();
    y = draw_card_header(dc, r, x, y, w, &format!("Mascot Eye Expressions · Live Preview ({enabled_count}/{})", MascotExpression::ALL.len()));
    let cols = 4usize;
    let rows = MascotExpression::ALL.len().div_ceil(cols);
    let gap_x = 8.0_f32;
    let gap_y = 8.0_f32;
    let pad_x = 10.0_f32;
    let pad_y = 10.0_f32;
    let tile_w = (w - pad_x * 2.0 - gap_x * (cols as f32 - 1.0)) / cols as f32;
    let tile_h = 66.0_f32;
    let gal_h = pad_y * 2.0 + rows as f32 * tile_h + (rows as f32 - 1.0) * gap_y;
    let gal_box = rect(x, y, x + w, y + gal_h);
    draw_card_box(dc, gal_box);
    g.record_anchor("apm_mascot_gallery", y - cy_base, gal_h);
    draw_card_highlight_if_active(dc, g, "apm_mascot_gallery", gal_box, 14.0);
    for (idx, expr) in MascotExpression::ALL.into_iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let tx = x + pad_x + col as f32 * (tile_w + gap_x);
        let ty = y + pad_y + row as f32 * (tile_h + gap_y);
        let tr = rect(tx, ty, tx + tile_w, ty + tile_h);
        let enabled = g.config.mascot_expr_enabled[idx];
        fill_rounded(dc, tr, 10.0, if enabled { rgba(255, 255, 255, 0.055) } else { rgba(255, 255, 255, 0.015) });
        stroke_rounded(dc, tr, 10.0, if enabled { rgba(56, 189, 248, 0.36) } else { rgba(255, 255, 255, 0.08) }, 1.0);
        let pill_r = rect(tx + 14.0, ty + 7.0, tx + tile_w - 14.0, ty + 39.0);
        fill_rounded(dc, pill_r, 15.0, rgba(0, 0, 0, if enabled { 1.0 } else { 0.55 }));
        stroke_rounded(dc, pill_r, 15.0, rgba(255, 255, 255, 0.14), 0.9);
        let ph = anim_s * 2.4 + idx as f32 * 0.55;
        let (gx, gy, blink, sleep, wink, squint, perk) = mascot_preview_pose(expr, anim_s, idx);
        let card_hov = cur_x >= tr.left && cur_x <= tr.right && cur_y >= tr.top && cur_y <= tr.bottom;
        let (gx_fin, gy_fin, perk_fin) = if card_hov {
            let hgx = ((cur_x - (tx + tile_w * 0.5)) / (tile_w * 0.5)).clamp(-1.0, 1.0) * 0.75;
            let hgy = ((cur_y - (ty + 23.0)) / 24.0).clamp(-1.0, 1.0) * 0.5;
            ((gx + hgx * 0.55).clamp(-1.0, 1.0), (gy + hgy * 0.45).clamp(-1.0, 1.0), (perk + 0.24).min(1.0))
        } else {
            (gx, gy, perk)
        };
        draw_mascot_eyes_expr(&r.d2d_factory, r.round_stroke.as_ref(), dc, tx + tile_w * 0.5, ty + 23.0, if enabled { 1.0 } else { 0.42 }, 0.74, g.config.mascot_eye_tint, expr, ph, gx_fin, gy_fin, blink, sleep, wink, idx % 2 == 0, squint, perk_fin);
        let cb = rect(tx + 8.0, ty + 45.0, tx + 21.0, ty + 58.0);
        fill_rounded(dc, cb, 4.0, if enabled { rgba(10, 132, 255, 0.92) } else { rgba(255, 255, 255, 0.09) });
        if enabled { draw_text_aligned(dc, &r.f_small, "✓", cb, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true); }
        draw_text_aligned(dc, &r.f_small, expr.label(), rect(tx + 25.0, ty + 42.0, tx + tile_w - 6.0, ty + 62.0), rgba(244, 244, 248, if enabled { 0.95 } else { 0.46 }), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        g.hit_boxes.push(HitBox { x: tr.left, y: tr.top, w: tile_w, h: tile_h, action: SettingsAction::ToggleMascotExpression(idx), slider: None });
    }
    y += gal_h + CARD_GAP;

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
                id: "apm_mascot_enable",
                title: "Enable Cute Mascot Eyes",
                subtitle: "Show expressive animated eyes on the idle Notch.",
                on: g.config.mascot_eyes_enabled,
                action: SettingsAction::ToggleMascotEyes,
            },
            CardRow::Toggle {
                id: "apm_mascot_peek",
                title: "Standalone Eyes-Only Peek Mode",
                subtitle: "Let the mascot peek out briefly when the Notch is hidden.",
                on: g.config.mascot_peek_enabled,
                action: SettingsAction::ToggleMascotPeek,
            },
            CardRow::Toggle {
                id: "apm_mascot_single",
                title: "One Expression Per Peek",
                subtitle: "Play only a single expression each time the mascot peeks.",
                on: g.config.mascot_single_expr_per_peek,
                action: SettingsAction::ToggleMascotSingleExprPerPeek,
            },
            CardRow::Stepper {
                id: "apm_mascot_interval",
                title: "Eyes Peek Interval (When Hidden)",
                subtitle: "How many seconds pass between autonomous mascot peeks.",
                val_label: format!("{}s", g.config.mascot_peek_interval_secs.round() as i32),
                dec: SettingsAction::AdjustPeekInterval(-5.0),
                inc: SettingsAction::AdjustPeekInterval(5.0),
            },
            CardRow::Stepper {
                id: "apm_mascot_duration",
                title: "Eyes Peek Duration",
                subtitle: "How many seconds the mascot remains visible during each peek.",
                val_label: format!("{:.1}s", g.config.mascot_peek_duration_secs),
                dec: SettingsAction::AdjustPeekDuration(-0.5),
                inc: SettingsAction::AdjustPeekDuration(0.5),
            },
            CardRow::Toggle {
                id: "apm_mascot_gaze",
                title: "Smooth Cursor Gaze Tracking",
                subtitle: "Let the mascot eyes gently follow your mouse cursor.",
                on: g.config.mascot_cursor_tracking,
                action: SettingsAction::ToggleMascotCursorTracking,
            },
            CardRow::Toggle {
                id: "apm_mascot_context",
                title: "Context-Aware Eyes (Idle / Media / Focus / Battery)",
                subtitle: "React with drowsy blinks when idle, rhythmic media eye bounce, focused gaze during Pomodoro, drag, and low battery.",
                on: g.config.mascot_context_aware_enabled,
                action: SettingsAction::ToggleMascotContextAware,
            },
            CardRow::Slider {
                id: "apm_mascot_size",
                title: "Mascot Eye Size",
                subtitle: "Scale the size of the animated mascot eyes inside the pill.",
                ratio: ((g.config.mascot_eye_size - 0.60) / (1.60 - 0.60)).clamp(0.0, 1.0),
                val_label: format!("{}%", (g.config.mascot_eye_size * 100.0).round() as i32),
                kind: SliderKind::MascotEyeSize,
            },
        ],
    );

    // Eye Glow Tint Swatches
    let tint_h = 64.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + tint_h));
    draw_text_aligned(dc, &r.f_body, "Mascot Eye Glow Tint", rect(x + 16.0, y + 10.0, x + w - 180.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Pick the OLED glow color used for the mascot eyes.", rect(x + 16.0, y + 30.0, x + w - 180.0, y + 52.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    for (ei, (_name, rgb)) in EYE_TINT_PRESETS.iter().enumerate() {
        let cx_s = x + w - 160.0 + ei as f32 * 30.0;
        let cy_s = y + 32.0;
        let sel = g.config.mascot_eye_tint == *rgb;
        if let Some(br) = solid_brush(dc, rgba(rgb[0], rgb[1], rgb[2], 1.0)) {
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 10.0, radiusY: 10.0 }, &*br);
        }
        if sel {
            if let Some(ring) = solid_brush(dc, rgba(10, 132, 255, 1.0)) {
                dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 13.0, radiusY: 13.0 }, &*ring, 1.8, None);
            }
        }
        g.hit_boxes.push(HitBox { x: cx_s - 13.0, y: cy_s - 13.0, w: 26.0, h: 26.0, action: SettingsAction::SetMascotEyeTint(*rgb), slider: None });
    }
    y += tint_h + CARD_GAP;

    y
}

fn mascot_preview_pose(expr: MascotExpression, anim_s: f32, idx: usize) -> (f32, f32, f32, f32, f32, f32, f32) {
    match expr {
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
        MascotExpression::PlayfulWink => (0.0, 0.0, 0.0, 0.0, ((anim_s * 1.9).sin() * 0.6 + 0.5).clamp(0.0, 1.0), 0.0, 0.0),
        MascotExpression::HappyArcs => (0.0, 0.0, 0.0, 0.0, 0.0, 0.65 + 0.35 * (anim_s * 2.1).sin().abs(), 0.0),
        MascotExpression::CuriousLook => ((anim_s * 1.7).sin() * 0.85, (anim_s * 1.7).cos() * 0.22, 0.0, 0.0, 0.0, 0.0, 0.15),
        MascotExpression::SleepyDoze => (0.0, 0.08, 0.0, 0.72 + 0.16 * (anim_s * 1.4).sin(), 0.0, 0.0, 0.0),
        MascotExpression::SurprisedWide => (0.0, -0.08, 0.0, 0.0, 0.0, 0.0, 0.5 + 0.5 * (anim_s * 3.0).sin().abs()),
        MascotExpression::SparkleStarry => (0.0, -0.06 * (anim_s * 2.2).sin(), 0.0, 0.0, 0.0, 0.0, 0.20 + 0.38 * (anim_s * 3.1).sin().abs()),
        MascotExpression::ShyGlance => (-0.52 + 0.18 * (anim_s * 1.3).sin(), 0.52, 0.0, 0.0, 0.0, 0.0, 0.0),
        MascotExpression::CheekySideEye => ((anim_s * 1.8).sin() * 0.88, -0.05, 0.0, 0.0, 0.0, 0.0, 0.0),
        MascotExpression::BouncyJoy => (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.22 + 0.30 * (anim_s * 3.8).sin().abs()),
        MascotExpression::CozySquint => (0.0, 0.0, 0.0, 0.0, 0.0, 0.78 + 0.16 * (anim_s * 1.9).sin(), 0.0),
        MascotExpression::HeartGlow => (0.0, -0.04, 0.0, 0.0, 0.0, 0.0, 0.20 + 0.32 * (anim_s * 3.6).sin().abs()),
        MascotExpression::CozyDrowsy => (0.0, 0.05, 0.0, 0.56 + 0.12 * (anim_s * 1.3).sin(), 0.0, 0.0, 0.0),
        MascotExpression::HappyBounce => (0.0, -0.10, 0.0, 0.0, 0.0, 0.0, 0.28 + 0.32 * (anim_s * 4.4).sin().abs()),
        MascotExpression::CheekyWink => (0.24, -0.04, 0.0, 0.0, ((anim_s * 2.1).sin() * 0.65 + 0.55).clamp(0.0, 1.0), 0.0, 0.0),
        MascotExpression::CuriousLookAround => ((anim_s * 1.9).sin() * 0.88, (anim_s * 3.2).cos() * 0.24, 0.0, 0.0, 0.0, 0.0, 0.18),
        MascotExpression::StarburstJoy => (0.0, -0.06 * (anim_s * 2.4).sin(), 0.0, 0.0, 0.0, 0.0, 0.24 + 0.36 * (anim_s * 3.5).sin().abs()),
        MascotExpression::ShyPeek => (-0.48 + 0.14 * (anim_s * 1.4).sin(), 0.48, 0.0, 0.0, 0.0, 0.0, 0.0),
        MascotExpression::ZenCalm => (0.0, 0.0, 0.0, 0.0, 0.0, 0.84 + 0.10 * (anim_s * 1.4).sin(), 0.0),
    }
}

pub(super) unsafe fn draw_shortcuts_diagnostics(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
    cy_base: f32,
) -> f32 {
    // 1. Global Hotkeys
    y = draw_card_header(dc, r, x, y, w, "Global Hotkeys");
    let hk_siblings = [
        ("Ask Gemini", g.config.ai_hotkey),
        ("Snip to AI", g.config.snip_hotkey),
        ("Screen OCR", g.config.ocr_hotkey),
        ("Quick AI", g.config.ai_quick_action_hotkey),
        ("Recorder", g.config.recorder_hotkey),
        ("Dictation", g.config.dictation_hotkey),
        ("Translator", g.config.translate_hotkey),
        ("Command Palette", g.config.command_palette_hotkey),
    ];
    let hk_conf = |label: &str, spec: HotkeySpec| -> Option<String> {
        crate::config::detect_hotkey_conflicts(spec, &hk_siblings, label).into_iter().next()
    };
    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Hotkey {
                id: "sd_hk_ai",
                title: "Ask Gemini Hotkey",
                subtitle: "Open the Ask AI chat panel from anywhere in Windows.",
                combo: g.config.ai_hotkey.display_string(),
                recording: g.recording == RecordTarget::AiHotkey,
                conflict: hk_conf("Ask Gemini", g.config.ai_hotkey),
                action: SettingsAction::StartRecordHotkey(RecordTarget::AiHotkey),
            },
            CardRow::Hotkey {
                id: "sd_hk_snip",
                title: "Snip Screen to AI Hotkey",
                subtitle: "Capture a screen region and send it straight to Ask AI.",
                combo: g.config.snip_hotkey.display_string(),
                recording: g.recording == RecordTarget::SnipHotkey,
                conflict: hk_conf("Snip to AI", g.config.snip_hotkey),
                action: SettingsAction::StartRecordHotkey(RecordTarget::SnipHotkey),
            },
            CardRow::Hotkey {
                id: "sd_hk_ocr",
                title: "Screen OCR Hotkey (AR + EN)",
                subtitle: "Select any on-screen area to extract Arabic or English text to clipboard.",
                combo: g.config.ocr_hotkey.display_string(),
                recording: g.recording == RecordTarget::OcrHotkey,
                conflict: hk_conf("Screen OCR", g.config.ocr_hotkey),
                action: SettingsAction::StartRecordHotkey(RecordTarget::OcrHotkey),
            },
            CardRow::Hotkey {
                id: "sd_hk_quick_ai",
                title: "Instant AI Action Hotkey",
                subtitle: "Run your default AI action directly on currently selected text.",
                combo: g.config.ai_quick_action_hotkey.display_string(),
                recording: g.recording == RecordTarget::QuickAiHotkey,
                conflict: hk_conf("Quick AI", g.config.ai_quick_action_hotkey),
                action: SettingsAction::StartRecordHotkey(RecordTarget::QuickAiHotkey),
            },
            CardRow::Hotkey {
                id: "sd_hk_rec",
                title: "Open Recorder Studio Hotkey",
                subtitle: "Toggle or launch the Screen Recorder controls.",
                combo: g.config.recorder_hotkey.display_string(),
                recording: g.recording == RecordTarget::RecorderHotkey,
                conflict: hk_conf("Recorder", g.config.recorder_hotkey),
                action: SettingsAction::StartRecordHotkey(RecordTarget::RecorderHotkey),
            },
            CardRow::Hotkey {
                id: "sd_hk_dict",
                title: "Voice Dictation Hotkey (AR + EN)",
                subtitle: "Dictate Arabic or English speech directly into the active text field.",
                combo: g.config.dictation_hotkey.display_string(),
                recording: g.recording == RecordTarget::DictationHotkey,
                conflict: hk_conf("Dictation", g.config.dictation_hotkey),
                action: SettingsAction::StartRecordHotkey(RecordTarget::DictationHotkey),
            },
            CardRow::Hotkey {
                id: "sd_hk_trans",
                title: "Instant Translator Pill Hotkey (AR ↔ EN)",
                subtitle: "Translate selected text between Arabic and English in a floating pill.",
                combo: g.config.translate_hotkey.display_string(),
                recording: g.recording == RecordTarget::TranslateHotkey,
                conflict: hk_conf("Translator", g.config.translate_hotkey),
                action: SettingsAction::StartRecordHotkey(RecordTarget::TranslateHotkey),
            },
            CardRow::Toggle {
                id: "sd_cmd_palette_enabled",
                title: "Enable Command Palette Quick Launcher",
                subtitle: "Global search for Math, Nens actions, Settings jumps, and Windows apps.",
                on: g.config.command_palette_enabled,
                action: SettingsAction::ToggleCommandPalette,
            },
            CardRow::Hotkey {
                id: "sd_hk_cmd_palette",
                title: "Command Palette Hotkey",
                subtitle: "Open the keyboard-first OLED Command Palette inside the Notch.",
                combo: g.config.command_palette_hotkey.display_string(),
                recording: g.recording == RecordTarget::CommandPaletteHotkey,
                conflict: hk_conf("Command Palette", g.config.command_palette_hotkey),
                action: SettingsAction::StartRecordHotkey(RecordTarget::CommandPaletteHotkey),
            },
            CardRow::Button {
                id: "sd_hk_reset",
                title: "Reset All Hotkeys to Defaults",
                subtitle: "Restore all 8 global shortcuts back to their factory combinations.",
                btn_label: "Reset Hotkeys".into(),
                action: SettingsAction::ResetHotkeys,
            },
        ],
    );

    // 2. Live System & Multi-Monitor Diagnostics Summary
    y = draw_card_header(dc, r, x, y, w, "System & Multi-Monitor Diagnostics Summary");
    let mons_live = if g.monitors.is_empty() {
        crate::win32::fullscreen::enumerate_monitors()
    } else {
        g.monitors.clone()
    };
    let sys_report = crate::widgets::diagnostics::build_system_info_report(&g.config, &mons_live);
    let sys_lines: Vec<String> = sys_report
        .lines()
        .skip(2)
        .map(|l| l.trim_end().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let sys_h = 20.0 + sys_lines.len().max(1) as f32 * 20.0 + 12.0;
    let sys_box = rect(x, y, x + w, y + sys_h);
    draw_card_box(dc, sys_box);
    g.record_anchor("sd_sys_info", y - cy_base, sys_h);
    draw_card_highlight_if_active(dc, g, "sd_sys_info", sys_box, 14.0);
    let mut sy_line = y + 12.0;
    for ln in &sys_lines {
        draw_text_aligned(dc, &r.f_mono, ln, rect(x + 16.0, sy_line, x + w - 16.0, sy_line + 19.0), rgba(203, 213, 225, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        sy_line += 20.0;
    }
    y += sys_h + CARD_GAP;

    // 3. Diagnostic Logs & Folders
    y = draw_card_header(dc, r, x, y, w, "Diagnostic Logs & Folders");
    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Button {
                id: "sd_export_txt",
                title: "Export Secret-Redacted Diagnostic Log (.txt)",
                subtitle: "Save a redacted log (tokens, API keys, and IPs stripped) and reveal it in Explorer.",
                btn_label: "Export Diagnostic Log".into(),
                action: SettingsAction::ExportFullDiagnosticLogTxt,
            },
            CardRow::Button {
                id: "sd_open_logs_dir",
                title: "Open Logs Folder",
                subtitle: "Open %LOCALAPPDATA%\\MyNotch where runtime logs and screen recordings live.",
                btn_label: "Open Logs Folder".into(),
                action: SettingsAction::OpenLogsFolder,
            },
            CardRow::Button {
                id: "sd_open_config_dir",
                title: "Open Config Folder",
                subtitle: "Open %APPDATA%\\MyNotch containing config.json, shelf, and calendar data.",
                btn_label: "Open Config Folder".into(),
                action: SettingsAction::OpenConfigFolder,
            },
            CardRow::Button {
                id: "sd_export_zip",
                title: "Export Diagnostics ZIP",
                subtitle: "Bundle redacted logs, config, and live monitor info into a shareable ZIP archive.",
                btn_label: "Export ZIP".into(),
                action: SettingsAction::ExportDiagnosticsZip,
            },
            CardRow::Button {
                id: "sd_report_issue",
                title: "Report Issue on GitHub",
                subtitle: "Export a Diagnostics ZIP and open a pre-filled GitHub issue template.",
                btn_label: "Report Issue".into(),
                action: SettingsAction::ReportGithubIssue,
            },
        ],
    );

    // Recent Events Log Tail
    let ref_r = rect(x + w - 92.0, y - 2.0, x + w, y + 20.0);
    draw_text_aligned(dc, &r.f_small, "Recent Events (my_notch.log):", rect(x + 4.0, y - 2.0, x + w - 104.0, y + 20.0), rgba(148, 154, 174, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    fill_rounded(dc, ref_r, 6.0, rgba(255, 255, 255, 0.08));
    draw_text_aligned(dc, &r.f_small, "Refresh", ref_r, rgba(228, 228, 231, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: ref_r.left, y: ref_r.top, w: 92.0, h: 22.0, action: SettingsAction::RefreshDiagnostics, slider: None });
    y += 26.0;

    let log_h = 196.0_f32;
    let log_box = rect(x, y, x + w, y + log_h);
    draw_card_box(dc, log_box);
    g.record_anchor("sd_log_tail", y - cy_base, log_h);
    draw_card_highlight_if_active(dc, g, "sd_log_tail", log_box, 14.0);
    let mut ly = y + 10.0;
    for line in &g.log_tail_lines {
        if ly + 19.0 > y + log_h - 6.0 { break; }
        draw_text_aligned(dc, &r.f_mono, line, rect(x + 14.0, ly, x + w - 14.0, ly + 19.0), rgba(180, 210, 235, 0.9), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        ly += 18.0;
    }
    y += log_h + CARD_GAP;

    // 4. Version & About Card
    y = draw_card_header(dc, r, x, y, w, "Version & About");
    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[
            CardRow::Info {
                id: "sd_about",
                title: "Nens Desktop Control Studio",
                subtitle: "Native Rust Win32 / Direct2D / DirectComposition Dynamic Island & Notch utility.",
                val_label: format!("v{}", crate::widgets::update_checker::RUNNING_APP_VERSION),
            },
            CardRow::Button {
                id: "sd_open_log_file",
                title: "Active Runtime Log File",
                subtitle: "Open the current my_notch.log file directly in your default text viewer.",
                btn_label: "Open Log File".into(),
                action: SettingsAction::OpenDiagnosticLog,
            },
        ],
    );

    // 5. Collapsible Drawer: Developer Test Lab & Live Demos (collapsed by default)
    let (ny, lab_visible) = draw_collapsible_drawer(
        dc,
        r,
        g,
        x,
        y,
        w,
        AdvancedDrawerId::TestLab,
        "Developer Test Lab & Live Demos",
        "Trigger any HUD capsule, toast, floating basket, onboarding wizard, or animation preview on demand.",
        "sd_test_lab",
        cy_base,
    );
    y = ny;
    if lab_visible {
        y = draw_animated_drawer_body(
            dc,
            r,
            g,
            x,
            y,
            w,
            cy_base,
            AdvancedDrawerId::TestLab,
            |dc, r, g, x, mut y, w, cy_base| {
                g.record_anchor("sd_test_lab", y - cy_base, 120.0);
                y = draw_card_header(dc, r, x, y, w, "1. HUDs, Motion & Notification Previews");
                y = draw_test_lab_grid_card(
                    dc, r, g, x, y, w,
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

                y = draw_card_header(dc, r, x, y, w, "2. Transitions, Drag Shelf, Floating Basket & Transform Studio");
                y = draw_test_lab_grid_card(
                    dc, r, g, x, y, w,
                    &[
                        ("Toggle Drag-Drop Overlay", 11),
                        ("Open Floating File Basket", 12),
                        ("Launch Transform Studio", 13),
                        ("Snap Island to Top Center", 14),
                    ],
                );

                y = draw_card_header(dc, r, x, y, w, "3. Mascot Eyes, Offline OCR & Rich URL Previews");
                y = draw_test_lab_grid_card(
                    dc, r, g, x, y, w,
                    &[
                        ("Trigger Mascot Peek", 15),
                        ("Run Sample Offline OCR", 16),
                        ("Fetch Rich URL Preview", 17),
                        ("Incoming Clipboard Toast", 7),
                    ],
                );

                y = draw_card_header(dc, r, x, y, w, "4. Companion Phone Continuity & Live Screen Diagnostics");
                y = draw_test_lab_grid_card(
                    dc, r, g, x, y, w,
                    &[
                        ("Ping Connected Phone", 18),
                        ("Incoming Photo Banner", 8),
                        ("Check DXGI Screen Health", 19),
                    ],
                );

                y = draw_card_header(dc, r, x, y, w, "5. Quick Triggers & Focus");
                y = draw_test_lab_grid_card(
                    dc, r, g, x, y, w,
                    &[
                        ("Lightshot Snip & Annotate", 20),
                        ("Instant Translator (AR <-> EN)", 21),
                        ("Shelf Auto-Clean Prune Check", 22),
                        ("Toggle Deep Focus + Pomodoro", 23),
                        ("Preview Video Controls (-10s/+10s)", 24),
                        ("Telemetry Odometer Sweep", 25),
                    ],
                );

                y = draw_card_header(dc, r, x, y, w, "6. Visual Craftsmanship & Live Previews");
                draw_test_lab_grid_card(
                    dc, r, g, x, y, w,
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
                )
            },
        );
    }

    y
}
