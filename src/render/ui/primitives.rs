#![allow(unused_imports, dead_code)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D_RECT_F, D2D_SIZE_F,
};
use windows_core::Interface;
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DeviceContext, ID2D1Factory1, ID2D1LinearGradientBrush, ID2D1RenderTarget,
    ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_ROUND,
    D2D1_QUADRATIC_BEZIER_SEGMENT, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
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

use super::*;

pub(crate) struct PooledBrush {
    dc_key: usize,
    brush: Option<ID2D1SolidColorBrush>,
}

impl std::ops::Deref for PooledBrush {
    type Target = ID2D1SolidColorBrush;
    #[inline]
    fn deref(&self) -> &Self::Target {
        self.brush.as_ref().expect("PooledBrush always populated until drop")
    }
}

impl Drop for PooledBrush {
    fn drop(&mut self) {
        if let Some(brush) = self.brush.take() {
            unsafe {
                let _ = brush.SetOpacity(1.0);
            }
            BRUSH_POOL.with(|pool| {
                let mut pool = pool.borrow_mut();
                if pool.len() < 16 {
                    pool.push((self.dc_key, brush));
                }
            });
        }
    }
}

thread_local! {
    static BRUSH_POOL: std::cell::RefCell<Vec<(usize, ID2D1SolidColorBrush)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static UTF16_POOL: std::cell::RefCell<Vec<Vec<u16>>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static ROUND_STROKE_CACHE: std::cell::RefCell<Option<(usize, ID2D1StrokeStyle)>> =
        const { std::cell::RefCell::new(None) };
}

/// Returns a pooled `ID2D1SolidColorBrush` configured to `color` (and opacity 1.0) for `dc`,
/// avoiding per-draw `CreateSolidColorBrush` COM allocations while remaining nesting-safe.
pub(crate) unsafe fn solid_brush(
    dc: &ID2D1DeviceContext,
    color: D2D1_COLOR_F,
) -> Option<PooledBrush> {
    let dc_key = dc.as_raw() as usize;
    let cached = BRUSH_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        pool.iter()
            .rposition(|(k, _)| *k == dc_key)
            .map(|idx| pool.swap_remove(idx).1)
    });
    let brush = if let Some(b) = cached {
        b.SetColor(&color);
        let _ = b.SetOpacity(1.0);
        b
    } else {
        dc.CreateSolidColorBrush(&color, None).ok()?
    };
    Some(PooledBrush {
        dc_key,
        brush: Some(brush),
    })
}

/// Encodes `text` into a reusable thread-local UTF-16 buffer for DirectWrite calls without
/// allocating a fresh `Vec<u16>` on every draw call.
#[inline]
pub(crate) fn with_utf16_buf<R>(text: &str, f: impl FnOnce(&[u16]) -> R) -> R {
    let mut buf = UTF16_POOL.with(|pool| {
        pool.borrow_mut()
            .pop()
            .unwrap_or_else(|| Vec::with_capacity(128))
    });
    buf.clear();
    buf.extend(text.encode_utf16());
    let out = f(&buf);
    if buf.capacity() <= 8192 {
        UTF16_POOL.with(|pool| {
            let mut pool = pool.borrow_mut();
            if pool.len() < 4 {
                pool.push(buf);
            }
        });
    }
    out
}

pub(super) fn scale_around_top_center(cx: f32, sc: f32) -> Matrix3x2 {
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
pub(super) fn notch_base_tx(app: &AppState, cx: f32, sc: f32) -> Matrix3x2 {
    scale_around_top_center(cx, sc) * Matrix3x2::translation(0.0, app.notch_top_y_dip)
}

#[inline]
pub(super) fn scale_around_point(cx: f32, cy: f32, sc: f32) -> Matrix3x2 {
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
pub(super) fn rotate_around_point(cx: f32, cy: f32, angle_rad: f32) -> Matrix3x2 {
    let c = angle_rad.cos();
    let s = angle_rad.sin();
    Matrix3x2 {
        M11: c,
        M12: s,
        M21: -s,
        M22: c,
        M31: cx - c * cx + s * cy,
        M32: cy - s * cx - c * cy,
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

pub(super) fn button_tactile_scale(hover: f32, press: f32) -> f32 {
    1.0 + hover * 0.015 - press * 0.05
}

#[allow(dead_code)]
pub(super) fn button_tactile_scale_bounce(app: &AppState, id: u32, hover: f32, press: f32) -> f32 {
    let base = app.control_bounce_scale(id);
    if (base - 1.0).abs() > 0.002 {
        (base + hover * 0.015).clamp(0.92, 1.05)
    } else {
        button_tactile_scale(hover, press)
    }
}

#[inline]
pub(super) fn scale_bounds_dip(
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
pub(super) fn push_hit(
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
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(super) fn push_hit_dblclick(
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
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(super) fn push_hit_special(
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
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(super) fn push_hit_special_dblclick(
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
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(super) fn push_hit_phone_photo_drag(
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
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(super) fn push_hit_preview_drag(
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
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(super) fn push_hit_focus_vol(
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
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(super) fn push_hit_focus_mix_vol(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    sound: FocusSoundKind,
) {
    let action = UiAction::ToggleFocusSoundMix(sound);
    let control_id = 2970 + (sound.index() as u32);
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
        focus_mix_vol_sound: Some(sound),
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(super) fn push_hit_app_vol(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pid: u32,
) {
    let action = UiAction::RefreshAppVolumes;
    let control_id = 3000 + (pid % 200);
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
        focus_mix_vol_sound: None,
        app_vol_pid: Some(pid),
        voice_scrub_id: None,
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(super) fn push_hit_voice_scrub(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    notif_id: u64,
) {
    let action = UiAction::NotifInboxScrubVoice(notif_id, 0.0);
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
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: Some(notif_id),
        swipe_dismiss_id: None,
    });
}

#[inline]
pub(super) fn push_hit_swipe_card(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    card_id: u64,
    is_shelf: bool,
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
        focus_mix_vol_sound: None,
        app_vol_pid: None,
        voice_scrub_id: None,
        swipe_dismiss_id: Some((card_id, is_shelf)),
    });
}

/// Smooth alpha gradient masks at the top/bottom boundaries of vertical scroll containers.
pub(super) unsafe fn draw_vertical_edge_fades(
    dc: &ID2D1DeviceContext,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade_h: f32,
    bg_rgb: (u8, u8, u8),
    alpha: f32,
    fade_top: bool,
    fade_bottom: bool,
) {
    if alpha <= 0.01 || fade_h <= 1.0 || h <= fade_h {
        return;
    }
    let (r, g, b) = bg_rgb;
    if fade_top {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(r, g, b, alpha) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(r, g, b, 0.0) },
        ];
        if let Ok(scol) = ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: x, Y: y },
                endPoint: Vector2 { X: x, Y: y + fade_h },
            };
            if let Ok(br) = dc.CreateLinearGradientBrush(&props, None, &scol) {
                dc.FillRectangle(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + fade_h }, &br);
            }
        }
    }
    if fade_bottom {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(r, g, b, 0.0) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(r, g, b, alpha) },
        ];
        if let Ok(scol) = ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: x, Y: y + h - fade_h },
                endPoint: Vector2 { X: x, Y: y + h },
            };
            if let Ok(br) = dc.CreateLinearGradientBrush(&props, None, &scol) {
                dc.FillRectangle(&D2D_RECT_F { left: x, top: y + h - fade_h, right: x + w, bottom: y + h }, &br);
            }
        }
    }
}

