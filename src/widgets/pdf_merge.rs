//! Local Shelf Quick Merge-to-PDF & Instant QR Code Helpers:
//! - Combines 2+ Shelf images (`.png`, `.jpg`, `.jpeg`, `.webp`, `.bmp`) and/or `.pdf` files
//!   off-thread using WIC + WinRT `Windows.Data.Pdf` + pure-Rust PDF 1.4 writer (`build_multi_image_pdf`).
//! - Provides QR matrix generation, Wi-Fi QR formatting, and crisp high-contrast BGRA rendering
//!   with quiet zone for `"Copy Image"`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::widgets::phone_drop::encode_qr;
use crate::widgets::transform_studio::{
    build_multi_image_pdf, decode_file_bgra, encode_bgra_jpeg, render_pdf_selected_pages_bgra,
};

pub const WM_APP_PDF_MERGE_DONE: u32 = 0x8000 + 92;

static PDF_MERGE_MAILBOX: Mutex<Option<Result<(PathBuf, usize), String>>> = Mutex::new(None);

pub fn set_pdf_merge_result(res: Result<(PathBuf, usize), String>) {
    if let Ok(mut g) = PDF_MERGE_MAILBOX.lock() {
        *g = Some(res);
    }
}

pub fn take_pdf_merge_result() -> Option<Result<(PathBuf, usize), String>> {
    PDF_MERGE_MAILBOX.lock().ok().and_then(|mut g| g.take())
}

pub fn is_pdf_mergeable_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "pdf")
}

pub fn default_merged_pdf_output_path() -> PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let desktop = base.join("Desktop");
    let dir = if desktop.is_dir() {
        desktop
    } else {
        let dl = base.join("Downloads");
        let _ = fs::create_dir_all(&dl);
        dl
    };
    let st = unsafe { GetLocalTime() };
    let stem = format!(
        "Nens_Merged_{:04}{:02}{:02}_{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    );
    let mut candidate = dir.join(format!("{stem}.pdf"));
    let mut n = 2usize;
    while candidate.exists() && n < 100 {
        candidate = dir.join(format!("{stem}_{n}.pdf"));
        n += 1;
    }
    candidate
}

fn composite_alpha_over_white(bgra: &mut [u8]) {
    for px in bgra.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a < 255 {
            let inv = 255 - a;
            px[0] = ((px[0] as u32 * a + 255 * inv) / 255) as u8;
            px[1] = ((px[1] as u32 * a + 255 * inv) / 255) as u8;
            px[2] = ((px[2] as u32 * a + 255 * inv) / 255) as u8;
            px[3] = 255;
        }
    }
}

pub fn build_pdf_from_jpeg_pages(pages: &[(u32, u32, Vec<u8>)]) -> Result<Vec<u8>, String> {
    if pages.is_empty() {
        return Err("No pages provided for PDF assembly".into());
    }
    Ok(build_multi_image_pdf(pages))
}

/// Combines 2+ images and/or PDFs locally into a multi-page PDF at `output_path`.
/// Returns `(output_path, total_pages)`.
pub fn merge_files_to_pdf(paths: &[PathBuf], output_path: &Path) -> Result<(PathBuf, usize), String> {
    let valid: Vec<PathBuf> = paths
        .iter()
        .filter(|p| p.is_file() && is_pdf_mergeable_path(p))
        .cloned()
        .collect();
    if valid.len() < 2 {
        return Err("Select at least 2 images or PDFs to merge".into());
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let need_uninit = hr.is_ok();
    if hr.is_err() && hr != RPC_E_CHANGED_MODE {
        return Err(format!("COM initialization failed: {hr:?}"));
    }

    let res = (|| -> Result<(PathBuf, usize), String> {
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
                .map_err(|e| format!("WIC factory failed: {e}"))?;

        let mut jpeg_pages: Vec<(u32, u32, Vec<u8>)> = Vec::new();
        for p in &valid {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("pdf") {
                for (w, h, mut bgra) in render_pdf_selected_pages_bgra(&wic, p, 1400, None, 0)? {
                    composite_alpha_over_white(&mut bgra);
                    let jpg = encode_bgra_jpeg(&wic, w, h, &bgra, 90)?;
                    jpeg_pages.push((w, h, jpg));
                }
            } else {
                let (w, h, mut bgra) = decode_file_bgra(&wic, p)?;
                composite_alpha_over_white(&mut bgra);
                let jpg = encode_bgra_jpeg(&wic, w, h, &bgra, 90)?;
                jpeg_pages.push((w, h, jpg));
            }
        }

        let total_pages = jpeg_pages.len();
        let pdf_bytes = build_pdf_from_jpeg_pages(&jpeg_pages)?;
        if let Some(parent) = output_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(output_path, &pdf_bytes)
            .map_err(|e| format!("Failed writing merged PDF {}: {e}", output_path.display()))?;
        Ok((output_path.to_path_buf(), total_pages))
    })();

    if need_uninit {
        unsafe { CoUninitialize() };
    }
    res
}

pub fn generate_qr_matrix(text: &str) -> Option<Vec<Vec<bool>>> {
    encode_qr(text)
}

fn escape_wifi_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '\\' | ';' | ',' | ':' | '"') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

pub fn format_wifi_qr_payload(ssid: &str, password: &str, security: &str) -> String {
    let sec = if password.is_empty() || security.eq_ignore_ascii_case("nopass") {
        "nopass"
    } else if security.eq_ignore_ascii_case("wep") {
        "WEP"
    } else {
        "WPA"
    };
    let esc_ssid = escape_wifi_field(ssid.trim());
    let esc_pass = escape_wifi_field(password);
    format!("WIFI:T:{sec};S:{esc_ssid};P:{esc_pass};;")
}

/// Renders a QR boolean matrix into a crisp high-contrast BGRA image with a 4-module white quiet zone.
pub fn render_qr_matrix_to_bgra(matrix: &[Vec<bool>], target_px: u32) -> (u32, u32, Vec<u8>) {
    let n = matrix.len().max(1) as u32;
    let quiet = 4u32;
    let total_modules = n + quiet * 2;
    let scale = (target_px.max(total_modules) / total_modules).max(4);
    let dim = total_modules * scale;
    let mut bgra = vec![255u8; (dim as usize) * (dim as usize) * 4];
    for (r, row) in matrix.iter().enumerate() {
        for (c, &dark) in row.iter().enumerate() {
            if !dark {
                continue;
            }
            let x0 = (c as u32 + quiet) * scale;
            let y0 = (r as u32 + quiet) * scale;
            for py in y0..(y0 + scale) {
                let row_off = (py as usize) * (dim as usize) * 4;
                for px in x0..(x0 + scale) {
                    let idx = row_off + (px as usize) * 4;
                    bgra[idx] = 0;
                    bgra[idx + 1] = 0;
                    bgra[idx + 2] = 0;
                    bgra[idx + 3] = 255;
                }
            }
        }
    }
    (dim, dim, bgra)
}
