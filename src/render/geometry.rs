//! Direct2D geometric builders (concave top-ear notch shape, rounded pills) and WIC bitmap loading.

use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
    D2D1_FILL_MODE_WINDING, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Factory1, ID2D1PathGeometry, ID2D1RenderTarget, D2D1_BITMAP_PROPERTIES,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeMedianCut,
    WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, SystemParametersInfoW, HICON, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};
use windows_core::{s, w, PCWSTR};

#[inline]
pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: a.clamp(0.0, 1.0),
    }
}

/// Computes `(left_x, left_w, right_x, right_w)` for `NotchShapeMode::PermanentSplitDualPill`
/// centered on `center_x` with a transparent `gap` between left status capsule and right visualizer/clock capsule.
#[must_use]
pub fn compute_dual_pill_rects(center_x: f32, total_w: f32, gap: f32) -> (f32, f32, f32, f32) {
    let eff_w = total_w.max(148.0);
    let right_w = (eff_w * 0.28).clamp(58.0, 92.0);
    let left_w = (eff_w - right_w - gap).max(74.0);
    let actual_total = left_w + gap + right_w;
    let left_x = center_x - actual_total * 0.5;
    let right_x = left_x + left_w + gap;
    (left_x, left_w, right_x, right_w)
}

#[inline]
pub fn rgba_f(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r.clamp(0.0, 1.0),
        g: g.clamp(0.0, 1.0),
        b: b.clamp(0.0, 1.0),
        a: a.clamp(0.0, 1.0),
    }
}

/// Builds an Apple-style continuous-curvature Squircle notch geometry anchored at the top edge
/// (`y = 0`) with smooth concave outer "ears", superellipse bottom corners, and optional
/// asymmetric directional edge pull (`left_pull`, `right_pull`, `bottom_pull`).
pub fn create_notch_squircle_path(
    factory: &ID2D1Factory1,
    center_x: f32,
    body_w: f32,
    body_h: f32,
    ear_r: f32,
    bottom_r: f32,
    left_pull: f32,
    right_pull: f32,
    bottom_pull: f32,
) -> windows_core::Result<ID2D1PathGeometry> {
    build_notch_squircle_geometry(
        factory,
        center_x,
        body_w,
        body_h,
        ear_r,
        bottom_r,
        left_pull,
        right_pull,
        bottom_pull,
        true,
    )
}

/// Builds a continuous open outline tracing the exact same notch Squircle contour from
/// `(left_outer, 0)` through both ears and bottom corners to `(right_outer, 0)` with NO line
/// segment closing across the top bezel, eliminating any horizontal/vertical seam on rim strokes.
#[cfg(test)]
pub fn create_notch_open_outline_path(
    factory: &ID2D1Factory1,
    center_x: f32,
    body_w: f32,
    body_h: f32,
    ear_r: f32,
    bottom_r: f32,
    left_pull: f32,
    right_pull: f32,
    bottom_pull: f32,
) -> windows_core::Result<ID2D1PathGeometry> {
    build_notch_squircle_geometry(
        factory,
        center_x,
        body_w,
        body_h,
        ear_r,
        bottom_r,
        left_pull,
        right_pull,
        bottom_pull,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_notch_squircle_geometry(
    factory: &ID2D1Factory1,
    center_x: f32,
    body_w: f32,
    body_h: f32,
    ear_r: f32,
    bottom_r: f32,
    left_pull: f32,
    right_pull: f32,
    bottom_pull: f32,
    closed: bool,
) -> windows_core::Result<ID2D1PathGeometry> {
    let ear = ear_r.min(body_h * 0.45).max(0.0);
    let eff_h = (body_h + bottom_pull).max(4.0);
    let br = bottom_r.min(eff_h - ear).min(body_w * 0.48).max(4.0);
    let half_w = body_w * 0.5;
    let left_body = center_x - half_w - left_pull;
    let right_body = center_x + half_w + right_pull;
    let left_outer = left_body - ear;
    let right_outer = right_body + ear;

    // Continuous-curvature Squircle handle ratio (smooth G2 Apple corner shoulder + curve)
    const K_EAR: f32 = 0.58;
    const K_SQ: f32 = 0.65;
    let ek = ear * K_EAR;
    let lead = (br * 1.18).min((right_body - left_body) * 0.42).min(eff_h - ear);
    let bk = br * K_SQ;

    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);

        // Start at top-left outer ear tangent along screen top (y = 0)
        sink.BeginFigure(
            pt(left_outer, 0.0),
            if closed {
                D2D1_FIGURE_BEGIN_FILLED
            } else {
                D2D1_FIGURE_BEGIN_HOLLOW
            },
        );

        if ear > 0.5 {
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: pt(left_outer + ek, 0.0),
                point2: pt(left_body, ear - ek),
                point3: pt(left_body, ear),
            });
        } else {
            sink.AddLine(pt(left_body, 0.0));
        }

        let bl_y = eff_h - lead;
        if bl_y > ear {
            sink.AddLine(pt(left_body, bl_y));
        }

        // Continuous-curvature bottom-left Squircle corner
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(left_body, bl_y + bk),
            point2: pt(left_body + lead - bk, eff_h),
            point3: pt(left_body + lead, eff_h),
        });

        if right_body - lead > left_body + lead {
            sink.AddLine(pt(right_body - lead, eff_h));
        }

        // Continuous-curvature bottom-right Squircle corner
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(right_body - lead + bk, eff_h),
            point2: pt(right_body, bl_y + bk),
            point3: pt(right_body, bl_y),
        });

        if eff_h - lead > ear {
            sink.AddLine(pt(right_body, ear));
        }

        if ear > 0.5 {
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: pt(right_body, ear - ek),
                point2: pt(right_outer - ek, 0.0),
                point3: pt(right_outer, 0.0),
            });
        } else {
            sink.AddLine(pt(right_outer, 0.0));
        }

        sink.EndFigure(if closed {
            D2D1_FIGURE_END_CLOSED
        } else {
            D2D1_FIGURE_END_OPEN
        });
        sink.Close()?;
        Ok(path.into())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ElasticNotchDeform {
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub vec_x: f32,
    pub vec_y: f32,
    pub sigma: f32,
    pub ripple_anchor_x: f32,
    pub ripple_anchor_y: f32,
    pub ripple_amp: f32,
    pub ripple_phase: f32,
}

