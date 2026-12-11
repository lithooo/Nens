//! Non-blocking GitHub Releases auto-update checker & self-updater (`https://api.github.com/repos/lithooo/Nens/releases`).

use std::fs::{self, File};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use crate::logger;
use crate::widgets::gemini::winhttp_request;
use crate::widgets::phone_drop::clipboard_fingerprint_sha256;

pub const WM_APP_UPDATE_CHECK_DONE: u32 = 0x8000 + 65;
pub const WM_APP_UPDATE_PROGRESS: u32 = 0x8000 + 78;
pub const RUNNING_APP_VERSION: &str = "0.85.0";

#[derive(Debug, Clone)]
pub struct AvailableUpdate {
    pub version_tag: String,
    #[allow(dead_code)]
    pub title: String,
    pub html_url: String,
    pub download_url: String,
    pub checksum_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateInstallPhase {
    #[default]
    Idle,
    Downloading,
    Verifying,
    Extracting,
    Restarting,
    Failed,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateDownloadProgress {
    pub phase: UpdateInstallPhase,
    pub progress: f32,
    pub status: String,
}

pub type UpdateProgressSlot = Arc<Mutex<UpdateDownloadProgress>>;

#[derive(Debug, Clone)]
pub struct UpdateCheckResult {
    pub update: Option<AvailableUpdate>,
    pub error: Option<String>,
}

pub type UpdateMailbox = Arc<Mutex<Option<UpdateCheckResult>>>;

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

/// Parses `"v0.68.1-alpha"` -> `(major, minor, patch, is_prerelease)`.
pub fn parse_version_tuple(raw: &str) -> Option<(u32, u32, u32, bool)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return None;
    }
    let (core, is_pre) = match trimmed.split_once('-') {
        Some((c, pre)) => (c, !pre.trim().is_empty()),
        None => (trimmed, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.trim().parse::<u32>().ok()?;
    let minor = parts.next().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0);
    Some((major, minor, patch, is_pre))
}

pub fn is_newer_version(candidate_tag: &str, running_tag: &str) -> bool {
    let (Some(c), Some(r)) = (parse_version_tuple(candidate_tag), parse_version_tuple(running_tag)) else {
        return false;
    };
    let c_num = (c.0, c.1, c.2);
    let r_num = (r.0, r.1, r.2);
    if c_num != r_num {
        return c_num > r_num;
    }
    // Same numeric triple: stable release > prerelease
    !c.3 && r.3
}

pub fn parse_latest_newer_release(json_body: &str, running_version: &str) -> Option<AvailableUpdate> {
    let releases: Vec<GitHubRelease> = serde_json::from_str(json_body).ok()?;
    let mut best: Option<((u32, u32, u32, bool), AvailableUpdate)> = None;
    for rel in releases {
        if rel.draft || rel.tag_name.trim().is_empty() {
            continue;
        }
        if !is_newer_version(&rel.tag_name, running_version) {
            continue;
        }
        let Some(ver) = parse_version_tuple(&rel.tag_name) else {
            continue;
        };
        let win_asset = rel
            .assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
            .or_else(|| {
                rel.assets.iter().find(|a| {
                    let low = a.name.to_ascii_lowercase();
                    low.ends_with(".exe") && !low.contains("setup") && !low.contains("installer")
                })
            })
            .or_else(|| rel.assets.first());
        let asset_name_low = win_asset.map(|a| a.name.to_ascii_lowercase()).unwrap_or_default();
        let checksum_url = rel
            .assets
            .iter()
            .find(|a| {
                let low = a.name.to_ascii_lowercase();
                (!asset_name_low.is_empty() && low == format!("{asset_name_low}.sha256"))
                    || low.ends_with(".sha256")
                    || low == "checksums.txt"
                    || low == "sha256sums.txt"
            })
            .map(|a| a.browser_download_url.clone())
            .filter(|u| !u.trim().is_empty());
        let download_url = win_asset
            .map(|a| a.browser_download_url.clone())
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| rel.html_url.clone());
        let html_url = if rel.html_url.trim().is_empty() {
            "https://github.com/lithooo/Nens/releases".to_string()
        } else {
            rel.html_url.clone()
        };
        let upd = AvailableUpdate {
            version_tag: rel.tag_name.clone(),
            title: if rel.name.trim().is_empty() {
                rel.tag_name.clone()
            } else {
                rel.name.clone()
            },
            html_url,
            download_url,
            checksum_url,
        };
        let ver_rank = (ver.0, ver.1, ver.2, !ver.3);
        let replace = best
            .as_ref()
            .is_none_or(|(b_ver, _)| ver_rank > *b_ver);
        if replace {
            best = Some((ver_rank, upd));
        }
    }
    best.map(|(_, u)| u)
}