/// Smooth alpha gradient masks at the left/right boundaries of horizontal scroll strips.
pub(super) unsafe fn draw_horizontal_edge_fades(
    dc: &ID2D1DeviceContext,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade_w: f32,
    bg_rgb: (u8, u8, u8),
    alpha: f32,
    fade_left: bool,
    fade_right: bool,
) {
    if alpha <= 0.01 || fade_w <= 1.0 || w <= fade_w {
        return;
    }
    let (r, g, b) = bg_rgb;
    if fade_left {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(r, g, b, alpha) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(r, g, b, 0.0) },
        ];
        if let Ok(scol) = ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: x, Y: y },
                endPoint: Vector2 { X: x + fade_w, Y: y },
            };
            if let Ok(br) = dc.CreateLinearGradientBrush(&props, None, &scol) {
                dc.FillRectangle(&D2D_RECT_F { left: x, top: y, right: x + fade_w, bottom: y + h }, &br);
            }
        }
    }
    if fade_right {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(r, g, b, 0.0) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(r, g, b, alpha) },
        ];
        if let Ok(scol) = ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: x + w - fade_w, Y: y },
                endPoint: Vector2 { X: x + w, Y: y },
            };
            if let Ok(br) = dc.CreateLinearGradientBrush(&props, None, &scol) {
                dc.FillRectangle(&D2D_RECT_F { left: x + w - fade_w, top: y, right: x + w, bottom: y + h }, &br);
            }
        }
    }
}

pub(super) unsafe fn paint_radial_glow_multi(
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

pub(super) unsafe fn draw_liquid_album_backdrop(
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

pub(super) unsafe fn paint_radial_glow(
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

pub(super) unsafe fn create_vertical_fade_mask(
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


pub(super) unsafe fn create_horizontal_alpha_mask(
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

pub(super) unsafe fn measure_single_line_w(
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_h: f32,
) -> f32 {
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    with_utf16_buf(text, |w| {
        if let Ok(layout) = dwrite.CreateTextLayout(w, fmt, 2000.0, max_h.max(12.0)) {
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_ok() {
                return metrics.widthIncludingTrailingWhitespace;
            }
        }
        text.chars().count() as f32 * 7.5
    })
}

pub(super) unsafe fn draw_mini_spinner(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    r: f32,
    angle: f32,
    color: D2D1_COLOR_F,
) {
    if let Some(b) = solid_brush(dc, color) {
        for i in 0..4 {
            let a = angle + i as f32 * std::f32::consts::FRAC_PI_2;
            let (s, c) = a.sin_cos();
            let alpha = 1.0 - i as f32 * 0.22;
            let _ = b.SetOpacity(alpha);
            dc.DrawLine(
                Vector2::new(cx + c * (r * 0.45), cy + s * (r * 0.45)),
                Vector2::new(cx + c * r, cy + s * r),
                &*b,
                1.5,
                None,
            );
        }
    }
}


pub(super) unsafe fn draw_circular_progress_ring(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    r: f32,
    frac: f32,
    stroke_w: f32,
    fg: D2D1_COLOR_F,
    bg: D2D1_COLOR_F,
) {
    if let Some(bg_b) = solid_brush(dc, bg) {
        dc.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: r,
                radiusY: r,
            },
            &*bg_b,
            stroke_w,
            None,
        );
    }
    let f = frac.clamp(0.0, 1.0);
    if f <= 0.01 {
        return;
    }
    if let Some(fg_b) = solid_brush(dc, fg) {
        let steps = 28usize;
        let max_step = ((steps as f32) * f).ceil() as usize;
        for i in 0..max_step {
            let a0 = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * (i as f32 / steps as f32);
            let a1 = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::TAU * (((i + 1) as f32 / steps as f32).min(f));
            let p0 = Vector2::new(cx + r * a0.cos(), cy + r * a0.sin());
            let p1 = Vector2::new(cx + r * a1.cos(), cy + r * a1.sin());
            dc.DrawLine(p0, p1, &*fg_b, stroke_w, None);
        }
    }
}


pub(super) fn format_mmss(ms: i64) -> String {
    let secs = (ms / 1000).max(0);
    let m = secs / 60;
    let s = secs % 60;
    format!("{m:02}:{s:02}")
}

pub(super) fn format_header_datetime() -> String {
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

pub(super) unsafe fn draw_mini_spectrum(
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

pub(super) unsafe fn draw_mic_privacy_dot(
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
        if let Some(b) = solid_brush(dc, rgba(254, 202, 202, 0.95 * fade)) {
            dc.DrawLine(
                Vector2::new(px - r - 1.5, py + r + 1.5),
                Vector2::new(px + r + 1.5, py - r - 1.5),
                &*b,
                1.35,
                None,
            );
        }
    }
    push_hit(app, cx, sc, px - 9.0, py - 9.0, 18.0, 18.0, UiAction::ToggleSystemMicMute);
}


#[inline]
pub fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

pub unsafe fn fill_rounded(dc: &ID2D1DeviceContext, r: D2D_RECT_F, rad: f32, color: D2D1_COLOR_F) {
    if let Some(brush) = solid_brush(dc, color) {
        if rad >= 4.0 && (r.right - r.left) >= 12.0 && (r.bottom - r.top) >= 12.0 {
            if let Ok(factory) = dc.GetFactory() {
                if let Ok(f1) = factory.cast::<ID2D1Factory1>() {
                    if let Ok(path) = create_squircle_rect_path(&f1, r.left, r.top, r.right, r.bottom, rad) {
                        dc.FillGeometry(&path, &*brush, None);
                        return;
                    }
                }
            }
        }
        dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &*brush);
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

pub(super) unsafe fn stroke_rounded_style(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    rad: f32,
    color: D2D1_COLOR_F,
    width: f32,
    style: Option<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
) {
    if let Some(brush) = solid_brush(dc, color) {
        dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &*brush, width, style);
    }
}

pub(super) unsafe fn create_vertical_gradient(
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
pub(super) unsafe fn draw_vector_lyrics_quote(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    if let (Ok(path), Some(b)) = (factory.CreatePathGeometry(), solid_brush(dc, color)) {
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
            dc.DrawGeometry(&path, &*b, 1.35, None);
        }

        // Crisp double quotation marks (" ") centered inside the bubble
        for qx in [cx - 2.4, cx + 2.4] {
            dc.FillEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: Vector2::new(qx, cy - 2.0),
                    radiusX: 1.35,
                    radiusY: 1.35,
                },
                &*b,
            );
            dc.DrawLine(
                Vector2::new(qx + 0.8, cy - 1.8),
                Vector2::new(qx - 0.8, cy + 1.4),
                &*b,
                1.35,
                None,
            );
        }
    }
}

pub(super) unsafe fn draw_vector_note(dc: &ID2D1DeviceContext, box_r: D2D_RECT_F, color: D2D1_COLOR_F) {
    let cx = (box_r.left + box_r.right) * 0.5;
    let cy = (box_r.top + box_r.bottom) * 0.5;
    if let Some(b) = solid_brush(dc, color) {
        dc.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx - 3.0, cy + 5.0),
                radiusX: 4.5,
                radiusY: 3.4,
            },
            &*b,
        );
        dc.DrawLine(Vector2::new(cx + 1.0, cy + 5.0), Vector2::new(cx + 1.0, cy - 8.0), &*b, 2.0, None);
        dc.DrawLine(Vector2::new(cx + 1.0, cy - 8.0), Vector2::new(cx + 8.0, cy - 5.5), &*b, 2.4, None);
    }
}

