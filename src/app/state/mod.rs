use super::*;

mod init;
mod methods;
mod ui_actions;
pub use methods::compute_pixel_shift_offset;
pub use ui_actions::*;


/// Logical DIP canvas size — fits max 1.50x scale across all dynamic per-page sizes
/// while SetWindowRgn tightly hugs only the visible notch bounds.
pub const CANVAS_LOGICAL_W: f32 = 1120.0;
pub const CANVAS_LOGICAL_H: f32 = 540.0;

/// Advances the 3-step first-run onboarding wizard (`0 -> 1 -> 2 -> finish`),
/// returning `(next_step, finished)`.
#[must_use]
pub const fn advance_onboarding_step(step: u8) -> (u8, bool) {
    if step < 2 {
        (step + 1, false)
    } else {
        (2, true)
    }
}

/// Retreats the 3-step first-run onboarding wizard back by one step (`2 -> 1 -> 0`).
#[must_use]
pub const fn retreat_onboarding_step(step: u8) -> u8 {
    step.saturating_sub(1)
}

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
    Calendar = 8,
}

impl CarouselPage {
    #[allow(dead_code)]
    pub const ALL: [CarouselPage; 9] = [
        CarouselPage::Music,
        CarouselPage::Shelf,
        CarouselPage::Ai,
        CarouselPage::Prayer,
        CarouselPage::Focus,
        CarouselPage::Record,
        CarouselPage::Mirror,
        CarouselPage::Widgets,
        CarouselPage::Calendar,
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
            PageId::Calendar => CarouselPage::Calendar,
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
            CarouselPage::Calendar => PageId::Calendar,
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
    PrayerCountdown,
    CalendarUpcoming,
    WidgetDockHover,
    FocusDistractionNudge,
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
    pub full_error: Option<String>,
    pub retry_paths: Option<Vec<PathBuf>>,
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
    CalendarTitle,
    CalendarDate,
    CalendarStart,
    CalendarEnd,
    CalendarNotes,
    CommandPalette,
    QrCustomInput,
    QrWifiSsid,
    QrWifiPass,
}

impl FocusedField {
    #[inline]
    pub fn is_calendar_form(self) -> bool {
        matches!(
            self,
            Self::CalendarTitle
                | Self::CalendarDate
                | Self::CalendarStart
                | Self::CalendarEnd
                | Self::CalendarNotes
        )
    }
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
    ResourceSpike,
    OtpDetected,
    BatteryHealth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfCtxTarget {
    File(usize),
    PhoneFile(usize),
    Clip(u64),
    BatchSelected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfCtxAction {
    ImageOcr,
    ImageCompress,
    ImageOpenTransform,
    FileQuickLook,
    FileOpenTransform,
    FileCopyPath,
    FileReveal,
    LinkOpenUrl,
    LinkCopyCleanUrl,
    ClipRestore,
    ClipQuickLook,
    ShowQr,
    BatchZip,
    BatchMergePdf,
    BatchCopyPaths,
    BatchRemove,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShelfCtxMenu {
    pub target: ShelfCtxTarget,
    pub x: f32,
    pub y: f32,
    pub is_image: bool,
    pub is_transformable: bool,
    pub is_link: bool,
    pub is_clip: bool,
    pub is_batch: bool,
    pub can_merge_pdf: bool,
    pub url: Option<String>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OledScrollId {
    AiChat,
    AiModelDropdown,
    NotifInbox,
    ShelfList,
    AppMixer,
    LightboxText,
    Widgets,
    CalendarAgenda,
}

impl OledScrollId {
    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::AiChat => 0,
            Self::AiModelDropdown => 1,
            Self::NotifInbox => 2,
            Self::ShelfList => 3,
            Self::AppMixer => 4,
            Self::LightboxText => 5,
            Self::Widgets => 6,
            Self::CalendarAgenda => 7,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetResizeAxis {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WidgetResizeState {
    pub id: crate::config::WidgetId,
    pub axis: WidgetResizeAxis,
    pub start_x: f32,
    pub start_y: f32,
    pub cur_x: f32,
    pub cur_y: f32,
    pub orig_col: usize,
    pub orig_row: usize,
    pub orig_span: crate::config::WidgetSpan,
    pub preview_col: usize,
    pub preview_row: usize,
    pub preview_span: crate::config::WidgetSpan,
    pub orig_order: [crate::config::WidgetId; crate::config::WidgetId::ALL.len()],
    pub orig_rect_dip: (f32, f32, f32, f32),
    pub changed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WidgetDragState {
    pub id: crate::config::WidgetId,
    pub start_x: f32,
    pub start_y: f32,
    pub cur_x: f32,
    pub cur_y: f32,
    pub last_swap_pos: (f32, f32),
    pub dragging: bool,
    pub reordered: bool,
    pub hover_slot_idx: Option<usize>,
    pub outside_notch: bool,
    pub over_tray: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrayWidgetDragState {
    pub id: crate::config::WidgetId,
    pub start_x: f32,
    pub start_y: f32,
    pub cur_x: f32,
    pub cur_y: f32,
    pub dragging: bool,
    pub over_grid: bool,
    pub hover_target_id: Option<crate::config::WidgetId>,
}

#[derive(Debug, Clone)]
pub struct WidgetCardAnim {
    pub x: Spring,
    pub y: Spring,
    pub w: Spring,
    pub h: Spring,
    pub pop_t: Spring,
    pub initialized: bool,
}

impl WidgetCardAnim {
    pub fn new_at(x: f32, y: f32, w: f32, h: f32, pop_start: f32) -> Self {
        let mut pop_t = Spring::from_freq_damping(pop_start, 26.0, 0.86);
        pop_t.set_target(1.0);
        Self {
            x: Spring::from_freq_damping(x, 26.0, 0.86),
            y: Spring::from_freq_damping(y, 26.0, 0.86),
            w: Spring::from_freq_damping(w, 26.0, 0.86),
            h: Spring::from_freq_damping(h, 26.0, 0.86),
            pop_t,
            initialized: true,
        }
    }

    pub fn tune(&mut self, omega: f32, zeta: f32) {
        self.x.tune_freq_damping(omega, zeta);
        self.y.tune_freq_damping(omega, zeta);
        self.w.tune_freq_damping(omega, zeta);
        self.h.tune_freq_damping(omega, zeta);
        self.pop_t.tune_freq_damping(omega, zeta.max(0.88));
    }

    pub fn set_target(&mut self, x: f32, y: f32, w: f32, h: f32, instant: bool) {
        if !self.initialized || instant {
            self.x.snap(x);
            self.y.snap(y);
            self.w.snap(w);
            self.h.snap(h);
            self.pop_t.snap(1.0);
            self.initialized = true;
        } else {
            self.x.set_target(x);
            self.y.set_target(y);
            self.w.set_target(w);
            self.h.set_target(h);
            self.pop_t.set_target(1.0);
        }
    }

    pub fn snap_to_targets(&mut self) -> bool {
        let mut snapped = false;
        for sp in [
            &mut self.x,
            &mut self.y,
            &mut self.w,
            &mut self.h,
            &mut self.pop_t,
        ] {
            if !sp.is_settled() || (sp.value - sp.target).abs() > 1e-5 || sp.velocity != 0.0 {
                sp.snap(sp.target);
                snapped = true;
            }
        }
        snapped
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut moved = false;
        moved |= self.x.step(dt);
        moved |= self.y.step(dt);
        moved |= self.w.step(dt);
        moved |= self.h.step(dt);
        moved |= self.pop_t.step(dt);
        moved
    }

    pub fn is_settled(&self) -> bool {
        self.x.is_settled()
            && self.y.is_settled()
            && self.w.is_settled()
            && self.h.is_settled()
            && self.pop_t.is_settled()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ScrollbarTrack {
    pub id: OledScrollId,
    pub track_x: f32,
    pub track_y: f32,
    pub track_w: f32,
    pub track_h: f32,
    pub scroll: f32,
    pub max_scroll: f32,
    pub view_h: f32,
}

impl ScrollbarTrack {
    /// Returns `(thumb_y, thumb_h, travel)` in logical Notch DIP coordinates.
    pub fn thumb_metrics(&self) -> (f32, f32, f32) {
        let content_h = (self.view_h + self.max_scroll).max(self.view_h).max(1.0);
        let ratio = (self.view_h / content_h).clamp(0.12, 1.0);
        let min_thumb = self.track_h.min(20.0);
        let thumb_h = (self.track_h * ratio).clamp(min_thumb, self.track_h);
        let travel = (self.track_h - thumb_h).max(0.0);
        let frac = if self.max_scroll > 0.5 {
            (self.scroll / self.max_scroll).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (self.track_y + travel * frac, thumb_h, travel)
    }

    /// Expanded hit-strip check (`>= 14px` wide) for easy pointer hover and grab.
    pub fn hit_contains(&self, lx: f32, ly: f32) -> bool {
        let hit_w = self.track_w.max(14.0);
        let cx = self.track_x + self.track_w * 0.5;
        lx >= cx - hit_w * 0.5
            && lx <= cx + hit_w * 0.5
            && ly >= self.track_y - 4.0
            && ly <= self.track_y + self.track_h + 4.0
    }

    /// Computes new scroll offset when dragging from `ly` with thumb grab offset `grab_y`.
    pub fn scroll_for_drag_y(&self, ly: f32, grab_y: f32) -> f32 {
        let (_, _, travel) = self.thumb_metrics();
        if travel <= 0.5 || self.max_scroll <= 0.5 {
            return 0.0;
        }
        let thumb_top = (ly - grab_y - self.track_y).clamp(0.0, travel);
        (thumb_top / travel).clamp(0.0, 1.0) * self.max_scroll
    }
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
    pub resource_spike_alert: Option<ResourceSpikeAlert>,
    pub notch_top_y_dip: f32,
    pub pixel_shift_offset: (f32, f32),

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
    pub prev_page: Option<CarouselPage>,
    pub page_transition_t: Spring,
    pub page_transition_dir: f32,
    pub page_transition_distance: usize,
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
    pub side_split: SideIslandState,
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
    pub dock_icon_kicks: [Spring; 9],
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
    pub closed_since_ms: Option<u64>,
    pub idle_trimmed_for_close: bool,

    // Wave 10A.2 State
    pub media_newly_started_for_pill: bool,
    pub single_line_select_all: bool,
    pub single_line_undo: Option<(FocusedField, String)>,
    pub ai_models_manual_refresh: bool,
    pub last_phone_drop_paths: Vec<PathBuf>,
    pub last_error_notif_id: Option<u64>,
    pub phone_send_anim_t: Spring,
    pub hovered_scrollbar: Option<OledScrollId>,
    pub dragging_scrollbar: Option<(OledScrollId, f32)>,
    pub scrollbar_tracks: Vec<ScrollbarTrack>,
    pub scrollbar_anims: [f32; 8],
    pub scrollbar_last_active_ms: [u64; 8],
    pub scrollbar_vis_alpha: [f32; 8],

    // Wave 11.1 State
    pub display_off: bool,
    pub on_dc_battery: bool,
    pub battery_80_alerted: bool,
    pub battery_20_alerted: bool,
    pub battery_health_msg: String,
    pub last_media_skip_ms: u64,
    pub media_unavailable: bool,
    pub otp_pending_code: Option<String>,
    pub otp_detected_at_ms: u64,
    pub otp_copied_flash_until_ms: u64,
    pub shelf_ctx_menu: Option<ShelfCtxMenu>,
    pub shelf_ctx_menu_t: Spring,

    // Wave 11.2 Snap-Grid & Floating Widgets State
    pub bt_battery_devices: Vec<crate::widgets::hud_monitors::BtDeviceBattery>,
    pub windows_power_plan: crate::widgets::audio_power::WindowsPowerPlan,
    pub dev_agent_status: crate::widgets::process_monitor::DevAgentStatusSnapshot,
    pub app_session_start_ms: u64,
    pub widget_slot_bounds_dip: Vec<(crate::config::WidgetId, f32, f32, f32, f32)>,
    pub widget_target_slot_bounds_dip: Vec<(crate::config::WidgetId, f32, f32, f32, f32)>,
    pub widget_slot_grid_coords: Vec<(crate::config::WidgetId, usize, usize)>,
    pub widget_resize_handles_dip: Vec<(crate::config::WidgetId, WidgetResizeAxis, f32, f32, f32, f32)>,
    pub widgets_grid_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub widgets_header_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub widgets_grid_metrics: Option<(f32, f32, f32, f32, f32, usize)>,
    pub widget_drag: Option<WidgetDragState>,
    pub widget_resize: Option<WidgetResizeState>,
    pub widget_tray_t: Spring,
    pub widget_tray_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub widget_tray_card_bounds_dip: Vec<(crate::config::WidgetId, f32, f32, f32, f32)>,
    pub widget_tray_scroll: f32,
    pub widget_tray_max_scroll: f32,
    pub tray_drag: Option<TrayWidgetDragState>,
    pub hovered_widget_id: Option<crate::config::WidgetId>,
    pub widgets_scroll: f32,
    pub widgets_max_scroll: f32,
    pub widgets_scroll_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub widgets_customize_mode: bool,
    pub widgets_edit_t: Spring,
    pub widgets_float_mode: bool,
    pub widgets_float_mode_t: Spring,
    pub widget_card_anims: HashMap<crate::config::WidgetId, WidgetCardAnim>,
    pub widget_dock_hover: Option<crate::config::WidgetId>,
    pub widget_dock_hover_t: Spring,
    pub widget_dock_woke_notch: bool,
    pub widget_pop_in_id: Option<crate::config::WidgetId>,

    // Wave 12.3 Smart Marquee Trackers
    pub compact_marquee: crate::render::ui::MarqueeTracker,
    pub compact_sub_marquee: crate::render::ui::MarqueeTracker,
    pub expanded_media_marquee: crate::render::ui::MarqueeTracker,

    // Wave 11.3 Calendar Tab, Inline Event Form & Live Pill State
    pub calendar_store: crate::widgets::calendar::CalendarStore,
    pub calendar_synced_events: Vec<crate::widgets::calendar::CalendarEvent>,
    pub calendar_last_sync_epoch_secs: u64,
    pub calendar_last_sync_ms: u64,
    pub calendar_last_sync_err: Option<String>,
    pub calendar_sync_busy: bool,
    pub calendar_view_ym: (i32, u8),
    pub calendar_selected_ymd: (i32, u8, u8),
    pub calendar_agenda_scroll: f32,
    pub calendar_agenda_max_scroll: f32,
    pub calendar_agenda_scroll_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub calendar_form_open: bool,
    pub calendar_editing_id: Option<String>,
    pub calendar_form_title: String,
    pub calendar_form_date: String,
    pub calendar_form_start: String,
    pub calendar_form_end: String,
    pub calendar_form_notes: String,
    pub calendar_form_color: crate::widgets::calendar::CalendarColorTag,
    pub calendar_form_recurrence: crate::widgets::calendar::CalendarRecurrence,
    pub calendar_form_category: crate::widgets::calendar::CalendarCategory,
    pub calendar_form_reminder_mins: Option<u32>,
    pub calendar_form_error: Option<String>,

    // Wave 13.1 Startup Welcome Deduplication & Calendar Smooth Springs
    pub startup_welcome_shown: bool,
    pub last_daily_glance_trigger_ms: u64,
    pub calendar_editor_t: Spring,
    pub calendar_month_t: Spring,
    pub calendar_month_dir: f32,
    pub calendar_prev_ym: Option<(i32, u8)>,
    pub calendar_sel_col: Spring,
    pub calendar_sel_row: Spring,
    pub calendar_sel_vis: Spring,
    pub calendar_sel_initialized: bool,
    pub calendar_agenda_t: Spring,

    // Wave 14.1 Command Palette, Focus Distraction Guard & QR Generator
    pub cmd_palette_open: bool,
    pub cmd_palette_t: Spring,
    pub cmd_palette_query: String,
    pub cmd_palette_selected: usize,
    pub cmd_palette_scroll: f32,
    pub cmd_palette_results: Vec<crate::widgets::command_palette::PaletteResult>,
    pub focus_guard: crate::widgets::focus_guard::FocusDistractionGuard,
    pub last_focus_guard_poll_ms: u64,
    pub focus_nudge_t: Spring,
    pub focus_nudge_label: Option<String>,
    pub qr_generator_open: bool,
    pub qr_wifi_mode: bool,
    pub qr_custom_text: String,
    pub qr_wifi_ssid: String,
    pub qr_wifi_pass: String,
    pub pdf_merge_busy: bool,

    // Wave 14.2 Live Ticker, Battery Watts/BT Alerts, Calendar Recurrence, Top Processes, Clipboard Undo
    pub live_ticker: Option<crate::widgets::live_ticker::LiveTickerSnapshot>,
    pub live_ticker_last_poll_ms: u64,
    pub battery_details: crate::widgets::audio_power::BatteryPowerDetails,
    pub bt_low_battery_tracker: crate::widgets::hud_monitors::BtLowBatteryTracker,
    pub vitals_top_processes: Vec<crate::widgets::hud_monitors::TopProcessEntry>,
    pub vitals_proc_sort: crate::widgets::hud_monitors::ProcessSortMode,
    pub phone_clip_undo_prev: Option<String>,
    pub vinyl_angle_rad: f32,
}
