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

/// Decodes an HTTP/1.1 `Transfer-Encoding: chunked` byte stream transparently into raw payload bytes.
pub(super) struct HttpChunkedReader<R: Read> {
    inner: R,
    chunk_rem: u64,
    need_crlf: bool,
    eof: bool,
}

impl<R: Read> HttpChunkedReader<R> {
    pub(super) fn new(inner: R) -> Self {
        Self {
            inner,
            chunk_rem: 0,
            need_crlf: false,
            eof: false,
        }
    }

    fn read_line_crlf(&mut self) -> std::io::Result<String> {
        let mut line = Vec::with_capacity(32);
        let mut b = [0u8; 1];
        loop {
            let n = self.inner.read(&mut b)?;
            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "unexpected EOF reading HTTP chunk line",
                ));
            }
            line.push(b[0]);
            if line.ends_with(b"\n") {
                break;
            }
            if line.len() > 1024 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "HTTP chunk header line too long",
                ));
            }
        }
        Ok(String::from_utf8_lossy(&line).into_owned())
    }

    fn consume_crlf(&mut self) -> std::io::Result<()> {
        let mut b = [0u8; 1];
        self.inner.read_exact(&mut b)?;
        if b[0] == b'\r' {
            self.inner.read_exact(&mut b)?;
            if b[0] != b'\n' {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "malformed HTTP chunk CRLF",
                ));
            }
        } else if b[0] != b'\n' {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "missing HTTP chunk terminator",
            ));
        }
        Ok(())
    }
}

impl<R: Read> Read for HttpChunkedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.eof || buf.is_empty() {
            return Ok(0);
        }
        while self.chunk_rem == 0 {
            if self.need_crlf {
                self.consume_crlf()?;
                self.need_crlf = false;
            }
            let line = self.read_line_crlf()?;
            let size_hex = line.trim().split(';').next().unwrap_or("").trim();
            let sz = u64::from_str_radix(size_hex, 16).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("invalid HTTP chunk length: {size_hex}"),
                )
            })?;
            if sz == 0 {
                loop {
                    let tr = self.read_line_crlf()?;
                    if tr.trim().is_empty() {
                        break;
                    }
                }
                self.eof = true;
                return Ok(0);
            }
            self.chunk_rem = sz;
            self.need_crlf = true;
        }
        let want = (self.chunk_rem as usize).min(buf.len());
        let n = self.inner.read(&mut buf[..want])?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "unexpected EOF inside HTTP chunk",
            ));
        }
        self.chunk_rem -= n as u64;
        if self.chunk_rem == 0 && self.need_crlf {
            self.consume_crlf()?;
            self.need_crlf = false;
        }
        Ok(n)
    }
}