pub(super) unsafe fn draw_vector_play(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(path) = factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx - 4.0, cy - 6.0), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx + 6.0, cy));
    sink.AddLine(Vector2::new(cx - 4.0, cy + 6.0));
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    if let Some(b) = solid_brush(dc, color) {
        dc.FillGeometry(&path, &*b, None);
    }
}

pub(super) unsafe fn draw_vector_pause(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx - 5.0, cy - 5.5, cx - 1.5, cy + 5.5), 1.0, color);
    fill_rounded(dc, rect(cx + 1.5, cy - 5.5, cx + 5.0, cy + 5.5), 1.0, color);
}

pub(super) unsafe fn draw_vector_play_pause_morph(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    t: f32,
    color: D2D1_COLOR_F,
) {
    let tt = t.clamp(0.0, 1.0);
    if tt < 0.02 {
        draw_vector_play(dc, cx, cy, color);
        return;
    }
    if tt > 0.98 {
        draw_vector_pause(dc, cx, cy, color);
        return;
    }
    let Ok(factory) = dc.GetFactory() else { return };
    let Some(b) = solid_brush(dc, color) else { return };

    // Left quad morphs from left half of Play triangle into left Pause bar
    if let Ok(p1) = factory.CreatePathGeometry() {
        if let Ok(s1) = p1.Open() {
            s1.BeginFigure(
                Vector2::new(lerp(cx - 4.0, cx - 5.0, tt), lerp(cy - 6.0, cy - 5.5, tt)),
                D2D1_FIGURE_BEGIN_FILLED,
            );
            s1.AddLine(Vector2::new(
                lerp(cx + 1.0, cx - 1.5, tt),
                lerp(cy - 3.0, cy - 5.5, tt),
            ));
            s1.AddLine(Vector2::new(
                lerp(cx + 1.0, cx - 1.5, tt),
                lerp(cy + 3.0, cy + 5.5, tt),
            ));
            s1.AddLine(Vector2::new(
                lerp(cx - 4.0, cx - 5.0, tt),
                lerp(cy + 6.0, cy + 5.5, tt),
            ));
            s1.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = s1.Close();
            dc.FillGeometry(&p1, &*b, None);
        }
    }

    // Right quad morphs from Play triangle tip into right Pause bar
    if let Ok(p2) = factory.CreatePathGeometry() {
        if let Ok(s2) = p2.Open() {
            s2.BeginFigure(
                Vector2::new(lerp(cx + 0.9, cx + 1.5, tt), lerp(cy - 3.0, cy - 5.5, tt)),
                D2D1_FIGURE_BEGIN_FILLED,
            );
            s2.AddLine(Vector2::new(
                lerp(cx + 6.0, cx + 5.0, tt),
                lerp(cy, cy - 5.5, tt),
            ));
            s2.AddLine(Vector2::new(
                lerp(cx + 6.0, cx + 5.0, tt),
                lerp(cy, cy + 5.5, tt),
            ));
            s2.AddLine(Vector2::new(
                lerp(cx + 0.9, cx + 1.5, tt),
                lerp(cy + 3.0, cy + 5.5, tt),
            ));
            s2.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = s2.Close();
            dc.FillGeometry(&p2, &*b, None);
        }
    }
}

pub(super) unsafe fn draw_vector_prev(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx - 6.0, cy - 5.0, cx - 4.2, cy + 5.0), 0.5, color);
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(path) = factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx + 5.5, cy - 5.0), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx - 2.5, cy));
    sink.AddLine(Vector2::new(cx + 5.5, cy + 5.0));
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    if let Some(b) = solid_brush(dc, color) {
        dc.FillGeometry(&path, &*b, None);
    }
}

pub(super) unsafe fn draw_vector_next(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx + 4.2, cy - 5.0, cx + 6.0, cy + 5.0), 0.5, color);
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(path) = factory.CreatePathGeometry() else { return };
    let Ok(sink) = path.Open() else { return };
    sink.BeginFigure(Vector2::new(cx - 5.5, cy - 5.0), D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(Vector2::new(cx + 2.5, cy));
    sink.AddLine(Vector2::new(cx - 5.5, cy + 5.0));
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    let _ = sink.Close();
    if let Some(b) = solid_brush(dc, color) {
        dc.FillGeometry(&path, &*b, None);
    }
}

pub(super) unsafe fn draw_vector_mic(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    fill_rounded(dc, rect(cx - 2.4, cy - 5.5, cx + 2.4, cy + 1.5), 2.4, color);
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx - 4.2, cy), Vector2::new(cx - 4.2, cy + 2.5), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx + 4.2, cy), Vector2::new(cx + 4.2, cy + 2.5), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx - 4.2, cy + 2.5), Vector2::new(cx + 4.2, cy + 2.5), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx, cy + 2.5), Vector2::new(cx, cy + 5.8), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx - 2.8, cy + 5.8), Vector2::new(cx + 2.8, cy + 5.8), &*b, 1.3, None);
    }
}

pub(super) unsafe fn draw_vector_snip(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx - 3.8, cy - 4.5), Vector2::new(cx - 3.8, cy + 2.8), &*b, 1.4, None);
        dc.DrawLine(Vector2::new(cx - 5.5, cy - 2.8), Vector2::new(cx + 2.8, cy - 2.8), &*b, 1.4, None);
        dc.DrawLine(Vector2::new(cx - 3.8, cy + 2.8), Vector2::new(cx + 4.5, cy + 2.8), &*b, 1.4, None);
        dc.DrawLine(Vector2::new(cx + 2.8, cy - 2.8), Vector2::new(cx + 2.8, cy + 4.5), &*b, 1.4, None);
    }
}

pub(super) unsafe fn draw_vector_pin(dc: &ID2D1DeviceContext, cx: f32, cy: f32, pinned: bool, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx - 3.2, cy - 3.8), Vector2::new(cx + 3.2, cy - 3.8), &*b, if pinned { 1.8 } else { 1.3 }, None);
        dc.DrawLine(Vector2::new(cx - 1.8, cy - 3.8), Vector2::new(cx - 3.2, cy + 1.3), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx + 1.8, cy - 3.8), Vector2::new(cx + 3.2, cy + 1.3), &*b, 1.3, None);
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 1.3), Vector2::new(cx + 4.0, cy + 1.3), &*b, 1.4, None);
        dc.DrawLine(Vector2::new(cx, cy + 1.3), Vector2::new(cx, cy + 5.0), &*b, 1.5, None);
    }
}

pub(super) unsafe fn draw_vector_gear(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 3.1,
                radiusY: 3.1,
            },
            &*b,
            1.35,
            None,
        );
        for i in 0..6 {
            let ang = (i as f32) * std::f32::consts::FRAC_PI_3;
            let (s, c) = ang.sin_cos();
            dc.DrawLine(Vector2::new(cx + c * 3.5, cy + s * 3.5), Vector2::new(cx + c * 5.2, cy + s * 5.2), &*b, 1.45, None);
        }
    }
}

pub(super) unsafe fn draw_vector_speaker(dc: &ID2D1DeviceContext, cx: f32, cy: f32, muted: bool, color: D2D1_COLOR_F) {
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
            if let Some(b) = solid_brush(dc, color) {
                dc.FillGeometry(&path, &*b, None);
                if muted {
                    dc.DrawLine(Vector2::new(cx + 3.8, cy - 2.8), Vector2::new(cx + 7.4, cy + 2.8), &*b, 1.35, None);
                    dc.DrawLine(Vector2::new(cx + 7.4, cy - 2.8), Vector2::new(cx + 3.8, cy + 2.8), &*b, 1.35, None);
                } else {
                    dc.DrawLine(Vector2::new(cx + 4.2, cy - 2.2), Vector2::new(cx + 4.2, cy + 2.2), &*b, 1.35, None);
                    dc.DrawLine(Vector2::new(cx + 6.5, cy - 4.0), Vector2::new(cx + 6.5, cy + 4.0), &*b, 1.35, None);
                }
            }
        }
    }
}