impl ElasticNotchDeform {
    #[inline]
    pub fn is_active(&self) -> bool {
        self.vec_x.abs() > 0.08
            || self.vec_y.abs() > 0.08
            || self.ripple_amp.abs() > 0.08
    }
}

#[inline]
fn eval_cubic_pt(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let uu = u * u;
    let tt = t * t;
    let b0 = uu * u;
    let b1 = 3.0 * uu * t;
    let b2 = 3.0 * u * tt;
    let b3 = tt * t;
    (
        b0 * p0.0 + b1 * p1.0 + b2 * p2.0 + b3 * p3.0,
        b0 * p0.1 + b1 * p1.1 + b2 * p2.1 + b3 * p3.1,
    )
}

#[inline]
fn smoothstep01(e0: f32, e1: f32, x: f32) -> f32 {
    let span = (e1 - e0).max(0.001);
    let t = ((x - e0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn push_line_samples(pts: &mut Vec<(f32, f32)>, a: (f32, f32), b: (f32, f32), step_len: f32) {
    let dist = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    let n = ((dist / step_len.max(4.0)).ceil() as usize).clamp(1, 36);
    for i in 1..=n {
        let t = i as f32 / n as f32;
        pts.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
    }
}

fn push_bezier_samples(
    pts: &mut Vec<(f32, f32)>,
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    p3: (f32, f32),
    steps: usize,
) {
    for i in 1..=steps.max(4) {
        let t = i as f32 / steps as f32;
        pts.push(eval_cubic_pt(p0, p1, p2, p3, t));
    }
}

/// Builds a smooth C1-continuous Squircle notch contour with localized Gaussian surface-tension
/// edge bulge & perimeter ripple wave. Falls back to the exact 8-segment Bezier path when idle.
pub fn create_elastic_notch_path(
    factory: &ID2D1Factory1,
    center_x: f32,
    body_w: f32,
    body_h: f32,
    ear_r: f32,
    bottom_r: f32,
    deform: ElasticNotchDeform,
    closed: bool,
) -> windows_core::Result<ID2D1PathGeometry> {
    if !deform.is_active() {
        return build_notch_squircle_geometry(
            factory, center_x, body_w, body_h, ear_r, bottom_r, 0.0, 0.0, 0.0, closed,
        );
    }

    let ear = ear_r.min(body_h * 0.45).max(0.0);
    let eff_h = body_h.max(4.0);
    let br = bottom_r.min(eff_h - ear).min(body_w * 0.48).max(4.0);
    let half_w = body_w * 0.5;
    let left_body = center_x - half_w;
    let right_body = center_x + half_w;
    let left_outer = left_body - ear;
    let right_outer = right_body + ear;

    const K_EAR: f32 = 0.58;
    const K_SQ: f32 = 0.65;
    let ek = ear * K_EAR;
    let lead = (br * 1.18).min(body_w * 0.42).min(eff_h - ear);
    let bk = br * K_SQ;
    let bl_y = eff_h - lead;

    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(128);
    pts.push((left_outer, 0.0));
    if ear > 0.5 {
        push_bezier_samples(
            &mut pts,
            (left_outer, 0.0),
            (left_outer + ek, 0.0),
            (left_body, ear - ek),
            (left_body, ear),
            8,
        );
    } else {
        pts.push((left_body, 0.0));
    }
    if bl_y > ear {
        let last_p = *pts.last().unwrap();
        push_line_samples(&mut pts, last_p, (left_body, bl_y), 10.0);
    }
    push_bezier_samples(
        &mut pts,
        (left_body, bl_y),
        (left_body, bl_y + bk),
        (left_body + lead - bk, eff_h),
        (left_body + lead, eff_h),
        10,
    );
    if right_body - lead > left_body + lead {
        let last_p = *pts.last().unwrap();
        push_line_samples(&mut pts, last_p, (right_body - lead, eff_h), 12.0);
    }
    push_bezier_samples(
        &mut pts,
        (right_body - lead, eff_h),
        (right_body - lead + bk, eff_h),
        (right_body, bl_y + bk),
        (right_body, bl_y),
        10,
    );
    if eff_h - lead > ear {
        let last_p = *pts.last().unwrap();
        push_line_samples(&mut pts, last_p, (right_body, ear), 10.0);
    }
    if ear > 0.5 {
        push_bezier_samples(
            &mut pts,
            (right_body, ear),
            (right_body, ear - ek),
            (right_outer - ek, 0.0),
            (right_outer, 0.0),
            8,
        );
    } else {
        pts.push((right_outer, 0.0));
    }

    let n = pts.len();
    let sigma = deform.sigma.max(20.0);
    let wide_r = (sigma * 1.18).max(46.0);
    let inv_wide2 = 1.0 / (wide_r * wide_r);
    let pin_h = (ear * 1.15).max(8.0);
    let mut displaced = pts.clone();

    for i in 1..n.saturating_sub(1) {
        let p = pts[i];
        let prev = pts[i - 1];
        let next = pts[i + 1];
        let tx = next.0 - prev.0;
        let ty = next.1 - prev.1;
        let tlen = (tx * tx + ty * ty).sqrt().max(0.001);
        // Perimeter order is counter-clockwise (down left, right across bottom, up right),
        // so outward normal is (-ty, +tx) / |t|
        let nx = -ty / tlen;
        let ny = tx / tlen;

        let bezel_pin = smoothstep01(0.0, pin_h, p.1);

        // Wide rounded liquid water-droplet meniscus profile (smooth concave fillets, never pointy pinch)
        let dx = p.0 - deform.anchor_x;
        let dy = p.1 - deform.anchor_y;
        let d2 = dx * dx + dy * dy;
        let droplet = (1.0 / (1.0 + d2 * inv_wide2)).powf(2.1) * bezel_pin;
        let mut out_x = p.0 + deform.vec_x * droplet;
        let mut out_y = p.1 + deform.vec_y * droplet;

        if deform.ripple_amp.abs() > 0.04 {
            let rdx = p.0 - deform.ripple_anchor_x;
            let rdy = p.1 - deform.ripple_anchor_y;
            let rdist = (rdx * rdx + rdy * rdy).sqrt();
            // Negative leading phase plunges INWARD into a concave dent on pinch-off,
            // then ripples outward along the liquid wall before damping cleanly to flat.
            let wave = -deform.ripple_amp
                * bezel_pin
                * (rdist * 0.082 - deform.ripple_phase * 17.5).cos()
                * (-rdist * 0.013).exp();
            out_x += nx * wave;
            out_y += ny * wave;
        }
        displaced[i] = (out_x, out_y.max(0.0));
    }

    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        sink.BeginFigure(
            pt(displaced[0].0, displaced[0].1),
            if closed {
                D2D1_FIGURE_BEGIN_FILLED
            } else {
                D2D1_FIGURE_BEGIN_HOLLOW
            },
        );
        // Smooth Catmull-Rom cubic Bezier segments through displaced points
        for i in 0..displaced.len().saturating_sub(1) {
            let p0 = if i > 0 { displaced[i - 1] } else { displaced[i] };
            let p1 = displaced[i];
            let p2 = displaced[i + 1];
            let p3 = if i + 2 < displaced.len() { displaced[i + 2] } else { p2 };
            let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, (p1.1 + (p2.1 - p0.1) / 6.0).max(0.0));
            let c2 = (p2.0 - (p3.0 - p1.0) / 6.0, (p2.1 - (p3.1 - p1.1) / 6.0).max(0.0));
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: pt(c1.0, c1.1),
                point2: pt(c2.0, c2.1),
                point3: pt(p2.0, p2.1),
            });
        }
        sink.EndFigure(if closed {
            D2D1_FIGURE_END_CLOSED
        } else {
            D2D1_FIGURE_END_OPEN
        });
        sink.Close()?;
        Ok(path.into())
    }
}

