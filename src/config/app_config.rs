use super::*;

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
    #[serde(default = "default_true")]
    pub command_palette_enabled: bool,
    #[serde(default = "default_command_palette_hotkey")]
    pub command_palette_hotkey: HotkeySpec,
    #[serde(default = "default_true")]
    pub focus_mute_notifications: bool,
    #[serde(default = "default_true")]
    pub focus_distraction_guard_enabled: bool,
    #[serde(default = "default_focus_distraction_keywords")]
    pub focus_distraction_keywords: Vec<String>,
    #[serde(default)]
    pub recorder_include_nens: bool,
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
    #[serde(default = "default_true")]
    pub onboarding_completed: bool,
    #[serde(default = "default_true")]
    pub check_updates_on_startup: bool,
    #[serde(default = "default_true")]
    pub clock_12h_format: bool,
    #[serde(default = "default_true")]
    pub bouncy_animations_enabled: bool,
    #[serde(default = "default_true")]
    pub clipboard_ignore_passwords: bool,
    #[serde(default = "default_true")]
    pub caps_lock_notice_enabled: bool,
    #[serde(default)]
    pub hidden_apps: Vec<String>,
    #[serde(default = "default_true")]
    pub exclude_from_capture: bool,
    #[serde(default)]
    pub oled_pixel_shift_enabled: bool,
    #[serde(default = "default_true")]
    pub resource_spike_alert_enabled: bool,
    #[serde(default)]
    pub language: AppLanguage,
    #[serde(default)]
    pub hover_bypass_modifier: HoverBypassModifier,
    #[serde(default)]
    pub excluded_monitors: Vec<String>,
    #[serde(default)]
    pub default_open_tab: PageId,
    #[serde(default = "default_drag_detect_margin_px")]
    pub drag_detect_margin_px: u32,
    #[serde(default = "default_true")]
    pub otp_detector_enabled: bool,
    #[serde(default = "default_true")]
    pub battery_health_alerts_enabled: bool,
    #[serde(default)]
    pub notch_power_mode: NotchPowerMode,
    #[serde(default)]
    pub auto_battery_saver_on_dc: bool,
    #[serde(default = "default_widgets_config")]
    pub widgets: Vec<WidgetSlotConfig>,
    #[serde(default)]
    pub dev_status_custom_note: String,
    #[serde(default)]
    pub dev_status_file_path: String,
    #[serde(default = "default_true")]
    pub dock_on_notch_body: bool,
    #[serde(default = "default_true")]
    pub calendar_live_pill_enabled: bool,
    #[serde(default = "default_calendar_lead_mins")]
    pub calendar_lead_mins: u32,
    #[serde(default = "default_calendar_sync_interval_mins")]
    pub calendar_sync_interval_mins: u32,
    #[serde(default)]
    pub calendar_subscriptions: Vec<CalendarSubscription>,
    #[serde(default)]
    pub custom_accent_hex: Option<String>,
    #[serde(default)]
    pub notch_size_preset: NotchSizePreset,
    #[serde(default)]
    pub notch_corner_preset: NotchCornerPreset,
    #[serde(default)]
    pub ui_density: UiDensity,
    #[serde(default)]
    pub subtle_dot_grid_enabled: bool,
    #[serde(default)]
    pub compact_album_progress_ring: bool,
    #[serde(default)]
    pub live_ticker_mode: LiveTickerMode,
    #[serde(default = "default_live_ticker_fx_pairs")]
    pub live_ticker_fx_pairs: String,
    #[serde(default = "default_live_ticker_crypto")]
    pub live_ticker_crypto: String,
    #[serde(default = "default_live_ticker_stocks")]
    pub live_ticker_stocks: String,
    #[serde(default = "default_live_ticker_sports")]
    pub live_ticker_sports: String,
    #[serde(default = "default_true")]
    pub battery_80_alert_enabled: bool,
    #[serde(default = "default_true")]
    pub battery_low_20_alert_enabled: bool,
    #[serde(default = "default_true")]
    pub bt_low_battery_alert_enabled: bool,
    #[serde(default = "default_true")]
    pub prayer_pre_countdown_enabled: bool,
    #[serde(default = "default_true")]
    pub phone_drop_instant_clipboard_sync: bool,
    #[serde(default = "default_marquee_speed")]
    pub marquee_speed_px_s: f32,
    #[serde(default)]
    pub visualizer_style: VisualizerStyle,
    #[serde(default)]
    pub album_art_style: AlbumArtStyle,
    #[serde(default)]
    pub font_preset: FontPreset,
    #[serde(default)]
    pub notch_expansion_style: NotchExpansionStyle,
    #[serde(default)]
    pub dock_bar_style: DockBarStyle,
    #[serde(default)]
    pub clock_analog_face: bool,
    #[serde(default = "default_true")]
    pub weather_ambient_motion: bool,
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
            command_palette_enabled: true,
            command_palette_hotkey: default_command_palette_hotkey(),
            focus_mute_notifications: true,
            focus_distraction_guard_enabled: true,
            focus_distraction_keywords: default_focus_distraction_keywords(),
            recorder_include_nens: false,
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
            clock_12h_format: true,
            bouncy_animations_enabled: true,
            clipboard_ignore_passwords: true,
            caps_lock_notice_enabled: true,
            hidden_apps: Vec::new(),
            exclude_from_capture: true,
            oled_pixel_shift_enabled: false,
            resource_spike_alert_enabled: true,
            language: AppLanguage::En,
            hover_bypass_modifier: HoverBypassModifier::Alt,
            excluded_monitors: Vec::new(),
            default_open_tab: PageId::Music,
            drag_detect_margin_px: default_drag_detect_margin_px(),
            otp_detector_enabled: true,
            battery_health_alerts_enabled: true,
            notch_power_mode: NotchPowerMode::Normal,
            auto_battery_saver_on_dc: false,
            widgets: default_widgets_config(),
            dev_status_custom_note: String::new(),
            dev_status_file_path: String::new(),
            dock_on_notch_body: true,
            calendar_live_pill_enabled: true,
            calendar_lead_mins: default_calendar_lead_mins(),
            calendar_sync_interval_mins: default_calendar_sync_interval_mins(),
            calendar_subscriptions: Vec::new(),
            custom_accent_hex: None,
            notch_size_preset: NotchSizePreset::Standard,
            notch_corner_preset: NotchCornerPreset::Squircle,
            ui_density: UiDensity::Comfortable,
            subtle_dot_grid_enabled: false,
            compact_album_progress_ring: false,
            live_ticker_mode: LiveTickerMode::Currencies,
            live_ticker_fx_pairs: default_live_ticker_fx_pairs(),
            live_ticker_crypto: default_live_ticker_crypto(),
            live_ticker_stocks: default_live_ticker_stocks(),
            live_ticker_sports: default_live_ticker_sports(),
            battery_80_alert_enabled: true,
            battery_low_20_alert_enabled: true,
            bt_low_battery_alert_enabled: true,
            prayer_pre_countdown_enabled: true,
            phone_drop_instant_clipboard_sync: true,
            marquee_speed_px_s: default_marquee_speed(),
            visualizer_style: VisualizerStyle::default(),
            album_art_style: AlbumArtStyle::default(),
            font_preset: FontPreset::default(),
            notch_expansion_style: NotchExpansionStyle::default(),
            dock_bar_style: DockBarStyle::default(),
            clock_analog_face: false,
            weather_ambient_motion: true,
            gemini_api_key: String::new(),
        }
    }
}

