use super::*;

pub(super) fn decode_bytes_bgra(
    wic: &IWICImagingFactory,
    bytes: &[u8],
    label: &str,
) -> Result<(u32, u32, Vec<u8>), String> {
    unsafe {
        let stream = wic
            .CreateStream()
            .map_err(|e| format!("WIC CreateStream: {e}"))?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|e| format!("WIC InitializeFromMemory: {e}"))?;
        let dec = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .map_err(|e| format!("Unsupported image {label}: {e}"))?;
        let frame = dec.GetFrame(0).map_err(|e| format!("GetFrame: {e}"))?;
        let conv = wic
            .CreateFormatConverter()
            .map_err(|e| format!("CreateFormatConverter: {e}"))?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .map_err(|e| format!("Convert BGRA: {e}"))?;
        let mut w = 0u32;
        let mut h = 0u32;
        conv.GetSize(&mut w, &mut h)
            .map_err(|e| format!("GetSize: {e}"))?;
        let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut out)
            .map_err(|e| format!("CopyPixels: {e}"))?;
        Ok((w.max(1), h.max(1), out))
    }
}

pub(super) fn decode_file_bgra(wic: &IWICImagingFactory, path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = fs::read(path).map_err(|e| format!("Read {}: {e}", path.display()))?;
    decode_bytes_bgra(wic, &bytes, &path.display().to_string())
}

pub(super) fn scale_bgra_wic(
    wic: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgra: &[u8],
    nw: u32,
    nh: u32,
) -> Result<Vec<u8>, String> {
    if nw == w && nh == h {
        return Ok(bgra.to_vec());
    }
    unsafe {
        let bmp = wic
            .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, bgra)
            .map_err(|e| format!("CreateBitmap: {e}"))?;
        let scaler = wic
            .CreateBitmapScaler()
            .map_err(|e| format!("CreateScaler: {e}"))?;
        scaler
            .Initialize(&bmp, nw, nh, WICBitmapInterpolationModeHighQualityCubic)
            .map_err(|e| format!("Scaler Init: {e}"))?;
        let mut out = vec![0u8; (nw as usize) * (nh as usize) * 4];
        scaler
            .CopyPixels(std::ptr::null(), nw * 4, &mut out)
            .map_err(|e| format!("Scaler CopyPixels: {e}"))?;
        Ok(out)
    }
}

pub(super) fn encode_bgra_png_alpha(wic: &IWICImagingFactory, w: u32, h: u32, bgra: &[u8]) -> Result<Vec<u8>, String> {
    unsafe {
        let bmp = wic
            .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, bgra)
            .map_err(|e| format!("CreateBitmap PNG: {e}"))?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
            .map_err(|e| format!("Stream: {e}"))?;
        let enc = wic
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .map_err(|e| format!("Encoder PNG: {e}"))?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("Init PNG: {e}"))?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())
            .map_err(|e| format!("NewFrame PNG: {e}"))?;
        let frame = frame.ok_or_else(|| "Missing PNG frame".to_string())?;
        frame.Initialize(None).map_err(|e| format!("Frame Init: {e}"))?;
        frame.SetSize(w, h).map_err(|e| format!("SetSize: {e}"))?;
        let mut pf = GUID_WICPixelFormat32bppBGRA;
        let _ = frame.SetPixelFormat(&mut pf);
        frame.WriteSource(&bmp, std::ptr::null()).map_err(|e| format!("WriteSource: {e}"))?;
        frame.Commit().map_err(|e| format!("Commit frame: {e}"))?;
        enc.Commit().map_err(|e| format!("Commit enc: {e}"))?;
        read_stream_all(&stream)
    }
}

