use super::*;

pub(super) fn handle_key_down(hwnd: HWND, vk: u32) {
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
                RecordTarget::CommandPaletteHotkey => g.config.command_palette_hotkey = spec,
                RecordTarget::None => {}
            }
            g.recording = RecordTarget::None;
            g.status_msg = format!("Captured shortcut: {}", spec.display_string());
        }
        save_and_apply(hwnd);
        return;
    }

    let ctrl_down = unsafe {
        ((GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0)
            || ((windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0)
    };
    if ctrl_down {
        let cur_buf = |g: &mut SettingsBridge| -> Option<String> {
            let s = match g.focused {
                EditField::ApiKey => g.api_key.clone(),
                EditField::Lat => g.lat_buf.clone(),
                EditField::Lng => g.lng_buf.clone(),
                EditField::CustomModel => g.custom_model_buf.clone(),
                EditField::LocalAiBaseUrl => g.local_ai_base_url_buf.clone(),
                EditField::LocalAiModel => g.local_ai_model_buf.clone(),
                EditField::ShelfCleanCustom => g.shelf_clean_buf.clone(),
                EditField::CloudflareTunnelUrl => g.cf_tunnel_url_buf.clone(),
                EditField::CloudflareTunnelToken => g.cf_tunnel_token_buf.clone(),
                EditField::HiddenAppInput => g.hidden_app_buf.clone(),
                EditField::DevStatusNote => g.config.dev_status_custom_note.clone(),
                EditField::DevStatusFilePath => g.config.dev_status_file_path.clone(),
                EditField::CalendarIcsInput => g.calendar_ics_buf.clone(),
                EditField::CustomAccentHex => g.custom_accent_hex_buf.clone(),
                EditField::FocusGuardKeywordInput => g.focus_guard_input_buf.clone(),
                EditField::LiveTickerConfigInput => g.live_ticker_input_buf.clone(),
                EditField::SearchSettings => g.search_query.clone(),
                EditField::None => return None,
            };
            Some(s)
        };
        if vk == b'C' as u32 || vk == b'X' as u32 {
            let text_opt = get_bridge().lock().ok().and_then(|mut g| {
                let txt = cur_buf(&mut g)?;
                if vk == b'X' as u32 {
                    match g.focused {
                        EditField::ApiKey => g.api_key.clear(),
                        EditField::Lat => g.lat_buf.clear(),
                        EditField::Lng => g.lng_buf.clear(),
                        EditField::CustomModel => g.custom_model_buf.clear(),
                        EditField::LocalAiBaseUrl => g.local_ai_base_url_buf.clear(),
                        EditField::LocalAiModel => g.local_ai_model_buf.clear(),
                        EditField::ShelfCleanCustom => g.shelf_clean_buf.clear(),
                        EditField::CloudflareTunnelUrl => g.cf_tunnel_url_buf.clear(),
                        EditField::CloudflareTunnelToken => g.cf_tunnel_token_buf.clear(),
                        EditField::HiddenAppInput => g.hidden_app_buf.clear(),
                        EditField::DevStatusNote => g.config.dev_status_custom_note.clear(),
                        EditField::DevStatusFilePath => g.config.dev_status_file_path.clear(),
                        EditField::CalendarIcsInput => g.calendar_ics_buf.clear(),
                        EditField::CustomAccentHex => g.custom_accent_hex_buf.clear(),
                        EditField::FocusGuardKeywordInput => g.focus_guard_input_buf.clear(),
                        EditField::LiveTickerConfigInput => g.live_ticker_input_buf.clear(),
                        EditField::SearchSettings => g.search_query.clear(),
                        EditField::None => {}
                    }
                }
                Some(txt)
            });
            if let Some(txt) = text_opt {
                if !txt.is_empty() {
                    let _ = clipboard::write_text(hwnd, &txt);
                }
            }
            return;
        }
        if vk == b'F' as u32 {
            if let Ok(mut g) = get_bridge().lock() {
                g.focused = EditField::SearchSettings;
                g.recording = RecordTarget::None;
            }
            return;
        }
        if vk == b'A' as u32 {
            if let Ok(mut g) = get_bridge().lock() {
                if g.focused != EditField::None {
                    g.status_msg = "Selected field text (Ctrl+C copy / Ctrl+V replace / Ctrl+X cut)".into();
                }
            }
            return;
        }
    }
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
                    EditField::LocalAiBaseUrl => {
                        g.local_ai_base_url_buf = txt.trim().to_string();
                    }
                    EditField::LocalAiModel => {
                        g.local_ai_model_buf = txt.trim().to_string();
                    }
                    EditField::ShelfCleanCustom => {
                        g.shelf_clean_buf = txt.trim().chars().take(12).collect();
                    }
                    EditField::CloudflareTunnelUrl => {
                        g.cf_tunnel_url_buf = txt.trim().chars().take(200).collect();
                    }
                    EditField::CloudflareTunnelToken => {
                        g.cf_tunnel_token_buf = txt.trim().chars().take(512).collect();
                    }
                    EditField::HiddenAppInput => {
                        g.hidden_app_buf = txt.trim().chars().take(96).collect();
                    }
                    EditField::DevStatusNote => {
                        g.config.dev_status_custom_note = txt.trim().chars().take(96).collect();
                    }
                    EditField::DevStatusFilePath => {
                        g.config.dev_status_file_path = txt.trim().chars().take(260).collect();
                    }
                    EditField::CalendarIcsInput => {
                        g.calendar_ics_buf = txt.trim().chars().take(512).collect();
                    }
                    EditField::CustomAccentHex => {
                        g.custom_accent_hex_buf = txt.trim().chars().take(12).collect();
                    }
                    EditField::FocusGuardKeywordInput => {
                        g.focus_guard_input_buf = txt.trim().chars().take(64).collect();
                    }
                    EditField::LiveTickerConfigInput => {
                        g.live_ticker_input_buf = txt.trim().chars().take(160).collect();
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
                EditField::LocalAiBaseUrl => { g.local_ai_base_url_buf.pop(); }
                EditField::LocalAiModel => { g.local_ai_model_buf.pop(); }
                EditField::ShelfCleanCustom => { g.shelf_clean_buf.pop(); }
                EditField::CloudflareTunnelUrl => { g.cf_tunnel_url_buf.pop(); }
                EditField::CloudflareTunnelToken => { g.cf_tunnel_token_buf.pop(); }
                EditField::HiddenAppInput => { g.hidden_app_buf.pop(); }
                EditField::DevStatusNote => { g.config.dev_status_custom_note.pop(); }
                EditField::DevStatusFilePath => { g.config.dev_status_file_path.pop(); }
                EditField::CalendarIcsInput => { g.calendar_ics_buf.pop(); }
                EditField::CustomAccentHex => { g.custom_accent_hex_buf.pop(); }
                EditField::FocusGuardKeywordInput => { g.focus_guard_input_buf.pop(); }
                EditField::LiveTickerConfigInput => { g.live_ticker_input_buf.pop(); }
                EditField::None => {}
            }
        }
    } else if vk == 0x0D {
        let enter_action = get_bridge().lock().ok().and_then(|g| {
            if g.focused == EditField::SearchSettings && !g.search_query.trim().is_empty() {
                let first = search_settings_entries(&g.search_query).first().copied();
                first.map(|e| SettingsAction::JumpSearchResult {
                    category: e.category,
                    id: e.id,
                    drawer: e.in_advanced_drawer,
                })
            } else if g.focused == EditField::HiddenAppInput {
                Some(SettingsAction::AddHiddenApp)
            } else if g.focused == EditField::FocusGuardKeywordInput {
                Some(SettingsAction::AddFocusGuardKeyword)
            } else if g.focused == EditField::CalendarIcsInput {
                Some(SettingsAction::AddCalendarSubscription)
            } else if g.focused == EditField::CustomAccentHex {
                Some(SettingsAction::ApplyCustomAccentHex)
            } else if g.focused == EditField::LiveTickerConfigInput {
                Some(SettingsAction::ApplyLiveTickerConfig)
            } else {
                None
            }
        });
        if let Some(act) = enter_action {
            handle_action(hwnd, act);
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

pub(super) fn handle_char_input(code: u32) {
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
            EditField::LocalAiBaseUrl => {
                if g.local_ai_base_url_buf.len() < 160 && !ch.is_whitespace() {
                    g.local_ai_base_url_buf.push(ch);
                }
            }
            EditField::LocalAiModel => {
                if g.local_ai_model_buf.len() < 120 && !ch.is_whitespace() {
                    g.local_ai_model_buf.push(ch);
                }
            }
            EditField::ShelfCleanCustom => {
                if g.shelf_clean_buf.len() < 12 && (ch.is_ascii_digit() || matches!(ch, 'm' | 'M' | 'h' | 'H')) {
                    g.shelf_clean_buf.push(ch);
                }
            }
            EditField::CloudflareTunnelUrl => {
                if g.cf_tunnel_url_buf.len() < 200 && !ch.is_whitespace() {
                    g.cf_tunnel_url_buf.push(ch);
                }
            }
            EditField::CloudflareTunnelToken => {
                if g.cf_tunnel_token_buf.len() < 512 && !ch.is_whitespace() {
                    g.cf_tunnel_token_buf.push(ch);
                }
            }
            EditField::HiddenAppInput => {
                if g.hidden_app_buf.len() < 96 && !ch.is_control() {
                    g.hidden_app_buf.push(ch);
                }
            }
            EditField::DevStatusNote => {
                if g.config.dev_status_custom_note.chars().count() < 96 && !ch.is_control() {
                    g.config.dev_status_custom_note.push(ch);
                }
            }
            EditField::DevStatusFilePath => {
                if g.config.dev_status_file_path.chars().count() < 260 && !ch.is_control() {
                    g.config.dev_status_file_path.push(ch);
                }
            }
            EditField::CalendarIcsInput => {
                if g.calendar_ics_buf.chars().count() < 512 && !ch.is_control() {
                    g.calendar_ics_buf.push(ch);
                }
            }
            EditField::CustomAccentHex => {
                if g.custom_accent_hex_buf.chars().count() < 12
                    && (ch == '#' || ch.is_ascii_hexdigit())
                {
                    g.custom_accent_hex_buf.push(ch.to_ascii_uppercase());
                }
            }
            EditField::SearchSettings => {
                if g.search_query.chars().count() < 48 {
                    g.search_query.push(ch);
                }
            }
            EditField::FocusGuardKeywordInput => {
                if g.focus_guard_input_buf.len() < 64 && !ch.is_control() {
                    g.focus_guard_input_buf.push(ch);
                }
            }
            EditField::LiveTickerConfigInput => {
                if g.live_ticker_input_buf.chars().count() < 160 && !ch.is_control() {
                    g.live_ticker_input_buf.push(ch);
                }
            }
            EditField::None => {}
        }
    }
}

