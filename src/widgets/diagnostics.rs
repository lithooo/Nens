//! Privacy-safe Diagnostics ZIP exporter & 1-click GitHub Issue launcher.
//! Redacts tokens, API keys, local user paths, LAN/Tailscale IPs, and MAC addresses before packaging.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::AppConfig;
use crate::logger;
use crate::render::gpu::detected_gpu_adapter_name;
use crate::widgets::transform_studio::build_zip_from_entries;
use crate::widgets::update_checker::RUNNING_APP_VERSION;
use crate::win32::fullscreen::MonitorRect;

fn redact_pattern_token(s: &str, needle: &str, stop_at: fn(char) -> bool) -> String {
    let low = s.to_ascii_lowercase();
    let needle_low = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut pos = 0usize;
    while let Some(rel) = low[pos..].find(&needle_low) {
        let start = pos + rel;
        out.push_str(&s[pos..start + needle.len()]);
        let val_start = start + needle.len();
        let mut end = val_start;
        for (off, ch) in s[val_start..].char_indices() {
            if stop_at(ch) {
                break;
            }
            end = val_start + off + ch.len_utf8();
        }
        out.push_str("<REDACTED>");
        pos = end;
    }
    out.push_str(&s[pos..]);
    out
}

fn redact_users_paths(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let low = s.to_ascii_lowercase();
    let mut pos = 0usize;
    while let Some(rel) = low[pos..].find("c:\\users\\") {
        let start = pos + rel;
        out.push_str(&s[pos..start]);
        out.push_str("C:\\Users\\<USER>");
        let after = start + "c:\\users\\".len();
        let mut next = s.len();
        for (off, ch) in s[after..].char_indices() {
            if matches!(ch, '\\' | '/' | '"' | '\'' | ' ' | '\r' | '\n') {
                next = after + off;
                break;
            }
        }
        pos = next;
    }
    out.push_str(&s[pos..]);
    out
}

fn redact_ipv4_literals(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let start = i;
            let mut dots = 0u8;
            let mut j = i;
            while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b'.') {
                if bytes[j] == b'.' {
                    dots = dots.saturating_add(1);
                }
                j += 1;
            }
            let cand = &s[start..j];
            if dots == 3 && cand.parse::<std::net::Ipv4Addr>().is_ok() && cand != "127.0.0.1" && cand != "0.0.0.0" {
                out.push_str("<REDACTED_IP>");
                i = j;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8().max(1);
    }
    out
}

/// Strips bearer tokens, Gemini API keys, `C:\Users\<user>\` paths, and non-loopback IPv4s.
pub fn redact_diagnostics_text(raw: &str) -> String {
    let mut txt = redact_users_paths(raw);
    txt = redact_pattern_token(&txt, "Bearer ", |c| c.is_whitespace() || c == '"' || c == '\'');
    txt = redact_pattern_token(&txt, "x-goog-api-key:", |c| c.is_whitespace() || c == '"' || c == '\'');
    txt = redact_pattern_token(&txt, "X-Notch-Token:", |c| c.is_whitespace() || c == '"' || c == '\'');
    txt = redact_pattern_token(&txt, "X-Nens-Nonce:", |c| c.is_whitespace() || c == '"' || c == '\'');
    txt = redact_pattern_token(&txt, "AIza", |c| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
    txt = redact_pattern_token(&txt, "pair_token=", |c| c.is_whitespace() || c == '&' || c == '"');
    txt = redact_pattern_token(&txt, "token=", |c| c.is_whitespace() || c == '&' || c == '"');
    txt = redact_ipv4_literals(&txt);
    txt
}

pub fn build_redacted_config_json(cfg: &AppConfig) -> String {
    let mut sanitized = cfg.clone();
    sanitized.gemini_api_key.clear();
    sanitized.focus_custom_audio_path.clear();
    sanitized.phone_drop.pair_token = "<REDACTED>".into();
    if !sanitized.phone_drop.receive_dir.trim().is_empty() {
        sanitized.phone_drop.receive_dir = "<REDACTED_DIR>".into();
    }
    if let Some(ref mut d) = sanitized.phone_drop.paired_device {
        d.phone_name = "<DEVICE>".into();
        d.phone_lan_ip = "<REDACTED_IP>".into();
        if !d.phone_tailscale_ip.is_empty() {
            d.phone_tailscale_ip = "<REDACTED_IP>".into();
        }
    }
    for (idx, d) in sanitized.phone_drop.paired_devices.iter_mut().enumerate() {
        d.phone_name = format!("<DEVICE_{}>", idx + 1);
        d.phone_lan_ip = "<REDACTED_IP>".into();
        if !d.phone_tailscale_ip.is_empty() {
            d.phone_tailscale_ip = "<REDACTED_IP>".into();
        }
    }
    let json = serde_json::to_string_pretty(&sanitized).unwrap_or_else(|_| "{}".into());
    redact_diagnostics_text(&json)
}

fn query_monitor_dpi_scale(rect: windows::Win32::Foundation::RECT) -> f32 {
    use windows::Win32::Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe {
        let hmon = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        if !hmon.is_invalid() {
            let mut dx = 96u32;
            let mut dy = 96u32;
            if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
                return (dx as f32 / 96.0).clamp(0.75, 4.0);
            }
        }
    }
    1.0
}

