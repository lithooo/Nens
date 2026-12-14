use super::*;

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
            let sub = dir.join("bin").join("ffmpeg.exe");
            if sub.is_file() {
                return Some(sub);
            }
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join("ffmpeg.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local_p = PathBuf::from(local);
        let winget_link = local_p.join("Microsoft").join("WinGet").join("Links").join("ffmpeg.exe");
        if winget_link.is_file() {
            return Some(winget_link);
        }
        let winget_pkgs = local_p.join("Microsoft").join("WinGet").join("Packages");
        if let Ok(rd) = fs::read_dir(&winget_pkgs) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if name.contains("ffmpeg") {
                    if let Some(found) = find_file_recursive(&ent.path(), "ffmpeg.exe") {
                        return Some(found);
                    }
                }
            }
        }
    }
    if let Some(up) = std::env::var_os("USERPROFILE") {
        let scoop = PathBuf::from(up).join("scoop").join("shims").join("ffmpeg.exe");
        if scoop.is_file() {
            return Some(scoop);
        }
    }
    for fixed in [
        r"C:\ProgramData\chocolatey\bin\ffmpeg.exe",
        r"C:\ffmpeg\bin\ffmpeg.exe",
        r"C:\Program Files\ffmpeg\bin\ffmpeg.exe",
    ] {
        let p = Path::new(fixed);
        if p.is_file() {
            return Some(p.to_path_buf());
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

pub(super) fn find_file_recursive(dir: &Path, needle_lower: &str) -> Option<PathBuf> {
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

pub(super) fn stream_https_file(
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

pub(super) fn probe_and_decode_pdf_page1(
    wic: &IWICImagingFactory,
    path: &Path,
    dest_width: u32,
) -> Option<PreviewResult> {
    let file_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = abs.to_string_lossy();
    let clean = s.strip_prefix(r"\\?\").unwrap_or(s.as_ref());
    let hpath = HSTRING::from(clean);
    let file = StorageFile::GetFileFromPathAsync(&hpath).ok()?.join().ok()?;
    let doc = PdfDocument::LoadFromFileAsync(&file).ok()?.join().ok()?;
    let total = doc.PageCount().unwrap_or(1).max(1);
    let page = doc.GetPage(0).ok()?;
    let opts = PdfPageRenderOptions::new().ok()?;
    let _ = opts.SetDestinationWidth(dest_width.max(64));
    let _ = opts.SetBackgroundColor(windows::UI::Color {
        A: 255,
        R: 255,
        G: 255,
        B: 255,
    });
    let stream = InMemoryRandomAccessStream::new().ok()?;
    page.RenderWithOptionsToStreamAsync(&stream, &opts).ok()?.join().ok()?;
    let sz = stream.Size().unwrap_or(0) as usize;
    let _ = stream.Seek(0);
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(sz as u32).ok()?.join().ok()?;
    let mut png_bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut png_bytes).ok()?;
    let (w, h, mut bgra) = decode_bytes_bgra(wic, &png_bytes, "pdf page1").ok()?;
    for px in bgra.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Some(PreviewResult {
        width: w,
        height: h,
        bgra,
        probe: MediaProbeInfo {
            width: w,
            height: h,
            duration_secs: 0.0,
            fps: 0.0,
            has_audio: false,
            page_count: total,
            file_size,
        },
    })
}

pub(super) fn render_pdf_selected_pages_bgra(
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

pub(super) fn execute_pdf_tool(
    wic: &IWICImagingFactory,
    files: &[PathBuf],
    opts: &TransformOptions,
    input_bytes: u64,
    cancel: &std::sync::atomic::AtomicBool,
    on_batch: &impl Fn(BatchProgressUpdate),
) -> Result<TransformOutcome, String> {
    use std::sync::atomic::Ordering;
    let total = files.len().max(1);
    let on_progress = |idx: usize, st: BatchItemStatus, frac: f32, msg: &str| {
        on_batch(BatchProgressUpdate {
            current_idx: idx,
            total,
            item_status: st,
            overall_fraction: frac,
            message: msg.to_string(),
        });
    };
    let dir = resolve_output_dir(&files[0], opts);
    match opts.tool {
        TransformTool::PdfMerge => {
            on_progress(0, BatchItemStatus::Processing, 0.12, "Merging PDFs...");
            let out = unique_out_path(&dir, &opts.pdf_name, "", "pdf");
            let mut jpeg_pages = Vec::new();
            for (i, p) in files.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled by user".into());
                }
                on_progress(
                    i,
                    BatchItemStatus::Processing,
                    0.15 + 0.70 * (i as f32 / total as f32),
                    &format!("Reading PDF {}/{total}...", i + 1),
                );
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
                if ext.eq_ignore_ascii_case("pdf") {
                    for (w, h, bgra) in render_pdf_selected_pages_bgra(wic, p, 1400, None, 0)? {
                        if cancel.load(Ordering::Relaxed) {
                            return Err("Cancelled by user".into());
                        }
                        jpeg_pages.push((w, h, encode_bgra_jpeg(wic, w, h, &bgra, 86)?));
                    }
                } else if let Ok((w, h, bgra)) = decode_file_bgra(wic, p) {
                    jpeg_pages.push((w, h, encode_bgra_jpeg(wic, w, h, &bgra, 86)?));
                }
                on_progress(
                    i,
                    BatchItemStatus::Done,
                    0.15 + 0.70 * ((i + 1) as f32 / total as f32),
                    &format!("Read PDF {}/{total}", i + 1),
                );
            }
            if jpeg_pages.is_empty() {
                return Err("No readable PDF or image pages to merge".into());
            }
            if !opts.pdf_page_order.is_empty() {
                let mut reordered = Vec::with_capacity(opts.pdf_page_order.len());
                for &p1 in &opts.pdf_page_order {
                    if p1 >= 1 && p1 <= jpeg_pages.len() {
                        reordered.push(jpeg_pages[p1 - 1].clone());
                    }
                }
                if !reordered.is_empty() {
                    jpeg_pages = reordered;
                }
            }
            let pdf = build_multi_image_pdf(&jpeg_pages);
            fs::write(&out, &pdf).map_err(|e| format!("Write merged PDF failed: {e}"))?;
            let ob = fs::metadata(&out).map(|m| m.len()).unwrap_or(pdf.len() as u64);
            on_progress(total - 1, BatchItemStatus::Done, 1.0, "Merged PDF Ready");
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
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled by user".into());
                }
                on_progress(
                    fi,
                    BatchItemStatus::Processing,
                    0.15 + 0.7 * (fi as f32 / total as f32),
                    &format!("Rendering {}/{total}...", fi + 1),
                );
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("page");
                let pages = render_pdf_selected_pages_bgra(wic, p, 1400, None, 0)?;
                for (pi, (w, h, bgra)) in pages.into_iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Cancelled by user".into());
                    }
                    let bytes = convert_bgra_to_format(wic, w, h, &bgra, img_fmt, opts.quality)?;
                    let out = unique_out_path(&dir, stem, &format!("_p{:02}", pi + 1), img_fmt.ext());
                    fs::write(&out, &bytes).map_err(|e| format!("Write page image failed: {e}"))?;
                    total_out += bytes.len() as u64;
                    outs.push(out);
                }
                on_progress(
                    fi,
                    BatchItemStatus::Done,
                    0.15 + 0.7 * ((fi + 1) as f32 / total as f32),
                    &format!("Rendered {}/{total}", fi + 1),
                );
            }
            on_progress(total - 1, BatchItemStatus::Done, 1.0, "Pages Exported");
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
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled by user".into());
                }
                on_progress(
                    fi,
                    BatchItemStatus::Processing,
                    0.15 + 0.75 * (fi as f32 / total as f32),
                    &format!("Processing PDF {}/{total}...", fi + 1),
                );
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("document");
                let rendered = render_pdf_selected_pages_bgra(wic, p, width, range, rot)?;
                let mut pages = Vec::with_capacity(rendered.len());
                for (w, h, bgra) in rendered {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Cancelled by user".into());
                    }
                    pages.push((w, h, encode_bgra_jpeg(wic, w, h, &bgra, q)?));
                }
                if total == 1 && !opts.pdf_page_order.is_empty() && opts.tool != TransformTool::PdfSplit {
                    let mut reordered = Vec::with_capacity(opts.pdf_page_order.len());
                    for &p1 in &opts.pdf_page_order {
                        if p1 >= 1 && p1 <= pages.len() {
                            reordered.push(pages[p1 - 1].clone());
                        }
                    }
                    if !reordered.is_empty() {
                        pages = reordered;
                    }
                }
                let pdf = build_multi_image_pdf(&pages);
                let out = unique_out_path(&dir, stem, suffix, "pdf");
                fs::write(&out, &pdf).map_err(|e| format!("Write PDF failed: {e}"))?;
                total_out += pdf.len() as u64;
                outs.push(out);
                on_progress(
                    fi,
                    BatchItemStatus::Done,
                    0.15 + 0.75 * ((fi + 1) as f32 / total as f32),
                    &format!("Finished PDF {}/{total}", fi + 1),
                );
            }
            on_progress(total - 1, BatchItemStatus::Done, 1.0, "Complete");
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

