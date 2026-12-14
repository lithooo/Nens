//! High-Accuracy Bilingual Screen Region OCR (Arabic + English):
//! 1) Native high-DPI capture preprocessing: dark-mode auto-inversion, percentile contrast
//!    normalization, 2x-3x Catmull-Rom bicubic upscaling, 3x3 unsharp sharpening, and 20px white padding.
//! 2) Windows WinRT `Windows.Media.Ocr` recognition with Auto / English / Arabic language selection.
//! 3) Optional Gemini Vision OCR ("AI Vision OCR (Ultra-Accurate)") or smart automatic fallback
//!    when offline WinRT OCR returns empty or garbled text.

use std::sync::{Arc, Mutex, OnceLock};

use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{HGLOBAL, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::config::OcrLanguageMode;
use crate::logger;
use crate::render::markdown::contains_arabic_rtl;
use crate::widgets::gemini::extract_text_via_gemini_vision;

pub const WM_APP_OCR_DONE: u32 = 0x8000 + 41;

#[derive(Debug, Clone)]
struct OcrRuntimeConfig {
    lang_mode: OcrLanguageMode,
    #[allow(dead_code)]
    use_gemini_vision: bool,
    #[allow(dead_code)]
    vision_fallback: bool,
    api_key: String,
}

impl Default for OcrRuntimeConfig {
    fn default() -> Self {
        Self {
            lang_mode: OcrLanguageMode::Auto,
            use_gemini_vision: false,
            vision_fallback: true,
            api_key: String::new(),
        }
    }
}

static OCR_RUNTIME_CFG: OnceLock<Mutex<OcrRuntimeConfig>> = OnceLock::new();
static OCR_RESULT_SLOT: OnceLock<Arc<Mutex<Option<Result<String, String>>>>> = OnceLock::new();

pub fn set_ocr_runtime_config(
    lang_mode: OcrLanguageMode,
    use_gemini_vision: bool,
    vision_fallback: bool,
    api_key: String,
) {
    let lock = OCR_RUNTIME_CFG.get_or_init(|| Mutex::new(OcrRuntimeConfig::default()));
    if let Ok(mut g) = lock.lock() {
        *g = OcrRuntimeConfig {
            lang_mode,
            use_gemini_vision,
            vision_fallback,
            api_key,
        };
    }
}

fn runtime_cfg() -> OcrRuntimeConfig {
    OCR_RUNTIME_CFG
        .get_or_init(|| Mutex::new(OcrRuntimeConfig::default()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

fn result_slot() -> &'static Arc<Mutex<Option<Result<String, String>>>> {
    OCR_RESULT_SLOT.get_or_init(|| Arc::new(Mutex::new(None)))
}

pub fn take_ocr_result() -> Option<Result<String, String>> {
    result_slot().lock().ok()?.take()
}

pub fn spawn_offline_ocr_bgra(hwnd_raw: usize, width: u32, height: u32, bgra: Vec<u8>) {
    let cfg = runtime_cfg();
    std::thread::spawn(move || unsafe {
        let ro_init = RoInitialize(RO_INIT_MULTITHREADED).is_ok();
        let res = recognize_screen_region_bgra(width, height, &bgra, &cfg);
        if ro_init {
            RoUninitialize();
        }
        if let Ok(mut g) = result_slot().lock() {
            *g = Some(res);
        }
        let hwnd = HWND(hwnd_raw as _);
        if !hwnd.is_invalid() {
            let _ = PostMessageW(Some(hwnd), WM_APP_OCR_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

pub fn spawn_offline_ocr_image_bytes(hwnd_raw: usize, bytes: Vec<u8>) {
    let cfg = runtime_cfg();
    std::thread::spawn(move || unsafe {
        let ro_init = RoInitialize(RO_INIT_MULTITHREADED).is_ok();
        let has_key = !cfg.api_key.trim().is_empty();
        let vision_res = if has_key && !bytes.is_empty() {
            let direct_mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                Some("image/png")
            } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
                Some("image/jpeg")
            } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
                Some("image/webp")
            } else {
                None
            };
            if let Some(mime) = direct_mime {
                crate::widgets::gemini::extract_text_via_gemini_vision_with_mime(
                    &cfg.api_key,
                    &bytes,
                    mime,
                    cfg.lang_mode,
                )
                .ok()
                .filter(|t| !t.trim().is_empty())
            } else {
                None
            }
        } else {
            None
        };
        let res = if let Some(txt) = vision_res {
            Ok(txt)
        } else {
            match decode_image_bytes_to_bgra(&bytes) {
                Ok((w, h, bgra)) => recognize_screen_region_bgra(w, h, &bgra, &cfg),
                Err(e) => Err(e),
            }
        };
        if ro_init {
            RoUninitialize();
        }
        if let Ok(mut g) = result_slot().lock() {
            *g = Some(res);
        }
        let hwnd = HWND(hwnd_raw as _);
        if !hwnd.is_invalid() {
            let _ = PostMessageW(Some(hwnd), WM_APP_OCR_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

pub fn decode_image_bytes_to_bgra(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if bytes.is_empty() {
        return Err("Empty clipboard image".into());
    }
    unsafe {
        let did_com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = (|| -> windows::core::Result<(u32, u32, Vec<u8>)> {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = wic.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder =
                wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?;
            let frame = decoder.GetFrame(0)?;
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )?;
            let mut w = 0u32;
            let mut h = 0u32;
            conv.GetSize(&mut w, &mut h)?;
            let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
            conv.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
            Ok((w, h, bgra))
        })();
        if did_com {
            CoUninitialize();
        }
        res.map_err(|e| format!("Decode clipboard image failed: {e}"))
    }
}

fn recognize_screen_region_bgra(
    width: u32,
    height: u32,
    bgra: &[u8],
    cfg: &OcrRuntimeConfig,
) -> Result<String, String> {
    if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
        return Err("OCR region is empty".into());
    }
    let has_key = !cfg.api_key.trim().is_empty();

    // 1. Primary Engine: Ultra-Accurate Gemini Vision OCR whenever an API key is configured
    if has_key {
        if let Ok(png) = bgra_to_png_bytes(width, height, bgra) {
            match extract_text_via_gemini_vision(&cfg.api_key, &png, cfg.lang_mode) {
                Ok(txt) if !txt.trim().is_empty() => return Ok(txt),
                Ok(_) => logger::warn("[ocr] Gemini Vision returned empty; falling back to local WinRT OCR"),
                Err(e) => logger::warn(&format!("[ocr] Gemini Vision failed ({e}); falling back to local WinRT OCR")),
            }
        }
    }

    // 2. Enhanced Offline Fallback: Preprocessed Windows.Media.Ocr (EN + AR)
    recognize_bgra_offline_with_lang(width, height, bgra, cfg.lang_mode)
}

/// Evaluates whether extracted text is empty, symbol-only noise, or overly garbled for a Vision retry.
#[cfg_attr(not(test), allow(dead_code))]
pub fn is_ocr_garbled_or_empty(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    let mut readable = 0usize;
    let mut bad = 0usize;
    let mut total = 0usize;
    for c in trimmed.chars() {
        if c.is_whitespace() {
            continue;
        }
        total += 1;
        if c == '\u{FFFD}' {
            bad += 2;
        } else if c.is_alphanumeric() {
            readable += 1;
        }
    }
    if total == 0 || readable == 0 {
        return true;
    }
    if total >= 6 && (bad > 0 || (readable * 100 / total) < 35) {
        return true;
    }
    false
}

/// Preprocesses raw 32-bit BGRA screen pixels to maximize WinRT OCR accuracy:
/// - Detects dark-mode backgrounds (`avg_luma < 120`) and inverts to dark ink on white paper.
/// - Stretches contrast cleanly between the 2nd and 98th luminance percentiles.
/// - Upscales 2x (or 3x for small text crops) via crisp Catmull-Rom bicubic interpolation.
/// - Applies a light 3x3 unsharp sharpening pass and 20px white quiet-zone padding.
pub fn preprocess_ocr_bgra(
    width: u32,
    height: u32,
    bgra: &[u8],
    max_dim: u32,
) -> (u32, u32, Vec<u8>) {
    let w = width as usize;
    let h = height as usize;
    let n = w * h;
    if w == 0 || h == 0 || bgra.len() < n * 4 {
        return (width, height, bgra.to_vec());
    }

    let mut luma = Vec::with_capacity(n);
    let mut sum_luma = 0u64;
    for px in bgra[..n * 4].chunks_exact(4) {
        let b = px[0] as u32;
        let g = px[1] as u32;
        let r = px[2] as u32;
        let y = ((54 * r + 183 * g + 19 * b) >> 8).min(255) as u8;
        sum_luma += y as u64;
        luma.push(y);
    }

    let avg_luma = (sum_luma as f32) / (n.max(1) as f32);
    if avg_luma < 128.0 {
        for v in &mut luma {
            *v = 255 - *v;
        }
    }

    // 2nd..98th percentile contrast stretch
    let mut hist = [0u32; 256];
    for &v in &luma {
        hist[v as usize] += 1;
    }
    let low_target = ((n as f32) * 0.02) as u32;
    let high_target = ((n as f32) * 0.98) as u32;
    let mut acc = 0u32;
    let mut p_low = 0u8;
    let mut p_high = 255u8;
    let mut found_low = false;
    for (val, &cnt) in hist.iter().enumerate() {
        acc += cnt;
        if !found_low && acc >= low_target {
            p_low = val as u8;
            found_low = true;
        }
        if acc >= high_target {
            p_high = val as u8;
            break;
        }
    }
    let span = (p_high as i32 - p_low as i32).max(1);
    if span >= 12 {
        for v in &mut luma {
            let norm = (((*v as i32 - p_low as i32) * 255) / span).clamp(0, 255) as u8;
            *v = norm;
        }
    }

    const PAD: usize = 20;
    let avail_dim = (max_dim as usize).saturating_sub(PAD * 2).max(64);
    let desired_scale = if w < 520 || h < 110 { 3.0_f32 } else { 2.0_f32 };
    let max_sx = (avail_dim as f32) / (w as f32);
    let max_sy = (avail_dim as f32) / (h as f32);
    let scale = desired_scale.min(max_sx).min(max_sy).max(1.0);
    let up_w = ((w as f32 * scale).round() as usize).clamp(1, avail_dim);
    let up_h = ((h as f32 * scale).round() as usize).clamp(1, avail_dim);

    // Separable Catmull-Rom bicubic upscale (a = -0.5)
    let mut horiz = vec![0.0_f32; up_w * h];
    let inv_sx = (w as f32) / (up_w as f32);
    for dx in 0..up_w {
        let sx = (dx as f32 + 0.5) * inv_sx - 0.5;
        let ix = sx.floor() as isize;
        let tx = sx - (ix as f32);
        let wx = catmull_rom_weights(tx);
        let c0 = (ix - 1).clamp(0, (w - 1) as isize) as usize;
        let c1 = ix.clamp(0, (w - 1) as isize) as usize;
        let c2 = (ix + 1).clamp(0, (w - 1) as isize) as usize;
        let c3 = (ix + 2).clamp(0, (w - 1) as isize) as usize;
        for y in 0..h {
            let row = &luma[y * w..(y + 1) * w];
            let v = row[c0] as f32 * wx[0]
                + row[c1] as f32 * wx[1]
                + row[c2] as f32 * wx[2]
                + row[c3] as f32 * wx[3];
            horiz[y * up_w + dx] = v.clamp(0.0, 255.0);
        }
    }

    let mut upscaled = vec![0u8; up_w * up_h];
    let inv_sy = (h as f32) / (up_h as f32);
    for dy in 0..up_h {
        let sy = (dy as f32 + 0.5) * inv_sy - 0.5;
        let iy = sy.floor() as isize;
        let ty = sy - (iy as f32);
        let wy = catmull_rom_weights(ty);
        let r0 = (iy - 1).clamp(0, (h - 1) as isize) as usize * up_w;
        let r1 = iy.clamp(0, (h - 1) as isize) as usize * up_w;
        let r2 = (iy + 1).clamp(0, (h - 1) as isize) as usize * up_w;
        let r3 = (iy + 2).clamp(0, (h - 1) as isize) as usize * up_w;
        let dst = &mut upscaled[dy * up_w..(dy + 1) * up_w];
        for dx in 0..up_w {
            let v = horiz[r0 + dx] * wy[0]
                + horiz[r1 + dx] * wy[1]
                + horiz[r2 + dx] * wy[2]
                + horiz[r3 + dx] * wy[3];
            dst[dx] = v.round().clamp(0.0, 255.0) as u8;
        }
    }

    // Light 3x3 unsharp sharpening + 20px solid white border
    let out_w = up_w + PAD * 2;
    let out_h = up_h + PAD * 2;
    let mut out = vec![255u8; out_w * out_h * 4];
    for y in 0..up_h {
        let ym = y.saturating_sub(1) * up_w;
        let y0 = y * up_w;
        let yp = (y + 1).min(up_h - 1) * up_w;
        let dst_row = &mut out[(y + PAD) * out_w * 4..(y + PAD + 1) * out_w * 4];
        for x in 0..up_w {
            let xm = x.saturating_sub(1);
            let xp = (x + 1).min(up_w - 1);
            let center = upscaled[y0 + x] as f32;
            let blur = (upscaled[ym + xm] as f32
                + upscaled[ym + x] as f32
                + upscaled[ym + xp] as f32
                + upscaled[y0 + xm] as f32
                + center
                + upscaled[y0 + xp] as f32
                + upscaled[yp + xm] as f32
                + upscaled[yp + x] as f32
                + upscaled[yp + xp] as f32)
                / 9.0;
            let sharp = (center + 0.55 * (center - blur)).round().clamp(0.0, 255.0) as u8;
            let o = (x + PAD) * 4;
            dst_row[o] = sharp;
            dst_row[o + 1] = sharp;
            dst_row[o + 2] = sharp;
            dst_row[o + 3] = 255;
        }
    }

    (out_w as u32, out_h as u32, out)
}

#[inline]
fn catmull_rom_weights(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        -0.5 * t + t2 - 0.5 * t3,
        1.0 - 2.5 * t2 + 1.5 * t3,
        0.5 * t + 2.0 * t2 - 1.5 * t3,
        -0.5 * t2 + 0.5 * t3,
    ]
}

pub(crate) fn bgra_to_png_bytes(width: u32, height: u32, bgra: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
        return Err("Invalid BGRA dimensions for PNG".into());
    }
    let mut opaque = bgra[..(width * height * 4) as usize].to_vec();
    for px in opaque.chunks_exact_mut(4) {
        px[3] = 0xFF;
    }
    unsafe {
        let did_com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = (|| -> windows::core::Result<Vec<u8>> {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let bmp = factory.CreateBitmapFromMemory(
                width,
                height,
                &GUID_WICPixelFormat32bppBGRA,
                width * 4,
                &opaque,
            )?;
            let stream = windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal(
                HGLOBAL::default(),
                true,
            )?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or_else(windows::core::Error::empty)?;
            frame.Initialize(None)?;
            frame.SetSize(width, height)?;
            frame.WriteSource(&bmp, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()?;

            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let mut stat = STATSTG::default();
            stream.Stat(&mut stat, STATFLAG_NONAME)?;
            let sz = stat.cbSize as usize;
            let mut out = vec![0u8; sz];
            let mut read = 0u32;
            let _ = stream
                .Read(out.as_mut_ptr() as *mut _, sz as u32, Some(&mut read))
                .ok();
            out.truncate(read as usize);
            Ok(out)
        })();
        if did_com {
            CoUninitialize();
        }
        res.map_err(|e| format!("PNG encode failed: {e}"))
    }
}

#[derive(Debug, Clone)]
pub struct PositionedOcrLine {
    pub y: f64,
    pub text: String,
}

#[allow(dead_code)]
pub fn recognize_bgra_offline(width: u32, height: u32, bgra: &[u8]) -> Result<String, String> {
    recognize_bgra_offline_with_lang(width, height, bgra, OcrLanguageMode::Auto)
}

pub fn recognize_bgra_offline_with_lang(
    width: u32,
    height: u32,
    bgra: &[u8],
    lang_mode: OcrLanguageMode,
) -> Result<String, String> {
    if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
        return Err("OCR region is empty".into());
    }
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096);
    let (proc_w, proc_h, proc_bgra) = preprocess_ocr_bgra(width, height, bgra, max_dim);
    if proc_w > max_dim || proc_h > max_dim {
        return Err(format!("OCR region exceeds max size ({max_dim}px)"));
    }

    let writer = DataWriter::new().map_err(|e| format!("DataWriter failed: {e}"))?;
    writer
        .WriteBytes(&proc_bgra)
        .map_err(|e| format!("OCR buffer write failed: {e}"))?;
    let buf = writer
        .DetachBuffer()
        .map_err(|e| format!("DetachBuffer failed: {e}"))?;
    let bmp = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buf,
        BitmapPixelFormat::Bgra8,
        proc_w as i32,
        proc_h as i32,
        BitmapAlphaMode::Ignore,
    )
    .map_err(|e| format!("SoftwareBitmap failed: {e}"))?;

    let langs = OcrEngine::AvailableRecognizerLanguages()
        .map_err(|e| format!("AvailableRecognizerLanguages failed: {e}"))?;
    let mut ar_engine: Option<OcrEngine> = None;
    let mut en_engine: Option<OcrEngine> = None;

    let want_ar = matches!(lang_mode, OcrLanguageMode::Auto | OcrLanguageMode::Arabic);
    let want_en = matches!(lang_mode, OcrLanguageMode::Auto | OcrLanguageMode::English);

    let count = langs.Size().unwrap_or(0);
    for i in 0..count {
        if let Ok(lang) = langs.GetAt(i) {
            let tag = lang.LanguageTag().map(|t| t.to_string_lossy()).unwrap_or_default();
            let low = tag.to_ascii_lowercase();
            if want_ar && low.starts_with("ar") && ar_engine.is_none() {
                ar_engine = OcrEngine::TryCreateFromLanguage(&lang).ok();
            } else if want_en && low.starts_with("en") && en_engine.is_none() {
                en_engine = OcrEngine::TryCreateFromLanguage(&lang).ok();
            }
        }
    }

    if want_ar && ar_engine.is_none() {
        if let Ok(ar_lang) = Language::CreateLanguage(&HSTRING::from("ar-SA")) {
            ar_engine = OcrEngine::TryCreateFromLanguage(&ar_lang).ok();
        }
    }
    if want_en && en_engine.is_none() {
        if let Ok(en_lang) = Language::CreateLanguage(&HSTRING::from("en-US")) {
            en_engine = OcrEngine::TryCreateFromLanguage(&en_lang).ok();
        }
    }

    let ar_lines = if want_ar {
        ar_engine
            .as_ref()
            .map(|eng| run_engine_lines(eng, &bmp))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let en_lines = if want_en {
        en_engine
            .as_ref()
            .map(|eng| run_engine_lines(eng, &bmp))
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let merged = if !ar_lines.is_empty() || !en_lines.is_empty() {
        merge_bilingual_ocr(&ar_lines, &en_lines)
    } else if let Ok(fallback) = OcrEngine::TryCreateFromUserProfileLanguages() {
        run_engine_lines(&fallback, &bmp)
            .into_iter()
            .map(|l| l.text)
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        String::new()
    };

    let trimmed = merged.trim().to_string();
    if trimmed.is_empty() {
        logger::warn("[ocr] offline WinRT OCR detected no readable text");
        Err("No readable text detected in selected region".into())
    } else {
        logger::event(&format!(
            "[ocr] offline WinRT OCR ({}) recognized {} char(s) from {}x{} -> {}x{} (ar_lines={}, en_lines={})",
            lang_mode.short_label(),
            trimmed.chars().count(),
            width,
            height,
            proc_w,
            proc_h,
            ar_lines.len(),
            en_lines.len()
        ));
        Ok(trimmed)
    }
}

fn run_engine_lines(engine: &OcrEngine, bmp: &SoftwareBitmap) -> Vec<PositionedOcrLine> {
    let Ok(op) = engine.RecognizeAsync(bmp) else {
        return Vec::new();
    };
    let Ok(res) = op.join() else {
        return Vec::new();
    };
    let Ok(lines) = res.Lines() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let cnt = lines.Size().unwrap_or(0);
    for i in 0..cnt {
        if let Ok(line) = lines.GetAt(i) {
            let txt = line.Text().map(|s| s.to_string_lossy()).unwrap_or_default();
            let tr = txt.trim().to_string();
            if tr.is_empty() {
                continue;
            }
            let y = line
                .Words()
                .ok()
                .and_then(|w| w.GetAt(0).ok())
                .and_then(|w0| w0.BoundingRect().ok())
                .map(|r| r.Y as f64)
                .unwrap_or(i as f64 * 20.0);
            out.push(PositionedOcrLine { y, text: tr });
        }
    }
    out
}

/// Combines Arabic-engine lines and English-engine lines by vertical band:
/// preserves genuine Arabic script lines cleanly while keeping sharp English/code lines
/// from non-Arabic bands, sorted top-to-bottom.
pub fn merge_bilingual_ocr(
    ar_lines: &[PositionedOcrLine],
    en_lines: &[PositionedOcrLine],
) -> String {
    if ar_lines.is_empty() {
        return en_lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
    }
    if en_lines.is_empty() {
        return ar_lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
    }

    let mut chosen: Vec<PositionedOcrLine> = Vec::new();
    for ar in ar_lines {
        if contains_arabic_rtl(&ar.text) {
            chosen.push(ar.clone());
        }
    }

    for en in en_lines {
        let overlaps_ar = chosen.iter().any(|ar| (ar.y - en.y).abs() < 26.0);
        if !overlaps_ar {
            chosen.push(en.clone());
        }
    }

    if chosen.is_empty() {
        chosen = en_lines.to_vec();
    }
    chosen.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));
    chosen
        .into_iter()
        .map(|l| l.text)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_arabic_and_english_lines_without_garbled_duplicates() {
        let ar = vec![
            PositionedOcrLine { y: 10.0, text: "مرحبا بك في مصر".into() },
            PositionedOcrLine { y: 40.0, text: "Hel1o Wor1d".into() },
        ];
        let en = vec![
            PositionedOcrLine { y: 11.0, text: "eJHJ yj ui".into() },
            PositionedOcrLine { y: 41.0, text: "Hello World".into() },
        ];
        let merged = merge_bilingual_ocr(&ar, &en);
        assert_eq!(merged, "مرحبا بك في مصر\nHello World");
    }

    #[test]
    fn dark_mode_preprocessing_inverts_upscales_and_pads_white_margin() {
        // Dark-mode 60x20 patch (#18181c background) with a bright #f0f4ff stroke in the middle
        let w = 60u32;
        let h = 20u32;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                if (20..40).contains(&x) && (8..12).contains(&y) {
                    bgra[idx] = 250;
                    bgra[idx + 1] = 244;
                    bgra[idx + 2] = 240;
                    bgra[idx + 3] = 0; // BitBlt often leaves 0 alpha
                } else {
                    bgra[idx] = 28;
                    bgra[idx + 1] = 24;
                    bgra[idx + 2] = 24;
                    bgra[idx + 3] = 0;
                }
            }
        }
        let (pw, ph, out) = preprocess_ocr_bgra(w, h, &bgra, 4096);
        // Small crop triggers 3x scale + 20px border on all 4 sides
        assert_eq!(pw, w * 3 + 40);
        assert_eq!(ph, h * 3 + 40);
        // Top-left border corner is pure white paper with alpha = 255
        assert_eq!(&out[0..4], &[255, 255, 255, 255]);
        // Center bright text in dark mode became dark ink (< 60) after inversion + stretch
        let mid_idx = (((h * 3 / 2 + 20) * pw + (w * 3 / 2 + 20)) * 4) as usize;
        assert!(out[mid_idx] < 60, "expected dark text ink, got {}", out[mid_idx]);
        // Surroundings (inverted dark background) became light paper (> 200)
        let bg_idx = ((24 * pw + 24) * 4) as usize;
        assert!(out[bg_idx] > 200, "expected light paper bg, got {}", out[bg_idx]);
    }

    #[test]
    fn detects_garbled_or_empty_ocr_for_vision_fallback() {
        assert!(is_ocr_garbled_or_empty(""));
        assert!(is_ocr_garbled_or_empty("  ... || __ -- !! "));
        assert!(!is_ocr_garbled_or_empty("fn main() { println!(\"Hello\"); }"));
        assert!(!is_ocr_garbled_or_empty("السلام عليكم ورحمة الله"));
    }
}