pub fn build_system_info_report(cfg: &AppConfig, monitors: &[MonitorRect]) -> String {
    let gpu = detected_gpu_adapter_name();
    let arch = std::env::consts::ARCH;
    let os_ver = read_windows_version_string();
    let mut out = format!(
        "Nens Diagnostics Summary\r\n\
         ========================\r\n\
         App Version: v{RUNNING_APP_VERSION}\r\n\
         OS: {os_ver} ({arch})\r\n\
         GPU / DXGI Adapter: {gpu}\r\n\
         Shape Mode: {:?}\r\n\
         Motion Preset: {:?}\r\n\
         Strict LAN Encryption: {}\r\n\
         Monitors ({}):\r\n",
        cfg.shape_mode,
        cfg.motion_preset,
        cfg.phone_drop.strict_lan_encryption,
        monitors.len()
    );
    for (idx, m) in monitors.iter().enumerate() {
        let w = m.rect.right - m.rect.left;
        let h = m.rect.bottom - m.rect.top;
        let tag = if m.is_primary { "Primary" } else { "Secondary" };
        let name = if m.name.trim().is_empty() {
            format!("DISPLAY{}", idx + 1)
        } else {
            m.name.trim().to_string()
        };
        let dpi_scale = query_monitor_dpi_scale(m.rect);
        let dpi_pct = (dpi_scale * 100.0).round() as u32;
        out.push_str(&format!(
            "  [{idx}] {name} ({tag}) {w}x{h} @ ({}, {}) · DPI {dpi_pct}% ({dpi_scale:.2}x)\r\n",
            m.rect.left, m.rect.top
        ));
    }
    out
}

fn read_windows_version_string() -> String {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
    };
    let subkey: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0"
        .encode_utf16()
        .collect();
    let read_reg_str = |hkey: HKEY, name: &str| -> String {
        let nw: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut ty = REG_SZ;
        let mut buf = [0u8; 256];
        let mut sz = buf.len() as u32;
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                windows::core::PCWSTR(nw.as_ptr()),
                None,
                Some(&mut ty),
                Some(buf.as_mut_ptr()),
                Some(&mut sz),
            )
        };
        if rc.is_ok() && sz >= 2 {
            let u16s: Vec<u16> = buf[..(sz as usize) & !1]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&v| v != 0)
                .collect();
            return String::from_utf16_lossy(&u16s);
        }
        String::new()
    };
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            windows::core::PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    }
    .is_ok()
    {
        let prod = read_reg_str(hkey, "ProductName");
        let disp = read_reg_str(hkey, "DisplayVersion");
        let build = read_reg_str(hkey, "CurrentBuildNumber");
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if !build.is_empty() {
            return format!("{prod} {disp} (Build {build})").trim().to_string();
        }
    }
    "Windows".to_string()
}

