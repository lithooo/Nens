//! Local File Transform Studio (Pure Native Rust + Windows WIC / WinRT PDF / ffmpeg)
//! Implements smart file-type-aware transformations across Images, PDFs, Video, Audio, and Archives.

use std::collections::{BTreeSet, VecDeque};
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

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
    Desktop,
    Downloads,
    Shelf,
    NextToOriginal,
    SendToPhone,
    CustomFolder,
}

impl SaveTarget {
    #[allow(dead_code)]
    pub const ALL: [SaveTarget; 6] = [
        SaveTarget::Desktop,
        SaveTarget::Downloads,
        SaveTarget::Shelf,
        SaveTarget::NextToOriginal,
        SaveTarget::SendToPhone,
        SaveTarget::CustomFolder,
    ];

    pub const PRESET_TARGETS: [SaveTarget; 5] = [
        SaveTarget::Desktop,
        SaveTarget::Downloads,
        SaveTarget::Shelf,
        SaveTarget::NextToOriginal,
        SaveTarget::SendToPhone,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Downloads => "Downloads",
            Self::Shelf => "Shelf",
            Self::NextToOriginal => "Next to Original",
            Self::SendToPhone => "Send to Phone",
            Self::CustomFolder => "Custom Folder",
        }
    }

    pub fn from_label(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "next to original" | "original" => Self::NextToOriginal,
            "downloads" => Self::Downloads,
            "shelf" => Self::Shelf,
            "send to phone" | "phone" => Self::SendToPhone,
            "custom folder" | "custom" => Self::CustomFolder,
            _ => Self::Desktop,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchItemStatus {
    Queued,
    Processing,
    Done,
    Failed,
    Cancelled,
}

impl BatchItemStatus {
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Processing => "Running",
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }
}

