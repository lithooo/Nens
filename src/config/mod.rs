//! Configuration, theme selection, DPAPI API-key storage, and Windows startup integration.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::LocalFree;
use windows::Win32::Security::Cryptography::{
    BCryptGenRandom, CryptProtectData, CryptUnprotectData, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ,
};

use crate::logger::{self, redact_secret};


mod app_config;
mod io_security;
mod types;
pub use app_config::*;
pub use io_security::*;
pub use types::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeKind {
    PureStealth,
    MonochromeInk,
    #[default]
    #[serde(other)]
    ClassicSolidBlack,
}

impl ThemeKind {
    pub const ALL: [Self; 3] = [
        Self::ClassicSolidBlack,
        Self::PureStealth,
        Self::MonochromeInk,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ClassicSolidBlack => "Classic Solid Black",
            Self::PureStealth => "Pure Stealth",
            Self::MonochromeInk => "Monochrome Ink",
        }
    }

    pub fn short_desc(self) -> &'static str {
        match self {
            Self::ClassicSolidBlack => "Subtle top rim",
            Self::PureStealth => "Zero rim · Blackout",
            Self::MonochromeInk => "Crisp white ink",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::ClassicSolidBlack => "Pure #000000 OLED with subtle top specular rim highlight.",
            Self::PureStealth => "Pure #000000 OLED with zero rim, zero border, total blackout.",
            Self::MonochromeInk => "High-contrast white & slate monochrome accents with crisp 1px rim.",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NotchShapeMode {
    #[default]
    MacBookNotch,
    DynamicIsland,
    MinimalSlimCapsule,
    PermanentSplitDualPill,
    FlushTopBar,
}

#[allow(dead_code)]
impl NotchShapeMode {
    pub const ALL: [Self; 5] = [
        Self::MacBookNotch,
        Self::DynamicIsland,
        Self::MinimalSlimCapsule,
        Self::PermanentSplitDualPill,
        Self::FlushTopBar,
    ];

    /// Active silhouettes exposed in Settings Studio & Onboarding (legacy variants remain in enum for serde compatibility).
    pub const UI_OPTIONS: [Self; 3] = [
        Self::MacBookNotch,
        Self::DynamicIsland,
        Self::PermanentSplitDualPill,
    ];

    /// Gracefully maps retired legacy silhouettes (`MinimalSlimCapsule`, `FlushTopBar`) to `DynamicIsland`.
    #[inline]
    pub const fn normalize_legacy(self) -> Self {
        match self {
            Self::MinimalSlimCapsule | Self::FlushTopBar => Self::DynamicIsland,
            other => other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MacBookNotch => "Classic Notch (Attached)",
            Self::DynamicIsland => "Floating Dynamic Island",
            Self::MinimalSlimCapsule => "Minimal Slim Capsule",
            Self::PermanentSplitDualPill => "Permanent Split Dual-Pill",
            Self::FlushTopBar => "Flush Top Bar",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::MacBookNotch => "Classic",
            Self::DynamicIsland => "Floating",
            Self::MinimalSlimCapsule => "Slim Pill",
            Self::PermanentSplitDualPill => "Dual Pill",
            Self::FlushTopBar => "Flush Bar",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::MacBookNotch => "Attached to top screen bezel",
            Self::DynamicIsland => "Detached island w/ soft shadow",
            Self::MinimalSlimCapsule => "Lower-profile floating pill",
            Self::PermanentSplitDualPill => "Separated status & info pills",
            Self::FlushTopBar => "Razor-slim flat top edge bar",
        }
    }

    #[inline]
    pub const fn is_floating(self) -> bool {
        matches!(
            self,
            Self::DynamicIsland | Self::MinimalSlimCapsule | Self::PermanentSplitDualPill
        )
    }

    #[inline]
    pub const fn top_gap_dip(self) -> f32 {
        match self {
            Self::DynamicIsland | Self::PermanentSplitDualPill => 8.0,
            Self::MinimalSlimCapsule => 6.0,
            Self::MacBookNotch | Self::FlushTopBar => 0.0,
        }
    }

    #[inline]
    pub const fn has_concave_ears(self) -> bool {
        matches!(self, Self::MacBookNotch)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecTarget {
    FullScreen,
    Region,
    ActiveWindow,
}

impl Default for RecTarget {
    fn default() -> Self {
        Self::Region
    }
}

impl RecTarget {
    pub const ALL: [Self; 3] = [Self::FullScreen, Self::Region, Self::ActiveWindow];

    pub fn label(self) -> &'static str {
        match self {
            Self::FullScreen => "Full Screen",
            Self::Region => "Region",
            Self::ActiveWindow => "Active Window",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AppLanguage {
    #[default]
    En,
    Ar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecResolution {
    R480p,
    R720p,
    R1080p,
    Native,
}

impl Default for RecResolution {
    fn default() -> Self {
        Self::R1080p
    }
}

impl RecResolution {
    pub const ALL: [Self; 4] = [Self::R480p, Self::R720p, Self::R1080p, Self::Native];

    #[allow(dead_code)]
    pub fn short_label(self) -> &'static str {
        match self {
            Self::R480p => "480p",
            Self::R720p => "720p",
            Self::R1080p => "1080p",
            Self::Native => "Native",
        }
    }

    pub fn detail_label(self) -> &'static str {
        match self {
            Self::R480p => "480p (854×480)",
            Self::R720p => "720p (1280×720)",
            Self::R1080p => "1080p (1920×1080)",
            Self::Native => "Native",
        }
    }

    pub fn max_box(self) -> Option<(i32, i32)> {
        match self {
            Self::R480p => Some((854, 480)),
            Self::R720p => Some((1280, 720)),
            Self::R1080p => Some((1920, 1080)),
            Self::Native => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecFps {
    Fps24,
    Fps30,
    Fps60,
}

impl Default for RecFps {
    fn default() -> Self {
        Self::Fps60
    }
}

impl RecFps {
    pub const ALL: [Self; 3] = [Self::Fps24, Self::Fps30, Self::Fps60];

    pub fn value(self) -> u32 {
        match self {
            Self::Fps24 => 24,
            Self::Fps30 => 30,
            Self::Fps60 => 60,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecFormat {
    Mp4,
    Gif,
}

impl Default for RecFormat {
    fn default() -> Self {
        Self::Mp4
    }
}

impl RecFormat {
    pub const ALL: [Self; 2] = [Self::Mp4, Self::Gif];

    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4 (H.264)",
            Self::Gif => "GIF",
        }
    }

    #[allow(dead_code)]
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4",
            Self::Gif => "GIF",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecQuality {
    Compact,
    Balanced,
    High,
}

impl Default for RecQuality {
    fn default() -> Self {
        Self::Balanced
    }
}

impl RecQuality {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Balanced, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Balanced => "Balanced",
            Self::High => "High",
        }
    }

    pub fn bitrate_bps(self) -> u32 {
        match self {
            Self::Compact => 2_500_000,
            Self::Balanced => 5_500_000,
            Self::High => 10_000_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecorderConfig {
    #[serde(default)]
    pub target: RecTarget,
    #[serde(default)]
    pub resolution: RecResolution,
    #[serde(default)]
    pub fps: RecFps,
    #[serde(default)]
    pub format: RecFormat,
    #[serde(default = "default_rec_true")]
    pub show_cursor: bool,
    #[serde(default = "default_rec_true")]
    pub record_system_audio: bool,
    #[serde(default)]
    pub record_mic_audio: bool,
    #[serde(default = "default_rec_true")]
    pub exclude_notch: bool,
    #[serde(default = "default_rec_true")]
    pub countdown_enabled: bool,
    #[serde(default)]
    pub quality: RecQuality,
    #[serde(default = "default_rec_true")]
    pub auto_add_shelf: bool,
    #[serde(default)]
    pub max_duration_secs: u32,
    #[serde(default)]
    pub click_ripple_enabled: bool,
    #[serde(default)]
    pub audio_output_device_id: Option<String>,
    #[serde(default)]
    pub audio_input_device_id: Option<String>,
}

impl RecorderConfig {
    pub fn max_duration_label(&self) -> &'static str {
        match self.max_duration_secs {
            0 => "Unlimited",
            60 => "1 min",
            180 => "3 min",
            300 => "5 min",
            600 => "10 min",
            1800 => "30 min",
            _ => "Custom",
        }
    }
}

pub(super) fn default_rec_true() -> bool {
    true
}

impl Default for RecorderConfig {
    fn default() -> Self {
        Self {
            target: RecTarget::Region,
            resolution: RecResolution::R1080p,
            fps: RecFps::Fps60,
            format: RecFormat::Mp4,
            show_cursor: true,
            record_system_audio: true,
            record_mic_audio: false,
            exclude_notch: true,
            countdown_enabled: true,
            quality: RecQuality::Balanced,
            auto_add_shelf: true,
            max_duration_secs: 0,
            click_ripple_enabled: false,
            audio_output_device_id: None,
            audio_input_device_id: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TtsVoicePref {
    Auto,
    Female,
    Male,
}

impl Default for TtsVoicePref {
    fn default() -> Self {
        Self::Auto
    }
}

impl TtsVoicePref {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Female, Self::Male];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (Balanced)",
            Self::Female => "Warm Female",
            Self::Male => "Clear Male",
        }
    }

    pub fn gemini_voice(self) -> &'static str {
        match self {
            Self::Auto => "Kore",
            Self::Female => "Aoede",
            Self::Male => "Charon",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeySpec {
    /// Win32 MOD_* flags: MOD_ALT=1, MOD_CONTROL=2, MOD_SHIFT=4, MOD_WIN=8.
    pub modifiers: u32,
    /// Win32 virtual-key code (e.g. VK_SPACE = 0x20, 'G' = 0x47).
    pub vk: u32,
}

impl Default for HotkeySpec {
    fn default() -> Self {
        // Default: Ctrl + Alt + Space
        Self {
            modifiers: 0x0002 | 0x0001,
            vk: 0x20,
        }
    }
}

impl HotkeySpec {
    pub fn display_string(self) -> String {
        let mut parts = Vec::new();
        if (self.modifiers & 0x0002) != 0 {
            parts.push("Ctrl".to_string());
        }
        if (self.modifiers & 0x0001) != 0 {
            parts.push("Alt".to_string());
        }
        if (self.modifiers & 0x0004) != 0 {
            parts.push("Shift".to_string());
        }
        if (self.modifiers & 0x0008) != 0 {
            parts.push("Win".to_string());
        }
        parts.push(vk_label(self.vk));
        parts.join(" + ")
    }
}

pub fn vk_label(vk: u32) -> String {
    match vk {
        0x20 => "Space".into(),
        0x0D => "Enter".into(),
        0x09 => "Tab".into(),
        0xC0 => "`".into(),
        0x30..=0x39 | 0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => format!("0x{vk:02X}"),
    }
}

/// Checks `spec` against common browser/Windows shortcuts AND sibling Nens hotkeys.
/// Returns human-readable conflict labels (empty if no known conflict).
#[must_use]
pub fn detect_hotkey_conflicts(
    spec: HotkeySpec,
    siblings: &[(&str, HotkeySpec)],
    self_label: &str,
) -> Vec<String> {
    if spec.vk == 0 {
        return Vec::new();
    }
    const ALT: u32 = 0x0001;
    const CTRL: u32 = 0x0002;
    const SHIFT: u32 = 0x0004;
    const WIN: u32 = 0x0008;
    let m = spec.modifiers & 0x000F;
    let vk = spec.vk;
    let mut conflicts = Vec::new();

    if (m & WIN) != 0 {
        conflicts.push("Windows Shell Shortcut".to_string());
    } else if m == CTRL {
        match vk {
            0x54 => conflicts.push("Browser: New Tab (Ctrl+T)".into()),
            0x57 => conflicts.push("Browser: Close Tab (Ctrl+W)".into()),
            0x4E => conflicts.push("Browser: New Window (Ctrl+N)".into()),
            0x52 => conflicts.push("Browser: Reload (Ctrl+R)".into()),
            0x4C => conflicts.push("Browser: Address Bar (Ctrl+L)".into()),
            0x46 => conflicts.push("App: Find (Ctrl+F)".into()),
            0x43 => conflicts.push("System: Copy (Ctrl+C)".into()),
            0x56 => conflicts.push("System: Paste (Ctrl+V)".into()),
            0x58 => conflicts.push("System: Cut (Ctrl+X)".into()),
            0x5A => conflicts.push("System: Undo (Ctrl+Z)".into()),
            0x41 => conflicts.push("System: Select All (Ctrl+A)".into()),
            0x53 => conflicts.push("App: Save (Ctrl+S)".into()),
            0x09 => conflicts.push("Browser: Next Tab (Ctrl+Tab)".into()),
            _ => {}
        }
    } else if m == (CTRL | SHIFT) {
        match vk {
            0x54 => conflicts.push("Browser: Reopen Closed Tab (Ctrl+Shift+T)".into()),
            0x4E => conflicts.push("Browser: New Incognito Window (Ctrl+Shift+N)".into()),
            0x52 => conflicts.push("Browser: Hard Reload (Ctrl+Shift+R)".into()),
            0x49 => conflicts.push("Browser: DevTools (Ctrl+Shift+I)".into()),
            0x1B => conflicts.push("Windows: Task Manager (Ctrl+Shift+Esc)".into()),
            _ => {}
        }
    } else if m == ALT {
        match vk {
            0x44 => conflicts.push("Browser: Address Bar (Alt+D)".into()),
            0x73 => conflicts.push("Windows: Close App (Alt+F4)".into()),
            0x09 => conflicts.push("Windows: Switch Window (Alt+Tab)".into()),
            0x20 => conflicts.push("Windows: Window Menu (Alt+Space)".into()),
            _ => {}
        }
    }

    for (label, other) in siblings {
        if *label != self_label
            && other.vk != 0
            && other.vk == spec.vk
            && (other.modifiers & 0x000F) == m
        {
            conflicts.push(format!("Nens: {label}"));
        }
    }
    conflicts
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrayerConfig {
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
    /// Optional per-prayer offsets in minutes: [Fajr, Sunrise, Dhuhr, Asr, Maghrib, Isha].
    pub offsets_minutes: [i32; 6],
    pub reminders_enabled: bool,
    pub chime_enabled: bool,
    pub show_countdown_in_pill: bool,
    #[serde(default)]
    pub pre_reminder_10m_enabled: bool,
    #[serde(default)]
    pub pause_media_at_prayer: bool,
}

impl Default for PrayerConfig {
    fn default() -> Self {
        Self {
            city: "Cairo, Egypt".to_string(),
            latitude: 30.0444,
            longitude: 31.2357,
            offsets_minutes: [0; 6],
            reminders_enabled: true,
            chime_enabled: true,
            show_countdown_in_pill: true,
            pre_reminder_10m_enabled: false,
            pause_media_at_prayer: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EgyptCityPreset {
    pub name: &'static str,
    pub latitude: f64,
    pub longitude: f64,
}

pub const EGYPT_CITY_PRESETS: [EgyptCityPreset; 5] = [
    EgyptCityPreset { name: "Cairo, Egypt", latitude: 30.0444, longitude: 31.2357 },
    EgyptCityPreset { name: "Alexandria, Egypt", latitude: 31.2001, longitude: 29.9187 },
    EgyptCityPreset { name: "Giza, Egypt", latitude: 30.0131, longitude: 31.2089 },
    EgyptCityPreset { name: "Luxor, Egypt", latitude: 25.6872, longitude: 32.6396 },
    EgyptCityPreset { name: "Aswan, Egypt", latitude: 24.0889, longitude: 32.8998 },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HudConfig {
    pub volume: bool,
    pub battery: bool,
    pub brightness: bool,
    pub keyboard_layout: bool,
    pub caps_lock: bool,
    #[serde(default = "default_true")]
    pub device_connections: bool,
}

impl Default for HudConfig {
    fn default() -> Self {
        Self {
            volume: true,
            battery: true,
            brightness: true,
            keyboard_layout: true,
            caps_lock: true,
            device_connections: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiQuickActionMode {
    TranslateArabic,
    Explain,
    Summarize,
}

impl Default for AiQuickActionMode {
    fn default() -> Self {
        Self::TranslateArabic
    }
}

impl AiQuickActionMode {
    pub const ALL: [Self; 3] = [Self::TranslateArabic, Self::Explain, Self::Summarize];

    pub fn label(self) -> &'static str {
        match self {
            AiQuickActionMode::TranslateArabic => "Translate (AR/EN)",
            AiQuickActionMode::Explain => "Explain",
            AiQuickActionMode::Summarize => "Summarize",
        }
    }

    pub fn build_prompt(self, selected: &str) -> String {
        match self {
            AiQuickActionMode::TranslateArabic => format!(
                "Translate the following text accurately and naturally. If it is not Arabic, translate it into clear Arabic; if it is already Arabic, translate it into clear natural English:\n\n{selected}"
            ),
            AiQuickActionMode::Explain => format!(
                "Explain the following text or code clearly and concisely:\n\n{selected}"
            ),
            AiQuickActionMode::Summarize => format!(
                "Summarize the key points of the following text concisely:\n\n{selected}"
            ),
        }
    }
}

pub fn default_snip_hotkey() -> HotkeySpec {
    HotkeySpec {
        modifiers: 0x0002 | 0x0001, // Ctrl + Alt + X
        vk: b'X' as u32,
    }
}

pub fn default_ocr_hotkey() -> HotkeySpec {
    HotkeySpec {
        modifiers: 0x0002 | 0x0001, // Ctrl + Alt + O
        vk: b'O' as u32,
    }
}

pub fn default_quick_ai_hotkey() -> HotkeySpec {
    HotkeySpec {
        modifiers: 0x0002 | 0x0001, // Ctrl + Alt + T
        vk: b'T' as u32,
    }
}

pub fn default_recorder_hotkey() -> HotkeySpec {
    HotkeySpec {
        modifiers: 0x0002 | 0x0001, // Ctrl + Alt + R
        vk: b'R' as u32,
    }
}

pub fn default_dictation_hotkey() -> HotkeySpec {
    HotkeySpec {
        modifiers: 0x0002 | 0x0001, // Ctrl + Alt + V
        vk: b'V' as u32,
    }
}

pub fn default_translate_hotkey() -> HotkeySpec {
    HotkeySpec {
        modifiers: 0x0002 | 0x0001, // Ctrl + Alt + G
        vk: b'G' as u32,
    }
}

pub fn default_command_palette_hotkey() -> HotkeySpec {
    HotkeySpec {
        modifiers: 0x0001, // Alt + Space
        vk: 0x20,
    }
}

pub(super) fn default_focus_break_mins() -> u32 {
    5
}

pub(super) fn default_track_toast_secs() -> f32 {
    3.0
}

pub fn default_phone_drop_port() -> u16 {
    47821
}

pub fn default_phone_drop_receive_dir() -> PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Downloads").join("MyNotch").join("Received");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Generates a cryptographically strong 256-bit (64 hex chars) pairing token via `BCryptGenRandom`.
pub fn generate_pairing_token_256() -> String {
    let mut bytes = [0u8; 32];
    let ok = unsafe {
        BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG).is_ok()
    };
    if !ok {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        let mut s = (nanos as u64) ^ ((nanos >> 64) as u64) ^ (std::process::id() as u64);
        for b in &mut bytes {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *b = (s >> 40) as u8;
        }
    }
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

pub(super) fn default_virtual_cam_port() -> u16 {
    47822
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedPhoneDevice {
    #[serde(default)]
    pub phone_name: String,
    #[serde(default)]
    pub phone_lan_ip: String,
    #[serde(default)]
    pub phone_tailscale_ip: String,
    #[serde(default = "default_phone_drop_port")]
    pub phone_port: u16,
    #[serde(default)]
    pub paired_at_epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhoneDropConfig {
    #[serde(default)]
    pub pair_token: String,
    #[serde(default = "default_phone_drop_port")]
    pub listen_port: u16,
    #[serde(default)]
    pub receive_dir: String,
    #[serde(default)]
    pub paired_device: Option<PairedPhoneDevice>,
    #[serde(default)]
    pub paired_devices: Vec<PairedPhoneDevice>,
    #[serde(default)]
    pub active_device_idx: usize,
    #[serde(default)]
    pub auto_sync_clipboard_to_phone: bool,
    #[serde(default = "default_true")]
    pub phone_battery_alerts: bool,
    #[serde(default = "default_true")]
    pub phone_notifications_in_notch: bool,
    #[serde(default = "default_true")]
    pub cloudflare_tunnel_enabled: bool,
    #[serde(default)]
    pub cloudflare_named_tunnel_url: String,
    #[serde(default)]
    pub strict_lan_encryption: bool,
    #[serde(default = "default_true")]
    pub virtual_cam_enabled: bool,
    #[serde(default = "default_virtual_cam_port")]
    pub virtual_cam_port: u16,
}

impl Default for PhoneDropConfig {
    fn default() -> Self {
        Self {
            pair_token: String::new(),
            listen_port: default_phone_drop_port(),
            receive_dir: String::new(),
            paired_device: None,
            paired_devices: Vec::new(),
            active_device_idx: 0,
            auto_sync_clipboard_to_phone: false,
            phone_battery_alerts: true,
            phone_notifications_in_notch: true,
            cloudflare_tunnel_enabled: true,
            cloudflare_named_tunnel_url: String::new(),
            strict_lan_encryption: false,
            virtual_cam_enabled: true,
            virtual_cam_port: default_virtual_cam_port(),
        }
    }
}

impl PhoneDropConfig {
    pub fn effective_receive_dir(&self) -> PathBuf {
        let trimmed = self.receive_dir.trim();
        if trimmed.is_empty() {
            default_phone_drop_receive_dir()
        } else {
            let p = PathBuf::from(trimmed);
            let _ = fs::create_dir_all(&p);
            p
        }
    }

    pub fn sync_active_device(&mut self) {
        if self.paired_devices.is_empty() {
            self.active_device_idx = 0;
            self.paired_device = None;
        } else {
            if self.active_device_idx >= self.paired_devices.len() {
                self.active_device_idx = 0;
            }
            self.paired_device = Some(self.paired_devices[self.active_device_idx].clone());
        }
    }

    pub fn upsert_paired_device(&mut self, dev: PairedPhoneDevice) {
        let name_low = dev.phone_name.trim().to_ascii_lowercase();
        let existing_idx = self.paired_devices.iter().position(|d| {
            (!name_low.is_empty() && d.phone_name.trim().eq_ignore_ascii_case(&name_low))
                || (!dev.phone_lan_ip.trim().is_empty() && d.phone_lan_ip.trim() == dev.phone_lan_ip.trim())
                || (!dev.phone_tailscale_ip.trim().is_empty() && d.phone_tailscale_ip.trim() == dev.phone_tailscale_ip.trim())
        });
        match existing_idx {
            Some(idx) => {
                self.paired_devices[idx] = dev;
                self.active_device_idx = idx;
            }
            None => {
                self.paired_devices.push(dev);
                self.active_device_idx = self.paired_devices.len() - 1;
            }
        }
        self.sync_active_device();
    }

    pub fn select_active_device(&mut self, idx: usize) -> bool {
        if idx < self.paired_devices.len() {
            self.active_device_idx = idx;
            self.sync_active_device();
            true
        } else {
            false
        }
    }

    pub fn remove_paired_device(&mut self, idx: usize) -> Option<PairedPhoneDevice> {
        if idx >= self.paired_devices.len() {
            return None;
        }
        let removed = self.paired_devices.remove(idx);
        if self.active_device_idx >= self.paired_devices.len() {
            self.active_device_idx = self.paired_devices.len().saturating_sub(1);
        }
        self.sync_active_device();
        Some(removed)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TransformPreset {
    pub name: String,
    #[serde(default = "default_preset_tool")]
    pub tool: String,
    #[serde(default = "default_preset_format")]
    pub format: String,
    #[serde(default = "default_preset_quality")]
    pub quality: u8,
    #[serde(default = "default_preset_resize")]
    pub resize_pct: u32,
    #[serde(default = "default_preset_save")]
    pub save_target: String,
}

pub(super) fn default_preset_tool() -> String {
    "Compress".into()
}
pub(super) fn default_preset_format() -> String {
    "JPEG".into()
}
pub(super) fn default_preset_quality() -> u8 {
    80
}
pub(super) fn default_preset_resize() -> u32 {
    100
}
pub(super) fn default_preset_save() -> String {
    "Downloads".into()
}

pub fn default_transform_presets() -> Vec<TransformPreset> {
    vec![
        TransformPreset {
            name: "Web ready".into(),
            tool: "Compress".into(),
            format: "JPEG".into(),
            quality: 78,
            resize_pct: 75,
            save_target: "Downloads".into(),
        },
        TransformPreset {
            name: "Under 10 MB".into(),
            tool: "Compress".into(),
            format: "JPEG".into(),
            quality: 82,
            resize_pct: 100,
            save_target: "Downloads".into(),
        },
    ]
}