pub(super) fn encode_bgra_jpeg(
    wic: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgra: &[u8],
    quality: u8,
) -> Result<Vec<u8>, String> {
    let mut bgr = vec![0u8; (w as usize) * (h as usize) * 3];
    for (s, d) in bgra.chunks_exact(4).zip(bgr.chunks_exact_mut(3)) {
        d[0] = s[0];
        d[1] = s[1];
        d[2] = s[2];
    }
    unsafe {
        let bmp = wic
            .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat24bppBGR, w * 3, &bgr)
            .map_err(|e| format!("CreateBitmap JPG: {e}"))?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
            .map_err(|e| format!("Stream: {e}"))?;
        let enc = wic
            .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
            .map_err(|e| format!("Encoder JPG: {e}"))?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("Init JPG: {e}"))?;
        let mut frame = None;
        let mut props: Option<IPropertyBag2> = None;
        enc.CreateNewFrame(&mut frame, &mut props)
            .map_err(|e| format!("NewFrame JPG: {e}"))?;
        let frame = frame.ok_or_else(|| "Missing JPG frame".to_string())?;
        if let Some(bag) = props {
            let qf = (quality.clamp(15, 98) as f32) / 100.0;
            let name_w: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let pb = PROPBAG2 {
                pstrName: windows::core::PWSTR(name_w.as_ptr() as *mut _),
                ..Default::default()
            };
            let val = VARIANT::from(qf);
            let _ = bag.Write(1, &pb, &val);
            let _ = frame.Initialize(Some(&bag));
        } else {
            frame.Initialize(None).map_err(|e| format!("Frame Init: {e}"))?;
        }
        frame.SetSize(w, h).map_err(|e| format!("SetSize: {e}"))?;
        frame.WriteSource(&bmp, std::ptr::null()).map_err(|e| format!("WriteSource: {e}"))?;
        frame.Commit().map_err(|e| format!("Commit frame: {e}"))?;
        enc.Commit().map_err(|e| format!("Commit enc: {e}"))?;
        read_stream_all(&stream)
    }
}

pub(super) fn encode_bgra_bmp(wic: &IWICImagingFactory, w: u32, h: u32, bgra: &[u8]) -> Result<Vec<u8>, String> {
    unsafe {
        let bmp = wic
            .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, bgra)
            .map_err(|e| format!("CreateBitmap BMP: {e}"))?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
            .map_err(|e| format!("Stream: {e}"))?;
        let enc = wic
            .CreateEncoder(&GUID_ContainerFormatBmp, std::ptr::null())
            .map_err(|e| format!("Encoder BMP: {e}"))?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("Init BMP: {e}"))?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())
            .map_err(|e| format!("NewFrame BMP: {e}"))?;
        let frame = frame.ok_or_else(|| "Missing BMP frame".to_string())?;
        frame.Initialize(None).map_err(|e| format!("Frame Init: {e}"))?;
        frame.SetSize(w, h).map_err(|e| format!("SetSize: {e}"))?;
        frame.WriteSource(&bmp, std::ptr::null()).map_err(|e| format!("WriteSource: {e}"))?;
        frame.Commit().map_err(|e| format!("Commit frame: {e}"))?;
        enc.Commit().map_err(|e| format!("Commit enc: {e}"))?;
        read_stream_all(&stream)
    }
}

pub(super) unsafe fn read_stream_all(stream: &windows::Win32::System::Com::IStream) -> Result<Vec<u8>, String> {
    stream
        .Seek(0, STREAM_SEEK_SET, None)
        .map_err(|e| format!("Seek: {e}"))?;
    let mut stat = STATSTG::default();
    stream
        .Stat(&mut stat, STATFLAG_NONAME)
        .map_err(|e| format!("Stat: {e}"))?;
    let sz = stat.cbSize as usize;
    let mut out = vec![0u8; sz];
    let mut read = 0u32;
    let _ = stream.Read(out.as_mut_ptr() as *mut _, sz as u32, Some(&mut read));
    out.truncate(read as usize);
    Ok(out)
}

