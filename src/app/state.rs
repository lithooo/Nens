use super::*;

/// Logical DIP canvas size — fits max 1.50x scale across all dynamic per-page sizes
/// while SetWindowRgn tightly hugs only the visible notch bounds.
pub const CANVAS_LOGICAL_W: f32 = 1120.0;
pub const CANVAS_LOGICAL_H: f32 = 540.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotchLifecycle {
    Hidden,
    EyesPeek,
    Collapsed,
    Expanded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarouselPage {
    Music = 0,
    Shelf = 1,
    Ai = 2,
    Prayer = 3,
    Focus = 4,
    Record = 5,
    Mirror = 6,
    Widgets = 7,
}

impl CarouselPage {
    #[allow(dead_code)]
    pub const ALL: [CarouselPage; 8] = [
        CarouselPage::Music,
        CarouselPage::Shelf,
        CarouselPage::Ai,
        CarouselPage::Prayer,
        CarouselPage::Focus,
        CarouselPage::Record,
        CarouselPage::Mirror,
        CarouselPage::Widgets,
    ];

    pub fn from_page_id(id: PageId) -> Self {
        match id {
            PageId::Music => CarouselPage::Music,
            PageId::Shelf => CarouselPage::Shelf,
            PageId::Ai => CarouselPage::Ai,
            PageId::Prayer => CarouselPage::Prayer,
            PageId::Focus => CarouselPage::Focus,
            PageId::Record => CarouselPage::Record,
            PageId::Mirror => CarouselPage::Mirror,
            PageId::Widgets => CarouselPage::Widgets,
        }
    }

    pub fn to_page_id(self) -> PageId {
        match self {
            CarouselPage::Music => PageId::Music,
            CarouselPage::Shelf => PageId::Shelf,
            CarouselPage::Ai => PageId::Ai,
            CarouselPage::Prayer => PageId::Prayer,
            CarouselPage::Focus => PageId::Focus,
            CarouselPage::Record => PageId::Record,
            CarouselPage::Mirror => PageId::Mirror,
            CarouselPage::Widgets => PageId::Widgets,
        }
    }

    pub fn label(self) -> &'static str {
        self.to_page_id().label()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveActivity {
    MediaPlaying,
    ProcessActive,
    FocusSoundPlaying,
    VoiceRecording,
    WebcamActive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MascotContextOverride {
    #[default]
    None,
    DragTrack,
    TransferJoy,
    LowBatteryAlert,
    PomodoroFocused,
    NotificationPeek,
    LateNightSleepy,
}

#[allow(dead_code)]
pub fn classify_mascot_context(
    drag_near: bool,
    battery_low: bool,
    pomodoro_focus_active: bool,
    local_hour: u16,
) -> MascotContextOverride {
    classify_mascot_context_wave4(
        drag_near,
        false,
        battery_low,
        pomodoro_focus_active,
        false,
        local_hour,
    )
}

pub fn classify_mascot_context_wave4(
    drag_near: bool,
    transfer_joy: bool,
    battery_low: bool,
    focus_timer_active: bool,
    notif_peek: bool,
    local_hour: u16,
) -> MascotContextOverride {
    if drag_near {
        MascotContextOverride::DragTrack
    } else if transfer_joy {
        MascotContextOverride::TransferJoy
    } else if battery_low {
        MascotContextOverride::LowBatteryAlert
    } else if focus_timer_active {
        MascotContextOverride::PomodoroFocused
    } else if notif_peek {
        MascotContextOverride::NotificationPeek
    } else if local_hour < 5 || local_hour >= 23 {
        MascotContextOverride::LateNightSleepy
    } else {
        MascotContextOverride::None
    }
}

#[derive(Debug, Clone)]
pub struct MascotEyeState {
    pub blink_t: f32,
    pub blink_closing: bool,
    pub blink_active: bool,
    pub next_blink_ms: u64,
    pub double_blink_pending: bool,
    pub sleep_t: Spring,
    pub gaze_x: Spring,
    pub gaze_y: Spring,
    pub wake_perk_t: Spring,
    pub last_activity_ms: u64,
    pub wink_t: f32,
    pub wink_right: bool,
    pub happy_squint_t: Spring,
    pub expression_timer_ms: u64,
    pub expr_started_ms: u64,
    pub expr_settle_until_ms: u64,
    pub current_expression: u8,
    pub active_expr: MascotExpression,
    pub expr_phase: f32,
    pub last_picked_expr: Option<MascotExpression>,
    pub consecutive_expr_count: u8,
}

impl MascotEyeState {
    pub fn new(now_ms: u64) -> Self {
        Self {
            blink_t: 0.0,
            blink_closing: false,
            blink_active: false,
            next_blink_ms: now_ms + 3200,
            double_blink_pending: false,
            sleep_t: Spring::new(0.0, 90.0, 18.0),
            gaze_x: Spring::new(0.0, 180.0, 22.0),
            gaze_y: Spring::new(0.0, 180.0, 22.0),
            wake_perk_t: Spring::new(0.0, 240.0, 18.0),
            last_activity_ms: now_ms,
            wink_t: 0.0,
            wink_right: false,
            happy_squint_t: Spring::new(0.0, 160.0, 20.0),
            expression_timer_ms: now_ms + 4200,
            expr_started_ms: now_ms,
            expr_settle_until_ms: 0,
            current_expression: 0,
            active_expr: MascotExpression::SoftBlink,
            expr_phase: 0.0,
            last_picked_expr: None,
            consecutive_expr_count: 0,
        }
    }
}

pub fn mascot_expr_duration_ms(e: MascotExpression) -> u64 {
    match e {
        MascotExpression::SoftBlink => 1_800,
        MascotExpression::DoubleBlink => 1_650,
        MascotExpression::PlayfulWink => 1_850,
        MascotExpression::HappyArcs => 2_000,
        MascotExpression::CuriousLook => 2_100,
        MascotExpression::SleepyDoze => 2_400,
        MascotExpression::SurprisedWide => 1_800,
        MascotExpression::SparkleStarry => 2_100,
        MascotExpression::ShyGlance => 2_000,
        MascotExpression::CheekySideEye => 2_000,
        MascotExpression::BouncyJoy => 1_950,
        MascotExpression::CozySquint => 2_050,
        MascotExpression::HeartGlow => 2_150,
        MascotExpression::CozyDrowsy => 2_350,
        MascotExpression::HappyBounce => 1_950,
        MascotExpression::CheekyWink => 1_900,
        MascotExpression::CuriousLookAround => 2_250,
        MascotExpression::StarburstJoy => 2_150,
        MascotExpression::ShyPeek => 2_050,
        MascotExpression::ZenCalm => 2_300,
    }
}

pub fn pick_enabled_mascot_expression_anti_repeat(
    enabled: &[bool; 20],
    seed: u64,
    last: Option<MascotExpression>,
    consecutive_count: u8,
) -> (MascotExpression, u8) {
    let mut avail: Vec<MascotExpression> = MascotExpression::ALL
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, _)| enabled[*i])
        .map(|(_, e)| e)
        .collect();
    if avail.is_empty() {
        return (MascotExpression::SoftBlink, 1);
    }
    if avail.len() >= 2 && consecutive_count >= 2 {
        if let Some(prev_expr) = last {
            avail.retain(|&e| e != prev_expr);
        }
    }
    let idx = ((seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)) >> 24)
        as usize
        % avail.len();
    let picked = avail[idx];
    let next_count = if Some(picked) == last {
        consecutive_count.saturating_add(1)
    } else {
        1
    };
    (picked, next_count)
}

#[allow(dead_code)]
pub fn pick_enabled_mascot_expression(
    enabled: &[bool; 20],
    seed: u64,
    prev: MascotExpression,
) -> MascotExpression {
    let (picked, _) = pick_enabled_mascot_expression_anti_repeat(enabled, seed, Some(prev), 2);
    picked
}

#[derive(Debug, Clone, Default)]
pub struct TabSwipeVelocityTracker {
    pub samples: Vec<(u64, f32)>,
    pub accum: f32,
    pub last_event_ms: u64,
    pub last_commit_ms: u64,
}

impl TabSwipeVelocityTracker {
    /// Records a normalized wheel/trackpad delta (`1.0` = one standard wheel notch) and
    /// returns the current swipe velocity in notches/second.
    pub fn push_delta(&mut self, delta: f32, now_ms: u64) -> f32 {
        if now_ms.saturating_sub(self.last_event_ms) > 160 {
            self.samples.clear();
            self.accum = 0.0;
        }
        self.last_event_ms = now_ms;
        self.samples.retain(|&(ts, _)| now_ms.saturating_sub(ts) <= 160);
        if self.samples.len() >= 12 {
            let excess = self.samples.len() - 11;
            self.samples.drain(0..excess);
        }
        self.samples.push((now_ms, delta));
        self.accum += delta;

        if self.samples.len() >= 2 {
            let span_ms = now_ms.saturating_sub(self.samples[0].0).max(25);
            let total: f32 = self.samples.iter().map(|s| s.1).sum();
            total / (span_ms as f32 / 1000.0)
        } else {
            delta * 8.0
        }
    }

    /// Maps swipe velocity (notches/s) and accumulated delta to discrete page steps (`[-max_steps, max_steps]`).
    #[must_use]
    pub fn compute_flick_steps(velocity: f32, accum: f32, max_steps: isize) -> isize {
        let v = velocity.abs();
        let mag = if v >= 32.0 {
            3
        } else if v >= 18.0 {
            2
        } else if v >= 6.0 || accum.abs() >= 0.85 {
            1
        } else {
            0
        };
        if mag == 0 {
            return 0;
        }
        let dir = if velocity.abs() > 0.05 {
            velocity.signum() as isize
        } else if accum.abs() > 0.01 {
            accum.signum() as isize
        } else {
            0
        };
        (dir * mag).clamp(-max_steps, max_steps)
    }

    /// Smooth asymptotic rubber-band resistance at first/last tab boundaries.
    #[allow(dead_code)]
    #[must_use]
    pub fn rubber_band_offset(overshoot: f32) -> f32 {
        overshoot / (1.0 + overshoot.abs() * 0.65)
    }

