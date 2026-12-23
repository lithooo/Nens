use super::*;

impl WindowContext {
    pub fn focus_for_typing(&mut self, enable: bool) {
        self.focus_for_typing_opt(enable, true);
    }

    pub fn focus_for_typing_opt(&mut self, enable: bool, restore_prev: bool) {
        unsafe {
            if enable {
                let already_focused = self.typing_active
                    && GetForegroundWindow() == self.hwnd
                    && GetFocus() == self.hwnd;
                if already_focused {
                    return;
                }
                let fg = GetForegroundWindow();
                if !fg.is_invalid() && fg != self.hwnd {
                    self.prev_foreground = Some(fg);
                }
                let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
                let new_ex = ex & !WS_EX_NOACTIVATE.0;
                if new_ex != ex {
                    SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, new_ex as isize);
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
                    );
                }
                let cur_tid = GetCurrentThreadId();
                let fg_tid = if !fg.is_invalid() && fg != self.hwnd {
                    GetWindowThreadProcessId(fg, None)
                } else {
                    0
                };
                let attached = fg_tid != 0 && fg_tid != cur_tid
                    && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
                let _ = BringWindowToTop(self.hwnd);
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(Some(self.hwnd));
                if attached {
                    let _ = AttachThreadInput(cur_tid, fg_tid, false);
                }
                self.typing_active = true;
            } else {
                if !self.typing_active {
                    return;
                }
                let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
                let new_ex = ex | WS_EX_NOACTIVATE.0;
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, new_ex as isize);
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                let prev = self.prev_foreground.take();
                if restore_prev {
                    if let Some(prev) = prev {
                        if windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(prev)).as_bool() {
                            let _ = SetForegroundWindow(prev);
                        }
                    }
                }
                self.typing_active = false;
            }
        }
    }

    pub fn hit_test_ai_editor(&self, lx: f32, ly: f32) -> Option<usize> {
        let (l, t, r, b) = self.app.ai_editor.last_rect;
        if r <= l + 4.0 || b <= t + 4.0 {
            return Some(self.app.ai_editor.text.len());
        }
        let max_w = (r - l).max(20.0);
        let max_h = (b - t).max(20.0);
        let rel_x = (lx - l).clamp(0.0, max_w);
        let rel_y = (ly - t + self.app.ai_editor.scroll_y).max(0.0);
        let utf16: Vec<u16> = self.app.ai_editor.text.encode_utf16().collect();
        unsafe {
            let layout = self
                .gpu
                .dwrite
                .CreateTextLayout(&utf16, &self.gpu.styles.body, max_w, max_h)
                .ok()?;
            let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            let _ = layout.SetReadingDirection(if self.app.ai_editor.last_rtl {
                DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
            } else {
                DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
            });
            let _ = layout.SetTextAlignment(if self.app.ai_editor.last_rtl {
                DWRITE_TEXT_ALIGNMENT_TRAILING
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            let mut trailing = windows::core::BOOL::default();
            let mut inside = windows::core::BOOL::default();
            let mut metrics = DWRITE_HIT_TEST_METRICS::default();
            if layout
                .HitTestPoint(rel_x, rel_y, &mut trailing, &mut inside, &mut metrics)
                .is_err()
            {
                return None;
            }
            let utf16_pos = metrics.textPosition as usize + if trailing.as_bool() { 1 } else { 0 };
            let mut u16_acc = 0usize;
            for (bidx, ch) in self.app.ai_editor.text.char_indices() {
                if u16_acc >= utf16_pos {
                    return Some(bidx);
                }
                u16_acc += ch.len_utf16();
            }
            Some(self.app.ai_editor.text.len())
        }
    }

    /// DirectWrite point hit-testing across rendered Ask AI response blocks (supports RTL Arabic + LTR English).
    pub fn hit_test_ai_response(&self, lx: f32, ly: f32) -> Option<(usize, u32)> {
        if self.app.ai_selectable_blocks.is_empty() {
            return None;
        }
        let mut chosen_idx: Option<usize> = None;
        let mut best_dist = f32::MAX;
        for (i, blk) in self.app.ai_selectable_blocks.iter().enumerate() {
            if lx >= blk.x - 10.0 && lx <= blk.x + blk.w + 10.0 && ly >= blk.y - 4.0 && ly <= blk.y + blk.h + 4.0 {
                chosen_idx = Some(i);
                break;
            }
            let dy = if ly < blk.y {
                blk.y - ly
            } else if ly > blk.y + blk.h {
                ly - (blk.y + blk.h)
            } else {
                0.0
            };
            if dy < best_dist {
                best_dist = dy;
                chosen_idx = Some(i);
            }
        }
        let idx = chosen_idx?;
        let blk = &self.app.ai_selectable_blocks[idx];
        let sc = self.app.effective_scale().max(0.5);
        let rel_x = ((lx - blk.x) / sc).clamp(0.0, blk.max_w);
        let rel_y = ((ly - blk.y) / sc).clamp(0.0, (blk.h / sc).max(16.0));
        let fmt = if blk.is_code {
            &self.gpu.styles.mono
        } else if blk.is_bold {
            &self.gpu.styles.bold
        } else {
            &self.gpu.styles.body
        };
        let utf16: Vec<u16> = blk.text.encode_utf16().collect();
        unsafe {
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            let _ = fmt.SetReadingDirection(if blk.rtl {
                DWRITE_READING_DIRECTION_RIGHT_TO_LEFT
            } else {
                DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
            });
            let _ = fmt.SetTextAlignment(if blk.rtl {
                DWRITE_TEXT_ALIGNMENT_TRAILING
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            let layout = self
                .gpu
                .dwrite
                .CreateTextLayout(&utf16, fmt, blk.max_w.max(40.0), (blk.h / sc).max(20.0))
                .ok()?;
            let mut trailing = windows::core::BOOL::default();
            let mut inside = windows::core::BOOL::default();
            let mut metrics = DWRITE_HIT_TEST_METRICS::default();
            let res = layout.HitTestPoint(rel_x, rel_y, &mut trailing, &mut inside, &mut metrics);
            let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
            res.ok()?;
            let u16_pos = (metrics.textPosition + if trailing.as_bool() { 1 } else { 0 })
                .min(utf16.len() as u32);
            Some((idx, u16_pos))
        }
    }

    pub fn run_test_lab_action(&mut self, code: u32) {
        let now = get_tick_ms();
        self.app.fullscreen_hidden = false;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNA);
        }
        match code {
            1 => {
                // Volume HUD + animated rolling digit sweep
                let cur = self.app.volume.level;
                let next = if cur > 0.72 { 0.28 } else { (cur + 0.22).min(0.96) };
                self.app.volume.level = next;
                self.app.volume.muted = false;
                self.app.volume_bar_t.set_target(next);
                self.app.show_hud(HudKind::Volume, 2600);
                self.app.set_status(format!("Test Lab: Volume HUD → {:.0}%", next * 100.0));
            }
            2 => {
                // Mute shake HUD
                self.app.mute_shake_t.snap(0.0);
                self.app.mute_shake_t.velocity = 16.0;
                self.app.mute_shake_t.set_target(0.0);
                self.app.volume.muted = !self.app.volume.muted;
                self.app.show_hud(HudKind::Volume, 2400);
                self.app.set_status("Test Lab: Mute Shake HUD");
            }
            3 => {
                // Brightness sweep HUD
                let next_b = if self.app.brightness_level > 70 { 42 } else { 88 };
                self.app.brightness_level = next_b;
                self.app.brightness_bar_t.set_target(next_b as f32 / 100.0);
                self.app.show_hud(HudKind::Brightness, 2400);
                self.app.set_status(format!("Test Lab: Brightness HUD → {next_b}%"));
            }
            4 => {
                // Keyboard Language Switch (AR <-> EN)
                self.app.kbd_prev_short = self.app.kbd_short.clone();
                if self.app.kbd_short == "EN" {
                    self.app.kbd_short = "AR".into();
                    self.app.kbd_full = "Arabic (Egypt)".into();
                } else {
                    self.app.kbd_short = "EN".into();
                    self.app.kbd_full = "English (US)".into();
                }
                self.app.kbd_flip_t.snap(0.0);
                self.app.kbd_flip_t.set_target(1.0);
                self.app.show_hud(HudKind::KeyboardLayout, 2600);
            }
            5 => {
                // Caps Lock HUD
                self.app.caps_lock_on = !self.app.caps_lock_on;
                self.app.show_hud(HudKind::CapsLock, 2200);
            }
            6 => {
                // Slide-Up + Motion Blur pill swap demo
                self.app.ocr_copied_preview = "Smooth Upward Motion-Blur Transition".into();
                self.app.hud_event_rev = self.app.hud_event_rev.wrapping_add(1);
                self.app.show_hud(HudKind::OcrCopied, 3000);
            }
            7 => {
                // Incoming Phone Clipboard toast
                let pname = self
                    .app
                    .config
                    .phone_drop
                    .paired_device
                    .as_ref()
                    .map(|d| friendly_phone_display_name(&d.phone_name))
                    .unwrap_or_else(|| "Phone".into());
                self.app.phone_notif_banner = None;
                self.app.phone_continuity_banner = Some(PhoneContinuityBanner::ClipboardText {
                    phone_name: pname,
                    preview: "Sample synced clipboard snippet from Phone".into(),
                    via_route: "Local Wi-Fi".into(),
                    expires_ms: now + 4500,
                });
                self.app.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                self.app.show_hud(HudKind::PhoneContinuity, 4500);
            }
            8 => {
                // Incoming Phone Photo/File toast
                let sample = crate::config::default_phone_drop_receive_dir().join("TestLab_Sample.png");
                let _ = crate::widgets::transform_studio::write_sample_studio_png(&sample);
                let pname = self
                    .app
                    .config
                    .phone_drop
                    .paired_device
                    .as_ref()
                    .map(|d| friendly_phone_display_name(&d.phone_name))
                    .unwrap_or_else(|| "Phone".into());
                self.app.phone_recv_banner = Some((
                    crate::widgets::phone_drop::ReceivedPhoneFile {
                        path: sample,
                        file_name: "TestLab_Sample.png".into(),
                        phone_name: pname,
                        size_bytes: 18_420,
                        via_route: "Local Wi-Fi".into(),
                    },
                    now + 5500,
                ));
                self.app.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                self.app.show_hud(HudKind::PhoneTransfer, 5500);
            }
            9 => {
                // USB / Phone Charging toast
                let pname = self
                    .app
                    .config
                    .phone_drop
                    .paired_device
                    .as_ref()
                    .map(|d| friendly_phone_display_name(&d.phone_name))
                    .unwrap_or_else(|| "Phone".into());
                self.app.device_event = Some(DeviceEventInfo {
                    kind: DeviceKind::WiredPhone,
                    name: pname,
                    connected: true,
                    charging: true,
                    battery_pct: self.app.phone_battery_pct.or(Some(84)),
                });
                self.app.show_hud(HudKind::DeviceEvent, 3800);
            }
            10 => {
                // Media Track Change toast
                if !self.app.media.has_session {
                    self.app.media.title = "Midnight City (Test Lab)".into();
                    self.app.media.artist = "Nens Audio Preview".into();
                }
                self.app.show_hud(HudKind::TrackChange, 3200);
            }
            11 => {
                // Drag-and-Drop Overlay toggle demo
                self.app.drag_hover = !self.app.drag_hover;
                if self.app.drag_hover {
                    self.app.shelf_mode = ShelfMode::Files;
                    self.app.seg_shelf_t.snap(0.0);
                    self.app.expand_page(CarouselPage::Shelf);
                    self.app.set_status("Drag overlay active — click again for exit spring");
                } else {
                    self.app.collapsed_via_outside_click = true;
                    self.app.collapse_to_pill();
                }
            }
            12 => {
                // Floating Mouse-Jiggle Basket demo near center of active monitor
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                }
                let pname = self
                    .app
                    .config
                    .phone_drop
                    .paired_device
                    .as_ref()
                    .map(|d| friendly_phone_display_name(&d.phone_name));
                basket_window::show_basket_near_cursor(self.hwnd, pname.as_deref(), pt.x, pt.y);
            }
            13 => {
                // Transform Studio with generated sample PNG
                let sample = std::env::temp_dir().join("Nens_TestLab_Studio.png");
                if crate::widgets::transform_studio::write_sample_studio_png(&sample).is_ok() {
                    transform_window::open_with_files(
                        self.hwnd,
                        vec![sample],
                        self.app.config.transform_presets.clone(),
                    );
                }
            }
            14 => {
                // Dynamic Island drag / snap demo
                self.app.config.island_custom_x_frac = None;
                self.app.config.island_custom_y_px = None;
                self.app.droplet_y_scale.snap(1.18);
                self.app.droplet_y_scale.set_target(1.0);
                self.app.wake_collapsed();
                self.app.set_status("Island snapped to top-center (drag any spot to move)");
            }
            15 => {
                // Eyes / Idle animation trigger
                self.app.hud_kind = None;
                self.app.active_notification = None;
                self.app.trigger_eyes_peek(now);
            }
            16 => {
                // Clipboard OCR test (sample EN+AR PNG)
                let sample = std::env::temp_dir().join("Nens_OCR_Test.png");
                if crate::widgets::transform_studio::write_sample_studio_png(&sample).is_ok() {
                    if let Ok(bytes) = std::fs::read(&sample) {
                        ocr::spawn_offline_ocr_image_bytes(self.hwnd.0 as usize, bytes);
                        self.app.set_status("Running Test Lab OCR...");
                    }
                }
            }
            17 => {
                // Rich URL Preview test
                let url = "https://github.com/rust-lang/rust".to_string();
                let id = self.app.clipboard_history.push_url_entry(&url);
                crate::widgets::clipboard_history::spawn_fetch_url_preview(
                    self.hwnd.0 as usize,
                    id,
                    url.clone(),
                );
                self.app.shelf_mode = ShelfMode::Clipboard;
                self.app.seg_shelf_t.snap(1.0);
                self.app.expand_page(CarouselPage::Shelf);
                self.app.set_status(format!("Fetching rich URL preview: {url}"));
            }
            18 => {
                // Connected Phone Ping & Latency
                if let Some(dev) = self.app.config.phone_drop.paired_device.clone() {
                    spawn_probe_phone_status(
                        self.hwnd,
                        dev,
                        self.app.config.phone_drop.pair_token.clone(),
                        self.app.phone_pair_mailbox.clone(),
                    );
                    self.app.set_status("Pinging paired phone...");
                } else {
                    self.app.set_status("No phone paired — scan QR in Phone Drop");
                }
            }
            19 => {
                // DXGI Screen Stream health
                let (_ok, backend, mons) = crate::widgets::screen_stream::probe_dxgi_health();
                let active = crate::widgets::screen_stream::active_stream_count();
                self.app.set_status(format!(
                    "Screen Stream: {backend} · {mons} monitor(s) · {active} active"
                ));
            }
            20 => {
                // Lightshot Smart Snip & Annotate overlay
                snip::start_screen_snip(self.hwnd);
                return;
            }
            21 => {
                // Instant Floating Translator (AR <-> EN) pill
                self.app.start_instant_translate(
                    self.hwnd,
                    "Hello! Welcome to Nens AI Workspace.".to_string(),
                );
            }
            22 => {
                // Smart Shelf Auto-Clean prune check
                let ttl = self.app.config.shelf_auto_clean_mins;
                let now_s = crate::widgets::shelf::current_epoch_secs();
                let removed = self.app.shelf.prune_expired(ttl, now_s);
                self.app.shelf_mode = ShelfMode::Files;
                self.app.expand_page(CarouselPage::Shelf);
                if ttl == 0 {
                    self.app.set_status("Shelf Auto-Clean is Off (enable in Settings -> Shelf)");
                } else {
                    self.app.set_status(format!("Shelf Auto-Clean ({ttl}m): removed {removed} temporary item(s)"));
                }
            }
            23 => {
                // Toggle Deep Focus Mode + Pomodoro + DND Sync
                let next = !self.app.deep_focus_active;
                self.app.expand_page(CarouselPage::Focus);
                self.app.set_deep_focus(next);
            }
            24 => {
                // Preview Video Controls (-10s/+10s & 1x/1.5x/2x) in Media Tab
                if !self.app.media.has_session {
                    self.app.media.has_session = true;
                    self.app.media.is_playing = true;
                    self.app.media.title = "YouTube Video Preview".into();
                    self.app.media.artist = "Chrome".into();
                    self.app.media.app_id = "chrome.exe".into();
                    self.app.media.duration_ms = 240_000;
                    self.app.media.position_ms = 65_000;
                    self.app.media.playback_rate = 1.5;
                }
                self.app.media.is_video = true;
                self.app.expand_page(CarouselPage::Music);
                self.app.set_status("Video quick controls (-10s / +10s · 1x / 1.5x / 2x)");
            }
            25 => {
                // App-Only Resource Telemetry Rolling Odometer sweep (Nens RAM / CPU / GPU)
                self.app.config.show_telemetry_pill = true;
                self.app.system_stats = Some(crate::widgets::hud_monitors::SystemStats {
                    cpu_tenths: 24,
                    ram_mb: 64,
                    proc_gpu_tenths: 18,
                    net_down_bps: 0,
                    net_up_bps: 0,
                });
                self.app.tele_cpu_anim = 0.6;
                self.app.tele_ram_anim = 48.0;
                self.app.tele_gpu_anim = 0.4;
                self.app.set_status("Nens Telemetry odometer sweep (RAM / CPU / GPU)");
            }
            26 => {
                // Gooey Metaball Liquid Merge Pill demo
                self.app.config.gooey_liquid_merge_enabled = true;
                self.app.set_status("Gooey liquid metaball merge · ink-drop physics");
            }
            27 => {
                // Beat-Reactive Album Art Glow demo
                if !self.app.media.has_session {
                    self.app.media.has_session = true;
                    self.app.media.title = "Midnight City (Test Lab)".into();
                    self.app.media.artist = "Nens Audio Preview".into();
                }
                self.app.media.is_playing = true;
                self.app.config.beat_reactive_glow_enabled = true;
                self.app.beat_glow_env = 0.92;
                self.app.expand_page(CarouselPage::Music);
                self.app.set_status("Beat-reactive album glow · bass energy pulse");
            }
            28 => {
                // Animated Tab Micro-Icons demo
                self.app.config.animated_tab_icons_enabled = true;
                self.app.expand_page(CarouselPage::Music);
                self.app.set_status("Animated dock micro-icons active across all 7 tabs");
            }
            30 => {
                // Smart Daily Greeting + Live Weather Pill
                let _ = self.app.trigger_smart_greeting_with_force(self.hwnd, true);
            }
            31 => {
                // Per-Digit Rolling Odometer Volume sweep demo
                self.app.volume.level = 0.50;
                self.app.volume.muted = false;
                self.app.volume_bar_t.set_target(0.50);
                self.app.update_odometer(101, "49%", now);
                self.app.show_hud(HudKind::Volume, 2400);
                self.app.set_status("Per-digit odometer rolling · 49% -> 50%");
            }
            32 => {
                // Context Eyes: 5m Idle Sleep Mode
                self.app.config.mascot_eyes_enabled = true;
                self.app.config.mascot_context_aware_enabled = true;
                self.app.mascot_demo_sleep_until_ms = now + 5000;
                self.app.hud_kind = None;
                self.app.active_notification = None;
                self.app.trigger_eyes_peek(now);
            }
            33 => {
                // Test Detached GitHub Releases Update Pill
                self.app.available_update = Some(AvailableUpdate {
                    version_tag: "v0.69.0-preview".into(),
                    title: "Nens 0.69.0".into(),
                    html_url: "https://github.com/lithooo/Nens/releases".into(),
                    download_url: "https://github.com/lithooo/Nens/releases".into(),
                    checksum_url: None,
                });
                self.app.update_pill_dismissed = false;
                self.app.update_pill_t.set_target(1.0);
                self.app.collapse_to_pill();
                self.app.set_status("Test Lab: Update Pill Preview");
            }
            34 => {
                // Test 3-Step First-Run Onboarding Wizard
                self.app.onboarding_active = true;
                self.app.onboarding_step = 0;
                self.app.refresh_onboarding_qr();
                self.app.expand_page(self.app.default_open_page());
                self.app.set_status("Test Lab: 3-Step Onboarding");
            }
            35 => {
                // Test Per-App Volume Mixer Drawer (WASAPI)
                self.app.app_audio_sessions = crate::widgets::audio_power::enumerate_app_audio_sessions();
                self.app.last_app_audio_poll_ms = now;
                self.app.app_volume_drawer_open = true;
                self.app.expand_page(CarouselPage::Music);
                self.app.set_status("Test Lab: Per-App Mixer");
            }
            36 => {
                // Test Multi-Sound Ambient Mixer (Rain Indoor + Fireplace + Thunder)
                self.app.config.focus_custom_audio_enabled = false;
                self.app.config.focus_mixer_active = [false; 9];
                self.app.config.focus_mixer_active[FocusSoundKind::RainIndoor.index()] = true;
                self.app.config.focus_mixer_active[FocusSoundKind::Fireplace.index()] = true;
                self.app.config.focus_mixer_active[FocusSoundKind::Thunder.index()] = true;
                self.app.config.focus_mixer_volumes[FocusSoundKind::RainIndoor.index()] = 0.72;
                self.app.config.focus_mixer_volumes[FocusSoundKind::Fireplace.index()] = 0.45;
                self.app.config.focus_mixer_volumes[FocusSoundKind::Thunder.index()] = 0.28;
                self.app.sync_focus_sound_mix();
                if !self.app.focus_sounds.is_playing() {
                    let _ = self.app.focus_sounds.start();
                }
                self.app.expand_page(CarouselPage::Focus);
                self.app.set_status("Test Lab: Cozy Storm 3-Layer Mix");
            }
            40 => {
                // Test Battery 80% Charge Limit Alert
                self.app.battery_health_msg =
                    "Battery at 80% — Unplug to preserve health (Preview)".into();
                self.app.show_hud_preview(HudKind::BatteryHealth, 4800);
                self.app.wake_collapsed();
                self.app.recompute_targets();
                self.sync_window_geometry();
                self.app.set_status("Previewed Battery 80% Alert");
            }
            41 => {
                // Test Battery Low 20% Warning Alert
                self.app.battery_health_msg =
                    "Battery Low (20%) · 14.2W · ~1h 18m left (Preview)".into();
                self.app.show_hud_preview(HudKind::BatteryHealth, 5200);
                self.app.wake_collapsed();
                self.app.recompute_targets();
                self.sync_window_geometry();
                self.app.set_status("Previewed Battery Low 20% Alert");
            }
            42 => {
                // Test Bluetooth Low Battery (<15%) Alert
                self.app.battery_health_msg = "Low Battery: AirPods Pro (12%) (Preview)".into();
                self.app.show_hud_preview(HudKind::BatteryHealth, 5200);
                self.app.wake_collapsed();
                self.app.recompute_targets();
                self.sync_window_geometry();
                self.app.set_status("Previewed Bluetooth Low Battery Alert");
            }
            43 => {
                // Test Sustained Resource Spike Alert
                self.app.resource_spike_alert =
                    Some(crate::widgets::hud_monitors::ResourceSpikeAlert {
                        kind: crate::widgets::hud_monitors::ResourceSpikeKind::Cpu,
                        value_pct: 97,
                        top_process: "cargo.exe (Preview)".into(),
                    });
                self.app.show_hud_preview(HudKind::ResourceSpike, 5200);
                self.app.wake_collapsed();
                self.app.recompute_targets();
                self.sync_window_geometry();
                self.app.set_status("Previewed Resource Spike Alert");
            }
            _ => {}
        }
        self.app.recompute_targets();
        self.sync_window_geometry();
        self.app.dirty = true;
    }

    pub fn sync_window_geometry(&mut self) {
        self.app.sync_webcam_activation(self.hwnd);
        self.gpu.set_font_scale(
            self.app.config.font_scale * self.app.config.ui_density.font_scale_mul(),
        );
        self.gpu.set_lyrics_font_scale(self.app.config.lyrics_font_scale);
        self.gpu.set_font_preset(self.app.config.font_preset);

        let mon = self.app.active_monitor();
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        let scale = if dpi > 0 {
            (dpi as f32 / 96.0).clamp(1.0, 3.5)
        } else {
            self.app.dpi_scale
        };
        if (scale - self.app.dpi_scale).abs() > 0.01 {
            self.app.dpi_scale = scale;
            self.gpu
                .resize_if_needed(CANVAS_LOGICAL_W, CANVAS_LOGICAL_H, scale);
        }

        let win_w = (CANVAS_LOGICAL_W * scale).ceil() as i32;
        let win_h = (CANVAS_LOGICAL_H * scale).ceil() as i32;
        let mon_w = mon.rect.right - mon.rect.left;
        let is_island = self.app.config.shape_mode.is_floating();
        let x = if is_island {
            if let Some(xf) = self.app.config.island_custom_x_frac {
                mon.rect.left + ((mon_w - win_w) as f32 * xf.clamp(0.05, 0.95)).round() as i32
            } else {
                mon.rect.left + (mon_w - win_w) / 2
            }
        } else {
            mon.rect.left + (mon_w - win_w) / 2
        };
        let top_dip = if is_island {
            self.app
                .config
                .island_custom_y_px
                .unwrap_or_else(|| self.app.config.top_offset_px.clamp(0.0, 24.0))
        } else if self.app.config.shape_mode == NotchShapeMode::FlushTopBar {
            0.0
        } else {
            self.app.config.top_offset_px.clamp(0.0, 24.0)
        };
        let y = mon.rect.top + (top_dip * scale).round() as i32;

        if self.last_window_pos != (x, y, win_w, win_h) {
            self.last_window_pos = (x, y, win_w, win_h);
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    win_w,
                    win_h,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        }

        if self.app.monitor_just_switched {
            self.app.monitor_just_switched = false;
            self.sync_fullscreen_visibility();
        }

        // Compute tight Notch screen bounds for outside-click hook without applying GDI SetWindowRgn
        // (preserving full Direct2D anti-aliased edges and soft shadows; click-through is handled
        // via pixel-exact WS_EX_TRANSPARENT toggling).
        let vis = self.app.visibility_t.value;
        let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };

        let mut notch_bounds_px = (0i32, 0i32, 0i32, 0i32);

        if !self.app.fullscreen_hidden {
            if self.app.lifecycle == NotchLifecycle::Hidden && vis < 0.015 {
                if self.app.config.top_edge_hint || lbtn_down || self.app.drag_hover {
                    let cx = CANVAS_LOGICAL_W * 0.5;
                    let half_trig = self.app.config.hidden_trigger_width_px.clamp(36.0, 180.0) * 0.5;
                    let trig_h = self.app.config.hidden_trigger_height_px.clamp(3.0, 10.0);
                    let l_px = ((cx - half_trig) * scale).floor().max(0.0) as i32;
                    let r_px = ((cx + half_trig) * scale).ceil().min(win_w as f32) as i32;
                    let h_px = (trig_h * scale).ceil().clamp(2.0, 14.0) as i32;
                    notch_bounds_px = (l_px, 0, r_px, h_px);
                }
            } else {
                let center_x = CANVAS_LOGICAL_W * 0.5;
                let sc = self.app.effective_scale();
                let pw = self.app.pill_w.value.max(16.0);
                let ph = self.app.pill_h.value.max(2.0);
                let ds = self.app.droplet_stretch.value.clamp(0.0, 1.0);
                let is_eyes_isolated = self.app.lifecycle == NotchLifecycle::EyesPeek
                    || (self.app.lifecycle == NotchLifecycle::Hidden && self.app.eyes_peek_isolated);
                let top_dip = if is_eyes_isolated {
                    0.0
                } else {
                    self.app.config.shape_mode.top_gap_dip() * sc * vis.clamp(0.0, 1.0)
                };
                let bulge_x = if is_eyes_isolated || ds > 0.35 {
                    0.0
                } else {
                    self.app.edge_bulge_x.value.abs().min(18.0)
                };
                let bulge_y = if is_eyes_isolated || ds > 0.35 {
                    0.0
                } else {
                    self.app.edge_bulge_y.value.max(0.0).min(18.0)
                };
                let pour_drop_boost = if vis < 0.98 && self.app.lifecycle != NotchLifecycle::Expanded {
                    1.28
                } else {
                    1.0
                };
                let eff_h = ph * self.app.droplet_y_scale.value.max(1.0) * pour_drop_boost + bulge_y;
                let l_px = ((center_x - pw * 0.5 - bulge_x - 2.0) * scale).floor().max(0.0) as i32;
                let t_px = ((top_dip - 1.0) * scale).floor().max(0.0) as i32;
                let r_px = ((center_x + pw * 0.5 + bulge_x + 2.0) * scale).ceil().min(win_w as f32) as i32;
                let b_px = ((top_dip + eff_h + 2.0) * scale).ceil().clamp(2.0, (win_h as f32).max(2.0)) as i32;
                notch_bounds_px = (l_px, t_px, r_px, b_px);
            }
        }

        if !self.app.fullscreen_hidden
            && self.app.widget_tray_t.value > 0.05
        {
            if let Some((tl, tt, tr, tb)) = self.app.widget_tray_bounds_dip {
                let tl_px = (tl * scale).floor().max(0.0) as i32;
                let tt_px = (tt * scale).floor().max(0.0) as i32;
                let tr_px = (tr * scale).ceil().min(win_w as f32) as i32;
                let tb_px = (tb * scale).ceil().min(win_h as f32) as i32;
                if notch_bounds_px.2 > notch_bounds_px.0 {
                    notch_bounds_px.0 = notch_bounds_px.0.min(tl_px);
                    notch_bounds_px.1 = notch_bounds_px.1.min(tt_px);
                    notch_bounds_px.2 = notch_bounds_px.2.max(tr_px);
                    notch_bounds_px.3 = notch_bounds_px.3.max(tb_px);
                } else {
                    notch_bounds_px = (tl_px, tt_px, tr_px, tb_px);
                }
            }
        }

        let body_dock_rect = if !self.app.fullscreen_hidden
            && self.app.lifecycle == NotchLifecycle::Expanded
            && notch_bounds_px.2 > notch_bounds_px.0
        {
            Some((
                x + notch_bounds_px.0,
                y + notch_bounds_px.1,
                x + notch_bounds_px.2,
                y + notch_bounds_px.3,
            ))
        } else {
            None
        };
        crate::win32::floating_widget::update_notch_dock_target(
            crate::win32::floating_widget::NotchDockTargetInfo {
                notch_expanded: !self.app.fullscreen_hidden
                    && self.app.lifecycle == NotchLifecycle::Expanded,
                dock_on_notch_body: self.app.config.dock_on_notch_body,
                notch_body_screen_rect: body_dock_rect,
            },
        );

        update_notch_screen_bounds(
            self.hwnd,
            x + notch_bounds_px.0,
            y + notch_bounds_px.1,
            x + notch_bounds_px.2,
            y + notch_bounds_px.3,
        );
        let should_hook = self.app.lifecycle == NotchLifecycle::Expanded
            && !self.app.pinned
            && !snip::is_snip_active();
        if self.last_hook_enabled != Some(should_hook) {
            self.last_hook_enabled = Some(should_hook);
            set_outside_click_hook_enabled(self.hwnd, should_hook);
        }
    }

    pub fn sync_fullscreen_visibility(&mut self) {
        let mon = self.app.active_monitor().rect;
        let decision = evaluate_monitor_fullscreen(
            self.hwnd,
            mon,
            self.app.config.gaming_mode_enabled,
            self.app.config.hide_in_fullscreen,
        );
        let hidden_by_app = !self.app.config.hidden_apps.is_empty()
            && crate::win32::fullscreen::read_foreground_process_exe(self.hwnd)
                .is_some_and(|exe| crate::win32::fullscreen::is_app_hidden(&exe, &self.app.config.hidden_apps));
        // Gaming Mode and Per-App Auto-Hide hide Notch, top-edge hint, detached toasts,
        // and Side Dynamic Islands unconditionally while that app is focused.
        let blocked_by_user_state = !decision.is_game_fullscreen
            && !hidden_by_app
            && (self.app.pinned
                || self.app.lifecycle == NotchLifecycle::Expanded
                || self.typing_active);
        let should_hide = (decision.hide_for_fullscreen || hidden_by_app) && !blocked_by_user_state;
        self.app.gaming_mode_active = decision.is_game_fullscreen && should_hide;

        if should_hide != self.app.fullscreen_hidden {
            self.app.fullscreen_hidden = should_hide;
            logger::event(&format!(
                "Fullscreen visibility change: fullscreen_hidden={should_hide}, gaming_mode={}, hidden_by_app={hidden_by_app}",
                self.app.gaming_mode_active
            ));
            unsafe {
                if should_hide {
                    if (decision.is_game_fullscreen || hidden_by_app)
                        && self.app.lifecycle == NotchLifecycle::Expanded
                    {
                        self.app.collapse_to_pill();
                        self.focus_for_typing_opt(false, false);
                    }
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                } else {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                    let z_flags = if crate::win32::fullscreen::is_taskbar_auto_hide_active()
                        || crate::win32::fullscreen::is_foreground_shell_tray_or_popup()
                    {
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER
                    } else {
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE
                    };
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        z_flags,
                    );
                    self.app.recompute_targets();
                    self.sync_window_geometry();
                    self.app.dirty = true;
                }
            }
        }
    }

    pub fn handle_action(&mut self, action: UiAction) {
        let wants_focus = self.app.execute_action(self.hwnd, action);
        if wants_focus {
            self.focus_for_typing(true);
        } else if self.app.focused_field == FocusedField::None {
            self.focus_for_typing(false);
        }
        self.sync_window_geometry();
        self.push_telemetry_demand();
        crate::win32::floating_widget::sync_floating_widgets(self.hwnd, &self.app);
    }

    pub fn sync_click_through_logical(&mut self, lx: f32, ly: f32) {
        let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        let active_drag = self.app.dragging_volume
            || self.app.dragging_seek
            || self.app.dragging_preview_seek
            || self.app.dragging_preview_vol
            || self.app.dragging_focus_vol
            || self.app.dragging_scrollbar.is_some()
            || self.app.widget_drag.as_ref().is_some_and(|d| d.dragging)
            || self.app.tray_drag.as_ref().is_some_and(|d| d.dragging)
            || self.app.widget_resize.is_some()
            || self.dragging_focus_mix_sound.is_some()
            || self.dragging_app_vol_pid.is_some()
            || self.app.ai_selecting
            || self.island_dragging.is_some()
            || self.app.notch_resizing
            || self.app.drag_hover
            || self.app.ai_editor.dragging;
        let want_click_through = should_be_click_through(&self.app, lx, ly, lbtn_down, active_drag);
        if want_click_through != self.click_through_active {
            unsafe {
                let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
                let next = if want_click_through {
                    ex | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0
                } else {
                    (ex | WS_EX_LAYERED.0) & !WS_EX_TRANSPARENT.0
                };
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next as isize);
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            self.click_through_active = want_click_through;
        }
    }

    pub fn sync_click_through(&mut self, pt: POINT) {
        let mut client_pt = pt;
        let _ = unsafe { ScreenToClient(self.hwnd, &mut client_pt) };
        let scale = self.app.dpi_scale.max(1.0);
        let lx = client_pt.x as f32 / scale;
        let ly = client_pt.y as f32 / scale;
        self.sync_click_through_logical(lx, ly);
    }

    pub fn sample_cursor_for_edge_pull(&mut self) {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt).is_ok() } {
            self.sync_click_through(pt);
            let mut client_pt = pt;
            let _ = unsafe { ScreenToClient(self.hwnd, &mut client_pt) };
            let scale = self.app.dpi_scale.max(1.0);
            let lx = client_pt.x as f32 / scale;
            let ly = client_pt.y as f32 / scale;
            self.app.update_side_islands_cursor(lx, ly);
            if matches!(
                self.app.lifecycle,
                NotchLifecycle::Hidden | NotchLifecycle::EyesPeek
            ) {
                return;
            }
            if self.app.notch_resizing {
                self.app.hover_edge_pull_x.set_target(0.0);
                self.app.hover_edge_pull_y.set_target(0.0);
                self.app.edge_bulge_x.set_target(0.0);
                self.app.edge_bulge_y.set_target(0.0);
                return;
            }
            self.app.update_localized_edge_pull(lx, ly);
        }
    }

    pub fn poll_cursor_and_smart_huds(&mut self, now: u64) {
        self.poll_tick_count += 1;
        if self.poll_tick_count % 6 == 0 {
            self.sync_fullscreen_visibility();
        }
        if self.app.config.mascot_eyes_enabled
            && self.app.config.mascot_context_aware_enabled
            && self.poll_tick_count % 5 == 0
        {
            self.app.pc_idle_ms = query_system_idle_ms();
        }

        // 1. Check physical cursor position vs top-center trigger edge / visible notch bounds
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt).is_ok() } {
            self.sync_click_through(pt);
            // Optional Follow Active Monitor (sustained 220ms hover hysteresis -> droplet transition)
            if self.app.config.follow_active_monitor
                && self.app.monitors.len() > 1
                && matches!(self.app.monitor_switch_phase, MonitorSwitchPhase::Idle)
                && !self.app.pinned
                && !self.typing_active
                && !self.app.voice_visual.active
                && !self.app.drag_hover
            {
                let cursor_mon = self.app.monitors.iter().position(|m| {
                    pt.x >= m.rect.left
                        && pt.x < m.rect.right
                        && pt.y >= m.rect.top
                        && pt.y < m.rect.bottom
                });
                if let Some(cm) = cursor_mon {
                    let excluded = crate::win32::fullscreen::is_monitor_excluded(
                        &self.app.monitors[cm],
                        cm,
                        &self.app.config.excluded_monitors,
                    );
                    if !excluded && cm != self.app.config.monitor_index {
                        match self.app.monitor_candidate {
                            Some((prev_m, since)) if prev_m == cm => {
                                if now.saturating_sub(since) >= 220 {
                                    self.app.monitor_candidate = None;
                                    self.app.begin_monitor_switch(cm);
                                    self.sync_window_geometry();
                                }
                            }
                            _ => {
                                self.app.monitor_candidate = Some((cm, now));
                            }
                        }
                    } else {
                        self.app.monitor_candidate = None;
                    }
                }
            }

            let scale = self.app.dpi_scale;

            if !self.app.fullscreen_hidden
                && matches!(self.app.monitor_switch_phase, MonitorSwitchPhase::Idle)
            {
                let dpi = self.app.dpi_scale.max(1.0);
                let any_btn_down = is_any_mouse_button_down();
                if self.app.lifecycle == NotchLifecycle::Hidden && any_btn_down != self.prev_lbtn_for_drop_wake {
                    self.prev_lbtn_for_drop_wake = any_btn_down;
                    self.sync_window_geometry();
                }

                // Floating Mouse-Jiggle File Basket detection while dragging a genuine file / OLE payload
                let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                let in_win_bounds = pt.x >= self.last_window_pos.0
                    && pt.x <= self.last_window_pos.0 + self.last_window_pos.2
                    && pt.y >= self.last_window_pos.1
                    && pt.y <= self.last_window_pos.1 + self.last_window_pos.3
                    && self.app.mouse_inside_notch;
                let genuine_file_drag = is_genuine_file_drag_active(self.app.drag_hover);
                if lbtn_down
                    && genuine_file_drag
                    && !in_win_bounds
                    && self.island_dragging.is_none()
                    && self.app.pressed_control_id.is_none()
                {
                    self.jiggle_samples.push((pt.x, pt.y, now));
                    self.jiggle_samples.retain(|&(_, _, t)| now.saturating_sub(t) <= 440);
                    if self.jiggle_samples.len() >= 6
                        && !basket_window::is_basket_open()
                        && now.saturating_sub(self.jiggle_last_pop_ms) > 1000
                    {
                        let mut dir = 0i32;
                        let mut reversals = 0u32;
                        let mut min_y = i32::MAX;
                        let mut max_y = i32::MIN;
                        let mut total_dx = 0i32;
                        let mut last_x = self.jiggle_samples[0].0;
                        for &(sx, sy, _) in &self.jiggle_samples {
                            min_y = min_y.min(sy);
                            max_y = max_y.max(sy);
                            let dx = sx - last_x;
                            if dx.abs() >= 14 {
                                total_dx += dx.abs();
                                let sgn = dx.signum();
                                if dir != 0 && sgn != dir {
                                    reversals += 1;
                                }
                                dir = sgn;
                                last_x = sx;
                            }
                        }
                        if reversals >= 3 && total_dx >= 110 && (max_y - min_y) <= 100 {
                            self.jiggle_last_pop_ms = now;
                            self.jiggle_samples.clear();
                            let p_name = self
                                .app
                                .config
                                .phone_drop
                                .paired_device
                                .as_ref()
                                .map(|d| crate::widgets::phone_drop::friendly_phone_display_name(&d.phone_name));
                            basket_window::show_basket_near_cursor(
                                self.hwnd,
                                p_name.as_deref(),
                                pt.x,
                                pt.y,
                            );
                        }
                    }
                } else if !self.jiggle_samples.is_empty() {
                    self.jiggle_samples.clear();
                }

                let file_drag_margin = if genuine_file_drag || self.app.drag_hover {
                    self.app.config.drag_detect_margin_px.clamp(16, 96) as f32
                } else {
                    0.0
                };
                let half_trig_w = ((self.app.config.hidden_trigger_width_px.clamp(36.0, 180.0) * 0.5
                    + file_drag_margin)
                    * dpi)
                    .round() as i32;
                let trig_h = ((self.app.config.hidden_trigger_height_px.clamp(3.0, 10.0)
                    .max(if file_drag_margin > 0.0 { file_drag_margin * 0.6 } else { 0.0 }))
                    * dpi)
                    .ceil() as i32;
                let trig_cx = compute_hidden_trigger_center_x(self.last_window_pos.0, dpi);
                let top_y = self.last_window_pos.1;
                let in_top_trigger = pt.x >= trig_cx - half_trig_w
                    && pt.x <= trig_cx + half_trig_w
                    && pt.y >= top_y
                    && pt.y <= top_y + trig_h;

                // Instantaneous physical cursor speed (screen px/ms) to ignore rapid pass-through sweeps
                let speed_px_per_ms = if let Some((px0, py0, t0)) = self.last_cursor_sample {
                    let dt = now.saturating_sub(t0).max(1) as f32;
                    let dist = (((pt.x - px0) as f32).hypot((pt.y - py0) as f32)) / scale.max(1.0);
                    dist / dt
                } else {
                    0.0
                };
                self.last_cursor_sample = Some((pt.x, pt.y, now));
                let fast_sweep = speed_px_per_ms > 0.85;

                let win_x = self.last_window_pos.0;
                let win_y = self.last_window_pos.1;
                let side_lx = (pt.x - win_x) as f32 / dpi;
                let side_ly = (pt.y - win_y) as f32 / dpi;
                self.app.update_side_islands_cursor(side_lx, side_ly);

                if self.app.lifecycle == NotchLifecycle::Hidden {
                    let bypass_held = is_hover_bypass_held(self.app.config.hover_bypass_modifier);
                    if (any_btn_down && !self.app.drag_hover) || bypass_held {
                        // Never open while dragging tabs/windows, holding mouse buttons, or holding hover-bypass modifier
                        self.hover_trigger_since = None;
                    } else if in_top_trigger && !fast_sweep {
                        let delay_ms = self.app.config.hover_open_delay_ms.min(800) as u64;
                        let ready = if delay_ms == 0 {
                            true
                        } else {
                            let since = *self.hover_trigger_since.get_or_insert(now);
                            now.saturating_sub(since) >= delay_ms
                        };
                        if ready {
                            self.hover_trigger_since = None;
                            let win_x = self.last_window_pos.0;
                            let win_y = self.last_window_pos.1;
                            self.app.cursor_pos = (
                                (pt.x - win_x) as f32 / scale,
                                (pt.y - win_y) as f32 / scale,
                            );
                            self.app.mouse_inside_notch = true;
                            self.app.hovered = true;
                            self.app.wake_collapsed();
                            self.sync_window_geometry();
                        }
                    } else {
                        self.hover_trigger_since = None;
                    }
                } else {
                    self.hover_trigger_since = None;
                    let win_x = self.last_window_pos.0;
                    let win_y = self.last_window_pos.1;
                    let lx = (pt.x - win_x) as f32 / dpi;
                    let ly = (pt.y - win_y) as f32 / dpi;
                    let pad = if self.app.lifecycle == NotchLifecycle::Expanded { 5.0 } else { 4.0 };
                    let inside = self.app.is_cursor_inside_any_island(lx, ly, pad);
                    if inside {
                        self.app.mouse_left_expanded_at = None;
                    }

                    if self.app.notch_resizing {
                        self.app.hover_edge_pull_x.set_target(0.0);
                        self.app.hover_edge_pull_y.set_target(0.0);
                        self.app.edge_bulge_x.set_target(0.0);
                        self.app.edge_bulge_y.set_target(0.0);
                    } else {
                        self.app.update_localized_edge_pull(lx, ly);
                        if self.app.edge_approach_active || self.app.edge_pull_engaged || !self.app.edge_bulge_x.is_settled() || !self.app.edge_bulge_y.is_settled() {
                            self.app.dirty = true;
                        }

                        if inside != self.app.mouse_inside_notch {
                            self.app.mouse_inside_notch = inside;
                            self.app.hovered = inside;
                            if inside {
                                self.app.cursor_pos = (lx, ly);
                                if self.app.lifecycle == NotchLifecycle::EyesPeek && (!any_btn_down || self.app.drag_hover) {
                                    self.app.wake_collapsed();
                                    self.sync_window_geometry();
                                }
                            }
                            self.app.recompute_targets();
                            self.app.dirty = true;
                        }
                    }
                }
            }
        }

        // 2. Lightweight UI-thread checks (Caps Lock, Keyboard Layout) + background worker demand
        let mascot_eyes_visible = !self.app.fullscreen_hidden
            && self.app.config.mascot_eyes_enabled
            && (self.app.lifecycle == NotchLifecycle::EyesPeek
                || (self.app.lifecycle == NotchLifecycle::Collapsed
                    && !self.app.media.has_session
                    && !self.app.rec_state.active
                    && !self.app.drag_hover
                    && !self.app.is_hud_active(now)
                    && !self.app.has_prayer_reminder(now)
                    && !self.app.has_active_notification(now)));
        if mascot_eyes_visible
            && (now >= self.app.mascot_eyes.next_blink_ms
                || (self.app.mascot_eyes.active_expr != crate::config::MascotExpression::SoftBlink
                    && now >= self.app.mascot_eyes.expression_timer_ms))
        {
            self.app.dirty = true;
        }
        if self.app.config.meeting_auto_dnd_enabled && self.app.privacy.mic_active && self.poll_tick_count % 12 == 0 {
            let fg_title_for_meeting = unsafe {
                let fg = GetForegroundWindow();
                if !fg.0.is_null() {
                    let mut buf = [0u16; 128];
                    let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(fg, &mut buf);
                    if len > 0 {
                        String::from_utf16_lossy(&buf[..len as usize])
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                }
            };
            let next_meeting = crate::widgets::hud_monitors::detect_active_meeting(
                &self.app.privacy,
                &fg_title_for_meeting,
            );
            if next_meeting != self.app.meeting_active {
                self.app.meeting_active = next_meeting;
            }
        }
        if self.app.config.caps_lock_notice_enabled && self.app.config.hud.caps_lock {
            if let Some(caps) = self.hud_monitors.poll_caps_changed() {
                self.app.caps_lock_on = caps;
                logger::event(&format!("Caps Lock state changed: on={caps}"));
                self.app.show_hud(HudKind::CapsLock, 1800);
                self.sync_window_geometry();
            }
        }
        if self.poll_tick_count % 80 == 0
            && self.app.config.oled_pixel_shift_enabled
            && !self.app.display_off
        {
            let idle_for_shift = self.app.lifecycle == NotchLifecycle::Collapsed
                && self.app.visibility_t.is_settled()
                && self.app.expand_t.is_settled()
                && !self.app.any_island_hovered();
            let next_shift = crate::app::compute_pixel_shift_offset(now, true, idle_for_shift);
            if (next_shift.0 - self.app.pixel_shift_offset.0).abs() > 0.05
                || (next_shift.1 - self.app.pixel_shift_offset.1).abs() > 0.05
            {
                self.app.pixel_shift_offset = next_shift;
                self.app.dirty = true;
            }
        }
        if self.app.config.hud.keyboard_layout {
            if let Some(kbd) = self.hud_monitors.poll_keyboard_layout_changed() {
                let changed_from = self.app.kbd_short.clone();
                self.app.kbd_prev_short = changed_from.clone();
                self.app.kbd_short = kbd.short.clone();
                self.app.kbd_full = kbd.full.clone();
                if !self.app.is_ultra_battery_saver()
                    && self.app.config.motion_preset != crate::config::MotionPreset::ReducedMotion
                {
                    self.app.kbd_flip_t.snap(0.0);
                    self.app.kbd_flip_t.set_target(1.0);
                } else {
                    self.app.kbd_flip_t.snap(1.0);
                }
                // Enforce strict mutual exclusion with Recording/Pill motion-blur trails
                self.app.pill_trans_active = false;
                self.app.pill_trans_t.snap(1.0);
                logger::event(&format!(
                    "Keyboard layout changed (manual hotkey): {} -> {} ({})",
                    changed_from, kbd.short, kbd.full
                ));
                self.app.show_hud(HudKind::KeyboardLayout, 2000);
                self.sync_window_geometry();
            }
        }
        if self.poll_tick_count % 6 == 0 {
            let fg = unsafe { GetForegroundWindow() };
            if !fg.0.is_null() && fg != self.hwnd {
                self.app.prev_foreground_hwnd = fg.0 as usize;
            }
        }

        // 3. Evaluate 3-state Auto-Collapse and Auto-Hide timers
        if self.app.evaluate_auto_hide(now) {
            self.sync_window_geometry();
        }

        // 4. Hold-to-Talk Global Dictation release detection
        if self.app.dictation_active && self.app.config.dictation_hold_mode {
            let vk = self.app.config.dictation_hotkey.vk as i32;
            let vk_down = vk != 0 && unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
            if !vk_down {
                self.app.finish_dictation(self.hwnd);
                self.sync_window_geometry();
            }
        }

        // 4b. Reliable Clipboard Sequence Number fallback poll (catches missed WM_CLIPBOARDUPDATE
        // or delayed locks from Win+Shift+S / Snipping Tool / browsers)
        if self.poll_tick_count % 8 == 0 && Self::should_listen_clipboard(&self.app.config) {
            let seq = crate::util::clipboard::get_clipboard_sequence_number();
            if seq != 0 && seq != self.app.clipboard_history.last_captured_seq {
                self.process_clipboard_change(true);
            }
        }

        // 5. Sync background telemetry demand + adaptive interaction polling interval
        self.push_telemetry_demand();
        self.sync_interact_timer();
    }

    pub fn process_clipboard_change(&mut self, from_poll: bool) {
        let now = get_tick_ms();
        let skip_phone_sync = std::mem::take(&mut self.app.suppress_next_auto_sync_to_phone);
        let skip_otp_internal = self.app.clipboard_history.suppress_next_update;
        let captured = if self.app.config.clipboard_history_enabled {
            self.app
                .clipboard_history
                .capture_current(self.hwnd, self.app.config.clipboard_ignore_passwords)
        } else {
            false
        };
        if captured {
            if from_poll {
                logger::event("[clipboard] captured update via sequence-number fallback poll");
            }
            self.app.sync_remote_pc_status();
            if let Some(newest) = self
                .app
                .clipboard_history
                .items
                .iter()
                .find(|e| !e.pinned)
            {
                let (kind, preview, has_image) = match &newest.payload {
                    crate::widgets::clipboard_history::ClipboardPayload::Text(_) => {
                        ("text", newest.preview.as_str(), false)
                    }
                    crate::widgets::clipboard_history::ClipboardPayload::Image(_) => {
                        ("image", newest.preview.as_str(), true)
                    }
                };
                crate::widgets::phone_drop::broadcast_ws_event(
                    "clipboard_updated",
                    serde_json::json!({
                        "id": newest.id,
                        "kind": kind,
                        "preview": preview,
                        "has_image": has_image,
                    }),
                );
            }
            if !skip_phone_sync && self.app.config.phone_drop.auto_sync_clipboard_to_phone {
                if let Some(dev) = self.app.config.phone_drop.paired_device.clone() {
                    if let Some(newest) = self
                        .app
                        .clipboard_history
                        .items
                        .iter()
                        .find(|e| !e.pinned)
                        .cloned()
                    {
                        let tok = self.app.config.phone_drop.pair_token.clone();
                        match newest.payload {
                            crate::widgets::clipboard_history::ClipboardPayload::Text(t) => {
                                if self.app.is_suppressed_remote_clip_text(&t, now) {
                                    logger::info(
                                        "[continuity] suppressed echo/binary text clipboard sync",
                                    );
                                } else {
                                    spawn_send_clipboard_text_to_phone(
                                        self.hwnd,
                                        dev,
                                        tok,
                                        t,
                                        self.app.phone_continuity_mailbox.clone(),
                                        true,
                                    );
                                }
                            }
                            crate::widgets::clipboard_history::ClipboardPayload::Image(img) => {
                                let send_img = crate::util::clipboard::downscale_image_if_needed(
                                    img,
                                    3_500_000,
                                    1920,
                                );
                                if self
                                    .app
                                    .is_suppressed_remote_clip_image(&send_img.bytes, now)
                                {
                                    logger::info(
                                        "[continuity] suppressed echo image clipboard sync",
                                    );
                                } else {
                                    spawn_send_clipboard_image_to_phone(
                                        self.hwnd,
                                        dev,
                                        tok,
                                        send_img.label,
                                        send_img.bytes,
                                        self.app.phone_continuity_mailbox.clone(),
                                        true,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            if self.app.lifecycle == NotchLifecycle::Expanded
                && self.app.active_page == CarouselPage::Shelf
            {
                self.app.dirty = true;
            }
        }
        if !skip_otp_internal
            && self.app.config.otp_detector_enabled
            && !(self.app.config.clipboard_ignore_passwords
                && crate::widgets::clipboard_history::should_ignore_sensitive_clipboard(self.hwnd))
        {
            let latest_txt = if captured {
                self.app.clipboard_history.items.iter().find(|e| !e.pinned).and_then(|e| {
                    match &e.payload {
                        crate::widgets::clipboard_history::ClipboardPayload::Text(t) => {
                            Some(t.clone())
                        }
                        _ => None,
                    }
                })
            } else if !from_poll {
                crate::util::clipboard::read_text(self.hwnd)
            } else {
                None
            };
            if let Some(txt) = latest_txt {
                if let Some(code) = crate::widgets::clipboard_history::extract_otp_code(&txt) {
                    self.app.otp_pending_code = Some(code);
                    self.app.otp_detected_at_ms = now;
                    self.app.otp_copied_flash_until_ms = 0;
                    self.app.show_hud(HudKind::OtpDetected, 15_000);
                    self.sync_window_geometry();
                }
            }
        }
    }

    #[must_use]
    pub fn should_listen_clipboard(cfg: &crate::config::AppConfig) -> bool {
        cfg.clipboard_history_enabled
            || cfg.otp_detector_enabled
            || cfg.phone_drop.auto_sync_clipboard_to_phone
    }

    pub fn sync_clipboard_listener(&mut self) {
        let want = Self::should_listen_clipboard(&self.app.config);
        if want == self.clipboard_listener_active {
            return;
        }
        if want {
            let ok = unsafe { AddClipboardFormatListener(self.hwnd).is_ok() };
            self.clipboard_listener_active = ok;
        } else {
            unsafe {
                let _ = RemoveClipboardFormatListener(self.hwnd);
            }
            self.clipboard_listener_active = false;
        }
    }

    pub fn sync_interact_timer(&mut self) {
        let settled_hidden = self.app.lifecycle == NotchLifecycle::Hidden
            && self.app.visibility_t.is_settled()
            && !self.app.hovered
            && !self.app.drag_hover
            && !self.app.dictation_active
            && !self.app.edge_approach_active
            && !self.app.edge_pull_engaged;
        let power_mode = self.app.effective_power_mode();
        let target_ms = if self.app.display_off {
            250
        } else if settled_hidden {
            match power_mode {
                crate::config::NotchPowerMode::UltraBatterySaver => 140,
                crate::config::NotchPowerMode::Light => 100,
                crate::config::NotchPowerMode::Normal => 60,
            }
        } else if power_mode == crate::config::NotchPowerMode::UltraBatterySaver {
            45
        } else {
            25
        };
        if target_ms != self.interact_poll_ms {
            self.interact_poll_ms = target_ms;
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_INTERACT_POLL, target_ms, None);
            }
        }
    }

    pub fn push_telemetry_demand(&self) {
        let power_tier = match self.app.effective_power_mode() {
            crate::config::NotchPowerMode::Normal => 0,
            crate::config::NotchPowerMode::Light => 1,
            crate::config::NotchPowerMode::UltraBatterySaver => 2,
        };
        if self.app.display_off {
            self.telemetry_worker.update_demand(TelemetryDemand {
                power_tier,
                display_off: true,
                ..Default::default()
            });
            return;
        }
        let widgets_open = self.app.lifecycle == NotchLifecycle::Expanded
            && self.app.active_page == CarouselPage::Widgets;
        let has_detached = |id: crate::config::WidgetId| {
            self.app
                .config
                .widgets
                .iter()
                .any(|w| w.id == id && w.enabled && w.detached)
        };
        let float_vitals = has_detached(crate::config::WidgetId::SystemVitals);
        let float_bt = has_detached(crate::config::WidgetId::ConnectedDevicesBattery);
        let float_power = has_detached(crate::config::WidgetId::PowerPerformance);
        let float_dev = has_detached(crate::config::WidgetId::CodingAgentsDevStatus);
        let header_stats_active = self.app.config.show_header_system_stats
            && (self.app.config.show_system_monitor || self.app.config.show_telemetry_pill);
        let stats_active = float_vitals
            || ((header_stats_active || widgets_open)
                && self.app.lifecycle != NotchLifecycle::Hidden
                && self.app.lifecycle != NotchLifecycle::EyesPeek
                && !self.app.fullscreen_hidden);
        let vitals_slot = self.app.config.widget_slot(crate::config::WidgetId::SystemVitals);
        let vitals_large_span = matches!(
            vitals_slot.effective_span(),
            crate::config::WidgetSpan::Large2x2
                | crate::config::WidgetSpan::WideTall3x2
                | crate::config::WidgetSpan::Wide2x3
                | crate::config::WidgetSpan::FullGrid3x3
        );
        let vitals_active = float_vitals || (!self.app.fullscreen_hidden && widgets_open);
        let vitals_top_procs_active = vitals_large_span
            && vitals_slot.enabled
            && (float_vitals || (!self.app.fullscreen_hidden && widgets_open));
        let widgets_bt_active = float_bt
            || (widgets_open
                && self
                    .app
                    .config
                    .widget_slot(crate::config::WidgetId::ConnectedDevicesBattery)
                    .enabled);
        let widgets_power_active = float_power
            || (widgets_open
                && self
                    .app
                    .config
                    .widget_slot(crate::config::WidgetId::PowerPerformance)
                    .enabled);
        let widgets_dev_active = float_dev
            || (widgets_open
                && self
                    .app
                    .config
                    .widget_slot(crate::config::WidgetId::CodingAgentsDevStatus)
                    .enabled);
        self.telemetry_worker.update_demand(TelemetryDemand {
            privacy_enabled: self.app.config.privacy_indicators_enabled
                || self.app.config.meeting_auto_dnd_enabled,
            vitals_active,
            vitals_top_procs_active,
            vitals_proc_sort: self.app.vitals_proc_sort,
            stats_active,
            stats_net_enabled: self.app.config.show_network_in_monitor
                || self.app.config.show_telemetry_pill,
            proc_mon_enabled: self.app.config.process_monitor_enabled,
            widgets_bt_active,
            bt_low_alert_enabled: self.app.config.bt_low_battery_alert_enabled,
            widgets_power_active,
            bat_details_active: self.app.battery.has_battery
                && (widgets_power_active || self.app.config.battery_low_20_alert_enabled),
            widgets_dev_active,
            brightness_enabled: self.app.config.hud.brightness,
            spike_alert_enabled: self.app.config.resource_spike_alert_enabled,
            power_tier,
            display_off: false,
        });
    }
}

/// Computes horizontal center X (physical screen px) for the hidden Notch trigger strip,
/// locked strictly to the centered main Notch X regardless of detached side islands.
#[inline]
pub(crate) fn compute_hidden_trigger_center_x(win_x: i32, dpi: f32) -> i32 {
    win_x + (CANVAS_LOGICAL_W * 0.5 * dpi.max(1.0)).round() as i32
}

/// Pure gating predicate for the Floating File Basket: suppresses window move/size
/// (`GUI_INMOVESIZE`) and plain non-file mouse drags, allowing only genuine OLE/file drags.
#[inline]
pub(crate) fn should_allow_basket_jiggle(
    in_movesize: bool,
    drag_hover: bool,
    has_shell_drag_window: bool,
) -> bool {
    !in_movesize && (drag_hover || has_shell_drag_window)
}

fn is_visible_drag_class(class_utf16: &[u16]) -> bool {
    unsafe {
        FindWindowW(PCWSTR(class_utf16.as_ptr()), PCWSTR::null())
            .is_ok_and(|h| !h.is_invalid() && IsWindowVisible(h).as_bool())
    }
}

pub(super) fn is_genuine_file_drag_active(drag_hover: bool) -> bool {
    let mut gti = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let in_movesize = unsafe {
        GetGUIThreadInfo(0, &mut gti).is_ok() && (gti.flags.0 & GUI_INMOVESIZE.0) != 0
    };
    if in_movesize {
        return false;
    }
    if drag_hover {
        return true;
    }
    const SYS_DRAG_IMAGE: &[u16] = &[
        b'S' as u16, b'y' as u16, b's' as u16, b'D' as u16, b'r' as u16, b'a' as u16,
        b'g' as u16, b'I' as u16, b'm' as u16, b'a' as u16, b'g' as u16, b'e' as u16, 0,
    ];
    const DRAG_CLASS: &[u16] = &[b'D' as u16, b'r' as u16, b'a' as u16, b'g' as u16, 0];
    let has_shell_drag = is_visible_drag_class(SYS_DRAG_IMAGE) || is_visible_drag_class(DRAG_CLASS);
    should_allow_basket_jiggle(in_movesize, drag_hover, has_shell_drag)
}

pub fn should_bypass_hover_open(
    mode: crate::config::HoverBypassModifier,
    alt_down: bool,
    shift_down: bool,
    ctrl_down: bool,
) -> bool {
    match mode {
        crate::config::HoverBypassModifier::Off => false,
        crate::config::HoverBypassModifier::Alt => alt_down,
        crate::config::HoverBypassModifier::Shift => shift_down,
        crate::config::HoverBypassModifier::Ctrl => ctrl_down,
    }
}

pub(super) fn is_hover_bypass_held(mode: crate::config::HoverBypassModifier) -> bool {
    if mode == crate::config::HoverBypassModifier::Off {
        return false;
    }
    unsafe {
        let alt_down = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
        let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
        let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        should_bypass_hover_open(mode, alt_down, shift_down, ctrl_down)
    }
}

#[cfg(test)]
mod basket_gate_tests {
    use super::should_allow_basket_jiggle;

    #[test]
    fn suppresses_window_titlebar_drag_and_non_file_drag() {
        assert!(!should_allow_basket_jiggle(true, false, false));
        assert!(!should_allow_basket_jiggle(true, true, true));
        assert!(!should_allow_basket_jiggle(false, false, false));
    }

    #[test]
    fn allows_genuine_ole_or_shell_file_drag() {
        assert!(should_allow_basket_jiggle(false, true, false));
        assert!(should_allow_basket_jiggle(false, false, true));
    }
}