pub fn create_notch_path(
    factory: &ID2D1Factory1,
    center_x: f32,
    body_w: f32,
    body_h: f32,
    ear_r: f32,
    bottom_r: f32,
) -> windows_core::Result<ID2D1PathGeometry> {
    create_notch_squircle_path(factory, center_x, body_w, body_h, ear_r, bottom_r, 0.0, 0.0, 0.0)
}

/// Builds a closed continuous-curvature Squircle rounded rectangle for album art & cards.
#[allow(dead_code)]
pub fn create_squircle_rect_path(
    factory: &ID2D1Factory1,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    radius: f32,
) -> windows_core::Result<ID2D1PathGeometry> {
    let w = (right - left).max(2.0);
    let h = (bottom - top).max(2.0);
    let r = radius.clamp(1.0, w.min(h) * 0.45);
    let lead = (r * 1.18).min(w.min(h) * 0.48);
    let k = r * 0.65;
    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        sink.BeginFigure(pt(left + lead, top), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(pt(right - lead, top));
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(right - lead + k, top),
            point2: pt(right, top + lead - k),
            point3: pt(right, top + lead),
        });
        sink.AddLine(pt(right, bottom - lead));
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(right, bottom - lead + k),
            point2: pt(right - lead + k, bottom),
            point3: pt(right - lead, bottom),
        });
        sink.AddLine(pt(left + lead, bottom));
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(left + lead - k, bottom),
            point2: pt(left, bottom - lead + k),
            point3: pt(left, bottom - lead),
        });
        sink.AddLine(pt(left, top + lead));
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(left, top + lead - k),
            point2: pt(left + lead - k, top),
            point3: pt(left + lead, top),
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(path.into())
    }
}