pub fn spawn_check_github_updates(hwnd: HWND, mailbox: UpdateMailbox, delay_ms: u64) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchUpdateCheck".into())
        .spawn(move || {
            if delay_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            let headers = "Accept: application/vnd.github+json\r\nUser-Agent: Nens-Desktop\r\n";
            let res = match winhttp_request(
                "GET",
                "api.github.com",
                "/repos/lithooo/Nens/releases",
                headers,
                &[],
            ) {
                Ok((code, body)) if (200..300).contains(&code) => {
                    let update = parse_latest_newer_release(&body, RUNNING_APP_VERSION);
                    if let Some(ref u) = update {
                        logger::event(&format!(
                            "[update] newer release available: {} ({})",
                            u.version_tag, u.download_url
                        ));
                    } else {
                        logger::info("[update] running latest version");
                    }
                    UpdateCheckResult { update, error: None }
                }
                Ok((code, _)) => UpdateCheckResult {
                    update: None,
                    error: Some(format!("GitHub API HTTP {code}")),
                },
                Err(e) => UpdateCheckResult {
                    update: None,
                    error: Some(e),
                },
            };
            if let Ok(mut g) = mailbox.lock() {
                *g = Some(res);
            }
            if hwnd_raw != 0 {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd_raw as _)),
                        WM_APP_UPDATE_CHECK_DONE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        })
        .ok();
}

pub fn split_https_url(url: &str) -> Option<(String, String)> {
    let rest = url.trim().strip_prefix("https://")?;
    let (host, path) = match rest.split_once('/') {
        Some((h, p)) => (h.trim(), format!("/{}", p.trim_start_matches('/'))),
        None => (rest.trim(), "/".to_string()),
    };
    if host.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    Some((host.to_string(), path))
}

pub fn parse_sha256_for_asset(text: &str, asset_name: &str) -> Option<String> {
    let want = asset_name.trim().to_ascii_lowercase();
    let is_hex64 = |tok: &str| tok.len() == 64 && tok.bytes().all(|b| b.is_ascii_hexdigit());
    let mut fallback: Option<String> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = line
            .split(|c: char| c.is_whitespace() || c == '*' || c == ':')
            .filter(|s| !s.is_empty())
            .collect();
        if let Some(hash_tok) = tokens.iter().copied().find(|t| is_hex64(t)) {
            let low_hash = hash_tok.to_ascii_lowercase();
            if tokens.iter().any(|t| t.to_ascii_lowercase() == want) {
                return Some(low_hash);
            }
            if fallback.is_none() {
                fallback = Some(low_hash);
            }
        }
    }
    fallback
}

pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("Read file for SHA-256 failed: {e}"))?;
    let digest = clipboard_fingerprint_sha256(&bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}

fn download_https_to_file(
    url: &str,
    dest: &Path,
    mut on_frac: impl FnMut(f32),
) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
        WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    let (host, path) = split_https_url(url).ok_or_else(|| "Invalid HTTPS update URL".to_string())?;
    unsafe {
        let h_session = crate::widgets::gemini::shared_winhttp_session()
            .ok_or_else(|| "WinHTTP session unavailable".to_string())?;
        let host_w: Vec<u16> = host.encode_utf16().chain(std::iter::once(0)).collect();
        let path_w: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let verb_w: Vec<u16> = "GET".encode_utf16().chain(std::iter::once(0)).collect();
        let hdrs_w: Vec<u16> = "User-Agent: Nens-Updater\r\n"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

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
        let _ = WinHttpSetOption(Some(h_req), WINHTTP_OPTION_REDIRECT_POLICY, Some(&policy_bytes));
        let _ = WinHttpSetTimeouts(h_req, 10_000, 15_000, 15_000, 120_000);

        let send_ok = WinHttpSendRequest(
            h_req,
            Some(&hdrs_w[..hdrs_w.len() - 1]),
            None,
            0,
            0,
            0,
        )
        .is_ok();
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
                Err(format!("Update download HTTP {status}"))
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
                let mut file = File::create(dest).map_err(|e| format!("Create update file failed: {e}"))?;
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
                        .map_err(|e| format!("Write update failed: {e}"))?;
                    written += read as u64;
                    if total_len > 0 {
                        on_frac((written as f32 / total_len as f32).clamp(0.0, 1.0));
                    }
                }
                if written < 64 * 1024 {
                    Err("Downloaded update file unexpectedly small".into())
                } else {
                    Ok(())
                }
            }
        } else {
            Err(format!("Download request failed for {host}"))
        };
        let _ = WinHttpCloseHandle(h_req);
        let _ = WinHttpCloseHandle(h_connect);
        res
    }
}

fn find_exe_recursive(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut fallback: Option<PathBuf> = None;
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_dir() {
            if let Some(found) = find_exe_recursive(&p) {
                return Some(found);
            }
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            let low = name.to_ascii_lowercase();
            if low == "nens.exe" || low == "my_notch.exe" {
                return Some(p);
            }
            if low.ends_with(".exe") && fallback.is_none() {
                fallback = Some(p);
            }
        }
    }
    fallback
}

