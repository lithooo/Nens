use super::*;

pub(super) unsafe fn draw_test_lab_grid_card(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    items: &[(&str, u32)],
) -> f32 {
    let cols = 2usize;
    let rows = items.len().div_ceil(cols);
    let pad = 12.0_f32;
    let gap_x = 10.0_f32;
    let gap_y = 8.0_f32;
    let btn_h = 34.0_f32;
    let card_h = pad * 2.0 + rows as f32 * btn_h + (rows.saturating_sub(1) as f32) * gap_y;
    draw_card_box(dc, rect(x, y, x + w, y + card_h));
    let btn_w = (w - pad * 2.0 - gap_x) * 0.5;
    for (idx, (lbl, code)) in items.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let bx = x + pad + col as f32 * (btn_w + gap_x);
        let by = y + pad + row as f32 * (btn_h + gap_y);
        let br = rect(bx, by, bx + btn_w, by + btn_h);
        fill_rounded(dc, br, 10.0, rgba(26, 26, 30, 1.0));
        draw_text_aligned(dc, &r.f_small, lbl, br, rgba(226, 232, 240, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox {
            x: br.left,
            y: br.top,
            w: btn_w,
            h: btn_h,
            action: SettingsAction::TriggerTestLab(*code),
            slider: None,
        });
    }
    y + card_h + 14.0
}

pub(super) unsafe fn draw_card_header(dc: &ID2D1DeviceContext, r: &SettingsRenderer, x: f32, y: f32, title: &str) -> f32 {
    draw_text_aligned(dc, &r.f_small, title, rect(x + 4.0, y, x + 560.0, y + 20.0), rgba(142, 148, 168, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    y + 24.0
}

pub(super) unsafe fn draw_card_box(dc: &ID2D1DeviceContext, r_box: D2D_RECT_F) {
    fill_rounded(dc, r_box, 14.0, rgba(20, 20, 23, 1.0));
    stroke_rounded(dc, r_box, 14.0, rgba(255, 255, 255, 0.05), 1.0);
}

pub(super) unsafe fn draw_row_divider(dc: &ID2D1DeviceContext, x: f32, y: f32, w: f32) {
    if let Some(br) = solid_brush(dc, rgba(255, 255, 255, 0.06)) {
        dc.DrawLine(Vector2::new(x + 14.0, y), Vector2::new(x + w - 14.0, y), &*br, 1.0, None);
    }
}

pub(super) unsafe fn draw_toggle_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    on: bool,
    act: SettingsAction,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + w - 70.0, y + 48.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let sw_x = x + w - 58.0;
    let sw_y = y + 12.0;
    let sw_r = rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0);
    fill_rounded(dc, sw_r, 12.0, if on { rgba(52, 199, 89, 1.0) } else { rgba(58, 61, 74, 1.0) });
    let knob_x = if on { sw_x + 20.0 } else { sw_x + 2.0 };
    fill_rounded(dc, rect(knob_x, sw_y + 2.0, knob_x + 20.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
    g.hit_boxes.push(HitBox { x: sw_x - 6.0, y, w: 62.0, h: 48.0, action: act, slider: None });
    if divider { draw_row_divider(dc, x, y + 48.0, w); }
}

pub(super) unsafe fn draw_slider_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    ratio: f32,
    val_label: &str,
    kind: SliderKind,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + w - 210.0, y + 48.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let track_x = x + w - 196.0;
    let track_w = 132.0;
    let cy = y + 24.0;
    let (cx_d, cy_d) = g.cursor_dip;
    let dragging = g.active_slider.is_some_and(|(k, _, _)| k == kind);
    let hovered = cx_d >= track_x - 6.0 && cx_d <= track_x + track_w + 6.0 && cy_d >= y + 6.0 && cy_d <= y + 42.0;
    crate::render::ui::oled_controls::draw_oled_slider(
        dc,
        track_x,
        track_w,
        cy,
        ratio.clamp(0.0, 1.0),
        if hovered { 0.9 } else { 0.0 },
        dragging,
        false,
        1.0,
        None,
        0.0,
    );
    draw_text_aligned(dc, &r.f_mono, val_label, rect(track_x + track_w + 8.0, y, x + w - 12.0, y + 48.0), rgba(226, 232, 240, 0.90), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
    g.hit_boxes.push(HitBox {
        x: track_x - 4.0,
        y: y + 8.0,
        w: track_w + 8.0,
        h: 32.0,
        action: SettingsAction::SetSliderRatio(kind, ratio),
        slider: Some(kind),
    });
    if divider {
        draw_row_divider(dc, x, y + 48.0, w);
    }
}

pub(super) unsafe fn draw_stepper_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    val: &str,
    dec: SettingsAction,
    inc: SettingsAction,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + w - 140.0, y + 48.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let sx = x + w - 130.0;
    let sy = y + 10.0;
    fill_rounded(dc, rect(sx, sy, sx + 30.0, sy + 28.0), 7.0, rgba(255, 255, 255, 0.09));
    draw_text_aligned(dc, &r.f_bold, "-", rect(sx, sy, sx + 30.0, sy + 28.0), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: sx, y: sy, w: 30.0, h: 28.0, action: dec, slider: None });

    draw_text_aligned(dc, &r.f_bold, val, rect(sx + 32.0, sy, sx + 82.0, sy + 28.0), rgba(147, 197, 253, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);

    fill_rounded(dc, rect(sx + 84.0, sy, sx + 114.0, sy + 28.0), 7.0, rgba(255, 255, 255, 0.09));
    draw_text_aligned(dc, &r.f_bold, "+", rect(sx + 84.0, sy, sx + 114.0, sy + 28.0), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: sx + 84.0, y: sy, w: 30.0, h: 28.0, action: inc, slider: None });
    if divider { draw_row_divider(dc, x, y + 48.0, w); }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_hotkey_row_with_conflict(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    cur: String,
    recording: bool,
    conflict: Option<&str>,
    act: SettingsAction,
    divider: bool,
) {
    if let Some(conf) = conflict {
        draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y + 3.0, x + w - 216.0, y + 25.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
        let warn_r = rect(x + 16.0, y + 24.0, x + w - 216.0, y + 43.0);
        draw_text_aligned(dc, &r.f_small, &format!("⚠ Conflicts: {conf}"), warn_r, rgba(251, 191, 36, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    } else {
        draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + w - 210.0, y + 46.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    }
    let br = rect(x + w - 200.0, y + 9.0, x + w - 16.0, y + 37.0);
    fill_rounded(dc, br, 8.0, if recording { rgba(234, 179, 8, 0.25) } else { rgba(255, 255, 255, 0.09) });
    if recording {
        stroke_rounded(dc, br, 8.0, rgba(250, 204, 21, 0.8), 1.0);
    } else if conflict.is_some() {
        stroke_rounded(dc, br, 8.0, rgba(251, 191, 36, 0.72), 1.0);
    }
    let txt = if recording { "Press combo...".to_string() } else { cur };
    draw_text_aligned(dc, &r.f_mono, &txt, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: 184.0, h: 28.0, action: act, slider: None });
    if divider { draw_row_divider(dc, x, y + 46.0, w); }
}

pub(super) unsafe fn draw_button_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    btn: &str,
    act: SettingsAction,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + w - 150.0, y + 46.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let br = rect(x + w - 140.0, y + 9.0, x + w - 16.0, y + 37.0);
    fill_rounded(dc, br, 8.0, rgba(255, 255, 255, 0.11));
    draw_text_aligned(dc, &r.f_small, btn, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: 124.0, h: 28.0, action: act, slider: None });
    if divider { draw_row_divider(dc, x, y + 46.0, w); }
}

