use super::*;

pub(super) unsafe fn draw_general(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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
            let card_r = rect(x, y, x + w, y + 388.0);
            draw_card_box(dc, card_r);
            draw_toggle_row(dc, r, g, x, y, w, "Launch Nens at Windows Login", g.config.launch_at_startup, SettingsAction::ToggleStartup, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Remember Last Active Tab (Off = Always Open Media Tab)", g.config.remember_last_tab, SettingsAction::ToggleRememberLastTab, true);
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Widgets Clock: 12-Hour Format (Off = 24-Hour)", g.config.clock_12h_format, SettingsAction::ToggleClock12hFormat, true);
            draw_toggle_row(dc, r, g, x, y + 144.0, w, "Daily Glance Welcome Pill (First Unlock / Launch of Day)", g.config.daily_glance_enabled, SettingsAction::ToggleDailyGlance, true);
            draw_button_row(dc, r, g, x, y + 192.0, w, "Preview Daily Glance Pill (Hijri + Date + Next Prayer)", "Preview", SettingsAction::PreviewDailyGlance, true);
            draw_info_row(dc, r, x, y + 240.0, w, "Open Ask Gemini Shortcut", &g.config.ai_hotkey.display_string(), true);
            draw_info_row(dc, r, x, y + 288.0, w, "Screen Snip to AI Shortcut", &g.config.snip_hotkey.display_string(), true);
            draw_info_row(dc, r, x, y + 336.0, w, "Recorder Studio Shortcut", &g.config.recorder_hotkey.display_string(), false);
            y += 404.0;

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
    y
}

pub(super) unsafe fn draw_display_auto_hide(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
            let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            y = draw_card_header(dc, r, x, y, "Target Display & Notch Placement Preview");
            let diag_h = 152.0_f32;
            let mon_card_h = diag_h + 98.0;
            draw_card_box(dc, rect(x, y, x + w, y + mon_card_h));
            let stage_r = rect(x + 12.0, y + 12.0, x + w - 12.0, y + diag_h - 6.0);
            fill_rounded(dc, stage_r, 12.0, rgba(10, 10, 13, 1.0));

            let mons: Vec<_> = g.monitors.iter().take(4).cloned().collect();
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
                let excl = crate::win32::fullscreen::is_monitor_excluded(
                    m,
                    i,
                    &g.config.excluded_monitors,
                );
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
                        if let Some(dot) = solid_brush(dc, rgba(56, 189, 248, 0.9 * reveal)) {
                            dc.FillEllipse(
                                &D2D1_ELLIPSE { point: Vector2::new(mcx + nw * 0.5 - 5.0, mr.top + top_gap + nh * 0.5), radiusX: 1.5, radiusY: 1.5 },
                                &*dot,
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

            y = draw_card_header(dc, r, x, y, "Auto-Hide Timers, Capture Privacy & Thin-Line Trigger");
            draw_card_box(dc, rect(x, y, x + w, y + 480.0));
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
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 432.0, w,
                "Exclude Notch Window from Screen Capture & Screenshots",
                g.config.exclude_from_capture,
                SettingsAction::ToggleExcludeFromCapture,
                false,
            );
            y += 496.0;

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

            y = draw_card_header(dc, r, x, y, "Hover Bypass, Power Mode & Excluded Monitors");
            let mon_extra_h = if mons.len() > 1 { 64.0 } else { 0.0 };
            let pwr_card_h = 228.0 + mon_extra_h;
            draw_card_box(dc, rect(x, y, x + w, y + pwr_card_h));
            draw_text_aligned(
                dc,
                &r.f_body,
                "Hover-Bypass Modifier Key (Hold to Skip Top-Edge Open on Tabs)",
                rect(x + 16.0, y + 6.0, x + w - 16.0, y + 32.0),
                rgba(244, 244, 248, 1.0),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let hbm_gap = 8.0_f32;
            let hbm_w = (w - 32.0 - hbm_gap * 3.0) / 4.0;
            for (idx, bm) in HoverBypassModifier::ALL.into_iter().enumerate() {
                let bx = x + 16.0 + idx as f32 * (hbm_w + hbm_gap);
                let br = rect(bx, y + 36.0, bx + hbm_w, y + 68.0);
                let sel = g.config.hover_bypass_modifier == bm;
                fill_rounded(
                    dc,
                    br,
                    9.0,
                    if sel { rgba(10, 132, 255, 0.90) } else { rgba(26, 26, 29, 1.0) },
                );
                draw_text_aligned(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    bm.label(),
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: hbm_w,
                    h: 32.0,
                    action: SettingsAction::SetHoverBypassModifier(bm),
                    slider: None,
                });
            }
            draw_row_divider(dc, x, y + 78.0, w);
            draw_text_aligned(
                dc,
                &r.f_body,
                "Notch Power Mode (Animation & Battery Profile)",
                rect(x + 16.0, y + 84.0, x + w - 16.0, y + 110.0),
                rgba(244, 244, 248, 1.0),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let pm_gap = 8.0_f32;
            let pm_w = (w - 32.0 - pm_gap * 2.0) / 3.0;
            for (idx, pm) in NotchPowerMode::ALL.into_iter().enumerate() {
                let bx = x + 16.0 + idx as f32 * (pm_w + pm_gap);
                let br = rect(bx, y + 114.0, bx + pm_w, y + 150.0);
                let sel = g.config.notch_power_mode == pm;
                fill_rounded(
                    dc,
                    br,
                    9.0,
                    if sel {
                        if pm == NotchPowerMode::UltraBatterySaver {
                            rgba(16, 185, 129, 0.86)
                        } else {
                            rgba(10, 132, 255, 0.90)
                        }
                    } else {
                        rgba(26, 26, 29, 1.0)
                    },
                );
                draw_text_aligned(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    pm.label(),
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: pm_w,
                    h: 36.0,
                    action: SettingsAction::SetNotchPowerMode(pm),
                    slider: None,
                });
            }
            draw_text_aligned(
                dc,
                &r.f_small,
                g.config.notch_power_mode.description(),
                rect(x + 16.0, y + 151.0, x + w - 16.0, y + 166.0),
                rgba(156, 166, 186, 0.90),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y + 166.0,
                w,
                "Auto Ultra Battery Saver When Laptop Runs on Battery (DC)",
                g.config.auto_battery_saver_on_dc,
                SettingsAction::ToggleAutoBatterySaverDc,
                mons.len() > 1,
            );
            if mons.len() > 1 {
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    "Exclude Monitors from Follow Active Monitor:",
                    rect(x + 16.0, y + 216.0, x + w - 16.0, y + 236.0),
                    rgba(182, 190, 210, 0.92),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                let ex_gap = 8.0_f32;
                let ex_n = mons.len().clamp(1, 4);
                let ex_w = (w - 32.0 - ex_gap * (ex_n as f32 - 1.0)) / ex_n as f32;
                for (mi, mon) in mons.iter().enumerate() {
                    let is_ex = crate::win32::fullscreen::is_monitor_excluded(
                        mon,
                        mi,
                        &g.config.excluded_monitors,
                    );
                    let bx = x + 16.0 + mi as f32 * (ex_w + ex_gap);
                    let br = rect(bx, y + 240.0, bx + ex_w, y + 272.0);
                    fill_rounded(
                        dc,
                        br,
                        8.0,
                        if is_ex { rgba(244, 63, 94, 0.24) } else { rgba(26, 26, 29, 1.0) },
                    );
                    if is_ex {
                        stroke_rounded(dc, br, 8.0, rgba(244, 63, 94, 0.78), 1.0);
                    }
                    let lbl = if is_ex {
                        format!("Display {} Excluded", mi + 1)
                    } else {
                        format!("Allow Display {}", mi + 1)
                    };
                    draw_text_aligned(
                        dc,
                        &r.f_small,
                        &lbl,
                        br,
                        if is_ex { rgba(254, 202, 202, 1.0) } else { rgba(212, 216, 228, 0.90) },
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        true,
                    );
                    g.hit_boxes.push(HitBox {
                        x: br.left,
                        y: br.top,
                        w: ex_w,
                        h: 32.0,
                        action: SettingsAction::ToggleMonitorExcluded(mi),
                        slider: None,
                    });
                }
            }
            y += pwr_card_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Notch Width / Size Preset");
            draw_card_box(dc, rect(x, y, x + w, y + 66.0));
            let sp_gap = 8.0_f32;
            let sp_w = (w - 32.0 - sp_gap * 2.0) / 3.0;
            for (idx, sp) in config::NotchSizePreset::ALL.into_iter().enumerate() {
                let bx = x + 16.0 + idx as f32 * (sp_w + sp_gap);
                let br = rect(bx, y + 14.0, bx + sp_w, y + 50.0);
                let sel = g.config.notch_size_preset == sp;
                fill_rounded(
                    dc,
                    br,
                    9.0,
                    if sel { rgba(10, 132, 255, 0.90) } else { rgba(26, 26, 29, 1.0) },
                );
                draw_text_aligned(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    sp.label(),
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: sp_w,
                    h: 36.0,
                    action: SettingsAction::SetNotchSizePreset(sp),
                    slider: None,
                });
            }
            y += 82.0;

            y = draw_card_header(dc, r, x, y, "Per-App Auto-Hide (.exe Blocklist)");
            let cols = 3usize;
            let n_chips = g.config.hidden_apps.len();
            let chip_rows = if n_chips == 0 { 1 } else { n_chips.div_ceil(cols) };
            let app_card_h = 62.0 + chip_rows as f32 * 34.0 + 8.0;
            draw_card_box(dc, rect(x, y, x + w, y + app_card_h));
            let inp_w = (w - 118.0).max(120.0);
            let inp_r = rect(x + 14.0, y + 12.0, x + 14.0 + inp_w, y + 46.0);
            let inp_foc = g.focused == EditField::HiddenAppInput;
            fill_rounded(dc, inp_r, 8.0, rgba(10, 10, 13, 1.0));
            stroke_rounded(
                dc,
                inp_r,
                8.0,
                if inp_foc { rgba(56, 189, 248, 0.90) } else { rgba(255, 255, 255, 0.10) },
                if inp_foc { 1.4 } else { 1.0 },
            );
            let inp_txt = if g.hidden_app_buf.is_empty() {
                "Type process name (e.g. vlc.exe, obs64.exe)"
            } else {
                g.hidden_app_buf.as_str()
            };
            draw_text_aligned(
                dc,
                &r.f_small,
                inp_txt,
                rect(inp_r.left + 10.0, inp_r.top, inp_r.right - 10.0, inp_r.bottom),
                if g.hidden_app_buf.is_empty() { rgba(130, 136, 154, 0.80) } else { rgba(244, 244, 248, 0.96) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            g.hit_boxes.push(HitBox {
                x: inp_r.left,
                y: inp_r.top,
                w: inp_r.right - inp_r.left,
                h: 34.0,
                action: SettingsAction::FocusField(EditField::HiddenAppInput),
                slider: None,
            });
            let add_r = rect(inp_r.right + 10.0, y + 12.0, x + w - 14.0, y + 46.0);
            fill_rounded(dc, add_r, 8.0, rgba(10, 132, 255, 0.88));
            draw_text_aligned(dc, &r.f_bold, "Add App", add_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox {
                x: add_r.left,
                y: add_r.top,
                w: add_r.right - add_r.left,
                h: 34.0,
                action: SettingsAction::AddHiddenApp,
                slider: None,
            });
            let chips_y = y + 58.0;
            if g.config.hidden_apps.is_empty() {
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    "No hidden apps configured yet. Notch & side islands stay visible everywhere except fullscreen apps.",
                    rect(x + 16.0, chips_y, x + w - 16.0, chips_y + 28.0),
                    rgba(148, 163, 184, 0.82),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
            } else {
                let chip_gap = 8.0_f32;
                let chip_w = ((w - 28.0 - chip_gap * (cols as f32 - 1.0)) / cols as f32).max(80.0);
                for idx in 0..g.config.hidden_apps.len() {
                    let row = idx / cols;
                    let col = idx % cols;
                    let cx0 = x + 14.0 + col as f32 * (chip_w + chip_gap);
                    let cy0 = chips_y + row as f32 * 34.0;
                    let cr = rect(cx0, cy0, cx0 + chip_w, cy0 + 28.0);
                    fill_rounded(dc, cr, 8.0, rgba(26, 26, 30, 1.0));
                    stroke_rounded(dc, cr, 8.0, rgba(255, 255, 255, 0.12), 1.0);
                    let lbl = format!("×  {}", g.config.hidden_apps[idx]);
                    draw_text_aligned(dc, &r.f_small, &lbl, cr, rgba(244, 244, 248, 0.94), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    g.hit_boxes.push(HitBox {
                        x: cr.left,
                        y: cr.top,
                        w: chip_w,
                        h: 28.0,
                        action: SettingsAction::RemoveHiddenApp(idx),
                        slider: None,
                    });
                }
            }
            y += app_card_h + 16.0;
    y
}

pub(super) unsafe fn draw_appearance(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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
                    if let Some(cam_dot) = solid_brush(dc, rgba(48, 209, 88, 0.88 + 0.12 * morph)) {
                        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(ncx - nw * 0.5 + 10.0, nt + nh * 0.5), radiusX: 2.2, radiusY: 2.2 }, &*cam_dot);
                    }
                    if let Some(mic_dot) = solid_brush(dc, rgba(255, 159, 10, 0.86)) {
                        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(ncx - nw * 0.5 + 17.5, nt + nh * 0.5), radiusX: 2.2, radiusY: 2.2 }, &*mic_dot);
                    }
                }
                draw_text_aligned(dc, &r.f_bold, title_lbl, rect(cx0 + 14.0, y + 76.0, cx0 + card_w - 14.0, y + 97.0), rgba(248, 250, 252, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &r.f_small, sub_lbl, rect(cx0 + 14.0, y + 97.0, cx0 + card_w - 14.0, y + 118.0), rgba(162, 168, 186, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                g.hit_boxes.push(HitBox { x: cr.left, y: cr.top, w: card_w, h: shape_h, action: SettingsAction::SetShapeMode(mode), slider: None });
            }
            y += shape_h + 16.0;

            y = draw_card_header(dc, r, x, y, "OLED Classic Solid Black & Media-Only Ambient Glow");
            draw_card_box(dc, rect(x, y, x + w, y + 150.0));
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
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 102.0, w,
                "OLED Burn-In Pixel Shift (Subtle 1–2px Slow Idle Orbit)",
                g.config.oled_pixel_shift_enabled,
                SettingsAction::ToggleOledPixelShift,
                false,
            );
            y += 166.0;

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
                if let Some(br) = solid_brush(dc, rgba(rgb[0], rgb[1], rgb[2], 1.0)) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 10.0, radiusY: 10.0 }, &*br);
                }
                if sel {
                    if let Some(ring) = solid_brush(dc, rgba(10, 132, 255, 1.0)) {
                        dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 13.0, radiusY: 13.0 }, &*ring, 1.8, None);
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
                if let Some(br) = solid_brush(dc, rgba(rgb[0], rgb[1], rgb[2], 1.0)) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 10.0, radiusY: 10.0 }, &*br);
                }
                if sel {
                    if let Some(ring) = solid_brush(dc, rgba(255, 255, 255, 0.96)) {
                        dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 12.5, radiusY: 12.5 }, &*ring, 1.8, None);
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

            // OLED Themes, Custom Accent HEX Picker, Corner Shape Presets, Density & Dot Grid
            y = draw_card_header(dc, r, x, y, "OLED Themes, Accent HEX Picker, Corners & Density");
            let theme_card_h = 316.0_f32;
            draw_card_box(dc, rect(x, y, x + w, y + theme_card_h));

            // 1. Theme selector
            draw_text_aligned(
                dc,
                &r.f_small,
                "OLED Theme:",
                rect(x + 16.0, y + 10.0, x + 130.0, y + 40.0),
                rgba(200, 206, 224, 0.92),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let th_w = ((w - 146.0 - 12.0) / 3.0).max(80.0);
            for (ti, th) in config::ThemeKind::ALL.into_iter().enumerate() {
                let bx = x + 134.0 + ti as f32 * (th_w + 6.0);
                let br = rect(bx, y + 10.0, bx + th_w, y + 40.0);
                let sel = g.config.theme == th;
                fill_rounded(
                    dc,
                    br,
                    8.0,
                    if sel { rgba(139, 92, 246, 0.88) } else { rgba(26, 26, 29, 1.0) },
                );
                draw_text_aligned(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    th.label(),
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: th_w,
                    h: 30.0,
                    action: SettingsAction::SetThemeKind(th),
                    slider: None,
                });
            }
            draw_row_divider(dc, x + 14.0, y + 50.0, w - 28.0);

            // 2. Notch Corner Preset selector
            draw_text_aligned(
                dc,
                &r.f_small,
                "Corner Preset:",
                rect(x + 16.0, y + 58.0, x + 130.0, y + 88.0),
                rgba(200, 206, 224, 0.92),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            for (ci, cp) in config::NotchCornerPreset::ALL.into_iter().enumerate() {
                let bx = x + 134.0 + ci as f32 * (th_w + 6.0);
                let br = rect(bx, y + 58.0, bx + th_w, y + 88.0);
                let sel = g.config.notch_corner_preset == cp;
                fill_rounded(
                    dc,
                    br,
                    8.0,
                    if sel { rgba(10, 132, 255, 0.88) } else { rgba(26, 26, 29, 1.0) },
                );
                draw_text_aligned(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    cp.label(),
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: th_w,
                    h: 30.0,
                    action: SettingsAction::SetNotchCornerPreset(cp),
                    slider: None,
                });
            }
            draw_row_divider(dc, x + 14.0, y + 98.0, w - 28.0);

            // 3. UI Density selector
            draw_text_aligned(
                dc,
                &r.f_small,
                "Display Density:",
                rect(x + 16.0, y + 106.0, x + 130.0, y + 136.0),
                rgba(200, 206, 224, 0.92),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let dn_w = ((w - 146.0 - 8.0) * 0.5).max(90.0);
            for (di, dn) in config::UiDensity::ALL.into_iter().enumerate() {
                let bx = x + 134.0 + di as f32 * (dn_w + 8.0);
                let br = rect(bx, y + 106.0, bx + dn_w, y + 136.0);
                let sel = g.config.ui_density == dn;
                fill_rounded(
                    dc,
                    br,
                    8.0,
                    if sel { rgba(16, 185, 129, 0.86) } else { rgba(26, 26, 29, 1.0) },
                );
                draw_text_aligned(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    dn.label(),
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: dn_w,
                    h: 30.0,
                    action: SettingsAction::SetUiDensity(dn),
                    slider: None,
                });
            }
            draw_row_divider(dc, x + 14.0, y + 144.0, w - 28.0);

            // 4. Optional Subtle Dot Grid toggle
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y + 148.0,
                w,
                "Subtle Architectural Dot Grid (Widgets & Ask AI)",
                g.config.subtle_dot_grid_enabled,
                SettingsAction::ToggleSubtleDotGrid,
                true,
            );

            // 5. Curated Swatches + #RRGGBB HEX Picker + Reset
            let hx_y = y + 206.0;
            draw_text_aligned(
                dc,
                &r.f_small,
                "Custom Accent HEX (#RRGGBB):",
                rect(x + 16.0, hx_y, x + 220.0, hx_y + 24.0),
                rgba(200, 206, 224, 0.92),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            for (si, (_name, hex_s)) in config::OLED_ACCENT_SWATCHES.iter().enumerate() {
                if let Some(rgb) = config::parse_hex_rgb(hex_s) {
                    let cx_s = x + w - 242.0 + si as f32 * 28.0;
                    let cy_s = hx_y + 12.0;
                    let sel = g
                        .config
                        .custom_accent_hex
                        .as_deref()
                        .is_some_and(|cur| cur.eq_ignore_ascii_case(hex_s));
                    if let Some(br) = solid_brush(dc, rgba(rgb[0], rgb[1], rgb[2], 1.0)) {
                        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 9.0, radiusY: 9.0 }, &*br);
                    }
                    if sel {
                        if let Some(ring) = solid_brush(dc, rgba(255, 255, 255, 0.96)) {
                            dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 11.5, radiusY: 11.5 }, &*ring, 1.6, None);
                        }
                    }
                    g.hit_boxes.push(HitBox {
                        x: cx_s - 12.0,
                        y: cy_s - 12.0,
                        w: 24.0,
                        h: 24.0,
                        action: SettingsAction::SetCustomAccentHex(Some((*hex_s).to_string())),
                        slider: None,
                    });
                }
            }

            let hex_in_r = rect(x + 16.0, hx_y + 38.0, x + 216.0, hx_y + 72.0);
            let hex_foc = g.focused == EditField::CustomAccentHex;
            fill_rounded(dc, hex_in_r, 8.0, rgba(10, 10, 13, 1.0));
            stroke_rounded(
                dc,
                hex_in_r,
                8.0,
                if hex_foc { rgba(139, 92, 246, 0.92) } else { rgba(255, 255, 255, 0.12) },
                if hex_foc { 1.4 } else { 1.0 },
            );
            let hex_disp = if g.custom_accent_hex_buf.is_empty() {
                "#RRGGBB (e.g. #3B82F6)"
            } else {
                g.custom_accent_hex_buf.as_str()
            };
            draw_text_aligned(
                dc,
                &r.f_small,
                hex_disp,
                rect(hex_in_r.left + 10.0, hex_in_r.top, hex_in_r.right - 10.0, hex_in_r.bottom),
                if g.custom_accent_hex_buf.is_empty() { rgba(130, 136, 154, 0.80) } else { rgba(244, 244, 248, 0.96) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            g.hit_boxes.push(HitBox {
                x: hex_in_r.left,
                y: hex_in_r.top,
                w: 200.0,
                h: 34.0,
                action: SettingsAction::FocusField(EditField::CustomAccentHex),
                slider: None,
            });
            let apply_r = rect(x + 226.0, hx_y + 38.0, x + 312.0, hx_y + 72.0);
            fill_rounded(dc, apply_r, 8.0, rgba(139, 92, 246, 0.88));
            draw_text_aligned(dc, &r.f_bold, "Apply", apply_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox {
                x: apply_r.left,
                y: apply_r.top,
                w: 86.0,
                h: 34.0,
                action: SettingsAction::ApplyCustomAccentHex,
                slider: None,
            });
            let rst_hex_r = rect(x + 322.0, hx_y + 38.0, x + 436.0, hx_y + 72.0);
            fill_rounded(dc, rst_hex_r, 8.0, rgba(28, 29, 34, 0.95));
            draw_text_aligned(dc, &r.f_small, "Reset Default", rst_hex_r, rgba(220, 224, 236, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox {
                x: rst_hex_r.left,
                y: rst_hex_r.top,
                w: 114.0,
                h: 34.0,
                action: SettingsAction::SetCustomAccentHex(None),
                slider: None,
            });

            y += theme_card_h + 16.0;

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
                if let Some(br) = solid_brush(dc, rgba(sw[0], sw[1], sw[2], 1.0)) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(px_s + 14.0, py + 20.0), radiusX: 6.5, radiusY: 6.5 }, &*br);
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
                    if let Some(br) = solid_brush(dc, rgba(rgb[0], rgb[1], rgb[2], 1.0)) {
                        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(sx, sy), radiusX: 9.5, radiusY: 9.5 }, &*br);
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
            draw_card_box(dc, rect(x, y, x + w, y + 240.0));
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
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 192.0, w,
                "Bouncy Spring Overshoot & Elastic Edge Pull (Main + Side Islands)",
                g.config.bouncy_animations_enabled,
                SettingsAction::ToggleBouncyAnimations,
                false,
            );
            y += 256.0;
    y
}

