//! Windows clipboard utilities for UTF-8 text and image extraction
//! ("PNG" / CF_DIBV5 / CF_DIB / CF_BITMAP / CF_HDROP -> PNG) with bounded OpenClipboard retry.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB, HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat32bppBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapIgnoreAlpha, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeMedianCut, WICBitmapUseAlpha,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

use crate::widgets::gemini::ImageAttachment;

const CF_BITMAP_FMT: u32 = 2;
const CF_DIB_FMT: u32 = 8;
const CF_UNICODETEXT_FMT: u32 = 13;
const CF_HDROP_FMT: u32 = 15;
const CF_DIBV5_FMT: u32 = 17;

const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone)]
pub enum ClipboardReadResult<T> {
    Found(T),
    Empty,
    Locked,
}

/// Retries a transient clipboard operation up to `max_attempts` times with `delay_ms` backoff.
pub fn retry_clipboard_op<T, E, F>(max_attempts: usize, delay_ms: u64, mut op: F) -> Result<T, E>
where
    F: FnMut() -> Result<T, E>,
{
    let attempts = max_attempts.max(1);
    let mut last_err = None;
    for idx in 0..attempts {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) => {
                last_err = Some(e);
                if idx + 1 < attempts && delay_ms > 0 {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                }
            }
        }
    }
    Err(last_err.expect("at least one attempt"))
}

/// Opens the Windows clipboard using bounded retry/backoff (5 attempts × 20ms) to avoid
/// transient lock failures right after Win+Shift+S, Snipping Tool, or browser copies.
pub fn open_clipboard_with_retry(hwnd: HWND) -> Result<(), String> {
    retry_clipboard_op(5, 20, || unsafe { OpenClipboard(Some(hwnd)) })
        .map_err(|e| format!("OpenClipboard failed after retries: {e}"))
}

#[inline]
pub fn get_clipboard_sequence_number() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

pub fn png_clipboard_format_id() -> u32 {
    static FMT: OnceLock<u32> = OnceLock::new();
    *FMT.get_or_init(|| {
        let wide: Vec<u16> = "PNG\0".encode_utf16().collect();
        unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) }
    })
}

/// Wraps raw Windows `CF_DIB` / `CF_DIBV5` bytes with a 14-byte `BITMAPFILEHEADER` so WIC can decode it.
pub fn wrap_dib_bytes_as_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let bi_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]);
    if bi_size < 40 || (bi_size as usize) > dib.len() {
        return None;
    }
    let bi_bit_count = u16::from_le_bytes([dib[14], dib[15]]);
    let bi_compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    let bi_clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]);
    let color_table_entries = if bi_clr_used > 0 {
        bi_clr_used
    } else if bi_bit_count <= 8 {
        1u32.checked_shl(bi_bit_count as u32)?
    } else {
        0
    };
    let extra_masks = if bi_size == 40 && bi_compression == 3 { 12u32 } else { 0u32 };
    let bf_off_bits = 14u32
        .checked_add(bi_size)?
        .checked_add(extra_masks)?
        .checked_add(color_table_entries.checked_mul(4)?)?;
    let total_size = 14usize.checked_add(dib.len())?;
    let total_u32 = u32::try_from(total_size).ok()?;
    let mut out = Vec::with_capacity(total_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&total_u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&bf_off_bits.to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

unsafe fn read_global_bytes(h: HANDLE) -> Option<Vec<u8>> {
    let hmem = HGLOBAL(h.0);
    let sz = GlobalSize(hmem);
    if sz == 0 || sz > 32 * 1024 * 1024 {
        return None;
    }
    let ptr = GlobalLock(hmem) as *const u8;
    if ptr.is_null() {
        return None;
    }
    let data = std::slice::from_raw_parts(ptr, sz).to_vec();
    let _ = GlobalUnlock(hmem);
    Some(data)
}

unsafe fn encode_bgra_to_container(
    factory: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgra: &[u8],
    is_jpeg: bool,
) -> Option<Vec<u8>> {
    let stride = w.checked_mul(4)?;
    let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).ok()?;
    let fmt = if is_jpeg {
        &GUID_ContainerFormatJpeg
    } else {
        &GUID_ContainerFormatPng
    };
    let encoder = factory.CreateEncoder(fmt, std::ptr::null()).ok()?;
    encoder
        .Initialize(&stream, windows::Win32::Graphics::Imaging::WICBitmapEncoderNoCache)
        .ok()?;
    let mut frame = None;
    encoder.CreateNewFrame(&mut frame, std::ptr::null_mut()).ok()?;
    let frame = frame?;
    frame.Initialize(None).ok()?;
    frame.SetSize(w, h).ok()?;
    let mut out_fmt = GUID_WICPixelFormat32bppBGRA;
    let _ = frame.SetPixelFormat(&mut out_fmt);
    frame
        .WritePixels(h, stride, bgra)
        .ok()?;
    frame.Commit().ok()?;
    encoder.Commit().ok()?;

    stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
    let mut stat = STATSTG::default();
    stream.Stat(&mut stat, STATFLAG_NONAME).ok()?;
    let size = stat.cbSize as usize;
    let mut bytes = vec![0u8; size];
    let mut read = 0u32;
    let _ = stream.Read(bytes.as_mut_ptr() as *mut _, size as u32, Some(&mut read));
    bytes.truncate(read as usize);
    (!bytes.is_empty()).then_some(bytes)
}

