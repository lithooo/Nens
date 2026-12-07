//! Non-blocking GitHub Releases auto-update checker (`https://api.github.com/repos/lithooo/Nens/releases`).

use std::sync::{Arc, Mutex};

use serde::Deserialize;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::logger;
use crate::widgets::gemini::winhttp_request;

pub const WM_APP_UPDATE_CHECK_DONE: u32 = 0x8000 + 65;
pub const RUNNING_APP_VERSION: &str = "0.80.0";

#[derive(Debug, Clone)]
pub struct AvailableUpdate {
    pub version_tag: String,
    #[allow(dead_code)]
    pub title: String,
    pub html_url: String,
    pub download_url: String,
}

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
            .find(|a| {
                let low = a.name.to_ascii_lowercase();
                low.ends_with(".zip") || low.ends_with(".exe")
            })
            .or_else(|| rel.assets.first());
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
        assert!(!is_newer_version("v0.80.0", RUNNING_APP_VERSION));
        assert!(is_newer_version("v0.80.1", RUNNING_APP_VERSION));
    }
}
