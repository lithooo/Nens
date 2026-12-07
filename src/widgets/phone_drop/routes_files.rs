#![allow(unused_imports, dead_code)]
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::widgets::media::MediaSessionItem;

use serde::{Deserialize, Serialize};
use windows::ApplicationModel::DataTransfer::{
    DataRequestedEventArgs, DataTransferManager,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, HWND, LPARAM, NO_ERROR, WPARAM};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::WinRT::{
    RoInitialize, RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY, VK_BACK, VK_CONTROL,
    VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F5, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{IDataTransferManagerInterop, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, PostMessageW, SetCursorPos, SetForegroundWindow, HWND_BROADCAST,
    SC_MONITORPOWER, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SW_SHOWNORMAL, WM_SYSCOMMAND,
};
use windows_collections::IIterable;
use windows_core::{Interface, HSTRING, PCWSTR};

use crate::config::{PairedPhoneDevice, PhoneDropConfig};
use crate::logger;

use super::*;

pub(super) fn stream_fixed_body_to_file(
    stream: &mut TcpStream,
    dst_path: &Path,
    content_len: u64,
    progress: &PhoneProgressState,
    hwnd_raw: usize,
) -> Result<u64, String> {
    let f = File::create(dst_path).map_err(|e| format!("create failed: {e}"))?;
    let mut out = BufWriter::with_capacity(65_536, f);
    let mut buf = [0u8; 65_536];
    let mut rem = content_len;
    let mut written = 0u64;
    let mut last_notify = Instant::now();

    while rem > 0 {
        let want = (rem as usize).min(buf.len());
        match stream.read(&mut buf[..want]) {
            Ok(0) => return Err("unexpected EOF while reading upload".into()),
            Ok(n) => {
                out.write_all(&buf[..n]).map_err(|e| format!("disk write failed: {e}"))?;
                rem -= n as u64;
                written += n as u64;
                if last_notify.elapsed() >= Duration::from_millis(80) {
                    last_notify = Instant::now();
                    if let Ok(mut pg) = progress.lock() {
                        pg.bytes_done = written;
                        pg.updated_tick_ms = now_tick_u64();
                    }
                    post_window_msg(hwnd_raw, WM_APP_PHONE_PROGRESS);
                }
            }
            Err(e) => return Err(format!("socket read failed: {e}")),
        }
    }
    out.flush().map_err(|e| format!("flush failed: {e}"))?;
    Ok(written)
}

pub(super) fn stream_chunked_aes_gcm_body_to_file(
    stream: &mut TcpStream,
    dst_path: &Path,
    key: &[u8; 32],
    progress: &PhoneProgressState,
    hwnd_raw: usize,
) -> Result<u64, String> {
    let f = File::create(dst_path).map_err(|e| format!("create failed: {e}"))?;
    let mut out = BufWriter::with_capacity(65_536, f);
    let mut written = 0u64;
    let mut last_notify = Instant::now();

    while let Some(plain) = read_chunked_aes_gcm_frame(stream, key)? {
        out.write_all(&plain)
            .map_err(|e| format!("disk write failed: {e}"))?;
        written += plain.len() as u64;
        if last_notify.elapsed() >= Duration::from_millis(80) {
            last_notify = Instant::now();
            if let Ok(mut pg) = progress.lock() {
                pg.bytes_done = written;
                pg.updated_tick_ms = now_tick_u64();
            }
            post_window_msg(hwnd_raw, WM_APP_PHONE_PROGRESS);
        }
    }
    out.flush().map_err(|e| format!("flush failed: {e}"))?;
    Ok(written)
}

pub(super) fn stream_chunked_body_to_file(
    stream: &mut TcpStream,
    dst_path: &Path,
    progress: &PhoneProgressState,
    hwnd_raw: usize,
) -> Result<u64, String> {
    let f = File::create(dst_path).map_err(|e| format!("create failed: {e}"))?;
    let mut out = BufWriter::with_capacity(65_536, f);
    let mut written = 0u64;
    let mut last_notify = Instant::now();
    let mut buf = [0u8; 65_536];

    loop {
        let mut line = Vec::with_capacity(32);
        let mut b = [0u8; 1];
        loop {
            stream.read_exact(&mut b).map_err(|e| format!("chunk header read failed: {e}"))?;
            line.push(b[0]);
            if line.ends_with(b"\n") || line.len() > 256 {
                break;
            }
        }
        let line_str = String::from_utf8_lossy(&line);
        let size_hex = line_str.trim().split(';').next().unwrap_or("").trim();
        let chunk_sz = u64::from_str_radix(size_hex, 16)
            .map_err(|_| format!("invalid chunk length: {size_hex}"))?;
        if chunk_sz == 0 {
            let mut crlf = [0u8; 2];
            let _ = stream.read_exact(&mut crlf);
            break;
        }
        let mut rem = chunk_sz;
        while rem > 0 {
            let want = (rem as usize).min(buf.len());
            let n = stream.read(&mut buf[..want]).map_err(|e| format!("chunk read failed: {e}"))?;
            if n == 0 {
                return Err("unexpected EOF inside chunk".into());
            }
            out.write_all(&buf[..n]).map_err(|e| format!("disk write failed: {e}"))?;
            rem -= n as u64;
            written += n as u64;
            if last_notify.elapsed() >= Duration::from_millis(80) {
                last_notify = Instant::now();
                if let Ok(mut pg) = progress.lock() {
                    pg.bytes_done = written;
                    pg.updated_tick_ms = now_tick_u64();
                }
                post_window_msg(hwnd_raw, WM_APP_PHONE_PROGRESS);
            }
        }
        let mut crlf = [0u8; 2];
        stream.read_exact(&mut crlf).map_err(|e| format!("chunk CRLF missing: {e}"))?;
    }
    out.flush().map_err(|e| format!("flush failed: {e}"))?;
    Ok(written)
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct SandboxedFileEntry {
    name: String,
    rel_path: String,
    size: u64,
    modified: u64,
    is_dir: bool,
    ext: String,
}

pub(super) fn resolve_sandboxed_pc_root(root_name: &str) -> Result<(String, PathBuf), String> {
    let key = root_name.trim().to_ascii_lowercase();
    let base = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or_else(|| "USERPROFILE not set".to_string())?;
    let (norm, known_id, fallback_sub) = match key.as_str() {
        "desktop" => (
            "desktop".to_string(),
            &windows::Win32::UI::Shell::FOLDERID_Desktop,
            base.join("Desktop"),
        ),
        "downloads" => (
            "downloads".to_string(),
            &windows::Win32::UI::Shell::FOLDERID_Downloads,
            base.join("Downloads"),
        ),
        _ => return Err("Invalid root; only desktop or downloads allowed".into()),
    };
    let sub = unsafe {
        match windows::Win32::UI::Shell::SHGetKnownFolderPath(
            known_id,
            windows::Win32::UI::Shell::KNOWN_FOLDER_FLAG(0),
            None,
        ) {
            Ok(pwstr) => {
                let s = pwstr.to_string().unwrap_or_default();
                windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.as_ptr() as *const _));
                let p = PathBuf::from(s);
                if p.is_dir() { p } else { fallback_sub }
            }
            Err(_) => fallback_sub,
        }
    };
    if !sub.is_dir() {
        return Err(format!("{norm} folder unavailable"));
    }
    Ok((norm, sub))
}

