//! Unified Pure-OLED Draggable Scrollbar & Slider components shared across Notch views and Settings.

use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;

use crate::app::{AppState, OledScrollId, ScrollbarTrack};
use crate::render::geometry::{rgba, rgba_f};
use crate::util::spring::lerp;

use super::primitives::{fill_rounded, paint_radial_glow, rect, scale_bounds_dip};

/// Duration in milliseconds an active OLED scrollbar stays visible before fading out.
pub const SCROLLBAR_AUTO_FADE_HOLD_MS: u64 = 900;
/// Duration in milliseconds of the smooth fade-out transition after inactivity.
pub const SCROLLBAR_AUTO_FADE_OUT_MS: u64 = 320;

/// Computes the auto-fade scrollbar opacity (`0.0..=1.0`) from the last scroll/hover timestamp.
#[must_use]
pub fn compute_auto_fade_scrollbar_alpha(
    now_ms: u64,
    last_active_ms: u64,
    hovered: bool,
    dragging: bool,
) -> f32 {
    if hovered || dragging {
        return 1.0;
    }
    if last_active_ms == 0 {
        return 0.0;
    }
    let elapsed = now_ms.saturating_sub(last_active_ms);
    if elapsed <= SCROLLBAR_AUTO_FADE_HOLD_MS {
        1.0
    } else {
        (1.0 - (elapsed - SCROLLBAR_AUTO_FADE_HOLD_MS) as f32 / SCROLLBAR_AUTO_FADE_OUT_MS as f32)
            .clamp(0.0, 1.0)
    }
}

/// Pure-OLED vertical scrollbar renderer (`stateless` helper shared by both Notch views & Settings).
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn draw_oled_scrollbar_visual(
    dc: &ID2D1DeviceContext,
    right_x: f32,
    top_y: f32,
    bot_y: f32,
    scroll: f32,
    max_scroll: f32,
    view_h: f32,
    hover_01: f32,
    dragging: bool,
    fade: f32,
    accent: Option<(f32, f32, f32)>,
) {
    let track_h = (bot_y - top_y).max(16.0);
    if max_scroll <= 1.0 || fade <= 0.01 {
        return;
    }
    let active = if dragging { 1.0 } else { hover_01.clamp(0.0, 1.0) };
    let w = lerp(3.0, 4.5, active);
    let r_rad = w * 0.5;
    let tx0 = right_x - w;
    if active > 0.04 {
        let track_rect = rect(tx0, top_y, right_x, top_y + track_h);
        fill_rounded(
            dc,
            track_rect,
            r_rad,
            rgba(255, 255, 255, lerp(0.0, 0.12, active) * fade),
        );
    }

    let content_h = (view_h + max_scroll).max(view_h).max(1.0);
    let ratio = (view_h / content_h).clamp(0.12, 1.0);
    let min_thumb = track_h.min(20.0);
    let thumb_h = (track_h * ratio).clamp(min_thumb, track_h);
    let travel = (track_h - thumb_h).max(0.0);
    let frac = (scroll / max_scroll).clamp(0.0, 1.0);
    let ty = top_y + travel * frac;

    let thumb_col = if dragging {
        if let Some((ar, ag, ab)) = accent {
            rgba_f(lerp(1.0, ar, 0.35), lerp(1.0, ag, 0.35), lerp(1.0, ab, 0.35), 0.94 * fade)
        } else {
            rgba(255, 255, 255, 0.92 * fade)
        }
    } else {
        rgba(255, 255, 255, lerp(0.42, 0.78, active) * fade)
    };
    if active > 0.15 {
        let glow_col = if let Some((ar, ag, ab)) = accent {
            rgba_f(ar, ag, ab, 0.18 * active * fade)
        } else {
            rgba(255, 255, 255, 0.16 * active * fade)
        };
        paint_radial_glow(dc, right_x - w * 0.5, ty + thumb_h * 0.5, 9.0, (thumb_h * 0.55).max(10.0), glow_col);
    }
    fill_rounded(dc, rect(tx0, ty, right_x, ty + thumb_h), r_rad, thumb_col);
}