unsafe fn encode_source_to_png(
    factory: &IWICImagingFactory,
    src: &IWICBitmapSource,
    force_opaque_if_zero_alpha: bool,
) -> Option<ImageAttachment> {
    let conv = factory.CreateFormatConverter().ok()?;
    conv.Initialize(
        src,
        &GUID_WICPixelFormat32bppBGRA,
        WICBitmapDitherTypeNone,
        None,
        0.0,
        WICBitmapPaletteTypeMedianCut,
    )
    .ok()?;
    let mut w = 0u32;
    let mut h = 0u32;
    conv.GetSize(&mut w, &mut h).ok()?;
    if w == 0 || h == 0 || w > 16_384 || h > 16_384 {
        return None;
    }
    let stride = w.checked_mul(4)?;
    let byte_len = (stride as usize).checked_mul(h as usize)?;
    if byte_len > 128 * 1024 * 1024 {
        return None;
    }
    let mut pixels = vec![0u8; byte_len];
    conv.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
    if force_opaque_if_zero_alpha && pixels.chunks_exact(4).all(|px| px[3] == 0) {
        for px in pixels.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }
    let png = encode_bgra_to_container(factory, w, h, &pixels, false)?;
    Some(ImageAttachment {
        bytes: png,
        mime_type: "image/png".to_string(),
        label: format!("clipboard ({w}x{h})"),
        width: w,
        height: h,
    })
}

fn decode_image_bytes_to_png(raw_bytes: &[u8], force_opaque_if_zero_alpha: bool) -> Option<ImageAttachment> {
    if raw_bytes.is_empty() {
        return None;
    }
    unsafe {
        let did_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let res = (|| {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let mem = factory.CreateStream().ok()?;
            mem.InitializeFromMemory(raw_bytes).ok()?;
            let dec = factory
                .CreateDecoderFromStream(
                    &mem,
                    std::ptr::null(),
                    windows::Win32::Graphics::Imaging::WICDecodeMetadataCacheOnLoad,
                )
                .ok()?;
            let frame = dec.GetFrame(0).ok()?;
            let src: IWICBitmapSource = frame.cast().ok()?;
            encode_source_to_png(&factory, &src, force_opaque_if_zero_alpha)
        })();
        if did_init {
            CoUninitialize();
        }
        res
    }
}

