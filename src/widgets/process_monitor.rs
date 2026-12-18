//! Lightweight passive monitor for `agy` (Antigravity CLI) and `cargo` / `rustc` build processes.
//! Uses `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` on the 1s timer (~0.15ms, zero cost when disabled).

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackedProcKind {
    Agy,
    CargoBuild,
}

impl TrackedProcKind {
    pub fn label(self) -> &'static str {
        match self {
            TrackedProcKind::Agy => "agy",
            TrackedProcKind::CargoBuild => "cargo build",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProcessMonitorState {
    pub active: Option<(TrackedProcKind, u64)>, // (kind, started_tick_ms)
    pub finished_banner: Option<(TrackedProcKind, u64, u64)>, // (kind, elapsed_secs, expires_tick_ms)
    missing_ticks: u8,
}

impl ProcessMonitorState {
    pub fn new() -> Self {
        Self {
            active: None,
            finished_banner: None,
            missing_ticks: 0,
        }
    }

    /// Polls running processes once; returns `(changed, just_finished_kind)`.
    pub fn poll(&mut self, enabled: bool, now_ms: u64) -> (bool, Option<TrackedProcKind>) {
        if !enabled {
            let had = self.active.is_some() || self.finished_banner.is_some();
            self.active = None;
            self.finished_banner = None;
            self.missing_ticks = 0;
            return (had, None);
        }

        let mut changed = false;
        let mut finished_kind = None;

        if let Some((_, _, exp)) = self.finished_banner {
            if now_ms >= exp {
                self.finished_banner = None;
                changed = true;
            }
        }

        let detected = scan_tracked_processes();
        match (self.active, detected) {
            (None, Some(kind)) => {
                self.active = Some((kind, now_ms));
                self.missing_ticks = 0;
                self.finished_banner = None;
                changed = true;
                crate::logger::event(&format!("[proc] detected active {} process", kind.label()));
            }
            (Some((cur_k, started)), Some(new_k)) => {
                self.missing_ticks = 0;
                if cur_k != new_k && cur_k == TrackedProcKind::CargoBuild && new_k == TrackedProcKind::Agy {
                    self.active = Some((new_k, started));
                    changed = true;
                }
            }
            (Some((cur_k, started)), None) => {
                // Debounce 2 polls (~2s) so chained cargo -> rustc steps don't prematurely complete
                self.missing_ticks = self.missing_ticks.saturating_add(1);
                if self.missing_ticks >= 2 {
                    let elapsed = now_ms.saturating_sub(started) / 1000;
                    self.active = None;
                    self.missing_ticks = 0;
                    self.finished_banner = Some((cur_k, elapsed.max(1), now_ms + 4500));
                    finished_kind = Some(cur_k);
                    changed = true;
                    crate::logger::event(&format!(
                        "[proc] {} finished after {}s",
                        cur_k.label(),
                        elapsed.max(1)
                    ));
                }
            }
            (None, None) => {}
        }

        (changed, finished_kind)
    }
}

/// Live summary of active dev tools & optional local status note for Coding Agents & Dev Status widget.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DevAgentStatusSnapshot {
    pub agy_running: bool,
    pub cargo_running: bool,
    pub active_tool: Option<TrackedProcKind>,
    pub active_elapsed_secs: u64,
    pub session_elapsed_secs: u64,
    pub custom_note: String,
}

/// Scans running processes once to report `(agy_running, cargo_or_rustc_running)`.
pub fn scan_dev_tool_flags() -> (bool, bool) {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return (false, false);
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut agy = false;
        let mut cargo = false;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
                match classify_process_exe(&name) {
                    Some(TrackedProcKind::Agy) => agy = true,
                    Some(TrackedProcKind::CargoBuild) => cargo = true,
                    None => {}
                }
                if agy && cargo {
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        (agy, cargo)
    }
}

/// Resolves display note from config note or an optional local status text file.
pub fn resolve_dev_status_note(custom_note: &str, status_file_path: &str) -> String {
    let trimmed_file = status_file_path.trim();
    if !trimmed_file.is_empty() {
        if let Ok(raw) = std::fs::read_to_string(trimmed_file) {
            if let Some(first_line) = raw.lines().map(str::trim).find(|l| !l.is_empty()) {
                let clipped: String = first_line.chars().take(72).collect();
                return clipped;
            }
        }
    }
    custom_note.trim().chars().take(72).collect()
}

pub fn classify_process_exe(exe_lower: &str) -> Option<TrackedProcKind> {
    match exe_lower {
        "agy.exe" | "antigravity.exe" => Some(TrackedProcKind::Agy),
        "cargo.exe" | "rustc.exe" => Some(TrackedProcKind::CargoBuild),
        _ => None,
    }
}

fn scan_tracked_processes() -> Option<TrackedProcKind> {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return None;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found: Option<TrackedProcKind> = None;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
                if let Some(kind) = classify_process_exe(&name) {
                    if kind == TrackedProcKind::Agy {
                        found = Some(TrackedProcKind::Agy);
                        break;
                    }
                    found = Some(kind);
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_agy_and_cargo_executables() {
        assert_eq!(classify_process_exe("agy.exe"), Some(TrackedProcKind::Agy));
        assert_eq!(classify_process_exe("cargo.exe"), Some(TrackedProcKind::CargoBuild));
        assert_eq!(classify_process_exe("rustc.exe"), Some(TrackedProcKind::CargoBuild));
        assert_eq!(classify_process_exe("notepad.exe"), None);
    }
}