pub(super) fn sanitize_sandboxed_rel_path(rel_path: &str) -> Result<String, String> {
    let clean = rel_path.trim();
    if clean.is_empty() {
        return Ok(String::new());
    }
    if clean.contains('\0')
        || clean.contains(':')
        || clean.starts_with('/')
        || clean.starts_with('\\')
    {
        return Err("Forbidden path characters".into());
    }
    let mut parts: Vec<String> = Vec::new();
    for seg in clean.split(['/', '\\']) {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err("Path traversal rejected".into());
        }
        parts.push(seg.to_string());
    }
    Ok(parts.join("/"))
}

pub(super) fn resolve_sandboxed_in_dir(root_dir: &Path, rel_path: &str) -> Result<PathBuf, String> {
    let safe_rel = sanitize_sandboxed_rel_path(rel_path)?;
    let canon_root = fs::canonicalize(root_dir).map_err(|e| format!("Root canonicalize failed: {e}"))?;
    let mut candidate = root_dir.to_path_buf();
    if !safe_rel.is_empty() {
        for seg in safe_rel.split('/') {
            candidate.push(seg);
        }
    }
    let canon_target = fs::canonicalize(&candidate).map_err(|e| format!("Path not found: {e}"))?;
    if !canon_target.starts_with(&canon_root) {
        return Err("Path escapes sandboxed root".into());
    }
    Ok(canon_target)
}

pub(super) fn resolve_sandboxed_pc_path(root_name: &str, rel_path: &str) -> Result<PathBuf, String> {
    let (_norm, root_dir) = resolve_sandboxed_pc_root(root_name)?;
    resolve_sandboxed_in_dir(&root_dir, rel_path)
}