#[derive(Debug, Clone)]
pub struct BatchProgressUpdate {
    pub current_idx: usize,
    pub total: usize,
    pub item_status: BatchItemStatus,
    pub overall_fraction: f32,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct BatchQueueItem {
    #[allow(dead_code)]
    pub path: PathBuf,
    pub name: String,
    pub status: BatchItemStatus,
    pub detail: String,
}

pub fn build_batch_queue(files: &[PathBuf]) -> Vec<BatchQueueItem> {
    files
        .iter()
        .map(|p| BatchQueueItem {
            path: p.clone(),
            name: p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file")
                .to_string(),
            status: BatchItemStatus::Queued,
            detail: String::new(),
        })
        .collect()
}

#[allow(dead_code)]
pub fn batch_progress_fraction(statuses: &[BatchItemStatus]) -> f32 {
    if statuses.is_empty() {
        return 0.0;
    }
    let score: f32 = statuses
        .iter()
        .map(|s| match s {
            BatchItemStatus::Done | BatchItemStatus::Failed | BatchItemStatus::Cancelled => 1.0,
            BatchItemStatus::Processing => 0.45,
            BatchItemStatus::Queued => 0.0,
        })
        .sum();
    (score / statuses.len() as f32).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TargetSizePreset {
    Off,
    Under8Mb,
    Under25Mb,
    CustomMb(f32),
}

impl TargetSizePreset {
    pub fn target_mb(self) -> Option<f32> {
        match self {
            Self::Off => None,
            Self::Under8Mb => Some(8.0),
            Self::Under25Mb => Some(25.0),
            Self::CustomMb(v) => Some(v.clamp(0.2, 4096.0)),
        }
    }

    #[allow(dead_code)]
    pub fn target_bytes(self) -> Option<u64> {
        self.target_mb()
            .map(|mb| ((mb as f64) * 1_048_576.0).round() as u64)
    }

    pub fn label(self) -> String {
        match self {
            Self::Off => "Off".into(),
            Self::Under8Mb => "< 8 MB (Discord)".into(),
            Self::Under25Mb => "< 25 MB (Email)".into(),
            Self::CustomMb(v) => format!("< {v:.1} MB"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoBitratePlan {
    pub video_kbps: u32,
    pub audio_kbps: u32,
    pub total_kbps: u32,
    pub fits_target: bool,
}

/// Pure estimator computing target video and audio bitrates (kbps) from target byte budget and duration.
pub fn calculate_video_target_bitrates(
    target_bytes: u64,
    duration_secs: f64,
    has_audio: bool,
) -> VideoBitratePlan {
    let dur = duration_secs.max(0.5);
    // Reserve 5% for MP4 container muxing overhead so output stays strictly under budget.
    let usable_bits = (target_bytes as f64) * 8.0 * 0.95;
    let total_kbps = (usable_bits / dur / 1000.0).floor().max(1.0) as u32;
    let audio_kbps = if !has_audio {
        0
    } else if total_kbps >= 900 {
        128
    } else if total_kbps >= 450 {
        96
    } else if total_kbps >= 220 {
        64
    } else {
        48
    };
    let fits_target = total_kbps >= audio_kbps + 120;
    let video_kbps = total_kbps.saturating_sub(audio_kbps).clamp(120, 25_000);
    VideoBitratePlan {
        video_kbps,
        audio_kbps,
        total_kbps,
        fits_target,
    }
}

/// Pure binary search returning the highest quality in `low..=high` whose byte size is `<= target_bytes`.
#[allow(dead_code)]
pub fn binary_search_max_quality_under_target(
    low: u8,
    high: u8,
    target_bytes: usize,
    mut size_at_quality: impl FnMut(u8) -> usize,
) -> Option<u8> {
    if low > high {
        return None;
    }
    let mut lo = low;
    let mut hi = high;
    let mut best: Option<u8> = None;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        if size_at_quality(mid) <= target_bytes {
            best = Some(mid);
            if mid == u8::MAX {
                break;
            }
            lo = mid + 1;
        } else {
            if mid == 0 {
                break;
            }
            hi = mid - 1;
        }
    }
    best
}

#[derive(Debug, Clone)]
pub struct TransformOptions {
    pub tool: TransformTool,
    pub format: ConvertFormat,
    pub save_target: SaveTarget,
    pub custom_output_dir: Option<PathBuf>,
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
    pub pdf_page_order: Vec<usize>,
}

impl Default for TransformOptions {
    fn default() -> Self {
        Self {
            tool: TransformTool::Compress,
            format: ConvertFormat::Jpeg,
            save_target: SaveTarget::Desktop,
            custom_output_dir: None,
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
            pdf_page_order: Vec::new(),
        }
    }
}

impl TransformOptions {
    pub fn display_save_target(&self) -> String {
        if self.save_target == SaveTarget::CustomFolder {
            if let Some(ref p) = self.custom_output_dir {
                let name = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(n) = name {
                    return n.to_string();
                }
                let raw = p.to_string_lossy();
                if !raw.trim().is_empty() {
                    return raw.into_owned();
                }
            }
        }
        self.save_target.label().to_string()
    }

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

#[derive(Debug, Clone, Default)]
pub struct MediaProbeInfo {
    pub width: u32,
    pub height: u32,
    pub duration_secs: f64,
    pub fps: f32,
    #[allow(dead_code)]
    pub has_audio: bool,
    pub page_count: u32,
    #[allow(dead_code)]
    pub file_size: u64,
}

#[derive(Debug, Clone)]
pub struct PreviewResult {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub probe: MediaProbeInfo,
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
        TransformTool::Convert => {
            let mut out = match opts.format {
                ConvertFormat::Jpeg => ((orig as f64) * 0.42).round() as u64,
                ConvertFormat::Webp => ((orig as f64) * 0.34).round() as u64,
                ConvertFormat::Png => ((orig as f64) * 0.85).round() as u64,
                ConvertFormat::Bmp => ((orig as f64) * 2.2).round() as u64,
                ConvertFormat::Ico => 32 * 1024 * files.len().max(1) as u64,
                ConvertFormat::Pdf => ((orig as f64) * 0.52).round() as u64,
            };
            if let Some(cap_mb) = opts.max_target_mb {
                if matches!(opts.format, ConvertFormat::Jpeg | ConvertFormat::Webp) {
                    let cap = (cap_mb as f64 * 1_048_576.0) as u64;
                    out = out.min(cap * files.len().max(1) as u64);
                }
            }
            out.max(1024)
        }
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
            let mut out = ((orig as f64) * (0.18 + 0.42 * qf)).round() as u64;
            if let Some(cap_mb) = opts.max_target_mb {
                let cap = (cap_mb as f64 * 1_048_576.0) as u64;
                out = out.min(cap * files.len().max(1) as u64);
            }
            out.max(4096)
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

fn resolve_output_dir(first_file: &Path, opts: &TransformOptions) -> PathBuf {
    match opts.save_target {
        SaveTarget::NextToOriginal | SaveTarget::SendToPhone => first_file
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(std::env::temp_dir),
        SaveTarget::Desktop => std::env::var("USERPROFILE")
            .map(|h| PathBuf::from(h).join("Desktop"))
            .unwrap_or_else(|_| std::env::temp_dir()),
        SaveTarget::Downloads => std::env::var("USERPROFILE")
            .map(|h| {
                let p = PathBuf::from(h).join("Downloads");
                let _ = fs::create_dir_all(&p);
                p
            })
            .unwrap_or_else(|_| crate::config::default_phone_drop_receive_dir()),
        SaveTarget::Shelf => {
            let p = crate::config::default_phone_drop_receive_dir();
            let _ = fs::create_dir_all(&p);
            p
        }
        SaveTarget::CustomFolder => {
            if let Some(ref custom) = opts.custom_output_dir {
                if !custom.as_os_str().is_empty() {
                    let _ = fs::create_dir_all(custom);
                    return custom.clone();
                }
            }
            std::env::var("USERPROFILE")
                .map(|h| PathBuf::from(h).join("Desktop"))
                .unwrap_or_else(|_| std::env::temp_dir())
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

#[allow(dead_code)]
pub fn execute_transform_job(
    files: &[PathBuf],
    opts: &TransformOptions,
    on_progress: impl Fn(f32, &str),
) -> Result<TransformOutcome, String> {
    let cancel = AtomicBool::new(false);
    execute_transform_job_cancellable(files, opts, &cancel, on_progress)
}

pub fn execute_transform_job_cancellable(
    files: &[PathBuf],
    opts: &TransformOptions,
    cancel: &AtomicBool,
    on_progress: impl Fn(f32, &str),
) -> Result<TransformOutcome, String> {
    execute_transform_job_with_batch(files, opts, cancel, |u| {
        on_progress(u.overall_fraction, &u.message);
    })
}

pub fn execute_transform_job_with_batch(
    files: &[PathBuf],
    opts: &TransformOptions,
    cancel: &AtomicBool,
    on_batch: impl Fn(BatchProgressUpdate),
) -> Result<TransformOutcome, String> {
    if files.is_empty() {
        return Err("Add at least one file".into());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled by user".into());
    }
    let total = files.len().max(1);
    let on_progress = |frac: f32, msg: &str| {
        on_batch(BatchProgressUpdate {
            current_idx: 0,
            total,
            item_status: BatchItemStatus::Processing,
            overall_fraction: frac,
            message: msg.to_string(),
        });
    };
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
                let dir = resolve_output_dir(&files[0], opts);
                let out = unique_out_path(&dir, &opts.pdf_name, "", "pdf");
                let mut pages = Vec::new();
                for (i, p) in files.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        on_batch(BatchProgressUpdate {
                            current_idx: i,
                            total,
                            item_status: BatchItemStatus::Cancelled,
                            overall_fraction: i as f32 / total as f32,
                            message: "Cancelled by user".into(),
                        });
                        return Err("Cancelled by user".into());
                    }
                    on_batch(BatchProgressUpdate {
                        current_idx: i,
                        total,
                        item_status: BatchItemStatus::Processing,
                        overall_fraction: 0.15 + 0.70 * (i as f32 / total as f32),
                        message: format!("Embedding page {}/{total}...", i + 1),
                    });
                    if let Ok((w, h, bgra)) = decode_file_bgra(&wic, p) {
                        let jpg = encode_bgra_jpeg(&wic, w, h, &bgra, 86)?;
                        pages.push((w, h, jpg));
                    }
                    on_batch(BatchProgressUpdate {
                        current_idx: i,
                        total,
                        item_status: BatchItemStatus::Done,
                        overall_fraction: 0.15 + 0.70 * ((i + 1) as f32 / total as f32),
                        message: format!("Embedded page {}/{total}", i + 1),
                    });
                }
                if pages.is_empty() {
                    return Err("Combine PDF requires at least one readable image".into());
                }
                let pdf = build_multi_image_pdf(&pages);
                fs::write(&out, &pdf).map_err(|e| format!("Write PDF failed: {e}"))?;
                let ob = fs::metadata(&out).map(|m| m.len()).unwrap_or(pdf.len() as u64);
                on_batch(BatchProgressUpdate {
                    current_idx: total - 1,
                    total,
                    item_status: BatchItemStatus::Done,
                    overall_fraction: 1.0,
                    message: "PDF Ready".into(),
                });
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
                let dir = resolve_output_dir(&files[0], opts);
                let out = unique_out_path(&dir, &opts.zip_name, "", "zip");
                let zip_bytes = build_zip_archive(files, &on_progress)?;
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled by user".into());
                }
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
                    if cancel.load(Ordering::Relaxed) {
                        on_batch(BatchProgressUpdate {
                            current_idx: i,
                            total,
                            item_status: BatchItemStatus::Cancelled,
                            overall_fraction: i as f32 / total as f32,
                            message: "Cancelled by user".into(),
                        });
                        return Err("Cancelled by user".into());
                    }
                    on_batch(BatchProgressUpdate {
                        current_idx: i,
                        total,
                        item_status: BatchItemStatus::Processing,
                        overall_fraction: (i as f32 + 0.4) / total as f32,
                        message: format!("Renaming {}/{total}...", i + 1),
                    });
                    let dir = resolve_output_dir(p, opts);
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
                    on_batch(BatchProgressUpdate {
                        current_idx: i,
                        total,
                        item_status: BatchItemStatus::Done,
                        overall_fraction: (i + 1) as f32 / total as f32,
                        message: format!("Renamed {}/{total}", i + 1),
                    });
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
            | TransformTool::PdfRotate => execute_pdf_tool(&wic, files, opts, input_bytes, cancel, &on_batch),
            TransformTool::VideoCompress
            | TransformTool::VideoConvert
            | TransformTool::VideoExtractAudio
            | TransformTool::VideoResize
            | TransformTool::VideoTrim
            | TransformTool::VideoMute
            | TransformTool::AudioConvert
            | TransformTool::AudioCompress
            | TransformTool::AudioTrim => execute_av_tool(files, opts, input_bytes, cancel, &on_batch),
            _ => {
                let mut outs = Vec::new();
                let mut total_out = 0u64;
                for (i, p) in files.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        on_batch(BatchProgressUpdate {
                            current_idx: i,
                            total,
                            item_status: BatchItemStatus::Cancelled,
                            overall_fraction: i as f32 / total as f32,
                            message: "Cancelled by user".into(),
                        });
                        return Err("Cancelled by user".into());
                    }
                    on_batch(BatchProgressUpdate {
                        current_idx: i,
                        total,
                        item_status: BatchItemStatus::Processing,
                        overall_fraction: (i as f32 + 0.2) / total as f32,
                        message: format!("{} ({}/{total})...", opts.tool.label(), i + 1),
                    });
                    let (w, h, bgra) = match decode_file_bgra(&wic, p) {
                        Ok(decoded) => decoded,
                        Err(e) => {
                            on_batch(BatchProgressUpdate {
                                current_idx: i,
                                total,
                                item_status: BatchItemStatus::Failed,
                                overall_fraction: (i as f32 + 0.5) / total as f32,
                                message: e.clone(),
                            });
                            return Err(e);
                        }
                    };
                    let dir = resolve_output_dir(p, opts);
                    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("image");

                    let (bytes, ext, suf) = match opts.tool {
                        TransformTool::Compress => {
                            let target_bytes = opts
                                .max_target_mb
                                .map(|mb| (mb as f64 * 1_048_576.0) as usize);
                            let (data, out_ext) = compress_image_bytes_with_ext(
                                &wic,
                                w,
                                h,
                                &bgra,
                                opts.format,
                                opts.quality,
                                target_bytes,
                            )?;
                            (data, out_ext, "_compressed")
                        }
                        TransformTool::Convert => {
                            if let Some(mb) = opts.max_target_mb {
                                if matches!(opts.format, ConvertFormat::Jpeg | ConvertFormat::Webp) {
                                    let target_bytes = (mb as f64 * 1_048_576.0) as usize;
                                    let (data, out_ext) = compress_image_bytes_with_ext(
                                        &wic,
                                        w,
                                        h,
                                        &bgra,
                                        opts.format,
                                        opts.quality,
                                        Some(target_bytes),
                                    )?;
                                    (data, out_ext, "_converted")
                                } else {
                                    let data = convert_bgra_to_format(&wic, w, h, &bgra, opts.format, opts.quality)?;
                                    (data, opts.format.ext(), "_converted")
                                }
                            } else {
                                let data = convert_bgra_to_format(&wic, w, h, &bgra, opts.format, opts.quality)?;
                                (data, opts.format.ext(), "_converted")
                            }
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
                    on_batch(BatchProgressUpdate {
                        current_idx: i,
                        total,
                        item_status: BatchItemStatus::Done,
                        overall_fraction: (i + 1) as f32 / total as f32,
                        message: format!("Finished {}/{total}", i + 1),
                    });
                }
                on_batch(BatchProgressUpdate {
                    current_idx: total - 1,
                    total,
                    item_status: BatchItemStatus::Done,
                    overall_fraction: 1.0,
                    message: "Complete".into(),
                });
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


mod image;
mod mf_av;
mod pdf_ffmpeg;
use image::*;
use mf_av::try_run_av_mf_native;
use pdf_ffmpeg::*;
pub use image::{
    apply_rotate_bgra, build_multi_image_pdf, build_zip_archive, build_zip_from_entries,
    remove_background_local, write_sample_studio_png,
};
pub(crate) use image::{decode_file_bgra, encode_bgra_jpeg};
pub use pdf_ffmpeg::{find_ffmpeg_binary, install_portable_ffmpeg};
pub(crate) use pdf_ffmpeg::render_pdf_selected_pages_bgra;
#[cfg(test)]
pub use pdf_ffmpeg::parse_page_range;

/// Probes media/image/PDF metadata and decodes a scaled BGRA preview frame safely on a background MTA thread.
pub fn probe_and_decode_preview_mta(
    path: &Path,
    seek_secs: f64,
    max_dim: u32,
) -> Option<PreviewResult> {
    if !path.is_file() {
        return None;
    }
    let file_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match classify_extension(&ext) {
        FileCategory::Video => mf_av::probe_and_decode_video_frame_mta(path, seek_secs, max_dim),
        FileCategory::Pdf => unsafe {
            let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let res = CoCreateInstance::<_, IWICImagingFactory>(
                &CLSID_WICImagingFactory,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .ok()
            .and_then(|wic| probe_and_decode_pdf_page1(&wic, path, max_dim.max(32)));
            if co_ok {
                CoUninitialize();
            }
            res
        },
        FileCategory::Image => unsafe {
            let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let res = CoCreateInstance::<_, IWICImagingFactory>(
                &CLSID_WICImagingFactory,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .ok()
            .and_then(|wic| {
                let (orig_w, orig_h, bgra) = decode_file_bgra(&wic, path).ok()?;
                let md = max_dim.max(32) as f64;
                let scale = (md / orig_w.max(orig_h).max(1) as f64).min(1.0);
                let pw = ((orig_w as f64 * scale).round() as u32).max(8);
                let ph = ((orig_h as f64 * scale).round() as u32).max(8);
                let scaled = scale_bgra_wic(&wic, orig_w, orig_h, &bgra, pw, ph).ok()?;
                Some(PreviewResult {
                    width: pw,
                    height: ph,
                    bgra: scaled,
                    probe: MediaProbeInfo {
                        width: orig_w,
                        height: orig_h,
                        duration_secs: 0.0,
                        fps: 0.0,
                        has_audio: false,
                        page_count: 1,
                        file_size,
                    },
                })
            });
            if co_ok {
                CoUninitialize();
            }
            res
        },
        _ => None,
    }
}

/// Generates a real-time transformed image preview BGRA frame from a cached preview buffer on a worker thread.
pub fn generate_live_image_preview_bgra(
    src_w: u32,
    src_h: u32,
    src_bgra: &[u8],
    opts: &TransformOptions,
) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = CoCreateInstance::<_, IWICImagingFactory>(
            &CLSID_WICImagingFactory,
            None,
            CLSCTX_INPROC_SERVER,
        )
        .ok()
        .and_then(|wic| generate_live_image_preview_bgra_with_wic(&wic, src_w, src_h, src_bgra, opts));
        if co_ok {
            CoUninitialize();
        }
        res
    }
}

/// Decodes a clean small premultiplied BGRA preview thumbnail for Videos (MF first frame)
/// and PDFs (WinRT page 1) without keeping full streams in memory.
#[allow(dead_code)]
pub fn decode_any_preview_thumbnail_bgra(
    path: &Path,
    max_dim: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    probe_and_decode_preview_mta(path, 0.0, max_dim).map(|r| (r.width, r.height, r.bgra))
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
        let dir = resolve_output_dir(p, opts);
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
        let _mf_guard = crate::widgets::screen_stream::MF_TEST_OR_CODEC_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        use windows::Win32::Media::MediaFoundation::{
            IMFSourceReader, MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer,
            MFCreateSample, MFCreateSinkWriterFromURL, MFCreateSourceReaderFromURL,
            MFMediaType_Audio, MFMediaType_Video, MFAudioFormat_AAC,
            MFAudioFormat_PCM, MFVideoFormat_H264, MFVideoFormat_RGB32,
            MFVideoInterlace_Progressive, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
            MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
            MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
            MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
            MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
            MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
        };

        let dir = std::env::temp_dir().join("nens_mf_native_video_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src_mp4 = dir.join("synthetic_av.mp4");

        let co_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };

        // 1. Synthesize a 0.4s 160x120 H.264 + AAC test MP4 using Media Foundation directly
        unsafe {
            let mf_ok = crate::widgets::screen_stream::ensure_mf_started().is_ok();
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
        }
        assert!(fs::metadata(&src_mp4).unwrap().len() > 2000);

        // 2. Run native MF tools cleanly WITHOUT invoking ffmpeg
        let run_native = |tool: TransformTool, mut opts: TransformOptions| {
            opts.tool = tool;
            opts.save_target = SaveTarget::NextToOriginal;
            let cancel = AtomicBool::new(false);
            try_run_av_mf_native(&src_mp4, &dir, "synthetic_av", "mp4", &opts, &cancel, &|_, _| {})
                .expect("native MF ok")
                .expect("handled natively")
        };

        let muted = run_native(TransformTool::VideoMute, TransformOptions::default());
        assert!(fs::metadata(&muted).unwrap().len() > 500);
        // Confirm muted MP4 has video stream and NO audio stream
        unsafe {
            let _mf_ok = crate::widgets::screen_stream::ensure_mf_started().is_ok();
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
        if co_ok {
            unsafe {
                CoUninitialize();
            }
        }
    }

    #[test]
    fn test_transform_cancel_flag_aborts_cleanly() {
        let dir = std::env::temp_dir().join("nens_transform_cancel_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("sample.png");
        write_sample_studio_png(&src).unwrap();

        let mut opts = TransformOptions::default();
        opts.tool = TransformTool::Compress;
        opts.save_target = SaveTarget::NextToOriginal;
        let cancel = AtomicBool::new(true);
        let res = execute_transform_job_cancellable(&[src], &opts, &cancel, |_, _| {});
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("Cancelled"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_probe_nonexistent_video_returns_none() {
        let missing = Path::new("C:\\nonexistent_nens_video_test_12345.mp4");
        assert!(probe_and_decode_preview_mta(missing, 0.0, 320).is_none());
    }

    #[test]
    fn vertical_video_padded_and_negative_stride_plus_rotation_do_not_shear() {
        // Simulate a 6x10 vertical frame whose decoder buffer uses a 32-byte-aligned stride (32 bytes/row instead of 24)
        let w = 6usize;
        let h = 10usize;
        let padded_stride = 32usize;
        let mut raw_pos = vec![0xEEu8; h * padded_stride];
        for y in 0..h {
            for x in 0..w {
                let off = y * padded_stride + x * 4;
                raw_pos[off] = (x * 20) as u8;
                raw_pos[off + 1] = (y * 20) as u8;
                raw_pos[off + 2] = 0xAA;
                raw_pos[off + 3] = 0xFF;
            }
        }
        // Test explicit padded positive stride AND inferred padded stride (when MF_MT_DEFAULT_STRIDE == w*4)
        for s in [padded_stride as i32, (w * 4) as i32] {
            let norm = mf_av::normalize_top_down_bgra(&raw_pos, w, h, s);
            assert_eq!(norm.len(), w * h * 4);
            for y in 0..h {
                for x in 0..w {
                    let p = (y * w + x) * 4;
                    assert_eq!(norm[p], (x * 20) as u8, "sheared B at ({x},{y}) stride={s}");
                    assert_eq!(norm[p + 1], (y * 20) as u8, "sheared G at ({x},{y}) stride={s}");
                    assert_eq!(norm[p + 2], 0xAA);
                }
            }
        }

        // Test negative bottom-up padded stride
        let mut raw_neg = vec![0xEEu8; h * padded_stride];
        for y in 0..h {
            let src_row = h - 1 - y;
            for x in 0..w {
                let off = src_row * padded_stride + x * 4;
                raw_neg[off] = (x * 20) as u8;
                raw_neg[off + 1] = (y * 20) as u8;
                raw_neg[off + 2] = 0x55;
                raw_neg[off + 3] = 0xFF;
            }
        }
        let norm_neg = mf_av::normalize_top_down_bgra(&raw_neg, w, h, -(padded_stride as i32));
        assert_eq!(norm_neg[0], 0);
        assert_eq!(norm_neg[1], 0);
        assert_eq!(norm_neg[((h - 1) * w + (w - 1)) * 4 + 1], ((h - 1) * 20) as u8);

        // Test 90-degree rotation swaps 10x6 -> 6x10 cleanly
        let (rw, rh, rot) = apply_rotate_bgra(10, 6, &vec![0x77u8; 10 * 6 * 4], RotateOp::Cw90);
        assert_eq!((rw, rh), (6, 10));
        assert_eq!(rot.len(), 6 * 10 * 4);
    }

    #[test]
    fn target_size_bitrate_and_binary_search_math_work() {
        // 8 MB Discord target over 60 seconds with audio
        let plan = calculate_video_target_bitrates(8 * 1_048_576, 60.0, true);
        assert!(plan.fits_target);
        assert_eq!(plan.audio_kbps, 128);
        assert!(plan.video_kbps >= 850 && plan.video_kbps <= 1050);

        // No audio allocates full budget to video
        let plan_mute = calculate_video_target_bitrates(8 * 1_048_576, 60.0, false);
        assert_eq!(plan_mute.audio_kbps, 0);
        assert!(plan_mute.video_kbps > plan.video_kbps);

        // Binary search finds highest quality whose simulated size fits <= target
        let picked = binary_search_max_quality_under_target(15, 95, 4_000_000, |q| (q as usize) * 60_000);
        assert_eq!(picked, Some(66)); // 66 * 60_000 = 3_960_000 <= 4_000_000

        let none_fit = binary_search_max_quality_under_target(15, 95, 100, |q| (q as usize) * 60_000);
        assert_eq!(none_fit, None);
    }

    #[test]
    fn batch_queue_progress_and_target_presets_work() {
        let queue = build_batch_queue(&[
            PathBuf::from("a.png"),
            PathBuf::from("b.png"),
            PathBuf::from("c.png"),
        ]);
        assert_eq!(queue.len(), 3);
        assert_eq!(queue[0].status, BatchItemStatus::Queued);
        assert_eq!(
            batch_progress_fraction(&[
                BatchItemStatus::Done,
                BatchItemStatus::Processing,
                BatchItemStatus::Queued,
            ]),
            (1.0 + 0.45) / 3.0
        );
        assert_eq!(TargetSizePreset::Under8Mb.target_mb(), Some(8.0));
        assert_eq!(TargetSizePreset::Under25Mb.target_mb(), Some(25.0));
        assert_eq!(TargetSizePreset::Off.target_bytes(), None);
    }
}
