use super::*;

pub(super) unsafe fn draw_music_lyrics(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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
            draw_card_box(dc, rect(x, y, x + w, y + 192.0));
            draw_toggle_row(dc, r, g, x, y, w, "Real-Time Audio Visualizer Bars (WASAPI Loopback)", g.config.visualizer_enabled, SettingsAction::ToggleVisualizerEnabled, true);
            draw_slider_row(
                dc, r, g, x, y + 48.0, w,
                "Visualizer Sensitivity",
                ((g.config.visualizer_sensitivity - 0.30) / (2.50 - 0.30)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.visualizer_sensitivity * 100.0).round() as i32),
                SliderKind::VisualizerSensitivity,
                true,
            );
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Enable Synced Lyrics Mode (Floating Lyrics Pill + Split View)", g.config.lyrics_mode, SettingsAction::ToggleLyricsDefault, true);
            draw_toggle_row(dc, r, g, x, y + 144.0, w, "Compact Album Art Progress Ring Glow (Closed Media Pill)", g.config.compact_album_progress_ring, SettingsAction::ToggleCompactAlbumProgressRing, false);
            y += 208.0;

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
    y
}

pub(super) unsafe fn draw_ai(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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
            let hk_siblings = [
                ("Ask Gemini", g.config.ai_hotkey),
                ("Snip to AI", g.config.snip_hotkey),
                ("Screen OCR", g.config.ocr_hotkey),
                ("Quick AI", g.config.ai_quick_action_hotkey),
                ("Recorder", g.config.recorder_hotkey),
                ("Dictation", g.config.dictation_hotkey),
                ("Translator", g.config.translate_hotkey),
            ];
            let hk_conf = |label: &str, spec: HotkeySpec| -> Option<String> {
                crate::config::detect_hotkey_conflicts(spec, &hk_siblings, label)
                    .into_iter()
                    .next()
            };
            let c0 = hk_conf("Ask Gemini", g.config.ai_hotkey);
            let c1 = hk_conf("Snip to AI", g.config.snip_hotkey);
            let c2 = hk_conf("Screen OCR", g.config.ocr_hotkey);
            let c3 = hk_conf("Quick AI", g.config.ai_quick_action_hotkey);
            let c4 = hk_conf("Recorder", g.config.recorder_hotkey);
            let c5 = hk_conf("Dictation", g.config.dictation_hotkey);
            let c6 = hk_conf("Translator", g.config.translate_hotkey);
            draw_hotkey_row_with_conflict(dc, r, g, x, y, w, "Ask Gemini Hotkey", g.config.ai_hotkey.display_string(), g.recording == RecordTarget::AiHotkey, c0.as_deref(), SettingsAction::StartRecordHotkey(RecordTarget::AiHotkey), true);
            draw_hotkey_row_with_conflict(dc, r, g, x, y + 46.0, w, "Snip Screen to AI Hotkey", g.config.snip_hotkey.display_string(), g.recording == RecordTarget::SnipHotkey, c1.as_deref(), SettingsAction::StartRecordHotkey(RecordTarget::SnipHotkey), true);
            draw_hotkey_row_with_conflict(dc, r, g, x, y + 92.0, w, "Screen OCR Hotkey (AR + EN)", g.config.ocr_hotkey.display_string(), g.recording == RecordTarget::OcrHotkey, c2.as_deref(), SettingsAction::StartRecordHotkey(RecordTarget::OcrHotkey), true);
            draw_hotkey_row_with_conflict(dc, r, g, x, y + 138.0, w, "Instant AI Action on Selection Hotkey", g.config.ai_quick_action_hotkey.display_string(), g.recording == RecordTarget::QuickAiHotkey, c3.as_deref(), SettingsAction::StartRecordHotkey(RecordTarget::QuickAiHotkey), true);
            draw_hotkey_row_with_conflict(dc, r, g, x, y + 184.0, w, "Open Recorder Studio Hotkey", g.config.recorder_hotkey.display_string(), g.recording == RecordTarget::RecorderHotkey, c4.as_deref(), SettingsAction::StartRecordHotkey(RecordTarget::RecorderHotkey), true);
            draw_hotkey_row_with_conflict(dc, r, g, x, y + 230.0, w, "Global Voice Dictation Hotkey (AR + EN)", g.config.dictation_hotkey.display_string(), g.recording == RecordTarget::DictationHotkey, c5.as_deref(), SettingsAction::StartRecordHotkey(RecordTarget::DictationHotkey), true);
            draw_hotkey_row_with_conflict(dc, r, g, x, y + 276.0, w, "Instant AR <-> EN Translator Pill Hotkey", g.config.translate_hotkey.display_string(), g.recording == RecordTarget::TranslateHotkey, c6.as_deref(), SettingsAction::StartRecordHotkey(RecordTarget::TranslateHotkey), true);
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
    y
}

