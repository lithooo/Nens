use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClosedNotchWheelOutcome {
    None,
    AdjustVolume { delta_ratio: f32 },
    AdjustBrightness { delta_pct: i32 },
    MediaNext,
    MediaPrev,
    SwitchTabNext,
    SwitchTabPrev,
}

/// Pure dispatcher for mouse-wheel events over the closed Notch / Side-Island bounds.
pub fn resolve_closed_notch_scroll(
    action: crate::config::ClosedNotchScrollAction,
    wheel_delta: f32,
    inside_base_notch: bool,
) -> ClosedNotchWheelOutcome {
    use crate::config::ClosedNotchScrollAction;
    if !inside_base_notch || !wheel_delta.is_finite() || wheel_delta.abs() < 0.01 {
        return ClosedNotchWheelOutcome::None;
    }
    match action {
        ClosedNotchScrollAction::Disabled => ClosedNotchWheelOutcome::None,
        ClosedNotchScrollAction::Volume => ClosedNotchWheelOutcome::AdjustVolume {
            delta_ratio: wheel_delta * 0.04,
        },
        ClosedNotchScrollAction::Brightness => ClosedNotchWheelOutcome::AdjustBrightness {
            delta_pct: (wheel_delta * 5.0).round() as i32,
        },
        ClosedNotchScrollAction::MediaTrack => {
            if wheel_delta > 0.0 {
                ClosedNotchWheelOutcome::MediaNext
            } else {
                ClosedNotchWheelOutcome::MediaPrev
            }
        }
        ClosedNotchScrollAction::SwitchTab => {
            if wheel_delta > 0.0 {
                ClosedNotchWheelOutcome::SwitchTabPrev
            } else {
                ClosedNotchWheelOutcome::SwitchTabNext
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelZone {
    Ignore,
    ScrollLightbox,
    ScrollNotifInbox,
    ScrollAppMixer,
    ScrollModelMenu,
    ScrollAiChat,
    ScrollShelfList,
    ScrollWidgets,
    ScrollCalendarAgenda,
    ScrollFocusMixer,
    ScrollLyrics,
    SwitchTab,
}

#[inline]
fn point_in_opt_rect(r: Option<(f32, f32, f32, f32)>, lx: f32, ly: f32) -> bool {
    if let Some((l, t, right, b)) = r {
        lx >= l && lx <= right && ly >= t && ly <= b
    } else {
        false
    }
}

impl AppState {
    pub fn classify_wheel_zone(&self, lx: f32, ly: f32, shift_down: bool) -> WheelZone {
        if self.lightbox_target.is_some() {
            if !self.text_preview.is_empty() {
                return WheelZone::ScrollLightbox;
            }
            return WheelZone::Ignore;
        }
        if self.notif_inbox_open {
            if point_in_opt_rect(self.notif_inbox_bounds_dip, lx, ly) {
                return WheelZone::ScrollNotifInbox;
            }
            return WheelZone::Ignore;
        }
        if self.app_volume_drawer_open
            && self.active_page == CarouselPage::Music
            && point_in_opt_rect(self.app_mixer_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollAppMixer;
        }
        if self.active_page == CarouselPage::Focus
            && point_in_opt_rect(self.focus_mixer_bounds_dip, lx, ly)
            && self.focus_mixer_max_scroll_x > 1.0
        {
            return WheelZone::ScrollFocusMixer;
        }
        if self.ai_show_model_menu && point_in_opt_rect(self.ai_model_menu_bounds_dip, lx, ly) {
            return WheelZone::ScrollModelMenu;
        }
        if self.active_page == CarouselPage::Ai
            && !shift_down
            && point_in_opt_rect(self.ai_scroll_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollAiChat;
        }
        if self.active_page == CarouselPage::Shelf
            && !shift_down
            && point_in_opt_rect(self.shelf_scroll_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollShelfList;
        }
        if self.active_page == CarouselPage::Widgets
            && !shift_down
            && self.widgets_max_scroll > 1.0
            && point_in_opt_rect(self.widgets_scroll_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollWidgets;
        }
        if self.active_page == CarouselPage::Calendar
            && !shift_down
            && self.calendar_agenda_max_scroll > 1.0
            && point_in_opt_rect(self.calendar_agenda_scroll_bounds_dip, lx, ly)
        {
            return WheelZone::ScrollCalendarAgenda;
        }
        let (pl, _pt, pw, ph) = self.last_pill_bounds;
        if self.active_page == CarouselPage::Music
            && self.config.lyrics_mode
            && !shift_down
            && self.lyrics_max_scroll > 1.0
            && lx >= (pl + pw * 0.44)
            && lx <= (pl + pw - 32.0)
            && ly >= 38.0
            && ly <= (ph - 26.0)
        {
            return WheelZone::ScrollLyrics;
        }
        WheelZone::SwitchTab
    }

    pub fn handle_dropped_files_at(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        paths: Vec<PathBuf>,
        client_dip: Option<(f32, f32)>,
    ) {
        let on_phone_target = self.drag_over_phone_drop
            || (self.lifecycle == NotchLifecycle::Expanded
                && self.active_page == CarouselPage::Shelf
                && self.shelf_mode == ShelfMode::Files
                && client_dip.is_some_and(|(dx, dy)| {
                    self.shelf_phone_drop_bounds_dip
                        .is_some_and(|(l, t, r, b)| dx >= l && dx <= r && dy >= t && dy <= b)
                }));
        self.drag_hover = false;
        self.drag_over_phone_drop = false;
        logger::event(&format!(
            "Dropped {} file(s) (phone_target={}): {:?}",
            paths.len(),
            on_phone_target,
            paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>()
        ));
        self.mascot_transfer_joy_until_ms = get_tick_ms() + 2_600;
        if on_phone_target {
            self.shelf.add_paths(paths.clone());
            self.drag_overlay_t.snap(0.0);
            if self.lifecycle == NotchLifecycle::Expanded {
                self.collapse_to_pill_at(get_tick_ms());
            }
            self.send_files_to_paired_phone(hwnd, paths);
            self.recompute_targets();
            self.dirty = true;
            return;
        }
        if self.lifecycle == NotchLifecycle::Expanded && self.active_page == CarouselPage::Ai {
            let mut ok_count = 0usize;
            let mut single_desc = None;
            let mut last_err = None;
            for p in &paths {
                let nid = self.next_attach_id();
                match load_universal_file(nid, p) {
                    Ok(att) => {
                        single_desc = Some(format!("Attached {} ({})", att.label, att.formatted_size()));
                        self.attach_universal(att);
                        ok_count += 1;
                    }
                    Err(e) => {
                        last_err = Some(e);
                    }
                }
            }
            if ok_count == 1 {
                if let Some(msg) = single_desc {
                    self.set_status(msg);
                }
            } else if ok_count > 1 {
                self.set_status(format!("Attached {ok_count} files to Gemini"));
            } else if let Some(err) = last_err {
                self.set_status(err);
            }
            self.recompute_targets();
            self.dirty = true;
            return;
        }
        let added = self.shelf.add_paths(paths);
        self.shelf_mode = ShelfMode::Files;
        self.seg_shelf_t.snap(0.0);
        self.shelf_drop_bounce_t.snap(0.72);
        self.shelf_drop_bounce_t.set_target(1.0);
        self.expand_page(CarouselPage::Shelf);
        if added > 0 {
            self.set_status(format!("Added {added} item(s) to Shelf (paths only)"));
        } else {
            self.set_status("Item(s) already in Shelf");
        }
    }
}
