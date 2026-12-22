#![allow(unused_imports, dead_code)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND, D2D1_ELLIPSE,
    D2D1_LINE_JOIN_ROUND, D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, IDWriteTypography, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows_numerics::{Matrix3x2, Vector2};

use crate::app::{
    action_control_id, get_tick_ms, AppState, OledScrollId, UiAction, WidgetCardAnim,
    WidgetResizeAxis,
};
use crate::config::{supported_spans, NotchPowerMode, WidgetId, WidgetSlotConfig, WidgetSpan};
use crate::render::geometry::{rgba, rgba_f};
use crate::render::gpu::GpuRenderer;
use crate::util::spring::lerp;
use crate::widgets::audio_power::WindowsPowerPlan;

use super::*;

pub const WIDGET_MIN_META_FONT_PX: f32 = 10.5;
pub const WIDGET_MIN_LABEL_FONT_PX: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WidgetGridSlot {
    pub index: usize,
    pub id: WidgetId,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BentoGridSlot {
    pub index: usize,
    pub id: WidgetId,
    pub span: WidgetSpan,
    pub col: usize,
    pub row: usize,
    pub x: f32,
    pub y_unscrolled: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BentoGridMetrics {
    pub cols: usize,
    pub cell_w: f32,
    pub cell_h: f32,
    pub gap: f32,
    pub total_rows: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetLayoutTier {
    Compact1x1,
    Wide2x1,
    FullWide3x1,
    Tall1x2,
    Large2x2,
    FeatureFull,
}

/// Resolves the responsive layout tier for a widget card from its explicit `WidgetSpan`
/// or, for detached floating rects, from its actual logical `(w, h)` dimensions.
#[must_use]
pub fn resolve_widget_layout_tier(span: Option<WidgetSpan>, w: f32, h: f32) -> WidgetLayoutTier {
    if let Some(sp) = span {
        return match sp {
            WidgetSpan::Small1x1 => WidgetLayoutTier::Compact1x1,
            WidgetSpan::Wide2x1 => WidgetLayoutTier::Wide2x1,
            WidgetSpan::FullWidth3x1 => WidgetLayoutTier::FullWide3x1,
            WidgetSpan::Tall1x2 | WidgetSpan::Tall1x3 => WidgetLayoutTier::Tall1x2,
            WidgetSpan::Large2x2 => WidgetLayoutTier::Large2x2,
            WidgetSpan::WideTall3x2 | WidgetSpan::Wide2x3 | WidgetSpan::FullGrid3x3 => {
                WidgetLayoutTier::FeatureFull
            }
        };
    }
    if w >= 390.0 && h >= 190.0 {
        WidgetLayoutTier::FeatureFull
    } else if w >= 380.0 {
        WidgetLayoutTier::FullWide3x1
    } else if w >= 250.0 && h >= 175.0 {
        WidgetLayoutTier::Large2x2
    } else if w >= 250.0 {
        WidgetLayoutTier::Wide2x1
    } else if h >= 175.0 {
        WidgetLayoutTier::Tall1x2
    } else {
        WidgetLayoutTier::Compact1x1
    }
}

#[derive(Clone, Copy)]
pub struct WidgetFonts<'a> {
    pub meta: &'a IDWriteTextFormat,  // >= 10.5px
    pub label: &'a IDWriteTextFormat, // >= 12.0px
    pub bold: &'a IDWriteTextFormat,  // >= 12.0px semi-bold
    pub title: &'a IDWriteTextFormat, // >= 14.5px semi-bold/bold
    pub hero: &'a IDWriteTextFormat,  // >= 22.0px bold
}

impl<'a> WidgetFonts<'a> {
    #[inline]
    pub fn from_gpu(gpu: &'a GpuRenderer) -> Self {
        Self {
            meta: &gpu.styles.small,
            label: &gpu.styles.body,
            bold: &gpu.styles.bold,
            title: &gpu.styles.title,
            hero: &gpu.styles.hero,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WidgetCardSnapshot {
    pub accent_rgb: (f32, f32, f32),
    pub local_weather: Option<crate::widgets::hud_monitors::LocalWeatherSnapshot>,
    pub prayer_city: String,
    pub clock_12h_format: bool,
    pub system_vitals: crate::widgets::hud_monitors::SystemVitals,
    pub system_stats: Option<(u32, u16, u16)>,
    pub mic_muted: bool,
    pub deep_focus_active: bool,
    pub windows_power_plan: WindowsPowerPlan,
    pub effective_power_mode: NotchPowerMode,
    pub bt_battery_devices: Vec<crate::widgets::hud_monitors::BtDeviceBattery>,
    pub dev_agent_status: crate::widgets::process_monitor::DevAgentStatusSnapshot,
    pub app_session_start_ms: u64,
    pub dev_status_custom_note: String,
    pub dev_status_file_path: String,
    pub notes_doc: crate::widgets::phone_drop::notes::NotesDocument,
    pub exclude_from_capture: bool,
}

impl WidgetCardSnapshot {
    #[must_use]
    pub fn from_app(app: &AppState) -> Self {
        let stats = app.system_stats.map(|st| {
            let ram_mb = (if app.tele_ram_anim > 0.5 {
                app.tele_ram_anim.round() as u32
            } else {
                st.ram_mb
            })
            .max(1);
            (ram_mb, st.cpu_tenths, st.proc_gpu_tenths)
        });
        Self {
            accent_rgb: harmonized_accent(app),
            local_weather: app.local_weather.clone(),
            prayer_city: app.config.prayer.city.clone(),
            clock_12h_format: app.config.clock_12h_format,
            system_vitals: app.system_vitals,
            system_stats: stats,
            mic_muted: app.privacy.mic_muted,
            deep_focus_active: app.deep_focus_active,
            windows_power_plan: app.windows_power_plan,
            effective_power_mode: app.effective_power_mode(),
            bt_battery_devices: app.bt_battery_devices.clone(),
            dev_agent_status: app.dev_agent_status.clone(),
            app_session_start_ms: app.app_session_start_ms,
            dev_status_custom_note: app.config.dev_status_custom_note.clone(),
            dev_status_file_path: app.config.dev_status_file_path.clone(),
            notes_doc: app.notes_doc.clone(),
            exclude_from_capture: app.config.exclude_from_capture,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FloatingWidgetHit {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub action: UiAction,
}

/// Returns enabled, non-detached widget IDs in user grid order.
/// `ConnectedDevicesBattery` is strictly omitted unless at least 1 BT device with
/// readable battery percentage is connected (never leaves empty placeholder cards).
#[must_use]
pub fn visible_docked_widgets(
    widgets: &[WidgetSlotConfig],
    bt_battery_count: usize,
) -> Vec<WidgetId> {
    widgets
        .iter()
        .filter(|w| w.enabled && !w.detached)
        .filter(|w| w.id != WidgetId::ConnectedDevicesBattery || bt_battery_count > 0)
        .map(|w| w.id)
        .collect()
}

/// Returns enabled, non-detached `(WidgetId, WidgetSpan)` pairs in user grid order.
#[must_use]
pub fn visible_docked_widget_items(
    widgets: &[WidgetSlotConfig],
    bt_battery_count: usize,
) -> Vec<(WidgetId, WidgetSpan)> {
    widgets
        .iter()
        .filter(|w| w.enabled && !w.detached)
        .filter(|w| w.id != WidgetId::ConnectedDevicesBattery || bt_battery_count > 0)
        .map(|w| (w.id, w.effective_span()))
        .collect()
}

/// Structured Bento column count matching visible card count with zero mid-row gaps.
#[must_use]
pub const fn snap_grid_columns_for_count(count: usize) -> usize {
    if count <= 1 {
        1
    } else if count <= 4 {
        2
    } else {
        3
    }
}

/// Formats primary temperature, unit badge, and secondary condition text cleanly without orphaned `"· C"` units.
#[must_use]
pub fn format_weather_card_texts(
    temp_c: f32,
    condition_label: &str,
    use_fahrenheit: bool,
) -> (String, String, String) {
    let val = if use_fahrenheit {
        temp_c * 9.0 / 5.0 + 32.0
    } else {
        temp_c
    };
    let primary = format!("{val:.0}°");
    let unit = if use_fahrenheit {
        "°F".to_string()
    } else {
        "°C".to_string()
    };
    let condition = condition_label.trim().to_string();
    (primary, unit, condition)
}

/// Legacy uniform Snap-Grid helper retained for backward-compatible layout checks.
#[must_use]
pub fn compute_widget_grid_slots(
    visible: &[WidgetId],
    gx: f32,
    gy: f32,
    gw: f32,
    view_h: f32,
    scroll: f32,
) -> (Vec<WidgetGridSlot>, f32) {
    if visible.is_empty() {
        return (Vec::new(), 0.0);
    }
    let cols = snap_grid_columns_for_count(visible.len());
    let gap = 8.0_f32;
    let rows_total = visible.len().div_ceil(cols);
    let visible_rows: usize = if rows_total <= 1 { 1 } else { 2 };
    let tile_h = ((view_h - gap * (visible_rows.saturating_sub(1) as f32)) / visible_rows as f32)
        .clamp(82.0, 152.0);
    let total_h = rows_total as f32 * tile_h + (rows_total.saturating_sub(1) as f32) * gap;
    let max_scroll = (total_h - view_h).max(0.0);
    let clamped_scroll = scroll.clamp(0.0, max_scroll);

    let mut slots = Vec::with_capacity(visible.len());
    for (idx, &id) in visible.iter().enumerate() {
        let row = idx / cols;
        let col = idx % cols;
        let row_start = row * cols;
        let row_items = (visible.len() - row_start).min(cols).max(1);
        let row_tile_w =
            ((gw - gap * (row_items.saturating_sub(1) as f32)) / row_items as f32).max(112.0);
        let sx = gx + col as f32 * (row_tile_w + gap);
        let sy = gy + row as f32 * (tile_h + gap) - clamped_scroll;
        slots.push(WidgetGridSlot {
            index: idx,
            id,
            x: sx,
            y: sy,
            w: row_tile_w,
            h: tile_h,
        });
    }
    (slots, max_scroll)
}

/// Computes span-aware Bento grid slots inside `(gx, gy, gw, view_h)` for `items`.
/// Strictly preserves each widget's configured `WidgetSpan` (zero arbitrary stretching
/// across empty columns when a sibling widget is detached or hidden).
#[must_use]
pub fn compute_bento_grid_layout(
    items: &[(WidgetId, WidgetSpan)],
    gx: f32,
    gy: f32,
    gw: f32,
    view_h: f32,
    scroll: f32,
) -> (Vec<BentoGridSlot>, f32, BentoGridMetrics) {
    let cols: usize = if gw >= 360.0 { 3 } else { 2 };
    let gap = 8.0_f32;
    let cell_w = ((gw - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(110.0);
    let cell_h = ((view_h - gap) * 0.5).clamp(90.0, 146.0);

    if items.is_empty() {
        return (
            Vec::new(),
            0.0,
            BentoGridMetrics {
                cols,
                cell_w,
                cell_h,
                gap,
                total_rows: 0,
            },
        );
    }

    let mut grid: Vec<Vec<bool>> = Vec::with_capacity(8);
    let ensure_rows = |g: &mut Vec<Vec<bool>>, needed: usize, c: usize| {
        while g.len() < needed {
            g.push(vec![false; c]);
        }
    };

    let mut placed: Vec<(usize, WidgetId, WidgetSpan, usize, usize, usize, usize)> =
        Vec::with_capacity(items.len());
    let mut max_row_used: usize = 0;

    for (idx, &(id, span)) in items.iter().enumerate() {
        let c_span = span.cols().min(cols).max(1);
        let r_span = span.rows().max(1);
        let mut found = None;
        let mut r = 0_usize;
        while found.is_none() {
            ensure_rows(&mut grid, r + r_span, cols);
            for c in 0..=cols - c_span {
                let mut free = true;
                for rr in r..r + r_span {
                    for cc in c..c + c_span {
                        if grid[rr][cc] {
                            free = false;
                            break;
                        }
                    }
                    if !free {
                        break;
                    }
                }
                if free {
                    found = Some((r, c));
                    break;
                }
            }
            if found.is_none() {
                r += 1;
            }
        }
        let (pr, pc) = found.unwrap();
        for rr in pr..pr + r_span {
            for cc in pc..pc + c_span {
                grid[rr][cc] = true;
            }
        }
        max_row_used = max_row_used.max(pr + r_span);
        placed.push((idx, id, span, pc, pr, c_span, r_span));
    }

    let total_h =
        max_row_used as f32 * cell_h + (max_row_used.saturating_sub(1) as f32) * gap;
    let max_scroll = (total_h - view_h).max(0.0);
    let clamped_scroll = scroll.clamp(0.0, max_scroll);

    let mut slots = Vec::with_capacity(placed.len());
    for (index, id, span, col, row, c_span, r_span) in placed {
        let sx = gx + col as f32 * (cell_w + gap);
        let sy_unscrolled = gy + row as f32 * (cell_h + gap);
        let sy = sy_unscrolled - clamped_scroll;
        let sw = c_span as f32 * cell_w + (c_span.saturating_sub(1) as f32) * gap;
        let sh = r_span as f32 * cell_h + (r_span.saturating_sub(1) as f32) * gap;
        slots.push(BentoGridSlot {
            index,
            id,
            span,
            col,
            row,
            x: sx,
            y_unscrolled: sy_unscrolled,
            y: sy,
            w: sw,
            h: sh,
        });
    }

    (
        slots,
        max_scroll,
        BentoGridMetrics {
            cols,
            cell_w,
            cell_h,
            gap,
            total_rows: max_row_used,
        },
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResizeGridTarget {
    pub col: usize,
    pub row: usize,
    pub span: WidgetSpan,
}

#[inline]
fn snap_resize_cell_delta(delta_px: f32, step_px: f32) -> isize {
    let step = step_px.max(36.0);
    if delta_px >= 0.0 {
        ((delta_px + step * 0.62) / step).floor() as isize
    } else {
        -((-delta_px + step * 0.62) / step).floor() as isize
    }
}

/// Computes target `(col, row, span)` for any of the 8 Edit Mode resize directions.
/// Pulling `Top` shifts anchor row upward cleanly; pulling `Left` shifts anchor column leftward cleanly;
/// boundary drags clamp smoothly without jitter and reach full `grid_cols × max_rows` (`3×3`).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_8dir_resize_target(
    axis: WidgetResizeAxis,
    orig_col: usize,
    orig_row: usize,
    orig_span: WidgetSpan,
    dx_dip: f32,
    dy_dip: f32,
    cell_w: f32,
    cell_h: f32,
    gap: f32,
    grid_cols: usize,
    max_rows: usize,
) -> ResizeGridTarget {
    let cols_avail = grid_cols.clamp(1, 3);
    let rows_avail = max_rows.clamp(1, 3);
    let orig_c0 = orig_col.min(cols_avail.saturating_sub(1));
    let orig_c_span = orig_span.cols().min(cols_avail - orig_c0).max(1);
    let orig_c1 = orig_c0 + orig_c_span;
    let orig_r0 = orig_row;
    let orig_r_span = orig_span.rows().min(rows_avail).max(1);
    let orig_r1 = orig_r0 + orig_r_span;

    let step_x = (cell_w + gap).max(48.0);
    let step_y = (cell_h + gap).max(42.0);
    let d_cols = snap_resize_cell_delta(dx_dip, step_x);
    let d_rows = snap_resize_cell_delta(dy_dip, step_y);

    let (new_c0, new_c1) = match axis {
        WidgetResizeAxis::Right | WidgetResizeAxis::TopRight | WidgetResizeAxis::BottomRight => {
            if orig_c1 >= cols_avail && d_cols > 0 {
                let shifted_c0 = (orig_c0 as isize - d_cols).clamp(0, orig_c0 as isize) as usize;
                (shifted_c0, cols_avail)
            } else {
                let c1 = (orig_c1 as isize + d_cols)
                    .clamp((orig_c0 + 1) as isize, cols_avail as isize) as usize;
                (orig_c0, c1)
            }
        }
        WidgetResizeAxis::Left | WidgetResizeAxis::TopLeft | WidgetResizeAxis::BottomLeft => {
            let min_c0 = orig_c1.saturating_sub(cols_avail) as isize;
            let c0 = (orig_c0 as isize + d_cols).clamp(min_c0, (orig_c1 - 1) as isize) as usize;
            (c0, orig_c1)
        }
        WidgetResizeAxis::Top | WidgetResizeAxis::Bottom => (orig_c0, orig_c1),
    };

    let (new_r0, new_r1) = match axis {
        WidgetResizeAxis::Bottom
        | WidgetResizeAxis::BottomLeft
        | WidgetResizeAxis::BottomRight => {
            let r1 = (orig_r1 as isize + d_rows)
                .clamp((orig_r0 + 1) as isize, (orig_r0 + rows_avail) as isize)
                as usize;
            (orig_r0, r1)
        }
        WidgetResizeAxis::Top | WidgetResizeAxis::TopLeft | WidgetResizeAxis::TopRight => {
            let min_r0 = orig_r1.saturating_sub(rows_avail) as isize;
            let r0 = (orig_r0 as isize + d_rows).clamp(min_r0, (orig_r1 - 1) as isize) as usize;
            (r0, orig_r1)
        }
        WidgetResizeAxis::Left | WidgetResizeAxis::Right => (orig_r0, orig_r1),
    };

    let want_cols = new_c1.saturating_sub(new_c0).clamp(1, cols_avail);
    let want_rows = new_r1.saturating_sub(new_r0).clamp(1, rows_avail);
    ResizeGridTarget {
        col: new_c0,
        row: new_r0,
        span: WidgetSpan::from_cols_rows(want_cols, want_rows),
    }
}

/// Applies `target` (`span` + anchor `(col, row)`) onto `cfg` starting from `orig_order`,
/// ordering `id` into the docked sequence that places it nearest `(target.row, target.col)`.
pub fn apply_widget_resize_anchor(
    cfg: &mut crate::config::AppConfig,
    bt_battery_count: usize,
    orig_order: &[WidgetId; 8],
    id: WidgetId,
    target: ResizeGridTarget,
    grid_cols: usize,
) {
    cfg.normalize_widgets();
    let mut restored: Vec<WidgetSlotConfig> = Vec::with_capacity(8);
    for &oid in orig_order {
        restored.push(cfg.widget_slot(oid));
    }
    for &aid in &WidgetId::ALL {
        if !restored.iter().any(|w| w.id == aid) {
            restored.push(cfg.widget_slot(aid));
        }
    }
    cfg.widgets = restored;
    cfg.widget_slot_mut(id).span = Some(target.span);

    let visible = visible_docked_widget_items(&cfg.widgets, bt_battery_count);
    let Some(orig_vis_idx) = visible.iter().position(|&(vid, _)| vid == id) else {
        return;
    };
    let gw = if grid_cols >= 3 { 480.0 } else { 320.0 };
    let others: Vec<(WidgetId, WidgetSpan)> =
        visible.iter().copied().filter(|&(vid, _)| vid != id).collect();

    let mut best_vis_idx = orig_vis_idx;
    let mut best_score = (usize::MAX, usize::MAX);
    for cand_idx in 0..=others.len() {
        let mut cand_items = others.clone();
        cand_items.insert(cand_idx, (id, target.span));
        let (slots, _, _) = compute_bento_grid_layout(&cand_items, 0.0, 0.0, gw, 320.0, 0.0);
        if let Some(s) = slots.iter().find(|s| s.id == id) {
            let dr = s.row.abs_diff(target.row);
            let dc = s.col.abs_diff(target.col);
            let dist = dr * 12 + dc * 4;
            let shift = cand_idx.abs_diff(orig_vis_idx);
            let score = (dist, shift);
            if score < best_score {
                best_score = score;
                best_vis_idx = cand_idx;
            }
        }
    }

    if best_vis_idx != orig_vis_idx {
        if let Some(target_pos_id) = others.get(best_vis_idx).map(|&(vid, _)| vid) {
            cfg.move_widget_slot_before(id, target_pos_id);
        } else if let Some(&(last_id, _)) = others.last() {
            cfg.move_widget_slot_before(id, last_id);
            cfg.swap_widget_slots(id, last_id);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SystemVitalsVisualMode {
    HorizontalBars {
        cols: usize,
        row_h: f32,
    },
    CircularRings {
        cols: usize,
        rows: usize,
        ring_r: f32,
        inner_clear_diameter: f32,
        max_text_w: f32,
        use_label_font: bool,
    },
}

/// Guarantees percentage text inside System Vitals rings NEVER collides with ring strokes
/// by strictly requiring `ring_r >= 22.0` (`diameter >= 44px`) and
/// `inner_clear_diameter >= max_text_w + 8.0`, falling back cleanly to `HorizontalBars`.
#[must_use]
pub fn compute_system_vitals_layout(
    tier: WidgetLayoutTier,
    body_w: f32,
    body_h: f32,
) -> SystemVitalsVisualMode {
    let fits_rings = |cols: usize, rows: usize, use_label_font: bool| -> Option<SystemVitalsVisualMode> {
        let max_text_w = if use_label_font { 32.0 } else { 26.5 };
        let cell_w = body_w / cols as f32;
        let cell_h = body_h / rows as f32;
        let ring_r_w = (cell_w - 14.0) * 0.5;
        let ring_r_h = (cell_h - 24.0) * 0.5;
        let ring_r = ring_r_w.min(ring_r_h).clamp(0.0, 30.0);
        let inner_clear = ring_r * 2.0 - 6.4;
        if ring_r >= 22.0 && inner_clear >= max_text_w + 8.0 {
            Some(SystemVitalsVisualMode::CircularRings {
                cols,
                rows,
                ring_r,
                inner_clear_diameter: inner_clear,
                max_text_w,
                use_label_font,
            })
        } else {
            None
        }
    };

    match tier {
        WidgetLayoutTier::Compact1x1 => SystemVitalsVisualMode::HorizontalBars {
            cols: 1,
            row_h: ((body_h - 2.0) / 4.0).clamp(11.0, 22.0),
        },
        WidgetLayoutTier::Wide2x1 | WidgetLayoutTier::FullWide3x1 => {
            if let Some(m) = fits_rings(4, 1, false) {
                m
            } else {
                SystemVitalsVisualMode::HorizontalBars {
                    cols: 2,
                    row_h: ((body_h - 6.0) * 0.5).clamp(20.0, 40.0),
                }
            }
        }
        WidgetLayoutTier::Tall1x2 => {
            if let Some(m) = fits_rings(2, 2, true).or_else(|| fits_rings(2, 2, false)) {
                m
            } else {
                SystemVitalsVisualMode::HorizontalBars {
                    cols: 1,
                    row_h: ((body_h - 8.0) / 4.0).clamp(18.0, 36.0),
                }
            }
        }
        WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull => {
            if let Some(m) = fits_rings(4, 1, true)
                .or_else(|| fits_rings(2, 2, true))
                .or_else(|| fits_rings(2, 2, false))
            {
                m
            } else {
                SystemVitalsVisualMode::HorizontalBars {
                    cols: if body_w >= 230.0 { 2 } else { 1 },
                    row_h: ((body_h - 8.0) * 0.25).clamp(18.0, 38.0),
                }
            }
        }
    }
}

pub(in crate::render::ui) unsafe fn draw_vital_ring(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    r: f32,
    frac: f32,
    track_col: D2D1_COLOR_F,
    arc_col: D2D1_COLOR_F,
) {
    let factory = dc.GetFactory();
    let track_ell = D2D1_ELLIPSE {
        point: Vector2::new(cx, cy),
        radiusX: r,
        radiusY: r,
    };
    if let Some(br) = solid_brush(dc, track_col) {
        dc.DrawEllipse(&track_ell, &*br, 3.0, None);
    }
    let f = frac.clamp(0.0, 1.0);
    if f <= 0.01 {
        return;
    }
    if f >= 0.995 {
        if let Some(br) = solid_brush(dc, arc_col) {
            dc.DrawEllipse(&track_ell, &*br, 3.0, None);
        }
        return;
    }
    let Ok(f_ok) = factory else { return };
    let Ok(geo) = f_ok.CreatePathGeometry() else { return };
    let Ok(sink) = geo.Open() else { return };
    let start_ang = -std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::TAU * f;
    let end_ang = start_ang + sweep;
    let p0 = Vector2::new(cx + start_ang.cos() * r, cy + start_ang.sin() * r);
    let p1 = Vector2::new(cx + end_ang.cos() * r, cy + end_ang.sin() * r);
    sink.BeginFigure(
        p0,
        windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW,
    );
    sink.AddArc(&D2D1_ARC_SEGMENT {
        point: p1,
        size: D2D_SIZE_F {
            width: r,
            height: r,
        },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: if f > 0.5 {
            D2D1_ARC_SIZE_LARGE
        } else {
            D2D1_ARC_SIZE_SMALL
        },
    });
    sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN);
    let _ = sink.Close();
    let style_props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        ..Default::default()
    };
    let stroke_style = f_ok.CreateStrokeStyle(&style_props, None).ok();
    if let Some(br) = solid_brush(dc, arc_col) {
        dc.DrawGeometry(&geo, &*br, 3.0, stroke_style.as_ref());
    }
}

unsafe fn draw_popout_glyph(dc: &ID2D1DeviceContext, cx: f32, cy: f32, col: D2D1_COLOR_F) {
    if let Some(br) = solid_brush(dc, col) {
        dc.DrawLine(Vector2::new(cx - 4.0, cy - 3.5), Vector2::new(cx - 1.0, cy - 3.5), &*br, 1.25, None);
        dc.DrawLine(Vector2::new(cx - 4.0, cy - 3.5), Vector2::new(cx - 4.0, cy + 4.0), &*br, 1.25, None);
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 4.0), Vector2::new(cx + 3.5, cy + 4.0), &*br, 1.25, None);
        dc.DrawLine(Vector2::new(cx + 3.5, cy + 4.0), Vector2::new(cx + 3.5, cy + 1.0), &*br, 1.25, None);

        dc.DrawLine(Vector2::new(cx - 0.5, cy + 0.5), Vector2::new(cx + 4.2, cy - 4.2), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 1.2, cy - 4.2), Vector2::new(cx + 4.2, cy - 4.2), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 4.2, cy - 4.2), Vector2::new(cx + 4.2, cy - 1.2), &*br, 1.35, None);
    }
}

pub(crate) unsafe fn draw_dock_in_glyph(dc: &ID2D1DeviceContext, cx: f32, cy: f32, col: D2D1_COLOR_F) {
    if let Some(br) = solid_brush(dc, col) {
        fill_rounded(dc, rect(cx - 5.0, cy - 4.2, cx + 5.0, cy - 2.2), 1.0, col);
        dc.DrawLine(Vector2::new(cx, cy + 4.2), Vector2::new(cx, cy - 0.2), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 2.8, cy + 1.8), Vector2::new(cx, cy - 0.8), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 2.8, cy + 1.8), Vector2::new(cx, cy - 0.8), &*br, 1.35, None);
    }
}

pub(crate) unsafe fn draw_pin_tiny_glyph(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    active: bool,
    col: D2D1_COLOR_F,
) {
    if active {
        fill_rounded(dc, rect(cx - 3.2, cy - 3.2, cx + 3.2, cy + 3.2), 3.2, col);
    } else if let Some(br) = solid_brush(dc, col) {
        dc.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 3.0,
                radiusY: 3.0,
            },
            &*br,
            1.25,
            None,
        );
    }
}

unsafe fn draw_pencil_tiny_glyph(dc: &ID2D1DeviceContext, cx: f32, cy: f32, col: D2D1_COLOR_F) {
    if let Some(br) = solid_brush(dc, col) {
        dc.DrawLine(Vector2::new(cx - 3.6, cy + 3.6), Vector2::new(cx + 2.8, cy - 2.8), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 1.4, cy - 4.0), Vector2::new(cx + 4.0, cy - 1.4), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 4.0), Vector2::new(cx - 1.6, cy + 3.8), &*br, 1.2, None);
    }
}

unsafe fn draw_weather_glyph(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    label: &str,
    fade: f32,
) {
    let low = label.to_ascii_lowercase();
    let is_rain = low.contains("rain") || low.contains("drizzle") || low.contains("shower") || low.contains("storm");
    let is_cloud = low.contains("cloud") || low.contains("overcast") || low.contains("fog") || is_rain;
    let is_clear = low.contains("clear") || low.contains("sun");

    if is_clear || low.contains("partly") {
        let sx = if low.contains("partly") { cx - 3.0 } else { cx };
        let sy = if low.contains("partly") { cy - 2.2 } else { cy };
        let sun_col = rgba(251, 191, 36, 0.96 * fade);
        if let Some(br) = solid_brush(dc, sun_col) {
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(sx, sy),
                    radiusX: if low.contains("partly") { 4.2 } else { 5.0 },
                    radiusY: if low.contains("partly") { 4.2 } else { 5.0 },
                },
                &*br,
            );
            if is_clear && !low.contains("partly") {
                for i in 0..8 {
                    let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
                    let x0 = sx + ang.cos() * 6.8;
                    let y0 = sy + ang.sin() * 6.8;
                    let x1 = sx + ang.cos() * 8.6;
                    let y1 = sy + ang.sin() * 8.6;
                    dc.DrawLine(Vector2::new(x0, y0), Vector2::new(x1, y1), &*br, 1.3, None);
                }
            }
        }
    }
    if is_cloud {
        let cloud_col = rgba(226, 232, 240, 0.94 * fade);
        fill_rounded(dc, rect(cx - 7.5, cy - 1.0, cx + 7.5, cy + 5.0), 3.0, cloud_col);
        if let Some(br) = solid_brush(dc, cloud_col) {
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx - 2.0, cy - 1.5),
                    radiusX: 4.2,
                    radiusY: 4.2,
                },
                &*br,
            );
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx + 3.0, cy - 0.3),
                    radiusX: 3.3,
                    radiusY: 3.3,
                },
                &*br,
            );
        }
    }
    if is_rain {
        if let Some(br) = solid_brush(dc, rgba(96, 165, 250, 0.95 * fade)) {
            for dx in [-3.5_f32, 0.5, 4.5] {
                dc.DrawLine(
                    Vector2::new(cx + dx, cy + 6.4),
                    Vector2::new(cx + dx - 1.2, cy + 9.2),
                    &*br,
                    1.35,
                    None,
                );
            }
        }
    }
}

