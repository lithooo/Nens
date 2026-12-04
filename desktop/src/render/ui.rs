//! Direct2D Frameless Dynamic Island renderer:
//! OLED Classic Solid Black, harmonized album-art ambient glow,
//! smooth bezel glide transitions, per-page spring morphing, tactile micro-interactions,
//! Apple Music fade-masked synced lyrics, Shelf + Clipboard History, Ask Gemini AI + Snip,
//! and frameless consistent-timestamp Egypt Prayer Solar Arc.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D_RECT_F,
};
use windows_core::Interface;
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DeviceContext, ID2D1Factory1, ID2D1LinearGradientBrush, ID2D1RenderTarget,
    ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_WEIGHT_BOLD, DWRITE_HIT_TEST_METRICS,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_READING_DIRECTION_LEFT_TO_RIGHT,
    DWRITE_READING_DIRECTION_RIGHT_TO_LEFT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows_numerics::{Matrix3x2, Vector2};

use crate::app::{
    action_control_id, get_tick_ms, AppState, CarouselPage, FocusedField, HitTarget, HudKind,
    LightboxTarget, LiveActivity, NotchLifecycle, PhoneContinuityBanner, PillContentKey,
    ShelfMode, UiAction, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W,
};
use crate::config::{
    AccentColorMode, AiMode, FloatingLyricsStyle, FocusSoundKind, MascotExpression, MediaBgMode,
    MediaBgPreset, MotionPreset, NotchShapeMode, RecFormat, RecFps, RecResolution, RecTarget,
};
use crate::widgets::phone_drop::{friendly_phone_display_name, PhoneConnectionRoute};
use crate::logger;
use crate::render::geometry::{create_squircle_rect_path, rgba, rgba_f, ElasticNotchDeform};
use crate::render::gpu::GpuRenderer;
use crate::render::markdown::{
    contains_arabic_rtl, parse_inline_styles, parse_markdown_blocks, MdBlock,
};
use crate::util::spring::lerp;
use crate::widgets::clipboard_history::{ClipboardPayload, SmartClipKind};
use crate::widgets::gemini_live::LiveConnectionState;
use crate::widgets::hud_monitors::DeviceKind;
use crate::widgets::lyrics::LyricsState;
use crate::widgets::media_preview::{classify_preview_path, format_time_secs, PreviewKind};
use crate::widgets::prayer::{
    format_gregorian_short, gregorian_to_hijri, localize_city_ar, qibla_bearing, qibla_dir_ar,
    to_arabic_digits, PrayerEntry, PrayerKind,
};
use crate::win32::settings_window::SettingsSection;

static LOGGED_END_DRAW_ERR: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn render_app(gpu: &mut GpuRenderer, app: &mut AppState) {
    let media_rev = app.media.artwork_revision;
    let media_bytes = app.media.thumbnail_bytes.clone();
    gpu.sync_cached_bitmaps(media_rev, &media_bytes, 0, None);
    if gpu.media_art_just_changed {
        gpu.media_art_just_changed = false;
        if app.config.motion_preset != MotionPreset::ReducedMotion {
            app.art_crossfade_t.snap(0.0);
            app.art_crossfade_t.set_target(1.0);
        } else {
            app.art_crossfade_t.snap(1.0);
        }
    }
    gpu.sync_webcam_bitmap(
        app.webcam_frame.active && app.webcam_frame.ready,
        app.webcam_frame.revision,
        app.webcam_frame.width,
        app.webcam_frame.height,
        &app.webcam_frame.bgra,
    );
    if let Some((rev, lw, lh, ref lbgra)) = app.live_state.screen_preview_bgra {
        gpu.sync_live_preview_bitmap(
            app.live_state.active && app.live_state.screen_share_on,
            rev,
            lw,
            lh,
            lbgra,
        );
    } else {
        gpu.sync_live_preview_bitmap(false, 0, 0, 0, &[]);
    }
    app.update_ambient_from_rgb(gpu.media_ambient_rgb);
    app.update_liquid_palette(gpu.media_palette);

    app.hit_targets.clear();
    app.shelf_card_bounds_dip.clear();
    app.ai_scroll_bounds_dip = None;
    app.shelf_scroll_bounds_dip = None;
    app.shelf_phone_drop_bounds_dip = None;
    app.ai_model_menu_bounds_dip = None;
    app.dock_bounds_dip = None;
    app.vol_popover_bounds_dip = None;
    app.side_rec.base_bounds_dip = None;
    app.side_focus.base_bounds_dip = None;

    let vis = app.visibility_t.value.clamp(0.0, 1.0);
    if vis <= 0.008 && app.lifecycle == NotchLifecycle::Hidden {
        let dc = gpu.dc.clone();
        let cx_hidden = CANVAS_LOGICAL_W * 0.5;
        unsafe {
            dc.BeginDraw();
            dc.SetTransform(&Matrix3x2::identity());
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            if app.config.top_edge_hint && !app.fullscreen_hidden {
                let cx = cx_hidden;
                let (acc_r, acc_g, acc_b) = harmonized_accent(app);
                let hint_op = app.config.top_edge_hint_opacity.clamp(0.05, 1.0);
                let hint_col = if app.ambient_alpha.value > 0.08 {
                    rgba_f(acc_r, acc_g, acc_b, (hint_op * 1.15).min(1.0))
                } else {
                    rgba(255, 255, 255, hint_op)
                };
                fill_rounded(
                    &dc,
                    rect(
                        cx - (app.config.hidden_trigger_width_px.clamp(36.0, 180.0) - 18.0) * 0.5,
                        0.0,
                        cx + (app.config.hidden_trigger_width_px.clamp(36.0, 180.0) - 18.0) * 0.5,
                        2.0,
                    ),
                    1.0,
                    hint_col,
                );
            }
            let _ = dc.EndDraw(None, None);
        }
        gpu.present();
        return;
    }

    let is_eyes_isolated = app.lifecycle == NotchLifecycle::EyesPeek
        || (app.lifecycle == NotchLifecycle::Hidden && app.eyes_peek_isolated);

    let sc = app.effective_scale();
    let ds = app.droplet_stretch.value.clamp(0.0, 1.0);
    let dy = app.droplet_y_scale.value.clamp(0.72, 1.65);
    let ex = if is_eyes_isolated { 0.0 } else { app.expand_t.value };
    let mag_x = if is_eyes_isolated { 0.0 } else { app.mag_pull_x.value.clamp(-24.0, 24.0) };
    let mag_y = if is_eyes_isolated { 0.0 } else { app.mag_pull_y.value.clamp(-14.0, 22.0) };

    // Solid-opacity Liquid Water-Droplet appear/disappear deformation (ZERO opacity fade!)
    let droplet_phase = app.lifecycle != NotchLifecycle::Expanded && ex < 0.08 && vis < 0.995;
    let pour_sin = (vis * std::f32::consts::PI).sin().max(0.0);
    let (meniscus_x, drop_elong_y) = if droplet_phase {
        if app.droplet_dir_opening {
            (
                lerp(0.54, 1.0, (vis / 0.68).clamp(0.0, 1.0).powf(0.72)),
                1.0 + pour_sin * 0.24,
            )
        } else {
            (
                lerp(0.36, 1.0, vis.powf(0.85)),
                1.0 + pour_sin * 0.16,
            )
        }
    } else {
        (1.0, 1.0)
    };
    let pw = (app.pill_w.value * meniscus_x * (1.0 - ds * 0.28)).max(16.0);
    let ph = (app.pill_h.value * dy * drop_elong_y + mag_y * 0.35).max(2.0);

    let is_island = !is_eyes_isolated && app.config.shape_mode == NotchShapeMode::DynamicIsland;
    let island_y = if is_island {
        (8.0 * sc * vis.clamp(0.0, 1.0)).max(0.0)
    } else {
        0.0
    };

    let base_cx = CANVAS_LOGICAL_W * 0.5 + mag_x * (1.0 - ex).clamp(0.0, 1.0);
    let center_x = if !is_eyes_isolated && app.lifecycle == NotchLifecycle::Expanded && ex < 0.99 {
        lerp(app.expand_origin_x.value, base_cx, (0.36 + ex * 0.64).clamp(0.0, 1.0))
    } else {
        base_cx
    };
    let ear = lerp(app.ear_r.value, app.ear_r.value * 0.55, ds) * vis.clamp(0.18, 1.0);
    let pour_round = (1.0 - vis).clamp(0.0, 1.0) * 0.65;
    let br = lerp(app.bottom_r.value, pw * 0.49, ds.max(pour_round)).min(ph * 0.49).max(2.0);
    let ts = resolve_theme_spec(app);

    let deform = if is_eyes_isolated || ds > 0.35 {
        ElasticNotchDeform::default()
    } else {
        ElasticNotchDeform {
            anchor_x: app.edge_anchor.0,
            anchor_y: app.edge_anchor.1,
            vec_x: app.edge_bulge_x.value,
            vec_y: app.edge_bulge_y.value,
            sigma: lerp(48.0, 84.0, ex) * sc,
            ripple_anchor_x: app.edge_ripple_anchor.0,
            ripple_anchor_y: app.edge_ripple_anchor.1,
            ripple_amp: app.edge_ripple_amp.value,
            ripple_phase: app.edge_ripple_phase,
        }
    };

    let now = get_tick_ms();
    let pill_key = app.current_pill_content_key(now);

    // Offscreen crisp compact pill snapshot for universal upward motion-blur transitions (~220ms spring)
    if ex < 0.24 && ds < 0.45 && vis > 0.05 && !is_eyes_isolated {
        if pill_key != app.active_pill_key {
            if app.pill_snapshot_valid {
                gpu.swap_pill_snapshots();
            }
            app.active_pill_key = pill_key;
            if app.config.motion_preset != MotionPreset::ReducedMotion && app.pill_snapshot_valid {
                app.pill_trans_active = true;
                app.pill_trans_t.snap(0.0);
                app.pill_trans_t.set_target(1.0);
            } else {
                app.pill_trans_active = false;
                app.pill_trans_t.snap(1.0);
            }
        }
        if gpu.ensure_pill_snapshot_bitmaps(CANVAS_LOGICAL_W, 128.0) {
            if let (Some(curr_bmp), Some(main_target)) =
                (gpu.pill_curr_bmp.clone(), gpu.target_bitmap.clone())
            {
                let inner_vis = (vis / 0.14).clamp(0.0, 1.0) * (1.0 - ds * 1.8).max(0.0);
                let base_w = (pw / sc).max(120.0);
                let base_h = (ph / sc).max(20.0);
                let base_left = center_x - base_w * 0.5;
                app.notch_top_y_dip = 0.0;
                let dc_snap = gpu.dc.clone();
                unsafe {
                    dc_snap.SetTarget(&curr_bmp);
                    dc_snap.BeginDraw();
                    dc_snap.SetTransform(&Matrix3x2::identity());
                    dc_snap.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                    dc_snap.SetTransform(&scale_around_top_center(center_x, sc));
                    draw_compact_content(gpu, &dc_snap, app, center_x, sc, base_left, base_w, base_h, inner_vis);
                    let _ = dc_snap.EndDraw(None, None);
                    dc_snap.SetTarget(&main_target);
                }
                app.hit_targets.clear();
                app.pill_snapshot_valid = true;
            }
        }
    } else if pill_key != app.active_pill_key {
        app.active_pill_key = pill_key;
    }

    app.notch_top_y_dip = island_y;

    let split_t = if !is_eyes_isolated && ex < 0.20 && ds < 0.45 {
        app.split_gap_t.value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let activities = if is_eyes_isolated { Vec::new() } else { app.live_activities(now) };
    let split_bubble_dip = if split_t > 0.015 && activities.len() >= 2 {
        let bw = match activities[1] {
            LiveActivity::ProcessActive => 68.0 * sc,
            _ => 38.0 * sc,
        };
        let bh = ph;
        let gap = 8.0 * sc * split_t;
        let bx = center_x + pw * 0.5 + ear * 0.35 + gap - bw * (1.0 - split_t) * 0.5;
        Some((bx, island_y, bw, bh, bh * 0.49))
    } else {
        None
    };

    let (notch_geom, notch_outline) = if is_island {
        let cr = lerp(ph * 0.49, app.bottom_r.value.max(22.0), ex)
            .min(ph * 0.49)
            .max(6.0);
        let Some(g) = gpu.floating_island_path_dip(center_x, island_y, pw, ph, cr, deform, true)
        else {
            return;
        };
        let o = gpu.floating_island_path_dip(center_x, island_y, pw, ph, cr, deform, false);
        (g, o)
    } else {
        let Some(g) = gpu.elastic_notch_path_dip(center_x, pw, ph, ear, br, deform, true) else {
            return;
        };
        let o = gpu.elastic_notch_path_dip(center_x, pw, ph, ear, br, deform, false);
        (g, o)
    };

    let (acc_r, acc_g, acc_b) = harmonized_accent(app);
    let amb_strength = app.config.ambient_glow_strength.clamp(0.0, 1.5);
    let eff_amb = if is_eyes_isolated {
        0.0
    } else if matches!(app.config.accent_override, AccentColorMode::Custom(_)) {
        amb_strength.max(0.35 * if ex > 0.2 { 1.0 } else { 0.45 })
    } else {
        app.ambient_alpha.value
    };
    let rim_int = app.config.specular_rim_intensity.clamp(0.0, 2.0);

    let dc = gpu.dc.clone();
    unsafe {
        dc.BeginDraw();
        dc.SetTransform(&Matrix3x2::identity());
        dc.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }));

        let left = center_x - pw * 0.5;

        // 0. Floating Dynamic Island 3D Ambient Shadow (soft, wide layered elevation beneath detached squircle)
        if is_island && vis > 0.04 {
            let base_cr = lerp(ph * 0.49, app.bottom_r.value.max(22.0), ex)
                .min(ph * 0.49)
                .max(6.0);
            for (dy_off, inf_x, inf_y, sa) in [
                (2.5_f32, 2.0_f32, 2.5_f32, 0.24_f32),
                (6.5, 6.0, 5.5, 0.17),
                (12.0, 11.5, 9.5, 0.11),
                (18.5, 18.0, 14.0, 0.06),
            ] {
                let sr = rect(
                    left - inf_x,
                    island_y + dy_off - inf_y * 0.35,
                    left + pw + inf_x,
                    island_y + ph + dy_off + inf_y,
                );
                fill_rounded(&dc, sr, (base_cr + inf_x * 0.5).min((sr.bottom - sr.top) * 0.49), rgba(0, 0, 0, sa * vis));
            }
        }

        // 1. Solid Opaque Black OLED surface fill (zero opacity fade on liquid droplet appear/disappear)
        let fill_color = rgba(ts.bg_rgb[0], ts.bg_rgb[1], ts.bg_rgb[2], ts.base_alpha.clamp(0.0, 1.0));
        if let Ok(fill_brush) = dc.CreateSolidColorBrush(&fill_color, None) {
            dc.FillGeometry(&notch_geom, &fill_brush, None);
        }

        // Clipped inside liquid droplet silhouette with solid opacity
        let mut outer_layer = D2D1_LAYER_PARAMETERS1 {
            contentBounds: rect(0.0, 0.0, CANVAS_LOGICAL_W, CANVAS_LOGICAL_H),
            geometricMask: std::mem::ManuallyDrop::new(Some(notch_geom.clone().into())),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: (1.0 - ds * 0.20).clamp(0.75, 1.0),
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        dc.PushLayer(&outer_layer, None);
        std::mem::ManuallyDrop::drop(&mut outer_layer.geometricMask);

        // 2. Dreamy Liquid-Blurred Beat-Reactive Media Background (Album Adaptive, Wallpaper, Presets, or Custom)
        let custom_media_bg = !matches!(app.config.media_bg_mode, MediaBgMode::AlbumArtAdaptive);
        let liquid_w = if !is_eyes_isolated
            && app.config.album_liquid_bg_enabled
            && (app.media.has_session || custom_media_bg)
        {
            let col_w = if app.media.has_session
                && matches!(
                    app.active_pill_key,
                    PillContentKey::MediaTrack(_) | PillContentKey::FloatingLyrics
                ) {
                1.0
            } else {
                0.0
            };
            let exp_w = if app.webcam_overlay_open {
                0.0
            } else {
                let pages = app.enabled_pages();
                pages
                    .iter()
                    .position(|p| *p == CarouselPage::Music)
                    .map(|slot| (1.0 - wrapped_page_delta_n(slot, app.page_pos.value, pages.len().max(1)).abs()).clamp(0.0, 1.0))
                    .unwrap_or(0.0)
            };
            lerp(col_w, exp_w, ex) * vis * (1.0 - ds * 1.4).max(0.0)
        } else {
            0.0
        };
        if liquid_w > 0.015 {
            draw_liquid_album_backdrop(&dc, app, left, island_y, pw, ph, liquid_w);
        }

        // 2b. Subtle Album-Art Extracted Beat-Reactive Ambient Glow over OLED Black
        let beat_env = if app.config.beat_reactive_glow_enabled {
            app.beat_glow_env.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if eff_amb > 0.02 && ds < 0.65 {
            let atten = 1.0 - (liquid_w * 0.45).clamp(0.0, 0.45);
            let glow_a = (if ex > 0.2 { 0.19 } else { 0.22 })
                * eff_amb.clamp(0.0, 1.4)
                * atten
                * (1.0 + beat_env * 0.42);
            paint_radial_glow(
                &dc,
                left + pw * 0.24,
                island_y + ph * 0.45,
                pw * (0.52 + beat_env * 0.07),
                ph * (0.96 + beat_env * 0.12),
                rgba_f(acc_r, acc_g, acc_b, glow_a),
            );
        }

        let show_rec_glow = app.rec_state.active
            && (ex <= 0.18 || app.active_page == CarouselPage::Record);
        let show_live_glow = app.live_state.active
            && (ex <= 0.18
                || (app.active_page == CarouselPage::Ai && app.ai_mode == AiMode::Live));
        if is_eyes_isolated {
            // Standalone EyesPeek stays crisp black with zero alert/media bleed
        } else if show_rec_glow {
            let pulse = 0.14 + 0.06 * (app.spinner_radians * 0.7).sin();
            paint_radial_glow(&dc, center_x, island_y + ph * 0.45, pw * 0.46, ph * 0.9, rgba(244, 63, 94, pulse));
        } else if show_live_glow {
            let amp = app.live_state.voice_amp.clamp(0.0, 1.0);
            let pulse = 0.12 + 0.16 * amp;
            let live_col = if app.live_state.conn_state == LiveConnectionState::Speaking {
                rgba(56, 189, 248, pulse)
            } else {
                rgba(52, 211, 153, pulse)
            };
            paint_radial_glow(&dc, center_x, island_y + ph * 0.45, pw * 0.50, ph * 0.95, live_col);
        } else if app.ai_busy || app.voice_visual.active {
            paint_radial_glow(
                &dc,
                center_x,
                island_y + ph * 0.38,
                pw * 0.46,
                ph * 0.90,
                if app.voice_visual.active {
                    rgba(244, 63, 94, 0.16)
                } else {
                    rgba(148, 163, 248, 0.14)
                },
            );
        } else if app.has_prayer_reminder(now) {
            paint_radial_glow(&dc, center_x, island_y + ph * 0.5, pw * 0.5, ph, rgba(16, 185, 129, 0.22));
        } else if app.has_active_notification(now) {
            paint_radial_glow(&dc, center_x, island_y + ph * 0.5, pw * 0.5, ph, rgba(96, 165, 250, 0.20));
        } else if app.drag_hover {
            paint_radial_glow(&dc, center_x, island_y + ph * 0.5, pw * 0.5, ph, rgba(56, 189, 248, 0.20));
        }

        // Logical interior transform anchored around top-center (x = center_x, y = island_y)
        let island_tx = Matrix3x2::translation(0.0, island_y);
        let content_tx = scale_around_top_center(center_x, sc) * island_tx;
        let base_w = (pw / sc).max(120.0);
        let base_h = (ph / sc).max(20.0);
        let base_left = center_x - base_w * 0.5;
        app.last_pill_bounds = (base_left, 0.0, base_w, base_h);

        // Hidden <-> Collapsed / EyesPeek Liquid Water-Droplet pour & retraction (solid content scaling inside droplet!)
        if ds < 0.45 {
            if ex < 0.24 {
                let inner_scale = lerp(0.32, 1.0, vis.powf(0.65));
                let pour_y = -(1.0 - vis) * 8.0;
                let inner_vis = (vis / 0.14).clamp(0.0, 1.0);
                let fade = (1.0 - (ex / 0.24).clamp(0.0, 1.0)) * inner_vis * (1.0 - ds * 1.8).max(0.0);

                // Universal Upward Motion-Blur Transition (~220ms silky spring)
                let pt = if !is_eyes_isolated && app.pill_trans_active {
                    app.pill_trans_t.value.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                if !is_eyes_isolated && app.pill_trans_active && pt < 0.985 {
                    let src_r = rect(0.0, 0.0, CANVAS_LOGICAL_W, 128.0);
                    if let Some(prev_bmp) = gpu.pill_prev_bmp.as_ref() {
                        let out_base = fade * (1.0 - pt).powf(1.05);
                        let weights = [0.42_f32, 0.25, 0.15, 0.09, 0.05];
                        for (k, w_alpha) in weights.iter().enumerate() {
                            let blur_y = -(pt * 15.0 + (k as f32 / 4.0) * 14.0 * (1.0 - pt * 0.35)) * sc;
                            dc.SetTransform(&Matrix3x2::translation(0.0, island_y + blur_y));
                            ID2D1RenderTarget::DrawBitmap(
                                &dc,
                                prev_bmp,
                                Some(&src_r),
                                (out_base * w_alpha).clamp(0.0, 1.0),
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                Some(&src_r),
                            );
                        }
                    }
                    if let Some(curr_bmp) = gpu.pill_curr_bmp.as_ref() {
                        let trail_y = (1.0 - pt) * 14.0 * sc;
                        for (t_mul, t_a) in [(0.82_f32, 0.14_f32), (0.42, 0.22)] {
                            dc.SetTransform(&Matrix3x2::translation(0.0, island_y + trail_y * t_mul));
                            ID2D1RenderTarget::DrawBitmap(
                                &dc,
                                curr_bmp,
                                Some(&src_r),
                                (fade * (1.0 - pt) * t_a).clamp(0.0, 1.0),
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                Some(&src_r),
                            );
                        }
                    }
                }

                let in_y = (1.0 - pt) * 14.0;
                let pill_tx = scale_around_point(center_x, base_h * 0.35, inner_scale)
                    * Matrix3x2::translation(0.0, pour_y + in_y)
                    * content_tx;
                dc.SetTransform(&pill_tx);
                let in_fade = if pt < 0.99 { fade * pt.powf(0.72) } else { fade };
                draw_compact_content(gpu, &dc, app, center_x, sc, base_left, base_w, base_h, in_fade);
            }

            if ex > 0.16 {
                let sharp = app.content_sharpness_t.value.clamp(0.0, 1.0);
                let sharp_tx = scale_around_point(center_x, base_h * 0.35, lerp(0.975, 1.0, sharp)) * content_tx;
                dc.SetTransform(&sharp_tx);
                let fade = ((ex - 0.16) / 0.65).clamp(0.0, 1.0) * (vis / 0.15).clamp(0.0, 1.0) * (1.0 - ds * 1.8).max(0.0) * (0.76 + 0.24 * sharp);
                draw_expanded_content(gpu, &dc, app, center_x, sc, base_left, base_w, base_h, fade);
            }
        }

        dc.SetTransform(&Matrix3x2::identity());
        dc.PopLayer();

        // 4. Seamless Outer Rim Hairline (OLED Classic Solid Black subtle vertical rim)
        if rim_int > 0.01 {
            if let Some(outline_geom) = notch_outline.as_ref() {
                let rim_top = rgba(
                    ts.rim_rgb[0],
                    ts.rim_rgb[1],
                    ts.rim_rgb[2],
                    (ts.rim_solid_a * rim_int + app.hover_t.value * 0.06) * vis,
                );
                let rim_bot = rgba(
                    ts.rim_rgb[0],
                    ts.rim_rgb[1],
                    ts.rim_rgb[2],
                    ts.rim_solid_a * 0.60 * rim_int * vis,
                );
                if let Some(rim_brush) = create_vertical_gradient(&dc, island_y, island_y + ph, rim_top, rim_bot) {
                    dc.DrawGeometry(outline_geom, &rim_brush, 1.05, None);
                }
            }
        }

        // 4b. Detached Pure-Black Water Micro-Droplet on snap-break pinch-off
        if app.pinch_drop_active && app.pinch_drop_t > 0.02 && vis > 0.05 {
            let t = app.pinch_drop_t.clamp(0.0, 1.0);
            let r_base = app.pinch_drop_r * (0.28 + 0.72 * t.sqrt());
            let ang = app.pinch_drop_vy.atan2(app.pinch_drop_vx);
            let rot_tx = Matrix3x2::translation(-app.pinch_drop_x, -app.pinch_drop_y)
                * Matrix3x2::rotation(ang)
                * Matrix3x2::translation(app.pinch_drop_x, app.pinch_drop_y);
            dc.SetTransform(&rot_tx);
            let el = D2D1_ELLIPSE {
                point: Vector2::new(app.pinch_drop_x, app.pinch_drop_y),
                radiusX: r_base * (1.18 - 0.14 * (1.0 - t)),
                radiusY: r_base * 0.86,
            };
            if let Ok(br) = dc.CreateSolidColorBrush(&rgba(0, 0, 0, t.sqrt() * vis), None) {
                dc.FillEllipse(&el, &br);
            }
            if rim_int > 0.02 {
                if let Ok(rim) = dc.CreateSolidColorBrush(
                    &rgba(255, 255, 255, 0.28 * t * rim_int * vis),
                    None,
                ) {
                    dc.DrawEllipse(&el, &rim, 0.90, None);
                }
            }
            let glint = D2D1_ELLIPSE {
                point: Vector2::new(app.pinch_drop_x - r_base * 0.28, app.pinch_drop_y - r_base * 0.22),
                radiusX: (r_base * 0.24).max(0.8),
                radiusY: (r_base * 0.16).max(0.6),
            };
            if let Ok(gb) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.36 * t * vis), None) {
                dc.FillEllipse(&glint, &gb);
            }
            dc.SetTransform(&Matrix3x2::identity());
        }

        // 4c. Detached Sub-Notch Toast / Translation Capsule with Gooey Liquid Metaball Merge Bridge
        let toast_t = app.toast_pill_t.value.clamp(0.0, 1.0);
        let tr_t = app.translation_pill.pill_t.value.clamp(0.0, 1.0);
        if tr_t > 0.015 && vis > 0.05 {
            let tr_y = island_y + ph + lerp(-18.0, 9.0, tr_t);
            if app.config.gooey_liquid_merge_enabled && tr_t > 0.03 && tr_t < 0.93 {
                draw_vertical_metaball_bridge(
                    gpu,
                    &dc,
                    center_x,
                    island_y + ph - 1.5,
                    tr_y + 3.0,
                    408.0,
                    tr_t,
                    rgba(2, 2, 4, 0.97 * vis),
                    rgba(255, 255, 255, 0.12 * rim_int * vis),
                );
            }
            draw_detached_translation_pill(
                &dc,
                gpu,
                app,
                center_x,
                sc,
                center_x,
                tr_y,
                tr_t * vis,
            );
        } else if toast_t > 0.015 && vis > 0.05 && !app.last_toast_text.is_empty() {
            let toast_y = island_y + ph + lerp(-18.0, 9.0, toast_t);
            if app.config.gooey_liquid_merge_enabled && toast_t > 0.03 && toast_t < 0.93 {
                let tw = (app.last_toast_text.chars().count() as f32 * 6.4 + 28.0).clamp(112.0, 390.0);
                draw_vertical_metaball_bridge(
                    gpu,
                    &dc,
                    center_x,
                    island_y + ph - 1.5,
                    toast_y + 2.5,
                    tw,
                    toast_t,
                    rgba(2, 2, 4, 0.97 * vis),
                    rgba(255, 255, 255, 0.14 * rim_int * vis),
                );
            }
            draw_detached_toast_pill(
                &dc,
                gpu,
                center_x,
                toast_y,
                &app.last_toast_text,
                toast_t * vis,
            );
        }

        // 5. Dual Live Activities Split Bubble
        if let Some((bx, by, bw, bh, brad)) = split_bubble_dip {
            if let Some(sec_act) = activities.get(1).copied() {
                draw_split_activity_bubble(
                    gpu,
                    &dc,
                    app,
                    center_x,
                    sc,
                    left + pw,
                    bx,
                    by,
                    bw,
                    bh,
                    brad,
                    split_t,
                    vis,
                    sec_act,
                );
            }
        }

        // 6. Floating Side Dynamic Islands (Focus LEFT · Recording RIGHT, level with Notch)
        if !app.fullscreen_hidden
            && !is_eyes_isolated
            && vis > 0.02
            && (app.side_rec.vis_t.value > 0.015 || app.side_focus.vis_t.value > 0.015)
        {
            let main_left_dip = left - ear * 0.35;
            let main_right_dip = if let Some((bx, _, bw, _, _)) = split_bubble_dip {
                (left + pw + ear * 0.35).max(bx + bw)
            } else {
                left + pw + ear * 0.35
            };
            draw_side_dynamic_islands(
                gpu,
                &dc,
                app,
                center_x,
                sc,
                main_left_dip,
                main_right_dip,
                island_y,
                ph.min(38.0 * sc),
                vis,
                rim_int,
            );
        }

        if let Err(e) = dc.EndDraw(None, None) {
            if !LOGGED_END_DRAW_ERR.swap(true, std::sync::atomic::Ordering::SeqCst) {
                logger::error(&format!("Direct2D dc.EndDraw failed: {e}"));
            }
        }
    }

    gpu.present();
}

#[derive(Clone, Copy)]
struct ThemeVisualSpec {
    bg_rgb: [u8; 3],
    base_alpha: f32,
    rim_rgb: [u8; 3],
    rim_solid_a: f32,
    preset_accent: Option<[u8; 3]>,
}

fn resolve_theme_spec(_app: &AppState) -> ThemeVisualSpec {
    ThemeVisualSpec {
        bg_rgb: [0, 0, 0],
        base_alpha: 1.0,
        rim_rgb: [255, 255, 255],
        rim_solid_a: 0.16,
        preset_accent: None,
    }
}

/// Derives a refined monochrome/pearl-tinted accent harmonized with custom swatch, Media BG mode, theme preset, or album art.
fn harmonized_accent(app: &AppState) -> (f32, f32, f32) {
    if let AccentColorMode::Custom([cr, cg, cb]) = app.config.accent_override {
        return (
            (cr as f32 / 255.0).clamp(0.0, 1.0),
            (cg as f32 / 255.0).clamp(0.0, 1.0),
            (cb as f32 / 255.0).clamp(0.0, 1.0),
        );
    }

    match app.config.media_bg_mode {
        MediaBgMode::Preset(MediaBgPreset::PureOledBlack) => {}
        MediaBgMode::Preset(p) => {
            let c = p.swatch_rgb();
            return (
                lerp(0.90, (c[0] as f32 / 255.0).clamp(0.0, 1.0), 0.72),
                lerp(0.90, (c[1] as f32 / 255.0).clamp(0.0, 1.0), 0.72),
                lerp(0.90, (c[2] as f32 / 255.0).clamp(0.0, 1.0), 0.72),
            );
        }
        MediaBgMode::CustomColor => {
            let [cr, cg, cb] = app.config.media_bg_custom_rgb;
            return (
                lerp(0.90, (cr as f32 / 255.0).clamp(0.0, 1.0), 0.72),
                lerp(0.90, (cg as f32 / 255.0).clamp(0.0, 1.0), 0.72),
                lerp(0.90, (cb as f32 / 255.0).clamp(0.0, 1.0), 0.72),
            );
        }
        MediaBgMode::DesktopWallpaperAdaptive => {
            if let Some(wp) = app.wallpaper_palette {
                return (
                    lerp(0.90, (wp[0].0 as f32 / 255.0).clamp(0.0, 1.0), 0.68),
                    lerp(0.90, (wp[0].1 as f32 / 255.0).clamp(0.0, 1.0), 0.68),
                    lerp(0.90, (wp[0].2 as f32 / 255.0).clamp(0.0, 1.0), 0.68),
                );
            }
        }
        MediaBgMode::AlbumArtAdaptive => {}
    }

    let raw_r = (app.ambient_r.value / 255.0).clamp(0.0, 1.0);
    let raw_g = (app.ambient_g.value / 255.0).clamp(0.0, 1.0);
    let raw_b = (app.ambient_b.value / 255.0).clamp(0.0, 1.0);
    let amt = app.ambient_alpha.value.clamp(0.0, 1.0);

    let ts = resolve_theme_spec(app);
    let (base_r, base_g, base_b) = if let Some([pr, pg, pb]) = ts.preset_accent {
        (pr as f32 / 255.0, pg as f32 / 255.0, pb as f32 / 255.0)
    } else {
        (0.86_f32, 0.89_f32, 0.96_f32)
    };

    let tinted_r = lerp(0.92, raw_r, 0.65);
    let tinted_g = lerp(0.92, raw_g, 0.65);
    let tinted_b = lerp(0.92, raw_b, 0.65);

    (
        lerp(base_r, tinted_r, amt),
        lerp(base_g, tinted_g, amt),
        lerp(base_b, tinted_b, amt),
    )
}

#[inline]
fn scale_around_top_center(cx: f32, sc: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: sc,
        M12: 0.0,
        M21: 0.0,
        M22: sc,
        M31: cx * (1.0 - sc),
        M32: 0.0,
    }
}

#[inline]
fn notch_base_tx(app: &AppState, cx: f32, sc: f32) -> Matrix3x2 {
    scale_around_top_center(cx, sc) * Matrix3x2::translation(0.0, app.notch_top_y_dip)
}

#[inline]
fn scale_around_point(cx: f32, cy: f32, sc: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: sc,
        M12: 0.0,
        M21: 0.0,
        M22: sc,
        M31: cx * (1.0 - sc),
        M32: cy * (1.0 - sc),
    }
}

#[inline]
pub fn button_magnetic_offset(
    app: &AppState,
    cx: f32,
    sc: f32,
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
    hov: f32,
) -> (f32, f32) {
    if !app.config.magnetic_hover_buttons_enabled
        || app.config.motion_preset == MotionPreset::ReducedMotion
        || hov <= 0.02
        || app.cursor_pos.0 < 0.0
    {
        return (0.0, 0.0);
    }
    let lx = cx + (app.cursor_pos.0 - cx) / sc.max(0.5);
    let ly = (app.cursor_pos.1 - app.notch_top_y_dip) / sc.max(0.5);
    let mx = ((lx - (bx + bw * 0.5)) / (bw * 0.5).max(8.0)).clamp(-1.0, 1.0) * 2.6 * hov;
    let my = ((ly - (by + bh * 0.5)) / (bh * 0.5).max(8.0)).clamp(-1.0, 1.0) * 2.4 * hov;
    (mx, my)
}

fn button_tactile_scale(hover: f32, press: f32) -> f32 {
    1.0 + hover * 0.015 - press * 0.032
}

#[inline]
fn scale_bounds_dip(
    top_y_dip: f32,
    cx: f32,
    sc: f32,
    l: f32,
    t: f32,
    r: f32,
    b: f32,
) -> (f32, f32, f32, f32) {
    (
        cx + (l - cx) * sc,
        t * sc + top_y_dip,
        cx + (r - cx) * sc,
        b * sc + top_y_dip,
    )
}

#[inline]
fn push_hit(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
    });
}

#[inline]
fn push_hit_dblclick(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    dblclick_action: UiAction,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: Some(dblclick_action),
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
    });
}

#[inline]
fn push_hit_special(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    shelf_drag_index: Option<usize>,
    volume_drag: bool,
    seek_drag: bool,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index,
        phone_photo_drag_id: None,
        volume_drag,
        seek_drag,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
    });
}

#[inline]
fn push_hit_special_dblclick(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    dblclick_action: UiAction,
    shelf_drag_index: Option<usize>,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: Some(dblclick_action),
        control_id,
        shelf_drag_index,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
    });
}

#[inline]
fn push_hit_phone_photo_drag(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    dblclick_action: UiAction,
    photo_id: u64,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: Some(dblclick_action),
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: Some(photo_id),
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
    });
}

#[inline]
fn push_hit_preview_drag(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    is_seek: bool,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: is_seek,
        preview_vol_drag: !is_seek,
        focus_vol_drag: false,
    });
}

#[inline]
fn push_hit_focus_vol(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x: cx + (x - cx) * sc,
        y: y * sc + app.notch_top_y_dip,
        w: w * sc,
        h: h * sc,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: true,
    });
}

unsafe fn paint_radial_glow_multi(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    r: f32,
    g: f32,
    b: f32,
    peak_alpha: f32,
) {
    let a = peak_alpha.clamp(0.0, 1.0);
    if a <= 0.004 {
        return;
    }
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: rgba_f(r, g, b, a) },
        D2D1_GRADIENT_STOP { position: 0.42, color: rgba_f(r, g, b, a * 0.48) },
        D2D1_GRADIENT_STOP { position: 0.78, color: rgba_f(r, g, b, a * 0.12) },
        D2D1_GRADIENT_STOP { position: 1.0, color: rgba_f(r, g, b, 0.0) },
    ];
    let Ok(col) = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    ) else {
        return;
    };
    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
        center: Vector2::new(cx, cy),
        gradientOriginOffset: Vector2::new(0.0, 0.0),
        radiusX: rx.max(12.0),
        radiusY: ry.max(12.0),
    };
    if let Ok(brush) = dc.CreateRadialGradientBrush(&props, None, &col) {
        dc.FillRectangle(&rect(cx - rx, cy - ry, cx + rx, cy + ry), &brush);
    }
}

pub fn resolve_media_bg_palette(
    mode: MediaBgMode,
    custom_rgb: [u8; 3],
    album_palette: [[f32; 3]; 4],
    wallpaper_palette: Option<[(u8, u8, u8); 4]>,
) -> Option<[[f32; 3]; 4]> {
    match mode {
        MediaBgMode::AlbumArtAdaptive => Some(album_palette),
        MediaBgMode::DesktopWallpaperAdaptive => Some(match wallpaper_palette {
            Some(wp) => [
                [wp[0].0 as f32, wp[0].1 as f32, wp[0].2 as f32],
                [wp[1].0 as f32, wp[1].1 as f32, wp[1].2 as f32],
                [wp[2].0 as f32, wp[2].1 as f32, wp[2].2 as f32],
                [wp[3].0 as f32, wp[3].1 as f32, wp[3].2 as f32],
            ],
            None => album_palette,
        }),
        MediaBgMode::Preset(MediaBgPreset::PureOledBlack) => None,
        MediaBgMode::Preset(p) => Some(p.palette_rgb()),
        MediaBgMode::CustomColor => {
            let r = custom_rgb[0] as f32;
            let g = custom_rgb[1] as f32;
            let b = custom_rgb[2] as f32;
            Some([
                [r, g, b],
                [(r * 1.18 + 18.0).min(255.0), (g * 0.92 + 10.0).min(255.0), (b * 1.14 + 20.0).min(255.0)],
                [(r * 0.72 + 12.0).min(255.0), (g * 1.12 + 16.0).min(255.0), (b * 1.08 + 14.0).min(255.0)],
                [(r * 0.62).max(8.0), (g * 0.62).max(8.0), (b * 0.70).max(12.0)],
            ])
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_media_bg_backdrop_custom(
    dc: &ID2D1DeviceContext,
    left: f32,
    top_y: f32,
    pw: f32,
    ph: f32,
    palette: [[f32; 3]; 4],
    weight: f32,
    intensity: f32,
    ph_t: f64,
    beat: f32,
    bass: f32,
) {
    let int = intensity.clamp(0.0, 1.5);
    let w = (weight * int).clamp(0.0, 1.6);
    if w <= 0.01 {
        return;
    }
    let breath = 1.0 + bass * 0.22 * int.min(1.25) + beat * 0.12;
    let dyn_alpha = 0.28 * w * (0.76 + beat * 0.34 + bass * 0.30);

    // Monotonic f64 phase driven by incommensurate irrational-ratio frequencies -> zero loop cut
    let blobs = [
        (0usize, 0.24_f32 + 0.14 * (ph_t * 0.4317).sin() as f32, 0.34 + 0.18 * (ph_t * 0.2669).cos() as f32, 0.56, 0.92, 1.05),
        (1usize, 0.76 + 0.13 * (ph_t * 0.3519 + 1.4).cos() as f32, 0.38 + 0.16 * (ph_t * 0.4911).sin() as f32, 0.54, 0.90, 0.95),
        (2usize, 0.36 + 0.18 * (ph_t * 0.2891 + 2.6).sin() as f32, 0.74 + 0.14 * (ph_t * 0.4123).cos() as f32, 0.50, 0.84, 0.88),
        (3usize, 0.68 + 0.16 * (ph_t * 0.3279 + 4.1).cos() as f32, 0.70 + 0.15 * (ph_t * 0.2731 + 0.9).sin() as f32, 0.48, 0.82, 0.85),
    ];

    for (idx, nx, ny, rx_f, ry_f, amul) in blobs {
        let [cr, cg, cb] = palette[idx % 4];
        paint_radial_glow_multi(
            dc,
            left + pw * nx,
            top_y + ph * ny,
            pw * rx_f * breath,
            ph * ry_f * breath,
            (cr / 255.0).clamp(0.0, 1.0),
            (cg / 255.0).clamp(0.0, 1.0),
            (cb / 255.0).clamp(0.0, 1.0),
            (dyn_alpha * amul).clamp(0.0, 0.52),
        );
    }

    if bass > 0.03 || beat > 0.05 {
        let [c0r, c0g, c0b] = palette[0];
        let [c1r, c1g, c1b] = palette[1];
        paint_radial_glow_multi(
            dc,
            left + pw * 0.5,
            top_y + ph * 0.5,
            pw * (0.44 + bass * 0.16),
            ph * (0.72 + bass * 0.18),
            (((c0r + c1r) * 0.5) / 255.0).clamp(0.0, 1.0),
            (((c0g + c1g) * 0.5) / 255.0).clamp(0.0, 1.0),
            (((c0b + c1b) * 0.5) / 255.0).clamp(0.0, 1.0),
            (0.16 * w * (bass * 0.85 + beat * 0.35)).clamp(0.0, 0.30),
        );
    }
}

unsafe fn draw_liquid_album_backdrop(
    dc: &ID2D1DeviceContext,
    app: &AppState,
    left: f32,
    top_y: f32,
    pw: f32,
    ph: f32,
    weight: f32,
) {
    let Some(palette) = resolve_media_bg_palette(
        app.config.media_bg_mode,
        app.config.media_bg_custom_rgb,
        app.liquid_palette_rgb,
        app.wallpaper_palette,
    ) else {
        return;
    };
    let beat = if app.config.beat_reactive_glow_enabled {
        (app.beat_energy.max(app.beat_glow_env * 0.92)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bass = if app.config.beat_reactive_glow_enabled {
        (app.bass_pulse.max(app.beat_glow_env * 0.78)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    draw_media_bg_backdrop_custom(
        dc,
        left,
        top_y,
        pw,
        ph,
        palette,
        weight,
        app.config.album_liquid_bg_intensity,
        app.liquid_mesh_phase,
        beat,
        bass,
    );
}

unsafe fn paint_radial_glow(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    center_color: D2D1_COLOR_F,
) {
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: center_color,
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: D2D1_COLOR_F {
                r: center_color.r,
                g: center_color.g,
                b: center_color.b,
                a: 0.0,
            },
        },
    ];
    let Ok(col) = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    ) else {
        return;
    };
    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
        center: Vector2::new(cx, cy),
        gradientOriginOffset: Vector2::new(0.0, 0.0),
        radiusX: rx.max(10.0),
        radiusY: ry.max(10.0),
    };
    if let Ok(brush) = dc.CreateRadialGradientBrush(&props, None, &col) {
        dc.FillRectangle(&rect(cx - rx, cy - ry, cx + rx, cy + ry), &brush);
    }
}

unsafe fn create_vertical_fade_mask(
    dc: &ID2D1DeviceContext,
    y0: f32,
    y1: f32,
    edge_frac: f32,
) -> Option<ID2D1LinearGradientBrush> {
    let f = edge_frac.clamp(0.05, 0.32);
    let opaque = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    let clear = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 };
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: clear },
        D2D1_GRADIENT_STOP { position: f, color: opaque },
        D2D1_GRADIENT_STOP { position: 1.0 - f, color: opaque },
        D2D1_GRADIENT_STOP { position: 1.0, color: clear },
    ];
    let col = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )
    .ok()?;
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2::new(0.0, y0),
        endPoint: Vector2::new(0.0, y1),
    };
    dc.CreateLinearGradientBrush(&props, None, &col).ok()
}

// =================================================================================================
// Compact Collapsed Pill & Smart HUD Popups
// =================================================================================================

unsafe fn draw_compact_content(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    left: f32,
    pw: f32,
    ph: f32,
    fade: f32,
) {
    let now = get_tick_ms();
    let expand_target = if app.has_prayer_reminder(now) {
        CarouselPage::Prayer
    } else if app.rec_banner_until_ms.is_some_and(|u| now < u) {
        CarouselPage::Record
    } else if app.ai_busy || app.voice_visual.active {
        CarouselPage::Ai
    } else {
        app.default_open_page()
    };
    push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::ExpandTo(expand_target));

    let is_eyes_isolated = app.lifecycle == NotchLifecycle::EyesPeek
        || (app.lifecycle == NotchLifecycle::Hidden && app.eyes_peek_isolated);

    // Standalone Eyes-Only Peek Pill: ONLY expressive cute mascot eyes across enter/dwell/exit
    if is_eyes_isolated {
        let eye_scale = 1.24 * app.config.mascot_eye_size.clamp(0.6, 1.6);
        draw_mascot_eyes(gpu, dc, app, cx, ph * 0.5 + 0.5, fade, eye_scale);
        return;
    }

    let (acc_r, acc_g, acc_b) = harmonized_accent(app);

    if app.drag_hover {
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            "Drop onto Shelf or onto Ask AI",
            rect(left + 14.0, 0.0, left + pw - 14.0, ph),
            rgba(186, 230, 253, fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        return;
    }

    if let Some(snap) = &app.prayer.snapshot {
        if let Some(kind) = snap.active_reminder.filter(|_| now < snap.reminder_expires_tick) {
            fill_rounded(
                dc,
                rect(left + 14.0, ph * 0.5 - 4.0, left + 22.0, ph * 0.5 + 4.0),
                4.0,
                rgba(52, 211, 153, fade),
            );
            let msg = format!("{} Time  ·  {}", kind.label(), app.config.prayer.city);
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &msg,
                rect(left + 28.0, 0.0, left + pw - 42.0, ph),
                rgba(167, 243, 208, fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let bx = left + pw - 34.0;
            let by = ph * 0.5 - 10.0;
            fill_rounded(dc, rect(bx, by, bx + 22.0, by + 20.0), 10.0, rgba(255, 255, 255, 0.14 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "OK",
                rect(bx, by, bx + 22.0, by + 20.0),
                rgba(255, 255, 255, fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            push_hit(app, cx, sc, bx, by, 22.0, 20.0, UiAction::PrayerDismissAlert);
            return;
        }
    }

    // Live Windows Toast Notification Pill (Replyable + OS Dismiss + Mute App)
    if app.has_active_notification(now) {
        if let Some(notif) = app.active_notification.clone() {
            let row_h = if app.notif_reply_open { 40.0 } else { ph };
            let badge_r = rect(left + 12.0, row_h * 0.5 - 10.0, left + 32.0, row_h * 0.5 + 10.0);
            fill_rounded(dc, badge_r, 6.0, rgba(59, 130, 246, 0.85 * fade));
            let initial: String = notif.app_name.chars().take(1).collect();
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &initial,
                badge_r,
                rgba(255, 255, 255, fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            let line = if notif.body.is_empty() {
                format!("{} · {}", notif.app_name, notif.title)
            } else {
                format!("{}: {}", notif.title, notif.body)
            };
            let btn_zone_w = if app.notif_reply_open { 48.0 } else { 96.0 };
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &line,
                rect(left + 38.0, 0.0, left + pw - btn_zone_w, row_h),
                rgba(255, 255, 255, 0.95 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            // Top-row quick action buttons: [Reply] [Mute] [× OS Dismiss]
            let by = row_h * 0.5 - 9.0;
            if !app.notif_reply_open {
                let rx = left + pw - 92.0;
                let (rh, _) = app.control_anim(action_control_id(&UiAction::NotificationStartReply));
                fill_rounded(dc, rect(rx, by, rx + 36.0, by + 18.0), 9.0, rgba_f(acc_r, acc_g, acc_b, lerp(0.24, 0.38, rh) * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Reply", rect(rx, by, rx + 36.0, by + 18.0), rgba(255, 255, 255, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                push_hit(app, cx, sc, rx, by, 36.0, 18.0, UiAction::NotificationStartReply);

                let mx = left + pw - 52.0;
                let m_act = UiAction::NotificationMuteApp(notif.app_name.clone());
                let (mh, _) = app.control_anim(action_control_id(&m_act));
                fill_rounded(dc, rect(mx, by, mx + 24.0, by + 18.0), 9.0, rgba(255, 255, 255, lerp(0.11, 0.22, mh) * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "🔕", rect(mx, by, mx + 24.0, by + 18.0), rgba(255, 255, 255, 0.85 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                push_hit(app, cx, sc, mx, by, 24.0, 18.0, m_act);
            }

            let bx = left + pw - 25.0;
            let dis_act = if notif.id != 0 {
                UiAction::NotificationDismissOs(notif.id)
            } else {
                UiAction::NotificationDismiss
            };
            fill_rounded(dc, rect(bx, by, bx + 18.0, by + 18.0), 9.0, rgba(255, 255, 255, 0.14 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "×",
                rect(bx, by, bx + 18.0, by + 18.0),
                rgba(255, 255, 255, 0.92 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            push_hit(app, cx, sc, bx, by, 18.0, 18.0, dis_act);

            // Row 2: Inline Quick Reply Input Field + Send Button
            if app.notif_reply_open && ph > 56.0 {
                let ir = rect(left + 12.0, 42.0, left + pw - 68.0, ph - 10.0);
                fill_rounded(dc, ir, 10.0, rgba(24, 24, 27, 0.96 * fade));
                let txt = if app.notif_reply_text.is_empty() {
                    "Type quick reply... (Enter)"
                } else {
                    app.notif_reply_text.as_str()
                };
                let tcol = if app.notif_reply_text.is_empty() {
                    rgba(255, 255, 255, 0.44 * fade)
                } else {
                    rgba(255, 255, 255, 0.96 * fade)
                };
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    txt,
                    rect(ir.left + 8.0, ir.top, ir.right - 6.0, ir.bottom),
                    tcol,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                let sr = rect(left + pw - 62.0, 42.0, left + pw - 10.0, ph - 10.0);
                let (sh, _) = app.control_anim(action_control_id(&UiAction::NotificationSendReply));
                fill_rounded(dc, sr, 10.0, rgba_f(acc_r, acc_g, acc_b, lerp(0.75, 0.95, sh) * fade));
                draw_text_aligned(dc, &gpu.styles.bold, "Send", sr, rgba(255, 255, 255, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                push_hit(app, cx, sc, sr.left, sr.top, sr.right - sr.left, sr.bottom - sr.top, UiAction::NotificationSendReply);
            }
            return;
        }
    }

    if let Some(hud) = app.hud_kind.filter(|_| now < app.hud_until_tick) {
        draw_compact_hud(gpu, dc, app, cx, sc, left, pw, ph, fade, hud);
        return;
    }

    // Floating Collapsed Lyrics Pill (animated vertical lyric cross-glide + dynamic pill width)
    if app.is_floating_lyrics_pill(now) {
        let art_size = (ph - 12.0).clamp(18.0, 24.0);
        let art_x = left + 12.0;
        let art_y = (ph - art_size) * 0.5;
        if let Some(bmp) = &gpu.media_art_bmp {
            draw_rounded_bitmap(dc, bmp, rect(art_x, art_y, art_x + art_size, art_y + art_size), 5.0, fade);
        } else {
            draw_vector_note(dc, rect(art_x, art_y, art_x + art_size, art_y + art_size), rgba_f(acc_r, acc_g, acc_b, fade));
        }

        let eq_x = left + pw - 32.0;
        if app.config.visualizer_enabled {
            draw_mini_spectrum(dc, &app.spectrum, eq_x, ph * 0.5 + 5.5, true, rgba_f(acc_r, acc_g, acc_b, fade), fade);
        }

        let fallback = format!("{} — {}", app.media.title, app.media.artist);
        let cur_line = if app.float_lyric_cur.is_empty() {
            app.current_lyric_line().unwrap_or(&fallback)
        } else {
            app.float_lyric_cur.as_str()
        };

        let tx_rect = rect(art_x + art_size + 8.0, 0.0, eq_x - 8.0, ph);
        dc.PushAxisAlignedClip(&rect(tx_rect.left, 2.0, tx_rect.right, ph - 2.0), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        let lt = app.float_lyric_t.value.clamp(0.0, 1.0);
        let line_prog = if app.current_lyrics.state == LyricsState::Synced {
            if let Some(ci) = app.lyric_active_idx {
                let lines = &app.current_lyrics.lines;
                let t0 = lines.get(ci).map(|l| l.time_ms).unwrap_or(0);
                let t1 = lines
                    .get(ci + 1)
                    .map(|l| l.time_ms)
                    .unwrap_or_else(|| t0 + 3_200);
                let span = (t1 - t0).max(800) as f32;
                ((app.media.live_position_ms() - t0) as f32 / span).clamp(0.0, 1.0)
            } else {
                lt
            }
        } else {
            ((now % 3_200) as f32 / 3_200.0).clamp(0.0, 1.0)
        };
        draw_floating_lyrics_styled(
            &gpu.dwrite,
            dc,
            &gpu.styles.bold,
            &gpu.styles.pixel,
            tx_rect,
            cur_line,
            &app.float_lyric_prev,
            app.config.floating_lyrics_style,
            lt,
            line_prog,
            app.float_lyric_anim_s,
            fade,
            (acc_r, acc_g, acc_b),
        );
        dc.PopAxisAlignedClip();
        return;
    }

    // Standard Compact Pill
    let art_size = (ph - 12.0).clamp(16.0, 22.0);
    let art_x = left + 14.0;
    let art_y = (ph - art_size) * 0.5;

    if app.voice_visual.active {
        fill_rounded(
            dc,
            rect(art_x, ph * 0.5 - 4.0, art_x + 8.0, ph * 0.5 + 4.0),
            4.0,
            rgba(244, 63, 94, fade),
        );
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            &format!("Listening {:.1}s", app.voice_visual.duration_secs),
            rect(art_x + 14.0, 0.0, left + pw - 16.0, ph),
            rgba(254, 205, 211, fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        return;
    }

    let show_cam = app.config.privacy_indicators_enabled && app.privacy.camera_active;
    let show_mic = app.config.privacy_indicators_enabled && app.privacy.mic_active;
    let mut priv_reserve = 0.0_f32;
    if show_mic {
        let px = left + pw - 14.0 - priv_reserve;
        draw_mic_privacy_dot(dc, app, cx, sc, px, ph * 0.5, 3.0, app.privacy.mic_muted, fade);
        priv_reserve += 11.0;
    }
    if show_cam {
        let px = left + pw - 14.0 - priv_reserve;
        paint_radial_glow(dc, px, ph * 0.5, 6.5, 6.5, rgba(48, 209, 88, 0.30 * fade));
        fill_rounded(dc, rect(px - 3.0, ph * 0.5 - 3.0, px + 3.0, ph * 0.5 + 3.0), 3.0, rgba(48, 209, 88, fade));
        priv_reserve += 11.0;
    }

    // Recorder 3-second Countdown inside compact pill (only when media is not actively playing)
    if let Some(until) = app.rec_countdown_until_ms.filter(|_| !(app.media.has_session && app.media.is_playing)) {
        let rem_ms = until.saturating_sub(now);
        let digit = ((rem_ms + 999) / 1000).clamp(1, 3);
        let sub_frac = ((rem_ms % 1000) as f32 / 1000.0).clamp(0.0, 1.0);
        let pulse = 0.75 + 0.35 * sub_frac;
        paint_radial_glow(dc, art_x + 6.0, ph * 0.5, 10.0, 10.0, rgba(244, 63, 94, 0.45 * fade));
        fill_rounded(dc, rect(art_x + 2.0, ph * 0.5 - 4.0, art_x + 10.0, ph * 0.5 + 4.0), 4.0, rgba(244, 63, 94, fade));
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            &format!("Starting {} in", app.config.recorder.format.short_label()),
            rect(art_x + 16.0, 0.0, left + pw - 96.0, ph),
            rgba(255, 255, 255, 0.90 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        let num_r = rect(left + pw - 96.0, 0.0, left + pw - 62.0, ph);
        draw_per_digit_odometer(
            gpu,
            dc,
            app,
            105,
            &gpu.styles.title,
            &format!("{digit}"),
            num_r,
            rgba(251, 113, 133, (0.80 + 0.20 * pulse).min(1.0) * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
        );
        let cancel_r = rect(left + pw - 58.0, ph * 0.5 - 10.0, left + pw - 10.0, ph * 0.5 + 10.0);
        fill_rounded(dc, cancel_r, 10.0, rgba(255, 255, 255, 0.14 * fade));
        draw_text_aligned(dc, &gpu.styles.caption, "Cancel", cancel_r, rgba(255, 255, 255, 0.92 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        push_hit(app, cx, sc, cancel_r.left, cancel_r.top, 48.0, 20.0, UiAction::RecorderCancelCountdown);
        return;
    }

    // Active Screen Recorder primary pill when not playing music
    if app.rec_state.active && !(app.media.has_session && app.media.is_playing) {
        let is_paused = app.rec_state.paused;
        let pulse = if is_paused { 0.85 } else { 0.55 + 0.45 * (app.spinner_radians * 1.1).sin() };
        let dot_col = if is_paused { rgba(251, 191, 36, fade) } else { rgba(244, 63, 94, fade) };
        paint_radial_glow(dc, art_x + 5.0, ph * 0.5, 10.0, 10.0, rgba_f(dot_col.r, dot_col.g, dot_col.b, 0.38 * pulse * fade));
        fill_rounded(dc, rect(art_x + 1.0, ph * 0.5 - 4.0, art_x + 9.0, ph * 0.5 + 4.0), 4.0, dot_col);
        let secs = app.rec_state.elapsed_secs as u64;
        let prefix = if is_paused { "PAUSED" } else { app.rec_state.format_label.as_str() };
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            prefix,
            rect(art_x + 15.0, 0.0, art_x + 68.0, ph),
            rgba(254, 205, 211, fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        draw_per_digit_odometer(
            gpu,
            dc,
            app,
            106,
            &gpu.styles.small,
            &format!("{:02}:{:02}", secs / 60, secs % 60),
            rect(art_x + 66.0, 0.0, left + pw - 90.0 - priv_reserve, ph),
            rgba(254, 205, 211, fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        // Pause / Resume pill button
        let pause_r = rect(left + pw - 86.0 - priv_reserve, ph * 0.5 - 10.0, left + pw - 56.0 - priv_reserve, ph * 0.5 + 10.0);
        fill_rounded(dc, pause_r, 10.0, rgba(255, 255, 255, 0.16 * fade));
        if is_paused {
            draw_vector_play(dc, (pause_r.left + pause_r.right) * 0.5, ph * 0.5, rgba(255, 255, 255, fade));
        } else {
            draw_vector_pause(dc, (pause_r.left + pause_r.right) * 0.5, ph * 0.5, rgba(255, 255, 255, fade));
        }
        push_hit(app, cx, sc, pause_r.left, pause_r.top, 30.0, 20.0, UiAction::RecorderTogglePause);

        let stop_r = rect(left + pw - 52.0 - priv_reserve, ph * 0.5 - 10.0, left + pw - 12.0 - priv_reserve, ph * 0.5 + 10.0);
        fill_rounded(dc, stop_r, 10.0, rgba(244, 63, 94, 0.88 * fade));
        draw_text_aligned(dc, &gpu.styles.caption, "Stop", stop_r, rgba(255, 255, 255, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        push_hit(app, cx, sc, stop_r.left, stop_r.top, 40.0, 20.0, UiAction::RecorderStop);
        return;
    }

    if app.live_state.active {
        let speaking = app.live_state.conn_state == LiveConnectionState::Speaking;
        let dot_col = match app.live_state.conn_state {
            LiveConnectionState::Speaking => rgba(56, 189, 248, fade),
            LiveConnectionState::Listening => rgba(52, 211, 153, fade),
            _ => rgba(251, 191, 36, fade),
        };
        let amp = app.live_state.voice_amp.clamp(0.0, 1.0);
        paint_radial_glow(
            dc,
            art_x + 5.0,
            ph * 0.5,
            9.0 + amp * 5.0,
            9.0 + amp * 5.0,
            rgba_f(dot_col.r, dot_col.g, dot_col.b, 0.42 * fade),
        );
        fill_rounded(
            dc,
            rect(art_x + 1.0, ph * 0.5 - 4.0, art_x + 9.0, ph * 0.5 + 4.0),
            4.0,
            dot_col,
        );
        let status_txt = if speaking {
            "Live · Speaking"
        } else if app.live_state.mic_muted {
            "Live · Muted"
        } else {
            app.live_state.conn_state.label()
        };
        let end_r = rect(
            left + pw - 52.0 - priv_reserve,
            ph * 0.5 - 10.0,
            left + pw - 10.0 - priv_reserve,
            ph * 0.5 + 10.0,
        );
        let mute_r = rect(end_r.left - 44.0, ph * 0.5 - 10.0, end_r.left - 4.0, ph * 0.5 + 10.0);
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            status_txt,
            rect(art_x + 15.0, 0.0, mute_r.left - 6.0, ph),
            rgba(240, 253, 250, 0.95 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        fill_rounded(
            dc,
            mute_r,
            10.0,
            if app.live_state.mic_muted {
                rgba(251, 191, 36, 0.28 * fade)
            } else {
                rgba(255, 255, 255, 0.14 * fade)
            },
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            if app.live_state.mic_muted { "Unmute" } else { "Mute" },
            mute_r,
            rgba(255, 255, 255, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        push_hit(app, cx, sc, mute_r.left, mute_r.top, 40.0, 20.0, UiAction::AiLiveToggleMicMute);

        fill_rounded(dc, end_r, 10.0, rgba(244, 63, 94, 0.80 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "End",
            end_r,
            rgba(255, 255, 255, fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        push_hit(app, cx, sc, end_r.left, end_r.top, 42.0, 20.0, UiAction::AiLiveStop);
        return;
    }

    if app.media.has_session {
        if let Some(bmp) = &gpu.media_art_bmp {
            draw_rounded_bitmap(dc, bmp, rect(art_x, art_y, art_x + art_size, art_y + art_size), 5.0, fade);
        } else {
            draw_vector_note(dc, rect(art_x, art_y, art_x + art_size, art_y + art_size), rgba_f(acc_r, acc_g, acc_b, fade));
        }
        let eq_x = left + pw - 34.0 - priv_reserve;
        if app.config.visualizer_enabled {
            draw_mini_spectrum(
                dc,
                &app.spectrum,
                eq_x,
                ph * 0.5 + 5.5,
                app.media.is_playing,
                rgba_f(acc_r, acc_g, acc_b, fade),
                fade,
            );
        }

        let title = if app.media.title.is_empty() { "Media" } else { &app.media.title };
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            title,
            rect(art_x + art_size + 8.0, 0.0, eq_x - 8.0, ph),
            rgba(244, 244, 245, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
    } else if app.config.process_monitor_enabled
        && (app.process_monitor.active.is_some()
            || app
                .process_monitor
                .finished_banner
                .is_some_and(|(_, _, exp)| now < exp))
    {
        if let Some((kind, started)) = app.process_monitor.active {
            let el = now.saturating_sub(started) / 1000;
            draw_mini_spinner(dc, art_x + 6.0, ph * 0.5, 5.5, app.spinner_radians, rgba(129, 140, 248, fade));
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &format!("{} running", kind.label()),
                rect(art_x + 17.0, 0.0, left + pw - 60.0 - priv_reserve, ph),
                rgba(224, 231, 255, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &format!("{}:{:02}", el / 60, el % 60),
                rect(left + pw - 58.0 - priv_reserve, 0.0, left + pw - 14.0 - priv_reserve, ph),
                rgba(165, 180, 252, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
        } else if let Some((kind, elapsed, _)) = app.process_monitor.finished_banner {
            fill_rounded(dc, rect(art_x + 2.0, ph * 0.5 - 3.5, art_x + 9.0, ph * 0.5 + 3.5), 3.5, rgba(52, 211, 153, fade));
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &format!("{} done · {}s", kind.label(), elapsed),
                rect(art_x + 15.0, 0.0, left + pw - 14.0 - priv_reserve, ph),
                rgba(167, 243, 208, fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
    } else {
        // Idle Compact Pill: Optional Cute Living Mascot Eyes + MyNotch / System Stats / Prayer
        let mut text_start = art_x + 14.0;
        if app.config.mascot_eyes_enabled {
            let eye_scale = 0.88 * app.config.mascot_eye_size.clamp(0.6, 1.6);
            draw_mascot_eyes(gpu, dc, app, art_x + 17.0, ph * 0.5, fade, eye_scale);
            text_start = art_x + 38.0;
        } else {
            fill_rounded(
                dc,
                rect(art_x + 2.0, ph * 0.5 - 3.5, art_x + 9.0, ph * 0.5 + 3.5),
                3.5,
                if app.ai_busy { rgba(165, 180, 252, fade) } else { rgba(52, 211, 153, 0.88 * fade) },
            );
        }
        let right_lim = left + pw - 14.0 - priv_reserve;
        if (app.config.show_system_monitor || app.config.show_telemetry_pill) && app.system_stats.is_some() {
            if let Some(st) = app.system_stats {
                let ram_disp = (if app.tele_ram_anim > 0.5 { app.tele_ram_anim.round() as u32 } else { st.ram_mb }).max(1);
                let cpu_disp = format!("{:.1}%", (st.cpu_tenths as f32 / 10.0).max(0.0));
                let gpu_disp = format!("{:.1}%", (st.proc_gpu_tenths as f32 / 10.0).max(0.0));
                let cy_mid = ph * 0.5;
                if app.config.show_telemetry_pill {
                    let rx0 = text_start;
                    draw_text_aligned(dc, &gpu.styles.small, "RAM", rect(rx0, 0.0, rx0 + 28.0, ph), rgba(244, 244, 248, 0.58 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    draw_per_digit_odometer(gpu, dc, app, 110, &gpu.styles.small, &format!("{ram_disp}M"), rect(rx0 + 28.0, cy_mid - 9.0, rx0 + 72.0, cy_mid + 9.0), rgba(167, 243, 208, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
                    let cx0 = rx0 + 74.0;
                    draw_text_aligned(dc, &gpu.styles.small, "CPU", rect(cx0, 0.0, cx0 + 26.0, ph), rgba(244, 244, 248, 0.58 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    draw_per_digit_odometer(gpu, dc, app, 111, &gpu.styles.small, &cpu_disp, rect(cx0 + 26.0, cy_mid - 9.0, cx0 + 66.0, cy_mid + 9.0), rgba(125, 211, 252, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
                    let gx0 = cx0 + 68.0;
                    draw_text_aligned(dc, &gpu.styles.small, "GPU", rect(gx0, 0.0, gx0 + 26.0, ph), rgba(244, 244, 248, 0.58 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    draw_per_digit_odometer(gpu, dc, app, 112, &gpu.styles.small, &gpu_disp, rect(gx0 + 26.0, cy_mid - 9.0, right_lim, cy_mid + 9.0), rgba(251, 191, 36, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
                    return;
                }
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    if app.ai_busy { "Gemini" } else { "Nens" },
                    rect(text_start, 0.0, text_start + 52.0, ph),
                    rgba(244, 244, 248, 0.88 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                draw_per_digit_odometer(
                    gpu,
                    dc,
                    app,
                    110,
                    &gpu.styles.small,
                    &format!("{ram_disp} MB · {cpu_disp} CPU · {gpu_disp} GPU"),
                    rect(text_start + 46.0, cy_mid - 9.0, right_lim, cy_mid + 9.0),
                    rgba(186, 214, 248, 0.92 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                );
                return;
            }
        }
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            if app.ai_busy { "Gemini..." } else { "Nens" },
            rect(text_start, 0.0, left + pw * 0.54, ph),
            rgba(238, 238, 244, 0.90 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        if app.focus_timer_running {
            let secs = app.focus_timer_rem_secs.ceil().max(0.0) as u32;
            let timer_lbl = format!("{:02}:{:02}", secs / 60, secs % 60);
            fill_rounded(
                dc,
                rect(right_lim - 52.0, ph * 0.5 - 3.0, right_lim - 46.0, ph * 0.5 + 3.0),
                3.0,
                rgba(52, 211, 153, fade),
            );
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                108,
                &gpu.styles.small,
                &timer_lbl,
                rect(left + pw * 0.48, 0.0, right_lim, ph),
                rgba(167, 243, 208, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
        } else if app.config.show_prayer_in_idle_pill {
            if let Some(snap) = &app.prayer.snapshot {
                let mins = (snap.seconds_remaining.max(0)) / 60;
                let label = format!("{} in {}h{:02}m", snap.next_prayer.label(), mins / 60, mins % 60);
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    &label,
                    rect(left + pw * 0.46, 0.0, right_lim, ph),
                    rgba(167, 243, 208, 0.90 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            }
        }
    }
}

unsafe fn draw_mascot_eyes(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &AppState,
    cx: f32,
    cy: f32,
    fade: f32,
    eye_scale: f32,
) {
    let now = get_tick_ms();
    let ctx_on = app.config.mascot_context_aware_enabled;
    let idle_sleep = ctx_on && (app.mascot_idle_sleeping || now < app.mascot_demo_sleep_until_ms);
    let ex_cx = cx;
    let ex_cy = cy;

    if idle_sleep {
        // Serene closed sleeping eye arcs (`◡ ◡`) + subtle Zzz mark
        let [tr, tg, tb] = app.config.mascot_eye_tint;
        let spacing = 14.0 * eye_scale;
        let arc_w = 8.4 * eye_scale;
        let sleep_col = rgba(tr, tg, tb, 0.88 * fade);
        for side in [-1.0_f32, 1.0_f32] {
            let ex = ex_cx + side * (spacing * 0.5);
            if let (Ok(path), Ok(br)) = (
                gpu.d2d_factory.CreatePathGeometry(),
                dc.CreateSolidColorBrush(&sleep_col, None),
            ) {
                if let Ok(sink) = path.Open() {
                    let x0 = ex - arc_w * 0.5;
                    let x1 = ex + arc_w * 0.5;
                    let y0 = ex_cy + 1.0 * eye_scale;
                    let y_dip = ex_cy + 4.4 * eye_scale;
                    sink.BeginFigure(Vector2::new(x0, y0), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                        point1: Vector2::new(lerp(x0, x1, 0.30), y_dip),
                        point2: Vector2::new(lerp(x0, x1, 0.70), y_dip),
                        point3: Vector2::new(x1, y0),
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    dc.DrawGeometry(&path, &br, (2.0 * eye_scale).max(1.4), gpu.round_stroke.as_ref());
                }
            }
        }
        let z_drift = ((now % 2400) as f32 / 2400.0) * 2.2;
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            "z",
            rect(ex_cx + spacing * 0.82, ex_cy - 11.0 * eye_scale - z_drift, ex_cx + spacing * 1.4, ex_cy - 1.0 * eye_scale - z_drift),
            rgba(tr, tg, tb, (0.72 - z_drift * 0.12) * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        return;
    }

    draw_mascot_eyes_expr(
        &gpu.d2d_factory,
        gpu.round_stroke.as_ref(),
        dc,
        ex_cx,
        ex_cy,
        fade,
        eye_scale,
        app.config.mascot_eye_tint,
        app.mascot_eyes.active_expr,
        app.mascot_eyes.expr_phase,
        app.mascot_eyes.gaze_x.value,
        app.mascot_eyes.gaze_y.value,
        app.mascot_eyes.blink_t,
        app.mascot_eyes.sleep_t.value,
        app.mascot_eyes.wink_t,
        app.mascot_eyes.wink_right,
        app.mascot_eyes.happy_squint_t.value,
        app.mascot_eyes.wake_perk_t.value,
    );
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_mascot_eyes_expr(
    d2d_factory: &ID2D1Factory1,
    round_stroke: Option<&ID2D1StrokeStyle>,
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    fade: f32,
    eye_scale: f32,
    tint: [u8; 3],
    expr: MascotExpression,
    phase: f32,
    gaze_x: f32,
    gaze_y: f32,
    blink_t: f32,
    sleep_t: f32,
    wink_t: f32,
    wink_right: bool,
    squint_t: f32,
    wake_perk_t: f32,
) {
    let sleep = sleep_t.clamp(0.0, 1.0);
    let blink = blink_t.clamp(0.0, 1.0);
    let perk = wake_perk_t.clamp(0.0, 1.0);
    let wink_val = wink_t.clamp(0.0, 1.0);
    let squint = squint_t.clamp(0.0, 1.0);
    let gx = gaze_x.clamp(-1.0, 1.0);
    let gy = gaze_y.clamp(-1.0, 1.0);

    let [tr, tg, tb] = tint;
    let base_w = 7.4 * eye_scale;
    let base_h = 11.8 * eye_scale;
    let spacing = 14.0 * eye_scale;
    let gaze_amp_x = 3.2 * eye_scale * (1.0 - sleep * 0.85);
    let gaze_amp_y = 2.0 * eye_scale * (1.0 - sleep * 0.85);
    let offset_x = gx * gaze_amp_x;
    let bounce_dy = if expr == MascotExpression::BouncyJoy {
        -((phase * 3.8).sin().abs()) * 2.2 * eye_scale
    } else {
        0.0
    };
    let offset_y = gy * gaze_amp_y - perk * 1.1 * eye_scale + bounce_dy;

    let glow_col = rgba(tr, tg, tb, lerp(0.22, 0.08, sleep) * fade);
    let cozy_u = expr == MascotExpression::CozySquint && squint > 0.35;

    for side in [-1.0_f32, 1.0_f32] {
        let is_right = side > 0.0;
        let eye_wink = if is_right == wink_right { wink_val } else { 0.0 };
        let other_perk = if is_right != wink_right { wink_val * 0.12 } else { 0.0 };

        let curious_boost = if expr == MascotExpression::CuriousLook
            && ((gx >= 0.0 && is_right) || (gx < 0.0 && !is_right))
        {
            0.18
        } else {
            0.0
        };
        let wide_boost = if expr == MascotExpression::SurprisedWide {
            0.28
        } else if expr == MascotExpression::SparkleStarry {
            0.16
        } else {
            0.0
        };

        let ex = cx + side * (spacing * 0.5) + offset_x;
        let ey = cy + offset_y;

        paint_radial_glow(dc, ex, ey, base_w * 1.35, base_h * 1.15, glow_col);

        // Shy cheek blush ovals glowing softly below outer corners
        if expr == MascotExpression::ShyGlance {
            paint_radial_glow(
                dc,
                ex + side * 4.5 * eye_scale,
                ey + base_h * 0.56,
                5.4 * eye_scale,
                3.0 * eye_scale,
                rgba(255, 118, 158, 0.45 * fade),
            );
        }

        let arc_amt = eye_wink.max(squint);
        let capsule_alpha = (1.0 - ((arc_amt - 0.15) / 0.45).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let arc_alpha = ((arc_amt - 0.12) / 0.48).clamp(0.0, 1.0);

        if capsule_alpha > 0.02 {
            let side_eye_squash = if expr == MascotExpression::CheekySideEye { 0.62 } else { 1.0 };
            let effective_sleep = if expr == MascotExpression::SleepyDoze { sleep * 0.35 } else { sleep };
            let openness = ((1.0 - blink)
                * (1.0 - effective_sleep * 0.80)
                * (1.0 - arc_amt * 0.72)
                * side_eye_squash
                + perk * 0.14
                + other_perk
                + curious_boost
                + wide_boost)
                .clamp(0.10, 1.32);
            let cur_w = base_w * (1.0 + blink * 0.10 + perk * 0.06 + wide_boost * 0.65);
            let cur_h = (base_h * openness).max(1.9 * eye_scale);
            let corner_r = if expr == MascotExpression::CheekySideEye {
                (cur_w * 0.25).min(cur_h * 0.45)
            } else {
                (cur_w * 0.48).min(cur_h * 0.49)
            };
            let eye_col = rgba(tr, tg, tb, lerp(0.96, 0.78, sleep) * fade * capsule_alpha);
            let er = rect(ex - cur_w * 0.5, ey - cur_h * 0.5, ex + cur_w * 0.5, ey + cur_h * 0.5);
            fill_rounded(dc, er, corner_r, eye_col);

            // Sly straight flat upper lid slice for Cheeky Side-Eye, or heavy calm lid for SleepyDoze
            if expr == MascotExpression::CheekySideEye {
                let lid_r = rect(er.left - 0.6, er.top - 0.6, er.right + 0.6, er.top + cur_h * 0.30);
                fill_rounded(dc, lid_r, 1.5, rgba(0, 0, 0, 0.94 * fade));
            } else if expr == MascotExpression::SleepyDoze {
                let lid_h = cur_h * (0.48 + 0.14 * sleep).clamp(0.45, 0.66);
                let lid_r = rect(er.left - 0.8, er.top - 0.8, er.right + 0.8, er.top + lid_h);
                fill_rounded(dc, lid_r, 2.5, rgba(0, 0, 0, 0.96 * fade));
            }

            if openness > 0.42 && expr != MascotExpression::SleepyDoze {
                if expr == MascotExpression::SparkleStarry {
                    // Rich dark iris center + golden-white twinkling 4-point star sparkle
                    let iris_r = rect(
                        ex - cur_w * 0.34,
                        ey - cur_h * 0.30,
                        ex + cur_w * 0.34,
                        ey + cur_h * 0.30,
                    );
                    fill_rounded(
                        dc,
                        iris_r,
                        cur_w * 0.34,
                        rgba(18, 22, 44, 0.82 * fade * capsule_alpha),
                    );
                    let pulse = 0.84 + 0.26 * (phase * 4.2 + side).sin();
                    let arm = 2.9 * eye_scale * pulse;
                    let sx = ex + gx * 0.4 * eye_scale;
                    let sy = ey - 0.3 * eye_scale + gy * 0.4 * eye_scale;
                    if let Ok(sb) = dc.CreateSolidColorBrush(&rgba(255, 226, 98, fade * capsule_alpha), None) {
                        dc.DrawLine(Vector2::new(sx - arm, sy), Vector2::new(sx + arm, sy), &sb, (1.45 * eye_scale).max(1.1), round_stroke);
                        dc.DrawLine(Vector2::new(sx, sy - arm), Vector2::new(sx, sy + arm), &sb, (1.45 * eye_scale).max(1.1), round_stroke);
                    }
                    let gem_sz = (1.65 * eye_scale).max(1.1);
                    let gx2 = ex + cur_w * 0.16;
                    let gy2 = ey + cur_h * 0.18;
                    fill_rounded(
                        dc,
                        rect(gx2 - gem_sz * 0.5, gy2 - gem_sz * 0.5, gx2 + gem_sz * 0.5, gy2 + gem_sz * 0.5),
                        gem_sz * 0.5,
                        rgba(255, 255, 255, 0.98 * fade * capsule_alpha),
                    );
                } else if expr == MascotExpression::SurprisedWide {
                    // Wide eye dark pupil dot + intense top specular glint
                    let pup_r = (2.1 * eye_scale).max(1.6);
                    fill_rounded(
                        dc,
                        rect(ex - pup_r, ey - pup_r, ex + pup_r, ey + pup_r),
                        pup_r,
                        rgba(20, 22, 34, 0.72 * fade * capsule_alpha),
                    );
                    let gl_sz = (1.8 * eye_scale).max(1.2);
                    let gx2 = ex - cur_w * 0.14;
                    let gy2 = ey - cur_h * 0.22;
                    fill_rounded(
                        dc,
                        rect(gx2 - gl_sz * 0.5, gy2 - gl_sz * 0.5, gx2 + gl_sz * 0.5, gy2 + gl_sz * 0.5),
                        gl_sz * 0.5,
                        rgba(255, 255, 255, 0.98 * fade * capsule_alpha),
                    );
                } else {
                    let gl_sz = (if expr == MascotExpression::SurprisedWide { 2.5 } else { 2.1 } * eye_scale).max(1.4);
                    let glint_x = ex - cur_w * 0.18 + gx * 0.9 * eye_scale;
                    let glint_y = ey - cur_h * 0.23 + gy * 0.5 * eye_scale;
                    fill_rounded(
                        dc,
                        rect(glint_x - gl_sz * 0.5, glint_y - gl_sz * 0.5, glint_x + gl_sz * 0.5, glint_y + gl_sz * 0.5),
                        gl_sz * 0.5,
                        rgba(255, 255, 255, 0.98 * fade * capsule_alpha),
                    );

                    let micro_sz = (1.15 * eye_scale).max(0.9);
                    let mx = ex + cur_w * 0.18 + gx * 0.7 * eye_scale;
                    let my = ey + cur_h * 0.16 + gy * 0.4 * eye_scale;
                    fill_rounded(
                        dc,
                        rect(mx - micro_sz * 0.5, my - micro_sz * 0.5, mx + micro_sz * 0.5, my + micro_sz * 0.5),
                        micro_sz * 0.5,
                        rgba(26, 26, 28, 0.24 * fade * capsule_alpha),
                    );
                }
            }
        }

        // Smooth cute curved smile (`^` / wink) OR Cozy Serene Crescent (`◡`)
        if arc_alpha > 0.02 {
            let arc_w = base_w * 1.14;
            let lift = (if cozy_u { -3.2 } else { 3.8 }) * eye_scale * arc_alpha;
            if let (Ok(path), Ok(br)) = (
                d2d_factory.CreatePathGeometry(),
                dc.CreateSolidColorBrush(&rgba(tr, tg, tb, 0.98 * fade * arc_alpha), None),
            ) {
                if let Ok(sink) = path.Open() {
                    let x0 = ex - arc_w * 0.5;
                    let x1 = ex + arc_w * 0.5;
                    let y_base = ey + lift * 0.35;
                    let y_peak = y_base - lift * 1.15;
                    sink.BeginFigure(Vector2::new(x0, y_base), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                        point1: Vector2::new(lerp(x0, x1, 0.32), y_peak),
                        point2: Vector2::new(lerp(x0, x1, 0.68), y_peak),
                        point3: Vector2::new(x1, y_base),
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    dc.DrawGeometry(&path, &br, (2.2 * eye_scale).max(1.5), round_stroke);
                }
            }
        }
    }
}

unsafe fn create_horizontal_alpha_mask(
    dc: &ID2D1DeviceContext,
    stops_pos_a: &[(f32, f32)],
    x0: f32,
    x1: f32,
) -> Option<ID2D1LinearGradientBrush> {
    let stops: Vec<D2D1_GRADIENT_STOP> = stops_pos_a
        .iter()
        .map(|&(pos, a)| D2D1_GRADIENT_STOP {
            position: pos,
            color: rgba(255, 255, 255, a),
        })
        .collect();
    let col = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )
    .ok()?;
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2::new(x0, 0.0),
        endPoint: Vector2::new(x1, 0.0),
    };
    dc.CreateLinearGradientBrush(&props, None, &col).ok()
}

unsafe fn measure_single_line_w(
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_h: f32,
) -> f32 {
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    let w: Vec<u16> = text.encode_utf16().collect();
    if let Ok(layout) = dwrite.CreateTextLayout(&w, fmt, 2000.0, max_h.max(12.0)) {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if layout.GetMetrics(&mut metrics).is_ok() {
            return metrics.widthIncludingTrailingWhitespace;
        }
    }
    text.chars().count() as f32 * 7.5
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_floating_lyrics_styled(
    dwrite: &IDWriteFactory,
    dc: &ID2D1DeviceContext,
    f_body: &IDWriteTextFormat,
    f_pixel: &IDWriteTextFormat,
    tx_rect: D2D_RECT_F,
    cur_line: &str,
    prev_line: &str,
    style: FloatingLyricsStyle,
    lt: f32,
    line_prog: f32,
    anim_s: f32,
    fade: f32,
    accent: (f32, f32, f32),
) {
    let rtl = contains_arabic_rtl(cur_line);
    let align = if rtl {
        DWRITE_TEXT_ALIGNMENT_TRAILING
    } else {
        DWRITE_TEXT_ALIGNMENT_LEADING
    };
    let h = tx_rect.bottom - tx_rect.top;
    let draw_dir = |text: &str, r: D2D_RECT_F, col: D2D1_COLOR_F, fmt: &IDWriteTextFormat| {
        if contains_arabic_rtl(text) {
            draw_text_aligned_rtl(dc, fmt, text, r, col, align, true);
        } else {
            draw_text_aligned(dc, fmt, text, r, col, align, true);
        }
    };

    match style {
        FloatingLyricsStyle::ClassicGlide => {
            if lt < 0.99 && !prev_line.is_empty() {
                let y_out = -14.0 * lt;
                draw_dir(
                    prev_line,
                    rect(tx_rect.left, tx_rect.top + y_out, tx_rect.right, tx_rect.bottom + y_out),
                    rgba(255, 255, 255, 0.92 * (1.0 - lt) * fade),
                    f_body,
                );
            }
            let y_in = 14.0 * (1.0 - lt);
            draw_dir(
                cur_line,
                rect(tx_rect.left, tx_rect.top + y_in, tx_rect.right, tx_rect.bottom + y_in),
                rgba(255, 255, 255, 0.96 * lt * fade),
                f_body,
            );
        }
        FloatingLyricsStyle::RetroArcadePixelPop => {
            if rtl {
                let u = (anim_s / 0.40).clamp(0.0, 1.0);
                let dy = if u < 0.34 {
                    lerp(12.0, -6.5, u / 0.34)
                } else if u < 0.62 {
                    lerp(-6.5, 0.0, (u - 0.34) / 0.28)
                } else {
                    0.0
                }
                .round();
                let shadow_r = rect(tx_rect.left + 1.5, tx_rect.top + dy + 1.5, tx_rect.right + 1.5, tx_rect.bottom + dy + 1.5);
                let main_r = rect(tx_rect.left, tx_rect.top + dy, tx_rect.right, tx_rect.bottom + dy);
                draw_text_aligned_rtl(dc, f_pixel, cur_line, shadow_r, rgba(0, 0, 0, 0.92 * fade), align, true);
                draw_text_aligned_rtl(dc, f_pixel, cur_line, main_r, rgba(255, 224, 92, 0.98 * fade), align, true);
                return;
            }
            let up = cur_line.to_ascii_uppercase();
            let words: Vec<&str> = up.split_whitespace().collect();
            if words.is_empty() {
                return;
            }
            let sp_w = measure_single_line_w(dwrite, f_pixel, " ", h).max(5.0);
            let mut x_cur = tx_rect.left;
            for (i, w) in words.iter().enumerate() {
                let w_adv = measure_single_line_w(dwrite, f_pixel, w, h);
                let start_s = i as f32 * 0.11;
                if anim_s >= start_s && x_cur < tx_rect.right {
                    let u = ((anim_s - start_s) / 0.44).clamp(0.0, 1.0);
                    // Rapid launch -> crisp ceiling bonk near top of pill -> bouncy recoil to center
                    let dy = if u < 0.30 {
                        lerp(8.5, -4.6, (u / 0.30).powf(0.75))
                    } else if u < 0.54 {
                        let k = (u - 0.30) / 0.24;
                        lerp(-4.6, 1.8, k)
                    } else if u < 0.78 {
                        let k = (u - 0.54) / 0.24;
                        lerp(1.8, 0.0, k)
                    } else {
                        0.0
                    }
                    .round();
                    let w_alpha = (u / 0.14).clamp(0.0, 1.0) * fade;

                    let is_impact = (0.26..0.66).contains(&u);
                    let w_col = if is_impact {
                        rgba(255, 214, 10, w_alpha)
                    } else {
                        rgba(255, 248, 224, 0.98 * w_alpha)
                    };
                    let s_r = rect(x_cur + 1.5, tx_rect.top + dy + 1.5, tx_rect.right + 1.5, tx_rect.bottom + dy + 1.5);
                    let m_r = rect(x_cur, tx_rect.top + dy, tx_rect.right, tx_rect.bottom + dy);
                    draw_text_aligned(dc, f_pixel, w, s_r, rgba(16, 12, 4, 0.94 * w_alpha), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                    draw_text_aligned(dc, f_pixel, w, m_r, w_col, DWRITE_TEXT_ALIGNMENT_LEADING, true);

                    // Top-impact pixel spark burst (Mario question-block style!)
                    if u >= 0.27 && u < 0.94 {
                        let pt = ((u - 0.27) / 0.67).clamp(0.0, 1.0);
                        let impact_x = x_cur + (w_adv * 0.5).min(24.0);
                        let impact_y = tx_rect.top + 5.5;
                        const SPARK_DIRS: [(f32, f32); 6] = [
                            (-18.0, 4.0),
                            (-11.0, 9.0),
                            (-4.0, 11.0),
                            (5.0, 11.0),
                            (12.0, 8.5),
                            (19.0, 4.0),
                        ];
                        let spark_a = (1.0 - pt * pt) * fade;
                        for (si, &(vx, vy)) in SPARK_DIRS.iter().enumerate() {
                            let sx = (impact_x + vx * pt).round();
                            let sy = (impact_y + vy * pt + 12.0 * pt * pt).round();
                            let p_sz = if pt < 0.45 { 2.6 } else { 1.9 };
                            let scol = if (si + (u * 10.0) as usize) % 2 == 0 {
                                rgba(255, 224, 64, spark_a)
                            } else {
                                rgba(255, 255, 255, spark_a * 0.95)
                            };
                            if let Ok(br) = dc.CreateSolidColorBrush(&scol, None) {
                                dc.FillRectangle(&rect(sx, sy, sx + p_sz, sy + p_sz), &br);
                            }
                        }
                    }
                }
                x_cur += w_adv + sp_w;
            }
        }
        FloatingLyricsStyle::LeftToRightSweep => {
            if lt < 0.24 && !prev_line.is_empty() {
                draw_dir(
                    prev_line,
                    tx_rect,
                    rgba(255, 255, 255, 0.28 * (1.0 - lt / 0.24) * fade),
                    f_body,
                );
            }
            // Paced ~680-950ms directional wipe scaled naturally to line length
            let dur = (0.65 + cur_line.chars().count() as f32 * 0.008).clamp(0.68, 0.96);
            let raw_t = (anim_s / dur).clamp(0.0, 1.0);
            let sweep = 1.0 - (1.0 - raw_t) * (1.0 - raw_t);
            let line_w = measure_single_line_w(dwrite, f_body, cur_line, h).clamp(60.0, tx_rect.right - tx_rect.left);
            let feather = (line_w * 0.28).clamp(22.0, 52.0);
            let (x0, x1) = if rtl {
                let front = tx_rect.right - sweep * (line_w + feather);
                (front + feather, front)
            } else {
                let front = tx_rect.left + sweep * (line_w + feather);
                (front - feather, front)
            };
            if let Some(mask) = create_horizontal_alpha_mask(dc, &[(0.0, fade), (1.0, 0.0)], x0, x1) {
                let mut lp = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: tx_rect,
                    geometricMask: std::mem::ManuallyDrop::new(None),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: std::mem::ManuallyDrop::new(Some(mask.into())),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                dc.PushLayer(&lp, None);
                std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
                draw_dir(cur_line, tx_rect, rgba(255, 255, 255, 0.98), f_body);
                dc.PopLayer();
            } else {
                draw_dir(cur_line, tx_rect, rgba(255, 255, 255, 0.96 * sweep * fade), f_body);
            }
        }
        FloatingLyricsStyle::KaraokeSpotlightFill => {
            // Base un-highlighted lyric text
            draw_dir(cur_line, tx_rect, rgba(255, 255, 255, 0.34 * fade), f_body);
            let line_w = measure_single_line_w(dwrite, f_body, cur_line, h).min(tx_rect.right - tx_rect.left);
            let p = line_prog.clamp(0.0, 1.0);
            let clip_r = if rtl {
                rect(tx_rect.right - line_w * p, tx_rect.top, tx_rect.right, tx_rect.bottom)
            } else {
                rect(tx_rect.left, tx_rect.top, tx_rect.left + line_w * p, tx_rect.bottom)
            };
            dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let hi_r = lerp(1.0, accent.0, 0.22);
            let hi_g = lerp(1.0, accent.1, 0.22);
            let hi_b = lerp(1.0, accent.2, 0.22);
            draw_dir(cur_line, tx_rect, rgba_f(hi_r, hi_g, hi_b, fade), f_body);
            dc.PopAxisAlignedClip();
        }
        FloatingLyricsStyle::BlurMaterialize => {
            if lt < 0.92 && !prev_line.is_empty() {
                let b = lt * 4.6;
                let ga = 0.22 * (1.0 - lt) * fade;
                for (dx, dy) in [(-b, 0.0), (b, 0.0), (0.0, -b * 0.75)] {
                    draw_dir(
                        prev_line,
                        rect(tx_rect.left + dx, tx_rect.top + dy, tx_rect.right + dx, tx_rect.bottom + dy),
                        rgba(255, 255, 255, ga),
                        f_body,
                    );
                }
            }
            let inv = (1.0 - lt).clamp(0.0, 1.0);
            if inv > 0.04 {
                let sp = inv * 5.8;
                let ga = 0.24 * inv * fade;
                for (dx, dy) in [(-sp, 0.0), (sp, 0.0), (0.0, -sp * 0.75), (0.0, sp * 0.75)] {
                    draw_dir(
                        cur_line,
                        rect(tx_rect.left + dx, tx_rect.top + dy, tx_rect.right + dx, tx_rect.bottom + dy),
                        rgba(255, 255, 255, ga),
                        f_body,
                    );
                }
            }
            draw_dir(
                cur_line,
                tx_rect,
                rgba(255, 255, 255, (0.24 + 0.74 * lt * lt) * fade),
                f_body,
            );
        }
        FloatingLyricsStyle::KineticWavePop => {
            if rtl {
                let p = (anim_s / 0.78).clamp(0.0, 1.0);
                let wave_y = (1.0 - p) * 11.0 - (p * std::f32::consts::PI).sin() * 2.8;
                draw_text_aligned_rtl(
                    dc,
                    f_body,
                    cur_line,
                    rect(tx_rect.left, tx_rect.top + wave_y, tx_rect.right, tx_rect.bottom + wave_y),
                    rgba(255, 255, 255, 0.96 * p * fade),
                    align,
                    true,
                );
                return;
            }
            let words: Vec<&str> = cur_line.split_whitespace().collect();
            if words.is_empty() {
                return;
            }
            let dur = (0.68 + words.len() as f32 * 0.045).clamp(0.72, 0.98);
            let p = (anim_s / dur).clamp(0.0, 1.0);
            let sp_w = measure_single_line_w(dwrite, f_body, " ", h).max(4.5);
            let mut x_cur = tx_rect.left;
            let count = words.len().max(1) as f32;
            for (i, w) in words.iter().enumerate() {
                let w_adv = measure_single_line_w(dwrite, f_body, w, h);
                let t0 = (i as f32 / count) * 0.62;
                let wt = ((p - t0) / 0.38).clamp(0.0, 1.0);
                if wt > 0.01 && x_cur < tx_rect.right {
                    let wy = (1.0 - wt) * 12.5 - (wt * std::f32::consts::PI).sin() * 3.4;
                    let r_w = rect(x_cur, tx_rect.top + wy, tx_rect.right, tx_rect.bottom + wy);
                    draw_text_aligned(dc, f_body, w, r_w, rgba(255, 255, 255, 0.98 * wt * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                }
                x_cur += w_adv + sp_w;
            }
        }
    }
}

unsafe fn draw_mini_spinner(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    r: f32,
    angle: f32,
    color: D2D1_COLOR_F,
) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        for i in 0..4 {
            let a = angle + i as f32 * std::f32::consts::FRAC_PI_2;
            let (s, c) = a.sin_cos();
            let alpha = 1.0 - i as f32 * 0.22;
            let _ = b.SetOpacity(alpha);
            dc.DrawLine(
                Vector2::new(cx + c * (r * 0.45), cy + s * (r * 0.45)),
                Vector2::new(cx + c * r, cy + s * r),
                &b,
                1.5,
                None,
            );
        }
    }
}

unsafe fn draw_split_activity_bubble(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    main_right_px: f32,
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
    brad: f32,
    split_t: f32,
    vis: f32,
    activity: LiveActivity,
) {
    // Fluid neck bridge while separating (split_t in 0.04..0.62)
    let ts = resolve_theme_spec(app);
    if split_t > 0.04 && split_t < 0.62 {
        let neck_a = ((0.62 - split_t) / 0.58) * vis;
        let nx0 = (main_right_px - 4.0).min(bx + 2.0);
        let nx1 = bx + bw * 0.3;
        let nh = bh * 0.44 * (1.0 - split_t * 0.8);
        let ny = by + (bh - nh) * 0.5;
        fill_rounded(
            dc,
            rect(nx0, ny, nx1, ny + nh),
            nh * 0.5,
            rgba(ts.bg_rgb[0], ts.bg_rgb[1], ts.bg_rgb[2], neck_a),
        );
    }

    let br = rect(bx, by, bx + bw, by + bh);
    fill_rounded(dc, br, brad, rgba(ts.bg_rgb[0], ts.bg_rgb[1], ts.bg_rgb[2], vis * split_t));
    stroke_rounded(
        dc,
        br,
        brad,
        rgba(ts.rim_rgb[0], ts.rim_rgb[1], ts.rim_rgb[2], ts.rim_solid_a * vis * split_t),
        1.05,
    );

    let fade = vis * split_t;
    let b_cx = bx + bw * 0.5;
    let b_cy = by + bh * 0.5;
    let target_page = match activity {
        LiveActivity::ProcessActive => {
            draw_mini_spinner(dc, bx + 13.0, b_cy, 4.5, app.spinner_radians, rgba(129, 140, 248, fade));
            let lbl = match app.process_monitor.active.map(|a| a.0) {
                Some(crate::widgets::process_monitor::TrackedProcKind::Agy) => "agy",
                Some(crate::widgets::process_monitor::TrackedProcKind::CargoBuild) => "cargo",
                None => "done",
            };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                lbl,
                rect(bx + 20.0, by, bx + bw - 6.0, by + bh),
                rgba(224, 231, 255, fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            CarouselPage::Ai
        }
        LiveActivity::FocusSoundPlaying => {
            draw_vector_headphones(dc, b_cx, b_cy, rgba(167, 243, 208, fade));
            CarouselPage::Focus
        }
        LiveActivity::WebcamActive => {
            fill_rounded(dc, rect(b_cx - 4.0, b_cy - 4.0, b_cx + 4.0, b_cy + 4.0), 4.0, rgba(48, 209, 88, fade));
            CarouselPage::Mirror
        }
        LiveActivity::VoiceRecording => {
            fill_rounded(dc, rect(b_cx - 4.0, b_cy - 4.0, b_cx + 4.0, b_cy + 4.0), 4.0, rgba(244, 63, 94, fade));
            CarouselPage::Ai
        }
        LiveActivity::MediaPlaying => {
            let (acc_r, acc_g, acc_b) = harmonized_accent(app);
            draw_mini_spectrum(dc, &app.spectrum, b_cx - 9.0, b_cy + 5.0, true, rgba_f(acc_r, acc_g, acc_b, fade), fade);
            CarouselPage::Music
        }
    };

    // Hit target in logical coordinates (split_bubble is in physical DIPs matching canvas center)
    let log_x = cx + (bx - cx) / sc;
    let log_y = (by - app.notch_top_y_dip) / sc;
    let log_w = bw / sc;
    let log_h = bh / sc;
    push_hit(app, cx, sc, log_x, log_y, log_w, log_h, UiAction::ExpandTo(target_page));
}

unsafe fn draw_compact_hud(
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
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);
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
            let pill = rect(left + 12.0, ph * 0.5 - 10.5, left + 50.0, ph * 0.5 + 10.5);
            fill_rounded(dc, pill, 7.0, rgba(255, 255, 255, 0.14 * fade));
            let ft = app.kbd_flip_t.value.clamp(0.0, 1.0);
            dc.PushAxisAlignedClip(&pill, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            if ft < 0.96 && app.kbd_prev_short != app.kbd_short {
                let out_y = -ft * 14.0;
                draw_text_aligned(
                    dc,
                    &gpu.styles.bold,
                    &app.kbd_prev_short,
                    rect(pill.left, pill.top + out_y, pill.right, pill.bottom + out_y),
                    rgba(255, 255, 255, (1.0 - ft) * 0.85 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
            }
            let in_y = (1.0 - ft) * 14.0;
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &app.kbd_short,
                rect(pill.left, pill.top + in_y, pill.right, pill.bottom + in_y),
                rgba(255, 255, 255, lerp(0.55, 1.0, ft) * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            dc.PopAxisAlignedClip();

            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &app.kbd_full,
                rect(left + 58.0, 0.0, left + pw - 24.0, ph),
                rgba(244, 244, 245, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            fill_rounded(
                dc,
                rect(left + pw - 18.0, ph * 0.5 - 2.5, left + pw - 13.0, ph * 0.5 + 2.5),
                2.5,
                rgba_f(acc_r, acc_g, acc_b, 0.85 * fade),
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
                draw_mini_spectrum(
                    dc,
                    &app.spectrum,
                    eq_x,
                    ph * 0.5 + 5.5,
                    app.media.is_playing,
                    rgba_f(acc_r, acc_g, acc_b, fade),
                    fade,
                );
            }
        }
        HudKind::DailyGlance => {
            let st = GetLocalTime();
            let hijri = gregorian_to_hijri(st.wYear as i32, st.wMonth as u32, st.wDay as u32);
            let greg = format_gregorian_short(st.wMonth as u32, st.wDay as u32);
            let greeting = match st.wHour {
                5..=11 => "Good Morning",
                12..=17 => "Good Afternoon",
                _ => "Good Evening",
            };
            draw_vector_crescent(dc, left + 22.0, ph * 0.5, rgba(110, 231, 183, fade));
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &format!("{greeting} · {greg}"),
                rect(left + 35.0, 5.5, left + pw * 0.60, 22.0),
                rgba(255, 255, 255, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let sub_line = if let Some(w) = &app.local_weather {
                format!("{:.0}°C {} · {}", w.temp_c, w.label, hijri.format_short())
            } else {
                hijri.format_short()
            };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &sub_line,
                rect(left + 35.0, 21.5, left + pw * 0.64, 37.0),
                rgba(167, 243, 208, 0.88 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if let Some(dev) = &app.config.phone_drop.paired_device {
                let route_lbl = match app.phone_live_route {
                    PhoneConnectionRoute::LocalWifi => "Wi-Fi",
                    PhoneConnectionRoute::Tailscale => "Tailscale",
                    PhoneConnectionRoute::Offline => "Offline",
                    PhoneConnectionRoute::Unpaired => "Unpaired",
                };
                let bat_str = match app.phone_battery_pct {
                    Some(b) if app.phone_charging => format!("{b}%⚡"),
                    Some(b) => format!("{b}%"),
                    None => dev.phone_name.chars().take(10).collect(),
                };
                draw_text_tabular(
                    gpu,
                    dc,
                    &gpu.styles.bold,
                    &format!("{bat_str} · {route_lbl}"),
                    rect(left + pw * 0.56, 0.0, left + pw - 14.0, ph),
                    if app.phone_live_route == PhoneConnectionRoute::Offline {
                        rgba(251, 191, 36, 0.92 * fade)
                    } else {
                        rgba(125, 211, 252, fade)
                    },
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            } else if let Some(snap) = &app.prayer.snapshot {
                draw_text_tabular(
                    gpu,
                    dc,
                    &gpu.styles.bold,
                    &format!("{} {}", snap.next_prayer.label(), snap.next_entry.format_12h()),
                    rect(left + pw * 0.54, 0.0, left + pw - 14.0, ph),
                    rgba(52, 211, 153, fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            }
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

            let snap = &app.phone_progress_snap;
            let bar_frac = (snap.pct() as f32 / 100.0).clamp(0.0, 1.0);
            let tint = if snap.finished && !snap.success {
                rgba(248, 113, 113, fade)
            } else if snap.finished && snap.success {
                rgba(52, 211, 153, fade)
            } else {
                rgba(56, 189, 248, fade)
            };
            fill_rounded(dc, rect(left + 12.0, ph * 0.5 - 4.0, left + 20.0, ph * 0.5 + 4.0), 4.0, tint);
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.bold,
                &snap.pill_text(),
                rect(left + 26.0, 0.0, left + pw - 90.0, ph),
                rgba(248, 250, 252, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let route_lbl = if snap.via_route.is_empty() { "Phone Drop" } else { snap.via_route.as_str() };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                route_lbl,
                rect(left + pw - 96.0, 0.0, left + pw - 14.0, ph),
                tint,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                true,
            );
            if snap.active {
                let track = rect(left + 26.0, ph - 5.0, left + pw - 16.0, ph - 2.5);
                fill_rounded(dc, track, 1.5, rgba(255, 255, 255, 0.12 * fade));
                let fill_w = ((track.right - track.left) * bar_frac).max(4.0);
                fill_rounded(dc, rect(track.left, track.top, track.left + fill_w, track.bottom), 1.5, tint);
            }
        }
        HudKind::PhoneContinuity => {
            let now = crate::app::get_tick_ms();
            if let Some(b) = app.phone_notif_banner.clone() {
                if now < b.expires_ms {
                    let row1_h = if app.phone_notif_reply_open { 40.0 } else { ph };
                    let badge_col = if b.is_call {
                        rgba(16, 185, 129, fade)
                    } else {
                        rgba(56, 189, 248, 0.92 * fade)
                    };
                    let badge_w = if b.is_call { 38.0 } else { 22.0 };
                    let badge_r = rect(
                        left + 12.0,
                        row1_h * 0.5 - 10.0,
                        left + 12.0 + badge_w,
                        row1_h * 0.5 + 10.0,
                    );
                    fill_rounded(dc, badge_r, 6.0, badge_col);
                    let badge_txt = if b.is_call {
                        "CALL".to_string()
                    } else {
                        b.app_name.chars().take(1).collect::<String>()
                    };
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        &badge_txt,
                        badge_r,
                        rgba(255, 255, 255, fade),
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        true,
                    );
                    let msg = if b.is_call {
                        if b.title.is_empty() {
                            format!("Incoming Call ({})", b.app_name)
                        } else {
                            format!("Incoming Call · {}", b.title)
                        }
                    } else if b.body.is_empty() {
                        format!("{} · {}", b.app_name, b.title)
                    } else if b.title.is_empty() {
                        format!("{}: {}", b.app_name, b.body)
                    } else {
                        format!("{} · {}: {}", b.app_name, b.title, b.body)
                    };

                    let close_r = rect(left + pw - 28.0, row1_h * 0.5 - 9.0, left + pw - 10.0, row1_h * 0.5 + 9.0);
                    let mut right_edge = close_r.left - 6.0;
                    if b.can_reply && !b.is_call && !app.phone_notif_reply_open {
                        let rep_r = rect(right_edge - 46.0, row1_h * 0.5 - 10.0, right_edge, row1_h * 0.5 + 10.0);
                        fill_rounded(dc, rep_r, 10.0, rgba(56, 189, 248, 0.28 * fade));
                        draw_text_aligned(dc, &gpu.styles.caption, "Reply", rep_r, rgba(224, 242, 254, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        push_hit(app, cx, sc, rep_r.left, rep_r.top, 46.0, 20.0, UiAction::PhoneNotifStartReply);
                        right_edge = rep_r.left - 8.0;
                    }

                    fill_rounded(dc, close_r, 9.0, rgba(255, 255, 255, 0.12 * fade));
                    draw_text_aligned(dc, &gpu.styles.caption, "×", close_r, rgba(255, 255, 255, 0.90 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    push_hit(app, cx, sc, close_r.left, close_r.top, 18.0, 18.0, UiAction::PhoneNotifDismiss);

                    let from_name = friendly_phone_display_name(&b.phone_name);
                    let msg_l = badge_r.right + 8.0;
                    draw_text_aligned(
                        dc,
                        &gpu.styles.small,
                        &msg,
                        rect(msg_l, 3.0, right_edge, row1_h * 0.58),
                        rgba(248, 250, 252, 0.97 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        &from_name,
                        rect(msg_l, row1_h * 0.50, right_edge, row1_h - 3.0),
                        rgba(148, 163, 184, 0.90 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );

                    if app.phone_notif_reply_open {
                        let send_r = rect(left + pw - 62.0, row1_h + 6.0, left + pw - 12.0, ph - 8.0);
                        let inp_r = rect(left + 14.0, row1_h + 6.0, send_r.left - 6.0, ph - 8.0);
                        fill_rounded(dc, inp_r, 12.0, rgba(255, 255, 255, 0.12 * fade));
                        let caret = if (now / 480) % 2 == 0 && app.focused_field == FocusedField::NotificationReply { "|" } else { "" };
                        let (disp, col) = if app.notif_reply_text.is_empty() {
                            (format!("Reply to {}...", if b.title.is_empty() { &b.app_name } else { &b.title }), rgba(255, 255, 255, 0.45 * fade))
                        } else {
                            (format!("{}{}", app.notif_reply_text, caret), rgba(255, 255, 255, 0.97 * fade))
                        };
                        draw_text_aligned(dc, &gpu.styles.small, &disp, rect(inp_r.left + 10.0, inp_r.top, inp_r.right - 10.0, inp_r.bottom), col, DWRITE_TEXT_ALIGNMENT_LEADING, true);
                        push_hit(app, cx, sc, inp_r.left, inp_r.top, (inp_r.right - inp_r.left).max(40.0), (inp_r.bottom - inp_r.top).max(20.0), UiAction::PhoneNotifStartReply);
                        fill_rounded(dc, send_r, 12.0, rgba_f(acc_r, acc_g, acc_b, 0.88 * fade));
                        draw_text_aligned(dc, &gpu.styles.caption, "Send", send_r, rgba(255, 255, 255, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        push_hit(app, cx, sc, send_r.left, send_r.top, 50.0, send_r.bottom - send_r.top, UiAction::PhoneNotifSendReply);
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
                            let friendly = friendly_phone_display_name(&phone_name);
                            let sub_l = if via_route.is_empty() {
                                format!("Copied from {friendly}")
                            } else {
                                format!("Copied from {friendly} · {via_route}")
                            };
                            draw_text_aligned(
                                dc,
                                &gpu.styles.bold,
                                &preview,
                                rect(left + 36.0, 3.0, left + pw - 14.0, ph * 0.54),
                                rgba(248, 250, 252, 0.97 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            draw_text_aligned(
                                dc,
                                &gpu.styles.caption,
                                &sub_l,
                                rect(left + 36.0, ph * 0.48, left + pw - 14.0, ph - 3.0),
                                rgba(167, 243, 208, 0.86 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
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
    }
}

// =================================================================================================
// Expanded Minimal Airy Header + 4-Page Morphing Carousel + Fluid Page Indicator Dots
// =================================================================================================

unsafe fn draw_expanded_content(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    left: f32,
    pw: f32,
    ph: f32,
    fade: f32,
) {
    let pad = 20.0;
    let inner_x = left + pad;
    let inner_w = pw - pad * 2.0;
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);

    // 1. Whisper-clean Minimal Header: Date & Time (left) · Optional Transient Toast (center) · Wave + Borderless Pin/Gear (right)
    let hdr_y = 12.0;
    let dt_str = format_header_datetime();
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        &dt_str,
        rect(inner_x, hdr_y, inner_x + 150.0, hdr_y + 20.0),
        rgba(255, 255, 255, 0.62 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    if (app.config.show_telemetry_pill || app.config.show_system_monitor) && app.system_stats.is_some() {
        if let Some(st) = app.system_stats {
            let ram_disp = (if app.tele_ram_anim > 0.5 { app.tele_ram_anim.round() as u32 } else { st.ram_mb }).max(1);
            let cpu_disp = format!("{:.1}%", (st.cpu_tenths as f32 / 10.0).max(0.0));
            let gpu_disp = format!("{:.1}%", (st.proc_gpu_tenths as f32 / 10.0).max(0.0));
            if app.config.show_telemetry_pill {
                let pill_r = rect(inner_x + 138.0, hdr_y + 1.0, inner_x + inner_w - 112.0, hdr_y + 19.0);
                fill_rounded(dc, pill_r, 9.0, rgba(18, 18, 20, 0.94 * fade));
                let mut cx_t = pill_r.left + 10.0;
                let mid_y = hdr_y + 10.0;
                draw_text_aligned(dc, &gpu.styles.small, "RAM", rect(cx_t, mid_y - 8.0, cx_t + 26.0, mid_y + 8.0), rgba(255, 255, 255, 0.54 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                cx_t += 26.0;
                draw_per_digit_odometer(gpu, dc, app, 113, &gpu.styles.small, &format!("{ram_disp} MB"), rect(cx_t, mid_y - 8.0, cx_t + 48.0, mid_y + 8.0), rgba(167, 243, 208, 0.95 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
                cx_t += 52.0;
                draw_text_aligned(dc, &gpu.styles.small, "CPU", rect(cx_t, mid_y - 8.0, cx_t + 24.0, mid_y + 8.0), rgba(255, 255, 255, 0.54 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                cx_t += 24.0;
                draw_per_digit_odometer(gpu, dc, app, 114, &gpu.styles.small, &cpu_disp, rect(cx_t, mid_y - 8.0, cx_t + 40.0, mid_y + 8.0), rgba(125, 211, 252, 0.95 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
                cx_t += 44.0;
                draw_text_aligned(dc, &gpu.styles.small, "GPU", rect(cx_t, mid_y - 8.0, cx_t + 24.0, mid_y + 8.0), rgba(255, 255, 255, 0.54 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                cx_t += 24.0;
                draw_per_digit_odometer(gpu, dc, app, 115, &gpu.styles.small, &gpu_disp, rect(cx_t, mid_y - 8.0, pill_r.right - 8.0, mid_y + 8.0), rgba(251, 191, 36, 0.95 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
            } else {
                draw_per_digit_odometer(
                    gpu,
                    dc,
                    app,
                    113,
                    &gpu.styles.caption,
                    &format!("Nens: {ram_disp} MB · {cpu_disp} CPU · {gpu_disp} GPU"),
                    rect(inner_x + 148.0, hdr_y, inner_x + inner_w - 120.0, hdr_y + 20.0),
                    rgba(186, 214, 248, 0.80 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                );
            }
        }
    }

    // Header Right: Borderless Minimal Settings, Pin, and Quick Webcam Mirror Icons
    let gear_id = action_control_id(&UiAction::OpenSettingsSection(SettingsSection::General));
    let (g_hov, g_prs) = app.control_anim(gear_id);
    let gear_cx = inner_x + inner_w - 11.0;
    let gear_cy = hdr_y + 10.0;
    if g_hov > 0.02 {
        fill_rounded(dc, rect(gear_cx - 12.0, gear_cy - 11.0, gear_cx + 12.0, gear_cy + 11.0), 11.0, rgba(255, 255, 255, 0.11 * g_hov * fade));
    }
    let gear_col = rgba(255, 255, 255, lerp(0.50, 0.96, g_hov) * fade);
    dc.SetTransform(&(scale_around_point(gear_cx, gear_cy, button_tactile_scale(g_hov, g_prs)) * notch_base_tx(app, cx, sc)));
    draw_vector_gear(dc, gear_cx, gear_cy, gear_col);
    dc.SetTransform(&notch_base_tx(app, cx, sc));
    push_hit(app, cx, sc, gear_cx - 12.0, hdr_y - 1.0, 24.0, 22.0, UiAction::OpenSettingsSection(SettingsSection::General));

    let pin_id = action_control_id(&UiAction::TogglePin);
    let (p_hov, p_prs) = app.control_anim(pin_id);
    let pin_cx = gear_cx - 26.0;
    let pin_cy = gear_cy;
    if app.pinned {
        paint_radial_glow(dc, pin_cx, pin_cy, 15.0, 15.0, rgba_f(acc_r, acc_g, acc_b, 0.24 * fade));
    } else if p_hov > 0.02 {
        fill_rounded(dc, rect(pin_cx - 12.0, pin_cy - 11.0, pin_cx + 12.0, pin_cy + 11.0), 11.0, rgba(255, 255, 255, 0.10 * p_hov * fade));
    }
    let pin_col = if app.pinned {
        rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
    } else {
        rgba(255, 255, 255, lerp(0.48, 0.92, p_hov) * fade)
    };
    dc.SetTransform(&(scale_around_point(pin_cx, pin_cy, button_tactile_scale(p_hov, p_prs)) * notch_base_tx(app, cx, sc)));
    draw_vector_pin(dc, pin_cx, pin_cy, app.pinned, pin_col);
    dc.SetTransform(&notch_base_tx(app, cx, sc));
    push_hit(app, cx, sc, pin_cx - 12.0, hdr_y - 1.0, 24.0, 22.0, UiAction::TogglePin);

    // Quick Instant Webcam Mirror Toggle Button
    let cam_id = action_control_id(&UiAction::WebcamToggleOverlay);
    let (c_hov, c_prs) = app.control_anim(cam_id);
    let cam_cx = pin_cx - 26.0;
    let cam_cy = gear_cy;
    let cam_on = app.webcam_overlay_open || app.active_page == CarouselPage::Mirror;
    if cam_on {
        paint_radial_glow(dc, cam_cx, cam_cy, 14.0, 14.0, rgba(48, 209, 88, 0.26 * fade));
    } else if c_hov > 0.02 {
        fill_rounded(dc, rect(cam_cx - 12.0, cam_cy - 11.0, cam_cx + 12.0, cam_cy + 11.0), 11.0, rgba(255, 255, 255, 0.10 * c_hov * fade));
    }
    let cam_col = if cam_on {
        rgba(74, 222, 128, 0.98 * fade)
    } else {
        rgba(255, 255, 255, lerp(0.46, 0.92, c_hov) * fade)
    };
    dc.SetTransform(&(scale_around_point(cam_cx, cam_cy, button_tactile_scale(c_hov, c_prs)) * notch_base_tx(app, cx, sc)));
    draw_vector_camera(dc, cam_cx, cam_cy, cam_col);
    dc.SetTransform(&notch_base_tx(app, cx, sc));
    push_hit(app, cx, sc, cam_cx - 12.0, hdr_y - 1.0, 24.0, 22.0, UiAction::WebcamToggleOverlay);

    let mut hdr_left_edge = cam_cx - 16.0;
    if app.config.visualizer_enabled && app.media.has_session {
        let wave_x = cam_cx - 38.0;
        draw_mini_spectrum(
            dc,
            &app.spectrum,
            wave_x,
            hdr_y + 15.0,
            app.media.is_playing,
            rgba_f(acc_r, acc_g, acc_b, fade),
            fade,
        );
        push_hit(app, cx, sc, wave_x - 4.0, hdr_y - 1.0, 28.0, 22.0, UiAction::SelectPage(CarouselPage::Music));
        hdr_left_edge = wave_x - 10.0;
    }

    // iOS Privacy Indicator Dots (Green = Camera, Orange = Microphone w/ 1-click mute)
    if app.config.privacy_indicators_enabled {
        let mut px = hdr_left_edge - 6.0;
        if app.privacy.mic_active {
            draw_mic_privacy_dot(dc, app, cx, sc, px, gear_cy, 3.2, app.privacy.mic_muted, fade);
            px -= 12.0;
        }
        if app.privacy.camera_active {
            paint_radial_glow(dc, px, gear_cy, 7.5, 7.5, rgba(48, 209, 88, 0.30 * fade));
            fill_rounded(dc, rect(px - 3.2, gear_cy - 3.2, px + 3.2, gear_cy + 3.2), 3.2, rgba(48, 209, 88, fade));
        }
    }

    // 2. Frameless Modular Infinite-Loop Carousel Viewport (or Instant Webcam Overlay)
    let content_y = 38.0;
    let content_h = (ph - content_y - 26.0).max(110.0);
    let clip_r = rect(left + 4.0, content_y, left + pw - 4.0, content_y + content_h);
    let page_w = (inner_w - 18.0).max(200.0);
    let page_x_base = inner_x + 9.0;
    let stride = page_w + 40.0;
    let pos = app.page_pos.value;
    let enabled_pages = app.enabled_pages();
    let page_count = enabled_pages.len().max(1);

    if app.webcam_overlay_open {
        dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        draw_webcam_mirror_panel(gpu, dc, app, cx, sc, page_x_base, content_y, page_w, content_h + 10.0, fade, true);
        dc.PopAxisAlignedClip();
        return;
    }

    {
        let slide_v = app.page_pos.velocity.abs();
        let slide_dir = app.page_pos.velocity.signum();
        dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        for (slot_idx, &page) in enabled_pages.iter().enumerate() {
            let delta = wrapped_page_delta_n(slot_idx, pos, page_count);
            let dist = delta.abs();
            if dist >= 0.99 {
                continue;
            }
            let px = page_x_base + delta * stride;
            let p_fade = fade * (1.0 - dist * 0.90).clamp(0.0, 1.0);
            let interactive = page == app.active_page && dist < 0.25;
            if slide_v > 1.4 && dist < 0.85 {
                let smear_dx = -slide_dir * (slide_v * 1.15).min(10.0);
                let smear_fade = p_fade * (slide_v * 0.025).clamp(0.04, 0.15);
                match page {
                    CarouselPage::Music => draw_page_music(gpu, dc, app, cx, sc, px + smear_dx, content_y, page_w, content_h, smear_fade, false),
                    CarouselPage::Shelf => draw_page_shelf(gpu, dc, app, cx, sc, px + smear_dx, content_y, page_w, content_h, smear_fade, false),
                    CarouselPage::Ai => draw_page_ai(gpu, dc, app, cx, sc, px + smear_dx, content_y, page_w, content_h, smear_fade, false),
                    CarouselPage::Prayer => draw_page_prayer(gpu, dc, app, cx, sc, px + smear_dx, content_y, page_w, content_h, smear_fade, false),
                    CarouselPage::Focus => draw_page_focus(gpu, dc, app, cx, sc, px + smear_dx, content_y, page_w, content_h, smear_fade, false),
                    CarouselPage::Record => draw_page_record(gpu, dc, app, cx, sc, px + smear_dx, content_y, page_w, content_h, smear_fade, false),
                    CarouselPage::Mirror => draw_webcam_mirror_panel(gpu, dc, app, cx, sc, px + smear_dx, content_y, page_w, content_h, smear_fade, false),
                }
            }
            match page {
                CarouselPage::Music => draw_page_music(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Shelf => draw_page_shelf(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Ai => draw_page_ai(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Prayer => draw_page_prayer(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Focus => draw_page_focus(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Record => draw_page_record(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Mirror => draw_webcam_mirror_panel(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
            }
        }
        dc.PopAxisAlignedClip();
    }

    // 3. Subtle Tactile Edge Chevrons (< >) — soft fade in on hover
    let arrow_cy = content_y + content_h * 0.5;
    let (lh, lp) = app.control_anim(action_control_id(&UiAction::PrevPage));
    let (rh, rp) = app.control_anim(action_control_id(&UiAction::NextPage));
    let left_cx = left + 12.0;
    let right_cx = left + pw - 12.0;
    let cursor_x_log = cx + (app.cursor_pos.0 - cx) / sc;
    let near_left = app.mouse_inside_notch && (cursor_x_log - left).abs() <= 48.0;
    let near_right = app.mouse_inside_notch && ((left + pw) - cursor_x_log).abs() <= 48.0;
    let base_hov = app.hover_t.value.clamp(0.0, 1.0);
    let left_alpha = if base_hov > 0.02 || lh > 0.02 {
        let boost = if near_left { 0.72 } else { 0.26 * base_hov };
        lerp(boost, 0.92, lh) * fade
    } else {
        0.0
    };
    let right_alpha = if base_hov > 0.02 || rh > 0.02 {
        let boost = if near_right { 0.72 } else { 0.26 * base_hov };
        lerp(boost, 0.92, rh) * fade
    } else {
        0.0
    };

    if left_alpha > 0.01 {
        dc.SetTransform(&(scale_around_point(left_cx, arrow_cy, button_tactile_scale(lh, lp)) * notch_base_tx(app, cx, sc)));
        draw_vector_chevron(dc, left_cx, arrow_cy, true, rgba(255, 255, 255, left_alpha));
    }
    if right_alpha > 0.01 {
        dc.SetTransform(&(scale_around_point(right_cx, arrow_cy, button_tactile_scale(rh, rp)) * notch_base_tx(app, cx, sc)));
        draw_vector_chevron(dc, right_cx, arrow_cy, false, rgba(255, 255, 255, right_alpha));
    }
    dc.SetTransform(&notch_base_tx(app, cx, sc));

    push_hit(app, cx, sc, left + 2.0, arrow_cy - 18.0, 22.0, 36.0, UiAction::PrevPage);
    push_hit(app, cx, sc, left + pw - 24.0, arrow_cy - 18.0, 22.0, 36.0, UiAction::NextPage);

    // 4. Silky Apple iOS Bottom Dots <-> Borderless Magnified Icon Dock (NO Settings icon, NO border capsule)
    let dt = app.dock_t.value.clamp(0.0, 1.08);
    let dt_clamped = dt.clamp(0.0, 1.0);
    let smooth_step = |e0: f32, e1: f32, x: f32| -> f32 {
        let u = ((x - e0) / (e1 - e0).max(0.001)).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    };
    let dot_y = lerp(ph - 11.5, ph - 14.5, smooth_step(0.0, 1.0, dt_clamped));

    let dot_widths: Vec<f32> = enabled_pages
        .iter()
        .enumerate()
        .map(|(slot_idx, _)| {
            let dist = wrapped_page_delta_n(slot_idx, pos, page_count).abs();
            let c = (1.0 - dist).clamp(0.0, 1.0);
            lerp(5.0, 15.0, c)
        })
        .collect();
    let dot_gap = 6.5;
    let total_dots_w: f32 =
        dot_widths.iter().sum::<f32>() + dot_gap * (page_count.saturating_sub(1) as f32);

    let icon_step = 21.0;
    let dock_span = (page_count.saturating_sub(1) as f32) * icon_step;
    let hover_w = dock_span + 44.0;
    app.dock_bounds_dip = Some(scale_bounds_dip(
        app.notch_top_y_dip,
        cx,
        sc,
        cx - hover_w * 0.5,
        ph - 32.0,
        cx + hover_w * 0.5,
        ph + 2.0,
    ));

    let cursor_log_x = cx + (app.cursor_pos.0 - cx) / sc;
    let cursor_over_dock = app.dock_hover && app.cursor_pos.0 > 0.0;

    let mut dot_centers = Vec::with_capacity(page_count);
    {
        let mut dx = cx - total_dots_w * 0.5;
        for dw in &dot_widths {
            dot_centers.push(dx + dw * 0.5);
            dx += dw + dot_gap;
        }
    }

    let dock_start_x = cx - dock_span * 0.5;
    let dot_fade = (1.0 - smooth_step(0.06, 0.52, dt_clamped)) * fade;
    let icon_alpha = smooth_step(0.16, 0.72, dt_clamped) * fade;
    let base_tx = notch_base_tx(app, cx, sc);

    // Precompute silky staggered icon choreography & continuous Gaussian macOS Dock magnification wave
    let mut item_ts = Vec::with_capacity(page_count);
    let mut item_xs = Vec::with_capacity(page_count);
    let mut item_ys = Vec::with_capacity(page_count);
    for (idx, _) in enabled_pages.iter().enumerate() {
        let wave_delay = idx as f32 * 0.032;
        let raw_t = ((dt - wave_delay) / (1.0 - (page_count as f32 * 0.025)).max(0.55)).clamp(0.0, 1.06);
        let ease_t = smooth_step(0.0, 1.0, raw_t.clamp(0.0, 1.0)) + (raw_t - 1.0).max(0.0) * 0.6;
        let float_lift = lerp(3.4, 0.0, ease_t.clamp(0.0, 1.05));
        let ix = lerp(dot_centers[idx], dock_start_x + idx as f32 * icon_step, ease_t);
        let mag_prox = if cursor_over_dock {
            let d = cursor_log_x - ix;
            (-((d * d) / (32.0 * 32.0))).exp() * dt_clamped
        } else {
            0.0
        };
        let iy = dot_y + float_lift - mag_prox * 3.8;
        item_ts.push((ease_t, mag_prox));
        item_xs.push(ix);
        item_ys.push(iy);
    }

    // Organic Metaball Liquid Fusion Necks between neighboring drops during gentle coalescence/splitting
    let bridge_env = (dt_clamped * (1.0 - dt_clamped) * 4.0).clamp(0.0, 1.0);
    if bridge_env > 0.03 && dot_fade > 0.02 {
        for i in 0..page_count.saturating_sub(1) {
            let bridge_col = rgba(255, 255, 255, 0.34 * bridge_env * dot_fade);
            draw_metaball_bridge(
                gpu,
                dc,
                item_xs[i],
                item_ys[i],
                item_xs[i + 1],
                item_ys[i + 1],
                3.4 * bridge_env,
                bridge_col,
            );
        }
    }

    for (idx, &p) in enabled_pages.iter().enumerate() {
        let dist = wrapped_page_delta_n(idx, pos, page_count).abs();
        let closeness = (1.0 - dist).clamp(0.0, 1.0);
        let active = p == app.active_page;
        let dot_cx = dot_centers[idx];
        let (ease_t, mag_prox) = item_ts[idx];
        let ix = item_xs[idx];
        let iy = item_ys[idx];

        if dot_fade > 0.015 {
            let stretch = (ease_t.clamp(0.0, 1.0) * (1.0 - ease_t.clamp(0.0, 1.0)) * 3.6).max(0.0);
            let cur_w = lerp(dot_widths[idx], 8.2, dt_clamped) + stretch * 2.8;
            let cur_h = lerp(5.0, 8.2, dt_clamped);
            let dot_col = if active && dt_clamped > 0.05 {
                rgba_f(
                    lerp(1.0, acc_r, dt_clamped),
                    lerp(1.0, acc_g, dt_clamped),
                    lerp(1.0, acc_b, dt_clamped),
                    lerp(0.26, 0.94, closeness) * dot_fade,
                )
            } else {
                rgba(255, 255, 255, lerp(0.26, 0.94, closeness) * dot_fade)
            };
            fill_rounded(
                dc,
                rect(ix - cur_w * 0.5, iy - cur_h * 0.5, ix + cur_w * 0.5, iy + cur_h * 0.5),
                (cur_h * 0.5).min(cur_w * 0.5),
                dot_col,
            );
        }

        if icon_alpha > 0.015 {
            let pid = action_control_id(&UiAction::SelectPage(p));
            let (ihov, iprs) = app.control_anim(pid);
            let mag_scale = 1.0 + 0.34 * mag_prox;
            if active || mag_prox > 0.05 || ihov > 0.04 {
                let glow_a = if active { 0.22 } else { 0.16 * mag_prox.max(ihov) };
                paint_radial_glow(
                    dc,
                    ix,
                    iy,
                    9.5 * mag_scale,
                    9.0 * mag_scale,
                    if active {
                        rgba_f(acc_r, acc_g, acc_b, glow_a * icon_alpha)
                    } else {
                        rgba(255, 255, 255, glow_a * icon_alpha)
                    },
                );
            }
            let ic_col = if active {
                rgba_f(acc_r, acc_g, acc_b, 0.99 * icon_alpha)
            } else {
                rgba(255, 255, 255, lerp(0.60, 0.98, ihov.max(mag_prox)) * icon_alpha)
            };
            let anim_t = if app.config.animated_tab_icons_enabled {
                if active { 1.0 } else { ihov.max(mag_prox) }
            } else {
                0.0
            };
            let sc_eff = 0.78
                * lerp(0.65, 1.0, ease_t.clamp(0.0, 1.05))
                * mag_scale
                * button_tactile_scale(ihov * 0.4, iprs);
            dc.SetTransform(&(scale_around_point(ix, iy, sc_eff) * base_tx));
            draw_page_dock_icon(
                dc,
                p,
                ix,
                iy,
                ic_col,
                anim_t,
                app.spinner_radians,
                &app.spectrum,
                app.media.is_playing,
            );
            dc.SetTransform(&base_tx);
        }

        if dt_clamped > 0.45 {
            push_hit(app, cx, sc, ix - 10.5, dot_y - 11.0, 21.0, 20.0, UiAction::SelectPage(p));
        } else {
            push_hit(
                app,
                cx,
                sc,
                dot_cx - dot_widths[idx] * 0.5 - 3.0,
                dot_y - 8.0,
                dot_widths[idx] + 6.0,
                16.0,
                UiAction::SelectPage(p),
            );
        }
    }

    // 5. Floating Clipboard Image Quick-View Lightbox Overlay
    if app.lightbox_t.value > 0.02 {
        draw_clipboard_lightbox(gpu, dc, app, cx, sc, left, pw, ph, fade);
    }
}

unsafe fn draw_metaball_bridge(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    waist_r: f32,
    color: D2D1_COLOR_F,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < 1.0 || dist > 36.0 || waist_r <= 0.25 {
        return;
    }
    let nx = -dy / dist;
    let ny = dx / dist;
    let mx = (x0 + x1) * 0.5;
    let my = (y0 + y1) * 0.5;
    let end_r = waist_r * 1.15;
    let pinch_r = waist_r * 0.35;

    let Ok(path) = gpu.d2d_factory.CreatePathGeometry() else {
        return;
    };
    let Ok(sink) = path.Open() else {
        return;
    };
    sink.BeginFigure(Vector2::new(x0 + nx * end_r, y0 + ny * end_r), windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_FILLED);
    sink.AddQuadraticBezier(&windows::Win32::Graphics::Direct2D::D2D1_QUADRATIC_BEZIER_SEGMENT {
        point1: Vector2::new(mx + nx * pinch_r, my + ny * pinch_r),
        point2: Vector2::new(x1 + nx * end_r, y1 + ny * end_r),
    });
    sink.AddLine(Vector2::new(x1 - nx * end_r, y1 - ny * end_r));
    sink.AddQuadraticBezier(&windows::Win32::Graphics::Direct2D::D2D1_QUADRATIC_BEZIER_SEGMENT {
        point1: Vector2::new(mx - nx * pinch_r, my - ny * pinch_r),
        point2: Vector2::new(x0 - nx * end_r, y0 - ny * end_r),
    });
    sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.FillGeometry(&path, &b, None);
    }
}

#[inline]
fn wrapped_page_delta_n(page_idx: usize, pos: f32, n: usize) -> f32 {
    let nf = n.max(1) as f32;
    let mut d = (page_idx as f32) - pos.rem_euclid(nf);
    if d > nf * 0.5 {
        d -= nf;
    } else if d < -nf * 0.5 {
        d += nf;
    }
    d
}

// =================================================================================================
// Page 0: Frameless Music Player + Morphing Split Apple Music Synced Lyrics
// =================================================================================================

unsafe fn draw_page_music(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    interactive: bool,
) {
    let lm = app.lyrics_morph_t.value.clamp(0.0, 1.0);
    let left_col_w = lerp(w, w * 0.43, lm);
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);

    if !app.media.has_session && lm < 0.25 {
        let art_sz = (h - 32.0).clamp(92.0, 128.0);
        let art_x = x + 14.0;
        let art_y = y + (h - art_sz) * 0.5;
        let art_r = rect(art_x, art_y, art_x + art_sz, art_y + art_sz);
        fill_rounded(dc, art_r, 14.0, rgba(255, 255, 255, 0.05 * fade));
        draw_vector_note(dc, art_r, rgba(255, 255, 255, 0.42 * fade));

        let info_x = art_x + art_sz + 18.0;
        let info_w = (x + w - 10.0 - info_x).max(120.0);
        draw_text_aligned(dc, &gpu.styles.title, "Nothing Playing", rect(info_x, art_y + 12.0, info_x + info_w, art_y + 36.0), rgba(255, 255, 255, 0.90 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            "Start audio in any app to see album artwork, ambient glow & synced lyrics.",
            rect(info_x, art_y + 40.0, info_x + info_w, art_y + 78.0),
            rgba(255, 255, 255, 0.52 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            false,
        );
        draw_transport_buttons(dc, app, cx, sc, info_x + 56.0, art_y + art_sz - 34.0, false, fade * 0.65, interactive);
        draw_lyrics_icon_button(dc, app, cx, sc, x + w - 26.0, art_y + art_sz - 16.0, acc_r, acc_g, acc_b, fade, interactive);
        return;
    }

    // Layout 1 — Classic Minimal (proportionally centered inside unified height)
    let compact_art = (h * 0.54).clamp(96.0, 146.0);
    let art_base_sz = lerp(compact_art, 62.0, lm);
    let art_base_x = lerp(x + 14.0, x + 8.0, lm);
    let compact_y = y + (h - compact_art) * 0.5;
    let split_y = y + (h - 156.0).max(12.0) * 0.35;
    let art_base_y = lerp(compact_y, split_y, lm);

    // Living Album Art: spring-scales smoothly down (~0.92) when paused & pulses soft ambient glow when playing
    let art_s = app.art_scale.value.clamp(0.85, 1.05);
    let art_sz = art_base_sz * art_s;
    let art_x = art_base_x + (art_base_sz - art_sz) * 0.5;
    let art_y = art_base_y + (art_base_sz - art_sz) * 0.5;
    let art_r = rect(art_x, art_y, art_x + art_sz, art_y + art_sz);

    let beat_env = if app.config.beat_reactive_glow_enabled && app.media.is_playing {
        app.beat_glow_env.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let rhythm = if app.media.is_playing {
        0.24 + 0.06 * (app.phase_radians * 0.8).sin() as f32 + beat_env * 0.24
    } else {
        0.07
    };
    paint_radial_glow(
        dc,
        art_x + art_sz * 0.5,
        art_y + art_sz * 0.5,
        art_sz * (0.78 + beat_env * 0.22),
        art_sz * (0.78 + beat_env * 0.22),
        rgba_f(acc_r, acc_g, acc_b, rhythm * fade),
    );

    let art_dim = if app.media.is_playing { fade } else { fade * 0.84 };
    let art_rad = lerp(14.0, 10.0, lm);
    let xf = app.art_crossfade_t.value.clamp(0.0, 1.0);
    if xf < 0.99 {
        if let Some(prev_bmp) = &gpu.prev_media_art_bmp {
            draw_rounded_bitmap(dc, prev_bmp, art_r, art_rad, art_dim * (1.0 - xf));
        }
    }
    if let Some(bmp) = &gpu.media_art_bmp {
        draw_rounded_bitmap(dc, bmp, art_r, art_rad, art_dim * if gpu.prev_media_art_bmp.is_some() { xf } else { 1.0 });
    } else {
        fill_rounded(dc, art_r, art_rad, rgba(255, 255, 255, 0.08 * art_dim));
        draw_vector_note(dc, art_r, rgba_f(acc_r, acc_g, acc_b, 0.72 * art_dim));
    }
    if interactive && app.lightbox_target.is_none() {
        push_hit(app, cx, sc, art_r.left, art_r.top, art_sz, art_sz, UiAction::MediaFocusApp);
    }

    // Source App Badge (e.g., Spotify, Chrome, Edge, VLC) — click switches active source when 2+ sessions run
    let app_label = pretty_media_source(&app.media.app_id);
    if !app_label.is_empty() {
        let multi_src = app.media.sessions.len() > 1;
        let badge_txt = if multi_src {
            format!("{app_label} ⇄")
        } else {
            app_label.clone()
        };
        let badge_w = (badge_txt.chars().count() as f32 * 5.8 + 14.0).clamp(38.0, art_sz + 24.0);
        let badge_h = 15.0;
        let bx = (art_r.right - badge_w + 4.0).max(art_r.left - 2.0);
        let by = art_r.bottom - badge_h + 2.0;
        let br = rect(bx, by, bx + badge_w, by + badge_h);
        fill_rounded(dc, br, 7.5, rgba(16, 16, 18, 0.86 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            &badge_txt,
            br,
            rgba(255, 255, 255, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive && app.lightbox_target.is_none() {
            push_hit(app, cx, sc, br.left, br.top, badge_w, badge_h, UiAction::MediaCycleSource);
        }
    }

    let title_x = lerp(art_base_x + art_base_sz + 18.0, art_base_x + art_base_sz + 12.0, lm);
    let title_y = lerp(art_base_y + 4.0, art_base_y + 8.0, lm);
    let title_right = x + left_col_w - 8.0;
    let title = if app.media.has_session && !app.media.title.is_empty() {
        app.media.title.as_str()
    } else {
        "No Active Track"
    };
    draw_text_aligned(
        dc,
        if lm > 0.5 { &gpu.styles.bold } else { &gpu.styles.title },
        title,
        rect(title_x, title_y, title_right.max(title_x + 40.0), title_y + 24.0),
        rgba(255, 255, 255, 0.96 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let sub = if app.media.artist.is_empty() {
        app_label.clone()
    } else {
        app.media.artist.clone()
    };
    draw_text_aligned(
        dc,
        if lm > 0.5 { &gpu.styles.small } else { &gpu.styles.body },
        &sub,
        rect(title_x, title_y + 24.0, title_right.max(title_x + 40.0), title_y + 44.0),
        rgba(255, 255, 255, 0.58 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    // Exact Clean Minimalist Seekbar: Full-width slim pill, NO circular thumb knob, elapsed left & remaining right
    let sb_left_edge = lerp(title_x, x + 8.0, lm);
    let sb_right_edge = x + left_col_w - 8.0;
    let seek_y = lerp(art_base_y + art_base_sz * 0.56, split_y + 86.0, lm);

    let dur_ms = app.media.duration_ms.max(0);
    let ratio = if let Some(prev) = app.seek_preview_ratio {
        prev
    } else if dur_ms > 0 {
        (app.media.live_position_ms() as f32 / dur_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let elapsed_ms = (dur_ms as f32 * ratio) as i64;
    let rem_ms = (dur_ms - elapsed_ms).max(0);

    let sb_x = sb_left_edge;
    let sb_w = (sb_right_edge - sb_left_edge).max(80.0);

    let seek_id = action_control_id(&UiAction::MediaSeekRatio(0.0));
    let (seek_hov, _) = app.control_anim(seek_id);
    let seek_active = seek_hov.max(if app.dragging_seek { 1.0 } else { 0.0 });
    let bar_h = lerp(3.8, 6.0, seek_active);
    let seek_rb = app.seek_rubber_band;
    let bar_l = sb_x + seek_rb.min(0.0) * 14.0;
    let bar_r = sb_x + sb_w + seek_rb.max(0.0) * 14.0;

    fill_rounded(
        dc,
        rect(bar_l, seek_y - bar_h * 0.5, bar_r, seek_y + bar_h * 0.5),
        bar_h * 0.5,
        rgba(255, 255, 255, lerp(0.16, 0.24, seek_active) * fade),
    );
    let fill_w = (sb_w * ratio + seek_rb * 10.0).clamp(4.0, (bar_r - bar_l).max(4.0));
    fill_rounded(
        dc,
        rect(bar_l, seek_y - bar_h * 0.5, bar_l + fill_w, seek_y + bar_h * 0.5),
        bar_h * 0.5,
        rgba(255, 255, 255, lerp(0.86, 1.0, seek_active) * fade),
    );
    if seek_active > 0.05 && dur_ms > 0 {
        paint_radial_glow(dc, bar_l + fill_w, seek_y, 10.0, 7.0, rgba(255, 255, 255, 0.32 * seek_active * fade));
    }

    draw_text_tabular(
        gpu,
        dc,
        &gpu.styles.caption,
        &format_mmss(elapsed_ms),
        rect(sb_x, seek_y + 5.0, sb_x + 54.0, seek_y + 21.0),
        rgba(255, 255, 255, 0.58 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    draw_text_tabular(
        gpu,
        dc,
        &gpu.styles.caption,
        &if dur_ms > 0 { format!("-{}", format_mmss(rem_ms)) } else { "--:--".into() },
        rect(sb_x + sb_w - 58.0, seek_y + 5.0, sb_x + sb_w, seek_y + 21.0),
        rgba(255, 255, 255, 0.58 * fade),
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );

    if dur_ms > 0 && interactive {
        push_hit_special(app, cx, sc, sb_x - 4.0, seek_y - 10.0, sb_w + 8.0, 22.0, UiAction::MediaSeekRatio(ratio), None, false, true);
    }

    // Subtle Borderless Mini Video Controls (-10s / +10s & 1x / 1.5x / 2x) when active media is browser/YouTube/video
    if app.media.has_session && app.media.is_video && sb_w >= 195.0 {
        let vy = seek_y + 5.0;
        let vh = 16.0;
        let chips: [(&str, f32, UiAction, bool); 5] = [
            ("-10s", 30.0, UiAction::MediaSeekDeltaMs(-10_000), false),
            ("1x", 22.0, UiAction::MediaSetSpeed(100), (app.media.playback_rate - 1.0).abs() < 0.15),
            ("1.5x", 29.0, UiAction::MediaSetSpeed(150), (app.media.playback_rate - 1.5).abs() < 0.15),
            ("2x", 22.0, UiAction::MediaSetSpeed(200), (app.media.playback_rate - 2.0).abs() < 0.15),
            ("+10s", 31.0, UiAction::MediaSeekDeltaMs(10_000), false),
        ];
        let total_cw: f32 = chips.iter().map(|c| c.1).sum::<f32>() + 12.0;
        let mut vx = sb_x + (sb_w - total_cw) * 0.5;
        for (lbl, cw, act, active_spd) in chips {
            let (ch, _) = app.control_anim(action_control_id(&act));
            let cr = rect(vx, vy, vx + cw, vy + vh);
            if active_spd || ch > 0.04 {
                fill_rounded(
                    dc,
                    cr,
                    8.0,
                    if active_spd {
                        rgba_f(acc_r, acc_g, acc_b, 0.28 * fade)
                    } else {
                        rgba(255, 255, 255, 0.11 * ch * fade)
                    },
                );
            }
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                lbl,
                cr,
                rgba(255, 255, 255, if active_spd { 0.98 } else { lerp(0.56, 0.94, ch) } * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive {
                push_hit(app, cx, sc, cr.left, cr.top, cw, vh, act);
            }
            vx += cw + 3.0;
        }
    }

    // Symmetrical Borderless Control Row:
    // In narrow Lyrics Split View (lm > 0.15) or narrow columns, inline Volume crossfades out
    // the transport + Lyrics buttons cleanly and expands across the entire row width (zero overlap).
    let row_cy = lerp(art_base_y + art_base_sz - 14.0, split_y + 136.0, lm);
    let row_left = sb_x;
    let row_right = (sb_x + sb_w).min(x + left_col_w);
    let vp_c = app.vol_popover_t.value.clamp(0.0, 1.0);
    let narrow_crossfade = lm > 0.15 || (row_right - row_left) < 285.0;
    let ctrl_fade = if narrow_crossfade {
        (1.0 - vp_c * 1.55).clamp(0.0, 1.0) * fade
    } else {
        fade
    };
    let max_vol_w = if narrow_crossfade {
        (row_right - row_left).clamp(150.0, 238.0)
    } else {
        (row_right - row_left - 156.0).clamp(112.0, 160.0)
    };
    let avail_right = row_right - if narrow_crossfade { 0.0 } else { vp_c * (max_vol_w + 8.0) };
    let lyr_cx = row_left + 12.0;
    let row_mid = if narrow_crossfade {
        (row_left + row_right) * 0.5
    } else {
        lerp((row_left + row_right) * 0.5, (lyr_cx + avail_right) * 0.5 + 8.0, vp_c)
    };

    if ctrl_fade > 0.02 {
        let ctrl_hits = interactive && (!narrow_crossfade || ctrl_fade > 0.30 * fade);
        draw_lyrics_icon_button(dc, app, cx, sc, lyr_cx, row_cy, acc_r, acc_g, acc_b, ctrl_fade, ctrl_hits);
        draw_transport_buttons(dc, app, cx, sc, row_mid, row_cy - 17.0, app.media.is_playing, ctrl_fade, ctrl_hits);
    }

    let spk_cx = row_right - 14.0;
    draw_music_volume_trigger_and_popover(
        gpu,
        dc,
        app,
        cx,
        sc,
        spk_cx,
        row_cy,
        row_left,
        row_right,
        narrow_crossfade,
        fade,
        interactive,
    );

    // 2. Right Column: Apple Music-Style Synced Lyrics expanding smoothly with lm
    if lm > 0.12 {
        let lyr_alpha = ((lm - 0.12) / 0.88).clamp(0.0, 1.0) * fade;
        let rx = lerp(x + w * 0.58, x + left_col_w + 18.0, lm) + (1.0 - lm) * 20.0;
        let rw = (x + w - rx - 6.0).max(80.0);
        if let Ok(div) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.06 * lyr_alpha), None) {
            dc.DrawLine(Vector2::new(rx - 10.0, y + 12.0), Vector2::new(rx - 10.0, y + h - 12.0), &div, 1.0, None);
        }
        draw_music_lyrics_pane(gpu, dc, app, cx, sc, rx, y, rw, h, lyr_alpha, acc_r, acc_g, acc_b, interactive && lm > 0.75);
    }
}

unsafe fn draw_music_volume_trigger_and_popover(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    spk_cx: f32,
    row_cy: f32,
    pop_left_edge: f32,
    pop_right_edge: f32,
    full_row_morph: bool,
    fade: f32,
    interactive: bool,
) {
    let vp_t = app.vol_popover_t.value.clamp(0.0, 1.15);
    let vp_c = vp_t.clamp(0.0, 1.0);
    let spk_id = action_control_id(&UiAction::ToggleVolumePopover);
    let (s_hov, s_prs) = app.control_anim(spk_id);

    // Speaker icon at rest smoothly shrinks/morphs into the inline Volume bar
    let spk_rest_a = (1.0 - vp_c * 1.6).clamp(0.0, 1.0) * fade;
    if spk_rest_a > 0.02 {
        if s_hov > 0.02 {
            paint_radial_glow(dc, spk_cx, row_cy, 15.0, 15.0, rgba(255, 255, 255, 0.14 * s_hov * spk_rest_a));
        }
        dc.SetTransform(&(scale_around_point(spk_cx, row_cy, button_tactile_scale(s_hov, s_prs)) * notch_base_tx(app, cx, sc)));
        draw_vector_speaker(
            dc,
            spk_cx,
            row_cy,
            app.volume.muted,
            rgba(255, 255, 255, lerp(0.72, 0.98, s_hov) * spk_rest_a),
        );
        dc.SetTransform(&notch_base_tx(app, cx, sc));
        if interactive {
            push_hit(app, cx, sc, spk_cx - 14.0, row_cy - 14.0, 28.0, 28.0, UiAction::ToggleVolumePopover);
        }
    }

    // Inline Apple-Style Morphing Capsule: in narrow Lyrics Split View fills full row width cleanly!
    if vp_t > 0.02 {
        let rb = app.vol_rubber_band;
        let avail_w = (pop_right_edge - pop_left_edge).max(112.0);
        let max_w = if full_row_morph {
            avail_w.clamp(140.0, 250.0)
        } else {
            (avail_w - 150.0).clamp(112.0, 162.0)
        };
        let cur_w = lerp(28.0, max_w, vp_t) + rb.abs() * 12.0;
        let cap_r_x = pop_right_edge + rb.max(0.0) * 10.0;
        let cap_l_x = (cap_r_x - cur_w + rb.min(0.0) * 10.0).max(pop_left_edge - 4.0);
        let actual_w = (cap_r_x - cap_l_x).max(28.0);
        let cap_h = 28.0;
        let cap_rect = rect(cap_l_x, row_cy - cap_h * 0.5, cap_r_x, row_cy + cap_h * 0.5);

        app.vol_popover_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            cap_l_x - 8.0,
            row_cy - 18.0,
            cap_r_x + 8.0,
            row_cy + 18.0,
        ));

        // Soft borderless floating shadow beneath plump Apple volume capsule
        let sh_r = rect(cap_rect.left - 1.5, cap_rect.top + 2.0, cap_rect.right + 1.5, cap_rect.bottom + 5.0);
        fill_rounded(dc, sh_r, 16.0, rgba(0, 0, 0, 0.34 * vp_c * fade));
        let cap_col = rgba(30, 30, 35, 0.96 * vp_c * fade);
        fill_rounded(dc, cap_rect, 14.0, cap_col);

        let pmute_x = cap_l_x + 16.0;
        draw_vector_speaker(
            dc,
            pmute_x,
            row_cy,
            app.volume.muted,
            if app.volume.muted { rgba(248, 113, 113, vp_c * fade) } else { rgba(255, 255, 255, 0.90 * vp_c * fade) },
        );
        if interactive && vp_c > 0.4 {
            push_hit(app, cx, sc, cap_l_x + 2.0, row_cy - 13.0, 26.0, 26.0, UiAction::ToggleMute);
        }

        let vx = cap_l_x + 32.0;
        let vw = (actual_w - 68.0).max(20.0);
        if vw > 24.0 {
            let track_h = if app.dragging_volume { 6.5 } else { 5.0 };
            let vol = if app.volume.muted { 0.0 } else { app.volume_bar_t.value.clamp(0.0, 1.0) };
            fill_rounded(
                dc,
                rect(vx, row_cy - track_h * 0.5, vx + vw, row_cy + track_h * 0.5),
                track_h * 0.5,
                rgba(255, 255, 255, 0.16 * vp_c * fade),
            );
            let stretch_w = (vw * vol + rb * 10.0).clamp(track_h, vw + 4.0);
            fill_rounded(
                dc,
                rect(vx, row_cy - track_h * 0.5, vx + stretch_w, row_cy + track_h * 0.5),
                track_h * 0.5,
                if app.volume.muted {
                    rgba(248, 113, 113, vp_c * fade)
                } else {
                    rgba(255, 255, 255, 0.95 * vp_c * fade)
                },
            );
            let pct_txt: String = if app.volume.muted {
                "0%".into()
            } else {
                format!("{}%", (app.volume.level * 100.0).round() as u32)
            };
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                104,
                &gpu.styles.caption,
                &pct_txt,
                rect(vx + vw + 4.0, row_cy - 11.0, cap_r_x - 8.0, row_cy + 11.0),
                rgba(255, 255, 255, 0.78 * vp_c * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
            if interactive && vp_c > 0.45 {
                push_hit_special(
                    app,
                    cx,
                    sc,
                    vx - 3.0,
                    row_cy - 14.0,
                    vw + 6.0,
                    28.0,
                    UiAction::SetVolumeRatio(app.volume.level),
                    None,
                    true,
                    false,
                );
            }
        }
    }
}

fn pretty_media_source(app_id: &str) -> String {
    let low = app_id.trim().to_ascii_lowercase();
    if low.is_empty() {
        return String::new();
    }
    if low.contains("spotify") {
        return "Spotify".into();
    }
    if low.contains("chrome") {
        return "Chrome".into();
    }
    if low.contains("msedge") || low.contains("edge") {
        return "Edge".into();
    }
    if low.contains("firefox") {
        return "Firefox".into();
    }
    if low.contains("vlc") {
        return "VLC".into();
    }
    if low.contains("applemusic") || low.contains("itunes") {
        return "Apple Music".into();
    }
    if low.contains("foobar") {
        return "foobar2000".into();
    }
    if low.contains("zune") || low.contains("mediaplayer") {
        return "Media Player".into();
    }
    let clean = app_id
        .rsplit('\\')
        .next()
        .unwrap_or(app_id)
        .split('!')
        .next()
        .unwrap_or(app_id)
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE");
    let short: String = clean.chars().take(12).collect();
    let mut cs = short.chars();
    match cs.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), cs.as_str()),
        None => String::new(),
    }
}

unsafe fn draw_lyrics_icon_button(
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    bx: f32,
    by: f32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    fade: f32,
    interactive: bool,
) {
    let lid = action_control_id(&UiAction::ToggleLyricsMode);
    let (hov, prs) = app.control_anim(lid);
    let active = app.config.lyrics_mode;

    if active {
        paint_radial_glow(dc, bx, by, 15.0, 15.0, rgba_f(acc_r, acc_g, acc_b, 0.28 * fade));
    } else if hov > 0.02 {
        paint_radial_glow(dc, bx, by, 14.0, 14.0, rgba(255, 255, 255, 0.14 * hov * fade));
    }

    let glyph_col = if active {
        rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
    } else {
        rgba(255, 255, 255, lerp(0.72, 0.98, hov) * fade)
    };
    dc.SetTransform(&(scale_around_point(bx, by, button_tactile_scale(hov, prs)) * notch_base_tx(app, cx, sc)));
    draw_vector_lyrics_quote(dc, bx, by, glyph_col);
    dc.SetTransform(&notch_base_tx(app, cx, sc));

    if interactive {
        push_hit(app, cx, sc, bx - 14.0, by - 14.0, 28.0, 28.0, UiAction::ToggleLyricsMode);
    }
}

unsafe fn draw_music_lyrics_pane(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    interactive: bool,
) {
    let vp = rect(x, y + 4.0, x + w, y + h - 4.0);
    if !app.media.has_session {
        draw_text_aligned(dc, &gpu.styles.body, "Play audio to sync live lyrics", vp, rgba(255, 255, 255, 0.45 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        app.lyrics_max_scroll = 0.0;
        return;
    }

    match app.current_lyrics.state {
        LyricsState::Idle | LyricsState::Loading => {
            draw_text_aligned(dc, &gpu.styles.body, "Finding synced lyrics...", vp, rgba(255, 255, 255, 0.48 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            app.lyrics_max_scroll = 0.0;
        }
        LyricsState::NotFound => {
            draw_text_aligned(dc, &gpu.styles.body, "No synced lyrics available for this track.", vp, rgba(255, 255, 255, 0.42 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, false);
            app.lyrics_max_scroll = 0.0;
        }
        LyricsState::Synced => {
            let max_text_w_ltr = ((vp.right - vp.left - 20.0) / 1.08).max(80.0);
            let max_text_w_rtl = ((vp.right - vp.left - 36.0) / 1.08).max(80.0);
            let vp_h = (vp.bottom - vp.top).max(40.0);
            let lines_snap = app.current_lyrics.lines.clone();
            let mut row_heights = Vec::with_capacity(lines_snap.len());
            let mut y_starts = Vec::with_capacity(lines_snap.len());
            let mut acc_y = 0.0_f32;
            for line in &lines_snap {
                y_starts.push(acc_y);
                let measure_w = if contains_arabic_rtl(&line.text) {
                    max_text_w_rtl
                } else {
                    max_text_w_ltr
                };
                let mh = measure_wrapped_height(gpu, &gpu.styles.lyric_active, &line.text, measure_w);
                let rh = (mh * 1.08 + 8.0).clamp(26.0, 72.0);
                row_heights.push(rh);
                acc_y += rh;
            }
            app.lyrics_max_scroll = acc_y.max(0.0);

            // Dead-center active wrapped lyric row vertically (1-line or 2-line) across entire song
            if get_tick_ms() >= app.lyrics_manual_until {
                if let Some(aidx) = app.lyric_active_idx {
                    if let (Some(&sy), Some(&sh)) = (y_starts.get(aidx), row_heights.get(aidx)) {
                        let target_scroll = sy + sh * 0.5;
                        app.lyrics_scroll.set_target(target_scroll);
                    }
                }
            }

            let scroll = app.lyrics_scroll.value;
            let center_origin_y = vp.top + vp_h * 0.5;
            let cur_idx = app.lyric_active_idx;
            let prev_idx = app.lyric_prev_idx;
            let t = app.lyric_line_t.value.clamp(0.0, 1.0);
            let cursor_log_x = cx + (app.cursor_pos.0 - cx) / sc;
            let cursor_log_y = (app.cursor_pos.1 - app.notch_top_y_dip) / sc;

            let mask_brush = create_vertical_fade_mask(dc, vp.top, vp.bottom, 0.16);
            let mut layer_params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: vp,
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(mask_brush.map(|b| b.into())),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&layer_params, None);
            std::mem::ManuallyDrop::drop(&mut layer_params.opacityBrush);

            let base_tx = notch_base_tx(app, cx, sc);
            for (i, line) in lines_snap.iter().enumerate() {
                let rh = row_heights[i];
                let ly = center_origin_y + y_starts[i] - scroll;
                if ly + rh < vp.top - 14.0 || ly > vp.bottom + 14.0 {
                    continue;
                }

                let row_hovered = interactive
                    && cursor_log_x >= vp.left
                    && cursor_log_x <= vp.right
                    && cursor_log_y >= ly.max(vp.top)
                    && cursor_log_y <= (ly + rh).min(vp.bottom);

                if row_hovered {
                    fill_rounded(
                        dc,
                        rect(vp.left - 2.0, ly + 1.0, vp.right - 2.0, ly + rh - 2.0),
                        8.0,
                        rgba(255, 255, 255, 0.08 * fade),
                    );
                }

                let active_amt = if cur_idx == Some(i) {
                    t
                } else if prev_idx == Some(i) {
                    1.0 - t
                } else {
                    0.0
                };

                let is_past = cur_idx.is_some_and(|c| i < c);
                let base_alpha = if row_hovered {
                    0.82
                } else if is_past {
                    0.30
                } else {
                    0.50
                };
                let alpha = lerp(base_alpha, 0.99, active_amt) * fade;
                let col = rgba_f(
                    lerp(0.86, lerp(1.0, acc_r, 0.22), active_amt),
                    lerp(0.87, lerp(1.0, acc_g, 0.22), active_amt),
                    lerp(0.90, lerp(1.0, acc_b, 0.22), active_amt),
                    alpha,
                );

                let line_scale = 1.0 + 0.075 * active_amt;
                let is_rtl = contains_arabic_rtl(&line.text);
                let anchor_y = ly + rh * 0.5;
                if is_rtl {
                    let (rtl_left, anchor_x) = padded_rtl_lyric_span(vp.left, vp.right, line_scale);
                    dc.SetTransform(&(scale_around_point(anchor_x, anchor_y, line_scale) * base_tx));
                    draw_wrapped_text_rtl(
                        dc,
                        &gpu.styles.lyric_active,
                        &line.text,
                        rect(rtl_left, ly + 2.0, anchor_x, ly + rh),
                        col,
                        true,
                    );
                } else {
                    let anchor_x = vp.left + 2.0;
                    dc.SetTransform(&(scale_around_point(anchor_x, anchor_y, line_scale) * base_tx));
                    let scaled_right = vp.left + 2.0 + ((vp.right - vp.left - 18.0) / line_scale);
                    draw_wrapped_text_rtl(
                        dc,
                        &gpu.styles.lyric_active,
                        &line.text,
                        rect(vp.left + 2.0, ly + 2.0, scaled_right, ly + rh),
                        col,
                        false,
                    );
                }

                if interactive && ly + rh > vp.top + 4.0 && ly < vp.bottom - 4.0 {
                    let hit_t = ly.max(vp.top);
                    let hit_b = (ly + rh).min(vp.bottom);
                    if hit_b - hit_t >= 8.0 {
                        push_hit(
                            app,
                            cx,
                            sc,
                            vp.left,
                            hit_t,
                            vp.right - vp.left - 4.0,
                            hit_b - hit_t,
                            UiAction::MediaSeekMs(line.time_ms),
                        );
                    }
                }
            }
            dc.SetTransform(&base_tx);
            dc.PopLayer();
        }
        LyricsState::Plain => {
            let max_text_w_ltr = (vp.right - vp.left - 12.0).max(80.0);
            let max_text_w_rtl = (vp.right - vp.left - 36.0).max(80.0);
            let lines_snap = app.current_lyrics.plain_lines.clone();
            let mut acc_y = 8.0_f32;
            let mut y_starts = Vec::with_capacity(lines_snap.len());
            let mut row_heights = Vec::with_capacity(lines_snap.len());
            for line in &lines_snap {
                y_starts.push(acc_y);
                let measure_w = if contains_arabic_rtl(line) {
                    max_text_w_rtl
                } else {
                    max_text_w_ltr
                };
                let mh = measure_wrapped_height(gpu, &gpu.styles.body, line, measure_w);
                let rh = (mh + 4.0).clamp(22.0, 44.0);
                row_heights.push(rh);
                acc_y += rh;
            }
            app.lyrics_max_scroll = (acc_y - (vp.bottom - vp.top)).max(0.0);
            let scroll = app.lyrics_scroll.value;

            let mask_brush = create_vertical_fade_mask(dc, vp.top, vp.bottom, 0.14);
            let mut layer_params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: vp,
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(mask_brush.map(|b| b.into())),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&layer_params, None);
            std::mem::ManuallyDrop::drop(&mut layer_params.opacityBrush);
            for (i, line) in lines_snap.iter().enumerate() {
                let rh = row_heights[i];
                let ly = vp.top + y_starts[i] - scroll;
                if ly + rh < vp.top - 10.0 || ly > vp.bottom + 10.0 {
                    continue;
                }
                let is_rtl = contains_arabic_rtl(line);
                let line_rect = if is_rtl {
                    rect(vp.left + 18.0, ly, vp.right - 18.0, ly + rh)
                } else {
                    rect(vp.left, ly, vp.right - 6.0, ly + rh)
                };
                draw_wrapped_text_rtl(
                    dc,
                    &gpu.styles.body,
                    line,
                    line_rect,
                    rgba(255, 255, 255, 0.78 * fade),
                    is_rtl,
                );
            }
            dc.PopLayer();
        }
    }
}

unsafe fn draw_transport_buttons(
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx_scale: f32,
    sc: f32,
    center_x: f32,
    y: f32,
    playing: bool,
    fade: f32,
    interactive: bool,
) {
    let base_tx = notch_base_tx(app, cx_scale, sc);
    let btns = [
        (center_x - 52.0, 0u8, UiAction::MediaPrev),
        (center_x - 17.0, 1u8, UiAction::MediaPlayPause),
        (center_x + 22.0, 2u8, UiAction::MediaNext),
    ];
    for (bx, kind, act) in btns {
        let primary = kind == 1;
        let bw = if primary { 34.0 } else { 30.0 };
        let bh = if primary { 34.0 } else { 30.0 };
        let by = if primary { y } else { y + 2.0 };
        let ic_x = bx + bw * 0.5;
        let ic_y = by + bh * 0.5;

        let id = action_control_id(&act);
        let (hov, prs) = app.control_anim(id);
        let (mx, my) = button_magnetic_offset(app, cx_scale, sc, bx, by, bw, bh, hov);
        let t_scale = button_tactile_scale(hov, prs) * if primary { 1.18 } else { 1.0 };

        if hov > 0.02 {
            paint_radial_glow(dc, ic_x + mx, ic_y + my, 16.0, 16.0, rgba(255, 255, 255, 0.16 * hov * fade));
        }

        dc.SetTransform(&(scale_around_point(ic_x, ic_y, t_scale) * Matrix3x2::translation(mx, my) * base_tx));

        let fg = rgba(255, 255, 255, lerp(if primary { 0.94 } else { 0.84 }, 1.0, hov) * fade);

        match kind {
            0 => draw_vector_prev(dc, ic_x, ic_y, fg),
            1 => {
                if playing {
                    draw_vector_pause(dc, ic_x, ic_y, fg);
                } else {
                    draw_vector_play(dc, ic_x, ic_y, fg);
                }
            }
            _ => draw_vector_next(dc, ic_x, ic_y, fg),
        }
        if interactive {
            push_hit(app, cx_scale, sc, bx - 2.0, by - 2.0, bw + 4.0, bh + 4.0, act);
        }
    }
    dc.SetTransform(&base_tx);
}

// =================================================================================================
// Page 1: Frameless Shelf & Clipboard History
// =================================================================================================

unsafe fn draw_page_shelf(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    interactive: bool,
) {
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);
    let phone_open = app.phone_drop_server.is_some();
    let allow_hits = interactive && app.lightbox_target.is_none() && !phone_open;

    // Clean Apple Header: "Shelf" + iOS Liquid Segmented Control [Files | Clipboard] + quiet borderless Clear icon
    draw_text_aligned(
        dc,
        &gpu.styles.title,
        "Shelf",
        rect(x + 6.0, y, x + 94.0, y + 26.0),
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let seg_w = 224.0;
    let seg_x = x + (w - seg_w) * 0.5;
    draw_ios_segmented_control_3(
        gpu,
        dc,
        app,
        cx,
        sc,
        rect(seg_x, y + 1.0, seg_x + seg_w, y + 25.0),
        app.seg_shelf_t.value,
        ("Files", UiAction::SetShelfMode(ShelfMode::Files)),
        ("Clipboard", UiAction::SetShelfMode(ShelfMode::Clipboard)),
        ("Phone", UiAction::SetShelfMode(ShelfMode::Phone)),
        fade,
        allow_hits,
    );

    let clr_id = action_control_id(&UiAction::PhoneGalleryRefresh);
    let (ch, cp) = app.control_anim(clr_id);
    let clr_cx = x + w - 18.0;
    let clr_cy = y + 13.0;
    if app.shelf_mode == ShelfMode::Phone {
        if ch > 0.03 {
            paint_radial_glow(dc, clr_cx, clr_cy, 12.0, 12.0, rgba(56, 189, 248, 0.24 * ch * fade));
        }
        let ref_col = rgba(125, 211, 252, lerp(0.60, 0.98, ch) * fade);
        let base_tx_hdr = notch_base_tx(app, cx, sc);
        dc.SetTransform(&(scale_around_point(clr_cx, clr_cy, button_tactile_scale(ch, cp)) * base_tx_hdr));
        if app.phone_gallery_loading {
            draw_mini_spinner(dc, clr_cx, clr_cy, 5.5, app.spinner_radians, ref_col);
        } else {
            draw_vector_refresh(dc, clr_cx, clr_cy, ref_col);
        }
        dc.SetTransform(&base_tx_hdr);
        if allow_hits {
            push_hit(app, cx, sc, clr_cx - 13.0, y, 26.0, 26.0, UiAction::PhoneGalleryRefresh);
        }
    } else if app.shelf_mode == ShelfMode::Files && !app.shelf.items.is_empty() {
        let clr_files_id = action_control_id(&UiAction::ShelfClear);
        let (cfh, cfp) = app.control_anim(clr_files_id);
        if cfh > 0.03 {
            paint_radial_glow(dc, clr_cx, clr_cy, 12.0, 12.0, rgba(248, 113, 113, 0.22 * cfh * fade));
        }
        let clr_col = if cfh > 0.1 {
            rgba(252, 165, 165, lerp(0.56, 0.96, cfh) * fade)
        } else {
            rgba(255, 255, 255, lerp(0.46, 0.88, cfh) * fade)
        };
        let base_tx_hdr = notch_base_tx(app, cx, sc);
        dc.SetTransform(&(scale_around_point(clr_cx, clr_cy, button_tactile_scale(cfh, cfp)) * base_tx_hdr));
        draw_vector_trash(dc, clr_cx, clr_cy, clr_col);
        dc.SetTransform(&base_tx_hdr);
        if allow_hits {
            push_hit(app, cx, sc, clr_cx - 13.0, y, 26.0, 26.0, UiAction::ShelfClear);
        }
    }

    // Sub-tab upward motion-blur entrance (Files / Clipboard / Phone)
    let sub_t = app.expanded_sub_trans_t.value.clamp(0.0, 1.0);
    let sub_dy = (1.0 - sub_t) * 14.0;
    let fade = if sub_t < 0.99 { fade * sub_t.powf(0.75) } else { fade };
    let base_tx = notch_base_tx(app, cx, sc) * Matrix3x2::translation(0.0, sub_dy * sc);

    // Frameless Scroll Region matching AI / Prayer / Studio (wheel outside switches tabs, inside scrolls list ONLY)
    let raw_body_y = y + 32.0;
    dc.PushAxisAlignedClip(&rect(x - 2.0, raw_body_y - 2.0, x + w + 2.0, y + h), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    dc.SetTransform(&base_tx);
    let mut body_y = raw_body_y;
    let body_full_h = (y + h - 2.0 - raw_body_y).max(60.0);

    // Spring-animated Split Drag-Drop Overlay when dragging files onto Shelf Files view:
    let drag_t = app.drag_overlay_t.value.clamp(0.0, 1.0);
    if app.shelf_mode == ShelfMode::Files && (app.drag_hover || drag_t > 0.02) {
        let gap = 12.0;
        let split_w = (w - 16.0 - gap) * 0.5;
        let left_r = rect(x + 8.0, raw_body_y + 4.0, x + 8.0 + split_w, raw_body_y + body_full_h - 4.0);
        let right_r = rect(left_r.right + gap, raw_body_y + 4.0, x + w - 8.0, raw_body_y + body_full_h - 4.0);
        if interactive && app.lightbox_target.is_none() && !phone_open && app.drag_hover {
            app.shelf_phone_drop_bounds_dip = Some(scale_bounds_dip(
                app.notch_top_y_dip,
                cx,
                sc,
                right_r.left,
                right_r.top,
                right_r.right,
                right_r.bottom,
            ));
        }
        let ov_fade = fade * drag_t;
        let ov_scale = lerp(0.92, 1.0, drag_t);
        let ov_cx = x + w * 0.5;
        let ov_cy = raw_body_y + body_full_h * 0.5;
        let ov_tx = scale_around_point(ov_cx, ov_cy, ov_scale) * base_tx;
        dc.SetTransform(&ov_tx);

        let lit_tray = !app.drag_over_phone_drop;
        let lit_phone = app.drag_over_phone_drop;
        let (lmx, lmy) = button_magnetic_offset(app, cx, sc, left_r.left, left_r.top, split_w, body_full_h - 8.0, if lit_tray && app.drag_hover { 0.85 } else { 0.0 });
        let (rmx, rmy) = button_magnetic_offset(app, cx, sc, right_r.left, right_r.top, split_w, body_full_h - 8.0, if lit_phone { 1.0 } else { 0.0 });
        let left_r_mag = rect(left_r.left + lmx, left_r.top + lmy, left_r.right + lmx, left_r.bottom + lmy);
        let right_r_mag = rect(right_r.left + rmx, right_r.top + rmy, right_r.right + rmx, right_r.bottom + rmy);

        fill_rounded(
            dc,
            left_r_mag,
            16.0,
            rgba(56, 189, 248, if lit_tray { 0.14 } else { 0.06 } * ov_fade),
        );
        let lcx = (left_r_mag.left + left_r_mag.right) * 0.5;
        let lcy = (left_r_mag.top + left_r_mag.bottom) * 0.5 - 12.0;
        dc.SetTransform(&(scale_around_point(lcx, lcy, 1.55) * ov_tx));
        draw_vector_folder(dc, lcx, lcy, rgba(186, 230, 253, if lit_tray { 0.98 } else { 0.72 } * ov_fade));
        dc.SetTransform(&ov_tx);
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            "Files Tray",
            rect(left_r_mag.left + 10.0, lcy + 18.0, left_r_mag.right - 10.0, lcy + 38.0),
            rgba(248, 250, 252, if lit_tray { 0.98 } else { 0.78 } * ov_fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Release to add",
            rect(left_r_mag.left + 10.0, lcy + 38.0, left_r_mag.right - 10.0, lcy + 56.0),
            rgba(148, 163, 184, 0.88 * ov_fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );

        let r_bg = if lit_phone {
            rgba(56, 189, 248, 0.28 * ov_fade)
        } else {
            rgba(56, 189, 248, 0.12 * ov_fade)
        };
        fill_rounded(dc, right_r_mag, 16.0, r_bg);
        let rcx = (right_r_mag.left + right_r_mag.right) * 0.5;
        let rcy = (right_r_mag.top + right_r_mag.bottom) * 0.5 - 12.0;
        dc.SetTransform(&(scale_around_point(rcx, rcy, 1.55) * ov_tx));
        draw_vector_phone(dc, rcx, rcy, rgba(125, 211, 252, if lit_phone { 1.0 } else { 0.85 } * ov_fade));
        dc.SetTransform(&ov_tx);
        let phone_title = if let Some(ref dev) = app.config.phone_drop.paired_device {
            format!("Send to {}", friendly_phone_display_name(&dev.phone_name))
        } else {
            "Send to Phone".to_string()
        };
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            &phone_title,
            rect(right_r_mag.left + 10.0, rcy + 18.0, right_r_mag.right - 10.0, rcy + 38.0),
            rgba(224, 242, 254, 0.98 * ov_fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            if lit_phone { "Release to transfer now" } else { "Wi-Fi + Tailscale beam" },
            rect(right_r_mag.left + 10.0, rcy + 38.0, right_r_mag.right - 10.0, rcy + 56.0),
            rgba(186, 230, 253, 0.86 * ov_fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );

        if app.drag_hover || drag_t > 0.45 {
            app.shelf_max_scroll = 0.0;
            app.shelf_scroll_bounds_dip = None;
            dc.SetTransform(&notch_base_tx(app, cx, sc));
            dc.PopAxisAlignedClip();
            return;
        }
        dc.SetTransform(&base_tx);
    }

    if app.shelf_mode == ShelfMode::Files || app.shelf_mode == ShelfMode::Phone {
        let drop_bar = rect(x + 8.0, body_y, x + w - 8.0, body_y + 24.0);
        if allow_hits && app.shelf_mode == ShelfMode::Files {
            app.shelf_phone_drop_bounds_dip = Some(scale_bounds_dip(
                app.notch_top_y_dip,
                cx,
                sc,
                drop_bar.left,
                drop_bar.top,
                drop_bar.right,
                drop_bar.bottom,
            ));
        }
        draw_vector_phone(dc, drop_bar.left + 12.0, body_y + 12.0, rgba(125, 211, 252, fade));

        let label = if let Some(ref dev) = app.config.phone_drop.paired_device {
            let route_tag = match app.phone_live_route {
                crate::widgets::phone_drop::PhoneConnectionRoute::LocalWifi => "Wi-Fi",
                crate::widgets::phone_drop::PhoneConnectionRoute::Tailscale => "Tailscale",
                _ => "Ready",
            };
            let bat_tag = app
                .phone_battery_pct
                .map(|b| {
                    if app.phone_charging {
                        format!(" · {b}% ⚡")
                    } else {
                        format!(" · {b}%")
                    }
                })
                .unwrap_or_default();
            format!("{} · {route_tag}{bat_tag}", friendly_phone_display_name(&dev.phone_name))
        } else {
            "Connect a Phone (Wi-Fi + Tailscale)".to_string()
        };
        let paired = app.config.phone_drop.paired_device.is_some();
        let text_right = if paired { drop_bar.right - 150.0 } else { drop_bar.right - 10.0 };
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            &label,
            rect(drop_bar.left + 24.0, drop_bar.top, text_right, drop_bar.bottom),
            rgba(203, 213, 225, 0.90 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        if allow_hits && !paired {
            push_hit(app, cx, sc, drop_bar.left, drop_bar.top, w - 16.0, 24.0, UiAction::ShelfPhoneOpenSettings);
        } else if paired {
            for (r_l, r_r, lbl, col, act) in [
                (drop_bar.right - 144.0, drop_bar.right - 90.0, "Camera", rgba(186, 230, 253, 0.96 * fade), UiAction::ShelfContinuityCamera),
                (drop_bar.right - 86.0, drop_bar.right - 45.0, "Ring", rgba(254, 240, 138, 0.96 * fade), UiAction::FindMyPhoneRing),
                (drop_bar.right - 41.0, drop_bar.right - 4.0, "Pair", rgba(226, 232, 240, 0.86 * fade), UiAction::ShelfPhoneOpenSettings),
            ] {
                let (bh, _) = app.control_anim(action_control_id(&act));
                let br = rect(r_l, drop_bar.top + 2.5, r_r, drop_bar.bottom - 2.5);
                if bh > 0.04 {
                    fill_rounded(dc, br, 9.5, rgba(255, 255, 255, 0.11 * bh * fade));
                }
                draw_text_aligned(dc, &gpu.styles.caption, lbl, br, col, DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if allow_hits {
                    push_hit(app, cx, sc, r_l, drop_bar.top, r_r - r_l, 24.0, act);
                }
            }
        }
        if let Ok(hl) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.06 * fade), None) {
            dc.DrawLine(
                Vector2::new(drop_bar.left, drop_bar.bottom + 2.0),
                Vector2::new(drop_bar.right, drop_bar.bottom + 2.0),
                &hl,
                0.75,
                None,
            );
        }
        body_y += 29.0;
    }

    let body_h = (y + h - 2.0 - body_y).max(60.0);
    let list_r = rect(x + 6.0, body_y, x + w - 6.0, body_y + body_h);
    if allow_hits && app.shelf_mode != ShelfMode::Clipboard {
        app.shelf_scroll_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            list_r.left,
            list_r.top,
            list_r.right,
            list_r.bottom,
        ));
    }

    let gx = list_r.left + 6.0;
    let gy = list_r.top + 6.0;
    let gw = (list_r.right - list_r.left - 14.0).max(160.0);
    let gh = (list_r.bottom - list_r.top - 12.0).max(40.0);

    match app.shelf_mode {
        ShelfMode::Files => {
            if app.shelf.items.is_empty() {
                app.shelf_max_scroll = 0.0;
                draw_text_aligned(
                    dc,
                    &gpu.styles.body,
                    "Drop files onto Nens for Files Tray or instant Phone beam.",
                    rect(gx + 16.0, gy, gx + gw - 16.0, gy + gh),
                    rgba(255, 255, 255, 0.44 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                );
                dc.SetTransform(&notch_base_tx(app, cx, sc));
                dc.PopAxisAlignedClip();
                return;
            }

            let cols = 4;
            let gap = 8.0;
            let card_w = (gw - gap * (cols as f32 - 1.0)) / cols as f32;
            let card_h = 84.0;

            let paths_snapshot: Vec<_> = app
                .shelf
                .items
                .iter()
                .map(|i| (i.path.clone(), i.name.clone(), i.ext.clone(), i.pinned))
                .collect();

            let total_rows = paths_snapshot.len().div_ceil(cols);
            let total_h = total_rows as f32 * (card_h + 6.0);
            app.shelf_max_scroll = (total_h - gh).max(0.0);
            app.shelf_scroll = app.shelf_scroll.clamp(0.0, app.shelf_max_scroll);

            let drop_pop = app.shelf_drop_bounce_t.value.clamp(0.72, 1.15);
            let clip_box = rect(list_r.left - 2.0, list_r.top, list_r.right + 2.0, list_r.bottom);
            dc.PushAxisAlignedClip(&clip_box, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            for (idx, (path, name, ext, item_pinned)) in paths_snapshot.into_iter().enumerate() {
                let row = idx / cols;
                let col = idx % cols;
                let cx_c = gx + col as f32 * (card_w + gap);
                let cy_c = gy + row as f32 * (card_h + 6.0) - app.shelf_scroll - app.shelf_scroll_overscroll;
                if cy_c + card_h < list_r.top || cy_c > list_r.bottom {
                    continue;
                }

                let card_key = idx as u64 + 1;
                if allow_hits {
                    let (dl, dt, dr, db) = scale_bounds_dip(app.notch_top_y_dip, cx, sc, cx_c, cy_c, cx_c + card_w, cy_c + card_h);
                    app.shelf_card_bounds_dip.push((card_key, dl, dt, dr, db));
                }

                let hov = app.shelf_card_hover(card_key).clamp(0.0, 1.0);
                let is_sel = app.selected_shelf_idx == Some(idx);
                let pop_s = if idx == 0 { drop_pop } else { 1.0 };
                let lift_tx = scale_around_point(cx_c + card_w * 0.5, cy_c + card_h * 0.5, lerp(1.0, 1.022, hov) * pop_s) * base_tx;
                dc.SetTransform(&lift_tx);

                let cr = rect(cx_c, cy_c, cx_c + card_w, cy_c + card_h);
                if is_sel || hov > 0.02 {
                    fill_rounded(
                        dc,
                        cr,
                        14.0,
                        if is_sel {
                            rgba_f(acc_r, acc_g, acc_b, 0.16 * fade)
                        } else {
                            rgba(18, 18, 20, hov * fade)
                        },
                    );
                }

                let icon_sz = 40.0;
                let icon_x = cx_c + (card_w - icon_sz) * 0.5;
                let icon_y = cy_c + 7.0;
                let thumb_r = rect(icon_x, icon_y, icon_x + icon_sz, icon_y + icon_sz);
                if let Some(thumb) = gpu.get_or_load_shelf_thumb(&path, &ext) {
                    draw_rounded_bitmap(dc, &thumb, thumb_r, 8.0, fade);
                } else if let Some(bmp) = gpu.get_or_load_file_icon(&path) {
                    draw_fitted_bitmap(dc, &bmp, thumb_r, 4.0, fade, false);
                } else {
                    draw_vector_folder(dc, icon_x + icon_sz * 0.5, icon_y + icon_sz * 0.5, rgba(255, 255, 255, 0.72 * fade));
                }

                // Neat 2-line centered filename below the large icon
                let lbl_bot = if hov > 0.25 { cy_c + card_h - 19.0 } else { cy_c + card_h - 4.0 };
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    &name,
                    rect(cx_c + 4.0, icon_y + icon_sz + 3.0, cx_c + card_w - 4.0, lbl_bot),
                    rgba(255, 255, 255, lerp(0.86, 0.98, hov) * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                );

                if allow_hits {
                    let hit_h = if hov > 0.30 { card_h - 20.0 } else { card_h };
                    push_hit_special_dblclick(
                        app,
                        cx,
                        sc,
                        cx_c,
                        cy_c,
                        card_w,
                        hit_h,
                        UiAction::ShelfSelect(idx),
                        UiAction::LightboxOpenShelf(idx),
                        Some(idx),
                    );
                }

                if item_pinned && hov <= 0.04 {
                    draw_vector_pin(
                        dc,
                        cx_c + 11.0,
                        cy_c + 11.0,
                        true,
                        rgba_f(acc_r, acc_g, acc_b, 0.90 * fade),
                    );
                }

                if hov > 0.04 {
                    let tray_a = hov * fade;
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        cx_c + 11.0,
                        cy_c + 11.0,
                        ShelfHoverIcon::Pin(item_pinned),
                        UiAction::ShelfTogglePin(idx),
                        item_pinned,
                        (acc_r, acc_g, acc_b),
                        tray_a,
                        allow_hits && hov > 0.28,
                    );
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        cx_c + card_w - 11.0,
                        cy_c + 11.0,
                        ShelfHoverIcon::Close,
                        UiAction::ShelfRemove(idx),
                        false,
                        (acc_r, acc_g, acc_b),
                        tray_a,
                        allow_hits && hov > 0.28,
                    );
                    let icy = cy_c + card_h - 11.0;
                    let step_x = (card_w - 14.0) / 5.0;
                    let base_ix = cx_c + 7.0 + step_x * 0.5;
                    let icons = [
                        (base_ix, ShelfHoverIcon::Zoom, UiAction::LightboxOpenShelf(idx), false),
                        (base_ix + step_x, ShelfHoverIcon::Transform, UiAction::ShelfOpenTransform(idx), true),
                        (base_ix + step_x * 2.0, ShelfHoverIcon::Phone, UiAction::ShelfSharePhone(idx), true),
                        (base_ix + step_x * 3.0, ShelfHoverIcon::Ai, UiAction::ShelfSendToAi(idx), true),
                        (base_ix + step_x * 4.0, ShelfHoverIcon::Folder, UiAction::ShelfReveal(idx), false),
                    ];
                    for (ix, kind, act, accent_tint) in icons {
                        draw_shelf_borderless_icon(
                            dc,
                            app,
                            cx,
                            sc,
                            ix,
                            icy,
                            kind,
                            act,
                            accent_tint,
                            (acc_r, acc_g, acc_b),
                            tray_a,
                            allow_hits && hov > 0.28,
                        );
                    }
                }
                dc.SetTransform(&base_tx);
            }
            dc.PopAxisAlignedClip();

            // Instant Phone File Drop QR + Native Windows Share & Bluetooth Overlay
            if let Some(srv) = &app.phone_drop_server {
                let ov_r = rect(list_r.left + 8.0, list_r.top + 6.0, list_r.right - 8.0, list_r.bottom - 6.0);
                fill_rounded(dc, ov_r, 14.0, rgba(20, 20, 24, 0.98 * fade));

                // ISO-18004 compliant QR code inside pure-white background with exact 4-module Quiet Zone
                let qr_box_sz = (ov_r.bottom - ov_r.top - 18.0).clamp(90.0, 134.0);
                let qr_x = ov_r.left + 12.0;
                let qr_y = ov_r.top + (ov_r.bottom - ov_r.top - qr_box_sz) * 0.5;
                let qr_outer = rect(qr_x, qr_y, qr_x + qr_box_sz, qr_y + qr_box_sz);
                fill_rounded(dc, qr_outer, 9.0, rgba(255, 255, 255, fade));
                let n = srv.qr_matrix.len().max(1);
                let cell = (qr_box_sz / (n as f32 + 8.0)).max(1.4);
                let qr_draw_w = cell * n as f32;
                let pad_x = qr_x + (qr_box_sz - qr_draw_w) * 0.5;
                let pad_y = qr_y + (qr_box_sz - qr_draw_w) * 0.5;
                if let Ok(dark_br) = dc.CreateSolidColorBrush(&rgba(0, 0, 0, fade), None) {
                    for (r_i, row) in srv.qr_matrix.iter().enumerate() {
                        for (c_i, &bit) in row.iter().enumerate() {
                            if bit {
                                let mx = pad_x + c_i as f32 * cell;
                                let my = pad_y + r_i as f32 * cell;
                                dc.FillRectangle(&rect(mx, my, mx + cell + 0.25, my + cell + 0.25), &dark_br);
                            }
                        }
                    }
                }

                // Right column: file info + LAN URL + Windows Share + Bluetooth + Close
                let tx = qr_x + qr_box_sz + 16.0;
                let tr = ov_r.right - 14.0;
                draw_text_aligned(dc, &gpu.styles.bold, "Instant Phone Drop (LAN QR & Share)", rect(tx, qr_y, tr - 26.0, qr_y + 20.0), rgba(255, 255, 255, 0.97 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &gpu.styles.small, &format!("Sharing: {}", srv.file_name), rect(tx, qr_y + 21.0, tr, qr_y + 39.0), rgba_f(acc_r, acc_g, acc_b, 0.95 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let hint = if srv.url.contains("127.0.0.1") {
                    "No LAN IP detected — use Windows Share / Bluetooth or connect same Wi-Fi:"
                } else {
                    "Scan QR from phone (same Wi-Fi) to download or upload into Shelf:"
                };
                draw_text_aligned(dc, &gpu.styles.caption, hint, rect(tx, qr_y + 40.0, tr, qr_y + 68.0), rgba(255, 255, 255, 0.62 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, false);
                draw_text_tabular(gpu, dc, &gpu.styles.caption, &srv.url, rect(tx, qr_y + 68.0, tr, qr_y + 86.0), rgba(255, 255, 255, 0.90 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);

                let btn_y = (qr_y + qr_box_sz - 24.0).max(qr_y + 90.0);
                let sel_idx = app.selected_shelf_idx.unwrap_or(0);
                let ws_w = 108.0_f32;
                let bt_w = 88.0_f32;
                let ws_r = rect(tx, btn_y, (tx + ws_w).min(tr - bt_w - 66.0), btn_y + 24.0);
                let ws_act = UiAction::ShelfWindowsShare(sel_idx);
                let (wsh, _) = app.control_anim(action_control_id(&ws_act));
                fill_rounded(dc, ws_r, 8.0, rgba_f(acc_r, acc_g, acc_b, lerp(0.24, 0.42, wsh) * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Windows Share", ws_r, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if interactive {
                    push_hit(app, cx, sc, ws_r.left, ws_r.top, ws_r.right - ws_r.left, 24.0, ws_act);
                }

                let bt_x = ws_r.right + 6.0;
                let bt_r = rect(bt_x, btn_y, (bt_x + bt_w).min(tr - 62.0), btn_y + 24.0);
                let bt_act = UiAction::ShelfBluetoothSend(sel_idx);
                let (bth, _) = app.control_anim(action_control_id(&bt_act));
                fill_rounded(dc, bt_r, 8.0, rgba(255, 255, 255, lerp(0.11, 0.22, bth) * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Bluetooth", bt_r, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if interactive {
                    push_hit(app, cx, sc, bt_r.left, bt_r.top, bt_r.right - bt_r.left, 24.0, bt_act);
                }

                let cl_r = rect(tr - 54.0, btn_y, tr, btn_y + 24.0);
                fill_rounded(dc, cl_r, 8.0, rgba(255, 255, 255, 0.14 * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Close", cl_r, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if interactive {
                    push_hit(app, cx, sc, cl_r.left, cl_r.top, 54.0, 24.0, UiAction::ShelfClosePhoneShare);
                }
            }
        }
        ShelfMode::Clipboard => {
            app.shelf_max_scroll = 0.0;
            let top_bar_h = 26.0;
            let clear_w = 132.0;
            let search_w = (gw - clear_w - 8.0).max(110.0);
            let search_r = rect(gx, list_r.top + 2.0, gx + search_w, list_r.top + top_bar_h);
            let search_focused = app.focused_field == FocusedField::ClipSearch;
            fill_rounded(
                dc,
                search_r,
                12.0,
                if search_focused { rgba(28, 28, 34, fade) } else { rgba(18, 18, 20, fade) },
            );
            let has_q = !app.clip_search_query.is_empty();
            let s_txt = if has_q {
                app.clip_search_query.as_str()
            } else {
                "Search clipboard..."
            };
            let s_rtl = has_q && contains_arabic_rtl(&app.clip_search_query);
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                s_txt,
                rect(search_r.left + 10.0, search_r.top, search_r.right - if has_q { 22.0 } else { 8.0 }, search_r.bottom),
                rgba(255, 255, 255, if has_q { 0.94 } else { 0.44 } * fade),
                if s_rtl { DWRITE_TEXT_ALIGNMENT_TRAILING } else { DWRITE_TEXT_ALIGNMENT_LEADING },
                true,
            );
            if allow_hits {
                push_hit(app, cx, sc, search_r.left, search_r.top, search_w - if has_q { 20.0 } else { 0.0 }, top_bar_h - 2.0, UiAction::ClipFocusSearch);
                if has_q {
                    let cx_r = rect(search_r.right - 20.0, search_r.top + 2.0, search_r.right - 2.0, search_r.bottom - 2.0);
                    draw_text_aligned(dc, &gpu.styles.caption, "×", cx_r, rgba(255, 255, 255, 0.78 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    push_hit(app, cx, sc, cx_r.left, cx_r.top, 18.0, 20.0, UiAction::ClipClearSearch);
                }
            }

            let clr_r = rect(gx + gw - clear_w, list_r.top + 2.0, gx + gw, list_r.top + top_bar_h);
            let (clrh, _) = app.control_anim(action_control_id(&UiAction::ShelfClear));
            if clrh > 0.04 {
                fill_rounded(dc, clr_r, 12.0, rgba(244, 63, 94, 0.16 * clrh * fade));
            }
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Clear Clipboard History",
                clr_r,
                rgba(252, 165, 165, lerp(0.55, 0.96, clrh) * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if allow_hits && !app.clipboard_history.items.is_empty() {
                push_hit(app, cx, sc, clr_r.left, clr_r.top, clear_w, top_bar_h - 2.0, UiAction::ShelfClear);
            }

            let strip_top = list_r.top + top_bar_h + 6.0;
            let strip_bot = list_r.bottom - 4.0;
            let card_h = (strip_bot - strip_top).max(64.0);
            let q_lower = app.clip_search_query.trim().to_ascii_lowercase();
            let items: Vec<_> = app
                .clipboard_history
                .items
                .iter()
                .filter(|item| {
                    if q_lower.is_empty() {
                        return true;
                    }
                    item.preview.to_ascii_lowercase().contains(&q_lower)
                        || item
                            .url_meta
                            .as_ref()
                            .map(|m| {
                                m.title.to_ascii_lowercase().contains(&q_lower)
                                    || m.domain.to_ascii_lowercase().contains(&q_lower)
                            })
                            .unwrap_or(false)
                })
                .cloned()
                .collect();

            if allow_hits {
                app.shelf_scroll_bounds_dip = Some(scale_bounds_dip(
                    app.notch_top_y_dip,
                    cx,
                    sc,
                    gx,
                    strip_top,
                    gx + gw,
                    strip_bot,
                ));
            }

            if items.is_empty() {
                app.clip_max_scroll_x = 0.0;
                let empty_msg = if app.clipboard_history.items.is_empty() {
                    "Clipboard history is empty — copied text, links, or screenshots appear here automatically."
                } else {
                    "No clipboard items match your search."
                };
                draw_text_aligned(
                    dc,
                    &gpu.styles.body,
                    empty_msg,
                    rect(gx + 10.0, strip_top, gx + gw - 10.0, strip_bot),
                    rgba(255, 255, 255, 0.44 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                );
                dc.SetTransform(&notch_base_tx(app, cx, sc));
                dc.PopAxisAlignedClip();
                return;
            }

            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let card_w = 176.0_f32;
            let gap = 10.0_f32;
            let total_w = items.len() as f32 * (card_w + gap) - gap;
            app.clip_max_scroll_x = (total_w - gw).max(0.0);
            app.clip_scroll_x = app.clip_scroll_x.clamp(0.0, app.clip_max_scroll_x);

            let clip_box = rect(gx - 2.0, strip_top - 2.0, gx + gw + 2.0, strip_bot + 2.0);
            dc.PushAxisAlignedClip(&clip_box, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            for (idx, item) in items.iter().enumerate() {
                let cx_c = gx + idx as f32 * (card_w + gap) - app.clip_scroll_x;
                let cy_c = strip_top;
                if cx_c + card_w < gx - 8.0 || cx_c > gx + gw + 8.0 {
                    continue;
                }

                let card_key = 0x8000_0000_0000_0000u64 | item.id;
                if allow_hits {
                    let (dl, dt, dr, db) = scale_bounds_dip(app.notch_top_y_dip, cx, sc, cx_c, cy_c, cx_c + card_w, cy_c + card_h);
                    app.shelf_card_bounds_dip.push((card_key, dl, dt, dr, db));
                }

                let hov = app.shelf_card_hover(card_key).clamp(0.0, 1.0);
                let is_sel = app.selected_clip_id == Some(item.id);
                let rest_id = action_control_id(&UiAction::ClipRestore(item.id));
                let (rh, _) = app.control_anim(rest_id);
                let lift_tx = scale_around_point(cx_c + card_w * 0.5, cy_c + card_h * 0.5, lerp(1.0, 1.018, hov)) * base_tx;
                dc.SetTransform(&lift_tx);

                let cr = rect(cx_c, cy_c, cx_c + card_w, cy_c + card_h);
                let fill_col = if is_sel {
                    rgba_f(acc_r, acc_g, acc_b, lerp(0.20, 0.28, hov.max(rh)) * fade)
                } else if item.pinned {
                    rgba_f(acc_r, acc_g, acc_b, lerp(0.11, 0.17, hov.max(rh)) * fade)
                } else {
                    rgba(18 + (8.0 * hov.max(rh)) as u8, 18 + (8.0 * hov.max(rh)) as u8, 20 + (10.0 * hov.max(rh)) as u8, fade)
                };
                fill_rounded(dc, cr, 14.0, fill_col);

                let smart = item.smart_kind();
                let is_img = matches!(&item.payload, ClipboardPayload::Image(_));

                // Top metadata bar inside card: Smart tag + relative timestamp
                let tag_lbl = if item.pinned {
                    "PIN"
                } else if is_img {
                    "IMG"
                } else {
                    match &smart {
                        SmartClipKind::Color { .. } => "COLOR",
                        SmartClipKind::MathResult { .. } => "MATH",
                        SmartClipKind::Url { .. } => "LINK",
                        SmartClipKind::CodeJson { lang, .. } => lang,
                        SmartClipKind::FilePath { .. } => "PATH",
                        SmartClipKind::Plain => "TEXT",
                    }
                };
                let rel_time = item.relative_time_label(now_secs);
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    tag_lbl,
                    rect(cx_c + 10.0, cy_c + 6.0, cx_c + 68.0, cy_c + 20.0),
                    if item.pinned { rgba_f(acc_r, acc_g, acc_b, 0.94 * fade) } else { rgba(255, 255, 255, 0.52 * fade) },
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    &rel_time,
                    rect(cx_c + 68.0, cy_c + 6.0, cx_c + card_w - 10.0, cy_c + 20.0),
                    rgba(255, 255, 255, 0.40 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );

                let body_top = cy_c + 22.0;
                let body_bot = cy_c + card_h - 24.0;
                match &item.payload {
                    ClipboardPayload::Image(img) => {
                        let tr = rect(cx_c + 10.0, body_top + 1.0, cx_c + card_w - 10.0, body_bot);
                        if let Some(bmp) = gpu.get_or_load_clipboard_thumb(item.id, &img.bytes) {
                            draw_fitted_bitmap(dc, &bmp, tr, 8.0, fade, false);
                        } else {
                            fill_rounded(dc, tr, 8.0, rgba(255, 255, 255, 0.08 * fade));
                        }
                    }
                    ClipboardPayload::Text(_) => {
                        if let SmartClipKind::Color { rgb, .. } = &smart {
                            let sw_r = rect(cx_c + 10.0, body_top + 4.0, cx_c + 34.0, body_top + 28.0);
                            fill_rounded(dc, sw_r, 8.0, rgba(rgb[0], rgb[1], rgb[2], fade));
                            draw_text_aligned(
                                dc,
                                &gpu.styles.small,
                                &item.preview,
                                rect(cx_c + 40.0, body_top + 2.0, cx_c + card_w - 10.0, body_bot),
                                rgba(255, 255, 255, 0.92 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                false,
                            );
                        } else if matches!(smart, SmartClipKind::Url { .. }) {
                            let mut txt_l = cx_c + 10.0;
                            if let Some(meta) = &item.url_meta {
                                if let Some(fav_bytes) = &meta.favicon_bytes {
                                    if let Some(fbmp) = gpu.get_or_load_attachment_thumb(item.id ^ 0xFA01_0000, fav_bytes) {
                                        draw_rounded_bitmap(dc, &fbmp, rect(cx_c + 10.0, body_top + 3.0, cx_c + 26.0, body_top + 19.0), 4.0, fade);
                                        txt_l = cx_c + 31.0;
                                    }
                                }
                                let title_str = if !meta.title.trim().is_empty() {
                                    meta.title.as_str()
                                } else {
                                    item.preview.as_str()
                                };
                                draw_text_aligned(
                                    dc,
                                    &gpu.styles.small,
                                    title_str,
                                    rect(txt_l, body_top + 1.0, cx_c + card_w - 10.0, body_bot - 14.0),
                                    rgba(255, 255, 255, 0.94 * fade),
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    false,
                                );
                                draw_text_aligned(
                                    dc,
                                    &gpu.styles.caption,
                                    &meta.domain,
                                    rect(cx_c + 10.0, body_bot - 14.0, cx_c + card_w - 10.0, body_bot),
                                    rgba(147, 197, 253, 0.78 * fade),
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    true,
                                );
                            } else {
                                draw_text_aligned(
                                    dc,
                                    &gpu.styles.small,
                                    &item.preview,
                                    rect(cx_c + 10.0, body_top + 1.0, cx_c + card_w - 10.0, body_bot),
                                    rgba(255, 255, 255, 0.92 * fade),
                                    DWRITE_TEXT_ALIGNMENT_LEADING,
                                    false,
                                );
                            }
                        } else {
                            let rtl = contains_arabic_rtl(&item.preview);
                            draw_wrapped_text_rtl(
                                dc,
                                &gpu.styles.small,
                                &item.preview,
                                rect(cx_c + 10.0, body_top + 1.0, cx_c + card_w - 10.0, body_bot),
                                rgba(255, 255, 255, 0.92 * fade),
                                rtl,
                            );
                        }
                    }
                }

                // Primary left action pill stays visible & clickable at all times (rest AND hover):
                // Open (URLs), Preview (Images/Text), or Smart action chip.
                let left_action: (&str, D2D1_COLOR_F, UiAction) = if is_img {
                    ("Preview", rgba(147, 197, 253, 0.95 * fade), UiAction::LightboxOpenClip(item.id))
                } else {
                    match &smart {
                        SmartClipKind::Url { .. } => (
                            "Open Link",
                            rgba(147, 197, 253, 0.96 * fade),
                            UiAction::ClipSmartAction(item.id),
                        ),
                        SmartClipKind::Color { .. } => (
                            "Convert",
                            rgba(196, 181, 253, 0.95 * fade),
                            UiAction::ClipSmartAction(item.id),
                        ),
                        SmartClipKind::MathResult { result, .. } => {
                            let _ = result;
                            (
                                "Copy =",
                                rgba(110, 231, 183, 0.96 * fade),
                                UiAction::ClipSmartAction(item.id),
                            )
                        }
                        SmartClipKind::CodeJson { pretty_json, .. } => (
                            if pretty_json.is_some() { "Format" } else { "Preview" },
                            rgba(253, 224, 71, 0.94 * fade),
                            if pretty_json.is_some() {
                                UiAction::ClipSmartAction(item.id)
                            } else {
                                UiAction::LightboxOpenClip(item.id)
                            },
                        ),
                        SmartClipKind::FilePath { .. } => (
                            "Reveal",
                            rgba(165, 180, 252, 0.95 * fade),
                            UiAction::ClipSmartAction(item.id),
                        ),
                        SmartClipKind::Plain => (
                            "Preview",
                            rgba(226, 232, 240, 0.88 * fade),
                            UiAction::LightboxOpenClip(item.id),
                        ),
                    }
                };
                let (chip_txt, chip_col, chip_act) = left_action;
                let cw = (chip_txt.chars().count() as f32 * 5.6 + 12.0).clamp(44.0, 72.0);
                let ch_r = rect(cx_c + 8.0, cy_c + card_h - 21.0, cx_c + 8.0 + cw, cy_c + card_h - 5.0);
                let (chip_h, _) = app.control_anim(action_control_id(&chip_act));
                fill_rounded(
                    dc,
                    ch_r,
                    6.0,
                    rgba_f(chip_col.r, chip_col.g, chip_col.b, lerp(0.14, 0.28, chip_h) * fade),
                );
                draw_text_aligned(dc, &gpu.styles.caption, chip_txt, ch_r, chip_col, DWRITE_TEXT_ALIGNMENT_CENTER, true);

                let is_url_card = !is_img && matches!(smart, SmartClipKind::Url { .. });
                let handoff_act = UiAction::ClipOpenUrlOnPhone(item.id);
                let handoff_r = rect(ch_r.right + 5.0, ch_r.top, ch_r.right + 58.0, ch_r.bottom);
                if is_url_card && handoff_r.right <= cx_c + card_w - 64.0 {
                    let (hh, _) = app.control_anim(action_control_id(&handoff_act));
                    fill_rounded(
                        dc,
                        handoff_r,
                        6.0,
                        rgba(56, 189, 248, lerp(0.14, 0.28, hh) * fade),
                    );
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        "↗ Phone",
                        handoff_r,
                        rgba(125, 211, 252, 0.96 * fade),
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        true,
                    );
                }

                if allow_hits {
                    push_hit_dblclick(
                        app,
                        cx,
                        sc,
                        cx_c,
                        cy_c,
                        card_w,
                        (card_h - 24.0).max(32.0),
                        UiAction::ClipRestore(item.id),
                        UiAction::LightboxOpenClip(item.id),
                    );
                    if is_url_card {
                        push_hit(
                            app,
                            cx,
                            sc,
                            cx_c + 8.0,
                            body_bot - 15.0,
                            card_w - 16.0,
                            15.0,
                            UiAction::ClipSmartAction(item.id),
                        );
                        if handoff_r.right <= cx_c + card_w - 64.0 {
                            push_hit(app, cx, sc, handoff_r.left, handoff_r.top, 53.0, 16.0, handoff_act);
                        }
                    }
                    push_hit(app, cx, sc, ch_r.left, ch_r.top, cw, 16.0, chip_act);
                }

                // Bottom-right hover micro-icons: Pin, Copy, [OCR], Phone, Red Trash
                if hov > 0.04 {
                    let tray_a = hov * fade;
                    let icy = cy_c + card_h - 13.0;
                    let mut x_cursor = cx_c + card_w - 13.0;
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        x_cursor,
                        icy,
                        ShelfHoverIcon::Trash,
                        UiAction::ClipRemove(item.id),
                        false,
                        (0.98, 0.45, 0.45),
                        tray_a,
                        allow_hits && hov > 0.30,
                    );
                    x_cursor -= 17.5;
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        x_cursor,
                        icy,
                        ShelfHoverIcon::Phone,
                        UiAction::ClipSendToPhone(item.id),
                        true,
                        (acc_r, acc_g, acc_b),
                        tray_a,
                        allow_hits && hov > 0.30,
                    );
                    if is_img {
                        x_cursor -= 17.5;
                        draw_shelf_borderless_icon(
                            dc,
                            app,
                            cx,
                            sc,
                            x_cursor,
                            icy,
                            ShelfHoverIcon::Ocr,
                            UiAction::ClipOcrImage(item.id),
                            false,
                            (acc_r, acc_g, acc_b),
                            tray_a,
                            allow_hits && hov > 0.30,
                        );
                    } else {
                        x_cursor -= 17.5;
                        draw_shelf_borderless_icon(
                            dc,
                            app,
                            cx,
                            sc,
                            x_cursor,
                            icy,
                            ShelfHoverIcon::Translate,
                            UiAction::ClipTranslate(item.id),
                            true,
                            (acc_r, acc_g, acc_b),
                            tray_a,
                            allow_hits && hov > 0.30,
                        );
                    }
                    x_cursor -= 17.5;
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        x_cursor,
                        icy,
                        ShelfHoverIcon::Copy,
                        UiAction::ClipRestore(item.id),
                        false,
                        (acc_r, acc_g, acc_b),
                        tray_a,
                        allow_hits && hov > 0.30,
                    );
                    x_cursor -= 17.5;
                    draw_shelf_borderless_icon(
                        dc,
                        app,
                        cx,
                        sc,
                        x_cursor,
                        icy,
                        ShelfHoverIcon::Pin(item.pinned),
                        UiAction::ClipTogglePin(item.id),
                        item.pinned,
                        (acc_r, acc_g, acc_b),
                        tray_a,
                        allow_hits && hov > 0.30,
                    );
                }
                dc.SetTransform(&base_tx);
            }
            dc.PopAxisAlignedClip();
            if app.clip_max_scroll_x > 1.0 && gw > 40.0 {
                let thumb_w = (gw * (gw / (gw + app.clip_max_scroll_x))).clamp(28.0, gw);
                let tx = gx + (app.clip_scroll_x / app.clip_max_scroll_x) * (gw - thumb_w);
                fill_rounded(dc, rect(tx, strip_bot + 1.0, tx + thumb_w, strip_bot + 3.2), 1.1, rgba(255, 255, 255, 0.22 * fade));
            }
        }
        ShelfMode::Phone => {
            if app.config.phone_drop.paired_device.is_none() {
                app.shelf_max_scroll = 0.0;
                draw_text_aligned(
                    dc,
                    &gpu.styles.body,
                    "Pair your Android phone in Settings → Phone Drop to browse recent phone photos here.",
                    rect(gx + 16.0, gy + 18.0, gx + gw - 16.0, gy + gh - 34.0),
                    rgba(255, 255, 255, 0.56 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                );
                let btn_r = rect(cx - 80.0, gy + gh * 0.56, cx + 80.0, gy + gh * 0.56 + 26.0);
                fill_rounded(dc, btn_r, 13.0, rgba(56, 189, 248, 0.24 * fade));
                draw_text_aligned(dc, &gpu.styles.small, "Open Phone Drop Settings", btn_r, rgba(224, 242, 254, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if allow_hits {
                    push_hit(app, cx, sc, btn_r.left, btn_r.top, 160.0, 26.0, UiAction::ShelfPhoneOpenSettings);
                }
            } else if app.phone_gallery_loading && app.phone_gallery_items.is_empty() {
                app.shelf_max_scroll = 0.0;
                draw_mini_spinner(dc, cx, gy + gh * 0.42, 11.0, app.spinner_radians, rgba(56, 189, 248, fade));
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    "Loading recent photos from your phone...",
                    rect(gx + 16.0, gy + gh * 0.50, gx + gw - 16.0, gy + gh * 0.68),
                    rgba(255, 255, 255, 0.64 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
            } else if let Some(err) = app.phone_gallery_error.clone().filter(|_| app.phone_gallery_items.is_empty()) {
                app.shelf_max_scroll = 0.0;
                let msg = if app.phone_gallery_perm_missing {
                    "Grant Photos permission on your Android Nens Companion app to mirror recent gallery shots here."
                } else {
                    err.as_str()
                };
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    msg,
                    rect(gx + 16.0, gy + 14.0, gx + gw - 16.0, gy + gh - 38.0),
                    rgba(253, 186, 116, 0.88 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                );
                let rbtn = rect(cx - 56.0, gy + gh * 0.62, cx + 56.0, gy + gh * 0.62 + 24.0);
                fill_rounded(dc, rbtn, 12.0, rgba(255, 255, 255, 0.14 * fade));
                draw_text_aligned(dc, &gpu.styles.small, "Retry Sync", rbtn, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if allow_hits {
                    push_hit(app, cx, sc, rbtn.left, rbtn.top, 112.0, 24.0, UiAction::PhoneGalleryRefresh);
                }
            } else if app.phone_gallery_items.is_empty() {
                app.shelf_max_scroll = 0.0;
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    "No recent photos found on phone yet. Tap Refresh or snap a Camera → Shelf shot.",
                    rect(gx + 16.0, gy, gx + gw - 16.0, gy + gh),
                    rgba(255, 255, 255, 0.52 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    false,
                );
            } else {
                let items = app.phone_gallery_items.clone();
                let cols = 4;
                let gap = 8.0;
                let card_w = (gw - gap * (cols as f32 - 1.0)) / cols as f32;
                let card_h = (card_w * 0.82).clamp(62.0, 88.0);
                let total_rows = items.len().div_ceil(cols);
                let total_h = (total_rows as f32) * (card_h + gap) - gap;
                app.shelf_max_scroll = (total_h - gh).max(0.0);
                app.shelf_scroll = app.shelf_scroll.clamp(0.0, app.shelf_max_scroll);

                dc.PushAxisAlignedClip(&rect(list_r.left, list_r.top, list_r.right - 2.0, list_r.bottom), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                for (idx, item) in items.iter().enumerate() {
                    let row = idx / cols;
                    let col = idx % cols;
                    let cx_c = gx + col as f32 * (card_w + gap);
                    let cy_c = gy + row as f32 * (card_h + gap) - app.shelf_scroll - app.shelf_scroll_overscroll;
                    if cy_c + card_h < list_r.top || cy_c > list_r.bottom {
                        continue;
                    }
                    let card_key = 0x4000_0000_0000_0000u64 | item.id;
                    if allow_hits {
                        let (dl, dt, dr, db) = scale_bounds_dip(app.notch_top_y_dip, cx, sc, cx_c, cy_c, cx_c + card_w, cy_c + card_h);
                        app.shelf_card_bounds_dip.push((card_key, dl, dt, dr, db));
                    }
                    let hov = app.shelf_card_hover(card_key).clamp(0.0, 1.0);
                    let lift_tx = scale_around_point(cx_c + card_w * 0.5, cy_c + card_h * 0.5, lerp(1.0, 1.02, hov)) * base_tx;
                    dc.SetTransform(&lift_tx);

                    let cr = rect(cx_c, cy_c, cx_c + card_w, cy_c + card_h);
                    fill_rounded(dc, cr, 12.0, rgba(255, 255, 255, lerp(0.06, 0.13, hov) * fade));
                    if let Some(bmp) = gpu.get_or_load_phone_gallery_thumb(item.id, &item.thumb_bytes) {
                        draw_fitted_bitmap(dc, &bmp, cr, 12.0, fade, false);
                    }

                    if allow_hits {
                        push_hit_phone_photo_drag(
                            app,
                            cx,
                            sc,
                            cx_c,
                            cy_c,
                            card_w,
                            card_h,
                            UiAction::PhonePhotoQuickLook(item.id),
                            UiAction::PhonePhotoQuickLook(item.id),
                            item.id,
                        );
                    }

                    if hov > 0.08 {
                        let tray_a = fade * hov;
                        let strip_r = rect(cx_c + 4.0, cy_c + card_h - 24.0, cx_c + card_w - 4.0, cy_c + card_h - 4.0);
                        fill_rounded(dc, strip_r, 8.0, rgba(10, 12, 18, 0.82 * tray_a));
                        let bw = (strip_r.right - strip_r.left) / 3.0;
                        let icons = [
                            (strip_r.left + bw * 0.5, ShelfHoverIcon::Zoom, UiAction::PhonePhotoQuickLook(item.id), false),
                            (strip_r.left + bw * 1.5, ShelfHoverIcon::WinShare, UiAction::PhonePhotoDownloadCopy(item.id), true),
                            (strip_r.left + bw * 2.5, ShelfHoverIcon::Ai, UiAction::PhonePhotoSendToAi(item.id), true),
                        ];
                        for (ix, kind, act, accent_tint) in icons {
                            draw_shelf_borderless_icon(
                                dc,
                                app,
                                cx,
                                sc,
                                ix,
                                strip_r.top + 10.0,
                                kind,
                                act,
                                accent_tint,
                                (acc_r, acc_g, acc_b),
                                tray_a,
                                allow_hits && hov > 0.25,
                            );
                        }
                    }
                    dc.SetTransform(&base_tx);
                }
                dc.PopAxisAlignedClip();
            }
        }
    }

    // Subtle frameless scrollbar when list overflows
    if app.shelf_max_scroll > 1.0 && gh > 20.0 {
        let track_top = list_r.top + 8.0;
        let track_bot = list_r.bottom - 8.0;
        let track_h = (track_bot - track_top).max(16.0);
        let thumb_h = (track_h * (gh / (gh + app.shelf_max_scroll))).clamp(18.0, track_h);
        let ratio = (app.shelf_scroll / app.shelf_max_scroll).clamp(0.0, 1.0);
        let ty = track_top + ratio * (track_h - thumb_h);
        fill_rounded(dc, rect(list_r.right - 3.5, ty, list_r.right - 1.0, ty + thumb_h), 1.25, rgba(255, 255, 255, 0.24 * fade));
    }
    dc.SetTransform(&notch_base_tx(app, cx, sc));
    dc.PopAxisAlignedClip();
}

#[derive(Clone, Copy)]
enum ShelfHoverIcon {
    Zoom,
    Folder,
    #[allow(dead_code)]
    Qr,
    Phone,
    WinShare,
    Ai,
    #[allow(dead_code)]
    Open,
    Pin(bool),
    Close,
    Transform,
    Copy,
    Ocr,
    Translate,
    Trash,
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_shelf_borderless_icon(
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    ix: f32,
    iy: f32,
    kind: ShelfHoverIcon,
    act: UiAction,
    accent_tint: bool,
    accent_rgb: (f32, f32, f32),
    alpha: f32,
    push_interactive: bool,
) {
    let (bh, _bp) = app.control_anim(action_control_id(&act));
    if bh > 0.04 {
        let glow_c = if matches!(kind, ShelfHoverIcon::Trash) {
            rgba(244, 63, 94, 0.28 * bh * alpha)
        } else if accent_tint {
            rgba_f(accent_rgb.0, accent_rgb.1, accent_rgb.2, 0.24 * bh * alpha)
        } else {
            rgba(255, 255, 255, 0.16 * bh * alpha)
        };
        paint_radial_glow(dc, ix, iy, 12.0, 12.0, glow_c);
    }
    let ic_col = if matches!(kind, ShelfHoverIcon::Trash) {
        rgba(252, 165, 165, lerp(0.70, 1.0, bh) * alpha)
    } else if accent_tint {
        rgba_f(
            lerp(accent_rgb.0, 1.0, bh * 0.35),
            lerp(accent_rgb.1, 1.0, bh * 0.35),
            lerp(accent_rgb.2, 1.0, bh * 0.35),
            lerp(0.86, 1.0, bh) * alpha,
        )
    } else {
        rgba(255, 255, 255, lerp(0.68, 1.0, bh) * alpha)
    };
    match kind {
        ShelfHoverIcon::Zoom => draw_vector_zoom(dc, ix, iy, ic_col),
        ShelfHoverIcon::Folder => draw_vector_folder(dc, ix, iy, ic_col),
        ShelfHoverIcon::Qr => draw_vector_qr(dc, ix, iy, ic_col),
        ShelfHoverIcon::Phone => draw_vector_phone(dc, ix, iy, ic_col),
        ShelfHoverIcon::WinShare => draw_vector_win_share(dc, ix, iy, ic_col),
        ShelfHoverIcon::Ai => draw_vector_sparkle(dc, ix, iy, ic_col),
        ShelfHoverIcon::Open => draw_vector_ext_open(dc, ix, iy, ic_col),
        ShelfHoverIcon::Pin(pinned) => draw_vector_pin(dc, ix, iy, pinned, ic_col),
        ShelfHoverIcon::Close => draw_vector_close_x(dc, ix, iy, ic_col),
        ShelfHoverIcon::Transform => draw_vector_wand(dc, ix, iy, ic_col),
        ShelfHoverIcon::Copy => draw_vector_copy(dc, ix, iy, ic_col),
        ShelfHoverIcon::Ocr => draw_vector_ocr(dc, ix, iy, ic_col),
        ShelfHoverIcon::Translate => draw_vector_translate(dc, ix, iy, ic_col),
        ShelfHoverIcon::Trash => draw_vector_trash(dc, ix, iy, ic_col),
    }
    if push_interactive {
        push_hit(app, cx, sc, ix - 8.5, iy - 12.0, 17.0, 24.0, act);
    }
}

unsafe fn draw_vector_phone(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    stroke_rounded(dc, rect(cx - 3.6, cy - 5.4, cx + 3.6, cy + 5.4), 1.4, color, 1.35);
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy + 3.4), radiusX: 0.9, radiusY: 0.9 }, &b);
    }
}

unsafe fn draw_vector_win_share(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx, cy + 1.0), Vector2::new(cx, cy - 5.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 2.6, cy - 2.4), Vector2::new(cx, cy - 5.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 2.6, cy - 2.4), Vector2::new(cx, cy - 5.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 4.4, cy + 1.5), Vector2::new(cx - 4.4, cy + 4.8), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 4.4, cy + 4.8), Vector2::new(cx + 4.4, cy + 4.8), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 4.4, cy + 4.8), Vector2::new(cx + 4.4, cy + 1.5), &b, 1.35, None);
    }
}

unsafe fn draw_vector_folder(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    // Minimalist rounded folder silhouette for Reveal in Explorer
    fill_rounded(dc, rect(cx - 5.4, cy - 4.4, cx - 0.6, cy - 2.0), 1.0, color);
    stroke_rounded(dc, rect(cx - 5.4, cy - 2.6, cx + 5.4, cy + 4.4), 1.4, color, 1.3);
}

unsafe fn draw_vector_qr(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    stroke_rounded(dc, rect(cx - 5.2, cy - 5.2, cx - 1.0, cy - 1.0), 0.9, color, 1.2);
    stroke_rounded(dc, rect(cx + 1.0, cy - 5.2, cx + 5.2, cy - 1.0), 0.9, color, 1.2);
    stroke_rounded(dc, rect(cx - 5.2, cy + 1.0, cx - 1.0, cy + 5.2), 0.9, color, 1.2);
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.FillRectangle(&rect(cx + 1.2, cy + 1.2, cx + 3.0, cy + 3.0), &b);
        dc.FillRectangle(&rect(cx + 3.4, cy + 3.4, cx + 5.2, cy + 5.2), &b);
        dc.FillRectangle(&rect(cx + 1.2, cy + 3.6, cx + 2.8, cy + 5.2), &b);
    }
}

unsafe fn draw_vector_ext_open(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 4.0), Vector2::new(cx + 4.0, cy - 4.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 0.5, cy - 4.0), Vector2::new(cx + 4.0, cy - 4.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 4.0, cy - 4.0), Vector2::new(cx + 4.0, cy + 0.5), &b, 1.35, None);
    }
}

unsafe fn draw_vector_close_x(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx - 3.6, cy - 3.6), Vector2::new(cx + 3.6, cy + 3.6), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 3.6, cy - 3.6), Vector2::new(cx - 3.6, cy + 3.6), &b, 1.35, None);
    }
}

unsafe fn draw_vector_translate(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        // Minimal glyph suggesting language swap (top bar + stem + curved cross)
        dc.DrawLine(Vector2::new(cx - 4.8, cy - 3.0), Vector2::new(cx + 4.8, cy - 3.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx, cy - 5.2), Vector2::new(cx, cy - 3.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 2.8, cy - 2.6), Vector2::new(cx + 2.2, cy + 3.4), &b, 1.25, None);
        dc.DrawLine(Vector2::new(cx + 2.8, cy - 2.6), Vector2::new(cx - 2.8, cy + 4.0), &b, 1.25, None);
        dc.DrawLine(Vector2::new(cx + 1.5, cy + 4.4), Vector2::new(cx + 4.6, cy + 4.4), &b, 1.25, None);
    }
}

unsafe fn draw_fitted_bitmap(
    dc: &ID2D1DeviceContext,
    bmp: &ID2D1Bitmap,
    box_r: D2D_RECT_F,
    radius: f32,
    vis_a: f32,
    paper_bg: bool,
) {
    let sz = bmp.GetSize();
    let bw = sz.width.max(1.0);
    let bh = sz.height.max(1.0);
    let av_w = (box_r.right - box_r.left - 8.0).max(40.0);
    let av_h = (box_r.bottom - box_r.top - 8.0).max(40.0);
    let ratio = (av_w / bw).min(av_h / bh);
    let draw_w = bw * ratio;
    let draw_h = bh * ratio;
    let ix = box_r.left + 4.0 + (av_w - draw_w) * 0.5;
    let iy = box_r.top + 4.0 + (av_h - draw_h) * 0.5;
    let fit_r = rect(ix, iy, ix + draw_w, iy + draw_h);
    if paper_bg {
        fill_rounded(dc, fit_r, radius, rgba(248, 250, 252, 0.98 * vis_a));
    }
    draw_rounded_bitmap(dc, bmp, fit_r, radius, vis_a);
}

unsafe fn draw_media_transport_bar(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    active: bool,
    bar_r: D2D_RECT_F,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    vis_a: f32,
) {
    let playing = app.media_preview.playing;
    let pos = app.media_preview.position_secs;
    let dur = app.media_preview.duration_secs;
    let vol = app.media_preview.volume as f32;
    let muted = app.media_preview.muted;

    fill_rounded(dc, bar_r, 10.0, rgba(255, 255, 255, 0.055 * vis_a));
    let cy = (bar_r.top + bar_r.bottom) * 0.5;

    // Play/Pause
    let pp_r = rect(bar_r.left + 6.0, cy - 12.0, bar_r.left + 32.0, cy + 12.0);
    let (pph, _) = app.control_anim(action_control_id(&UiAction::LightboxPreviewPlayPause));
    fill_rounded(dc, pp_r, 8.0, rgba_f(acc_r, acc_g, acc_b, lerp(0.24, 0.42, pph) * vis_a));
    if playing {
        draw_vector_pause(dc, (pp_r.left + pp_r.right) * 0.5, cy, rgba(255, 255, 255, 0.96 * vis_a));
    } else {
        draw_vector_play(dc, (pp_r.left + pp_r.right) * 0.5, cy, rgba(255, 255, 255, 0.96 * vis_a));
    }
    if active {
        push_hit(app, cx, sc, pp_r.left, pp_r.top, 26.0, 24.0, UiAction::LightboxPreviewPlayPause);
    }

    // Stop button
    let st_r = rect(pp_r.right + 5.0, cy - 12.0, pp_r.right + 29.0, cy + 12.0);
    let (sth, _) = app.control_anim(action_control_id(&UiAction::LightboxPreviewStop));
    fill_rounded(dc, st_r, 8.0, rgba(255, 255, 255, lerp(0.08, 0.20, sth) * vis_a));
    let scx = (st_r.left + st_r.right) * 0.5;
    fill_rounded(dc, rect(scx - 4.0, cy - 4.0, scx + 4.0, cy + 4.0), 1.5, rgba(255, 255, 255, 0.90 * vis_a));
    if active {
        push_hit(app, cx, sc, st_r.left, st_r.top, 24.0, 24.0, UiAction::LightboxPreviewStop);
    }

    // Time Elapsed
    let t_cur = format_time_secs(pos);
    let t_tot = format_time_secs(dur);
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &t_cur,
        rect(st_r.right + 6.0, bar_r.top, st_r.right + 42.0, bar_r.bottom),
        rgba(255, 255, 255, 0.80 * vis_a),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    // Seekbar + Volume cluster
    let vol_bar_w = 46.0;
    let vol_end = bar_r.right - 10.0;
    let vol_start = vol_end - vol_bar_w;
    let mute_r = rect(vol_start - 26.0, cy - 11.0, vol_start - 4.0, cy + 11.0);
    let tot_l = mute_r.left - 40.0;
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &t_tot,
        rect(tot_l, bar_r.top, mute_r.left - 4.0, bar_r.bottom),
        rgba(255, 255, 255, 0.58 * vis_a),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    let seek_l = st_r.right + 46.0;
    let seek_r = (tot_l - 6.0).max(seek_l + 40.0);
    let seek_w = seek_r - seek_l;
    let ratio = if dur > 0.05 { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
    fill_rounded(dc, rect(seek_l, cy - 2.5, seek_r, cy + 2.5), 2.5, rgba(255, 255, 255, 0.16 * vis_a));
    if ratio > 0.005 {
        fill_rounded(dc, rect(seek_l, cy - 2.5, seek_l + seek_w * ratio, cy + 2.5), 2.5, rgba_f(acc_r, acc_g, acc_b, 0.95 * vis_a));
    }
    let knob_x = seek_l + seek_w * ratio;
    fill_rounded(dc, rect(knob_x - 4.5, cy - 4.5, knob_x + 4.5, cy + 4.5), 4.5, rgba(255, 255, 255, 0.96 * vis_a));
    if active {
        push_hit_preview_drag(app, cx, sc, seek_l - 3.0, bar_r.top + 2.0, seek_w + 6.0, bar_r.bottom - bar_r.top - 4.0, UiAction::LightboxPreviewSeekRatio(ratio), true);
    }

    // Mute toggle
    let (mh, _) = app.control_anim(action_control_id(&UiAction::LightboxPreviewToggleMute));
    if mh > 0.02 {
        fill_rounded(dc, mute_r, 7.0, rgba(255, 255, 255, 0.12 * mh * vis_a));
    }
    draw_vector_speaker(dc, (mute_r.left + mute_r.right) * 0.5 - 1.5, cy, muted, rgba(255, 255, 255, 0.88 * vis_a));
    if active {
        push_hit(app, cx, sc, mute_r.left, mute_r.top, 22.0, 22.0, UiAction::LightboxPreviewToggleMute);
    }

    // Volume slider
    let eff_v = if muted { 0.0 } else { vol.clamp(0.0, 1.0) };
    fill_rounded(dc, rect(vol_start, cy - 2.0, vol_end, cy + 2.0), 2.0, rgba(255, 255, 255, 0.16 * vis_a));
    if eff_v > 0.01 {
        fill_rounded(dc, rect(vol_start, cy - 2.0, vol_start + vol_bar_w * eff_v, cy + 2.0), 2.0, rgba(255, 255, 255, 0.90 * vis_a));
    }
    if active {
        push_hit_preview_drag(app, cx, sc, vol_start - 3.0, bar_r.top + 2.0, vol_bar_w + 6.0, bar_r.bottom - bar_r.top - 4.0, UiAction::LightboxPreviewVolRatio(eff_v), false);
    }
}

unsafe fn draw_scrolled_text_preview(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    text: &str,
    box_r: D2D_RECT_F,
    vis_a: f32,
) {
    let pad = 10.0;
    let text_w = (box_r.right - box_r.left - pad * 2.0 - 8.0).max(80.0);
    let vis_h = (box_r.bottom - box_r.top - pad * 2.0).max(40.0);
    let ar_count = text.chars().filter(|c| ('\u{0600}'..='\u{06FF}').contains(c)).count();
    let en_count = text.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let rtl = ar_count > 0 && ar_count >= en_count;
    let fmt = if rtl { &gpu.styles.body } else { &gpu.styles.mono };
    let total_h = measure_wrapped_height(gpu, fmt, text, text_w);
    app.lightbox_max_scroll = (total_h - vis_h).max(0.0);
    app.lightbox_scroll = app.lightbox_scroll.clamp(0.0, app.lightbox_max_scroll);

    let clip = rect(box_r.left + 4.0, box_r.top + 4.0, box_r.right - 4.0, box_r.bottom - 4.0);
    dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    let draw_r = rect(
        box_r.left + pad,
        box_r.top + pad - app.lightbox_scroll,
        box_r.left + pad + text_w,
        box_r.top + pad - app.lightbox_scroll + total_h + 24.0,
    );
    if rtl {
        draw_styled_layout_rtl(gpu, dc, fmt, text, &[], draw_r, rgba(240, 244, 250, 0.94 * vis_a), true);
    } else {
        draw_text_scrolled(dc, fmt, text, draw_r, rgba(232, 238, 248, 0.94 * vis_a));
    }
    dc.PopAxisAlignedClip();

    if app.lightbox_max_scroll > 1.0 && vis_h > 24.0 {
        let track_h = vis_h;
        let thumb_h = (track_h * (vis_h / total_h.max(vis_h))).clamp(18.0, track_h);
        let ty = box_r.top + pad + (app.lightbox_scroll / app.lightbox_max_scroll) * (track_h - thumb_h);
        fill_rounded(dc, rect(box_r.right - 6.5, ty, box_r.right - 3.0, ty + thumb_h), 1.5, rgba(255, 255, 255, 0.28 * vis_a));
    }
}

unsafe fn draw_lightbox_action_bar(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    active: bool,
    btn_y: f32,
    buttons: &[(&str, UiAction, bool)],
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    vis_a: f32,
) {
    if buttons.is_empty() {
        return;
    }
    let btn_w = 96.0;
    let btn_gap = 10.0;
    let total_bw = btn_w * buttons.len() as f32 + btn_gap * (buttons.len().saturating_sub(1)) as f32;
    let start_bx = cx - total_bw * 0.5;
    for (bi, (lbl, act, accented)) in buttons.iter().enumerate() {
        let bx = start_bx + bi as f32 * (btn_w + btn_gap);
        let br = rect(bx, btn_y, bx + btn_w, btn_y + 26.0);
        let (bh, _) = app.control_anim(action_control_id(act));
        let bg = if *accented {
            rgba_f(acc_r, acc_g, acc_b, lerp(0.32, 0.48, bh) * vis_a)
        } else {
            rgba(255, 255, 255, lerp(0.10, 0.22, bh) * vis_a)
        };
        fill_rounded(dc, br, 10.0, bg);
        draw_text_aligned(dc, &gpu.styles.small, lbl, br, rgba(255, 255, 255, 0.96 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if active {
            push_hit(app, cx, sc, bx, btn_y, btn_w, 26.0, act.clone());
        }
    }
}

unsafe fn draw_clipboard_lightbox(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    left: f32,
    pw: f32,
    ph: f32,
    fade: f32,
) {
    let Some(target) = app.lightbox_target.clone().or_else(|| app.last_lightbox_target.clone()) else {
        return;
    };
    let active = app.lightbox_target.is_some();
    let lb = app.lightbox_t.value.clamp(0.0, 1.0);
    let vis_a = fade * lb;
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);

    // Dim entire expanded notch backdrop cleanly
    fill_rounded(dc, rect(left, 0.0, left + pw, ph), 22.0, rgba(6, 8, 13, 0.84 * vis_a));
    if active {
        push_hit(app, cx, sc, left, 0.0, pw, ph, UiAction::LightboxClose);
    }

    let mx = left + 34.0;
    let my = 14.0;
    let mw = (pw - 68.0).max(280.0);
    let mh = (ph - 28.0).max(190.0);
    let zoom = lerp(0.93, 1.0, lb);
    dc.SetTransform(&(scale_around_point(cx, my + mh * 0.5, zoom) * notch_base_tx(app, cx, sc)));

    let mr = rect(mx, my, mx + mw, my + mh);
    fill_rounded(dc, rect(mx - 4.0, my + 4.0, mx + mw + 4.0, my + mh + 10.0), 18.0, rgba(0, 0, 0, 0.38 * vis_a));
    fill_rounded(dc, mr, 16.0, rgba(22, 22, 26, 0.98 * vis_a));
    if active {
        // Clicking modal interior shouldn't dismiss overlay
        let keep_act = match &target {
            LightboxTarget::Clipboard(id) => UiAction::ClipSelect(*id),
            LightboxTarget::Shelf(idx) => UiAction::ShelfSelect(*idx),
            LightboxTarget::PhonePhoto(_) => UiAction::ShelfScrollDelta(0.0),
        };
        push_hit(app, cx, sc, mx, my, mw, mh, keep_act);
    }

    let header_r = rect(mx + 14.0, my + 6.0, mx + mw - 42.0, my + 28.0);
    let close_r = rect(mx + mw - 34.0, my + 6.0, mx + mw - 10.0, my + 28.0);
    let (clh, _) = app.control_anim(action_control_id(&UiAction::LightboxClose));
    fill_rounded(dc, close_r, 8.0, rgba(255, 255, 255, lerp(0.08, 0.20, clh) * vis_a));
    draw_text_aligned(dc, &gpu.styles.bold, "×", close_r, rgba(255, 255, 255, 0.95 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    if active {
        push_hit(app, cx, sc, close_r.left, close_r.top, 24.0, 22.0, UiAction::LightboxClose);
    }

    let box_r = rect(mx + 14.0, my + 34.0, mx + mw - 14.0, my + mh - 46.0);
    fill_rounded(dc, box_r, 10.0, rgba(255, 255, 255, 0.03 * vis_a));
    let btn_y = my + mh - 38.0;

    match target {
        LightboxTarget::Clipboard(target_id) => {
            if let Some(entry) = app.clipboard_history.items.iter().find(|e| e.id == target_id).cloned() {
                match entry.payload {
                    ClipboardPayload::Image(img) => {
                        let info = format!("{}×{}  ·  {}  ·  Esc / Space to close", img.width, img.height, entry.time_label);
                        draw_text_aligned(dc, &gpu.styles.small, &info, header_r, rgba(255, 255, 255, 0.72 * vis_a), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                        if let Some(bmp) = gpu.get_or_load_clipboard_thumb(target_id, &img.bytes) {
                            draw_fitted_bitmap(dc, &bmp, box_r, 8.0, vis_a, false);
                        }
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Copy Image", UiAction::LightboxCopy, false),
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Save As...", UiAction::LightboxSaveAs, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                    ClipboardPayload::Text(txt) => {
                        let info = format!("Clipboard Text  ·  {} chars  ·  {}  ·  Esc / Space", txt.chars().count(), entry.time_label);
                        draw_text_aligned(dc, &gpu.styles.small, &info, header_r, rgba(255, 255, 255, 0.72 * vis_a), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                        draw_scrolled_text_preview(gpu, dc, app, &txt, box_r, vis_a);
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Copy Text", UiAction::LightboxCopy, false),
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                }
            }
        }
        LightboxTarget::Shelf(idx) => {
            if let Some(item) = app.shelf.items.get(idx).cloned() {
                let kind = classify_preview_path(&item.path);
                let title_hdr = format!("{}  ·  {}  ·  Esc / Space", item.name, item.formatted_size());
                draw_text_aligned(dc, &gpu.styles.small, &title_hdr, header_r, rgba(255, 255, 255, 0.74 * vis_a), DWRITE_TEXT_ALIGNMENT_LEADING, true);

                match kind {
                    PreviewKind::Image => {
                        if let Some(bmp) = gpu.get_or_load_lightbox_file_image(&item.path) {
                            draw_fitted_bitmap(dc, &bmp, box_r, 8.0, vis_a, false);
                        }
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Reveal", UiAction::LightboxSaveAs, false),
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Open App", UiAction::LightboxOpenExternal, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                    PreviewKind::Video => {
                        if active {
                            let rt = gpu.render_target();
                            app.media_preview.tick_and_sync_video(&rt);
                        }
                        let vid_r = rect(box_r.left, box_r.top, box_r.right, box_r.bottom - 48.0);
                        fill_rounded(dc, vid_r, 8.0, rgba(7, 9, 15, 0.95 * vis_a));
                        if let Some(err) = &app.media_preview.error {
                            draw_text_aligned(dc, &gpu.styles.small, err, vid_r, rgba(252, 165, 165, vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, false);
                        } else if let Some(frame) = &app.media_preview.d2d_frame {
                            draw_fitted_bitmap(dc, frame, vid_r, 6.0, vis_a, false);
                        } else {
                            draw_text_aligned(dc, &gpu.styles.small, "Preparing video frame...", vid_r, rgba(255, 255, 255, 0.62 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        }
                        let bar_r = rect(box_r.left + 4.0, box_r.bottom - 42.0, box_r.right - 4.0, box_r.bottom - 4.0);
                        draw_media_transport_bar(gpu, dc, app, cx, sc, active, bar_r, acc_r, acc_g, acc_b, vis_a);
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Open App", UiAction::LightboxOpenExternal, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                    PreviewKind::Audio => {
                        if active {
                            let rt = gpu.render_target();
                            app.media_preview.tick_and_sync_video(&rt);
                        }
                        let vis_r = rect(box_r.left, box_r.top, box_r.right, box_r.bottom - 48.0);
                        draw_text_aligned(
                            dc,
                            &gpu.styles.bold,
                            &item.name,
                            rect(vis_r.left + 16.0, vis_r.top + 14.0, vis_r.right - 16.0, vis_r.top + 38.0),
                            rgba(255, 255, 255, 0.94 * vis_a),
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                        // Animated minimalist audio visualizer bars
                        let bars = 26usize;
                        let bw = 5.0;
                        let bgap = 5.0;
                        let total_vw = bars as f32 * bw + (bars - 1) as f32 * bgap;
                        let vx0 = cx - total_vw * 0.5;
                        let vcy = (vis_r.top + 42.0 + vis_r.bottom) * 0.5;
                        let playing = app.media_preview.playing;
                        for bi in 0..bars {
                            let wave = if playing {
                                0.30 + 0.70 * ((app.phase_radians * 2.2 + bi as f64 * 0.55).sin() as f32 * 0.5 + 0.5)
                            } else {
                                0.16 + 0.10 * ((bi as f32 * 0.8).cos() * 0.5 + 0.5)
                            };
                            let bh = (wave * 56.0).clamp(6.0, 62.0);
                            let bx = vx0 + bi as f32 * (bw + bgap);
                            fill_rounded(
                                dc,
                                rect(bx, vcy - bh * 0.5, bx + bw, vcy + bh * 0.5),
                                2.5,
                                rgba_f(acc_r, acc_g, acc_b, if playing { 0.86 } else { 0.42 } * vis_a),
                            );
                        }
                        if let Some(err) = &app.media_preview.error {
                            draw_text_aligned(dc, &gpu.styles.caption, err, rect(vis_r.left + 12.0, vis_r.bottom - 22.0, vis_r.right - 12.0, vis_r.bottom), rgba(252, 165, 165, vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        }
                        let bar_r = rect(box_r.left + 4.0, box_r.bottom - 42.0, box_r.right - 4.0, box_r.bottom - 4.0);
                        draw_media_transport_bar(gpu, dc, app, cx, sc, active, bar_r, acc_r, acc_g, acc_b, vis_a);
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Open App", UiAction::LightboxOpenExternal, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                    PreviewKind::Pdf => {
                        let (rev, page_index, page_count, loading, err, new_png) =
                            if let Ok(g) = app.pdf_preview.shared.lock() {
                                let png = if g.rev != app.pdf_preview.cached_rev {
                                    g.png_bytes.clone()
                                } else {
                                    None
                                };
                                (g.rev, g.page_index, g.page_count, g.loading, g.error.clone(), png)
                            } else {
                                (0, 0, 0, false, None, None)
                            };
                        if rev != app.pdf_preview.cached_rev {
                            app.pdf_preview.cached_rev = rev;
                            if let Some(bytes) = new_png {
                                app.pdf_preview.cached_bmp = gpu.decode_png_bitmap(&bytes);
                            }
                        }

                        let pdf_r = rect(box_r.left, box_r.top, box_r.right, box_r.bottom - 34.0);
                        if let Some(bmp) = &app.pdf_preview.cached_bmp {
                            draw_fitted_bitmap(dc, bmp, pdf_r, 6.0, vis_a, true);
                        } else if let Some(e) = &err {
                            draw_text_aligned(dc, &gpu.styles.small, e, pdf_r, rgba(252, 165, 165, vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, false);
                        } else if loading {
                            draw_text_aligned(dc, &gpu.styles.small, "Rendering PDF page...", pdf_r, rgba(255, 255, 255, 0.70 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        }

                        // Inline page switcher (< Prev  Page X / Y  Next >)
                        let pnav_y = box_r.bottom - 30.0;
                        let prev_r = rect(cx - 110.0, pnav_y, cx - 50.0, pnav_y + 24.0);
                        let next_r = rect(cx + 50.0, pnav_y, cx + 110.0, pnav_y + 24.0);
                        fill_rounded(dc, prev_r, 7.0, rgba(255, 255, 255, 0.10 * vis_a));
                        fill_rounded(dc, next_r, 7.0, rgba(255, 255, 255, 0.10 * vis_a));
                        draw_text_aligned(dc, &gpu.styles.caption, "< Prev", prev_r, rgba(255, 255, 255, if page_index > 0 { 0.92 } else { 0.35 } * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        draw_text_aligned(dc, &gpu.styles.caption, "Next >", next_r, rgba(255, 255, 255, if page_index + 1 < page_count { 0.92 } else { 0.35 } * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        let pg_lbl = format!("{} / {}", page_index + 1, page_count.max(1));
                        draw_text_aligned(dc, &gpu.styles.caption, &pg_lbl, rect(cx - 46.0, pnav_y, cx + 46.0, pnav_y + 24.0), rgba(255, 255, 255, 0.85 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        if active {
                            push_hit(app, cx, sc, prev_r.left, prev_r.top, 60.0, 24.0, UiAction::LightboxPdfPrevPage);
                            push_hit(app, cx, sc, next_r.left, next_r.top, 60.0, 24.0, UiAction::LightboxPdfNextPage);
                        }

                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Open App", UiAction::LightboxOpenExternal, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                    PreviewKind::TextCode | PreviewKind::Unsupported => {
                        let txt = app.text_preview.clone();
                        draw_scrolled_text_preview(gpu, dc, app, &txt, box_r, vis_a);
                        draw_lightbox_action_bar(
                            gpu,
                            dc,
                            app,
                            cx,
                            sc,
                            active,
                            btn_y,
                            &[
                                ("Copy", UiAction::LightboxCopy, false),
                                ("Send to AI", UiAction::LightboxSendToAi, true),
                                ("Open App", UiAction::LightboxOpenExternal, false),
                            ],
                            acc_r,
                            acc_g,
                            acc_b,
                            vis_a,
                        );
                    }
                }
            }
        }
        LightboxTarget::PhonePhoto(path) => {
            let fname = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Phone Photo");
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                &format!("{fname} · Phone Gallery · Esc / Space to close"),
                header_r,
                rgba(255, 255, 255, 0.78 * vis_a),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if let Some(bmp) = gpu.get_or_load_lightbox_file_image(&path) {
                draw_fitted_bitmap(dc, &bmp, box_r, 8.0, vis_a, false);
            } else {
                draw_text_aligned(dc, &gpu.styles.small, "Preparing photo...", box_r, rgba(255, 255, 255, 0.62 * vis_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            }
            draw_lightbox_action_bar(
                gpu,
                dc,
                app,
                cx,
                sc,
                active,
                btn_y,
                &[
                    ("Copy Image", UiAction::LightboxCopy, false),
                    ("Send to AI", UiAction::LightboxSendToAi, true),
                    ("Reveal", UiAction::LightboxSaveAs, false),
                    ("Open App", UiAction::LightboxOpenExternal, false),
                ],
                acc_r,
                acc_g,
                acc_b,
                vis_a,
            );
        }
    }

    dc.SetTransform(&notch_base_tx(app, cx, sc));
}

// =================================================================================================
// Page 2: Frameless Ask Gemini AI (Streaming, Markdown, Code Copy, Arabic RTL, Models & History)
// =================================================================================================

unsafe fn draw_page_ai(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    interactive: bool,
) {
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);
    let menus_open = app.ai_show_history_menu || app.ai_show_model_menu;
    let allow_ui_hits = interactive && app.lightbox_target.is_none() && !menus_open;

    // 1. Quiet Apple Intelligence / Spotlight Header: Model & Persona on left, [Chat | Live] center, utilities on right
    let inner_l = x + 6.0;
    let inner_r = x + w - 6.0;
    let active_mode = app.ai_mode;
    let active_model_id = match active_mode {
        AiMode::Chat => app.config.ai_model.as_str(),
        AiMode::Live => app.config.ai_live_model.as_str(),
    };
    let mod_lbl = format!("{} ⌄", shorten_model_name(active_model_id));
    let mod_w = (mod_lbl.chars().count() as f32 * 5.6 + 12.0).clamp(74.0, 122.0);
    let mod_r = rect(inner_l, y + 1.0, inner_l + mod_w, y + 23.0);
    let (mh_a, _) = app.control_anim(action_control_id(&UiAction::AiToggleModelMenu));
    if app.ai_show_model_menu || mh_a > 0.04 {
        fill_rounded(
            dc,
            mod_r,
            11.0,
            rgba(255, 255, 255, if app.ai_show_model_menu { 0.14 } else { 0.08 * mh_a } * fade),
        );
    }
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        &mod_lbl,
        mod_r,
        rgba(255, 255, 255, lerp(0.76, 0.96, mh_a) * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    if interactive && app.lightbox_target.is_none() {
        push_hit(app, cx, sc, mod_r.left, mod_r.top, mod_w, 22.0, UiAction::AiToggleModelMenu);
    }

    // Centered 2-segment OLED mode switcher: Chat · Live
    let sw_w = 112.0_f32;
    let sw_l = (x + (w - sw_w) * 0.5).max(mod_r.right + 8.0);
    let sw_r_box = rect(sw_l, y + 1.0, sw_l + sw_w, y + 23.0);
    fill_rounded(dc, sw_r_box, 11.0, rgba(255, 255, 255, 0.055 * fade));
    let seg_w = sw_w * 0.5;
    for (si, mode_item) in AiMode::ALL.iter().enumerate() {
        let sl = sw_l + si as f32 * seg_w + 1.5;
        let sr = sl + seg_w - 3.0;
        let seg_r = rect(sl, y + 2.5, sr, y + 21.5);
        let selected = active_mode == *mode_item;
        let act_m = UiAction::AiSetMode(*mode_item);
        let (sh, _) = app.control_anim(action_control_id(&act_m));
        if selected || sh > 0.04 {
            fill_rounded(
                dc,
                seg_r,
                9.5,
                if selected {
                    rgba(255, 255, 255, 0.16 * fade)
                } else {
                    rgba(255, 255, 255, 0.07 * sh * fade)
                },
            );
        }
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            mode_item.label(),
            seg_r,
            if selected {
                rgba(255, 255, 255, 0.98 * fade)
            } else {
                rgba(255, 255, 255, lerp(0.54, 0.88, sh) * fade)
            },
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if *mode_item == AiMode::Live && app.live_state.active {
            fill_rounded(
                dc,
                rect(sr - 7.5, y + 4.5, sr - 3.5, y + 8.5),
                2.0,
                rgba(52, 211, 153, fade),
            );
        }
        if allow_ui_hits {
            push_hit(app, cx, sc, seg_r.left, y + 1.0, seg_w - 3.0, 22.0, act_m);
        }
    }

    // Quiet single-chip Persona cycler tucked gracefully in Chat mode when space fits
    if active_mode == AiMode::Chat {
        let personas = &app.config.ai_personas;
        if !personas.is_empty() {
            let cur_idx = personas
                .iter()
                .position(|p| p.id == app.config.ai_active_persona)
                .unwrap_or(0);
            let cur_p = &personas[cur_idx];
            let next_p = personas[(cur_idx + 1) % personas.len()].id.clone();
            let act_p = UiAction::AiSelectPersona(next_p);
            let (ph_a, _) = app.control_anim(action_control_id(&act_p));
            let p_lbl = format!("· {}", cur_p.name);
            let max_pw = (sw_l - mod_r.right - 8.0).max(0.0);
            if max_pw >= 40.0 {
                let p_w = (p_lbl.chars().count() as f32 * 5.4 + 10.0).clamp(40.0, max_pw.min(74.0));
                let px_start = mod_r.right + 4.0;
                let p_r = rect(px_start, y + 2.0, px_start + p_w, y + 22.0);
                if ph_a > 0.04 || cur_p.id != "default" {
                    fill_rounded(
                        dc,
                        p_r,
                        10.0,
                        if cur_p.id != "default" {
                            rgba_f(acc_r, acc_g, acc_b, lerp(0.14, 0.24, ph_a) * fade)
                        } else {
                            rgba(255, 255, 255, 0.07 * ph_a * fade)
                        },
                    );
                }
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    &p_lbl,
                    p_r,
                    if cur_p.id != "default" {
                        rgba(255, 255, 255, 0.92 * fade)
                    } else {
                        rgba(255, 255, 255, lerp(0.48, 0.84, ph_a) * fade)
                    },
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                if allow_ui_hits {
                    push_hit(app, cx, sc, p_r.left, p_r.top, p_w, 20.0, act_p);
                }
            }
        }
    }

    // Quiet right utility icons in Chat & Image modes: [Copy] [History] [+ New]
    let base_tx = notch_base_tx(app, cx, sc);
    let plus_cx = inner_r - 12.0;
    let plus_cy = y + 12.0;
    let hist_cx = plus_cx - 26.0;
    if active_mode == AiMode::Chat {
        let (hh_a, hp_a) = app.control_anim(action_control_id(&UiAction::AiToggleHistoryMenu));
        dc.SetTransform(&(scale_around_point(hist_cx, plus_cy, button_tactile_scale(hh_a, hp_a)) * base_tx));
        draw_vector_history(
            dc,
            hist_cx,
            plus_cy,
            rgba(255, 255, 255, if app.ai_show_history_menu { 0.98 } else { lerp(0.56, 0.92, hh_a) } * fade),
        );
        dc.SetTransform(&base_tx);
        if interactive && app.lightbox_target.is_none() {
            push_hit(app, cx, sc, hist_cx - 12.0, y + 1.0, 24.0, 22.0, UiAction::AiToggleHistoryMenu);
        }

        if !app.ai_history.is_empty() {
            let (nwh, nwp) = app.control_anim(action_control_id(&UiAction::AiNewChat));
            dc.SetTransform(&(scale_around_point(plus_cx, plus_cy, button_tactile_scale(nwh, nwp)) * base_tx));
            draw_vector_plus(dc, plus_cx, plus_cy, rgba(255, 255, 255, lerp(0.58, 0.96, nwh) * fade));
            dc.SetTransform(&base_tx);
            if allow_ui_hits {
                push_hit(app, cx, sc, plus_cx - 12.0, y + 1.0, 24.0, 22.0, UiAction::AiNewChat);
            }

            let cp_r = rect(hist_cx - 52.0, y + 1.0, hist_cx - 16.0, y + 23.0);
            let (cph, _) = app.control_anim(action_control_id(&UiAction::AiCopyResponse));
            draw_text_aligned(dc, &gpu.styles.caption, "Copy", cp_r, rgba(255, 255, 255, lerp(0.48, 0.88, cph) * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if allow_ui_hits {
                push_hit(app, cx, sc, cp_r.left, cp_r.top, 36.0, 22.0, UiAction::AiCopyResponse);
            }
        }
    }

    // Sub-tab upward motion-blur entrance (Chat | Live)
    let sub_t = app.expanded_sub_trans_t.value.clamp(0.0, 1.0);
    let sub_dy = (1.0 - sub_t) * 14.0;
    let body_fade = if sub_t < 0.99 { fade * sub_t.powf(0.75) } else { fade };

    // Dispatch Live Screen Share + Voice mode
    if active_mode == AiMode::Live {
        draw_ai_live_panel(gpu, dc, app, cx, sc, x, y + sub_dy, w, h, body_fade, allow_ui_hits, (acc_r, acc_g, acc_b));
        draw_ai_model_popover(gpu, dc, app, cx, sc, x, y, w, h, fade, interactive, (acc_r, acc_g, acc_b));
        return;
    }

    let fade = body_fade;
    // Compute Bottom Composer Stack (Auto-growing Multiline Capsule + optional attachments + optional Cancel Edit banner)
    let has_atts = !app.ai_attachments.is_empty();
    let is_editing = app.ai_editing_idx.is_some();
    let mic_w_est = if app.voice_visual.active { 62.0 } else { 24.0 };
    let est_edit_w = ((inner_r - 36.0 - mic_w_est - 8.0) - (inner_l + 140.0)).max(80.0);
    let cap_h = compute_ai_editor_height(gpu, app, est_edit_w);
    let inp_y = y + h - cap_h - 2.0 + sub_dy;
    let mid_y = inp_y - 24.0;
    let att_y = inp_y - 26.0;
    let edit_bar_y = if has_atts { att_y - 24.0 } else { inp_y - 24.0 };
    let chat_top = y + 26.0 + sub_dy;
    let chat_bot = if is_editing {
        edit_bar_y - 4.0
    } else if has_atts {
        att_y - 4.0
    } else {
        inp_y - 6.0
    };

    if is_editing {
        let ed_r = rect(inner_l, edit_bar_y, inner_r, edit_bar_y + 20.0);
        fill_rounded(dc, ed_r, 8.0, rgba_f(acc_r, acc_g, acc_b, 0.14 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Editing previous message · Enter to resend or Esc to cancel",
            rect(ed_r.left + 8.0, ed_r.top, ed_r.right - 66.0, ed_r.bottom),
            rgba(255, 255, 255, 0.88 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        let c_r = rect(ed_r.right - 60.0, ed_r.top + 2.0, ed_r.right - 4.0, ed_r.bottom - 2.0);
        let (ch, _) = app.control_anim(action_control_id(&UiAction::AiCancelEdit));
        fill_rounded(dc, c_r, 6.0, rgba(255, 255, 255, lerp(0.12, 0.24, ch) * fade));
        draw_text_aligned(dc, &gpu.styles.caption, "Cancel", c_r, rgba(255, 255, 255, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if allow_ui_hits {
            push_hit(app, cx, sc, c_r.left, c_r.top, 56.0, 16.0, UiAction::AiCancelEdit);
        }
    }

    // 2. Frameless Airy Chat Canvas (maintains strict scroll isolation inside margins with zero boxed chrome)
    let chat_r = rect(inner_l, chat_top, inner_r, chat_bot.max(chat_top + 72.0));
    if app.drag_hover {
        stroke_rounded_style(dc, chat_r, 12.0, rgba(147, 197, 253, 0.36 * fade), 1.1, gpu.dashed_stroke.as_ref());
    }
    if allow_ui_hits {
        app.ai_scroll_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            chat_r.left,
            chat_r.top,
            chat_r.right,
            chat_r.bottom,
        ));
    }

    let body_r = rect(chat_r.left + 6.0, chat_r.top + 4.0, chat_r.right - 6.0, chat_r.bottom - 4.0);
    let body_w = (body_r.right - body_r.left).max(120.0);

    if app.ai_history.is_empty() {
        app.ai_max_scroll = 0.0;
        if app.api_key.is_empty() {
            draw_text_aligned(
                dc,
                &gpu.styles.title,
                "Ask Gemini",
                rect(body_r.left, body_r.top + 8.0, body_r.right, body_r.top + 32.0),
                rgba(255, 255, 255, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.body,
                "Add your Gemini API key in Settings to ask questions with Web Search, Snip, OCR, any file, or voice.",
                rect(body_r.left, body_r.top + 36.0, body_r.right, body_r.bottom - 38.0),
                rgba(255, 255, 255, 0.56 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
            );
            let cta = rect(body_r.left, body_r.bottom - 34.0, body_r.left + 168.0, body_r.bottom - 6.0);
            fill_rounded(dc, cta, 14.0, rgba(255, 255, 255, 0.14 * fade));
            draw_text_aligned(dc, &gpu.styles.small, "Configure API Key", cta, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if allow_ui_hits {
                push_hit(app, cx, sc, cta.left, cta.top, 168.0, 28.0, UiAction::OpenSettingsSection(SettingsSection::Ai));
            }
        } else {
            draw_text_aligned(
                dc,
                &gpu.styles.body,
                &format!(
                    "{} ready  ·  Ask anything, drop PDF/code/media, or press {} to Snip.",
                    shorten_model_name(&app.config.ai_model),
                    app.config.snip_hotkey.display_string(),
                ),
                rect(body_r.left, body_r.top + 16.0, body_r.right, body_r.bottom - 10.0),
                rgba(255, 255, 255, 0.50 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
            );
        }
    } else {
        // Measure conversation stream accurately before rendering & clipping
        let turns_snap: Vec<_> = app.ai_history.iter().cloned().collect();
        let last_turn_idx = turns_snap.len().saturating_sub(1);
        let mut total_h = 2.0_f32;
        let mut block_idx_global = 0usize;
        struct TurnRender {
            prompt_line: String,
            p_rtl: bool,
            parsed_resp: Option<Result<Vec<MdBlock>, String>>,
            footer_meta: String,
            has_footer: bool,
        }
        let mut turn_layouts: Vec<TurnRender> = Vec::with_capacity(turns_snap.len());

        for (ti, t) in turns_snap.iter().enumerate() {
            let mut prefix = String::new();
            if !t.attachment_labels.is_empty() {
                prefix.push_str(&format!("[{}] ", t.attachment_labels.join(" · ")));
            } else if t.has_image {
                prefix.push_str("[Image] ");
            }
            if t.has_voice {
                prefix.push_str("[Voice] ");
            }
            let prompt_line = format!("You: {prefix}{}", t.prompt);
            let p_rtl = contains_arabic_rtl(&t.prompt);
            total_h += measure_wrapped_height(gpu, &gpu.styles.small, &prompt_line, body_w - 50.0) + 12.0;

            let parsed_resp = match &t.response {
                Some(Ok(ans)) => {
                    let mut blocks = parse_markdown_blocks(ans);
                    for b in &mut blocks {
                        if let MdBlock::Code { block_idx, .. } = b {
                            *block_idx = block_idx_global;
                            block_idx_global += 1;
                        }
                    }
                    Some(Ok(blocks))
                }
                Some(Err(e)) => Some(Err(e.clone())),
                None => None,
            };

            match &parsed_resp {
                Some(Ok(blocks)) if !blocks.is_empty() => {
                    for blk in blocks {
                        total_h += measure_md_block_height(gpu, blk, body_w);
                    }
                    total_h += 4.0;
                }
                Some(Ok(_)) => total_h += 24.0,
                Some(Err(err_txt)) => {
                    total_h += measure_wrapped_height(gpu, &gpu.styles.body, err_txt, body_w) + 8.0;
                }
                None => total_h += 24.0,
            }

            let is_last = ti == last_turn_idx;
            let has_footer = t.response.is_some() && !(is_last && app.ai_busy);
            if has_footer {
                total_h += 24.0;
            } else if is_last && app.ai_busy {
                total_h += 14.0;
            }

            let mut meta_parts: Vec<String> = Vec::new();
            if let Some(orig) = &t.fallback_from {
                meta_parts.push(format!(
                    "{} (fallback from {})",
                    shorten_model_name(&t.model_used),
                    shorten_model_name(orig)
                ));
            } else if !t.model_used.is_empty() {
                meta_parts.push(shorten_model_name(&t.model_used));
            }
            if let Some(ms) = t.latency_ms {
                meta_parts.push(format!("{:.1}s", ms as f32 / 1000.0));
            }
            match (t.input_tokens, t.output_tokens) {
                (Some(inp), Some(out)) => meta_parts.push(format!("{inp}/{out} tok")),
                (None, Some(out)) => meta_parts.push(format!("{out} tok")),
                _ => {}
            }
            if t.web_grounded {
                if !t.sources.is_empty() {
                    meta_parts.push(format!("Web ({})", t.sources.len()));
                } else {
                    meta_parts.push("Web".into());
                }
            }
            turn_layouts.push(TurnRender {
                prompt_line,
                p_rtl,
                parsed_resp,
                footer_meta: meta_parts.join(" · "),
                has_footer,
            });
        }

        let view_h = (body_r.bottom - body_r.top).max(40.0);
        app.ai_max_scroll = (total_h - view_h).max(0.0);
        if app.ai_pin_to_bottom {
            app.ai_scroll = app.ai_max_scroll;
        } else {
            app.ai_scroll = app.ai_scroll.clamp(0.0, app.ai_max_scroll);
        }

        if app.ai_max_scroll > 2.0 {
            let mask = create_vertical_fade_mask(dc, body_r.top, body_r.bottom, 0.08);
            let mut lp = D2D1_LAYER_PARAMETERS1 {
                contentBounds: body_r,
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(mask.map(|b| b.into())),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&lp, None);
            std::mem::ManuallyDrop::drop(&mut lp.opacityBrush);
        } else {
            dc.PushAxisAlignedClip(&body_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }

        let mut cur_y = body_r.top - app.ai_scroll - app.ai_scroll_overscroll;
        for (ti, tr) in turn_layouts.into_iter().enumerate() {
            let ph_est = measure_wrapped_height(gpu, &gpu.styles.small, &tr.prompt_line, body_w - 50.0);
            let prompt_box_h = ph_est + 8.0;
            if cur_y + prompt_box_h >= body_r.top - 10.0 && cur_y <= body_r.bottom + 10.0 {
                fill_rounded(
                    dc,
                    rect(body_r.left, cur_y, body_r.left + body_w, cur_y + prompt_box_h),
                    8.0,
                    rgba(255, 255, 255, 0.065 * fade),
                );
                draw_wrapped_text_rtl(
                    dc,
                    &gpu.styles.small,
                    &tr.prompt_line,
                    rect(
                        body_r.left + 8.0,
                        cur_y + 4.0,
                        body_r.left + body_w - 42.0,
                        cur_y + prompt_box_h,
                    ),
                    rgba(255, 255, 255, 0.78 * fade),
                    tr.p_rtl,
                );
                // Edit Turn action pill inside user bubble
                let ed_act = UiAction::AiEditTurn(ti);
                let (eh, _) = app.control_anim(action_control_id(&ed_act));
                let ed_r = rect(body_r.left + body_w - 38.0, cur_y + 3.0, body_r.left + body_w - 4.0, cur_y + 19.0);
                fill_rounded(dc, ed_r, 6.0, rgba(255, 255, 255, lerp(0.05, 0.16, eh) * fade));
                draw_text_aligned(dc, &gpu.styles.caption, "Edit", ed_r, rgba(255, 255, 255, lerp(0.55, 0.94, eh) * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if allow_ui_hits && cur_y + 19.0 >= body_r.top && cur_y <= body_r.bottom {
                    push_hit(app, cx, sc, ed_r.left, ed_r.top, 34.0, 16.0, ed_act);
                }
            }
            cur_y += prompt_box_h + 4.0;

            let is_last = ti == last_turn_idx;
            match tr.parsed_resp {
                Some(Ok(blocks)) if !blocks.is_empty() => {
                    for blk in blocks {
                        let bh = measure_md_block_height(gpu, &blk, body_w);
                        if cur_y + bh >= body_r.top - 12.0 && cur_y <= body_r.bottom + 12.0 {
                            draw_md_block(
                                gpu,
                                dc,
                                app,
                                cx,
                                sc,
                                body_r.left,
                                cur_y,
                                body_w,
                                &blk,
                                body_r.top,
                                body_r.bottom,
                                fade,
                                acc_r,
                                acc_g,
                                acc_b,
                                allow_ui_hits,
                            );
                        }
                        cur_y += bh;
                    }
                    if is_last && app.ai_busy {
                        let pulse = if app.config.motion_preset == MotionPreset::ReducedMotion {
                            0.85
                        } else {
                            0.4 + 0.55 * (app.spinner_radians * 1.4).sin().abs()
                        };
                        draw_text_aligned(
                            dc,
                            &gpu.styles.small,
                            "▍ streaming",
                            rect(body_r.left, cur_y - 2.0, body_r.left + 120.0, cur_y + 14.0),
                            rgba_f(acc_r, acc_g, acc_b, pulse * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                        cur_y += 14.0;
                    } else {
                        cur_y += 4.0;
                    }
                }
                Some(Ok(_)) | None => {
                    if cur_y + 22.0 >= body_r.top && cur_y <= body_r.bottom {
                        let pulse = if app.config.motion_preset == MotionPreset::ReducedMotion {
                            0.85
                        } else {
                            0.45 + 0.5 * (app.spinner_radians * 1.5).sin().abs()
                        };
                        draw_text_aligned(
                            dc,
                            &gpu.styles.body,
                            "Thinking with Gemini...",
                            rect(body_r.left + 2.0, cur_y, body_r.left + body_w, cur_y + 22.0),
                            rgba_f(acc_r, acc_g, acc_b, pulse * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                    }
                    cur_y += 24.0;
                }
                Some(Err(err_txt)) => {
                    let eh = measure_wrapped_height(gpu, &gpu.styles.body, &err_txt, body_w);
                    if cur_y + eh >= body_r.top && cur_y <= body_r.bottom {
                        draw_wrapped_text_rtl(
                            dc,
                            &gpu.styles.body,
                            &err_txt,
                            rect(body_r.left + 2.0, cur_y, body_r.left + body_w, cur_y + eh + 6.0),
                            rgba(252, 165, 165, fade),
                            contains_arabic_rtl(&err_txt),
                        );
                    }
                    cur_y += eh + 8.0;
                }
            }

            // Per-turn Speed / Tokens Metadata Footer + Read Aloud (TTS) / Copy / Regen buttons
            if tr.has_footer {
                if cur_y + 18.0 >= body_r.top && cur_y <= body_r.bottom {
                    let is_this_tts = app.tts_state.turn_idx == Some(ti);
                    let tts_active_bars = is_this_tts && app.tts_state.playing && !app.tts_state.paused;
                    let right_controls_w = if is_this_tts && (app.tts_state.playing || app.tts_state.loading) {
                        162.0
                    } else {
                        136.0
                    };
                    if !tr.footer_meta.is_empty() {
                        draw_text_aligned(
                            dc,
                            &gpu.styles.caption,
                            &tr.footer_meta,
                            rect(body_r.left, cur_y, body_r.left + body_w - right_controls_w, cur_y + 18.0),
                            rgba(255, 255, 255, 0.42 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                    }

                    // Speaker / Read Aloud button with live animated equalizer bars
                    let spk_act = UiAction::AiSpeakTurn(ti);
                    let (sh, _) = app.control_anim(action_control_id(&spk_act));
                    let spk_w = if is_this_tts && app.tts_state.loading { 54.0 } else { 36.0 };
                    let spk_x = body_r.left + body_w - 94.0 - spk_w;
                    let spk_r = rect(spk_x, cur_y + 1.0, spk_x + spk_w, cur_y + 17.0);
                    fill_rounded(
                        dc,
                        spk_r,
                        6.0,
                        if is_this_tts {
                            rgba_f(acc_r, acc_g, acc_b, lerp(0.22, 0.34, sh) * fade)
                        } else {
                            rgba(255, 255, 255, lerp(0.05, 0.16, sh) * fade)
                        },
                    );
                    if is_this_tts && app.tts_state.loading {
                        draw_text_aligned(dc, &gpu.styles.caption, "...", spk_r, rgba(255, 255, 255, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    } else if is_this_tts && (app.tts_state.playing || app.tts_state.paused) {
                        let bars = app.tts_state.bars;
                        for (bi, &val) in bars.iter().enumerate() {
                            let bh = if tts_active_bars { (2.5 + val * 8.5).min(11.0) } else { 3.0 };
                            let bx = spk_x + 7.0 + bi as f32 * 4.0;
                            let by = cur_y + 9.0 - bh * 0.5;
                            fill_rounded(dc, rect(bx, by, bx + 2.2, by + bh), 1.0, rgba(255, 255, 255, fade));
                        }
                        if app.tts_state.paused {
                            draw_vector_play(dc, spk_x + 29.0, cur_y + 9.0, rgba(255, 255, 255, fade));
                        } else {
                            draw_vector_pause(dc, spk_x + 29.0, cur_y + 9.0, rgba(255, 255, 255, fade));
                        }
                    } else {
                        draw_vector_speaker(dc, spk_x + spk_w * 0.5, cur_y + 9.0, false, rgba(255, 255, 255, lerp(0.62, 0.96, sh) * fade));
                    }
                    if allow_ui_hits {
                        push_hit(app, cx, sc, spk_x, cur_y + 1.0, spk_w, 16.0, spk_act);
                    }

                    if is_this_tts && (app.tts_state.playing || app.tts_state.loading) {
                        let stp_x = spk_x - 24.0;
                        let stp_r = rect(stp_x, cur_y + 1.0, stp_x + 20.0, cur_y + 17.0);
                        fill_rounded(dc, stp_r, 6.0, rgba(244, 63, 94, 0.30 * fade));
                        fill_rounded(dc, rect(stp_x + 7.0, cur_y + 6.0, stp_x + 13.0, cur_y + 12.0), 1.0, rgba(254, 205, 211, fade));
                        if allow_ui_hits {
                            push_hit(app, cx, sc, stp_x, cur_y + 1.0, 20.0, 16.0, UiAction::AiStopSpeak);
                        }
                    }

                    for (fx, fw, flbl, fact) in [
                        (body_r.left + body_w - 90.0, 38.0, "Copy", UiAction::AiCopyTurn(ti)),
                        (body_r.left + body_w - 48.0, 48.0, "↻ Regen", UiAction::AiRegenerateTurn(ti)),
                    ] {
                        let (fh, _) = app.control_anim(action_control_id(&fact));
                        let fr = rect(fx, cur_y + 1.0, fx + fw, cur_y + 17.0);
                        fill_rounded(dc, fr, 6.0, rgba(255, 255, 255, lerp(0.05, 0.16, fh) * fade));
                        draw_text_aligned(dc, &gpu.styles.caption, flbl, fr, rgba(255, 255, 255, lerp(0.58, 0.94, fh) * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                        if allow_ui_hits {
                            push_hit(app, cx, sc, fx, cur_y + 1.0, fw, 16.0, fact);
                        }
                    }
                }
                cur_y += 24.0;
            }
        }

        if app.ai_max_scroll > 2.0 {
            dc.PopLayer();
            let track_top = chat_r.top + 8.0;
            let track_bot = chat_r.bottom - 8.0;
            let track_h = (track_bot - track_top).max(16.0);
            let thumb_h = (track_h * (view_h / (view_h + app.ai_max_scroll))).clamp(18.0, track_h);
            let ratio = (app.ai_scroll / app.ai_max_scroll).clamp(0.0, 1.0);
            let ty = track_top + ratio * (track_h - thumb_h);
            fill_rounded(dc, rect(chat_r.right - 5.5, ty, chat_r.right - 2.5, ty + thumb_h), 1.5, rgba(255, 255, 255, 0.24 * fade));
        } else {
            dc.PopAxisAlignedClip();
        }
    }

    // 4. Optional Removable Attachment Chips Row (Images, PDF, DOCX, TXT/Code, Audio, Video)
    if has_atts {
        let atts_snap = app.ai_attachments.clone();
        let mut chip_x = inner_l;
        let shown_len = atts_snap.len();
        for (ai, att) in atts_snap.iter().enumerate() {
            let cw = (att.label.chars().count() as f32 * 5.6 + 46.0).clamp(74.0, 150.0);
            if chip_x + cw > inner_r - 24.0 {
                let rem = shown_len.saturating_sub(ai);
                let more_r = rect(chip_x, att_y, (chip_x + 34.0).min(inner_r), att_y + 22.0);
                fill_rounded(dc, more_r, 11.0, rgba(255, 255, 255, 0.10 * fade));
                draw_text_aligned(dc, &gpu.styles.caption, &format!("+{rem}"), more_r, rgba(255, 255, 255, 0.86 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                break;
            }
            let cr = rect(chip_x, att_y, chip_x + cw, att_y + 22.0);
            fill_rounded(dc, cr, 11.0, rgba(255, 255, 255, 0.11 * fade));
            if att.kind == crate::widgets::gemini::AttachmentKind::Image {
                if let Some(bmp) = gpu.get_or_load_attachment_thumb(att.id, &att.bytes) {
                    draw_rounded_bitmap(dc, &bmp, rect(chip_x + 3.0, att_y + 2.0, chip_x + 21.0, att_y + 20.0), 4.0, fade);
                } else {
                    fill_rounded(dc, rect(chip_x + 3.0, att_y + 2.0, chip_x + 21.0, att_y + 20.0), 4.0, rgba(255, 255, 255, 0.16 * fade));
                }
            } else {
                let is_docx = att.mime_type.contains("wordprocessingml") || att.label.to_ascii_lowercase().ends_with(".docx");
                let badge_col = match att.kind {
                    crate::widgets::gemini::AttachmentKind::Document if is_docx => rgba(59, 130, 246, 0.42 * fade),
                    crate::widgets::gemini::AttachmentKind::Document => rgba(239, 68, 68, 0.42 * fade),
                    crate::widgets::gemini::AttachmentKind::Audio => rgba(236, 72, 153, 0.42 * fade),
                    crate::widgets::gemini::AttachmentKind::Video => rgba(168, 85, 247, 0.42 * fade),
                    _ => rgba(148, 163, 184, 0.35 * fade),
                };
                let tag_lbl = if is_docx { "DOC" } else { att.kind.short_tag() };
                let br_tag = rect(chip_x + 3.0, att_y + 3.0, chip_x + 27.0, att_y + 19.0);
                fill_rounded(dc, br_tag, 6.0, badge_col);
                draw_text_aligned(dc, &gpu.styles.caption, tag_lbl, br_tag, rgba(255, 255, 255, 0.96 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            }
            let lbl_start = if att.kind == crate::widgets::gemini::AttachmentKind::Image {
                chip_x + 24.0
            } else {
                chip_x + 30.0
            };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &att.label,
                rect(lbl_start, att_y, chip_x + cw - 18.0, att_y + 22.0),
                rgba(255, 255, 255, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "×",
                rect(chip_x + cw - 18.0, att_y, chip_x + cw - 2.0, att_y + 22.0),
                rgba(255, 255, 255, 0.85 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if allow_ui_hits {
                push_hit(app, cx, sc, chip_x + cw - 19.0, att_y, 19.0, 22.0, UiAction::AiRemoveAttachment(att.id));
            }
            chip_x += cw + 5.0;
        }
    }

    // 5. Single Unified Floating Auto-Grow Multiline Input Capsule
    let _ = mid_y;
    let cap_r = rect(inner_l, inp_y, inner_r, inp_y + cap_h);
    let focused = app.focused_field == FocusedField::AiPrompt;
    fill_rounded(dc, cap_r, 18.0, rgba(18, 18, 22, if focused { 0.98 } else { 0.90 } * fade));

    let cap_cy = inp_y + cap_h - 18.0;
    let mut icon_x = inner_l + 18.0;
    for (kind, act) in [
        (0u8, UiAction::AiPickAnyFile),
        (1u8, UiAction::AiStartSnip),
        (2u8, UiAction::AiStartOcr),
        (3u8, UiAction::AiToggleWebSearch),
        (4u8, UiAction::AiContinuityCamera),
    ] {
        let id = action_control_id(&act);
        let (hov, prs) = app.control_anim(id);
        let is_web_on = kind == 3 && app.config.ai_web_search;
        if hov > 0.04 || is_web_on {
            paint_radial_glow(
                dc,
                icon_x,
                cap_cy,
                11.0,
                11.0,
                if is_web_on {
                    rgba_f(acc_r, acc_g, acc_b, 0.24 * fade)
                } else {
                    rgba(255, 255, 255, 0.12 * hov * fade)
                },
            );
        }
        let col = if is_web_on {
            rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
        } else if kind == 4 && app.config.phone_drop.paired_device.is_some() {
            rgba(125, 211, 252, lerp(0.68, 0.98, hov) * fade)
        } else {
            rgba(255, 255, 255, lerp(0.56, 0.96, hov) * fade)
        };
        dc.SetTransform(&(scale_around_point(icon_x, cap_cy, button_tactile_scale(hov, prs)) * base_tx));
        match kind {
            0 => draw_vector_plus(dc, icon_x, cap_cy, col),
            1 => draw_vector_snip(dc, icon_x, cap_cy, col),
            2 => draw_vector_ocr(dc, icon_x, cap_cy, col),
            3 => draw_vector_globe(dc, icon_x, cap_cy, col),
            _ => draw_vector_camera(dc, icon_x, cap_cy, col),
        }
        dc.SetTransform(&base_tx);
        if allow_ui_hits {
            push_hit(app, cx, sc, icon_x - 11.0, cap_cy - 16.0, 22.0, 32.0, act);
        }
        icon_x += 24.0;
    }

    if let Ok(db) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.10 * fade), None) {
        dc.DrawLine(Vector2::new(icon_x - 5.0, cap_cy - 8.0), Vector2::new(icon_x - 5.0, cap_cy + 8.0), &db, 0.9, None);
    }

    // Circular ↑ Send button cleanly nested inside right end of Input Capsule
    let send_cx = inner_r - 18.0;
    let (sh, sp) = app.control_anim(action_control_id(&UiAction::AiSend));
    let send_btn_r = rect(send_cx - 13.0, cap_cy - 13.0, send_cx + 13.0, cap_cy + 13.0);
    dc.SetTransform(&(scale_around_point(send_cx, cap_cy, button_tactile_scale(sh, sp)) * base_tx));
    let has_text = !app.ai_editor.text.trim().is_empty() || !app.ai_attachments.is_empty();
    fill_rounded(
        dc,
        send_btn_r,
        13.0,
        rgba(
            255,
            255,
            255,
            if app.ai_busy {
                0.24
            } else if has_text {
                lerp(0.90, 1.0, sh)
            } else {
                lerp(0.32, 0.52, sh)
            } * fade,
        ),
    );
    if app.ai_busy {
        fill_rounded(dc, rect(send_cx - 3.5, cap_cy - 3.5, send_cx + 3.5, cap_cy + 3.5), 1.5, rgba(14, 14, 16, fade));
    } else {
        draw_vector_arrow_up(dc, send_cx, cap_cy, rgba(14, 14, 16, fade));
    }
    dc.SetTransform(&base_tx);
    if allow_ui_hits {
        push_hit(app, cx, sc, send_btn_r.left - 2.0, cap_cy - 16.0, 30.0, 32.0, UiAction::AiSend);
    }

    // Voice Mic trigger beside Send button (shows live crimson timer wave inside capsule when recording)
    let mic_active = app.voice_visual.active;
    let mic_w = if mic_active { 62.0 } else { 24.0 };
    let mic_r_x = send_btn_r.left - 6.0;
    let mic_l_x = mic_r_x - mic_w;
    let mic_cx = (mic_l_x + mic_r_x) * 0.5;
    let (mh, mp) = app.control_anim(action_control_id(&UiAction::AiToggleVoice));
    if mic_active {
        fill_rounded(dc, rect(mic_l_x, cap_cy - 11.0, mic_r_x, cap_cy + 11.0), 11.0, rgba(225, 29, 72, 0.42 * fade));
        fill_rounded(dc, rect(mic_l_x + 7.0, cap_cy - 3.5, mic_l_x + 14.0, cap_cy + 3.5), 1.5, rgba(255, 255, 255, fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            &format!("{:.1}s", app.voice_visual.duration_secs),
            rect(mic_l_x + 16.0, cap_cy - 18.0, mic_r_x - 4.0, cap_cy + 18.0),
            rgba(255, 255, 255, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    } else {
        dc.SetTransform(&(scale_around_point(mic_cx, cap_cy, button_tactile_scale(mh, mp)) * base_tx));
        draw_vector_mic(dc, mic_cx, cap_cy, rgba(255, 255, 255, lerp(0.58, 0.96, mh) * fade));
        dc.SetTransform(&base_tx);
    }
    if allow_ui_hits {
        push_hit(app, cx, sc, mic_l_x, cap_cy - 16.0, mic_w, 32.0, UiAction::AiToggleVoice);
    }

    let prompt_l = icon_x + 2.0;
    let prompt_r = (mic_l_x - 6.0).max(prompt_l + 60.0);
    let placeholder = if focused { "Ask anything..." } else { "Ask Gemini..." };
    draw_ai_multiline_editor(
        gpu,
        dc,
        app,
        cx,
        sc,
        prompt_l,
        inp_y,
        prompt_r,
        cap_h,
        placeholder,
        focused,
        fade,
        (acc_r, acc_g, acc_b),
        allow_ui_hits,
    );

    // 7. Floating Quick Switcher Popovers (Mode-Filtered Model Picker & Saved History with Delete)
    draw_ai_model_popover(gpu, dc, app, cx, sc, x, y, w, h, fade, interactive, (acc_r, acc_g, acc_b));
    draw_ai_history_popover(gpu, dc, app, cx, sc, x, y, w, h, inner_l, inner_r, hist_cx, fade, interactive, active_mode);
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_ai_history_popover(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    _x: f32,
    y: f32,
    w: f32,
    _h: f32,
    inner_l: f32,
    inner_r: f32,
    hist_cx: f32,
    fade: f32,
    interactive: bool,
    active_mode: AiMode,
) {
    let hist_bloom = app.history_menu_t.value.clamp(0.0, 1.0);
    let show_chat = active_mode == AiMode::Chat && app.ai_show_history_menu;
    if !interactive || app.lightbox_target.is_some() || (!show_chat && hist_bloom <= 0.04) {
        return;
    }

    let row_h = 22.0_f32;
    let pop_w = 298.0_f32.min(w - 12.0);
    let hf = fade * hist_bloom;
    let pop_l = (hist_cx - pop_w + 16.0).max(inner_l).min(inner_r - pop_w);

    let chats: Vec<_> = app.ai_saved_chats.iter().take(10).cloned().collect();
    let footer_h = if chats.is_empty() { 0.0 } else { 24.0 };
    let full_pop_h = ((chats.len().max(1) as f32) * row_h) + 12.0 + footer_h;
    let pop_h = (full_pop_h * hist_bloom).max(20.0);
    let pop_r = rect(pop_l, y + 26.0, pop_l + pop_w, y + 26.0 + pop_h);
    fill_rounded(dc, rect(pop_r.left - 3.0, pop_r.top + 4.0, pop_r.right + 3.0, pop_r.bottom + 8.0), 16.0, rgba(0, 0, 0, 0.48 * hf));
    fill_rounded(dc, pop_r, 14.0, rgba(20, 20, 24, 0.98 * hf));

    dc.PushAxisAlignedClip(&pop_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    if chats.is_empty() {
        draw_text_aligned(dc, &gpu.styles.caption, "No past conversations yet.", pop_r, rgba(255, 255, 255, 0.55 * hf), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    } else {
        for (ci, chat) in chats.into_iter().enumerate() {
            let ry = pop_r.top + 6.0 + ci as f32 * row_h;
            if ry > pop_r.bottom - footer_h {
                break;
            }
            let rr = rect(pop_r.left + 6.0, ry, pop_r.right - 6.0, ry + row_h - 2.0);
            if chat.id == app.ai_current_chat_id {
                fill_rounded(dc, rr, 7.0, rgba(255, 255, 255, 0.12 * hf));
            }
            let del_act = UiAction::AiDeleteChat(chat.id);
            let (dh, _) = app.control_anim(action_control_id(&del_act));
            let trash_r = rect(rr.right - 22.0, rr.top + 1.0, rr.right - 2.0, rr.bottom - 1.0);
            if dh > 0.04 {
                fill_rounded(dc, trash_r, 5.0, rgba(244, 63, 94, 0.24 * dh * hf));
            }
            draw_vector_trash(dc, (trash_r.left + trash_r.right) * 0.5, (trash_r.top + trash_r.bottom) * 0.5, rgba(255, 160, 170, lerp(0.45, 0.96, dh) * hf));
            draw_text_aligned(dc, &gpu.styles.caption, &chat.title, rect(rr.left + 8.0, rr.top, rr.right - 76.0, rr.bottom), rgba(255, 255, 255, 0.90 * hf), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_tabular(gpu, dc, &gpu.styles.caption, &chat.timestamp_label, rect(rr.right - 74.0, rr.top, rr.right - 26.0, rr.bottom), rgba(255, 255, 255, 0.45 * hf), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
            if app.ai_show_history_menu && rr.bottom <= pop_r.bottom - footer_h {
                push_hit(app, cx, sc, rr.left, rr.top, (rr.right - rr.left - 24.0).max(40.0), row_h - 2.0, UiAction::AiLoadChat(chat.id));
                push_hit(app, cx, sc, trash_r.left, trash_r.top, 20.0, row_h - 2.0, del_act);
            }
        }
        if pop_h > 42.0 {
            let clr_r = rect(pop_r.left + 6.0, pop_r.bottom - 24.0, pop_r.right - 6.0, pop_r.bottom - 4.0);
            let (ch, _) = app.control_anim(action_control_id(&UiAction::AiDeleteAllSavedChats));
            fill_rounded(dc, clr_r, 7.0, if app.ai_confirm_clear_history { rgba(244, 63, 94, 0.42 * hf) } else { rgba(255, 255, 255, lerp(0.06, 0.14, ch) * hf) });
            let clr_lbl = if app.ai_confirm_clear_history { "Click Again to Confirm Clear All History" } else { "Clear All Saved History" };
            draw_text_aligned(dc, &gpu.styles.caption, clr_lbl, clr_r, rgba(254, 205, 211, 0.92 * hf), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if app.ai_show_history_menu {
                push_hit(app, cx, sc, clr_r.left, clr_r.top, clr_r.right - clr_r.left, 20.0, UiAction::AiDeleteAllSavedChats);
            }
        }
    }
    dc.PopAxisAlignedClip();
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_ai_model_popover(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    interactive: bool,
    accent: (f32, f32, f32),
) {
    let (acc_r, acc_g, acc_b) = accent;
    let inner_l = x + 6.0;
    let model_bloom = app.model_menu_t.value.clamp(0.0, 1.0);
    if interactive && app.lightbox_target.is_none() && (app.ai_show_model_menu || model_bloom > 0.04) {
        let (models, active_id) = match app.ai_mode {
            AiMode::Chat => (app.config.effective_chat_models(), app.config.ai_model.clone()),
            AiMode::Live => (app.config.effective_live_models(), app.config.ai_live_model.clone()),
        };
        let row_h = 24.0;
        let max_list_h = (h - 68.0).clamp(112.0, 224.0);
        let total_list_h = (models.len() as f32 * row_h).max(row_h);
        let vis_list_h = total_list_h.min(max_list_h);
        let footer_h = 28.0;
        let full_pop_h = 8.0 + vis_list_h + footer_h;
        let cur_pop_h = (full_pop_h * model_bloom).max(20.0);
        let mf = fade * model_bloom;
        let pop_w = 276.0_f32.min(w - 12.0);
        let pop_r = rect(inner_l, y + 26.0, inner_l + pop_w, y + 26.0 + cur_pop_h);
        fill_rounded(dc, rect(pop_r.left - 3.0, pop_r.top + 4.0, pop_r.right + 3.0, pop_r.bottom + 8.0), 16.0, rgba(0, 0, 0, 0.44 * mf));
        fill_rounded(dc, pop_r, 14.0, rgba(24, 24, 28, 0.98 * mf));

        app.ai_model_menu_max_scroll = (total_list_h - vis_list_h).max(0.0);
        app.ai_model_menu_scroll = app.ai_model_menu_scroll.clamp(0.0, app.ai_model_menu_max_scroll);
        app.ai_model_menu_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            pop_r.left,
            pop_r.top,
            pop_r.right,
            pop_r.bottom,
        ));

        let cur_list_h = (cur_pop_h - footer_h - 8.0).max(1.0);
        let list_vp = rect(pop_r.left + 4.0, pop_r.top + 4.0, pop_r.right - 4.0, pop_r.top + 4.0 + cur_list_h);
        dc.PushAxisAlignedClip(&list_vp, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        for (mi, m) in models.into_iter().enumerate() {
            let ry = list_vp.top + mi as f32 * row_h - app.ai_model_menu_scroll;
            if ry + row_h < list_vp.top || ry > list_vp.bottom {
                continue;
            }
            let rr = rect(list_vp.left + 2.0, ry, list_vp.right - 8.0, ry + row_h - 2.0);
            let sel = m == active_id;
            if sel {
                fill_rounded(dc, rr, 7.0, rgba_f(acc_r, acc_g, acc_b, 0.24 * mf));
            }
            let disp_name = m.trim();
            let badge = crate::widgets::gemini::model_health_badge(&m);
            let lbl_row = if sel {
                format!("✓ {disp_name}")
            } else {
                disp_name.to_string()
            };
            let lbl_right = if badge.is_some() { rr.right - 56.0 } else { rr.right - 6.0 };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &lbl_row,
                rect(rr.left + 8.0, rr.top, lbl_right, rr.bottom),
                if sel {
                    rgba(255, 255, 255, mf)
                } else if badge.is_some() {
                    rgba(156, 163, 175, 0.72 * mf)
                } else {
                    rgba(226, 226, 232, 0.88 * mf)
                },
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if let Some(b_txt) = badge {
                let b_col = if b_txt == "Quota 0" {
                    rgba(251, 191, 36, 0.88 * mf)
                } else {
                    rgba(248, 113, 113, 0.88 * mf)
                };
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    b_txt,
                    rect(rr.right - 56.0, rr.top, rr.right - 6.0, rr.bottom),
                    b_col,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            }
            let hit_top = rr.top.max(list_vp.top);
            let hit_bot = rr.bottom.min(list_vp.bottom);
            if app.ai_show_model_menu && hit_bot - hit_top >= 6.0 {
                push_hit(app, cx, sc, rr.left, hit_top, rr.right - rr.left, hit_bot - hit_top, UiAction::AiSelectModel(m));
            }
        }
        if app.ai_model_menu_max_scroll > 1.0 && vis_list_h > 20.0 {
            let tr_h = vis_list_h - 4.0;
            let th_h = (tr_h * (vis_list_h / total_list_h)).clamp(16.0, tr_h);
            let ty = list_vp.top + 2.0 + (app.ai_model_menu_scroll / app.ai_model_menu_max_scroll) * (tr_h - th_h);
            fill_rounded(dc, rect(pop_r.right - 5.5, ty, pop_r.right - 2.5, ty + th_h), 1.5, rgba(255, 255, 255, 0.26 * mf));
        }
        dc.PopAxisAlignedClip();

        if cur_pop_h > 44.0 {
            let ref_y = pop_r.bottom - 26.0;
            let ref_r = rect(pop_r.left + 6.0, ref_y, pop_r.right - 6.0, pop_r.bottom - 5.0);
            fill_rounded(dc, ref_r, 7.0, rgba(255, 255, 255, 0.08 * mf));
            let ref_lbl = if app.ai_models_busy {
                "Fetching All Live Models..."
            } else {
                "↻ Refresh Live Gemini Models"
            };
            draw_text_aligned(dc, &gpu.styles.caption, ref_lbl, ref_r, rgba_f(acc_r, acc_g, acc_b, 0.95 * mf), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            if app.ai_show_model_menu {
                push_hit(app, cx, sc, ref_r.left, ref_r.top, ref_r.right - ref_r.left, 21.0, UiAction::AiRefreshModels);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_ai_live_panel(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    allow_hits: bool,
    accent: (f32, f32, f32),
) {
    let (_acc_r, _acc_g, _acc_b) = accent;
    let inner_l = x + 8.0;
    let inner_r = x + w - 8.0;
    let top = y + 30.0;
    let bot_controls_y = y + h - 40.0;
    let ls = app.live_state.clone();
    let amp = ls.voice_amp.clamp(0.0, 1.0);

    // Top Status & Voice Pulse Card + Screen Share Preview Thumbnail
    let card_r = rect(inner_l, top, inner_r, top + 84.0);
    fill_rounded(
        dc,
        card_r,
        16.0,
        if ls.active {
            rgba(52, 211, 153, (0.08 + 0.06 * amp) * fade)
        } else {
            rgba(255, 255, 255, 0.075 * fade)
        },
    );

    let orb_cx = card_r.left + 42.0;
    let orb_cy = (card_r.top + card_r.bottom) * 0.5;
    let orb_col = match ls.conn_state {
        LiveConnectionState::Speaking => rgba(56, 189, 248, fade),
        LiveConnectionState::Listening => rgba(52, 211, 153, fade),
        LiveConnectionState::Connecting => rgba(251, 191, 36, fade),
        LiveConnectionState::Error => rgba(244, 63, 94, fade),
        LiveConnectionState::Idle => rgba(160, 174, 192, 0.72 * fade),
    };
    let ring_r = 19.0 + amp * 9.0;
    paint_radial_glow(
        dc,
        orb_cx,
        orb_cy,
        ring_r + 6.0,
        ring_r + 6.0,
        rgba_f(orb_col.r, orb_col.g, orb_col.b, if ls.active { 0.36 + 0.30 * amp } else { 0.14 } * fade),
    );
    fill_rounded(
        dc,
        rect(orb_cx - 14.0, orb_cy - 14.0, orb_cx + 14.0, orb_cy + 14.0),
        14.0,
        rgba_f(orb_col.r, orb_col.g, orb_col.b, if ls.active { 0.90 } else { 0.25 } * fade),
    );
    draw_vector_mic(dc, orb_cx, orb_cy, rgba(14, 18, 22, fade));

    let has_prev = ls.active && app.live_screen_pref && gpu.live_preview_bmp.is_some();
    let prev_w = 120.0_f32;
    let txt_r = if has_prev || app.live_screen_pref {
        card_r.right - prev_w - 16.0
    } else {
        card_r.right - 12.0
    };
    draw_text_aligned(
        dc,
        &gpu.styles.title,
        ls.conn_state.label(),
        rect(orb_cx + 26.0, card_r.top + 14.0, txt_r, card_r.top + 38.0),
        rgba(255, 255, 255, 0.96 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    let sub_msg = if let Some(err) = &ls.last_error {
        err.clone()
    } else if ls.active {
        format!(
            "{} · Audio{} · Frames sent: {}",
            shorten_model_name(&ls.model_used),
            if ls.mic_muted { " (Muted)" } else { " (AR + EN)" },
            ls.frames_sent
        )
    } else {
        "Real-time voice + screen share over Gemini Live WebSocket.".into()
    };
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &sub_msg,
        rect(orb_cx + 26.0, card_r.top + 40.0, txt_r, card_r.bottom - 10.0),
        if ls.last_error.is_some() {
            rgba(252, 165, 165, fade)
        } else {
            rgba(255, 255, 255, 0.60 * fade)
        },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        false,
    );

    if has_prev || app.live_screen_pref {
        let pv_r = rect(card_r.right - prev_w - 8.0, card_r.top + 8.0, card_r.right - 8.0, card_r.bottom - 8.0);
        fill_rounded(dc, pv_r, 8.0, rgba(12, 14, 18, 0.9 * fade));
        if let Some(bmp) = &gpu.live_preview_bmp {
            draw_rounded_bitmap(dc, bmp, pv_r, 8.0, fade);
            let badge = rect(pv_r.left + 4.0, pv_r.top + 4.0, pv_r.left + 58.0, pv_r.top + 18.0);
            fill_rounded(dc, badge, 4.0, rgba(16, 185, 129, 0.85 * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "LIVE SCR", badge, rgba(10, 20, 14, fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        } else {
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Screen Share\nReady",
                pv_r,
                rgba(255, 255, 255, 0.52 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
            );
        }
    }

    // Live Captions Stream Box
    let cap_box = rect(inner_l, card_r.bottom + 10.0, inner_r, bot_controls_y - 10.0);
    fill_rounded(dc, cap_box, 12.0, rgba(255, 255, 255, 0.03 * fade));
    if ls.user_transcript.is_empty() && ls.ai_transcript.is_empty() {
        draw_text_aligned(
            dc,
            &gpu.styles.body,
            if ls.active {
                "Speak naturally in Arabic or English — interrupt anytime."
            } else {
                "Click Start Live to talk with Gemini about whatever is on your screen."
            },
            cap_box,
            rgba(255, 255, 255, 0.45 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            false,
        );
    } else {
        let mut cy = cap_box.top + 10.0;
        if !ls.user_transcript.is_empty() {
            let u_txt = format!("You: {}", ls.user_transcript);
            let uh = measure_wrapped_height(gpu, &gpu.styles.small, &u_txt, w - 36.0);
            draw_wrapped_text_rtl(
                dc,
                &gpu.styles.small,
                &u_txt,
                rect(cap_box.left + 10.0, cy, cap_box.right - 10.0, cy + uh + 4.0),
                rgba(167, 243, 208, 0.90 * fade),
                contains_arabic_rtl(&ls.user_transcript),
            );
            cy += uh + 8.0;
        }
        if !ls.ai_transcript.is_empty() {
            let a_txt = format!("Gemini: {}", ls.ai_transcript);
            draw_wrapped_text_rtl(
                dc,
                &gpu.styles.body,
                &a_txt,
                rect(cap_box.left + 10.0, cy, cap_box.right - 10.0, cap_box.bottom - 8.0),
                rgba(255, 255, 255, 0.95 * fade),
                contains_arabic_rtl(&ls.ai_transcript),
            );
        }
    }

    // Bottom Action Bar: Start/End Live, Screen Share ON/OFF, Mute Mic
    let btn_gap = 8.0;
    let total_bw = inner_r - inner_l;
    let w_main = (total_bw * 0.40).max(120.0);
    let w_scr = (total_bw * 0.34).max(110.0);
    let w_mute = (total_bw - w_main - w_scr - btn_gap * 2.0).max(80.0);

    let r_main = rect(inner_l, bot_controls_y, inner_l + w_main, bot_controls_y + 34.0);
    let (mh, _) = app.control_anim(action_control_id(&UiAction::AiLiveToggle));
    fill_rounded(
        dc,
        r_main,
        17.0,
        if ls.active {
            rgba(244, 63, 94, lerp(0.76, 0.92, mh) * fade)
        } else {
            rgba(16, 185, 129, lerp(0.72, 0.90, mh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        if ls.active { "End Live" } else { "Start Live" },
        r_main,
        rgba(255, 255, 255, fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if allow_hits {
        push_hit(app, cx, sc, r_main.left, r_main.top, w_main, 34.0, UiAction::AiLiveToggle);
    }

    let r_scr = rect(r_main.right + btn_gap, bot_controls_y, r_main.right + btn_gap + w_scr, bot_controls_y + 34.0);
    let (sh, _) = app.control_anim(action_control_id(&UiAction::AiLiveToggleScreenShare));
    fill_rounded(
        dc,
        r_scr,
        17.0,
        if app.live_screen_pref {
            rgba(56, 189, 248, lerp(0.22, 0.34, sh) * fade)
        } else {
            rgba(255, 255, 255, lerp(0.08, 0.16, sh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        if app.live_screen_pref { "Screen Share: ON" } else { "Screen Share: OFF" },
        r_scr,
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if allow_hits {
        push_hit(app, cx, sc, r_scr.left, r_scr.top, w_scr, 34.0, UiAction::AiLiveToggleScreenShare);
    }

    let r_mute = rect(r_scr.right + btn_gap, bot_controls_y, inner_r, bot_controls_y + 34.0);
    let (muh, _) = app.control_anim(action_control_id(&UiAction::AiLiveToggleMicMute));
    fill_rounded(
        dc,
        r_mute,
        17.0,
        if ls.mic_muted {
            rgba(251, 191, 36, lerp(0.32, 0.48, muh) * fade)
        } else {
            rgba(255, 255, 255, lerp(0.08, 0.16, muh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        if ls.mic_muted { "Unmute Mic" } else { "Mute Mic" },
        r_mute,
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if allow_hits {
        push_hit(app, cx, sc, r_mute.left, r_mute.top, w_mute, 34.0, UiAction::AiLiveToggleMicMute);
    }
}

fn shorten_model_name(m: &str) -> String {
    m.trim().trim_start_matches("models/").to_string()
}

unsafe fn measure_md_block_height(gpu: &GpuRenderer, blk: &MdBlock, max_w: f32) -> f32 {
    match blk {
        MdBlock::Heading { text, .. } => {
            let (plain, _) = parse_inline_styles(text);
            measure_wrapped_height(gpu, &gpu.styles.bold, &plain, max_w) + 8.0
        }
        MdBlock::Bullet { text, .. } => {
            let (plain, _) = parse_inline_styles(text);
            measure_wrapped_height(gpu, &gpu.styles.body, &plain, (max_w - 16.0).max(60.0)) + 5.0
        }
        MdBlock::Paragraph { text, .. } => {
            let (plain, _) = parse_inline_styles(text);
            measure_wrapped_height(gpu, &gpu.styles.body, &plain, max_w) + 7.0
        }
        MdBlock::MathBlock { expr } => {
            let mh = measure_wrapped_height(gpu, &gpu.styles.bold, expr, (max_w - 24.0).max(80.0));
            (mh + 14.0).max(28.0) + 8.0
        }
        MdBlock::Code { code, .. } => {
            let code_h = measure_wrapped_height(gpu, &gpu.styles.mono, code, (max_w - 16.0).max(80.0));
            (code_h + 30.0).max(42.0) + 8.0
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_md_block(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    blk: &MdBlock,
    clip_t: f32,
    clip_b: f32,
    fade: f32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    interactive: bool,
) {
    match blk {
        MdBlock::Heading { text, rtl, .. } => {
            let (plain, _) = parse_inline_styles(text);
            let h = measure_wrapped_height(gpu, &gpu.styles.bold, &plain, w);
            draw_wrapped_text_rtl(
                dc,
                &gpu.styles.bold,
                &plain,
                rect(x, y, x + w, y + h + 4.0),
                rgba_f(lerp(1.0, acc_r, 0.25), lerp(1.0, acc_g, 0.25), lerp(1.0, acc_b, 0.25), 0.98 * fade),
                *rtl,
            );
        }
        MdBlock::Bullet { text, rtl } => {
            let (plain, bold_spans) = parse_inline_styles(text);
            let inner_w = (w - 16.0).max(60.0);
            let h = measure_wrapped_height(gpu, &gpu.styles.body, &plain, inner_w);
            let dot_x = if *rtl { x + w - 7.0 } else { x + 6.0 };
            dc.FillEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2::new(dot_x, y + 8.0),
                    radiusX: 2.0,
                    radiusY: 2.0,
                },
                &dc.CreateSolidColorBrush(&rgba_f(acc_r, acc_g, acc_b, 0.85 * fade), None).unwrap(),
            );
            let text_r = if *rtl {
                rect(x, y, x + w - 16.0, y + h + 4.0)
            } else {
                rect(x + 16.0, y, x + w, y + h + 4.0)
            };
            draw_styled_layout_rtl(
                gpu,
                dc,
                &gpu.styles.body,
                &plain,
                &bold_spans,
                text_r,
                rgba(255, 255, 255, 0.93 * fade),
                *rtl,
            );
        }
        MdBlock::Paragraph { text, rtl } => {
            let (plain, bold_spans) = parse_inline_styles(text);
            let h = measure_wrapped_height(gpu, &gpu.styles.body, &plain, w);
            draw_styled_layout_rtl(
                gpu,
                dc,
                &gpu.styles.body,
                &plain,
                &bold_spans,
                rect(x, y, x + w, y + h + 4.0),
                rgba(255, 255, 255, 0.92 * fade),
                *rtl,
            );
        }
        MdBlock::MathBlock { expr } => {
            let mh = measure_wrapped_height(gpu, &gpu.styles.bold, expr, (w - 24.0).max(80.0));
            let box_h = (mh + 14.0).max(28.0);
            let mr = rect(x, y, x + w, y + box_h);
            fill_rounded(dc, mr, 9.0, rgba(255, 255, 255, 0.065 * fade));
            fill_rounded(dc, rect(x + 2.0, y + 6.0, x + 5.0, y + box_h - 6.0), 1.5, rgba_f(acc_r, acc_g, acc_b, 0.85 * fade));
            draw_wrapped_text_rtl(
                dc,
                &gpu.styles.bold,
                expr,
                rect(x + 12.0, y + 7.0, x + w - 10.0, y + box_h - 5.0),
                rgba(240, 248, 255, 0.96 * fade),
                false,
            );
        }
        MdBlock::Code { lang, code, block_idx } => {
            let code_h = measure_wrapped_height(gpu, &gpu.styles.mono, code, (w - 16.0).max(80.0));
            let box_h = (code_h + 30.0).max(42.0);
            let cr = rect(x, y, x + w, y + box_h);
            fill_rounded(dc, cr, 11.0, rgba(255, 255, 255, 0.070 * fade));

            // Top bar with language + Copy button
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                lang,
                rect(x + 10.0, y + 3.0, x + 120.0, y + 20.0),
                rgba(255, 255, 255, 0.50 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            let copy_r = rect(x + w - 54.0, y + 3.0, x + w - 6.0, y + 20.0);
            let (ch, _) = app.control_anim(action_control_id(&UiAction::AiCopyCodeBlock(*block_idx)));
            fill_rounded(dc, copy_r, 6.0, rgba(255, 255, 255, lerp(0.08, 0.20, ch) * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Copy",
                copy_r,
                rgba(255, 255, 255, lerp(0.76, 0.98, ch) * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive && copy_r.bottom > clip_t && copy_r.top < clip_b {
                let ht = copy_r.top.max(clip_t);
                let hb = copy_r.bottom.min(clip_b);
                if hb > ht {
                    push_hit(app, cx, sc, copy_r.left, ht, 48.0, hb - ht, UiAction::AiCopyCodeBlock(*block_idx));
                }
            }

            draw_text_scrolled(
                dc,
                &gpu.styles.mono,
                code,
                rect(x + 10.0, y + 23.0, x + w - 8.0, y + box_h - 4.0),
                rgba(218, 234, 255, 0.92 * fade),
            );
        }
    }
}

// =================================================================================================
// Page 3: Frameless Egypt Prayer Times + Consistent Timestamps + Refined Solar Day Arc
// =================================================================================================

unsafe fn draw_page_prayer(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    _cx: f32,
    _sc: f32,
    x: f32,
    y_in: f32,
    w: f32,
    h: f32,
    fade: f32,
    _interactive: bool,
) {
    let Some(snap) = app.prayer.snapshot.clone() else {
        return;
    };

    let st = GetLocalTime();
    let now_secs = (st.wHour as i32) * 3600 + (st.wMinute as i32) * 60 + (st.wSecond as i32);
    let hijri = gregorian_to_hijri(st.wYear as i32, st.wMonth as u32, st.wDay as u32);
    let city_ar = localize_city_ar(&app.config.prayer.city);
    let (qibla_deg, qibla_dir) = qibla_bearing(app.config.prayer.latitude, app.config.prayer.longitude);
    let qibla_ar = qibla_dir_ar(qibla_dir);

    // Calm poetic RTL split: Right Column (RTL Start) Hero Next Prayer, Left Column (RTL End) 5-Prayer Timeline
    let hero_w = (w * 0.44).clamp(210.0, 265.0);
    let hero_x = x + w - hero_w - 4.0;
    let list_w = (hero_x - x - 22.0).max(190.0);
    let list_x = x + 4.0;

    let emerald = rgba(52, 211, 153, fade);
    let mint = rgba(167, 243, 208, 0.90 * fade);

    // Soft nocturnal moonlight / emerald ambient glow anchored behind Arabic RTL Hero side
    paint_radial_glow(
        dc,
        hero_x + hero_w * 0.58,
        y_in + h * 0.44,
        hero_w * 0.72,
        h * 0.62,
        rgba(16, 185, 129, 0.14 * fade),
    );
    paint_radial_glow(
        dc,
        hero_x + hero_w * 0.42,
        y_in + h * 0.34,
        hero_w * 0.45,
        h * 0.40,
        rgba(167, 243, 208, 0.06 * fade),
    );

    // =========================================================================
    // RTL RIGHT COLUMN: Graceful Arabic Hero Next Prayer + Hijri + Countdown + Qibla
    // =========================================================================
    let hero_h = 186.0_f32.min(h);
    let y = y_in + ((h - hero_h) * 0.46).max(2.0);

    let hdr_txt = if snap.next_is_tomorrow {
        format!("{city_ar}  ·  {} (غداً)", hijri.format_short_ar())
    } else {
        format!("{city_ar}  ·  {}", hijri.format_short_ar())
    };
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &hdr_txt,
        rect(hero_x, y + 4.0, hero_x + hero_w, y + 23.0),
        mint,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        "الصلاة القادمة",
        rect(hero_x, y + 23.0, hero_x + hero_w, y + 40.0),
        rgba(255, 255, 255, 0.48 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    // Classic-Modern Display Arabic Calligraphic Prayer Name (Sakkal Majalla)
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_hero,
        snap.next_prayer.label_ar(),
        rect(hero_x, y + 36.0, hero_x + hero_w, y + 84.0),
        rgba(255, 255, 255, 0.99 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let next_time_ar = snap.next_entry.format_12h_ar();
    let cd_ar = snap.format_countdown_ar();
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_body,
        &next_time_ar,
        rect(hero_x + hero_w * 0.50, y + 88.0, hero_x + hero_w, y + 110.0),
        rgba(255, 255, 255, 0.92 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &cd_ar,
        rect(hero_x, y + 88.0, hero_x + hero_w * 0.56, y + 110.0),
        emerald,
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );

    // Serene RTL progress filament (fills from Right -> Left)
    let progress = snap.interval_progress(now_secs);
    let pb_y = y + 123.0;
    let pb_w = (hero_w - 4.0).max(80.0);
    let pb_r = hero_x + hero_w;
    let fill_w = (pb_w * progress).max(6.0);
    fill_rounded(
        dc,
        rect(pb_r - pb_w, pb_y, pb_r, pb_y + 3.2),
        1.6,
        rgba(255, 255, 255, 0.11 * fade),
    );
    fill_rounded(
        dc,
        rect(pb_r - fill_w, pb_y, pb_r, pb_y + 3.2),
        1.6,
        rgba(52, 211, 153, 0.95 * fade),
    );
    paint_radial_glow(
        dc,
        pb_r - fill_w,
        pb_y + 1.6,
        8.0,
        6.0,
        rgba(110, 231, 183, 0.50 * fade),
    );

    // Poetic calm Arabic footer: Sunrise & Qibla angle
    let sunrise_entry = snap.schedule.entries[1];
    let info_y = y + 144.0;
    let sun_txt = format!("الشروق {}", sunrise_entry.format_12h_ar());
    draw_vector_sun(dc, hero_x + hero_w - 7.0, info_y + 9.0, rgba(253, 224, 71, 0.80 * fade));
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &sun_txt,
        rect(hero_x + hero_w * 0.44, info_y, hero_x + hero_w - 18.0, info_y + 19.0),
        rgba(255, 255, 255, 0.62 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let q_txt = to_arabic_digits(&format!("{:.0} درجة · {qibla_ar}", qibla_deg.round()));
    draw_vector_qibla(dc, hero_x + 7.0, info_y + 9.0, qibla_deg as f32, mint);
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &q_txt,
        rect(hero_x + 17.0, info_y, hero_x + hero_w * 0.54, info_y + 19.0),
        rgba(255, 255, 255, 0.70 * fade),
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );

    // Whisper-thin vertical hairline divider
    if let Ok(div) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.065 * fade), None) {
        let div_x = hero_x - 12.0;
        dc.DrawLine(
            Vector2::new(div_x, y_in + 16.0),
            Vector2::new(div_x, y_in + h - 16.0),
            &div,
            0.9,
            None,
        );
    }

    // =========================================================================
    // RTL LEFT COLUMN: Serene Minimal 5-Prayer Arabic Schedule
    // =========================================================================
    let fard: [PrayerEntry; 5] = [
        snap.schedule.entries[0], // الفجر
        snap.schedule.entries[2], // الظهر
        snap.schedule.entries[3], // العصر
        snap.schedule.entries[4], // المغرب
        snap.schedule.entries[5], // العشاء
    ];
    let row_h = 31.0_f32;
    let row_gap = 5.5_f32;
    let list_h = 5.0 * row_h + 4.0 * row_gap;
    let list_y = y_in + ((h - list_h) * 0.5).max(4.0);
    let pulse = 0.55 + 0.45 * (app.spinner_radians * 1.4).sin();

    for (i, entry) in fard.iter().enumerate() {
        let ry = list_y + i as f32 * (row_h + row_gap);
        let row_r = rect(list_x, ry, list_x + list_w, ry + row_h);
        let is_next = entry.kind == snap.next_prayer;
        let is_passed = !snap.next_is_tomorrow && entry.seconds_since_midnight <= now_secs;

        if is_next {
            paint_radial_glow(
                dc,
                list_x + list_w * 0.5,
                ry + row_h * 0.5,
                list_w * 0.55,
                row_h * 0.9,
                rgba(16, 185, 129, (0.14 + 0.05 * pulse) * fade),
            );
            fill_rounded(dc, row_r, 12.0, rgba(16, 185, 129, (0.16 + 0.05 * pulse) * fade));
        } else {
            fill_rounded(
                dc,
                row_r,
                11.0,
                rgba(255, 255, 255, if is_passed { 0.014 } else { 0.032 } * fade),
            );
        }

        // Vector icon sits on RTL Right edge
        let icon_col = if is_next {
            rgba(110, 231, 183, fade)
        } else if is_passed {
            rgba(255, 255, 255, 0.30 * fade)
        } else {
            rgba(255, 255, 255, 0.74 * fade)
        };
        draw_prayer_kind_icon(dc, entry.kind, list_x + list_w - 17.0, ry + row_h * 0.5, icon_col);

        let name_col = if is_next {
            rgba(236, 253, 245, 0.98 * fade)
        } else if is_passed {
            rgba(255, 255, 255, 0.38 * fade)
        } else {
            rgba(255, 255, 255, 0.88 * fade)
        };
        draw_text_aligned_rtl(
            dc,
            if is_next { &gpu.styles.ar_title } else { &gpu.styles.ar_body },
            entry.kind.label_ar(),
            rect(list_x + 76.0, ry, list_x + list_w - 30.0, ry + row_h),
            name_col,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );

        let time_col = if is_next {
            rgba(167, 243, 208, fade)
        } else if is_passed {
            rgba(255, 255, 255, 0.34 * fade)
        } else {
            rgba(255, 255, 255, 0.76 * fade)
        };
        let tm_ar = entry.format_12h_ar();
        let time_left = if is_next { list_x + 22.0 } else { list_x + 12.0 };
        draw_text_aligned_rtl(
            dc,
            &gpu.styles.ar_body,
            &tm_ar,
            rect(time_left, ry, list_x + 92.0, ry + row_h),
            time_col,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            true,
        );

        if is_next {
            let dot_x = list_x + 12.0;
            let dot_y = ry + row_h * 0.5;
            paint_radial_glow(dc, dot_x, dot_y, 7.0, 7.0, rgba(52, 211, 153, 0.55 * pulse * fade));
            fill_rounded(
                dc,
                rect(dot_x - 3.0, dot_y - 3.0, dot_x + 3.0, dot_y + 3.0),
                3.0,
                rgba(110, 231, 183, (0.78 + 0.22 * pulse) * fade),
            );
        }
    }
}

unsafe fn draw_vector_qibla(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    deg: f32,
    color: D2D1_COLOR_F,
) {
    if let Ok(br) = dc.CreateSolidColorBrush(&color, None) {
        let rim = rgba_f(color.r, color.g, color.b, color.a * 0.45);
        if let Ok(rbr) = dc.CreateSolidColorBrush(&rim, None) {
            dc.DrawEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy),
                    radiusX: 5.5,
                    radiusY: 5.5,
                },
                &rbr,
                1.0,
                None,
            );
        }
        let rad = (deg - 90.0).to_radians();
        let nx = cx + rad.cos() * 4.2;
        let ny = cy + rad.sin() * 4.2;
        dc.DrawLine(Vector2::new(cx, cy), Vector2::new(nx, ny), &br, 1.4, None);
    }
}

unsafe fn draw_prayer_kind_icon(
    dc: &ID2D1DeviceContext,
    kind: PrayerKind,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) {
    let Ok(br) = dc.CreateSolidColorBrush(&color, None) else {
        return;
    };
    match kind {
        PrayerKind::Fajr => {
            // Horizon line + rising half-sun
            dc.DrawLine(Vector2::new(cx - 5.5, cy + 2.5), Vector2::new(cx + 5.5, cy + 2.5), &br, 1.3, None);
            dc.DrawEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy + 1.0),
                    radiusX: 2.8,
                    radiusY: 2.2,
                },
                &br,
                1.2,
                None,
            );
            dc.DrawLine(Vector2::new(cx, cy - 4.5), Vector2::new(cx, cy - 2.4), &br, 1.2, None);
        }
        PrayerKind::Sunrise | PrayerKind::Dhuhr => {
            draw_vector_sun(dc, cx, cy, color);
        }
        PrayerKind::Asr => {
            // Afternoon low sun with diagonal ray
            dc.DrawEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy),
                    radiusX: 2.6,
                    radiusY: 2.6,
                },
                &br,
                1.25,
                None,
            );
            for a in [0.6_f32, 2.2, 3.8, 5.2] {
                dc.DrawLine(
                    Vector2::new(cx + a.cos() * 4.2, cy + a.sin() * 4.2),
                    Vector2::new(cx + a.cos() * 5.6, cy + a.sin() * 5.6),
                    &br,
                    1.1,
                    None,
                );
            }
        }
        PrayerKind::Maghrib => {
            // Sunset horizon + subtle dip
            dc.DrawLine(Vector2::new(cx - 5.5, cy + 1.5), Vector2::new(cx + 5.5, cy + 1.5), &br, 1.3, None);
            dc.DrawEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy + 0.5),
                    radiusX: 2.6,
                    radiusY: 2.0,
                },
                &br,
                1.2,
                None,
            );
            dc.DrawLine(Vector2::new(cx - 2.0, cy + 4.0), Vector2::new(cx + 2.0, cy + 4.0), &br, 1.1, None);
        }
        PrayerKind::Isha => {
            draw_vector_crescent(dc, cx, cy, color);
        }
    }
}

// =================================================================================================
// Page 4: Studio (Ambient Focus Sounds + Quick Screen/GIF Recorder)
// =================================================================================================

unsafe fn draw_inline_chip_row<T: Copy + PartialEq>(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    items: &[(T, &str, UiAction)],
    selected: T,
    fade: f32,
    interactive: bool,
) {
    let n = items.len().max(1) as f32;
    fill_rounded(dc, rect(x, y, x + w, y + h), h * 0.5, rgba(255, 255, 255, 0.055 * fade));
    let item_w = (w - 4.0) / n;
    let base_tx = notch_base_tx(app, cx, sc);
    for (idx, (val, lbl, act)) in items.iter().enumerate() {
        let ix = x + 2.0 + idx as f32 * item_w;
        let ir = rect(ix, y + 2.0, ix + item_w, y + h - 2.0);
        let sel = *val == selected;
        let (hov, prs) = app.control_anim(action_control_id(act));
        dc.SetTransform(&(scale_around_point(ix + item_w * 0.5, y + h * 0.5, button_tactile_scale(hov, prs)) * base_tx));
        if sel {
            fill_rounded(dc, ir, (h - 4.0) * 0.5, rgba(255, 255, 255, 0.16 * fade));
        } else if hov > 0.03 {
            fill_rounded(dc, ir, (h - 4.0) * 0.5, rgba(255, 255, 255, 0.06 * hov * fade));
        }
        draw_text_aligned(
            dc,
            if sel { &gpu.styles.bold } else { &gpu.styles.caption },
            lbl,
            ir,
            rgba(255, 255, 255, if sel { 0.96 } else { lerp(0.54, 0.88, hov) } * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        dc.SetTransform(&base_tx);
        if interactive {
            push_hit(app, cx, sc, ix, y, item_w, h, act.clone());
        }
    }
}

unsafe fn draw_page_record(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y_in: f32,
    w: f32,
    h: f32,
    fade: f32,
    interactive: bool,
) {
    let acc = harmonized_accent(app);
    let (acc_r, acc_g, acc_b) = acc;
    let base_tx = notch_base_tx(app, cx, sc);
    let bar_h = 26.0;
    let rec = app.config.recorder.clone();

    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        "Screen & GIF Recorder",
        rect(x, y_in + 2.0, x + w - 140.0, y_in + 2.0 + bar_h),
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    let rbadge_lbl = if app.rec_state.active {
        format!("● REC  {} · {}fps", rec.format.short_label(), rec.fps.value())
    } else {
        format!("{} · {} · {}fps", rec.format.short_label(), rec.resolution.short_label(), rec.fps.value())
    };
    let rbadge_r = rect(x + w - 134.0, y_in + 3.0, x + w, y_in + bar_h + 1.0);
    fill_rounded(
        dc,
        rbadge_r,
        12.0,
        if app.rec_state.active {
            rgba(244, 63, 94, 0.24 * fade)
        } else {
            rgba(255, 255, 255, 0.06 * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &rbadge_lbl,
        rbadge_r,
        if app.rec_state.active {
            rgba(254, 205, 211, 0.98 * fade)
        } else {
            rgba(255, 255, 255, 0.68 * fade)
        },
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    let body_y = y_in + bar_h + 12.0;
    let body_h = (h - bar_h - 14.0).max(130.0);
    let left_w = 150.0_f32;
    let right_x = x + left_w + 18.0;
    let right_w = (x + w - right_x).max(220.0);

    // 1. Prominent Apple Record Ring Anchor (morphs cleanly circle -> rounded square on record)
    let btn_cx = x + left_w * 0.5;
    let btn_cy = body_y + body_h * 0.44;
    let is_counting = app.rec_countdown_until_ms.is_some();
    let is_rec = app.rec_state.active;
    let (rec_act, ring_col, inner_r, inner_rad) = if is_counting {
        (UiAction::RecorderCancelCountdown, rgba(251, 113, 133, 0.85 * fade), 11.0, 4.0)
    } else if is_rec {
        (UiAction::RecorderStop, rgba(244, 63, 94, 0.92 * fade), 11.5, 4.5)
    } else {
        (UiAction::RecorderStart, rgba(255, 255, 255, 0.34 * fade), 21.0, 21.0)
    };
    let (rhov, rprs) = app.control_anim(action_control_id(&rec_act));
    paint_radial_glow(
        dc,
        btn_cx,
        btn_cy,
        42.0,
        42.0,
        rgba(244, 63, 94, if is_rec || is_counting { 0.28 } else { lerp(0.10, 0.24, rhov) } * fade),
    );
    dc.SetTransform(&(scale_around_point(btn_cx, btn_cy, button_tactile_scale(rhov, rprs)) * base_tx));
    stroke_rounded(
        dc,
        rect(btn_cx - 28.0, btn_cy - 28.0, btn_cx + 28.0, btn_cy + 28.0),
        28.0,
        ring_col,
        2.4,
    );
    fill_rounded(
        dc,
        rect(btn_cx - inner_r, btn_cy - inner_r, btn_cx + inner_r, btn_cy + inner_r),
        inner_rad,
        rgba(244, 63, 94, lerp(0.88, 1.0, rhov) * fade),
    );
    if is_counting {
        if let Some(until) = app.rec_countdown_until_ms {
            let d = ((until.saturating_sub(get_tick_ms()) + 999) / 1000).clamp(1, 3);
            draw_per_digit_odometer(gpu, dc, app, 107, &gpu.styles.title, &format!("{d}"), rect(btn_cx - 18.0, btn_cy - 18.0, btn_cx + 18.0, btn_cy + 18.0), rgba(255, 255, 255, fade), DWRITE_TEXT_ALIGNMENT_CENTER);
        }
    }
    dc.SetTransform(&base_tx);
    if interactive {
        push_hit(app, cx, sc, btn_cx - 30.0, btn_cy - 30.0, 60.0, 60.0, rec_act);
    }

    // Caption / Pause button below Apple Record ring
    let sub_y = btn_cy + 36.0;
    if is_rec {
        let secs = app.rec_state.elapsed_secs as u64;
        let p_act = UiAction::RecorderTogglePause;
        let (ph, _) = app.control_anim(action_control_id(&p_act));
        let pr = rect(btn_cx - 46.0, sub_y, btn_cx + 46.0, sub_y + 22.0);
        fill_rounded(dc, pr, 11.0, rgba(255, 255, 255, lerp(0.10, 0.18, ph) * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            if app.rec_state.paused { "▶" } else { "⏸" },
            rect(pr.left + 8.0, pr.top, pr.left + 32.0, pr.bottom),
            rgba(255, 255, 255, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        draw_per_digit_odometer(
            gpu,
            dc,
            app,
            107,
            &gpu.styles.caption,
            &format!("{:02}:{:02}", secs / 60, secs % 60),
            rect(pr.left + 30.0, pr.top, pr.right - 8.0, pr.bottom),
            rgba(255, 255, 255, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
        );
        if interactive {
            push_hit(app, cx, sc, pr.left, pr.top, 92.0, 22.0, p_act);
        }
    } else {
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            if is_counting {
                "Cancel"
            } else {
                match rec.target {
                    RecTarget::FullScreen => "Record Screen",
                    RecTarget::Region => "Select Region",
                    RecTarget::ActiveWindow => "Record Window",
                }
            },
            rect(x + 4.0, sub_y, x + left_w - 4.0, sub_y + 20.0),
            rgba(255, 255, 255, 0.62 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    }

    // Whisper hairline divider
    if let Ok(div) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.06 * fade), None) {
        dc.DrawLine(Vector2::new(right_x - 10.0, body_y + 6.0), Vector2::new(right_x - 10.0, body_y + body_h - 6.0), &div, 0.9, None);
    }

    // 2. Right Control Center Strip: Clean Target Segmented Bar + Format Pill
    let row1_y = body_y + 8.0;
    let fmt_w = 88.0;
    let tgt_w = (right_w - fmt_w - 10.0).max(150.0);
    draw_inline_chip_row(
        gpu,
        dc,
        app,
        cx,
        sc,
        right_x,
        row1_y,
        tgt_w,
        28.0,
        &[
            (RecTarget::FullScreen, "Screen", UiAction::RecorderSetTarget(RecTarget::FullScreen)),
            (RecTarget::Region, "Region", UiAction::RecorderSetTarget(RecTarget::Region)),
            (RecTarget::ActiveWindow, "Window", UiAction::RecorderSetTarget(RecTarget::ActiveWindow)),
        ],
        rec.target,
        fade,
        interactive,
    );
    draw_inline_chip_row(
        gpu,
        dc,
        app,
        cx,
        sc,
        right_x + tgt_w + 10.0,
        row1_y,
        fmt_w,
        28.0,
        &[
            (RecFormat::Mp4, "MP4", UiAction::RecorderSetFormat(RecFormat::Mp4)),
            (RecFormat::Gif, "GIF", UiAction::RecorderSetFormat(RecFormat::Gif)),
        ],
        rec.format,
        fade,
        interactive,
    );

    // 3. Minimal Borderless Option Chips (Cursor, Sys Audio, Mic, Hide Notch, 3s Timer, Auto Shelf)
    let row2_y = row1_y + 42.0;
    let toggles = [
        ("Cursor", rec.show_cursor, UiAction::RecorderToggleCursor),
        ("Sys Audio", rec.record_system_audio, UiAction::RecorderToggleSysAudio),
        ("Mic", rec.record_mic_audio, UiAction::RecorderToggleMicAudio),
        ("Hide Notch", rec.exclude_notch, UiAction::RecorderToggleExcludeNotch),
        ("3s Timer", rec.countdown_enabled, UiAction::RecorderToggleCountdown),
        ("Auto Shelf", rec.auto_add_shelf, UiAction::RecorderToggleAutoShelf),
    ];
    let chip_cols = 3;
    let chip_w = (right_w - 12.0) / 3.0;
    for (idx, (lbl, on, act)) in toggles.into_iter().enumerate() {
        let col = idx % chip_cols;
        let row = idx / chip_cols;
        let tx = right_x + col as f32 * (chip_w + 6.0);
        let ty = row2_y + row as f32 * 30.0;
        let tr = rect(tx, ty, tx + chip_w, ty + 24.0);
        let (thov, tprs) = app.control_anim(action_control_id(&act));
        dc.SetTransform(&(scale_around_point(tx + chip_w * 0.5, ty + 12.0, button_tactile_scale(thov, tprs)) * base_tx));
        if on || thov > 0.03 {
            fill_rounded(
                dc,
                tr,
                12.0,
                if on {
                    rgba_f(acc_r, acc_g, acc_b, lerp(0.18, 0.28, thov) * fade)
                } else {
                    rgba(255, 255, 255, 0.06 * thov * fade)
                },
            );
        }
        fill_rounded(
            dc,
            rect(tx + 9.0, ty + 9.5, tx + 14.0, ty + 14.5),
            2.5,
            if on { rgba_f(acc_r, acc_g, acc_b, fade) } else { rgba(255, 255, 255, 0.24 * fade) },
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            lbl,
            rect(tx + 18.0, ty, tx + chip_w - 4.0, ty + 24.0),
            rgba(255, 255, 255, if on { 0.96 } else { lerp(0.46, 0.84, thov) } * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        dc.SetTransform(&base_tx);
        if interactive {
            push_hit(app, cx, sc, tx, ty, chip_w, 24.0, act);
        }
    }

    // 4. Clean Compact Inline Resolution & FPS Bar at Bottom
    let row3_y = row2_y + 68.0;
    let fps_w = 114.0;
    let res_w = (right_w - fps_w - 10.0).max(140.0);
    draw_inline_chip_row(
        gpu,
        dc,
        app,
        cx,
        sc,
        right_x,
        row3_y,
        res_w,
        24.0,
        &[
            (RecResolution::R480p, "480p", UiAction::RecorderSetResolution(RecResolution::R480p)),
            (RecResolution::R720p, "720p", UiAction::RecorderSetResolution(RecResolution::R720p)),
            (RecResolution::R1080p, "1080p", UiAction::RecorderSetResolution(RecResolution::R1080p)),
            (RecResolution::Native, "Native", UiAction::RecorderSetResolution(RecResolution::Native)),
        ],
        rec.resolution,
        fade,
        interactive,
    );
    draw_inline_chip_row(
        gpu,
        dc,
        app,
        cx,
        sc,
        right_x + res_w + 10.0,
        row3_y,
        fps_w,
        24.0,
        &[
            (RecFps::Fps24, "24", UiAction::RecorderSetFps(RecFps::Fps24)),
            (RecFps::Fps30, "30", UiAction::RecorderSetFps(RecFps::Fps30)),
            (RecFps::Fps60, "60fps", UiAction::RecorderSetFps(RecFps::Fps60)),
        ],
        rec.fps,
        fade,
        interactive,
    );
}

unsafe fn draw_page_focus(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y_in: f32,
    w: f32,
    _h: f32,
    fade: f32,
    interactive: bool,
) {
    let acc = harmonized_accent(app);
    let (acc_r, acc_g, acc_b) = acc;
    let base_tx = notch_base_tx(app, cx, sc);
    let bar_h = 26.0;

    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        "Focus & Pomodoro",
        rect(x, y_in + 2.0, x + 150.0, y_in + 2.0 + bar_h),
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    // Daily Focus Stats Pill (persisted today mins + completed count + streak days)
    let today_str = AppState::today_date_string();
    let (today_mins, today_cnt) = if app.config.focus_stats_date == today_str {
        (app.config.focus_today_secs / 60, app.config.focus_today_sessions)
    } else {
        (0, 0)
    };
    let stats_txt = if app.config.focus_streak_days > 0 {
        format!("{}m · {} done · {}d streak", today_mins, today_cnt, app.config.focus_streak_days)
    } else {
        format!("Today {}m · {} done", today_mins, today_cnt)
    };

    let focus_playing = app.focus_sounds.is_playing();
    let deep_on = app.deep_focus_active;
    let deep_w = if deep_on { 94.0 } else { 88.0 };
    let fbadge_w = if focus_playing { 82.0 } else { 68.0 };
    let deep_r = rect(x + w - deep_w, y_in + 3.0, x + w, y_in + bar_h + 1.0);
    let fbadge_r = rect(deep_r.left - 6.0 - fbadge_w, y_in + 3.0, deep_r.left - 6.0, y_in + bar_h + 1.0);
    let stats_r = rect(x + 144.0, y_in + 3.0, (fbadge_r.left - 6.0).max(x + 150.0), y_in + bar_h + 1.0);

    if stats_r.right - stats_r.left > 72.0 {
        fill_rounded(dc, stats_r, 12.0, rgba(18, 18, 20, 0.92 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            &stats_txt,
            stats_r,
            rgba(255, 255, 255, 0.66 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    }

    let (fh, _) = app.control_anim(action_control_id(&UiAction::FocusTogglePlayPause));
    fill_rounded(
        dc,
        fbadge_r,
        12.0,
        if focus_playing {
            rgba_f(acc_r, acc_g, acc_b, lerp(0.22, 0.34, fh) * fade)
        } else {
            rgba(18, 18, 20, lerp(0.88, 1.0, fh) * fade)
        },
    );
    let fbadge_lbl = if focus_playing { "♫ Pause" } else { "♫ Play" };
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        fbadge_lbl,
        fbadge_r,
        rgba(255, 255, 255, if focus_playing { 0.96 } else { 0.74 } * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(app, cx, sc, fbadge_r.left, fbadge_r.top, fbadge_w, 24.0, UiAction::FocusTogglePlayPause);
    }

    let (dh, _) = app.control_anim(action_control_id(&UiAction::FocusToggleDeepMode));
    fill_rounded(
        dc,
        deep_r,
        12.0,
        if deep_on {
            rgba(16, 185, 129, lerp(0.32, 0.46, dh) * fade)
        } else {
            rgba(18, 18, 20, lerp(0.88, 1.0, dh) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        if deep_on { "Deep ON" } else { "Deep Focus" },
        deep_r,
        rgba(255, 255, 255, if deep_on { 0.98 } else { 0.84 } * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(app, cx, sc, deep_r.left, deep_r.top, deep_w, 24.0, UiAction::FocusToggleDeepMode);
    }

    let body_y = y_in + bar_h + 10.0;

    // 9 Real-World CC0 Ambient Recordings + Whisper Loop Strip
    // =========================================================================
    let use_custom = app.config.focus_custom_audio_enabled
        && !app.config.focus_custom_audio_path.trim().is_empty();
    let col_gap = 6.0_f32;
    let row_gap = 5.0_f32;
    let tile_h = 23.0_f32;
    let wave_t = (app.spinner_radians * 0.65) % std::f32::consts::TAU;
    for (idx, preset) in FocusSoundKind::ALL.iter().enumerate() {
        let (row, col, row_cols) = if idx < 5 {
            (0usize, idx, 5usize)
        } else {
            (1usize, idx - 5, 4usize)
        };
        let tile_w = (w - col_gap * (row_cols as f32 - 1.0)) / row_cols as f32;
        let bx = x + col as f32 * (tile_w + col_gap);
        let by = body_y + row as f32 * (tile_h + row_gap);
        let br = rect(bx, by, bx + tile_w, by + tile_h);
        let sel = !use_custom && app.config.focus_sound_preset == *preset;
        let act = UiAction::FocusSelectPreset(*preset);
        let (hov, prs) = app.control_anim(action_control_id(&act));
        let bcx = bx + tile_w * 0.5;
        let bcy = by + tile_h * 0.5;

        if sel && focus_playing {
            let r1 = wave_t / std::f32::consts::TAU;
            let r2 = (r1 + 0.5).fract();
            for rr in [r1, r2] {
                let rad_x = lerp(16.0, tile_w * 0.60, rr);
                let rad_y = lerp(8.0, 20.0, rr);
                let ra = (1.0 - rr) * 0.16 * fade;
                paint_radial_glow(dc, bcx, bcy, rad_x, rad_y, rgba_f(acc_r, acc_g, acc_b, ra));
            }
        }

        dc.SetTransform(&(scale_around_point(bcx, bcy, button_tactile_scale(hov, prs)) * base_tx));
        fill_rounded(
            dc,
            br,
            10.0,
            if sel && focus_playing {
                rgba_f(acc_r, acc_g, acc_b, 0.30 * fade)
            } else if sel {
                rgba(255, 255, 255, 0.15 * fade)
            } else {
                rgba(18, 18, 20, lerp(0.85, 1.0, hov) * fade)
            },
        );
        draw_text_aligned(
            dc,
            if sel { &gpu.styles.bold } else { &gpu.styles.caption },
            preset.label(),
            br,
            rgba(255, 255, 255, if sel { 0.98 } else { lerp(0.68, 0.94, hov) } * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        dc.SetTransform(&base_tx);
        if interactive {
            push_hit(app, cx, sc, bx, by, tile_w, tile_h, act);
        }
    }

    // Whisper-clean Custom Audio Strip
    let cust_y = body_y + 56.0;
    let has_cust = !app.config.focus_custom_audio_path.trim().is_empty();
    let browse_w = 74.0;
    let cust_w = (w - browse_w - 8.0).max(160.0);
    let cust_r = rect(x, cust_y, x + cust_w, cust_y + 23.0);
    let cust_lbl = if has_cust {
        let name = std::path::Path::new(&app.config.focus_custom_audio_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Custom Track");
        format!("♫  {name}")
    } else {
        "♫  Custom Loop Track...".to_string()
    };
    let cust_act = if has_cust { UiAction::FocusToggleCustomAudio } else { UiAction::FocusPickCustomAudio };
    let (chov, cprs) = app.control_anim(action_control_id(&cust_act));
    dc.SetTransform(&(scale_around_point(x + cust_w * 0.5, cust_y + 11.5, button_tactile_scale(chov, cprs)) * base_tx));
    fill_rounded(
        dc,
        cust_r,
        11.0,
        if use_custom {
            rgba_f(acc_r, acc_g, acc_b, if focus_playing { 0.26 } else { 0.15 } * fade)
        } else {
            rgba(18, 18, 20, lerp(0.85, 1.0, chov) * fade)
        },
    );
    draw_text_aligned(dc, &gpu.styles.caption, &cust_lbl, rect(x + 12.0, cust_y, x + cust_w - 10.0, cust_y + 23.0), rgba(255, 255, 255, if use_custom { 0.96 } else { 0.68 } * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    dc.SetTransform(&base_tx);
    if interactive {
        push_hit(app, cx, sc, x, cust_y, cust_w, 23.0, cust_act);
    }

    let br_x = cust_r.right + 8.0;
    let br_r = rect(br_x, cust_y, x + w, cust_y + 23.0);
    let (bhov, bprs) = app.control_anim(action_control_id(&UiAction::FocusPickCustomAudio));
    dc.SetTransform(&(scale_around_point((br_r.left + br_r.right) * 0.5, cust_y + 11.5, button_tactile_scale(bhov, bprs)) * base_tx));
    fill_rounded(dc, br_r, 11.0, rgba(18, 18, 20, lerp(0.85, 1.0, bhov) * fade));
    draw_text_aligned(dc, &gpu.styles.caption, "Choose", br_r, rgba(255, 255, 255, 0.84 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    dc.SetTransform(&base_tx);
    if interactive {
        push_hit(app, cx, sc, br_x, cust_y, browse_w, 23.0, UiAction::FocusPickCustomAudio);
    }

    // Smart Pomodoro Strip with Circular Progress Ring, Focus/Break Phase, Presets, Auto Cycle & Controls
    let pom_y = body_y + 84.0;
    let pom_h = 34.0;
    let pom_r = rect(x, pom_y, x + w, pom_y + pom_h);
    fill_rounded(dc, pom_r, 15.0, rgba(18, 18, 20, fade));

    let denom_secs = if app.focus_is_break {
        (app.config.focus_break_mins.clamp(1, 60) * 60) as f32
    } else {
        app.focus_timer_total_secs.max(60) as f32
    };
    let ring_frac = (app.focus_timer_rem_secs / denom_secs).clamp(0.0, 1.0);
    let ring_cx = x + 19.0;
    let ring_cy = pom_y + pom_h * 0.5;
    let ring_col = if app.focus_is_break {
        rgba(56, 189, 248, 0.96 * fade)
    } else if app.focus_timer_running {
        rgba(52, 211, 153, 0.96 * fade)
    } else {
        rgba_f(acc_r, acc_g, acc_b, 0.90 * fade)
    };
    draw_circular_progress_ring(dc, ring_cx, ring_cy, 10.5, ring_frac, 2.3, ring_col, rgba(255, 255, 255, 0.14 * fade));

    let rem_s = app.focus_timer_rem_secs.ceil().max(0.0) as u32;
    let timer_str = format!("{:02}:{:02}", rem_s / 60, rem_s % 60);
    draw_per_digit_odometer(
        gpu,
        dc,
        app,
        109,
        &gpu.styles.bold,
        &timer_str,
        rect(x + 35.0, pom_y + 2.0, x + 90.0, pom_y + 20.0),
        if app.focus_timer_running { ring_col } else { rgba(255, 255, 255, 0.94 * fade) },
        DWRITE_TEXT_ALIGNMENT_LEADING,
    );
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        if app.focus_is_break { "BREAK" } else { "FOCUS" },
        rect(x + 35.0, pom_y + 18.0, x + 90.0, pom_y + 32.0),
        rgba(255, 255, 255, 0.52 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let mut px_c = x + 92.0;
    for mins in [15u32, 25, 45] {
        let act = UiAction::FocusTimerPreset(mins);
        let (mh, _) = app.control_anim(action_control_id(&act));
        let active_p = !app.focus_is_break && app.focus_timer_total_secs == mins * 60;
        let pr = rect(px_c, pom_y + 6.0, px_c + 34.0, pom_y + 28.0);
        fill_rounded(
            dc,
            pr,
            10.0,
            if active_p {
                rgba_f(acc_r, acc_g, acc_b, 0.28 * fade)
            } else {
                rgba(255, 255, 255, lerp(0.05, 0.13, mh) * fade)
            },
        );
        draw_text_aligned(dc, &gpu.styles.caption, &format!("{mins}m"), pr, rgba(255, 255, 255, if active_p { 0.98 } else { 0.72 } * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        if interactive {
            push_hit(app, cx, sc, pr.left, pr.top, 34.0, 22.0, act);
        }
        px_c += 38.0;
    }

    let auto_r = rect(px_c + 2.0, pom_y + 6.0, px_c + 42.0, pom_y + 28.0);
    let (ah, _) = app.control_anim(action_control_id(&UiAction::FocusToggleAutoCycle));
    fill_rounded(
        dc,
        auto_r,
        10.0,
        if app.config.focus_auto_cycle {
            rgba(56, 189, 248, lerp(0.20, 0.34, ah) * fade)
        } else {
            rgba(255, 255, 255, lerp(0.05, 0.12, ah) * fade)
        },
    );
    draw_text_aligned(dc, &gpu.styles.small, "Auto", auto_r, rgba(255, 255, 255, if app.config.focus_auto_cycle { 0.96 } else { 0.56 } * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    if interactive {
        push_hit(app, cx, sc, auto_r.left, auto_r.top, 40.0, 22.0, UiAction::FocusToggleAutoCycle);
    }

    let tog_r = rect(x + w - 114.0, pom_y + 6.0, x + w - 58.0, pom_y + 28.0);
    let (th, _) = app.control_anim(action_control_id(&UiAction::FocusTimerToggle));
    fill_rounded(
        dc,
        tog_r,
        10.0,
        if app.focus_timer_running {
            rgba(251, 191, 36, lerp(0.22, 0.36, th) * fade)
        } else {
            rgba(52, 211, 153, lerp(0.22, 0.36, th) * fade)
        },
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        if app.focus_timer_running { "Pause" } else { "Start" },
        tog_r,
        rgba(255, 255, 255, 0.96 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(app, cx, sc, tog_r.left, tog_r.top, 56.0, 22.0, UiAction::FocusTimerToggle);
    }
    let rst_r = rect(x + w - 54.0, pom_y + 6.0, x + w - 6.0, pom_y + 28.0);
    let (rh, _) = app.control_anim(action_control_id(&UiAction::FocusTimerReset));
    fill_rounded(dc, rst_r, 10.0, rgba(255, 255, 255, lerp(0.06, 0.14, rh) * fade));
    draw_text_aligned(dc, &gpu.styles.caption, "Reset", rst_r, rgba(255, 255, 255, 0.80 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    if interactive {
        push_hit(app, cx, sc, rst_r.left, rst_r.top, 48.0, 22.0, UiAction::FocusTimerReset);
    }

    // Tactile Rubber-Banding Focus Volume Bar
    let fvol_y = body_y + 132.0;
    draw_vector_speaker(dc, x + 12.0, fvol_y, false, rgba(255, 255, 255, 0.72 * fade));
    let rb = app.focus_vol_rubber_band;
    let vx = x + 30.0 + rb.min(0.0) * 12.0;
    let vw = (w - 86.0).max(120.0) + rb.abs() * 12.0;
    let vol_ratio = app.config.focus_sound_volume.clamp(0.0, 1.0);
    let bar_h = if app.dragging_focus_vol { 7.0 } else { 5.2 };
    fill_rounded(dc, rect(vx, fvol_y - bar_h * 0.5, vx + vw, fvol_y + bar_h * 0.5), bar_h * 0.5, rgba(255, 255, 255, 0.13 * fade));
    fill_rounded(dc, rect(vx, fvol_y - bar_h * 0.5, vx + (vw * vol_ratio + rb * 10.0).clamp(bar_h, vw), fvol_y + bar_h * 0.5), bar_h * 0.5, rgba_f(acc_r, acc_g, acc_b, 0.94 * fade));
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &format!("{}%", (vol_ratio * 100.0).round() as u32),
        rect(x + w - 48.0, fvol_y - 10.0, x + w, fvol_y + 10.0),
        rgba(255, 255, 255, 0.68 * fade),
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );
    if interactive {
        push_hit_focus_vol(app, cx, sc, x + 28.0, fvol_y - 12.0, (w - 82.0).max(120.0), 24.0, UiAction::FocusSetVolume(vol_ratio));
    }
}

unsafe fn draw_circular_progress_ring(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    r: f32,
    frac: f32,
    stroke_w: f32,
    fg: D2D1_COLOR_F,
    bg: D2D1_COLOR_F,
) {
    if let Ok(bg_b) = dc.CreateSolidColorBrush(&bg, None) {
        dc.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: r,
                radiusY: r,
            },
            &bg_b,
            stroke_w,
            None,
        );
    }
    let f = frac.clamp(0.0, 1.0);
    if f <= 0.01 {
        return;
    }
    if let Ok(fg_b) = dc.CreateSolidColorBrush(&fg, None) {
        let steps = 28usize;
        let max_step = ((steps as f32) * f).ceil() as usize;
        for i in 0..max_step {
            let a0 = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * (i as f32 / steps as f32);
            let a1 = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::TAU * (((i + 1) as f32 / steps as f32).min(f));
            let p0 = Vector2::new(cx + r * a0.cos(), cy + r * a0.sin());
            let p1 = Vector2::new(cx + r * a1.cos(), cy + r * a1.sin());
            dc.DrawLine(p0, p1, &fg_b, stroke_w, None);
        }
    }
}

// =================================================================================================
// Page 5 / Quick Overlay: Instant Rounded Webcam Mirror
// =================================================================================================

unsafe fn draw_webcam_mirror_panel(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    interactive: bool,
) {
    let hdr_h = 26.0;
    let cam_name = if app.webcam_frame.device_name.is_empty() {
        "Webcam Mirror"
    } else {
        app.webcam_frame.device_name.as_str()
    };

    fill_rounded(dc, rect(x + 6.0, y + 8.0, x + 13.0, y + 15.0), 3.5, rgba(48, 209, 88, fade));
    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        &format!("{cam_name} · Mirrored"),
        rect(x + 19.0, y + 2.0, x + w - 108.0, y + hdr_h),
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let close_r = rect(x + w - 98.0, y + 3.0, x + w - 4.0, y + hdr_h - 1.0);
    fill_rounded(dc, close_r, 10.0, rgba(255, 255, 255, 0.12 * fade));
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        "Close Camera",
        close_r,
        rgba(255, 255, 255, 0.92 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(app, cx, sc, close_r.left, close_r.top, 94.0, hdr_h - 4.0, UiAction::WebcamClose);
    }

    let frame_top = y + hdr_h + 6.0;
    let frame_bot = y + h - 8.0;
    let max_h = (frame_bot - frame_top).max(80.0);
    let max_w = (w - 16.0).max(140.0);
    let aspect = if app.webcam_frame.width > 0 && app.webcam_frame.height > 0 {
        app.webcam_frame.width as f32 / app.webcam_frame.height as f32
    } else {
        16.0 / 9.0
    };
    let mut vw = max_h * aspect;
    let mut vh = max_h;
    if vw > max_w {
        vw = max_w;
        vh = vw / aspect;
    }
    let vx = x + (w - vw) * 0.5;
    let vy = frame_top + (max_h - vh) * 0.5;
    let vr = rect(vx, vy, vx + vw, vy + vh);

    fill_rounded(dc, vr, 16.0, rgba(12, 16, 24, 0.65 * fade));
    if let Some(err) = &app.webcam_frame.error {
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            err,
            vr,
            rgba(254, 202, 202, 0.92 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            false,
        );
    } else if let Some(bmp) = &gpu.webcam_bmp {
        draw_rounded_bitmap(dc, bmp, vr, 16.0, fade);
    } else {
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            "Warming up camera...",
            vr,
            rgba(255, 255, 255, 0.65 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    }
}

fn format_mmss(ms: i64) -> String {
    let secs = (ms / 1000).max(0);
    let m = secs / 60;
    let s = secs % 60;
    format!("{m:02}:{s:02}")
}

fn format_header_datetime() -> String {
    let st = unsafe { GetLocalTime() };
    let dow = match st.wDayOfWeek {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    };
    let mon = match st.wMonth {
        1 => "Jan", 2 => "Feb", 3 => "Mar", 4 => "Apr", 5 => "May", 6 => "Jun",
        7 => "Jul", 8 => "Aug", 9 => "Sep", 10 => "Oct", 11 => "Nov", _ => "Dec",
    };
    let h12 = match st.wHour % 12 { 0 => 12, v => v };
    let ap = if st.wHour >= 12 { "PM" } else { "AM" };
    format!("{dow}, {mon} {}  ·  {h12}:{:02} {ap}", st.wDay, st.wMinute)
}

// =================================================================================================
// Primitives & Crisp Direct2D Vector Icons
// =================================================================================================

unsafe fn draw_mini_spectrum(
    dc: &ID2D1DeviceContext,
    spectrum: &[f32; 5],
    x: f32,
    base_y: f32,
    playing: bool,
    active_col: D2D1_COLOR_F,
    fade: f32,
) {
    for i in 0..4 {
        let bh = (4.0 + spectrum[i] * 10.0).min(14.0);
        let bx = x + i as f32 * 5.0;
        let col = if playing {
            active_col
        } else {
            rgba(255, 255, 255, 0.42 * fade)
        };
        fill_rounded(dc, rect(bx, base_y - bh, bx + 3.0, base_y), 1.5, col);
    }
}

unsafe fn draw_mic_privacy_dot(
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    px: f32,
    py: f32,
    r: f32,
    muted: bool,
    fade: f32,
) {
    let dot_col = if muted {
        rgba(255, 159, 10, 0.38 * fade)
    } else {
        rgba(255, 159, 10, fade)
    };
    if !muted {
        paint_radial_glow(dc, px, py, r * 2.3, r * 2.3, rgba(255, 159, 10, 0.32 * fade));
    }
    fill_rounded(dc, rect(px - r, py - r, px + r, py + r), r, dot_col);
    if muted {
        if let Ok(b) = dc.CreateSolidColorBrush(&rgba(254, 202, 202, 0.95 * fade), None) {
            dc.DrawLine(
                Vector2::new(px - r - 1.5, py + r + 1.5),
                Vector2::new(px + r + 1.5, py - r - 1.5),
                &b,
                1.35,
                None,
            );
        }
    }
    push_hit(app, cx, sc, px - 9.0, py - 9.0, 18.0, 18.0, UiAction::ToggleSystemMicMute);
}

unsafe fn draw_detached_translation_pill(
    dc: &ID2D1DeviceContext,
    gpu: &GpuRenderer,
    app: &mut AppState,
    cx: f32,
    _sc: f32,
    pill_cx: f32,
    y: f32,
    alpha: f32,
) {
    let w = 408.0_f32;
    let h = 68.0_f32;
    let l = pill_cx - w * 0.5;
    let r = rect(l, y, l + w, y + h);
    paint_radial_glow(dc, pill_cx, y + h * 0.5, w * 0.54, h * 0.72, rgba(0, 0, 0, 0.64 * alpha));
    fill_rounded(dc, r, 16.0, rgba(4, 4, 6, 0.97 * alpha));
    stroke_rounded(dc, r, 16.0, rgba(255, 255, 255, 0.14 * alpha), 1.0);

    // Top row: Direction badge + source preview + 1-click Copy Translation + Dismiss X
    let dir_r = rect(l + 10.0, y + 7.0, l + 78.0, y + 23.0);
    fill_rounded(dc, dir_r, 8.0, rgba(56, 189, 248, 0.22 * alpha));
    let dir_lbl = if app.translation_pill.direction.is_empty() {
        "AR <-> EN"
    } else {
        app.translation_pill.direction.as_str()
    };
    draw_text_aligned(dc, &gpu.styles.small, dir_lbl, dir_r, rgba(186, 230, 253, 0.96 * alpha), DWRITE_TEXT_ALIGNMENT_CENTER, true);

    let copy_r = rect(l + w - 134.0, y + 7.0, l + w - 34.0, y + 23.0);
    let close_r = rect(l + w - 28.0, y + 7.0, l + w - 10.0, y + 23.0);
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        &app.translation_pill.source_preview,
        rect(dir_r.right + 6.0, y + 7.0, copy_r.left - 6.0, y + 23.0),
        rgba(255, 255, 255, 0.48 * alpha),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    if !app.translation_pill.loading && app.translation_pill.error.is_none() {
        fill_rounded(dc, copy_r, 8.0, rgba(52, 211, 153, 0.24 * alpha));
        draw_text_aligned(dc, &gpu.styles.small, "Copy Translation", copy_r, rgba(167, 243, 208, 0.98 * alpha), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        push_hit(
            app,
            cx,
            1.0,
            copy_r.left,
            copy_r.top - app.notch_top_y_dip,
            copy_r.right - copy_r.left,
            copy_r.bottom - copy_r.top,
            UiAction::TranslateCopy,
        );
    }

    fill_rounded(dc, close_r, 8.0, rgba(255, 255, 255, 0.08 * alpha));
    draw_text_aligned(dc, &gpu.styles.small, "×", close_r, rgba(255, 255, 255, 0.78 * alpha), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    push_hit(
        app,
        cx,
        1.0,
        close_r.left,
        close_r.top - app.notch_top_y_dip,
        close_r.right - close_r.left,
        close_r.bottom - close_r.top,
        UiAction::TranslateDismiss,
    );

    let body_col = if app.translation_pill.error.is_some() {
        rgba(252, 165, 165, 0.94 * alpha)
    } else if app.translation_pill.loading {
        rgba(255, 255, 255, 0.65 * alpha)
    } else {
        rgba(248, 250, 252, 0.96 * alpha)
    };
    let rtl = contains_arabic_rtl(&app.translation_pill.translated);
    draw_wrapped_text_rtl(
        dc,
        &gpu.styles.body,
        &app.translation_pill.translated,
        rect(l + 12.0, y + 26.0, l + w - 12.0, y + h - 6.0),
        body_col,
        rtl,
    );
}

pub fn compute_metaball_neck(pill_w: f32, t: f32) -> (f32, f32) {
    let tt = t.clamp(0.0, 1.0);
    let end_hw = (pill_w * 0.14 * (1.0 - tt * 0.45)).clamp(8.0, 34.0);
    let bridge_tension = (1.0 - tt * 0.85).clamp(0.10, 1.0);
    let pinch_hw = (end_hw * 0.36 * bridge_tension).clamp(2.5, end_hw);
    (end_hw, pinch_hw)
}

unsafe fn draw_vertical_metaball_bridge(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    cx: f32,
    top_y: f32,
    bot_y: f32,
    pill_w: f32,
    t: f32,
    fill_col: D2D1_COLOR_F,
    rim_col: D2D1_COLOR_F,
) {
    if bot_y <= top_y + 0.8 {
        return;
    }
    let (end_hw, pinch_hw) = compute_metaball_neck(pill_w, t);
    let mid_y = (top_y + bot_y) * 0.5;
    let Ok(path) = gpu.d2d_factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx - end_hw * 1.15, top_y), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx + end_hw * 1.15, top_y));
    sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
        point1: Vector2::new(cx + end_hw * 0.45, lerp(top_y, mid_y, 0.60)),
        point2: Vector2::new(cx + pinch_hw, mid_y),
        point3: Vector2::new(cx + end_hw * 0.95, bot_y),
    });
    sink.AddLine(Vector2::new(cx - end_hw * 0.95, bot_y));
    sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
        point1: Vector2::new(cx - pinch_hw, mid_y),
        point2: Vector2::new(cx - end_hw * 0.45, lerp(top_y, mid_y, 0.60)),
        point3: Vector2::new(cx - end_hw * 1.15, top_y),
    });
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    if sink.Close().is_ok() {
        if let Ok(br) = dc.CreateSolidColorBrush(&fill_col, None) {
            dc.FillGeometry(&path, &br, None);
        }
        if rim_col.a > 0.01 {
            if let Ok(rbr) = dc.CreateSolidColorBrush(&rim_col, None) {
                dc.DrawGeometry(&path, &rbr, 0.9, None);
            }
        }
    }
}

#[inline]
fn push_side_hit(app: &mut AppState, x: f32, y: f32, w: f32, h: f32, action: UiAction) {
    let control_id = action_control_id(&action);
    app.hit_targets.push(HitTarget {
        x,
        y,
        w,
        h,
        action,
        dblclick_action: None,
        control_id,
        shelf_drag_index: None,
        phone_photo_drag_id: None,
        volume_drag: false,
        seek_drag: false,
        preview_seek_drag: false,
        preview_vol_drag: false,
        focus_vol_drag: false,
    });
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_side_dynamic_islands(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    _center_x: f32,
    sc: f32,
    main_left_dip: f32,
    main_right_dip: f32,
    notch_top_y_dip: f32,
    closed_notch_h: f32,
    main_vis: f32,
    rim_int: f32,
) {
    let now_tick = crate::app::get_tick_ms();
    let h = 34.0 * sc;
    let aligned_top = notch_top_y_dip + ((closed_notch_h - h) * 0.5).max(0.0);

    // 1. Recording Side Dynamic Island -> strictly horizontally RIGHT of main Notch, level on Y
    let rec_vis = (app.side_rec.vis_t.value.clamp(0.0, 1.0)) * main_vis.clamp(0.0, 1.0);
    if rec_vis > 0.015 {
        let exp = app.side_rec.expand_t.value.clamp(0.0, 1.0);
        let w = lerp(104.0 * sc, 168.0 * sc, exp);
        let top = aligned_top - (1.0 - rec_vis) * 10.0 * sc;
        let left = (main_right_dip + 14.0 * sc).min(CANVAS_LOGICAL_W - 10.0 * sc - w);
        app.side_rec.base_bounds_dip = Some((left, top, left + w, top + h));
        let deform = crate::render::geometry::ElasticNotchDeform {
            anchor_x: app.side_rec.edge_anchor.0,
            anchor_y: app.side_rec.edge_anchor.1,
            vec_x: app.side_rec.edge_bulge_x.value,
            vec_y: app.side_rec.edge_bulge_y.value,
            sigma: 26.0 * sc,
            ripple_anchor_x: left + w * 0.5,
            ripple_anchor_y: top + h * 0.5,
            ripple_amp: 0.0,
            ripple_phase: 0.0,
        };
        let icx = left + w * 0.5;
        let rad = h * 0.49;
        paint_radial_glow(
            dc,
            icx,
            top + h * 0.55,
            w * 0.54,
            h * 0.56,
            rgba(0, 0, 0, 0.46 * rec_vis),
        );
        if let Some(geom) = gpu.floating_island_path_dip(icx, top, w, h, rad, deform, true) {
            if let Ok(bg) = dc.CreateSolidColorBrush(&rgba(0, 0, 0, 0.98 * rec_vis), None) {
                dc.FillGeometry(&geom, &bg, None);
            }
        }
        if rim_int > 0.02 {
            if let Some(out) = gpu.floating_island_path_dip(icx, top, w, h, rad, deform, false) {
                if let Ok(rbr) = dc.CreateSolidColorBrush(
                    &rgba(255, 255, 255, (0.14 + 0.08 * exp) * rim_int * rec_vis),
                    None,
                ) {
                    dc.DrawGeometry(&out, &rbr, 1.05, None);
                }
            }
        }

        // Body click opens Record tab (pushed first so Pause/Stop buttons override)
        push_side_hit(app, left, top, w, h, UiAction::ExpandTo(CarouselPage::Record));

        let is_cd = app.rec_countdown_until_ms.is_some();
        let dot_cy = top + h * 0.5;
        let dot_cx = left + 15.0 * sc;
        let dot_col = if is_cd {
            rgba(251, 191, 36, rec_vis)
        } else if app.rec_state.paused {
            rgba(251, 191, 36, rec_vis)
        } else {
            let pulse = 0.58 + 0.42 * (app.spinner_radians * 1.4).sin();
            rgba(244, 63, 94, rec_vis * pulse)
        };
        fill_rounded(
            dc,
            rect(dot_cx - 4.0 * sc, dot_cy - 4.0 * sc, dot_cx + 4.0 * sc, dot_cy + 4.0 * sc),
            4.0 * sc,
            dot_col,
        );

        let timer_str = if let Some(until) = app.rec_countdown_until_ms {
            let rem_s = until.saturating_sub(now_tick).div_ceil(1000).clamp(1, 9);
            format!("0:0{rem_s}")
        } else {
            let secs = app.rec_state.elapsed_secs as u64;
            format!("{:02}:{:02}", secs / 60, secs % 60)
        };
        let timer_col = if is_cd || app.rec_state.paused {
            rgba(253, 230, 138, 0.96 * rec_vis)
        } else {
            rgba(254, 205, 211, 0.96 * rec_vis)
        };
        draw_per_digit_odometer(
            gpu,
            dc,
            app,
            116,
            &gpu.styles.bold,
            &timer_str,
            rect(left + 25.0 * sc, top, left + 92.0 * sc, top + h),
            timer_col,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );

        if exp > 0.14 {
            let a = rec_vis * ((exp - 0.14) / 0.86).clamp(0.0, 1.0);
            let btn_sz = 22.0 * sc;
            let btn_y = top + (h - btn_sz) * 0.5;
            if is_cd {
                let cx_b = left + w - 20.0 * sc;
                let r_b = rect(cx_b - btn_sz * 0.5, btn_y, cx_b + btn_sz * 0.5, btn_y + btn_sz);
                fill_rounded(dc, r_b, btn_sz * 0.5, rgba(255, 255, 255, 0.10 * a));
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    "✕",
                    r_b,
                    rgba(255, 255, 255, 0.92 * a),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                push_side_hit(app, r_b.left, r_b.top, btn_sz, btn_sz, UiAction::RecorderCancelCountdown);
            } else {
                let stop_x = left + w - 10.0 * sc - btn_sz;
                let pause_x = stop_x - 6.0 * sc - btn_sz;
                let r_pause = rect(pause_x, btn_y, pause_x + btn_sz, btn_y + btn_sz);
                fill_rounded(dc, r_pause, btn_sz * 0.5, rgba(255, 255, 255, 0.11 * a));
                let p_sym = if app.rec_state.paused { "▶" } else { "⏸" };
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    p_sym,
                    r_pause,
                    rgba(248, 250, 252, 0.94 * a),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                push_side_hit(app, r_pause.left, r_pause.top, btn_sz, btn_sz, UiAction::RecorderTogglePause);

                let r_stop = rect(stop_x, btn_y, stop_x + btn_sz, btn_y + btn_sz);
                fill_rounded(dc, r_stop, btn_sz * 0.5, rgba(244, 63, 94, 0.22 * a));
                fill_rounded(
                    dc,
                    rect(
                        stop_x + btn_sz * 0.34,
                        btn_y + btn_sz * 0.34,
                        stop_x + btn_sz * 0.66,
                        btn_y + btn_sz * 0.66,
                    ),
                    2.0,
                    rgba(251, 113, 133, 0.98 * a),
                );
                push_side_hit(app, r_stop.left, r_stop.top, btn_sz, btn_sz, UiAction::RecorderStop);
            }
        }
    }

    // 2. Focus Timer Side Dynamic Island -> strictly horizontally LEFT of main Notch, level on Y
    let foc_vis = (app.side_focus.vis_t.value.clamp(0.0, 1.0)) * main_vis.clamp(0.0, 1.0);
    if foc_vis > 0.015 {
        let exp = app.side_focus.expand_t.value.clamp(0.0, 1.0);
        let w = lerp(104.0 * sc, 168.0 * sc, exp);
        let top = aligned_top - (1.0 - foc_vis) * 10.0 * sc;
        let left = (main_left_dip - 14.0 * sc - w).max(10.0 * sc);
        app.side_focus.base_bounds_dip = Some((left, top, left + w, top + h));
        let deform = crate::render::geometry::ElasticNotchDeform {
            anchor_x: app.side_focus.edge_anchor.0,
            anchor_y: app.side_focus.edge_anchor.1,
            vec_x: app.side_focus.edge_bulge_x.value,
            vec_y: app.side_focus.edge_bulge_y.value,
            sigma: 26.0 * sc,
            ripple_anchor_x: left + w * 0.5,
            ripple_anchor_y: top + h * 0.5,
            ripple_amp: 0.0,
            ripple_phase: 0.0,
        };
        let icx = left + w * 0.5;
        let rad = h * 0.49;
        paint_radial_glow(
            dc,
            icx,
            top + h * 0.55,
            w * 0.54,
            h * 0.56,
            rgba(0, 0, 0, 0.46 * foc_vis),
        );
        if let Some(geom) = gpu.floating_island_path_dip(icx, top, w, h, rad, deform, true) {
            if let Ok(bg) = dc.CreateSolidColorBrush(&rgba(0, 0, 0, 0.98 * foc_vis), None) {
                dc.FillGeometry(&geom, &bg, None);
            }
        }
        if rim_int > 0.02 {
            if let Some(out) = gpu.floating_island_path_dip(icx, top, w, h, rad, deform, false) {
                if let Ok(rbr) = dc.CreateSolidColorBrush(
                    &rgba(255, 255, 255, (0.14 + 0.08 * exp) * rim_int * foc_vis),
                    None,
                ) {
                    dc.DrawGeometry(&out, &rbr, 1.05, None);
                }
            }
        }

        // Body click opens Focus tab (pushed first so Pause/Stop buttons override)
        push_side_hit(app, left, top, w, h, UiAction::ExpandTo(CarouselPage::Focus));

        let dot_cy = top + h * 0.5;
        let dot_cx = left + 15.0 * sc;
        let accent = if !app.focus_timer_running {
            rgba(148, 163, 184, 0.85 * foc_vis)
        } else if app.focus_is_break {
            rgba(251, 191, 36, 0.95 * foc_vis)
        } else {
            rgba(52, 211, 153, 0.96 * foc_vis)
        };
        stroke_rounded(
            dc,
            rect(dot_cx - 4.5 * sc, dot_cy - 4.5 * sc, dot_cx + 4.5 * sc, dot_cy + 4.5 * sc),
            4.5 * sc,
            accent,
            1.6,
        );
        if app.focus_timer_running {
            fill_rounded(
                dc,
                rect(dot_cx - 2.0 * sc, dot_cy - 2.0 * sc, dot_cx + 2.0 * sc, dot_cy + 2.0 * sc),
                2.0 * sc,
                accent,
            );
        }

        let rem_s = app.focus_timer_rem_secs.ceil().max(0.0) as u32;
        let rem_str = format!("{:02}:{:02}", rem_s / 60, rem_s % 60);
        let text_col = if !app.focus_timer_running {
            rgba(203, 213, 225, 0.90 * foc_vis)
        } else if app.focus_is_break {
            rgba(253, 230, 138, 0.96 * foc_vis)
        } else {
            rgba(209, 250, 229, 0.96 * foc_vis)
        };
        draw_per_digit_odometer(
            gpu,
            dc,
            app,
            117,
            &gpu.styles.bold,
            &rem_str,
            rect(left + 25.0 * sc, top, left + 92.0 * sc, top + h),
            text_col,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );

        if exp > 0.14 {
            let a = foc_vis * ((exp - 0.14) / 0.86).clamp(0.0, 1.0);
            let btn_sz = 22.0 * sc;
            let btn_y = top + (h - btn_sz) * 0.5;
            let stop_x = left + w - 10.0 * sc - btn_sz;
            let pause_x = stop_x - 6.0 * sc - btn_sz;

            let r_pause = rect(pause_x, btn_y, pause_x + btn_sz, btn_y + btn_sz);
            fill_rounded(dc, r_pause, btn_sz * 0.5, rgba(255, 255, 255, 0.11 * a));
            let p_sym = if app.focus_timer_running { "⏸" } else { "▶" };
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                p_sym,
                r_pause,
                rgba(248, 250, 252, 0.94 * a),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            push_side_hit(app, r_pause.left, r_pause.top, btn_sz, btn_sz, UiAction::FocusIslandTogglePause);

            let r_stop = rect(stop_x, btn_y, stop_x + btn_sz, btn_y + btn_sz);
            fill_rounded(dc, r_stop, btn_sz * 0.5, rgba(52, 211, 153, 0.18 * a));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "■",
                r_stop,
                rgba(110, 231, 183, 0.96 * a),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            push_side_hit(app, r_stop.left, r_stop.top, btn_sz, btn_sz, UiAction::FocusIslandStop);
        }
    }
}

unsafe fn draw_detached_toast_pill(
    dc: &ID2D1DeviceContext,
    gpu: &GpuRenderer,
    cx: f32,
    y: f32,
    msg: &str,
    alpha: f32,
) {
    let w = (msg.chars().count() as f32 * 6.4 + 28.0).clamp(112.0, 390.0);
    let r = rect(cx - w * 0.5, y, cx + w * 0.5, y + 24.0);
    paint_radial_glow(dc, cx, y + 12.0, w * 0.52, 16.0, rgba(0, 0, 0, 0.55 * alpha));
    fill_rounded(dc, r, 12.0, rgba(4, 4, 6, 0.96 * alpha));
    stroke_rounded(dc, r, 12.0, rgba(255, 255, 255, 0.16 * alpha), 1.0);
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        msg,
        r,
        rgba(248, 250, 252, 0.96 * alpha),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
}

#[inline]
pub fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

pub unsafe fn fill_rounded(dc: &ID2D1DeviceContext, r: D2D_RECT_F, rad: f32, color: D2D1_COLOR_F) {
    if let Ok(brush) = dc.CreateSolidColorBrush(&color, None) {
        if rad >= 4.0 && (r.right - r.left) >= 12.0 && (r.bottom - r.top) >= 12.0 {
            if let Ok(factory) = dc.GetFactory() {
                if let Ok(f1) = factory.cast::<ID2D1Factory1>() {
                    if let Ok(path) = create_squircle_rect_path(&f1, r.left, r.top, r.right, r.bottom, rad) {
                        dc.FillGeometry(&path, &brush, None);
                        return;
                    }
                }
            }
        }
        dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &brush);
    }
}

pub unsafe fn stroke_rounded(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    rad: f32,
    color: D2D1_COLOR_F,
    width: f32,
) {
    stroke_rounded_style(dc, r, rad, color, width, None);
}

unsafe fn stroke_rounded_style(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    rad: f32,
    color: D2D1_COLOR_F,
    width: f32,
    style: Option<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
) {
    if let Ok(brush) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &brush, width, style);
    }
}

unsafe fn create_vertical_gradient(
    dc: &ID2D1DeviceContext,
    y0: f32,
    y1: f32,
    c0: D2D1_COLOR_F,
    c1: D2D1_COLOR_F,
) -> Option<ID2D1LinearGradientBrush> {
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: c0 },
        D2D1_GRADIENT_STOP { position: 1.0, color: c1 },
    ];
    let col = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )
    .ok()?;
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2::new(0.0, y0),
        endPoint: Vector2::new(0.0, y1),
    };
    dc.CreateLinearGradientBrush(&props, None, &col).ok()
}

pub unsafe fn draw_rounded_bitmap(
    dc: &ID2D1DeviceContext,
    bmp: &ID2D1Bitmap,
    dst: D2D_RECT_F,
    rad: f32,
    opacity: f32,
) {
    if let Ok(factory) = dc.GetFactory() {
        let squircle = factory
            .cast::<ID2D1Factory1>()
            .ok()
            .and_then(|f1| create_squircle_rect_path(&f1, dst.left, dst.top, dst.right, dst.bottom, rad).ok());
        if let Some(geom) = squircle {
            let mut layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: dst,
                geometricMask: std::mem::ManuallyDrop::new(Some(geom.into())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&layer, None);
            std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
            ID2D1RenderTarget::DrawBitmap(dc, bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            dc.PopLayer();
            return;
        }
        if let Ok(geom) = factory.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
            rect: dst,
            radiusX: rad,
            radiusY: rad,
        }) {
            let mut layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: dst,
                geometricMask: std::mem::ManuallyDrop::new(Some(geom.into())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&layer, None);
            std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
            ID2D1RenderTarget::DrawBitmap(dc, bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            dc.PopLayer();
            return;
        }
    }
    ID2D1RenderTarget::DrawBitmap(dc, bmp, Some(&dst), opacity, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
}

/// Apple Music-style speech-bubble outline with quotation marks glyph for Synced Lyrics
unsafe fn draw_vector_lyrics_quote(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    if let (Ok(path), Ok(b)) = (factory.CreatePathGeometry(), dc.CreateSolidColorBrush(&color, None)) {
        if let Ok(sink) = path.Open() {
            // Rounded speech bubble silhouette + crisp lower-left tail
            let l = cx - 7.5;
            let r = cx + 7.5;
            let t = cy - 6.5;
            let bot = cy + 4.5;
            sink.BeginFigure(Vector2::new(l + 3.0, t), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLine(Vector2::new(r - 3.0, t));
            sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                point1: Vector2::new(r - 1.2, t),
                point2: Vector2::new(r, t + 1.2),
                point3: Vector2::new(r, t + 3.0),
            });
            sink.AddLine(Vector2::new(r, bot - 3.0));
            sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                point1: Vector2::new(r, bot - 1.2),
                point2: Vector2::new(r - 1.2, bot),
                point3: Vector2::new(r - 3.0, bot),
            });
            sink.AddLine(Vector2::new(cx - 1.2, bot));
            sink.AddLine(Vector2::new(cx - 5.2, bot + 3.2));
            sink.AddLine(Vector2::new(cx - 4.5, bot));
            sink.AddLine(Vector2::new(l + 3.0, bot));
            sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                point1: Vector2::new(l + 1.2, bot),
                point2: Vector2::new(l, bot - 1.2),
                point3: Vector2::new(l, bot - 3.0),
            });
            sink.AddLine(Vector2::new(l, t + 3.0));
            sink.AddBezier(&windows::Win32::Graphics::Direct2D::Common::D2D1_BEZIER_SEGMENT {
                point1: Vector2::new(l, t + 1.2),
                point2: Vector2::new(l + 1.2, t),
                point3: Vector2::new(l + 3.0, t),
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            dc.DrawGeometry(&path, &b, 1.35, None);
        }

        // Crisp double quotation marks (" ") centered inside the bubble
        for qx in [cx - 2.4, cx + 2.4] {
            dc.FillEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2::new(qx, cy - 2.0),
                    radiusX: 1.35,
                    radiusY: 1.35,
                },
                &b,
            );
            dc.DrawLine(
                Vector2::new(qx + 0.8, cy - 1.8),
                Vector2::new(qx - 0.8, cy + 1.4),
                &b,
                1.35,
                None,
            );
        }
    }
}

unsafe fn draw_vector_note(dc: &ID2D1DeviceContext, box_r: D2D_RECT_F, color: D2D1_COLOR_F) {
    let cx = (box_r.left + box_r.right) * 0.5;
    let cy = (box_r.top + box_r.bottom) * 0.5;
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx - 3.0, cy + 5.0),
                radiusX: 4.5,
                radiusY: 3.4,
            },
            &b,
        );
        dc.DrawLine(Vector2::new(cx + 1.0, cy + 5.0), Vector2::new(cx + 1.0, cy - 8.0), &b, 2.0, None);
        dc.DrawLine(Vector2::new(cx + 1.0, cy - 8.0), Vector2::new(cx + 8.0, cy - 5.5), &b, 2.4, None);
    }
}

unsafe fn draw_vector_play(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(path) = factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx - 4.0, cy - 6.0), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx + 6.0, cy));
    sink.AddLine(Vector2::new(cx - 4.0, cy + 6.0));
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.FillGeometry(&path, &b, None);
    }
}

unsafe fn draw_vector_pause(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx - 5.0, cy - 5.5, cx - 1.5, cy + 5.5), 1.0, color);
    fill_rounded(dc, rect(cx + 1.5, cy - 5.5, cx + 5.0, cy + 5.5), 1.0, color);
}

unsafe fn draw_vector_prev(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx - 6.0, cy - 5.0, cx - 4.2, cy + 5.0), 0.5, color);
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(path) = factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx + 5.5, cy - 5.0), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx - 2.5, cy));
    sink.AddLine(Vector2::new(cx + 5.5, cy + 5.0));
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.FillGeometry(&path, &b, None);
    }
}

unsafe fn draw_vector_next(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx + 4.2, cy - 5.0, cx + 6.0, cy + 5.0), 0.5, color);
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(path) = factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx - 5.5, cy - 5.0), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx + 2.5, cy));
    sink.AddLine(Vector2::new(cx - 5.5, cy + 5.0));
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.FillGeometry(&path, &b, None);
    }
}

unsafe fn draw_vector_mic(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx - 2.4, cy - 5.5, cx + 2.4, cy + 1.5), 2.4, color);
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx - 4.2, cy), Vector2::new(cx - 4.2, cy + 2.5), &b, 1.3, None);
        dc.DrawLine(Vector2::new(cx + 4.2, cy), Vector2::new(cx + 4.2, cy + 2.5), &b, 1.3, None);
        dc.DrawLine(Vector2::new(cx - 4.2, cy + 2.5), Vector2::new(cx + 4.2, cy + 2.5), &b, 1.3, None);
        dc.DrawLine(Vector2::new(cx, cy + 2.5), Vector2::new(cx, cy + 5.8), &b, 1.3, None);
        dc.DrawLine(Vector2::new(cx - 2.8, cy + 5.8), Vector2::new(cx + 2.8, cy + 5.8), &b, 1.3, None);
    }
}

unsafe fn draw_vector_snip(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx - 3.8, cy - 4.5), Vector2::new(cx - 3.8, cy + 2.8), &b, 1.4, None);
        dc.DrawLine(Vector2::new(cx - 5.5, cy - 2.8), Vector2::new(cx + 2.8, cy - 2.8), &b, 1.4, None);
        dc.DrawLine(Vector2::new(cx - 3.8, cy + 2.8), Vector2::new(cx + 4.5, cy + 2.8), &b, 1.4, None);
        dc.DrawLine(Vector2::new(cx + 2.8, cy - 2.8), Vector2::new(cx + 2.8, cy + 4.5), &b, 1.4, None);
    }
}

unsafe fn draw_vector_pin(dc: &ID2D1DeviceContext, cx: f32, cy: f32, pinned: bool, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx - 3.2, cy - 3.8), Vector2::new(cx + 3.2, cy - 3.8), &b, if pinned { 1.8 } else { 1.3 }, None);
        dc.DrawLine(Vector2::new(cx - 1.8, cy - 3.8), Vector2::new(cx - 3.2, cy + 1.3), &b, 1.3, None);
        dc.DrawLine(Vector2::new(cx + 1.8, cy - 3.8), Vector2::new(cx + 3.2, cy + 1.3), &b, 1.3, None);
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 1.3), Vector2::new(cx + 4.0, cy + 1.3), &b, 1.4, None);
        dc.DrawLine(Vector2::new(cx, cy + 1.3), Vector2::new(cx, cy + 5.0), &b, 1.5, None);
    }
}

unsafe fn draw_vector_gear(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 3.1,
                radiusY: 3.1,
            },
            &b,
            1.35,
            None,
        );
        for i in 0..6 {
            let ang = (i as f32) * std::f32::consts::FRAC_PI_3;
            let (s, c) = ang.sin_cos();
            dc.DrawLine(Vector2::new(cx + c * 3.5, cy + s * 3.5), Vector2::new(cx + c * 5.2, cy + s * 5.2), &b, 1.45, None);
        }
    }
}

unsafe fn draw_vector_speaker(dc: &ID2D1DeviceContext, cx: f32, cy: f32, muted: bool, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    if let Ok(path) = factory.CreatePathGeometry() {
        if let Ok(sink) = path.Open() {
            sink.BeginFigure(Vector2::new(cx - 4.5, cy - 2.3), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(Vector2::new(cx - 1.8, cy - 2.3));
            sink.AddLine(Vector2::new(cx + 1.8, cy - 5.0));
            sink.AddLine(Vector2::new(cx + 1.8, cy + 5.0));
            sink.AddLine(Vector2::new(cx - 1.8, cy + 2.3));
            sink.AddLine(Vector2::new(cx - 4.5, cy + 2.3));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
                dc.FillGeometry(&path, &b, None);
                if muted {
                    dc.DrawLine(Vector2::new(cx + 3.8, cy - 2.8), Vector2::new(cx + 7.4, cy + 2.8), &b, 1.35, None);
                    dc.DrawLine(Vector2::new(cx + 7.4, cy - 2.8), Vector2::new(cx + 3.8, cy + 2.8), &b, 1.35, None);
                } else {
                    dc.DrawLine(Vector2::new(cx + 4.2, cy - 2.2), Vector2::new(cx + 4.2, cy + 2.2), &b, 1.35, None);
                    dc.DrawLine(Vector2::new(cx + 6.5, cy - 4.0), Vector2::new(cx + 6.5, cy + 4.0), &b, 1.35, None);
                }
            }
        }
    }
}

unsafe fn draw_vector_sun(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 3.0,
                radiusY: 3.0,
            },
            &b,
        );
        for i in 0..8 {
            let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
            let (s, c) = ang.sin_cos();
            dc.DrawLine(Vector2::new(cx + c * 4.3, cy + s * 4.3), Vector2::new(cx + c * 6.1, cy + s * 6.1), &b, 1.25, None);
        }
    }
}

unsafe fn draw_vector_zoom(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx - 1.2, cy - 1.2),
                radiusX: 3.8,
                radiusY: 3.8,
            },
            &b,
            1.25,
            None,
        );
        dc.DrawLine(
            Vector2::new(cx + 1.6, cy + 1.6),
            Vector2::new(cx + 4.8, cy + 4.8),
            &b,
            1.4,
            None,
        );
    }
}

unsafe fn draw_vector_globe(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &b,
            1.15,
            None,
        );
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 2.3,
                radiusY: 5.0,
            },
            &b,
            1.0,
            None,
        );
        dc.DrawLine(Vector2::new(cx - 4.8, cy), Vector2::new(cx + 4.8, cy), &b, 1.0, None);
    }
}

unsafe fn draw_vector_chevron(dc: &ID2D1DeviceContext, cx: f32, cy: f32, left: bool, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        let dir = if left { -1.0 } else { 1.0 };
        dc.DrawLine(Vector2::new(cx - dir * 2.8, cy - 4.5), Vector2::new(cx + dir * 2.2, cy), &b, 1.5, None);
        dc.DrawLine(Vector2::new(cx + dir * 2.2, cy), Vector2::new(cx - dir * 2.8, cy + 4.5), &b, 1.5, None);
    }
}

unsafe fn draw_vector_device(dc: &ID2D1DeviceContext, cx: f32, cy: f32, kind: DeviceKind, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        match kind {
            DeviceKind::Usb => {
                dc.DrawLine(Vector2::new(cx - 5.0, cy), Vector2::new(cx + 5.0, cy), &b, 1.35, None);
                dc.DrawLine(Vector2::new(cx - 1.5, cy), Vector2::new(cx + 1.5, cy - 3.5), &b, 1.2, None);
                dc.DrawLine(Vector2::new(cx + 1.5, cy - 3.5), Vector2::new(cx + 3.5, cy - 3.5), &b, 1.2, None);
                dc.DrawLine(Vector2::new(cx - 0.5, cy), Vector2::new(cx + 2.0, cy + 3.5), &b, 1.2, None);
                dc.FillEllipse(&windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE { point: Vector2::new(cx - 5.2, cy), radiusX: 1.6, radiusY: 1.6 }, &b);
                dc.FillEllipse(&windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE { point: Vector2::new(cx + 5.2, cy), radiusX: 1.4, radiusY: 1.4 }, &b);
            }
            DeviceKind::Bluetooth => {
                dc.DrawLine(Vector2::new(cx, cy - 5.5), Vector2::new(cx, cy + 5.5), &b, 1.35, None);
                dc.DrawLine(Vector2::new(cx, cy - 5.5), Vector2::new(cx + 3.5, cy - 2.5), &b, 1.25, None);
                dc.DrawLine(Vector2::new(cx + 3.5, cy - 2.5), Vector2::new(cx - 3.0, cy + 2.5), &b, 1.25, None);
                dc.DrawLine(Vector2::new(cx, cy + 5.5), Vector2::new(cx + 3.5, cy + 2.5), &b, 1.25, None);
                dc.DrawLine(Vector2::new(cx + 3.5, cy + 2.5), Vector2::new(cx - 3.0, cy - 2.5), &b, 1.25, None);
            }
            DeviceKind::Charger => {
                dc.DrawLine(Vector2::new(cx + 1.5, cy - 5.5), Vector2::new(cx - 2.5, cy + 0.3), &b, 1.5, None);
                dc.DrawLine(Vector2::new(cx - 2.5, cy + 0.3), Vector2::new(cx + 1.2, cy + 0.3), &b, 1.4, None);
                dc.DrawLine(Vector2::new(cx + 1.2, cy + 0.3), Vector2::new(cx - 1.5, cy + 5.5), &b, 1.5, None);
            }
            DeviceKind::WiredPhone => {
                stroke_rounded(dc, rect(cx - 4.0, cy - 6.5, cx + 4.0, cy + 6.5), 1.8, color, 1.35);
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2::new(cx, cy - 4.2),
                        radiusX: 0.75,
                        radiusY: 0.75,
                    },
                    &b,
                );
                dc.DrawLine(Vector2::new(cx - 1.8, cy + 4.4), Vector2::new(cx + 1.8, cy + 4.4), &b, 1.2, None);
            }
        }
    }
}

unsafe fn draw_vector_refresh(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &b,
            1.35,
            None,
        );
        dc.DrawLine(Vector2::new(cx + 2.8, cy - 4.4), Vector2::new(cx + 5.2, cy - 2.2), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 5.2, cy - 2.2), Vector2::new(cx + 2.4, cy - 1.4), &b, 1.35, None);
    }
}

unsafe fn draw_page_dock_icon(
    dc: &ID2D1DeviceContext,
    page: CarouselPage,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
    anim: f32,
    phase: f32,
    spectrum: &[f32; 5],
    playing: bool,
) {
    let a = anim.clamp(0.0, 1.0);
    match page {
        CarouselPage::Music => {
            if a > 0.05 {
                // Animated micro EQ bars bouncing cleanly
                for (i, xoff) in [-3.8_f32, 0.0, 3.8].iter().enumerate() {
                    let level = if playing {
                        spectrum[(i + 1) % 5].clamp(0.25, 1.0)
                    } else {
                        0.45 + 0.35 * (phase * 3.0 + i as f32 * 1.4).sin().abs()
                    };
                    let bh = lerp(4.0, 10.5, level * a);
                    fill_rounded(
                        dc,
                        rect(cx + xoff - 1.2, cy + 5.0 - bh, cx + xoff + 1.2, cy + 5.0),
                        1.0,
                        color,
                    );
                }
            } else {
                draw_vector_note(dc, rect(cx - 7.0, cy - 7.0, cx + 7.0, cy + 7.0), color);
            }
        }
        CarouselPage::Shelf => {
            // Lid lifts gently on hover/selection revealing a white inner document edge
            let lift = a * 1.9;
            fill_rounded(dc, rect(cx - 5.4, cy - 4.4 - lift, cx - 0.6, cy - 2.0 - lift), 1.0, color);
            if a > 0.15 {
                fill_rounded(dc, rect(cx - 3.6, cy - 3.0 - lift * 0.4, cx + 3.6, cy - 1.6), 0.7, rgba(255, 255, 255, 0.55 * a * color.a));
            }
            stroke_rounded(dc, rect(cx - 5.4, cy - 2.6, cx + 5.4, cy + 4.4), 1.4, color, 1.3);
        }
        CarouselPage::Ai => {
            let rot = a * 0.35 * (phase * 1.8).sin();
            if rot.abs() > 0.005 {
                let c = rot.cos();
                let s = rot.sin();
                if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
                    let len = 6.0 * (1.0 + a * 0.12);
                    dc.DrawLine(Vector2::new(cx - s * len, cy - c * len), Vector2::new(cx + s * len, cy + c * len), &b, 1.4, None);
                    dc.DrawLine(Vector2::new(cx - c * len, cy + s * len), Vector2::new(cx + c * len, cy - s * len), &b, 1.4, None);
                    let diag = 3.2;
                    dc.DrawLine(Vector2::new(cx - diag, cy - diag), Vector2::new(cx + diag, cy + diag), &b, 1.1, None);
                    dc.DrawLine(Vector2::new(cx + diag, cy - diag), Vector2::new(cx - diag, cy + diag), &b, 1.1, None);
                }
            } else {
                draw_vector_sparkle(dc, cx, cy, color);
            }
            if a > 0.10 {
                let tw = 0.5 + 0.5 * (phase * 4.2).sin();
                fill_rounded(dc, rect(cx + 3.6, cy - 5.4, cx + 5.6, cy - 3.4), 1.0, rgba(255, 255, 255, tw * a * color.a));
            }
        }
        CarouselPage::Prayer => {
            draw_vector_crescent(dc, cx, cy, color);
            if a > 0.10 {
                let tw = (0.45 + 0.55 * (phase * 3.4).cos()).clamp(0.0, 1.0);
                fill_rounded(dc, rect(cx + 3.5, cy - 4.8, cx + 5.5, cy - 2.8), 1.0, rgba(255, 255, 255, tw * a * color.a));
            }
        }
        CarouselPage::Focus => {
            draw_vector_headphones(dc, cx, cy, color);
            if a > 0.10 {
                let sweep_a = phase * 1.8;
                let rx = cx + 7.2 * sweep_a.cos();
                let ry = cy + 7.2 * sweep_a.sin();
                fill_rounded(dc, rect(rx - 1.2, ry - 1.2, rx + 1.2, ry + 1.2), 1.2, rgba(255, 255, 255, 0.85 * a * color.a));
            }
        }
        CarouselPage::Record => {
            stroke_rounded(dc, rect(cx - 5.8, cy - 5.8, cx + 5.8, cy + 5.8), 5.8, color, 1.35);
            let pulse = 2.4 + a * 0.75 * (0.5 + 0.5 * (phase * 3.6).sin());
            fill_rounded(dc, rect(cx - pulse, cy - pulse, cx + pulse, cy + pulse), pulse, color);
        }
        CarouselPage::Mirror => {
            draw_vector_camera(dc, cx, cy, color);
            if a > 0.10 {
                let gl = (0.5 + 0.5 * (phase * 3.0).sin()) * a * color.a;
                fill_rounded(dc, rect(cx - 1.0, cy - 0.7, cx + 1.0, cy + 1.3), 1.0, rgba(255, 255, 255, 0.85 * gl));
            }
        }
    }
}

unsafe fn draw_vector_camera(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    stroke_rounded(dc, rect(cx - 6.0, cy - 4.0, cx + 6.0, cy + 4.5), 2.0, color, 1.3);
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy + 0.3),
                radiusX: 2.2,
                radiusY: 2.2,
            },
            &b,
            1.25,
            None,
        );
        dc.DrawLine(Vector2::new(cx - 2.2, cy - 4.2), Vector2::new(cx + 2.2, cy - 4.2), &b, 1.4, None);
    }
}

unsafe fn draw_vector_sparkle(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx, cy - 6.0), Vector2::new(cx, cy + 6.0), &b, 1.4, None);
        dc.DrawLine(Vector2::new(cx - 6.0, cy), Vector2::new(cx + 6.0, cy), &b, 1.4, None);
        dc.DrawLine(Vector2::new(cx - 3.2, cy - 3.2), Vector2::new(cx + 3.2, cy + 3.2), &b, 1.1, None);
        dc.DrawLine(Vector2::new(cx + 3.2, cy - 3.2), Vector2::new(cx - 3.2, cy + 3.2), &b, 1.1, None);
    }
}

unsafe fn draw_vector_crescent(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &b,
            1.35,
            None,
        );
        dc.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx + 2.0, cy - 1.2),
                radiusX: 2.0,
                radiusY: 2.0,
            },
            &b,
        );
    }
}

unsafe fn draw_vector_headphones(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx - 5.2, cy + 2.5), Vector2::new(cx - 5.2, cy - 2.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 5.2, cy - 2.0), Vector2::new(cx - 2.2, cy - 5.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 2.2, cy - 5.0), Vector2::new(cx + 2.2, cy - 5.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 2.2, cy - 5.0), Vector2::new(cx + 5.2, cy - 2.0), &b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 5.2, cy - 2.0), Vector2::new(cx + 5.2, cy + 2.5), &b, 1.35, None);
    }
    fill_rounded(dc, rect(cx - 6.6, cy + 0.5, cx - 3.6, cy + 5.2), 1.4, color);
    fill_rounded(dc, rect(cx + 3.6, cy + 0.5, cx + 6.6, cy + 5.2), 1.4, color);
}

pub unsafe fn draw_text_aligned_rtl(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    single_line: bool,
) {
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT);
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(if single_line {
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER
    } else {
        DWRITE_PARAGRAPH_ALIGNMENT_NEAR
    });
    let _ = fmt.SetWordWrapping(if single_line {
        DWRITE_WORD_WRAPPING_NO_WRAP
    } else {
        DWRITE_WORD_WRAPPING_WRAP
    });
    let w: Vec<u16> = text.encode_utf16().collect();
    if let Ok(brush) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawText(&w, fmt, &dst, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
    }
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_ios_segmented_control_3(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    track: D2D_RECT_F,
    slide_t: f32,
    s0: (&str, UiAction),
    s1: (&str, UiAction),
    s2: (&str, UiAction),
    fade: f32,
    interactive: bool,
) {
    let tw = (track.right - track.left).max(120.0);
    let th = (track.bottom - track.top).max(20.0);
    fill_rounded(dc, track, th * 0.5, rgba(255, 255, 255, 0.065 * fade));

    let pad = 2.5;
    let seg_w = (tw - pad * 2.0) / 3.0;
    let t = slide_t.clamp(0.0, 2.0);
    let frac_sub = t - t.floor();
    let transit_stretch = ((frac_sub * (1.0 - frac_sub)).max(0.0) * 4.0) * 6.0;
    let pill_w = seg_w + transit_stretch;
    let pill_l = (track.left + pad + t * seg_w - transit_stretch * 0.5)
        .clamp(track.left + pad, track.right - pad - pill_w);
    let pill_r = rect(pill_l, track.top + pad, pill_l + pill_w, track.bottom - pad);
    fill_rounded(dc, pill_r, (th - pad * 2.0) * 0.5, rgba(255, 255, 255, 0.175 * fade));

    let items = [s0, s1, s2];
    for (idx, (lbl, act)) in items.into_iter().enumerate() {
        let sx = track.left + pad + idx as f32 * seg_w;
        let sr = rect(sx, track.top, sx + seg_w, track.bottom);
        let strength = (1.0 - (t - idx as f32).abs()).clamp(0.0, 1.0);
        draw_text_aligned(
            dc,
            if strength > 0.5 { &gpu.styles.bold } else { &gpu.styles.small },
            lbl,
            sr,
            rgba(255, 255, 255, lerp(0.54, 0.96, strength) * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(app, cx, sc, sr.left, track.top, seg_w, th, act);
        }
    }
}

unsafe fn draw_vector_trash(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        // Lid + handle
        dc.DrawLine(Vector2::new(cx - 5.0, cy - 3.0), Vector2::new(cx + 5.0, cy - 3.0), &b, 1.25, None);
        dc.DrawLine(Vector2::new(cx - 2.0, cy - 4.8), Vector2::new(cx + 2.0, cy - 4.8), &b, 1.2, None);
        // Bucket
        stroke_rounded(dc, rect(cx - 3.8, cy - 2.6, cx + 3.8, cy + 5.0), 1.3, color, 1.2);
        dc.DrawLine(Vector2::new(cx - 1.3, cy - 0.5), Vector2::new(cx - 1.3, cy + 3.0), &b, 0.95, None);
        dc.DrawLine(Vector2::new(cx + 1.3, cy - 0.5), Vector2::new(cx + 1.3, cy + 3.0), &b, 0.95, None);
    }
}

unsafe fn draw_vector_plus(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx - 4.5, cy), Vector2::new(cx + 4.5, cy), &b, 1.45, None);
        dc.DrawLine(Vector2::new(cx, cy - 4.5), Vector2::new(cx, cy + 4.5), &b, 1.45, None);
    }
}

unsafe fn draw_vector_arrow_up(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx, cy - 4.5), Vector2::new(cx, cy + 4.5), &b, 1.6, None);
        dc.DrawLine(Vector2::new(cx - 3.6, cy - 0.8), Vector2::new(cx, cy - 4.5), &b, 1.6, None);
        dc.DrawLine(Vector2::new(cx + 3.6, cy - 0.8), Vector2::new(cx, cy - 4.5), &b, 1.6, None);
    }
}

unsafe fn draw_vector_history(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &b,
            1.2,
            None,
        );
        dc.DrawLine(Vector2::new(cx, cy - 2.6), Vector2::new(cx, cy + 0.4), &b, 1.2, None);
        dc.DrawLine(Vector2::new(cx, cy + 0.4), Vector2::new(cx + 2.2, cy + 1.6), &b, 1.2, None);
    }
}

unsafe fn draw_vector_ocr(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        // Minimal scan viewfinder corners + T stroke
        for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let x0 = cx + sx * 4.8;
            let y0 = cy + sy * 4.2;
            dc.DrawLine(Vector2::new(x0, y0), Vector2::new(x0 - sx * 2.2, y0), &b, 1.15, None);
            dc.DrawLine(Vector2::new(x0, y0), Vector2::new(x0, y0 - sy * 2.0), &b, 1.15, None);
        }
        dc.DrawLine(Vector2::new(cx - 2.2, cy - 1.8), Vector2::new(cx + 2.2, cy - 1.8), &b, 1.15, None);
        dc.DrawLine(Vector2::new(cx, cy - 1.8), Vector2::new(cx, cy + 2.2), &b, 1.15, None);
    }
}

unsafe fn draw_vector_copy(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT { rect: rect(cx - 4.0, cy - 4.5, cx + 1.5, cy + 2.0), radiusX: 1.2, radiusY: 1.2 },
            &b,
            1.1,
            None,
        );
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT { rect: rect(cx - 1.5, cy - 2.0, cx + 4.0, cy + 4.5), radiusX: 1.2, radiusY: 1.2 },
            &b,
            1.1,
            None,
        );
    }
}

unsafe fn draw_vector_wand(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Ok(b) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 4.0), Vector2::new(cx + 3.0, cy - 3.0), &b, 1.5, None);
        dc.DrawLine(Vector2::new(cx + 2.5, cy - 5.2), Vector2::new(cx + 2.5, cy - 1.2), &b, 1.1, None);
        dc.DrawLine(Vector2::new(cx + 0.5, cy - 3.2), Vector2::new(cx + 4.5, cy - 3.2), &b, 1.1, None);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_per_digit_odometer(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    key: u64,
    fmt: &IDWriteTextFormat,
    text: &str,
    r: D2D_RECT_F,
    col: D2D1_COLOR_F,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
) {
    let now = get_tick_ms();
    app.update_odometer(key, text, now);

    let any_anim = app
        .odometers
        .get(&key)
        .is_some_and(|st| st.digits.iter().any(|d| d.progress < 0.999));

    if !any_anim {
        draw_text_tabular(gpu, dc, fmt, text, r, col, align, true);
        return;
    }

    let slots = app.odometers.get(&key).map(|s| s.digits.clone()).unwrap_or_default();
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

    let box_w = (r.right - r.left).max(4.0);
    let box_h = (r.bottom - r.top).max(4.0);
    let w16: Vec<u16> = text.encode_utf16().collect();
    let Ok(layout) = gpu.dwrite.CreateTextLayout(&w16, fmt, box_w, box_h) else {
        draw_text_tabular(gpu, dc, fmt, text, r, col, align, true);
        return;
    };
    if let Some(typo) = &gpu.tnum_typography {
        let _ = layout.SetTypography(
            typo,
            DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: w16.len() as u32,
            },
        );
    }

    dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    let travel = box_h.clamp(10.0, 16.0);
    let mut utf16_pos: u32 = 0;
    for (ci, ch) in text.chars().enumerate() {
        let ch_u16_len = ch.len_utf16() as u32;
        let slot = slots.get(ci);
        let progress = slot.map(|s| s.progress).unwrap_or(1.0).clamp(0.0, 1.0);
        let mut hx = 0.0_f32;
        let mut hy = 0.0_f32;
        let mut metrics = DWRITE_HIT_TEST_METRICS::default();
        let got_cell = layout
            .HitTestTextPosition(utf16_pos, false, &mut hx, &mut hy, &mut metrics)
            .is_ok();
        let cell_l = if got_cell { r.left + metrics.left } else { r.left };
        let cell_w = if got_cell { metrics.width.max(4.0) } else { box_w };
        let cell_r = rect(cell_l - 1.5, r.top, cell_l + cell_w + 1.5, r.bottom);

        if progress >= 0.999 {
            let mut sbuf = [0u8; 4];
            let ch_str = ch.encode_utf8(&mut sbuf);
            draw_text_tabular(
                gpu,
                dc,
                fmt,
                ch_str,
                cell_r,
                col,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        } else if let Some(s) = slot {
            let ease = 1.0 - (1.0 - progress).powi(3);
            let out_dy = -s.dir * ease * travel;
            let in_dy = s.dir * (1.0 - ease) * travel;
            if s.prev_ch != ' ' {
                let mut obuf = [0u8; 4];
                let old_str = s.prev_ch.encode_utf8(&mut obuf);
                draw_text_tabular(
                    gpu,
                    dc,
                    fmt,
                    old_str,
                    rect(cell_r.left, cell_r.top + out_dy, cell_r.right, cell_r.bottom + out_dy),
                    rgba_f(col.r, col.g, col.b, col.a * (1.0 - ease)),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
            }
            let mut nbuf = [0u8; 4];
            let new_str = s.next_ch.encode_utf8(&mut nbuf);
            draw_text_tabular(
                gpu,
                dc,
                fmt,
                new_str,
                rect(cell_r.left, cell_r.top + in_dy, cell_r.right, cell_r.bottom + in_dy),
                rgba_f(col.r, col.g, col.b, col.a * ease),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        }
        utf16_pos += ch_u16_len;
    }
    dc.PopAxisAlignedClip();
}

unsafe fn compute_ai_editor_height(gpu: &GpuRenderer, app: &mut AppState, edit_w: f32) -> f32 {
    if app.ai_editor.text.is_empty() {
        return 36.0;
    }
    let utf16: Vec<u16> = app.ai_editor.text.encode_utf16().collect();
    let rtl = contains_arabic_rtl(&app.ai_editor.text);
    let _ = gpu.styles.body.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
    let _ = gpu.styles.body.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let Ok(layout) = gpu.dwrite.CreateTextLayout(&utf16, &gpu.styles.body, edit_w.max(40.0), 600.0) else {
        return 36.0;
    };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    let h = if layout.GetMetrics(&mut metrics).is_ok() {
        (metrics.height + 16.0).clamp(36.0, 84.0)
    } else {
        36.0
    };
    let _ = gpu.styles.body.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    h
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_ai_multiline_editor(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    edit_l: f32,
    edit_top: f32,
    edit_r: f32,
    edit_h: f32,
    placeholder: &str,
    focused: bool,
    fade: f32,
    accent: (f32, f32, f32),
    allow_hits: bool,
) {
    let rtl = !app.ai_editor.text.is_empty() && contains_arabic_rtl(&app.ai_editor.text);
    app.ai_editor.last_rect = (edit_l, edit_top, edit_r, edit_top + edit_h);
    app.ai_editor.last_rtl = rtl;
    if allow_hits {
        push_hit(app, cx, sc, edit_l - 2.0, edit_top, (edit_r - edit_l + 4.0).max(40.0), edit_h, UiAction::AiFocusPrompt);
    }

    let blink_on = !focused || ((get_tick_ms() / 530) % 2 == 0);
    if app.ai_editor.text.is_empty() {
        draw_text_aligned(
            dc,
            &gpu.styles.body,
            placeholder,
            rect(edit_l, edit_top, edit_r, edit_top + edit_h),
            rgba(255, 255, 255, 0.40 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        if focused && blink_on {
            fill_rounded(dc, rect(edit_l + 1.0, edit_top + 10.0, edit_l + 2.5, edit_top + edit_h - 10.0), 0.75, rgba_f(accent.0, accent.1, accent.2, 0.95 * fade));
        }
        app.ai_editor.max_scroll_y = 0.0;
        app.ai_editor.scroll_y = 0.0;
        return;
    }

    let max_w = (edit_r - edit_l - 6.0).max(40.0);
    let view_h = (edit_h - 14.0).max(18.0);
    let utf16: Vec<u16> = app.ai_editor.text.encode_utf16().collect();
    let _ = gpu.styles.body.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let _ = gpu.styles.body.SetTextAlignment(if rtl {
        DWRITE_TEXT_ALIGNMENT_TRAILING
    } else {
        DWRITE_TEXT_ALIGNMENT_LEADING
    });
    let _ = gpu.styles.body.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    let _ = gpu.styles.body.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);

    let Ok(layout) = gpu.dwrite.CreateTextLayout(&utf16, &gpu.styles.body, max_w, 1200.0) else {
        let _ = gpu.styles.body.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
        return;
    };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    let total_h = if layout.GetMetrics(&mut metrics).is_ok() {
        metrics.height
    } else {
        18.0
    };
    app.ai_editor.max_scroll_y = (total_h - view_h).max(0.0);
    app.ai_editor.scroll_y = app.ai_editor.scroll_y.clamp(0.0, app.ai_editor.max_scroll_y);

    let text_top = edit_top + if total_h <= view_h {
        (edit_h - total_h) * 0.5
    } else {
        7.0 - app.ai_editor.scroll_y
    };

    let clip_box = rect(edit_l - 2.0, edit_top + 5.0, edit_r, edit_top + edit_h - 5.0);
    dc.PushAxisAlignedClip(&clip_box, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

    if let Some((sel_s, sel_len)) = app.ai_editor.selection_utf16_range() {
        let mut buf = vec![DWRITE_HIT_TEST_METRICS::default(); 16];
        let mut actual = 0u32;
        let _ = layout.HitTestTextRange(sel_s, sel_len, edit_l, text_top, Some(&mut buf), &mut actual);
        if actual as usize > buf.len() {
            buf.resize(actual as usize, DWRITE_HIT_TEST_METRICS::default());
            let _ = layout.HitTestTextRange(sel_s, sel_len, edit_l, text_top, Some(&mut buf), &mut actual);
        }
        let sel_col = rgba_f(accent.0, accent.1, accent.2, 0.34 * fade);
        for hm in buf.into_iter().take(actual as usize) {
            fill_rounded(dc, rect(hm.left, hm.top, hm.left + hm.width.max(2.0), hm.top + hm.height.max(14.0)), 3.0, sel_col);
        }
    }

    if let Ok(br) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.96 * fade), None) {
        dc.DrawTextLayout(Vector2::new(edit_l, text_top), &layout, &br, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    }

    if focused && blink_on {
        let c_u16 = app.ai_editor.caret_utf16();
        let mut cx_p = 0.0f32;
        let mut cy_p = 0.0f32;
        let mut hm = DWRITE_HIT_TEST_METRICS::default();
        if layout.HitTestTextPosition(c_u16, false, &mut cx_p, &mut cy_p, &mut hm).is_ok() {
            let abs_x = edit_l + cx_p;
            let abs_y = text_top + cy_p;
            let ch = hm.height.clamp(13.0, 20.0);
            fill_rounded(dc, rect(abs_x - 0.75, abs_y + 1.0, abs_x + 0.75, abs_y + ch - 1.0), 0.75, rgba_f(accent.0, accent.1, accent.2, 0.98 * fade));
        }
    }

    dc.PopAxisAlignedClip();

    if app.ai_editor.max_scroll_y > 1.0 {
        let trk_h = (edit_h - 14.0).max(16.0);
        let th_h = (trk_h * (view_h / total_h)).clamp(12.0, trk_h);
        let sy = edit_top + 7.0 + (app.ai_editor.scroll_y / app.ai_editor.max_scroll_y) * (trk_h - th_h);
        fill_rounded(dc, rect(edit_r - 2.5, sy, edit_r, sy + th_h), 1.25, rgba(255, 255, 255, 0.28 * fade));
    }
    let _ = gpu.styles.body.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

pub unsafe fn draw_text_aligned(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    single_line: bool,
) {
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(if single_line {
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER
    } else {
        DWRITE_PARAGRAPH_ALIGNMENT_NEAR
    });
    let _ = fmt.SetWordWrapping(if single_line {
        DWRITE_WORD_WRAPPING_NO_WRAP
    } else {
        DWRITE_WORD_WRAPPING_WRAP
    });
    let w: Vec<u16> = text.encode_utf16().collect();
    if let Ok(brush) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawText(&w, fmt, &dst, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
    }
}

/// Draws single/multi-line text using OpenType Tabular Figures (`tnum`) when available on `GpuRenderer`
/// so live clocks, seekbars, percentages, and timers never horizontally jitter when digits tick.
pub unsafe fn draw_text_tabular(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    single_line: bool,
) {
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(if single_line {
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER
    } else {
        DWRITE_PARAGRAPH_ALIGNMENT_NEAR
    });
    let _ = fmt.SetWordWrapping(if single_line {
        DWRITE_WORD_WRAPPING_NO_WRAP
    } else {
        DWRITE_WORD_WRAPPING_WRAP
    });
    let w: Vec<u16> = text.encode_utf16().collect();
    let max_w = (dst.right - dst.left).max(1.0);
    let max_h = (dst.bottom - dst.top).max(1.0);
    if let Ok(layout) = gpu.dwrite.CreateTextLayout(&w, fmt, max_w, max_h) {
        if let Some(tnum) = &gpu.tnum_typography {
            let _ = layout.SetTypography(
                tnum,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: w.len() as u32,
                },
            );
        }
        if let Ok(brush) = dc.CreateSolidColorBrush(&color, None) {
            dc.DrawTextLayout(
                Vector2::new(dst.left, dst.top),
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    } else {
        draw_text_aligned(dc, fmt, text, dst, color, align, single_line);
    }
}

unsafe fn draw_wrapped_text_rtl(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    rtl: bool,
) {
    let _ = fmt.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let _ = fmt.SetTextAlignment(if rtl {
        DWRITE_TEXT_ALIGNMENT_TRAILING
    } else {
        DWRITE_TEXT_ALIGNMENT_LEADING
    });
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
    let w: Vec<u16> = text.encode_utf16().collect();
    if let Ok(brush) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawText(
            &w,
            fmt,
            &dst,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

unsafe fn draw_styled_layout_rtl(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    plain_text: &str,
    bold_spans: &[(u32, u32)],
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    rtl: bool,
) {
    let _ = fmt.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let _ = fmt.SetTextAlignment(if rtl {
        DWRITE_TEXT_ALIGNMENT_TRAILING
    } else {
        DWRITE_TEXT_ALIGNMENT_LEADING
    });
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);

    let w: Vec<u16> = plain_text.encode_utf16().collect();
    let max_w = (dst.right - dst.left).max(40.0);
    let max_h = (dst.bottom - dst.top).max(16.0);
    let Ok(layout) = gpu.dwrite.CreateTextLayout(&w, fmt, max_w, max_h) else {
        let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
        return;
    };
    for &(start, len) in bold_spans {
        let _ = layout.SetFontWeight(
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_TEXT_RANGE {
                startPosition: start,
                length: len,
            },
        );
    }
    if let Ok(brush) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawTextLayout(
            Vector2::new(dst.left, dst.top),
            &layout,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
    }
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

unsafe fn draw_text_scrolled(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
) {
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
    let w: Vec<u16> = text.encode_utf16().collect();
    if let Ok(brush) = dc.CreateSolidColorBrush(&color, None) {
        dc.DrawText(&w, fmt, &dst, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
    }
}

unsafe fn measure_wrapped_height(
    gpu: &GpuRenderer,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_w: f32,
) -> f32 {
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
    let w: Vec<u16> = text.encode_utf16().collect();
    let Ok(layout) = gpu.dwrite.CreateTextLayout(&w, fmt, max_w.max(40.0), 10000.0) else {
        return 40.0;
    };
    let mut metrics = DWRITE_TEXT_METRICS::default();
    if layout.GetMetrics(&mut metrics).is_ok() {
        metrics.height
    } else {
        40.0
    }
}

#[inline]
fn padded_rtl_lyric_span(vp_left: f32, vp_right: f32, line_scale: f32) -> (f32, f32) {
    let pad_x = 18.0_f32;
    let anchor_x = vp_right - pad_x;
    let safe_w = (vp_right - vp_left - pad_x * 2.0).max(80.0);
    let rtl_left = anchor_x - (safe_w / line_scale.max(1.0));
    (rtl_left, anchor_x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metaball_bridge_parameters_pinch_smoothly_across_t() {
        let (e0, p0) = compute_metaball_neck(220.0, 0.05);
        let (e1, p1) = compute_metaball_neck(220.0, 0.85);
        assert!(e0 > p0);
        assert!(p0 > p1);
        assert!(e0 > e1);
    }

    #[test]
    fn rtl_lyric_scaled_bounds_stay_inside_padded_viewport() {
        let vp_left = 360.0;
        let vp_right = 680.0;
        let scale = 1.075;
        let (rtl_left, anchor_x) = padded_rtl_lyric_span(vp_left, vp_right, scale);
        let scaled_left = anchor_x - (anchor_x - rtl_left) * scale;
        assert!((anchor_x - (vp_right - 18.0)).abs() < 0.01);
        assert!((scaled_left - (vp_left + 18.0)).abs() < 0.05);
        assert!(scaled_left > vp_left);
        assert!(anchor_x < vp_right);
    }
}
