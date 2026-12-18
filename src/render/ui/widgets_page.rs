use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{ID2D1DeviceContext, D2D1_ELLIPSE};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows_numerics::Vector2;

use crate::app::{action_control_id, AppState, UiAction};
use crate::render::geometry::{rgba, rgba_f};
use crate::render::gpu::GpuRenderer;
use crate::util::spring::lerp;

use super::primitives::{
    button_tactile_scale_bounce, draw_text_aligned, draw_text_tabular, fill_rounded,
    notch_base_tx, push_hit, rect, scale_around_point, sf_round_stroke_style, solid_brush,
};
use super::harmonized_accent;

/// Draws a thin circular progress ring around `(cx, cy)` with radius `r`.
unsafe fn draw_vital_ring(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    r: f32,
    frac: f32,
    track_col: D2D1_COLOR_F,
    arc_col: D2D1_COLOR_F,
) {
    let ss = sf_round_stroke_style(dc);
    if let Ok(tb) = dc.CreateSolidColorBrush(&track_col, None) {
        dc.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(cx, cy),
                radiusX: r,
                radiusY: r,
            },
            &tb,
            2.4,
            ss.as_ref(),
        );
    }
    let f = frac.clamp(0.0, 1.0);
    if f <= 0.01 {
        return;
    }
    let Ok(factory) = dc.GetFactory() else {
        return;
    };
    let Ok(path) = factory.CreatePathGeometry() else {
        return;
    };
    let Ok(sink) = path.Open() else {
        return;
    };
    let start_a = -std::f32::consts::FRAC_PI_2;
    let sweep = f * std::f32::consts::TAU;
    let steps = 24usize;
    sink.BeginFigure(
        Vector2::new(cx + r * start_a.cos(), cy + r * start_a.sin()),
        D2D1_FIGURE_BEGIN_HOLLOW,
    );
    for i in 1..=steps {
        let a = start_a + sweep * (i as f32 / steps as f32);
        sink.AddLine(Vector2::new(cx + r * a.cos(), cy + r * a.sin()));
    }
    sink.EndFigure(D2D1_FIGURE_END_OPEN);
    let _ = sink.Close();
    if let Ok(ab) = dc.CreateSolidColorBrush(&arc_col, None) {
        dc.DrawGeometry(&path, &ab, 2.5, ss.as_ref());
    }
}