impl AppConfig {
    /// Resets ONLY the configuration fields owned by `section` back to `AppConfig::default()`,
    /// preserving all unrelated user preferences, paired devices, stats, and hotkeys in other sections.
    pub fn reset_section(&mut self, section: ConfigSectionId) {
        let d = AppConfig::default();
        match section {
            ConfigSectionId::General => {
                self.launch_at_startup = d.launch_at_startup;
                self.language = d.language;
                self.clock_12h_format = d.clock_12h_format;
                self.check_updates_on_startup = d.check_updates_on_startup;
                self.remember_last_tab = d.remember_last_tab;
                self.default_open_tab = d.default_open_tab;
                self.show_prayer_in_idle_pill = d.show_prayer_in_idle_pill;
                self.exclude_from_capture = d.exclude_from_capture;
                self.closed_notch_scroll_action = d.closed_notch_scroll_action;
                self.gaming_mode_enabled = d.gaming_mode_enabled;
                self.ui_micro_sounds_enabled = d.ui_micro_sounds_enabled;
                self.ui_micro_sounds_volume = d.ui_micro_sounds_volume;
                self.ui_sound_profile = d.ui_sound_profile;
                self.ui_sound_volume = d.ui_sound_volume;
                self.ai_hotkey = d.ai_hotkey;
                self.snip_hotkey = d.snip_hotkey;
                self.ocr_hotkey = d.ocr_hotkey;
                self.ai_quick_action_hotkey = d.ai_quick_action_hotkey;
                self.recorder_hotkey = d.recorder_hotkey;
                self.dictation_hotkey = d.dictation_hotkey;
                self.translate_hotkey = d.translate_hotkey;
                self.command_palette_enabled = d.command_palette_enabled;
                self.command_palette_hotkey = d.command_palette_hotkey;
            }
            ConfigSectionId::DisplayAutoHide => {
                self.monitor_index = d.monitor_index;
                self.follow_active_monitor = d.follow_active_monitor;
                self.excluded_monitors = d.excluded_monitors;
                self.monitor_droplet_transition = d.monitor_droplet_transition;
                self.hover_bypass_modifier = d.hover_bypass_modifier;
                self.hover_open_delay_ms = d.hover_open_delay_ms;
                self.top_edge_hint = d.top_edge_hint;
                self.top_edge_hint_opacity = d.top_edge_hint_opacity;
                self.hidden_trigger_width_px = d.hidden_trigger_width_px;
                self.hidden_trigger_height_px = d.hidden_trigger_height_px;
                self.collapse_delay_secs = d.collapse_delay_secs;
                self.hide_delay_secs = d.hide_delay_secs;
                self.outside_click_hide_delay_secs = d.outside_click_hide_delay_secs;
                self.hide_in_fullscreen = d.hide_in_fullscreen;
                self.hidden_apps = d.hidden_apps;
                self.top_offset_px = d.top_offset_px;
                self.scale_auto = d.scale_auto;
                self.notch_scale = d.notch_scale;
                self.notch_width_scale = d.notch_width_scale;
                self.notch_size_preset = d.notch_size_preset;
                self.font_scale = d.font_scale;
                self.notch_power_mode = d.notch_power_mode;
                self.auto_battery_saver_on_dc = d.auto_battery_saver_on_dc;
                self.oled_pixel_shift_enabled = d.oled_pixel_shift_enabled;
            }
            ConfigSectionId::Appearance => {
                self.theme = d.theme;
                self.shape_mode = d.shape_mode;
                self.font_preset = d.font_preset;
                self.notch_expansion_style = d.notch_expansion_style;
                self.dock_bar_style = d.dock_bar_style;
                self.expanded_size_preset = d.expanded_size_preset;
                self.expanded_width_override = d.expanded_width_override;
                self.expanded_height_override = d.expanded_height_override;
                self.corner_roundness = d.corner_roundness;
                self.notch_corner_preset = d.notch_corner_preset;
                self.ui_density = d.ui_density;
                self.subtle_dot_grid_enabled = d.subtle_dot_grid_enabled;
                self.custom_accent_hex = d.custom_accent_hex;
                self.motion_preset = d.motion_preset;
                self.bouncy_animations_enabled = d.bouncy_animations_enabled;
                self.spring_speed_scale = d.spring_speed_scale;
                self.spring_damping_scale = d.spring_damping_scale;
                self.dock_reveal_speed = d.dock_reveal_speed;
                self.magnetic_edge_pull_strength = d.magnetic_edge_pull_strength;
                self.snap_break_distance_px = d.snap_break_distance_px;
                self.droplet_ripple_intensity = d.droplet_ripple_intensity;
                self.accent_override = d.accent_override;
                self.ambient_glow_strength = d.ambient_glow_strength;
                self.specular_rim_intensity = d.specular_rim_intensity;
                self.gooey_liquid_merge_enabled = d.gooey_liquid_merge_enabled;
                self.beat_reactive_glow_enabled = d.beat_reactive_glow_enabled;
                self.animated_tab_icons_enabled = d.animated_tab_icons_enabled;
                self.magnetic_hover_buttons_enabled = d.magnetic_hover_buttons_enabled;
                self.mascot_eyes_enabled = d.mascot_eyes_enabled;
                self.mascot_peek_enabled = d.mascot_peek_enabled;
                self.mascot_peek_interval_secs = d.mascot_peek_interval_secs;
                self.mascot_peek_duration_secs = d.mascot_peek_duration_secs;
                self.mascot_expr_enabled = d.mascot_expr_enabled;
                self.mascot_cursor_tracking = d.mascot_cursor_tracking;
                self.mascot_eye_size = d.mascot_eye_size;
                self.mascot_single_expr_per_peek = d.mascot_single_expr_per_peek;
                self.mascot_eye_tint = d.mascot_eye_tint;
                self.mascot_context_aware_enabled = d.mascot_context_aware_enabled;
                self.island_custom_x_frac = d.island_custom_x_frac;
                self.island_custom_y_px = d.island_custom_y_px;
            }
            ConfigSectionId::Pages => {
                self.pages = d.pages;
                self.remember_last_tab = d.remember_last_tab;
                self.default_open_tab = d.default_open_tab;
                self.normalize_pages();
            }
            ConfigSectionId::Widgets => {
                self.dock_on_notch_body = d.dock_on_notch_body;
                self.widgets = d.widgets;
                self.dev_status_custom_note = d.dev_status_custom_note;
                self.dev_status_file_path = d.dev_status_file_path;
                self.live_ticker_mode = d.live_ticker_mode;
                self.live_ticker_fx_pairs = d.live_ticker_fx_pairs;
                self.live_ticker_crypto = d.live_ticker_crypto;
                self.live_ticker_stocks = d.live_ticker_stocks;
                self.live_ticker_sports = d.live_ticker_sports;
                self.clock_analog_face = d.clock_analog_face;
                self.weather_ambient_motion = d.weather_ambient_motion;
                self.normalize_widgets();
            }
            ConfigSectionId::MusicLyrics => {
                self.media_ambient_glow = d.media_ambient_glow;
                self.album_liquid_bg_enabled = d.album_liquid_bg_enabled;
                self.album_liquid_bg_intensity = d.album_liquid_bg_intensity;
                self.media_bg_mode = d.media_bg_mode;
                self.media_bg_custom_rgb = d.media_bg_custom_rgb;
                self.lyrics_mode = d.lyrics_mode;
                self.floating_lyrics_style = d.floating_lyrics_style;
                self.lyrics_font_scale = d.lyrics_font_scale;
                self.float_lyrics_max_width = d.float_lyrics_max_width;
                self.marquee_speed_px_s = d.marquee_speed_px_s;
                self.visualizer_enabled = d.visualizer_enabled;
                self.visualizer_sensitivity = d.visualizer_sensitivity;
                self.visualizer_style = d.visualizer_style;
                self.album_art_style = d.album_art_style;
                self.compact_album_progress_ring = d.compact_album_progress_ring;
                self.track_change_toast_enabled = d.track_change_toast_enabled;
                self.track_change_toast_secs = d.track_change_toast_secs;
            }
            ConfigSectionId::Ai => {
                self.ai_provider = d.ai_provider;
                self.ai_model = d.ai_model;
                self.ai_live_model = d.ai_live_model;
                self.local_ai_base_url = d.local_ai_base_url;
                self.local_ai_model = d.local_ai_model;
                self.ai_web_search = d.ai_web_search;
                self.ai_auto_fallback = d.ai_auto_fallback;
                self.ai_active_persona = d.ai_active_persona;
                self.ai_quick_action_mode = d.ai_quick_action_mode;
                self.dictation_hold_mode = d.dictation_hold_mode;
                self.tts_voice_pref = d.tts_voice_pref;
                self.ocr_language = d.ocr_language;
                self.ocr_use_gemini_vision = d.ocr_use_gemini_vision;
                self.ocr_vision_fallback = d.ocr_vision_fallback;
            }
            ConfigSectionId::Prayer => {
                self.prayer = d.prayer;
                self.show_prayer_in_idle_pill = d.show_prayer_in_idle_pill;
                self.prayer_pre_countdown_enabled = d.prayer_pre_countdown_enabled;
            }
            ConfigSectionId::ShelfClipboard => {
                self.clipboard_history_enabled = d.clipboard_history_enabled;
                self.clipboard_ignore_passwords = d.clipboard_ignore_passwords;
                self.otp_detector_enabled = d.otp_detector_enabled;
                self.shelf_auto_clean_mins = d.shelf_auto_clean_mins;
                self.downloads_auto_shelf_enabled = d.downloads_auto_shelf_enabled;
                self.downloads_auto_shelf_ttl_mins = d.downloads_auto_shelf_ttl_mins;
                self.drag_detect_margin_px = d.drag_detect_margin_px;
                self.transform_presets = d.transform_presets;
                self.transform_custom_dir = d.transform_custom_dir;
            }
            ConfigSectionId::Recorder => {
                self.recorder = d.recorder;
                self.focus_sound_preset = d.focus_sound_preset;
                self.focus_sound_volume = d.focus_sound_volume;
                self.focus_deep_sync_dnd = d.focus_deep_sync_dnd;
                self.focus_break_mins = d.focus_break_mins;
                self.focus_auto_cycle = d.focus_auto_cycle;
                self.focus_custom_audio_enabled = d.focus_custom_audio_enabled;
                self.focus_custom_audio_path = d.focus_custom_audio_path;
                self.focus_mute_notifications = d.focus_mute_notifications;
                self.focus_distraction_guard_enabled = d.focus_distraction_guard_enabled;
                self.focus_distraction_keywords = d.focus_distraction_keywords;
                self.recorder_include_nens = d.recorder_include_nens;
            }
            ConfigSectionId::PhoneDrop => {
                self.phone_drop.auto_sync_clipboard_to_phone = d.phone_drop.auto_sync_clipboard_to_phone;
                self.phone_drop.phone_battery_alerts = d.phone_drop.phone_battery_alerts;
                self.phone_drop.phone_notifications_in_notch = d.phone_drop.phone_notifications_in_notch;
                self.phone_drop.cloudflare_tunnel_enabled = d.phone_drop.cloudflare_tunnel_enabled;
                self.phone_drop.strict_lan_encryption = d.phone_drop.strict_lan_encryption;
                self.phone_drop.virtual_cam_enabled = d.phone_drop.virtual_cam_enabled;
                self.phone_drop.receive_dir = d.phone_drop.receive_dir;
                self.phone_drop_instant_clipboard_sync = d.phone_drop_instant_clipboard_sync;
            }
            ConfigSectionId::HudPopups => {
                self.hud = d.hud;
                self.privacy_indicators_enabled = d.privacy_indicators_enabled;
                self.notifications_in_notch_enabled = d.notifications_in_notch_enabled;
                self.meeting_auto_dnd_enabled = d.meeting_auto_dnd_enabled;
                self.process_monitor_enabled = d.process_monitor_enabled;
                self.process_monitor_chime = d.process_monitor_chime;
                self.caps_lock_notice_enabled = d.caps_lock_notice_enabled;
                self.battery_health_alerts_enabled = d.battery_health_alerts_enabled;
                self.battery_80_alert_enabled = d.battery_80_alert_enabled;
                self.battery_low_20_alert_enabled = d.battery_low_20_alert_enabled;
                self.bt_low_battery_alert_enabled = d.bt_low_battery_alert_enabled;
                self.resource_spike_alert_enabled = d.resource_spike_alert_enabled;
                self.daily_glance_enabled = d.daily_glance_enabled;
                self.smart_greeting_on_wake = d.smart_greeting_on_wake;
                self.show_system_monitor = d.show_system_monitor;
                self.show_network_in_monitor = d.show_network_in_monitor;
                self.show_telemetry_pill = d.show_telemetry_pill;
                self.show_header_system_stats = d.show_header_system_stats;
                self.muted_notification_apps = d.muted_notification_apps;
            }
            ConfigSectionId::Calendar => {
                self.calendar_live_pill_enabled = d.calendar_live_pill_enabled;
                self.calendar_lead_mins = d.calendar_lead_mins;
                self.calendar_sync_interval_mins = d.calendar_sync_interval_mins;
                self.calendar_subscriptions = d.calendar_subscriptions;
            }
        }
    }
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