/// Downscales an image attachment if its encoded size exceeds `max_bytes` or dimensions exceed `max_dim`.
pub fn downscale_image_if_needed(img: ImageAttachment, max_bytes: usize, max_dim: u32) -> ImageAttachment {
    let cur_dims = if img.width > 0 && img.height > 0 {
        (img.width, img.height)
    } else {
        probe_image_dimensions(&img.bytes).unwrap_or((0, 0))
    };
    if img.bytes.len() <= max_bytes && cur_dims.0 <= max_dim && cur_dims.1 <= max_dim {
        return img;
    }
    let orig_img = img.clone();
    unsafe {
        let did_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let scaled = (|| -> Option<ImageAttachment> {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let mem = factory.CreateStream().ok()?;
            mem.InitializeFromMemory(&orig_img.bytes).ok()?;
            let dec = factory
                .CreateDecoderFromStream(
                    &mem,
                    std::ptr::null(),
                    windows::Win32::Graphics::Imaging::WICDecodeMetadataCacheOnLoad,
                )
                .ok()?;
            let frame = dec.GetFrame(0).ok()?;
            let mut w = 0u32;
            let mut h = 0u32;
            frame.GetSize(&mut w, &mut h).ok()?;
            if w == 0 || h == 0 {
                return None;
            }
            let max_side = w.max(h);
            let scale = if max_side > max_dim {
                max_dim as f32 / max_side as f32
            } else {
                0.80
            };
            let tw = ((w as f32 * scale).round() as u32).max(1);
            let th = ((h as f32 * scale).round() as u32).max(1);
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&frame, tw, th, WICBitmapInterpolationModeFant)
                .ok()?;
            let src: IWICBitmapSource = scaler.cast().ok()?;
            let conv = factory.CreateFormatConverter().ok()?;
            conv.Initialize(
                &src,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )
            .ok()?;
            let stride = tw.checked_mul(4)?;
            let mut bgra = vec![0u8; (stride as usize).checked_mul(th as usize)?];
            conv.CopyPixels(std::ptr::null(), stride, &mut bgra).ok()?;

            if let Some(png) = encode_bgra_to_container(&factory, tw, th, &bgra, false) {
                if png.len() <= max_bytes {
                    return Some(ImageAttachment {
                        bytes: png,
                        mime_type: "image/png".to_string(),
                        label: format!("clipboard ({tw}x{th})"),
                        width: tw,
                        height: th,
                    });
                }
            }
            if let Some(jpg) = encode_bgra_to_container(&factory, tw, th, &bgra, true) {
                return Some(ImageAttachment {
                    bytes: jpg,
                    mime_type: "image/jpeg".to_string(),
                    label: format!("clipboard ({tw}x{th}).jpg"),
                    width: tw,
                    height: th,
                });
            }
            None
        })();
        if did_init {
            CoUninitialize();
        }
        scaled.unwrap_or(orig_img)
    }
}

