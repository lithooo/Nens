use super::*;

pub(super) fn default_collapse_delay() -> f32 {
    3.0
}

pub(super) fn default_hide_delay() -> f32 {
    4.0
}

pub(super) fn default_outside_click_hide_delay() -> f32 {
    2.5
}

pub(super) fn default_true() -> bool {
    true
}

pub(super) fn default_drag_detect_margin_px() -> u32 {
    48
}

pub(super) fn default_calendar_lead_mins() -> u32 {
    30
}

pub(super) fn default_calendar_sync_interval_mins() -> u32 {
    30
}

pub fn default_media_ambient_glow() -> bool {
    true
}

pub(super) fn default_one() -> f32 {
    1.0
}

pub(super) fn default_focus_volume() -> f32 {
    0.45
}

pub(super) fn default_peek_interval() -> f32 {
    30.0
}

pub(super) fn default_peek_duration() -> f32 {
    4.0
}

pub(super) fn default_spring_speed() -> f32 {
    0.50
}

pub(super) fn default_dock_reveal_speed() -> f32 {
    1.0
}

pub(super) fn default_spring_damping() -> f32 {
    1.0
}

pub(super) fn default_magnetic_strength() -> f32 {
    1.46
}

pub(super) fn default_snap_break_distance() -> f32 {
    57.0
}

pub(super) fn default_droplet_ripple() -> f32 {
    1.07
}

pub(super) fn default_specular_rim() -> f32 {
    0.0
}

pub(super) fn default_corner_roundness() -> f32 {
    1.35
}

pub(super) fn default_visualizer_sensitivity() -> f32 {
    1.71
}

pub(super) fn default_eye_tint() -> [u8; 3] {
    [255, 255, 255]
}

pub(super) fn default_hint_opacity() -> f32 {
    0.32
}

pub(super) fn default_float_lyrics_max_w() -> f32 {
    606.0
}

pub(super) fn default_album_liquid_intensity() -> f32 {
    0.78
}

pub(super) fn default_micro_sound_vol() -> f32 {
    0.38
}