pub(super) fn encode_bgra_webp(
    wic: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgra: &[u8],
    quality: u8,
) -> Result<Vec<u8>, String> {
    const CLSID_WIC_WEBP_ENCODER: GUID =
        GUID::from_u128(0xD3B86A0E_4E6C_43F2_9E9B_12C8B14BB1A7);
    unsafe {
        let bmp = wic
            .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, bgra)
            .map_err(|e| e.to_string())?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).map_err(|e| e.to_string())?;
        let enc = wic
            .CreateEncoder(&CLSID_WIC_WEBP_ENCODER, std::ptr::null())
            .map_err(|e| e.to_string())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| e.to_string())?;
        let mut frame = None;
        let mut props: Option<IPropertyBag2> = None;
        enc.CreateNewFrame(&mut frame, &mut props)
            .map_err(|e| e.to_string())?;
        let frame = frame.ok_or_else(|| "No WebP frame".to_string())?;
        if let Some(bag) = props {
            let qf = (quality.clamp(15, 98) as f32) / 100.0;
            let name_w: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let pb = PROPBAG2 {
                pstrName: windows::core::PWSTR(name_w.as_ptr() as *mut _),
                ..Default::default()
            };
            let val = VARIANT::from(qf);
            let _ = bag.Write(1, &pb, &val);
            let _ = frame.Initialize(Some(&bag));
        } else {
            frame.Initialize(None).map_err(|e| e.to_string())?;
        }
        frame.SetSize(w, h).map_err(|e| e.to_string())?;
        frame
            .WriteSource(&bmp, std::ptr::null())
            .map_err(|e| e.to_string())?;
        frame.Commit().map_err(|e| e.to_string())?;
        enc.Commit().map_err(|e| e.to_string())?;
        read_stream_all(&stream)
    }
}

pub(super) fn convert_bgra_to_format(
    wic: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgra: &[u8],
    format: ConvertFormat,
    quality: u8,
) -> Result<Vec<u8>, String> {
    match format {
        ConvertFormat::Jpeg => encode_bgra_jpeg(wic, w, h, bgra, quality),
        ConvertFormat::Png => encode_bgra_png_alpha(wic, w, h, bgra),
        ConvertFormat::Bmp => encode_bgra_bmp(wic, w, h, bgra),
        ConvertFormat::Ico => build_ico_from_bgra(wic, w, h, bgra),
        ConvertFormat::Pdf => {
            let jpg = encode_bgra_jpeg(wic, w, h, bgra, quality)?;
            Ok(build_multi_image_pdf(&[(w, h, jpg)]))
        }
        ConvertFormat::Webp => {
            encode_bgra_webp(wic, w, h, bgra, quality)
                .or_else(|_| encode_bgra_png_alpha(wic, w, h, bgra))
        }
    }
}

fn encode_lossy_for_target(
    wic: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgra: &[u8],
    format: ConvertFormat,
    quality: u8,
) -> Result<(Vec<u8>, &'static str), String> {
    if format == ConvertFormat::Webp {
        if let Ok(bytes) = encode_bgra_webp(wic, w, h, bgra, quality) {
            return Ok((bytes, "webp"));
        }
    }
    let bytes = encode_bgra_jpeg(wic, w, h, bgra, quality)?;
    Ok((bytes, "jpg"))
}