pub fn write_image(hwnd: HWND, img: &ImageAttachment) -> Result<(), String> {
    if img.bytes.is_empty() {
        return Err("Empty image attachment".into());
    }
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory failed: {e}"))?;
        let mem = factory.CreateStream().map_err(|e| format!("CreateStream: {e}"))?;
        mem.InitializeFromMemory(&img.bytes)
            .map_err(|e| format!("InitializeFromMemory: {e}"))?;
        let dec = factory
            .CreateDecoderFromStream(
                &mem,
                std::ptr::null(),
                windows::Win32::Graphics::Imaging::WICDecodeMetadataCacheOnLoad,
            )
            .map_err(|e| format!("CreateDecoderFromStream: {e}"))?;
        let frame = dec.GetFrame(0).map_err(|e| format!("GetFrame: {e}"))?;
        let conv = factory
            .CreateFormatConverter()
            .map_err(|e| format!("CreateFormatConverter: {e}"))?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            windows::Win32::Graphics::Imaging::WICBitmapDitherTypeNone,
            None,
            0.0,
            windows::Win32::Graphics::Imaging::WICBitmapPaletteTypeMedianCut,
        )
        .map_err(|e| format!("FormatConverter Initialize: {e}"))?;

        let mut w = 0u32;
        let mut h = 0u32;
        conv.GetSize(&mut w, &mut h).map_err(|e| format!("GetSize: {e}"))?;
        let stride = w * 4;
        let pixel_bytes = (stride * h) as usize;
        let mut pixels = vec![0u8; pixel_bytes];
        conv.CopyPixels(std::ptr::null(), stride, &mut pixels)
            .map_err(|e| format!("CopyPixels: {e}"))?;

        let hdr = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: h as i32, // bottom-up DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: pixel_bytes as u32,
            ..Default::default()
        };

        let hdr_size = std::mem::size_of::<BITMAPINFOHEADER>();
        open_clipboard_with_retry(hwnd)?;
        let res = (|| {
            EmptyClipboard().map_err(|e| format!("EmptyClipboard failed: {e}"))?;
            let hmem = GlobalAlloc(GMEM_MOVEABLE, hdr_size + pixel_bytes)
                .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
            let ptr = GlobalLock(hmem) as *mut u8;
            if ptr.is_null() {
                return Err("GlobalLock failed".into());
            }
            std::ptr::copy_nonoverlapping(&hdr as *const _ as *const u8, ptr, hdr_size);
            // Flip top-down BGRA rows into standard bottom-up CF_DIB rows
            let dst_pixels = ptr.add(hdr_size);
            for row in 0..(h as usize) {
                let src_off = (h as usize - 1 - row) * (stride as usize);
                let dst_off = row * (stride as usize);
                std::ptr::copy_nonoverlapping(
                    pixels.as_ptr().add(src_off),
                    dst_pixels.add(dst_off),
                    stride as usize,
                );
            }
            let _ = GlobalUnlock(hmem);
            SetClipboardData(CF_DIB_FMT, Some(HANDLE(hmem.0)))
                .map_err(|e| format!("SetClipboardData(CF_DIB) failed: {e}"))?;
            if img.mime_type == "image/png" {
                let png_fmt = png_clipboard_format_id();
                if png_fmt != 0 {
                    if let Ok(hpng) = GlobalAlloc(GMEM_MOVEABLE, img.bytes.len()) {
                        let pptr = GlobalLock(hpng) as *mut u8;
                        if !pptr.is_null() {
                            std::ptr::copy_nonoverlapping(img.bytes.as_ptr(), pptr, img.bytes.len());
                            let _ = GlobalUnlock(hpng);
                            let _ = SetClipboardData(png_fmt, Some(HANDLE(hpng.0)));
                        }
                    }
                }
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        res
    }
}

pub fn write_text(hwnd: HWND, text: &str) -> Result<(), String> {
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = utf16.len() * 2;
    unsafe {
        open_clipboard_with_retry(hwnd)?;
        let res = (|| {
            EmptyClipboard().map_err(|e| format!("EmptyClipboard failed: {e}"))?;
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len)
                .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                return Err("GlobalLock failed".into());
            }
            std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
            let _ = GlobalUnlock(hmem);
            SetClipboardData(CF_UNICODETEXT_FMT, Some(HANDLE(hmem.0)))
                .map_err(|e| format!("SetClipboardData failed: {e}"))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        res
    }
}

pub fn read_text_checked(hwnd: HWND) -> ClipboardReadResult<String> {
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT_FMT).is_err() {
            return ClipboardReadResult::Empty;
        }
        if open_clipboard_with_retry(hwnd).is_err() {
            return ClipboardReadResult::Locked;
        }
        let result = (|| {
            let h = GetClipboardData(CF_UNICODETEXT_FMT).ok()?;
            let hmem = HGLOBAL(h.0);
            let ptr = GlobalLock(hmem) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let max_words = GlobalSize(hmem) / 2;
            let slice = std::slice::from_raw_parts(ptr, max_words);
            let nul = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            let s = String::from_utf16_lossy(&slice[..nul]);
            let _ = GlobalUnlock(hmem);
            Some(s)
        })();
        let _ = CloseClipboard();
        match result {
            Some(s) => ClipboardReadResult::Found(s),
            None => ClipboardReadResult::Empty,
        }
    }
}

pub fn read_text(hwnd: HWND) -> Option<String> {
    match read_text_checked(hwnd) {
        ClipboardReadResult::Found(s) => Some(s),
        _ => None,
    }
}