pub(super) unsafe fn draw_vector_sun(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 3.0,
                radiusY: 3.0,
            },
            &*b,
        );
        for i in 0..8 {
            let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
            let (s, c) = ang.sin_cos();
            dc.DrawLine(Vector2::new(cx + c * 4.3, cy + s * 4.3), Vector2::new(cx + c * 6.1, cy + s * 6.1), &*b, 1.25, None);
        }
    }
}

pub(super) unsafe fn draw_vector_zoom(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx - 1.2, cy - 1.2),
                radiusX: 3.8,
                radiusY: 3.8,
            },
            &*b,
            1.25,
            None,
        );
        dc.DrawLine(
            Vector2::new(cx + 1.6, cy + 1.6),
            Vector2::new(cx + 4.8, cy + 4.8),
            &*b,
            1.4,
            None,
        );
    }
}

pub(super) unsafe fn draw_vector_globe(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &*b,
            1.15,
            None,
        );
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 2.3,
                radiusY: 5.0,
            },
            &*b,
            1.0,
            None,
        );
        dc.DrawLine(Vector2::new(cx - 4.8, cy), Vector2::new(cx + 4.8, cy), &*b, 1.0, None);
    }
}

pub(super) unsafe fn draw_vector_chevron(dc: &ID2D1DeviceContext, cx: f32, cy: f32, left: bool, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        let dir = if left { -1.0 } else { 1.0 };
        dc.DrawLine(Vector2::new(cx - dir * 2.8, cy - 4.5), Vector2::new(cx + dir * 2.2, cy), &*b, 1.5, None);
        dc.DrawLine(Vector2::new(cx + dir * 2.2, cy), Vector2::new(cx - dir * 2.8, cy + 4.5), &*b, 1.5, None);
    }
}

pub(super) unsafe fn draw_vector_device(dc: &ID2D1DeviceContext, cx: f32, cy: f32, kind: DeviceKind, color: D2D1_COLOR_F) {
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

pub(super) unsafe fn draw_vector_refresh(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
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

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn sf_round_stroke_style(dc: &ID2D1DeviceContext) -> Option<ID2D1StrokeStyle> {
    let dc_key = dc.as_raw() as usize;
    if let Some(cached) = ROUND_STROKE_CACHE.with(|c| {
        c.borrow()
            .as_ref()
            .filter(|(k, _)| *k == dc_key)
            .map(|(_, s)| s.clone())
    }) {
        return Some(cached);
    }
    let factory = dc.GetFactory().ok()?;
    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 2.0,
        dashStyle: D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
    };
    let created = factory.CreateStrokeStyle(&props, None).ok()?;
    ROUND_STROKE_CACHE.with(|c| {
        *c.borrow_mut() = Some((dc_key, created.clone()));
    });
    Some(created)
}

pub(crate) unsafe fn draw_page_dock_icon(
    dc: &ID2D1DeviceContext,
    icon_tx: &Matrix3x2,
    page: CarouselPage,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
    anim_enabled: bool,
    kick: f32,
    spectrum: &[f32; 5],
    playing: bool,
) {
    let k = if anim_enabled { kick.clamp(-1.2, 1.8) } else { 0.0 };
    let round_style = sf_round_stroke_style(dc);
    let ss = round_style.as_ref();
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(brush) = dc.CreateSolidColorBrush(&color, None) else { return };

    match page {
        CarouselPage::Music => {
            if anim_enabled && playing {
                // Crisp 3-bar SF-style audio visualizer with rounded capsule ends
                let hop = -k.abs() * 0.9;
                for (i, xoff) in [-3.8_f32, 0.0, 3.8].iter().enumerate() {
                    let level = spectrum[(i + 1) % 5].clamp(0.28, 1.0);
                    let bh = lerp(4.2, 10.6, level);
                    fill_rounded(
                        dc,
                        rect(cx + xoff - 1.15, cy + 5.2 - bh + hop, cx + xoff + 1.15, cy + 5.2 + hop),
                        1.15,
                        color,
                    );
                }
            } else {
                // Balanced SF-Symbols double eighth-note glyph with spring hop + gentle tilt
                let tilt = k * 0.14;
                let hop = -k.abs() * 1.45;
                if tilt.abs() > 0.005 {
                    dc.SetTransform(&(rotate_around_point(cx, cy + hop, tilt) * *icon_tx));
                }
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx - 3.6, cy + 3.6 + hop), radiusX: 2.2, radiusY: 1.65 }, &brush);
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx + 3.4, cy + 2.4 + hop), radiusX: 2.2, radiusY: 1.65 }, &brush);
                dc.DrawLine(Vector2::new(cx - 1.8, cy + 3.4 + hop), Vector2::new(cx - 1.8, cy - 4.4 + hop), &brush, 1.4, ss);
                dc.DrawLine(Vector2::new(cx + 5.2, cy + 2.2 + hop), Vector2::new(cx + 5.2, cy - 5.6 + hop), &brush, 1.4, ss);
                dc.DrawLine(Vector2::new(cx - 1.8, cy - 4.4 + hop), Vector2::new(cx + 5.2, cy - 5.6 + hop), &brush, 1.65, ss);
                dc.SetTransform(icon_tx);
            }
        }
        CarouselPage::Shelf => {
            // Crisp unified SF folder outline; tab shoulder pops open cleanly on selection
            let lift = k.abs() * 1.4;
            if let (Ok(path), Ok(lid)) = (factory.CreatePathGeometry(), factory.CreatePathGeometry()) {
                if let Ok(sink) = path.Open() {
                    sink.BeginFigure(Vector2::new(cx - 5.8, cy - 2.6), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddLine(Vector2::new(cx - 5.8, cy - 4.3));
                    sink.AddLine(Vector2::new(cx - 1.4, cy - 4.3));
                    sink.AddLine(Vector2::new(cx + 0.3, cy - 2.6));
                    sink.AddLine(Vector2::new(cx + 5.8, cy - 2.6));
                    sink.AddLine(Vector2::new(cx + 5.8, cy + 4.4));
                    sink.AddLine(Vector2::new(cx - 5.8, cy + 4.4));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    dc.DrawGeometry(&path, &brush, 1.38, ss);
                }
                if let Ok(lsink) = lid.Open() {
                    lsink.BeginFigure(Vector2::new(cx - 5.6, cy - 1.0 - lift * 0.5), D2D1_FIGURE_BEGIN_HOLLOW);
                    lsink.AddLine(Vector2::new(cx + 5.6, cy - 1.0 - lift * 0.5));
                    lsink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = lsink.Close();
                    dc.DrawGeometry(&lid, &brush, 1.2, ss);
                }
            }
        }
        CarouselPage::Ai => {
            // Concave 4-point sparkle with subtle companion starlet (one-shot bloom + 25deg tilt)
            let rot = k * 0.45;
            let bloom = 1.0 + k.abs() * 0.19;
            if rot.abs() > 0.005 || (bloom - 1.0).abs() > 0.005 {
                dc.SetTransform(
                    &(scale_around_point(cx, cy, bloom)
                        * rotate_around_point(cx, cy, rot)
                        * *icon_tx),
                );
            }
            draw_vector_sparkle(dc, cx, cy, color);
            dc.SetTransform(icon_tx);
        }
        CarouselPage::Prayer => {
            // Crisp geometric crescent moon + subtle starlet rocking on selection
            let tilt = k * 0.28;
            if tilt.abs() > 0.005 {
                dc.SetTransform(&(rotate_around_point(cx, cy, tilt) * *icon_tx));
            }
            draw_vector_crescent(dc, cx, cy, color);
            dc.SetTransform(icon_tx);
        }
        CarouselPage::Focus => {
            // Sleek semicircular SF-style headphones arch + spring bounce
            let hop = -k.abs() * 1.4;
            let pop = 1.0 + k.abs() * 0.13;
            if (pop - 1.0).abs() > 0.005 {
                dc.SetTransform(&(scale_around_point(cx, cy + hop, pop) * *icon_tx));
            }
            draw_vector_headphones(dc, cx, cy + hop, color);
            dc.SetTransform(icon_tx);
        }
        CarouselPage::Record => {
            // Crisp minimalist concentric shutter-record ring (one-shot core squeeze)
            dc.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy),
                    radiusX: 5.5,
                    radiusY: 5.5,
                },
                &brush,
                1.38,
                ss,
            );
            let core_r = (2.45 + k * 0.72).clamp(1.5, 3.6);
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy),
                    radiusX: core_r,
                    radiusY: core_r,
                },
                &brush,
            );
        }
        CarouselPage::Mirror => {
            // Sleek SF camera silhouette + responsive aperture pulse on selection
            let lens_r = (2.15 * (1.0 - k.abs() * 0.24)).clamp(1.25, 2.35);
            if let Ok(path) = factory.CreatePathGeometry() {
                if let Ok(sink) = path.Open() {
                    sink.BeginFigure(Vector2::new(cx - 5.8, cy - 1.6), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddLine(Vector2::new(cx - 5.8, cy + 4.3));
                    sink.AddLine(Vector2::new(cx + 5.8, cy + 4.3));
                    sink.AddLine(Vector2::new(cx + 5.8, cy - 1.6));
                    sink.AddLine(Vector2::new(cx + 3.0, cy - 1.6));
                    sink.AddLine(Vector2::new(cx + 1.8, cy - 3.8));
                    sink.AddLine(Vector2::new(cx - 1.8, cy - 3.8));
                    sink.AddLine(Vector2::new(cx - 3.0, cy - 1.6));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    dc.DrawGeometry(&path, &brush, 1.35, ss);
                }
            }
            dc.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy + 1.2),
                    radiusX: lens_r,
                    radiusY: lens_r,
                },
                &brush,
                1.35,
                ss,
            );
        }
        CarouselPage::Widgets => {
            // Crisp 2x2 OLED Bento grid icon with subtle spring pop
            let s = 4.4_f32;
            let gap = 1.4_f32;
            let pop = 1.0 + k.abs() * 0.14;
            if (pop - 1.0).abs() > 0.005 {
                dc.SetTransform(&(scale_around_point(cx, cy, pop) * *icon_tx));
            }
            for row in 0..2 {
                for col in 0..2 {
                    let bx = cx - s - gap * 0.5 + (col as f32) * (s + gap);
                    let by = cy - s - gap * 0.5 + (row as f32) * (s + gap);
                    fill_rounded(dc, rect(bx, by, bx + s, by + s), 1.35, color);
                }
            }
            dc.SetTransform(icon_tx);
        }
    }
}

