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
    IDWriteFactory, IDWriteTextFormat, IDWriteTypography, DWRITE_FONT_WEIGHT_BOLD, DWRITE_HIT_TEST_METRICS,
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

pub(crate) unsafe fn clear_brush_pool_for_dc(dc: &ID2D1DeviceContext) {
    let dc_key = dc.as_raw() as usize;
    BRUSH_POOL.with(|pool| {
        pool.borrow_mut().retain(|(k, _)| *k != dc_key);
    });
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
    lerp(1.0 + hover * 0.015, 0.96, press.clamp(0.0, 1.0))
}

#[allow(dead_code)]
pub(super) fn button_tactile_scale_bounce(app: &AppState, id: u32, hover: f32, press: f32) -> f32 {
    if app.is_ultra_battery_saver() {
        return 1.0;
    }
    let base = app.control_bounce_scale(id);
    if (base - 1.0).abs() > 0.002 {
        (base + hover * 0.015).clamp(0.955, 1.05)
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


mod backdrops;
mod hit_boxes;
mod text_controls;
mod vectors;
pub use backdrops::*;
pub(in crate::render::ui) use hit_boxes::*;
pub use text_controls::*;
pub(in crate::render::ui) use vectors::*;
pub use vectors::{
    evaluate_visualizer_style, progress_ring_sweep_deg, resolve_notification_app_accent_rgb,
    VisualizerGeometrySummary,
};
pub(crate) use vectors::{draw_page_dock_icon, draw_visualizer_styled};