pub const EYE_TINT_PRESETS: [(&str, [u8; 3]); 5] = [
    ("White", [255, 255, 255]),
    ("Sky", [125, 211, 252]),
    ("Mint", [110, 231, 183]),
    ("Amber", [253, 214, 120]),
    ("Rose", [253, 164, 175]),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PageId {
    #[default]
    Music,
    Shelf,
    Ai,
    Prayer,
    #[serde(alias = "Studio")]
    Focus,
    Record,
    Mirror,
    Widgets,
    Calendar,
}

impl PageId {
    pub const ALL: [PageId; 9] = [
        PageId::Music,
        PageId::Shelf,
        PageId::Ai,
        PageId::Prayer,
        PageId::Focus,
        PageId::Record,
        PageId::Mirror,
        PageId::Widgets,
        PageId::Calendar,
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
            PageId::Calendar => "Calendar",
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
            PageId::Calendar => "Local Events, Monthly Grid & .ics Calendar Sync",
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
        PageConfig { id: PageId::Calendar, enabled: true },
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

pub(super) fn deserialize_mascot_expr_enabled<'de, D>(deserializer: D) -> Result<[bool; 20], D::Error>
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

pub(super) fn default_media_bg_custom_rgb() -> [u8; 3] {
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

pub(super) fn default_persona_id() -> String {
    "default".to_string()
}

pub(super) fn default_hover_open_delay_ms() -> u32 {
    140
}

pub(super) fn default_hidden_trigger_width() -> f32 {
    68.0
}

pub(super) fn default_hidden_trigger_height() -> f32 {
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

pub(super) fn default_ui_sound_volume() -> f32 {
    0.75
}

pub(super) fn default_downloads_auto_shelf_ttl_mins() -> u32 {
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

pub(super) fn default_ai_model() -> String {
    "gemini-3.5-flash-lite".to_string()
}

pub fn default_live_models() -> Vec<String> {
    vec![
        "gemini-2.5-flash-native-audio-latest".to_string(),
        "gemini-2.5-flash-native-audio-preview-12-2025".to_string(),
        "gemini-3.1-flash-live-preview".to_string(),
    ]
}

pub(super) fn default_live_model() -> String {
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

/// Modifier key held while approaching the top screen edge to temporarily prevent hover auto-open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HoverBypassModifier {
    Off,
    #[default]
    Alt,
    Shift,
    Ctrl,
}

impl HoverBypassModifier {
    pub const ALL: [HoverBypassModifier; 4] = [
        HoverBypassModifier::Off,
        HoverBypassModifier::Alt,
        HoverBypassModifier::Shift,
        HoverBypassModifier::Ctrl,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HoverBypassModifier::Off => "Off",
            HoverBypassModifier::Alt => "Alt",
            HoverBypassModifier::Shift => "Shift",
            HoverBypassModifier::Ctrl => "Ctrl",
        }
    }
}

/// Power & animation budget profile for Nens on laptop battery or low-power mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NotchPowerMode {
    #[default]
    Normal,
    Light,
    UltraBatterySaver,
}

impl NotchPowerMode {
    pub const ALL: [NotchPowerMode; 3] = [
        NotchPowerMode::Normal,
        NotchPowerMode::Light,
        NotchPowerMode::UltraBatterySaver,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NotchPowerMode::Normal => "Normal",
            NotchPowerMode::Light => "Light",
            NotchPowerMode::UltraBatterySaver => "Ultra Saver",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            NotchPowerMode::Normal => "Full 60-144Hz springs & animations",
            NotchPowerMode::Light => "30Hz animation cap & slower background polling",
            NotchPowerMode::UltraBatterySaver => "No springs, glow, visualizer, or marquee animations",
        }
    }
}

fn default_true_widget() -> bool {
    true
}

/// Identifiers for every widget card available in `CarouselPage::Widgets` and floating desktop windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WidgetId {
    Weather,
    Clock,
    SystemVitals,
    QuickActions,
    PowerPerformance,
    ConnectedDevicesBattery,
    CodingAgentsDevStatus,
    QuickNotesScratchpad,
    LiveTicker,
}

impl WidgetId {
    pub const ALL: [WidgetId; 9] = [
        WidgetId::Weather,
        WidgetId::Clock,
        WidgetId::SystemVitals,
        WidgetId::QuickActions,
        WidgetId::PowerPerformance,
        WidgetId::ConnectedDevicesBattery,
        WidgetId::CodingAgentsDevStatus,
        WidgetId::QuickNotesScratchpad,
        WidgetId::LiveTicker,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WidgetId::Weather => "Weather",
            WidgetId::Clock => "Clock & Date",
            WidgetId::SystemVitals => "System Vitals",
            WidgetId::QuickActions => "Quick Actions",
            WidgetId::PowerPerformance => "Power & Performance",
            WidgetId::ConnectedDevicesBattery => "Connected Devices Battery",
            WidgetId::CodingAgentsDevStatus => "Coding Agents & Dev Status",
            WidgetId::QuickNotesScratchpad => "Quick Notes",
            WidgetId::LiveTicker => "Live Ticker",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            WidgetId::Weather => "Weather",
            WidgetId::Clock => "Clock",
            WidgetId::SystemVitals => "Vitals",
            WidgetId::QuickActions => "Quick Actions",
            WidgetId::PowerPerformance => "Power Plan",
            WidgetId::ConnectedDevicesBattery => "BT Battery",
            WidgetId::CodingAgentsDevStatus => "Dev Status",
            WidgetId::QuickNotesScratchpad => "Notes",
            WidgetId::LiveTicker => "Ticker",
        }
    }
}

/// Configurable feed modes for `WidgetId::LiveTicker`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LiveTickerMode {
    #[default]
    Currencies,
    Crypto,
    Stocks,
    Sports,
}

