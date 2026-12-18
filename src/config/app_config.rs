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
            clock_12h_format: true,
            bouncy_animations_enabled: true,
            clipboard_ignore_passwords: true,
            caps_lock_notice_enabled: true,
            hidden_apps: Vec::new(),
            exclude_from_capture: true,
            oled_pixel_shift_enabled: false,
            resource_spike_alert_enabled: true,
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