pub(super) fn trim_wav_pcm_native(src: &Path, dst: &Path, start_sec: u32, end_sec: u32) -> Result<(), String> {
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

pub(super) fn run_ffmpeg_args(ffmpeg: &Path, args: &[String]) -> Result<(), String> {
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

fn parse_ffmpeg_duration_and_audio(stderr: &str) -> Option<(f64, bool)> {
    let mut dur_secs = None;
    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Duration:") {
            let ts = rest.split(',').next().unwrap_or("").trim();
            let mut parts = ts.split(':');
            if let (Some(h), Some(m), Some(s)) = (parts.next(), parts.next(), parts.next()) {
                if let (Ok(hv), Ok(mv), Ok(sv)) = (h.parse::<f64>(), m.parse::<f64>(), s.parse::<f64>()) {
                    let total = hv * 3600.0 + mv * 60.0 + sv;
                    if total > 0.1 {
                        dur_secs = Some(total);
                    }
                }
            }
        }
    }
    let has_audio = stderr.contains("Audio:");
    dur_secs.map(|d| (d, has_audio))
}

fn probe_duration_and_audio_for_target(ffmpeg: &Path, src: &Path) -> (f64, bool) {
    if let Some((dur, has_aud)) = mf_av::probe_video_duration_and_audio_mta(src) {
        if dur > 0.1 {
            return (dur, has_aud);
        }
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if let Ok(out) = Command::new(ffmpeg)
        .args(["-hide_banner", "-i"])
        .arg(src)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if let Some(parsed) = parse_ffmpeg_duration_and_audio(&stderr) {
            return parsed;
        }
    }
    (10.0, true)
}