/// Builds a detached floating Dynamic Island squircle contour starting at `top_y`
/// with full continuous rounded perimeter and elastic water-droplet deformation.
#[allow(clippy::too_many_arguments)]
pub fn create_floating_island_path(
    factory: &ID2D1Factory1,
    center_x: f32,
    top_y: f32,
    body_w: f32,
    body_h: f32,
    corner_r: f32,
    deform: ElasticNotchDeform,
    closed: bool,
) -> windows_core::Result<ID2D1PathGeometry> {
    let w = body_w.max(16.0);
    let h = body_h.max(8.0);
    let left = center_x - w * 0.5;
    let right = center_x + w * 0.5;
    let top = top_y;
    let bottom = top_y + h;
    let r = corner_r.clamp(2.0, (w * 0.49).min(h * 0.49));
    let lead = (r * 1.18).min(w * 0.48).min(h * 0.48);
    let k = r * 0.65;

    if !deform.is_active() {
        unsafe {
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            sink.BeginFigure(
                pt(left + lead, top),
                if closed {
                    D2D1_FIGURE_BEGIN_FILLED
                } else {
                    D2D1_FIGURE_BEGIN_HOLLOW
                },
            );
            if right - lead > left + lead {
                sink.AddLine(pt(right - lead, top));
            }
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: pt(right - lead + k, top),
                point2: pt(right, top + lead - k),
                point3: pt(right, top + lead),
            });
            if bottom - lead > top + lead {
                sink.AddLine(pt(right, bottom - lead));
            }
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: pt(right, bottom - lead + k),
                point2: pt(right - lead + k, bottom),
                point3: pt(right - lead, bottom),
            });
            if right - lead > left + lead {
                sink.AddLine(pt(left + lead, bottom));
            }
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: pt(left + lead - k, bottom),
                point2: pt(left, bottom - lead + k),
                point3: pt(left, bottom - lead),
            });
            if bottom - lead > top + lead {
                sink.AddLine(pt(left, top + lead));
            }
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: pt(left, top + lead - k),
                point2: pt(left + lead - k, top),
                point3: pt(left + lead, top),
            });
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
            sink.Close()?;
            return Ok(path.into());
        }
    }

    // Counter-clockwise perimeter sampling for outward normal + liquid bulge/ripple
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(144);
    pts.push((left + lead, top));
    push_bezier_samples(
        &mut pts,
        (left + lead, top),
        (left + lead - k, top),
        (left, top + lead - k),
        (left, top + lead),
        8,
    );
    if bottom - lead > top + lead {
        let lp = *pts.last().unwrap();
        push_line_samples(&mut pts, lp, (left, bottom - lead), 10.0);
    }
    push_bezier_samples(
        &mut pts,
        (left, bottom - lead),
        (left, bottom - lead + k),
        (left + lead - k, bottom),
        (left + lead, bottom),
        8,
    );
    if right - lead > left + lead {
        let lp = *pts.last().unwrap();
        push_line_samples(&mut pts, lp, (right - lead, bottom), 12.0);
    }
    push_bezier_samples(
        &mut pts,
        (right - lead, bottom),
        (right - lead + k, bottom),
        (right, bottom - lead + k),
        (right, bottom - lead),
        8,
    );
    if bottom - lead > top + lead {
        let lp = *pts.last().unwrap();
        push_line_samples(&mut pts, lp, (right, top + lead), 10.0);
    }
    push_bezier_samples(
        &mut pts,
        (right, top + lead),
        (right, top + lead - k),
        (right - lead + k, top),
        (right - lead, top),
        8,
    );
    if right - lead > left + lead {
        let lp = *pts.last().unwrap();
        push_line_samples(&mut pts, lp, (left + lead, top), 12.0);
    }

    let n = pts.len();
    let sigma = deform.sigma.max(20.0);
    let wide_r = (sigma * 1.18).max(46.0);
    let inv_wide2 = 1.0 / (wide_r * wide_r);
    let mut displaced = pts.clone();

    for i in 0..n {
        let p = pts[i];
        let prev = pts[(i + n - 1) % n];
        let next = pts[(i + 1) % n];
        let tx = next.0 - prev.0;
        let ty = next.1 - prev.1;
        let tlen = (tx * tx + ty * ty).sqrt().max(0.001);
        let nx = -ty / tlen;
        let ny = tx / tlen;

        let dx = p.0 - deform.anchor_x;
        let dy = p.1 - deform.anchor_y;
        let d2 = dx * dx + dy * dy;
        let droplet = (1.0 / (1.0 + d2 * inv_wide2)).powf(2.1);
        let mut out_x = p.0 + deform.vec_x * droplet;
        let mut out_y = p.1 + deform.vec_y * droplet;

        if deform.ripple_amp.abs() > 0.04 {
            let rdx = p.0 - deform.ripple_anchor_x;
            let rdy = p.1 - deform.ripple_anchor_y;
            let rdist = (rdx * rdx + rdy * rdy).sqrt();
            let wave = -deform.ripple_amp
                * (rdist * 0.082 - deform.ripple_phase * 17.5).cos()
                * (-rdist * 0.013).exp();
            out_x += nx * wave;
            out_y += ny * wave;
        }
        displaced[i] = (out_x, out_y.max(1.0));
    }

    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        sink.BeginFigure(
            pt(displaced[0].0, displaced[0].1),
            if closed {
                D2D1_FIGURE_BEGIN_FILLED
            } else {
                D2D1_FIGURE_BEGIN_HOLLOW
            },
        );
        for i in 0..n {
            let p0 = displaced[(i + n - 1) % n];
            let p1 = displaced[i];
            let p2 = displaced[(i + 1) % n];
            let p3 = displaced[(i + 2) % n];
            let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, (p1.1 + (p2.1 - p0.1) / 6.0).max(1.0));
            let c2 = (p2.0 - (p3.0 - p1.0) / 6.0, (p2.1 - (p3.1 - p1.1) / 6.0).max(1.0));
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: pt(c1.0, c1.1),
                point2: pt(c2.0, c2.1),
                point3: pt(p2.0, p2.1),
            });
        }
        sink.EndFigure(if closed {
            D2D1_FIGURE_END_CLOSED
        } else {
            D2D1_FIGURE_END_OPEN
        });
        sink.Close()?;
        Ok(path.into())
    }
}

#[inline]
fn pt(x: f32, y: f32) -> windows_numerics::Vector2 {
    windows_numerics::Vector2::new(x, y)
}

thread_local! {
    static WIC_FACTORY_TLS: std::cell::RefCell<Option<IWICImagingFactory>> =
        const { std::cell::RefCell::new(None) };
}