pub(super) unsafe fn draw_vector_recorder(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    recording: bool,
    color: D2D1_COLOR_F,
) {
    let round_style = sf_round_stroke_style(dc);
    let ss = round_style.as_ref();
    let Ok(b) = dc.CreateSolidColorBrush(&color, None) else { return };
    dc.DrawEllipse(
        &D2D1_ELLIPSE {
            point: Vector2::new(cx, cy),
            radiusX: 5.6,
            radiusY: 5.6,
        },
        &b,
        1.35,
        ss,
    );
    let inner_col = if recording {
        rgba(244, 63, 94, color.a)
    } else {
        color
    };
    if recording {
        fill_rounded(dc, rect(cx - 2.3, cy - 2.3, cx + 2.3, cy + 2.3), 1.0, inner_col);
    } else if let Ok(ib) = dc.CreateSolidColorBrush(&inner_col, None) {
        dc.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 2.5,
                radiusY: 2.5,
            },
            &ib,
        );
    }
}

pub(super) unsafe fn draw_vector_camera(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let round_style = sf_round_stroke_style(dc);
    let ss = round_style.as_ref();
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(b) = dc.CreateSolidColorBrush(&color, None) else { return };
    if let Ok(path) = factory.CreatePathGeometry() {
        if let Ok(sink) = path.Open() {
            sink.BeginFigure(Vector2::new(cx - 5.8, cy - 1.6), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLine(Vector2::new(cx - 5.8, cy + 4.3));
            sink.AddLine(Vector2::new(cx + 5.8, cy + 4.3));
            sink.AddLine(Vector2::new(cx + 5.8, cy - 1.6));
            sink.AddLine(Vector2::new(cx + 3.0, cy - 1.6));
            sink.AddLine(Vector2::new(cx + 1.8, cy - 3.8));
            sink.AddLine(Vector2::new(cx - 1.8, cy - 3.8));
            sink.AddLine(Vector2::new(cx - 3.0, cy - 1.6));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            dc.DrawGeometry(&path, &b, 1.35, ss);
        }
    }
    dc.DrawEllipse(
        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: Vector2::new(cx, cy + 1.2),
            radiusX: 2.1,
            radiusY: 2.1,
        },
        &b,
        1.35,
        ss,
    );
}

