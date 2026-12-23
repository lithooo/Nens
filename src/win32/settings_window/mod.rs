//! Modern macOS/iOS-inspired Dark Mode Settings Studio window (`MyNotchSettingsWindow`),
//! rendered natively with hardware-accelerated Direct2D + DirectWrite via a DXGI HWND SwapChain.

use std::sync::{Arc, Mutex, OnceLock};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory,
    ID2D1Factory1, ID2D1RenderTarget, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LAYER_OPTIONS1_NONE,
    D2D1_LAYER_PARAMETERS1, D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_UNSPECIFIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow,
    GetClientRect, GetForegroundWindow, IsIconic, IsWindow, KillTimer, LoadCursorW, PostMessageW,
    RegisterClassW, SendMessageW, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer,
    ShowWindow, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_HAND, IDC_IBEAM, LWA_ALPHA, SIZE_MINIMIZED,
    SW_RESTORE, SW_SHOWNORMAL, WM_CHAR, WM_CLOSE, WM_CREATE, WM_DESTROY, WM_DPICHANGED,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETICON,
    WM_CAPTURECHANGED, WM_SETCURSOR, WM_SIZE, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_EX_LAYERED,
    WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::config::{
    self, AccentColorMode, AiProvider, AiQuickActionMode, AppConfig, AppLanguage,
    ClosedNotchScrollAction, ConfigSectionId, ExpandedSizePreset, FloatingLyricsStyle,
    FocusSoundKind, HotkeySpec, HoverBypassModifier, MascotExpression, MediaBgMode,
    MediaBgPreset, MotionPreset, NotchPowerMode, NotchShapeMode, PageId, RecFormat, RecFps,
    RecQuality, RecResolution, RecTarget as CfgRecTarget, TtsVoicePref, UiSoundProfile,
    ACCENT_PRESETS, EGYPT_CITY_PRESETS, EYE_TINT_PRESETS,
};
use crate::logger::{self, redact_secret};
use crate::render::geometry::{rgba, sample_desktop_wallpaper_palette};
use crate::render::ui::{
    clear_brush_pool_for_dc, draw_floating_lyrics_styled, draw_mascot_eyes_expr,
    draw_media_bg_backdrop_custom, draw_page_dock_icon, draw_text_aligned,
    draw_text_aligned_rtl, draw_text_bi, fill_rounded, rect, resolve_media_bg_palette,
    solid_brush, stroke_rounded,
};
use crate::util::spring::{Spring, SymmetricWindowAnim};
use crate::widgets::ui_sounds::preview_ui_sound;
use crate::util::clipboard;
use crate::widgets::phone_drop::{
    build_pairing_qr_payload, detect_lan_ip, detect_pc_name, detect_tailscale_ip,
    launch_add_firewall_rule, PhoneConnectionRoute,
};
use crate::win32::fullscreen::MonitorRect;
use crate::win32::window::{
    WM_APP_PHONE_PROBE_REQ, WM_APP_PHONE_RING_REQ, WM_APP_REFRESH_MODELS, WM_APP_TEST_LAB_ACTION,
};

pub(super) static PHONE_STATUS_SNAPSHOT: OnceLock<Mutex<(PhoneConnectionRoute, Option<u8>, Option<bool>)>> = OnceLock::new();
static SETTINGS_HWND_ATOMIC: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn set_phone_status_snapshot(
    route: PhoneConnectionRoute,
    battery_pct: Option<u8>,
    charging: Option<bool>,
) {
    let slot = PHONE_STATUS_SNAPSHOT.get_or_init(|| Mutex::new((PhoneConnectionRoute::Unpaired, None, None)));
    if let Ok(mut g) = slot.lock() {
        *g = (route, battery_pct, charging);
    }
    refresh_if_open();
}