pub(super) fn list_sandboxed_pc_dir(
    root_name: &str,
    rel_path: &str,
) -> Result<(String, String, Vec<SandboxedFileEntry>), String> {
    let (norm_root, _) = resolve_sandboxed_pc_root(root_name)?;
    let safe_rel = sanitize_sandboxed_rel_path(rel_path)?;
    let dir_path = resolve_sandboxed_pc_path(&norm_root, &safe_rel)?;
    if !dir_path.is_dir() {
        return Err("Requested path is not a directory".into());
    }
    let mut entries = Vec::new();
    let rd = fs::read_dir(&dir_path).map_err(|e| format!("Cannot read directory: {e}"))?;
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("desktop.ini") || name.eq_ignore_ascii_case("thumbs.db") {
            continue;
        }
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let is_dir = meta.is_dir();
        let size = if is_dir { 0 } else { meta.len() };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let ext = if is_dir {
            String::new()
        } else {
            item.path()
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default()
        };
        let item_rel = if safe_rel.is_empty() {
            name.clone()
        } else {
            format!("{safe_rel}/{name}")
        };
        entries.push(SandboxedFileEntry {
            name,
            rel_path: item_rel,
            size,
            modified,
            is_dir,
            ext,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| b.modified.cmp(&a.modified))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    entries.truncate(200);
    Ok((norm_root, safe_rel, entries))
}

pub(super) fn stream_file_download(
    stream: &mut TcpStream,
    file_path: &Path,
    chunked_enc_key: Option<&[u8; 32]>,
) {
    let Ok(meta) = fs::metadata(file_path) else {
        let _ = write_json_response(stream, 404, r#"{"ok":false,"error":"file not found"}"#);
        return;
    };
    if !meta.is_file() {
        let _ = write_json_response(stream, 400, r#"{"ok":false,"error":"not a file"}"#);
        return;
    }
    let Ok(mut f) = File::open(file_path) else {
        let _ = write_json_response(stream, 403, r#"{"ok":false,"error":"cannot open file"}"#);
        return;
    };
    let fname = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download.bin")
        .replace('"', "");
    let total = meta.len();
    let hdr = if chunked_enc_key.is_some() {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nX-Nens-Stream-Enc: {STREAM_ENC_HEADER_VALUE}\r\nX-Nens-Unencrypted-Size: {total}\r\nContent-Disposition: attachment; filename=\"{fname}\"\r\nConnection: close\r\n\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {total}\r\nContent-Disposition: attachment; filename=\"{fname}\"\r\nConnection: close\r\n\r\n"
        )
    };
    if stream.write_all(hdr.as_bytes()).is_err() {
        return;
    }
    let mut buf = [0u8; 64 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if let Some(key) = chunked_enc_key {
                    if write_chunked_aes_gcm_frame(stream, key, &buf[..n]).is_err() {
                        return;
                    }
                } else if stream.write_all(&buf[..n]).is_err() {
                    return;
                }
            }
            Err(_) => return,
        }
    }
    if chunked_enc_key.is_some() {
        let _ = write_chunked_aes_gcm_eof(stream);
    }
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
}


pub(super) fn unique_receive_path(dir: &Path, clean_name: &str) -> PathBuf {
    let candidate = dir.join(clean_name);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(clean_name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = p.extension().and_then(|e| e.to_str());
    for i in 1..=999 {
        let alt = match ext {
            Some(ex) if !ex.is_empty() => format!("{stem} ({i}).{ex}"),
            _ => format!("{stem} ({i})"),
        };
        let path = dir.join(alt);
        if !path.exists() {
            return path;
        }
    }
    dir.join(format!("{}_{clean_name}", now_tick_u64()))
}

pub(super) fn drops_dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("mynotch_test_drops_{}", std::process::id()));
    let _ = fs::create_dir_all(&d);
    d
}

pub(super) fn sanitize_upload_name(s: &str) -> String {
    let base = Path::new(s)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("upload.bin");
    let clean: String = base
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            _ => c,
        })
        .collect();
    if clean.is_empty() {
        "upload.bin".into()
    } else {
        clean
    }
}

pub(super) fn percent_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

pub(super) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(super) fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn format_human_bytes(b: u64) -> String {
    if b >= 1_073_741_824 {
        format!("{:.2} GB", b as f64 / 1_073_741_824.0)
    } else if b >= 1_048_576 {
        format!("{:.1} MB", b as f64 / 1_048_576.0)
    } else if b >= 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else {
        format!("{b} B")
    }
}

