//! Direct2D Frameless Dynamic Island renderer:
//! OLED Classic Solid Black, harmonized album-art ambient glow,
//! smooth bezel glide transitions, per-page spring morphing, tactile micro-interactions,
//! Apple Music fade-masked synced lyrics, Shelf + Clipboard History, Ask Gemini AI + Snip,
//! and frameless consistent-timestamp Egypt Prayer Solar Arc.

#![allow(unused_imports, dead_code)]

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_FILL_MODE_WINDING, D2D1_GRADIENT_STOP, D2D_RECT_F,
};
use windows_core::Interface;
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DeviceContext, ID2D1Factory1, ID2D1Geometry, ID2D1LinearGradientBrush,
    ID2D1PathGeometry, ID2D1RenderTarget, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS1_NONE,
    D2D1_LAYER_PARAMETERS1, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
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
    LightboxTarget, LiveActivity, NotchLifecycle, OledScrollId, PhoneContinuityBanner,
    PillContentKey, ShelfMode, UiAction, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W,
};
use crate::config::{
    AccentColorMode, AiMode, AlbumArtStyle, DockBarStyle, ExpandedSizePreset, FloatingLyricsStyle,
    FocusSoundKind, MascotExpression, MediaBgMode, MediaBgPreset, MotionPreset,
    NotchExpansionStyle, NotchShapeMode, RecFormat, RecFps, RecResolution, RecTarget,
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
mod calendar_page;
mod compact;
mod focus;
mod media;
pub(crate) mod oled_controls;
mod overlays;
mod primitives;
mod record;
mod shelf;
mod side_islands;
pub mod widgets_page;

pub use compact::{draw_floating_lyrics_styled, draw_mascot_eyes_expr};
pub use overlays::compute_metaball_neck;
pub(crate) use primitives::{
    button_magnetic_offset, clear_brush_pool_for_dc, draw_media_bg_backdrop_custom,
    draw_page_dock_icon, draw_rounded_bitmap, draw_text_aligned, draw_text_aligned_rtl,
    draw_text_bi, draw_text_tabular, draw_text_tabular_raw, fill_rounded, mirror_rect_x, rect,
    resolve_media_bg_palette, solid_brush, stroke_rounded,
};

use ai::*;
use calendar_page::*;
use compact::*;
pub use compact::compute_compact_right_lane;
use focus::*;
use media::*;
use oled_controls::*;
pub use oled_controls::{
    compute_auto_fade_scrollbar_alpha, SCROLLBAR_AUTO_FADE_HOLD_MS, SCROLLBAR_AUTO_FADE_OUT_MS,
};
use overlays::*;
use primitives::*;
pub use crate::render::geometry::compute_dual_pill_rects;
pub use primitives::{
    compute_marquee_offset, compute_marquee_offset_with_speed, detect_bidi_reading_direction,
    progress_ring_sweep_deg, resolve_notification_app_accent_rgb, BidiDirection, MarqueeTracker,
};
pub use calendar_page::{
    compute_calendar_editor_transition, compute_calendar_grid_layout,
    compute_calendar_month_transition,
};
pub(crate) use primitives::draw_visualizer_styled;
pub use primitives::{evaluate_visualizer_style, VisualizerGeometrySummary};
pub use widgets_page::{
    clip_hit_rect_y, compute_widget_tray_placement, format_weather_card_texts,
    format_weather_temp_with_unit, hidden_tray_widgets, is_weather_ambient_motion_active,
    WidgetTrayPlacement, WidgetTraySide,
};
use record::*;
use shelf::*;
use side_islands::*;
use widgets_page::*;

static LOGGED_END_DRAW_ERR: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Pure top-edge reveal indicator rect in logical DIPs: strictly anchored to the
/// centered main Notch horizontal center and base width regardless of active side islands.
#[must_use]
pub fn compute_top_edge_hint_rect_dip(cfg: &crate::config::AppConfig) -> (f32, f32, f32, f32) {
    let cx = CANVAS_LOGICAL_W * 0.5;
    let w = (cfg.hidden_trigger_width_px.clamp(36.0, 180.0) - 18.0).max(18.0);
    (cx - w * 0.5, 0.0, cx + w * 0.5, 2.0)
}

/// Top-edge reveal indicator renders ONLY when the main Notch is hidden (`visibility_t <= 0.001`)
/// AND no detached side islands (Focus, Recording, Split/Tray) are active or animating out.
#[must_use]
pub fn should_render_top_edge_hint(app: &AppState) -> bool {
    let vis = app.visibility_t.value.clamp(0.0, 1.0);
    app.config.top_edge_hint
        && !app.fullscreen_hidden
        && app.lifecycle == NotchLifecycle::Hidden
        && vis <= 0.001
        && !app.side_rec_active()
        && !app.side_focus_active()
        && !app.side_split_active()
        && app.side_rec.vis_t.value <= 0.001
        && app.side_focus.vis_t.value <= 0.001
        && app.side_split.vis_t.value <= 0.001
        && app.split_gap_t.value <= 0.001
}

/// Unified per-frame shell & content geometry for the 3 Notch expansion styles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExpansionGeometry {
    pub pw: f32,
    pub ph: f32,
    pub content_scale: f32,
    pub outer_opacity: f32,
    pub content_y_offset: f32,
}

/// Computes continuous, glitch-free expansion/collapse geometry for `ElasticStretch`,
/// `VerticalDrop` (curtain open & reverse curtain close — never snaps width mid-close),
/// and `CalmFadeScale`.
pub fn compute_expansion_geometry(
    style: NotchExpansionStyle,
    ex: f32,
    opening: bool,
    base_pw: f32,
    base_ph: f32,
    compact_w: f32,
    expanded_w: f32,
    compact_h: f32,
    expanded_h: f32,
    reduced: bool,
) -> ExpansionGeometry {
    if reduced || ex <= 0.002 || ex >= 0.998 {
        return ExpansionGeometry {
            pw: base_pw,
            ph: base_ph,
            content_scale: 1.0,
            outer_opacity: 1.0,
            content_y_offset: 0.0,
        };
    }
    let ec = ex.clamp(0.0, 1.0);
    match style {
        NotchExpansionStyle::ElasticStretch => {
            let stretch = if opening {
                1.0 + (ec * std::f32::consts::PI).sin() * 0.045
            } else {
                1.0 - (ec * std::f32::consts::PI).sin() * 0.025
            };
            let t = smooth_step(0.16, 1.0, ec);
            let w_ratio = (base_pw / expanded_w.max(1.0)).clamp(0.45, 1.04);
            ExpansionGeometry {
                pw: (base_pw * stretch).max(16.0),
                ph: base_ph.max(2.0),
                content_scale: lerp(0.82, 1.0, t).max(w_ratio * 0.95).min(1.0),
                outer_opacity: 1.0,
                content_y_offset: 0.0,
            }
        }
        NotchExpansionStyle::VerticalDrop => {
            // Smooth two-stage curtain on BOTH open & close using invariant (compact, expanded) bounds
            // so closing retracts height cleanly upward BEFORE narrowing width — zero glitch/snap!
            let (w_t, h_t, y_off) = if opening {
                let wt = smooth_step(0.0, 0.40, ec);
                let ht = smooth_step(0.16, 1.0, ec);
                (wt, ht, -(1.0 - ht) * 16.0)
            } else {
                let ht = smooth_step(0.16, 1.0, ec);
                let wt = smooth_step(0.0, 0.42, ec);
                (wt, ht, -(1.0 - ht) * 14.0)
            };
            ExpansionGeometry {
                pw: lerp(compact_w, expanded_w, w_t).max(16.0),
                ph: lerp(compact_h, expanded_h, h_t).max(2.0),
                content_scale: 1.0,
                outer_opacity: 1.0,
                content_y_offset: y_off,
            }
        }
        NotchExpansionStyle::CalmFadeScale => {
            let t = smooth_step(0.0, 1.0, ec);
            ExpansionGeometry {
                pw: lerp(compact_w, expanded_w, t).max(16.0),
                ph: lerp(compact_h, expanded_h, t).max(2.0),
                content_scale: lerp(0.90, 1.0, t),
                outer_opacity: lerp(0.55, 1.0, t),
                content_y_offset: (1.0 - t) * 6.0,
            }
        }
    }
}