pub(super) fn stream_chunked_aes_gcm_body_to_file<R: Read>(
    reader: &mut R,
    dst_path: &Path,
    key: &[u8; 32],
    progress: &PhoneProgressState,
    hwnd_raw: usize,
) -> Result<u64, String> {
    let f = File::create(dst_path).map_err(|e| format!("create failed: {e}"))?;
    let mut out = BufWriter::with_capacity(65_536, f);
    let mut written = 0u64;
    let mut last_notify = Instant::now();

    while let Some(plain) = read_chunked_aes_gcm_frame(reader, key)? {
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

#[derive(Debug, Clone, Serialize)]
pub struct LogicalDriveInfo {
    pub letter: String,
    pub root_id: String,
    pub root_path: String,
    pub label: String,
    pub drive_type: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuickAccessShortcut {
    pub id: String,
    pub label: String,
    pub path: String,
    pub exists: bool,
}

/// Returns `true` for protected Windows OS folders that should return HTTP 403 cleanly.
pub fn is_restricted_system_folder(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    matches!(
        low.as_str(),
        "system volume information"
            | "$recycle.bin"
            | "config.msi"
            | "recovery"
            | "$windows.~bt"
            | "documents and settings"
    )
}

fn known_folder_path(
    known_id: &windows_core::GUID,
    fallback_sub: PathBuf,
) -> PathBuf {
    unsafe {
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
    }
}

/// Enumerates mounted Windows logical drives (`A:\`..`Z:\`) with volume labels, drive types, and space info.
/// Suppresses critical error popups for empty removable/optical drives.
pub fn enumerate_logical_drives() -> Vec<LogicalDriveInfo> {
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows::Win32::System::Diagnostics::Debug::{
        SetThreadErrorMode, SEM_FAILCRITICALERRORS, THREAD_ERROR_MODE,
    };

    let mut prev_mode = THREAD_ERROR_MODE(0);
    unsafe {
        let _ = SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&mut prev_mode));
    }

    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for bit in 0u32..26 {
        if (mask & (1u32 << bit)) == 0 {
            continue;
        }
        let letter_ch = (b'A' + bit as u8) as char;
        let root_path = format!("{letter_ch}:\\");
        let root_w: Vec<u16> = root_path.encode_utf16().chain(std::iter::once(0)).collect();
        let dtype_raw = unsafe { GetDriveTypeW(PCWSTR(root_w.as_ptr())) };
        // 0 = DRIVE_UNKNOWN, 1 = DRIVE_NO_ROOT_DIR, 2 = REMOVABLE, 3 = FIXED, 4 = REMOTE, 5 = CDROM, 6 = RAMDISK
        let drive_type = match dtype_raw {
            2 => "removable",
            3 => "fixed",
            4 => "network",
            5 => "cdrom",
            6 => "ramdisk",
            _ => continue,
        };

        let mut vol_buf = [0u16; 260];
        let label = if drive_type == "network" {
            // Avoid blocking on disconnected network shares during volume-label probes.
            String::from("Network Drive")
        } else {
            let vol_ok = unsafe {
                GetVolumeInformationW(
                    PCWSTR(root_w.as_ptr()),
                    Some(&mut vol_buf),
                    None,
                    None,
                    None,
                    None,
                )
                .is_ok()
            };
            let parsed = if vol_ok {
                let end = vol_buf.iter().position(|&c| c == 0).unwrap_or(vol_buf.len());
                String::from_utf16_lossy(&vol_buf[..end]).trim().to_string()
            } else {
                String::new()
            };
            if !parsed.is_empty() {
                parsed
            } else {
                match drive_type {
                    "fixed" => "Local Disk".to_string(),
                    "removable" => "Removable Drive".to_string(),
                    "cdrom" => "Optical Drive".to_string(),
                    "ramdisk" => "RAM Disk".to_string(),
                    _ => "Drive".to_string(),
                }
            }
        };

        let (free_bytes, total_bytes) = if drive_type == "network" {
            (0, 0)
        } else {
            let mut free_avail = 0u64;
            let mut total = 0u64;
            let mut total_free = 0u64;
            let ok = unsafe {
                GetDiskFreeSpaceExW(
                    PCWSTR(root_w.as_ptr()),
                    Some(&mut free_avail),
                    Some(&mut total),
                    Some(&mut total_free),
                )
                .is_ok()
            };
            if ok { (free_avail, total) } else { (0, 0) }
        };

        out.push(LogicalDriveInfo {
            letter: format!("{letter_ch}:"),
            root_id: format!("drive:{letter_ch}"),
            root_path,
            label,
            drive_type: drive_type.to_string(),
            free_bytes,
            total_bytes,
        });
    }

    unsafe {
        let _ = SetThreadErrorMode(prev_mode, None);
    }
    out
}

/// Enumerates Quick Access shortcuts (`Desktop`, `Downloads`, `Documents`, `Pictures`, `User Profile`).
pub fn enumerate_quick_access_shortcuts() -> Vec<QuickAccessShortcut> {
    let base = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default();
    let specs: [(&str, &str, PathBuf); 5] = [
        (
            "desktop",
            "Desktop",
            known_folder_path(&windows::Win32::UI::Shell::FOLDERID_Desktop, base.join("Desktop")),
        ),
        (
            "downloads",
            "Downloads",
            known_folder_path(&windows::Win32::UI::Shell::FOLDERID_Downloads, base.join("Downloads")),
        ),
        (
            "documents",
            "Documents",
            known_folder_path(&windows::Win32::UI::Shell::FOLDERID_Documents, base.join("Documents")),
        ),
        (
            "pictures",
            "Pictures",
            known_folder_path(&windows::Win32::UI::Shell::FOLDERID_Pictures, base.join("Pictures")),
        ),
        ("user_profile", "User Profile", base),
    ];
    specs
        .into_iter()
        .map(|(id, label, p)| QuickAccessShortcut {
            id: id.to_string(),
            label: label.to_string(),
            exists: p.is_dir(),
            path: p.to_string_lossy().into_owned(),
        })
        .collect()
}

pub(crate) fn resolve_sandboxed_pc_root(root_name: &str) -> Result<(String, PathBuf), String> {
    let raw = root_name.trim();
    let key = raw.to_ascii_lowercase();

    // Support logical drive roots: "drive:C", "C:", "C"
    let drive_letter_opt: Option<char> = if let Some(rest) = key.strip_prefix("drive:") {
        let r = rest.trim().trim_end_matches([':', '\\', '/']);
        (r.len() == 1 && r.as_bytes()[0].is_ascii_alphabetic())
            .then(|| r.as_bytes()[0].to_ascii_uppercase() as char)
    } else if key.len() == 2 && key.as_bytes()[0].is_ascii_alphabetic() && key.as_bytes()[1] == b':' {
        Some(key.as_bytes()[0].to_ascii_uppercase() as char)
    } else if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() {
        Some(key.as_bytes()[0].to_ascii_uppercase() as char)
    } else {
        None
    };

    if let Some(letter) = drive_letter_opt {
        let p = PathBuf::from(format!("{letter}:\\"));
        if p.is_dir() {
            return Ok((format!("drive:{letter}"), p));
        }
        return Err(format!("Drive {letter}: is not accessible"));
    }

    let base = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or_else(|| "USERPROFILE not set".to_string())?;
    let (norm, sub) = match key.as_str() {
        "desktop" => (
            "desktop".to_string(),
            known_folder_path(&windows::Win32::UI::Shell::FOLDERID_Desktop, base.join("Desktop")),
        ),
        "downloads" => (
            "downloads".to_string(),
            known_folder_path(&windows::Win32::UI::Shell::FOLDERID_Downloads, base.join("Downloads")),
        ),
        "documents" => (
            "documents".to_string(),
            known_folder_path(&windows::Win32::UI::Shell::FOLDERID_Documents, base.join("Documents")),
        ),
        "pictures" => (
            "pictures".to_string(),
            known_folder_path(&windows::Win32::UI::Shell::FOLDERID_Pictures, base.join("Pictures")),
        ),
        "user_profile" | "profile" | "home" => ("user_profile".to_string(), base),
        _ => return Err("Invalid root; expected desktop, downloads, documents, pictures, user_profile, or drive:<LETTER>".into()),
    };
    if !sub.is_dir() {
        return Err(format!("{norm} folder unavailable"));
    }
    Ok((norm, sub))
}

pub(super) fn strip_win32_verbatim_prefix(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p.to_path_buf()
    }
}

