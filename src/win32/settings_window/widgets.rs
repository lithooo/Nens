use super::*;

pub(super) const CARD_GAP: f32 = 14.0;
pub(super) const ROW_PAD_X: f32 = 16.0;
pub(super) const ROW_PAD_Y: f32 = 11.0;
pub(super) const CTRL_GUTTER: f32 = 16.0;

pub(super) unsafe fn measure_wrapped_text_h(
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_w: f32,
) -> f32 {
    if text.trim().is_empty() {
        return 0.0;
    }
    let lang = crate::i18n::active_language();
    let localized = crate::i18n::tr(lang, text);
    let _ = fmt.SetWordWrapping(windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_WRAP);
    let utf16: Vec<u16> = localized.encode_utf16().collect();
    if let Ok(layout) = dwrite.CreateTextLayout(&utf16, fmt, max_w.max(60.0), 400.0) {
        let mut metrics = Default::default();
        if layout.GetMetrics(&mut metrics).is_ok() {
            return metrics.height.ceil().max(13.0);
        }
    }
    16.0
}

pub(super) unsafe fn draw_card_header(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    x: f32,
    y: f32,
    w: f32,
    title: &str,
) -> f32 {
    draw_text_aligned(
        dc,
        &r.f_bold,
        title,
        rect(x + 4.0, y, x + w - 4.0, y + 22.0),
        rgba(222, 228, 244, 0.98),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    y + 26.0
}

pub(super) unsafe fn draw_card_box(dc: &ID2D1DeviceContext, r_box: D2D_RECT_F) {
    fill_rounded(dc, r_box, 14.0, rgba(18, 18, 21, 1.0));
    stroke_rounded(dc, r_box, 14.0, rgba(255, 255, 255, 0.055), 1.0);
}

pub(super) unsafe fn draw_row_divider(dc: &ID2D1DeviceContext, x: f32, y: f32, w: f32) {
    if let Some(br) = solid_brush(dc, rgba(31, 31, 36, 1.0)) {
        dc.DrawLine(Vector2::new(x + 16.0, y), Vector2::new(x + w - 16.0, y), &*br, 1.0, None);
    }
}

pub(super) unsafe fn draw_highlight_pulse(
    dc: &ID2D1DeviceContext,
    r_box: D2D_RECT_F,
    radius: f32,
    alpha: f32,
) {
    if alpha <= 0.01 {
        return;
    }
    fill_rounded(dc, r_box, radius, rgba(56, 189, 248, 0.11 * alpha));
    stroke_rounded(dc, r_box, radius, rgba(56, 189, 248, 0.90 * alpha), 1.7);
}

pub(super) unsafe fn draw_card_highlight_if_active(
    dc: &ID2D1DeviceContext,
    g: &SettingsBridge,
    id: &str,
    r_box: D2D_RECT_F,
    radius: f32,
) {
    let a = g.highlight_alpha(id);
    if a > 0.01 {
        draw_highlight_pulse(dc, r_box, radius, a);
    }
}

pub(super) unsafe fn draw_collapsible_drawer(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    drawer_id: AdvancedDrawerId,
    title: &str,
    subtitle: &str,
    anchor_id: &'static str,
    cy_base: f32,
) -> (f32, bool) {
    let is_open = g.is_drawer_open(drawer_id);
    let badge_w = 78.0_f32;
    let text_left = x + 36.0;
    let text_right = (x + w - badge_w - 24.0).max(text_left + 120.0);
    let text_w = text_right - text_left;
    let title_h = measure_wrapped_text_h(&r.dwrite, &r.f_bold, title, text_w).max(18.0);
    let sub_h = measure_wrapped_text_h(&r.dwrite, &r.f_small, subtitle, text_w).max(15.0);
    let box_h = (ROW_PAD_Y + title_h + 2.0 + sub_h + ROW_PAD_Y).max(58.0);

    let box_r = rect(x, y, x + w, y + box_h);
    let (cx_d, cy_d) = g.cursor_dip;
    let hov = cx_d >= box_r.left && cx_d <= box_r.right && cy_d >= box_r.top && cy_d <= box_r.bottom;

    fill_rounded(
        dc,
        box_r,
        14.0,
        if is_open {
            rgba(22, 22, 27, 1.0)
        } else if hov {
            rgba(24, 24, 29, 1.0)
        } else {
            rgba(18, 18, 21, 1.0)
        },
    );
    stroke_rounded(
        dc,
        box_r,
        14.0,
        if is_open {
            rgba(139, 92, 246, 0.36)
        } else {
            rgba(255, 255, 255, 0.065)
        },
        1.0,
    );

    let drawer_t = g.drawer_springs[drawer_id.index()].value.clamp(0.0, 1.0);
    let chev_col = if is_open || drawer_t > 0.25 {
        rgba(196, 181, 253, 0.98)
    } else {
        rgba(165, 172, 190, 0.90)
    };
    let chev_cx = x + 23.0;
    let chev_cy = y + box_h * 0.5;
    let mut prev_tx = Matrix3x2::identity();
    dc.GetTransform(&mut prev_tx);
    let rot_tx = Matrix3x2::translation(-chev_cx, -chev_cy)
        * Matrix3x2::rotation(drawer_t * std::f32::consts::FRAC_PI_2)
        * Matrix3x2::translation(chev_cx, chev_cy)
        * prev_tx;
    dc.SetTransform(&rot_tx);
    if let Some(br) = solid_brush(dc, chev_col) {
        dc.DrawLine(
            Vector2::new(chev_cx - 2.2, chev_cy - 4.0),
            Vector2::new(chev_cx + 2.2, chev_cy),
            &*br,
            1.6,
            r.round_stroke.as_ref(),
        );
        dc.DrawLine(
            Vector2::new(chev_cx + 2.2, chev_cy),
            Vector2::new(chev_cx - 2.2, chev_cy + 4.0),
            &*br,
            1.6,
            r.round_stroke.as_ref(),
        );
    }
    dc.SetTransform(&prev_tx);

    draw_text_aligned(
        dc,
        &r.f_bold,
        title,
        rect(text_left, y + ROW_PAD_Y, text_right, y + ROW_PAD_Y + title_h + 2.0),
        rgba(244, 244, 248, 0.98),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        false,
    );
    draw_text_aligned(
        dc,
        &r.f_small,
        subtitle,
        rect(text_left, y + ROW_PAD_Y + title_h + 2.0, text_right, y + box_h - 6.0),
        rgba(148, 154, 174, 0.90),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        false,
    );

    let pill_r = rect(x + w - badge_w - 14.0, y + (box_h - 24.0) * 0.5, x + w - 14.0, y + (box_h + 24.0) * 0.5);
    fill_rounded(dc, pill_r, 8.0, rgba(139, 92, 246, 0.18));
    stroke_rounded(dc, pill_r, 8.0, rgba(139, 92, 246, 0.36), 0.8);
    draw_text_aligned(dc, &r.f_small, "Advanced", pill_r, rgba(216, 180, 254, 0.98), DWRITE_TEXT_ALIGNMENT_CENTER, true);

    g.record_anchor(anchor_id, y - cy_base, box_h);
    draw_card_highlight_if_active(dc, g, anchor_id, box_r, 14.0);

    g.hit_boxes.push(HitBox {
        x: box_r.left,
        y: box_r.top,
        w,
        h: box_h,
        action: SettingsAction::ToggleAdvancedDrawer(drawer_id),
        slider: None,
    });

    let gap = 10.0 + (CARD_GAP - 10.0) * (1.0 - drawer_t);
    (y + box_h + gap, drawer_t > 0.01)
}

pub(super) unsafe fn draw_animated_drawer_body<F>(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    cy_base: f32,
    drawer_id: AdvancedDrawerId,
    build_body: F,
) -> f32
where
    F: FnOnce(&ID2D1DeviceContext, &SettingsRenderer, &mut SettingsBridge, f32, f32, f32, f32) -> f32,
{
    let idx = drawer_id.index();
    let drawer_t = g.drawer_springs[idx].value.clamp(0.0, 1.0);
    if drawer_t <= 0.01 {
        return y;
    }
    let hit_len_before = g.hit_boxes.len();
    let est_h = g.drawer_content_heights[idx];
    let use_clip = drawer_t < 0.999;
    if use_clip {
        let clip_h = if est_h > 1.0 { (est_h * drawer_t).max(1.0) } else { 1.0 };
        dc.PushAxisAlignedClip(
            &rect(x - 4.0, y, x + w + 4.0, y + clip_h),
            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        );
    }
    let end_y = build_body(dc, r, g, x, y, w, cy_base);
    let measured_h = (end_y - y).max(0.0);
    g.drawer_content_heights[idx] = measured_h;
    if use_clip {
        dc.PopAxisAlignedClip();
    }
    if drawer_t < 0.85 {
        g.hit_boxes.truncate(hit_len_before);
    }
    y + measured_h * drawer_t
}

pub(super) enum CardRow<'a> {
    Toggle {
        id: &'static str,
        title: &'a str,
        subtitle: &'a str,
        on: bool,
        action: SettingsAction,
    },
    ToggleWithButton {
        id: &'static str,
        title: &'a str,
        subtitle: &'a str,
        on: bool,
        action: SettingsAction,
        btn_label: &'a str,
        btn_action: SettingsAction,
    },
    Slider {
        id: &'static str,
        title: &'a str,
        subtitle: &'a str,
        ratio: f32,
        val_label: String,
        kind: SliderKind,
    },
    Stepper {
        id: &'static str,
        title: &'a str,
        subtitle: &'a str,
        val_label: String,
        dec: SettingsAction,
        inc: SettingsAction,
    },
    Button {
        id: &'static str,
        title: &'a str,
        subtitle: &'a str,
        btn_label: String,
        action: SettingsAction,
    },
    Hotkey {
        id: &'static str,
        title: &'a str,
        subtitle: &'a str,
        combo: String,
        recording: bool,
        conflict: Option<String>,
        action: SettingsAction,
    },
    Info {
        id: &'static str,
        title: &'a str,
        subtitle: &'a str,
        val_label: String,
    },
}