pub(super) fn handle_action(hwnd: HWND, act: SettingsAction) {
    let mut should_save_immediate = false;
    {
        let Ok(mut g) = get_bridge().lock() else { return };
        if !matches!(act, SettingsAction::FocusField(_)) {
            g.focused = EditField::None;
        }
        if !matches!(act, SettingsAction::StartRecordHotkey(_)) {
            g.recording = RecordTarget::None;
        }
        if !matches!(act, SettingsAction::ToggleAiModelDropdown) {
            g.ai_model_dropdown_open = false;
        }
        match act {
            SettingsAction::SelectSection(s) => {
                if g.section != s {
                    let idx = SettingsSection::ALL.iter().position(|&x| x == s).unwrap_or(0);
                    let target_y = SIDEBAR_LIST_TOP + idx as f32 * SIDEBAR_ROW_PITCH;
                    g.sidebar_pill_y.target = target_y;
                    // Instant content snap when switching tabs prevents lag across heavy Phone Drop / Appearance panels.
                    g.section_trans_t.snap(1.0);
                    if g.config.motion_preset == MotionPreset::ReducedMotion {
                        g.sidebar_pill_y.snap(target_y);
                    }
                }
                g.section = s;
                g.scroll_y = 0.0;
                g.target_scroll_y = None;
                g.pending_scroll_id = None;
                g.dragging_page = None;
                if s == SettingsSection::ShortcutsDiagnostics {
                    g.log_tail_lines = read_log_tail(10);
                }
                drop(g);
                sync_preview_timer(hwnd, s);
                if s == SettingsSection::Productivity {
                    spawn_refresh_audio_devices_if_stale(hwnd, false);
                } else if s == SettingsSection::AiPhoneMascot {
                    spawn_refresh_phone_net_if_stale(hwnd, false);
                }
                return;
            }
            SettingsAction::SetLanguage(lang) => {
                g.config.language = lang;
                g.status_msg = match lang {
                    AppLanguage::En => "Language set to English".into(),
                    AppLanguage::Ar => "تم تعيين اللغة إلى العربية".into(),
                };
                should_save_immediate = true;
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
                g.trigger_motion_preview();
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
            SettingsAction::ToggleClock12hFormat => {
                g.config.clock_12h_format = !g.config.clock_12h_format;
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
            SettingsAction::CycleRecMaxDuration => {
                const DUR_OPTS: [u32; 6] = [0, 60, 180, 300, 600, 1800];
                let i = DUR_OPTS.iter().position(|&x| x == g.config.recorder.max_duration_secs).unwrap_or(0);
                g.config.recorder.max_duration_secs = DUR_OPTS[(i + 1) % DUR_OPTS.len()];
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
            SettingsAction::CycleRecAudioOutputDevice => {
                let mut devs = g.cached_audio_outputs.clone();
                if devs.is_empty() {
                    drop(g);
                    devs = crate::widgets::audio_power::enumerate_audio_outputs();
                    let Ok(mut g2) = get_bridge().lock() else { return };
                    g2.cached_audio_outputs = devs.clone();
                    g2.audio_devices_cached_ms = crate::app::get_tick_ms();
                    let next_id = crate::widgets::audio_power::cycle_audio_device_id(
                        g2.config.recorder.audio_output_device_id.as_deref(),
                        &devs,
                    );
                    let label = crate::widgets::audio_power::audio_device_label(next_id.as_deref(), &devs);
                    g2.config.recorder.audio_output_device_id = next_id.clone();
                    crate::widgets::audio_power::set_configured_loopback_device_id(next_id);
                    g2.status_msg = format!("Audio Output -> {label}");
                    drop(g2);
                    save_and_apply(hwnd);
                    return;
                }
                let next_id = crate::widgets::audio_power::cycle_audio_device_id(
                    g.config.recorder.audio_output_device_id.as_deref(),
                    &devs,
                );
                let label = crate::widgets::audio_power::audio_device_label(next_id.as_deref(), &devs);
                g.config.recorder.audio_output_device_id = next_id.clone();
                crate::widgets::audio_power::set_configured_loopback_device_id(next_id);
                g.status_msg = format!("Audio Output -> {label}");
                should_save_immediate = true;
            }
            SettingsAction::CycleRecAudioInputDevice => {
                let mut devs = g.cached_audio_inputs.clone();
                if devs.is_empty() {
                    drop(g);
                    devs = crate::widgets::audio_power::enumerate_audio_inputs();
                    let Ok(mut g2) = get_bridge().lock() else { return };
                    g2.cached_audio_inputs = devs.clone();
                    g2.audio_devices_cached_ms = crate::app::get_tick_ms();
                    let next_id = crate::widgets::audio_power::cycle_audio_device_id(
                        g2.config.recorder.audio_input_device_id.as_deref(),
                        &devs,
                    );
                    let label = crate::widgets::audio_power::audio_device_label(next_id.as_deref(), &devs);
                    g2.config.recorder.audio_input_device_id = next_id;
                    g2.status_msg = format!("Microphone -> {label}");
                    drop(g2);
                    save_and_apply(hwnd);
                    return;
                }
                let next_id = crate::widgets::audio_power::cycle_audio_device_id(
                    g.config.recorder.audio_input_device_id.as_deref(),
                    &devs,
                );
                let label = crate::widgets::audio_power::audio_device_label(next_id.as_deref(), &devs);
                g.config.recorder.audio_input_device_id = next_id;
                g.status_msg = format!("Microphone -> {label}");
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
                        g.sync_motion_preview_tuning();
                    }
                    SliderKind::SpringDampingScale => {
                        g.config.spring_damping_scale = 0.75 + r * (1.35 - 0.75);
                        g.sync_motion_preview_tuning();
                    }
                    SliderKind::DockRevealSpeed => {
                        g.config.dock_reveal_speed = 0.50 + r * (2.50 - 0.50);
                        g.sync_motion_preview_tuning();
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
                    SliderKind::UiSoundVolume => {
                        g.config.ui_sound_volume = r;
                        g.config.ui_micro_sounds_volume = r;
                        let now_ms = crate::app::get_tick_ms();
                        if now_ms.saturating_sub(g.last_sound_preview_ms) >= 180 {
                            g.last_sound_preview_ms = now_ms;
                            preview_ui_sound(g.config.ui_sound_profile, r);
                        }
                    }
                    SliderKind::DragDetectMargin => {
                        g.config.drag_detect_margin_px = (16.0 + r * (96.0 - 16.0)).round() as u32;
                    }
                    SliderKind::MarqueeSpeed => {
                        g.config.marquee_speed_px_s = (16.0 + r * (64.0 - 16.0)).round().clamp(16.0, 64.0);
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
                if idx < MascotExpression::ALL.len() {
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
                    g.status_msg = "API key saved from clipboard".into();
                    should_save_immediate = true;
                } else {
                    g.status_msg = "Clipboard has no text".into();
                }
            }
            SettingsAction::ClearApiKey => {
                g.api_key.clear();
                should_save_immediate = true;
            }
            SettingsAction::SetModelName(name) => {
                crate::widgets::gemini::invalidate_model_cooldown(&name);
                g.custom_model_buf = name.clone();
                g.config.ai_model = name;
                g.ai_model_dropdown_open = false;
                should_save_immediate = true;
            }
            SettingsAction::ToggleAiModelDropdown => {
                g.ai_model_dropdown_open = !g.ai_model_dropdown_open;
                g.ai_model_dropdown_scroll = 0.0;
                return;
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
                g.config.command_palette_hotkey = config::default_command_palette_hotkey();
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
            SettingsAction::TogglePrayerPreReminder10m => {
                g.config.prayer.pre_reminder_10m_enabled = !g.config.prayer.pre_reminder_10m_enabled;
                should_save_immediate = true;
            }
            SettingsAction::TogglePrayerPauseMedia => {
                g.config.prayer.pause_media_at_prayer = !g.config.prayer.pause_media_at_prayer;
                should_save_immediate = true;
            }
            SettingsAction::TogglePrayerIdlePill => {
                g.config.show_prayer_in_idle_pill = !g.config.show_prayer_in_idle_pill;
                g.config.prayer.show_countdown_in_pill = g.config.show_prayer_in_idle_pill;
                should_save_immediate = true;
            }
            SettingsAction::TogglePrayerPreCountdown => {
                g.config.prayer_pre_countdown_enabled = !g.config.prayer_pre_countdown_enabled;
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
                let next = !(g.config.caps_lock_notice_enabled && g.config.hud.caps_lock);
                g.config.caps_lock_notice_enabled = next;
                g.config.hud.caps_lock = next;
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
            SettingsAction::ToggleMeetingAutoDnd => {
                g.config.meeting_auto_dnd_enabled = !g.config.meeting_auto_dnd_enabled;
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
            SettingsAction::ToggleHeaderSystemStats => {
                g.config.show_header_system_stats = !g.config.show_header_system_stats;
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
                let pd_cfg = g.config.phone_drop.clone();
                drop(g);
                let (json, _) = build_pairing_qr_payload(&pd_cfg);
                let _ = clipboard::write_text(hwnd, &json);
                if let Ok(mut g2) = get_bridge().lock() {
                    g2.status_msg = "Copied pairing JSON to clipboard".into();
                }
                return;
            }
            SettingsAction::PhoneRegenerateToken => {
                g.config.phone_drop.pair_token = config::generate_pairing_token_256();
                g.config.phone_drop.paired_device = None;
                g.config.phone_drop.paired_devices.clear();
                g.config.phone_drop.active_device_idx = 0;
                crate::widgets::phone_drop::clear_replay_cache();
                crate::widgets::phone_drop::set_peer_aes_gcm_supported(false);
                g.status_msg = "Generated new 256-bit pairing token — scan QR once from phone".into();
                drop(g);
                spawn_refresh_phone_net_if_stale(hwnd, true);
                save_and_apply(hwnd);
                return;
            }
            SettingsAction::PhoneProbeNow => {
                let nh = g.notch_hwnd;
                if nh != 0 {
                    unsafe {
                        let _ = PostMessageW(Some(HWND(nh as _)), WM_APP_PHONE_PROBE_REQ, WPARAM(0), LPARAM(0));
                    }
                    g.status_msg = "Probing phone over Wi-Fi / Tailscale...".into();
                }
                drop(g);
                spawn_refresh_phone_net_if_stale(hwnd, true);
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
                g.config.phone_drop.paired_devices.clear();
                g.config.phone_drop.active_device_idx = 0;
                crate::widgets::phone_drop::clear_replay_cache();
                crate::widgets::phone_drop::set_peer_aes_gcm_supported(false);
                g.status_msg = "Unpaired & rotated 256-bit token — scan new QR to pair".into();
                drop(g);
                set_phone_status_snapshot(PhoneConnectionRoute::Unpaired, None, None);
                spawn_refresh_phone_net_if_stale(hwnd, true);
                save_and_apply(hwnd);
                return;
            }
            SettingsAction::PhoneSelectDevice(idx) => {
                if g.config.phone_drop.select_active_device(idx) {
                    let name = g
                        .config
                        .phone_drop
                        .paired_device
                        .as_ref()
                        .map(|d| d.phone_name.clone())
                        .unwrap_or_else(|| "Device".into());
                    g.status_msg = format!("Switched active phone to {name}");
                    let nh = g.notch_hwnd;
                    drop(g);
                    save_and_apply(hwnd);
                    if nh != 0 {
                        unsafe {
                            let _ = PostMessageW(Some(HWND(nh as _)), WM_APP_PHONE_PROBE_REQ, WPARAM(0), LPARAM(0));
                        }
                    }
                    return;
                }
            }
            SettingsAction::PhoneRemoveDevice(idx) => {
                if let Some(removed) = g.config.phone_drop.remove_paired_device(idx) {
                    let now_empty = g.config.phone_drop.paired_device.is_none();
                    g.status_msg = format!("Removed {}", removed.phone_name);
                    drop(g);
                    if now_empty {
                        set_phone_status_snapshot(PhoneConnectionRoute::Unpaired, None, None);
                    }
                    save_and_apply(hwnd);
                    return;
                }
            }
            SettingsAction::TogglePhoneAutoSyncClipboard => {
                g.config.phone_drop.auto_sync_clipboard_to_phone = !g.config.phone_drop.auto_sync_clipboard_to_phone;
                should_save_immediate = true;
            }
            SettingsAction::TogglePhoneInstantClipboardSync => {
                g.config.phone_drop_instant_clipboard_sync = !g.config.phone_drop_instant_clipboard_sync;
                should_save_immediate = true;
            }
            SettingsAction::TogglePhoneBatteryAlerts => {
                g.config.phone_drop.phone_battery_alerts = !g.config.phone_drop.phone_battery_alerts;
                should_save_immediate = true;
            }
            SettingsAction::PhonePickReceiveDir => {
                drop(g);
                if let Some(dir) = crate::win32::hooks::pick_folder_dialog(hwnd) {
                    if let Ok(mut g2) = get_bridge().lock() {
                        g2.config.phone_drop.receive_dir = dir.to_string_lossy().into_owned();
                        g2.status_msg = format!("Receive folder set: {}", g2.config.phone_drop.receive_dir);
                    }
                    save_and_apply(hwnd);
                }
                return;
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
            SettingsAction::ToggleShowCfToken => {
                g.show_cf_token = !g.show_cf_token;
                return;
            }
            SettingsAction::PasteCfTunnelToken => {
                if let Some(txt) = clipboard::read_text(hwnd) {
                    let clean = txt.trim().chars().take(512).collect::<String>();
                    if clean.is_empty() {
                        g.status_msg = "Clipboard is empty — copy your Cloudflare tunnel token first".into();
                    } else {
                        g.cf_tunnel_token_buf = clean;
                        g.status_msg = "Pasted tunnel token — click Save Tunnel to encrypt via DPAPI".into();
                    }
                }
                return;
            }
            SettingsAction::SaveCfNamedTunnel => {
                let norm_url = config::normalize_named_tunnel_url(&g.cf_tunnel_url_buf).unwrap_or_default();
                if !g.cf_tunnel_url_buf.trim().is_empty() && norm_url.is_empty() {
                    g.status_msg = "Invalid Tunnel URL — enter an https:// hostname (e.g. https://notch.example.com)".into();
                    return;
                }
                g.cf_tunnel_url_buf = norm_url.clone();
                g.config.phone_drop.cloudflare_named_tunnel_url = norm_url;
                g.status_msg = "Saved Named Cloudflare Tunnel settings".into();
                should_save_immediate = true;
            }
            SettingsAction::ClearCfNamedTunnel => {
                g.cf_tunnel_url_buf.clear();
                g.cf_tunnel_token_buf.clear();
                g.config.phone_drop.cloudflare_named_tunnel_url.clear();
                let _ = config::save_dpapi_cf_tunnel_token("");
                g.cf_token_saved = false;
                g.show_cf_token = false;
                g.status_msg = "Cleared Named Tunnel — automatic Quick Tunnel active".into();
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
            SettingsAction::ToggleVirtualCam => {
                g.config.phone_drop.virtual_cam_enabled = !g.config.phone_drop.virtual_cam_enabled;
                crate::widgets::virtual_cam::sync_virtual_cam_bridge(
                    g.config.phone_drop.virtual_cam_enabled,
                    g.config.phone_drop.virtual_cam_port,
                );
                g.status_msg = if g.config.phone_drop.virtual_cam_enabled {
                    format!(
                        "Virtual Camera Bridge running (127.0.0.1:{})",
                        g.config.phone_drop.virtual_cam_port
                    )
                } else {
                    "Virtual Camera Bridge paused".into()
                };
                should_save_immediate = true;
            }
            SettingsAction::CopyVirtualCamUrl => {
                let st = crate::widgets::virtual_cam::current_virtual_cam_status();
                let _ = clipboard::write_text(hwnd, &st.mjpeg_url);
                g.status_msg = format!("Copied {}", st.mjpeg_url);
                return;
            }
            SettingsAction::OpenVirtualCamPreview => {
                crate::widgets::virtual_cam::open_virtual_cam_preview();
                g.status_msg = "Opened Nens Virtual Camera live preview in browser".into();
                return;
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
            SettingsAction::StartDragPage(_, _) => {
                return;
            }
            SettingsAction::ReorderPageTo(pid, target_enabled_idx) => {
                let mut enabled_list: Vec<config::PageConfig> =
                    g.config.pages.iter().filter(|p| p.enabled).cloned().collect();
                let disabled_list: Vec<config::PageConfig> =
                    g.config.pages.iter().filter(|p| !p.enabled).cloned().collect();
                if let Some(from_idx) = enabled_list.iter().position(|p| p.id == pid) {
                    let item = enabled_list.remove(from_idx);
                    let insert_at = target_enabled_idx.min(enabled_list.len());
                    enabled_list.insert(insert_at, item);
                    enabled_list.extend(disabled_list);
                    g.config.pages = enabled_list;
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
            SettingsAction::ExportFullDiagnosticLogTxt => {
                let cfg_snap = g.config.clone();
                let mons_snap = if g.monitors.is_empty() {
                    crate::win32::fullscreen::enumerate_monitors()
                } else {
                    g.monitors.clone()
                };
                drop(g);
                let msg = match crate::widgets::diagnostics::export_full_diagnostic_log_txt(&cfg_snap, &mons_snap) {
                    Ok(p) => {
                        crate::widgets::diagnostics::reveal_in_explorer(&p);
                        let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("diagnostic_log.txt");
                        format!("Exported {fname} & opened folder")
                    }
                    Err(e) => format!("Diagnostic log export failed: {e}"),
                };
                if let Ok(mut g) = get_bridge().lock() {
                    g.status_msg = msg;
                }
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                return;
            }
            SettingsAction::ExportDiagnosticsZip => {
                let cfg_snap = g.config.clone();
                let mons_snap = if g.monitors.is_empty() {
                    crate::win32::fullscreen::enumerate_monitors()
                } else {
                    g.monitors.clone()
                };
                drop(g);
                let msg = match crate::widgets::diagnostics::export_diagnostics_zip(&cfg_snap, &mons_snap) {
                    Ok(p) => {
                        crate::widgets::diagnostics::reveal_in_explorer(&p);
                        let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("diagnostics.zip");
                        format!("Exported {fname} & revealed in Explorer")
                    }
                    Err(e) => format!("Diagnostics export failed: {e}"),
                };
                if let Ok(mut g) = get_bridge().lock() {
                    g.status_msg = msg;
                }
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                return;
            }
            SettingsAction::ReportGithubIssue => {
                let cfg_snap = g.config.clone();
                let mons_snap = if g.monitors.is_empty() {
                    crate::win32::fullscreen::enumerate_monitors()
                } else {
                    g.monitors.clone()
                };
                drop(g);
                if let Ok(p) = crate::widgets::diagnostics::export_diagnostics_zip(&cfg_snap, &mons_snap) {
                    crate::widgets::diagnostics::reveal_in_explorer(&p);
                }
                let issue_url = crate::widgets::diagnostics::build_github_issue_url(&cfg_snap, &mons_snap);
                let _ = crate::widgets::phone_drop::open_url_in_default_browser(&issue_url);
                if let Ok(mut g) = get_bridge().lock() {
                    g.status_msg = "Opened GitHub Issue form & revealed Diagnostics ZIP".into();
                }
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                return;
            }
            SettingsAction::SetShapeMode(mode) => {
                g.config.shape_mode = mode;
                g.status_msg = format!("Notch shape set to {}", mode.label());
                should_save_immediate = true;
            }
            SettingsAction::SetVisualizerStyle(style) => {
                g.config.visualizer_style = style;
                g.status_msg = format!("Visualizer style set to {}", style.label());
                should_save_immediate = true;
            }
            SettingsAction::SetAlbumArtStyle(style) => {
                g.config.album_art_style = style;
                g.status_msg = format!("Album art style set to {}", style.label());
                should_save_immediate = true;
            }
            SettingsAction::SetFontPreset(preset) => {
                g.config.font_preset = preset;
                g.status_msg = format!("Font preset set to {}", preset.label());
                should_save_immediate = true;
            }
            SettingsAction::SetNotchExpansionStyle(style) => {
                g.config.notch_expansion_style = style;
                g.status_msg = format!("Expansion style set to {}", style.label());
                should_save_immediate = true;
            }
            SettingsAction::SetDockBarStyle(style) => {
                g.config.dock_bar_style = style;
                g.status_msg = format!("Dock bar style set to {}", style.label());
                should_save_immediate = true;
            }
            SettingsAction::ToggleClockAnalogFace => {
                g.config.clock_analog_face = !g.config.clock_analog_face;
                should_save_immediate = true;
            }
            SettingsAction::ToggleWeatherAmbientMotion => {
                g.config.weather_ambient_motion = !g.config.weather_ambient_motion;
                should_save_immediate = true;
            }
            SettingsAction::ToggleLiveNotchPreviewExpand => {
                g.preview_expanded = !g.preview_expanded;
                let speed = g.config.spring_speed_scale.clamp(0.5, 2.0);
                let damp = g.config.spring_damping_scale.clamp(0.75, 1.35);
                match g.config.motion_preset {
                    MotionPreset::FluidIos => g.preview_expand_t.tune_freq_damping(20.0 * speed, (0.72 * damp).clamp(0.55, 1.05)),
                    MotionPreset::Snappy => g.preview_expand_t.tune_freq_damping(30.0 * speed, (0.88 * damp).clamp(0.60, 1.05)),
                    MotionPreset::Silky => g.preview_expand_t.tune_freq_damping(13.0 * speed, (0.94 * damp).clamp(0.65, 1.05)),
                    MotionPreset::ReducedMotion => g.preview_expand_t.tune_freq_damping(60.0, 1.0),
                }
                let tgt = if g.preview_expanded { 1.0 } else { 0.0 };
                if g.config.notch_power_mode == NotchPowerMode::UltraBatterySaver
                    || g.config.motion_preset == MotionPreset::ReducedMotion
                {
                    g.preview_expand_t.snap(tgt);
                } else {
                    g.preview_expand_t.set_target(tgt);
                }
                drop(g);
                unsafe {
                    let _ = SetTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW, 16, None);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return;
            }
            SettingsAction::ToggleMediaAmbientGlow => {
                g.config.media_ambient_glow = !g.config.media_ambient_glow;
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
            SettingsAction::ToggleBouncyAnimations => {
                g.config.bouncy_animations_enabled = !g.config.bouncy_animations_enabled;
                g.trigger_motion_preview();
                should_save_immediate = true;
            }
            SettingsAction::ToggleClipboardIgnorePasswords => {
                g.config.clipboard_ignore_passwords = !g.config.clipboard_ignore_passwords;
                should_save_immediate = true;
            }
            SettingsAction::ToggleExcludeFromCapture => {
                g.config.exclude_from_capture = !g.config.exclude_from_capture;
                let excl = g.config.exclude_from_capture;
                let notch = HWND(g.notch_hwnd as _);
                crate::win32::window::apply_capture_exclusion(notch, excl);
                should_save_immediate = true;
            }
            SettingsAction::ToggleOledPixelShift => {
                g.config.oled_pixel_shift_enabled = !g.config.oled_pixel_shift_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleResourceSpikeAlert => {
                g.config.resource_spike_alert_enabled = !g.config.resource_spike_alert_enabled;
                should_save_immediate = true;
            }
            SettingsAction::AddHiddenApp => {
                let parts: Vec<String> = g
                    .hidden_app_buf
                    .split([',', ';'])
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if parts.is_empty() {
                    g.status_msg = "Enter an executable name (e.g. vlc.exe)".into();
                    g.focused = EditField::HiddenAppInput;
                    return;
                }
                g.config.hidden_apps.extend(parts);
                crate::config::normalize_hidden_apps_list(&mut g.config.hidden_apps);
                g.hidden_app_buf.clear();
                g.status_msg = format!("Per-App Auto-Hide list updated ({} apps)", g.config.hidden_apps.len());
                should_save_immediate = true;
            }
            SettingsAction::RemoveHiddenApp(idx) => {
                if idx < g.config.hidden_apps.len() {
                    let removed = g.config.hidden_apps.remove(idx);
                    g.status_msg = format!("Removed {removed} from Per-App Auto-Hide");
                    should_save_immediate = true;
                }
            }
            SettingsAction::ToggleSmartGreetingOnWake => {
                g.config.smart_greeting_on_wake = !g.config.smart_greeting_on_wake;
                should_save_immediate = true;
            }
            SettingsAction::ToggleMascotContextAware => {
                g.config.mascot_context_aware_enabled = !g.config.mascot_context_aware_enabled;
                should_save_immediate = true;
            }
            SettingsAction::SetUiSoundProfile(profile) => {
                g.config.ui_sound_profile = profile;
                g.config.ui_micro_sounds_enabled = profile.is_enabled();
                preview_ui_sound(profile, g.config.ui_sound_volume);
                g.status_msg = format!("UI Sound Profile: {}", profile.label());
                should_save_immediate = true;
            }
            SettingsAction::TestUiMicroSound => {
                preview_ui_sound(g.config.ui_sound_profile, g.config.ui_sound_volume);
                g.status_msg = format!(
                    "Previewed {} ({}%)",
                    g.config.ui_sound_profile.label(),
                    (g.config.ui_sound_volume * 100.0).round() as i32
                );
                return;
            }
            SettingsAction::SetClosedNotchScrollAction(action) => {
                g.config.closed_notch_scroll_action = action;
                g.status_msg = format!("Closed-notch scroll gesture: {}", action.label());
                should_save_immediate = true;
            }
            SettingsAction::ToggleGamingMode => {
                g.config.gaming_mode_enabled = !g.config.gaming_mode_enabled;
                g.status_msg = if g.config.gaming_mode_enabled {
                    "Gaming Mode ON (auto-hides Notch & Side Islands in fullscreen games)".into()
                } else {
                    "Gaming Mode OFF".into()
                };
                should_save_immediate = true;
            }
            SettingsAction::ToggleDownloadsAutoShelf => {
                g.config.downloads_auto_shelf_enabled = !g.config.downloads_auto_shelf_enabled;
                g.status_msg = if g.config.downloads_auto_shelf_enabled {
                    "Downloads Auto-Shelf ON".into()
                } else {
                    "Downloads Auto-Shelf OFF".into()
                };
                should_save_immediate = true;
            }
            SettingsAction::SetDownloadsAutoShelfTtl(mins) => {
                g.config.downloads_auto_shelf_ttl_mins = mins.min(1440);
                g.status_msg = if mins == 0 {
                    "Downloads Auto-Shelf expiry: Keep until removed".into()
                } else {
                    format!("Downloads Auto-Shelf TTL set to {mins}m (pinned preserved)")
                };
                should_save_immediate = true;
            }
            SettingsAction::SetAiProvider(provider) => {
                g.config.ai_provider = provider;
                if g.local_ai_base_url_buf.trim().is_empty()
                    || g.local_ai_base_url_buf == AiProvider::OllamaLocal.default_base_url()
                    || g.local_ai_base_url_buf == AiProvider::LmStudioLocal.default_base_url()
                {
                    g.local_ai_base_url_buf = provider.default_base_url().to_string();
                    g.config.local_ai_base_url = g.local_ai_base_url_buf.clone();
                }
                g.local_ai_models.clear();
                g.status_msg = format!("AI Provider: {}", provider.label());
                should_save_immediate = true;
            }
            SettingsAction::ResetLocalAiBaseUrl => {
                let def = g.config.ai_provider.default_base_url().to_string();
                g.local_ai_base_url_buf = def.clone();
                g.config.local_ai_base_url = def;
                g.status_msg = "Reset local AI base URL to default".into();
                should_save_immediate = true;
            }
            SettingsAction::ApplyLocalAiModel => {
                let cleaned = g.local_ai_model_buf.trim().to_string();
                g.config.local_ai_model = cleaned.clone();
                g.status_msg = if cleaned.is_empty() {
                    "Cleared custom local model name".into()
                } else {
                    format!("Active local model: {cleaned}")
                };
                should_save_immediate = true;
            }
            SettingsAction::SelectLocalAiModel(name) => {
                g.local_ai_model_buf = name.clone();
                g.config.local_ai_model = name.clone();
                g.status_msg = format!("Selected local model: {name}");
                should_save_immediate = true;
            }
            SettingsAction::RefreshLocalModels => {
                let provider = g.config.ai_provider;
                if provider == AiProvider::GeminiCloud {
                    return;
                }
                let base_url = if g.local_ai_base_url_buf.trim().is_empty() {
                    provider.default_base_url().to_string()
                } else {
                    g.local_ai_base_url_buf.trim().to_string()
                };
                g.config.local_ai_base_url = base_url.clone();
                g.local_models_busy = true;
                g.status_msg = format!("Discovering local {} models...", provider.label());
                let shwnd_raw = hwnd.0 as usize;
                drop(g);
                save_and_apply(hwnd);
                std::thread::spawn(move || {
                    let res = crate::widgets::gemini::fetch_local_models_http(provider, &base_url);
                    if let Ok(mut slot) = LOCAL_MODELS_MAILBOX
                        .get_or_init(|| Mutex::new(None))
                        .lock()
                    {
                        *slot = Some(res);
                    }
                    unsafe {
                        let h = HWND(shwnd_raw as _);
                        if !h.is_invalid() {
                            let _ = PostMessageW(Some(h), WM_APP_LOCAL_MODELS_DONE, WPARAM(0), LPARAM(0));
                        }
                    }
                });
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
            SettingsAction::ExportNensProfile => {
                let cfg_snap = g.config.clone();
                drop(g);
                if let Some(path) = crate::win32::hooks::save_nens_profile_dialog(hwnd, "nens-profile.nensprofile") {
                    let msg = match config::export_nens_profile(&cfg_snap, &path) {
                        Ok(_) => format!(
                            "Exported profile to {}",
                            path.file_name().and_then(|s| s.to_str()).unwrap_or("nens-profile.nensprofile")
                        ),
                        Err(e) => format!("Profile export failed: {e}"),
                    };
                    if let Ok(mut g) = get_bridge().lock() {
                        g.status_msg = msg;
                    }
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                }
                return;
            }
            SettingsAction::ImportNensProfile => {
                let cur_token = g.config.phone_drop.pair_token.clone();
                drop(g);
                if let Some(path) = crate::win32::hooks::open_nens_profile_dialog(hwnd) {
                    match config::import_nens_profile(&path, &cur_token) {
                        Ok(imported) => {
                            let mut notch_raw = 0usize;
                            if let Ok(mut g) = get_bridge().lock() {
                                g.config = imported.config.clone();
                                g.lat_buf = format!("{:.4}", imported.config.prayer.latitude);
                                g.lng_buf = format!("{:.4}", imported.config.prayer.longitude);
                                g.custom_model_buf = imported.config.ai_model.clone();
                                g.local_ai_base_url_buf = imported.config.effective_local_ai_base_url();
                                g.local_ai_model_buf = imported.config.local_ai_model.clone();
                                g.custom_accent_hex_buf = imported.config.custom_accent_hex.clone().unwrap_or_default();
                                notch_raw = g.notch_hwnd;
                                g.status_msg = "Imported .nensprofile bundle & applied live!".into();
                            }
                            let notch = HWND(notch_raw as _);
                            if !notch.is_invalid() {
                                unsafe {
                                    let _ = PostMessageW(
                                        Some(notch),
                                        crate::win32::window::WM_APP_PROFILE_IMPORTED,
                                        WPARAM(0),
                                        LPARAM(0),
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = get_bridge().lock() {
                                g.status_msg = format!("Profile import failed: {e}");
                            }
                        }
                    }
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                }
                return;
            }
            SettingsAction::ToggleFocusMuteNotifications => {
                g.config.focus_mute_notifications = !g.config.focus_mute_notifications;
                should_save_immediate = true;
            }
            SettingsAction::ToggleFocusDistractionGuard => {
                g.config.focus_distraction_guard_enabled = !g.config.focus_distraction_guard_enabled;
                should_save_immediate = true;
            }
            SettingsAction::AddFocusGuardKeyword => {
                let parts: Vec<String> = g
                    .focus_guard_input_buf
                    .split([',', ';'])
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                if parts.is_empty() {
                    g.status_msg = "Enter a keyword (e.g. youtube, reddit, discord)".into();
                    g.focused = EditField::FocusGuardKeywordInput;
                    return;
                }
                for p in parts {
                    if !g.config.focus_distraction_keywords.iter().any(|k| k.eq_ignore_ascii_case(&p)) {
                        g.config.focus_distraction_keywords.push(p);
                    }
                }
                config::normalize_focus_keywords(&mut g.config.focus_distraction_keywords);
                g.focus_guard_input_buf.clear();
                g.status_msg = format!(
                    "Focus Guard keywords updated ({})",
                    g.config.focus_distraction_keywords.len()
                );
                should_save_immediate = true;
            }
            SettingsAction::RemoveFocusGuardKeyword(idx) => {
                if idx < g.config.focus_distraction_keywords.len() {
                    let removed = g.config.focus_distraction_keywords.remove(idx);
                    g.status_msg = format!("Removed \"{removed}\" from Focus Distraction Guard");
                    should_save_immediate = true;
                }
            }
            SettingsAction::ToggleRecIncludeNens => {
                g.config.recorder_include_nens = !g.config.recorder_include_nens;
                should_save_immediate = true;
            }
            SettingsAction::ToggleCommandPalette => {
                g.config.command_palette_enabled = !g.config.command_palette_enabled;
                should_save_immediate = true;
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
            SettingsAction::JumpSearchResult { category, id, drawer } => {
                g.search_query.clear();
                g.focused = EditField::None;
                let idx = SettingsSection::ALL.iter().position(|&x| x == category).unwrap_or(0);
                let target_y = SIDEBAR_LIST_TOP + idx as f32 * SIDEBAR_ROW_PITCH;
                g.sidebar_pill_y.target = target_y;
                g.section_trans_t.snap(1.0);
                if g.config.motion_preset == MotionPreset::ReducedMotion {
                    g.sidebar_pill_y.snap(target_y);
                }
                g.section = category;
                if let Some(d) = drawer {
                    g.set_drawer_open(d, true);
                }
                g.pending_scroll_id = Some(id);
                g.target_scroll_y = None;
                g.highlight_target = Some((id, crate::app::get_tick_ms()));
                if category == SettingsSection::ShortcutsDiagnostics {
                    g.log_tail_lines = read_log_tail(10);
                }
                drop(g);
                sync_preview_timer(hwnd, category);
                if category == SettingsSection::Productivity {
                    spawn_refresh_audio_devices_if_stale(hwnd, false);
                } else if category == SettingsSection::AiPhoneMascot {
                    spawn_refresh_phone_net_if_stale(hwnd, false);
                }
                return;
            }
            SettingsAction::ClearSearch => {
                g.search_query.clear();
                g.focused = EditField::None;
                return;
            }
            SettingsAction::ToggleAdvancedDrawer(d) => {
                let next = !g.is_drawer_open(d);
                g.set_drawer_open(d, next);
                drop(g);
                unsafe {
                    let _ = SetTimer(Some(hwnd), TIMER_SETTINGS_PREVIEW, 16, None);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return;
            }
            SettingsAction::ResetAppearanceTuningToPreset => {
                let def = AppConfig::default();
                g.config.scale_auto = def.scale_auto;
                g.config.notch_scale = def.notch_scale;
                g.config.notch_width_scale = def.notch_width_scale;
                g.config.expanded_size_preset = def.expanded_size_preset;
                g.config.expanded_width_override = def.expanded_width_override;
                g.config.expanded_height_override = def.expanded_height_override;
                g.config.corner_roundness = def.corner_roundness;
                g.config.top_offset_px = def.top_offset_px;
                g.config.specular_rim_intensity = def.specular_rim_intensity;
                g.config.ambient_glow_strength = def.ambient_glow_strength;
                g.status_msg = "Reset Dimensions & Corners to preset defaults".into();
                should_save_immediate = true;
            }
            SettingsAction::ResetMotionTuningToPreset => {
                let def = AppConfig::default();
                g.config.spring_speed_scale = def.spring_speed_scale;
                g.config.spring_damping_scale = def.spring_damping_scale;
                g.config.dock_reveal_speed = def.dock_reveal_speed;
                g.config.magnetic_edge_pull_strength = def.magnetic_edge_pull_strength;
                g.config.snap_break_distance_px = def.snap_break_distance_px;
                g.config.droplet_ripple_intensity = def.droplet_ripple_intensity;
                g.sync_motion_preview_tuning();
                g.status_msg = "Reset Physics Tuning to preset defaults".into();
                should_save_immediate = true;
            }
            SettingsAction::OpenLogsFolder => {
                crate::widgets::shelf::shell_open(&logger::log_dir());
                g.status_msg = "Opened Logs folder".into();
                return;
            }
            SettingsAction::OpenConfigFolder => {
                crate::widgets::shelf::shell_open(&config::app_data_dir());
                g.status_msg = "Opened Config folder".into();
                return;
            }
            SettingsAction::SetHoverBypassModifier(m) => {
                g.config.hover_bypass_modifier = m;
                should_save_immediate = true;
            }
            SettingsAction::ToggleMonitorExcluded(idx) => {
                if let Some(m) = g.monitors.get(idx) {
                    let id = crate::win32::fullscreen::monitor_stable_id(m, idx);
                    if let Some(pos) = g
                        .config
                        .excluded_monitors
                        .iter()
                        .position(|e| e.eq_ignore_ascii_case(&id))
                    {
                        g.config.excluded_monitors.remove(pos);
                    } else {
                        g.config.excluded_monitors.push(id);
                    }
                    g.config.monitor_index = crate::win32::fullscreen::pick_non_excluded_monitor(
                        &g.monitors,
                        g.config.monitor_index,
                        &g.config.excluded_monitors,
                    );
                    should_save_immediate = true;
                }
            }
            SettingsAction::SetDefaultOpenTab(pid) => {
                g.config.default_open_tab = pid;
                should_save_immediate = true;
            }
            SettingsAction::SetNotchPowerMode(pm) => {
                g.config.notch_power_mode = pm;
                g.status_msg = format!("Power Mode: {}", pm.label());
                should_save_immediate = true;
            }
            SettingsAction::ToggleAutoBatterySaverDc => {
                g.config.auto_battery_saver_on_dc = !g.config.auto_battery_saver_on_dc;
                should_save_immediate = true;
            }
            SettingsAction::ToggleOtpDetector => {
                g.config.otp_detector_enabled = !g.config.otp_detector_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleBatteryHealthAlerts => {
                g.config.battery_health_alerts_enabled = !g.config.battery_health_alerts_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleBattery80Alert => {
                g.config.battery_80_alert_enabled = !g.config.battery_80_alert_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleBatteryLow20Alert => {
                g.config.battery_low_20_alert_enabled = !g.config.battery_low_20_alert_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleBtLowBatteryAlert => {
                g.config.bt_low_battery_alert_enabled = !g.config.bt_low_battery_alert_enabled;
                should_save_immediate = true;
            }
            SettingsAction::SetLiveTickerMode(mode) => {
                g.config.live_ticker_mode = mode;
                g.live_ticker_input_buf = SettingsBridge::active_live_ticker_str(&g.config);
                g.status_msg = format!("Live Ticker mode set to {}", mode.label());
                should_save_immediate = true;
            }
            SettingsAction::ApplyLiveTickerConfig => {
                let cleaned = g.live_ticker_input_buf.trim().to_string();
                let mode = g.config.live_ticker_mode;
                match mode {
                    config::LiveTickerMode::Currencies => g.config.live_ticker_fx_pairs = cleaned.clone(),
                    config::LiveTickerMode::Crypto => g.config.live_ticker_crypto = cleaned.clone(),
                    config::LiveTickerMode::Stocks => g.config.live_ticker_stocks = cleaned.clone(),
                    config::LiveTickerMode::Sports => g.config.live_ticker_sports = cleaned.clone(),
                }
                g.live_ticker_input_buf = cleaned;
                g.status_msg = format!("Saved {} watchlist", mode.label());
                should_save_immediate = true;
            }
            SettingsAction::ToggleWidgetEnabled(id) => {
                let slot = g.config.widget_slot_mut(id);
                slot.enabled = !slot.enabled;
                if !slot.enabled {
                    slot.detached = false;
                }
                g.status_msg = format!(
                    "{} {}",
                    id.label(),
                    if g.config.widget_slot(id).enabled { "enabled" } else { "hidden" }
                );
                should_save_immediate = true;
            }
            SettingsAction::MoveWidgetUp(id) => {
                g.config.normalize_widgets();
                if let Some(idx) = g.config.widgets.iter().position(|w| w.id == id) {
                    if idx > 0 {
                        g.config.widgets.swap(idx, idx - 1);
                        g.status_msg = format!("Moved {} up", id.short_label());
                        should_save_immediate = true;
                    }
                }
            }
            SettingsAction::MoveWidgetDown(id) => {
                g.config.normalize_widgets();
                if let Some(idx) = g.config.widgets.iter().position(|w| w.id == id) {
                    if idx + 1 < g.config.widgets.len() {
                        g.config.widgets.swap(idx, idx + 1);
                        g.status_msg = format!("Moved {} down", id.short_label());
                        should_save_immediate = true;
                    }
                }
            }
            SettingsAction::ToggleWidgetDetached(id) => {
                let slot = g.config.widget_slot_mut(id);
                slot.detached = !slot.detached;
                if slot.detached {
                    slot.enabled = true;
                }
                let detached = slot.detached;
                g.status_msg = format!(
                    "{} {}",
                    id.short_label(),
                    if detached { "popped out to desktop" } else { "docked in Notch" }
                );
                should_save_immediate = true;
            }
            SettingsAction::ToggleWidgetAlwaysOnTop(id) => {
                let slot = g.config.widget_slot_mut(id);
                slot.always_on_top = !slot.always_on_top;
                let top = slot.always_on_top;
                g.status_msg = format!(
                    "{} Always on Top: {}",
                    id.short_label(),
                    if top { "On" } else { "Off" }
                );
                should_save_immediate = true;
            }
            SettingsAction::DockAllWidgets => {
                g.config.normalize_widgets();
                for w in &mut g.config.widgets {
                    w.detached = false;
                }
                g.status_msg = "Docked all floating widgets back to Notch".into();
                should_save_immediate = true;
            }
            SettingsAction::ResetWidgetsOrder => {
                g.config.widgets = config::default_widgets_config();
                g.status_msg = "Restored default widget grid order".into();
                should_save_immediate = true;
            }
            SettingsAction::ToggleCalendarLivePill => {
                g.config.calendar_live_pill_enabled = !g.config.calendar_live_pill_enabled;
                should_save_immediate = true;
            }
            SettingsAction::SetCalendarLeadMins(m) => {
                g.config.calendar_lead_mins = m.clamp(5, 240);
                should_save_immediate = true;
            }
            SettingsAction::SetCalendarSyncInterval(m) => {
                g.config.calendar_sync_interval_mins = m.clamp(5, 1440);
                should_save_immediate = true;
            }
            SettingsAction::AddCalendarSubscription => {
                let raw = g.calendar_ics_buf.trim().to_string();
                if raw.is_empty() {
                    g.status_msg = "Enter an .ics URL or local .ics path".into();
                } else if g
                    .config
                    .calendar_subscriptions
                    .iter()
                    .any(|s| s.url_or_path.eq_ignore_ascii_case(&raw))
                {
                    g.status_msg = "Calendar feed already added".into();
                    g.calendar_ics_buf.clear();
                } else {
                    let temp = config::CalendarSubscription {
                        id: format!("sub_{}", g.config.calendar_subscriptions.len() + 1),
                        label: String::new(),
                        url_or_path: raw.clone(),
                        enabled: true,
                    };
                    let lbl = crate::widgets::calendar::normalize_ics_source_label(&temp);
                    g.config.calendar_subscriptions.push(config::CalendarSubscription {
                        id: temp.id,
                        label: lbl.clone(),
                        url_or_path: raw,
                        enabled: true,
                    });
                    g.calendar_ics_buf.clear();
                    g.status_msg = format!("Added calendar feed: {lbl}");
                    should_save_immediate = true;
                }
            }
            SettingsAction::ToggleCalendarSubscription(idx) => {
                if let Some(sub) = g.config.calendar_subscriptions.get_mut(idx) {
                    sub.enabled = !sub.enabled;
                    should_save_immediate = true;
                }
            }
            SettingsAction::RemoveCalendarSubscription(idx) => {
                if idx < g.config.calendar_subscriptions.len() {
                    let removed = g.config.calendar_subscriptions.remove(idx);
                    g.status_msg = format!("Removed calendar feed: {}", removed.label);
                    should_save_immediate = true;
                }
            }
            SettingsAction::SyncCalendarsNow => {
                let notch_raw = g.notch_hwnd;
                g.status_msg = "Requested calendar .ics sync...".into();
                let notch = HWND(notch_raw as _);
                if !notch.is_invalid() {
                    unsafe {
                        let _ = PostMessageW(
                            Some(notch),
                            crate::win32::window::WM_APP_CALENDAR_SYNC_REQ,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
            SettingsAction::SetThemeKind(th) => {
                g.config.theme = th;
                g.status_msg = format!("Theme: {}", th.label());
                should_save_immediate = true;
            }
            SettingsAction::SetCustomAccentHex(hex_opt) => {
                match hex_opt {
                    Some(h) => {
                        if let Some(rgb) = config::parse_hex_rgb(&h) {
                            let formatted = config::format_hex_rgb(rgb);
                            g.config.custom_accent_hex = Some(formatted.clone());
                            g.custom_accent_hex_buf = formatted.clone();
                            g.status_msg = format!("Accent HEX set to {formatted}");
                            should_save_immediate = true;
                        }
                    }
                    None => {
                        g.config.custom_accent_hex = None;
                        g.custom_accent_hex_buf.clear();
                        g.status_msg = "Accent HEX reset to default".into();
                        should_save_immediate = true;
                    }
                }
            }
            SettingsAction::ApplyCustomAccentHex => {
                let buf = g.custom_accent_hex_buf.clone();
                if let Some(rgb) = config::parse_hex_rgb(&buf) {
                    let formatted = config::format_hex_rgb(rgb);
                    g.config.custom_accent_hex = Some(formatted.clone());
                    g.custom_accent_hex_buf = formatted.clone();
                    g.status_msg = format!("Applied Accent {formatted}");
                    should_save_immediate = true;
                } else if buf.trim().is_empty() {
                    g.config.custom_accent_hex = None;
                    g.status_msg = "Accent HEX cleared".into();
                    should_save_immediate = true;
                } else {
                    g.status_msg = "Invalid HEX color — use #RRGGBB".into();
                }
            }
            SettingsAction::SetNotchSizePreset(sp) => {
                g.config.notch_size_preset = sp;
                g.status_msg = format!("Notch Size Preset: {}", sp.label());
                should_save_immediate = true;
            }
            SettingsAction::SetNotchCornerPreset(cp) => {
                g.config.notch_corner_preset = cp;
                g.status_msg = format!("Corner Preset: {}", cp.label());
                should_save_immediate = true;
            }
            SettingsAction::SetUiDensity(dn) => {
                g.config.ui_density = dn;
                g.status_msg = format!("Display Density: {}", dn.label());
                should_save_immediate = true;
            }
            SettingsAction::ToggleSubtleDotGrid => {
                g.config.subtle_dot_grid_enabled = !g.config.subtle_dot_grid_enabled;
                should_save_immediate = true;
            }
            SettingsAction::ToggleCompactAlbumProgressRing => {
                g.config.compact_album_progress_ring = !g.config.compact_album_progress_ring;
                should_save_immediate = true;
            }
            SettingsAction::ResetCurrentSection => {
                g.section.reset_category(&mut g.config);
                g.sync_motion_preview_tuning();
                g.custom_accent_hex_buf = g.config.custom_accent_hex.clone().unwrap_or_default();
                g.status_msg = format!("Reset {} to defaults", g.section.title());
                should_save_immediate = true;
            }
        }
    }

    if should_save_immediate {
        save_and_apply(hwnd);
    }
}

pub(super) fn save_and_apply(hwnd: HWND) {
    let (
        mut cfg,
        api_key,
        lat_s,
        lng_s,
        custom_m,
        local_url_s,
        local_model_s,
        cf_url_s,
        cf_tok_s,
        _focused,
        active_sec,
        notch_raw,
    ) = {
        let Ok(g) = get_bridge().lock() else { return };
        (
            g.config.clone(),
            g.api_key.trim().to_string(),
            g.lat_buf.clone(),
            g.lng_buf.clone(),
            g.custom_model_buf.clone(),
            g.local_ai_base_url_buf.clone(),
            g.local_ai_model_buf.clone(),
            g.cf_tunnel_url_buf.clone(),
            g.cf_tunnel_token_buf.clone(),
            g.focused,
            g.section,
            g.notch_hwnd,
        )
    };

    let prev_named_url = cfg.phone_drop.cloudflare_named_tunnel_url.clone();
    let norm_cf_url = config::normalize_named_tunnel_url(&cf_url_s).unwrap_or_default();
    if !cf_url_s.trim().is_empty() && norm_cf_url.is_empty() && active_sec == SettingsSection::AiPhoneMascot {
        if let Ok(mut g) = get_bridge().lock() {
            g.status_msg = "Invalid Tunnel URL — enter an https:// domain (e.g. https://notch.example.com)".into();
        }
        return;
    }
    cfg.phone_drop.cloudflare_named_tunnel_url = norm_cf_url.clone();
    let mut tunnel_changed = norm_cf_url != prev_named_url;
    let cf_tok_trimmed = cf_tok_s.trim();
    if !cf_tok_trimmed.is_empty() {
        if let Err(e) = config::save_dpapi_cf_tunnel_token(cf_tok_trimmed) {
            if let Ok(mut g) = get_bridge().lock() {
                g.status_msg = format!("Tunnel token DPAPI error: {e}");
            }
            return;
        }
        tunnel_changed = true;
    }

    let cm = custom_m.trim().trim_start_matches("models/").to_string();
    if !cm.is_empty() && cm != cfg.ai_model {
        cfg.ai_model = cm.clone();
        if !cfg.cached_ai_models.iter().any(|m| m == &cm) {
            cfg.cached_ai_models.insert(0, cm);
        }
    }
    cfg.local_ai_base_url = local_url_s.trim().to_string();
    cfg.local_ai_model = local_model_s.trim().to_string();
    crate::widgets::gemini::set_active_ai_provider_config(
        cfg.ai_provider,
        cfg.effective_local_ai_base_url(),
        cfg.local_ai_model.clone(),
    );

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
    } else if active_sec == SettingsSection::Productivity {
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
    config::flush_debounced_config_save();
    let wrote_cfg = match config::save_config_if_dirty(&cfg) {
        Ok(w) => w,
        Err(e) => {
            if let Ok(mut g) = get_bridge().lock() {
                g.status_msg = format!("Config save error: {e}");
            }
            return;
        }
    };

    if let Ok(mut g) = get_bridge().lock() {
        g.config = cfg.clone();
        g.api_key = api_key.clone();
        g.cf_tunnel_url_buf = cfg.phone_drop.cloudflare_named_tunnel_url.clone();
        if !cf_tok_s.trim().is_empty() {
            g.cf_tunnel_token_buf.clear();
            g.cf_token_saved = config::has_dpapi_cf_tunnel_token();
        }
        g.pending_update = Some(PendingSettingsUpdate {
            config: cfg.clone(),
            api_key: api_key.clone(),
        });
        g.status_msg = if wrote_cfg || tunnel_changed {
            "Saved and applied to Nens!".into()
        } else {
            "Applied (no config changes on disk)".into()
        };
    }
    if tunnel_changed {
        crate::widgets::phone_drop::request_cloudflare_tunnel_restart();
    }

    if wrote_cfg || tunnel_changed {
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
    }

    let notch = HWND(notch_raw as _);
    if !notch.is_invalid() {
        unsafe { let _ = PostMessageW(Some(notch), WM_APP_SETTINGS_UPDATED, WPARAM(0), LPARAM(0)); }
    }
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