/// Nusa-Style Widgets Bento Page: pure `#000000` canvas with 4 borderless `#121214` squircles.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_page_widgets(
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
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);
    let base_tx = notch_base_tx(app, cx, sc);

    let gap = 10.0_f32;
    let tile_w = ((w - gap) * 0.5).max(120.0);
    let tile_h = ((h - gap) * 0.5).max(72.0);
    let col0_x = x;
    let col1_x = x + tile_w + gap;
    let row0_y = y + 2.0;
    let row1_y = row0_y + tile_h + gap;

    // -------------------------------------------------------------------------
    // Tile 1 (Top-Left): Live Weather
    // -------------------------------------------------------------------------
    let r_weather = rect(col0_x, row0_y, col0_x + tile_w, row0_y + tile_h);
    let w_act = UiAction::WidgetRefreshWeather;
    let w_id = action_control_id(&w_act);
    let (whov, wprs) = app.control_anim(w_id);
    dc.SetTransform(
        &(scale_around_point(
            (r_weather.left + r_weather.right) * 0.5,
            (r_weather.top + r_weather.bottom) * 0.5,
            button_tactile_scale_bounce(app, w_id, whov * 0.5, wprs),
        ) * base_tx),
    );
    fill_rounded(
        dc,
        r_weather,
        16.0,
        rgba(18, 18, 20, lerp(0.96, 1.0, whov) * fade),
    );
    let city_lbl = if app.config.prayer.city.trim().is_empty() {
        "Local Weather".to_string()
    } else {
        app.config.prayer.city.clone()
    };
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &city_lbl,
        rect(r_weather.left + 14.0, r_weather.top + 10.0, r_weather.right - 46.0, r_weather.top + 26.0),
        rgba(255, 255, 255, 0.56 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    // Minimal vector sun/cloud glyph top-right
    let wx = r_weather.right - 24.0;
    let wy = r_weather.top + 22.0;
    fill_rounded(
        dc,
        rect(wx - 7.0, wy - 7.0, wx + 7.0, wy + 7.0),
        7.0,
        rgba(251, 191, 36, 0.24 * fade),
    );
    fill_rounded(
        dc,
        rect(wx - 4.0, wy - 4.0, wx + 4.0, wy + 4.0),
        4.0,
        rgba(251, 191, 36, 0.94 * fade),
    );
    if let Some(ref wsnap) = app.local_weather {
        let temp_str = format!("{:.0}°C", wsnap.temp_c);
        draw_text_tabular(
            gpu,
            dc,
            &gpu.styles.hero,
            &temp_str,
            rect(r_weather.left + 14.0, r_weather.top + 26.0, r_weather.right - 14.0, r_weather.bottom - 24.0),
            rgba(255, 255, 255, 0.97 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            &wsnap.label,
            rect(r_weather.left + 14.0, r_weather.bottom - 26.0, r_weather.right - 14.0, r_weather.bottom - 8.0),
            rgba_f(acc_r, acc_g, acc_b, 0.92 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
    } else {
        draw_text_aligned(
            dc,
            &gpu.styles.title,
            "--°C",
            rect(r_weather.left + 14.0, r_weather.top + 28.0, r_weather.right - 14.0, r_weather.bottom - 24.0),
            rgba(255, 255, 255, 0.65 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Click to fetch live weather",
            rect(r_weather.left + 14.0, r_weather.bottom - 24.0, r_weather.right - 14.0, r_weather.bottom - 8.0),
            rgba(255, 255, 255, 0.45 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
    }
    dc.SetTransform(&base_tx);
    if interactive {
        push_hit(app, cx, sc, r_weather.left, r_weather.top, tile_w, tile_h, w_act);
    }

    // -------------------------------------------------------------------------
    // Tile 2 (Top-Right): Date & Day/Night Progress / Tabular Clock (12h/24h)
    // -------------------------------------------------------------------------
    let r_clock = rect(col1_x, row0_y, col1_x + tile_w, row0_y + tile_h);
    fill_rounded(dc, r_clock, 16.0, rgba(18, 18, 20, 0.96 * fade));
    let lt = unsafe { GetLocalTime() };
    let (clock_str, meridiem_opt) = if app.config.clock_12h_format {
        let h12 = match lt.wHour {
            0 => 12,
            1..=11 => lt.wHour,
            12 => 12,
            _ => lt.wHour - 12,
        };
        let mer = if lt.wHour < 12 { "AM" } else { "PM" };
        (format!("{:02}:{:02}:{:02}", h12, lt.wMinute, lt.wSecond), Some(mer))
    } else {
        (format!("{:02}:{:02}:{:02}", lt.wHour, lt.wMinute, lt.wSecond), None)
    };
    let is_daytime = (6..18).contains(&lt.wHour);
    let weekday = match lt.wDayOfWeek {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    };
    let month_name = match lt.wMonth {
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
    let date_str = format!("{weekday}, {} {month_name} {}", lt.wDay, lt.wYear);
    let day_secs = (lt.wHour as f32) * 3600.0 + (lt.wMinute as f32) * 60.0 + (lt.wSecond as f32);
    let day_frac = (day_secs / 86_400.0).clamp(0.0, 1.0);

    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        &date_str,
        rect(r_clock.left + 14.0, r_clock.top + 10.0, r_clock.right - 46.0, r_clock.top + 26.0),
        rgba(255, 255, 255, 0.56 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    // Subtle vector Sun (06:00-17:59) / Crescent Moon (18:00-05:59) Day/Night indicator
    let ind_cx = r_clock.right - 22.0;
    let ind_cy = r_clock.top + 18.0;
    if is_daytime {
        let sun_col = rgba(251, 191, 36, 0.92 * fade);
        if let Some(br) = solid_brush(dc, sun_col) {
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(ind_cx, ind_cy), radiusX: 3.4, radiusY: 3.4 }, &*br);
            for k in 0..8 {
                let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
                let (s, c) = ang.sin_cos();
                dc.DrawLine(
                    Vector2::new(ind_cx + c * 4.9, ind_cy + s * 4.9),
                    Vector2::new(ind_cx + c * 6.8, ind_cy + s * 6.8),
                    &*br,
                    1.15,
                    None,
                );
            }
        }
    } else if let (Some(moon_br), Some(bg_br)) = (
        solid_brush(dc, rgba(147, 197, 253, 0.92 * fade)),
        solid_brush(dc, rgba(18, 18, 20, 0.98 * fade)),
    ) {
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(ind_cx, ind_cy), radiusX: 5.0, radiusY: 5.0 }, &*moon_br);
        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(ind_cx + 2.3, ind_cy - 1.4), radiusX: 4.1, radiusY: 4.1 }, &*bg_br);
    }
    draw_text_tabular(
        gpu,
        dc,
        &gpu.styles.hero,
        &clock_str,
        rect(r_clock.left + 14.0, r_clock.top + 26.0, r_clock.right - 44.0, r_clock.bottom - 22.0),
        rgba(255, 255, 255, 0.98 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    if let Some(mer) = meridiem_opt {
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            mer,
            rect(r_clock.right - 46.0, r_clock.top + 32.0, r_clock.right - 14.0, r_clock.bottom - 22.0),
            rgba(255, 255, 255, 0.62 * fade),
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            true,
        );
    }
    let bar_l = r_clock.left + 14.0;
    let bar_r = r_clock.right - 14.0;
    let bar_y = r_clock.bottom - 14.0;
    fill_rounded(dc, rect(bar_l, bar_y, bar_r, bar_y + 4.0), 2.0, rgba(255, 255, 255, 0.12 * fade));
    fill_rounded(
        dc,
        rect(bar_l, bar_y, bar_l + ((bar_r - bar_l) * day_frac).max(4.0), bar_y + 4.0),
        2.0,
        rgba_f(acc_r, acc_g, acc_b, 0.94 * fade),
    );

    // -------------------------------------------------------------------------
    // Tile 3 (Bottom-Left): Live System Vitals (CPU, RAM, GPU, Battery)
    // -------------------------------------------------------------------------
    let r_vitals = rect(col0_x, row1_y, col0_x + tile_w, row1_y + tile_h);
    fill_rounded(dc, r_vitals, 16.0, rgba(18, 18, 20, 0.96 * fade));
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        "System Vitals",
        rect(r_vitals.left + 14.0, r_vitals.top + 8.0, r_vitals.right - 14.0, r_vitals.top + 24.0),
        rgba(255, 255, 255, 0.56 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    let sv = app.system_vitals;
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
    let cell_w = (tile_w - 20.0) / 4.0;
    let ring_r = ((tile_h - 60.0) * 0.29).clamp(9.5, 13.0);
    let content_top = r_vitals.top + 24.0;
    let footer_top = r_vitals.bottom - 14.5;
    let group_h = ring_r * 2.0 + 15.0;
    let group_top = content_top + ((footer_top - content_top - group_h).max(4.0)) * 0.5;
    let ring_cy = group_top + ring_r;
    let label_top = ring_cy + ring_r + 2.5;
    for (vi, (lbl, pct_opt, col)) in vitals_items.into_iter().enumerate() {
        let vcx = r_vitals.left + 10.0 + cell_w * (vi as f32 + 0.5);
        let frac = pct_opt.map(|p| p as f32 / 100.0).unwrap_or(0.0);
        draw_vital_ring(dc, vcx, ring_cy, ring_r, frac, rgba(255, 255, 255, 0.11 * fade), col);
        let val_str = pct_opt.map(|p| format!("{p}%")).unwrap_or_else(|| "--".into());
        draw_text_tabular(
            gpu,
            dc,
            &gpu.styles.caption,
            &val_str,
            rect(vcx - 18.0, ring_cy - 7.0, vcx + 18.0, ring_cy + 7.0),
            rgba(255, 255, 255, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            lbl,
            rect(vcx - 20.0, label_top, vcx + 20.0, (label_top + 13.0).min(footer_top - 2.0)),
            rgba(255, 255, 255, 0.54 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    }
    let nens_usage_str = if let Some(st) = app.system_stats {
        let ram_mb = (if app.tele_ram_anim > 0.5 {
            app.tele_ram_anim.round() as u32
        } else {
            st.ram_mb
        })
        .max(1);
        let cpu_pct = (st.cpu_tenths as f32 / 10.0).max(0.0);
        let gpu_pct = (st.proc_gpu_tenths as f32 / 10.0).max(0.0);
        format!("Nens: {} MB RAM · {:.1}% CPU · {:.1}% GPU", ram_mb, cpu_pct, gpu_pct)
    } else {
        "Nens: sampling process usage...".to_string()
    };
    draw_text_tabular(
        gpu,
        dc,
        &gpu.styles.caption,
        &nens_usage_str,
        rect(r_vitals.left + 14.0, footer_top, r_vitals.right - 12.0, r_vitals.bottom - 4.0),
        rgba(161, 161, 170, 0.88 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    // -------------------------------------------------------------------------
    // Tile 4 (Bottom-Right): Quick Actions (Mute Mic, Lock PC, DND, Bluetooth)
    // -------------------------------------------------------------------------
    let r_qa = rect(col1_x, row1_y, col1_x + tile_w, row1_y + tile_h);
    fill_rounded(dc, r_qa, 16.0, rgba(18, 18, 20, 0.96 * fade));
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        "Quick Actions",
        rect(r_qa.left + 14.0, r_qa.top + 8.0, r_qa.right - 14.0, r_qa.top + 24.0),
        rgba(255, 255, 255, 0.56 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    let qa_pad = 10.0;
    let qa_gap = 6.0;
    let btn_w = (tile_w - qa_pad * 2.0 - qa_gap) * 0.5;
    let btn_h = ((tile_h - 30.0 - qa_gap) * 0.5).max(20.0);
    let q_items: [(&str, bool, D2D1_COLOR_F, UiAction); 4] = [
        (
            if app.privacy.mic_muted { "Mic Muted" } else { "Mute Mic" },
            app.privacy.mic_muted,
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
            if app.deep_focus_active { "DND On" } else { "DND Off" },
            app.deep_focus_active,
            rgba(167, 139, 250, fade),
            UiAction::WidgetToggleDnd,
        ),
        (
            "Bluetooth",
            false,
            rgba(96, 165, 250, fade),
            UiAction::WidgetOpenBluetooth,
        ),
    ];
    for (qi, (qlbl, qon, qcol, qact)) in q_items.into_iter().enumerate() {
        let col = qi % 2;
        let row = qi / 2;
        let bx = r_qa.left + qa_pad + col as f32 * (btn_w + qa_gap);
        let by = r_qa.top + 24.0 + row as f32 * (btn_h + qa_gap);
        let br: D2D_RECT_F = rect(bx, by, bx + btn_w, by + btn_h);
        let qid = action_control_id(&qact);
        let (qhov, qprs) = app.control_anim(qid);
        dc.SetTransform(
            &(scale_around_point(
                bx + btn_w * 0.5,
                by + btn_h * 0.5,
                button_tactile_scale_bounce(app, qid, qhov, qprs),
            ) * base_tx),
        );
        fill_rounded(
            dc,
            br,
            10.0,
            if qon {
                rgba_f(qcol.r, qcol.g, qcol.b, lerp(0.24, 0.34, qhov) * fade)
            } else {
                rgba(26, 26, 29, lerp(0.95, 1.0, qhov) * fade)
            },
        );
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            qlbl,
            br,
            if qon {
                rgba(255, 255, 255, 0.98 * fade)
            } else {
                rgba(226, 232, 240, lerp(0.76, 0.96, qhov) * fade)
            },
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        dc.SetTransform(&base_tx);
        if interactive {
            push_hit(app, cx, sc, bx, by, btn_w, btn_h, qact);
        }
    }
}