    pub fn consume_wheel_event(
        &mut self,
        delta_notches: f32,
        now_ms: u64,
        max_steps: isize,
    ) -> Option<isize> {
        if delta_notches.abs() < 0.001 {
            return None;
        }
        if self.last_commit_ms != 0 && now_ms.saturating_sub(self.last_commit_ms) < 110 {
            return None;
        }
        let vel = self.push_delta(delta_notches, now_ms);
        let steps = Self::compute_flick_steps(vel, self.accum, max_steps);
        if steps != 0 {
            self.accum = 0.0;
            self.samples.clear();
            self.last_commit_ms = now_ms;
            Some(steps)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfMode {
    Files,
    Clipboard,
    Phone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotesEditTarget {
    #[default]
    None,
    TodoAdd,
    QuickNote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillContentKey {
    EyesPeek,
    DragHover,
    PrayerReminder,
    WindowsNotif(u32),
    PhoneTransfer,
    Hud(HudKind, u64),
    FloatingLyrics,
    VoiceListening,
    RecCountdown,
    Recording,
    FocusTimer,
    GeminiLive,
    MediaTrack(u64),
    ProcessMonitor,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredNotificationSource {
    Phone,
    Windows,
}

#[derive(Debug, Clone)]
pub struct StoredNotification {
    pub id: u64,
    pub source: StoredNotificationSource,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub received_at_ms: u64,
    pub is_read: bool,
    pub unread_count: u32,
    pub replied: bool,
    pub can_reply: bool,
    pub reply_key: String,
    pub is_call: bool,
    pub image_path: Option<PathBuf>,
    pub voice_note_secs: Option<u16>,
    pub sbn_key: String,
    pub group_key: String,
    pub messages: Vec<crate::widgets::phone_drop::NotifThreadMsg>,
    pub audio_path: Option<PathBuf>,
    pub is_voice_note: bool,
}

/// Spring-driven slide-out + height-collapse animation for dismissed rows/cards.
#[derive(Debug, Clone)]
pub struct DismissAnim {
    pub slide_t: Spring,
    pub collapse_t: Spring,
}

impl DismissAnim {
    pub fn new() -> Self {
        let mut slide_t = Spring::from_freq_damping(0.0, 24.0, 0.85);
        slide_t.set_target(1.0);
        let mut collapse_t = Spring::from_freq_damping(1.0, 20.0, 0.90);
        collapse_t.set_target(0.0);
        Self {
            slide_t,
            collapse_t,
        }
    }

    /// Advances slide-out and height-collapse springs. Returns `true` when dismissal is complete.
    pub fn step(&mut self, dt_secs: f32) -> bool {
        self.slide_t.step(dt_secs);
        if self.slide_t.value > 0.25 {
            self.collapse_t.step(dt_secs);
        }
        self.collapse_t.value <= 0.02
    }
}

/// Returns `true` when a notification title represents the local user's own reply
/// (e.g. `"You"`, `"You - WhatsApp Business"`, `"Me"`, `"أنت"`, `"أنا"`) so incoming
/// echo updates never overwrite the contact's real name on an existing conversation card.
#[must_use]
pub fn is_self_reply_title(title: &str) -> bool {
    let low = title.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    if matches!(low.as_str(), "you" | "me" | "أنت" | "انت" | "أنا" | "انا") {
        return true;
    }
    for prefix in ["you ", "you:", "you-", "you·", "me:", "me -"] {
        if low.starts_with(prefix) {
            return true;
        }
    }
    false
}

/// Strips trailing count suffixes (`"(3 messages)"`, `"(2)"`, `"· 4 new"`) and builds a stable
/// conversation key for Notification Inbox deduplication.
#[must_use]
pub fn normalized_notif_conversation_key(
    source: StoredNotificationSource,
    app_name: &str,
    title: &str,
    group_key: &str,
    sbn_key: &str,
) -> String {
    fn clean_title_suffixes(raw: &str) -> String {
        let mut s = raw.trim().to_string();
        loop {
            let trimmed = s.trim_end();
            if let Some(open) = trimmed.rfind('(') {
                if trimmed.ends_with(')') && open > 0 {
                    let inner = trimmed[open + 1..trimmed.len() - 1].trim().to_ascii_lowercase();
                    let is_count = inner.chars().all(|c| c.is_ascii_digit())
                        || inner.ends_with("messages")
                        || inner.ends_with("message")
                        || inner.ends_with("msgs")
                        || inner.ends_with("new")
                        || inner.ends_with("unread");
                    if is_count {
                        s = trimmed[..open].trim().to_string();
                        continue;
                    }
                }
            }
            if let Some(dot) = trimmed.rfind('·') {
                let tail = trimmed[dot + '·'.len_utf8()..].trim().to_ascii_lowercase();
                if tail.ends_with("new") || tail.ends_with("messages") || tail.chars().all(|c| c.is_ascii_digit()) {
                    s = trimmed[..dot].trim().to_string();
                    continue;
                }
            }
            break;
        }
        s.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()
    }

    let norm_app = app_name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let norm_title = clean_title_suffixes(title);
    if !norm_title.is_empty() {
        return format!("{source:?}|{norm_app}|t:{norm_title}");
    }
    let norm_group = group_key.trim().to_ascii_lowercase();
    if !norm_group.is_empty() {
        return format!("{source:?}|{norm_app}|grp:{norm_group}");
    }
    let norm_sbn = sbn_key.trim().to_ascii_lowercase();
    format!("{source:?}|{norm_app}|sbn:{norm_sbn}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusSubTab {
    #[default]
    Timer,
    Sounds,
}

impl FocusSubTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Timer => "Timer",
            Self::Sounds => "Sounds",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Timer => 0,
            Self::Sounds => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusTimerMode {
    #[default]
    Pomodoro,
    Timer,
    Stopwatch,
}

impl FocusTimerMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pomodoro => "Pomodoro",
            Self::Timer => "Timer",
            Self::Stopwatch => "Stopwatch",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShelfFileFilter {
    #[default]
    All,
    Images,
    Videos,
    Pdfs,
    Audio,
    Pinned,
}

impl ShelfFileFilter {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Images,
        Self::Videos,
        Self::Pdfs,
        Self::Audio,
        Self::Pinned,
    ];

    pub const ALL_PHONE: [Self; 5] = [
        Self::All,
        Self::Images,
        Self::Videos,
        Self::Pdfs,
        Self::Audio,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Images => "Images",
            Self::Videos => "Videos",
            Self::Pdfs => "PDFs",
            Self::Audio => "Audio",
            Self::Pinned => "Pinned",
        }
    }

    pub fn matches(self, ext: &str, pinned: bool) -> bool {
        let e = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        match self {
            Self::All => true,
            Self::Images => matches!(
                e.as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "tif" | "tiff" | "heic"
            ),
            Self::Videos => matches!(
                e.as_str(),
                "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "m4v" | "3gp" | "flv"
            ),
            Self::Pdfs => e == "pdf",
            Self::Audio => matches!(e.as_str(), "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "wma"),
            Self::Pinned => pinned,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PhoneNotifBanner {
    pub phone_name: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub is_call: bool,
    pub can_reply: bool,
    pub reply_key: String,
    pub sbn_key: String,
    pub expires_ms: u64,
}

#[derive(Debug, Clone)]
pub enum PhoneContinuityBanner {
    ClipboardText {
        phone_name: String,
        preview: String,
        via_route: String,
        expires_ms: u64,
    },
    ClipboardImage {
        phone_name: String,
        image_id: u64,
        bytes: Vec<u8>,
        via_route: String,
        expires_ms: u64,
    },
    Generic {
        title: String,
        subtitle: String,
        is_err: bool,
        expires_ms: u64,
    },
}

impl PhoneContinuityBanner {
    pub fn expires_ms(&self) -> u64 {
        match self {
            Self::ClipboardText { expires_ms, .. }
            | Self::ClipboardImage { expires_ms, .. }
            | Self::Generic { expires_ms, .. } => *expires_ms,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TranslationPillState {
    pub visible: bool,
    pub loading: bool,
    pub direction: String,
    pub source_preview: String,
    pub translated: String,
    pub error: Option<String>,
    pub expires_ms: u64,
    pub pill_t: Spring,
}

impl Default for TranslationPillState {
    fn default() -> Self {
        Self {
            visible: false,
            loading: false,
            direction: String::new(),
            source_preview: String::new(),
            translated: String::new(),
            error: None,
            expires_ms: 0,
            pill_t: Spring::from_freq_damping(0.0, 21.0, 0.78),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusedField {
    None,
    AiPrompt,
    NotificationReply,
    ClipSearch,
    OnboardingApiKey,
    FocusCustomDuration,
}

pub const CUSTOM_TIMER_MIN_SECS: u32 = 1;
pub const CUSTOM_TIMER_MAX_SECS: u32 = 180 * 60;

/// Parses and clamps a custom Timer/Pomodoro duration (`"MM:SS"`, `":SS"`, `"SSs"`,
/// `"MMm"`, or bare minutes `"MM"`) into `Some(seconds)` within
/// `[CUSTOM_TIMER_MIN_SECS, CUSTOM_TIMER_MAX_SECS]`. Returns `None` for empty,
/// malformed, negative, or zero durations.
#[must_use]
pub fn parse_custom_duration_mm_ss(input: &str) -> Option<u32> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let total_secs: u64 = if let Some((m_str, s_str)) = s.split_once(':') {
        if s_str.contains(':') {
            return None;
        }
        let mins: u64 = if m_str.trim().is_empty() {
            0
        } else {
            m_str.trim().parse().ok()?
        };
        let secs: u64 = s_str.trim().parse().ok()?;
        mins.saturating_mul(60).saturating_add(secs)
    } else if let Some(num) = s.strip_suffix(['s', 'S']) {
        num.trim().parse().ok()?
    } else if let Some(num) = s.strip_suffix(['m', 'M']) {
        let mins: u64 = num.trim().parse().ok()?;
        mins.saturating_mul(60)
    } else {
        let mins: u64 = s.parse().ok()?;
        mins.saturating_mul(60)
    };
    if total_secs == 0 {
        return None;
    }
    Some(
        total_secs
            .min(CUSTOM_TIMER_MAX_SECS as u64)
            .max(CUSTOM_TIMER_MIN_SECS as u64) as u32,
    )
}

#[derive(Debug, Clone)]
pub struct AiSelectableBlock {
    #[allow(dead_code)]
    pub turn_idx: usize,
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub max_w: f32,
    #[allow(dead_code)]
    pub font_size: f32,
    pub rtl: bool,
    pub is_bold: bool,
    pub is_code: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiTextSelection {
    pub anchor_block: usize,
    pub anchor_utf16: u32,
    pub focus_block: usize,
    pub focus_utf16: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudKind {
    Volume,
    Battery,
    Brightness,
    KeyboardLayout,
    CapsLock,
    DeviceEvent,
    OcrCopied,
    TrackChange,
    DailyGlance,
    Dictation,
    PhoneTransfer,
    PhoneContinuity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LightboxTarget {
    Clipboard(u64),
    Shelf(usize),
    PhonePhoto(PathBuf),
}

#[derive(Debug, Clone)]
pub struct AiEditBackup {
    pub turns: Vec<AiTurn>,
    pub attachments: Vec<UniversalAttachment>,
    pub audio: Option<AudioAttachment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnipAnnotTool {
    PenRed,
    PenAmber,
    Highlight,
    Arrow,
    Blur,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SnipAnnotation {
    Freehand {
        tool: SnipAnnotTool,
        pts: Vec<(f32, f32)>,
    },
    Arrow {
        start: (f32, f32),
        end: (f32, f32),
    },
    BlurBox {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    },
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum UiAction {
    ExpandTo(CarouselPage),
    CollapseToPill,
    TogglePin,
    SelectPage(CarouselPage),
    PrevPage,
    NextPage,
    OpenSettingsSection(SettingsSection),

    // Music & Synced Lyrics
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaFocusApp,
    MediaCycleSource,
    MediaSeekRatio(f32),
    MediaSeekMs(i64),
    MediaSeekDeltaMs(i64),
    MediaSetSpeed(u16),
    ToggleLyricsMode,
    ToggleMute,
    ToggleVolumePopover,
    SetVolumeRatio(f32),
    LyricsScrollDelta(f32),

    // Focus Sounds, Pomodoro Timer, Webcam Mirror, Screen Recorder & Live Notifications
    FocusTogglePlayPause,
    ToggleSystemMicMute,
    FocusSelectPreset(FocusSoundKind),
    FocusSetVolume(f32),
    FocusToggleCustomAudio,
    FocusPickCustomAudio,
    FocusTimerPreset(u32),
    FocusTimerToggle,
    FocusTimerReset,
    FocusSetMode(FocusTimerMode),
    FocusSetSubTab(FocusSubTab),
    FocusCustomDurationFocus,
    FocusCustomDurationApply,
    QuickTimerPreset(u32),
    QuickTimerPresetSecs(u32),
    QuickTimerNudge(i32),
    QuickTimerToggle,
    QuickTimerReset,
    StopwatchToggle,
    StopwatchReset,
    StopwatchLap,
    FocusToggleDeepMode,
    FocusToggleAutoCycle,
    FocusIslandTogglePause,
    FocusIslandStop,
    WebcamToggleOverlay,
    WebcamClose,
    HeaderToggleRecorder,
    RecorderStart,
    RecorderStartGif,
    RecorderStartMp4,
    RecorderTogglePause,
    RecorderCancelCountdown,
    RecorderSetTarget(RecTarget),
    RecorderSetResolution(RecResolution),
    RecorderSetFps(RecFps),
    RecorderSetFormat(RecFormat),
    RecorderSetQuality(RecQuality),
    RecorderToggleCursor,
    RecorderToggleSysAudio,
    RecorderToggleMicAudio,
    RecorderToggleExcludeNotch,
    RecorderToggleCountdown,
    RecorderToggleAutoShelf,
    RecorderCycleOutputDevice,
    RecorderCycleInputDevice,
    RecorderToggleOutputMenu,
    RecorderToggleInputMenu,
    RecorderSelectOutputDevice(Option<String>),
    RecorderSelectInputDevice(Option<String>),
    RecorderStop,
    NotificationDismiss,
    NotificationStartReply,
    NotificationSendReply,
    NotificationDismissOs(u32),
    NotificationMuteApp(String),
    DictationToggle,
    DictationCancel,

    // Shelf & Clipboard History + Full Quick Look Lightbox + Instant Phone Drop
    SetShelfMode(ShelfMode),
    ShelfSelect(usize),
    ShelfOpen(usize),
    ShelfCopyPath(usize),
    ShelfReveal(usize),
    ShelfSendToAi(usize),
    ShelfSharePhone(usize),
    ShelfClosePhoneShare,
    ShelfPhoneOpenSettings,
    PhoneRecvOpenFolder,
    PhoneRecvPreview,
    PhoneGalleryRefresh,
    PhonePhotoQuickLook(u64),
    PhonePhotoDownloadCopy(u64),
    PhonePhotoSendToAi(u64),
    PhoneNotifStartReply,
    PhoneNotifSendReply,
    PhoneNotifDismiss,
    ShelfBluetoothSend(usize),
    ShelfWindowsShare(usize),
    ShelfRemove(usize),
    ShelfTogglePin(usize),
    ShelfClear,
    ShelfScrollDelta(f32),
    ClipRestore(u64),
    ClipSelect(u64),
    ClipTogglePin(u64),
    ClipTranslate(u64),
    TranslateCopy,
    TranslateDismiss,
    ClipSmartAction(u64),
    ClipSendToAi(u64),
    ClipSendToPhone(u64),
    ClipOpenUrlOnPhone(u64),
    ClipRemove(u64),
    ClipFocusSearch,
    ClipClearSearch,
    ClipOcrImage(u64),
    ClipScrollDelta(f32),
    ShelfOpenTransform(usize),
    LightboxOpenClip(u64),
    LightboxOpenShelf(usize),
    LightboxClose,
    LightboxCopy,
    LightboxSendToAi,
    LightboxSaveAs,
    LightboxOpenExternal,
    LightboxPreviewPlayPause,
    LightboxPreviewStop,
    LightboxPreviewSeekRatio(f32),
    LightboxPreviewVolRatio(f32),
    LightboxPreviewToggleMute,
    LightboxPdfPrevPage,
    LightboxPdfNextPage,
    LightboxScrollDelta(f32),

    // Gemini AI, Screen Snip, Offline OCR & Neural TTS
    AiFocusPrompt,
    AiPickAnyFile,
    AiAttachClipboard,
    AiStartSnip,
    AiStartOcr,
    AiContinuityCamera,
    ShelfContinuityCamera,
    FindMyPhoneRing,
    AiRemoveAttachment(u64),
    AiToggleVoice,
    AiToggleWebSearch,
    AiSelectPersona(String),
    AiSend,
    AiCopyResponse,
    AiCopyCodeBlock(usize),
    AiCopyTurn(usize),
    AiSpeakTurn(usize),
    AiStopSpeak,
    AiRegenerateTurn(usize),
    AiEditTurn(usize),
    AiCancelEdit,
    AiClearHistory,
    AiNewChat,
    AiToggleHistoryMenu,
    AiLoadChat(u64),
    AiDeleteChat(u64),
    AiDeleteAllSavedChats,
    AiSetMode(AiMode),
    AiLiveToggle,
    AiLiveToggleScreenShare,
    AiLiveToggleMicMute,
    AiLiveStop,
    AiToggleModelMenu,
    AiModelScrollDelta(f32),
    AiSelectModel(String),
    AiRefreshModels,
    AiScrollDelta(f32),

    // Prayer
    PrayerToggleReminders,
    PrayerToggleChime,
    PrayerTestAlert,
    PrayerDismissAlert,

    // Phase 1: Update Checker, Onboarding, Per-App Audio, Multi-Sound Mixer, Selectable AI & Wireless Cam
    OpenUpdateUrl,
    DismissUpdatePill,
    OnboardingSelectStyle(NotchShapeMode),
    OnboardingNextStep,
    OnboardingPrevStep,
    OnboardingSkip,
    OnboardingFinish,
    ToggleAppVolumeDrawer,
    ToggleAppMute(u32),
    RefreshAppVolumes,
    ToggleFocusSoundMix(FocusSoundKind),
    SaveFocusCustomMix,
    ApplyFocusCustomMix(String),
    DeleteFocusCustomMix(String),
    CopyAiSelection,
    ToggleMirrorSource(bool),
    ToggleNotifInbox,
    OpenNotifInbox,
    NotifInboxMarkAllRead,
    NotifInboxClearAll,
    NotifInboxDismiss(u64),
    NotifInboxOpenReply(u64),
    NotifInboxFocusReply(u64),
    NotifInboxSendReply(u64),
    NotifInboxPreviewImage(u64),
    NotifInboxToggleVoice(u64),
    NotifInboxScrubVoice(u64, f32),
    FocusMixerScroll(i32),
    SetShelfFileFilter(ShelfFileFilter),
    ToggleAudioOutputPopover,
    RefreshAudioOutputs,
    SelectAudioOutput(String),
    ExportDiagnosticsZip,
    ReportGithubIssue,
    ShelfToggleNotes,
    NotesToggleItem(String),
    NotesDeleteItem(String),
    NotesClearDone,
    NotesFocusTodoInput,
    NotesFocusQuickNote,
    NotesSaveDraft,
    NotesPasteDraft,
    NotesCopyQuickNote,
    NotesSyncNow,
    NotesScrollDelta(f32),
    CancelShutdownTimer,
    // Wave 8B Features & Enhancements
    WidgetRefreshWeather,
    WidgetLockPc,
    WidgetToggleDnd,
    WidgetOpenBluetooth,
    TogglePrivacyTooltip,
    ClipboardShowQr(String),
    ClipboardCloseQr,
    AiToggleSnipAnnotate,
    AiSetSnipAnnotTool(SnipAnnotTool),
    AiUndoSnipAnnot,
    AiClearSnipAnnots,
    AiExtractImageOcr,
    AiTranslateImage,
    RecorderToggleClickRipple,
    RecorderTrimAdjustStart(f32),
    RecorderTrimAdjustEnd(f32),
    RecorderQuickTrim,
    LyricsOffsetDeltaMs(i64),
    LyricsOffsetReset,
    ShelfToggleSelectMode,
    ShelfToggleSelectPath(PathBuf),
    ShelfPackSelectedZip,
    NoOp,
}

#[derive(Debug, Clone)]
pub struct HitTarget {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub action: UiAction,
    pub dblclick_action: Option<UiAction>,
    pub control_id: u32,
    pub shelf_drag_index: Option<usize>,
    pub phone_photo_drag_id: Option<u64>,
    pub volume_drag: bool,
    pub seek_drag: bool,
    pub preview_seek_drag: bool,
    pub preview_vol_drag: bool,
    pub focus_vol_drag: bool,
    pub focus_mix_vol_sound: Option<FocusSoundKind>,
    pub app_vol_pid: Option<u32>,
    pub voice_scrub_id: Option<u64>,
    pub swipe_dismiss_id: Option<(u64, bool)>,
}

impl HitTarget {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Debug, Clone)]
pub struct ControlAnim {
    pub hover: f32,
    pub press: f32,
    pub bounce: Spring,
}

impl Default for ControlAnim {
    fn default() -> Self {
        Self {
            hover: 0.0,
            press: 0.0,
            bounce: Spring::from_freq_damping(1.0, 32.0, 0.52),
        }
    }
}

pub fn action_control_id(act: &UiAction) -> u32 {
    match act {
        UiAction::NoOp => 0,
        UiAction::ExpandTo(_) => 1,
        UiAction::CollapseToPill => 2,
        UiAction::TogglePin => 3,
        UiAction::OpenSettingsSection(_) => 4,
        UiAction::PrevPage => 5,
        UiAction::NextPage => 6,
        UiAction::SelectPage(p) => 10 + (*p as u32),
        UiAction::MediaPrev => 20,
        UiAction::MediaPlayPause => 21,
        UiAction::MediaNext => 22,
        UiAction::MediaFocusApp => 29,
        UiAction::MediaCycleSource => 1045,
        UiAction::ToggleLyricsMode => 23,
        UiAction::MediaSeekRatio(_) | UiAction::MediaSeekMs(_) => 24,
        UiAction::MediaSeekDeltaMs(d) => if *d < 0 { 2273 } else { 2274 },
        UiAction::MediaSetSpeed(sp) => 2275 + (*sp as u32 % 10),
        UiAction::ToggleMute => 25,
        UiAction::SetVolumeRatio(_) => 26,
        UiAction::LyricsScrollDelta(_) => 27,
        UiAction::ToggleVolumePopover => 28,
        UiAction::FocusTogglePlayPause => 1300,
        UiAction::ToggleSystemMicMute => 1454,
        UiAction::FocusSelectPreset(p) => 1301 + (*p as u32),
        UiAction::FocusSetVolume(_) => 1310,
        UiAction::FocusToggleCustomAudio => 1317,
        UiAction::FocusPickCustomAudio => 1318,
        UiAction::FocusTimerPreset(m) => 2820 + *m,
        UiAction::FocusTimerToggle => 2860,
        UiAction::FocusTimerReset => 2861,
        UiAction::FocusSetMode(m) => 2862 + (*m as u32),
        UiAction::FocusSetSubTab(t) => 2894 + (*t as u32),
        UiAction::FocusCustomDurationFocus => 2882,
        UiAction::FocusCustomDurationApply => 2883,
        UiAction::QuickTimerPreset(m) => 2865 + (*m % 10),
        UiAction::QuickTimerPresetSecs(s) => 2884 + (*s % 10),
        UiAction::QuickTimerNudge(d) => if *d < 0 { 2875 } else { 2876 },
        UiAction::QuickTimerToggle => 2877,
        UiAction::QuickTimerReset => 2878,
        UiAction::StopwatchToggle => 2879,
        UiAction::StopwatchReset => 2880,
        UiAction::StopwatchLap => 2881,
        UiAction::FocusToggleDeepMode => 2285,
        UiAction::FocusToggleAutoCycle => 2286,
        UiAction::FocusIslandTogglePause => 2290,
        UiAction::FocusIslandStop => 2291,
        UiAction::WebcamToggleOverlay => 1311,
        UiAction::WebcamClose => 1312,
        UiAction::HeaderToggleRecorder => 1317,
        UiAction::RecorderStartGif => 1313,
        UiAction::RecorderStartMp4 => 1314,
        UiAction::RecorderStop => 1315,
        UiAction::NotificationDismiss => 1316,
        UiAction::NotificationStartReply => 1350,
        UiAction::NotificationSendReply => 1351,
        UiAction::NotificationDismissOs(_) => 1352,
        UiAction::NotificationMuteApp(_) => 1353,
        UiAction::DictationToggle => 1354,
        UiAction::DictationCancel => 1355,
        UiAction::ShelfClosePhoneShare => 1356,
        UiAction::ShelfPhoneOpenSettings => 1357,
        UiAction::PhoneRecvOpenFolder => 1358,
        UiAction::PhoneRecvPreview => 1359,
        UiAction::PhoneGalleryRefresh => 1360,
        UiAction::PhonePhotoQuickLook(id) => 1361 + ((*id as u32) % 30),
        UiAction::PhonePhotoDownloadCopy(id) => 1391 + ((*id as u32) % 30),
        UiAction::PhonePhotoSendToAi(id) => 1421 + ((*id as u32) % 30),
        UiAction::PhoneNotifStartReply => 1451,
        UiAction::PhoneNotifSendReply => 1452,
        UiAction::PhoneNotifDismiss => 1453,
        UiAction::RecorderStart => 1320,
        UiAction::RecorderTogglePause => 1321,
        UiAction::RecorderCancelCountdown => 1322,
        UiAction::RecorderSetTarget(t) => 1323 + (*t as u32),
        UiAction::RecorderSetResolution(r) => 1326 + (*r as u32),
        UiAction::RecorderSetFps(f) => 1330 + (*f as u32),
        UiAction::RecorderSetFormat(f) => 1334 + (*f as u32),
        UiAction::RecorderSetQuality(q) => 1336 + (*q as u32),
        UiAction::RecorderToggleCursor => 1340,
        UiAction::RecorderToggleSysAudio => 1341,
        UiAction::RecorderToggleMicAudio => 1342,
        UiAction::RecorderToggleExcludeNotch => 1343,
        UiAction::RecorderToggleCountdown => 1344,
        UiAction::RecorderToggleAutoShelf => 1345,
        UiAction::RecorderCycleOutputDevice => 1346,
        UiAction::RecorderCycleInputDevice => 1347,
        UiAction::SetShelfMode(ShelfMode::Files) => 30,
        UiAction::SetShelfMode(ShelfMode::Clipboard) => 31,
        UiAction::SetShelfMode(ShelfMode::Phone) => 34,
        UiAction::ShelfClear => 32,
        UiAction::ShelfSelect(i) => 100 + (*i as u32) * 6,
        UiAction::ShelfOpen(i) => 101 + (*i as u32) * 6,
        UiAction::ShelfCopyPath(i) => 102 + (*i as u32) * 6,
        UiAction::ShelfReveal(i) => 103 + (*i as u32) * 6,
        UiAction::ShelfSendToAi(i) => 104 + (*i as u32) * 8,
        UiAction::ShelfRemove(i) => 105 + (*i as u32) * 8,
        UiAction::ShelfTogglePin(i) => 2287 + (*i as u32 % 40),
        UiAction::ShelfSharePhone(i) => 106 + (*i as u32) * 8,
        UiAction::ShelfBluetoothSend(i) => 107 + (*i as u32) * 8,
        UiAction::ShelfWindowsShare(i) => 2200 + (*i as u32),
        UiAction::ShelfScrollDelta(_) => 33,
        UiAction::ClipRestore(id) => 500 + ((*id as u32) % 100) * 7,
        UiAction::ClipSendToAi(id) => 501 + ((*id as u32) % 100) * 9,
        UiAction::ClipSendToPhone(id) => 507 + ((*id as u32) % 100) * 9,
        UiAction::ClipOpenUrlOnPhone(id) => 508 + ((*id as u32) % 100) * 9,
        UiAction::ClipRemove(id) => 502 + ((*id as u32) % 100) * 9,
        UiAction::ClipSelect(id) => 503 + ((*id as u32) % 100) * 9,
        UiAction::ClipTogglePin(id) => 504 + ((*id as u32) % 100) * 9,
        UiAction::ClipTranslate(id) => 2950 + ((*id as u32) % 50),
        UiAction::TranslateCopy => 2283,
        UiAction::TranslateDismiss => 2284,
        UiAction::LightboxOpenClip(id) => 505 + ((*id as u32) % 100) * 9,
        UiAction::ClipSmartAction(id) => 506 + ((*id as u32) % 100) * 9,
        UiAction::ClipFocusSearch => 2870,
        UiAction::ClipClearSearch => 2871,
        UiAction::ClipOcrImage(id) => 2900 + ((*id as u32) % 100),
        UiAction::ClipScrollDelta(_) => 2872,
        UiAction::ShelfOpenTransform(i) => 2880 + ((*i as u32) % 20),
        UiAction::LightboxOpenShelf(i) => 1250 + (*i as u32),
        UiAction::AiFocusPrompt => 60,
        UiAction::AiPickAnyFile => 61,
        UiAction::AiAttachClipboard => 62,
        UiAction::AiStartSnip => 63,
        UiAction::AiStartOcr => 64,
        UiAction::AiContinuityCamera => 2270,
        UiAction::ShelfContinuityCamera => 2271,
        UiAction::FindMyPhoneRing => 2272,
        UiAction::AiRemoveAttachment(id) => 1100 + ((*id as u32) % 100),
        UiAction::AiToggleVoice => 65,
        UiAction::AiSend => 66,
        UiAction::AiCopyResponse => 67,
        UiAction::AiClearHistory => 68,
        UiAction::AiScrollDelta(_) => 69,
        UiAction::PrayerToggleReminders => 70,
        UiAction::PrayerToggleChime => 71,
        UiAction::PrayerTestAlert => 72,
        UiAction::PrayerDismissAlert => 73,
        UiAction::AiToggleHistoryMenu => 74,
        UiAction::AiNewChat => 75,
        UiAction::AiToggleModelMenu => 76,
        UiAction::AiSelectModel(_) => 77,
        UiAction::AiRefreshModels => 78,
        UiAction::AiToggleWebSearch => 79,
        UiAction::AiSelectPersona(_) => 80,
        UiAction::AiModelScrollDelta(_) => 81,
        UiAction::LightboxClose => 82,
        UiAction::LightboxCopy => 83,
        UiAction::LightboxSendToAi => 84,
        UiAction::LightboxSaveAs => 85,
        UiAction::LightboxOpenExternal => 86,
        UiAction::LightboxPreviewPlayPause => 87,
        UiAction::LightboxPreviewStop => 88,
        UiAction::LightboxPreviewSeekRatio(_) => 89,
        UiAction::LightboxPreviewVolRatio(_) => 90,
        UiAction::LightboxPreviewToggleMute => 91,
        UiAction::LightboxPdfPrevPage => 92,
        UiAction::LightboxPdfNextPage => 93,
        UiAction::LightboxScrollDelta(_) => 94,
        UiAction::AiLoadChat(id) => 800 + ((*id as u32) % 100),
        UiAction::AiCopyCodeBlock(i) => 900 + (*i as u32),
        UiAction::AiCopyTurn(i) => 950 + (*i as u32),
        UiAction::AiSpeakTurn(i) => 1400 + (*i as u32),
        UiAction::AiStopSpeak => 1440,
        UiAction::AiRegenerateTurn(i) => 970 + (*i as u32),
        UiAction::AiEditTurn(i) => 990 + (*i as u32),
        UiAction::AiCancelEdit => 2255,
        UiAction::AiSetMode(m) => 2250 + (*m as u32),
        UiAction::AiDeleteChat(id) => 2300 + ((*id as u32) % 100),
        UiAction::AiDeleteAllSavedChats => 2256,
        UiAction::AiLiveToggle => 2266,
        UiAction::AiLiveToggleScreenShare => 2267,
        UiAction::AiLiveToggleMicMute => 2268,
        UiAction::AiLiveStop => 2269,
        UiAction::OpenUpdateUrl => 2901,
        UiAction::DismissUpdatePill => 2902,
        UiAction::OnboardingSelectStyle(s) => 2903 + (*s as u32),
        UiAction::OnboardingNextStep => 2906,
        UiAction::OnboardingPrevStep => 2907,
        UiAction::OnboardingSkip => 2908,
        UiAction::OnboardingFinish => 2909,
        UiAction::ToggleAppVolumeDrawer => 2910,
        UiAction::ToggleAppMute(pid) => 2911 + (*pid % 30),
        UiAction::RefreshAppVolumes => 2942,
        UiAction::ToggleFocusSoundMix(k) => 2943 + (k.index() as u32),
        UiAction::SaveFocusCustomMix => 2955,
        UiAction::ApplyFocusCustomMix(_) => 2956,
        UiAction::DeleteFocusCustomMix(_) => 2957,
        UiAction::CopyAiSelection => 2958,
        UiAction::ToggleMirrorSource(phone) => if *phone { 2959 } else { 2960 },
        UiAction::ToggleNotifInbox => 2961,
        UiAction::OpenNotifInbox => 3470,
        UiAction::NotifInboxMarkAllRead => 2962,
        UiAction::NotifInboxClearAll => 2963,
        UiAction::NotifInboxDismiss(id) => 3200 + ((*id as u32) % 40),
        UiAction::NotifInboxOpenReply(id) => 3240 + ((*id as u32) % 40),
        UiAction::NotifInboxFocusReply(id) => 3405 + ((*id as u32) % 40),
        UiAction::NotifInboxSendReply(id) => 3280 + ((*id as u32) % 40),
        UiAction::NotifInboxPreviewImage(id) => 3325 + ((*id as u32) % 40),
        UiAction::NotifInboxToggleVoice(id) => 3365 + ((*id as u32) % 40),
        UiAction::NotifInboxScrubVoice(id, _) => 3480 + ((*id as u32) % 40),
        UiAction::FocusMixerScroll(dir) => if *dir < 0 { 2964 } else { 2965 },
        UiAction::SetShelfFileFilter(f) => 2966 + (*f as u32 % 8),
        UiAction::ToggleAudioOutputPopover => 3320,
        UiAction::RefreshAudioOutputs => 3321,
        UiAction::SelectAudioOutput(_) => 3322,
        UiAction::ExportDiagnosticsZip => 3323,
        UiAction::ReportGithubIssue => 3324,
        UiAction::ShelfToggleNotes => 3450,
        UiAction::NotesClearDone => 3451,
        UiAction::NotesFocusTodoInput => 3452,
        UiAction::NotesFocusQuickNote => 3453,
        UiAction::NotesSaveDraft => 3454,
        UiAction::NotesPasteDraft => 3455,
        UiAction::NotesCopyQuickNote => 3456,
        UiAction::NotesSyncNow => 3457,
        UiAction::NotesScrollDelta(_) => 3458,
        UiAction::CancelShutdownTimer => 3459,
        UiAction::NotesToggleItem(id) => 3500 + (hash_str_id(id) % 500),
        UiAction::NotesDeleteItem(id) => 4000 + (hash_str_id(id) % 500),
        UiAction::WidgetRefreshWeather => 4500,
        UiAction::WidgetLockPc => 4501,
        UiAction::WidgetToggleDnd => 4502,
        UiAction::WidgetOpenBluetooth => 4503,
        UiAction::TogglePrivacyTooltip => 4504,
        UiAction::ClipboardShowQr(t) => 4510 + (hash_str_id(t) % 200),
        UiAction::ClipboardCloseQr => 4710,
        UiAction::AiToggleSnipAnnotate => 4711,
        UiAction::AiSetSnipAnnotTool(t) => 4712 + (*t as u32),
        UiAction::AiUndoSnipAnnot => 4720,
        UiAction::AiClearSnipAnnots => 4721,
        UiAction::AiExtractImageOcr => 4722,
        UiAction::AiTranslateImage => 4723,
        UiAction::RecorderToggleClickRipple => 4724,
        UiAction::RecorderTrimAdjustStart(_) => 4725,
        UiAction::RecorderTrimAdjustEnd(_) => 4726,
        UiAction::RecorderQuickTrim => 4727,
        UiAction::LyricsOffsetDeltaMs(d) => 4728 + if *d >= 0 { 0 } else { 1 },
        UiAction::LyricsOffsetReset => 4730,
        UiAction::ShelfToggleSelectMode => 4731,
        UiAction::ShelfToggleSelectPath(p) => 4740 + (hash_str_id(&p.to_string_lossy()) % 200),
        UiAction::ShelfPackSelectedZip => 4940,
        UiAction::RecorderToggleOutputMenu => 4941,
        UiAction::RecorderToggleInputMenu => 4942,
        UiAction::RecorderSelectOutputDevice(id) => {
            4950 + id.as_deref().map(|s| hash_str_id(s) % 40).unwrap_or(0)
        }
        UiAction::RecorderSelectInputDevice(id) => {
            4990 + id.as_deref().map(|s| hash_str_id(s) % 40).unwrap_or(0)
        }
    }
}

fn hash_str_id(s: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for b in s.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(16777619);
    }
    h
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorSwitchPhase {
    Idle,
    PullingUp {
        target_monitor: usize,
        return_lifecycle: NotchLifecycle,
    },
    DroppingIn {
        started_ms: u64,
    },
}

pub struct AppState {
    pub config: AppConfig,
    pub api_key: String,
    pub monitors: Vec<MonitorRect>,
    pub dpi_scale: f32,
    pub fullscreen_hidden: bool,
    pub gaming_mode_active: bool,

    // 3-State Lifecycle & Pin
    pub lifecycle: NotchLifecycle,
    pub pinned: bool,
    pub mouse_inside_notch: bool,
    pub hovered: bool,
    pub drag_hover: bool,
    pub mouse_left_expanded_at: Option<u64>,
    pub collapsed_since: Option<u64>,
    pub collapsed_via_outside_click: bool,
    pub last_auto_hide_blocker: Option<&'static str>,
    pub last_peek_blocker: Option<&'static str>,

    // Monitor Follow + Liquid Droplet Animation
    pub monitor_switch_phase: MonitorSwitchPhase,
    pub monitor_candidate: Option<(usize, u64)>,
    pub monitor_just_switched: bool,

    // Carousel & Input State
    pub active_page: CarouselPage,
    pub shelf_mode: ShelfMode,
    pub focused_field: FocusedField,

    // HUD State
    pub hud_kind: Option<HudKind>,
    pub hud_until_tick: u64,
    pub hud_event_rev: u64,
    pub brightness_level: u8,
    pub kbd_short: String,
    pub kbd_prev_short: String,
    pub kbd_full: String,
    pub kbd_flip_t: Spring,
    pub caps_lock_on: bool,
    pub privacy: PrivacyState,
    pub system_stats: Option<SystemStats>,
    pub device_event: Option<DeviceEventInfo>,
    pub ocr_copied_preview: String,
    pub notch_top_y_dip: f32,

    // Universal Upward Motion-Blur Content Transitions & Beat-Reactive Liquid Mesh
    pub active_pill_key: PillContentKey,
    pub pill_trans_t: Spring,
    pub pill_trans_active: bool,
    pub pill_snapshot_valid: bool,
    pub expanded_sub_trans_t: Spring,
    pub liquid_palette_rgb: [[f32; 3]; 4],
    pub liquid_target_rgb: [[f32; 3]; 4],
    pub wallpaper_palette: Option<[(u8, u8, u8); 4]>,
    pub beat_energy: f32,
    pub bass_avg: f32,
    pub bass_pulse: f32,
    pub beat_glow_env: f32,
    pub liquid_mesh_phase: f64,

    // Fluid Spring Animations
    pub pill_w: Spring,
    pub pill_h: Spring,
    pub expand_t: Spring,
    pub visibility_t: Spring,
    pub page_pos: Spring,
    pub lyrics_morph_t: Spring,
    pub ear_r: Spring,
    pub bottom_r: Spring,
    pub hover_t: Spring,
    pub volume_bar_t: Spring,
    pub brightness_bar_t: Spring,
    pub mute_shake_t: Spring,
    pub drag_overlay_t: Spring,
    pub shelf_drop_bounce_t: Spring,
    pub drag_woke_notch: bool,
    pub focus_timer_total_secs: u32,
    pub focus_timer_rem_secs: f32,
    pub focus_timer_running: bool,
    pub deep_focus_active: bool,
    pub focus_is_break: bool,
    pub focus_timer_mode: FocusTimerMode,
    pub seg_focus_mode_t: Spring,
    pub focus_sub_tab: FocusSubTab,
    pub seg_focus_tab_t: Spring,
    pub focus_sub_trans_t: Spring,
    pub shelf_filter_trans_t: Spring,
    pub quick_timer_total_secs: u32,
    pub quick_timer_rem_secs: f32,
    pub quick_timer_running: bool,
    pub quick_timer_side_paused: bool,
    pub stopwatch_elapsed_secs: f32,
    pub stopwatch_running: bool,
    pub stopwatch_side_paused: bool,
    pub stopwatch_laps: Vec<f32>,
    pub focus_custom_input: String,
    pub translation_pill: TranslationPillState,
    pub tele_cpu_anim: f32,
    pub tele_ram_anim: f32,
    pub tele_gpu_anim: f32,
    pub local_weather: Option<LocalWeatherSnapshot>,
    pub weather_last_fetch_ms: u64,
    pub pc_idle_ms: u64,
    pub mascot_idle_sleeping: bool,
    pub mascot_context_override: MascotContextOverride,
    pub mascot_demo_sleep_until_ms: u64,
    pub mascot_transfer_joy_until_ms: u64,
    pub mascot_notif_peek_until_ms: u64,
    pub local_hour_override: Option<u16>,
    pub odometers: HashMap<u64, OdometerStringState>,
    pub lyrics_scroll: Spring,
    pub lyric_line_t: Spring,
    pub float_lyric_t: Spring,
    pub ambient_r: Spring,
    pub ambient_g: Spring,
    pub ambient_b: Spring,
    pub ambient_alpha: Spring,
    pub droplet_stretch: Spring,
    pub droplet_y_scale: Spring,
    pub droplet_dir_opening: bool,
    pub dock_t: Spring,
    pub dock_hover: bool,
    pub dock_leave_at_ms: Option<u64>,
    pub dock_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub vol_popover_open: bool,
    pub vol_popover_hover: bool,
    pub vol_popover_t: Spring,
    pub vol_popover_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub art_scale: Spring,
    pub split_gap_t: Spring,
    pub eyes_peek_isolated: bool,
    pub mag_pull_x: Spring,
    pub mag_pull_y: Spring,
    pub press_recoil_t: Spring,
    pub last_press_pos: (f32, f32),
    pub seg_shelf_t: Spring,
    pub seg_shelf_filter_t: Spring,
    pub seg_mirror_t: Spring,
    pub seg_rec_target_t: Spring,
    pub seg_rec_format_t: Spring,
    pub seg_ai_mode_t: Spring,
    pub toast_pill_t: Spring,
    pub side_rec: SideIslandState,
    pub side_focus: SideIslandState,
    pub focus_side_paused: bool,
    pub vol_rubber_band: f32,
    pub focus_vol_rubber_band: f32,
    pub hover_edge_pull_x: Spring,
    pub hover_edge_pull_y: Spring,
    pub edge_anchor: (f32, f32),
    pub edge_bulge_x: Spring,
    pub edge_bulge_y: Spring,
    pub edge_pull_engaged: bool,
    pub edge_approach_active: bool,
    pub prev_edge_cursor_dip: Option<(f32, f32)>,
    pub edge_ripple_anchor: (f32, f32),
    pub edge_ripple_amp: Spring,
    pub edge_ripple_phase: f32,
    pub pinch_drop_active: bool,
    pub pinch_drop_x: f32,
    pub pinch_drop_y: f32,
    pub pinch_drop_vx: f32,
    pub pinch_drop_vy: f32,
    pub pinch_drop_r: f32,
    pub pinch_drop_t: f32,
    pub expand_origin_x: Spring,
    pub expand_origin_y: Spring,
    pub expand_bias_x: Spring,
    pub expand_lead_pull: Spring,
    pub expand_trail_pull: Spring,
    pub touch_ripple_t: Spring,
    pub touch_ripple_pos: (f32, f32),
    pub model_menu_t: Spring,
    pub history_menu_t: Spring,
    pub content_sharpness_t: Spring,
    pub art_crossfade_t: Spring,
    pub edge_glow_t: Spring,
    pub edge_glow_phase: f32,
    pub seek_rubber_band: f32,
    pub ai_scroll_overscroll: f32,
    pub shelf_scroll_overscroll: f32,
    pub completion_pulse_t: Spring,
    pub play_pause_t: Spring,
    pub media_prev_kick: Spring,
    pub media_next_kick: Spring,
    pub display_refresh_hz: u32,
    pub dragging_voice_scrub_id: Option<u64>,
    pub swipe_card_drag: Option<(u64, f32, f32, bool)>,
    pub swipe_card_offsets: HashMap<u64, f32>,
    pub mascot_eyes: MascotEyeState,
    pub peek_started_ms: u64,
    pub peek_next_ms: u64,
    pub spectrum: [f32; 5],

    // Animated Lyric State (Expanded + Floating Pill)
    pub lyric_active_idx: Option<usize>,
    pub lyric_prev_idx: Option<usize>,
    pub float_lyric_cur: String,
    pub float_lyric_prev: String,
    pub float_lyric_target_w: f32,
    pub float_lyric_anim_s: f32,

    pub dirty: bool,
    pub phase_radians: f64,
    pub spinner_radians: f32,
    pub last_tick_ms: u64,
    pub status_toast: Option<(String, u64)>,
    pub last_toast_text: String,

    // Hardware & Widget Integrations
    pub volume: VolumeState,
    pub battery: BatteryState,
    pub media: MediaSnapshot,
    pub audio_endpoint: Option<AudioEndpointMonitor>,
    pub media_ctrl: Option<MediaController>,
    pub audio_visualizer: AudioLoopbackVisualizer,
    pub notification_monitor: NotificationMonitor,
    pub active_notification: Option<NotchNotification>,
    pub notif_expires_ms: u64,
    pub notif_reply_open: bool,
    pub notif_reply_text: String,
    pub phone_drop_server: Option<PhoneDropServer>,
    pub phone_drop_daemon: Option<PhoneDropDaemon>,
    pub phone_drop_mailbox: PhoneDropMailbox,
    pub phone_pair_mailbox: PhonePairMailbox,
    pub phone_continuity_mailbox: PhoneContinuityMailbox,
    pub phone_remote_status: SharedRemotePcStatus,
    pub phone_progress: PhoneProgressState,
    pub phone_progress_snap: PhoneTransferProgress,
    pub phone_progress_smooth: Spring,
    pub phone_transfer_hold_until_ms: u64,
    pub phone_transfer_last_sending: bool,
    pub phone_transfer_last_filename: String,
    pub phone_live_route: PhoneConnectionRoute,
    pub phone_battery_pct: Option<u8>,
    pub phone_charging: bool,
    pub phone_last_battery_alert: Option<u8>,
    pub phone_last_seen_ms: u64,
    pub phone_usb_plugged: bool,
    pub phone_last_usb_hud_ms: u64,
    pub phone_recv_banner: Option<(ReceivedPhoneFile, u64)>,
    pub phone_continuity_banner: Option<PhoneContinuityBanner>,
    pub phone_notif_banner: Option<PhoneNotifBanner>,
    pub phone_notif_reply_open: bool,
    pub phone_gallery_items: Vec<PhoneGalleryItem>,
    pub phone_gallery_loading: bool,
    pub phone_gallery_error: Option<String>,
    pub phone_gallery_perm_missing: bool,
    pub phone_gallery_last_fetch_ms: u64,
    pub phone_gallery_mailbox: PhoneGalleryMailbox,
    pub phone_photo_mailbox: PhonePhotoMailbox,
    pub phone_reply_mailbox: PhoneReplyMailbox,
    pub pressed_phone_photo_drag: Option<(u64, String, f32, f32)>,
    pub suppress_next_auto_sync_to_phone: bool,
    pub last_remote_clip_fp: Option<([u8; 32], u64)>,
    pub last_remote_clip_img_until_ms: u64,
    pub shelf_phone_drop_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub drag_over_phone_drop: bool,
    pub dictation_active: bool,
    pub dictation_processing: bool,
    pub dictation_audio: VoiceRecorder,
    pub dictation_mailbox: DictationMailbox,
    pub process_monitor: ProcessMonitorState,
    pub focus_sounds: FocusSoundEngine,
    pub webcam: WebcamMirror,
    pub webcam_frame: WebcamFrameState,
    pub webcam_overlay_open: bool,
    pub screen_recorder: ScreenRecorder,
    pub rec_state: ScreenRecorderState,
    pub rec_countdown_until_ms: Option<u64>,
    pub rec_banner_until_ms: Option<u64>,
    pub rec_pending_target_rect: Option<(i32, i32, i32, i32)>,
    pub dragging_focus_vol: bool,
    pub tts: TtsEngine,
    pub tts_state: TtsPlaybackState,
    pub last_seen_track: Option<(String, String)>,
    pub media_session_boot_ms: u64,
    pub prev_foreground_hwnd: usize,
    pub notch_hwnd_raw: usize,
    pub lyrics_cache: LyricsCache,
    pub lyrics_mailbox: LyricsMailbox,
    pub current_lyrics: TrackLyrics,
    pub lyrics_manual_offset: f32,
    pub lyrics_manual_until: u64,
    pub lyrics_max_scroll: f32,
    pub shelf: ShelfStore,
    pub clipboard_history: ClipboardHistory,
    pub shelf_scroll: f32,
    pub shelf_max_scroll: f32,
    pub shelf_scroll_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub clip_search_query: String,
    pub clip_scroll_x: f32,
    pub clip_max_scroll_x: f32,
    pub selected_clip_id: Option<u64>,
    pub selected_shelf_idx: Option<usize>,
    pub lightbox_target: Option<LightboxTarget>,
    pub last_lightbox_target: Option<LightboxTarget>,
    pub lightbox_source_rect: Option<(f32, f32, f32, f32)>,
    pub last_phone_thumb_rect: Option<(f32, f32, f32, f32)>,
    pub lightbox_t: Spring,
    pub media_preview: MediaPreviewPlayer,
    pub pdf_preview: PdfPreviewState,
    pub text_preview: String,
    pub text_preview_title: String,
    pub lightbox_scroll: f32,
    pub lightbox_max_scroll: f32,
    pub dragging_preview_seek: bool,
    pub dragging_preview_vol: bool,
    pub prayer: PrayerManager,

    // Gemini AI State (3 Modes: Chat | Image | Live)
    pub ai_mode: AiMode,
    pub ai_prompt: String,
    pub ai_editor: MultilineEditor,
    pub ai_editing_idx: Option<usize>,
    pub ai_edit_backup: Option<AiEditBackup>,
    pub ai_attachments: Vec<UniversalAttachment>,
    pub ai_next_attach_id: u64,
    pub ai_last_sent_attachments: Vec<UniversalAttachment>,
    pub ai_audio: Option<AudioAttachment>,
    pub ai_last_sent_audio: Option<AudioAttachment>,
    pub ai_busy: bool,
    pub ai_request_seq: u64,
    pub ai_history: VecDeque<AiTurn>,
    pub ai_scroll: f32,
    pub ai_max_scroll: f32,
    pub ai_pin_to_bottom: bool,
    pub ai_scroll_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub ai_mailbox: AiMailbox,
    pub ai_stream_mailbox: AiStreamMailbox,
    pub ai_models_mailbox: AiModelsMailbox,
    pub ai_models_busy: bool,
    pub ai_show_history_menu: bool,
    pub ai_confirm_clear_history: bool,
    pub ai_show_model_menu: bool,
    pub ai_model_menu_scroll: f32,
    pub ai_model_menu_max_scroll: f32,
    pub ai_model_menu_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub ai_saved_chats: Vec<SavedAiChat>,
    pub ai_current_chat_id: u64,
    pub ai_code_snippets: Vec<String>,
    pub live_session: GeminiLiveSession,
    pub live_state: LiveUiSnapshot,
    pub live_screen_pref: bool,
    pub voice_recorder: VoiceRecorder,
    pub voice_visual: RecordingVisualState,
    pub drop_mailbox: Arc<Mutex<crate::win32::drag_drop::DropMailbox>>,

    // Pointer Interaction & Tactile Micro-Animations
    pub hit_targets: Vec<HitTarget>,
    pub control_anims: HashMap<u32, ControlAnim>,
    pub hovered_control_id: Option<u32>,
    pub pressed_control_id: Option<u32>,
    pub shelf_card_bounds_dip: Vec<(u64, f32, f32, f32, f32)>,
    pub hovered_shelf_key: Option<u64>,
    pub shelf_card_anims: HashMap<u64, f32>,
    pub cursor_pos: (f32, f32),
    pub last_pill_bounds: (f32, f32, f32, f32),
    pub pressed_shelf_drag: Option<(usize, f32, f32)>,
    pub dragging_volume: bool,
    pub dragging_seek: bool,
    pub seek_preview_ratio: Option<f32>,

    // Phase 1 State
    pub available_update: Option<AvailableUpdate>,
    pub update_download: crate::widgets::update_checker::UpdateDownloadProgress,
    pub update_pill_dismissed: bool,
    pub update_pill_t: Spring,
    pub update_pill_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub onboarding_active: bool,
    pub onboarding_step: u8,
    pub onboarding_api_input: String,
    pub onboarding_qr_matrix: Vec<Vec<bool>>,
    pub onboarding_qr_url: String,
    pub app_volume_drawer_open: bool,
    pub app_audio_sessions: Vec<AppAudioSession>,
    pub last_app_audio_poll_ms: u64,
    pub media_scrub_hover_frac: Option<f32>,
    pub media_scrub_hover_x: f32,
    pub page_worm_pos: f32,
    pub page_worm_vel: f32,
    pub page_worm_stretch: f32,
    pub tab_swipe_tracker: TabSwipeVelocityTracker,
    pub dock_capsule_x: Spring,
    pub dock_pill_w: Spring,
    pub dock_capsule_initialized: bool,
    pub dock_icon_kicks: [Spring; 8],
    pub gear_nudge_spring: Spring,
    pub bell_swing_spring: Spring,
    pub mirror_use_phone_cam: bool,
    pub last_compact_art_rect: Option<(f32, f32, f32, f32, f32)>,
    pub last_expanded_art_rect: Option<(f32, f32, f32, f32, f32)>,
    pub phone_webcam_jpeg: Option<Vec<u8>>,
    pub phone_webcam_seq: u64,
    pub phone_webcam_last_rx_ms: u64,
    pub ai_selectable_blocks: Vec<AiSelectableBlock>,
    pub ai_selection: Option<AiTextSelection>,
    pub ai_selecting: bool,
    pub ai_ctx_menu_pt: Option<(f32, f32)>,
    pub ai_copied_code_flash_ms: u64,
    pub ai_copied_code_idx: Option<usize>,
    pub float_lyrics_bounds_dip: Option<(f32, f32, f32, f32)>,

    // v0.75-alpha Upgrades: Springs, Audio Outputs, VU Meters, Inbox, Focus Strip, Shelf Filter, Resize
    pub app_mixer_t: Spring,
    pub app_mixer_scroll: f32,
    pub app_mixer_max_scroll: f32,
    pub app_mixer_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub app_audio_mailbox: Arc<Mutex<Option<Vec<AppAudioSession>>>>,
    pub app_audio_poll_busy: Arc<std::sync::atomic::AtomicBool>,
    pub audio_output_popover_open: bool,
    pub audio_output_t: Spring,
    pub audio_output_devices: Vec<AudioOutputDevice>,
    pub last_audio_outputs_poll_ms: u64,
    pub notif_inbox_open: bool,
    pub notif_inbox_has_animated_media: bool,
    pub lightbox_has_animated_media: bool,
    pub notif_inbox_t: Spring,
    pub notif_inbox: VecDeque<StoredNotification>,
    pub notif_dismiss_anims: HashMap<u64, DismissAnim>,
    pub shelf_dismiss_anims: HashMap<PathBuf, DismissAnim>,
    pub reply_sent_until_ms: HashMap<u64, u64>,
    pub next_notif_inbox_id: u64,
    pub notif_inbox_scroll: f32,
    pub notif_inbox_max_scroll: f32,
    pub notif_inbox_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub inbox_reply_id: Option<u64>,
    pub inbox_reply_text: String,
    pub active_voice_notif_id: Option<u64>,
    pub onboarding_step_t: Spring,
    pub onboarding_step_dir: f32,
    pub focus_mixer_strip_t: Spring,
    pub focus_mixer_scroll_x: f32,
    pub focus_mixer_max_scroll_x: f32,
    pub focus_mixer_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub shelf_file_filter: ShelfFileFilter,
    pub notch_resizing: bool,
    pub notch_resize_start_y: f32,
    pub notch_resize_start_h: f32,
    pub notch_resize_live_h: Option<f32>,
    pub notch_resize_preview_preset: Option<ExpandedSizePreset>,
    pub resize_grip_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub shelf_notes_open: bool,
    pub notes_doc: crate::widgets::phone_drop::notes::NotesDocument,
    pub notes_edit_target: NotesEditTarget,
    pub notes_scroll: f32,
    pub notes_max_scroll: f32,
    pub last_remote_focus_sync_ms: u64,
    pub suppress_focus_push: bool,

    // Wave 8B State
    pub system_vitals: crate::widgets::hud_monitors::SystemVitals,
    pub privacy_tooltip_open: bool,
    pub meeting_active: bool,
    pub clipboard_qr_text: Option<String>,
    pub clipboard_qr_t: Spring,
    pub ai_snip_annotate_open: bool,
    pub ai_snip_tool: SnipAnnotTool,
    pub ai_snip_annotations: Vec<SnipAnnotation>,
    pub ai_snip_canvas_rect: Option<(f32, f32, f32, f32)>,
    pub ai_snip_dragging: bool,
    pub rec_last_path: Option<PathBuf>,
    pub rec_trim_start_frac: f32,
    pub rec_trim_end_frac: f32,
    pub rec_trim_busy: bool,
    pub lyrics_offset_ms: i64,
    pub shelf_select_mode: bool,
    pub shelf_selected_paths: Vec<PathBuf>,

    // v1.0.0 Recorder Audio Dropdowns & Phone Received Grid
    pub rec_out_menu_open: bool,
    pub rec_in_menu_open: bool,
    pub rec_out_menu_t: Spring,
    pub rec_in_menu_t: Spring,
    pub rec_output_devices: Vec<AudioOutputDevice>,
    pub rec_input_devices: Vec<AudioOutputDevice>,
    pub phone_received_items: Vec<crate::widgets::shelf::ShelfEntry>,
    pub phone_file_filter: ShelfFileFilter,
    pub seg_phone_filter_t: Spring,
    pub phone_select_mode: bool,
    pub phone_selected_paths: Vec<PathBuf>,
}

impl AppState {
    pub fn new(config: AppConfig, api_key: String, monitors: Vec<MonitorRect>, dpi_scale: f32) -> Self {
        let initial_lyrics = if config.lyrics_mode { 1.0 } else { 0.0 };
        let initial_focus_preset = config.focus_sound_preset;
        let initial_focus_vol = config.focus_sound_volume;
        let onboarding_done = config.onboarding_completed;
        let battery = query_battery_state();
        let mut prayer = PrayerManager::new();
        let now_tick = get_tick_ms();
        let _ = prayer.update(&config.prayer, now_tick);
        let first_page = config
            .enabled_pages()
            .first()
            .copied()
            .map(CarouselPage::from_page_id)
            .unwrap_or(CarouselPage::Music);
        let peek_init_ms =
            now_tick + (config.mascot_peek_interval_secs.clamp(5.0, 300.0) * 1000.0) as u64;
        let mut focus_sounds = FocusSoundEngine::new(initial_focus_preset, initial_focus_vol);
        focus_sounds.set_mix(
            &config.focus_mixer_active,
            &config.focus_mixer_volumes,
        );
        if !config.focus_custom_audio_path.trim().is_empty() {
            focus_sounds.set_custom_audio(
                &config.focus_custom_audio_path,
                config.focus_custom_audio_enabled,
            );
        }

        let notification_monitor = NotificationMonitor::new();
        notification_monitor.set_muted_apps(&config.muted_notification_apps);

        let initial_focus_strip =
            if config.focus_mixer_active.iter().any(|&b| b) && !config.focus_custom_audio_enabled {
                1.0
            } else {
                0.0
            };
        let is_paired = config.phone_drop.paired_device.is_some();
        let init_rec_target = match config.recorder.target {
            RecTarget::FullScreen => 0.0,
            RecTarget::Region => 1.0,
            RecTarget::ActiveWindow => 2.0,
        };
        let init_rec_format = match config.recorder.format {
            RecFormat::Mp4 => 0.0,
            RecFormat::Gif => 1.0,
        };
        let mut app = Self {
            config,
            api_key: api_key.clone(),
            monitors,
            dpi_scale,
            fullscreen_hidden: false,
            gaming_mode_active: false,

            lifecycle: NotchLifecycle::Hidden,
            pinned: false,
            mouse_inside_notch: false,
            hovered: false,
            drag_hover: false,
            mouse_left_expanded_at: None,
            collapsed_since: None,
            collapsed_via_outside_click: false,
            last_auto_hide_blocker: None,
            last_peek_blocker: None,

            monitor_switch_phase: MonitorSwitchPhase::Idle,
            monitor_candidate: None,
            monitor_just_switched: false,

            active_page: first_page,
            shelf_mode: ShelfMode::Files,
            focused_field: FocusedField::None,

            hud_kind: None,
            hud_until_tick: 0,
            hud_event_rev: 0,
            brightness_level: 100,
            kbd_short: "EN".to_string(),
            kbd_prev_short: "EN".to_string(),
            kbd_full: "English".to_string(),
            kbd_flip_t: Spring::from_freq_damping(1.0, 14.5, 0.96),
            caps_lock_on: false,
            privacy: PrivacyState::default(),
            system_stats: None,
            device_event: None,
            ocr_copied_preview: String::new(),
            notch_top_y_dip: 0.0,

            active_pill_key: PillContentKey::Idle,
            pill_trans_t: Spring::from_freq_damping(1.0, 24.0, 0.86),
            pill_trans_active: false,
            pill_snapshot_valid: false,
            expanded_sub_trans_t: Spring::from_freq_damping(1.0, 24.0, 0.86),
            liquid_palette_rgb: [
                [88.0, 128.0, 224.0],
                [142.0, 96.0, 228.0],
                [64.0, 192.0, 182.0],
                [214.0, 114.0, 168.0],
            ],
            liquid_target_rgb: [
                [88.0, 128.0, 224.0],
                [142.0, 96.0, 228.0],
                [64.0, 192.0, 182.0],
                [214.0, 114.0, 168.0],
            ],
            wallpaper_palette: None,
            beat_energy: 0.0,
            bass_avg: 0.16,
            bass_pulse: 0.0,
            beat_glow_env: 0.0,
            liquid_mesh_phase: 0.0,

            pill_w: Spring::from_freq_damping(28.0, 17.0, 0.72),
            pill_h: Spring::from_freq_damping(2.0, 17.0, 0.72),
            expand_t: Spring::from_freq_damping(0.0, 17.0, 0.76),
            visibility_t: Spring::from_freq_damping(0.0, 17.0, 0.72),
            page_pos: Spring::from_freq_damping(0.0, 18.0, 1.0),
            lyrics_morph_t: Spring::from_freq_damping(initial_lyrics, 16.5, 0.78),
            ear_r: Spring::from_freq_damping(2.0, 17.0, 0.74),
            bottom_r: Spring::from_freq_damping(14.0, 17.0, 0.74),
            hover_t: Spring::from_freq_damping(0.0, 19.0, 0.75),
            volume_bar_t: Spring::from_freq_damping(0.5, 21.0, 0.76),
            brightness_bar_t: Spring::from_freq_damping(1.0, 21.0, 0.78),
            mute_shake_t: Spring::from_freq_damping(0.0, 26.0, 0.42),
            drag_overlay_t: Spring::from_freq_damping(0.0, 22.0, 0.80),
            shelf_drop_bounce_t: Spring::from_freq_damping(1.0, 20.0, 0.55),
            drag_woke_notch: false,
            focus_timer_total_secs: 25 * 60,
            focus_timer_rem_secs: (25 * 60) as f32,
            focus_timer_running: false,
            deep_focus_active: false,
            focus_is_break: false,
            focus_timer_mode: FocusTimerMode::Pomodoro,
            seg_focus_mode_t: Spring::from_freq_damping(0.0, 21.0, 0.76),
            focus_sub_tab: FocusSubTab::Timer,
            seg_focus_tab_t: Spring::from_freq_damping(0.0, 22.0, 0.78),
            focus_sub_trans_t: Spring::from_freq_damping(1.0, 26.0, 0.88),
            shelf_filter_trans_t: Spring::from_freq_damping(1.0, 26.0, 0.88),
            quick_timer_total_secs: 5 * 60,
            quick_timer_rem_secs: (5 * 60) as f32,
            quick_timer_running: false,
            quick_timer_side_paused: false,
            stopwatch_elapsed_secs: 0.0,
            stopwatch_running: false,
            stopwatch_side_paused: false,
            stopwatch_laps: Vec::with_capacity(8),
            focus_custom_input: String::new(),
            translation_pill: TranslationPillState::default(),
            tele_cpu_anim: 0.0,
            tele_ram_anim: 0.0,
            tele_gpu_anim: 0.0,
            local_weather: None,
            weather_last_fetch_ms: 0,
            pc_idle_ms: 0,
            mascot_idle_sleeping: false,
            mascot_context_override: MascotContextOverride::None,
            mascot_demo_sleep_until_ms: 0,
            mascot_transfer_joy_until_ms: 0,
            mascot_notif_peek_until_ms: 0,
            local_hour_override: None,
            odometers: HashMap::new(),
            lyrics_scroll: Spring::new(0.0, 185.0, 24.0),
            lyric_line_t: Spring::new(1.0, 220.0, 24.0),
            float_lyric_t: Spring::new(1.0, 270.0, 25.0),
            ambient_r: Spring::new(200.0, 110.0, 20.0),
            ambient_g: Spring::new(208.0, 110.0, 20.0),
            ambient_b: Spring::new(224.0, 110.0, 20.0),
            ambient_alpha: Spring::new(0.0, 130.0, 21.0),
            droplet_stretch: Spring::new(0.0, 320.0, 20.0),
            droplet_y_scale: Spring::new(1.0, 280.0, 15.0),
            droplet_dir_opening: true,
            dock_t: Spring::from_freq_damping(0.0, 12.0, 0.80),
            dock_hover: false,
            dock_leave_at_ms: None,
            dock_bounds_dip: None,
            vol_popover_open: false,
            vol_popover_hover: false,
            vol_popover_t: Spring::from_freq_damping(0.0, 18.0, 0.74),
            vol_popover_bounds_dip: None,
            art_scale: Spring::from_freq_damping(1.0, 16.5, 0.72),
            split_gap_t: Spring::from_freq_damping(0.0, 17.0, 0.68),
            eyes_peek_isolated: false,
            mag_pull_x: Spring::from_freq_damping(0.0, 16.5, 0.62),
            mag_pull_y: Spring::from_freq_damping(0.0, 17.0, 0.68),
            press_recoil_t: Spring::from_freq_damping(0.0, 24.0, 0.65),
            last_press_pos: (CANVAS_LOGICAL_W * 0.5, 18.0),
            seg_shelf_t: Spring::from_freq_damping(0.0, 19.0, 0.74),
            seg_shelf_filter_t: Spring::from_freq_damping(0.0, 21.0, 0.76),
            seg_mirror_t: Spring::from_freq_damping(0.0, 21.0, 0.76),
            seg_rec_target_t: Spring::from_freq_damping(init_rec_target, 21.0, 0.76),
            seg_rec_format_t: Spring::from_freq_damping(init_rec_format, 21.0, 0.76),
            seg_ai_mode_t: Spring::from_freq_damping(0.0, 21.0, 0.76),
            toast_pill_t: Spring::from_freq_damping(0.0, 22.0, 0.78),
            side_rec: SideIslandState::new(8.0),
            side_focus: SideIslandState::new(8.0),
            focus_side_paused: false,
            vol_rubber_band: 0.0,
            focus_vol_rubber_band: 0.0,
            hover_edge_pull_x: Spring::from_freq_damping(0.0, 14.5, 0.65),
            hover_edge_pull_y: Spring::from_freq_damping(0.0, 14.5, 0.65),
            edge_anchor: (CANVAS_LOGICAL_W * 0.5, 16.0),
            edge_bulge_x: Spring::from_freq_damping(0.0, 22.0, 0.55),
            edge_bulge_y: Spring::from_freq_damping(0.0, 22.0, 0.55),
            edge_pull_engaged: false,
            edge_approach_active: false,
            prev_edge_cursor_dip: None,
            edge_ripple_anchor: (CANVAS_LOGICAL_W * 0.5, 16.0),
            edge_ripple_amp: Spring::from_freq_damping(0.0, 12.5, 0.92),
            edge_ripple_phase: 0.0,
            pinch_drop_active: false,
            pinch_drop_x: 0.0,
            pinch_drop_y: 0.0,
            pinch_drop_vx: 0.0,
            pinch_drop_vy: 0.0,
            pinch_drop_r: 4.5,
            pinch_drop_t: 0.0,
            expand_origin_x: Spring::from_freq_damping(CANVAS_LOGICAL_W * 0.5, 17.0, 0.80),
            expand_origin_y: Spring::from_freq_damping(0.0, 17.0, 0.80),
            expand_bias_x: Spring::from_freq_damping(0.0, 15.0, 0.72),
            expand_lead_pull: Spring::from_freq_damping(0.0, 18.0, 0.62),
            expand_trail_pull: Spring::from_freq_damping(0.0, 12.5, 0.74),
            touch_ripple_t: Spring::from_freq_damping(1.0, 16.0, 0.86),
            touch_ripple_pos: (CANVAS_LOGICAL_W * 0.5, 18.0),
            model_menu_t: Spring::from_freq_damping(0.0, 20.0, 0.76),
            history_menu_t: Spring::from_freq_damping(0.0, 20.0, 0.76),
            content_sharpness_t: Spring::from_freq_damping(1.0, 24.0, 0.88),
            art_crossfade_t: Spring::from_freq_damping(1.0, 11.5, 0.90),
            edge_glow_t: Spring::from_freq_damping(0.0, 13.0, 0.82),
            edge_glow_phase: 0.0,
            seek_rubber_band: 0.0,
            ai_scroll_overscroll: 0.0,
            shelf_scroll_overscroll: 0.0,
            completion_pulse_t: Spring::from_freq_damping(0.0, 14.0, 0.72),
            play_pause_t: Spring::from_freq_damping(0.0, 22.0, 0.78),
            media_prev_kick: Spring::from_freq_damping(0.0, 26.0, 0.62),
            media_next_kick: Spring::from_freq_damping(0.0, 26.0, 0.62),
            display_refresh_hz: crate::win32::fullscreen::query_display_refresh_hz(),
            dragging_voice_scrub_id: None,
            swipe_card_drag: None,
            swipe_card_offsets: HashMap::new(),
            mascot_eyes: MascotEyeState::new(now_tick),
            peek_started_ms: 0,
            peek_next_ms: peek_init_ms,
            spectrum: [0.22, 0.45, 0.72, 0.38, 0.25],

            lyric_active_idx: None,
            lyric_prev_idx: None,
            float_lyric_cur: String::new(),
            float_lyric_prev: String::new(),
            float_lyric_target_w: 320.0,
            float_lyric_anim_s: 0.0,

            dirty: true,
            phase_radians: 0.0,
            spinner_radians: 0.0,
            last_tick_ms: now_tick,
            status_toast: None,
            last_toast_text: String::new(),

            volume: VolumeState::default(),
            battery,
            media: MediaSnapshot::default(),
            audio_endpoint: None,
            media_ctrl: None,
            audio_visualizer: AudioLoopbackVisualizer::new(),
            notification_monitor,
            active_notification: None,
            notif_expires_ms: 0,
            notif_reply_open: false,
            notif_reply_text: String::new(),
            phone_drop_server: None,
            phone_drop_daemon: None,
            phone_drop_mailbox: Arc::new(Mutex::new(Vec::new())),
            phone_pair_mailbox: Arc::new(Mutex::new(None)),
            phone_continuity_mailbox: Arc::new(Mutex::new(Vec::new())),
            phone_remote_status: Arc::new(Mutex::new(RemotePcStatusSnapshot {
                pc_name: detect_pc_name(),
                ..Default::default()
            })),
            phone_progress: Arc::new(Mutex::new(PhoneTransferProgress::default())),
            phone_progress_snap: PhoneTransferProgress::default(),
            phone_progress_smooth: Spring::from_freq_damping(0.0, 18.0, 0.92),
            phone_transfer_hold_until_ms: 0,
            phone_transfer_last_sending: false,
            phone_transfer_last_filename: String::new(),
            phone_live_route: if is_paired {
                PhoneConnectionRoute::Offline
            } else {
                PhoneConnectionRoute::Unpaired
            },
            phone_battery_pct: None,
            phone_charging: false,
            phone_last_battery_alert: None,
            phone_last_seen_ms: 0,
            phone_usb_plugged: false,
            phone_last_usb_hud_ms: 0,
            phone_recv_banner: None,
            phone_continuity_banner: None,
            phone_notif_banner: None,
            phone_notif_reply_open: false,
            phone_gallery_items: Vec::new(),
            phone_gallery_loading: false,
            phone_gallery_error: None,
            phone_gallery_perm_missing: false,
            phone_gallery_last_fetch_ms: 0,
            phone_gallery_mailbox: Arc::new(Mutex::new(None)),
            phone_photo_mailbox: Arc::new(Mutex::new(None)),
            phone_reply_mailbox: Arc::new(Mutex::new(None)),
            pressed_phone_photo_drag: None,
            suppress_next_auto_sync_to_phone: false,
            last_remote_clip_fp: None,
            last_remote_clip_img_until_ms: 0,
            shelf_phone_drop_bounds_dip: None,
            drag_over_phone_drop: false,
            dictation_active: false,
            dictation_processing: false,
            dictation_audio: VoiceRecorder::new(),
            dictation_mailbox: Arc::new(Mutex::new(None)),
            process_monitor: ProcessMonitorState::new(),
            focus_sounds,
            webcam: WebcamMirror::new(),
            webcam_frame: WebcamFrameState::default(),
            webcam_overlay_open: false,
            screen_recorder: ScreenRecorder::new(),
            rec_state: ScreenRecorderState::default(),
            rec_countdown_until_ms: None,
            rec_banner_until_ms: None,
            rec_pending_target_rect: None,
            dragging_focus_vol: false,
            tts: TtsEngine::new(),
            tts_state: TtsPlaybackState::default(),
            last_seen_track: None,
            media_session_boot_ms: now_tick,
            prev_foreground_hwnd: 0,
            notch_hwnd_raw: 0,
            lyrics_cache: LyricsCache::new(),
            lyrics_mailbox: Arc::new(Mutex::new(Vec::new())),
            current_lyrics: TrackLyrics::default(),
            lyrics_manual_offset: 0.0,
            lyrics_manual_until: 0,
            lyrics_max_scroll: 0.0,
            shelf: ShelfStore::load(),
            clipboard_history: ClipboardHistory::new(),
            shelf_scroll: 0.0,
            shelf_max_scroll: 0.0,
            shelf_scroll_bounds_dip: None,
            clip_search_query: String::new(),
            clip_scroll_x: 0.0,
            clip_max_scroll_x: 0.0,
            selected_clip_id: None,
            selected_shelf_idx: None,
            lightbox_target: None,
            last_lightbox_target: None,
            lightbox_source_rect: None,
            last_phone_thumb_rect: None,
            lightbox_t: Spring::new(0.0, 340.0, 26.0),
            media_preview: MediaPreviewPlayer::new(),
            pdf_preview: PdfPreviewState::new(),
            text_preview: String::new(),
            text_preview_title: String::new(),
            lightbox_scroll: 0.0,
            lightbox_max_scroll: 0.0,
            dragging_preview_seek: false,
            dragging_preview_vol: false,
            prayer,

            ai_mode: AiMode::Chat,
            ai_prompt: String::new(),
            ai_editor: MultilineEditor::default(),
            ai_editing_idx: None,
            ai_edit_backup: None,
            ai_attachments: Vec::new(),
            ai_next_attach_id: 1,
            ai_last_sent_attachments: Vec::new(),
            ai_audio: None,
            ai_last_sent_audio: None,
            ai_busy: false,
            ai_request_seq: 0,
            ai_history: VecDeque::with_capacity(8),
            ai_scroll: 0.0,
            ai_max_scroll: 0.0,
            ai_pin_to_bottom: true,
            ai_scroll_bounds_dip: None,
            ai_mailbox: Arc::new(Mutex::new(Vec::new())),
            ai_stream_mailbox: Arc::new(Mutex::new(Vec::new())),
            ai_models_mailbox: Arc::new(Mutex::new(Vec::new())),
            ai_models_busy: false,
            ai_show_history_menu: false,
            ai_confirm_clear_history: false,
            ai_show_model_menu: false,
            ai_model_menu_scroll: 0.0,
            ai_model_menu_max_scroll: 0.0,
            ai_model_menu_bounds_dip: None,
            ai_saved_chats: load_saved_ai_chats(),
            ai_current_chat_id: next_epoch_session_id(),
            ai_code_snippets: Vec::new(),
            live_session: GeminiLiveSession::new(),
            live_state: LiveUiSnapshot::default(),
            live_screen_pref: true,
            voice_recorder: VoiceRecorder::new(),
            voice_visual: RecordingVisualState::default(),
            drop_mailbox: Arc::new(Mutex::new(Default::default())),

            hit_targets: Vec::with_capacity(64),
            control_anims: HashMap::with_capacity(16),
            hovered_control_id: None,
            pressed_control_id: None,
            shelf_card_bounds_dip: Vec::with_capacity(24),
            hovered_shelf_key: None,
            shelf_card_anims: HashMap::with_capacity(24),
            cursor_pos: (-1.0, -1.0),
            last_pill_bounds: (CANVAS_LOGICAL_W * 0.5 - 120.0, 0.0, 240.0, 34.0),
            pressed_shelf_drag: None,
            dragging_volume: false,
            dragging_seek: false,
            seek_preview_ratio: None,

            available_update: None,
            update_download: crate::widgets::update_checker::UpdateDownloadProgress::default(),
            update_pill_dismissed: false,
            update_pill_t: Spring::from_freq_damping(0.0, 24.0, 0.82),
            update_pill_bounds_dip: None,
            onboarding_active: !onboarding_done,
            onboarding_step: 0,
            onboarding_api_input: api_key,
            onboarding_qr_matrix: Vec::new(),
            onboarding_qr_url: String::new(),
            app_volume_drawer_open: false,
            app_audio_sessions: Vec::new(),
            last_app_audio_poll_ms: 0,
            media_scrub_hover_frac: None,
            media_scrub_hover_x: 0.0,
            page_worm_pos: 0.0,
            page_worm_vel: 0.0,
            page_worm_stretch: 0.0,
            tab_swipe_tracker: TabSwipeVelocityTracker::default(),
            dock_capsule_x: Spring::from_freq_damping(CANVAS_LOGICAL_W * 0.5, 24.0, 0.80),
            dock_pill_w: Spring::from_freq_damping(78.0, 24.0, 0.82),
            dock_capsule_initialized: false,
            dock_icon_kicks: std::array::from_fn(|_| Spring::from_freq_damping(0.0, 26.0, 0.52)),
            gear_nudge_spring: Spring::from_freq_damping(0.0, 22.0, 0.62),
            bell_swing_spring: Spring::from_freq_damping(0.0, 18.0, 0.38),
            mirror_use_phone_cam: false,
            last_compact_art_rect: None,
            last_expanded_art_rect: None,
            phone_webcam_jpeg: None,
            phone_webcam_seq: 0,
            phone_webcam_last_rx_ms: 0,
            ai_selectable_blocks: Vec::with_capacity(32),
            ai_selection: None,
            ai_selecting: false,
            ai_ctx_menu_pt: None,
            ai_copied_code_flash_ms: 0,
            ai_copied_code_idx: None,
            float_lyrics_bounds_dip: None,

            app_mixer_t: Spring::from_freq_damping(0.0, 24.0, 0.82),
            app_mixer_scroll: 0.0,
            app_mixer_max_scroll: 0.0,
            app_mixer_bounds_dip: None,
            app_audio_mailbox: Arc::new(Mutex::new(None)),
            app_audio_poll_busy: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            audio_output_popover_open: false,
            audio_output_t: Spring::from_freq_damping(0.0, 24.0, 0.82),
            audio_output_devices: Vec::new(),
            last_audio_outputs_poll_ms: 0,
            notif_inbox_open: false,
            notif_inbox_has_animated_media: false,
            lightbox_has_animated_media: false,
            notif_inbox_t: Spring::from_freq_damping(0.0, 24.0, 0.82),
            notif_inbox: VecDeque::with_capacity(28),
            notif_dismiss_anims: HashMap::new(),
            shelf_dismiss_anims: HashMap::new(),
            reply_sent_until_ms: HashMap::new(),
            next_notif_inbox_id: 1,
            notif_inbox_scroll: 0.0,
            notif_inbox_max_scroll: 0.0,
            notif_inbox_bounds_dip: None,
            inbox_reply_id: None,
            inbox_reply_text: String::new(),
            active_voice_notif_id: None,
            onboarding_step_t: Spring::from_freq_damping(1.0, 24.0, 0.82),
            onboarding_step_dir: 1.0,
            focus_mixer_strip_t: Spring::from_freq_damping(initial_focus_strip, 24.0, 0.82),
            focus_mixer_scroll_x: 0.0,
            focus_mixer_max_scroll_x: 0.0,
            focus_mixer_bounds_dip: None,
            shelf_file_filter: ShelfFileFilter::All,
            notch_resizing: false,
            notch_resize_start_y: 0.0,
            notch_resize_start_h: 340.0,
            notch_resize_live_h: None,
            notch_resize_preview_preset: None,
            resize_grip_bounds_dip: None,
            shelf_notes_open: false,
            notes_doc: crate::widgets::phone_drop::notes::load_notes_doc(),
            notes_edit_target: NotesEditTarget::None,
            notes_scroll: 0.0,
            notes_max_scroll: 0.0,
            last_remote_focus_sync_ms: 0,
            suppress_focus_push: false,

            system_vitals: crate::widgets::hud_monitors::SystemVitals::default(),
            privacy_tooltip_open: false,
            meeting_active: false,
            clipboard_qr_text: None,
            clipboard_qr_t: Spring::from_freq_damping(0.0, 24.0, 0.82),
            ai_snip_annotate_open: false,
            ai_snip_tool: SnipAnnotTool::PenRed,
            ai_snip_annotations: Vec::new(),
            ai_snip_canvas_rect: None,
            ai_snip_dragging: false,
            rec_last_path: None,
            rec_trim_start_frac: 0.0,
            rec_trim_end_frac: 1.0,
            rec_trim_busy: false,
            lyrics_offset_ms: 0,
            shelf_select_mode: false,
            shelf_selected_paths: Vec::new(),

            rec_out_menu_open: false,
            rec_in_menu_open: false,
            rec_out_menu_t: Spring::from_freq_damping(0.0, 24.0, 0.82),
            rec_in_menu_t: Spring::from_freq_damping(0.0, 24.0, 0.82),
            rec_output_devices: Vec::new(),
            rec_input_devices: Vec::new(),
            phone_received_items: Vec::new(),
            phone_file_filter: ShelfFileFilter::All,
            seg_phone_filter_t: Spring::from_freq_damping(0.0, 21.0, 0.76),
            phone_select_mode: false,
            phone_selected_paths: Vec::new(),
        };
        app.api_key = app.onboarding_api_input.clone();
        if app.onboarding_active {
            app.refresh_onboarding_qr();
        }
        app.apply_motion_preset();
        app.recompute_targets();
        app
    }

    pub fn refresh_onboarding_qr(&mut self) {
        let lan = crate::widgets::phone_drop::detect_lan_ip().unwrap_or_else(|| "127.0.0.1".into());
        let port = self
            .phone_drop_daemon
            .as_ref()
            .map(|d| d.listen_port())
            .unwrap_or_else(|| self.config.phone_drop.listen_port.max(48921));
        let tok = &self.config.phone_drop.pair_token;
        let url = format!("nens://pair?ip={lan}&port={port}&token={tok}");
        self.onboarding_qr_matrix = encode_qr(&url).unwrap_or_default();
        self.onboarding_qr_url = url;
    }

    pub fn selected_ai_text(&self) -> Option<String> {
        let sel = self.ai_selection?;
        if self.ai_selectable_blocks.is_empty() {
            return None;
        }
        let max_idx = self.ai_selectable_blocks.len() - 1;
        let a_b = sel.anchor_block.min(max_idx);
        let f_b = sel.focus_block.min(max_idx);
        let (lo_b, lo_u, hi_b, hi_u) = if a_b < f_b || (a_b == f_b && sel.anchor_utf16 <= sel.focus_utf16) {
            (a_b, sel.anchor_utf16, f_b, sel.focus_utf16)
        } else {
            (f_b, sel.focus_utf16, a_b, sel.anchor_utf16)
        };
        let mut parts = Vec::new();
        for b_idx in lo_b..=hi_b {
            let blk = &self.ai_selectable_blocks[b_idx];
            let units: Vec<u16> = blk.text.encode_utf16().collect();
            let s = if b_idx == lo_b { (lo_u as usize).min(units.len()) } else { 0 };
            let e = if b_idx == hi_b { (hi_u as usize).min(units.len()) } else { units.len() };
            if e > s {
                parts.push(String::from_utf16_lossy(&units[s..e]));
            }
        }
        let joined = parts.join("\n");
        (!joined.is_empty()).then_some(joined)
    }

    pub fn sync_focus_sound_mix(&mut self) {
        self.focus_sounds.set_mix(
            &self.config.focus_mixer_active,
            &self.config.focus_mixer_volumes,
        );
        if let Some(first_active) = FocusSoundKind::ALL
            .iter()
            .copied()
            .find(|k| self.config.focus_mixer_active[k.index()])
        {
            self.config.focus_sound_preset = first_active;
        }
        let _ = crate::config::save_config(&self.config);
        self.sync_remote_pc_status();
    }

    #[inline]
    pub fn control_anim(&self, id: u32) -> (f32, f32) {
        self.control_anims
            .get(&id)
            .map(|a| (a.hover, a.press))
            .unwrap_or((0.0, 0.0))
    }

    #[inline]
    pub fn control_bounce_scale(&self, id: u32) -> f32 {
        self.control_anims
            .get(&id)
            .map(|a| a.bounce.value.clamp(0.90, 1.08))
            .unwrap_or(1.0)
    }

    pub fn unread_inbox_count(&self) -> usize {
        self.notif_inbox
            .iter()
            .filter(|n| !n.is_read)
            .map(|n| n.unread_count.max(1) as usize)
            .sum()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_inbox_notification(
        &mut self,
        source: StoredNotificationSource,
        app_name: String,
        title: String,
        body: String,
        can_reply: bool,
        reply_key: String,
        is_call: bool,
    ) {
        self.push_rich_inbox_notification(
            source,
            app_name,
            title,
            body,
            can_reply,
            reply_key,
            is_call,
            String::new(),
            String::new(),
            Vec::new(),
            None,
            None,
            false,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_rich_inbox_notification(
        &mut self,
        source: StoredNotificationSource,
        app_name: String,
        title: String,
        body: String,
        can_reply: bool,
        reply_key: String,
        is_call: bool,
        sbn_key: String,
        group_key: String,
        mut messages: Vec<crate::widgets::phone_drop::NotifThreadMsg>,
        image_path: Option<PathBuf>,
        audio_path: Option<PathBuf>,
        is_voice_note: bool,
        voice_note_secs: Option<u16>,
    ) {
        let now = get_tick_ms();
        let dup = self.notif_inbox.front().is_some_and(|f| {
            f.source == source
                && f.app_name == app_name
                && f.title == title
                && f.body == body
                && f.messages.len() == messages.len()
                && image_path.is_none()
                && audio_path.is_none()
                && now.saturating_sub(f.received_at_ms) < 5_000
        });
        if dup {
            return;
        }

        let conv_key = normalized_notif_conversation_key(source, &app_name, &title, &group_key, &sbn_key);
        let title_is_self = is_self_reply_title(&title);
        let match_idx = self.notif_inbox.iter().position(|n| {
            normalized_notif_conversation_key(n.source, &n.app_name, &n.title, &n.group_key, &n.sbn_key)
                == conv_key
                || (title_is_self
                    && n.source == source
                    && n.app_name.eq_ignore_ascii_case(&app_name)
                    && !sbn_key.is_empty()
                    && n.sbn_key == sbn_key)
        });

        if let Some(idx) = match_idx {
            if let Some(mut existing) = self.notif_inbox.remove(idx) {
                if !app_name.is_empty() {
                    existing.app_name = app_name;
                }
                if !title.is_empty()
                    && !(title_is_self && !existing.title.is_empty() && !is_self_reply_title(&existing.title))
                {
                    existing.title = title;
                }
                if !body.is_empty() {
                    existing.body = body.clone();
                }
                existing.received_at_ms = now;
                existing.is_read = self.notif_inbox_open;
                if self.notif_inbox_open {
                    existing.unread_count = 0;
                } else {
                    existing.unread_count = existing.unread_count.saturating_add(1);
                }
                existing.can_reply = existing.can_reply || can_reply || source == StoredNotificationSource::Windows;
                if !reply_key.is_empty() {
                    existing.reply_key = reply_key;
                }
                if !sbn_key.is_empty() {
                    existing.sbn_key = sbn_key;
                }
                if !group_key.is_empty() {
                    existing.group_key = group_key;
                }
                existing.is_call = is_call;
                if let Some(img) = image_path {
                    existing.image_path = Some(img);
                }
                if let Some(aud) = audio_path {
                    existing.audio_path = Some(aud);
                }
                if is_voice_note {
                    existing.is_voice_note = true;
                }
                if voice_note_secs.is_some() {
                    existing.voice_note_secs = voice_note_secs;
                }
                if !messages.is_empty() {
                    if messages.len() > 8 {
                        let start = messages.len() - 8;
                        messages = messages.split_off(start);
                    }
                    existing.messages = messages;
                } else if !body.is_empty() {
                    let tail_same = existing.messages.last().is_some_and(|m| m.text == body);
                    if !tail_same {
                        existing.messages.push(crate::widgets::phone_drop::NotifThreadMsg {
                            sender: existing.title.clone(),
                            text: body,
                            ts_ms: now,
                            is_self: false,
                        });
                        if existing.messages.len() > 8 {
                            let start = existing.messages.len() - 8;
                            existing.messages = existing.messages.split_off(start);
                        }
                    }
                }
                self.notif_inbox.push_front(existing);
                if self.config.motion_preset != MotionPreset::ReducedMotion {
                    self.bell_swing_spring.impulse(9.5);
                }
                self.dirty = true;
                return;
            }
        }

        if messages.len() > 8 {
            let start = messages.len() - 8;
            messages = messages.split_off(start);
        }
        let id = self.next_notif_inbox_id;
        self.next_notif_inbox_id += 1;
        let is_read = self.notif_inbox_open;
        self.notif_inbox.push_front(StoredNotification {
            id,
            source,
            app_name,
            title,
            body,
            received_at_ms: now,
            is_read,
            unread_count: if is_read { 0 } else { 1 },
            replied: false,
            can_reply: can_reply || source == StoredNotificationSource::Windows,
            reply_key,
            is_call,
            image_path,
            voice_note_secs,
            sbn_key,
            group_key,
            messages,
            audio_path,
            is_voice_note,
        });
        while self.notif_inbox.len() > 25 {
            self.notif_inbox.pop_back();
        }
        if self.config.motion_preset != MotionPreset::ReducedMotion {
            self.bell_swing_spring.impulse(9.5);
        }
        self.dirty = true;
    }

    pub fn trigger_app_audio_poll_async(&mut self) {
        if self.app_audio_poll_busy.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return;
        }
        self.last_app_audio_poll_ms = get_tick_ms();
        let mb = Arc::clone(&self.app_audio_mailbox);
        let busy = Arc::clone(&self.app_audio_poll_busy);
        std::thread::Builder::new()
            .name("NensAppAudioPoll".into())
            .spawn(move || {
                let list = enumerate_app_audio_sessions();
                if let Ok(mut g) = mb.lock() {
                    *g = Some(list);
                }
                busy.store(false, std::sync::atomic::Ordering::Release);
            })
            .ok();
    }

    #[inline]
    pub fn shelf_card_hover(&self, key: u64) -> f32 {
        self.shelf_card_anims.get(&key).copied().unwrap_or(0.0)
    }

    pub fn active_monitor(&self) -> MonitorRect {
        self.monitors
            .get(self.config.monitor_index)
            .or_else(|| self.monitors.first())
            .cloned()
            .unwrap()
    }

    pub fn effective_scale(&self) -> f32 {
        let mon = self.active_monitor();
        self.config.resolve_scale(mon.rect.right - mon.rect.left)
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        let text = msg.into();
        self.last_toast_text = text.clone();
        self.status_toast = Some((text, get_tick_ms() + 2600));
        self.toast_pill_t.set_target(1.0);
        self.dirty = true;
    }

    pub fn is_hud_active(&self, now_tick: u64) -> bool {
        self.hud_kind.is_some() && now_tick < self.hud_until_tick
    }

    pub fn show_hud(&mut self, kind: HudKind, duration_ms: u64) {
        let enabled = match kind {
            HudKind::Volume => self.config.hud.volume,
            HudKind::Battery => self.config.hud.battery,
            HudKind::Brightness => self.config.hud.brightness,
            HudKind::KeyboardLayout => self.config.hud.keyboard_layout,
            HudKind::CapsLock => self.config.hud.caps_lock,
            HudKind::DeviceEvent => self.config.hud.device_connections,
            HudKind::OcrCopied => true,
            HudKind::TrackChange => self.config.track_change_toast_enabled,
            HudKind::DailyGlance => true,
            HudKind::Dictation => true,
            HudKind::PhoneTransfer => true,
            HudKind::PhoneContinuity => true,
        };
        if !enabled {
            return;
        }
        let now_ms = get_tick_ms();
        let is_new_distinct_hud = self.hud_kind != Some(kind)
            || now_ms >= self.hud_until_tick
            || !matches!(kind, HudKind::Volume | HudKind::Brightness);
        self.hud_kind = Some(kind);
        self.hud_until_tick = now_ms + duration_ms;
        if is_new_distinct_hud {
            self.hud_event_rev = self.hud_event_rev.wrapping_add(1);
        }
        if self.lifecycle == NotchLifecycle::Hidden || self.lifecycle == NotchLifecycle::EyesPeek {
            self.lifecycle = NotchLifecycle::Collapsed;
            self.eyes_peek_isolated = false;
            self.collapsed_since = None;
        }
        self.dirty = true;
        self.recompute_targets();
    }

    pub fn play_ui_sound_kind(&self, kind: UiSoundKind) {
        let profile = if !self.config.ui_micro_sounds_enabled
            && self.config.ui_sound_profile == crate::config::UiSoundProfile::SoftMinimal
        {
            crate::config::UiSoundProfile::Off
        } else {
            self.config.ui_sound_profile
        };
        play_ui_sound_profile(kind, profile, self.config.ui_sound_volume);
    }

    pub fn is_phone_transfer_pill_active(&self, now: u64) -> bool {
        self.phone_progress_snap.active
            || (self.phone_progress_snap.finished
                && self.phone_progress_snap.success
                && now < self.phone_transfer_hold_until_ms)
    }

    pub fn current_pill_content_key(&self, now: u64) -> PillContentKey {
        let is_eyes_isolated = self.lifecycle == NotchLifecycle::EyesPeek
            || (self.lifecycle == NotchLifecycle::Hidden && self.eyes_peek_isolated);
        if is_eyes_isolated {
            return PillContentKey::EyesPeek;
        }
        if self.drag_hover {
            return PillContentKey::DragHover;
        }
        if self.has_prayer_reminder(now) {
            return PillContentKey::PrayerReminder;
        }
        if self.has_active_notification(now) {
            if let Some(n) = &self.active_notification {
                return PillContentKey::WindowsNotif(n.id);
            }
        }
        if self.is_phone_transfer_pill_active(now) {
            return PillContentKey::PhoneTransfer;
        }
        if let Some(hud) = self.hud_kind.filter(|_| now < self.hud_until_tick) {
            return PillContentKey::Hud(hud, self.hud_event_rev);
        }
        if self.is_floating_lyrics_pill(now) {
            return PillContentKey::FloatingLyrics;
        }
        if self.voice_visual.active {
            return PillContentKey::VoiceListening;
        }
        match self.main_notch_owner() {
            MainNotchOwner::Media => {
                return PillContentKey::MediaTrack(self.media.artwork_revision);
            }
            MainNotchOwner::Focus => {
                return PillContentKey::FocusTimer;
            }
            MainNotchOwner::Recording => {
                if self.rec_countdown_until_ms.is_some() {
                    return PillContentKey::RecCountdown;
                }
                return PillContentKey::Recording;
            }
            MainNotchOwner::Idle => {}
        }
        if self.live_state.active {
            return PillContentKey::GeminiLive;
        }
        if self.media.has_session {
            return PillContentKey::MediaTrack(self.media.artwork_revision);
        }
        if self.config.process_monitor_enabled
            && (self.process_monitor.active.is_some()
                || self
                    .process_monitor
                    .finished_banner
                    .is_some_and(|(_, _, exp)| now < exp))
        {
            return PillContentKey::ProcessMonitor;
        }
        PillContentKey::Idle
    }

    pub fn maybe_trigger_daily_glance(&mut self, force: bool) -> bool {
        if !force && !self.config.daily_glance_enabled {
            return false;
        }
        let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let today = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay);
        if !force && self.config.daily_glance_last_date == today {
            return false;
        }
        self.config.daily_glance_last_date = today.clone();
        let _ = crate::config::save_config(&self.config);
        logger::event(&format!("[daily-glance] showing welcome pill (date={today}, force={force})"));
        self.show_hud(HudKind::DailyGlance, 3500);
        true
    }

    pub fn trigger_smart_greeting(&mut self, hwnd: windows::Win32::Foundation::HWND) {
        let now = get_tick_ms();
        let should_fetch = self.local_weather.is_none()
            || now.saturating_sub(self.weather_last_fetch_ms) >= 20 * 60 * 1000;
        if should_fetch {
            self.weather_last_fetch_ms = now;
            spawn_fetch_local_weather(
                hwnd,
                self.config.prayer.latitude,
                self.config.prayer.longitude,
                now,
            );
        }
        self.show_hud(HudKind::DailyGlance, 3500);
        self.dirty = true;
    }

    pub fn check_track_change_toast(&mut self) {
        let now = get_tick_ms();
        if !self.media.has_session || self.media.title.trim().is_empty() {
            return;
        }
        let key = (self.media.title.clone(), self.media.artist.clone());
        let changed = self.last_seen_track.as_ref() != Some(&key);
        if !changed {
            return;
        }
        let had_prev = self.last_seen_track.is_some();
        self.last_seen_track = Some(key);
        self.lyrics_offset_ms = 0;
        self.art_crossfade_t.snap(0.0);
        self.art_crossfade_t.set_target(1.0);

        // Ignore very first startup SMTC read unless playing session switched later
        if !had_prev && now.saturating_sub(self.media_session_boot_ms) < 2200 {
            return;
        }
        if !self.config.track_change_toast_enabled || self.config.lyrics_mode || self.fullscreen_hidden {
            return;
        }
        if self.lifecycle == NotchLifecycle::Hidden || self.lifecycle == NotchLifecycle::EyesPeek {
            let dur_ms = (self.config.track_change_toast_secs.clamp(1.5, 8.0) * 1000.0) as u64;
            logger::event(&format!(
                "[media] track change toast: '{}' — '{}' ({:.1}s)",
                self.media.title,
                self.media.artist,
                dur_ms as f32 / 1000.0
            ));
            self.show_hud(HudKind::TrackChange, dur_ms);
        }
    }

    pub fn has_prayer_reminder(&self, now_tick: u64) -> bool {
        self.prayer
            .snapshot
            .as_ref()
            .and_then(|s| s.active_reminder.filter(|_| now_tick < s.reminder_expires_tick))
            .is_some()
    }

    pub fn enabled_pages(&self) -> Vec<CarouselPage> {
        self.config
            .enabled_pages()
            .into_iter()
            .map(CarouselPage::from_page_id)
            .collect()
    }

    pub fn page_slot(&self, page: CarouselPage) -> Option<usize> {
        self.enabled_pages().iter().position(|&p| p == page)
    }

    pub fn ensure_valid_active_page(&mut self) {
        let pages = self.enabled_pages();
        if !pages.contains(&self.active_page) {
            if let Some(&first) = pages.first() {
                self.active_page = first;
            }
        }
        if let Some(slot) = self.page_slot(self.active_page) {
            self.page_pos.snap(slot as f32);
        }
    }

    /// Resolves which tab should open when expanding the notch normally (respects `remember_last_tab`).
    pub fn default_open_page(&self) -> CarouselPage {
        if self.config.remember_last_tab {
            self.active_page
        } else {
            CarouselPage::Music
        }
    }

    pub fn live_activities(&self, now_tick: u64) -> Vec<LiveActivity> {
        let mut acts = Vec::with_capacity(4);
        if self.media.has_session && self.media.is_playing {
            acts.push(LiveActivity::MediaPlaying);
        }
        if self.config.process_monitor_enabled
            && (self.process_monitor.active.is_some()
                || self
                    .process_monitor
                    .finished_banner
                    .is_some_and(|(_, _, exp)| now_tick < exp))
        {
            acts.push(LiveActivity::ProcessActive);
        }
        if self.focus_sounds.is_playing() {
            acts.push(LiveActivity::FocusSoundPlaying);
        }
        if self.voice_visual.active {
            acts.push(LiveActivity::VoiceRecording);
        }
        if self.webcam.is_active() {
            acts.push(LiveActivity::WebcamActive);
        }
        acts
    }

    pub fn is_webcam_viewing_now(&self) -> bool {
        if self.lifecycle != NotchLifecycle::Expanded || self.fullscreen_hidden {
            return false;
        }
        self.webcam_overlay_open || self.active_page == CarouselPage::Mirror
    }

    pub fn sync_webcam_activation(&mut self, hwnd: windows::Win32::Foundation::HWND) {
        let want = self.is_webcam_viewing_now() && !self.mirror_use_phone_cam;
        if want && !self.webcam.is_active() {
            self.webcam.start(hwnd);
            if let Ok(st) = self.webcam.state.lock() {
                self.webcam_frame = st.clone();
            }
            self.dirty = true;
        } else if !want && self.webcam.is_active() {
            self.webcam.stop();
            self.webcam_frame = WebcamFrameState::default();
            self.dirty = true;
        }
    }

    pub fn record_remote_clip_text(&mut self, text: &str, now: u64) {
        self.suppress_next_auto_sync_to_phone = true;
        let fp = crate::widgets::phone_drop::clipboard_fingerprint_sha256(text.as_bytes());
        self.last_remote_clip_fp = Some((fp, now.saturating_add(5_000)));
    }

    pub fn record_remote_clip_image(&mut self, bytes: &[u8], now: u64) {
        self.suppress_next_auto_sync_to_phone = true;
        let fp = crate::widgets::phone_drop::clipboard_fingerprint_sha256(bytes);
        self.last_remote_clip_fp = Some((fp, now.saturating_add(5_000)));
        self.last_remote_clip_img_until_ms = now.saturating_add(5_000);
    }

    pub fn is_suppressed_remote_clip_text(&self, text: &str, now: u64) -> bool {
        if crate::widgets::phone_drop::looks_like_binary_clipboard_garbage(text) {
            return true;
        }
        let fp = crate::widgets::phone_drop::clipboard_fingerprint_sha256(text.as_bytes());
        matches!(self.last_remote_clip_fp, Some((prev, exp)) if now < exp && prev == fp)
    }

    pub fn is_suppressed_remote_clip_image(&self, bytes: &[u8], now: u64) -> bool {
        if now < self.last_remote_clip_img_until_ms {
            return true;
        }
        let fp = crate::widgets::phone_drop::clipboard_fingerprint_sha256(bytes);
        matches!(self.last_remote_clip_fp, Some((prev, exp)) if now < exp && prev == fp)
    }

    pub fn has_active_notification(&self, now_tick: u64) -> bool {
        !self.deep_focus_active
            && self.config.notifications_in_notch_enabled
            && self.active_notification.is_some()
            && now_tick < self.notif_expires_ms
    }

    pub fn today_date_string() -> String {
        let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)
    }

    pub fn record_completed_focus_session(&mut self, duration_secs: u32) {
        let today = Self::today_date_string();
        if self.config.focus_stats_date != today {
            self.config.focus_stats_date = today.clone();
            self.config.focus_today_secs = 0;
            self.config.focus_today_sessions = 0;
        }
        self.config.focus_today_secs = self.config.focus_today_secs.saturating_add(duration_secs);
        self.config.focus_today_sessions = self.config.focus_today_sessions.saturating_add(1);
        if self.config.focus_last_completed_date != today {
            if self.config.focus_last_completed_date.is_empty() {
                self.config.focus_streak_days = 1;
            } else {
                self.config.focus_streak_days = self.config.focus_streak_days.max(1).saturating_add(1);
            }
            self.config.focus_last_completed_date = today;
        } else if self.config.focus_streak_days == 0 {
            self.config.focus_streak_days = 1;
        }
        let _ = crate::config::save_config(&self.config);
    }

    pub fn build_remote_focus_snapshot(&self) -> crate::widgets::phone_drop::RemoteFocusSnapshot {
        let focus_channels: Vec<crate::widgets::phone_drop::RemoteFocusSoundChannel> =
            FocusSoundKind::ALL
                .iter()
                .map(|k| {
                    let idx = k.index();
                    crate::widgets::phone_drop::RemoteFocusSoundChannel {
                        id: k.id().to_string(),
                        label: k.label().to_string(),
                        active: self.config.focus_mixer_active[idx],
                        volume_pct: (self.config.focus_mixer_volumes[idx].clamp(0.0, 1.0) * 100.0)
                            .round() as u32,
                    }
                })
                .collect();
        let focus_mixes: Vec<crate::widgets::phone_drop::RemoteFocusMixPreset> = self
            .config
            .focus_custom_mixes
            .iter()
            .map(|m| crate::widgets::phone_drop::RemoteFocusMixPreset {
                name: m.name.clone(),
                active: m.active,
                volumes: m.volumes,
            })
            .collect();
        let (mode_str, timer_running, paused, remaining_secs, total_secs) =
            match self.focus_timer_mode {
                FocusTimerMode::Pomodoro => {
                    let rem = self.focus_timer_rem_secs.round().max(0.0) as u32;
                    let paused_flag = !self.focus_timer_running
                        && (self.focus_side_paused
                            || (rem > 0 && rem < self.focus_timer_total_secs));
                    (
                        "pomodoro".to_string(),
                        self.focus_timer_running,
                        paused_flag,
                        rem,
                        self.focus_timer_total_secs,
                    )
                }
                FocusTimerMode::Timer => {
                    let rem = self.quick_timer_rem_secs.round().max(0.0) as u32;
                    let paused_flag = !self.quick_timer_running
                        && (self.quick_timer_side_paused
                            || (rem > 0 && rem < self.quick_timer_total_secs));
                    (
                        "timer".to_string(),
                        self.quick_timer_running,
                        paused_flag,
                        rem,
                        self.quick_timer_total_secs,
                    )
                }
                FocusTimerMode::Stopwatch => {
                    let elapsed = self.stopwatch_elapsed_secs.round().max(0.0) as u32;
                    let paused_flag = !self.stopwatch_running
                        && (self.stopwatch_side_paused || elapsed > 0);
                    (
                        "stopwatch".to_string(),
                        self.stopwatch_running,
                        paused_flag,
                        elapsed,
                        0,
                    )
                }
            };
        let (preset, preset_label) = if self.config.focus_custom_audio_enabled {
            ("custom".to_string(), "Custom Track".to_string())
        } else {
            (
                self.config.focus_sound_preset.id().to_string(),
                self.config.focus_sound_preset.label().to_string(),
            )
        };
        let updated_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        crate::widgets::phone_drop::RemoteFocusSnapshot {
            playing: self.focus_sounds.is_playing(),
            master_volume_pct: (self.config.focus_sound_volume.clamp(0.0, 1.0) * 100.0).round()
                as u32,
            deep_focus: self.deep_focus_active,
            timer_running,
            is_break: self.focus_timer_mode == FocusTimerMode::Pomodoro && self.focus_is_break,
            remaining_secs,
            total_secs,
            mode: mode_str,
            paused,
            preset,
            preset_label,
            updated_at_ms,
            channels: focus_channels,
            mixes: focus_mixes,
        }
    }

    pub fn push_focus_to_phone(&self, sync_dnd: Option<bool>) {
        if self.suppress_focus_push {
            return;
        }
        if let Some(dev) = self.config.phone_drop.paired_device.clone() {
            let focus = self.build_remote_focus_snapshot();
            let dnd_opt = if self.config.focus_deep_sync_dnd {
                sync_dnd
            } else {
                None
            };
            crate::widgets::phone_drop::spawn_sync_focus_state(
                dev,
                self.config.phone_drop.pair_token.clone(),
                focus,
                dnd_opt,
            );
        }
    }

    pub fn refresh_notes_from_disk(&mut self) {
        self.notes_doc = crate::widgets::phone_drop::notes::load_notes_doc();
        self.dirty = true;
    }

    pub fn push_notes_to_phone(&self) {
        if let Some(dev) = self.config.phone_drop.paired_device.clone() {
            let payload = crate::widgets::phone_drop::notes::doc_to_response(&self.notes_doc);
            crate::widgets::phone_drop::spawn_sync_notes_to_phone(
                dev,
                self.config.phone_drop.pair_token.clone(),
                payload,
            );
        }
    }

    pub fn apply_remote_focus_action(&mut self, v: serde_json::Value) {
        fn parse_vol_unit(val: &serde_json::Value) -> Option<f32> {
            val.as_f64().map(|raw| {
                let norm = if raw > 1.0 { raw / 100.0 } else { raw };
                (norm as f32).clamp(0.0, 1.0)
            })
        }

        self.suppress_focus_push = true;
        if let Some(mode_str) = v.get("mode").and_then(|x| x.as_str()) {
            let next_mode = match mode_str.to_ascii_lowercase().as_str() {
                "timer" => Some(FocusTimerMode::Timer),
                "stopwatch" => Some(FocusTimerMode::Stopwatch),
                "pomodoro" => Some(FocusTimerMode::Pomodoro),
                _ => None,
            };
            if let Some(m) = next_mode {
                if self.focus_timer_mode != m {
                    self.focus_timer_mode = m;
                    self.seg_focus_mode_t.set_target(match m {
                        FocusTimerMode::Pomodoro => 0.0,
                        FocusTimerMode::Timer => 1.0,
                        FocusTimerMode::Stopwatch => 2.0,
                    });
                }
            }
        }

        if let Some(preset_str) = v.get("preset").and_then(|x| x.as_str()) {
            let key = preset_str.trim().to_ascii_lowercase();
            if key == "none" || key == "off" {
                if self.focus_sounds.is_playing() {
                    self.focus_sounds.stop();
                }
            } else if let Some(kind) = FocusSoundKind::ALL
                .iter()
                .copied()
                .find(|k| k.id().eq_ignore_ascii_case(&key) || k.label().eq_ignore_ascii_case(&key))
            {
                self.config.focus_sound_preset = kind;
                self.config.focus_custom_audio_enabled = false;
                self.focus_sounds.set_preset(kind);
                let _ = crate::config::save_config(&self.config);
            }
        }

        let mins_opt = v
            .get("duration_mins")
            .or_else(|| v.get("minutes"))
            .and_then(|x| x.as_u64());
        if let Some(mins) = mins_opt {
            let secs = (mins as u32).clamp(1, 180) * 60;
            match self.focus_timer_mode {
                FocusTimerMode::Pomodoro => {
                    self.focus_is_break = false;
                    self.focus_timer_total_secs = secs;
                    self.focus_timer_rem_secs = secs as f32;
                }
                FocusTimerMode::Timer => {
                    self.quick_timer_total_secs = secs;
                    self.quick_timer_rem_secs = secs as f32;
                }
                FocusTimerMode::Stopwatch => {}
            }
        } else if let Some(secs_raw) = v.get("duration_secs").and_then(|x| x.as_u64()) {
            let secs = (secs_raw as u32).clamp(1, 180 * 60);
            match self.focus_timer_mode {
                FocusTimerMode::Pomodoro => {
                    self.focus_is_break = false;
                    self.focus_timer_total_secs = secs;
                    self.focus_timer_rem_secs = secs as f32;
                }
                FocusTimerMode::Timer => {
                    self.quick_timer_total_secs = secs;
                    self.quick_timer_rem_secs = secs as f32;
                }
                FocusTimerMode::Stopwatch => {}
            }
        }

        let action = v
            .get("action")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();

        if let Some(vol) = v.get("master_volume_pct").and_then(|x| x.as_u64()).map(|vp| ((vp.min(100)) as f32) / 100.0)
            .or_else(|| if action == "master_volume" { v.get("volume").and_then(parse_vol_unit) } else { None })
        {
            self.config.focus_sound_volume = vol;
            self.focus_sounds.set_volume(vol);
        }

        match action.as_str() {
            "start" | "resume" => {
                match self.focus_timer_mode {
                    FocusTimerMode::Pomodoro => {
                        if self.focus_timer_rem_secs <= 0.5 {
                            self.focus_timer_rem_secs = self.focus_timer_total_secs.max(1) as f32;
                        }
                        self.focus_timer_running = true;
                        self.focus_side_paused = false;
                    }
                    FocusTimerMode::Timer => {
                        if self.quick_timer_rem_secs <= 0.5 {
                            self.quick_timer_rem_secs = self.quick_timer_total_secs.max(1) as f32;
                        }
                        self.quick_timer_running = true;
                        self.quick_timer_side_paused = false;
                    }
                    FocusTimerMode::Stopwatch => {
                        self.stopwatch_running = true;
                        self.stopwatch_side_paused = false;
                    }
                }
                if !self.focus_sounds.is_playing()
                    && !matches!(v.get("preset").and_then(|x| x.as_str()), Some("none" | "off"))
                {
                    let _ = self.focus_sounds.start();
                }
            }
            "pause" => match self.focus_timer_mode {
                FocusTimerMode::Pomodoro => {
                    self.focus_timer_running = false;
                    self.focus_side_paused = true;
                }
                FocusTimerMode::Timer => {
                    self.quick_timer_running = false;
                    self.quick_timer_side_paused = true;
                }
                FocusTimerMode::Stopwatch => {
                    self.stopwatch_running = false;
                    self.stopwatch_side_paused = true;
                }
            },
            "toggle" | "toggle_timer" => match self.focus_timer_mode {
                FocusTimerMode::Pomodoro => {
                    if !self.focus_timer_running && self.focus_timer_rem_secs <= 0.5 {
                        self.focus_timer_rem_secs = self.focus_timer_total_secs.max(1) as f32;
                    }
                    self.focus_timer_running = !self.focus_timer_running;
                    self.focus_side_paused = !self.focus_timer_running;
                }
                FocusTimerMode::Timer => {
                    if !self.quick_timer_running && self.quick_timer_rem_secs <= 0.5 {
                        self.quick_timer_rem_secs = self.quick_timer_total_secs.max(1) as f32;
                    }
                    self.quick_timer_running = !self.quick_timer_running;
                    self.quick_timer_side_paused = !self.quick_timer_running;
                }
                FocusTimerMode::Stopwatch => {
                    self.stopwatch_running = !self.stopwatch_running;
                    self.stopwatch_side_paused = !self.stopwatch_running;
                }
            },
            "stop" | "reset" | "reset_timer" => {
                match self.focus_timer_mode {
                    FocusTimerMode::Pomodoro => {
                        self.focus_is_break = false;
                        self.focus_timer_running = false;
                        self.focus_side_paused = false;
                        self.focus_timer_rem_secs = self.focus_timer_total_secs.max(1) as f32;
                    }
                    FocusTimerMode::Timer => {
                        self.quick_timer_running = false;
                        self.quick_timer_side_paused = false;
                        self.quick_timer_rem_secs = self.quick_timer_total_secs.max(1) as f32;
                    }
                    FocusTimerMode::Stopwatch => {
                        self.stopwatch_running = false;
                        self.stopwatch_side_paused = false;
                        self.stopwatch_elapsed_secs = 0.0;
                        self.stopwatch_laps.clear();
                    }
                }
                if action == "stop" && self.focus_sounds.is_playing() {
                    self.focus_sounds.stop();
                }
                if action == "stop" && self.deep_focus_active {
                    self.deep_focus_active = false;
                }
            }
            "sound_toggle" | "toggle_play" => {
                self.focus_sounds.toggle();
            }
            "preset" => {
                if !self.focus_sounds.is_playing()
                    && !matches!(v.get("preset").and_then(|x| x.as_str()), Some("none" | "off"))
                {
                    let _ = self.focus_sounds.start();
                }
            }
            "deep_focus" | "set_deep_focus" | "toggle_dnd" => {
                let enable = v
                    .get("deep_focus")
                    .or_else(|| v.get("enabled"))
                    .and_then(|x| x.as_bool())
                    .unwrap_or(!self.deep_focus_active);
                self.set_deep_focus(enable);
            }
            "channel_toggle" | "toggle_sound" => {
                if let Some(cid) = v
                    .get("channel_id")
                    .or_else(|| v.get("sound_id"))
                    .and_then(|x| x.as_str())
                {
                    if let Some(kind) = FocusSoundKind::ALL
                        .iter()
                        .copied()
                        .find(|k| k.id().eq_ignore_ascii_case(cid))
                    {
                        let idx = kind.index();
                        let next = v
                            .get("active")
                            .and_then(|x| x.as_bool())
                            .unwrap_or(!self.config.focus_mixer_active[idx]);
                        self.config.focus_mixer_active[idx] = next;
                        self.config.focus_custom_audio_enabled = false;
                        self.sync_focus_sound_mix();
                        if next && !self.focus_sounds.is_playing() {
                            let _ = self.focus_sounds.start();
                        }
                    }
                }
            }
            "channel_volume" | "set_sound_volume" => {
                let cid_opt = v
                    .get("channel_id")
                    .or_else(|| v.get("sound_id"))
                    .and_then(|x| x.as_str());
                let vol_opt = v
                    .get("volume_pct")
                    .and_then(|x| x.as_u64())
                    .map(|vp| ((vp.min(100)) as f32) / 100.0)
                    .or_else(|| v.get("volume").and_then(parse_vol_unit));
                if let (Some(cid), Some(vol)) = (cid_opt, vol_opt) {
                    if let Some(kind) = FocusSoundKind::ALL
                        .iter()
                        .copied()
                        .find(|k| k.id().eq_ignore_ascii_case(cid))
                    {
                        self.config.focus_mixer_volumes[kind.index()] = vol;
                        self.sync_focus_sound_mix();
                    }
                }
            }
            "apply_mix" => {
                if let Some(name) = v
                    .get("mix_name")
                    .or_else(|| v.get("name"))
                    .and_then(|x| x.as_str())
                {
                    if let Some(m) = self
                        .config
                        .focus_custom_mixes
                        .iter()
                        .find(|m| m.name.eq_ignore_ascii_case(name))
                        .cloned()
                    {
                        self.config.focus_mixer_active = m.active;
                        self.config.focus_mixer_volumes = m.volumes;
                        self.config.focus_custom_audio_enabled = false;
                        self.sync_focus_sound_mix();
                        if m.active.iter().any(|&b| b) && !self.focus_sounds.is_playing() {
                            let _ = self.focus_sounds.start();
                        }
                    }
                }
            }
            "sync_state" => {
                if let Some(df) = v.get("deep_focus").and_then(|x| x.as_bool()) {
                    if df != self.deep_focus_active {
                        self.set_deep_focus(df);
                    }
                }
                if let Some(ib) = v.get("is_break").and_then(|x| x.as_bool()) {
                    if self.focus_timer_mode == FocusTimerMode::Pomodoro {
                        self.focus_is_break = ib;
                    }
                }
                if let Some(ts) = v.get("total_secs").and_then(|x| x.as_u64()) {
                    let secs = (ts as u32).clamp(1, 180 * 60);
                    match self.focus_timer_mode {
                        FocusTimerMode::Pomodoro => self.focus_timer_total_secs = secs,
                        FocusTimerMode::Timer => self.quick_timer_total_secs = secs,
                        FocusTimerMode::Stopwatch => {}
                    }
                }
                if let Some(rs) = v.get("remaining_secs").and_then(|x| x.as_u64()) {
                    let secs = (rs as f32).clamp(0.0, (180 * 60) as f32);
                    match self.focus_timer_mode {
                        FocusTimerMode::Pomodoro => self.focus_timer_rem_secs = secs,
                        FocusTimerMode::Timer => self.quick_timer_rem_secs = secs,
                        FocusTimerMode::Stopwatch => self.stopwatch_elapsed_secs = secs,
                    }
                }
                if let Some(tr) = v.get("timer_running").and_then(|x| x.as_bool()) {
                    let paused_flag = v.get("paused").and_then(|x| x.as_bool()).unwrap_or(!tr);
                    match self.focus_timer_mode {
                        FocusTimerMode::Pomodoro => {
                            self.focus_timer_running = tr;
                            self.focus_side_paused = !tr && paused_flag;
                        }
                        FocusTimerMode::Timer => {
                            self.quick_timer_running = tr;
                            self.quick_timer_side_paused = !tr && paused_flag;
                        }
                        FocusTimerMode::Stopwatch => {
                            self.stopwatch_running = tr;
                            self.stopwatch_side_paused = !tr && paused_flag;
                        }
                    }
                } else if let Some(p) = v.get("paused").and_then(|x| x.as_bool()) {
                    match self.focus_timer_mode {
                        FocusTimerMode::Pomodoro => {
                            self.focus_timer_running = !p;
                            self.focus_side_paused = p;
                        }
                        FocusTimerMode::Timer => {
                            self.quick_timer_running = !p;
                            self.quick_timer_side_paused = p;
                        }
                        FocusTimerMode::Stopwatch => {
                            self.stopwatch_running = !p;
                            self.stopwatch_side_paused = p;
                        }
                    }
                }
                if let Some(pl) = v.get("playing").and_then(|x| x.as_bool()) {
                    if pl && !self.focus_sounds.is_playing() {
                        let _ = self.focus_sounds.start();
                    } else if !pl && self.focus_sounds.is_playing() {
                        self.focus_sounds.stop();
                    }
                }
            }
            "set_minutes" | "master_volume" | "set_mode" | "sync" | "" => {}
            _ => {
                if let Some(df) = v.get("deep_focus").and_then(|x| x.as_bool()) {
                    if df != self.deep_focus_active {
                        self.set_deep_focus(df);
                    }
                }
            }
        }
        self.suppress_focus_push = false;
        self.sync_remote_pc_status();
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn set_deep_focus(&mut self, enable: bool) {
        self.deep_focus_active = enable;
        if enable {
            self.focus_is_break = false;
            if self.focus_timer_rem_secs <= 0.5 {
                self.focus_timer_rem_secs = self.focus_timer_total_secs.max(1) as f32;
            }
            self.focus_timer_running = true;
            if !self.focus_sounds.is_playing() {
                let _ = self.focus_sounds.start();
            }
            self.active_notification = None;
            self.phone_notif_banner = None;
            self.set_status("Deep Focus ON — Sounds active & popups silenced");
        } else {
            if self.focus_sounds.is_playing() {
                self.focus_sounds.stop();
            }
            self.focus_timer_running = false;
            self.set_status("Deep Focus ended");
        }
        self.sync_remote_pc_status();
        self.push_focus_to_phone(if self.config.focus_deep_sync_dnd {
            Some(enable)
        } else {
            None
        });
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn start_instant_translate(&mut self, hwnd: windows::Win32::Foundation::HWND, text: String) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.set_status("Copy or highlight text to translate (AR <-> EN)");
            return;
        }
        let (dir, _, _, _) = crate::widgets::gemini::detect_ar_en_direction(trimmed);
        let preview: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
        self.translation_pill.visible = true;
        self.translation_pill.loading = true;
        self.translation_pill.direction = dir.to_string();
        self.translation_pill.source_preview = preview;
        self.translation_pill.translated = String::from("Translating…");
        self.translation_pill.error = None;
        self.translation_pill.expires_ms = get_tick_ms() + 18_000;
        self.translation_pill.pill_t.set_target(1.0);
        spawn_instant_translate(hwnd, trimmed.to_string(), self.api_key.clone());
        self.dirty = true;
    }

    pub fn apply_translation_result(&mut self, res: TranslateResult) {
        self.translation_pill.visible = true;
        self.translation_pill.loading = false;
        self.translation_pill.direction = res.direction;
        self.translation_pill.source_preview = res
            .source
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(58)
            .collect();
        self.translation_pill.error = res.error.clone();
        self.translation_pill.translated = if let Some(err) = res.error {
            err
        } else {
            res.translated
        };
        self.translation_pill.expires_ms = get_tick_ms() + 16_000;
        self.translation_pill.pill_t.set_target(1.0);
        self.dirty = true;
    }

    pub fn is_floating_lyrics_pill(&self, now_tick: u64) -> bool {
        self.lifecycle == NotchLifecycle::Collapsed
            && self.config.lyrics_mode
            && self.media.has_session
            && self.media.is_playing
            && !self.is_hud_active(now_tick)
            && !self.has_prayer_reminder(now_tick)
            && !self.has_active_notification(now_tick)
            && !self.drag_hover
    }

    pub fn current_lyric_line(&self) -> Option<&str> {
        if self.current_lyrics.state != LyricsState::Synced || self.current_lyrics.lines.is_empty() {
            return None;
        }
        let pos_ms = self.media.live_position_ms();
        let idx = active_line_index(&self.current_lyrics.lines, pos_ms)?;
        Some(&self.current_lyrics.lines[idx].text)
    }

    pub fn maybe_fetch_lyrics(&mut self, hwnd_raw: usize) {
        if !self.media.has_session || self.media.title.trim().is_empty() {
            if self.current_lyrics.state != LyricsState::Idle {
                self.current_lyrics = TrackLyrics::default();
                self.lyrics_manual_offset = 0.0;
                self.lyrics_scroll.snap(0.0);
                self.dirty = true;
            }
            return;
        }
        let key = make_track_key(&self.media.title, &self.media.artist);
        if self.current_lyrics.key != key && self.current_lyrics.state != LyricsState::Idle {
            // Clear stale previous-song lyrics immediately on track skip even while collapsed
            self.current_lyrics = TrackLyrics::default();
            self.lyrics_manual_offset = 0.0;
            self.lyrics_scroll.snap(0.0);
            self.dirty = true;
        }
        if !self.config.lyrics_mode
            && !(self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Music)
        {
            return;
        }

        if let Some(cached) = self.lyrics_cache.get(&key) {
            if self.current_lyrics.key != cached.key || self.current_lyrics.state != cached.state {
                self.current_lyrics = cached.clone();
                self.lyrics_manual_offset = 0.0;
                self.lyrics_scroll.snap(0.0);
                self.dirty = true;
            }
            return;
        }
        if self.lyrics_cache.in_flight_key.as_deref() == Some(key.as_str()) {
            return;
        }

        self.lyrics_cache.in_flight_key = Some(key.clone());
        self.current_lyrics = TrackLyrics {
            key: key.clone(),
            state: LyricsState::Loading,
            ..Default::default()
        };
        spawn_lyrics_fetch(
            hwnd_raw,
            self.lyrics_mailbox.clone(),
            key,
            self.media.title.clone(),
            self.media.artist.clone(),
            self.media.album.clone(),
            self.media.duration_ms,
        );
    }

    pub fn trim_memory_caches(&mut self) {
        let cur_key = self.current_lyrics.key.clone();
        self.lyrics_cache.retain_only(&cur_key);
        if self.phone_gallery_items.len() > 24 && self.active_page != CarouselPage::Shelf {
            for item in &mut self.phone_gallery_items {
                item.thumb_bytes.clear();
                item.thumb_bytes.shrink_to_fit();
            }
        }
        if self.ai_last_sent_attachments.len() > 2 {
            self.ai_last_sent_attachments.clear();
        }
        self.ai_last_sent_audio = None;
        self.pdf_preview.clear();
    }

    pub fn update_ambient_from_rgb(&mut self, rgb: Option<(u8, u8, u8)>) {
        if let Some((r, g, b)) = rgb {
            self.ambient_r.set_target(r as f32);
            self.ambient_g.set_target(g as f32);
            self.ambient_b.set_target(b as f32);
            let is_eyes_isolated = self.lifecycle == NotchLifecycle::EyesPeek
                || (self.lifecycle == NotchLifecycle::Hidden && self.eyes_peek_isolated);
            let overlay_active = is_eyes_isolated
                || self.webcam_overlay_open
                || self.notif_inbox_open
                || self.onboarding_active
                || self.lightbox_target.is_some();
            let base_alpha = if self.media.is_playing { 1.0 } else { 0.45 };
            self.ambient_alpha.set_target(
                crate::render::ui::effective_media_ambient_glow(
                    self.lifecycle,
                    self.active_page,
                    self.config.media_ambient_glow,
                    self.config.ambient_glow_strength,
                    self.media.has_session,
                    base_alpha,
                    overlay_active,
                ),
            );
        } else {
            self.ambient_alpha.set_target(0.0);
        }
    }

    pub fn update_liquid_palette(&mut self, pal: Option<[(u8, u8, u8); 4]>) {
        if let Some(p) = pal {
            for i in 0..4 {
                self.liquid_target_rgb[i] = [p[i].0 as f32, p[i].1 as f32, p[i].2 as f32];
            }
        } else {
            let r = self.ambient_r.target.clamp(40.0, 255.0);
            let g = self.ambient_g.target.clamp(40.0, 255.0);
            let b = self.ambient_b.target.clamp(40.0, 255.0);
            self.liquid_target_rgb = [
                [r, g, b],
                [(r * 0.72 + 48.0).min(255.0), (g * 0.85).min(255.0), (b * 1.15).min(255.0)],
                [(r * 1.12).min(255.0), (g * 0.68 + 32.0).min(255.0), (b * 0.92).min(255.0)],
                [(r * 0.65 + 24.0).min(255.0), (g * 1.05).min(255.0), (b * 0.88 + 34.0).min(255.0)],
            ];
        }
    }

    pub fn apply_motion_preset(&mut self) {
        let speed = self.config.spring_speed_scale.clamp(0.5, 2.0);
        let (stiff_mul, damp_mul) = match self.config.motion_preset {
            MotionPreset::FluidIos => (1.0 * speed, 1.0 * speed.sqrt()),
            MotionPreset::Snappy => (1.75 * speed, 1.42 * speed.sqrt()),
            MotionPreset::Silky => (0.68 * speed, 0.80 * speed.sqrt()),
            MotionPreset::ReducedMotion => (6.0, 3.2),
        };
        let tune = |s: &mut Spring, base_k: f32, base_d: f32| {
            s.stiffness = base_k * stiff_mul;
            s.damping = base_d * damp_mul;
        };
        tune(&mut self.pill_w, 300.0, 29.0);
        tune(&mut self.pill_h, 300.0, 29.0);
        tune(&mut self.expand_t, 295.0, 28.5);
        tune(&mut self.visibility_t, 250.0, 25.5);
        tune(&mut self.page_pos, 340.0, 36.8);
        tune(&mut self.lyrics_morph_t, 270.0, 26.5);
        tune(&mut self.ear_r, 300.0, 29.0);
        tune(&mut self.bottom_r, 300.0, 29.0);
        tune(&mut self.hover_t, 360.0, 29.5);
        tune(&mut self.droplet_stretch, 320.0, 23.0);
        tune(&mut self.droplet_y_scale, 320.0, 18.0);
        tune(&mut self.dock_t, 180.0, 22.0);
        tune(&mut self.dock_capsule_x, 380.0, 32.0);
        tune(&mut self.dock_pill_w, 380.0, 32.0);
        tune(&mut self.vol_popover_t, 360.0, 26.0);
        tune(&mut self.art_scale, 270.0, 24.0);
        tune(&mut self.split_gap_t, 260.0, 19.0);
        tune(&mut self.hover_edge_pull_x, 210.0, 18.8);
        tune(&mut self.hover_edge_pull_y, 210.0, 18.8);
        tune(&mut self.edge_bulge_x, 484.0, 24.2);
        tune(&mut self.edge_bulge_y, 484.0, 24.2);
        tune(&mut self.edge_ripple_amp, 144.0, 11.5);
        tune(&mut self.expand_origin_x, 285.0, 26.8);
        tune(&mut self.expand_origin_y, 285.0, 26.8);
        tune(&mut self.expand_bias_x, 225.0, 21.6);
        tune(&mut self.expand_lead_pull, 324.0, 22.3);
        tune(&mut self.expand_trail_pull, 156.25, 18.5);
        tune(&mut self.touch_ripple_t, 250.0, 27.2);
        tune(&mut self.model_menu_t, 380.0, 29.8);
        tune(&mut self.completion_pulse_t, 196.0, 20.0);
        tune(&mut self.play_pause_t, 440.0, 32.0);
        tune(&mut self.media_prev_kick, 520.0, 24.0);
        tune(&mut self.media_next_kick, 520.0, 24.0);
        tune(&mut self.history_menu_t, 380.0, 29.8);
        tune(&mut self.content_sharpness_t, 560.0, 41.8);
        tune(&mut self.art_crossfade_t, 132.0, 20.6);
        tune(&mut self.edge_glow_t, 169.0, 21.3);
        tune(&mut self.mascot_eyes.sleep_t, 95.0, 18.0);
        tune(&mut self.mascot_eyes.gaze_x, 185.0, 21.0);
        tune(&mut self.mascot_eyes.gaze_y, 185.0, 21.0);
        tune(&mut self.mascot_eyes.wake_perk_t, 240.0, 18.0);
        tune(&mut self.seg_shelf_t, 380.0, 31.5);
        tune(&mut self.seg_shelf_filter_t, 440.0, 34.0);
        tune(&mut self.seg_phone_filter_t, 440.0, 34.0);
        tune(&mut self.seg_mirror_t, 440.0, 34.0);
        tune(&mut self.seg_rec_target_t, 440.0, 34.0);
        tune(&mut self.seg_rec_format_t, 440.0, 34.0);
        tune(&mut self.seg_ai_mode_t, 440.0, 34.0);
        tune(&mut self.seg_focus_mode_t, 440.0, 34.0);
        tune(&mut self.seg_focus_tab_t, 440.0, 34.0);
        tune(&mut self.focus_sub_trans_t, 420.0, 35.0);
        tune(&mut self.shelf_filter_trans_t, 420.0, 35.0);
        tune(&mut self.lightbox_t, 340.0, 26.0);
        tune(&mut self.mascot_eyes.happy_squint_t, 170.0, 20.0);
    }

    pub fn refresh_ai_code_snippets(&mut self) {
        self.ai_code_snippets.clear();
        for turn in &self.ai_history {
            if let Some(Ok(resp)) = &turn.response {
                for b in parse_markdown_blocks(resp) {
                    if let MdBlock::Code { code, .. } = b {
                        self.ai_code_snippets.push(code);
                    }
                }
            }
        }
    }

    pub fn sync_saved_chat_history(&mut self) {
        if self.ai_history.is_empty() {
            return;
        }
        let turns: Vec<AiTurn> = self.ai_history.iter().cloned().collect();
        let title = make_chat_title(&turns);
        let ts = unsafe {
            let st = windows::Win32::System::SystemInformation::GetLocalTime();
            let h12 = match st.wHour % 12 {
                0 => 12,
                h => h,
            };
            let ampm = if st.wHour >= 12 { "PM" } else { "AM" };
            format!("{:02}:{:02} {}", h12, st.wMinute, ampm)
        };
        let chat = SavedAiChat {
            id: self.ai_current_chat_id,
            title,
            timestamp_label: ts,
            turns,
        };
        self.ai_saved_chats.retain(|c| c.id != chat.id);
        self.ai_saved_chats.insert(0, chat);
        self.ai_saved_chats.truncate(10);
        save_saved_ai_chats(&self.ai_saved_chats);
    }
}