pub(super) unsafe fn draw_vector_sparkle(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(b) = dc.CreateSolidColorBrush(&color, None) else { return };
    // Smooth concave 4-point Apple Intelligence / Gemini star
    if let Ok(path) = factory.CreatePathGeometry() {
        if let Ok(sink) = path.Open() {
            let sx = cx - 0.6;
            let sy = cy + 0.4;
            let r = 5.4;
            sink.BeginFigure(Vector2::new(sx, sy - r), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(sx, sy),
                point2: Vector2::new(sx + r, sy),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(sx, sy),
                point2: Vector2::new(sx, sy + r),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(sx, sy),
                point2: Vector2::new(sx - r, sy),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(sx, sy),
                point2: Vector2::new(sx, sy - r),
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            dc.FillGeometry(&path, &b, None);
        }
    }
    // Crisp companion mini-starlet at top-right
    if let Ok(mini) = factory.CreatePathGeometry() {
        if let Ok(sink) = mini.Open() {
            let mx = cx + 4.3;
            let my = cy - 4.1;
            let mr = 2.0;
            sink.BeginFigure(Vector2::new(mx, my - mr), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(mx, my),
                point2: Vector2::new(mx + mr, my),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(mx, my),
                point2: Vector2::new(mx, my + mr),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(mx, my),
                point2: Vector2::new(mx - mr, my),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: Vector2::new(mx, my),
                point2: Vector2::new(mx, my - mr),
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            dc.FillGeometry(&mini, &b, None);
        }
    }
}

pub(super) unsafe fn draw_vector_crescent(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let Ok(factory) = dc.GetFactory() else { return };
    let Ok(b) = dc.CreateSolidColorBrush(&color, None) else { return };
    // Crisp crescent formed by two opposing arcs + companion star dot
    if let Ok(path) = factory.CreatePathGeometry() {
        if let Ok(sink) = path.Open() {
            sink.BeginFigure(Vector2::new(cx + 0.6, cy - 5.3), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2::new(cx + 4.8, cy + 3.2),
                size: D2D_SIZE_F { width: 5.5, height: 5.5 },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2::new(cx + 0.6, cy - 5.3),
                size: D2D_SIZE_F { width: 4.5, height: 4.5 },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            dc.FillGeometry(&path, &b, None);
        }
    }
    dc.FillEllipse(
        &D2D1_ELLIPSE {
            point: Vector2::new(cx + 3.7, cy - 3.3),
            radiusX: 1.05,
            radiusY: 1.05,
        },
        &b,
    );
}

/// Soft OLED Skeleton Shimmer: subtle diagonal `#141418 -> #24242B -> #141418` sheen sweep.
pub(super) unsafe fn draw_oled_shimmer_rect(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    corner_rad: f32,
    phase_rad: f32,
    alpha: f32,
) {
    if alpha <= 0.02 || r.right <= r.left || r.bottom <= r.top {
        return;
    }
    fill_rounded(dc, r, corner_rad, rgba(20, 20, 24, alpha));
    let w = (r.right - r.left).max(1.0);
    let sweep = ((phase_rad / std::f32::consts::TAU).rem_euclid(1.0) * 1.8) - 0.4;
    let sx = r.left + w * sweep;
    let ex = sx + w * 0.55;
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: rgba(20, 20, 24, 0.0) },
        D2D1_GRADIENT_STOP { position: 0.5, color: rgba(42, 42, 52, 0.85 * alpha) },
        D2D1_GRADIENT_STOP { position: 1.0, color: rgba(20, 20, 24, 0.0) },
    ];
    if let Ok(scol) = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    ) {
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: sx, Y: r.top },
            endPoint: Vector2 { X: ex, Y: r.bottom },
        };
        if let Ok(br) = dc.CreateLinearGradientBrush(&props, None, &scol) {
            let rr = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: corner_rad,
                radiusY: corner_rad,
            };
            dc.FillRoundedRectangle(&rr, &br);
        }
    }
}

/// Crisp vector Bell icon for Notification Inbox toggle in Notch header.
pub(super) unsafe fn draw_vector_bell(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) {
    if let Some(b) = solid_brush(dc, color) {
        // Dome & body
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 2.5), Vector2::new(cx - 3.6, cy - 2.0), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 3.6, cy - 2.0), Vector2::new(cx - 1.8, cy - 4.6), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 1.8, cy - 4.6), Vector2::new(cx + 1.8, cy - 4.6), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 1.8, cy - 4.6), Vector2::new(cx + 3.6, cy - 2.0), &*b, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 3.6, cy - 2.0), Vector2::new(cx + 4.0, cy + 2.5), &*b, 1.35, None);
        // Bottom rim flare
        dc.DrawLine(Vector2::new(cx - 5.2, cy + 2.5), Vector2::new(cx + 5.2, cy + 2.5), &*b, 1.4, None);
        // Clapper dot
        dc.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy + 4.4),
                radiusX: 1.35,
                radiusY: 1.35,
            },
            &*b,
        );
    }
}

pub(super) unsafe fn draw_vector_headphones(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    let round_style = sf_round_stroke_style(dc);
    let ss = round_style.as_ref();
    if let (Ok(factory), Ok(b)) = (dc.GetFactory(), dc.CreateSolidColorBrush(&color, None)) {
        if let Ok(path) = factory.CreatePathGeometry() {
            if let Ok(sink) = path.Open() {
                sink.BeginFigure(Vector2::new(cx - 5.2, cy + 1.8), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: Vector2::new(cx + 5.2, cy + 1.8),
                    size: D2D_SIZE_F { width: 5.2, height: 5.2 },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                let _ = sink.Close();
                dc.DrawGeometry(&path, &b, 1.38, ss);
            }
        }
    }
    fill_rounded(dc, rect(cx - 6.5, cy + 0.5, cx - 3.9, cy + 5.1), 1.3, color);
    fill_rounded(dc, rect(cx + 3.9, cy + 0.5, cx + 6.5, cy + 5.1), 1.3, color);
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
    with_utf16_buf(text, |w| {
        if let Some(brush) = solid_brush(dc, color) {
            dc.DrawText(w, fmt, &dst, &*brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    });
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_ios_segmented_control_3(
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

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_ios_segmented_control_n(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    track: D2D_RECT_F,
    slide_t: f32,
    items: &[(&str, UiAction)],
    pill_accent: Option<(f32, f32, f32)>,
    dot_idx: Option<(usize, D2D1_COLOR_F)>,
    fade: f32,
    interactive: bool,
) {
    let count = items.len().max(1);
    let tw = (track.right - track.left).max(60.0);
    let th = (track.bottom - track.top).max(18.0);
    fill_rounded(dc, track, th * 0.5, rgba(255, 255, 255, 0.06 * fade));

    let pad = 2.0_f32;
    let seg_w = (tw - pad * 2.0) / count as f32;
    let t = slide_t.clamp(0.0, (count - 1) as f32);
    let frac_sub = t - t.floor();
    let transit_stretch = ((frac_sub * (1.0 - frac_sub)).max(0.0) * 4.0) * 5.5;
    let pill_w = seg_w + transit_stretch;
    let pill_l = (track.left + pad + t * seg_w - transit_stretch * 0.5)
        .clamp(track.left + pad, track.right - pad - pill_w);
    let pill_r = rect(pill_l, track.top + pad, pill_l + pill_w, track.bottom - pad);
    let pill_col = if let Some((ar, ag, ab)) = pill_accent {
        rgba_f(ar, ag, ab, 0.28 * fade)
    } else {
        rgba(255, 255, 255, 0.17 * fade)
    };
    fill_rounded(dc, pill_r, (th - pad * 2.0) * 0.5, pill_col);

    for (idx, (lbl, act)) in items.iter().enumerate() {
        let sx = track.left + pad + idx as f32 * seg_w;
        let sr = rect(sx, track.top, sx + seg_w, track.bottom);
        let strength = (1.0 - (t - idx as f32).abs()).clamp(0.0, 1.0);
        let cid = action_control_id(act);
        let (hov, _) = app.control_anim(cid);
        if strength < 0.15 && hov > 0.04 {
            fill_rounded(
                dc,
                rect(sx + 1.0, track.top + pad, sx + seg_w - 1.0, track.bottom - pad),
                (th - pad * 2.0) * 0.5,
                rgba(255, 255, 255, 0.055 * hov * fade),
            );
        }
        draw_text_aligned(
            dc,
            if strength > 0.5 { &gpu.styles.bold } else { &gpu.styles.caption },
            lbl,
            sr,
            rgba(255, 255, 255, lerp(lerp(0.56, 0.86, hov), 0.98, strength) * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if let Some((di, dc_col)) = dot_idx {
            if idx == di {
                fill_rounded(
                    dc,
                    rect(sr.right - 8.5, track.top + 4.5, sr.right - 4.5, track.top + 8.5),
                    2.0,
                    dc_col,
                );
            }
        }
        if interactive {
            push_hit(app, cx, sc, sr.left, track.top, seg_w, th, act.clone());
        }
    }
}

/// Smooth Hermite interpolation on `[e0, e1]` (shared across UI transitions).
#[inline]
pub(super) fn smooth_step(e0: f32, e1: f32, x: f32) -> f32 {
    let u = ((x - e0) / (e1 - e0).max(0.0001)).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

pub(super) unsafe fn draw_vector_trash(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        // Lid + handle
        dc.DrawLine(Vector2::new(cx - 5.0, cy - 3.0), Vector2::new(cx + 5.0, cy - 3.0), &*b, 1.25, None);
        dc.DrawLine(Vector2::new(cx - 2.0, cy - 4.8), Vector2::new(cx + 2.0, cy - 4.8), &*b, 1.2, None);
        // Bucket
        stroke_rounded(dc, rect(cx - 3.8, cy - 2.6, cx + 3.8, cy + 5.0), 1.3, color, 1.2);
        dc.DrawLine(Vector2::new(cx - 1.3, cy - 0.5), Vector2::new(cx - 1.3, cy + 3.0), &*b, 0.95, None);
        dc.DrawLine(Vector2::new(cx + 1.3, cy - 0.5), Vector2::new(cx + 1.3, cy + 3.0), &*b, 0.95, None);
    }
}

pub(super) unsafe fn draw_vector_plus(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx - 4.5, cy), Vector2::new(cx + 4.5, cy), &*b, 1.45, None);
        dc.DrawLine(Vector2::new(cx, cy - 4.5), Vector2::new(cx, cy + 4.5), &*b, 1.45, None);
    }
}

pub(super) unsafe fn draw_vector_arrow_up(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx, cy - 4.5), Vector2::new(cx, cy + 4.5), &*b, 1.6, None);
        dc.DrawLine(Vector2::new(cx - 3.6, cy - 0.8), Vector2::new(cx, cy - 4.5), &*b, 1.6, None);
        dc.DrawLine(Vector2::new(cx + 3.6, cy - 0.8), Vector2::new(cx, cy - 4.5), &*b, 1.6, None);
    }
}

pub(super) unsafe fn draw_vector_history(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &*b,
            1.2,
            None,
        );
        dc.DrawLine(Vector2::new(cx, cy - 2.6), Vector2::new(cx, cy + 0.4), &*b, 1.2, None);
        dc.DrawLine(Vector2::new(cx, cy + 0.4), Vector2::new(cx + 2.2, cy + 1.6), &*b, 1.2, None);
    }
}

