//! Native async WinHTTP synced-lyrics client powered by LRCLIB (`https://lrclib.net`).
//! Fetches LRC time-synced lyrics on track change, caches in RAM, and resolves active lines.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::logger;

pub const WM_APP_LYRICS_DONE: u32 = 0x8000 + 28;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LrcLine {
    pub time_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricsState {
    Idle,
    Loading,
    Synced,
    Plain,
    NotFound,
}

#[derive(Debug, Clone)]
pub struct TrackLyrics {
    pub key: String,
    pub state: LyricsState,
    pub lines: Vec<LrcLine>,
    pub plain_lines: Vec<String>,
}

impl Default for TrackLyrics {
    fn default() -> Self {
        Self {
            key: String::new(),
            state: LyricsState::Idle,
            lines: Vec::new(),
            plain_lines: Vec::new(),
        }
    }
}

pub type LyricsMailbox = Arc<Mutex<Vec<TrackLyrics>>>;

pub struct LyricsCache {
    entries: HashMap<String, TrackLyrics>,
    pub in_flight_key: Option<String>,
}

impl LyricsCache {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
            in_flight_key: None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&TrackLyrics> {
        self.entries.get(key)
    }

    pub fn insert(&mut self, item: TrackLyrics) {
        if self.in_flight_key.as_deref() == Some(item.key.as_str()) {
            self.in_flight_key = None;
        }
        if self.entries.len() > 64 {
            self.entries.clear();
        }
        self.entries.insert(item.key.clone(), item);
    }

    pub fn retain_only(&mut self, keep_key: &str) {
        if self.entries.len() > 24 {
            self.entries.retain(|k, _| k == keep_key);
        }
    }
}

pub fn make_track_key(title: &str, artist: &str) -> String {
    format!(
        "{}||{}",
        title.trim().to_ascii_lowercase(),
        artist.trim().to_ascii_lowercase()
    )
}

pub fn clean_track_query(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for pat in [
        "(Official Video)",
        "(Official Music Video)",
        "(Official Audio)",
        "(Official Lyric Video)",
        "(Lyric Video)",
        "(Lyrics)",
        "[Official Video]",
        "[Official Audio]",
        "[Lyrics]",
        "(Audio)",
        " - Topic",
    ] {
        // Case-insensitive strip
        let low = s.to_ascii_lowercase();
        let plow = pat.to_ascii_lowercase();
        if let Some(pos) = low.find(&plow) {
            s.replace_range(pos..pos + pat.len(), "");
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parses standard LRC timestamps (`[mm:ss.xx]` or `[mm:ss.xxx]`), handling multi-tag lines cleanly.
pub fn parse_lrc(raw: &str) -> Vec<LrcLine> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let mut rest = line.trim();
        let mut timestamps = Vec::new();

        while rest.starts_with('[') {
            let Some(close) = rest.find(']') else {
                break;
            };
            let tag = &rest[1..close];
            if let Some(ms) = parse_lrc_timestamp(tag) {
                timestamps.push(ms);
                rest = rest[close + 1..].trim_start();
            } else {
                // Non-time tag like [ar:Artist] or [ti:Title]
                rest = "";
                break;
            }
        }

        let lyric = rest.trim();
        if timestamps.is_empty() || lyric.is_empty() {
            continue;
        }
        for time_ms in timestamps {
            out.push(LrcLine {
                time_ms,
                text: lyric.to_string(),
            });
        }
    }

    out.sort_by_key(|l| l.time_ms);
    out
}

fn parse_lrc_timestamp(tag: &str) -> Option<i64> {
    let (min_s, sec_part) = tag.split_once(':')?;
    let mins: i64 = min_s.trim().parse().ok()?;
    let (sec_s, frac_s) = match sec_part.split_once('.') {
        Some((a, b)) => (a, b),
        None => (sec_part, "0"),
    };
    let secs: i64 = sec_s.trim().parse().ok()?;
    let frac_trimmed: String = frac_s.chars().take(3).collect();
    let frac_ms: i64 = match frac_trimmed.len() {
        0 => 0,
        1 => frac_trimmed.parse::<i64>().ok()? * 100,
        2 => frac_trimmed.parse::<i64>().ok()? * 10,
        _ => frac_trimmed.parse::<i64>().ok()?,
    };
    Some((mins * 60 + secs) * 1000 + frac_ms)
}

/// Binary-searches the active LRC line index for `pos_ms` (with +180ms visual anticipation).
pub fn active_line_index(lines: &[LrcLine], pos_ms: i64) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    let query = pos_ms + 180;
    let idx = lines.partition_point(|l| l.time_ms <= query);
    if idx == 0 {
        None
    } else {
        Some(idx - 1)
    }
}

/// Computes normalized [0.0, 1.0] sweep progress across the active LRC line window.
pub fn compute_lyric_line_progress(lines: &[LrcLine], active_idx: usize, pos_ms: i64) -> f32 {
    let Some(curr) = lines.get(active_idx) else {
        return 0.0;
    };
    let start_ms = curr.time_ms;
    let end_ms = lines
        .get(active_idx + 1)
        .map(|n| n.time_ms)
        .filter(|&t| t > start_ms)
        .unwrap_or(start_ms + 3200);
    let dur = (end_ms - start_ms).max(1) as f32;
    ((pos_ms - start_ms) as f32 / dur).clamp(0.0, 1.0)
}

pub fn spawn_lyrics_fetch(
    hwnd_raw: usize,
    mailbox: LyricsMailbox,
    key: String,
    title: String,
    artist: String,
    album: String,
    duration_ms: i64,
) {
    logger::info(&format!(
        "[lyrics] fetching LRCLIB for title={title:?}, artist={artist:?}, duration_ms={duration_ms}"
    ));
    std::thread::spawn(move || {
        let fetched = fetch_lrclib(&key, &title, &artist, &album, duration_ms);
        logger::info(&format!(
            "[lyrics] LRCLIB result key={key:?}: state={:?}, synced_lines={}, plain_lines={}",
            fetched.state,
            fetched.lines.len(),
            fetched.plain_lines.len()
        ));
        if let Ok(mut g) = mailbox.lock() {
            g.push(fetched);
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as _)),
                WM_APP_LYRICS_DONE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

pub fn fetch_lrclib(
    key: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration_ms: i64,
) -> TrackLyrics {
    let clean_title = clean_track_query(title);
    let clean_artist = clean_track_query(artist);
    if clean_title.is_empty() {
        return TrackLyrics {
            key: key.to_string(),
            state: LyricsState::NotFound,
            ..Default::default()
        };
    }

    // 1. Try exact endpoint `/api/get` if artist + duration available
    if !clean_artist.is_empty() {
        let mut q = format!(
            "/api/get?track_name={}&artist_name={}",
            percent_encode(&clean_title),
            percent_encode(&clean_artist)
        );
        if !album.trim().is_empty() {
            q.push_str(&format!("&album_name={}", percent_encode(album.trim())));
        }
        if duration_ms > 5_000 {
            q.push_str(&format!("&duration={}", (duration_ms / 1000)));
        }
        if let Ok((200, body)) = winhttp_get("lrclib.net", &q) {
            if let Ok(val) = serde_json::from_str::<Value>(&body) {
                if let Some(parsed) = extract_track_lyrics(key, &val) {
                    if parsed.state == LyricsState::Synced {
                        return parsed;
                    }
                }
            }
        }
    }

    // 2. Fallback fuzzy `/api/search` (handles browser/YouTube "Artist - Title" strings nicely)
    let search_terms = if clean_artist.is_empty() {
        clean_title.clone()
    } else {
        format!("{clean_title} {clean_artist}")
    };
    let search_path = format!("/api/search?q={}", percent_encode(&search_terms));
    if let Ok((200, body)) = winhttp_get("lrclib.net", &search_path) {
        if let Ok(arr) = serde_json::from_str::<Vec<Value>>(&body) {
            // Prefer synced lyrics closest to track duration
            let target_secs = duration_ms as f64 / 1000.0;
            let mut best_synced: Option<(f64, TrackLyrics)> = None;
            let mut first_plain: Option<TrackLyrics> = None;

            for item in arr {
                if let Some(cand) = extract_track_lyrics(key, &item) {
                    if cand.state == LyricsState::Synced {
                        let cand_dur = item.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0);
                        let diff = if target_secs > 1.0 && cand_dur > 1.0 {
                            (cand_dur - target_secs).abs()
                        } else {
                            0.0
                        };
                        if best_synced.as_ref().is_none_or(|(bd, _)| diff < *bd) {
                            best_synced = Some((diff, cand));
                        }
                    } else if cand.state == LyricsState::Plain && first_plain.is_none() {
                        first_plain = Some(cand);
                    }
                }
            }

            if let Some((_, best)) = best_synced {
                return best;
            }
            if let Some(plain) = first_plain {
                return plain;
            }
        }
    }

    TrackLyrics {
        key: key.to_string(),
        state: LyricsState::NotFound,
        ..Default::default()
    }
}

fn extract_track_lyrics(key: &str, val: &Value) -> Option<TrackLyrics> {
    if let Some(synced) = val.get("syncedLyrics").and_then(|s| s.as_str()) {
        let lines = parse_lrc(synced);
        if !lines.is_empty() {
            return Some(TrackLyrics {
                key: key.to_string(),
                state: LyricsState::Synced,
                lines,
                plain_lines: Vec::new(),
            });
        }
    }
    if let Some(plain) = val.get("plainLyrics").and_then(|s| s.as_str()) {
        let plain_lines: Vec<String> = plain
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
        if !plain_lines.is_empty() {
            return Some(TrackLyrics {
                key: key.to_string(),
                state: LyricsState::Plain,
                lines: Vec::new(),
                plain_lines,
            });
        }
    }
    None
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            other => {
                out.push('%');
                out.push(hex_char(other >> 4));
                out.push(hex_char(other & 0xF));
            }
        }
    }
    out
}

