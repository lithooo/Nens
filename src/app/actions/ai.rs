use super::super::*;

impl AppState {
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

        let active_model_label = match self.config.ai_provider {
            crate::config::AiProvider::GeminiCloud => self.config.ai_model.clone(),
            crate::config::AiProvider::OllamaLocal | crate::config::AiProvider::LmStudioLocal => {
                let m = self.config.local_ai_model.trim();
                if m.is_empty() {
                    self.config.ai_provider.label().to_string()
                } else {
                    m.to_string()
                }
            }
        };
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
            model_used: active_model_label.clone(),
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
        self.notch_resize_live_h = None;
        self.notch_resize_preview_preset = None;
        self.dirty = true;

        let local_base = self.config.effective_local_ai_base_url();
        crate::widgets::gemini::set_active_ai_provider_config(
            self.config.ai_provider,
            local_base.clone(),
            self.config.local_ai_model.clone(),
        );
        logger::event(&format!(
            "Dispatching AI streaming request #{req_id}: provider={:?}, model={}, web={}, persona={}, prompt_len={}, attachments={}, has_voice={}",
            self.config.ai_provider,
            active_model_label,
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

    pub(super) fn exec_ai(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        action: UiAction,
        wants_focus: &mut bool,
    ) {
        match action {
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
            UiAction::AiFocusPrompt => {
                self.focused_field = FocusedField::AiPrompt;
                *wants_focus = true;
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
                    *wants_focus = true;
                    self.set_status("Editing prompt — press Enter to resend or Esc to cancel");
                    self.dirty = true;
                }
            }
            UiAction::AiCancelEdit => {
                self.cancel_ai_edit();
                *wants_focus = true;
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
                    AiMode::Chat => match self.config.ai_provider {
                        crate::config::AiProvider::GeminiCloud => self.config.ai_model = m.clone(),
                        crate::config::AiProvider::OllamaLocal
                        | crate::config::AiProvider::LmStudioLocal => {
                            self.config.local_ai_model = m.clone();
                            crate::widgets::gemini::set_active_ai_provider_config(
                                self.config.ai_provider,
                                self.config.effective_local_ai_base_url(),
                                self.config.local_ai_model.clone(),
                            );
                        }
                    },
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
                    let local_base = self.config.effective_local_ai_base_url();
                    crate::widgets::gemini::set_active_ai_provider_config(
                        self.config.ai_provider,
                        local_base.clone(),
                        self.config.local_ai_model.clone(),
                    );
                    let status_msg = match self.config.ai_provider {
                        crate::config::AiProvider::GeminiCloud => "Fetching all live Gemini models...",
                        crate::config::AiProvider::OllamaLocal => "Discovering local Ollama models...",
                        crate::config::AiProvider::LmStudioLocal => "Discovering local LM Studio models...",
                    };
                    self.set_status(status_msg);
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
            UiAction::CopyAiSelection => {
                if let Some(txt) = self.selected_ai_text() {
                    let _ = clipboard::write_text(hwnd, &txt);
                    self.set_status(format!("Copied {} chars", txt.chars().count()));
                }
                self.ai_ctx_menu_pt = None;
                self.dirty = true;
            }
            _ => {}
        }
    }
}
