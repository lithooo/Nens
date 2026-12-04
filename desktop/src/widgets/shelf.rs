//! Lightweight Drag-and-Drop File Shelf that stores file paths and metadata only.
//! Zero file contents are copied or buffered into RAM.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::core::PCWSTR;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::config::shelf_file_path;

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
    },
    Legacy(PathBuf),
}

impl ShelfEntry {
    pub fn from_path(path: PathBuf) -> Self {
        Self::from_path_with_meta(path, current_epoch_secs(), false)
    }

    pub fn from_path_with_meta(path: PathBuf, added_epoch_secs: u64, pinned: bool) -> Self {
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
                } => ShelfEntry::from_path_with_meta(
                    path,
                    if added_epoch_secs == 0 {
                        now
                    } else {
                        added_epoch_secs
                    },
                    pinned,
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

    /// Adds referenced paths without reading file payloads into RAM. Returns count added.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>) -> usize {
        let mut added = 0;
        for path in paths {
            let norm = path.to_string_lossy().to_ascii_lowercase();
            let already = self
                .items
                .iter()
                .any(|e| e.path.to_string_lossy().to_ascii_lowercase() == norm);
            if !already {
                self.items.insert(0, ShelfEntry::from_path(path));
                added += 1;
            }
        }
        if added > 0 {
            crate::logger::event(&format!(
                "[shelf] added {added} file reference(s) (total={})",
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
        crate::logger::event(&format!("[shelf] cleared shelf ({count} item(s))"));
        self.save();
    }

    pub fn open_item(&self, index: usize) {
        if let Some(item) = self.items.get(index) {
            crate::logger::event(&format!("[shelf] shell open: {}", item.path.display()));
            shell_open(&item.path);
        }
    }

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
}
