use super::*;

pub(in crate::render::ui) unsafe fn measure_single_line_w_bidi(
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_h: f32,
    rtl: bool,
) -> f32 {
    let _ = fmt.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    let w = with_utf16_buf(text, |w| {
        if let Ok(layout) = dwrite.CreateTextLayout(w, fmt, 4000.0, max_h.max(12.0)) {
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_ok() {
                return metrics.widthIncludingTrailingWhitespace;
            }
        }
        text.chars().count() as f32 * 7.5
    });
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    w
}

pub(in crate::render::ui) unsafe fn measure_single_line_w(
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_h: f32,
) -> f32 {
    measure_single_line_w_bidi(dwrite, fmt, text, max_h, contains_arabic_rtl(text))
}
pub(in crate::render::ui) fn format_mmss(ms: i64) -> String {
    let secs = (ms / 1000).max(0);
    let m = secs / 60;
    let s = secs % 60;
    format!("{m:02}:{s:02}")
}

pub(in crate::render::ui) fn format_header_datetime() -> String {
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

/// Stateful Smart Marquee tracker ensuring smooth, glitch-free scrolling:
/// - Resets immediately when text or context key changes.
/// - Holds offset `0.0` while container width/springs are animating or until `avail_w`
///   has settled within `<= 1.0 px` for at least `150 ms`.
/// - Locks cycle width during an active marquee pass so sub-pixel jitter never causes jumps.
#[derive(Debug, Clone, Default)]
pub struct MarqueeTracker {
    pub last_text: String,
    pub last_context_key: u64,
    pub last_avail_w: f32,
    pub stable_since_ms: Option<u64>,
    pub marquee_start_ms: Option<u64>,
    pub locked_avail_w: f32,
    pub is_rtl: bool,
    pub overflowing: bool,
    pub accum_elapsed_ms: u64,
    pub last_tick_ms: Option<u64>,
    pub paused_on_hover: bool,
}

impl MarqueeTracker {
    /// Width settle tolerance in logical DIPs before starting the marquee settle timer.
    pub const SETTLE_TOLERANCE_PX: f32 = 1.0;
    /// Duration container width must remain settled before beginning the 1.4s start hold.
    pub const SETTLE_HOLD_MS: u64 = 150;

    pub fn reset(&mut self) {
        self.last_text.clear();
        self.last_context_key = 0;
        self.last_avail_w = 0.0;
        self.stable_since_ms = None;
        self.marquee_start_ms = None;
        self.locked_avail_w = 0.0;
        self.is_rtl = false;
        self.overflowing = false;
        self.accum_elapsed_ms = 0;
        self.last_tick_ms = None;
        self.paused_on_hover = false;
    }

    #[must_use]
    pub fn is_pending_or_active(&self) -> bool {
        self.overflowing && !self.paused_on_hover
    }

    /// Advances stabilization state with default speed (`28.0 px/s`) and `hovered = false`.
    pub fn update(
        &mut self,
        text: &str,
        context_key: u64,
        text_w: f32,
        avail_w: f32,
        now_ms: u64,
        container_moving: bool,
        enabled: bool,
    ) -> (f32, bool, bool) {
        self.update_with_speed(
            text,
            context_key,
            text_w,
            avail_w,
            now_ms,
            container_moving,
            enabled,
            28.0,
            false,
        )
    }

    /// Advances stabilization & hover-pause state and computes `(dx_neg, active, rtl)`:
    /// - `dx_neg <= 0.0` is the magnitude (`-mag`) along reading progress (caller shifts left for LTR, right for RTL).
    /// - Freezes smoothly at the current offset when `hovered` is true and resumes seamlessly on mouse leave.
    #[allow(clippy::too_many_arguments)]
    pub fn update_with_speed(
        &mut self,
        text: &str,
        context_key: u64,
        text_w: f32,
        avail_w: f32,
        now_ms: u64,
        container_moving: bool,
        enabled: bool,
        speed_px_s: f32,
        hovered: bool,
    ) -> (f32, bool, bool) {
        let rtl = contains_arabic_rtl(text);
        self.is_rtl = rtl;

        if self.last_text != text || self.last_context_key != context_key {
            self.last_text.clear();
            self.last_text.push_str(text);
            self.last_context_key = context_key;
            self.last_avail_w = avail_w;
            self.stable_since_ms = None;
            self.marquee_start_ms = None;
            self.locked_avail_w = avail_w;
            self.accum_elapsed_ms = 0;
            self.last_tick_ms = None;
            self.paused_on_hover = false;
        }

        let overflows = avail_w > 8.0 && text_w > avail_w + 4.0;
        self.overflowing = enabled && overflows;

        if !enabled || !overflows {
            self.last_avail_w = avail_w;
            self.stable_since_ms = None;
            self.marquee_start_ms = None;
            self.accum_elapsed_ms = 0;
            self.last_tick_ms = None;
            self.paused_on_hover = false;
            return (0.0, false, rtl);
        }

        if container_moving || (avail_w - self.last_avail_w).abs() > Self::SETTLE_TOLERANCE_PX {
            self.last_avail_w = avail_w;
            self.stable_since_ms = None;
            self.marquee_start_ms = None;
            self.locked_avail_w = avail_w;
            self.accum_elapsed_ms = 0;
            self.last_tick_ms = None;
            self.paused_on_hover = false;
            return (0.0, false, rtl);
        }

        let settled_at = *self.stable_since_ms.get_or_insert(now_ms);
        if now_ms.saturating_sub(settled_at) < Self::SETTLE_HOLD_MS {
            self.marquee_start_ms = None;
            self.locked_avail_w = avail_w;
            self.accum_elapsed_ms = 0;
            self.last_tick_ms = None;
            self.paused_on_hover = false;
            return (0.0, false, rtl);
        }

        let _ = *self.marquee_start_ms.get_or_insert_with(|| {
            self.locked_avail_w = avail_w;
            now_ms
        });
        self.paused_on_hover = hovered;
        if hovered {
            self.last_tick_ms = Some(now_ms);
        } else {
            if let Some(prev) = self.last_tick_ms {
                let step = now_ms.saturating_sub(prev);
                self.accum_elapsed_ms = self.accum_elapsed_ms.saturating_add(step);
            }
            self.last_tick_ms = Some(now_ms);
        }
        let (dx, active) = compute_marquee_offset_with_speed(
            text_w,
            self.locked_avail_w.max(avail_w.min(self.locked_avail_w)),
            self.accum_elapsed_ms,
            speed_px_s,
            true,
        );
        (dx, active, rtl)
    }
}

/// Computes horizontal marquee scroll offset `(x_shift_px, should_animate)` using configurable speed
/// (`16.0..=64.0` px/s). Pauses 1.4s at start, scrolls to trailing characters, pauses 1.2s at end, eases back.
#[must_use]
pub fn compute_marquee_offset_with_speed(
    text_w: f32,
    avail_w: f32,
    elapsed_ms: u64,
    speed_px_s: f32,
    enabled: bool,
) -> (f32, bool) {
    if !enabled || avail_w <= 8.0 || text_w <= avail_w + 4.0 {
        return (0.0, false);
    }
    let speed = if speed_px_s.is_finite() {
        speed_px_s.clamp(16.0, 64.0)
    } else {
        28.0
    };
    let overflow = (text_w - avail_w + 10.0).max(0.0);
    const PAUSE_START_MS: u64 = 1400;
    const PAUSE_END_MS: u64 = 1200;
    const RETURN_MS: u64 = 500;
    let scroll_ms = ((overflow / speed) * 1000.0).round().max(450.0) as u64;
    let cycle = PAUSE_START_MS + scroll_ms + PAUSE_END_MS + RETURN_MS;
    let t = elapsed_ms % cycle;
    if t < PAUSE_START_MS {
        (0.0, true)
    } else if t < PAUSE_START_MS + scroll_ms {
        let p = (t - PAUSE_START_MS) as f32 / scroll_ms as f32;
        (-overflow * p, true)
    } else if t < PAUSE_START_MS + scroll_ms + PAUSE_END_MS {
        (-overflow, true)
    } else {
        let raw = ((t - PAUSE_START_MS - scroll_ms - PAUSE_END_MS) as f32 / RETURN_MS as f32).clamp(0.0, 1.0);
        let smooth = raw * raw * (3.0 - 2.0 * raw);
        (-overflow * (1.0 - smooth), true)
    }
}

/// Computes horizontal marquee scroll offset `(x_shift_px, should_animate)` from **elapsed** settle time
/// at the default 28 px/s scroll speed.
#[must_use]
pub fn compute_marquee_offset(text_w: f32, avail_w: f32, elapsed_ms: u64, enabled: bool) -> (f32, bool) {
    compute_marquee_offset_with_speed(text_w, avail_w, elapsed_ms, 28.0, enabled)
}

#[inline]
pub(in crate::render::ui) fn cursor_in_logical_rect(
    cursor_pos: (f32, f32),
    notch_top_y_dip: f32,
    cx: f32,
    sc: f32,
    r: D2D_RECT_F,
) -> bool {
    let sc_safe = if sc.abs() > 0.01 { sc } else { 1.0 };
    let lx = cx + (cursor_pos.0 - cx) / sc_safe;
    let ly = (cursor_pos.1 - notch_top_y_dip) / sc_safe;
    lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom
}

unsafe fn create_horizontal_edge_fade_mask(
    dc: &ID2D1DeviceContext,
    left: f32,
    right: f32,
    fade_left: bool,
    fade_right: bool,
    fade_px: f32,
) -> Option<ID2D1LinearGradientBrush> {
    let w = (right - left).max(1.0);
    let frac = (fade_px / w).clamp(0.02, 0.24);
    let a_l = if fade_left { 0.0 } else { 1.0 };
    let a_r = if fade_right { 0.0 } else { 1.0 };
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: rgba(255, 255, 255, a_l),
        },
        D2D1_GRADIENT_STOP {
            position: frac,
            color: rgba(255, 255, 255, 1.0),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0 - frac,
            color: rgba(255, 255, 255, 1.0),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: rgba(255, 255, 255, a_r),
        },
    ];
    let col = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )
    .ok()?;
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2::new(left, 0.0),
        endPoint: Vector2::new(right, 0.0),
    };
    dc.CreateLinearGradientBrush(&props, None, &col).ok()
}

