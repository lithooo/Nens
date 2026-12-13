//! Direct2D Frameless Dynamic Island renderer:
//! OLED Classic Solid Black, harmonized album-art ambient glow,
//! smooth bezel glide transitions, per-page spring morphing, tactile micro-interactions,
//! Apple Music fade-masked synced lyrics, Shelf + Clipboard History, Ask Gemini AI + Snip,
//! and frameless consistent-timestamp Egypt Prayer Solar Arc.

#![allow(unused_imports, dead_code)]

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
    AccentColorMode, AiMode, ExpandedSizePreset, FloatingLyricsStyle, FocusSoundKind,
    MascotExpression, MediaBgMode, MediaBgPreset, MotionPreset, NotchShapeMode, RecFormat,
    RecFps, RecResolution, RecTarget,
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

mod ai;
mod compact;
mod focus;
mod media;
mod overlays;
mod primitives;
mod record;
mod shelf;
mod side_islands;

pub use compact::{draw_floating_lyrics_styled, draw_mascot_eyes_expr};
pub use overlays::compute_metaball_neck;
pub(crate) use primitives::{
    button_magnetic_offset, draw_media_bg_backdrop_custom, draw_page_dock_icon,
    draw_rounded_bitmap, draw_text_aligned, draw_text_aligned_rtl, draw_text_bi, draw_text_tabular,
    fill_rounded, mirror_rect_x, rect, resolve_media_bg_palette, stroke_rounded,
};

use ai::*;
use compact::*;
use focus::*;
use media::*;
use overlays::*;
use primitives::*;
use record::*;
use shelf::*;
use side_islands::*;