#[inline]
fn hex_char(v: u8) -> char {
    match v {
        0..=9 => (b'0' + v) as char,
        _ => (b'A' + (v - 10)) as char,
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn winhttp_get(host: &str, path: &str) -> Result<(u32, String), String> {
    unsafe {
        let agent = to_wide("MyNotch/2.0 (https://github.com)");
        let h_session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return Err("WinHttpOpen failed".into());
        }

        let host_w = to_wide(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), 443, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return Err("WinHttpConnect failed".into());
        }

        let verb_w = to_wide("GET");
        let path_w = to_wide(path);
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return Err("WinHttpOpenRequest failed".into());
        }

        let ok = WinHttpSendRequest(h_request, None, None, 0, 0, 0);
        let result = if ok.is_ok() && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok()
        {
            let mut status: u32 = 0;
            let mut slen = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut _ as *mut _),
                &mut slen,
                std::ptr::null_mut(),
            );
            let mut out = Vec::new();
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let mut chunk = vec![0u8; avail as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(h_request, chunk.as_mut_ptr() as *mut _, avail, &mut read).is_err()
                    || read == 0
                {
                    break;
                }
                out.extend_from_slice(&chunk[..read as usize]);
            }
            let body = String::from_utf8_lossy(&out).into_owned();
            Ok((status, body))
        } else {
            Err("WinHttp GET failed".into())
        };

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synced_lrc_with_multi_timestamps() {
        let sample = "\
[ti:Test Song]
[ar:Singer]
[00:12.50]First line
[00:18.250][01:02.00]Repeated chorus line
[00:25.0]Short fraction
";
        let lines = parse_lrc(sample);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].time_ms, 12_500);
        assert_eq!(lines[0].text, "First line");
        assert_eq!(lines[1].time_ms, 18_250);
        assert_eq!(lines[2].time_ms, 25_000);
        assert_eq!(lines[3].time_ms, 62_000);
        assert_eq!(lines[3].text, "Repeated chorus line");

        assert_eq!(active_line_index(&lines, 10_000), None);
        assert_eq!(active_line_index(&lines, 12_500), Some(0));
        assert_eq!(active_line_index(&lines, 19_000), Some(1));
        assert_eq!(active_line_index(&lines, 65_000), Some(3));
    }

    #[test]
    fn cleans_youtube_and_spotify_title_tags() {
        assert_eq!(
            clean_track_query("To Ashes and Blood (Official Lyric Video)"),
            "To Ashes and Blood"
        );
    }
}
