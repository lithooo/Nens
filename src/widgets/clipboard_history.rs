//! Event-driven Windows Clipboard History manager (`AddClipboardFormatListener` / `WM_CLIPBOARDUPDATE`).
//! Tracks recent text snippets and copied images with bounded memory usage and persistent Pinning.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW, PostMessageW};

use crate::config::pinned_clipboard_file_path;
use crate::logger;
use crate::util::clipboard;
use crate::widgets::gemini::ImageAttachment;

pub const WM_APP_CLIP_URL_META: u32 = 0x8000 + 66;

#[derive(Debug, Clone, Default, PartialEq)]
pub enum SmartClipKind {
    #[default]
    Plain,
    Color {
        rgb: [u8; 3],
        hex: String,
        rgb_str: String,
        hsl_str: String,
        next_label: &'static str,
        next_value: String,
    },
    MathResult {
        badge: &'static str,
        result: String,
    },
    Url {
        url: String,
        badge: String,
        is_email: bool,
    },
    CodeJson {
        lang: &'static str,
        pretty_json: Option<String>,
    },
    FilePath {
        path: String,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UrlPreviewMeta {
    pub title: String,
    pub domain: String,
    #[serde(default)]
    pub favicon_bytes: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct UrlMetaUpdate {
    pub entry_id: u64,
    pub meta: UrlPreviewMeta,
}

static URL_META_MAILBOX: OnceLock<Arc<Mutex<Vec<UrlMetaUpdate>>>> = OnceLock::new();

fn url_meta_box() -> &'static Arc<Mutex<Vec<UrlMetaUpdate>>> {
    URL_META_MAILBOX.get_or_init(|| Arc::new(Mutex::new(Vec::new())))
}

pub fn drain_url_meta_updates() -> Vec<UrlMetaUpdate> {
    url_meta_box()
        .lock()
        .map(|mut g| g.drain(..).collect())
        .unwrap_or_default()
}

pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl ClipboardEntry {
    pub fn refresh_smart_kind(&mut self) {
        self.cached_smart_kind = match &self.payload {
            ClipboardPayload::Image(_) => SmartClipKind::Plain,
            ClipboardPayload::Text(raw) => classify_smart_text(raw),
        };
    }

    pub fn smart_kind(&self) -> SmartClipKind {
        self.cached_smart_kind.clone()
    }

    pub fn relative_time_label(&self, now_secs: u64) -> String {
        if self.created_epoch_secs == 0 || now_secs <= self.created_epoch_secs {
            return if self.time_label.is_empty() {
                "just now".into()
            } else {
                self.time_label.clone()
            };
        }
        let delta = now_secs - self.created_epoch_secs;
        if delta < 5 {
            "just now".into()
        } else if delta < 60 {
            format!("{delta} sec ago")
        } else if delta < 3600 {
            format!("{} min ago", delta / 60)
        } else if delta < 86400 {
            format!("{} hr ago", delta / 3600)
        } else {
            format!("{}d ago", delta / 86400)
        }
    }
}

/// Automatically detects Colors, Math/Unit conversions, URLs/YouTube/Emails, Code/JSON, and File Paths.
pub fn classify_smart_text(raw: &str) -> SmartClipKind {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 32_768 {
        return SmartClipKind::Plain;
    }

    if let Some(c) = parse_smart_color(trimmed) {
        return c;
    }
    if !trimmed.contains('\n') {
        if let Some(u) = parse_smart_url_or_email(trimmed) {
            return u;
        }
        if let Some(fp) = parse_smart_file_path(trimmed) {
            return fp;
        }
        if let Some(m) = eval_smart_math_or_unit(trimmed) {
            return m;
        }
    }
    if let Some(cj) = detect_code_or_json(trimmed) {
        return cj;
    }
    SmartClipKind::Plain
}

fn parse_smart_color(s: &str) -> Option<SmartClipKind> {
    let low = s.to_ascii_lowercase();
    let (rgb, fmt_idx) = if let Some(hex) = low.strip_prefix('#') {
        let parsed = match hex.len() {
            3 => {
                let b = hex.as_bytes();
                let r = u8::from_str_radix(std::str::from_utf8(&[b[0], b[0]]).ok()?, 16).ok()?;
                let g = u8::from_str_radix(std::str::from_utf8(&[b[1], b[1]]).ok()?, 16).ok()?;
                let bl = u8::from_str_radix(std::str::from_utf8(&[b[2], b[2]]).ok()?, 16).ok()?;
                [r, g, bl]
            }
            6 | 8 => [
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
            ],
            _ => return None,
        };
        (parsed, 0u8)
    } else if low.starts_with("rgb(") || low.starts_with("rgba(") {
        let inner = low.split_once('(')?.1.strip_suffix(')')?;
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() < 3 || parts.len() > 4 {
            return None;
        }
        let r = parts[0].trim().parse::<u8>().ok()?;
        let g = parts[1].trim().parse::<u8>().ok()?;
        let b = parts[2].trim().parse::<u8>().ok()?;
        ([r, g, b], 1u8)
    } else if low.starts_with("hsl(") {
        let inner = low.split_once('(')?.1.strip_suffix(')')?;
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() != 3 {
            return None;
        }
        let h = parts[0].trim().trim_end_matches("deg").parse::<f32>().ok()?;
        let sat = parts[1].trim().trim_end_matches('%').parse::<f32>().ok()? / 100.0;
        let lit = parts[2].trim().trim_end_matches('%').parse::<f32>().ok()? / 100.0;
        (hsl_to_rgb(h, sat.clamp(0.0, 1.0), lit.clamp(0.0, 1.0)), 2u8)
    } else {
        return None;
    };

    let [r, g, b] = rgb;
    let hex = format!("#{r:02X}{g:02X}{b:02X}");
    let rgb_str = format!("rgb({r}, {g}, {b})");
    let (h, sat, lit) = rgb_to_hsl(r, g, b);
    let hsl_str = format!("hsl({}, {}%, {}%)", h.round() as u32, (sat * 100.0).round() as u32, (lit * 100.0).round() as u32);
    let (next_label, next_value) = match fmt_idx {
        0 => ("RGB", rgb_str.clone()),
        1 => ("HSL", hsl_str.clone()),
        _ => ("HEX", hex.clone()),
    };
    Some(SmartClipKind::Color {
        rgb,
        hex,
        rgb_str,
        hsl_str,
        next_label,
        next_value,
    })
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    if (max - min).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if (max - rf).abs() < 1e-6 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-6 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    ((h * 60.0).rem_euclid(360.0), s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    if s <= 0.0 {
        let v = (l * 255.0).round().clamp(0.0, 255.0) as u8;
        return [v, v, v];
    }
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c * 0.5;
    [
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn parse_smart_url_or_email(s: &str) -> Option<SmartClipKind> {
    if s.contains(char::is_whitespace) || s.len() > 1024 {
        return None;
    }
    let low = s.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        let after = low.split_once("://")?.1;
        let host = after.split('/').next()?.split(':').next()?.trim_start_matches("www.");
        if !host.contains('.') {
            return None;
        }
        let badge = if host == "youtube.com" || host == "youtu.be" || host == "m.youtube.com" {
            "YOUTUBE".to_string()
        } else {
            host.chars().take(16).collect()
        };
        return Some(SmartClipKind::Url {
            url: s.to_string(),
            badge,
            is_email: false,
        });
    }
    if let Some((user, dom)) = s.split_once('@') {
        if !user.is_empty()
            && !user.contains('@')
            && dom.contains('.')
            && !dom.starts_with('.')
            && !dom.ends_with('.')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || "@._+-".contains(c))
        {
            return Some(SmartClipKind::Url {
                url: format!("mailto:{s}"),
                badge: "EMAIL".to_string(),
                is_email: true,
            });
        }
    }
    None
}

fn parse_smart_file_path(s: &str) -> Option<SmartClipKind> {
    let unquoted = s.trim_matches('"').trim();
    if unquoted.len() < 4 || unquoted.len() > 260 {
        return None;
    }
    let bytes = unquoted.as_bytes();
    let looks_win = (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || unquoted.starts_with("\\\\");
    if looks_win && Path::new(unquoted).exists() {
        return Some(SmartClipKind::FilePath {
            path: unquoted.to_string(),
        });
    }
    None
}

fn eval_smart_math_or_unit(s: &str) -> Option<SmartClipKind> {
    if s.len() > 96 {
        return None;
    }
    let low = s.to_ascii_lowercase();
    // Percentage: "20% of 450"
    if let Some((lhs, rhs)) = low.split_once("% of ") {
        if let (Ok(p), Ok(base)) = (lhs.trim().parse::<f64>(), rhs.trim().parse::<f64>()) {
            return Some(SmartClipKind::MathResult {
                badge: "CALC",
                result: format_num_clean(p * 0.01 * base),
            });
        }
    }
    // Unit conversion: "200 km to miles" / "100 f in c"
    let sep = if low.contains(" to ") {
        Some(" to ")
    } else if low.contains(" in ") {
        Some(" in ")
    } else {
        None
    };
    if let Some(sp) = sep {
        if let Some((left, right)) = low.split_once(sp) {
            if let Some(res) = convert_units(left.trim(), right.trim()) {
                return Some(SmartClipKind::MathResult {
                    badge: "UNIT",
                    result: res,
                });
            }
        }
    }

    // Arithmetic expression (must contain an operator or sqrt so bare numbers don't trigger)
    if !s.contains(['+', '-', '*', '/', '^']) && !low.contains("sqrt") {
        return None;
    }
    if !s.chars().all(|c| c.is_ascii_alphanumeric() || "+-*/^(). %".contains(c) || c.is_whitespace()) {
        return None;
    }
    let val = eval_math_expr(s)?;
    if !val.is_finite() {
        return None;
    }
    let formatted = format_num_clean(val);
    if formatted == s.trim() {
        return None;
    }
    Some(SmartClipKind::MathResult {
        badge: "MATH",
        result: formatted,
    })
}

fn convert_units(left: &str, to_unit: &str) -> Option<String> {
    let split_idx = left.find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')?;
    let val = left[..split_idx].trim().parse::<f64>().ok()?;
    let from = canonical_unit(left[split_idx..].trim())?;
    let to = canonical_unit(to_unit)?;
    if from == to {
        return None;
    }
    let out = match (from, to) {
        ("km", "mi") => Some((val * 0.621371, "mi")),
        ("mi", "km") => Some((val * 1.60934, "km")),
        ("m", "ft") => Some((val * 3.28084, "ft")),
        ("ft", "m") => Some((val / 3.28084, "m")),
        ("cm", "in") => Some((val / 2.54, "in")),
        ("in", "cm") => Some((val * 2.54, "cm")),
        ("kg", "lb") => Some((val * 2.20462, "lbs")),
        ("lb", "kg") => Some((val / 2.20462, "kg")),
        ("g", "oz") => Some((val * 0.035274, "oz")),
        ("oz", "g") => Some((val * 28.3495, "g")),
        ("c", "f") => Some((val * 9.0 / 5.0 + 32.0, "°F")),
        ("f", "c") => Some(((val - 32.0) * 5.0 / 9.0, "°C")),
        ("gb", "mb") => Some((val * 1024.0, "MB")),
        ("mb", "gb") => Some((val / 1024.0, "GB")),
        ("tb", "gb") => Some((val * 1024.0, "GB")),
        ("hr", "min") => Some((val * 60.0, "min")),
        ("min", "hr") => Some((val / 60.0, "hr")),
        ("min", "sec") => Some((val * 60.0, "sec")),
        _ => None,
    }?;
    Some(format!("{} {}", format_num_clean(out.0), out.1))
}

fn canonical_unit(u: &str) -> Option<&'static str> {
    match u.trim().trim_start_matches('°') {
        "km" | "kilometer" | "kilometers" => Some("km"),
        "mi" | "mile" | "miles" => Some("mi"),
        "m" | "meter" | "meters" => Some("m"),
        "ft" | "foot" | "feet" => Some("ft"),
        "cm" => Some("cm"),
        "in" | "inch" | "inches" => Some("in"),
        "kg" | "kilogram" | "kilograms" => Some("kg"),
        "lb" | "lbs" | "pound" | "pounds" => Some("lb"),
        "g" | "gram" | "grams" => Some("g"),
        "oz" | "ounce" | "ounces" => Some("oz"),
        "c" | "celsius" => Some("c"),
        "f" | "fahrenheit" => Some("f"),
        "gb" => Some("gb"),
        "mb" => Some("mb"),
        "tb" => Some("tb"),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some("hr"),
        "min" | "mins" | "minute" | "minutes" => Some("min"),
        "s" | "sec" | "secs" | "second" | "seconds" => Some("sec"),
        _ => None,
    }
}

fn format_num_clean(v: f64) -> String {
    if (v - v.round()).abs() < 1e-7 && v.abs() < 1e14 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

struct MathParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> MathParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut lhs = self.parse_term()?;
        loop {
            self.skip_ws();
            match self.bytes.get(self.pos).copied() {
                Some(b'+') => {
                    self.pos += 1;
                    lhs += self.parse_term()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    lhs -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut lhs = self.parse_pow()?;
        loop {
            self.skip_ws();
            match self.bytes.get(self.pos).copied() {
                Some(b'*') => {
                    self.pos += 1;
                    lhs *= self.parse_pow()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let rhs = self.parse_pow()?;
                    if rhs.abs() < 1e-12 {
                        return None;
                    }
                    lhs /= rhs;
                }
                Some(b'%') => {
                    self.pos += 1;
                    let rhs = self.parse_pow()?;
                    if rhs.abs() < 1e-12 {
                        return None;
                    }
                    lhs %= rhs;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_pow(&mut self) -> Option<f64> {
        let base = self.parse_unary()?;
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'^') {
            self.pos += 1;
            let exp = self.parse_pow()?;
            Some(base.powf(exp))
        } else {
            Some(base)
        }
    }

    fn parse_unary(&mut self) -> Option<f64> {
        self.skip_ws();
        match self.bytes.get(self.pos).copied() {
            Some(b'-') => {
                self.pos += 1;
                Some(-self.parse_unary()?)
            }
            Some(b'+') => {
                self.pos += 1;
                self.parse_unary()
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'(') {
            self.pos += 1;
            let v = self.parse_expr()?;
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b')') {
                return None;
            }
            self.pos += 1;
            return Some(v);
        }
        let rest = std::str::from_utf8(&self.bytes[self.pos..]).ok()?;
        if rest.to_ascii_lowercase().starts_with("sqrt(") {
            self.pos += 4;
            let inner = self.parse_primary()?;
            return (inner >= 0.0).then(|| inner.sqrt());
        }
        if rest.to_ascii_lowercase().starts_with("pi") {
            self.pos += 2;
            return Some(std::f64::consts::PI);
        }
        let start = self.pos;
        let mut seen_dot = false;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_digit() {
                self.pos += 1;
            } else if b == b'.' && !seen_dot {
                seen_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return None;
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()?
            .parse::<f64>()
            .ok()
    }
}

fn eval_math_expr(s: &str) -> Option<f64> {
    let mut p = MathParser {
        bytes: s.as_bytes(),
        pos: 0,
    };
    let val = p.parse_expr()?;
    p.skip_ws();
    (p.pos == p.bytes.len()).then_some(val)
}

fn detect_code_or_json(s: &str) -> Option<SmartClipKind> {
    if (s.starts_with('{') && s.ends_with('}')) || (s.starts_with('[') && s.ends_with(']')) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(s) {
            let pretty = serde_json::to_string_pretty(&val).ok();
            return Some(SmartClipKind::CodeJson {
                lang: "JSON",
                pretty_json: pretty,
            });
        }
    }
    let has_newline = s.contains('\n');
    let low = s.to_ascii_lowercase();
    if s.contains("fn ") && (s.contains("->") || s.contains("let ") || has_newline) {
        return Some(SmartClipKind::CodeJson { lang: "Rust", pretty_json: None });
    }
    if (s.contains("def ") || s.contains("import ")) && has_newline {
        return Some(SmartClipKind::CodeJson { lang: "Python", pretty_json: None });
    }
    if (s.contains("const ") || s.contains("function ") || s.contains("=>")) && (has_newline || s.contains(';')) {
        return Some(SmartClipKind::CodeJson { lang: "JS/TS", pretty_json: None });
    }
    if (low.starts_with("select ") || low.starts_with("insert ") || low.starts_with("create table ")) && low.contains("from ") {
        return Some(SmartClipKind::CodeJson { lang: "SQL", pretty_json: None });
    }
    if s.starts_with('<') && s.contains("</") && s.ends_with('>') {
        return Some(SmartClipKind::CodeJson { lang: "HTML", pretty_json: None });
    }
    if has_newline && (s.contains('{') && s.contains('}') || s.contains(';')) {
        return Some(SmartClipKind::CodeJson { lang: "CODE", pretty_json: None });
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ClipboardPayload {
    Text(String),
    Image(ImageAttachment),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: u64,
    pub payload: ClipboardPayload,
    pub time_label: String,
    pub preview: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub created_epoch_secs: u64,
    #[serde(default)]
    pub url_meta: Option<UrlPreviewMeta>,
    #[serde(skip)]
    pub cached_smart_kind: SmartClipKind,
}

pub struct ClipboardHistory {
    pub items: VecDeque<ClipboardEntry>,
    next_id: u64,
    pub suppress_next_update: bool,
    pub last_captured_seq: u32,
    last_content_hash: Option<[u8; 32]>,
    persist_path: Option<PathBuf>,
}

impl ClipboardHistory {
    pub fn new() -> Self {
        let p = pinned_clipboard_file_path();
        let mut hist = Self {
            items: VecDeque::with_capacity(28),
            next_id: 1,
            suppress_next_update: false,
            last_captured_seq: 0,
            last_content_hash: None,
            persist_path: Some(p.clone()),
        };
        hist.load_pinned_from(&p);
        hist
    }

    #[inline]
    pub fn should_skip_sequence(&self, seq: u32) -> bool {
        seq != 0 && seq == self.last_captured_seq
    }

    #[cfg(test)]
    pub fn new_ephemeral() -> Self {
        Self {
            items: VecDeque::new(),
            next_id: 1,
            suppress_next_update: false,
            last_captured_seq: 0,
            last_content_hash: None,
            persist_path: None,
        }
    }

    pub fn load_pinned_from(&mut self, path: &Path) {
        let Ok(raw) = fs::read_to_string(path) else {
            return;
        };
        let Ok(mut entries) = serde_json::from_str::<Vec<ClipboardEntry>>(&raw) else {
            return;
        };
        for e in &mut entries {
            e.pinned = true;
            e.id = self.next_id;
            self.next_id += 1;
            e.refresh_smart_kind();
        }
        let n = entries.len();
        self.items = entries.into_iter().collect();
        if n > 0 {
            logger::info(&format!("[clipboard] loaded {n} pinned item(s)"));
        }
    }

    pub fn save_pinned_to(&self, path: &Path) {
        let pinned: Vec<ClipboardEntry> = self.items.iter().filter(|e| e.pinned).cloned().collect();
        if let Ok(json) = serde_json::to_string_pretty(&pinned) {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(path, json);
        }
    }

    pub fn clear(&mut self) {
        let before = self.items.len();
        self.items.retain(|e| e.pinned);
        let removed = before.saturating_sub(self.items.len());
        logger::event(&format!(
            "[clipboard] cleared {removed} unpinned items (kept {} pinned)",
            self.items.len()
        ));
    }

    pub fn remove_by_id(&mut self, id: u64) {
        let was_pinned = self.items.iter().any(|e| e.id == id && e.pinned);
        self.items.retain(|e| e.id != id);
        if was_pinned {
            if let Some(p) = &self.persist_path {
                self.save_pinned_to(p);
            }
        }
    }

    pub fn toggle_pin(&mut self, id: u64) -> Option<bool> {
        let pos = self.items.iter().position(|e| e.id == id)?;
        let mut entry = self.items.remove(pos)?;
        entry.pinned = !entry.pinned;
        let new_state = entry.pinned;
        if new_state {
            // Lock pinned items at top (right after earlier pinned items, or at front)
            let insert_at = self.items.iter().position(|e| !e.pinned).unwrap_or(self.items.len());
            self.items.insert(insert_at, entry);
        } else {
            // Unpinning places right at top of unpinned section
            let insert_at = self.items.iter().position(|e| !e.pinned).unwrap_or(self.items.len());
            self.items.insert(insert_at, entry);
        }
        self.enforce_limits();
        if let Some(p) = &self.persist_path {
            self.save_pinned_to(p);
        }
        logger::event(&format!("[clipboard] toggled pin #{id} -> pinned={new_state}"));
        Some(new_state)
    }

    /// Inserts or promotes `txt` as a pinned snippet in clipboard history and persists `pinned_clipboard.json`.
    pub fn pin_text_snippet(&mut self, hwnd: HWND, txt: &str) -> bool {
        let trimmed = txt.trim();
        if trimmed.is_empty() {
            return false;
        }
        if let Some(pos) = self.items.iter().position(|e| {
            matches!(&e.payload, ClipboardPayload::Text(s) if s == txt)
        }) {
            let id = self.items[pos].id;
            if !self.items[pos].pinned {
                let _ = self.toggle_pin(id);
            }
            return true;
        }
        let bounded: String = if txt.len() > 64 * 1024 {
            txt.chars().take(65_536).collect()
        } else {
            txt.to_string()
        };
        let id = self.next_id;
        self.next_id += 1;
        let preview = bounded
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(120)
            .collect();
        let mut entry = ClipboardEntry {
            id,
            payload: ClipboardPayload::Text(bounded),
            time_label: current_short_time(),
            preview,
            pinned: true,
            created_epoch_secs: now_epoch_secs(),
            url_meta: None,
            cached_smart_kind: SmartClipKind::Plain,
        };
        entry.refresh_smart_kind();
        if let SmartClipKind::Url { url, is_email: false, .. } = &entry.cached_smart_kind {
            if !hwnd.0.is_null() {
                spawn_fetch_url_preview(hwnd.0 as usize, id, url.clone());
            }
        }
        self.items.push_front(entry);
        let p = pinned_clipboard_file_path();
        if !p.as_os_str().is_empty() {
            self.save_pinned_to(&p);
        }
        true
    }

    pub fn push_url_entry(&mut self, url: &str) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut entry = ClipboardEntry {
            id,
            payload: ClipboardPayload::Text(url.to_string()),
            time_label: current_short_time(),
            preview: url.to_string(),
            pinned: false,
            created_epoch_secs: now_epoch_secs(),
            url_meta: None,
            cached_smart_kind: SmartClipKind::Plain,
        };
        entry.refresh_smart_kind();
        self.push_unpinned(entry);
        id
    }

    pub fn push_unpinned(&mut self, entry: ClipboardEntry) {
        let insert_at = self.items.iter().position(|e| !e.pinned).unwrap_or(self.items.len());
        self.items.insert(insert_at, entry);
        self.enforce_limits();
    }

    pub fn push_text_snippet(&mut self, txt: &str) {
        let trimmed = txt.trim();
        if trimmed.is_empty() {
            return;
        }
        let bounded: String = if txt.len() > 64 * 1024 {
            txt.chars().take(65_536).collect()
        } else {
            txt.to_string()
        };
        let id = self.next_id;
        self.next_id += 1;
        let preview = bounded
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(120)
            .collect();
        let mut entry = ClipboardEntry {
            id,
            payload: ClipboardPayload::Text(bounded),
            time_label: current_short_time(),
            preview,
            pinned: false,
            created_epoch_secs: now_epoch_secs(),
            url_meta: None,
            cached_smart_kind: SmartClipKind::Plain,
        };
        entry.refresh_smart_kind();
        self.push_unpinned(entry);
    }

    pub fn record_captured_image(&mut self, img: ImageAttachment) -> bool {
        let img = clipboard::downscale_image_if_needed(img, 6 * 1024 * 1024, 2560);
        if img.bytes.is_empty() || img.bytes.len() > 6 * 1024 * 1024 {
            return false;
        }
        let hash = crate::widgets::phone_drop::clipboard_fingerprint_sha256(&img.bytes);
        if self.last_content_hash.as_ref() == Some(&hash) {
            return false;
        }
        let first_unpinned = self.items.iter().find(|e| !e.pinned);
        if let Some(ClipboardEntry {
            payload: ClipboardPayload::Image(prev),
            ..
        }) = first_unpinned
        {
            if prev.bytes.len() == img.bytes.len() && prev.bytes == img.bytes {
                self.last_content_hash = Some(hash);
                return false;
            }
        }
        if self.items.iter().any(|e| {
            e.pinned && matches!(&e.payload, ClipboardPayload::Image(prev) if prev.bytes == img.bytes)
        }) {
            self.last_content_hash = Some(hash);
            return false;
        }
        let id = self.next_id;
        self.next_id += 1;
        let preview = if img.width > 0 && img.height > 0 {
            format!("Image ({}×{})", img.width, img.height)
        } else {
            img.label.clone()
        };
        self.push_unpinned(ClipboardEntry {
            id,
            payload: ClipboardPayload::Image(img),
            time_label: current_short_time(),
            preview,
            pinned: false,
            created_epoch_secs: now_epoch_secs(),
            url_meta: None,
            cached_smart_kind: SmartClipKind::Plain,
        });
        self.last_content_hash = Some(hash);
        logger::event(&format!("[clipboard] captured image #{id}"));
        true
    }

    pub fn record_captured_text(&mut self, hwnd: HWND, txt: String) -> bool {
        let trimmed = txt.trim();
        if trimmed.is_empty() {
            return false;
        }
        let hash = crate::widgets::phone_drop::clipboard_fingerprint_sha256(txt.as_bytes());
        if self.items.iter().any(|e| {
            e.pinned && matches!(&e.payload, ClipboardPayload::Text(s) if s == &txt)
        }) {
            self.last_content_hash = Some(hash);
            return false;
        }
        if let Some(ClipboardEntry {
            payload: ClipboardPayload::Text(prev),
            ..
        }) = self.items.iter().find(|e| !e.pinned)
        {
            if prev == &txt {
                self.last_content_hash = Some(hash);
                return false;
            }
        }
        // Deduplicate earlier unpinned identical text entry by promoting it to top of unpinned list
        self.items.retain(|e| {
            e.pinned || !matches!(&e.payload, ClipboardPayload::Text(s) if s == &txt)
        });

        let bounded = if txt.len() > 64 * 1024 {
            txt.chars().take(65_536).collect()
        } else {
            txt
        };
        let id = self.next_id;
        self.next_id += 1;
        let preview = bounded
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(120)
            .collect();

        let mut entry = ClipboardEntry {
            id,
            payload: ClipboardPayload::Text(bounded),
            time_label: current_short_time(),
            preview,
            pinned: false,
            created_epoch_secs: now_epoch_secs(),
            url_meta: None,
            cached_smart_kind: SmartClipKind::Plain,
        };
        entry.refresh_smart_kind();
        if let SmartClipKind::Url { url, is_email: false, .. } = &entry.cached_smart_kind {
            if !hwnd.0.is_null() {
                spawn_fetch_url_preview(hwnd.0 as usize, id, url.clone());
            }
        }
        self.push_unpinned(entry);
        self.last_content_hash = Some(hash);
        logger::event(&format!("[clipboard] captured text #{id}"));
        true
    }

    pub fn capture_current(&mut self, hwnd: HWND, ignore_passwords: bool) -> bool {
        let seq = clipboard::get_clipboard_sequence_number();
        if self.suppress_next_update {
            self.suppress_next_update = false;
            self.last_captured_seq = seq;
            return false;
        }
        if self.should_skip_sequence(seq) {
            return false;
        }
        if ignore_passwords && should_ignore_sensitive_clipboard(hwnd) {
            self.last_captured_seq = seq;
            logger::event("[clipboard] skipped sensitive/password-manager clipboard entry");
            return false;
        }

        // Prefer image capture if clipboard holds an image, else UTF-8 text.
        match clipboard::read_image_checked(hwnd) {
            clipboard::ClipboardReadResult::Found(img) => {
                self.last_captured_seq = seq;
                return self.record_captured_image(img);
            }
            clipboard::ClipboardReadResult::Locked => {
                logger::warn("[clipboard] clipboard locked during image read; will retry on poll");
                return false;
            }
            clipboard::ClipboardReadResult::Empty => {}
        }

        match clipboard::read_text_checked(hwnd) {
            clipboard::ClipboardReadResult::Found(txt) => {
                self.last_captured_seq = seq;
                return self.record_captured_text(hwnd, txt);
            }
            clipboard::ClipboardReadResult::Locked => {
                logger::warn("[clipboard] clipboard locked during text read; will retry on poll");
                return false;
            }
            clipboard::ClipboardReadResult::Empty => {
                self.last_captured_seq = seq;
            }
        }

        false
    }

    pub fn restore_item(&mut self, hwnd: HWND, id: u64) -> Option<ClipboardEntry> {
        let entry = self.items.iter().find(|e| e.id == id)?.clone();
        self.suppress_next_update = true;
        match &entry.payload {
            ClipboardPayload::Text(txt) => {
                if clipboard::write_text(hwnd, txt).is_ok() {
                    logger::event(&format!("[clipboard] restored text #{id}"));
                    return Some(entry);
                }
            }
            ClipboardPayload::Image(img) => {
                if clipboard::write_image(hwnd, img).is_ok() {
                    logger::event(&format!("[clipboard] restored image #{id}"));
                    return Some(entry);
                }
            }
        }
        self.suppress_next_update = false;
        None
    }

    pub fn enforce_limits(&mut self) {
        // Keep ALL pinned entries forever; enforce limits strictly on unpinned items
        while self.items.iter().filter(|e| !e.pinned).count() > 24 {
            if let Some(last_unpinned) = self.items.iter().rposition(|e| !e.pinned) {
                self.items.remove(last_unpinned);
            } else {
                break;
            }
        }
        let mut unpinned_imgs = 0usize;
        self.items.retain(|e| {
            if e.pinned {
                return true;
            }
            match &e.payload {
                ClipboardPayload::Image(_) => {
                    unpinned_imgs += 1;
                    unpinned_imgs <= 8
                }
                ClipboardPayload::Text(_) => true,
            }
        });
    }
}

fn current_short_time() -> String {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let h12 = match st.wHour % 12 {
        0 => 12,
        v => v,
    };
    let ap = if st.wHour >= 12 { "PM" } else { "AM" };
    format!("{}:{:02} {}", h12, st.wMinute, ap)
}

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn parse_http_parts(raw: &str) -> Option<(bool, String, u16, String)> {
    let trimmed = raw.trim();
    let (secure, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };
    let (authority, path_raw) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = if let Some((h, p)) = authority.split_once(':') {
        (h.to_string(), p.parse::<u16>().unwrap_or(if secure { 443 } else { 80 }))
    } else {
        (authority.to_string(), if secure { 443 } else { 80 })
    };
    if host.is_empty() {
        return None;
    }
    Some((secure, host, port, path_raw.to_string()))
}

fn winhttp_get_bytes(secure: bool, host: &str, port: u16, path: &str, max_bytes: usize) -> Option<Vec<u8>> {
    unsafe {
        let agent = to_wide_z("Nens/2.0");
        let h_session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(h_session, 2500, 2500, 2500, 3500);
        let host_w = to_wide_z(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), port, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }
        let verb_w = to_wide_z("GET");
        let path_w = to_wide_z(path);
        let flags = if secure { WINHTTP_FLAG_SECURE } else { Default::default() };
        let h_req = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_req.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }
        let mut out_opt = None;
        if WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(h_req, std::ptr::null_mut()).is_ok()
        {
            let mut status: u32 = 0;
            let mut slen = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                h_req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut _ as *mut _),
                &mut slen,
                std::ptr::null_mut(),
            );
            if (200..400).contains(&status) {
                let mut out = Vec::new();
                while out.len() < max_bytes {
                    let mut avail: u32 = 0;
                    if WinHttpQueryDataAvailable(h_req, &mut avail).is_err() || avail == 0 {
                        break;
                    }
                    let want = (avail as usize).min(max_bytes - out.len());
                    let mut chunk = vec![0u8; want];
                    let mut read: u32 = 0;
                    if WinHttpReadData(
                        h_req,
                        chunk.as_mut_ptr() as *mut _,
                        want as u32,
                        &mut read,
                    )
                    .is_err()
                        || read == 0
                    {
                        break;
                    }
                    out.extend_from_slice(&chunk[..read as usize]);
                }
                out_opt = Some(out);
            }
        }
        let _ = WinHttpCloseHandle(h_req);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);
        out_opt
    }
}

fn extract_html_title(html: &str) -> Option<String> {
    let low = html.to_ascii_lowercase();
    let start = low.find("<title")?;
    let gt = low[start..].find('>')? + start + 1;
    let end = low[gt..].find("</title>")? + gt;
    let raw = html.get(gt..end)?.trim();
    let clean = raw
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let clipped: String = clean.chars().take(72).collect();
    if clipped.is_empty() {
        None
    } else {
        Some(clipped)
    }
}

pub fn spawn_fetch_url_preview(hwnd_raw: usize, entry_id: u64, url: String) {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return;
    }
    std::thread::spawn(move || {
        let Some((secure, host, port, path)) = parse_http_parts(&url) else {
            return;
        };
        let domain = host.trim_start_matches("www.").to_string();
        let html_title = winhttp_get_bytes(secure, &host, port, &path, 48 * 1024)
            .and_then(|b| extract_html_title(&String::from_utf8_lossy(&b)))
            .unwrap_or_else(|| domain.clone());
        let fav = winhttp_get_bytes(secure, &host, port, "/favicon.ico", 32 * 1024)
            .filter(|b| b.len() >= 16);
        let meta = UrlPreviewMeta {
            title: html_title,
            domain,
            favicon_bytes: fav,
        };
        if let Ok(mut g) = url_meta_box().lock() {
            g.push(UrlMetaUpdate { entry_id, meta });
        }
        unsafe {
            let hwnd = HWND(hwnd_raw as _);
            if !hwnd.is_invalid() {
                let _ = PostMessageW(Some(hwnd), WM_APP_CLIP_URL_META, WPARAM(0), LPARAM(0));
            }
        }
    });
}

/// Returns `true` when `exe_name` belongs to a known password manager (case-insensitive).
#[must_use]
pub fn is_password_manager_exe(exe_name: &str) -> bool {
    let base = exe_name
        .trim()
        .trim_matches('"')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let stem = base.strip_suffix(".exe").unwrap_or(&base);
    matches!(
        stem,
        "bitwarden" | "1password" | "keepass" | "keepassxc" | "lastpass" | "dashlane"
    )
}

/// Evaluates Windows OS clipboard exclusion format states:
/// - Presence of `ExcludeClipboardContentFromMonitorProcessing` or `Clipboard Viewer Ignore`
/// - Explicit `DWORD == 0` in `CanIncludeInClipboardHistory` or `CanUploadToCloudClipboard`
#[must_use]
pub fn should_skip_os_exclusion_flags(
    has_exclude_monitor: bool,
    has_viewer_ignore: bool,
    can_include_history_dword: Option<u32>,
    can_upload_cloud_dword: Option<u32>,
) -> bool {
    has_exclude_monitor
        || has_viewer_ignore
        || can_include_history_dword == Some(0)
        || can_upload_cloud_dword == Some(0)
}

fn reg_fmt_once(name: &str) -> u32 {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) }
}

/// Inspects current Windows clipboard for OS privacy/exclusion markers.
pub fn is_clipboard_excluded_by_os(hwnd: HWND) -> bool {
    static FMTS: OnceLock<(u32, u32, u32, u32)> = OnceLock::new();
    let (fmt_excl_mon, fmt_viewer_ign, fmt_can_hist, fmt_can_cloud) = *FMTS.get_or_init(|| {
        (
            reg_fmt_once("ExcludeClipboardContentFromMonitorProcessing"),
            reg_fmt_once("Clipboard Viewer Ignore"),
            reg_fmt_once("CanIncludeInClipboardHistory"),
            reg_fmt_once("CanUploadToCloudClipboard"),
        )
    });
    unsafe {
        let has_excl = fmt_excl_mon != 0 && IsClipboardFormatAvailable(fmt_excl_mon).is_ok();
        let has_ign = fmt_viewer_ign != 0 && IsClipboardFormatAvailable(fmt_viewer_ign).is_ok();
        if has_excl || has_ign {
            return true;
        }
        let check_hist = fmt_can_hist != 0 && IsClipboardFormatAvailable(fmt_can_hist).is_ok();
        let check_cloud = fmt_can_cloud != 0 && IsClipboardFormatAvailable(fmt_can_cloud).is_ok();
        if !check_hist && !check_cloud {
            return false;
        }
        if clipboard::open_clipboard_with_retry(hwnd).is_err() {
            return false;
        }
        let read_dword = |fmt: u32| -> Option<u32> {
            let h = GetClipboardData(fmt).ok()?;
            let hg = windows::Win32::Foundation::HGLOBAL(h.0);
            if GlobalSize(hg) < 4 {
                return None;
            }
            let ptr = GlobalLock(hg);
            if ptr.is_null() {
                return None;
            }
            let val = *(ptr as *const u32);
            let _ = GlobalUnlock(hg);
            Some(val)
        };
        let hist_dw = if check_hist { read_dword(fmt_can_hist) } else { None };
        let cloud_dw = if check_cloud { read_dword(fmt_can_cloud) } else { None };
        let _ = CloseClipboard();
        should_skip_os_exclusion_flags(has_excl, has_ign, hist_dw, cloud_dw)
    }
}

/// Returns `true` when foreground is a supported browser whose active tab/popup title belongs
/// to a known password manager extension (Bitwarden, 1Password, KeePass, LastPass, Dashlane, Proton Pass).
#[must_use]
pub fn is_browser_pm_window(exe_name: &str, window_title: &str) -> bool {
    let base = exe_name
        .trim()
        .trim_matches('"')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let stem = base.strip_suffix(".exe").unwrap_or(&base);
    let is_browser = matches!(
        stem,
        "chrome" | "msedge" | "firefox" | "brave" | "arc" | "opera" | "vivaldi" | "chromium"
    );
    if !is_browser {
        return false;
    }
    let low_t = window_title.to_ascii_lowercase();
    const PM_TOKENS: [&str; 8] = [
        "bitwarden",
        "1password",
        "keepass",
        "lastpass",
        "dashlane",
        "proton pass",
        "enpass",
        "roboform",
    ];
    PM_TOKENS.iter().any(|tok| low_t.contains(tok))
}

/// Extracts a 4-8 digit 2FA / OTP verification code from copied clipboard text, avoiding URLs,
/// plain years, phone numbers, and multi-paragraph blobs.
#[must_use]
pub fn extract_otp_code(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.len() < 4 || trimmed.len() > 180 || trimmed.lines().count() > 3 {
        return None;
    }
    let low = trimmed.to_ascii_lowercase();
    if low.contains("http://") || low.contains("https://") || low.contains("www.") {
        return None;
    }
    if trimmed.starts_with('+')
        || trimmed.contains('$')
        || trimmed.contains('€')
        || trimmed.contains('£')
    {
        return None;
    }
    let compact_only: String = trimmed
        .chars()
        .filter(|&c| !c.is_ascii_whitespace() && c != '-')
        .collect();
    let all_digits = !compact_only.is_empty() && compact_only.chars().all(|c| c.is_ascii_digit());
    if all_digits {
        let len = compact_only.len();
        if (6..=8).contains(&len) && !compact_only.chars().all(|c| c == compact_only.chars().next().unwrap()) {
            return Some(compact_only);
        }
        return None;
    }

    const CONTEXT_KEYS: [&str; 12] = [
        "otp", "code", "verif", "2fa", "two-factor", "passcode", "pin", "auth", "login",
        "رمز", "تحقق", "تأكيد",
    ];
    if !CONTEXT_KEYS.iter().any(|k| low.contains(k)) && !CONTEXT_KEYS.iter().any(|k| trimmed.contains(k)) {
        return None;
    }
    // Scan whitespace-separated tokens (also allowing `123-456`)
    for raw_tok in trimmed.split(|c: char| c.is_ascii_whitespace() || matches!(c, ':' | ',' | '.' | ';' | '!' | '(' | ')' | '[' | ']' | '"' | '\'')) {
        if raw_tok.is_empty() {
            continue;
        }
        let cleaned: String = raw_tok.chars().filter(|&c| c != '-').collect();
        if (4..=8).contains(&cleaned.len()) && cleaned.chars().all(|c| c.is_ascii_digit()) {
            return Some(cleaned);
        }
    }
    None
}

/// Strips common referral/tracking query parameters (`utm_*`, `fbclid`, `gclid`, `mc_cid`, etc.)
/// from a URL while preserving functional query parameters.
#[must_use]
pub fn clean_tracking_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let Some((base_and_q, frag)) = trimmed.split_once('#').map_or(Some((trimmed, None)), |(a, b)| Some((a, Some(b)))) else {
        return trimmed.to_string();
    };
    let Some((base, query)) = base_and_q.split_once('?') else {
        return trimmed.to_string();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let key = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
            !(key.starts_with("utm_")
                || matches!(
                    key.as_str(),
                    "fbclid" | "gclid" | "dclid" | "gbraid" | "wbraid" | "mc_cid" | "mc_eid"
                        | "igshid" | "si" | "ref_src" | "ref_url" | "spm" | "yclid"
                ))
        })
        .collect();
    let mut out = base.to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// Checks OS clipboard exclusion markers and whether the foreground window is a password manager