fn with_wic_factory<T>(f: impl FnOnce(&IWICImagingFactory) -> Option<T>) -> Option<T> {
    WIC_FACTORY_TLS.with(|slot| {
        if slot.borrow().is_none() {
            let fac: IWICImagingFactory = unsafe {
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?
            };
            *slot.borrow_mut() = Some(fac);
        }
        let guard = slot.borrow();
        let fac = guard.as_ref()?;
        f(fac)
    })
}

/// Decodes encoded PNG/JPG/BMP/WEBP image bytes via Windows Imaging Component (WIC) into a Direct2D bitmap.
pub fn decode_bitmap_from_bytes(
    rt: &ID2D1RenderTarget,
    bytes: &[u8],
) -> Option<ID2D1Bitmap> {
    if bytes.is_empty() {
        return None;
    }
    with_wic_factory(|wic| unsafe {
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;
        rt.CreateBitmapFromWicBitmap(&conv, None).ok()
    })
}

/// Extracts a vibrant dominant ambient RGB accent color from encoded album artwork bytes.
/// Returns `None` if decoding fails or the image is completely empty.
pub fn extract_dominant_ambient_color(bytes: &[u8]) -> Option<(u8, u8, u8)> {
    if bytes.is_empty() {
        return None;
    }
    with_wic_factory(|wic| unsafe {
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;

        let mut w = 0u32;
        let mut h = 0u32;
        conv.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return None;
        }
        let stride = w * 4;
        let mut pixels = vec![0u8; (stride * h) as usize];
        conv.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;

        let step_x = (w / 16).max(1);
        let step_y = (h / 16).max(1);
        let mut sum_r = 0.0_f32;
        let mut sum_g = 0.0_f32;
        let mut sum_b = 0.0_f32;
        let mut sum_w = 0.0_f32;

        let mut y = 0;
        while y < h {
            let mut x = 0;
            while x < w {
                let idx = ((y * w + x) * 4) as usize;
                let b = pixels[idx] as f32;
                let g = pixels[idx + 1] as f32;
                let r = pixels[idx + 2] as f32;
                let a = pixels[idx + 3] as f32;
                if a > 128.0 {
                    // Undo premultiplication approximately
                    let scale = (255.0 / a).min(2.0);
                    let ur = (r * scale).min(255.0);
                    let ug = (g * scale).min(255.0);
                    let ub = (b * scale).min(255.0);
                    let max_c = ur.max(ug).max(ub);
                    let min_c = ur.min(ug).min(ub);
                    let sat = if max_c > 1.0 {
                        (max_c - min_c) / max_c
                    } else {
                        0.0
                    };
                    let lum = (0.299 * ur + 0.587 * ug + 0.114 * ub) / 255.0;
                    if lum > 0.06 && lum < 0.94 {
                        let weight = (sat * sat * 2.5 + 0.06) * (1.15 - (lum - 0.5).abs());
                        sum_r += ur * weight;
                        sum_g += ug * weight;
                        sum_b += ub * weight;
                        sum_w += weight;
                    }
                }
                x += step_x;
            }
            y += step_y;
        }

        if sum_w <= 0.001 {
            return None;
        }
        let mut r = sum_r / sum_w;
        let mut g = sum_g / sum_w;
        let mut b = sum_b / sum_w;

        // Ensure glow stays rich & luminous rather than murky dark grey
        let max_c = r.max(g).max(b).max(1.0);
        if max_c < 165.0 {
            let boost = 165.0 / max_c;
            r = (r * boost).min(255.0);
            g = (g * boost).min(255.0);
            b = (b * boost).min(255.0);
        }
        Some((r.round() as u8, g.round() as u8, b.round() as u8))
    })
}

/// Extracts 4 spatial quadrant vibrant colors from album artwork bytes for a liquid color mesh.
pub fn extract_album_palette(bytes: &[u8]) -> Option<[(u8, u8, u8); 4]> {
    if bytes.is_empty() {
        return None;
    }
    with_wic_factory(|wic| unsafe {
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;

        let mut w = 0u32;
        let mut h = 0u32;
        conv.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return None;
        }
        let stride = w * 4;
        let mut pixels = vec![0u8; (stride * h) as usize];
        conv.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;

        let mut sums = [(0.0f32, 0.0f32, 0.0f32, 0.0f32); 4];
        let step_x = (w / 24).max(1);
        let step_y = (h / 24).max(1);
        let half_w = w / 2;
        let half_h = h / 2;

        let mut y = 0;
        while y < h {
            let mut x = 0;
            while x < w {
                let idx = ((y * w + x) * 4) as usize;
                let b = pixels[idx] as f32;
                let g = pixels[idx + 1] as f32;
                let r = pixels[idx + 2] as f32;
                let a = pixels[idx + 3] as f32;
                if a > 128.0 {
                    let scale = (255.0 / a).min(2.0);
                    let ur = (r * scale).min(255.0);
                    let ug = (g * scale).min(255.0);
                    let ub = (b * scale).min(255.0);
                    let max_c = ur.max(ug).max(ub);
                    let min_c = ur.min(ug).min(ub);
                    let sat = if max_c > 1.0 { (max_c - min_c) / max_c } else { 0.0 };
                    let lum = (0.299 * ur + 0.587 * ug + 0.114 * ub) / 255.0;
                    if lum > 0.05 && lum < 0.95 {
                        let q = (if y >= half_h { 2 } else { 0 }) + (if x >= half_w { 1 } else { 0 });
                        let weight = (sat * sat * 2.8 + 0.08) * (1.2 - (lum - 0.5).abs());
                        sums[q].0 += ur * weight;
                        sums[q].1 += ug * weight;
                        sums[q].2 += ub * weight;
                        sums[q].3 += weight;
                    }
                }
                x += step_x;
            }
            y += step_y;
        }

        let fallback = extract_dominant_ambient_color(bytes).unwrap_or((88, 128, 224));
        let mut out = [fallback; 4];
        for (i, (sr, sg, sb, sw)) in sums.into_iter().enumerate() {
            if sw > 0.01 {
                let mut r = sr / sw;
                let mut g = sg / sw;
                let mut b = sb / sw;
                let max_c = r.max(g).max(b).max(1.0);
                if max_c < 150.0 {
                    let boost = 150.0 / max_c;
                    r = (r * boost).min(255.0);
                    g = (g * boost).min(255.0);
                    b = (b * boost).min(255.0);
                }
                out[i] = (r.round() as u8, g.round() as u8, b.round() as u8);
            }
        }
        Some(out)
    })
}

