use super::super::*;

impl AppState {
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
            TrayAction::ExportDiagnostics => {
                match crate::widgets::diagnostics::export_diagnostics_zip(&self.config, &self.monitors) {
                    Ok(p) => {
                        crate::widgets::diagnostics::reveal_in_explorer(&p);
                        let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("diagnostics.zip");
                        self.set_status(format!("Exported {fname}"));
                    }
                    Err(e) => self.set_status(format!("Diagnostics failed: {e}")),
                }
                self.dirty = true;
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
            let opts = RecordJobOptions::from_config(x, y, w, h, &self.config.recorder)
                .with_include_nens(self.config.recorder_include_nens);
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

    pub fn refresh_live_state(&mut self) {
        self.live_state = self.live_session.snapshot();
        if let Some(err) = &self.live_state.last_error {
            self.set_status(err.clone());
        }
        self.recompute_targets();
        self.dirty = true;
    }


    pub(super) fn exec_media_focus(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        action: UiAction,
        wants_focus: &mut bool,
    ) -> Result<(), UiAction> {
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
                let prev_active = self.active_page;
                let page_changed = prev_active != page;
                self.webcam_overlay_open = false;
                self.vol_popover_open = false;
                self.vol_popover_hover = false;
                self.shelf_ctx_menu = None;
                self.active_page = page;
                self.ai_show_history_menu = false;
                self.ai_show_model_menu = false;
                self.rec_out_menu_open = false;
                self.rec_in_menu_open = false;
                if page_changed {
                    self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                    self.content_sharpness_t.snap(1.0);
                    if self.config.bouncy_animations_enabled
                        && self.config.motion_preset != MotionPreset::ReducedMotion
                        && !self.is_ultra_battery_saver()
                        && !self.is_light_power_mode()
                    {
                        self.dock_icon_kicks[page as usize].impulse(8.5);
                    }
                }
                let keep_focus = (page == CarouselPage::Ai && self.focused_field == FocusedField::AiPrompt)
                    || (page == CarouselPage::Focus
                        && self.focused_field == FocusedField::FocusCustomDuration)
                    || (page == CarouselPage::Shelf && self.focused_field == FocusedField::ClipSearch)
                    || (page == CarouselPage::Calendar && self.focused_field.is_calendar_form());
                if !keep_focus {
                    self.focused_field = FocusedField::None;
                }
                if page == CarouselPage::Music {
                    self.maybe_fetch_lyrics(hwnd.0 as usize);
                }
                if page != CarouselPage::Widgets {
                    self.set_widgets_edit_mode(false);
                    self.set_widgets_float_mode(false);
                }
                self.begin_page_transition(prev_active, page, None);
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
                self.shelf_ctx_menu = None;
                let pages = self.enabled_pages();
                let cur_idx = pages.iter().position(|&p| p == self.active_page).unwrap_or(0);
                let prev = if cur_idx == 0 { pages.len() - 1 } else { cur_idx - 1 };
                let page = pages[prev];
                let prev_active = self.active_page;
                self.active_page = page;
                self.ai_show_history_menu = false;
                self.ai_show_model_menu = false;
                self.rec_out_menu_open = false;
                self.rec_in_menu_open = false;
                let keep_focus = (page == CarouselPage::Ai && self.focused_field == FocusedField::AiPrompt)
                    || (page == CarouselPage::Focus
                        && self.focused_field == FocusedField::FocusCustomDuration)
                    || (page == CarouselPage::Shelf && self.focused_field == FocusedField::ClipSearch)
                    || (page == CarouselPage::Calendar && self.focused_field.is_calendar_form());
                if !keep_focus {
                    self.focused_field = FocusedField::None;
                }
                if page == CarouselPage::Music {
                    self.maybe_fetch_lyrics(hwnd.0 as usize);
                }
                self.content_sharpness_t.snap(1.0);
                if self.config.bouncy_animations_enabled
                    && self.config.motion_preset != MotionPreset::ReducedMotion
                    && !self.is_ultra_battery_saver()
                    && !self.is_light_power_mode()
                {
                    self.dock_icon_kicks[page as usize].impulse(8.5);
                }
                if page != CarouselPage::Widgets {
                    self.set_widgets_edit_mode(false);
                    self.set_widgets_float_mode(false);
                }
                self.begin_page_transition(prev_active, page, Some(-1.0));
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
                self.shelf_ctx_menu = None;
                let pages = self.enabled_pages();
                let cur_idx = pages.iter().position(|&p| p == self.active_page).unwrap_or(0);
                let next = (cur_idx + 1) % pages.len().max(1);
                let page = pages[next];
                let prev_active = self.active_page;
                self.active_page = page;
                self.ai_show_history_menu = false;
                self.ai_show_model_menu = false;
                self.rec_out_menu_open = false;
                self.rec_in_menu_open = false;
                let keep_focus = (page == CarouselPage::Ai && self.focused_field == FocusedField::AiPrompt)
                    || (page == CarouselPage::Focus
                        && self.focused_field == FocusedField::FocusCustomDuration)
                    || (page == CarouselPage::Shelf && self.focused_field == FocusedField::ClipSearch)
                    || (page == CarouselPage::Calendar && self.focused_field.is_calendar_form());
                if !keep_focus {
                    self.focused_field = FocusedField::None;
                }
                if page == CarouselPage::Music {
                    self.maybe_fetch_lyrics(hwnd.0 as usize);
                }
                self.content_sharpness_t.snap(1.0);
                if self.config.bouncy_animations_enabled
                    && self.config.motion_preset != MotionPreset::ReducedMotion
                    && !self.is_ultra_battery_saver()
                    && !self.is_light_power_mode()
                {
                    self.dock_icon_kicks[page as usize].impulse(8.5);
                }
                if page != CarouselPage::Widgets {
                    self.set_widgets_edit_mode(false);
                    self.set_widgets_float_mode(false);
                }
                self.begin_page_transition(prev_active, page, Some(1.0));
                let next_target = self.page_pos.target.round() + 1.0;
                self.page_pos.set_target(next_target);
                self.sync_webcam_activation(hwnd);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::OpenSettingsSection(sec) => {
                if self.config.motion_preset != MotionPreset::ReducedMotion {
                    self.gear_nudge_spring.impulse(6.0);
                }
                crate::win32::settings_window::open_or_focus(
                    hwnd,
                    &self.config,
                    &self.api_key,
                    &self.monitors,
                    sec,
                );
            }
            UiAction::MediaPrev => {
                let now_ms = get_tick_ms();
                if now_ms.saturating_sub(self.last_media_skip_ms) < 220 {
                    return Ok(());
                }
                self.last_media_skip_ms = now_ms;
                if self.config.motion_preset != MotionPreset::ReducedMotion
                    && !self.is_ultra_battery_saver()
                {
                    self.media_prev_kick.impulse(-22.0);
                }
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
                let now_ms = get_tick_ms();
                if now_ms.saturating_sub(self.last_media_skip_ms) < 220 {
                    return Ok(());
                }
                self.last_media_skip_ms = now_ms;
                if self.config.motion_preset != MotionPreset::ReducedMotion
                    && !self.is_ultra_battery_saver()
                {
                    self.media_next_kick.impulse(22.0);
                }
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
                } else if let Ok(st) = crate::widgets::audio_power::set_default_endpoint_volume_mt(None, true) {
                    self.volume = st;
                }
                self.sync_remote_pc_status();
                self.mute_shake_t.snap(0.0);
                self.mute_shake_t.velocity = 14.0;
                self.mute_shake_t.set_target(0.0);
                self.show_hud(HudKind::Volume, 2200);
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
                } else if let Ok(st) = crate::widgets::audio_power::set_default_endpoint_volume_mt(Some(ratio), false) {
                    self.volume = st;
                }
                self.sync_remote_pc_status();
                self.recompute_targets();
                self.dirty = true;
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
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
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
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusSetVolume(vol) => {
                let v = vol.clamp(0.0, 1.0);
                self.config.focus_sound_volume = v;
                self.focus_sounds.set_volume(v);
                self.sync_remote_pc_status();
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
                    self.sync_remote_pc_status();
                    self.push_focus_to_phone(None);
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
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusTimerToggle => {
                if self.focus_timer_rem_secs <= 0.5 {
                    self.focus_timer_rem_secs = self.focus_timer_total_secs.max(1) as f32;
                }
                self.focus_timer_running = !self.focus_timer_running;
                self.focus_side_paused = false;
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusTimerReset => {
                self.focus_is_break = false;
                self.focus_timer_running = false;
                self.focus_side_paused = false;
                self.focus_timer_rem_secs = self.focus_timer_total_secs.max(1) as f32;
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusSetMode(mode) => {
                if self.focus_timer_mode != mode {
                    self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                    self.focus_timer_mode = mode;
                    if self.focused_field == FocusedField::FocusCustomDuration {
                        self.focused_field = FocusedField::None;
                        self.focus_custom_input.clear();
                    }
                    self.seg_focus_mode_t.set_target(match mode {
                        FocusTimerMode::Pomodoro => 0.0,
                        FocusTimerMode::Timer => 1.0,
                        FocusTimerMode::Stopwatch => 2.0,
                    });
                    self.sync_remote_pc_status();
                    self.push_focus_to_phone(None);
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::FocusSetSubTab(sub_tab) => {
                if self.focus_sub_tab != sub_tab {
                    self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                    self.focus_sub_tab = sub_tab;
                    self.seg_focus_tab_t.set_target(sub_tab.index() as f32);
                    if self.config.motion_preset == MotionPreset::ReducedMotion
                        || self.is_ultra_battery_saver()
                    {
                        self.focus_sub_trans_t.snap(1.0);
                        self.seg_focus_tab_t.snap(sub_tab.index() as f32);
                    } else {
                        self.focus_sub_trans_t.snap(0.0);
                        self.focus_sub_trans_t.set_target(1.0);
                    }
                    self.focus_mixer_scroll_x = 0.0;
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::FocusCustomDurationFocus => {
                if self.focus_timer_mode != FocusTimerMode::Stopwatch {
                    self.focused_field = FocusedField::FocusCustomDuration;
                    *wants_focus = true;
                    self.dirty = true;
                }
            }
            UiAction::FocusCustomDurationApply => {
                if let Some(secs) = parse_custom_duration_mm_ss(&self.focus_custom_input) {
                    let lbl = format!("{:02}:{:02}", secs / 60, secs % 60);
                    match self.focus_timer_mode {
                        FocusTimerMode::Pomodoro => {
                            self.focus_is_break = false;
                            self.focus_timer_total_secs = secs;
                            self.focus_timer_rem_secs = secs as f32;
                            self.focus_timer_running = false;
                            self.focus_side_paused = false;
                            self.set_status(format!("Pomodoro set to {lbl}"));
                        }
                        FocusTimerMode::Timer => {
                            self.quick_timer_total_secs = secs;
                            self.quick_timer_rem_secs = secs as f32;
                            self.quick_timer_running = false;
                            self.quick_timer_side_paused = false;
                            self.set_status(format!("Timer set to {lbl}"));
                        }
                        FocusTimerMode::Stopwatch => {}
                    }
                    self.focus_custom_input.clear();
                    self.focused_field = FocusedField::None;
                    self.sync_remote_pc_status();
                    self.push_focus_to_phone(None);
                    self.recompute_targets();
                } else {
                    self.set_status("Enter MM:SS (e.g. 00:30 or 07:30)");
                }
                self.dirty = true;
            }
            UiAction::QuickTimerPreset(mins) => {
                let secs = mins.clamp(1, 180) * 60;
                self.quick_timer_total_secs = secs;
                self.quick_timer_rem_secs = secs as f32;
                self.quick_timer_running = false;
                self.quick_timer_side_paused = false;
                self.set_status(format!("Quick Timer set to {mins}m"));
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::QuickTimerPresetSecs(raw_secs) => {
                let secs = raw_secs.clamp(CUSTOM_TIMER_MIN_SECS, CUSTOM_TIMER_MAX_SECS);
                self.quick_timer_total_secs = secs;
                self.quick_timer_rem_secs = secs as f32;
                self.quick_timer_running = false;
                self.quick_timer_side_paused = false;
                self.set_status(format!("Timer set to {:02}:{:02}", secs / 60, secs % 60));
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::QuickTimerNudge(delta_secs) => {
                let base = self.quick_timer_rem_secs.round() as i32;
                let next = (base + delta_secs).clamp(1, 180 * 60) as u32;
                self.quick_timer_rem_secs = next as f32;
                if !self.quick_timer_running {
                    self.quick_timer_total_secs = next;
                }
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.dirty = true;
            }
            UiAction::QuickTimerToggle => {
                if self.quick_timer_rem_secs <= 0.5 {
                    self.quick_timer_rem_secs = self.quick_timer_total_secs.max(1) as f32;
                }
                self.quick_timer_running = !self.quick_timer_running;
                self.quick_timer_side_paused = false;
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::QuickTimerReset => {
                self.quick_timer_running = false;
                self.quick_timer_side_paused = false;
                self.quick_timer_rem_secs = self.quick_timer_total_secs.max(1) as f32;
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::StopwatchToggle => {
                self.stopwatch_running = !self.stopwatch_running;
                self.stopwatch_side_paused = false;
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::StopwatchReset => {
                self.stopwatch_running = false;
                self.stopwatch_side_paused = false;
                self.stopwatch_elapsed_secs = 0.0;
                self.stopwatch_laps.clear();
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::StopwatchLap => {
                if self.stopwatch_running || self.stopwatch_elapsed_secs > 0.05 {
                    self.stopwatch_laps.insert(0, self.stopwatch_elapsed_secs);
                    self.stopwatch_laps.truncate(8);
                    self.dirty = true;
                }
            }
            UiAction::FocusIslandTogglePause => {
                if let Some((mode, _, running, _)) = self.left_island_timer_snapshot() {
                    match mode {
                        FocusTimerMode::Pomodoro => {
                            if running {
                                self.focus_timer_running = false;
                                self.focus_side_paused = true;
                                self.set_status("Focus timer paused");
                            } else {
                                if self.focus_timer_rem_secs <= 0.5 {
                                    self.focus_timer_rem_secs = self.focus_timer_total_secs.max(1) as f32;
                                }
                                self.focus_timer_running = true;
                                self.focus_side_paused = false;
                                self.set_status("Focus timer resumed");
                            }
                        }
                        FocusTimerMode::Timer => {
                            if running {
                                self.quick_timer_running = false;
                                self.quick_timer_side_paused = true;
                                self.set_status("Quick Timer paused");
                            } else {
                                if self.quick_timer_rem_secs <= 0.5 {
                                    self.quick_timer_rem_secs = self.quick_timer_total_secs.max(1) as f32;
                                }
                                self.quick_timer_running = true;
                                self.quick_timer_side_paused = false;
                                self.set_status("Quick Timer resumed");
                            }
                        }
                        FocusTimerMode::Stopwatch => {
                            if running {
                                self.stopwatch_running = false;
                                self.stopwatch_side_paused = true;
                                self.set_status("Stopwatch paused");
                            } else {
                                self.stopwatch_running = true;
                                self.stopwatch_side_paused = false;
                                self.set_status("Stopwatch resumed");
                            }
                        }
                    }
                    self.sync_remote_pc_status();
                    self.push_focus_to_phone(None);
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::FocusIslandStop => {
                if let Some((mode, _, _, _)) = self.left_island_timer_snapshot() {
                    match mode {
                        FocusTimerMode::Pomodoro => {
                            self.focus_is_break = false;
                            self.focus_timer_running = false;
                            self.focus_side_paused = false;
                            self.focus_timer_rem_secs = self.focus_timer_total_secs.max(1) as f32;
                            self.set_status("Focus timer stopped");
                        }
                        FocusTimerMode::Timer => {
                            self.quick_timer_running = false;
                            self.quick_timer_side_paused = false;
                            self.quick_timer_rem_secs = self.quick_timer_total_secs.max(1) as f32;
                            self.set_status("Quick Timer stopped");
                        }
                        FocusTimerMode::Stopwatch => {
                            self.stopwatch_running = false;
                            self.stopwatch_side_paused = false;
                            self.stopwatch_elapsed_secs = 0.0;
                            self.stopwatch_laps.clear();
                            self.set_status("Stopwatch reset");
                        }
                    }
                    self.sync_remote_pc_status();
                    self.push_focus_to_phone(None);
                    self.recompute_targets();
                    self.dirty = true;
                }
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
            UiAction::HeaderToggleRecorder => {
                self.webcam_overlay_open = false;
                self.notif_inbox_open = false;
                if self.lifecycle != NotchLifecycle::Expanded || self.active_page != CarouselPage::Record {
                    self.expand_page(CarouselPage::Record);
                } else if self.screen_recorder.is_recording() {
                    self.rec_countdown_until_ms = None;
                    self.rec_banner_until_ms = None;
                    self.rec_pending_target_rect = None;
                    self.screen_recorder
                        .stop_with_capture_policy(self.config.exclude_from_capture);
                    self.recompute_targets();
                    self.dirty = true;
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
            UiAction::WebcamClose => {
                self.webcam_overlay_open = false;
                if self.active_page == CarouselPage::Mirror {
                    let fallback = self
                        .enabled_pages()
                        .into_iter()
                        .find(|&p| p != CarouselPage::Mirror)
                        .unwrap_or(CarouselPage::Music);
                    self.active_page = fallback;
                    self.begin_page_transition(CarouselPage::Mirror, fallback, None);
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
                self.seg_rec_target_t.set_target(match t {
                    RecTarget::FullScreen => 0.0,
                    RecTarget::Region => 1.0,
                    RecTarget::ActiveWindow => 2.0,
                });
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
                self.seg_rec_format_t.set_target(match f {
                    RecFormat::Mp4 => 0.0,
                    RecFormat::Gif => 1.0,
                });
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
                self.config.recorder_include_nens = !self.config.recorder.exclude_notch;
                let _ = crate::config::save_config(&self.config);
                if self.screen_recorder.is_recording() && !hwnd.0.is_null() {
                    let excl = self.config.recorder.exclude_notch;
                    crate::win32::window::apply_capture_exclusion(hwnd, excl);
                    crate::win32::floating_widget::set_all_floating_capture_excluded(excl);
                }
                self.dirty = true;
            }
            UiAction::RecorderToggleIncludeNens => {
                self.config.recorder_include_nens = !self.config.recorder_include_nens;
                self.config.recorder.exclude_notch = !self.config.recorder_include_nens;
                let _ = crate::config::save_config(&self.config);
                if self.screen_recorder.is_recording() && !hwnd.0.is_null() {
                    let excl = !self.config.recorder_include_nens;
                    crate::win32::window::apply_capture_exclusion(hwnd, excl);
                    crate::win32::floating_widget::set_all_floating_capture_excluded(excl);
                }
                self.set_status(if self.config.recorder_include_nens {
                    "Nens visible in recordings"
                } else {
                    "Nens hidden from recordings"
                });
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
            UiAction::RecorderCycleOutputDevice => {
                let devs = crate::widgets::audio_power::enumerate_audio_outputs();
                let next_id = crate::widgets::audio_power::cycle_audio_device_id(
                    self.config.recorder.audio_output_device_id.as_deref(),
                    &devs,
                );
                let label = crate::widgets::audio_power::audio_device_label(next_id.as_deref(), &devs);
                self.config.recorder.audio_output_device_id = next_id.clone();
                crate::widgets::audio_power::set_configured_loopback_device_id(next_id);
                let _ = crate::config::save_config(&self.config);
                self.set_status(format!("Audio Out: {label}"));
                self.dirty = true;
            }
            UiAction::RecorderCycleInputDevice => {
                let devs = crate::widgets::audio_power::enumerate_audio_inputs();
                let next_id = crate::widgets::audio_power::cycle_audio_device_id(
                    self.config.recorder.audio_input_device_id.as_deref(),
                    &devs,
                );
                let label = crate::widgets::audio_power::audio_device_label(next_id.as_deref(), &devs);
                self.config.recorder.audio_input_device_id = next_id;
                let _ = crate::config::save_config(&self.config);
                self.set_status(format!("Mic: {label}"));
                self.dirty = true;
            }
            UiAction::RecorderToggleOutputMenu => {
                self.rec_out_menu_open = !self.rec_out_menu_open;
                self.rec_in_menu_open = false;
                if self.rec_out_menu_open {
                    self.rec_output_devices = crate::widgets::audio_power::enumerate_audio_outputs();
                }
                self.dirty = true;
            }
            UiAction::RecorderToggleInputMenu => {
                self.rec_in_menu_open = !self.rec_in_menu_open;
                self.rec_out_menu_open = false;
                if self.rec_in_menu_open {
                    self.rec_input_devices = crate::widgets::audio_power::enumerate_audio_inputs();
                }
                self.dirty = true;
            }
            UiAction::RecorderSelectOutputDevice(dev_id) => {
                let devs = if self.rec_output_devices.is_empty() {
                    crate::widgets::audio_power::enumerate_audio_outputs()
                } else {
                    self.rec_output_devices.clone()
                };
                let label = crate::widgets::audio_power::audio_device_label(dev_id.as_deref(), &devs);
                self.config.recorder.audio_output_device_id = dev_id.clone();
                crate::widgets::audio_power::set_configured_loopback_device_id(dev_id);
                self.rec_out_menu_open = false;
                let _ = crate::config::save_config(&self.config);
                self.set_status(format!("Audio Out: {label}"));
                self.dirty = true;
            }
            UiAction::RecorderSelectInputDevice(dev_id) => {
                let devs = if self.rec_input_devices.is_empty() {
                    crate::widgets::audio_power::enumerate_audio_inputs()
                } else {
                    self.rec_input_devices.clone()
                };
                let label = crate::widgets::audio_power::audio_device_label(dev_id.as_deref(), &devs);
                self.config.recorder.audio_input_device_id = dev_id;
                self.rec_in_menu_open = false;
                let _ = crate::config::save_config(&self.config);
                self.set_status(format!("Mic: {label}"));
                self.dirty = true;
            }
            UiAction::RecorderStart => {
                if self.screen_recorder.is_recording() {
                    self.screen_recorder
                        .stop_with_capture_policy(self.config.exclude_from_capture);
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
                self.screen_recorder
                    .stop_with_capture_policy(self.config.exclude_from_capture);
                self.recompute_targets();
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
                if let Some(upd) = self.available_update.clone() {
                    use crate::widgets::update_checker::{
                        spawn_download_and_apply_update, UpdateInstallPhase,
                    };
                    let in_progress = matches!(
                        self.update_download.phase,
                        UpdateInstallPhase::Downloading
                            | UpdateInstallPhase::Verifying
                            | UpdateInstallPhase::Extracting
                            | UpdateInstallPhase::Restarting
                    );
                    if !in_progress {
                        let dl_low = upd
                            .download_url
                            .split('?')
                            .next()
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        if upd.download_url.starts_with("https://")
                            && (dl_low.ends_with(".zip") || dl_low.ends_with(".exe"))
                        {
                            self.update_download.phase = UpdateInstallPhase::Downloading;
                            self.update_download.progress = 0.02;
                            self.update_download.status = "Downloading 0%...".into();
                            spawn_download_and_apply_update(
                                hwnd,
                                upd.clone(),
                                crate::win32::window::shared_update_progress(),
                            );
                            self.set_status(format!("Downloading {}...", upd.version_tag));
                        } else {
                            let _ = open_url_in_default_browser(&upd.html_url);
                            self.set_status(format!("Opened {} release", upd.version_tag));
                        }
                    }
                    self.dirty = true;
                }
            }
            UiAction::DismissUpdatePill => {
                self.update_pill_dismissed = true;
                self.update_pill_t.set_target(0.0);
                self.dirty = true;
            }
            UiAction::OnboardingSelectStyle(st) => {
                self.config.shape_mode = st;
                let _ = crate::config::save_config(&self.config);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::OnboardingSelectTheme(th) => {
                self.config.theme = th;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::OnboardingSelectMonitor(idx) => {
                if self.monitors.is_empty() || idx < self.monitors.len() {
                    self.config.monitor_index = idx;
                    let _ = crate::config::save_config(&self.config);
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::OnboardingToggleTab(pid) => {
                let enabled_cnt = self.config.pages.iter().filter(|p| p.enabled).count();
                if let Some(entry) = self.config.pages.iter_mut().find(|p| p.id == pid) {
                    if entry.enabled && enabled_cnt <= 1 {
                        return Ok(());
                    }
                    entry.enabled = !entry.enabled;
                    if !entry.enabled && self.active_page == crate::app::CarouselPage::from_page_id(pid) {
                        if let Some(first_p) = self.config.pages.iter().find(|p| p.enabled) {
                            self.active_page = crate::app::CarouselPage::from_page_id(first_p.id);
                        }
                    }
                }
                let _ = crate::config::save_config(&self.config);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::OnboardingNextStep => {
                let (next_step, finished) = advance_onboarding_step(self.onboarding_step);
                if !finished {
                    self.onboarding_step = next_step;
                    self.onboarding_step_dir = 1.0;
                    self.onboarding_step_t.snap(0.0);
                    self.onboarding_step_t.set_target(1.0);
                    self.focused_field = FocusedField::None;
                } else {
                    self.onboarding_active = false;
                    self.focused_field = FocusedField::None;
                    self.config.onboarding_completed = true;
                    let _ = crate::config::save_config(&self.config);
                    self.set_status("Welcome to Nens ✓");
                    self.recompute_targets();
                }
                self.dirty = true;
            }
            UiAction::OnboardingPrevStep => {
                let prev = retreat_onboarding_step(self.onboarding_step);
                if prev != self.onboarding_step {
                    self.onboarding_step = prev;
                    self.onboarding_step_dir = -1.0;
                    self.onboarding_step_t.snap(0.0);
                    self.onboarding_step_t.set_target(1.0);
                    self.focused_field = FocusedField::None;
                    self.dirty = true;
                }
            }
            UiAction::OnboardingSkip | UiAction::OnboardingFinish => {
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
                self.sync_remote_pc_status();
                self.push_focus_to_phone(None);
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
                    self.sync_remote_pc_status();
                    self.push_focus_to_phone(None);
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
            UiAction::ToggleMirrorSource(phone) => {
                self.mirror_use_phone_cam = phone;
                self.seg_mirror_t.set_target(if phone { 1.0 } else { 0.0 });
                self.sync_webcam_activation(hwnd);
                self.set_status(if phone { "Mirror: Phone Camera" } else { "Mirror: PC Webcam" });
                self.dirty = true;
            }
            UiAction::FocusMixerScroll(dir) => {
                let delta = (dir as f32) * 122.0;
                self.focus_mixer_scroll_x = (self.focus_mixer_scroll_x + delta)
                    .clamp(0.0, self.focus_mixer_max_scroll_x.max(0.0));
                self.dirty = true;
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
            UiAction::ExportDiagnosticsZip => {
                match crate::widgets::diagnostics::export_diagnostics_zip(&self.config, &self.monitors) {
                    Ok(p) => {
                        crate::widgets::diagnostics::reveal_in_explorer(&p);
                        let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("diagnostics.zip");
                        self.set_status(format!("Exported {fname}"));
                    }
                    Err(e) => self.set_status(format!("Diagnostics failed: {e}")),
                }
                self.dirty = true;
            }
            UiAction::ReportGithubIssue => {
                if let Ok(p) = crate::widgets::diagnostics::export_diagnostics_zip(&self.config, &self.monitors) {
                    crate::widgets::diagnostics::reveal_in_explorer(&p);
                }
                let url = crate::widgets::diagnostics::build_github_issue_url(&self.config, &self.monitors);
                let _ = open_url_in_default_browser(&url);
                self.set_status("Opened GitHub Issue & revealed ZIP");
                self.dirty = true;
            }
            UiAction::WidgetRefreshWeather => {
                crate::widgets::hud_monitors::spawn_fetch_local_weather(
                    hwnd,
                    self.config.prayer.latitude,
                    self.config.prayer.longitude,
                    get_tick_ms(),
                );
                self.set_status("Refreshing weather...");
                self.dirty = true;
            }
            UiAction::WidgetToggleClockAnalogFace => {
                self.config.clock_analog_face = !self.config.clock_analog_face;
                crate::config::request_debounced_config_save(&self.config, 350);
                self.set_status(if self.config.clock_analog_face {
                    "Clock: Analog OLED Face"
                } else {
                    "Clock: Digital Face"
                });
                self.dirty = true;
            }
            UiAction::LiveTickerCycleMode => {
                self.config.live_ticker_mode = self.config.live_ticker_mode.next();
                crate::config::request_debounced_config_save(&self.config, 350);
                let query = crate::widgets::live_ticker::LiveTickerQuery::from_config(&self.config);
                if query.enabled {
                    self.live_ticker_last_poll_ms = get_tick_ms();
                    crate::widgets::live_ticker::spawn_live_ticker_fetch(
                        hwnd.0 as usize,
                        query,
                        self.live_ticker.clone(),
                    );
                }
                self.set_status(format!("Ticker: {}", self.config.live_ticker_mode.label()));
                self.dirty = true;
            }
            UiAction::LiveTickerRefreshNow => {
                let query = crate::widgets::live_ticker::LiveTickerQuery::from_config(&self.config);
                if query.enabled {
                    self.live_ticker_last_poll_ms = get_tick_ms();
                    crate::widgets::live_ticker::spawn_live_ticker_fetch(
                        hwnd.0 as usize,
                        query,
                        self.live_ticker.clone(),
                    );
                    self.set_status(format!("Refreshing {}...", self.config.live_ticker_mode.label()));
                    self.dirty = true;
                }
            }
            UiAction::VitalsSetProcessSort(mode) => {
                self.vitals_proc_sort = mode;
                self.dirty = true;
            }
            UiAction::VitalsTerminateProcess(pid, name) => {
                match crate::widgets::hud_monitors::safe_terminate_process(pid, &name) {
                    Ok(()) => {
                        self.vitals_top_processes.retain(|p| p.pid != pid);
                        self.set_status(format!("Ended {name}"));
                    }
                    Err(e) => self.set_status(e),
                }
                self.dirty = true;
            }
            UiAction::WidgetLockPc => {
                let _ = crate::widgets::phone_drop::lock_workstation();
            }
            UiAction::WidgetToggleDnd => {
                self.deep_focus_active = !self.deep_focus_active;
                let msg = if self.deep_focus_active {
                    "Deep Focus DND enabled"
                } else {
                    "Deep Focus DND disabled"
                };
                self.set_status(msg);
                self.dirty = true;
            }
            UiAction::WidgetOpenBluetooth => {
                super::open_shell_target("ms-settings:bluetooth");
            }
            UiAction::WidgetSetPowerPlan(plan) => {
                match crate::widgets::audio_power::set_active_power_plan(plan) {
                    Ok(()) => {
                        self.windows_power_plan = plan;
                        self.set_status(format!("Power plan: {}", plan.label()));
                    }
                    Err(e) => self.set_status(e),
                }
                self.dirty = true;
            }
            UiAction::WidgetCycleNotchPowerMode => {
                let next = match self.config.notch_power_mode {
                    crate::config::NotchPowerMode::Normal => crate::config::NotchPowerMode::Light,
                    crate::config::NotchPowerMode::Light => {
                        crate::config::NotchPowerMode::UltraBatterySaver
                    }
                    crate::config::NotchPowerMode::UltraBatterySaver => {
                        crate::config::NotchPowerMode::Normal
                    }
                };
                self.config.notch_power_mode = next;
                self.apply_motion_preset();
                self.recompute_targets();
                let _ = crate::config::save_config(&self.config);
                self.set_status(format!("Notch Power: {}", next.label()));
                self.dirty = true;
            }
            UiAction::WidgetOpenQuickNotes => {
                self.shelf_mode = ShelfMode::Files;
                self.seg_shelf_t.snap(0.0);
                self.shelf_notes_open = true;
                self.refresh_notes_from_disk();
                self.expand_page(CarouselPage::Shelf);
                self.dirty = true;
            }
            UiAction::WidgetDetach(id) => {
                let slot = self.config.widget_slot_mut(id);
                slot.enabled = true;
                slot.detached = true;
                crate::config::request_debounced_config_save(&self.config, 350);
                self.set_status(format!("{} popped out to desktop", id.short_label()));
                self.dirty = true;
            }
            UiAction::WidgetDock(id) => {
                let slot = self.config.widget_slot_mut(id);
                slot.detached = false;
                crate::config::request_debounced_config_save(&self.config, 350);
                self.widget_pop_in_id = Some(id);
                self.set_status(format!("{} docked back to Notch", id.short_label()));
                self.dirty = true;
            }
            UiAction::WidgetDockAll => {
                self.config.normalize_widgets();
                for w in &mut self.config.widgets {
                    w.detached = false;
                }
                crate::config::request_debounced_config_save(&self.config, 350);
                self.set_status("All floating widgets docked to Notch");
                self.dirty = true;
            }
            UiAction::NoOp => {}
            UiAction::WidgetToggleAlwaysOnTop(id) => {
                let slot = self.config.widget_slot_mut(id);
                slot.always_on_top = !slot.always_on_top;
                let on = slot.always_on_top;
                crate::config::request_debounced_config_save(&self.config, 350);
                self.set_status(if on {
                    "Widget Always on Top: On"
                } else {
                    "Widget Always on Top: Off"
                });
                self.dirty = true;
            }
            UiAction::WidgetsToggleCustomize => {
                let next = !self.widgets_customize_mode;
                self.set_widgets_edit_mode(next);
            }
            UiAction::WidgetsToggleFloatMode => {
                let next = !self.widgets_float_mode;
                self.set_widgets_float_mode(next);
            }
            UiAction::WidgetsResetLayout => {
                self.config.reset_widgets_layout();
                crate::config::request_debounced_config_save(&self.config, 350);
                self.set_status("Widget layout reset to defaults");
                self.dirty = true;
            }
            UiAction::WidgetSetSpan(id, span) => {
                let resolved = if crate::config::supported_spans(id).contains(&span) {
                    span
                } else {
                    crate::config::WidgetSpan::nearest_supported(id, span.cols(), span.rows())
                };
                let slot = self.config.widget_slot_mut(id);
                slot.span = Some(resolved);
                crate::config::request_debounced_config_save(&self.config, 350);
                self.dirty = true;
            }
            UiAction::WidgetToggleEnabled(id) => {
                let slot = self.config.widget_slot_mut(id);
                slot.enabled = !slot.enabled;
                if !slot.enabled {
                    slot.detached = false;
                }
                crate::config::request_debounced_config_save(&self.config, 350);
                self.dirty = true;
            }
            UiAction::WidgetMoveOrder(id, dir) => {
                self.config.normalize_widgets();
                if let Some(pos) = self.config.widgets.iter().position(|w| w.id == id) {
                    let next_pos = if dir < 0 {
                        pos.saturating_sub(1)
                    } else {
                        (pos + 1).min(self.config.widgets.len().saturating_sub(1))
                    };
                    if next_pos != pos {
                        self.config.widgets.swap(pos, next_pos);
                        crate::config::request_debounced_config_save(&self.config, 350);
                        self.dirty = true;
                    }
                }
            }
            UiAction::TogglePrivacyTooltip => {
                self.privacy_tooltip_open = !self.privacy_tooltip_open;
                self.dirty = true;
            }
            UiAction::RecorderToggleClickRipple => {
                self.config.recorder.click_ripple_enabled = !self.config.recorder.click_ripple_enabled;
                let _ = crate::config::save_config(&self.config);
                self.dirty = true;
            }
            UiAction::RecorderTrimAdjustStart(delta) => {
                let max_start = (self.rec_trim_end_frac - 0.05).max(0.0);
                self.rec_trim_start_frac = (self.rec_trim_start_frac + delta).clamp(0.0, max_start);
                self.dirty = true;
            }
            UiAction::RecorderTrimAdjustEnd(delta) => {
                let min_end = (self.rec_trim_start_frac + 0.05).min(1.0);
                self.rec_trim_end_frac = (self.rec_trim_end_frac + delta).clamp(min_end, 1.0);
                self.dirty = true;
            }
            UiAction::RecorderQuickTrim => {
                if self.rec_trim_busy {
                    return Ok(());
                }
                if let Some(src) = self.rec_last_path.clone() {
                    if !src.exists() {
                        self.set_status("Last recording file not found");
                    } else {
                        self.rec_trim_busy = true;
                        let s_frac = self.rec_trim_start_frac;
                        let e_frac = self.rec_trim_end_frac;
                        let hwnd_raw = hwnd.0 as usize;
                        self.set_status("Trimming recording...");
                        std::thread::Builder::new()
                            .name("MyNotchRecTrim".into())
                            .spawn(move || {
                                use std::os::windows::process::CommandExt;
                                use crate::widgets::transform_studio::{
                                    execute_transform_job, find_ffmpeg_binary,
                                    probe_and_decode_preview_mta, SaveTarget, TransformOptions,
                                    TransformTool,
                                };
                                let dur = probe_and_decode_preview_mta(&src, 0.0, 64)
                                    .map(|r| r.probe.duration_secs)
                                    .filter(|d| *d > 0.2)
                                    .unwrap_or(10.0);
                                let s_sec = (dur * s_frac as f64).max(0.0);
                                let e_sec = (dur * e_frac as f64).max(s_sec + 0.4).min(dur);
                                let parent = src
                                    .parent()
                                    .map(|p| p.to_path_buf())
                                    .unwrap_or_else(|| std::env::temp_dir());
                                let stem = src
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("recording");
                                let ext = src
                                    .extension()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("mp4");
                                let stamp = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs())
                                    .unwrap_or(0);
                                let out_ff = parent.join(format!("{stem}_trim_{stamp}.{ext}"));

                                let res: Result<PathBuf, String> = if let Some(ff) = find_ffmpeg_binary() {
                                    let out_cmd = std::process::Command::new(&ff)
                                        .args([
                                            "-y",
                                            "-ss",
                                            &format!("{s_sec:.3}"),
                                            "-i",
                                            &src.to_string_lossy(),
                                            "-to",
                                            &format!("{:.3}", (e_sec - s_sec).max(0.4)),
                                            "-c",
                                            "copy",
                                            &out_ff.to_string_lossy(),
                                        ])
                                        .creation_flags(0x0800_0000)
                                        .output();
                                    match out_cmd {
                                        Ok(o) if o.status.success() && out_ff.exists() => Ok(out_ff),
                                        _ => {
                                            let mut opts = TransformOptions::default();
                                            opts.tool = TransformTool::VideoTrim;
                                            opts.save_target = SaveTarget::NextToOriginal;
                                            opts.trim_start_sec = s_sec.round() as u32;
                                            opts.trim_end_sec = e_sec.ceil() as u32;
                                            execute_transform_job(&[src.clone()], &opts, |_, _| {})
                                                .and_then(|o| {
                                                    o.outputs
                                                        .into_iter()
                                                        .next()
                                                        .ok_or_else(|| "Trim produced no output".to_string())
                                                })
                                        }
                                    }
                                } else {
                                    let mut opts = TransformOptions::default();
                                    opts.tool = TransformTool::VideoTrim;
                                    opts.save_target = SaveTarget::NextToOriginal;
                                    opts.trim_start_sec = s_sec.round() as u32;
                                    opts.trim_end_sec = e_sec.ceil() as u32;
                                    execute_transform_job(&[src], &opts, |_, _| {}).and_then(|o| {
                                        o.outputs
                                            .into_iter()
                                            .next()
                                            .ok_or_else(|| "Trim produced no output".to_string())
                                    })
                                };

                                crate::widgets::screen_recorder::set_rec_trim_result(res);
                                unsafe {
                                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                        Some(windows::Win32::Foundation::HWND(hwnd_raw as _)),
                                        crate::widgets::screen_recorder::WM_APP_REC_TRIM_DONE,
                                        windows::Win32::Foundation::WPARAM(0),
                                        windows::Win32::Foundation::LPARAM(0),
                                    );
                                }
                            })
                            .ok();
                    }
                } else {
                    self.set_status("Record a video first to trim");
                }
                self.dirty = true;
            }
            UiAction::LyricsOffsetDeltaMs(delta) => {
                self.lyrics_offset_ms = clamp_lyrics_offset_ms(self.lyrics_offset_ms + delta);
                self.dirty = true;
            }
            UiAction::LyricsOffsetReset => {
                self.lyrics_offset_ms = 0;
                self.dirty = true;
            }
            UiAction::CalendarPrevMonth => {
                let prev_ym = self.calendar_view_ym;
                let next_ym = crate::widgets::calendar::step_month_ym(prev_ym.0, prev_ym.1, -1);
                self.calendar_view_ym = next_ym;
                self.begin_calendar_month_transition(prev_ym, next_ym, Some(-1.0));
                self.dirty = true;
            }
            UiAction::CalendarNextMonth => {
                let prev_ym = self.calendar_view_ym;
                let next_ym = crate::widgets::calendar::step_month_ym(prev_ym.0, prev_ym.1, 1);
                self.calendar_view_ym = next_ym;
                self.begin_calendar_month_transition(prev_ym, next_ym, Some(1.0));
                self.dirty = true;
            }
            UiAction::CalendarSelectDay(y, m, d) => {
                let prev_ym = self.calendar_view_ym;
                let prev_ymd = self.calendar_selected_ymd;
                self.calendar_selected_ymd = (y, m, d);
                self.calendar_view_ym = (y, m);
                self.calendar_agenda_scroll = 0.0;
                if prev_ym != (y, m) {
                    self.begin_calendar_month_transition(prev_ym, (y, m), None);
                } else {
                    self.sync_calendar_selection_spring(false);
                }
                if prev_ymd != (y, m, d) {
                    self.trigger_calendar_agenda_transition();
                }
                if self.calendar_form_open && self.calendar_editing_id.is_none() {
                    self.calendar_form_date = crate::widgets::calendar::format_ymd((y, m, d));
                }
                self.dirty = true;
            }
            UiAction::CalendarJumpToday => {
                let (today, _, _) = crate::widgets::calendar::local_today_and_tz();
                let prev_ym = self.calendar_view_ym;
                let prev_ymd = self.calendar_selected_ymd;
                self.calendar_selected_ymd = today;
                self.calendar_view_ym = (today.0, today.1);
                self.calendar_agenda_scroll = 0.0;
                if prev_ym != (today.0, today.1) {
                    self.begin_calendar_month_transition(prev_ym, (today.0, today.1), None);
                } else {
                    self.sync_calendar_selection_spring(false);
                }
                if prev_ymd != today {
                    self.trigger_calendar_agenda_transition();
                }
                self.dirty = true;
            }
            UiAction::CalendarJumpToUpcoming => {
                if let Some(up) = self.active_upcoming_calendar_event() {
                    self.calendar_selected_ymd = up.event.date_ymd;
                    self.calendar_view_ym = (up.event.date_ymd.0, up.event.date_ymd.1);
                } else {
                    let (today, _, _) = crate::widgets::calendar::local_today_and_tz();
                    self.calendar_selected_ymd = today;
                    self.calendar_view_ym = (today.0, today.1);
                }
                self.set_calendar_form_open(false);
                self.sync_calendar_selection_spring(true);
                self.calendar_agenda_scroll = 0.0;
                self.expand_page(CarouselPage::Calendar);
            }
            UiAction::CalendarOpenNewForm => {
                self.set_calendar_form_open(true);
                self.calendar_editing_id = None;
                self.calendar_form_title.clear();
                self.calendar_form_date =
                    crate::widgets::calendar::format_ymd(self.calendar_selected_ymd);
                self.calendar_form_start = "09:00".to_string();
                self.calendar_form_end = "10:00".to_string();
                self.calendar_form_notes.clear();
                self.calendar_form_color = crate::widgets::calendar::CalendarColorTag::Blue;
                self.calendar_form_recurrence = crate::widgets::calendar::CalendarRecurrence::None;
                self.calendar_form_category = crate::widgets::calendar::CalendarCategory::Personal;
                self.calendar_form_reminder_mins = Some(15);
                self.calendar_form_error = None;
                self.focused_field = FocusedField::CalendarTitle;
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::CalendarEditLocal(id) => {
                if let Some(ev) = self
                    .calendar_store
                    .events
                    .iter()
                    .find(|e| e.id == id && e.is_local())
                    .cloned()
                {
                    self.set_calendar_form_open(true);
                    self.calendar_editing_id = Some(ev.id);
                    self.calendar_form_title = ev.title;
                    self.calendar_form_date =
                        crate::widgets::calendar::format_ymd(ev.date_ymd);
                    self.calendar_form_start = ev
                        .start_min
                        .map(crate::widgets::calendar::format_time_input_24h)
                        .unwrap_or_default();
                    self.calendar_form_end = ev
                        .end_min
                        .map(crate::widgets::calendar::format_time_input_24h)
                        .unwrap_or_default();
                    self.calendar_form_notes = ev.notes;
                    self.calendar_form_color = ev.color;
                    self.calendar_form_recurrence = ev.recurrence;
                    self.calendar_form_category = ev.category;
                    self.calendar_form_reminder_mins = ev.reminder_mins;
                    self.calendar_form_error = None;
                    self.focused_field = FocusedField::CalendarTitle;
                    *wants_focus = true;
                    self.dirty = true;
                }
            }
            UiAction::CalendarDeleteLocal(id) => {
                if self.calendar_store.delete_local_event(&id) {
                    self.calendar_store.save();
                    self.set_status("Event deleted");
                    self.dirty = true;
                }
            }
            UiAction::CalendarSaveForm => {
                let title = self.calendar_form_title.trim().to_string();
                if title.is_empty() {
                    self.calendar_form_error = Some("Enter event title".into());
                    self.focused_field = FocusedField::CalendarTitle;
                    *wants_focus = true;
                } else if let Some(ymd) = crate::widgets::calendar::parse_ymd(&self.calendar_form_date)
                {
                    let start_res: Result<Option<u16>, &'static str> =
                        if self.calendar_form_start.trim().is_empty() {
                            Ok(None)
                        } else {
                            crate::widgets::calendar::parse_hhmm(&self.calendar_form_start)
                                .map(Some)
                                .ok_or("Start time: use HH:MM")
                        };
                    let end_res: Result<Option<u16>, &'static str> =
                        if self.calendar_form_end.trim().is_empty() {
                            Ok(None)
                        } else {
                            crate::widgets::calendar::parse_hhmm(&self.calendar_form_end)
                                .map(Some)
                                .ok_or("End time: use HH:MM")
                        };
                    match (start_res, end_res) {
                        (Ok(s_min), Ok(e_min)) => {
                            let notes = self.calendar_form_notes.clone();
                            let cat = self.calendar_form_category;
                            let color = cat.to_color_tag();
                            let rec = self.calendar_form_recurrence;
                            let rem = self.calendar_form_reminder_mins;
                            if let Some(ref edit_id) = self.calendar_editing_id {
                                self.calendar_store.update_local_event_with_meta(
                                    edit_id,
                                    title,
                                    ymd,
                                    s_min,
                                    e_min,
                                    notes,
                                    color,
                                    rem,
                                    rec,
                                    cat,
                                );
                                self.set_status("Event updated");
                            } else {
                                self.calendar_store.add_local_event_with_meta(
                                    title,
                                    ymd,
                                    s_min,
                                    e_min,
                                    notes,
                                    color,
                                    rem,
                                    rec,
                                    cat,
                                );
                                self.set_status("Event added");
                            }
                            self.calendar_store.save();
                            let prev_ym = self.calendar_view_ym;
                            self.calendar_selected_ymd = ymd;
                            self.calendar_view_ym = (ymd.0, ymd.1);
                            if prev_ym != (ymd.0, ymd.1) {
                                self.begin_calendar_month_transition(prev_ym, (ymd.0, ymd.1), None);
                            } else {
                                self.sync_calendar_selection_spring(false);
                            }
                            self.set_calendar_form_open(false);
                            self.trigger_calendar_agenda_transition();
                            self.calendar_editing_id = None;
                            self.calendar_form_error = None;
                            self.focused_field = FocusedField::None;
                        }
                        (Err(msg), _) | (_, Err(msg)) => {
                            self.calendar_form_error = Some(msg.to_string());
                        }
                    }
                } else {
                    self.calendar_form_error = Some("Date: use YYYY-MM-DD".into());
                    self.focused_field = FocusedField::CalendarDate;
                    *wants_focus = true;
                }
                self.dirty = true;
            }
            UiAction::CalendarCancelForm => {
                self.set_calendar_form_open(false);
                self.calendar_editing_id = None;
                self.calendar_form_error = None;
                if self.focused_field.is_calendar_form() {
                    self.focused_field = FocusedField::None;
                }
                self.dirty = true;
            }
            UiAction::CalendarFocusField(f) => {
                if f.is_calendar_form() {
                    self.focused_field = f;
                    *wants_focus = true;
                    self.dirty = true;
                }
            }
            UiAction::CalendarCycleColor => {
                self.calendar_form_color = self.calendar_form_color.next();
                self.dirty = true;
            }
            UiAction::CalendarSetCategory(cat) => {
                self.calendar_form_category = cat;
                self.calendar_form_color = cat.to_color_tag();
                self.dirty = true;
            }
            UiAction::CalendarCycleRecurrence => {
                self.calendar_form_recurrence = self.calendar_form_recurrence.next();
                self.dirty = true;
            }
            UiAction::CalendarCycleReminder => {
                self.calendar_form_reminder_mins = match self.calendar_form_reminder_mins {
                    None => Some(5),
                    Some(5) => Some(15),
                    Some(15) => Some(30),
                    Some(30) => Some(60),
                    _ => None,
                };
                self.dirty = true;
            }
            UiAction::CalendarSyncNow => {
                if self.config.calendar_subscriptions.is_empty() {
                    self.set_status("Add an .ics feed in Settings -> Calendar");
                } else {
                    self.maybe_sync_calendar_background(hwnd.0 as isize, true);
                    self.set_status("Syncing calendars...");
                }
                self.dirty = true;
            }
            UiAction::CommandPaletteOpen => {
                self.open_command_palette(hwnd.0 as usize);
                *wants_focus = true;
            }
            UiAction::CommandPaletteClose => {
                self.close_command_palette();
            }
            UiAction::CommandPaletteSelect(idx) => {
                if idx < self.cmd_palette_results.len() {
                    self.cmd_palette_selected = idx;
                    self.dirty = true;
                }
            }
            UiAction::CommandPaletteExecute(idx) => {
                if let Some(item) = self.cmd_palette_results.get(idx).cloned() {
                    use crate::widgets::command_palette::{PaletteActionId, PaletteResultKind};
                    self.close_command_palette();
                    match item.kind {
                        PaletteResultKind::Math { formatted, .. } => {
                            let _ = clipboard::write_text(hwnd, &formatted);
                            self.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                            self.set_status(format!("Copied = {formatted}"));
                        }
                        PaletteResultKind::Setting { id, .. } => {
                            crate::win32::settings_window::open_or_focus_setting(
                                hwnd,
                                &self.config,
                                &self.api_key,
                                &self.monitors,
                                id,
                            );
                        }
                        PaletteResultKind::App { name, path } => {
                            match crate::widgets::command_palette::launch_indexed_app(&path) {
                                Ok(()) => self.set_status(format!("Launched {name}")),
                                Err(e) => self.set_status(e),
                            }
                        }
                        PaletteResultKind::Action(act) => match act {
                            PaletteActionId::ToggleFocus => {
                                let _ = self.execute_action(hwnd, UiAction::FocusTimerToggle);
                            }
                            PaletteActionId::ToggleRecording => {
                                let _ = self.execute_action(hwnd, UiAction::HeaderToggleRecorder);
                            }
                            PaletteActionId::TakeScreenshot => {
                                let _ = self.execute_action(hwnd, UiAction::AiStartSnip);
                            }
                            PaletteActionId::ScreenOcr => {
                                let _ = self.execute_action(hwnd, UiAction::AiStartOcr);
                            }
                            PaletteActionId::OpenSettings => {
                                let _ = self.execute_action(
                                    hwnd,
                                    UiAction::OpenSettingsSection(SettingsSection::General),
                                );
                            }
                            PaletteActionId::ToggleFloatMode => {
                                self.expand_page(CarouselPage::Widgets);
                                let _ = self.execute_action(hwnd, UiAction::WidgetsToggleFloatMode);
                            }
                            PaletteActionId::CycleTheme => {
                                let all = crate::config::ThemeKind::ALL;
                                let idx = all
                                    .iter()
                                    .position(|&t| t == self.config.theme)
                                    .unwrap_or(0);
                                let next = all[(idx + 1) % all.len()];
                                self.config.theme = next;
                                let _ = crate::config::save_config(&self.config);
                                self.set_status(format!("Theme: {}", next.label()));
                            }
                            PaletteActionId::CyclePowerMode => {
                                let _ = self.execute_action(hwnd, UiAction::WidgetCycleNotchPowerMode);
                            }
                            PaletteActionId::ExportProfile => {
                                let _ = self.execute_action(hwnd, UiAction::ProfileExport);
                            }
                            PaletteActionId::ImportProfile => {
                                let _ = self.execute_action(hwnd, UiAction::ProfileImport);
                            }
                            PaletteActionId::ShowQrGenerator => {
                                let _ = self.execute_action(hwnd, UiAction::ClipboardOpenQrGenerator);
                                *wants_focus = true;
                            }
                            PaletteActionId::ToggleDnd => {
                                let _ = self.execute_action(hwnd, UiAction::WidgetToggleDnd);
                            }
                            PaletteActionId::ToggleMicMute => {
                                let _ = self.execute_action(hwnd, UiAction::ToggleSystemMicMute);
                            }
                            PaletteActionId::LockPc => {
                                let _ = self.execute_action(hwnd, UiAction::WidgetLockPc);
                            }
                            PaletteActionId::SleepPc => {
                                let _ = crate::widgets::phone_drop::sleep_workstation();
                            }
                            PaletteActionId::OpenPage(pid) => {
                                self.expand_page(CarouselPage::from_page_id(pid));
                            }
                        },
                    }
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::FocusGuardBackToFocus => {
                self.focus_guard.dismiss(get_tick_ms());
                self.focus_nudge_label = None;
                self.expand_page(CarouselPage::Focus);
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusGuardSnooze5m => {
                self.focus_guard.snooze_5m(get_tick_ms());
                self.focus_nudge_label = None;
                self.set_status("Focus Guard snoozed 5m");
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::FocusGuardDismiss => {
                self.focus_guard.dismiss(get_tick_ms());
                self.focus_nudge_label = None;
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::ProfileExport => {
                if let Some(path) =
                    crate::win32::hooks::save_nens_profile_dialog(hwnd, "nens-profile.nensprofile")
                {
                    match crate::config::export_nens_profile(&self.config, &path) {
                        Ok(b) => {
                            let fname = path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("profile.nensprofile");
                            self.set_status(format!(
                                "Exported {} ({} events)",
                                fname,
                                b.calendar_events.len()
                            ));
                        }
                        Err(e) => self.set_status(format!("Profile export failed: {e}")),
                    }
                    self.dirty = true;
                }
            }
            UiAction::ProfileImport => {
                if let Some(path) = crate::win32::hooks::open_nens_profile_dialog(hwnd) {
                    match crate::config::import_nens_profile(&path, &self.config.phone_drop.pair_token) {
                        Ok(_) => {
                            if !hwnd.0.is_null() {
                                unsafe {
                                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                        Some(hwnd),
                                        crate::win32::window::WM_APP_PROFILE_IMPORTED,
                                        windows::Win32::Foundation::WPARAM(0),
                                        windows::Win32::Foundation::LPARAM(0),
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            self.set_status(format!("Profile import failed: {e}"));
                            self.dirty = true;
                        }
                    }
                }
            }
            other => return Err(other),
        }
        Ok(())
    }
}

pub fn clamp_lyrics_offset_ms(ms: i64) -> i64 {
    ms.clamp(-15_000, 15_000)
}