    /// Ensures `widgets` contains every `WidgetId` exactly once while preserving user order.
    pub fn normalize_widgets(&mut self) {
        let mut out: Vec<WidgetSlotConfig> = Vec::with_capacity(WidgetId::ALL.len());
        for w in &self.widgets {
            if !out.iter().any(|e| e.id == w.id) {
                let mut clean = *w;
                if let Some(sp) = clean.span {
                    if !supported_spans(clean.id).contains(&sp) {
                        clean.span = None;
                    }
                }
                out.push(clean);
            }
        }
        for id in WidgetId::ALL {
            if !out.iter().any(|e| e.id == id) {
                out.push(WidgetSlotConfig::new(id));
            }
        }
        self.widgets = out;
    }

    pub fn widget_slot(&self, id: WidgetId) -> WidgetSlotConfig {
        self.widgets
            .iter()
            .copied()
            .find(|w| w.id == id)
            .unwrap_or_else(|| WidgetSlotConfig::new(id))
    }

    pub fn widget_slot_mut(&mut self, id: WidgetId) -> &mut WidgetSlotConfig {
        self.normalize_widgets();
        let pos = self
            .widgets
            .iter()
            .position(|w| w.id == id)
            .unwrap_or(0);
        &mut self.widgets[pos]
    }

