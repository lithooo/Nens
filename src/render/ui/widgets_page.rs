#![allow(unused_imports, dead_code)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE,
    D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND, D2D1_ELLIPSE, D2D1_LINE_JOIN_ROUND,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, IDWriteTypography, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows_numerics::{Matrix3x2, Vector2};

use crate::app::{
    action_control_id, get_tick_ms, AppState, NotchLifecycle, OledScrollId, UiAction,
    WidgetDragState,
};
use crate::config::{NotchPowerMode, WidgetId, WidgetSlotConfig};
use crate::render::geometry::{rgba, rgba_f};
use crate::render::gpu::GpuRenderer;
use crate::util::spring::lerp;
use crate::widgets::audio_power::WindowsPowerPlan;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WidgetGridSlot {
    pub index: usize,
    pub id: WidgetId,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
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

/// Computes aligned Snap-Grid Bento rectangles inside `(gx, gy, gw, view_h)` for `visible`.
/// Automatically balances partial final rows (e.g. 3 -> 2+1 full, 5 -> 3+2 half, 7 -> 3+3+1 full)
/// so the Bento layout never leaves awkward blank holes.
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
        // Open box + outward NE arrow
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
        // Top notch silhouette bar + upward dock arrow
        fill_rounded(dc, rect(cx - 5.0, cy - 4.2, cx + 5.0, cy - 2.2), 1.0, col);
        dc.DrawLine(Vector2::new(cx, cy + 4.2), Vector2::new(cx, cy - 0.2), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 2.8, cy + 1.8), Vector2::new(cx, cy - 0.8), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 2.8, cy + 1.8), Vector2::new(cx, cy - 0.8), &*br, 1.35, None);
    }
}