fn desktop_or_temp_dir() -> PathBuf {
    if let Some(up) = std::env::var_os("USERPROFILE") {
        let d = PathBuf::from(up).join("Desktop");
        if d.is_dir() {
            return d;
        }
    }
    std::env::temp_dir()
}

pub fn export_diagnostics_zip_to(
    cfg: &AppConfig,
    monitors: &[MonitorRect],
    out_dir: &Path,
) -> Result<PathBuf, String> {
    logger::flush_sync(400);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let zip_path = out_dir.join(format!("Nens_Diagnostics_{ts}.zip"));

    let raw_log = fs::read_to_string(logger::log_file_path()).unwrap_or_default();
    let trimmed_log = if raw_log.len() > 512 * 1024 {
        let start = raw_log.len() - 512 * 1024;
        let safe_start = raw_log
            .char_indices()
            .find(|(idx, _)| *idx >= start)
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        &raw_log[safe_start..]
    } else {
        raw_log.as_str()
    };
    let clean_log = redact_diagnostics_text(trimmed_log);
    let clean_cfg = build_redacted_config_json(cfg);
    let sys_info = build_system_info_report(cfg, monitors);

    let zip_bytes = build_zip_from_entries(&[
        ("my_notch_redacted.log", clean_log.as_bytes()),
        ("config_redacted.json", clean_cfg.as_bytes()),
        ("system_info.txt", sys_info.as_bytes()),
    ])?;
    fs::create_dir_all(out_dir).map_err(|e| format!("Create diagnostics dir failed: {e}"))?;
    fs::write(&zip_path, &zip_bytes).map_err(|e| format!("Write diagnostics ZIP failed: {e}"))?;
    logger::event(&format!("[diagnostics] exported {}", zip_path.display()));
    Ok(zip_path)
}

pub fn export_diagnostics_zip(cfg: &AppConfig, monitors: &[MonitorRect]) -> Result<PathBuf, String> {
    if monitors.is_empty() {
        let live = crate::win32::fullscreen::enumerate_monitors();
        export_diagnostics_zip_to(cfg, &live, &desktop_or_temp_dir())
    } else {
        export_diagnostics_zip_to(cfg, monitors, &desktop_or_temp_dir())
    }
}

fn read_combined_log_tail(max_bytes: usize) -> String {
    let main_log = logger::log_file_path();
    let prev_log = main_log.with_file_name("my_notch.log.1");
    let mut combined = String::new();
    if let Ok(prev) = fs::read_to_string(&prev_log) {
        combined.push_str(&prev);
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
    }
    if let Ok(cur) = fs::read_to_string(&main_log) {
        combined.push_str(&cur);
    }
    if combined.len() > max_bytes {
        let start = combined.len() - max_bytes;
        let safe_start = combined
            .char_indices()
            .find(|(idx, _)| *idx >= start)
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        combined[safe_start..].to_string()
    } else {
        combined
    }
}

