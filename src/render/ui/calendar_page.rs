//! `CarouselPage::Calendar` — Monthly mini-calendar grid, scrollable agenda & inline OLED event editor.

#![allow(unused_imports, dead_code)]

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ELLIPSE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows_numerics::Vector2;

use crate::app::{
    action_control_id, get_tick_ms, AppState, FocusedField, OledScrollId, UiAction,
};
use crate::render::geometry::{rgba, rgba_f};
use crate::render::gpu::GpuRenderer;
use crate::widgets::calendar::{
    day_event_colors, days_in_month, format_event_time_range, format_month_year,
    format_ymd_pretty, local_today_and_tz, merge_events_for_day, weekday_of_ymd, CalendarColorTag,
};

use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalendarGridLayout {
    pub hdr_top: f32,
    pub hdr_bot: f32,
    pub wd_y: f32,
    pub grid_top: f32,
    pub rows_needed: usize,
    pub row_pitch: f32,
    pub cell_h: f32,
    pub bottom_pad: f32,
}

/// Computes balanced 5-week or 6-week Calendar month grid geometry strictly inside `card_h`
/// with guaranteed bottom padding (`12px`) so bottom week rows never hug or clip the card border.
#[must_use]
pub fn compute_calendar_grid_layout(
    card_top: f32,
    card_h: f32,
    year: i32,
    month: u8,
) -> CalendarGridLayout {
    let hdr_top = card_top + 8.0;
    let hdr_h = 22.0_f32;
    let hdr_bot = hdr_top + hdr_h;
    let wd_y = hdr_bot + 5.0;
    let grid_top = wd_y + 16.0;
    let first_wd = weekday_of_ymd(year, month, 1) as usize;
    let dim = days_in_month(year, month) as usize;
    let rows_needed = (first_wd + dim).div_ceil(7).clamp(4, 6);
    let bottom_pad = 12.0_f32;
    let avail_grid_h = (card_top + card_h - bottom_pad - grid_top).max(76.0);
    let row_pitch = avail_grid_h / rows_needed as f32;
    let cell_h = (row_pitch - 2.0).clamp(16.0, 28.0);
    CalendarGridLayout {
        hdr_top,
        hdr_bot,
        wd_y,
        grid_top,
        rows_needed,
        row_pitch,
        cell_h,
        bottom_pad,
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::render::ui) unsafe fn draw_page_calendar(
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
    if fade <= 0.01 {
        return;
    }

    let (acc_r, acc_g, acc_b) = harmonized_accent(app);
    let (today_ymd, _, _) = local_today_and_tz();
    if interactive {
        push_hit(app, cx, sc, x, y, w, h, UiAction::NoOp);
    }

    let cal_w = (w * 0.43).clamp(206.0, 244.0);
    let d_mul = app.config.ui_density.pad_scale();
    let gap = (10.0_f32 * d_mul).round();
    let ag_x = x + cal_w + gap;
    let ag_w = (w - cal_w - gap).max(160.0);

    // -----------------------------------------------------------------------
    // 1. Left Card — Pure #121214 Monthly Mini-Calendar
    // -----------------------------------------------------------------------
    let cal_r = rect(x, y, x + cal_w, y + h);
    fill_rounded(dc, cal_r, 14.0, rgba(18, 18, 20, 0.94 * fade));

    let (vy, vm) = app.calendar_view_ym;
    let gl = compute_calendar_grid_layout(y, h, vy, vm);
    let hdr_top = gl.hdr_top;
    let hdr_bot = gl.hdr_bot;

    let prev_r = rect(x + cal_w - 50.0, hdr_top, x + cal_w - 30.0, hdr_bot);
    let next_r = rect(x + cal_w - 28.0, hdr_top, x + cal_w - 8.0, hdr_bot);
    let is_viewing_today =
        (vy, vm) == (today_ymd.0, today_ymd.1) && app.calendar_selected_ymd == today_ymd;
    let tod_r = rect(x + cal_w - 96.0, hdr_top, x + cal_w - 54.0, hdr_bot);
    let title_right = if is_viewing_today { prev_r.left - 6.0 } else { tod_r.left - 6.0 };

    let title_r = rect(x + 12.0, hdr_top, title_right, hdr_bot);
    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        &format_month_year(vy, vm),
        title_r,
        rgba(244, 246, 252, 0.96 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    // "Today" pill (when browsing a different month or day)
    if !is_viewing_today {
        let (th, _) = app.control_anim(action_control_id(&UiAction::CalendarJumpToday));
        fill_rounded(
            dc,
            tod_r,
            8.0,
            rgba_f(acc_r, acc_g, acc_b, (0.14 + 0.14 * th) * fade),
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Today",
            tod_r,
            rgba_f(acc_r, acc_g, acc_b, 0.95 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(
                app,
                cx,
                sc,
                tod_r.left,
                tod_r.top,
                tod_r.right - tod_r.left,
                tod_r.bottom - tod_r.top,
                UiAction::CalendarJumpToday,
            );
        }
    }

    // < Prev and > Next Month Arrows (strictly on unified header baseline)
    let (ph, _) = app.control_anim(action_control_id(&UiAction::CalendarPrevMonth));
    let (nh, _) = app.control_anim(action_control_id(&UiAction::CalendarNextMonth));
    fill_rounded(dc, prev_r, 6.0, rgba(32, 33, 38, (0.55 + 0.35 * ph) * fade));
    fill_rounded(dc, next_r, 6.0, rgba(32, 33, 38, (0.55 + 0.35 * nh) * fade));
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        "<",
        prev_r,
        rgba(232, 236, 244, 0.90 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        ">",
        next_r,
        rgba(232, 236, 244, 0.90 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(
            app,
            cx,
            sc,
            prev_r.left,
            prev_r.top,
            prev_r.right - prev_r.left,
            prev_r.bottom - prev_r.top,
            UiAction::CalendarPrevMonth,
        );
        push_hit(
            app,
            cx,
            sc,
            next_r.left,
            next_r.top,
            next_r.right - next_r.left,
            next_r.bottom - next_r.top,
            UiAction::CalendarNextMonth,
        );
    }

    // Weekday row
    let grid_x = x + 10.0;
    let grid_w = cal_w - 20.0;
    let cell_w = grid_w / 7.0;
    let wd_y = gl.wd_y;
    const WDS: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];
    for (col, lbl) in WDS.iter().enumerate() {
        let wr = rect(
            grid_x + col as f32 * cell_w,
            wd_y,
            grid_x + (col + 1) as f32 * cell_w,
            wd_y + 14.0,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            lbl,
            wr,
            rgba(155, 162, 176, 0.70 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
    }

    // Balanced 5-week or 6-week Day cells with guaranteed bottom padding
    let grid_top = gl.grid_top;
    let row_pitch = gl.row_pitch;
    let cell_h = gl.cell_h;
    let first_wd = weekday_of_ymd(vy, vm, 1) as usize;
    let dim = days_in_month(vy, vm);

    for day in 1..=dim {
        let slot = first_wd + (day as usize - 1);
        let row = slot / 7;
        let col = slot % 7;
        if row >= gl.rows_needed {
            break;
        }
        let cx_cell = grid_x + (col as f32 + 0.5) * cell_w;
        let cy_cell = grid_top + (row as f32 + 0.5) * row_pitch;
        let cell_r = rect(
            cx_cell - (cell_w * 0.44),
            cy_cell - (cell_h * 0.5),
            cx_cell + (cell_w * 0.44),
            cy_cell + (cell_h * 0.5),
        );

        let ymd = (vy, vm, day);
        let is_selected = ymd == app.calendar_selected_ymd;
        let is_today = ymd == today_ymd;
        let act = UiAction::CalendarSelectDay(vy, vm, day);
        let (dh, _) = app.control_anim(action_control_id(&act));

        if is_selected {
            fill_rounded(
                dc,
                cell_r,
                7.0,
                rgba_f(acc_r, acc_g, acc_b, 0.28 * fade),
            );
            stroke_rounded(
                dc,
                cell_r,
                7.0,
                rgba_f(acc_r, acc_g, acc_b, 0.78 * fade),
                1.0,
            );
        } else if is_today {
            fill_rounded(dc, cell_r, 7.0, rgba(36, 38, 46, 0.75 * fade));
        } else if dh > 0.02 {
            fill_rounded(dc, cell_r, 7.0, rgba(28, 30, 36, 0.80 * dh * fade));
        }

        let dots = day_event_colors(&app.calendar_store.events, &app.calendar_synced_events, ymd);
        let num_r = if dots.is_empty() {
            rect(cell_r.left, cell_r.top, cell_r.right, cell_r.bottom)
        } else {
            rect(cell_r.left, cell_r.top + 0.5, cell_r.right, (cell_r.bottom - 5.0).max(cell_r.top + 10.0))
        };
        let num_col = if is_selected {
            rgba(255, 255, 255, 0.98 * fade)
        } else if is_today {
            rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
        } else {
            rgba(222, 226, 236, 0.88 * fade)
        };
        draw_text_tabular(
            gpu,
            dc,
            &gpu.styles.small,
            &day.to_string(),
            num_r,
            num_col,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );

        if !dots.is_empty() {
            let dot_gap = 4.2_f32;
            let start_dx = cx_cell - ((dots.len() as f32 - 1.0) * dot_gap) * 0.5;
            let dot_y = cell_r.bottom - 3.0;
            for (di, ctag) in dots.iter().enumerate() {
                let (dr, dg, db) = ctag.rgb();
                if let Some(br) = solid_brush(dc, rgba(dr, dg, db, 0.95 * fade)) {
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new(start_dx + di as f32 * dot_gap, dot_y),
                            radiusX: 1.5,
                            radiusY: 1.5,
                        },
                        &*br,
                    );
                }
            }
        }

        if interactive {
            push_hit(
                app,
                cx,
                sc,
                cell_r.left,
                cell_r.top,
                cell_r.right - cell_r.left,
                cell_r.bottom - cell_r.top,
                act,
            );
        }
    }

    // -----------------------------------------------------------------------
    // 2. Right Card — Pure #121214 Selected Day Agenda OR Inline Event Editor
    // -----------------------------------------------------------------------
    let ag_r = rect(ag_x, y, ag_x + ag_w, y + h);
    fill_rounded(dc, ag_r, 14.0, rgba(18, 18, 20, 0.94 * fade));

    let day_events = merge_events_for_day(
        &app.calendar_store.events,
        &app.calendar_synced_events,
        app.calendar_selected_ymd,
    );

    if app.calendar_form_open {
        let heading = if app.calendar_editing_id.is_some() {
            "Edit Event"
        } else {
            "New Event"
        };
        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            heading,
            rect(ag_x + 12.0, hdr_top, ag_x + ag_w - 84.0, hdr_bot),
            rgba(244, 246, 252, 0.96 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Tab to cycle",
            rect(ag_x + ag_w - 82.0, hdr_top, ag_x + ag_w - 12.0, hdr_bot),
            rgba(148, 163, 184, 0.65 * fade),
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            true,
        );

        let blink_on = (get_tick_ms() / 520) % 2 == 0;
        let btn_h = 26.0_f32;
        let by = y + h - btn_h - 12.0;
        let form_top = hdr_bot + 6.0;
        let avail_form_h = (by - 8.0 - form_top).max(76.0);
        let show_labels = avail_form_h >= 106.0;
        let lbl_h = if show_labels { 12.0_f32 } else { 0.0_f32 };
        let input_h = if show_labels { 22.0_f32 } else { 24.0_f32 };
        let row_step = lbl_h + input_h + if show_labels { 3.5 } else { 5.0 };

        // Row 1: Title
        let y0 = form_top;
        if show_labels {
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Title",
                rect(ag_x + 12.0, y0, ag_x + ag_w - 12.0, y0 + lbl_h),
                rgba(161, 161, 175, 0.78 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
        draw_cal_input_box(
            gpu,
            dc,
            app,
            cx,
            sc,
            ag_x + 12.0,
            y0 + lbl_h,
            ag_w - 24.0,
            input_h,
            "Event title...",
            FocusedField::CalendarTitle,
            fade,
            interactive,
            blink_on,
            (acc_r, acc_g, acc_b),
        );

        // Row 2: Date | Start | End
        let y1 = y0 + row_step;
        let date_w = ((ag_w - 32.0) * 0.42).clamp(86.0, 118.0);
        let time_w = ((ag_w - 32.0 - date_w) * 0.5).max(52.0);
        if show_labels {
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Date",
                rect(ag_x + 12.0, y1, ag_x + 12.0 + date_w, y1 + lbl_h),
                rgba(161, 161, 175, 0.78 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Start",
                rect(ag_x + 16.0 + date_w, y1, ag_x + 16.0 + date_w + time_w, y1 + lbl_h),
                rgba(161, 161, 175, 0.78 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "End",
                rect(ag_x + 20.0 + date_w + time_w, y1, ag_x + ag_w - 12.0, y1 + lbl_h),
                rgba(161, 161, 175, 0.78 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
        draw_cal_input_box(
            gpu,
            dc,
            app,
            cx,
            sc,
            ag_x + 12.0,
            y1 + lbl_h,
            date_w,
            input_h,
            "YYYY-MM-DD",
            FocusedField::CalendarDate,
            fade,
            interactive,
            blink_on,
            (acc_r, acc_g, acc_b),
        );
        draw_cal_input_box(
            gpu,
            dc,
            app,
            cx,
            sc,
            ag_x + 16.0 + date_w,
            y1 + lbl_h,
            time_w,
            input_h,
            "09:00",
            FocusedField::CalendarStart,
            fade,
            interactive,
            blink_on,
            (acc_r, acc_g, acc_b),
        );
        draw_cal_input_box(
            gpu,
            dc,
            app,
            cx,
            sc,
            ag_x + 20.0 + date_w + time_w,
            y1 + lbl_h,
            (ag_x + ag_w - 12.0 - (ag_x + 20.0 + date_w + time_w)).max(time_w),
            input_h,
            "10:00",
            FocusedField::CalendarEnd,
            fade,
            interactive,
            blink_on,
            (acc_r, acc_g, acc_b),
        );

        // Row 3: Notes
        let y2 = y1 + row_step;
        if show_labels {
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Notes",
                rect(ag_x + 12.0, y2, ag_x + ag_w - 12.0, y2 + lbl_h),
                rgba(161, 161, 175, 0.78 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }
        draw_cal_input_box(
            gpu,
            dc,
            app,
            cx,
            sc,
            ag_x + 12.0,
            y2 + lbl_h,
            ag_w - 24.0,
            input_h,
            "Optional location or details...",
            FocusedField::CalendarNotes,
            fade,
            interactive,
            blink_on,
            (acc_r, acc_g, acc_b),
        );

        // Validation error line cleanly above footer buttons
        if let Some(ref err) = app.calendar_form_error {
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                err,
                rect(ag_x + 12.0, (by - 15.0).max(y2 + lbl_h + input_h + 1.0), ag_x + ag_w - 12.0, by - 2.0),
                rgba(255, 130, 110, 0.95 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
        }

        // Bottom controls with comfortable 12px bottom margin: Color pill, Reminder pill, Cancel, Save
        let col_r = rect(ag_x + 12.0, by, ag_x + 74.0, by + btn_h);
        let (cr, cg, cb) = app.calendar_form_color.rgb();
        fill_rounded(dc, col_r, 8.5, rgba(26, 26, 30, 0.95 * fade));
        stroke_rounded(dc, col_r, 8.5, rgba(255, 255, 255, 0.08 * fade), 0.85);
        if let Some(br) = solid_brush(dc, rgba(cr, cg, cb, 0.95 * fade)) {
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(col_r.left + 11.0, by + btn_h * 0.5),
                    radiusX: 3.5,
                    radiusY: 3.5,
                },
                &*br,
            );
        }
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            app.calendar_form_color.label(),
            rect(col_r.left + 18.0, by, col_r.right - 4.0, by + btn_h),
            rgba(220, 224, 234, 0.92 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        if interactive {
            push_hit(
                app,
                cx,
                sc,
                col_r.left,
                col_r.top,
                col_r.right - col_r.left,
                btn_h,
                UiAction::CalendarCycleColor,
            );
        }

        let rem_lbl = match app.calendar_form_reminder_mins {
            Some(60) => "Alert 1h",
            Some(m) => match m {
                5 => "Alert 5m",
                15 => "Alert 15m",
                30 => "Alert 30m",
                _ => "Alert On",
            },
            None => "Alert Off",
        };
        let rem_r = rect(ag_x + 80.0, by, ag_x + 146.0, by + btn_h);
        fill_rounded(dc, rem_r, 8.5, rgba(26, 26, 30, 0.95 * fade));
        stroke_rounded(dc, rem_r, 8.5, rgba(255, 255, 255, 0.08 * fade), 0.85);
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            rem_lbl,
            rem_r,
            rgba(205, 210, 222, 0.90 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(
                app,
                cx,
                sc,
                rem_r.left,
                rem_r.top,
                rem_r.right - rem_r.left,
                btn_h,
                UiAction::CalendarCycleReminder,
            );
        }

        let save_r = rect(ag_x + ag_w - 70.0, by, ag_x + ag_w - 12.0, by + btn_h);
        let can_r = rect(ag_x + ag_w - 134.0, by, ag_x + ag_w - 76.0, by + btn_h);
        fill_rounded(dc, can_r, 8.5, rgba(32, 33, 38, 0.94 * fade));
        stroke_rounded(dc, can_r, 8.5, rgba(255, 255, 255, 0.09 * fade), 0.85);
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Cancel",
            can_r,
            rgba(215, 220, 232, 0.92 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        fill_rounded(dc, save_r, 8.5, rgba_f(acc_r, acc_g, acc_b, 0.92 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Save",
            save_r,
            rgba(10, 12, 16, 0.96 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(app, cx, sc, can_r.left, can_r.top, can_r.right - can_r.left, btn_h, UiAction::CalendarCancelForm);
            push_hit(app, cx, sc, save_r.left, save_r.top, save_r.right - save_r.left, btn_h, UiAction::CalendarSaveForm);
        }
        app.calendar_agenda_max_scroll = 0.0;
        app.calendar_agenda_scroll_bounds_dip = None;
        return;
    }

    // Agenda header aligned strictly on unified header baseline (hdr_top..hdr_bot)
    let sync_r = rect(ag_x + ag_w - 122.0, hdr_top, ag_x + ag_w - 70.0, hdr_bot);
    let add_r = rect(ag_x + ag_w - 64.0, hdr_top, ag_x + ag_w - 10.0, hdr_bot);
    let date_hdr = format_ymd_pretty(app.calendar_selected_ymd);
    draw_text_aligned(
        dc,
        &gpu.styles.bold,
        &date_hdr,
        rect(ag_x + 12.0, hdr_top, sync_r.left - 8.0, hdr_bot),
        rgba(244, 246, 252, 0.96 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );

    // Sync & + Add pills
    let (sh, _) = app.control_anim(action_control_id(&UiAction::CalendarSyncNow));
    fill_rounded(dc, sync_r, 8.0, rgba(28, 29, 34, (0.72 + 0.22 * sh) * fade));
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        if app.calendar_sync_busy { "Sync..." } else { "Sync" },
        sync_r,
        if app.calendar_sync_busy {
            rgba_f(acc_r, acc_g, acc_b, 0.95 * fade)
        } else {
            rgba(205, 210, 222, 0.88 * fade)
        },
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(
            app,
            cx,
            sc,
            sync_r.left,
            sync_r.top,
            sync_r.right - sync_r.left,
            hdr_bot - hdr_top,
            UiAction::CalendarSyncNow,
        );
    }

    let (ah, _) = app.control_anim(action_control_id(&UiAction::CalendarOpenNewForm));
    fill_rounded(
        dc,
        add_r,
        8.0,
        rgba_f(acc_r, acc_g, acc_b, (0.18 + 0.16 * ah) * fade),
    );
    draw_text_aligned(
        dc,
        &gpu.styles.caption,
        "+ Add",
        add_r,
        rgba_f(acc_r, acc_g, acc_b, 0.98 * fade),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
    );
    if interactive {
        push_hit(
            app,
            cx,
            sc,
            add_r.left,
            add_r.top,
            add_r.right - add_r.left,
            hdr_bot - hdr_top,
            UiAction::CalendarOpenNewForm,
        );
    }

    let list_x = ag_x + 10.0;
    let list_y = y + 34.0;
    let list_w = ag_w - 22.0;
    let view_h = (h - 42.0).max(40.0);
    app.calendar_agenda_scroll_bounds_dip =
        Some((ag_x, list_y, ag_x + ag_w, list_y + view_h));

    if day_events.is_empty() {
        app.calendar_agenda_max_scroll = 0.0;
        app.calendar_agenda_scroll = 0.0;
        draw_empty_state(
            gpu,
            dc,
            rect(list_x, list_y, list_x + list_w, (list_y + view_h - 32.0).max(list_y + 72.0)),
            EmptyStateKind::Calendar,
            "No Events Scheduled",
            "Click + Add above or sync an .ics calendar feed.",
            (acc_r, acc_g, acc_b),
            fade,
        );
        let hint_r = rect(
            ag_x + (ag_w - 110.0) * 0.5,
            list_y + view_h - 28.0,
            ag_x + (ag_w + 110.0) * 0.5,
            list_y + view_h - 8.0,
        );
        fill_rounded(dc, hint_r, 8.0, rgba(26, 26, 30, 0.92 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "+ Add Event",
            hint_r,
            rgba_f(acc_r, acc_g, acc_b, 0.95 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive {
            push_hit(
                app,
                cx,
                sc,
                hint_r.left,
                hint_r.top,
                hint_r.right - hint_r.left,
                20.0,
                UiAction::CalendarOpenNewForm,
            );
        }
        return;
    }

    let mut total_h = 0.0_f32;
    let row_gap = 6.0_f32;
    for ev in &day_events {
        let has_sub = !ev.location.is_empty() || !ev.notes.is_empty();
        total_h += if has_sub { 54.0 } else { 42.0 } + row_gap;
    }
    let max_scroll = (total_h - view_h).max(0.0);
    app.calendar_agenda_max_scroll = max_scroll;
    app.calendar_agenda_scroll = app.calendar_agenda_scroll.clamp(0.0, max_scroll);
    let scroll_y = app.calendar_agenda_scroll;

    let clip_r = rect(list_x - 2.0, list_y, list_x + list_w + 2.0, list_y + view_h);
    dc.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

    let mut ry = list_y - scroll_y;
    for ev in &day_events {
        let has_sub = !ev.location.is_empty() || !ev.notes.is_empty();
        let rh = if has_sub { 54.0 } else { 42.0 };
        if ry + rh >= list_y && ry <= list_y + view_h {
            let rr = rect(list_x, ry, list_x + list_w, ry + rh);
            fill_rounded(dc, rr, 10.0, rgba(26, 26, 29, 0.96 * fade));
            let (er, eg, eb) = ev.color.rgb();
            fill_rounded(
                dc,
                rect(list_x + 6.0, ry + 8.0, list_x + 9.0, ry + rh - 8.0),
                1.5,
                rgba(er, eg, eb, 0.95 * fade),
            );

            let time_txt = format_event_time_range(
                ev.start_min,
                ev.end_min,
                app.config.clock_12h_format,
            );
            let meta_right = if ev.is_local() {
                list_x + list_w - 64.0
            } else {
                list_x + list_w - 10.0
            };
            let meta_txt = format!("{time_txt} · {}", ev.source_label());
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.caption,
                &meta_txt,
                rect(list_x + 15.0, ry + 5.0, meta_right, ry + 19.0),
                rgba(164, 170, 184, 0.85 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            let is_rtl = crate::render::markdown::contains_arabic_rtl(&ev.title);
            draw_text_bi(
                dc,
                if is_rtl { &gpu.styles.ar_body } else { &gpu.styles.small },
                &ev.title,
                rect(list_x + 15.0, ry + 19.0, meta_right, ry + 36.0),
                rgba(244, 246, 252, 0.96 * fade),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                is_rtl,
            );

            if has_sub {
                let sub = if !ev.location.is_empty() {
                    ev.location.as_str()
                } else {
                    ev.notes.as_str()
                };
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    sub,
                    rect(list_x + 15.0, ry + 35.0, list_x + list_w - 12.0, ry + 50.0),
                    rgba(148, 154, 168, 0.78 * fade),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
            }

            if ev.is_local() && interactive && ry >= list_y - 8.0 && ry + 26.0 <= list_y + view_h + 8.0 {
                let edit_r = rect(list_x + list_w - 58.0, ry + 6.0, list_x + list_w - 28.0, ry + 22.0);
                let del_r = rect(list_x + list_w - 24.0, ry + 6.0, list_x + list_w - 8.0, ry + 22.0);
                fill_rounded(dc, edit_r, 5.0, rgba(38, 40, 48, 0.88 * fade));
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    "Edit",
                    edit_r,
                    rgba(216, 220, 232, 0.90 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                fill_rounded(dc, del_r, 5.0, rgba(46, 28, 32, 0.88 * fade));
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    "×",
                    del_r,
                    rgba(248, 128, 146, 0.95 * fade),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                push_hit(
                    app,
                    cx,
                    sc,
                    edit_r.left,
                    edit_r.top.max(list_y),
                    edit_r.right - edit_r.left,
                    (edit_r.bottom.min(list_y + view_h) - edit_r.top.max(list_y)).max(1.0),
                    UiAction::CalendarEditLocal(ev.id.clone()),
                );
                push_hit(
                    app,
                    cx,
                    sc,
                    del_r.left,
                    del_r.top.max(list_y),
                    del_r.right - del_r.left,
                    (del_r.bottom.min(list_y + view_h) - del_r.top.max(list_y)).max(1.0),
                    UiAction::CalendarDeleteLocal(ev.id.clone()),
                );
            }
        }
        ry += rh + row_gap;
    }

    dc.PopAxisAlignedClip();

    if max_scroll > 1.0 {
        draw_oled_scrollbar(
            dc,
            app,
            cx,
            sc,
            OledScrollId::CalendarAgenda,
            ag_x + ag_w - 5.0,
            list_y + 2.0,
            list_y + view_h - 2.0,
            app.calendar_agenda_scroll,
            max_scroll,
            view_h,
            fade,
            Some((acc_r, acc_g, acc_b)),
        );
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_cal_input_box(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    placeholder: &str,
    field: FocusedField,
    fade: f32,
    interactive: bool,
    blink_on: bool,
    acc: (f32, f32, f32),
) {
    let text = match field {
        FocusedField::CalendarTitle => app.calendar_form_title.as_str(),
        FocusedField::CalendarDate => app.calendar_form_date.as_str(),
        FocusedField::CalendarStart => app.calendar_form_start.as_str(),
        FocusedField::CalendarEnd => app.calendar_form_end.as_str(),
        FocusedField::CalendarNotes => app.calendar_form_notes.as_str(),
        _ => "",
    }
    .to_string();
    let r = rect(x, y, x + w, y + h);
    let focused = app.focused_field == field;
    fill_rounded(
        dc,
        r,
        8.0,
        if focused {
            rgba(30, 32, 38, 0.98 * fade)
        } else {
            rgba(24, 24, 28, 0.94 * fade)
        },
    );
    if focused {
        stroke_rounded(dc, r, 8.0, rgba_f(acc.0, acc.1, acc.2, 0.86 * fade), 1.3);
    } else {
        stroke_rounded(dc, r, 8.0, rgba(255, 255, 255, 0.08 * fade), 0.85);
    }

    let tr = rect(x + 8.0, y + 1.0, x + w - 8.0, y + h - 1.0);
    if focused && app.single_line_select_all && !text.is_empty() {
        fill_rounded(
            dc,
            rect(x + 6.0, y + 4.0, (x + w - 6.0).min(x + 12.0 + text.len() as f32 * 6.5), y + h - 4.0),
            4.0,
            rgba_f(acc.0, acc.1, acc.2, 0.25 * fade),
        );
    }

    let disp = if text.is_empty() {
        placeholder.to_string()
    } else if focused && blink_on && !app.single_line_select_all {
        format!("{text}|")
    } else {
        text.to_string()
    };
    let col = if text.is_empty() {
        rgba(128, 134, 148, 0.70 * fade)
    } else {
        rgba(240, 243, 250, 0.96 * fade)
    };
    draw_text_aligned(
        dc,
        &gpu.styles.small,
        &disp,
        tr,
        col,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    if interactive {
        push_hit(app, cx, sc, x, y, w, h, UiAction::CalendarFocusField(field));
    }
}