pub(crate) fn is_win32_reserved_name(name: &str) -> bool {
    let trimmed = name.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        return false;
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub(crate) fn validate_pc_filename(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("Filename cannot be empty".into());
    }
    if raw != raw.trim() {
        return Err("Filename cannot start or end with whitespace".into());
    }
    if raw == "." || raw == ".." || raw.ends_with('.') {
        return Err("Invalid filename".into());
    }
    if raw.chars().count() > 200 {
        return Err("Filename too long (max 200 chars)".into());
    }
    if raw.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'
            )
    }) {
        return Err("Filename contains forbidden characters".into());
    }
    if is_win32_reserved_name(raw) {
        return Err("Filename uses a reserved Windows device name".into());
    }
    Ok(raw.to_string())
}

pub(crate) fn sanitize_sandboxed_rel_path(rel_path: &str) -> Result<String, String> {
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
    let root_meta = fs::symlink_metadata(root_dir).map_err(|e| format!("Root stat failed: {e}"))?;
    if root_meta.file_type().is_symlink() {
        return Err("Root symlink rejected".into());
    }
    let canon_root = fs::canonicalize(root_dir).map_err(|e| format!("Root canonicalize failed: {e}"))?;
    let mut candidate = root_dir.to_path_buf();
    if !safe_rel.is_empty() {
        for seg in safe_rel.split('/') {
            if is_restricted_system_folder(seg) {
                return Err("Access denied to restricted system folder".into());
            }
            candidate.push(seg);
            if let Ok(meta) = fs::symlink_metadata(&candidate) {
                if meta.file_type().is_symlink() {
                    return Err("Symlink inside sandboxed path rejected".into());
                }
            }
        }
    }
    let canon_target = fs::canonicalize(&candidate).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            format!("Access denied: {e}")
        } else {
            format!("Path not found: {e}")
        }
    })?;
    if !canon_target.starts_with(&canon_root) {
        return Err("Path escapes sandboxed root".into());
    }
    Ok(canon_target)
}