impl<'a> CardRow<'a> {
    fn id(&self) -> &'static str {
        match self {
            Self::Toggle { id, .. }
            | Self::ToggleWithButton { id, .. }
            | Self::Slider { id, .. }
            | Self::Stepper { id, .. }
            | Self::Button { id, .. }
            | Self::Hotkey { id, .. }
            | Self::Info { id, .. } => id,
        }
    }

    fn right_reserved_w(&self) -> f32 {
        match self {
            Self::Toggle { .. } => 60.0,
            Self::ToggleWithButton { .. } => 122.0,
            Self::Slider { .. } => 204.0,
            Self::Stepper { .. } => 134.0,
            Self::Button { btn_label, .. } => {
                let bw = (btn_label.chars().count() as f32 * 6.8 + 26.0).clamp(112.0, 178.0);
                bw + 16.0
            }
            Self::Hotkey { .. } => 194.0,
            Self::Info { .. } => 196.0,
        }
    }

    unsafe fn measure_h(&self, r: &SettingsRenderer, w: f32) -> f32 {
        let right_w = self.right_reserved_w();
        let text_left = ROW_PAD_X;
        let text_right = (w - right_w - CTRL_GUTTER).max(text_left + 120.0);
        let text_w = text_right - text_left;
        let (title, sub, conflict_extra) = match self {
            Self::Toggle { title, subtitle, .. }
            | Self::ToggleWithButton { title, subtitle, .. }
            | Self::Slider { title, subtitle, .. }
            | Self::Stepper { title, subtitle, .. }
            | Self::Button { title, subtitle, .. }
            | Self::Info { title, subtitle, .. } => (*title, *subtitle, 0.0),
            Self::Hotkey { title, subtitle, conflict, .. } => {
                (*title, *subtitle, if conflict.is_some() { 18.0 } else { 0.0 })
            }
        };
        let th = measure_wrapped_text_h(&r.dwrite, &r.f_body, title, text_w).max(18.0);
        let sh = measure_wrapped_text_h(&r.dwrite, &r.f_small, sub, text_w).max(15.0);
        (ROW_PAD_Y + th + 2.5 + sh + conflict_extra + ROW_PAD_Y).max(58.0)
    }
}

