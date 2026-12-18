use super::*;

pub(super) unsafe fn draw_phone_drop(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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
            if let Some(dot_br) = solid_brush(dc, status_col) {
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(x + 22.0, y + 23.0), radiusX: 4.5, radiusY: 4.5 }, &*dot_br);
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

            // 2. One-Time Pairing QR Code Card (reads cached QR/network state; never blocks WM_PAINT)
            y = draw_card_header(dc, r, x, y, "One-Time Pairing QR Code (PC LAN + Tailscale + 256-Bit Token)");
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
                            if !row[ci] {
                                ci += 1;
                                continue;
                            }
                            let start = ci;
                            while ci < row.len() && row[ci] {
                                ci += 1;
                            }
                            let mx0 = px0 + start as f32 * cell;
                            let mx1 = px0 + ci as f32 * cell + 0.25;
                            dc.FillRectangle(&rect(mx0, my, mx1, my + cell + 0.25), &*dark_br);
                        }
                    }
                }
            }
            let info_x = qr_x + qr_box_sz + 18.0;
            let pc_name = if g.cached_phone_pc_name.is_empty() { "Detecting..." } else { g.cached_phone_pc_name.as_str() };
            let lan_ip = if g.cached_phone_lan_ip.is_empty() { "Checking..." } else { g.cached_phone_lan_ip.as_str() };
            let ts_ip = if g.cached_phone_ts_ip.is_empty() { "Checking..." } else { g.cached_phone_ts_ip.as_str() };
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
    y
}

