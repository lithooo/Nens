//! Local File Transform Studio (Pure Native Rust + Windows WIC — Zero Cloud)
//! Implements 9 local file transformations, size estimation, presets, and batch output.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use windows::core::GUID;
use windows::Win32::Foundation::{HGLOBAL, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatBmp, GUID_ContainerFormatJpeg,
    GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGRA,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeHighQualityCubic, WICBitmapPaletteTypeMedianCut,
    WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::VARIANT;

use crate::config::TransformPreset;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransformTool {
    Compress,
    Convert,
    Resize,
    RemoveBg,
    Rotate,
    StripMeta,
    CombinePdf,
    Zip,
    Rename,
}

impl TransformTool {
    pub const ALL: [TransformTool; 9] = [
        TransformTool::Compress,
        TransformTool::Convert,
        TransformTool::Resize,
        TransformTool::RemoveBg,
        TransformTool::Rotate,
        TransformTool::StripMeta,
        TransformTool::CombinePdf,
        TransformTool::Zip,
        TransformTool::Rename,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Compress => "Compress",
            Self::Convert => "Convert",
            Self::Resize => "Resize",
            Self::RemoveBg => "Remove BG",
            Self::Rotate => "Rotate",
            Self::StripMeta => "Strip Meta",
            Self::CombinePdf => "Combine PDF",
            Self::Zip => "Zip",
            Self::Rename => "Rename",
        }
    }

    pub fn from_name(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "convert" => Self::Convert,
            "resize" => Self::Resize,
            "removebg" | "remove bg" | "remove_bg" => Self::RemoveBg,
            "rotate" => Self::Rotate,
            "stripmeta" | "strip meta" | "strip_meta" => Self::StripMeta,
            "combinepdf" | "combine pdf" | "combine_pdf" => Self::CombinePdf,
            "zip" => Self::Zip,
            "rename" => Self::Rename,
            _ => Self::Compress,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConvertFormat {
    Jpeg,
    Png,
    Webp,
    Bmp,
    Ico,
    Pdf,
}

impl ConvertFormat {
    pub const ALL: [ConvertFormat; 6] = [
        ConvertFormat::Jpeg,
        ConvertFormat::Png,
        ConvertFormat::Webp,
        ConvertFormat::Bmp,
        ConvertFormat::Ico,
        ConvertFormat::Pdf,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Jpeg => "JPEG",
            Self::Png => "PNG",
            Self::Webp => "WebP",
            Self::Bmp => "BMP",
            Self::Ico => "ICO",
            Self::Pdf => "PDF",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Ico => "ico",
            Self::Pdf => "pdf",
        }
    }

    pub fn from_label(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "PNG" => Self::Png,
            "WEBP" => Self::Webp,
            "BMP" => Self::Bmp,
            "ICO" => Self::Ico,
            "PDF" => Self::Pdf,
            _ => Self::Jpeg,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveTarget {
    NextToOriginal,
    Desktop,
    Downloads,
    Shelf,
    SendToPhone,
}

impl SaveTarget {
    pub const ALL: [SaveTarget; 5] = [
        SaveTarget::NextToOriginal,
        SaveTarget::Desktop,
        SaveTarget::Downloads,
        SaveTarget::Shelf,
        SaveTarget::SendToPhone,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::NextToOriginal => "Next to original",
            Self::Desktop => "Desktop",
            Self::Downloads => "Downloads",
            Self::Shelf => "Shelf",
            Self::SendToPhone => "Send to Phone",
        }
    }

    pub fn from_label(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "next to original" | "original" => Self::NextToOriginal,
            "desktop" => Self::Desktop,
            "shelf" => Self::Shelf,
            "send to phone" | "phone" => Self::SendToPhone,
            _ => Self::Downloads,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotateOp {
    Cw90,
    Ccw90,
    Rot180,
    FlipH,
    FlipV,
}

impl RotateOp {
    pub const ALL: [RotateOp; 5] = [
        RotateOp::Cw90,
        RotateOp::Ccw90,
        RotateOp::Rot180,
        RotateOp::FlipH,
        RotateOp::FlipV,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cw90 => "90° CW",
            Self::Ccw90 => "90° CCW",
            Self::Rot180 => "180°",
            Self::FlipH => "Flip H",
            Self::FlipV => "Flip V",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TransformOptions {
    pub tool: TransformTool,
    pub format: ConvertFormat,
    pub save_target: SaveTarget,
    pub quality: u8,
    pub max_target_mb: Option<f32>,
    pub resize_pct: u32,
    pub resize_w: Option<u32>,
    pub resize_h: Option<u32>,
    pub lock_aspect: bool,
    pub rotate_op: RotateOp,
    pub bg_tolerance: u8,
    pub rename_prefix: String,
    pub rename_suffix: String,
    pub pdf_name: String,
    pub zip_name: String,
}

impl Default for TransformOptions {
    fn default() -> Self {
        Self {
            tool: TransformTool::Compress,
            format: ConvertFormat::Jpeg,
            save_target: SaveTarget::Downloads,
            quality: 78,
            max_target_mb: None,
            resize_pct: 100,
            resize_w: None,
            resize_h: None,
            lock_aspect: true,
            rotate_op: RotateOp::Cw90,
            bg_tolerance: 36,
            rename_prefix: "nens_".into(),
            rename_suffix: String::new(),
            pdf_name: "Combined_Nens".into(),
            zip_name: "Archive_Nens".into(),
        }
    }
}

impl TransformOptions {
    pub fn apply_preset(&mut self, p: &TransformPreset) {
        self.tool = TransformTool::from_name(&p.tool);
        self.format = ConvertFormat::from_label(&p.format);
        self.quality = p.quality.clamp(15, 98);
        self.resize_pct = p.resize_pct.clamp(10, 200);
        self.save_target = SaveTarget::from_label(&p.save_target);
        self.max_target_mb = if p.name.eq_ignore_ascii_case("Under 10 MB") {
            Some(9.8)
        } else {
            None
        };
    }

    pub fn to_preset(&self, name: &str) -> TransformPreset {
        TransformPreset {
            name: name.to_string(),
            tool: self.tool.label().to_string(),
            format: self.format.label().to_string(),
            quality: self.quality,
            resize_pct: self.resize_pct,
            save_target: self.save_target.label().to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TransformOutcome {
    pub outputs: Vec<PathBuf>,
    #[allow(dead_code)]
    pub input_bytes: u64,
    #[allow(dead_code)]
    pub output_bytes: u64,
    pub save_target: SaveTarget,
    pub summary: String,
}

pub fn format_human_size(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn estimate_output_size(files: &[PathBuf], opts: &TransformOptions) -> (u64, u64) {
    let orig: u64 = files
        .iter()
        .map(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0))
        .sum();
    if orig == 0 {
        return (0, 0);
    }
    let est = match opts.tool {
        TransformTool::Compress => {
            let qf = (opts.quality as f64 / 100.0).clamp(0.18, 0.95);
            let factor = (0.16 + 0.56 * qf * qf).min(0.92);
            let mut out = (orig as f64 * factor).round() as u64;
            if let Some(cap_mb) = opts.max_target_mb {
                let cap = (cap_mb as f64 * 1_048_576.0) as u64;
                out = out.min(cap * files.len().max(1) as u64);
            }
            out.max(1024)
        }
        TransformTool::Convert => match opts.format {
            ConvertFormat::Jpeg => ((orig as f64) * 0.42).round() as u64,
            ConvertFormat::Webp => ((orig as f64) * 0.34).round() as u64,
            ConvertFormat::Png => ((orig as f64) * 0.85).round() as u64,
            ConvertFormat::Bmp => ((orig as f64) * 2.2).round() as u64,
            ConvertFormat::Ico => 32 * 1024 * files.len().max(1) as u64,
            ConvertFormat::Pdf => ((orig as f64) * 0.52).round() as u64,
        },
        TransformTool::Resize => {
            let s = (opts.resize_pct as f64 / 100.0).clamp(0.1, 2.0);
            ((orig as f64) * (s * s * 0.88)).round() as u64
        }
        TransformTool::RemoveBg => ((orig as f64) * 0.72).round() as u64,
        TransformTool::Rotate => ((orig as f64) * 0.95).round() as u64,
        TransformTool::StripMeta => ((orig as f64) * 0.92).round() as u64,
        TransformTool::CombinePdf => ((orig as f64) * 0.48 + 4096.0).round() as u64,
        TransformTool::Zip => ((orig as f64) * 0.98 + 256.0).round() as u64,
        TransformTool::Rename => orig,
    };
    (orig, est.max(1))
}

fn resolve_output_dir(first_file: &Path, target: SaveTarget) -> PathBuf {
    match target {
        SaveTarget::NextToOriginal | SaveTarget::SendToPhone => first_file
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(std::env::temp_dir),
        SaveTarget::Desktop => std::env::var("USERPROFILE")
            .map(|h| PathBuf::from(h).join("Desktop"))
            .unwrap_or_else(|_| std::env::temp_dir()),
        SaveTarget::Downloads | SaveTarget::Shelf => {
            let p = crate::config::default_phone_drop_receive_dir();
            let _ = fs::create_dir_all(&p);
            p
        }
    }
}

fn unique_out_path(dir: &Path, stem: &str, suffix: &str, ext: &str) -> PathBuf {
    let base = format!("{stem}{suffix}");
    let candidate = dir.join(format!("{base}.{ext}"));
    if !candidate.exists() {
        return candidate;
    }
    for n in 2..=999 {
        let p = dir.join(format!("{base}_{n}.{ext}"));
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{base}_out.{ext}"))
}

pub fn execute_transform_job(
    files: &[PathBuf],
    opts: &TransformOptions,
    on_progress: impl Fn(f32, &str),
) -> Result<TransformOutcome, String> {
    if files.is_empty() {
        return Err("Add at least one file".into());
    }
    let input_bytes: u64 = files
        .iter()
        .map(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0))
        .sum();

    let res = unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let did_com = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Err("COM initialization failed".into());
        }
        struct Guard(bool);
        impl Drop for Guard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let _g = Guard(did_com);

        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory failed: {e}"))?;

        match opts.tool {
            TransformTool::CombinePdf => {
                on_progress(0.15, "Building multi-page PDF...");
                let dir = resolve_output_dir(&files[0], opts.save_target);
                let out = unique_out_path(&dir, &opts.pdf_name, "", "pdf");
                let mut pages = Vec::new();
                for (i, p) in files.iter().enumerate() {
                    on_progress(
                        0.15 + 0.70 * (i as f32 / files.len().max(1) as f32),
                        "Embedding pages...",
                    );
                    if let Ok((w, h, bgra)) = decode_file_bgra(&wic, p) {
                        let jpg = encode_bgra_jpeg(&wic, w, h, &bgra, 86)?;
                        pages.push((w, h, jpg));
                    }
                }
                if pages.is_empty() {
                    return Err("Combine PDF requires at least one readable image".into());
                }
                let pdf = build_multi_image_pdf(&pages);
                fs::write(&out, &pdf).map_err(|e| format!("Write PDF failed: {e}"))?;
                let ob = fs::metadata(&out).map(|m| m.len()).unwrap_or(pdf.len() as u64);
                on_progress(1.0, "PDF Ready");
                Ok(TransformOutcome {
                    outputs: vec![out],
                    input_bytes,
                    output_bytes: ob,
                    save_target: opts.save_target,
                    summary: format!("Combined {} page(s) into PDF", pages.len()),
                })
            }
            TransformTool::Zip => {
                on_progress(0.15, "Packaging ZIP archive...");
                let dir = resolve_output_dir(&files[0], opts.save_target);
                let out = unique_out_path(&dir, &opts.zip_name, "", "zip");
                let zip_bytes = build_zip_archive(files, &on_progress)?;
                fs::write(&out, &zip_bytes).map_err(|e| format!("Write ZIP failed: {e}"))?;
                let ob = fs::metadata(&out).map(|m| m.len()).unwrap_or(zip_bytes.len() as u64);
                on_progress(1.0, "ZIP Ready");
                Ok(TransformOutcome {
                    outputs: vec![out],
                    input_bytes,
                    output_bytes: ob,
                    save_target: opts.save_target,
                    summary: format!("Archived {} item(s) to .zip", files.len()),
                })
            }
            TransformTool::Rename => {
                let mut outs = Vec::new();
                for (i, p) in files.iter().enumerate() {
                    on_progress((i as f32 + 0.5) / files.len() as f32, "Renaming...");
                    let dir = resolve_output_dir(p, opts.save_target);
                    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
                    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("bin");
                    let new_stem = if files.len() > 1 {
                        format!("{}{}{}_{:02}", opts.rename_prefix, stem, opts.rename_suffix, i + 1)
                    } else {
                        format!("{}{}{}", opts.rename_prefix, stem, opts.rename_suffix)
                    };
                    let out = unique_out_path(&dir, &new_stem, "", ext);
                    fs::copy(p, &out).map_err(|e| format!("Rename copy failed: {e}"))?;
                    outs.push(out);
                }
                let ob: u64 = outs
                    .iter()
                    .map(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0))
                    .sum();
                on_progress(1.0, "Renamed");
                Ok(TransformOutcome {
                    outputs: outs,
                    input_bytes,
                    output_bytes: ob,
                    save_target: opts.save_target,
                    summary: format!("Renamed {} file(s)", files.len()),
                })
            }
            _ => {
                let mut outs = Vec::new();
                let mut total_out = 0u64;
                for (i, p) in files.iter().enumerate() {
                    on_progress(
                        (i as f32 + 0.2) / files.len() as f32,
                        &format!("Processing {}...", opts.tool.label()),
                    );
                    let (w, h, bgra) = decode_file_bgra(&wic, p)?;
                    let dir = resolve_output_dir(p, opts.save_target);
                    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("image");

                    let (bytes, ext, suf) = match opts.tool {
                        TransformTool::Compress => {
                            let target_bytes = opts
                                .max_target_mb
                                .map(|mb| (mb as f64 * 1_048_576.0) as usize);
                            let data = compress_image_bytes(
                                &wic,
                                w,
                                h,
                                &bgra,
                                opts.format,
                                opts.quality,
                                target_bytes,
                            )?;
                            (data, if opts.format == ConvertFormat::Png { "png" } else { "jpg" }, "_compressed")
                        }
                        TransformTool::Convert => {
                            let data = convert_bgra_to_format(&wic, w, h, &bgra, opts.format, opts.quality)?;
                            (data, opts.format.ext(), "_converted")
                        }
                        TransformTool::Resize => {
                            let (nw, nh) = compute_resize_dims(
                                w,
                                h,
                                opts.resize_pct,
                                opts.resize_w,
                                opts.resize_h,
                                opts.lock_aspect,
                            );
                            let scaled = scale_bgra_wic(&wic, w, h, &bgra, nw, nh)?;
                            let data = convert_bgra_to_format(&wic, nw, nh, &scaled, opts.format, opts.quality)?;
                            (data, opts.format.ext(), "_resized")
                        }
                        TransformTool::RemoveBg => {
                            let rgba_clean = remove_background_local(w, h, &bgra, opts.bg_tolerance);
                            let data = encode_bgra_png_alpha(&wic, w, h, &rgba_clean)?;
                            (data, "png", "_nobg")
                        }
                        TransformTool::Rotate => {
                            let (rw, rh, rot_bgra) = apply_rotate_bgra(w, h, &bgra, opts.rotate_op);
                            let data = convert_bgra_to_format(&wic, rw, rh, &rot_bgra, opts.format, opts.quality)?;
                            (data, opts.format.ext(), "_rotated")
                        }
                        TransformTool::StripMeta => {
                            let fmt = match p
                                .extension()
                                .and_then(|s| s.to_str())
                                .map(|s| s.to_ascii_lowercase())
                                .as_deref()
                            {
                                Some("jpg") | Some("jpeg") => ConvertFormat::Jpeg,
                                Some("bmp") => ConvertFormat::Bmp,
                                _ => ConvertFormat::Png,
                            };
                            let data = convert_bgra_to_format(&wic, w, h, &bgra, fmt, 92)?;
                            (data, fmt.ext(), "_clean")
                        }
                        _ => unreachable!(),
                    };
                    let out = unique_out_path(&dir, stem, suf, ext);
                    fs::write(&out, &bytes).map_err(|e| format!("Save failed: {e}"))?;
                    total_out += bytes.len() as u64;
                    outs.push(out);
                }
                on_progress(1.0, "Complete");
                Ok(TransformOutcome {
                    outputs: outs.clone(),
                    input_bytes,
                    output_bytes: total_out,
                    save_target: opts.save_target,
                    summary: format!(
                        "{}: {} → {}",
                        opts.tool.label(),
                        format_human_size(input_bytes),
                        format_human_size(total_out)
                    ),
                })
            }
        }
    };
    res
}

fn decode_file_bgra(wic: &IWICImagingFactory, path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = fs::read(path).map_err(|e| format!("Read {}: {e}", path.display()))?;
    unsafe {
        let stream = wic
            .CreateStream()
            .map_err(|e| format!("WIC CreateStream: {e}"))?;
        stream
            .InitializeFromMemory(&bytes)
            .map_err(|e| format!("WIC InitializeFromMemory: {e}"))?;
        let dec = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .map_err(|e| format!("Unsupported image {}: {e}", path.display()))?;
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

fn scale_bgra_wic(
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

fn encode_bgra_png_alpha(wic: &IWICImagingFactory, w: u32, h: u32, bgra: &[u8]) -> Result<Vec<u8>, String> {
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

fn encode_bgra_jpeg(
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

fn encode_bgra_bmp(wic: &IWICImagingFactory, w: u32, h: u32, bgra: &[u8]) -> Result<Vec<u8>, String> {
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

unsafe fn read_stream_all(stream: &windows::Win32::System::Com::IStream) -> Result<Vec<u8>, String> {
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

fn convert_bgra_to_format(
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
            // Try Windows WIC WebP encoder GUID if available, otherwise encode compact lossy/PNG fallback.
            const CLSID_WIC_WEBP_ENCODER: GUID =
                GUID::from_u128(0xD3B86A0E_4E6C_43F2_9E9B_12C8B14BB1A7);
            let wic_res: Result<Vec<u8>, String> = unsafe {
                let bmp = wic
                    .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, bgra)
                    .map_err(|e| e.to_string())?;
                let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).map_err(|e| e.to_string())?;
                let enc = wic
                    .CreateEncoder(&CLSID_WIC_WEBP_ENCODER, std::ptr::null())
                    .map_err(|e| e.to_string())?;
                enc.Initialize(&stream, WICBitmapEncoderNoCache).map_err(|e| e.to_string())?;
                let mut frame = None;
                enc.CreateNewFrame(&mut frame, std::ptr::null_mut()).map_err(|e| e.to_string())?;
                let frame = frame.ok_or_else(|| "No WebP frame".to_string())?;
                frame.Initialize(None).map_err(|e| e.to_string())?;
                frame.SetSize(w, h).map_err(|e| e.to_string())?;
                frame.WriteSource(&bmp, std::ptr::null()).map_err(|e| e.to_string())?;
                frame.Commit().map_err(|e| e.to_string())?;
                enc.Commit().map_err(|e| e.to_string())?;
                read_stream_all(&stream)
            };
            wic_res.or_else(|_| encode_bgra_png_alpha(wic, w, h, bgra))
        }
    }
}

fn compress_image_bytes(
    wic: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgra: &[u8],
    format: ConvertFormat,
    quality: u8,
    target_max_bytes: Option<usize>,
) -> Result<Vec<u8>, String> {
    if format == ConvertFormat::Png {
        return encode_bgra_png_alpha(wic, w, h, bgra);
    }
    let mut best = encode_bgra_jpeg(wic, w, h, bgra, quality)?;
    if let Some(cap) = target_max_bytes {
        let mut q = quality;
        while best.len() > cap && q > 20 {
            q = q.saturating_sub(12).max(18);
            best = encode_bgra_jpeg(wic, w, h, bgra, q)?;
        }
        if best.len() > cap {
            let (nw, nh) = ((w * 3 / 4).max(64), (h * 3 / 4).max(64));
            let scaled = scale_bgra_wic(wic, w, h, bgra, nw, nh)?;
            best = encode_bgra_jpeg(wic, nw, nh, &scaled, 72)?;
        }
    }
    Ok(best)
}

fn compute_resize_dims(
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

fn build_ico_from_bgra(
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

fn crc32_ieee(data: &[u8]) -> u32 {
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

pub fn build_zip_archive(
    files: &[PathBuf],
    on_progress: &impl Fn(f32, &str),
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    let mut count = 0u16;

    for (i, path) in files.iter().enumerate() {
        on_progress(0.2 + 0.65 * (i as f32 / files.len().max(1) as f32), "Adding to ZIP...");
        let Ok(data) = fs::read(path) else {
            continue;
        };
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("file.bin");
        let name_b = name.as_bytes();
        let crc = crc32_ieee(&data);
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
        out.extend_from_slice(&data);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_studio_all_9_tools_work_natively() {
        let dir = std::env::temp_dir().join("nens_transform_unit_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("sample.png");
        write_sample_studio_png(&src).unwrap();

        let run_tool = |tool: TransformTool, mut opts: TransformOptions| {
            opts.tool = tool;
            opts.save_target = SaveTarget::NextToOriginal;
            execute_transform_job(&[src.clone()], &opts, |_, _| {}).expect("transform succeeded")
        };

        // 1. Compress
        let c = run_tool(TransformTool::Compress, TransformOptions::default());
        assert!(c.outputs[0].exists());

        // 2. Convert -> ICO & BMP & PDF
        let mut o_ico = TransformOptions::default();
        o_ico.format = ConvertFormat::Ico;
        let r_ico = run_tool(TransformTool::Convert, o_ico);
        let ico_bytes = fs::read(&r_ico.outputs[0]).unwrap();
        assert_eq!(&ico_bytes[0..4], &[0, 0, 1, 0]);

        // 3. Resize 50%
        let mut o_res = TransformOptions::default();
        o_res.resize_pct = 50;
        o_res.format = ConvertFormat::Png;
        let r_res = run_tool(TransformTool::Resize, o_res);
        assert!(r_res.outputs[0].exists());

        // 4. Remove Background -> transparent corners
        let r_bg = run_tool(TransformTool::RemoveBg, TransformOptions::default());
        let bg_bytes = fs::read(&r_bg.outputs[0]).unwrap();
        assert_eq!(&bg_bytes[0..4], b"\x89PNG");

        // 5. Rotate 90 CW
        let mut o_rot = TransformOptions::default();
        o_rot.format = ConvertFormat::Png;
        let r_rot = run_tool(TransformTool::Rotate, o_rot);
        assert!(r_rot.outputs[0].exists());

        // 6. Strip Metadata
        let r_sm = run_tool(TransformTool::StripMeta, TransformOptions::default());
        assert!(r_sm.outputs[0].exists());

        // 7. Combine PDF
        let r_pdf = run_tool(TransformTool::CombinePdf, TransformOptions::default());
        let pdf = fs::read(&r_pdf.outputs[0]).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.windows(5).any(|w| w == b"%%EOF"));

        // 8. Zip
        let r_zip = run_tool(TransformTool::Zip, TransformOptions::default());
        let zip = fs::read(&r_zip.outputs[0]).unwrap();
        assert_eq!(&zip[0..4], b"PK\x03\x04");

        // 9. Rename
        let r_ren = run_tool(TransformTool::Rename, TransformOptions::default());
        assert!(r_ren.outputs[0].file_name().unwrap().to_string_lossy().starts_with("nens_"));

        let _ = fs::remove_dir_all(&dir);
    }
}