pub(crate) unsafe fn draw_pin_tiny_glyph(dc: &ID2D1DeviceContext, cx: f32, cy: f32, active: bool, col: D2D1_COLOR_F) {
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

fn push_widget_hit_notch(
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: UiAction,
    hits: Option<&mut Vec<FloatingWidgetHit>>,
) {
    if let Some(hlist) = hits {
        hlist.push(FloatingWidgetHit { x, y, w, h, action });
    } else {
        push_hit(app, cx, sc, x, y, w, h, action);
    }
}

pub(crate) unsafe fn draw_widget_card_core(
    dc: &ID2D1DeviceContext,
    caption_fmt: &IDWriteTextFormat,
    small_fmt: &IDWriteTextFormat,
    title_fmt: &IDWriteTextFormat,
    hero_fmt: &IDWriteTextFormat,
    snap: &WidgetCardSnapshot,
    id: WidgetId,
    card_r: D2D_RECT_F,
    fade: f32,
    is_hovered: bool,
    floating_mode: bool,
    _always_on_top: bool,
    tnum_ctx: Option<(&IDWriteFactory, Option<&IDWriteTypography>)>,
) -> Vec<FloatingWidgetHit> {
    let mut hits = Vec::new();
    let tw = (card_r.right - card_r.left).max(120.0);
    let th = (card_r.bottom - card_r.top).max(74.0);
    let compact = tw < 210.0;
    let (acc_r, acc_g, acc_b) = snap.accent_rgb;

    let card_bg = if is_hovered {
        rgba(22, 22, 25, 0.98 * fade)
    } else {
        rgba(18, 18, 20, 0.96 * fade)
    };
    fill_rounded(dc, card_r, 15.0, card_bg);

    let title_right_pad = if is_hovered && !floating_mode { 36.0 } else if id == WidgetId::Clock { 28.0 } else { 12.0 };
    // Register card-body fallback hit target so clicks inside non-control card areas never emit missing-hit misses
    hits.push(FloatingWidgetHit {
        x: card_r.left,
        y: card_r.top,
        w: tw,
        h: th,
        action: UiAction::NoOp,
    });
    if !floating_mode || id != WidgetId::Clock {
        draw_text_aligned(
            dc,
            caption_fmt,
            if compact { id.short_label() } else { id.label() },
            rect(
                card_r.left + 12.0,
                card_r.top + 7.0,
                card_r.right - title_right_pad,
                card_r.top + 21.0,
            ),
            rgba(255, 255, 255, 0.56 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
    }

    match id {
        WidgetId::Weather => {
            if let Some(w_snap) = &snap.local_weather {
                let (w_disp, w_unit, w_cond) =
                    format_weather_card_texts(w_snap.temp_c, &w_snap.label, false);
                let left_split = card_r.left + (tw * 0.48).max(74.0);
                let w_rect = rect(
                    card_r.left + 12.0,
                    card_r.top + 21.0,
                    left_split - 18.0,
                    card_r.bottom - 20.0,
                );
                let w_fmt = if compact { title_fmt } else { hero_fmt };
                if let Some((dw, tn)) = tnum_ctx {
                    draw_text_tabular_raw(dw, tn, dc, w_fmt, &w_disp, w_rect, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                } else {
                    draw_text_aligned(dc, w_fmt, &w_disp, w_rect, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                }
                let unit_x = (card_r.left + 12.0 + (w_disp.len() as f32 * if compact { 10.0 } else { 13.0 })).min(left_split - 18.0);
                draw_text_aligned(
                    dc,
                    caption_fmt,
                    &w_unit,
                    rect(unit_x, card_r.top + 25.0, unit_x + 22.0, card_r.top + 40.0),
                    rgba(147, 197, 253, 0.78 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                draw_text_aligned(
                    dc,
                    small_fmt,
                    &w_cond,
                    rect(
                        card_r.left + (tw * 0.46).max(74.0),
                        card_r.top + 24.0,
                        card_r.right - 12.0,
                        card_r.bottom - 20.0,
                    ),
                    rgba(147, 197, 253, 0.95 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            } else {
                draw_text_aligned(
                    dc,
                    small_fmt,
                    "Tap to fetch weather",
                    rect(
                        card_r.left + 12.0,
                        card_r.top + 24.0,
                        card_r.right - 12.0,
                        card_r.bottom - 20.0,
                    ),
                    rgba(255, 255, 255, 0.68 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
            }
            let city_lbl = if snap.prayer_city.trim().is_empty() {
                "Auto Location".to_string()
            } else {
                snap.prayer_city.clone()
            };
            draw_text_aligned(
                dc,
                caption_fmt,
                &format!("{city_lbl} · Refresh"),
                rect(card_r.left + 12.0, card_r.bottom - 20.0, card_r.right - 12.0, card_r.bottom - 6.0),
                rgba(255, 255, 255, 0.46 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            hits.push(FloatingWidgetHit {
                x: card_r.left + 6.0,
                y: card_r.top + 20.0,
                w: (tw - 12.0).max(40.0),
                h: (th - 24.0).max(24.0),
                action: UiAction::WidgetRefreshWeather,
            });
        }
        WidgetId::Clock => {
            let st = unsafe { GetLocalTime() };
            let min = st.wMinute;
            let day_frac = ((st.wHour as f32 * 60.0 + min as f32) / 1440.0).clamp(0.0, 1.0);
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
            let date_str = format!("{weekday}, {month} {}", st.wDay);
            let ind_cx = card_r.right - (if is_hovered && !floating_mode { 36.0 } else { 16.0 });
            let ind_cy = card_r.top + 14.0;
            if floating_mode {
                draw_text_aligned(
                    dc,
                    caption_fmt,
                    "Clock",
                    rect(card_r.left + 12.0, card_r.top + 7.0, ind_cx - 12.0, card_r.top + 21.0),
                    rgba(255, 255, 255, 0.56 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
            }
            if is_daytime {
                if let Some(br) = solid_brush(dc, rgba(251, 191, 36, 0.92 * fade)) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(ind_cx, ind_cy), radiusX: 3.1, radiusY: 3.1 }, &*br);
                }
            } else if let (Some(mbr), Some(bbr)) = (
                solid_brush(dc, rgba(147, 197, 253, 0.92 * fade)),
                solid_brush(dc, rgba(18, 18, 20, 0.98 * fade)),
            ) {
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(ind_cx, ind_cy), radiusX: 4.5, radiusY: 4.5 }, &*mbr);
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(ind_cx + 2.0, ind_cy - 1.2), radiusX: 3.7, radiusY: 3.7 }, &*bbr);
            }

            let clk_top = card_r.top + 20.0;
            let meta_top = card_r.bottom - 29.0;
            let clk_r = rect(card_r.left + 12.0, clk_top, card_r.right - 38.0, (meta_top - 1.0).max(clk_top + 22.0));
            let clk_fmt = if compact { title_fmt } else { hero_fmt };
            if let Some((dw, tn)) = tnum_ctx {
                draw_text_tabular_raw(dw, tn, dc, clk_fmt, &clock_str, clk_r, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            } else {
                draw_text_aligned(dc, clk_fmt, &clock_str, clk_r, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            }
            if let Some(mer) = meridiem_opt {
                draw_text_aligned(
                    dc,
                    small_fmt,
                    mer,
                    rect(card_r.right - 40.0, clk_top + 2.0, card_r.right - 12.0, (meta_top - 1.0).max(clk_top + 22.0)),
                    rgba(255, 255, 255, 0.62 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            }
            // Dedicated date metadata line safely below hero clock & above day progress bar (zero header overlap)
            draw_text_aligned(
                dc,
                caption_fmt,
                &date_str,
                rect(card_r.left + 12.0, meta_top, card_r.right - 12.0, meta_top + 14.0),
                rgba(226, 232, 240, 0.78 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let bar_l = card_r.left + 12.0;
            let bar_r = card_r.right - 12.0;
            let bar_y = card_r.bottom - 10.0;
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
            let cell_w = (tw - 14.0) / 4.0;
            let ring_r = ((th - 58.0) * 0.27).clamp(9.0, 13.5);
            let content_top = card_r.top + 22.0;
            let footer_top = card_r.bottom - 16.0;
            let group_h = ring_r * 2.0 + 14.0;
            let group_top = content_top + ((footer_top - content_top - group_h).max(1.0)) * 0.5;
            let ring_cy = group_top + ring_r;
            let label_top = ring_cy + ring_r + 2.0;
            for (vi, (lbl, pct_opt, col)) in vitals_items.into_iter().enumerate() {
                let vcx = card_r.left + 7.0 + cell_w * (vi as f32 + 0.5);
                let frac = pct_opt.map(|p| p as f32 / 100.0).unwrap_or(0.0);
                draw_vital_ring(dc, vcx, ring_cy, ring_r, frac, rgba(255, 255, 255, 0.11 * fade), col);
                let val_str = pct_opt.map(|p| format!("{p}%")).unwrap_or_else(|| "--".into());
                let half_vw = (cell_w * 0.48).max(18.0);
                let vr = rect(vcx - half_vw, ring_cy - 6.5, vcx + half_vw, ring_cy + 6.5);
                if let Some((dw, tn)) = tnum_ctx {
                    draw_text_tabular_raw(dw, tn, dc, caption_fmt, &val_str, vr, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                } else {
                    draw_text_aligned(dc, caption_fmt, &val_str, vr, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                }
                draw_text_aligned(
                    dc,
                    caption_fmt,
                    lbl,
                    rect(vcx - half_vw, label_top, vcx + half_vw, (label_top + 12.0).min(footer_top - 1.0)),
                    rgba(255, 255, 255, 0.54 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
            }
            let nens_usage_str = if let Some((ram_mb, cpu_t, gpu_t)) = snap.system_stats {
                let cpu_pct = (cpu_t as f32 / 10.0).max(0.0);
                if compact {
                    format!("Nens: {ram_mb} MB · {cpu_pct:.1}% CPU")
                } else {
                    let gpu_pct = (gpu_t as f32 / 10.0).max(0.0);
                    format!("Nens: {ram_mb} MB RAM · {cpu_pct:.1}% CPU · {gpu_pct:.1}% GPU")
                }
            } else {
                "Nens: sampling usage...".to_string()
            };
            let usage_r = rect(card_r.left + 10.0, footer_top, card_r.right - 10.0, card_r.bottom - 4.0);
            if let Some((dw, tn)) = tnum_ctx {
                draw_text_tabular_raw(dw, tn, dc, caption_fmt, &nens_usage_str, usage_r, rgba(161, 161, 170, 0.88 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            } else {
                draw_text_aligned(dc, caption_fmt, &nens_usage_str, usage_r, rgba(161, 161, 170, 0.88 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            }
        }
        WidgetId::QuickActions => {
            let qa_pad = 9.0;
            let qa_gap = 6.0;
            let btn_w = (tw - qa_pad * 2.0 - qa_gap) * 0.5;
            let btn_h = ((th - 31.0 - qa_gap) * 0.5).clamp(21.0, 34.0);
            let q_items: [(&str, bool, D2D1_COLOR_F, UiAction); 4] = [
                (
                    if snap.mic_muted { "Mic Muted" } else { "Mute Mic" },
                    snap.mic_muted,
                    rgba(245, 158, 11, fade),
                    UiAction::ToggleSystemMicMute,
                ),
                (
                    "Lock PC",
                    false,
                    rgba(148, 163, 184, fade),
                    UiAction::WidgetLockPc,
                ),
                (
                    if snap.deep_focus_active { "DND On" } else { "DND Off" },
                    snap.deep_focus_active,
                    rgba(167, 139, 250, fade),
                    UiAction::WidgetToggleDnd,
                ),
                (
                    if btn_w < 74.0 { "BT" } else { "Bluetooth" },
                    false,
                    rgba(96, 165, 250, fade),
                    UiAction::WidgetOpenBluetooth,
                ),
            ];
            for (qi, (qlbl, qon, qcol, qact)) in q_items.into_iter().enumerate() {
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
                draw_text_aligned(
                    dc,
                    if btn_w < 92.0 { caption_fmt } else { small_fmt },
                    qlbl,
                    rect(br.left + 4.0, br.top, br.right - 4.0, br.bottom),
                    if qon {
                        rgba(255, 255, 255, 0.98 * fade)
                    } else {
                        rgba(226, 232, 240, 0.86 * fade)
                    },
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                hits.push(FloatingWidgetHit {
                    x: bx,
                    y: by,
                    w: btn_w,
                    h: btn_h,
                    action: qact,
                });
            }
        }
        WidgetId::PowerPerformance => {
            let pad_x = if tw < 200.0 { 7.0 } else { 10.0 };
            let gap = if tw < 200.0 { 3.5 } else { 5.0 };
            let seg_w = ((tw - pad_x * 2.0 - gap * 2.0) / 3.0).max(40.0);
            let seg_y = card_r.top + 24.0;
            let seg_h = ((th - 62.0) * 0.54).clamp(22.0, 28.0);
            for (pi, plan) in WindowsPowerPlan::SELECTABLE.into_iter().enumerate() {
                let bx = card_r.left + pad_x + pi as f32 * (seg_w + gap);
                let br = rect(bx, seg_y, bx + seg_w, seg_y + seg_h);
                let active = snap.windows_power_plan == plan;
                let bg = if active {
                    rgba_f(acc_r, acc_g, acc_b, 0.28 * fade)
                } else {
                    rgba(26, 26, 29, 0.96 * fade)
                };
                fill_rounded(dc, br, 8.5, bg);
                let short = match plan {
                    WindowsPowerPlan::PowerSaver => "Saver",
                    WindowsPowerPlan::Balanced => "Balanced",
                    WindowsPowerPlan::HighPerformance => "High Perf",
                    WindowsPowerPlan::Custom => "Custom",
                };
                draw_text_aligned(
                    dc,
                    caption_fmt,
                    short,
                    rect(br.left + 2.0, br.top, br.right - 2.0, br.bottom),
                    if active {
                        rgba(255, 255, 255, 0.98 * fade)
                    } else {
                        rgba(220, 224, 232, 0.84 * fade)
                    },
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                hits.push(FloatingWidgetHit {
                    x: bx,
                    y: seg_y,
                    w: seg_w,
                    h: seg_h,
                    action: UiAction::WidgetSetPowerPlan(plan),
                });
            }

            let eff_mode = snap.effective_power_mode;
            let cycle_top = (seg_y + seg_h + 7.0).min(card_r.bottom - 29.0);
            let cycle_r = rect(card_r.left + pad_x, cycle_top, card_r.right - pad_x, card_r.bottom - 8.0);
            let mode_col = match eff_mode {
                NotchPowerMode::Normal => rgba(96, 165, 250, 0.95 * fade),
                NotchPowerMode::Light => rgba(52, 211, 153, 0.95 * fade),
                NotchPowerMode::UltraBatterySaver => rgba(251, 191, 36, 0.95 * fade),
            };
            let cycle_lbl = match eff_mode {
                NotchPowerMode::Normal => "Normal Power (tap to cycle)",
                NotchPowerMode::Light => "Light Power (tap to cycle)",
                NotchPowerMode::UltraBatterySaver => "Ultra Saver (tap to cycle)",
            };
            fill_rounded(dc, cycle_r, 8.5, rgba(24, 24, 28, 0.96 * fade));
            stroke_rounded(dc, cycle_r, 8.5, rgba(255, 255, 255, 0.08 * fade), 0.9);
            draw_text_aligned(
                dc,
                caption_fmt,
                cycle_lbl,
                rect(cycle_r.left + 6.0, cycle_r.top, cycle_r.right - 6.0, cycle_r.bottom),
                mode_col,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            hits.push(FloatingWidgetHit {
                x: cycle_r.left,
                y: cycle_r.top,
                w: cycle_r.right - cycle_r.left,
                h: cycle_r.bottom - cycle_r.top,
                action: UiAction::WidgetCycleNotchPowerMode,
            });
        }
        WidgetId::ConnectedDevicesBattery => {
            let max_rows = if th >= 110.0 { 3 } else { 2 };
            let list_top = card_r.top + 24.0;
            let row_h = ((card_r.bottom - 8.0 - list_top) / max_rows as f32).clamp(16.0, 24.0);
            for (di, dev) in snap.bt_battery_devices.iter().take(max_rows).enumerate() {
                let ry = list_top + di as f32 * row_h;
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
                    caption_fmt,
                    &dev.name,
                    rect(card_r.left + 12.0, ry, card_r.right - 52.0, ry + row_h - 4.0),
                    rgba(244, 244, 248, 0.92 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                let pct_r = rect(card_r.right - 48.0, ry, card_r.right - 12.0, ry + row_h - 4.0);
                if let Some((dw, tn)) = tnum_ctx {
                    draw_text_tabular_raw(dw, tn, dc, caption_fmt, &format!("{pct}%"), pct_r, col, DWRITE_TEXT_ALIGNMENT_TRAILING, true);
                } else {
                    draw_text_aligned(dc, caption_fmt, &format!("{pct}%"), pct_r, col, DWRITE_TEXT_ALIGNMENT_TRAILING, true);
                }
                let bar_y = ry + row_h - 5.0;
                let bar_w = (tw - 24.0).max(20.0);
                fill_rounded(
                    dc,
                    rect(card_r.left + 12.0, bar_y, card_r.right - 12.0, bar_y + 2.5),
                    1.2,
                    rgba(255, 255, 255, 0.10 * fade),
                );
                fill_rounded(
                    dc,
                    rect(card_r.left + 12.0, bar_y, card_r.left + 12.0 + bar_w * (pct as f32 / 100.0), bar_y + 2.5),
                    1.2,
                    col,
                );
            }
        }
        WidgetId::CodingAgentsDevStatus => {
            let ds = &snap.dev_agent_status;
            let now_tick = get_tick_ms();
            let sess_secs = now_tick.saturating_sub(snap.app_session_start_ms) / 1000;
            let sess_mins = sess_secs / 60;
            let sess_rem = sess_secs % 60;
            let pad_x = 12.0;
            let pill_y = card_r.top + 25.0;
            let chip_w = ((tw - pad_x * 2.0 - 6.0) * 0.5).max(52.0);
            let agy_r = rect(card_r.left + pad_x, pill_y, card_r.left + pad_x + chip_w, pill_y + 20.0);
            let cargo_r = rect(agy_r.right + 6.0, pill_y, card_r.right - pad_x, pill_y + 20.0);
            fill_rounded(
                dc,
                agy_r,
                8.0,
                if ds.agy_running {
                    rgba(52, 211, 153, 0.24 * fade)
                } else {
                    rgba(26, 26, 29, 0.94 * fade)
                },
            );
            fill_rounded(
                dc,
                cargo_r,
                8.0,
                if ds.cargo_running {
                    rgba(96, 165, 250, 0.24 * fade)
                } else {
                    rgba(26, 26, 29, 0.94 * fade)
                },
            );
            draw_text_aligned(
                dc,
                caption_fmt,
                if ds.agy_running { "agy ● Live" } else { "agy Idle" },
                agy_r,
                if ds.agy_running { rgba(167, 243, 208, 0.98 * fade) } else { rgba(255, 255, 255, 0.58 * fade) },
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            draw_text_aligned(
                dc,
                caption_fmt,
                if ds.cargo_running { "cargo ● Run" } else { "cargo Idle" },
                cargo_r,
                if ds.cargo_running { rgba(147, 197, 253, 0.98 * fade) } else { rgba(255, 255, 255, 0.58 * fade) },
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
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
            draw_text_aligned(
                dc,
                caption_fmt,
                &note_lbl,
                rect(card_r.left + pad_x, pill_y + 24.0, card_r.right - pad_x, card_r.bottom - 18.0),
                rgba(228, 228, 236, 0.84 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let timer_str = if ds.active_elapsed_secs > 0 {
                format!("Active {}s · Session {:02}:{:02}", ds.active_elapsed_secs, sess_mins, sess_rem)
            } else {
                format!("Session timer {:02}:{:02}", sess_mins, sess_rem)
            };
            let t_r = rect(card_r.left + pad_x, card_r.bottom - 18.0, card_r.right - pad_x, card_r.bottom - 5.0);
            if let Some((dw, tn)) = tnum_ctx {
                draw_text_tabular_raw(dw, tn, dc, caption_fmt, &timer_str, t_r, rgba(161, 161, 175, 0.82 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            } else {
                draw_text_aligned(dc, caption_fmt, &timer_str, t_r, rgba(161, 161, 175, 0.82 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            }
        }
        WidgetId::QuickNotesScratchpad => {
            let mut lines: Vec<String> = Vec::new();
            let qn = snap.notes_doc.quick_note.trim();
            if !qn.is_empty() {
                for l in qn.lines().take(2) {
                    let t = l.trim();
                    if !t.is_empty() {
                        lines.push(t.to_string());
                    }
                }
            }
            for item in snap.notes_doc.items.iter().filter(|i| !i.deleted && !i.checked) {
                if lines.len() >= 3 {
                    break;
                }
                lines.push(format!("• {}", item.text.trim()));
            }
            let preview_body = if lines.is_empty() {
                "No quick notes yet.\nClick to open Scratchpad in Shelf.".to_string()
            } else {
                lines.join("\n")
            };
            draw_text_aligned(
                dc,
                caption_fmt,
                &preview_body,
                rect(card_r.left + 12.0, card_r.top + 24.0, card_r.right - 12.0, card_r.bottom - 18.0),
                rgba(244, 244, 248, 0.88 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
            );
            draw_text_aligned(
                dc,
                caption_fmt,
                "Open in Shelf -> Notes",
                rect(card_r.left + 12.0, card_r.bottom - 18.0, card_r.right - 12.0, card_r.bottom - 5.0),
                rgba_f(acc_r, acc_g, acc_b, 0.88 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            hits.push(FloatingWidgetHit {
                x: card_r.left + 6.0,
                y: card_r.top + 22.0,
                w: (tw - 12.0).max(40.0),
                h: (th - 26.0).max(20.0),
                action: UiAction::WidgetOpenQuickNotes,
            });
        }
    }

    if !floating_mode && is_hovered {
        let bx = card_r.right - 22.0;
        let by = card_r.top + 5.0;
        let br = rect(bx, by, bx + 17.0, by + 17.0);
        fill_rounded(dc, br, 6.0, rgba(26, 26, 29, 0.94 * fade));
        draw_popout_glyph(dc, bx + 8.5, by + 8.5, rgba(244, 244, 248, 0.92 * fade));
        hits.push(FloatingWidgetHit {
            x: bx - 2.0,
            y: by - 2.0,
            w: 21.0,
            h: 21.0,
            action: UiAction::WidgetDetach(id),
        });
    }
    hits
}

pub(crate) unsafe fn draw_single_widget_card(
    gpu: &mut GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    id: WidgetId,
    cx: f32,
    sc: f32,
    card_r: D2D_RECT_F,
    base_tx: Matrix3x2,
    fade: f32,
    interactive: bool,
    floating_mode: bool,
    floating_hovered: bool,
    always_on_top: bool,
    floating_hits: Option<&mut Vec<FloatingWidgetHit>>,
) {
    let snap = WidgetCardSnapshot::from_app(app);
    let is_hovered = if floating_mode {
        floating_hovered
    } else {
        app.hovered_widget_id == Some(id) && app.widget_drag.as_ref().is_none_or(|d| !d.dragging)
    };
    dc.SetTransform(&base_tx);
    let hits = draw_widget_card_core(
        dc,
        &gpu.styles.caption,
        &gpu.styles.small,
        &gpu.styles.title,
        &gpu.styles.hero,
        &snap,
        id,
        card_r,
        fade,
        is_hovered,
        floating_mode,
        always_on_top,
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

unsafe fn draw_pencil_tiny_glyph(dc: &ID2D1DeviceContext, cx: f32, cy: f32, col: D2D1_COLOR_F) {
    if let Some(br) = solid_brush(dc, col) {
        dc.DrawLine(Vector2::new(cx - 3.6, cy + 3.6), Vector2::new(cx + 2.8, cy - 2.8), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 1.4, cy - 4.0), Vector2::new(cx + 4.0, cy - 1.4), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 4.0, cy + 4.0), Vector2::new(cx - 1.6, cy + 3.8), &*br, 1.2, None);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_widgets_customize_grid(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    grid_x: f32,
    grid_y: f32,
    grid_w: f32,
    view_h: f32,
    fade: f32,
    interactive: bool,
    acc: (f32, f32, f32),
) {
    let mut cfg_widgets = app.config.widgets.clone();
    if cfg_widgets.is_empty() {
        cfg_widgets = WidgetId::ALL.iter().copied().map(WidgetSlotConfig::new).collect();
    }
    let gap = 8.0_f32;
    let cols: usize = if grid_w >= 410.0 { 2 } else { 1 };
    let card_w = ((grid_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(160.0);
    let card_h = 54.0_f32;
    let rows_total = cfg_widgets.len().div_ceil(cols);
    let total_h = rows_total as f32 * card_h + rows_total.saturating_sub(1) as f32 * gap;
    let max_scroll = (total_h - view_h).max(0.0);
    app.widgets_max_scroll = max_scroll;
    app.widgets_scroll = app.widgets_scroll.clamp(0.0, max_scroll);
    let scroll_y = app.widgets_scroll;

    let clip_r = rect(grid_x - 2.0, grid_y - 2.0, grid_x + grid_w + 4.0, grid_y + view_h + 2.0);
    dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

    let count = cfg_widgets.len();
    for (idx, wc) in cfg_widgets.iter().enumerate() {
        let row = idx / cols;
        let col = idx % cols;
        let rx = grid_x + col as f32 * (card_w + gap);
        let ry = grid_y + row as f32 * (card_h + gap) - scroll_y;
        if ry + card_h < grid_y || ry > grid_y + view_h {
            continue;
        }
        let cr = rect(rx, ry, rx + card_w, ry + card_h);
        fill_rounded(
            dc,
            cr,
            12.0,
            if wc.enabled {
                rgba(20, 20, 24, 0.96 * fade)
            } else {
                rgba(14, 14, 16, 0.88 * fade)
            },
        );
        stroke_rounded(
            dc,
            cr,
            12.0,
            if wc.enabled {
                rgba(255, 255, 255, 0.08 * fade)
            } else {
                rgba(255, 255, 255, 0.04 * fade)
            },
            0.9,
        );
        if interactive {
            push_hit(app, cx, sc, rx, ry, card_w, card_h, UiAction::NoOp);
        }

        let tog_w = 34.0_f32;
        let tog_h = 18.0_f32;
        let tog_x = cr.right - 10.0 - tog_w;
        let tog_y = cr.top + (card_h - tog_h) * 0.5;
        let btn_sz = 20.0_f32;
        let down_x = tog_x - 8.0 - btn_sz;
        let up_x = down_x - 4.0 - btn_sz;
        let btn_y = cr.top + (card_h - btn_sz) * 0.5;

        let sub = match (wc.id, wc.detached) {
            (WidgetId::ConnectedDevicesBattery, true) => "Floating · Auto-hides without BT battery",
            (WidgetId::ConnectedDevicesBattery, false) => "Auto-hides without Bluetooth battery",
            (_, true) => "Currently floating on desktop",
            (_, false) if wc.enabled => "Visible in Bento grid",
            _ => "Hidden from Bento grid",
        };
        let text_r = up_x - 8.0;
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            wc.id.label(),
            rect(cr.left + 12.0, cr.top + 8.0, text_r, cr.top + 26.0),
            if wc.enabled {
                rgba(244, 246, 252, 0.96 * fade)
            } else {
                rgba(161, 161, 170, 0.72 * fade)
            },
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            sub,
            rect(cr.left + 12.0, cr.top + 28.0, text_r, cr.bottom - 8.0),
            rgba(148, 163, 184, 0.74 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );

        let can_up = idx > 0;
        let can_dn = idx + 1 < count;
        let up_r = rect(up_x, btn_y, up_x + btn_sz, btn_y + btn_sz);
        let dn_r = rect(down_x, btn_y, down_x + btn_sz, btn_y + btn_sz);
        fill_rounded(dc, up_r, 6.0, rgba(28, 28, 34, if can_up { 0.92 * fade } else { 0.40 * fade }));
        fill_rounded(dc, dn_r, 6.0, rgba(28, 28, 34, if can_dn { 0.92 * fade } else { 0.40 * fade }));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "<",
            up_r,
            rgba(226, 232, 240, if can_up { 0.92 * fade } else { 0.28 * fade }),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            ">",
            dn_r,
            rgba(226, 232, 240, if can_dn { 0.92 * fade } else { 0.28 * fade }),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );

        let tr = rect(tog_x, tog_y, tog_x + tog_w, tog_y + tog_h);
        fill_rounded(
            dc,
            tr,
            9.0,
            if wc.enabled {
                rgba_f(acc.0, acc.1, acc.2, 0.88 * fade)
            } else {
                rgba(44, 44, 52, 0.92 * fade)
            },
        );
        let knob_x = if wc.enabled { tr.right - 15.0 } else { tr.left + 3.0 };
        fill_rounded(dc, rect(knob_x, tr.top + 3.0, knob_x + 12.0, tr.top + 15.0), 6.0, rgba(255, 255, 255, 0.98 * fade));

        if interactive {
            if can_up && ry >= grid_y - 4.0 && ry + card_h <= grid_y + view_h + 4.0 {
                push_hit(app, cx, sc, up_x, btn_y, btn_sz, btn_sz, UiAction::WidgetMoveOrder(wc.id, -1));
            }
            if can_dn && ry >= grid_y - 4.0 && ry + card_h <= grid_y + view_h + 4.0 {
                push_hit(app, cx, sc, down_x, btn_y, btn_sz, btn_sz, UiAction::WidgetMoveOrder(wc.id, 1));
            }
            if ry >= grid_y - 4.0 && ry + card_h <= grid_y + view_h + 4.0 {
                push_hit(app, cx, sc, tog_x - 2.0, tog_y - 2.0, tog_w + 4.0, tog_h + 4.0, UiAction::WidgetToggleEnabled(wc.id));
            }
        }
    }

    dc.PopAxisAlignedClip();

    if max_scroll > 1.0 {
        draw_oled_scrollbar(
            dc,
            app,
            cx,
            sc,
            OledScrollId::Widgets,
            grid_x + grid_w + 2.0,
            grid_y + 4.0,
            grid_y + view_h - 4.0,
            app.widgets_scroll,
            max_scroll,
            view_h,
            fade,
            Some(acc),
        );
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
    let customize_mode = app.widgets_customize_mode;

    // Slim Widgets Tab Header Strip (Title + optional Dock All + Edit/Done pill)
    let hdr_h = 24.0_f32;
    let hdr_y = y + 2.0;
    let edit_w = if customize_mode { 62.0 } else { 64.0 };
    let edit_r = rect(x + w - 8.0 - edit_w, hdr_y, x + w - 8.0, hdr_y + 22.0);
    let dock_w = 72.0_f32;
    let show_dock_all = detached_count > 0 && !customize_mode;
    let dock_r = rect(edit_r.left - 6.0 - dock_w, hdr_y, edit_r.left - 6.0, hdr_y + 22.0);
    let title_right = if show_dock_all { dock_r.left - 8.0 } else { edit_r.left - 8.0 };

    if customize_mode {
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            "Customize Widgets",
            rect(x + 8.0, hdr_y, x + 150.0, hdr_y + 22.0),
            rgba(244, 246, 252, 0.96 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Toggle cards & reorder layout",
            rect(x + 152.0, hdr_y + 1.0, title_right, hdr_y + 22.0),
            rgba(148, 163, 184, 0.78 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
    } else {
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            "Widgets",
            rect(x + 8.0, hdr_y, title_right, hdr_y + 22.0),
            rgba(244, 246, 252, 0.92 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
    }

    if show_dock_all {
        fill_rounded(dc, dock_r, 8.0, rgba(24, 24, 29, 0.94 * fade));
        stroke_rounded(dc, dock_r, 8.0, rgba(255, 255, 255, 0.08 * fade), 0.85);
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Dock All",
            dock_r,
            rgba(226, 232, 240, 0.90 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(app, cx, sc, dock_r.left, dock_r.top, dock_w, 22.0, UiAction::WidgetDockAll);
        }
    }

    let (eh, _) = app.control_anim(action_control_id(&UiAction::WidgetsToggleCustomize));
    fill_rounded(
        dc,
        edit_r,
        8.0,
        if customize_mode {
            rgba_f(acc_r, acc_g, acc_b, (0.24 + 0.14 * eh) * fade)
        } else {
            rgba(24, 24, 29, (0.86 + 0.12 * eh) * fade)
        },
    );
    stroke_rounded(
        dc,
        edit_r,
        8.0,
        if customize_mode {
            rgba_f(acc_r, acc_g, acc_b, 0.72 * fade)
        } else {
            rgba(255, 255, 255, 0.10 * fade)
        },
        0.9,
    );
    if customize_mode {
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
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
            &gpu.styles.caption,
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

    if customize_mode {
        draw_widgets_customize_grid(
            gpu,
            dc,
            app,
            cx,
            sc,
            grid_x,
            grid_y,
            grid_w,
            view_h,
            fade,
            interactive,
            (acc_r, acc_g, acc_b),
        );
        return;
    }

    let visible = visible_docked_widgets(&app.config.widgets, app.bt_battery_devices.len());
    if visible.is_empty() {
        app.widgets_max_scroll = 0.0;
        let (title_s, hint_s) = if detached_count > 0 {
            ("All Active Widgets Floating", "Dock individual cards or click Dock All to return desktop widgets.")
        } else {
            ("No Widgets Enabled", "Click Edit above to enable Weather, Clock, Vitals, or Quick Actions.")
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
        let btn_w = 166.0_f32;
        let bx = x + (w - btn_w) * 0.5;
        let by = grid_y + view_h * 0.62;
        let br = rect(bx, by, bx + btn_w, by + 28.0);
        fill_rounded(dc, br, 12.0, rgba(26, 26, 29, 0.96 * fade));
        let (btn_lbl, btn_act) = if detached_count > 0 {
            ("Dock All Widgets", UiAction::WidgetDockAll)
        } else {
            ("Customize Widgets", UiAction::WidgetsToggleCustomize)
        };
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            btn_lbl,
            br,
            rgba_f(acc_r, acc_g, acc_b, 0.96 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(app, cx, sc, bx, by, btn_w, 28.0, btn_act);
        }
        return;
    }

    let (slots, max_scroll) =
        compute_widget_grid_slots(&visible, grid_x, grid_y, grid_w, view_h, app.widgets_scroll);
    app.widgets_max_scroll = max_scroll;
    app.widgets_scroll = app.widgets_scroll.clamp(0.0, max_scroll);

    let drag_opt = app.widget_drag;
    let clip_r = rect(grid_x - 2.0, grid_y - 2.0, grid_x + grid_w + 4.0, grid_y + view_h + 2.0);
    dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

    let mut dragged_slot: Option<WidgetGridSlot> = None;
    for slot in &slots {
        if slot.y + slot.h < grid_y || slot.y > grid_y + view_h {
            continue;
        }
        if interactive {
            let (dl, dt, dr, db) = scale_bounds_dip(
                app.notch_top_y_dip,
                cx,
                sc,
                slot.x,
                slot.y,
                slot.x + slot.w,
                slot.y + slot.h,
            );
            app.widget_slot_bounds_dip.push((slot.id, dl, dt, dr, db));
        }
        if let Some(drag) = drag_opt {
            if drag.dragging && drag.id == slot.id {
                dragged_slot = Some(*slot);
                // Show empty snap slot outline in grid while dragging
                let empty_r = rect(slot.x, slot.y, slot.x + slot.w, slot.y + slot.h);
                fill_rounded(dc, empty_r, 15.0, rgba(12, 12, 14, 0.72 * fade));
                stroke_rounded(dc, empty_r, 15.0, rgba(255, 255, 255, 0.14 * fade), 1.2);
                continue;
            }
        }

        let card_r = rect(slot.x, slot.y, slot.x + slot.w, slot.y + slot.h);
        draw_single_widget_card(
            gpu,
            dc,
            app,
            slot.id,
            cx,
            sc,
            card_r,
            base_tx,
            fade,
            interactive && drag_opt.is_none_or(|d| !d.dragging),
            false,
            false,
            false,
            None,
        );
        if let Some(drag) = drag_opt {
            if drag.dragging && drag.hover_slot_idx == Some(slot.index) {
                stroke_rounded(
                    dc,
                    card_r,
                    15.0,
                    rgba_f(acc_r, acc_g, acc_b, 0.85 * fade),
                    1.6,
                );
            }
        }
    }

    if let (Some(drag), Some(dslot)) = (drag_opt.filter(|d| d.dragging), dragged_slot) {
        let dx = (drag.cur_x - drag.start_x) / sc.max(0.5);
        let dy = (drag.cur_y - drag.start_y) / sc.max(0.5);
        let d_cx = dslot.x + dslot.w * 0.5 + dx;
        let d_cy = dslot.y + dslot.h * 0.5 + dy;
        let drag_tx = Matrix3x2::translation(dx, dy)
            * scale_around_point(d_cx, d_cy, 1.03)
            * base_tx;
        let card_r = rect(dslot.x, dslot.y, dslot.x + dslot.w, dslot.y + dslot.h);
        draw_single_widget_card(
            gpu,
            dc,
            app,
            dslot.id,
            cx,
            sc,
            card_r,
            drag_tx,
            fade * 0.94,
            false,
            false,
            false,
            false,
            None,
        );
        dc.SetTransform(&drag_tx);
        stroke_rounded(
            dc,
            card_r,
            15.0,
            rgba_f(acc_r, acc_g, acc_b, 0.72 * fade),
            1.4,
        );
        dc.SetTransform(&base_tx);

        if drag.outside_notch {
            let bw = 204.0;
            let br = rect(x + (w - bw) * 0.5, grid_y + view_h - 24.0, x + (w + bw) * 0.5, grid_y + view_h - 4.0);
            fill_rounded(dc, br, 10.0, rgba(26, 26, 29, 0.96 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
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