impl LiveTickerMode {
    pub const ALL: [Self; 4] = [Self::Currencies, Self::Crypto, Self::Stocks, Self::Sports];

    pub fn label(self) -> &'static str {
        match self {
            Self::Currencies => "Currencies",
            Self::Crypto => "Crypto",
            Self::Stocks => "Stocks",
            Self::Sports => "Live Sports",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Currencies => "FX",
            Self::Crypto => "Crypto",
            Self::Stocks => "Stocks",
            Self::Sports => "Sports",
        }
    }

    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Currencies => Self::Crypto,
            Self::Crypto => Self::Stocks,
            Self::Stocks => Self::Sports,
            Self::Sports => Self::Currencies,
        }
    }
}

/// Grid span presets for Bento widget cards (`1×1` up to full `3×3` grid).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum WidgetSpan {
    #[default]
    Small1x1,
    Wide2x1,
    FullWidth3x1,
    Tall1x2,
    Large2x2,
    WideTall3x2,
    Tall1x3,
    Wide2x3,
    FullGrid3x3,
}

impl WidgetSpan {
    pub const ALL: [WidgetSpan; 9] = [
        WidgetSpan::Small1x1,
        WidgetSpan::Wide2x1,
        WidgetSpan::FullWidth3x1,
        WidgetSpan::Tall1x2,
        WidgetSpan::Large2x2,
        WidgetSpan::WideTall3x2,
        WidgetSpan::Tall1x3,
        WidgetSpan::Wide2x3,
        WidgetSpan::FullGrid3x3,
    ];

    #[inline]
    pub const fn cols(self) -> usize {
        match self {
            Self::Small1x1 | Self::Tall1x2 | Self::Tall1x3 => 1,
            Self::Wide2x1 | Self::Large2x2 | Self::Wide2x3 => 2,
            Self::FullWidth3x1 | Self::WideTall3x2 | Self::FullGrid3x3 => 3,
        }
    }

    #[inline]
    pub const fn rows(self) -> usize {
        match self {
            Self::Small1x1 | Self::Wide2x1 | Self::FullWidth3x1 => 1,
            Self::Tall1x2 | Self::Large2x2 | Self::WideTall3x2 => 2,
            Self::Tall1x3 | Self::Wide2x3 | Self::FullGrid3x3 => 3,
        }
    }

    #[inline]
    pub const fn from_cols_rows(cols: usize, rows: usize) -> Self {
        match (cols, rows) {
            (0..=1, 0..=1) => Self::Small1x1,
            (2, 0..=1) => Self::Wide2x1,
            (3.., 0..=1) => Self::FullWidth3x1,
            (0..=1, 2) => Self::Tall1x2,
            (2, 2) => Self::Large2x2,
            (3.., 2) => Self::WideTall3x2,
            (0..=1, 3..) => Self::Tall1x3,
            (2, 3..) => Self::Wide2x3,
            (3.., 3..) => Self::FullGrid3x3,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Small1x1 => "1×1",
            Self::Wide2x1 => "2×1",
            Self::FullWidth3x1 => "3×1",
            Self::Tall1x2 => "1×2",
            Self::Large2x2 => "2×2",
            Self::WideTall3x2 => "3×2",
            Self::Tall1x3 => "1×3",
            Self::Wide2x3 => "2×3",
            Self::FullGrid3x3 => "3×3",
        }
    }

    #[inline]
    pub const fn default_for(id: WidgetId) -> Self {
        match id {
            WidgetId::Weather
            | WidgetId::Clock
            | WidgetId::QuickActions
            | WidgetId::ConnectedDevicesBattery => Self::Small1x1,
            WidgetId::SystemVitals
            | WidgetId::PowerPerformance
            | WidgetId::CodingAgentsDevStatus
            | WidgetId::LiveTicker => Self::Wide2x1,
            WidgetId::QuickNotesScratchpad => Self::Tall1x2,
        }
    }

