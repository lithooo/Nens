use super::*;

pub(crate) fn compute_odometer_layout(txt: &str, right_x: f32) -> (f32, Vec<(char, f32, f32)>) {
    let mut cells: Vec<(char, f32)> = Vec::with_capacity(txt.chars().count());
    let mut total_w = 0.0f32;
    for ch in txt.chars() {
        let cw = match ch {
            ' ' => 4.6,
            '→' => 11.6,
            '·' => 7.4,
            '%' => 8.4,
            c if c.is_ascii_digit() || c == '.' => 7.2,
            _ => 7.0,
        };
        cells.push((ch, cw));
        total_w += cw;
    }
    let start_x = right_x - total_w;
    let mut cx = start_x;
    let mut spans = Vec::with_capacity(cells.len());
    for (ch, cw) in cells {
        let left = cx;
        let right = cx + cw;
        spans.push((ch, left, right));
        cx = right;
    }
    (start_x, spans)
}

unsafe fn draw_odometer_text(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    br: &ID2D1SolidColorBrush,
    txt: &str,
    right_x: f32,
    top_y: f32,
    bot_y: f32,
    col: D2D1_COLOR_F,
    digits: &mut Vec<(u8, Spring)>,
    prev_txt: &mut String,
) {
    if *prev_txt != txt {
        let old_chars: Vec<char> = prev_txt.chars().collect();
        let new_chars: Vec<char> = txt.chars().collect();
        digits.resize_with(new_chars.len(), || (b' ', Spring::from_freq_damping(0.0, 24.0, 0.78)));
        for (i, &nc) in new_chars.iter().enumerate() {
            let b = if nc.is_ascii() { nc as u8 } else { b'?' };
            if digits[i].0 != b && nc.is_ascii_digit() {
                let oc = old_chars.get(i).copied().unwrap_or('0');
                let dir = if oc.is_ascii_digit() && nc < oc { -1.0 } else { 1.0 };
                digits[i].1.snap(dir * 9.0);
                digits[i].1.target = 0.0;
            }
            digits[i].0 = b;
        }
        *prev_txt = txt.to_string();
    }

    let (start_x, spans) = compute_odometer_layout(txt, right_x);
    br.SetColor(&col);
    dc.PushAxisAlignedClip(
        &D2D_RECT_F {
            left: start_x - 3.0,
            top: top_y - 1.0,
            right: right_x + 2.0,
            bottom: bot_y + 1.0,
        },
        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    );
    for (i, &(ch, left, right)) in spans.iter().enumerate() {
        let dy = if ch.is_ascii_digit() {
            digits.get(i).map(|d| d.1.value).unwrap_or(0.0)
        } else {
            0.0
        };
        let mut s = [0u8; 4];
        let gs = ch.encode_utf8(&mut s);
        draw_text_brush(
            dc,
            fmt,
            gs,
            rect(left - 0.5, top_y + dy, right + 0.5, bot_y + dy),
            br,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        );
    }
    dc.PopAxisAlignedClip();
}

unsafe fn draw_progress_ring(
    dc: &ID2D1DeviceContext,
    br: &ID2D1SolidColorBrush,
    round_stroke: Option<&ID2D1StrokeStyle>,
    cx: f32,
    cy: f32,
    radius: f32,
    pct: f32,
    col: D2D1_COLOR_F,
) {
    br.SetColor(&rgba(255, 255, 255, 0.22));
    dc.DrawEllipse(
        &D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: radius, radiusY: radius },
        br,
        2.0,
        None,
    );
    let steps = 28usize;
    let active_steps = ((pct.clamp(0.02, 1.0)) * steps as f32).round() as usize;
    br.SetColor(&col);
    for s in 0..active_steps {
        let a0 = -std::f32::consts::FRAC_PI_2 + (s as f32 / steps as f32) * std::f32::consts::TAU;
        let a1 = -std::f32::consts::FRAC_PI_2 + ((s + 1) as f32 / steps as f32) * std::f32::consts::TAU;
        dc.DrawLine(
            Vector2 { X: cx + radius * a0.cos(), Y: cy + radius * a0.sin() },
            Vector2 { X: cx + radius * a1.cos(), Y: cy + radius * a1.sin() },
            br,
            2.2,
            round_stroke,
        );
    }
}

fn fit_rect_aspect(src_w: f32, src_h: f32, bounds: D2D_RECT_F) -> D2D_RECT_F {
    let bw = (bounds.right - bounds.left).max(16.0);
    let bh = (bounds.bottom - bounds.top).max(16.0);
    let sw = src_w.max(1.0);
    let sh = src_h.max(1.0);
    let s = (bw / sw).min(bh / sh);
    let dw = sw * s;
    let dh = sh * s;
    let l = bounds.left + (bw - dw) * 0.5;
    let t = bounds.top + (bh - dh) * 0.5;
    rect(l, t, l + dw, t + dh)
}

unsafe fn draw_oled_checkerboard(
    dc: &ID2D1DeviceContext,
    br: &ID2D1SolidColorBrush,
    bounds: D2D_RECT_F,
    fade: f32,
) {
    let tile = 14.0f32;
    let cols = ((bounds.right - bounds.left) / tile).ceil() as i32;
    let rows = ((bounds.bottom - bounds.top) / tile).ceil() as i32;
    br.SetColor(&rgba(18, 18, 22, fade));
    dc.FillRectangle(&bounds, br);
    br.SetColor(&rgba(28, 28, 34, fade));
    for ry in 0..rows {
        let start_col = (ry & 1) as i32;
        let mut rx = start_col;
        while rx < cols {
            let x0 = (bounds.left + rx as f32 * tile).min(bounds.right);
            let y0 = (bounds.top + ry as f32 * tile).min(bounds.bottom);
            let x1 = (x0 + tile).min(bounds.right);
            let y1 = (y0 + tile).min(bounds.bottom);
            dc.FillRectangle(&rect(x0, y0, x1, y1), br);
            rx += 2;
        }
    }
}

unsafe fn draw_tool_micro_icon(
    dc: &ID2D1DeviceContext,
    br: &ID2D1SolidColorBrush,
    ss: Option<&ID2D1StrokeStyle>,
    tool: TransformTool,
    cx: f32,
    cy: f32,
    col: D2D1_COLOR_F,
) {
    br.SetColor(&col);
    match tool {
        TransformTool::Compress | TransformTool::PdfCompress | TransformTool::VideoCompress | TransformTool::AudioCompress => {
            dc.DrawLine(Vector2 { X: cx - 5.0, Y: cy }, Vector2 { X: cx - 1.5, Y: cy }, br, 1.4, ss);
            dc.DrawLine(Vector2 { X: cx + 5.0, Y: cy }, Vector2 { X: cx + 1.5, Y: cy }, br, 1.4, ss);
            dc.DrawLine(Vector2 { X: cx, Y: cy - 4.5 }, Vector2 { X: cx, Y: cy + 4.5 }, br, 1.2, ss);
        }
        TransformTool::Rotate | TransformTool::PdfRotate => {
            dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: 4.2, radiusY: 4.2 }, br, 1.4, ss);
        }
        TransformTool::RemoveBg => {
            dc.DrawLine(Vector2 { X: cx, Y: cy - 4.5 }, Vector2 { X: cx, Y: cy + 4.5 }, br, 1.4, ss);
            dc.DrawLine(Vector2 { X: cx - 4.5, Y: cy }, Vector2 { X: cx + 4.5, Y: cy }, br, 1.4, ss);
        }
        TransformTool::VideoTrim | TransformTool::AudioTrim | TransformTool::PdfSplit => {
            dc.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: rect(cx - 4.5, cy - 3.5, cx + 4.5, cy + 3.5), radiusX: 1.5, radiusY: 1.5 },
                br,
                1.3,
                ss,
            );
            dc.DrawLine(Vector2 { X: cx, Y: cy - 4.5 }, Vector2 { X: cx, Y: cy + 4.5 }, br, 1.3, ss);
        }
        _ => {
            dc.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: rect(cx - 4.0, cy - 4.0, cx + 4.0, cy + 4.0), radiusX: 2.0, radiusY: 2.0 },
                br,
                1.4,
                ss,
            );
        }
    }
}