/// Samples a 4-color adaptive palette from the user's current Windows desktop wallpaper.
pub fn sample_desktop_wallpaper_palette() -> Option<[(u8, u8, u8); 4]> {
    let mut path_buf = [0u16; 1024];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path_buf.len() as u32,
            Some(path_buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    let mut path_opt = if ok {
        let nul = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
        let s = String::from_utf16_lossy(&path_buf[..nul]).trim().to_string();
        if s.is_empty() { None } else { Some(std::path::PathBuf::from(s)) }
    } else {
        None
    };

    if path_opt.as_ref().is_none_or(|p| !p.exists()) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let fallback = std::path::PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Themes")
                .join("TranscodedWallpaper");
            if fallback.exists() {
                path_opt = Some(fallback);
            }
        }
    }

    let path = path_opt?;
    let bytes = std::fs::read(&path).ok()?;
    extract_album_palette(&bytes)
}

/// Loads the system shell icon for a file/folder path into a GPU-side Direct2D bitmap.
pub fn load_shell_icon_bitmap(
    rt: &ID2D1RenderTarget,
    path: &std::path::Path,
) -> Option<ID2D1Bitmap> {
    let wpath: Vec<u16> = format!("{}\0", path.display()).encode_utf16().collect();
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        let mut ok = if path.exists() {
            SHGetFileInfoW(
                PCWSTR(wpath.as_ptr()),
                Default::default(),
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            )
        } else {
            0
        };
        if ok == 0 || sfi.hIcon.is_invalid() {
            sfi = SHFILEINFOW::default();
            let attrs = if path.is_dir() {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                FILE_ATTRIBUTE_NORMAL
            };
            ok = SHGetFileInfoW(
                PCWSTR(wpath.as_ptr()),
                attrs,
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
            );
        }
        if ok == 0 || sfi.hIcon.is_invalid() {
            return None;
        }
        let bmp = bitmap_from_hicon(rt, sfi.hIcon);
        let _ = DestroyIcon(sfi.hIcon);
        bmp
    }
}

unsafe fn bitmap_from_hicon(rt: &ID2D1RenderTarget, hicon: HICON) -> Option<ID2D1Bitmap> {
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
    let wic_bmp = wic.CreateBitmapFromHICON(hicon).ok()?;
    let conv = wic.CreateFormatConverter().ok()?;
    conv.Initialize(
        &wic_bmp,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapDitherTypeNone,
        None,
        0.0,
        WICBitmapPaletteTypeMedianCut,
    )
    .ok()?;

    let mut w = 0u32;
    let mut h = 0u32;
    conv.GetSize(&mut w, &mut h).ok()?;
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    conv.CopyPixels(std::ptr::null(), w * 4, &mut pixels).ok()?;

    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
        rt.CreateBitmap(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: w, height: h },
            Some(pixels.as_ptr() as *const _),
            w * 4,
            &props,
        )
        .ok()
}

pub fn is_image_extension(ext_upper: &str) -> bool {
    matches!(
        ext_upper.trim().to_ascii_uppercase().as_str(),
        "PNG" | "JPG" | "JPEG" | "WEBP" | "BMP" | "GIF" | "ICO"
    )
}

/// Decodes and downscales an image file from disk to a tiny GPU-side thumbnail bitmap
/// (`max_dim x max_dim` bounding box) without caching the full raw file bytes in memory.
pub fn decode_scaled_thumbnail_file(
    rt: &ID2D1RenderTarget,
    path: &std::path::Path,
    max_dim: u32,
) -> Option<ID2D1Bitmap> {
    let wpath: Vec<u16> = format!("{}\0", path.display()).encode_utf16().collect();
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = wic
            .CreateDecoderFromFilename(
                PCWSTR(wpath.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut orig_w = 0u32;
        let mut orig_h = 0u32;
        frame.GetSize(&mut orig_w, &mut orig_h).ok()?;
        if orig_w == 0 || orig_h == 0 || max_dim == 0 {
            return None;
        }
        let scale = (max_dim as f32 / orig_w.max(orig_h) as f32).min(1.0);
        let dst_w = ((orig_w as f32 * scale).round() as u32).max(16);
        let dst_h = ((orig_h as f32 * scale).round() as u32).max(16);

        let scaler = wic.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, dst_w, dst_h, WICBitmapInterpolationModeFant)
            .ok()?;

        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;
        rt.CreateBitmapFromWicBitmap(&conv, None).ok()
    }
}

