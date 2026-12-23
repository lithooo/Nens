//! Keyboard-first Command Palette & Quick Launcher (`Alt+Space`):
//! 1) Safe pure-Rust arithmetic evaluator (`1450 * 0.15` -> `= 217.5`)
//! 2) Built-in Nens quick actions
//! 3) Settings Studio jump index (`SETTING_SEARCH_INDEX`)
//! 4) Background-indexed Start Menu `.lnk` Windows applications

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL};

use crate::config::PageId;
use crate::logger;
use crate::win32::settings_window::{SettingsSection, SETTING_SEARCH_INDEX};

pub const WM_APP_CMD_PALETTE_INDEX_READY: u32 = 0x8000 + 91;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedApp {
    pub name: String,
    pub path: PathBuf,
    pub search_key: String,
}

static INDEXED_APPS: OnceLock<Mutex<Vec<IndexedApp>>> = OnceLock::new();
static INDEXING_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static INDEXED_READY: AtomicBool = AtomicBool::new(false);

fn apps_store() -> &'static Mutex<Vec<IndexedApp>> {
    INDEXED_APPS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn snapshot_indexed_apps() -> Vec<IndexedApp> {
    apps_store()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn ensure_apps_indexed(hwnd_raw: usize) {
    if INDEXED_READY.load(Ordering::Acquire) || INDEXING_IN_FLIGHT.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("NensAppIndexer".into())
        .spawn(move || {
            let apps = scan_start_menu_apps();
            let count = apps.len();
            if let Ok(mut g) = apps_store().lock() {
                *g = apps;
            }
            INDEXED_READY.store(true, Ordering::Release);
            INDEXING_IN_FLIGHT.store(false, Ordering::Release);
            logger::info(&format!("[cmd_palette] indexed {count} Start Menu app(s)"));
            if hwnd_raw != 0 {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd_raw as _)),
                        WM_APP_CMD_PALETTE_INDEX_READY,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        });
}

fn scan_start_menu_dir(dir: &Path, depth: usize, out: &mut Vec<IndexedApp>, seen: &mut HashSet<String>) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let path = ent.path();
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if ft.is_dir() {
            scan_start_menu_dir(&path, depth + 1, out, seen);
        } else if ft.is_file() {
            let ext_ok = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url"));
            if !ext_ok {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let clean = stem.trim();
            if clean.is_empty() {
                continue;
            }
            let key = clean.to_ascii_lowercase();
            if key.contains("uninstall")
                || key.contains("readme")
                || key.contains("help")
                || key.contains("documentation")
                || key.contains("release notes")
            {
                continue;
            }
            if seen.insert(key.clone()) {
                out.push(IndexedApp {
                    name: clean.to_string(),
                    path,
                    search_key: key,
                });
            }
        }
    }
}