static LOGGED_END_DRAW_ERR: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn render_app(gpu: &mut GpuRenderer, app: &mut AppState) {
    crate::i18n::set_active_language(app.config.language);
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
    if app.mirror_use_phone_cam {
        if let Some(ref jpg) = app.phone_webcam_jpeg {
            gpu.sync_webcam_jpeg(app.is_webcam_viewing_now(), app.phone_webcam_seq, jpg);
        }
    } else {
        gpu.sync_webcam_bitmap(
            app.webcam_frame.active && app.webcam_frame.ready,
            app.webcam_frame.revision,
            app.webcam_frame.width,
            app.webcam_frame.height,
            &app.webcam_frame.bgra,
        );
    }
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
                let hint_op = app.config.top_edge_hint_opacity.clamp(0.05, 1.0);
                let hint_col = rgba(255, 255, 255, hint_op);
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
    let overlay_active = is_eyes_isolated
        || app.webcam_overlay_open
        || app.notif_inbox_open
        || app.onboarding_active
        || app.lightbox_target.is_some();
    let allow_media_glow = is_media_ambient_allowed(
        app.lifecycle,
        app.active_page,
        app.config.media_ambient_glow,
        overlay_active,
    );
    let eff_amb = if !allow_media_glow {
        0.0
    } else if matches!(app.config.accent_override, AccentColorMode::Custom(_)) {
        amb_strength.max(0.35)
    } else if app.media.has_session && amb_strength > 0.01 {
        app.ambient_alpha.value.clamp(0.0, 1.5)
    } else {
        0.0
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

        // 2. Dreamy Liquid-Blurred Beat-Reactive Media Background (strictly Media tab + toggle gated)
        let custom_media_bg = !matches!(app.config.media_bg_mode, MediaBgMode::AlbumArtAdaptive);
        let liquid_w = if allow_media_glow
            && app.config.album_liquid_bg_enabled
            && (app.media.has_session || custom_media_bg)
        {
            let pages = app.enabled_pages();
            let exp_w = pages
                .iter()
                .position(|p| *p == CarouselPage::Music)
                .map(|slot| (1.0 - wrapped_page_delta_n(slot, app.page_pos.value, pages.len().max(1)).abs()).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            exp_w * ex * vis * (1.0 - ds * 1.4).max(0.0)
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

        let show_live_glow = app.live_state.active
            && ex > 0.18
            && app.active_page == CarouselPage::Ai
            && app.ai_mode == AiMode::Live;
        if is_eyes_isolated || app.lifecycle != NotchLifecycle::Expanded {
            // Closed idle/recording/notification pills & EyesPeek stay pure #000000 OLED black
        } else if show_live_glow {
            let amp = app.live_state.voice_amp.clamp(0.0, 1.0);
            let pulse = 0.12 + 0.16 * amp;
            let live_col = if app.live_state.conn_state == LiveConnectionState::Speaking {
                rgba(56, 189, 248, pulse)
            } else {
                rgba(52, 211, 153, pulse)
            };
            paint_radial_glow(&dc, center_x, island_y + ph * 0.45, pw * 0.50, ph * 0.95, live_col);
        } else if (app.ai_busy || app.voice_visual.active) && app.active_page == CarouselPage::Ai {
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
                dc.SetTransform(&content_tx);
                let fade = ((ex - 0.16) / 0.65).clamp(0.0, 1.0) * (vis / 0.15).clamp(0.0, 1.0) * (1.0 - ds * 1.8).max(0.0);
                draw_expanded_content(gpu, &dc, app, center_x, sc, base_left, base_w, base_h, fade, sharp);
            }

            // Matched-Geometry Album Art glide when expanding/collapsing Music tab
            if ex > 0.02 && ex < 0.98 && app.active_page == CarouselPage::Music && app.media.has_session {
                if let (Some((cx0, cy0, cw0, ch0, cr0)), Some((ex0, ey0, ew0, eh0, er0)), Some(bmp)) = (
                    app.last_compact_art_rect,
                    app.last_expanded_art_rect,
                    &gpu.media_art_bmp,
                ) {
                    let m_t = smooth_step(0.02, 0.98, ex);
                    let gx = lerp(cx0, ex0, m_t);
                    let gy = lerp(cy0, ey0, m_t);
                    let gw = lerp(cw0, ew0, m_t);
                    let gh = lerp(ch0, eh0, m_t);
                    let gr = lerp(cr0, er0, m_t);
                    let g_alpha = (vis / 0.14).clamp(0.0, 1.0) * (1.0 - ds * 1.8).max(0.0);
                    dc.SetTransform(&content_tx);
                    draw_rounded_bitmap(&dc, bmp, rect(gx, gy, gx + gw, gy + gh), gr, g_alpha);
                }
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
            app.update_pill_bounds_dip = None;
        } else if app.update_pill_t.value > 0.015
            && vis > 0.05
            && app.available_update.is_some()
            && !app.update_pill_dismissed
        {
            let upd_t = app.update_pill_t.value.clamp(0.0, 1.0);
            let upd_y = island_y + ph + lerp(-18.0, 9.0, upd_t);
            draw_detached_update_pill(&dc, gpu, app, center_x, upd_y, sc, upd_t * vis);
        } else {
            app.update_pill_bounds_dip = None;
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

/// Returns `true` only when Media-tab reactive album-art ambient glow is permitted:
/// Notch is expanded on the Media tab (`CarouselPage::Music`), no overlay blocks it,
/// and `media_ambient_glow` is enabled in config.
#[must_use]
pub fn is_media_ambient_allowed(
    lifecycle: NotchLifecycle,
    active_page: CarouselPage,
    media_ambient_glow: bool,
    overlay_active: bool,
) -> bool {
    media_ambient_glow
        && !overlay_active
        && lifecycle == NotchLifecycle::Expanded
        && active_page == CarouselPage::Music
}

/// Computes the effective reactive album-art ambient glow multiplier.
///
/// Always returns `0.0` for all non-Media tabs (Focus, Recorder, Ask AI, Shelf,
/// Prayer, Mirror), Notifications/overlays, closed idle/recording pills, Mascot
/// Eyes peek states, or when `media_ambient_glow` is disabled.
#[must_use]
pub fn effective_media_ambient_glow(
    lifecycle: NotchLifecycle,
    active_page: CarouselPage,
    media_ambient_glow: bool,
    ambient_glow_strength: f32,
    has_media_session: bool,
    base_ambient_alpha: f32,
    overlay_active: bool,
) -> f32 {
    if !is_media_ambient_allowed(lifecycle, active_page, media_ambient_glow, overlay_active)
        || !has_media_session
    {
        return 0.0;
    }
    let strength = ambient_glow_strength.clamp(0.0, 1.5);
    if strength <= 0.01 {
        return 0.0;
    }
    (base_ambient_alpha.clamp(0.0, 1.5) * strength).clamp(0.0, 1.5)
}

/// Derives a refined monochrome/pearl-tinted accent harmonized with custom swatch, or Media-tab album art when on the Media tab.
fn harmonized_accent(app: &AppState) -> (f32, f32, f32) {
    if let AccentColorMode::Custom([cr, cg, cb]) = app.config.accent_override {
        return (
            (cr as f32 / 255.0).clamp(0.0, 1.0),
            (cg as f32 / 255.0).clamp(0.0, 1.0),
            (cb as f32 / 255.0).clamp(0.0, 1.0),
        );
    }

    let overlay_active = app.webcam_overlay_open
        || app.notif_inbox_open
        || app.onboarding_active
        || app.lightbox_target.is_some();
    if !is_media_ambient_allowed(
        app.lifecycle,
        app.active_page,
        app.config.media_ambient_glow,
        overlay_active,
    ) {
        return (0.86_f32, 0.89_f32, 0.96_f32);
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

    let (raw_r, raw_g, raw_b) = clamp_ambient_rgb_luminance([
        app.ambient_r.value,
        app.ambient_g.value,
        app.ambient_b.value,
    ]);
    let amt = app.ambient_alpha.value.clamp(0.0, 1.0);

    let ts = resolve_theme_spec(app);
    let (base_r, base_g, base_b) = if let Some([pr, pg, pb]) = ts.preset_accent {
        (pr as f32 / 255.0, pg as f32 / 255.0, pb as f32 / 255.0)
    } else {
        (0.86_f32, 0.89_f32, 0.96_f32)
    };

    let tinted_r = lerp(0.92, raw_r, 0.72);
    let tinted_g = lerp(0.92, raw_g, 0.72);
    let tinted_b = lerp(0.92, raw_b, 0.72);

    (
        lerp(base_r, tinted_r, amt),
        lerp(base_g, tinted_g, amt),
        lerp(base_b, tinted_b, amt),
    )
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
    sharp: f32,
) {
    let pad = 20.0;
    let inner_x = left + pad;
    let inner_w = pw - pad * 2.0;
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);

    if app.onboarding_active {
        draw_onboarding_wizard(
            dc,
            gpu,
            app,
            left,
            0.0,
            pw,
            ph,
            cx,
            sc,
            fade,
            rgba_f(acc_r, acc_g, acc_b, fade),
        );
        return;
    }

    // 1. Whisper-clean Minimal Header: Date & Time (left) · Optional Transient Toast (center) · Wave + Borderless Pin/Gear (right)
    // Horizontally mirrored around header center when Arabic RTL is active.
    let rtl = crate::i18n::is_rtl(app.config.language);
    let hdr_cx = inner_x + inner_w * 0.5;
    let hdr_y = 12.0;
    let dt_str = format_header_datetime();
    let dt_r = mirror_rect_x(rect(inner_x, hdr_y, inner_x + 150.0, hdr_y + 20.0), hdr_cx, rtl);
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        &dt_str,
        dt_r,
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
                let pill_r = rect(inner_x + 138.0, hdr_y + 1.0, inner_x + inner_w - 138.0, hdr_y + 19.0);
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
                    rect(inner_x + 148.0, hdr_y, inner_x + inner_w - 146.0, hdr_y + 20.0),
                    rgba(186, 214, 248, 0.80 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                );
            }
        }
    }

    // Header Right (or Left in Arabic RTL): Borderless Minimal Settings, Pin, and Quick Webcam Mirror Icons
    let gear_id = action_control_id(&UiAction::OpenSettingsSection(SettingsSection::General));
    let (g_hov, g_prs) = app.control_anim(gear_id);
    let gear_cx = crate::i18n::mirror_x(inner_x, inner_w, inner_x + inner_w - 23.0, 24.0, rtl) + 12.0;
    let gear_cy = hdr_y + 10.0;
    if g_hov > 0.02 {
        fill_rounded(dc, rect(gear_cx - 12.0, gear_cy - 11.0, gear_cx + 12.0, gear_cy + 11.0), 11.0, rgba(26, 26, 29, 0.92 * g_hov * fade));
    }
    let gear_col = rgba(255, 255, 255, lerp(0.50, 0.96, g_hov) * fade);
    let gear_rot = (app.gear_nudge_spring.value * 0.55).clamp(-0.65, 0.65);
    dc.SetTransform(
        &(scale_around_point(gear_cx, gear_cy, button_tactile_scale_bounce(app, gear_id, g_hov, g_prs))
            * rotate_around_point(gear_cx, gear_cy, gear_rot)
            * notch_base_tx(app, cx, sc)),
    );
    draw_vector_gear(dc, gear_cx, gear_cy, gear_col);
    dc.SetTransform(&notch_base_tx(app, cx, sc));
    push_hit(app, cx, sc, gear_cx - 12.0, hdr_y - 1.0, 24.0, 22.0, UiAction::OpenSettingsSection(SettingsSection::General));

    let pin_id = action_control_id(&UiAction::TogglePin);
    let (p_hov, p_prs) = app.control_anim(pin_id);
    let pin_cx = if rtl { gear_cx + 26.0 } else { gear_cx - 26.0 };
    let pin_cy = gear_cy;
    if app.pinned {
        paint_radial_glow(dc, pin_cx, pin_cy, 15.0, 15.0, rgba_f(acc_r, acc_g, acc_b, 0.24 * fade));
    } else if p_hov > 0.02 {
        fill_rounded(dc, rect(pin_cx - 12.0, pin_cy - 11.0, pin_cx + 12.0, pin_cy + 11.0), 11.0, rgba(26, 26, 29, 0.92 * p_hov * fade));
    }
    let pin_col = if app.pinned {
        rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
    } else {
        rgba(255, 255, 255, lerp(0.48, 0.92, p_hov) * fade)
    };
    dc.SetTransform(&(scale_around_point(pin_cx, pin_cy, button_tactile_scale_bounce(app, pin_id, p_hov, p_prs)) * notch_base_tx(app, cx, sc)));
    draw_vector_pin(dc, pin_cx, pin_cy, app.pinned, pin_col);
    dc.SetTransform(&notch_base_tx(app, cx, sc));
    push_hit(app, cx, sc, pin_cx - 12.0, hdr_y - 1.0, 24.0, 22.0, UiAction::TogglePin);

    // Quick Instant Webcam Mirror Toggle Button
    let cam_id = action_control_id(&UiAction::WebcamToggleOverlay);
    let (c_hov, c_prs) = app.control_anim(cam_id);
    let cam_cx = if rtl { pin_cx + 26.0 } else { pin_cx - 26.0 };
    let cam_cy = gear_cy;
    let cam_on = app.webcam_overlay_open || app.active_page == CarouselPage::Mirror;
    if cam_on {
        paint_radial_glow(dc, cam_cx, cam_cy, 14.0, 14.0, rgba(48, 209, 88, 0.26 * fade));
    } else if c_hov > 0.02 {
        fill_rounded(dc, rect(cam_cx - 12.0, cam_cy - 11.0, cam_cx + 12.0, cam_cy + 11.0), 11.0, rgba(26, 26, 29, 0.92 * c_hov * fade));
    }
    let cam_col = if cam_on {
        rgba(74, 222, 128, 0.98 * fade)
    } else {
        rgba(255, 255, 255, lerp(0.46, 0.92, c_hov) * fade)
    };
    dc.SetTransform(&(scale_around_point(cam_cx, cam_cy, button_tactile_scale_bounce(app, cam_id, c_hov, c_prs)) * notch_base_tx(app, cx, sc)));
    draw_vector_camera(dc, cam_cx, cam_cy, cam_col);
    dc.SetTransform(&notch_base_tx(app, cx, sc));
    push_hit(app, cx, sc, cam_cx - 12.0, hdr_y - 1.0, 24.0, 22.0, UiAction::WebcamToggleOverlay);

    // Persistent Notification Inbox Bell Button + Unread Badge
    let bell_id = action_control_id(&UiAction::ToggleNotifInbox);
    let (b_hov, b_prs) = app.control_anim(bell_id);
    let bell_cx = if rtl { cam_cx + 26.0 } else { cam_cx - 26.0 };
    let bell_cy = gear_cy;
    let unread_cnt = app.unread_inbox_count();
    if app.notif_inbox_open {
        paint_radial_glow(dc, bell_cx, bell_cy, 14.0, 14.0, rgba_f(acc_r, acc_g, acc_b, 0.26 * fade));
    } else if b_hov > 0.02 {
        fill_rounded(dc, rect(bell_cx - 12.0, bell_cy - 11.0, bell_cx + 12.0, bell_cy + 11.0), 11.0, rgba(26, 26, 29, 0.92 * b_hov * fade));
    }
    let bell_col = if app.notif_inbox_open {
        rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
    } else if unread_cnt > 0 {
        rgba(248, 250, 252, 0.96 * fade)
    } else {
        rgba(255, 255, 255, lerp(0.46, 0.92, b_hov) * fade)
    };
    let bell_rot = (app.bell_swing_spring.value * 0.42).clamp(-0.55, 0.55);
    dc.SetTransform(
        &(scale_around_point(bell_cx, bell_cy, button_tactile_scale_bounce(app, bell_id, b_hov, b_prs))
            * rotate_around_point(bell_cx, bell_cy - 5.0, bell_rot)
            * notch_base_tx(app, cx, sc)),
    );
    draw_vector_bell(dc, bell_cx, bell_cy, bell_col);
    if unread_cnt > 0 && !app.notif_inbox_open {
        let bx = bell_cx + 4.8;
        let by = bell_cy - 4.8;
        if unread_cnt > 9 {
            fill_rounded(dc, rect(bx - 4.0, by - 4.0, bx + 6.0, by + 4.5), 4.0, rgba(244, 63, 94, fade));
        } else {
            fill_rounded(dc, rect(bx - 4.0, by - 4.0, bx + 4.5, by + 4.5), 4.2, rgba(244, 63, 94, fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &unread_cnt.to_string(),
                rect(bx - 5.0, by - 5.0, bx + 5.5, by + 5.0),
                rgba(255, 255, 255, fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        }
    }
    dc.SetTransform(&notch_base_tx(app, cx, sc));
    push_hit(app, cx, sc, bell_cx - 12.0, hdr_y - 1.0, 24.0, 22.0, UiAction::ToggleNotifInbox);

    let mut hdr_left_edge = if rtl { bell_cx + 16.0 } else { bell_cx - 16.0 };
    if app.config.visualizer_enabled && app.media.has_session {
        let wave_x = if rtl { bell_cx + 22.0 } else { bell_cx - 38.0 };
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
        hdr_left_edge = if rtl { wave_x + 26.0 } else { wave_x - 10.0 };
    }

    // iOS Privacy Indicator Dots (Green = Camera, Orange = Microphone w/ 1-click mute)
    if app.config.privacy_indicators_enabled {
        let mut px = if rtl { hdr_left_edge + 6.0 } else { hdr_left_edge - 6.0 };
        if app.privacy.mic_active {
            draw_mic_privacy_dot(dc, app, cx, sc, px, gear_cy, 3.2, app.privacy.mic_muted, fade);
            if rtl { px += 12.0; } else { px -= 12.0; }
        }
        if app.privacy.camera_active {
            paint_radial_glow(dc, px, gear_cy, 7.5, 7.5, rgba(48, 209, 88, 0.30 * fade));
            fill_rounded(dc, rect(px - 3.2, gear_cy - 3.2, px + 3.2, gear_cy + 3.2), 3.2, rgba(48, 209, 88, fade));
        }
    }

    // 2. Frameless Modular Carousel Viewport (or Instant Webcam Overlay) — subtle sharp scale ONLY inside viewport
    let inbox_blocking = app.notif_inbox_open || app.notif_inbox_t.value > 0.12;
    let content_y = 38.0;
    let content_h = (ph - content_y - 26.0).max(110.0);
    let clip_r = rect(left + 4.0, content_y, left + pw - 4.0, content_y + content_h);
    let page_w = (inner_w - 18.0).max(200.0);
    let page_x_base = inner_x + 9.0;
    let stride = page_w + 40.0;
    let pos = app.page_pos.value;
    let enabled_pages = app.enabled_pages();
    let page_count = enabled_pages.len().max(1);
    let base_tx = notch_base_tx(app, cx, sc);
    let vp_tx = scale_around_point(cx, content_y + content_h * 0.45, lerp(0.985, 1.0, sharp)) * base_tx;
    let vp_fade = fade * (0.76 + 0.24 * sharp);

    if app.webcam_overlay_open {
        dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        dc.SetTransform(&vp_tx);
        draw_webcam_mirror_panel(gpu, dc, app, cx, sc, page_x_base, content_y, page_w, content_h + 10.0, vp_fade, !inbox_blocking);
        dc.SetTransform(&base_tx);
        dc.PopAxisAlignedClip();
        if app.notif_inbox_t.value > 0.015 {
            draw_notif_inbox_drawer(gpu, dc, app, cx, sc, left, pw, ph, fade, acc_r, acc_g, acc_b);
        }
        return;
    }

    {
        dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        dc.SetTransform(&vp_tx);
        for (slot_idx, &page) in enabled_pages.iter().enumerate() {
            let delta = wrapped_page_delta_n(slot_idx, pos, page_count);
            let dist = delta.abs();
            if dist >= 0.99 {
                continue;
            }
            let px = page_x_base + delta * stride * 0.92;
            let ease_dist = smooth_step(0.0, 0.92, dist);
            let p_fade = vp_fade * (1.0 - ease_dist).clamp(0.0, 1.0);
            let interactive = !inbox_blocking && page == app.active_page && dist < 0.25;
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
        dc.SetTransform(&base_tx);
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

    if !inbox_blocking {
        push_hit(app, cx, sc, left + 2.0, arrow_cy - 18.0, 22.0, 36.0, UiAction::PrevPage);
        push_hit(app, cx, sc, left + pw - 24.0, arrow_cy - 18.0, 22.0, 36.0, UiAction::NextPage);
    }

    // 4. Minimal Bottom Pagination Dots -> Fluid Floating Pill Dock w/ Neighbor Nudge & Tooltip
    let dt = app.dock_t.value.clamp(0.0, 1.08);
    let dt_clamped = dt.clamp(0.0, 1.0);
    let dot_y = lerp(ph - 11.5, ph - 16.5, smooth_step(0.0, 1.0, dt_clamped));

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

    let dock_gap = 4.0;
    let mut slot_widths = Vec::with_capacity(page_count);
    let mut slot_labels: Vec<&'static str> = Vec::with_capacity(page_count);
    for &p in &enabled_pages {
        let lbl = crate::i18n::tr(app.config.language, p.label());
        slot_labels.push(lbl);
        if p == app.active_page {
            let active_w = (lbl.chars().count() as f32 * 5.8 + 30.0).clamp(58.0, 92.0);
            slot_widths.push(active_w);
        } else {
            slot_widths.push(24.0);
        }
    }
    let total_dock_w: f32 =
        slot_widths.iter().sum::<f32>() + dock_gap * (page_count.saturating_sub(1) as f32);
    let hover_w = total_dock_w + 48.0;
    app.dock_bounds_dip = Some(scale_bounds_dip(
        app.notch_top_y_dip,
        cx,
        sc,
        cx - hover_w * 0.5,
        ph - 35.0,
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

    let mut slot_centers = Vec::with_capacity(page_count);
    {
        let mut sx = cx - total_dock_w * 0.5;
        for sw in &slot_widths {
            slot_centers.push(sx + sw * 0.5);
            sx += sw + dock_gap;
        }
    }

    let dot_fade = (1.0 - smooth_step(0.05, 0.48, dt_clamped)) * fade;
    let icon_alpha = smooth_step(0.14, 0.72, dt_clamped) * fade;
    let base_tx = notch_base_tx(app, cx, sc);

    // Pure Apple / iOS / Phantom minimalist dock (zero glow, zero harsh box borders, zero floating tooltip)
    let mut item_ts = Vec::with_capacity(page_count);
    let mut item_xs = Vec::with_capacity(page_count);
    let mut item_ys = Vec::with_capacity(page_count);
    for (idx, _) in enabled_pages.iter().enumerate() {
        let wave_delay = idx as f32 * 0.025;
        let raw_t = ((dt - wave_delay) / (1.0 - (page_count as f32 * 0.020)).max(0.60)).clamp(0.0, 1.05);
        let ease_t = smooth_step(0.0, 1.0, raw_t.clamp(0.0, 1.0)) + (raw_t - 1.0).max(0.0) * 0.45;
        let float_lift = lerp(2.8, 0.0, ease_t.clamp(0.0, 1.05));
        let base_ix = lerp(dot_centers[idx], slot_centers[idx], ease_t);
        let (mag_prox, nudge_x) = if cursor_over_dock {
            let d = base_ix - cursor_log_x;
            let norm = d / 26.0;
            let prox = (-norm * norm).exp() * dt_clamped;
            let nudge = norm * (-norm * norm * 0.72).exp() * 4.5 * dt_clamped;
            (prox, nudge)
        } else {
            (0.0, 0.0)
        };
        let ix = base_ix + nudge_x;
        let iy = dot_y + float_lift - mag_prox * 1.4;
        item_ts.push((ease_t, mag_prox));
        item_xs.push(ix);
        item_ys.push(iy);
    }

    // Borderless inline-expanding #1C1C20 active pill (`Icon + concise inline label`, zero glow)
    let mut active_pill_reveal = 1.0;
    if icon_alpha > 0.015 {
        if let Some(active_slot) = enabled_pages.iter().position(|&p| p == app.active_page) {
            let target_ix = slot_centers[active_slot];
            let target_w = slot_widths[active_slot];
            let target_iy = item_ys[active_slot];
            if !app.dock_capsule_initialized {
                app.dock_capsule_x.snap(target_ix);
                app.dock_pill_w.snap(target_w);
                app.dock_capsule_initialized = true;
            } else {
                app.dock_capsule_x.set_target(target_ix);
                app.dock_pill_w.set_target(target_w);
            }
            let cap_x = app.dock_capsule_x.value.clamp(left + 20.0, left + pw - 20.0);
            let cap_w = app.dock_pill_w.value.clamp(24.0, 108.0);
            let cap_r = rect(cap_x - cap_w * 0.5, target_iy - 10.5, cap_x + cap_w * 0.5, target_iy + 10.5);
            fill_rounded(dc, cap_r, 10.5, rgba(28, 28, 32, 0.96 * icon_alpha));
            active_pill_reveal = (1.0 - (cap_x - target_ix).abs() / 34.0).clamp(0.0, 1.0);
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
            let covered_by_worm = dt_clamped < 0.06 && closeness > 0.85;
            if !covered_by_worm {
                let stretch = (ease_t.clamp(0.0, 1.0) * (1.0 - ease_t.clamp(0.0, 1.0)) * 3.4).max(0.0);
                let cur_w = lerp(5.0, 8.0, dt_clamped) + stretch * 2.6;
                let cur_h = lerp(5.0, 8.0, dt_clamped);
                let dot_col = if active && dt_clamped > 0.05 {
                    rgba_f(
                        lerp(1.0, acc_r, dt_clamped),
                        lerp(1.0, acc_g, dt_clamped),
                        lerp(1.0, acc_b, dt_clamped),
                        lerp(0.26, 0.94, closeness) * dot_fade,
                    )
                } else {
                    let base_a = if dt_clamped < 0.06 { 0.28 } else { lerp(0.26, 0.94, closeness) };
                    rgba(255, 255, 255, base_a * dot_fade)
                };
                fill_rounded(
                    dc,
                    rect(ix - cur_w * 0.5, iy - cur_h * 0.5, ix + cur_w * 0.5, iy + cur_h * 0.5),
                    (cur_h * 0.5).min(cur_w * 0.5),
                    dot_col,
                );
            }
        }

        if icon_alpha > 0.015 {
            let pid = action_control_id(&UiAction::SelectPage(p));
            let (ihov, iprs) = app.control_anim(pid);
            let focus_p = mag_prox.max(ihov);
            let sw = slot_widths[idx];
            let icon_draw_x = if active {
                ix - sw * 0.5 + 13.0
            } else {
                ix
            };
            let mag_scale = 1.0 + if active { 0.08 * focus_p } else { 0.20 * mag_prox };

            let ic_col = if active {
                rgba(248, 250, 252, 0.98 * icon_alpha)
            } else {
                rgba(255, 255, 255, lerp(0.50, 0.94, focus_p) * icon_alpha)
            };
            let sc_eff = 0.80
                * lerp(0.72, 1.0, ease_t.clamp(0.0, 1.05))
                * mag_scale
                * button_tactile_scale_bounce(app, pid, ihov * 0.35, iprs);
            let icon_tx = scale_around_point(icon_draw_x, iy, sc_eff) * base_tx;
            dc.SetTransform(&icon_tx);
            let anim_enabled = app.config.animated_tab_icons_enabled
                && app.config.motion_preset != MotionPreset::ReducedMotion;
            let kick = app.dock_icon_kicks[p as usize].value;
            draw_page_dock_icon(
                dc,
                &icon_tx,
                p,
                icon_draw_x,
                iy,
                ic_col,
                anim_enabled,
                kick,
                &app.spectrum,
                app.media.is_playing,
            );
            dc.SetTransform(&base_tx);

            if active && dt_clamped > 0.40 && active_pill_reveal > 0.05 {
                let lbl_r = rect(
                    ix - sw * 0.5 + 22.0,
                    iy - 8.0,
                    ix + sw * 0.5 - 6.0,
                    iy + 8.0,
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    slot_labels[idx],
                    lbl_r,
                    rgba(248, 250, 252, 0.95 * icon_alpha * active_pill_reveal),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
            }
        }

        if !inbox_blocking {
            if dt_clamped > 0.45 {
                let sw = slot_widths[idx] + dock_gap * 0.8;
                push_hit(app, cx, sc, ix - sw * 0.5, dot_y - 12.0, sw, 22.0, UiAction::SelectPage(p));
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
    }

    // Split-Wrap Pagination Pill (smooth glide on adjacent, split edge dissolve on Camera <-> Media wrap)
    if dot_fade > 0.015 && dt_clamped < 0.28 && !dot_centers.is_empty() {
        let worm_i = app.page_worm_pos.rem_euclid(page_count as f32);
        let i0 = (worm_i.floor() as usize) % page_count;
        let i1 = (i0 + 1) % page_count;
        let frac = worm_i - worm_i.floor();
        let worm_fade = (1.0 - dt_clamped / 0.28).clamp(0.0, 1.0) * dot_fade;
        let is_wrap_boundary = page_count > 2 && i0 == page_count - 1 && i1 == 0 && frac > 0.001 && frac < 0.999;

        if is_wrap_boundary {
            let out_t = smooth_step(0.0, 0.65, frac);
            let out_a = worm_fade * (1.0 - out_t);
            let out_w = lerp(15.0, 5.4, out_t);
            if out_a > 0.02 {
                let ox = dot_centers[i0];
                let oy = item_ys[i0];
                fill_rounded(
                    dc,
                    rect(ox - out_w * 0.5, oy - 2.7, ox + out_w * 0.5, oy + 2.7),
                    2.7,
                    rgba(255, 255, 255, 0.96 * out_a),
                );
            }
            let in_t = smooth_step(0.35, 1.0, frac);
            let in_a = worm_fade * in_t;
            let in_w = lerp(5.4, 15.0, in_t);
            if in_a > 0.02 {
                let ix = dot_centers[i1];
                let iy = item_ys[i1];
                fill_rounded(
                    dc,
                    rect(ix - in_w * 0.5, iy - 2.7, ix + in_w * 0.5, iy + 2.7),
                    2.7,
                    rgba(255, 255, 255, 0.96 * in_a),
                );
            }
        } else {
            let worm_cx = lerp(dot_centers[i0], dot_centers[i1], frac);
            let worm_cy = lerp(item_ys[i0], item_ys[i1], frac);
            let worm_w = 15.0 + 10.0 * app.page_worm_stretch;
            let worm_h = lerp(5.4, 4.6, (app.page_worm_stretch / 0.45).clamp(0.0, 1.0));
            fill_rounded(
                dc,
                rect(worm_cx - worm_w * 0.5, worm_cy - worm_h * 0.5, worm_cx + worm_w * 0.5, worm_cy + worm_h * 0.5),
                worm_h * 0.5,
                rgba(255, 255, 255, 0.96 * worm_fade),
            );
        }
    }

    // Subtle Bottom-Edge Drag Resize Grip Pill + Preset Tag while Dragging
    let grip_w = 44.0_f32;
    let grip_h = 3.0_f32;
    let grip_y = ph - 5.2;
    let (gl, gt, gr, gb) = scale_bounds_dip(
        app.notch_top_y_dip,
        cx,
        sc,
        cx - grip_w * 0.5 - 12.0,
        ph - 10.0,
        cx + grip_w * 0.5 + 12.0,
        ph,
    );
    app.resize_grip_bounds_dip = Some((gl, gt, gr, gb));
    let over_grip = app.cursor_pos.0 >= gl && app.cursor_pos.0 <= gr && app.cursor_pos.1 >= gt && app.cursor_pos.1 <= gb;
    let grip_a = if app.notch_resizing {
        0.75 * fade
    } else if over_grip {
        0.48 * fade
    } else {
        0.16 * fade
    };
    fill_rounded(
        dc,
        rect(cx - grip_w * 0.5, grip_y, cx + grip_w * 0.5, grip_y + grip_h),
        1.5,
        if app.notch_resizing {
            rgba_f(acc_r, acc_g, acc_b, grip_a)
        } else {
            rgba(255, 255, 255, grip_a)
        },
    );
    if app.notch_resizing {
        if let Some(p) = app.notch_resize_preview_preset {
            let tag = match p {
                ExpandedSizePreset::Compact => "Compact",
                ExpandedSizePreset::Standard => "Standard",
                ExpandedSizePreset::Spacious => "Wide",
            };
            let badge_r = rect(cx + grip_w * 0.5 + 8.0, grip_y - 6.0, cx + grip_w * 0.5 + 68.0, grip_y + 9.0);
            fill_rounded(dc, badge_r, 6.0, rgba(18, 18, 20, 0.96 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                tag,
                badge_r,
                rgba_f(acc_r, acc_g, acc_b, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        }
    }

    // 4b. Persistent Notification Inbox Drawer Overlay (spring animated)
    if app.notif_inbox_t.value > 0.015 {
        draw_notif_inbox_drawer(gpu, dc, app, cx, sc, left, pw, ph, fade, acc_r, acc_g, acc_b);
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
    let hero_w = (w * 0.44).clamp(215.0, 270.0);
    let hero_x = x + w - hero_w - 4.0;
    let list_w = (hero_x - x - 18.0).max(196.0);
    let list_x = x + 4.0;

    let emerald = rgba(52, 211, 153, fade);
    let mint = rgba(167, 243, 208, 0.92 * fade);

    // =========================================================================
    // RTL RIGHT COLUMN: Elevated #121214 OLED Card — Celestial Arc + Hero Prayer
    // =========================================================================
    let hero_h = 186.0_f32.min(h);
    let y = y_in + ((h - hero_h) * 0.48).max(2.0);
    let hero_card = rect(hero_x, y, hero_x + hero_w, y + hero_h);
    fill_rounded(dc, hero_card, 18.0, rgba(18, 18, 20, fade));

    let inner_l = hero_x + 14.0;
    let inner_r = hero_x + hero_w - 14.0;

    let hdr_txt = if snap.next_is_tomorrow {
        format!("{city_ar}  ·  {} (غداً)", hijri.format_short_ar())
    } else {
        format!("{city_ar}  ·  {}", hijri.format_short_ar())
    };
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &hdr_txt,
        rect(inner_l, y + 6.0, inner_r, y + 27.0),
        mint,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    // Subtle Celestial Day-Progression Arc (Fajr -> Sunrise -> Dhuhr -> Asr -> Maghrib -> Isha)
    let arc_y = y + 60.0;
    let arc_l = inner_l + 10.0;
    let arc_r = inner_r - 10.0;
    let arc_lift = 22.0;
    let arc_mid_x = (arc_l + arc_r) * 0.5;
    let day_t = {
        let fajr = snap.schedule.entries[0].seconds_since_midnight as f32;
        let isha = snap.schedule.entries[5].seconds_since_midnight as f32;
        let span = (isha - fajr).max(3600.0);
        ((now_secs as f32 - fajr) / span).clamp(0.0, 1.0)
    };
    // Subtle sky-phase tint on celestial orb: Fajr twilight blue-mint, Midday gold, Maghrib amber, Night silver-emerald
    let orb_col = if day_t < 0.18 {
        rgba(125, 211, 252, 0.96 * fade)
    } else if day_t < 0.62 {
        rgba(253, 224, 71, 0.96 * fade)
    } else if day_t < 0.85 {
        rgba(251, 146, 60, 0.96 * fade)
    } else {
        rgba(167, 243, 208, 0.96 * fade)
    };
    if let Ok(path) = gpu.d2d_factory.CreatePathGeometry() {
        if let Ok(sink) = path.Open() {
            sink.BeginFigure(Vector2::new(arc_r, arc_y), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddQuadraticBezier(
                &windows::Win32::Graphics::Direct2D::D2D1_QUADRATIC_BEZIER_SEGMENT {
                    point1: Vector2::new(arc_mid_x, arc_y - arc_lift * 1.45),
                    point2: Vector2::new(arc_l, arc_y),
                },
            );
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            if let Ok(track_br) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.14 * fade), None) {
                dc.DrawGeometry(&path, &track_br, 1.8, None);
            }
        }
    }
    // Eval quadratic bezier right->left for RTL day flow + subtle progression fill
    let u = day_t;
    let omt = 1.0 - u;
    let orb_x = omt * omt * arc_r + 2.0 * omt * u * arc_mid_x + u * u * arc_l;
    let orb_y = omt * omt * arc_y + 2.0 * omt * u * (arc_y - arc_lift * 1.45) + u * u * arc_y;
    if let Ok(prog_path) = gpu.d2d_factory.CreatePathGeometry() {
        if let Ok(psink) = prog_path.Open() {
            psink.BeginFigure(Vector2::new(arc_r, arc_y), D2D1_FIGURE_BEGIN_HOLLOW);
            let steps = 12usize;
            for s in 1..=steps {
                let st_u = day_t * (s as f32 / steps as f32);
                let o = 1.0 - st_u;
                let px = o * o * arc_r + 2.0 * o * st_u * arc_mid_x + st_u * st_u * arc_l;
                let py = o * o * arc_y + 2.0 * o * st_u * (arc_y - arc_lift * 1.45) + st_u * st_u * arc_y;
                psink.AddLine(Vector2::new(px, py));
            }
            psink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = psink.Close();
            if let Ok(pbr) = dc.CreateSolidColorBrush(&rgba(52, 211, 153, 0.86 * fade), None) {
                dc.DrawGeometry(&prog_path, &pbr, 2.2, None);
            }
        }
    }
    fill_rounded(dc, rect(orb_x - 4.0, orb_y - 4.0, orb_x + 4.0, orb_y + 4.0), 4.0, orb_col);
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        "الصلاة القادمة",
        rect(inner_l, arc_y - 16.0, inner_r, arc_y + 6.0),
        rgba(255, 255, 255, 0.48 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    // Classic-Modern Display Arabic Calligraphic Prayer Name (Sakkal Majalla)
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_hero,
        snap.next_prayer.label_ar(),
        rect(inner_l, y + 66.0, inner_r, y + 112.0),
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
        rect(inner_l + (inner_r - inner_l) * 0.52, y + 112.0, inner_r, y + 135.0),
        rgba(255, 255, 255, 0.92 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &cd_ar,
        rect(inner_l, y + 112.0, inner_l + (inner_r - inner_l) * 0.54, y + 135.0),
        emerald,
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );

    // Thin OLED progress filament (Fills from Right -> Left)
    let progress = snap.interval_progress(now_secs);
    let pb_y = y + 141.0;
    let pb_w = (inner_r - inner_l).max(80.0);
    let fill_w = (pb_w * progress).max(6.0);
    fill_rounded(
        dc,
        rect(inner_r - pb_w, pb_y, inner_r, pb_y + 3.0),
        1.5,
        rgba(255, 255, 255, 0.10 * fade),
    );
    fill_rounded(
        dc,
        rect(inner_r - fill_w, pb_y, inner_r, pb_y + 3.0),
        1.5,
        rgba(52, 211, 153, 0.92 * fade),
    );

    // Unified Arabic Footer inside OLED card: Sunrise & Qibla angle (Sakkal Majalla)
    let sunrise_entry = snap.schedule.entries[1];
    let info_y = y + 152.0;
    let footer_w = inner_r - inner_l;
    let sun_txt = format!("الشروق {}", sunrise_entry.format_12h_ar());
    draw_vector_sun(dc, inner_r - 7.0, info_y + 11.0, rgba(253, 224, 71, 0.84 * fade));
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &sun_txt,
        rect(inner_l + footer_w * 0.51, info_y, inner_r - 17.0, info_y + 23.0),
        rgba(255, 255, 255, 0.68 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    let q_txt = to_arabic_digits(&format!("{}° {qibla_ar}", qibla_deg.round()));
    draw_vector_qibla(dc, inner_l + 7.0, info_y + 11.0, qibla_deg as f32, mint);
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &q_txt,
        rect(inner_l + 17.0, info_y, inner_l + footer_w * 0.49, info_y + 23.0),
        rgba(255, 255, 255, 0.72 * fade),
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );

    // =========================================================================
    // RTL LEFT COLUMN: Pure #000000 OLED / Borderless #121214 5-Prayer Rows
    // =========================================================================
    let fard: [PrayerEntry; 5] = [
        snap.schedule.entries[0], // الفجر
        snap.schedule.entries[2], // الظهر
        snap.schedule.entries[3], // العصر
        snap.schedule.entries[4], // المغرب
        snap.schedule.entries[5], // العشاء
    ];
    let row_h = 32.0_f32;
    let row_gap = 5.0_f32;
    let list_h = 5.0 * row_h + 4.0 * row_gap;
    let list_y = y_in + ((h - list_h) * 0.5).max(4.0);
    let pulse = 0.55 + 0.45 * (app.spinner_radians * 1.4).sin();

    for (i, entry) in fard.iter().enumerate() {
        let ry = list_y + i as f32 * (row_h + row_gap);
        let row_r = rect(list_x, ry, list_x + list_w, ry + row_h);
        let is_next = entry.kind == snap.next_prayer;
        let is_passed = !snap.next_is_tomorrow && entry.seconds_since_midnight <= now_secs;

        if is_next {
            fill_rounded(dc, row_r, 12.0, rgba(26, 26, 29, fade));
            fill_rounded(
                dc,
                row_r,
                12.0,
                rgba(16, 185, 129, (0.12 + 0.04 * pulse) * fade),
            );
        } else {
            fill_rounded(
                dc,
                row_r,
                12.0,
                rgba(18, 18, 20, if is_passed { 0.65 } else { 0.96 } * fade),
            );
        }

        // Vector icon sits on RTL Right edge
        let icon_col = if is_next {
            rgba(110, 231, 183, fade)
        } else if is_passed {
            rgba(255, 255, 255, 0.30 * fade)
        } else {
            rgba(255, 255, 255, 0.78 * fade)
        };
        draw_prayer_kind_icon(dc, entry.kind, list_x + list_w - 17.0, ry + row_h * 0.5, icon_col);

        let name_col = if is_next {
            rgba(236, 253, 245, 0.99 * fade)
        } else if is_passed {
            rgba(255, 255, 255, 0.40 * fade)
        } else {
            rgba(255, 255, 255, 0.90 * fade)
        };
        draw_text_aligned_rtl(
            dc,
            if is_next { &gpu.styles.ar_title } else { &gpu.styles.ar_body },
            entry.kind.label_ar(),
            rect(list_x + 84.0, ry, list_x + list_w - 30.0, ry + row_h),
            name_col,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );

        let time_col = if is_next {
            rgba(167, 243, 208, fade)
        } else if is_passed {
            rgba(255, 255, 255, 0.36 * fade)
        } else {
            rgba(255, 255, 255, 0.78 * fade)
        };
        let tm_ar = entry.format_12h_ar();
        let time_left = if is_next { list_x + 22.0 } else { list_x + 12.0 };
        draw_text_aligned_rtl(
            dc,
            &gpu.styles.ar_body,
            &tm_ar,
            rect(time_left, ry, list_x + 98.0, ry + row_h),
            time_col,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            true,
        );

        if is_next {
            let dot_x = list_x + 12.0;
            let dot_y = ry + row_h * 0.5;
            fill_rounded(
                dc,
                rect(dot_x - 3.0, dot_y - 3.0, dot_x + 3.0, dot_y + 3.0),
                3.0,
                rgba(52, 211, 153, (0.82 + 0.18 * pulse) * fade),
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
    let cam_name = if app.mirror_use_phone_cam {
        "Phone Wireless Camera"
    } else if app.webcam_frame.device_name.is_empty() {
        "Webcam Mirror"
    } else {
        app.webcam_frame.device_name.as_str()
    };

    fill_rounded(dc, rect(x + 6.0, y + 8.0, x + 13.0, y + 15.0), 3.5, rgba(48, 209, 88, fade));
    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        &format!("{cam_name} · Mirrored"),
        rect(x + 19.0, y + 2.0, x + w - 252.0, y + hdr_h),
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    // PC Cam | Phone Cam spring segmented toggle pill
    let mirror_track = rect(x + w - 246.0, y + 2.0, x + w - 102.0, y + hdr_h);
    draw_ios_segmented_control_n(
        gpu,
        dc,
        app,
        cx,
        sc,
        mirror_track,
        app.seg_mirror_t.value,
        &[
            ("PC Cam", UiAction::ToggleMirrorSource(false)),
            ("Phone", UiAction::ToggleMirrorSource(true)),
        ],
        Some((99.0 / 255.0, 102.0 / 255.0, 241.0 / 255.0)),
        None,
        fade,
        interactive,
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

    fill_rounded(dc, vr, 16.0, rgba(18, 18, 20, 0.92 * fade));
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
