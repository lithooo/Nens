//! Core application state, 3-state auto-hide lifecycle, damped spring physics,
//! carousel navigation, ambient color transitions, and event-driven actions.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::config::{
    AiMode, AppConfig, ExpandedSizePreset, FocusCustomMix, FocusSoundKind, MascotExpression,
    MotionPreset, NotchShapeMode, PageId, RecFormat, RecFps, RecQuality, RecResolution, RecTarget,
};
use crate::logger;
use crate::render::markdown::{parse_markdown_blocks, MdBlock};
use crate::util::clipboard;
use crate::util::spring::{exp_lerp, Spring};
use crate::util::text_editor::MultilineEditor;
use crate::widgets::audio_capture::{RecordingVisualState, VoiceRecorder};
use crate::widgets::audio_power::{
    enumerate_app_audio_sessions, enumerate_audio_outputs, query_battery_state,
    set_default_audio_output, AppAudioSession, AudioEndpointMonitor, AudioOutputDevice,
    BatteryState, VolumeState,
};
use crate::widgets::audio_visualizer::AudioLoopbackVisualizer;
use crate::widgets::clipboard_history::{ClipboardHistory, ClipboardPayload, SmartClipKind};
use crate::widgets::dictation::{
    spawn_dictate_audio, DictationMailbox,
};
use crate::widgets::focus_sounds::FocusSoundEngine;
use crate::widgets::gemini::{
    load_saved_ai_chats, load_universal_file, make_chat_title, save_saved_ai_chats,
    spawn_fetch_models, spawn_gemini_request, spawn_instant_translate, AiMailbox, AiModelsMailbox,
    AiStreamMailbox, AiTurn, AudioAttachment, ImageAttachment, SavedAiChat, TranslateResult,
    UniversalAttachment,
};
use crate::widgets::gemini_live::{GeminiLiveSession, LiveUiSnapshot};
use crate::widgets::hud_monitors::{
    spawn_fetch_local_weather, DeviceEventInfo, LocalWeatherSnapshot, PrivacyState, SystemStats,
};
use crate::widgets::lyrics::{
    active_line_index, make_track_key, spawn_lyrics_fetch, LyricsCache, LyricsMailbox, LyricsState,
    TrackLyrics,
};
use crate::widgets::media::{MediaCommand, MediaController, MediaSnapshot};
use crate::widgets::media_preview::{classify_preview_path, MediaPreviewPlayer, PdfPreviewState, PreviewKind};
use crate::widgets::notifications::{send_quick_reply, NotchNotification, NotificationMonitor};
use crate::widgets::phone_drop::{
    detect_pc_name, encode_qr, extract_first_http_url, launch_bluetooth_send,
    open_url_in_default_browser, spawn_download_phone_photo,
    spawn_fetch_phone_gallery, spawn_open_url_on_phone, spawn_probe_phone_status,
    spawn_reply_phone_notification, spawn_request_continuity_camera, spawn_ring_phone,
    spawn_send_clipboard_image_to_phone, spawn_send_clipboard_text_to_phone,
    spawn_send_files_to_phone, spawn_sync_focus_dnd, PhoneConnectionRoute, PhoneContinuityMailbox,
    PhoneDropDaemon,
    PhoneDropMailbox, PhoneDropServer, PhoneGalleryItem, PhoneGalleryMailbox, PhonePairMailbox,
    PhonePhotoAction, PhonePhotoMailbox, PhoneProgressState, PhoneReplyMailbox,
    PhoneTransferProgress, ReceivedPhoneFile, RemoteClipboardItem, RemoteFocusMixPreset,
    RemoteFocusSnapshot, RemoteFocusSoundChannel, RemotePcStatusSnapshot, SharedRemotePcStatus,
};
use crate::widgets::update_checker::AvailableUpdate;
use crate::widgets::prayer::{PrayerKind, PrayerManager};
use crate::widgets::process_monitor::ProcessMonitorState;
use crate::widgets::screen_recorder::{RecordJobOptions, ScreenRecorder, ScreenRecorderState};
use crate::widgets::shelf::ShelfStore;
use crate::widgets::tts::{TtsEngine, TtsPlaybackState};
use crate::widgets::ui_sounds::{play_ui_sound, UiSoundKind};
use crate::widgets::webcam::{WebcamFrameState, WebcamMirror};
use crate::win32::fullscreen::MonitorRect;
use crate::win32::hooks::{
    pick_any_attachment_file, play_prayer_chime, save_image_file_dialog, TrayAction,
};
use crate::win32::settings_window::SettingsSection;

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
}

impl CarouselPage {
    #[allow(dead_code)]
    pub const ALL: [CarouselPage; 7] = [
        CarouselPage::Music,
        CarouselPage::Shelf,
        CarouselPage::Ai,
        CarouselPage::Prayer,
        CarouselPage::Focus,
        CarouselPage::Record,
        CarouselPage::Mirror,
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
        }
    }

    pub fn label(self) -> &'static str {
        self.to_page_id().label()
    }
}

#[derive(Debug, Clone)]
pub struct OdometerDigitAnim {
    pub prev_ch: char,
    pub next_ch: char,
    pub progress: f32,
    pub dir: f32,
}

#[derive(Debug, Clone)]
pub struct OdometerStringState {
    pub current: String,
    pub digits: Vec<OdometerDigitAnim>,
    pub last_used_ms: u64,
}

fn parse_digits_u64(s: &str) -> Option<u64> {
    let mut acc: u64 = 0;
    let mut any = false;
    for ch in s.chars() {
        if let Some(d) = ch.to_digit(10) {
            acc = acc.saturating_mul(10).saturating_add(d as u64);
            any = true;
        }
    }
    if any { Some(acc) } else { None }
}

pub fn diff_odometer_chars(prev: &str, next: &str, reduced_motion: bool) -> Vec<OdometerDigitAnim> {
    let prev_chars: Vec<char> = prev.chars().collect();
    let next_chars: Vec<char> = next.chars().collect();
    let dir = match (parse_digits_u64(prev), parse_digits_u64(next)) {
        (Some(p), Some(n)) if n < p => -1.0_f32,
        _ => 1.0_f32,
    };
    let n_len = next_chars.len();
    let p_len = prev_chars.len();
    let mut out = Vec::with_capacity(n_len);
    for idx in 0..n_len {
        let rev_i = n_len - 1 - idx;
        let next_ch = next_chars[idx];
        let prev_ch = if rev_i < p_len {
            prev_chars[p_len - 1 - rev_i]
        } else {
            ' '
        };
        let progress = if reduced_motion || prev_ch == next_ch {
            1.0
        } else {
            0.0
        };
        out.push(OdometerDigitAnim {
            prev_ch,
            next_ch,
            progress,
            dir,
        });
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveActivity {
    MediaPlaying,
    ProcessActive,
    FocusSoundPlaying,
    VoiceRecording,
    WebcamActive,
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
        }
    }
}

pub fn mascot_expr_duration_ms(e: MascotExpression) -> u64 {
    match e {
        MascotExpression::SoftBlink => 1_800,
        MascotExpression::DoubleBlink => 1_600,
        MascotExpression::PlayfulWink => 1_800,
        MascotExpression::HappyArcs => 2_000,
        MascotExpression::CuriousLook => 2_100,
        MascotExpression::SleepyDoze => 2_400,
        MascotExpression::SurprisedWide => 1_750,
        MascotExpression::SparkleStarry => 2_100,
        MascotExpression::ShyGlance => 2_000,
        MascotExpression::CheekySideEye => 2_000,
        MascotExpression::BouncyJoy => 1_900,
        MascotExpression::CozySquint => 2_000,
    }
}