pub(super) unsafe fn draw_prayer(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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
            if let Some(br) = solid_brush(dc, rgba(52, 211, 153, 0.30)) {
                dc.DrawLine(Vector2::new(pa_l, pa_y), Vector2::new(pa_r, pa_y), &*br, 1.0, None);
            }
            if let Some(arc_br) = solid_brush(dc, rgba(52, 211, 153, 0.88)) {
                let segs = 12usize;
                for s in 0..segs {
                    let t0 = s as f32 / segs as f32;
                    let t1 = (s + 1) as f32 / segs as f32;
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
            y += 146.0;
    y
}

pub(super) unsafe fn draw_shelf_clipboard(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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

            y = draw_card_header(dc, r, x, y, "Smart Clipboard Intelligence, OTP Detector & File Shelf");
            draw_card_box(dc, rect(x, y, x + w, y + 272.0));
            draw_toggle_row(dc, r, g, x, y, w, "Monitor Windows Clipboard History (Smart Color / Math / URL / JSON / Paths)", g.config.clipboard_history_enabled, SettingsAction::ToggleClipboardHistory, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Ignore Password Managers & OS Private Clipboard Entries", g.config.clipboard_ignore_passwords, SettingsAction::ToggleClipboardIgnorePasswords, true);
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Smart 2FA / OTP Code Detector Pill (1-Click Copy & Auto-Clear)", g.config.otp_detector_enabled, SettingsAction::ToggleOtpDetector, true);
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 144.0,
                w,
                "Shelf Drag-Detect Top Drop Zone",
                ((g.config.drag_detect_margin_px.clamp(16, 96) as f32 - 16.0) / 80.0).clamp(0.0, 1.0),
                &format!("{} px", g.config.drag_detect_margin_px.clamp(16, 96)),
                SliderKind::DragDetectMargin,
                true,
            );
            draw_text_aligned(
                dc, &r.f_small,
                "Smart Clipboard detects Colors (#HEX/RGB/HSL), Math/Unit conversions, URLs, JSON/Code, Paths & OTP verification codes. Skips standalone AND browser password manager windows.",
                rect(x + 16.0, y + 196.0, x + w - 16.0, y + 264.0),
                rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, false,
            );
            y += 288.0;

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
    y
}

pub(super) unsafe fn draw_recorder(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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
                if let Some(cam_dot) = solid_brush(dc, rgba(48, 209, 88, 0.95)) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(notch_r.right - 14.0, (pill_top + pill_bot) * 0.5), radiusX: 3.0, radiusY: 3.0 }, &*cam_dot);
                }
            }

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

            let out_dev_lbl = crate::widgets::audio_power::audio_device_label(
                g.config.recorder.audio_output_device_id.as_deref(),
                &g.cached_audio_outputs,
            );
            let in_dev_lbl = crate::widgets::audio_power::audio_device_label(
                g.config.recorder.audio_input_device_id.as_deref(),
                &g.cached_audio_inputs,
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
    y
}