/// (standalone `.exe` OR browser extension tab/popup).
pub fn should_ignore_sensitive_clipboard(hwnd: HWND) -> bool {
    if is_clipboard_excluded_by_os(hwnd) {
        return true;
    }
    let fg = unsafe { GetForegroundWindow() };
    let exe = crate::win32::fullscreen::read_window_process_exe(fg).unwrap_or_default();
    if is_password_manager_exe(&exe) {
        return true;
    }
    if !fg.is_invalid() {
        let mut buf = [0u16; 512];
        let len = unsafe { GetWindowTextW(fg, &mut buf) };
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if is_browser_pm_window(&exe, &title) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_text(id: u64, txt: &str, pinned: bool) -> ClipboardEntry {
        let mut e = ClipboardEntry {
            id,
            payload: ClipboardPayload::Text(txt.into()),
            time_label: "1:00 AM".into(),
            preview: txt.into(),
            pinned,
            created_epoch_secs: 0,
            url_meta: None,
            cached_smart_kind: SmartClipKind::Plain,
        };
        e.refresh_smart_kind();
        e
    }

    #[test]
    fn pinned_items_stay_at_top_and_survive_eviction_and_clear() {
        let mut hist = ClipboardHistory::new_ephemeral();
        let p_id = 1;
        hist.items.push_back(mk_text(p_id, "pinned secret snippet", false));
        hist.next_id = 2;
        assert_eq!(hist.toggle_pin(p_id), Some(true));

        // Push 30 unpinned entries -> pinned stays at index 0 and never evicted
        for i in 0..30 {
            let nid = hist.next_id;
            hist.next_id += 1;
            hist.push_unpinned(mk_text(nid, &format!("copy #{i}"), false));
        }
        assert!(hist.items[0].pinned);
        assert_eq!(hist.items[0].preview, "pinned secret snippet");
        assert_eq!(hist.items.iter().filter(|e| !e.pinned).count(), 24);

        // Clear unpinned preserves pinned
        hist.clear();
        assert_eq!(hist.items.len(), 1);
        assert!(hist.items[0].pinned);

        // Round-trip save/load pinned file
        let tmp = std::env::temp_dir().join("mynotch_test_pinned_clip.json");
        hist.save_pinned_to(&tmp);
        let mut hist2 = ClipboardHistory::new_ephemeral();
        hist2.load_pinned_from(&tmp);
        let _ = fs::remove_file(&tmp);
        assert_eq!(hist2.items.len(), 1);
        assert!(hist2.items[0].pinned);
        assert_eq!(hist2.items[0].preview, "pinned secret snippet");
    }

    #[test]
    fn smart_clipboard_detects_color_math_unit_url_and_json() {
        match classify_smart_text("#3B82F6") {
            SmartClipKind::Color { rgb, rgb_str, .. } => {
                assert_eq!(rgb, [59, 130, 246]);
                assert_eq!(rgb_str, "rgb(59, 130, 246)");
            }
            other => panic!("expected Color, got {other:?}"),
        }
        match classify_smart_text("125 * 48") {
            SmartClipKind::MathResult { result, .. } => assert_eq!(result, "6000"),
            other => panic!("expected MathResult, got {other:?}"),
        }
        match classify_smart_text("200 km to miles") {
            SmartClipKind::MathResult { badge, result } => {
                assert_eq!(badge, "UNIT");
                assert!(result.starts_with("124.274"), "got {result}");
            }
            other => panic!("expected Unit conversion, got {other:?}"),
        }
        match classify_smart_text("https://www.youtube.com/watch?v=dQw4w9WgXcQ") {
            SmartClipKind::Url { badge, .. } => assert_eq!(badge, "YOUTUBE"),
            other => panic!("expected Url, got {other:?}"),
        }
        match classify_smart_text(r#"{"name":"Nens","ok":true}"#) {
            SmartClipKind::CodeJson { lang, pretty_json } => {
                assert_eq!(lang, "JSON");
                assert!(pretty_json.unwrap().contains('\n'));
            }
            other => panic!("expected JSON, got {other:?}"),
        }
    }
}
