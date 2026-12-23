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
            SettingsSection::AiPhoneMascot,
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

    pub fn resolve_shelf_context_menu_for_point(&self, x: f32, y: f32) -> Option<ShelfCtxMenu> {
        if self.lifecycle != NotchLifecycle::Expanded
            || self.active_page != CarouselPage::Shelf
            || self.lightbox_target.is_some()
            || self.shelf_notes_open
        {
            return None;
        }
        let (card_key, _, _, _, _) = self
            .shelf_card_bounds_dip
            .iter()
            .rev()
            .find(|&&(_, l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
            .copied()?;

        if (card_key & 0x8000_0000_0000_0000) != 0 {
            let clip_id = card_key & 0x3FFF_FFFF_FFFF_FFFF;
            let entry = self.clipboard_history.items.iter().find(|e| e.id == clip_id)?;
            let is_img = matches!(&entry.payload, ClipboardPayload::Image(_));
            let url = match entry.smart_kind() {
                SmartClipKind::Url { url, .. } => Some(url),
                _ => None,
            };
            let is_link = url.is_some();
            return Some(ShelfCtxMenu {
                target: ShelfCtxTarget::Clip(clip_id),
                x,
                y,
                is_image: is_img,
                is_transformable: is_img,
                is_link,
                is_clip: true,
                is_batch: false,
                can_merge_pdf: false,
                url,
            });
        }

        let is_phone_card = (card_key & 0x4000_0000_0000_0000) != 0;
        let selected = if is_phone_card {
            &self.phone_selected_paths
        } else {
            &self.shelf_selected_paths
        };
        if selected.len() >= 2 {
            let mergeable_cnt = selected
                .iter()
                .filter(|p| crate::widgets::pdf_merge::is_pdf_mergeable_path(p))
                .count();
            return Some(ShelfCtxMenu {
                target: ShelfCtxTarget::BatchSelected,
                x,
                y,
                is_image: false,
                is_transformable: false,
                is_link: false,
                is_clip: false,
                is_batch: true,
                can_merge_pdf: mergeable_cnt >= 2,
                url: None,
            });
        }

        let raw_id = card_key & 0x3FFF_FFFF_FFFF_FFFF;
        if raw_id == 0 {
            return None;
        }
        let idx = (raw_id - 1) as usize;
        let item = if is_phone_card {
            self.phone_received_items.get(idx)
        } else {
            self.shelf.items.get(idx)
        }?;
        let preview_kind = crate::widgets::media_preview::classify_preview_path(&item.path);
        let ext_low = item.ext.to_ascii_lowercase();
        let is_img = preview_kind == crate::widgets::media_preview::PreviewKind::Image
            || matches!(ext_low.as_str(), "heic" | "avif" | "tif" | "tiff");
        let is_transformable = is_img
            || matches!(
                preview_kind,
                crate::widgets::media_preview::PreviewKind::Video
                    | crate::widgets::media_preview::PreviewKind::Pdf
            );
        let target = if is_phone_card {
            ShelfCtxTarget::PhoneFile(idx)
        } else {
            ShelfCtxTarget::File(idx)
        };
        Some(ShelfCtxMenu {
            target,
            x,
            y,
            is_image: is_img,
            is_transformable,
            is_link: false,
            is_clip: false,
            is_batch: false,
            can_merge_pdf: false,
            url: None,
        })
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
                    if self.config.motion_preset != MotionPreset::ReducedMotion
                        && !self.is_ultra_battery_saver()
                    {
                        self.expanded_sub_trans_t.snap(0.0);
                        self.expanded_sub_trans_t.set_target(1.0);
                    } else {
                        self.expanded_sub_trans_t.snap(1.0);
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
                    self.mark_scrollbar_active(OledScrollId::ShelfList);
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
                self.mark_scrollbar_active(OledScrollId::LightboxText);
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
                        if self.config.motion_preset == MotionPreset::ReducedMotion
                            || self.is_ultra_battery_saver()
                        {
                            self.shelf_filter_trans_t.snap(1.0);
                            self.seg_phone_filter_t.snap(idx);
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
                    if self.config.motion_preset == MotionPreset::ReducedMotion
                        || self.is_ultra_battery_saver()
                    {
                        self.shelf_filter_trans_t.snap(1.0);
                        self.seg_shelf_filter_t.snap(idx);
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
                    self.qr_generator_open = false;
                    self.clipboard_qr_text = Some(text);
                    self.clipboard_qr_t.set_target(1.0);
                    self.dirty = true;
                }
            }
            UiAction::ClipboardCloseQr => {
                self.clipboard_qr_t.set_target(0.0);
                if matches!(
                    self.focused_field,
                    FocusedField::QrCustomInput | FocusedField::QrWifiSsid | FocusedField::QrWifiPass
                ) {
                    self.focused_field = FocusedField::None;
                }
                self.dirty = true;
            }
            UiAction::ClipboardOpenQrGenerator => {
                if self.lifecycle != NotchLifecycle::Expanded {
                    self.expand_page(CarouselPage::Shelf);
                }
                self.cmd_palette_open = false;
                self.notif_inbox_open = false;
                self.qr_generator_open = true;
                if self.qr_custom_text.trim().is_empty() {
                    if let Some(clip) = self.clipboard_history.items.iter().find_map(|e| match &e.payload {
                        ClipboardPayload::Text(t) if !t.trim().is_empty() && t.len() <= 400 => Some(t.trim().to_string()),
                        _ => None,
                    }) {
                        self.qr_custom_text = clip;
                    }
                }
                self.clipboard_qr_text = self.active_qr_payload().or_else(|| Some(String::new()));
                self.clipboard_qr_t.set_target(1.0);
                self.focused_field = if self.qr_wifi_mode {
                    FocusedField::QrWifiSsid
                } else {
                    FocusedField::QrCustomInput
                };
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::ClipboardQrToggleWifiMode => {
                self.qr_wifi_mode = !self.qr_wifi_mode;
                self.clipboard_qr_text = self.active_qr_payload().or_else(|| Some(String::new()));
                self.focused_field = if self.qr_wifi_mode {
                    FocusedField::QrWifiSsid
                } else {
                    FocusedField::QrCustomInput
                };
                *wants_focus = true;
                self.dirty = true;
            }
            UiAction::ClipboardQrFocusField(f) => {
                if matches!(
                    f,
                    FocusedField::QrCustomInput | FocusedField::QrWifiSsid | FocusedField::QrWifiPass
                ) {
                    self.focused_field = f;
                    *wants_focus = true;
                    self.dirty = true;
                }
            }
            UiAction::ClipboardCopyQrImage => {
                if let Some(payload) = self.active_qr_payload() {
                    if let Some(mat) = crate::widgets::pdf_merge::generate_qr_matrix(&payload) {
                        let (qw, qh, bgra) = crate::widgets::pdf_merge::render_qr_matrix_to_bgra(&mat, 384);
                        match crate::win32::ocr::bgra_to_png_bytes(qw, qh, &bgra) {
                            Ok(png) => {
                                let img = crate::widgets::gemini::ImageAttachment {
                                    bytes: png,
                                    mime_type: "image/png".into(),
                                    label: "qr_code.png".into(),
                                    width: qw,
                                    height: qh,
                                };
                                match clipboard::write_image(hwnd, &img) {
                                    Ok(()) => {
                                        self.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                                        self.set_status("Copied QR image to clipboard ✓");
                                    }
                                    Err(e) => self.set_status(format!("Copy QR failed: {e}")),
                                }
                            }
                            Err(e) => self.set_status(format!("Encode QR failed: {e}")),
                        }
                    } else {
                        self.set_status("QR payload too long or empty");
                    }
                } else {
                    self.set_status("Enter text or Wi-Fi SSID first");
                }
                self.dirty = true;
            }
            UiAction::ShelfClearSelection => {
                if self.shelf_mode == ShelfMode::Phone {
                    self.phone_selected_paths.clear();
                    self.phone_select_mode = false;
                } else {
                    self.shelf_selected_paths.clear();
                    self.shelf_select_mode = false;
                }
                self.dirty = true;
            }
            UiAction::ShelfCopySelectedPaths => {
                let paths = if self.shelf_mode == ShelfMode::Phone {
                    &self.phone_selected_paths
                } else {
                    &self.shelf_selected_paths
                };
                if paths.is_empty() {
                    self.set_status("No Shelf items selected");
                } else {
                    let joined = paths
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("\r\n");
                    let _ = clipboard::write_text(hwnd, &joined);
                    self.play_ui_sound_kind(UiSoundKind::ClipboardSynced);
                    self.set_status(format!("Copied {} path(s) ✓", paths.len()));
                }
                self.dirty = true;
            }
            UiAction::ShelfRemoveSelected => {
                if self.shelf_mode == ShelfMode::Phone {
                    let count = self.phone_selected_paths.len();
                    self.phone_received_items
                        .retain(|it| !self.phone_selected_paths.iter().any(|p| p == &it.path));
                    self.phone_selected_paths.clear();
                    self.phone_select_mode = false;
                    self.set_status(format!("Removed {count} item(s) from view"));
                } else {
                    let count = self.shelf_selected_paths.len();
                    let sel = std::mem::take(&mut self.shelf_selected_paths);
                    self.shelf.items.retain(|it| !sel.iter().any(|p| p == &it.path));
                    self.shelf.save();
                    self.shelf_select_mode = false;
                    self.set_status(format!("Removed {count} item(s) from Shelf"));
                }
                self.dirty = true;
            }
            UiAction::ShelfMergeSelectedPdf => {
                if self.pdf_merge_busy {
                    self.set_status("PDF merge already running...");
                } else {
                    let sel = if self.shelf_mode == ShelfMode::Phone {
                        &self.phone_selected_paths
                    } else {
                        &self.shelf_selected_paths
                    };
                    let mergeable: Vec<PathBuf> = sel
                        .iter()
                        .filter(|p| p.is_file() && crate::widgets::pdf_merge::is_pdf_mergeable_path(p))
                        .cloned()
                        .collect();
                    if mergeable.len() < 2 {
                        self.set_status("Select 2+ images or PDFs to merge");
                    } else {
                        self.pdf_merge_busy = true;
                        let out_path = crate::widgets::pdf_merge::default_merged_pdf_output_path();
                        let hwnd_raw = hwnd.0 as usize;
                        self.set_status(format!("Merging {} files to PDF...", mergeable.len()));
                        std::thread::Builder::new()
                            .name("NensPdfMerge".into())
                            .spawn(move || {
                                let res = crate::widgets::pdf_merge::merge_files_to_pdf(&mergeable, &out_path);
                                crate::widgets::pdf_merge::set_pdf_merge_result(res);
                                if hwnd_raw != 0 {
                                    unsafe {
                                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                            Some(windows::Win32::Foundation::HWND(hwnd_raw as _)),
                                            crate::widgets::pdf_merge::WM_APP_PDF_MERGE_DONE,
                                            windows::Win32::Foundation::WPARAM(0),
                                            windows::Win32::Foundation::LPARAM(0),
                                        );
                                    }
                                }
                            })
                            .ok();
                    }
                }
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
            UiAction::OtpCopyAndPaste => {
                if let Some(code) = self.otp_pending_code.clone() {
                    self.clipboard_history.suppress_next_update = true;
                    let _ = clipboard::write_text(hwnd, &code);
                    self.otp_copied_flash_until_ms = get_tick_ms() + 650;
                    self.hud_until_tick = get_tick_ms() + 700;
                    self.set_status(format!("2FA code {code} copied ✓"));
                    self.dirty = true;
                }
            }
            UiAction::OtpDismiss => {
                self.otp_pending_code = None;
                self.otp_copied_flash_until_ms = 0;
                if self.hud_kind == Some(HudKind::OtpDetected) {
                    self.hud_kind = None;
                    self.recompute_targets();
                }
                self.dirty = true;
            }
            UiAction::PhoneClipboardUndo => {
                if let Some(prev) = self.phone_clip_undo_prev.take() {
                    let now = get_tick_ms();
                    self.record_remote_clip_text(&prev, now);
                    self.clipboard_history.suppress_next_update = true;
                    let _ = clipboard::write_text(hwnd, &prev);
                    self.phone_continuity_banner = None;
                    if self.hud_kind == Some(HudKind::PhoneContinuity) {
                        self.hud_kind = None;
                    }
                    self.recompute_targets();
                    self.set_status("Restored previous clipboard");
                    self.dirty = true;
                }
            }
            UiAction::ShelfCtxClose => {
                self.shelf_ctx_menu = None;
                self.shelf_ctx_menu_t.set_target(0.0);
                self.dirty = true;
            }
            UiAction::ShelfCtxInvoke(target, ctx_act) => {
                self.shelf_ctx_menu = None;
                self.shelf_ctx_menu_t.snap(0.0);
                self.run_shelf_quick_action(hwnd, target, ctx_act);
                self.dirty = true;
            }
            UiAction::LightboxImageOcr => {
                if let Some(target) = self.lightbox_target.clone() {
                    self.run_lightbox_ctx_action(hwnd, &target, ShelfCtxAction::ImageOcr);
                }
            }
            UiAction::LightboxImageCompress => {
                if let Some(target) = self.lightbox_target.clone() {
                    self.run_lightbox_ctx_action(hwnd, &target, ShelfCtxAction::ImageCompress);
                }
            }
            UiAction::LightboxImageTransform => {
                if let Some(target) = self.lightbox_target.clone() {
                    self.run_lightbox_ctx_action(hwnd, &target, ShelfCtxAction::ImageOpenTransform);
                }
            }
            UiAction::LightboxLinkOpen => {
                if let Some(target) = self.lightbox_target.clone() {
                    self.run_lightbox_ctx_action(hwnd, &target, ShelfCtxAction::LinkOpenUrl);
                }
            }
            UiAction::LightboxLinkCopyClean => {
                if let Some(target) = self.lightbox_target.clone() {
                    self.run_lightbox_ctx_action(hwnd, &target, ShelfCtxAction::LinkCopyCleanUrl);
                }
            }
            other => return Err(other),
        }
        Ok(())
    }

    fn resolve_clip_image_temp_path(&self, clip_id: u64) -> Option<PathBuf> {
        let entry = self.clipboard_history.items.iter().find(|e| e.id == clip_id)?;
        let ClipboardPayload::Image(img) = &entry.payload else {
            return None;
        };
        let dir = std::env::temp_dir().join("MyNotch_ShelfClip");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("clip_{clip_id}.png"));
        if std::fs::write(&path, &img.bytes).is_ok() {
            Some(path)
        } else {
            None
        }
    }

    fn resolve_clip_image_bytes(&self, clip_id: u64) -> Option<Vec<u8>> {
        let entry = self.clipboard_history.items.iter().find(|e| e.id == clip_id)?;
        match &entry.payload {
            ClipboardPayload::Image(img) => Some(img.bytes.clone()),
            _ => None,
        }
    }

    fn run_lightbox_ctx_action(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        target: &LightboxTarget,
        act: ShelfCtxAction,
    ) {
        match target {
            LightboxTarget::Shelf(idx) => {
                let t = if self.shelf_mode == ShelfMode::Phone {
                    ShelfCtxTarget::PhoneFile(*idx)
                } else {
                    ShelfCtxTarget::File(*idx)
                };
                self.run_shelf_quick_action(hwnd, t, act);
            }
            LightboxTarget::Clipboard(id) => self.run_shelf_quick_action(hwnd, ShelfCtxTarget::Clip(*id), act),
            LightboxTarget::PhonePhoto(path) => {
                self.run_image_path_quick_action(hwnd, path.clone(), act);
            }
        }
    }

    fn run_image_path_quick_action(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        path: PathBuf,
        act: ShelfCtxAction,
    ) {
        match act {
            ShelfCtxAction::ImageOcr => {
                if let Ok(bytes) = std::fs::read(&path) {
                    crate::win32::ocr::set_ocr_runtime_config(
                        self.config.ocr_language,
                        self.config.ocr_use_gemini_vision,
                        self.config.ocr_vision_fallback,
                        self.api_key.clone(),
                    );
                    crate::win32::ocr::spawn_offline_ocr_image_bytes(hwnd.0 as usize, bytes);
                    self.set_status("Extracting text (OCR)...");
                }
            }
            ShelfCtxAction::ImageCompress => {
                use crate::widgets::transform_studio::{execute_transform_job, SaveTarget, TransformOptions, TransformTool};
                let mut opts = TransformOptions::default();
                opts.tool = TransformTool::Compress;
                opts.save_target = SaveTarget::NextToOriginal;
                opts.quality = 80;
                match execute_transform_job(&[path.clone()], &opts, |_, _| {}) {
                    Ok(out) => {
                        if let Some(first) = out.outputs.first() {
                            let _ = self.shelf.add_paths(vec![first.clone()]);
                            self.set_status("Quick compressed copy saved ✓");
                        } else {
                            self.set_status("Quick compress produced no output");
                        }
                    }
                    Err(e) => self.set_status(format!("Compress error: {e}")),
                }
            }
            ShelfCtxAction::ImageOpenTransform | ShelfCtxAction::FileOpenTransform => {
                crate::win32::transform_window::open_with_files(
                    hwnd,
                    vec![path],
                    self.config.transform_presets.clone(),
                );
            }
            ShelfCtxAction::FileCopyPath => {
                let s = path.to_string_lossy().into_owned();
                let _ = clipboard::write_text(hwnd, &s);
                self.set_status("Copied file path ✓");
            }
            ShelfCtxAction::FileReveal => {
                crate::widgets::shelf::reveal_path_in_explorer(&path);
            }
            ShelfCtxAction::FileQuickLook
            | ShelfCtxAction::LinkOpenUrl
            | ShelfCtxAction::LinkCopyCleanUrl
            | ShelfCtxAction::ClipRestore
            | ShelfCtxAction::ClipQuickLook
            | ShelfCtxAction::ShowQr
            | ShelfCtxAction::BatchZip
            | ShelfCtxAction::BatchMergePdf
            | ShelfCtxAction::BatchCopyPaths
            | ShelfCtxAction::BatchRemove => {}
        }
    }

    fn resolve_target_file_path(&self, target: ShelfCtxTarget) -> Option<PathBuf> {
        match target {
            ShelfCtxTarget::File(idx) => self.shelf.items.get(idx).map(|i| i.path.clone()),
            ShelfCtxTarget::PhoneFile(idx) => self.phone_received_items.get(idx).map(|i| i.path.clone()),
            ShelfCtxTarget::Clip(id) => self.resolve_clip_image_temp_path(id),
            ShelfCtxTarget::BatchSelected => None,
        }
    }

    fn run_shelf_quick_action(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        target: ShelfCtxTarget,
        act: ShelfCtxAction,
    ) {
        match act {
            ShelfCtxAction::ShowQr => match target {
                ShelfCtxTarget::Clip(id) => {
                    if let Some(txt) = self.clipboard_history.items.iter().find(|e| e.id == id).and_then(|e| match &e.payload {
                        ClipboardPayload::Text(t) => Some(t.trim().to_string()),
                        _ => None,
                    }) {
                        let _ = self.execute_action(hwnd, UiAction::ClipboardShowQr(txt));
                    }
                }
                ShelfCtxTarget::File(_) | ShelfCtxTarget::PhoneFile(_) => {
                    if let Some(path) = self.resolve_target_file_path(target) {
                        let _ = self.execute_action(
                            hwnd,
                            UiAction::ClipboardShowQr(path.to_string_lossy().into_owned()),
                        );
                    }
                }
                ShelfCtxTarget::BatchSelected => {}
            },
            ShelfCtxAction::BatchZip => {
                let _ = self.execute_action(hwnd, UiAction::ShelfPackSelectedZip);
            }
            ShelfCtxAction::BatchMergePdf => {
                let _ = self.execute_action(hwnd, UiAction::ShelfMergeSelectedPdf);
            }
            ShelfCtxAction::BatchCopyPaths => {
                let _ = self.execute_action(hwnd, UiAction::ShelfCopySelectedPaths);
            }
            ShelfCtxAction::BatchRemove => {
                let _ = self.execute_action(hwnd, UiAction::ShelfRemoveSelected);
            }
            ShelfCtxAction::LinkOpenUrl => {
                if let ShelfCtxTarget::Clip(id) = target {
                    if let Some(url) = self.clipboard_history.items.iter().find(|e| e.id == id).and_then(|e| match e.smart_kind() {
                        SmartClipKind::Url { url, .. } => Some(url),
                        _ => None,
                    }) {
                        crate::widgets::shelf::shell_open(std::path::Path::new(&url));
                        self.set_status("Opened URL");
                    }
                }
            }
            ShelfCtxAction::LinkCopyCleanUrl => {
                if let ShelfCtxTarget::Clip(id) = target {
                    if let Some(url) = self.clipboard_history.items.iter().find(|e| e.id == id).and_then(|e| match e.smart_kind() {
                        SmartClipKind::Url { url, .. } => Some(url),
                        _ => None,
                    }) {
                        let clean = crate::widgets::clipboard_history::clean_tracking_url(&url);
                        let _ = clipboard::write_text(hwnd, &clean);
                        self.set_status("Clean URL copied ✓");
                    }
                }
            }
            ShelfCtxAction::ClipRestore => {
                if let ShelfCtxTarget::Clip(id) = target {
                    if self.clipboard_history.restore_item(hwnd, id).is_some() {
                        self.set_status("Restored to clipboard ✓");
                    }
                }
            }
            ShelfCtxAction::ClipQuickLook => {
                if let ShelfCtxTarget::Clip(id) = target {
                    self.open_lightbox(hwnd, LightboxTarget::Clipboard(id));
                }
            }
            ShelfCtxAction::FileQuickLook => match target {
                ShelfCtxTarget::File(idx) => {
                    self.open_lightbox(hwnd, LightboxTarget::Shelf(idx));
                }
                ShelfCtxTarget::PhoneFile(idx) => {
                    if let Some(p) = self.phone_received_items.get(idx).map(|i| i.path.clone()) {
                        let is_img = crate::widgets::media_preview::classify_preview_path(&p)
                            == crate::widgets::media_preview::PreviewKind::Image;
                        if is_img {
                            self.open_lightbox(hwnd, LightboxTarget::PhonePhoto(p));
                        } else {
                            self.open_lightbox(hwnd, LightboxTarget::Shelf(idx));
                        }
                    }
                }
                ShelfCtxTarget::Clip(id) => {
                    self.open_lightbox(hwnd, LightboxTarget::Clipboard(id));
                }
                ShelfCtxTarget::BatchSelected => {}
            },
            ShelfCtxAction::ImageOcr => match target {
                ShelfCtxTarget::File(_) | ShelfCtxTarget::PhoneFile(_) => {
                    if let Some(path) = self.resolve_target_file_path(target) {
                        self.run_image_path_quick_action(hwnd, path, ShelfCtxAction::ImageOcr);
                    }
                }
                ShelfCtxTarget::Clip(id) => {
                    if let Some(bytes) = self.resolve_clip_image_bytes(id) {
                        crate::win32::ocr::set_ocr_runtime_config(
                            self.config.ocr_language,
                            self.config.ocr_use_gemini_vision,
                            self.config.ocr_vision_fallback,
                            self.api_key.clone(),
                        );
                        crate::win32::ocr::spawn_offline_ocr_image_bytes(hwnd.0 as usize, bytes);
                        self.set_status("Extracting text (OCR)...");
                    }
                }
                ShelfCtxTarget::BatchSelected => {}
            },
            ShelfCtxAction::ImageCompress
            | ShelfCtxAction::ImageOpenTransform
            | ShelfCtxAction::FileOpenTransform
            | ShelfCtxAction::FileCopyPath
            | ShelfCtxAction::FileReveal => {
                if let Some(path) = self.resolve_target_file_path(target) {
                    self.run_image_path_quick_action(hwnd, path, act);
                }
            }
        }
    }
}