pub(super) fn resolve_sandboxed_pc_path(root_name: &str, rel_path: &str) -> Result<PathBuf, String> {
    let (_norm, root_dir) = resolve_sandboxed_pc_root(root_name)?;
    resolve_sandboxed_in_dir(&root_dir, rel_path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SandboxedFileOpError {
    BadRequest(String),
    Forbidden(String),
    NotFound(String),
    Conflict(String),
    Internal(String),
}

impl SandboxedFileOpError {
    pub(crate) fn status_code(&self) -> u16 {
        match self {
            Self::BadRequest(_) => 400,
            Self::Forbidden(_) => 403,
            Self::NotFound(_) => 404,
            Self::Conflict(_) => 409,
            Self::Internal(_) => 500,
        }
    }

    pub(crate) fn message(&self) -> &str {
        match self {
            Self::BadRequest(s)
            | Self::Forbidden(s)
            | Self::NotFound(s)
            | Self::Conflict(s)
            | Self::Internal(s) => s,
        }
    }
}

fn map_resolve_err(err: String) -> SandboxedFileOpError {
    if err.contains("escapes")
        || err.contains("traversal")
        || err.contains("Symlink")
        || err.contains("symlink")
        || err.contains("Invalid root")
        || err.contains("Forbidden")
        || err.contains("Access denied")
        || err.contains("restricted")
    {
        SandboxedFileOpError::Forbidden(err)
    } else if err.contains("not found") || err.contains("Path not found") {
        SandboxedFileOpError::NotFound(err)
    } else {
        SandboxedFileOpError::BadRequest(err)
    }
}

pub(crate) fn mkdir_in_dir(
    root_dir: &Path,
    parent_rel: &str,
    folder_name: &str,
) -> Result<(String, String), SandboxedFileOpError> {
    let valid_name =
        validate_pc_filename(folder_name).map_err(SandboxedFileOpError::BadRequest)?;
    let norm_parent =
        sanitize_sandboxed_rel_path(parent_rel).map_err(SandboxedFileOpError::Forbidden)?;
    let canon_root = fs::canonicalize(root_dir)
        .map_err(|e| SandboxedFileOpError::Internal(format!("Root canonicalize failed: {e}")))?;
    let parent_dir =
        resolve_sandboxed_in_dir(root_dir, &norm_parent).map_err(map_resolve_err)?;
    if !parent_dir.is_dir() {
        return Err(SandboxedFileOpError::BadRequest(
            "Parent path is not a directory".into(),
        ));
    }
    let target = parent_dir.join(&valid_name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(SandboxedFileOpError::Conflict(
            "Folder or file already exists".into(),
        ));
    }
    fs::create_dir(&target)
        .map_err(|e| SandboxedFileOpError::Internal(format!("Create folder failed: {e}")))?;
    let canon_created = fs::canonicalize(&target)
        .map_err(|e| SandboxedFileOpError::Internal(format!("Verify folder failed: {e}")))?;
    if !canon_created.starts_with(&canon_root) {
        let _ = fs::remove_dir(&target);
        return Err(SandboxedFileOpError::Forbidden(
            "Created path escapes sandboxed root".into(),
        ));
    }
    let new_rel = if norm_parent.is_empty() {
        valid_name.clone()
    } else {
        format!("{norm_parent}/{valid_name}")
    };
    Ok((new_rel, valid_name))
}

pub(crate) fn rename_in_dir(
    root_dir: &Path,
    rel_path: &str,
    new_name: &str,
) -> Result<(String, String, String), SandboxedFileOpError> {
    let norm_rel =
        sanitize_sandboxed_rel_path(rel_path).map_err(SandboxedFileOpError::Forbidden)?;
    if norm_rel.is_empty() {
        return Err(SandboxedFileOpError::BadRequest(
            "Cannot rename root directory".into(),
        ));
    }
    let valid_new = validate_pc_filename(new_name).map_err(SandboxedFileOpError::BadRequest)?;
    let canon_root = fs::canonicalize(root_dir)
        .map_err(|e| SandboxedFileOpError::Internal(format!("Root canonicalize failed: {e}")))?;
    let src_canon = resolve_sandboxed_in_dir(root_dir, &norm_rel).map_err(map_resolve_err)?;
    if src_canon == canon_root {
        return Err(SandboxedFileOpError::Forbidden(
            "Cannot rename sandboxed root".into(),
        ));
    }
    let parent = src_canon.parent().ok_or_else(|| {
        SandboxedFileOpError::Forbidden("Target has no parent directory".into())
    })?;
    if !parent.starts_with(&canon_root) {
        return Err(SandboxedFileOpError::Forbidden(
            "Target parent escapes sandboxed root".into(),
        ));
    }
    let dst = parent.join(&valid_new);
    if let Ok(dst_canon) = fs::canonicalize(&dst) {
        if dst_canon != src_canon {
            return Err(SandboxedFileOpError::Conflict(
                "Target filename already exists".into(),
            ));
        }
    } else if fs::symlink_metadata(&dst).is_ok() {
        return Err(SandboxedFileOpError::Conflict(
            "Target filename already exists".into(),
        ));
    }
    fs::rename(&src_canon, &dst)
        .map_err(|e| SandboxedFileOpError::Internal(format!("Rename failed: {e}")))?;
    let new_rel = match norm_rel.rsplit_once('/') {
        Some((dir_part, _)) => format!("{dir_part}/{valid_new}"),
        None => valid_new.clone(),
    };
    Ok((norm_rel, new_rel, valid_new))
}

#[cfg(windows)]
pub(crate) fn move_path_to_recycle_bin(target: &Path) -> Result<(), String> {
    use windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FO_DELETE, SHFILEOPSTRUCTW,
    };

    let clean = strip_win32_verbatim_prefix(target);
    let mut from_w: Vec<u16> = clean.to_string_lossy().encode_utf16().collect();
    from_w.push(0);
    from_w.push(0);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from_w.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        fAnyOperationsAborted: false.into(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 || op.fAnyOperationsAborted.as_bool() {
        return Err(format!("Recycle Bin move failed (code {rc})"));
    }
    Ok(())
}

pub(crate) fn delete_in_dir(
    root_dir: &Path,
    rel_path: &str,
) -> Result<String, SandboxedFileOpError> {
    let norm_rel =
        sanitize_sandboxed_rel_path(rel_path).map_err(SandboxedFileOpError::Forbidden)?;
    if norm_rel.is_empty() {
        return Err(SandboxedFileOpError::BadRequest(
            "Cannot delete root directory".into(),
        ));
    }
    let canon_root = fs::canonicalize(root_dir)
        .map_err(|e| SandboxedFileOpError::Internal(format!("Root canonicalize failed: {e}")))?;
    let target_canon = resolve_sandboxed_in_dir(root_dir, &norm_rel).map_err(map_resolve_err)?;
    if target_canon == canon_root {
        return Err(SandboxedFileOpError::Forbidden(
            "Cannot delete sandboxed root".into(),
        ));
    }
    move_path_to_recycle_bin(&target_canon).map_err(SandboxedFileOpError::Internal)?;
    Ok(norm_rel)
}

pub(crate) fn open_in_dir(
    root_dir: &Path,
    rel_path: &str,
) -> Result<String, SandboxedFileOpError> {
    let norm_rel =
        sanitize_sandboxed_rel_path(rel_path).map_err(SandboxedFileOpError::Forbidden)?;
    let target_canon = resolve_sandboxed_in_dir(root_dir, &norm_rel).map_err(map_resolve_err)?;
    if !target_canon.exists() {
        return Err(SandboxedFileOpError::NotFound("Target path does not exist".into()));
    }
    #[cfg(not(test))]
    {
        let clean = strip_win32_verbatim_prefix(&target_canon);
        let op = HSTRING::from("open");
        let file = HSTRING::from(clean.to_string_lossy().as_ref());
        let rc = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (rc.0 as isize) <= 32 {
            return Err(SandboxedFileOpError::Internal(
                "ShellExecuteW failed to open target".into(),
            ));
        }
    }
    Ok(norm_rel)
}

pub(super) fn create_sandboxed_pc_dir(
    root_name: &str,
    parent_rel: &str,
    folder_name: &str,
) -> Result<(String, String, String), SandboxedFileOpError> {
    let (norm_root, root_dir) =
        resolve_sandboxed_pc_root(root_name).map_err(SandboxedFileOpError::Forbidden)?;
    let (new_rel, valid_name) = mkdir_in_dir(&root_dir, parent_rel, folder_name)?;
    Ok((norm_root, new_rel, valid_name))
}

pub(super) fn rename_sandboxed_pc_entry(
    root_name: &str,
    rel_path: &str,
    new_name: &str,
) -> Result<(String, String, String, String), SandboxedFileOpError> {
    let (norm_root, root_dir) =
        resolve_sandboxed_pc_root(root_name).map_err(SandboxedFileOpError::Forbidden)?;
    let (old_rel, new_rel, valid_new) = rename_in_dir(&root_dir, rel_path, new_name)?;
    Ok((norm_root, old_rel, new_rel, valid_new))
}

pub(super) fn delete_sandboxed_pc_entry(
    root_name: &str,
    rel_path: &str,
) -> Result<(String, String), SandboxedFileOpError> {
    let (norm_root, root_dir) =
        resolve_sandboxed_pc_root(root_name).map_err(SandboxedFileOpError::Forbidden)?;
    let norm_rel = delete_in_dir(&root_dir, rel_path)?;
    Ok((norm_root, norm_rel))
}

fn collect_zip_entries_in_dir(
    base_canon: &Path,
    path: &Path,
    prefix: &str,
    out: &mut Vec<(String, Vec<u8>)>,
    total_bytes: &mut u64,
) -> Result<(), SandboxedFileOpError> {
    const MAX_ZIP_INPUT_BYTES: u64 = 64 * 1024 * 1024;
    const MAX_ZIP_FILES: usize = 128;
    if out.len() >= MAX_ZIP_FILES {
        return Ok(());
    }
    let meta = fs::symlink_metadata(path)
        .map_err(|e| SandboxedFileOpError::NotFound(format!("Stat failed: {e}")))?;
    if meta.file_type().is_symlink() {
        return Err(SandboxedFileOpError::Forbidden(
            "Symlink inside zip source rejected".into(),
        ));
    }
    if meta.is_file() {
        let len = meta.len();
        if *total_bytes + len > MAX_ZIP_INPUT_BYTES {
            return Err(SandboxedFileOpError::BadRequest(
                "Selected files exceed 64 MB batch ZIP limit".into(),
            ));
        }
        let bytes = fs::read(path)
            .map_err(|e| SandboxedFileOpError::Internal(format!("Read failed: {e}")))?;
        *total_bytes += bytes.len() as u64;
        let name = if prefix.is_empty() {
            path.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file.bin")
                .to_string()
        } else {
            prefix.to_string()
        };
        out.push((name, bytes));
    } else if meta.is_dir() {
        let rd = fs::read_dir(path)
            .map_err(|e| SandboxedFileOpError::Internal(format!("Read dir failed: {e}")))?;
        for item in rd.flatten() {
            if out.len() >= MAX_ZIP_FILES {
                break;
            }
            let child = item.path();
            let canon_child = fs::canonicalize(&child)
                .map_err(|e| SandboxedFileOpError::Internal(format!("Canonicalize failed: {e}")))?;
            if !canon_child.starts_with(base_canon) {
                return Err(SandboxedFileOpError::Forbidden(
                    "Path escapes sandboxed root".into(),
                ));
            }
            let cname = item.file_name().to_string_lossy().into_owned();
            let next_prefix = if prefix.is_empty() {
                cname
            } else {
                format!("{prefix}/{cname}")
            };
            collect_zip_entries_in_dir(base_canon, &canon_child, &next_prefix, out, total_bytes)?;
        }
    }
    Ok(())
}

pub(crate) fn zip_in_dir(
    root_dir: &Path,
    rel_paths: &[String],
) -> Result<(String, u64), SandboxedFileOpError> {
    if rel_paths.is_empty() {
        return Err(SandboxedFileOpError::BadRequest(
            "No paths provided for ZIP".into(),
        ));
    }
    let canon_root = fs::canonicalize(root_dir)
        .map_err(|e| SandboxedFileOpError::Internal(format!("Root canonicalize failed: {e}")))?;
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total_bytes = 0u64;
    let mut first_parent_rel: Option<String> = None;

    for raw in rel_paths.iter().take(64) {
        let norm_rel = sanitize_sandboxed_rel_path(raw).map_err(SandboxedFileOpError::Forbidden)?;
        if norm_rel.is_empty() {
            return Err(SandboxedFileOpError::BadRequest(
                "Cannot ZIP root directory".into(),
            ));
        }
        let target_canon = resolve_sandboxed_in_dir(root_dir, &norm_rel).map_err(map_resolve_err)?;
        if target_canon == canon_root {
            return Err(SandboxedFileOpError::Forbidden(
                "Cannot ZIP sandboxed root".into(),
            ));
        }
        if first_parent_rel.is_none() {
            let p = norm_rel
                .rsplit_once('/')
                .map(|(dir, _)| dir.to_string())
                .unwrap_or_default();
            first_parent_rel = Some(p);
        }
        let top_name = target_canon
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("item")
            .to_string();
        collect_zip_entries_in_dir(
            &canon_root,
            &target_canon,
            &top_name,
            &mut entries,
            &mut total_bytes,
        )?;
    }

    if entries.is_empty() {
        return Err(SandboxedFileOpError::BadRequest(
            "Selected items contain no files to ZIP".into(),
        ));
    }
    let refs: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    let zip_bytes = crate::widgets::transform_studio::build_zip_from_entries(&refs)
        .map_err(SandboxedFileOpError::Internal)?;

    let parent_rel = first_parent_rel.unwrap_or_default();
    let dest_dir = if parent_rel.is_empty() {
        canon_root.clone()
    } else {
        resolve_sandboxed_in_dir(root_dir, &parent_rel).map_err(map_resolve_err)?
    };
    let ts = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut candidate_name = format!("Nens_Batch_{ts}.zip");
    let mut dst_path = dest_dir.join(&candidate_name);
    let mut counter = 2usize;
    while dst_path.exists() {
        candidate_name = format!("Nens_Batch_{ts}_{counter}.zip");
        dst_path = dest_dir.join(&candidate_name);
        counter += 1;
    }
    fs::write(&dst_path, &zip_bytes)
        .map_err(|e| SandboxedFileOpError::Internal(format!("Write ZIP failed: {e}")))?;
    let zip_rel = if parent_rel.is_empty() {
        candidate_name
    } else {
        format!("{parent_rel}/{candidate_name}")
    };
    Ok((zip_rel, zip_bytes.len() as u64))
}

pub(super) fn zip_sandboxed_pc_entries(
    root_name: &str,
    rel_paths: &[String],
) -> Result<(String, String, u64), SandboxedFileOpError> {
    let (norm_root, root_dir) =
        resolve_sandboxed_pc_root(root_name).map_err(SandboxedFileOpError::Forbidden)?;
    let (zip_rel, size) = zip_in_dir(&root_dir, rel_paths)?;
    Ok((norm_root, zip_rel, size))
}

pub(super) fn open_sandboxed_pc_entry(
    root_name: &str,
    rel_path: &str,
) -> Result<(String, String), SandboxedFileOpError> {
    let (norm_root, root_dir) =
        resolve_sandboxed_pc_root(root_name).map_err(SandboxedFileOpError::Forbidden)?;
    let norm_rel = open_in_dir(&root_dir, rel_path)?;
    Ok((norm_root, norm_rel))
}

pub(super) fn list_sandboxed_pc_dir(
    root_name: &str,
    rel_path: &str,
) -> Result<(String, String, Vec<SandboxedFileEntry>), SandboxedFileOpError> {
    let (norm_root, _) = resolve_sandboxed_pc_root(root_name).map_err(|e| {
        if e.contains("Invalid root") {
            SandboxedFileOpError::Forbidden(e)
        } else {
            SandboxedFileOpError::NotFound(e)
        }
    })?;
    let safe_rel = sanitize_sandboxed_rel_path(rel_path).map_err(SandboxedFileOpError::Forbidden)?;
    let dir_path = resolve_sandboxed_pc_path(&norm_root, &safe_rel).map_err(|e| {
        if e.contains("Access denied") || e.contains("restricted") || e.contains("escapes") || e.contains("traversal") || e.contains("Symlink") || e.contains("symlink") {
            SandboxedFileOpError::Forbidden(e)
        } else {
            SandboxedFileOpError::NotFound(e)
        }
    })?;
    if !dir_path.is_dir() {
        return Err(SandboxedFileOpError::BadRequest(
            "Requested path is not a directory".into(),
        ));
    }
    let mut entries = Vec::new();
    let rd = fs::read_dir(&dir_path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            SandboxedFileOpError::Forbidden(format!("Access denied: {e}"))
        } else {
            SandboxedFileOpError::Internal(format!("Cannot read directory: {e}"))
        }
    })?;
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("desktop.ini")
            || name.eq_ignore_ascii_case("thumbs.db")
            || is_restricted_system_folder(&name)
        {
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

fn read_up_to_full<R: Read>(reader: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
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
    let Ok(f) = File::open(file_path) else {
        let _ = write_json_response(stream, 403, r#"{"ok":false,"error":"cannot open file"}"#);
        return;
    };
    let fname = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download.bin")
        .replace('"', "");
    let total = meta.len();
    const STREAM_CHUNK_SIZE: usize = 64 * 1024;
    let hdr = if chunked_enc_key.is_some() {
        let enc_total = compute_chunked_aes_gcm_encoded_len(total, STREAM_CHUNK_SIZE);
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {enc_total}\r\nX-Nens-Stream-Enc: {STREAM_ENC_HEADER_VALUE}\r\nX-Nens-Unencrypted-Size: {total}\r\nContent-Disposition: attachment; filename=\"{fname}\"\r\nConnection: close\r\n\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {total}\r\nContent-Disposition: attachment; filename=\"{fname}\"\r\nConnection: close\r\n\r\n"
        )
    };
    if stream.write_all(hdr.as_bytes()).is_err() {
        return;
    }
    let mut limited = f.take(total);
    let mut buf = [0u8; STREAM_CHUNK_SIZE];
    loop {
        match read_up_to_full(&mut limited, &mut buf) {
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

// =================================================================================================
// Resumable 4 MB Chunked Upload Staging & Assembly (POST /upload/chunk & POST /upload/complete)
// =================================================================================================

pub(super) fn sanitize_upload_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.len() < 4
        || trimmed.len() > 64
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("invalid upload_id".into());
    }
    Ok(trimmed.to_string())
}

fn chunk_staging_dir(receive_dir: &Path, upload_id: &str) -> PathBuf {
    receive_dir.join(".nens_chunks").join(upload_id)
}

fn chunk_part_path(stage_dir: &Path, chunk_index: usize) -> PathBuf {
    stage_dir.join(format!("part_{chunk_index:06}"))
}

pub(super) fn cleanup_stale_chunk_dirs(receive_dir: &Path) {
    let root = receive_dir.join(".nens_chunks");
    let Ok(rd) = fs::read_dir(&root) else {
        return;
    };
    let cutoff = Duration::from_secs(24 * 3600);
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Ok(meta) = entry.metadata() {
                if let Ok(modified) = meta.modified() {
                    if modified.elapsed().unwrap_or_default() > cutoff {
                        let _ = fs::remove_dir_all(&p);
                    }
                }
            }
        }
    }
}

pub(super) fn store_upload_chunk(
    receive_dir: &Path,
    upload_id: &str,
    chunk_index: usize,
    total_chunks: usize,
    expected_sha256: Option<&str>,
    data: &[u8],
) -> Result<String, String> {
    if total_chunks == 0 || total_chunks > 4096 {
        return Err("invalid total_chunks".into());
    }
    if chunk_index >= total_chunks {
        return Err("chunk_index out of range".into());
    }
    let clean_id = sanitize_upload_id(upload_id)?;
    let actual_sha = sha256_hex(data);
    if let Some(exp) = expected_sha256.map(str::trim).filter(|s| !s.is_empty()) {
        if !actual_sha.eq_ignore_ascii_case(exp) {
            return Err("chunk_sha256_mismatch".into());
        }
    }
    let stage_dir = chunk_staging_dir(receive_dir, &clean_id);
    fs::create_dir_all(&stage_dir).map_err(|e| format!("create chunk dir failed: {e}"))?;
    let part_path = chunk_part_path(&stage_dir, chunk_index);
    let tmp_path = stage_dir.join(format!("part_{chunk_index:06}.tmp"));
    {
        let mut f = File::create(&tmp_path).map_err(|e| format!("create chunk tmp failed: {e}"))?;
        f.write_all(data)
            .map_err(|e| format!("write chunk failed: {e}"))?;
        f.flush().map_err(|e| format!("flush chunk failed: {e}"))?;
    }
    if part_path.exists() {
        let _ = fs::remove_file(&part_path);
    }
    fs::rename(&tmp_path, &part_path).map_err(|e| format!("commit chunk failed: {e}"))?;
    Ok(actual_sha)
}

pub(super) fn assemble_upload_chunks(
    receive_dir: &Path,
    upload_id: &str,
    total_chunks: usize,
    clean_name: &str,
    expected_file_sha256: Option<&str>,
) -> Result<(PathBuf, u64, String), Vec<usize>> {
    if total_chunks == 0 || total_chunks > 4096 {
        return Err(Vec::new());
    }
    let Ok(clean_id) = sanitize_upload_id(upload_id) else {
        return Err(Vec::new());
    };
    let stage_dir = chunk_staging_dir(receive_dir, &clean_id);
    let mut missing = Vec::new();
    for idx in 0..total_chunks {
        if !chunk_part_path(&stage_dir, idx).is_file() {
            missing.push(idx);
        }
    }
    if !missing.is_empty() {
        return Err(missing);
    }

    let _ = fs::create_dir_all(receive_dir);
    let tmp_out = stage_dir.join("assembled.tmp");
    let Ok(out_file) = File::create(&tmp_out) else {
        return Err(Vec::new());
    };
    let mut writer = BufWriter::with_capacity(65_536, out_file);
    let mut hasher = StreamingSha256::new();
    let mut total_written = 0u64;
    let mut buf = [0u8; 65_536];

    for idx in 0..total_chunks {
        let p = chunk_part_path(&stage_dir, idx);
        let Ok(mut f) = File::open(&p) else {
            let _ = fs::remove_file(&tmp_out);
            return Err(vec![idx]);
        };
        loop {
            match f.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if writer.write_all(&buf[..n]).is_err() {
                        let _ = fs::remove_file(&tmp_out);
                        return Err(Vec::new());
                    }
                    hasher.update(&buf[..n]);
                    total_written += n as u64;
                }
                Err(_) => {
                    let _ = fs::remove_file(&tmp_out);
                    return Err(vec![idx]);
                }
            }
        }
    }
    if writer.flush().is_err() {
        let _ = fs::remove_file(&tmp_out);
        return Err(Vec::new());
    }
    drop(writer);

    let actual_sha = hasher.finalize_hex();
    if let Some(exp) = expected_file_sha256.map(str::trim).filter(|s| !s.is_empty()) {
        if !actual_sha.eq_ignore_ascii_case(exp) {
            let _ = fs::remove_file(&tmp_out);
            return Err(vec![usize::MAX]);
        }
    }

    let dst_path = unique_receive_path(receive_dir, clean_name);
    if fs::rename(&tmp_out, &dst_path).is_err() {
        if fs::copy(&tmp_out, &dst_path).is_err() {
            let _ = fs::remove_file(&tmp_out);
            return Err(Vec::new());
        }
        let _ = fs::remove_file(&tmp_out);
    }
    let _ = fs::remove_dir_all(&stage_dir);
    Ok((dst_path, total_written, actual_sha))
}