/// Raw premultiplied 32bpp BGRA pixel buffer decoded off the UI thread for instant D2D upload.
#[derive(Debug, Clone)]
pub struct DecodedBgraImage {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Decodes encoded PNG/JPG/BMP/WEBP bytes via WIC into CPU-side premultiplied 32bpp BGRA pixels
/// (safe to call on background worker threads with COM initialized).
pub fn decode_bytes_to_bgra(bytes: &[u8]) -> Option<DecodedBgraImage> {
    if bytes.is_empty() {
        return None;
    }
    with_wic_factory(|wic| unsafe {
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;
        let mut w = 0u32;
        let mut h = 0u32;
        conv.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > 2048 || h > 2048 {
            return None;
        }
        let stride = w.saturating_mul(4);
        let mut bgra = vec![0u8; (stride as usize).saturating_mul(h as usize)];
        conv.CopyPixels(std::ptr::null(), stride, &mut bgra).ok()?;
        Some(DecodedBgraImage {
            width: w,
            height: h,
            bgra,
        })
    })
}

/// Decodes and downscales an image file on disk into premultiplied 32bpp BGRA pixels off-thread.
pub fn decode_scaled_thumbnail_bgra(
    path: &std::path::Path,
    max_dim: u32,
) -> Option<DecodedBgraImage> {
    if max_dim == 0 {
        return None;
    }
    let wpath: Vec<u16> = format!("{}\0", path.display()).encode_utf16().collect();
    with_wic_factory(|wic| unsafe {
        let decoder = wic
            .CreateDecoderFromFilename(
                PCWSTR(wpath.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut orig_w = 0u32;
        let mut orig_h = 0u32;
        frame.GetSize(&mut orig_w, &mut orig_h).ok()?;
        if orig_w == 0 || orig_h == 0 {
            return None;
        }
        let scale = (max_dim as f32 / orig_w.max(orig_h) as f32).min(1.0);
        let dst_w = ((orig_w as f32 * scale).round() as u32).max(16);
        let dst_h = ((orig_h as f32 * scale).round() as u32).max(16);

        let scaler = wic.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, dst_w, dst_h, WICBitmapInterpolationModeFant)
            .ok()?;

        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;
        let stride = dst_w.saturating_mul(4);
        let mut bgra = vec![0u8; (stride as usize).saturating_mul(dst_h as usize)];
        conv.CopyPixels(std::ptr::null(), stride, &mut bgra).ok()?;
        Some(DecodedBgraImage {
            width: dst_w,
            height: dst_h,
            bgra,
        })
    })
}

/// Loads a file/folder's Windows shell icon into CPU-side premultiplied 32bpp BGRA pixels off-thread.
pub fn decode_shell_icon_bgra(path: &std::path::Path) -> Option<DecodedBgraImage> {
    let wpath: Vec<u16> = format!("{}\0", path.display()).encode_utf16().collect();
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        let mut ok = if path.exists() {
            SHGetFileInfoW(
                PCWSTR(wpath.as_ptr()),
                Default::default(),
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            )
        } else {
            0
        };
        if ok == 0 || sfi.hIcon.is_invalid() {
            sfi = SHFILEINFOW::default();
            let attrs = if path.is_dir() {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                FILE_ATTRIBUTE_NORMAL
            };
            ok = SHGetFileInfoW(
                PCWSTR(wpath.as_ptr()),
                attrs,
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
            );
        }
        if ok == 0 || sfi.hIcon.is_invalid() {
            return None;
        }
        let img = with_wic_factory(|wic| {
            let wic_bmp = wic.CreateBitmapFromHICON(sfi.hIcon).ok()?;
            let conv = wic.CreateFormatConverter().ok()?;
            conv.Initialize(
                &wic_bmp,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )
            .ok()?;
            let mut w = 0u32;
            let mut h = 0u32;
            conv.GetSize(&mut w, &mut h).ok()?;
            if w == 0 || h == 0 || w > 512 || h > 512 {
                return None;
            }
            let stride = w.saturating_mul(4);
            let mut bgra = vec![0u8; (stride as usize).saturating_mul(h as usize)];
            conv.CopyPixels(std::ptr::null(), stride, &mut bgra).ok()?;
            Some(DecodedBgraImage {
                width: w,
                height: h,
                bgra,
            })
        });
        let _ = DestroyIcon(sfi.hIcon);
        img
    }
}

/// Decoded BGRA frame from a multi-frame animated GIF or WebP file.
#[derive(Debug, Clone)]
pub struct DecodedAnimFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub delay_ms: u32,
}

#[must_use]
pub fn is_animated_image_extension(ext: &str) -> bool {
    matches!(
        ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str(),
        "gif" | "webp"
    )
}

/// Selects the active frame index for an animated image given per-frame delays and elapsed ms.
#[must_use]
pub fn select_animated_frame_index(delays_ms: &[u32], elapsed_ms: u64) -> usize {
    if delays_ms.is_empty() {
        return 0;
    }
    let total: u64 = delays_ms.iter().map(|&d| (d.max(20)) as u64).sum();
    if total == 0 {
        return 0;
    }
    let mut pos = elapsed_ms % total;
    for (idx, &d) in delays_ms.iter().enumerate() {
        let dur = (d.max(20)) as u64;
        if pos < dur {
            return idx;
        }
        pos -= dur;
    }
    delays_ms.len().saturating_sub(1)
}

