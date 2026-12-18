use super::*;

/// Subtle optional architectural dot-grid backdrop rendered inside Widgets and Ask AI tabs
/// when `subtle_dot_grid_enabled` is toggled on.
pub(in crate::render::ui) unsafe fn draw_subtle_dot_grid(
    dc: &ID2D1DeviceContext,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
) {
    if fade <= 0.02 || w <= 24.0 || h <= 24.0 {
        return;
    }
    let Some(br) = solid_brush(dc, rgba(255, 255, 255, 0.065 * fade)) else {
        return;
    };
    let step = 16.0_f32;
    let mut py = y + 8.0;
    while py <= y + h - 6.0 {
        let mut px = x + 8.0;
        while px <= x + w - 6.0 {
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(px, py),
                    radiusX: 0.9,
                    radiusY: 0.9,
                },
                &*br,
            );
            px += step;
        }
        py += step;
    }
}

/// Smooth alpha gradient masks at the top/bottom boundaries of vertical scroll containers.
pub(in crate::render::ui) unsafe fn draw_vertical_edge_fades(
    dc: &ID2D1DeviceContext,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade_h: f32,
    bg_rgb: (u8, u8, u8),
    alpha: f32,
    fade_top: bool,
    fade_bottom: bool,
) {
    if alpha <= 0.01 || fade_h <= 1.0 || h <= fade_h {
        return;
    }
    let (r, g, b) = bg_rgb;
    if fade_top {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(r, g, b, alpha) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(r, g, b, 0.0) },
        ];
        if let Ok(scol) = ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: x, Y: y },
                endPoint: Vector2 { X: x, Y: y + fade_h },
            };
            if let Ok(br) = dc.CreateLinearGradientBrush(&props, None, &scol) {
                dc.FillRectangle(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + fade_h }, &br);
            }
        }
    }
    if fade_bottom {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(r, g, b, 0.0) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(r, g, b, alpha) },
        ];
        if let Ok(scol) = ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: x, Y: y + h - fade_h },
                endPoint: Vector2 { X: x, Y: y + h },
            };
            if let Ok(br) = dc.CreateLinearGradientBrush(&props, None, &scol) {
                dc.FillRectangle(&D2D_RECT_F { left: x, top: y + h - fade_h, right: x + w, bottom: y + h }, &br);
            }
        }
    }
}

/// Smooth alpha gradient masks at the left/right boundaries of horizontal scroll strips.
pub(in crate::render::ui) unsafe fn draw_horizontal_edge_fades(
    dc: &ID2D1DeviceContext,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade_w: f32,
    bg_rgb: (u8, u8, u8),
    alpha: f32,
    fade_left: bool,
    fade_right: bool,
) {
    if alpha <= 0.01 || fade_w <= 1.0 || w <= fade_w {
        return;
    }
    let (r, g, b) = bg_rgb;
    if fade_left {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(r, g, b, alpha) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(r, g, b, 0.0) },
        ];
        if let Ok(scol) = ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: x, Y: y },
                endPoint: Vector2 { X: x + fade_w, Y: y },
            };
            if let Ok(br) = dc.CreateLinearGradientBrush(&props, None, &scol) {
                dc.FillRectangle(&D2D_RECT_F { left: x, top: y, right: x + fade_w, bottom: y + h }, &br);
            }
        }
    }
    if fade_right {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(r, g, b, 0.0) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(r, g, b, alpha) },
        ];
        if let Ok(scol) = ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: x + w - fade_w, Y: y },
                endPoint: Vector2 { X: x + w, Y: y },
            };
            if let Ok(br) = dc.CreateLinearGradientBrush(&props, None, &scol) {
                dc.FillRectangle(&D2D_RECT_F { left: x + w - fade_w, top: y, right: x + w, bottom: y + h }, &br);
            }
        }
    }
}

pub(in crate::render::ui) unsafe fn paint_radial_glow_multi(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    r: f32,
    g: f32,
    b: f32,
    peak_alpha: f32,
) {
    let a = peak_alpha.clamp(0.0, 1.0);
    if a <= 0.004 {
        return;
    }
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: rgba_f(r, g, b, a) },
        D2D1_GRADIENT_STOP { position: 0.42, color: rgba_f(r, g, b, a * 0.48) },
        D2D1_GRADIENT_STOP { position: 0.78, color: rgba_f(r, g, b, a * 0.12) },
        D2D1_GRADIENT_STOP { position: 1.0, color: rgba_f(r, g, b, 0.0) },
    ];
    let Ok(col) = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    ) else {
        return;
    };
    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
        center: Vector2::new(cx, cy),
        gradientOriginOffset: Vector2::new(0.0, 0.0),
        radiusX: rx.max(12.0),
        radiusY: ry.max(12.0),
    };
    if let Ok(brush) = dc.CreateRadialGradientBrush(&props, None, &col) {
        dc.FillRectangle(&rect(cx - rx, cy - ry, cx + rx, cy + ry), &brush);
    }
}