    #[inline]
    pub const fn supported_spans(_id: WidgetId) -> &'static [WidgetSpan] {
        &Self::ALL
    }

    #[must_use]
    pub fn nearest_supported(_id: WidgetId, want_cols: usize, want_rows: usize) -> Self {
        Self::from_cols_rows(want_cols.clamp(1, 3), want_rows.clamp(1, 3))
    }
}

/// Returns the supported Bento `WidgetSpan` sizes for `widget_kind`.
#[inline]
pub const fn supported_spans(widget_kind: WidgetId) -> &'static [WidgetSpan] {
    WidgetSpan::supported_spans(widget_kind)
}

/// Persistent Snap-Grid & Floating Desktop state for an individual widget card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetSlotConfig {
    pub id: WidgetId,
    #[serde(default = "default_true_widget")]
    pub enabled: bool,
    #[serde(default)]
    pub detached: bool,
    #[serde(default)]
    pub floating_x: Option<i32>,
    #[serde(default)]
    pub floating_y: Option<i32>,
    #[serde(default = "default_true_widget")]
    pub always_on_top: bool,
    #[serde(default)]
    pub span: Option<WidgetSpan>,
}

impl WidgetSlotConfig {
    pub fn new(id: WidgetId) -> Self {
        Self {
            id,
            enabled: id != WidgetId::LiveTicker,
            detached: false,
            floating_x: None,
            floating_y: None,
            always_on_top: true,
            span: None,
        }
    }

    #[inline]
    pub fn effective_span(&self) -> WidgetSpan {
        self.span
            .filter(|sp| WidgetSpan::supported_spans(self.id).contains(sp))
            .unwrap_or_else(|| WidgetSpan::default_for(self.id))
    }
}

/// Pure section identifier matching Settings Studio sections for scoped per-section reset.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigSectionId {
    General,
    DisplayAutoHide,
    Appearance,
    Pages,
    Widgets,
    MusicLyrics,
    Ai,
    Prayer,
    ShelfClipboard,
    Recorder,
    PhoneDrop,
    HudPopups,
    Calendar,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarSubscription {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub url_or_path: String,
    #[serde(default = "default_true_widget")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NotchSizePreset {
    CompactHardware,
    #[default]
    Standard,
    WideStudio,
}

impl NotchSizePreset {
    pub const ALL: [Self; 3] = [Self::CompactHardware, Self::Standard, Self::WideStudio];

    pub fn label(self) -> &'static str {
        match self {
            Self::CompactHardware => "Compact (-20%)",
            Self::Standard => "Standard",
            Self::WideStudio => "Wide Studio",
        }
    }

    pub fn width_multiplier(self) -> f32 {
        match self {
            Self::CompactHardware => 0.80,
            Self::Standard => 1.00,
            Self::WideStudio => 1.22,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NotchCornerPreset {
    Pill,
    #[default]
    Squircle,
    Architectural,
}

impl NotchCornerPreset {
    pub const ALL: [Self; 3] = [Self::Pill, Self::Squircle, Self::Architectural];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pill => "Pill",
            Self::Squircle => "Squircle (G2)",
            Self::Architectural => "Architectural",
        }
    }

    pub fn roundness_multiplier(self) -> f32 {
        match self {
            Self::Pill => 1.32,
            Self::Squircle => 1.00,
            Self::Architectural => 0.45,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UiDensity {
    Compact,
    #[default]
    Comfortable,
}

impl UiDensity {
    pub const ALL: [Self; 2] = [Self::Compact, Self::Comfortable];

    pub fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Comfortable => "Comfortable",
        }
    }

    pub fn pad_scale(self) -> f32 {
        match self {
            Self::Compact => 0.78,
            Self::Comfortable => 1.00,
        }
    }

    pub fn font_scale_mul(self) -> f32 {
        match self {
            Self::Compact => 0.94,
            Self::Comfortable => 1.00,
        }
    }

    pub fn expanded_pad_dip(self) -> f32 {
        match self {
            Self::Compact => 14.0,
            Self::Comfortable => 20.0,
        }
    }
}

pub const OLED_ACCENT_SWATCHES: [(&str, &str); 8] = [
    ("Blue", "#3B82F6"),
    ("Indigo", "#818CF8"),
    ("Cyan", "#38BDF8"),
    ("Emerald", "#34D399"),
    ("Amber", "#FBBF24"),
    ("Rose", "#FB7185"),
    ("Violet", "#A78BFA"),
    ("Pearl", "#E4E4E7"),
];

pub fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() != 6 || !clean.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
    let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
    let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
    Some([r, g, b])
}