pub(super) fn compress_image_bytes_with_ext(
    wic: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgra: &[u8],
    format: ConvertFormat,
    quality: u8,
    target_max_bytes: Option<usize>,
) -> Result<(Vec<u8>, &'static str), String> {
    if format == ConvertFormat::Png && target_max_bytes.is_none() {
        return Ok((encode_bgra_png_alpha(wic, w, h, bgra)?, "png"));
    }

    let eff_fmt = if format == ConvertFormat::Webp {
        ConvertFormat::Webp
    } else {
        ConvertFormat::Jpeg
    };

    let (mut best, mut best_ext) = encode_lossy_for_target(wic, w, h, bgra, eff_fmt, quality)?;
    if let Some(raw_cap) = target_max_bytes {
        // Reserve 2% headroom for filesystem/container rounding when aiming under target MB.
        let cap = (raw_cap.saturating_mul(98) / 100).max(4096);
        if best.len() <= cap {
            return Ok((best, best_ext));
        }

        // 1. Binary search quality in [15..=quality] at native resolution
        let mut lo = 15u8;
        let mut hi = quality.clamp(15, 98);
        let mut found_fit: Option<(Vec<u8>, &'static str)> = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let (cand, ext) = encode_lossy_for_target(wic, w, h, bgra, eff_fmt, mid)?;
            if cand.len() <= cap {
                found_fit = Some((cand, ext));
                if mid == 98 {
                    break;
                }
                lo = mid.saturating_add(1);
            } else {
                best = cand;
                best_ext = ext;
                if mid <= 15 {
                    break;
                }
                hi = mid.saturating_sub(1);
            }
        }
        if let Some(fit) = found_fit {
            return Ok(fit);
        }

        // 2. If minimum quality still exceeds target, progressively scale down + binary search quality
        for scale in [0.80_f64, 0.62, 0.45, 0.30, 0.20] {
            let nw = ((w as f64 * scale).round() as u32).max(32);
            let nh = ((h as f64 * scale).round() as u32).max(32);
            let scaled = scale_bgra_wic(wic, w, h, bgra, nw, nh)?;
            let mut s_lo = 15u8;
            let mut s_hi = 82u8;
            let mut s_fit: Option<(Vec<u8>, &'static str)> = None;
            while s_lo <= s_hi {
                let mid = s_lo + (s_hi - s_lo) / 2;
                let (cand, ext) = encode_lossy_for_target(wic, nw, nh, &scaled, eff_fmt, mid)?;
                if cand.len() <= cap {
                    s_fit = Some((cand, ext));
                    if mid == 82 {
                        break;
                    }
                    s_lo = mid.saturating_add(1);
                } else {
                    best = cand;
                    best_ext = ext;
                    if mid <= 15 {
                        break;
                    }
                    s_hi = mid.saturating_sub(1);
                }
            }
            if let Some(fit) = s_fit {
                return Ok(fit);
            }
        }
    }
    Ok((best, best_ext))
}

#[allow(dead_code)]
pub(super) fn compress_image_bytes(
    wic: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgra: &[u8],
    format: ConvertFormat,
    quality: u8,
    target_max_bytes: Option<usize>,
) -> Result<Vec<u8>, String> {
    compress_image_bytes_with_ext(wic, w, h, bgra, format, quality, target_max_bytes)
        .map(|(b, _)| b)
}

pub(super) fn compute_resize_dims(
    w: u32,
    h: u32,
    pct: u32,
    req_w: Option<u32>,
    req_h: Option<u32>,
    lock_aspect: bool,
) -> (u32, u32) {
    let w = w.max(1);
    let h = h.max(1);
    match (req_w, req_h) {
        (Some(tw), Some(th)) if !lock_aspect => (tw.clamp(8, 8192), th.clamp(8, 8192)),
        (Some(tw), _) => {
            let nw = tw.clamp(8, 8192);
            let nh = if lock_aspect {
                ((h as f64) * (nw as f64 / w as f64)).round().clamp(8.0, 8192.0) as u32
            } else {
                h
            };
            (nw, nh)
        }
        (None, Some(th)) => {
            let nh = th.clamp(8, 8192);
            let nw = if lock_aspect {
                ((w as f64) * (nh as f64 / h as f64)).round().clamp(8.0, 8192.0) as u32
            } else {
                w
            };
            (nw, nh)
        }
        (None, None) => {
            let s = (pct.clamp(10, 200) as f64) / 100.0;
            (
                ((w as f64 * s).round() as u32).clamp(8, 8192),
                ((h as f64 * s).round() as u32).clamp(8, 8192),
            )
        }
    }
}

pub fn apply_rotate_bgra(w: u32, h: u32, bgra: &[u8], op: RotateOp) -> (u32, u32, Vec<u8>) {
    let wu = w as usize;
    let hu = h as usize;
    let mut out = vec![0u8; wu * hu * 4];
    match op {
        RotateOp::Cw90 => {
            let nw = hu;
            for y in 0..hu {
                for x in 0..wu {
                    let s = (y * wu + x) * 4;
                    let nx = hu - 1 - y;
                    let ny = x;
                    let d = (ny * nw + nx) * 4;
                    out[d..d + 4].copy_from_slice(&bgra[s..s + 4]);
                }
            }
            (h, w, out)
        }
        RotateOp::Ccw90 => {
            let nw = hu;
            for y in 0..hu {
                for x in 0..wu {
                    let s = (y * wu + x) * 4;
                    let nx = y;
                    let ny = wu - 1 - x;
                    let d = (ny * nw + nx) * 4;
                    out[d..d + 4].copy_from_slice(&bgra[s..s + 4]);
                }
            }
            (h, w, out)
        }
        RotateOp::Rot180 => {
            for y in 0..hu {
                for x in 0..wu {
                    let s = (y * wu + x) * 4;
                    let d = ((hu - 1 - y) * wu + (wu - 1 - x)) * 4;
                    out[d..d + 4].copy_from_slice(&bgra[s..s + 4]);
                }
            }
            (w, h, out)
        }
        RotateOp::FlipH => {
            for y in 0..hu {
                for x in 0..wu {
                    let s = (y * wu + x) * 4;
                    let d = (y * wu + (wu - 1 - x)) * 4;
                    out[d..d + 4].copy_from_slice(&bgra[s..s + 4]);
                }
            }
            (w, h, out)
        }
        RotateOp::FlipV => {
            for y in 0..hu {
                let s = y * wu * 4;
                let d = (hu - 1 - y) * wu * 4;
                out[d..d + wu * 4].copy_from_slice(&bgra[s..s + wu * 4]);
            }
            (w, h, out)
        }
    }
}

/// Pure-local corner-seeded flood-fill + color-distance segmentation with soft edge feathering.
pub fn remove_background_local(w: u32, h: u32, bgra: &[u8], tolerance: u8) -> Vec<u8> {
    let wu = w as usize;
    let hu = h as usize;
    let mut out = bgra.to_vec();
    if wu == 0 || hu == 0 {
        return out;
    }

    // Estimate dominant border background color from 4 corners + edge midpoints
    let sample_pts = [
        (0usize, 0usize),
        (wu - 1, 0),
        (0, hu - 1),
        (wu - 1, hu - 1),
        (wu / 2, 0),
        (wu / 2, hu - 1),
        (0, hu / 2),
        (wu - 1, hu / 2),
    ];
    let mut sum_b = 0f32;
    let mut sum_g = 0f32;
    let mut sum_r = 0f32;
    for &(sx, sy) in &sample_pts {
        let p = (sy * wu + sx) * 4;
        sum_b += bgra[p] as f32;
        sum_g += bgra[p + 1] as f32;
        sum_r += bgra[p + 2] as f32;
    }
    let n = sample_pts.len() as f32;
    let bg_b = sum_b / n;
    let bg_g = sum_g / n;
    let bg_r = sum_r / n;
    let thr = (tolerance as f32).clamp(10.0, 120.0);
    let thr2 = thr * thr * 3.0;

    let mut is_bg = vec![false; wu * hu];
    let mut queue = VecDeque::new();

    let matches_bg = |idx: usize| -> bool {
        let p = idx * 4;
        let db = bgra[p] as f32 - bg_b;
        let dg = bgra[p + 1] as f32 - bg_g;
        let dr = bgra[p + 2] as f32 - bg_r;
        (db * db + dg * dg + dr * dr) <= thr2
    };

    for x in 0..wu {
        for y in [0usize, hu - 1] {
            let idx = y * wu + x;
            if !is_bg[idx] && matches_bg(idx) {
                is_bg[idx] = true;
                queue.push_back((x, y));
            }
        }
    }
    for y in 0..hu {
        for x in [0usize, wu - 1] {
            let idx = y * wu + x;
            if !is_bg[idx] && matches_bg(idx) {
                is_bg[idx] = true;
                queue.push_back((x, y));
            }
        }
    }

    while let Some((cx, cy)) = queue.pop_front() {
        let neighbors = [
            (cx.wrapping_sub(1), cy),
            (cx + 1, cy),
            (cx, cy.wrapping_sub(1)),
            (cx, cy + 1),
        ];
        for (nx, ny) in neighbors {
            if nx < wu && ny < hu {
                let nidx = ny * wu + nx;
                if !is_bg[nidx] && matches_bg(nidx) {
                    is_bg[nidx] = true;
                    queue.push_back((nx, ny));
                }
            }
        }
    }

    for i in 0..wu * hu {
        if is_bg[i] {
            out[i * 4 + 3] = 0;
        }
    }

    // Soft 1px alpha feather on foreground pixels touching transparent background
    let mut feather = out.clone();
    for y in 1..hu.saturating_sub(1) {
        for x in 1..wu.saturating_sub(1) {
            let idx = y * wu + x;
            if is_bg[idx] {
                continue;
            }
            let bg_adj = [
                is_bg[idx - 1],
                is_bg[idx + 1],
                is_bg[idx - wu],
                is_bg[idx + wu],
            ]
            .into_iter()
            .filter(|&b| b)
            .count();
            if bg_adj > 0 {
                let a = (out[idx * 4 + 3] as f32) * (1.0 - (bg_adj as f32) * 0.16);
                feather[idx * 4 + 3] = a.round().clamp(40.0, 255.0) as u8;
            }
        }
    }
    feather
}

pub(super) fn generate_live_image_preview_bgra_with_wic(
    wic: &IWICImagingFactory,
    src_w: u32,
    src_h: u32,
    src_bgra: &[u8],
    opts: &TransformOptions,
) -> Option<(u32, u32, Vec<u8>)> {
    if src_w == 0 || src_h == 0 || src_bgra.len() < (src_w as usize) * (src_h as usize) * 4 {
        return None;
    }
    match opts.tool {
        TransformTool::Rotate => Some(apply_rotate_bgra(src_w, src_h, src_bgra, opts.rotate_op)),
        TransformTool::RemoveBg => Some((
            src_w,
            src_h,
            remove_background_local(src_w, src_h, src_bgra, opts.bg_tolerance),
        )),
        TransformTool::Compress | TransformTool::Convert => {
            if opts.tool == TransformTool::Compress && opts.format == ConvertFormat::Png {
                return Some((src_w, src_h, src_bgra.to_vec()));
            }
            if opts.tool == TransformTool::Convert
                && !matches!(opts.format, ConvertFormat::Jpeg | ConvertFormat::Webp | ConvertFormat::Pdf)
            {
                return Some((src_w, src_h, src_bgra.to_vec()));
            }
            let jpg = encode_bgra_jpeg(wic, src_w, src_h, src_bgra, opts.quality).ok()?;
            decode_bytes_bgra(wic, &jpg, "live_preview").ok()
        }
        TransformTool::Resize => {
            let pct = (opts.resize_pct as f64 / 100.0).clamp(0.1, 2.0);
            let dw = ((src_w as f64 * pct).round() as u32).clamp(12, 640);
            let dh = ((src_h as f64 * pct).round() as u32).clamp(12, 640);
            let scaled = scale_bgra_wic(wic, src_w, src_h, src_bgra, dw, dh).ok()?;
            Some((dw, dh, scaled))
        }
        _ => Some((src_w, src_h, src_bgra.to_vec())),
    }
}

pub(super) fn build_ico_from_bgra(
    wic: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgra: &[u8],
) -> Result<Vec<u8>, String> {
    let max_dim = w.max(h).max(1);
    let (iw, ih, ibgra) = if max_dim > 256 {
        let scale = 256.0 / max_dim as f64;
        let nw = ((w as f64 * scale).round() as u32).clamp(16, 256);
        let nh = ((h as f64 * scale).round() as u32).clamp(16, 256);
        (nw, nh, scale_bgra_wic(wic, w, h, bgra, nw, nh)?)
    } else {
        (w, h, bgra.to_vec())
    };
    let png = encode_bgra_png_alpha(wic, iw, ih, &ibgra)?;
    let mut out = Vec::with_capacity(22 + png.len());
    // ICONDIR header
    out.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    // ICONDIRENTRY
    out.push(if iw >= 256 { 0 } else { iw as u8 });
    out.push(if ih >= 256 { 0 } else { ih as u8 });
    out.push(0); // color count
    out.push(0); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // color planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bpp
    out.extend_from_slice(&(png.len() as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes()); // offset of PNG payload
    out.extend_from_slice(&png);
    Ok(out)
}

pub fn build_multi_image_pdf(pages: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut buf: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets: Vec<usize> = vec![0]; // object 0 unused

    let page_count = pages.len();
    // Object 1: Catalog
    // Object 2: Pages
    // Per page i (0..page_count):
    //   obj 3 + i*3 + 0: Page
    //   obj 3 + i*3 + 1: Contents stream
    //   obj 3 + i*3 + 2: Image XObject (/Im{i})
    let push_obj = |buf: &mut Vec<u8>, offsets: &mut Vec<usize>, id: usize, body: &[u8]| {
        offsets.push(buf.len());
        let _ = write!(buf, "{id} 0 obj\n");
        buf.extend_from_slice(body);
        buf.extend_from_slice(b"\nendobj\n");
    };

    push_obj(&mut buf, &mut offsets, 1, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = (0..page_count).map(|i| format!("{} 0 R", 3 + i * 3)).collect();
    let pages_dict = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), page_count);
    push_obj(&mut buf, &mut offsets, 2, pages_dict.as_bytes());

    for (i, (w, h, jpg)) in pages.iter().enumerate() {
        let page_id = 3 + i * 3;
        let cont_id = page_id + 1;
        let img_id = page_id + 2;
        let pw = (*w as f64 * 72.0 / 96.0).max(72.0);
        let ph = (*h as f64 * 72.0 / 96.0).max(72.0);

        let page_body = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im{i} {img_id} 0 R >> >> /Contents {cont_id} 0 R >>"
        );
        push_obj(&mut buf, &mut offsets, page_id, page_body.as_bytes());

        let cmd = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /Im{i} Do Q\n");
        let cont_body = format!("<< /Length {} >>\nstream\n{cmd}endstream", cmd.len());
        push_obj(&mut buf, &mut offsets, cont_id, cont_body.as_bytes());

        let img_hdr = format!(
            "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            jpg.len()
        );
        let mut img_obj = Vec::with_capacity(img_hdr.len() + jpg.len() + 16);
        img_obj.extend_from_slice(img_hdr.as_bytes());
        img_obj.extend_from_slice(jpg);
        img_obj.extend_from_slice(b"\nendstream");
        push_obj(&mut buf, &mut offsets, img_id, &img_obj);
    }

    let xref_offset = buf.len();
    let _ = write!(buf, "xref\n0 {}\n0000000000 65535 f \n", offsets.len());
    for &off in &offsets[1..] {
        let _ = write!(buf, "{off:010} 00000 n \n");
    }
    let _ = write!(
        buf,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
        offsets.len()
    );
    buf
}