pub fn resolve_media_bg_palette(
    mode: MediaBgMode,
    custom_rgb: [u8; 3],
    album_palette: [[f32; 3]; 4],
    wallpaper_palette: Option<[(u8, u8, u8); 4]>,
) -> Option<[[f32; 3]; 4]> {
    match mode {
        MediaBgMode::AlbumArtAdaptive => Some(album_palette),
        MediaBgMode::DesktopWallpaperAdaptive => Some(match wallpaper_palette {
            Some(wp) => [
                [wp[0].0 as f32, wp[0].1 as f32, wp[0].2 as f32],
                [wp[1].0 as f32, wp[1].1 as f32, wp[1].2 as f32],
                [wp[2].0 as f32, wp[2].1 as f32, wp[2].2 as f32],
                [wp[3].0 as f32, wp[3].1 as f32, wp[3].2 as f32],
            ],
            None => album_palette,
        }),
        MediaBgMode::Preset(MediaBgPreset::PureOledBlack) => None,
        MediaBgMode::Preset(p) => Some(p.palette_rgb()),
        MediaBgMode::CustomColor => {
            let r = custom_rgb[0] as f32;
            let g = custom_rgb[1] as f32;
            let b = custom_rgb[2] as f32;
            Some([
                [r, g, b],
                [(r * 1.18 + 18.0).min(255.0), (g * 0.92 + 10.0).min(255.0), (b * 1.14 + 20.0).min(255.0)],
                [(r * 0.72 + 12.0).min(255.0), (g * 1.12 + 16.0).min(255.0), (b * 1.08 + 14.0).min(255.0)],
                [(r * 0.62).max(8.0), (g * 0.62).max(8.0), (b * 0.70).max(12.0)],
            ])
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_media_bg_backdrop_custom(
    dc: &ID2D1DeviceContext,
    left: f32,
    top_y: f32,
    pw: f32,
    ph: f32,
    palette: [[f32; 3]; 4],
    weight: f32,
    intensity: f32,
    ph_t: f64,
    beat: f32,
    bass: f32,
) {
    let int = intensity.clamp(0.0, 1.5);
    let w = (weight * int).clamp(0.0, 1.6);
    if w <= 0.01 {
        return;
    }
    let breath = 1.0 + bass * 0.22 * int.min(1.25) + beat * 0.12;
    let dyn_alpha = 0.28 * w * (0.76 + beat * 0.34 + bass * 0.30);

    // Monotonic f64 phase driven by incommensurate irrational-ratio frequencies -> zero loop cut
    let blobs = [
        (0usize, 0.24_f32 + 0.14 * (ph_t * 0.4317).sin() as f32, 0.34 + 0.18 * (ph_t * 0.2669).cos() as f32, 0.56, 0.92, 1.05),
        (1usize, 0.76 + 0.13 * (ph_t * 0.3519 + 1.4).cos() as f32, 0.38 + 0.16 * (ph_t * 0.4911).sin() as f32, 0.54, 0.90, 0.95),
        (2usize, 0.36 + 0.18 * (ph_t * 0.2891 + 2.6).sin() as f32, 0.74 + 0.14 * (ph_t * 0.4123).cos() as f32, 0.50, 0.84, 0.88),
        (3usize, 0.68 + 0.16 * (ph_t * 0.3279 + 4.1).cos() as f32, 0.70 + 0.15 * (ph_t * 0.2731 + 0.9).sin() as f32, 0.48, 0.82, 0.85),
    ];

    for (idx, nx, ny, rx_f, ry_f, amul) in blobs {
        let [cr, cg, cb] = palette[idx % 4];
        paint_radial_glow_multi(
            dc,
            left + pw * nx,
            top_y + ph * ny,
            pw * rx_f * breath,
            ph * ry_f * breath,
            (cr / 255.0).clamp(0.0, 1.0),
            (cg / 255.0).clamp(0.0, 1.0),
            (cb / 255.0).clamp(0.0, 1.0),
            (dyn_alpha * amul).clamp(0.0, 0.52),
        );
    }

    if bass > 0.03 || beat > 0.05 {
        let [c0r, c0g, c0b] = palette[0];
        let [c1r, c1g, c1b] = palette[1];
        paint_radial_glow_multi(
            dc,
            left + pw * 0.5,
            top_y + ph * 0.5,
            pw * (0.44 + bass * 0.16),
            ph * (0.72 + bass * 0.18),
            (((c0r + c1r) * 0.5) / 255.0).clamp(0.0, 1.0),
            (((c0g + c1g) * 0.5) / 255.0).clamp(0.0, 1.0),
            (((c0b + c1b) * 0.5) / 255.0).clamp(0.0, 1.0),
            (0.16 * w * (bass * 0.85 + beat * 0.35)).clamp(0.0, 0.30),
        );
    }
}

pub(in crate::render::ui) unsafe fn draw_liquid_album_backdrop(
    dc: &ID2D1DeviceContext,
    app: &AppState,
    left: f32,
    top_y: f32,
    pw: f32,
    ph: f32,
    weight: f32,
) {
    let Some(palette) = resolve_media_bg_palette(
        app.config.media_bg_mode,
        app.config.media_bg_custom_rgb,
        app.liquid_palette_rgb,
        app.wallpaper_palette,
    ) else {
        return;
    };
    let beat = if app.config.beat_reactive_glow_enabled {
        (app.beat_energy.max(app.beat_glow_env * 0.92)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bass = if app.config.beat_reactive_glow_enabled {
        (app.bass_pulse.max(app.beat_glow_env * 0.78)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    draw_media_bg_backdrop_custom(
        dc,
        left,
        top_y,
        pw,
        ph,
        palette,
        weight,
        app.config.album_liquid_bg_intensity,
        app.liquid_mesh_phase,
        beat,
        bass,
    );
}

pub(in crate::render::ui) unsafe fn paint_radial_glow(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    center_color: D2D1_COLOR_F,
) {
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: center_color,
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: D2D1_COLOR_F {
                r: center_color.r,
                g: center_color.g,
                b: center_color.b,
                a: 0.0,
            },
        },
    ];
    let Ok(col) = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    ) else {
        return;
    };
    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
        center: Vector2::new(cx, cy),
        gradientOriginOffset: Vector2::new(0.0, 0.0),
        radiusX: rx.max(10.0),
        radiusY: ry.max(10.0),
    };
    if let Ok(brush) = dc.CreateRadialGradientBrush(&props, None, &col) {
        dc.FillRectangle(&rect(cx - rx, cy - ry, cx + rx, cy + ry), &brush);
    }
}

pub(in crate::render::ui) unsafe fn create_vertical_fade_mask(
    dc: &ID2D1DeviceContext,
    y0: f32,
    y1: f32,
    edge_frac: f32,
) -> Option<ID2D1LinearGradientBrush> {
    let f = edge_frac.clamp(0.05, 0.32);
    let opaque = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    let clear = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 };
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: clear },
        D2D1_GRADIENT_STOP { position: f, color: opaque },
        D2D1_GRADIENT_STOP { position: 1.0 - f, color: opaque },
        D2D1_GRADIENT_STOP { position: 1.0, color: clear },
    ];
    let col = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )
    .ok()?;
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2::new(0.0, y0),
        endPoint: Vector2::new(0.0, y1),
    };
    dc.CreateLinearGradientBrush(&props, None, &col).ok()
}