pub(super) unsafe fn draw_vector_ocr(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        // Minimal scan viewfinder corners + T stroke
        for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let x0 = cx + sx * 4.8;
            let y0 = cy + sy * 4.2;
            dc.DrawLine(Vector2::new(x0, y0), Vector2::new(x0 - sx * 2.2, y0), &*b, 1.15, None);
            dc.DrawLine(Vector2::new(x0, y0), Vector2::new(x0, y0 - sy * 2.0), &*b, 1.15, None);
        }
        dc.DrawLine(Vector2::new(cx - 2.2, cy - 1.8), Vector2::new(cx + 2.2, cy - 1.8), &*b, 1.15, None);
        dc.DrawLine(Vector2::new(cx, cy - 1.8), Vector2::new(cx, cy + 2.2), &*b, 1.15, None);
    }
}

pub(super) unsafe fn draw_vector_copy(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT { rect: rect(cx - 4.0, cy - 4.5, cx + 1.5, cy + 2.0), radiusX: 1.2, radiusY: 1.2 },
            &*b,
            1.1,
            None,
        );
        dc.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT { rect: rect(cx - 1.5, cy - 2.0, cx + 4.0, cy + 4.5), radiusX: 1.2, radiusY: 1.2 },
            &*b,
            1.1,
            None,
        );
    }
}

