//! Modern macOS/iOS-inspired Dark Mode Settings Studio window (`MyNotchSettingsWindow`),
//! rendered natively with hardware-accelerated Direct2D + DirectWrite via a DXGI HWND SwapChain.

use std::sync::{Arc, Mutex, OnceLock};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory,
    ID2D1Factory1, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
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
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, IsWindow,
    KillTimer, LoadCursorW, PostMessageW, RegisterClassW, SetForegroundWindow, SetTimer,
    SetWindowPos, ShowWindow, HWND_TOP, IDC_ARROW, IDC_HAND, IDC_IBEAM, SWP_NOMOVE, SWP_NOSIZE,
    SW_RESTORE, SW_SHOWNORMAL, WM_CHAR, WM_CREATE, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETCURSOR, WM_SIZE,
    WM_TIMER, WNDCLASSW, WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::config::{
    self, AccentColorMode, AiQuickActionMode, AppConfig, ExpandedSizePreset,
    FloatingLyricsStyle, FocusSoundKind, HotkeySpec, MascotExpression, MediaBgMode, MediaBgPreset,
    MotionPreset, NotchShapeMode, PageId, RecFormat, RecFps, RecQuality, RecResolution,
    RecTarget as CfgRecTarget, TtsVoicePref, ACCENT_PRESETS, EGYPT_CITY_PRESETS, EYE_TINT_PRESETS,
};
use crate::logger::{self, redact_secret};
use crate::render::geometry::{rgba, sample_desktop_wallpaper_palette};
use crate::render::ui::{
    draw_floating_lyrics_styled, draw_mascot_eyes_expr, draw_media_bg_backdrop_custom,
    draw_text_aligned, fill_rounded, rect, resolve_media_bg_palette, stroke_rounded,
};
use crate::widgets::ui_sounds::{play_ui_sound, UiSoundKind};
use crate::util::clipboard;
use crate::widgets::phone_drop::{
    build_pairing_qr_payload, detect_lan_ip, detect_pc_name, detect_tailscale_ip,
    launch_add_firewall_rule, PhoneConnectionRoute,
};
use crate::win32::fullscreen::MonitorRect;
use crate::win32::window::{
    WM_APP_PHONE_PROBE_REQ, WM_APP_PHONE_RING_REQ, WM_APP_REFRESH_MODELS, WM_APP_TEST_LAB_ACTION,
};

static PHONE_STATUS_SNAPSHOT: OnceLock<Mutex<(PhoneConnectionRoute, Option<u8>, Option<bool>)>> = OnceLock::new();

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
    if let Ok(g) = get_bridge().lock() {
        if g.settings_hwnd != 0 {
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                    Some(HWND(g.settings_hwnd as _)),
                    None,
                    false,
                );
            }
        }
    }
}

pub const WM_APP_SETTINGS_UPDATED: u32 = 0x8000 + 35;
pub const WM_APP_PREVIEW_DAILY_GLANCE: u32 = 0x8000 + 50;
const TIMER_SETTINGS_PREVIEW: usize = 9001;