pub(super) unsafe fn render_studio(g: &mut StudioBridge) {
    let Some(r) = g.renderer.take() else { return };
    g.hits.clear();

    let dc = r.dc.clone();
    let w_dip = (r.w_px as f32 / r.dpi_scale).max(460.0);
    let h_dip = (r.h_px as f32 / r.dpi_scale).max(420.0);
    let pad = 16.0f32;
    let cw = w_dip - pad * 2.0;
    let sc = g.window_anim.scale(0.92);
    let fade = g.window_anim.alpha();
    let y_off = g.window_anim.y_offset(10.0);

    dc.BeginDraw();
    dc.SetTransform(&Matrix3x2::identity());
    dc.Clear(Some(&rgba(0, 0, 0, 1.0)));

    let win_tx = Matrix3x2::translation(-w_dip * 0.5, -h_dip * 0.5)
        * Matrix3x2::scale(sc, sc)
        * Matrix3x2::translation(w_dip * 0.5, h_dip * 0.5 + y_off);
    dc.SetTransform(&win_tx);

    // Pure OLED rim + subtle top specular rim-light
    let rim_col = if g.busy || g.ffmpeg_installing {
        rgba(99, 102, 241, 0.34 * fade)
    } else if g.status_kind == 1 {
        rgba(52, 211, 153, 0.34 * fade)
    } else if g.status_kind == 2 {
        rgba(244, 63, 94, 0.34 * fade)
    } else {
        rgba(255, 255, 255, 0.09 * fade)
    };
    r.br_rim.SetColor(&rim_col);
    if let Ok(rim) = create_squircle_rect_path(&r.d2d_factory, 0.75, 0.75, w_dip - 0.75, h_dip - 0.75, 24.0) {
        dc.DrawGeometry(&rim, &r.br_rim, 1.0, None);
    }
    r.br_rim.SetColor(&rgba(255, 255, 255, 0.10 * fade));
    dc.DrawLine(Vector2 { X: 26.0, Y: 1.0 }, Vector2 { X: w_dip - 26.0, Y: 1.0 }, &r.br_rim, 1.0, None);

    let cat = classify_files(&g.files);

    // Header (y: 10..50)
    let hdr_icon = rect(pad, 11.0, pad + 34.0, 45.0);
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, hdr_icon, 10.0, rgba(22, 24, 34, fade));
    draw_text_brush(&dc, &r.f_bold, "N", hdr_icon, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);

    let hdr_tx = pad + 44.0;
    r.br_text.SetColor(&rgba(255, 255, 255, 0.96 * fade));
    draw_text_brush(&dc, &r.f_h1, "Transform Studio", rect(hdr_tx, 8.0, hdr_tx + 170.0, 31.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
    let badge_r = rect(hdr_tx + 172.0, 10.0, hdr_tx + 272.0, 29.0);
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, badge_r, 9.0, rgba(24, 24, 30, fade));
    r.br_text.SetColor(&rgba(165, 180, 252, 0.94 * fade));
    draw_text_brush(&dc, &r.f_small, cat.label(), badge_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);

    let first_summary = if let Some(p) = g.files.first() {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("file");
        let total: u64 = g.files.iter().map(|f| fs::metadata(f).map(|m| m.len()).unwrap_or(0)).sum();
        let meta_extra = if let Some(ref pr) = g.probe_info {
            if pr.duration_secs > 0.1 {
                format!(" · {}×{} · {:.1}s", pr.width, pr.height, pr.duration_secs)
            } else if pr.page_count > 1 {
                format!(" · {} pages", pr.page_count)
            } else if pr.width > 0 && pr.height > 0 {
                format!(" · {}×{}", pr.width, pr.height)
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        if g.files.len() > 1 {
            format!("{} files · {}{meta_extra}", g.files.len(), format_human_size(total))
        } else {
            format!("{name} · {}{meta_extra}", format_human_size(total))
        }
    } else {
        "Drop files below to start".into()
    };
    r.br_text.SetColor(&rgba(161, 161, 175, 0.88 * fade));
    draw_text_brush(&dc, &r.f_small, &first_summary, rect(hdr_tx, 30.0, w_dip - 92.0, 48.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);

    let min_r = rect(w_dip - 76.0, 12.0, w_dip - 48.0, 36.0);
    let cls_r = rect(w_dip - 42.0, 12.0, w_dip - 14.0, 36.0);
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, min_r, 9.0, rgba(24, 24, 28, if hit(g.hover_pt, min_r) { 1.0 } else { 0.85 } * fade));
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, cls_r, 9.0, rgba(44, 20, 26, if hit(g.hover_pt, cls_r) { 1.0 } else { 0.85 } * fade));
    r.br_text.SetColor(&rgba(226, 232, 240, 0.92 * fade));
    draw_text_brush(&dc, &r.f_bold, "−", min_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    r.br_text.SetColor(&rgba(251, 113, 133, 0.96 * fade));
    draw_text_brush(&dc, &r.f_bold, "×", cls_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    g.hits.push(HitBox { r: min_r, act: StudioAct::MinimizeWin });
    g.hits.push(HitBox { r: cls_r, act: StudioAct::CloseWin });

    // Visible Batch Queue Strip (y: 54..90)
    let strip_y = 54.0f32;
    let strip_h = 36.0f32;
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, rect(pad, strip_y, w_dip - pad, strip_y + strip_h), 12.0, rgba(16, 16, 19, fade));
    let total_files = g.files.len();
    let add_r = rect(w_dip - pad - 70.0, strip_y + 5.0, w_dip - pad - 6.0, strip_y + strip_h - 5.0);
    let queue_badge_w = if total_files > 0 { 72.0 } else { 0.0 };
    let chips_limit_x = add_r.left - queue_badge_w - 6.0;
    if total_files > 0 {
        let q_r = rect(add_r.left - queue_badge_w, strip_y + 5.0, add_r.left - 5.0, strip_y + strip_h - 5.0);
        let done_cnt = g.batch_items.iter().filter(|b| b.status == BatchItemStatus::Done).count();
        let q_lbl = if g.busy {
            format!("{}/{}", g.batch_current.max(1), g.batch_total.max(total_files))
        } else if done_cnt > 0 {
            format!("{done_cnt}/{total_files} ✓")
        } else {
            format!("0/{total_files}")
        };
        let q_bg = if g.busy {
            rgba(44, 48, 88, 0.95 * fade)
        } else if done_cnt == total_files && total_files > 0 {
            rgba(16, 52, 40, 0.95 * fade)
        } else {
            rgba(26, 26, 32, 0.95 * fade)
        };
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, q_r, 8.0, q_bg);
        r.br_text.SetColor(&rgba(226, 232, 240, 0.95 * fade));
        draw_text_brush(&dc, &r.f_mono, &q_lbl, q_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    }

    let max_chips = 4usize;
    let win_start = if total_files > max_chips && g.busy && g.batch_current > 2 {
        (g.batch_current - 2).min(total_files.saturating_sub(max_chips))
    } else {
        0
    };
    let mut fx = pad + 6.0;
    for (idx, item) in g.batch_items.iter().enumerate().skip(win_start).take(max_chips) {
        let chip_w = 132.0f32;
        if fx + chip_w > chips_limit_x {
            break;
        }
        let chip_r = rect(fx, strip_y + 5.0, fx + chip_w, strip_y + strip_h - 5.0);
        let hov = hit(g.hover_pt, chip_r);
        let status = item.status;
        let (badge_bg, badge_fg, badge_txt) = match status {
            BatchItemStatus::Queued => (rgba(36, 36, 44, fade), rgba(161, 161, 175, 0.92 * fade), "Q"),
            BatchItemStatus::Processing => (rgba(99, 102, 241, fade), rgba(255, 255, 255, fade), "⋯"),
            BatchItemStatus::Done => (rgba(16, 110, 74, fade), rgba(167, 243, 208, fade), "✓"),
            BatchItemStatus::Failed => (rgba(120, 28, 44, fade), rgba(254, 202, 202, fade), "!"),
            BatchItemStatus::Cancelled => (rgba(110, 72, 20, fade), rgba(253, 230, 138, fade), "×"),
        };
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, chip_r, 8.0, rgba(28, 28, 34, if hov && !g.busy { 1.0 } else { 0.86 } * fade));
        let st_r = rect(fx + 4.0, strip_y + 8.0, fx + 24.0, strip_y + strip_h - 8.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, st_r, 6.0, badge_bg);
        r.br_text.SetColor(&badge_fg);
        draw_text_brush(&dc, &r.f_mono, badge_txt, st_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        let nm = item.name.as_str();
        r.br_text.SetColor(&rgba(235, 235, 245, 0.90 * fade));
        let txt_r = if !g.busy && idx > 0 { chip_w - 20.0 } else { chip_w - 6.0 };
        draw_text_brush(&dc, &r.f_small, nm, rect(fx + 28.0, strip_y + 5.0, fx + txt_r, strip_y + strip_h - 5.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        if !g.busy {
            if idx > 0 {
                let sw_r = rect(fx + chip_w - 20.0, strip_y + 6.0, fx + chip_w - 3.0, strip_y + strip_h - 6.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, sw_r, 5.0, rgba(55, 55, 68, 0.92 * fade));
                r.br_text.SetColor(&rgba(165, 180, 252, 0.95 * fade));
                draw_text_brush(&dc, &r.f_small, "‹", sw_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                g.hits.push(HitBox { r: sw_r, act: StudioAct::BatchSwapLeft(idx) });
            }
            let rm_r = rect(fx, strip_y + 5.0, fx + if idx > 0 { chip_w - 22.0 } else { chip_w }, strip_y + strip_h - 5.0);
            g.hits.push(HitBox { r: rm_r, act: StudioAct::RemoveFile(idx) });
        }
        fx += chip_w + 5.0;
    }
    let add_hov = hit(g.hover_pt, add_r);
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, add_r, 8.0, rgba(32, 32, 40, if add_hov { 1.0 } else { 0.85 } * fade));
    r.br_text.SetColor(&rgba(165, 180, 252, 0.96 * fade));
    draw_text_brush(&dc, &r.f_bold, "+ Add", add_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    g.hits.push(HitBox { r: add_r, act: StudioAct::AddFiles });

    // Compact Tool Pills Strip (5 per row max, sliding spring active pill)
    let tools = TransformTool::for_category(cat);
    let shown_tools: Vec<TransformTool> = tools.iter().copied().take(9).collect();
    let per_row = 5usize;
    let tool_gap = 7.0f32;
    let pills_y = strip_y + strip_h + 9.0;
    let pill_h = 28.0f32;
    let row_cnt = ((shown_tools.len() + per_row - 1) / per_row).max(1);
    let pill_w = (cw - tool_gap * (per_row as f32 - 1.0)) / per_row as f32;

    if let Some((sel_idx, _)) = shown_tools.iter().enumerate().find(|(_, t)| **t == g.opts.tool) {
        let col = (sel_idx % per_row) as f32;
        let row = (sel_idx / per_row) as f32;
        g.tool_hl_x.target = pad + col * (pill_w + tool_gap);
        g.tool_hl_y.target = pills_y + row * (pill_h + 6.0);
        g.tool_hl_w.target = pill_w;
        g.tool_hl_h.target = pill_h;
    }

    for (idx, _) in shown_tools.iter().enumerate() {
        let col = (idx % per_row) as f32;
        let row = (idx / per_row) as f32;
        let tr = rect(
            pad + col * (pill_w + tool_gap),
            pills_y + row * (pill_h + 6.0),
            pad + col * (pill_w + tool_gap) + pill_w,
            pills_y + row * (pill_h + 6.0) + pill_h,
        );
        let hov = hit(g.hover_pt, tr);
        g.tile_hover[idx].target = if hov { 1.0 } else { 0.0 };
        let hv = g.tile_hover[idx].value.clamp(0.0, 1.1);
        let bg = rgba((16.0 + 12.0 * hv) as u8, (16.0 + 12.0 * hv) as u8, (20.0 + 14.0 * hv) as u8, fade);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, tr, 10.0, bg);
    }

    let hl_r = rect(
        g.tool_hl_x.value,
        g.tool_hl_y.value,
        g.tool_hl_x.value + g.tool_hl_w.value,
        g.tool_hl_y.value + g.tool_hl_h.value,
    );
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, hl_r, 10.0, rgba(99, 102, 241, 0.92 * fade));

    for (idx, &tool) in shown_tools.iter().enumerate() {
        let col = (idx % per_row) as f32;
        let row = (idx / per_row) as f32;
        let tr = rect(
            pad + col * (pill_w + tool_gap),
            pills_y + row * (pill_h + 6.0),
            pad + col * (pill_w + tool_gap) + pill_w,
            pills_y + row * (pill_h + 6.0) + pill_h,
        );
        let active = g.opts.tool == tool;
        let fg = if active { rgba(255, 255, 255, fade) } else { rgba(212, 214, 224, 0.90 * fade) };
        draw_tool_micro_icon(&dc, &r.br_text, r.round_stroke.as_ref(), tool, tr.left + 15.0, (tr.top + tr.bottom) * 0.5, fg);
        r.br_text.SetColor(&fg);
        draw_text_brush(&dc, &r.f_small, tool.label(), rect(tr.left + 26.0, tr.top, tr.right - 6.0, tr.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        g.hits.push(HitBox { r: tr, act: StudioAct::SelectTool(tool) });
    }

    // Split Workspace (Left: Large Before/After Live Preview, Right: Controls & Readout)
    let split_top = pills_y + (row_cnt as f32) * (pill_h + 6.0) + 6.0;
    let footer_top = (h_dip - 90.0).max(split_top + 220.0);
    let split_bot = footer_top - 10.0;
    let left_w = (cw * 0.54).round();
    let prev_pane = rect(pad, split_top, pad + left_w, split_bot);
    let ctrl_pane = rect(prev_pane.right + 12.0, split_top, w_dip - pad, split_bot);

    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, prev_pane, 16.0, rgba(12, 12, 15, fade));
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, ctrl_pane, 16.0, rgba(18, 18, 21, fade));

    // --- LEFT PANE: Live Preview Canvas ---
    let inner_pad = 12.0f32;
    let footer_h = if cat == FileCategory::Video { 42.0 } else if cat == FileCategory::Image { 30.0 } else { 22.0 };
    let canvas_r = rect(
        prev_pane.left + inner_pad,
        prev_pane.top + inner_pad,
        prev_pane.right - inner_pad,
        prev_pane.bottom - footer_h - 6.0,
    );

    if g.preview_loading {
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, canvas_r, 12.0, rgba(18, 18, 24, fade));
        let sweep_x = canvas_r.left - 80.0 + ((canvas_r.right - canvas_r.left) + 160.0) * g.shimmer_phase;
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(255, 255, 255, 0.0) },
            D2D1_GRADIENT_STOP { position: 0.5, color: rgba(255, 255, 255, 0.09 * fade) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(255, 255, 255, 0.0) },
        ];
        if let Ok(col) = ID2D1RenderTarget::CreateGradientStopCollection(&dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let lprops = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: sweep_x - 70.0, Y: canvas_r.top },
                endPoint: Vector2 { X: sweep_x + 70.0, Y: canvas_r.bottom },
            };
            if let Ok(shimmer_br) = dc.CreateLinearGradientBrush(&lprops, None, &col) {
                if let Ok(p) = create_squircle_rect_path(&r.d2d_factory, canvas_r.left, canvas_r.top, canvas_r.right, canvas_r.bottom, 12.0) {
                    dc.FillGeometry(&p, &shimmer_br, None);
                }
            }
        }
        r.br_text.SetColor(&rgba(165, 180, 252, 0.85 * fade));
        draw_text_brush(&dc, &r.f_small, "Loading live preview...", canvas_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    } else if g.files.is_empty() {
        r.br_text.SetColor(&rgba(148, 163, 184, 0.78 * fade));
        draw_text_brush(&dc, &r.f_small, "Drop images, videos, PDFs, or audio here", canvas_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    } else {
        match cat {
            FileCategory::Image => {
                let (iw, ih) = g
                    .probe_info
                    .as_ref()
                    .filter(|p| p.width > 0 && p.height > 0)
                    .map(|p| (p.width as f32, p.height as f32))
                    .unwrap_or((16.0, 9.0));
                let draw_r = fit_rect_aspect(iw, ih, canvas_r);
                let show_compare = matches!(
                    g.opts.tool,
                    TransformTool::Compress | TransformTool::Convert | TransformTool::Resize
                );
                if g.opts.tool == TransformTool::RemoveBg && !g.hold_original {
                    draw_oled_checkerboard(&dc, &r.br_fill, draw_r, fade);
                }
                if g.hold_original {
                    if let Some(ref obmp) = r.orig_bmp {
                        dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                    }
                } else if show_compare {
                    if let (Some(ref obmp), Some(ref abmp)) = (&r.orig_bmp, &r.after_bmp) {
                        let split_x = draw_r.left + (draw_r.right - draw_r.left) * g.split_ratio.clamp(0.05, 0.95);
                        dc.PushAxisAlignedClip(&rect(draw_r.left, draw_r.top, split_x, draw_r.bottom), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                        dc.PopAxisAlignedClip();

                        dc.PushAxisAlignedClip(&rect(split_x, draw_r.top, draw_r.right, draw_r.bottom), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        dc.DrawBitmap(abmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                        dc.PopAxisAlignedClip();

                        r.br_rim.SetColor(&rgba(255, 255, 255, 0.85 * fade));
                        dc.DrawLine(Vector2 { X: split_x, Y: draw_r.top }, Vector2 { X: split_x, Y: draw_r.bottom }, &r.br_rim, 1.5, None);
                        let knob_y = (draw_r.top + draw_r.bottom) * 0.5;
                        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, rect(split_x - 11.0, knob_y - 11.0, split_x + 11.0, knob_y + 11.0), 11.0, rgba(24, 24, 30, 0.95 * fade));
                        r.br_text.SetColor(&rgba(255, 255, 255, 0.95 * fade));
                        draw_text_brush(&dc, &r.f_small, "⇄", rect(split_x - 11.0, knob_y - 11.0, split_x + 11.0, knob_y + 11.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                        g.hits.push(HitBox { r: draw_r, act: StudioAct::DragControlStart(DragControl::SplitSlider(draw_r)) });
                    } else if let Some(ref obmp) = r.orig_bmp {
                        dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                    }
                } else if let Some(ref abmp) = r.after_bmp {
                    dc.DrawBitmap(abmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                } else if let Some(ref obmp) = r.orig_bmp {
                    dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                }

                // Bottom preview bar: Before/After labels + Hold Original toggle
                let pb_y = prev_pane.bottom - 28.0;
                r.br_text.SetColor(&rgba(161, 161, 175, 0.85 * fade));
                let mode_lbl = if g.hold_original {
                    "Showing: Original"
                } else if show_compare {
                    "Drag split bar · Before / After"
                } else {
                    "Live Tool Preview"
                };
                draw_text_brush(&dc, &r.f_small, mode_lbl, rect(prev_pane.left + 12.0, pb_y, prev_pane.right - 110.0, pb_y + 22.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                let hold_r = rect(prev_pane.right - 104.0, pb_y, prev_pane.right - 10.0, pb_y + 22.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, hold_r, 7.0, if g.hold_original { rgba(99, 102, 241, 0.88 * fade) } else { rgba(28, 28, 34, fade) });
                r.br_text.SetColor(&rgba(244, 244, 248, 0.95 * fade));
                draw_text_brush(&dc, &r.f_small, if g.hold_original { "Viewing Orig" } else { "View Orig" }, hold_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                g.hits.push(HitBox { r: hold_r, act: StudioAct::ToggleHoldOriginal });
            }
            FileCategory::Video => {
                let (vw, vh) = g
                    .probe_info
                    .as_ref()
                    .filter(|p| p.width > 0 && p.height > 0)
                    .map(|p| (p.width as f32, p.height as f32))
                    .unwrap_or((16.0, 9.0));
                let draw_r = fit_rect_aspect(vw, vh, canvas_r);
                if let Some(ref obmp) = r.orig_bmp {
                    dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                } else {
                    r.br_text.SetColor(&rgba(148, 163, 184, 0.85 * fade));
                    draw_text_brush(&dc, &r.f_small, "Video ready", canvas_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                if let Some(ref pr) = g.probe_info {
                    let badge = rect(canvas_r.left + 6.0, canvas_r.top + 6.0, canvas_r.left + 178.0, canvas_r.top + 26.0);
                    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, badge, 7.0, rgba(0, 0, 0, 0.72 * fade));
                    r.br_text.SetColor(&rgba(226, 232, 240, 0.95 * fade));
                    draw_text_brush(&dc, &r.f_mono, &format!("{}×{} {:.0}fps", pr.width, pr.height, pr.fps), badge, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                    if g.opts.tool == TransformTool::VideoMute {
                        let mb = rect(canvas_r.right - 68.0, canvas_r.top + 6.0, canvas_r.right - 6.0, canvas_r.top + 26.0);
                        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, mb, 7.0, rgba(54, 20, 28, 0.88 * fade));
                        r.br_text.SetColor(&rgba(253, 164, 175, 0.96 * fade));
                        draw_text_brush(&dc, &r.f_small, "Muted", mb, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                    }
                }
                // Interactive Timeline Trim Scrubber
                let dur = g.probe_info.as_ref().map(|p| p.duration_secs).unwrap_or(15.0).max(2.0);
                let scrub_track = rect(prev_pane.left + 14.0, prev_pane.bottom - 24.0, prev_pane.right - 14.0, prev_pane.bottom - 16.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, scrub_track, 4.0, rgba(32, 32, 40, fade));
                let s_frac = (g.opts.trim_start_sec as f64 / dur).clamp(0.0, 0.96) as f32;
                let e_frac = (g.opts.trim_end_sec as f64 / dur).clamp((s_frac + 0.04) as f64, 1.0) as f32;
                let tw = scrub_track.right - scrub_track.left;
                let sx = scrub_track.left + tw * s_frac;
                let ex = scrub_track.left + tw * e_frac;
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, rect(sx, scrub_track.top, ex, scrub_track.bottom), 4.0, rgba(99, 102, 241, 0.85 * fade));
                let sh_r = rect(sx - 7.0, scrub_track.top - 4.0, sx + 7.0, scrub_track.bottom + 4.0);
                let eh_r = rect(ex - 7.0, scrub_track.top - 4.0, ex + 7.0, scrub_track.bottom + 4.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, sh_r, 6.0, rgba(165, 180, 252, fade));
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, eh_r, 6.0, rgba(110, 231, 183, fade));
                g.hits.push(HitBox { r: sh_r, act: StudioAct::DragControlStart(DragControl::TrimStart(scrub_track)) });
                g.hits.push(HitBox { r: eh_r, act: StudioAct::DragControlStart(DragControl::TrimEnd(scrub_track)) });

                r.br_text.SetColor(&rgba(161, 161, 175, 0.88 * fade));
                draw_text_brush(
                    &dc,
                    &r.f_mono,
                    &format!("Trim {}s → {}s / {:.1}s", g.opts.trim_start_sec, g.opts.trim_end_sec, dur),
                    rect(prev_pane.left + 14.0, prev_pane.bottom - 42.0, prev_pane.right - 14.0, prev_pane.bottom - 26.0),
                    &r.br_text,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                );
            }
            FileCategory::Pdf => {
                let (pw, ph) = g
                    .probe_info
                    .as_ref()
                    .filter(|p| p.width > 0 && p.height > 0)
                    .map(|p| (p.width as f32, p.height as f32))
                    .unwrap_or((8.5, 11.0));
                let draw_r = fit_rect_aspect(pw, ph, canvas_r);
                if let Some(ref obmp) = r.orig_bmp {
                    dc.DrawBitmap(obmp, Some(&draw_r), 0.98 * fade, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                } else {
                    r.br_text.SetColor(&rgba(148, 163, 184, 0.85 * fade));
                    draw_text_brush(&dc, &r.f_small, "PDF Document ready", canvas_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                let pc = g.probe_info.as_ref().map(|p| p.page_count.max(1)).unwrap_or(1);
                r.br_text.SetColor(&rgba(165, 180, 252, 0.92 * fade));
                draw_text_brush(&dc, &r.f_small, &format!("Page 1 of {pc}"), rect(prev_pane.left + 12.0, prev_pane.bottom - 24.0, prev_pane.right - 12.0, prev_pane.bottom - 4.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            }
            _ => {
                let ext = g.files.first().and_then(|p| p.extension()).and_then(|e| e.to_str()).unwrap_or("FILE").to_ascii_uppercase();
                let emblem = rect((canvas_r.left + canvas_r.right) * 0.5 - 40.0, (canvas_r.top + canvas_r.bottom) * 0.5 - 32.0, (canvas_r.left + canvas_r.right) * 0.5 + 40.0, (canvas_r.top + canvas_r.bottom) * 0.5 + 32.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, emblem, 16.0, rgba(28, 30, 44, fade));
                r.br_text.SetColor(&rgba(165, 180, 252, 0.95 * fade));
                draw_text_brush(&dc, &r.f_h1, &ext, emblem, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                r.br_text.SetColor(&rgba(161, 161, 175, 0.88 * fade));
                draw_text_brush(&dc, &r.f_small, "Local private processing", rect(prev_pane.left + 12.0, prev_pane.bottom - 24.0, prev_pane.right - 12.0, prev_pane.bottom - 4.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            }
        }
    }

    // --- RIGHT PANE: Strictly Context-Aware Controls + Save To + Odometer ---
    let vis = settings_visibility_for_tool(g.opts.tool);
    let c_fade = fade * g.ctrl_fade.value.clamp(0.0, 1.0);
    let slide_dy = g.ctrl_slide_y.value.clamp(-12.0, 12.0);
    let rx0 = ctrl_pane.left + 14.0;
    let rx1 = ctrl_pane.right - 14.0;
    let odo_y = ctrl_pane.bottom - 34.0;

    dc.PushAxisAlignedClip(
        &ctrl_pane,
        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    );
    let mut cy = ctrl_pane.top + 13.0 + slide_dy;

    r.br_text.SetColor(&rgba(186, 198, 255, 0.96 * c_fade));
    draw_text_brush(
        &dc,
        &r.f_bold,
        &format!("{} Settings", g.opts.tool.label()),
        rect(rx0, cy, rx1 - 74.0, cy + 20.0),
        &r.br_text,
        DWRITE_TEXT_ALIGNMENT_LEADING,
    );
    let local_pill = rect(rx1 - 68.0, cy + 1.0, rx1, cy + 19.0);
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, local_pill, 7.0, rgba(26, 26, 30, c_fade));
    r.br_text.SetColor(&rgba(165, 180, 252, 0.88 * c_fade));
    draw_text_brush(&dc, &r.f_small, "Local", local_pill, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
    cy += 28.0;

    let chip_bg = |hovered: bool| -> D2D1_COLOR_F {
        if hovered {
            rgba(38, 38, 46, c_fade)
        } else {
            rgba(26, 26, 30, c_fade)
        }
    };

    if vis.show_quality {
        r.br_text.SetColor(&rgba(203, 213, 225, 0.92 * c_fade));
        draw_text_brush(&dc, &r.f_small, "Quality", rect(rx0, cy, rx0 + 64.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        let m_r = rect(rx0 + 68.0, cy, rx0 + 100.0, cy + 28.0);
        let p_r = rect(rx1 - 32.0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, m_r, 8.0, chip_bg(hit(g.hover_pt, m_r)));
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, p_r, 8.0, chip_bg(hit(g.hover_pt, p_r)));
        r.br_text.SetColor(&rgba(248, 250, 252, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_bold, "−", m_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_mono, &format!("{}%", g.opts.quality), rect(rx0 + 104.0, cy, rx1 - 36.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "+", p_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustQuality(-8) });
        g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustQuality(8) });
        cy += 36.0;
    } else if vis.show_resize_scale {
        r.br_text.SetColor(&rgba(203, 213, 225, 0.92 * c_fade));
        draw_text_brush(&dc, &r.f_small, "Scale", rect(rx0, cy, rx0 + 64.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        let m_r = rect(rx0 + 68.0, cy, rx0 + 100.0, cy + 28.0);
        let p_r = rect(rx1 - 32.0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, m_r, 8.0, chip_bg(hit(g.hover_pt, m_r)));
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, p_r, 8.0, chip_bg(hit(g.hover_pt, p_r)));
        r.br_text.SetColor(&rgba(248, 250, 252, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_bold, "−", m_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_mono, &format!("{}%", g.opts.resize_pct), rect(rx0 + 104.0, cy, rx1 - 36.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "+", p_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustResizePct(-10) });
        g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustResizePct(10) });
        cy += 36.0;
    } else if vis.show_rotate_ops {
        let bw = ((rx1 - rx0) - 18.0) / 4.0;
        let mut x = rx0;
        for op in RotateOp::ALL {
            let b = rect(x, cy, x + bw, cy + 28.0);
            let active = g.opts.rotate_op == op;
            let bg = if active {
                rgba(99, 102, 241, 0.92 * c_fade)
            } else {
                chip_bg(hit(g.hover_pt, b))
            };
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, bg);
            r.br_text.SetColor(&rgba(255, 255, 255, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_small, op.label(), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: b, act: StudioAct::SelectRotate(op) });
            x += bw + 6.0;
        }
        cy += 36.0;
    } else if vis.show_bg_tolerance {
        r.br_text.SetColor(&rgba(203, 213, 225, 0.92 * c_fade));
        draw_text_brush(&dc, &r.f_small, "Tolerance", rect(rx0, cy, rx0 + 68.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        let m_r = rect(rx0 + 72.0, cy, rx0 + 104.0, cy + 28.0);
        let p_r = rect(rx1 - 32.0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, m_r, 8.0, chip_bg(hit(g.hover_pt, m_r)));
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, p_r, 8.0, chip_bg(hit(g.hover_pt, p_r)));
        r.br_text.SetColor(&rgba(248, 250, 252, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_bold, "−", m_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_mono, &format!("{}", g.opts.bg_tolerance), rect(rx0 + 108.0, cy, rx1 - 36.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "+", p_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustBgTolerance(-6) });
        g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustBgTolerance(6) });
        cy += 34.0;
        r.br_text.SetColor(&rgba(161, 168, 186, 0.88 * c_fade));
        draw_text_brush(&dc, &r.f_small, tool_context_summary(g.opts.tool), rect(rx0, cy, rx1, cy + 20.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        cy += 28.0;
    } else if vis.show_rename_prefix {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Prefix: '{}'  (click to cycle)", g.opts.rename_prefix), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::CycleRenamePrefix });
        cy += 36.0;
    } else if vis.show_pdf_page_range {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Page Range: {}", g.opts.page_range), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::CyclePageRange });
        cy += 36.0;
    } else if vis.show_pdf_rotate_deg {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Rotate: {}° CW", g.opts.pdf_rotate_deg), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::CyclePdfRotateDeg });
        cy += 36.0;
    } else if vis.show_pdf_img_format {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Page Output: {}", g.opts.pdf_img_format.label()), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::TogglePdfImgFormat });
        cy += 36.0;
    }

    // PDF Page Reorder & Single-Page Removal strip (for multi-page / merged PDFs)
    if matches!(
        g.opts.tool,
        TransformTool::PdfMerge | TransformTool::PdfCompress | TransformTool::PdfRotate | TransformTool::PdfSplit
    ) {
        let pc = g.probe_info.as_ref().map(|p| p.page_count.max(1) as usize).unwrap_or_else(|| g.files.len().max(1));
        if pc > 1 || g.files.len() > 1 {
            let pages: Vec<usize> = if g.opts.pdf_page_order.is_empty() {
                (1..=pc.max(g.files.len())).collect()
            } else {
                g.opts.pdf_page_order.clone()
            };
            let hdr_r = rect(rx0, cy, rx1 - 46.0, cy + 16.0);
            r.br_text.SetColor(&rgba(161, 161, 175, 0.88 * c_fade));
            draw_text_brush(&dc, &r.f_small, &format!("Pages Order ({}):", pages.len()), hdr_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
            if !g.opts.pdf_page_order.is_empty() {
                let rst_r = rect(rx1 - 44.0, cy, rx1, cy + 16.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, rst_r, 5.0, chip_bg(hit(g.hover_pt, rst_r)));
                r.br_text.SetColor(&rgba(165, 180, 252, 0.94 * c_fade));
                draw_text_brush(&dc, &r.f_small, "Reset", rst_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                g.hits.push(HitBox { r: rst_r, act: StudioAct::PdfOrderReset });
            }
            cy += 19.0;
            let mut px = rx0;
            for (pos, pno) in pages.iter().copied().enumerate().take(4) {
                let cw = 68.0f32;
                if px + cw > rx1 {
                    break;
                }
                let pr = rect(px, cy, px + cw, cy + 24.0);
                fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, pr, 7.0, rgba(28, 28, 36, 0.94 * c_fade));
                let l_r = rect(px + 1.0, cy + 2.0, px + 16.0, cy + 22.0);
                let mid_r = rect(px + 16.0, cy + 2.0, px + 38.0, cy + 22.0);
                let r_r = rect(px + 38.0, cy + 2.0, px + 53.0, cy + 22.0);
                let x_r = rect(px + 53.0, cy + 2.0, px + 67.0, cy + 22.0);
                r.br_text.SetColor(&rgba(165, 180, 252, 0.92 * c_fade));
                draw_text_brush(&dc, &r.f_small, "‹", l_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
                draw_text_brush(&dc, &r.f_small, &format!("P{pno}"), mid_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                r.br_text.SetColor(&rgba(165, 180, 252, 0.92 * c_fade));
                draw_text_brush(&dc, &r.f_small, "›", r_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                r.br_text.SetColor(&rgba(251, 113, 133, 0.92 * c_fade));
                draw_text_brush(&dc, &r.f_small, "×", x_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                g.hits.push(HitBox { r: l_r, act: StudioAct::PdfOrderMoveLeft(pos) });
                g.hits.push(HitBox { r: r_r, act: StudioAct::PdfOrderMoveRight(pos) });
                g.hits.push(HitBox { r: x_r, act: StudioAct::PdfOrderRemove(pos) });
                px += cw + 4.0;
            }
            cy += 29.0;
        }
    }
    if vis.show_trim_range {
        let half = ((rx1 - rx0) - 8.0) * 0.5;
        let s_m = rect(rx0, cy, rx0 + 24.0, cy + 28.0);
        let s_p = rect(rx0 + half - 24.0, cy, rx0 + half, cy + 28.0);
        let e_x0 = rx0 + half + 8.0;
        let e_m = rect(e_x0, cy, e_x0 + 24.0, cy + 28.0);
        let e_p = rect(rx1 - 24.0, cy, rx1, cy + 28.0);
        for &b in &[s_m, s_p, e_m, e_p] {
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 7.0, chip_bg(hit(g.hover_pt, b)));
        }
        r.br_text.SetColor(&rgba(248, 250, 252, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_bold, "−", s_m, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_mono, &format!("Start {}s", g.opts.trim_start_sec), rect(s_m.right + 2.0, cy, s_p.left - 2.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "+", s_p, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "−", e_m, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_mono, &format!("End {}s", g.opts.trim_end_sec), rect(e_m.right + 2.0, cy, e_p.left - 2.0, cy + 28.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        draw_text_brush(&dc, &r.f_bold, "+", e_p, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: s_m, act: StudioAct::AdjustTrimStart(-2) });
        g.hits.push(HitBox { r: s_p, act: StudioAct::AdjustTrimStart(2) });
        g.hits.push(HitBox { r: e_m, act: StudioAct::AdjustTrimEnd(-2) });
        g.hits.push(HitBox { r: e_p, act: StudioAct::AdjustTrimEnd(2) });
        cy += 34.0;
        r.br_text.SetColor(&rgba(161, 168, 186, 0.88 * c_fade));
        draw_text_brush(&dc, &r.f_small, tool_context_summary(g.opts.tool), rect(rx0, cy, rx1, cy + 20.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
        cy += 28.0;
    } else if !vis.show_video_format && !vis.show_video_resolution && !vis.show_audio_format && !vis.show_audio_bitrate {
        let info_r = rect(rx0, cy, rx1, cy + 32.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, info_r, 9.0, rgba(24, 24, 28, c_fade));
        r.br_text.SetColor(&rgba(186, 196, 214, 0.92 * c_fade));
        draw_text_brush(
            &dc,
            &r.f_small,
            tool_context_summary(g.opts.tool),
            rect(info_r.left + 10.0, info_r.top, info_r.right - 10.0, info_r.bottom),
            &r.br_text,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        );
        cy += 40.0;
    }

    if vis.show_image_formats {
        let fw = ((rx1 - rx0) - 20.0) / 5.0;
        let mut x = rx0;
        for fmt in ConvertFormat::ALL.iter().take(5) {
            let fr = rect(x, cy, x + fw, cy + 26.0);
            let active = g.opts.format == *fmt;
            let bg = if active {
                rgba(99, 102, 241, 0.90 * c_fade)
            } else {
                chip_bg(hit(g.hover_pt, fr))
            };
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, fr, 7.0, bg);
            r.br_text.SetColor(&rgba(255, 255, 255, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_small, fmt.label(), fr, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: fr, act: StudioAct::SelectFormat(*fmt) });
            x += fw + 5.0;
        }
        cy += 33.0;
    }

    if vis.show_target_size {
        let presets = [
            ("Off", TargetSizePreset::Off),
            ("<8MB", TargetSizePreset::Under8Mb),
            ("<25MB", TargetSizePreset::Under25Mb),
            ("Custom", TargetSizePreset::CustomMb(g.custom_target_mb)),
        ];
        let tw = ((rx1 - rx0) - 15.0) / 4.0;
        let mut tx = rx0;
        for (lbl, preset) in presets {
            let tr = rect(tx, cy, tx + tw, cy + 26.0);
            let active = matches!(
                (g.target_size_preset, preset),
                (TargetSizePreset::Off, TargetSizePreset::Off)
                    | (TargetSizePreset::Under8Mb, TargetSizePreset::Under8Mb)
                    | (TargetSizePreset::Under25Mb, TargetSizePreset::Under25Mb)
                    | (TargetSizePreset::CustomMb(_), TargetSizePreset::CustomMb(_))
            );
            let bg = if active {
                rgba(99, 102, 241, 0.90 * c_fade)
            } else {
                chip_bg(hit(g.hover_pt, tr))
            };
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, tr, 7.0, bg);
            r.br_text.SetColor(&rgba(255, 255, 255, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_small, lbl, tr, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: tr, act: StudioAct::SetTargetSize(preset) });
            tx += tw + 5.0;
        }
        cy += 32.0;

        if matches!(g.target_size_preset, TargetSizePreset::CustomMb(_)) && cy + 28.0 < odo_y - 36.0 {
            r.br_text.SetColor(&rgba(203, 213, 225, 0.92 * c_fade));
            draw_text_brush(&dc, &r.f_small, "Max Size", rect(rx0, cy, rx0 + 64.0, cy + 26.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
            let m_r = rect(rx0 + 68.0, cy, rx0 + 100.0, cy + 26.0);
            let p_r = rect(rx1 - 32.0, cy, rx1, cy + 26.0);
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, m_r, 8.0, chip_bg(hit(g.hover_pt, m_r)));
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, p_r, 8.0, chip_bg(hit(g.hover_pt, p_r)));
            r.br_text.SetColor(&rgba(248, 250, 252, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_bold, "−", m_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text_brush(&dc, &r.f_mono, &format!("{:.1} MB", g.custom_target_mb), rect(rx0 + 104.0, cy, rx1 - 36.0, cy + 26.0), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            draw_text_brush(&dc, &r.f_bold, "+", p_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: m_r, act: StudioAct::AdjustCustomTargetMb(-1.0) });
            g.hits.push(HitBox { r: p_r, act: StudioAct::AdjustCustomTargetMb(1.0) });
            cy += 32.0;
        }
    }

    if vis.show_video_format {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Output Format: {}", g.opts.video_format.label()), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::ToggleVideoFormat });
        cy += 36.0;
    }

    if vis.show_video_resolution {
        let b = rect(rx0, cy, rx1, cy + 28.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, b, 8.0, chip_bg(hit(g.hover_pt, b)));
        r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, &format!("Target Resolution: {}", g.opts.video_res.label()), b, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: b, act: StudioAct::CycleVideoRes });
        cy += 36.0;
    }

    if vis.show_audio_format || vis.show_audio_bitrate {
        if vis.show_audio_format && vis.show_audio_bitrate {
            let hw = ((rx1 - rx0) - 6.0) * 0.5;
            let af_r = rect(rx0, cy, rx0 + hw, cy + 28.0);
            let br_r = rect(af_r.right + 6.0, cy, rx1, cy + 28.0);
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, af_r, 8.0, chip_bg(hit(g.hover_pt, af_r)));
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, br_r, 8.0, chip_bg(hit(g.hover_pt, br_r)));
            r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_small, &format!("Format: {}", g.opts.audio_format.label()), af_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            let br_lbl = if g.opts.audio_format == AudioTargetFormat::Wav {
                "PCM Lossless".to_string()
            } else {
                format!("{} kbps", g.opts.audio_bitrate_kbps)
            };
            draw_text_brush(&dc, &r.f_small, &br_lbl, br_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: af_r, act: StudioAct::ToggleAudioFormat });
            if g.opts.audio_format != AudioTargetFormat::Wav {
                g.hits.push(HitBox { r: br_r, act: StudioAct::CycleAudioBitrate });
            }
        } else if vis.show_audio_bitrate {
            let br_r = rect(rx0, cy, rx1, cy + 28.0);
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, br_r, 8.0, chip_bg(hit(g.hover_pt, br_r)));
            r.br_text.SetColor(&rgba(244, 244, 248, 0.96 * c_fade));
            draw_text_brush(&dc, &r.f_small, &format!("Audio Bitrate: {} kbps", g.opts.audio_bitrate_kbps), br_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: br_r, act: StudioAct::CycleAudioBitrate });
        }
        cy += 36.0;
    }

    if vis.show_save_target {
        let save_r = rect(rx0, cy, rx1, cy + 28.0);
        g.save_btn_rect = save_r;
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, save_r, 8.0, chip_bg(hit(g.hover_pt, save_r)));
        r.br_text.SetColor(&rgba(226, 232, 240, 0.96 * c_fade));
        let chev = if g.save_menu_open { "▴" } else { "▾" };
        draw_text_brush(
            &dc,
            &r.f_small,
            &format!("Save to: {}  {chev}", g.opts.display_save_target()),
            save_r,
            &r.br_text,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        );
        g.hits.push(HitBox { r: save_r, act: StudioAct::ToggleSaveMenu });
        cy += 36.0;
    }

    if vis.show_presets && cy + 26.0 < odo_y - 4.0 {
        let pre_limit_x = rx1 - 92.0;
        let mut px = rx0;
        for (idx, pr) in g.presets.iter().enumerate().take(2) {
            let pw = (pr.name.len() as f32 * 6.8 + 18.0).clamp(64.0, 108.0);
            if px + pw > pre_limit_x {
                break;
            }
            let br = rect(px, cy, px + pw, cy + 26.0);
            fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, br, 8.0, chip_bg(hit(g.hover_pt, br)));
            r.br_text.SetColor(&rgba(226, 232, 240, 0.94 * c_fade));
            draw_text_brush(&dc, &r.f_small, &pr.name, br, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            g.hits.push(HitBox { r: br, act: StudioAct::ApplyPreset(idx) });
            px += pw + 6.0;
        }
        let save_pr_r = rect(rx1 - 88.0, cy, rx1, cy + 26.0);
        let sp_hov = hit(g.hover_pt, save_pr_r);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, save_pr_r, 8.0, if sp_hov { rgba(40, 44, 60, c_fade) } else { rgba(30, 32, 42, c_fade) });
        r.br_text.SetColor(&rgba(165, 180, 252, 0.96 * c_fade));
        draw_text_brush(&dc, &r.f_small, "+ Preset", save_pr_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: save_pr_r, act: StudioAct::SaveNewPreset });
    }

    dc.PopAxisAlignedClip();

    // Live Odometer Size Readout (tabular monospace non-overlapping layout at bottom of right pane)
    let (orig_b, est_b) = estimate_output_size(&g.files, &g.opts);
    let est_str = if orig_b == 0 {
        "Drop files for size".into()
    } else if est_b < orig_b {
        let pct = ((1.0 - est_b as f64 / orig_b as f64) * 100.0).round() as u32;
        format!("{} → {} · {}% smaller", format_human_size(orig_b), format_human_size(est_b), pct)
    } else {
        format!("{} → {}", format_human_size(orig_b), format_human_size(est_b))
    };
    draw_odometer_text(
        &dc,
        &r.f_mono,
        &r.br_text,
        &est_str,
        rx1,
        odo_y,
        odo_y + 24.0,
        rgba(110, 231, 183, 0.96 * fade),
        &mut g.odo_digits,
        &mut g.last_odo_text,
    );

    // Status Capsule + Real Progress Bar (footer_top..footer_top+30)
    let cap_r = rect(pad, footer_top, w_dip - pad, footer_top + 30.0);
    let cap_bg = match g.status_kind {
        1 => rgba(16, 48, 36, 0.95 * fade),
        2 => rgba(54, 20, 28, 0.95 * fade),
        _ => rgba(18, 18, 22, 0.96 * fade),
    };
    let cap_fg = match g.status_kind {
        1 => rgba(110, 231, 183, 0.98 * fade),
        2 => rgba(253, 164, 175, 0.98 * fade),
        _ => rgba(203, 213, 225, 0.94 * fade),
    };
    fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, cap_r, 10.0, cap_bg);
    if (g.busy || g.ffmpeg_installing) && g.progress_anim.value > 0.01 {
        let pval = g.progress_anim.value.clamp(0.03, 1.0);
        let fill_r = rect(cap_r.left, cap_r.top, cap_r.left + (cap_r.right - cap_r.left) * pval, cap_r.bottom);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, fill_r, 10.0, rgba(99, 102, 241, 0.30 * fade));
    }
    let mut cap_text_left = cap_r.left + 12.0;
    if g.busy || g.ffmpeg_installing {
        let ring_x = cap_r.left + 18.0;
        let ring_y = (cap_r.top + cap_r.bottom) * 0.5;
        draw_progress_ring(&dc, &r.br_text, r.round_stroke.as_ref(), ring_x, ring_y, 7.0, g.progress_anim.value.clamp(0.05, 1.0), rgba(129, 140, 248, 0.98 * fade));
        cap_text_left += 20.0;
    }
    let cap_text_right = if g.needs_ffmpeg_cta && !g.busy && !g.ffmpeg_installing {
        let ff_r = rect(cap_r.right - 122.0, cap_r.top + 3.0, cap_r.right - 4.0, cap_r.bottom - 3.0);
        let ff_hov = hit(g.hover_pt, ff_r);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, ff_r, 8.0, rgba(56, 189, 248, if ff_hov { 0.98 } else { 0.86 } * fade));
        r.br_text.SetColor(&rgba(6, 10, 16, 0.98 * fade));
        draw_text_brush(&dc, &r.f_bold, "Install FFmpeg", ff_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: ff_r, act: StudioAct::InstallFfmpeg });
        ff_r.left - 8.0
    } else {
        cap_r.right - 12.0
    };
    r.br_text.SetColor(&cap_fg);
    draw_text_brush(&dc, &r.f_small, &g.status_msg, rect(cap_text_left, cap_r.top, cap_text_right, cap_r.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);

    // Primary Action Row (footer_top+38 .. footer_top+76)
    let act_y = footer_top + 38.0;
    let send_w = 128.0f32;
    let btn_r = rect(pad, act_y, (w_dip - pad - send_w - 8.0).max(pad + 200.0), act_y + 38.0);
    let send_r = rect(btn_r.right + 8.0, act_y, w_dip - pad, act_y + 38.0);

    if g.busy {
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, btn_r, 12.0, rgba(44, 48, 86, fade));
        let pval = g.progress_anim.value.clamp(0.04, 1.0);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, rect(btn_r.left, btn_r.top, btn_r.left + (btn_r.right - btn_r.left) * pval, btn_r.bottom), 12.0, rgba(99, 102, 241, 0.72 * fade));
        r.br_text.SetColor(&rgba(255, 255, 255, 0.98 * fade));
        draw_text_brush(&dc, &r.f_bold, &format!("Processing... {:.0}%", g.progress * 100.0), btn_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);

        let cancel_hov = hit(g.hover_pt, send_r);
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, send_r, 12.0, if cancel_hov { rgba(110, 26, 40, fade) } else { rgba(78, 20, 32, fade) });
        r.br_text.SetColor(&rgba(253, 164, 175, 0.98 * fade));
        draw_text_brush(&dc, &r.f_bold, "Cancel", send_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: send_r, act: StudioAct::CancelJob });
    } else {
        let btn_hov = hit(g.hover_pt, btn_r);
        fill_squircle_brush(
            &dc,
            &r.d2d_factory,
            &r.br_fill,
            btn_r,
            12.0,
            if g.ffmpeg_installing {
                rgba(48, 52, 92, fade)
            } else if btn_hov {
                rgba(110, 114, 248, fade)
            } else {
                rgba(99, 102, 241, fade)
            },
        );
        let btn_lbl = if g.ffmpeg_installing {
            format!("Installing FFmpeg... {:.0}%", g.progress * 100.0)
        } else {
            format!("Run {}", g.opts.tool.label())
        };
        r.br_text.SetColor(&rgba(255, 255, 255, 0.98 * fade));
        draw_text_brush(&dc, &r.f_bold, &btn_lbl, btn_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: btn_r, act: StudioAct::RunJob });

        let send_hov = hit(g.hover_pt, send_r);
        fill_squircle_brush(
            &dc,
            &r.d2d_factory,
            &r.br_fill,
            send_r,
            12.0,
            if send_hov { rgba(22, 62, 48, fade) } else { rgba(16, 44, 34, fade) },
        );
        r.br_text.SetColor(&rgba(110, 231, 183, 0.98 * fade));
        draw_text_brush(&dc, &r.f_bold, "Send Phone", send_r, &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
        g.hits.push(HitBox { r: send_r, act: StudioAct::RunSendPhone });
    }

    // Animated OLED Destination Dropdown Popover (above "Save to:" trigger)
    let menu_t = g.save_menu_t.value.clamp(0.0, 1.0);
    if menu_t > 0.02 && g.save_btn_rect.right > g.save_btn_rect.left {
        let anchor = g.save_btn_rect;
        let row_h = 26.0f32;
        let div_h = 7.0f32;
        let pad_v = 6.0f32;
        let menu_h = SaveTarget::PRESET_TARGETS.len() as f32 * row_h + div_h + row_h + pad_v * 2.0;
        let menu_w = (anchor.right - anchor.left).max(206.0);
        let menu_l = (anchor.right - menu_w).max(pad);
        let menu_b = (anchor.top - 6.0).max(menu_h + 12.0);
        let cur_h = menu_h * menu_t;
        let menu_r = rect(menu_l, menu_b - cur_h, menu_l + menu_w, menu_b);
        if g.save_menu_open {
            g.hits.push(HitBox {
                r: rect(0.0, 0.0, w_dip, h_dip),
                act: StudioAct::CloseSaveMenu,
            });
        }
        let ma = menu_t * fade;
        fill_squircle_brush(&dc, &r.d2d_factory, &r.br_fill, menu_r, 12.0, rgba(14, 14, 18, ma));
        stroke_squircle_brush(&dc, &r.d2d_factory, &r.br_rim, menu_r, 12.0, rgba(255, 255, 255, 0.14 * ma), 1.0);

        if menu_t > 0.28 {
            dc.PushAxisAlignedClip(
                &menu_r,
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            let mut my = menu_b - menu_h + pad_v;
            for &target in &SaveTarget::PRESET_TARGETS {
                let ir = rect(menu_l + 5.0, my, menu_l + menu_w - 5.0, my + row_h - 2.0);
                let sel = g.opts.save_target == target;
                let ihov = hit(g.hover_pt, ir);
                if sel || ihov {
                    fill_squircle_brush(
                        &dc,
                        &r.d2d_factory,
                        &r.br_fill,
                        ir,
                        7.0,
                        if sel {
                            rgba(99, 102, 241, 0.24 * ma)
                        } else {
                            rgba(255, 255, 255, 0.07 * ma)
                        },
                    );
                }
                r.br_text.SetColor(&rgba(244, 244, 248, if sel { 0.99 } else { 0.88 } * ma));
                draw_text_brush(&dc, &r.f_small, target.label(), rect(ir.left + 10.0, ir.top, ir.right - 24.0, ir.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
                if sel {
                    r.br_text.SetColor(&rgba(165, 180, 252, 0.98 * ma));
                    draw_text_brush(&dc, &r.f_bold, "✓", rect(ir.right - 22.0, ir.top, ir.right - 6.0, ir.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
                }
                if g.save_menu_open {
                    g.hits.push(HitBox { r: ir, act: StudioAct::SelectSaveTarget(target) });
                }
                my += row_h;
            }
            // Hairline separator before Choose Folder...
            r.br_rim.SetColor(&rgba(255, 255, 255, 0.08 * ma));
            dc.DrawLine(
                Vector2 { X: menu_l + 10.0, Y: my + 3.0 },
                Vector2 { X: menu_l + menu_w - 10.0, Y: my + 3.0 },
                &r.br_rim,
                0.8,
                None,
            );
            my += div_h;

            let pick_r = rect(menu_l + 5.0, my, menu_l + menu_w - 5.0, my + row_h - 2.0);
            let sel_cust = g.opts.save_target == SaveTarget::CustomFolder;
            let phov = hit(g.hover_pt, pick_r);
            if sel_cust || phov {
                fill_squircle_brush(
                    &dc,
                    &r.d2d_factory,
                    &r.br_fill,
                    pick_r,
                    7.0,
                    if sel_cust {
                        rgba(99, 102, 241, 0.24 * ma)
                    } else {
                        rgba(255, 255, 255, 0.07 * ma)
                    },
                );
            }
            let folder_lbl = if let Some(ref p) = g.opts.custom_output_dir {
                let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("Custom");
                format!("Choose Folder... ({n})")
            } else {
                "Choose Folder...".into()
            };
            r.br_text.SetColor(&rgba(165, 180, 252, 0.96 * ma));
            draw_text_brush(&dc, &r.f_small, &folder_lbl, rect(pick_r.left + 10.0, pick_r.top, pick_r.right - 22.0, pick_r.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_LEADING);
            if sel_cust {
                r.br_text.SetColor(&rgba(165, 180, 252, 0.98 * ma));
                draw_text_brush(&dc, &r.f_bold, "✓", rect(pick_r.right - 22.0, pick_r.top, pick_r.right - 6.0, pick_r.bottom), &r.br_text, DWRITE_TEXT_ALIGNMENT_CENTER);
            }
            if g.save_menu_open {
                g.hits.push(HitBox { r: pick_r, act: StudioAct::PickCustomFolder });
            }
            dc.PopAxisAlignedClip();
        }
    }

    dc.SetTransform(&Matrix3x2::identity());
    let _ = dc.EndDraw(None, None);
    let _ = r.swap_chain.Present(0, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0));
    g.renderer = Some(r);
}