pub(super) fn execute_av_tool(
    files: &[PathBuf],
    opts: &TransformOptions,
    input_bytes: u64,
    cancel: &std::sync::atomic::AtomicBool,
    on_batch: &impl Fn(BatchProgressUpdate),
) -> Result<TransformOutcome, String> {
    use std::sync::atomic::Ordering;
    let total = files.len().max(1);
    let emit = |idx: usize, st: BatchItemStatus, frac: f32, msg: &str| {
        on_batch(BatchProgressUpdate {
            current_idx: idx,
            total,
            item_status: st,
            overall_fraction: frac,
            message: msg.to_string(),
        });
    };
    let ffmpeg = find_ffmpeg_binary();
    if opts.tool == TransformTool::VideoCompress && opts.max_target_mb.is_some() && ffmpeg.is_none() {
        return Err(format!(
            "{NEEDS_FFMPEG_PREFIX}Target File Size video compression requires FFmpeg (not installed) — click Install FFmpeg below"
        ));
    }

    let mut outs = Vec::new();
    let mut total_out = 0u64;
    for (i, p) in files.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            emit(i, BatchItemStatus::Cancelled, i as f32 / total as f32, "Cancelled by user");
            return Err("Cancelled by user".into());
        }
        emit(
            i,
            BatchItemStatus::Processing,
            0.12 + 0.78 * (i as f32 / total as f32),
            &format!("Processing {}/{total}...", i + 1),
        );
        let dir = resolve_output_dir(p, opts);
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("media");
        let in_ext = p.extension().and_then(|s| s.to_str()).unwrap_or("mp4").to_ascii_lowercase();

        if opts.tool == TransformTool::AudioTrim && in_ext == "wav" {
            let out = unique_out_path(&dir, stem, "_trim", "wav");
            trim_wav_pcm_native(p, &out, opts.trim_start_sec, opts.trim_end_sec)?;
            total_out += fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            outs.push(out);
            emit(
                i,
                BatchItemStatus::Done,
                0.12 + 0.78 * ((i + 1) as f32 / total as f32),
                &format!("Finished {}/{total}", i + 1),
            );
            continue;
        }

        // Target File Size Video Compression uses FFmpeg bitrate targeting directly
        if opts.tool == TransformTool::VideoCompress {
            if let Some(cap_mb) = opts.max_target_mb {
                let Some(ff) = ffmpeg.as_ref() else {
                    return Err(format!(
                        "{NEEDS_FFMPEG_PREFIX}Target File Size video compression requires FFmpeg (not installed) — click Install FFmpeg below"
                    ));
                };
                let target_bytes = ((cap_mb as f64) * 1_048_576.0).round().max(131_072.0) as u64;
                let (dur_secs, has_audio) = probe_duration_and_audio_for_target(ff, p);
                let plan = calculate_video_target_bitrates(target_bytes, dur_secs, has_audio);
                let out = unique_out_path(&dir, stem, "_target", "mp4");
                let vb = format!("{}k", plan.video_kbps);
                let mr = format!("{}k", (plan.video_kbps as f32 * 1.15).round() as u32);
                let bs = format!("{}k", plan.video_kbps.saturating_mul(2));
                let mut args = vec![
                    "-y".into(),
                    "-i".into(),
                    p.to_string_lossy().into_owned(),
                    "-c:v".into(),
                    "libx264".into(),
                    "-b:v".into(),
                    vb,
                    "-maxrate".into(),
                    mr,
                    "-bufsize".into(),
                    bs,
                    "-preset".into(),
                    "medium".into(),
                ];
                if has_audio && plan.audio_kbps > 0 {
                    args.extend([
                        "-c:a".into(),
                        "aac".into(),
                        "-b:a".into(),
                        format!("{}k", plan.audio_kbps),
                    ]);
                } else {
                    args.push("-an".into());
                }
                args.extend(["-movflags".into(), "+faststart".into(), out.to_string_lossy().into_owned()]);
                if let Err(e) = run_ffmpeg_args(ff, &args) {
                    emit(i, BatchItemStatus::Failed, i as f32 / total as f32, &e);
                    return Err(e);
                }
                total_out += fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
                outs.push(out);
                emit(
                    i,
                    BatchItemStatus::Done,
                    0.12 + 0.78 * ((i + 1) as f32 / total as f32),
                    &format!("Finished {}/{total}", i + 1),
                );
                continue;
            }
        }

        // Lossless FFmpeg stream-copy fast path for Trim, Mute, and Extract Audio when FFmpeg is available,
        // with clean fallback to native Media Foundation / re-encode if stream copy fails or FFmpeg is missing.
        if let Some(ff) = ffmpeg.as_ref() {
            let s_str = p.to_string_lossy().into_owned();
            let start_s = opts.trim_start_sec.to_string();
            let end_s = opts.trim_end_sec.max(opts.trim_start_sec + 1).to_string();
            let copy_ext = if matches!(in_ext.as_str(), "mp4" | "m4v" | "mov" | "mkv" | "webm") {
                in_ext.as_str()
            } else {
                "mp4"
            };
            let fast_copy_res: Option<(PathBuf, Vec<String>)> = match opts.tool {
                TransformTool::VideoTrim => {
                    emit(i, BatchItemStatus::Processing, 0.35, "Trimming losslessly (FFmpeg stream copy)...");
                    let o = unique_out_path(&dir, stem, "_trim", copy_ext);
                    let a = vec![
                        "-y".into(),
                        "-ss".into(),
                        start_s.clone(),
                        "-to".into(),
                        end_s.clone(),
                        "-i".into(),
                        s_str.clone(),
                        "-c".into(),
                        "copy".into(),
                        "-avoid_negative_ts".into(),
                        "make_zero".into(),
                        o.to_string_lossy().into_owned(),
                    ];
                    Some((o, a))
                }
                TransformTool::VideoMute => {
                    emit(i, BatchItemStatus::Processing, 0.35, "Muting losslessly (FFmpeg stream copy)...");
                    let o = unique_out_path(&dir, stem, "_muted", copy_ext);
                    let a = vec![
                        "-y".into(),
                        "-i".into(),
                        s_str.clone(),
                        "-an".into(),
                        "-c:v".into(),
                        "copy".into(),
                        o.to_string_lossy().into_owned(),
                    ];
                    Some((o, a))
                }
                TransformTool::VideoExtractAudio if opts.audio_format == AudioTargetFormat::M4a => {
                    emit(i, BatchItemStatus::Processing, 0.35, "Extracting audio (FFmpeg stream copy)...");
                    let o = unique_out_path(&dir, stem, "_audio", "m4a");
                    let a = vec![
                        "-y".into(),
                        "-i".into(),
                        s_str.clone(),
                        "-vn".into(),
                        "-c:a".into(),
                        "copy".into(),
                        o.to_string_lossy().into_owned(),
                    ];
                    Some((o, a))
                }
                _ => None,
            };
            if let Some((out_fast, args_fast)) = fast_copy_res {
                if run_ffmpeg_args(ff, &args_fast).is_ok()
                    && fs::metadata(&out_fast).is_ok_and(|m| m.len() > 256)
                {
                    total_out += fs::metadata(&out_fast).map(|m| m.len()).unwrap_or(0);
                    outs.push(out_fast);
                    emit(
                        i,
                        BatchItemStatus::Done,
                        0.12 + 0.78 * ((i + 1) as f32 / total as f32),
                        &format!("Finished {}/{total}", i + 1),
                    );
                    continue;
                }
                let _ = fs::remove_file(&out_fast);
            }
        }

        match try_run_av_mf_native(p, &dir, stem, &in_ext, opts, cancel, &|f, lbl| {
            let base = i as f32 / total as f32;
            let span = 0.80 / total as f32;
            emit(i, BatchItemStatus::Processing, 0.12 + base * 0.80 + f.clamp(0.0, 1.0) * span, lbl);
        }) {
            Ok(Some(out)) => {
                total_out += fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
                outs.push(out);
                emit(
                    i,
                    BatchItemStatus::Done,
                    0.12 + 0.78 * ((i + 1) as f32 / total as f32),
                    &format!("Finished {}/{total}", i + 1),
                );
                continue;
            }
            Ok(None) => {}
            Err(mf_err) => {
                if cancel.load(Ordering::Relaxed)
                    || mf_err.contains("Cancelled")
                    || mf_err.contains("selected trim range")
                    || mf_err.contains("selected range")
                {
                    emit(i, BatchItemStatus::Cancelled, i as f32 / total as f32, &mf_err);
                    return Err(mf_err);
                }
                if ffmpeg.is_none() {
                    let msg = format!(
                        "{NEEDS_FFMPEG_PREFIX}Native codec unavailable ({mf_err}) — click Install FFmpeg for full format support"
                    );
                    emit(i, BatchItemStatus::Failed, i as f32 / total as f32, &msg);
                    return Err(msg);
                }
            }
        }

        let Some(ff) = ffmpeg.as_ref() else {
            let msg = format!(
                "{NEEDS_FFMPEG_PREFIX}Needs portable FFmpeg for .{in_ext} → {} — click Install FFmpeg below",
                opts.tool.label()
            );
            emit(i, BatchItemStatus::Failed, i as f32 / total as f32, &msg);
            return Err(msg);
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
            TransformTool::VideoTrim => {
                let o = unique_out_path(&dir, stem, "_trim", "mp4");
                let a = vec![
                    "-y".into(), "-ss".into(), start_s, "-to".into(), end_s,
                    "-i".into(), s_str, "-c:v".into(), "libx264".into(), "-preset".into(), "fast".into(),
                    "-crf".into(), "20".into(), "-c:a".into(), "aac".into(), o.to_string_lossy().into_owned(),
                ];
                (o, a)
            }
            TransformTool::AudioTrim => {
                let o = unique_out_path(&dir, stem, "_trim", &in_ext);
                let a = vec![
                    "-y".into(), "-ss".into(), start_s, "-to".into(), end_s,
                    "-i".into(), s_str, "-c:a".into(), "copy".into(), o.to_string_lossy().into_owned(),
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

        if let Err(e) = run_ffmpeg_args(ff, &args) {
            emit(i, BatchItemStatus::Failed, i as f32 / total as f32, &e);
            return Err(e);
        }
        total_out += fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
        outs.push(out);
        emit(
            i,
            BatchItemStatus::Done,
            0.12 + 0.78 * ((i + 1) as f32 / total as f32),
            &format!("Finished {}/{total}", i + 1),
        );
    }
    emit(total - 1, BatchItemStatus::Done, 1.0, "Complete");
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