pub(super) unsafe fn draw_settings_card(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    cy_base: f32,
    rows: &[CardRow<'_>],
) -> f32 {
    if rows.is_empty() {
        return y;
    }
    let heights: Vec<f32> = rows.iter().map(|row| row.measure_h(r, w)).collect();
    let card_h: f32 = heights.iter().sum();
    draw_card_box(dc, rect(x, y, x + w, y + card_h));

    let mut ry = y;
    for (idx, (row, &row_h)) in rows.iter().zip(heights.iter()).enumerate() {
        let right_w = row.right_reserved_w();
        let text_left = x + ROW_PAD_X;
        let text_right = (x + w - right_w - CTRL_GUTTER).max(text_left + 120.0);
        let text_w = text_right - text_left;
        let ctrl_cy = ry + row_h * 0.5;
        let row_id = row.id();

        g.record_anchor(row_id, ry - cy_base, row_h);
        let hl = g.highlight_alpha(row_id);
        if hl > 0.01 {
            draw_highlight_pulse(dc, rect(x + 2.0, ry + 2.0, x + w - 2.0, ry + row_h - 2.0), 12.0, hl);
        }

        let (title, sub) = match row {
            CardRow::Toggle { title, subtitle, .. }
            | CardRow::ToggleWithButton { title, subtitle, .. }
            | CardRow::Slider { title, subtitle, .. }
            | CardRow::Stepper { title, subtitle, .. }
            | CardRow::Button { title, subtitle, .. }
            | CardRow::Hotkey { title, subtitle, .. }
            | CardRow::Info { title, subtitle, .. } => (*title, *subtitle),
        };
        let th = measure_wrapped_text_h(&r.dwrite, &r.f_body, title, text_w).max(18.0);
        draw_text_aligned(
            dc,
            &r.f_body,
            title,
            rect(text_left, ry + ROW_PAD_Y, text_right, ry + ROW_PAD_Y + th + 2.0),
            rgba(244, 244, 248, 0.98),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            false,
        );
        let sub_top = ry + ROW_PAD_Y + th + 2.5;
        let sh = measure_wrapped_text_h(&r.dwrite, &r.f_small, sub, text_w).max(15.0);
        draw_text_aligned(
            dc,
            &r.f_small,
            sub,
            rect(text_left, sub_top, text_right, sub_top + sh + 2.0),
            rgba(148, 154, 174, 0.92),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            false,
        );

        match row {
            CardRow::ToggleWithButton { on, action, btn_label, btn_action, .. } => {
                let sw_x = x + w - 58.0;
                let sw_y = ctrl_cy - 12.0;
                let btn_w = 54.0_f32;
                let br = rect(sw_x - 8.0 - btn_w, ctrl_cy - 13.0, sw_x - 8.0, ctrl_cy + 13.0);
                let (cx_d, cy_d) = g.cursor_dip;
                let hov = cx_d >= br.left && cx_d <= br.right && cy_d >= br.top && cy_d <= br.bottom;
                fill_rounded(
                    dc,
                    br,
                    8.0,
                    if hov { rgba(56, 189, 248, 0.28) } else { rgba(255, 255, 255, 0.10) },
                );
                stroke_rounded(
                    dc,
                    br,
                    8.0,
                    if hov { rgba(56, 189, 248, 0.65) } else { rgba(255, 255, 255, 0.10) },
                    0.8,
                );
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    btn_label,
                    br,
                    if hov { rgba(224, 242, 254, 1.0) } else { rgba(244, 244, 248, 0.96) },
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: br.left,
                    y: br.top,
                    w: btn_w,
                    h: 26.0,
                    action: btn_action.clone(),
                    slider: None,
                });

                let sw_r = rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0);
                fill_rounded(
                    dc,
                    sw_r,
                    12.0,
                    if *on { rgba(52, 199, 89, 1.0) } else { rgba(58, 61, 74, 1.0) },
                );
                let knob_x = if *on { sw_x + 20.0 } else { sw_x + 2.0 };
                fill_rounded(
                    dc,
                    rect(knob_x, sw_y + 2.0, knob_x + 20.0, sw_y + 22.0),
                    10.0,
                    rgba(255, 255, 255, 1.0),
                );
                g.hit_boxes.push(HitBox {
                    x: sw_x - 4.0,
                    y: ry,
                    w: 58.0,
                    h: row_h,
                    action: action.clone(),
                    slider: None,
                });
            }
            CardRow::Toggle { on, action, .. } => {
                let sw_x = x + w - 58.0;
                let sw_y = ctrl_cy - 12.0;
                let sw_r = rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0);
                fill_rounded(
                    dc,
                    sw_r,
                    12.0,
                    if *on { rgba(52, 199, 89, 1.0) } else { rgba(58, 61, 74, 1.0) },
                );
                let knob_x = if *on { sw_x + 20.0 } else { sw_x + 2.0 };
                fill_rounded(
                    dc,
                    rect(knob_x, sw_y + 2.0, knob_x + 20.0, sw_y + 22.0),
                    10.0,
                    rgba(255, 255, 255, 1.0),
                );
                g.hit_boxes.push(HitBox {
                    x: sw_x - 6.0,
                    y: ry,
                    w: 62.0,
                    h: row_h,
                    action: action.clone(),
                    slider: None,
                });
            }
            CardRow::Slider { ratio, val_label, kind, .. } => {
                let track_x = x + w - 198.0;
                let track_w = 128.0;
                let (cx_d, cy_d) = g.cursor_dip;
                let dragging = g.active_slider.is_some_and(|(k, _, _)| k == *kind);
                let hovered = cx_d >= track_x - 6.0
                    && cx_d <= track_x + track_w + 6.0
                    && cy_d >= ry + 4.0
                    && cy_d <= ry + row_h - 4.0;
                crate::render::ui::oled_controls::draw_oled_slider(
                    dc,
                    track_x,
                    track_w,
                    ctrl_cy,
                    ratio.clamp(0.0, 1.0),
                    if hovered { 0.9 } else { 0.0 },
                    dragging,
                    false,
                    1.0,
                    None,
                    0.0,
                );
                draw_text_aligned(
                    dc,
                    &r.f_mono,
                    val_label,
                    rect(track_x + track_w + 8.0, ry, x + w - 14.0, ry + row_h),
                    rgba(226, 232, 240, 0.92),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: track_x - 4.0,
                    y: ctrl_cy - 16.0,
                    w: track_w + 8.0,
                    h: 32.0,
                    action: SettingsAction::SetSliderRatio(*kind, *ratio),
                    slider: Some(*kind),
                });
            }
            CardRow::Stepper { val_label, dec, inc, .. } => {
                let sx = x + w - 130.0;
                let sy = ctrl_cy - 14.0;
                fill_rounded(dc, rect(sx, sy, sx + 30.0, sy + 28.0), 7.0, rgba(255, 255, 255, 0.09));
                draw_text_aligned(dc, &r.f_bold, "-", rect(sx, sy, sx + 30.0, sy + 28.0), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: sx, y: sy, w: 30.0, h: 28.0, action: dec.clone(), slider: None });

                draw_text_aligned(dc, &r.f_bold, val_label, rect(sx + 32.0, sy, sx + 82.0, sy + 28.0), rgba(147, 197, 253, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);

                fill_rounded(dc, rect(sx + 84.0, sy, sx + 114.0, sy + 28.0), 7.0, rgba(255, 255, 255, 0.09));
                draw_text_aligned(dc, &r.f_bold, "+", rect(sx + 84.0, sy, sx + 114.0, sy + 28.0), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: sx + 84.0, y: sy, w: 30.0, h: 28.0, action: inc.clone(), slider: None });
            }
            CardRow::Button { btn_label, action, .. } => {
                let bw = right_w - 16.0;
                let br = rect(x + w - 16.0 - bw, ctrl_cy - 14.0, x + w - 16.0, ctrl_cy + 14.0);
                let (cx_d, cy_d) = g.cursor_dip;
                let hov = cx_d >= br.left && cx_d <= br.right && cy_d >= br.top && cy_d <= br.bottom;
                fill_rounded(dc, br, 8.0, if hov { rgba(255, 255, 255, 0.16) } else { rgba(255, 255, 255, 0.10) });
                draw_text_aligned(dc, &r.f_small, btn_label, br, rgba(255, 255, 255, 0.98), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: bw, h: 28.0, action: action.clone(), slider: None });
            }
            CardRow::Hotkey { combo, recording, conflict, action, .. } => {
                if let Some(conf) = conflict {
                    draw_text_aligned(
                        dc,
                        &r.f_small,
                        &format!("⚠ Conflicts: {conf}"),
                        rect(text_left, sub_top + sh + 2.0, text_right, ry + row_h - 6.0),
                        rgba(251, 191, 36, 0.96),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                        true,
                    );
                }
                let br = rect(x + w - 194.0, ctrl_cy - 14.0, x + w - 16.0, ctrl_cy + 14.0);
                fill_rounded(dc, br, 8.0, if *recording { rgba(234, 179, 8, 0.25) } else { rgba(255, 255, 255, 0.09) });
                if *recording {
                    stroke_rounded(dc, br, 8.0, rgba(250, 204, 21, 0.8), 1.0);
                } else if conflict.is_some() {
                    stroke_rounded(dc, br, 8.0, rgba(251, 191, 36, 0.72), 1.0);
                }
                let txt = if *recording { "Press combo..." } else { combo.as_str() };
                draw_text_aligned(dc, &r.f_mono, txt, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: 178.0, h: 28.0, action: action.clone(), slider: None });
            }
            CardRow::Info { val_label, .. } => {
                draw_text_aligned(
                    dc,
                    &r.f_mono,
                    val_label,
                    rect(text_right + 12.0, ry, x + w - 16.0, ry + row_h),
                    rgba(176, 184, 204, 0.95),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
            }
        }

        if idx + 1 < rows.len() {
            draw_row_divider(dc, x, ry + row_h, w);
        }
        ry += row_h;
    }
    y + card_h + CARD_GAP
}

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
    y + card_h + CARD_GAP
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
        SettingsSection::General => {
            dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 4.6, radiusY: 4.6 }, &*w, 1.7, None);
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 1.5, radiusY: 1.5 }, &*w);
        }
        SettingsSection::Appearance => {
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 4.8, radiusY: 4.8 }, &*w);
        }
        SettingsSection::MotionAndFeel => {
            dc.DrawLine(Vector2::new(cx - 5.2, cy + 2.2), Vector2::new(cx - 1.5, cy - 3.6), &*w, 1.6, None);
            dc.DrawLine(Vector2::new(cx - 1.5, cy - 3.6), Vector2::new(cx + 1.8, cy + 3.4), &*w, 1.6, None);
            dc.DrawLine(Vector2::new(cx + 1.8, cy + 3.4), Vector2::new(cx + 5.2, cy - 2.2), &*w, 1.6, None);
        }
        SettingsSection::MediaAndHud => {
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx - 2.0, cy + 3.0), radiusX: 2.5, radiusY: 2.0 }, &*w);
            dc.DrawLine(Vector2::new(cx + 0.5, cy + 3.0), Vector2::new(cx + 0.5, cy - 5.0), &*w, 1.6, None);
            dc.DrawLine(Vector2::new(cx + 0.5, cy - 5.0), Vector2::new(cx + 5.0, cy - 3.5), &*w, 1.8, None);
        }
        SettingsSection::WidgetsAndCalendar => {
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
        SettingsSection::Productivity => {
            dc.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: rect(cx - 5.0, cy - 4.6, cx + 5.0, cy + 4.6), radiusX: 2.0, radiusY: 2.0 },
                &*w,
                1.4,
                None,
            );
            dc.DrawLine(Vector2::new(cx - 2.6, cy + 0.2), Vector2::new(cx - 0.5, cy + 2.2), &*w, 1.5, None);
            dc.DrawLine(Vector2::new(cx - 0.5, cy + 2.2), Vector2::new(cx + 3.0, cy - 2.0), &*w, 1.5, None);
        }
        SettingsSection::AiPhoneMascot => {
            dc.DrawLine(Vector2::new(cx, cy - 5.4), Vector2::new(cx, cy + 5.4), &*w, 1.6, None);
            dc.DrawLine(Vector2::new(cx - 5.4, cy), Vector2::new(cx + 5.4, cy), &*w, 1.6, None);
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx + 3.5, cy - 3.5), radiusX: 1.3, radiusY: 1.3 }, &*w);
        }
        SettingsSection::ShortcutsDiagnostics => {
            dc.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: rect(cx - 5.2, cy - 4.4, cx + 5.2, cy + 4.4), radiusX: 1.8, radiusY: 1.8 },
                &*w,
                1.4,
                None,
            );
            dc.DrawLine(Vector2::new(cx - 2.8, cy), Vector2::new(cx - 0.8, cy), &*w, 1.4, None);
            dc.DrawLine(Vector2::new(cx + 0.8, cy + 1.8), Vector2::new(cx + 3.2, cy + 1.8), &*w, 1.4, None);
        }
    }
}