pub fn refresh_if_open() {
    let raw = SETTINGS_HWND_ATOMIC.load(std::sync::atomic::Ordering::Relaxed);
    if raw != 0 {
        let hwnd = HWND(raw as _);
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

pub const WM_APP_SETTINGS_UPDATED: u32 = 0x8000 + 35;
pub const WM_APP_PREVIEW_DAILY_GLANCE: u32 = 0x8000 + 50;
pub(super) const WM_APP_LOCAL_MODELS_DONE: u32 = 0x8000 + 82;
pub(super) const TIMER_SETTINGS_PREVIEW: usize = 9001;
pub(super) const TIMER_SETTINGS_WIN_ANIM: usize = 2042;

pub(super) static LOCAL_MODELS_MAILBOX: OnceLock<Mutex<Option<Result<Vec<String>, String>>>> =
    OnceLock::new();

pub(super) const LOGICAL_W: f32 = 880.0;
pub(super) const LOGICAL_H: f32 = 610.0;

pub mod search;
#[allow(unused_imports)]
pub use search::{search_settings_entries, AdvancedDrawerId, SettingSearchEntry, SETTING_SEARCH_INDEX};

pub(super) const SIDEBAR_SEARCH_TOP: f32 = 64.0;
pub(super) const SIDEBAR_LIST_TOP: f32 = 110.0;
pub(super) const SIDEBAR_ROW_PITCH: f32 = 42.0;
pub(super) const SIDEBAR_ROW_H: f32 = 36.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    General,
    Appearance,
    MotionAndFeel,
    MediaAndHud,
    WidgetsAndCalendar,
    Productivity,
    AiPhoneMascot,
    ShortcutsDiagnostics,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 8] = [
        SettingsSection::General,
        SettingsSection::Appearance,
        SettingsSection::MotionAndFeel,
        SettingsSection::MediaAndHud,
        SettingsSection::WidgetsAndCalendar,
        SettingsSection::Productivity,
        SettingsSection::AiPhoneMascot,
        SettingsSection::ShortcutsDiagnostics,
    ];

    pub fn title(self) -> &'static str {
        match self {
            SettingsSection::General => "General",
            SettingsSection::Appearance => "Appearance",
            SettingsSection::MotionAndFeel => "Motion & Feel",
            SettingsSection::MediaAndHud => "Media & HUD",
            SettingsSection::WidgetsAndCalendar => "Widgets & Calendar",
            SettingsSection::Productivity => "Productivity",
            SettingsSection::AiPhoneMascot => "AI, Phone & Mascot",
            SettingsSection::ShortcutsDiagnostics => "Shortcuts & Diagnostics",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            SettingsSection::General => "Startup, display monitor, power saving, auto-hide, language, and backup.",
            SettingsSection::Appearance => "OLED themes, accent colors, notch shape, size presets, and layout density.",
            SettingsSection::MotionAndFeel => "Spring physics presets, animation speed, and tactile hover interactions.",
            SettingsSection::MediaAndHud => "Music backdrop, synced lyrics, visualizer, system HUDs, privacy dots, and alerts.",
            SettingsSection::WidgetsAndCalendar => "Dock tabs visibility & order, desktop widgets, and .ics calendar feeds.",
            SettingsSection::Productivity => "Files Shelf, clipboard history, Focus sounds, Screen Recorder, and Prayer Times.",
            SettingsSection::AiPhoneMascot => "AI providers & keys, Android Phone Drop pairing, and Mascot eyes.",
            SettingsSection::ShortcutsDiagnostics => "Global hotkeys, live multi-monitor diagnostics, logs, and developer Test Lab.",
        }
    }

    pub(super) fn badge_color(self) -> D2D1_COLOR_F {
        match self {
            SettingsSection::General => rgba(100, 116, 139, 1.0),
            SettingsSection::Appearance => rgba(139, 92, 246, 1.0),
            SettingsSection::MotionAndFeel => rgba(236, 72, 153, 1.0),
            SettingsSection::MediaAndHud => rgba(244, 63, 94, 1.0),
            SettingsSection::WidgetsAndCalendar => rgba(56, 189, 248, 1.0),
            SettingsSection::Productivity => rgba(16, 185, 129, 1.0),
            SettingsSection::AiPhoneMascot => rgba(99, 102, 241, 1.0),
            SettingsSection::ShortcutsDiagnostics => rgba(113, 113, 122, 1.0),
        }
    }

    pub fn reset_category(self, cfg: &mut AppConfig) {
        let d = AppConfig::default();
        match self {
            SettingsSection::General => {
                cfg.language = d.language;
                cfg.launch_at_startup = d.launch_at_startup;
                cfg.daily_glance_enabled = d.daily_glance_enabled;
                cfg.smart_greeting_on_wake = d.smart_greeting_on_wake;
                cfg.monitor_index = d.monitor_index;
                cfg.follow_active_monitor = d.follow_active_monitor;
                cfg.excluded_monitors = d.excluded_monitors;
                cfg.monitor_droplet_transition = d.monitor_droplet_transition;
                cfg.notch_power_mode = d.notch_power_mode;
                cfg.auto_battery_saver_on_dc = d.auto_battery_saver_on_dc;
                cfg.top_edge_hint = d.top_edge_hint;
                cfg.top_edge_hint_opacity = d.top_edge_hint_opacity;
                cfg.hide_in_fullscreen = d.hide_in_fullscreen;
                cfg.gaming_mode_enabled = d.gaming_mode_enabled;
                cfg.exclude_from_capture = d.exclude_from_capture;
                cfg.hover_bypass_modifier = d.hover_bypass_modifier;
                cfg.closed_notch_scroll_action = d.closed_notch_scroll_action;
                cfg.hidden_apps = d.hidden_apps;
                cfg.hover_open_delay_ms = d.hover_open_delay_ms;
                cfg.hidden_trigger_width_px = d.hidden_trigger_width_px;
                cfg.hidden_trigger_height_px = d.hidden_trigger_height_px;
                cfg.collapse_delay_secs = d.collapse_delay_secs;
                cfg.hide_delay_secs = d.hide_delay_secs;
                cfg.outside_click_hide_delay_secs = d.outside_click_hide_delay_secs;
                cfg.ui_sound_profile = d.ui_sound_profile;
                cfg.ui_sound_volume = d.ui_sound_volume;
                cfg.ui_micro_sounds_enabled = d.ui_micro_sounds_enabled;
                cfg.ui_micro_sounds_volume = d.ui_micro_sounds_volume;
                cfg.check_updates_on_startup = d.check_updates_on_startup;
            }
            SettingsSection::Appearance => {
                cfg.shape_mode = d.shape_mode;
                cfg.theme = d.theme;
                cfg.font_preset = d.font_preset;
                cfg.dock_bar_style = d.dock_bar_style;
                cfg.custom_accent_hex = d.custom_accent_hex;
                cfg.accent_override = d.accent_override;
                cfg.oled_pixel_shift_enabled = d.oled_pixel_shift_enabled;
                cfg.notch_size_preset = d.notch_size_preset;
                cfg.notch_corner_preset = d.notch_corner_preset;
                cfg.ui_density = d.ui_density;
                cfg.subtle_dot_grid_enabled = d.subtle_dot_grid_enabled;
                cfg.font_scale = d.font_scale;
                cfg.scale_auto = d.scale_auto;
                cfg.notch_scale = d.notch_scale;
                cfg.notch_width_scale = d.notch_width_scale;
                cfg.expanded_size_preset = d.expanded_size_preset;
                cfg.expanded_width_override = d.expanded_width_override;
                cfg.expanded_height_override = d.expanded_height_override;
                cfg.corner_roundness = d.corner_roundness;
                cfg.top_offset_px = d.top_offset_px;
                cfg.specular_rim_intensity = d.specular_rim_intensity;
                cfg.ambient_glow_strength = d.ambient_glow_strength;
            }
            SettingsSection::MotionAndFeel => {
                cfg.motion_preset = d.motion_preset;
                cfg.notch_expansion_style = d.notch_expansion_style;
                cfg.spring_speed_scale = d.spring_speed_scale;
                cfg.bouncy_animations_enabled = d.bouncy_animations_enabled;
                cfg.animated_tab_icons_enabled = d.animated_tab_icons_enabled;
                cfg.magnetic_hover_buttons_enabled = d.magnetic_hover_buttons_enabled;
                cfg.gooey_liquid_merge_enabled = d.gooey_liquid_merge_enabled;
                cfg.spring_damping_scale = d.spring_damping_scale;
                cfg.dock_reveal_speed = d.dock_reveal_speed;
                cfg.magnetic_edge_pull_strength = d.magnetic_edge_pull_strength;
                cfg.snap_break_distance_px = d.snap_break_distance_px;
                cfg.droplet_ripple_intensity = d.droplet_ripple_intensity;
            }
            SettingsSection::MediaAndHud => {
                cfg.reset_section(ConfigSectionId::MusicLyrics);
                cfg.reset_section(ConfigSectionId::HudPopups);
                cfg.otp_detector_enabled = d.otp_detector_enabled;
                cfg.marquee_speed_px_s = d.marquee_speed_px_s;
                cfg.battery_80_alert_enabled = d.battery_80_alert_enabled;
                cfg.battery_low_20_alert_enabled = d.battery_low_20_alert_enabled;
                cfg.bt_low_battery_alert_enabled = d.bt_low_battery_alert_enabled;
            }
            SettingsSection::WidgetsAndCalendar => {
                cfg.reset_section(ConfigSectionId::Pages);
                cfg.reset_section(ConfigSectionId::Widgets);
                cfg.reset_section(ConfigSectionId::Calendar);
                cfg.clock_12h_format = d.clock_12h_format;
                cfg.live_ticker_mode = d.live_ticker_mode;
                cfg.live_ticker_fx_pairs = d.live_ticker_fx_pairs;
                cfg.live_ticker_crypto = d.live_ticker_crypto;
                cfg.live_ticker_stocks = d.live_ticker_stocks;
                cfg.live_ticker_sports = d.live_ticker_sports;
                cfg.clock_analog_face = d.clock_analog_face;
                cfg.weather_ambient_motion = d.weather_ambient_motion;
            }
            SettingsSection::Productivity => {
                cfg.reset_section(ConfigSectionId::ShelfClipboard);
                cfg.reset_section(ConfigSectionId::Recorder);
                cfg.reset_section(ConfigSectionId::Prayer);
                cfg.prayer_pre_countdown_enabled = d.prayer_pre_countdown_enabled;
                cfg.ocr_language = d.ocr_language;
                cfg.ocr_use_gemini_vision = d.ocr_use_gemini_vision;
                cfg.ocr_vision_fallback = d.ocr_vision_fallback;
            }
            SettingsSection::AiPhoneMascot => {
                cfg.reset_section(ConfigSectionId::Ai);
                cfg.reset_section(ConfigSectionId::PhoneDrop);
                cfg.phone_drop_instant_clipboard_sync = d.phone_drop_instant_clipboard_sync;
                cfg.mascot_eyes_enabled = d.mascot_eyes_enabled;
                cfg.mascot_peek_enabled = d.mascot_peek_enabled;
                cfg.mascot_peek_interval_secs = d.mascot_peek_interval_secs;
                cfg.mascot_peek_duration_secs = d.mascot_peek_duration_secs;
                cfg.mascot_expr_enabled = d.mascot_expr_enabled;
                cfg.mascot_cursor_tracking = d.mascot_cursor_tracking;
                cfg.mascot_eye_size = d.mascot_eye_size;
                cfg.mascot_single_expr_per_peek = d.mascot_single_expr_per_peek;
                cfg.mascot_eye_tint = d.mascot_eye_tint;
                cfg.mascot_context_aware_enabled = d.mascot_context_aware_enabled;
            }
            SettingsSection::ShortcutsDiagnostics => {
                cfg.ai_hotkey = d.ai_hotkey;
                cfg.snip_hotkey = d.snip_hotkey;
                cfg.ocr_hotkey = d.ocr_hotkey;
                cfg.ai_quick_action_hotkey = d.ai_quick_action_hotkey;
                cfg.recorder_hotkey = d.recorder_hotkey;
                cfg.dictation_hotkey = d.dictation_hotkey;
                cfg.translate_hotkey = d.translate_hotkey;
                cfg.command_palette_enabled = d.command_palette_enabled;
                cfg.command_palette_hotkey = d.command_palette_hotkey;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditField {
    None,
    SearchSettings,
    ApiKey,
    Lat,
    Lng,
    CustomModel,
    LocalAiBaseUrl,
    LocalAiModel,
    ShelfCleanCustom,
    CloudflareTunnelUrl,
    CloudflareTunnelToken,
    HiddenAppInput,
    DevStatusNote,
    DevStatusFilePath,
    CalendarIcsInput,
    CustomAccentHex,
    FocusGuardKeywordInput,
    LiveTickerConfigInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RecordTarget {
    None,
    AiHotkey,
    SnipHotkey,
    OcrHotkey,
    QuickAiHotkey,
    RecorderHotkey,
    DictationHotkey,
    TranslateHotkey,
    CommandPaletteHotkey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SliderKind {
    SpecularRim,
    AmbientGlow,
    CornerRoundness,
    WidthScale,
    FontScale,
    ExpandedWidthOverride,
    ExpandedHeightOverride,
    TopOffsetPx,
    TopEdgeHintOpacity,
    MascotEyeSize,
    SpringSpeedScale,
    SpringDampingScale,
    DockRevealSpeed,
    MagneticPullStrength,
    SnapBreakDistance,
    DropletRippleIntensity,
    VisualizerSensitivity,
    LyricsFontScale,
    FloatLyricsMaxW,
    AlbumLiquidBgIntensity,
    MediaBgCustomR,
    MediaBgCustomG,
    MediaBgCustomB,
    UiSoundVolume,
    DragDetectMargin,
    MarqueeSpeed,
}

#[derive(Debug, Clone)]
pub(super) enum SettingsAction {
    SelectSection(SettingsSection),
    SetLanguage(AppLanguage),
    ToggleStartup,
    SelectDisplay(usize),
    ToggleFollowMonitor,
    ToggleMonitorDroplet,
    SetExpandedSizePreset(ExpandedSizePreset),
    SetScalePreset(Option<f32>), // None = Auto
    AdjustHoverOpenDelay(i32),
    AdjustHiddenTriggerWidth(f32),
    AdjustHiddenTriggerHeight(f32),
    AdjustCollapseDelay(f32),
    AdjustHideDelay(f32),
    AdjustOutsideClickHideDelay(f32),
    SetMotionPreset(MotionPreset),
    ToggleTopEdgeHint,
    ToggleHideFullscreen,
    ToggleRememberLastTab,
    ToggleClock12hFormat,
    ToggleTrackChangeToast,
    AdjustTrackChangeSecs(f32),
    SetTtsVoicePref(TtsVoicePref),
    ToggleDailyGlance,
    PreviewDailyGlance,
    CycleRecTarget,
    CycleRecResolution,
    CycleRecFps,
    CycleRecFormat,
    CycleRecQuality,
    CycleRecMaxDuration,
    ToggleRecCursor,
    ToggleRecSysAudio,
    ToggleRecMicAudio,
    ToggleRecExcludeNotch,
    ToggleRecCountdown,
    ToggleRecAutoShelf,
    CycleRecAudioOutputDevice,
    CycleRecAudioInputDevice,
    SetSliderRatio(SliderKind, f32),
    SetAccentAuto,
    SetAccentCustom([u8; 3]),
    SetMediaBgMode(MediaBgMode),
    SetMediaBgCustomRgb([u8; 3]),
    ToggleMascotPeek,
    ToggleMascotSingleExprPerPeek,
    AdjustPeekInterval(f32),
    AdjustPeekDuration(f32),
    ToggleMascotExpression(usize),
    ToggleMascotCursorTracking,
    SetMascotEyeTint([u8; 3]),
    ToggleVisualizerEnabled,
    SetFloatingLyricsStyle(FloatingLyricsStyle),
    SetFocusPreset(FocusSoundKind),
    PickFocusAudioFile,
    ToggleFocusCustomAudio,
    ClearFocusAudioFile,
    ToggleLyricsDefault,
    FocusField(EditField),
    ToggleShowKey,
    PasteApiKey,
    ClearApiKey,
    SetModelName(String),
    ToggleAiModelDropdown,
    ApplyCustomModel,
    ToggleAutoFallbackSetting,
    RefreshModels,
    StartRecordHotkey(RecordTarget),
    CycleQuickAiMode,
    ResetHotkeys,
    SelectCityPreset(usize),
    TogglePrayerReminders,
    TogglePrayerChime,
    TogglePrayerPreReminder10m,
    TogglePrayerPauseMedia,
    TogglePrayerIdlePill,
    ToggleClipboardHistory,
    SetShelfAutoCleanMins(u32),
    ApplyShelfCleanCustom,
    ToggleHudVolume,
    ToggleHudBattery,
    ToggleHudBrightness,
    ToggleHudKeyboard,
    ToggleHudCaps,
    ToggleHudDeviceConnections,
    TogglePrivacyIndicators,
    ToggleMeetingAutoDnd,
    ToggleSystemMonitor,
    ToggleNetworkInMonitor,
    ToggleTelemetryPill,
    ToggleHeaderSystemStats,
    ToggleFocusDeepSyncDnd,
    ToggleMascotEyes,
    ToggleNotchNotifications,
    TogglePhoneNotificationsInNotch,
    ClearMutedApps,
    ToggleDictationHoldMode,
    CycleOcrLanguage,
    ToggleOcrGeminiVision,
    ToggleOcrVisionFallback,
    ToggleProcessMonitor,
    ToggleProcessMonitorChime,
    PhoneCopyPairJson,
    PhoneRegenerateToken,
    PhoneProbeNow,
    PhoneRingNow,
    PhoneUnpair,
    PhoneSelectDevice(usize),
    PhoneRemoveDevice(usize),
    TogglePhoneAutoSyncClipboard,
    TogglePhoneBatteryAlerts,
    PhonePickReceiveDir,
    PhoneOpenReceiveDir,
    PhoneResetReceiveDir,
    PhoneAddFirewallRule,
    TogglePhoneCloudflareTunnel,
    TogglePhoneStrictLanEncryption,
    ToggleVirtualCam,
    CopyVirtualCamUrl,
    OpenVirtualCamPreview,
    TogglePageEnabled(PageId),
    StartDragPage(PageId, usize),
    ReorderPageTo(PageId, usize),
    ResetPageOrder,
    OpenDiagnosticLog,
    RefreshDiagnostics,
    ExportFullDiagnosticLogTxt,
    ExportDiagnosticsZip,
    ReportGithubIssue,
    SetShapeMode(NotchShapeMode),
    ToggleMediaAmbientGlow,
    ToggleAlbumLiquidBg,
    ToggleGooeyLiquidMerge,
    ToggleBeatReactiveGlow,
    ToggleAnimatedTabIcons,
    ToggleMagneticHoverButtons,
    ToggleSmartGreetingOnWake,
    ToggleMascotContextAware,
    SetUiSoundProfile(UiSoundProfile),
    TestUiMicroSound,
    SetClosedNotchScrollAction(ClosedNotchScrollAction),
    ToggleGamingMode,
    ToggleDownloadsAutoShelf,
    SetDownloadsAutoShelfTtl(u32),
    ToggleBouncyAnimations,
    ToggleClipboardIgnorePasswords,
    ToggleExcludeFromCapture,
    ToggleOledPixelShift,
    ToggleResourceSpikeAlert,
    AddHiddenApp,
    RemoveHiddenApp(usize),
    SetAiProvider(AiProvider),
    ResetLocalAiBaseUrl,
    ApplyLocalAiModel,
    SelectLocalAiModel(String),
    RefreshLocalModels,
    ExportBackupJson,
    ImportBackupJson,
    ToggleCheckUpdatesOnStartup,
    CheckUpdatesNow,
    ReplayOnboarding,
    JumpSearchResult {
        category: SettingsSection,
        id: &'static str,
        drawer: Option<AdvancedDrawerId>,
    },
    ClearSearch,
    ToggleAdvancedDrawer(AdvancedDrawerId),
    ResetAppearanceTuningToPreset,
    ResetMotionTuningToPreset,
    OpenLogsFolder,
    OpenConfigFolder,
    TriggerTestLab(u32),
    ToggleShowCfToken,
    PasteCfTunnelToken,
    SaveCfNamedTunnel,
    ClearCfNamedTunnel,
    SetHoverBypassModifier(HoverBypassModifier),
    ToggleMonitorExcluded(usize),
    SetDefaultOpenTab(PageId),
    SetNotchPowerMode(NotchPowerMode),
    ToggleAutoBatterySaverDc,
    ToggleOtpDetector,
    ToggleBatteryHealthAlerts,
    ToggleWidgetEnabled(config::WidgetId),
    MoveWidgetUp(config::WidgetId),
    MoveWidgetDown(config::WidgetId),
    ToggleWidgetDetached(config::WidgetId),
    ToggleWidgetAlwaysOnTop(config::WidgetId),
    DockAllWidgets,
    ResetWidgetsOrder,
    ToggleCalendarLivePill,
    SetCalendarLeadMins(u32),
    SetCalendarSyncInterval(u32),
    AddCalendarSubscription,
    ToggleCalendarSubscription(usize),
    RemoveCalendarSubscription(usize),
    SyncCalendarsNow,
    SetThemeKind(config::ThemeKind),
    SetCustomAccentHex(Option<String>),
    ApplyCustomAccentHex,
    SetNotchSizePreset(config::NotchSizePreset),
    SetNotchCornerPreset(config::NotchCornerPreset),
    SetUiDensity(config::UiDensity),
    ToggleSubtleDotGrid,
    ToggleCompactAlbumProgressRing,
    ResetCurrentSection,
    ExportNensProfile,
    ImportNensProfile,
    ToggleFocusMuteNotifications,
    ToggleFocusDistractionGuard,
    AddFocusGuardKeyword,
    RemoveFocusGuardKeyword(usize),
    ToggleRecIncludeNens,
    ToggleCommandPalette,
    SetLiveTickerMode(config::LiveTickerMode),
    ApplyLiveTickerConfig,
    ToggleBattery80Alert,
    ToggleBatteryLow20Alert,
    ToggleBtLowBatteryAlert,
    TogglePrayerPreCountdown,
    TogglePhoneInstantClipboardSync,
    SetVisualizerStyle(config::VisualizerStyle),
    SetAlbumArtStyle(config::AlbumArtStyle),
    SetFontPreset(config::FontPreset),
    SetNotchExpansionStyle(config::NotchExpansionStyle),
    SetDockBarStyle(config::DockBarStyle),
    ToggleClockAnalogFace,
    ToggleWeatherAmbientMotion,
    ToggleLiveNotchPreviewExpand,
}

#[derive(Debug, Clone)]
pub(super) struct HitBox {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
    pub(super) action: SettingsAction,
    pub(super) slider: Option<SliderKind>,
}

impl HitBox {
    pub(super) fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone)]
pub struct PendingSettingsUpdate {
    pub config: AppConfig,
    pub api_key: String,
}

pub(super) struct SettingsRenderer {
    pub(super) _d3d: ID3D11Device,
    pub(super) swap_chain: IDXGISwapChain1,
    pub(super) d2d_factory: ID2D1Factory1,
    pub(super) _d2d_device: ID2D1Device,
    pub(super) dc: ID2D1DeviceContext,
    pub(super) target_bmp: Option<ID2D1Bitmap1>,
    pub(super) brand_icon: Option<ID2D1Bitmap>,
    pub(super) dwrite: IDWriteFactory,
    pub(super) round_stroke: Option<ID2D1StrokeStyle>,
    pub(super) f_h1: IDWriteTextFormat,
    pub(super) f_h2: IDWriteTextFormat,
    pub(super) f_body: IDWriteTextFormat,
    pub(super) f_bold: IDWriteTextFormat,
    pub(super) f_small: IDWriteTextFormat,
    pub(super) f_mono: IDWriteTextFormat,
    pub(super) f_pixel: IDWriteTextFormat,
    pub(super) f_ar_title: IDWriteTextFormat,
    pub(super) f_ar_body: IDWriteTextFormat,
    pub(super) w_px: u32,
    pub(super) h_px: u32,
    pub(super) dpi_scale: f32,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SettingsScrollTrack {
    pub(super) right_x: f32,
    pub(super) top_y: f32,
    pub(super) bot_y: f32,
    pub(super) view_h: f32,
    pub(super) scroll: f32,
    pub(super) max_scroll: f32,
}

impl SettingsScrollTrack {
    pub(super) fn thumb_metrics(&self) -> (f32, f32, f32) {
        let track_h = (self.bot_y - self.top_y).max(16.0);
        let content_h = (self.view_h + self.max_scroll).max(self.view_h).max(1.0);
        let ratio = (self.view_h / content_h).clamp(0.12, 1.0);
        let thumb_h = (track_h * ratio).clamp(track_h.min(22.0), track_h);
        let travel = (track_h - thumb_h).max(0.0);
        let frac = if self.max_scroll > 0.5 {
            (self.scroll / self.max_scroll).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (self.top_y + travel * frac, thumb_h, travel)
    }

    pub(super) fn hit_contains(&self, x: f32, y: f32) -> bool {
        x >= self.right_x - 16.0 && x <= self.right_x + 8.0 && y >= self.top_y - 4.0 && y <= self.bot_y + 4.0
    }

    pub(super) fn scroll_for_drag_y(&self, y: f32, grab_y: f32) -> f32 {
        let (_, _, travel) = self.thumb_metrics();
        if travel <= 0.5 || self.max_scroll <= 0.5 {
            return 0.0;
        }
        let thumb_top = (y - grab_y - self.top_y).clamp(0.0, travel);
        (thumb_top / travel).clamp(0.0, 1.0) * self.max_scroll
    }
}

pub(super) struct SettingsBridge {
    pub(super) notch_hwnd: usize,
    pub(super) settings_hwnd: usize,
    pub(super) config: AppConfig,
    pub(super) api_key: String,
    pub(super) lat_buf: String,
    pub(super) lng_buf: String,
    pub(super) custom_model_buf: String,
    pub(super) local_ai_base_url_buf: String,
    pub(super) local_ai_model_buf: String,
    pub(super) local_ai_models: Vec<String>,
    pub(super) local_models_busy: bool,
    pub(super) last_sound_preview_ms: u64,
    pub(super) shelf_clean_buf: String,
    pub(super) cf_tunnel_url_buf: String,
    pub(super) cf_tunnel_token_buf: String,
    pub(super) hidden_app_buf: String,
    pub(super) focus_guard_input_buf: String,
    pub(super) calendar_ics_buf: String,
    pub(super) custom_accent_hex_buf: String,
    pub(super) live_ticker_input_buf: String,
    pub(super) cf_token_saved: bool,
    pub(super) show_cf_token: bool,
    pub(super) search_query: String,
    pub(super) show_key: bool,
    pub(super) models_busy: bool,
    pub(super) monitors: Vec<MonitorRect>,
    pub(super) section: SettingsSection,
    pub(super) focused: EditField,
    pub(super) recording: RecordTarget,
    pub(super) active_slider: Option<(SliderKind, f32, f32)>,
    pub(super) cursor_dip: (f32, f32),
    pub(super) scroll_y: f32,
    pub(super) max_scroll_y: f32,
    pub(super) status_msg: String,
    pub(super) log_tail_lines: Vec<String>,
    pub(super) hit_boxes: Vec<HitBox>,
    pub(super) page_drag_slots: Vec<(usize, PageId, f32, f32)>,
    pub(super) dragging_page: Option<(PageId, f32, usize)>,
    pub(super) ai_model_dropdown_open: bool,
    pub(super) ai_model_dropdown_rect: Option<D2D_RECT_F>,
    pub(super) ai_model_dropdown_scroll: f32,
    pub(super) renderer: Option<SettingsRenderer>,
    pub(super) pending_update: Option<PendingSettingsUpdate>,
    pub(super) anim_start_ms: u64,
    pub(super) window_anim: SymmetricWindowAnim,
    pub(super) motion_preview_spring: Spring,
    pub(super) motion_preview_cycle_ms: u64,
    pub(super) motion_preview_target_high: bool,
    pub(super) sidebar_pill_y: Spring,
    pub(super) section_trans_t: Spring,
    pub(super) cached_audio_outputs: Vec<crate::widgets::audio_power::AudioOutputDevice>,
    pub(super) cached_audio_inputs: Vec<crate::widgets::audio_power::AudioOutputDevice>,
    pub(super) audio_devices_cached_ms: u64,
    pub(super) audio_refresh_in_flight: bool,
    pub(super) cached_phone_qr_key: (u16, String, String),
    pub(super) cached_phone_qr_mat: Option<Vec<Vec<bool>>>,
    pub(super) cached_phone_pc_name: String,
    pub(super) cached_phone_lan_ip: String,
    pub(super) cached_phone_ts_ip: String,
    pub(super) phone_net_cached_ms: u64,
    pub(super) phone_net_refresh_in_flight: bool,
    pub(super) main_scroll_track: Option<SettingsScrollTrack>,
    pub(super) dd_scroll_track: Option<SettingsScrollTrack>,
    pub(super) dragging_settings_scroll: Option<(bool, f32)>,
    pub(super) expanded_drawers: [bool; AdvancedDrawerId::COUNT],
    pub(super) drawer_springs: [Spring; AdvancedDrawerId::COUNT],
    pub(super) drawer_content_heights: [f32; AdvancedDrawerId::COUNT],
    pub(super) preview_expand_t: Spring,
    pub(super) preview_expanded: bool,
    pub(super) search_anchors: Vec<(&'static str, f32, f32)>,
    pub(super) pending_scroll_id: Option<&'static str>,
    pub(super) target_scroll_y: Option<f32>,
    pub(super) highlight_target: Option<(&'static str, u64)>,
}

static BRIDGE: OnceLock<Arc<Mutex<SettingsBridge>>> = OnceLock::new();
static CLASS_REGISTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static SETTINGS_WALLPAPER_PALETTE: OnceLock<Mutex<Option<[(u8, u8, u8); 4]>>> = OnceLock::new();
static SETTINGS_WALLPAPER_SPAWNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn get_or_spawn_settings_wallpaper_palette() -> Option<[(u8, u8, u8); 4]> {
    if !SETTINGS_WALLPAPER_SPAWNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        std::thread::Builder::new()
            .name("SettingsWallpaper".into())
            .spawn(|| {
                if let Some(pal) = sample_desktop_wallpaper_palette() {
                    if let Ok(mut g) = SETTINGS_WALLPAPER_PALETTE
                        .get_or_init(|| Mutex::new(None))
                        .lock()
                    {
                        *g = Some(pal);
                    }
                }
            })
            .ok();
    }
    SETTINGS_WALLPAPER_PALETTE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .and_then(|g| *g)
}

pub(super) fn get_bridge() -> &'static Arc<Mutex<SettingsBridge>> {
    BRIDGE.get_or_init(|| {
        Arc::new(Mutex::new(SettingsBridge {
            notch_hwnd: 0,
            settings_hwnd: 0,
            config: AppConfig::default(),
            api_key: String::new(),
            lat_buf: "30.0444".to_string(),
            lng_buf: "31.2357".to_string(),
            custom_model_buf: AppConfig::default().ai_model,
            local_ai_base_url_buf: String::new(),
            local_ai_model_buf: String::new(),
            local_ai_models: Vec::new(),
            local_models_busy: false,
            last_sound_preview_ms: 0,
            shelf_clean_buf: "120m".to_string(),
            cf_tunnel_url_buf: String::new(),
            cf_tunnel_token_buf: String::new(),
            hidden_app_buf: String::new(),
            focus_guard_input_buf: String::new(),
            calendar_ics_buf: String::new(),
            custom_accent_hex_buf: String::new(),
            live_ticker_input_buf: SettingsBridge::active_live_ticker_str(&AppConfig::default()),
            cf_token_saved: false,
            show_cf_token: false,
            search_query: String::new(),
            show_key: false,
            models_busy: false,
            monitors: Vec::new(),
            section: SettingsSection::General,
            focused: EditField::None,
            recording: RecordTarget::None,
            active_slider: None,
            cursor_dip: (-1.0, -1.0),
            scroll_y: 0.0,
            max_scroll_y: 140.0,
            status_msg: format!("Config: {}", config::config_file_path().display()),
            log_tail_lines: Vec::new(),
            hit_boxes: Vec::with_capacity(64),
            page_drag_slots: Vec::new(),
            dragging_page: None,
            ai_model_dropdown_open: false,
            ai_model_dropdown_rect: None,
            ai_model_dropdown_scroll: 0.0,
            renderer: None,
            pending_update: None,
            anim_start_ms: crate::app::get_tick_ms(),
            window_anim: SymmetricWindowAnim::new_opening(),
            motion_preview_spring: Spring::from_freq_damping(0.0, 20.0, 0.68),
            motion_preview_cycle_ms: crate::app::get_tick_ms(),
            motion_preview_target_high: true,
            sidebar_pill_y: Spring::from_freq_damping(SIDEBAR_LIST_TOP, 28.0, 0.84),
            section_trans_t: Spring::from_freq_damping(1.0, 26.0, 0.88),
            cached_audio_outputs: Vec::new(),
            cached_audio_inputs: Vec::new(),
            audio_devices_cached_ms: 0,
            audio_refresh_in_flight: false,
            cached_phone_qr_key: (0, String::new(), String::new()),
            cached_phone_qr_mat: None,
            cached_phone_pc_name: String::new(),
            cached_phone_lan_ip: String::new(),
            cached_phone_ts_ip: String::new(),
            phone_net_cached_ms: 0,
            phone_net_refresh_in_flight: false,
            main_scroll_track: None,
            dd_scroll_track: None,
            dragging_settings_scroll: None,
            expanded_drawers: [false; AdvancedDrawerId::COUNT],
            drawer_springs: std::array::from_fn(|_| Spring::from_freq_damping(0.0, 26.0, 0.86)),
            drawer_content_heights: [0.0; AdvancedDrawerId::COUNT],
            preview_expand_t: Spring::from_freq_damping(0.0, 20.0, 0.78),
            preview_expanded: false,
            search_anchors: Vec::with_capacity(96),
            pending_scroll_id: None,
            target_scroll_y: None,
            highlight_target: None,
        }))
    })
}

impl SettingsBridge {
    pub(super) fn active_live_ticker_str(cfg: &AppConfig) -> String {
        match cfg.live_ticker_mode {
            config::LiveTickerMode::Currencies => cfg.live_ticker_fx_pairs.clone(),
            config::LiveTickerMode::Crypto => cfg.live_ticker_crypto.clone(),
            config::LiveTickerMode::Stocks => cfg.live_ticker_stocks.clone(),
            config::LiveTickerMode::Sports => cfg.live_ticker_sports.clone(),
        }
    }

    pub(super) fn sync_motion_preview_tuning(&mut self) {
        let speed = self.config.spring_speed_scale.clamp(0.5, 2.0);
        let damp = self.config.spring_damping_scale.clamp(0.75, 1.35);
        match self.config.motion_preset {
            MotionPreset::FluidIos => self.motion_preview_spring.tune_freq_damping(20.0 * speed, (0.66 * damp).clamp(0.50, 1.05)),
            MotionPreset::Snappy => self.motion_preview_spring.tune_freq_damping(30.0 * speed, (0.88 * damp).clamp(0.55, 1.05)),
            MotionPreset::Silky => self.motion_preview_spring.tune_freq_damping(12.5 * speed, (0.94 * damp).clamp(0.60, 1.05)),
            MotionPreset::ReducedMotion => {
                self.motion_preview_spring.tune_freq_damping(60.0, 1.0);
                self.motion_preview_spring.snap(self.motion_preview_spring.target);
            }
        }
    }

    pub(super) fn trigger_motion_preview(&mut self) {
        self.sync_motion_preview_tuning();
        self.motion_preview_target_high = true;
        self.motion_preview_cycle_ms = crate::app::get_tick_ms();
        if self.config.motion_preset == MotionPreset::ReducedMotion {
            self.motion_preview_spring.snap(1.0);
        } else {
            self.motion_preview_spring.snap(0.0);
            self.motion_preview_spring.target = 1.0;
        }
    }

    pub(super) fn is_drawer_open(&self, id: AdvancedDrawerId) -> bool {
        self.expanded_drawers[id.index()]
    }

    pub(super) fn set_drawer_open(&mut self, id: AdvancedDrawerId, open: bool) {
        let idx = id.index();
        self.expanded_drawers[idx] = open;
        let tgt = if open { 1.0 } else { 0.0 };
        if self.config.notch_power_mode == NotchPowerMode::UltraBatterySaver
            || self.config.motion_preset == MotionPreset::ReducedMotion
        {
            self.drawer_springs[idx].snap(tgt);
        } else {
            self.drawer_springs[idx].set_target(tgt);
        }
    }

    pub(super) fn record_anchor(&mut self, id: &'static str, content_y: f32, h: f32) {
        self.search_anchors.push((id, content_y, h));
    }

    pub(super) fn highlight_alpha(&self, id: &str) -> f32 {
        let Some((tgt_id, start_ms)) = self.highlight_target else {
            return 0.0;
        };
        if tgt_id != id {
            return 0.0;
        }
        let elapsed = crate::app::get_tick_ms().saturating_sub(start_ms) as f32;
        if elapsed >= 1250.0 {
            return 0.0;
        }
        let u = (elapsed / 1250.0).clamp(0.0, 1.0);
        let fade = (1.0 - u) * (1.0 - u);
        let pulse = 0.72 + 0.28 * (u * std::f32::consts::PI * 3.0).sin().abs();
        (fade * pulse).clamp(0.0, 1.0)
    }
}

pub(super) fn section_needs_continuous_preview(sec: SettingsSection) -> bool {
    matches!(
        sec,
        SettingsSection::Appearance
            | SettingsSection::MotionAndFeel
            | SettingsSection::MediaAndHud
            | SettingsSection::WidgetsAndCalendar
            | SettingsSection::Productivity
            | SettingsSection::AiPhoneMascot
    )
}

pub(super) fn spawn_refresh_audio_devices_if_stale(hwnd: HWND, force: bool) {
    let should_spawn = {
        let Ok(mut g) = get_bridge().lock() else { return };
        let now = crate::app::get_tick_ms();
        let stale = g.audio_devices_cached_ms == 0 || now.saturating_sub(g.audio_devices_cached_ms) >= 30_000;
        if (force || stale) && !g.audio_refresh_in_flight {
            g.audio_refresh_in_flight = true;
            true
        } else {
            false
        }
    };
    if !should_spawn {
        return;
    }
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("SettingsAudioDevs".into())
        .spawn(move || {
            let outs = crate::widgets::audio_power::enumerate_audio_outputs();
            let ins = crate::widgets::audio_power::enumerate_audio_inputs();
            if let Ok(mut g) = get_bridge().lock() {
                g.cached_audio_outputs = outs;
                g.cached_audio_inputs = ins;
                g.audio_devices_cached_ms = crate::app::get_tick_ms();
                g.audio_refresh_in_flight = false;
            }
            if hwnd_raw != 0 {
                let h = HWND(hwnd_raw as _);
                unsafe {
                    if IsWindow(Some(h)).as_bool() {
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            }
        })
        .ok();
}

pub(super) fn spawn_refresh_phone_net_if_stale(hwnd: HWND, force: bool) {
    let cfg_opt = {
        let Ok(mut g) = get_bridge().lock() else { return };
        let now = crate::app::get_tick_ms();
        let key = (
            g.config.phone_drop.listen_port,
            g.config.phone_drop.pair_token.clone(),
            g.config.phone_drop.cloudflare_named_tunnel_url.clone(),
        );
        let key_changed = g.cached_phone_qr_key != key;
        let stale = g.phone_net_cached_ms == 0 || now.saturating_sub(g.phone_net_cached_ms) >= 30_000;
        if (force || key_changed || stale) && !g.phone_net_refresh_in_flight {
            g.phone_net_refresh_in_flight = true;
            g.cached_phone_qr_key = key;
            Some(g.config.phone_drop.clone())
        } else {
            None
        }
    };
    let Some(cfg) = cfg_opt else { return };
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("SettingsPhoneNet".into())
        .spawn(move || {
            let (_json, qr_mat) = build_pairing_qr_payload(&cfg);
            let pc_name = detect_pc_name();
            let lan_ip = detect_lan_ip().unwrap_or_else(|| "Not connected".into());
            let ts_ip = detect_tailscale_ip().unwrap_or_else(|| "Not running".into());
            if let Ok(mut g) = get_bridge().lock() {
                g.cached_phone_qr_mat = qr_mat;
                g.cached_phone_pc_name = pc_name;
                g.cached_phone_lan_ip = lan_ip;
                g.cached_phone_ts_ip = ts_ip;
                g.phone_net_cached_ms = crate::app::get_tick_ms();
                g.phone_net_refresh_in_flight = false;
            }
            if hwnd_raw != 0 {
                let h = HWND(hwnd_raw as _);
                unsafe {
                    if IsWindow(Some(h)).as_bool() {
                        let _ = InvalidateRect(Some(h), None, false);
                    }
                }
            }
        })
        .ok();
}

pub(super) fn sync_preview_timer(hwnd: HWND, sec: SettingsSection) {
    unsafe {
        if IsIconic(hwnd).as_bool() || !windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool() {
            let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW);
            return;
        }
        let anim_active = get_bridge()
            .lock()
            .map(|g| {
                !g.sidebar_pill_y.is_settled()
                    || !g.section_trans_t.is_settled()
                    || !g.preview_expand_t.is_settled()
                    || g.drawer_springs.iter().any(|s| !s.is_settled())
                    || g.target_scroll_y.is_some()
                    || g.highlight_target.is_some()
            })
            .unwrap_or(false);
        if anim_active {
            let _ = SetTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW, 16, None);
        } else if section_needs_continuous_preview(sec) {
            let _ = SetTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW, 33, None);
        } else {
            let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW);
        }
    }
}

#[cfg(test)]
pub fn set_scroll_for_capture(scroll_y: f32) {
    if let Ok(mut g) = get_bridge().lock() {
        g.scroll_y = scroll_y.max(0.0);
    }
    if let Some(hwnd) = active_settings_hwnd() {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

pub fn notify_models_refreshed(cfg: &AppConfig) {
    let hwnd_opt = {
        let Ok(mut g) = get_bridge().lock() else { return };
        g.models_busy = false;
        g.config.cached_ai_models = cfg.cached_ai_models.clone();
        g.config.ai_model = cfg.ai_model.clone();
        g.custom_model_buf = cfg.ai_model.clone();
        g.status_msg = format!("Discovered {} Gemini models", g.config.cached_ai_models.len());
        if g.settings_hwnd != 0 {
            Some(HWND(g.settings_hwnd as _))
        } else {
            None
        }
    };
    if let Some(hwnd) = hwnd_opt {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

pub fn notify_models_failed() {
    let hwnd_opt = {
        let Ok(mut g) = get_bridge().lock() else { return };
        g.models_busy = false;
        g.status_msg = "Model refresh failed — check API key or network".into();
        if g.settings_hwnd != 0 {
            Some(HWND(g.settings_hwnd as _))
        } else {
            None
        }
    };
    if let Some(hwnd) = hwnd_opt {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

pub fn active_settings_hwnd() -> Option<HWND> {
    let raw = SETTINGS_HWND_ATOMIC.load(std::sync::atomic::Ordering::Relaxed);
    if raw == 0 {
        return None;
    }
    let hwnd = HWND(raw as _);
    if unsafe { IsWindow(Some(hwnd)).as_bool() } {
        Some(hwnd)
    } else {
        None
    }
}

pub fn take_pending_update() -> Option<PendingSettingsUpdate> {
    get_bridge().lock().ok()?.pending_update.take()
}

unsafe fn bring_settings_to_foreground(hwnd: HWND) {
    if IsIconic(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    } else {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    }
    let _ = BringWindowToTop(hwnd);
    let _ = SetForegroundWindow(hwnd);
}

pub fn sync_monitors(monitors: &[MonitorRect]) {
    let resolved = if monitors.is_empty() {
        crate::win32::fullscreen::enumerate_monitors()
    } else {
        monitors.to_vec()
    };
    if let Ok(mut g) = get_bridge().lock() {
        g.monitors = resolved;
    }
    if let Some(hwnd) = active_settings_hwnd() {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

pub fn open_or_focus(
    notch_hwnd: HWND,
    cfg: &AppConfig,
    api_key: &str,
    monitors: &[MonitorRect],
    section: SettingsSection,
) {
    let resolved_monitors = if monitors.is_empty() {
        crate::win32::fullscreen::enumerate_monitors()
    } else {
        monitors.to_vec()
    };
    {
        if let Ok(mut g) = get_bridge().lock() {
            g.notch_hwnd = notch_hwnd.0 as usize;
            g.config = cfg.clone();
            g.monitors = resolved_monitors.clone();
            g.api_key = api_key.to_string();
            g.lat_buf = format!("{:.4}", cfg.prayer.latitude);
            g.lng_buf = format!("{:.4}", cfg.prayer.longitude);
            g.custom_model_buf = cfg.ai_model.clone();
            g.local_ai_base_url_buf = cfg.effective_local_ai_base_url();
            g.local_ai_model_buf = cfg.local_ai_model.clone();
            g.shelf_clean_buf = if cfg.shelf_auto_clean_mins == 0 {
                "120m".to_string()
            } else {
                format!("{}m", cfg.shelf_auto_clean_mins)
            };
            g.cf_tunnel_url_buf = cfg.phone_drop.cloudflare_named_tunnel_url.clone();
            g.cf_tunnel_token_buf.clear();
            g.cf_token_saved = config::has_dpapi_cf_tunnel_token();
            g.show_cf_token = false;
            g.hidden_app_buf.clear();
            g.focus_guard_input_buf.clear();
            g.custom_accent_hex_buf = cfg.custom_accent_hex.clone().unwrap_or_default();
            g.live_ticker_input_buf = SettingsBridge::active_live_ticker_str(cfg);
            g.section = section;
            g.focused = EditField::None;
            g.recording = RecordTarget::None;
            g.scroll_y = 0.0;
            g.sync_motion_preview_tuning();
            g.window_anim.begin_open();
            g.status_msg = format!("Config: {}", config::config_file_path().display());
            if section == SettingsSection::ShortcutsDiagnostics {
                g.log_tail_lines = read_log_tail(10);
            }
            let idx = SettingsSection::ALL.iter().position(|&s| s == section).unwrap_or(0);
            g.sidebar_pill_y.snap(SIDEBAR_LIST_TOP + idx as f32 * SIDEBAR_ROW_PITCH);
        }
    }

    if let Some(existing) = active_settings_hwnd() {
        logger::event("Bringing Dark Mode Settings window to foreground");
        if section == SettingsSection::Productivity {
            spawn_refresh_audio_devices_if_stale(existing, false);
        } else if section == SettingsSection::AiPhoneMascot {
            spawn_refresh_phone_net_if_stale(existing, false);
        }
        unsafe {
            let a_u8 = get_bridge()
                .lock()
                .map(|g| (g.window_anim.alpha() * 255.0).round().clamp(16.0, 255.0) as u8)
                .unwrap_or(255);
            let _ = SetLayeredWindowAttributes(existing, COLORREF(0), a_u8, LWA_ALPHA);
            let _ = SetTimer(Some(existing), TIMER_SETTINGS_WIN_ANIM, 16, None);
            bring_settings_to_foreground(existing);
            sync_preview_timer(existing, section);
            let _ = InvalidateRect(Some(existing), None, false);
        }
        return;
    }

    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            logger::error("Settings window GetModuleHandleW failed");
            return;
        };
        let cls_w = w("MyNotchSettingsWindow");
        if !CLASS_REGISTERED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(settings_wnd_proc),
                hInstance: hinst.into(),
                hIcon: crate::win32::hooks::load_app_icon(false),
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
        }

        let mon = resolved_monitors.get(cfg.monitor_index).or_else(|| resolved_monitors.first()).cloned();
        let dpi = GetDpiForWindow(notch_hwnd);
        let scale = if dpi > 0 { (dpi as f32 / 96.0).clamp(1.0, 2.5) } else { 1.0 };
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut adj = RECT {
            left: 0,
            top: 0,
            right: (LOGICAL_W * scale).round() as i32,
            bottom: (LOGICAL_H * scale).round() as i32,
        };
        let _ = AdjustWindowRectEx(&mut adj, style, false, WS_EX_LAYERED);
        let w_px = adj.right - adj.left;
        let h_px = adj.bottom - adj.top;

        let (x, y) = if let Some(m) = mon {
            let mw = m.rect.right - m.rect.left;
            let mh = m.rect.bottom - m.rect.top;
            (m.rect.left + (mw - w_px) / 2, m.rect.top + (mh - h_px) / 2)
        } else {
            (180, 100)
        };

        let title_w = w("Nens Settings");
        match CreateWindowExW(
            WS_EX_LAYERED,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            style,
            x,
            y,
            w_px,
            h_px,
            None,
            None,
            Some(hinst.into()),
            None,
        ) {
            Ok(hwnd) => {
                let big_ico = crate::win32::hooks::load_app_icon(false);
                let sml_ico = crate::win32::hooks::load_app_icon(true);
                let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(big_ico.0 as isize)));
                let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(sml_ico.0 as isize)));
                SETTINGS_HWND_ATOMIC.store(hwnd.0 as usize, std::sync::atomic::Ordering::Relaxed);
                if let Ok(mut g) = get_bridge().lock() {
                    g.settings_hwnd = hwnd.0 as usize;
                    g.window_anim.begin_open();
                }
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 20, LWA_ALPHA);
                let _ = SetTimer(Some(hwnd), TIMER_SETTINGS_WIN_ANIM, 16, None);
                bring_settings_to_foreground(hwnd);
                sync_preview_timer(hwnd, section);
                if section == SettingsSection::Productivity {
                    spawn_refresh_audio_devices_if_stale(hwnd, false);
                } else if section == SettingsSection::AiPhoneMascot {
                    spawn_refresh_phone_net_if_stale(hwnd, false);
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
                logger::event(&format!(
                    "Opened Dark Mode Settings Studio window HWND=0x{:X} ({}x{})",
                    hwnd.0 as usize, w_px, h_px
                ));
            }
            Err(e) => {
                logger::error(&format!("Failed creating Dark Mode Settings window: {e}"));
            }
        }
    }
}

pub fn open_or_focus_setting(
    notch_hwnd: HWND,
    cfg: &AppConfig,
    api_key: &str,
    monitors: &[MonitorRect],
    setting_id: &'static str,
) {
    let entry_opt = SETTING_SEARCH_INDEX.iter().find(|e| e.id == setting_id);
    let section = entry_opt.map(|e| e.category).unwrap_or(SettingsSection::General);
    open_or_focus(notch_hwnd, cfg, api_key, monitors, section);
    if let Some(entry) = entry_opt {
        if let Ok(mut g) = get_bridge().lock() {
            g.search_query.clear();
            g.focused = EditField::None;
            if let Some(d) = entry.in_advanced_drawer {
                g.set_drawer_open(d, true);
            }
            g.pending_scroll_id = Some(entry.id);
            g.target_scroll_y = None;
            g.highlight_target = Some((entry.id, crate::app::get_tick_ms()));
        }
        if let Some(hwnd) = active_settings_hwnd() {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, 4);

            let dpi = GetDpiForWindow(hwnd);
            let sc = if dpi > 0 { (dpi as f32 / 96.0).clamp(1.0, 2.5) } else { 1.0 };
            let mut cr = RECT::default();
            let _ = GetClientRect(hwnd, &mut cr);
            let cw = (cr.right - cr.left).max(320) as u32;
            let ch = (cr.bottom - cr.top).max(240) as u32;

            match SettingsRenderer::new(hwnd, cw, ch, sc) {
                Ok(r) => {
                    if let Ok(mut g) = get_bridge().lock() {
                        g.renderer = Some(r);
                        let sec = g.section;
                        drop(g);
                        sync_preview_timer(hwnd, sec);
                    }
                }
                Err(e) => logger::error(&format!("Settings Direct2D init failed: {e}")),
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Ok(mut g) = get_bridge().lock() {
                if !g.window_anim.closing {
                    g.window_anim.begin_close();
                    let _ = SetTimer(Some(hwnd), TIMER_SETTINGS_WIN_ANIM, 16, None);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_SETTINGS_WIN_ANIM {
                let mut destroy = false;
                let mut kill_anim_timer = false;
                let mut alpha_u8 = 255u8;
                if let Ok(mut g) = get_bridge().lock() {
                    let (_, finished_closing) = g.window_anim.step(0.016);
                    if finished_closing {
                        destroy = true;
                        kill_anim_timer = true;
                    } else {
                        alpha_u8 = (g.window_anim.alpha() * 255.0).round().clamp(4.0, 255.0) as u8;
                        if g.window_anim.is_settled_open() {
                            alpha_u8 = 255;
                            kill_anim_timer = true;
                        }
                    }
                }
                if destroy {
                    let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_WIN_ANIM);
                    let _ = DestroyWindow(hwnd);
                } else {
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha_u8, LWA_ALPHA);
                    if kill_anim_timer {
                        let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_WIN_ANIM);
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            } else if wparam.0 == TIMER_SETTINGS_PREVIEW {
                if IsIconic(hwnd).as_bool() || !windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool() {
                    let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW);
                    return LRESULT(0);
                }
                let mut kill_preview = false;
                let mut need_fast_timer = false;
                let mut active_sec = SettingsSection::General;
                if let Ok(mut g) = get_bridge().lock() {
                    g.sidebar_pill_y.step(0.016);
                    g.section_trans_t.step(0.016);
                    let snap_instant = g.config.notch_power_mode == NotchPowerMode::UltraBatterySaver
                        || g.config.motion_preset == MotionPreset::ReducedMotion;
                    if snap_instant {
                        let ptgt = g.preview_expand_t.target;
                        g.preview_expand_t.snap(ptgt);
                        for ds in &mut g.drawer_springs {
                            let dtgt = ds.target;
                            ds.snap(dtgt);
                        }
                    } else {
                        g.preview_expand_t.step(0.016);
                        for ds in &mut g.drawer_springs {
                            ds.step(0.016);
                        }
                    }
                    active_sec = g.section;
                    if let Some(tgt_y) = g.target_scroll_y {
                        let clamped = tgt_y.clamp(0.0, g.max_scroll_y.max(0.0));
                        let diff = clamped - g.scroll_y;
                        if diff.abs() <= 0.8 {
                            g.scroll_y = clamped;
                            g.target_scroll_y = None;
                        } else {
                            let (next_sy, settled) = crate::util::spring::exp_lerp(g.scroll_y, clamped, 18.0, 0.016);
                            g.scroll_y = next_sy;
                            if settled {
                                g.target_scroll_y = None;
                            }
                        }
                    }
                    if let Some((_, start_ms)) = g.highlight_target {
                        if crate::app::get_tick_ms().saturating_sub(start_ms) >= 1250 {
                            g.highlight_target = None;
                        }
                    }
                    if g.section == SettingsSection::MotionAndFeel {
                        let now = crate::app::get_tick_ms();
                        if now.saturating_sub(g.motion_preview_cycle_ms) >= 1450 {
                            g.motion_preview_cycle_ms = now;
                            g.motion_preview_target_high = !g.motion_preview_target_high;
                            let tgt = if g.motion_preview_target_high { 1.0 } else { 0.0 };
                            if g.config.motion_preset == MotionPreset::ReducedMotion {
                                g.motion_preview_spring.snap(tgt);
                            } else {
                                g.motion_preview_spring.target = tgt;
                            }
                        } else {
                            g.motion_preview_spring.step(0.033);
                        }
                    }
                    let spring_active = !g.sidebar_pill_y.is_settled()
                        || !g.section_trans_t.is_settled()
                        || !g.preview_expand_t.is_settled()
                        || g.drawer_springs.iter().any(|s| !s.is_settled())
                        || g.target_scroll_y.is_some()
                        || g.highlight_target.is_some();
                    need_fast_timer = spring_active;
                    if !section_needs_continuous_preview(g.section) && !spring_active {
                        kill_preview = true;
                    }
                }
                if active_sec == SettingsSection::Productivity {
                    spawn_refresh_audio_devices_if_stale(hwnd, false);
                } else if active_sec == SettingsSection::AiPhoneMascot {
                    spawn_refresh_phone_net_if_stale(hwnd, false);
                }
                if kill_preview {
                    let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW);
                } else if !need_fast_timer && section_needs_continuous_preview(active_sec) {
                    // Step down from 16ms spring cadence to 33ms (~30fps) once section springs settle
                    let _ = SetTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW, 33, None);
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_SIZE | WM_DPICHANGED => {
            if msg == WM_SIZE && wparam.0 == SIZE_MINIMIZED as usize {
                let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW);
                return LRESULT(0);
            }
            let dpi = GetDpiForWindow(hwnd);
            let sc = if dpi > 0 { (dpi as f32 / 96.0).clamp(1.0, 2.5) } else { 1.0 };
            let mut cr = RECT::default();
            let _ = GetClientRect(hwnd, &mut cr);
            let cw = (cr.right - cr.left).max(16) as u32;
            let ch = (cr.bottom - cr.top).max(16) as u32;
            let mut sec_opt = None;
            if let Ok(mut g) = get_bridge().lock() {
                if let Some(r) = &mut g.renderer {
                    r.resize(cw, ch, sc);
                }
                sec_opt = Some(g.section);
            }
            if let Some(sec) = sec_opt {
                sync_preview_timer(hwnd, sec);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut needs_redraw = false;
            let slider_drag = get_bridge().lock().ok().and_then(|mut g| {
                let sc = g.renderer.as_ref().map(|r| r.dpi_scale).unwrap_or(1.0);
                let x = x_px / sc;
                let y = y_px / sc;
                let prev = g.cursor_dip;
                g.cursor_dip = (x, y);
                if (x - prev.0).abs() > 1.0 || (y - prev.1).abs() > 1.0 {
                    needs_redraw = true;
                }
                if let Some((is_dd, grab_y)) = g.dragging_settings_scroll {
                    let track_opt = if is_dd { g.dd_scroll_track } else { g.main_scroll_track };
                    if let Some(trk) = track_opt {
                        let next_scroll = trk.scroll_for_drag_y(y, grab_y);
                        if is_dd {
                            g.ai_model_dropdown_scroll = next_scroll;
                        } else {
                            g.scroll_y = next_scroll;
                            g.target_scroll_y = None;
                        }
                        needs_redraw = true;
                    }
                    return None;
                }
                if let Some((pid, _, _cur_slot)) = g.dragging_page {
                    let next_slot = g
                        .page_drag_slots
                        .iter()
                        .position(|(_, _, top, bot)| y < (top + bot) * 0.5)
                        .unwrap_or(g.page_drag_slots.len().saturating_sub(1));
                    g.dragging_page = Some((pid, y, next_slot));
                    needs_redraw = true;
                }
                if let Some((kind, sx, sw)) = g.active_slider {
                    let ratio = ((x - sx) / sw.max(1.0)).clamp(0.0, 1.0);
                    return Some((kind, ratio));
                }
                None
            });
            if let Some((kind, ratio)) = slider_drag {
                handle_action(hwnd, SettingsAction::SetSliderRatio(kind, ratio));
                let _ = InvalidateRect(Some(hwnd), None, false);
            } else if needs_redraw {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if GetForegroundWindow() != hwnd {
                bring_settings_to_foreground(hwnd);
            }
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut capture_drag = false;
            let slider_hit = get_bridge().lock().ok().and_then(|mut g| {
                let sc = g.renderer.as_ref().map(|r| r.dpi_scale).unwrap_or(1.0);
                let x = x_px / sc;
                let y = y_px / sc;
                g.cursor_dip = (x, y);
                for (is_dd, trk_opt) in [(true, g.dd_scroll_track), (false, g.main_scroll_track)] {
                    if let Some(trk) = trk_opt {
                        if trk.hit_contains(x, y) {
                            let (ty, th, _) = trk.thumb_metrics();
                            let grab_y = if y >= ty && y <= ty + th { y - ty } else { th * 0.5 };
                            let next_scroll = trk.scroll_for_drag_y(y, grab_y);
                            if is_dd {
                                g.ai_model_dropdown_scroll = next_scroll;
                            } else {
                                g.scroll_y = next_scroll;
                            g.target_scroll_y = None;
                                g.target_scroll_y = None;
                            }
                            g.dragging_settings_scroll = Some((is_dd, grab_y));
                            capture_drag = true;
                            return None;
                        }
                    }
                }
                if let Some(hb) = g.hit_boxes.iter().rev().find(|hb| hb.contains(x, y)).cloned() {
                    if let SettingsAction::StartDragPage(pid, idx) = hb.action {
                        g.dragging_page = Some((pid, y, idx));
                        capture_drag = true;
                        return None;
                    }
                    if let Some(kind) = hb.slider {
                        g.active_slider = Some((kind, hb.x, hb.w));
                        let ratio = ((x - hb.x) / hb.w.max(1.0)).clamp(0.0, 1.0);
                        return Some((kind, ratio));
                    }
                }
                None
            });
            if capture_drag {
                windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
            } else if let Some((kind, ratio)) = slider_hit {
                windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
                handle_action(hwnd, SettingsAction::SetSliderRatio(kind, ratio));
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let kind = get_bridge()
                .lock()
                .ok()
                .map(|g| {
                    let (x, y) = g.cursor_dip;
                    for hb in g.hit_boxes.iter().rev() {
                        if hb.contains(x, y) {
                            return match hb.action {
                                SettingsAction::FocusField(_) => 2,
                                _ => 1,
                            };
                        }
                    }
                    0
                })
                .unwrap_or(0);
            if kind > 0 {
                let id = if kind == 2 { IDC_IBEAM } else { IDC_HAND };
                if let Ok(hcur) = LoadCursorW(None, id) {
                    windows::Win32::UI::WindowsAndMessaging::SetCursor(Some(hcur));
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONUP => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let (was_scroll, was_slider, slider_kind_opt, drag_commit, act_opt) = get_bridge()
                .lock()
                .ok()
                .map(|mut g| {
                    if g.dragging_settings_scroll.take().is_some() {
                        return (true, false, None, None, None);
                    }
                    let prev_slider = g.active_slider.take();
                    let was = prev_slider.is_some();
                    let kind_opt = prev_slider.map(|(k, _, _)| k);
                    let drag = g.dragging_page.take();
                    let sc = g.renderer.as_ref().map(|r| r.dpi_scale).unwrap_or(1.0);
                    let x = x_px / sc;
                    let y = y_px / sc;
                    g.cursor_dip = (x, y);
                    if drag.is_some() {
                        return (false, false, None, drag, None);
                    }
                    let hit = g
                        .hit_boxes
                        .iter()
                        .rev()
                        .find(|hb| hb.contains(x, y))
                        .map(|hb| hb.action.clone());
                    (false, was, kind_opt, None, hit)
                })
                .unwrap_or((false, false, None, None, None));
            if was_scroll {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                let _ = InvalidateRect(Some(hwnd), None, false);
            } else if let Some((pid, _, target_idx)) = drag_commit {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                handle_action(hwnd, SettingsAction::ReorderPageTo(pid, target_idx));
                let _ = InvalidateRect(Some(hwnd), None, false);
            } else if was_slider {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                if slider_kind_opt == Some(SliderKind::UiSoundVolume) {
                    if let Ok(g) = get_bridge().lock() {
                        preview_ui_sound(g.config.ui_sound_profile, g.config.ui_sound_volume);
                    }
                }
                save_and_apply(hwnd);
            } else if let Some(act) = act_opt {
                handle_action(hwnd, act);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Ok(mut g) = get_bridge().lock() {
                g.dragging_settings_scroll = None;
                g.active_slider = None;
                g.dragging_page = None;
            }
            LRESULT(0)
        }
        WM_APP_LOCAL_MODELS_DONE => {
            if let Some(res) = LOCAL_MODELS_MAILBOX
                .get_or_init(|| Mutex::new(None))
                .lock()
                .ok()
                .and_then(|mut slot| slot.take())
            {
                let mut auto_saved = false;
                if let Ok(mut g) = get_bridge().lock() {
                    g.local_models_busy = false;
                    match res {
                        Ok(list) => {
                            let count = list.len();
                            g.local_ai_models = list.clone();
                            if g.config.local_ai_model.trim().is_empty() {
                                if let Some(first) = list.first() {
                                    g.config.local_ai_model = first.clone();
                                    g.local_ai_model_buf = first.clone();
                                    auto_saved = true;
                                }
                            }
                            g.status_msg = format!("Discovered {count} local model(s)");
                        }
                        Err(err) => {
                            g.status_msg = err;
                        }
                    }
                }
                if auto_saved {
                    save_and_apply(hwnd);
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            if let Ok(mut g) = get_bridge().lock() {
                let (cx, cy) = g.cursor_dip;
                let in_dd = g.ai_model_dropdown_open
                    && g.ai_model_dropdown_rect
                        .is_some_and(|dr| cx >= dr.left && cx <= dr.right && cy >= dr.top && cy <= dr.bottom);
                if in_dd {
                    let total = g.config.effective_models().len() as f32 * 30.0;
                    let max_dd = (total - 208.0).max(0.0);
                    g.ai_model_dropdown_scroll = (g.ai_model_dropdown_scroll - delta * 30.0).clamp(0.0, max_dd);
                } else {
                    let max_s = g.max_scroll_y.max(0.0);
                    g.scroll_y = (g.scroll_y - delta * 32.0).clamp(0.0, max_s);
                    g.target_scroll_y = None;
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            handle_key_down(hwnd, vk);
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_CHAR => {
            let code = wparam.0 as u32;
            handle_char_input(code);
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            if let Ok(mut g) = get_bridge().lock() {
                render_settings(&mut g);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => {
            crate::config::flush_debounced_config_save();
            let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_WIN_ANIM);
            let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW);
            SETTINGS_HWND_ATOMIC.store(0, std::sync::atomic::Ordering::Relaxed);
            if let Ok(mut g) = get_bridge().lock() {
                g.settings_hwnd = 0;
                if let Some(r) = g.renderer.take() {
                    clear_brush_pool_for_dc(&r.dc);
                }
            }
            logger::event("Standalone Dark Mode Settings window closed");
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}


mod actions;
mod sections;
mod widgets;

use actions::*;
use sections::*;
use widgets::*;

impl SettingsRenderer {
    pub(super) fn new(hwnd: HWND, w_px: u32, h_px: u32, dpi_scale: f32) -> Result<Self, String> {
        unsafe {
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
            let mut dev = None;
            if D3D11CreateDevice(
                None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels), D3D11_SDK_VERSION, Some(&mut dev), None, None,
            ).is_err() {
                D3D11CreateDevice(
                    None, D3D_DRIVER_TYPE_WARP, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels), D3D11_SDK_VERSION, Some(&mut dev), None, None,
                ).map_err(|e| format!("D3D11CreateDevice: {e}"))?;
            }
            let d3d = dev.ok_or("null d3d device")?;
            let dxgi_dev: IDXGIDevice = d3d.cast().map_err(|e| e.to_string())?;
            let adapter = dxgi_dev.GetAdapter().map_err(|e| e.to_string())?;
            let factory: IDXGIFactory2 = adapter.GetParent().map_err(|e| e.to_string())?;

            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w_px,
                Height: h_px,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: windows::Win32::Graphics::Dxgi::DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_UNSPECIFIED,
                Flags: 0,
            };
            let swap_chain = factory
                .CreateSwapChainForHwnd(&d3d, hwnd, &desc, None, None)
                .map_err(|e| format!("CreateSwapChainForHwnd: {e}"))?;

            let d2d_factory: ID2D1Factory1 = D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            ).map_err(|e| e.to_string())?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_dev).map_err(|e| e.to_string())?;
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).map_err(|e| e.to_string())?;
            let target_bmp = Self::make_target(&dc, &swap_chain, dpi_scale)?;
            dc.SetTarget(&target_bmp);
            dc.SetDpi(96.0 * dpi_scale, 96.0 * dpi_scale);

            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).map_err(|e| e.to_string())?;
            let mk = |fam: &str, wt, sz: f32| -> Result<IDWriteTextFormat, String> {
                let f = w(fam);
                let l = w("en-us");
                let fmt = dwrite.CreateTextFormat(PCWSTR(f.as_ptr()), None, wt, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, sz, PCWSTR(l.as_ptr())).map_err(|e| e.to_string())?;
                if let Ok(el) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                    let _ = fmt.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &el);
                }
                Ok(fmt)
            };

            let round_stroke = {
                let props = D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 2.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                };
                ID2D1Factory::CreateStrokeStyle(&d2d_factory, &props, None).ok()
            };

            let brand_icon = dc
                .cast::<ID2D1RenderTarget>()
                .ok()
                .and_then(|rt| {
                    crate::render::geometry::decode_bitmap_from_bytes(
                        &rt,
                        include_bytes!("../../../docs/media/nens_icon_oled.png"),
                    )
                });

            Ok(Self {
                _d3d: d3d,
                swap_chain,
                d2d_factory,
                _d2d_device: d2d_device,
                dc,
                target_bmp: Some(target_bmp),
                brand_icon,
                dwrite: dwrite.clone(),
                round_stroke,
                f_h1: mk("Segoe UI", DWRITE_FONT_WEIGHT_BOLD, 20.0)?,
                f_h2: mk("Segoe UI", DWRITE_FONT_WEIGHT_BOLD, 16.0)?,
                f_body: mk("Segoe UI", DWRITE_FONT_WEIGHT_REGULAR, 13.0)?,
                f_bold: mk("Segoe UI", DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.5)?,
                f_small: mk("Segoe UI", DWRITE_FONT_WEIGHT_MEDIUM, 11.2)?,
                f_mono: mk("Consolas", DWRITE_FONT_WEIGHT_REGULAR, 11.5)?,
                f_pixel: mk("Consolas", DWRITE_FONT_WEIGHT_BOLD, 12.2)?,
                f_ar_title: {
                    let f = w("Sakkal Majalla");
                    let l = w("ar-eg");
                    dwrite.CreateTextFormat(PCWSTR(f.as_ptr()), None, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 21.0, PCWSTR(l.as_ptr())).map_err(|e| e.to_string())?
                },
                f_ar_body: {
                    let f = w("Sakkal Majalla");
                    let l = w("ar-eg");
                    dwrite.CreateTextFormat(PCWSTR(f.as_ptr()), None, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 17.5, PCWSTR(l.as_ptr())).map_err(|e| e.to_string())?
                },
                w_px,
                h_px,
                dpi_scale,
            })
        }
    }

    pub(super) fn make_target(dc: &ID2D1DeviceContext, sc: &IDXGISwapChain1, scale: f32) -> Result<ID2D1Bitmap1, String> {
        unsafe {
            let surf: IDXGISurface = sc.GetBuffer(0).map_err(|e| e.to_string())?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0 * scale,
                dpiY: 96.0 * scale,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            dc.CreateBitmapFromDxgiSurface(&surf, Some(&props)).map_err(|e| e.to_string())
        }
    }

    pub(super) fn resize(&mut self, w_px: u32, h_px: u32, dpi_scale: f32) {
        if w_px == self.w_px && h_px == self.h_px && (dpi_scale - self.dpi_scale).abs() < 0.01 {
            return;
        }
        unsafe {
            self.dc.SetTarget(None);
            self.target_bmp = None;
            let _ = self.swap_chain.ResizeBuffers(2, w_px, h_px, DXGI_FORMAT_B8G8R8A8_UNORM, Default::default());
            if let Ok(bmp) = Self::make_target(&self.dc, &self.swap_chain, dpi_scale) {
                self.dc.SetTarget(&bmp);
                self.target_bmp = Some(bmp);
                self.dc.SetDpi(96.0 * dpi_scale, 96.0 * dpi_scale);
            }
        }
        self.w_px = w_px;
        self.h_px = h_px;
        self.dpi_scale = dpi_scale;
    }
}

pub(super) fn read_log_tail(max_lines: usize) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(logger::log_file_path()) else {
        return vec!["No log lines captured yet.".to_string()];
    };
    let Ok(len) = f.metadata().map(|m| m.len()) else {
        return vec!["No log lines captured yet.".to_string()];
    };
    const TAIL_BYTES: u64 = 16 * 1024;
    if len > TAIL_BYTES {
        let _ = f.seek(SeekFrom::End(-(TAIL_BYTES as i64)));
    }
    let mut buf = Vec::with_capacity(len.min(TAIL_BYTES) as usize);
    if f.read_to_end(&mut buf).is_err() {
        return vec!["No log lines captured yet.".to_string()];
    }
    let raw = String::from_utf8_lossy(&buf);
    let lines_iter = raw.lines();
    let all: Vec<&str> = if len > TAIL_BYTES {
        // First partial line after mid-file seek may be truncated
        lines_iter.skip(1).collect()
    } else {
        lines_iter.collect()
    };
    let start = all.len().saturating_sub(max_lines);
    all[start..].iter().map(|s| (*s).to_string()).collect()
}

pub(super) fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(super) fn parse_shelf_clean_duration(raw: &str) -> Option<u32> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    let val = if let Some(h) = s.strip_suffix('h') {
        h.trim().parse::<u32>().ok()?.saturating_mul(60)
    } else if let Some(m) = s.strip_suffix('m') {
        m.trim().parse::<u32>().ok()?
    } else {
        s.parse::<u32>().ok()?
    };
    if (1..=10080).contains(&val) {
        Some(val)
    } else {
        None
    }
}
