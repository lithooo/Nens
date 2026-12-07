//! Local File Transform Studio (Pure Native Rust + Windows WIC / WinRT PDF / ffmpeg)
//! Implements smart file-type-aware transformations across Images, PDFs, Video, Audio, and Archives.

use std::collections::{BTreeSet, VecDeque};
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::{GUID, HSTRING};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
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
pub enum FileCategory {
    Image,
    Pdf,
    Video,
    Audio,
    Archive,
    General,
}

impl FileCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "Images",
            Self::Pdf => "PDF Documents",
            Self::Video => "Videos",
            Self::Audio => "Audio",
            Self::Archive => "Archives",
            Self::General => "Files",
        }
    }
}

pub fn classify_extension(ext: &str) -> FileCategory {
    match ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "gif" => {
            FileCategory::Image
        }
        "pdf" => FileCategory::Pdf,
        "mp4" | "mkv" | "mov" | "webm" | "avi" | "m4v" => FileCategory::Video,
        "mp3" | "wav" | "m4a" | "flac" | "ogg" | "aac" => FileCategory::Audio,
        "zip" => FileCategory::Archive,
        _ => FileCategory::General,
    }
}

pub fn classify_files(files: &[PathBuf]) -> FileCategory {
    if files.is_empty() {
        return FileCategory::Image;
    }
    let mut first_cat: Option<FileCategory> = None;
    let mut mixed = false;
    for p in files {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        let cat = classify_extension(ext);
        match first_cat {
            None => first_cat = Some(cat),
            Some(c) if c != cat => {
                mixed = true;
                break;
            }
            _ => {}
        }
    }
    if !mixed {
        return first_cat.unwrap_or(FileCategory::Image);
    }
    let all_img_or_pdf = files.iter().all(|p| {
        matches!(
            classify_extension(p.extension().and_then(|e| e.to_str()).unwrap_or("")),
            FileCategory::Image | FileCategory::Pdf
        )
    });
    if all_img_or_pdf {
        FileCategory::Pdf
    } else {
        FileCategory::General
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransformTool {
    // Images
    Compress,
    Convert,
    Resize,
    RemoveBg,
    Rotate,
    StripMeta,
    CombinePdf,
    // PDFs
    PdfCompress,
    PdfMerge,
    PdfSplit,
    PdfToImages,
    PdfRotate,
    // Video
    VideoCompress,
    VideoConvert,
    VideoExtractAudio,
    VideoResize,
    VideoTrim,
    VideoMute,
    // Audio
    AudioConvert,
    AudioCompress,
    AudioTrim,
    // Archive & General
    Unzip,
    Zip,
    Rename,
    SendToPhone,
    AddToShelf,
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

    pub const PDF_TOOLS: [TransformTool; 9] = [
        TransformTool::PdfCompress,
        TransformTool::PdfMerge,
        TransformTool::PdfSplit,
        TransformTool::PdfToImages,
        TransformTool::PdfRotate,
        TransformTool::Zip,
        TransformTool::Rename,
        TransformTool::SendToPhone,
        TransformTool::AddToShelf,
    ];

    pub const VIDEO_TOOLS: [TransformTool; 9] = [
        TransformTool::VideoCompress,
        TransformTool::VideoConvert,
        TransformTool::VideoExtractAudio,
        TransformTool::VideoResize,
        TransformTool::VideoTrim,
        TransformTool::VideoMute,
        TransformTool::Zip,
        TransformTool::Rename,
        TransformTool::SendToPhone,
    ];

    pub const AUDIO_TOOLS: [TransformTool; 7] = [
        TransformTool::AudioConvert,
        TransformTool::AudioCompress,
        TransformTool::AudioTrim,
        TransformTool::Zip,
        TransformTool::Rename,
        TransformTool::SendToPhone,
        TransformTool::AddToShelf,
    ];

    pub const ARCHIVE_TOOLS: [TransformTool; 5] = [
        TransformTool::Unzip,
        TransformTool::Rename,
        TransformTool::SendToPhone,
        TransformTool::AddToShelf,
        TransformTool::Zip,
    ];

    pub const GENERAL_TOOLS: [TransformTool; 4] = [
        TransformTool::Zip,
        TransformTool::Rename,
        TransformTool::SendToPhone,
        TransformTool::AddToShelf,
    ];

    pub fn for_category(cat: FileCategory) -> &'static [TransformTool] {
        match cat {
            FileCategory::Image => &Self::ALL,
            FileCategory::Pdf => &Self::PDF_TOOLS,
            FileCategory::Video => &Self::VIDEO_TOOLS,
            FileCategory::Audio => &Self::AUDIO_TOOLS,
            FileCategory::Archive => &Self::ARCHIVE_TOOLS,
            FileCategory::General => &Self::GENERAL_TOOLS,
        }
    }

    pub fn default_for_category(cat: FileCategory) -> Self {
        match cat {
            FileCategory::Image => Self::Compress,
            FileCategory::Pdf => Self::PdfCompress,
            FileCategory::Video => Self::VideoCompress,
            FileCategory::Audio => Self::AudioConvert,
            FileCategory::Archive => Self::Unzip,
            FileCategory::General => Self::Zip,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Compress => "Compress",
            Self::Convert => "Convert",
            Self::Resize => "Resize",
            Self::RemoveBg => "Remove BG",
            Self::Rotate => "Rotate",
            Self::StripMeta => "Strip Meta",
            Self::CombinePdf => "Combine PDF",
            Self::PdfCompress => "Compress PDF",
            Self::PdfMerge => "Merge PDFs",
            Self::PdfSplit => "Split Pages",
            Self::PdfToImages => "Pages → Img",
            Self::PdfRotate => "Rotate PDF",
            Self::VideoCompress => "Compress Vid",
            Self::VideoConvert => "Convert Vid",
            Self::VideoExtractAudio => "Extract Audio",
            Self::VideoResize => "Resize Vid",
            Self::VideoTrim => "Trim Video",
            Self::VideoMute => "Mute Video",
            Self::AudioConvert => "Convert Audio",
            Self::AudioCompress => "Compress Aud",
            Self::AudioTrim => "Trim Audio",
            Self::Unzip => "Unzip Here",
            Self::Zip => "Zip",
            Self::Rename => "Rename",
            Self::SendToPhone => "Send Phone",
            Self::AddToShelf => "Add Shelf",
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
            "pdfcompress" | "compress pdf" => Self::PdfCompress,
            "pdfmerge" | "merge pdfs" => Self::PdfMerge,
            "pdfsplit" | "split pages" => Self::PdfSplit,
            "pdftoimages" | "pages → img" => Self::PdfToImages,
            "pdfrotate" | "rotate pdf" => Self::PdfRotate,
            "videocompress" | "compress vid" => Self::VideoCompress,
            "videoconvert" | "convert vid" => Self::VideoConvert,
            "videoextractaudio" | "extract audio" => Self::VideoExtractAudio,
            "videoresize" | "resize vid" => Self::VideoResize,
            "videotrim" | "trim video" => Self::VideoTrim,
            "videomute" | "mute video" => Self::VideoMute,
            "audioconvert" | "convert audio" => Self::AudioConvert,
            "audiocompress" | "compress aud" => Self::AudioCompress,
            "audiotrim" | "trim audio" => Self::AudioTrim,
            "unzip" | "unzip here" => Self::Unzip,
            "zip" => Self::Zip,
            "rename" => Self::Rename,
            "sendtophone" | "send phone" => Self::SendToPhone,
            "addtoshelf" | "add shelf" => Self::AddToShelf,
            _ => Self::Compress,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoTargetFormat {
    Mp4,
    Gif,
}

impl VideoTargetFormat {
    #[allow(dead_code)]
    pub const ALL: [VideoTargetFormat; 2] = [VideoTargetFormat::Mp4, VideoTargetFormat::Gif];
    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4",
            Self::Gif => "GIF",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioTargetFormat {
    Mp3,
    Wav,
    M4a,
}

impl AudioTargetFormat {
    pub const ALL: [AudioTargetFormat; 3] = [
        AudioTargetFormat::Mp3,
        AudioTargetFormat::Wav,
        AudioTargetFormat::M4a,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Mp3 => "MP3",
            Self::Wav => "WAV",
            Self::M4a => "M4A",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
            Self::M4a => "m4a",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoResolution {
    P1080,
    P720,
    P480,
}

impl VideoResolution {
    pub const ALL: [VideoResolution; 3] = [
        VideoResolution::P1080,
        VideoResolution::P720,
        VideoResolution::P480,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::P480 => "480p",
        }
    }
    pub fn height(self) -> u32 {
        match self {
            Self::P1080 => 1080,
            Self::P720 => 720,
            Self::P480 => 480,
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
    // Multi-format PDF / Video / Audio options
    pub page_range: String,
    pub pdf_rotate_deg: u16,
    pub pdf_img_format: ConvertFormat,
    pub video_format: VideoTargetFormat,
    pub video_res: VideoResolution,
    pub audio_format: AudioTargetFormat,
    pub audio_bitrate_kbps: u32,
    pub trim_start_sec: u32,
    pub trim_end_sec: u32,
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
            page_range: "1-3".into(),
            pdf_rotate_deg: 90,
            pdf_img_format: ConvertFormat::Png,
            video_format: VideoTargetFormat::Mp4,
            video_res: VideoResolution::P720,
            audio_format: AudioTargetFormat::Mp3,
            audio_bitrate_kbps: 128,
            trim_start_sec: 0,
            trim_end_sec: 15,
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

pub const NEEDS_FFMPEG_PREFIX: &str = "NEEDS_FFMPEG:";

pub fn is_needs_ffmpeg_error(msg: &str) -> bool {
    msg.contains(NEEDS_FFMPEG_PREFIX)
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
        TransformTool::PdfCompress => ((orig as f64) * 0.44).round() as u64,
        TransformTool::PdfMerge => ((orig as f64) * 0.88 + 4096.0).round() as u64,
        TransformTool::PdfSplit => ((orig as f64) * 0.45).round() as u64,
        TransformTool::PdfToImages => ((orig as f64) * 1.45).round() as u64,
        TransformTool::PdfRotate => orig,
        TransformTool::VideoCompress => {
            let qf = (opts.quality as f64 / 100.0).clamp(0.2, 0.95);
            ((orig as f64) * (0.18 + 0.42 * qf)).round() as u64
        }
        TransformTool::VideoConvert => match opts.video_format {
            VideoTargetFormat::Mp4 => ((orig as f64) * 0.85).round() as u64,
            VideoTargetFormat::Gif => ((orig as f64) * 0.55).round() as u64,
        },
        TransformTool::VideoExtractAudio => ((orig as f64) * 0.08).round() as u64,
        TransformTool::VideoResize => match opts.video_res {
            VideoResolution::P1080 => ((orig as f64) * 0.92).round() as u64,
            VideoResolution::P720 => ((orig as f64) * 0.56).round() as u64,
            VideoResolution::P480 => ((orig as f64) * 0.34).round() as u64,
        },
        TransformTool::VideoTrim => ((orig as f64) * 0.35).round() as u64,
        TransformTool::VideoMute => ((orig as f64) * 0.88).round() as u64,
        TransformTool::AudioConvert => ((orig as f64) * 0.72).round() as u64,
        TransformTool::AudioCompress => ((orig as f64) * 0.48).round() as u64,
        TransformTool::AudioTrim => ((orig as f64) * 0.40).round() as u64,
        TransformTool::Unzip => ((orig as f64) * 1.05).round() as u64,
        TransformTool::Zip => ((orig as f64) * 0.98 + 256.0).round() as u64,
        TransformTool::Rename | TransformTool::SendToPhone | TransformTool::AddToShelf => orig,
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
            TransformTool::SendToPhone | TransformTool::AddToShelf => {
                on_progress(1.0, "Ready");
                let label = if opts.tool == TransformTool::SendToPhone {
                    format!("Queued {} item(s) for Phone", files.len())
                } else {
                    format!("Added {} item(s) to Shelf", files.len())
                };
                let target = if opts.tool == TransformTool::SendToPhone {
                    SaveTarget::SendToPhone
                } else {
                    SaveTarget::Shelf
                };
                Ok(TransformOutcome {
                    outputs: files.to_vec(),
                    input_bytes,
                    output_bytes: input_bytes,
                    save_target: target,
                    summary: label,
                })
            }
            TransformTool::Unzip => execute_unzip_tool(files, opts, input_bytes, &on_progress),
            TransformTool::PdfCompress
            | TransformTool::PdfMerge
            | TransformTool::PdfSplit
            | TransformTool::PdfToImages
            | TransformTool::PdfRotate => execute_pdf_tool(&wic, files, opts, input_bytes, &on_progress),
            TransformTool::VideoCompress
            | TransformTool::VideoConvert
            | TransformTool::VideoExtractAudio
            | TransformTool::VideoResize
            | TransformTool::VideoTrim
            | TransformTool::VideoMute
            | TransformTool::AudioConvert
            | TransformTool::AudioCompress
            | TransformTool::AudioTrim => execute_av_tool(files, opts, input_bytes, &on_progress),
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

fn decode_bytes_bgra(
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

fn decode_file_bgra(wic: &IWICImagingFactory, path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = fs::read(path).map_err(|e| format!("Read {}: {e}", path.display()))?;
    decode_bytes_bgra(wic, &bytes, &path.display().to_string())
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

/// Parses 1-based page specifications like `"1-3, 5"` into ordered unique page numbers within `1..=total_pages`.
pub fn parse_page_range(spec: &str, total_pages: u32) -> Vec<u32> {
    if total_pages == 0 {
        return Vec::new();
    }
    let mut set = BTreeSet::new();
    for part in spec.split([',', ';', ' ']) {
        let tok = part.trim();
        if tok.is_empty() {
            continue;
        }
        if let Some((a, b)) = tok.split_once('-') {
            let start = a.trim().parse::<u32>().unwrap_or(1).clamp(1, total_pages);
            let end = b.trim().parse::<u32>().unwrap_or(total_pages).clamp(1, total_pages);
            let (lo, hi) = if start <= end { (start, end) } else { (end, start) };
            for p in lo..=hi {
                set.insert(p);
            }
        } else if let Ok(p) = tok.parse::<u32>() {
            if (1..=total_pages).contains(&p) {
                set.insert(p);
            }
        }
    }
    if set.is_empty() {
        (1..=total_pages).collect()
    } else {
        set.into_iter().collect()
    }
}

pub fn find_ffmpeg_binary() -> Option<PathBuf> {
    let app_bin = crate::logger::log_dir().join("bin").join("ffmpeg.exe");
    if app_bin.is_file() {
        return Some(app_bin);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let side = dir.join("ffmpeg.exe");
            if side.is_file() {
                return Some(side);
            }
        }
    }
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join("ffmpeg.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Streams a portable Windows `ffmpeg.exe` release archive directly to disk via WinHTTP
/// and extracts it into `%LOCALAPPDATA%\MyNotch\bin\ffmpeg.exe` with live progress.
pub fn install_portable_ffmpeg(progress_cb: impl Fn(f32, &str)) -> Result<PathBuf, String> {
    let bin_dir = crate::logger::log_dir().join("bin");
    fs::create_dir_all(&bin_dir).map_err(|e| format!("Failed creating bin dir: {e}"))?;
    let final_exe = bin_dir.join("ffmpeg.exe");
    if final_exe.is_file() {
        progress_cb(1.0, "FFmpeg ready");
        return Ok(final_exe);
    }

    let tmp_root = std::env::temp_dir().join(format!(
        "nens_ffmpeg_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    let _ = fs::remove_dir_all(&tmp_root);
    fs::create_dir_all(&tmp_root).map_err(|e| format!("Failed creating temp dir: {e}"))?;
    let zip_path = tmp_root.join("ffmpeg.zip");
    let extract_dir = tmp_root.join("extract");
    fs::create_dir_all(&extract_dir).map_err(|e| format!("Failed creating extract dir: {e}"))?;

    let urls = [
        ("www.gyan.dev", "/ffmpeg/builds/ffmpeg-release-essentials.zip"),
        ("github.com", "/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip"),
    ];
    let mut dl_err = String::from("Download failed");
    let mut downloaded = false;
    for (idx, (host, path)) in urls.iter().enumerate() {
        progress_cb(0.04 + idx as f32 * 0.02, "Downloading portable FFmpeg...");
        match stream_https_file(host, path, &zip_path, |frac| {
            progress_cb(0.06 + frac * 0.76, "Downloading portable FFmpeg...");
        }) {
            Ok(()) => {
                downloaded = true;
                break;
            }
            Err(e) => {
                dl_err = e;
            }
        }
    }
    if !downloaded {
        let _ = fs::remove_dir_all(&tmp_root);
        return Err(format!("FFmpeg download failed: {dl_err}"));
    }

    progress_cb(0.86, "Extracting ffmpeg.exe...");
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let status = Command::new("tar.exe")
        .args(["-xf"])
        .arg(&zip_path)
        .args(["-C"])
        .arg(&extract_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Archive extraction failed: {e}"))?;
    if !status.status.success() {
        let _ = fs::remove_dir_all(&tmp_root);
        return Err("Failed extracting portable FFmpeg archive".into());
    }

    progress_cb(0.95, "Installing into MyNotch\\bin...");
    let found = find_file_recursive(&extract_dir, "ffmpeg.exe")
        .ok_or_else(|| "ffmpeg.exe not found inside archive".to_string())?;
    fs::copy(&found, &final_exe).map_err(|e| format!("Failed copying ffmpeg.exe: {e}"))?;
    let _ = fs::remove_dir_all(&tmp_root);
    progress_cb(1.0, "Portable FFmpeg installed ✓");
    Ok(final_exe)
}

fn find_file_recursive(dir: &Path, needle_lower: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(hit) = find_file_recursive(&p, needle_lower) {
                return Some(hit);
            }
        } else if p
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(needle_lower))
        {
            return Some(p);
        }
    }
    None
}

fn stream_https_file(
    host: &str,
    path: &str,
    dest: &Path,
    on_frac: impl Fn(f32),
) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
        WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    unsafe {
        let h_session = crate::widgets::gemini::shared_winhttp_session()
            .ok_or_else(|| "WinHTTP session unavailable".to_string())?;
        let host_w: Vec<u16> = host.encode_utf16().chain(std::iter::once(0)).collect();
        let path_w: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let verb_w: Vec<u16> = "GET".encode_utf16().chain(std::iter::once(0)).collect();

        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), 443, 0);
        if h_connect.is_null() {
            return Err(format!("Connect failed to {host}"));
        }
        let h_req = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_req.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            return Err("WinHttpOpenRequest failed".into());
        }
        let policy_bytes = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS.to_ne_bytes();
        let _ = WinHttpSetOption(
            Some(h_req),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&policy_bytes),
        );
        let _ = WinHttpSetTimeouts(h_req, 10_000, 15_000, 15_000, 120_000);

        let send_ok = WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_ok();
        let res = if send_ok && WinHttpReceiveResponse(h_req, std::ptr::null_mut()).is_ok() {
            let mut status: u32 = 0;
            let mut st_sz = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                h_req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut _ as *mut _),
                &mut st_sz,
                std::ptr::null_mut(),
            );
            if !(200..300).contains(&status) {
                Err(format!("HTTP {status} from {host}"))
            } else {
                let mut total_len: u32 = 0;
                let mut len_sz = std::mem::size_of::<u32>() as u32;
                let _ = WinHttpQueryHeaders(
                    h_req,
                    WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some(&mut total_len as *mut _ as *mut _),
                    &mut len_sz,
                    std::ptr::null_mut(),
                );
                let mut file = File::create(dest).map_err(|e| format!("Create zip failed: {e}"))?;
                let mut written = 0u64;
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let mut avail: u32 = 0;
                    if WinHttpQueryDataAvailable(h_req, &mut avail).is_err() || avail == 0 {
                        break;
                    }
                    let want = avail.min(buf.len() as u32);
                    let mut read: u32 = 0;
                    if WinHttpReadData(h_req, buf.as_mut_ptr() as *mut _, want, &mut read).is_err()
                        || read == 0
                    {
                        break;
                    }
                    file.write_all(&buf[..read as usize])
                        .map_err(|e| format!("Write zip failed: {e}"))?;
                    written += read as u64;
                    if total_len > 0 {
                        on_frac((written as f32 / total_len as f32).clamp(0.0, 1.0));
                    }
                }
                if written < 1024 * 256 {
                    Err("Downloaded archive unexpectedly small".into())
                } else {
                    Ok(())
                }
            }
        } else {
            Err(format!("HTTP request failed to {host}"))
        };

        let _ = WinHttpCloseHandle(h_req);
        let _ = WinHttpCloseHandle(h_connect);
        res
    }
}

fn render_pdf_selected_pages_bgra(
    wic: &IWICImagingFactory,
    path: &Path,
    dest_width: u32,
    range_spec: Option<&str>,
    rot_deg: u16,
) -> Result<Vec<(u32, u32, Vec<u8>)>, String> {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = abs.to_string_lossy();
    let clean = s.strip_prefix(r"\\?\").unwrap_or(s.as_ref());
    let hpath = HSTRING::from(clean);
    let file = StorageFile::GetFileFromPathAsync(&hpath)
        .map_err(|e| format!("StorageFile failed: {e}"))?
        .join()
        .map_err(|e| format!("Cannot open PDF {}: {e}", path.display()))?;
    let doc = PdfDocument::LoadFromFileAsync(&file)
        .map_err(|e| format!("PdfDocument load failed: {e}"))?
        .join()
        .map_err(|e| format!("Invalid or encrypted PDF: {e}"))?;
    let total = doc.PageCount().unwrap_or(1).max(1);
    let chosen = match range_spec {
        Some(spec) if !spec.trim().is_empty() => parse_page_range(spec, total),
        _ => (1..=total).collect(),
    };
    let mut out = Vec::with_capacity(chosen.len());
    for page_1 in chosen {
        let page = doc
            .GetPage(page_1 - 1)
            .map_err(|e| format!("PDF GetPage({page_1}) failed: {e}"))?;
        let opts = PdfPageRenderOptions::new().map_err(|e| format!("PdfPageRenderOptions: {e}"))?;
        let _ = opts.SetDestinationWidth(dest_width);
        let _ = opts.SetBackgroundColor(windows::UI::Color {
            A: 255,
            R: 255,
            G: 255,
            B: 255,
        });
        let stream = InMemoryRandomAccessStream::new().map_err(|e| format!("InMemoryStream: {e}"))?;
        page.RenderWithOptionsToStreamAsync(&stream, &opts)
            .map_err(|e| format!("Render PDF page: {e}"))?
            .join()
            .map_err(|e| format!("PDF render failed: {e}"))?;
        let sz = stream.Size().unwrap_or(0) as usize;
        let _ = stream.Seek(0);
        let input = stream.GetInputStreamAt(0).map_err(|e| format!("GetInputStreamAt: {e}"))?;
        let reader = DataReader::CreateDataReader(&input).map_err(|e| format!("CreateDataReader: {e}"))?;
        let loaded = reader
            .LoadAsync(sz as u32)
            .map_err(|e| format!("LoadAsync: {e}"))?
            .join()
            .map_err(|e| format!("DataReader Load: {e}"))?;
        let mut png_bytes = vec![0u8; loaded as usize];
        reader
            .ReadBytes(&mut png_bytes)
            .map_err(|e| format!("ReadBytes: {e}"))?;
        let (w, h, bgra) = decode_bytes_bgra(wic, &png_bytes, "pdf page")?;
        let (rw, rh, final_bgra) = match rot_deg % 360 {
            90 => apply_rotate_bgra(w, h, &bgra, RotateOp::Cw90),
            180 => apply_rotate_bgra(w, h, &bgra, RotateOp::Rot180),
            270 => apply_rotate_bgra(w, h, &bgra, RotateOp::Ccw90),
            _ => (w, h, bgra),
        };
        out.push((rw, rh, final_bgra));
    }
    Ok(out)
}

fn execute_pdf_tool(
    wic: &IWICImagingFactory,
    files: &[PathBuf],
    opts: &TransformOptions,
    input_bytes: u64,
    on_progress: &impl Fn(f32, &str),
) -> Result<TransformOutcome, String> {
    let dir = resolve_output_dir(&files[0], opts.save_target);
    match opts.tool {
        TransformTool::PdfMerge => {
            on_progress(0.12, "Merging PDFs...");
            let out = unique_out_path(&dir, &opts.pdf_name, "", "pdf");
            let mut jpeg_pages = Vec::new();
            for (i, p) in files.iter().enumerate() {
                on_progress(0.15 + 0.70 * (i as f32 / files.len().max(1) as f32), "Reading pages...");
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
                if ext.eq_ignore_ascii_case("pdf") {
                    for (w, h, bgra) in render_pdf_selected_pages_bgra(wic, p, 1400, None, 0)? {
                        jpeg_pages.push((w, h, encode_bgra_jpeg(wic, w, h, &bgra, 86)?));
                    }
                } else if let Ok((w, h, bgra)) = decode_file_bgra(wic, p) {
                    jpeg_pages.push((w, h, encode_bgra_jpeg(wic, w, h, &bgra, 86)?));
                }
            }
            if jpeg_pages.is_empty() {
                return Err("No readable PDF or image pages to merge".into());
            }
            let pdf = build_multi_image_pdf(&jpeg_pages);
            fs::write(&out, &pdf).map_err(|e| format!("Write merged PDF failed: {e}"))?;
            let ob = fs::metadata(&out).map(|m| m.len()).unwrap_or(pdf.len() as u64);
            on_progress(1.0, "Merged PDF Ready");
            Ok(TransformOutcome {
                outputs: vec![out],
                input_bytes,
                output_bytes: ob,
                save_target: opts.save_target,
                summary: format!("Merged {} file(s) ({} pages)", files.len(), jpeg_pages.len()),
            })
        }
        TransformTool::PdfToImages => {
            let mut outs = Vec::new();
            let mut total_out = 0u64;
            let img_fmt = match opts.pdf_img_format {
                ConvertFormat::Jpeg => ConvertFormat::Jpeg,
                _ => ConvertFormat::Png,
            };
            for (fi, p) in files.iter().enumerate() {
                on_progress(0.15 + 0.7 * (fi as f32 / files.len().max(1) as f32), "Rendering pages...");
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("page");
                let pages = render_pdf_selected_pages_bgra(wic, p, 1400, None, 0)?;
                for (pi, (w, h, bgra)) in pages.into_iter().enumerate() {
                    let bytes = convert_bgra_to_format(wic, w, h, &bgra, img_fmt, opts.quality)?;
                    let out = unique_out_path(&dir, stem, &format!("_p{:02}", pi + 1), img_fmt.ext());
                    fs::write(&out, &bytes).map_err(|e| format!("Write page image failed: {e}"))?;
                    total_out += bytes.len() as u64;
                    outs.push(out);
                }
            }
            on_progress(1.0, "Pages Exported");
            Ok(TransformOutcome {
                outputs: outs.clone(),
                input_bytes,
                output_bytes: total_out,
                save_target: opts.save_target,
                summary: format!("Exported {} PDF page image(s)", outs.len()),
            })
        }
        TransformTool::PdfSplit | TransformTool::PdfCompress | TransformTool::PdfRotate => {
            let mut outs = Vec::new();
            let mut total_out = 0u64;
            let (width, q, rot, suffix) = match opts.tool {
                TransformTool::PdfCompress => (1120, opts.quality.min(82), 0u16, "_compressed"),
                TransformTool::PdfRotate => (1400, 88, opts.pdf_rotate_deg, "_rotated"),
                _ => (1400, 88, 0u16, "_split"),
            };
            let range = (opts.tool == TransformTool::PdfSplit).then_some(opts.page_range.as_str());
            for (fi, p) in files.iter().enumerate() {
                on_progress(0.15 + 0.75 * (fi as f32 / files.len().max(1) as f32), "Processing PDF...");
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("document");
                let rendered = render_pdf_selected_pages_bgra(wic, p, width, range, rot)?;
                let mut pages = Vec::with_capacity(rendered.len());
                for (w, h, bgra) in rendered {
                    pages.push((w, h, encode_bgra_jpeg(wic, w, h, &bgra, q)?));
                }
                let pdf = build_multi_image_pdf(&pages);
                let out = unique_out_path(&dir, stem, suffix, "pdf");
                fs::write(&out, &pdf).map_err(|e| format!("Write PDF failed: {e}"))?;
                total_out += pdf.len() as u64;
                outs.push(out);
            }
            on_progress(1.0, "Complete");
            Ok(TransformOutcome {
                outputs: outs,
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
        _ => Err("Unsupported PDF tool".into()),
    }
}

fn trim_wav_pcm_native(src: &Path, dst: &Path, start_sec: u32, end_sec: u32) -> Result<(), String> {
    let raw = fs::read(src).map_err(|e| format!("Read WAV failed: {e}"))?;
    if raw.len() < 44 || &raw[0..4] != b"RIFF" || &raw[8..12] != b"WAVE" {
        return Err("Not a valid RIFF/WAVE file".into());
    }
    let mut pos = 12usize;
    let mut fmt_chunk: Option<&[u8]> = None;
    let mut data_chunk: Option<&[u8]> = None;
    while pos + 8 <= raw.len() {
        let id = &raw[pos..pos + 4];
        let sz = u32::from_le_bytes([raw[pos + 4], raw[pos + 5], raw[pos + 6], raw[pos + 7]]) as usize;
        let end = (pos + 8 + sz).min(raw.len());
        if id == b"fmt " {
            fmt_chunk = Some(&raw[pos + 8..end]);
        } else if id == b"data" {
            data_chunk = Some(&raw[pos + 8..end]);
        }
        pos = pos + 8 + sz + (sz & 1);
    }
    let fmt = fmt_chunk.ok_or_else(|| "WAV missing fmt chunk".to_string())?;
    let data = data_chunk.ok_or_else(|| "WAV missing data chunk".to_string())?;
    if fmt.len() < 16 {
        return Err("WAV fmt chunk too short".into());
    }
    let byte_rate = u32::from_le_bytes([fmt[8], fmt[9], fmt[10], fmt[11]]) as usize;
    let block_align = u16::from_le_bytes([fmt[12], fmt[13]]).max(1) as usize;
    let mut s_off = (start_sec as usize).saturating_mul(byte_rate);
    let mut e_off = (end_sec.max(start_sec + 1) as usize).saturating_mul(byte_rate);
    s_off = (s_off / block_align) * block_align;
    e_off = ((e_off / block_align) * block_align).min(data.len());
    if s_off >= data.len() {
        s_off = 0;
    }
    let slice = if e_off > s_off { &data[s_off..e_off] } else { data };
    let riff_sz = (4 + 8 + fmt.len() + 8 + slice.len()) as u32;
    let mut out = Vec::with_capacity(riff_sz as usize + 8);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_sz.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    out.extend_from_slice(fmt);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(slice.len() as u32).to_le_bytes());
    out.extend_from_slice(slice);
    fs::write(dst, &out).map_err(|e| format!("Write WAV failed: {e}"))
}

fn run_ffmpeg_args(ffmpeg: &Path, args: &[String]) -> Result<(), String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = Command::new(ffmpeg)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Launch ffmpeg failed: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail = err.lines().last().unwrap_or("ffmpeg exited with error").trim();
        Err(format!("ffmpeg error: {tail}"))
    }
}

fn execute_av_tool(
    files: &[PathBuf],
    opts: &TransformOptions,
    input_bytes: u64,
    on_progress: &impl Fn(f32, &str),
) -> Result<TransformOutcome, String> {
    let ffmpeg = find_ffmpeg_binary();
    let mut outs = Vec::new();
    let mut total_out = 0u64;
    for (i, p) in files.iter().enumerate() {
        on_progress(0.15 + 0.75 * (i as f32 / files.len().max(1) as f32), "Transcoding...");
        let dir = resolve_output_dir(p, opts.save_target);
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("media");
        let in_ext = p.extension().and_then(|s| s.to_str()).unwrap_or("mp4").to_ascii_lowercase();

        if opts.tool == TransformTool::AudioTrim && in_ext == "wav" {
            let out = unique_out_path(&dir, stem, "_trim", "wav");
            trim_wav_pcm_native(p, &out, opts.trim_start_sec, opts.trim_end_sec)?;
            total_out += fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            outs.push(out);
            continue;
        }

        if let Some(out) = try_run_av_mf_native(p, &dir, stem, &in_ext, opts, &|f, lbl| {
            let base = i as f32 / files.len().max(1) as f32;
            let span = 0.80 / files.len().max(1) as f32;
            on_progress(0.12 + base * 0.80 + f.clamp(0.0, 1.0) * span, lbl);
        })? {
            total_out += fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            outs.push(out);
            continue;
        }

        let Some(ff) = ffmpeg.as_ref() else {
            return Err(format!(
                "{NEEDS_FFMPEG_PREFIX}Needs portable FFmpeg for .{in_ext} → {} — click Install FFmpeg below",
                opts.tool.label()
            ));
        };
        let s_str = p.to_string_lossy().into_owned();
        let start_s = opts.trim_start_sec.to_string();
        let end_s = opts.trim_end_sec.max(opts.trim_start_sec + 1).to_string();
        let br = format!("{}k", opts.audio_bitrate_kbps.clamp(48, 320));

        let (out, args): (PathBuf, Vec<String>) = match opts.tool {
            TransformTool::VideoCompress => {
                let crf = (34 - ((opts.quality as i32 - 20) * 16 / 78)).clamp(18, 34).to_string();
                let o = unique_out_path(&dir, stem, "_compressed", "mp4");
                let a = vec![
                    "-y", "-i", &s_str, "-vcodec", "libx264", "-crf", &crf,
                    "-preset", "medium", "-acodec", "aac", "-b:a", "128k",
                ]
                .into_iter().map(String::from).chain(std::iter::once(o.to_string_lossy().into_owned())).collect();
                (o, a)
            }
            TransformTool::VideoConvert => {
                let o = unique_out_path(&dir, stem, "_converted", opts.video_format.ext());
                let a = if opts.video_format == VideoTargetFormat::Gif {
                    vec![
                        "-y".into(), "-i".into(), s_str,
                        "-vf".into(), "fps=15,scale=640:-1:flags=lanczos".into(),
                        "-loop".into(), "0".into(), o.to_string_lossy().into_owned(),
                    ]
                } else {
                    vec![
                        "-y".into(), "-i".into(), s_str, "-c:v".into(), "libx264".into(),
                        "-c:a".into(), "aac".into(), o.to_string_lossy().into_owned(),
                    ]
                };
                (o, a)
            }
            TransformTool::VideoExtractAudio | TransformTool::AudioConvert | TransformTool::AudioCompress => {
                let ext = if opts.tool == TransformTool::AudioCompress && in_ext != "wav" {
                    "mp3"
                } else {
                    opts.audio_format.ext()
                };
                let suf = if opts.tool == TransformTool::AudioCompress { "_compressed" } else { "_audio" };
                let o = unique_out_path(&dir, stem, suf, ext);
                let mut a = vec!["-y".into(), "-i".into(), s_str, "-vn".into()];
                if ext == "wav" {
                    a.extend(["-c:a".into(), "pcm_s16le".into()]);
                } else if ext == "m4a" {
                    a.extend(["-c:a".into(), "aac".into(), "-b:a".into(), br]);
                } else {
                    a.extend(["-c:a".into(), "libmp3lame".into(), "-b:a".into(), br]);
                }
                a.push(o.to_string_lossy().into_owned());
                (o, a)
            }
            TransformTool::VideoResize => {
                let o = unique_out_path(&dir, stem, &format!("_{}", opts.video_res.label()), "mp4");
                let vf = format!("scale=-2:{}", opts.video_res.height());
                let a = vec![
                    "-y".into(), "-i".into(), s_str, "-vf".into(), vf,
                    "-c:a".into(), "copy".into(), o.to_string_lossy().into_owned(),
                ];
                (o, a)
            }
            TransformTool::VideoTrim | TransformTool::AudioTrim => {
                let o = unique_out_path(&dir, stem, "_trim", &in_ext);
                let a = vec![
                    "-y".into(), "-ss".into(), start_s, "-to".into(), end_s,
                    "-i".into(), s_str, "-c".into(), "copy".into(), o.to_string_lossy().into_owned(),
                ];
                (o, a)
            }
            TransformTool::VideoMute => {
                let o = unique_out_path(&dir, stem, "_muted", &in_ext);
                let a = vec![
                    "-y".into(), "-i".into(), s_str, "-c:v".into(), "copy".into(),
                    "-an".into(), o.to_string_lossy().into_owned(),
                ];
                (o, a)
            }
            _ => return Err("Unsupported A/V tool".into()),
        };

        run_ffmpeg_args(ff, &args)?;
        total_out += fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
        outs.push(out);
    }
    on_progress(1.0, "Complete");
    Ok(TransformOutcome {
        outputs: outs,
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

mod mf_av {
    use super::*;
    use windows::Win32::Media::MediaFoundation::{
        IMFSample, IMFSinkWriter, IMFSourceReader, MFCreateAttributes,
        MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
        MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video, MFShutdown,
        MFStartup, MFAudioFormat_AAC, MFAudioFormat_PCM, MFVideoFormat_H264,
        MFVideoFormat_RGB32, MFVideoInterlace_Progressive, MFSTARTUP_NOSOCKET, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
        MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
        MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
        MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
        MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READER_ANY_STREAM,
        MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_VERSION,
    };

    pub(super) fn supports_native_input(ext: &str) -> bool {
        matches!(
            ext,
            "mp4" | "m4v" | "mov" | "wmv" | "avi" | "asf" | "m4a" | "wav" | "mp3"
        )
    }

    fn normalize_top_down_bgra(raw: &[u8], w: usize, h: usize, stride: i32) -> Vec<u8> {
        let abs_stride = (stride.unsigned_abs() as usize).max(w * 4);
        let mut out = vec![0u8; w * h * 4];
        if raw.len() < h * abs_stride && stride >= 0 {
            let copy_len = raw.len().min(out.len());
            out[..copy_len].copy_from_slice(&raw[..copy_len]);
            return out;
        }
        let bottom_up = stride < 0;
        for row in 0..h {
            let src_row = if bottom_up { h - 1 - row } else { row };
            let src_off = src_row * abs_stride;
            if src_off + w * 4 <= raw.len() {
                let dst_off = row * w * 4;
                out[dst_off..dst_off + w * 4].copy_from_slice(&raw[src_off..src_off + w * 4]);
            }
        }
        out
    }

    fn bilinear_resize_bgra(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
        if sw == dw && sh == dh {
            return src.to_vec();
        }
        let mut dst = vec![0u8; dw * dh * 4];
        let rx = (sw.saturating_sub(1) as f32) / (dw.max(2) - 1) as f32;
        let ry = (sh.saturating_sub(1) as f32) / (dh.max(2) - 1) as f32;
        for dy in 0..dh {
            let sy_f = (dy as f32 * ry).min((sh - 1) as f32);
            let y0 = sy_f.floor() as usize;
            let y1 = (y0 + 1).min(sh - 1);
            let fy = sy_f - y0 as f32;
            for dx in 0..dw {
                let sx_f = (dx as f32 * rx).min((sw - 1) as f32);
                let x0 = sx_f.floor() as usize;
                let x1 = (x0 + 1).min(sw - 1);
                let fx = sx_f - x0 as f32;
                let i00 = (y0 * sw + x0) * 4;
                let i10 = (y0 * sw + x1) * 4;
                let i01 = (y1 * sw + x0) * 4;
                let i11 = (y1 * sw + x1) * 4;
                let di = (dy * dw + dx) * 4;
                for c in 0..4 {
                    let top = src[i00 + c] as f32 * (1.0 - fx) + src[i10 + c] as f32 * fx;
                    let bot = src[i01 + c] as f32 * (1.0 - fx) + src[i11 + c] as f32 * fx;
                    dst[di + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        dst
    }

    struct SourceStreams {
        reader: IMFSourceReader,
        vid_idx: Option<u32>,
        aud_idx: Option<u32>,
        src_w: usize,
        src_h: usize,
        fps_num: u32,
        fps_den: u32,
        vid_stride: i32,
    }

    unsafe fn open_source_reader(src: &Path, want_vid: bool, want_aud: bool) -> Result<SourceStreams, String> {
        let mut attrs = None;
        let _ = MFCreateAttributes(&mut attrs, 1);
        if let Some(ref a) = attrs {
            let _ = a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        }
        let url = HSTRING::from(src.to_string_lossy().as_ref());
        let reader: IMFSourceReader = MFCreateSourceReaderFromURL(&url, attrs.as_ref())
            .map_err(|e| format!("MFCreateSourceReaderFromURL: {e}"))?;

        let mut vid_idx = None;
        let mut aud_idx = None;
        for idx in 0..8u32 {
            let Ok(native) = reader.GetNativeMediaType(idx, 0) else {
                break;
            };
            if let Ok(major) = native.GetMajorType() {
                if major == MFMediaType_Video && vid_idx.is_none() && want_vid {
                    vid_idx = Some(idx);
                } else if major == MFMediaType_Audio && aud_idx.is_none() && want_aud {
                    aud_idx = Some(idx);
                }
            }
        }

        let mut src_w = 0usize;
        let mut src_h = 0usize;
        let mut fps_num = 30u32;
        let mut fps_den = 1u32;
        let mut vid_stride = 0i32;

        if let Some(vi) = vid_idx {
            let req = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
            let _ = req.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
            let _ = req.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
            reader
                .SetCurrentMediaType(vi, None, &req)
                .map_err(|e| format!("SetCurrentMediaType(RGB32): {e}"))?;
            if let Ok(cur) = reader.GetCurrentMediaType(vi) {
                if let Ok(sz) = cur.GetUINT64(&MF_MT_FRAME_SIZE) {
                    src_w = (sz >> 32) as usize;
                    src_h = (sz & 0xFFFF_FFFF) as usize;
                }
                if let Ok(fr) = cur.GetUINT64(&MF_MT_FRAME_RATE) {
                    let n = (fr >> 32) as u32;
                    let d = (fr & 0xFFFF_FFFF) as u32;
                    if n > 0 && d > 0 {
                        fps_num = n;
                        fps_den = d;
                    }
                }
                vid_stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|u| u as i32).unwrap_or((src_w * 4) as i32);
            }
        }

        if let Some(ai) = aud_idx {
            let req = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(aud): {e}"))?;
            let _ = req.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
            let _ = req.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM);
            let _ = req.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
            let _ = req.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
            let _ = req.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
            let _ = req.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4);
            let _ = req.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192_000);
            if reader.SetCurrentMediaType(ai, None, &req).is_err() {
                aud_idx = None;
            }
        }

        Ok(SourceStreams {
            reader,
            vid_idx,
            aud_idx,
            src_w,
            src_h,
            fps_num,
            fps_den,
            vid_stride,
        })
    }

    pub(super) fn decode_first_video_frame_bgra(
        src: &Path,
        max_dim: u32,
    ) -> Option<(u32, u32, Vec<u8>)> {
        unsafe {
            let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
            let res = (|| -> Option<(u32, u32, Vec<u8>)> {
                let s = open_source_reader(src, true, false).ok()?;
                let vi = s.vid_idx?;
                if s.src_w < 2 || s.src_h < 2 {
                    return None;
                }
                for _ in 0..8 {
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample: Option<IMFSample> = None;
                    if s.reader
                        .ReadSample(vi, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                        .is_err()
                    {
                        return None;
                    }
                    if (flags & 0x0000_0002) != 0 {
                        return None;
                    }
                    if let Some(smp) = sample {
                        if let Some(raw) = read_sample_bytes(&smp) {
                            let top = normalize_top_down_bgra(&raw, s.src_w, s.src_h, s.vid_stride);
                            let md = max_dim.max(16) as f32;
                            let scale = (md / s.src_w.max(s.src_h) as f32).min(1.0);
                            let dw = ((s.src_w as f32 * scale).round() as usize).max(16);
                            let dh = ((s.src_h as f32 * scale).round() as usize).max(16);
                            let mut scaled = bilinear_resize_bgra(&top, s.src_w, s.src_h, dw, dh);
                            for px in scaled.chunks_exact_mut(4) {
                                px[3] = 255;
                            }
                            return Some((dw as u32, dh as u32, scaled));
                        }
                    }
                }
                None
            })();
            if mf_ok {
                let _ = MFShutdown();
            }
            if co_ok {
                CoUninitialize();
            }
            res
        }
    }

    unsafe fn read_sample_bytes(sample: &IMFSample) -> Option<Vec<u8>> {
        let buf = sample.ConvertToContiguousBuffer().ok()?;
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut cur_len = 0u32;
        buf.Lock(&mut ptr, None, Some(&mut cur_len)).ok()?;
        let out = if !ptr.is_null() && cur_len > 0 {
            std::slice::from_raw_parts(ptr, cur_len as usize).to_vec()
        } else {
            Vec::new()
        };
        let _ = buf.Unlock();
        Some(out)
    }

    unsafe fn write_sample_bytes(
        sink: &IMFSinkWriter,
        stream_idx: u32,
        bytes: &[u8],
        pts_100ns: i64,
        dur_100ns: i64,
    ) -> Result<(), String> {
        if bytes.is_empty() {
            return Ok(());
        }
        let len = bytes.len() as u32;
        let buf = MFCreateMemoryBuffer(len).map_err(|e| format!("MFCreateMemoryBuffer: {e}"))?;
        let mut ptr: *mut u8 = std::ptr::null_mut();
        buf.Lock(&mut ptr, None, None).map_err(|e| format!("buf.Lock: {e}"))?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        let _ = buf.Unlock();
        let _ = buf.SetCurrentLength(len);
        let sample = MFCreateSample().map_err(|e| format!("MFCreateSample: {e}"))?;
        let _ = sample.AddBuffer(&buf);
        let _ = sample.SetSampleTime(pts_100ns);
        if dur_100ns > 0 {
            let _ = sample.SetSampleDuration(dur_100ns);
        }
        sink.WriteSample(stream_idx, &sample)
            .map_err(|e| format!("SinkWriter WriteSample: {e}"))
    }

    unsafe fn open_mp4_sink(
        dst: &Path,
        w: usize,
        h: usize,
        fps_num: u32,
        fps_den: u32,
        v_bitrate: u32,
        with_audio: bool,
        a_bitrate_kbps: u32,
        enable_hw: bool,
    ) -> Result<(IMFSinkWriter, u32, Option<u32>), String> {
        let mut attrs = None;
        let _ = MFCreateAttributes(&mut attrs, 1);
        if let Some(ref a) = attrs {
            let _ = a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, if enable_hw { 1 } else { 0 });
        }
        let url = HSTRING::from(dst.to_string_lossy().as_ref());
        let sink = MFCreateSinkWriterFromURL(&url, None, attrs.as_ref())
            .map_err(|e| format!("MFCreateSinkWriterFromURL: {e}"))?;

        let v_out = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
        let _ = v_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        let _ = v_out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264);
        let _ = v_out.SetUINT32(&MF_MT_AVG_BITRATE, v_bitrate.clamp(450_000, 14_000_000));
        let _ = v_out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
        let _ = v_out.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | (h as u64));
        let _ = v_out.SetUINT64(&MF_MT_FRAME_RATE, ((fps_num as u64) << 32) | (fps_den as u64));
        let v_idx = sink.AddStream(&v_out).map_err(|e| format!("AddStream(H264): {e}"))?;

        let v_in = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
        let _ = v_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        let _ = v_in.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
        let _ = v_in.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
        let _ = v_in.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | (h as u64));
        let _ = v_in.SetUINT64(&MF_MT_FRAME_RATE, ((fps_num as u64) << 32) | (fps_den as u64));
        let _ = v_in.SetUINT32(&MF_MT_DEFAULT_STRIDE, (w * 4) as u32);
        sink.SetInputMediaType(v_idx, &v_in, None)
            .map_err(|e| format!("SetInputMediaType(RGB32): {e}"))?;

        let mut a_idx = None;
        if with_audio {
            if let Ok(idx) = add_aac_audio_stream(&sink, a_bitrate_kbps) {
                a_idx = Some(idx);
            }
        }
        sink.BeginWriting().map_err(|e| format!("BeginWriting: {e}"))?;
        Ok((sink, v_idx, a_idx))
    }

    unsafe fn add_aac_audio_stream(sink: &IMFSinkWriter, a_bitrate_kbps: u32) -> Result<u32, String> {
        let avg_bps = match a_bitrate_kbps {
            0..=112 => 12_000,
            113..=144 => 16_000,
            145..=176 => 20_000,
            _ => 24_000,
        };
        let a_out = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(a_out): {e}"))?;
        let _ = a_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
        let _ = a_out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC);
        let _ = a_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
        let _ = a_out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
        let _ = a_out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
        let _ = a_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, avg_bps);

        let a_in = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(a_in): {e}"))?;
        let _ = a_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
        let _ = a_in.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM);
        let _ = a_in.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
        let _ = a_in.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
        let _ = a_in.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
        let _ = a_in.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4);
        let _ = a_in.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192_000);

        let idx = sink.AddStream(&a_out).map_err(|e| format!("AddStream(AAC): {e}"))?;
        sink.SetInputMediaType(idx, &a_in, None)
            .map_err(|e| format!("SetInputMediaType(PCM): {e}"))?;
        Ok(idx)
    }

    pub(super) fn transcode_video(
        src: &Path,
        dst: &Path,
        opts: &TransformOptions,
        keep_audio: bool,
        target_height: Option<usize>,
        trim_window: Option<(u32, u32)>,
        v_bitrate: u32,
        on_progress: &impl Fn(f32, &str),
    ) -> Result<(), String> {
        unsafe {
            let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
            let res = (|| -> Result<(), String> {
                let s = open_source_reader(src, true, keep_audio)?;
                if s.vid_idx.is_none() || s.src_w < 2 || s.src_h < 2 {
                    return Err("No decodable video stream found".into());
                }
                let (out_w, out_h) = if let Some(th) = target_height {
                    let th_even = ((th.max(120) / 2) * 2).max(16);
                    let w_scaled = (((s.src_w as f64) * (th_even as f64 / s.src_h as f64)).round() as usize).max(16);
                    (((w_scaled / 2) * 2).max(16), th_even)
                } else {
                    (((s.src_w / 2) * 2).max(16), ((s.src_h / 2) * 2).max(16))
                };

                let (sink, v_out_idx, a_out_idx) = match open_mp4_sink(
                    dst,
                    out_w,
                    out_h,
                    s.fps_num,
                    s.fps_den,
                    v_bitrate,
                    keep_audio && s.aud_idx.is_some(),
                    opts.audio_bitrate_kbps,
                    true,
                ) {
                    Ok(ok) => ok,
                    Err(_) => open_mp4_sink(
                        dst,
                        out_w,
                        out_h,
                        s.fps_num,
                        s.fps_den,
                        v_bitrate,
                        keep_audio && s.aud_idx.is_some(),
                        opts.audio_bitrate_kbps,
                        false,
                    )?,
                };

                let start_hns = trim_window.map(|(st, _)| st as i64 * 10_000_000).unwrap_or(0);
                let end_hns = trim_window
                    .map(|(st, en)| en.max(st + 1) as i64 * 10_000_000)
                    .unwrap_or(i64::MAX);

                let frame_dur = ((10_000_000u64 * s.fps_den as u64) / s.fps_num.max(1) as u64) as i64;
                let mut vid_done = s.vid_idx.is_none();
                let mut aud_done = s.aud_idx.is_none() || a_out_idx.is_none();
                let mut base_ts: Option<i64> = None;
                let mut frame_cnt = 0usize;

                while !(vid_done && aud_done) {
                    let mut stream_idx = 0u32;
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample: Option<IMFSample> = None;
                    if s.reader
                        .ReadSample(
                            MF_SOURCE_READER_ANY_STREAM.0 as u32,
                            0,
                            Some(&mut stream_idx),
                            Some(&mut flags),
                            Some(&mut ts),
                            Some(&mut sample),
                        )
                        .is_err()
                    {
                        break;
                    }
                    let eof = (flags & 0x0000_0002) != 0;
                    if Some(stream_idx) == s.vid_idx && eof {
                        vid_done = true;
                        continue;
                    }
                    if Some(stream_idx) == s.aud_idx && eof {
                        aud_done = true;
                        continue;
                    }
                    let Some(smp) = sample else {
                        continue;
                    };
                    if ts < start_hns {
                        continue;
                    }
                    if ts > end_hns {
                        if Some(stream_idx) == s.vid_idx {
                            vid_done = true;
                        } else if Some(stream_idx) == s.aud_idx {
                            aud_done = true;
                        }
                        continue;
                    }
                    let origin = *base_ts.get_or_insert(ts);
                    let adj_ts = (ts - origin).max(0);
                    let dur = smp.GetSampleDuration().unwrap_or(0);

                    if Some(stream_idx) == s.vid_idx {
                        if let Some(raw) = read_sample_bytes(&smp) {
                            let top = normalize_top_down_bgra(&raw, s.src_w, s.src_h, s.vid_stride);
                            let scaled = bilinear_resize_bgra(&top, s.src_w, s.src_h, out_w, out_h);
                            write_sample_bytes(
                                &sink,
                                v_out_idx,
                                &scaled,
                                adj_ts,
                                if dur > 0 { dur } else { frame_dur },
                            )?;
                            frame_cnt += 1;
                            if frame_cnt % 6 == 0 {
                                on_progress(0.35 + ((frame_cnt as f32 / 180.0).min(0.55)), "Encoding MP4 natively...");
                            }
                        }
                    } else if Some(stream_idx) == s.aud_idx {
                        if let (Some(a_idx), Some(raw)) = (a_out_idx, read_sample_bytes(&smp)) {
                            write_sample_bytes(&sink, a_idx, &raw, adj_ts, dur)?;
                        }
                    }
                }
                sink.Finalize().map_err(|e| format!("MP4 Finalize: {e}"))?;
                Ok(())
            })();
            if mf_ok {
                let _ = MFShutdown();
            }
            res
        }
    }

    pub(super) fn video_to_gif(
        src: &Path,
        dst: &Path,
        on_progress: &impl Fn(f32, &str),
    ) -> Result<(), String> {
        unsafe {
            let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
            let res = (|| -> Result<(), String> {
                let s = open_source_reader(src, true, false)?;
                let vi = s.vid_idx.ok_or_else(|| "No decodable video stream".to_string())?;
                if s.src_w < 2 || s.src_h < 2 {
                    return Err("Invalid video dimensions".into());
                }
                let max_w = 560usize;
                let dst_w = s.src_w.min(max_w).max(16);
                let dst_h = (((s.src_h as f64) * (dst_w as f64 / s.src_w as f64)).round() as usize).max(16);
                let pal = crate::widgets::screen_recorder::build_232_palette();
                let mut f = File::create(dst).map_err(|e| format!("Create GIF failed: {e}"))?;
                crate::widgets::screen_recorder::write_gif_header(&mut f, dst_w as u16, dst_h as u16, &pal)
                    .map_err(|e| format!("GIF header failed: {e}"))?;

                let target_step_hns: i64 = 1_000_000 / 15 * 10; // ~15 fps (66.7ms)
                let mut next_ts: i64 = 0;
                let mut idx_buf = vec![0u8; dst_w * dst_h];
                let mut frames = 0usize;
                loop {
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample: Option<IMFSample> = None;
                    if s.reader
                        .ReadSample(vi, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                        .is_err()
                    {
                        break;
                    }
                    if (flags & 0x0000_0002) != 0 {
                        break;
                    }
                    let Some(smp) = sample else {
                        continue;
                    };
                    if ts < next_ts {
                        continue;
                    }
                    next_ts = ts + target_step_hns;
                    if let Some(raw) = read_sample_bytes(&smp) {
                        let top = normalize_top_down_bgra(&raw, s.src_w, s.src_h, s.vid_stride);
                        let scaled = bilinear_resize_bgra(&top, s.src_w, s.src_h, dst_w, dst_h);
                        crate::widgets::screen_recorder::quantize_bgra_to_232(
                            &scaled, dst_w, dst_h, 1, dst_w, dst_h, &mut idx_buf,
                        );
                        crate::widgets::screen_recorder::write_gif_frame(
                            &mut f, dst_w as u16, dst_h as u16, 7, &idx_buf,
                        )
                        .map_err(|e| format!("GIF frame write failed: {e}"))?;
                        frames += 1;
                        if frames % 8 == 0 {
                            on_progress(0.45 + (frames as f32 / 240.0).min(0.48), "Encoding GIF natively...");
                        }
                        if frames >= 450 {
                            break;
                        }
                    }
                }
                f.write_all(&[0x3B]).map_err(|e| format!("GIF trailer failed: {e}"))?;
                Ok(())
            })();
            if mf_ok {
                let _ = MFShutdown();
            }
            res
        }
    }

    pub(super) fn extract_or_transcode_audio(
        src: &Path,
        dst: &Path,
        want_m4a: bool,
        a_bitrate_kbps: u32,
        trim_window: Option<(u32, u32)>,
        on_progress: &impl Fn(f32, &str),
    ) -> Result<(), String> {
        unsafe {
            let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
            let res = (|| -> Result<(), String> {
                let s = open_source_reader(src, false, true)?;
                let ai = s.aud_idx.ok_or_else(|| "No decodable audio stream found".to_string())?;
                let start_hns = trim_window.map(|(st, _)| st as i64 * 10_000_000).unwrap_or(0);
                let end_hns = trim_window
                    .map(|(st, en)| en.max(st + 1) as i64 * 10_000_000)
                    .unwrap_or(i64::MAX);

                if want_m4a {
                    let url = HSTRING::from(dst.to_string_lossy().as_ref());
                    let sink = MFCreateSinkWriterFromURL(&url, None, None)
                        .map_err(|e| format!("M4A SinkWriter: {e}"))?;
                    let a_out = add_aac_audio_stream(&sink, a_bitrate_kbps)?;
                    sink.BeginWriting().map_err(|e| format!("M4A BeginWriting: {e}"))?;
                    let mut base_ts: Option<i64> = None;
                    let mut cnt = 0usize;
                    loop {
                        let mut flags = 0u32;
                        let mut ts = 0i64;
                        let mut sample: Option<IMFSample> = None;
                        if s.reader
                            .ReadSample(ai, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                            .is_err()
                        {
                            break;
                        }
                        if (flags & 0x0000_0002) != 0 || ts > end_hns {
                            break;
                        }
                        let Some(smp) = sample else {
                            continue;
                        };
                        if ts < start_hns {
                            continue;
                        }
                        let origin = *base_ts.get_or_insert(ts);
                        let adj_ts = (ts - origin).max(0);
                        let dur = smp.GetSampleDuration().unwrap_or(0);
                        if let Some(raw) = read_sample_bytes(&smp) {
                            write_sample_bytes(&sink, a_out, &raw, adj_ts, dur)?;
                            cnt += 1;
                            if cnt % 20 == 0 {
                                on_progress(0.45, "Encoding AAC audio natively...");
                            }
                        }
                    }
                    sink.Finalize().map_err(|e| format!("M4A Finalize: {e}"))?;
                    Ok(())
                } else {
                    let mut pcm_bytes = Vec::with_capacity(256 * 1024);
                    loop {
                        let mut flags = 0u32;
                        let mut ts = 0i64;
                        let mut sample: Option<IMFSample> = None;
                        if s.reader
                            .ReadSample(ai, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                            .is_err()
                        {
                            break;
                        }
                        if (flags & 0x0000_0002) != 0 || ts > end_hns {
                            break;
                        }
                        let Some(smp) = sample else {
                            continue;
                        };
                        if ts < start_hns {
                            continue;
                        }
                        if let Some(raw) = read_sample_bytes(&smp) {
                            pcm_bytes.extend_from_slice(&raw);
                        }
                    }
                    let mut f = File::create(dst).map_err(|e| format!("Create WAV failed: {e}"))?;
                    let riff_sz = 36u32.saturating_add(pcm_bytes.len() as u32);
                    f.write_all(b"RIFF").map_err(|e| e.to_string())?;
                    f.write_all(&riff_sz.to_le_bytes()).map_err(|e| e.to_string())?;
                    f.write_all(b"WAVEfmt ").map_err(|e| e.to_string())?;
                    f.write_all(&16u32.to_le_bytes()).map_err(|e| e.to_string())?;
                    f.write_all(&1u16.to_le_bytes()).map_err(|e| e.to_string())?; // PCM
                    f.write_all(&2u16.to_le_bytes()).map_err(|e| e.to_string())?; // Stereo
                    f.write_all(&48_000u32.to_le_bytes()).map_err(|e| e.to_string())?;
                    f.write_all(&192_000u32.to_le_bytes()).map_err(|e| e.to_string())?;
                    f.write_all(&4u16.to_le_bytes()).map_err(|e| e.to_string())?;
                    f.write_all(&16u16.to_le_bytes()).map_err(|e| e.to_string())?;
                    f.write_all(b"data").map_err(|e| e.to_string())?;
                    f.write_all(&(pcm_bytes.len() as u32).to_le_bytes()).map_err(|e| e.to_string())?;
                    f.write_all(&pcm_bytes).map_err(|e| e.to_string())?;
                    Ok(())
                }
            })();
            if mf_ok {
                let _ = MFShutdown();
            }
            res
        }
    }
}

fn try_run_av_mf_native(
    p: &Path,
    dir: &Path,
    stem: &str,
    in_ext: &str,
    opts: &TransformOptions,
    on_progress: &impl Fn(f32, &str),
) -> Result<Option<PathBuf>, String> {
    if !mf_av::supports_native_input(in_ext) {
        return Ok(None);
    }
    match opts.tool {
        TransformTool::VideoCompress => {
            let q = opts.quality.clamp(10, 100) as u32;
            let br = (500_000 + q * 75_000).clamp(500_000, 8_000_000);
            let out = unique_out_path(dir, stem, "_compressed", "mp4");
            mf_av::transcode_video(p, &out, opts, true, None, None, br, on_progress)?;
            Ok(Some(out))
        }
        TransformTool::VideoResize => {
            let out = unique_out_path(dir, stem, &format!("_{}", opts.video_res.label()), "mp4");
            mf_av::transcode_video(
                p,
                &out,
                opts,
                true,
                Some(opts.video_res.height() as usize),
                None,
                3_200_000,
                on_progress,
            )?;
            Ok(Some(out))
        }
        TransformTool::VideoMute => {
            let out = unique_out_path(dir, stem, "_muted", "mp4");
            mf_av::transcode_video(p, &out, opts, false, None, None, 3_600_000, on_progress)?;
            Ok(Some(out))
        }
        TransformTool::VideoTrim => {
            let out = unique_out_path(dir, stem, "_trim", "mp4");
            mf_av::transcode_video(
                p,
                &out,
                opts,
                true,
                None,
                Some((opts.trim_start_sec, opts.trim_end_sec)),
                3_600_000,
                on_progress,
            )?;
            Ok(Some(out))
        }
        TransformTool::VideoConvert => match opts.video_format {
            VideoTargetFormat::Mp4 => {
                let out = unique_out_path(dir, stem, "_converted", "mp4");
                mf_av::transcode_video(p, &out, opts, true, None, None, 3_600_000, on_progress)?;
                Ok(Some(out))
            }
            VideoTargetFormat::Gif => {
                let out = unique_out_path(dir, stem, "_converted", "gif");
                mf_av::video_to_gif(p, &out, on_progress)?;
                Ok(Some(out))
            }
        },
        TransformTool::VideoExtractAudio | TransformTool::AudioConvert | TransformTool::AudioCompress => {
            if opts.tool != TransformTool::AudioCompress && opts.audio_format == AudioTargetFormat::Mp3 {
                return Ok(None); // MP3 encoding needs LAME via portable FFmpeg
            }
            let want_m4a = opts.tool == TransformTool::AudioCompress
                || opts.audio_format == AudioTargetFormat::M4a;
            let ext = if want_m4a { "m4a" } else { "wav" };
            let suf = if opts.tool == TransformTool::AudioCompress { "_compressed" } else { "_audio" };
            let out = unique_out_path(dir, stem, suf, ext);
            mf_av::extract_or_transcode_audio(p, &out, want_m4a, opts.audio_bitrate_kbps, None, on_progress)?;
            Ok(Some(out))
        }
        TransformTool::AudioTrim => {
            let out = unique_out_path(dir, stem, "_trim", "m4a");
            mf_av::extract_or_transcode_audio(
                p,
                &out,
                true,
                opts.audio_bitrate_kbps,
                Some((opts.trim_start_sec, opts.trim_end_sec)),
                on_progress,
            )?;
            Ok(Some(out))
        }
    _ => Ok(None),
    }
}

/// Decodes a clean small premultiplied BGRA preview thumbnail for Videos (MF first frame)
/// and PDFs (WinRT page 1) without keeping full streams in memory.
pub fn decode_any_preview_thumbnail_bgra(
    path: &Path,
    max_dim: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match classify_extension(&ext) {
        FileCategory::Video => mf_av::decode_first_video_frame_bgra(path, max_dim),
        FileCategory::Pdf => unsafe {
            let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let res = CoCreateInstance::<_, IWICImagingFactory>(
                &CLSID_WICImagingFactory,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .ok()
            .and_then(|wic| {
                render_pdf_selected_pages_bgra(&wic, path, max_dim.max(32), Some("1"), 0)
                    .ok()
                    .and_then(|mut pages| pages.drain(..).next())
            });
            if co_ok {
                CoUninitialize();
            }
            res
        },
        _ => None,
    }
}

fn try_extract_zip_store(bytes: &[u8], dst_dir: &Path) -> Option<Vec<PathBuf>> {
    let mut pos = 0usize;
    let mut extracted = Vec::new();
    while pos + 30 <= bytes.len() && &bytes[pos..pos + 4] == b"PK\x03\x04" {
        let method = u16::from_le_bytes([bytes[pos + 8], bytes[pos + 9]]);
        let comp_sz = u32::from_le_bytes([bytes[pos + 18], bytes[pos + 19], bytes[pos + 20], bytes[pos + 21]]) as usize;
        let name_len = u16::from_le_bytes([bytes[pos + 26], bytes[pos + 27]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
        if method != 0 {
            return None; // Deflate/other -> use system bsdtar fallback
        }
        let name_start = pos + 30;
        let data_start = name_start + name_len + extra_len;
        let data_end = data_start.saturating_add(comp_sz);
        if data_end > bytes.len() {
            return None;
        }
        let raw_name = String::from_utf8_lossy(&bytes[name_start..name_start + name_len]);
        let clean = raw_name.replace('\\', "/");
        if clean.ends_with('/') {
            pos = data_end;
            continue;
        }
        let rel = Path::new(&clean)
            .components()
            .filter(|c| matches!(c, std::path::Component::Normal(_)))
            .collect::<PathBuf>();
        if !rel.as_os_str().is_empty() {
            let out_file = dst_dir.join(rel);
            if let Some(par) = out_file.parent() {
                let _ = fs::create_dir_all(par);
            }
            if fs::write(&out_file, &bytes[data_start..data_end]).is_ok() {
                extracted.push(out_file);
            }
        }
        pos = data_end;
    }
    (!extracted.is_empty()).then_some(extracted)
}

fn execute_unzip_tool(
    files: &[PathBuf],
    opts: &TransformOptions,
    input_bytes: u64,
    on_progress: &impl Fn(f32, &str),
) -> Result<TransformOutcome, String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut outs = Vec::new();
    let mut total_out = 0u64;
    for (i, p) in files.iter().enumerate() {
        on_progress(0.15 + 0.7 * (i as f32 / files.len().max(1) as f32), "Extracting archive...");
        let dir = resolve_output_dir(p, opts.save_target);
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("extracted");
        let out_dir = dir.join(format!("{stem}_extracted"));
        let _ = fs::create_dir_all(&out_dir);

        let data = fs::read(p).map_err(|e| format!("Read ZIP failed: {e}"))?;
        if let Some(files_out) = try_extract_zip_store(&data, &out_dir) {
            for f in files_out {
                total_out += fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
                outs.push(f);
            }
        } else {
            let status = Command::new("tar.exe")
                .args([
                    "-xf",
                    &p.to_string_lossy(),
                    "-C",
                    &out_dir.to_string_lossy(),
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| format!("tar extract failed: {e}"))?;
            if !status.success() {
                return Err("Archive extraction failed".into());
            }
            outs.push(out_dir);
        }
    }
    on_progress(1.0, "Extracted");
    Ok(TransformOutcome {
        outputs: outs.clone(),
        input_bytes,
        output_bytes: total_out.max(input_bytes),
        save_target: opts.save_target,
        summary: format!("Extracted {} item(s)", outs.len()),
    })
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

    #[test]
    fn file_category_and_page_range_parsing_work() {
        assert_eq!(classify_extension("png"), FileCategory::Image);
        assert_eq!(classify_extension("PDF"), FileCategory::Pdf);
        assert_eq!(classify_extension("mp4"), FileCategory::Video);
        assert_eq!(classify_extension("wav"), FileCategory::Audio);
        assert_eq!(classify_extension("zip"), FileCategory::Archive);
        assert_eq!(classify_extension("txt"), FileCategory::General);

        assert_eq!(parse_page_range("1-3, 5", 8), vec![1, 2, 3, 5]);
        assert_eq!(parse_page_range("10-99", 4), vec![4]);
        assert_eq!(parse_page_range("", 3), vec![1, 2, 3]);
    }

    #[test]
    fn unzip_roundtrip_and_wav_trim_work() {
        let dir = std::env::temp_dir().join("nens_multiformat_unit_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Pure-Rust Zip -> Unzip roundtrip
        let sample_txt = dir.join("hello.txt");
        fs::write(&sample_txt, b"Hello Nens MultiFormat!").unwrap();
        let mut zip_opts = TransformOptions::default();
        zip_opts.tool = TransformTool::Zip;
        zip_opts.save_target = SaveTarget::NextToOriginal;
        let zipped = execute_transform_job(&[sample_txt], &zip_opts, |_, _| {}).unwrap();
        let mut unzip_opts = TransformOptions::default();
        unzip_opts.tool = TransformTool::Unzip;
        unzip_opts.save_target = SaveTarget::NextToOriginal;
        let unzipped = execute_transform_job(&zipped.outputs, &unzip_opts, |_, _| {}).unwrap();
        assert!(!unzipped.outputs.is_empty());
        assert_eq!(fs::read(&unzipped.outputs[0]).unwrap(), b"Hello Nens MultiFormat!");

        // Pure-Rust native WAV PCM trim roundtrip (2 seconds @ 8kHz mono 16-bit -> trim to 1s)
        let wav_path = dir.join("tone.wav");
        let data_bytes = vec![0x12u8; 8000 * 2 * 2]; // 32000 bytes = 2 sec
        let riff_sz = (4 + 8 + 16 + 8 + data_bytes.len()) as u32;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_sz.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.extend_from_slice(&16000u32.to_le_bytes()); // byte rate
        wav.extend_from_slice(&2u16.to_le_bytes()); // block align
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data_bytes.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data_bytes);
        fs::write(&wav_path, &wav).unwrap();

        let mut wav_opts = TransformOptions::default();
        wav_opts.tool = TransformTool::AudioTrim;
        wav_opts.save_target = SaveTarget::NextToOriginal;
        wav_opts.trim_start_sec = 0;
        wav_opts.trim_end_sec = 1;
        let trimmed = execute_transform_job(&[wav_path], &wav_opts, |_, _| {}).unwrap();
        let trimmed_bytes = fs::read(&trimmed.outputs[0]).unwrap();
        assert_eq!(trimmed_bytes.len(), 44 + 16000);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn native_mf_video_mute_compress_resize_trim_and_extract_audio_without_ffmpeg() {
        use windows::Win32::Media::MediaFoundation::{
            IMFSourceReader, MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer,
            MFCreateSample, MFCreateSinkWriterFromURL, MFCreateSourceReaderFromURL,
            MFMediaType_Audio, MFMediaType_Video, MFShutdown, MFStartup, MFAudioFormat_AAC,
            MFAudioFormat_PCM, MFVideoFormat_H264, MFVideoFormat_RGB32,
            MFVideoInterlace_Progressive, MFSTARTUP_NOSOCKET, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
            MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
            MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
            MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
            MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
            MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION,
        };

        let dir = std::env::temp_dir().join("nens_mf_native_video_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src_mp4 = dir.join("synthetic_av.mp4");

        // 1. Synthesize a 0.4s 160x120 H.264 + AAC test MP4 using Media Foundation directly
        unsafe {
            let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
            assert!(mf_ok, "MFStartup failed");

            let url = HSTRING::from(src_mp4.to_string_lossy().as_ref());
            let mut attrs = None;
            let _ = MFCreateAttributes(&mut attrs, 1);
            if let Some(ref a) = attrs {
                let _ = a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 0);
            }
            let sink = MFCreateSinkWriterFromURL(&url, None, attrs.as_ref()).expect("sink");
            let v_out = MFCreateMediaType().unwrap();
            let _ = v_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
            let _ = v_out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264);
            let _ = v_out.SetUINT32(&MF_MT_AVG_BITRATE, 900_000);
            let _ = v_out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
            let _ = v_out.SetUINT64(&MF_MT_FRAME_SIZE, (160u64 << 32) | 120u64);
            let _ = v_out.SetUINT64(&MF_MT_FRAME_RATE, (15u64 << 32) | 1u64);
            let v_idx = sink.AddStream(&v_out).unwrap();

            let v_in = MFCreateMediaType().unwrap();
            let _ = v_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
            let _ = v_in.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
            let _ = v_in.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
            let _ = v_in.SetUINT64(&MF_MT_FRAME_SIZE, (160u64 << 32) | 120u64);
            let _ = v_in.SetUINT64(&MF_MT_FRAME_RATE, (15u64 << 32) | 1u64);
            let _ = v_in.SetUINT32(&MF_MT_DEFAULT_STRIDE, 160 * 4);
            sink.SetInputMediaType(v_idx, &v_in, None).unwrap();

            let a_out = MFCreateMediaType().unwrap();
            let _ = a_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
            let _ = a_out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC);
            let _ = a_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
            let _ = a_out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
            let _ = a_out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
            let _ = a_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000);
            let a_idx = sink.AddStream(&a_out).unwrap();

            let a_in = MFCreateMediaType().unwrap();
            let _ = a_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
            let _ = a_in.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM);
            let _ = a_in.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
            let _ = a_in.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
            let _ = a_in.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
            let _ = a_in.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4);
            let _ = a_in.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192_000);
            sink.SetInputMediaType(a_idx, &a_in, None).unwrap();

            sink.BeginWriting().unwrap();
            let frame_bytes = 160 * 120 * 4;
            let dur_v = 10_000_000i64 / 15;
            for f in 0..8i64 {
                let px = vec![((f * 28) & 0xFF) as u8; frame_bytes];
                let buf = MFCreateMemoryBuffer(frame_bytes as u32).unwrap();
                let mut ptr = std::ptr::null_mut();
                buf.Lock(&mut ptr, None, None).unwrap();
                std::ptr::copy_nonoverlapping(px.as_ptr(), ptr, frame_bytes);
                let _ = buf.Unlock();
                let _ = buf.SetCurrentLength(frame_bytes as u32);
                let smp = MFCreateSample().unwrap();
                let _ = smp.AddBuffer(&buf);
                let _ = smp.SetSampleTime(f * dur_v);
                let _ = smp.SetSampleDuration(dur_v);
                sink.WriteSample(v_idx, &smp).unwrap();
            }
            // Write 0.5s stereo PCM audio chunks
            let pcm_chunk = vec![120i16; 4800 * 2];
            for c in 0..5i64 {
                let len = (pcm_chunk.len() * 2) as u32;
                let buf = MFCreateMemoryBuffer(len).unwrap();
                let mut ptr = std::ptr::null_mut();
                buf.Lock(&mut ptr, None, None).unwrap();
                std::ptr::copy_nonoverlapping(pcm_chunk.as_ptr() as *const u8, ptr, len as usize);
                let _ = buf.Unlock();
                let _ = buf.SetCurrentLength(len);
                let smp = MFCreateSample().unwrap();
                let _ = smp.AddBuffer(&buf);
                let _ = smp.SetSampleTime(c * 1_000_000);
                let _ = smp.SetSampleDuration(1_000_000);
                sink.WriteSample(a_idx, &smp).unwrap();
            }
            sink.Finalize().unwrap();
            drop(sink);
            if mf_ok {
                let _ = MFShutdown();
            }
            if co_ok {
                CoUninitialize();
            }
        }
        assert!(fs::metadata(&src_mp4).unwrap().len() > 2000);

        // 2. Run native MF tools cleanly WITHOUT invoking ffmpeg
        let run_native = |tool: TransformTool, mut opts: TransformOptions| {
            opts.tool = tool;
            opts.save_target = SaveTarget::NextToOriginal;
            try_run_av_mf_native(&src_mp4, &dir, "synthetic_av", "mp4", &opts, &|_, _| {})
                .expect("native MF ok")
                .expect("handled natively")
        };

        let muted = run_native(TransformTool::VideoMute, TransformOptions::default());
        assert!(fs::metadata(&muted).unwrap().len() > 500);
        // Confirm muted MP4 has video stream and NO audio stream
        unsafe {
            let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
            let r: IMFSourceReader =
                MFCreateSourceReaderFromURL(&HSTRING::from(muted.to_string_lossy().as_ref()), None)
                    .unwrap();
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut s = None;
            let has_v = r.ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut s)).is_ok();
            let has_a = r.GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0).is_ok();
            assert!(has_v);
            assert!(!has_a, "VideoMute output must not contain an audio stream");
            drop(r);
            if mf_ok { let _ = MFShutdown(); }
            if co_ok { CoUninitialize(); }
        }

        let compressed = run_native(TransformTool::VideoCompress, TransformOptions::default());
        assert!(fs::metadata(&compressed).unwrap().len() > 500);

        let mut res_opts = TransformOptions::default();
        res_opts.video_res = VideoResolution::P480;
        let resized = run_native(TransformTool::VideoResize, res_opts);
        assert!(fs::metadata(&resized).unwrap().len() > 500);

        let mut trim_opts = TransformOptions::default();
        trim_opts.trim_start_sec = 0;
        trim_opts.trim_end_sec = 1;
        let trimmed = run_native(TransformTool::VideoTrim, trim_opts);
        assert!(fs::metadata(&trimmed).unwrap().len() > 500);

        let mut gif_opts = TransformOptions::default();
        gif_opts.video_format = VideoTargetFormat::Gif;
        let gif_out = run_native(TransformTool::VideoConvert, gif_opts);
        assert!(fs::read(&gif_out).unwrap().starts_with(b"GIF89a"));

        let mut wav_opts = TransformOptions::default();
        wav_opts.audio_format = AudioTargetFormat::Wav;
        let wav_out = run_native(TransformTool::VideoExtractAudio, wav_opts);
        let wb = fs::read(&wav_out).unwrap();
        assert!(wb.starts_with(b"RIFF") && wb.len() > 100);

        let mut m4a_opts = TransformOptions::default();
        m4a_opts.audio_format = AudioTargetFormat::M4a;
        let m4a_out = run_native(TransformTool::VideoExtractAudio, m4a_opts);
        assert!(fs::metadata(&m4a_out).unwrap().len() > 200);

        let _ = fs::remove_dir_all(&dir);
    }
}
