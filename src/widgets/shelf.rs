//! Lightweight Drag-and-Drop File Shelf that stores file paths and metadata only.
//! Zero file contents are copied or buffered into RAM.
//! Includes an optional background `ReadDirectoryChangesW` Downloads watcher for auto-shelfing.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED,
    FILE_ACTION_RENAMED_NEW_NAME, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
    FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL};

use crate::config::shelf_file_path;

pub const WM_APP_DOWNLOADS_SHELF_ADDED: u32 = 0x8000 + 81;
pub type DownloadsShelfMailbox = Arc<Mutex<Vec<PathBuf>>>;

const IGNORED_PARTIAL_EXTENSIONS: &[&str] = &[
    "crdownload",
    "tmp",
    "part",
    "opdownload",
    "download",
    "partial",
];

const IGNORED_SYSTEM_FILENAMES: &[&str] = &["desktop.ini", "thumbs.db", ".ds_store"];

pub fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub struct ShelfEntry {
    pub path: PathBuf,
    pub name: String,
    pub ext: String,
    pub size_bytes: u64,
    pub is_dir: bool,
    pub exists: bool,
    pub added_epoch_secs: u64,
    pub pinned: bool,
    pub from_downloads: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum StoredShelfRecord {
    V2 {
        path: PathBuf,
        #[serde(default)]
        added_epoch_secs: u64,
        #[serde(default)]
        pinned: bool,
        #[serde(default)]
        from_downloads: bool,
    },
    Legacy(PathBuf),
}

impl ShelfEntry {
    pub fn from_path(path: PathBuf) -> Self {
        Self::from_path_with_meta(path, current_epoch_secs(), false)
    }

    pub fn from_download_path(path: PathBuf) -> Self {
        Self::from_download_with_meta(path, current_epoch_secs(), false)
    }

    pub fn from_path_with_meta(path: PathBuf, added_epoch_secs: u64, pinned: bool) -> Self {
        Self::build_entry(path, added_epoch_secs, pinned, false)
    }

    pub fn from_download_with_meta(path: PathBuf, added_epoch_secs: u64, pinned: bool) -> Self {
        Self::build_entry(path, added_epoch_secs, pinned, true)
    }

    fn build_entry(path: PathBuf, added_epoch_secs: u64, pinned: bool, from_downloads: bool) -> Self {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| path.display().to_string());
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_default();

        let (size_bytes, is_dir, exists) = match fs::symlink_metadata(&path) {
            Ok(meta) => (meta.len(), meta.is_dir(), true),
            Err(_) => (0, false, false),
        };

        Self {
            path,
            name,
            ext,
            size_bytes,
            is_dir,
            exists,
            added_epoch_secs: if added_epoch_secs == 0 {
                current_epoch_secs()
            } else {
                added_epoch_secs
            },
            pinned,
            from_downloads,
        }
    }

    pub fn formatted_size(&self) -> String {
        if !self.exists {
            return "Missing".into();
        }
        if self.is_dir {
            return "Folder".into();
        }
        let b = self.size_bytes as f64;
        if b < 1024.0 {
            format!("{} B", self.size_bytes)
        } else if b < 1024.0 * 1024.0 {
            format!("{:.1} KB", b / 1024.0)
        } else if b < 1024.0 * 1024.0 * 1024.0 {
            format!("{:.1} MB", b / (1024.0 * 1024.0))
        } else {
            format!("{:.2} GB", b / (1024.0 * 1024.0 * 1024.0))
        }
    }
}

pub struct ShelfStore {
    pub items: Vec<ShelfEntry>,
}

