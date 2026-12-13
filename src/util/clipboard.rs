//! Windows clipboard utilities for UTF-8 text and image extraction (CF_BITMAP / CF_HDROP -> PNG).

use std::path::PathBuf;

use windows::core::Interface;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB, HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICImagingFactory, WICBitmapUseAlpha,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

use crate::widgets::gemini::ImageAttachment;

const CF_BITMAP_FMT: u32 = 2;
const CF_DIB_FMT: u32 = 8;
const CF_UNICODETEXT_FMT: u32 = 13;
const CF_HDROP_FMT: u32 = 15;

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
        OpenClipboard(Some(hwnd)).map_err(|e| format!("OpenClipboard failed: {e}"))?;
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
        OpenClipboard(Some(hwnd)).map_err(|e| format!("OpenClipboard failed: {e}"))?;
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

pub fn read_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT_FMT).is_err() {
            return None;
        }
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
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
        result
    }
}

pub fn read_image(hwnd: HWND) -> Option<ImageAttachment> {
    // 1. Direct bitmap on clipboard (screenshots, Win+Shift+S, browser "Copy Image")
    unsafe {
        if IsClipboardFormatAvailable(CF_BITMAP_FMT).is_ok() && OpenClipboard(Some(hwnd)).is_ok() {
            let bmp_res = GetClipboardData(CF_BITMAP_FMT).ok().and_then(|h| {
                let hbm = HBITMAP(h.0);
                encode_hbitmap_to_png(hbm)
            });
            let _ = CloseClipboard();
            if bmp_res.is_some() {
                return bmp_res;
            }
        }
    }

    // 2. Copied image file in Explorer (CF_HDROP)
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP_FMT).is_ok() && OpenClipboard(Some(hwnd)).is_ok() {
            let hdrop_res = GetClipboardData(CF_HDROP_FMT).ok().and_then(|h| {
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
                    if let Some(att) = load_image_file(&path) {
                        return Some(att);
                    }
                }
                None
            });
            let _ = CloseClipboard();
            if hdrop_res.is_some() {
                return hdrop_res;
            }
        }
    }

    None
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
        let res = (|| -> Result<ImageAttachment, windows::core::Error> {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let wic_bmp =
                factory.CreateBitmapFromHBITMAP(hbm, HPALETTE::default(), WICBitmapUseAlpha)?;
            let mut width = 0u32;
            let mut height = 0u32;
            wic_bmp.GetSize(&mut width, &mut height)?;

            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, windows::Win32::Graphics::Imaging::WICBitmapEncoderNoCache)?;

            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or_else(windows::core::Error::empty)?;
            frame.Initialize(None)?;
            frame.SetSize(width, height)?;
            frame.WriteSource(&wic_bmp, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()?;

            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let mut stat = STATSTG::default();
            stream.Stat(&mut stat, STATFLAG_NONAME)?;
            let size = stat.cbSize as usize;
            let mut bytes = vec![0u8; size];
            let mut read = 0u32;
            let _ = stream.Read(bytes.as_mut_ptr() as *mut _, size as u32, Some(&mut read)).ok();
            bytes.truncate(read as usize);

            Ok(ImageAttachment {
                bytes,
                mime_type: "image/png".to_string(),
                label: format!("clipboard ({width}x{height})"),
                width,
                height,
            })
        })();
        if did_init {
            CoUninitialize();
        }
        res.ok()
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