pub(in crate::render::ui) unsafe fn create_horizontal_alpha_mask(
    dc: &ID2D1DeviceContext,
    stops_pos_a: &[(f32, f32)],
    x0: f32,
    x1: f32,
) -> Option<ID2D1LinearGradientBrush> {
    let stops: Vec<D2D1_GRADIENT_STOP> = stops_pos_a
        .iter()
        .map(|&(pos, a)| D2D1_GRADIENT_STOP {
            position: pos,
            color: rgba(255, 255, 255, a),
        })
        .collect();
    let col = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )
    .ok()?;
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2::new(x0, 0.0),
        endPoint: Vector2::new(x1, 0.0),
    };
    dc.CreateLinearGradientBrush(&props, None, &col).ok()
}


#[inline]
pub fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

pub unsafe fn fill_rounded(dc: &ID2D1DeviceContext, r: D2D_RECT_F, rad: f32, color: D2D1_COLOR_F) {
    if let Some(brush) = solid_brush(dc, color) {
        if rad >= 4.0 && (r.right - r.left) >= 12.0 && (r.bottom - r.top) >= 12.0 {
            if let Ok(factory) = dc.GetFactory() {
                if let Ok(f1) = factory.cast::<ID2D1Factory1>() {
                    if let Ok(path) = create_squircle_rect_path(&f1, r.left, r.top, r.right, r.bottom, rad) {
                        dc.FillGeometry(&path, &*brush, None);
                        return;
                    }
                }
            }
        }
        dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &*brush);
    }
}

pub unsafe fn stroke_rounded(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    rad: f32,
    color: D2D1_COLOR_F,
    width: f32,
) {
    stroke_rounded_style(dc, r, rad, color, width, None);
}

