use super::*;

/// Computes gentle OLED burn-in pixel-shift orbit offset `(dx, dy)` in DIPs (`<= 1.5 px`).
#[must_use]
pub fn compute_pixel_shift_offset(now_ms: u64, enabled: bool, is_idle_settled: bool) -> (f32, f32) {
    if !enabled || !is_idle_settled {
        return (0.0, 0.0);
    }
    const PERIOD_MS: f64 = 240_000.0;
    let angle = ((now_ms % 240_000) as f64 / PERIOD_MS) * std::f64::consts::TAU;
    let dx = ((angle.cos() * 1.5) * 4.0).round() as f32 / 4.0;
    let dy = ((angle.sin() * 1.5) * 4.0).round() as f32 / 4.0;
    (dx.clamp(-1.5, 1.5), dy.clamp(-1.5, 1.5))
}

impl AppState {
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
            full_error: None,
            retry_paths: None,
        });
        while self.notif_inbox.len() > 25 {
            self.notif_inbox.pop_back();
        }
        if self.config.motion_preset != MotionPreset::ReducedMotion {
            self.bell_swing_spring.impulse(9.5);
        }
        self.dirty = true;
    }

    /// Pushes a structured Activity/Error entry to the Notification Inbox and returns its ID.
    pub fn push_error_notification(
        &mut self,
        title: impl Into<String>,
        summary: impl Into<String>,
        full_error: impl Into<String>,
        retry_paths: Option<Vec<PathBuf>>,
    ) -> u64 {
        let now = get_tick_ms();
        let id = self.next_notif_inbox_id;
        self.next_notif_inbox_id += 1;
        let title = title.into();
        let summary = summary.into();
        let full_error = full_error.into();
        self.last_error_notif_id = Some(id);
        self.notif_inbox.push_front(StoredNotification {
            id,
            source: StoredNotificationSource::Windows,
            app_name: "Nens Activity Log".to_string(),
            title,
            body: summary,
            received_at_ms: now,
            is_read: false,
            unread_count: 1,
            replied: false,
            can_reply: false,
            reply_key: String::new(),
            is_call: false,
            image_path: None,
            voice_note_secs: None,
            sbn_key: String::new(),
            group_key: String::new(),
            messages: Vec::new(),
            audio_path: None,
            is_voice_note: false,
            full_error: Some(full_error),
            retry_paths,
        });
        while self.notif_inbox.len() > 25 {
            self.notif_inbox.pop_back();
        }
        if self.config.motion_preset != MotionPreset::ReducedMotion {
            self.bell_swing_spring.impulse(9.5);
        }
        self.dirty = true;
        id
    }

    /// Marks an OLED scrollbar active so it stays visible for 900ms before fading out cleanly.
    pub fn mark_scrollbar_active(&mut self, id: OledScrollId) {
        let idx = id.index();
        self.scrollbar_last_active_ms[idx] = get_tick_ms();
        self.scrollbar_vis_alpha[idx] = 1.0;
        self.dirty = true;
    }

    /// Updates the scroll position for a unified OLED scrollbar ID, clamped to its max scroll.
    pub fn set_scroll_offset(&mut self, id: OledScrollId, val: f32) {
        match id {
            OledScrollId::AiChat => {
                self.ai_scroll = val.clamp(0.0, self.ai_max_scroll.max(0.0));
                self.ai_scroll_overscroll = 0.0;
            }
            OledScrollId::AiModelDropdown => {
                self.ai_model_menu_scroll = val.clamp(0.0, self.ai_model_menu_max_scroll.max(0.0));
            }
            OledScrollId::NotifInbox => {
                self.notif_inbox_scroll = val.clamp(0.0, self.notif_inbox_max_scroll.max(0.0));
            }
            OledScrollId::ShelfList => {
                self.shelf_scroll = val.clamp(0.0, self.shelf_max_scroll.max(0.0));
                self.shelf_scroll_overscroll = 0.0;
            }
            OledScrollId::AppMixer => {
                self.app_mixer_scroll = val.clamp(0.0, self.app_mixer_max_scroll.max(0.0));
            }
            OledScrollId::LightboxText => {
                self.lightbox_scroll = val.clamp(0.0, self.lightbox_max_scroll.max(0.0));
            }
            OledScrollId::Widgets => {
                self.widgets_scroll = val.clamp(0.0, self.widgets_max_scroll.max(0.0));
            }
            OledScrollId::CalendarAgenda => {
                self.calendar_agenda_scroll =
                    val.clamp(0.0, self.calendar_agenda_max_scroll.max(0.0));
            }
        }
        self.mark_scrollbar_active(id);
    }

    /// Mutable access to the active single-line text buffer (for uniform Ctrl+A/C/V/X/Z handling).
    pub fn active_single_line_buf_mut(&mut self) -> Option<&mut String> {
        match self.focused_field {
            FocusedField::OnboardingApiKey => Some(&mut self.onboarding_api_input),
            FocusedField::ClipSearch => Some(&mut self.clip_search_query),
            FocusedField::FocusCustomDuration => Some(&mut self.focus_custom_input),
            FocusedField::CalendarTitle => Some(&mut self.calendar_form_title),
            FocusedField::CalendarDate => Some(&mut self.calendar_form_date),
            FocusedField::CalendarStart => Some(&mut self.calendar_form_start),
            FocusedField::CalendarEnd => Some(&mut self.calendar_form_end),
            FocusedField::CalendarNotes => Some(&mut self.calendar_form_notes),
            FocusedField::CommandPalette => Some(&mut self.cmd_palette_query),
            FocusedField::QrCustomInput => Some(&mut self.qr_custom_text),
            FocusedField::QrWifiSsid => Some(&mut self.qr_wifi_ssid),
            FocusedField::QrWifiPass => Some(&mut self.qr_wifi_pass),
            FocusedField::NotificationReply => {
                if self.inbox_reply_id.is_some() {
                    Some(&mut self.inbox_reply_text)
                } else {
                    Some(&mut self.notif_reply_text)
                }
            }
            FocusedField::None | FocusedField::AiPrompt => None,
        }
    }

    pub fn active_single_line_buf(&self) -> Option<&str> {
        match self.focused_field {
            FocusedField::OnboardingApiKey => Some(&self.onboarding_api_input),
            FocusedField::ClipSearch => Some(&self.clip_search_query),
            FocusedField::FocusCustomDuration => Some(&self.focus_custom_input),
            FocusedField::CalendarTitle => Some(&self.calendar_form_title),
            FocusedField::CalendarDate => Some(&self.calendar_form_date),
            FocusedField::CalendarStart => Some(&self.calendar_form_start),
            FocusedField::CalendarEnd => Some(&self.calendar_form_end),
            FocusedField::CalendarNotes => Some(&self.calendar_form_notes),
            FocusedField::CommandPalette => Some(&self.cmd_palette_query),
            FocusedField::QrCustomInput => Some(&self.qr_custom_text),
            FocusedField::QrWifiSsid => Some(&self.qr_wifi_ssid),
            FocusedField::QrWifiPass => Some(&self.qr_wifi_pass),
            FocusedField::NotificationReply => {
                if self.inbox_reply_id.is_some() {
                    Some(&self.inbox_reply_text)
                } else {
                    Some(&self.notif_reply_text)
                }
            }
            FocusedField::None | FocusedField::AiPrompt => None,
        }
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
        self.show_hud_inner(kind, duration_ms, false);
    }

    pub fn show_hud_preview(&mut self, kind: HudKind, duration_ms: u64) {
        self.show_hud_inner(kind, duration_ms, true);
    }

    fn show_hud_inner(&mut self, kind: HudKind, duration_ms: u64, force_preview: bool) {
        let enabled = force_preview
            || match kind {
                HudKind::Volume => self.config.hud.volume,
                HudKind::Battery => self.config.hud.battery,
                HudKind::Brightness => self.config.hud.brightness,
                HudKind::KeyboardLayout => self.config.hud.keyboard_layout,
                HudKind::CapsLock => self.config.caps_lock_notice_enabled && self.config.hud.caps_lock,
                HudKind::DeviceEvent => self.config.hud.device_connections,
                HudKind::OcrCopied => true,
                HudKind::TrackChange => self.config.track_change_toast_enabled,
                HudKind::DailyGlance => true,
                HudKind::Dictation => true,
                HudKind::PhoneTransfer => true,
                HudKind::PhoneContinuity => true,
                HudKind::ResourceSpike => self.config.resource_spike_alert_enabled,
                HudKind::OtpDetected => self.config.otp_detector_enabled,
                HudKind::BatteryHealth => {
                    self.config.battery_health_alerts_enabled
                        || self.config.battery_80_alert_enabled
                        || self.config.battery_low_20_alert_enabled
                        || self.config.bt_low_battery_alert_enabled
                }
            };
        if !enabled {
            return;
        }
        let now_ms = get_tick_ms();
        let is_new_distinct_hud = self.hud_kind != Some(kind)
            || now_ms >= self.hud_until_tick
            || !matches!(kind, HudKind::Volume | HudKind::Brightness | HudKind::DailyGlance);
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

    pub fn active_prayer_pre_countdown(&self) -> Option<String> {
        let snap = self.prayer.snapshot.as_ref()?;
        crate::widgets::prayer::prayer_pre_countdown_text(
            snap.next_prayer,
            snap.seconds_remaining,
            self.config.prayer_pre_countdown_enabled,
        )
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
        if self.widget_dock_hover.is_some() {
            return PillContentKey::WidgetDockHover;
        }
        if self.drag_hover {
            return PillContentKey::DragHover;
        }
        if self.has_prayer_reminder(now) {
            return PillContentKey::PrayerReminder;
        }
        if self.focus_nudge_label.is_some() {
            return PillContentKey::FocusDistractionNudge;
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
        if self.active_prayer_pre_countdown().is_some() {
            return PillContentKey::PrayerCountdown;
        }
        if self.active_upcoming_calendar_event().is_some() {
            return PillContentKey::CalendarUpcoming;
        }
        PillContentKey::Idle
    }

    pub fn maybe_trigger_daily_glance(&mut self, force: bool) -> bool {
        if !force && !self.config.daily_glance_enabled {
            return false;
        }
        let now = get_tick_ms();
        let today = Self::today_date_string();
        if !force {
            if self.config.daily_glance_last_date == today {
                return false;
            }
            if self.hud_kind == Some(HudKind::DailyGlance) && now < self.hud_until_tick {
                self.config.daily_glance_last_date = today;
                crate::config::request_debounced_config_save(&self.config, 1500);
                return false;
            }
            if self.last_daily_glance_trigger_ms > 0
                && now.saturating_sub(self.last_daily_glance_trigger_ms) < 6_000
            {
                self.config.daily_glance_last_date = today;
                crate::config::request_debounced_config_save(&self.config, 1500);
                return false;
            }
        }
        self.config.daily_glance_last_date = today.clone();
        self.last_daily_glance_trigger_ms = now;
        crate::config::request_debounced_config_save(&self.config, 1500);
        logger::event(&format!("[daily-glance] showing welcome pill (date={today}, force={force})"));
        self.show_hud(HudKind::DailyGlance, 3500);
        true
    }

    /// Triggers the cold-launch startup Welcome pill strictly once per application launch.
    /// Synchronizes `active_pill_key` and `daily_glance_last_date` so follow-up timers or
    /// weather updates never flip or replay the welcome pill back-to-back.
    pub fn trigger_startup_welcome(&mut self, hwnd: windows::Win32::Foundation::HWND) -> bool {
        if self.startup_welcome_shown {
            return false;
        }
        self.startup_welcome_shown = true;
        if !self.config.daily_glance_enabled {
            return false;
        }
        let shown = if self.config.smart_greeting_on_wake {
            self.trigger_smart_greeting_with_force(hwnd, true)
        } else {
            self.maybe_trigger_daily_glance(false)
        };
        if shown {
            let now = get_tick_ms();
            self.active_pill_key = self.current_pill_content_key(now);
            self.pill_trans_active = false;
            self.pill_trans_t.snap(1.0);
            self.pill_snapshot_valid = false;
        }
        shown
    }

    pub fn trigger_smart_greeting(&mut self, hwnd: windows::Win32::Foundation::HWND) {
        let _ = self.trigger_smart_greeting_with_force(hwnd, false);
    }

    pub fn trigger_smart_greeting_with_force(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        force: bool,
    ) -> bool {
        let now = get_tick_ms();
        if !force {
            if self.hud_kind == Some(HudKind::DailyGlance) && now < self.hud_until_tick {
                return false;
            }
            if self.last_daily_glance_trigger_ms > 0
                && now.saturating_sub(self.last_daily_glance_trigger_ms) < 6_000
            {
                return false;
            }
        }
        let today = Self::today_date_string();
        if self.config.daily_glance_last_date != today {
            self.config.daily_glance_last_date = today;
            crate::config::request_debounced_config_save(&self.config, 1500);
        }
        self.last_daily_glance_trigger_ms = now;
        let should_fetch = self.local_weather.is_none()
            || now.saturating_sub(self.weather_last_fetch_ms) >= 20 * 60 * 1000;
        if should_fetch && !hwnd.0.is_null() {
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
        true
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
        if self.media.is_playing {
            self.media_newly_started_for_pill = true;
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
        if self.prev_page.is_some_and(|p| !pages.contains(&p) || p == self.active_page) {
            self.prev_page = None;
            self.page_transition_t.snap(1.0);
            self.page_transition_distance = 0;
        }
        if let Some(slot) = self.page_slot(self.active_page) {
            self.page_pos.snap(slot as f32);
        }
    }

    /// Starts a direct two-page transition between `from_page` and `to_page` so intermediate
    /// tabs are never rendered or glimpsed during non-adjacent dock jumps or rapid clicks.
    pub fn begin_page_transition(
        &mut self,
        from_page: CarouselPage,
        to_page: CarouselPage,
        explicit_dir: Option<f32>,
    ) {
        if from_page == to_page {
            if self.page_transition_t.is_settled() {
                self.prev_page = None;
                self.page_transition_distance = 0;
            }
            return;
        }
        let pages = self.enabled_pages();
        let n = pages.len().max(1) as isize;
        let from_slot = pages.iter().position(|&p| p == from_page).unwrap_or(0) as isize;
        let to_slot = pages.iter().position(|&p| p == to_page).unwrap_or(0) as isize;
        let diff = (to_slot - from_slot).rem_euclid(n);
        let signed = if diff * 2 > n { diff - n } else { diff };
        let distance = signed.unsigned_abs().max(1);
        let dir = explicit_dir.unwrap_or_else(|| if signed >= 0 { 1.0 } else { -1.0 });

        self.page_transition_dir = dir;
        self.page_transition_distance = distance;
        if self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver()
            || self.lifecycle != NotchLifecycle::Expanded
        {
            self.prev_page = None;
            self.page_transition_t.snap(1.0);
            self.page_transition_distance = 0;
        } else {
            self.prev_page = Some(from_page);
            self.page_transition_t.snap(0.0);
            self.page_transition_t.set_target(1.0);
        }
    }

    /// Resolves which tab should open when expanding the notch normally (respects `remember_last_tab`).
    pub fn default_open_page(&self) -> CarouselPage {
        if self.config.remember_last_tab {
            self.active_page
        } else {
            let preferred = CarouselPage::from_page_id(self.config.default_open_tab);
            let is_enabled = self
                .config
                .pages
                .iter()
                .find(|p| p.id == self.config.default_open_tab)
                .is_some_and(|p| p.enabled);
            if is_enabled {
                preferred
            } else {
                *self.enabled_pages().first().unwrap_or(&CarouselPage::Music)
            }
        }
    }

    #[must_use]
    pub fn effective_power_mode(&self) -> NotchPowerMode {
        if self.config.auto_battery_saver_on_dc && self.on_dc_battery {
            NotchPowerMode::UltraBatterySaver
        } else {
            self.config.notch_power_mode
        }
    }

    #[must_use]
    pub fn is_ultra_battery_saver(&self) -> bool {
        self.effective_power_mode() == NotchPowerMode::UltraBatterySaver
    }

    #[must_use]
    pub fn is_light_power_mode(&self) -> bool {
        self.effective_power_mode() == NotchPowerMode::Light
    }

    /// Synchronously snaps every layout, visibility, morph, carousel, sub-tab, menu, and
    /// opacity spring to its target so `UltraBatterySaver` transitions finish in a single clean frame
    /// with zero blank intermediate frames.
    pub fn snap_all_instant_transitions(&mut self) -> bool {
        let mut snapped = false;
        fn snap_one(sp: &mut Spring, snapped: &mut bool) {
            if !sp.is_settled() || (sp.value - sp.target).abs() > 1e-6 || sp.velocity != 0.0 {
                sp.snap(sp.target);
                *snapped = true;
            }
        }
        snap_one(&mut self.pill_w, &mut snapped);
        snap_one(&mut self.pill_h, &mut snapped);
        snap_one(&mut self.expand_t, &mut snapped);
        snap_one(&mut self.visibility_t, &mut snapped);
        snap_one(&mut self.page_pos, &mut snapped);
        self.page_transition_t.set_target(1.0);
        snap_one(&mut self.page_transition_t, &mut snapped);
        if self.prev_page.take().is_some() {
            snapped = true;
        }
        self.page_transition_distance = 0;
        snap_one(&mut self.shelf_ctx_menu_t, &mut snapped);
        snap_one(&mut self.ear_r, &mut snapped);
        snap_one(&mut self.bottom_r, &mut snapped);
        snap_one(&mut self.hover_t, &mut snapped);
        snap_one(&mut self.lyrics_morph_t, &mut snapped);
        snap_one(&mut self.dock_t, &mut snapped);
        snap_one(&mut self.dock_capsule_x, &mut snapped);
        snap_one(&mut self.dock_pill_w, &mut snapped);
        snap_one(&mut self.vol_popover_t, &mut snapped);
        snap_one(&mut self.split_gap_t, &mut snapped);
        snap_one(&mut self.toast_pill_t, &mut snapped);
        snap_one(&mut self.volume_bar_t, &mut snapped);
        snap_one(&mut self.brightness_bar_t, &mut snapped);
        snap_one(&mut self.art_scale, &mut snapped);
        snap_one(&mut self.art_crossfade_t, &mut snapped);
        snap_one(&mut self.edge_glow_t, &mut snapped);
        snap_one(&mut self.phone_send_anim_t, &mut snapped);
        snap_one(&mut self.lightbox_t, &mut snapped);
        snap_one(&mut self.model_menu_t, &mut snapped);
        snap_one(&mut self.history_menu_t, &mut snapped);
        snap_one(&mut self.rec_out_menu_t, &mut snapped);
        snap_one(&mut self.rec_in_menu_t, &mut snapped);
        snap_one(&mut self.app_mixer_t, &mut snapped);
        snap_one(&mut self.audio_output_t, &mut snapped);
        snap_one(&mut self.notif_inbox_t, &mut snapped);
        snap_one(&mut self.clipboard_qr_t, &mut snapped);
        snap_one(&mut self.onboarding_step_t, &mut snapped);
        snap_one(&mut self.focus_mixer_strip_t, &mut snapped);
        snap_one(&mut self.update_pill_t, &mut snapped);
        snap_one(&mut self.phone_progress_smooth, &mut snapped);
        snap_one(&mut self.completion_pulse_t, &mut snapped);
        snap_one(&mut self.play_pause_t, &mut snapped);
        snap_one(&mut self.media_prev_kick, &mut snapped);
        snap_one(&mut self.media_next_kick, &mut snapped);
        snap_one(&mut self.kbd_flip_t, &mut snapped);
        snap_one(&mut self.seg_shelf_t, &mut snapped);
        snap_one(&mut self.seg_shelf_filter_t, &mut snapped);
        snap_one(&mut self.seg_phone_filter_t, &mut snapped);
        snap_one(&mut self.seg_mirror_t, &mut snapped);
        snap_one(&mut self.seg_rec_target_t, &mut snapped);
        snap_one(&mut self.seg_rec_format_t, &mut snapped);
        snap_one(&mut self.seg_ai_mode_t, &mut snapped);
        snap_one(&mut self.seg_focus_mode_t, &mut snapped);
        snap_one(&mut self.seg_focus_tab_t, &mut snapped);
        snap_one(&mut self.gear_nudge_spring, &mut snapped);
        snap_one(&mut self.bell_swing_spring, &mut snapped);
        snap_one(&mut self.drag_overlay_t, &mut snapped);
        snap_one(&mut self.mute_shake_t, &mut snapped);
        snap_one(&mut self.shelf_drop_bounce_t, &mut snapped);
        snap_one(&mut self.touch_ripple_t, &mut snapped);
        snap_one(&mut self.side_rec.vis_t, &mut snapped);
        snap_one(&mut self.side_rec.expand_t, &mut snapped);
        snap_one(&mut self.side_rec.slot_y, &mut snapped);
        snap_one(&mut self.side_rec.edge_bulge_x, &mut snapped);
        snap_one(&mut self.side_rec.edge_bulge_y, &mut snapped);
        snap_one(&mut self.side_focus.vis_t, &mut snapped);
        snap_one(&mut self.side_focus.expand_t, &mut snapped);
        snap_one(&mut self.side_focus.slot_y, &mut snapped);
        snap_one(&mut self.side_focus.edge_bulge_x, &mut snapped);
        snap_one(&mut self.side_focus.edge_bulge_y, &mut snapped);
        snap_one(&mut self.side_split.vis_t, &mut snapped);
        snap_one(&mut self.side_split.expand_t, &mut snapped);
        snap_one(&mut self.side_split.slot_y, &mut snapped);
        snap_one(&mut self.side_split.edge_bulge_x, &mut snapped);
        snap_one(&mut self.side_split.edge_bulge_y, &mut snapped);
        snap_one(&mut self.mascot_eyes.sleep_t, &mut snapped);
        snap_one(&mut self.mascot_eyes.gaze_x, &mut snapped);
        snap_one(&mut self.mascot_eyes.gaze_y, &mut snapped);
        snap_one(&mut self.mascot_eyes.wake_perk_t, &mut snapped);
        snap_one(&mut self.mascot_eyes.happy_squint_t, &mut snapped);
        for k in &mut self.dock_icon_kicks {
            if !k.is_settled() || k.value != 0.0 || k.velocity != 0.0 {
                k.snap(0.0);
                snapped = true;
            }
        }
        // Force opacity/visibility/morph reveal springs to crisp 1.0 (or target)
        self.content_sharpness_t.set_target(1.0);
        snap_one(&mut self.content_sharpness_t, &mut snapped);
        self.expanded_sub_trans_t.set_target(1.0);
        snap_one(&mut self.expanded_sub_trans_t, &mut snapped);
        self.focus_sub_trans_t.set_target(1.0);
        snap_one(&mut self.focus_sub_trans_t, &mut snapped);
        self.shelf_filter_trans_t.set_target(1.0);
        snap_one(&mut self.shelf_filter_trans_t, &mut snapped);
        self.calendar_editor_t
            .set_target(if self.calendar_form_open { 1.0 } else { 0.0 });
        snap_one(&mut self.calendar_editor_t, &mut snapped);
        self.calendar_month_t.set_target(1.0);
        snap_one(&mut self.calendar_month_t, &mut snapped);
        if self.calendar_prev_ym.take().is_some() {
            snapped = true;
        }
        self.calendar_agenda_t.set_target(1.0);
        snap_one(&mut self.calendar_agenda_t, &mut snapped);
        snap_one(&mut self.calendar_sel_col, &mut snapped);
        snap_one(&mut self.calendar_sel_row, &mut snapped);
        snap_one(&mut self.calendar_sel_vis, &mut snapped);
        self.widgets_edit_t
            .set_target(if self.widgets_customize_mode { 1.0 } else { 0.0 });
        snap_one(&mut self.widgets_edit_t, &mut snapped);
        self.widget_tray_t
            .set_target(if self.is_widget_tray_open() { 1.0 } else { 0.0 });
        snap_one(&mut self.widget_tray_t, &mut snapped);
        self.widgets_float_mode_t
            .set_target(if self.widgets_float_mode { 1.0 } else { 0.0 });
        snap_one(&mut self.widgets_float_mode_t, &mut snapped);
        self.widget_dock_hover_t
            .set_target(if self.widget_dock_hover.is_some() { 1.0 } else { 0.0 });
        snap_one(&mut self.widget_dock_hover_t, &mut snapped);
        self.cmd_palette_t
            .set_target(if self.cmd_palette_open { 1.0 } else { 0.0 });
        snap_one(&mut self.cmd_palette_t, &mut snapped);
        self.focus_nudge_t
            .set_target(if self.focus_nudge_label.is_some() { 1.0 } else { 0.0 });
        snap_one(&mut self.focus_nudge_t, &mut snapped);
        for anim in self.widget_card_anims.values_mut() {
            snapped |= anim.snap_to_targets();
        }
        self.pill_trans_t.set_target(1.0);
        snap_one(&mut self.pill_trans_t, &mut snapped);
        if self.pill_trans_active {
            self.pill_trans_active = false;
            snapped = true;
        }
        if (self.droplet_stretch.value).abs() > 1e-4 {
            self.droplet_stretch.snap(0.0);
            snapped = true;
        } else {
            self.droplet_stretch.snap(0.0);
        }
        if (self.droplet_y_scale.value - 1.0).abs() > 1e-4 {
            self.droplet_y_scale.snap(1.0);
            snapped = true;
        } else {
            self.droplet_y_scale.snap(1.0);
        }
        self.expand_origin_x.snap(CANVAS_LOGICAL_W * 0.5);
        self.expand_origin_y.snap(0.0);
        self.expand_bias_x.snap(0.0);
        self.expand_lead_pull.snap(0.0);
        self.expand_trail_pull.snap(0.0);
        self.hover_edge_pull_x.snap(0.0);
        self.hover_edge_pull_y.snap(0.0);
        self.edge_bulge_x.snap(0.0);
        self.edge_bulge_y.snap(0.0);
        self.edge_ripple_amp.snap(0.0);
        self.ambient_alpha.snap(0.0);
        self.page_worm_vel = 0.0;
        self.page_worm_stretch = 0.0;
        self.pinch_drop_active = false;
        self.pinch_drop_t = 0.0;
        self.beat_energy = 0.0;
        self.bass_pulse = 0.0;
        self.beat_glow_env = 0.0;
        if snapped {
            self.dirty = true;
        }
        snapped
    }

    #[must_use]
    pub fn target_frame_interval_ms(&self) -> u64 {
        match self.effective_power_mode() {
            NotchPowerMode::UltraBatterySaver => 50,
            NotchPowerMode::Light => 33,
            NotchPowerMode::Normal => {
                if self.needs_high_freq_frame() {
                    let hz = self.display_refresh_hz.clamp(60, 144) as f64;
                    ((1000.0 / hz).round() as u64).clamp(6, 17)
                } else {
                    33
                }
            }
        }
    }

    /// Evaluates once-per-charge-cycle battery health alerts (charging >= 80% / discharging <= 20%).
    pub fn evaluate_battery_health_alerts(&mut self, updated: BatteryState) -> bool {
        self.evaluate_battery_health_alerts_with_details(updated, self.battery_details)
    }

    /// Evaluates battery health alerts with live Watts & remaining-time details and 75%/25% hysteresis.
    pub fn evaluate_battery_health_alerts_with_details(
        &mut self,
        updated: BatteryState,
        details: crate::widgets::audio_power::BatteryPowerDetails,
    ) -> bool {
        if !updated.has_battery {
            return false;
        }
        // Hysteresis resets
        if (!updated.on_ac && !updated.charging) || updated.percent < 75 {
            self.battery_80_alerted = false;
        }
        if updated.on_ac || updated.charging || updated.percent > 25 {
            self.battery_20_alerted = false;
        }
        if !self.config.battery_health_alerts_enabled {
            return false;
        }
        if self.config.battery_80_alert_enabled
            && (updated.on_ac || updated.charging)
            && updated.percent >= 80
            && !self.battery_80_alerted
        {
            self.battery_80_alerted = true;
            self.battery_health_msg = if updated.percent == 80 {
                "Battery at 80% — Unplug to preserve health".to_string()
            } else {
                format!("Battery at {}% — Unplug to preserve health", updated.percent)
            };
            self.show_hud(HudKind::BatteryHealth, 4800);
            return true;
        }
        if self.config.battery_low_20_alert_enabled
            && !updated.charging
            && !updated.on_ac
            && updated.percent > 0
            && updated.percent <= 20
            && !self.battery_20_alerted
        {
            self.battery_20_alerted = true;
            let mut parts = vec![format!("Low Battery {}%", updated.percent)];
            if let Some(w) = crate::widgets::audio_power::format_battery_watts(&details) {
                parts.push(w);
            }
            if let Some(secs) = details.remaining_secs {
                parts.push(format!(
                    "{} left",
                    crate::widgets::audio_power::format_battery_remaining(secs)
                ));
            }
            self.battery_health_msg = if parts.len() > 1 {
                parts.join(" · ")
            } else {
                format!("Low Battery {}% — Plug in charger soon", updated.percent)
            };
            self.show_hud(HudKind::BatteryHealth, 5200);
            return true;
        }
        false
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
            self.ai_last_sent_attachments.shrink_to_fit();
        }
        self.ai_last_sent_audio = None;
        self.pdf_preview.clear();
        if self.lifecycle != NotchLifecycle::Expanded {
            self.hit_targets.clear();
            self.hit_targets.shrink_to_fit();
            self.shelf_card_bounds_dip.clear();
            self.shelf_card_bounds_dip.shrink_to_fit();
            self.ai_selectable_blocks.clear();
            self.ai_selectable_blocks.shrink_to_fit();
            self.ai_code_snippets.clear();
            self.ai_code_snippets.shrink_to_fit();
        }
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
        let damp_scale = self.config.spring_damping_scale.clamp(0.75, 1.35);
        let crisp_speed = crate::util::spring::crisp_ui_speed_scale(speed);
        let light = self.is_light_power_mode();
        let ultra = self.is_ultra_battery_saver();
        let preset_id = match self.config.motion_preset {
            MotionPreset::FluidIos => 0,
            MotionPreset::Snappy => 1,
            MotionPreset::Silky => 2,
            MotionPreset::ReducedMotion => 3,
        };
        let params = crate::util::spring::resolve_motion_physics(
            preset_id,
            speed,
            damp_scale,
            self.config.bouncy_animations_enabled,
            light,
            ultra,
        );
        let tune = |s: &mut Spring, base_k: f32, base_d: f32| {
            let k = base_k * params.stiffness_mul;
            let _ = base_d;
            let mut d = 2.0 * params.damping_ratio * k.sqrt();
            if light {
                // Enforce critical damping (zeta >= 1.0) in Light power mode: zero overshoot/jitter at 30Hz.
                d = d.max(2.0 * k.sqrt());
            }
            s.stiffness = k;
            s.damping = d;
        };
        let (page_w, page_z) = (params.page_omega, 1.0);
        let (pop_w, pop_z) = (
            params.popover_omega,
            if light || ultra || !self.config.bouncy_animations_enabled || preset_id == 3 {
                1.0
            } else {
                params.damping_ratio.clamp(0.68, 1.08)
            },
        );
        let seg_w = if ultra { 120.0 } else if light { 30.0 } else { 23.0 * crisp_speed.sqrt() };
        let seg_z = if light || ultra || !self.config.bouncy_animations_enabled || preset_id == 3 {
            1.0
        } else {
            0.84
        };

        tune(&mut self.pill_w, 300.0, 29.0);
        tune(&mut self.pill_h, 300.0, 29.0);
        tune(&mut self.expand_t, 295.0, 28.5);
        tune(&mut self.visibility_t, 250.0, 25.5);
        tune(&mut self.page_pos, 340.0, 36.8);
        self.page_transition_t.tune_freq_damping(page_w, page_z);
        tune(&mut self.lyrics_morph_t, 270.0, 26.5);
        tune(&mut self.ear_r, 300.0, 29.0);
        tune(&mut self.bottom_r, 300.0, 29.0);
        tune(&mut self.hover_t, 360.0, 29.5);
        tune(&mut self.droplet_stretch, 320.0, 23.0);
        tune(&mut self.droplet_y_scale, 320.0, 18.0);
        tune(&mut self.dock_t, 180.0, 22.0);
        self.dock_capsule_x.tune_freq_damping(page_w, 1.0);
        self.dock_pill_w.tune_freq_damping(page_w, 1.0);
        self.vol_popover_t.tune_freq_damping(pop_w, pop_z);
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
        self.model_menu_t.tune_freq_damping(pop_w, pop_z);
        self.history_menu_t.tune_freq_damping(pop_w, pop_z);
        self.app_mixer_t.tune_freq_damping(pop_w, pop_z);
        self.audio_output_t.tune_freq_damping(pop_w, pop_z);
        self.rec_out_menu_t.tune_freq_damping(pop_w, pop_z);
        self.rec_in_menu_t.tune_freq_damping(pop_w, pop_z);
        self.notif_inbox_t.tune_freq_damping(pop_w, pop_z);
        self.clipboard_qr_t.tune_freq_damping(pop_w, pop_z);
        self.shelf_ctx_menu_t.tune_freq_damping(pop_w * 1.12, pop_z.max(0.92));
        self.toast_pill_t.tune_freq_damping(pop_w, pop_z.max(0.90));
        self.update_pill_t.tune_freq_damping(pop_w, pop_z.max(0.90));
        self.translation_pill.pill_t.tune_freq_damping(pop_w, pop_z.max(0.90));
        self.focus_mixer_strip_t.tune_freq_damping(pop_w, 1.0);
        self.lightbox_t.tune_freq_damping(pop_w * 1.05, pop_z.max(0.88));
        tune(&mut self.completion_pulse_t, 196.0, 20.0);
        tune(&mut self.play_pause_t, 440.0, 32.0);
        tune(&mut self.media_prev_kick, 520.0, 24.0);
        tune(&mut self.media_next_kick, 520.0, 24.0);
        self.content_sharpness_t.tune_freq_damping(page_w, 1.0);
        self.expanded_sub_trans_t.tune_freq_damping(page_w * 1.04, 1.0);
        self.focus_sub_trans_t.tune_freq_damping(page_w * 1.04, 1.0);
        self.shelf_filter_trans_t.tune_freq_damping(page_w * 1.04, 1.0);
        self.calendar_editor_t.tune_freq_damping(pop_w, pop_z.max(0.90));
        self.calendar_month_t.tune_freq_damping(page_w, 1.0);
        self.calendar_agenda_t.tune_freq_damping(page_w * 1.04, 1.0);
        self.calendar_sel_col.tune_freq_damping(seg_w, seg_z);
        self.calendar_sel_row.tune_freq_damping(seg_w, seg_z);
        self.calendar_sel_vis.tune_freq_damping(pop_w, 1.0);
        self.widgets_edit_t.tune_freq_damping(pop_w, pop_z.max(0.90));
        self.widget_tray_t.tune_freq_damping(pop_w, pop_z.max(0.90));
        self.widgets_float_mode_t.tune_freq_damping(pop_w, pop_z.max(0.90));
        self.widget_dock_hover_t.tune_freq_damping(pop_w, pop_z.max(0.88));
        self.cmd_palette_t.tune_freq_damping(pop_w * 1.10, pop_z.max(0.92));
        self.focus_nudge_t.tune_freq_damping(pop_w, pop_z.max(0.90));
        for anim in self.widget_card_anims.values_mut() {
            anim.tune(seg_w, seg_z.max(0.86));
        }
        self.onboarding_step_t.tune_freq_damping(page_w, 1.0);
        self.pill_trans_t.tune_freq_damping(page_w, 1.0);
        tune(&mut self.art_crossfade_t, 132.0, 20.6);
        tune(&mut self.edge_glow_t, 169.0, 21.3);
        tune(&mut self.mascot_eyes.sleep_t, 95.0, 18.0);
        tune(&mut self.mascot_eyes.gaze_x, 185.0, 21.0);
        tune(&mut self.mascot_eyes.gaze_y, 185.0, 21.0);
        tune(&mut self.mascot_eyes.wake_perk_t, 240.0, 18.0);
        self.seg_shelf_t.tune_freq_damping(seg_w, seg_z);
        self.seg_shelf_filter_t.tune_freq_damping(seg_w, seg_z);
        self.seg_phone_filter_t.tune_freq_damping(seg_w, seg_z);
        self.seg_mirror_t.tune_freq_damping(seg_w, seg_z);
        self.seg_rec_target_t.tune_freq_damping(seg_w, seg_z);
        self.seg_rec_format_t.tune_freq_damping(seg_w, seg_z);
        self.seg_ai_mode_t.tune_freq_damping(seg_w, seg_z);
        self.seg_focus_mode_t.tune_freq_damping(seg_w, seg_z);
        self.seg_focus_tab_t.tune_freq_damping(seg_w, seg_z);
        for isl in [&mut self.side_rec, &mut self.side_focus, &mut self.side_split] {
            let isl_w = if ultra { 120.0 } else if light { 24.0 } else { 20.0 * crisp_speed.sqrt() };
            let isl_z = if light || ultra || !self.config.bouncy_animations_enabled || preset_id == 3 {
                1.0
            } else {
                0.80
            };
            isl.vis_t.tune_freq_damping(isl_w, isl_z);
            isl.expand_t.tune_freq_damping(isl_w * 1.1, isl_z.max(0.84));
            isl.slot_y.tune_freq_damping(isl_w, if light || ultra { 1.0 } else { 0.86 });
            tune(&mut isl.edge_bulge_x, 484.0, 24.2);
            tune(&mut isl.edge_bulge_y, 484.0, 24.2);
        }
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

    /// Returns the active or imminent upcoming event for the closed-Notch Live Calendar pill,
    /// respecting `calendar_live_pill_enabled` and `calendar_lead_mins`.
    pub fn active_upcoming_calendar_event(
        &self,
    ) -> Option<crate::widgets::calendar::UpcomingCalendarEvent> {
        if !self.config.calendar_live_pill_enabled {
            return None;
        }
        let (today_ymd, now_min, _tz) = crate::widgets::calendar::local_today_and_tz();
        crate::widgets::calendar::find_active_or_upcoming_event(
            &self.calendar_store.events,
            &self.calendar_synced_events,
            today_ymd,
            now_min,
            self.config.calendar_lead_mins,
        )
    }

    /// Spawns background `.ics` subscription sync if due (or forced) and feature is enabled.
    /// Respects "Off Switch = Off": when both Calendar tab and Live Calendar pill are disabled,
    /// zero network or file I/O is performed.
    pub fn maybe_sync_calendar_background(&mut self, hwnd_raw: isize, force: bool) {
        if !crate::widgets::calendar::is_calendar_feature_active(&self.config) {
            return;
        }
        if self.calendar_sync_busy {
            return;
        }
        let has_enabled_subs = self.config.calendar_subscriptions.iter().any(|s| s.enabled);
        if !has_enabled_subs {
            if force && !self.calendar_synced_events.is_empty() {
                self.calendar_synced_events.clear();
                crate::widgets::calendar::save_synced_cache(&[], 0);
                self.dirty = true;
            }
            return;
        }
        let now = get_tick_ms();
        let interval_ms = (self.config.calendar_sync_interval_mins.clamp(5, 1440) as u64) * 60_000;
        if !force
            && self.calendar_last_sync_ms > 0
            && now.saturating_sub(self.calendar_last_sync_ms) < interval_ms
        {
            return;
        }
        self.calendar_sync_busy = true;
        self.calendar_last_sync_ms = now;
        crate::widgets::calendar::spawn_sync_calendar_subscriptions(
            hwnd_raw,
            self.config.calendar_subscriptions.clone(),
        );
    }

    /// Starts a smooth horizontal glide + crossfade transition between calendar months.
    pub fn begin_calendar_month_transition(
        &mut self,
        prev_ym: (i32, u8),
        next_ym: (i32, u8),
        explicit_dir: Option<f32>,
    ) {
        if prev_ym == next_ym {
            return;
        }
        let dir = explicit_dir.unwrap_or_else(|| {
            if next_ym > prev_ym {
                1.0
            } else {
                -1.0
            }
        });
        self.calendar_month_dir = dir;
        if self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver()
        {
            self.calendar_prev_ym = None;
            self.calendar_month_t.snap(1.0);
        } else {
            self.calendar_prev_ym = Some(prev_ym);
            self.calendar_month_t.snap(0.0);
            self.calendar_month_t.set_target(1.0);
        }
        self.sync_calendar_selection_spring(false);
    }

    /// Sets the inline Calendar editor open/closed state and drives its spring (`calendar_editor_t`).
    pub fn set_calendar_form_open(&mut self, open: bool) {
        self.calendar_form_open = open;
        let target = if open { 1.0 } else { 0.0 };
        if self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver()
        {
            self.calendar_editor_t.snap(target);
        } else {
            self.calendar_editor_t.set_target(target);
        }
    }

    /// Triggers a crisp subtle transition when switching the selected day's agenda.
    pub fn trigger_calendar_agenda_transition(&mut self) {
        if self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver()
        {
            self.calendar_agenda_t.snap(1.0);
        } else {
            self.calendar_agenda_t.snap(0.0);
            self.calendar_agenda_t.set_target(1.0);
        }
    }

    /// Updates the smooth selected-day highlight spring `(col, row, vis)` on the month grid.
    pub fn sync_calendar_selection_spring(&mut self, force_snap: bool) {
        let (vy, vm) = self.calendar_view_ym;
        let (sy, sm, sd) = self.calendar_selected_ymd;
        let in_view = sy == vy && sm == vm;
        let instant = force_snap
            || self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver();
        if in_view {
            let first_wd = crate::widgets::calendar::weekday_of_ymd(vy, vm, 1) as usize;
            let slot = first_wd + (sd.saturating_sub(1) as usize);
            let col = (slot % 7) as f32;
            let row = (slot / 7) as f32;
            let was_hidden = !self.calendar_sel_initialized || self.calendar_sel_vis.value < 0.05;
            if instant || was_hidden {
                self.calendar_sel_col.snap(col);
                self.calendar_sel_row.snap(row);
            } else {
                self.calendar_sel_col.set_target(col);
                self.calendar_sel_row.set_target(row);
            }
            self.calendar_sel_initialized = true;
            if instant {
                self.calendar_sel_vis.snap(1.0);
            } else {
                self.calendar_sel_vis.set_target(1.0);
            }
        } else if instant {
            self.calendar_sel_vis.snap(0.0);
        } else {
            self.calendar_sel_vis.set_target(0.0);
        }
    }

    /// Returns `true` when the floating Side OLED Widget Tray should be open beside the Notch.
    #[must_use]
    pub fn is_widget_tray_open(&self) -> bool {
        self.lifecycle == NotchLifecycle::Expanded
            && self.active_page == CarouselPage::Widgets
            && self.widgets_customize_mode
            && !self.fullscreen_hidden
            && self.lightbox_target.is_none()
            && !self.notif_inbox_open
            && !self.cmd_palette_open
    }

    /// Toggles Bento Edit Mode (drag-to-resize & drag-to-reorder), mutually exclusive with Float Mode.
    pub fn set_widgets_edit_mode(&mut self, on: bool) {
        self.widgets_customize_mode = on;
        if on {
            self.set_widgets_float_mode(false);
        }
        self.widget_drag = None;
        self.widget_resize = None;
        if !on {
            self.tray_drag = None;
        }
        let target = if on { 1.0 } else { 0.0 };
        let tray_target = if self.is_widget_tray_open() { 1.0 } else { 0.0 };
        if self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver()
        {
            self.widgets_edit_t.snap(target);
            self.widget_tray_t.snap(tray_target);
        } else {
            self.widgets_edit_t.set_target(target);
            self.widget_tray_t.set_target(tray_target);
        }
        self.dirty = true;
    }

    /// Toggles header Float Mode (shows/hides pop-out triggers on Bento widget cards).
    pub fn set_widgets_float_mode(&mut self, on: bool) {
        self.widgets_float_mode = on;
        if on && self.widgets_customize_mode {
            self.widgets_customize_mode = false;
            self.widget_drag = None;
            self.widget_resize = None;
            if self.config.motion_preset == MotionPreset::ReducedMotion
                || self.is_ultra_battery_saver()
            {
                self.widgets_edit_t.snap(0.0);
                self.widget_tray_t.snap(0.0);
            } else {
                self.widgets_edit_t.set_target(0.0);
                self.widget_tray_t.set_target(0.0);
            }
            self.tray_drag = None;
        }
        let target = if on { 1.0 } else { 0.0 };
        if self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver()
        {
            self.widgets_float_mode_t.snap(target);
        } else {
            self.widgets_float_mode_t.set_target(target);
        }
        self.dirty = true;
    }

    /// Called when a dragged Floating Desktop Widget enters the top-edge Notch dock zone.
    pub fn on_floating_widget_drag_hover(&mut self, id: crate::config::WidgetId) {
        let was_hidden = matches!(
            self.lifecycle,
            NotchLifecycle::Hidden | NotchLifecycle::EyesPeek
        );
        if was_hidden {
            self.widget_dock_woke_notch = true;
        }
        self.fullscreen_hidden = false;
        self.widget_dock_hover = Some(id);
        if self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver()
        {
            self.widget_dock_hover_t.snap(1.0);
        } else {
            self.widget_dock_hover_t.set_target(1.0);
        }
        if was_hidden {
            self.wake_collapsed();
        } else {
            self.recompute_targets();
        }
        self.dirty = true;
    }

    /// Called when a dragged Floating Desktop Widget leaves the top-edge Notch dock zone without dropping.
    pub fn on_floating_widget_drag_leave(&mut self, id: crate::config::WidgetId) {
        if self.widget_dock_hover == Some(id) {
            self.widget_dock_hover = None;
        }
        if self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver()
        {
            self.widget_dock_hover_t.snap(0.0);
        } else {
            self.widget_dock_hover_t.set_target(0.0);
        }
        let woke = std::mem::take(&mut self.widget_dock_woke_notch);
        if woke && self.lifecycle == NotchLifecycle::Collapsed {
            self.hide_offscreen_at(get_tick_ms());
        } else {
            self.recompute_targets();
        }
        self.dirty = true;
    }

    /// Called when a Floating Desktop Widget is released inside the Notch dock zone.
    pub fn on_floating_widget_drag_drop(&mut self, id: crate::config::WidgetId) {
        self.widget_dock_hover = None;
        self.widget_dock_woke_notch = false;
        if self.config.motion_preset == MotionPreset::ReducedMotion
            || self.is_ultra_battery_saver()
        {
            self.widget_dock_hover_t.snap(0.0);
        } else {
            self.widget_dock_hover_t.set_target(0.0);
        }
        let slot = self.config.widget_slot_mut(id);
        slot.detached = false;
        slot.floating_x = None;
        slot.floating_y = None;
        crate::config::request_debounced_config_save(&self.config, 350);
        self.widget_pop_in_id = Some(id);
        self.play_ui_sound_kind(UiSoundKind::TabSwitch);
        self.expand_page(CarouselPage::Widgets);
        self.set_status(format!("{} docked to Notch", id.short_label()));
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn refresh_command_palette_results(&mut self) {
        let apps = crate::widgets::command_palette::snapshot_indexed_apps();
        self.cmd_palette_results =
            crate::widgets::command_palette::search_command_palette(&self.cmd_palette_query, &apps, 8);
        if self.cmd_palette_results.is_empty() {
            self.cmd_palette_selected = 0;
        } else {
            self.cmd_palette_selected = self
                .cmd_palette_selected
                .min(self.cmd_palette_results.len() - 1);
        }
    }

    pub fn open_command_palette(&mut self, hwnd_raw: usize) {
        crate::widgets::command_palette::ensure_apps_indexed(hwnd_raw);
        if self.lifecycle != NotchLifecycle::Expanded {
            let page = self.default_open_page();
            self.expand_page(page);
        }
        self.notif_inbox_open = false;
        self.webcam_overlay_open = false;
        self.clipboard_qr_text = None;
        self.qr_generator_open = false;
        self.close_lightbox();
        self.cmd_palette_open = true;
        self.cmd_palette_query.clear();
        self.cmd_palette_selected = 0;
        self.cmd_palette_scroll = 0.0;
        self.focused_field = FocusedField::CommandPalette;
        self.refresh_command_palette_results();
        self.cmd_palette_t.set_target(1.0);
        if self.config.motion_preset == MotionPreset::ReducedMotion || self.is_ultra_battery_saver() {
            self.cmd_palette_t.snap(1.0);
        }
        self.recompute_targets();
        self.dirty = true;
    }

    pub fn close_command_palette(&mut self) {
        if !self.cmd_palette_open && self.cmd_palette_t.target == 0.0 {
            return;
        }
        self.cmd_palette_open = false;
        self.cmd_palette_t.set_target(0.0);
        if self.focused_field == FocusedField::CommandPalette {
            self.focused_field = FocusedField::None;
        }
        if self.config.motion_preset == MotionPreset::ReducedMotion || self.is_ultra_battery_saver() {
            self.cmd_palette_t.snap(0.0);
        }
        self.dirty = true;
    }

    pub fn active_qr_payload(&self) -> Option<String> {
        if self.qr_generator_open {
            if self.qr_wifi_mode {
                if self.qr_wifi_ssid.trim().is_empty() {
                    None
                } else {
                    Some(crate::widgets::pdf_merge::format_wifi_qr_payload(
                        &self.qr_wifi_ssid,
                        &self.qr_wifi_pass,
                        "WPA",
                    ))
                }
            } else if self.qr_custom_text.trim().is_empty() {
                None
            } else {
                Some(self.qr_custom_text.trim().to_string())
            }
        } else {
            self.clipboard_qr_text.clone()
        }
    }
}