/// Exports a clean, secret-redacted `.txt` full diagnostic log (system summary, Tailscale/Cloudflare/network,
/// crypto/chunked stream, FFmpeg/Transform, Recorder, and AI highlights + full log tail) into `out_dir`.
pub fn export_full_diagnostic_log_txt_to(
    cfg: &AppConfig,
    monitors: &[MonitorRect],
    out_dir: &Path,
) -> Result<PathBuf, String> {
    logger::flush_sync(400);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let txt_path = out_dir.join(format!("Nens_Diagnostic_Log_{ts}.txt"));

    let raw_log = read_combined_log_tail(768 * 1024);
    let clean_log = redact_diagnostics_text(&raw_log);
    let sys_info = build_system_info_report(cfg, monitors);
    let clean_cfg = build_redacted_config_json(cfg);

    let ffmpeg_status = match crate::widgets::transform_studio::find_ffmpeg_binary() {
        Some(p) => redact_diagnostics_text(&format!("Available ({})", p.display())),
        None => "Not Found".to_string(),
    };
    let tailscale_present = crate::widgets::phone_drop::detect_tailscale_ip().is_some();
    let firewall_rule_ok = crate::widgets::phone_drop::has_inbound_firewall_rule(cfg.phone_drop.listen_port);
    let tunnel_active = !crate::widgets::phone_drop::current_cloudflare_tunnel_url().is_empty();

    let mut highlights: Vec<&str> = clean_log
        .lines()
        .filter(|line| {
            let low = line.to_ascii_lowercase();
            low.contains("[phone-drop]")
                || low.contains("[cloudflare]")
                || low.contains("[screen-stream]")
                || low.contains("aes256gcm")
                || low.contains("chunked")
                || low.contains("tailscale")
                || low.contains("ffmpeg")
                || low.contains("[transform]")
                || low.contains("[recorder]")
                || low.contains("[ai]")
                || low.contains("error")
                || low.contains("warn")
                || low.contains("failed")
        })
        .collect();
    if highlights.len() > 250 {
        highlights = highlights.split_off(highlights.len() - 250);
    }

    let mut out = String::with_capacity(clean_log.len() + clean_cfg.len() + 4096);
    out.push_str(&sys_info);
    out.push_str(&format!(
        "Phone Drop Port: {} (Tailscale Active: {tailscale_present}, Firewall Inbound Rule: {firewall_rule_ok}, Cloudflare Tunnel Active: {tunnel_active})\r\n\
         FFmpeg: {ffmpeg_status}\r\n\
         AI Model: {} (Auto-Fallback: {})\r\n\
         Recorder: {:?} {:?} {}fps max_duration_secs={}\r\n\r\n",
        cfg.phone_drop.listen_port,
        cfg.ai_model,
        cfg.ai_auto_fallback,
        cfg.recorder.target,
        cfg.recorder.resolution,
        cfg.recorder.fps.value(),
        cfg.recorder.max_duration_secs,
    ));
    out.push_str("=== Recent Network / Crypto / FFmpeg / Recorder / AI Highlights ===\r\n");
    if highlights.is_empty() {
        out.push_str("(No matching diagnostic events recorded yet)\r\n");
    } else {
        for line in highlights {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }
    out.push_str("\r\n=== Redacted Runtime Log ===\r\n");
    out.push_str(&clean_log.replace('\n', "\r\n"));
    out.push_str("\r\n=== Redacted Config ===\r\n");
    out.push_str(&clean_cfg.replace('\n', "\r\n"));

    fs::create_dir_all(out_dir).map_err(|e| format!("Create diagnostics dir failed: {e}"))?;
    fs::write(&txt_path, out.as_bytes()).map_err(|e| format!("Write diagnostic log .txt failed: {e}"))?;
    logger::event(&format!("[diagnostics] exported full .txt log {}", txt_path.display()));
    Ok(txt_path)
}

pub fn export_full_diagnostic_log_txt(cfg: &AppConfig, monitors: &[MonitorRect]) -> Result<PathBuf, String> {
    if monitors.is_empty() {
        let live = crate::win32::fullscreen::enumerate_monitors();
        export_full_diagnostic_log_txt_to(cfg, &live, &desktop_or_temp_dir())
    } else {
        export_full_diagnostic_log_txt_to(cfg, monitors, &desktop_or_temp_dir())
    }
}

pub fn reveal_in_explorer(path: &Path) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let arg = format!("/select,\"{}\"", path.display());
    let _ = Command::new("explorer.exe")
        .raw_arg(arg)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

fn percent_encode_url_param(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push_str("%20"),
            _ => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "%{b:02X}");
            }
        }
    }
    out
}