pub(in crate::render::ui) unsafe fn stroke_rounded_style(
    dc: &ID2D1DeviceContext,
    r: D2D_RECT_F,
    rad: f32,
    color: D2D1_COLOR_F,
    width: f32,
    style: Option<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>,
) {
    if let Some(brush) = solid_brush(dc, color) {
        dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: rad, radiusY: rad }, &*brush, width, style);
    }
}

pub(in crate::render::ui) unsafe fn create_vertical_gradient(
    dc: &ID2D1DeviceContext,
    y0: f32,
    y1: f32,
    c0: D2D1_COLOR_F,
    c1: D2D1_COLOR_F,
) -> Option<ID2D1LinearGradientBrush> {
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: c0 },
        D2D1_GRADIENT_STOP { position: 1.0, color: c1 },
    ];
    let col = ID2D1RenderTarget::CreateGradientStopCollection(
        dc,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )
    .ok()?;
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2::new(0.0, y0),
        endPoint: Vector2::new(0.0, y1),
    };
    dc.CreateLinearGradientBrush(&props, None, &col).ok()
}

pub unsafe fn draw_rounded_bitmap(
    dc: &ID2D1DeviceContext,
    bmp: &ID2D1Bitmap,
    dst: D2D_RECT_F,
    rad: f32,
    opacity: f32,
) {
    if let Ok(factory) = dc.GetFactory() {
        let squircle = factory
            .cast::<ID2D1Factory1>()
            .ok()
            .and_then(|f1| create_squircle_rect_path(&f1, dst.left, dst.top, dst.right, dst.bottom, rad).ok());
        if let Some(geom) = squircle {
            let mut layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: dst,
                geometricMask: std::mem::ManuallyDrop::new(Some(geom.into())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&layer, None);
            std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
            ID2D1RenderTarget::DrawBitmap(dc, bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            dc.PopLayer();
            return;
        }
        if let Ok(geom) = factory.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
            rect: dst,
            radiusX: rad,
            radiusY: rad,
        }) {
            let mut layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: dst,
                geometricMask: std::mem::ManuallyDrop::new(Some(geom.into())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&layer, None);
            std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
            ID2D1RenderTarget::DrawBitmap(dc, bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            dc.PopLayer();
            return;
        }
    }
    ID2D1RenderTarget::DrawBitmap(dc, bmp, Some(&dst), opacity, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
}


/// Ports Android `RemoteScreen.kt` Rec.709 luminance clamping to `[0.0..=1.0]` RGB so dark
/// album covers stay legible and blinding neon/white covers never wash out white text contrast.
pub(in crate::render::ui) fn clamp_ambient_rgb_luminance(rgb: [f32; 3]) -> (f32, f32, f32) {
    let r = rgb[0].clamp(0.0, 255.0);
    let g = rgb[1].clamp(0.0, 255.0);
    let b = rgb[2].clamp(0.0, 255.0);
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let boost = if luma < 115.0 {
        (135.0 / luma.max(24.0)).min(2.8)
    } else {
        1.0
    };
    let mut ar = (r * boost + 24.0).clamp(85.0, 255.0);
    let mut ag = (g * boost + 24.0).clamp(85.0, 255.0);
    let mut ab = (b * boost + 24.0).clamp(85.0, 255.0);
    // Upper luminance cap prevents bright white/neon yellow covers from washing out text contrast
    let out_luma = 0.2126 * ar + 0.7152 * ag + 0.0722 * ab;
    if out_luma > 188.0 {
        let s = 188.0 / out_luma.max(1.0);
        ar = (ar * s).clamp(0.0, 255.0);
        ag = (ag * s).clamp(0.0, 255.0);
        ab = (ab * s).clamp(0.0, 255.0);
    }
    (ar / 255.0, ag / 255.0, ab / 255.0)
}

#[cfg(test)]
mod luminance_tests {
    use super::clamp_ambient_rgb_luminance;

    #[test]
    fn ambient_rgb_luminance_clamp_protects_dark_and_bright_covers() {
        // Pitch dark cover gets boosted above 85/255 floor
        let (dr, dg, db) = clamp_ambient_rgb_luminance([8.0, 10.0, 14.0]);
        assert!(dr >= 85.0 / 255.0 - 0.01 && dg >= 85.0 / 255.0 - 0.01 && db >= 85.0 / 255.0 - 0.01);

        // Pure white/neon cover gets capped so resulting Rec.709 luma <= 188/255
        let (wr, wg, wb) = clamp_ambient_rgb_luminance([255.0, 255.0, 255.0]);
        let luma = (0.2126 * wr + 0.7152 * wg + 0.0722 * wb) * 255.0;
        assert!(luma <= 188.5, "bright cover luma too high: {luma}");

        // Vibrant cyan stays cyan without getting muddy
        let (cr, cg, cb) = clamp_ambient_rgb_luminance([56.0, 189.0, 248.0]);
        assert!(cb > cr && cg > cr);
    }
}
