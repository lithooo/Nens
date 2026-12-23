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

    #[allow(dead_code)]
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
        let mut attachments = std::mem::take(&mut self.ai_attachments);
        let annots = std::mem::take(&mut self.ai_snip_annotations);
        self.ai_snip_annotate_open = false;
        self.ai_snip_canvas_rect = None;
        if !annots.is_empty() {
            if let Some(img_att) = attachments
                .iter_mut()
                .find(|a| a.kind == crate::widgets::gemini::AttachmentKind::Image)
            {
                if let Some(baked) = composite_snip_annotations_onto_png(&img_att.bytes, &annots) {
                    img_att.bytes = baked;
                    img_att.mime_type = "image/png".to_string();
                }
            }
        }
        let aud = self.ai_audio.take();
        self.ai_last_sent_attachments = attachments.clone();
        self.ai_last_sent_audio = aud.clone();

        let att_labels: Vec<String> = attachments.iter().map(|a| a.label.clone()).collect();
        let has_image = attachments
            .iter()
            .any(|a| a.kind == crate::widgets::gemini::AttachmentKind::Image);
        let prior_turns: Vec<AiTurn> = self.ai_history.iter().cloned().collect();
        let web_search = false;
        let sys_inst = String::new();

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
                if !self
                    .ai_attachments
                    .iter()
                    .any(|a| a.kind == crate::widgets::gemini::AttachmentKind::Image)
                {
                    self.ai_snip_annotate_open = false;
                    self.ai_snip_annotations.clear();
                    self.ai_snip_canvas_rect = None;
                }
                self.dirty = true;
            }
            UiAction::AiToggleSnipAnnotate => {
                self.ai_snip_annotate_open = !self.ai_snip_annotate_open;
                self.dirty = true;
            }
            UiAction::AiSetSnipAnnotTool(tool) => {
                self.ai_snip_tool = tool;
                self.dirty = true;
            }
            UiAction::AiUndoSnipAnnot => {
                self.ai_snip_annotations.pop();
                self.dirty = true;
            }
            UiAction::AiClearSnipAnnots => {
                self.ai_snip_annotations.clear();
                self.dirty = true;
            }
            UiAction::AiExtractImageOcr => {
                if let Some(img_att) = self
                    .ai_attachments
                    .iter()
                    .find(|a| a.kind == crate::widgets::gemini::AttachmentKind::Image)
                    .cloned()
                {
                    let bytes = if self.ai_snip_annotations.is_empty() {
                        img_att.bytes
                    } else {
                        composite_snip_annotations_onto_png(&img_att.bytes, &self.ai_snip_annotations)
                            .unwrap_or(img_att.bytes)
                    };
                    crate::win32::ocr::set_ocr_runtime_config(
                        self.config.ocr_language,
                        self.config.ocr_use_gemini_vision,
                        self.config.ocr_vision_fallback,
                        self.api_key.clone(),
                    );
                    crate::win32::ocr::spawn_offline_ocr_image_bytes(hwnd.0 as usize, bytes);
                    self.set_status("Extracting text (OCR)...");
                }
                self.dirty = true;
            }
            UiAction::AiTranslateImage => {
                if self
                    .ai_attachments
                    .iter()
                    .any(|a| a.kind == crate::widgets::gemini::AttachmentKind::Image)
                {
                    self.ai_prompt = "Extract all text from this image and translate it cleanly (if Arabic -> natural English; if English or another language -> natural Arabic). Preserve structure and key terms.".to_string();
                    self.dispatch_gemini_request(hwnd);
                }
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
                self.ai_history.shrink_to_fit();
                self.ai_code_snippets.clear();
                self.ai_code_snippets.shrink_to_fit();
                self.ai_prompt.clear();
                self.ai_prompt.shrink_to_fit();
                self.ai_editing_idx = None;
                self.ai_edit_backup = None;
                self.ai_attachments.clear();
                self.ai_attachments.shrink_to_fit();
                self.ai_last_sent_attachments.clear();
                self.ai_last_sent_attachments.shrink_to_fit();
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
                self.ai_history.shrink_to_fit();
                self.ai_code_snippets.clear();
                self.ai_code_snippets.shrink_to_fit();
                self.ai_prompt.clear();
                self.ai_prompt.shrink_to_fit();
                self.ai_editor.clear();
                self.ai_attachments.clear();
                self.ai_attachments.shrink_to_fit();
                self.ai_last_sent_attachments.clear();
                self.ai_last_sent_attachments.shrink_to_fit();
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
                    if self.config.motion_preset != MotionPreset::ReducedMotion
                        && !self.is_ultra_battery_saver()
                    {
                        self.expanded_sub_trans_t.snap(0.0);
                        self.expanded_sub_trans_t.set_target(1.0);
                    } else {
                        self.expanded_sub_trans_t.snap(1.0);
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
                self.mark_scrollbar_active(OledScrollId::AiModelDropdown);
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
                    self.ai_models_manual_refresh = true;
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
                self.mark_scrollbar_active(OledScrollId::AiChat);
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

/// Pure-Rust pixel compositor that bakes normalized `[0.0..=1.0]` pre-send snip annotations
/// (freehand pen, highlight, arrow, blur/redact box) directly onto a 32-bit BGRA buffer.
pub fn composite_snip_annotations_onto_bgra(
    bgra: &mut [u8],
    w: u32,
    h: u32,
    annots: &[SnipAnnotation],
) {
    if w == 0 || h == 0 || bgra.len() < (w as usize) * (h as usize) * 4 || annots.is_empty() {
        return;
    }
    let wi = w as i32;
    let hi = h as i32;
    let blend_px = |buf: &mut [u8], px: i32, py: i32, rgb: [u8; 3], a: f32| {
        if px < 0 || py < 0 || px >= wi || py >= hi {
            return;
        }
        let idx = ((py as usize) * (w as usize) + (px as usize)) * 4;
        let inv = 1.0 - a;
        buf[idx] = (buf[idx] as f32 * inv + rgb[2] as f32 * a).clamp(0.0, 255.0) as u8;
        buf[idx + 1] = (buf[idx + 1] as f32 * inv + rgb[1] as f32 * a).clamp(0.0, 255.0) as u8;
        buf[idx + 2] = (buf[idx + 2] as f32 * inv + rgb[0] as f32 * a).clamp(0.0, 255.0) as u8;
        buf[idx + 3] = 255;
    };
    let draw_disc = |buf: &mut [u8], cx: f32, cy: f32, r: f32, rgb: [u8; 3], a: f32| {
        let ri = r.ceil() as i32;
        let cx_i = cx.round() as i32;
        let cy_i = cy.round() as i32;
        let r2 = r * r;
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if (dx * dx + dy * dy) as f32 <= r2 {
                    blend_px(buf, cx_i + dx, cy_i + dy, rgb, a);
                }
            }
        }
    };
    let draw_seg = |buf: &mut [u8], x0: f32, y0: f32, x1: f32, y1: f32, r: f32, rgb: [u8; 3], a: f32| {
        let dist = (x1 - x0).hypot(y1 - y0);
        let steps = (dist * 1.5).ceil().max(1.0) as i32;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            draw_disc(buf, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, r, rgb, a);
        }
    };

    let scale = (w.min(h) as f32 / 480.0).clamp(0.8, 2.5);
    for ann in annots {
        match ann {
            SnipAnnotation::Freehand { tool, pts } => {
                if pts.is_empty() {
                    continue;
                }
                let (rgb, rad, alpha) = match tool {
                    SnipAnnotTool::PenRed => ([244u8, 63, 94], 2.4 * scale, 0.96),
                    SnipAnnotTool::PenAmber => ([245u8, 158, 11], 2.4 * scale, 0.96),
                    SnipAnnotTool::Highlight => ([250u8, 204, 21], 8.5 * scale, 0.36),
                    _ => ([244u8, 63, 94], 2.4 * scale, 0.96),
                };
                if pts.len() == 1 {
                    draw_disc(bgra, pts[0].0 * w as f32, pts[0].1 * h as f32, rad, rgb, alpha);
                } else {
                    for win in pts.windows(2) {
                        draw_seg(
                            bgra,
                            win[0].0 * w as f32,
                            win[0].1 * h as f32,
                            win[1].0 * w as f32,
                            win[1].1 * h as f32,
                            rad,
                            rgb,
                            alpha,
                        );
                    }
                }
            }
            SnipAnnotation::Arrow { start, end } => {
                let x0 = start.0 * w as f32;
                let y0 = start.1 * h as f32;
                let x1 = end.0 * w as f32;
                let y1 = end.1 * h as f32;
                let rgb = [244u8, 63, 94];
                let rad = 2.4 * scale;
                draw_seg(bgra, x0, y0, x1, y1, rad, rgb, 0.98);
                let ang = (y1 - y0).atan2(x1 - x0);
                let head_len = 14.0 * scale;
                for side in [-0.52_f32, 0.52_f32] {
                    let hx = x1 - head_len * (ang + side).cos();
                    let hy = y1 - head_len * (ang + side).sin();
                    draw_seg(bgra, x1, y1, hx, hy, rad, rgb, 0.98);
                }
            }
            SnipAnnotation::BlurBox { x0, y0, x1, y1 } => {
                let lx = ((x0.min(*x1) * w as f32).floor() as i32).clamp(0, wi - 1);
                let rx = ((x0.max(*x1) * w as f32).ceil() as i32).clamp(0, wi);
                let ty = ((y0.min(*y1) * h as f32).floor() as i32).clamp(0, hi - 1);
                let by = ((y0.max(*y1) * h as f32).ceil() as i32).clamp(0, hi);
                let blk = ((w.min(h) as i32) / 36).clamp(8, 22);
                let mut py = ty;
                while py < by {
                    let py_end = (py + blk).min(by);
                    let mut px = lx;
                    while px < rx {
                        let px_end = (px + blk).min(rx);
                        let (mut sb, mut sg, mut sr, mut cnt) = (0u64, 0u64, 0u64, 0u64);
                        for yy in py..py_end {
                            for xx in px..px_end {
                                let idx = ((yy as usize) * (w as usize) + (xx as usize)) * 4;
                                sb += bgra[idx] as u64;
                                sg += bgra[idx + 1] as u64;
                                sr += bgra[idx + 2] as u64;
                                cnt += 1;
                            }
                        }
                        if cnt > 0 {
                            let ab = (sb / cnt) as u8;
                            let ag = (sg / cnt) as u8;
                            let ar = (sr / cnt) as u8;
                            for yy in py..py_end {
                                for xx in px..px_end {
                                    let idx = ((yy as usize) * (w as usize) + (xx as usize)) * 4;
                                    bgra[idx] = ab;
                                    bgra[idx + 1] = ag;
                                    bgra[idx + 2] = ar;
                                    bgra[idx + 3] = 255;
                                }
                            }
                        }
                        px = px_end;
                    }
                    py = py_end;
                }
            }
        }
    }
}

pub fn composite_snip_annotations_onto_png(
    image_bytes: &[u8],
    annots: &[SnipAnnotation],
) -> Option<Vec<u8>> {
    if annots.is_empty() || image_bytes.is_empty() {
        return None;
    }
    let (w, h, mut bgra) = crate::win32::ocr::decode_image_bytes_to_bgra(image_bytes).ok()?;
    composite_snip_annotations_onto_bgra(&mut bgra, w, h, annots);
    crate::win32::ocr::bgra_to_png_bytes(w, h, &bgra).ok()
}