pub fn render_app(gpu: &mut GpuRenderer, app: &mut AppState) {
    crate::i18n::set_active_language(app.config.language);
    let media_rev = app.media.artwork_revision;
    if gpu.needs_media_art_sync(media_rev) {
        let media_bytes = app.media.thumbnail_bytes.clone();
        gpu.sync_cached_bitmaps(media_rev, &media_bytes, 0, None);
    }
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
    app.scrollbar_tracks.clear();
    app.shelf_card_bounds_dip.clear();
    app.widget_slot_bounds_dip.clear();
    app.widget_target_slot_bounds_dip.clear();
    app.widget_slot_grid_coords.clear();
    app.widget_resize_handles_dip.clear();
    app.widgets_grid_bounds_dip = None;
    app.widgets_header_bounds_dip = None;
    app.widgets_grid_metrics = None;
    app.widgets_scroll_bounds_dip = None;
    app.widget_tray_bounds_dip = None;
    app.widget_tray_card_bounds_dip.clear();
    app.ai_scroll_bounds_dip = None;
    app.shelf_scroll_bounds_dip = None;
    app.shelf_phone_drop_bounds_dip = None;
    app.ai_model_menu_bounds_dip = None;
    app.dock_bounds_dip = None;
    app.vol_popover_bounds_dip = None;
    app.side_rec.base_bounds_dip = None;
    app.side_focus.base_bounds_dip = None;
    app.side_split.base_bounds_dip = None;

    let vis = app.visibility_t.value.clamp(0.0, 1.0);
    if vis <= 0.001 && app.lifecycle == NotchLifecycle::Hidden {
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
            if should_render_top_edge_hint(app) {
                let (hl, ht, hr, hb) = compute_top_edge_hint_rect_dip(&app.config);
                let hint_op = app.config.top_edge_hint_opacity.clamp(0.05, 1.0);
                let hint_col = rgba(255, 255, 255, hint_op);
                fill_rounded(&dc, rect(hl, ht, hr, hb), 1.0, hint_col);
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
    let mut pw = (app.pill_w.value * meniscus_x * (1.0 - ds * 0.28)).max(16.0);
    let mut ph = if app.lifecycle == NotchLifecycle::Expanded && ex > 0.92 {
        app.pill_h.value.max(2.0)
    } else {
        (app.pill_h.value * dy * drop_elong_y + mag_y * 0.35).max(2.0)
    };
    let (exp_target_w_base, exp_target_h_base) = app.unified_expanded_dims();
    let exp_geom = if !is_eyes_isolated {
        let reduced_motion = app.config.motion_preset == MotionPreset::ReducedMotion
            || app.is_ultra_battery_saver();
        let ws = (app.config.notch_width_scale.clamp(0.85, 1.25)
            * app.config.notch_size_preset.width_multiplier())
        .clamp(0.68, 1.50);
        let compact_w_ref = (220.0 * ws * sc).max(120.0 * sc);
        let compact_h_ref = (36.0 * sc).max(24.0);
        let g = compute_expansion_geometry(
            app.config.notch_expansion_style,
            ex,
            app.lifecycle == NotchLifecycle::Expanded,
            pw,
            ph,
            compact_w_ref,
            exp_target_w_base * sc,
            compact_h_ref,
            exp_target_h_base * sc,
            reduced_motion,
        );
        pw = g.pw;
        ph = g.ph;
        g
    } else {
        ExpansionGeometry {
            pw,
            ph,
            content_scale: 1.0,
            outer_opacity: 1.0,
            content_y_offset: 0.0,
        }
    };

    let is_island = !is_eyes_isolated && app.config.shape_mode.is_floating();
    let is_flush_bar = !is_eyes_isolated && app.config.shape_mode == NotchShapeMode::FlushTopBar;
    let is_dual_pill = !is_eyes_isolated
        && app.config.shape_mode == NotchShapeMode::PermanentSplitDualPill
        && ex < 0.20
        && !app.notif_reply_open
        && !app.phone_notif_reply_open;
    let base_island_y = if !is_eyes_isolated {
        (app.config.shape_mode.top_gap_dip() * sc * vis.clamp(0.0, 1.0)).max(0.0)
    } else {
        0.0
    };
    let (ps_dx, ps_dy) = if !is_eyes_isolated && app.config.oled_pixel_shift_enabled {
        (app.pixel_shift_offset.0 * sc, app.pixel_shift_offset.1 * sc)
    } else {
        (0.0, 0.0)
    };
    let island_y = base_island_y + ps_dy;

    let base_cx = CANVAS_LOGICAL_W * 0.5 + mag_x * (1.0 - ex).clamp(0.0, 1.0) + ps_dx;
    // Keep centered Notch open/close strictly anchored at base_cx; only glide horizontally when expanding from a detached Side Island.
    let from_side_island =
        app.droplet_dir_opening && (app.expand_origin_x.value - base_cx).abs() > 160.0;
    let center_x = if !is_eyes_isolated && from_side_island && ex > 0.01 && ex < 0.99 {
        lerp(app.expand_origin_x.value, base_cx, smooth_step(0.0, 1.0, ex))
    } else {
        base_cx
    };
    let ear = if is_flush_bar {
        0.0
    } else {
        lerp(app.ear_r.value, app.ear_r.value * 0.55, ds) * vis.clamp(0.18, 1.0)
    };
    let pour_round = (1.0 - vis).clamp(0.0, 1.0) * 0.65;
    let br = if is_flush_bar {
        lerp(8.0 * sc, app.bottom_r.value, ex)
            .min(ph * 0.48)
            .max(3.0)
    } else {
        lerp(app.bottom_r.value, pw * 0.49, ds.max(pour_round))
            .min(ph * 0.49)
            .max(2.0)
    };
    let ts = resolve_theme_spec(app);

    let deform = if is_eyes_isolated || ds > 0.35 || !app.config.bouncy_animations_enabled {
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
            let prev_key = app.active_pill_key;
            if app.pill_snapshot_valid {
                gpu.swap_pill_snapshots();
            }
            app.active_pill_key = pill_key;
            app.compact_marquee.reset();
            app.compact_sub_marquee.reset();
            let kbd_or_rec = matches!(prev_key, PillContentKey::Hud(HudKind::KeyboardLayout, _) | PillContentKey::Recording | PillContentKey::RecCountdown)
                || matches!(pill_key, PillContentKey::Hud(HudKind::KeyboardLayout, _) | PillContentKey::Recording | PillContentKey::RecCountdown);
            if app.config.motion_preset != MotionPreset::ReducedMotion && app.pill_snapshot_valid && !kbd_or_rec {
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

    app.notch_top_y_dip = base_island_y;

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

    let dual_rects = if is_dual_pill {
        Some(compute_dual_pill_rects(center_x, pw, 10.0 * sc))
    } else {
        None
    };

    let (notch_geom, notch_outline, dual_outlines): (
        ID2D1Geometry,
        Option<ID2D1PathGeometry>,
        Option<(ID2D1PathGeometry, ID2D1PathGeometry)>,
    ) = if let Some((dlx, dlw, drx, drw)) = dual_rects {
        let cr = (ph * 0.49).min(dlw * 0.49).max(6.0);
        let Some(gl) = gpu.floating_island_path_dip(dlx + dlw * 0.5, island_y, dlw, ph, cr, deform, true) else {
            return;
        };
        let Some(gr) = gpu.floating_island_path_dip(drx + drw * 0.5, island_y, drw, ph, cr, deform, true) else {
            return;
        };
        let grp: ID2D1Geometry = match unsafe {
            gpu.d2d_factory.CreateGeometryGroup(
                D2D1_FILL_MODE_WINDING,
                &[Some(gl.clone().into()), Some(gr.clone().into())],
            )
        } {
            Ok(g) => g.into(),
            Err(_) => gl.into(),
        };
        let ol = gpu.floating_island_path_dip(dlx + dlw * 0.5, island_y, dlw, ph, cr, deform, false);
        let or = gpu.floating_island_path_dip(drx + drw * 0.5, island_y, drw, ph, cr, deform, false);
        let pairs = match (ol, or) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        };
        (grp, None, pairs)
    } else if is_island {
        let cr = lerp(ph * 0.49, app.bottom_r.value.max(22.0), ex)
            .min(ph * 0.49)
            .max(6.0);
        let Some(g) = gpu.floating_island_path_dip(center_x, island_y, pw, ph, cr, deform, true)
        else {
            return;
        };
        let o = gpu.floating_island_path_dip(center_x, island_y, pw, ph, cr, deform, false);
        (g.into(), o, None)
    } else {
        let Some(g) = gpu.elastic_notch_path_dip(center_x, pw, ph, ear, br, deform, true) else {
            return;
        };
        let o = gpu.elastic_notch_path_dip(center_x, pw, ph, ear, br, deform, false);
        (g.into(), o, None)
    };

    let (acc_r, acc_g, acc_b) = harmonized_accent(app);
    let amb_strength = app.config.ambient_glow_strength.clamp(0.0, 1.5);
    let overlay_active = is_eyes_isolated
        || app.webcam_overlay_open
        || app.notif_inbox_open
        || app.onboarding_active
        || app.lightbox_target.is_some();
    let allow_media_glow = !app.is_ultra_battery_saver()
        && is_media_ambient_allowed(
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
    let rim_int = if app.config.theme == crate::config::ThemeKind::PureStealth {
        0.0
    } else {
        app.config.specular_rim_intensity.clamp(0.0, 2.0)
    };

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
            let draw_shadow_for = |sl: f32, sw: f32| {
                for (dy_off, inf_x, inf_y, sa) in [
                    (2.5_f32, 2.0_f32, 2.5_f32, 0.24_f32),
                    (6.5, 6.0, 5.5, 0.17),
                    (12.0, 11.5, 9.5, 0.11),
                    (18.5, 18.0, 14.0, 0.06),
                ] {
                    let sr = rect(
                        sl - inf_x,
                        island_y + dy_off - inf_y * 0.35,
                        sl + sw + inf_x,
                        island_y + ph + dy_off + inf_y,
                    );
                    fill_rounded(&dc, sr, (base_cr + inf_x * 0.5).min((sr.bottom - sr.top) * 0.49), rgba(0, 0, 0, sa * vis));
                }
            };
            if let Some((dlx, dlw, drx, drw)) = dual_rects {
                draw_shadow_for(dlx, dlw);
                draw_shadow_for(drx, drw);
            } else {
                draw_shadow_for(left, pw);
            }
        }

        // 1. Solid Opaque Black OLED surface fill (zero opacity fade on liquid droplet appear/disappear)
        let fill_color = rgba(ts.bg_rgb[0], ts.bg_rgb[1], ts.bg_rgb[2], ts.base_alpha.clamp(0.0, 1.0));
        if let Ok(fill_brush) = dc.CreateSolidColorBrush(&fill_color, None) {
            dc.FillGeometry(&notch_geom, &fill_brush, None);
        }

        // Clipped inside liquid droplet silhouette with solid opacity
        let outer_opacity = ((1.0 - ds * 0.20) * exp_geom.outer_opacity).clamp(0.45, 1.0);
        let mut outer_layer = D2D1_LAYER_PARAMETERS1 {
            contentBounds: rect(0.0, 0.0, CANVAS_LOGICAL_W, CANVAS_LOGICAL_H),
            geometricMask: std::mem::ManuallyDrop::new(Some(notch_geom.clone())),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: outer_opacity,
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
            let trans_t = app.page_transition_t.value.clamp(0.0, 1.0);
            let exp_w = if app.active_page == CarouselPage::Music {
                if app.prev_page.is_some_and(|p| p != CarouselPage::Music) && trans_t < 0.995 {
                    smooth_step(0.04, 0.90, trans_t)
                } else {
                    1.0
                }
            } else if app.prev_page == Some(CarouselPage::Music) && trans_t < 0.995 {
                (1.0 - smooth_step(0.06, 0.88, trans_t)).clamp(0.0, 1.0)
            } else {
                0.0
            };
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
        } else if app.widget_dock_hover.is_some() {
            let dh = app.widget_dock_hover_t.value.clamp(0.0, 1.0);
            let (ar, ag, ab) = harmonized_accent(app);
            paint_radial_glow(
                &dc,
                center_x,
                island_y + ph * 0.5,
                pw * 0.52,
                ph,
                rgba_f(ar, ag, ab, 0.24 * dh),
            );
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
                let (target_w, target_h) = app.unified_expanded_dims();
                let (layout_w, layout_h, layout_left) = if ex >= 0.995 {
                    (base_w, base_h, base_left)
                } else {
                    (target_w, target_h, center_x - target_w * 0.5)
                };
                let morph_sc = if ex < 0.995 && app.config.motion_preset != MotionPreset::ReducedMotion {
                    exp_geom.content_scale
                } else {
                    1.0
                };
                let exp_tx = scale_around_point(center_x, island_y + ph * 0.42, morph_sc)
                    * Matrix3x2::translation(0.0, exp_geom.content_y_offset * sc)
                    * content_tx;
                dc.SetTransform(&exp_tx);
                let fade = ((ex - 0.16) / 0.68).clamp(0.0, 1.0)
                    * (vis / 0.15).clamp(0.0, 1.0)
                    * (1.0 - ds * 1.8).max(0.0);
                draw_expanded_content(
                    gpu,
                    &dc,
                    app,
                    center_x,
                    sc,
                    layout_left,
                    layout_w,
                    layout_h,
                    fade,
                    sharp,
                );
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

        // 4. Seamless Outer Rim Hairline (OLED Classic Solid Black subtle vertical rim; stripped in PureStealth)
        if rim_int > 0.01 && ts.rim_solid_a > 0.001 {
            let comp_p = app.completion_pulse_t.value.clamp(0.0, 1.0);
            let rim_top = rgba(
                lerp(ts.rim_rgb[0] as f32, 52.0, comp_p * 0.72) as u8,
                lerp(ts.rim_rgb[1] as f32, 211.0, comp_p * 0.72) as u8,
                lerp(ts.rim_rgb[2] as f32, 153.0, comp_p * 0.72) as u8,
                (ts.rim_solid_a * rim_int + app.hover_t.value * 0.06 * (ts.rim_solid_a / 0.16).min(1.0) + comp_p * 0.34) * vis,
            );
            let rim_bot = rgba(
                lerp(ts.rim_rgb[0] as f32, 52.0, comp_p * 0.85) as u8,
                lerp(ts.rim_rgb[1] as f32, 211.0, comp_p * 0.85) as u8,
                lerp(ts.rim_rgb[2] as f32, 153.0, comp_p * 0.85) as u8,
                (ts.rim_solid_a * 0.60 * rim_int + comp_p * 0.45) * vis,
            );
            if let Some(rim_brush) = create_vertical_gradient(&dc, island_y, island_y + ph, rim_top, rim_bot) {
                if let Some((ol, or)) = dual_outlines.as_ref() {
                    dc.DrawGeometry(ol, &rim_brush, 1.05 + comp_p * 0.8, None);
                    dc.DrawGeometry(or, &rim_brush, 1.05 + comp_p * 0.8, None);
                } else if let Some(outline_geom) = notch_outline.as_ref() {
                    dc.DrawGeometry(outline_geom, &rim_brush, 1.05 + comp_p * 0.8, None);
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
        } else if toast_t > 0.015 && vis > 0.05 && ex <= 0.45 && !app.last_toast_text.is_empty() {
            let toast_y = island_y + ph + lerp(-18.0, 9.0, toast_t);
            let msg_copy = app.last_toast_text.clone();
            if app.config.gooey_liquid_merge_enabled && toast_t > 0.03 && toast_t < 0.93 {
                let tw = (msg_copy.chars().count() as f32 * 6.4 + 34.0).clamp(118.0, 400.0);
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
                app,
                center_x,
                sc,
                toast_y,
                &msg_copy,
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

        // 6b. Floating Edit Mode Side OLED Widget Tray (smart placement avoiding active side islands)
        if !app.fullscreen_hidden
            && !is_eyes_isolated
            && vis > 0.05
            && app.widget_tray_t.value > 0.015
        {
            let main_left_dip = left - ear * 0.35;
            let main_right_dip = left + pw + ear * 0.35;
            widgets_page::draw_edit_widget_side_tray(
                gpu,
                &dc,
                app,
                sc,
                main_left_dip,
                main_right_dip,
                island_y,
                island_y + ph,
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

pub const TAB_HEADER_HEIGHT_DIP: f32 = 26.0;
pub const TAB_HEADER_TITLE_Y_OFFSET_DIP: f32 = 0.0;
pub const TAB_HEADER_ACTION_TOP_OFFSET_DIP: f32 = 2.0;
pub const TAB_HEADER_ACTION_H_DIP: f32 = 22.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabHeaderMetrics {
    pub height_dip: f32,
    pub title_y_offset_dip: f32,
    pub action_top_offset_dip: f32,
    pub action_h_dip: f32,
}

#[must_use]
pub const fn tab_header_metrics(_page: CarouselPage) -> TabHeaderMetrics {
    TabHeaderMetrics {
        height_dip: TAB_HEADER_HEIGHT_DIP,
        title_y_offset_dip: TAB_HEADER_TITLE_Y_OFFSET_DIP,
        action_top_offset_dip: TAB_HEADER_ACTION_TOP_OFFSET_DIP,
        action_h_dip: TAB_HEADER_ACTION_H_DIP,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeContrastSpec {
    pub primary_text_alpha: f32,
    pub secondary_text_alpha: f32,
    pub muted_text_alpha: f32,
    pub disabled_text_alpha: f32,
    pub card_rgb: [u8; 3],
    pub card_border_alpha: f32,
    pub active_pill_fill_alpha: f32,
    pub active_pill_border_alpha: f32,
}

/// Returns contrast-tuned OLED surface, border, and typography alphas for `theme`
/// so both `PureStealth` and `MonochromeInk` remain crisp and legible against `#000000`.
#[must_use]
pub const fn theme_contrast_spec(theme: crate::config::ThemeKind) -> ThemeContrastSpec {
    match theme {
        crate::config::ThemeKind::ClassicSolidBlack => ThemeContrastSpec {
            primary_text_alpha: 0.96,
            secondary_text_alpha: 0.78,
            muted_text_alpha: 0.58,
            disabled_text_alpha: 0.40,
            card_rgb: [18, 18, 20],
            card_border_alpha: 0.08,
            active_pill_fill_alpha: 0.24,
            active_pill_border_alpha: 0.45,
        },
        crate::config::ThemeKind::PureStealth => ThemeContrastSpec {
            primary_text_alpha: 0.96,
            secondary_text_alpha: 0.80,
            muted_text_alpha: 0.62,
            disabled_text_alpha: 0.42,
            card_rgb: [18, 18, 22],
            card_border_alpha: 0.07,
            active_pill_fill_alpha: 0.22,
            active_pill_border_alpha: 0.36,
        },
        crate::config::ThemeKind::MonochromeInk => ThemeContrastSpec {
            primary_text_alpha: 0.98,
            secondary_text_alpha: 0.84,
            muted_text_alpha: 0.66,
            disabled_text_alpha: 0.46,
            card_rgb: [22, 22, 26],
            card_border_alpha: 0.18,
            active_pill_fill_alpha: 0.26,
            active_pill_border_alpha: 0.58,
        },
    }
}

#[derive(Clone, Copy)]
struct ThemeVisualSpec {
    bg_rgb: [u8; 3],
    base_alpha: f32,
    rim_rgb: [u8; 3],
    rim_solid_a: f32,
    preset_accent: Option<[u8; 3]>,
}

fn resolve_theme_spec(app: &AppState) -> ThemeVisualSpec {
    match app.config.theme {
        crate::config::ThemeKind::ClassicSolidBlack => ThemeVisualSpec {
            bg_rgb: [0, 0, 0],
            base_alpha: 1.0,
            rim_rgb: [255, 255, 255],
            rim_solid_a: 0.16,
            preset_accent: None,
        },
        crate::config::ThemeKind::PureStealth => ThemeVisualSpec {
            bg_rgb: [0, 0, 0],
            base_alpha: 1.0,
            rim_rgb: [0, 0, 0],
            rim_solid_a: 0.0,
            preset_accent: None,
        },
        crate::config::ThemeKind::MonochromeInk => ThemeVisualSpec {
            bg_rgb: [0, 0, 0],
            base_alpha: 1.0,
            rim_rgb: [244, 244, 248],
            rim_solid_a: 0.28,
            preset_accent: Some([238, 238, 244]),
        },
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

/// Derives a refined monochrome/pearl-tinted accent harmonized with custom HEX/swatch, or Media-tab album art when on the Media tab.
fn harmonized_accent(app: &AppState) -> (f32, f32, f32) {
    if app.config.theme == crate::config::ThemeKind::MonochromeInk {
        return (0.93_f32, 0.94_f32, 0.96_f32);
    }
    if let Some(ref hex) = app.config.custom_accent_hex {
        if let Some([cr, cg, cb]) = crate::config::parse_hex_rgb(hex) {
            return (
                (cr as f32 / 255.0).clamp(0.0, 1.0),
                (cg as f32 / 255.0).clamp(0.0, 1.0),
                (cb as f32 / 255.0).clamp(0.0, 1.0),
            );
        }
    }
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
    let pad = app.config.ui_density.expanded_pad_dip();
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
    let tc = theme_contrast_spec(app.config.theme);
    let dt_str = format_header_datetime();
    let dt_r = mirror_rect_x(rect(inner_x, hdr_y, inner_x + 150.0, hdr_y + 20.0), hdr_cx, rtl);
    draw_text_tabular(
        gpu,
        dc,
        &gpu.styles.small,
        &dt_str,
        dt_r,
        rgba(255, 255, 255, tc.muted_text_alpha * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    if app.config.show_header_system_stats
        && (app.config.show_telemetry_pill || app.config.show_system_monitor)
        && app.system_stats.is_some()
    {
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

    // Quick Screen Recorder Shortcut Button (replaces Camera shortcut in header)
    let cam_id = action_control_id(&UiAction::HeaderToggleRecorder);
    let (c_hov, c_prs) = app.control_anim(cam_id);
    let cam_cx = if rtl { pin_cx + 26.0 } else { pin_cx - 26.0 };
    let cam_cy = gear_cy;
    let rec_live = app.rec_state.active || app.rec_countdown_until_ms.is_some();
    let cam_on = rec_live || app.active_page == CarouselPage::Record;
    if rec_live {
        paint_radial_glow(dc, cam_cx, cam_cy, 14.0, 14.0, rgba(244, 63, 94, 0.28 * fade));
    } else if cam_on {
        paint_radial_glow(dc, cam_cx, cam_cy, 14.0, 14.0, rgba_f(acc_r, acc_g, acc_b, 0.24 * fade));
    } else if c_hov > 0.02 {
        fill_rounded(dc, rect(cam_cx - 12.0, cam_cy - 11.0, cam_cx + 12.0, cam_cy + 11.0), 11.0, rgba(26, 26, 29, 0.92 * c_hov * fade));
    }
    let cam_col = if rec_live {
        rgba(248, 113, 113, 0.98 * fade)
    } else if cam_on {
        rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
    } else {
        rgba(255, 255, 255, lerp(0.46, 0.92, c_hov) * fade)
    };
    dc.SetTransform(&(scale_around_point(cam_cx, cam_cy, button_tactile_scale_bounce(app, cam_id, c_hov, c_prs)) * notch_base_tx(app, cx, sc)));
    draw_vector_recorder(dc, cam_cx, cam_cy, rec_live, cam_col);
    dc.SetTransform(&notch_base_tx(app, cx, sc));
    push_hit(app, cx, sc, cam_cx - 12.0, hdr_y - 1.0, 24.0, 22.0, UiAction::HeaderToggleRecorder);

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
        draw_mini_spectrum_styled(
            dc,
            &app.spectrum,
            wave_x,
            hdr_y + 15.0,
            app.media.is_playing,
            app.config.visualizer_style,
            app.phase_radians as f32,
            app.is_ultra_battery_saver()
                || app.config.motion_preset == MotionPreset::ReducedMotion,
            rgba_f(acc_r, acc_g, acc_b, fade),
            fade,
        );
        push_hit(app, cx, sc, wave_x - 4.0, hdr_y - 1.0, 28.0, 22.0, UiAction::SelectPage(CarouselPage::Music));
        hdr_left_edge = if rtl { wave_x + 26.0 } else { wave_x - 10.0 };
    }

    // iOS Privacy Indicator Dots (Green = Camera, Amber = Microphone; click reveals active app name)
    if app.config.privacy_indicators_enabled {
        let mut px = if rtl { hdr_left_edge + 6.0 } else { hdr_left_edge - 6.0 };
        let mut any_priv = false;
        if app.privacy.mic_active {
            any_priv = true;
            draw_mic_privacy_dot(dc, app, cx, sc, px, gear_cy, 3.2, app.privacy.mic_muted, fade);
            if rtl { px += 12.0; } else { px -= 12.0; }
        }
        if app.privacy.camera_active {
            any_priv = true;
            paint_radial_glow(dc, px, gear_cy, 7.5, 7.5, rgba(48, 209, 88, 0.30 * fade));
            fill_rounded(dc, rect(px - 3.2, gear_cy - 3.2, px + 3.2, gear_cy + 3.2), 3.2, rgba(48, 209, 88, fade));
            push_hit(app, cx, sc, px - 9.0, hdr_y - 1.0, 18.0, 22.0, UiAction::TogglePrivacyTooltip);
        }
        if any_priv && app.privacy_tooltip_open {
            let mut parts: Vec<String> = Vec::new();
            if app.privacy.mic_active {
                let app_n = app.privacy.mic_app.as_deref().unwrap_or("Mic");
                parts.push(if app.privacy.mic_muted { format!("{app_n} (Muted)") } else { format!("Mic: {app_n}") });
            }
            if app.privacy.camera_active {
                let app_n = app.privacy.camera_app.as_deref().unwrap_or("Camera");
                parts.push(format!("Cam: {app_n}"));
            }
            let tip_txt = parts.join(" · ");
            let tip_w = (tip_txt.chars().count() as f32 * 5.6 + 18.0).clamp(84.0, 220.0);
            let tip_x = (px - tip_w * 0.5).clamp(inner_x, inner_x + inner_w - tip_w);
            let tip_r = rect(tip_x, hdr_y + 21.0, tip_x + tip_w, hdr_y + 39.0);
            fill_rounded(dc, tip_r, 9.0, rgba(22, 22, 26, 0.96 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &tip_txt,
                rect(tip_r.left + 6.0, tip_r.top, tip_r.right - 6.0, tip_r.bottom),
                rgba(248, 250, 252, 0.94 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            push_hit(app, cx, sc, tip_r.left, tip_r.top, tip_w, 18.0, UiAction::TogglePrivacyTooltip);
        }
    }

    // 2. Frameless Modular Carousel Viewport (or Instant Webcam Overlay) — subtle sharp scale ONLY inside viewport
    let inbox_blocking = app.notif_inbox_open
        || app.notif_inbox_t.value > 0.12
        || app.cmd_palette_open
        || app.cmd_palette_t.value > 0.12
        || app.clipboard_qr_text.is_some()
        || app.qr_generator_open
        || app.clipboard_qr_t.value > 0.12;
    let dt = app.dock_t.value.clamp(0.0, 1.08);
    let dt_clamped = dt.clamp(0.0, 1.0);
    let dock_extra_cur = 34.0 * dt_clamped;
    let content_y = 38.0;
    let content_h = (ph - content_y - 24.0 - dock_extra_cur).max(110.0);
    let clip_r = rect(left + 4.0, content_y, left + pw - 4.0, content_y + content_h);
    let page_w = (inner_w - 18.0).max(200.0);
    let page_x_base = inner_x + 9.0;
    let enabled_pages = app.enabled_pages();
    let page_count = enabled_pages.len().max(1);
    let base_tx = notch_base_tx(app, cx, sc);
    let vp_tx = base_tx;
    let vp_fade = fade * (0.85 + 0.15 * sharp);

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
        let frames = compute_direct_page_transition_frames(
            app.active_page,
            app.prev_page,
            app.page_transition_t.value,
            app.page_transition_dir,
            app.page_transition_distance,
        );
        for (page, dx, alpha_mul, is_incoming) in frames {
            let p_fade = vp_fade * alpha_mul;
            if p_fade <= 0.005 {
                continue;
            }
            let px = page_x_base + dx;
            let interactive = !inbox_blocking && is_incoming;
            match page {
                CarouselPage::Music => draw_page_music(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Shelf => draw_page_shelf(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Ai => draw_page_ai(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Prayer => draw_page_prayer(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Focus => draw_page_focus(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Record => draw_page_record(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Mirror => draw_webcam_mirror_panel(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Widgets => draw_page_widgets(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
                CarouselPage::Calendar => draw_page_calendar(gpu, dc, app, cx, sc, px, content_y, page_w, content_h, p_fade, interactive),
            }
        }
        dc.SetTransform(&base_tx);
        dc.PopAxisAlignedClip();
    }

    // 2b. Inline Expanded Status / Info Toast Banner (clears content bottom edge & dock dots)
    let toast_t = app.toast_pill_t.value.clamp(0.0, 1.0);
    if toast_t > 0.02 && !app.last_toast_text.is_empty() && app.expand_t.value > 0.45 {
        let msg_copy = app.last_toast_text.clone();
        let pill_h = 24.0_f32;
        let max_pill_w = (page_w - 24.0).max(160.0);
        let pill_w = (msg_copy.chars().count() as f32 * 6.4 + 34.0).clamp(132.0, max_pill_w);
        let target_bot = content_y + content_h - 6.0;
        let slide_y = lerp(6.0, 0.0, toast_t);
        let pill_y = target_bot - pill_h + slide_y;
        let pill_r = rect(cx - pill_w * 0.5, pill_y, cx + pill_w * 0.5, pill_y + pill_h);
        let is_err = msg_copy.to_ascii_lowercase().contains("failed")
            || msg_copy.to_ascii_lowercase().contains("error");
        let a = fade * toast_t;
        paint_radial_glow(dc, cx, pill_y + pill_h * 0.5, pill_w * 0.54, 18.0, rgba(0, 0, 0, 0.62 * a));
        fill_rounded(dc, pill_r, 12.0, rgba(16, 16, 20, 0.98 * a));
        stroke_rounded(
            dc,
            pill_r,
            12.0,
            if is_err {
                rgba(248, 113, 113, 0.55 * a)
            } else {
                rgba(255, 255, 255, 0.18 * a)
            },
            1.0,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            &msg_copy,
            rect(pill_r.left + 10.0, pill_r.top, pill_r.right - 10.0, pill_r.bottom),
            if is_err {
                rgba(254, 202, 202, 0.98 * a)
            } else {
                rgba(244, 246, 252, 0.96 * a)
            },
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if !inbox_blocking {
            if let Some(eid) = if is_err { app.last_error_notif_id } else { None } {
                push_hit(app, cx, sc, pill_r.left, pill_r.top, pill_w, pill_h, UiAction::OpenErrorInInbox(eid));
            }
        }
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

    // 4. Nusa-Style Downward-Expanding Icon-Only Dock (zero inline text labels, zero neighbor push, zero overlap)
    let dot_y = lerp(ph - 11.5, ph - 22.0, smooth_step(0.0, 1.0, dt_clamped));

    const MAX_DOCK: usize = 16;
    let dock_n = page_count.min(MAX_DOCK);
    let active_slot_idx = enabled_pages.iter().position(|&p| p == app.active_page);
    let prev_slot_idx = app
        .prev_page
        .filter(|&p| p != app.active_page)
        .and_then(|p| enabled_pages.iter().position(|&ep| ep == p));
    let trans_t = app.page_transition_t.value.clamp(0.0, 1.0);
    let slot_closeness = |slot_idx: usize| -> f32 {
        if prev_slot_idx.is_some() && trans_t < 0.995 {
            if active_slot_idx == Some(slot_idx) {
                smooth_step(0.0, 1.0, trans_t)
            } else if prev_slot_idx == Some(slot_idx) {
                1.0 - smooth_step(0.0, 1.0, trans_t)
            } else {
                0.0
            }
        } else if active_slot_idx == Some(slot_idx) {
            1.0
        } else {
            0.0
        }
    };
    let dock_style = app.config.dock_bar_style;
    let mut dot_widths = [5.0_f32; MAX_DOCK];
    let mut total_dots_w = 0.0_f32;
    for (slot_idx, dw) in dot_widths[..dock_n].iter_mut().enumerate() {
        let c = slot_closeness(slot_idx);
        *dw = if dock_style == DockBarStyle::MinimalDots {
            4.5
        } else {
            lerp(5.0, 15.0, c)
        };
        total_dots_w += *dw;
    }
    let dot_gap = 6.5;
    total_dots_w += dot_gap * (dock_n.saturating_sub(1) as f32);

    let dock_gap = 8.0;
    let mut slot_widths = [34.0_f32; MAX_DOCK];
    if dock_style == DockBarStyle::IconsWithActiveLabel {
        for (slot_idx, sw) in slot_widths[..dock_n].iter_mut().enumerate() {
            let c = slot_closeness(slot_idx);
            *sw = lerp(34.0, 84.0, c);
        }
    }
    let total_dock_w: f32 = slot_widths[..dock_n].iter().sum::<f32>()
        + dock_gap * (page_count.saturating_sub(1) as f32);
    let hover_w = total_dock_w + 56.0;
    // Hover hysteresis bounds: when closed, trigger ONLY in bottom 28px of Notch;
    // when open, retain across expanded dock strip + 14px top grace band.
    let dock_top_dip = if app.dock_hover {
        ph - (34.0 + 28.0 + 14.0)
    } else {
        ph - 28.0
    };
    app.dock_bounds_dip = Some(scale_bounds_dip(
        app.notch_top_y_dip,
        cx,
        sc,
        cx - hover_w * 0.5,
        dock_top_dip,
        cx + hover_w * 0.5,
        ph + 2.0,
    ));

    let cursor_log_x = cx + (app.cursor_pos.0 - cx) / sc;
    let cursor_over_dock = app.dock_hover && app.cursor_pos.0 > 0.0;

    let mut dot_centers = [0.0_f32; MAX_DOCK];
    {
        let mut dx = cx - total_dots_w * 0.5;
        for idx in 0..dock_n {
            let dw = dot_widths[idx];
            dot_centers[idx] = dx + dw * 0.5;
            dx += dw + dot_gap;
        }
    }

    let mut slot_centers = [0.0_f32; MAX_DOCK];
    {
        let mut sx = cx - total_dock_w * 0.5;
        for idx in 0..dock_n {
            let sw = slot_widths[idx];
            slot_centers[idx] = sx + sw * 0.5;
            sx += sw + dock_gap;
        }
    }

    let dot_fade = (1.0 - smooth_step(0.05, 0.45, dt_clamped)) * fade;
    let icon_alpha = smooth_step(0.14, 0.72, dt_clamped) * fade;
    let base_tx = notch_base_tx(app, cx, sc);

    let mut item_ts = [(0.0_f32, 0.0_f32); MAX_DOCK];
    let mut item_xs = [0.0_f32; MAX_DOCK];
    let mut item_ys = [0.0_f32; MAX_DOCK];
    for idx in 0..dock_n {
        let wave_delay = idx as f32 * 0.022;
        let raw_t = ((dt - wave_delay) / (1.0 - (page_count as f32 * 0.018)).max(0.62)).clamp(0.0, 1.05);
        let ease_t = smooth_step(0.0, 1.0, raw_t.clamp(0.0, 1.0)) + (raw_t - 1.0).max(0.0) * 0.45;
        let float_lift = lerp(3.2, 0.0, ease_t.clamp(0.0, 1.05));
        let base_ix = lerp(dot_centers[idx], slot_centers[idx], ease_t);
        let mag_prox = if cursor_over_dock {
            let d = slot_centers[idx] - cursor_log_x;
            let norm = d / 26.0;
            (-norm * norm).exp() * dt_clamped
        } else {
            0.0
        };
        let iy = dot_y + float_lift - mag_prox * 1.4;
        item_ts[idx] = (ease_t, mag_prox);
        item_xs[idx] = if dt_clamped >= 0.99 { slot_centers[idx] } else { base_ix };
        item_ys[idx] = iy;
    }

    // Track dock capsule spring internally (no background pill drawn behind active dock icons)
    if icon_alpha > 0.015 {
        if let Some(active_slot) = enabled_pages.iter().position(|&p| p == app.active_page) {
            let target_ix = slot_centers[active_slot];
            let target_w = slot_widths[active_slot];
            if !app.dock_capsule_initialized {
                app.dock_capsule_x.snap(target_ix);
                app.dock_pill_w.snap(target_w);
                app.dock_capsule_initialized = true;
            } else {
                app.dock_capsule_x.set_target(target_ix);
                app.dock_pill_w.set_target(target_w);
            }
        }
    }

    for (idx, &p) in enabled_pages.iter().enumerate() {
        let closeness = slot_closeness(idx);
        let active = p == app.active_page;
        let (ease_t, mag_prox) = item_ts[idx];
        let ix = item_xs[idx];
        let iy = item_ys[idx];

        if dot_fade > 0.015 {
            let covered_by_worm = dock_style != DockBarStyle::MinimalDots
                && dt_clamped < 0.06
                && closeness > 0.85;
            if !covered_by_worm {
                let stretch = (ease_t.clamp(0.0, 1.0) * (1.0 - ease_t.clamp(0.0, 1.0)) * 3.4).max(0.0);
                let base_dot_w = if dock_style == DockBarStyle::MinimalDots { 4.5 } else { 5.0 };
                let cur_w = lerp(base_dot_w, 8.0, dt_clamped) + stretch * 2.6;
                let cur_h = lerp(base_dot_w, 8.0, dt_clamped);
                let dot_col = if active && (dt_clamped > 0.05 || dock_style == DockBarStyle::MinimalDots) {
                    let accent_w = if dock_style == DockBarStyle::MinimalDots { 0.85 } else { dt_clamped };
                    rgba_f(
                        lerp(1.0, acc_r, accent_w),
                        lerp(1.0, acc_g, accent_w),
                        lerp(1.0, acc_b, accent_w),
                        lerp(0.28, 0.96, closeness) * dot_fade,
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
            let mag_scale = 1.0 + 0.18 * focus_p;
            let sw = slot_widths[idx];
            if dock_style == DockBarStyle::IconsWithActiveLabel && closeness > 0.06 {
                let pill_r = rect(slot_centers[idx] - sw * 0.5, iy - 13.0, slot_centers[idx] + sw * 0.5, iy + 13.0);
                fill_rounded(dc, pill_r, 13.0, rgba(26, 26, 31, 0.92 * closeness * icon_alpha));
            }
            let icon_cx = if dock_style == DockBarStyle::IconsWithActiveLabel {
                lerp(slot_centers[idx], slot_centers[idx] - sw * 0.5 + 16.0, closeness)
            } else {
                slot_centers[idx]
            };

            let ic_col = if active {
                rgba(255, 255, 255, 1.0 * icon_alpha)
            } else {
                rgba(255, 255, 255, lerp(0.36, 0.84, focus_p) * icon_alpha)
            };
            let sc_eff = 1.06
                * lerp(0.74, 1.0, ease_t.clamp(0.0, 1.05))
                * mag_scale
                * button_tactile_scale_bounce(app, pid, ihov * 0.35, iprs);
            let icon_tx = scale_around_point(icon_cx, iy, sc_eff) * base_tx;
            dc.SetTransform(&icon_tx);
            let anim_enabled = app.config.animated_tab_icons_enabled
                && app.config.motion_preset != MotionPreset::ReducedMotion;
            let kick = app.dock_icon_kicks[p as usize].value;
            draw_page_dock_icon(
                dc,
                &icon_tx,
                p,
                icon_cx,
                iy,
                ic_col,
                anim_enabled,
                kick,
                &app.spectrum,
                app.media.is_playing,
            );
            dc.SetTransform(&base_tx);

            if dock_style == DockBarStyle::IconsWithActiveLabel && closeness > 0.15 {
                let lbl_r = rect(
                    icon_cx + 12.0,
                    iy - 11.0,
                    slot_centers[idx] + sw * 0.5 - 6.0,
                    iy + 11.0,
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    p.label(),
                    lbl_r,
                    rgba(255, 255, 255, closeness * icon_alpha),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
            } else if dock_style == DockBarStyle::MinimalDots && active {
                fill_rounded(
                    dc,
                    rect(icon_cx - 2.0, iy + 11.5, icon_cx + 2.0, iy + 15.5),
                    2.0,
                    rgba_f(acc_r, acc_g, acc_b, 0.95 * icon_alpha),
                );
            }
        }

        if !inbox_blocking {
            let sw = lerp(dot_widths[idx] + 8.0, slot_widths[idx] + dock_gap * 0.8, dt_clamped);
            let sh = lerp(18.0, 28.0, dt_clamped);
            push_hit(app, cx, sc, ix - sw * 0.5, dot_y - sh * 0.5, sw, sh, UiAction::SelectPage(p));
        }
    }

    // Direct / Adjacent Pagination Pill (smooth glide on adjacent, direct crossfade on non-adjacent jumps)
    if dock_style != DockBarStyle::MinimalDots && dot_fade > 0.015 && dt_clamped < 0.28 && !dot_centers.is_empty() {
        let worm_fade = (1.0 - dt_clamped / 0.28).clamp(0.0, 1.0) * dot_fade;
        let is_jump = app.page_transition_distance >= 2 && prev_slot_idx.is_some() && trans_t < 0.995;
        if is_jump {
            if let (Some(i_prev), Some(i_act)) = (prev_slot_idx, active_slot_idx) {
                let (out_a, in_a) = crate::util::spring::crossfade_pair(trans_t);
                if out_a > 0.02 && i_prev < dock_n {
                    let ox = dot_centers[i_prev];
                    let oy = item_ys[i_prev];
                    let ow = lerp(5.4, 15.0, out_a);
                    fill_rounded(
                        dc,
                        rect(ox - ow * 0.5, oy - 2.7, ox + ow * 0.5, oy + 2.7),
                        2.7,
                        rgba(255, 255, 255, 0.96 * worm_fade * out_a),
                    );
                }
                if in_a > 0.02 && i_act < dock_n {
                    let ix = dot_centers[i_act];
                    let iy = item_ys[i_act];
                    let iw = lerp(5.4, 15.0, in_a);
                    fill_rounded(
                        dc,
                        rect(ix - iw * 0.5, iy - 2.7, ix + iw * 0.5, iy + 2.7),
                        2.7,
                        rgba(255, 255, 255, 0.96 * worm_fade * in_a),
                    );
                }
            }
        } else {
            let worm_i = app.page_worm_pos.rem_euclid(page_count as f32);
            let i0 = (worm_i.floor() as usize) % page_count;
            let i1 = (i0 + 1) % page_count;
            let frac = worm_i - worm_i.floor();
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

    // 4c. Magnetic "Drop to Dock Widget" Overlay when dragging a Floating Widget into expanded Notch
    let dock_ht = app.widget_dock_hover_t.value.clamp(0.0, 1.0);
    if dock_ht > 0.02 {
        if let Some(wid) = app.widget_dock_hover {
            if app.config.dock_on_notch_body {
                let body_r = rect(left + 6.0, 6.0, left + pw - 6.0, ph - 6.0);
                fill_rounded(dc, body_r, 20.0, rgba_f(acc_r, acc_g, acc_b, 0.08 * dock_ht * fade));
                stroke_rounded(dc, body_r, 20.0, rgba_f(acc_r, acc_g, acc_b, 0.72 * dock_ht * fade), 1.6);
            }
            let pw_pill = 224.0_f32;
            let ph_pill = 30.0_f32;
            let px = cx - pw_pill * 0.5;
            let py = lerp(-12.0, 8.0, dock_ht);
            let pr = rect(px, py, px + pw_pill, py + ph_pill);
            fill_rounded(dc, pr, 15.0, rgba(16, 16, 20, 0.96 * dock_ht * fade));
            stroke_rounded(dc, pr, 15.0, rgba_f(acc_r, acc_g, acc_b, 0.85 * dock_ht * fade), 1.4);
            widgets_page::draw_dock_in_glyph(
                dc,
                px + 18.0,
                py + ph_pill * 0.5,
                rgba_f(acc_r, acc_g, acc_b, 0.98 * dock_ht * fade),
            );
            draw_text_aligned(
                dc,
                &gpu.styles.bold,
                &format!("Drop to Dock {}", wid.short_label()),
                rect(px + 30.0, py, pr.right - 10.0, pr.bottom),
                rgba(244, 246, 252, 0.98 * dock_ht * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        }
    }

    // 5. Floating Clipboard Image Quick-View Lightbox Overlay
    if app.lightbox_t.value > 0.02 {
        draw_clipboard_lightbox(gpu, dc, app, cx, sc, left, pw, ph, fade);
    }

    // 6. Instant Clipboard QR Code / Generator OLED Modal
    if app.clipboard_qr_t.value > 0.02 {
        draw_clipboard_qr_modal(gpu, dc, app, cx, sc, left, pw, ph, fade, acc_r, acc_g, acc_b);
    }

    // 7. Command Palette Quick Launcher Overlay (Alt+Space)
    if app.cmd_palette_t.value > 0.02 {
        draw_command_palette_overlay(gpu, dc, app, cx, sc, left, pw, ph, fade, acc_r, acc_g, acc_b);
    }

    // 8. Gentle Focus Distraction Nudge Banner when Focus Guard fires inside expanded Notch
    let fn_t = app.focus_nudge_t.value.clamp(0.0, 1.0);
    if fn_t > 0.04 && !app.cmd_palette_open {
        if let Some(ref label) = app.focus_nudge_label.clone() {
            let bw = 340.0_f32.min(pw - 24.0);
            let bx = cx - bw * 0.5;
            let by = lerp(-14.0, 6.0, fn_t);
            let br = rect(bx, by, bx + bw, by + 26.0);
            fill_rounded(dc, br, 13.0, rgba(24, 20, 16, 0.96 * fn_t * fade));
            stroke_rounded(dc, br, 13.0, rgba(251, 191, 36, 0.55 * fn_t * fade), 1.0);
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                &format!("Stay focused — {label} detected"),
                rect(br.left + 10.0, br.top, br.right - 134.0, br.bottom),
                rgba(254, 243, 199, 0.96 * fn_t * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let snz_r = rect(br.right - 68.0, br.top + 3.0, br.right - 6.0, br.bottom - 3.0);
            let foc_r = rect(snz_r.left - 62.0, br.top + 3.0, snz_r.left - 4.0, br.bottom - 3.0);
            fill_rounded(dc, foc_r, 9.0, rgba(52, 211, 153, 0.24 * fn_t * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "Focus", foc_r, rgba(167, 243, 208, 0.98 * fn_t * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            fill_rounded(dc, snz_r, 9.0, rgba(255, 255, 255, 0.10 * fn_t * fade));
            draw_text_aligned(dc, &gpu.styles.caption, "Snooze", snz_r, rgba(228, 228, 235, 0.92 * fn_t * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            push_hit(app, cx, sc, foc_r.left, foc_r.top, foc_r.right - foc_r.left, 20.0, UiAction::FocusGuardBackToFocus);
            push_hit(app, cx, sc, snz_r.left, snz_r.top, snz_r.right - snz_r.left, 20.0, UiAction::FocusGuardSnooze5m);
        }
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
    if let Some(b) = solid_brush(dc, color) {
        dc.FillGeometry(&path, &*b, None);
    }
}

/// Pure layout/alpha planner for Direct Two-Page Transitions:
/// returns ONLY `(page, dx, alpha_mul, is_incoming)` for at most 2 pages (`prev_page` fading out
/// and `active_page` fading in). Intermediate dock tabs are NEVER returned or rendered.
#[must_use]
pub fn compute_direct_page_transition_frames(
    active_page: CarouselPage,
    prev_page: Option<CarouselPage>,
    t: f32,
    dir: f32,
    distance: usize,
) -> Vec<(CarouselPage, f32, f32, bool)> {
    let tc = t.clamp(0.0, 1.0);
    if let Some(prev) = prev_page {
        if prev != active_page && tc < 0.995 {
            let glide = if distance <= 1 { 28.0_f32 } else { 16.0_f32 };
            let ease_pos = crate::util::spring::ease_out_cubic(tc);
            let (out_a, in_a) = crate::util::spring::crossfade_pair(tc);
            let out_dx = -dir * glide * ease_pos;
            let in_dx = dir * glide * (1.0 - ease_pos);
            return vec![
                (prev, out_dx, out_a, false),
                (active_page, in_dx, in_a, true),
            ];
        }
    }
    vec![(active_page, 0.0, 1.0, true)]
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

    let emerald = rgba(52, 211, 153, fade);
    let mint = rgba(167, 243, 208, 0.94 * fade);
    let row_h = 56.0_f32.min((h * 0.34).max(46.0));
    let top_h = (h - row_h - 10.0).max(96.0);
    let hdr_m = tab_header_metrics(CarouselPage::Prayer);
    let y = y_in + hdr_m.title_y_offset_dip;

    // =========================================================================
    // TOP BAND: Featured Next Prayer (RTL Right) + Bright Celestial Arc (Left)
    // =========================================================================
    let hero_w = (w * 0.45).clamp(210.0, 275.0);
    let hero_x = x + w - hero_w;
    let arc_card_w = (hero_x - x - 12.0).max(185.0);
    let arc_card_x = x;

    // Right: Featured Next Prayer + Countdown + City/Hijri Full Date (Sakkal Majalla)
    let hijri_full = hijri.format_full_ar();
    let hdr_txt = if snap.next_is_tomorrow {
        format!("{city_ar}  ·  {hijri_full} (غداً)")
    } else {
        format!("{city_ar}  ·  {hijri_full}")
    };
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &hdr_txt,
        rect(hero_x, y, hero_x + hero_w, y + hdr_m.height_dip),
        mint,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        "الصلاة القادمة",
        rect(hero_x, y + 22.0, hero_x + hero_w, y + 40.0),
        rgba(255, 255, 255, 0.56 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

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
        &gpu.styles.ar_title,
        &next_time_ar,
        rect(hero_x + hero_w * 0.50, y + 84.0, hero_x + hero_w, y + top_h),
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_body,
        &cd_ar,
        rect(hero_x, y + 84.0, hero_x + hero_w * 0.52, y + top_h),
        emerald,
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );

    // Left: Borderless #121214 Celestial Arc Card w/ Bright Glowing Sun/Moon Arc + Sunrise & Qibla
    let arc_card = rect(arc_card_x, y, arc_card_x + arc_card_w, y + top_h);
    fill_rounded(dc, arc_card, 16.0, rgba(18, 18, 20, fade));

    let day_t = {
        let fajr = snap.schedule.entries[0].seconds_since_midnight as f32;
        let isha = snap.schedule.entries[5].seconds_since_midnight as f32;
        let span = (isha - fajr).max(3600.0);
        ((now_secs as f32 - fajr) / span).clamp(0.0, 1.0)
    };
    let (orb_r, orb_g, orb_b) = if day_t < 0.18 {
        (125.0 / 255.0, 211.0 / 255.0, 252.0 / 255.0)
    } else if day_t < 0.62 {
        (253.0 / 255.0, 224.0 / 255.0, 71.0 / 255.0)
    } else if day_t < 0.85 {
        (251.0 / 255.0, 146.0 / 255.0, 60.0 / 255.0)
    } else {
        (167.0 / 255.0, 243.0 / 255.0, 208.0 / 255.0)
    };
    let orb_col = rgba_f(orb_r, orb_g, orb_b, 0.99 * fade);

    let arc_l = arc_card_x + 22.0;
    let arc_r = arc_card_x + arc_card_w - 22.0;
    let arc_y = y + top_h - 36.0;
    let arc_lift = (top_h - 52.0).clamp(24.0, 48.0);
    let arc_mid_x = (arc_l + arc_r) * 0.5;

    if let Some(hbr) = solid_brush(dc, rgba(255, 255, 255, 0.08 * fade)) {
        dc.DrawLine(Vector2::new(arc_l - 6.0, arc_y), Vector2::new(arc_r + 6.0, arc_y), &*hbr, 1.0, None);
    }

    if let Ok(path) = gpu.d2d_factory.CreatePathGeometry() {
        if let Ok(sink) = path.Open() {
            sink.BeginFigure(Vector2::new(arc_r, arc_y), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddQuadraticBezier(
                &windows::Win32::Graphics::Direct2D::D2D1_QUADRATIC_BEZIER_SEGMENT {
                    point1: Vector2::new(arc_mid_x, arc_y - arc_lift * 1.65),
                    point2: Vector2::new(arc_l, arc_y),
                },
            );
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            if let Some(track_br) = solid_brush(dc, rgba(255, 255, 255, 0.16 * fade)) {
                dc.DrawGeometry(&path, &*track_br, 2.0, None);
            }
        }
    }

    let u = day_t;
    let omt = 1.0 - u;
    let orb_x = omt * omt * arc_r + 2.0 * omt * u * arc_mid_x + u * u * arc_l;
    let orb_y = omt * omt * arc_y + 2.0 * omt * u * (arc_y - arc_lift * 1.65) + u * u * arc_y;

    if let Ok(prog_path) = gpu.d2d_factory.CreatePathGeometry() {
        if let Ok(psink) = prog_path.Open() {
            psink.BeginFigure(Vector2::new(arc_r, arc_y), D2D1_FIGURE_BEGIN_HOLLOW);
            let steps = 18usize;
            for s in 1..=steps {
                let st_u = day_t * (s as f32 / steps as f32);
                let o = 1.0 - st_u;
                let px = o * o * arc_r + 2.0 * o * st_u * arc_mid_x + st_u * st_u * arc_l;
                let py = o * o * arc_y + 2.0 * o * st_u * (arc_y - arc_lift * 1.65) + st_u * st_u * arc_y;
                psink.AddLine(Vector2::new(px, py));
            }
            psink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = psink.Close();
            if let Some(glow_br) = solid_brush(dc, rgba_f(orb_r, orb_g, orb_b, 0.28 * fade)) {
                dc.DrawGeometry(&prog_path, &*glow_br, 6.5, None);
            }
            if let Some(core_br) = solid_brush(dc, rgba(110, 231, 183, 0.96 * fade)) {
                dc.DrawGeometry(&prog_path, &*core_br, 2.4, None);
            }
        }
    }
    paint_radial_glow(dc, orb_x, orb_y, 16.0, 16.0, rgba_f(orb_r, orb_g, orb_b, 0.42 * fade));
    fill_rounded(dc, rect(orb_x - 4.8, orb_y - 4.8, orb_x + 4.8, orb_y + 4.8), 4.8, orb_col);
    fill_rounded(dc, rect(orb_x - 2.2, orb_y - 2.2, orb_x + 2.2, orb_y + 2.2), 2.2, rgba(255, 255, 255, 0.95 * fade));

    let sunrise_entry = snap.schedule.entries[1];
    let foot_y = y + top_h - 26.0;
    let sun_txt = format!("الشروق {}", sunrise_entry.format_12h_ar());
    draw_vector_sun(dc, arc_card_x + arc_card_w - 16.0, foot_y + 11.0, rgba(253, 224, 71, 0.88 * fade));
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &sun_txt,
        rect(arc_card_x + arc_card_w * 0.48, foot_y, arc_card_x + arc_card_w - 25.0, foot_y + 22.0),
        rgba(255, 255, 255, 0.78 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    let q_txt = to_arabic_digits(&format!("{}° {qibla_ar}", qibla_deg.round()));
    draw_vector_qibla(dc, arc_card_x + 16.0, foot_y + 11.0, qibla_deg as f32, mint);
    draw_text_aligned_rtl(
        dc,
        &gpu.styles.ar_caption,
        &q_txt,
        rect(arc_card_x + 25.0, foot_y, arc_card_x + arc_card_w * 0.50, foot_y + 22.0),
        rgba(255, 255, 255, 0.78 * fade),
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );

    // =========================================================================
    // BOTTOM ROW: All 5 Fard Prayers Cleanly Aligned in 1 Horizontal Row (RTL)
    // =========================================================================
    let fard: [PrayerEntry; 5] = [
        snap.schedule.entries[0], // الفجر
        snap.schedule.entries[2], // الظهر
        snap.schedule.entries[3], // العصر
        snap.schedule.entries[4], // المغرب
        snap.schedule.entries[5], // العشاء
    ];
    let row_y = y + top_h + 8.0;
    let gap = 7.0_f32;
    let cell_w = ((w - gap * 4.0) / 5.0).max(60.0);
    let pulse = 0.55 + 0.45 * (app.spinner_radians * 1.4).sin();

    for (idx, entry) in fard.iter().enumerate() {
        let rtl_idx = 4 - idx;
        let cx_l = x + rtl_idx as f32 * (cell_w + gap);
        let cell_r = rect(cx_l, row_y, cx_l + cell_w, row_y + row_h);
        let is_next = entry.kind == snap.next_prayer;
        let is_passed = !snap.next_is_tomorrow && entry.seconds_since_midnight <= now_secs && !is_next;

        fill_rounded(
            dc,
            cell_r,
            13.0,
            if is_next {
                rgba(16, 42, 34, (0.92 + 0.08 * pulse) * fade)
            } else {
                rgba(18, 18, 20, if is_passed { 0.65 } else { 0.96 } * fade)
            },
        );
        if is_next {
            stroke_rounded(dc, cell_r, 13.0, rgba(52, 211, 153, 0.48 * fade), 1.0);
        }

        let icon_col = if is_next {
            rgba(110, 231, 183, fade)
        } else if is_passed {
            rgba(255, 255, 255, 0.34 * fade)
        } else {
            rgba(255, 255, 255, 0.78 * fade)
        };
        draw_prayer_kind_icon(dc, entry.kind, cx_l + cell_w - 14.0, row_y + 16.0, icon_col);

        let name_col = if is_next {
            rgba(236, 253, 245, 0.99 * fade)
        } else if is_passed {
            rgba(255, 255, 255, 0.42 * fade)
        } else {
            rgba(255, 255, 255, 0.92 * fade)
        };
        draw_text_aligned_rtl(
            dc,
            &gpu.styles.ar_body,
            entry.kind.label_ar(),
            rect(cx_l + 6.0, row_y + 4.0, cx_l + cell_w - 22.0, row_y + 28.0),
            name_col,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );

        let time_col = if is_next {
            rgba(167, 243, 208, fade)
        } else if is_passed {
            rgba(255, 255, 255, 0.38 * fade)
        } else {
            rgba(255, 255, 255, 0.78 * fade)
        };
        let tm_ar = entry.format_12h_ar();
        draw_text_aligned_rtl(
            dc,
            &gpu.styles.ar_caption,
            &tm_ar,
            rect(cx_l + 6.0, row_y + 28.0, cx_l + cell_w - 8.0, row_y + row_h - 3.0),
            time_col,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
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
    let hdr_m = tab_header_metrics(CarouselPage::Mirror);
    let hdr_h = hdr_m.height_dip;
    let act_top = y + hdr_m.action_top_offset_dip;
    let act_bot = act_top + hdr_m.action_h_dip;
    let cam_name = if app.mirror_use_phone_cam {
        "Phone Wireless Camera"
    } else if app.webcam_frame.device_name.is_empty() {
        "Webcam Mirror"
    } else {
        app.webcam_frame.device_name.as_str()
    };

    fill_rounded(dc, rect(x + 6.0, y + hdr_h * 0.5 - 3.5, x + 13.0, y + hdr_h * 0.5 + 3.5), 3.5, rgba(48, 209, 88, fade));
    draw_text_aligned(
        dc,
        &gpu.styles.title,
        &format!("{cam_name} · Mirrored"),
        rect(x + 19.0, y + hdr_m.title_y_offset_dip, x + w - 252.0, y + hdr_h),
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    // PC Cam | Phone Cam spring segmented toggle pill
    let mirror_track = rect(x + w - 246.0, act_top, x + w - 102.0, act_bot);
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

    let close_r = rect(x + w - 98.0, act_top, x + w - 4.0, act_bot);
    let (cls_h, cls_p) = app.control_anim(action_control_id(&UiAction::WebcamClose));
    let base_tx = notch_base_tx(app, cx, sc);
    dc.SetTransform(&(scale_around_point((close_r.left + close_r.right) * 0.5, (close_r.top + close_r.bottom) * 0.5, button_tactile_scale(cls_h, cls_p)) * base_tx));
    fill_rounded(dc, close_r, 10.0, rgba(255, 255, 255, lerp(0.12, 0.22, cls_h) * fade));
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        "Close Camera",
        close_r,
        rgba(255, 255, 255, 0.94 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    dc.SetTransform(&base_tx);
    if interactive {
        push_hit(app, cx, sc, close_r.left, close_r.top, 94.0, hdr_m.action_h_dip, UiAction::WebcamClose);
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
