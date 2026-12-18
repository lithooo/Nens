use super::super::*;

impl AppState {
    fn apply_notes_op(
        &mut self,
        res: Result<crate::widgets::phone_drop::notes::NotesDocument, String>,
        ok_msg: Option<&str>,
    ) {
        match res {
            Ok(doc) => {
                self.notes_doc = doc;
                self.push_notes_to_phone();
                if let Some(msg) = ok_msg {
                    self.set_status(msg);
                }
            }
            Err(e) => self.set_status(format!("Notes error: {e}")),
        }
        self.dirty = true;
    }

    fn commit_notes_draft(&mut self) {
        if self.notes_edit_target == NotesEditTarget::None {
            return;
        }
        let draft = std::mem::take(&mut self.notif_reply_text);
        match self.notes_edit_target {
            NotesEditTarget::TodoAdd => {
                let trimmed = draft.trim();
                if !trimmed.is_empty() {
                    let res = crate::widgets::phone_drop::notes::add_local_note_item(trimmed);
                    self.apply_notes_op(res, Some("Task added"));
                }
            }
            NotesEditTarget::QuickNote => {
                let res = crate::widgets::phone_drop::notes::set_local_quick_note(&draft);
                self.apply_notes_op(res, Some("Quick note saved"));
            }
            NotesEditTarget::None => {}
        }
        self.notes_edit_target = NotesEditTarget::None;
        if self.focused_field == FocusedField::NotificationReply {
            self.focused_field = FocusedField::None;
        }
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
            self.last_phone_drop_paths = valid.clone();
            self.phone_send_anim_t.snap(0.0);
            self.phone_send_anim_t.set_target(1.0);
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

    pub fn active_shelf_items(&self) -> &[crate::widgets::shelf::ShelfEntry] {
        if self.shelf_mode == ShelfMode::Phone {
            &self.phone_received_items
        } else {
            &self.shelf.items
        }
    }

    pub fn refresh_phone_received_files(&mut self) {
        let dir = self.config.phone_drop.effective_receive_dir();
        let mut entries: Vec<(std::time::SystemTime, crate::widgets::shelf::ShelfEntry)> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                let Some(fname) = p.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if fname.starts_with('.') {
                    continue;
                }
                let low = fname.to_ascii_lowercase();
                if low.ends_with(".tmp") || low.ends_with(".part") || low.ends_with(".partial") {
                    continue;
                }
                let Ok(meta) = ent.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                entries.push((mtime, crate::widgets::shelf::ShelfEntry::from_path(p)));
            }
        }
        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        self.phone_received_items = entries.into_iter().map(|(_, e)| e).collect();
        self.phone_selected_paths.retain(|p| p.exists());
    }

    pub fn share_shelf_file_phone(&mut self, hwnd: windows::Win32::Foundation::HWND, idx: usize) {
        let item = match self.active_shelf_items().get(idx).cloned() {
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
                if let Some(item) = self.active_shelf_items().get(*idx).cloned() {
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
            LightboxTarget::Shelf(idx) => Some(if self.shelf_mode == ShelfMode::Phone {
                0x4000_0000_0000_0000u64 | (*idx as u64 + 1)
            } else {
                *idx as u64 + 1
            }),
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
        self.lightbox_has_animated_media = false;
        self.dragging_preview_seek = false;
        self.dragging_preview_vol = false;
        self.lightbox_target = None;
        self.lightbox_t.set_target(0.0);
        self.recompute_targets();
        self.dirty = true;
    }


    pub(super) fn exec_shelf_phone(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        action: UiAction,
        wants_focus: &mut bool,
    ) -> Result<(), UiAction> {
        match action {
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
                    *wants_focus = true;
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
                } else if self.notes_edit_target != NotesEditTarget::None {
                    self.commit_notes_draft();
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
            UiAction::SetShelfMode(mode) => {
                if self.shelf_mode != mode || self.shelf_notes_open {
                    self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                    if self.config.motion_preset != MotionPreset::ReducedMotion {
                        self.expanded_sub_trans_t.snap(0.0);
                        self.expanded_sub_trans_t.set_target(1.0);
                    }
                }
                self.shelf_notes_open = false;
                self.notes_edit_target = NotesEditTarget::None;
                if self.focused_field == FocusedField::NotificationReply
                    && self.active_notification.is_none()
                    && !self.phone_notif_reply_open
                    && self.inbox_reply_id.is_none()
                {
                    self.notif_reply_text.clear();
                    self.focused_field = FocusedField::None;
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
                if mode == ShelfMode::Phone {
                    self.refresh_phone_received_files();
                }
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::ShelfSelect(idx) => {
                self.selected_shelf_idx = Some(idx);
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::ShelfOpen(idx) => {
                self.selected_shelf_idx = Some(idx);
                if let Some(item) = self.active_shelf_items().get(idx) {
                    crate::widgets::shelf::shell_open(&item.path);
                }
            }
            UiAction::ShelfCopyPath(idx) => {
                if let Some(item) = self.active_shelf_items().get(idx) {
                    let s = item.path.to_string_lossy().into_owned();
                    let _ = clipboard::write_text(hwnd, &s);
                    self.set_status(format!("Copied path: {}", item.name));
                }
            }
            UiAction::ShelfReveal(idx) => {
                if let Some(item) = self.active_shelf_items().get(idx) {
                    crate::widgets::shelf::reveal_path_in_explorer(&item.path);
                }
            }
            UiAction::ShelfSendToAi(idx) => {
                if let Some(item) = self.active_shelf_items().get(idx).cloned() {
                    let nid = self.next_attach_id();
                    match load_universal_file(nid, &item.path) {
                        Ok(att) => {
                            let lbl = att.label.clone();
                            self.attach_universal(att);
                            self.expand_page(CarouselPage::Ai);
                            self.focused_field = FocusedField::AiPrompt;
                            *wants_focus = true;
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
                self.refresh_phone_received_files();
                if self.config.phone_drop.paired_device.is_some() {
                    self.request_phone_gallery_refresh(hwnd);
                }
                self.dirty = true;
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
                    *wants_focus = true;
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
                        let now = get_tick_ms();
                        if let Some(m) = self.notif_inbox.iter_mut().find(|n| {
                            n.source == StoredNotificationSource::Phone
                                && ((!b.sbn_key.is_empty() && n.sbn_key == b.sbn_key)
                                    || (!b.reply_key.is_empty() && n.reply_key == b.reply_key)
                                    || n.title.eq_ignore_ascii_case(&b.title))
                        }) {
                            m.replied = true;
                            m.is_read = true;
                            m.unread_count = 0;
                            m.messages.push(crate::widgets::phone_drop::NotifThreadMsg {
                                sender: "You".to_string(),
                                text: reply.clone(),
                                ts_ms: now,
                                is_self: true,
                            });
                            if m.messages.len() > 8 {
                                let start = m.messages.len() - 8;
                                m.messages = m.messages.split_off(start);
                            }
                        }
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
                if let Some(banner) = self.phone_notif_banner.take() {
                    if !banner.sbn_key.is_empty() {
                        if let Some(dev) = self.config.phone_drop.paired_device.clone() {
                            let tok = self.config.phone_drop.pair_token.clone();
                            if !tok.is_empty() {
                                crate::widgets::phone_drop::spawn_dismiss_phone_notification(
                                    dev,
                                    tok,
                                    banner.sbn_key,
                                );
                            }
                        }
                    }
                }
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
                if let Some(item) = self.active_shelf_items().get(idx) {
                    match launch_bluetooth_send(&item.path) {
                        Ok(()) => self.set_status(format!("Bluetooth wizard opened for {}", item.name)),
                        Err(e) => self.set_status(e),
                    }
                }
            }
            UiAction::ShelfWindowsShare(idx) => {
                if let Some(item) = self.active_shelf_items().get(idx) {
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
                if self.shelf_mode == ShelfMode::Phone {
                    if idx < self.phone_received_items.len() {
                        let removed = self.phone_received_items.remove(idx);
                        self.phone_selected_paths.retain(|p| p != &removed.path);
                    }
                } else if self.config.motion_preset == MotionPreset::ReducedMotion {
                    self.shelf.remove_at(idx);
                } else if let Some(item) = self.shelf.items.get(idx) {
                    self.shelf_dismiss_anims
                        .entry(item.path.clone())
                        .or_insert_with(DismissAnim::new);
                }
                self.dirty = true;
            }
            UiAction::ShelfTogglePin(idx) => {
                if self.shelf_mode == ShelfMode::Phone {
                    if let Some(item) = self.phone_received_items.get_mut(idx) {
                        item.pinned = !item.pinned;
                    }
                } else if let Some(pinned) = self.shelf.toggle_pin(idx) {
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
                *wants_focus = true;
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
                if let Some(item) = self.active_shelf_items().get(idx) {
                    crate::win32::transform_window::open_with_files(
                        hwnd,
                        vec![item.path.clone()],
                        self.config.transform_presets.clone(),
                    );
                }
            }
            UiAction::ClipRestore(id) => {
                self.selected_clip_id = Some(id);
                *wants_focus = true;
                if self.clipboard_history.restore_item(hwnd, id).is_some() {
                    self.set_status("Restored to clipboard");
                }
            }
            UiAction::ClipSelect(id) => {
                self.selected_clip_id = Some(id);
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::ClipTogglePin(id) => {
                if let Some(pinned) = self.clipboard_history.toggle_pin(id) {
                    self.selected_clip_id = Some(id);
                    *wants_focus = true;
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
                *wants_focus = true;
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
                    *wants_focus = true;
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
                *wants_focus = true;
            }
            UiAction::LightboxOpenShelf(idx) => {
                self.open_lightbox(hwnd, LightboxTarget::Shelf(idx));
                *wants_focus = true;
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
                            *wants_focus = true;
                            self.set_status("Sent to Ask AI");
                        }
                    }
                    Some(LightboxTarget::Shelf(idx)) => {
                        if let Some(item) = self.active_shelf_items().get(idx).cloned() {
                            let nid = self.next_attach_id();
                            match load_universal_file(nid, &item.path) {
                                Ok(att) => {
                                    let lbl = att.label.clone();
                                    self.attach_universal(att);
                                    self.close_lightbox();
                                    self.expand_page(CarouselPage::Ai);
                                    self.focused_field = FocusedField::AiPrompt;
                                    *wants_focus = true;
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
                                *wants_focus = true;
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
                        if let Some(item) = self.active_shelf_items().get(idx) {
                            crate::widgets::shelf::reveal_path_in_explorer(&item.path);
                        }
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
                        if let Some(item) = self.active_shelf_items().get(idx) {
                            crate::widgets::shelf::shell_open(&item.path);
                        }
                    }
                    Some(LightboxTarget::PhonePhoto(ref path)) => {
                        crate::widgets::shelf::shell_open(path);
                    }
                    _ => {}
                }
            }
            UiAction::LightboxPreviewPlayPause => {
                self.media_preview.toggle_play_pause();
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::LightboxPreviewStop => {
                self.media_preview.stop();
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::LightboxPreviewSeekRatio(r) => {
                self.media_preview.seek_ratio(r);
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::LightboxPreviewVolRatio(r) => {
                self.media_preview.set_volume(r);
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::LightboxPreviewToggleMute => {
                self.media_preview.toggle_mute();
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::LightboxPdfPrevPage => {
                let target_p = {
                    let Ok(g) = self.pdf_preview.shared.lock() else { return Ok(()) };
                    g.path.clone().map(|p| (p, g.page_index.saturating_sub(1)))
                };
                if let Some((path, prev_idx)) = target_p {
                    self.pdf_preview.request_page(hwnd, path, prev_idx);
                    *wants_focus = true;
                    self.dirty = true;
                }
            }
            UiAction::LightboxPdfNextPage => {
                let target_p = {
                    let Ok(g) = self.pdf_preview.shared.lock() else { return Ok(()) };
                    g.path.clone().map(|p| {
                        let max_idx = g.page_count.saturating_sub(1);
                        (p, (g.page_index + 1).min(max_idx))
                    })
                };
                if let Some((path, next_idx)) = target_p {
                    self.pdf_preview.request_page(hwnd, path, next_idx);
                    *wants_focus = true;
                    self.dirty = true;
                }
            }
            UiAction::LightboxScrollDelta(delta) => {
                self.lightbox_scroll = (self.lightbox_scroll + delta).clamp(0.0, self.lightbox_max_scroll);
                *wants_focus = true;
                self.dirty = true;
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
            UiAction::ToggleNotifInbox => {
                self.notif_inbox_open = !self.notif_inbox_open;
                if self.config.motion_preset != MotionPreset::ReducedMotion {
                    self.bell_swing_spring.impulse(8.0);
                }
                if self.notif_inbox_open {
                    self.app_volume_drawer_open = false;
                    self.audio_output_popover_open = false;
                    self.notif_inbox_scroll = 0.0;
                    for item in &mut self.notif_inbox {
                        item.is_read = true;
                        item.unread_count = 0;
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
            UiAction::OpenNotifInbox => {
                self.active_notification = None;
                self.phone_notif_banner = None;
                self.notif_reply_open = false;
                self.phone_notif_reply_open = false;
                if self.hud_kind == Some(HudKind::PhoneContinuity) {
                    self.hud_kind = None;
                }
                if self.lifecycle != NotchLifecycle::Expanded {
                    let target = self.default_open_page();
                    self.begin_origin_expand(target, self.cursor_pos.0, self.cursor_pos.1);
                }
                self.webcam_overlay_open = false;
                self.app_volume_drawer_open = false;
                self.audio_output_popover_open = false;
                self.notif_inbox_open = true;
                self.notif_inbox_scroll = 0.0;
                for item in &mut self.notif_inbox {
                    item.is_read = true;
                    item.unread_count = 0;
                }
                if self.config.motion_preset != MotionPreset::ReducedMotion {
                    self.bell_swing_spring.impulse(8.0);
                }
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::NotifInboxMarkAllRead => {
                for item in &mut self.notif_inbox {
                    item.is_read = true;
                    item.unread_count = 0;
                }
                self.dirty = true;
            }
            UiAction::NotifInboxClearAll => {
                self.notif_inbox.clear();
                self.notif_dismiss_anims.clear();
                self.reply_sent_until_ms.clear();
                self.notif_inbox_scroll = 0.0;
                self.inbox_reply_id = None;
                self.inbox_reply_text.clear();
                self.dirty = true;
            }
            UiAction::NotifInboxDismiss(id) => {
                if let Some(item) = self.notif_inbox.iter().find(|n| n.id == id).cloned() {
                    if item.source == StoredNotificationSource::Phone && !item.sbn_key.is_empty() {
                        if let Some(dev) = self.config.phone_drop.paired_device.clone() {
                            let tok = self.config.phone_drop.pair_token.clone();
                            if !tok.is_empty() {
                                crate::widgets::phone_drop::spawn_dismiss_phone_notification(
                                    dev,
                                    tok,
                                    item.sbn_key,
                                );
                            }
                        }
                    }
                }
                if self.config.motion_preset == MotionPreset::ReducedMotion {
                    self.notif_inbox.retain(|n| n.id != id);
                    self.reply_sent_until_ms.remove(&id);
                    if self.inbox_reply_id == Some(id) {
                        self.inbox_reply_id = None;
                        self.inbox_reply_text.clear();
                        self.focused_field = FocusedField::None;
                    }
                } else {
                    self.notif_dismiss_anims
                        .entry(id)
                        .or_insert_with(DismissAnim::new);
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
                    *wants_focus = true;
                }
                self.dirty = true;
            }
            UiAction::NotifInboxFocusReply(id) => {
                if self.inbox_reply_id != Some(id) {
                    self.inbox_reply_id = Some(id);
                    self.inbox_reply_text.clear();
                }
                self.focused_field = FocusedField::NotificationReply;
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::NotifInboxPreviewImage(id) => {
                if let Some(path) = self
                    .notif_inbox
                    .iter()
                    .find(|n| n.id == id)
                    .and_then(|n| n.image_path.clone())
                {
                    let thumb_key = 0x2000_0000_0000_0000u64 | id;
                    let raw_dip = self
                        .shelf_card_bounds_dip
                        .iter()
                        .find(|b| b.0 == thumb_key)
                        .map(|(_, l, t, r, b)| (*l, *t, *r, *b));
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
                    let target = LightboxTarget::PhonePhoto(path);
                    self.last_lightbox_target = Some(target.clone());
                    self.lightbox_target = Some(target);
                    self.lightbox_t.snap(0.0);
                    self.lightbox_t.set_target(1.0);
                    self.recompute_targets();
                    self.dirty = true;
                }
            }
            UiAction::NotifInboxToggleVoice(id) => {
                if let Some(item) = self.notif_inbox.iter().find(|n| n.id == id).cloned() {
                    if let Some(path) = item.audio_path {
                        if self.active_voice_notif_id == Some(id)
                            && self.media_preview.path.as_ref() == Some(&path)
                        {
                            self.media_preview.toggle_play_pause();
                        } else {
                            self.active_voice_notif_id = Some(id);
                            self.media_preview.open(hwnd, &path, false);
                        }
                        self.dirty = true;
                    } else {
                        self.set_status("Voice note audio sandboxed on phone — reply below");
                    }
                }
            }
            UiAction::NotifInboxScrubVoice(id, ratio) => {
                if let Some(item) = self.notif_inbox.iter().find(|n| n.id == id).cloned() {
                    if let Some(path) = item.audio_path {
                        if self.active_voice_notif_id != Some(id)
                            || self.media_preview.path.as_ref() != Some(&path)
                        {
                            self.active_voice_notif_id = Some(id);
                            self.media_preview.open(hwnd, &path, false);
                        }
                        self.media_preview.seek_ratio(ratio.clamp(0.0, 1.0));
                        self.dirty = true;
                    } else {
                        self.set_status("Voice note audio sandboxed on phone — reply below");
                    }
                }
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
                                        reply.clone(),
                                        self.phone_reply_mailbox.clone(),
                                    );
                                    let now = get_tick_ms();
                                    if let Some(m) = self.notif_inbox.iter_mut().find(|n| n.id == id) {
                                        m.replied = true;
                                        m.is_read = true;
                                        m.unread_count = 0;
                                        m.messages.push(crate::widgets::phone_drop::NotifThreadMsg {
                                            sender: "You".to_string(),
                                            text: reply,
                                            ts_ms: now,
                                            is_self: true,
                                        });
                                        if m.messages.len() > 8 {
                                            let start = m.messages.len() - 8;
                                            m.messages = m.messages.split_off(start);
                                        }
                                    }
                                    self.reply_sent_until_ms.insert(id, now + 1_800);
                                    self.inbox_reply_id = Some(id);
                                    self.inbox_reply_text.clear();
                                    self.focused_field = FocusedField::NotificationReply;
                                    *wants_focus = true;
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
                            let reply_for_thread = reply.clone();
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
                            let now = get_tick_ms();
                            if let Some(m) = self.notif_inbox.iter_mut().find(|n| n.id == id) {
                                m.replied = true;
                                m.is_read = true;
                                m.unread_count = 0;
                                m.messages.push(crate::widgets::phone_drop::NotifThreadMsg {
                                    sender: "You".to_string(),
                                    text: reply_for_thread,
                                    ts_ms: now,
                                    is_self: true,
                                });
                                if m.messages.len() > 8 {
                                    let start = m.messages.len() - 8;
                                    m.messages = m.messages.split_off(start);
                                }
                            }
                            self.reply_sent_until_ms.insert(id, now + 1_800);
                            self.inbox_reply_id = Some(id);
                            self.inbox_reply_text.clear();
                            self.focused_field = FocusedField::NotificationReply;
                            *wants_focus = true;
                            self.set_status(format!("Replied to {}", item.title));
                        }
                    }
                    self.dirty = true;
                }
            }
            UiAction::SetShelfFileFilter(filter) => {
                if self.shelf_mode == ShelfMode::Phone {
                    if self.phone_file_filter != filter {
                        self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                        self.phone_file_filter = filter;
                        let idx = ShelfFileFilter::ALL_PHONE
                            .iter()
                            .position(|f| *f == filter)
                            .unwrap_or(0) as f32;
                        self.seg_phone_filter_t.set_target(idx);
                        if self.config.motion_preset == MotionPreset::ReducedMotion {
                            self.shelf_filter_trans_t.snap(1.0);
                        } else {
                            self.shelf_filter_trans_t.snap(0.0);
                            self.shelf_filter_trans_t.set_target(1.0);
                        }
                        self.shelf_scroll = 0.0;
                        self.selected_shelf_idx = None;
                        self.dirty = true;
                    }
                } else if self.shelf_file_filter != filter {
                    self.play_ui_sound_kind(UiSoundKind::TabSwitch);
                    self.shelf_file_filter = filter;
                    let idx = ShelfFileFilter::ALL
                        .iter()
                        .position(|f| *f == filter)
                        .unwrap_or(0) as f32;
                    self.seg_shelf_filter_t.set_target(idx);
                    if self.config.motion_preset == MotionPreset::ReducedMotion {
                        self.shelf_filter_trans_t.snap(1.0);
                    } else {
                        self.shelf_filter_trans_t.snap(0.0);
                        self.shelf_filter_trans_t.set_target(1.0);
                    }
                    self.shelf_scroll = 0.0;
                    self.selected_shelf_idx = None;
                    self.dirty = true;
                }
            }
            UiAction::ShelfToggleNotes => {
                self.shelf_notes_open = !self.shelf_notes_open;
                self.notes_edit_target = NotesEditTarget::None;
                if self.focused_field == FocusedField::NotificationReply
                    && self.active_notification.is_none()
                    && !self.phone_notif_reply_open
                    && self.inbox_reply_id.is_none()
                {
                    self.notif_reply_text.clear();
                    self.focused_field = FocusedField::None;
                }
                if self.shelf_notes_open {
                    self.refresh_notes_from_disk();
                    self.notes_scroll = 0.0;
                }
                self.dirty = true;
            }
            UiAction::NotesFocusTodoInput => {
                self.shelf_notes_open = true;
                self.notes_edit_target = NotesEditTarget::TodoAdd;
                self.notif_reply_text.clear();
                self.focused_field = FocusedField::NotificationReply;
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::NotesFocusQuickNote => {
                self.shelf_notes_open = true;
                self.notes_edit_target = NotesEditTarget::QuickNote;
                self.notif_reply_text = self.notes_doc.quick_note.clone();
                self.focused_field = FocusedField::NotificationReply;
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::NotesSaveDraft => {
                self.commit_notes_draft();
            }
            UiAction::NotesPasteDraft => {
                if self.notes_edit_target != NotesEditTarget::None {
                    let latest_clip = self.clipboard_history.items.iter().find_map(|e| match &e.payload {
                        ClipboardPayload::Text(t) if !t.trim().is_empty() => Some(t.clone()),
                        _ => None,
                    });
                    if let Some(txt) = latest_clip {
                        let clipped: String = txt.chars().take(1800).collect();
                        self.notif_reply_text = clipped;
                        self.focused_field = FocusedField::NotificationReply;
                        *wants_focus = true;
                        self.dirty = true;
                    }
                }
            }
            UiAction::NotesCopyQuickNote => {
                let text = self.notes_doc.quick_note.clone();
                if !text.trim().is_empty() {
                    let _ = clipboard::write_text(hwnd, &text);
                    self.set_status("Quick note copied");
                }
            }
            UiAction::NotesToggleItem(id) => {
                let res = crate::widgets::phone_drop::notes::toggle_local_note_item(&id);
                self.apply_notes_op(res, None);
            }
            UiAction::NotesDeleteItem(id) => {
                let res = crate::widgets::phone_drop::notes::delete_local_note_item(&id);
                self.apply_notes_op(res, None);
            }
            UiAction::NotesClearDone => {
                let res = crate::widgets::phone_drop::notes::clear_checked_note_items();
                self.apply_notes_op(res, Some("Cleared completed tasks"));
            }
            UiAction::NotesSyncNow => {
                self.refresh_notes_from_disk();
                self.push_notes_to_phone();
                self.set_status("Notes synced");
            }
            UiAction::NotesScrollDelta(delta) => {
                self.notes_scroll =
                    (self.notes_scroll + delta).clamp(0.0, self.notes_max_scroll.max(0.0));
                self.dirty = true;
            }
            UiAction::CancelShutdownTimer => {
                match crate::widgets::phone_drop::cancel_shutdown_timer() {
                    Ok(()) => {
                        self.sync_remote_pc_status();
                        self.set_status("Shutdown timer cancelled");
                    }
                    Err(e) => self.set_status(format!("Cancel shutdown failed: {e}")),
                }
                self.dirty = true;
            }
            UiAction::ClipboardShowQr(text) => {
                if !text.trim().is_empty() {
                    self.clipboard_qr_text = Some(text);
                    self.clipboard_qr_t.set_target(1.0);
                    self.dirty = true;
                }
            }
            UiAction::ClipboardCloseQr => {
                self.clipboard_qr_t.set_target(0.0);
                self.dirty = true;
            }
            UiAction::ShelfToggleSelectMode => {
                if self.shelf_mode == ShelfMode::Phone {
                    self.phone_select_mode = !self.phone_select_mode;
                    if !self.phone_select_mode {
                        self.phone_selected_paths.clear();
                    }
                } else {
                    self.shelf_select_mode = !self.shelf_select_mode;
                    if !self.shelf_select_mode {
                        self.shelf_selected_paths.clear();
                    }
                }
                self.dirty = true;
            }
            UiAction::ShelfToggleSelectPath(path) => {
                let (sel_mode, sel_paths) = if self.shelf_mode == ShelfMode::Phone {
                    (&mut self.phone_select_mode, &mut self.phone_selected_paths)
                } else {
                    (&mut self.shelf_select_mode, &mut self.shelf_selected_paths)
                };
                if let Some(pos) = sel_paths.iter().position(|p| p == &path) {
                    sel_paths.remove(pos);
                } else {
                    sel_paths.push(path);
                }
                *sel_mode = !sel_paths.is_empty() || *sel_mode;
                self.dirty = true;
            }
            UiAction::ShelfPackSelectedZip => {
                let is_phone = self.shelf_mode == ShelfMode::Phone;
                let paths: Vec<PathBuf> = if is_phone {
                    &self.phone_selected_paths
                } else {
                    &self.shelf_selected_paths
                }
                .iter()
                .filter(|p| p.exists())
                .cloned()
                .collect();
                if paths.is_empty() {
                    self.set_status("Select one or more Shelf files first");
                } else {
                    match crate::widgets::transform_studio::build_zip_archive(&paths, &|_, _| {}) {
                        Ok(zip_bytes) => {
                            let desktop = std::env::var("USERPROFILE")
                                .map(|h| PathBuf::from(h).join("Desktop"))
                                .unwrap_or_else(|_| std::env::temp_dir());
                            let stamp = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0);
                            let dst = desktop.join(format!("Nens_Shelf_{stamp}.zip"));
                            match std::fs::write(&dst, zip_bytes) {
                                Ok(()) => {
                                    self.shelf.add_paths(vec![dst.clone()]);
                                    if is_phone {
                                        self.phone_selected_paths.clear();
                                        self.phone_select_mode = false;
                                    } else {
                                        self.shelf_selected_paths.clear();
                                        self.shelf_select_mode = false;
                                    }
                                    self.play_ui_sound_kind(UiSoundKind::PhoneFileReceived);
                                    let name = dst
                                        .file_name()
                                        .and_then(|s| s.to_str())
                                        .unwrap_or("archive.zip");
                                    self.set_status(format!("Packed {} items -> {name}", paths.len()));
                                }
                                Err(e) => self.set_status(format!("ZIP write failed: {e}")),
                            }
                        }
                        Err(e) => self.set_status(format!("ZIP failed: {e}")),
                    }
                }
                self.dirty = true;
            }
            UiAction::OpenErrorInInbox(id) => {
                if self.lifecycle != NotchLifecycle::Expanded {
                    let page = self.default_open_page();
                    self.expand_page(page);
                }
                self.notif_inbox_open = true;
                self.notif_inbox_scroll = 0.0;
                self.notif_inbox_t.set_target(1.0);
                if let Some(n) = self.notif_inbox.iter_mut().find(|n| n.id == id) {
                    n.is_read = true;
                    n.unread_count = 0;
                }
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::RetryErrorNotif(id) => {
                let retry_paths = self
                    .notif_inbox
                    .iter()
                    .find(|n| n.id == id)
                    .and_then(|n| n.retry_paths.clone())
                    .or_else(|| {
                        if self.last_phone_drop_paths.is_empty() {
                            None
                        } else {
                            Some(self.last_phone_drop_paths.clone())
                        }
                    });
                self.notif_inbox_open = false;
                self.notif_inbox_t.set_target(0.0);
                if let Some(paths) = retry_paths {
                    self.collapse_to_pill_at(get_tick_ms());
                    self.send_files_to_paired_phone(hwnd, paths);
                } else {
                    self.set_status("Nothing to retry");
                }
                self.recompute_targets();
                self.dirty = true;
            }
            UiAction::CopyErrorNotif(id) => {
                let txt = self
                    .notif_inbox
                    .iter()
                    .find(|n| n.id == id)
                    .and_then(|n| n.full_error.clone().or_else(|| Some(n.body.clone())));
                if let Some(t) = txt {
                    let _ = clipboard::write_text(hwnd, &t);
                    self.set_status("Full error log copied ✓");
                }
                self.dirty = true;
            }
            other => return Err(other),
        }
        Ok(())
    }
}