pub(super) unsafe fn draw_info_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    val: &str,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + 220.0, y + 48.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_mono, val, rect(x + 220.0, y, x + w - 16.0, y + 48.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
    if divider { draw_row_divider(dc, x, y + 48.0, w); }
}

pub(super) unsafe fn draw_coord_inputs(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
) {
    draw_text_aligned(dc, &r.f_body, "Latitude:", rect(x + 16.0, y + 10.0, x + 96.0, y + 42.0), rgba(212, 214, 224, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let lr = rect(x + 98.0, y + 10.0, x + 216.0, y + 42.0);
    let lf = g.focused == EditField::Lat;
    fill_rounded(dc, lr, 7.0, rgba(12, 14, 20, 1.0));
    stroke_rounded(dc, lr, 7.0, if lf { rgba(10, 132, 255, 0.9) } else { rgba(255, 255, 255, 0.12) }, 1.0);
    let ldisp = if lf { format!("{}|", g.lat_buf) } else { g.lat_buf.clone() };
    draw_text_aligned(dc, &r.f_mono, &ldisp, rect(lr.left + 8.0, lr.top, lr.right - 8.0, lr.bottom), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: lr.left, y: lr.top, w: 118.0, h: 32.0, action: SettingsAction::FocusField(EditField::Lat), slider: None });

    draw_text_aligned(dc, &r.f_body, "Longitude:", rect(x + 236.0, y + 10.0, x + 324.0, y + 42.0), rgba(212, 214, 224, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let rr = rect(x + 328.0, y + 10.0, x + 446.0, y + 42.0);
    let rf = g.focused == EditField::Lng;
    fill_rounded(dc, rr, 7.0, rgba(12, 14, 20, 1.0));
    stroke_rounded(dc, rr, 7.0, if rf { rgba(10, 132, 255, 0.9) } else { rgba(255, 255, 255, 0.12) }, 1.0);
    let rdisp = if rf { format!("{}|", g.lng_buf) } else { g.lng_buf.clone() };
    draw_text_aligned(dc, &r.f_mono, &rdisp, rect(rr.left + 8.0, rr.top, rr.right - 8.0, rr.bottom), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: rr.left, y: rr.top, w: 118.0, h: 32.0, action: SettingsAction::FocusField(EditField::Lng), slider: None });

    draw_row_divider(dc, x, y + 54.0, w);
}

pub(super) unsafe fn draw_sidebar_glyph(dc: &ID2D1DeviceContext, sec: SettingsSection, cx: f32, cy: f32) {
    let Some(w) = solid_brush(dc, rgba(255, 255, 255, 0.96)) else { return };
    match sec {
        SettingsSection::General | SettingsSection::Diagnostics => {
            dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 4.5, radiusY: 4.5 }, &*w, 1.8, None);
        }
        SettingsSection::DisplayAutoHide => {
            dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx - 5.5, cy - 4.0, cx + 5.5, cy + 3.5), radiusX: 1.5, radiusY: 1.5 }, &*w, 1.5, None);
        }
        SettingsSection::Appearance => {
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 4.8, radiusY: 4.8 }, &*w);
        }
        SettingsSection::Pages => {
            dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx - 5.0, cy - 4.5, cx - 0.8, cy + 4.5), radiusX: 1.2, radiusY: 1.2 }, &*w, 1.3, None);
            dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx + 0.8, cy - 4.5, cx + 5.0, cy + 4.5), radiusX: 1.2, radiusY: 1.2 }, &*w, 1.3, None);
        }
        SettingsSection::Widgets => {
            for r_i in 0..2 {
                for c_i in 0..2 {
                    let bx = cx - 4.8 + c_i as f32 * 5.2;
                    let by = cy - 4.8 + r_i as f32 * 5.2;
                    dc.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: rect(bx, by, bx + 4.0, by + 4.0), radiusX: 1.2, radiusY: 1.2 },
                        &*w,
                    );
                }
            }
        }
        SettingsSection::Calendar => {
            dc.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: rect(cx - 5.0, cy - 4.4, cx + 5.0, cy + 5.0), radiusX: 2.0, radiusY: 2.0 },
                &*w,
                1.4,
                None,
            );
            dc.DrawLine(Vector2::new(cx - 4.5, cy - 1.6), Vector2::new(cx + 4.5, cy - 1.6), &*w, 1.2, None);
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx - 1.8, cy + 1.8), radiusX: 1.3, radiusY: 1.3 }, &*w);
        }
        SettingsSection::MusicLyrics => {
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx - 2.0, cy + 3.0), radiusX: 2.5, radiusY: 2.0 }, &*w);
            dc.DrawLine(Vector2::new(cx + 0.5, cy + 3.0), Vector2::new(cx + 0.5, cy - 5.0), &*w, 1.6, None);
            dc.DrawLine(Vector2::new(cx + 0.5, cy - 5.0), Vector2::new(cx + 5.0, cy - 3.5), &*w, 1.8, None);
        }
        SettingsSection::Ai => {
            dc.DrawLine(Vector2::new(cx, cy - 5.5), Vector2::new(cx, cy + 5.5), &*w, 1.6, None);
            dc.DrawLine(Vector2::new(cx - 5.5, cy), Vector2::new(cx + 5.5, cy), &*w, 1.6, None);
        }
        SettingsSection::Prayer => {
            dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 5.0, radiusY: 5.0 }, &*w, 1.8, None);
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx + 2.0, cy - 1.0), radiusX: 2.0, radiusY: 2.0 }, &*w);
        }
        SettingsSection::ShelfClipboard | SettingsSection::HudPopups => {
            dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx - 5.0, cy - 4.5, cx + 5.0, cy + 4.5), radiusX: 2.0, radiusY: 2.0 }, &*w);
        }
        SettingsSection::Recorder => {
            dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 5.0, radiusY: 5.0 }, &*w, 1.6, None);
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 2.3, radiusY: 2.3 }, &*w);
        }
        SettingsSection::PhoneDrop => {
            dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx - 3.6, cy - 5.4, cx + 3.6, cy + 5.4), radiusX: 1.5, radiusY: 1.5 }, &*w, 1.5, None);
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy + 3.4), radiusX: 0.9, radiusY: 0.9 }, &*w);
        }
        SettingsSection::TestLab => {
            dc.DrawLine(Vector2::new(cx - 4.0, cy - 3.5), Vector2::new(cx + 4.0, cy - 3.5), &*w, 1.5, None);
            dc.DrawLine(Vector2::new(cx - 2.0, cy - 3.5), Vector2::new(cx - 4.2, cy + 4.2), &*w, 1.5, None);
            dc.DrawLine(Vector2::new(cx + 2.0, cy - 3.5), Vector2::new(cx + 4.2, cy + 4.2), &*w, 1.5, None);
            dc.DrawLine(Vector2::new(cx - 4.2, cy + 4.2), Vector2::new(cx + 4.2, cy + 4.2), &*w, 1.5, None);
        }
    }
}