pub(super) unsafe fn draw_pages(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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

            y = draw_card_header(dc, r, x, y, "Tab Open Behavior");
            let def_card_h = 136.0_f32;
            draw_card_box(dc, rect(x, y, x + w, y + def_card_h));
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y,
                w,
                "Remember Last Active Tab on Reopen (Off = Always Open Default Tab)",
                g.config.remember_last_tab,
                SettingsAction::ToggleRememberLastTab,
                true,
            );
            draw_text_aligned(
                dc,
                &r.f_small,
                "Default Open Tab (Used When Remember Last Active Tab Is Off):",
                rect(x + 16.0, y + 52.0, x + w - 16.0, y + 72.0),
                rgba(182, 190, 210, 0.92),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let dt_gap = 6.0_f32;
            let dt_n = PageId::ALL.len();
            let dt_w = (w - 32.0 - dt_gap * (dt_n as f32 - 1.0)) / dt_n as f32;
            for (di, pid) in PageId::ALL.into_iter().enumerate() {
                let bx = x + 16.0 + di as f32 * (dt_w + dt_gap);
                let br = rect(bx, y + 78.0, bx + dt_w, y + 112.0);
                let sel = g.config.default_open_tab == pid;
                fill_rounded(
                    dc,
                    br,
                    8.0,
                    if sel { rgba(34, 197, 94, 0.84) } else { rgba(26, 26, 29, 1.0) },
                );
                draw_text_aligned(
                    dc,
                    if sel { &r.f_bold } else { &r.f_small },
                    pid.label(),
                    br,
                    rgba(255, 255, 255, if sel { 1.0 } else { 0.82 }),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: dt_w,
                    h: 34.0,
                    action: SettingsAction::SetDefaultOpenTab(pid),
                    slider: None,
                });
            }
            y += def_card_h + 16.0;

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
    y
}