pub fn format_hex_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

pub fn default_focus_distraction_keywords() -> Vec<String> {
    vec![
        "youtube".into(),
        "reddit".into(),
        "discord".into(),
        "steam".into(),
        "twitter".into(),
        "tiktok".into(),
    ]
}

pub fn default_live_ticker_fx_pairs() -> String {
    "USD/EGP, EUR/EGP".into()
}

pub fn default_live_ticker_crypto() -> String {
    "BTC, ETH".into()
}

pub fn default_live_ticker_stocks() -> String {
    "NVDA, AAPL".into()
}

pub fn default_live_ticker_sports() -> String {
    "Real Madrid, Liverpool, Al Ahly".into()
}

pub fn default_marquee_speed() -> f32 {
    28.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum VisualizerStyle {
    #[default]
    ClassicBars,
    LiquidWave,
    DotMatrixOled,
    MirroredCenterBars,
    MinimalPulse,
}

impl VisualizerStyle {
    pub const ALL: [Self; 5] = [
        Self::ClassicBars,
        Self::LiquidWave,
        Self::DotMatrixOled,
        Self::MirroredCenterBars,
        Self::MinimalPulse,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ClassicBars => "Classic Bars",
            Self::LiquidWave => "Liquid Wave",
            Self::DotMatrixOled => "Dot Matrix",
            Self::MirroredCenterBars => "Mirrored Bars",
            Self::MinimalPulse => "Minimal Pulse",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AlbumArtStyle {
    #[default]
    Squircle,
    SpinningVinyl,
    BlurredHeader,
}

impl AlbumArtStyle {
    pub const ALL: [Self; 3] = [Self::Squircle, Self::SpinningVinyl, Self::BlurredHeader];

    pub fn label(self) -> &'static str {
        match self {
            Self::Squircle => "Squircle",
            Self::SpinningVinyl => "Spinning Vinyl",
            Self::BlurredHeader => "Blurred Header",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FontPreset {
    #[default]
    GeometricModern,
    TechMono,
    EditorialClean,
}

impl FontPreset {
    pub const ALL: [Self; 3] = [
        Self::GeometricModern,
        Self::TechMono,
        Self::EditorialClean,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::GeometricModern => "Geometric Modern",
            Self::TechMono => "Tech Mono",
            Self::EditorialClean => "Editorial Clean",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NotchExpansionStyle {
    #[default]
    ElasticStretch,
    VerticalDrop,
    CalmFadeScale,
}

impl NotchExpansionStyle {
    pub const ALL: [Self; 3] = [
        Self::ElasticStretch,
        Self::VerticalDrop,
        Self::CalmFadeScale,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ElasticStretch => "Elastic Stretch",
            Self::VerticalDrop => "Vertical Drop",
            Self::CalmFadeScale => "Calm Fade Scale",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DockBarStyle {
    #[default]
    IconsOnly,
    IconsWithActiveLabel,
    MinimalDots,
}

impl DockBarStyle {
    pub const ALL: [Self; 3] = [
        Self::IconsOnly,
        Self::IconsWithActiveLabel,
        Self::MinimalDots,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::IconsOnly => "Icons Only",
            Self::IconsWithActiveLabel => "Active Label",
            Self::MinimalDots => "Minimal Dots",
        }
    }
}

