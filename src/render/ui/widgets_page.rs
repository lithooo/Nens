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

/// Computes aligned Snap-Grid Bento rectangles inside `(gx, gy, gw, view_h)` for `visible`.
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
    let tile_w = ((gw - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(112.0);
    let tile_h = ((view_h - gap * (visible_rows.saturating_sub(1) as f32)) / visible_rows as f32)
        .clamp(82.0, 152.0);
    let total_h = rows_total as f32 * tile_h + (rows_total.saturating_sub(1) as f32) * gap;
    let max_scroll = (total_h - view_h).max(0.0);
    let clamped_scroll = scroll.clamp(0.0, max_scroll);

    let mut slots = Vec::with_capacity(visible.len());
    for (idx, &id) in visible.iter().enumerate() {
        let row = idx / cols;
        let col = idx % cols;
        let sx = gx + col as f32 * (tile_w + gap);
        let sy = gy + row as f32 * (tile_h + gap) - clamped_scroll;
        slots.push(WidgetGridSlot {
            index: idx,
            id,
            x: sx,
            y: sy,
            w: tile_w,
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

unsafe fn draw_dock_in_glyph(dc: &ID2D1DeviceContext, cx: f32, cy: f32, col: D2D1_COLOR_F) {
    if let Some(br) = solid_brush(dc, col) {
        // Top notch silhouette bar + upward dock arrow
        fill_rounded(dc, rect(cx - 5.0, cy - 4.2, cx + 5.0, cy - 2.2), 1.0, col);
        dc.DrawLine(Vector2::new(cx, cy + 4.2), Vector2::new(cx, cy - 0.2), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx - 2.8, cy + 1.8), Vector2::new(cx, cy - 0.8), &*br, 1.35, None);
        dc.DrawLine(Vector2::new(cx + 2.8, cy + 1.8), Vector2::new(cx, cy - 0.8), &*br, 1.35, None);
    }
}

unsafe fn draw_pin_tiny_glyph(dc: &ID2D1DeviceContext, cx: f32, cy: f32, active: bool, col: D2D1_COLOR_F) {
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
    always_on_top: bool,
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

    let title_right_pad = if is_hovered || floating_mode { 36.0 } else { 12.0 };
    draw_text_aligned(
        dc,
        caption_fmt,
        if compact { id.short_label() } else { id.label() },
        rect(
            card_r.left + 12.0,
            card_r.top + 7.0,
            card_r.right - title_right_pad,
            card_r.top + 22.0,
        ),
        rgba(255, 255, 255, 0.56 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    match id {
        WidgetId::Weather => {
            if let Some(w_snap) = &snap.local_weather {
                let w_disp = format!("{:.0}°", w_snap.temp_c);
                let w_desc = format!("{} · C", w_snap.label);
                let w_rect = rect(
                    card_r.left + 12.0,
                    card_r.top + 22.0,
                    card_r.left + (tw * 0.48).max(74.0),
                    card_r.bottom - 18.0,
                );
                let w_fmt = if compact { title_fmt } else { hero_fmt };
                if let Some((dw, tn)) = tnum_ctx {
                    draw_text_tabular_raw(dw, tn, dc, w_fmt, &w_disp, w_rect, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                } else {
                    draw_text_aligned(dc, w_fmt, &w_disp, w_rect, rgba(255, 255, 255, 0.98 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                }
                draw_text_aligned(
                    dc,
                    small_fmt,
                    &w_desc,
                    rect(
                        card_r.left + (tw * 0.46).max(70.0),
                        card_r.top + 26.0,
                        card_r.right - 12.0,
                        card_r.bottom - 18.0,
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
                        card_r.bottom - 18.0,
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
                &format!("{city_lbl} · Tap to refresh"),
                rect(card_r.left + 12.0, card_r.bottom - 20.0, card_r.right - 12.0, card_r.bottom - 6.0),
                rgba(255, 255, 255, 0.44 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            hits.push(FloatingWidgetHit {
                x: card_r.left + 8.0,
                y: card_r.bottom - 24.0,
                w: (tw - 16.0).max(40.0),
                h: 22.0,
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
            draw_text_aligned(
                dc,
                caption_fmt,
                &format!("{weekday}, {month} {}", st.wDay),
                rect(card_r.left + 12.0, card_r.top + 7.0, card_r.right - 34.0, card_r.top + 22.0),
                rgba(255, 255, 255, 0.72 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let ind_cx = card_r.right - (if is_hovered || floating_mode { 46.0 } else { 18.0 });
            let ind_cy = card_r.top + 15.0;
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
            let clk_r = rect(card_r.left + 12.0, card_r.top + 23.0, card_r.right - 38.0, card_r.bottom - 18.0);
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
                    rect(card_r.right - 40.0, card_r.top + 26.0, card_r.right - 12.0, card_r.bottom - 18.0),
                    rgba(255, 255, 255, 0.62 * fade),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            }
            let bar_l = card_r.left + 12.0;
            let bar_r = card_r.right - 12.0;
            let bar_y = card_r.bottom - 12.0;
            fill_rounded(dc, rect(bar_l, bar_y, bar_r, bar_y + 4.0), 2.0, rgba(255, 255, 255, 0.12 * fade));
            fill_rounded(
                dc,
                rect(bar_l, bar_y, bar_l + ((bar_r - bar_l) * day_frac).max(4.0), bar_y + 4.0),
                2.0,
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
            let ring_r = ((th - 56.0) * 0.28).clamp(8.5, 13.0);
            let content_top = card_r.top + 23.0;
            let footer_top = card_r.bottom - 14.5;
            let group_h = ring_r * 2.0 + 14.0;
            let group_top = content_top + ((footer_top - content_top - group_h).max(2.0)) * 0.5;
            let ring_cy = group_top + ring_r;
            let label_top = ring_cy + ring_r + 2.0;
            for (vi, (lbl, pct_opt, col)) in vitals_items.into_iter().enumerate() {
                let vcx = card_r.left + 7.0 + cell_w * (vi as f32 + 0.5);
                let frac = pct_opt.map(|p| p as f32 / 100.0).unwrap_or(0.0);
                draw_vital_ring(dc, vcx, ring_cy, ring_r, frac, rgba(255, 255, 255, 0.11 * fade), col);
                let val_str = pct_opt.map(|p| format!("{p}%")).unwrap_or_else(|| "--".into());
                let vr = rect(vcx - 16.0, ring_cy - 6.5, vcx + 16.0, ring_cy + 6.5);
                if let Some((dw, tn)) = tnum_ctx {
                    draw_text_tabular_raw(dw, tn, dc, caption_fmt, &val_str, vr, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                } else {
                    draw_text_aligned(dc, caption_fmt, &val_str, vr, rgba(255, 255, 255, 0.94 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                }
                draw_text_aligned(
                    dc,
                    caption_fmt,
                    lbl,
                    rect(vcx - 18.0, label_top, vcx + 18.0, (label_top + 12.0).min(footer_top - 1.0)),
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
            let usage_r = rect(card_r.left + 12.0, footer_top, card_r.right - 10.0, card_r.bottom - 4.0);
            if let Some((dw, tn)) = tnum_ctx {
                draw_text_tabular_raw(dw, tn, dc, caption_fmt, &nens_usage_str, usage_r, rgba(161, 161, 170, 0.88 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            } else {
                draw_text_aligned(dc, caption_fmt, &nens_usage_str, usage_r, rgba(161, 161, 170, 0.88 * fade), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            }
        }
        WidgetId::QuickActions => {
            let qa_pad = 10.0;
            let qa_gap = 6.0;
            let btn_w = (tw - qa_pad * 2.0 - qa_gap) * 0.5;
            let btn_h = ((th - 30.0 - qa_gap) * 0.5).max(20.0);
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
                    if compact { "BT" } else { "Bluetooth" },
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
                    small_fmt,
                    qlbl,
                    br,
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
            let pad_x = 10.0;
            let gap = 5.0;
            let seg_w = (tw - pad_x * 2.0 - gap * 2.0) / 3.0;
            let seg_y = card_r.top + 25.0;
            let seg_h = ((th - 58.0) * 0.56).clamp(22.0, 30.0);
            for (pi, plan) in WindowsPowerPlan::SELECTABLE.into_iter().enumerate() {
                let bx = card_r.left + pad_x + pi as f32 * (seg_w + gap);
                let br = rect(bx, seg_y, bx + seg_w, seg_y + seg_h);
                let active = snap.windows_power_plan == plan;
                let bg = if active {
                    rgba_f(acc_r, acc_g, acc_b, 0.28 * fade)
                } else {
                    rgba(26, 26, 29, 0.96 * fade)
                };
                fill_rounded(dc, br, 9.0, bg);
                let short = match plan {
                    WindowsPowerPlan::PowerSaver => "Saver",
                    WindowsPowerPlan::Balanced => "Balanced",
                    WindowsPowerPlan::HighPerformance => if compact { "High" } else { "High Perf" },
                    WindowsPowerPlan::Custom => "Custom",
                };
                draw_text_aligned(
                    dc,
                    caption_fmt,
                    short,
                    br,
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
            let cycle_top = (seg_y + seg_h + 6.0).min(card_r.bottom - 26.0);
            let cycle_r = rect(card_r.left + pad_x, cycle_top, card_r.right - pad_x, card_r.bottom - 8.0);
            let mode_col = match eff_mode {
                NotchPowerMode::Normal => rgba(96, 165, 250, 0.95 * fade),
                NotchPowerMode::Light => rgba(52, 211, 153, 0.95 * fade),
                NotchPowerMode::UltraBatterySaver => rgba(251, 191, 36, 0.95 * fade),
            };
            fill_rounded(dc, cycle_r, 9.0, rgba(26, 26, 29, 0.96 * fade));
            draw_text_aligned(
                dc,
                caption_fmt,
                &format!("Notch: {} (tap to cycle)", eff_mode.label()),
                cycle_r,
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

    if floating_mode {
        if is_hovered {
            let dock_x = card_r.right - 22.0;
            let dock_y = card_r.top + 5.0;
            let pin_x = dock_x - 20.0;
            let dock_r = rect(dock_x, dock_y, dock_x + 17.0, dock_y + 17.0);
            let pin_r = rect(pin_x, dock_y, pin_x + 17.0, dock_y + 17.0);
            fill_rounded(dc, dock_r, 6.0, rgba(26, 26, 29, 0.94 * fade));
            draw_dock_in_glyph(dc, dock_x + 8.5, dock_y + 8.5, rgba(244, 244, 248, 0.92 * fade));
            fill_rounded(dc, pin_r, 6.0, rgba(26, 26, 29, 0.94 * fade));
            draw_pin_tiny_glyph(
                dc,
                pin_x + 8.5,
                dock_y + 8.5,
                always_on_top,
                if always_on_top {
                    rgba_f(acc_r, acc_g, acc_b, 0.96 * fade)
                } else {
                    rgba(255, 255, 255, 0.65 * fade)
                },
            );
            hits.push(FloatingWidgetHit {
                x: dock_x - 1.0,
                y: dock_y - 1.0,
                w: 19.0,
                h: 19.0,
                action: UiAction::WidgetDock(id),
            });
            hits.push(FloatingWidgetHit {
                x: pin_x - 1.0,
                y: dock_y - 1.0,
                w: 19.0,
                h: 19.0,
                action: UiAction::WidgetToggleAlwaysOnTop(id),
            });
        }
    } else if is_hovered {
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

    let visible = visible_docked_widgets(&app.config.widgets, app.bt_battery_devices.len());
    let detached_count = app.config.widgets.iter().filter(|w| w.enabled && w.detached).count();

    if visible.is_empty() {
        app.widgets_max_scroll = 0.0;
        app.widgets_grid_bounds_dip = None;
        app.widgets_scroll_bounds_dip = None;
        let (title_s, hint_s) = if detached_count > 0 {
            ("All Active Widgets Floating", "Dock individual cards or return all desktop widgets below.")
        } else {
            ("No Widgets Enabled", "Enable Weather, Vitals, Clock, or Dev Status in Settings -> Widgets.")
        };
        draw_empty_state(
            gpu,
            dc,
            rect(x + 16.0, y + 6.0, x + w - 16.0, y + h - 38.0),
            EmptyStateKind::WidgetsEmpty,
            title_s,
            hint_s,
            (acc_r, acc_g, acc_b),
            fade,
        );
        if detached_count > 0 {
            let btn_w = 166.0_f32;
            let bx = x + (w - btn_w) * 0.5;
            let by = y + h * 0.58;
            let br = rect(bx, by, bx + btn_w, by + 28.0);
            fill_rounded(dc, br, 12.0, rgba(26, 26, 29, 0.96 * fade));
            draw_text_aligned(
                dc,
                &gpu.styles.small,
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

    let grid_x = x + 6.0;
    let grid_y = y + 4.0;
    let grid_w = (w - 16.0).max(200.0);
    let view_h = (h - 8.0).max(80.0);
    let (slots, max_scroll) =
        compute_widget_grid_slots(&visible, grid_x, grid_y, grid_w, view_h, app.widgets_scroll);
    app.widgets_max_scroll = max_scroll;
    app.widgets_scroll = app.widgets_scroll.clamp(0.0, max_scroll);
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