pub(super) unsafe fn draw_hud_popups(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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
            draw_card_box(dc, rect(x, y, x + w, y + 960.0));
            draw_toggle_row(dc, r, g, x, y, w, "Master Volume Changes (WASAPI Real-Time)", g.config.hud.volume, SettingsAction::ToggleHudVolume, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Battery & AC Charger State", g.config.hud.battery, SettingsAction::ToggleHudBattery, true);
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Built-in Display Brightness Changes", g.config.hud.brightness, SettingsAction::ToggleHudBrightness, true);
            draw_toggle_row(dc, r, g, x, y + 144.0, w, "Keyboard Language / Input Layout (AR / EN)", g.config.hud.keyboard_layout, SettingsAction::ToggleHudKeyboard, true);
            draw_toggle_row(dc, r, g, x, y + 192.0, w, "Caps Lock Notice Indicator (ON / OFF · Zero-Hook)", g.config.caps_lock_notice_enabled && g.config.hud.caps_lock, SettingsAction::ToggleHudCaps, true);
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
            draw_toggle_row(dc, r, g, x, y + 816.0, w, "Play Soft Chime When agy / Build Finishes", g.config.process_monitor_chime, SettingsAction::ToggleProcessMonitorChime, true);
            draw_toggle_row(dc, r, g, x, y + 864.0, w, "Sustained Resource Spike Alert (CPU ≥95% or RAM ≥92% for ≥30s)", g.config.resource_spike_alert_enabled, SettingsAction::ToggleResourceSpikeAlert, true);
            draw_toggle_row(dc, r, g, x, y + 912.0, w, "Battery Health Cycle Alerts (Charge ≥80% / Discharge ≤20%)", g.config.battery_health_alerts_enabled, SettingsAction::ToggleBatteryHealthAlerts, false);
            y += 926.0;
    y
}

pub(super) unsafe fn draw_calendar(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
    // 1. Live Closed-Notch Upcoming Event Pill & Sync Cadence
    y = draw_card_header(dc, r, x, y, "Live Closed-Notch Calendar Pill & Sync Cadence");
    let lead_card_h = 152.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + lead_card_h));
    draw_toggle_row(
        dc,
        r,
        g,
        x,
        y,
        w,
        "Show Upcoming Event Live Pill in Closed Notch (Respects Media Priority)",
        g.config.calendar_live_pill_enabled,
        SettingsAction::ToggleCalendarLivePill,
        true,
    );

    // Lead window selector (15m / 30m / 60m)
    let lead_y = y + 48.0;
    draw_text_aligned(
        dc,
        &r.f_body,
        "Upcoming Pill Lead Window",
        rect(x + 16.0, lead_y, x + w - 210.0, lead_y + 48.0),
        rgba(232, 234, 244, 0.94),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    let leads: [(u32, &str); 3] = [(15, "15 min"), (30, "30 min"), (60, "60 min")];
    for (i, (mins, lbl)) in leads.iter().enumerate() {
        let bx = x + w - 196.0 + i as f32 * 62.0;
        let br = rect(bx, lead_y + 10.0, bx + 56.0, lead_y + 38.0);
        let sel = g.config.calendar_lead_mins == *mins;
        fill_rounded(
            dc,
            br,
            8.0,
            if sel { rgba(59, 130, 246, 0.88) } else { rgba(26, 26, 30, 1.0) },
        );
        draw_text_aligned(
            dc,
            if sel { &r.f_bold } else { &r.f_small },
            lbl,
            br,
            rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        g.hit_boxes.push(HitBox {
            x: br.left,
            y: br.top,
            w: 56.0,
            h: 28.0,
            action: SettingsAction::SetCalendarLeadMins(*mins),
            slider: None,
        });
    }
    draw_row_divider(dc, x + 14.0, lead_y + 48.0, w - 28.0);

    // Sync interval selector (15m / 30m / 60m)
    let int_y = y + 96.0;
    draw_text_aligned(
        dc,
        &r.f_body,
        ".ics Feed Background Refresh",
        rect(x + 16.0, int_y, x + w - 210.0, int_y + 48.0),
        rgba(232, 234, 244, 0.94),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    for (i, (mins, lbl)) in leads.iter().enumerate() {
        let bx = x + w - 196.0 + i as f32 * 62.0;
        let br = rect(bx, int_y + 10.0, bx + 56.0, int_y + 38.0);
        let sel = g.config.calendar_sync_interval_mins == *mins;
        fill_rounded(
            dc,
            br,
            8.0,
            if sel { rgba(59, 130, 246, 0.88) } else { rgba(26, 26, 30, 1.0) },
        );
        draw_text_aligned(
            dc,
            if sel { &r.f_bold } else { &r.f_small },
            lbl,
            br,
            rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        g.hit_boxes.push(HitBox {
            x: br.left,
            y: br.top,
            w: 56.0,
            h: 28.0,
            action: SettingsAction::SetCalendarSyncInterval(*mins),
            slider: None,
        });
    }
    y += lead_card_h + 16.0;

    // 2. External `.ics` Subscriptions (Google / Samsung / Outlook / iCloud / Proton / Local)
    y = draw_card_header(dc, r, x, y, "External .ics Feeds (Google, Outlook, iCloud, Local .ics)");
    let n_subs = g.config.calendar_subscriptions.len();
    let list_h = if n_subs == 0 { 40.0 } else { n_subs as f32 * 46.0 };
    let feed_card_h = 62.0 + list_h + 52.0;
    draw_card_box(dc, rect(x, y, x + w, y + feed_card_h));

    let inp_w = (w - 122.0).max(120.0);
    let inp_r = rect(x + 14.0, y + 12.0, x + 14.0 + inp_w, y + 46.0);
    let inp_foc = g.focused == EditField::CalendarIcsInput;
    fill_rounded(dc, inp_r, 8.0, rgba(10, 10, 13, 1.0));
    stroke_rounded(
        dc,
        inp_r,
        8.0,
        if inp_foc { rgba(59, 130, 246, 0.92) } else { rgba(255, 255, 255, 0.10) },
        if inp_foc { 1.4 } else { 1.0 },
    );
    let inp_txt = if g.calendar_ics_buf.is_empty() {
        "Paste https://... .ics URL or local C:\\path\\cal.ics"
    } else {
        g.calendar_ics_buf.as_str()
    };
    draw_text_aligned(
        dc,
        &r.f_small,
        inp_txt,
        rect(inp_r.left + 10.0, inp_r.top, inp_r.right - 10.0, inp_r.bottom),
        if g.calendar_ics_buf.is_empty() { rgba(130, 136, 154, 0.80) } else { rgba(244, 244, 248, 0.96) },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    g.hit_boxes.push(HitBox {
        x: inp_r.left,
        y: inp_r.top,
        w: inp_r.right - inp_r.left,
        h: 34.0,
        action: SettingsAction::FocusField(EditField::CalendarIcsInput),
        slider: None,
    });
    let add_r = rect(inp_r.right + 10.0, y + 12.0, x + w - 14.0, y + 46.0);
    fill_rounded(dc, add_r, 8.0, rgba(59, 130, 246, 0.90));
    draw_text_aligned(dc, &r.f_bold, "Add Feed", add_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox {
        x: add_r.left,
        y: add_r.top,
        w: add_r.right - add_r.left,
        h: 34.0,
        action: SettingsAction::AddCalendarSubscription,
        slider: None,
    });

    let mut sy = y + 58.0;
    if n_subs == 0 {
        draw_text_aligned(
            dc,
            &r.f_small,
            "No external feeds added. Native local events in the Calendar tab work offline with zero accounts.",
            rect(x + 16.0, sy, x + w - 16.0, sy + 32.0),
            rgba(148, 163, 184, 0.84),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        sy += 40.0;
    } else {
        for idx in 0..n_subs {
            let sub = g.config.calendar_subscriptions[idx].clone();
            let row_r = rect(x + 14.0, sy + 2.0, x + w - 14.0, sy + 42.0);
            fill_rounded(dc, row_r, 9.0, rgba(22, 23, 28, 1.0));
            let label = crate::widgets::calendar::normalize_ics_source_label(&sub);
            let txt = format!("{label}  ·  {}", sub.url_or_path);
            draw_text_aligned(
                dc,
                &r.f_small,
                &txt,
                rect(row_r.left + 12.0, row_r.top, row_r.right - 118.0, row_r.bottom),
                if sub.enabled { rgba(240, 243, 252, 0.94) } else { rgba(130, 136, 152, 0.65) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let tog_r = rect(row_r.right - 108.0, row_r.top + 6.0, row_r.right - 46.0, row_r.bottom - 6.0);
            fill_rounded(
                dc,
                tog_r,
                7.0,
                if sub.enabled { rgba(16, 185, 129, 0.24) } else { rgba(38, 40, 48, 0.90) },
            );
            draw_text_aligned(
                dc,
                &r.f_small,
                if sub.enabled { "Active" } else { "Paused" },
                tog_r,
                if sub.enabled { rgba(110, 231, 183, 0.96) } else { rgba(160, 166, 180, 0.85) },
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            g.hit_boxes.push(HitBox {
                x: tog_r.left,
                y: tog_r.top,
                w: 62.0,
                h: 28.0,
                action: SettingsAction::ToggleCalendarSubscription(idx),
                slider: None,
            });
            let rem_r = rect(row_r.right - 38.0, row_r.top + 6.0, row_r.right - 8.0, row_r.bottom - 6.0);
            fill_rounded(dc, rem_r, 7.0, rgba(244, 63, 94, 0.20));
            draw_text_aligned(dc, &r.f_bold, "×", rem_r, rgba(254, 205, 211, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox {
                x: rem_r.left,
                y: rem_r.top,
                w: 30.0,
                h: 28.0,
                action: SettingsAction::RemoveCalendarSubscription(idx),
                slider: None,
            });
            sy += 46.0;
        }
    }

    draw_row_divider(dc, x + 14.0, sy + 2.0, w - 28.0);
    let (cached_events, synced_epoch) = crate::widgets::calendar::load_synced_cache();
    let status_txt = if synced_epoch == 0 {
        "Status: Not synced yet (local calendar active)".to_string()
    } else {
        format!(
            "Cached {} upcoming event{} · Last sync epoch {}",
            cached_events.len(),
            if cached_events.len() == 1 { "" } else { "s" },
            synced_epoch
        )
    };
    draw_button_row(
        dc,
        r,
        g,
        x,
        sy + 4.0,
        w,
        &status_txt,
        "Sync Now",
        SettingsAction::SyncCalendarsNow,
        false,
    );

    y += feed_card_h + 16.0;
    y
}

pub(super) unsafe fn draw_diagnostics(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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
    y
}

pub(super) unsafe fn draw_test_lab(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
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
    y
}