pub fn pick_enabled_mascot_expression(
    enabled: &[bool; 12],
    seed: u64,
    prev: MascotExpression,
) -> MascotExpression {
    let mut avail: Vec<MascotExpression> = MascotExpression::ALL
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, _)| enabled[*i])
        .map(|(_, e)| e)
        .collect();
    if avail.is_empty() {
        return MascotExpression::SoftBlink;
    }
    if avail.len() > 1 {
        avail.retain(|&e| e != prev);
    }
    let idx = ((seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)) >> 24)
        as usize
        % avail.len();
    avail[idx]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfMode {
    Files,
    Clipboard,
    Phone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillContentKey {
    EyesPeek,
    DragHover,
    PrayerReminder,
    WindowsNotif(u32),
    Hud(HudKind, u64),
    FloatingLyrics,
    VoiceListening,
    RecCountdown,
    Recording,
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
    pub replied: bool,
    pub can_reply: bool,
    pub reply_key: String,
    pub is_call: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShelfFileFilter {
    #[default]
    All,
    Images,
    Pdfs,
    Audio,
    Pinned,
}

impl ShelfFileFilter {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Images,
        Self::Pdfs,
        Self::Audio,
        Self::Pinned,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Images => "Images",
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
    FocusToggleDeepMode,
    FocusToggleAutoCycle,
    FocusIslandTogglePause,
    FocusIslandStop,
    WebcamToggleOverlay,
    WebcamClose,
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
    NotifInboxMarkAllRead,
    NotifInboxClearAll,
    NotifInboxDismiss(u64),
    NotifInboxOpenReply(u64),
    NotifInboxSendReply(u64),
    FocusMixerScroll(i32),
    SetShelfFileFilter(ShelfFileFilter),
    ToggleAudioOutputPopover,
    RefreshAudioOutputs,
    SelectAudioOutput(String),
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
        UiAction::FocusToggleDeepMode => 2285,
        UiAction::FocusToggleAutoCycle => 2286,
        UiAction::FocusIslandTogglePause => 2290,
        UiAction::FocusIslandStop => 2291,
        UiAction::WebcamToggleOverlay => 1311,
        UiAction::WebcamClose => 1312,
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
        UiAction::NotifInboxMarkAllRead => 2962,
        UiAction::NotifInboxClearAll => 2963,
        UiAction::NotifInboxDismiss(id) => 3200 + ((*id as u32) % 40),
        UiAction::NotifInboxOpenReply(id) => 3240 + ((*id as u32) % 40),
        UiAction::NotifInboxSendReply(id) => 3280 + ((*id as u32) % 40),
        UiAction::FocusMixerScroll(dir) => if *dir < 0 { 2964 } else { 2965 },
        UiAction::SetShelfFileFilter(f) => 2966 + (*f as u32 % 8),
        UiAction::ToggleAudioOutputPopover => 3320,
        UiAction::RefreshAudioOutputs => 3321,
        UiAction::SelectAudioOutput(_) => 3322,
    }
}

#[derive(Debug, Clone)]
pub struct SideIslandState {
    pub vis_t: Spring,
    pub expand_t: Spring,
    pub slot_y: Spring,
    pub hovered: bool,
    pub edge_bulge_x: Spring,
    pub edge_bulge_y: Spring,
    pub edge_anchor: (f32, f32),
    pub base_bounds_dip: Option<(f32, f32, f32, f32)>,
}

impl SideIslandState {
    pub fn new(initial_slot_y: f32) -> Self {
        Self {
            vis_t: Spring::from_freq_damping(0.0, 20.0, 0.72),
            expand_t: Spring::from_freq_damping(0.0, 22.0, 0.78),
            slot_y: Spring::from_freq_damping(initial_slot_y, 18.0, 0.78),
            hovered: false,
            edge_bulge_x: Spring::from_freq_damping(0.0, 22.0, 0.55),
            edge_bulge_y: Spring::from_freq_damping(0.0, 22.0, 0.55),
            edge_anchor: (CANVAS_LOGICAL_W * 0.5 + 160.0, initial_slot_y + 16.0),
            base_bounds_dip: None,
        }
    }

    pub fn is_settled(&self) -> bool {
        self.vis_t.is_settled()
            && self.expand_t.is_settled()
            && self.slot_y.is_settled()
            && self.edge_bulge_x.is_settled()
            && self.edge_bulge_y.is_settled()
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut m = self.vis_t.step(dt);
        m |= self.expand_t.step(dt);
        m |= self.slot_y.step(dt);
        m |= self.edge_bulge_x.step(dt);
        m |= self.edge_bulge_y.step(dt);
        m
    }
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
    pub translation_pill: TranslationPillState,
    pub tele_cpu_anim: f32,
    pub tele_ram_anim: f32,
    pub tele_gpu_anim: f32,
    pub local_weather: Option<LocalWeatherSnapshot>,
    pub weather_last_fetch_ms: u64,
    pub pc_idle_ms: u64,
    pub mascot_idle_sleeping: bool,
    pub mascot_demo_sleep_until_ms: u64,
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
    pub dock_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub vol_popover_open: bool,
    pub vol_popover_hover: bool,
    pub vol_popover_t: Spring,
    pub vol_popover_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub art_scale: Spring,
    pub cursor_glow_x: f32,
    pub cursor_glow_y: f32,
    pub cursor_glow_t: Spring,
    pub split_gap_t: Spring,
    pub eyes_peek_isolated: bool,
    pub mag_pull_x: Spring,
    pub mag_pull_y: Spring,
    pub press_recoil_t: Spring,
    pub last_press_pos: (f32, f32),
    pub seg_shelf_t: Spring,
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
    pub mirror_use_phone_cam: bool,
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
    pub notif_inbox_t: Spring,
    pub notif_inbox: VecDeque<StoredNotification>,
    pub next_notif_inbox_id: u64,
    pub notif_inbox_scroll: f32,
    pub notif_inbox_max_scroll: f32,
    pub notif_inbox_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub inbox_reply_id: Option<u64>,
    pub inbox_reply_text: String,
    pub onboarding_step_t: Spring,
    pub onboarding_step_dir: f32,
    pub focus_mixer_strip_t: Spring,
    pub focus_mixer_scroll_x: f32,
    pub focus_mixer_max_scroll_x: f32,
    pub focus_mixer_bounds_dip: Option<(f32, f32, f32, f32)>,
    pub shelf_file_filter: ShelfFileFilter,
    pub notch_resizing: bool,
    pub notch_resize_start_y: f32,
    pub notch_resize_preview_preset: Option<ExpandedSizePreset>,
    pub resize_grip_bounds_dip: Option<(f32, f32, f32, f32)>,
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
        let mut app = Self {
            config,
            api_key: api_key.clone(),
            monitors,
            dpi_scale,
            fullscreen_hidden: false,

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
            kbd_flip_t: Spring::from_freq_damping(1.0, 26.0, 0.84),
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
            page_pos: Spring::from_freq_damping(0.0, 17.0, 0.76),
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
            translation_pill: TranslationPillState::default(),
            tele_cpu_anim: 0.0,
            tele_ram_anim: 0.0,
            tele_gpu_anim: 0.0,
            local_weather: None,
            weather_last_fetch_ms: 0,
            pc_idle_ms: 0,
            mascot_idle_sleeping: false,
            mascot_demo_sleep_until_ms: 0,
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
            dock_bounds_dip: None,
            vol_popover_open: false,
            vol_popover_hover: false,
            vol_popover_t: Spring::from_freq_damping(0.0, 18.0, 0.74),
            vol_popover_bounds_dip: None,
            art_scale: Spring::from_freq_damping(1.0, 16.5, 0.72),
            cursor_glow_x: CANVAS_LOGICAL_W * 0.5,
            cursor_glow_y: 20.0,
            cursor_glow_t: Spring::new(0.0, 240.0, 24.0),
            split_gap_t: Spring::from_freq_damping(0.0, 17.0, 0.68),
            eyes_peek_isolated: false,
            mag_pull_x: Spring::from_freq_damping(0.0, 16.5, 0.62),
            mag_pull_y: Spring::from_freq_damping(0.0, 17.0, 0.68),
            press_recoil_t: Spring::from_freq_damping(0.0, 24.0, 0.65),
            last_press_pos: (CANVAS_LOGICAL_W * 0.5, 18.0),
            seg_shelf_t: Spring::from_freq_damping(0.0, 19.0, 0.74),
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
            mirror_use_phone_cam: false,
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
            notif_inbox_t: Spring::from_freq_damping(0.0, 24.0, 0.82),
            notif_inbox: VecDeque::with_capacity(28),
            next_notif_inbox_id: 1,
            notif_inbox_scroll: 0.0,
            notif_inbox_max_scroll: 0.0,
            notif_inbox_bounds_dip: None,
            inbox_reply_id: None,
            inbox_reply_text: String::new(),
            onboarding_step_t: Spring::from_freq_damping(1.0, 24.0, 0.82),
            onboarding_step_dir: 1.0,
            focus_mixer_strip_t: Spring::from_freq_damping(initial_focus_strip, 24.0, 0.82),
            focus_mixer_scroll_x: 0.0,
            focus_mixer_max_scroll_x: 0.0,
            focus_mixer_bounds_dip: None,
            shelf_file_filter: ShelfFileFilter::All,
            notch_resizing: false,
            notch_resize_start_y: 0.0,
            notch_resize_preview_preset: None,
            resize_grip_bounds_dip: None,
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
        self.notif_inbox.iter().filter(|n| !n.is_read).count()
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
        let now = get_tick_ms();
        let dup = self.notif_inbox.front().is_some_and(|f| {
            f.source == source
                && f.app_name == app_name
                && f.title == title
                && f.body == body
                && now.saturating_sub(f.received_at_ms) < 5_000
        });
        if dup {
            return;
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
            replied: false,
            can_reply: can_reply || source == StoredNotificationSource::Windows,
            reply_key,
            is_call,
        });
        while self.notif_inbox.len() > 25 {
            self.notif_inbox.pop_back();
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
        play_ui_sound(
            kind,
            self.config.ui_micro_sounds_enabled,
            self.config.ui_micro_sounds_volume,
        );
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
        if let Some(hud) = self.hud_kind.filter(|_| now < self.hud_until_tick) {
            return PillContentKey::Hud(hud, self.hud_event_rev);
        }
        if self.is_floating_lyrics_pill(now) {
            return PillContentKey::FloatingLyrics;
        }
        if self.voice_visual.active {
            return PillContentKey::VoiceListening;
        }
        if self.rec_countdown_until_ms.is_some() {
            return PillContentKey::RecCountdown;
        }
        if self.rec_state.active && !(self.media.has_session && self.media.is_playing) {
            return PillContentKey::Recording;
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

    pub fn set_deep_focus(&mut self, enable: bool) {
        self.deep_focus_active = enable;
        if enable {
            self.focus_is_break = false;
            if self.focus_timer_rem_secs <= 0.5 {
                self.focus_timer_rem_secs = self.focus_timer_total_secs.max(60) as f32;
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
        if self.config.focus_deep_sync_dnd {
            if let Some(dev) = self.config.phone_drop.paired_device.clone() {
                spawn_sync_focus_dnd(dev, self.config.phone_drop.pair_token.clone(), enable);
            }
        }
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

    pub fn update_odometer(&mut self, key: u64, next: &str, now_ms: u64) {
        let reduced = self.config.motion_preset == MotionPreset::ReducedMotion;
        match self.odometers.get_mut(&key) {
            Some(st) => {
                st.last_used_ms = now_ms;
                if st.current != next {
                    st.digits = diff_odometer_chars(&st.current, next, reduced);
                    st.current.clear();
                    st.current.push_str(next);
                }
            }
            None => {
                let digits = next
                    .chars()
                    .map(|ch| OdometerDigitAnim {
                        prev_ch: ch,
                        next_ch: ch,
                        progress: 1.0,
                        dir: 1.0,
                    })
                    .collect();
                self.odometers.insert(
                    key,
                    OdometerStringState {
                        current: next.to_string(),
                        digits,
                        last_used_ms: now_ms,
                    },
                );
            }
        }
    }

    pub fn has_active_odometer(&self) -> bool {
        self.odometers
            .values()
            .any(|s| s.digits.iter().any(|d| d.progress < 0.999))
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
            self.ambient_alpha.set_target(if self.media.has_session {
                if self.media.is_playing { 1.0 } else { 0.45 }
            } else {
                0.0
            });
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
        tune(&mut self.pill_w, 290.0, 26.0);
        tune(&mut self.pill_h, 290.0, 26.0);
        tune(&mut self.expand_t, 280.0, 25.0);
        tune(&mut self.visibility_t, 240.0, 24.0);
        tune(&mut self.page_pos, 270.0, 26.0);
        tune(&mut self.lyrics_morph_t, 260.0, 25.0);
        tune(&mut self.ear_r, 290.0, 26.0);
        tune(&mut self.bottom_r, 290.0, 26.0);
        tune(&mut self.hover_t, 360.0, 28.0);
        tune(&mut self.droplet_stretch, 320.0, 22.0);
        tune(&mut self.droplet_y_scale, 320.0, 16.0);
        tune(&mut self.dock_t, 144.0, 19.2);
        tune(&mut self.vol_popover_t, 360.0, 24.0);
        tune(&mut self.art_scale, 260.0, 22.0);
        tune(&mut self.cursor_glow_t, 240.0, 24.0);
        tune(&mut self.split_gap_t, 260.0, 17.0);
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
        tune(&mut self.history_menu_t, 380.0, 29.8);
        tune(&mut self.content_sharpness_t, 560.0, 41.8);
        tune(&mut self.art_crossfade_t, 132.0, 20.6);
        tune(&mut self.edge_glow_t, 169.0, 21.3);
        tune(&mut self.mascot_eyes.sleep_t, 95.0, 18.0);
        tune(&mut self.mascot_eyes.gaze_x, 185.0, 21.0);
        tune(&mut self.mascot_eyes.gaze_y, 185.0, 21.0);
        tune(&mut self.mascot_eyes.wake_perk_t, 240.0, 18.0);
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

    pub fn begin_monitor_switch(&mut self, target_monitor: usize) {
        if target_monitor >= self.monitors.len() || target_monitor == self.config.monitor_index {
            return;
        }
        if !self.config.monitor_droplet_transition
            || self.config.motion_preset == MotionPreset::ReducedMotion
            || self.lifecycle == NotchLifecycle::Hidden
        {
            self.config.monitor_index = target_monitor;
            self.monitor_switch_phase = MonitorSwitchPhase::Idle;
            self.monitor_just_switched = true;
            self.recompute_targets();
            self.dirty = true;
            logger::event(&format!("Monitor switched directly to index {target_monitor}"));
            return;
        }
        logger::event(&format!(
            "Monitor droplet transition: {} -> {} (lifecycle={:?})",
            self.config.monitor_index, target_monitor, self.lifecycle
        ));
        let ret = self.lifecycle;
        self.monitor_switch_phase = MonitorSwitchPhase::PullingUp {
            target_monitor,
            return_lifecycle: ret,
        };
        self.visibility_t.set_target(0.0);
        self.droplet_stretch.set_target(1.0);
        self.droplet_y_scale.set_target(1.36);
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn trigger_eyes_peek(&mut self, now: u64) {
        logger::event(&format!(
            "Lifecycle: {:?} -> EyesPeek (standalone mascot peek, media_playing={}, lyrics_mode={})",
            self.lifecycle, self.media.is_playing, self.config.lyrics_mode
        ));
        self.set_peek_blocker(None);
        self.set_auto_hide_blocker("Hidden", None);
        self.lifecycle = NotchLifecycle::EyesPeek;
        self.eyes_peek_isolated = true;
        self.droplet_dir_opening = true;
        if self.config.motion_preset != MotionPreset::ReducedMotion && self.visibility_t.value < 0.25 {
            self.droplet_y_scale.impulse(0.85);
            self.droplet_stretch.snap(0.28);
            self.droplet_stretch.set_target(0.0);
        }
        self.peek_started_ms = now;
        let interval_ms = (self.config.mascot_peek_interval_secs.clamp(5.0, 300.0) * 1000.0) as u64;
        self.peek_next_ms = now + interval_ms;
        self.mascot_eyes.last_activity_ms = now;
        self.mascot_eyes.wink_t = 0.0;
        self.mascot_eyes.happy_squint_t.set_target(0.0);
        let picked = pick_enabled_mascot_expression(
            &self.config.mascot_expr_enabled,
            now,
            self.mascot_eyes.active_expr,
        );
        self.mascot_eyes.active_expr = picked;
        self.mascot_eyes.expr_phase = 0.0;
        self.mascot_eyes.sleep_t.set_target(if picked == MascotExpression::SleepyDoze {
            0.78
        } else {
            0.0
        });
        // Warm opening wake perk & greeting blink
        self.mascot_eyes.wake_perk_t.snap(0.70);
        self.mascot_eyes.wake_perk_t.set_target(0.0);
        self.mascot_eyes.blink_t = 0.35;
        self.mascot_eyes.blink_active = true;
        self.mascot_eyes.blink_closing = false;
        self.mascot_eyes.expr_started_ms = now;
        self.mascot_eyes.expr_settle_until_ms = 0;
        self.mascot_eyes.current_expression = picked.index() as u8;
        self.mascot_eyes.expression_timer_ms = now + mascot_expr_duration_ms(picked);
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn apply_magnetic_cursor_impulse(&mut self, cursor_x: f32, cursor_y: f32, opening: bool) {
        if self.config.motion_preset == MotionPreset::ReducedMotion {
            return;
        }
        let cx = CANVAS_LOGICAL_W * 0.5;
        let bx = ((cursor_x - cx) / 150.0).clamp(-1.0, 1.0);
        let speed = self.config.spring_speed_scale.clamp(0.5, 2.0);
        self.mag_pull_x.impulse(bx * 155.0 * speed);
        let vert = if opening { 92.0 } else { 118.0 };
        let y_bias = ((cursor_y - 16.0) / 48.0).clamp(-0.5, 1.0);
        self.mag_pull_y.impulse((vert + y_bias * 42.0) * speed);
        self.droplet_y_scale.impulse(if opening { 0.45 } else { 0.65 });
    }

    pub fn trigger_press_recoil(&mut self, cursor_x: f32, cursor_y: f32) {
        self.last_press_pos = (cursor_x, cursor_y);
        self.touch_ripple_pos = (cursor_x, cursor_y);
        if self.config.motion_preset != MotionPreset::ReducedMotion {
            self.touch_ripple_t.snap(0.0);
            self.touch_ripple_t.set_target(1.0);
        } else {
            self.touch_ripple_t.snap(1.0);
        }
        self.dirty = true;
    }

    pub fn update_collapsed_hover_pull(&mut self, cursor_x: f32, cursor_y: f32) {
        self.update_localized_edge_pull(cursor_x, cursor_y);
    }

}

/// Exact 2D line segment intersection against active notch walls so fast mouse flicks never skip edge pull.
fn segment_crosses_notch_border(
    p0: (f32, f32),
    p1: (f32, f32),
    lx: f32,
    rx: f32,
    top_min: f32,
    bot: f32,
    skip_bottom: bool,
) -> Option<(f32, f32, f32, f32)> {
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let mut best: Option<(f32, f32, f32, f32, f32)> = None;
    let mut consider = |t: f32, ix: f32, iy: f32, ux: f32, uy: f32| {
        if (0.0..=1.0).contains(&t) {
            if best.map_or(true, |(bt, _, _, _, _)| t >= bt) {
                best = Some((t, ix, iy, ux, uy));
            }
        }
    };

    if dx.abs() > 0.05 {
        let tl = (lx - p0.0) / dx;
        let yl = p0.1 + tl * dy;
        if yl >= -4.0 && yl <= bot + 4.0 {
            consider(tl, lx, yl.clamp(top_min, bot), -1.0, 0.0);
        }
        let tr = (rx - p0.0) / dx;
        let yr = p0.1 + tr * dy;
        if yr >= -4.0 && yr <= bot + 4.0 {
            consider(tr, rx, yr.clamp(top_min, bot), 1.0, 0.0);
        }
    }
    if !skip_bottom && dy.abs() > 0.05 {
        let tb = (bot - p0.1) / dy;
        let xb = p0.0 + tb * dx;
        if xb >= lx - 4.0 && xb <= rx + 4.0 {
            consider(tb, xb.clamp(lx + 8.0, rx - 8.0), bot, 0.0, 1.0);
        }
    }

    best.map(|(_, ix, iy, ux, uy)| (ix, iy, ux, uy))
}

impl AppState {
    pub fn side_rec_active(&self) -> bool {
        (self.rec_state.active || self.rec_countdown_until_ms.is_some())
            && !self.fullscreen_hidden
            && !matches!(self.lifecycle, NotchLifecycle::Hidden | NotchLifecycle::EyesPeek)
            && !matches!(self.monitor_switch_phase, MonitorSwitchPhase::PullingUp { .. })
            && !(self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Record)
    }

    pub fn side_focus_active(&self) -> bool {
        (self.focus_timer_running || self.focus_side_paused)
            && !self.fullscreen_hidden
            && !matches!(self.lifecycle, NotchLifecycle::Hidden | NotchLifecycle::EyesPeek)
            && !matches!(self.monitor_switch_phase, MonitorSwitchPhase::PullingUp { .. })
            && !(self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Focus)
    }

    pub fn update_side_island_targets(&mut self) {
        let base_y = self.notch_top_y_dip;
        let rec_on = self.side_rec_active();
        let foc_on = self.side_focus_active();
        self.side_rec.vis_t.set_target(if rec_on { 1.0 } else { 0.0 });
        if !rec_on {
            self.side_rec.hovered = false;
            self.side_rec.expand_t.set_target(0.0);
            self.side_rec.edge_bulge_x.set_target(0.0);
            self.side_rec.edge_bulge_y.set_target(0.0);
        }
        self.side_rec.slot_y.set_target(base_y);

        self.side_focus.vis_t.set_target(if foc_on { 1.0 } else { 0.0 });
        if !foc_on {
            self.side_focus.hovered = false;
            self.side_focus.expand_t.set_target(0.0);
            self.side_focus.edge_bulge_x.set_target(0.0);
            self.side_focus.edge_bulge_y.set_target(0.0);
        }
        self.side_focus.slot_y.set_target(base_y);
    }

    pub fn update_side_islands_cursor(&mut self, cursor_x: f32, cursor_y: f32) {
        let strength = self.config.magnetic_edge_pull_strength.clamp(0.0, 2.50);
        let reduced = self.config.motion_preset == MotionPreset::ReducedMotion;
        fn update_one(isl: &mut SideIslandState, cx: f32, cy: f32, strength: f32, reduced: bool) {
            if isl.vis_t.target < 0.5 && isl.vis_t.value < 0.05 {
                isl.hovered = false;
                isl.expand_t.set_target(0.0);
                isl.edge_bulge_x.set_target(0.0);
                isl.edge_bulge_y.set_target(0.0);
                return;
            }
            let Some((l, t, r, b)) = isl.base_bounds_dip else {
                isl.hovered = false;
                isl.expand_t.set_target(0.0);
                isl.edge_bulge_x.set_target(0.0);
                isl.edge_bulge_y.set_target(0.0);
                return;
            };
            let inside = cx >= l && cx <= r && cy >= t && cy <= b;
            isl.hovered = inside;
            isl.expand_t.set_target(if inside { 1.0 } else { 0.0 });
            if reduced || strength <= 0.01 {
                isl.edge_bulge_x.set_target(0.0);
                isl.edge_bulge_y.set_target(0.0);
                return;
            }
            let approach_r = 28.0;
            let max_pull = (6.0 * strength).clamp(0.0, 14.0);
            if inside {
                let dl = cx - l;
                let dr = r - cx;
                let dt = cy - t;
                let db = b - cy;
                let min_d = dl.min(dr).min(dt).min(db);
                if min_d < 11.0 {
                    let tension = ((1.0 - min_d / 11.0) * 3.8 * strength).clamp(0.0, max_pull);
                    let (ux, uy, anchor) = if dl <= dr && dl <= dt && dl <= db {
                        (-1.0, 0.0, (l, cy.clamp(t + 4.0, b - 4.0)))
                    } else if dr <= dl && dr <= dt && dr <= db {
                        (1.0, 0.0, (r, cy.clamp(t + 4.0, b - 4.0)))
                    } else if dt <= db {
                        (0.0, -1.0, (cx.clamp(l + 6.0, r - 6.0), t))
                    } else {
                        (0.0, 1.0, (cx.clamp(l + 6.0, r - 6.0), b))
                    };
                    isl.edge_anchor = anchor;
                    isl.edge_bulge_x.set_target(ux * tension);
                    isl.edge_bulge_y.set_target(uy * tension);
                } else {
                    isl.edge_bulge_x.set_target(0.0);
                    isl.edge_bulge_y.set_target(0.0);
                }
            } else {
                let ax = cx.clamp(l, r);
                let ay = cy.clamp(t, b);
                let dx = cx - ax;
                let dy = cy - ay;
                let dist = dx.hypot(dy);
                if dist > 0.5 && dist < approach_r {
                    let prox = (1.0 - dist / approach_r).powi(2);
                    let mag = ((dist * 0.4).min(max_pull) * prox).clamp(0.0, max_pull);
                    isl.edge_anchor = (ax, ay);
                    isl.edge_bulge_x.set_target((dx / dist) * mag);
                    isl.edge_bulge_y.set_target((dy / dist) * mag);
                } else {
                    isl.edge_bulge_x.set_target(0.0);
                    isl.edge_bulge_y.set_target(0.0);
                }
            }
        }
        update_one(&mut self.side_rec, cursor_x, cursor_y, strength, reduced);
        update_one(&mut self.side_focus, cursor_x, cursor_y, strength, reduced);
    }

    /// Computes localized magnetic surface-tension bulge along the nearest perimeter point on
    /// outside approach (Collapsed & Expanded) OR inside exit pull up to `snap_break_distance_px`,
    /// launching an underdamped rubber snap-back (`ω₀ ≈ 22, ζ ≈ 0.55`) and perimeter ripple wave on break.
    pub fn update_localized_edge_pull(&mut self, cursor_x: f32, cursor_y: f32) {
        let strength = self.config.magnetic_edge_pull_strength.clamp(0.0, 2.50);
        if matches!(self.lifecycle, NotchLifecycle::Hidden | NotchLifecycle::EyesPeek)
            || self.config.motion_preset == MotionPreset::ReducedMotion
            || strength <= 0.01
        {
            self.release_edge_pull(false);
            return;
        }

        let (bx, _by, bw, bh) = self.last_pill_bounds;
        let top_dip = self.notch_top_y_dip / self.effective_scale().max(0.5);
        let lx = bx;
        let rx = bx + bw.max(40.0);
        let bot = top_dip + bh.max(20.0);
        let top_min = top_dip + if self.lifecycle == NotchLifecycle::Expanded { 14.0 } else { 8.0 };

        let dock_zone_active = self.lifecycle == NotchLifecycle::Expanded
            && (self.dock_hover
                || self.dock_t.value > 0.04
                || self.dock_bounds_dip.is_some_and(|(l, t, r, b)| {
                    cursor_x >= l - 16.0 && cursor_x <= r + 16.0 && cursor_y >= t - 8.0 && cursor_y <= b + 28.0
                }));

        let prev_pt = self.prev_edge_cursor_dip;
        self.prev_edge_cursor_dip = Some((cursor_x, cursor_y));

        let dl_raw = (cursor_x - lx).abs();
        let dr_raw = (rx - cursor_x).abs();
        let snap_break = self.config.snap_break_distance_px.clamp(10.0, 100.0);

        let is_inside = cursor_x >= lx && cursor_x <= rx && cursor_y >= top_dip && cursor_y <= bot;
        if is_inside {
            let dl = cursor_x - lx;
            let dr = rx - cursor_x;
            let db = if dock_zone_active { f32::MAX } else { bot - cursor_y };
            let wall_dist = dl.min(dr).min(db).max(0.0);
            let engage_zone = if self.lifecycle == NotchLifecycle::Expanded { 32.0 } else { 18.0 };
            if wall_dist < engage_zone && self.mouse_inside_notch {
                self.edge_pull_engaged = true;
                self.edge_approach_active = false;
                let anchor_pt = if dl <= dr && dl <= db {
                    (lx, cursor_y.clamp(top_min, bot))
                } else if dr <= dl && dr <= db {
                    (rx, cursor_y.clamp(top_min, bot))
                } else {
                    (cursor_x.clamp(lx + 10.0, rx - 10.0), bot)
                };
                self.edge_anchor = anchor_pt;
                let tension = ((1.0 - wall_dist / engage_zone) * 5.2 * strength).clamp(0.0, 28.0);
                let (ux, uy) = if dl <= dr && dl <= db {
                    (-1.0, 0.0)
                } else if dr <= dl && dr <= db {
                    (1.0, 0.0)
                } else {
                    (0.0, 1.0)
                };
                self.edge_bulge_x.set_target(ux * tension);
                self.edge_bulge_y.set_target(uy * tension);
            } else if self.edge_pull_engaged || self.edge_approach_active {
                self.release_edge_pull(false);
            }
            return;
        }

        // Compute nearest allowed border point cleanly
        let (bx_edge, by_edge) = if cursor_x < lx {
            (lx, cursor_y.clamp(top_min, bot))
        } else if cursor_x > rx {
            (rx, cursor_y.clamp(top_min, bot))
        } else if dock_zone_active {
            let side_x = if dl_raw <= dr_raw { lx } else { rx };
            (side_x, cursor_y.clamp(top_min, bot))
        } else {
            (cursor_x.clamp(lx + 8.0, rx - 8.0), bot)
        };

        let out_dx = cursor_x - bx_edge;
        let out_dy = cursor_y - by_edge;
        let out_dist = (out_dx * out_dx + out_dy * out_dy).sqrt();
        let approach_radius = (snap_break + 38.0).clamp(48.0, 140.0);

        // Continuous line-segment border crossing check: even fast mouse flicks trigger pull & pinch-off cleanly!
        let seg_hit = prev_pt.and_then(|p0| {
            segment_crosses_notch_border(
                p0,
                (cursor_x, cursor_y),
                lx,
                rx,
                top_min,
                bot,
                dock_zone_active,
            )
        });
        let crossed_bottom = cursor_y > bot && prev_pt.is_some_and(|(_, py)| py <= bot);

        if let Some((ix, iy, ux, uy)) = seg_hit {
            if !self.edge_pull_engaged && !(crossed_bottom && dock_zone_active) {
                self.edge_pull_engaged = true;
                self.edge_approach_active = false;
                self.edge_anchor = (ix, iy);
                if out_dist > snap_break {
                    // Single-frame fast flick already crossed snap_break -> peak stretch + immediate droplet pinch-off!
                    let peak = (snap_break * 0.65 * strength).clamp(6.0, 88.0);
                    self.edge_bulge_x.snap(ux * peak);
                    self.edge_bulge_y.snap(uy * peak);
                    self.release_edge_pull(true);
                    return;
                }
            }
        }

        if self.edge_pull_engaged {
            // Suppress bottom dock conflict dynamically if cursor sweeps into bottom dock area
            if crossed_bottom && dock_zone_active {
                self.release_edge_pull(false);
                return;
            }
            if out_dist <= snap_break {
                let pull_scale = 0.78 * strength;
                self.edge_anchor = (bx_edge, by_edge);
                let tx = (out_dx * pull_scale).clamp(-96.0, 96.0);
                let ty = (out_dy * pull_scale).clamp(-96.0, 96.0);
                self.edge_bulge_x.set_target(tx);
                self.edge_bulge_y.set_target(ty);
            } else {
                // Crossed Snap-Break Distance -> organic droplet recoil + water-surface ripple!
                self.release_edge_pull(true);
            }
        } else if !(dock_zone_active && cursor_y > bot)
            && out_dist > 0.5
            && out_dist < approach_radius
            && cursor_y <= bot + approach_radius
        {
            // Outside Approach magnetic pull: wide droplet meniscus reaches gently toward cursor
            self.edge_approach_active = true;
            self.edge_anchor = (bx_edge, by_edge);
            let prox = (1.0 - out_dist / approach_radius).powi(2);
            let pull_mag = ((out_dist * 0.45).min(24.0) * prox * strength).clamp(0.0, 64.0);
            self.edge_bulge_x.set_target((out_dx / out_dist) * pull_mag);
            self.edge_bulge_y.set_target((out_dy / out_dist) * pull_mag);
        } else if self.edge_approach_active {
            self.release_edge_pull(false);
        }
    }

    pub fn release_edge_pull(&mut self, launch_ripple: bool) {
        let was_engaged = self.edge_pull_engaged;
        let bx = self.edge_bulge_x.value;
        let by = self.edge_bulge_y.value;
        let cur_mag = (bx * bx + by * by).sqrt();
        let rip_int = self.config.droplet_ripple_intensity.clamp(0.0, 2.0);
        self.edge_pull_engaged = false;
        self.edge_approach_active = false;
        self.edge_bulge_x.set_target(0.0);
        self.edge_bulge_y.set_target(0.0);
        if launch_ripple
            && cur_mag > 1.2
            && rip_int > 0.02
            && self.config.motion_preset != MotionPreset::ReducedMotion
        {
            if was_engaged && cur_mag > 2.2 {
                // Pinch-off micro-droplet detaching from stretched meniscus tip toward cursor
                let nx = bx / cur_mag;
                let ny = by / cur_mag;
                let speed = ((cur_mag * 2.4) * (0.65 + 0.35 * rip_int)).clamp(24.0, 96.0);
                self.pinch_drop_active = true;
                self.pinch_drop_x = self.edge_anchor.0 + bx * 0.88;
                self.pinch_drop_y = self.edge_anchor.1 + by * 0.88;
                self.pinch_drop_vx = nx * speed;
                self.pinch_drop_vy = ny * speed;
                self.pinch_drop_r = ((3.4 + cur_mag * 0.14) * (0.55 + 0.45 * rip_int)).clamp(2.4, 10.5);
                self.pinch_drop_t = 1.0;
                // Snap stretched neck inward past equilibrium so concave crater forms at anchor
                self.edge_bulge_x.snap(bx * 0.14);
                self.edge_bulge_y.snap(by * 0.14);
                self.edge_bulge_x.set_target(0.0);
                self.edge_bulge_y.set_target(0.0);
            }
            self.edge_ripple_anchor = self.edge_anchor;
            self.edge_ripple_amp.snap(((cur_mag * 0.72) * rip_int).clamp(3.0, 24.0));
            self.edge_ripple_amp.set_target(0.0);
            self.edge_ripple_phase = 0.0;
        }
    }

    pub fn begin_origin_expand(&mut self, page: CarouselPage, click_x: f32, click_y: f32) {
        if self.config.motion_preset != MotionPreset::ReducedMotion {
            let (bx, _by, bw, _bh) = self.last_pill_bounds;
            let cx = bx + bw * 0.5;
            let bias = ((click_x - cx) / (bw * 0.5).max(24.0)).clamp(-1.0, 1.0);
            self.expand_origin_x.snap(click_x.clamp(240.0, CANVAS_LOGICAL_W - 240.0));
            self.expand_origin_y.snap(click_y.clamp(0.0, 72.0));
            self.expand_origin_x.set_target(CANVAS_LOGICAL_W * 0.5);
            self.expand_origin_y.set_target(0.0);
            self.expand_bias_x.snap(bias);
            self.expand_bias_x.set_target(0.0);
            self.expand_lead_pull.snap(1.0);
            self.expand_lead_pull.set_target(0.0);
            self.expand_trail_pull.snap(1.0);
            self.expand_trail_pull.set_target(0.0);
        }
        self.trigger_press_recoil(click_x, click_y);
        self.expand_page(page);
    }

    pub fn start_dictation(&mut self, hwnd: windows::Win32::Foundation::HWND) {
        if self.dictation_active || self.dictation_processing {
            return;
        }
        if self.voice_recorder.is_recording() {
            let _ = self.voice_recorder.stop();
        }
        let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        if !fg.0.is_null() && fg != hwnd {
            self.prev_foreground_hwnd = fg.0 as usize;
        }
        match self.dictation_audio.start(hwnd) {
            Ok(()) => {
                self.dictation_active = true;
                self.dictation_processing = false;
                self.fullscreen_hidden = false;
                self.hud_kind = Some(HudKind::Dictation);
                self.hud_until_tick = get_tick_ms() + 180_000;
                if self.lifecycle == NotchLifecycle::Hidden || self.lifecycle == NotchLifecycle::EyesPeek {
                    self.lifecycle = NotchLifecycle::Collapsed;
                    self.eyes_peek_isolated = false;
                    self.collapsed_since = None;
                }
                self.recompute_targets();
                self.dirty = true;
                logger::event("[dictation] started global voice dictation");
            }
            Err(err) => {
                self.set_status(err);
            }
        }
    }

    pub fn finish_dictation(&mut self, hwnd: windows::Win32::Foundation::HWND) {
        if !self.dictation_active {
            return;
        }
        self.dictation_active = false;
        match self.dictation_audio.stop() {
            Ok(Some(aud)) => {
                self.dictation_processing = true;
                self.hud_kind = Some(HudKind::Dictation);
                self.hud_until_tick = get_tick_ms() + 30_000;
                self.recompute_targets();
                spawn_dictate_audio(
                    hwnd,
                    self.dictation_mailbox.clone(),
                    self.api_key.clone(),
                    self.config.ai_model.clone(),
                    aud,
                );
                self.dirty = true;
            }
            Ok(None) => {
                if self.hud_kind == Some(HudKind::Dictation) {
                    self.hud_kind = None;
                }
                self.recompute_targets();
                self.dirty = true;
            }
            Err(err) => {
                if self.hud_kind == Some(HudKind::Dictation) {
                    self.hud_kind = None;
                }
                self.set_status(err);
                self.recompute_targets();
                self.dirty = true;
            }
        }
    }

    pub fn cancel_dictation(&mut self) {
        if self.dictation_active {
            let _ = self.dictation_audio.stop();
        }
        self.dictation_active = false;
        self.dictation_processing = false;
        if self.hud_kind == Some(HudKind::Dictation) {
            self.hud_kind = None;
        }
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn send_files_to_paired_phone(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        paths: Vec<PathBuf>,
    ) {
        let valid: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
        if valid.is_empty() {
            self.set_status("Select a file to send to Phone");
            return;
        }
        if let Some(dev) = self.config.phone_drop.paired_device.clone() {
            if let Some(mut old) = self.phone_drop_server.take() {
                old.stop_now();
            }
            let total_files = valid.len();
            let target_name = dev.phone_name.clone();
            self.hud_kind = Some(HudKind::PhoneTransfer);
            self.hud_until_tick = get_tick_ms() + 60_000;
            self.phone_recv_banner = None;
            spawn_send_files_to_phone(
                hwnd,
                dev,
                self.config.phone_drop.pair_token.clone(),
                valid,
                self.phone_progress.clone(),
            );
            if total_files > 1 {
                self.set_status(format!("Sending {total_files} files to {target_name}..."));
            } else {
                self.set_status(format!("Sending to {target_name}..."));
            }
            self.recompute_targets();
            self.dirty = true;
        } else {
            self.open_phone_drop_settings(
                hwnd,
                "Pair your Android phone once in Settings -> Phone Drop",
            );
        }
    }

    pub fn open_phone_drop_settings(&mut self, hwnd: windows::Win32::Foundation::HWND, hint: &str) {
        crate::win32::settings_window::set_phone_status_snapshot(
            self.phone_live_route,
            self.phone_battery_pct,
            Some(self.phone_charging),
        );
        crate::win32::settings_window::open_or_focus(
            hwnd,
            &self.config,
            &self.api_key,
            &self.monitors,
            SettingsSection::PhoneDrop,
        );
        if !hint.is_empty() {
            self.set_status(hint.to_string());
        }
    }

    pub fn require_paired_phone(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
    ) -> Option<(crate::config::PairedPhoneDevice, String)> {
        if let Some(dev) = self.config.phone_drop.paired_device.clone() {
            Some((dev, self.config.phone_drop.pair_token.clone()))
        } else {
            self.open_phone_drop_settings(
                hwnd,
                "Pair your Android phone once in Settings -> Phone Drop",
            );
            None
        }
    }

    pub fn sync_remote_pc_status(&self) {
        let bat = crate::widgets::audio_power::query_battery_state();
        let clipboard_items: Vec<RemoteClipboardItem> = self
            .clipboard_history
            .items
            .iter()
            .take(15)
            .map(|e| {
                let (kind, text) = match &e.payload {
                    ClipboardPayload::Text(t) => ("text".to_string(), t.clone()),
                    ClipboardPayload::Image(_) => ("image".to_string(), e.preview.clone()),
                };
                RemoteClipboardItem {
                    id: e.id,
                    kind,
                    preview: e.preview.clone(),
                    text,
                    pinned: e.pinned,
                    timestamp_secs: e.created_epoch_secs,
                }
            })
            .collect();

        let focus_channels: Vec<RemoteFocusSoundChannel> = FocusSoundKind::ALL
            .iter()
            .map(|k| {
                let idx = k.index();
                RemoteFocusSoundChannel {
                    id: k.id().to_string(),
                    label: k.label().to_string(),
                    active: self.config.focus_mixer_active[idx],
                    volume_pct: (self.config.focus_mixer_volumes[idx].clamp(0.0, 1.0) * 100.0).round() as u32,
                }
            })
            .collect();
        let focus_mixes: Vec<RemoteFocusMixPreset> = self
            .config
            .focus_custom_mixes
            .iter()
            .map(|m| RemoteFocusMixPreset {
                name: m.name.clone(),
                active: m.active,
                volumes: m.volumes,
            })
            .collect();
        let focus = RemoteFocusSnapshot {
            playing: self.focus_sounds.is_playing(),
            master_volume_pct: (self.config.focus_sound_volume.clamp(0.0, 1.0) * 100.0).round() as u32,
            deep_focus: self.deep_focus_active,
            timer_running: self.focus_timer_running,
            is_break: self.focus_is_break,
            remaining_secs: self.focus_timer_rem_secs.round().max(0.0) as u32,
            total_secs: self.focus_timer_total_secs,
            channels: focus_channels,
            mixes: focus_mixes,
        };

        let art_bytes = self.media.thumbnail_bytes.clone();
        let art_mime = if art_bytes.starts_with(b"\x89PNG") {
            "image/png".to_string()
        } else if !art_bytes.is_empty() {
            "image/jpeg".to_string()
        } else {
            String::new()
        };

        let snap = RemotePcStatusSnapshot {
            pc_name: detect_pc_name(),
            track_title: self.media.title.clone(),
            track_artist: self.media.artist.clone(),
            is_playing: self.media.is_playing,
            has_media: self.media.has_session && !self.media.title.trim().is_empty(),
            volume_pct: (self.volume.level.clamp(0.0, 1.0) * 100.0).round() as u32,
            muted: self.volume.muted,
            ambient_rgb: [
                (self.ambient_r.value.clamp(0.0, 1.0) * 255.0).round() as u8,
                (self.ambient_g.value.clamp(0.0, 1.0) * 255.0).round() as u8,
                (self.ambient_b.value.clamp(0.0, 1.0) * 255.0).round() as u8,
            ],
            sessions: self.media.sessions.clone(),
            tunnel_url: crate::widgets::phone_drop::current_cloudflare_tunnel_url(),
            battery_pct: if bat.has_battery { bat.percent } else { self.battery.percent },
            battery_charging: if bat.has_battery { bat.charging } else { self.battery.charging },
            has_battery: bat.has_battery || self.battery.has_battery,
            focus_dnd: self.deep_focus_active,
            clipboard_items,
            focus,
            album_art_bytes: art_bytes,
            album_art_mime: art_mime,
        };
        if let Ok(mut g) = self.phone_remote_status.lock() {
            *g = snap;
        }
    }

    pub fn trigger_find_my_phone(&mut self, hwnd: windows::Win32::Foundation::HWND) {
        if let Some((dev, tok)) = self.require_paired_phone(hwnd) {
            let name = dev.phone_name.clone();
            spawn_ring_phone(
                hwnd,
                dev,
                tok,
                self.phone_continuity_mailbox.clone(),
            );
            self.set_status(format!("Ringing {name} (Find My Phone)..."));
            self.dirty = true;
        }
    }

    pub fn share_shelf_file_phone(&mut self, hwnd: windows::Win32::Foundation::HWND, idx: usize) {
        let item = match self.shelf.items.get(idx).cloned() {
            Some(it) => it,
            None => return,
        };
        self.send_files_to_paired_phone(hwnd, vec![item.path]);
    }

    pub fn wake_collapsed(&mut self) {
        if self.lifecycle == NotchLifecycle::Hidden || self.lifecycle == NotchLifecycle::EyesPeek {
            let from_hidden = self.lifecycle == NotchLifecycle::Hidden;
            logger::event(&format!(
                "Lifecycle: {:?} -> Collapsed (hover={}, drag={}, hud={:?}, lyrics_playing={}, notif={}, rec={})",
                self.lifecycle,
                self.mouse_inside_notch,
                self.drag_hover,
                self.hud_kind,
                self.config.lyrics_mode && self.media.has_session && self.media.is_playing,
                self.active_notification.is_some(),
                self.rec_state.active
            ));
            self.lifecycle = NotchLifecycle::Collapsed;
            self.eyes_peek_isolated = false;
            self.droplet_dir_opening = true;
            if from_hidden && self.config.motion_preset != MotionPreset::ReducedMotion {
                self.droplet_y_scale.impulse(0.75);
                self.droplet_stretch.snap(0.22);
                self.droplet_stretch.set_target(0.0);
            }
            self.last_auto_hide_blocker = None;
            self.last_peek_blocker = None;
            self.mascot_eyes.sleep_t.set_target(0.0);
            self.mascot_eyes.happy_squint_t.set_target(0.0);
            self.mascot_eyes.wake_perk_t.snap(1.0);
            self.mascot_eyes.wake_perk_t.set_target(0.0);
            self.mascot_eyes.last_activity_ms = get_tick_ms();
            if from_hidden && (self.mouse_inside_notch || self.hovered) {
                self.apply_magnetic_cursor_impulse(self.cursor_pos.0, self.cursor_pos.1, true);
            }
        }
        self.collapsed_since = None;
        self.collapsed_via_outside_click = false;
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn expand_page(&mut self, page: CarouselPage) {
        let resolved = if self.page_slot(page).is_some() {
            page
        } else {
            self.enabled_pages().into_iter().next().unwrap_or(CarouselPage::Music)
        };
        if self.lifecycle != NotchLifecycle::Expanded || self.active_page != resolved {
            logger::event(&format!("Notch expand -> page={}", resolved.label()));
        }
        let was_expanded = self.lifecycle == NotchLifecycle::Expanded;
        let page_changed = !was_expanded || self.active_page != resolved;
        if !was_expanded {
            self.play_ui_sound_kind(UiSoundKind::NotchExpand);
        } else if self.active_page != resolved {
            self.play_ui_sound_kind(UiSoundKind::TabSwitch);
        }
        self.lifecycle = NotchLifecycle::Expanded;
        self.eyes_peek_isolated = false;
        self.droplet_dir_opening = true;
        self.active_page = resolved;
        self.notif_reply_open = false;
        self.phone_notif_reply_open = false;
        self.hover_edge_pull_x.set_target(0.0);
        self.hover_edge_pull_y.set_target(0.0);
        if page_changed {
            if self.config.motion_preset == MotionPreset::ReducedMotion {
                self.content_sharpness_t.snap(1.0);
            } else {
                self.content_sharpness_t.snap(0.0);
                self.content_sharpness_t.set_target(1.0);
            }
        }
        if !was_expanded && (self.mouse_inside_notch || self.hovered) {
            self.apply_magnetic_cursor_impulse(self.cursor_pos.0, self.cursor_pos.1, false);
        }
        self.hovered = true;
        self.mouse_left_expanded_at = None;
        self.collapsed_since = None;
        self.collapsed_via_outside_click = false;
        self.ai_show_history_menu = false;
        self.ai_show_model_menu = false;
        self.app_volume_drawer_open = false;
        self.audio_output_popover_open = false;
        self.notif_inbox_open = false;
        self.inbox_reply_id = None;
        self.inbox_reply_text.clear();
        self.notch_resizing = false;
        self.notch_resize_preview_preset = None;
        self.mascot_eyes.last_activity_ms = get_tick_ms();
        if resolved == CarouselPage::Shelf
            && self.shelf_mode == ShelfMode::Phone
            && self.config.phone_drop.paired_device.is_some()
        {
            let now = get_tick_ms();
            if !self.phone_gallery_loading
                && (self.phone_gallery_items.is_empty()
                    || now.saturating_sub(self.phone_gallery_last_fetch_ms) > 25_000)
            {
                let hwnd = windows::Win32::Foundation::HWND(self.notch_hwnd_raw as _);
                if !hwnd.0.is_null() {
                    self.request_phone_gallery_refresh(hwnd);
                }
            }
        }
        if resolved != CarouselPage::Shelf {
            self.close_lightbox();
        }
        if resolved != CarouselPage::Ai {
            self.focused_field = FocusedField::None;
        }
        if resolved == CarouselPage::Music {
            self.maybe_fetch_lyrics(self.notch_hwnd_raw);
        }
        if let Some(slot) = self.page_slot(resolved) {
            let n = self.enabled_pages().len().max(1) as f32;
            let norm = slot as f32;
            if (self.page_pos.target.rem_euclid(n) - norm).abs() > 0.01 {
                self.set_carousel_target_shortest(resolved);
            }
        }
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn set_carousel_target_shortest(&mut self, page: CarouselPage) {
        let n = self.enabled_pages().len().max(1) as isize;
        let cur_i = self.page_pos.target.round() as isize;
        let cur_mod = cur_i.rem_euclid(n);
        let dst = self.page_slot(page).unwrap_or(0) as isize;
        let diff = (dst - cur_mod).rem_euclid(n);
        let signed = if diff * 2 > n { diff - n } else { diff };
        self.page_pos.set_target((cur_i + signed) as f32);
    }

    pub fn collapse_to_pill(&mut self) {
        self.collapse_to_pill_at(get_tick_ms());
    }

    pub fn collapse_to_pill_at(&mut self, now: u64) {
        if self.lifecycle == NotchLifecycle::Expanded {
            logger::event(&format!(
                "Lifecycle: Expanded -> Collapsed (auto-collapse, hide_delay={:.1}s, media_playing={}, lyrics_mode={})",
                self.config.hide_delay_secs, self.media.is_playing, self.config.lyrics_mode
            ));
        }
        self.lifecycle = NotchLifecycle::Collapsed;
        self.last_auto_hide_blocker = None;
        self.pinned = false;
        self.webcam_overlay_open = false;
        self.vol_popover_open = false;
        self.vol_popover_hover = false;
        self.dock_hover = false;
        self.focused_field = FocusedField::None;
        self.mouse_left_expanded_at = None;
        self.collapsed_via_outside_click = false;
        self.collapsed_since = Some(now);
        self.ai_show_history_menu = false;
        self.ai_show_model_menu = false;
        self.app_volume_drawer_open = false;
        self.audio_output_popover_open = false;
        self.notif_inbox_open = false;
        self.inbox_reply_id = None;
        self.inbox_reply_text.clear();
        self.notch_resizing = false;
        self.notch_resize_preview_preset = None;
        if let Some(mut srv) = self.phone_drop_server.take() {
            srv.stop_now();
        }
        self.close_lightbox();
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn collapse_from_outside_click(&mut self) {
        if self.lifecycle == NotchLifecycle::Expanded {
            logger::event(&format!(
                "Lifecycle: Expanded -> Collapsed (outside click, outside_hide_delay={:.1}s, media_playing={}, lyrics_mode={})",
                self.config.outside_click_hide_delay_secs, self.media.is_playing, self.config.lyrics_mode
            ));
        }
        self.lifecycle = NotchLifecycle::Collapsed;
        self.last_auto_hide_blocker = None;
        self.pinned = false;
        self.hovered = false;
        self.mouse_inside_notch = false;
        self.release_edge_pull(false);
        self.edge_bulge_x.snap(0.0);
        self.edge_bulge_y.snap(0.0);
        self.edge_ripple_amp.snap(0.0);
        self.webcam_overlay_open = false;
        self.vol_popover_open = false;
        self.vol_popover_hover = false;
        self.dock_hover = false;
        self.focused_field = FocusedField::None;
        self.mouse_left_expanded_at = None;
        self.collapsed_via_outside_click = true;
        self.collapsed_since = Some(get_tick_ms());
        self.ai_show_history_menu = false;
        self.ai_show_model_menu = false;
        self.app_volume_drawer_open = false;
        self.audio_output_popover_open = false;
        self.notif_inbox_open = false;
        self.inbox_reply_id = None;
        self.inbox_reply_text.clear();
        self.notch_resizing = false;
        self.notch_resize_preview_preset = None;
        if let Some(mut srv) = self.phone_drop_server.take() {
            srv.stop_now();
        }
        self.close_lightbox();
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn hide_offscreen_at(&mut self, now: u64) {
        let was_eyes_peek = self.lifecycle == NotchLifecycle::EyesPeek;
        if self.lifecycle != NotchLifecycle::Hidden {
            logger::event(&format!(
                "Lifecycle: {:?} -> Hidden (next_peek_in={:.1}s, media_playing={}, lyrics_mode={})",
                self.lifecycle,
                self.config.mascot_peek_interval_secs.clamp(5.0, 300.0),
                self.media.is_playing,
                self.config.lyrics_mode
            ));
        }
        self.lifecycle = NotchLifecycle::Hidden;
        self.eyes_peek_isolated = was_eyes_peek;
        self.droplet_dir_opening = false;
        if self.config.motion_preset != MotionPreset::ReducedMotion {
            self.mag_pull_y.impulse(-60.0);
            // Smooth liquid water-droplet upward suction into top bezel (elongated neck, no fade)
            self.droplet_y_scale.impulse(0.62);
            self.droplet_stretch.impulse(0.42);
        }
        self.last_auto_hide_blocker = None;
        self.last_peek_blocker = None;
        self.peek_next_ms =
            now + (self.config.mascot_peek_interval_secs.clamp(5.0, 300.0) * 1000.0) as u64;
        self.hovered = false;
        self.mouse_inside_notch = false;
        self.release_edge_pull(false);
        self.edge_bulge_x.snap(0.0);
        self.edge_bulge_y.snap(0.0);
        self.edge_ripple_amp.snap(0.0);
        self.webcam_overlay_open = false;
        self.vol_popover_open = false;
        self.vol_popover_hover = false;
        self.dock_hover = false;
        self.mouse_left_expanded_at = None;
        self.collapsed_since = None;
        self.collapsed_via_outside_click = false;
        self.focused_field = FocusedField::None;
        self.ai_show_history_menu = false;
        self.ai_show_model_menu = false;
        self.app_volume_drawer_open = false;
        self.audio_output_popover_open = false;
        self.notif_inbox_open = false;
        self.inbox_reply_id = None;
        self.inbox_reply_text.clear();
        self.notch_resizing = false;
        self.notch_resize_preview_preset = None;
        self.mascot_eyes.sleep_t.set_target(0.0);
        self.mascot_eyes.gaze_x.set_target(0.0);
        self.mascot_eyes.gaze_y.set_target(0.0);
        self.mascot_eyes.wake_perk_t.set_target(0.0);
        self.mascot_eyes.happy_squint_t.set_target(0.0);
        self.hovered_shelf_key = None;
        self.close_lightbox();
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn request_phone_gallery_refresh(&mut self, hwnd: windows::Win32::Foundation::HWND) {
        let Some(dev) = self.config.phone_drop.paired_device.clone() else {
            self.phone_gallery_error = Some("Pair your Android phone in Settings -> Phone Drop".into());
            return;
        };
        if self.phone_gallery_loading {
            return;
        }
        self.phone_gallery_loading = true;
        self.phone_gallery_error = None;
        self.phone_gallery_last_fetch_ms = get_tick_ms();
        spawn_fetch_phone_gallery(
            hwnd,
            dev,
            self.config.phone_drop.pair_token.clone(),
            self.phone_gallery_mailbox.clone(),
        );
        self.dirty = true;
    }

    pub fn open_lightbox(&mut self, hwnd: windows::Win32::Foundation::HWND, target: LightboxTarget) {
        self.media_preview.close();
        self.pdf_preview.clear();
        self.text_preview.clear();
        self.text_preview_title.clear();
        self.lightbox_scroll = 0.0;
        self.lightbox_max_scroll = 0.0;

        match &target {
            LightboxTarget::Clipboard(id) => {
                self.selected_clip_id = Some(*id);
                if let Some(entry) = self.clipboard_history.items.iter().find(|e| e.id == *id).cloned() {
                    if let ClipboardPayload::Text(t) = entry.payload {
                        self.text_preview = t;
                        self.text_preview_title = format!("Clipboard Text  ·  {}", entry.time_label);
                    }
                }
            }
            LightboxTarget::Shelf(idx) => {
                self.selected_shelf_idx = Some(*idx);
                if let Some(item) = self.shelf.items.get(*idx).cloned() {
                    match classify_preview_path(&item.path) {
                        PreviewKind::Image => {}
                        PreviewKind::Video => self.media_preview.open(hwnd, &item.path, true),
                        PreviewKind::Audio => self.media_preview.open(hwnd, &item.path, false),
                        PreviewKind::Pdf => self.pdf_preview.request_page(hwnd, item.path.clone(), 0),
                        PreviewKind::TextCode => {
                            let bytes = std::fs::read(&item.path).unwrap_or_default();
                            let cap = bytes.len().min(256 * 1024);
                            self.text_preview = String::from_utf8_lossy(&bytes[..cap]).into_owned();
                            self.text_preview_title = format!("{}  ·  {}", item.name, item.formatted_size());
                        }
                        PreviewKind::Unsupported => {
                            self.text_preview_title = format!("{}  ·  {}", item.name, item.formatted_size());
                            self.text_preview = format!(
                                "No inline preview available for .{}.\n\nPath: {}\n\nClick \"Open App\" below to launch in default Windows application.",
                                item.ext,
                                item.path.display()
                            );
                        }
                    }
                }
            }
            LightboxTarget::PhonePhoto(path) => {
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Phone Photo");
                self.text_preview_title = format!("Phone Photo · {name}");
            }
        }
        self.last_lightbox_target = Some(target.clone());
        self.lightbox_target = Some(target);
        self.lightbox_t.set_target(1.0);
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn close_lightbox(&mut self) {
        self.media_preview.close();
        self.pdf_preview.clear();
        self.text_preview.clear();
        self.text_preview_title.clear();
        self.lightbox_scroll = 0.0;
        self.lightbox_max_scroll = 0.0;
        self.dragging_preview_seek = false;
        self.dragging_preview_vol = false;
        self.lightbox_target = None;
        self.lightbox_t.set_target(0.0);
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn run_instant_quick_ai(&mut self, hwnd: windows::Win32::Foundation::HWND, selected: String) {
        let prompt = self.config.ai_quick_action_mode.build_prompt(selected.trim());
        self.expand_page(CarouselPage::Ai);
        self.focused_field = FocusedField::AiPrompt;
        self.ai_prompt = prompt;
        self.ai_attachments.clear();
        self.dispatch_gemini_request(hwnd);
        self.recompute_targets();
        self.dirty = true;
    }

    fn set_auto_hide_blocker(&mut self, stage: &str, reason: Option<&'static str>) {
        if self.last_auto_hide_blocker != reason {
            match reason {
                Some(r) => logger::event(&format!("[auto-hide] {stage} held visible: blocker={r}")),
                None => {
                    if let Some(prev) = self.last_auto_hide_blocker {
                        logger::event(&format!(
                            "[auto-hide] {stage} blocker cleared: prev={prev}"
                        ));
                    }
                }
            }
            self.last_auto_hide_blocker = reason;
        }
    }

    fn set_peek_blocker(&mut self, reason: Option<&'static str>) {
        if self.last_peek_blocker != reason {
            match reason {
                Some(r) => logger::event(&format!("[mascot-peek] waiting/blocked: reason={r}")),
                None => {
                    if let Some(prev) = self.last_peek_blocker {
                        logger::event(&format!("[mascot-peek] blocker cleared: prev={prev}"));
                    }
                }
            }
            self.last_peek_blocker = reason;
        }
    }

    /// Evaluates auto-collapse and auto-hide timers. Returns `true` if lifecycle transitioned.
    pub fn evaluate_auto_hide(&mut self, now: u64) -> bool {
        let expanded_blocker: Option<&'static str> = if self.mouse_inside_notch {
            Some("mouse_inside_notch")
        } else if self.drag_hover || self.drag_overlay_t.value > 0.08 {
            Some("drag_hover")
        } else if self.pinned {
            Some("pinned")
        } else if self.focused_field != FocusedField::None {
            Some("focused_input")
        } else if self.ai_busy {
            Some("ai_busy")
        } else if self.voice_visual.active {
            Some("voice_recording")
        } else if self.ai_show_history_menu {
            Some("ai_history_menu")
        } else if self.ai_show_model_menu {
            Some("ai_model_menu")
        } else if self.lightbox_target.is_some() {
            Some("lightbox_open")
        } else if self.webcam_overlay_open {
            Some("webcam_overlay")
        } else if self.active_page == CarouselPage::Mirror {
            Some("mirror_tab_active")
        } else if crate::win32::snip::is_snip_active() {
            Some("snip_active")
        } else {
            None
        };

        // Strict rule: playing or paused media NEVER keeps Collapsed visible unless Synced Lyrics
        // mode is explicitly ON and audio is actively playing. Ongoing monitored processes (e.g.
        // agy/cargo) decorate the pill while visible but must not block auto-hide; only the brief
        // completion banner (4.5s) holds it up transiently.
        let lyrics_playing = self.config.lyrics_mode && self.media.has_session && self.media.is_playing;
        let proc_banner_active = self.config.process_monitor_enabled
            && self
                .process_monitor
                .finished_banner
                .is_some_and(|(_, _, exp)| now < exp);

        let rec_banner_active = self.rec_countdown_until_ms.is_some()
            || self.rec_banner_until_ms.is_some_and(|until| now < until);

        let pill_blocker: Option<&'static str> = if self.mouse_inside_notch {
            Some("mouse_inside_notch")
        } else if self.drag_hover {
            Some("drag_hover")
        } else if self.notif_reply_open
            || self.phone_notif_reply_open
            || self.focused_field == FocusedField::NotificationReply
        {
            Some("notif_reply_open")
        } else if self.dictation_active || self.dictation_processing {
            Some("dictation_active")
        } else if self.is_hud_active(now) {
            Some("hud_active")
        } else if self.has_prayer_reminder(now) {
            Some("prayer_reminder")
        } else if self.has_active_notification(now) {
            Some("active_notification")
        } else if rec_banner_active {
            Some("screen_recording_banner")
        } else if self.phone_progress_snap.active {
            Some("phone_transfer_active")
        } else if proc_banner_active {
            Some("process_finished_banner")
        } else if self.live_state.active {
            Some("gemini_live_active")
        } else if lyrics_playing {
            Some("lyrics_mode_playing")
        } else {
            None
        };

        match self.lifecycle {
            NotchLifecycle::Expanded => {
                if let Some(reason) = expanded_blocker {
                    self.set_auto_hide_blocker("Expanded", Some(reason));
                    self.mouse_left_expanded_at = None;
                    return false;
                }
                self.set_auto_hide_blocker("Expanded", None);
                let delay_secs = self.config.collapse_delay_secs.clamp(0.5, 60.0);
                let left_at = match self.mouse_left_expanded_at {
                    Some(t) => t,
                    None => {
                        self.mouse_left_expanded_at = Some(now);
                        logger::event(&format!(
                            "[auto-hide] Expanded -> Collapse timer started ({delay_secs:.1}s, media_playing={}, lyrics_mode={})",
                            self.media.is_playing, self.config.lyrics_mode
                        ));
                        return false;
                    }
                };
                let delay_ms = (delay_secs * 1000.0) as u64;
                if now.saturating_sub(left_at) >= delay_ms {
                    self.collapse_to_pill_at(now);
                    return true;
                }
            }
            NotchLifecycle::Collapsed => {
                if let Some(reason) = pill_blocker {
                    self.set_auto_hide_blocker("Collapsed", Some(reason));
                    self.collapsed_since = None;
                    return false;
                }
                self.set_auto_hide_blocker("Collapsed", None);
                let target_secs = if self.collapsed_via_outside_click {
                    self.config.outside_click_hide_delay_secs.clamp(0.3, 60.0)
                } else {
                    self.config.hide_delay_secs.clamp(0.5, 60.0)
                };
                let since = match self.collapsed_since {
                    Some(t) => t,
                    None => {
                        self.collapsed_since = Some(now);
                        logger::event(&format!(
                            "[auto-hide] Collapsed -> Hidden timer started ({target_secs:.1}s, outside_click={}, media_playing={}, lyrics_mode={})",
                            self.collapsed_via_outside_click, self.media.is_playing, self.config.lyrics_mode
                        ));
                        return false;
                    }
                };
                let delay_ms = (target_secs * 1000.0) as u64;
                if now.saturating_sub(since) >= delay_ms {
                    self.hide_offscreen_at(now);
                    return true;
                }
            }
            NotchLifecycle::EyesPeek => {
                if lyrics_playing
                    || self.has_prayer_reminder(now)
                    || self.has_active_notification(now)
                    || rec_banner_active
                    || self.is_hud_active(now)
                    || self.drag_hover
                    || self.mouse_inside_notch
                {
                    self.wake_collapsed();
                    return true;
                }
                let dur_ms = (self.config.mascot_peek_duration_secs.clamp(1.0, 15.0) * 1000.0) as u64;
                let ceiling_ms = dur_ms + 1_200;
                let elapsed_peek = now.saturating_sub(self.peek_started_ms);
                let active_done = now >= self.mascot_eyes.expression_timer_ms;
                if elapsed_peek >= ceiling_ms || (elapsed_peek >= dur_ms && active_done) {
                    self.hide_offscreen_at(now);
                    return true;
                }
            }
            NotchLifecycle::Hidden => {
                if lyrics_playing
                    || self.has_prayer_reminder(now)
                    || self.has_active_notification(now)
                    || rec_banner_active
                    || self.is_hud_active(now)
                    || self.drag_hover
                {
                    self.wake_collapsed();
                    return true;
                }
                let peek_blocker: Option<&'static str> = if !self.config.mascot_eyes_enabled {
                    Some("mascot_eyes_disabled")
                } else if !self.config.mascot_peek_enabled {
                    Some("mascot_peek_disabled")
                } else if self.fullscreen_hidden {
                    Some("fullscreen_hidden")
                } else if self.ai_busy {
                    Some("ai_busy")
                } else if self.voice_visual.active {
                    Some("voice_recording")
                } else {
                    None
                };
                self.set_peek_blocker(peek_blocker);
                if peek_blocker.is_none() && now >= self.peek_next_ms {
                    self.trigger_eyes_peek(now);
                    return true;
                }
            }
        }
        false
    }

    /// Returns the unified `(width, height)` in base DIPs shared across ALL expanded tabs.
    pub fn unified_expanded_dims(&self) -> (f32, f32) {
        let active_preset = self
            .notch_resize_preview_preset
            .unwrap_or(self.config.expanded_size_preset);
        let (pw, ph) = match active_preset {
            ExpandedSizePreset::Compact => (570.0_f32, 288.0_f32),
            ExpandedSizePreset::Standard => (660.0_f32, 340.0_f32),
            ExpandedSizePreset::Spacious => (740.0_f32, 404.0_f32),
        };
        if self.notch_resize_preview_preset.is_some() {
            return (pw, ph);
        }
        let w = if self.config.expanded_width_override >= 420.0 {
            self.config.expanded_width_override.clamp(420.0, 920.0)
        } else {
            pw
        };
        let h = if self.config.expanded_height_override >= 180.0 {
            self.config.expanded_height_override.clamp(180.0, 480.0)
        } else {
            ph
        };
        (w, h)
    }

    pub fn recompute_targets(&mut self) {
        self.update_side_island_targets();
        let s = self.effective_scale();
        let ws = self.config.notch_width_scale.clamp(0.85, 1.25);
        let cr = self.config.corner_roundness.clamp(0.65, 1.35);
        let now = get_tick_ms();
        let has_prayer_banner = self.has_prayer_reminder(now);
        let has_notif = self.has_active_notification(now);
        let hud_active = self.is_hud_active(now);
        let floating_lyrics = self.is_floating_lyrics_pill(now);
        let activities = self.live_activities(now);

        let (vis, tw, th, te, tb, tex) = if matches!(
            self.monitor_switch_phase,
            MonitorSwitchPhase::PullingUp { .. }
        ) {
            (0.0, 56.0 * s, 10.0 * s, 5.0 * s, 20.0 * s, 0.0)
        } else {
            match self.lifecycle {
                NotchLifecycle::Hidden => (0.0, 28.0 * s, 2.0 * s, 2.0 * s, 14.0 * s, 0.0),
                NotchLifecycle::EyesPeek => {
                    let es = self.config.mascot_eye_size.clamp(0.6, 1.6);
                    let peek_w = 92.0 + (es - 1.0).max(0.0) * 24.0;
                    let peek_h = 34.0 + (es - 1.0).max(0.0) * 8.0;
                    (1.0, peek_w * s * ws, peek_h * s, 10.0 * s, 16.0 * s * cr, 0.0)
                }
                NotchLifecycle::Expanded => {
                    let (ew, eh) = self.unified_expanded_dims();
                    (1.0, ew * s * ws, eh * s, 14.0 * s, 26.0 * s * cr, 1.0)
                }
                NotchLifecycle::Collapsed => {
                    if self.drag_hover {
                        (1.0, 340.0 * s * ws, 52.0 * s, 12.0 * s, 20.0 * s * cr, 0.0)
                    } else if has_prayer_banner {
                        (1.0, 348.0 * s * ws, 44.0 * s, 11.0 * s, 18.0 * s * cr, 0.0)
                    } else if has_notif {
                        if self.notif_reply_open {
                            (1.0, 396.0 * s * ws, 78.0 * s, 12.0 * s, 20.0 * s * cr, 0.0)
                        } else {
                            (1.0, 344.0 * s * ws, 44.0 * s, 11.0 * s, 18.0 * s * cr, 0.0)
                        }
                    } else if hud_active {
                        let hud_w = match self.hud_kind {
                            Some(HudKind::KeyboardLayout) => 274.0,
                            Some(HudKind::CapsLock) => 242.0,
                            Some(HudKind::DeviceEvent) => {
                                if self.device_event.as_ref().is_some_and(|e| {
                                    matches!(
                                        e.kind,
                                        crate::widgets::hud_monitors::DeviceKind::WiredPhone
                                    )
                                }) {
                                    356.0
                                } else {
                                    340.0
                                }
                            }
                            Some(HudKind::OcrCopied) => 316.0,
                            Some(HudKind::TrackChange) => 334.0,
                            Some(HudKind::DailyGlance) => 428.0,
                            Some(HudKind::Dictation) => 340.0,
                            Some(HudKind::PhoneTransfer) => 418.0,
                            Some(HudKind::PhoneContinuity) => {
                                if self.phone_notif_reply_open {
                                    408.0
                                } else {
                                    396.0
                                }
                            }
                            _ => 296.0,
                        };
                        let hud_h = match self.hud_kind {
                            Some(HudKind::PhoneContinuity) if self.phone_notif_reply_open => 82.0,
                            Some(HudKind::PhoneTransfer) => 50.0,
                            Some(HudKind::DeviceEvent) => 48.0,
                            Some(HudKind::PhoneContinuity) | Some(HudKind::TrackChange) => 46.0,
                            _ => 42.0,
                        };
                        (1.0, hud_w * s * ws, hud_h * s, 11.0 * s, 18.0 * s * cr, 0.0)
                    } else if floating_lyrics {
                        (
                            1.0,
                            (self.float_lyric_target_w * s * ws).clamp(240.0 * s, 560.0 * s),
                            36.0 * s,
                            11.0 * s,
                            17.0 * s * cr,
                            0.0,
                        )
                    } else {
                        let proc_active = self.config.process_monitor_enabled
                            && (self.process_monitor.active.is_some()
                                || self
                                    .process_monitor
                                    .finished_banner
                                    .is_some_and(|(_, _, exp)| now < exp));
                        let base_w = if self.media.has_session && self.media.is_playing {
                            if self.config.show_prayer_in_idle_pill {
                                284.0
                            } else {
                                248.0
                            }
                        } else if self.rec_countdown_until_ms.is_some() {
                            236.0
                        } else if self.rec_state.active {
                            282.0
                        } else if self.live_state.active {
                            304.0
                        } else if self.media.has_session {
                            if self.config.show_prayer_in_idle_pill {
                                284.0
                            } else {
                                248.0
                            }
                        } else if proc_active {
                            246.0
                        } else if (self.config.show_telemetry_pill || self.config.show_system_monitor)
                            && self.system_stats.is_some()
                        {
                            if self.config.show_telemetry_pill {
                                352.0
                            } else if self.config.show_network_in_monitor {
                                320.0
                            } else {
                                256.0
                            }
                        } else if self.config.show_prayer_in_idle_pill {
                            252.0
                        } else {
                            204.0
                        };
                        if self.hovered || self.mouse_inside_notch {
                            (1.0, (base_w + 16.0) * s * ws, 38.0 * s, 11.0 * s, 17.0 * s * cr, 0.0)
                        } else {
                            (1.0, base_w * s * ws, 34.0 * s, 10.0 * s, 16.0 * s * cr, 0.0)
                        }
                    }
                }
            }
        };

        let show_split = self.lifecycle == NotchLifecycle::Collapsed
            && !self.drag_hover
            && !has_prayer_banner
            && !has_notif
            && !hud_active
            && !floating_lyrics
            && activities.len() >= 2;
        self.split_gap_t.set_target(if show_split { 1.0 } else { 0.0 });
        self.dock_t.set_target(
            if self.lifecycle == NotchLifecycle::Expanded
                && self.dock_hover
                && self.lightbox_target.is_none()
                && !self.webcam_overlay_open
            {
                1.0
            } else {
                0.0
            },
        );
        self.vol_popover_t.set_target(
            if self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Music
                && (self.vol_popover_open || self.vol_popover_hover || self.dragging_volume)
            {
                1.0
            } else {
                0.0
            },
        );
        self.art_scale.set_target(if self.media.has_session && self.media.is_playing {
            1.0
        } else {
            0.92
        });
        self.cursor_glow_t.set_target(0.0);

        self.visibility_t.set_target(vis);
        self.pill_w.set_target(tw);
        self.pill_h.set_target(th);
        self.ear_r.set_target(te);
        self.bottom_r.set_target(tb);
        self.expand_t.set_target(tex);

        // Calibrated Liquid Water-Droplet & Dynamic Island spring curves:
        // Opening/appearing gets juicy underdamped water-droplet bounce; hiding sucks crisp up into bezel
        let spd = self.config.spring_speed_scale.clamp(0.5, 2.0);
        let opening_or_expanding = self.lifecycle == NotchLifecycle::Expanded
            || (self.lifecycle != NotchLifecycle::Hidden && vis > 0.5);
        let (omega, zeta) = match self.config.motion_preset {
            MotionPreset::ReducedMotion => (28.0, 1.0),
            MotionPreset::Snappy => if opening_or_expanding { (20.0, 0.70) } else { (22.0, 0.88) },
            MotionPreset::Silky => if opening_or_expanding { (15.5, 0.68) } else { (17.5, 0.85) },
            MotionPreset::FluidIos => if opening_or_expanding { (17.5, 0.68) } else { (19.5, 0.86) },
        };
        let eff_omega = omega * spd.sqrt();
        let drop_zeta: f32 = if opening_or_expanding && self.config.motion_preset != MotionPreset::ReducedMotion {
            (zeta - 0.04_f32).clamp(0.62, 0.95)
        } else {
            0.90
        };
        self.pill_w.tune_freq_damping(eff_omega, drop_zeta);
        self.pill_h.tune_freq_damping(eff_omega * 1.06, drop_zeta);
        self.expand_t.tune_freq_damping(eff_omega, zeta);
        self.visibility_t.tune_freq_damping(
            if opening_or_expanding { eff_omega * 1.10 } else { eff_omega * 1.18 },
            if opening_or_expanding { drop_zeta } else { 0.88 },
        );
        self.ear_r.tune_freq_damping(eff_omega, zeta);
        self.bottom_r.tune_freq_damping(eff_omega, zeta);
        self.dock_t.tune_freq_damping(12.0 * spd.sqrt(), 0.80);
        self.edge_bulge_x.tune_freq_damping(22.0 * spd.sqrt(), 0.55);
        self.edge_bulge_y.tune_freq_damping(22.0 * spd.sqrt(), 0.55);
        self.edge_ripple_amp.tune_freq_damping(12.0 * spd.sqrt(), 0.48);
        self.vol_popover_t.tune_freq_damping(18.0 * spd.sqrt(), 0.74);
        self.model_menu_t
            .set_target(if self.ai_show_model_menu { 1.0 } else { 0.0 });
        self.history_menu_t
            .set_target(if self.ai_show_history_menu { 1.0 } else { 0.0 });
        let glow_active = self.dictation_active
            || self.dictation_processing
            || self.voice_visual.active
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Ai
                && self.ai_busy);
        self.edge_glow_t
            .set_target(if glow_active { 1.0 } else { 0.0 });
        self.hover_edge_pull_x.set_target(0.0);
        self.hover_edge_pull_y.set_target(0.0);
        if matches!(self.lifecycle, NotchLifecycle::Hidden | NotchLifecycle::EyesPeek) {
            self.release_edge_pull(false);
        }
        self.lyrics_morph_t
            .set_target(if self.config.lyrics_mode { 1.0 } else { 0.0 });
        self.hover_t
            .set_target(if self.hovered || self.mouse_inside_notch || self.drag_hover {
                1.0
            } else {
                0.0
            });
        self.volume_bar_t.set_target(if self.volume.muted {
            0.0
        } else {
            self.volume.level
        });
        self.brightness_bar_t
            .set_target((self.brightness_level as f32 / 100.0).clamp(0.0, 1.0));
        self.drag_overlay_t
            .set_target(if self.drag_hover { 1.0 } else { 0.0 });
        let is_eyes_isolated = self.lifecycle == NotchLifecycle::EyesPeek
            || (self.lifecycle == NotchLifecycle::Hidden && self.eyes_peek_isolated);
        let ambient_mul = self.config.ambient_glow_strength.clamp(0.0, 1.5);
        self.ambient_alpha.set_target(if !is_eyes_isolated && ambient_mul > 0.01 && self.media.has_session {
            let base = if self.media.is_playing { 1.0 } else { 0.45 };
            (base * ambient_mul).min(1.5)
        } else {
            0.0
        });
    }

    pub fn should_animate(&self) -> bool {
        if self.fullscreen_hidden {
            return false;
        }
        let springs_moving = !self.pill_w.is_settled()
            || !self.pill_h.is_settled()
            || !self.expand_t.is_settled()
            || !self.visibility_t.is_settled()
            || !self.page_pos.is_settled()
            || !self.lyrics_morph_t.is_settled()
            || !self.ear_r.is_settled()
            || !self.bottom_r.is_settled()
            || !self.hover_t.is_settled()
            || !self.volume_bar_t.is_settled()
            || !self.brightness_bar_t.is_settled()
            || !self.mute_shake_t.is_settled()
            || !self.drag_overlay_t.is_settled()
            || !self.shelf_drop_bounce_t.is_settled()
            || self.focus_timer_running
            || !self.lyrics_scroll.is_settled()
            || !self.lyric_line_t.is_settled()
            || !self.float_lyric_t.is_settled()
            || !self.ambient_r.is_settled()
            || !self.ambient_g.is_settled()
            || !self.ambient_b.is_settled()
            || !self.ambient_alpha.is_settled()
            || !self.droplet_stretch.is_settled()
            || !self.droplet_y_scale.is_settled()
            || !self.dock_t.is_settled()
            || !self.vol_popover_t.is_settled()
            || !self.art_scale.is_settled()
            || !self.cursor_glow_t.is_settled()
            || !self.split_gap_t.is_settled()
            || !self.mag_pull_x.is_settled()
            || !self.mag_pull_y.is_settled()
            || !self.press_recoil_t.is_settled()
            || !self.seg_shelf_t.is_settled()
            || !self.toast_pill_t.is_settled()
            || !self.side_rec.is_settled()
            || !self.side_focus.is_settled()
            || self.side_rec_active()
            || self.side_focus_active()
            || !self.hover_edge_pull_x.is_settled()
            || !self.hover_edge_pull_y.is_settled()
            || !self.edge_bulge_x.is_settled()
            || !self.edge_bulge_y.is_settled()
            || !self.edge_ripple_amp.is_settled()
            || self.pinch_drop_active
            || self.has_active_odometer()
            || !self.expand_origin_x.is_settled()
            || !self.expand_origin_y.is_settled()
            || !self.expand_bias_x.is_settled()
            || !self.expand_lead_pull.is_settled()
            || !self.expand_trail_pull.is_settled()
            || !self.touch_ripple_t.is_settled()
            || !self.model_menu_t.is_settled()
            || !self.history_menu_t.is_settled()
            || !self.content_sharpness_t.is_settled()
            || !self.art_crossfade_t.is_settled()
            || !self.edge_glow_t.is_settled()
            || !self.pill_trans_t.is_settled()
            || !self.expanded_sub_trans_t.is_settled()
            || !self.kbd_flip_t.is_settled()
            || !self.update_pill_t.is_settled()
            || !self.app_mixer_t.is_settled()
            || !self.audio_output_t.is_settled()
            || !self.notif_inbox_t.is_settled()
            || !self.onboarding_step_t.is_settled()
            || !self.focus_mixer_strip_t.is_settled()
            || self.notch_resizing
            || self.app_volume_drawer_open
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Music
                && self.config.lyrics_mode
                && self.media.has_session
                && self.current_lyrics.state == LyricsState::Loading)
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Shelf
                && self.shelf_mode == ShelfMode::Phone
                && self.phone_gallery_loading)
            || self.page_worm_stretch.abs() > 0.005
            || self.page_worm_vel.abs() > 0.005
            || get_tick_ms() < self.ai_copied_code_flash_ms
            || self.pill_trans_active
            || self.vol_rubber_band.abs() > 0.002
            || self.focus_vol_rubber_band.abs() > 0.002
            || self.seek_rubber_band.abs() > 0.002
            || self.ai_scroll_overscroll.abs() > 0.1
            || self.shelf_scroll_overscroll.abs() > 0.1
            || !self.mascot_eyes.sleep_t.is_settled()
            || !self.mascot_eyes.gaze_x.is_settled()
            || !self.mascot_eyes.gaze_y.is_settled()
            || !self.mascot_eyes.wake_perk_t.is_settled()
            || !self.mascot_eyes.happy_squint_t.is_settled()
            || self.mascot_eyes.wink_t > 0.005
            || self.mascot_eyes.blink_active
            || !self.lightbox_t.is_settled()
            || !matches!(self.monitor_switch_phase, MonitorSwitchPhase::Idle)
            || !self.control_anims.is_empty()
            || !self.shelf_card_anims.is_empty()
            || self.has_active_odometer()
            || self.live_state.active;

        // When completely hidden & settled, stop the render loop so idle CPU drops to ~0%.
        if self.lifecycle == NotchLifecycle::Hidden && !springs_moving && !self.dirty {
            return false;
        }

        let now = get_tick_ms();
        let visible_now = self.visibility_t.value > 0.02;
        let reduced = self.config.motion_preset == MotionPreset::ReducedMotion;
        let media_visible = self.lifecycle == NotchLifecycle::Collapsed
            || self.config.lyrics_mode
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Music
                && !self.webcam_overlay_open);
        let live_media_anim = !reduced
            && visible_now
            && self.media.has_session
            && self.media.is_playing
            && media_visible
            && (self.lifecycle != NotchLifecycle::Collapsed || !self.drag_hover);
        let live_mascot_anim = !reduced
            && visible_now
            && self.config.mascot_eyes_enabled
            && (self.lifecycle == NotchLifecycle::EyesPeek
                || (self.lifecycle == NotchLifecycle::Collapsed
                    && !self.media.has_session
                    && !self.rec_state.active
                    && !self.drag_hover
                    && !self.is_hud_active(now)
                    && !self.has_prayer_reminder(now)
                    && !self.has_active_notification(now)));
        let live_ai_anim = self.ai_busy
            || self.voice_visual.active
            || self.dictation_active
            || self.dictation_processing;
        let live_proc_anim = self.config.process_monitor_enabled
            && visible_now
            && self.process_monitor.active.is_some();
        let live_rec_anim = (visible_now && self.rec_state.active)
            || self.rec_countdown_until_ms.is_some()
            || self.rec_banner_until_ms.is_some_and(|u| now < u);
        let live_tts_anim = self.tts_state.playing || self.tts_state.loading;
        let live_webcam_anim = self.webcam.is_active();
        let live_preview_anim = self.lightbox_target.is_some() && self.media_preview.playing;
        let active_toast = self.status_toast.as_ref().is_some_and(|(_, u)| now < *u)
            || !self.toast_pill_t.is_settled();
        let active_hud = self.is_hud_active(now);
        let active_prayer_banner = self.has_prayer_reminder(now);
        let active_notif = self.has_active_notification(now);

        self.dirty
            || springs_moving
            || self.pinch_drop_active
            || live_media_anim
            || live_mascot_anim
            || live_ai_anim
            || live_proc_anim
            || live_rec_anim
            || live_tts_anim
            || live_webcam_anim
            || live_preview_anim
            || active_toast
            || active_hud
            || active_prayer_banner
            || active_notif
    }

    /// True when any high-frequency spring physics, edge pull, drag, or active UI stream needs 125Hz frames.
    /// Steady background animations (Music waveform, Mascot idle gaze) drop gracefully to 30Hz (~33ms)
    /// to keep open-notch CPU near zero.
    pub fn needs_high_freq_frame(&self) -> bool {
        let springs_moving = self.dirty
            || self.ai_busy
            || self.notch_resizing
            || self.app_volume_drawer_open
            || self.edge_pull_engaged
            || self.edge_approach_active
            || self.dragging_volume
            || self.dragging_seek
            || self.dragging_focus_vol
            || self.dragging_preview_seek
            || self.dragging_preview_vol
            || !self.pill_w.is_settled()
            || !self.pill_h.is_settled()
            || !self.expand_t.is_settled()
            || !self.visibility_t.is_settled()
            || !self.page_pos.is_settled()
            || !self.lyrics_morph_t.is_settled()
            || !self.dock_t.is_settled()
            || !self.side_rec.is_settled()
            || !self.side_focus.is_settled()
            || !self.edge_bulge_x.is_settled()
            || !self.edge_bulge_y.is_settled()
            || !self.edge_ripple_amp.is_settled()
            || self.pinch_drop_active
            || self.has_active_odometer()
            || !self.vol_popover_t.is_settled()
            || !self.hover_t.is_settled()
            || !self.volume_bar_t.is_settled()
            || !self.brightness_bar_t.is_settled()
            || !self.mute_shake_t.is_settled()
            || !self.drag_overlay_t.is_settled()
            || !self.shelf_drop_bounce_t.is_settled()
            || self.focus_timer_running
            || !self.lyrics_scroll.is_settled()
            || !self.app_mixer_t.is_settled()
            || !self.audio_output_t.is_settled()
            || !self.notif_inbox_t.is_settled()
            || !self.onboarding_step_t.is_settled()
            || !self.focus_mixer_strip_t.is_settled()
            || !self.update_pill_t.is_settled()
            || !self.control_anims.is_empty()
            || !self.shelf_card_anims.is_empty()
            || !matches!(self.monitor_switch_phase, MonitorSwitchPhase::Idle);
        springs_moving
    }

    pub fn step_frame(&mut self) -> bool {
        let now = get_tick_ms();
        let dt_ms = now.saturating_sub(self.last_tick_ms).min(50);
        let dt = (dt_ms as f32) / 1000.0;
        self.last_tick_ms = now;

        if self.hud_kind.is_some() && now >= self.hud_until_tick {
            self.hud_kind = None;
            self.recompute_targets();
        }
        if let Some((_, until)) = self.status_toast {
            if now >= until {
                self.status_toast = None;
                self.toast_pill_t.set_target(0.0);
                self.dirty = true;
            }
        } else if self.toast_pill_t.target > 0.01 {
            self.toast_pill_t.set_target(0.0);
        }
        if let Some(snap) = &self.prayer.snapshot {
            if snap.active_reminder.is_some() && now >= snap.reminder_expires_tick {
                self.prayer.dismiss_reminder();
                self.recompute_targets();
            }
        }
        if self.translation_pill.visible && !self.translation_pill.loading && now >= self.translation_pill.expires_ms {
            self.translation_pill.visible = false;
            self.translation_pill.pill_t.set_target(0.0);
            self.dirty = true;
        }
        if let Some(st) = &self.system_stats {
            let k = (1.0 - (-11.0 * dt).exp()).clamp(0.0, 1.0);
            self.tele_cpu_anim += ((st.cpu_tenths as f32 / 10.0) - self.tele_cpu_anim) * k;
            self.tele_ram_anim += (st.ram_mb as f32 - self.tele_ram_anim) * k;
            self.tele_gpu_anim += ((st.proc_gpu_tenths as f32 / 10.0) - self.tele_gpu_anim) * k;
        }
        if self.active_notification.is_some()
            && !self.notif_reply_open
            && now >= self.notif_expires_ms
        {
            self.active_notification = None;
            self.notif_reply_text.clear();
            if self.focused_field == FocusedField::NotificationReply {
                self.focused_field = FocusedField::None;
            }
            self.recompute_targets();
            self.dirty = true;
        }

        // Gate WASAPI Loopback capture strictly to active playback while visible
        let want_loopback = (self.config.visualizer_enabled
            || self.config.album_liquid_bg_enabled
            || self.config.beat_reactive_glow_enabled)
            && !self.fullscreen_hidden
            && self.lifecycle != NotchLifecycle::Hidden
            && self.lifecycle != NotchLifecycle::EyesPeek
            && self.media.has_session
            && self.media.is_playing;
        self.audio_visualizer.set_active(want_loopback);

        // Synced lyrics active line transition + auto-scroll centering + Floating pill line animation
        let active_idx_now = if self.current_lyrics.state == LyricsState::Synced {
            active_line_index(&self.current_lyrics.lines, self.media.live_position_ms())
        } else {
            None
        };

        if active_idx_now != self.lyric_active_idx {
            self.lyric_prev_idx = self.lyric_active_idx;
            self.lyric_active_idx = active_idx_now;
            self.lyric_line_t.snap(0.0);
            self.lyric_line_t.set_target(1.0);
        }

        if self.media.has_session && self.config.lyrics_mode {
            let fallback = format!("{} — {}", self.media.title, self.media.artist);
            let next_txt = self.current_lyric_line().unwrap_or(&fallback).to_string();
            if next_txt != self.float_lyric_cur {
                if !self.float_lyric_cur.is_empty() {
                    self.float_lyric_prev = std::mem::take(&mut self.float_lyric_cur);
                    self.float_lyric_t.snap(0.0);
                    self.float_lyric_t.set_target(1.0);
                } else {
                    self.float_lyric_t.snap(1.0);
                }
                self.float_lyric_cur = next_txt;
                self.float_lyric_anim_s = 0.0;
                let est = 104.0 + (self.float_lyric_cur.chars().count() as f32 * 6.5).clamp(136.0, 560.0);
                let max_w = self.config.float_lyrics_max_width.clamp(320.0, 720.0);
                self.float_lyric_target_w = est.clamp(240.0, max_w);
                self.recompute_targets();
            }
        }

        if self.media.has_session && self.config.lyrics_mode && self.float_lyric_anim_s < 3.0 {
            self.float_lyric_anim_s += dt;
        }

        let mut moved = false;
        moved |= self.pill_w.step(dt);
        moved |= self.pill_h.step(dt);
        moved |= self.expand_t.step(dt);
        moved |= self.visibility_t.step(dt);
        moved |= self.page_pos.step(dt);
        moved |= self.lyrics_morph_t.step(dt);
        moved |= self.ear_r.step(dt);
        moved |= self.bottom_r.step(dt);
        moved |= self.hover_t.step(dt);
        moved |= self.volume_bar_t.step(dt);
        moved |= self.brightness_bar_t.step(dt);
        moved |= self.mute_shake_t.step(dt);
        moved |= self.drag_overlay_t.step(dt);
        moved |= self.shelf_drop_bounce_t.step(dt);
        if self.focus_timer_running {
            self.focus_timer_rem_secs = (self.focus_timer_rem_secs - dt).max(0.0);
            moved = true;
            if self.focus_timer_rem_secs <= 0.0 {
                self.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                if !self.focus_is_break {
                    let completed_secs = self.focus_timer_total_secs.max(60);
                    self.record_completed_focus_session(completed_secs);
                    if self.config.focus_auto_cycle {
                        self.focus_is_break = true;
                        let break_secs = self.config.focus_break_mins.clamp(1, 60) * 60;
                        self.focus_timer_rem_secs = break_secs as f32;
                        self.focus_timer_running = true;
                        self.set_status(format!(
                            "Focus complete ✓ · Break ({}m) started",
                            self.config.focus_break_mins.clamp(1, 60)
                        ));
                    } else {
                        self.focus_timer_running = false;
                        self.focus_side_paused = false;
                        self.set_status("Focus session complete ✓");
                    }
                } else {
                    self.focus_is_break = false;
                    self.focus_timer_rem_secs = self.focus_timer_total_secs.max(60) as f32;
                    if self.config.focus_auto_cycle {
                        self.focus_timer_running = true;
                        self.set_status("Break done · Next Focus cycle started");
                    } else {
                        self.focus_timer_running = false;
                        self.focus_side_paused = false;
                        self.set_status("Break complete");
                    }
                }
            }
        }
        moved |= self.translation_pill.pill_t.step(dt);
        moved |= self.lyrics_scroll.step(dt);
        moved |= self.lyric_line_t.step(dt);
        moved |= self.float_lyric_t.step(dt);
        moved |= self.ambient_r.step(dt);
        moved |= self.ambient_g.step(dt);
        moved |= self.ambient_b.step(dt);
        moved |= self.ambient_alpha.step(dt);
        moved |= self.droplet_stretch.step(dt);
        moved |= self.droplet_y_scale.step(dt);
        moved |= self.dock_t.step(dt);
        moved |= self.vol_popover_t.step(dt);
        moved |= self.art_scale.step(dt);
        moved |= self.cursor_glow_t.step(dt);
        moved |= self.split_gap_t.step(dt);
        moved |= self.mag_pull_x.step(dt);
        moved |= self.mag_pull_y.step(dt);
        moved |= self.press_recoil_t.step(dt);
        moved |= self.seg_shelf_t.step(dt);
        moved |= self.toast_pill_t.step(dt);
        self.update_side_island_targets();
        moved |= self.side_rec.step(dt);
        moved |= self.side_focus.step(dt);
        moved |= self.hover_edge_pull_x.step(dt);
        moved |= self.hover_edge_pull_y.step(dt);
        moved |= self.edge_bulge_x.step(dt);
        moved |= self.edge_bulge_y.step(dt);
        moved |= self.edge_ripple_amp.step(dt);
        if self.edge_ripple_amp.value.abs() > 0.04 {
            self.edge_ripple_phase += dt;
            moved = true;
        } else {
            self.edge_ripple_phase = 0.0;
        }
        if self.pinch_drop_active {
            self.pinch_drop_x += self.pinch_drop_vx * dt;
            self.pinch_drop_y += self.pinch_drop_vy * dt;
            let drag = (1.0 - 5.2 * dt).max(0.0);
            self.pinch_drop_vx *= drag;
            self.pinch_drop_vy *= drag;
            self.pinch_drop_t = (self.pinch_drop_t - dt * 4.9).max(0.0);
            if self.pinch_drop_t <= 0.0 {
                self.pinch_drop_active = false;
            }
            moved = true;
        }
        moved |= self.expand_origin_x.step(dt);
        moved |= self.expand_origin_y.step(dt);
        moved |= self.expand_bias_x.step(dt);
        moved |= self.expand_lead_pull.step(dt);
        moved |= self.expand_trail_pull.step(dt);
        moved |= self.touch_ripple_t.step(dt);
        moved |= self.model_menu_t.step(dt);
        moved |= self.history_menu_t.step(dt);
        moved |= self.content_sharpness_t.step(dt);
        moved |= self.art_crossfade_t.step(dt);
        moved |= self.edge_glow_t.step(dt);
        moved |= self.pill_trans_t.step(dt);
        if self.pill_trans_active && self.pill_trans_t.is_settled() && self.pill_trans_t.value > 0.985 {
            self.pill_trans_active = false;
        }
        moved |= self.expanded_sub_trans_t.step(dt);
        moved |= self.kbd_flip_t.step(dt);

        // Detached GitHub Update Pill spring
        let want_upd_pill = self.available_update.is_some()
            && !self.update_pill_dismissed
            && self.lifecycle == NotchLifecycle::Collapsed
            && !self.fullscreen_hidden;
        self.update_pill_t.set_target(if want_upd_pill { 1.0 } else { 0.0 });
        moved |= self.update_pill_t.step(dt);

        // New v0.75-alpha Panel / Drawer / Popover / Step Springs
        let music_visible = self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Music;
        self.app_mixer_t.set_target(if self.app_volume_drawer_open && music_visible { 1.0 } else { 0.0 });
        moved |= self.app_mixer_t.step(dt);

        self.audio_output_t.set_target(if self.audio_output_popover_open && music_visible { 1.0 } else { 0.0 });
        moved |= self.audio_output_t.step(dt);

        self.notif_inbox_t.set_target(if self.notif_inbox_open && self.lifecycle == NotchLifecycle::Expanded { 1.0 } else { 0.0 });
        moved |= self.notif_inbox_t.step(dt);

        self.onboarding_step_t.set_target(1.0);
        moved |= self.onboarding_step_t.step(dt);

        let want_focus_strip = !self.config.focus_custom_audio_enabled
            && self.config.focus_mixer_active.iter().any(|&b| b);
        self.focus_mixer_strip_t.set_target(if want_focus_strip { 1.0 } else { 0.0 });
        moved |= self.focus_mixer_strip_t.step(dt);

        // Drain async Per-App VU/Volume mailbox and refresh every 120ms ONLY while Apps drawer is open
        if let Ok(mut mb) = self.app_audio_mailbox.lock() {
            if let Some(fresh) = mb.take() {
                // Smooth VU peaks cleanly across refreshes while preserving any active volume edits
                let prev_peaks: HashMap<u32, f32> = self
                    .app_audio_sessions
                    .iter()
                    .map(|s| (s.pid, s.peak_level))
                    .collect();
                self.app_audio_sessions = fresh
                    .into_iter()
                    .map(|mut s| {
                        let prev = prev_peaks.get(&s.pid).copied().unwrap_or(0.0);
                        s.peak_level = (prev * 0.45 + s.peak_level * 0.55).clamp(0.0, 1.0);
                        s
                    })
                    .collect();
                moved = true;
            }
        }
        if self.app_volume_drawer_open && music_visible && now.saturating_sub(self.last_app_audio_poll_ms) >= 120 {
            self.trigger_app_audio_poll_async();
        }
        if self.audio_output_popover_open && music_visible && now.saturating_sub(self.last_audio_outputs_poll_ms) >= 2500 {
            self.audio_output_devices = enumerate_audio_outputs();
            self.last_audio_outputs_poll_ms = now;
        }

        // Advance phase_radians continuously during async shimmer states so shimmer sweeps smoothly
        let shimmer_active = (self.lifecycle == NotchLifecycle::Expanded
            && self.active_page == CarouselPage::Music
            && self.config.lyrics_mode
            && self.media.has_session
            && self.current_lyrics.state == LyricsState::Loading)
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Shelf
                && self.shelf_mode == ShelfMode::Phone
                && self.phone_gallery_loading)
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Ai
                && self.ai_busy);
        if shimmer_active {
            self.phase_radians = (self.phase_radians + (dt as f64) * 3.2) % std::f64::consts::TAU;
            moved = true;
        }

        // Elastic Worm Pagination Pill spring + velocity stretch
        let worm_target = self.page_slot(self.active_page).unwrap_or(0) as f32;
        let worm_diff = worm_target - self.page_worm_pos;
        if worm_diff.abs() > 0.0015 || self.page_worm_vel.abs() > 0.004 {
            let accel = worm_diff * 260.0 - self.page_worm_vel * 22.0;
            self.page_worm_vel += accel * dt;
            self.page_worm_pos += self.page_worm_vel * dt;
            self.page_worm_stretch = (self.page_worm_vel.abs() * 0.14).clamp(0.0, 1.35);
            moved = true;
        } else {
            self.page_worm_pos = worm_target;
            self.page_worm_vel = 0.0;
            self.page_worm_stretch = 0.0;
        }

        for i in 0..4 {
            for c in 0..3 {
                let (nv, m) = exp_lerp(self.liquid_palette_rgb[i][c], self.liquid_target_rgb[i][c], 4.5, dt);
                self.liquid_palette_rgb[i][c] = nv;
                moved |= m;
            }
        }
        if self.edge_glow_t.value > 0.02 {
            self.edge_glow_phase = (self.edge_glow_phase + dt * 1.85) % std::f32::consts::TAU;
            moved = true;
        }
        if !self.dragging_volume && self.vol_rubber_band.abs() > 0.0005 {
            let (nv, mv) = exp_lerp(self.vol_rubber_band, 0.0, 22.0, dt);
            self.vol_rubber_band = nv;
            moved |= mv;
        }
        if !self.dragging_focus_vol && self.focus_vol_rubber_band.abs() > 0.0005 {
            let (nf, mf) = exp_lerp(self.focus_vol_rubber_band, 0.0, 22.0, dt);
            self.focus_vol_rubber_band = nf;
            moved |= mf;
        }
        if !self.dragging_seek && self.seek_rubber_band.abs() > 0.0005 {
            let (ns, ms) = exp_lerp(self.seek_rubber_band, 0.0, 22.0, dt);
            self.seek_rubber_band = ns;
            moved |= ms;
        }
        if self.ai_scroll_overscroll.abs() > 0.05 {
            let (na, ma) = exp_lerp(self.ai_scroll_overscroll, 0.0, 18.0, dt);
            self.ai_scroll_overscroll = na;
            moved |= ma;
        } else {
            self.ai_scroll_overscroll = 0.0;
        }
        if self.shelf_scroll_overscroll.abs() > 0.05 {
            let (ns, ms) = exp_lerp(self.shelf_scroll_overscroll, 0.0, 18.0, dt);
            self.shelf_scroll_overscroll = ns;
            moved |= ms;
        } else {
            self.shelf_scroll_overscroll = 0.0;
        }
        if self.lifecycle == NotchLifecycle::Hidden && self.visibility_t.value <= 0.015 && self.eyes_peek_isolated {
            self.eyes_peek_isolated = false;
        }
        moved |= self.lightbox_t.step(dt);

        if let Some(until) = self.rec_banner_until_ms {
            if now >= until {
                self.rec_banner_until_ms = None;
                self.dirty = true;
            }
        }
        if self.rec_countdown_until_ms.is_some() {
            if let Some(until) = self.rec_countdown_until_ms {
                if now >= until {
                    self.rec_countdown_until_ms = None;
                    if let Some((rx, ry, rw, rh)) = self.rec_pending_target_rect.take() {
                        let hwnd = windows::Win32::Foundation::HWND(self.notch_hwnd_raw as _);
                        let opts = RecordJobOptions::from_config(rx, ry, rw, rh, &self.config.recorder);
                        self.screen_recorder.start_with_options(hwnd, opts);
                        if let Ok(st) = self.screen_recorder.state.lock() {
                            self.rec_state = st.clone();
                        }
                        self.rec_banner_until_ms = Some(now + 2_600);
                        self.recompute_targets();
                    }
                }
            }
            moved = true;
        }
        if self.tts_state.playing || self.tts_state.loading {
            moved = true;
        }
        let visible_now = !(self.lifecycle == NotchLifecycle::Hidden && self.visibility_t.value < 0.02);
        if self.ai_busy
            || self.voice_visual.active
            || self.dictation_active
            || (visible_now && self.rec_state.active)
        {
            self.spinner_radians = (self.spinner_radians + dt * 3.5) % std::f32::consts::TAU;
            moved = true;
        }

        // Smoothly follow cursor for Liquid Specular Cursor Glow
        if self.mouse_inside_notch && self.cursor_pos.0 >= 0.0 {
            let (gx, mx) = exp_lerp(self.cursor_glow_x, self.cursor_pos.0, 22.0, dt);
            let (gy, my) = exp_lerp(self.cursor_glow_y, self.cursor_pos.1, 22.0, dt);
            self.cursor_glow_x = gx;
            self.cursor_glow_y = gy;
            moved |= mx || my;
        }

        // Mascot eyes: 12 smooth animated expressions with non-rushed neutral settling bridge
        if (self.lifecycle == NotchLifecycle::Collapsed || self.lifecycle == NotchLifecycle::EyesPeek)
            && self.config.mascot_eyes_enabled
        {
            let is_peek = self.lifecycle == NotchLifecycle::EyesPeek;
            self.mascot_eyes.expr_phase = (self.mascot_eyes.expr_phase + dt * 2.4) % 100.0;
            moved = true;

            if self.mouse_inside_notch {
                self.mascot_eyes.active_expr = MascotExpression::SoftBlink;
                self.mascot_eyes.current_expression = 0;
                self.mascot_eyes.expr_settle_until_ms = 0;
            } else if is_peek && self.config.mascot_single_expr_per_peek {
                // Single-expression mode: play the initial expression smoothly without interrupting or switching.
                if now >= self.mascot_eyes.expression_timer_ms {
                    self.mascot_eyes.active_expr = MascotExpression::SoftBlink;
                    self.mascot_eyes.current_expression = 0;
                }
            } else if self.mascot_eyes.expr_settle_until_ms > 0 {
                // Smooth neutral resting gap before seamlessly starting next expression
                if now >= self.mascot_eyes.expr_settle_until_ms {
                    self.mascot_eyes.expr_settle_until_ms = 0;
                    let next_expr = pick_enabled_mascot_expression(
                        &self.config.mascot_expr_enabled,
                        now ^ self.peek_started_ms,
                        self.mascot_eyes.active_expr,
                    );
                    if next_expr == MascotExpression::PlayfulWink
                        && self.mascot_eyes.active_expr != MascotExpression::PlayfulWink
                    {
                        self.mascot_eyes.wink_right = !self.mascot_eyes.wink_right;
                    }
                    self.mascot_eyes.active_expr = next_expr;
                    self.mascot_eyes.current_expression = next_expr.index() as u8;
                    self.mascot_eyes.expr_started_ms = now;
                    if next_expr == MascotExpression::DoubleBlink {
                        self.mascot_eyes.blink_active = true;
                        self.mascot_eyes.blink_closing = true;
                        self.mascot_eyes.double_blink_pending = true;
                    }
                    self.mascot_eyes.expression_timer_ms = now + mascot_expr_duration_ms(next_expr);
                }
            } else if now >= self.mascot_eyes.expression_timer_ms {
                // Expression completed 100%: transition cleanly to neutral rest bridge (~420ms) first!
                self.mascot_eyes.active_expr = MascotExpression::SoftBlink;
                self.mascot_eyes.current_expression = 0;
                self.mascot_eyes.expr_settle_until_ms = now + 420;
            }

            let cur_expr = self.mascot_eyes.active_expr;
            let ctx_enabled = self.config.mascot_context_aware_enabled;
            let drag_near = ctx_enabled
                && (self.drag_hover || self.drag_overlay_t.value > 0.02)
                && self.cursor_pos.0 >= 0.0;
            let idle_sleep_now = ctx_enabled
                && !self.mouse_inside_notch
                && !drag_near
                && (self.pc_idle_ms >= 300_000 || now < self.mascot_demo_sleep_until_ms);

            if idle_sleep_now && !self.mascot_idle_sleeping {
                self.mascot_idle_sleeping = true;
            } else if !idle_sleep_now && self.mascot_idle_sleeping {
                self.mascot_idle_sleeping = false;
                // Calm wake blink + gentle perk on mouse/keyboard resume
                self.mascot_eyes.blink_active = true;
                self.mascot_eyes.blink_closing = false;
                self.mascot_eyes.blink_t = 0.85;
                self.mascot_eyes.wake_perk_t.snap(0.72);
                self.mascot_eyes.wake_perk_t.set_target(0.0);
            }

            let want_sleep = idle_sleep_now
                || (!self.mouse_inside_notch
                    && !drag_near
                    && (cur_expr == MascotExpression::SleepyDoze
                        || (now.saturating_sub(self.mascot_eyes.last_activity_ms) >= 18_000
                            && self.config.mascot_expr_enabled[MascotExpression::SleepyDoze.index()])));
            self.mascot_eyes.sleep_t.set_target(if idle_sleep_now {
                1.0
            } else if want_sleep {
                0.85
            } else {
                0.0
            });
            moved |= self.mascot_eyes.sleep_t.step(dt);
            moved |= self.mascot_eyes.wake_perk_t.step(dt);

            if drag_near || (self.config.mascot_cursor_tracking && self.mouse_inside_notch && self.cursor_pos.0 >= 0.0) {
                let (pl, _, pw, ph) = self.last_pill_bounds;
                let tx = ((self.cursor_pos.0 - (pl + pw * 0.5)) / (pw * 0.45).max(30.0)).clamp(-1.0, 1.0);
                let ty = ((self.cursor_pos.1 - (ph * 0.5)) / 18.0).clamp(-1.0, 1.0);
                self.mascot_eyes.gaze_x.set_target(tx);
                self.mascot_eyes.gaze_y.set_target(ty);
            } else {
                let phase = self.mascot_eyes.expr_phase;
                let (gx_t, gy_t) = match cur_expr {
                    MascotExpression::CuriousLook => {
                        if (phase * 0.5) as u32 % 2 == 0 {
                            (-0.80, -0.18)
                        } else {
                            (0.80, 0.14)
                        }
                    }
                    MascotExpression::ShyGlance => (-0.52, 0.52),
                    MascotExpression::CheekySideEye => {
                        let s = (phase * 1.4).sin().signum();
                        (0.88 * s, -0.06)
                    }
                    MascotExpression::BouncyJoy => (0.0, -(phase * 3.8).sin().abs() * 0.45),
                    _ => (0.0, 0.0),
                };
                self.mascot_eyes.gaze_x.set_target(gx_t);
                self.mascot_eyes.gaze_y.set_target(gy_t);
            }
            moved |= self.mascot_eyes.gaze_x.step(dt);
            moved |= self.mascot_eyes.gaze_y.step(dt);

            let want_wink = if !want_sleep && cur_expr == MascotExpression::PlayfulWink {
                let rem = self.mascot_eyes.expression_timer_ms.saturating_sub(now);
                if rem > 160 { 1.0 } else { 0.0 }
            } else {
                0.0
            };
            let (nw, mw) = exp_lerp(self.mascot_eyes.wink_t, want_wink, 20.0, dt);
            self.mascot_eyes.wink_t = nw;
            moved |= mw;

            let want_squint = if !want_sleep
                && matches!(
                    cur_expr,
                    MascotExpression::HappyArcs | MascotExpression::CozySquint
                ) {
                1.0
            } else {
                0.0
            };
            self.mascot_eyes.happy_squint_t.set_target(want_squint);
            moved |= self.mascot_eyes.happy_squint_t.step(dt);

            if !want_sleep && want_wink < 0.15 && want_squint < 0.25 {
                if !self.mascot_eyes.blink_active && now >= self.mascot_eyes.next_blink_ms {
                    self.mascot_eyes.blink_active = true;
                    self.mascot_eyes.blink_closing = true;
                    moved = true;
                }
                if self.mascot_eyes.blink_active {
                    if self.mascot_eyes.blink_closing {
                        self.mascot_eyes.blink_t = (self.mascot_eyes.blink_t + dt * 11.5).min(1.0);
                        if self.mascot_eyes.blink_t >= 1.0 {
                            self.mascot_eyes.blink_closing = false;
                        }
                    } else {
                        self.mascot_eyes.blink_t = (self.mascot_eyes.blink_t - dt * 9.5).max(0.0);
                        if self.mascot_eyes.blink_t <= 0.0 {
                            self.mascot_eyes.blink_active = false;
                            if self.mascot_eyes.double_blink_pending {
                                self.mascot_eyes.double_blink_pending = false;
                                self.mascot_eyes.next_blink_ms = now + 180;
                            } else {
                                let jitter = (now % 2400) + 2900;
                                self.mascot_eyes.double_blink_pending =
                                    cur_expr == MascotExpression::DoubleBlink || (now % 5) == 0;
                                self.mascot_eyes.next_blink_ms = now + jitter;
                            }
                        }
                    }
                    moved = true;
                }
            } else if self.mascot_eyes.blink_t > 0.005 {
                self.mascot_eyes.blink_t = (self.mascot_eyes.blink_t - dt * 12.0).max(0.0);
                if self.mascot_eyes.blink_t <= 0.0 {
                    self.mascot_eyes.blink_active = false;
                }
                moved = true;
            }
        } else {
            // Ensure mascot eye springs settle cleanly once hidden/expanded so idle CPU drops to ~0%.
            self.mascot_eyes.sleep_t.set_target(0.0);
            self.mascot_eyes.gaze_x.set_target(0.0);
            self.mascot_eyes.gaze_y.set_target(0.0);
            self.mascot_eyes.wake_perk_t.set_target(0.0);
            self.mascot_eyes.happy_squint_t.set_target(0.0);
            if self.lifecycle == NotchLifecycle::Hidden && self.visibility_t.value <= 0.02 {
                self.mascot_eyes.sleep_t.snap(0.0);
                self.mascot_eyes.gaze_x.snap(0.0);
                self.mascot_eyes.gaze_y.snap(0.0);
                self.mascot_eyes.wake_perk_t.snap(0.0);
                self.mascot_eyes.happy_squint_t.snap(0.0);
                self.mascot_eyes.wink_t = 0.0;
                self.mascot_eyes.blink_t = 0.0;
                self.mascot_eyes.blink_active = false;
                self.mascot_eyes.blink_closing = false;
            } else {
                moved |= self.mascot_eyes.sleep_t.step(dt);
                moved |= self.mascot_eyes.gaze_x.step(dt);
                moved |= self.mascot_eyes.gaze_y.step(dt);
                moved |= self.mascot_eyes.wake_perk_t.step(dt);
                moved |= self.mascot_eyes.happy_squint_t.step(dt);
                if self.mascot_eyes.wink_t > 0.0 {
                    let (nw, mw) = exp_lerp(self.mascot_eyes.wink_t, 0.0, 20.0, dt);
                    self.mascot_eyes.wink_t = if nw <= 0.004 { 0.0 } else { nw };
                    moved |= mw;
                }
                if self.mascot_eyes.blink_t > 0.0 || self.mascot_eyes.blink_active {
                    self.mascot_eyes.blink_t = (self.mascot_eyes.blink_t - dt * 12.0).max(0.0);
                    if self.mascot_eyes.blink_t <= 0.0 {
                        self.mascot_eyes.blink_active = false;
                        self.mascot_eyes.blink_closing = false;
                    }
                    moved = true;
                }
            }
        }

        // Normalize infinite carousel page_pos once settled so large wrap counts stay bounded
        let page_cnt = self.enabled_pages().len().max(1) as f32;
        if self.page_pos.is_settled()
            && (self.page_pos.target < 0.0 || self.page_pos.target >= page_cnt)
        {
            let norm = self.page_pos.target.rem_euclid(page_cnt);
            self.page_pos.snap(norm);
        }

        // Advance liquid droplet monitor switch phases
        match self.monitor_switch_phase {
            MonitorSwitchPhase::PullingUp {
                target_monitor,
                return_lifecycle,
            } => {
                if self.visibility_t.value <= 0.06 {
                    let s = self.effective_scale();
                    self.config.monitor_index = target_monitor;
                    self.monitor_switch_phase = MonitorSwitchPhase::DroppingIn { started_ms: now };
                    self.monitor_just_switched = true;
                    self.lifecycle = return_lifecycle;
                    self.pill_w.snap(52.0 * s);
                    self.pill_h.snap(48.0 * s);
                    self.visibility_t.snap(0.08);
                    self.droplet_stretch.snap(0.95);
                    self.droplet_stretch.set_target(0.0);
                    self.droplet_y_scale.snap(1.30);
                    self.droplet_y_scale.set_target(1.0);
                    self.recompute_targets();
                    moved = true;
                }
            }
            MonitorSwitchPhase::DroppingIn { started_ms } => {
                if (self.droplet_stretch.is_settled() && self.droplet_y_scale.is_settled())
                    || now.saturating_sub(started_ms) > 900
                {
                    self.monitor_switch_phase = MonitorSwitchPhase::Idle;
                    self.droplet_stretch.snap(0.0);
                    self.droplet_y_scale.snap(1.0);
                }
            }
            MonitorSwitchPhase::Idle => {}
        }

        // Tactile per-control hover glow & press-down micro-springs
        if let Some(id) = self.hovered_control_id {
            self.control_anims.entry(id).or_default();
        }
        if let Some(id) = self.pressed_control_id {
            self.control_anims.entry(id).or_default();
        }
        let hov_id = self.hovered_control_id;
        let prs_id = self.pressed_control_id;
        self.control_anims.retain(|&id, anim| {
            let th = if hov_id == Some(id) { 1.0 } else { 0.0 };
            let is_pressed = prs_id == Some(id);
            let tp = if is_pressed { 1.0 } else { 0.0 };
            if is_pressed {
                anim.bounce.set_target(0.95);
            } else if anim.bounce.target < 0.98 {
                anim.bounce.set_target(1.0);
                anim.bounce.impulse(0.65);
            }
            let (nh, mh) = exp_lerp(anim.hover, th, 14.5, dt);
            let (np, mp) = exp_lerp(anim.press, tp, 17.5, dt);
            let mb = anim.bounce.step(dt);
            anim.hover = nh;
            anim.press = np;
            moved |= mh || mp || mb;
            is_pressed || hov_id == Some(id) || nh > 0.002 || np > 0.002 || !anim.bounce.is_settled()
        });

        // Smooth per-card Shelf hover progress (independent of child icon hover so icons never flicker)
        let active_shelf = self.lifecycle == NotchLifecycle::Expanded
            && self.active_page == CarouselPage::Shelf
            && self.lightbox_target.is_none();
        if !active_shelf {
            self.hovered_shelf_key = None;
        }
        if let Some(key) = self.hovered_shelf_key {
            self.shelf_card_anims.entry(key).or_insert(0.0);
        }
        let hov_key = self.hovered_shelf_key;
        self.shelf_card_anims.retain(|&key, val| {
            let target = if hov_key == Some(key) { 1.0 } else { 0.0 };
            let (nv, mv) = exp_lerp(*val, target, 16.0, dt);
            *val = nv;
            moved |= mv;
            hov_key == Some(key) || nv > 0.002
        });
        for odo in self.odometers.values_mut() {
            for d in &mut odo.digits {
                if d.progress < 1.0 {
                    d.progress = (d.progress + dt * 5.8).min(1.0);
                    moved = true;
                }
            }
        }
        self.odometers.retain(|_, v| {
            let settling = v.digits.iter().any(|d| d.progress < 1.0);
            settling || now.saturating_sub(v.last_used_ms) < 15_000
        });

        if (self.config.visualizer_enabled
            || self.config.album_liquid_bg_enabled
            || self.config.beat_reactive_glow_enabled)
            && self.visibility_t.value > 0.02
            && self.media.has_session
            && self.media.is_playing
        {
            self.phase_radians += dt as f64 * 5.2;
            self.liquid_mesh_phase += dt as f64 * 0.42;
            let sens = self.config.visualizer_sensitivity.clamp(0.3, 2.5);
            let live_bands = self.audio_visualizer.latest_bands();
            let raw_bass = if let Some(bands) = live_bands {
                (bands[0] * 0.65 + bands[1] * 0.35).clamp(0.0, 1.0)
            } else {
                0.28 + 0.35 * (0.5 + 0.5 * (self.phase_radians * 0.7).sin() as f32)
            };
            let (nb_avg, _) = exp_lerp(self.bass_avg, raw_bass, 3.2, dt);
            self.bass_avg = nb_avg;
            let beat_target = ((raw_bass - 0.14) * 1.45 * sens).clamp(0.0, 1.0);
            let beat_rate = if beat_target > self.beat_energy { 22.0 } else { 7.5 };
            let (nbe, _) = exp_lerp(self.beat_energy, beat_target, beat_rate, dt);
            self.beat_energy = nbe;
            if raw_bass > self.bass_avg * 1.24 && raw_bass > 0.34 {
                self.bass_pulse = ((raw_bass - self.bass_avg) * 2.8).clamp(self.bass_pulse, 1.0);
            } else {
                let (np, _) = exp_lerp(self.bass_pulse, 0.0, 9.0, dt);
                self.bass_pulse = np;
            }
            for (i, bar) in self.spectrum.iter_mut().enumerate() {
                let raw_target = if let Some(bands) = live_bands {
                    bands[i]
                } else {
                    0.28
                        + 0.65
                            * (0.5
                                + 0.5
                                    * (self.phase_radians * (1.2 + i as f64 * 0.37)
                                        + i as f64 * 1.1)
                                        .sin() as f32)
                };
                let target = (raw_target * sens).clamp(0.08, 1.0);
                let (val, _) = exp_lerp(*bar, target, 18.0, dt);
                *bar = val;
            }
            let beat_raw = (self.beat_energy * 0.55 + self.bass_pulse * 0.65).clamp(0.0, 1.0);
            let beat_rate = if beat_raw > self.beat_glow_env { 7.0 } else { 3.2 };
            let (nbg, _) = exp_lerp(self.beat_glow_env, beat_raw, beat_rate, dt);
            self.beat_glow_env = nbg;
            moved = true;
        } else {
            let (nbe, mbe) = exp_lerp(self.beat_energy, 0.0, 6.0, dt);
            let (np, mp) = exp_lerp(self.bass_pulse, 0.0, 8.0, dt);
            let (nbg, mbg) = exp_lerp(self.beat_glow_env, 0.0, 3.8, dt);
            self.beat_energy = nbe;
            self.bass_pulse = np;
            self.beat_glow_env = nbg;
            moved |= mbe || mp || mbg;
            for bar in &mut self.spectrum {
                let (val, m) = exp_lerp(*bar, 0.16, 12.0, dt);
                *bar = val;
                moved |= m;
            }
        }

        if self.ai_busy
            || self.voice_visual.active
            || self.rec_countdown_until_ms.is_some()
            || self.tts_state.loading
            || (self.visibility_t.value > 0.02
                && (self.rec_state.active
                    || (self.config.process_monitor_enabled
                        && self.process_monitor.active.is_some())))
        {
            self.spinner_radians = (self.spinner_radians + dt * 6.0) % std::f32::consts::TAU;
            moved = true;
        }

        let need_draw = self.dirty || moved;
        self.dirty = false;
        need_draw
    }

    pub fn apply_tray_action(&mut self, hwnd: windows::Win32::Foundation::HWND, act: TrayAction) -> bool {
        logger::event(&format!("Tray menu action: {act:?}"));
        match act {
            TrayAction::ToggleExpand => {
                if self.lifecycle == NotchLifecycle::Expanded {
                    self.collapse_to_pill();
                } else {
                    self.expand_page(self.default_open_page());
                }
            }
            TrayAction::OpenAi => {
                self.fullscreen_hidden = false;
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                        hwnd,
                        windows::Win32::UI::WindowsAndMessaging::SW_SHOWNA,
                    );
                }
                self.expand_page(CarouselPage::Ai);
                self.focused_field = FocusedField::AiPrompt;
                return true;
            }
            TrayAction::SnipToAi => {
                crate::win32::snip::start_screen_snip(hwnd);
            }
            TrayAction::ScreenOcr => {
                crate::win32::snip::start_screen_snip_mode(hwnd, crate::win32::snip::SnipMode::Ocr);
            }
            TrayAction::QuickAiSelection => {
                let mut suppress = self.clipboard_history.suppress_next_update;
                if let Some(txt) = crate::win32::hooks::capture_selected_text_non_destructive(hwnd, &mut suppress) {
                    self.clipboard_history.suppress_next_update = suppress;
                    self.run_instant_quick_ai(hwnd, txt);
                    return true;
                } else {
                    self.clipboard_history.suppress_next_update = suppress;
                    self.set_status("Select text in any app first, then press Instant AI hotkey");
                }
            }
            TrayAction::OpenPrayer => {
                self.fullscreen_hidden = false;
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                        hwnd,
                        windows::Win32::UI::WindowsAndMessaging::SW_SHOWNA,
                    );
                }
                self.expand_page(CarouselPage::Prayer);
            }
            TrayAction::FindMyPhone => {
                self.trigger_find_my_phone(hwnd);
            }
            TrayAction::ToggleStartup => {
                let target = !self.config.launch_at_startup;
                match crate::config::set_startup_enabled(target) {
                    Ok(()) => {
                        self.config.launch_at_startup = target;
                        let _ = crate::config::save_config(&self.config);
                        self.set_status(if target { "Startup enabled" } else { "Startup disabled" });
                    }
                    Err(e) => self.set_status(e),
                }
            }
            TrayAction::SelectDisplay(idx) => {
                if idx < self.monitors.len() {
                    self.config.monitor_index = idx;
                    let _ = crate::config::save_config(&self.config);
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            TrayAction::OpenSettings => {
                crate::win32::settings_window::open_or_focus(
                    hwnd,
                    &self.config,
                    &self.api_key,
                    &self.monitors,
                    SettingsSection::General,
                );
            }
            TrayAction::Exit => {
                logger::event("Exit requested via tray menu");
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                }
            }
        }
        false
    }

    pub fn begin_recording_at_rect(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) {
        self.notch_hwnd_raw = hwnd.0 as usize;
        if self.config.recorder.countdown_enabled {
            self.rec_pending_target_rect = Some((x, y, w, h));
            self.rec_countdown_until_ms = Some(get_tick_ms() + 3000);
            logger::event(&format!(
                "[recorder] 3s countdown started ({}x{} at {},{})",
                w, h, x, y
            ));
            self.collapse_to_pill();
            self.wake_collapsed();
        } else {
            let opts = RecordJobOptions::from_config(x, y, w, h, &self.config.recorder);
            self.screen_recorder.start_with_options(hwnd, opts);
            if let Ok(st) = self.screen_recorder.state.lock() {
                self.rec_state = st.clone();
            }
            self.rec_banner_until_ms = Some(get_tick_ms() + 2_600);
            self.collapse_to_pill();
            self.wake_collapsed();
        }
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn next_attach_id(&mut self) -> u64 {
        let id = self.ai_next_attach_id;
        self.ai_next_attach_id += 1;
        id
    }

    pub fn attach_image(&mut self, img: ImageAttachment) {
        let id = self.next_attach_id();
        self.ai_attachments
            .push(UniversalAttachment::from_image(id, img));
        self.dirty = true;
    }

    pub fn attach_clipboard_text(&mut self, text: String) {
        let id = self.next_attach_id();
        self.ai_attachments
            .push(UniversalAttachment::from_clipboard_text(id, text));
        self.dirty = true;
    }

    pub fn attach_universal(&mut self, att: UniversalAttachment) {
        self.ai_attachments.push(att);
        self.dirty = true;
    }

    pub fn active_persona_instruction(&self) -> String {
        self.config
            .ai_personas
            .iter()
            .find(|p| p.id == self.config.ai_active_persona)
            .map(|p| p.instruction.clone())
            .unwrap_or_default()
    }

    pub fn execute_action(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        action: UiAction,
    ) -> bool {
        logger::event(&format!("UiAction: {action:?}"));
        let mut wants_focus = false;
        match action {
            UiAction::ExpandTo(page) => {
                self.begin_origin_expand(page, self.cursor_pos.0, self.cursor_pos.1);
                if page == CarouselPage::Music {
                    self.maybe_fetch_lyrics(hwnd.0 as usize);
                }
            }
            UiAction::CollapseToPill => {
                self.collapse_to_pill();
            }
            UiAction::TogglePin => {
                self.pinned = !self.pinned;
                self.mouse_left_expanded_at = None;
                self.dirty = true;
            }
            UiAction::SelectPage(page) => {
                let page_changed = self.active_page != page;
                self.webcam_overlay_open = false;
                self.vol_popover_open = false;
                self.vol_popover_hover = false;
                self.active_page = page;
                self.ai_show_history_menu = false;
                self.ai_show_model_menu = false;
                if page_changed && self.config.motion_preset != MotionPreset::ReducedMotion {
                    self.content_sharpness_t.snap(0.0);
                    self.content_sharpness_t.set_target(1.0);
                }
                if page_changed {
                    self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                }
                if page != CarouselPage::Ai {
                    self.focused_field = FocusedField::None;
                }
                if page == CarouselPage::Music {
                    self.maybe_fetch_lyrics(hwnd.0 as usize);
                }
                self.set_carousel_target_shortest(page);
                self.sync_webcam_activation(hwnd);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::PrevPage => {
                self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                self.webcam_overlay_open = false;
                self.vol_popover_open = false;
                self.vol_popover_hover = false;
                let pages = self.enabled_pages();
                let cur_idx = pages.iter().position(|&p| p == self.active_page).unwrap_or(0);
                let prev = if cur_idx == 0 { pages.len() - 1 } else { cur_idx - 1 };
                let page = pages[prev];
                self.active_page = page;
                self.ai_show_history_menu = false;
                self.ai_show_model_menu = false;
                if page != CarouselPage::Ai {
                    self.focused_field = FocusedField::None;
                }
                if page == CarouselPage::Music {
                    self.maybe_fetch_lyrics(hwnd.0 as usize);
                }
                let next_target = self.page_pos.target.round() - 1.0;
                self.page_pos.set_target(next_target);
                self.sync_webcam_activation(hwnd);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::NextPage => {
                self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                self.webcam_overlay_open = false;
                self.vol_popover_open = false;
                self.vol_popover_hover = false;
                let pages = self.enabled_pages();
                let cur_idx = pages.iter().position(|&p| p == self.active_page).unwrap_or(0);
                let next = (cur_idx + 1) % pages.len().max(1);
                let page = pages[next];
                self.active_page = page;
                self.ai_show_history_menu = false;
                self.ai_show_model_menu = false;
                if page != CarouselPage::Ai {
                    self.focused_field = FocusedField::None;
                }
                if page == CarouselPage::Music {
                    self.maybe_fetch_lyrics(hwnd.0 as usize);
                }
                let next_target = self.page_pos.target.round() + 1.0;
                self.page_pos.set_target(next_target);
                self.sync_webcam_activation(hwnd);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::OpenSettingsSection(sec) => {
                crate::win32::settings_window::open_or_focus(
                    hwnd,
                    &self.config,
                    &self.api_key,
                    &self.monitors,
                    sec,
                );
            }
            UiAction::MediaPrev => {
                if let Some(m) = &self.media_ctrl {
                    m.send(MediaCommand::Previous);
                }
            }
            UiAction::MediaPlayPause => {
                if let Some(m) = &self.media_ctrl {
                    m.send(MediaCommand::TogglePlayPause);
                }
            }
            UiAction::MediaNext => {
                if let Some(m) = &self.media_ctrl {
                    m.send(MediaCommand::Next);
                }
            }
            UiAction::MediaFocusApp => {
                if crate::widgets::media::focus_media_source_app(&self.media.app_id) {
                    self.set_status("Focused media app");
                }
            }
            UiAction::MediaCycleSource => {
                if self.media.sessions.len() > 1 {
                    let cur_idx = self
                        .media
                        .sessions
                        .iter()
                        .position(|s| s.is_active || s.session_id.eq_ignore_ascii_case(&self.media.app_id))
                        .unwrap_or(0);
                    let next = &self.media.sessions[(cur_idx + 1) % self.media.sessions.len()];
                    let target_sid = next.session_id.clone();
                    let label = next.app_label.clone();
                    if let Some(m) = &self.media_ctrl {
                        m.send(MediaCommand::SelectSession(target_sid));
                    }
                    self.set_status(format!("Source -> {label}"));
                    self.dirty = true;
                } else if crate::widgets::media::focus_media_source_app(&self.media.app_id) {
                    self.set_status("Focused media app");
                }
            }
            UiAction::MediaSeekRatio(ratio) => {
                if self.media.duration_ms > 1_000 {
                    let target_ms = (self.media.duration_ms as f64 * ratio.clamp(0.0, 1.0) as f64)
                        .round() as i64;
                    if let Some(m) = &self.media_ctrl {
                        m.send(MediaCommand::SeekMs(target_ms));
                    }
                    self.media.position_ms = target_ms;
                    self.dirty = true;
                }
            }
            UiAction::MediaSeekMs(target_ms) => {
                let clamped = target_ms.clamp(0, self.media.duration_ms.max(target_ms).max(0));
                if let Some(m) = &self.media_ctrl {
                    m.send(MediaCommand::SeekMs(clamped));
                }
                self.media.position_ms = clamped;
                self.lyrics_manual_until = 0;
                self.dirty = true;
                self.set_status(format!(
                    "Seek -> {:02}:{:02}",
                    (clamped / 1000) / 60,
                    (clamped / 1000) % 60
                ));
            }
            UiAction::MediaSeekDeltaMs(delta_ms) => {
                if let Some(m) = &self.media_ctrl {
                    m.send(MediaCommand::SeekDeltaMs(delta_ms));
                }
                let next = (self.media.live_position_ms() + delta_ms)
                    .clamp(0, self.media.duration_ms.max(0));
                self.media.position_ms = next;
                self.dirty = true;
                let sec = delta_ms / 1000;
                self.set_status(if sec >= 0 { format!("Seek +{sec}s") } else { format!("Seek {sec}s") });
            }
            UiAction::MediaSetSpeed(pct_x100) => {
                let rate = (pct_x100 as f64 / 100.0).clamp(0.5, 4.0);
                if let Some(m) = &self.media_ctrl {
                    m.send(MediaCommand::SetPlaybackRate(rate));
                }
                self.media.playback_rate = rate;
                self.dirty = true;
                let lbl = if pct_x100 == 100 {
                    "1x".to_string()
                } else if pct_x100 == 150 {
                    "1.5x".to_string()
                } else if pct_x100 == 200 {
                    "2x".to_string()
                } else {
                    format!("{rate:.1}x")
                };
                self.set_status(format!("Speed -> {lbl}"));
            }
            UiAction::ToggleLyricsMode => {
                self.config.lyrics_mode = !self.config.lyrics_mode;
                let _ = crate::config::save_config(&self.config);
                if self.config.lyrics_mode {
                    self.maybe_fetch_lyrics(hwnd.0 as usize);
                }
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::ToggleMute => {
                if let Some(ep) = &self.audio_endpoint {
                    ep.toggle_mute();
                    self.volume = ep.current();
                    self.sync_remote_pc_status();
                    self.mute_shake_t.snap(0.0);
                    self.mute_shake_t.velocity = 14.0;
                    self.mute_shake_t.set_target(0.0);
                    self.show_hud(HudKind::Volume, 2200);
                }
            }
            UiAction::ToggleVolumePopover => {
                self.vol_popover_open = !self.vol_popover_open;
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::SetVolumeRatio(ratio) => {
                if let Some(ep) = &self.audio_endpoint {
                    ep.set_volume(ratio);
                    self.volume = ep.current();
                    self.sync_remote_pc_status();
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::LyricsScrollDelta(delta) => {
                self.lyrics_manual_until = get_tick_ms() + 4500;
                let max_h = (self.current_lyrics.lines.len().max(self.current_lyrics.plain_lines.len())
                    as f32
                    * 26.0
                    * self.effective_scale())
                .max(0.0);
                self.lyrics_manual_offset = (self.lyrics_scroll.target + delta).clamp(0.0, max_h);
                self.lyrics_scroll.set_target(self.lyrics_manual_offset);
                self.dirty = true;
            }
            UiAction::FocusTogglePlayPause => {
                self.focus_sounds.toggle();
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusSelectPreset(preset) => {
                self.config.focus_sound_preset = preset;
                self.config.focus_custom_audio_enabled = false;
                self.focus_sounds.set_preset(preset);
                if !self.focus_sounds.is_playing() {
                    let _ = self.focus_sounds.start();
                }
                let _ = crate::config::save_config(&self.config);
                self.set_status(format!("Focus: {}", preset.label()));
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusSetVolume(vol) => {
                let v = vol.clamp(0.0, 1.0);
                self.config.focus_sound_volume = v;
                self.focus_sounds.set_volume(v);
                self.dirty = true;
            }
            UiAction::FocusToggleCustomAudio => {
                if !self.config.focus_custom_audio_path.trim().is_empty() {
                    let next = !self.config.focus_custom_audio_enabled;
                    self.config.focus_custom_audio_enabled = next;
                    if next {
                        self.focus_sounds
                            .set_custom_audio(&self.config.focus_custom_audio_path, true);
                        if !self.focus_sounds.is_playing() {
                            let _ = self.focus_sounds.start();
                        }
                        self.set_status("Focus: Custom Track");
                    } else {
                        self.focus_sounds.set_preset(self.config.focus_sound_preset);
                        self.set_status(format!("Focus: {}", self.config.focus_sound_preset.label()));
                    }
                    let _ = crate::config::save_config(&self.config);
                    self.dirty = true;
                }
            }
            UiAction::FocusPickCustomAudio => {
                if let Some(p) = crate::win32::hooks::pick_audio_file(hwnd) {
                    let ps = p.to_string_lossy().into_owned();
                    self.config.focus_custom_audio_path = ps.clone();
                    self.config.focus_custom_audio_enabled = true;
                    self.focus_sounds.set_custom_audio(&ps, true);
                    if !self.focus_sounds.is_playing() {
                        let _ = self.focus_sounds.start();
                    }
                    let _ = crate::config::save_config(&self.config);
                    self.set_status("Loaded Custom Focus Track");
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::FocusTimerPreset(mins) => {
                let secs = mins.clamp(1, 180) * 60;
                self.focus_is_break = false;
                self.focus_timer_total_secs = secs;
                self.focus_timer_rem_secs = secs as f32;
                self.focus_timer_running = false;
                self.focus_side_paused = false;
                self.set_status(format!("Timer set to {mins} min"));
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusTimerToggle => {
                if self.focus_timer_rem_secs <= 0.5 {
                    self.focus_timer_rem_secs = self.focus_timer_total_secs.max(60) as f32;
                }
                self.focus_timer_running = !self.focus_timer_running;
                self.focus_side_paused = false;
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusTimerReset => {
                self.focus_is_break = false;
                self.focus_timer_running = false;
                self.focus_side_paused = false;
                self.focus_timer_rem_secs = self.focus_timer_total_secs.max(60) as f32;
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusIslandTogglePause => {
                if self.focus_timer_running {
                    self.focus_timer_running = false;
                    self.focus_side_paused = true;
                    self.set_status("Focus timer paused");
                } else if self.focus_side_paused {
                    if self.focus_timer_rem_secs <= 0.5 {
                        self.focus_timer_rem_secs = self.focus_timer_total_secs.max(60) as f32;
                    }
                    self.focus_timer_running = true;
                    self.focus_side_paused = false;
                    self.set_status("Focus timer resumed");
                }
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusIslandStop => {
                self.focus_is_break = false;
                self.focus_timer_running = false;
                self.focus_side_paused = false;
                self.focus_timer_rem_secs = self.focus_timer_total_secs.max(60) as f32;
                self.recompute_targets();
                self.set_status("Focus timer stopped");
                self.dirty = true;
            }
            UiAction::FocusToggleDeepMode => {
                let next = !self.deep_focus_active;
                self.set_deep_focus(next);
            }
            UiAction::FocusToggleAutoCycle => {
                self.config.focus_auto_cycle = !self.config.focus_auto_cycle;
                let _ = crate::config::save_config(&self.config);
                self.set_status(if self.config.focus_auto_cycle {
                    "Auto Focus/Break Cycle ON"
                } else {
                    "Auto Focus/Break Cycle OFF"
                });
                self.dirty = true;
            }
            UiAction::WebcamToggleOverlay => {
                if self.lifecycle != NotchLifecycle::Expanded {
                    self.expand_page(self.default_open_page());
                }
                self.webcam_overlay_open = !self.webcam_overlay_open;
                self.sync_webcam_activation(hwnd);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::WebcamClose => {
                self.webcam_overlay_open = false;
                if self.active_page == CarouselPage::Mirror {
                    let fallback = self
                        .enabled_pages()
                        .into_iter()
                        .find(|&p| p != CarouselPage::Mirror)
                        .unwrap_or(CarouselPage::Music);
                    self.active_page = fallback;
                    self.set_carousel_target_shortest(fallback);
                }
                self.sync_webcam_activation(hwnd);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::ToggleSystemMicMute => {
                match crate::widgets::audio_power::toggle_default_mic_mute() {
                    Ok(muted) => {
                        self.privacy.mic_muted = muted;
                        self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                        self.set_status(if muted {
                            "Microphone Muted"
                        } else {
                            "Microphone Unmuted"
                        });
                    }
                    Err(e) => {
                        self.set_status(format!("Mic mute failed: {e}"));
                    }
                }
                self.dirty = true;
            }
            UiAction::RecorderSetTarget(t) => {
                self.config.recorder.target = t;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderSetResolution(r) => {
                self.config.recorder.resolution = r;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderSetFps(f) => {
                self.config.recorder.fps = f;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderSetFormat(f) => {
                self.config.recorder.format = f;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderSetQuality(q) => {
                self.config.recorder.quality = q;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderToggleCursor => {
                self.config.recorder.show_cursor = !self.config.recorder.show_cursor;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderToggleSysAudio => {
                self.config.recorder.record_system_audio = !self.config.recorder.record_system_audio;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderToggleMicAudio => {
                self.config.recorder.record_mic_audio = !self.config.recorder.record_mic_audio;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderToggleExcludeNotch => {
                self.config.recorder.exclude_notch = !self.config.recorder.exclude_notch;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderToggleCountdown => {
                self.config.recorder.countdown_enabled = !self.config.recorder.countdown_enabled;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderToggleAutoShelf => {
                self.config.recorder.auto_add_shelf = !self.config.recorder.auto_add_shelf;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderStart => {
                if self.screen_recorder.is_recording() {
                    self.screen_recorder.stop();
                } else {
                    match self.config.recorder.target {
                        RecTarget::Region => {
                            let mode = match self.config.recorder.format {
                                RecFormat::Gif => crate::win32::snip::SnipMode::RecordRegionGif,
                                RecFormat::Mp4 => crate::win32::snip::SnipMode::RecordRegionMp4,
                            };
                            crate::win32::snip::start_screen_snip_mode(hwnd, mode);
                        }
                        RecTarget::FullScreen => {
                            let m = self.active_monitor().rect;
                            self.begin_recording_at_rect(hwnd, m.left, m.top, m.right - m.left, m.bottom - m.top);
                        }
                        RecTarget::ActiveWindow => {
                            let mut wr = windows::Win32::Foundation::RECT::default();
                            let fg = windows::Win32::Foundation::HWND(self.prev_foreground_hwnd as _);
                            let valid = !fg.0.is_null()
                                && fg != hwnd
                                && unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(fg)).as_bool() }
                                && unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(fg, &mut wr).is_ok() }
                                && (wr.right - wr.left) >= 64
                                && (wr.bottom - wr.top) >= 64;
                            if valid {
                                self.begin_recording_at_rect(hwnd, wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top);
                            } else {
                                let m = self.active_monitor().rect;
                                self.begin_recording_at_rect(hwnd, m.left, m.top, m.right - m.left, m.bottom - m.top);
                            }
                        }
                    }
                }
            }
            UiAction::RecorderStartGif => {
                self.config.recorder.format = RecFormat::Gif;
                crate::win32::snip::start_screen_snip_mode(
                    hwnd,
                    crate::win32::snip::SnipMode::RecordRegionGif,
                );
            }
            UiAction::RecorderStartMp4 => {
                self.config.recorder.format = RecFormat::Mp4;
                crate::win32::snip::start_screen_snip_mode(
                    hwnd,
                    crate::win32::snip::SnipMode::RecordRegionMp4,
                );
            }
            UiAction::RecorderTogglePause => {
                let p = self.screen_recorder.toggle_pause();
                self.rec_state.paused = p;
                self.set_status(if p { "Recording paused" } else { "Recording resumed" });
                self.dirty = true;
            }
            UiAction::RecorderCancelCountdown => {
                self.rec_countdown_until_ms = None;
                self.rec_pending_target_rect = None;
                self.set_status("Recording cancelled");
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::RecorderStop => {
                self.rec_countdown_until_ms = None;
                self.rec_banner_until_ms = None;
                self.rec_pending_target_rect = None;
                self.screen_recorder.stop();
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::NotificationDismiss => {
                self.active_notification = None;
                self.notif_reply_open = false;
                self.notif_reply_text.clear();
                if self.focused_field == FocusedField::NotificationReply {
                    self.focused_field = FocusedField::None;
                }
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::NotificationStartReply => {
                if self.active_notification.is_some() {
                    self.notif_reply_open = true;
                    self.focused_field = FocusedField::NotificationReply;
                    self.notif_expires_ms = get_tick_ms() + 120_000;
                    wants_focus = true;
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::NotificationSendReply => {
                if let Some(notif) = self.active_notification.clone() {
                    let reply = self.notif_reply_text.trim().to_string();
                    if reply.is_empty() {
                        self.set_status("Type a reply first");
                    } else {
                        match send_quick_reply(hwnd, &notif.app_name, &notif.title, &reply) {
                            Ok(auto_sent) => {
                                self.active_notification = None;
                                self.notif_reply_open = false;
                                self.notif_reply_text.clear();
                                if self.focused_field == FocusedField::NotificationReply {
                                    self.focused_field = FocusedField::None;
                                }
                                self.recompute_targets();
                                self.set_status(if auto_sent {
                                    format!("Replied to {}", notif.title)
                                } else {
                                    format!("Pasted reply into {}", notif.app_name)
                                });
                            }
                            Err(e) => self.set_status(e),
                        }
                    }
                    self.dirty = true;
                }
            }
            UiAction::NotificationDismissOs(id) => {
                self.notification_monitor.dismiss_os_notification(id);
                self.active_notification = None;
                self.notif_reply_open = false;
                self.notif_reply_text.clear();
                if self.focused_field == FocusedField::NotificationReply {
                    self.focused_field = FocusedField::None;
                }
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::NotificationMuteApp(app_name) => {
                let trimmed = app_name.trim().to_string();
                if !trimmed.is_empty()
                    && !self
                        .config
                        .muted_notification_apps
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case(&trimmed))
                {
                    self.config.muted_notification_apps.push(trimmed.clone());
                    let _ = crate::config::save_config(&self.config);
                }
                self.notification_monitor
                    .set_muted_apps(&self.config.muted_notification_apps);
                self.active_notification = None;
                self.notif_reply_open = false;
                self.notif_reply_text.clear();
                if self.focused_field == FocusedField::NotificationReply {
                    self.focused_field = FocusedField::None;
                }
                self.recompute_targets();
                self.set_status(format!("Muted notifications from {trimmed}"));
                self.dirty = true;
            }
            UiAction::DictationToggle => {
                if self.dictation_active {
                    self.finish_dictation(hwnd);
                } else if !self.dictation_processing {
                    self.start_dictation(hwnd);
                }
            }
            UiAction::DictationCancel => {
                self.cancel_dictation();
            }
            UiAction::SetShelfMode(mode) => {
                if self.shelf_mode != mode {
                    self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                    if self.config.motion_preset != MotionPreset::ReducedMotion {
                        self.expanded_sub_trans_t.snap(0.0);
                        self.expanded_sub_trans_t.set_target(1.0);
                    }
                }
                self.shelf_mode = mode;
                let seg_target = match mode {
                    ShelfMode::Files => 0.0,
                    ShelfMode::Clipboard => 1.0,
                    ShelfMode::Phone => 2.0,
                };
                self.seg_shelf_t.set_target(seg_target);
                self.shelf_scroll = 0.0;
                self.close_lightbox();
                if mode == ShelfMode::Phone
                    && self.config.phone_drop.paired_device.is_some()
                    && !self.phone_gallery_loading
                {
                    let now = get_tick_ms();
                    if self.phone_gallery_items.is_empty()
                        || now.saturating_sub(self.phone_gallery_last_fetch_ms) > 25_000
                    {
                        self.request_phone_gallery_refresh(hwnd);
                    }
                }
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::ShelfSelect(idx) => {
                self.selected_shelf_idx = Some(idx);
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::ShelfOpen(idx) => {
                self.selected_shelf_idx = Some(idx);
                self.shelf.open_item(idx);
            }
            UiAction::ShelfCopyPath(idx) => {
                if let Some(item) = self.shelf.items.get(idx) {
                    let s = item.path.to_string_lossy().into_owned();
                    let _ = clipboard::write_text(hwnd, &s);
                    self.set_status(format!("Copied path: {}", item.name));
                }
            }
            UiAction::ShelfReveal(idx) => {
                self.shelf.reveal_in_explorer(idx);
            }
            UiAction::ShelfSendToAi(idx) => {
                if let Some(item) = self.shelf.items.get(idx).cloned() {
                    let nid = self.next_attach_id();
                    match load_universal_file(nid, &item.path) {
                        Ok(att) => {
                            let lbl = att.label.clone();
                            self.attach_universal(att);
                            self.expand_page(CarouselPage::Ai);
                            self.focused_field = FocusedField::AiPrompt;
                            wants_focus = true;
                            self.set_status(format!("Attached {lbl} to Ask AI"));
                        }
                        Err(e) => self.set_status(e),
                    }
                }
            }
            UiAction::ShelfSharePhone(idx) => {
                self.share_shelf_file_phone(hwnd, idx);
            }
            UiAction::ShelfClosePhoneShare => {
                if let Some(mut srv) = self.phone_drop_server.take() {
                    srv.stop_now();
                }
                self.dirty = true;
            }
            UiAction::ShelfPhoneOpenSettings => {
                self.open_phone_drop_settings(hwnd, "");
                if let Some(dev) = self.config.phone_drop.paired_device.clone() {
                    spawn_probe_phone_status(
                        hwnd,
                        dev,
                        self.config.phone_drop.pair_token.clone(),
                        self.phone_pair_mailbox.clone(),
                    );
                }
            }
            UiAction::PhoneRecvOpenFolder => {
                if let Some((ref info, _)) = self.phone_recv_banner {
                    crate::widgets::shelf::reveal_path_in_explorer(&info.path);
                } else {
                    let dir = self.config.phone_drop.effective_receive_dir();
                    open_shell_target(&dir.to_string_lossy());
                }
            }
            UiAction::PhoneRecvPreview => {
                self.shelf_mode = ShelfMode::Files;
                self.seg_shelf_t.snap(0.0);
                self.expand_page(CarouselPage::Shelf);
                if !self.shelf.items.is_empty() {
                    self.open_lightbox(hwnd, LightboxTarget::Shelf(0));
                }
            }
            UiAction::PhoneGalleryRefresh => {
                self.request_phone_gallery_refresh(hwnd);
            }
            UiAction::PhonePhotoQuickLook(id) => {
                if let Some(item) = self.phone_gallery_items.iter().find(|p| p.id == id).cloned() {
                    if let Some((dev, tok)) = self.require_paired_phone(hwnd) {
                        self.set_status("Loading full-res photo from phone...");
                        spawn_download_phone_photo(
                            hwnd,
                            dev,
                            tok,
                            item.id,
                            item.name,
                            PhonePhotoAction::QuickLook,
                            self.phone_photo_mailbox.clone(),
                        );
                    }
                }
            }
            UiAction::PhonePhotoDownloadCopy(id) => {
                if let Some(item) = self.phone_gallery_items.iter().find(|p| p.id == id).cloned() {
                    if let Some((dev, tok)) = self.require_paired_phone(hwnd) {
                        self.set_status(format!("Downloading {}...", item.name));
                        spawn_download_phone_photo(
                            hwnd,
                            dev,
                            tok,
                            item.id,
                            item.name,
                            PhonePhotoAction::DownloadCopy,
                            self.phone_photo_mailbox.clone(),
                        );
                    }
                }
            }
            UiAction::PhonePhotoSendToAi(id) => {
                if let Some(item) = self.phone_gallery_items.iter().find(|p| p.id == id).cloned() {
                    if let Some((dev, tok)) = self.require_paired_phone(hwnd) {
                        self.set_status(format!("Attaching {} to Ask AI...", item.name));
                        spawn_download_phone_photo(
                            hwnd,
                            dev,
                            tok,
                            item.id,
                            item.name,
                            PhonePhotoAction::SendToAi,
                            self.phone_photo_mailbox.clone(),
                        );
                    }
                }
            }
            UiAction::PhoneNotifStartReply => {
                if self.phone_notif_banner.as_ref().is_some_and(|b| b.can_reply && !b.is_call) {
                    if !self.phone_notif_reply_open {
                        self.notif_reply_text.clear();
                    }
                    self.phone_notif_reply_open = true;
                    self.focused_field = FocusedField::NotificationReply;
                    if let Some(ref mut b) = self.phone_notif_banner {
                        b.expires_ms = get_tick_ms() + 120_000;
                    }
                    self.hud_until_tick = get_tick_ms() + 120_000;
                    wants_focus = true;
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::PhoneNotifSendReply => {
                if let Some(b) = self.phone_notif_banner.clone() {
                    let reply = self.notif_reply_text.trim().to_string();
                    if reply.is_empty() {
                        self.set_status("Type a reply first");
                    } else if let Some((dev, tok)) = self.require_paired_phone(hwnd) {
                        self.phone_notif_reply_open = false;
                        self.notif_reply_text.clear();
                        if self.focused_field == FocusedField::NotificationReply {
                            self.focused_field = FocusedField::None;
                        }
                        self.phone_notif_banner = None;
                        self.hud_kind = None;
                        self.recompute_targets();
                        self.set_status(format!("Sending reply to {}...", b.title));
                        spawn_reply_phone_notification(
                            hwnd,
                            dev,
                            tok,
                            b.reply_key,
                            reply,
                            self.phone_reply_mailbox.clone(),
                        );
                    }
                    self.dirty = true;
                }
            }
            UiAction::PhoneNotifDismiss => {
                self.phone_notif_banner = None;
                self.phone_notif_reply_open = false;
                self.notif_reply_text.clear();
                if self.focused_field == FocusedField::NotificationReply {
                    self.focused_field = FocusedField::None;
                }
                if self.hud_kind == Some(HudKind::PhoneContinuity) {
                    self.hud_kind = None;
                }
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::ShelfBluetoothSend(idx) => {
                if let Some(item) = self.shelf.items.get(idx) {
                    match launch_bluetooth_send(&item.path) {
                        Ok(()) => self.set_status(format!("Bluetooth wizard opened for {}", item.name)),
                        Err(e) => self.set_status(e),
                    }
                }
            }
            UiAction::ShelfWindowsShare(idx) => {
                if let Some(item) = self.shelf.items.get(idx) {
                    match crate::widgets::phone_drop::launch_windows_share(hwnd, &item.path) {
                        Ok(()) => self.set_status(format!("Windows Share opened for {}", item.name)),
                        Err(e) => self.set_status(e),
                    }
                }
            }
            UiAction::ShelfRemove(idx) => {
                if self.lightbox_target == Some(LightboxTarget::Shelf(idx)) {
                    self.close_lightbox();
                }
                if self.selected_shelf_idx == Some(idx) {
                    self.selected_shelf_idx = None;
                }
                self.shelf.remove_at(idx);
                self.dirty = true;
            }
            UiAction::ShelfTogglePin(idx) => {
                if let Some(pinned) = self.shelf.toggle_pin(idx) {
                    self.set_status(if pinned {
                        "Pinned on Shelf (auto-clean protected)"
                    } else {
                        "Unpinned from Shelf"
                    });
                }
                self.dirty = true;
            }
            UiAction::ShelfClear => {
                match self.shelf_mode {
                    ShelfMode::Files => {
                        self.shelf.clear();
                        self.selected_shelf_idx = None;
                        self.close_lightbox();
                        self.set_status("Files shelf cleared");
                    }
                    ShelfMode::Clipboard => {
                        self.clipboard_history.clear();
                        self.close_lightbox();
                        let pinned_cnt = self.clipboard_history.items.len();
                        if pinned_cnt > 0 {
                            self.set_status(format!("Cleared unpinned (kept {pinned_cnt} pinned)"));
                        } else {
                            self.set_status("Clipboard history cleared");
                        }
                    }
                    ShelfMode::Phone => {
                        self.request_phone_gallery_refresh(hwnd);
                    }
                }
                self.dirty = true;
            }
            UiAction::ShelfScrollDelta(delta) => {
                if self.shelf_mode == ShelfMode::Clipboard {
                    self.clip_scroll_x =
                        (self.clip_scroll_x + delta).clamp(0.0, self.clip_max_scroll_x.max(0.0));
                } else {
                    let raw = self.shelf_scroll + delta;
                    if raw < 0.0 {
                        self.shelf_scroll = 0.0;
                        self.shelf_scroll_overscroll = (raw * 0.28).clamp(-18.0, 0.0);
                    } else if raw > self.shelf_max_scroll {
                        self.shelf_scroll = self.shelf_max_scroll;
                        self.shelf_scroll_overscroll =
                            ((raw - self.shelf_max_scroll) * 0.28).clamp(0.0, 18.0);
                    } else {
                        self.shelf_scroll = raw;
                    }
                }
                self.dirty = true;
            }
            UiAction::ClipFocusSearch => {
                self.focused_field = FocusedField::ClipSearch;
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::ClipClearSearch => {
                self.clip_search_query.clear();
                self.clip_scroll_x = 0.0;
                self.dirty = true;
            }
            UiAction::ClipScrollDelta(delta) => {
                self.clip_scroll_x =
                    (self.clip_scroll_x + delta).clamp(0.0, self.clip_max_scroll_x.max(0.0));
                self.dirty = true;
            }
            UiAction::ClipOcrImage(id) => {
                if let Some(entry) = self.clipboard_history.items.iter().find(|e| e.id == id).cloned() {
                    if let ClipboardPayload::Image(img) = entry.payload {
                        self.set_status("Running EN/AR OCR on image...");
                        crate::win32::ocr::spawn_offline_ocr_image_bytes(hwnd.0 as usize, img.bytes);
                    }
                }
            }
            UiAction::ShelfOpenTransform(idx) => {
                if let Some(item) = self.shelf.items.get(idx) {
                    crate::win32::transform_window::open_with_files(
                        hwnd,
                        vec![item.path.clone()],
                        self.config.transform_presets.clone(),
                    );
                }
            }
            UiAction::ClipRestore(id) => {
                self.selected_clip_id = Some(id);
                wants_focus = true;
                if self.clipboard_history.restore_item(hwnd, id).is_some() {
                    self.set_status("Restored to clipboard");
                }
            }
            UiAction::ClipSelect(id) => {
                self.selected_clip_id = Some(id);
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::ClipTogglePin(id) => {
                if let Some(pinned) = self.clipboard_history.toggle_pin(id) {
                    self.selected_clip_id = Some(id);
                    wants_focus = true;
                    self.set_status(if pinned { "Pinned to top" } else { "Unpinned" });
                }
                self.dirty = true;
            }
            UiAction::ClipTranslate(id) => {
                if let Some(entry) = self.clipboard_history.items.iter().find(|e| e.id == id).cloned() {
                    if let ClipboardPayload::Text(text) = entry.payload {
                        self.start_instant_translate(hwnd, text);
                    }
                }
            }
            UiAction::TranslateCopy => {
                let txt = self.translation_pill.translated.clone();
                if !txt.trim().is_empty() && !self.translation_pill.loading {
                    let _ = clipboard::write_text(hwnd, &txt);
                    self.translation_pill.visible = false;
                    self.translation_pill.pill_t.set_target(0.0);
                    self.set_status("Translation copied to clipboard ✓");
                }
                self.dirty = true;
            }
            UiAction::TranslateDismiss => {
                self.translation_pill.visible = false;
                self.translation_pill.pill_t.set_target(0.0);
                self.dirty = true;
            }
            UiAction::ClipSmartAction(id) => {
                self.selected_clip_id = Some(id);
                wants_focus = true;
                if let Some(entry) = self.clipboard_history.items.iter().find(|e| e.id == id).cloned() {
                    match entry.smart_kind() {
                        SmartClipKind::Color { next_label, next_value, .. } => {
                            let _ = clipboard::write_text(hwnd, &next_value);
                            logger::event(&format!("[clipboard-smart] converted color -> {next_label}: {next_value}"));
                            self.set_status(format!("Copied {next_label}: {next_value}"));
                        }
                        SmartClipKind::MathResult { result, .. } => {
                            let _ = clipboard::write_text(hwnd, &result);
                            logger::event(&format!("[clipboard-smart] copied result: {result}"));
                            self.set_status(format!("Copied = {result}"));
                        }
                        SmartClipKind::Url { url, badge, .. } => {
                            logger::event(&format!("[clipboard-smart] opening {badge}: {url}"));
                            open_shell_target(&url);
                            self.set_status(format!("Opened {badge}"));
                        }
                        SmartClipKind::CodeJson { lang, pretty_json } => {
                            if let Some(pretty) = pretty_json {
                                let _ = clipboard::write_text(hwnd, &pretty);
                                logger::event("[clipboard-smart] formatted JSON & copied");
                                self.set_status("Formatted JSON -> Copied");
                            } else if let ClipboardPayload::Text(t) = entry.payload {
                                self.attach_clipboard_text(t);
                                self.expand_page(CarouselPage::Ai);
                                self.ai_prompt = format!("Explain this {lang} snippet concisely.");
                                self.dispatch_gemini_request(hwnd);
                            }
                        }
                        SmartClipKind::FilePath { path } => {
                            let arg = format!("/select,\"{path}\"");
                            let _ = std::process::Command::new("explorer.exe").arg(&arg).spawn();
                            logger::event(&format!("[clipboard-smart] revealed path: {path}"));
                            self.set_status("Revealed in Explorer");
                        }
                        SmartClipKind::Plain => {}
                    }
                }
                self.dirty = true;
            }
            UiAction::ClipSendToAi(id) => {
                if let Some(entry) = self
                    .clipboard_history
                    .items
                    .iter()
                    .find(|e| e.id == id)
                    .cloned()
                {
                    match entry.payload {
                        ClipboardPayload::Text(t) => self.attach_clipboard_text(t),
                        ClipboardPayload::Image(img) => self.attach_image(img),
                    }
                    self.expand_page(CarouselPage::Ai);
                    self.focused_field = FocusedField::AiPrompt;
                    wants_focus = true;
                    self.set_status("Attached to Ask AI");
                }
            }
            UiAction::ClipSendToPhone(id) => {
                if let Some(entry) = self
                    .clipboard_history
                    .items
                    .iter()
                    .find(|e| e.id == id)
                    .cloned()
                {
                    if let Some((dev, tok)) = self.require_paired_phone(hwnd) {
                        let phone_name = dev.phone_name.clone();
                        match entry.payload {
                            ClipboardPayload::Text(t) => {
                                spawn_send_clipboard_text_to_phone(
                                    hwnd,
                                    dev,
                                    tok,
                                    t,
                                    self.phone_continuity_mailbox.clone(),
                                    false,
                                );
                                self.set_status(format!("Sending clipboard to {phone_name}..."));
                            }
                            ClipboardPayload::Image(img) => {
                                spawn_send_clipboard_image_to_phone(
                                    hwnd,
                                    dev,
                                    tok,
                                    img.label,
                                    img.bytes,
                                    self.phone_continuity_mailbox.clone(),
                                    false,
                                );
                                self.set_status(format!("Sending image to {phone_name}..."));
                            }
                        }
                    }
                }
            }
            UiAction::ClipOpenUrlOnPhone(id) => {
                if let Some(entry) = self
                    .clipboard_history
                    .items
                    .iter()
                    .find(|e| e.id == id)
                    .cloned()
                {
                    let url_opt = match entry.smart_kind() {
                        SmartClipKind::Url { url, .. } => Some(url),
                        _ => match &entry.payload {
                            ClipboardPayload::Text(t) => extract_first_http_url(t),
                            _ => None,
                        },
                    };
                    if let Some(url) = url_opt {
                        if let Some((dev, tok)) = self.require_paired_phone(hwnd) {
                            let phone_name = dev.phone_name.clone();
                            spawn_open_url_on_phone(
                                hwnd,
                                dev,
                                tok,
                                url,
                                self.phone_continuity_mailbox.clone(),
                            );
                            self.set_status(format!("Opening link on {phone_name}..."));
                        }
                    } else {
                        self.set_status("No valid HTTP/HTTPS link on card");
                    }
                }
            }
            UiAction::ClipRemove(id) => {
                self.clipboard_history.remove_by_id(id);
                if self.lightbox_target == Some(LightboxTarget::Clipboard(id)) {
                    self.close_lightbox();
                }
                if self.selected_clip_id == Some(id) {
                    self.selected_clip_id = None;
                }
                self.dirty = true;
            }
            UiAction::LightboxOpenClip(id) => {
                self.open_lightbox(hwnd, LightboxTarget::Clipboard(id));
                wants_focus = true;
            }
            UiAction::LightboxOpenShelf(idx) => {
                self.open_lightbox(hwnd, LightboxTarget::Shelf(idx));
                wants_focus = true;
            }
            UiAction::LightboxClose => {
                self.close_lightbox();
            }
            UiAction::LightboxCopy => {
                match self.lightbox_target.clone() {
                    Some(LightboxTarget::Clipboard(id)) => {
                        if self.clipboard_history.restore_item(hwnd, id).is_some() {
                            self.set_status("Copied to clipboard");
                        }
                    }
                    Some(LightboxTarget::Shelf(idx)) => {
                        if !self.text_preview.is_empty() {
                            let _ = clipboard::write_text(hwnd, &self.text_preview);
                            self.set_status("Copied preview text");
                        } else if let Some(item) = self.shelf.items.get(idx) {
                            let s = item.path.to_string_lossy().into_owned();
                            let _ = clipboard::write_text(hwnd, &s);
                            self.set_status(format!("Copied path: {}", item.name));
                        }
                    }
                    Some(LightboxTarget::PhonePhoto(path)) => {
                        if let Some(att) = clipboard::load_image_file(path.as_path()) {
                            match clipboard::write_image(hwnd, &att) {
                                Ok(()) => self.set_status("Copied phone photo to clipboard"),
                                Err(e) => self.set_status(e),
                            }
                        }
                    }
                    None => {}
                }
            }
            UiAction::LightboxSendToAi => {
                match self.lightbox_target.clone() {
                    Some(LightboxTarget::Clipboard(id)) => {
                        if let Some(entry) = self.clipboard_history.items.iter().find(|e| e.id == id).cloned() {
                            match entry.payload {
                                ClipboardPayload::Image(img) => self.attach_image(img),
                                ClipboardPayload::Text(t) => self.attach_clipboard_text(t),
                            }
                            self.close_lightbox();
                            self.expand_page(CarouselPage::Ai);
                            self.focused_field = FocusedField::AiPrompt;
                            wants_focus = true;
                            self.set_status("Sent to Ask AI");
                        }
                    }
                    Some(LightboxTarget::Shelf(idx)) => {
                        if let Some(item) = self.shelf.items.get(idx).cloned() {
                            let nid = self.next_attach_id();
                            match load_universal_file(nid, &item.path) {
                                Ok(att) => {
                                    let lbl = att.label.clone();
                                    self.attach_universal(att);
                                    self.close_lightbox();
                                    self.expand_page(CarouselPage::Ai);
                                    self.focused_field = FocusedField::AiPrompt;
                                    wants_focus = true;
                                    self.set_status(format!("Sent {lbl} to Ask AI"));
                                }
                                Err(e) => self.set_status(e),
                            }
                        }
                    }
                    Some(LightboxTarget::PhonePhoto(path)) => {
                        let nid = self.next_attach_id();
                        match load_universal_file(nid, &path) {
                            Ok(att) => {
                                self.attach_universal(att);
                                self.close_lightbox();
                                self.expand_page(CarouselPage::Ai);
                                self.focused_field = FocusedField::AiPrompt;
                                wants_focus = true;
                                self.set_status("Attached phone photo to Ask AI");
                            }
                            Err(e) => self.set_status(e),
                        }
                    }
                    None => {}
                }
            }
            UiAction::LightboxSaveAs => {
                match self.lightbox_target.clone() {
                    Some(LightboxTarget::Clipboard(id)) => {
                        if let Some(entry) = self.clipboard_history.items.iter().find(|e| e.id == id).cloned() {
                            if let ClipboardPayload::Image(img) = entry.payload {
                                let def_name = format!("Nens_Clipboard_{id}.png");
                                if let Some(dst) = save_image_file_dialog(hwnd, &def_name) {
                                    match clipboard::save_image_to_disk(&img, &dst) {
                                        Ok(()) => self.set_status(format!(
                                            "Saved {}",
                                            dst.file_name().and_then(|s| s.to_str()).unwrap_or("image")
                                        )),
                                        Err(e) => self.set_status(e),
                                    }
                                }
                            }
                        }
                    }
                    Some(LightboxTarget::Shelf(idx)) => {
                        self.shelf.reveal_in_explorer(idx);
                    }
                    Some(LightboxTarget::PhonePhoto(path)) => {
                        crate::widgets::shelf::reveal_path_in_explorer(&path);
                    }
                    None => {}
                }
            }
            UiAction::LightboxOpenExternal => {
                match self.lightbox_target {
                    Some(LightboxTarget::Shelf(idx)) => {
                        self.shelf.open_item(idx);
                    }
                    Some(LightboxTarget::PhonePhoto(ref path)) => {
                        crate::widgets::shelf::shell_open(path);
                    }
                    _ => {}
                }
            }
            UiAction::LightboxPreviewPlayPause => {
                self.media_preview.toggle_play_pause();
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::LightboxPreviewStop => {
                self.media_preview.stop();
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::LightboxPreviewSeekRatio(r) => {
                self.media_preview.seek_ratio(r);
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::LightboxPreviewVolRatio(r) => {
                self.media_preview.set_volume(r);
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::LightboxPreviewToggleMute => {
                self.media_preview.toggle_mute();
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::LightboxPdfPrevPage => {
                let target_p = {
                    let Ok(g) = self.pdf_preview.shared.lock() else { return false };
                    g.path.clone().map(|p| (p, g.page_index.saturating_sub(1)))
                };
                if let Some((path, prev_idx)) = target_p {
                    self.pdf_preview.request_page(hwnd, path, prev_idx);
                    wants_focus = true;
                    self.dirty = true;
                }
            }
            UiAction::LightboxPdfNextPage => {
                let target_p = {
                    let Ok(g) = self.pdf_preview.shared.lock() else { return false };
                    g.path.clone().map(|p| {
                        let max_idx = g.page_count.saturating_sub(1);
                        (p, (g.page_index + 1).min(max_idx))
                    })
                };
                if let Some((path, next_idx)) = target_p {
                    self.pdf_preview.request_page(hwnd, path, next_idx);
                    wants_focus = true;
                    self.dirty = true;
                }
            }
            UiAction::LightboxScrollDelta(delta) => {
                self.lightbox_scroll = (self.lightbox_scroll + delta).clamp(0.0, self.lightbox_max_scroll);
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::AiFocusPrompt => {
                self.focused_field = FocusedField::AiPrompt;
                wants_focus = true;
                self.dirty = true;
            }
            UiAction::AiPickAnyFile => {
                if let Some(path) = pick_any_attachment_file(hwnd) {
                    let nid = self.next_attach_id();
                    match load_universal_file(nid, &path) {
                        Ok(att) => {
                            let lbl = att.label.clone();
                            let sz = att.formatted_size();
                            self.attach_universal(att);
                            self.set_status(format!("Attached {lbl} ({sz})"));
                        }
                        Err(e) => self.set_status(e),
                    }
                }
                self.dirty = true;
            }
            UiAction::AiAttachClipboard => {
                if let Some(img) = clipboard::read_image(hwnd) {
                    let lbl = img.label.clone();
                    self.attach_image(img);
                    self.set_status(format!("Attached {lbl}"));
                } else if let Some(txt) = clipboard::read_text(hwnd) {
                    let tr = txt.trim().to_string();
                    if tr.is_empty() {
                        self.set_status("Clipboard text is empty");
                    } else {
                        let len = tr.chars().count();
                        self.attach_clipboard_text(tr);
                        self.set_status(format!("Attached clipboard ({len} chars)"));
                    }
                } else {
                    self.set_status("Nothing usable found on clipboard");
                }
                self.dirty = true;
            }
            UiAction::AiStartSnip => {
                crate::win32::snip::start_screen_snip(hwnd);
            }
            UiAction::AiStartOcr => {
                crate::win32::ocr::set_ocr_runtime_config(
                    self.config.ocr_language,
                    self.config.ocr_use_gemini_vision,
                    self.config.ocr_vision_fallback,
                    self.api_key.clone(),
                );
                crate::win32::snip::start_screen_snip_mode(hwnd, crate::win32::snip::SnipMode::Ocr);
            }
            UiAction::AiContinuityCamera => {
                if let Some((dev, tok)) = self.require_paired_phone(hwnd) {
                    let pname = dev.phone_name.clone();
                    spawn_request_continuity_camera(
                        hwnd,
                        dev,
                        tok,
                        true,
                        self.phone_continuity_mailbox.clone(),
                    );
                    self.set_status(format!("Take a photo on {pname} -> Ask AI..."));
                }
            }
            UiAction::ShelfContinuityCamera => {
                if let Some((dev, tok)) = self.require_paired_phone(hwnd) {
                    let pname = dev.phone_name.clone();
                    spawn_request_continuity_camera(
                        hwnd,
                        dev,
                        tok,
                        false,
                        self.phone_continuity_mailbox.clone(),
                    );
                    self.set_status(format!("Take a photo on {pname} -> Shelf..."));
                }
            }
            UiAction::FindMyPhoneRing => {
                self.trigger_find_my_phone(hwnd);
            }
            UiAction::AiRemoveAttachment(id) => {
                self.ai_attachments.retain(|a| a.id != id);
                self.dirty = true;
            }
            UiAction::AiToggleVoice => {
                if self.voice_recorder.is_recording() {
                    match self.voice_recorder.stop() {
                        Ok(Some(aud)) => {
                            let secs = aud.duration_secs;
                            self.ai_audio = Some(aud);
                            self.set_status(format!("Recorded {secs:.1}s voice — sending"));
                            self.dispatch_gemini_request(hwnd);
                        }
                        Ok(None) => {}
                        Err(err) => self.set_status(err),
                    }
                } else {
                    self.ai_audio = None;
                    match self.voice_recorder.start(hwnd) {
                        Ok(()) => self.set_status("Recording mic... click Stop & Send"),
                        Err(err) => self.set_status(err),
                    }
                }
                self.dirty = true;
            }
            UiAction::AiToggleWebSearch => {
                self.config.ai_web_search = !self.config.ai_web_search;
                let _ = crate::config::save_config(&self.config);
                self.set_status(if self.config.ai_web_search {
                    "Google Search Grounding: ON"
                } else {
                    "Google Search Grounding: OFF"
                });
                self.dirty = true;
            }
            UiAction::AiSelectPersona(pid) => {
                if let Some(p) = self.config.ai_personas.iter().find(|p| p.id == pid) {
                    self.config.ai_active_persona = pid;
                    let pname = p.name.clone();
                    let _ = crate::config::save_config(&self.config);
                    self.set_status(format!("Persona: {pname}"));
                    self.dirty = true;
                }
            }
            UiAction::AiSend => {
                if self.voice_recorder.is_recording() {
                    if let Ok(Some(aud)) = self.voice_recorder.stop() {
                        self.ai_audio = Some(aud);
                    }
                }
                self.dispatch_gemini_request(hwnd);
            }
            UiAction::AiCopyResponse => {
                if let Some(last) = self.ai_history.back() {
                    if let Some(Ok(text)) = &last.response {
                        let _ = clipboard::write_text(hwnd, text);
                        self.set_status("Copied AI response");
                    }
                }
            }
            UiAction::AiCopyCodeBlock(idx) => {
                if let Some(code) = self.ai_code_snippets.get(idx) {
                    let _ = clipboard::write_text(hwnd, code);
                    self.ai_copied_code_idx = Some(idx);
                    self.ai_copied_code_flash_ms = get_tick_ms() + 1800;
                    self.set_status("Copied code snippet");
                    self.dirty = true;
                }
            }
            UiAction::AiCopyTurn(idx) => {
                if let Some(turn) = self.ai_history.get(idx) {
                    if let Some(Ok(text)) = &turn.response {
                        let _ = clipboard::write_text(hwnd, text);
                        self.set_status("Copied reply");
                    }
                }
            }
            UiAction::AiSpeakTurn(idx) => {
                if let Some(turn) = self.ai_history.get(idx) {
                    if let Some(Ok(text)) = &turn.response {
                        self.tts.speak_turn(
                            hwnd,
                            idx,
                            text,
                            &self.api_key,
                            self.config.tts_voice_pref,
                        );
                        self.tts_state = self.tts.snapshot();
                        if let Some(err) = &self.tts_state.last_error {
                            self.set_status(err.clone());
                        }
                        self.dirty = true;
                    }
                }
            }
            UiAction::AiStopSpeak => {
                self.tts.stop();
                self.tts_state = self.tts.snapshot();
                self.dirty = true;
            }
            UiAction::AiRegenerateTurn(idx) => {
                if !self.ai_busy && idx < self.ai_history.len() {
                    let was_last = idx + 1 == self.ai_history.len();
                    let saved_prompt = self.ai_history[idx].prompt.clone();
                    while self.ai_history.len() > idx {
                        self.ai_history.pop_back();
                    }
                    self.refresh_ai_code_snippets();
                    self.ai_prompt = saved_prompt;
                    if was_last && self.ai_attachments.is_empty() {
                        self.ai_attachments = self.ai_last_sent_attachments.clone();
                    }
                    if was_last && self.ai_audio.is_none() {
                        self.ai_audio = self.ai_last_sent_audio.clone();
                    }
                    self.dispatch_gemini_request(hwnd);
                }
            }
            UiAction::AiEditTurn(idx) => {
                if !self.ai_busy && idx < self.ai_history.len() {
                    let was_last = idx + 1 == self.ai_history.len();
                    if self.ai_edit_backup.is_none() {
                        self.ai_edit_backup = Some(AiEditBackup {
                            turns: self.ai_history.iter().cloned().collect(),
                            attachments: self.ai_last_sent_attachments.clone(),
                            audio: self.ai_last_sent_audio.clone(),
                        });
                    }
                    let saved_prompt = self.ai_history[idx].prompt.clone();
                    while self.ai_history.len() > idx {
                        self.ai_history.pop_back();
                    }
                    self.refresh_ai_code_snippets();
                    self.ai_editing_idx = Some(idx);
                    self.ai_prompt = saved_prompt.clone();
                    self.ai_editor.set_text_and_caret(saved_prompt, false);
                    if was_last && self.ai_attachments.is_empty() {
                        self.ai_attachments = self.ai_last_sent_attachments.clone();
                    }
                    self.focused_field = FocusedField::AiPrompt;
                    wants_focus = true;
                    self.set_status("Editing prompt — press Enter to resend or Esc to cancel");
                    self.dirty = true;
                }
            }
            UiAction::AiCancelEdit => {
                self.cancel_ai_edit();
                wants_focus = true;
            }
            UiAction::AiClearHistory => {
                self.ai_history.clear();
                self.ai_code_snippets.clear();
                self.ai_prompt.clear();
                self.ai_editing_idx = None;
                self.ai_edit_backup = None;
                self.ai_attachments.clear();
                self.ai_last_sent_attachments.clear();
                self.ai_audio = None;
                self.ai_last_sent_audio = None;
                self.ai_scroll = 0.0;
                self.ai_pin_to_bottom = true;
                self.ai_show_history_menu = false;
                self.ai_confirm_clear_history = false;
                self.ai_show_model_menu = false;
                self.ai_current_chat_id = next_epoch_session_id();
                self.ai_editor.clear();
                self.dirty = true;
            }
            UiAction::AiNewChat => {
                self.cancel_ai_edit();
                self.sync_saved_chat_history();
                self.ai_history.clear();
                self.ai_code_snippets.clear();
                self.ai_prompt.clear();
                self.ai_editor.clear();
                self.ai_attachments.clear();
                self.ai_last_sent_attachments.clear();
                self.ai_audio = None;
                self.ai_last_sent_audio = None;
                self.ai_scroll = 0.0;
                self.ai_pin_to_bottom = true;
                self.ai_show_history_menu = false;
                self.ai_confirm_clear_history = false;
                self.ai_show_model_menu = false;
                self.ai_current_chat_id = next_epoch_session_id();
                self.set_status("Started new AI chat");
                self.dirty = true;
            }
            UiAction::AiToggleHistoryMenu => {
                self.ai_show_history_menu = !self.ai_show_history_menu;
                self.ai_confirm_clear_history = false;
                self.ai_show_model_menu = false;
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::AiLoadChat(chat_id) => {
                self.cancel_ai_edit();
                self.sync_saved_chat_history();
                if let Some(chat) = self.ai_saved_chats.iter().find(|c| c.id == chat_id).cloned() {
                    self.ai_current_chat_id = chat.id;
                    self.ai_history = chat.turns.into_iter().collect();
                    self.refresh_ai_code_snippets();
                    self.ai_pin_to_bottom = true;
                    self.ai_scroll = self.ai_max_scroll;
                    self.ai_show_history_menu = false;
                    self.ai_confirm_clear_history = false;
                    self.recompute_targets();
                    self.set_status(format!("Loaded: {}", chat.title));
                    self.dirty = true;
                }
            }
            UiAction::AiDeleteChat(chat_id) => {
                let prev_len = self.ai_saved_chats.len();
                self.ai_saved_chats.retain(|c| c.id != chat_id);
                if self.ai_saved_chats.len() != prev_len {
                    save_saved_ai_chats(&self.ai_saved_chats);
                }
                if self.ai_current_chat_id == chat_id {
                    self.ai_editing_idx = None;
                    self.ai_edit_backup = None;
                    self.ai_history.clear();
                    self.ai_code_snippets.clear();
                    self.ai_scroll = 0.0;
                    self.ai_current_chat_id = get_tick_ms().max(1);
                }
                self.ai_confirm_clear_history = false;
                self.set_status("Deleted conversation permanently");
                self.dirty = true;
            }
            UiAction::AiDeleteAllSavedChats => {
                if !self.ai_confirm_clear_history {
                    self.ai_confirm_clear_history = true;
                    self.dirty = true;
                } else {
                    self.ai_confirm_clear_history = false;
                    self.ai_saved_chats.clear();
                    save_saved_ai_chats(&self.ai_saved_chats);
                    self.ai_editing_idx = None;
                    self.ai_edit_backup = None;
                    self.ai_history.clear();
                    self.ai_code_snippets.clear();
                    self.ai_scroll = 0.0;
                    self.ai_show_history_menu = false;
                    self.ai_current_chat_id = get_tick_ms().max(1);
                    self.set_status("Cleared all saved AI chats permanently");
                    self.dirty = true;
                }
            }
            UiAction::AiSetMode(mode) => {
                if self.ai_mode != mode {
                    self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                    if self.config.motion_preset != MotionPreset::ReducedMotion {
                        self.expanded_sub_trans_t.snap(0.0);
                        self.expanded_sub_trans_t.set_target(1.0);
                    }
                    self.ai_mode = mode;
                    self.ai_show_history_menu = false;
                    self.ai_show_model_menu = false;
                    self.ai_confirm_clear_history = false;
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::AiLiveToggle => {
                if self.live_session.is_active() {
                    self.live_session.stop();
                    self.live_state = self.live_session.snapshot();
                    self.set_status("Ended Gemini Live session");
                } else {
                    let mon_rect = self.active_monitor().rect;
                    let model = self.config.ai_live_model.clone();
                    let voice = self.config.tts_voice_pref.gemini_voice().to_string();
                    self.live_session.start(
                        hwnd,
                        &self.api_key,
                        &model,
                        &voice,
                        mon_rect,
                        self.live_screen_pref,
                    );
                    self.live_state = self.live_session.snapshot();
                }
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::AiLiveToggleScreenShare => {
                self.live_screen_pref = !self.live_screen_pref;
                if self.live_session.is_active() {
                    self.live_session.set_screen_share(hwnd, self.live_screen_pref);
                    self.live_state = self.live_session.snapshot();
                }
                self.set_status(if self.live_screen_pref {
                    "Live Screen Share: ON (excluding Nens)"
                } else {
                    "Live Screen Share: OFF"
                });
                self.dirty = true;
            }
            UiAction::AiLiveToggleMicMute => {
                let muted = self.live_session.toggle_mic_muted();
                self.live_state = self.live_session.snapshot();
                self.set_status(if muted { "Live Mic Muted" } else { "Live Mic Unmuted" });
                self.dirty = true;
            }
            UiAction::AiLiveStop => {
                self.live_session.stop();
                self.live_state = self.live_session.snapshot();
                self.set_status("Ended Gemini Live session");
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::AiToggleModelMenu => {
                self.ai_show_model_menu = !self.ai_show_model_menu;
                self.ai_model_menu_scroll = 0.0;
                self.ai_show_history_menu = false;
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::AiModelScrollDelta(delta) => {
                self.ai_model_menu_scroll =
                    (self.ai_model_menu_scroll + delta).clamp(0.0, self.ai_model_menu_max_scroll);
                self.dirty = true;
            }
            UiAction::AiSelectModel(m) => {
                crate::widgets::gemini::invalidate_model_cooldown(&m);
                match self.ai_mode {
                    AiMode::Chat => self.config.ai_model = m.clone(),
                    AiMode::Live => self.config.ai_live_model = m.clone(),
                }
                self.ai_show_model_menu = false;
                self.recompute_targets();
                let _ = crate::config::save_config(&self.config);
                self.set_status(format!("{} Model: {m}", self.ai_mode.label()));
                self.dirty = true;
            }
            UiAction::AiRefreshModels => {
                if !self.ai_models_busy {
                    self.ai_models_busy = true;
                    self.set_status("Fetching all live Gemini models...");
                    spawn_fetch_models(
                        hwnd.0 as usize,
                        self.ai_models_mailbox.clone(),
                        self.api_key.clone(),
                    );
                    self.dirty = true;
                }
            }
            UiAction::AiScrollDelta(delta) => {
                let raw = self.ai_scroll + delta;
                if raw < 0.0 {
                    self.ai_scroll = 0.0;
                    self.ai_scroll_overscroll = (raw * 0.28).clamp(-18.0, 0.0);
                } else if raw >= self.ai_max_scroll {
                    self.ai_scroll = self.ai_max_scroll;
                    self.ai_scroll_overscroll =
                        ((raw - self.ai_max_scroll) * 0.28).clamp(0.0, 18.0);
                } else {
                    self.ai_scroll = raw;
                }
                if delta < -0.5 && self.ai_scroll < (self.ai_max_scroll - 8.0).max(0.0) {
                    self.ai_pin_to_bottom = false;
                } else if delta > 0.5 && self.ai_scroll >= (self.ai_max_scroll - 4.0).max(0.0) {
                    self.ai_pin_to_bottom = true;
                }
                self.dirty = true;
            }
            UiAction::PrayerToggleReminders => {
                self.config.prayer.reminders_enabled = !self.config.prayer.reminders_enabled;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::PrayerToggleChime => {
                self.config.prayer.chime_enabled = !self.config.prayer.chime_enabled;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::PrayerTestAlert => {
                let next = self
                    .prayer
                    .snapshot
                    .as_ref()
                    .map(|s| s.next_prayer)
                    .unwrap_or(PrayerKind::Asr);
                let now = get_tick_ms();
                if let Some(snap) = &mut self.prayer.snapshot {
                    snap.active_reminder = Some(next);
                    snap.reminder_expires_tick = now + 10_000;
                }
                if self.config.prayer.chime_enabled {
                    play_prayer_chime();
                }
                self.collapse_to_pill();
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::PrayerDismissAlert => {
                self.prayer.dismiss_reminder();
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::OpenUpdateUrl => {
                if let Some(upd) = &self.available_update {
                    let target = if !upd.download_url.is_empty() {
                        &upd.download_url
                    } else {
                        &upd.html_url
                    };
                    let _ = open_url_in_default_browser(target);
                    self.set_status(format!("Opened {} release", upd.version_tag));
                }
            }
            UiAction::DismissUpdatePill => {
                self.update_pill_dismissed = true;
                self.update_pill_t.set_target(0.0);
                self.dirty = true;
            }
            UiAction::OnboardingSelectStyle(st) => {
                if self.onboarding_active && self.onboarding_step == 1 {
                    self.focused_field = FocusedField::OnboardingApiKey;
                    wants_focus = true;
                } else {
                    self.config.shape_mode = st;
                    let _ = crate::config::save_config(&self.config);
                    self.recompute_targets();
                }
                self.dirty = true;
            }
            UiAction::OnboardingNextStep => {
                if self.onboarding_step == 1 {
                    let trimmed = self.onboarding_api_input.trim().to_string();
                    self.api_key = trimmed.clone();
                    let _ = crate::config::save_dpapi_key(&trimmed);
                }
                if self.onboarding_step < 2 {
                    self.onboarding_step += 1;
                    self.onboarding_step_dir = 1.0;
                    self.onboarding_step_t.snap(0.0);
                    self.onboarding_step_t.set_target(1.0);
                    if self.onboarding_step == 2 {
                        self.refresh_onboarding_qr();
                    }
                    self.focused_field = if self.onboarding_step == 1 {
                        FocusedField::OnboardingApiKey
                    } else {
                        FocusedField::None
                    };
                } else {
                    self.onboarding_active = false;
                    self.focused_field = FocusedField::None;
                    self.config.onboarding_completed = true;
                    let _ = crate::config::save_config(&self.config);
                    self.set_status("Welcome to Nens ✓");
                }
                self.dirty = true;
            }
            UiAction::OnboardingPrevStep => {
                if self.onboarding_step > 0 {
                    self.onboarding_step -= 1;
                    self.onboarding_step_dir = -1.0;
                    self.onboarding_step_t.snap(0.0);
                    self.onboarding_step_t.set_target(1.0);
                    self.focused_field = if self.onboarding_step == 1 {
                        FocusedField::OnboardingApiKey
                    } else {
                        FocusedField::None
                    };
                    self.dirty = true;
                }
            }
            UiAction::OnboardingSkip | UiAction::OnboardingFinish => {
                if self.onboarding_step == 1 && !self.onboarding_api_input.trim().is_empty() {
                    let trimmed = self.onboarding_api_input.trim().to_string();
                    self.api_key = trimmed.clone();
                    let _ = crate::config::save_dpapi_key(&trimmed);
                }
                self.onboarding_active = false;
                self.focused_field = FocusedField::None;
                self.config.onboarding_completed = true;
                let _ = crate::config::save_config(&self.config);
                self.set_status("Welcome to Nens ✓");
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::ToggleAppVolumeDrawer => {
                self.app_volume_drawer_open = !self.app_volume_drawer_open;
                if self.app_volume_drawer_open {
                    self.audio_output_popover_open = false;
                    self.notif_inbox_open = false;
                    self.app_mixer_scroll = 0.0;
                    self.trigger_app_audio_poll_async();
                }
                self.dirty = true;
            }
            UiAction::RefreshAppVolumes => {
                self.trigger_app_audio_poll_async();
                self.dirty = true;
            }
            UiAction::ToggleAppMute(pid) => {
                if let Some(s) = self.app_audio_sessions.iter_mut().find(|a| a.pid == pid) {
                    let next_m = !s.muted;
                    if let Ok((v, m)) = crate::widgets::audio_power::set_app_audio_volume(pid, None, Some(next_m)) {
                        s.volume_pct = v;
                        s.muted = m;
                    }
                }
                self.dirty = true;
            }
            UiAction::ToggleFocusSoundMix(kind) => {
                let idx = kind.index();
                let next = !self.config.focus_mixer_active[idx];
                self.config.focus_mixer_active[idx] = next;
                self.config.focus_custom_audio_enabled = false;
                // Keep at least one layer or allow turning everything off smoothly
                let any_on = self.config.focus_mixer_active.iter().any(|&b| b);
                self.sync_focus_sound_mix();
                if any_on && !self.focus_sounds.is_playing() {
                    let _ = self.focus_sounds.start();
                } else if !any_on && self.focus_sounds.is_playing() {
                    self.focus_sounds.stop();
                }
                self.set_status(if next {
                    format!("+ {} layer ON", kind.label())
                } else {
                    format!("− {} layer OFF", kind.label())
                });
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::SaveFocusCustomMix => {
                let n = self.config.focus_custom_mixes.len() + 1;
                let active_names: Vec<&str> = FocusSoundKind::ALL
                    .iter()
                    .filter(|k| self.config.focus_mixer_active[k.index()])
                    .take(2)
                    .map(|k| k.label())
                    .collect();
                let name = if active_names.is_empty() {
                    format!("Custom Mix #{n}")
                } else {
                    format!("{} Mix", active_names.join(" + "))
                };
                self.config.focus_custom_mixes.push(FocusCustomMix {
                    name: name.clone(),
                    active: self.config.focus_mixer_active,
                    volumes: self.config.focus_mixer_volumes,
                });
                if self.config.focus_custom_mixes.len() > 6 {
                    self.config.focus_custom_mixes.remove(0);
                }
                let _ = crate::config::save_config(&self.config);
                self.set_status(format!("Saved '{name}'"));
                self.dirty = true;
            }
            UiAction::ApplyFocusCustomMix(name) => {
                if let Some(m) = self.config.focus_custom_mixes.iter().find(|x| x.name == name).cloned() {
                    self.config.focus_mixer_active = m.active;
                    self.config.focus_mixer_volumes = m.volumes;
                    self.config.focus_custom_audio_enabled = false;
                    self.sync_focus_sound_mix();
                    if self.config.focus_mixer_active.iter().any(|&b| b) && !self.focus_sounds.is_playing() {
                        let _ = self.focus_sounds.start();
                    }
                    self.set_status(format!("Mix: {name}"));
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::DeleteFocusCustomMix(name) => {
                self.config.focus_custom_mixes.retain(|x| x.name != name);
                let _ = crate::config::save_config(&self.config);
                self.set_status(format!("Deleted '{name}'"));
                self.dirty = true;
            }
            UiAction::CopyAiSelection => {
                if let Some(txt) = self.selected_ai_text() {
                    let _ = clipboard::write_text(hwnd, &txt);
                    self.set_status(format!("Copied {} chars", txt.chars().count()));
                }
                self.ai_ctx_menu_pt = None;
                self.dirty = true;
            }
            UiAction::ToggleMirrorSource(phone) => {
                self.mirror_use_phone_cam = phone;
                self.sync_webcam_activation(hwnd);
                self.set_status(if phone { "Mirror: Phone Camera" } else { "Mirror: PC Webcam" });
                self.dirty = true;
            }
            UiAction::ToggleNotifInbox => {
                self.notif_inbox_open = !self.notif_inbox_open;
                if self.notif_inbox_open {
                    self.app_volume_drawer_open = false;
                    self.audio_output_popover_open = false;
                    self.notif_inbox_scroll = 0.0;
                    for item in &mut self.notif_inbox {
                        item.is_read = true;
                    }
                } else {
                    self.inbox_reply_id = None;
                    self.inbox_reply_text.clear();
                    if self.focused_field == FocusedField::NotificationReply && self.active_notification.is_none() && self.phone_notif_banner.is_none() {
                        self.focused_field = FocusedField::None;
                    }
                }
                self.dirty = true;
            }
            UiAction::NotifInboxMarkAllRead => {
                for item in &mut self.notif_inbox {
                    item.is_read = true;
                }
                self.dirty = true;
            }
            UiAction::NotifInboxClearAll => {
                self.notif_inbox.clear();
                self.notif_inbox_scroll = 0.0;
                self.inbox_reply_id = None;
                self.inbox_reply_text.clear();
                self.dirty = true;
            }
            UiAction::NotifInboxDismiss(id) => {
                self.notif_inbox.retain(|n| n.id != id);
                if self.inbox_reply_id == Some(id) {
                    self.inbox_reply_id = None;
                    self.inbox_reply_text.clear();
                    self.focused_field = FocusedField::None;
                }
                self.dirty = true;
            }
            UiAction::NotifInboxOpenReply(id) => {
                if self.inbox_reply_id == Some(id) {
                    self.inbox_reply_id = None;
                    self.inbox_reply_text.clear();
                    self.focused_field = FocusedField::None;
                } else {
                    self.inbox_reply_id = Some(id);
                    self.inbox_reply_text.clear();
                    self.focused_field = FocusedField::NotificationReply;
                    wants_focus = true;
                }
                self.dirty = true;
            }
            UiAction::NotifInboxSendReply(id) => {
                let reply = self.inbox_reply_text.trim().to_string();
                if reply.is_empty() {
                    self.set_status("Type a reply first");
                } else if let Some(item) = self.notif_inbox.iter().find(|n| n.id == id).cloned() {
                    match item.source {
                        StoredNotificationSource::Phone => {
                            if !item.reply_key.is_empty() {
                                if let Some((dev, tok)) = self.require_paired_phone(hwnd) {
                                    spawn_reply_phone_notification(
                                        hwnd,
                                        dev,
                                        tok,
                                        item.reply_key,
                                        reply,
                                        self.phone_reply_mailbox.clone(),
                                    );
                                    if let Some(m) = self.notif_inbox.iter_mut().find(|n| n.id == id) {
                                        m.replied = true;
                                        m.is_read = true;
                                    }
                                    self.inbox_reply_id = None;
                                    self.inbox_reply_text.clear();
                                    self.focused_field = FocusedField::None;
                                    self.set_status(format!("Replied to {} ✓", item.title));
                                }
                            } else {
                                self.set_status("Direct reply unavailable for this notification");
                            }
                        }
                        StoredNotificationSource::Windows => {
                            let hwnd_raw = hwnd.0 as usize;
                            let app_name = item.app_name.clone();
                            let title = item.title.clone();
                            std::thread::Builder::new()
                                .name("NensWinReply".into())
                                .spawn(move || {
                                    let _ = send_quick_reply(
                                        windows::Win32::Foundation::HWND(hwnd_raw as *mut _),
                                        &app_name,
                                        &title,
                                        &reply,
                                    );
                                })
                                .ok();
                            if let Some(m) = self.notif_inbox.iter_mut().find(|n| n.id == id) {
                                m.replied = true;
                                m.is_read = true;
                            }
                            self.inbox_reply_id = None;
                            self.inbox_reply_text.clear();
                            self.focused_field = FocusedField::None;
                            self.set_status(format!("Replied to {}", item.title));
                        }
                    }
                    self.dirty = true;
                }
            }
            UiAction::FocusMixerScroll(dir) => {
                let delta = (dir as f32) * 122.0;
                self.focus_mixer_scroll_x = (self.focus_mixer_scroll_x + delta)
                    .clamp(0.0, self.focus_mixer_max_scroll_x.max(0.0));
                self.dirty = true;
            }
            UiAction::SetShelfFileFilter(filter) => {
                if self.shelf_file_filter != filter {
                    self.shelf_file_filter = filter;
                    self.shelf_scroll = 0.0;
                    self.selected_shelf_idx = None;
                    self.dirty = true;
                }
            }
            UiAction::ToggleAudioOutputPopover => {
                self.audio_output_popover_open = !self.audio_output_popover_open;
                if self.audio_output_popover_open {
                    self.app_volume_drawer_open = false;
                    self.notif_inbox_open = false;
                    self.audio_output_devices = enumerate_audio_outputs();
                    self.last_audio_outputs_poll_ms = get_tick_ms();
                }
                self.dirty = true;
            }
            UiAction::RefreshAudioOutputs => {
                self.audio_output_devices = enumerate_audio_outputs();
                self.last_audio_outputs_poll_ms = get_tick_ms();
                self.dirty = true;
            }
            UiAction::SelectAudioOutput(dev_id) => {
                match set_default_audio_output(&dev_id) {
                    Ok(()) => {
                        for d in &mut self.audio_output_devices {
                            d.is_default = d.id == dev_id;
                        }
                        let dev_name = self
                            .audio_output_devices
                            .iter()
                            .find(|d| d.id == dev_id)
                            .map(|d| d.name.clone())
                            .unwrap_or_else(|| "Audio Output".into());
                        self.audio_output_popover_open = false;
                        self.set_status(format!("Output: {dev_name}"));
                    }
                    Err(e) => {
                        self.set_status(format!("Switch failed: {e}"));
                    }
                }
                self.dirty = true;
            }
        }
        if self.ai_editor.text != self.ai_prompt {
            self.ai_editor.set_text_and_caret(self.ai_prompt.clone(), false);
        }
        wants_focus || self.focused_field != FocusedField::None
    }

    pub fn cancel_ai_edit(&mut self) -> bool {
        if self.ai_editing_idx.take().is_some() {
            if let Some(bk) = self.ai_edit_backup.take() {
                self.ai_history = bk.turns.into_iter().collect();
                self.ai_last_sent_attachments = bk.attachments;
                self.ai_last_sent_audio = bk.audio;
                self.refresh_ai_code_snippets();
            }
            self.ai_prompt.clear();
            self.ai_editor.clear();
            self.ai_attachments.clear();
            self.ai_audio = None;
            self.ai_pin_to_bottom = true;
            self.set_status("Edit cancelled");
            self.dirty = true;
            return true;
        }
        self.ai_edit_backup = None;
        false
    }

    pub fn refresh_live_state(&mut self) {
        self.live_state = self.live_session.snapshot();
        if let Some(err) = &self.live_state.last_error {
            self.set_status(err.clone());
        }
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn dispatch_gemini_request(&mut self, hwnd: windows::Win32::Foundation::HWND) {
        if self.ai_mode == AiMode::Live {
            self.execute_action(hwnd, UiAction::AiLiveToggle);
            return;
        }
        if self.ai_busy {
            return;
        }
        if self.ai_prompt.trim().is_empty() && self.ai_attachments.is_empty() && self.ai_audio.is_none()
        {
            self.set_status("Type a prompt, drop any file, snip screen, or record voice");
            return;
        }
        self.ai_editing_idx = None;
        self.ai_edit_backup = None;
        self.ai_request_seq += 1;
        let req_id = self.ai_request_seq;
        let prompt = self.ai_prompt.clone();
        let attachments = std::mem::take(&mut self.ai_attachments);
        let aud = self.ai_audio.take();
        self.ai_last_sent_attachments = attachments.clone();
        self.ai_last_sent_audio = aud.clone();

        let att_labels: Vec<String> = attachments.iter().map(|a| a.label.clone()).collect();
        let has_image = attachments
            .iter()
            .any(|a| a.kind == crate::widgets::gemini::AttachmentKind::Image);
        let prior_turns: Vec<AiTurn> = self.ai_history.iter().cloned().collect();
        let web_search = self.config.ai_web_search;
        let sys_inst = self.active_persona_instruction();

        self.ai_history.push_back(AiTurn {
            prompt: if prompt.trim().is_empty() && aud.is_some() {
                format!("[Voice {:.1}s]", aud.as_ref().map(|a| a.duration_secs).unwrap_or(0.0))
            } else if prompt.trim().is_empty() && !att_labels.is_empty() {
                format!("[Attached {}]", att_labels.join(", "))
            } else {
                prompt.clone()
            },
            attachment_labels: att_labels,
            has_image,
            has_voice: aud.is_some(),
            response: Some(Ok(String::new())),
            model_used: self.config.ai_model.clone(),
            fallback_from: None,
            web_grounded: web_search,
            latency_ms: None,
            input_tokens: None,
            output_tokens: None,
            sources: Vec::new(),
        });
        while self.ai_history.len() > 6 {
            self.ai_history.pop_front();
        }
        self.ai_prompt.clear();
        self.ai_editor.clear();
        // Always stay pinned to the bottom on send so user sees "Thinking with Gemini..." immediately.
        self.ai_pin_to_bottom = true;
        self.ai_scroll = self.ai_max_scroll;
        self.ai_busy = true;
        self.ai_show_history_menu = false;
        self.ai_show_model_menu = false;
        self.app_volume_drawer_open = false;
        self.audio_output_popover_open = false;
        self.notif_inbox_open = false;
        self.inbox_reply_id = None;
        self.inbox_reply_text.clear();
        self.notch_resizing = false;
        self.notch_resize_preview_preset = None;
        self.dirty = true;

        logger::event(&format!(
            "Dispatching Gemini streaming request #{req_id}: model={}, web={}, persona={}, prompt_len={}, attachments={}, has_voice={}",
            self.config.ai_model,
            web_search,
            self.config.ai_active_persona,
            prompt.len(),
            attachments.len(),
            aud.is_some()
        ));

        spawn_gemini_request(
            hwnd.0 as usize,
            self.ai_mailbox.clone(),
            self.ai_stream_mailbox.clone(),
            req_id,
            self.api_key.clone(),
            self.config.ai_model.clone(),
            prior_turns,
            prompt,
            attachments,
            aud,
            web_search,
            sys_inst,
            self.config.ai_auto_fallback,
            self.config.effective_chat_models(),
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelZone {
    Ignore,
    ScrollLightbox,
    ScrollNotifInbox,
    ScrollAppMixer,
    ScrollModelMenu,
    ScrollAiChat,
    ScrollShelfList,
    ScrollFocusMixer,
    ScrollLyrics,
    SwitchTab,
}

#[inline]
fn point_in_opt_rect(r: Option<(f32, f32, f32, f32)>, lx: f32, ly: f32) -> bool {
    if let Some((l, t, right, b)) = r {
        lx >= l && lx <= right && ly >= t && ly <= b
    } else {
        false
    }
}

impl AppState {
    pub fn classify_wheel_zone(&self, lx: f32, ly: f32, shift_down: bool) -> WheelZone {
        if self.lightbox_target.is_some() {
            if !self.text_preview.is_empty() {
                return WheelZone::ScrollLightbox;
            }
            return WheelZone::Ignore;
        }
        if self.notif_inbox_open && point_in_opt_rect(self.notif_inbox_bounds_dip, lx, ly) {
            return WheelZone::ScrollNotifInbox;
        }
        if self.app_volume_drawer_open
            && self.active_page == CarouselPage::Music
            && point_in_opt_rect(self.app_mixer_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollAppMixer;
        }
        if self.active_page == CarouselPage::Focus
            && point_in_opt_rect(self.focus_mixer_bounds_dip, lx, ly)
            && self.focus_mixer_max_scroll_x > 1.0
        {
            return WheelZone::ScrollFocusMixer;
        }
        if self.ai_show_model_menu && point_in_opt_rect(self.ai_model_menu_bounds_dip, lx, ly) {
            return WheelZone::ScrollModelMenu;
        }
        if self.active_page == CarouselPage::Ai
            && !shift_down
            && point_in_opt_rect(self.ai_scroll_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollAiChat;
        }
        if self.active_page == CarouselPage::Shelf
            && !shift_down
            && point_in_opt_rect(self.shelf_scroll_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollShelfList;
        }
        let (pl, _pt, pw, ph) = self.last_pill_bounds;
        if self.active_page == CarouselPage::Music
            && self.config.lyrics_mode
            && !shift_down
            && self.lyrics_max_scroll > 1.0
            && lx >= (pl + pw * 0.44)
            && lx <= (pl + pw - 32.0)
            && ly >= 38.0
            && ly <= (ph - 26.0)
        {
            return WheelZone::ScrollLyrics;
        }
        WheelZone::SwitchTab
    }

    pub fn handle_dropped_files_at(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        paths: Vec<PathBuf>,
        client_dip: Option<(f32, f32)>,
    ) {
        let on_phone_target = self.drag_over_phone_drop
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Shelf
                && self.shelf_mode == ShelfMode::Files
                && client_dip.is_some_and(|(dx, dy)| {
                    self.shelf_phone_drop_bounds_dip
                        .is_some_and(|(l, t, r, b)| dx >= l && dx <= r && dy >= t && dy <= b)
                }));
        self.drag_hover = false;
        self.drag_over_phone_drop = false;
        logger::event(&format!(
            "Dropped {} file(s) (phone_target={}): {:?}",
            paths.len(),
            on_phone_target,
            paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>()
        ));
        if on_phone_target {
            self.shelf.add_paths(paths.clone());
            self.send_files_to_paired_phone(hwnd, paths);
            self.recompute_targets();
            self.dirty = true;
            return;
        }
        if self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Ai {
            let mut ok_count = 0usize;
            let mut single_desc = None;
            let mut last_err = None;
            for p in &paths {
                let nid = self.next_attach_id();
                match load_universal_file(nid, p) {
                    Ok(att) => {
                        single_desc = Some(format!("Attached {} ({})", att.label, att.formatted_size()));
                        self.attach_universal(att);
                        ok_count += 1;
                    }
                    Err(e) => {
                        last_err = Some(e);
                    }
                }
            }
            if ok_count == 1 {
                if let Some(msg) = single_desc {
                    self.set_status(msg);
                }
            } else if ok_count > 1 {
                self.set_status(format!("Attached {ok_count} files to Gemini"));
            } else if let Some(err) = last_err {
                self.set_status(err);
            }
            self.recompute_targets();
            self.dirty = true;
            return;
        }
        let added = self.shelf.add_paths(paths);
        self.shelf_mode = ShelfMode::Files;
        self.seg_shelf_t.snap(0.0);
        self.shelf_drop_bounce_t.snap(0.72);
        self.shelf_drop_bounce_t.set_target(1.0);
        self.expand_page(CarouselPage::Shelf);
        if added > 0 {
            self.set_status(format!("Added {added} item(s) to Shelf (paths only)"));
        } else {
            self.set_status("Item(s) already in Shelf");
        }
    }
}

#[inline]
pub fn get_tick_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

pub fn next_epoch_session_id() -> u64 {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_else(|_| get_tick_ms());
    let bump = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ms.saturating_add(bump).max(1)
}

fn open_shell_target(url: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::RECT;

    fn test_monitors() -> Vec<MonitorRect> {
        vec![
            MonitorRect {
                name: "Primary".into(),
                rect: RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
                is_primary: true,
            },
            MonitorRect {
                name: "Secondary".into(),
                rect: RECT { left: 1920, top: 0, right: 3840, bottom: 1080 },
                is_primary: false,
            },
        ]
    }

    #[test]
    fn outside_click_collapses_and_uses_dedicated_timer() {
        let mut cfg = AppConfig::default();
        cfg.hide_delay_secs = 8.0;
        cfg.outside_click_hide_delay_secs = 1.0;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.expand_page(CarouselPage::Music);
        assert_eq!(app.lifecycle, NotchLifecycle::Expanded);

        app.collapse_from_outside_click();
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);
        assert!(app.collapsed_via_outside_click);
        let since = app.collapsed_since.unwrap();

        // At 0.5s it should still stay Collapsed; by 1.2s (dedicated outside_click_hide_delay_secs) it hides!
        assert!(!app.evaluate_auto_hide(since + 500));
        assert!(app.evaluate_auto_hide(since + 1200));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
    }

    #[test]
    fn infinite_carousel_shortest_path_and_droplet_switch() {
        let mut cfg = AppConfig::default();
        cfg.motion_preset = MotionPreset::ReducedMotion;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        let last_idx = (app.enabled_pages().len() - 1) as f32;
        let last_page = *app.enabled_pages().last().unwrap();
        app.expand_page(last_page);
        app.page_pos.snap(last_idx);

        // Shortest path from last page to first page wraps +1 step forward rather than rewinding!
        app.set_carousel_target_shortest(CarouselPage::Music);
        assert!((app.page_pos.target - (last_idx + 1.0)).abs() < 0.01);

        // Monitor switch in ReducedMotion updates index directly and flags monitor_just_switched
        app.begin_monitor_switch(1);
        assert_eq!(app.config.monitor_index, 1);
        assert!(app.monitor_just_switched);
    }

    #[test]
    fn strict_wheel_zone_routing_isolated_inside_ai_and_shelf() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        app.expand_page(CarouselPage::Ai);
        app.ai_scroll_bounds_dip = Some((295.0, 90.0, 825.0, 290.0));
        app.ai_model_menu_bounds_dip = Some((295.0, 64.0, 560.0, 260.0));
        // Even at zero/min/max scroll boundaries, wheel INSIDE chat borders MUST scroll chat ONLY
        app.ai_scroll = 0.0;
        app.ai_max_scroll = 0.0;
        assert_eq!(app.classify_wheel_zone(560.0, 180.0, false), WheelZone::ScrollAiChat);
        assert_eq!(app.classify_wheel_zone(296.0, 91.0, false), WheelZone::ScrollAiChat);
        assert_eq!(app.classify_wheel_zone(824.0, 289.0, false), WheelZone::ScrollAiChat);

        // Outside chat borders (left/right outer margins before chevrons, top header, bottom page dots) switches tabs!
        assert_eq!(app.classify_wheel_zone(265.0, 180.0, false), WheelZone::SwitchTab);
        assert_eq!(app.classify_wheel_zone(855.0, 180.0, false), WheelZone::SwitchTab);
        assert_eq!(app.classify_wheel_zone(560.0, 22.0, false), WheelZone::SwitchTab);
        assert_eq!(app.classify_wheel_zone(560.0, 405.0, false), WheelZone::SwitchTab);

        // Model picker open intercepts wheel inside menu bounds
        app.ai_show_model_menu = true;
        assert_eq!(app.classify_wheel_zone(400.0, 150.0, false), WheelZone::ScrollModelMenu);
        app.ai_show_model_menu = false;

        // Shelf inner borders isolate scrolling strictly from outer margins
        app.expand_page(CarouselPage::Shelf);
        app.shelf_scroll_bounds_dip = Some((295.0, 72.0, 825.0, 220.0));
        assert_eq!(app.classify_wheel_zone(500.0, 140.0, false), WheelZone::ScrollShelfList);
        assert_eq!(app.classify_wheel_zone(268.0, 140.0, false), WheelZone::SwitchTab);

        // Lightbox active ignores wheel cleanly (or scrolls when previewing text)
        app.lightbox_target = Some(LightboxTarget::Clipboard(42));
        assert_eq!(app.classify_wheel_zone(500.0, 140.0, false), WheelZone::Ignore);
        app.text_preview = "Sample code\nline 2".into();
        assert_eq!(app.classify_wheel_zone(500.0, 140.0, false), WheelZone::ScrollLightbox);
    }

    #[test]
    fn ai_personas_web_toggle_edit_and_lightbox_transitions() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        app.expand_page(CarouselPage::Ai);
        assert!(!app.config.ai_web_search);
        app.execute_action(hwnd, UiAction::AiToggleWebSearch);
        assert!(app.config.ai_web_search);

        app.execute_action(hwnd, UiAction::AiSelectPersona("code".into()));
        assert_eq!(app.config.ai_active_persona, "code");
        assert!(!app.active_persona_instruction().is_empty());

        app.ai_history.push_back(crate::widgets::gemini::AiTurn {
            prompt: "Old question".into(),
            attachment_labels: vec![],
            has_image: false,
            has_voice: false,
            response: Some(Ok("Old answer".into())),
            model_used: "gemini-2.5-flash".into(),
            fallback_from: None,
            web_grounded: false,
            latency_ms: Some(900),
            input_tokens: Some(10),
            output_tokens: Some(20),
            sources: vec![],
        });
        app.execute_action(hwnd, UiAction::AiEditTurn(0));
        assert_eq!(app.ai_prompt, "Old question");
        assert_eq!(app.focused_field, FocusedField::AiPrompt);

        app.execute_action(hwnd, UiAction::LightboxOpenClip(7));
        assert_eq!(app.lightbox_target, Some(LightboxTarget::Clipboard(7)));
        assert_eq!(app.lightbox_t.target, 1.0);
        app.execute_action(hwnd, UiAction::LightboxClose);
        assert_eq!(app.lightbox_target, None);
        assert_eq!(app.lightbox_t.target, 0.0);
    }

    #[test]
    fn eyes_only_peek_lifecycle_and_auto_hide() {
        let mut cfg = AppConfig::default();
        cfg.mascot_eyes_enabled = true;
        cfg.mascot_peek_enabled = true;
        cfg.mascot_peek_interval_secs = 20.0;
        cfg.mascot_peek_duration_secs = 4.0;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
        let due = app.peek_next_ms;

        // Before peek interval -> stays Hidden
        assert!(!app.evaluate_auto_hide(due.saturating_sub(100)));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // At peek interval -> transitions to EyesPeek!
        assert!(app.evaluate_auto_hide(due));
        assert_eq!(app.lifecycle, NotchLifecycle::EyesPeek);
        assert_eq!(app.expand_t.target, 0.0);
        assert_eq!(app.visibility_t.target, 1.0);
        assert!(app.pill_w.target < 140.0);

        // Before duration finishes -> stays EyesPeek
        assert!(!app.evaluate_auto_hide(due + 2500));
        assert_eq!(app.lifecycle, NotchLifecycle::EyesPeek);

        // After peek duration -> smoothly glides back to Hidden
        assert!(app.evaluate_auto_hide(due + 4100));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
        assert_eq!(app.visibility_t.target, 0.0);
    }

    #[test]
    fn unified_expanded_size_identical_across_all_tabs() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        app.expand_page(CarouselPage::Music);
        let w0 = app.pill_w.target;
        let h0 = app.pill_h.target;
        assert!((w0 - 570.0).abs() < 0.01);
        assert!((h0 - 288.0).abs() < 0.01);

        for &page in &CarouselPage::ALL {
            app.expand_page(page);
            assert!(
                (app.pill_w.target - w0).abs() < 0.01 && (app.pill_h.target - h0).abs() < 0.01,
                "Tab {:?} jumped size: ({}, {}) vs ({w0}, {h0})",
                page,
                app.pill_w.target,
                app.pill_h.target
            );
        }

        // Toggle lyrics mode too -> unified size stays solid & calm
        app.config.lyrics_mode = true;
        app.expand_page(CarouselPage::Music);
        assert!((app.pill_w.target - w0).abs() < 0.01);
        assert!((app.pill_h.target - h0).abs() < 0.01);
    }

    #[test]
    fn media_playing_and_paused_with_lyrics_off_auto_hides_and_allows_peek() {
        let mut cfg = AppConfig::default();
        cfg.lyrics_mode = false;
        cfg.process_monitor_enabled = true;
        cfg.collapse_delay_secs = 2.0;
        cfg.hide_delay_secs = 2.0;
        cfg.outside_click_hide_delay_secs = 1.5;
        cfg.mascot_eyes_enabled = true;
        cfg.mascot_peek_enabled = true;
        cfg.mascot_peek_interval_secs = 10.0;
        cfg.mascot_peek_duration_secs = 3.0;

        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.media.has_session = true;
        app.media.is_playing = true;
        app.media.title = "YouTube Video".into();
        app.process_monitor.active = Some((crate::widgets::process_monitor::TrackedProcKind::Agy, 1));

        // Scenario A: Expanded + mouse leaves while media playing & agy active
        app.expand_page(CarouselPage::Music);
        app.mouse_inside_notch = false;
        let t0 = 100_000;
        assert!(!app.evaluate_auto_hide(t0)); // starts collapse timer
        assert_eq!(app.lifecycle, NotchLifecycle::Expanded);
        assert!(!app.evaluate_auto_hide(t0 + 1900));
        assert!(app.evaluate_auto_hide(t0 + 2050)); // collapses at 2.0s
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);

        let collapsed_t0 = app.collapsed_since.unwrap();
        assert!(!app.evaluate_auto_hide(collapsed_t0 + 1900));
        assert!(app.evaluate_auto_hide(collapsed_t0 + 2050)); // hides to Hidden at 2.0s
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // Scenario B: Expanded + outside click while media playing
        app.expand_page(CarouselPage::Music);
        app.collapse_from_outside_click();
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);
        let oc_t0 = app.collapsed_since.unwrap();
        assert!(!app.evaluate_auto_hide(oc_t0 + 1000));
        assert!(app.evaluate_auto_hide(oc_t0 + 1600));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // Scenario C: Paused media also auto-hides cleanly
        app.wake_collapsed();
        app.media.is_playing = false;
        let paused_t0 = oc_t0 + 2000;
        assert!(!app.evaluate_auto_hide(paused_t0)); // sets collapsed_since
        assert!(app.evaluate_auto_hide(paused_t0 + 2100));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // Scenario D: Standalone EyesPeek still fires even while media is actively playing (Lyrics OFF)
        app.media.is_playing = true;
        let peek_due = app.peek_next_ms;
        assert!(!app.evaluate_auto_hide(peek_due.saturating_sub(500)));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
        assert!(app.evaluate_auto_hide(peek_due));
        assert_eq!(app.lifecycle, NotchLifecycle::EyesPeek);
        assert!(!app.evaluate_auto_hide(peek_due + 2500));
        assert!(app.evaluate_auto_hide(peek_due + 3100));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
    }

    #[test]
    fn lyrics_mode_on_playing_keeps_collapsed_visible_until_paused_or_disabled() {
        let mut cfg = AppConfig::default();
        cfg.lyrics_mode = true;
        cfg.hide_delay_secs = 2.0;

        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.media.has_session = true;
        app.media.is_playing = true;

        // While Hidden with lyrics_mode ON & playing -> wakes into Collapsed pill
        assert!(app.evaluate_auto_hide(50_000));
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);

        // Stays persistently visible as floating lyrics pill even after long duration
        assert!(!app.evaluate_auto_hide(70_000));
        assert!(!app.evaluate_auto_hide(120_000));
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);
        assert_eq!(app.last_auto_hide_blocker, Some("lyrics_mode_playing"));

        // Pausing playback clears blocker and hides after hide_delay_secs
        app.media.is_playing = false;
        assert!(!app.evaluate_auto_hide(120_100)); // starts hide timer
        assert_eq!(app.last_auto_hide_blocker, None);
        assert!(app.evaluate_auto_hide(122_200));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // Resuming wakes it again while lyrics_mode is ON
        app.media.is_playing = true;
        assert!(app.evaluate_auto_hide(123_000));
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);

        // Turning lyrics_mode OFF lets it auto-hide even while audio keeps playing
        app.config.lyrics_mode = false;
        assert!(!app.evaluate_auto_hide(123_100)); // starts hide timer
        assert!(app.evaluate_auto_hide(125_200));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
    }

    #[test]
    fn eyes_peek_remains_isolated_until_hidden_settled_with_playing_media() {
        let mut cfg = AppConfig::default();
        cfg.lyrics_mode = false;
        cfg.mascot_eyes_enabled = true;
        cfg.mascot_peek_enabled = true;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.media.has_session = true;
        app.media.is_playing = true;
        app.media.title = "YouTube Video".into();

        app.trigger_eyes_peek(50_000);
        assert_eq!(app.lifecycle, NotchLifecycle::EyesPeek);
        assert!(app.eyes_peek_isolated);
        assert_eq!(app.ambient_alpha.target, 0.0);

        app.visibility_t.snap(0.85);
        app.hide_offscreen_at(54_500);
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
        // Must remain isolated while closing glide is still visible so media never bleeds through
        assert!(app.eyes_peek_isolated);

        app.visibility_t.snap(0.0);
        app.step_frame();
        assert!(!app.eyes_peek_isolated);
    }

    #[test]
    fn directional_magnetic_pull_and_segmented_controls() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        let cx = CANVAS_LOGICAL_W * 0.5;
        app.apply_magnetic_cursor_impulse(cx - 120.0, 4.0, true);
        assert!(app.mag_pull_x.velocity < -20.0);

        let mut app2 = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        app2.apply_magnetic_cursor_impulse(cx + 120.0, 4.0, true);
        assert!(app2.mag_pull_x.velocity > 20.0);

        // Mid-flight frequency tuning preserves momentum
        let mut spr = Spring::from_freq_damping(0.0, 17.0, 0.76);
        spr.set_target(100.0);
        spr.step(0.016);
        let prev_v = spr.velocity;
        spr.tune_freq_damping(18.0, 0.85);
        assert_eq!(spr.velocity, prev_v);

        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        app.execute_action(hwnd, UiAction::SetShelfMode(ShelfMode::Clipboard));
        assert_eq!(app.seg_shelf_t.target, 1.0);
        app.execute_action(hwnd, UiAction::SelectPage(CarouselPage::Focus));
        assert_eq!(app.active_page, CarouselPage::Focus);
        app.execute_action(hwnd, UiAction::SelectPage(CarouselPage::Record));
        assert_eq!(app.active_page, CarouselPage::Record);
    }

    #[test]
    fn directional_pull_origin_touch_and_notification_mute() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        app.wake_collapsed();
        let cx = CANVAS_LOGICAL_W * 0.5;
        app.last_pill_bounds = (cx - 120.0, 0.0, 240.0, 34.0);

        // Localized outside approach pulls only closest perimeter anchor toward cursor (body stays anchored)
        app.update_collapsed_hover_pull(cx + 148.0, 20.0);
        assert!(app.edge_bulge_x.target > 2.0);
        assert!((app.edge_anchor.0 - (cx + 120.0)).abs() < 0.5);

        // Inside exit pull engages near wall and snaps back + launches Edge Ripple Wave past Snap-Break Distance
        app.hovered = true;
        app.mouse_inside_notch = true;
        app.update_localized_edge_pull(cx + 114.0, 20.0);
        assert!(app.edge_pull_engaged);
        app.update_localized_edge_pull(cx + 138.0, 20.0);
        assert!(app.edge_pull_engaged);
        assert!(app.edge_bulge_x.target > 8.0);
        app.edge_bulge_x.snap(14.0);
        app.update_localized_edge_pull(cx + 185.0, 20.0);
        assert!(!app.edge_pull_engaged);
        assert_eq!(app.edge_bulge_x.target, 0.0);
        assert!(app.edge_ripple_amp.value > 2.0);
        assert!(app.pinch_drop_active);
        assert!(app.pinch_drop_r >= 3.6);

        // Click origin expansion anchors asymmetric stretch on clicked side then resolves centered
        app.begin_origin_expand(CarouselPage::Ai, cx - 72.0, 18.0);
        assert_eq!(app.lifecycle, NotchLifecycle::Expanded);
        assert!((app.expand_origin_x.value - (cx - 72.0)).abs() < 0.01);
        assert_eq!(app.expand_origin_x.target, cx);
        assert!(app.expand_bias_x.value < -0.4);
        assert_eq!(app.expand_lead_pull.value, 1.0);
        assert_eq!(app.expand_trail_pull.value, 1.0);
        assert_eq!(app.touch_ripple_t.target, 1.0);
        assert_eq!(app.touch_ripple_t.value, 0.0);

        // Instant inside-to-outside fast crossing catches seamlessly without hover-zone dwell,
        // and bottom edge pull suppresses itself cleanly over expanded Bottom Icon Dock.
        app.expand_page(CarouselPage::Music);
        app.last_pill_bounds = (cx - 330.0, 0.0, 660.0, 340.0);
        app.dock_bounds_dip = Some((cx - 85.0, 308.0, cx + 85.0, 342.0));
        app.dock_hover = false;
        app.dock_t.snap(0.0);
        app.prev_edge_cursor_dip = None;
        // Fast move from well inside right wall (cx+260) directly outside to (cx+348):
        app.update_localized_edge_pull(cx + 260.0, 140.0);
        app.update_localized_edge_pull(cx + 348.0, 140.0);
        assert!(app.edge_pull_engaged, "inside->outside crossing must latch cleanly");
        assert!(app.edge_bulge_x.target > 6.0);
        // Hovering Bottom Dock suppresses bottom bulge even near bottom wall:
        app.dock_hover = true;
        app.update_localized_edge_pull(cx, 355.0);
        assert!(!app.edge_pull_engaged);

        // AI chat send preserves bottom auto-scroll pin; manual upward wheel pauses it.
        app.ai_max_scroll = 280.0;
        app.ai_scroll = 280.0;
        app.ai_pin_to_bottom = true;
        app.execute_action(hwnd, UiAction::AiScrollDelta(-60.0));
        assert!(!app.ai_pin_to_bottom);
        assert_eq!(app.ai_scroll, 220.0);
        app.execute_action(hwnd, UiAction::AiScrollDelta(80.0));
        assert!(app.ai_pin_to_bottom);

        // Mute App from Notification pill persists into config
        app.active_notification = Some(crate::widgets::notifications::NotchNotification {
            id: 42,
            app_name: "Slack".into(),
            title: "Alice".into(),
            body: "Ping".into(),
            received_tick_ms: get_tick_ms(),
        });
        app.notif_expires_ms = get_tick_ms() + 10_000;
        app.execute_action(hwnd, UiAction::NotificationMuteApp("Slack".into()));
        assert!(app.active_notification.is_none());
        assert!(app.config.muted_notification_apps.iter().any(|s| s == "Slack"));
    }

    #[test]
    fn recording_auto_hides_after_brief_confirmation_banner() {
        let mut cfg = AppConfig::default();
        cfg.hide_delay_secs = 1.5;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        let t0 = 50_000;
        app.rec_state.active = true;
        app.rec_banner_until_ms = Some(t0 + 2_600);
        app.wake_collapsed();
        app.mouse_inside_notch = false;

        // While initial 2.6s confirmation banner is active -> stays collapsed
        assert!(!app.evaluate_auto_hide(t0 + 1_200));
        assert_eq!(app.lifecycle, NotchLifecycle::Collapsed);

        // Once confirmation banner passes -> starts hide timer and auto-hides even while recording!
        assert!(!app.evaluate_auto_hide(t0 + 2_700));
        assert!(app.evaluate_auto_hide(t0 + 4_300));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);

        // Must remain hidden cleanly while recording without forced waking
        assert!(!app.evaluate_auto_hide(t0 + 5_000));
        assert_eq!(app.lifecycle, NotchLifecycle::Hidden);
    }

    #[test]
    fn remember_last_tab_and_enabled_mascot_picker() {
        let mut cfg = AppConfig::default();
        assert!(cfg.remember_last_tab);
        cfg.remember_last_tab = false;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        app.active_page = CarouselPage::Prayer;
        assert_eq!(app.default_open_page(), CarouselPage::Music);

        app.config.remember_last_tab = true;
        assert_eq!(app.default_open_page(), CarouselPage::Prayer);

        // Enable only SparkleStarry (7) and CozySquint (11)
        let mut mask = [false; 12];
        mask[MascotExpression::SparkleStarry.index()] = true;
        mask[MascotExpression::CozySquint.index()] = true;
        for s in 0..32u64 {
            let picked = pick_enabled_mascot_expression(&mask, s * 997 + 13, MascotExpression::SoftBlink);
            assert!(
                picked == MascotExpression::SparkleStarry || picked == MascotExpression::CozySquint
            );
        }
    }

    #[test]
    fn ai_edit_cancel_and_history_delete_and_mode_filters() {
        let mut cfg = AppConfig::default();
        cfg.cached_ai_models = vec![
            "gemini-4-neon".into(),
            "gemini-3.1-flash-image".into(),
            "gemini-3.8-live".into(),
        ];
        let chat_models = cfg.effective_chat_models();
        let live_models = cfg.effective_live_models();
        assert_eq!(chat_models, vec!["gemini-4-neon"]);
        assert!(live_models.iter().all(|m| crate::config::is_live_model_id(m)));

        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);
        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        app.ai_history.push_back(AiTurn {
            prompt: "First question".into(),
            attachment_labels: vec![],
            has_image: false,
            has_voice: false,
            response: Some(Ok("First answer".into())),
            model_used: "gemini-4-neon".into(),
            fallback_from: None,
            web_grounded: false,
            latency_ms: Some(100),
            input_tokens: None,
            output_tokens: None,
            sources: vec![],
        });
        app.ai_history.push_back(AiTurn {
            prompt: "Second question".into(),
            attachment_labels: vec![],
            has_image: false,
            has_voice: false,
            response: Some(Ok("Second answer".into())),
            model_used: "gemini-4-neon".into(),
            fallback_from: None,
            web_grounded: false,
            latency_ms: Some(120),
            input_tokens: None,
            output_tokens: None,
            sources: vec![],
        });

        // Edit message 0, then cancel -> conversation & backup restore intact
        app.execute_action(hwnd, UiAction::AiEditTurn(0));
        assert_eq!(app.ai_editing_idx, Some(0));
        assert_eq!(app.ai_prompt, "First question");
        assert_eq!(app.ai_history.len(), 0);
        assert!(app.cancel_ai_edit());
        assert_eq!(app.ai_editing_idx, None);
        assert!(app.ai_prompt.is_empty());
        assert_eq!(app.ai_history.len(), 2);
        assert_eq!(app.ai_history[1].prompt, "Second question");

        // Deleting active saved chat removes it cleanly without resurrection
        app.ai_saved_chats = vec![SavedAiChat {
            id: app.ai_current_chat_id,
            title: "First question".into(),
            timestamp_label: "12:00 PM".into(),
            turns: app.ai_history.iter().cloned().collect(),
        }];
        let del_id = app.ai_current_chat_id;
        app.execute_action(hwnd, UiAction::AiDeleteChat(del_id));
        assert!(!app.ai_saved_chats.iter().any(|c| c.id == del_id));
        assert!(app.ai_history.is_empty());
    }

    #[test]
    fn per_digit_odometer_diffs_right_aligned_and_keeps_unchanged_digits_stationary() {
        let step1 = diff_odometer_chars("24%", "25%", false);
        assert_eq!(step1.len(), 3);
        assert_eq!(step1[0].progress, 1.0, "tens digit '2' must stay stationary");
        assert!(step1[1].progress < 0.01, "ones digit '4' -> '5' must roll");
        assert!(step1[1].dir > 0.0);
        assert_eq!(step1[2].progress, 1.0, "suffix '%' must stay stationary");

        let step2 = diff_odometer_chars("29", "30", false);
        assert!(step2[0].progress < 0.01 && step2[1].progress < 0.01);

        let step3 = diff_odometer_chars("99", "100", false);
        assert_eq!(step3.len(), 3);
        assert_eq!(step3[0].prev_ch, ' ');
        assert_eq!(step3[0].next_ch, '1');
        assert!(step3[0].progress < 0.01 && step3[1].progress < 0.01 && step3[2].progress < 0.01);

        let countdown = diff_odometer_chars("01:00", "00:59", false);
        assert_eq!(countdown[0].progress, 1.0, "leading '0' unchanged");
        assert!(countdown[1].progress < 0.01 && countdown[1].dir < 0.0);
        assert_eq!(countdown[2].progress, 1.0, "colon ':' unchanged");
        assert!(countdown[3].progress < 0.01 && countdown[4].progress < 0.01);
    }

    #[test]
    fn context_eyes_idle_sleep_transition() {
        let mut cfg = AppConfig::default();
        cfg.mascot_context_aware_enabled = true;
        let mut app = AppState::new(cfg, String::new(), test_monitors(), 1.0);

        app.lifecycle = NotchLifecycle::Collapsed;
        app.pc_idle_ms = 305_000;
        app.last_tick_ms = get_tick_ms().saturating_sub(16);
        app.step_frame();
        assert!(app.mascot_idle_sleeping);
        assert!((app.mascot_eyes.sleep_t.target - 1.0).abs() < 0.01);

        app.pc_idle_ms = 0;
        app.last_tick_ms = get_tick_ms().saturating_sub(16);
        app.step_frame();
        assert!(!app.mascot_idle_sleeping);
        assert!(app.mascot_eyes.blink_active);
        assert!((app.mascot_eyes.sleep_t.target - 0.0).abs() < 0.01);
    }

    #[test]
    fn side_dynamic_islands_horizontal_sync_auto_hide_and_pause_stop() {
        let mut app = AppState::new(AppConfig::default(), String::new(), test_monitors(), 1.0);
        let hwnd = windows::Win32::Foundation::HWND(std::ptr::null_mut());
        assert!(!app.side_rec_active());
        assert!(!app.side_focus_active());

        // Start Focus timer while collapsed -> Focus island sits level with main Notch
        app.lifecycle = NotchLifecycle::Collapsed;
        app.notch_top_y_dip = 8.0;
        app.execute_action(hwnd, UiAction::FocusTimerToggle);
        assert!(app.side_focus_active());
        assert!((app.side_focus.vis_t.target - 1.0).abs() < 0.01);
        assert!((app.side_focus.slot_y.target - 8.0).abs() < 0.1);

        // Recording active stays horizontal on same Y level (no vertical stacking)
        app.rec_state.active = true;
        app.recompute_targets();
        assert!(app.side_rec_active());
        assert!(app.side_focus_active());
        assert!((app.side_rec.slot_y.target - 8.0).abs() < 0.1);
        assert!((app.side_focus.slot_y.target - 8.0).abs() < 0.1);

        // Hiding main Notch hides ALL Side Dynamic Islands in sync
        app.lifecycle = NotchLifecycle::Hidden;
        app.recompute_targets();
        assert!(!app.side_rec_active());
        assert!(!app.side_focus_active());
        assert_eq!(app.side_rec.vis_t.target, 0.0);
        assert_eq!(app.side_focus.vis_t.target, 0.0);

        // Reappearing main Notch restores them; opening own tab hides only that tab's island
        app.lifecycle = NotchLifecycle::Collapsed;
        app.recompute_targets();
        assert!(app.side_rec_active());
        assert!(app.side_focus_active());
        app.expand_page(CarouselPage::Record);
        assert!(!app.side_rec_active());
        assert!(app.side_focus_active());

        app.expand_page(CarouselPage::Focus);
        assert!(!app.side_focus_active());

        // Pausing from Focus Side Island keeps Focus island visible until Stop
        app.lifecycle = NotchLifecycle::Collapsed;
        app.execute_action(hwnd, UiAction::FocusIslandTogglePause);
        assert!(!app.focus_timer_running);
        assert!(app.focus_side_paused);
        assert!(app.side_focus_active());
        app.execute_action(hwnd, UiAction::FocusIslandStop);
        assert!(!app.focus_side_paused);
        assert!(!app.side_focus_active());
    }
}