pub fn scan_start_menu_apps() -> Vec<IndexedApp> {
    let mut roots = Vec::new();
    if let Some(pd) = std::env::var_os("ProgramData") {
        roots.push(
            PathBuf::from(pd)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    if let Some(ad) = std::env::var_os("APPDATA") {
        roots.push(
            PathBuf::from(ad)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for r in roots {
        if r.is_dir() {
            scan_start_menu_dir(&r, 0, &mut out, &mut seen);
        }
    }
    out.sort_by(|a, b| a.search_key.cmp(&b.search_key));
    out
}

pub fn launch_indexed_app(path: &Path) -> Result<(), String> {
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let h = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (h.0 as usize) <= 32 {
        Err(format!("Failed to launch {}", path.display()))
    } else {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteActionId {
    ToggleFocus,
    ToggleRecording,
    TakeScreenshot,
    ScreenOcr,
    OpenSettings,
    ToggleFloatMode,
    CycleTheme,
    CyclePowerMode,
    ExportProfile,
    ImportProfile,
    ShowQrGenerator,
    ToggleDnd,
    ToggleMicMute,
    LockPc,
    SleepPc,
    OpenPage(PageId),
}

struct BuiltinPaletteAction {
    id: PaletteActionId,
    title: &'static str,
    subtitle: &'static str,
    keywords: &'static str,
}

const BUILTIN_ACTIONS: &[BuiltinPaletteAction] = &[
    BuiltinPaletteAction {
        id: PaletteActionId::ToggleFocus,
        title: "Toggle Focus Timer",
        subtitle: "Start or pause your active Focus session",
        keywords: "focus pomodoro timer start pause break",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::ToggleRecording,
        title: "Start / Stop Screen Recording",
        subtitle: "Capture screen MP4 or GIF from the Notch",
        keywords: "record screen gif mp4 video capture stop",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::TakeScreenshot,
        title: "Take Screenshot (Snip & Annotate)",
        subtitle: "Capture and annotate a screen region",
        keywords: "screenshot snip capture annotate blur arrow",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::ScreenOcr,
        title: "Screen OCR (Copy Screen Text)",
        subtitle: "Extract Arabic or English text from a region",
        keywords: "ocr text copy extract screen",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::OpenSettings,
        title: "Open Settings Studio",
        subtitle: "Configure appearance, hotkeys, and widgets",
        keywords: "settings preferences studio config",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::ToggleFloatMode,
        title: "Toggle Widget Float Mode",
        subtitle: "Show pop-out triggers on Bento widget cards",
        keywords: "float detach widgets bento popout",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::CycleTheme,
        title: "Switch OLED Theme",
        subtitle: "Cycle Classic Solid Black, Pure Stealth, Monochrome Ink",
        keywords: "theme dark oled stealth monochrome",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::CyclePowerMode,
        title: "Cycle Notch Power Mode",
        subtitle: "Switch between Normal, Light, and Ultra Battery Saver",
        keywords: "power battery saver mode light ultra",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::ShowQrGenerator,
        title: "QR Code Generator (Link / Wi-Fi)",
        subtitle: "Generate a scannable OLED QR popover right in the Notch",
        keywords: "qr code wifi share phone scan",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::ExportProfile,
        title: "Export Nens Profile (.nensprofile)",
        subtitle: "Save config, widgets, calendar, and pinned clips",
        keywords: "export profile backup nensprofile save",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::ImportProfile,
        title: "Import Nens Profile (.nensprofile)",
        subtitle: "Restore a .nensprofile bundle live",
        keywords: "import profile restore load nensprofile",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::ToggleDnd,
        title: "Toggle Deep Focus DND",
        subtitle: "Mute distracting notifications in Notch and phone",
        keywords: "dnd do not disturb mute notifications quiet",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::ToggleMicMute,
        title: "Toggle System Microphone Mute",
        subtitle: "Mute or unmute your default Windows microphone",
        keywords: "mic microphone mute audio",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::LockPc,
        title: "Lock Windows PC",
        subtitle: "Lock workstation immediately",
        keywords: "lock workstation pc security",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::SleepPc,
        title: "Sleep PC",
        subtitle: "Put Windows into low-power sleep",
        keywords: "sleep suspend pc power",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::OpenPage(PageId::Music),
        title: "Go to Music Tab",
        subtitle: "Now Playing, visualizer, and synced lyrics",
        keywords: "tab music media spotify lyrics",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::OpenPage(PageId::Shelf),
        title: "Go to Shelf & Clipboard Tab",
        subtitle: "Files tray, multi-select PDF merge, clipboard, phone",
        keywords: "tab shelf files clipboard phone",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::OpenPage(PageId::Ai),
        title: "Go to Ask AI Tab",
        subtitle: "Chat or Live voice with Gemini / local AI",
        keywords: "tab ai gemini chat live",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::OpenPage(PageId::Focus),
        title: "Go to Focus Tab",
        subtitle: "Pomodoro timer, stopwatch, and 9-channel ambient audio",
        keywords: "tab focus pomodoro timer rain",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::OpenPage(PageId::Widgets),
        title: "Go to Widgets Tab",
        subtitle: "Adaptive Bento dashboard & floating widgets",
        keywords: "tab widgets vitals weather clock",
    },
    BuiltinPaletteAction {
        id: PaletteActionId::OpenPage(PageId::Calendar),
        title: "Go to Calendar Tab",
        subtitle: "Monthly grid, agenda, and .ics calendar feeds",
        keywords: "tab calendar schedule events",
    },
];

#[derive(Debug, Clone, PartialEq)]
pub enum PaletteResultKind {
    Math {
        expr: String,
        formatted: String,
    },
    Action(PaletteActionId),
    Setting {
        id: &'static str,
        section: SettingsSection,
        section_title: &'static str,
    },
    App {
        name: String,
        path: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PaletteResult {
    pub title: String,
    pub subtitle: String,
    pub badge: &'static str,
    pub score: i32,
    pub kind: PaletteResultKind,
}

// -------------------------------------------------------------------------------------------------
// Safe Pure-Rust Arithmetic Evaluator (`+`, `-`, `*`, `/`, `%`, `^`, parentheses)
// -------------------------------------------------------------------------------------------------

struct MathExprParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    saw_operator: bool,
    depth: usize,
}

impl<'a> MathExprParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut lhs = self.parse_term()?;
        while let Some(op) = self.peek() {
            if op != b'+' && op != b'-' {
                break;
            }
            self.pos += 1;
            self.saw_operator = true;
            let rhs = self.parse_term()?;
            lhs = if op == b'+' { lhs + rhs } else { lhs - rhs };
            if !lhs.is_finite() {
                return None;
            }
        }
        Some(lhs)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut lhs = self.parse_power()?;
        while let Some(op) = self.peek() {
            if !matches!(op, b'*' | b'/' | b'%') {
                break;
            }
            self.pos += 1;
            self.saw_operator = true;
            let rhs = self.parse_power()?;
            if (op == b'/' || op == b'%') && rhs.abs() < 1e-15 {
                return None;
            }
            lhs = match op {
                b'*' => lhs * rhs,
                b'/' => lhs / rhs,
                b'%' => lhs % rhs,
                _ => unreachable!(),
            };
            if !lhs.is_finite() {
                return None;
            }
        }
        Some(lhs)
    }

    fn parse_power(&mut self) -> Option<f64> {
        let base = self.parse_unary()?;
        if self.peek() == Some(b'^') {
            self.pos += 1;
            self.saw_operator = true;
            let exp = self.parse_power()?;
            let res = base.powf(exp);
            if !res.is_finite() {
                return None;
            }
            Some(res)
        } else {
            Some(base)
        }
    }

    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek()? {
            b'+' => {
                self.pos += 1;
                self.saw_operator = true;
                self.parse_unary()
            }
            b'-' => {
                self.pos += 1;
                self.saw_operator = true;
                let v = self.parse_unary()?;
                Some(-v)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        if self.depth >= 64 {
            return None;
        }
        if self.peek()? == b'(' {
            self.pos += 1;
            self.depth += 1;
            let v = self.parse_expr()?;
            self.depth -= 1;
            if self.peek()? != b')' {
                return None;
            }
            self.pos += 1;
            return Some(v);
        }
        self.skip_ws();
        let start = self.pos;
        let mut seen_digit = false;
        let mut seen_dot = false;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_digit() {
                seen_digit = true;
                self.pos += 1;
            } else if b == b'.' && !seen_dot {
                seen_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if !seen_digit || self.pos == start {
            return None;
        }
        let num = std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()?
            .parse::<f64>()
            .ok()?;
        if num.is_finite() {
            Some(num)
        } else {
            None
        }
    }
}

pub fn eval_math_expression(input: &str) -> Option<f64> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return None;
    }
    let normalized = trimmed
        .strip_prefix('=')
        .unwrap_or(trimmed)
        .replace('×', "*")
        .replace('÷', "/");
    let mut parser = MathExprParser {
        bytes: normalized.as_bytes(),
        pos: 0,
        saw_operator: false,
        depth: 0,
    };
    let val = parser.parse_expr()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() || !parser.saw_operator || !val.is_finite() {
        return None;
    }
    Some(val)
}

pub fn format_math_result(val: f64) -> String {
    if !val.is_finite() {
        return "NaN".into();
    }
    let clean = if val.abs() < 1e-12 { 0.0 } else { val };
    if (clean - clean.round()).abs() < 1e-9 && clean.abs() < 1e15 {
        format!("{}", clean.round() as i64)
    } else {
        let s = format!("{clean:.8}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn score_text_tokens(tokens: &[&str], primary: &str, secondary: &str) -> Option<i32> {
    let p = primary.to_ascii_lowercase();
    let s = secondary.to_ascii_lowercase();
    let full_query = tokens.join(" ");
    if p == full_query {
        return Some(1000);
    }
    let mut score = 0i32;
    if p.starts_with(&full_query) {
        score += 420;
    } else if p.contains(&full_query) {
        score += 260;
    }
    for &tok in tokens {
        if p == tok {
            score += 300;
        } else if p.starts_with(tok) {
            score += 180;
        } else if p.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(tok)) {
            score += 130;
        } else if p.contains(tok) {
            score += 90;
        } else if s.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(tok)) {
            score += 55;
        } else if s.contains(tok) {
            score += 30;
        } else {
            return None;
        }
    }
    Some(score)
}

pub fn search_command_palette(
    query: &str,
    apps: &[IndexedApp],
    max_results: usize,
) -> Vec<PaletteResult> {
    let max_n = max_results.max(1);
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return BUILTIN_ACTIONS
            .iter()
            .take(max_n)
            .enumerate()
            .map(|(idx, a)| PaletteResult {
                title: a.title.to_string(),
                subtitle: a.subtitle.to_string(),
                badge: "Action",
                score: 500 - idx as i32,
                kind: PaletteResultKind::Action(a.id),
            })
            .collect();
    }

    let mut results = Vec::new();
    if let Some(val) = eval_math_expression(trimmed) {
        let formatted = format_math_result(val);
        results.push(PaletteResult {
            title: format!("= {formatted}"),
            subtitle: format!("Copy result of {trimmed} to clipboard"),
            badge: "Math",
            score: 10_000,
            kind: PaletteResultKind::Math {
                expr: trimmed.to_string(),
                formatted,
            },
        });
    }

    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if !tokens.is_empty() {
        for a in BUILTIN_ACTIONS {
            let sec = format!("{} {}", a.subtitle, a.keywords);
            if let Some(sc) = score_text_tokens(&tokens, a.title, &sec) {
                results.push(PaletteResult {
                    title: a.title.to_string(),
                    subtitle: a.subtitle.to_string(),
                    badge: "Action",
                    score: sc + 120,
                    kind: PaletteResultKind::Action(a.id),
                });
            }
        }

        for entry in SETTING_SEARCH_INDEX {
            let mut kw_joined = String::with_capacity(64);
            kw_joined.push_str(entry.section_title);
            kw_joined.push(' ');
            kw_joined.push_str(entry.subtitle);
            for kw in entry.keywords {
                kw_joined.push(' ');
                kw_joined.push_str(kw);
            }
            if let Some(sc) = score_text_tokens(&tokens, entry.label, &kw_joined) {
                results.push(PaletteResult {
                    title: entry.label.to_string(),
                    subtitle: format!("{} · {}", entry.category.title(), entry.section_title),
                    badge: "Setting",
                    score: sc + 40,
                    kind: PaletteResultKind::Setting {
                        id: entry.id,
                        section: entry.category,
                        section_title: entry.section_title,
                    },
                });
            }
        }

        for app in apps {
            if let Some(sc) = score_text_tokens(&tokens, &app.name, &app.search_key) {
                results.push(PaletteResult {
                    title: app.name.clone(),
                    subtitle: "Launch Windows Application".to_string(),
                    badge: "App",
                    score: sc + 60,
                    kind: PaletteResultKind::App {
                        name: app.name.clone(),
                        path: app.path.clone(),
                    },
                });
            }
        }
    }

    results.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()))
    });
    results.truncate(max_n);
    results
}
