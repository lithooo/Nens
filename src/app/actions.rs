use super::*;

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
        let lookup_key = match &target {
            LightboxTarget::Clipboard(id) => Some(0x8000_0000_0000_0000u64 | *id),
            LightboxTarget::Shelf(idx) => Some(*idx as u64 + 1),
            LightboxTarget::PhonePhoto(_) => None,
        };
        let raw_dip = lookup_key
            .and_then(|k| self.shelf_card_bounds_dip.iter().find(|b| b.0 == k).copied())
            .map(|(_, l, t, r, b)| (l, t, r, b))
            .or_else(|| {
                if matches!(&target, LightboxTarget::PhonePhoto(_)) {
                    self.last_phone_thumb_rect.take()
                } else {
                    None
                }
            });
        self.lightbox_source_rect = raw_dip.map(|(l, t, r, b)| {
            let sc = self.effective_scale().max(0.25);
            let cx = CANVAS_LOGICAL_W * 0.5;
            let top = self.notch_top_y_dip;
            (
                cx + (l - cx) / sc,
                (t - top) / sc,
                cx + (r - cx) / sc,
                (b - top) / sc,
            )
        });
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
                if self.config.motion_preset != MotionPreset::ReducedMotion {
                    self.content_sharpness_t.snap(0.0);
                    self.content_sharpness_t.set_target(1.0);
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
                if self.config.motion_preset != MotionPreset::ReducedMotion {
                    self.content_sharpness_t.snap(0.0);
                    self.content_sharpness_t.set_target(1.0);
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
            UiAction::FocusSetMode(mode) => {
                if self.focus_timer_mode != mode {
                    self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                    self.focus_timer_mode = mode;
                    self.seg_focus_mode_t.set_target(match mode {
                        FocusTimerMode::Pomodoro => 0.0,
                        FocusTimerMode::Timer => 1.0,
                        FocusTimerMode::Stopwatch => 2.0,
                    });
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::QuickTimerPreset(mins) => {
                let secs = mins.clamp(1, 180) * 60;
                self.quick_timer_total_secs = secs;
                self.quick_timer_rem_secs = secs as f32;
                self.quick_timer_running = false;
                self.quick_timer_side_paused = false;
                self.set_status(format!("Quick Timer set to {mins}m"));
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::QuickTimerNudge(delta_secs) => {
                let base = self.quick_timer_rem_secs.round() as i32;
                let next = (base + delta_secs).clamp(60, 180 * 60) as u32;
                self.quick_timer_rem_secs = next as f32;
                if !self.quick_timer_running {
                    self.quick_timer_total_secs = next;
                }
                self.dirty = true;
            }
            UiAction::QuickTimerToggle => {
                if self.quick_timer_rem_secs <= 0.5 {
                    self.quick_timer_rem_secs = self.quick_timer_total_secs.max(60) as f32;
                }
                self.quick_timer_running = !self.quick_timer_running;
                self.quick_timer_side_paused = false;
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::QuickTimerReset => {
                self.quick_timer_running = false;
                self.quick_timer_side_paused = false;
                self.quick_timer_rem_secs = self.quick_timer_total_secs.max(60) as f32;
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::StopwatchToggle => {
                self.stopwatch_running = !self.stopwatch_running;
                self.stopwatch_side_paused = false;
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::StopwatchReset => {
                self.stopwatch_running = false;
                self.stopwatch_side_paused = false;
                self.stopwatch_elapsed_secs = 0.0;
                self.stopwatch_laps.clear();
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
                                    self.focus_timer_rem_secs = self.focus_timer_total_secs.max(60) as f32;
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
                                    self.quick_timer_rem_secs = self.quick_timer_total_secs.max(60) as f32;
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
                            self.focus_timer_rem_secs = self.focus_timer_total_secs.max(60) as f32;
                            self.set_status("Focus timer stopped");
                        }
                        FocusTimerMode::Timer => {
                            self.quick_timer_running = false;
                            self.quick_timer_side_paused = false;
                            self.quick_timer_rem_secs = self.quick_timer_total_secs.max(60) as f32;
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
                let card_key = 0x4000_0000_0000_0000u64 | id;
                self.last_phone_thumb_rect = self
                    .shelf_card_bounds_dip
                    .iter()
                    .find(|b| b.0 == card_key)
                    .map(|(_, l, t, r, b)| (*l, *t, *r, *b));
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
                    self.seg_ai_mode_t.set_target(match mode {
                        AiMode::Chat => 0.0,
                        AiMode::Live => 1.0,
                    });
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
                self.seg_mirror_t.set_target(if phone { 1.0 } else { 0.0 });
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
                    let idx = ShelfFileFilter::ALL
                        .iter()
                        .position(|f| *f == filter)
                        .unwrap_or(0) as f32;
                    self.seg_shelf_filter_t.set_target(idx);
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