    /// Swaps the positions of two widget cards inside the Snap-Grid, preserving all flags/coords.
    pub fn swap_widget_slots(&mut self, a: WidgetId, b: WidgetId) -> bool {
        if a == b {
            return false;
        }
        self.normalize_widgets();
        let Some(ia) = self.widgets.iter().position(|w| w.id == a) else {
            return false;
        };
        let Some(ib) = self.widgets.iter().position(|w| w.id == b) else {
            return false;
        };
        self.widgets.swap(ia, ib);
        true
    }

    /// Moves `dragged` into the slot index currently occupied by `target`, shifting intervening items cleanly.
    pub fn move_widget_slot_before(&mut self, dragged: WidgetId, target: WidgetId) -> bool {
        if dragged == target {
            return false;
        }
        self.normalize_widgets();
        let Some(from_idx) = self.widgets.iter().position(|w| w.id == dragged) else {
            return false;
        };
        let Some(to_idx) = self.widgets.iter().position(|w| w.id == target) else {
            return false;
        };
        if from_idx == to_idx {
            return false;
        }
        let item = self.widgets.remove(from_idx);
        let insert_idx = to_idx.min(self.widgets.len());
        self.widgets.insert(insert_idx, item);
        true
    }

    /// Restores default Bento widget order and default spans while preserving enabled/detached/pin flags.
    pub fn reset_widgets_layout(&mut self) {
        self.normalize_widgets();
        let mut by_id: Vec<WidgetSlotConfig> = Vec::with_capacity(WidgetId::ALL.len());
        for id in WidgetId::ALL {
            let mut slot = self.widget_slot(id);
            slot.span = None;
            by_id.push(slot);
        }
        self.widgets = by_id;
    }
}

pub fn default_widgets_config() -> Vec<WidgetSlotConfig> {
    WidgetId::ALL
        .iter()
        .copied()
        .map(WidgetSlotConfig::new)
        .collect()
}