pub(super) unsafe fn draw_widgets(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
    g.config.normalize_widgets();
    let detached_cnt = g.config.widgets.iter().filter(|ws| ws.enabled && ws.detached).count();

    y = draw_card_header(dc, r, x, y, "FLOATING DESKTOP WIDGETS");
    let top_h = 54.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + top_h));
    draw_text_aligned(
        dc,
        &r.f_bold,
        &format!("{detached_cnt} detached widget(s) active on desktop"),
        rect(x + 16.0, y + 6.0, x + w - 250.0, y + 28.0),
        rgba(244, 244, 248, 0.96),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    draw_text_aligned(
        dc,
        &r.f_small,
        "Drag cards in the Widgets tab or toggle Float below",
        rect(x + 16.0, y + 28.0, x + w - 250.0, y + 48.0),
        rgba(155, 162, 182, 0.88),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    let dock_r = rect(x + w - 236.0, y + 12.0, x + w - 122.0, y + 42.0);
    fill_rounded(
        dc,
        dock_r,
        9.0,
        if detached_cnt > 0 { rgba(56, 189, 248, 0.24) } else { rgba(26, 26, 30, 1.0) },
    );
    draw_text_aligned(
        dc,
        &r.f_small,
        "Dock All Widgets",
        dock_r,
        if detached_cnt > 0 { rgba(186, 230, 253, 0.98) } else { rgba(140, 146, 164, 0.72) },
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    g.hit_boxes.push(HitBox {
        x: dock_r.left,
        y: dock_r.top,
        w: dock_r.right - dock_r.left,
        h: 30.0,
        action: SettingsAction::DockAllWidgets,
        slider: None,
    });
    let rst_r = rect(x + w - 114.0, y + 12.0, x + w - 12.0, y + 42.0);
    fill_rounded(dc, rst_r, 9.0, rgba(26, 26, 30, 1.0));
    draw_text_aligned(
        dc,
        &r.f_small,
        "Reset Order",
        rst_r,
        rgba(220, 224, 234, 0.92),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    g.hit_boxes.push(HitBox {
        x: rst_r.left,
        y: rst_r.top,
        w: rst_r.right - rst_r.left,
        h: 30.0,
        action: SettingsAction::ResetWidgetsOrder,
        slider: None,
    });
    y += top_h + 16.0;

    y = draw_card_header(dc, r, x, y, "SNAP-GRID BENTO POOL (Show / Hide · Reorder · Float)");
    let row_h = 54.0_f32;
    let total_h = (g.config.widgets.len() as f32) * row_h + 4.0;
    draw_card_box(dc, rect(x, y, x + w, y + total_h));
    let snapshot = g.config.widgets.clone();
    for (idx, wc) in snapshot.iter().enumerate() {
        let ry = y + idx as f32 * row_h;
        let num_r = rect(x + 14.0, ry + 15.0, x + 36.0, ry + 37.0);
        fill_rounded(
            dc,
            num_r,
            6.0,
            if wc.enabled { rgba(56, 189, 248, 0.18) } else { rgba(40, 42, 50, 0.60) },
        );
        draw_text_aligned(
            dc,
            &r.f_small,
            &format!("{}", idx + 1),
            num_r,
            if wc.enabled { rgba(125, 211, 252, 1.0) } else { rgba(140, 145, 162, 0.72) },
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        let sub = match wc.id {
            config::WidgetId::ConnectedDevicesBattery => "Auto-hides unless >= 1 BT peripheral battery is detected",
            config::WidgetId::PowerPerformance => "Win32 Power Plan + Notch Power Mode switcher",
            config::WidgetId::CodingAgentsDevStatus => "agy / cargo active monitor, timer & optional note",
            config::WidgetId::QuickNotesScratchpad => "3-line notes peek synced with Shelf Notes",
            config::WidgetId::Weather => "Local weather temp, sky status & city",
            config::WidgetId::Clock => "Live time, date, Day/Night & day progress bar",
            config::WidgetId::SystemVitals => "CPU / RAM / GPU / BAT rings & Nens process stats",
            config::WidgetId::QuickActions => "Mute Mic, Lock PC, DND & Bluetooth shortcuts",
        };
        draw_text_aligned(
            dc,
            &r.f_bold,
            wc.id.label(),
            rect(x + 44.0, ry + 6.0, x + w - 260.0, ry + 26.0),
            rgba(244, 244, 248, if wc.enabled { 1.0 } else { 0.52 }),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        draw_text_aligned(
            dc,
            &r.f_small,
            sub,
            rect(x + 44.0, ry + 27.0, x + w - 260.0, ry + 48.0),
            rgba(155, 162, 182, if wc.enabled { 0.90 } else { 0.45 }),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );

        // Up / Down arrows
        let up_r = rect(x + w - 252.0, ry + 14.0, x + w - 226.0, ry + 40.0);
        fill_rounded(dc, up_r, 7.0, rgba(26, 26, 30, 1.0));
        draw_text_aligned(dc, &r.f_small, "↑", up_r, rgba(226, 232, 240, if idx > 0 { 0.94 } else { 0.30 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: up_r.left, y: up_r.top, w: 26.0, h: 26.0, action: SettingsAction::MoveWidgetUp(wc.id), slider: None });

        let dn_r = rect(x + w - 222.0, ry + 14.0, x + w - 196.0, ry + 40.0);
        fill_rounded(dc, dn_r, 7.0, rgba(26, 26, 30, 1.0));
        draw_text_aligned(dc, &r.f_small, "↓", dn_r, rgba(226, 232, 240, if idx + 1 < snapshot.len() { 0.94 } else { 0.30 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: dn_r.left, y: dn_r.top, w: 26.0, h: 26.0, action: SettingsAction::MoveWidgetDown(wc.id), slider: None });

        // Float / Dock toggle pill
        let fl_r = rect(x + w - 190.0, ry + 14.0, x + w - 126.0, ry + 40.0);
        fill_rounded(dc, fl_r, 8.0, if wc.detached { rgba(56, 189, 248, 0.28) } else { rgba(26, 26, 30, 1.0) });
        draw_text_aligned(
            dc,
            &r.f_small,
            if wc.detached { "Floating" } else { "Float" },
            fl_r,
            if wc.detached { rgba(186, 230, 253, 1.0) } else { rgba(212, 214, 224, 0.88) },
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        g.hit_boxes.push(HitBox { x: fl_r.left, y: fl_r.top, w: 64.0, h: 26.0, action: SettingsAction::ToggleWidgetDetached(wc.id), slider: None });

        // Always on Top toggle pill (for floating state)
        let top_r = rect(x + w - 120.0, ry + 14.0, x + w - 66.0, ry + 40.0);
        fill_rounded(dc, top_r, 8.0, if wc.always_on_top { rgba(34, 197, 94, 0.22) } else { rgba(26, 26, 30, 1.0) });
        draw_text_aligned(
            dc,
            &r.f_small,
            if wc.always_on_top { "Top" } else { "Norm" },
            top_r,
            if wc.always_on_top { rgba(134, 239, 172, 0.96) } else { rgba(161, 161, 175, 0.82) },
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        g.hit_boxes.push(HitBox { x: top_r.left, y: top_r.top, w: 54.0, h: 26.0, action: SettingsAction::ToggleWidgetAlwaysOnTop(wc.id), slider: None });

        // Enable iOS toggle switch
        let sw_x = x + w - 56.0;
        let sw_y = ry + 15.0;
        fill_rounded(dc, rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0), 12.0, if wc.enabled { rgba(52, 199, 89, 1.0) } else { rgba(58, 61, 74, 1.0) });
        let knob_x = if wc.enabled { sw_x + 20.0 } else { sw_x + 2.0 };
        fill_rounded(dc, rect(knob_x, sw_y + 2.0, knob_x + 20.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
        g.hit_boxes.push(HitBox { x: sw_x - 4.0, y: ry + 4.0, w: 54.0, h: row_h - 8.0, action: SettingsAction::ToggleWidgetEnabled(wc.id), slider: None });

        if idx + 1 < snapshot.len() {
            draw_row_divider(dc, x, ry + row_h, w);
        }
    }
    y += total_h + 16.0;

    y = draw_card_header(dc, r, x, y, "CODING AGENTS & DEV STATUS NOTE / LOCAL FILE");
    let dev_h = 108.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + dev_h));
    draw_text_aligned(dc, &r.f_small, "Custom Status Note:", rect(x + 16.0, y + 10.0, x + 170.0, y + 40.0), rgba(196, 202, 218, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let note_r = rect(x + 174.0, y + 10.0, x + w - 16.0, y + 40.0);
    let note_foc = g.focused == EditField::DevStatusNote;
    fill_rounded(dc, note_r, 8.0, rgba(24, 24, 28, 1.0));
    stroke_rounded(dc, note_r, 8.0, if note_foc { rgba(10, 132, 255, 0.92) } else { rgba(255, 255, 255, 0.08) }, if note_foc { 1.3 } else { 1.0 });
    let note_disp = if g.config.dev_status_custom_note.is_empty() {
        "Optional note or quota reminder..."
    } else {
        g.config.dev_status_custom_note.as_str()
    };
    draw_text_aligned(
        dc,
        &r.f_small,
        note_disp,
        rect(note_r.left + 10.0, note_r.top, note_r.right - 10.0, note_r.bottom),
        if g.config.dev_status_custom_note.is_empty() { rgba(130, 136, 154, 0.78) } else { rgba(244, 244, 248, 0.96) },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    g.hit_boxes.push(HitBox { x: note_r.left, y: note_r.top, w: note_r.right - note_r.left, h: 30.0, action: SettingsAction::FocusField(EditField::DevStatusNote), slider: None });

    draw_text_aligned(dc, &r.f_small, "Optional Status File Path:", rect(x + 16.0, y + 58.0, x + 170.0, y + 88.0), rgba(196, 202, 218, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let path_r = rect(x + 174.0, y + 58.0, x + w - 16.0, y + 88.0);
    let path_foc = g.focused == EditField::DevStatusFilePath;
    fill_rounded(dc, path_r, 8.0, rgba(24, 24, 28, 1.0));
    stroke_rounded(dc, path_r, 8.0, if path_foc { rgba(10, 132, 255, 0.92) } else { rgba(255, 255, 255, 0.08) }, if path_foc { 1.3 } else { 1.0 });
    let path_disp = if g.config.dev_status_file_path.is_empty() {
        "Optional path to a 1-line status text file..."
    } else {
        g.config.dev_status_file_path.as_str()
    };
    draw_text_aligned(
        dc,
        &r.f_small,
        path_disp,
        rect(path_r.left + 10.0, path_r.top, path_r.right - 10.0, path_r.bottom),
        if g.config.dev_status_file_path.is_empty() { rgba(130, 136, 154, 0.78) } else { rgba(244, 244, 248, 0.96) },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    g.hit_boxes.push(HitBox { x: path_r.left, y: path_r.top, w: path_r.right - path_r.left, h: 30.0, action: SettingsAction::FocusField(EditField::DevStatusFilePath), slider: None });

    y + dev_h + 16.0
}