unsafe fn draw_day_night_glyph(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    is_daytime: bool,
    fade: f32,
) {
    if is_daytime {
        if let Some(br) = solid_brush(dc, rgba(251, 191, 36, 0.94 * fade)) {
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy),
                    radiusX: 3.8,
                    radiusY: 3.8,
                },
                &*br,
            );
        }
    } else if let (Some(mbr), Some(bbr)) = (
        solid_brush(dc, rgba(147, 197, 253, 0.94 * fade)),
        solid_brush(dc, rgba(18, 18, 20, 0.98 * fade)),
    ) {
        dc.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: 4.8,
                radiusY: 4.8,
            },
            &*mbr,
        );
        dc.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx + 2.1, cy - 1.2),
                radiusX: 3.9,
                radiusY: 3.9,
            },
            &*bbr,
        );
    }
}

unsafe fn draw_quick_action_glyph(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    kind: usize,
    active: bool,
    col: D2D1_COLOR_F,
    fade: f32,
) {
    let Some(br) = solid_brush(dc, col) else { return };
    match kind {
        0 => {
            // Mic
            fill_rounded(dc, rect(cx - 2.3, cy - 5.8, cx + 2.3, cy + 0.8), 2.3, col);
            dc.DrawLine(Vector2::new(cx - 4.2, cy - 0.5), Vector2::new(cx - 4.2, cy + 1.8), &*br, 1.35, None);
            dc.DrawLine(Vector2::new(cx - 4.2, cy + 1.8), Vector2::new(cx + 4.2, cy + 1.8), &*br, 1.35, None);
            dc.DrawLine(Vector2::new(cx + 4.2, cy - 0.5), Vector2::new(cx + 4.2, cy + 1.8), &*br, 1.35, None);
            dc.DrawLine(Vector2::new(cx, cy + 1.8), Vector2::new(cx, cy + 5.2), &*br, 1.35, None);
            if active {
                if let Some(sbr) = solid_brush(dc, rgba(245, 158, 11, 0.96 * fade)) {
                    dc.DrawLine(Vector2::new(cx - 5.2, cy + 5.2), Vector2::new(cx + 5.2, cy - 5.2), &*sbr, 1.6, None);
                }
            }
        }
        1 => {
            // Lock PC
            let body = rect(cx - 4.8, cy - 1.0, cx + 4.8, cy + 5.4);
            fill_rounded(dc, body, 2.2, col);
            dc.DrawLine(Vector2::new(cx - 2.8, cy - 1.0), Vector2::new(cx - 2.8, cy - 4.4), &*br, 1.4, None);
            dc.DrawLine(Vector2::new(cx - 2.8, cy - 4.4), Vector2::new(cx + 2.8, cy - 4.4), &*br, 1.4, None);
            dc.DrawLine(Vector2::new(cx + 2.8, cy - 4.4), Vector2::new(cx + 2.8, cy - 1.0), &*br, 1.4, None);
        }
        2 => {
            // DND Crescent Moon
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx, cy),
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                &*br,
            );
            let cut_col = if active {
                rgba(48, 38, 72, 0.98 * fade)
            } else {
                rgba(26, 26, 29, 0.98 * fade)
            };
            if let Some(cbr) = solid_brush(dc, cut_col) {
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2::new(cx + 2.4, cy - 1.6),
                        radiusX: 4.1,
                        radiusY: 4.1,
                    },
                    &*cbr,
                );
            }
        }
        _ => {
            // Bluetooth rune
            dc.DrawLine(Vector2::new(cx, cy - 5.6), Vector2::new(cx, cy + 5.6), &*br, 1.35, None);
            dc.DrawLine(Vector2::new(cx, cy - 5.6), Vector2::new(cx + 3.8, cy - 2.2), &*br, 1.35, None);
            dc.DrawLine(Vector2::new(cx + 3.8, cy - 2.2), Vector2::new(cx - 3.6, cy + 2.6), &*br, 1.35, None);
            dc.DrawLine(Vector2::new(cx, cy + 5.6), Vector2::new(cx + 3.8, cy + 2.2), &*br, 1.35, None);
            dc.DrawLine(Vector2::new(cx + 3.8, cy + 2.2), Vector2::new(cx - 3.6, cy - 2.6), &*br, 1.35, None);
        }
    }
}