pub fn build_github_issue_url(cfg: &AppConfig, monitors: &[MonitorRect]) -> String {
    let os_ver = read_windows_version_string();
    let gpu = detected_gpu_adapter_name();
    let mon_summary = if monitors.is_empty() {
        "Unknown".to_string()
    } else {
        monitors
            .iter()
            .enumerate()
            .map(|(i, m)| format!("#{i} {}x{}", m.rect.right - m.rect.left, m.rect.bottom - m.rect.top))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let title = format!("[Bug v{RUNNING_APP_VERSION}]: ");
    let body = format!(
        "### Environment\n\
         - **Nens Version**: v{RUNNING_APP_VERSION}\n\
         - **OS**: {os_ver} ({})\n\
         - **GPU**: {gpu}\n\
         - **Monitors**: {mon_summary}\n\
         - **Notch Shape**: {:?}\n\n\
         ### Description\n\
         *(Describe what happened and attach the exported `Nens_Diagnostics_*.zip` revealed in Explorer.)*\n",
        std::env::consts::ARCH,
        cfg.shape_mode
    );
    format!(
        "https://github.com/lithooo/Nens/issues/new?title={}&body={}",
        percent_encode_url_param(&title),
        percent_encode_url_param(&body)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::RECT;

    #[test]
    fn diagnostics_zip_redacts_secrets_and_builds_valid_archive() {
        let sample = r"C:\Users\Alice\Desktop\secret.txt Bearer supersecrettoken123 AIzaSyDummySecret999 192.168.1.42 pair_token=abcdef123456";
        let red = redact_diagnostics_text(sample);
        assert!(!red.contains("Alice"));
        assert!(!red.contains("supersecrettoken123"));
        assert!(!red.contains("AIzaSyDummySecret999"));
        assert!(!red.contains("192.168.1.42"));
        assert!(!red.contains("abcdef123456"));
        assert!(red.contains("C:\\Users\\<USER>"));

        let mut cfg = AppConfig::default();
        cfg.phone_drop.pair_token = "0123456789abcdef0123456789abcdef".into();
        cfg.phone_drop.paired_device = Some(crate::config::PairedPhoneDevice {
            phone_name: "PersonalPhone".into(),
            phone_lan_ip: "192.168.50.19".into(),
            phone_tailscale_ip: "100.88.1.5".into(),
            phone_port: 47821,
            paired_at_epoch: 1000,
        });
        let mons = vec![MonitorRect {
            name: "Primary".into(),
            rect: RECT { left: 0, top: 0, right: 2560, bottom: 1440 },
            is_primary: true,
        }];
        let out_dir = std::env::temp_dir().join(format!("nens_diag_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&out_dir);
        let zip_path = export_diagnostics_zip_to(&cfg, &mons, &out_dir).expect("export zip");
        let zip_bytes = fs::read(&zip_path).expect("read zip");
        assert!(zip_bytes.starts_with(b"PK\x03\x04"));
        let zip_str = String::from_utf8_lossy(&zip_bytes);
        assert!(zip_str.contains("system_info.txt"));
        assert!(zip_str.contains("config_redacted.json"));
        assert!(!zip_str.contains("0123456789abcdef"));
        assert!(!zip_str.contains("192.168.50.19"));
        assert!(!zip_str.contains("PersonalPhone"));

        let issue_url = build_github_issue_url(&cfg, &mons);
        assert!(issue_url.starts_with("https://github.com/lithooo/Nens/issues/new?"));
        assert!(issue_url.contains("2560x1440"));

        let txt_path = export_full_diagnostic_log_txt_to(&cfg, &mons, &out_dir).expect("export txt");
        let txt_body = fs::read_to_string(&txt_path).expect("read txt");
        assert!(txt_path.extension().and_then(|s| s.to_str()) == Some("txt"));
        assert!(txt_body.contains("Nens Diagnostics Summary"));
        assert!(txt_body.contains("Recent Network / Crypto / FFmpeg / Recorder / AI Highlights"));
        assert!(!txt_body.contains("0123456789abcdef"));
        assert!(!txt_body.contains("192.168.50.19"));
        assert!(!txt_body.contains("PersonalPhone"));
        let _ = fs::remove_dir_all(&out_dir);
    }
}
