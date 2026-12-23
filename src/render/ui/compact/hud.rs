use super::*;

pub(in crate::render::ui) unsafe fn draw_compact_hud(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    left: f32,
    pw: f32,
    ph: f32,
    fade: f32,
    hud: HudKind,
) {
    match hud {
        HudKind::Volume => {
            let shake_t = app.mute_shake_t.value;
            let shake_dx = if app.volume.muted {
                (shake_t * std::f32::consts::PI * 3.0).sin() * 3.5
            } else {
                0.0
            };
            draw_vector_speaker(
                dc,
                left + 22.0 + shake_dx,
                ph * 0.5,
                app.volume.muted,
                rgba(244, 244, 245, 0.9 * fade),
            );
            let vol_pct = app.volume_bar_t.value.clamp(0.0, 1.0) * 100.0;
            let bx = left + 38.0;
            let bw = (pw - 94.0).max(60.0);
            let by = ph * 0.5 - 3.0;
            fill_rounded(dc, rect(bx, by, bx + bw, by + 6.0), 3.0, rgba(255, 255, 255, 0.16 * fade));
            let fill_w = (bw * app.volume_bar_t.value.clamp(0.0, 1.0)).max(5.0);
            let col = if app.volume.muted { rgba(248, 113, 113, fade) } else { rgba(255, 255, 255, 0.92 * fade) };
            fill_rounded(dc, rect(bx, by, bx + fill_w, by + 6.0), 3.0, col);
            let num_r = rect(left + pw - 50.0, 0.0, left + pw - 12.0, ph);
            if app.volume.muted {
                draw_text_tabular(
                    gpu,
                    dc,
                    &gpu.styles.small,
                    "Mute",
                    num_r,
                    rgba(248, 113, 113, 0.95 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            } else {
                draw_per_digit_odometer(
                    gpu,
                    dc,
                    app,
                    101,
                    &gpu.styles.small,
                    &format!("{}%", vol_pct.round() as i32),
                    num_r,
                    rgba(255, 255, 255, 0.94 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                );
            }
            push_hit_special(app, cx, sc, bx - 4.0, 2.0, bw + 8.0, ph - 4.0, UiAction::SetVolumeRatio(app.volume.level), None, true, false);
        }
        HudKind::Battery => {
            let status = if app.battery.charging {
                "Charging".to_string()
            } else if app.battery.on_ac {
                "Plugged In".to_string()
            } else {
                "Battery".to_string()
            };
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &status,
                rect(left + 16.0, 0.0, left + pw - 106.0, ph),
                rgba(255, 255, 255, 0.95 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                102,
                &gpu.styles.small,
                &format!("{}%", app.battery.percent),
                rect(left + pw - 104.0, 0.0, left + pw - 64.0, ph),
                rgba(255, 255, 255, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
            let bx = left + pw - 58.0;
            let by = ph * 0.5 - 6.5;
            fill_rounded(dc, rect(bx, by, bx + 38.0, by + 13.0), 3.5, rgba(255, 255, 255, 0.16 * fade));
            fill_rounded(dc, rect(bx + 39.0, by + 3.5, bx + 42.0, by + 9.5), 1.5, rgba(255, 255, 255, 0.3 * fade));
            let pct = app.battery.percent as f32 / 100.0;
            let col = if app.battery.percent <= 20 && !app.battery.charging {
                rgba(248, 113, 113, fade)
            } else {
                rgba(52, 211, 153, fade)
            };
            fill_rounded(dc, rect(bx + 2.0, by + 2.0, bx + 2.0 + 34.0 * pct, by + 11.0), 2.5, col);
        }
        HudKind::Brightness => {
            let b_t = app.brightness_bar_t.value.clamp(0.0, 1.0);
            let base_tx = notch_base_tx(app, cx, sc);
            dc.SetTransform(&(scale_around_point(left + 22.0, ph * 0.5, lerp(0.84, 1.12, b_t)) * base_tx));
            draw_vector_sun(dc, left + 22.0, ph * 0.5, rgba(254, 240, 138, fade));
            dc.SetTransform(&base_tx);
            let bx = left + 38.0;
            let bw = (pw - 94.0).max(60.0);
            let by = ph * 0.5 - 3.0;
            fill_rounded(dc, rect(bx, by, bx + bw, by + 6.0), 3.0, rgba(255, 255, 255, 0.16 * fade));
            fill_rounded(dc, rect(bx, by, bx + (bw * b_t).max(6.0), by + 6.0), 3.0, rgba(255, 255, 255, 0.92 * fade));
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                103,
                &gpu.styles.small,
                &format!("{}%", (b_t * 100.0).round() as i32),
                rect(left + pw - 50.0, 0.0, left + pw - 12.0, ph),
                rgba(255, 255, 255, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
        }
        HudKind::KeyboardLayout => {
            let pill = rect(left + 12.0, ph * 0.5 - 10.5, left + 52.0, ph * 0.5 + 10.5);
            fill_rounded(dc, pill, 7.0, rgba(255, 255, 255, 0.14 * fade));
            let ft = app.kbd_flip_t.value.clamp(0.0, 1.0);
            let roll = 1.0 - (1.0 - ft).powi(3);
            let travel = 16.0;
            dc.PushAxisAlignedClip(&pill, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            if roll < 0.99 && !app.kbd_prev_short.is_empty() && app.kbd_prev_short != app.kbd_short {
                let out_y = -roll * travel;
                draw_text_aligned(
                    dc,
                    &gpu.styles.bold,
                    &app.kbd_prev_short,
                    rect(pill.left, pill.top + out_y, pill.right, pill.bottom + out_y),
                    rgba(255, 255, 255, (1.0 - roll) * 0.90 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
            }
            let in_y = (1.0 - roll) * travel;
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &app.kbd_short,
                rect(pill.left, pill.top + in_y, pill.right, pill.bottom + in_y),
                rgba(255, 255, 255, lerp(0.35, 1.0, roll) * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            dc.PopAxisAlignedClip();

            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &app.kbd_full,
                rect(left + 60.0, 0.0, left + pw - 14.0, ph),
                rgba(244, 244, 245, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
        HudKind::CapsLock => {
            let on = app.caps_lock_on;
            let badge = rect(left + 14.0, ph * 0.5 - 10.0, left + 58.0, ph * 0.5 + 10.0);
            fill_rounded(
                dc,
                badge,
                6.0,
                if on { rgba(255, 255, 255, 0.22 * fade) } else { rgba(255, 255, 255, 0.09 * fade) },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                if on { "CAPS" } else { "abc" },
                badge,
                if on { rgba(255, 255, 255, fade) } else { rgba(161, 161, 170, fade) },
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                if on { "Caps Lock On" } else { "Caps Lock Off" },
                rect(left + 66.0, 0.0, left + pw - 14.0, ph),
                rgba(255, 255, 255, 0.95 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
        HudKind::DeviceEvent => {
            if let Some(ev) = app.device_event.as_ref() {
                let accent = if ev.connected {
                    match ev.kind {
                        DeviceKind::Bluetooth => rgba(96, 165, 250, fade),
                        DeviceKind::Charger | DeviceKind::WiredPhone => rgba(52, 211, 153, fade),
                        DeviceKind::Usb => rgba(167, 243, 208, fade),
                    }
                } else {
                    rgba(248, 113, 113, fade)
                };
                let ic_cx = left + 22.0;
                let ic_cy = ph * 0.5;
                let halo = D2D1_COLOR_F { a: accent.a * 0.16, ..accent };
                fill_rounded(dc, rect(ic_cx - 11.0, ic_cy - 11.0, ic_cx + 11.0, ic_cy + 11.0), 11.0, halo);
                draw_vector_device(dc, ic_cx, ic_cy, ev.kind, accent);

                let friendly_name = if ev.kind == DeviceKind::WiredPhone {
                    friendly_phone_display_name(&ev.name)
                } else {
                    ev.name.clone()
                };
                let status_txt = if ev.kind == DeviceKind::WiredPhone {
                    if let Some(pct) = ev.battery_pct {
                        if ev.charging {
                            format!("{friendly_name} · Charging · {pct}% ⚡")
                        } else {
                            format!("{friendly_name} · USB · {pct}%")
                        }
                    } else if ev.connected {
                        format!("{friendly_name} · USB Connected")
                    } else {
                        format!("{friendly_name} · Unplugged")
                    }
                } else if ev.kind == DeviceKind::Bluetooth && ev.connected {
                    if let Some(pct) = ev.battery_pct {
                        format!("{friendly_name} · Connected · {pct}%")
                    } else {
                        format!("{friendly_name} · Connected")
                    }
                } else {
                    let verb = if ev.connected { "Connected" } else { "Disconnected" };
                    format!("{friendly_name} · {verb}")
                };

                let right_res = if ev.battery_pct.is_some() { 54.0 } else { 42.0 };
                draw_text_aligned(
                    dc,
                    &gpu.styles.bold,
                    &status_txt,
                    rect(left + 39.0, 0.0, left + pw - right_res, ph),
                    rgba(255, 255, 255, 0.96 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );

                if let Some(pct) = ev.battery_pct {
                    let ring_cx = left + pw - 24.0;
                    let ring_cy = ph * 0.5;
                    let ring_r = 9.0;
                    let ring_col = if ev.charging || ev.kind == DeviceKind::WiredPhone {
                        rgba(52, 211, 153, fade)
                    } else if pct <= 20 {
                        rgba(248, 113, 113, fade)
                    } else {
                        rgba(167, 243, 208, fade)
                    };
                    if let Ok(bg_b) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.14 * fade), None) {
                        dc.DrawEllipse(
                            &D2D1_ELLIPSE { point: Vector2::new(ring_cx, ring_cy), radiusX: ring_r, radiusY: ring_r },
                            &bg_b,
                            2.1,
                            None,
                        );
                    }
                    let sweep = (pct.clamp(4, 100) as f32 / 100.0) * std::f32::consts::TAU;
                    let steps = 22usize;
                    if let Ok(path) = gpu.d2d_factory.CreatePathGeometry() {
                        if let Ok(sink) = path.Open() {
                            let start_a = -std::f32::consts::FRAC_PI_2;
                            sink.BeginFigure(
                                Vector2::new(ring_cx + ring_r * start_a.cos(), ring_cy + ring_r * start_a.sin()),
                                D2D1_FIGURE_BEGIN_HOLLOW,
                            );
                            for si in 1..=steps {
                                let a = start_a + sweep * (si as f32 / steps as f32);
                                sink.AddLine(Vector2::new(ring_cx + ring_r * a.cos(), ring_cy + ring_r * a.sin()));
                            }
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                            let _ = sink.Close();
                            if let Ok(arc_b) = dc.CreateSolidColorBrush(&ring_col, None) {
                                dc.DrawGeometry(&path, &arc_b, 2.2, gpu.round_stroke.as_ref());
                            }
                        }
                    }
                    if ev.charging {
                        let bolt = if ((app.phase_radians * 2.0).sin() as f32 * 0.5 + 0.5) > 0.25 { fade } else { fade * 0.68 };
                        draw_vector_device(dc, ring_cx, ring_cy, DeviceKind::Charger, rgba(167, 243, 208, bolt));
                    } else {
                        draw_text_aligned(
                            dc,
                            &gpu.styles.caption,
                            &format!("{pct}"),
                            rect(ring_cx - 10.0, ring_cy - 8.0, ring_cx + 10.0, ring_cy + 8.0),
                            ring_col,
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                    }
                } else {
                    let tag = match ev.kind {
                        DeviceKind::Bluetooth => "BT",
                        DeviceKind::Charger => "PWR",
                        DeviceKind::Usb | DeviceKind::WiredPhone => "USB",
                    };
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        tag,
                        rect(left + pw - 42.0, 0.0, left + pw - 12.0, ph),
                        accent,
                        DWRITE_TEXT_ALIGNMENT_TRAILING,
                        true,
                    );
                }
            }
        }
        HudKind::OcrCopied => {
            let badge = rect(left + 12.0, ph * 0.5 - 9.5, left + 48.0, ph * 0.5 + 9.5);
            fill_rounded(dc, badge, 7.0, rgba(52, 211, 153, 0.22 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "OCR",
                badge,
                rgba(110, 231, 183, fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            let msg = if app.ocr_copied_preview.is_empty() {
                "Text copied".to_string()
            } else {
                format!("Text copied  ·  {}", app.ocr_copied_preview)
            };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &msg,
                rect(left + 56.0, 0.0, left + pw - 12.0, ph),
                rgba(255, 255, 255, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
        HudKind::TrackChange => {
            let (acc_r, acc_g, acc_b) = harmonized_accent(app);
            let art_sz = (ph - 12.0).clamp(22.0, 28.0);
            let art_r = rect(left + 12.0, (ph - art_sz) * 0.5, left + 12.0 + art_sz, (ph + art_sz) * 0.5);
            if let Some(bmp) = &gpu.media_art_bmp {
                draw_rounded_bitmap(dc, bmp, art_r, 6.0, fade);
            } else {
                fill_rounded(dc, art_r, 6.0, rgba_f(acc_r, acc_g, acc_b, 0.22 * fade));
                draw_vector_note(dc, art_r, rgba_f(acc_r, acc_g, acc_b, fade));
            }
            let tx_l = art_r.right + 10.0;
            let eq_x = left + pw - 34.0;
            let title = if app.media.title.is_empty() { "Now Playing" } else { &app.media.title };
            let sub = if app.media.artist.is_empty() { "Media" } else { &app.media.artist };
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                title,
                rect(tx_l, 4.0, eq_x - 8.0, 21.0),
                rgba(255, 255, 255, 0.97 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                sub,
                rect(tx_l, 20.0, eq_x - 8.0, 36.0),
                rgba_f(acc_r, acc_g, acc_b, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if app.config.visualizer_enabled {
                draw_mini_spectrum_styled(
                    dc,
                    &app.spectrum,
                    eq_x,
                    ph * 0.5 + 5.5,
                    app.media.is_playing,
                    app.config.visualizer_style,
                    app.phase_radians as f32,
                    app.is_ultra_battery_saver()
                        || app.config.motion_preset == MotionPreset::ReducedMotion,
                    rgba_f(acc_r, acc_g, acc_b, fade),
                    fade,
                );
            }
        }
        HudKind::DailyGlance => {
            let st = GetLocalTime();
            let greg = format_gregorian_short(st.wMonth as u32, st.wDay as u32);
            let greeting = match st.wHour {
                5..=11 => "Good Morning",
                12..=17 => "Good Afternoon",
                _ => "Good Evening",
            };
            draw_vector_crescent(dc, left + 20.0, ph * 0.5, rgba(110, 231, 183, fade));
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &format!("{greeting} · {greg}"),
                rect(left + 32.0, 0.0, left + pw * 0.66, ph),
                rgba(255, 255, 255, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let right_status = if let Some(w) = &app.local_weather {
                format!("{:.0}°C {}", w.temp_c, w.label)
            } else if let Some(snap) = &app.prayer.snapshot {
                format!("{} {}", snap.next_prayer.label(), snap.next_entry.format_12h())
            } else {
                "Nens Ready".to_string()
            };
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.small,
                &right_status,
                rect(left + pw * 0.58, 0.0, left + pw - 14.0, ph),
                rgba(167, 243, 208, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
        }
        HudKind::Dictation => {
            let dot_col = if app.dictation_processing {
                rgba(96, 165, 250, fade)
            } else {
                rgba(244, 63, 94, fade)
            };
            fill_rounded(dc, rect(left + 14.0, ph * 0.5 - 4.5, left + 23.0, ph * 0.5 + 4.5), 4.5, dot_col);
            let lbl = if app.dictation_processing {
                "Transcribing AR / EN...".to_string()
            } else {
                format!("Dictating {:.1}s", app.voice_visual.duration_secs)
            };
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.bold,
                &lbl,
                rect(left + 29.0, 0.0, left + pw - 116.0, ph),
                rgba(255, 255, 255, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            // Live amplitude bars
            let wave_x = left + pw - 114.0;
            let n_lvl = app.voice_visual.levels.len();
            for i in 0..5 {
                let raw_lvl = if n_lvl > 0 {
                    app.voice_visual.levels[n_lvl.saturating_sub(5 - i).min(n_lvl - 1)]
                } else {
                    0.25
                };
                let amp = (raw_lvl * 1.35 + ((i as f32 * 1.3 + app.edge_glow_phase * 2.5).sin().abs()) * 0.25).clamp(0.18, 1.0);
                let bh = 4.0 + amp * 12.0;
                let bx = wave_x + i as f32 * 5.0;
                fill_rounded(dc, rect(bx, ph * 0.5 - bh * 0.5, bx + 2.8, ph * 0.5 + bh * 0.5), 1.4, dot_col);
            }
            if !app.dictation_processing {
                let dr = rect(left + pw - 80.0, ph * 0.5 - 10.0, left + pw - 36.0, ph * 0.5 + 10.0);
                fill_rounded(dc, dr, 10.0, rgba(255, 255, 255, 0.16 * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Done", dr, rgba(255, 255, 255, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                push_hit(app, cx, sc, dr.left, dr.top, 44.0, 20.0, UiAction::DictationToggle);
            }
            let cr = rect(left + pw - 30.0, ph * 0.5 - 9.0, left + pw - 12.0, ph * 0.5 + 9.0);
            fill_rounded(dc, cr, 9.0, rgba(255, 255, 255, 0.12 * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "×", cr, rgba(255, 255, 255, 0.90 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            push_hit(app, cx, sc, cr.left, cr.top, 18.0, 18.0, UiAction::DictationCancel);
        }
        HudKind::PhoneTransfer => {
            let now = crate::app::get_tick_ms();
            if let Some((info, exp)) = app.phone_recv_banner.clone() {
                if now < exp && !app.phone_progress_snap.active {
                    let thumb_sz = (ph - 10.0).clamp(22.0, 30.0);
                    let tx0 = left + 10.0;
                    let ty0 = (ph - thumb_sz) * 0.5;
                    let tr = rect(tx0, ty0, tx0 + thumb_sz, ty0 + thumb_sz);
                    let ext_up = info
                        .path
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_uppercase())
                        .unwrap_or_default();
                    if let Some(bmp) = gpu
                        .get_or_load_shelf_thumb(&info.path, &ext_up)
                        .or_else(|| gpu.get_or_load_file_icon(&info.path))
                    {
                        draw_rounded_bitmap(dc, &bmp, tr, 6.0, fade);
                    } else {
                        fill_rounded(dc, tr, 6.0, rgba(52, 211, 153, 0.20 * fade));
                        draw_vector_device(dc, tx0 + thumb_sz * 0.5, ph * 0.5, DeviceKind::WiredPhone, rgba(167, 243, 208, fade));
                    }

                    let fbtn_r = rect(left + pw - 58.0, ph * 0.5 - 10.5, left + pw - 10.0, ph * 0.5 + 10.5);
                    let pbtn_r = rect(fbtn_r.left - 58.0, ph * 0.5 - 10.5, fbtn_r.left - 5.0, ph * 0.5 + 10.5);
                    let from_name = friendly_phone_display_name(&info.phone_name);
                    let msg_x = tr.right + 8.0;
                    let msg_r = (pbtn_r.left - 8.0).max(msg_x + 40.0);
                    draw_text_aligned(
                        dc,
                        &gpu.styles.bold,
                        &info.file_name,
                        rect(msg_x, 3.0, msg_r, ph * 0.54),
                        rgba(248, 250, 252, 0.98 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        &format!("Received from {from_name}"),
                        rect(msg_x, ph * 0.48, msg_r, ph - 3.0),
                        rgba(167, 243, 208, 0.88 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );

                    fill_rounded(dc, pbtn_r, 10.5, rgba(56, 189, 248, 0.26 * fade));
                    draw_text_aligned(dc, &gpu.styles.caption, "Preview", pbtn_r, rgba(224, 242, 254, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    push_hit(app, cx, sc, pbtn_r.left, pbtn_r.top, pbtn_r.right - pbtn_r.left, 21.0, UiAction::PhoneRecvPreview);

                    fill_rounded(dc, fbtn_r, 10.5, rgba(255, 255, 255, 0.14 * fade));
                    draw_text_aligned(dc, &gpu.styles.caption, "Folder", fbtn_r, rgba(255, 255, 255, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    push_hit(app, cx, sc, fbtn_r.left, fbtn_r.top, fbtn_r.right - fbtn_r.left, 21.0, UiAction::PhoneRecvOpenFolder);
                    return;
                }
            }

            let snap = app.phone_progress_snap.clone();
            let bar_frac = (snap.pct() as f32 / 100.0).clamp(0.0, 1.0);
            let is_err = snap.finished && !snap.success;
            let tint = if is_err {
                rgba(248, 113, 113, fade)
            } else if snap.finished && snap.success {
                rgba(52, 211, 153, fade)
            } else {
                rgba(56, 189, 248, fade)
            };
            let send_pulse = app.phone_send_anim_t.value.clamp(0.0, 1.0);
            let icon_lift = if snap.active {
                let phase = (app.spinner_radians * 1.4).sin() * 1.8 - send_pulse * 1.5;
                phase
            } else {
                0.0
            };
            if snap.active {
                paint_radial_glow(
                    dc,
                    left + 19.0,
                    ph * 0.5 + icon_lift,
                    12.0,
                    12.0,
                    rgba(56, 189, 248, (0.24 + 0.22 * send_pulse) * fade),
                );
                draw_circular_progress_ring(
                    dc,
                    left + 19.0,
                    ph * 0.5 + icon_lift,
                    7.5,
                    bar_frac.max(0.04),
                    2.1,
                    tint,
                    rgba(255, 255, 255, 0.16 * fade),
                );
            } else {
                fill_rounded(dc, rect(left + 12.0, ph * 0.5 - 4.0, left + 20.0, ph * 0.5 + 4.0), 4.0, tint);
            }
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.bold,
                &snap.pill_text(),
                rect(left + 32.0, 0.0, left + pw - 124.0, ph),
                rgba(248, 250, 252, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if snap.active {
                draw_per_digit_odometer(
                    gpu,
                    dc,
                    app,
                    118,
                    &gpu.styles.bold,
                    &format!("{}%", snap.pct()),
                    rect(left + pw - 116.0, 0.0, left + pw - 74.0, ph),
                    tint,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                );
            }
            let route_lbl = if is_err {
                "Details ›"
            } else if snap.via_route.is_empty() {
                "Phone Drop"
            } else {
                snap.via_route.as_str()
            };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                route_lbl,
                rect(left + pw - 78.0, 0.0, left + pw - 14.0, ph),
                tint,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
            if is_err {
                if let Some(eid) = app.last_error_notif_id {
                    push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::OpenErrorInInbox(eid));
                }
            }
            if snap.active {
                let track = rect(left + 26.0, ph - 5.0, left + pw - 16.0, ph - 2.5);
                fill_rounded(dc, track, 1.5, rgba(255, 255, 255, 0.12 * fade));
                let total_w = track.right - track.left;
                let anim_w = (total_w * bar_frac).max(10.0);
                fill_rounded(dc, rect(track.left, track.top, track.left + anim_w, track.bottom), 1.5, tint);
                // Moving orbital send beam along active transfer track
                let beam_t = ((app.spinner_radians * 0.45) % 1.0 + 1.0) % 1.0;
                let beam_x = track.left + beam_t * (total_w - 18.0).max(4.0);
                paint_radial_glow(dc, beam_x + 9.0, ph - 3.75, 14.0, 5.0, rgba(186, 230, 253, 0.48 * fade));
            }
        }
        HudKind::PhoneContinuity => {
            let now = crate::app::get_tick_ms();
            if let Some(b) = app.phone_notif_banner.clone() {
                if now < b.expires_ms {
                    let row1_h = if app.phone_notif_reply_open { 52.0 } else { ph };
                    let brand_rgb = if b.is_call {
                        (52, 211, 153)
                    } else {
                        notif_app_brand_rgb(&b.app_name)
                    };
                    let (acc_r, acc_g, acc_b) = harmonized_accent(app);
                    let strip_fallback = (
                        (acc_r * 255.0).round().clamp(0.0, 255.0) as u8,
                        (acc_g * 255.0).round().clamp(0.0, 255.0) as u8,
                        (acc_b * 255.0).round().clamp(0.0, 255.0) as u8,
                    );
                    let (sr, sg, sb) = if b.is_call {
                        (52, 211, 153)
                    } else {
                        resolve_notification_app_accent_rgb(&b.app_name, strip_fallback)
                    };
                    fill_rounded(
                        dc,
                        rect(left + 7.0, 8.0, left + 9.0, row1_h - 8.0),
                        1.0,
                        rgba(sr, sg, sb, 0.94 * fade),
                    );
                    let av_sz = 28.0_f32;
                    let av_x = left + 14.0;
                    let av_y = (row1_h - av_sz) * 0.5;
                    draw_notif_app_avatar(
                        gpu,
                        dc,
                        &b.app_name,
                        b.is_call,
                        brand_rgb,
                        rect(av_x, av_y, av_x + av_sz, av_y + av_sz),
                        fade,
                    );

                    let btn_y = (row1_h - 22.0) * 0.5;
                    let close_r = rect(left + pw - 32.0, btn_y, left + pw - 10.0, btn_y + 22.0);
                    let mut right_edge = close_r.left - 8.0;
                    if b.can_reply && !b.is_call && !app.phone_notif_reply_open {
                        let rep_r = rect(right_edge - 46.0, btn_y, right_edge, btn_y + 22.0);
                        let (rh, _) = app.control_anim(action_control_id(&UiAction::PhoneNotifStartReply));
                        fill_rounded(dc, rep_r, 11.0, rgba(26, 26, 29, lerp(0.88, 1.0, rh) * fade));
                        draw_text_aligned(dc, &gpu.styles.caption, "Reply", rep_r, rgba(248, 250, 252, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        push_hit(app, cx, sc, rep_r.left, rep_r.top, 46.0, 22.0, UiAction::PhoneNotifStartReply);
                        right_edge = rep_r.left - 10.0;
                    }

                    let (dh, _) = app.control_anim(action_control_id(&UiAction::PhoneNotifDismiss));
                    fill_rounded(dc, close_r, 11.0, rgba(26, 26, 29, lerp(0.85, 1.0, dh) * fade));
                    draw_text_aligned(dc, &gpu.styles.small, "×", close_r, rgba(226, 232, 240, lerp(0.76, 0.98, dh) * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    push_hit(app, cx, sc, close_r.left, close_r.top, 22.0, 22.0, UiAction::PhoneNotifDismiss);

                    let from_name = friendly_phone_display_name(&b.phone_name);
                    let msg_l = av_x + av_sz + 10.0;
                    let top_hdr = if b.is_call {
                        if b.title.is_empty() {
                            format!("Incoming Call · {}", b.app_name)
                        } else {
                            format!("Incoming Call · {}", b.title)
                        }
                    } else if b.title.is_empty() {
                        format!("{} · {}", b.app_name, from_name)
                    } else {
                        format!("{} · {}", b.title, b.app_name)
                    };
                    let sub_line = if b.body.is_empty() {
                        from_name.to_string()
                    } else {
                        b.body.clone()
                    };
                    let marquee_on = !app.is_ultra_battery_saver();
                    let container_moving = !app.pill_w.is_settled()
                        || app.pill_trans_active
                        || !app.pill_trans_t.is_settled()
                        || !app.expand_t.is_settled();
                    let marquee_speed = app.config.marquee_speed_px_s;
                    let cursor_in_pill = app.mouse_inside_notch || app.hovered;
                    let ctx_key = 0x4000_u64.wrapping_add(app.hud_event_rev);
                    let dst_h = rect(msg_l, 5.0, right_edge, row1_h * 0.50);
                    let hov_h = cursor_in_pill && cursor_in_logical_rect(app.cursor_pos, app.notch_top_y_dip, cx, sc, dst_h);
                    let mut trk_h = std::mem::take(&mut app.compact_marquee);
                    draw_text_marquee_tracked(
                        gpu,
                        dc,
                        &gpu.styles.bold,
                        &mut trk_h,
                        &top_hdr,
                        ctx_key,
                        dst_h,
                        rgba(248, 250, 252, 0.98 * fade),
                        now,
                        container_moving,
                        marquee_on,
                        marquee_speed,
                        hov_h,
                    );
                    app.compact_marquee = trk_h;
                    let dst_s = rect(msg_l, row1_h * 0.48, right_edge, row1_h - 5.0);
                    let hov_s = cursor_in_pill && cursor_in_logical_rect(app.cursor_pos, app.notch_top_y_dip, cx, sc, dst_s);
                    let mut trk_s = std::mem::take(&mut app.compact_sub_marquee);
                    draw_text_marquee_tracked(
                        gpu,
                        dc,
                        &gpu.styles.small,
                        &mut trk_s,
                        &sub_line,
                        ctx_key,
                        dst_s,
                        rgba(226, 232, 240, 0.88 * fade),
                        now,
                        container_moving,
                        marquee_on,
                        marquee_speed,
                        hov_s,
                    );
                    app.compact_sub_marquee = trk_s;

                    if app.phone_notif_reply_open && ph > 64.0 {
                        let bar_top = row1_h + 4.0;
                        let bar_bot = ph - 8.0;
                        let send_r = rect(left + pw - 74.0, bar_top, left + pw - 12.0, bar_bot);
                        let inp_r = rect(left + 14.0, bar_top, send_r.left - 8.0, bar_bot);
                        fill_rounded(dc, inp_r, 11.0, rgba(18, 18, 20, 0.98 * fade));
                        let caret = if (now / 480) % 2 == 0 && app.focused_field == FocusedField::NotificationReply { "|" } else { "" };
                        let (disp, col) = if app.notif_reply_text.is_empty() {
                            (format!("Reply to {}...{caret}", if b.title.is_empty() { &b.app_name } else { &b.title }), rgba(161, 161, 175, 0.72 * fade))
                        } else {
                            (format!("{}{}", app.notif_reply_text, caret), rgba(248, 250, 252, 0.98 * fade))
                        };
                        draw_text_content_bidi(
                            dc,
                            &gpu.styles.small,
                            &disp,
                            rect(inp_r.left + 10.0, inp_r.top, inp_r.right - 10.0, inp_r.bottom),
                            col,
                            true,
                        );
                        push_hit(app, cx, sc, inp_r.left, inp_r.top, (inp_r.right - inp_r.left).max(40.0), (inp_r.bottom - inp_r.top).max(22.0), UiAction::PhoneNotifStartReply);
                        let has_txt = !app.notif_reply_text.trim().is_empty();
                        fill_rounded(
                            dc,
                            send_r,
                            11.0,
                            if has_txt { rgba(248, 250, 252, 0.96 * fade) } else { rgba(26, 26, 29, 0.96 * fade) },
                        );
                        draw_text_aligned(
                            dc,
                            &gpu.styles.bold,
                            "Send",
                            send_r,
                            if has_txt { rgba(10, 10, 12, fade) } else { rgba(226, 232, 240, 0.80 * fade) },
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                        push_hit(app, cx, sc, send_r.left, send_r.top, send_r.right - send_r.left, send_r.bottom - send_r.top, UiAction::PhoneNotifSendReply);
                    }
                    return;
                }
            }

            if let Some(banner) = app.phone_continuity_banner.clone() {
                if now < banner.expires_ms() {
                    match banner {
                        PhoneContinuityBanner::ClipboardText { phone_name, preview, via_route, .. } => {
                            let ic_cx = left + 20.0;
                            let ic_cy = ph * 0.5;
                            fill_rounded(dc, rect(ic_cx - 10.0, ic_cy - 10.0, ic_cx + 10.0, ic_cy + 10.0), 10.0, rgba(52, 211, 153, 0.18 * fade));
                            draw_vector_device(dc, ic_cx, ic_cy, DeviceKind::WiredPhone, rgba(167, 243, 208, fade));
                            let has_undo = app.phone_clip_undo_prev.is_some();
                            let right_lim = if has_undo { left + pw - 68.0 } else { left + pw - 14.0 };
                            let friendly = friendly_phone_display_name(&phone_name);
                            let sub_l = if via_route.is_empty() {
                                format!("Copied from Phone · {friendly}")
                            } else {
                                format!("Copied from Phone · {via_route}")
                            };
                            draw_text_aligned(
                                dc,
                                &gpu.styles.bold,
                                &preview,
                                rect(left + 36.0, 3.0, right_lim, ph * 0.54),
                                rgba(248, 250, 252, 0.97 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            draw_text_aligned(
                                dc,
                                &gpu.styles.caption,
                                &sub_l,
                                rect(left + 36.0, ph * 0.48, right_lim, ph - 3.0),
                                rgba(167, 243, 208, 0.86 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            if has_undo {
                                let undo_r = rect(left + pw - 62.0, ph * 0.5 - 11.0, left + pw - 10.0, ph * 0.5 + 11.0);
                                fill_rounded(dc, undo_r, 8.0, rgba(255, 255, 255, 0.12 * fade));
                                stroke_rounded(dc, undo_r, 8.0, rgba(167, 243, 208, 0.36 * fade), 0.9);
                                draw_text_aligned(
                                    dc,
                                    &gpu.styles.caption,
                                    "Undo",
                                    undo_r,
                                    rgba(248, 250, 252, 0.96 * fade),
                                    DWRITE_TEXT_ALIGNMENT_CENTER,
                                    true,
                                );
                                push_hit(
                                    app,
                                    cx,
                                    sc,
                                    undo_r.left,
                                    undo_r.top,
                                    undo_r.right - undo_r.left,
                                    undo_r.bottom - undo_r.top,
                                    UiAction::PhoneClipboardUndo,
                                );
                            }
                        }
                        PhoneContinuityBanner::ClipboardImage { phone_name, image_id, bytes, via_route, .. } => {
                            let th_sz = (ph - 10.0).clamp(22.0, 30.0);
                            let tr = rect(left + 10.0, (ph - th_sz) * 0.5, left + 10.0 + th_sz, (ph + th_sz) * 0.5);
                            if let Some(bmp) = gpu.get_or_load_phone_clip_thumb(image_id, &bytes) {
                                draw_rounded_bitmap(dc, &bmp, tr, 6.0, fade);
                            } else {
                                fill_rounded(dc, tr, 6.0, rgba(52, 211, 153, 0.22 * fade));
                            }
                            let friendly = friendly_phone_display_name(&phone_name);
                            draw_text_aligned(
                                dc,
                                &gpu.styles.bold,
                                &format!("Image copied from {friendly}"),
                                rect(tr.right + 8.0, 3.0, left + pw - 14.0, ph * 0.54),
                                rgba(248, 250, 252, 0.97 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            draw_text_aligned(
                                dc,
                                &gpu.styles.caption,
                                if via_route.is_empty() { "Synced to PC Clipboard" } else { via_route.as_str() },
                                rect(tr.right + 8.0, ph * 0.48, left + pw - 14.0, ph - 3.0),
                                rgba(167, 243, 208, 0.86 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                        }
                        PhoneContinuityBanner::Generic { title, subtitle, is_err, .. } => {
                            let dot_c = if is_err { rgba(251, 146, 60, fade) } else { rgba(52, 211, 153, fade) };
                            fill_rounded(dc, rect(left + 12.0, ph * 0.5 - 4.0, left + 20.0, ph * 0.5 + 4.0), 4.0, dot_c);
                            draw_text_aligned(
                                dc,
                                &gpu.styles.bold,
                                &title,
                                rect(left + 26.0, 0.0, left + pw - 104.0, ph),
                                rgba(248, 250, 252, 0.96 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            draw_text_aligned(
                                dc,
                                &gpu.styles.caption,
                                &subtitle,
                                rect(left + pw - 108.0, 0.0, left + pw - 12.0, ph),
                                dot_c,
                                DWRITE_TEXT_ALIGNMENT_TRAILING,
                                true,
                            );
                        }
                    }
                }
            }
        }
        HudKind::ResourceSpike => {
            let (title_txt, sub_txt, col) = if let Some(ref sp) = app.resource_spike_alert {
                let kind_lbl = match sp.kind {
                    crate::widgets::hud_monitors::ResourceSpikeKind::Cpu => "High CPU",
                    crate::widgets::hud_monitors::ResourceSpikeKind::Ram => "High RAM",
                };
                (
                    format!("{kind_lbl} {}%", sp.value_pct),
                    format!("Top: {} · Click to inspect", sp.top_process),
                    rgba(251, 146, 60, fade),
                )
            } else {
                (
                    "High System Load".to_string(),
                    "Click to inspect System Vitals".to_string(),
                    rgba(251, 146, 60, fade),
                )
            };
            let ic_x = left + 22.0;
            let ic_y = ph * 0.5;
            fill_rounded(
                dc,
                rect(ic_x - 10.0, ic_y - 10.0, ic_x + 10.0, ic_y + 10.0),
                10.0,
                rgba(251, 146, 60, 0.22 * fade),
            );
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                "!",
                rect(ic_x - 8.0, ic_y - 10.0, ic_x + 8.0, ic_y + 10.0),
                col,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &title_txt,
                rect(left + 38.0, 2.0, left + pw - 14.0, ph * 0.54),
                rgba(248, 250, 252, 0.97 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &sub_txt,
                rect(left + 38.0, ph * 0.48, left + pw - 14.0, ph - 2.0),
                rgba(253, 186, 116, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::ExpandTo(CarouselPage::Widgets));
        }
        HudKind::OtpDetected => {
            let now = crate::app::get_tick_ms();
            let flashed = now < app.otp_copied_flash_until_ms;
            let code_str = app.otp_pending_code.clone().unwrap_or_else(|| "------".to_string());
            let accent = rgba(52, 211, 153, fade);
            let badge = rect(left + 12.0, ph * 0.5 - 11.0, left + 54.0, ph * 0.5 + 11.0);
            fill_rounded(dc, badge, 7.0, rgba(52, 211, 153, 0.18 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "2FA",
                badge,
                accent,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );

            let close_r = rect(left + pw - 32.0, ph * 0.5 - 11.0, left + pw - 10.0, ph * 0.5 + 11.0);
            let act_r = rect(close_r.left - 82.0, ph * 0.5 - 12.0, close_r.left - 6.0, ph * 0.5 + 12.0);
            fill_rounded(
                dc,
                act_r,
                12.0,
                if flashed {
                    rgba(52, 211, 153, 0.92 * fade)
                } else {
                    rgba(26, 26, 29, 0.96 * fade)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                if flashed { "Copied ✓" } else { "Copy Code" },
                act_r,
                if flashed { rgba(0, 0, 0, fade) } else { accent },
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            push_hit(app, cx, sc, act_r.left, act_r.top, act_r.right - act_r.left, 24.0, UiAction::OtpCopyAndPaste);

            fill_rounded(dc, close_r, 11.0, rgba(26, 26, 29, 0.90 * fade));
            draw_vector_close_x(dc, close_r.left + 11.0, close_r.top + 11.0, rgba(203, 213, 225, 0.85 * fade));
            push_hit(app, cx, sc, close_r.left, close_r.top, 22.0, 22.0, UiAction::OtpDismiss);

            let mid_r_right = act_r.left - 8.0;
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &code_str,
                rect(left + 62.0, 3.0, mid_r_right, ph * 0.55),
                rgba(248, 250, 252, 0.98 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Verification code detected",
                rect(left + 62.0, ph * 0.49, mid_r_right, ph - 3.0),
                rgba(167, 243, 208, 0.82 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
        HudKind::BatteryHealth => {
            let charging = app.battery.charging;
            let accent = if charging {
                rgba(52, 211, 153, fade)
            } else {
                rgba(251, 191, 36, fade)
            };
            let ic_cx = left + 22.0;
            let ic_cy = ph * 0.5;
            fill_rounded(dc, rect(ic_cx - 10.0, ic_cy - 10.0, ic_cx + 10.0, ic_cy + 10.0), 10.0, rgba_f(accent.r, accent.g, accent.b, 0.18 * fade));
            let br = rect(ic_cx - 6.5, ic_cy - 3.5, ic_cx + 5.5, ic_cy + 3.5);
            stroke_rounded(dc, br, 2.0, accent, 1.2);
            let fill_w = ((br.right - br.left - 3.0) * (app.battery.percent.min(100) as f32 / 100.0)).max(2.0);
            fill_rounded(dc, rect(br.left + 1.5, br.top + 1.5, br.left + 1.5 + fill_w, br.bottom - 1.5), 1.0, accent);
            fill_rounded(dc, rect(br.right + 0.8, ic_cy - 1.5, br.right + 2.3, ic_cy + 1.5), 0.7, accent);
            let msg = if app.battery_health_msg.is_empty() {
                "Battery Health Notice"
            } else {
                app.battery_health_msg.as_str()
            };
            draw_text_marquee(
                gpu,
                dc,
                &gpu.styles.bold,
                msg,
                rect(left + 38.0, 0.0, left + pw - 14.0, ph),
                rgba(248, 250, 252, 0.96 * fade),
                crate::app::get_tick_ms(),
                !app.is_ultra_battery_saver(),
            );
        }
    }
}