/// Draws a draggable, hover-expanding `3px` Pure-OLED vertical scrollbar inside the Notch
/// (auto-fading cleanly after `~900ms` of inactivity) and registers its hit-track into `app.scrollbar_tracks`.
#[allow(clippy::too_many_arguments)]
pub(in crate::render::ui) unsafe fn draw_oled_scrollbar(
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    id: OledScrollId,
    right_x: f32,
    top_y: f32,
    bot_y: f32,
    scroll: f32,
    max_scroll: f32,
    view_h: f32,
    fade: f32,
    accent: Option<(f32, f32, f32)>,
) {
    let track_h = (bot_y - top_y).max(16.0);
    if max_scroll <= 1.0 || fade <= 0.01 {
        return;
    }
    let idx = id.index();
    let anim = app.scrollbar_anims[idx].clamp(0.0, 1.0);
    let dragging = app.dragging_scrollbar.is_some_and(|(s, _)| s == id);
    let vis_a = if dragging {
        1.0
    } else {
        app.scrollbar_vis_alpha[idx].clamp(0.0, 1.0)
    };

    if vis_a > 0.01 {
        draw_oled_scrollbar_visual(
            dc,
            right_x,
            top_y,
            bot_y,
            scroll,
            max_scroll,
            view_h,
            anim,
            dragging,
            fade * vis_a,
            accent,
        );
    }

    if sc > 0.25 && fade > 0.35 {
        let (tl, tt, tr, tb) = scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            right_x - 6.0,
            top_y,
            right_x,
            top_y + track_h,
        );
        app.scrollbar_tracks.push(ScrollbarTrack {
            id,
            track_x: tl,
            track_y: tt,
            track_w: (tr - tl).max(4.0),
            track_h: (tb - tt).max(16.0),
            scroll,
            max_scroll,
            view_h,
        });
    }
}

/// Pure-OLED horizontal slider with slim track, smooth hover/drag expand thumb, and radial glow.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn draw_oled_slider(
    dc: &ID2D1DeviceContext,
    track_x: f32,
    track_w: f32,
    center_y: f32,
    ratio: f32,
    hover_01: f32,
    dragging: bool,
    muted: bool,
    fade: f32,
    accent: Option<(f32, f32, f32)>,
    rubber_band: f32,
) {
    if track_w <= 6.0 || fade <= 0.01 {
        return;
    }
    let active = if dragging { 1.0 } else { hover_01.clamp(0.0, 1.0) };
    let bar_h = lerp(3.4, 5.4, active);
    let rb_l = rubber_band.min(0.0) * 10.0;
    let rb_r = rubber_band.max(0.0) * 10.0;
    let x0 = track_x + rb_l;
    let x1 = track_x + track_w + rb_r;
    let r_rad = bar_h * 0.5;

    fill_rounded(
        dc,
        rect(x0, center_y - bar_h * 0.5, x1, center_y + bar_h * 0.5),
        r_rad,
        rgba(255, 255, 255, lerp(0.12, 0.20, active) * fade),
    );

    let clamped = if muted { 0.0 } else { ratio.clamp(0.0, 1.0) };
    let avail = (x1 - x0).max(bar_h);
    let fill_w = (track_w * clamped + rubber_band * 8.0).clamp(0.0, avail);
    let fill_col = if muted {
        rgba(248, 113, 113, fade)
    } else if let Some((ar, ag, ab)) = accent {
        rgba_f(lerp(1.0, ar, 0.25), lerp(1.0, ag, 0.25), lerp(1.0, ab, 0.25), lerp(0.88, 1.0, active) * fade)
    } else {
        rgba(255, 255, 255, lerp(0.88, 1.0, active) * fade)
    };
    if fill_w > 1.5 {
        fill_rounded(
            dc,
            rect(x0, center_y - bar_h * 0.5, x0 + fill_w.max(bar_h), center_y + bar_h * 0.5),
            r_rad,
            fill_col,
        );
    }

    let knob_r = lerp(3.8, 5.4, active);
    let knob_x = (x0 + fill_w).clamp(x0 + knob_r, x1 - knob_r);
    if active > 0.04 || dragging {
        let glow_col = if muted {
            rgba(248, 113, 113, 0.28 * active * fade)
        } else {
            rgba(255, 255, 255, lerp(0.18, 0.36, active) * fade)
        };
        paint_radial_glow(dc, knob_x, center_y, 9.0, 9.0, glow_col);
    }
    fill_rounded(
        dc,
        rect(knob_x - knob_r, center_y - knob_r, knob_x + knob_r, center_y + knob_r),
        knob_r,
        if muted {
            rgba(248, 113, 113, 0.96 * fade)
        } else {
            rgba(255, 255, 255, 0.98 * fade)
        },
    );
}