pub fn spawn_download_and_apply_update(
    hwnd: HWND,
    update: AvailableUpdate,
    progress_slot: UpdateProgressSlot,
) {
    let hwnd_raw = hwnd.0 as usize;
    let notify = move |phase: UpdateInstallPhase, prog: f32, status: String| {
        if let Ok(mut g) = progress_slot.lock() {
            g.phase = phase;
            g.progress = prog.clamp(0.0, 1.0);
            g.status = status;
        }
        if hwnd_raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as _)),
                    WM_APP_UPDATE_PROGRESS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    };

    std::thread::Builder::new()
        .name("MyNotchSelfUpdater".into())
        .spawn(move || {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let update_dir = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("MyNotch")
                .join("Updates");
            let _ = fs::create_dir_all(&update_dir);

            let asset_name = update
                .download_url
                .rsplit('/')
                .next()
                .and_then(|s| s.split('?').next())
                .filter(|s| !s.is_empty())
                .unwrap_or("Nens-Update.zip")
                .to_string();
            let dl_path = update_dir.join(&asset_name);

            notify(UpdateInstallPhase::Downloading, 0.02, "Downloading 0%...".into());
            let mut last_pct_tick = std::time::Instant::now();
            if let Err(e) = download_https_to_file(&update.download_url, &dl_path, |frac| {
                if last_pct_tick.elapsed() >= std::time::Duration::from_millis(80) || frac >= 0.99 {
                    last_pct_tick = std::time::Instant::now();
                    let pct = (frac * 100.0).round() as u32;
                    notify(UpdateInstallPhase::Downloading, frac * 0.85, format!("Downloading {pct}%..."));
                }
            }) {
                logger::error(&format!("[update] download failed: {e}"));
                notify(UpdateInstallPhase::Failed, 0.0, format!("Download failed: {e}"));
                return;
            }

            if let Some(ref c_url) = update.checksum_url {
                notify(UpdateInstallPhase::Verifying, 0.88, "Verifying SHA-256...".into());
                if let Some((c_host, c_path)) = split_https_url(c_url) {
                    let hdrs = "User-Agent: Nens-Updater\r\n";
                    if let Ok((code, body)) = winhttp_request("GET", &c_host, &c_path, hdrs, &[]) {
                        if (200..300).contains(&code) {
                            if let Some(expected_hash) = parse_sha256_for_asset(&body, &asset_name) {
                                match sha256_file_hex(&dl_path) {
                                    Ok(actual_hash) if actual_hash == expected_hash => {
                                        logger::info("[update] SHA-256 checksum verified");
                                    }
                                    Ok(actual_hash) => {
                                        let _ = fs::remove_file(&dl_path);
                                        logger::error(&format!(
                                            "[update] SHA-256 mismatch: expected {expected_hash}, got {actual_hash}"
                                        ));
                                        notify(
                                            UpdateInstallPhase::Failed,
                                            0.0,
                                            "SHA-256 mismatch".into(),
                                        );
                                        return;
                                    }
                                    Err(e) => {
                                        notify(UpdateInstallPhase::Failed, 0.0, e);
                                        return;
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let new_exe = if asset_name.to_ascii_lowercase().ends_with(".zip") {
                notify(UpdateInstallPhase::Extracting, 0.93, "Extracting Nens.exe...".into());
                let stage = update_dir.join("stage");
                let _ = fs::remove_dir_all(&stage);
                let _ = fs::create_dir_all(&stage);
                let out = Command::new("tar.exe")
                    .arg("-xf")
                    .arg(&dl_path)
                    .arg("-C")
                    .arg(&stage)
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
                if !matches!(out, Ok(ref o) if o.status.success()) {
                    notify(UpdateInstallPhase::Failed, 0.0, "Archive extraction failed".into());
                    return;
                }
                match find_exe_recursive(&stage) {
                    Some(exe) => exe,
                    None => {
                        notify(UpdateInstallPhase::Failed, 0.0, "No executable inside archive".into());
                        return;
                    }
                }
            } else {
                dl_path
            };

            let Ok(cur_exe) = std::env::current_exe() else {
                notify(UpdateInstallPhase::Failed, 0.0, "Cannot resolve running path".into());
                return;
            };
            notify(UpdateInstallPhase::Restarting, 1.0, "Installing & restarting...".into());

            let script_path = update_dir.join("apply_update.cmd");
            let script = format!(
                "@echo off\r\n\
                 timeout /t 1 /nobreak >nul\r\n\
                 for /l %%i in (1,1,12) do (\r\n\
                   move /y \"{}\" \"{}\" >nul 2>&1\r\n\
                   if not errorlevel 1 goto launched\r\n\
                   ping 127.0.0.1 -n 2 >nul\r\n\
                 )\r\n\
                 :launched\r\n\
                 start \"\" \"{}\"\r\n\
                 del \"%~f0\" >nul 2>&1\r\n",
                new_exe.display(),
                cur_exe.display(),
                cur_exe.display()
            );
            if fs::write(&script_path, script.as_bytes()).is_err() {
                notify(UpdateInstallPhase::Failed, 0.0, "Failed writing updater script".into());
                return;
            }
            if Command::new("cmd.exe")
                .args(["/c", &script_path.to_string_lossy()])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .is_err()
            {
                notify(UpdateInstallPhase::Failed, 0.0, "Failed spawning updater".into());
                return;
            }
            if hwnd_raw != 0 {
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_and_github_release_parsing_work() {
        assert!(!is_newer_version("v0.67-alpha", "0.68.0"));
        assert!(!is_newer_version("v0.68.0", "0.68.0"));
        assert!(is_newer_version("v0.68.1-alpha", "0.68.0"));
        assert!(is_newer_version("v0.69.0", "0.68.0"));
        assert!(is_newer_version("v1.0.0", "0.68.0"));

        let sample = r#"[
          {
            "tag_name": "v0.67-alpha",
            "name": "Nens Alpha 0.67",
            "html_url": "https://github.com/lithooo/Nens/releases/tag/v0.67-alpha",
            "draft": false,
            "assets": [{"name": "Nens-v0.67-alpha-Windows.zip", "browser_download_url": "https://example.com/67.zip"}]
          },
          {
            "tag_name": "v0.69.0",
            "name": "Nens 0.69",
            "html_url": "https://github.com/lithooo/Nens/releases/tag/v0.69.0",
            "draft": false,
            "assets": [{"name": "Nens-v0.69.0-Windows.zip", "browser_download_url": "https://example.com/69.zip"}]
          }
        ]"#;
        let upd = parse_latest_newer_release(sample, "0.68.0").expect("should find v0.69.0");
        assert_eq!(upd.version_tag, "v0.69.0");
        assert_eq!(upd.download_url, "https://example.com/69.zip");
        assert!(parse_latest_newer_release(sample, "0.69.0").is_none());
        assert!(!is_newer_version("v0.85.0", RUNNING_APP_VERSION));
        assert!(is_newer_version("v0.85.1", RUNNING_APP_VERSION));
    }

    #[test]
    fn splits_https_urls_and_parses_sha256_checksum_files() {
        let (h, p) = split_https_url("https://github.com/lithooo/Nens/releases/download/v0.90/Nens.zip")
            .expect("valid https url");
        assert_eq!(h, "github.com");
        assert_eq!(p, "/lithooo/Nens/releases/download/v0.90/Nens.zip");
        assert!(split_https_url("http://insecure.example.com/a.zip").is_none());

        let checksums = concat!(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  other.zip\n",
            "0123456789abcdef0123456789ABCDEF0123456789abcdef0123456789abcdef *Nens-v0.90-Windows.zip\n",
        );
        assert_eq!(
            parse_sha256_for_asset(checksums, "Nens-v0.90-Windows.zip").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );

        let release_with_sum = r#"[{
            "tag_name": "v0.90.0",
            "name": "Nens 0.90",
            "html_url": "https://github.com/lithooo/Nens/releases/tag/v0.90.0",
            "draft": false,
            "assets": [
                {"name": "Nens-v0.90.0-Windows.zip", "browser_download_url": "https://example.com/90.zip"},
                {"name": "Nens-v0.90.0-Windows.zip.sha256", "browser_download_url": "https://example.com/90.zip.sha256"}
            ]
        }]"#;
        let upd = parse_latest_newer_release(release_with_sum, "0.80.0").unwrap();
        assert_eq!(upd.checksum_url.as_deref(), Some("https://example.com/90.zip.sha256"));

        let release_mixed_installer = r#"[{
            "tag_name": "v0.81.0",
            "name": "Nens 0.81.0",
            "html_url": "https://github.com/lithooo/Nens/releases/tag/v0.81.0",
            "draft": false,
            "assets": [
                {"name": "Nens-v0.81.0-Setup.exe", "browser_download_url": "https://example.com/setup.exe"},
                {"name": "Nens-v0.81.0-Windows-Portable.zip", "browser_download_url": "https://example.com/portable.zip"},
                {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.com/SHA256SUMS.txt"}
            ]
        }]"#;
        let upd_mixed = parse_latest_newer_release(release_mixed_installer, "0.80.0").unwrap();
        assert_eq!(upd_mixed.download_url, "https://example.com/portable.zip");
        assert_eq!(upd_mixed.checksum_url.as_deref(), Some("https://example.com/SHA256SUMS.txt"));
    }
}