#[inline]
unsafe fn draw_tnum_or_aligned(
    dc: &ID2D1DeviceContext,
    tnum_ctx: Option<(&IDWriteFactory, Option<&IDWriteTypography>)>,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    col: D2D1_COLOR_F,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
) {
    if let Some((dw, tn)) = tnum_ctx {
        draw_text_tabular_raw(dw, tn, dc, fmt, text, dst, col, align, true);
    } else {
        draw_text_aligned(dc, fmt, text, dst, col, align, true);
    }
}

/// Core pure-OLED Bento widget renderer shared by the Notch Widgets tab and Floating Desktop Widgets.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn draw_widget_card_core(
    dc: &ID2D1DeviceContext,
    fonts: WidgetFonts<'_>,
    snap: &WidgetCardSnapshot,
    id: WidgetId,
    span_opt: Option<WidgetSpan>,
    card_r: D2D_RECT_F,
    fade: f32,
    is_hovered: bool,
    floating_mode: bool,
    float_mode_t: f32,
    edit_mode_t: f32,
    tnum_ctx: Option<(&IDWriteFactory, Option<&IDWriteTypography>)>,
) -> Vec<FloatingWidgetHit> {
    let mut hits = Vec::new();
    let tw = (card_r.right - card_r.left).max(110.0);
    let th = (card_r.bottom - card_r.top).max(74.0);
    let tier = resolve_widget_layout_tier(span_opt, tw, th);
    let is_editing = edit_mode_t > 0.45;
    let show_popout_badge = !floating_mode && float_mode_t > 0.03;
    let (acc_r, acc_g, acc_b) = snap.accent_rgb;

    let card_bg = if is_hovered && !is_editing {
        rgba(22, 22, 25, 0.98 * fade)
    } else {
        rgba(18, 18, 20, 0.96 * fade)
    };
    fill_rounded(dc, card_r, 15.0, card_bg);

    // Fallback card-body NoOp hit target so clicking blank areas shows Arrow and never logs misses.
    hits.push(FloatingWidgetHit {
        x: card_r.left,
        y: card_r.top,
        w: tw,
        h: th,
        action: UiAction::NoOp,
    });

    let pad_x = 12.0_f32;
    let hdr_top = card_r.top + 7.0;
    let hdr_bot = card_r.top + 22.0;
    let body_top = card_r.top + 24.0;
    let body_bot = card_r.bottom - 8.0;
    let header_right_reserve = if show_popout_badge || edit_mode_t > 0.15 {
        36.0
    } else if id == WidgetId::Clock {
        28.0
    } else {
        12.0
    };
    let header_title = match tier {
        WidgetLayoutTier::Compact1x1 | WidgetLayoutTier::Tall1x2 => id.short_label(),
        WidgetLayoutTier::Wide2x1
        | WidgetLayoutTier::FullWide3x1
        | WidgetLayoutTier::Large2x2
        | WidgetLayoutTier::FeatureFull => id.label(),
    };
    if !floating_mode || id != WidgetId::Clock {
        draw_text_aligned(
            dc,
            fonts.meta,
            header_title,
            rect(card_r.left + pad_x, hdr_top, card_r.right - header_right_reserve, hdr_bot),
            rgba(255, 255, 255, 0.58 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
    }

    match id {
        WidgetId::Weather => {
            let city_lbl = if snap.prayer_city.trim().is_empty() {
                "Auto Location".to_string()
            } else {
                snap.prayer_city.clone()
            };
            if let Some(w_snap) = &snap.local_weather {
                let (w_disp, w_unit, w_cond) =
                    format_weather_card_texts(w_snap.temp_c, &w_snap.label, false);
                match tier {
                    WidgetLayoutTier::Compact1x1 => {
                        draw_weather_glyph(dc, card_r.right - 22.0, body_top + 13.0, &w_cond, fade);
                        let temp_r = rect(card_r.left + pad_x, body_top - 2.0, card_r.right - 40.0, body_top + 28.0);
                        draw_tnum_or_aligned(dc, tnum_ctx, fonts.hero, &w_disp, temp_r, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            &w_cond,
                            rect(card_r.left + pad_x, body_top + 28.0, card_r.right - pad_x, body_bot - 16.0),
                            rgba(147, 197, 253, 0.94 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                        draw_text_aligned(
                            dc,
                            fonts.meta,
                            &format!("{city_lbl} · {w_unit}"),
                            rect(card_r.left + pad_x, body_bot - 14.0, card_r.right - pad_x, card_r.bottom - 5.0),
                            rgba(255, 255, 255, 0.56 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                    }
                    WidgetLayoutTier::Wide2x1 | WidgetLayoutTier::FullWide3x1 => {
                        let split_x = card_r.left + tw * if tier == WidgetLayoutTier::FullWide3x1 { 0.36 } else { 0.48 };
                        draw_weather_glyph(dc, card_r.left + pad_x + 12.0, body_top + 16.0, &w_cond, fade);
                        draw_tnum_or_aligned(
                            dc,
                            tnum_ctx,
                            fonts.hero,
                            &w_disp,
                            rect(card_r.left + pad_x + 30.0, body_top, split_x - 24.0, body_top + 30.0),
                            rgba(255, 255, 255, 0.98 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                        );
                        draw_text_aligned(
                            dc,
                            fonts.meta,
                            &w_unit,
                            rect(split_x - 26.0, body_top + 5.0, split_x, body_top + 21.0),
                            rgba(147, 197, 253, 0.80 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                        if tier == WidgetLayoutTier::FullWide3x1 {
                            let info_r = rect(split_x + 6.0, body_top + 2.0, card_r.right - 96.0, body_bot - 2.0);
                            fill_rounded(dc, info_r, 9.0, rgba(24, 24, 28, 0.92 * fade));
                            draw_text_aligned(
                                dc,
                                fonts.bold,
                                &w_cond,
                                rect(info_r.left + 10.0, info_r.top + 4.0, info_r.right - 10.0, info_r.top + 22.0),
                                rgba(147, 197, 253, 0.96 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            draw_text_aligned(
                                dc,
                                fonts.meta,
                                &format!("{city_lbl} · Live Open-Meteo"),
                                rect(info_r.left + 10.0, info_r.top + 24.0, info_r.right - 10.0, info_r.bottom - 4.0),
                                rgba(203, 213, 225, 0.82 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            let ref_r = rect(card_r.right - 88.0, body_top + 6.0, card_r.right - pad_x, body_bot - 6.0);
                            fill_rounded(dc, ref_r, 9.0, rgba(26, 26, 29, 0.96 * fade));
                            draw_text_aligned(
                                dc,
                                fonts.label,
                                "Refresh",
                                ref_r,
                                rgba(147, 197, 253, 0.94 * fade),
                                DWRITE_TEXT_ALIGNMENT_CENTER,
                                true,
                            );
                        } else {
                            draw_text_aligned(
                                dc,
                                fonts.bold,
                                &w_cond,
                                rect(split_x + 6.0, body_top + 3.0, card_r.right - pad_x, body_top + 22.0),
                                rgba(147, 197, 253, 0.95 * fade),
                                DWRITE_TEXT_ALIGNMENT_TRAILING,
                                true,
                            );
                            draw_text_aligned(
                                dc,
                                fonts.meta,
                                &format!("{city_lbl} · Tap to refresh"),
                                rect(card_r.left + pad_x, body_bot - 14.0, card_r.right - pad_x, card_r.bottom - 5.0),
                                rgba(255, 255, 255, 0.56 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                        }
                    }
                    WidgetLayoutTier::Tall1x2 => {
                        let mid_x = card_r.left + tw * 0.5;
                        draw_weather_glyph(dc, mid_x, body_top + 22.0, &w_cond, fade);
                        draw_tnum_or_aligned(
                            dc,
                            tnum_ctx,
                            fonts.hero,
                            &format!("{w_disp} {w_unit}"),
                            rect(card_r.left + pad_x, body_top + 42.0, card_r.right - pad_x, body_top + 74.0),
                            rgba(255, 255, 255, 0.98 * fade),
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                        );
                        draw_text_aligned(
                            dc,
                            fonts.bold,
                            &w_cond,
                            rect(card_r.left + pad_x, body_top + 78.0, card_r.right - pad_x, body_top + 98.0),
                            rgba(147, 197, 253, 0.95 * fade),
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                        let foot_r = rect(card_r.left + pad_x, body_bot - 28.0, card_r.right - pad_x, body_bot);
                        fill_rounded(dc, foot_r, 9.0, rgba(26, 26, 29, 0.94 * fade));
                        draw_text_aligned(
                            dc,
                            fonts.meta,
                            &format!("{city_lbl} · Refresh"),
                            foot_r,
                            rgba(226, 232, 240, 0.86 * fade),
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                    }
                    WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull => {
                        draw_weather_glyph(dc, card_r.left + pad_x + 18.0, body_top + 22.0, &w_cond, fade);
                        draw_tnum_or_aligned(
                            dc,
                            tnum_ctx,
                            fonts.hero,
                            &format!("{w_disp}{w_unit}"),
                            rect(card_r.left + pad_x + 42.0, body_top + 4.0, card_r.right - 130.0, body_top + 38.0),
                            rgba(255, 255, 255, 0.98 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                        );
                        draw_text_aligned(
                            dc,
                            fonts.title,
                            &w_cond,
                            rect(card_r.right - 150.0, body_top + 8.0, card_r.right - pad_x, body_top + 32.0),
                            rgba(147, 197, 253, 0.96 * fade),
                            DWRITE_TEXT_ALIGNMENT_TRAILING,
                            true,
                        );
                        let info_r = rect(card_r.left + pad_x, body_top + 52.0, card_r.right - pad_x, body_bot - 34.0);
                        fill_rounded(dc, info_r, 11.0, rgba(24, 24, 28, 0.94 * fade));
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            &format!("Location: {city_lbl}"),
                            rect(info_r.left + 12.0, info_r.top + 8.0, info_r.right - 12.0, info_r.top + 26.0),
                            rgba(244, 244, 248, 0.92 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                        draw_text_aligned(
                            dc,
                            fonts.meta,
                            &format!("Sky: {w_cond} · Open-Meteo Live"),
                            rect(info_r.left + 12.0, info_r.top + 28.0, info_r.right - 12.0, info_r.top + 46.0),
                            rgba(148, 163, 184, 0.84 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                        if tier == WidgetLayoutTier::FeatureFull && info_r.bottom - info_r.top >= 74.0 {
                            draw_text_aligned(
                                dc,
                                fonts.meta,
                                "Click anywhere on card to refresh forecast",
                                rect(info_r.left + 12.0, info_r.bottom - 24.0, info_r.right - 12.0, info_r.bottom - 6.0),
                                rgba(148, 163, 184, 0.72 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                        }
                        let foot_r = rect(card_r.left + pad_x, body_bot - 26.0, card_r.right - pad_x, body_bot);
                        fill_rounded(dc, foot_r, 9.0, rgba(26, 26, 29, 0.96 * fade));
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            "Refresh Weather",
                            foot_r,
                            rgba(147, 197, 253, 0.95 * fade),
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                    }
                }
            } else {
                draw_text_aligned(
                    dc,
                    fonts.label,
                    "Tap to fetch weather",
                    rect(card_r.left + pad_x, body_top + 6.0, card_r.right - pad_x, body_bot - 18.0),
                    rgba(255, 255, 255, 0.72 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                draw_text_aligned(
                    dc,
                    fonts.meta,
                    &format!("{city_lbl} · Refresh"),
                    rect(card_r.left + pad_x, body_bot - 14.0, card_r.right - pad_x, card_r.bottom - 5.0),
                    rgba(255, 255, 255, 0.48 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
            }
            if !is_editing {
                hits.push(FloatingWidgetHit {
                    x: card_r.left + 6.0,
                    y: card_r.top + 20.0,
                    w: (tw - 12.0).max(40.0),
                    h: (th - 24.0).max(24.0),
                    action: UiAction::WidgetRefreshWeather,
                });
            }
        }
        WidgetId::Clock => {
            let st = unsafe { GetLocalTime() };
            let min = st.wMinute;
            let day_frac = ((st.wHour as f32 * 60.0 + min as f32) / 1440.0).clamp(0.0, 1.0);
            let day_pct = (day_frac * 100.0).round() as u32;
            let is_daytime = st.wHour >= 6 && st.wHour < 18;
            let (clock_str, meridiem_opt) = if snap.clock_12h_format {
                let h12 = match st.wHour % 12 {
                    0 => 12,
                    v => v,
                };
                let mer = if st.wHour >= 12 { "PM" } else { "AM" };
                (format!("{h12}:{min:02}"), Some(mer))
            } else {
                (format!("{:02}:{min:02}", st.wHour), None)
            };
            let weekday = match st.wDayOfWeek {
                0 => "Sun",
                1 => "Mon",
                2 => "Tue",
                3 => "Wed",
                4 => "Thu",
                5 => "Fri",
                _ => "Sat",
            };
            let weekday_full = match st.wDayOfWeek {
                0 => "Sunday",
                1 => "Monday",
                2 => "Tuesday",
                3 => "Wednesday",
                4 => "Thursday",
                5 => "Friday",
                _ => "Saturday",
            };
            let month = match st.wMonth {
                1 => "Jan",
                2 => "Feb",
                3 => "Mar",
                4 => "Apr",
                5 => "May",
                6 => "Jun",
                7 => "Jul",
                8 => "Aug",
                9 => "Sep",
                10 => "Oct",
                11 => "Nov",
                _ => "Dec",
            };
            let short_date = format!("{weekday}, {month} {}", st.wDay);
            let full_date = format!("{weekday_full}, {month} {}, {}", st.wDay, st.wYear);

            let ind_cx = card_r.right - (if show_popout_badge || edit_mode_t > 0.15 { 46.0 } else { 16.0 });
            let ind_cy = card_r.top + 14.0;
            if floating_mode {
                draw_text_aligned(
                    dc,
                    fonts.meta,
                    "Clock",
                    rect(card_r.left + pad_x, hdr_top, ind_cx - 10.0, hdr_bot),
                    rgba(255, 255, 255, 0.58 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
            }
            draw_day_night_glyph(dc, ind_cx, ind_cy, is_daytime, fade);

            let bar_l = card_r.left + pad_x;
            let bar_r = card_r.right - pad_x;
            let bar_y = card_r.bottom - 10.0;
            match tier {
                WidgetLayoutTier::Compact1x1 => {
                    let meta_top = card_r.bottom - 29.0;
                    let clk_r = rect(bar_l, body_top - 2.0, card_r.right - 36.0, (meta_top - 1.0).max(body_top + 22.0));
                    draw_tnum_or_aligned(dc, tnum_ctx, fonts.hero, &clock_str, clk_r, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
                    if let Some(mer) = meridiem_opt {
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            mer,
                            rect(card_r.right - 38.0, body_top + 2.0, card_r.right - pad_x, body_top + 22.0),
                            rgba(255, 255, 255, 0.65 * fade),
                            DWRITE_TEXT_ALIGNMENT_TRAILING,
                            true,
                        );
                    }
                    draw_text_aligned(
                        dc,
                        fonts.meta,
                        &short_date,
                        rect(bar_l, meta_top, bar_r, meta_top + 15.0),
                        rgba(226, 232, 240, 0.80 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                }
                WidgetLayoutTier::Wide2x1 | WidgetLayoutTier::FullWide3x1 => {
                    let split_x = card_r.left + tw * if tier == WidgetLayoutTier::FullWide3x1 { 0.42 } else { 0.50 };
                    let time_full = if let Some(mer) = meridiem_opt {
                        format!("{clock_str} {mer}")
                    } else {
                        clock_str.clone()
                    };
                    draw_tnum_or_aligned(
                        dc,
                        tnum_ctx,
                        fonts.hero,
                        &time_full,
                        rect(bar_l, body_top + 2.0, split_x + 12.0, body_bot - 14.0),
                        rgba(255, 255, 255, 0.98 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    );
                    draw_text_aligned(
                        dc,
                        fonts.bold,
                        &full_date,
                        rect(split_x + 8.0, body_top + 3.0, bar_r, body_top + 21.0),
                        rgba(226, 232, 240, 0.88 * fade),
                        DWRITE_TEXT_ALIGNMENT_TRAILING,
                        true,
                    );
                    draw_tnum_or_aligned(
                        dc,
                        tnum_ctx,
                        fonts.meta,
                        &format!("{} · Day {day_pct}%", if is_daytime { "Daytime" } else { "Night" }),
                        rect(split_x + 8.0, body_top + 23.0, bar_r, body_bot - 12.0),
                        rgba(148, 163, 184, 0.84 * fade),
                        DWRITE_TEXT_ALIGNMENT_TRAILING,
                    );
                }
                WidgetLayoutTier::Tall1x2 | WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull => {
                    let time_full = if let Some(mer) = meridiem_opt {
                        format!("{clock_str} {mer}")
                    } else {
                        clock_str.clone()
                    };
                    draw_tnum_or_aligned(
                        dc,
                        tnum_ctx,
                        fonts.hero,
                        &time_full,
                        rect(bar_l, body_top + 8.0, bar_r, body_top + 42.0),
                        rgba(255, 255, 255, 0.98 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    );
                    draw_text_aligned(
                        dc,
                        fonts.title,
                        &full_date,
                        rect(bar_l, body_top + 48.0, bar_r, body_top + 70.0),
                        rgba(226, 232, 240, 0.90 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                    let day_card = rect(bar_l, body_top + 84.0, bar_r, body_bot - 18.0);
                    fill_rounded(dc, day_card, 10.0, rgba(24, 24, 28, 0.92 * fade));
                    let rem_mins = 1440_u32.saturating_sub(st.wHour as u32 * 60 + min as u32);
                    let day_summary = if tier == WidgetLayoutTier::FeatureFull {
                        format!(
                            "{} · {day_pct}% elapsed ({}h {:02}m remaining)",
                            if is_daytime { "Daytime" } else { "Night" },
                            rem_mins / 60,
                            rem_mins % 60
                        )
                    } else {
                        format!(
                            "{} · {day_pct}% of day elapsed",
                            if is_daytime { "Daytime" } else { "Night" }
                        )
                    };
                    draw_tnum_or_aligned(
                        dc,
                        tnum_ctx,
                        fonts.label,
                        &day_summary,
                        rect(day_card.left + 10.0, day_card.top, day_card.right - 10.0, day_card.bottom),
                        rgba(203, 213, 225, 0.88 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    );
                }
            }
            fill_rounded(dc, rect(bar_l, bar_y, bar_r, bar_y + 3.5), 1.8, rgba(255, 255, 255, 0.12 * fade));
            fill_rounded(
                dc,
                rect(bar_l, bar_y, bar_l + ((bar_r - bar_l) * day_frac).max(4.0), bar_y + 3.5),
                1.8,
                rgba_f(acc_r, acc_g, acc_b, 0.94 * fade),
            );
        }
        WidgetId::SystemVitals => {
            let sv = snap.system_vitals;
            let vitals_items: [(&str, Option<u8>, D2D1_COLOR_F); 4] = [
                ("CPU", Some(sv.cpu_pct), rgba(96, 165, 250, fade)),
                ("RAM", Some(sv.ram_pct), rgba(167, 139, 250, fade)),
                ("GPU", sv.gpu_pct, rgba(251, 191, 36, fade)),
                (
                    if sv.charging { "CHG" } else { "BAT" },
                    sv.battery_pct,
                    rgba(52, 211, 153, fade),
                ),
            ];
            let footer_top = card_r.bottom - 18.0;
            let vitals_body_w = (tw - pad_x * 2.0).max(64.0);
            let vitals_body_h = (footer_top - body_top - 4.0).max(32.0);
            let layout_mode = compute_system_vitals_layout(tier, vitals_body_w, vitals_body_h);

            match layout_mode {
                SystemVitalsVisualMode::HorizontalBars { cols, row_h } => {
                    let gap_x = 10.0_f32;
                    let col_w = ((vitals_body_w - gap_x * (cols.saturating_sub(1) as f32)) / cols.max(1) as f32).max(50.0);
                    let rows_per_col = 4_usize.div_ceil(cols.max(1));
                    let eff_row_h = ((vitals_body_h / rows_per_col.max(1) as f32).min(row_h)).max(11.0);
                    for (vi, (lbl, pct_opt, col)) in vitals_items.into_iter().enumerate() {
                        let ci = vi % cols.max(1);
                        let ri = vi / cols.max(1);
                        let rx0 = card_r.left + pad_x + ci as f32 * (col_w + gap_x);
                        let ry = body_top + ri as f32 * eff_row_h;
                        let val_str = pct_opt.map(|p| format!("{p}%")).unwrap_or_else(|| "--".into());
                        let frac = pct_opt.map(|p| p as f32 / 100.0).unwrap_or(0.0);
                        if cols >= 2 && eff_row_h >= 22.0 {
                            draw_text_aligned(
                                dc,
                                fonts.meta,
                                lbl,
                                rect(rx0, ry, rx0 + col_w * 0.55, ry + 13.0),
                                rgba(226, 232, 240, 0.84 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            draw_tnum_or_aligned(
                                dc,
                                tnum_ctx,
                                fonts.label,
                                &val_str,
                                rect(rx0 + col_w * 0.45, ry - 1.0, rx0 + col_w, ry + 14.0),
                                rgba(248, 250, 252, 0.96 * fade),
                                DWRITE_TEXT_ALIGNMENT_TRAILING,
                            );
                            let bar_y = ry + 16.0;
                            fill_rounded(dc, rect(rx0, bar_y, rx0 + col_w, bar_y + 4.0), 2.0, rgba(255, 255, 255, 0.11 * fade));
                            if frac > 0.01 {
                                fill_rounded(
                                    dc,
                                    rect(rx0, bar_y, rx0 + (col_w * frac).max(3.5), bar_y + 4.0),
                                    2.0,
                                    col,
                                );
                            }
                        } else {
                            draw_text_aligned(
                                dc,
                                fonts.meta,
                                lbl,
                                rect(rx0, ry, rx0 + 28.0, ry + eff_row_h),
                                rgba(226, 232, 240, 0.84 * fade),
                                DWRITE_TEXT_ALIGNMENT_LEADING,
                                true,
                            );
                            let bar_l = rx0 + 30.0;
                            let bar_r = rx0 + col_w - 32.0;
                            let bar_cy = ry + eff_row_h * 0.5;
                            fill_rounded(dc, rect(bar_l, bar_cy - 2.2, bar_r, bar_cy + 2.2), 2.2, rgba(255, 255, 255, 0.11 * fade));
                            if frac > 0.01 {
                                fill_rounded(
                                    dc,
                                    rect(bar_l, bar_cy - 2.2, bar_l + ((bar_r - bar_l) * frac).max(3.0), bar_cy + 2.2),
                                    2.2,
                                    col,
                                );
                            }
                            draw_tnum_or_aligned(
                                dc,
                                tnum_ctx,
                                fonts.meta,
                                &val_str,
                                rect(bar_r + 4.0, ry, rx0 + col_w, ry + eff_row_h),
                                rgba(248, 250, 252, 0.96 * fade),
                                DWRITE_TEXT_ALIGNMENT_TRAILING,
                            );
                        }
                    }
                }
                SystemVitalsVisualMode::CircularRings {
                    cols,
                    rows,
                    ring_r,
                    inner_clear_diameter,
                    use_label_font,
                    ..
                } => {
                    let cell_w = vitals_body_w / cols.max(1) as f32;
                    let show_panel = matches!(tier, WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull)
                        && rows == 1
                        && vitals_body_h >= ring_r * 2.0 + 62.0;
                    let ring_zone_h = if show_panel { vitals_body_h - 38.0 } else { vitals_body_h };
                    let row_h = ring_zone_h / rows.max(1) as f32;
                    let pct_font = if use_label_font { fonts.label } else { fonts.meta };
                    let half_vw = (inner_clear_diameter * 0.5).max(16.0);
                    for (vi, (lbl, pct_opt, col)) in vitals_items.into_iter().enumerate() {
                        let ci = vi % cols.max(1);
                        let ri = vi / cols.max(1);
                        let vcx = card_r.left + pad_x + cell_w * (ci as f32 + 0.5);
                        let ring_cy = body_top + ri as f32 * row_h + ring_r + 6.0;
                        let frac = pct_opt.map(|p| p as f32 / 100.0).unwrap_or(0.0);
                        draw_vital_ring(dc, vcx, ring_cy, ring_r, frac, rgba(255, 255, 255, 0.11 * fade), col);
                        let val_str = pct_opt.map(|p| format!("{p}%")).unwrap_or_else(|| "--".into());
                        draw_tnum_or_aligned(
                            dc,
                            tnum_ctx,
                            pct_font,
                            &val_str,
                            rect(vcx - half_vw, ring_cy - 8.5, vcx + half_vw, ring_cy + 8.5),
                            rgba(255, 255, 255, 0.96 * fade),
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                        );
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            lbl,
                            rect(vcx - (cell_w * 0.46), ring_cy + ring_r + 4.0, vcx + (cell_w * 0.46), ring_cy + ring_r + 20.0),
                            rgba(255, 255, 255, 0.64 * fade),
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                    }
                    if show_panel {
                        let panel_y = (body_top + ring_r * 2.0 + 32.0).min(footer_top - 32.0);
                        let panel_r = rect(card_r.left + pad_x, panel_y, card_r.right - pad_x, footer_top - 6.0);
                        fill_rounded(dc, panel_r, 10.0, rgba(24, 24, 28, 0.94 * fade));
                        let summary = if sv.charging {
                            format!("Telemetry Active · AC Charging ({}%)", sv.battery_pct.unwrap_or(100))
                        } else if let Some(bat) = sv.battery_pct {
                            format!("Telemetry Active · On Battery ({bat}%)")
                        } else {
                            "Telemetry Active · Desktop Power".to_string()
                        };
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            &summary,
                            rect(panel_r.left + 10.0, panel_r.top, panel_r.right - 10.0, panel_r.bottom),
                            rgba(203, 213, 225, 0.86 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                    }
                }
            }
            let nens_usage_str = if let Some((ram_mb, cpu_t, gpu_t)) = snap.system_stats {
                let cpu_pct = (cpu_t as f32 / 10.0).max(0.0);
                if matches!(tier, WidgetLayoutTier::Compact1x1 | WidgetLayoutTier::Tall1x2) {
                    format!("Nens: {ram_mb} MB · {cpu_pct:.1}% CPU")
                } else {
                    let gpu_pct = (gpu_t as f32 / 10.0).max(0.0);
                    format!("Nens: {ram_mb} MB RAM · {cpu_pct:.1}% CPU · {gpu_pct:.1}% GPU")
                }
            } else {
                "Nens: sampling usage...".to_string()
            };
            let usage_r = rect(card_r.left + pad_x, footer_top, card_r.right - pad_x, card_r.bottom - 4.0);
            draw_tnum_or_aligned(dc, tnum_ctx, fonts.meta, &nens_usage_str, usage_r, rgba(161, 161, 170, 0.88 * fade), DWRITE_TEXT_ALIGNMENT_LEADING);
        }
        WidgetId::QuickActions => {
            let q_items: [(&str, &str, bool, D2D1_COLOR_F, UiAction); 4] = [
                (
                    if snap.mic_muted { "Mic Muted" } else { "Mute Mic" },
                    if snap.mic_muted { "Muted" } else { "Mic" },
                    snap.mic_muted,
                    rgba(245, 158, 11, fade),
                    UiAction::ToggleSystemMicMute,
                ),
                (
                    "Lock PC",
                    "Lock",
                    false,
                    rgba(148, 163, 184, fade),
                    UiAction::WidgetLockPc,
                ),
                (
                    if snap.deep_focus_active { "DND On" } else { "DND Off" },
                    if snap.deep_focus_active { "DND On" } else { "DND" },
                    snap.deep_focus_active,
                    rgba(167, 139, 250, fade),
                    UiAction::WidgetToggleDnd,
                ),
                (
                    "Bluetooth",
                    "BT",
                    false,
                    rgba(96, 165, 250, fade),
                    UiAction::WidgetOpenBluetooth,
                ),
            ];
            let qa_pad = 10.0_f32;
            let qa_gap = 6.0_f32;
            match tier {
                WidgetLayoutTier::Compact1x1 => {
                    let btn_w = (tw - qa_pad * 2.0 - qa_gap) * 0.5;
                    let btn_h = ((th - 31.0 - qa_gap) * 0.5).clamp(24.0, 40.0);
                    for (qi, (_qlbl, qshort, qon, qcol, qact)) in q_items.into_iter().enumerate() {
                        let col = qi % 2;
                        let row = qi / 2;
                        let bx = card_r.left + qa_pad + col as f32 * (btn_w + qa_gap);
                        let by = card_r.top + 23.0 + row as f32 * (btn_h + qa_gap);
                        let br = rect(bx, by, bx + btn_w, by + btn_h);
                        fill_rounded(
                            dc,
                            br,
                            9.0,
                            if qon {
                                rgba_f(qcol.r, qcol.g, qcol.b, 0.28 * fade)
                            } else {
                                rgba(26, 26, 29, 0.96 * fade)
                            },
                        );
                        draw_quick_action_glyph(
                            dc,
                            bx + 13.0,
                            by + btn_h * 0.5,
                            qi,
                            qon,
                            if qon { rgba(255, 255, 255, 0.98 * fade) } else { rgba(226, 232, 240, 0.90 * fade) },
                            fade,
                        );
                        draw_text_aligned(
                            dc,
                            fonts.meta,
                            qshort,
                            rect(bx + 22.0, by, br.right - 4.0, br.bottom),
                            if qon { rgba(255, 255, 255, 0.98 * fade) } else { rgba(226, 232, 240, 0.88 * fade) },
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                        if !is_editing {
                            hits.push(FloatingWidgetHit {
                                x: bx,
                                y: by,
                                w: btn_w,
                                h: btn_h,
                                action: qact,
                            });
                        }
                    }
                }
                WidgetLayoutTier::FullWide3x1 => {
                    let btn_w = (tw - qa_pad * 2.0 - qa_gap * 3.0) * 0.25;
                    let btn_h = (body_bot - body_top).clamp(28.0, 68.0);
                    for (qi, (qlbl, _qshort, qon, qcol, qact)) in q_items.into_iter().enumerate() {
                        let bx = card_r.left + qa_pad + qi as f32 * (btn_w + qa_gap);
                        let by = body_top;
                        let br = rect(bx, by, bx + btn_w, by + btn_h);
                        fill_rounded(
                            dc,
                            br,
                            9.0,
                            if qon {
                                rgba_f(qcol.r, qcol.g, qcol.b, 0.28 * fade)
                            } else {
                                rgba(26, 26, 29, 0.96 * fade)
                            },
                        );
                        draw_quick_action_glyph(
                            dc,
                            bx + btn_w * 0.5,
                            by + btn_h * 0.36,
                            qi,
                            qon,
                            if qon { rgba(255, 255, 255, 0.98 * fade) } else { rgba(226, 232, 240, 0.90 * fade) },
                            fade,
                        );
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            qlbl,
                            rect(bx + 4.0, by + btn_h * 0.55, br.right - 4.0, br.bottom - 4.0),
                            if qon { rgba(255, 255, 255, 0.98 * fade) } else { rgba(226, 232, 240, 0.88 * fade) },
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                        if !is_editing {
                            hits.push(FloatingWidgetHit {
                                x: bx,
                                y: by,
                                w: btn_w,
                                h: btn_h,
                                action: qact,
                            });
                        }
                    }
                }
                WidgetLayoutTier::Tall1x2 => {
                    let btn_w = (tw - qa_pad * 2.0).max(60.0);
                    let btn_h = ((body_bot - body_top - qa_gap * 3.0) / 4.0).clamp(24.0, 56.0);
                    for (qi, (qlbl, _qshort, qon, qcol, qact)) in q_items.into_iter().enumerate() {
                        let bx = card_r.left + qa_pad;
                        let by = body_top + qi as f32 * (btn_h + qa_gap);
                        let br = rect(bx, by, bx + btn_w, by + btn_h);
                        fill_rounded(
                            dc,
                            br,
                            9.0,
                            if qon {
                                rgba_f(qcol.r, qcol.g, qcol.b, 0.28 * fade)
                            } else {
                                rgba(26, 26, 29, 0.96 * fade)
                            },
                        );
                        draw_quick_action_glyph(
                            dc,
                            bx + 15.0,
                            by + btn_h * 0.5,
                            qi,
                            qon,
                            if qon { rgba(255, 255, 255, 0.98 * fade) } else { rgba(226, 232, 240, 0.90 * fade) },
                            fade,
                        );
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            qlbl,
                            rect(bx + 28.0, by, br.right - 8.0, br.bottom),
                            if qon { rgba(255, 255, 255, 0.98 * fade) } else { rgba(226, 232, 240, 0.88 * fade) },
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                        if !is_editing {
                            hits.push(FloatingWidgetHit {
                                x: bx,
                                y: by,
                                w: btn_w,
                                h: btn_h,
                                action: qact,
                            });
                        }
                    }
                }
                WidgetLayoutTier::Wide2x1 | WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull => {
                    let btn_w = (tw - qa_pad * 2.0 - qa_gap) * 0.5;
                    let btn_h = ((body_bot - body_top - qa_gap) * 0.5).clamp(24.0, 96.0);
                    for (qi, (qlbl, _qshort, qon, qcol, qact)) in q_items.into_iter().enumerate() {
                        let col = qi % 2;
                        let row = qi / 2;
                        let bx = card_r.left + qa_pad + col as f32 * (btn_w + qa_gap);
                        let by = body_top + row as f32 * (btn_h + qa_gap);
                        let br = rect(bx, by, bx + btn_w, by + btn_h);
                        fill_rounded(
                            dc,
                            br,
                            9.0,
                            if qon {
                                rgba_f(qcol.r, qcol.g, qcol.b, 0.28 * fade)
                            } else {
                                rgba(26, 26, 29, 0.96 * fade)
                            },
                        );
                        draw_quick_action_glyph(
                            dc,
                            bx + 15.0,
                            by + btn_h * 0.5,
                            qi,
                            qon,
                            if qon { rgba(255, 255, 255, 0.98 * fade) } else { rgba(226, 232, 240, 0.90 * fade) },
                            fade,
                        );
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            qlbl,
                            rect(bx + 28.0, br.top, br.right - 6.0, br.bottom),
                            if qon {
                                rgba(255, 255, 255, 0.98 * fade)
                            } else {
                                rgba(226, 232, 240, 0.88 * fade)
                            },
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                            true,
                        );
                        if !is_editing {
                            hits.push(FloatingWidgetHit {
                                x: bx,
                                y: by,
                                w: btn_w,
                                h: btn_h,
                                action: qact,
                            });
                        }
                    }
                }
            }
        }
        WidgetId::PowerPerformance => {
            let eff_mode = snap.effective_power_mode;
            let mode_col = match eff_mode {
                NotchPowerMode::Normal => rgba(96, 165, 250, 0.95 * fade),
                NotchPowerMode::Light => rgba(52, 211, 153, 0.95 * fade),
                NotchPowerMode::UltraBatterySaver => rgba(251, 191, 36, 0.95 * fade),
            };
            let plan_label = |p: WindowsPowerPlan| match p {
                WindowsPowerPlan::PowerSaver => "Saver",
                WindowsPowerPlan::Balanced => "Balanced",
                WindowsPowerPlan::HighPerformance => "High Perf",
                WindowsPowerPlan::Custom => "Custom",
            };
            let power_src = if snap.system_vitals.charging {
                format!("AC · {}%", snap.system_vitals.battery_pct.unwrap_or(100))
            } else if let Some(bat) = snap.system_vitals.battery_pct {
                format!("Bat {bat}%")
            } else {
                "AC Power".to_string()
            };
            match tier {
                WidgetLayoutTier::Compact1x1 => {
                    let next_plan = match snap.windows_power_plan {
                        WindowsPowerPlan::PowerSaver => WindowsPowerPlan::Balanced,
                        WindowsPowerPlan::Balanced => WindowsPowerPlan::HighPerformance,
                        WindowsPowerPlan::HighPerformance | WindowsPowerPlan::Custom => WindowsPowerPlan::PowerSaver,
                    };
                    let top_r = rect(card_r.left + pad_x, body_top, card_r.right - pad_x, body_top + 28.0);
                    fill_rounded(dc, top_r, 9.0, rgba_f(acc_r, acc_g, acc_b, 0.24 * fade));
                    draw_text_aligned(
                        dc,
                        fonts.bold,
                        plan_label(snap.windows_power_plan),
                        top_r,
                        rgba(255, 255, 255, 0.98 * fade),
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        true,
                    );
                    if !is_editing {
                        hits.push(FloatingWidgetHit {
                            x: top_r.left,
                            y: top_r.top,
                            w: top_r.right - top_r.left,
                            h: 28.0,
                            action: UiAction::WidgetSetPowerPlan(next_plan),
                        });
                    }
                    let bot_r = rect(card_r.left + pad_x, body_bot - 26.0, card_r.right - pad_x, body_bot);
                    fill_rounded(dc, bot_r, 9.0, rgba(26, 26, 29, 0.96 * fade));
                    let short_mode = match eff_mode {
                        NotchPowerMode::Normal => format!("{power_src} · Normal"),
                        NotchPowerMode::Light => format!("{power_src} · Light"),
                        NotchPowerMode::UltraBatterySaver => format!("{power_src} · Ultra"),
                    };
                    draw_tnum_or_aligned(dc, tnum_ctx, fonts.meta, &short_mode, bot_r, mode_col, DWRITE_TEXT_ALIGNMENT_CENTER);
                    if !is_editing {
                        hits.push(FloatingWidgetHit {
                            x: bot_r.left,
                            y: bot_r.top,
                            w: bot_r.right - bot_r.left,
                            h: 26.0,
                            action: UiAction::WidgetCycleNotchPowerMode,
                        });
                    }
                }
                WidgetLayoutTier::Tall1x2 => {
                    let row_gap = 6.0_f32;
                    let row_h = ((body_bot - body_top - 42.0 - row_gap * 2.0) / 3.0).clamp(24.0, 44.0);
                    for (pi, plan) in WindowsPowerPlan::SELECTABLE.into_iter().enumerate() {
                        let ry = body_top + pi as f32 * (row_h + row_gap);
                        let br = rect(card_r.left + pad_x, ry, card_r.right - pad_x, ry + row_h);
                        let active = snap.windows_power_plan == plan;
                        fill_rounded(
                            dc,
                            br,
                            9.0,
                            if active {
                                rgba_f(acc_r, acc_g, acc_b, 0.28 * fade)
                            } else {
                                rgba(26, 26, 29, 0.96 * fade)
                            },
                        );
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            plan.label(),
                            rect(br.left + 8.0, br.top, br.right - 8.0, br.bottom),
                            if active { rgba(255, 255, 255, 0.98 * fade) } else { rgba(220, 224, 232, 0.86 * fade) },
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                        if !is_editing {
                            hits.push(FloatingWidgetHit {
                                x: br.left,
                                y: br.top,
                                w: br.right - br.left,
                                h: row_h,
                                action: UiAction::WidgetSetPowerPlan(plan),
                            });
                        }
                    }
                    let cycle_r = rect(card_r.left + pad_x, body_bot - 30.0, card_r.right - pad_x, body_bot);
                    fill_rounded(dc, cycle_r, 9.0, rgba(24, 24, 28, 0.96 * fade));
                    stroke_rounded(dc, cycle_r, 9.0, rgba(255, 255, 255, 0.08 * fade), 0.9);
                    let lbl = match eff_mode {
                        NotchPowerMode::Normal => format!("{power_src} · Normal"),
                        NotchPowerMode::Light => format!("{power_src} · Light"),
                        NotchPowerMode::UltraBatterySaver => format!("{power_src} · Ultra"),
                    };
                    draw_tnum_or_aligned(dc, tnum_ctx, fonts.meta, &lbl, cycle_r, mode_col, DWRITE_TEXT_ALIGNMENT_CENTER);
                    if !is_editing {
                        hits.push(FloatingWidgetHit {
                            x: cycle_r.left,
                            y: cycle_r.top,
                            w: cycle_r.right - cycle_r.left,
                            h: 30.0,
                            action: UiAction::WidgetCycleNotchPowerMode,
                        });
                    }
                }
                WidgetLayoutTier::Wide2x1 | WidgetLayoutTier::FullWide3x1 | WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull => {
                    let gap = 6.0_f32;
                    let seg_w = ((tw - pad_x * 2.0 - gap * 2.0) / 3.0).max(52.0);
                    let seg_y = body_top + 2.0;
                    let seg_h = if matches!(tier, WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull) { 34.0 } else { 28.0 };
                    for (pi, plan) in WindowsPowerPlan::SELECTABLE.into_iter().enumerate() {
                        let bx = card_r.left + pad_x + pi as f32 * (seg_w + gap);
                        let br = rect(bx, seg_y, bx + seg_w, seg_y + seg_h);
                        let active = snap.windows_power_plan == plan;
                        fill_rounded(
                            dc,
                            br,
                            9.0,
                            if active {
                                rgba_f(acc_r, acc_g, acc_b, 0.28 * fade)
                            } else {
                                rgba(26, 26, 29, 0.96 * fade)
                            },
                        );
                        draw_text_aligned(
                            dc,
                            fonts.label,
                            plan_label(plan),
                            rect(br.left + 4.0, br.top, br.right - 4.0, br.bottom),
                            if active { rgba(255, 255, 255, 0.98 * fade) } else { rgba(220, 224, 232, 0.86 * fade) },
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                            true,
                        );
                        if !is_editing {
                            hits.push(FloatingWidgetHit {
                                x: bx,
                                y: seg_y,
                                w: seg_w,
                                h: seg_h,
                                action: UiAction::WidgetSetPowerPlan(plan),
                            });
                        }
                    }
                    let extra_card = matches!(tier, WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull) && body_bot - (seg_y + seg_h) >= 72.0;
                    let cycle_top = if extra_card {
                        let info_r = rect(card_r.left + pad_x, seg_y + seg_h + 10.0, card_r.right - pad_x, body_bot - 38.0);
                        fill_rounded(dc, info_r, 10.0, rgba(24, 24, 28, 0.92 * fade));
                        draw_tnum_or_aligned(
                            dc,
                            tnum_ctx,
                            fonts.label,
                            &format!("Source: {power_src} · Active Plan: {}", snap.windows_power_plan.label()),
                            rect(info_r.left + 12.0, info_r.top, info_r.right - 12.0, info_r.bottom),
                            rgba(226, 232, 240, 0.90 * fade),
                            DWRITE_TEXT_ALIGNMENT_LEADING,
                        );
                        body_bot - 30.0
                    } else {
                        (seg_y + seg_h + 8.0).min(body_bot - 28.0)
                    };
                    let cycle_r = rect(card_r.left + pad_x, cycle_top, card_r.right - pad_x, body_bot);
                    fill_rounded(dc, cycle_r, 9.0, rgba(24, 24, 28, 0.96 * fade));
                    stroke_rounded(dc, cycle_r, 9.0, rgba(255, 255, 255, 0.08 * fade), 0.9);
                    let cycle_lbl = match eff_mode {
                        NotchPowerMode::Normal => format!("{power_src} · Normal Power (tap to cycle)"),
                        NotchPowerMode::Light => format!("{power_src} · Light Power (tap to cycle)"),
                        NotchPowerMode::UltraBatterySaver => format!("{power_src} · Ultra Saver (tap to cycle)"),
                    };
                    draw_tnum_or_aligned(
                        dc,
                        tnum_ctx,
                        fonts.label,
                        &cycle_lbl,
                        rect(cycle_r.left + 8.0, cycle_r.top, cycle_r.right - 8.0, cycle_r.bottom),
                        mode_col,
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                    );
                    if !is_editing {
                        hits.push(FloatingWidgetHit {
                            x: cycle_r.left,
                            y: cycle_r.top,
                            w: cycle_r.right - cycle_r.left,
                            h: cycle_r.bottom - cycle_r.top,
                            action: UiAction::WidgetCycleNotchPowerMode,
                        });
                    }
                }
            }
        }
        WidgetId::ConnectedDevicesBattery => {
            let max_rows = match tier {
                WidgetLayoutTier::Compact1x1 => 1,
                WidgetLayoutTier::Wide2x1 | WidgetLayoutTier::FullWide3x1 => 2,
                WidgetLayoutTier::Tall1x2 | WidgetLayoutTier::Large2x2 => 4,
                WidgetLayoutTier::FeatureFull => 6,
            };
            let avail_h = (body_bot - body_top).max(24.0);
            let row_h = (avail_h / max_rows.max(1) as f32).clamp(22.0, 34.0);
            for (di, dev) in snap.bt_battery_devices.iter().take(max_rows).enumerate() {
                let ry = body_top + di as f32 * row_h;
                let pct = dev.percent.min(100);
                let col = if pct <= 20 {
                    rgba(244, 63, 94, 0.95 * fade)
                } else if pct <= 50 {
                    rgba(251, 191, 36, 0.95 * fade)
                } else {
                    rgba(52, 211, 153, 0.95 * fade)
                };
                draw_text_aligned(
                    dc,
                    fonts.label,
                    &dev.name,
                    rect(card_r.left + pad_x, ry, card_r.right - 54.0, ry + row_h - 6.0),
                    rgba(244, 244, 248, 0.94 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                draw_tnum_or_aligned(
                    dc,
                    tnum_ctx,
                    fonts.bold,
                    &format!("{pct}%"),
                    rect(card_r.right - 50.0, ry, card_r.right - pad_x, ry + row_h - 6.0),
                    col,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                );
                let bar_y = ry + row_h - 6.0;
                let bar_w = (tw - pad_x * 2.0).max(24.0);
                fill_rounded(dc, rect(card_r.left + pad_x, bar_y, card_r.right - pad_x, bar_y + 3.0), 1.5, rgba(255, 255, 255, 0.10 * fade));
                fill_rounded(
                    dc,
                    rect(card_r.left + pad_x, bar_y, card_r.left + pad_x + (bar_w * (pct as f32 / 100.0)).max(3.0), bar_y + 3.0),
                    1.5,
                    col,
                );
            }
            if tier == WidgetLayoutTier::Compact1x1 && snap.bt_battery_devices.len() > 1 {
                draw_text_aligned(
                    dc,
                    fonts.meta,
                    &format!("+{} more device(s)", snap.bt_battery_devices.len() - 1),
                    rect(card_r.left + pad_x, body_bot - 15.0, card_r.right - pad_x, card_r.bottom - 5.0),
                    rgba(148, 163, 184, 0.78 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
            }
        }
        WidgetId::CodingAgentsDevStatus => {
            let ds = &snap.dev_agent_status;
            let now_tick = get_tick_ms();
            let sess_secs = now_tick.saturating_sub(snap.app_session_start_ms) / 1000;
            let sess_mins = sess_secs / 60;
            let sess_rem = sess_secs % 60;
            let live_note = if !ds.custom_note.is_empty() {
                ds.custom_note.clone()
            } else {
                crate::widgets::process_monitor::resolve_dev_status_note(
                    &snap.dev_status_custom_note,
                    &snap.dev_status_file_path,
                )
            };
            let note_lbl = if live_note.is_empty() {
                "Local agent & build telemetry ready".to_string()
            } else {
                live_note
            };
            let timer_str = if ds.active_elapsed_secs > 0 {
                format!("Active {}s · {:02}:{:02}", ds.active_elapsed_secs, sess_mins, sess_rem)
            } else {
                format!("Session {:02}:{:02}", sess_mins, sess_rem)
            };

            match tier {
                WidgetLayoutTier::Compact1x1 => {
                    let chip_w = ((tw - pad_x * 2.0 - 6.0) * 0.5).max(46.0);
                    let agy_r = rect(card_r.left + pad_x, body_top + 1.0, card_r.left + pad_x + chip_w, body_top + 23.0);
                    let cargo_r = rect(agy_r.right + 6.0, body_top + 1.0, card_r.right - pad_x, body_top + 23.0);
                    fill_rounded(dc, agy_r, 8.0, if ds.agy_running { rgba(52, 211, 153, 0.24 * fade) } else { rgba(26, 26, 29, 0.94 * fade) });
                    fill_rounded(dc, cargo_r, 8.0, if ds.cargo_running { rgba(96, 165, 250, 0.24 * fade) } else { rgba(26, 26, 29, 0.94 * fade) });
                    draw_text_aligned(dc, fonts.meta, if ds.agy_running { "agy ●" } else { "agy" }, agy_r, if ds.agy_running { rgba(167, 243, 208, 0.98 * fade) } else { rgba(255, 255, 255, 0.62 * fade) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    draw_text_aligned(dc, fonts.meta, if ds.cargo_running { "cargo ●" } else { "cargo" }, cargo_r, if ds.cargo_running { rgba(147, 197, 253, 0.98 * fade) } else { rgba(255, 255, 255, 0.62 * fade) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    draw_text_aligned(
                        dc,
                        fonts.meta,
                        &note_lbl,
                        rect(card_r.left + pad_x, body_top + 26.0, card_r.right - pad_x, body_bot - 16.0),
                        rgba(226, 232, 240, 0.80 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                    draw_tnum_or_aligned(
                        dc,
                        tnum_ctx,
                        fonts.meta,
                        &timer_str,
                        rect(card_r.left + pad_x, body_bot - 15.0, card_r.right - pad_x, card_r.bottom - 5.0),
                        rgba(161, 161, 175, 0.86 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    );
                }
                WidgetLayoutTier::Wide2x1 | WidgetLayoutTier::FullWide3x1 => {
                    let chip_w = ((tw - pad_x * 2.0 - 8.0) * 0.5).max(60.0);
                    let agy_r = rect(card_r.left + pad_x, body_top + 1.0, card_r.left + pad_x + chip_w, body_top + 24.0);
                    let cargo_r = rect(agy_r.right + 8.0, body_top + 1.0, card_r.right - pad_x, body_top + 24.0);
                    fill_rounded(dc, agy_r, 8.0, if ds.agy_running { rgba(52, 211, 153, 0.24 * fade) } else { rgba(26, 26, 29, 0.94 * fade) });
                    fill_rounded(dc, cargo_r, 8.0, if ds.cargo_running { rgba(96, 165, 250, 0.24 * fade) } else { rgba(26, 26, 29, 0.94 * fade) });
                    draw_text_aligned(dc, fonts.meta, if ds.agy_running { "agy ● Live" } else { "agy Idle" }, agy_r, if ds.agy_running { rgba(167, 243, 208, 0.98 * fade) } else { rgba(255, 255, 255, 0.62 * fade) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    draw_text_aligned(dc, fonts.meta, if ds.cargo_running { "cargo ● Run" } else { "cargo Idle" }, cargo_r, if ds.cargo_running { rgba(147, 197, 253, 0.98 * fade) } else { rgba(255, 255, 255, 0.62 * fade) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    draw_text_aligned(
                        dc,
                        fonts.meta,
                        &note_lbl,
                        rect(card_r.left + pad_x, body_top + 27.0, card_r.right - pad_x, body_bot - 14.0),
                        rgba(228, 228, 236, 0.86 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                    draw_tnum_or_aligned(
                        dc,
                        tnum_ctx,
                        fonts.meta,
                        &timer_str,
                        rect(card_r.left + pad_x, body_bot - 14.0, card_r.right - pad_x, card_r.bottom - 5.0),
                        rgba(161, 161, 175, 0.84 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    );
                }
                WidgetLayoutTier::Tall1x2 | WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull => {
                    let two_cols = matches!(tier, WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull);
                    let chip_w = if two_cols {
                        ((tw - pad_x * 2.0 - 8.0) * 0.5).max(80.0)
                    } else {
                        tw - pad_x * 2.0
                    };
                    let agy_r = rect(card_r.left + pad_x, body_top + 2.0, card_r.left + pad_x + chip_w, body_top + 28.0);
                    let cargo_r = if two_cols {
                        rect(agy_r.right + 8.0, body_top + 2.0, card_r.right - pad_x, body_top + 28.0)
                    } else {
                        rect(card_r.left + pad_x, body_top + 34.0, card_r.right - pad_x, body_top + 60.0)
                    };
                    fill_rounded(dc, agy_r, 8.0, if ds.agy_running { rgba(52, 211, 153, 0.24 * fade) } else { rgba(26, 26, 29, 0.94 * fade) });
                    fill_rounded(dc, cargo_r, 8.0, if ds.cargo_running { rgba(96, 165, 250, 0.24 * fade) } else { rgba(26, 26, 29, 0.94 * fade) });
                    draw_text_aligned(dc, fonts.label, if ds.agy_running { "agy ● Live" } else { "agy Idle" }, agy_r, if ds.agy_running { rgba(167, 243, 208, 0.98 * fade) } else { rgba(255, 255, 255, 0.68 * fade) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    draw_text_aligned(dc, fonts.label, if ds.cargo_running { "cargo ● Run" } else { "cargo Idle" }, cargo_r, if ds.cargo_running { rgba(147, 197, 253, 0.98 * fade) } else { rgba(255, 255, 255, 0.68 * fade) }, DWRITE_TEXT_ALIGNMENT_CENTER, true);
                    let note_y = cargo_r.bottom + 8.0;
                    draw_text_aligned(
                        dc,
                        fonts.label,
                        &note_lbl,
                        rect(card_r.left + pad_x, note_y, card_r.right - pad_x, body_bot - 20.0),
                        rgba(228, 228, 236, 0.88 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        false,
                    );
                    draw_tnum_or_aligned(
                        dc,
                        tnum_ctx,
                        fonts.meta,
                        &timer_str,
                        rect(card_r.left + pad_x, body_bot - 16.0, card_r.right - pad_x, card_r.bottom - 5.0),
                        rgba(161, 161, 175, 0.86 * fade),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    );
                }
            }
        }
        WidgetId::QuickNotesScratchpad => {
            let max_lines = match tier {
                WidgetLayoutTier::Compact1x1 | WidgetLayoutTier::Wide2x1 | WidgetLayoutTier::FullWide3x1 => 2,
                WidgetLayoutTier::Tall1x2 | WidgetLayoutTier::Large2x2 => 6,
                WidgetLayoutTier::FeatureFull => 10,
            };
            let mut lines: Vec<String> = Vec::new();
            let qn = snap.notes_doc.quick_note.trim();
            if !qn.is_empty() {
                for l in qn.lines() {
                    if lines.len() >= max_lines {
                        break;
                    }
                    let t = l.trim();
                    if !t.is_empty() {
                        lines.push(t.to_string());
                    }
                }
            }
            for item in snap.notes_doc.items.iter().filter(|i| !i.deleted && !i.checked) {
                if lines.len() >= max_lines {
                    break;
                }
                lines.push(format!("• {}", item.text.trim()));
            }
            let preview_body = if lines.is_empty() {
                if tier == WidgetLayoutTier::Compact1x1 {
                    "No quick notes yet.\nTap to open Notes.".to_string()
                } else {
                    "No quick notes yet.\nClick to open Scratchpad in Shelf.".to_string()
                }
            } else {
                lines.join("\n")
            };
            draw_text_aligned(
                dc,
                if matches!(tier, WidgetLayoutTier::Tall1x2 | WidgetLayoutTier::Large2x2 | WidgetLayoutTier::FeatureFull) {
                    fonts.label
                } else {
                    fonts.meta
                },
                &preview_body,
                rect(card_r.left + pad_x, body_top + 2.0, card_r.right - pad_x, body_bot - 18.0),
                rgba(244, 244, 248, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
            );
            draw_text_aligned(
                dc,
                fonts.meta,
                if tier == WidgetLayoutTier::Compact1x1 { "Open Notes ->" } else { "Open in Shelf -> Notes" },
                rect(card_r.left + pad_x, body_bot - 16.0, card_r.right - pad_x, card_r.bottom - 5.0),
                rgba_f(acc_r, acc_g, acc_b, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            if !is_editing {
                hits.push(FloatingWidgetHit {
                    x: card_r.left + 6.0,
                    y: card_r.top + 22.0,
                    w: (tw - 12.0).max(40.0),
                    h: (th - 26.0).max(20.0),
                    action: UiAction::WidgetOpenQuickNotes,
                });
            }
        }
    }

    // Header Float Mode animated pop-out badge (hidden by default in normal mode!)
    if show_popout_badge {
        let fm = float_mode_t.clamp(0.0, 1.0);
        let bw = 20.0 * lerp(0.75, 1.0, fm);
        let bx = card_r.right - 6.0 - bw;
        let by = card_r.top + 5.0;
        let br = rect(bx, by, bx + bw, by + bw);
        fill_rounded(dc, br, 6.5, rgba(28, 28, 34, 0.96 * fm * fade));
        stroke_rounded(dc, br, 6.5, rgba_f(acc_r, acc_g, acc_b, 0.55 * fm * fade), 0.9);
        draw_popout_glyph(dc, bx + bw * 0.5, by + bw * 0.5, rgba(244, 244, 248, 0.96 * fm * fade));
        if fm > 0.35 {
            hits.push(FloatingWidgetHit {
                x: bx - 2.0,
                y: by - 2.0,
                w: bw + 4.0,
                h: bw + 4.0,
                action: UiAction::WidgetDetach(id),
            });
        }
    }
    hits
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn draw_single_widget_card(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    id: WidgetId,
    span_opt: Option<WidgetSpan>,
    cx: f32,
    sc: f32,
    card_r: D2D_RECT_F,
    base_tx: Matrix3x2,
    fade: f32,
    interactive: bool,
    floating_mode: bool,
    floating_hovered: bool,
    float_mode_t: f32,
    edit_mode_t: f32,
    floating_hits: Option<&mut Vec<FloatingWidgetHit>>,
) {
    let snap = WidgetCardSnapshot::from_app(app);
    let is_hovered = if floating_mode {
        floating_hovered
    } else {
        app.hovered_widget_id == Some(id) && app.widget_drag.as_ref().is_none_or(|d| !d.dragging)
    };
    let fonts = WidgetFonts::from_gpu(gpu);
    dc.SetTransform(&base_tx);
    let hits = draw_widget_card_core(
        dc,
        fonts,
        &snap,
        id,
        span_opt,
        card_r,
        fade,
        is_hovered,
        floating_mode,
        float_mode_t,
        edit_mode_t,
        Some((&gpu.dwrite, gpu.tnum_typography.as_ref())),
    );
    if interactive {
        if let Some(hlist) = floating_hits {
            hlist.extend(hits);
        } else {
            for h in hits {
                push_hit(app, cx, sc, h.x, h.y, h.w, h.h, h.action);
            }
        }
    }
}

unsafe fn stroke_dashed_rounded(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    radius: f32,
    col: D2D1_COLOR_F,
    width: f32,
    dashed_stroke: Option<&ID2D1StrokeStyle>,
) {
    if let Some(br) = solid_brush(dc, col) {
        let rr = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: r,
            radiusX: radius,
            radiusY: radius,
        };
        dc.DrawRoundedRectangle(&rr, &*br, width, dashed_stroke);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_edit_mode_card_overlay(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    id: WidgetId,
    span: WidgetSpan,
    col: usize,
    row: usize,
    grid_cols: usize,
    cx: f32,
    sc: f32,
    card_r: D2D_RECT_F,
    edit_t: f32,
    fade: f32,
    interactive: bool,
    acc: (f32, f32, f32),
) {
    if edit_t <= 0.02 {
        return;
    }
    let a = edit_t.clamp(0.0, 1.0) * fade;
    stroke_dashed_rounded(
        dc,
        rect(card_r.left + 0.8, card_r.top + 0.8, card_r.right - 0.8, card_r.bottom - 0.8),
        14.5,
        rgba_f(acc.0, acc.1, acc.2, 0.56 * a),
        1.15,
        gpu.dashed_stroke.as_ref(),
    );

    // Compact span pill badge inset from TopRight corner L-bracket
    let badge_w = 30.0_f32;
    let badge_r = rect(card_r.right - 16.0 - badge_w, card_r.top + 5.0, card_r.right - 16.0, card_r.top + 19.0);
    fill_rounded(dc, badge_r, 6.0, rgba(24, 24, 30, 0.94 * a));
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        span.label(),
        badge_r,
        rgba_f(acc.0, acc.1, acc.2, 0.96 * a),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );

    let handle_col = rgba_f(acc.0, acc.1, acc.2, 0.90 * a);
    let dim_handle_col = rgba_f(acc.0, acc.1, acc.2, 0.44 * a);
    let can_shrink_c = span.cols() > 1;
    let can_shrink_r = span.rows() > 1;

    // 4 Edge visual pills (dimmed if at outer boundary and cannot grow outward, still active to shrink inward)
    let top_col = if row > 0 || can_shrink_r { handle_col } else { dim_handle_col };
    let bot_col = if span.rows() < 3 || can_shrink_r { handle_col } else { dim_handle_col };
    let left_col = if col > 0 || can_shrink_c { handle_col } else { dim_handle_col };
    let right_col = if col + span.cols().min(grid_cols) < grid_cols || can_shrink_c { handle_col } else { dim_handle_col };

    let mid_x = (card_r.left + card_r.right) * 0.5;
    let mid_y = (card_r.top + card_r.bottom) * 0.5;
    fill_rounded(dc, rect(mid_x - 13.0, card_r.top + 2.5, mid_x + 13.0, card_r.top + 5.5), 1.5, top_col);
    fill_rounded(dc, rect(mid_x - 13.0, card_r.bottom - 5.5, mid_x + 13.0, card_r.bottom - 2.5), 1.5, bot_col);
    fill_rounded(dc, rect(card_r.left + 2.5, mid_y - 11.0, card_r.left + 5.5, mid_y + 11.0), 1.5, left_col);
    fill_rounded(dc, rect(card_r.right - 5.5, mid_y - 11.0, card_r.right - 2.5, mid_y + 11.0), 1.5, right_col);

    // 4 Corner L-brackets
    if let Some(br) = solid_brush(dc, handle_col) {
        let tl_x = card_r.left + 5.0;
        let tl_y = card_r.top + 5.0;
        dc.DrawLine(Vector2::new(tl_x, tl_y), Vector2::new(tl_x + 6.0, tl_y), &*br, 1.8, None);
        dc.DrawLine(Vector2::new(tl_x, tl_y), Vector2::new(tl_x, tl_y + 6.0), &*br, 1.8, None);

        let tr_x = card_r.right - 5.0;
        let tr_y = card_r.top + 5.0;
        dc.DrawLine(Vector2::new(tr_x, tr_y), Vector2::new(tr_x - 6.0, tr_y), &*br, 1.8, None);
        dc.DrawLine(Vector2::new(tr_x, tr_y), Vector2::new(tr_x, tr_y + 6.0), &*br, 1.8, None);

        let bl_x = card_r.left + 5.0;
        let bl_y = card_r.bottom - 5.0;
        dc.DrawLine(Vector2::new(bl_x, bl_y), Vector2::new(bl_x + 6.0, bl_y), &*br, 1.8, None);
        dc.DrawLine(Vector2::new(bl_x, bl_y), Vector2::new(bl_x, bl_y - 6.0), &*br, 1.8, None);

        let br_x = card_r.right - 5.0;
        let br_y = card_r.bottom - 5.0;
        dc.DrawLine(Vector2::new(br_x, br_y), Vector2::new(br_x - 6.0, br_y), &*br, 1.8, None);
        dc.DrawLine(Vector2::new(br_x, br_y), Vector2::new(br_x, br_y - 6.0), &*br, 1.8, None);
    }

    // Push edges (10px strip, inset 14px from corners) BEFORE corners (14x14px) so
    // `.iter().rev()` naturally prioritizes all 4 corner handles over edges, and both over card body drag.
    if interactive && edit_t > 0.5 {
        let mut push_handle = |axis: WidgetResizeAxis, hl: f32, ht: f32, hr: f32, hb: f32| {
            let (l, t, r, b) = scale_bounds_dip(app.notch_top_y_dip, cx, sc, hl, ht, hr, hb);
            app.widget_resize_handles_dip.push((id, axis, l, t, r, b));
        };
        push_handle(WidgetResizeAxis::Top, card_r.left + 14.0, card_r.top - 4.0, card_r.right - 14.0, card_r.top + 8.0);
        push_handle(WidgetResizeAxis::Bottom, card_r.left + 14.0, card_r.bottom - 8.0, card_r.right - 14.0, card_r.bottom + 4.0);
        push_handle(WidgetResizeAxis::Left, card_r.left - 4.0, card_r.top + 14.0, card_r.left + 8.0, card_r.bottom - 14.0);
        push_handle(WidgetResizeAxis::Right, card_r.right - 8.0, card_r.top + 14.0, card_r.right + 4.0, card_r.bottom - 14.0);

        push_handle(WidgetResizeAxis::TopLeft, card_r.left - 4.0, card_r.top - 4.0, card_r.left + 14.0, card_r.top + 14.0);
        push_handle(WidgetResizeAxis::TopRight, card_r.right - 14.0, card_r.top - 4.0, card_r.right + 4.0, card_r.top + 14.0);
        push_handle(WidgetResizeAxis::BottomLeft, card_r.left - 4.0, card_r.bottom - 14.0, card_r.left + 14.0, card_r.bottom + 4.0);
        push_handle(WidgetResizeAxis::BottomRight, card_r.right - 14.0, card_r.bottom - 14.0, card_r.right + 4.0, card_r.bottom + 4.0);
    }
}

pub(super) unsafe fn draw_page_widgets(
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
    let base_tx = notch_base_tx(app, cx, sc);
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);
    if app.config.subtle_dot_grid_enabled {
        draw_subtle_dot_grid(dc, x, y, w, h, fade);
    }

    if interactive {
        // Fallback hit target across page backdrop so clicking gaps/headers never misses hit-testing
        push_hit(app, cx, sc, x, y, w, h, UiAction::NoOp);
    }

    let detached_count = app.config.widgets.iter().filter(|wc| wc.enabled && wc.detached).count();
    let edit_mode = app.widgets_customize_mode;
    let edit_t = app.widgets_edit_t.value.clamp(0.0, 1.0);
    let float_mode_t = app.widgets_float_mode_t.value.clamp(0.0, 1.0);

    // Header Strip:
    // - Normal / Float Mode: "Widgets" + [Dock All] + [Float] + [Edit]
    // - Edit Mode: "Edit Widgets" + hint + [Reset] + [Done]
    let hdr_h = 24.0_f32;
    let hdr_y = y + 2.0;
    let edit_w = if edit_mode { 58.0 } else { 60.0 };
    let edit_r = rect(x + w - 8.0 - edit_w, hdr_y, x + w - 8.0, hdr_y + 22.0);
    let float_w = 64.0_f32;
    let reset_w = 56.0_f32;
    let dock_w = 68.0_f32;
    let show_dock_all = detached_count > 0 && !edit_mode;

    let second_r = if edit_mode {
        rect(edit_r.left - 6.0 - reset_w, hdr_y, edit_r.left - 6.0, hdr_y + 22.0)
    } else {
        rect(edit_r.left - 6.0 - float_w, hdr_y, edit_r.left - 6.0, hdr_y + 22.0)
    };
    let dock_r = rect(second_r.left - 6.0 - dock_w, hdr_y, second_r.left - 6.0, hdr_y + 22.0);
    let title_right = if show_dock_all { dock_r.left - 8.0 } else { second_r.left - 8.0 };

    if edit_mode {
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            "Edit Widgets",
            rect(x + 8.0, hdr_y, (x + 110.0).min(title_right), hdr_y + 22.0),
            rgba(244, 246, 252, 0.96 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        if title_right > x + 126.0 {
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "Drag cards to reorder · Drag edges to resize",
                rect(x + 106.0, hdr_y + 1.0, title_right, hdr_y + 22.0),
                rgba(148, 163, 184, 0.80 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
    } else {
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            "Widgets",
            rect(x + 8.0, hdr_y, title_right, hdr_y + 22.0),
            rgba(244, 246, 252, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
    }

    if show_dock_all {
        fill_rounded(dc, dock_r, 8.0, rgba(24, 24, 29, 0.94 * fade));
        stroke_rounded(dc, dock_r, 8.0, rgba(255, 255, 255, 0.08 * fade), 0.85);
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            "Dock All",
            dock_r,
            rgba(226, 232, 240, 0.92 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(app, cx, sc, dock_r.left, dock_r.top, dock_w, 22.0, UiAction::WidgetDockAll);
        }
    }

    if edit_mode {
        let (rh, _) = app.control_anim(action_control_id(&UiAction::WidgetsResetLayout));
        fill_rounded(dc, second_r, 8.0, rgba(24, 24, 29, (0.86 + 0.12 * rh) * fade));
        stroke_rounded(dc, second_r, 8.0, rgba(255, 255, 255, 0.10 * fade), 0.9);
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            "Reset",
            second_r,
            rgba(226, 232, 240, 0.90 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(app, cx, sc, second_r.left, second_r.top, reset_w, 22.0, UiAction::WidgetsResetLayout);
        }
    } else {
        let (fh, _) = app.control_anim(action_control_id(&UiAction::WidgetsToggleFloatMode));
        let float_on = app.widgets_float_mode;
        fill_rounded(
            dc,
            second_r,
            8.0,
            if float_on {
                rgba_f(acc_r, acc_g, acc_b, (0.24 + 0.12 * fh) * fade)
            } else {
                rgba(24, 24, 29, (0.86 + 0.12 * fh) * fade)
            },
        );
        stroke_rounded(
            dc,
            second_r,
            8.0,
            if float_on {
                rgba_f(acc_r, acc_g, acc_b, 0.72 * fade)
            } else {
                rgba(255, 255, 255, 0.10 * fade)
            },
            0.9,
        );
        draw_popout_glyph(
            dc,
            second_r.left + 13.0,
            hdr_y + 11.0,
            if float_on {
                rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
            } else {
                rgba(226, 232, 240, 0.88 * fade)
            },
        );
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            "Float",
            rect(second_r.left + 20.0, second_r.top, second_r.right - 4.0, second_r.bottom),
            if float_on {
                rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
            } else {
                rgba(226, 232, 240, 0.90 * fade)
            },
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(app, cx, sc, second_r.left, second_r.top, float_w, 22.0, UiAction::WidgetsToggleFloatMode);
        }
    }

    let (eh, _) = app.control_anim(action_control_id(&UiAction::WidgetsToggleCustomize));
    fill_rounded(
        dc,
        edit_r,
        8.0,
        if edit_mode {
            rgba_f(acc_r, acc_g, acc_b, (0.24 + 0.14 * eh) * fade)
        } else {
            rgba(24, 24, 29, (0.86 + 0.12 * eh) * fade)
        },
    );
    stroke_rounded(
        dc,
        edit_r,
        8.0,
        if edit_mode {
            rgba_f(acc_r, acc_g, acc_b, 0.72 * fade)
        } else {
            rgba(255, 255, 255, 0.10 * fade)
        },
        0.9,
    );
    if edit_mode {
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            "Done",
            edit_r,
            rgba_f(acc_r, acc_g, acc_b, 0.98 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    } else {
        draw_pencil_tiny_glyph(dc, edit_r.left + 13.0, hdr_y + 11.0, rgba(226, 232, 240, 0.88 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            "Edit",
            rect(edit_r.left + 18.0, edit_r.top, edit_r.right - 4.0, edit_r.bottom),
            rgba(226, 232, 240, 0.90 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    }
    if interactive {
        push_hit(app, cx, sc, edit_r.left, edit_r.top, edit_w, 22.0, UiAction::WidgetsToggleCustomize);
    }

    let grid_x = x + 6.0;
    let grid_y = y + hdr_h + 4.0;
    let grid_w = (w - 16.0).max(200.0);
    let view_h = (h - hdr_h - 8.0).max(80.0);

    if interactive {
        app.widgets_grid_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            grid_x,
            grid_y,
            grid_x + grid_w,
            grid_y + view_h,
        ));
        app.widgets_scroll_bounds_dip = app.widgets_grid_bounds_dip;
    }

    let items = visible_docked_widget_items(&app.config.widgets, app.bt_battery_devices.len());
    if items.is_empty() {
        app.widgets_max_scroll = 0.0;
        app.widgets_grid_metrics = None;
        let (title_s, hint_s) = if detached_count > 0 {
            ("All Active Widgets Floating", "Click Dock All above or drag a desktop widget back into the Notch.")
        } else {
            ("No Widgets Enabled", "Enable widgets in Settings -> Widgets & Calendar.")
        };
        draw_empty_state(
            gpu,
            dc,
            rect(x + 16.0, grid_y + 2.0, x + w - 16.0, grid_y + view_h - 36.0),
            EmptyStateKind::WidgetsEmpty,
            title_s,
            hint_s,
            (acc_r, acc_g, acc_b),
            fade,
        );
        if detached_count > 0 {
            let btn_w = 166.0_f32;
            let bx = x + (w - btn_w) * 0.5;
            let by = grid_y + view_h * 0.62;
            let br = rect(bx, by, bx + btn_w, by + 28.0);
            fill_rounded(dc, br, 12.0, rgba(26, 26, 29, 0.96 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.body,
                "Dock All Widgets",
                br,
                rgba_f(acc_r, acc_g, acc_b, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive {
                push_hit(app, cx, sc, bx, by, btn_w, 28.0, UiAction::WidgetDockAll);
            }
        }
        return;
    }

    let (slots, max_scroll, metrics) =
        compute_bento_grid_layout(&items, grid_x, grid_y, grid_w, view_h, app.widgets_scroll);
    app.widgets_max_scroll = max_scroll;
    app.widgets_scroll = app.widgets_scroll.clamp(0.0, max_scroll);
    let scroll_y = app.widgets_scroll;
    if interactive {
        app.widgets_grid_metrics = Some((
            grid_x,
            grid_y,
            metrics.cell_w,
            metrics.cell_h,
            metrics.gap,
            metrics.cols,
        ));
    }

    // Update per-widget reflow springs
    let instant_reflow = app.is_ultra_battery_saver()
        || app.config.motion_preset == crate::config::MotionPreset::ReducedMotion;
    let pop_id = app.widget_pop_in_id.take();
    for slot in &slots {
        let anim = app.widget_card_anims.entry(slot.id).or_insert_with(|| {
            let pop_start = if pop_id == Some(slot.id) && !instant_reflow {
                0.84
            } else {
                1.0
            };
            WidgetCardAnim::new_at(slot.x, slot.y_unscrolled, slot.w, slot.h, pop_start)
        });
        if pop_id == Some(slot.id) && !instant_reflow {
            anim.pop_t.snap(0.84);
            anim.pop_t.set_target(1.0);
        }
        anim.set_target(slot.x, slot.y_unscrolled, slot.w, slot.h, instant_reflow);
    }

    let drag_opt = app.widget_drag;
    let resize_opt = app.widget_resize;
    let clip_r = rect(grid_x - 2.0, grid_y - 2.0, grid_x + grid_w + 4.0, grid_y + view_h + 2.0);
    dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

    let mut dragged_slot: Option<(BentoGridSlot, f32, f32, f32, f32)> = None;
    let mut resized_slot: Option<(BentoGridSlot, f32, f32, f32, f32)> = None;
    let allow_card_controls = interactive
        && drag_opt.is_none_or(|d| !d.dragging)
        && resize_opt.is_none();

    for slot in &slots {
        let (ax, ay_un, aw, ah, pop_sc) = app
            .widget_card_anims
            .get(&slot.id)
            .map(|a| (a.x.value, a.y.value, a.w.value.max(80.0), a.h.value.max(60.0), a.pop_t.value.clamp(0.75, 1.04)))
            .unwrap_or((slot.x, slot.y_unscrolled, slot.w, slot.h, 1.0));
        let ay = ay_un - scroll_y;

        if interactive {
            let (tl, tt, tr, tb) = scale_bounds_dip(
                app.notch_top_y_dip,
                cx,
                sc,
                slot.x,
                slot.y,
                slot.x + slot.w,
                slot.y + slot.h,
            );
            app.widget_target_slot_bounds_dip.push((slot.id, tl, tt, tr, tb));
            app.widget_slot_grid_coords.push((slot.id, slot.col, slot.row));
        }

        if ay + ah < grid_y || ay > grid_y + view_h {
            continue;
        }
        if interactive {
            let (dl, dt, dr, db) = scale_bounds_dip(
                app.notch_top_y_dip,
                cx,
                sc,
                ax,
                ay,
                ax + aw,
                ay + ah,
            );
            app.widget_slot_bounds_dip.push((slot.id, dl, dt, dr, db));
        }

        if let Some(drag) = drag_opt {
            if drag.dragging && drag.id == slot.id {
                dragged_slot = Some((*slot, ax, ay, aw, ah));
                let empty_r = rect(slot.x, slot.y, slot.x + slot.w, slot.y + slot.h);
                fill_rounded(dc, empty_r, 15.0, rgba(12, 12, 14, 0.72 * fade));
                stroke_dashed_rounded(
                    dc,
                    empty_r,
                    15.0,
                    rgba_f(acc_r, acc_g, acc_b, 0.45 * fade),
                    1.2,
                    gpu.dashed_stroke.as_ref(),
                );
                continue;
            }
        }
        if let Some(rz) = resize_opt {
            if rz.id == slot.id {
                resized_slot = Some((*slot, ax, ay, aw, ah));
            }
        }

        let card_r = rect(ax, ay, ax + aw, ay + ah);
        let card_tx = if (pop_sc - 1.0).abs() > 0.002 {
            scale_around_point(ax + aw * 0.5, ay + ah * 0.5, pop_sc) * base_tx
        } else {
            base_tx
        };
        draw_single_widget_card(
            gpu,
            dc,
            app,
            slot.id,
            Some(slot.span),
            cx,
            sc,
            card_r,
            card_tx,
            fade,
            allow_card_controls,
            false,
            false,
            if edit_mode { 0.0 } else { float_mode_t },
            edit_t,
            None,
        );
        dc.SetTransform(&card_tx);
        draw_edit_mode_card_overlay(
            gpu,
            dc,
            app,
            slot.id,
            slot.span,
            slot.col,
            slot.row,
            metrics.cols,
            cx,
            sc,
            card_r,
            edit_t,
            fade,
            allow_card_controls,
            (acc_r, acc_g, acc_b),
        );
        dc.SetTransform(&base_tx);
    }

    // Crisp translucent Ghost Preview Rectangle while resizing a widget card
    if let (Some(rz), Some((rslot, _, _, _, _))) = (resize_opt, resized_slot) {
        let c_span = rz.preview_span.cols().min(metrics.cols).max(1);
        let r_span = rz.preview_span.rows().clamp(1, 3);
        let p_col = rz.preview_col.min(metrics.cols.saturating_sub(c_span));
        let p_row = rz.preview_row;
        let gx_ghost = grid_x + p_col as f32 * (metrics.cell_w + metrics.gap);
        let gy_ghost = grid_y + p_row as f32 * (metrics.cell_h + metrics.gap) - scroll_y;
        let gw_ghost = c_span as f32 * metrics.cell_w + (c_span.saturating_sub(1) as f32) * metrics.gap;
        let gh_ghost = r_span as f32 * metrics.cell_h + (r_span.saturating_sub(1) as f32) * metrics.gap;
        let ghost_r = rect(gx_ghost, gy_ghost, gx_ghost + gw_ghost, gy_ghost + gh_ghost);
        fill_rounded(dc, ghost_r, 15.0, rgba_f(acc_r, acc_g, acc_b, 0.16 * fade));
        stroke_rounded(dc, ghost_r, 15.0, rgba_f(acc_r, acc_g, acc_b, 0.90 * fade), 1.6);
        let pill_r = rect(ghost_r.right - 46.0, ghost_r.top + 6.0, ghost_r.right - 8.0, ghost_r.top + 22.0);
        fill_rounded(dc, pill_r, 6.5, rgba(16, 16, 20, 0.96 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            rz.preview_span.label(),
            pill_r,
            rgba_f(acc_r, acc_g, acc_b, 0.98 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        let _ = rslot;
    }

    // Elevated dragged card following cursor
    if let (Some(drag), Some((dslot, ax, ay, aw, ah))) = (drag_opt.filter(|d| d.dragging), dragged_slot) {
        let dx = (drag.cur_x - drag.start_x) / sc.max(0.5);
        let dy = (drag.cur_y - drag.start_y) / sc.max(0.5);
        let d_cx = ax + aw * 0.5 + dx;
        let d_cy = ay + ah * 0.5 + dy;
        let drag_tx = Matrix3x2::translation(dx, dy)
            * scale_around_point(d_cx, d_cy, 1.03)
            * base_tx;
        let card_r = rect(ax, ay, ax + aw, ay + ah);
        draw_single_widget_card(
            gpu,
            dc,
            app,
            dslot.id,
            Some(dslot.span),
            cx,
            sc,
            card_r,
            drag_tx,
            fade * 0.95,
            false,
            false,
            false,
            0.0,
            edit_t,
            None,
        );
        dc.SetTransform(&drag_tx);
        stroke_rounded(
            dc,
            card_r,
            15.0,
            rgba_f(acc_r, acc_g, acc_b, 0.78 * fade),
            1.4,
        );
        dc.SetTransform(&base_tx);

        if drag.outside_notch {
            let bw = 204.0;
            let br = rect(x + (w - bw) * 0.5, grid_y + view_h - 24.0, x + (w + bw) * 0.5, grid_y + view_h - 4.0);
            fill_rounded(dc, br, 10.0, rgba(26, 26, 29, 0.96 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "Release outside to float on desktop",
                br,
                rgba_f(acc_r, acc_g, acc_b, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        }
    }

    dc.SetTransform(&base_tx);
    dc.PopAxisAlignedClip();

    if max_scroll > 1.0 {
        draw_oled_scrollbar(
            dc,
            app,
            cx,
            sc,
            OledScrollId::Widgets,
            x + w - 4.0,
            grid_y + 4.0,
            grid_y + view_h - 4.0,
            app.widgets_scroll,
            max_scroll,
            view_h,
            fade,
            Some((acc_r, acc_g, acc_b)),
        );
    }
}