#[allow(clippy::too_many_arguments)]
unsafe fn render_marquee_clipped(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    text_w: f32,
    avail_w: f32,
    dx_neg: f32,
    rtl: bool,
) {
    let mag = (-dx_neg).max(0.0);
    let overflow = (text_w - avail_w + 10.0).max(0.0);
    let (fade_left, fade_right) = if rtl {
        (mag + 0.5 < overflow, mag > 0.5)
    } else {
        (mag > 0.5, mag + 0.5 < overflow)
    };
    let fade_w = (avail_w * 0.10).clamp(6.0, 14.0);
    let mask_opt = if fade_left || fade_right {
        create_horizontal_edge_fade_mask(dc, dst.left, dst.right, fade_left, fade_right, fade_w)
    } else {
        None
    };

    if let Some(mask) = mask_opt.as_ref() {
        let layer_params = D2D1_LAYER_PARAMETERS1 {
            contentBounds: dst,
            geometricMask: std::mem::ManuallyDrop::new(None),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(Some(mask.clone().into())),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        dc.PushLayer(&layer_params, None);
    }

    dc.PushAxisAlignedClip(&dst, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    let span_w = text_w + 20.0;
    let wide_r = if rtl {
        // Anchor start edge at dst.right; shift rightward (+mag) to reveal overflowing left tail
        rect(dst.right - span_w + mag, dst.top, dst.right + mag, dst.bottom)
    } else {
        // Anchor start edge at dst.left; shift leftward (-mag) to reveal overflowing right tail
        rect(dst.left - mag, dst.top, dst.left - mag + span_w, dst.bottom)
    };
    let _ = fmt.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    with_utf16_buf(text, |w| {
        if let Some(brush) = solid_brush(dc, color) {
            dc.DrawText(
                w,
                fmt,
                &wide_r,
                &*brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    });
    let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
    dc.PopAxisAlignedClip();

    if mask_opt.is_some() {
        dc.PopLayer();
    }
}

/// Stateful Smart Marquee drawing with automatic text/context reset, width-settle stabilization,
/// configurable speed, hover-pause freeze/resume, BiDi Arabic RTL awareness, edge-fade masking,
/// and UltraBatterySaver static ellipsis fallback.
#[allow(clippy::too_many_arguments)]
pub(in crate::render::ui) unsafe fn draw_text_marquee_tracked(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    tracker: &mut MarqueeTracker,
    text: &str,
    context_key: u64,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    now_ms: u64,
    container_moving: bool,
    enabled: bool,
    speed_px_s: f32,
    hovered: bool,
) {
    let avail_w = (dst.right - dst.left).max(0.0);
    let rtl = contains_arabic_rtl(text);
    let text_w = measure_single_line_w_bidi(&gpu.dwrite, fmt, text, (dst.bottom - dst.top).max(16.0), rtl);
    let (dx_neg, active, rtl) = tracker.update_with_speed(
        text,
        context_key,
        text_w,
        avail_w,
        now_ms,
        container_moving,
        enabled,
        speed_px_s,
        hovered,
    );
    let overflows = avail_w > 8.0 && text_w > avail_w + 4.0;
    if !enabled || !overflows {
        draw_text_content_bidi(dc, fmt, text, dst, color, true);
        return;
    }
    let effective_dx = if active { dx_neg } else { 0.0 };
    render_marquee_clipped(dc, fmt, text, dst, color, text_w, avail_w, effective_dx, rtl);
}

/// Stateless BiDi-safe Smart Marquee helper for transient pills (uses elapsed time passed by caller).
/// Falls back cleanly to static ellipsis clipping when `enabled` is false or text fits.
#[allow(clippy::too_many_arguments)]
pub(in crate::render::ui) unsafe fn draw_text_marquee(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    elapsed_ms: u64,
    enabled: bool,
) {
    let avail_w = (dst.right - dst.left).max(0.0);
    let rtl = contains_arabic_rtl(text);
    let text_w = measure_single_line_w_bidi(&gpu.dwrite, fmt, text, (dst.bottom - dst.top).max(16.0), rtl);
    let (dx, active) = compute_marquee_offset(text_w, avail_w, elapsed_ms, enabled);
    if !active {
        draw_text_content_bidi(dc, fmt, text, dst, color, true);
        return;
    }
    render_marquee_clipped(dc, fmt, text, dst, color, text_w, avail_w, dx, rtl);
}

// =================================================================================================
// Primitives & Crisp Direct2D Vector Icons
// =================================================================================================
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
pub(in crate::render::ui) unsafe fn draw_ios_segmented_control_3(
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
pub(in crate::render::ui) unsafe fn draw_ios_segmented_control_n(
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
pub(in crate::render::ui) fn smooth_step(e0: f32, e1: f32, x: f32) -> f32 {
    let u = ((x - e0) / (e1 - e0).max(0.0001)).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}
#[allow(clippy::too_many_arguments)]
pub(in crate::render::ui) unsafe fn draw_per_digit_odometer(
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
    let Some(layout) = with_utf16_buf(text, |w16| {
        let lay = gpu.dwrite.CreateTextLayout(w16, fmt, box_w, box_h).ok()?;
        if let Some(typo) = &gpu.tnum_typography {
            let _ = lay.SetTypography(
                typo,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: w16.len() as u32,
                },
            );
        }
        Some(lay)
    }) else {
        draw_text_tabular(gpu, dc, fmt, text, r, col, align, true);
        return;
    };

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



/// Draws single/multi-line text using OpenType Tabular Figures (`tnum`) via raw DirectWrite factory/typography.
#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_text_tabular_raw(
    dwrite: &IDWriteFactory,
    tnum: Option<&IDWriteTypography>,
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
        if let Ok(layout) = dwrite.CreateTextLayout(w, fmt, max_w, max_h) {
            if let Some(tn) = tnum {
                let _ = layout.SetTypography(
                    tn,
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
    draw_text_tabular_raw(
        &gpu.dwrite,
        gpu.tnum_typography.as_ref(),
        dc,
        fmt,
        text,
        dst,
        color,
        align,
        single_line,
    );
}

pub(in crate::render::ui) unsafe fn draw_wrapped_text_rtl(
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



pub(in crate::render::ui) unsafe fn draw_styled_layout_rtl(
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



pub(in crate::render::ui) unsafe fn draw_text_scrolled(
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

pub(in crate::render::ui) unsafe fn measure_wrapped_height(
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



/// Resolved paragraph reading direction for mixed BiDi text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BidiDirection {
    Ltr,
    Rtl,
}

/// Detects reading direction from the first strong directional Unicode scalar
/// (Arabic/Hebrew -> `Rtl`, Latin/Greek/Cyrillic -> `Ltr`), ignoring leading digits & punctuation.
#[must_use]
pub fn detect_bidi_reading_direction(text: &str) -> BidiDirection {
    for ch in text.chars() {
        let code = ch as u32;
        if matches!(code, 0x0590..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF) {
            return BidiDirection::Rtl;
        }
        if ch.is_alphabetic() {
            return BidiDirection::Ltr;
        }
    }
    BidiDirection::Ltr
}

/// Draws user/notification text with automatic per-string Arabic RTL or English LTR direction.
///
/// DirectWrite `DWRITE_TEXT_ALIGNMENT_LEADING` aligns to the right edge when
/// `DWRITE_READING_DIRECTION_RIGHT_TO_LEFT` is active and to the left edge for LTR.
/// Never applies UI localization translation to user-provided content.
pub(in crate::render::ui) unsafe fn draw_text_content_bidi(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    single_line: bool,
) {
    let rtl = detect_bidi_reading_direction(text) == BidiDirection::Rtl;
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

pub(in crate::render::ui) unsafe fn draw_text_bidi_auto(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    single_line: bool,
) {
    draw_text_content_bidi(dc, fmt, text, dst, color, single_line);
}

pub(in crate::render::ui) unsafe fn draw_text_bidi_aligned(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    dst: D2D_RECT_F,
    color: D2D1_COLOR_F,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    single_line: bool,
) {
    let rtl = detect_bidi_reading_direction(text) == BidiDirection::Rtl;
    let _ = fmt.SetReadingDirection(if rtl {
        DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
    } else {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    });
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