pub fn read_image_checked(hwnd: HWND) -> ClipboardReadResult<ImageAttachment> {
    let png_fmt = png_clipboard_format_id();
    unsafe {
        let has_png = png_fmt != 0 && IsClipboardFormatAvailable(png_fmt).is_ok();
        let has_dibv5 = IsClipboardFormatAvailable(CF_DIBV5_FMT).is_ok();
        let has_dib = IsClipboardFormatAvailable(CF_DIB_FMT).is_ok();
        let has_bmp = IsClipboardFormatAvailable(CF_BITMAP_FMT).is_ok();
        let has_hdrop = IsClipboardFormatAvailable(CF_HDROP_FMT).is_ok();
        if !has_png && !has_dibv5 && !has_dib && !has_bmp && !has_hdrop {
            return ClipboardReadResult::Empty;
        }
        if open_clipboard_with_retry(hwnd).is_err() {
            return ClipboardReadResult::Locked;
        }

        let mut png_raw: Option<Vec<u8>> = None;
        let mut dibv5_raw: Option<Vec<u8>> = None;
        let mut dib_raw: Option<Vec<u8>> = None;
        let mut hbm_res: Option<ImageAttachment> = None;
        let mut hdrop_path: Option<PathBuf> = None;

        if has_png {
            if let Ok(h) = GetClipboardData(png_fmt) {
                if let Some(bytes) = read_global_bytes(h) {
                    if bytes.starts_with(PNG_SIG) {
                        png_raw = Some(bytes);
                    }
                }
            }
        }
        if png_raw.is_none() && has_dibv5 {
            if let Ok(h) = GetClipboardData(CF_DIBV5_FMT) {
                dibv5_raw = read_global_bytes(h);
            }
        }
        if png_raw.is_none() && dibv5_raw.is_none() && has_dib {
            if let Ok(h) = GetClipboardData(CF_DIB_FMT) {
                dib_raw = read_global_bytes(h);
            }
        }
        if png_raw.is_none() && dibv5_raw.is_none() && dib_raw.is_none() && has_bmp {
            if let Ok(h) = GetClipboardData(CF_BITMAP_FMT) {
                hbm_res = encode_hbitmap_to_png(HBITMAP(h.0));
            }
        }
        if png_raw.is_none() && dibv5_raw.is_none() && dib_raw.is_none() && hbm_res.is_none() && has_hdrop {
            if let Ok(h) = GetClipboardData(CF_HDROP_FMT) {
                let hdrop = HDROP(h.0);
                let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
                for idx in 0..count {
                    let len = DragQueryFileW(hdrop, idx, None);
                    if len == 0 {
                        continue;
                    }
                    let mut buf = vec![0u16; (len + 1) as usize];
                    DragQueryFileW(hdrop, idx, Some(&mut buf));
                    let path = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
                    if let Some(ext) = path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()) {
                        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp") {
                            hdrop_path = Some(path);
                            break;
                        }
                    }
                }
            }
        }
        let _ = CloseClipboard();

        // Decode outside the OpenClipboard lock so WIC never stalls other apps.
        if let Some(bytes) = png_raw {
            if let Some((w, h)) = probe_image_dimensions(&bytes) {
                if w > 0 && h > 0 {
                    return ClipboardReadResult::Found(ImageAttachment {
                        bytes,
                        mime_type: "image/png".to_string(),
                        label: format!("clipboard ({w}x{h})"),
                        width: w,
                        height: h,
                    });
                }
            }
            if let Some(att) = decode_image_bytes_to_png(&bytes, false) {
                return ClipboardReadResult::Found(att);
            }
        }
        if let Some(raw) = dibv5_raw {
            if let Some(bmp) = wrap_dib_bytes_as_bmp(&raw) {
                if let Some(att) = decode_image_bytes_to_png(&bmp, true) {
                    return ClipboardReadResult::Found(att);
                }
            }
        }
        if let Some(raw) = dib_raw {
            if let Some(bmp) = wrap_dib_bytes_as_bmp(&raw) {
                if let Some(att) = decode_image_bytes_to_png(&bmp, true) {
                    return ClipboardReadResult::Found(att);
                }
            }
        }
        if let Some(att) = hbm_res {
            return ClipboardReadResult::Found(att);
        }
        if let Some(path) = hdrop_path {
            if let Some(att) = load_image_file(&path) {
                return ClipboardReadResult::Found(att);
            }
        }
        ClipboardReadResult::Empty
    }
}

pub fn read_image(hwnd: HWND) -> Option<ImageAttachment> {
    match read_image_checked(hwnd) {
        ClipboardReadResult::Found(img) => Some(img),
        _ => None,
    }
}

pub fn load_image_file(path: &std::path::Path) -> Option<ImageAttachment> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())?;
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => return None,
    };

    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() || bytes.len() > 12 * 1024 * 1024 {
        return None;
    }

    // Query dimensions via WIC (best-effort)
    let (w, h) = probe_image_dimensions(&bytes).unwrap_or((0, 0));
    let label = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image")
        .to_string();

    Some(ImageAttachment {
        bytes,
        mime_type: mime.to_string(),
        label,
        width: w,
        height: h,
    })
}

pub fn encode_hbitmap_to_png(hbm: HBITMAP) -> Option<ImageAttachment> {
    unsafe {
        let did_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let res = (|| -> Option<ImageAttachment> {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            // Try UseAlpha first; if it fails or produces all-transparent pixels, fall back to IgnoreAlpha.
            if let Ok(wic_bmp) =
                factory.CreateBitmapFromHBITMAP(hbm, HPALETTE::default(), WICBitmapUseAlpha)
            {
                let src: IWICBitmapSource = wic_bmp.cast().ok()?;
                if let Some(att) = encode_source_to_png(&factory, &src, true) {
                    return Some(att);
                }
            }
            let wic_bmp =
                factory.CreateBitmapFromHBITMAP(hbm, HPALETTE::default(), WICBitmapIgnoreAlpha).ok()?;
            let src: IWICBitmapSource = wic_bmp.cast().ok()?;
            encode_source_to_png(&factory, &src, true)
        })();
        if did_init {
            CoUninitialize();
        }
        res
    }
}