pub(super) fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

pub fn build_zip_from_entries(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    let mut count = 0u16;

    for (name, data) in entries {
        let name_b = name.as_bytes();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let local_offset = out.len() as u32;

        // Local file header (STORE)
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        out.extend_from_slice(&0u16.to_le_bytes()); // compression 0 (STORE)
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_b);
        out.extend_from_slice(data);

        // Central directory header
        cd.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0x0800u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0x5421u16.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&size.to_le_bytes());
        cd.extend_from_slice(&size.to_le_bytes());
        cd.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&local_offset.to_le_bytes());
        cd.extend_from_slice(name_b);

        count = count.saturating_add(1);
    }

    if count == 0 {
        return Err("No readable files for ZIP archive".into());
    }

    let cd_offset = out.len() as u32;
    let cd_size = cd.len() as u32;
    out.extend_from_slice(&cd);

    // End of central directory
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

pub fn build_zip_archive(
    files: &[PathBuf],
    on_progress: &impl Fn(f32, &str),
) -> Result<Vec<u8>, String> {
    let mut loaded: Vec<(String, Vec<u8>)> = Vec::new();
    for (i, path) in files.iter().enumerate() {
        on_progress(0.2 + 0.65 * (i as f32 / files.len().max(1) as f32), "Adding to ZIP...");
        let Ok(data) = fs::read(path) else {
            continue;
        };
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("file.bin")
            .to_string();
        loaded.push((name, data));
    }
    let refs: Vec<(&str, &[u8])> = loaded.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    build_zip_from_entries(&refs)
}

/// Generates a crisp 240×160 gradient sample PNG for Transform Studio & Test Lab previews.
pub fn write_sample_studio_png(dst: &Path) -> Result<(), String> {
    let w = 240u32;
    let h = 160u32;
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let p = ((y * w + x) * 4) as usize;
            let dx = x as f32 - 120.0;
            let dy = y as f32 - 80.0;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist < 44.0 {
                // Bright foreground badge
                bgra[p] = 245;
                bgra[p + 1] = 160;
                bgra[p + 2] = 99;
                bgra[p + 3] = 255;
            } else {
                // Uniform light slate background so RemoveBG isolates center cleanly
                bgra[p] = 242;
                bgra[p + 1] = 242;
                bgra[p + 2] = 246;
                bgra[p + 3] = 255;
            }
        }
    }
    let png = crate::win32::ocr::bgra_to_png_bytes(w, h, &bgra)?;
    if let Some(parent) = dst.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut f = File::create(dst).map_err(|e| format!("Write sample PNG failed: {e}"))?;
    f.write_all(&png).map_err(|e| format!("Write sample PNG failed: {e}"))?;
    Ok(())
}

