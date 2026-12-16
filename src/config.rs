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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeKind {
    #[default]
    #[serde(other)]
    ClassicSolidBlack,
}

impl ThemeKind {
    pub fn label(self) -> &'static str {
        "Classic Solid Black"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NotchShapeMode {
    #[default]
    MacBookNotch,
    DynamicIsland,
}

#[allow(dead_code)]
impl NotchShapeMode {
    pub const ALL: [Self; 2] = [Self::MacBookNotch, Self::DynamicIsland];

    pub fn label(self) -> &'static str {
        match self {
            Self::MacBookNotch => "Classic Notch (Attached)",
            Self::DynamicIsland => "Floating Dynamic Island",
        }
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

fn default_rec_true() -> bool {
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

fn default_collapse_delay() -> f32 {
    3.0
}

fn default_hide_delay() -> f32 {
    4.0
}

fn default_outside_click_hide_delay() -> f32 {
    2.5
}

fn default_true() -> bool {
    true
}

pub fn default_media_ambient_glow() -> bool {
    true
}

fn default_one() -> f32 {
    1.0
}

fn default_focus_volume() -> f32 {
    0.45
}

fn default_peek_interval() -> f32 {
    30.0
}

fn default_peek_duration() -> f32 {
    4.0
}

fn default_spring_speed() -> f32 {
    0.50
}

fn default_dock_reveal_speed() -> f32 {
    1.0
}

fn default_spring_damping() -> f32 {
    1.0
}

fn default_magnetic_strength() -> f32 {
    1.46
}

fn default_snap_break_distance() -> f32 {
    57.0
}

fn default_droplet_ripple() -> f32 {
    1.07
}

fn default_specular_rim() -> f32 {
    0.0
}

fn default_corner_roundness() -> f32 {
    1.35
}

fn default_visualizer_sensitivity() -> f32 {
    1.71
}

fn default_eye_tint() -> [u8; 3] {
    [255, 255, 255]
}

fn default_hint_opacity() -> f32 {
    0.32
}

fn default_float_lyrics_max_w() -> f32 {
    606.0
}

fn default_album_liquid_intensity() -> f32 {
    0.78
}

fn default_micro_sound_vol() -> f32 {
    0.38
}

pub const EYE_TINT_PRESETS: [(&str, [u8; 3]); 5] = [
    ("White", [255, 255, 255]),
    ("Sky", [125, 211, 252]),
    ("Mint", [110, 231, 183]),
    ("Amber", [253, 214, 120]),
    ("Rose", [253, 164, 175]),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PageId {
    Music,
    Shelf,
    Ai,
    Prayer,
    #[serde(alias = "Studio")]
    Focus,
    Record,
    Mirror,
    Widgets,
}

impl PageId {
    pub const ALL: [PageId; 8] = [
        PageId::Music,
        PageId::Shelf,
        PageId::Ai,
        PageId::Prayer,
        PageId::Focus,
        PageId::Record,
        PageId::Mirror,
        PageId::Widgets,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PageId::Music => "Music",
            PageId::Shelf => "Shelf",
            PageId::Ai => "Ask AI",
            PageId::Prayer => "Prayer",
            PageId::Focus => "Focus",
            PageId::Record => "Record",
            PageId::Mirror => "Cam Mirror",
            PageId::Widgets => "Widgets",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            PageId::Music => "Now Playing, Audio Visualizer & Synced Lyrics",
            PageId::Shelf => "Drag-and-Drop File Shelf, Clipboard History & Quick Look",
            PageId::Ai => "Ask Gemini AI, Screen Snip, OCR & Voice",
            PageId::Prayer => "Egypt Prayer Times, Hijri Date, Qibla & Reminders",
            PageId::Focus => "Ambient Focus Rain, Nature Sounds & Volume Mixer",
            PageId::Record => "Region Screen & GIF Recorder with Cursor Effects",
            PageId::Mirror => "Instant Rounded Webcam Mirror Preview",
            PageId::Widgets => "Live Weather, Clock, System Vitals & Quick Actions",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageConfig {
    pub id: PageId,
    pub enabled: bool,
}

pub fn default_pages() -> Vec<PageConfig> {
    vec![
        PageConfig { id: PageId::Music, enabled: true },
        PageConfig { id: PageId::Shelf, enabled: true },
        PageConfig { id: PageId::Ai, enabled: true },
        PageConfig { id: PageId::Prayer, enabled: true },
        PageConfig { id: PageId::Focus, enabled: true },
        PageConfig { id: PageId::Record, enabled: true },
        PageConfig { id: PageId::Mirror, enabled: true },
        PageConfig { id: PageId::Widgets, enabled: true },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusSoundKind {
    #[serde(alias = "Rain")]
    RainLight,
    RainHeavy,
    #[serde(alias = "BrownNoise")]
    RainIndoor,
    #[serde(alias = "PinkNoise", alias = "WhiteNoise")]
    RainForest,
    Fireplace,
    Thunder,
    #[serde(alias = "SoftCafe")]
    Cafe,
    Ocean,
    Wind,
}

impl Default for FocusSoundKind {
    fn default() -> Self {
        Self::RainLight
    }
}

impl FocusSoundKind {
    pub const ALL: [Self; 9] = [
        Self::RainLight,
        Self::RainHeavy,
        Self::RainIndoor,
        Self::RainForest,
        Self::Fireplace,
        Self::Thunder,
        Self::Cafe,
        Self::Ocean,
        Self::Wind,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FocusSoundKind::RainLight => "Light Rain",
            FocusSoundKind::RainHeavy => "Heavy Rain",
            FocusSoundKind::RainIndoor => "Indoor Rain",
            FocusSoundKind::RainForest => "Forest Rain",
            FocusSoundKind::Fireplace => "Fireplace",
            FocusSoundKind::Thunder => "Thunder",
            FocusSoundKind::Cafe => "Warm Cafe",
            FocusSoundKind::Ocean => "Ocean Waves",
            FocusSoundKind::Wind => "Forest Wind",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::RainLight => 0,
            Self::RainHeavy => 1,
            Self::RainIndoor => 2,
            Self::RainForest => 3,
            Self::Fireplace => 4,
            Self::Thunder => 5,
            Self::Cafe => 6,
            Self::Ocean => 7,
            Self::Wind => 8,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::RainLight => "rain_light",
            Self::RainHeavy => "rain_heavy",
            Self::RainIndoor => "rain_indoor",
            Self::RainForest => "rain_forest",
            Self::Fireplace => "fireplace",
            Self::Thunder => "thunder",
            Self::Cafe => "cafe",
            Self::Ocean => "ocean",
            Self::Wind => "wind",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "rain_light" | "light rain" => Some(Self::RainLight),
            "rain_heavy" | "heavy rain" => Some(Self::RainHeavy),
            "rain_indoor" | "indoor rain" => Some(Self::RainIndoor),
            "rain_forest" | "forest rain" => Some(Self::RainForest),
            "fireplace" => Some(Self::Fireplace),
            "thunder" => Some(Self::Thunder),
            "cafe" | "warm cafe" => Some(Self::Cafe),
            "ocean" | "ocean waves" => Some(Self::Ocean),
            "wind" | "forest wind" => Some(Self::Wind),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FocusCustomMix {
    pub name: String,
    #[serde(default = "default_focus_mixer_active")]
    pub active: [bool; 9],
    #[serde(default = "default_focus_mixer_volumes")]
    pub volumes: [f32; 9],
}

pub fn default_focus_mixer_active() -> [bool; 9] {
    [true, false, false, false, false, false, false, false, false]
}

pub fn default_focus_mixer_volumes() -> [f32; 9] {
    [0.75; 9]
}

pub fn default_focus_custom_mixes() -> Vec<FocusCustomMix> {
    vec![
        FocusCustomMix {
            name: "Rainy Café".into(),
            active: [false, false, true, false, false, false, true, false, false],
            volumes: [0.75, 0.75, 0.72, 0.75, 0.75, 0.75, 0.52, 0.75, 0.75],
        },
        FocusCustomMix {
            name: "Stormy Cabin".into(),
            active: [false, false, true, false, true, true, false, false, false],
            volumes: [0.75, 0.75, 0.68, 0.75, 0.48, 0.30, 0.75, 0.75, 0.75],
        },
        FocusCustomMix {
            name: "Coastal Breeze".into(),
            active: [false, false, false, false, false, false, false, true, true],
            volumes: [0.75, 0.75, 0.75, 0.75, 0.75, 0.75, 0.75, 0.75, 0.42],
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExpandedSizePreset {
    Compact,
    Standard,
    Spacious,
}

impl Default for ExpandedSizePreset {
    fn default() -> Self {
        Self::Compact
    }
}

impl ExpandedSizePreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Standard => "Standard",
            Self::Spacious => "Spacious",
        }
    }

    pub fn all() -> [Self; 3] {
        [Self::Compact, Self::Standard, Self::Spacious]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MascotExpression {
    SoftBlink,
    DoubleBlink,
    PlayfulWink,
    HappyArcs,
    CuriousLook,
    SleepyDoze,
    SurprisedWide,
    SparkleStarry,
    ShyGlance,
    CheekySideEye,
    BouncyJoy,
    CozySquint,
    HeartGlow,
    CozyDrowsy,
    HappyBounce,
    CheekyWink,
    CuriousLookAround,
    StarburstJoy,
    ShyPeek,
    ZenCalm,
}

impl Default for MascotExpression {
    fn default() -> Self {
        Self::SoftBlink
    }
}

impl MascotExpression {
    pub const ALL: [Self; 20] = [
        Self::SoftBlink,
        Self::DoubleBlink,
        Self::PlayfulWink,
        Self::HappyArcs,
        Self::CuriousLook,
        Self::SleepyDoze,
        Self::SurprisedWide,
        Self::SparkleStarry,
        Self::ShyGlance,
        Self::CheekySideEye,
        Self::BouncyJoy,
        Self::CozySquint,
        Self::HeartGlow,
        Self::CozyDrowsy,
        Self::HappyBounce,
        Self::CheekyWink,
        Self::CuriousLookAround,
        Self::StarburstJoy,
        Self::ShyPeek,
        Self::ZenCalm,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::SoftBlink => 0,
            Self::DoubleBlink => 1,
            Self::PlayfulWink => 2,
            Self::HappyArcs => 3,
            Self::CuriousLook => 4,
            Self::SleepyDoze => 5,
            Self::SurprisedWide => 6,
            Self::SparkleStarry => 7,
            Self::ShyGlance => 8,
            Self::CheekySideEye => 9,
            Self::BouncyJoy => 10,
            Self::CozySquint => 11,
            Self::HeartGlow => 12,
            Self::CozyDrowsy => 13,
            Self::HappyBounce => 14,
            Self::CheekyWink => 15,
            Self::CuriousLookAround => 16,
            Self::StarburstJoy => 17,
            Self::ShyPeek => 18,
            Self::ZenCalm => 19,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SoftBlink => "Soft Blink",
            Self::DoubleBlink => "Double Blink",
            Self::PlayfulWink => "Playful Wink",
            Self::HappyArcs => "Happy ^ ^ Arcs",
            Self::CuriousLook => "Curious Look",
            Self::SleepyDoze => "Sleepy Doze",
            Self::SurprisedWide => "Surprised Wide",
            Self::SparkleStarry => "Sparkle Starry",
            Self::ShyGlance => "Shy Glance",
            Self::CheekySideEye => "Cheeky Side-Eye",
            Self::BouncyJoy => "Bouncy Joy",
            Self::CozySquint => "Cozy Squint",
            Self::HeartGlow => "Heart Glow",
            Self::CozyDrowsy => "Cozy Drowsy",
            Self::HappyBounce => "Happy Bounce",
            Self::CheekyWink => "Cheeky Wink",
            Self::CuriousLookAround => "Look Around",
            Self::StarburstJoy => "Starburst Joy",
            Self::ShyPeek => "Shy Peek",
            Self::ZenCalm => "Zen Calm",
        }
    }
}

pub fn default_mascot_expr_enabled() -> [bool; 20] {
    [true; 20]
}

fn deserialize_mascot_expr_enabled<'de, D>(deserializer: D) -> Result<[bool; 20], D::Error>
where
    D: serde::Deserializer<'de>,
{
    let items: Vec<bool> = Vec::deserialize(deserializer)?;
    let mut out = [true; 20];
    for (i, val) in items.into_iter().take(20).enumerate() {
        out[i] = val;
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FloatingLyricsStyle {
    ClassicGlide,
    RetroArcadePixelPop,
    LeftToRightSweep,
    KaraokeSpotlightFill,
    BlurMaterialize,
    #[default]
    KineticWavePop,
    AppleGlowCascade,
    ElasticSpringRise,
    CrispTypewriterReveal,
    BeatSpotlightPulse,
}

impl FloatingLyricsStyle {
    pub const ALL: [Self; 10] = [
        Self::ClassicGlide,
        Self::RetroArcadePixelPop,
        Self::LeftToRightSweep,
        Self::KaraokeSpotlightFill,
        Self::BlurMaterialize,
        Self::KineticWavePop,
        Self::AppleGlowCascade,
        Self::ElasticSpringRise,
        Self::CrispTypewriterReveal,
        Self::BeatSpotlightPulse,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ClassicGlide => "Classic Glide",
            Self::RetroArcadePixelPop => "Retro Arcade Pixel Pop",
            Self::LeftToRightSweep => "Left-to-Right Sweep",
            Self::KaraokeSpotlightFill => "Karaoke Spotlight Fill",
            Self::BlurMaterialize => "Blur Dissolve",
            Self::KineticWavePop => "Kinetic Wave Pop",
            Self::AppleGlowCascade => "Apple Glow Cascade",
            Self::ElasticSpringRise => "Elastic Spring Rise",
            Self::CrispTypewriterReveal => "Crisp Typewriter Reveal",
            Self::BeatSpotlightPulse => "Beat Spotlight Pulse",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::ClassicGlide => "Smooth vertical crossfade & slide",
            Self::RetroArcadePixelPop => "8-bit pixel font · chunky word pop",
            Self::LeftToRightSweep => "Soft directional gradient fade wipe",
            Self::KaraokeSpotlightFill => "Progressive highlight lyric fill",
            Self::BlurMaterialize => "Soft ghost haze sharpening to crisp",
            Self::KineticWavePop => "Staggered elastic word-by-word wave",
            Self::AppleGlowCascade => "Soft luminous word-by-word bloom",
            Self::ElasticSpringRise => "Buoyant iOS spring rise per word",
            Self::CrispTypewriterReveal => "Paced razor-sharp character reveal",
            Self::BeatSpotlightPulse => "Harmonic pulse sweep synced to line",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MotionPreset {
    FluidIos,
    Snappy,
    Silky,
    ReducedMotion,
}

impl Default for MotionPreset {
    fn default() -> Self {
        Self::FluidIos
    }
}

impl MotionPreset {
    pub fn label(self) -> &'static str {
        match self {
            MotionPreset::FluidIos => "Fluid",
            MotionPreset::Snappy => "Snappy",
            MotionPreset::Silky => "Silky",
            MotionPreset::ReducedMotion => "Reduced",
        }
    }

    pub fn all() -> [Self; 4] {
        [
            Self::FluidIos,
            Self::Snappy,
            Self::Silky,
            Self::ReducedMotion,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccentColorMode {
    AutoAlbumArt,
    Custom([u8; 3]),
}

impl Default for AccentColorMode {
    fn default() -> Self {
        Self::AutoAlbumArt
    }
}

pub const ACCENT_PRESETS: [(&str, [u8; 3]); 5] = [
    ("Indigo", [104, 138, 255]),
    ("Mint", [64, 224, 158]),
    ("Rose", [255, 114, 138]),
    ("Amber", [255, 198, 92]),
    ("Sky", [76, 208, 255]),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaBgPreset {
    MidnightIndigo,
    DeepCrimson,
    EmeraldAurora,
    WarmAmber,
    PureOledBlack,
}

impl MediaBgPreset {
    pub const ALL: [Self; 5] = [
        Self::MidnightIndigo,
        Self::DeepCrimson,
        Self::EmeraldAurora,
        Self::WarmAmber,
        Self::PureOledBlack,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MidnightIndigo => "Midnight Indigo",
            Self::DeepCrimson => "Deep Crimson",
            Self::EmeraldAurora => "Emerald Aurora",
            Self::WarmAmber => "Warm Amber",
            Self::PureOledBlack => "Pure OLED",
        }
    }

    pub fn swatch_rgb(self) -> [u8; 3] {
        match self {
            Self::MidnightIndigo => [72, 102, 232],
            Self::DeepCrimson => [204, 48, 82],
            Self::EmeraldAurora => [36, 194, 146],
            Self::WarmAmber => [232, 146, 54],
            Self::PureOledBlack => [16, 16, 20],
        }
    }

    pub fn palette_rgb(self) -> [[f32; 3]; 4] {
        match self {
            Self::MidnightIndigo => [
                [60.0, 92.0, 224.0],
                [96.0, 68.0, 208.0],
                [42.0, 128.0, 228.0],
                [30.0, 54.0, 156.0],
            ],
            Self::DeepCrimson => [
                [210.0, 44.0, 80.0],
                [162.0, 32.0, 108.0],
                [224.0, 74.0, 64.0],
                [128.0, 24.0, 56.0],
            ],
            Self::EmeraldAurora => [
                [28.0, 194.0, 142.0],
                [40.0, 146.0, 206.0],
                [56.0, 218.0, 162.0],
                [24.0, 114.0, 138.0],
            ],
            Self::WarmAmber => [
                [236.0, 142.0, 48.0],
                [206.0, 92.0, 58.0],
                [248.0, 174.0, 72.0],
                [164.0, 88.0, 34.0],
            ],
            Self::PureOledBlack => [[0.0, 0.0, 0.0]; 4],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaBgMode {
    AlbumArtAdaptive,
    DesktopWallpaperAdaptive,
    Preset(MediaBgPreset),
    CustomColor,
}

impl Default for MediaBgMode {
    fn default() -> Self {
        Self::AlbumArtAdaptive
    }
}

fn default_media_bg_custom_rgb() -> [u8; 3] {
    [88, 126, 236]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiPersona {
    pub id: String,
    pub name: String,
    pub instruction: String,
}

pub fn default_ai_personas() -> Vec<AiPersona> {
    vec![
        AiPersona {
            id: "default".into(),
            name: "Default".into(),
            instruction: String::new(),
        },
        AiPersona {
            id: "concise".into(),
            name: "Concise".into(),
            instruction: "Be crisp, concise, and direct. Use brief bullets and avoid filler.".into(),
        },
        AiPersona {
            id: "code".into(),
            name: "Code".into(),
            instruction: "Act as a senior software engineer. Provide clean, idiomatic, production-ready code with terse technical explanations.".into(),
        },
        AiPersona {
            id: "study".into(),
            name: "Study".into(),
            instruction: "Act as a helpful tutor. Explain concepts clearly step-by-step and summarize key takeaways.".into(),
        },
        AiPersona {
            id: "translate".into(),
            name: "Translate".into(),
            instruction: "Translate accurately and naturally between the input language and clear English (or Arabic for English text), preserving tone and meaning.".into(),
        },
    ]
}

fn default_persona_id() -> String {
    "default".to_string()
}

fn default_hover_open_delay_ms() -> u32 {
    140
}

fn default_hidden_trigger_width() -> f32 {
    68.0
}

fn default_hidden_trigger_height() -> f32 {
    5.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OcrLanguageMode {
    #[default]
    Auto,
    English,
    Arabic,
}

impl OcrLanguageMode {
    pub const ALL: [Self; 3] = [Self::Auto, Self::English, Self::Arabic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (EN + AR)",
            Self::English => "English Only",
            Self::Arabic => "Arabic Only",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::English => "EN",
            Self::Arabic => "AR",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UiSoundProfile {
    Off,
    #[default]
    SoftMinimal,
    GlassTap,
    CrispMechanical,
    ApplePop,
}

impl UiSoundProfile {
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::SoftMinimal,
        Self::GlassTap,
        Self::CrispMechanical,
        Self::ApplePop,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::SoftMinimal => "Soft Minimal",
            Self::GlassTap => "Glass Tap",
            Self::CrispMechanical => "Crisp Mechanical",
            Self::ApplePop => "Apple Pop",
        }
    }

    pub fn is_enabled(self) -> bool {
        !matches!(self, Self::Off)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ClosedNotchScrollAction {
    #[default]
    Volume,
    Brightness,
    MediaTrack,
    SwitchTab,
    Disabled,
}

impl ClosedNotchScrollAction {
    pub const ALL: [Self; 5] = [
        Self::Volume,
        Self::Brightness,
        Self::MediaTrack,
        Self::SwitchTab,
        Self::Disabled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Volume => "Volume",
            Self::Brightness => "Brightness",
            Self::MediaTrack => "Media Track",
            Self::SwitchTab => "Switch Tab",
            Self::Disabled => "Disabled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AiProvider {
    #[default]
    GeminiCloud,
    OllamaLocal,
    LmStudioLocal,
}

impl AiProvider {
    pub const ALL: [Self; 3] = [Self::GeminiCloud, Self::OllamaLocal, Self::LmStudioLocal];

    pub fn label(self) -> &'static str {
        match self {
            Self::GeminiCloud => "Gemini Cloud",
            Self::OllamaLocal => "Ollama (Local)",
            Self::LmStudioLocal => "LM Studio (Local)",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::GeminiCloud => "",
            Self::OllamaLocal => "http://127.0.0.1:11434",
            Self::LmStudioLocal => "http://127.0.0.1:1234/v1",
        }
    }
}

fn default_ui_sound_volume() -> f32 {
    0.75
}

fn default_downloads_auto_shelf_ttl_mins() -> u32 {
    5
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AiMode {
    #[default]
    Chat,
    Live,
}

impl AiMode {
    pub const ALL: [Self; 2] = [Self::Chat, Self::Live];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "Chat",
            Self::Live => "Live",
        }
    }
}

pub fn default_ai_models() -> Vec<String> {
    vec![
        "gemini-3.5-flash-lite".to_string(),
        "gemini-flash-lite-latest".to_string(),
        "gemini-3-flash-preview".to_string(),
        "gemini-3.8-flash".to_string(),
    ]
}

fn default_ai_model() -> String {
    "gemini-3.5-flash-lite".to_string()
}

pub fn default_live_models() -> Vec<String> {
    vec![
        "gemini-2.5-flash-native-audio-latest".to_string(),
        "gemini-2.5-flash-native-audio-preview-12-2025".to_string(),
        "gemini-3.1-flash-live-preview".to_string(),
    ]
}

fn default_live_model() -> String {
    "gemini-2.5-flash-native-audio-latest".to_string()
}

pub fn is_conversational_model_id(id: &str) -> bool {
    let low = id.trim().trim_start_matches("models/").to_ascii_lowercase();
    if !low.starts_with("gemini-") {
        return false;
    }
    !(low.contains("embedding")
        || low.contains("aqa")
        || low.contains("imagen")
        || low.contains("veo")
        || low.contains("-tts")
        || low.contains("tts-")
        || low.contains("native-audio")
        || low.contains("-image")
        || low.contains("nano-banana")
        || low.contains("-live")
        || low.contains("live-")
        || low.contains("transcribe")
        || low.contains("robotics")
        || low.contains("deep-research")
        || low.contains("computer-use")
        || is_deprecated_model(id))
}

pub fn is_live_model_id(id: &str) -> bool {
    let low = id.trim().trim_start_matches("models/").to_ascii_lowercase();
    (low.contains("-live") || low.contains("live-") || low.contains("native-audio"))
        && !low.contains("transcribe")
        && !low.contains("translate")
        && !low.contains("robotics")
        && !low.contains("embedding")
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

fn default_focus_break_mins() -> u32 {
    5
}

fn default_track_toast_secs() -> f32 {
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

fn default_virtual_cam_port() -> u16 {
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

fn default_preset_tool() -> String {
    "Compress".into()
}
fn default_preset_format() -> String {
    "JPEG".into()
}
fn default_preset_quality() -> u8 {
    80
}
fn default_preset_resize() -> u32 {
    100
}
fn default_preset_save() -> String {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub theme: ThemeKind,
    pub ai_hotkey: HotkeySpec,
    #[serde(default = "default_snip_hotkey")]
    pub snip_hotkey: HotkeySpec,
    #[serde(default = "default_ocr_hotkey")]
    pub ocr_hotkey: HotkeySpec,
    #[serde(default = "default_quick_ai_hotkey")]
    pub ai_quick_action_hotkey: HotkeySpec,
    #[serde(default = "default_recorder_hotkey")]
    pub recorder_hotkey: HotkeySpec,
    #[serde(default = "default_dictation_hotkey")]
    pub dictation_hotkey: HotkeySpec,
    #[serde(default = "default_translate_hotkey")]
    pub translate_hotkey: HotkeySpec,
    #[serde(default)]
    pub dictation_hold_mode: bool,
    #[serde(default)]
    pub ai_quick_action_mode: AiQuickActionMode,
    #[serde(default)]
    pub tts_voice_pref: TtsVoicePref,
    #[serde(default)]
    pub ocr_language: OcrLanguageMode,
    #[serde(default)]
    pub ocr_use_gemini_vision: bool,
    #[serde(default = "default_true")]
    pub ocr_vision_fallback: bool,
    #[serde(default = "default_ai_model")]
    pub ai_model: String,
    #[serde(default = "default_ai_models")]
    pub cached_ai_models: Vec<String>,
    #[serde(default = "default_live_model")]
    pub ai_live_model: String,
    #[serde(default = "default_live_models")]
    pub cached_live_models: Vec<String>,
    #[serde(default)]
    pub ai_web_search: bool,
    #[serde(default = "default_true")]
    pub ai_auto_fallback: bool,
    #[serde(default = "default_persona_id")]
    pub ai_active_persona: String,
    #[serde(default = "default_ai_personas")]
    pub ai_personas: Vec<AiPersona>,
    pub show_prayer_in_idle_pill: bool,
    pub notch_scale: f32,
    #[serde(default = "default_one")]
    pub notch_width_scale: f32,
    #[serde(default = "default_one")]
    pub font_scale: f32,
    #[serde(default)]
    pub scale_auto: bool,
    pub monitor_index: usize,
    #[serde(default = "default_true")]
    pub follow_active_monitor: bool,
    #[serde(default = "default_true")]
    pub launch_at_startup: bool,
    #[serde(default = "default_collapse_delay")]
    pub collapse_delay_secs: f32,
    #[serde(default = "default_hide_delay")]
    pub hide_delay_secs: f32,
    #[serde(default = "default_outside_click_hide_delay")]
    pub outside_click_hide_delay_secs: f32,
    #[serde(default = "default_true")]
    pub hide_in_fullscreen: bool,
    #[serde(default)]
    pub motion_preset: MotionPreset,
    #[serde(default = "default_true")]
    pub top_edge_hint: bool,
    #[serde(default = "default_true")]
    pub remember_last_tab: bool,
    #[serde(default = "default_one")]
    pub ambient_glow_strength: f32,
    #[serde(default = "default_media_ambient_glow")]
    pub media_ambient_glow: bool,
    #[serde(default = "default_corner_roundness")]
    pub corner_roundness: f32,
    #[serde(default)]
    pub accent_override: AccentColorMode,
    #[serde(default)]
    pub lyrics_mode: bool,
    #[serde(default)]
    pub floating_lyrics_style: FloatingLyricsStyle,
    #[serde(default = "default_true")]
    pub clipboard_history_enabled: bool,
    #[serde(default = "default_true")]
    pub privacy_indicators_enabled: bool,
    #[serde(default = "default_true")]
    pub show_system_monitor: bool,
    #[serde(default = "default_true")]
    pub show_network_in_monitor: bool,
    #[serde(default = "default_true")]
    pub show_telemetry_pill: bool,
    #[serde(default = "default_true")]
    pub show_header_system_stats: bool,
    #[serde(default = "default_true")]
    pub mascot_eyes_enabled: bool,
    #[serde(default = "default_true")]
    pub mascot_peek_enabled: bool,
    #[serde(default = "default_peek_interval")]
    pub mascot_peek_interval_secs: f32,
    #[serde(default = "default_peek_duration")]
    pub mascot_peek_duration_secs: f32,
    #[serde(default = "default_mascot_expr_enabled", deserialize_with = "deserialize_mascot_expr_enabled")]
    pub mascot_expr_enabled: [bool; 20],
    #[serde(default = "default_true")]
    pub mascot_cursor_tracking: bool,
    #[serde(default = "default_one")]
    pub mascot_eye_size: f32,
    #[serde(default)]
    pub mascot_single_expr_per_peek: bool,
    #[serde(default = "default_eye_tint")]
    pub mascot_eye_tint: [u8; 3],
    #[serde(default)]
    pub expanded_size_preset: ExpandedSizePreset,
    #[serde(default)]
    pub expanded_width_override: f32,
    #[serde(default)]
    pub expanded_height_override: f32,
    #[serde(default)]
    pub top_offset_px: f32,
    #[serde(default = "default_true")]
    pub visualizer_enabled: bool,
    #[serde(default = "default_visualizer_sensitivity")]
    pub visualizer_sensitivity: f32,
    #[serde(default = "default_one")]
    pub lyrics_font_scale: f32,
    #[serde(default = "default_float_lyrics_max_w")]
    pub float_lyrics_max_width: f32,
    #[serde(default = "default_hint_opacity")]
    pub top_edge_hint_opacity: f32,
    #[serde(default = "default_hover_open_delay_ms")]
    pub hover_open_delay_ms: u32,
    #[serde(default = "default_hidden_trigger_width")]
    pub hidden_trigger_width_px: f32,
    #[serde(default = "default_hidden_trigger_height")]
    pub hidden_trigger_height_px: f32,
    #[serde(default = "default_true")]
    pub monitor_droplet_transition: bool,
    #[serde(default = "default_specular_rim")]
    pub specular_rim_intensity: f32,
    #[serde(default = "default_spring_speed")]
    pub spring_speed_scale: f32,
    #[serde(default = "default_dock_reveal_speed")]
    pub dock_reveal_speed: f32,
    #[serde(default = "default_spring_damping")]
    pub spring_damping_scale: f32,
    #[serde(default = "default_magnetic_strength")]
    pub magnetic_edge_pull_strength: f32,
    #[serde(default = "default_snap_break_distance")]
    pub snap_break_distance_px: f32,
    #[serde(default = "default_droplet_ripple")]
    pub droplet_ripple_intensity: f32,
    #[serde(default)]
    pub focus_custom_audio_path: String,
    #[serde(default)]
    pub focus_custom_audio_enabled: bool,
    #[serde(default = "default_true")]
    pub notifications_in_notch_enabled: bool,
    #[serde(default)]
    pub meeting_auto_dnd_enabled: bool,
    #[serde(default)]
    pub widgets_page_migrated: bool,
    #[serde(default = "default_true")]
    pub process_monitor_enabled: bool,
    #[serde(default = "default_true")]
    pub process_monitor_chime: bool,
    #[serde(default)]
    pub focus_sound_preset: FocusSoundKind,
    #[serde(default = "default_focus_volume")]
    pub focus_sound_volume: f32,
    #[serde(default = "default_true")]
    pub focus_deep_sync_dnd: bool,
    #[serde(default = "default_focus_break_mins")]
    pub focus_break_mins: u32,
    #[serde(default = "default_true")]
    pub focus_auto_cycle: bool,
    #[serde(default)]
    pub focus_stats_date: String,
    #[serde(default)]
    pub focus_today_secs: u32,
    #[serde(default)]
    pub focus_today_sessions: u32,
    #[serde(default)]
    pub focus_streak_days: u32,
    #[serde(default)]
    pub focus_last_completed_date: String,
    #[serde(default)]
    pub shelf_auto_clean_mins: u32,
    #[serde(default = "default_pages")]
    pub pages: Vec<PageConfig>,
    #[serde(default)]
    pub hud: HudConfig,
    pub prayer: PrayerConfig,
    #[serde(default = "default_true")]
    pub track_change_toast_enabled: bool,
    #[serde(default = "default_track_toast_secs")]
    pub track_change_toast_secs: f32,
    #[serde(default = "default_true")]
    pub daily_glance_enabled: bool,
    #[serde(default)]
    pub daily_glance_last_date: String,
    #[serde(default)]
    pub recorder: RecorderConfig,
    #[serde(default)]
    pub phone_drop: PhoneDropConfig,
    #[serde(default)]
    pub muted_notification_apps: Vec<String>,
    #[serde(default)]
    pub shape_mode: NotchShapeMode,
    #[serde(default = "default_true")]
    pub album_liquid_bg_enabled: bool,
    #[serde(default = "default_album_liquid_intensity")]
    pub album_liquid_bg_intensity: f32,
    #[serde(default)]
    pub media_bg_mode: MediaBgMode,
    #[serde(default = "default_media_bg_custom_rgb")]
    pub media_bg_custom_rgb: [u8; 3],
    #[serde(default = "default_true")]
    pub ui_micro_sounds_enabled: bool,
    #[serde(default = "default_micro_sound_vol")]
    pub ui_micro_sounds_volume: f32,
    #[serde(default)]
    pub ui_sound_profile: UiSoundProfile,
    #[serde(default = "default_ui_sound_volume")]
    pub ui_sound_volume: f32,
    #[serde(default)]
    pub closed_notch_scroll_action: ClosedNotchScrollAction,
    #[serde(default = "default_true")]
    pub gaming_mode_enabled: bool,
    #[serde(default = "default_true")]
    pub downloads_auto_shelf_enabled: bool,
    #[serde(default = "default_downloads_auto_shelf_ttl_mins")]
    pub downloads_auto_shelf_ttl_mins: u32,
    #[serde(default)]
    pub ai_provider: AiProvider,
    #[serde(default)]
    pub local_ai_base_url: String,
    #[serde(default)]
    pub local_ai_model: String,
    #[serde(default = "default_transform_presets")]
    pub transform_presets: Vec<TransformPreset>,
    #[serde(default)]
    pub transform_custom_dir: String,
    #[serde(default)]
    pub island_custom_x_frac: Option<f32>,
    #[serde(default)]
    pub island_custom_y_px: Option<f32>,
    #[serde(default = "default_true")]
    pub gooey_liquid_merge_enabled: bool,
    #[serde(default = "default_true")]
    pub beat_reactive_glow_enabled: bool,
    #[serde(default = "default_true")]
    pub animated_tab_icons_enabled: bool,
    #[serde(default = "default_true")]
    pub magnetic_hover_buttons_enabled: bool,
    #[serde(default = "default_true")]
    pub smart_greeting_on_wake: bool,
    #[serde(default = "default_true")]
    pub mascot_context_aware_enabled: bool,
    #[serde(default = "default_focus_mixer_active")]
    pub focus_mixer_active: [bool; 9],
    #[serde(default = "default_focus_mixer_volumes")]
    pub focus_mixer_volumes: [f32; 9],
    #[serde(default = "default_focus_custom_mixes")]
    pub focus_custom_mixes: Vec<FocusCustomMix>,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default = "default_true")]
    pub check_updates_on_startup: bool,
    #[serde(default)]
    pub language: AppLanguage,
    /// Optional plaintext override if user manually adds `gemini_api_key` to `config.json`.
    /// When saved through the app UI, the key is stored encrypted in `gemini.key` via DPAPI and kept empty here.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gemini_api_key: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeKind::ClassicSolidBlack,
            ai_hotkey: HotkeySpec::default(),
            snip_hotkey: default_snip_hotkey(),
            ocr_hotkey: default_ocr_hotkey(),
            ai_quick_action_hotkey: default_quick_ai_hotkey(),
            recorder_hotkey: default_recorder_hotkey(),
            dictation_hotkey: default_dictation_hotkey(),
            translate_hotkey: default_translate_hotkey(),
            dictation_hold_mode: false,
            ai_quick_action_mode: AiQuickActionMode::default(),
            tts_voice_pref: TtsVoicePref::default(),
            ocr_language: OcrLanguageMode::Auto,
            ocr_use_gemini_vision: true,
            ocr_vision_fallback: true,
            ai_model: default_ai_model(),
            cached_ai_models: default_ai_models(),
            ai_live_model: default_live_model(),
            cached_live_models: default_live_models(),
            ai_web_search: false,
            ai_auto_fallback: true,
            ai_active_persona: default_persona_id(),
            ai_personas: default_ai_personas(),
            show_prayer_in_idle_pill: true,
            notch_scale: 1.0,
            notch_width_scale: 1.0,
            font_scale: 1.0,
            scale_auto: false,
            monitor_index: 0,
            follow_active_monitor: true,
            launch_at_startup: true,
            collapse_delay_secs: 3.0,
            hide_delay_secs: 4.0,
            outside_click_hide_delay_secs: 2.5,
            hide_in_fullscreen: true,
            motion_preset: MotionPreset::FluidIos,
            top_edge_hint: true,
            remember_last_tab: true,
            ambient_glow_strength: 1.0,
            media_ambient_glow: default_media_ambient_glow(),
            corner_roundness: default_corner_roundness(),
            accent_override: AccentColorMode::AutoAlbumArt,
            lyrics_mode: false,
            floating_lyrics_style: FloatingLyricsStyle::KineticWavePop,
            clipboard_history_enabled: true,
            privacy_indicators_enabled: true,
            show_system_monitor: true,
            show_network_in_monitor: true,
            show_telemetry_pill: true,
            show_header_system_stats: true,
            mascot_eyes_enabled: true,
            mascot_peek_enabled: true,
            mascot_peek_interval_secs: default_peek_interval(),
            mascot_peek_duration_secs: 4.0,
            mascot_expr_enabled: default_mascot_expr_enabled(),
            mascot_cursor_tracking: true,
            mascot_eye_size: 1.0,
            mascot_single_expr_per_peek: false,
            mascot_eye_tint: default_eye_tint(),
            expanded_size_preset: ExpandedSizePreset::Compact,
            expanded_width_override: 0.0,
            expanded_height_override: 0.0,
            top_offset_px: 0.0,
            visualizer_enabled: true,
            visualizer_sensitivity: default_visualizer_sensitivity(),
            lyrics_font_scale: 1.0,
            float_lyrics_max_width: default_float_lyrics_max_w(),
            top_edge_hint_opacity: 0.32,
            hover_open_delay_ms: 140,
            hidden_trigger_width_px: 68.0,
            hidden_trigger_height_px: 5.0,
            monitor_droplet_transition: true,
            specular_rim_intensity: default_specular_rim(),
            spring_speed_scale: default_spring_speed(),
            dock_reveal_speed: default_dock_reveal_speed(),
            spring_damping_scale: default_spring_damping(),
            magnetic_edge_pull_strength: default_magnetic_strength(),
            snap_break_distance_px: default_snap_break_distance(),
            droplet_ripple_intensity: default_droplet_ripple(),
            focus_custom_audio_path: String::new(),
            focus_custom_audio_enabled: false,
            notifications_in_notch_enabled: true,
            meeting_auto_dnd_enabled: false,
            widgets_page_migrated: true,
            process_monitor_enabled: true,
            process_monitor_chime: true,
            focus_sound_preset: FocusSoundKind::RainLight,
            focus_sound_volume: 0.45,
            focus_deep_sync_dnd: true,
            focus_break_mins: default_focus_break_mins(),
            focus_auto_cycle: true,
            focus_stats_date: String::new(),
            focus_today_secs: 0,
            focus_today_sessions: 0,
            focus_streak_days: 0,
            focus_last_completed_date: String::new(),
            shelf_auto_clean_mins: 0,
            pages: default_pages(),
            hud: HudConfig::default(),
            prayer: PrayerConfig::default(),
            track_change_toast_enabled: true,
            track_change_toast_secs: default_track_toast_secs(),
            daily_glance_enabled: true,
            daily_glance_last_date: String::new(),
            recorder: RecorderConfig::default(),
            phone_drop: PhoneDropConfig::default(),
            muted_notification_apps: Vec::new(),
            shape_mode: NotchShapeMode::MacBookNotch,
            album_liquid_bg_enabled: true,
            album_liquid_bg_intensity: default_album_liquid_intensity(),
            media_bg_mode: MediaBgMode::default(),
            media_bg_custom_rgb: default_media_bg_custom_rgb(),
            ui_micro_sounds_enabled: true,
            ui_micro_sounds_volume: default_micro_sound_vol(),
            ui_sound_profile: UiSoundProfile::SoftMinimal,
            ui_sound_volume: default_ui_sound_volume(),
            closed_notch_scroll_action: ClosedNotchScrollAction::Volume,
            gaming_mode_enabled: true,
            downloads_auto_shelf_enabled: true,
            downloads_auto_shelf_ttl_mins: default_downloads_auto_shelf_ttl_mins(),
            ai_provider: AiProvider::GeminiCloud,
            local_ai_base_url: String::new(),
            local_ai_model: String::new(),
            transform_presets: default_transform_presets(),
            transform_custom_dir: String::new(),
            island_custom_x_frac: None,
            island_custom_y_px: None,
            gooey_liquid_merge_enabled: true,
            beat_reactive_glow_enabled: true,
            animated_tab_icons_enabled: true,
            magnetic_hover_buttons_enabled: true,
            smart_greeting_on_wake: true,
            mascot_context_aware_enabled: true,
            focus_mixer_active: default_focus_mixer_active(),
            focus_mixer_volumes: default_focus_mixer_volumes(),
            focus_custom_mixes: default_focus_custom_mixes(),
            onboarding_completed: true,
            check_updates_on_startup: true,
            language: AppLanguage::En,
            gemini_api_key: String::new(),
        }
    }
}

impl AppConfig {
    pub fn resolve_scale(&self, monitor_width_px: i32) -> f32 {
        if self.scale_auto {
            if monitor_width_px >= 3400 {
                1.30
            } else if monitor_width_px >= 2500 {
                1.15
            } else {
                1.0
            }
        } else {
            self.notch_scale.clamp(0.85, 1.50)
        }
    }

    pub fn effective_local_ai_base_url(&self) -> String {
        let trimmed = self.local_ai_base_url.trim();
        if trimmed.is_empty() {
            self.ai_provider.default_base_url().to_string()
        } else {
            trimmed.trim_end_matches('/').to_string()
        }
    }

    pub fn effective_models(&self) -> Vec<String> {
        self.effective_chat_models()
    }

    pub fn effective_chat_models(&self) -> Vec<String> {
        let raw = if self.cached_ai_models.is_empty() {
            default_ai_models()
        } else {
            self.cached_ai_models.clone()
        };
        let mut out: Vec<String> = raw
            .into_iter()
            .filter(|m| is_conversational_model_id(m))
            .collect();
        if out.is_empty() {
            out = default_ai_models();
        }
        if !self.ai_model.trim().is_empty()
            && is_conversational_model_id(&self.ai_model)
            && !out.iter().any(|m| m == &self.ai_model)
        {
            out.insert(0, self.ai_model.clone());
        }
        out
    }

    pub fn effective_live_models(&self) -> Vec<String> {
        let raw = if self.cached_live_models.is_empty() {
            default_live_models()
        } else {
            self.cached_live_models.clone()
        };
        let mut out: Vec<String> = raw.into_iter().filter(|m| is_live_model_id(m)).collect();
        if out.is_empty() {
            out = default_live_models();
        }
        if !self.ai_live_model.trim().is_empty()
            && is_live_model_id(&self.ai_live_model)
            && !out.iter().any(|m| m == &self.ai_live_model)
        {
            out.insert(0, self.ai_live_model.clone());
        }
        out
    }

    /// Ensures `pages` contains each PageId exactly once and at least one page is enabled.
    pub fn normalize_pages(&mut self) {
        let mut out: Vec<PageConfig> = Vec::with_capacity(PageId::ALL.len());
        for p in &self.pages {
            if !out.iter().any(|e| e.id == p.id) {
                out.push(*p);
            }
        }
        for id in PageId::ALL {
            if !out.iter().any(|e| e.id == id) {
                if id == PageId::Record {
                    if let Some(pos) = out.iter().position(|e| e.id == PageId::Focus) {
                        out.insert(pos + 1, PageConfig { id, enabled: out[pos].enabled });
                        continue;
                    }
                }
                out.push(PageConfig { id, enabled: true });
            }
        }
        if !out.iter().any(|e| e.enabled) {
            if let Some(first) = out.first_mut() {
                first.enabled = true;
            }
        }
        self.pages = out;
    }

    pub fn enabled_pages(&self) -> Vec<PageId> {
        let mut out: Vec<PageId> = self
            .pages
            .iter()
            .filter(|p| p.enabled)
            .map(|p| p.id)
            .collect();
        if out.is_empty() {
            out.push(PageId::Music);
        }
        out
    }
}

fn real_app_data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("MyNotch");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn app_data_dir() -> PathBuf {
    #[cfg(test)]
    {
        let dir = std::env::temp_dir().join("MyNotch_UnitTests");
        let _ = fs::create_dir_all(&dir);
        dir
    }
    #[cfg(not(test))]
    {
        real_app_data_dir()
    }
}

pub fn config_file_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn api_key_file_path() -> PathBuf {
    real_app_data_dir().join("gemini.key")
}

pub fn shelf_file_path() -> PathBuf {
    app_data_dir().join("shelf.json")
}

pub fn ai_history_file_path() -> PathBuf {
    app_data_dir().join("ai_history.json")
}

pub fn pinned_clipboard_file_path() -> PathBuf {
    app_data_dir().join("pinned_clipboard.json")
}

pub fn notes_file_path() -> PathBuf {
    app_data_dir().join("notes.json")
}

pub fn cf_tunnel_key_file_path() -> PathBuf {
    app_data_dir().join("cf_tunnel.key")
}

pub fn normalize_named_tunnel_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 256
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '<' | '>'))
    {
        return Err("Named tunnel URL contains invalid characters".into());
    }
    let low = trimmed.to_ascii_lowercase();
    if !low.starts_with("https://") {
        return Err("Named tunnel URL must start with https://".into());
    }
    let host = &trimmed[8..];
    if host.is_empty() || !host.contains('.') {
        return Err("Named tunnel URL must include a valid domain".into());
    }
    Ok(trimmed.to_string())
}

pub fn is_deprecated_model(model: &str) -> bool {
    let low = model.trim().trim_start_matches("models/").to_ascii_lowercase();
    let is_retired_2_5_chat = low.starts_with("gemini-2.5-")
        && !low.contains("native-audio")
        && !low.contains("-tts");
    is_retired_2_5_chat
        || matches!(
            low.as_str(),
            "gemini-4-neon"
                | "gemini-4-carbon"
                | "gemini-4-hydrogen"
                | "gemini-4-argon"
                | "gemini-3.8-pro"
                | "gemini-3.7-flash"
                | "gemini-3.6-flash"
                | "gemini-3.5-flash"
                | "gemini-3.8-live"
                | "gemini-2.0-flash-exp"
                | "gemini-1.5-flash"
                | "gemini-1.5-pro"
                | "gemini-1.0-pro"
                | "gemini-pro"
        )
        || low.contains("-image")
        || low.contains("computer-use")
}

pub fn load_config_and_key() -> (AppConfig, String) {
    let cfg_path = config_file_path();
    let mut cfg = match fs::read_to_string(&cfg_path) {
        Ok(raw) => match serde_json::from_str::<AppConfig>(&raw) {
            Ok(parsed) => {
                logger::info(&format!("Loaded config from {}", cfg_path.display()));
                parsed
            }
            Err(e) => {
                logger::warn(&format!("Failed to parse {}: {e}; using defaults", cfg_path.display()));
                AppConfig::default()
            }
        },
        Err(_) => {
            logger::info(&format!("No existing config at {}; using defaults", cfg_path.display()));
            AppConfig::default()
        }
    };

    cfg.notch_scale = cfg.notch_scale.clamp(0.85, 1.50);
    cfg.notch_width_scale = cfg.notch_width_scale.clamp(0.85, 1.25);
    cfg.font_scale = cfg.font_scale.clamp(0.85, 1.25);
    cfg.collapse_delay_secs = cfg.collapse_delay_secs.clamp(0.5, 30.0);
    cfg.hide_delay_secs = cfg.hide_delay_secs.clamp(0.5, 30.0);
    cfg.outside_click_hide_delay_secs = cfg.outside_click_hide_delay_secs.clamp(0.3, 30.0);
    cfg.ambient_glow_strength = cfg.ambient_glow_strength.clamp(0.0, 1.50);
    cfg.corner_roundness = cfg.corner_roundness.clamp(0.65, 1.35);
    cfg.focus_sound_volume = cfg.focus_sound_volume.clamp(0.0, 1.0);
    for v in &mut cfg.focus_mixer_volumes {
        *v = v.clamp(0.0, 1.0);
    }
    if cfg.focus_custom_mixes.is_empty() {
        cfg.focus_custom_mixes = default_focus_custom_mixes();
    }
    for mix in &mut cfg.focus_custom_mixes {
        for v in &mut mix.volumes {
            *v = v.clamp(0.0, 1.0);
        }
    }
    cfg.mascot_peek_interval_secs = cfg.mascot_peek_interval_secs.clamp(5.0, 300.0);
    cfg.mascot_peek_duration_secs = cfg.mascot_peek_duration_secs.clamp(1.0, 15.0);
    cfg.mascot_eye_size = cfg.mascot_eye_size.clamp(0.6, 1.6);
    if !cfg.mascot_expr_enabled.iter().any(|&v| v) {
        cfg.mascot_expr_enabled[0] = true;
    }
    cfg.top_offset_px = cfg.top_offset_px.clamp(0.0, 24.0);
    cfg.visualizer_sensitivity = cfg.visualizer_sensitivity.clamp(0.3, 2.5);
    cfg.lyrics_font_scale = cfg.lyrics_font_scale.clamp(0.75, 1.50);
    cfg.float_lyrics_max_width = cfg.float_lyrics_max_width.clamp(320.0, 720.0);
    cfg.top_edge_hint_opacity = cfg.top_edge_hint_opacity.clamp(0.05, 1.0);
    cfg.hover_open_delay_ms = cfg.hover_open_delay_ms.min(800);
    cfg.hidden_trigger_width_px = cfg.hidden_trigger_width_px.clamp(36.0, 180.0);
    cfg.hidden_trigger_height_px = cfg.hidden_trigger_height_px.clamp(3.0, 10.0);
    cfg.specular_rim_intensity = cfg.specular_rim_intensity.clamp(0.0, 2.0);
    cfg.spring_speed_scale = cfg.spring_speed_scale.clamp(0.5, 2.0);
    cfg.dock_reveal_speed = cfg.dock_reveal_speed.clamp(0.5, 2.5);
    cfg.spring_damping_scale = cfg.spring_damping_scale.clamp(0.75, 1.35);
    cfg.magnetic_edge_pull_strength = cfg.magnetic_edge_pull_strength.clamp(0.0, 2.50);
    cfg.snap_break_distance_px = cfg.snap_break_distance_px.clamp(10.0, 100.0);
    cfg.droplet_ripple_intensity = cfg.droplet_ripple_intensity.clamp(0.0, 2.0);
    cfg.album_liquid_bg_intensity = cfg.album_liquid_bg_intensity.clamp(0.0, 1.5);
    cfg.ui_micro_sounds_volume = cfg.ui_micro_sounds_volume.clamp(0.0, 1.0);
    cfg.ui_sound_volume = cfg.ui_sound_volume.clamp(0.0, 1.0);
    cfg.downloads_auto_shelf_ttl_mins = cfg.downloads_auto_shelf_ttl_mins.min(1440);
    cfg.normalize_pages();

    if cfg.cached_ai_models.is_empty() {
        cfg.cached_ai_models = default_ai_models();
    } else {
        cfg.cached_ai_models.retain(|m| !is_deprecated_model(m));
        if cfg.cached_ai_models.is_empty() {
            cfg.cached_ai_models = default_ai_models();
        }
    }
    if is_deprecated_model(&cfg.ai_model) || cfg.ai_model.trim().is_empty() {
        logger::info(&format!(
            "Migrating deprecated/empty Gemini model '{}' -> 'gemini-3.5-flash-lite'",
            cfg.ai_model
        ));
        cfg.ai_model = default_ai_model();
    }
    if cfg.ai_personas.is_empty() {
        cfg.ai_personas = default_ai_personas();
    }
    if cfg.ai_active_persona.trim().is_empty() {
        cfg.ai_active_persona = "default".to_string();
    }
    if cfg.phone_drop.listen_port == 0 {
        cfg.phone_drop.listen_port = default_phone_drop_port();
    }
    cfg.phone_drop.cloudflare_named_tunnel_url =
        normalize_named_tunnel_url(&cfg.phone_drop.cloudflare_named_tunnel_url)
            .unwrap_or_default();
    let mut needs_save = false;
    if cfg.phone_drop.pair_token.trim().is_empty() {
        cfg.phone_drop.pair_token = generate_pairing_token_256();
        needs_save = true;
    }

    if cfg_path.exists() {
        cfg.launch_at_startup = is_startup_enabled();
    } else {
        cfg.onboarding_completed = false;
        if cfg.launch_at_startup && !is_startup_enabled() {
            let _ = set_startup_enabled(true);
        }
    }

    let mut api_key = load_dpapi_key().unwrap_or_default();
    if api_key.is_empty() && !cfg.gemini_api_key.trim().is_empty() {
        api_key = cfg.gemini_api_key.trim().to_string();
        logger::info("Migrating plaintext gemini_api_key into DPAPI storage");
        let _ = save_dpapi_key(&api_key);
        cfg.gemini_api_key.clear();
        needs_save = true;
    }

    // Auto-mark onboarding completed on existing installations that already have paired/configured data
    if !cfg.onboarding_completed && cfg_path.exists() {
        let has_existing_data = !api_key.is_empty()
            || cfg.phone_drop.paired_device.is_some()
            || cfg.focus_today_secs > 0
            || !cfg.daily_glance_last_date.is_empty()
            || !cfg.muted_notification_apps.is_empty()
            || cfg.shape_mode != NotchShapeMode::MacBookNotch
            || (cfg.notch_scale - 1.0).abs() > 0.01;
        if has_existing_data {
            cfg.onboarding_completed = true;
            needs_save = true;
        }
    }
    if needs_save {
        let _ = save_config(&cfg);
    }

    logger::info(&format!(
        "Active settings: theme={}, hotkey={}, snip_hotkey={}, model={}, scale={:.2} (auto={}), width={:.2}, font={:.2}, motion={}, top_hint={}, follow_mon={}, collapse={:.1}s, hide={:.1}s, out_hide={:.1}s, monitor={}, startup={}, prayer_city={} ({:.4}, {:.4}), api_key={}",
        cfg.theme.label(),
        cfg.ai_hotkey.display_string(),
        cfg.snip_hotkey.display_string(),
        cfg.ai_model,
        cfg.notch_scale,
        cfg.scale_auto,
        cfg.notch_width_scale,
        cfg.font_scale,
        cfg.motion_preset.label(),
        cfg.top_edge_hint,
        cfg.follow_active_monitor,
        cfg.collapse_delay_secs,
        cfg.hide_delay_secs,
        cfg.outside_click_hide_delay_secs,
        cfg.monitor_index,
        cfg.launch_at_startup,
        cfg.prayer.city,
        cfg.prayer.latitude,
        cfg.prayer.longitude,
        redact_secret(&api_key),
    ));

    (cfg, api_key)
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    let mut sanitized = cfg.clone();
    sanitized.gemini_api_key.clear();
    let json = serde_json::to_string_pretty(&sanitized).map_err(|e| e.to_string())?;
    let path = config_file_path();
    fs::write(&path, json).map_err(|e| {
        let msg = format!("Failed saving {}: {e}", path.display());
        logger::error(&msg);
        msg
    })?;
    logger::info(&format!(
        "Saved config to {} (theme={}, hotkey={}, city={}, monitor={}, scale={:.2}, startup={})",
        path.display(),
        cfg.theme.label(),
        cfg.ai_hotkey.display_string(),
        cfg.prayer.city,
        cfg.monitor_index,
        cfg.notch_scale,
        cfg.launch_at_startup
    ));
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MyNotchBackup {
    #[serde(default = "default_backup_version")]
    pub version: u32,
    #[serde(default)]
    pub exported_at_epoch: u64,
    pub config: AppConfig,
}

fn default_backup_version() -> u32 {
    1
}

pub fn sanitize_loaded_config(cfg: &mut AppConfig) {
    cfg.notch_scale = cfg.notch_scale.clamp(0.85, 1.50);
    cfg.notch_width_scale = cfg.notch_width_scale.clamp(0.85, 1.25);
    cfg.font_scale = cfg.font_scale.clamp(0.85, 1.25);
    cfg.collapse_delay_secs = cfg.collapse_delay_secs.clamp(0.5, 30.0);
    cfg.hide_delay_secs = cfg.hide_delay_secs.clamp(0.5, 30.0);
    cfg.outside_click_hide_delay_secs = cfg.outside_click_hide_delay_secs.clamp(0.3, 30.0);
    cfg.ambient_glow_strength = cfg.ambient_glow_strength.clamp(0.0, 1.50);
    cfg.corner_roundness = cfg.corner_roundness.clamp(0.65, 1.35);
    cfg.focus_sound_volume = cfg.focus_sound_volume.clamp(0.0, 1.0);
    for v in &mut cfg.focus_mixer_volumes {
        *v = v.clamp(0.0, 1.0);
    }
    if cfg.focus_custom_mixes.is_empty() {
        cfg.focus_custom_mixes = default_focus_custom_mixes();
    }
    for mix in &mut cfg.focus_custom_mixes {
        for v in &mut mix.volumes {
            *v = v.clamp(0.0, 1.0);
        }
    }
    cfg.mascot_peek_interval_secs = cfg.mascot_peek_interval_secs.clamp(5.0, 300.0);
    cfg.mascot_peek_duration_secs = cfg.mascot_peek_duration_secs.clamp(1.0, 15.0);
    cfg.mascot_eye_size = cfg.mascot_eye_size.clamp(0.6, 1.6);
    if !cfg.mascot_expr_enabled.iter().any(|&v| v) {
        cfg.mascot_expr_enabled[0] = true;
    }
    cfg.top_offset_px = cfg.top_offset_px.clamp(0.0, 24.0);
    cfg.visualizer_sensitivity = cfg.visualizer_sensitivity.clamp(0.3, 2.5);
    cfg.lyrics_font_scale = cfg.lyrics_font_scale.clamp(0.75, 1.50);
    cfg.float_lyrics_max_width = cfg.float_lyrics_max_width.clamp(320.0, 720.0);
    cfg.top_edge_hint_opacity = cfg.top_edge_hint_opacity.clamp(0.05, 1.0);
    cfg.hover_open_delay_ms = cfg.hover_open_delay_ms.min(800);
    cfg.hidden_trigger_width_px = cfg.hidden_trigger_width_px.clamp(36.0, 180.0);
    cfg.hidden_trigger_height_px = cfg.hidden_trigger_height_px.clamp(3.0, 10.0);
    cfg.specular_rim_intensity = cfg.specular_rim_intensity.clamp(0.0, 2.0);
    cfg.spring_speed_scale = cfg.spring_speed_scale.clamp(0.5, 2.0);
    cfg.dock_reveal_speed = cfg.dock_reveal_speed.clamp(0.5, 2.5);
    cfg.spring_damping_scale = cfg.spring_damping_scale.clamp(0.75, 1.35);
    cfg.magnetic_edge_pull_strength = cfg.magnetic_edge_pull_strength.clamp(0.0, 2.50);
    cfg.snap_break_distance_px = cfg.snap_break_distance_px.clamp(10.0, 100.0);
    cfg.droplet_ripple_intensity = cfg.droplet_ripple_intensity.clamp(0.0, 2.0);
    cfg.album_liquid_bg_intensity = cfg.album_liquid_bg_intensity.clamp(0.0, 1.5);
    cfg.ui_micro_sounds_volume = cfg.ui_micro_sounds_volume.clamp(0.0, 1.0);
    cfg.ui_sound_volume = cfg.ui_sound_volume.clamp(0.0, 1.0);
    cfg.downloads_auto_shelf_ttl_mins = cfg.downloads_auto_shelf_ttl_mins.min(1440);
    cfg.normalize_pages();
    if cfg.cached_ai_models.is_empty() {
        cfg.cached_ai_models = default_ai_models();
    } else {
        cfg.cached_ai_models.retain(|m| !is_deprecated_model(m));
        if cfg.cached_ai_models.is_empty() {
            cfg.cached_ai_models = default_ai_models();
        }
    }
    if is_deprecated_model(&cfg.ai_model) || cfg.ai_model.trim().is_empty() {
        cfg.ai_model = default_ai_model();
    }
    if cfg.ai_personas.is_empty() {
        cfg.ai_personas = default_ai_personas();
    }
    if cfg.ai_active_persona.trim().is_empty() {
        cfg.ai_active_persona = "default".to_string();
    }
    if cfg.phone_drop.listen_port == 0 {
        cfg.phone_drop.listen_port = default_phone_drop_port();
    }
    cfg.phone_drop.cloudflare_named_tunnel_url =
        normalize_named_tunnel_url(&cfg.phone_drop.cloudflare_named_tunnel_url)
            .unwrap_or_default();
    if cfg.phone_drop.paired_devices.is_empty() {
        if let Some(legacy_dev) = cfg.phone_drop.paired_device.clone() {
            cfg.phone_drop.paired_devices.push(legacy_dev);
            cfg.phone_drop.active_device_idx = 0;
        }
    }
    cfg.phone_drop.sync_active_device();
    cfg.gemini_api_key.clear();
}

pub fn export_config_backup(cfg: &AppConfig, path: &Path) -> Result<(), String> {
    let mut sanitized = cfg.clone();
    sanitized.gemini_api_key.clear();
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = MyNotchBackup {
        version: 1,
        exported_at_epoch: epoch,
        config: sanitized,
    };
    let json = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| format!("Failed writing backup {}: {e}", path.display()))?;
    logger::info(&format!("[backup] exported config backup to {}", path.display()));
    Ok(())
}

pub fn import_config_backup(path: &Path, current_pair_token: &str) -> Result<AppConfig, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed reading backup {}: {e}", path.display()))?;
    let mut cfg = if let Ok(wrapper) = serde_json::from_str::<MyNotchBackup>(&raw) {
        wrapper.config
    } else {
        serde_json::from_str::<AppConfig>(&raw)
            .map_err(|e| format!("Invalid Nens backup JSON: {e}"))?
    };
    sanitize_loaded_config(&mut cfg);
    if cfg.phone_drop.pair_token.trim().is_empty() {
        cfg.phone_drop.pair_token = if !current_pair_token.trim().is_empty() {
            current_pair_token.to_string()
        } else {
            generate_pairing_token_256()
        };
    }
    let _ = set_startup_enabled(cfg.launch_at_startup);
    save_config(&cfg)?;
    logger::info(&format!("[backup] imported config backup from {}", path.display()));
    Ok(cfg)
}

pub fn save_dpapi_key(key: &str) -> Result<(), String> {
    let trimmed = key.trim();
    let path = api_key_file_path();
    if trimmed.is_empty() {
        if path.exists() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        logger::info("Cleared DPAPI Gemini API key file");
        return Ok(());
    }

    let encrypted = dpapi_protect(trimmed.as_bytes())?;
    fs::write(&path, encrypted).map_err(|e| e.to_string())?;
    logger::info(&format!(
        "Saved DPAPI encrypted Gemini API key ({}) to {}",
        redact_secret(trimmed),
        path.display()
    ));
    Ok(())
}

pub fn load_dpapi_key() -> Option<String> {
    let path = api_key_file_path();
    let bytes = fs::read(&path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    match dpapi_unprotect(&bytes) {
        Ok(plain) => String::from_utf8(plain).ok().map(|s| s.trim().to_string()),
        Err(e) => {
            logger::error(&format!("Failed to unprotect {}: {e}", path.display()));
            None
        }
    }
}

pub fn save_dpapi_cf_tunnel_token(token: &str) -> Result<(), String> {
    let trimmed = token.trim();
    let path = cf_tunnel_key_file_path();
    if trimmed.is_empty() {
        if path.exists() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        logger::info("Cleared DPAPI Cloudflare tunnel token");
        return Ok(());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Cloudflare tunnel token cannot contain spaces or control characters".into());
    }
    let encrypted = dpapi_protect(trimmed.as_bytes())?;
    fs::write(&path, encrypted).map_err(|e| e.to_string())?;
    logger::info(&format!(
        "Saved DPAPI encrypted Cloudflare tunnel token ({}) to {}",
        redact_secret(trimmed),
        path.display()
    ));
    Ok(())
}

pub fn load_dpapi_cf_tunnel_token() -> Option<String> {
    let path = cf_tunnel_key_file_path();
    let bytes = fs::read(&path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    match dpapi_unprotect(&bytes) {
        Ok(plain) => String::from_utf8(plain)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        Err(e) => {
            logger::error(&format!("Failed to unprotect {}: {e}", path.display()));
            None
        }
    }
}

pub fn has_dpapi_cf_tunnel_token() -> bool {
    load_dpapi_cf_tunnel_token().is_some()
}

fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = plain.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: buf.len() as u32,
        pbData: buf.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI protect failed: {e}"))?;

        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(out_blob.pbData as _)));
        Ok(result)
    }
}

fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = cipher.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: buf.len() as u32,
        pbData: buf.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &in_blob,
            None::<*mut PWSTR>,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI unprotect failed: {e}"))?;

        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(out_blob.pbData as _)));
        Ok(result)
    }
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "Nens";
const LEGACY_VALUE_NAME: &str = "MyNotch";

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let subkey = to_wide_null(RUN_KEY);
        let val_name = to_wide_null(VALUE_NAME);
        let leg_name = to_wide_null(LEGACY_VALUE_NAME);
        let mut hkey = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut ok = RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            None,
            None,
            None,
        )
        .is_ok();
        if !ok {
            ok = RegQueryValueExW(
                hkey,
                PCWSTR(leg_name.as_ptr()),
                None,
                None,
                None,
                None,
            )
            .is_ok();
        }
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn set_startup_enabled(enable: bool) -> Result<(), String> {
    unsafe {
        let subkey = to_wide_null(RUN_KEY);
        let val_name = to_wide_null(VALUE_NAME);
        let leg_name = to_wide_null(LEGACY_VALUE_NAME);
        let mut hkey = Default::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("RegOpenKeyExW failed: {e}"))?;

        let _ = RegDeleteValueW(hkey, PCWSTR(leg_name.as_ptr()));
        let result = if enable {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let quoted = format!("\"{}\"", exe.display());
            let wdata = to_wide_null(&quoted);
            let bytes = std::slice::from_raw_parts(wdata.as_ptr() as *const u8, wdata.len() * 2);
            RegSetValueExW(
                hkey,
                PCWSTR(val_name.as_ptr()),
                Some(0),
                REG_SZ,
                Some(bytes),
            )
            .ok()
            .map_err(|e| format!("RegSetValueExW failed: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        if let Err(ref e) = result {
            logger::error(&format!("set_startup_enabled({enable}) error: {e}"));
        } else {
            logger::info(&format!("Registry startup key updated: enabled={enable}"));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip() {
        let secret = b"test-gemini-key-123456";
        let enc = dpapi_protect(secret).expect("dpapi protect");
        assert_ne!(enc, secret);
        let dec = dpapi_unprotect(&enc).expect("dpapi unprotect");
        assert_eq!(dec, secret);
    }

    #[test]
    fn hotkey_label_formatting() {
        let hk = HotkeySpec { modifiers: 0x0003, vk: 0x20 };
        assert_eq!(hk.display_string(), "Ctrl + Alt + Space");
    }

    #[test]
    fn deprecated_model_detection_and_defaults() {
        assert!(is_deprecated_model("gemini-4-neon"));
        assert!(is_deprecated_model("gemini-3.8-pro"));
        assert!(is_deprecated_model("gemini-2.5-flash"));
        assert!(is_deprecated_model("gemini-2.5-flash-lite"));
        assert!(is_deprecated_model("gemini-2.5-pro"));
        assert!(is_deprecated_model("gemini-1.5-pro"));
        assert!(!is_deprecated_model("gemini-3.5-flash-lite"));
        assert!(!is_deprecated_model("gemini-flash-lite-latest"));
        assert!(!is_deprecated_model("gemini-3-flash-preview"));
        assert!(!is_deprecated_model("gemini-3.8-flash"));
        let cfg = AppConfig::default();
        assert_eq!(cfg.ai_model, "gemini-3.5-flash-lite");
        assert_eq!(cfg.recorder.max_duration_secs, 0);
        assert!((cfg.outside_click_hide_delay_secs - 2.5).abs() < 0.01);
        assert_eq!(cfg.motion_preset, MotionPreset::FluidIos);
        assert_eq!(cfg.theme, ThemeKind::ClassicSolidBlack);
        assert!(cfg.launch_at_startup);
        assert!(cfg.remember_last_tab);
        assert!(cfg.daily_glance_enabled);
        assert!(cfg.follow_active_monitor);
        assert!(cfg.monitor_droplet_transition);
        assert_eq!(cfg.expanded_size_preset, ExpandedSizePreset::Compact);
        assert!((cfg.spring_speed_scale - 0.50).abs() < 0.001);
        assert!((cfg.magnetic_edge_pull_strength - 1.46).abs() < 0.001);
        assert!((cfg.snap_break_distance_px - 57.0).abs() < 0.01);
        assert!((cfg.droplet_ripple_intensity - 1.07).abs() < 0.001);
        assert!((cfg.specular_rim_intensity - 0.0).abs() < 0.001);
        assert!((cfg.corner_roundness - 1.35).abs() < 0.001);
        assert!((cfg.visualizer_sensitivity - 1.71).abs() < 0.001);
        assert!((cfg.float_lyrics_max_width - 606.0).abs() < 0.01);
        assert!((cfg.mascot_peek_interval_secs - 30.0).abs() < 0.01);
        assert_eq!(cfg.mascot_eye_tint, [255, 255, 255]);
        assert_eq!(cfg.floating_lyrics_style, FloatingLyricsStyle::KineticWavePop);
        assert_eq!(cfg.recorder.target, RecTarget::Region);
        assert_eq!(cfg.recorder.resolution, RecResolution::R1080p);
        assert_eq!(cfg.recorder.fps, RecFps::Fps60);
        assert_eq!(cfg.recorder.format, RecFormat::Mp4);
        assert_eq!(cfg.recorder.quality, RecQuality::Balanced);
        assert!(cfg.show_system_monitor);
        assert!(cfg.show_network_in_monitor);
        assert_eq!(cfg.phone_drop.listen_port, 47821);
        assert_eq!(generate_pairing_token_256().len(), 64);
        assert_eq!(MascotExpression::ALL.len(), 20);
        assert!(cfg.mascot_expr_enabled.iter().all(|&v| v));
        assert!(cfg.effective_models().iter().all(|m| !is_deprecated_model(m)));
    }

    #[test]
    fn legacy_theme_and_missing_phone_drop_migrate_cleanly() {
        let mut val = serde_json::to_value(AppConfig::default()).unwrap();
        val["theme"] = serde_json::Value::String("CrystalLiquidGlass".into());
        val["remember_last_tab"] = serde_json::Value::Bool(false);
        if let Some(obj) = val.as_object_mut() {
            obj.remove("phone_drop");
        }
        let parsed: AppConfig = serde_json::from_value(val).unwrap();
        assert_eq!(parsed.theme, ThemeKind::ClassicSolidBlack);
        assert!(!parsed.remember_last_tab); // existing user value preserved!
        assert_eq!(parsed.phone_drop.listen_port, 47821);
        assert!(parsed.phone_drop.paired_device.is_none());
        assert_eq!(parsed.shape_mode, NotchShapeMode::MacBookNotch);
        assert!(parsed.album_liquid_bg_enabled);
        assert!(parsed.ui_micro_sounds_enabled);
    }

    #[test]
    fn backup_export_and_import_roundtrip() {
        let mut cfg = AppConfig::default();
        cfg.shape_mode = NotchShapeMode::DynamicIsland;
        cfg.album_liquid_bg_intensity = 1.15;
        cfg.ui_micro_sounds_volume = 0.55;
        cfg.gemini_api_key = "should-not-leak".into();

        let tmp = std::env::temp_dir().join(format!("mynotch_test_backup_{}.json", std::process::id()));
        export_config_backup(&cfg, &tmp).expect("export backup");
        let raw = fs::read_to_string(&tmp).expect("read backup");
        assert!(!raw.contains("should-not-leak"));

        let parsed = serde_json::from_str::<MyNotchBackup>(&raw).expect("parse wrapper");
        assert_eq!(parsed.config.shape_mode, NotchShapeMode::DynamicIsland);
        assert!((parsed.config.album_liquid_bg_intensity - 1.15).abs() < 0.001);
        assert!((parsed.config.ui_micro_sounds_volume - 0.55).abs() < 0.001);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn multi_device_phone_drop_migration_and_switching() {
        let legacy = PairedPhoneDevice {
            phone_name: "Pixel".into(),
            phone_lan_ip: "192.168.1.50".into(),
            phone_tailscale_ip: String::new(),
            phone_port: 47821,
            paired_at_epoch: 100,
        };
        let mut cfg = AppConfig::default();
        cfg.phone_drop.paired_device = Some(legacy.clone());
        sanitize_loaded_config(&mut cfg);
        assert_eq!(cfg.phone_drop.paired_devices.len(), 1);
        assert_eq!(cfg.phone_drop.active_device_idx, 0);
        assert_eq!(cfg.phone_drop.paired_device.as_ref().unwrap().phone_name, "Pixel");

        let dev2 = PairedPhoneDevice {
            phone_name: "Galaxy".into(),
            phone_lan_ip: "192.168.1.88".into(),
            phone_tailscale_ip: "100.64.0.9".into(),
            phone_port: 47821,
            paired_at_epoch: 200,
        };
        cfg.phone_drop.upsert_paired_device(dev2);
        assert_eq!(cfg.phone_drop.paired_devices.len(), 2);
        assert_eq!(cfg.phone_drop.active_device_idx, 1);
        assert_eq!(cfg.phone_drop.paired_device.as_ref().unwrap().phone_name, "Galaxy");

        assert!(cfg.phone_drop.select_active_device(0));
        assert_eq!(cfg.phone_drop.paired_device.as_ref().unwrap().phone_name, "Pixel");

        let removed = cfg.phone_drop.remove_paired_device(0).expect("remove first");
        assert_eq!(removed.phone_name, "Pixel");
        assert_eq!(cfg.phone_drop.paired_devices.len(), 1);
        assert_eq!(cfg.phone_drop.paired_device.as_ref().unwrap().phone_name, "Galaxy");
    }
}
