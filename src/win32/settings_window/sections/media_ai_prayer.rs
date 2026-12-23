use super::*;

pub(super) unsafe fn draw_media_and_hud(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
    cy_base: f32,
) -> f32 {
    let m_anim = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;

    // 1. Live Media Tab & Volume Capsule Preview
    y = draw_card_header(dc, r, x, y, w, "Media Tab, Transport & OLED Volume Capsule · Live Preview");
    draw_card_box(dc, rect(x, y, x + w, y + 114.0));
    let pv = rect(x + 12.0, y + 10.0, x + w - 12.0, y + 104.0);
    fill_rounded(dc, pv, 16.0, rgba(0, 0, 0, 1.0));
    let art_r = rect(pv.left + 12.0, pv.top + 12.0, pv.left + 82.0, pv.bottom - 12.0);
    fill_rounded(dc, art_r, 11.0, rgba(24, 24, 30, 1.0));
    draw_text_aligned(dc, &r.f_h2, "♫", art_r, rgba(248, 250, 252, 0.90), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    draw_text_aligned(dc, &r.f_bold, "Blinding Lights", rect(art_r.right + 14.0, pv.top + 12.0, pv.right - 130.0, pv.top + 32.0), rgba(248, 250, 252, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Locked transport · Pure #141418 volume pill", rect(art_r.right + 14.0, pv.top + 31.0, pv.right - 130.0, pv.top + 48.0), rgba(156, 164, 184, 0.86), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let sim_bands: [f32; 5] = std::array::from_fn(|i| {
        if g.config.visualizer_enabled {
            0.22 + 0.72 * ((m_anim * 5.2 + i as f32 * 1.15).sin().abs())
        } else {
            0.16
        }
    });
    let vis_static = g.config.notch_power_mode == NotchPowerMode::UltraBatterySaver
        || g.config.motion_preset == MotionPreset::ReducedMotion;
    crate::render::ui::draw_visualizer_styled(
        dc,
        &sim_bands,
        rect(pv.right - 46.0, pv.top + 12.0, pv.right - 12.0, pv.top + 30.0),
        g.config.visualizer_enabled,
        g.config.visualizer_style,
        m_anim * 3.0,
        vis_static,
        rgba(167, 139, 250, if g.config.visualizer_enabled { 0.94 } else { 0.35 }),
        1.0,
    );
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
    y += 114.0 + CARD_GAP;

    // 2. Media Ambient Glow & Liquid Backdrop
    y = draw_card_header(dc, r, x, y, w, "Media-Only Ambient Glow & Album Backdrop");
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
                id: "med_ambient_glow",
                title: "Media-Only Ambient Glow",
                subtitle: "Show a reactive color aura strictly inside the Media tab (never leaks elsewhere).",
                on: g.config.media_ambient_glow,
                action: SettingsAction::ToggleMediaAmbientGlow,
            },
            CardRow::Toggle {
                id: "med_liquid_bg",
                title: "Liquid Album Background",
                subtitle: "Render a smooth gradient derived from album art inside the Music tab.",
                on: g.config.album_liquid_bg_enabled,
                action: SettingsAction::ToggleAlbumLiquidBg,
            },
            CardRow::Slider {
                id: "med_liquid_intensity",
                title: "Liquid Background Intensity",
                subtitle: "Adjust how vivid the Media tab background gradient appears.",
                ratio: (g.config.album_liquid_bg_intensity / 1.50).clamp(0.0, 1.0),
                val_label: format!("{}%", (g.config.album_liquid_bg_intensity * 100.0).round() as i32),
                kind: SliderKind::AlbumLiquidBgIntensity,
            },
            CardRow::Toggle {
                id: "med_beat_glow",
                title: "Beat-Reactive Ambient Glow",
                subtitle: "Pulse the Media tab backdrop gently in sync with bass frequencies.",
                on: g.config.beat_reactive_glow_enabled,
                action: SettingsAction::ToggleBeatReactiveGlow,
            },
        ],
    );

    // Media Tab Background Customization · Live Preview
    y = draw_card_header(dc, r, x, y, w, "Media Tab Background Style · Live Preview");
    let is_custom_bg = matches!(g.config.media_bg_mode, MediaBgMode::CustomColor);
    let bg_card_h = if is_custom_bg { 386.0 } else { 216.0 };
    let bg_box = rect(x, y, x + w, y + bg_card_h);
    draw_card_box(dc, bg_box);
    g.record_anchor("med_bg_mode", y - cy_base, bg_card_h);
    draw_card_highlight_if_active(dc, g, "med_bg_mode", bg_box, 14.0);

    let prev_r = rect(x + 14.0, y + 12.0, x + w - 14.0, y + 96.0);
    fill_rounded(dc, prev_r, 14.0, rgba(2, 2, 4, 1.0));
    let sample_album = [[88.0, 128.0, 224.0], [152.0, 92.0, 228.0], [58.0, 190.0, 178.0], [214.0, 108.0, 166.0]];
    let wp_pal = get_or_spawn_settings_wallpaper_palette();
    if let Ok(prev_geom) = crate::render::geometry::create_squircle_rect_path(&r.d2d_factory, prev_r.left, prev_r.top, prev_r.right, prev_r.bottom, 14.0) {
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
            if let Some(pal) = resolve_media_bg_palette(g.config.media_bg_mode, g.config.media_bg_custom_rgb, sample_album, wp_pal) {
                let beat_sim = (0.35 + 0.35 * (m_anim * 3.8).sin().abs()).clamp(0.0, 1.0);
                draw_media_bg_backdrop_custom(dc, prev_r.left, prev_r.top, prev_r.right - prev_r.left, prev_r.bottom - prev_r.top, pal, 1.0, g.config.album_liquid_bg_intensity, m_anim as f64 * 0.65, beat_sim, beat_sim * 0.7);
            }
        }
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

    if is_custom_bg {
        let cy_row = y + 206.0;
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

        let mut ry_rgb = cy_row + 46.0;
        for (lbl, ratio, val, kind) in [
            ("Red Channel", cr as f32 / 255.0, cr, SliderKind::MediaBgCustomR),
            ("Green Channel", cg as f32 / 255.0, cg, SliderKind::MediaBgCustomG),
            ("Blue Channel", cb as f32 / 255.0, cb, SliderKind::MediaBgCustomB),
        ] {
            draw_text_aligned(dc, &r.f_small, lbl, rect(x + 16.0, ry_rgb, x + w - 216.0, ry_rgb + 42.0), rgba(226, 232, 240, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let track_x = x + w - 198.0;
            let track_w = 128.0;
            let dragging = g.active_slider.is_some_and(|(k, _, _)| k == kind);
            crate::render::ui::oled_controls::draw_oled_slider(dc, track_x, track_w, ry_rgb + 21.0, ratio.clamp(0.0, 1.0), 0.0, dragging, false, 1.0, None, 0.0);
            draw_text_aligned(dc, &r.f_mono, &val.to_string(), rect(track_x + track_w + 8.0, ry_rgb, x + w - 14.0, ry_rgb + 42.0), rgba(226, 232, 240, 0.90), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
            g.hit_boxes.push(HitBox { x: track_x - 4.0, y: ry_rgb + 5.0, w: track_w + 8.0, h: 32.0, action: SettingsAction::SetSliderRatio(kind, ratio), slider: Some(kind) });
            ry_rgb += 42.0;
        }
    }
    y += bg_card_h + CARD_GAP;

    // 3. Audio Visualizer, Progress Ring & Track Toast
    y = draw_card_header(dc, r, x, y, w, "Audio Visualizer & Track Transitions");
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
                id: "med_visualizer",
                title: "Real-Time Audio Visualizer Bars",
                subtitle: "Show live 5-band frequency bars driven by WASAPI loopback audio.",
                on: g.config.visualizer_enabled,
                action: SettingsAction::ToggleVisualizerEnabled,
            },
            CardRow::Slider {
                id: "med_vis_sens",
                title: "Visualizer Sensitivity",
                subtitle: "Increase or decrease how strongly visualizer bars react to quiet or loud tracks.",
                ratio: ((g.config.visualizer_sensitivity - 0.30) / (2.50 - 0.30)).clamp(0.0, 1.0),
                val_label: format!("{}%", (g.config.visualizer_sensitivity * 100.0).round() as i32),
                kind: SliderKind::VisualizerSensitivity,
            },
            CardRow::Toggle {
                id: "med_album_ring",
                title: "Compact Album Art Progress Ring",
                subtitle: "Show a glowing track progress ring around album art in the closed Media pill.",
                on: g.config.compact_album_progress_ring,
                action: SettingsAction::ToggleCompactAlbumProgressRing,
            },
            CardRow::Toggle {
                id: "med_track_toast",
                title: "Track Change Toast When Hidden",
                subtitle: "Pop up a brief song banner when a new track starts while the Notch is hidden.",
                on: g.config.track_change_toast_enabled,
                action: SettingsAction::ToggleTrackChangeToast,
            },
            CardRow::Stepper {
                id: "med_track_toast_secs",
                title: "Track Change Toast Duration",
                subtitle: "How many seconds the new-track banner stays visible before hiding.",
                val_label: format!("{:.1}s", g.config.track_change_toast_secs),
                dec: SettingsAction::AdjustTrackChangeSecs(-0.5),
                inc: SettingsAction::AdjustTrackChangeSecs(0.5),
            },
        ],
    );

    // Visualizer & Album Art Style
    y = draw_card_header(dc, r, x, y, w, "Audio Visualizer & Album Art Styles");
    let va_h = 186.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + va_h));
    g.record_anchor("med_vis_style", y - cy_base, 92.0);
    g.record_anchor("med_album_art_style", y + 94.0 - cy_base, 90.0);
    draw_card_highlight_if_active(dc, g, "med_vis_style", rect(x + 2.0, y + 2.0, x + w - 2.0, y + 90.0), 12.0);
    draw_card_highlight_if_active(dc, g, "med_album_art_style", rect(x + 2.0, y + 94.0, x + w - 2.0, y + va_h - 2.0), 12.0);

    draw_text_aligned(dc, &r.f_body, "Audio Visualizer Style", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Pick Classic Bars, Liquid Wave, OLED Dot Matrix, Mirrored Center Bars, or Minimal Pulse.", rect(x + 16.0, y + 29.0, x + w - 16.0, y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let vs_w = (w - 32.0 - 24.0) / 5.0;
    for (vi, &vs) in config::VisualizerStyle::ALL.iter().enumerate() {
        let bx = x + 16.0 + vi as f32 * (vs_w + 6.0);
        let br = rect(bx, y + 50.0, bx + vs_w, y + 80.0);
        let sel = g.config.visualizer_style == vs;
        fill_rounded(dc, br, 8.0, if sel { rgba(244, 63, 94, 0.88) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, vs.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: vs_w, h: 30.0, action: SettingsAction::SetVisualizerStyle(vs), slider: None });
    }
    draw_row_divider(dc, x, y + 92.0, w);

    let aa_y = y + 94.0;
    draw_text_aligned(dc, &r.f_body, "Media Album Art Style", rect(x + 16.0, aa_y + 10.0, x + w - 16.0, aa_y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Display rounded Squircle cover art, a Spinning Vinyl disc while playing, or a Media-only Blurred Header wash.", rect(x + 16.0, aa_y + 29.0, x + w - 16.0, aa_y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let aa_w = (w - 32.0 - 12.0) / 3.0;
    for (ai, &aa) in config::AlbumArtStyle::ALL.iter().enumerate() {
        let bx = x + 16.0 + ai as f32 * (aa_w + 6.0);
        let br = rect(bx, aa_y + 50.0, bx + aa_w, aa_y + 80.0);
        let sel = g.config.album_art_style == aa;
        fill_rounded(dc, br, 8.0, if sel { rgba(244, 63, 94, 0.88) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, aa.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: aa_w, h: 30.0, action: SettingsAction::SetAlbumArtStyle(aa), slider: None });
    }
    y += va_h + CARD_GAP;

    // 4. Synced & Floating Lyrics
    y = draw_card_header(dc, r, x, y, w, "Floating & Synced Lyrics");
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
                id: "med_lyrics_mode",
                title: "Enable Synced Lyrics Mode",
                subtitle: "Fetch synced lyrics automatically for the Music tab and closed Floating Lyrics pill.",
                on: g.config.lyrics_mode,
                action: SettingsAction::ToggleLyricsDefault,
            },
            CardRow::Slider {
                id: "med_lyrics_font",
                title: "Synced Lyrics Font Size",
                subtitle: "Scale lyric text larger or smaller for comfortable reading.",
                ratio: ((g.config.lyrics_font_scale - 0.75) / (1.50 - 0.75)).clamp(0.0, 1.0),
                val_label: format!("{}%", (g.config.lyrics_font_scale * 100.0).round() as i32),
                kind: SliderKind::LyricsFontScale,
            },
            CardRow::Slider {
                id: "med_lyrics_max_w",
                title: "Floating Lyrics Pill Max Width",
                subtitle: "Cap the maximum horizontal width of the closed Floating Lyrics pill.",
                ratio: ((g.config.float_lyrics_max_width - 320.0) / (720.0 - 320.0)).clamp(0.0, 1.0),
                val_label: format!("{}px", g.config.float_lyrics_max_width.round() as i32),
                kind: SliderKind::FloatLyricsMaxW,
            },
            CardRow::Slider {
                id: "med_marquee_speed",
                title: "Track Title Marquee Speed",
                subtitle: "Scroll speed in px/s when media titles overflow (pauses smoothly while hovering).",
                ratio: ((g.config.marquee_speed_px_s - 16.0) / (64.0 - 16.0)).clamp(0.0, 1.0),
                val_label: format!("{} px/s", g.config.marquee_speed_px_s.round() as i32),
                kind: SliderKind::MarqueeSpeed,
            },
        ],
    );

    y = draw_card_header(dc, r, x, y, w, "Floating Lyrics Pill Style · Live Animated Gallery");
    let cols = 2usize;
    let rows = FloatingLyricsStyle::ALL.len().div_ceil(cols);
    let pad_x = 12.0_f32;
    let pad_y = 12.0_f32;
    let gap_x = 10.0_f32;
    let gap_y = 10.0_f32;
    let cw = (w - pad_x * 2.0 - gap_x) / cols as f32;
    let ch = 84.0_f32;
    let box_h = pad_y * 2.0 + rows as f32 * ch + (rows as f32 - 1.0) * gap_y;
    let gal_r = rect(x, y, x + w, y + box_h);
    draw_card_box(dc, gal_r);
    g.record_anchor("med_lyrics_style", y - cy_base, box_h);
    draw_card_highlight_if_active(dc, g, "med_lyrics_style", gal_r, 14.0);
    let lines = ["Dancing in the neon", "City lights tonight"];
    for (idx, st) in FloatingLyricsStyle::ALL.into_iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let cx0 = x + pad_x + col as f32 * (cw + gap_x);
        let cy0 = y + pad_y + row as f32 * (ch + gap_y);
        let card_r = rect(cx0, cy0, cx0 + cw, cy0 + ch);
        let sel = g.config.floating_lyrics_style == st;
        fill_rounded(dc, card_r, 10.0, if sel { rgba(10, 132, 255, 0.16) } else { rgba(255, 255, 255, 0.035) });
        stroke_rounded(dc, card_r, 10.0, if sel { rgba(10, 132, 255, 0.90) } else { rgba(255, 255, 255, 0.09) }, if sel { 1.4 } else { 1.0 });
        draw_text_aligned(dc, &r.f_bold, st.label(), rect(cx0 + 10.0, cy0 + 6.0, cx0 + cw - 72.0, cy0 + 24.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        if sel {
            let bdg = rect(cx0 + cw - 66.0, cy0 + 6.0, cx0 + cw - 8.0, cy0 + 24.0);
            fill_rounded(dc, bdg, 6.0, rgba(10, 132, 255, 0.90));
            draw_text_aligned(dc, &r.f_small, "Selected", bdg, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        }
        draw_text_aligned(dc, &r.f_small, st.subtitle(), rect(cx0 + 10.0, cy0 + 22.0, cx0 + cw - 10.0, cy0 + 38.0), rgba(156, 164, 184, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        let pr = rect(cx0 + 10.0, cy0 + 42.0, cx0 + cw - 10.0, cy0 + 74.0);
        fill_rounded(dc, pr, 16.0, rgba(0, 0, 0, 1.0));
        stroke_rounded(dc, pr, 16.0, rgba(255, 255, 255, 0.16), 0.9);
        let art_r = rect(pr.left + 8.0, pr.top + 6.0, pr.left + 28.0, pr.top + 26.0);
        fill_rounded(dc, art_r, 5.0, rgba(99, 102, 241, 0.90));
        for b in 0..4usize {
            let bh = 4.0 + 10.0 * ((m_anim * 6.5 + b as f32 * 1.3 + idx as f32).sin().abs());
            let bx = pr.right - 26.0 + b as f32 * 4.2;
            fill_rounded(dc, rect(bx, pr.bottom - 9.0 - bh, bx + 2.4, pr.bottom - 9.0), 1.2, rgba(129, 140, 248, 0.95));
        }
        let t_stagger = m_anim + idx as f32 * 0.35;
        let cycle = t_stagger % 2.4;
        let lt = (cycle / 0.45).clamp(0.0, 1.0);
        let prog = (cycle / 1.90).clamp(0.0, 1.0);
        let line_i = (t_stagger / 2.4) as usize % 2;
        let prev_i = (line_i + 1) % 2;
        let tx_r = rect(art_r.right + 8.0, pr.top + 2.0, pr.right - 32.0, pr.bottom - 2.0);
        dc.PushAxisAlignedClip(&tx_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        draw_floating_lyrics_styled(&r.dwrite, dc, &r.f_bold, &r.f_pixel, tx_r, lines[line_i], lines[prev_i], st, lt, prog, cycle, 1.0, (0.51, 0.55, 0.97));
        dc.PopAxisAlignedClip();
        g.hit_boxes.push(HitBox { x: card_r.left, y: card_r.top, w: cw, h: ch, action: SettingsAction::SetFloatingLyricsStyle(st), slider: None });
    }
    y += box_h + CARD_GAP;

    // 5. System HUDs, Privacy & Smart OTP
    y = draw_card_header(dc, r, x, y, w, "Live Mini-HUD Previews · Click Any Capsule to Trigger");
    let hud_prev_h = 148.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + hud_prev_h));
    let cell_w = (w - 36.0) * 0.5;
    let cell_h = 56.0_f32;

    let vol_r = rect(x + 12.0, y + 12.0, x + 12.0 + cell_w, y + 12.0 + cell_h);
    let vol_a = if g.config.hud.volume { 1.0 } else { 0.42 };
    fill_rounded(dc, vol_r, 14.0, rgba(0, 0, 0, 1.0));
    let vol_lvl = 0.50 + 0.38 * (m_anim * 1.8).sin();
    draw_text_aligned(dc, &r.f_small, "VOL", rect(vol_r.left + 12.0, vol_r.top, vol_r.left + 50.0, vol_r.bottom), rgba(147, 197, 253, 0.95 * vol_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    let vbl = vol_r.left + 56.0;
    let vbr = vol_r.right - 56.0;
    fill_rounded(dc, rect(vbl, vol_r.top + 25.0, vbr, vol_r.top + 31.0), 3.0, rgba(255, 255, 255, 0.16 * vol_a));
    fill_rounded(dc, rect(vbl, vol_r.top + 25.0, vbl + (vbr - vbl) * vol_lvl, vol_r.top + 31.0), 3.0, rgba(96, 165, 250, 0.96 * vol_a));
    draw_text_aligned(dc, &r.f_bold, &format!("{}%", (vol_lvl * 100.0).round() as i32), rect(vbr + 4.0, vol_r.top, vol_r.right - 12.0, vol_r.bottom), rgba(255, 255, 255, 0.95 * vol_a), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
    g.hit_boxes.push(HitBox { x: vol_r.left, y: vol_r.top, w: cell_w, h: cell_h, action: SettingsAction::TriggerTestLab(1), slider: None });

    let bri_r = rect(vol_r.right + 12.0, y + 12.0, x + w - 12.0, y + 12.0 + cell_h);
    let bri_a = if g.config.hud.brightness { 1.0 } else { 0.42 };
    fill_rounded(dc, bri_r, 14.0, rgba(0, 0, 0, 1.0));
    let bri_lvl = 0.55 + 0.35 * (m_anim * 1.4 + 1.1).sin();
    draw_text_aligned(dc, &r.f_small, "BRT", rect(bri_r.left + 12.0, bri_r.top, bri_r.left + 50.0, bri_r.bottom), rgba(253, 224, 71, 0.95 * bri_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    let bbl = bri_r.left + 56.0;
    let bbr = bri_r.right - 56.0;
    fill_rounded(dc, rect(bbl, bri_r.top + 25.0, bbr, bri_r.top + 31.0), 3.0, rgba(255, 255, 255, 0.16 * bri_a));
    fill_rounded(dc, rect(bbl, bri_r.top + 25.0, bbl + (bbr - bbl) * bri_lvl, bri_r.top + 31.0), 3.0, rgba(250, 204, 21, 0.95 * bri_a));
    draw_text_aligned(dc, &r.f_bold, &format!("{}%", (bri_lvl * 100.0).round() as i32), rect(bbr + 4.0, bri_r.top, bri_r.right - 12.0, bri_r.bottom), rgba(255, 255, 255, 0.95 * bri_a), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
    g.hit_boxes.push(HitBox { x: bri_r.left, y: bri_r.top, w: cell_w, h: cell_h, action: SettingsAction::TriggerTestLab(3), slider: None });

    let bat_r = rect(x + 12.0, vol_r.bottom + 10.0, x + 12.0 + cell_w, vol_r.bottom + 10.0 + cell_h);
    let bat_a = if g.config.hud.battery { 1.0 } else { 0.42 };
    fill_rounded(dc, bat_r, 14.0, rgba(0, 0, 0, 1.0));
    let bat_lvl = 0.72 + 0.22 * (m_anim * 1.2).sin().abs();
    draw_text_aligned(dc, &r.f_small, "BAT", rect(bat_r.left + 12.0, bat_r.top, bat_r.left + 50.0, bat_r.bottom), rgba(110, 231, 183, 0.95 * bat_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    let bt_box = rect(bat_r.left + 56.0, bat_r.top + 20.0, bat_r.left + 90.0, bat_r.top + 36.0);
    stroke_rounded(dc, bt_box, 4.0, rgba(110, 231, 183, 0.75 * bat_a), 1.3);
    fill_rounded(dc, rect(bt_box.left + 2.5, bt_box.top + 2.5, bt_box.left + 2.5 + (bt_box.right - bt_box.left - 5.0) * bat_lvl, bt_box.bottom - 2.5), 2.5, rgba(52, 211, 153, 0.95 * bat_a));
    draw_text_aligned(dc, &r.f_small, "Charging ⚡", rect(bt_box.right + 10.0, bat_r.top, bat_r.right - 52.0, bat_r.bottom), rgba(167, 243, 208, 0.92 * bat_a), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_bold, &format!("{}%", (bat_lvl * 100.0).round() as i32), rect(bat_r.right - 52.0, bat_r.top, bat_r.right - 12.0, bat_r.bottom), rgba(255, 255, 255, 0.95 * bat_a), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
    g.hit_boxes.push(HitBox { x: bat_r.left, y: bat_r.top, w: cell_w, h: cell_h, action: SettingsAction::TriggerTestLab(9), slider: None });

    let lng_r = rect(vol_r.right + 12.0, vol_r.bottom + 10.0, x + w - 12.0, vol_r.bottom + 10.0 + cell_h);
    let lng_a = if g.config.hud.keyboard_layout { 1.0 } else { 0.42 };
    fill_rounded(dc, lng_r, 14.0, rgba(0, 0, 0, 1.0));
    let flip_cyc = (m_anim * 0.9) % 2.0;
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
    y += hud_prev_h + CARD_GAP;

    y = draw_card_header(dc, r, x, y, w, "System HUDs, Privacy Dots & Smart 2FA Pill");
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
                id: "hud_volume",
                title: "Master Volume HUD",
                subtitle: "Show a sleek volume bar when you adjust Windows speaker volume.",
                on: g.config.hud.volume,
                action: SettingsAction::ToggleHudVolume,
            },
            CardRow::Toggle {
                id: "hud_battery",
                title: "Battery & Charger State HUD",
                subtitle: "Show an alert pill when plugging in or unplugging power.",
                on: g.config.hud.battery,
                action: SettingsAction::ToggleHudBattery,
            },
            CardRow::Toggle {
                id: "hud_brightness",
                title: "Display Brightness HUD",
                subtitle: "Show brightness percentage when adjusting built-in display brightness.",
                on: g.config.hud.brightness,
                action: SettingsAction::ToggleHudBrightness,
            },
            CardRow::Toggle {
                id: "hud_keyboard",
                title: "Keyboard Layout Flip HUD",
                subtitle: "Flash an indicator pill when switching between Arabic and English input.",
                on: g.config.hud.keyboard_layout,
                action: SettingsAction::ToggleHudKeyboard,
            },
            CardRow::Toggle {
                id: "hud_caps",
                title: "Caps Lock Notice Pill",
                subtitle: "Briefly notify you when Caps Lock turns on or off without keyboard hooks.",
                on: g.config.caps_lock_notice_enabled && g.config.hud.caps_lock,
                action: SettingsAction::ToggleHudCaps,
            },
            CardRow::Toggle {
                id: "hud_devices",
                title: "USB & Bluetooth Device Pills",
                subtitle: "Announce newly connected headphones, USB drives, or Bluetooth peripherals.",
                on: g.config.hud.device_connections,
                action: SettingsAction::ToggleHudDeviceConnections,
            },
            CardRow::Toggle {
                id: "hud_privacy",
                title: "Privacy Camera & Mic Dots",
                subtitle: "Show green camera and amber microphone dots whenever an app accesses them.",
                on: g.config.privacy_indicators_enabled,
                action: SettingsAction::TogglePrivacyIndicators,
            },
            CardRow::Toggle {
                id: "hud_otp",
                title: "Smart 2FA / OTP Code Pill",
                subtitle: "Detect copied verification codes and offer 1-click copy & auto-clear.",
                on: g.config.otp_detector_enabled,
                action: SettingsAction::ToggleOtpDetector,
            },
        ],
    );

    // 6. Notifications, Alerts & System Monitors
    y = draw_card_header(dc, r, x, y, w, "Notifications, Alerts & System Monitors");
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
                id: "hud_win_notif",
                title: "Windows Toast Notifications in Notch",
                subtitle: "Display incoming Windows notifications inside the Notch with quick reply.",
                on: g.config.notifications_in_notch_enabled,
                action: SettingsAction::ToggleNotchNotifications,
            },
            CardRow::Toggle {
                id: "hud_phone_notif",
                title: "Phone Notifications & Calls in Notch",
                subtitle: "Mirror incoming notifications and calls from your paired Android phone.",
                on: g.config.phone_drop.phone_notifications_in_notch,
                action: SettingsAction::TogglePhoneNotificationsInNotch,
            },
            CardRow::Toggle {
                id: "hud_meeting_dnd",
                title: "Meeting Auto-DND",
                subtitle: "Silence non-urgent popups automatically during Zoom, Teams, or Meet calls.",
                on: g.config.meeting_auto_dnd_enabled,
                action: SettingsAction::ToggleMeetingAutoDnd,
            },
            CardRow::Button {
                id: "hud_muted_apps",
                title: "Muted Notification Apps",
                subtitle: "Unmute all apps you previously silenced from Notch notifications.",
                btn_label: format!("Clear Muted ({})", g.config.muted_notification_apps.len()),
                action: SettingsAction::ClearMutedApps,
            },
            CardRow::Toggle {
                id: "hud_battery_health",
                title: "Battery 80% / 20% Health Alerts",
                subtitle: "Remind you to unplug at 80% or plug in at 20% to extend battery lifespan.",
                on: g.config.battery_health_alerts_enabled,
                action: SettingsAction::ToggleBatteryHealthAlerts,
            },
            CardRow::ToggleWithButton {
                id: "mh_bat_80",
                title: "Battery 80% Charge Limit Alert",
                subtitle: "Show a one-shot Notch reminder at 80% on AC to unplug and protect battery health (resets below 75%).",
                on: g.config.battery_80_alert_enabled,
                action: SettingsAction::ToggleBattery80Alert,
                btn_label: "Test",
                btn_action: SettingsAction::TriggerTestLab(40),
            },
            CardRow::ToggleWithButton {
                id: "mh_bat_20",
                title: "Battery Low 20% Warning Alert",
                subtitle: "Show a warning pill at 20% on battery with live Watts and estimated time remaining (resets above 25%).",
                on: g.config.battery_low_20_alert_enabled,
                action: SettingsAction::ToggleBatteryLow20Alert,
                btn_label: "Test",
                btn_action: SettingsAction::TriggerTestLab(41),
            },
            CardRow::ToggleWithButton {
                id: "mh_bt_low",
                title: "Bluetooth Device Low Battery (<15%)",
                subtitle: "Alert once when a connected Bluetooth mouse, headset, or keyboard drops below 15%.",
                on: g.config.bt_low_battery_alert_enabled,
                action: SettingsAction::ToggleBtLowBatteryAlert,
                btn_label: "Test",
                btn_action: SettingsAction::TriggerTestLab(42),
            },
            CardRow::ToggleWithButton {
                id: "hud_resource_spike",
                title: "Sustained Resource Spike Alert",
                subtitle: "Warn you when CPU stays >=95% or RAM >=92% for 30 seconds.",
                on: g.config.resource_spike_alert_enabled,
                action: SettingsAction::ToggleResourceSpikeAlert,
                btn_label: "Test",
                btn_action: SettingsAction::TriggerTestLab(43),
            },
            CardRow::Toggle {
                id: "hud_sys_mon",
                title: "Process CPU & RAM Monitor",
                subtitle: "Track Nens own CPU and memory usage inside System Vitals and telemetry.",
                on: g.config.show_system_monitor,
                action: SettingsAction::ToggleSystemMonitor,
            },
            CardRow::Toggle {
                id: "hud_net_mon",
                title: "Show Live Network Speed",
                subtitle: "Include download and upload throughput alongside process statistics.",
                on: g.config.show_network_in_monitor,
                action: SettingsAction::ToggleNetworkInMonitor,
            },
            CardRow::Toggle {
                id: "hud_telemetry_pill",
                title: "App-Only Telemetry Pill",
                subtitle: "Enable the compact Nens RAM/CPU/GPU diagnostic pill.",
                on: g.config.show_telemetry_pill,
                action: SettingsAction::ToggleTelemetryPill,
            },
            CardRow::Toggle {
                id: "hud_header_stats",
                title: "Show RAM/CPU/GPU in Notch Header",
                subtitle: "Display compact live resource stats in the expanded Notch top bar.",
                on: g.config.show_header_system_stats,
                action: SettingsAction::ToggleHeaderSystemStats,
            },
            CardRow::Toggle {
                id: "hud_proc_mon",
                title: "Coding Agents & Build Monitor",
                subtitle: "Show live status bubbles when agy or Cargo builds are actively running.",
                on: g.config.process_monitor_enabled,
                action: SettingsAction::ToggleProcessMonitor,
            },
            CardRow::Toggle {
                id: "hud_proc_chime",
                title: "Build Completion Soft Chime",
                subtitle: "Play a gentle chime when a tracked build or agent task finishes.",
                on: g.config.process_monitor_chime,
                action: SettingsAction::ToggleProcessMonitorChime,
            },
        ],
    );

    y
}

pub(super) unsafe fn draw_widgets_and_calendar(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
    cy_base: f32,
) -> f32 {
    // 1. Dock Pages Visibility & Order
    let pages_snap = g.config.pages.clone();
    let enabled_pages: Vec<_> = pages_snap.iter().filter(|p| p.enabled).cloned().collect();
    let hidden_pages: Vec<_> = pages_snap.iter().filter(|p| !p.enabled).cloned().collect();
    let row_h = 58.0_f32;

    y = draw_card_header(dc, r, x, y, w, "IN YOUR NOTCH · Drag to Reorder Dock Pages");
    let en_h = (enabled_pages.len().max(1) as f32) * row_h + 4.0;
    let en_box = rect(x, y, x + w, y + en_h);
    draw_card_box(dc, en_box);
    g.record_anchor("wc_pages_order", y - cy_base, en_h);
    draw_card_highlight_if_active(dc, g, "wc_pages_order", en_box, 14.0);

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
        draw_text_aligned(dc, &r.f_small, "⋮⋮", rect(x + 8.0, ry, x + 28.0, ry + row_h), rgba(150, 158, 178, 0.85), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        let num_r = rect(x + 30.0, ry + 17.0, x + 52.0, ry + 39.0);
        fill_rounded(dc, num_r, 6.0, rgba(34, 197, 94, 0.18));
        draw_text_aligned(dc, &r.f_small, &format!("{}", slot_idx + 1), num_r, rgba(134, 239, 172, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);

        draw_text_aligned(dc, &r.f_bold, pc.id.label(), rect(x + 62.0, ry + 7.0, x + w - 74.0, ry + 27.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(dc, &r.f_small, pc.id.description(), rect(x + 62.0, ry + 28.0, x + w - 74.0, ry + row_h - 6.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, false);
        g.hit_boxes.push(HitBox { x: x + 6.0, y: ry + 4.0, w: w - 78.0, h: row_h - 8.0, action: SettingsAction::StartDragPage(pc.id, slot_idx), slider: None });

        let sw_x = x + w - 58.0;
        let sw_y = ry + 17.0;
        fill_rounded(dc, rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0), 12.0, rgba(52, 199, 89, 1.0));
        fill_rounded(dc, rect(sw_x + 20.0, sw_y + 2.0, sw_x + 40.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
        g.hit_boxes.push(HitBox { x: sw_x - 6.0, y: ry + 4.0, w: 60.0, h: row_h - 8.0, action: SettingsAction::TogglePageEnabled(pc.id), slider: None });

        if slot_idx + 1 < enabled_pages.len() {
            draw_row_divider(dc, x, ry + row_h, w);
        }
    }
    y += en_h + CARD_GAP;

    if !hidden_pages.is_empty() {
        y = draw_card_header(dc, r, x, y, w, "HIDDEN PAGES");
        let hid_h = hidden_pages.len() as f32 * row_h + 4.0;
        draw_card_box(dc, rect(x, y, x + w, y + hid_h));
        for (hi, pc) in hidden_pages.iter().enumerate() {
            let ry = y + hi as f32 * row_h;
            draw_text_aligned(dc, &r.f_bold, pc.id.label(), rect(x + 18.0, ry + 7.0, x + w - 74.0, ry + 27.0), rgba(244, 244, 248, 0.50), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_small, pc.id.description(), rect(x + 18.0, ry + 28.0, x + w - 74.0, ry + row_h - 6.0), rgba(148, 154, 174, 0.45), DWRITE_TEXT_ALIGNMENT_LEADING, false);
            let sw_x = x + w - 58.0;
            let sw_y = ry + 17.0;
            fill_rounded(dc, rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0), 12.0, rgba(58, 61, 74, 1.0));
            fill_rounded(dc, rect(sw_x + 2.0, sw_y + 2.0, sw_x + 22.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
            g.hit_boxes.push(HitBox { x: sw_x - 6.0, y: ry + 4.0, w: 60.0, h: row_h - 8.0, action: SettingsAction::TogglePageEnabled(pc.id), slider: None });
            if hi + 1 < hidden_pages.len() {
                draw_row_divider(dc, x, ry + row_h, w);
            }
        }
        y += hid_h + CARD_GAP;
    }

    // Tab Open Behavior
    y = draw_card_header(dc, r, x, y, w, "Tab Open Behavior");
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
                id: "wc_remember_tab",
                title: "Remember Last Active Tab",
                subtitle: "Reopen the tab you were using last, or always start on your Default Open Tab.",
                on: g.config.remember_last_tab,
                action: SettingsAction::ToggleRememberLastTab,
            },
            CardRow::Button {
                id: "wc_reset_pages",
                title: "Restore Default Page Order",
                subtitle: "Re-enable all Notch dock tabs and restore their factory order.",
                btn_label: "Reset Pages".into(),
                action: SettingsAction::ResetPageOrder,
            },
        ],
    );

    let def_card_h = 96.0_f32;
    let def_box = rect(x, y, x + w, y + def_card_h);
    draw_card_box(dc, def_box);
    g.record_anchor("wc_default_tab", y - cy_base, def_card_h);
    draw_card_highlight_if_active(dc, g, "wc_default_tab", def_box, 14.0);
    draw_text_aligned(dc, &r.f_body, "Default Open Tab", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Pick which tab opens first when Remember Last Active Tab is turned off.", rect(x + 16.0, y + 29.0, x + w - 16.0, y + 46.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let dt_gap = 6.0_f32;
    let dt_n = PageId::ALL.len();
    let dt_w = (w - 32.0 - dt_gap * (dt_n as f32 - 1.0)) / dt_n as f32;
    for (di, pid) in PageId::ALL.into_iter().enumerate() {
        let bx = x + 16.0 + di as f32 * (dt_w + dt_gap);
        let br = rect(bx, y + 52.0, bx + dt_w, y + 84.0);
        let sel = g.config.default_open_tab == pid;
        fill_rounded(dc, br, 8.0, if sel { rgba(34, 197, 94, 0.84) } else { rgba(26, 26, 29, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, pid.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.82 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: dt_w, h: 32.0, action: SettingsAction::SetDefaultOpenTab(pid), slider: None });
    }
    y += def_card_h + CARD_GAP;

    // Dock Live Preview
    let dock_anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
    y = draw_card_header(dc, r, x, y, w, "Bottom Dock · Live Preview");
    draw_card_box(dc, rect(x, y, x + w, y + 68.0));
    let pill_shell = rect(x + 14.0, y + 10.0, x + w - 14.0, y + 58.0);
    fill_rounded(dc, pill_shell, 16.0, rgba(0, 0, 0, 1.0));
    let shown_pages: Vec<_> = enabled_pages.iter().take(9).collect();
    let n_pages = shown_pages.len().max(1);
    let active_slot = ((dock_anim_s / 1.8) as usize) % n_pages;
    let dock_w = (n_pages as f32) * 34.0 + (n_pages.saturating_sub(1) as f32) * 8.0;
    let dock_start_x = (pill_shell.left + pill_shell.right) * 0.5 - dock_w * 0.5;
    let dock_cy = y + 34.0;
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
        draw_page_dock_icon(dc, &id_tx, page, sx + 17.0, dock_cy, if is_act { rgba(248, 250, 252, 0.98) } else { rgba(255, 255, 255, 0.50) }, g.config.animated_tab_icons_enabled, 0.0, &empty_spec, is_act && page == crate::app::CarouselPage::Music);
    }
    y += 68.0 + CARD_GAP;

    // 2. Snap-Grid & Floating Desktop Widgets
    g.config.normalize_widgets();
    let detached_cnt = g.config.widgets.iter().filter(|ws| ws.enabled && ws.detached).count();
    y = draw_card_header(dc, r, x, y, w, "Snap-Grid & Floating Desktop Widgets");
    let top_h = 58.0_f32;
    let top_box = rect(x, y, x + w, y + top_h);
    draw_card_box(dc, top_box);
    g.record_anchor("wc_dock_all", y - cy_base, top_h);
    draw_card_highlight_if_active(dc, g, "wc_dock_all", top_box, 14.0);
    draw_text_aligned(dc, &r.f_bold, &format!("{detached_cnt} detached widget(s) active on desktop"), rect(x + 16.0, y + 8.0, x + w - 250.0, y + 29.0), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Drag any card outside the Widgets tab or toggle Float below to pin it on your desktop.", rect(x + 16.0, y + 30.0, x + w - 250.0, y + 50.0), rgba(148, 154, 174, 0.90), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let dock_r = rect(x + w - 236.0, y + 14.0, x + w - 122.0, y + 44.0);
    fill_rounded(dc, dock_r, 9.0, if detached_cnt > 0 { rgba(56, 189, 248, 0.24) } else { rgba(26, 26, 30, 1.0) });
    draw_text_aligned(dc, &r.f_small, "Dock All Widgets", dock_r, if detached_cnt > 0 { rgba(186, 230, 253, 0.98) } else { rgba(140, 146, 164, 0.72) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: dock_r.left, y: dock_r.top, w: dock_r.right - dock_r.left, h: 30.0, action: SettingsAction::DockAllWidgets, slider: None });
    let rst_r = rect(x + w - 114.0, y + 14.0, x + w - 12.0, y + 44.0);
    fill_rounded(dc, rst_r, 9.0, rgba(26, 26, 30, 1.0));
    draw_text_aligned(dc, &r.f_small, "Reset Order", rst_r, rgba(220, 224, 234, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: rst_r.left, y: rst_r.top, w: rst_r.right - rst_r.left, h: 30.0, action: SettingsAction::ResetWidgetsOrder, slider: None });
    y += top_h + CARD_GAP;

    // Widget rows with wrapped subtitles (fixes clipping!)
    let snapshot = g.config.widgets.clone();
    let w_text_left = x + 46.0;
    let w_text_right = x + w - 268.0;
    let w_text_w = (w_text_right - w_text_left).max(110.0);
    let w_subs: Vec<(&'static str, f32)> = snapshot
        .iter()
        .map(|wc| {
            let sub = match wc.id {
                config::WidgetId::ConnectedDevicesBattery => "Shows Bluetooth peripheral batteries; auto-hides when none are connected.",
                config::WidgetId::PowerPerformance => "Switch Windows Power Plan and Nens Power Mode in one click.",
                config::WidgetId::CodingAgentsDevStatus => "Live agy and Cargo build status timer with optional custom note.",
                config::WidgetId::QuickNotesScratchpad => "3-line scratchpad synced directly with Shelf Notes.",
                config::WidgetId::Weather => "Local weather temperature, sky conditions, and city summary.",
                config::WidgetId::Clock => "Live clock, date, day/night icon, and daily progress bar.",
                config::WidgetId::SystemVitals => "Live CPU, RAM, GPU, and battery rings plus Nens memory stats.",
                config::WidgetId::QuickActions => "One-tap Mute Mic, Lock PC, DND, and Bluetooth toggles.",
                config::WidgetId::LiveTicker => "Live FX currencies, crypto prices, stock tickers, or sports scores (60s refresh when enabled).",
            };
            let sh = measure_wrapped_text_h(&r.dwrite, &r.f_small, sub, w_text_w).max(15.0);
            let rh = (11.0 + 20.0 + 2.0 + sh + 11.0).max(58.0);
            (sub, rh)
        })
        .collect();
    let pool_h: f32 = w_subs.iter().map(|&(_, rh)| rh).sum();
    let pool_box = rect(x, y, x + w, y + pool_h);
    draw_card_box(dc, pool_box);
    g.record_anchor("wc_widgets_pool", y - cy_base, pool_h);
    draw_card_highlight_if_active(dc, g, "wc_widgets_pool", pool_box, 14.0);

    let mut wy = y;
    for (idx, (wc, &(sub, rh))) in snapshot.iter().zip(w_subs.iter()).enumerate() {
        let ctrl_cy = wy + rh * 0.5;
        let num_r = rect(x + 14.0, ctrl_cy - 11.0, x + 36.0, ctrl_cy + 11.0);
        fill_rounded(dc, num_r, 6.0, if wc.enabled { rgba(56, 189, 248, 0.18) } else { rgba(40, 42, 50, 0.60) });
        draw_text_aligned(dc, &r.f_small, &format!("{}", idx + 1), num_r, if wc.enabled { rgba(125, 211, 252, 1.0) } else { rgba(140, 145, 162, 0.72) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);

        draw_text_aligned(dc, &r.f_bold, wc.id.label(), rect(w_text_left, wy + 10.0, w_text_right, wy + 30.0), rgba(244, 244, 248, if wc.enabled { 1.0 } else { 0.52 }), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(dc, &r.f_small, sub, rect(w_text_left, wy + 31.0, w_text_right, wy + rh - 8.0), rgba(148, 154, 174, if wc.enabled { 0.92 } else { 0.45 }), DWRITE_TEXT_ALIGNMENT_LEADING, false);

        let up_r = rect(x + w - 252.0, ctrl_cy - 13.0, x + w - 226.0, ctrl_cy + 13.0);
        fill_rounded(dc, up_r, 7.0, rgba(26, 26, 30, 1.0));
        draw_text_aligned(dc, &r.f_small, "↑", up_r, rgba(226, 232, 240, if idx > 0 { 0.94 } else { 0.30 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: up_r.left, y: up_r.top, w: 26.0, h: 26.0, action: SettingsAction::MoveWidgetUp(wc.id), slider: None });

        let dn_r = rect(x + w - 222.0, ctrl_cy - 13.0, x + w - 196.0, ctrl_cy + 13.0);
        fill_rounded(dc, dn_r, 7.0, rgba(26, 26, 30, 1.0));
        draw_text_aligned(dc, &r.f_small, "↓", dn_r, rgba(226, 232, 240, if idx + 1 < snapshot.len() { 0.94 } else { 0.30 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: dn_r.left, y: dn_r.top, w: 26.0, h: 26.0, action: SettingsAction::MoveWidgetDown(wc.id), slider: None });

        let fl_r = rect(x + w - 190.0, ctrl_cy - 13.0, x + w - 126.0, ctrl_cy + 13.0);
        fill_rounded(dc, fl_r, 8.0, if wc.detached { rgba(56, 189, 248, 0.28) } else { rgba(26, 26, 30, 1.0) });
        draw_text_aligned(dc, &r.f_small, if wc.detached { "Floating" } else { "Float" }, fl_r, if wc.detached { rgba(186, 230, 253, 1.0) } else { rgba(212, 214, 224, 0.88) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: fl_r.left, y: fl_r.top, w: 64.0, h: 26.0, action: SettingsAction::ToggleWidgetDetached(wc.id), slider: None });

        let top_r = rect(x + w - 120.0, ctrl_cy - 13.0, x + w - 66.0, ctrl_cy + 13.0);
        fill_rounded(dc, top_r, 8.0, if wc.always_on_top { rgba(34, 197, 94, 0.22) } else { rgba(26, 26, 30, 1.0) });
        draw_text_aligned(dc, &r.f_small, if wc.always_on_top { "Top" } else { "Norm" }, top_r, if wc.always_on_top { rgba(134, 239, 172, 0.96) } else { rgba(161, 161, 175, 0.82) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: top_r.left, y: top_r.top, w: 54.0, h: 26.0, action: SettingsAction::ToggleWidgetAlwaysOnTop(wc.id), slider: None });

        let sw_x = x + w - 56.0;
        let sw_y = ctrl_cy - 12.0;
        fill_rounded(dc, rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0), 12.0, if wc.enabled { rgba(52, 199, 89, 1.0) } else { rgba(58, 61, 74, 1.0) });
        let knob_x = if wc.enabled { sw_x + 20.0 } else { sw_x + 2.0 };
        fill_rounded(dc, rect(knob_x, sw_y + 2.0, knob_x + 20.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
        g.hit_boxes.push(HitBox { x: sw_x - 4.0, y: wy + 4.0, w: 54.0, h: rh - 8.0, action: SettingsAction::ToggleWidgetEnabled(wc.id), slider: None });

        if idx + 1 < snapshot.len() {
            draw_row_divider(dc, x, wy + rh, w);
        }
        wy += rh;
    }
    y += pool_h + CARD_GAP;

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
                id: "wc_dock_on_notch_body",
                title: "Dock on Notch Body Touch",
                subtitle: "Floating widgets dock when dropped anywhere over the open Notch body (falls back to the top strip when off).",
                on: g.config.dock_on_notch_body,
                action: SettingsAction::ToggleDockOnNotchBody,
            },
            CardRow::Toggle {
                id: "wc_clock_12h",
                title: "12-Hour Clock Format",
                subtitle: "Display AM/PM 12-hour time in the Clock widget and header (off = 24-hour).",
                on: g.config.clock_12h_format,
                action: SettingsAction::ToggleClock12hFormat,
            },
            CardRow::Toggle {
                id: "wc_clock_analog",
                title: "Minimal Analog Clock Face",
                subtitle: "Switch the Clock widget between crisp Digital time and a Minimal OLED Analog dial.",
                on: g.config.clock_analog_face,
                action: SettingsAction::ToggleClockAnalogFace,
            },
            CardRow::Toggle {
                id: "wc_weather_motion",
                title: "Ambient Vector Weather Motion",
                subtitle: "Subtle rain streaks, twinkling night stars, and drifting clouds in Weather (paused in Light / Battery Saver).",
                on: g.config.weather_ambient_motion,
                action: SettingsAction::ToggleWeatherAmbientMotion,
            },
        ],
    );

    // Live Ticker Configuration
    y = draw_card_header(dc, r, x, y, w, "Live Ticker · Watchlist & Mode");
    let lt_h = 136.0_f32;
    let lt_box = rect(x, y, x + w, y + lt_h);
    draw_card_box(dc, lt_box);
    g.record_anchor("wc_live_ticker", y - cy_base, lt_h);
    draw_card_highlight_if_active(dc, g, "wc_live_ticker", lt_box, 14.0);
    let lt_modes = config::LiveTickerMode::ALL;
    let lt_gap = 6.0_f32;
    let lt_btn_w = (w - 32.0 - lt_gap * (lt_modes.len() as f32 - 1.0)) / lt_modes.len() as f32;
    for (mi, &mode) in lt_modes.iter().enumerate() {
        let bx = x + 16.0 + mi as f32 * (lt_btn_w + lt_gap);
        let br = rect(bx, y + 12.0, bx + lt_btn_w, y + 42.0);
        let sel = g.config.live_ticker_mode == mode;
        fill_rounded(dc, br, 8.0, if sel { rgba(59, 130, 246, 0.88) } else { rgba(26, 26, 30, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, mode.label(), br, rgba(255, 255, 255, if sel { 1.0 } else { 0.82 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: lt_btn_w, h: 30.0, action: SettingsAction::SetLiveTickerMode(mode), slider: None });
    }
    let (lt_hint, lt_placeholder) = match g.config.live_ticker_mode {
        config::LiveTickerMode::Currencies => ("Comma-separated FX pairs (keyless open.er-api):", "USD/EGP, EUR/EGP"),
        config::LiveTickerMode::Crypto => ("Comma-separated CoinGecko symbols:", "BTC, ETH"),
        config::LiveTickerMode::Stocks => ("Comma-separated stock tickers:", "NVDA, AAPL"),
        config::LiveTickerMode::Sports => ("Comma-separated favorite teams or leagues:", "Real Madrid, Liverpool, Al Ahly"),
    };
    draw_text_aligned(dc, &r.f_small, lt_hint, rect(x + 16.0, y + 52.0, x + w - 16.0, y + 70.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let lt_inp_w = (w - 116.0).max(120.0);
    let lt_inp_r = rect(x + 16.0, y + 76.0, x + 16.0 + lt_inp_w, y + 110.0);
    let lt_foc = g.focused == EditField::LiveTickerConfigInput;
    fill_rounded(dc, lt_inp_r, 8.0, rgba(10, 10, 13, 1.0));
    stroke_rounded(dc, lt_inp_r, 8.0, if lt_foc { rgba(59, 130, 246, 0.92) } else { rgba(255, 255, 255, 0.10) }, if lt_foc { 1.4 } else { 1.0 });
    let lt_disp = if g.live_ticker_input_buf.is_empty() { lt_placeholder } else { g.live_ticker_input_buf.as_str() };
    draw_text_aligned(dc, &r.f_small, lt_disp, rect(lt_inp_r.left + 10.0, lt_inp_r.top, lt_inp_r.right - 10.0, lt_inp_r.bottom), if g.live_ticker_input_buf.is_empty() { rgba(130, 136, 154, 0.80) } else { rgba(244, 244, 248, 0.96) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: lt_inp_r.left, y: lt_inp_r.top, w: lt_inp_r.right - lt_inp_r.left, h: 34.0, action: SettingsAction::FocusField(EditField::LiveTickerConfigInput), slider: None });
    let lt_apply_r = rect(lt_inp_r.right + 10.0, y + 76.0, x + w - 16.0, y + 110.0);
    fill_rounded(dc, lt_apply_r, 8.0, rgba(59, 130, 246, 0.90));
    draw_text_aligned(dc, &r.f_bold, "Apply", lt_apply_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: lt_apply_r.left, y: lt_apply_r.top, w: lt_apply_r.right - lt_apply_r.left, h: 34.0, action: SettingsAction::ApplyLiveTickerConfig, slider: None });
    y += lt_h + CARD_GAP;

    // Coding Agents Note & File Path
    y = draw_card_header(dc, r, x, y, w, "Coding Agents & Dev Status Note");
    let dev_h = 128.0_f32;
    let dev_box = rect(x, y, x + w, y + dev_h);
    draw_card_box(dc, dev_box);
    g.record_anchor("wc_dev_note", y - cy_base, dev_h);
    draw_card_highlight_if_active(dc, g, "wc_dev_note", dev_box, 14.0);
    draw_text_aligned(dc, &r.f_small, "Display a personal reminder or 1-line status text file inside the Coding Agents widget.", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 28.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Custom Status Note:", rect(x + 16.0, y + 34.0, x + 170.0, y + 66.0), rgba(212, 214, 224, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let note_r = rect(x + 174.0, y + 34.0, x + w - 16.0, y + 66.0);
    let note_foc = g.focused == EditField::DevStatusNote;
    fill_rounded(dc, note_r, 8.0, rgba(24, 24, 28, 1.0));
    stroke_rounded(dc, note_r, 8.0, if note_foc { rgba(10, 132, 255, 0.92) } else { rgba(255, 255, 255, 0.08) }, if note_foc { 1.3 } else { 1.0 });
    let note_disp = if g.config.dev_status_custom_note.is_empty() { "Optional note or quota reminder..." } else { g.config.dev_status_custom_note.as_str() };
    draw_text_aligned(dc, &r.f_small, note_disp, rect(note_r.left + 10.0, note_r.top, note_r.right - 10.0, note_r.bottom), if g.config.dev_status_custom_note.is_empty() { rgba(130, 136, 154, 0.78) } else { rgba(244, 244, 248, 0.96) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: note_r.left, y: note_r.top, w: note_r.right - note_r.left, h: 32.0, action: SettingsAction::FocusField(EditField::DevStatusNote), slider: None });

    draw_text_aligned(dc, &r.f_small, "Optional Status File Path:", rect(x + 16.0, y + 78.0, x + 170.0, y + 110.0), rgba(212, 214, 224, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let path_r = rect(x + 174.0, y + 78.0, x + w - 16.0, y + 110.0);
    let path_foc = g.focused == EditField::DevStatusFilePath;
    fill_rounded(dc, path_r, 8.0, rgba(24, 24, 28, 1.0));
    stroke_rounded(dc, path_r, 8.0, if path_foc { rgba(10, 132, 255, 0.92) } else { rgba(255, 255, 255, 0.08) }, if path_foc { 1.3 } else { 1.0 });
    let path_disp = if g.config.dev_status_file_path.is_empty() { "Optional path to a 1-line status text file..." } else { g.config.dev_status_file_path.as_str() };
    draw_text_aligned(dc, &r.f_small, path_disp, rect(path_r.left + 10.0, path_r.top, path_r.right - 10.0, path_r.bottom), if g.config.dev_status_file_path.is_empty() { rgba(130, 136, 154, 0.78) } else { rgba(244, 244, 248, 0.96) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: path_r.left, y: path_r.top, w: path_r.right - path_r.left, h: 32.0, action: SettingsAction::FocusField(EditField::DevStatusFilePath), slider: None });
    y += dev_h + CARD_GAP;

    // 3. Calendar & .ics Subscriptions
    y = draw_card_header(dc, r, x, y, w, "Calendar & .ics Subscriptions");
    y = draw_settings_card(
        dc,
        r,
        g,
        x,
        y,
        w,
        cy_base,
        &[CardRow::Toggle {
            id: "wc_cal_live_pill",
            title: "Upcoming Event Live Pill",
            subtitle: "Show a countdown pill in the closed Notch before your next event starts (respects Media priority).",
            on: g.config.calendar_live_pill_enabled,
            action: SettingsAction::ToggleCalendarLivePill,
        }],
    );

    let cad_h = 136.0_f32;
    draw_card_box(dc, rect(x, y, x + w, y + cad_h));
    g.record_anchor("wc_cal_lead", y - cy_base, 66.0);
    g.record_anchor("wc_cal_sync_int", y + 68.0 - cy_base, 66.0);
    draw_card_highlight_if_active(dc, g, "wc_cal_lead", rect(x + 2.0, y + 2.0, x + w - 2.0, y + 66.0), 12.0);
    draw_card_highlight_if_active(dc, g, "wc_cal_sync_int", rect(x + 2.0, y + 68.0, x + w - 2.0, y + cad_h - 2.0), 12.0);

    let leads: [(u32, &str); 3] = [(15, "15 min"), (30, "30 min"), (60, "60 min")];
    draw_text_aligned(dc, &r.f_body, "Upcoming Pill Lead Window", rect(x + 16.0, y + 10.0, x + w - 216.0, y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "Minutes before an event the closed-Notch countdown appears.", rect(x + 16.0, y + 30.0, x + w - 216.0, y + 60.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, false);
    for (i, (mins, lbl)) in leads.iter().enumerate() {
        let bx = x + w - 196.0 + i as f32 * 62.0;
        let br = rect(bx, y + 19.0, bx + 56.0, y + 47.0);
        let sel = g.config.calendar_lead_mins == *mins;
        fill_rounded(dc, br, 8.0, if sel { rgba(59, 130, 246, 0.88) } else { rgba(26, 26, 30, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, lbl, br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: 56.0, h: 28.0, action: SettingsAction::SetCalendarLeadMins(*mins), slider: None });
    }
    draw_row_divider(dc, x, y + 68.0, w);

    let int_y = y + 68.0;
    draw_text_aligned(dc, &r.f_body, ".ics Feed Background Refresh", rect(x + 16.0, int_y + 10.0, x + w - 216.0, int_y + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, "How often subscribed Google, Outlook, or local .ics feeds sync.", rect(x + 16.0, int_y + 30.0, x + w - 216.0, int_y + 60.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, false);
    for (i, (mins, lbl)) in leads.iter().enumerate() {
        let bx = x + w - 196.0 + i as f32 * 62.0;
        let br = rect(bx, int_y + 19.0, bx + 56.0, int_y + 47.0);
        let sel = g.config.calendar_sync_interval_mins == *mins;
        fill_rounded(dc, br, 8.0, if sel { rgba(59, 130, 246, 0.88) } else { rgba(26, 26, 30, 1.0) });
        draw_text_aligned(dc, if sel { &r.f_bold } else { &r.f_small }, lbl, br, rgba(255, 255, 255, if sel { 1.0 } else { 0.84 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: 56.0, h: 28.0, action: SettingsAction::SetCalendarSyncInterval(*mins), slider: None });
    }
    y += cad_h + CARD_GAP;

    // External .ics Feeds Management
    y = draw_card_header(dc, r, x, y, w, "External .ics Feeds (Google, Outlook, iCloud, Local .ics)");
    let n_subs = g.config.calendar_subscriptions.len();
    let list_h = if n_subs == 0 { 42.0 } else { n_subs as f32 * 46.0 };
    let feed_card_h = 84.0 + list_h + 62.0;
    let feed_box = rect(x, y, x + w, y + feed_card_h);
    draw_card_box(dc, feed_box);
    g.record_anchor("wc_cal_feeds", y - cy_base, feed_card_h);
    draw_card_highlight_if_active(dc, g, "wc_cal_feeds", feed_box, 14.0);

    draw_text_aligned(dc, &r.f_small, "Paste an https://, webcal://, or local .ics file path to mirror external events into your Calendar tab.", rect(x + 16.0, y + 10.0, x + w - 16.0, y + 28.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let inp_w = (w - 126.0).max(120.0);
    let inp_r = rect(x + 16.0, y + 34.0, x + 16.0 + inp_w, y + 68.0);
    let inp_foc = g.focused == EditField::CalendarIcsInput;
    fill_rounded(dc, inp_r, 8.0, rgba(10, 10, 13, 1.0));
    stroke_rounded(dc, inp_r, 8.0, if inp_foc { rgba(59, 130, 246, 0.92) } else { rgba(255, 255, 255, 0.10) }, if inp_foc { 1.4 } else { 1.0 });
    let inp_txt = if g.calendar_ics_buf.is_empty() { "Paste https://... .ics URL or local C:\\path\\cal.ics" } else { g.calendar_ics_buf.as_str() };
    draw_text_aligned(dc, &r.f_small, inp_txt, rect(inp_r.left + 10.0, inp_r.top, inp_r.right - 10.0, inp_r.bottom), if g.calendar_ics_buf.is_empty() { rgba(130, 136, 154, 0.80) } else { rgba(244, 244, 248, 0.96) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: inp_r.left, y: inp_r.top, w: inp_r.right - inp_r.left, h: 34.0, action: SettingsAction::FocusField(EditField::CalendarIcsInput), slider: None });
    let add_r = rect(inp_r.right + 10.0, y + 34.0, x + w - 16.0, y + 68.0);
    fill_rounded(dc, add_r, 8.0, rgba(59, 130, 246, 0.90));
    draw_text_aligned(dc, &r.f_bold, "Add Feed", add_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: add_r.left, y: add_r.top, w: add_r.right - add_r.left, h: 34.0, action: SettingsAction::AddCalendarSubscription, slider: None });

    let mut sy = y + 78.0;
    if n_subs == 0 {
        draw_text_aligned(dc, &r.f_small, "No external feeds added. Local events in the Calendar tab work 100% offline.", rect(x + 16.0, sy, x + w - 16.0, sy + 34.0), rgba(148, 163, 184, 0.84), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        sy += 42.0;
    } else {
        for idx in 0..n_subs {
            let sub = g.config.calendar_subscriptions[idx].clone();
            let row_r = rect(x + 16.0, sy + 2.0, x + w - 16.0, sy + 42.0);
            fill_rounded(dc, row_r, 9.0, rgba(22, 23, 28, 1.0));
            let label = crate::widgets::calendar::normalize_ics_source_label(&sub);
            let txt = format!("{label}  ·  {}", sub.url_or_path);
            draw_text_aligned(dc, &r.f_small, &txt, rect(row_r.left + 12.0, row_r.top, row_r.right - 118.0, row_r.bottom), if sub.enabled { rgba(240, 243, 252, 0.94) } else { rgba(130, 136, 152, 0.65) }, DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let tog_r = rect(row_r.right - 108.0, row_r.top + 6.0, row_r.right - 46.0, row_r.bottom - 6.0);
            fill_rounded(dc, tog_r, 7.0, if sub.enabled { rgba(16, 185, 129, 0.24) } else { rgba(38, 40, 48, 0.90) });
            draw_text_aligned(dc, &r.f_small, if sub.enabled { "Active" } else { "Paused" }, tog_r, if sub.enabled { rgba(110, 231, 183, 0.96) } else { rgba(160, 166, 180, 0.85) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: tog_r.left, y: tog_r.top, w: 62.0, h: 28.0, action: SettingsAction::ToggleCalendarSubscription(idx), slider: None });
            let rem_r = rect(row_r.right - 38.0, row_r.top + 6.0, row_r.right - 8.0, row_r.bottom - 6.0);
            fill_rounded(dc, rem_r, 7.0, rgba(244, 63, 94, 0.20));
            draw_text_aligned(dc, &r.f_bold, "×", rem_r, rgba(254, 205, 211, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: rem_r.left, y: rem_r.top, w: 30.0, h: 28.0, action: SettingsAction::RemoveCalendarSubscription(idx), slider: None });
            sy += 46.0;
        }
    }
    draw_row_divider(dc, x, sy + 4.0, w);
    let (cached_events, synced_epoch) = crate::widgets::calendar::load_synced_cache();
    let status_txt = if synced_epoch == 0 {
        "Not synced yet (local calendar active)".to_string()
    } else {
        format!("Cached {} upcoming event{} · Last sync epoch {}", cached_events.len(), if cached_events.len() == 1 { "" } else { "s" }, synced_epoch)
    };
    draw_text_aligned(dc, &r.f_body, "Sync External Calendars", rect(x + 16.0, sy + 10.0, x + w - 150.0, sy + 30.0), rgba(244, 244, 248, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_small, &status_txt, rect(x + 16.0, sy + 30.0, x + w - 150.0, sy + 52.0), rgba(148, 154, 174, 0.92), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let sync_r = rect(x + w - 134.0, sy + 16.0, x + w - 16.0, sy + 46.0);
    fill_rounded(dc, sync_r, 8.0, rgba(255, 255, 255, 0.11));
    draw_text_aligned(dc, &r.f_small, "Sync Now", sync_r, rgba(255, 255, 255, 0.98), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: sync_r.left, y: sync_r.top, w: 118.0, h: 30.0, action: SettingsAction::SyncCalendarsNow, slider: None });

    y += feed_card_h + CARD_GAP;
    y
}