impl ShelfStore {
    pub fn load() -> Self {
        let records: Vec<StoredShelfRecord> = fs::read_to_string(shelf_file_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let now = current_epoch_secs();
        let items: Vec<ShelfEntry> = records
            .into_iter()
            .map(|rec| match rec {
                StoredShelfRecord::V2 {
                    path,
                    added_epoch_secs,
                    pinned,
                    from_downloads,
                } => ShelfEntry::build_entry(
                    path,
                    if added_epoch_secs == 0 {
                        now
                    } else {
                        added_epoch_secs
                    },
                    pinned,
                    from_downloads,
                ),
                StoredShelfRecord::Legacy(path) => ShelfEntry::from_path_with_meta(path, now, false),
            })
            .collect();
        crate::logger::info(&format!("[shelf] loaded {} shelf reference(s)", items.len()));
        Self { items }
    }

    pub fn save(&self) {
        let records: Vec<StoredShelfRecord> = self
            .items
            .iter()
            .map(|e| StoredShelfRecord::V2 {
                path: e.path.clone(),
                added_epoch_secs: e.added_epoch_secs,
                pinned: e.pinned,
                from_downloads: e.from_downloads,
            })
            .collect();
        if let Ok(json) = serde_json::to_string_pretty(&records) {
            if let Err(e) = fs::write(shelf_file_path(), json) {
                crate::logger::error(&format!("[shelf] failed to save shelf.json: {e}"));
            }
        }
    }

    /// Toggles pin state for an item, keeps pinned entries grouped cleanly, and persists.
    pub fn toggle_pin(&mut self, index: usize) -> Option<bool> {
        let item = self.items.get_mut(index)?;
        item.pinned = !item.pinned;
        let new_state = item.pinned;
        let path_str = item.path.display().to_string();
        self.items.sort_by_key(|e| !e.pinned);
        crate::logger::event(&format!(
            "[shelf] {} item: {}",
            if new_state { "pinned" } else { "unpinned" },
            path_str
        ));
        self.save();
        Some(new_state)
    }

    /// Removes temporary unpinned items older than `max_age_mins`, preserving all pinned items.
    pub fn prune_expired_in_memory(&mut self, max_age_mins: u32, now_epoch_secs: u64) -> usize {
        if max_age_mins == 0 {
            return 0;
        }
        let ttl_secs = (max_age_mins as u64).saturating_mul(60);
        let before = self.items.len();
        self.items.retain(|item| {
            item.pinned
                || now_epoch_secs.saturating_sub(item.added_epoch_secs) < ttl_secs
        });
        before.saturating_sub(self.items.len())
    }

    pub fn prune_expired(&mut self, max_age_mins: u32, now_epoch_secs: u64) -> usize {
        let removed = self.prune_expired_in_memory(max_age_mins, now_epoch_secs);
        if removed > 0 {
            crate::logger::event(&format!(
                "[shelf] auto-cleaned {removed} expired temporary item(s) (ttl={}m)",
                max_age_mins
            ));
            self.save();
        }
        removed
    }

    /// Removes auto-shelfed Downloads items older than `max_age_mins`, preserving pinned items
    /// and user-dropped non-download Shelf entries.
    pub fn prune_expired_downloads_in_memory(
        &mut self,
        max_age_mins: u32,
        now_epoch_secs: u64,
    ) -> usize {
        if max_age_mins == 0 {
            return 0;
        }
        let ttl_secs = (max_age_mins as u64).saturating_mul(60);
        let before = self.items.len();
        self.items.retain(|item| {
            !item.from_downloads
                || item.pinned
                || now_epoch_secs.saturating_sub(item.added_epoch_secs) < ttl_secs
        });
        before.saturating_sub(self.items.len())
    }

    pub fn prune_expired_downloads(&mut self, max_age_mins: u32, now_epoch_secs: u64) -> usize {
        let removed = self.prune_expired_downloads_in_memory(max_age_mins, now_epoch_secs);
        if removed > 0 {
            crate::logger::event(&format!(
                "[shelf] auto-pruned {removed} expired Downloads item(s) (ttl={}m)",
                max_age_mins
            ));
            self.save();
        }
        removed
    }

    /// Adds referenced paths without reading file payloads into RAM. Returns count added.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>) -> usize {
        self.add_paths_inner(paths, false)
    }

    /// Adds completed Downloads paths tagged with `from_downloads = true` for independent TTL pruning.
    pub fn add_download_paths(&mut self, paths: Vec<PathBuf>) -> usize {
        self.add_paths_inner(paths, true)
    }

    fn add_paths_inner(&mut self, paths: Vec<PathBuf>, from_downloads: bool) -> usize {
        let mut added = 0;
        for path in paths {
            let norm = path.to_string_lossy().to_ascii_lowercase();
            let already = self
                .items
                .iter()
                .any(|e| e.path.to_string_lossy().to_ascii_lowercase() == norm);
            if !already {
                let entry = if from_downloads {
                    ShelfEntry::from_download_path(path)
                } else {
                    ShelfEntry::from_path(path)
                };
                self.items.insert(0, entry);
                added += 1;
            }
        }
        if added > 0 {
            crate::logger::event(&format!(
                "[shelf] added {added} {} reference(s) (total={})",
                if from_downloads { "download" } else { "file" },
                self.items.len()
            ));
            self.save();
        }
        added
    }