/// Decodes up to `max_frames` frames of an animated GIF/WebP image scaled to `max_dim` via WIC.
/// Falls back gracefully to a `100ms` frame delay when frame delay metadata is absent or invalid.
pub fn decode_animated_image_file(
    path: &std::path::Path,
    max_dim: u32,
    max_frames: usize,
) -> Option<Vec<DecodedAnimFrame>> {
    let wpath: Vec<u16> = format!("{}\0", path.display()).encode_utf16().collect();
    let frame_cap = max_frames.clamp(1, 48);
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = wic
            .CreateDecoderFromFilename(
                PCWSTR(wpath.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let count = decoder.GetFrameCount().ok()?.min(frame_cap as u32);
        if count == 0 || max_dim == 0 {
            return None;
        }
        let mut out = Vec::with_capacity(count as usize);
        for idx in 0..count {
            let Ok(frame) = decoder.GetFrame(idx) else {
                continue;
            };
            let mut orig_w = 0u32;
            let mut orig_h = 0u32;
            if frame.GetSize(&mut orig_w, &mut orig_h).is_err() || orig_w == 0 || orig_h == 0 {
                continue;
            }
            let scale = (max_dim as f32 / orig_w.max(orig_h) as f32).min(1.0);
            let dst_w = ((orig_w as f32 * scale).round() as u32).max(16);
            let dst_h = ((orig_h as f32 * scale).round() as u32).max(16);

            let Ok(scaler) = wic.CreateBitmapScaler() else {
                continue;
            };
            if scaler
                .Initialize(&frame, dst_w, dst_h, WICBitmapInterpolationModeFant)
                .is_err()
            {
                continue;
            }
            let Ok(conv) = wic.CreateFormatConverter() else {
                continue;
            };
            if conv
                .Initialize(
                    &scaler,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeMedianCut,
                )
                .is_err()
            {
                continue;
            }
            let stride = dst_w.saturating_mul(4);
            let mut buf = vec![0u8; (stride as usize).saturating_mul(dst_h as usize)];
            if conv.CopyPixels(std::ptr::null(), stride, &mut buf).is_err() {
                continue;
            }

            let mut delay_ms = 100u32;
            if let Ok(meta) = frame.GetMetadataQueryReader() {
                let mut pv = PROPVARIANT::default();
                if meta.GetMetadataByName(w!("/grctlext/Delay"), &mut pv).is_ok() {
                    let ticks = u16::try_from(&pv)
                        .map(|v| v as u32)
                        .or_else(|_| u32::try_from(&pv))
                        .or_else(|_| i32::try_from(&pv).map(|v| v.max(0) as u32))
                        .unwrap_or(10);
                    let ms = ticks.saturating_mul(10);
                    if ms >= 20 {
                        delay_ms = ms.min(2000);
                    }
                    let _ = PropVariantClear(&mut pv);
                }
            }
            out.push(DecodedAnimFrame {
                width: dst_w,
                height: dst_h,
                bgra: buf,
                delay_ms,
            });
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }
}

#[allow(dead_code)]
fn _unused_strings() {
    let _ = w!("MyNotch");
    let _ = s!("MyNotch");
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    };

    #[test]
    fn recognizes_shelf_image_extensions() {
        assert!(is_image_extension("png"));
        assert!(is_image_extension("JPG"));
        assert!(is_image_extension("webp"));
        assert!(!is_image_extension("pdf"));
        assert!(!is_image_extension("txt"));
    }

    #[test]
    fn open_outline_matches_closed_notch_contour_without_top_seam() {
        let factory: ID2D1Factory1 = unsafe {
            D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            )
            .expect("D2D1CreateFactory")
        };
        let closed =
            create_notch_squircle_path(&factory, 320.0, 560.0, 220.0, 18.0, 30.0, 12.0, 0.0, 6.0)
                .expect("closed notch path");
        let open =
            create_notch_open_outline_path(&factory, 320.0, 560.0, 220.0, 18.0, 30.0, 12.0, 0.0, 6.0)
                .expect("open notch outline");
        unsafe {
            let b_closed = closed.GetBounds(None).expect("closed bounds");
            let b_open = open.GetWidenedBounds(1.0, None, None, 0.25).expect("open bounds");
            assert!(
                (b_closed.left - 10.0).abs() < 0.05 && (b_open.left - 10.0).abs() < 0.05,
                "closed_l={}, open_l={}",
                b_closed.left,
                b_open.left
            );
            assert!(
                (b_closed.right - 618.0).abs() < 0.05 && (b_open.right - 618.0).abs() < 0.05,
                "closed_r={}, open_r={}",
                b_closed.right,
                b_open.right
            );
            assert!(
                (b_closed.bottom - 226.0).abs() < 0.05 && (b_open.bottom - 226.0).abs() < 0.6,
                "closed_b={}, open_b={}",
                b_closed.bottom,
                b_open.bottom
            );
            let len_closed = closed.ComputeLength(None, 0.25).expect("closed length");
            let len_open = open.ComputeLength(None, 0.25).expect("open length");
            // Open contour omits the top-edge closing span across (left_outer -> right_outer)
            assert!(
                len_open < len_closed - 500.0,
                "open={len_open}, closed={len_closed}"
            );
        }
    }

    #[test]
    fn floating_island_bounds_match_detached_rect() {
        let factory: ID2D1Factory1 = unsafe {
            D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            )
            .expect("D2D1CreateFactory")
        };
        let island = create_floating_island_path(
            &factory,
            560.0,
            8.0,
            320.0,
            40.0,
            19.0,
            ElasticNotchDeform::default(),
            true,
        )
        .expect("floating island path");
        unsafe {
            let b = island.GetBounds(None).expect("island bounds");
            assert!((b.top - 8.0).abs() < 0.1, "top={}", b.top);
            assert!((b.bottom - 48.0).abs() < 0.1, "bottom={}", b.bottom);
            assert!((b.left - 400.0).abs() < 0.1, "left={}", b.left);
            assert!((b.right - 720.0).abs() < 0.1, "right={}", b.right);
        }
    }
}