pub fn probe_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    unsafe {
        let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = (|| {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let mem = factory.CreateStream().ok()?;
            mem.InitializeFromMemory(bytes).ok()?;
            let dec = factory
                .CreateDecoderFromStream(
                    &mem,
                    std::ptr::null(),
                    windows::Win32::Graphics::Imaging::WICDecodeMetadataCacheOnDemand,
                )
                .ok()?;
            let frame = dec.GetFrame(0).ok()?;
            let mut w = 0u32;
            let mut h = 0u32;
            frame.GetSize(&mut w, &mut h).ok()?;
            Some((w, h))
        })();
        if co_ok {
            CoUninitialize();
        }
        res
    }
}

#[allow(dead_code)]
fn _interface_check() {
    let _ = IWICImagingFactory::IID;
}

/// Saves an `ImageAttachment` cleanly to disk at `dst` (encodes as PNG via WIC if image differs or writes matching bytes directly).
pub fn save_image_to_disk(img: &ImageAttachment, dst: &std::path::Path) -> Result<(), String> {
    if img.bytes.is_empty() {
        return Err("Image data is empty".into());
    }
    let dst_ext = dst
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "png".into());
    if (dst_ext == "png" && img.mime_type == "image/png")
        || ((dst_ext == "jpg" || dst_ext == "jpeg") && img.mime_type == "image/jpeg")
        || (dst_ext == "webp" && img.mime_type == "image/webp")
        || (dst_ext == "bmp" && img.mime_type == "image/bmp")
    {
        return std::fs::write(dst, &img.bytes).map_err(|e| format!("Failed saving image: {e}"));
    }

    // Re-encode via WIC as PNG so extension always matches actual container format
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory failed: {e}"))?;
        let stream = factory.CreateStream().map_err(|e| format!("CreateStream: {e}"))?;
        stream
            .InitializeFromMemory(&img.bytes)
            .map_err(|e| format!("InitializeFromMemory: {e}"))?;
        let dec = factory
            .CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                windows::Win32::Graphics::Imaging::WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| format!("Decoder failed: {e}"))?;
        let frame = dec.GetFrame(0).map_err(|e| format!("GetFrame: {e}"))?;

        let out_stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
            .map_err(|e| format!("Out stream failed: {e}"))?;
        let enc = factory
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .map_err(|e| format!("PNG encoder failed: {e}"))?;
        enc.Initialize(&out_stream, windows::Win32::Graphics::Imaging::WICBitmapEncoderNoCache)
            .map_err(|e| format!("Encoder init: {e}"))?;
        let mut out_frame = None;
        enc.CreateNewFrame(&mut out_frame, std::ptr::null_mut())
            .map_err(|e| format!("CreateNewFrame: {e}"))?;
        let out_frame = out_frame.ok_or_else(|| "Null WIC frame".to_string())?;
        out_frame.Initialize(None).map_err(|e| format!("Frame init: {e}"))?;
        out_frame.WriteSource(&frame, std::ptr::null()).map_err(|e| format!("WriteSource: {e}"))?;
        out_frame.Commit().map_err(|e| format!("Frame commit: {e}"))?;
        enc.Commit().map_err(|e| format!("Encoder commit: {e}"))?;

        out_stream.Seek(0, STREAM_SEEK_SET, None).map_err(|e| e.to_string())?;
        let mut stat = STATSTG::default();
        out_stream.Stat(&mut stat, STATFLAG_NONAME).map_err(|e| e.to_string())?;
        let sz = stat.cbSize as usize;
        let mut png_bytes = vec![0u8; sz];
        let mut read = 0u32;
        let _ = out_stream.Read(png_bytes.as_mut_ptr() as *mut _, sz as u32, Some(&mut read));
        png_bytes.truncate(read as usize);
        std::fs::write(dst, &png_bytes).map_err(|e| format!("Failed saving PNG: {e}"))
    }
}