pub(super) unsafe fn draw_vector_wand(dc: &ID2D1DeviceContext, cx: f32, cy: f32, color: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(dc, color) {
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 4.0), Vector2::new(cx + 3.0, cy - 3.0), &*b, 1.5, None);
        dc.DrawLine(Vector2::new(cx + 2.5, cy - 5.2), Vector2::new(cx + 2.5, cy - 1.2), &*b, 1.1, None);
        dc.DrawLine(Vector2::new(cx + 0.5, cy - 3.2), Vector2::new(cx + 4.5, cy - 3.2), &*b, 1.1, None);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_per_digit_odometer(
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


pub unsafe fn draw_text_aligned(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    single_line: bool,
) {
    let lang = crate::i18n::active_language();
    let rtl_ui = crate::i18n::is_rtl(lang);
    let localized = crate::i18n::tr(lang, text);
    let has_ar = crate::render::markdown::contains_arabic_rtl(localized);
    let eff_align = if rtl_ui {
        if align == DWRITE_TEXT_ALIGNMENT_LEADING {
            DWRITE_TEXT_ALIGNMENT_TRAILING
        } else if align == DWRITE_TEXT_ALIGNMENT_TRAILING {
            DWRITE_TEXT_ALIGNMENT_LEADING
        } else {
            align
        }
    } else {
        align
    };
    let _ = fmt.SetReadingDirection(if has_ar {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let _ = fmt.SetTextAlignment(eff_align);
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
    with_utf16_buf(&localized, |w| {
        if let Some(brush) = solid_brush(dc, color) {
            dc.DrawText(
                w,
                fmt,
                &dst,
                &*brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    });
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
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
    let max_w = (dst.right - dst.left).max(1.0);
    let max_h = (dst.bottom - dst.top).max(1.0);
    let drew_layout = with_utf16_buf(text, |w| {
        if let Ok(layout) = gpu.dwrite.CreateTextLayout(w, fmt, max_w, max_h) {
            if let Some(tnum) = &gpu.tnum_typography {
                let _ = layout.SetTypography(
                    tnum,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: w.len() as u32,
                    },
                );
            }
            if let Some(brush) = solid_brush(dc, color) {
                dc.DrawTextLayout(
                    Vector2::new(dst.left, dst.top),
                    &layout,
                    &*brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            true
        } else {
            false
        }
    });
    if !drew_layout {
        draw_text_aligned(dc, fmt, text, dst, color, align, single_line);
    }
}

pub(super) unsafe fn draw_wrapped_text_rtl(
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
    with_utf16_buf(text, |w| {
        if let Some(brush) = solid_brush(dc, color) {
            dc.DrawText(
                w,
                fmt,
                &dst,
                &*brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    });
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

pub(super) unsafe fn draw_styled_layout_rtl(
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

    let max_w = (dst.right - dst.left).max(40.0);
    let max_h = (dst.bottom - dst.top).max(16.0);
    with_utf16_buf(plain_text, |w| {
        let Ok(layout) = gpu.dwrite.CreateTextLayout(w, fmt, max_w, max_h) else {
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
        if let Some(brush) = solid_brush(dc, color) {
            dc.DrawTextLayout(
                Vector2::new(dst.left, dst.top),
                &layout,
                &*brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    });
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

pub(super) unsafe fn draw_text_scrolled(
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
    with_utf16_buf(text, |w| {
        if let Some(brush) = solid_brush(dc, color) {
            dc.DrawText(w, fmt, &dst, &*brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
    });
}

pub(super) unsafe fn measure_wrapped_height(
    gpu: &GpuRenderer,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_w: f32,
) -> f32 {
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
    with_utf16_buf(text, |w| {
        let Ok(layout) = gpu.dwrite.CreateTextLayout(w, fmt, max_w.max(40.0), 10000.0) else {
            return 40.0;
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if layout.GetMetrics(&mut metrics).is_ok() {
            metrics.height
        } else {
            40.0
        }
    })
}

/// Mirrors a rectangle horizontally inside a container centered at `cx` when `rtl` is true.
#[inline]
pub fn mirror_rect_x(r: D2D_RECT_F, cx: f32, rtl: bool) -> D2D_RECT_F {
    if !rtl {
        return r;
    }
    rect(2.0 * cx - r.right, r.top, 2.0 * cx - r.left, r.bottom)
}

/// Draws single/multi-line text honoring RTL reading direction and mirroring `LEADING`/`TRAILING`
/// alignment when `rtl` is true (leaving `CENTER` unchanged). Always resets reading direction to LTR.
pub unsafe fn draw_text_bi(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    single_line: bool,
    rtl: bool,
) {
    let eff_align = if rtl {
        if align == DWRITE_TEXT_ALIGNMENT_LEADING {
            DWRITE_TEXT_ALIGNMENT_TRAILING
        } else if align == DWRITE_TEXT_ALIGNMENT_TRAILING {
            DWRITE_TEXT_ALIGNMENT_LEADING
        } else {
            align
        }
    } else {
        align
    };
    let _ = fmt.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let _ = fmt.SetTextAlignment(eff_align);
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
    with_utf16_buf(text, |w| {
        if let Some(brush) = solid_brush(dc, color) {
            dc.DrawText(
                w,
                fmt,
                &dst,
                &*brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    });
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

/// Draws user/notification text with automatic per-string Arabic RTL or English LTR direction.
///
/// DirectWrite `DWRITE_TEXT_ALIGNMENT_LEADING` aligns to the right edge when
/// `DWRITE_READING_DIRECTION_RIGHT_TO_LEFT` is active and to the left edge for LTR.
/// Never applies UI localization translation to user-provided notification content.
pub(super) unsafe fn draw_text_content_bidi(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    single_line: bool,
) {
    let rtl = contains_arabic_rtl(text);
    let _ = fmt.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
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
    with_utf16_buf(text, |w| {
        if let Some(brush) = solid_brush(dc, color) {
            dc.DrawText(
                w,
                fmt,
                &dst,
                &*brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    });
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
}

/// Draws a crisp squircle app icon/avatar badge for notification toasts and inbox cards.
pub(super) unsafe fn draw_notif_app_avatar(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app_name: &str,
    is_call: bool,
    brand_rgb: (u8, u8, u8),
    r: D2D_RECT_F,
    alpha: f32,
) {
    let w = (r.right - r.left).max(16.0);
    let h = (r.bottom - r.top).max(16.0);
    let rad = (w.min(h) * 0.32).clamp(6.0, 11.0);
    let (br, bg, bb) = if is_call { (52, 211, 153) } else { brand_rgb };
    fill_rounded(dc, r, rad, rgba(br, bg, bb, 0.22 * alpha));

    let fg = rgba(
        (br as f32 * 0.62 + 255.0 * 0.38).round() as u8,
        (bg as f32 * 0.62 + 255.0 * 0.38).round() as u8,
        (bb as f32 * 0.62 + 255.0 * 0.38).round() as u8,
        0.98 * alpha,
    );
    let cx = (r.left + r.right) * 0.5;
    let cy = (r.top + r.bottom) * 0.5;
    let low = app_name.trim().to_ascii_lowercase();

    if is_call {
        if let Some(pbr) = solid_brush(dc, fg) {
            dc.DrawLine(Vector2::new(cx - 4.5, cy - 4.0), Vector2::new(cx - 2.0, cy - 1.5), &*pbr, 1.8, None);
            dc.DrawLine(Vector2::new(cx - 2.0, cy - 1.5), Vector2::new(cx + 1.5, cy + 2.0), &*pbr, 2.0, None);
            dc.DrawLine(Vector2::new(cx + 1.5, cy + 2.0), Vector2::new(cx + 4.0, cy + 4.5), &*pbr, 1.8, None);
        }
    } else if low.contains("mail") || low.contains("gmail") || low.contains("outlook") {
        let er = rect(cx - 6.0, cy - 4.2, cx + 6.0, cy + 4.2);
        stroke_rounded(dc, er, 1.8, fg, 1.4);
        if let Some(ebr) = solid_brush(dc, fg) {
            dc.DrawLine(Vector2::new(er.left + 1.0, er.top + 1.0), Vector2::new(cx, cy + 0.6), &*ebr, 1.3, None);
            dc.DrawLine(Vector2::new(er.right - 1.0, er.top + 1.0), Vector2::new(cx, cy + 0.6), &*ebr, 1.3, None);
        }
    } else {
        let initial_ch = app_name
            .trim()
            .chars()
            .find(|c| c.is_alphanumeric())
            .unwrap_or('N')
            .to_ascii_uppercase();
        let mut ch_buf = [0u8; 4];
        let initial = initial_ch.encode_utf8(&mut ch_buf);
        let _ = gpu.styles.bold.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
        let _ = gpu.styles.bold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        let _ = gpu.styles.bold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = gpu.styles.bold.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        with_utf16_buf(initial, |w_u16| {
            if let Some(tbr) = solid_brush(dc, fg) {
                dc.DrawText(
                    w_u16,
                    &gpu.styles.bold,
                    &r,
                    &*tbr,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        });
    }
}

/// Ports Android `RemoteScreen.kt` Rec.709 luminance clamping to `[0.0..=1.0]` RGB so dark
/// album covers stay legible and blinding neon/white covers never wash out white text contrast.
pub(super) fn clamp_ambient_rgb_luminance(rgb: [f32; 3]) -> (f32, f32, f32) {
    let r = rgb[0].clamp(0.0, 255.0);
    let g = rgb[1].clamp(0.0, 255.0);
    let b = rgb[2].clamp(0.0, 255.0);
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let boost = if luma < 115.0 {
        (135.0 / luma.max(24.0)).min(2.8)
    } else {
        1.0
    };
    let mut ar = (r * boost + 24.0).clamp(85.0, 255.0);
    let mut ag = (g * boost + 24.0).clamp(85.0, 255.0);
    let mut ab = (b * boost + 24.0).clamp(85.0, 255.0);
    // Upper luminance cap prevents bright white/neon yellow covers from washing out text contrast
    let out_luma = 0.2126 * ar + 0.7152 * ag + 0.0722 * ab;
    if out_luma > 188.0 {
        let s = 188.0 / out_luma.max(1.0);
        ar = (ar * s).clamp(0.0, 255.0);
        ag = (ag * s).clamp(0.0, 255.0);
        ab = (ab * s).clamp(0.0, 255.0);
    }
    (ar / 255.0, ag / 255.0, ab / 255.0)
}

#[cfg(test)]
mod luminance_tests {
    use super::clamp_ambient_rgb_luminance;

    #[test]
    fn ambient_rgb_luminance_clamp_protects_dark_and_bright_covers() {
        // Pitch dark cover gets boosted above 85/255 floor
        let (dr, dg, db) = clamp_ambient_rgb_luminance([8.0, 10.0, 14.0]);
        assert!(dr >= 85.0 / 255.0 - 0.01 && dg >= 85.0 / 255.0 - 0.01 && db >= 85.0 / 255.0 - 0.01);

        // Pure white/neon cover gets capped so resulting Rec.709 luma <= 188/255
        let (wr, wg, wb) = clamp_ambient_rgb_luminance([255.0, 255.0, 255.0]);
        let luma = (0.2126 * wr + 0.7152 * wg + 0.0722 * wb) * 255.0;
        assert!(luma <= 188.5, "bright cover luma too high: {luma}");

        // Vibrant cyan stays cyan without getting muddy
        let (cr, cg, cb) = clamp_ambient_rgb_luminance([56.0, 189.0, 248.0]);
        assert!(cb > cr && cg > cr);
    }
}