    pub fn remove_at(&mut self, index: usize) {
        if index < self.items.len() {
            let removed = self.items.remove(index);
            crate::logger::event(&format!(
                "[shelf] removed shelf item: {}",
                removed.path.display()
            ));
            self.save();
        }
    }

    pub fn clear(&mut self) {
        let count = self.items.len();
        self.items.clear();
        self.items.shrink_to_fit();
        crate::logger::event(&format!("[shelf] cleared shelf ({count} item(s))"));
        self.save();
    }

    #[allow(dead_code)]
    pub fn open_item(&self, index: usize) {
        if let Some(item) = self.items.get(index) {
            crate::logger::event(&format!("[shelf] shell open: {}", item.path.display()));
            shell_open(&item.path);
        }
    }

    #[allow(dead_code)]
    pub fn reveal_in_explorer(&self, index: usize) {
        if let Some(item) = self.items.get(index) {
            reveal_path_in_explorer(&item.path);
        }
    }
}

pub fn reveal_path_in_explorer(path: &Path) {
    crate::logger::event(&format!(
        "[shelf] reveal in Explorer: {}",
        path.display()
    ));
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = "explorer.exe\0".encode_utf16().collect();
    let arg_str = format!("/select,\"{}\"\0", path.display());
    let args: Vec<u16> = arg_str.encode_utf16().collect();
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(args.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn shell_open(path: &Path) {
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = format!("{}\0", path.display()).encode_utf16().collect();
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Returns `%USERPROFILE%\Downloads` when available.
pub fn default_downloads_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Downloads"))
}

fn normalize_win_path_lower(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped.trim_end_matches('\\').to_ascii_lowercase()
}

/// Returns `true` for partial/temp browser download extensions and system metadata files.
pub fn is_ignored_partial_download(path: &Path) -> bool {
    let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    let lower_name = fname.trim().to_ascii_lowercase();
    if lower_name.is_empty()
        || lower_name.starts_with('.')
        || lower_name.starts_with("~$")
        || IGNORED_SYSTEM_FILENAMES.contains(&lower_name.as_str())
    {
        return true;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if IGNORED_PARTIAL_EXTENSIONS.contains(&ext.as_str()) {
        return true;
    }
    IGNORED_PARTIAL_EXTENSIONS
        .iter()
        .any(|p| lower_name.ends_with(&format!(".{p}")))
}

/// Returns `true` when `path` resides inside `received_dir` (`MyNotch\Received`)
/// or when a file with the same filename already exists inside `received_dir`.
pub fn is_duplicate_in_received_dir(path: &Path, received_dir: &Path) -> bool {
    let norm_path = normalize_win_path_lower(path);
    let norm_recv = normalize_win_path_lower(received_dir);
    if !norm_recv.is_empty()
        && (norm_path == norm_recv || norm_path.starts_with(&format!("{norm_recv}\\")))
    {
        return true;
    }
    if let Some(fname) = path.file_name() {
        let candidate = received_dir.join(fname);
        if candidate.is_file() {
            return true;
        }
    }
    false
}

/// Pure predicate deciding whether a changed path in `%USERPROFILE%\Downloads` should auto-shelf.
pub fn should_auto_shelf_download(path: &Path, received_dir: &Path) -> bool {
    !is_ignored_partial_download(path) && !is_duplicate_in_received_dir(path, received_dir)
}

/// Pure batch filter + case-insensitive deduplicator for candidate download paths.
pub fn collect_ready_download_paths(candidates: &[PathBuf], received_dir: &Path) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in candidates {
        if !should_auto_shelf_download(p, received_dir) {
            continue;
        }
        let key = normalize_win_path_lower(p);
        if seen.insert(key) {
            out.push(p.clone());
        }
    }
    out
}

/// Background Win32 `ReadDirectoryChangesW` watcher on `%USERPROFILE%\Downloads`.
pub struct DownloadsWatcher {
    enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    stop_event_raw: usize,
    handle: Option<JoinHandle<()>>,
}

impl DownloadsWatcher {
    pub fn start(
        hwnd: HWND,
        mailbox: DownloadsShelfMailbox,
        enabled: bool,
        received_dir: PathBuf,
    ) -> Self {
        let enabled_flag = Arc::new(AtomicBool::new(enabled));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_event = unsafe { CreateEventW(None, true, false, None) }.unwrap_or(HANDLE::default());
        let stop_event_raw = stop_event.0 as usize;
        let hwnd_raw = hwnd.0 as usize;
        let en_clone = Arc::clone(&enabled_flag);
        let st_clone = Arc::clone(&stop_flag);

        let handle = std::thread::Builder::new()
            .name("MyNotchDownloadsWatcher".into())
            .spawn(move || {
                run_downloads_watcher_loop(
                    hwnd_raw,
                    mailbox,
                    en_clone,
                    st_clone,
                    stop_event_raw,
                    received_dir,
                );
            })
            .ok();

        Self {
            enabled: enabled_flag,
            stop: stop_flag,
            stop_event_raw,
            handle,
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if self.stop_event_raw != 0 {
            unsafe {
                let _ = SetEvent(HANDLE(self.stop_event_raw as _));
            }
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        if self.stop_event_raw != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(self.stop_event_raw as _));
            }
            self.stop_event_raw = 0;
        }
    }
}

impl Drop for DownloadsWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

fn parse_notify_records(buf: &[u8], dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    let hdr_size = std::mem::size_of::<FILE_NOTIFY_INFORMATION>();
    while offset + hdr_size <= buf.len() {
        let info = unsafe { &*(buf.as_ptr().add(offset) as *const FILE_NOTIFY_INFORMATION) };
        let action = info.Action;
        let name_bytes = info.FileNameLength as usize;
        let name_start = offset + std::mem::offset_of!(FILE_NOTIFY_INFORMATION, FileName);
        if name_bytes > 0 && name_start + name_bytes <= buf.len() {
            let u16_len = name_bytes / 2;
            let name_slice = unsafe {
                std::slice::from_raw_parts(buf.as_ptr().add(name_start) as *const u16, u16_len)
            };
            let rel = String::from_utf16_lossy(name_slice);
            if matches!(
                action,
                FILE_ACTION_ADDED | FILE_ACTION_MODIFIED | FILE_ACTION_RENAMED_NEW_NAME
            ) {
                out.push(dir.join(rel));
            }
        }
        if info.NextEntryOffset == 0 {
            break;
        }
        let next = offset.saturating_add(info.NextEntryOffset as usize);
        if next <= offset {
            break;
        }
        offset = next;
    }
    out
}

fn run_downloads_watcher_loop(
    hwnd_raw: usize,
    mailbox: DownloadsShelfMailbox,
    enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    stop_event_raw: usize,
    received_dir: PathBuf,
) {
    let Some(downloads_dir) = default_downloads_dir() else {
        crate::logger::warn("[shelf] Downloads watcher disabled: USERPROFILE not set");
        return;
    };
    if !downloads_dir.is_dir() {
        crate::logger::warn(&format!(
            "[shelf] Downloads watcher skipped missing directory: {}",
            downloads_dir.display()
        ));
        return;
    }

    let dir_w: Vec<u16> = downloads_dir
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let dir_handle = unsafe {
        CreateFileW(
            PCWSTR(dir_w.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            None,
        )
    };
    let Ok(dir_handle) = dir_handle else {
        crate::logger::warn("[shelf] CreateFileW failed on Downloads directory");
        return;
    };
    let Ok(io_event) = (unsafe { CreateEventW(None, true, false, None) }) else {
        unsafe {
            let _ = CloseHandle(dir_handle);
        }
        return;
    };

    let stop_event = HANDLE(stop_event_raw as _);
    let mut buf = vec![0u8; 32 * 1024];
    let mut pending: HashMap<String, (PathBuf, Instant)> = HashMap::new();
    let mut emitted_recent: HashMap<String, (u64, Instant)> = HashMap::new();
    let settle_delay = Duration::from_millis(500);

    crate::logger::info(&format!(
        "[shelf] Downloads watcher active on {}",
        downloads_dir.display()
    ));

    while !stop.load(Ordering::Relaxed) {
        let mut overlapped = OVERLAPPED {
            hEvent: io_event,
            ..Default::default()
        };
        let mut bytes_returned: u32 = 0;
        let watch_ok = unsafe {
            ReadDirectoryChangesW(
                dir_handle,
                buf.as_mut_ptr() as *mut _,
                buf.len() as u32,
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
                    | FILE_NOTIFY_CHANGE_SIZE,
                Some(&mut bytes_returned),
                Some(&mut overlapped),
                None,
            )
        };
        if watch_ok.is_err() {
            break;
        }

        loop {
            let wait_ms = if pending.is_empty() { 60_000 } else { 200 };
            let handles = [io_event, stop_event];
            let wait_res = unsafe { WaitForMultipleObjects(&handles, false, wait_ms) };
            if stop.load(Ordering::Relaxed) || wait_res.0 == WAIT_OBJECT_0.0 + 1 {
                unsafe {
                    let _ = CancelIoEx(dir_handle, Some(&overlapped));
                }
                break;
            }

            if wait_res == WAIT_OBJECT_0 {
                let mut xfer: u32 = 0;
                let got = unsafe { GetOverlappedResult(dir_handle, &overlapped, &mut xfer, false) };
                if got.is_ok() && xfer > 0 {
                    let paths = parse_notify_records(&buf[..xfer as usize], &downloads_dir);
                    if enabled.load(Ordering::Relaxed) {
                        let ready_at = Instant::now() + settle_delay;
                        for p in paths {
                            let key = normalize_win_path_lower(&p);
                            pending.insert(key, (p, ready_at));
                        }
                    }
                }
                break;
            }

            // Timeout wake: flush settled candidates even while waiting for next directory event
            if enabled.load(Ordering::Relaxed) {
                flush_settled_downloads(
                    hwnd_raw,
                    &mailbox,
                    &received_dir,
                    &mut pending,
                    &mut emitted_recent,
                );
            } else {
                pending.clear();
            }
        }

        if stop.load(Ordering::Relaxed) {
            break;
        }

        if enabled.load(Ordering::Relaxed) {
            flush_settled_downloads(
                hwnd_raw,
                &mailbox,
                &received_dir,
                &mut pending,
                &mut emitted_recent,
            );
        } else {
            pending.clear();
        }
    }

    unsafe {
        let _ = CloseHandle(io_event);
        let _ = CloseHandle(dir_handle);
    }
}

fn flush_settled_downloads(
    hwnd_raw: usize,
    mailbox: &DownloadsShelfMailbox,
    received_dir: &Path,
    pending: &mut HashMap<String, (PathBuf, Instant)>,
    emitted_recent: &mut HashMap<String, (u64, Instant)>,
) {
    let now = Instant::now();
    emitted_recent.retain(|_, (_, ts)| now.duration_since(*ts) < Duration::from_secs(30));

    let ready_keys: Vec<String> = pending
        .iter()
        .filter_map(|(k, (_, deadline))| if now >= *deadline { Some(k.clone()) } else { None })
        .collect();

    let mut settled_candidates = Vec::new();
    let mut candidate_keys: HashMap<String, PathBuf> = HashMap::new();
    for key in ready_keys {
        if let Some((path, _)) = pending.remove(&key) {
            candidate_keys.insert(key, path.clone());
            settled_candidates.push(path);
        }
    }

    let mut ready_paths = Vec::new();
    for path in collect_ready_download_paths(&settled_candidates, received_dir) {
        let key = normalize_win_path_lower(&path);
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 {
            continue;
        }
        if OpenOptions::new().read(true).open(&path).is_err() {
            // Still locked by downloader; retry shortly
            pending.insert(key, (path, now + Duration::from_millis(500)));
            continue;
        }
        let sz = meta.len();
        if emitted_recent
            .get(&key)
            .is_some_and(|(prev_sz, _)| *prev_sz == sz)
        {
            continue;
        }
        emitted_recent.insert(key, (sz, now));
        ready_paths.push(path);
    }

    if !ready_paths.is_empty() {
        if let Ok(mut g) = mailbox.lock() {
            g.extend(ready_paths);
        }
        if hwnd_raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as _)),
                    WM_APP_DOWNLOADS_SHELF_ADDED,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

/// Enforces strict file-count and total-byte caps on a cache directory, removing
/// oldest files first (by modification time) until both caps are satisfied.
pub fn prune_cache_dir(dir: &Path, max_files: usize, max_bytes: u64) -> usize {
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    let mut entries: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() {
                return None;
            }
            let meta = e.metadata().ok()?;
            let mod_t = meta.modified().unwrap_or(UNIX_EPOCH);
            Some((mod_t, meta.len(), p))
        })
        .collect();
    if entries.is_empty() {
        return 0;
    }
    // Sort oldest first so eviction pops from front.
    entries.sort_by_key(|(t, _, _)| *t);
    let mut total_bytes: u64 = entries.iter().map(|(_, sz, _)| *sz).sum();
    let mut remaining = entries.len();
    let mut removed = 0usize;
    for (_, sz, path) in &entries {
        if remaining <= max_files && total_bytes <= max_bytes {
            break;
        }
        if fs::remove_file(path).is_ok() {
            remaining = remaining.saturating_sub(1);
            total_bytes = total_bytes.saturating_sub(*sz);
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_stores_references_without_copying_contents() {
        let mut store = ShelfStore { items: Vec::new() };
        let exe = std::env::current_exe().unwrap();
        let added = store.add_paths(vec![exe.clone(), exe.clone()]);
        assert_eq!(added, 1);
        assert_eq!(store.items.len(), 1);
        assert_eq!(store.items[0].path, exe);
    }

    #[test]
    fn shelf_auto_clean_preserves_pinned_and_prunes_expired() {
        let now = 1_700_000_000u64;
        let mut store = ShelfStore {
            items: vec![
                ShelfEntry::from_path_with_meta(PathBuf::from("C:\\tmp\\pinned_old.txt"), now - 7200, true),
                ShelfEntry::from_path_with_meta(PathBuf::from("C:\\tmp\\temp_old.txt"), now - 7200, false),
                ShelfEntry::from_path_with_meta(PathBuf::from("C:\\tmp\\temp_fresh.txt"), now - 300, false),
            ],
        };
        let removed = store.prune_expired_in_memory(60, now);
        assert_eq!(removed, 1);
        assert_eq!(store.items.len(), 2);
        assert!(store.items.iter().any(|e| e.name == "pinned_old.txt" && e.pinned));
        assert!(store.items.iter().any(|e| e.name == "temp_fresh.txt" && !e.pinned));
    }

    #[test]
    fn downloads_filter_ignores_partials_and_received_duplicates() {
        let recv = PathBuf::from(r"C:\Users\Demo\Downloads\MyNotch\Received");
        assert!(is_ignored_partial_download(Path::new(r"C:\Users\Demo\Downloads\file.crdownload")));
        assert!(is_ignored_partial_download(Path::new(r"C:\Users\Demo\Downloads\archive.tmp")));
        assert!(is_ignored_partial_download(Path::new(r"C:\Users\Demo\Downloads\video.part")));
        assert!(!is_ignored_partial_download(Path::new(r"C:\Users\Demo\Downloads\report.pdf")));

        assert!(!should_auto_shelf_download(
            Path::new(r"C:\Users\Demo\Downloads\MyNotch\Received\photo.png"),
            &recv
        ));
        assert!(!should_auto_shelf_download(
            Path::new(r"C:\Users\Demo\Downloads\setup.exe.crdownload"),
            &recv
        ));
        assert!(should_auto_shelf_download(
            Path::new(r"C:\Users\Demo\Downloads\invoice.pdf"),
            &recv
        ));
    }

    #[test]
    fn downloads_ttl_prunes_only_unpinned_downloads_after_ttl() {
        let now = 1_700_000_000u64;
        let mut store = ShelfStore {
            items: vec![
                ShelfEntry::from_download_with_meta(PathBuf::from(r"C:\Downloads\old_dl.zip"), now - 305, false),
                ShelfEntry::from_download_with_meta(PathBuf::from(r"C:\Downloads\pinned_dl.zip"), now - 900, true),
                ShelfEntry::from_download_with_meta(PathBuf::from(r"C:\Downloads\fresh_dl.zip"), now - 120, false),
                ShelfEntry::from_path_with_meta(PathBuf::from(r"C:\Desktop\manual_drop.txt"), now - 900, false),
            ],
        };
        let removed = store.prune_expired_downloads_in_memory(5, now);
        assert_eq!(removed, 1);
        assert_eq!(store.items.len(), 3);
        assert!(store.items.iter().any(|e| e.name == "pinned_dl.zip"));
        assert!(store.items.iter().any(|e| e.name == "fresh_dl.zip"));
        assert!(store.items.iter().any(|e| e.name == "manual_drop.txt"));
    }
}