const LOGICAL_W: f32 = 850.0;
const LOGICAL_H: f32 = 570.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    DisplayAutoHide,
    Appearance,
    Pages,
    MusicLyrics,
    Ai,
    Prayer,
    ShelfClipboard,
    PhoneDrop,
    HudPopups,
    Diagnostics,
    TestLab,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 12] = [
        SettingsSection::General,
        SettingsSection::DisplayAutoHide,
        SettingsSection::Appearance,
        SettingsSection::Pages,
        SettingsSection::MusicLyrics,
        SettingsSection::Ai,
        SettingsSection::Prayer,
        SettingsSection::ShelfClipboard,
        SettingsSection::PhoneDrop,
        SettingsSection::HudPopups,
        SettingsSection::Diagnostics,
        SettingsSection::TestLab,
    ];

    fn title(self) -> &'static str {
        match self {
            SettingsSection::General => "General",
            SettingsSection::DisplayAutoHide => "Display & Auto-Hide",
            SettingsSection::Appearance => "Appearance",
            SettingsSection::Pages => "Pages",
            SettingsSection::MusicLyrics => "Music & Lyrics",
            SettingsSection::Ai => "Ask AI",
            SettingsSection::Prayer => "Prayer Times",
            SettingsSection::ShelfClipboard => "Shelf & Clipboard",
            SettingsSection::PhoneDrop => "Phone Drop",
            SettingsSection::HudPopups => "HUD & Popups",
            SettingsSection::Diagnostics => "Diagnostics",
            SettingsSection::TestLab => "Test Lab",
        }
    }

    fn badge_color(self) -> D2D1_COLOR_F {
        match self {
            SettingsSection::General => rgba(10, 132, 255, 1.0),
            SettingsSection::DisplayAutoHide => rgba(175, 82, 222, 1.0),
            SettingsSection::Appearance => rgba(255, 55, 95, 1.0),
            SettingsSection::Pages => rgba(50, 215, 75, 1.0),
            SettingsSection::MusicLyrics => rgba(255, 69, 58, 1.0),
            SettingsSection::Ai => rgba(94, 92, 230, 1.0),
            SettingsSection::Prayer => rgba(48, 209, 88, 1.0),
            SettingsSection::ShelfClipboard => rgba(255, 159, 10, 1.0),
            SettingsSection::PhoneDrop => rgba(56, 189, 248, 1.0),
            SettingsSection::HudPopups => rgba(100, 210, 255, 1.0),
            SettingsSection::Diagnostics => rgba(142, 142, 147, 1.0),
            SettingsSection::TestLab => rgba(16, 185, 129, 1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditField {
    None,
    SearchSettings,
    ApiKey,
    Lat,
    Lng,
    CustomModel,
    PersonaInstruction,
    ShelfCleanCustom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecordTarget {
    None,
    AiHotkey,
    SnipHotkey,
    OcrHotkey,
    QuickAiHotkey,
    RecorderHotkey,
    DictationHotkey,
    TranslateHotkey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SliderKind {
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
    UiMicroSoundsVolume,
}

#[derive(Debug, Clone)]
enum SettingsAction {
    SelectSection(SettingsSection),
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
    ToggleRecCursor,
    ToggleRecSysAudio,
    ToggleRecMicAudio,
    ToggleRecExcludeNotch,
    ToggleRecCountdown,
    ToggleRecAutoShelf,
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
    ApplyCustomModel,
    SelectPersona(String),
    ToggleWebSearchSetting,
    ToggleAutoFallbackSetting,
    RefreshModels,
    StartRecordHotkey(RecordTarget),
    CycleQuickAiMode,
    ResetHotkeys,
    SelectCityPreset(usize),
    TogglePrayerReminders,
    TogglePrayerChime,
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
    ToggleSystemMonitor,
    ToggleNetworkInMonitor,
    ToggleTelemetryPill,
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
    TogglePhoneAutoSyncClipboard,
    TogglePhoneBatteryAlerts,
    PhonePickReceiveDir,
    PhoneOpenReceiveDir,
    PhoneResetReceiveDir,
    PhoneAddFirewallRule,
    TogglePhoneCloudflareTunnel,
    TogglePhoneStrictLanEncryption,
    TogglePageEnabled(PageId),
    MovePageOrder(usize, i32),
    ResetPageOrder,
    OpenDiagnosticLog,
    RefreshDiagnostics,
    SetShapeMode(NotchShapeMode),
    ToggleAlbumLiquidBg,
    ToggleGooeyLiquidMerge,
    ToggleBeatReactiveGlow,
    ToggleAnimatedTabIcons,
    ToggleMagneticHoverButtons,
    ToggleSmartGreetingOnWake,
    ToggleMascotContextAware,
    ToggleUiMicroSounds,
    TestUiMicroSound,
    ExportBackupJson,
    ImportBackupJson,
    ToggleCheckUpdatesOnStartup,
    CheckUpdatesNow,
    ReplayOnboarding,
    JumpSearchResult(SettingsSection),
    ClearSearch,
    TriggerTestLab(u32),
    SaveAndApply,
    CloseWindow,
}

#[derive(Debug, Clone)]
struct HitBox {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: SettingsAction,
    slider: Option<SliderKind>,
}

impl HitBox {
    fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone)]
pub struct PendingSettingsUpdate {
    pub config: AppConfig,
    pub api_key: String,
}

struct SettingsRenderer {
    _d3d: ID3D11Device,
    swap_chain: IDXGISwapChain1,
    d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    dc: ID2D1DeviceContext,
    target_bmp: Option<ID2D1Bitmap1>,
    dwrite: IDWriteFactory,
    round_stroke: Option<ID2D1StrokeStyle>,
    f_h1: IDWriteTextFormat,
    f_h2: IDWriteTextFormat,
    f_body: IDWriteTextFormat,
    f_bold: IDWriteTextFormat,
    f_small: IDWriteTextFormat,
    f_mono: IDWriteTextFormat,
    f_pixel: IDWriteTextFormat,
    w_px: u32,
    h_px: u32,
    dpi_scale: f32,
}

struct SettingsBridge {
    notch_hwnd: usize,
    settings_hwnd: usize,
    config: AppConfig,
    api_key: String,
    lat_buf: String,
    lng_buf: String,
    custom_model_buf: String,
    persona_inst_buf: String,
    shelf_clean_buf: String,
    search_query: String,
    show_key: bool,
    models_busy: bool,
    monitors: Vec<MonitorRect>,
    section: SettingsSection,
    focused: EditField,
    recording: RecordTarget,
    active_slider: Option<(SliderKind, f32, f32)>,
    cursor_dip: (f32, f32),
    scroll_y: f32,
    max_scroll_y: f32,
    status_msg: String,
    log_tail_lines: Vec<String>,
    hit_boxes: Vec<HitBox>,
    renderer: Option<SettingsRenderer>,
    pending_update: Option<PendingSettingsUpdate>,
    anim_start_ms: u64,
}

static BRIDGE: OnceLock<Arc<Mutex<SettingsBridge>>> = OnceLock::new();
static CLASS_REGISTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static SETTINGS_WALLPAPER_PALETTE: OnceLock<Mutex<Option<[(u8, u8, u8); 4]>>> = OnceLock::new();
static SETTINGS_WALLPAPER_SPAWNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn get_or_spawn_settings_wallpaper_palette() -> Option<[(u8, u8, u8); 4]> {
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

fn get_bridge() -> &'static Arc<Mutex<SettingsBridge>> {
    BRIDGE.get_or_init(|| {
        Arc::new(Mutex::new(SettingsBridge {
            notch_hwnd: 0,
            settings_hwnd: 0,
            config: AppConfig::default(),
            api_key: String::new(),
            lat_buf: "30.0444".to_string(),
            lng_buf: "31.2357".to_string(),
            custom_model_buf: AppConfig::default().ai_model,
            persona_inst_buf: String::new(),
            shelf_clean_buf: "120m".to_string(),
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
            renderer: None,
            pending_update: None,
            anim_start_ms: crate::app::get_tick_ms(),
        }))
    })
}

fn sync_preview_timer(hwnd: HWND, sec: SettingsSection) {
    unsafe {
        if matches!(
            sec,
            SettingsSection::Appearance
                | SettingsSection::MusicLyrics
                | SettingsSection::DisplayAutoHide
                | SettingsSection::HudPopups
        ) {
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
    let raw = get_bridge().lock().ok()?.settings_hwnd;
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

pub fn open_or_focus(
    notch_hwnd: HWND,
    cfg: &AppConfig,
    api_key: &str,
    monitors: &[MonitorRect],
    section: SettingsSection,
) {
    {
        if let Ok(mut g) = get_bridge().lock() {
            g.notch_hwnd = notch_hwnd.0 as usize;
            g.config = cfg.clone();
            g.api_key = api_key.to_string();
            g.lat_buf = format!("{:.4}", cfg.prayer.latitude);
            g.lng_buf = format!("{:.4}", cfg.prayer.longitude);
            g.custom_model_buf = cfg.ai_model.clone();
            g.persona_inst_buf = cfg
                .ai_personas
                .iter()
                .find(|p| p.id == cfg.ai_active_persona)
                .map(|p| p.instruction.clone())
                .unwrap_or_default();
            g.shelf_clean_buf = if cfg.shelf_auto_clean_mins == 0 {
                "120m".to_string()
            } else {
                format!("{}m", cfg.shelf_auto_clean_mins)
            };
            g.monitors = monitors.to_vec();
            g.section = section;
            g.focused = EditField::None;
            g.recording = RecordTarget::None;
            g.scroll_y = 0.0;
            g.status_msg = format!("Config: {}", config::config_file_path().display());
            if section == SettingsSection::Diagnostics {
                g.log_tail_lines = read_log_tail(10);
            }
        }
    }

    if let Some(existing) = active_settings_hwnd() {
        logger::event("Bringing Dark Mode Settings window to foreground");
        sync_preview_timer(existing, section);
        unsafe {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = ShowWindow(existing, SW_SHOWNORMAL);
            let _ = SetWindowPos(existing, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetForegroundWindow(existing);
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
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
        }

        let mon = monitors.get(cfg.monitor_index).or_else(|| monitors.first()).cloned();
        let dpi = GetDpiForWindow(notch_hwnd);
        let scale = if dpi > 0 { (dpi as f32 / 96.0).clamp(1.0, 2.5) } else { 1.0 };
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE;
        let mut adj = RECT {
            left: 0,
            top: 0,
            right: (LOGICAL_W * scale).round() as i32,
            bottom: (LOGICAL_H * scale).round() as i32,
        };
        let _ = AdjustWindowRectEx(&mut adj, style, false, Default::default());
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
            Default::default(),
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
                if let Ok(mut g) = get_bridge().lock() {
                    g.settings_hwnd = hwnd.0 as usize;
                }
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(hwnd);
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
        WM_TIMER => {
            if wparam.0 == TIMER_SETTINGS_PREVIEW {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_SIZE | WM_DPICHANGED => {
            let dpi = GetDpiForWindow(hwnd);
            let sc = if dpi > 0 { (dpi as f32 / 96.0).clamp(1.0, 2.5) } else { 1.0 };
            let mut cr = RECT::default();
            let _ = GetClientRect(hwnd, &mut cr);
            let cw = (cr.right - cr.left).max(16) as u32;
            let ch = (cr.bottom - cr.top).max(16) as u32;
            if let Ok(mut g) = get_bridge().lock() {
                if let Some(r) = &mut g.renderer {
                    r.resize(cw, ch, sc);
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let slider_drag = get_bridge().lock().ok().and_then(|mut g| {
                let sc = g.renderer.as_ref().map(|r| r.dpi_scale).unwrap_or(1.0);
                let x = x_px / sc;
                let y = y_px / sc;
                g.cursor_dip = (x, y);
                if let Some((kind, sx, sw)) = g.active_slider {
                    let ratio = ((x - sx) / sw.max(1.0)).clamp(0.0, 1.0);
                    return Some((kind, ratio));
                }
                None
            });
            if let Some((kind, ratio)) = slider_drag {
                handle_action(hwnd, SettingsAction::SetSliderRatio(kind, ratio));
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let slider_hit = get_bridge().lock().ok().and_then(|mut g| {
                let sc = g.renderer.as_ref().map(|r| r.dpi_scale).unwrap_or(1.0);
                let x = x_px / sc;
                let y = y_px / sc;
                g.cursor_dip = (x, y);
                if let Some(hb) = g.hit_boxes.iter().rev().find(|hb| hb.contains(x, y)).cloned() {
                    if let Some(kind) = hb.slider {
                        g.active_slider = Some((kind, hb.x, hb.w));
                        let ratio = ((x - hb.x) / hb.w.max(1.0)).clamp(0.0, 1.0);
                        return Some((kind, ratio));
                    }
                }
                None
            });
            if let Some((kind, ratio)) = slider_hit {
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
            let (was_slider, act_opt) = get_bridge()
                .lock()
                .ok()
                .map(|mut g| {
                    let was = g.active_slider.take().is_some();
                    let sc = g.renderer.as_ref().map(|r| r.dpi_scale).unwrap_or(1.0);
                    let x = x_px / sc;
                    let y = y_px / sc;
                    g.cursor_dip = (x, y);
                    let hit = g
                        .hit_boxes
                        .iter()
                        .rev()
                        .find(|hb| hb.contains(x, y))
                        .map(|hb| hb.action.clone());
                    (was, hit)
                })
                .unwrap_or((false, None));
            if was_slider {
                save_and_apply(hwnd);
            } else if let Some(act) = act_opt {
                handle_action(hwnd, act);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            if let Ok(mut g) = get_bridge().lock() {
                let max_s = g.max_scroll_y.max(0.0);
                g.scroll_y = (g.scroll_y - delta * 32.0).clamp(0.0, max_s);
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
            let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW);
            if let Ok(mut g) = get_bridge().lock() {
                g.settings_hwnd = 0;
                g.renderer = None;
            }
            logger::event("Standalone Dark Mode Settings window closed");
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn handle_key_down(hwnd: HWND, vk: u32) {
    let mut rec_target = RecordTarget::None;
    if let Ok(g) = get_bridge().lock() {
        rec_target = g.recording;
    }

    if rec_target != RecordTarget::None {
        if vk == 0x1B {
            if let Ok(mut g) = get_bridge().lock() {
                g.recording = RecordTarget::None;
                g.status_msg = "Shortcut recording cancelled".into();
            }
            return;
        }
        if matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C) {
            return;
        }
        let mut mods = 0u32;
        unsafe {
            if (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 { mods |= 0x0002; }
            if (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 { mods |= 0x0001; }
            if (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 { mods |= 0x0004; }
            if ((GetAsyncKeyState(VK_LWIN.0 as i32) as u16) | (GetAsyncKeyState(VK_RWIN.0 as i32) as u16)) & 0x8000 != 0 {
                mods |= 0x0008;
            }
        }
        if mods == 0 {
            if let Ok(mut g) = get_bridge().lock() {
                g.status_msg = "Hold at least one modifier (Ctrl / Alt / Shift / Win)".into();
            }
            return;
        }
        let spec = HotkeySpec { modifiers: mods, vk };
        if let Ok(mut g) = get_bridge().lock() {
            match rec_target {
                RecordTarget::AiHotkey => g.config.ai_hotkey = spec,
                RecordTarget::SnipHotkey => g.config.snip_hotkey = spec,
                RecordTarget::OcrHotkey => g.config.ocr_hotkey = spec,
                RecordTarget::QuickAiHotkey => g.config.ai_quick_action_hotkey = spec,
                RecordTarget::RecorderHotkey => g.config.recorder_hotkey = spec,
                RecordTarget::DictationHotkey => g.config.dictation_hotkey = spec,
                RecordTarget::TranslateHotkey => g.config.translate_hotkey = spec,
                RecordTarget::None => {}
            }
            g.recording = RecordTarget::None;
            g.status_msg = format!("Captured shortcut: {} (click Save & Apply)", spec.display_string());
        }
        return;
    }

    let ctrl_down = unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
    if ctrl_down && vk == b'V' as u32 {
        if let Some(txt) = clipboard::read_text(hwnd) {
            if let Ok(mut g) = get_bridge().lock() {
                match g.focused {
                    EditField::ApiKey => g.api_key = txt.trim().to_string(),
                    EditField::Lat => g.lat_buf = txt.trim().to_string(),
                    EditField::Lng => g.lng_buf = txt.trim().to_string(),
                    EditField::CustomModel => {
                        g.custom_model_buf = txt.trim().trim_start_matches("models/").to_string();
                    }
                    EditField::PersonaInstruction => {
                        let clean = txt.trim().chars().take(600).collect::<String>();
                        g.persona_inst_buf.push_str(&clean);
                    }
                    EditField::ShelfCleanCustom => {
                        g.shelf_clean_buf = txt.trim().chars().take(12).collect();
                    }
                    EditField::SearchSettings => {
                        let clean = txt.trim().chars().take(48).collect::<String>();
                        g.search_query.push_str(&clean);
                    }
                    EditField::None => {}
                }
            }
        }
        return;
    }

    if vk == 0x08 {
        if let Ok(mut g) = get_bridge().lock() {
            match g.focused {
                EditField::SearchSettings => { g.search_query.pop(); }
                EditField::ApiKey => { g.api_key.pop(); }
                EditField::Lat => { g.lat_buf.pop(); }
                EditField::Lng => { g.lng_buf.pop(); }
                EditField::CustomModel => { g.custom_model_buf.pop(); }
                EditField::PersonaInstruction => { g.persona_inst_buf.pop(); }
                EditField::ShelfCleanCustom => { g.shelf_clean_buf.pop(); }
                EditField::None => {}
            }
        }
    } else if vk == 0x0D {
        let jump_sec = get_bridge().lock().ok().and_then(|mut g| {
            if g.focused == EditField::SearchSettings && !g.search_query.trim().is_empty() {
                let sec = search_settings_matches(&g.search_query).first().map(|m| m.2);
                if sec.is_some() {
                    g.search_query.clear();
                    g.focused = EditField::None;
                }
                sec
            } else {
                None
            }
        });
        if let Some(sec) = jump_sec {
            handle_action(hwnd, SettingsAction::SelectSection(sec));
        } else {
            save_and_apply(hwnd);
        }
    } else if vk == 0x1B {
        let cleared_search = get_bridge()
            .lock()
            .ok()
            .map(|mut g| {
                if g.focused == EditField::SearchSettings || !g.search_query.is_empty() {
                    g.search_query.clear();
                    g.focused = EditField::None;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if !cleared_search {
            unsafe { let _ = DestroyWindow(hwnd); }
        }
    }
}

fn handle_char_input(code: u32) {
    let Some(ch) = char::from_u32(code) else { return };
    if ch.is_control() {
        return;
    }
    if let Ok(mut g) = get_bridge().lock() {
        if g.recording != RecordTarget::None {
            return;
        }
        match g.focused {
            EditField::ApiKey => {
                if g.api_key.len() < 256 {
                    g.api_key.push(ch);
                }
            }
            EditField::Lat => {
                if g.lat_buf.len() < 16 && (ch.is_ascii_digit() || ch == '.' || ch == '-') {
                    g.lat_buf.push(ch);
                }
            }
            EditField::Lng => {
                if g.lng_buf.len() < 16 && (ch.is_ascii_digit() || ch == '.' || ch == '-') {
                    g.lng_buf.push(ch);
                }
            }
            EditField::CustomModel => {
                if g.custom_model_buf.len() < 96 && !ch.is_whitespace() {
                    g.custom_model_buf.push(ch);
                }
            }
            EditField::PersonaInstruction => {
                if g.persona_inst_buf.chars().count() < 600 {
                    g.persona_inst_buf.push(ch);
                }
            }
            EditField::ShelfCleanCustom => {
                if g.shelf_clean_buf.len() < 12 && (ch.is_ascii_digit() || matches!(ch, 'm' | 'M' | 'h' | 'H')) {
                    g.shelf_clean_buf.push(ch);
                }
            }
            EditField::SearchSettings => {
                if g.search_query.chars().count() < 48 {
                    g.search_query.push(ch);
                }
            }
            EditField::None => {}
        }
    }
}

fn handle_action(hwnd: HWND, act: SettingsAction) {
    let mut should_save_immediate = false;
    {
        let Ok(mut g) = get_bridge().lock() else { return };
        if !matches!(act, SettingsAction::FocusField(_)) {
            g.focused = EditField::None;
        }
        if !matches!(act, SettingsAction::StartRecordHotkey(_)) {
            g.recording = RecordTarget::None;
        }
        match act {
            SettingsAction::SelectSection(s) => {
                g.section = s;
                g.scroll_y = 0.0;
                if s == SettingsSection::Diagnostics {
                    g.log_tail_lines = read_log_tail(10);
                }
                drop(g);
                sync_preview_timer(hwnd, s);
                return;
            }
            SettingsAction::ToggleStartup => {
                let target = !g.config.launch_at_startup;
                match config::set_startup_enabled(target) {
                    Ok(()) => {
                        g.config.launch_at_startup = target;
                        should_save_immediate = true;
                    }
                    Err(e) => g.status_msg = format!("Startup error: {e}"),
                }
            }
            SettingsAction::SelectDisplay(idx) => {
                g.config.monitor_index = idx;
                should_save_immediate = true;
            }
            SettingsAction::ToggleFollowMonitor => {
                g.config.follow_active_monitor = !g.config.follow_active_monitor;
                should_save_immediate = true;
            }
            SettingsAction::ToggleMonitorDroplet => {
                g.config.monitor_droplet_transition = !g.config.monitor_droplet_transition;
                should_save_immediate = true;
            }
            SettingsAction::SetExpandedSizePreset(p) => {
                g.config.expanded_size_preset = p;
                g.config.expanded_width_override = 0.0;
                g.config.expanded_height_override = 0.0;
                should_save_immediate = true;
            }
            SettingsAction::SetScalePreset(opt) => {
                match opt {
                    None => g.config.scale_auto = true,
                    Some(val) => {
                        g.config.scale_auto = false;
                        g.config.notch_scale = val;
                    }
                }
                should_save_immediate = true;
            }
            SettingsAction::AdjustHoverOpenDelay(delta) => {
                let next = (g.config.hover_open_delay_ms as i32 + delta).clamp(0, 800) as u32;
                g.config.hover_open_delay_ms = next;
                should_save_immediate = true;
            }
            SettingsAction::AdjustHiddenTriggerWidth(delta) => {
                g.config.hidden_trigger_width_px = (g.config.hidden_trigger_width_px + delta).clamp(36.0, 180.0);
                should_save_immediate = true;
            }
            SettingsAction::AdjustHiddenTriggerHeight(delta) => {
                g.config.hidden_trigger_height_px = (g.config.hidden_trigger_height_px + delta).clamp(3.0, 10.0);
                should_save_immediate = true;
            }
            SettingsAction::AdjustCollapseDelay(delta) => {
                g.config.collapse_delay_secs = (g.config.collapse_delay_secs + delta).clamp(0.5, 20.0);
                should_save_immediate = true;
            }
            SettingsAction::AdjustHideDelay(delta) => {
                g.config.hide_delay_secs = (g.config.hide_delay_secs + delta).clamp(0.5, 30.0);
                should_save_immediate = true;
            }
            SettingsAction::AdjustOutsideClickHideDelay(delta) => {
                g.config.outside_click_hide_delay_secs =
                    (g.config.outside_click_hide_delay_secs + delta).clamp(0.5, 20.0);
                should_save_immediate = true;
            }
            SettingsAction::SetMotionPreset(mp) => {
                g.config.motion_preset = mp;
                should_save_immediate = true;
            }
            SettingsAction::ToggleTopEdgeHint => {
                g.config.top_edge_hint = !g.config.top_edge_hint;
                should_save_immediate = true;
            }
            SettingsAction::ToggleHideFullscreen => {
                g.config.hide_in_fullscreen = !g.config.hide_in_fullscreen;
                should_save_immediate = true;
            }
            SettingsAction::ToggleRememberLastTab => {
                g.config.remember_last_tab = !g.config.remember_last_tab;
                should_save_immediate = true;
            }
            SettingsAction::ToggleTrackChangeToast => {
                g.config.track_change_toast_enabled = !g.config.track_change_toast_enabled;
                should_save_immediate = true;
            }
            SettingsAction::AdjustTrackChangeSecs(delta) => {
                g.config.track_change_toast_secs = (g.config.track_change_toast_secs + delta).clamp(1.5, 8.0);
                should_save_immediate = true;
            }
            SettingsAction::SetTtsVoicePref(vp) => {
                g.config.tts_voice_pref = vp;
                should_save_immediate = true;
            }
            SettingsAction::ToggleDailyGlance => {
                g.config.daily_glance_enabled = !g.config.daily_glance_enabled;
                should_save_immediate = true;
            }
            SettingsAction::PreviewDailyGlance => {
                let notch = HWND(g.notch_hwnd as _);
                g.status_msg = "Triggered Daily Glance welcome pill!".into();
                if !notch.is_invalid() {
                    unsafe {
                        let _ = PostMessageW(Some(notch), WM_APP_PREVIEW_DAILY_GLANCE, WPARAM(0), LPARAM(0));
                    }
                }
                return;
            }
            SettingsAction::CycleRecTarget => {
                let i = CfgRecTarget::ALL.iter().position(|x| *x == g.config.recorder.target).unwrap_or(0);
                g.config.recorder.target = CfgRecTarget::ALL[(i + 1) % CfgRecTarget::ALL.len()];
                should_save_immediate = true;
            }
            SettingsAction::CycleRecResolution => {
                let i = RecResolution::ALL.iter().position(|x| *x == g.config.recorder.resolution).unwrap_or(0);
                g.config.recorder.resolution = RecResolution::ALL[(i + 1) % RecResolution::ALL.len()];
                should_save_immediate = true;
            }
            SettingsAction::CycleRecFps => {
                let i = RecFps::ALL.iter().position(|x| *x == g.config.recorder.fps).unwrap_or(0);
                g.config.recorder.fps = RecFps::ALL[(i + 1) % RecFps::ALL.len()];
                should_save_immediate = true;
            }
            SettingsAction::CycleRecFormat => {
                let i = RecFormat::ALL.iter().position(|x| *x == g.config.recorder.format).unwrap_or(0);
                g.config.recorder.format = RecFormat::ALL[(i + 1) % RecFormat::ALL.len()];
                should_save_immediate = true;
            }
            SettingsAction::CycleRecQuality => {
                let i = RecQuality::ALL.iter().position(|x| *x == g.config.recorder.quality).unwrap_or(0);
                g.config.recorder.quality = RecQuality::ALL[(i + 1) % RecQuality::ALL.len()];
                should_save_immediate = true;
            }
            SettingsAction::ToggleRecCursor => {
                g.config.recorder.show_cursor = !g.config.recorder.show_cursor;
                should_save_immediate = true;
            }
            SettingsAction::ToggleRecSysAudio => {
                g.config.recorder.record_system_audio = !g.config.recorder.record_system_audio;
                should_save_immediate = true;
            }
            SettingsAction::ToggleRecMicAudio => {
                g.config.recorder.record_mic_audio = !g.config.recorder.record_mic_audio;
                should_save_immediate = true;
            }
            SettingsAction::ToggleRecExcludeNotch => {
                g.config.recorder.exclude_notch = !g.config.recorder.exclude_notch;
                should_save_immediate = true;
            }
            SettingsAction::ToggleRecCountdown => {
                g.config.recorder.countdown_enabled = !g.config.recorder.countdown_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleRecAutoShelf => {
                g.config.recorder.auto_add_shelf = !g.config.recorder.auto_add_shelf;
                should_save_immediate = true;
            }
            SettingsAction::SetSliderRatio(kind, ratio) => {
                let r = ratio.clamp(0.0, 1.0);
                match kind {
                    SliderKind::SpecularRim => {
                        g.config.specular_rim_intensity = r * 2.0;
                    }
                    SliderKind::AmbientGlow => {
                        g.config.ambient_glow_strength = r * 1.50;
                    }
                    SliderKind::CornerRoundness => {
                        g.config.corner_roundness = 0.65 + r * (1.35 - 0.65);
                    }
                    SliderKind::WidthScale => {
                        g.config.notch_width_scale = 0.85 + r * (1.25 - 0.85);
                    }
                    SliderKind::FontScale => {
                        g.config.font_scale = 0.85 + r * (1.25 - 0.85);
                    }
                    SliderKind::ExpandedWidthOverride => {
                        g.config.expanded_width_override = if r < 0.03 {
                            0.0
                        } else {
                            (440.0 + r * (880.0 - 440.0)).round()
                        };
                    }
                    SliderKind::ExpandedHeightOverride => {
                        g.config.expanded_height_override = if r < 0.03 {
                            0.0
                        } else {
                            (220.0 + r * (460.0 - 220.0)).round()
                        };
                    }
                    SliderKind::TopOffsetPx => {
                        g.config.top_offset_px = (r * 24.0).round();
                    }
                    SliderKind::TopEdgeHintOpacity => {
                        g.config.top_edge_hint_opacity = 0.05 + r * 0.95;
                    }
                    SliderKind::MascotEyeSize => {
                        g.config.mascot_eye_size = 0.60 + r * (1.60 - 0.60);
                    }
                    SliderKind::SpringSpeedScale => {
                        g.config.spring_speed_scale = 0.50 + r * (2.00 - 0.50);
                    }
                    SliderKind::MagneticPullStrength => {
                        g.config.magnetic_edge_pull_strength = r * 2.50;
                    }
                    SliderKind::SnapBreakDistance => {
                        g.config.snap_break_distance_px = (10.0 + r * (100.0 - 10.0)).round();
                    }
                    SliderKind::DropletRippleIntensity => {
                        g.config.droplet_ripple_intensity = r * 2.00;
                    }
                    SliderKind::VisualizerSensitivity => {
                        g.config.visualizer_sensitivity = 0.30 + r * (2.50 - 0.30);
                    }
                    SliderKind::LyricsFontScale => {
                        g.config.lyrics_font_scale = 0.75 + r * (1.50 - 0.75);
                    }
                    SliderKind::FloatLyricsMaxW => {
                        g.config.float_lyrics_max_width = (320.0 + r * (720.0 - 320.0)).round();
                    }
                    SliderKind::AlbumLiquidBgIntensity => {
                        g.config.album_liquid_bg_intensity = r * 1.50;
                    }
                    SliderKind::MediaBgCustomR => {
                        g.config.media_bg_custom_rgb[0] = (r * 255.0).round() as u8;
                        g.config.media_bg_mode = MediaBgMode::CustomColor;
                    }
                    SliderKind::MediaBgCustomG => {
                        g.config.media_bg_custom_rgb[1] = (r * 255.0).round() as u8;
                        g.config.media_bg_mode = MediaBgMode::CustomColor;
                    }
                    SliderKind::MediaBgCustomB => {
                        g.config.media_bg_custom_rgb[2] = (r * 255.0).round() as u8;
                        g.config.media_bg_mode = MediaBgMode::CustomColor;
                    }
                    SliderKind::UiMicroSoundsVolume => {
                        g.config.ui_micro_sounds_volume = r;
                    }
                }
                should_save_immediate = g.active_slider.is_none();
            }
            SettingsAction::SetAccentAuto => {
                g.config.accent_override = AccentColorMode::AutoAlbumArt;
                should_save_immediate = true;
            }
            SettingsAction::SetAccentCustom(rgb) => {
                g.config.accent_override = AccentColorMode::Custom(rgb);
                should_save_immediate = true;
            }
            SettingsAction::SetMediaBgMode(mode) => {
                g.config.media_bg_mode = mode;
                should_save_immediate = true;
            }
            SettingsAction::SetMediaBgCustomRgb(rgb) => {
                g.config.media_bg_custom_rgb = rgb;
                g.config.media_bg_mode = MediaBgMode::CustomColor;
                should_save_immediate = true;
            }
            SettingsAction::ToggleMascotPeek => {
                g.config.mascot_peek_enabled = !g.config.mascot_peek_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleMascotSingleExprPerPeek => {
                g.config.mascot_single_expr_per_peek = !g.config.mascot_single_expr_per_peek;
                should_save_immediate = true;
            }
            SettingsAction::AdjustPeekInterval(delta) => {
                g.config.mascot_peek_interval_secs =
                    (g.config.mascot_peek_interval_secs + delta).clamp(5.0, 300.0);
                should_save_immediate = true;
            }
            SettingsAction::AdjustPeekDuration(delta) => {
                g.config.mascot_peek_duration_secs =
                    (g.config.mascot_peek_duration_secs + delta).clamp(1.0, 15.0);
                should_save_immediate = true;
            }
            SettingsAction::ToggleMascotExpression(idx) => {
                if idx < 12 {
                    let next_val = !g.config.mascot_expr_enabled[idx];
                    if !next_val && g.config.mascot_expr_enabled.iter().filter(|&&v| v).count() <= 1 {
                        g.status_msg = "Keep at least 1 mascot expression enabled".into();
                        return;
                    }
                    g.config.mascot_expr_enabled[idx] = next_val;
                    should_save_immediate = true;
                }
            }
            SettingsAction::SetFloatingLyricsStyle(st) => {
                g.config.floating_lyrics_style = st;
                should_save_immediate = true;
            }
            SettingsAction::ToggleMascotCursorTracking => {
                g.config.mascot_cursor_tracking = !g.config.mascot_cursor_tracking;
                should_save_immediate = true;
            }
            SettingsAction::SetMascotEyeTint(rgb) => {
                g.config.mascot_eye_tint = rgb;
                should_save_immediate = true;
            }
            SettingsAction::ToggleVisualizerEnabled => {
                g.config.visualizer_enabled = !g.config.visualizer_enabled;
                should_save_immediate = true;
            }
            SettingsAction::SetFocusPreset(fp) => {
                g.config.focus_sound_preset = fp;
                g.config.focus_custom_audio_enabled = false;
                should_save_immediate = true;
            }
            SettingsAction::PickFocusAudioFile => {
                drop(g);
                if let Some(path) = crate::win32::hooks::pick_audio_file(hwnd) {
                    if let Ok(mut g2) = get_bridge().lock() {
                        g2.config.focus_custom_audio_path = path.to_string_lossy().into_owned();
                        g2.config.focus_custom_audio_enabled = true;
                        g2.status_msg = "Selected custom focus audio file".into();
                    }
                    save_and_apply(hwnd);
                }
                return;
            }
            SettingsAction::ToggleFocusCustomAudio => {
                if !g.config.focus_custom_audio_path.trim().is_empty() {
                    g.config.focus_custom_audio_enabled = !g.config.focus_custom_audio_enabled;
                    should_save_immediate = true;
                }
            }
            SettingsAction::ClearFocusAudioFile => {
                g.config.focus_custom_audio_path.clear();
                g.config.focus_custom_audio_enabled = false;
                should_save_immediate = true;
            }
            SettingsAction::ToggleLyricsDefault => {
                g.config.lyrics_mode = !g.config.lyrics_mode;
                should_save_immediate = true;
            }
            SettingsAction::FocusField(f) => {
                g.focused = f;
                return;
            }
            SettingsAction::ToggleShowKey => {
                g.show_key = !g.show_key;
                return;
            }
            SettingsAction::PasteApiKey => {
                if let Some(txt) = clipboard::read_text(hwnd) {
                    g.api_key = txt.trim().to_string();
                    g.status_msg = "Pasted key from clipboard — click Save & Apply".into();
                } else {
                    g.status_msg = "Clipboard has no text".into();
                }
                return;
            }
            SettingsAction::ClearApiKey => {
                g.api_key.clear();
                should_save_immediate = true;
            }
            SettingsAction::SetModelName(name) => {
                crate::widgets::gemini::invalidate_model_cooldown(&name);
                g.custom_model_buf = name.clone();
                g.config.ai_model = name;
                should_save_immediate = true;
            }
            SettingsAction::ApplyCustomModel => {
                let cleaned = g.custom_model_buf.trim().trim_start_matches("models/").to_string();
                if !cleaned.is_empty() {
                    crate::widgets::gemini::invalidate_model_cooldown(&cleaned);
                    g.custom_model_buf = cleaned.clone();
                    g.config.ai_model = cleaned;
                    if !g.config.cached_ai_models.iter().any(|m| m == &g.config.ai_model) {
                        let m_ins = g.config.ai_model.clone();
                        g.config.cached_ai_models.insert(0, m_ins);
                    }
                    should_save_immediate = true;
                }
            }
            SettingsAction::SelectPersona(pid) => {
                // Save current persona instruction edits before switching
                let cur_id = g.config.ai_active_persona.clone();
                let cur_inst = g.persona_inst_buf.clone();
                if let Some(cur) = g.config.ai_personas.iter_mut().find(|p| p.id == cur_id) {
                    cur.instruction = cur_inst;
                }
                g.config.ai_active_persona = pid.clone();
                g.persona_inst_buf = g
                    .config
                    .ai_personas
                    .iter()
                    .find(|p| p.id == pid)
                    .map(|p| p.instruction.clone())
                    .unwrap_or_default();
                should_save_immediate = true;
            }
            SettingsAction::ToggleWebSearchSetting => {
                g.config.ai_web_search = !g.config.ai_web_search;
                should_save_immediate = true;
            }
            SettingsAction::ToggleAutoFallbackSetting => {
                g.config.ai_auto_fallback = !g.config.ai_auto_fallback;
                should_save_immediate = true;
            }
            SettingsAction::RefreshModels => {
                g.models_busy = true;
                g.status_msg = "Querying live Gemini models...".into();
                let notch_raw = g.notch_hwnd;
                drop(g);
                save_and_apply(hwnd);
                let notch = HWND(notch_raw as _);
                if !notch.is_invalid() {
                    unsafe {
                        let _ = PostMessageW(Some(notch), WM_APP_REFRESH_MODELS, WPARAM(0), LPARAM(0));
                    }
                }
                return;
            }
            SettingsAction::StartRecordHotkey(t) => {
                g.recording = t;
                g.status_msg = "Press your desired key combo now (Esc to cancel)".into();
                return;
            }
            SettingsAction::CycleQuickAiMode => {
                let idx = AiQuickActionMode::ALL
                    .iter()
                    .position(|m| *m == g.config.ai_quick_action_mode)
                    .unwrap_or(0);
                g.config.ai_quick_action_mode =
                    AiQuickActionMode::ALL[(idx + 1) % AiQuickActionMode::ALL.len()];
                should_save_immediate = true;
            }
            SettingsAction::ResetHotkeys => {
                g.config.ai_hotkey = HotkeySpec::default();
                g.config.snip_hotkey = AppConfig::default().snip_hotkey;
                g.config.ocr_hotkey = config::default_ocr_hotkey();
                g.config.ai_quick_action_hotkey = config::default_quick_ai_hotkey();
                g.config.recorder_hotkey = config::default_recorder_hotkey();
                g.config.dictation_hotkey = config::default_dictation_hotkey();
                g.config.translate_hotkey = config::default_translate_hotkey();
                should_save_immediate = true;
            }
            SettingsAction::SelectCityPreset(idx) => {
                if let Some(p) = EGYPT_CITY_PRESETS.get(idx) {
                    g.config.prayer.city = p.name.to_string();
                    g.config.prayer.latitude = p.latitude;
                    g.config.prayer.longitude = p.longitude;
                    g.lat_buf = format!("{:.4}", p.latitude);
                    g.lng_buf = format!("{:.4}", p.longitude);
                    should_save_immediate = true;
                }
            }
            SettingsAction::TogglePrayerReminders => {
                g.config.prayer.reminders_enabled = !g.config.prayer.reminders_enabled;
                should_save_immediate = true;
            }
            SettingsAction::TogglePrayerChime => {
                g.config.prayer.chime_enabled = !g.config.prayer.chime_enabled;
                should_save_immediate = true;
            }
            SettingsAction::TogglePrayerIdlePill => {
                g.config.show_prayer_in_idle_pill = !g.config.show_prayer_in_idle_pill;
                g.config.prayer.show_countdown_in_pill = g.config.show_prayer_in_idle_pill;
                should_save_immediate = true;
            }
            SettingsAction::ToggleClipboardHistory => {
                g.config.clipboard_history_enabled = !g.config.clipboard_history_enabled;
                should_save_immediate = true;
            }
            SettingsAction::SetShelfAutoCleanMins(mins) => {
                g.config.shelf_auto_clean_mins = mins.min(10080);
                if mins > 0 {
                    g.shelf_clean_buf = format!("{mins}m");
                }
                g.status_msg = if mins == 0 {
                    "Shelf Auto-Clean disabled".into()
                } else {
                    format!("Shelf Auto-Clean set to {mins}m (pinned items preserved)")
                };
                should_save_immediate = true;
            }
            SettingsAction::ApplyShelfCleanCustom => {
                if let Some(mins) = parse_shelf_clean_duration(&g.shelf_clean_buf) {
                    g.config.shelf_auto_clean_mins = mins;
                    g.shelf_clean_buf = format!("{mins}m");
                    g.status_msg = format!("Custom Shelf Auto-Clean set to {mins}m (pinned preserved)");
                    should_save_immediate = true;
                } else {
                    g.status_msg = "Enter minutes or hours (e.g. 45m, 2h, 90)".into();
                    return;
                }
            }
            SettingsAction::ToggleHudVolume => {
                g.config.hud.volume = !g.config.hud.volume;
                should_save_immediate = true;
            }
            SettingsAction::ToggleHudBattery => {
                g.config.hud.battery = !g.config.hud.battery;
                should_save_immediate = true;
            }
            SettingsAction::ToggleHudBrightness => {
                g.config.hud.brightness = !g.config.hud.brightness;
                should_save_immediate = true;
            }
            SettingsAction::ToggleHudKeyboard => {
                g.config.hud.keyboard_layout = !g.config.hud.keyboard_layout;
                should_save_immediate = true;
            }
            SettingsAction::ToggleHudCaps => {
                g.config.hud.caps_lock = !g.config.hud.caps_lock;
                should_save_immediate = true;
            }
            SettingsAction::ToggleHudDeviceConnections => {
                g.config.hud.device_connections = !g.config.hud.device_connections;
                should_save_immediate = true;
            }
            SettingsAction::TogglePrivacyIndicators => {
                g.config.privacy_indicators_enabled = !g.config.privacy_indicators_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleSystemMonitor => {
                g.config.show_system_monitor = !g.config.show_system_monitor;
                should_save_immediate = true;
            }
            SettingsAction::ToggleNetworkInMonitor => {
                g.config.show_network_in_monitor = !g.config.show_network_in_monitor;
                should_save_immediate = true;
            }
            SettingsAction::ToggleTelemetryPill => {
                g.config.show_telemetry_pill = !g.config.show_telemetry_pill;
                should_save_immediate = true;
            }
            SettingsAction::ToggleFocusDeepSyncDnd => {
                g.config.focus_deep_sync_dnd = !g.config.focus_deep_sync_dnd;
                should_save_immediate = true;
            }
            SettingsAction::ToggleMascotEyes => {
                g.config.mascot_eyes_enabled = !g.config.mascot_eyes_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleNotchNotifications => {
                g.config.notifications_in_notch_enabled = !g.config.notifications_in_notch_enabled;
                should_save_immediate = true;
            }
            SettingsAction::TogglePhoneNotificationsInNotch => {
                g.config.phone_drop.phone_notifications_in_notch = !g.config.phone_drop.phone_notifications_in_notch;
                should_save_immediate = true;
            }
            SettingsAction::ClearMutedApps => {
                g.config.muted_notification_apps.clear();
                g.status_msg = "Cleared muted notification apps".into();
                should_save_immediate = true;
            }
            SettingsAction::ToggleDictationHoldMode => {
                g.config.dictation_hold_mode = !g.config.dictation_hold_mode;
                should_save_immediate = true;
            }
            SettingsAction::CycleOcrLanguage => {
                let all = crate::config::OcrLanguageMode::ALL;
                let idx = all.iter().position(|x| *x == g.config.ocr_language).unwrap_or(0);
                g.config.ocr_language = all[(idx + 1) % all.len()];
                should_save_immediate = true;
            }
            SettingsAction::ToggleOcrGeminiVision => {
                g.config.ocr_use_gemini_vision = !g.config.ocr_use_gemini_vision;
                should_save_immediate = true;
            }
            SettingsAction::ToggleOcrVisionFallback => {
                g.config.ocr_vision_fallback = !g.config.ocr_vision_fallback;
                should_save_immediate = true;
            }
            SettingsAction::ToggleProcessMonitor => {
                g.config.process_monitor_enabled = !g.config.process_monitor_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleProcessMonitorChime => {
                g.config.process_monitor_chime = !g.config.process_monitor_chime;
                should_save_immediate = true;
            }
            SettingsAction::PhoneCopyPairJson => {
                let (json, _) = build_pairing_qr_payload(&g.config.phone_drop);
                let _ = clipboard::write_text(hwnd, &json);
                g.status_msg = "Copied pairing JSON to clipboard".into();
                return;
            }
            SettingsAction::PhoneRegenerateToken => {
                g.config.phone_drop.pair_token = config::generate_pairing_token_256();
                g.config.phone_drop.paired_device = None;
                crate::widgets::phone_drop::clear_replay_cache();
                crate::widgets::phone_drop::set_peer_aes_gcm_supported(false);
                g.status_msg = "Generated new 256-bit pairing token — scan QR once from phone".into();
                should_save_immediate = true;
            }
            SettingsAction::PhoneProbeNow => {
                let nh = g.notch_hwnd;
                if nh != 0 {
                    unsafe {
                        let _ = PostMessageW(Some(HWND(nh as _)), WM_APP_PHONE_PROBE_REQ, WPARAM(0), LPARAM(0));
                    }
                    g.status_msg = "Probing phone over Wi-Fi / Tailscale...".into();
                }
                return;
            }
            SettingsAction::PhoneRingNow => {
                let nh = g.notch_hwnd;
                if nh != 0 {
                    unsafe {
                        let _ = PostMessageW(Some(HWND(nh as _)), WM_APP_PHONE_RING_REQ, WPARAM(0), LPARAM(0));
                    }
                    g.status_msg = "Sending loud ring to paired phone (Find My Phone)...".into();
                }
                return;
            }
            SettingsAction::PhoneUnpair => {
                g.config.phone_drop.pair_token = config::generate_pairing_token_256();
                g.config.phone_drop.paired_device = None;
                crate::widgets::phone_drop::clear_replay_cache();
                crate::widgets::phone_drop::set_peer_aes_gcm_supported(false);
                set_phone_status_snapshot(PhoneConnectionRoute::Unpaired, None, None);
                g.status_msg = "Unpaired & rotated 256-bit token — scan new QR to pair".into();
                should_save_immediate = true;
            }
            SettingsAction::TogglePhoneAutoSyncClipboard => {
                g.config.phone_drop.auto_sync_clipboard_to_phone = !g.config.phone_drop.auto_sync_clipboard_to_phone;
                should_save_immediate = true;
            }
            SettingsAction::TogglePhoneBatteryAlerts => {
                g.config.phone_drop.phone_battery_alerts = !g.config.phone_drop.phone_battery_alerts;
                should_save_immediate = true;
            }
            SettingsAction::PhonePickReceiveDir => {
                if let Some(dir) = crate::win32::hooks::pick_folder_dialog(hwnd) {
                    g.config.phone_drop.receive_dir = dir.to_string_lossy().into_owned();
                    g.status_msg = format!("Receive folder set: {}", g.config.phone_drop.receive_dir);
                    should_save_immediate = true;
                }
            }
            SettingsAction::PhoneOpenReceiveDir => {
                let dir = g.config.phone_drop.effective_receive_dir();
                crate::widgets::shelf::shell_open(&dir);
                return;
            }
            SettingsAction::PhoneResetReceiveDir => {
                g.config.phone_drop.receive_dir.clear();
                g.status_msg = "Reset receive folder to Downloads\\MyNotch\\Received".into();
                should_save_immediate = true;
            }
            SettingsAction::PhoneAddFirewallRule => {
                let port = g.config.phone_drop.listen_port;
                match launch_add_firewall_rule(port) {
                    Ok(()) => g.status_msg = format!("Requested Firewall rule (Domain/Private/Public) for port {port}"),
                    Err(e) => g.status_msg = e,
                }
                return;
            }
            SettingsAction::TogglePhoneCloudflareTunnel => {
                g.config.phone_drop.cloudflare_tunnel_enabled = !g.config.phone_drop.cloudflare_tunnel_enabled;
                g.status_msg = if g.config.phone_drop.cloudflare_tunnel_enabled {
                    "Cloudflare Tunnel enabled (443 remote backup)".into()
                } else {
                    "Cloudflare Tunnel disabled".into()
                };
                should_save_immediate = true;
            }
            SettingsAction::TogglePhoneStrictLanEncryption => {
                g.config.phone_drop.strict_lan_encryption = !g.config.phone_drop.strict_lan_encryption;
                g.status_msg = if g.config.phone_drop.strict_lan_encryption {
                    "Strict LAN Encryption ON (AES-256-GCM required)".into()
                } else {
                    "Strict LAN Encryption OFF (mixed v1/plain compatibility)".into()
                };
                should_save_immediate = true;
            }
            SettingsAction::TogglePageEnabled(pid) => {
                let enabled_cnt = g.config.pages.iter().filter(|p| p.enabled).count();
                if let Some(entry) = g.config.pages.iter_mut().find(|p| p.id == pid) {
                    if entry.enabled && enabled_cnt <= 1 {
                        g.status_msg = "At least one page must remain enabled".into();
                        return;
                    }
                    entry.enabled = !entry.enabled;
                    should_save_immediate = true;
                }
            }
            SettingsAction::MovePageOrder(idx, dir) => {
                let target = idx as i32 + dir;
                if target >= 0 && (target as usize) < g.config.pages.len() {
                    g.config.pages.swap(idx, target as usize);
                    should_save_immediate = true;
                }
            }
            SettingsAction::ResetPageOrder => {
                g.config.pages = config::default_pages();
                should_save_immediate = true;
            }
            SettingsAction::OpenDiagnosticLog => {
                logger::event("Settings Studio -> Open Diagnostic Log clicked");
                crate::widgets::shelf::shell_open(&logger::log_file_path());
                return;
            }
            SettingsAction::RefreshDiagnostics => {
                g.log_tail_lines = read_log_tail(10);
                g.status_msg = "Refreshed diagnostic log tail".into();
                return;
            }
            SettingsAction::SetShapeMode(mode) => {
                g.config.shape_mode = mode;
                should_save_immediate = true;
            }
            SettingsAction::ToggleAlbumLiquidBg => {
                g.config.album_liquid_bg_enabled = !g.config.album_liquid_bg_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleGooeyLiquidMerge => {
                g.config.gooey_liquid_merge_enabled = !g.config.gooey_liquid_merge_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleBeatReactiveGlow => {
                g.config.beat_reactive_glow_enabled = !g.config.beat_reactive_glow_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleAnimatedTabIcons => {
                g.config.animated_tab_icons_enabled = !g.config.animated_tab_icons_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleMagneticHoverButtons => {
                g.config.magnetic_hover_buttons_enabled = !g.config.magnetic_hover_buttons_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleSmartGreetingOnWake => {
                g.config.smart_greeting_on_wake = !g.config.smart_greeting_on_wake;
                should_save_immediate = true;
            }
            SettingsAction::ToggleMascotContextAware => {
                g.config.mascot_context_aware_enabled = !g.config.mascot_context_aware_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleUiMicroSounds => {
                g.config.ui_micro_sounds_enabled = !g.config.ui_micro_sounds_enabled;
                if g.config.ui_micro_sounds_enabled {
                    play_ui_sound(UiSoundKind::TabSwitch, true, g.config.ui_micro_sounds_volume);
                }
                should_save_immediate = true;
            }
            SettingsAction::TestUiMicroSound => {
                play_ui_sound(UiSoundKind::NotchExpand, true, g.config.ui_micro_sounds_volume);
                g.status_msg = "Played UI micro-sound preview".into();
                return;
            }
            SettingsAction::ExportBackupJson => {
                let cfg_snap = g.config.clone();
                drop(g);
                if let Some(path) = crate::win32::hooks::save_json_backup_dialog(hwnd, "nens-backup.json") {
                    let msg = match config::export_config_backup(&cfg_snap, &path) {
                        Ok(()) => format!("Exported backup to {}", path.file_name().and_then(|s| s.to_str()).unwrap_or("backup.json")),
                        Err(e) => format!("Export failed: {e}"),
                    };
                    if let Ok(mut g) = get_bridge().lock() {
                        g.status_msg = msg;
                    }
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                }
                return;
            }
            SettingsAction::ImportBackupJson => {
                let cur_token = g.config.phone_drop.pair_token.clone();
                drop(g);
                if let Some(path) = crate::win32::hooks::open_json_backup_dialog(hwnd) {
                    match config::import_config_backup(&path, &cur_token) {
                        Ok(imported) => {
                            let save_res = config::save_config(&imported);
                            let mut notch_raw = 0usize;
                            if let Ok(mut g) = get_bridge().lock() {
                                g.config = imported.clone();
                                g.lat_buf = format!("{:.4}", imported.prayer.latitude);
                                g.lng_buf = format!("{:.4}", imported.prayer.longitude);
                                g.custom_model_buf = imported.ai_model.clone();
                                if let Some(p) = imported.ai_personas.iter().find(|p| p.id == imported.ai_active_persona) {
                                    g.persona_inst_buf = p.instruction.clone();
                                }
                                g.pending_update = Some(PendingSettingsUpdate {
                                    config: imported,
                                    api_key: g.api_key.clone(),
                                });
                                notch_raw = g.notch_hwnd;
                                g.status_msg = match save_res {
                                    Ok(()) => "Restored settings from backup JSON!".into(),
                                    Err(e) => format!("Restored in memory (save error: {e})"),
                                };
                            }
                            let notch = HWND(notch_raw as _);
                            if !notch.is_invalid() {
                                unsafe { let _ = PostMessageW(Some(notch), WM_APP_SETTINGS_UPDATED, WPARAM(0), LPARAM(0)); }
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = get_bridge().lock() {
                                g.status_msg = format!("Import failed: {e}");
                            }
                        }
                    }
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                }
                return;
            }
            SettingsAction::TriggerTestLab(code) => {
                let notch = HWND(g.notch_hwnd as _);
                g.status_msg = format!("Triggered Test Lab action #{code}");
                if !notch.is_invalid() {
                    unsafe {
                        let _ = PostMessageW(Some(notch), WM_APP_TEST_LAB_ACTION, WPARAM(code as usize), LPARAM(0));
                    }
                }
                return;
            }
            SettingsAction::ToggleCheckUpdatesOnStartup => {
                g.config.check_updates_on_startup = !g.config.check_updates_on_startup;
                should_save_immediate = true;
            }
            SettingsAction::CheckUpdatesNow => {
                let notch = HWND(g.notch_hwnd as _);
                g.status_msg = "Checking GitHub Releases for newer Nens build...".into();
                if !notch.is_invalid() {
                    unsafe {
                        let _ = PostMessageW(Some(notch), crate::win32::window::WM_APP_CHECK_UPDATES_NOW, WPARAM(0), LPARAM(0));
                    }
                }
                return;
            }
            SettingsAction::ReplayOnboarding => {
                g.config.onboarding_completed = false;
                g.status_msg = "Launching 3-step onboarding wizard inside Nens...".into();
                should_save_immediate = true;
            }
            SettingsAction::JumpSearchResult(s) => {
                g.search_query.clear();
                g.focused = EditField::None;
                g.section = s;
                g.scroll_y = 0.0;
                if s == SettingsSection::Diagnostics {
                    g.log_tail_lines = read_log_tail(10);
                }
                drop(g);
                sync_preview_timer(hwnd, s);
                return;
            }
            SettingsAction::ClearSearch => {
                g.search_query.clear();
                g.focused = EditField::None;
                return;
            }
            SettingsAction::SaveAndApply => {
                drop(g);
                save_and_apply(hwnd);
                return;
            }
            SettingsAction::CloseWindow => {
                drop(g);
                unsafe { let _ = DestroyWindow(hwnd); }
                return;
            }
        }
    }

    if should_save_immediate {
        save_and_apply(hwnd);
    }
}

fn save_and_apply(hwnd: HWND) {
    let (mut cfg, api_key, lat_s, lng_s, custom_m, persona_inst, _focused, active_sec, notch_raw) = {
        let Ok(g) = get_bridge().lock() else { return };
        (
            g.config.clone(),
            g.api_key.trim().to_string(),
            g.lat_buf.clone(),
            g.lng_buf.clone(),
            g.custom_model_buf.clone(),
            g.persona_inst_buf.clone(),
            g.focused,
            g.section,
            g.notch_hwnd,
        )
    };

    let cm = custom_m.trim().trim_start_matches("models/").to_string();
    if !cm.is_empty() && cm != cfg.ai_model {
        cfg.ai_model = cm.clone();
        if !cfg.cached_ai_models.iter().any(|m| m == &cm) {
            cfg.cached_ai_models.insert(0, cm);
        }
    }
    let active_pid = cfg.ai_active_persona.clone();
    if let Some(p) = cfg.ai_personas.iter_mut().find(|p| p.id == active_pid) {
        p.instruction = persona_inst.trim().to_string();
    }

    if let (Ok(lat), Ok(lng)) = (lat_s.trim().parse::<f64>(), lng_s.trim().parse::<f64>()) {
        cfg.prayer.latitude = lat.clamp(-89.9, 89.9);
        cfg.prayer.longitude = lng.clamp(-180.0, 180.0);
        if let Some(p) = EGYPT_CITY_PRESETS.iter().find(|p| {
            (p.latitude - cfg.prayer.latitude).abs() < 0.01 && (p.longitude - cfg.prayer.longitude).abs() < 0.01
        }) {
            cfg.prayer.city = p.name.to_string();
        } else {
            cfg.prayer.city = format!("Custom ({:.2}, {:.2})", cfg.prayer.latitude, cfg.prayer.longitude);
        }
    } else if active_sec == SettingsSection::Prayer {
        if let Ok(mut g) = get_bridge().lock() {
            g.status_msg = "Invalid latitude or longitude format".into();
        }
        return;
    }

    if let Err(e) = config::save_dpapi_key(&api_key) {
        if let Ok(mut g) = get_bridge().lock() {
            g.status_msg = format!("API key error: {e}");
        }
        return;
    }
    if let Err(e) = config::save_config(&cfg) {
        if let Ok(mut g) = get_bridge().lock() {
            g.status_msg = format!("Config save error: {e}");
        }
        return;
    }

    if let Ok(mut g) = get_bridge().lock() {
        g.config = cfg.clone();
        g.api_key = api_key.clone();
        g.pending_update = Some(PendingSettingsUpdate {
            config: cfg.clone(),
            api_key: api_key.clone(),
        });
        g.status_msg = "Saved and applied to Nens!".into();
    }

    logger::event(&format!(
        "Dark Settings Studio Save & Apply: theme={}, scale={:.2}(auto={}), collapse={:.1}s, hide={:.1}s, city={}, key={}",
        cfg.theme.label(),
        cfg.notch_scale,
        cfg.scale_auto,
        cfg.collapse_delay_secs,
        cfg.hide_delay_secs,
        cfg.prayer.city,
        redact_secret(&api_key)
    ));

    let notch = HWND(notch_raw as _);
    if !notch.is_invalid() {
        unsafe { let _ = PostMessageW(Some(notch), WM_APP_SETTINGS_UPDATED, WPARAM(0), LPARAM(0)); }
    }
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

unsafe fn render_settings(g: &mut SettingsBridge) {
    let Some(r) = g.renderer.take() else { return };
    g.hit_boxes.clear();

    let dc = r.dc.clone();
    let w = (r.w_px as f32 / r.dpi_scale).max(400.0);
    let h = (r.h_px as f32 / r.dpi_scale).max(320.0);
    let sidebar_w = 216.0;

    dc.BeginDraw();
    // Pure #000000 OLED Studio background
    dc.Clear(Some(&rgba(0, 0, 0, 1.0)));

    // Left frameless OLED Sidebar
    fill_rounded(&dc, rect(0.0, 0.0, sidebar_w, h), 0.0, rgba(10, 10, 13, 1.0));
    if let Ok(div) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.05), None) {
        dc.DrawLine(Vector2::new(sidebar_w, 0.0), Vector2::new(sidebar_w, h), &div, 1.0, None);
    }

    draw_text_aligned(&dc, &r.f_h2, "Nens", rect(20.0, 18.0, sidebar_w - 16.0, 42.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(&dc, &r.f_small, "Control Studio", rect(20.0, 40.0, sidebar_w - 16.0, 58.0), rgba(142, 142, 160, 0.85), DWRITE_TEXT_ALIGNMENT_LEADING, true);

    let mut sy = 72.0;
    for sec in SettingsSection::ALL {
        let row_r = rect(12.0, sy, sidebar_w - 12.0, sy + 34.0);
        let active = g.section == sec;
        if active {
            fill_rounded(&dc, row_r, 10.0, rgba(30, 32, 40, 1.0));
        }
        // Colorful iOS rounded squircle icon badge
        let icon_r = rect(20.0, sy + 6.0, 42.0, sy + 28.0);
        fill_rounded(&dc, icon_r, 6.0, sec.badge_color());
        draw_sidebar_glyph(&dc, sec, 31.0, sy + 17.0);

        draw_text_aligned(
            &dc,
            if active { &r.f_bold } else { &r.f_body },
            sec.title(),
            rect(50.0, sy, sidebar_w - 18.0, sy + 34.0),
            if active { rgba(255, 255, 255, 1.0) } else { rgba(212, 214, 224, 0.86) },
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        g.hit_boxes.push(HitBox {
            x: 12.0,
            y: sy,
            w: sidebar_w - 24.0,
            h: 34.0,
            action: SettingsAction::SelectSection(sec),
            slider: None,
        });
        sy += 37.0;
    }

    // Right Content Pane + Live Top Search Settings Bar across all 12 tabs
    let px = sidebar_w + 24.0;
    let pw = (w - px - 24.0).max(260.0);
    draw_text_aligned(&dc, &r.f_h1, g.section.title(), rect(px, 20.0, px + 230.0, 50.0), rgba(255, 255, 255, 0.98), DWRITE_TEXT_ALIGNMENT_LEADING, true);

    let sr_w = 248.0f32.min((pw - 220.0).max(150.0));
    let sr_x = px + pw - sr_w;
    let sr_r = rect(sr_x, 19.0, sr_x + sr_w, 47.0);
    let sr_focused = g.focused == EditField::SearchSettings;
    fill_rounded(&dc, sr_r, 11.0, rgba(18, 18, 22, 1.0));
    if sr_focused {
        stroke_rounded(&dc, sr_r, 11.0, rgba(10, 132, 255, 0.85), 1.2);
    }
    let sr_disp = if g.search_query.is_empty() {
        "Search settings..."
    } else {
        g.search_query.as_str()
    };
    draw_text_aligned(
        &dc,
        &r.f_small,
        sr_disp,
        rect(sr_r.left + 12.0, sr_r.top, sr_r.right - 26.0, sr_r.bottom),
        if g.search_query.is_empty() { rgba(130, 136, 154, 0.85) } else { rgba(244, 244, 248, 0.96) },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    g.hit_boxes.push(HitBox {
        x: sr_r.left,
        y: sr_r.top,
        w: sr_w - 24.0,
        h: 28.0,
        action: SettingsAction::FocusField(EditField::SearchSettings),
        slider: None,
    });
    if !g.search_query.is_empty() {
        let clr_r = rect(sr_r.right - 24.0, sr_r.top + 4.0, sr_r.right - 4.0, sr_r.bottom - 4.0);
        draw_text_aligned(&dc, &r.f_small, "×", clr_r, rgba(161, 161, 175, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox { x: clr_r.left, y: clr_r.top, w: 20.0, h: 20.0, action: SettingsAction::ClearSearch, slider: None });
    }

    let body_top = 60.0;
    let footer_y = h - 56.0;

    // Footer bar separator & action buttons
    if let Ok(div) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.07), None) {
        dc.DrawLine(Vector2::new(sidebar_w, footer_y), Vector2::new(w, footer_y), &div, 1.0, None);
    }
    draw_text_aligned(&dc, &r.f_small, &g.status_msg, rect(px, footer_y + 12.0, px + pw - 220.0, h - 10.0), rgba(152, 162, 180, 0.95), DWRITE_TEXT_ALIGNMENT_LEADING, true);

    let save_r = rect(w - 222.0, footer_y + 12.0, w - 104.0, h - 12.0);
    fill_rounded(&dc, save_r, 9.0, rgba(10, 132, 255, 0.92));
    draw_text_aligned(&dc, &r.f_bold, "Save & Apply", save_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: save_r.left, y: save_r.top, w: 118.0, h: h - 24.0 - footer_y, action: SettingsAction::SaveAndApply, slider: None });

    let close_r = rect(w - 94.0, footer_y + 12.0, w - 24.0, h - 12.0);
    fill_rounded(&dc, close_r, 9.0, rgba(255, 255, 255, 0.09));
    draw_text_aligned(&dc, &r.f_body, "Close", close_r, rgba(244, 244, 245, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: close_r.left, y: close_r.top, w: 70.0, h: h - 24.0 - footer_y, action: SettingsAction::CloseWindow, slider: None });

    // Section Body (clipped) with dynamic scroll height
    let view_h = (footer_y - 4.0 - body_top).max(120.0);
    dc.PushAxisAlignedClip(&rect(px - 2.0, body_top, px + pw + 8.0, footer_y - 4.0), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    let cy = body_top - g.scroll_y;
    let end_y = draw_active_section(&dc, &r, g, px, cy, pw - 4.0);
    dc.PopAxisAlignedClip();

    if !g.search_query.trim().is_empty() {
        let matches = search_settings_matches(&g.search_query);
        let row_h = 32.0f32;
        let pop_w = 320.0f32.min(pw);
        let pop_x = px + pw - pop_w;
        let pop_y = 52.0f32;
        let rows_n = matches.len().min(6).max(1);
        let pop_h = rows_n as f32 * row_h + 12.0;
        let pop_r = rect(pop_x, pop_y, pop_x + pop_w, pop_y + pop_h);
        fill_rounded(&dc, pop_r, 13.0, rgba(16, 16, 20, 0.98));
        stroke_rounded(&dc, pop_r, 13.0, rgba(255, 255, 255, 0.14), 1.0);
        if matches.is_empty() {
            draw_text_aligned(&dc, &r.f_small, "No matching settings", pop_r, rgba(142, 148, 168, 0.9), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        } else {
            for (mi, (title, _kw, sec)) in matches.iter().take(6).enumerate() {
                let ry = pop_y + 6.0 + mi as f32 * row_h;
                let rr = rect(pop_x + 6.0, ry, pop_x + pop_w - 6.0, ry + row_h - 2.0);
                fill_rounded(&dc, rr, 8.0, rgba(26, 26, 32, 0.94));
                draw_text_aligned(&dc, &r.f_small, title, rect(rr.left + 10.0, ry, rr.right - 98.0, ry + row_h - 2.0), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(&dc, &r.f_small, sec.title(), rect(rr.right - 96.0, ry, rr.right - 8.0, ry + row_h - 2.0), rgba(125, 211, 252, 0.92), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
                g.hit_boxes.push(HitBox {
                    x: rr.left,
                    y: rr.top,
                    w: rr.right - rr.left,
                    h: row_h - 2.0,
                    action: SettingsAction::JumpSearchResult(*sec),
                    slider: None,
                });
            }
        }
    }

    let total_h = (end_y - cy).max(0.0);
    g.max_scroll_y = (total_h - view_h + 16.0).max(0.0);
    g.scroll_y = g.scroll_y.clamp(0.0, g.max_scroll_y);

    if g.max_scroll_y > 4.0 {
        let track_h = view_h - 12.0;
        let thumb_h = ((view_h / (total_h + 16.0)) * track_h).clamp(26.0, track_h);
        let ratio = (g.scroll_y / g.max_scroll_y).clamp(0.0, 1.0);
        let ty = body_top + 6.0 + ratio * (track_h - thumb_h);
        let tx = w - 10.0;
        fill_rounded(&dc, rect(tx, ty, tx + 4.0, ty + thumb_h), 2.0, rgba(255, 255, 255, 0.24));
    }

    let _ = dc.EndDraw(None, None);
    let _ = r.swap_chain.Present(1, Default::default());
    g.renderer = Some(r);
}

unsafe fn draw_active_section(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
    match g.section {
        SettingsSection::General => {
            y = draw_card_header(dc, r, x, y, "Startup, Behavior & Quick Actions");
            let card_r = rect(x, y, x + w, y + 340.0);
            draw_card_box(dc, card_r);
            draw_toggle_row(dc, r, g, x, y, w, "Launch Nens at Windows Login", g.config.launch_at_startup, SettingsAction::ToggleStartup, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Remember Last Active Tab (Off = Always Open Media Tab)", g.config.remember_last_tab, SettingsAction::ToggleRememberLastTab, true);
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Daily Glance Welcome Pill (First Unlock / Launch of Day)", g.config.daily_glance_enabled, SettingsAction::ToggleDailyGlance, true);
            draw_button_row(dc, r, g, x, y + 144.0, w, "Preview Daily Glance Pill (Hijri + Date + Next Prayer)", "Preview", SettingsAction::PreviewDailyGlance, true);
            draw_info_row(dc, r, x, y + 192.0, w, "Open Ask Gemini Shortcut", &g.config.ai_hotkey.display_string(), true);
            draw_info_row(dc, r, x, y + 240.0, w, "Screen Snip to AI Shortcut", &g.config.snip_hotkey.display_string(), true);
            draw_info_row(dc, r, x, y + 288.0, w, "Recorder Studio Shortcut", &g.config.recorder_hotkey.display_string(), false);
            y += 356.0;

            y = draw_card_header(dc, r, x, y, "How Hover & Auto-Hide Work");
            let c2 = rect(x, y, x + w, y + 86.0);
            draw_card_box(dc, c2);
            draw_text_aligned(
                dc,
                &r.f_small,
                "Nens stays cleanly hidden above your screen top bezel at ~0% CPU until you hover the top-center edge, receive a Smart HUD/Prayer alert, drop files, or trigger a shortcut. Click outside anywhere when unpinned to collapse immediately, or tap the Pin icon inside to keep it open.",
                rect(x + 16.0, y + 12.0, x + w - 16.0, y + 76.0),
                rgba(165, 172, 190, 1.0),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
            );
            y += 96.0;

            y = draw_card_header(dc, r, x, y, "Updates, Onboarding, Micro-Sounds & Backup");
            draw_card_box(dc, rect(x, y, x + w, y + 384.0));
            draw_toggle_row(
                dc, r, g, x, y, w,
                "Subtle Apple-Style UI Micro-Sounds (Expand, Tab Switch, Phone Sync)",
                g.config.ui_micro_sounds_enabled,
                SettingsAction::ToggleUiMicroSounds,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 48.0, w,
                "Micro-Sounds Volume",
                g.config.ui_micro_sounds_volume.clamp(0.0, 1.0),
                &format!("{}%", (g.config.ui_micro_sounds_volume * 100.0).round() as i32),
                SliderKind::UiMicroSoundsVolume,
                true,
            );
            draw_button_row(dc, r, g, x, y + 96.0, w, "Preview Procedural Micro-Sound", "Test Sound", SettingsAction::TestUiMicroSound, true);
            draw_toggle_row(dc, r, g, x, y + 144.0, w, "Check GitHub Releases for Nens Updates on Startup", g.config.check_updates_on_startup, SettingsAction::ToggleCheckUpdatesOnStartup, true);
            draw_button_row(dc, r, g, x, y + 192.0, w, "Check GitHub Releases Now", "Check Updates", SettingsAction::CheckUpdatesNow, true);
            draw_button_row(dc, r, g, x, y + 240.0, w, "Launch 3-Step First-Run Onboarding Wizard", "Replay Intro", SettingsAction::ReplayOnboarding, true);
            draw_button_row(dc, r, g, x, y + 288.0, w, "Export Full Settings Backup (.json)", "Export Backup", SettingsAction::ExportBackupJson, true);
            draw_button_row(dc, r, g, x, y + 336.0, w, "Import Settings Backup (.json)", "Import Backup", SettingsAction::ImportBackupJson, false);
            y += 400.0;
        }
        SettingsSection::DisplayAutoHide => {
            y = draw_card_header(dc, r, x, y, "Notch Shape Mode & Live Silhouette Preview");
            let anim_t = crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32 / 1000.0;
            draw_card_box(dc, rect(x, y, x + w, y + 172.0));
            // Inline Live Screen Bezel Shape Preview
            let prev_r = rect(x + 14.0, y + 10.0, x + w - 14.0, y + 74.0);
            fill_rounded(dc, prev_r, 12.0, rgba(24, 26, 34, 1.0));
            let is_island = g.config.shape_mode == NotchShapeMode::DynamicIsland;
            let pulse = 1.0 + 0.04 * (anim_t * 2.2).sin();
            let nw = 152.0 * g.config.notch_width_scale.clamp(0.85, 1.25) * pulse;
            let nh = 26.0;
            let ncx = (prev_r.left + prev_r.right) * 0.5;
            let n_top = if is_island { prev_r.top + 10.0 } else { prev_r.top };
            let cr = 13.0 * g.config.corner_roundness.clamp(0.65, 1.35);
            if is_island {
                fill_rounded(dc, rect(ncx - nw * 0.5 - 4.0, n_top + 4.0, ncx + nw * 0.5 + 4.0, n_top + nh + 8.0), cr, rgba(0, 0, 0, 0.55));
            }
            fill_rounded(dc, rect(ncx - nw * 0.5, n_top, ncx + nw * 0.5, n_top + nh), cr, rgba(0, 0, 0, 1.0));
            draw_text_aligned(
                dc,
                &r.f_small,
                if is_island { "Floating Dynamic Island" } else { "Attached MacBook Notch" },
                rect(ncx - nw * 0.5, n_top, ncx + nw * 0.5, n_top + nh),
                rgba(226, 232, 240, 0.92),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );

            draw_radio_row(
                dc, r, g, x, y + 80.0, w,
                "MacBook Notch (Attached cleanly to top screen bezel)",
                g.config.shape_mode == NotchShapeMode::MacBookNotch,
                SettingsAction::SetShapeMode(NotchShapeMode::MacBookNotch),
                true,
            );
            draw_radio_row(
                dc, r, g, x, y + 126.0, w,
                "Floating Dynamic Island (Detached ~8px + soft 3D floating shadow + free drag)",
                g.config.shape_mode == NotchShapeMode::DynamicIsland,
                SettingsAction::SetShapeMode(NotchShapeMode::DynamicIsland),
                false,
            );
            y += 188.0;

            y = draw_card_header(dc, r, x, y, "Target Display & Monitor Tracking");
            let mon_h = (g.monitors.len().max(1) as f32) * 44.0 + 98.0;
            draw_card_box(dc, rect(x, y, x + w, y + mon_h));
            let mons = g.monitors.clone();
            for (i, m) in mons.iter().enumerate() {
                let ry = y + 2.0 + i as f32 * 44.0;
                let mw = m.rect.right - m.rect.left;
                let mh = m.rect.bottom - m.rect.top;
                let tag = if m.is_primary { "Primary" } else { "External" };
                let lbl = format!("Display {}  •  {tag} ({mw} × {mh})", i + 1);
                let sel = g.config.monitor_index == i;
                draw_radio_row(dc, r, g, x, ry, w, &lbl, sel, SettingsAction::SelectDisplay(i), true);
            }
            let fol_y = y + 2.0 + mons.len() as f32 * 44.0;
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                fol_y,
                w,
                "Follow Active Monitor Automatically",
                g.config.follow_active_monitor,
                SettingsAction::ToggleFollowMonitor,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                fol_y + 48.0,
                w,
                "Liquid Droplet Elastic Transition Across Monitors",
                g.config.monitor_droplet_transition,
                SettingsAction::ToggleMonitorDroplet,
                false,
            );
            y += mon_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Unified Expanded Notch Size (Consistent Across All Tabs)");
            draw_card_box(dc, rect(x, y, x + w, y + 150.0));
            let ep_w = (w - 30.0) / 3.0;
            for (idx, preset) in ExpandedSizePreset::all().into_iter().enumerate() {
                let bx = x + 12.0 + idx as f32 * (ep_w + 3.0);
                let br = rect(bx, y + 10.0, bx + ep_w, y + 44.0);
                let sel = g.config.expanded_size_preset == preset
                    && g.config.expanded_width_override < 420.0
                    && g.config.expanded_height_override < 180.0;
                fill_rounded(dc, br, 8.0, if sel { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.06) });
                let lbl = match preset {
                    ExpandedSizePreset::Compact => format!("{} (570×288)", preset.label()),
                    ExpandedSizePreset::Standard => format!("{} (660×340)", preset.label()),
                    ExpandedSizePreset::Spacious => format!("{} (740×404)", preset.label()),
                };
                draw_text_aligned(dc, &r.f_small, &lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: ep_w, h: 34.0, action: SettingsAction::SetExpandedSizePreset(preset), slider: None });
            }
            draw_row_divider(dc, x, y + 52.0, w);
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 54.0,
                w,
                "Custom Expanded Width (0 = Preset)",
                if g.config.expanded_width_override < 420.0 {
                    0.0
                } else {
                    ((g.config.expanded_width_override - 440.0) / (880.0 - 440.0)).clamp(0.0, 1.0)
                },
                &if g.config.expanded_width_override < 420.0 {
                    "Auto".to_string()
                } else {
                    format!("{}px", g.config.expanded_width_override.round() as i32)
                },
                SliderKind::ExpandedWidthOverride,
                true,
            );
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 102.0,
                w,
                "Custom Expanded Height (0 = Preset)",
                if g.config.expanded_height_override < 180.0 {
                    0.0
                } else {
                    ((g.config.expanded_height_override - 220.0) / (460.0 - 220.0)).clamp(0.0, 1.0)
                },
                &if g.config.expanded_height_override < 180.0 {
                    "Auto".to_string()
                } else {
                    format!("{}px", g.config.expanded_height_override.round() as i32)
                },
                SliderKind::ExpandedHeightOverride,
                false,
            );
            y += 166.0;

            y = draw_card_header(dc, r, x, y, "Global Scale, Offset & Typography");
            draw_card_box(dc, rect(x, y, x + w, y + 200.0));
            let presets: [(&str, Option<f32>); 5] = [
                ("Auto", None),
                ("100%", Some(1.0)),
                ("115%", Some(1.15)),
                ("130%", Some(1.30)),
                ("150%", Some(1.50)),
            ];
            let seg_x = x + 12.0;
            let seg_w = w - 24.0;
            let bw = seg_w / 5.0;
            for (idx, (lbl, val)) in presets.into_iter().enumerate() {
                let bx = seg_x + idx as f32 * bw;
                let br = rect(bx + 2.0, y + 10.0, bx + bw - 2.0, y + 44.0);
                let active = match val {
                    None => g.config.scale_auto,
                    Some(v) => !g.config.scale_auto && (g.config.notch_scale - v).abs() < 0.03,
                };
                fill_rounded(dc, br, 8.0, if active { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.06) });
                draw_text_aligned(dc, &r.f_bold, lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: bw - 4.0, h: 34.0, action: SettingsAction::SetScalePreset(val), slider: None });
            }
            draw_row_divider(dc, x, y + 54.0, w);
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 56.0,
                w,
                "Notch Width Factor",
                ((g.config.notch_width_scale - 0.85) / (1.25 - 0.85)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.notch_width_scale * 100.0).round() as i32),
                SliderKind::WidthScale,
                true,
            );
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 104.0,
                w,
                "UI Font Size Scale",
                ((g.config.font_scale - 0.85) / (1.25 - 0.85)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.font_scale * 100.0).round() as i32),
                SliderKind::FontScale,
                true,
            );
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 152.0,
                w,
                "Top Bezel Gap Offset",
                (g.config.top_offset_px / 24.0).clamp(0.0, 1.0),
                &format!("{}px", g.config.top_offset_px.round() as i32),
                SliderKind::TopOffsetPx,
                false,
            );
            y += 216.0;

            y = draw_card_header(dc, r, x, y, "Auto-Hide Timers & Thin-Line Intent Trigger");
            draw_card_box(dc, rect(x, y, x + w, y + 432.0));
            draw_stepper_row(
                dc, r, g, x, y, w,
                "Hover-to-Open Intent Dwell (Bezel Line)",
                &format!("{}ms", g.config.hover_open_delay_ms),
                SettingsAction::AdjustHoverOpenDelay(-20),
                SettingsAction::AdjustHoverOpenDelay(20),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 48.0, w,
                "Thin-Line Trigger Width (When Hidden)",
                &format!("{:.0}px", g.config.hidden_trigger_width_px),
                SettingsAction::AdjustHiddenTriggerWidth(-8.0),
                SettingsAction::AdjustHiddenTriggerWidth(8.0),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 96.0, w,
                "Thin-Line Trigger Height (Top Edge)",
                &format!("{:.0}px", g.config.hidden_trigger_height_px),
                SettingsAction::AdjustHiddenTriggerHeight(-1.0),
                SettingsAction::AdjustHiddenTriggerHeight(1.0),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 144.0, w,
                "Hover-Leave Collapse Delay (Expanded -> Pill)",
                &format!("{:.1}s", g.config.collapse_delay_secs),
                SettingsAction::AdjustCollapseDelay(-0.5),
                SettingsAction::AdjustCollapseDelay(0.5),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 192.0, w,
                "Normal Pill Hide Delay (Pill -> Hidden)",
                &format!("{:.1}s", g.config.hide_delay_secs),
                SettingsAction::AdjustHideDelay(-0.5),
                SettingsAction::AdjustHideDelay(0.5),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 240.0, w,
                "Outside-Click Hide Delay (Instant Collapse -> Hidden)",
                &format!("{:.1}s", g.config.outside_click_hide_delay_secs),
                SettingsAction::AdjustOutsideClickHideDelay(-0.5),
                SettingsAction::AdjustOutsideClickHideDelay(0.5),
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 288.0, w,
                "Subtle Top-Edge Bezel Indicator Line When Hidden",
                g.config.top_edge_hint,
                SettingsAction::ToggleTopEdgeHint,
                true,
            );
            draw_slider_row(
                dc,
                r,
                g,
                x,
                y + 336.0,
                w,
                "Top-Edge Hint Opacity",
                ((g.config.top_edge_hint_opacity - 0.05) / 0.95).clamp(0.0, 1.0),
                &format!("{}%", (g.config.top_edge_hint_opacity * 100.0).round() as i32),
                SliderKind::TopEdgeHintOpacity,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 384.0, w,
                "Automatically Hide Behind Fullscreen Apps",
                g.config.hide_in_fullscreen,
                SettingsAction::ToggleHideFullscreen,
                false,
            );
            y += 448.0;
        }
        SettingsSection::Appearance => {
            let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            y = draw_card_header(dc, r, x, y, "OLED Classic Solid Black Theme");
            draw_card_box(dc, rect(x, y, x + w, y + 54.0));
            let swatch_r = rect(x + 14.0, y + 11.0, x + 56.0, y + 43.0);
            fill_rounded(dc, swatch_r, 8.0, rgba(0, 0, 0, 1.0));
            stroke_rounded(dc, swatch_r, 8.0, rgba(255, 255, 255, 0.25), 1.0);
            draw_text_aligned(
                dc,
                &r.f_bold,
                "Classic Solid Black · Pure OLED + Album-Art Ambient Glow",
                rect(x + 70.0, y, x + w - 84.0, y + 54.0),
                rgba(244, 244, 248, 0.96),
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );
            let act_r = rect(x + w - 76.0, y + 14.0, x + w - 14.0, y + 40.0);
            fill_rounded(dc, act_r, 8.0, rgba(50, 215, 75, 0.20));
            stroke_rounded(dc, act_r, 8.0, rgba(50, 215, 75, 0.45), 1.0);
            draw_text_aligned(dc, &r.f_small, "Active", act_r, rgba(134, 239, 172, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            y += 70.0;

            let enabled_count = g.config.mascot_expr_enabled.iter().filter(|&&v| v).count();
            y = draw_card_header(
                dc,
                r,
                x,
                y,
                &format!("Mascot Eye Expressions · Live Preview ({enabled_count}/12 Enabled — Click to Toggle)"),
            );
            let cols = 3usize;
            let rows = 4usize;
            let gap_x = 8.0_f32;
            let gap_y = 8.0_f32;
            let pad_x = 10.0_f32;
            let pad_y = 10.0_f32;
            let tile_w = (w - pad_x * 2.0 - gap_x * (cols as f32 - 1.0)) / cols as f32;
            let tile_h = 74.0_f32;
            let gal_h = pad_y * 2.0 + rows as f32 * tile_h + (rows as f32 - 1.0) * gap_y;
            draw_card_box(dc, rect(x, y, x + w, y + gal_h));
            for (idx, expr) in MascotExpression::ALL.into_iter().enumerate() {
                let col = idx % cols;
                let row = idx / cols;
                let tx = x + pad_x + col as f32 * (tile_w + gap_x);
                let ty = y + pad_y + row as f32 * (tile_h + gap_y);
                let tr = rect(tx, ty, tx + tile_w, ty + tile_h);
                let enabled = g.config.mascot_expr_enabled[idx];
                fill_rounded(
                    dc,
                    tr,
                    10.0,
                    if enabled {
                        rgba(255, 255, 255, 0.055)
                    } else {
                        rgba(255, 255, 255, 0.015)
                    },
                );
                stroke_rounded(
                    dc,
                    tr,
                    10.0,
                    if enabled {
                        rgba(56, 189, 248, 0.36)
                    } else {
                        rgba(255, 255, 255, 0.08)
                    },
                    1.0,
                );
                // Live Animated Mini Black Pill
                let pill_r = rect(tx + 24.0, ty + 8.0, tx + tile_w - 24.0, ty + 44.0);
                fill_rounded(dc, pill_r, 17.0, rgba(0, 0, 0, if enabled { 1.0 } else { 0.55 }));
                stroke_rounded(dc, pill_r, 17.0, rgba(255, 255, 255, 0.14), 0.9);
                let ph = anim_s * 2.4 + idx as f32 * 0.55;
                let (gx, gy, blink, sleep, wink, squint, perk) = match expr {
                    MascotExpression::SoftBlink => {
                        let c = (anim_s * 1.4 + idx as f32 * 0.4) % 2.8;
                        let b = if c < 0.22 { (c / 0.11).min(2.0 - c / 0.11) } else { 0.0 };
                        (0.0, 0.0, b, 0.0, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::DoubleBlink => {
                        let c = (anim_s + idx as f32 * 0.2) % 2.4;
                        let b = if c < 0.18 {
                            (c / 0.09).min(2.0 - c / 0.09)
                        } else if c > 0.28 && c < 0.46 {
                            let d = c - 0.28;
                            (d / 0.09).min(2.0 - d / 0.09)
                        } else {
                            0.0
                        };
                        (0.0, 0.0, b, 0.0, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::PlayfulWink => {
                        let wv = ((anim_s * 1.9).sin() * 0.6 + 0.5).clamp(0.0, 1.0);
                        (0.0, 0.0, 0.0, 0.0, wv, 0.0, 0.0)
                    }
                    MascotExpression::HappyArcs => {
                        let sq = 0.65 + 0.35 * (anim_s * 2.1).sin().abs();
                        (0.0, 0.0, 0.0, 0.0, 0.0, sq, 0.0)
                    }
                    MascotExpression::CuriousLook => {
                        let s = (anim_s * 1.7).sin();
                        (s * 0.85, (anim_s * 1.7).cos() * 0.22, 0.0, 0.0, 0.0, 0.0, 0.15)
                    }
                    MascotExpression::SleepyDoze => {
                        let sl = 0.72 + 0.16 * (anim_s * 1.4).sin();
                        (0.0, 0.08, 0.0, sl, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::SurprisedWide => {
                        let pk = 0.5 + 0.5 * (anim_s * 3.0).sin().abs();
                        (0.0, -0.08, 0.0, 0.0, 0.0, 0.0, pk)
                    }
                    MascotExpression::SparkleStarry => (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.25),
                    MascotExpression::ShyGlance => {
                        (-0.52 + 0.18 * (anim_s * 1.3).sin(), 0.52, 0.0, 0.0, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::CheekySideEye => {
                        ((anim_s * 1.8).sin() * 0.88, -0.05, 0.0, 0.0, 0.0, 0.0, 0.0)
                    }
                    MascotExpression::BouncyJoy => (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.25),
                    MascotExpression::CozySquint => (0.0, 0.0, 0.0, 0.0, 0.0, 0.90, 0.0),
                };
                draw_mascot_eyes_expr(
                    &r.d2d_factory,
                    r.round_stroke.as_ref(),
                    dc,
                    tx + tile_w * 0.5,
                    ty + 26.0,
                    if enabled { 1.0 } else { 0.42 },
                    0.82,
                    g.config.mascot_eye_tint,
                    expr,
                    ph,
                    gx,
                    gy,
                    blink,
                    sleep,
                    wink,
                    idx % 2 == 0,
                    squint,
                    perk,
                );
                // Label + Checkbox Badge
                let cb = rect(tx + 9.0, ty + 51.0, tx + 24.0, ty + 66.0);
                fill_rounded(
                    dc,
                    cb,
                    4.0,
                    if enabled { rgba(10, 132, 255, 0.92) } else { rgba(255, 255, 255, 0.09) },
                );
                if enabled {
                    draw_text_aligned(dc, &r.f_small, "✓", cb, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                }
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    expr.label(),
                    rect(tx + 29.0, ty + 48.0, tx + tile_w - 6.0, ty + 70.0),
                    rgba(244, 244, 248, if enabled { 0.95 } else { 0.46 }),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                g.hit_boxes.push(HitBox {
                    x: tr.left,
                    y: tr.top,
                    w: tile_w,
                    h: tile_h,
                    action: SettingsAction::ToggleMascotExpression(idx),
                    slider: None,
                });
            }
            y += gal_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Autonomous Cute Mascot Eyes");
            draw_card_box(dc, rect(x, y, x + w, y + 440.0));
            draw_toggle_row(
                dc, r, g, x, y, w,
                "Enable Expressive Cute Mascot Eyes",
                g.config.mascot_eyes_enabled,
                SettingsAction::ToggleMascotEyes,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 48.0, w,
                "Standalone Eyes-Only Peek Mode When Hidden",
                g.config.mascot_peek_enabled,
                SettingsAction::ToggleMascotPeek,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 96.0, w,
                "Play Only One Expression Per Peek",
                g.config.mascot_single_expr_per_peek,
                SettingsAction::ToggleMascotSingleExprPerPeek,
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 144.0, w,
                "Eyes Peek Interval (When Hidden)",
                &format!("{}s", g.config.mascot_peek_interval_secs.round() as i32),
                SettingsAction::AdjustPeekInterval(-5.0),
                SettingsAction::AdjustPeekInterval(5.0),
                true,
            );
            draw_stepper_row(
                dc, r, g, x, y + 192.0, w,
                "Eyes Peek Duration",
                &format!("{:.1}s", g.config.mascot_peek_duration_secs),
                SettingsAction::AdjustPeekDuration(-0.5),
                SettingsAction::AdjustPeekDuration(0.5),
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 240.0, w,
                "Smooth Cursor Gaze Tracking",
                g.config.mascot_cursor_tracking,
                SettingsAction::ToggleMascotCursorTracking,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 288.0, w,
                "Context-Aware Eyes (Drag Gaze · 5m Sleep)",
                g.config.mascot_context_aware_enabled,
                SettingsAction::ToggleMascotContextAware,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 336.0, w,
                "Mascot Eye Size",
                ((g.config.mascot_eye_size - 0.60) / (1.60 - 0.60)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.mascot_eye_size * 100.0).round() as i32),
                SliderKind::MascotEyeSize,
                true,
            );
            // Eye Color Tint swatches
            let et_y = y + 388.0;
            draw_text_aligned(dc, &r.f_body, "Mascot Eye Glow Tint", rect(x + 16.0, et_y, x + 220.0, et_y + 50.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            for (ei, (_name, rgb)) in EYE_TINT_PRESETS.iter().enumerate() {
                let cx_s = x + w - 160.0 + ei as f32 * 30.0;
                let cy_s = et_y + 25.0;
                let sel = g.config.mascot_eye_tint == *rgb;
                if let Ok(br) = dc.CreateSolidColorBrush(&rgba(rgb[0], rgb[1], rgb[2], 1.0), None) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 10.0, radiusY: 10.0 }, &br);
                }
                if sel {
                    if let Ok(ring) = dc.CreateSolidColorBrush(&rgba(10, 132, 255, 1.0), None) {
                        dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 13.0, radiusY: 13.0 }, &ring, 1.8, None);
                    }
                }
                g.hit_boxes.push(HitBox {
                    x: cx_s - 13.0,
                    y: cy_s - 13.0,
                    w: 26.0,
                    h: 26.0,
                    action: SettingsAction::SetMascotEyeTint(*rgb),
                    slider: None,
                });
            }
            y += 456.0;

            y = draw_card_header(dc, r, x, y, "Motion, Physics & Magnetic Edge Pull");
            draw_card_box(dc, rect(x, y, x + w, y + 248.0));
            let mw4 = (w - 36.0) / 4.0;
            for (idx, mp) in MotionPreset::all().into_iter().enumerate() {
                let bx = x + 12.0 + idx as f32 * (mw4 + 4.0);
                let br = rect(bx, y + 10.0, bx + mw4, y + 44.0);
                let sel = g.config.motion_preset == mp;
                fill_rounded(dc, br, 8.0, if sel { rgba(255, 55, 95, 0.85) } else { rgba(255, 255, 255, 0.06) });
                draw_text_aligned(dc, &r.f_bold, mp.label(), br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: mw4, h: 34.0, action: SettingsAction::SetMotionPreset(mp), slider: None });
            }
            draw_row_divider(dc, x, y + 54.0, w);
            draw_slider_row(
                dc, r, g, x, y + 56.0, w,
                "Spring Physics Speed Multiplier",
                ((g.config.spring_speed_scale - 0.50) / (2.00 - 0.50)).clamp(0.0, 1.0),
                &format!("{:.2}x", g.config.spring_speed_scale),
                SliderKind::SpringSpeedScale,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 104.0, w,
                "Magnetic Edge Pull Strength",
                (g.config.magnetic_edge_pull_strength / 2.50).clamp(0.0, 1.0),
                &format!("{}%", (g.config.magnetic_edge_pull_strength * 100.0).round() as i32),
                SliderKind::MagneticPullStrength,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 152.0, w,
                "Snap-Break Distance",
                ((g.config.snap_break_distance_px - 10.0) / (100.0 - 10.0)).clamp(0.0, 1.0),
                &format!("{}px", g.config.snap_break_distance_px.round() as i32),
                SliderKind::SnapBreakDistance,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 200.0, w,
                "Droplet / Ripple Intensity",
                (g.config.droplet_ripple_intensity / 2.00).clamp(0.0, 1.0),
                &format!("{}%", (g.config.droplet_ripple_intensity * 100.0).round() as i32),
                SliderKind::DropletRippleIntensity,
                false,
            );
            y += 264.0;

            y = draw_card_header(dc, r, x, y, "Dreamy Liquid-Blurred Album Background & Visual Polish");
            draw_card_box(dc, rect(x, y, x + w, y + 296.0));
            draw_toggle_row(
                dc, r, g, x, y, w,
                "Dreamy Beat-Reactive Liquid Album Background (Media Notch & Music Tab)",
                g.config.album_liquid_bg_enabled,
                SettingsAction::ToggleAlbumLiquidBg,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 48.0, w,
                "Liquid Album Background Intensity",
                (g.config.album_liquid_bg_intensity / 1.50).clamp(0.0, 1.0),
                &format!("{}%", (g.config.album_liquid_bg_intensity * 100.0).round() as i32),
                SliderKind::AlbumLiquidBgIntensity,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 96.0, w,
                "Specular Rim Highlight Intensity",
                (g.config.specular_rim_intensity / 2.0).clamp(0.0, 1.0),
                &format!("{}%", (g.config.specular_rim_intensity * 100.0).round() as i32),
                SliderKind::SpecularRim,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 144.0, w,
                "Ambient Glow Strength",
                (g.config.ambient_glow_strength / 1.50).clamp(0.0, 1.0),
                &format!("{}%", (g.config.ambient_glow_strength * 100.0).round() as i32),
                SliderKind::AmbientGlow,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 192.0, w,
                "Outer Corner Roundness",
                ((g.config.corner_roundness - 0.65) / (1.35 - 0.65)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.corner_roundness * 100.0).round() as i32),
                SliderKind::CornerRoundness,
                true,
            );

            // Accent Color Override Row (Auto Album Art vs Swatch Presets)
            let ay = y + 240.0;
            draw_text_aligned(dc, &r.f_body, "Accent Tint Override", rect(x + 16.0, ay, x + 210.0, ay + 54.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let auto_sel = matches!(g.config.accent_override, AccentColorMode::AutoAlbumArt);
            let auto_r = rect(x + w - 266.0, ay + 12.0, x + w - 186.0, ay + 42.0);
            fill_rounded(dc, auto_r, 8.0, if auto_sel { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.08) });
            draw_text_aligned(dc, &r.f_small, "Auto", auto_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: auto_r.left, y: auto_r.top, w: 80.0, h: 30.0, action: SettingsAction::SetAccentAuto, slider: None });

            for (si, (_name, rgb)) in ACCENT_PRESETS.iter().enumerate() {
                let cx_s = x + w - 160.0 + si as f32 * 30.0;
                let cy_s = ay + 27.0;
                let sel = g.config.accent_override == AccentColorMode::Custom(*rgb);
                if let Ok(br) = dc.CreateSolidColorBrush(&rgba(rgb[0], rgb[1], rgb[2], 1.0), None) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 10.0, radiusY: 10.0 }, &br);
                }
                if sel {
                    if let Ok(ring) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.96), None) {
                        dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx_s, cy_s), radiusX: 12.5, radiusY: 12.5 }, &ring, 1.8, None);
                    }
                }
                g.hit_boxes.push(HitBox {
                    x: cx_s - 13.0,
                    y: cy_s - 13.0,
                    w: 26.0,
                    h: 26.0,
                    action: SettingsAction::SetAccentCustom(*rgb),
                    slider: None,
                });
            }
            y += 312.0;

            y = draw_card_header(dc, r, x, y, "Media Tab Background Customization · Live Preview");
            let is_custom_bg = matches!(g.config.media_bg_mode, MediaBgMode::CustomColor);
            let bg_card_h = if is_custom_bg { 354.0 } else { 210.0 };
            draw_card_box(dc, rect(x, y, x + w, y + bg_card_h));

            // 1. Live animated Media Tab preview banner
            let prev_r = rect(x + 14.0, y + 12.0, x + w - 14.0, y + 96.0);
            fill_rounded(dc, prev_r, 14.0, rgba(2, 2, 4, 1.0));
            let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            let sample_album = [
                [88.0, 128.0, 224.0],
                [152.0, 92.0, 228.0],
                [58.0, 190.0, 178.0],
                [214.0, 108.0, 166.0],
            ];
            let wp_pal = get_or_spawn_settings_wallpaper_palette();
            if let Some(prev_geom) = crate::render::geometry::create_squircle_rect_path(
                &r.d2d_factory,
                prev_r.left,
                prev_r.top,
                prev_r.right,
                prev_r.bottom,
                14.0,
            )
            .ok()
            {
                let mut layer_p = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: prev_r,
                    geometricMask: std::mem::ManuallyDrop::new(Some(prev_geom.into())),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                dc.PushLayer(&layer_p, None);
                std::mem::ManuallyDrop::drop(&mut layer_p.geometricMask);
                if g.config.album_liquid_bg_enabled {
                    if let Some(pal) = resolve_media_bg_palette(
                        g.config.media_bg_mode,
                        g.config.media_bg_custom_rgb,
                        sample_album,
                        wp_pal,
                    ) {
                        let beat_sim = (0.35 + 0.35 * (anim_s * 3.8).sin().abs()).clamp(0.0, 1.0);
                        draw_media_bg_backdrop_custom(
                            dc,
                            prev_r.left,
                            prev_r.top,
                            prev_r.right - prev_r.left,
                            prev_r.bottom - prev_r.top,
                            pal,
                            1.0,
                            g.config.album_liquid_bg_intensity,
                            anim_s as f64 * 0.65,
                            beat_sim,
                            beat_sim * 0.7,
                        );
                    }
                }
                // Mini simulated album art + track info inside live preview
                let art_r = rect(prev_r.left + 14.0, prev_r.top + 14.0, prev_r.left + 70.0, prev_r.bottom - 14.0);
                fill_rounded(dc, art_r, 10.0, rgba(32, 34, 46, 0.92));
                draw_text_aligned(dc, &r.f_bold, "♫", art_r, rgba(255, 255, 255, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                let mode_tag = match g.config.media_bg_mode {
                    MediaBgMode::AlbumArtAdaptive => "Album Art Adaptive",
                    MediaBgMode::DesktopWallpaperAdaptive => if wp_pal.is_some() { "Desktop Wallpaper Adaptive" } else { "Wallpaper (Sampling...)" },
                    MediaBgMode::Preset(p) => p.label(),
                    MediaBgMode::CustomColor => "Custom OLED Color",
                };
                draw_text_aligned(dc, &r.f_bold, "Blinding Lights · Live Media Preview", rect(art_r.right + 12.0, prev_r.top + 18.0, prev_r.right - 14.0, prev_r.top + 42.0), rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &r.f_small, mode_tag, rect(art_r.right + 12.0, prev_r.top + 42.0, prev_r.right - 14.0, prev_r.top + 64.0), rgba(255, 255, 255, 0.72), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                fill_rounded(dc, rect(art_r.right + 12.0, prev_r.bottom - 18.0, prev_r.right - 14.0, prev_r.bottom - 14.0), 2.0, rgba(255, 255, 255, 0.18));
                fill_rounded(dc, rect(art_r.right + 12.0, prev_r.bottom - 18.0, art_r.right + 150.0, prev_r.bottom - 14.0), 2.0, rgba(255, 255, 255, 0.92));
                dc.PopLayer();
            }
            stroke_rounded(dc, prev_r, 14.0, rgba(255, 255, 255, 0.14), 1.0);

            // 2. Mode selector chips (Album Art | Wallpaper | Mood Preset | Custom Color)
            let my = y + 108.0;
            let m4_w = (w - 46.0) / 4.0;
            let modes: [(&str, bool, MediaBgMode); 4] = [
                ("Album Art", matches!(g.config.media_bg_mode, MediaBgMode::AlbumArtAdaptive), MediaBgMode::AlbumArtAdaptive),
                ("Wallpaper", matches!(g.config.media_bg_mode, MediaBgMode::DesktopWallpaperAdaptive), MediaBgMode::DesktopWallpaperAdaptive),
                ("Mood Presets", matches!(g.config.media_bg_mode, MediaBgMode::Preset(_)), MediaBgMode::Preset(MediaBgPreset::MidnightIndigo)),
                ("Custom Color", is_custom_bg, MediaBgMode::CustomColor),
            ];
            for (mi, (lbl, sel, target_mode)) in modes.into_iter().enumerate() {
                let bx = x + 14.0 + mi as f32 * (m4_w + 6.0);
                let br = rect(bx, my, bx + m4_w, my + 32.0);
                fill_rounded(dc, br, 8.0, if sel { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.07) });
                draw_text_aligned(dc, &r.f_small, lbl, br, rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: m4_w, h: 32.0, action: SettingsAction::SetMediaBgMode(target_mode), slider: None });
            }

            // 3. Curated OLED Mood Presets row
            let py = y + 152.0;
            let p5_w = (w - 52.0) / 5.0;
            for (pi, preset) in MediaBgPreset::ALL.into_iter().enumerate() {
                let px_s = x + 14.0 + pi as f32 * (p5_w + 6.0);
                let pr = rect(px_s, py, px_s + p5_w, py + 40.0);
                let sel = g.config.media_bg_mode == MediaBgMode::Preset(preset);
                fill_rounded(dc, pr, 9.0, if sel { rgba(255, 255, 255, 0.14) } else { rgba(255, 255, 255, 0.05) });
                if sel {
                    stroke_rounded(dc, pr, 9.0, rgba(255, 255, 255, 0.72), 1.3);
                }
                let sw = preset.swatch_rgb();
                if let Ok(br) = dc.CreateSolidColorBrush(&rgba(sw[0], sw[1], sw[2], 1.0), None) {
                    dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(px_s + 14.0, py + 20.0), radiusX: 6.5, radiusY: 6.5 }, &br);
                }
                draw_text_aligned(dc, &r.f_small, preset.label(), rect(px_s + 24.0, py, pr.right - 4.0, pr.bottom), rgba(244, 244, 248, 0.94), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                g.hit_boxes.push(HitBox { x: pr.left, y: pr.top, w: p5_w, h: 40.0, action: SettingsAction::SetMediaBgMode(MediaBgMode::Preset(preset)), slider: None });
            }

            // 4. Custom R/G/B picker + hex readout (when CustomColor selected)
            if is_custom_bg {
                let cy_row = y + 204.0;
                draw_row_divider(dc, x, cy_row, w);
                let [cr, cg, cb] = g.config.media_bg_custom_rgb;
                let hex_str = format!("#{:02X}{:02X}{:02X}", cr, cg, cb);
                draw_text_aligned(dc, &r.f_body, "Custom Color Swatches", rect(x + 16.0, cy_row + 4.0, x + 210.0, cy_row + 42.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                for (si, (_nm, rgb)) in ACCENT_PRESETS.iter().enumerate() {
                    let sx = x + w - 246.0 + si as f32 * 30.0;
                    let sy = cy_row + 23.0;
                    if let Ok(br) = dc.CreateSolidColorBrush(&rgba(rgb[0], rgb[1], rgb[2], 1.0), None) {
                        dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(sx, sy), radiusX: 9.5, radiusY: 9.5 }, &br);
                    }
                    g.hit_boxes.push(HitBox { x: sx - 13.0, y: sy - 13.0, w: 26.0, h: 26.0, action: SettingsAction::SetMediaBgCustomRgb(*rgb), slider: None });
                }
                let hx_r = rect(x + w - 92.0, cy_row + 10.0, x + w - 14.0, cy_row + 36.0);
                fill_rounded(dc, hx_r, 7.0, rgba(cr, cg, cb, 0.85));
                draw_text_aligned(dc, &r.f_small, &hex_str, hx_r, rgba(255, 255, 255, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);

                draw_slider_row(dc, r, g, x, cy_row + 44.0, w, "Red Channel", cr as f32 / 255.0, &cr.to_string(), SliderKind::MediaBgCustomR, true);
                draw_slider_row(dc, r, g, x, cy_row + 82.0, w, "Green Channel", cg as f32 / 255.0, &cg.to_string(), SliderKind::MediaBgCustomG, true);
                draw_slider_row(dc, r, g, x, cy_row + 120.0, w, "Blue Channel", cb as f32 / 255.0, &cb.to_string(), SliderKind::MediaBgCustomB, false);
            }
            y += bg_card_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Wave 3 Visual Craftsmanship & Interactions");
            draw_card_box(dc, rect(x, y, x + w, y + 192.0));
            draw_toggle_row(
                dc, r, g, x, y, w,
                "Gooey / Metaball Liquid Merge for Sub-Notch Pills",
                g.config.gooey_liquid_merge_enabled,
                SettingsAction::ToggleGooeyLiquidMerge,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 48.0, w,
                "Beat-Reactive Ambient Album Art Glow (WASAPI Bass)",
                g.config.beat_reactive_glow_enabled,
                SettingsAction::ToggleBeatReactiveGlow,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 96.0, w,
                "Animated Dock Tab Micro-Icons",
                g.config.animated_tab_icons_enabled,
                SettingsAction::ToggleAnimatedTabIcons,
                true,
            );
            draw_toggle_row(
                dc, r, g, x, y + 144.0, w,
                "Magnetic Hover Attraction on Notch Buttons",
                g.config.magnetic_hover_buttons_enabled,
                SettingsAction::ToggleMagneticHoverButtons,
                false,
            );
            y += 208.0;
        }
        SettingsSection::Pages => {
            y = draw_card_header(dc, r, x, y, "Modular Pages & Hover Icon Dock Order");
            let pages_snap = g.config.pages.clone();
            let row_h = 56.0;
            let card_h = pages_snap.len() as f32 * row_h + 52.0;
            draw_card_box(dc, rect(x, y, x + w, y + card_h));

            for (idx, pc) in pages_snap.iter().enumerate() {
                let ry = y + idx as f32 * row_h;
                draw_text_aligned(
                    dc,
                    &r.f_bold,
                    pc.id.label(),
                    rect(x + 16.0, ry + 6.0, x + w - 165.0, ry + 26.0),
                    rgba(244, 244, 248, if pc.enabled { 1.0 } else { 0.45 }),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    pc.id.description(),
                    rect(x + 16.0, ry + 27.0, x + w - 165.0, ry + 48.0),
                    rgba(155, 162, 182, if pc.enabled { 0.92 } else { 0.45 }),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );

                // Reorder Up / Down buttons
                let up_r = rect(x + w - 148.0, ry + 14.0, x + w - 116.0, ry + 42.0);
                let dn_r = rect(x + w - 110.0, ry + 14.0, x + w - 78.0, ry + 42.0);
                fill_rounded(dc, up_r, 7.0, rgba(255, 255, 255, if idx > 0 { 0.10 } else { 0.03 }));
                fill_rounded(dc, dn_r, 7.0, rgba(255, 255, 255, if idx + 1 < pages_snap.len() { 0.10 } else { 0.03 }));
                draw_text_aligned(dc, &r.f_small, "▲", up_r, rgba(255, 255, 255, if idx > 0 { 0.9 } else { 0.25 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                draw_text_aligned(dc, &r.f_small, "▼", dn_r, rgba(255, 255, 255, if idx + 1 < pages_snap.len() { 0.9 } else { 0.25 }), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                if idx > 0 {
                    g.hit_boxes.push(HitBox { x: up_r.left, y: up_r.top, w: 32.0, h: 28.0, action: SettingsAction::MovePageOrder(idx, -1), slider: None });
                }
                if idx + 1 < pages_snap.len() {
                    g.hit_boxes.push(HitBox { x: dn_r.left, y: dn_r.top, w: 32.0, h: 28.0, action: SettingsAction::MovePageOrder(idx, 1), slider: None });
                }

                // Enable/Disable switch
                let sw_x = x + w - 58.0;
                let sw_y = ry + 16.0;
                let sw_r = rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0);
                fill_rounded(dc, sw_r, 12.0, if pc.enabled { rgba(52, 199, 89, 1.0) } else { rgba(58, 61, 74, 1.0) });
                let knob_x = if pc.enabled { sw_x + 20.0 } else { sw_x + 2.0 };
                fill_rounded(dc, rect(knob_x, sw_y + 2.0, knob_x + 20.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
                g.hit_boxes.push(HitBox { x: sw_x - 6.0, y: ry + 4.0, w: 62.0, h: row_h - 8.0, action: SettingsAction::TogglePageEnabled(pc.id), slider: None });

                draw_row_divider(dc, x, ry + row_h, w);
            }

            let rst_y = y + pages_snap.len() as f32 * row_h;
            draw_button_row(dc, r, g, x, rst_y + 3.0, w, "Restore Default Page Order & Enable All", "Reset Pages", SettingsAction::ResetPageOrder, false);
            y += card_h + 16.0;
        }
        SettingsSection::MusicLyrics => {
            y = draw_card_header(dc, r, x, y, "Media Player & Audio Visualizer");
            draw_card_box(dc, rect(x, y, x + w, y + 144.0));
            draw_toggle_row(dc, r, g, x, y, w, "Real-Time Audio Visualizer Bars (WASAPI Loopback)", g.config.visualizer_enabled, SettingsAction::ToggleVisualizerEnabled, true);
            draw_slider_row(
                dc, r, g, x, y + 48.0, w,
                "Visualizer Sensitivity",
                ((g.config.visualizer_sensitivity - 0.30) / (2.50 - 0.30)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.visualizer_sensitivity * 100.0).round() as i32),
                SliderKind::VisualizerSensitivity,
                true,
            );
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Enable Synced Lyrics Mode (Floating Lyrics Pill + Split View)", g.config.lyrics_mode, SettingsAction::ToggleLyricsDefault, false);
            y += 160.0;

            let anim_s = (crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32) / 1000.0;
            y = draw_card_header(
                dc,
                r,
                x,
                y,
                "Floating Collapsed Lyrics Pill Style · Live Animated Gallery",
            );
            let cols = 2usize;
            let rows = 3usize;
            let pad_x = 12.0_f32;
            let pad_y = 12.0_f32;
            let gap_x = 10.0_f32;
            let gap_y = 10.0_f32;
            let cw = (w - pad_x * 2.0 - gap_x) / cols as f32;
            let ch = 84.0_f32;
            let box_h = pad_y * 2.0 + rows as f32 * ch + (rows as f32 - 1.0) * gap_y;
            draw_card_box(dc, rect(x, y, x + w, y + box_h));
            let lines = [
                "Waiting for a ride in the dark",
                "The city never sleeps tonight",
            ];
            for (idx, st) in FloatingLyricsStyle::ALL.into_iter().enumerate() {
                let col = idx % cols;
                let row = idx / cols;
                let cx0 = x + pad_x + col as f32 * (cw + gap_x);
                let cy0 = y + pad_y + row as f32 * (ch + gap_y);
                let card_r = rect(cx0, cy0, cx0 + cw, cy0 + ch);
                let sel = g.config.floating_lyrics_style == st;
                fill_rounded(
                    dc,
                    card_r,
                    10.0,
                    if sel {
                        rgba(10, 132, 255, 0.16)
                    } else {
                        rgba(255, 255, 255, 0.035)
                    },
                );
                stroke_rounded(
                    dc,
                    card_r,
                    10.0,
                    if sel {
                        rgba(10, 132, 255, 0.90)
                    } else {
                        rgba(255, 255, 255, 0.09)
                    },
                    if sel { 1.4 } else { 1.0 },
                );
                draw_text_aligned(
                    dc,
                    &r.f_bold,
                    st.label(),
                    rect(cx0 + 10.0, cy0 + 6.0, cx0 + cw - 72.0, cy0 + 24.0),
                    rgba(255, 255, 255, 0.96),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                if sel {
                    let bdg = rect(cx0 + cw - 66.0, cy0 + 6.0, cx0 + cw - 8.0, cy0 + 24.0);
                    fill_rounded(dc, bdg, 6.0, rgba(10, 132, 255, 0.90));
                    draw_text_aligned(dc, &r.f_small, "Selected", bdg, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                }
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    st.subtitle(),
                    rect(cx0 + 10.0, cy0 + 22.0, cx0 + cw - 10.0, cy0 + 38.0),
                    rgba(156, 164, 184, 0.92),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );

                // Live animated Floating Lyrics mini-pill inside card
                let pr = rect(cx0 + 10.0, cy0 + 42.0, cx0 + cw - 10.0, cy0 + 74.0);
                fill_rounded(dc, pr, 16.0, rgba(0, 0, 0, 1.0));
                stroke_rounded(dc, pr, 16.0, rgba(255, 255, 255, 0.16), 0.9);
                let art_r = rect(pr.left + 8.0, pr.top + 6.0, pr.left + 28.0, pr.top + 26.0);
                fill_rounded(dc, art_r, 5.0, rgba(99, 102, 241, 0.90));
                fill_rounded(dc, rect(art_r.left + 4.0, art_r.top + 4.0, art_r.right - 4.0, art_r.bottom - 4.0), 3.0, rgba(236, 72, 153, 0.72));
                // Mini spectrum bars on right
                for b in 0..4usize {
                    let bh = 4.0 + 10.0 * ((anim_s * 6.5 + b as f32 * 1.3 + idx as f32).sin().abs());
                    let bx = pr.right - 26.0 + b as f32 * 4.2;
                    fill_rounded(dc, rect(bx, pr.bottom - 9.0 - bh, bx + 2.4, pr.bottom - 9.0), 1.2, rgba(129, 140, 248, 0.95));
                }

                let cycle = (anim_s + idx as f32 * 0.25) % 2.4;
                let lt = (cycle / 0.45).clamp(0.0, 1.0);
                let prog = (cycle / 1.90).clamp(0.0, 1.0);
                let line_i = ((anim_s / 2.4) as usize + idx) % 2;
                let prev_i = (line_i + 1) % 2;
                let tx_r = rect(art_r.right + 8.0, pr.top + 2.0, pr.right - 32.0, pr.bottom - 2.0);
                dc.PushAxisAlignedClip(&tx_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                draw_floating_lyrics_styled(
                    &r.dwrite,
                    dc,
                    &r.f_bold,
                    &r.f_pixel,
                    tx_r,
                    lines[line_i],
                    lines[prev_i],
                    st,
                    lt,
                    prog,
                    cycle,
                    1.0,
                    (0.51, 0.55, 0.97),
                );
                dc.PopAxisAlignedClip();

                g.hit_boxes.push(HitBox {
                    x: card_r.left,
                    y: card_r.top,
                    w: cw,
                    h: ch,
                    action: SettingsAction::SetFloatingLyricsStyle(st),
                    slider: None,
                });
            }
            y += box_h + 16.0;

            y = draw_card_header(dc, r, x, y, "Track Change Toast & Lyrics Typography");
            draw_card_box(dc, rect(x, y, x + w, y + 194.0));
            draw_toggle_row(dc, r, g, x, y, w, "Bouncy Track Change Toast When Hidden (Lyrics OFF)", g.config.track_change_toast_enabled, SettingsAction::ToggleTrackChangeToast, true);
            draw_stepper_row(
                dc, r, g, x, y + 48.0, w,
                "Track Change Toast Duration",
                &format!("{:.1}s", g.config.track_change_toast_secs),
                SettingsAction::AdjustTrackChangeSecs(-0.5),
                SettingsAction::AdjustTrackChangeSecs(0.5),
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 96.0, w,
                "Synced Lyrics Font Size",
                ((g.config.lyrics_font_scale - 0.75) / (1.50 - 0.75)).clamp(0.0, 1.0),
                &format!("{}%", (g.config.lyrics_font_scale * 100.0).round() as i32),
                SliderKind::LyricsFontScale,
                true,
            );
            draw_slider_row(
                dc, r, g, x, y + 144.0, w,
                "Floating Lyrics Pill Max Width",
                ((g.config.float_lyrics_max_width - 320.0) / (720.0 - 320.0)).clamp(0.0, 1.0),
                &format!("{}px", g.config.float_lyrics_max_width.round() as i32),
                SliderKind::FloatLyricsMaxW,
                false,
            );
            y += 210.0;

            y = draw_card_header(dc, r, x, y, "Ambient Focus Sounds & Custom Loop Track");
            draw_card_box(dc, rect(x, y, x + w, y + 186.0));
            for (idx, fp) in FocusSoundKind::ALL.iter().enumerate() {
                let (row, col, cols) = if idx < 5 {
                    (0usize, idx, 5usize)
                } else {
                    (1usize, idx - 5, 4usize)
                };
                let fw = (w - 24.0 - 5.0 * (cols as f32 - 1.0)) / cols as f32;
                let bx = x + 12.0 + col as f32 * (fw + 5.0);
                let by = y + 10.0 + row as f32 * 34.0;
                let br = rect(bx, by, bx + fw, by + 29.0);
                let sel = !g.config.focus_custom_audio_enabled && g.config.focus_sound_preset == *fp;
                fill_rounded(dc, br, 8.0, if sel { rgba(50, 215, 75, 0.75) } else { rgba(255, 255, 255, 0.06) });
                draw_text_aligned(dc, &r.f_small, fp.label(), br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: fw, h: 29.0, action: SettingsAction::SetFocusPreset(*fp), slider: None });
            }
            draw_row_divider(dc, x, y + 82.0, w);
            let cust_fname = if g.config.focus_custom_audio_path.trim().is_empty() {
                "No custom audio file selected (.wav / .mp3 / .ogg)".to_string()
            } else {
                std::path::Path::new(&g.config.focus_custom_audio_path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Custom Track")
                    .to_string()
            };
            draw_button_row(dc, r, g, x, y + 86.0, w, &format!("Custom Loop: {cust_fname}"), "Pick Audio...", SettingsAction::PickFocusAudioFile, true);
            if !g.config.focus_custom_audio_path.trim().is_empty() {
                draw_toggle_row(dc, r, g, x, y + 132.0, w - 90.0, "Use Custom Looping Audio File", g.config.focus_custom_audio_enabled, SettingsAction::ToggleFocusCustomAudio, false);
                let clr_r = rect(x + w - 82.0, y + 142.0, x + w - 16.0, y + 170.0);
                fill_rounded(dc, clr_r, 7.0, rgba(239, 68, 68, 0.25));
                draw_text_aligned(dc, &r.f_small, "Clear", clr_r, rgba(254, 202, 202, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: clr_r.left, y: clr_r.top, w: 66.0, h: 28.0, action: SettingsAction::ClearFocusAudioFile, slider: None });
            } else {
                draw_text_aligned(dc, &r.f_small, "Supports 48kHz seamless equal-power looping WAV, MP3, M4A, or FLAC files.", rect(x + 16.0, y + 136.0, x + w - 16.0, y + 172.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            }
            y += 202.0;
        }
        SettingsSection::Ai => {
            y = draw_card_header(dc, r, x, y, "Gemini API Credentials (Windows DPAPI Protected)");
            draw_card_box(dc, rect(x, y, x + w, y + 114.0));

            let key_focused = g.focused == EditField::ApiKey;
            let key_r = rect(x + 16.0, y + 14.0, x + w - 170.0, y + 48.0);
            fill_rounded(dc, key_r, 8.0, rgba(12, 14, 20, 1.0));
            stroke_rounded(dc, key_r, 8.0, if key_focused { rgba(10, 132, 255, 0.9) } else { rgba(255, 255, 255, 0.12) }, 1.2);

            let key_disp = if g.api_key.is_empty() {
                if key_focused { "|".into() } else { "Click here to type or Paste Gemini API Key...".into() }
            } else if g.show_key || key_focused {
                if key_focused { format!("{}|", g.api_key) } else { g.api_key.clone() }
            } else {
                format!("••••••••••••{}", &g.api_key[g.api_key.len().saturating_sub(4)..])
            };
            draw_text_aligned(
                dc, &r.f_mono, &key_disp,
                rect(key_r.left + 10.0, key_r.top, key_r.right - 10.0, key_r.bottom),
                if g.api_key.is_empty() && !key_focused { rgba(130, 136, 154, 1.0) } else { rgba(255, 255, 255, 1.0) },
                DWRITE_TEXT_ALIGNMENT_LEADING, true,
            );
            g.hit_boxes.push(HitBox { x: key_r.left, y: key_r.top, w: key_r.right - key_r.left, h: 34.0, action: SettingsAction::FocusField(EditField::ApiKey), slider: None });

            for (bx, bw, lbl, act, bg) in [
                (x + w - 160.0, 68.0, "Paste", SettingsAction::PasteApiKey, rgba(255, 255, 255, 0.10)),
                (x + w - 84.0, 68.0, "Clear", SettingsAction::ClearApiKey, rgba(239, 68, 68, 0.22)),
            ] {
                let br = rect(bx, y + 14.0, bx + bw, y + 48.0);
                fill_rounded(dc, br, 8.0, bg);
                draw_text_aligned(dc, &r.f_small, lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: bx, y: y + 14.0, w: bw, h: 34.0, action: act, slider: None });
            }

            draw_toggle_row(dc, r, g, x, y + 60.0, w, "Reveal Plaintext Key in Editor", g.show_key, SettingsAction::ToggleShowKey, false);
            y += 130.0;

            // Live Paginated Models Grid (NO 6-item cap) + Custom Model Input
            let models = g.config.effective_models();
            let hdr_y = y;
            let hdr_title = format!("Live Gemini Models ({} Discovered, Newest First)", models.len());
            y = draw_card_header(dc, r, x, y, &hdr_title);
            let ref_r = rect(x + w - 134.0, hdr_y - 2.0, x + w, hdr_y + 20.0);
            fill_rounded(dc, ref_r, 6.0, rgba(94, 92, 230, 0.28));
            let ref_lbl = if g.models_busy { "Refreshing..." } else { "↻ Refresh All Models" };
            draw_text_aligned(dc, &r.f_small, ref_lbl, ref_r, rgba(224, 224, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: ref_r.left, y: ref_r.top, w: 134.0, h: 22.0, action: SettingsAction::RefreshModels, slider: None });

            let m_rows = ((models.len() + 1) / 2).max(1);
            let m_grid_h = m_rows as f32 * 34.0 + 16.0;
            let custom_row_h = 54.0;
            let card_h = m_grid_h + custom_row_h;
            draw_card_box(dc, rect(x, y, x + w, y + card_h));

            let mw = (w - 30.0) / 2.0;
            for (idx, m) in models.into_iter().enumerate() {
                let row = idx / 2;
                let col = idx % 2;
                let bx = x + 12.0 + col as f32 * (mw + 6.0);
                let by = y + 10.0 + row as f32 * 34.0;
                let br = rect(bx, by, bx + mw, by + 28.0);
                let sel = g.config.ai_model == m;
                fill_rounded(dc, br, 8.0, if sel { rgba(94, 92, 230, 0.88) } else { rgba(255, 255, 255, 0.06) });
                let lbl = if sel { format!("✓ {m}") } else { m.clone() };
                draw_text_aligned(dc, &r.f_small, &lbl, rect(br.left + 8.0, br.top, br.right - 8.0, br.bottom), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: mw, h: 28.0, action: SettingsAction::SetModelName(m), slider: None });
            }

            let cm_y = y + m_grid_h + 6.0;
            draw_row_divider(dc, x, cm_y - 6.0, w);
            draw_text_aligned(dc, &r.f_small, "Custom Model ID:", rect(x + 14.0, cm_y, x + 136.0, cm_y + 34.0), rgba(185, 192, 210, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let cm_focused = g.focused == EditField::CustomModel;
            let cm_r = rect(x + 138.0, cm_y + 2.0, x + w - 108.0, cm_y + 32.0);
            fill_rounded(dc, cm_r, 8.0, rgba(12, 14, 20, 1.0));
            stroke_rounded(dc, cm_r, 8.0, if cm_focused { rgba(10, 132, 255, 0.9) } else { rgba(255, 255, 255, 0.12) }, 1.1);
            let cm_disp = if cm_focused {
                format!("{}|", g.custom_model_buf)
            } else if g.custom_model_buf.is_empty() {
                "Type any custom model id (e.g. gemini-4-neon)...".into()
            } else {
                g.custom_model_buf.clone()
            };
            draw_text_aligned(dc, &r.f_mono, &cm_disp, rect(cm_r.left + 8.0, cm_r.top, cm_r.right - 8.0, cm_r.bottom), rgba(255, 255, 255, 0.95), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            g.hit_boxes.push(HitBox { x: cm_r.left, y: cm_r.top, w: cm_r.right - cm_r.left, h: 30.0, action: SettingsAction::FocusField(EditField::CustomModel), slider: None });

            let set_r = rect(x + w - 98.0, cm_y + 2.0, x + w - 14.0, cm_y + 32.0);
            fill_rounded(dc, set_r, 8.0, rgba(10, 132, 255, 0.80));
            draw_text_aligned(dc, &r.f_small, "Use Model", set_r, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: set_r.left, y: set_r.top, w: 84.0, h: 30.0, action: SettingsAction::ApplyCustomModel, slider: None });
            y += card_h + 16.0;

            // Search Grounding, Auto-Fallback & Customizable Personas
            y = draw_card_header(dc, r, x, y, "Reliability, Web Grounding & Personas");
            let p_card_h = 204.0;
            draw_card_box(dc, rect(x, y, x + w, y + p_card_h));
            draw_toggle_row(dc, r, g, x, y, w, "Auto-Fallback to Working Model on Quota / Busy (429 / 503)", g.config.ai_auto_fallback, SettingsAction::ToggleAutoFallbackSetting, true);
            draw_toggle_row(dc, r, g, x, y + 46.0, w, "Enable Google Search Grounding (Web) by Default", g.config.ai_web_search, SettingsAction::ToggleWebSearchSetting, true);

            let ps_y = y + 102.0;
            let personas = g.config.ai_personas.clone();
            let pw_p = (w - 36.0) / (personas.len().max(1) as f32);
            for (pi, p) in personas.into_iter().enumerate() {
                let bx = x + 12.0 + pi as f32 * (pw_p + 3.0);
                let br = rect(bx, ps_y, bx + pw_p, ps_y + 28.0);
                let active = g.config.ai_active_persona == p.id;
                fill_rounded(dc, br, 8.0, if active { rgba(94, 92, 230, 0.86) } else { rgba(255, 255, 255, 0.06) });
                draw_text_aligned(dc, &r.f_small, &p.name, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: pw_p, h: 28.0, action: SettingsAction::SelectPersona(p.id), slider: None });
            }

            let inst_y = ps_y + 38.0;
            let inst_focused = g.focused == EditField::PersonaInstruction;
            let inst_r = rect(x + 12.0, inst_y, x + w - 12.0, y + p_card_h - 12.0);
            fill_rounded(dc, inst_r, 8.0, rgba(12, 14, 20, 1.0));
            stroke_rounded(dc, inst_r, 8.0, if inst_focused { rgba(10, 132, 255, 0.9) } else { rgba(255, 255, 255, 0.12) }, 1.1);
            let inst_disp = if g.persona_inst_buf.is_empty() {
                if inst_focused { "|".into() } else { "(Optional) Click to edit systemInstruction for selected persona...".into() }
            } else if inst_focused {
                format!("{}|", g.persona_inst_buf)
            } else {
                g.persona_inst_buf.clone()
            };
            draw_text_aligned(
                dc,
                &r.f_small,
                &inst_disp,
                rect(inst_r.left + 8.0, inst_r.top + 6.0, inst_r.right - 8.0, inst_r.bottom - 6.0),
                if g.persona_inst_buf.is_empty() && !inst_focused { rgba(130, 136, 154, 1.0) } else { rgba(235, 240, 250, 0.95) },
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
            );
            g.hit_boxes.push(HitBox { x: inst_r.left, y: inst_r.top, w: inst_r.right - inst_r.left, h: inst_r.bottom - inst_r.top, action: SettingsAction::FocusField(EditField::PersonaInstruction), slider: None });
            y += p_card_h + 16.0;

            // Neural Read Aloud (Arabic + English TTS)
            y = draw_card_header(dc, r, x, y, "Neural Read Aloud (Arabic & English Auto-Detected)");
            draw_card_box(dc, rect(x, y, x + w, y + 54.0));
            let vw3 = (w - 36.0) / 3.0;
            for (idx, vp) in TtsVoicePref::ALL.iter().enumerate() {
                let bx = x + 12.0 + idx as f32 * (vw3 + 6.0);
                let br = rect(bx, y + 10.0, bx + vw3, y + 44.0);
                let active = g.config.tts_voice_pref == *vp;
                fill_rounded(dc, br, 8.0, if active { rgba(94, 92, 230, 0.86) } else { rgba(255, 255, 255, 0.06) });
                draw_text_aligned(dc, &r.f_small, vp.label(), br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: vw3, h: 34.0, action: SettingsAction::SetTtsVoicePref(*vp), slider: None });
            }
            y += 68.0;

            // Hotkeys & Instant Actions Card
            y = draw_card_header(dc, r, x, y, "Global Hotkeys & Instant Actions");
            draw_card_box(dc, rect(x, y, x + w, y + 466.0));
            draw_hotkey_row(dc, r, g, x, y, w, "Ask Gemini Hotkey", g.config.ai_hotkey.display_string(), g.recording == RecordTarget::AiHotkey, SettingsAction::StartRecordHotkey(RecordTarget::AiHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 46.0, w, "Snip Screen to AI Hotkey", g.config.snip_hotkey.display_string(), g.recording == RecordTarget::SnipHotkey, SettingsAction::StartRecordHotkey(RecordTarget::SnipHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 92.0, w, "Screen OCR Hotkey (AR + EN)", g.config.ocr_hotkey.display_string(), g.recording == RecordTarget::OcrHotkey, SettingsAction::StartRecordHotkey(RecordTarget::OcrHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 138.0, w, "Instant AI Action on Selection Hotkey", g.config.ai_quick_action_hotkey.display_string(), g.recording == RecordTarget::QuickAiHotkey, SettingsAction::StartRecordHotkey(RecordTarget::QuickAiHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 184.0, w, "Open Recorder Studio Hotkey", g.config.recorder_hotkey.display_string(), g.recording == RecordTarget::RecorderHotkey, SettingsAction::StartRecordHotkey(RecordTarget::RecorderHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 230.0, w, "Global Voice Dictation Hotkey (AR + EN)", g.config.dictation_hotkey.display_string(), g.recording == RecordTarget::DictationHotkey, SettingsAction::StartRecordHotkey(RecordTarget::DictationHotkey), true);
            draw_hotkey_row(dc, r, g, x, y + 276.0, w, "Instant AR <-> EN Translator Pill Hotkey", g.config.translate_hotkey.display_string(), g.recording == RecordTarget::TranslateHotkey, SettingsAction::StartRecordHotkey(RecordTarget::TranslateHotkey), true);
            draw_toggle_row(dc, r, g, x, y + 322.0, w, "Voice Dictation Hold-to-Talk Mode (release finishes)", g.config.dictation_hold_mode, SettingsAction::ToggleDictationHoldMode, true);
            draw_button_row(dc, r, g, x, y + 370.0, w, "Instant AI Default Action Mode", g.config.ai_quick_action_mode.label(), SettingsAction::CycleQuickAiMode, true);
            draw_button_row(dc, r, g, x, y + 416.0, w, "Restore Default Shortcuts", "Reset Hotkeys", SettingsAction::ResetHotkeys, false);
            y += 482.0;

            // Screen Region OCR Settings Card
            y = draw_card_header(dc, r, x, y, "Screen Region OCR (High-DPI Preprocessing + AI Vision)");
            draw_card_box(dc, rect(x, y, x + w, y + 144.0));
            draw_button_row(dc, r, g, x, y, w, "Screen OCR Language Mode", g.config.ocr_language.label(), SettingsAction::CycleOcrLanguage, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Use Gemini Vision for Screen OCR (Ultra-Accurate)", g.config.ocr_use_gemini_vision, SettingsAction::ToggleOcrGeminiVision, true);
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Auto Gemini Vision Fallback When Offline OCR Fails", g.config.ocr_vision_fallback, SettingsAction::ToggleOcrVisionFallback, false);
            y += 160.0;
        }
        SettingsSection::Prayer => {
            y = draw_card_header(dc, r, x, y, "Egypt City Preset (Egyptian General Authority of Survey 19.5°/17.5°)");
            draw_card_box(dc, rect(x, y, x + w, y + 54.0));
            let cw = (w - 36.0) / 5.0;
            for (idx, preset) in EGYPT_CITY_PRESETS.iter().enumerate() {
                let short = preset.name.split(',').next().unwrap_or(preset.name);
                let bx = x + 12.0 + idx as f32 * (cw + 3.0);
                let br = rect(bx, y + 10.0, bx + cw, y + 44.0);
                let sel = g.config.prayer.city == preset.name;
                fill_rounded(dc, br, 8.0, if sel { rgba(48, 209, 88, 0.30) } else { rgba(255, 255, 255, 0.06) });
                if sel { stroke_rounded(dc, br, 8.0, rgba(48, 209, 88, 0.7), 1.0); }
                draw_text_aligned(dc, &r.f_small, short, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: bx, y: br.top, w: cw, h: 34.0, action: SettingsAction::SelectCityPreset(idx), slider: None });
            }
            y += 68.0;

            y = draw_card_header(dc, r, x, y, "Coordinates & Notifications");
            draw_card_box(dc, rect(x, y, x + w, y + 198.0));
            draw_coord_inputs(dc, r, g, x, y, w);
            draw_toggle_row(dc, r, g, x, y + 54.0, w, "Show Non-Intrusive Prayer Arrival Reminders", g.config.prayer.reminders_enabled, SettingsAction::TogglePrayerReminders, true);
            draw_toggle_row(dc, r, g, x, y + 102.0, w, "Play Soft Chime When Prayer Time Arrives", g.config.prayer.chime_enabled, SettingsAction::TogglePrayerChime, true);
            draw_toggle_row(dc, r, g, x, y + 150.0, w, "Show Next Prayer Countdown in Collapsed Pill", g.config.show_prayer_in_idle_pill, SettingsAction::TogglePrayerIdlePill, false);
            y += 210.0;
        }
        SettingsSection::ShelfClipboard => {
            y = draw_card_header(dc, r, x, y, "Smart Clipboard Intelligence, Quick Look & File Shelf");
            draw_card_box(dc, rect(x, y, x + w, y + 128.0));
            draw_toggle_row(dc, r, g, x, y, w, "Monitor Windows Clipboard History (Smart Color / Math / URL / JSON / Paths)", g.config.clipboard_history_enabled, SettingsAction::ToggleClipboardHistory, true);
            draw_text_aligned(
                dc, &r.f_small,
                "Smart Clipboard detects Colors (#HEX/RGB/HSL with live swatches & converters), Math/Unit conversions, URLs, JSON/Code, and local Paths. Press Space or double-click any item for Quick Look preview.",
                rect(x + 16.0, y + 54.0, x + w - 16.0, y + 120.0),
                rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, false,
            );
            y += 144.0;

            y = draw_card_header(dc, r, x, y, "Smart Shelf Auto-Clean (Pin Protected)");
            draw_card_box(dc, rect(x, y, x + w, y + 114.0));
            let clean_lbl = if g.config.shelf_auto_clean_mins == 0 {
                "Auto-Clean Temporary Items: Off (Pinned items always kept)".to_string()
            } else {
                format!("Auto-Clean Temporary Items: Every {} min (Pinned items protected)", g.config.shelf_auto_clean_mins)
            };
            draw_text_aligned(dc, &r.f_small, &clean_lbl, rect(x + 16.0, y + 10.0, x + w - 16.0, y + 32.0), rgba(212, 214, 224, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let presets: [(&str, u32); 4] = [("Off", 0), ("1h", 60), ("6h", 360), ("24h", 1440)];
            let pw_b = 58.0;
            for (idx, (lbl, mins)) in presets.iter().enumerate() {
                let bx = x + 16.0 + idx as f32 * (pw_b + 8.0);
                let br = rect(bx, y + 40.0, bx + pw_b, y + 72.0);
                let active = g.config.shelf_auto_clean_mins == *mins;
                fill_rounded(dc, br, 8.0, if active { rgba(10, 132, 255, 0.88) } else { rgba(255, 255, 255, 0.08) });
                draw_text_aligned(dc, &r.f_small, lbl, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: pw_b, h: 32.0, action: SettingsAction::SetShelfAutoCleanMins(*mins), slider: None });
            }
            let cust_x = x + 16.0 + 4.0 * (pw_b + 8.0) + 12.0;
            let cust_box = rect(cust_x, y + 40.0, x + w - 98.0, y + 72.0);
            let cust_foc = g.focused == EditField::ShelfCleanCustom;
            fill_rounded(dc, cust_box, 7.0, rgba(12, 14, 20, 1.0));
            stroke_rounded(dc, cust_box, 7.0, if cust_foc { rgba(10, 132, 255, 0.9) } else { rgba(255, 255, 255, 0.14) }, 1.0);
            let cust_disp = if cust_foc { format!("{}|", g.shelf_clean_buf) } else { g.shelf_clean_buf.clone() };
            draw_text_aligned(dc, &r.f_mono, &cust_disp, rect(cust_box.left + 8.0, cust_box.top, cust_box.right - 8.0, cust_box.bottom), rgba(244, 244, 248, 0.96), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            g.hit_boxes.push(HitBox { x: cust_box.left, y: cust_box.top, w: (cust_box.right - cust_box.left).max(40.0), h: 32.0, action: SettingsAction::FocusField(EditField::ShelfCleanCustom), slider: None });
            let app_r = rect(x + w - 90.0, y + 40.0, x + w - 16.0, y + 72.0);
            fill_rounded(dc, app_r, 8.0, rgba(52, 211, 153, 0.24));
            draw_text_aligned(dc, &r.f_small, "Apply", app_r, rgba(167, 243, 208, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: app_r.left, y: app_r.top, w: 74.0, h: 32.0, action: SettingsAction::ApplyShelfCleanCustom, slider: None });
            draw_text_aligned(dc, &r.f_small, "Custom example: 45m, 2h, or raw minutes (e.g. 90). Hover any Shelf item to Pin/Unpin.", rect(x + 16.0, y + 80.0, x + w - 16.0, y + 106.0), rgba(155, 162, 180, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            y += 130.0;

            y = draw_card_header(dc, r, x, y, "Screen & Video Recorder Studio Defaults");
            draw_card_box(dc, rect(x, y, x + w, y + 528.0));
            draw_button_row(dc, r, g, x, y, w, "Default Capture Target", g.config.recorder.target.label(), SettingsAction::CycleRecTarget, true);
            draw_button_row(dc, r, g, x, y + 48.0, w, "Output Resolution (HALFTONE Scaled)", g.config.recorder.resolution.detail_label(), SettingsAction::CycleRecResolution, true);
            draw_button_row(dc, r, g, x, y + 96.0, w, "Frame Rate (FPS)", &format!("{} FPS", g.config.recorder.fps.value()), SettingsAction::CycleRecFps, true);
            draw_button_row(dc, r, g, x, y + 144.0, w, "Video Format", g.config.recorder.format.label(), SettingsAction::CycleRecFormat, true);
            draw_button_row(dc, r, g, x, y + 192.0, w, "Bitrate / Quality Preset", g.config.recorder.quality.label(), SettingsAction::CycleRecQuality, true);
            draw_toggle_row(dc, r, g, x, y + 240.0, w, "Show Mouse Cursor in Capture", g.config.recorder.show_cursor, SettingsAction::ToggleRecCursor, true);
            draw_toggle_row(dc, r, g, x, y + 288.0, w, "Record System Audio (WASAPI Loopback)", g.config.recorder.record_system_audio, SettingsAction::ToggleRecSysAudio, true);
            draw_toggle_row(dc, r, g, x, y + 336.0, w, "Record Microphone Audio (Mixed with System Audio)", g.config.recorder.record_mic_audio, SettingsAction::ToggleRecMicAudio, true);
            draw_toggle_row(dc, r, g, x, y + 384.0, w, "Exclude Notch Window From Capture (WDA_EXCLUDEFROMCAPTURE)", g.config.recorder.exclude_notch, SettingsAction::ToggleRecExcludeNotch, true);
            draw_toggle_row(dc, r, g, x, y + 432.0, w, "3-Second Countdown (3 · 2 · 1) Before Recording", g.config.recorder.countdown_enabled, SettingsAction::ToggleRecCountdown, true);
            draw_toggle_row(dc, r, g, x, y + 480.0, w, "Automatically Drop Finished Recording to Shelf", g.config.recorder.auto_add_shelf, SettingsAction::ToggleRecAutoShelf, false);
            y += 542.0;
        }
        SettingsSection::PhoneDrop => {
            let (live_route, live_bat, live_chg) = PHONE_STATUS_SNAPSHOT
                .get()
                .and_then(|m| m.lock().ok().map(|g| *g))
                .unwrap_or_else(|| {
                    if g.config.phone_drop.paired_device.is_some() {
                        (PhoneConnectionRoute::Offline, None, None)
                    } else {
                        (PhoneConnectionRoute::Unpaired, None, None)
                    }
                });

            // 1. Live Pairing Status & Battery Card
            y = draw_card_header(dc, r, x, y, "Paired Android Companion (Wi-Fi + Tailscale Hybrid)");
            let status_card_h = if g.config.phone_drop.paired_device.is_some() { 156.0 } else { 88.0 };
            draw_card_box(dc, rect(x, y, x + w, y + status_card_h));

            let status_col = match live_route {
                PhoneConnectionRoute::LocalWifi => rgba(52, 211, 153, 1.0),
                PhoneConnectionRoute::Tailscale => rgba(56, 189, 248, 1.0),
                PhoneConnectionRoute::Offline => rgba(251, 191, 36, 1.0),
                PhoneConnectionRoute::Unpaired => rgba(156, 163, 175, 1.0),
            };
            let chg_bolt = if live_chg == Some(true) { " ⚡" } else { "" };
            let bat_suffix = live_bat.map(|b| format!("  ·  {b}%{chg_bolt}")).unwrap_or_default();
            if let Ok(dot_br) = dc.CreateSolidColorBrush(&status_col, None) {
                dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(x + 22.0, y + 23.0), radiusX: 4.5, radiusY: 4.5 }, &dot_br);
            }
            draw_text_aligned(
                dc,
                &r.f_bold,
                &format!("{}{}", live_route.label(), bat_suffix),
                rect(x + 34.0, y + 10.0, x + w - 306.0, y + 36.0),
                status_col,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            );

            if let Some(dev) = g.config.phone_drop.paired_device.clone() {
                let ring_r = rect(x + w - 300.0, y + 10.0, x + w - 220.0, y + 38.0);
                fill_rounded(dc, ring_r, 8.0, rgba(251, 191, 36, 0.22));
                draw_text_aligned(dc, &r.f_small, "Ring Phone", ring_r, rgba(254, 240, 138, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: ring_r.left, y: ring_r.top, w: 80.0, h: 28.0, action: SettingsAction::PhoneRingNow, slider: None });

                let probe_r = rect(x + w - 214.0, y + 10.0, x + w - 134.0, y + 38.0);
                fill_rounded(dc, probe_r, 8.0, rgba(56, 189, 248, 0.20));
                draw_text_aligned(dc, &r.f_small, "Test Ping", probe_r, rgba(186, 230, 253, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: probe_r.left, y: probe_r.top, w: 80.0, h: 28.0, action: SettingsAction::PhoneProbeNow, slider: None });

                let unp_r = rect(x + w - 128.0, y + 10.0, x + w - 14.0, y + 38.0);
                fill_rounded(dc, unp_r, 8.0, rgba(244, 63, 94, 0.20));
                draw_text_aligned(dc, &r.f_small, "Unpair & Rotate", unp_r, rgba(254, 202, 202, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: unp_r.left, y: unp_r.top, w: 114.0, h: 28.0, action: SettingsAction::PhoneUnpair, slider: None });

                draw_row_divider(dc, x, y + 48.0, w);
                draw_text_aligned(dc, &r.f_body, "Device Name", rect(x + 16.0, y + 52.0, x + 170.0, y + 84.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                draw_text_aligned(dc, &r.f_bold, &dev.phone_name, rect(x + 175.0, y + 52.0, x + w - 16.0, y + 84.0), rgba(248, 250, 252, 1.0), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
                draw_row_divider(dc, x, y + 86.0, w);
                draw_text_aligned(dc, &r.f_body, "Local Wi-Fi IP / Port", rect(x + 16.0, y + 88.0, x + 190.0, y + 120.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let lan_disp = if dev.phone_lan_ip.is_empty() { "Waiting for Wi-Fi".into() } else { format!("{}:{}", dev.phone_lan_ip, dev.phone_port) };
                draw_text_aligned(dc, &r.f_small, &lan_disp, rect(x + 195.0, y + 88.0, x + w - 16.0, y + 120.0), rgba(226, 232, 240, 1.0), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
                draw_row_divider(dc, x, y + 122.0, w);
                draw_text_aligned(dc, &r.f_body, "Remote Tailscale IP", rect(x + 16.0, y + 122.0, x + 190.0, y + 154.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                let ts_disp = if dev.phone_tailscale_ip.is_empty() { "Not detected yet".into() } else { format!("{}:{}", dev.phone_tailscale_ip, dev.phone_port) };
                draw_text_aligned(dc, &r.f_small, &ts_disp, rect(x + 195.0, y + 122.0, x + w - 16.0, y + 154.0), rgba(125, 211, 252, 1.0), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
            } else {
                draw_text_aligned(
                    dc,
                    &r.f_small,
                    "Scan the One-Time Pairing QR below using Nens Companion on Android. Afterward, Wi-Fi & 4G/5G Tailscale transfers require zero QR scans.",
                    rect(x + 16.0, y + 40.0, x + w - 16.0, y + 84.0),
                    rgba(165, 172, 190, 1.0),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    false,
                );
            }
            y += status_card_h + 16.0;

            // 2. One-Time Pairing QR Code Card
            y = draw_card_header(dc, r, x, y, "One-Time Pairing QR Code (PC LAN + Tailscale + 256-Bit Token)");
            let qr_card_h = 178.0;
            draw_card_box(dc, rect(x, y, x + w, y + qr_card_h));
            let (_pair_json, qr_mat_opt) = build_pairing_qr_payload(&g.config.phone_drop);
            let qr_box_sz = 148.0;
            let qr_x = x + 14.0;
            let qr_y = y + (qr_card_h - qr_box_sz) * 0.5;
            fill_rounded(dc, rect(qr_x, qr_y, qr_x + qr_box_sz, qr_y + qr_box_sz), 10.0, rgba(255, 255, 255, 1.0));
            if let Some(mat) = qr_mat_opt {
                let n = mat.len().max(1);
                let cell = (qr_box_sz / (n as f32 + 6.0)).max(1.5);
                let draw_w = cell * n as f32;
                let px0 = qr_x + (qr_box_sz - draw_w) * 0.5;
                let py0 = qr_y + (qr_box_sz - draw_w) * 0.5;
                if let Ok(dark_br) = dc.CreateSolidColorBrush(&rgba(0, 0, 0, 1.0), None) {
                    for (ri, row) in mat.iter().enumerate() {
                        for (ci, &bit) in row.iter().enumerate() {
                            if bit {
                                let mx = px0 + ci as f32 * cell;
                                let my = py0 + ri as f32 * cell;
                                dc.FillRectangle(&rect(mx, my, mx + cell + 0.25, my + cell + 0.25), &dark_br);
                            }
                        }
                    }
                }
            }
            let info_x = qr_x + qr_box_sz + 18.0;
            let pc_name = detect_pc_name();
            let lan_ip = detect_lan_ip().unwrap_or_else(|| "Not connected".into());
            let ts_ip = detect_tailscale_ip().unwrap_or_else(|| "Not running".into());
            let cf_url = crate::widgets::phone_drop::current_cloudflare_tunnel_url();
            let cf_disp = if !g.config.phone_drop.cloudflare_tunnel_enabled {
                "Disabled".to_string()
            } else if cf_url.is_empty() {
                "Connecting...".to_string()
            } else {
                cf_url
            };
            draw_text_aligned(dc, &r.f_bold, &format!("{pc_name}  ·  Port {}", g.config.phone_drop.listen_port), rect(info_x, qr_y + 2.0, x + w - 14.0, qr_y + 22.0), rgba(248, 250, 252, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_small, &format!("Local Wi-Fi IP:  {lan_ip}"), rect(info_x, qr_y + 24.0, x + w - 14.0, qr_y + 42.0), rgba(209, 213, 219, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_small, &format!("Tailscale IP:    {ts_ip}"), rect(info_x, qr_y + 44.0, x + w - 14.0, qr_y + 62.0), rgba(125, 211, 252, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_small, &format!("Cloudflare 443:  {cf_disp}"), rect(info_x, qr_y + 64.0, x + w - 14.0, qr_y + 82.0), rgba(167, 243, 208, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            draw_text_aligned(dc, &r.f_small, &format!("Auth Token:      {}", redact_secret(&g.config.phone_drop.pair_token)), rect(info_x, qr_y + 84.0, x + w - 14.0, qr_y + 102.0), rgba(156, 163, 175, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);

            let copy_r = rect(info_x, qr_y + 114.0, info_x + 126.0, qr_y + 146.0);
            fill_rounded(dc, copy_r, 8.0, rgba(255, 255, 255, 0.11));
            draw_text_aligned(dc, &r.f_small, "Copy Pairing JSON", copy_r, rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: copy_r.left, y: copy_r.top, w: 126.0, h: 32.0, action: SettingsAction::PhoneCopyPairJson, slider: None });

            let regen_r = rect(info_x + 136.0, qr_y + 114.0, info_x + 258.0, qr_y + 146.0);
            fill_rounded(dc, regen_r, 8.0, rgba(255, 255, 255, 0.08));
            draw_text_aligned(dc, &r.f_small, "Rotate Token", regen_r, rgba(252, 165, 165, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: regen_r.left, y: regen_r.top, w: 122.0, h: 32.0, action: SettingsAction::PhoneRegenerateToken, slider: None });
            y += qr_card_h + 16.0;

            // 3. Receive Folder & Windows Firewall
            y = draw_card_header(dc, r, x, y, "Received Files Destination, Tunnel, Encryption & Firewall");
            draw_card_box(dc, rect(x, y, x + w, y + 248.0));
            let recv_disp = g.config.phone_drop.effective_receive_dir().to_string_lossy().into_owned();
            draw_text_aligned(dc, &r.f_small, &recv_disp, rect(x + 16.0, y + 10.0, x + w - 16.0, y + 36.0), rgba(186, 230, 253, 0.95), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            let chg_r = rect(x + 16.0, y + 40.0, x + 132.0, y + 68.0);
            fill_rounded(dc, chg_r, 8.0, rgba(255, 255, 255, 0.10));
            draw_text_aligned(dc, &r.f_small, "Change Folder", chg_r, rgba(255, 255, 255, 0.95), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: chg_r.left, y: chg_r.top, w: 116.0, h: 28.0, action: SettingsAction::PhonePickReceiveDir, slider: None });

            let opn_r = rect(x + 140.0, y + 40.0, x + 250.0, y + 68.0);
            fill_rounded(dc, opn_r, 8.0, rgba(255, 255, 255, 0.08));
            draw_text_aligned(dc, &r.f_small, "Open Folder", opn_r, rgba(255, 255, 255, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: opn_r.left, y: opn_r.top, w: 110.0, h: 28.0, action: SettingsAction::PhoneOpenReceiveDir, slider: None });

            let rst_r = rect(x + 258.0, y + 40.0, x + 362.0, y + 68.0);
            fill_rounded(dc, rst_r, 8.0, rgba(255, 255, 255, 0.06));
            draw_text_aligned(dc, &r.f_small, "Default Path", rst_r, rgba(209, 213, 219, 0.92), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: rst_r.left, y: rst_r.top, w: 104.0, h: 28.0, action: SettingsAction::PhoneResetReceiveDir, slider: None });

            draw_row_divider(dc, x, y + 82.0, w);
            draw_button_row(
                dc,
                r,
                g,
                x,
                y + 90.0,
                w,
                &format!("Allow Inbound Port {} (TCP + UDP, All Profiles)", g.config.phone_drop.listen_port),
                "Auto-Fix Windows Firewall",
                SettingsAction::PhoneAddFirewallRule,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y + 142.0,
                w,
                "Cloudflare Tunnel (HTTPS Port 443 Mobile Data Failover)",
                g.config.phone_drop.cloudflare_tunnel_enabled,
                SettingsAction::TogglePhoneCloudflareTunnel,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y + 194.0,
                w,
                "Strict LAN Encryption (Require AES-256-GCM)",
                g.config.phone_drop.strict_lan_encryption,
                SettingsAction::TogglePhoneStrictLanEncryption,
                false,
            );
            y += 264.0;

            // 4. Apple-Style Continuity Automation Card
            y = draw_card_header(dc, r, x, y, "Continuity Clipboard, Battery Alerts & Phone Notifications");
            draw_card_box(dc, rect(x, y, x + w, y + 144.0));
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y,
                w,
                "Auto-Sync PC Clipboard Copies to Phone (Text & Images)",
                g.config.phone_drop.auto_sync_clipboard_to_phone,
                SettingsAction::TogglePhoneAutoSyncClipboard,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y + 48.0,
                w,
                "Phone Battery & Charging Alerts in Notch (100% / <= 15%)",
                g.config.phone_drop.phone_battery_alerts,
                SettingsAction::TogglePhoneBatteryAlerts,
                true,
            );
            draw_toggle_row(
                dc,
                r,
                g,
                x,
                y + 96.0,
                w,
                "Show Incoming Phone Notifications & Calls in Notch",
                g.config.phone_drop.phone_notifications_in_notch,
                SettingsAction::TogglePhoneNotificationsInNotch,
                false,
            );
            y += 158.0;
        }
        SettingsSection::HudPopups => {
            y = draw_card_header(dc, r, x, y, "Live HUD Capsule Preview & Instant Triggers");
            let anim_t = crate::app::get_tick_ms().saturating_sub(g.anim_start_ms) as f32 / 1000.0;
            draw_card_box(dc, rect(x, y, x + w, y + 114.0));
            let pill_r = rect(x + 18.0, y + 12.0, x + w - 18.0, y + 52.0);
            fill_rounded(dc, pill_r, 20.0, rgba(0, 0, 0, 1.0));
            let lvl = 0.5 + 0.38 * (anim_t * 1.8).sin();
            draw_text_aligned(dc, &r.f_small, "VOL", rect(pill_r.left + 14.0, pill_r.top, pill_r.left + 58.0, pill_r.bottom), rgba(226, 232, 240, 0.90), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            let bar_l = pill_r.left + 64.0;
            let bar_r = pill_r.right - 64.0;
            fill_rounded(dc, rect(bar_l, pill_r.top + 17.0, bar_r, pill_r.top + 23.0), 3.0, rgba(255, 255, 255, 0.16));
            fill_rounded(dc, rect(bar_l, pill_r.top + 17.0, bar_l + (bar_r - bar_l) * lvl, pill_r.top + 23.0), 3.0, rgba(255, 255, 255, 0.94));
            draw_text_aligned(dc, &r.f_bold, &format!("{}%", (lvl * 100.0).round() as i32), rect(bar_r + 6.0, pill_r.top, pill_r.right - 12.0, pill_r.bottom), rgba(255, 255, 255, 0.95), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
            let btn_w = (w - 52.0) / 4.0;
            for (bi, (lbl, code)) in [
                ("Volume HUD", 1u32),
                ("Mute Shake", 2),
                ("Brightness HUD", 3),
                ("Language Flip", 4),
            ]
            .into_iter()
            .enumerate()
            {
                let bx = x + 14.0 + bi as f32 * (btn_w + 8.0);
                let br = rect(bx, y + 66.0, bx + btn_w, y + 98.0);
                fill_rounded(dc, br, 10.0, rgba(26, 26, 30, 1.0));
                draw_text_aligned(dc, &r.f_small, lbl, br, rgba(186, 230, 253, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
                g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: btn_w, h: 32.0, action: SettingsAction::TriggerTestLab(code), slider: None });
            }
            y += 130.0;

            y = draw_card_header(dc, r, x, y, "Daily Glance Welcome Pill");
            draw_card_box(dc, rect(x, y, x + w, y + 144.0));
            draw_toggle_row(dc, r, g, x, y, w, "Show Daily Glance Pill on Startup / First Unlock of Day", g.config.daily_glance_enabled, SettingsAction::ToggleDailyGlance, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Smart Greeting + Live Weather on Startup & Sleep Wake (3.5s)", g.config.smart_greeting_on_wake, SettingsAction::ToggleSmartGreetingOnWake, true);
            draw_button_row(dc, r, g, x, y + 96.0, w, "Test Daily Glance Pill (Greeting + Weather + Phone)", "Preview", SettingsAction::PreviewDailyGlance, false);
            y += 160.0;
            y = draw_card_header(dc, r, x, y, "Smart HUD Popups, Live Activities & Process Monitor");
            draw_card_box(dc, rect(x, y, x + w, y + 768.0));
            draw_toggle_row(dc, r, g, x, y, w, "Master Volume Changes (WASAPI Real-Time)", g.config.hud.volume, SettingsAction::ToggleHudVolume, true);
            draw_toggle_row(dc, r, g, x, y + 48.0, w, "Battery & AC Charger State", g.config.hud.battery, SettingsAction::ToggleHudBattery, true);
            draw_toggle_row(dc, r, g, x, y + 96.0, w, "Built-in Display Brightness Changes", g.config.hud.brightness, SettingsAction::ToggleHudBrightness, true);
            draw_toggle_row(dc, r, g, x, y + 144.0, w, "Keyboard Language / Input Layout (AR / EN)", g.config.hud.keyboard_layout, SettingsAction::ToggleHudKeyboard, true);
            draw_toggle_row(dc, r, g, x, y + 192.0, w, "Caps Lock State Indicator", g.config.hud.caps_lock, SettingsAction::ToggleHudCaps, true);
            draw_toggle_row(dc, r, g, x, y + 240.0, w, "Smart Device Connection Pills (USB / Bluetooth / Charger)", g.config.hud.device_connections, SettingsAction::ToggleHudDeviceConnections, true);
            draw_toggle_row(dc, r, g, x, y + 288.0, w, "iOS Privacy Indicator Dots (Green Camera / Orange Mic)", g.config.privacy_indicators_enabled, SettingsAction::TogglePrivacyIndicators, true);
            draw_toggle_row(dc, r, g, x, y + 336.0, w, "Process-Only CPU & RAM Monitor (Nens)", g.config.show_system_monitor, SettingsAction::ToggleSystemMonitor, true);
            draw_toggle_row(dc, r, g, x, y + 384.0, w, "Show Live Network Speed (↓ / ↑) Beside Process Stats", g.config.show_network_in_monitor, SettingsAction::ToggleNetworkInMonitor, true);
            draw_toggle_row(dc, r, g, x, y + 432.0, w, "App-Only Telemetry Pill (Nens RAM · CPU · GPU)", g.config.show_telemetry_pill, SettingsAction::ToggleTelemetryPill, true);
            draw_toggle_row(dc, r, g, x, y + 480.0, w, "Sync Deep Focus DND State to Paired Android Phone", g.config.focus_deep_sync_dnd, SettingsAction::ToggleFocusDeepSyncDnd, true);
            draw_toggle_row(dc, r, g, x, y + 528.0, w, "Live Windows Toast Notifications in Notch", g.config.notifications_in_notch_enabled, SettingsAction::ToggleNotchNotifications, true);
            draw_toggle_row(dc, r, g, x, y + 576.0, w, "Live Phone Notifications & Calls in Notch", g.config.phone_drop.phone_notifications_in_notch, SettingsAction::TogglePhoneNotificationsInNotch, true);
            draw_button_row(dc, r, g, x, y + 624.0, w, "Muted Notification Apps List", &format!("Clear Muted ({})", g.config.muted_notification_apps.len()), SettingsAction::ClearMutedApps, true);
            draw_toggle_row(dc, r, g, x, y + 672.0, w, "Live agy & Cargo Build Process Activity Monitor", g.config.process_monitor_enabled, SettingsAction::ToggleProcessMonitor, true);
            draw_toggle_row(dc, r, g, x, y + 720.0, w, "Play Soft Chime When agy / Build Finishes", g.config.process_monitor_chime, SettingsAction::ToggleProcessMonitorChime, false);
            y += 782.0;
        }
        SettingsSection::Diagnostics => {
            y = draw_card_header(dc, r, x, y, "Settings Backup & Restore (.json)");
            draw_card_box(dc, rect(x, y, x + w, y + 96.0));
            draw_button_row(dc, r, g, x, y, w, "Save All Settings, Hotkeys, Personas & Pair Info", "Export Backup (.json)", SettingsAction::ExportBackupJson, true);
            draw_button_row(dc, r, g, x, y + 48.0, w, "Restore Settings From Backup File", "Import Backup (.json)", SettingsAction::ImportBackupJson, false);
            y += 110.0;

            y = draw_card_header(dc, r, x, y, "Diagnostic Log & Crash Hooks");
            draw_card_box(dc, rect(x, y, x + w, y + 96.0));
            draw_info_row(dc, r, x, y, w, "Log File", &logger::log_file_path().display().to_string(), true);
            draw_button_row(dc, r, g, x, y + 48.0, w, "View Full Log File or Refresh Tail", "Open Log File", SettingsAction::OpenDiagnosticLog, false);
            y += 110.0;

            let ref_r = rect(x + w - 88.0, y - 4.0, x + w, y + 18.0);
            draw_text_aligned(dc, &r.f_small, "Recent Events:", rect(x, y - 4.0, x + 200.0, y + 18.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
            fill_rounded(dc, ref_r, 6.0, rgba(255, 255, 255, 0.08));
            draw_text_aligned(dc, &r.f_small, "Refresh", ref_r, rgba(228, 228, 231, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            g.hit_boxes.push(HitBox { x: ref_r.left, y: ref_r.top, w: 88.0, h: 22.0, action: SettingsAction::RefreshDiagnostics, slider: None });
            y += 24.0;

            let log_box = rect(x, y, x + w, y + 230.0);
            draw_card_box(dc, log_box);
            let mut ly = y + 10.0;
            for line in &g.log_tail_lines {
                draw_text_aligned(dc, &r.f_mono, line, rect(x + 12.0, ly, x + w - 12.0, ly + 20.0), rgba(180, 210, 235, 0.9), DWRITE_TEXT_ALIGNMENT_LEADING, true);
                ly += 21.0;
            }
            y += 240.0;
        }
        SettingsSection::TestLab => {
            y = draw_card_header(dc, r, x, y, "1. HUDs, Motion & Notification Previews");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Volume Odometer HUD", 1),
                    ("Mute Shake HUD", 2),
                    ("Brightness Sweep HUD", 3),
                    ("AR <-> EN Keyboard Flip", 4),
                    ("Caps Lock HUD", 5),
                    ("Upward Motion-Blur Pill", 6),
                    ("Phone Charging HUD", 9),
                    ("Track Change Toast", 10),
                ],
            );

            y = draw_card_header(dc, r, x, y, "2. Transitions, Drag Shelf, Floating Basket & Transform Studio");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Toggle Drag-Drop Overlay", 11),
                    ("Open Floating File Basket", 12),
                    ("Launch Transform Studio", 13),
                    ("Snap Island to Top Center", 14),
                ],
            );

            y = draw_card_header(dc, r, x, y, "3. Mascot Eyes, Offline OCR & Rich URL Previews");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Trigger Mascot Peek", 15),
                    ("Run Sample Offline OCR", 16),
                    ("Fetch Rich URL Preview", 17),
                    ("Incoming Clipboard Toast", 7),
                ],
            );

            y = draw_card_header(dc, r, x, y, "4. Companion Phone Continuity & Live Screen Diagnostics");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Ping Connected Phone", 18),
                    ("Incoming Photo Banner", 8),
                    ("Check DXGI Screen Health", 19),
                ],
            );

            y = draw_card_header(dc, r, x, y, "5. Wave 2 Features & Quick Triggers");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Lightshot Snip & Annotate", 20),
                    ("Instant Translator (AR <-> EN)", 21),
                    ("Shelf Auto-Clean Prune Check", 22),
                    ("Toggle Deep Focus + Pomodoro", 23),
                    ("Preview Video Controls (-10s/+10s)", 24),
                    ("Telemetry Odometer Sweep", 25),
                ],
            );

            y = draw_card_header(dc, r, x, y, "6. Wave 3 Visual Craftsmanship & Live Previews");
            y = draw_test_lab_grid_card(
                dc,
                r,
                g,
                x,
                y,
                w,
                &[
                    ("Gooey Liquid Merge Pill", 26),
                    ("Beat-Reactive Album Glow", 27),
                    ("Animated Tab Micro-Icons", 28),
                    ("Smart Greeting + Weather Pill", 30),
                    ("Per-Digit Odometer (49% → 50%)", 31),
                    ("Context Eyes: Idle Sleep", 32),
                    ("GitHub Update Available Pill", 33),
                    ("3-Step Onboarding Wizard", 34),
                    ("Per-App Volume Mixer Drawer", 35),
                    ("Multi-Sound 3-Layer Mixer", 36),
                ],
            );
        }
    }
    y
}

fn search_settings_matches(query: &str) -> Vec<(&'static str, &'static str, SettingsSection)> {
    const INDEX: &[(&str, &str, SettingsSection)] = &[
        ("Launch at Startup & Daily Glance", "startup boot login daily glance remember tab", SettingsSection::General),
        ("GitHub Releases Auto-Update Checker", "update version github release check", SettingsSection::General),
        ("Replay 3-Step Onboarding Wizard", "onboarding setup wizard welcome intro", SettingsSection::General),
        ("Backup & Restore Config JSON", "backup export import json micro sounds", SettingsSection::General),
        ("Notch Shape Mode & Monitors", "notch dynamic island monitor display follow auto hide delay", SettingsSection::DisplayAutoHide),
        ("Accent Colors, Fonts & Beat Glow", "color theme font scale album liquid beat glow animations", SettingsSection::Appearance),
        ("Reorder or Hide Notch Pages", "pages tabs order music shelf ai prayer focus record mirror", SettingsSection::Pages),
        ("Lyrics Mode, Font Scale & Music", "lyrics floating style media music volume mixer app", SettingsSection::MusicLyrics),
        ("Gemini API Key, Model & Personas", "gemini ai api key model persona web search", SettingsSection::Ai),
        ("Prayer Times, Qibla, Hijri & Adhan", "prayer adhan chime qibla hijri cairo location coordinates", SettingsSection::Prayer),
        ("Shelf Auto-Clean & Clipboard History", "shelf clipboard auto clean prune history", SettingsSection::ShelfClipboard),
        ("Android Phone Drop QR & LAN Crypto", "phone android companion qr pair tailscale port aes", SettingsSection::PhoneDrop),
        ("HUD Popups, Notifications & Privacy", "hud volume brightness battery notifications privacy mic cam", SettingsSection::HudPopups),
        ("System Diagnostics & Logs", "diagnostics log health troubleshooting", SettingsSection::Diagnostics),
        ("Live Animations & Test Lab Demos", "test lab demo preview odometer onboarding mixer", SettingsSection::TestLab),
    ];
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    INDEX
        .iter()
        .copied()
        .filter(|(title, kw, sec)| {
            let hay = format!("{} {} {}", title, kw, sec.title()).to_ascii_lowercase();
            tokens.iter().all(|tok| hay.contains(tok))
        })
        .collect()
}

unsafe fn draw_test_lab_grid_card(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    items: &[(&str, u32)],
) -> f32 {
    let cols = 2usize;
    let rows = items.len().div_ceil(cols);
    let pad = 12.0_f32;
    let gap_x = 10.0_f32;
    let gap_y = 8.0_f32;
    let btn_h = 34.0_f32;
    let card_h = pad * 2.0 + rows as f32 * btn_h + (rows.saturating_sub(1) as f32) * gap_y;
    draw_card_box(dc, rect(x, y, x + w, y + card_h));
    let btn_w = (w - pad * 2.0 - gap_x) * 0.5;
    for (idx, (lbl, code)) in items.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let bx = x + pad + col as f32 * (btn_w + gap_x);
        let by = y + pad + row as f32 * (btn_h + gap_y);
        let br = rect(bx, by, bx + btn_w, by + btn_h);
        fill_rounded(dc, br, 10.0, rgba(26, 26, 30, 1.0));
        draw_text_aligned(dc, &r.f_small, lbl, br, rgba(226, 232, 240, 0.96), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        g.hit_boxes.push(HitBox {
            x: br.left,
            y: br.top,
            w: btn_w,
            h: btn_h,
            action: SettingsAction::TriggerTestLab(*code),
            slider: None,
        });
    }
    y + card_h + 14.0
}

unsafe fn draw_card_header(dc: &ID2D1DeviceContext, r: &SettingsRenderer, x: f32, y: f32, title: &str) -> f32 {
    draw_text_aligned(dc, &r.f_small, title, rect(x + 4.0, y, x + 560.0, y + 20.0), rgba(142, 148, 168, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    y + 24.0
}

unsafe fn draw_card_box(dc: &ID2D1DeviceContext, r_box: D2D_RECT_F) {
    fill_rounded(dc, r_box, 14.0, rgba(18, 18, 20, 1.0));
}

unsafe fn draw_row_divider(dc: &ID2D1DeviceContext, x: f32, y: f32, w: f32) {
    if let Ok(br) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.06), None) {
        dc.DrawLine(Vector2::new(x + 14.0, y), Vector2::new(x + w - 14.0, y), &br, 1.0, None);
    }
}

unsafe fn draw_toggle_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    on: bool,
    act: SettingsAction,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + w - 70.0, y + 48.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let sw_x = x + w - 58.0;
    let sw_y = y + 12.0;
    let sw_r = rect(sw_x, sw_y, sw_x + 42.0, sw_y + 24.0);
    fill_rounded(dc, sw_r, 12.0, if on { rgba(52, 199, 89, 1.0) } else { rgba(58, 61, 74, 1.0) });
    let knob_x = if on { sw_x + 20.0 } else { sw_x + 2.0 };
    fill_rounded(dc, rect(knob_x, sw_y + 2.0, knob_x + 20.0, sw_y + 22.0), 10.0, rgba(255, 255, 255, 1.0));
    g.hit_boxes.push(HitBox { x: sw_x - 6.0, y, w: 62.0, h: 48.0, action: act, slider: None });
    if divider { draw_row_divider(dc, x, y + 48.0, w); }
}

unsafe fn draw_slider_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    ratio: f32,
    val_label: &str,
    kind: SliderKind,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + w - 210.0, y + 48.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let track_x = x + w - 196.0;
    let track_w = 132.0;
    let cy = y + 24.0;
    let fill_w = (track_w * ratio.clamp(0.0, 1.0)).max(4.0);
    fill_rounded(dc, rect(track_x, cy - 3.0, track_x + track_w, cy + 3.0), 3.0, rgba(255, 255, 255, 0.14));
    fill_rounded(dc, rect(track_x, cy - 3.0, track_x + fill_w, cy + 3.0), 3.0, rgba(10, 132, 255, 0.95));
    let kx = track_x + fill_w;
    fill_rounded(dc, rect(kx - 6.0, cy - 6.0, kx + 6.0, cy + 6.0), 6.0, rgba(255, 255, 255, 1.0));
    draw_text_aligned(dc, &r.f_mono, val_label, rect(track_x + track_w + 8.0, y, x + w - 12.0, y + 48.0), rgba(147, 197, 253, 1.0), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
    g.hit_boxes.push(HitBox {
        x: track_x - 4.0,
        y: y + 8.0,
        w: track_w + 8.0,
        h: 32.0,
        action: SettingsAction::SetSliderRatio(kind, ratio),
        slider: Some(kind),
    });
    if divider {
        draw_row_divider(dc, x, y + 48.0, w);
    }
}

unsafe fn draw_radio_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    selected: bool,
    act: SettingsAction,
    divider: bool,
) {
    let cx = x + 26.0;
    let cy = y + 23.0;
    if let Ok(br) = dc.CreateSolidColorBrush(&if selected { rgba(10, 132, 255, 1.0) } else { rgba(130, 136, 154, 0.6) }, None) {
        dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 8.0, radiusY: 8.0 }, &br, 1.5, None);
        if selected {
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 4.5, radiusY: 4.5 }, &br);
        }
    }
    draw_text_aligned(dc, &r.f_body, label, rect(x + 44.0, y, x + w - 16.0, y + 46.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x, y, w, h: 46.0, action: act, slider: None });
    if divider { draw_row_divider(dc, x, y + 46.0, w); }
}

unsafe fn draw_stepper_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    val: &str,
    dec: SettingsAction,
    inc: SettingsAction,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + w - 140.0, y + 48.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let sx = x + w - 130.0;
    let sy = y + 10.0;
    fill_rounded(dc, rect(sx, sy, sx + 30.0, sy + 28.0), 7.0, rgba(255, 255, 255, 0.09));
    draw_text_aligned(dc, &r.f_bold, "-", rect(sx, sy, sx + 30.0, sy + 28.0), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: sx, y: sy, w: 30.0, h: 28.0, action: dec, slider: None });

    draw_text_aligned(dc, &r.f_bold, val, rect(sx + 32.0, sy, sx + 82.0, sy + 28.0), rgba(147, 197, 253, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);

    fill_rounded(dc, rect(sx + 84.0, sy, sx + 114.0, sy + 28.0), 7.0, rgba(255, 255, 255, 0.09));
    draw_text_aligned(dc, &r.f_bold, "+", rect(sx + 84.0, sy, sx + 114.0, sy + 28.0), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: sx + 84.0, y: sy, w: 30.0, h: 28.0, action: inc, slider: None });
    if divider { draw_row_divider(dc, x, y + 48.0, w); }
}

unsafe fn draw_hotkey_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    cur: String,
    recording: bool,
    act: SettingsAction,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + w - 210.0, y + 46.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let br = rect(x + w - 200.0, y + 9.0, x + w - 16.0, y + 37.0);
    fill_rounded(dc, br, 8.0, if recording { rgba(234, 179, 8, 0.25) } else { rgba(255, 255, 255, 0.09) });
    if recording { stroke_rounded(dc, br, 8.0, rgba(250, 204, 21, 0.8), 1.0); }
    let txt = if recording { "Press combo...".to_string() } else { cur };
    draw_text_aligned(dc, &r.f_mono, &txt, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: 184.0, h: 28.0, action: act, slider: None });
    if divider { draw_row_divider(dc, x, y + 46.0, w); }
}

unsafe fn draw_button_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    btn: &str,
    act: SettingsAction,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + w - 150.0, y + 46.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let br = rect(x + w - 140.0, y + 9.0, x + w - 16.0, y + 37.0);
    fill_rounded(dc, br, 8.0, rgba(255, 255, 255, 0.11));
    draw_text_aligned(dc, &r.f_small, btn, br, rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_CENTER, true);
    g.hit_boxes.push(HitBox { x: br.left, y: br.top, w: 124.0, h: 28.0, action: act, slider: None });
    if divider { draw_row_divider(dc, x, y + 46.0, w); }
}

unsafe fn draw_info_row(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    val: &str,
    divider: bool,
) {
    draw_text_aligned(dc, &r.f_body, label, rect(x + 16.0, y, x + 220.0, y + 48.0), rgba(244, 244, 248, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    draw_text_aligned(dc, &r.f_mono, val, rect(x + 220.0, y, x + w - 16.0, y + 48.0), rgba(165, 172, 190, 1.0), DWRITE_TEXT_ALIGNMENT_TRAILING, true);
    if divider { draw_row_divider(dc, x, y + 48.0, w); }
}

unsafe fn draw_coord_inputs(
    dc: &ID2D1DeviceContext,
    r: &SettingsRenderer,
    g: &mut SettingsBridge,
    x: f32,
    y: f32,
    w: f32,
) {
    draw_text_aligned(dc, &r.f_body, "Latitude:", rect(x + 16.0, y + 10.0, x + 96.0, y + 42.0), rgba(212, 214, 224, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let lr = rect(x + 98.0, y + 10.0, x + 216.0, y + 42.0);
    let lf = g.focused == EditField::Lat;
    fill_rounded(dc, lr, 7.0, rgba(12, 14, 20, 1.0));
    stroke_rounded(dc, lr, 7.0, if lf { rgba(10, 132, 255, 0.9) } else { rgba(255, 255, 255, 0.12) }, 1.0);
    let ldisp = if lf { format!("{}|", g.lat_buf) } else { g.lat_buf.clone() };
    draw_text_aligned(dc, &r.f_mono, &ldisp, rect(lr.left + 8.0, lr.top, lr.right - 8.0, lr.bottom), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: lr.left, y: lr.top, w: 118.0, h: 32.0, action: SettingsAction::FocusField(EditField::Lat), slider: None });

    draw_text_aligned(dc, &r.f_body, "Longitude:", rect(x + 236.0, y + 10.0, x + 324.0, y + 42.0), rgba(212, 214, 224, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    let rr = rect(x + 328.0, y + 10.0, x + 446.0, y + 42.0);
    let rf = g.focused == EditField::Lng;
    fill_rounded(dc, rr, 7.0, rgba(12, 14, 20, 1.0));
    stroke_rounded(dc, rr, 7.0, if rf { rgba(10, 132, 255, 0.9) } else { rgba(255, 255, 255, 0.12) }, 1.0);
    let rdisp = if rf { format!("{}|", g.lng_buf) } else { g.lng_buf.clone() };
    draw_text_aligned(dc, &r.f_mono, &rdisp, rect(rr.left + 8.0, rr.top, rr.right - 8.0, rr.bottom), rgba(255, 255, 255, 1.0), DWRITE_TEXT_ALIGNMENT_LEADING, true);
    g.hit_boxes.push(HitBox { x: rr.left, y: rr.top, w: 118.0, h: 32.0, action: SettingsAction::FocusField(EditField::Lng), slider: None });

    draw_row_divider(dc, x, y + 54.0, w);
}

unsafe fn draw_sidebar_glyph(dc: &ID2D1DeviceContext, sec: SettingsSection, cx: f32, cy: f32) {
    let Ok(w) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.96), None) else { return };
    match sec {
        SettingsSection::General | SettingsSection::Diagnostics => {
            dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 4.5, radiusY: 4.5 }, &w, 1.8, None);
        }
        SettingsSection::DisplayAutoHide => {
            dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx - 5.5, cy - 4.0, cx + 5.5, cy + 3.5), radiusX: 1.5, radiusY: 1.5 }, &w, 1.5, None);
        }
        SettingsSection::Appearance => {
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 4.8, radiusY: 4.8 }, &w);
        }
        SettingsSection::Pages => {
            dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx - 5.0, cy - 4.5, cx - 0.8, cy + 4.5), radiusX: 1.2, radiusY: 1.2 }, &w, 1.3, None);
            dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx + 0.8, cy - 4.5, cx + 5.0, cy + 4.5), radiusX: 1.2, radiusY: 1.2 }, &w, 1.3, None);
        }
        SettingsSection::MusicLyrics => {
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx - 2.0, cy + 3.0), radiusX: 2.5, radiusY: 2.0 }, &w);
            dc.DrawLine(Vector2::new(cx + 0.5, cy + 3.0), Vector2::new(cx + 0.5, cy - 5.0), &w, 1.6, None);
            dc.DrawLine(Vector2::new(cx + 0.5, cy - 5.0), Vector2::new(cx + 5.0, cy - 3.5), &w, 1.8, None);
        }
        SettingsSection::Ai => {
            dc.DrawLine(Vector2::new(cx, cy - 5.5), Vector2::new(cx, cy + 5.5), &w, 1.6, None);
            dc.DrawLine(Vector2::new(cx - 5.5, cy), Vector2::new(cx + 5.5, cy), &w, 1.6, None);
        }
        SettingsSection::Prayer => {
            dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy), radiusX: 5.0, radiusY: 5.0 }, &w, 1.8, None);
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx + 2.0, cy - 1.0), radiusX: 2.0, radiusY: 2.0 }, &w);
        }
        SettingsSection::ShelfClipboard | SettingsSection::HudPopups => {
            dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx - 5.0, cy - 4.5, cx + 5.0, cy + 4.5), radiusX: 2.0, radiusY: 2.0 }, &w);
        }
        SettingsSection::PhoneDrop => {
            dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(cx - 3.6, cy - 5.4, cx + 3.6, cy + 5.4), radiusX: 1.5, radiusY: 1.5 }, &w, 1.5, None);
            dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2::new(cx, cy + 3.4), radiusX: 0.9, radiusY: 0.9 }, &w);
        }
        SettingsSection::TestLab => {
            dc.DrawLine(Vector2::new(cx - 4.0, cy - 3.5), Vector2::new(cx + 4.0, cy - 3.5), &w, 1.5, None);
            dc.DrawLine(Vector2::new(cx - 2.0, cy - 3.5), Vector2::new(cx - 4.2, cy + 4.2), &w, 1.5, None);
            dc.DrawLine(Vector2::new(cx + 2.0, cy - 3.5), Vector2::new(cx + 4.2, cy + 4.2), &w, 1.5, None);
            dc.DrawLine(Vector2::new(cx - 4.2, cy + 4.2), Vector2::new(cx + 4.2, cy + 4.2), &w, 1.5, None);
        }
    }
}

impl SettingsRenderer {
    fn new(hwnd: HWND, w_px: u32, h_px: u32, dpi_scale: f32) -> Result<Self, String> {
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

            Ok(Self {
                _d3d: d3d,
                swap_chain,
                d2d_factory,
                _d2d_device: d2d_device,
                dc,
                target_bmp: Some(target_bmp),
                dwrite: dwrite.clone(),
                round_stroke,
                f_h1: mk("Segoe UI", DWRITE_FONT_WEIGHT_BOLD, 20.0)?,
                f_h2: mk("Segoe UI", DWRITE_FONT_WEIGHT_BOLD, 16.0)?,
                f_body: mk("Segoe UI", DWRITE_FONT_WEIGHT_REGULAR, 13.0)?,
                f_bold: mk("Segoe UI", DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.5)?,
                f_small: mk("Segoe UI", DWRITE_FONT_WEIGHT_MEDIUM, 11.2)?,
                f_mono: mk("Consolas", DWRITE_FONT_WEIGHT_REGULAR, 11.5)?,
                f_pixel: mk("Consolas", DWRITE_FONT_WEIGHT_BOLD, 12.2)?,
                w_px,
                h_px,
                dpi_scale,
            })
        }
    }

    fn make_target(dc: &ID2D1DeviceContext, sc: &IDXGISwapChain1, scale: f32) -> Result<ID2D1Bitmap1, String> {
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

    fn resize(&mut self, w_px: u32, h_px: u32, dpi_scale: f32) {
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

fn read_log_tail(max_lines: usize) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(logger::log_file_path()) else {
        return vec!["No log lines captured yet.".to_string()];
    };
    let all: Vec<&str> = raw.lines().collect();
    let start = all.len().saturating_sub(max_lines);
    all[start..].iter().map(|s| (*s).to_string()).collect()
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn parse_shelf_clean_duration(raw: &str) -> Option<u32> {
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
