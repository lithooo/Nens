use super::*;

pub(super) unsafe fn try_handle_input_msg(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    let res = match msg {
        WM_APP_OUTSIDE_CLICK => {
            with_ctx(|c| {
                if c.app.lifecycle == NotchLifecycle::Expanded
                    && !c.app.pinned
                    && !c.app.notch_resizing
                    && !snip::is_snip_active()
                {
                    c.app.collapse_from_outside_click();
                    c.focus_for_typing_opt(false, false);
                    c.sync_window_geometry();
                }
            });
            LRESULT(0)
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_ctx(|c| {
                c.app.monitors = enumerate_monitors();
                c.app.config.monitor_index = crate::win32::fullscreen::pick_non_excluded_monitor(
                    &c.app.monitors,
                    c.app.config.monitor_index,
                    &c.app.config.excluded_monitors,
                );
                c.app.monitor_candidate = None;
                c.app.display_refresh_hz = crate::win32::fullscreen::query_display_refresh_hz();
                c.app.recompute_targets();
                c.sync_window_geometry();
                // Moving onto a different-DPI monitor updates GetDpiForWindow; sync once more to guarantee crisp scale.
                c.sync_window_geometry();
                c.sync_fullscreen_visibility();
                settings_window::sync_monitors(&c.app.monitors);
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE => {
            with_ctx(|c| {
                c.process_clipboard_change(false);
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let drag_launch = with_ctx(|c| {
                if !c.mouse_tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut tme).is_ok() {
                        c.mouse_tracking = true;
                    }
                }
                if c.app.lifecycle == NotchLifecycle::Hidden {
                    // Never wake immediately inside WM_MOUSEMOVE: enforce thin-line dwell & drag-suppression
                    let x = x_px / c.app.dpi_scale;
                    let y = y_px / c.app.dpi_scale;
                    c.sync_click_through_logical(x, y);
                    c.app.cursor_pos = (x, y);
                    c.app.update_side_islands_cursor(x, y);
                    let new_hov = c
                        .app
                        .hit_targets
                        .iter()
                        .rev()
                        .find(|t| t.contains(x, y))
                        .filter(|t| !matches!(t.action, UiAction::NoOp))
                        .map(|t| t.control_id);
                    if new_hov != c.app.hovered_control_id {
                        c.app.hovered_control_id = new_hov;
                        c.app.dirty = true;
                    }
                    return None;
                }

                let x = x_px / c.app.dpi_scale;
                let y = y_px / c.app.dpi_scale;
                c.sync_click_through_logical(x, y);
                let lbtn_down = is_any_mouse_button_down();
                let inside_base = is_point_inside_base_notch(&c.app, x, y, lbtn_down);
                c.app.cursor_pos = (x, y);
                c.app.mouse_inside_notch = inside_base;
                if inside_base {
                    c.app.mouse_left_expanded_at = None;
                }
                c.app.mascot_eyes.last_activity_ms = get_tick_ms();
                c.app.update_side_islands_cursor(x, y);
                c.app.update_collapsed_hover_pull(x, y);
                if c.app.edge_pull_engaged || c.app.edge_approach_active {
                    c.app.dirty = true;
                }

                // Hover detection for bottom Morphing Liquid Icon Dock with 14px grace band & 180ms close-debounce
                let dock_hit = c.app.dock_bounds_dip.is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b);
                if dock_hit {
                    c.app.dock_leave_at_ms = None;
                    if !c.app.dock_hover {
                        c.app.dock_hover = true;
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    } else if c.app.dock_t.value > 0.02 {
                        c.app.dirty = true;
                    }
                } else if c.app.dock_hover {
                    if c.app.dock_leave_at_ms.is_none() {
                        c.app.dock_leave_at_ms = Some(get_tick_ms());
                        c.app.dirty = true;
                    }
                } else if c.app.dock_t.value > 0.02 {
                    c.app.dirty = true;
                }

                let spk_id = crate::app::action_control_id(&UiAction::ToggleVolumePopover);
                let over_vol_btn = c.app.hit_targets.iter().any(|t| t.control_id == spk_id && t.contains(x, y));
                let over_vol_pop = c.app.vol_popover_bounds_dip.is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b);
                let want_vol_hov = over_vol_btn || over_vol_pop;
                if want_vol_hov != c.app.vol_popover_hover {
                    c.app.vol_popover_hover = want_vol_hov;
                    c.app.recompute_targets();
                    c.app.dirty = true;
                }

                let new_hov = c
                    .app
                    .hit_targets
                    .iter()
                    .rev()
                    .find(|t| t.contains(x, y))
                    .filter(|t| !matches!(t.action, UiAction::NoOp))
                    .map(|t| t.control_id);
                if new_hov != c.app.hovered_control_id {
                    c.app.hovered_control_id = new_hov;
                    let gear_id = crate::app::action_control_id(&UiAction::OpenSettingsSection(
                        crate::win32::settings_window::SettingsSection::General,
                    ));
                    if new_hov == Some(gear_id)
                        && c.app.config.motion_preset != crate::config::MotionPreset::ReducedMotion
                    {
                        c.app.gear_nudge_spring.impulse(4.8);
                    }
                    c.app.dirty = true;
                }
                let new_shelf_hov = c
                    .app
                    .shelf_card_bounds_dip
                    .iter()
                    .rev()
                    .find(|&&(_, l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
                    .map(|&(k, ..)| k);
                if new_shelf_hov != c.app.hovered_shelf_key {
                    c.app.hovered_shelf_key = new_shelf_hov;
                    c.app.dirty = true;
                }
                let new_widget_hov = if c.app.lifecycle == NotchLifecycle::Expanded
                    && c.app.active_page == CarouselPage::Widgets
                {
                    c.app
                        .widget_slot_bounds_dip
                        .iter()
                        .rev()
                        .find(|&&(_, l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
                        .map(|&(id, ..)| id)
                } else {
                    None
                };
                if new_widget_hov != c.app.hovered_widget_id {
                    c.app.hovered_widget_id = new_widget_hov;
                    c.app.dirty = true;
                }
                if let Some(mut rz) = c.app.widget_resize {
                    rz.cur_x = x;
                    rz.cur_y = y;
                    let sc = c.app.effective_scale().max(0.5);
                    let (_, _, cell_w, cell_h, gap, cols) = c
                        .app
                        .widgets_grid_metrics
                        .unwrap_or((0.0, 0.0, 140.0, 96.0, 8.0, 3));
                    let dx_unscaled = (x - rz.start_x) / sc;
                    let dy_unscaled = (y - rz.start_y) / sc;
                    let target = crate::render::ui::widgets_page::compute_8dir_resize_target(
                        rz.axis,
                        rz.orig_col,
                        rz.orig_row,
                        rz.orig_span,
                        dx_unscaled,
                        dy_unscaled,
                        cell_w,
                        cell_h,
                        gap,
                        cols,
                        3,
                    );
                    if target.span != rz.preview_span
                        || target.col != rz.preview_col
                        || target.row != rz.preview_row
                    {
                        rz.preview_span = target.span;
                        rz.preview_col = target.col;
                        rz.preview_row = target.row;
                        rz.changed = true;
                        let bt_cnt = c.app.bt_battery_devices.len();
                        crate::render::ui::widgets_page::apply_widget_resize_anchor(
                            &mut c.app.config,
                            bt_cnt,
                            &rz.orig_order,
                            rz.id,
                            target,
                            cols,
                        );
                    }
                    c.app.widget_resize = Some(rz);
                    c.app.dirty = true;
                    return None;
                }
                if let Some(mut td) = c.app.tray_drag {
                    td.cur_x = x;
                    td.cur_y = y;
                    if !td.dragging && (x - td.start_x).hypot(y - td.start_y) >= 6.0 {
                        td.dragging = true;
                        c.app.pressed_control_id = None;
                        unsafe {
                            SetCapture(hwnd);
                        }
                    }
                    if td.dragging {
                        let in_grid = c
                            .app
                            .widgets_grid_bounds_dip
                            .is_some_and(|(l, t, r, b)| x >= l - 10.0 && x <= r + 10.0 && y >= t - 10.0 && y <= b + 10.0);
                        let (pl, pt, pw, ph) = c.app.last_pill_bounds;
                        let notch_top = c.app.notch_top_y_dip / c.app.effective_scale().max(0.5);
                        let in_body = x >= pl && x <= pl + pw && y >= notch_top && y <= notch_top + pt + ph;
                        td.over_grid = in_grid || in_body;
                        td.hover_target_id = if td.over_grid {
                            c.app
                                .widget_target_slot_bounds_dip
                                .iter()
                                .rev()
                                .find(|&&(_, l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
                                .map(|&(sid, ..)| sid)
                        } else {
                            None
                        };
                    }
                    c.app.tray_drag = Some(td);
                    c.app.dirty = true;
                    if td.dragging {
                        return None;
                    }
                }
                if let Some(mut wdrag) = c.app.widget_drag {
                    wdrag.cur_x = x;
                    wdrag.cur_y = y;
                    if !wdrag.dragging && (x - wdrag.start_x).hypot(y - wdrag.start_y) >= 7.0 {
                        wdrag.dragging = true;
                        wdrag.last_swap_pos = (x, y);
                        c.app.pressed_control_id = None;
                        unsafe {
                            SetCapture(hwnd);
                        }
                    }
                    if wdrag.dragging {
                        if c.app.widgets_customize_mode {
                            wdrag.outside_notch = false;
                            let in_tray = c.app.widget_tray_t.value > 0.25
                                && c.app.widget_tray_bounds_dip.is_some_and(|(tl, tt, tr, tb)| {
                                    x >= tl - 10.0 && x <= tr + 10.0 && y >= tt - 10.0 && y <= tb + 10.0
                                });
                            wdrag.over_tray = in_tray;
                            if !in_tray {
                                let target_id = c
                                    .app
                                    .widget_target_slot_bounds_dip
                                    .iter()
                                    .rev()
                                    .find(|&&(sid, l, t, r, b)| {
                                        sid != wdrag.id && x >= l && x <= r && y >= t && y <= b
                                    })
                                    .map(|&(sid, ..)| sid);
                                if let Some(sid) = target_id {
                                    if (x - wdrag.last_swap_pos.0).hypot(y - wdrag.last_swap_pos.1)
                                        >= 10.0
                                        && c.app.config.move_widget_slot_before(wdrag.id, sid)
                                    {
                                        wdrag.last_swap_pos = (x, y);
                                        wdrag.reordered = true;
                                    }
                                }
                            }
                        } else {
                            wdrag.over_tray = false;
                            let visible =
                                crate::render::ui::widgets_page::visible_docked_widgets(
                                    &c.app.config.widgets,
                                    c.app.bt_battery_devices.len(),
                                );
                            wdrag.hover_slot_idx = c
                                .app
                                .widget_slot_bounds_dip
                                .iter()
                                .enumerate()
                                .find(|&(_, &(sid, l, t, r, b))| {
                                    sid != wdrag.id && x >= l && x <= r && y >= t && y <= b
                                })
                                .and_then(|(_, &(sid, ..))| {
                                    visible.iter().position(|&v| v == sid)
                                });
                            let (pl, pt, pw, ph) = c.app.last_pill_bounds;
                            let notch_top =
                                c.app.notch_top_y_dip / c.app.effective_scale().max(0.5);
                            wdrag.outside_notch = x < pl - 18.0
                                || x > pl + pw + 18.0
                                || y < notch_top - 12.0
                                || y > notch_top + pt + ph + 16.0;
                        }
                    }
                    c.app.widget_drag = Some(wdrag);
                    c.app.dirty = true;
                    if wdrag.dragging {
                        return None;
                    }
                }
                let next_sb_hov = c
                    .app
                    .scrollbar_tracks
                    .iter()
                    .rev()
                    .find(|sb| sb.hit_contains(x, y))
                    .map(|sb| sb.id);
                if next_sb_hov != c.app.hovered_scrollbar {
                    c.app.hovered_scrollbar = next_sb_hov;
                    c.app.dirty = true;
                }
                if let Some((sb_id, grab_y)) = c.app.dragging_scrollbar {
                    if let Some(sb) = c.app.scrollbar_tracks.iter().find(|s| s.id == sb_id).copied() {
                        let next_scroll = sb.scroll_for_drag_y(y, grab_y);
                        c.app.set_scroll_offset(sb_id, next_scroll);
                    }
                    return None;
                }

                if c.app.lifecycle == NotchLifecycle::EyesPeek {
                    if !is_any_mouse_button_down() || c.app.drag_hover {
                        c.app.wake_collapsed();
                    }
                } else if !c.app.hovered {
                    c.app.hovered = true;
                    c.app.recompute_targets();
                    c.app.dirty = true;
                }

                if c.app.notch_resizing {
                    let mut pt = POINT::default();
                    let cur_y = if unsafe { GetCursorPos(&mut pt).is_ok() } {
                        pt.y as f32 / c.app.dpi_scale.max(1.0)
                    } else {
                        y
                    };
                    let dy = cur_y - c.app.notch_resize_start_y;
                    let eff_h = (c.app.notch_resize_start_h + dy).clamp(260.0, 424.0);
                    let next_preset = if eff_h < 314.0 {
                        ExpandedSizePreset::Compact
                    } else if eff_h < 372.0 {
                        ExpandedSizePreset::Standard
                    } else {
                        ExpandedSizePreset::Spacious
                    };
                    c.app.notch_resize_live_h = Some(eff_h);
                    c.app.notch_resize_preview_preset = Some(next_preset);
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.app.dirty = true;
                    return None;
                }

                if let Some((sx0, sy0, xf0, yp0, moved)) = c.island_dragging {
                    let mut pt = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut pt);
                    }
                    let dist = ((pt.x - sx0) as f32).hypot((pt.y - sy0) as f32);
                    if moved || dist > 5.0 {
                        let mon = c.app.active_monitor();
                        let scale = c.app.dpi_scale.max(1.0);
                        let mon_w = (mon.rect.right - mon.rect.left).max(400) as f32;
                        let mon_h = (mon.rect.bottom - mon.rect.top).max(300) as f32;
                        let win_w = (CANVAS_LOGICAL_W * scale).ceil();
                        let travel_w = (mon_w - win_w).max(1.0);
                        let next_xf = (xf0 + (pt.x - sx0) as f32 / travel_w).clamp(0.05, 0.95);
                        let next_yp = (yp0 + (pt.y - sy0) as f32 / scale).clamp(0.0, (mon_h / scale) - 90.0);
                        // Gentle magnetic snap back to top-center
                        let center_dx = (next_xf - 0.5) * travel_w;
                        let center_dy = (next_yp - c.app.config.top_offset_px).abs() * scale;
                        if center_dx.abs() < 28.0 && center_dy < 28.0 {
                            c.app.config.island_custom_x_frac = None;
                            c.app.config.island_custom_y_px = None;
                        } else {
                            c.app.config.island_custom_x_frac = Some(next_xf);
                            c.app.config.island_custom_y_px = Some(next_yp);
                        }
                        c.island_dragging = Some((sx0, sy0, xf0, yp0, true));
                        c.sync_window_geometry();
                        c.app.dirty = true;
                        return None;
                    }
                }

                if c.app.ai_editor.dragging && c.app.focused_field == FocusedField::AiPrompt {
                    if let Some(byte_pos) = c.hit_test_ai_editor(x, y) {
                        c.app.ai_editor.set_caret_from_click(byte_pos, true);
                        c.app.dirty = true;
                    }
                }

                if c.app.ai_snip_dragging {
                    if let Some((l, t, r, b)) = c.app.ai_snip_canvas_rect {
                        let nx = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
                        let ny = ((y - t) / (b - t).max(1.0)).clamp(0.0, 1.0);
                        if let Some(last) = c.app.ai_snip_annotations.last_mut() {
                            match last {
                                crate::app::SnipAnnotation::Freehand { pts, .. } => {
                                    let push = pts.last().is_none_or(|&(px, py)| {
                                        (px - nx).hypot(py - ny) >= 0.008
                                    });
                                    if push {
                                        pts.push((nx, ny));
                                    }
                                }
                                crate::app::SnipAnnotation::Arrow { end, .. } => {
                                    *end = (nx, ny);
                                }
                                crate::app::SnipAnnotation::BlurBox { x1, y1, .. } => {
                                    *x1 = nx;
                                    *y1 = ny;
                                }
                            }
                            c.app.dirty = true;
                        }
                    }
                }

                if c.app.ai_selecting {
                    if let Some((fb, fu)) = c.hit_test_ai_response(x, y) {
                        if let Some(ref mut sel) = c.app.ai_selection {
                            sel.focus_block = fb;
                            sel.focus_utf16 = fu;
                            c.app.dirty = true;
                        }
                    }
                }

                if c.app.lifecycle == NotchLifecycle::Expanded
                    && c.app.active_page == CarouselPage::Music
                    && !c.app.dragging_seek
                {
                    let next_hover = c
                        .app
                        .hit_targets
                        .iter()
                        .find(|h| h.seek_drag && h.contains(x, y))
                        .map(|h| ((x - h.x) / h.w.max(1.0)).clamp(0.0, 1.0));
                    if next_hover != c.app.media_scrub_hover_frac {
                        c.app.media_scrub_hover_frac = next_hover;
                        c.app.media_scrub_hover_x = x;
                        c.app.dirty = true;
                    } else if next_hover.is_some() && (c.app.media_scrub_hover_x - x).abs() > 1.0 {
                        c.app.media_scrub_hover_x = x;
                        c.app.dirty = true;
                    }
                } else if c.app.media_scrub_hover_frac.take().is_some() {
                    c.app.dirty = true;
                }

                if let Some(snd) = c.dragging_focus_mix_sound {
                    if let Some(t) = c
                        .app
                        .hit_targets
                        .iter()
                        .find(|h| h.focus_mix_vol_sound == Some(snd))
                    {
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.app.config.focus_mixer_volumes[snd.index()] = ratio;
                        c.app.focus_sounds.set_mix(
                            &c.app.config.focus_mixer_active,
                            &c.app.config.focus_mixer_volumes,
                        );
                        c.app.dirty = true;
                    }
                }

                if let Some(pid) = c.dragging_app_vol_pid {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.app_vol_pid == Some(pid)) {
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        let pct = (ratio * 100.0).round() as u32;
                        if let Ok((actual_v, actual_m)) =
                            crate::widgets::audio_power::set_app_audio_volume(pid, Some(pct), Some(false))
                        {
                            if let Some(ses) = c.app.app_audio_sessions.iter_mut().find(|a| a.pid == pid) {
                                ses.volume_pct = actual_v;
                                ses.muted = actual_m;
                            }
                        }
                        c.app.dirty = true;
                    }
                }

                if c.app.dragging_volume {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.volume_drag) {
                        let raw = (x - t.x) / t.w.max(1.0);
                        c.app.vol_rubber_band = if raw < 0.0 {
                            (raw * 0.25).max(-0.14)
                        } else if raw > 1.0 {
                            ((raw - 1.0) * 0.25).min(0.14)
                        } else {
                            0.0
                        };
                        c.handle_action(UiAction::SetVolumeRatio(raw.clamp(0.0, 1.0)));
                    }
                }

                if c.app.dragging_seek {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.seek_drag) {
                        let raw = (x - t.x) / t.w.max(1.0);
                        c.app.seek_rubber_band = if raw < 0.0 {
                            (raw * 0.25).max(-0.14)
                        } else if raw > 1.0 {
                            ((raw - 1.0) * 0.25).min(0.14)
                        } else {
                            0.0
                        };
                        let ratio = raw.clamp(0.0, 1.0);
                        c.app.seek_preview_ratio = Some(ratio);
                        c.app.dirty = true;
                    }
                }

                if c.app.dragging_preview_seek {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.preview_seek_drag) {
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::LightboxPreviewSeekRatio(ratio));
                    }
                }

                if c.app.dragging_preview_vol {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.preview_vol_drag) {
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::LightboxPreviewVolRatio(ratio));
                    }
                }

                if c.app.dragging_focus_vol {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.focus_vol_drag) {
                        let raw = (x - t.x) / t.w.max(1.0);
                        c.app.focus_vol_rubber_band = if raw < 0.0 {
                            (raw * 0.25).max(-0.14)
                        } else if raw > 1.0 {
                            ((raw - 1.0) * 0.25).min(0.14)
                        } else {
                            0.0
                        };
                        c.handle_action(UiAction::FocusSetVolume(raw.clamp(0.0, 1.0)));
                    }
                }

                if let Some(vid) = c.app.dragging_voice_scrub_id {
                    if let Some(t) = c.app.hit_targets.iter().find(|h| h.voice_scrub_id == Some(vid)) {
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::NotifInboxScrubVoice(vid, ratio));
                    }
                }

                if let Some((cid, sx, sy, is_shelf)) = c.app.swipe_card_drag {
                    let dx = x - sx;
                    let dy = y - sy;
                    if dx.abs() > 8.0 && dx.abs() > dy.abs() * 0.9 {
                        c.app.swipe_card_offsets.insert(cid, dx.clamp(-180.0, 180.0));
                        c.app.dirty = true;
                    } else if dx.abs() <= 8.0 && !is_shelf {
                        c.app.swipe_card_offsets.remove(&cid);
                    }
                }

                if let Some((idx, sx, sy)) = c.app.pressed_shelf_drag {
                    if (x - sx).hypot(y - sy) >= 6.0 {
                        c.app.pressed_shelf_drag = None;
                        if let Some(dragged) = c.app.shelf.items.get(idx).map(|item| item.path.clone()) {
                            if c.app.shelf_selected_paths.iter().any(|p| p == &dragged)
                                && c.app.shelf_selected_paths.len() > 1
                            {
                                let all: Vec<std::path::PathBuf> = c
                                    .app
                                    .shelf_selected_paths
                                    .iter()
                                    .filter(|p| p.exists())
                                    .cloned()
                                    .collect();
                                if !all.is_empty() {
                                    return Some(all);
                                }
                            }
                            return Some(vec![dragged]);
                        }
                        return None;
                    }
                }
                if let Some((pid, pname, sx, sy)) = c.app.pressed_phone_photo_drag.clone() {
                    if (x - sx).hypot(y - sy) >= 6.0 {
                        c.app.pressed_phone_photo_drag = None;
                        if let Some(dev) = c.app.config.phone_drop.paired_device.clone() {
                            let tok = c.app.config.phone_drop.pair_token.clone();
                            if let Ok(path) = download_phone_photo_cached(&dev, &tok, pid, &pname) {
                                return Some(vec![path]);
                            }
                        }
                    }
                }
                None
            })
            .flatten();

            if let Some(paths) = drag_launch {
                begin_file_drag_out(paths);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with_ctx(|c| {
                c.mouse_tracking = false;
                c.app.mouse_inside_notch = false;
                c.app.hovered = false;
                c.app.dock_hover = false;
                c.app.vol_popover_hover = false;
                c.app.vol_popover_open = false;
                c.app.hover_edge_pull_x.set_target(0.0);
                c.app.hover_edge_pull_y.set_target(0.0);
                if !c.app.edge_pull_engaged {
                    c.app.release_edge_pull(true);
                }
                c.app.hovered_control_id = None;
                c.app.hovered_shelf_key = None;
                c.app.hovered_scrollbar = None;
                c.app.pressed_control_id = None;
                c.app.dragging_volume = false;
                c.app.dragging_seek = false;
                c.app.dragging_preview_seek = false;
                c.app.dragging_preview_vol = false;
                c.app.dragging_focus_vol = false;
                c.app.dragging_scrollbar = None;
                c.dragging_focus_mix_sound = None;
                c.dragging_app_vol_pid = None;
                c.app.ai_selecting = false;
                c.app.ai_snip_dragging = false;
                c.app.media_scrub_hover_frac = None;
                c.app.seek_preview_ratio = None;
                c.app.pressed_shelf_drag = None;
                c.app.pressed_phone_photo_drag = None;
                c.app.dragging_voice_scrub_id = None;
                if let Some((cid, _, _, _)) = c.app.swipe_card_drag.take() {
                    c.app.swipe_card_offsets.remove(&cid);
                }
                c.app.cursor_pos = (-1.0, -1.0);
                c.sync_click_through_logical(-1.0, -1.0);
                c.app.recompute_targets();
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                let cursor_kind = with_ctx(|c| {
                    let (x, y) = c.app.cursor_pos;
                    resolve_cursor_for_point(&c.app, x, y)
                })
                .unwrap_or(NotchCursorKind::Arrow);
                let id = match cursor_kind {
                    NotchCursorKind::SizeWE => IDC_SIZEWE,
                    NotchCursorKind::SizeNS => IDC_SIZENS,
                    NotchCursorKind::SizeNWSE => IDC_SIZENWSE,
                    NotchCursorKind::SizeNESW => IDC_SIZENESW,
                    NotchCursorKind::SizeAll => IDC_SIZEALL,
                    NotchCursorKind::IBeam => IDC_IBEAM,
                    NotchCursorKind::Hand => IDC_HAND,
                    NotchCursorKind::Arrow => IDC_ARROW,
                };
                if let Ok(hcur) = LoadCursorW(None, id) {
                    SetCursor(Some(hcur));
                    return Some(LRESULT(1));
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_ctx(|c| {
                let x = x_px / c.app.dpi_scale;
                let y = y_px / c.app.dpi_scale;
                c.app.cursor_pos = (x, y);
                c.app.mouse_inside_notch = true;
                c.app.trigger_press_recoil(x, y);

                if c.app.lifecycle == NotchLifecycle::Expanded
                    && c.app.resize_grip_bounds_dip.is_some_and(|(l, t, r, b)| {
                        x >= l && x <= r && y >= t && y <= b
                    })
                {
                    let mut pt = POINT::default();
                    let start_y = if unsafe { GetCursorPos(&mut pt).is_ok() } {
                        pt.y as f32 / c.app.dpi_scale.max(1.0)
                    } else {
                        y
                    };
                    let start_h = (c.app.pill_h.value / c.app.effective_scale().max(0.5))
                        .clamp(260.0, 424.0);
                    c.app.notch_resizing = true;
                    c.app.notch_resize_start_y = start_y;
                    c.app.notch_resize_start_h = start_h;
                    c.app.notch_resize_live_h = Some(start_h);
                    c.app.notch_resize_preview_preset = Some(c.app.config.expanded_size_preset);
                    c.app.hover_edge_pull_x.set_target(0.0);
                    c.app.hover_edge_pull_y.set_target(0.0);
                    c.app.edge_bulge_x.set_target(0.0);
                    c.app.edge_bulge_y.set_target(0.0);
                    unsafe {
                        SetCapture(hwnd);
                    }
                    c.app.dirty = true;
                    return;
                }

                if let Some(sb) = c
                    .app
                    .scrollbar_tracks
                    .iter()
                    .rev()
                    .find(|sb| sb.hit_contains(x, y))
                    .copied()
                {
                    let (ty, th, _) = sb.thumb_metrics();
                    let grab_y = if y >= ty && y <= ty + th { y - ty } else { th * 0.5 };
                    let next_scroll = sb.scroll_for_drag_y(y, grab_y);
                    c.app.set_scroll_offset(sb.id, next_scroll);
                    c.app.dragging_scrollbar = Some((sb.id, grab_y));
                    unsafe {
                        SetCapture(hwnd);
                    }
                    c.app.dirty = true;
                    return;
                }

                // Check Edit Mode Side OLED Widget Tray cards first (Tray -> Grid drag or tap to add)
                if c.app.widget_tray_t.value > 0.5 && c.app.widgets_customize_mode {
                    if let Some((wid, ..)) = c
                        .app
                        .widget_tray_card_bounds_dip
                        .iter()
                        .rev()
                        .find(|&&(_, l, t2, r, b)| x >= l && x <= r && y >= t2 && y <= b)
                        .copied()
                    {
                        c.app.tray_drag = Some(crate::app::TrayWidgetDragState {
                            id: wid,
                            start_x: x,
                            start_y: y,
                            cur_x: x,
                            cur_y: y,
                            dragging: false,
                            over_grid: false,
                            hover_target_id: None,
                        });
                        c.app.dirty = true;
                        return;
                    }
                }

                let in_widgets_hdr = is_in_widgets_sticky_header(&c.app, x, y);
                if c.app.lifecycle == NotchLifecycle::Expanded
                    && c.app.active_page == CarouselPage::Widgets
                    && c.app.widgets_customize_mode
                    && !in_widgets_hdr
                {
                    if let Some((wid, axis, ..)) = c
                        .app
                        .widget_resize_handles_dip
                        .iter()
                        .rev()
                        .find(|&&(_, _, l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
                        .copied()
                    {
                        let orig_span = c.app.config.widget_slot(wid).effective_span();
                        let (orig_col, orig_row) = c
                            .app
                            .widget_slot_grid_coords
                            .iter()
                            .find(|&&(sid, ..)| sid == wid)
                            .map(|&(_, col, row)| (col, row))
                            .unwrap_or((0, 0));
                        c.app.config.normalize_widgets();
                        let mut orig_order = crate::config::WidgetId::ALL;
                        for (idx, w) in c.app.config.widgets.iter().take(crate::config::WidgetId::ALL.len()).enumerate() {
                            orig_order[idx] = w.id;
                        }
                        let orig_rect_dip = c
                            .app
                            .widget_target_slot_bounds_dip
                            .iter()
                            .find(|&&(sid, ..)| sid == wid)
                            .or_else(|| {
                                c.app
                                    .widget_slot_bounds_dip
                                    .iter()
                                    .find(|&&(sid, ..)| sid == wid)
                            })
                            .map(|&(_, l, t, r, b)| (l, t, r, b))
                            .unwrap_or((x - 70.0, y - 48.0, x + 70.0, y + 48.0));
                        c.app.widget_resize = Some(crate::app::WidgetResizeState {
                            id: wid,
                            axis,
                            start_x: x,
                            start_y: y,
                            cur_x: x,
                            cur_y: y,
                            orig_col,
                            orig_row,
                            orig_span,
                            preview_col: orig_col,
                            preview_row: orig_row,
                            preview_span: orig_span,
                            orig_order,
                            orig_rect_dip,
                            changed: false,
                        });
                        unsafe {
                            SetCapture(hwnd);
                        }
                        c.app.dirty = true;
                        return;
                    }
                    if let Some((wid, ..)) = c
                        .app
                        .widget_slot_bounds_dip
                        .iter()
                        .rev()
                        .find(|&&(_, l, t2, r, b)| x >= l && x <= r && y >= t2 && y <= b)
                        .copied()
                    {
                        c.app.widget_drag = Some(crate::app::WidgetDragState {
                            id: wid,
                            start_x: x,
                            start_y: y,
                            cur_x: x,
                            cur_y: y,
                            last_swap_pos: (x, y),
                            dragging: false,
                            reordered: false,
                            hover_slot_idx: None,
                            outside_notch: false,
                            over_tray: false,
                        });
                        return;
                    }
                }

                if let Some(t) = c.app.hit_targets.iter().rev().find(|t| t.contains(x, y)).cloned()
                {
                    if c.app.lifecycle == NotchLifecycle::Expanded
                        && c.app.active_page == CarouselPage::Widgets
                        && !in_widgets_hdr
                        && !matches!(t.action, UiAction::WidgetDetach(_))
                    {
                        if let Some((wid, ..)) = c
                            .app
                            .widget_slot_bounds_dip
                            .iter()
                            .rev()
                            .find(|&&(_, l, t2, r, b)| x >= l && x <= r && y >= t2 && y <= b)
                            .copied()
                        {
                            c.app.widget_drag = Some(crate::app::WidgetDragState {
                                id: wid,
                                start_x: x,
                                start_y: y,
                                cur_x: x,
                                cur_y: y,
                                last_swap_pos: (x, y),
                                dragging: false,
                                reordered: false,
                                hover_slot_idx: None,
                                outside_notch: false,
                                over_tray: false,
                            });
                        }
                    }
                    if !matches!(t.action, UiAction::NoOp) {
                        c.app.pressed_control_id = Some(t.control_id);
                        c.app.dirty = true;
                    }
                    if matches!(t.action, UiAction::AiFocusPrompt) {
                        let shift = unsafe { (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };
                        c.app.focused_field = FocusedField::AiPrompt;
                        c.app.single_line_select_all = false;
                        if let Some(bp) = c.hit_test_ai_editor(x, y) {
                            c.app.ai_editor.set_caret_from_click(bp, shift);
                        }
                        c.app.ai_editor.dragging = true;
                        c.focus_for_typing(true);
                        return;
                    }
                    if matches!(
                        t.action,
                        UiAction::ClipFocusSearch
                            | UiAction::NotificationStartReply
                            | UiAction::PhoneNotifStartReply
                            | UiAction::NotifInboxOpenReply(_)
                            | UiAction::NotifInboxFocusReply(_)
                            | UiAction::FocusCustomDurationFocus
                            | UiAction::NotesFocusTodoInput
                            | UiAction::NotesFocusQuickNote
                            | UiAction::CalendarFocusField(_)
                            | UiAction::CalendarOpenNewForm
                            | UiAction::CalendarEditLocal(_)
                    ) {
                        c.app.single_line_select_all = false;
                        c.focus_for_typing(true);
                    }
                    if t.volume_drag {
                        c.app.dragging_volume = true;
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::SetVolumeRatio(ratio));
                        return;
                    }
                    if t.seek_drag {
                        c.app.dragging_seek = true;
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.app.seek_preview_ratio = Some(ratio);
                        c.app.dirty = true;
                        return;
                    }
                    if t.preview_seek_drag {
                        c.app.dragging_preview_seek = true;
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::LightboxPreviewSeekRatio(ratio));
                        return;
                    }
                    if t.preview_vol_drag {
                        c.app.dragging_preview_vol = true;
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::LightboxPreviewVolRatio(ratio));
                        return;
                    }
                    if t.focus_vol_drag {
                        c.app.dragging_focus_vol = true;
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::FocusSetVolume(ratio));
                        return;
                    }
                    if let Some(snd) = t.focus_mix_vol_sound {
                        c.dragging_focus_mix_sound = Some(snd);
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.app.config.focus_mixer_volumes[snd.index()] = ratio;
                        c.app.sync_focus_sound_mix();
                        c.app.dirty = true;
                        return;
                    }
                    if let Some(pid) = t.app_vol_pid {
                        c.dragging_app_vol_pid = Some(pid);
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        let pct = (ratio * 100.0).round() as u32;
                        if let Ok((v, m)) =
                            crate::widgets::audio_power::set_app_audio_volume(pid, Some(pct), Some(false))
                        {
                            if let Some(ses) = c.app.app_audio_sessions.iter_mut().find(|a| a.pid == pid) {
                                ses.volume_pct = v;
                                ses.muted = m;
                            }
                        }
                        c.app.dirty = true;
                        return;
                    }
                    if let Some(vid) = t.voice_scrub_id {
                        c.app.dragging_voice_scrub_id = Some(vid);
                        let ratio = ((x - t.x) / t.w.max(1.0)).clamp(0.0, 1.0);
                        c.handle_action(UiAction::NotifInboxScrubVoice(vid, ratio));
                        return;
                    }
                    if let Some((cid, is_shelf)) = t.swipe_dismiss_id {
                        c.app.swipe_card_drag = Some((cid, x, y, is_shelf));
                        return;
                    }
                    if let Some(idx) = t.shelf_drag_index {
                        c.app.pressed_shelf_drag = Some((idx, x, y));
                        return;
                    }
                    if let Some(pid) = t.phone_photo_drag_id {
                        let pname = c
                            .app
                            .phone_gallery_items
                            .iter()
                            .find(|p| p.id == pid)
                            .map(|p| p.name.clone())
                            .unwrap_or_else(|| format!("photo_{pid}.jpg"));
                        c.app.pressed_phone_photo_drag = Some((pid, pname, x, y));
                        return;
                    }
                    c.app.ai_ctx_menu_pt = None;
                } else {
                    c.app.ai_ctx_menu_pt = None;
                    if c.app.lifecycle == NotchLifecycle::Expanded
                        && c.app.active_page == CarouselPage::Ai
                        && c.app.ai_snip_annotate_open
                    {
                        if let Some((l, t, r, b)) = c.app.ai_snip_canvas_rect {
                            if x >= l && x <= r && y >= t && y <= b {
                                let nx = ((x - l) / (r - l).max(1.0)).clamp(0.0, 1.0);
                                let ny = ((y - t) / (b - t).max(1.0)).clamp(0.0, 1.0);
                                let ann = match c.app.ai_snip_tool {
                                    crate::app::SnipAnnotTool::PenRed
                                    | crate::app::SnipAnnotTool::PenAmber
                                    | crate::app::SnipAnnotTool::Highlight => {
                                        crate::app::SnipAnnotation::Freehand {
                                            tool: c.app.ai_snip_tool,
                                            pts: vec![(nx, ny)],
                                        }
                                    }
                                    crate::app::SnipAnnotTool::Arrow => {
                                        crate::app::SnipAnnotation::Arrow {
                                            start: (nx, ny),
                                            end: (nx, ny),
                                        }
                                    }
                                    crate::app::SnipAnnotTool::Blur => {
                                        crate::app::SnipAnnotation::BlurBox {
                                            x0: nx,
                                            y0: ny,
                                            x1: nx,
                                            y1: ny,
                                        }
                                    }
                                };
                                c.app.ai_snip_annotations.push(ann);
                                c.app.ai_snip_dragging = true;
                                c.app.dirty = true;
                                return;
                            }
                        }
                    }
                    if c.app.lifecycle == NotchLifecycle::Expanded
                        && c.app.active_page == CarouselPage::Ai
                        && c.app.ai_scroll_bounds_dip.is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
                    {
                        if let Some((ab, au)) = c.hit_test_ai_response(x, y) {
                            c.app.ai_selecting = true;
                            c.app.ai_selection = Some(AiTextSelection {
                                anchor_block: ab,
                                anchor_utf16: au,
                                focus_block: ab,
                                focus_utf16: au,
                            });
                            c.app.dirty = true;
                            return;
                        }
                    } else if c.app.ai_selection.take().is_some() {
                        c.app.dirty = true;
                    }
                    if c.app.lifecycle == NotchLifecycle::Expanded
                        && c.app.active_page == CarouselPage::Widgets
                        && !in_widgets_hdr
                    {
                        if let Some((wid, ..)) = c
                            .app
                            .widget_slot_bounds_dip
                            .iter()
                            .rev()
                            .find(|&&(_, l, t2, r, b)| x >= l && x <= r && y >= t2 && y <= b)
                            .copied()
                        {
                            c.app.widget_drag = Some(crate::app::WidgetDragState {
                                id: wid,
                                start_x: x,
                                start_y: y,
                                cur_x: x,
                                cur_y: y,
                                last_swap_pos: (x, y),
                                dragging: false,
                                reordered: false,
                                hover_slot_idx: None,
                                outside_notch: false,
                                over_tray: false,
                            });
                            return;
                        }
                    }
                    if c.app.config.shape_mode.is_floating()
                        && c.app.lifecycle != NotchLifecycle::Hidden
                    {
                        let (bx, _by, bw, bh) = c.app.last_pill_bounds;
                        let top_dip = c.app.notch_top_y_dip / c.app.effective_scale().max(0.5);
                        if x >= bx && x <= bx + bw && y >= top_dip && y <= top_dip + bh {
                            let mut pt = POINT::default();
                            unsafe {
                                let _ = GetCursorPos(&mut pt);
                            }
                            let xf = c.app.config.island_custom_x_frac.unwrap_or(0.5);
                            let yp = c.app.config.island_custom_y_px.unwrap_or(c.app.config.top_offset_px);
                            c.island_dragging = Some((pt.x, pt.y, xf, yp, false));
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_ctx(|c| {
                if c.suppress_lbuttonup {
                    c.suppress_lbuttonup = false;
                    return;
                }
                c.app.ai_editor.dragging = false;
                if c.app.dragging_scrollbar.take().is_some() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    c.app.dirty = true;
                    return;
                }
                if c.app.notch_resizing {
                    c.app.notch_resizing = false;
                    c.app.notch_resize_live_h = None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if let Some(p) = c.app.notch_resize_preview_preset.take() {
                        c.app.config.expanded_size_preset = p;
                        c.app.config.expanded_width_override = 0.0;
                        c.app.config.expanded_height_override = 0.0;
                        let _ = crate::config::save_config(&c.app.config);
                        let lbl = match p {
                            ExpandedSizePreset::Compact => "Compact",
                            ExpandedSizePreset::Standard => "Standard",
                            ExpandedSizePreset::Spacious => "Wide",
                        };
                        c.app.set_status(format!("Notch Size: {lbl}"));
                        c.app.recompute_targets();
                        c.sync_window_geometry();
                        c.app.dirty = true;
                    }
                    return;
                }
                if let Some((_, _, _, _, moved)) = c.island_dragging.take() {
                    if moved {
                        let _ = crate::config::save_config(&c.app.config);
                        return;
                    }
                }
                let x = x_px / c.app.dpi_scale;
                let y = y_px / c.app.dpi_scale;
                if c.app.pressed_control_id.take().is_some() {
                    c.app.dirty = true;
                }
                c.app.dragging_volume = false;
                c.app.dragging_preview_vol = false;
                if c.app.dragging_focus_vol {
                    c.app.dragging_focus_vol = false;
                    let _ = crate::config::save_config(&c.app.config);
                }
                if c.dragging_focus_mix_sound.take().is_some() {
                    let _ = crate::config::save_config(&c.app.config);
                    c.app.sync_remote_pc_status();
                }
                c.dragging_app_vol_pid = None;
                if c.app.ai_snip_dragging {
                    c.app.ai_snip_dragging = false;
                    c.app.dirty = true;
                    return;
                }
                if c.app.ai_selecting {
                    c.app.ai_selecting = false;
                    if let Some(sel) = c.app.ai_selection {
                        if sel.anchor_block == sel.focus_block && sel.anchor_utf16 == sel.focus_utf16 {
                            c.app.ai_selection = None;
                        }
                    }
                    c.app.dirty = true;
                    return;
                }
                if c.app.dragging_preview_seek {
                    c.app.dragging_preview_seek = false;
                    return;
                }
                if c.app.dragging_seek {
                    c.app.dragging_seek = false;
                    let ratio = c.app.seek_preview_ratio.take().unwrap_or(0.0);
                    c.handle_action(UiAction::MediaSeekRatio(ratio));
                    return;
                }
                if c.app.dragging_voice_scrub_id.take().is_some() {
                    return;
                }
                if let Some(rz) = c.app.widget_resize.take() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if rz.changed {
                        crate::config::request_debounced_config_save(&c.app.config, 350);
                        c.app.set_status(&format!(
                            "{} resized to {}",
                            rz.id.label(),
                            rz.preview_span.label()
                        ));
                    }
                    c.app.dirty = true;
                    return;
                }
                if let Some(td) = c.app.tray_drag.take() {
                    if td.dragging {
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                    }
                    if td.over_grid || !td.dragging {
                        let slot = c.app.config.widget_slot_mut(td.id);
                        slot.enabled = true;
                        slot.detached = false;
                        slot.floating_x = None;
                        slot.floating_y = None;
                        if let Some(target_id) = td.hover_target_id {
                            let _ = c.app.config.move_widget_slot_before(td.id, target_id);
                        }
                        c.app.widget_pop_in_id = Some(td.id);
                        crate::config::request_debounced_config_save(&c.app.config, 350);
                        if td.id == crate::config::WidgetId::LiveTicker
                            && crate::widgets::live_ticker::is_live_ticker_polling_allowed(&c.app.config)
                        {
                            c.app.live_ticker_last_poll_ms = get_tick_ms();
                            let query = crate::widgets::live_ticker::LiveTickerQuery::from_config(&c.app.config);
                            crate::widgets::live_ticker::spawn_live_ticker_fetch(
                                c.hwnd.0 as usize,
                                query,
                                c.app.live_ticker.clone(),
                            );
                        }
                        c.push_telemetry_demand();
                        c.app.set_status(format!("{} added to grid", td.id.short_label()));
                    }
                    c.app.dirty = true;
                    return;
                }
                if let Some(wdrag) = c.app.widget_drag.take() {
                    if wdrag.dragging {
                        unsafe {
                            let _ = ReleaseCapture();
                        }
                        if c.app.widgets_customize_mode {
                            if wdrag.over_tray {
                                let slot = c.app.config.widget_slot_mut(wdrag.id);
                                slot.enabled = false;
                                slot.detached = false;
                                slot.floating_x = None;
                                slot.floating_y = None;
                                if wdrag.id == crate::config::WidgetId::LiveTicker {
                                    c.app.live_ticker = None;
                                }
                                crate::config::request_debounced_config_save(&c.app.config, 350);
                                crate::win32::floating_widget::sync_floating_widgets(c.hwnd, &c.app);
                                c.push_telemetry_demand();
                                c.app.set_status(format!("{} moved to Widget Tray", wdrag.id.short_label()));
                            } else if wdrag.reordered {
                                crate::config::request_debounced_config_save(&c.app.config, 350);
                                c.app.set_status("Widget grid updated");
                            }
                        } else if wdrag.outside_notch {
                            let mut pt = POINT::default();
                            unsafe {
                                let _ = GetCursorPos(&mut pt);
                            }
                            let slot = c.app.config.widget_slot_mut(wdrag.id);
                            slot.floating_x = Some(pt.x - 110);
                            slot.floating_y = Some(pt.y - 54);
                            c.handle_action(UiAction::WidgetDetach(wdrag.id));
                        } else if let Some(target_idx) = wdrag.hover_slot_idx {
                            let visible = crate::render::ui::widgets_page::visible_docked_widgets(
                                &c.app.config.widgets,
                                c.app.bt_battery_devices.len(),
                            );
                            if let Some(&target_id) = visible.get(target_idx) {
                                if c.app.config.swap_widget_slots(wdrag.id, target_id) {
                                    crate::config::request_debounced_config_save(
                                        &c.app.config,
                                        350,
                                    );
                                    c.app.set_status("Widget grid updated");
                                }
                            }
                        }
                        c.app.dirty = true;
                        return;
                    }
                }
                if let Some((cid, sx, _sy, is_shelf)) = c.app.swipe_card_drag.take() {
                    let dx = x - sx;
                    c.app.swipe_card_offsets.remove(&cid);
                    if dx.abs() >= 64.0 {
                        if is_shelf {
                            c.handle_action(UiAction::ClipRemove(cid));
                        } else {
                            c.handle_action(UiAction::NotifInboxDismiss(cid));
                        }
                        return;
                    }
                    c.app.dirty = true;
                }
                let pressed_idx = c.app.pressed_shelf_drag.take().map(|v| v.0);
                c.app.pressed_phone_photo_drag = None;

                if let Some(sb) = c
                    .app
                    .scrollbar_tracks
                    .iter()
                    .rev()
                    .find(|sb| sb.hit_contains(x, y))
                    .copied()
                {
                    let (ty, th, _) = sb.thumb_metrics();
                    let grab_y = if y >= ty && y <= ty + th { y - ty } else { th * 0.5 };
                    let next_scroll = sb.scroll_for_drag_y(y, grab_y);
                    c.app.set_scroll_offset(sb.id, next_scroll);
                    c.app.dragging_scrollbar = Some((sb.id, grab_y));
                    unsafe {
                        SetCapture(hwnd);
                    }
                    c.app.dirty = true;
                    return;
                }

                if let Some(t) = c.app.hit_targets.iter().rev().find(|t| t.contains(x, y)).cloned()
                {
                    let ctrl_held = unsafe {
                        (windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(
                            windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL.0 as i32,
                        ) as u16
                            & 0x8000)
                            != 0
                    };
                    if ctrl_held {
                        if let UiAction::ShelfSelect(idx) = t.action {
                            let path_opt = match c.app.shelf_mode {
                                crate::app::ShelfMode::Files => c.app.shelf.items.get(idx).map(|it| it.path.clone()),
                                crate::app::ShelfMode::Phone => c.app.phone_received_items.get(idx).map(|it| it.path.clone()),
                                crate::app::ShelfMode::Clipboard => None,
                            };
                            if let Some(path) = path_opt {
                                c.handle_action(UiAction::ShelfToggleSelectPath(path));
                                return;
                            }
                        }
                    }
                    if matches!(t.action, UiAction::NoOp) {
                        if c.app.vol_popover_open {
                            c.app.vol_popover_open = false;
                            c.app.recompute_targets();
                            c.app.dirty = true;
                        }
                        if c.app.focused_field != FocusedField::None {
                            c.app.focused_field = FocusedField::None;
                            c.focus_for_typing(false);
                            c.app.dirty = true;
                        }
                        return;
                    }
                    logger::event(&format!(
                        "Mouse click LBUTTONUP at ({x:.1}, {y:.1}) -> {:?}",
                        t.action
                    ));
                    let is_vol_act = matches!(
                        t.action,
                        UiAction::ToggleVolumePopover | UiAction::ToggleMute | UiAction::SetVolumeRatio(_)
                    );
                    if !t.volume_drag && !t.seek_drag && !t.preview_seek_drag && !t.preview_vol_drag && !t.focus_vol_drag && t.focus_mix_vol_sound.is_none() && t.app_vol_pid.is_none() && t.voice_scrub_id.is_none() {
                        let keep_focus = matches!(
                            t.action,
                            UiAction::AiFocusPrompt
                                | UiAction::ClipFocusSearch
                                | UiAction::NotificationStartReply
                                | UiAction::PhoneNotifStartReply
                                | UiAction::NotifInboxOpenReply(_)
                                | UiAction::NotifInboxFocusReply(_)
                                | UiAction::FocusCustomDurationFocus
                                | UiAction::NotesFocusTodoInput
                                | UiAction::NotesFocusQuickNote
                                | UiAction::CalendarFocusField(_)
                                | UiAction::CalendarOpenNewForm
                                | UiAction::CalendarEditLocal(_)
                                | UiAction::CommandPaletteOpen
                                | UiAction::ClipboardOpenQrGenerator
                                | UiAction::ClipboardQrToggleWifiMode
                                | UiAction::ClipboardQrFocusField(_)
                        );
                        if !keep_focus {
                            c.app.focused_field = FocusedField::None;
                        }
                        // Allow normal click on Shelf card (when not dragged) to open
                        let act = if pressed_idx.is_some() && t.shelf_drag_index == pressed_idx {
                            t.action
                        } else {
                            t.action
                        };
                        c.handle_action(act);
                    }
                    if c.app.vol_popover_open && !is_vol_act {
                        c.app.vol_popover_open = false;
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }
                } else {
                    if c.app.vol_popover_open {
                        c.app.vol_popover_open = false;
                        c.app.recompute_targets();
                        c.app.dirty = true;
                    }
                    if c.app.focused_field != FocusedField::None {
                        c.app.focused_field = FocusedField::None;
                        c.focus_for_typing(false);
                        c.app.dirty = true;
                    }
                    logger::event(&format!(
                        "Mouse click LBUTTONUP at ({x:.1}, {y:.1}) -> no hit target (count={})",
                        c.app.hit_targets.len()
                    ));
                }
            });
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            with_ctx(|c| {
                if c.app.dragging_scrollbar.take().is_some()
                    || c.app.widget_drag.take().is_some()
                    || c.app.tray_drag.take().is_some()
                {
                    c.app.dirty = true;
                }
                if let Some(rz) = c.app.widget_resize.take() {
                    if rz.changed {
                        let mut restored = Vec::with_capacity(8);
                        for &oid in &rz.orig_order {
                            restored.push(c.app.config.widget_slot(oid));
                        }
                        c.app.config.widgets = restored;
                        c.app.config.widget_slot_mut(rz.id).span = Some(rz.orig_span);
                    }
                    c.app.dirty = true;
                }
                if c.app.notch_resizing {
                    c.app.notch_resizing = false;
                    c.app.notch_resize_live_h = None;
                    c.app.notch_resize_preview_preset = None;
                    c.app.recompute_targets();
                    c.sync_window_geometry();
                    c.app.dirty = true;
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONDOWN => LRESULT(0),
        WM_RBUTTONUP => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_ctx(|c| {
                let x = x_px / c.app.dpi_scale;
                let y = y_px / c.app.dpi_scale;
                if c.app.lifecycle == NotchLifecycle::Expanded
                    && c.app.active_page == CarouselPage::Ai
                    && c.app.selected_ai_text().is_some()
                    && c.app.ai_scroll_bounds_dip.is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
                {
                    c.app.ai_ctx_menu_pt = Some((x, y));
                } else {
                    c.app.ai_ctx_menu_pt = None;
                }
                c.app.shelf_ctx_menu = c.app.resolve_shelf_context_menu_for_point(x, y);
                if c.app.shelf_ctx_menu.is_some() {
                    if c.app.config.motion_preset == crate::config::MotionPreset::ReducedMotion
                        || c.app.is_ultra_battery_saver()
                    {
                        c.app.shelf_ctx_menu_t.snap(1.0);
                    } else {
                        c.app.shelf_ctx_menu_t.snap(0.0);
                        c.app.shelf_ctx_menu_t.set_target(1.0);
                    }
                } else {
                    c.app.shelf_ctx_menu_t.set_target(0.0);
                }
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
            let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with_ctx(|c| {
                let x = x_px / c.app.dpi_scale;
                let y = y_px / c.app.dpi_scale;
                c.app.pressed_control_id = None;
                c.app.pressed_shelf_drag = None;
                c.app.pressed_phone_photo_drag = None;
                if let Some(t) = c
                    .app
                    .hit_targets
                    .iter()
                    .rev()
                    .find(|t| t.contains(x, y) && t.dblclick_action.is_some())
                    .cloned()
                {
                    if let Some(act) = t.dblclick_action {
                        logger::event(&format!(
                            "Mouse LBUTTONDBLCLK at ({x:.1}, {y:.1}) -> {:?}",
                            act
                        ));
                        c.suppress_lbuttonup = true;
                        c.handle_action(act);
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            with_ctx(|c| {
                let now = get_tick_ms();
                let lx = (sx - c.last_window_pos.0) as f32 / c.app.dpi_scale.max(1.0);
                let ly = (sy - c.last_window_pos.1) as f32 / c.app.dpi_scale.max(1.0);
                if ctrl_down
                    && c.app.float_lyrics_bounds_dip.is_some_and(|(l, t, r, b)| lx >= l && lx <= r && ly >= t && ly <= b)
                {
                    c.app.config.lyrics_font_scale =
                        (c.app.config.lyrics_font_scale + delta * 0.08).clamp(0.70, 1.80);
                    c.gpu.set_lyrics_font_scale(c.app.config.lyrics_font_scale);
                    crate::config::request_debounced_config_save(&c.app.config, 650);
                    c.app.set_status(format!(
                        "Lyrics Size {:.0}%",
                        c.app.config.lyrics_font_scale * 100.0
                    ));
                    c.app.dirty = true;
                    return;
                }
                if c.app.lifecycle == NotchLifecycle::Expanded {
                    if c.app.widget_tray_t.value > 0.25
                        && c.app.widget_tray_max_scroll > 0.5
                        && c.app.widget_tray_bounds_dip.is_some_and(|(tl, tt, tr, tb)| {
                            lx >= tl && lx <= tr && ly >= tt && ly <= tb
                        })
                    {
                        c.app.widget_tray_scroll = (c.app.widget_tray_scroll - delta * 28.0)
                            .clamp(0.0, c.app.widget_tray_max_scroll);
                        c.app.dirty = true;
                        return;
                    }
                    let (el, et, er, eb) = c.app.ai_editor.last_rect;
                    if c.app.active_page == CarouselPage::Ai
                        && c.app.ai_editor.max_scroll_y > 1.0
                        && lx >= el
                        && lx <= er
                        && ly >= et
                        && ly <= eb
                    {
                        c.app.ai_editor.scroll_by(-delta * 22.0);
                        c.app.dirty = true;
                        return;
                    }
                    match c.app.classify_wheel_zone(lx, ly, shift_down) {
                        WheelZone::Ignore => {}
                        WheelZone::ScrollLightbox => {
                            c.handle_action(UiAction::LightboxScrollDelta(-delta * 28.0));
                        }
                        WheelZone::ScrollNotifInbox => {
                            c.app.notif_inbox_scroll = (c.app.notif_inbox_scroll - delta * 34.0)
                                .clamp(0.0, c.app.notif_inbox_max_scroll);
                            c.app.mark_scrollbar_active(crate::app::OledScrollId::NotifInbox);
                        }
                        WheelZone::ScrollAppMixer => {
                            c.app.app_mixer_scroll = (c.app.app_mixer_scroll - delta * 26.0)
                                .clamp(0.0, c.app.app_mixer_max_scroll);
                            c.app.mark_scrollbar_active(crate::app::OledScrollId::AppMixer);
                        }
                        WheelZone::ScrollFocusMixer => {
                            c.app.focus_mixer_scroll_x = (c.app.focus_mixer_scroll_x - delta * 44.0)
                                .clamp(0.0, c.app.focus_mixer_max_scroll_x);
                            c.app.dirty = true;
                        }
                        WheelZone::ScrollModelMenu => {
                            c.handle_action(UiAction::AiModelScrollDelta(-delta * 26.0));
                        }
                        WheelZone::ScrollAiChat => {
                            c.handle_action(UiAction::AiScrollDelta(-delta * 30.0));
                        }
                        WheelZone::ScrollShelfList => {
                            c.handle_action(UiAction::ShelfScrollDelta(-delta * 30.0));
                        }
                        WheelZone::ScrollWidgets => {
                            c.app.widgets_scroll = (c.app.widgets_scroll - delta * 30.0)
                                .clamp(0.0, c.app.widgets_max_scroll.max(0.0));
                            c.app.mark_scrollbar_active(crate::app::OledScrollId::Widgets);
                        }
                        WheelZone::ScrollCalendarAgenda => {
                            c.app.calendar_agenda_scroll =
                                (c.app.calendar_agenda_scroll - delta * 30.0)
                                    .clamp(0.0, c.app.calendar_agenda_max_scroll.max(0.0));
                            c.app.mark_scrollbar_active(crate::app::OledScrollId::CalendarAgenda);
                        }
                        WheelZone::ScrollLyrics => {
                            c.handle_action(UiAction::LyricsScrollDelta(-delta * 26.0));
                        }
                        WheelZone::SwitchTab => {
                            if !c.app.notif_inbox_open && c.app.lightbox_target.is_none() {
                                if let Some(steps) = c.app.tab_swipe_tracker.consume_wheel_event(-delta, now, 3) {
                                    c.app.step_page_by(steps);
                                    c.app.sync_webcam_activation(hwnd);
                                    c.sync_window_geometry();
                                }
                            }
                        }
                    }
                } else {
                    let inside_base = is_point_inside_base_notch(&c.app, lx, ly, false);
                    let hud_vol_active =
                        c.app.is_hud_active(now) && c.app.hud_kind == Some(HudKind::Volume);
                    match resolve_closed_notch_scroll(
                        c.app.config.closed_notch_scroll_action,
                        delta,
                        inside_base || hud_vol_active,
                    ) {
                        ClosedNotchWheelOutcome::None => {}
                        ClosedNotchWheelOutcome::AdjustVolume { delta_ratio } => {
                            let cur = crate::widgets::audio_power::query_default_endpoint_volume_mt()
                                .unwrap_or(c.app.volume);
                            let base = if cur.muted && delta_ratio > 0.0 && cur.level <= 0.01 {
                                0.0
                            } else {
                                cur.level
                            };
                            let new_vol = (base + delta_ratio).clamp(0.0, 1.0);
                            match crate::widgets::audio_power::set_default_endpoint_volume_mt(
                                Some(new_vol),
                                false,
                            ) {
                                Ok(applied) => {
                                    c.app.volume = applied;
                                    if let Some(ep) = &c.app.audio_endpoint {
                                        if let Ok(mut st) = ep.state.lock() {
                                            *st = applied;
                                        }
                                    }
                                    c.app.sync_remote_pc_status();
                                }
                                Err(err) => {
                                    logger::warn(&format!("[audio] wheel volume adjust failed: {err}"));
                                    c.handle_action(UiAction::SetVolumeRatio(new_vol));
                                }
                            }
                            c.app.show_hud(HudKind::Volume, 2200);
                            c.sync_window_geometry();
                        }
                        ClosedNotchWheelOutcome::AdjustBrightness { delta_pct } => {
                            let cur = crate::widgets::hud_monitors::query_display_brightness()
                                .unwrap_or(c.app.brightness_level);
                            let next = (cur as i32 + delta_pct).clamp(0, 100) as u8;
                            match crate::widgets::hud_monitors::set_display_brightness(next) {
                                Ok(applied) => {
                                    c.app.brightness_level = applied;
                                    c.hud_monitors.sync_last_brightness(applied);
                                    c.app.brightness_bar_t.set_target(applied as f32 / 100.0);
                                    c.app.show_hud(HudKind::Brightness, 2200);
                                    c.sync_window_geometry();
                                }
                                Err(err) => {
                                    c.app.set_status(err);
                                    c.sync_window_geometry();
                                }
                            }
                        }
                        ClosedNotchWheelOutcome::MediaNext => {
                            if now.saturating_sub(c.last_wheel_tab_tick) >= 220 {
                                c.last_wheel_tab_tick = now;
                                c.handle_action(UiAction::MediaNext);
                                c.app.wake_collapsed();
                                c.app.dirty = true;
                            }
                        }
                        ClosedNotchWheelOutcome::MediaPrev => {
                            if now.saturating_sub(c.last_wheel_tab_tick) >= 220 {
                                c.last_wheel_tab_tick = now;
                                c.handle_action(UiAction::MediaPrev);
                                c.app.wake_collapsed();
                                c.app.dirty = true;
                            }
                        }
                        ClosedNotchWheelOutcome::SwitchTabNext => {
                            if now.saturating_sub(c.last_wheel_tab_tick) >= 150 {
                                c.last_wheel_tab_tick = now;
                                c.handle_action(UiAction::NextPage);
                                let page = c.app.active_page;
                                c.app.expand_page(page);
                                c.sync_window_geometry();
                            }
                        }
                        ClosedNotchWheelOutcome::SwitchTabPrev => {
                            if now.saturating_sub(c.last_wheel_tab_tick) >= 150 {
                                c.last_wheel_tab_tick = now;
                                c.handle_action(UiAction::PrevPage);
                                let page = c.app.active_page;
                                c.app.expand_page(page);
                                c.sync_window_geometry();
                            }
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_MOUSEHWHEEL => {
            let raw_delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            with_ctx(|c| {
                let now = get_tick_ms();
                if c.app.lifecycle == NotchLifecycle::Expanded
                    && !c.app.notif_inbox_open
                    && c.app.lightbox_target.is_none()
                {
                    if let Some(steps) = c.app.tab_swipe_tracker.consume_wheel_event(raw_delta, now, 3) {
                        c.app.step_page_by(steps);
                        c.app.sync_webcam_activation(hwnd);
                        c.sync_window_geometry();
                    }
                }
            });
            LRESULT(0)
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            if id == HOTKEY_AI_ID {
                with_ctx(|c| {
                    logger::event(&format!(
                        "Global AI hotkey triggered ({})",
                        c.app.config.ai_hotkey.display_string()
                    ));
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.app.expand_page(CarouselPage::Ai);
                    c.app.focused_field = FocusedField::AiPrompt;
                    c.sync_window_geometry();
                    c.focus_for_typing(true);
                });
            } else if id == HOTKEY_SNIP_ID {
                logger::event("Global Snip-to-AI hotkey triggered");
                snip::start_screen_snip(hwnd);
            } else if id == HOTKEY_OCR_ID {
                logger::event("Global Screen OCR hotkey triggered");
                with_ctx(|c| {
                    ocr::set_ocr_runtime_config(
                        c.app.config.ocr_language,
                        c.app.config.ocr_use_gemini_vision,
                        c.app.config.ocr_vision_fallback,
                        c.app.api_key.clone(),
                    );
                });
                snip::start_screen_snip_mode(hwnd, snip::SnipMode::Ocr);
            } else if id == HOTKEY_QUICK_AI_ID {
                logger::event("Global Instant AI Translate/Explain hotkey triggered");
                with_ctx(|c| {
                    let mut suppress = c.app.clipboard_history.suppress_next_update;
                    let captured = capture_selected_text_non_destructive(hwnd, &mut suppress);
                    c.app.clipboard_history.suppress_next_update = suppress;
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    if let Some(sel_txt) = captured {
                        c.app.run_instant_quick_ai(c.hwnd, sel_txt);
                        c.sync_window_geometry();
                        c.focus_for_typing(true);
                    } else {
                        c.app.set_status("Select text in any app first");
                        c.app.expand_page(CarouselPage::Ai);
                        c.app.focused_field = FocusedField::AiPrompt;
                        c.sync_window_geometry();
                        c.focus_for_typing(true);
                    }
                });
            } else if id == HOTKEY_RECORDER_ID {
                logger::event("Global Recorder hotkey triggered");
                with_ctx(|c| {
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    c.app.expand_page(CarouselPage::Record);
                    c.sync_window_geometry();
                });
            } else if id == HOTKEY_DICTATION_ID {
                logger::event("Global Voice Dictation hotkey triggered");
                with_ctx(|c| {
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    if c.app.config.dictation_hold_mode {
                        if !c.app.dictation_active && !c.app.dictation_processing {
                            c.app.start_dictation(c.hwnd);
                        }
                    } else if c.app.dictation_active {
                        c.app.finish_dictation(c.hwnd);
                    } else if !c.app.dictation_processing {
                        c.app.start_dictation(c.hwnd);
                    }
                    c.sync_window_geometry();
                });
            } else if id == HOTKEY_TRANSLATE_ID {
                logger::event("Global Instant Translator hotkey triggered");
                with_ctx(|c| {
                    let mut suppress = c.app.clipboard_history.suppress_next_update;
                    let captured = capture_selected_text_non_destructive(hwnd, &mut suppress)
                        .or_else(|| crate::util::clipboard::read_text(hwnd));
                    c.app.clipboard_history.suppress_next_update = suppress;
                    c.app.fullscreen_hidden = false;
                    let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                    if let Some(txt) = captured {
                        c.app.start_instant_translate(c.hwnd, txt);
                    } else {
                        c.app.set_status("Copy or highlight text to translate (AR <-> EN)");
                    }
                    c.sync_window_geometry();
                });
            } else if id == HOTKEY_COMMAND_PALETTE_ID {
                logger::event("Global Command Palette hotkey triggered");
                with_ctx(|c| {
                    if c.app.cmd_palette_open {
                        c.app.close_command_palette();
                        c.focus_for_typing(false);
                        c.sync_window_geometry();
                    } else if c.app.config.command_palette_enabled {
                        c.app.fullscreen_hidden = false;
                        let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                        c.app.open_command_palette(c.hwnd.0 as usize);
                        c.sync_window_geometry();
                        c.focus_for_typing(true);
                    }
                });
            }
            LRESULT(0)
        }
        WM_APP_SNIP_DONE => {
            let captured = snip::take_snip_result();
            with_ctx(|c| {
                c.app.fullscreen_hidden = false;
                let _ = ShowWindow(c.hwnd, SW_SHOWNA);
                match captured {
                    Some(snip::SnipOutcome::AskAi(img)) => {
                        let lbl = img.label.clone();
                        c.app.attach_image(img);
                        c.app.set_status(format!("Snipped {lbl} — ask Gemini"));
                        c.app.expand_page(CarouselPage::Ai);
                        c.app.focused_field = FocusedField::AiPrompt;
                        c.sync_window_geometry();
                        c.focus_for_typing(true);
                    }
                    Some(snip::SnipOutcome::CopyImage(img)) => {
                        if let Err(e) = crate::util::clipboard::write_image(c.hwnd, &img) {
                            c.app.set_status(format!("Copy failed: {e}"));
                        } else {
                            c.app.clipboard_history.last_captured_seq =
                                crate::util::clipboard::get_clipboard_sequence_number();
                            if c.app.config.clipboard_history_enabled {
                                let _ = c.app.clipboard_history.record_captured_image(img.clone());
                                c.app.sync_remote_pc_status();
                            }
                            if c.app.config.phone_drop.auto_sync_clipboard_to_phone {
                                if let Some(dev) = c.app.config.phone_drop.paired_device.clone() {
                                    let send_img = crate::util::clipboard::downscale_image_if_needed(
                                        img,
                                        3_500_000,
                                        1920,
                                    );
                                    crate::widgets::phone_drop::spawn_send_clipboard_image_to_phone(
                                        c.hwnd,
                                        dev,
                                        c.app.config.phone_drop.pair_token.clone(),
                                        send_img.label,
                                        send_img.bytes,
                                        c.app.phone_continuity_mailbox.clone(),
                                        true,
                                    );
                                }
                            }
                            c.app.set_status("Copied annotated snip to clipboard ✓");
                        }
                        c.app.dirty = true;
                        c.sync_window_geometry();
                    }
                    Some(snip::SnipOutcome::SavePng(img)) => {
                        let ts = crate::widgets::shelf::current_epoch_secs();
                        let dir = std::env::var_os("USERPROFILE")
                            .map(std::path::PathBuf::from)
                            .map(|u| {
                                let pics = u.join("Pictures").join("Nens Snips");
                                if std::fs::create_dir_all(&pics).is_ok() {
                                    pics
                                } else {
                                    u.join("Desktop")
                                }
                            })
                            .unwrap_or_else(std::env::temp_dir);
                        let file_name = format!("nens_snip_{ts}.png");
                        let dst = dir.join(&file_name);
                        match crate::util::clipboard::save_image_to_disk(&img, &dst) {
                            Ok(()) => {
                                c.app.shelf.add_paths(vec![dst]);
                                c.app.set_status(format!("Saved {file_name} + added to Shelf ✓"));
                            }
                            Err(e) => c.app.set_status(format!("Save PNG failed: {e}")),
                        }
                        c.app.dirty = true;
                        c.sync_window_geometry();
                    }
                    Some(snip::SnipOutcome::SendToPhone(img)) => {
                        let ts = crate::widgets::shelf::current_epoch_secs();
                        if let Some((dev, tok)) = c.app.require_paired_phone(c.hwnd) {
                            let pname = dev.phone_name.clone();
                            crate::widgets::phone_drop::spawn_send_clipboard_image_to_phone(
                                c.hwnd,
                                dev,
                                tok,
                                format!("nens_snip_{ts}.png"),
                                img.bytes,
                                c.app.phone_continuity_mailbox.clone(),
                                false,
                            );
                            c.app.set_status(format!("Sending snip to {pname}…"));
                        }
                        c.app.dirty = true;
                        c.sync_window_geometry();
                    }
                    Some(snip::SnipOutcome::Cancelled) | None => {
                        c.app.dirty = true;
                        c.sync_window_geometry();
                    }
                }
            });
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            with_ctx(|c| {
                c.app.focused_field = FocusedField::None;
                c.focus_for_typing_opt(false, false);
                c.app.dirty = true;
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            with_ctx(|c| {
                let ctrl_down = ((GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0)
                    || ((GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0);
                let shift_down = ((GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0)
                    || ((GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0);

                if c.app.focused_field == FocusedField::AiPrompt {
                    if ctrl_down {
                        match vk {
                            0x41 => {
                                c.app.ai_editor.select_all();
                                c.app.dirty = true;
                                return;
                            }
                            0x43 => {
                                if let Some(sel) = c.app.ai_editor.selected_text() {
                                    let _ = clipboard::write_text(c.hwnd, sel);
                                }
                                return;
                            }
                            0x58 => {
                                if let Some(cut) = c.app.ai_editor.cut_selection() {
                                    let _ = clipboard::write_text(c.hwnd, &cut);
                                    c.app.ai_prompt = c.app.ai_editor.text.clone();
                                    c.app.dirty = true;
                                }
                                return;
                            }
                            0x5A => {
                                if c.app.ai_editor.undo() {
                                    c.app.ai_prompt = c.app.ai_editor.text.clone();
                                    c.app.dirty = true;
                                }
                                return;
                            }
                            0x59 => {
                                if c.app.ai_editor.redo() {
                                    c.app.ai_prompt = c.app.ai_editor.text.clone();
                                    c.app.dirty = true;
                                }
                                return;
                            }
                            _ => {}
                        }
                    }
                    match vk {
                        0x08 => {
                            if ctrl_down {
                                c.app.ai_editor.delete_word_backward();
                            } else {
                                c.app.ai_editor.backspace();
                            }
                            c.app.ai_prompt = c.app.ai_editor.text.clone();
                            c.app.dirty = true;
                            return;
                        }
                        0x2E => {
                            if ctrl_down {
                                c.app.ai_editor.delete_word_forward();
                            } else {
                                c.app.ai_editor.delete_forward();
                            }
                            c.app.ai_prompt = c.app.ai_editor.text.clone();
                            c.app.dirty = true;
                            return;
                        }
                        0x25 => {
                            if ctrl_down {
                                c.app.ai_editor.move_word_left(shift_down);
                            } else {
                                c.app.ai_editor.move_left(shift_down);
                            }
                            c.app.dirty = true;
                            return;
                        }
                        0x27 => {
                            if ctrl_down {
                                c.app.ai_editor.move_word_right(shift_down);
                            } else {
                                c.app.ai_editor.move_right(shift_down);
                            }
                            c.app.dirty = true;
                            return;
                        }
                        0x24 => {
                            c.app.ai_editor.move_home(shift_down, ctrl_down);
                            c.app.dirty = true;
                            return;
                        }
                        0x23 => {
                            c.app.ai_editor.move_end(shift_down, ctrl_down);
                            c.app.dirty = true;
                            return;
                        }
                        0x0D => {
                            if shift_down {
                                c.app.ai_editor.insert_newline();
                                c.app.ai_prompt = c.app.ai_editor.text.clone();
                                c.app.dirty = true;
                            } else {
                                c.app.ai_prompt = c.app.ai_editor.text.clone();
                                c.app.dispatch_gemini_request(c.hwnd);
                            }
                            return;
                        }
                        _ => {}
                    }
                }

                if ctrl_down && vk == b'C' as u32 && c.app.focused_field != FocusedField::AiPrompt {
                    if let Some(txt) = c.app.active_single_line_buf() {
                        if !txt.is_empty() {
                            let _ = clipboard::write_text(c.hwnd, txt);
                            c.app.set_status("Copied text");
                        }
                        return;
                    }
                    if let Some(txt) = c.app.selected_ai_text() {
                        let _ = clipboard::write_text(c.hwnd, &txt);
                        c.app.set_status(format!("Copied {} chars", txt.chars().count()));
                        c.app.ai_ctx_menu_pt = None;
                        c.app.dirty = true;
                        return;
                    }
                }

                if ctrl_down && !matches!(c.app.focused_field, FocusedField::None | FocusedField::AiPrompt) {
                    let cur_field = c.app.focused_field;
                    match vk {
                        0x41 => {
                            c.app.single_line_select_all = true;
                            c.app.dirty = true;
                            return;
                        }
                        0x58 => {
                            if let Some(cur_txt) = c.app.active_single_line_buf().map(|s| s.to_string()) {
                                if !cur_txt.is_empty() {
                                    let _ = clipboard::write_text(c.hwnd, &cur_txt);
                                    c.app.single_line_undo = Some((cur_field, cur_txt));
                                }
                            }
                            if let Some(buf) = c.app.active_single_line_buf_mut() {
                                buf.clear();
                            }
                            if cur_field == FocusedField::ClipSearch {
                                c.app.clip_scroll_x = 0.0;
                            } else if cur_field == FocusedField::CommandPalette {
                                c.app.refresh_command_palette_results();
                            } else if matches!(
                                cur_field,
                                FocusedField::QrCustomInput | FocusedField::QrWifiSsid | FocusedField::QrWifiPass
                            ) {
                                c.app.clipboard_qr_text = c.app.active_qr_payload();
                            }
                            c.app.single_line_select_all = false;
                            c.app.dirty = true;
                            return;
                        }
                        0x5A => {
                            if let Some((ufield, prev)) = c.app.single_line_undo.take() {
                                if ufield == cur_field {
                                    if let Some(buf) = c.app.active_single_line_buf_mut() {
                                        *buf = prev;
                                    }
                                    if cur_field == FocusedField::ClipSearch {
                                        c.app.clip_scroll_x = 0.0;
                                    } else if cur_field == FocusedField::CommandPalette {
                                        c.app.refresh_command_palette_results();
                                    } else if matches!(
                                        cur_field,
                                        FocusedField::QrCustomInput | FocusedField::QrWifiSsid | FocusedField::QrWifiPass
                                    ) {
                                        c.app.clipboard_qr_text = c.app.active_qr_payload();
                                    }
                                    c.app.single_line_select_all = false;
                                    c.app.dirty = true;
                                } else {
                                    c.app.single_line_undo = Some((ufield, prev));
                                }
                            }
                            return;
                        }
                        _ => {}
                    }
                }

                if ctrl_down && vk == b'V' as u32 {
                    if c.app.focused_field == FocusedField::AiPrompt {
                        if let Some(txt) = clipboard::read_text(c.hwnd) {
                            c.app.ai_editor.insert_str(&txt);
                            c.app.ai_prompt = c.app.ai_editor.text.clone();
                            c.app.dirty = true;
                        } else if let Some(img) = clipboard::read_image(c.hwnd) {
                            let lbl = img.label.clone();
                            c.app.attach_image(img);
                            c.app.set_status(format!("Attached {lbl}"));
                        }
                        return;
                    }
                    let cur_field = c.app.focused_field;
                    if let Some(txt) = clipboard::read_text(c.hwnd) {
                        if let Some(prev) = c.app.active_single_line_buf().map(|s| s.to_string()) {
                            c.app.single_line_undo = Some((cur_field, prev));
                        }
                        let clear_first = c.app.single_line_select_all;
                        c.app.single_line_select_all = false;
                        match cur_field {
                            FocusedField::OnboardingApiKey => {
                                if clear_first {
                                    c.app.onboarding_api_input.clear();
                                }
                                let clean = txt.trim();
                                let space = 160usize.saturating_sub(c.app.onboarding_api_input.len());
                                c.app.onboarding_api_input.extend(clean.chars().take(space));
                                c.app.dirty = true;
                            }
                            FocusedField::ClipSearch => {
                                if clear_first {
                                    c.app.clip_search_query.clear();
                                }
                                let space = 80usize.saturating_sub(c.app.clip_search_query.len());
                                c.app.clip_search_query.extend(txt.trim().chars().take(space));
                                c.app.clip_scroll_x = 0.0;
                                c.app.dirty = true;
                            }
                            FocusedField::NotificationReply => {
                                let buf = if c.app.inbox_reply_id.is_some() {
                                    &mut c.app.inbox_reply_text
                                } else {
                                    &mut c.app.notif_reply_text
                                };
                                if clear_first {
                                    buf.clear();
                                }
                                let space = 400usize.saturating_sub(buf.len());
                                buf.extend(txt.chars().take(space));
                                c.app.dirty = true;
                            }
                            FocusedField::FocusCustomDuration => {
                                if clear_first {
                                    c.app.focus_custom_input.clear();
                                }
                                for ch in txt.trim().chars() {
                                    if c.app.focus_custom_input.len() >= 10 {
                                        break;
                                    }
                                    if ch.is_ascii_digit() || matches!(ch, ':' | 's' | 'S' | 'm' | 'M') {
                                        c.app.focus_custom_input.push(ch);
                                    }
                                }
                                c.app.dirty = true;
                            }
                            FocusedField::CalendarTitle
                            | FocusedField::CalendarDate
                            | FocusedField::CalendarStart
                            | FocusedField::CalendarEnd
                            | FocusedField::CalendarNotes => {
                                let max_len: usize = match cur_field {
                                    FocusedField::CalendarDate => 10,
                                    FocusedField::CalendarStart | FocusedField::CalendarEnd => 8,
                                    FocusedField::CalendarNotes => 240,
                                    _ => 80,
                                };
                                if let Some(buf) = c.app.active_single_line_buf_mut() {
                                    if clear_first {
                                        buf.clear();
                                    }
                                    let space = max_len.saturating_sub(buf.len());
                                    buf.extend(txt.trim().chars().take(space));
                                    c.app.dirty = true;
                                }
                            }
                            FocusedField::CommandPalette => {
                                if clear_first {
                                    c.app.cmd_palette_query.clear();
                                }
                                let space = 96usize.saturating_sub(c.app.cmd_palette_query.len());
                                c.app.cmd_palette_query.extend(txt.trim().chars().take(space));
                                c.app.refresh_command_palette_results();
                                c.app.dirty = true;
                            }
                            FocusedField::QrCustomInput
                            | FocusedField::QrWifiSsid
                            | FocusedField::QrWifiPass => {
                                let max_len = match cur_field {
                                    FocusedField::QrWifiSsid => 64usize,
                                    FocusedField::QrWifiPass => 128usize,
                                    _ => 300usize,
                                };
                                if let Some(buf) = c.app.active_single_line_buf_mut() {
                                    if clear_first {
                                        buf.clear();
                                    }
                                    let space = max_len.saturating_sub(buf.len());
                                    buf.extend(txt.trim().chars().take(space));
                                }
                                c.app.clipboard_qr_text = c.app.active_qr_payload();
                                c.app.dirty = true;
                            }
                            FocusedField::None | FocusedField::AiPrompt => {}
                        }
                    }
                    return;
                }

                if ctrl_down && vk == b'F' as u32
                    && c.app.lifecycle == NotchLifecycle::Expanded
                    && c.app.active_page == CarouselPage::Shelf
                    && c.app.shelf_mode == ShelfMode::Clipboard
                {
                    c.app.focused_field = FocusedField::ClipSearch;
                    c.focus_for_typing(true);
                    c.app.dirty = true;
                    return;
                }

                match vk {
                    0x1B => {
                        if c.app.cmd_palette_open {
                            c.app.close_command_palette();
                            c.focus_for_typing(false);
                            c.sync_window_geometry();
                        } else if c.app.focused_field == FocusedField::ClipSearch {
                            c.app.clip_search_query.clear();
                            c.app.clip_scroll_x = 0.0;
                            c.app.focused_field = FocusedField::None;
                            c.focus_for_typing(false);
                            c.app.dirty = true;
                        } else if c.app.focused_field == FocusedField::FocusCustomDuration {
                            c.app.focus_custom_input.clear();
                            c.app.focused_field = FocusedField::None;
                            c.focus_for_typing(false);
                            c.app.dirty = true;
                        } else if c.app.focused_field.is_calendar_form() {
                            c.handle_action(UiAction::CalendarCancelForm);
                            c.focus_for_typing(false);
                        } else if c.app.focused_field == FocusedField::NotificationReply {
                            c.app.notif_reply_open = false;
                            c.app.phone_notif_reply_open = false;
                            c.app.inbox_reply_id = None;
                            c.app.inbox_reply_text.clear();
                            c.app.notif_reply_text.clear();
                            c.app.focused_field = FocusedField::None;
                            c.focus_for_typing(false);
                            c.app.recompute_targets();
                            c.sync_window_geometry();
                            c.app.dirty = true;
                        } else if c.app.qr_generator_open || c.app.clipboard_qr_text.is_some() {
                            c.handle_action(UiAction::ClipboardCloseQr);
                            c.focus_for_typing(false);
                        } else if c.app.lightbox_target.is_some() {
                            c.handle_action(UiAction::LightboxClose);
                        } else if c.app.ai_editing_idx.is_some() {
                            c.app.cancel_ai_edit();
                        } else if c.app.ai_show_model_menu || c.app.ai_show_history_menu {
                            c.app.ai_show_model_menu = false;
                            c.app.ai_show_history_menu = false;
                            c.app.dirty = true;
                        } else {
                            c.app.focused_field = FocusedField::None;
                            c.focus_for_typing(false);
                            c.app.collapse_to_pill();
                        }
                    }
                    0x20 => {
                        // Spacebar = Quick Look ONLY when on Shelf/Clipboard (or closing Quick Look).
                        // NEVER triggers Music Play/Pause under any circumstance.
                        if c.app.focused_field != FocusedField::None {
                            // Handled normally by WM_CHAR
                        } else if c.app.qr_generator_open || c.app.clipboard_qr_text.is_some() {
                            c.handle_action(UiAction::ClipboardCloseQr);
                            c.focus_for_typing(false);
                        } else if c.app.lightbox_target.is_some() {
                            c.handle_action(UiAction::LightboxClose);
                        } else if c.app.active_page == CarouselPage::Shelf {
                            match c.app.shelf_mode {
                                crate::app::ShelfMode::Clipboard => {
                                    let target_id = c
                                        .app
                                        .selected_clip_id
                                        .filter(|id| {
                                            c.app.clipboard_history.items.iter().any(|e| e.id == *id)
                                        })
                                        .or_else(|| c.app.clipboard_history.items.front().map(|e| e.id));
                                    if let Some(id) = target_id {
                                        c.handle_action(UiAction::LightboxOpenClip(id));
                                    }
                                }
                                crate::app::ShelfMode::Files => {
                                    let target_idx = c
                                        .app
                                        .selected_shelf_idx
                                        .filter(|i| *i < c.app.shelf.items.len())
                                        .or_else(|| if c.app.shelf.items.is_empty() { None } else { Some(0) });
                                    if let Some(idx) = target_idx {
                                        c.handle_action(UiAction::LightboxOpenShelf(idx));
                                    }
                                }
                                crate::app::ShelfMode::Phone => {
                                    if let Some(first) = c.app.phone_gallery_items.first() {
                                        c.handle_action(UiAction::PhonePhotoQuickLook(first.id));
                                    }
                                }
                            }
                        }
                    }
                    0x25..=0x28 => {
                        // Arrow keys navigate Command Palette, PDF pages inside Lightbox, or Shelf/Clipboard cards
                        if c.app.cmd_palette_open {
                            let len = c.app.cmd_palette_results.len();
                            if len > 0 {
                                if vk == 0x26 {
                                    c.app.cmd_palette_selected = if c.app.cmd_palette_selected == 0 {
                                        len - 1
                                    } else {
                                        c.app.cmd_palette_selected - 1
                                    };
                                    c.app.dirty = true;
                                } else if vk == 0x28 {
                                    c.app.cmd_palette_selected = (c.app.cmd_palette_selected + 1) % len;
                                    c.app.dirty = true;
                                }
                            }
                        } else if c.app.lightbox_target.is_some() {
                            if vk == 0x25 {
                                c.handle_action(UiAction::LightboxPdfPrevPage);
                            } else if vk == 0x27 {
                                c.handle_action(UiAction::LightboxPdfNextPage);
                            }
                        } else if c.app.active_page == CarouselPage::Shelf
                            && c.app.focused_field == FocusedField::None
                        {
                            let step: isize = if vk == 0x25 || vk == 0x26 { -1 } else { 1 };
                            match c.app.shelf_mode {
                                crate::app::ShelfMode::Files => {
                                    let len = c.app.shelf.items.len();
                                    if len > 0 {
                                        let cur = c.app.selected_shelf_idx.unwrap_or(0) as isize;
                                        let next = (cur + step).rem_euclid(len as isize) as usize;
                                        c.handle_action(UiAction::ShelfSelect(next));
                                    }
                                }
                                crate::app::ShelfMode::Clipboard => {
                                    let len = c.app.clipboard_history.items.len();
                                    if len > 0 {
                                        let cur = c
                                            .app
                                            .selected_clip_id
                                            .and_then(|id| {
                                                c.app
                                                    .clipboard_history
                                                    .items
                                                    .iter()
                                                    .position(|e| e.id == id)
                                            })
                                            .unwrap_or(0) as isize;
                                        let next = (cur + step).rem_euclid(len as isize) as usize;
                                        let next_id = c.app.clipboard_history.items[next].id;
                                        c.handle_action(UiAction::ClipSelect(next_id));
                                    }
                                }
                                crate::app::ShelfMode::Phone => {}
                            }
                        }
                    }
                    0x08 | 0x2E => {
                        let cur_field = c.app.focused_field;
                        if !matches!(cur_field, FocusedField::None | FocusedField::AiPrompt) {
                            if let Some(prev) = c.app.active_single_line_buf().map(|s| s.to_string()) {
                                if c.app.single_line_select_all {
                                    c.app.single_line_undo = Some((cur_field, prev));
                                    if let Some(buf) = c.app.active_single_line_buf_mut() {
                                        buf.clear();
                                    }
                                    c.app.single_line_select_all = false;
                                } else if vk == 0x08 {
                                    if let Some(buf) = c.app.active_single_line_buf_mut() {
                                        buf.pop();
                                    }
                                }
                                if cur_field == FocusedField::ClipSearch {
                                    c.app.clip_scroll_x = 0.0;
                                } else if cur_field == FocusedField::CommandPalette {
                                    c.app.refresh_command_palette_results();
                                } else if matches!(
                                    cur_field,
                                    FocusedField::QrCustomInput | FocusedField::QrWifiSsid | FocusedField::QrWifiPass
                                ) {
                                    c.app.clipboard_qr_text = c.app.active_qr_payload();
                                }
                                c.app.dirty = true;
                            }
                        }
                    }
                    0x0D => {
                        if c.app.cmd_palette_open {
                            let idx = c.app.cmd_palette_selected;
                            c.handle_action(UiAction::CommandPaletteExecute(idx));
                            if !c.app.cmd_palette_open && c.app.focused_field == FocusedField::None {
                                c.focus_for_typing(false);
                            }
                        } else if c.app.focused_field == FocusedField::OnboardingApiKey {
                            c.handle_action(UiAction::OnboardingNextStep);
                        } else if c.app.focused_field == FocusedField::ClipSearch {
                            c.app.focused_field = FocusedField::None;
                            c.focus_for_typing(false);
                            c.app.dirty = true;
                        } else if c.app.focused_field == FocusedField::FocusCustomDuration {
                            c.handle_action(UiAction::FocusCustomDurationApply);
                            if c.app.focused_field == FocusedField::None {
                                c.focus_for_typing(false);
                            }
                        } else if c.app.focused_field.is_calendar_form() {
                            c.handle_action(UiAction::CalendarSaveForm);
                            if c.app.focused_field == FocusedField::None {
                                c.focus_for_typing(false);
                            }
                        } else if c.app.focused_field == FocusedField::NotificationReply {
                            if let Some(inbox_id) = c.app.inbox_reply_id {
                                c.handle_action(UiAction::NotifInboxSendReply(inbox_id));
                            } else if c.app.phone_notif_reply_open {
                                c.handle_action(UiAction::PhoneNotifSendReply);
                            } else {
                                c.handle_action(UiAction::NotificationSendReply);
                            }
                            if c.app.focused_field == FocusedField::None {
                                c.focus_for_typing(false);
                            }
                        }
                    }
                    0x09 => {
                        if c.app.focused_field.is_calendar_form() {
                            let next_f = match c.app.focused_field {
                                FocusedField::CalendarTitle => FocusedField::CalendarDate,
                                FocusedField::CalendarDate => FocusedField::CalendarStart,
                                FocusedField::CalendarStart => FocusedField::CalendarEnd,
                                FocusedField::CalendarEnd => FocusedField::CalendarNotes,
                                _ => FocusedField::CalendarTitle,
                            };
                            c.app.focused_field = next_f;
                            c.app.single_line_select_all = true;
                            c.app.dirty = true;
                        } else if matches!(
                            c.app.focused_field,
                            FocusedField::QrWifiSsid | FocusedField::QrWifiPass
                        ) {
                            c.app.focused_field = if c.app.focused_field == FocusedField::QrWifiSsid {
                                FocusedField::QrWifiPass
                            } else {
                                FocusedField::QrWifiSsid
                            };
                            c.app.single_line_select_all = true;
                            c.app.dirty = true;
                        }
                    }
                    _ => {}
                }
            });
            LRESULT(0)
        }
        WM_SYSKEYDOWN => {
            if wparam.0 as u32 == 0x20 {
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_CHAR => {
            let code = wparam.0 as u32;
            with_ctx(|c| {
                if let Some(ch) = char::from_u32(code) {
                    if !ch.is_control()
                        && !matches!(c.app.focused_field, FocusedField::None | FocusedField::AiPrompt)
                        && c.app.single_line_select_all
                    {
                        let cur_field = c.app.focused_field;
                        let allowed = cur_field != FocusedField::FocusCustomDuration
                            || ch.is_ascii_digit()
                            || matches!(ch, ':' | 's' | 'S' | 'm' | 'M');
                        if allowed {
                            if let Some(prev) = c.app.active_single_line_buf().map(|s| s.to_string()) {
                                c.app.single_line_undo = Some((cur_field, prev));
                            }
                            if let Some(buf) = c.app.active_single_line_buf_mut() {
                                buf.clear();
                            }
                            c.app.single_line_select_all = false;
                        }
                    }
                    if !ch.is_control() && c.app.focused_field == FocusedField::AiPrompt {
                        let mut buf = [0u8; 4];
                        let s = ch.encode_utf8(&mut buf);
                        c.app.ai_editor.insert_str(s);
                        c.app.ai_prompt = c.app.ai_editor.text.clone();
                        c.app.dirty = true;
                    } else if !ch.is_control() && c.app.focused_field == FocusedField::ClipSearch {
                        if c.app.clip_search_query.len() < 80 {
                            c.app.clip_search_query.push(ch);
                            c.app.clip_scroll_x = 0.0;
                            c.app.dirty = true;
                        }
                    } else if !ch.is_control() && c.app.focused_field == FocusedField::NotificationReply {
                        if c.app.inbox_reply_id.is_some() {
                            if c.app.inbox_reply_text.len() < 400 {
                                c.app.inbox_reply_text.push(ch);
                                c.app.dirty = true;
                            }
                        } else if c.app.notif_reply_text.len() < 400 {
                            c.app.notif_reply_text.push(ch);
                            c.app.dirty = true;
                        }
                    } else if !ch.is_control() && c.app.focused_field == FocusedField::OnboardingApiKey {
                        if c.app.onboarding_api_input.len() < 160 {
                            c.app.onboarding_api_input.push(ch);
                            c.app.dirty = true;
                        }
                    } else if !ch.is_control() && c.app.focused_field == FocusedField::FocusCustomDuration {
                        if c.app.focus_custom_input.len() < 10
                            && (ch.is_ascii_digit() || matches!(ch, ':' | 's' | 'S' | 'm' | 'M'))
                        {
                            c.app.focus_custom_input.push(ch);
                            c.app.dirty = true;
                        }
                    } else if !ch.is_control() && c.app.focused_field.is_calendar_form() {
                        let cur = c.app.focused_field;
                        let max_len = match cur {
                            FocusedField::CalendarDate => 10,
                            FocusedField::CalendarStart | FocusedField::CalendarEnd => 8,
                            FocusedField::CalendarNotes => 240,
                            _ => 80,
                        };
                        let allowed = match cur {
                            FocusedField::CalendarDate => ch.is_ascii_digit() || ch == '-',
                            FocusedField::CalendarStart | FocusedField::CalendarEnd => {
                                ch.is_ascii_digit()
                                    || matches!(ch, ':' | ' ' | 'a' | 'A' | 'p' | 'P' | 'm' | 'M')
                            }
                            _ => true,
                        };
                        if allowed {
                            if let Some(buf) = c.app.active_single_line_buf_mut() {
                                if buf.len() < max_len {
                                    buf.push(ch);
                                    c.app.calendar_form_error = None;
                                    c.app.dirty = true;
                                }
                            }
                        }
                    } else if !ch.is_control() && c.app.focused_field == FocusedField::CommandPalette {
                        if c.app.cmd_palette_query.len() < 96 {
                            c.app.cmd_palette_query.push(ch);
                            c.app.refresh_command_palette_results();
                            c.app.dirty = true;
                        }
                    } else if !ch.is_control()
                        && matches!(
                            c.app.focused_field,
                            FocusedField::QrCustomInput | FocusedField::QrWifiSsid | FocusedField::QrWifiPass
                        )
                    {
                        let max_len = match c.app.focused_field {
                            FocusedField::QrWifiSsid => 64usize,
                            FocusedField::QrWifiPass => 128usize,
                            _ => 300usize,
                        };
                        if let Some(buf) = c.app.active_single_line_buf_mut() {
                            if buf.len() < max_len {
                                buf.push(ch);
                                c.app.clipboard_qr_text = c.app.active_qr_payload();
                                c.app.dirty = true;
                            }
                        }
                    }
                }
            });
            LRESULT(0)
        }
        _ => return None,
    };
    Some(res)
}

#[inline]
pub(super) fn is_point_inside_rounded_rect(
    px: f32,
    py: f32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    r_top: f32,
    r_bot: f32,
) -> bool {
    if px < left || px > right || py < top || py > bottom {
        return false;
    }
    let hw = ((right - left) * 0.5).max(0.0);
    let hh = ((bottom - top) * 0.5).max(0.0);
    let rt = r_top.clamp(0.0, hw.min(hh));
    let rb = r_bot.clamp(0.0, hw.min(hh));

    if rt > 0.0 && py < top + rt {
        if px < left + rt {
            let dx = (left + rt) - px;
            let dy = (top + rt) - py;
            return dx * dx + dy * dy <= rt * rt;
        }
        if px > right - rt {
            let dx = px - (right - rt);
            let dy = (top + rt) - py;
            return dx * dx + dy * dy <= rt * rt;
        }
    }
    if rb > 0.0 && py > bottom - rb {
        if px < left + rb {
            let dx = (left + rb) - px;
            let dy = py - (bottom - rb);
            return dx * dx + dy * dy <= rb * rb;
        }
        if px > right - rb {
            let dx = px - (right - rb);
            let dy = py - (bottom - rb);
            return dx * dx + dy * dy <= rb * rb;
        }
    }
    true
}

/// Returns `true` ONLY when `(lx, ly)` in canvas DIPs is strictly inside the
/// **unstretched** base Notch silhouette (or an interactive detached pill),
/// excluding any outer transparent margin, drop shadow, or outward magnetic
/// edge-stretch bulge so clicks in the hover/stretch zone always pass through.
pub(crate) fn is_point_inside_base_notch(app: &AppState, lx: f32, ly: f32, lbtn_down: bool) -> bool {
    if app.fullscreen_hidden {
        return false;
    }
    if app.lifecycle == NotchLifecycle::Hidden && app.visibility_t.value < 0.02 {
        let side_visible = app.side_rec_active()
            || app.side_focus_active()
            || app.side_split_active()
            || app.side_rec.vis_t.value > 0.015
            || app.side_focus.vis_t.value > 0.015
            || app.side_split.vis_t.value > 0.015
            || app.split_gap_t.value > 0.015;
        if (app.config.top_edge_hint && !side_visible || lbtn_down || app.drag_hover)
            && !app.fullscreen_hidden
        {
            let file_drag = (lbtn_down && super::context::is_genuine_file_drag_active(app.drag_hover))
                || app.drag_hover;
            let drag_pad = if file_drag {
                app.config.drag_detect_margin_px.clamp(16, 96) as f32
            } else {
                0.0
            };
            let cx = CANVAS_LOGICAL_W * 0.5;
            let half_trig = app.config.hidden_trigger_width_px.clamp(36.0, 180.0) * 0.5 + drag_pad;
            let trig_h = app
                .config
                .hidden_trigger_height_px
                .clamp(3.0, 10.0)
                .max(if file_drag { drag_pad * 0.6 } else { 0.0 });
            return lx >= cx - half_trig && lx <= cx + half_trig && ly >= 0.0 && ly <= trig_h;
        }
        return false;
    }

    if !app.fullscreen_hidden && app.lifecycle != NotchLifecycle::EyesPeek {
        if app.widget_tray_t.value > 0.05 {
            if let Some((tl, tt, tr, tb)) = app.widget_tray_bounds_dip {
                if is_point_inside_rounded_rect(lx, ly, tl, tt, tr, tb, 18.0, 18.0) {
                    return true;
                }
            }
        }
        for (vis_val, bounds) in [
            (app.side_rec.vis_t.value, app.side_rec.base_bounds_dip),
            (app.side_focus.vis_t.value, app.side_focus.base_bounds_dip),
            (app.split_gap_t.value, app.side_split.base_bounds_dip),
        ] {
            if vis_val > 0.05 {
                if let Some((l, t, r, b)) = bounds {
                    let rad = (b - t) * 0.49;
                    if is_point_inside_rounded_rect(lx, ly, l, t, r, b, rad, rad) {
                        return true;
                    }
                }
            }
        }
    }

    let sc = app.effective_scale();
    let pw = app.pill_w.value.max(16.0);
    let ph = app.pill_h.value.max(2.0);
    let cx = CANVAS_LOGICAL_W * 0.5;
    let left = cx - pw * 0.5;
    let right = cx + pw * 0.5;
    let top = app.notch_top_y_dip;
    let bottom = top + ph;

    let ex = app.expand_t.value.clamp(0.0, 1.0);
    let is_dual_pill = app.lifecycle != NotchLifecycle::EyesPeek
        && app.config.shape_mode == NotchShapeMode::PermanentSplitDualPill
        && ex < 0.20
        && !app.notif_reply_open
        && !app.phone_notif_reply_open;
    if is_dual_pill {
        let (dlx, dlw, drx, drw) = crate::render::geometry::compute_dual_pill_rects(cx, pw, 10.0 * sc);
        let rad = (ph * 0.49).min(dlw * 0.49).max(6.0);
        if is_point_inside_rounded_rect(lx, ly, dlx, top, dlx + dlw, bottom, rad, rad)
            || is_point_inside_rounded_rect(lx, ly, drx, top, drx + drw, bottom, rad, rad)
        {
            return true;
        }
    } else {
        let is_island = app.lifecycle != NotchLifecycle::EyesPeek
            && app.config.shape_mode.is_floating();
        let is_flush = app.lifecycle != NotchLifecycle::EyesPeek
            && app.config.shape_mode == NotchShapeMode::FlushTopBar;
        let r_bot = app.bottom_r.value.clamp(0.0, (pw * 0.5).min(ph * 0.5));
        let r_top = if is_island {
            (ph * 0.49 + (app.bottom_r.value.max(22.0) - ph * 0.49) * ex)
                .min(ph * 0.49)
                .max(6.0)
        } else {
            0.0
        };
        let eff_r_bot = if is_island {
            r_top
        } else if is_flush {
            (8.0 * sc + (r_bot - 8.0 * sc) * ex).min(ph * 0.48).max(3.0)
        } else {
            r_bot
        };
        if is_point_inside_rounded_rect(lx, ly, left, top, right, bottom, r_top, eff_r_bot) {
            return true;
        }
    }

    // Detached interactive Translation pill below Notch (when visible)
    let tr_t = app.translation_pill.pill_t.value.clamp(0.0, 1.0);
    if tr_t > 0.05 && app.visibility_t.value > 0.05 {
        let tr_y = top + ph + (-18.0 + 27.0 * tr_t);
        if is_point_inside_rounded_rect(lx, ly, cx - 204.0, tr_y, cx + 204.0, tr_y + 68.0, 16.0, 16.0) {
            return true;
        }
    }

    // Clickable failure toast pill below Notch (opens full error entry in Inbox)
    let toast_t = app.toast_pill_t.value.clamp(0.0, 1.0);
    if toast_t > 0.05
        && app.visibility_t.value > 0.05
        && app.last_error_notif_id.is_some()
        && app.last_toast_text.to_ascii_lowercase().contains("failed")
    {
        let ty = top + ph + (-18.0 + 27.0 * toast_t);
        let hw = (app.last_toast_text.chars().count() as f32 * 6.4 + 34.0).clamp(118.0, 400.0) * 0.5;
        if is_point_inside_rounded_rect(lx, ly, cx - hw, ty, cx + hw, ty + 24.0, 12.0, 12.0) {
            return true;
        }
    }

    // Detached interactive GitHub Update pill below Notch
    if app.update_pill_t.value > 0.05 && app.visibility_t.value > 0.05 && !app.update_pill_dismissed {
        if let Some((ul, ut, uw, uh)) = app.update_pill_bounds_dip {
            if lx >= ul && lx <= ul + uw && ly >= ut && ly <= ut + uh {
                return true;
            }
        }
    }

    // Dual Live Activities detached right bubble (when split in compact mode)
    let split_t = app.split_gap_t.value.clamp(0.0, 1.0);
    if app.lifecycle != NotchLifecycle::EyesPeek && app.expand_t.value < 0.20 && split_t > 0.05 {
        let acts = app.live_activities(get_tick_ms());
        if let Some(sec_act) = acts.get(1) {
            let bw = match sec_act {
                crate::app::LiveActivity::ProcessActive => 68.0 * sc,
                _ => 38.0 * sc,
            };
            let ear = app.ear_r.value * app.visibility_t.value.clamp(0.18, 1.0);
            let gap = 8.0 * sc * split_t;
            let bx = right + ear * 0.35 + gap - bw * (1.0 - split_t) * 0.5;
            if is_point_inside_rounded_rect(lx, ly, bx, top, bx + bw, bottom, ph * 0.49, ph * 0.49) {
                return true;
            }
        }
    }

    false
}

/// Returns `true` when the transparent overlay should have `WS_EX_TRANSPARENT` enabled
/// (click-through to underlying apps like Chrome) for logical DIP cursor coordinates `(lx, ly)`.
pub(crate) fn should_be_click_through(
    app: &AppState,
    lx: f32,
    ly: f32,
    lbtn_down: bool,
    active_drag: bool,
) -> bool {
    !active_drag && !is_point_inside_base_notch(app, lx, ly, lbtn_down)
}

/// Semantic cursor shape resolved for Notch hit-targets and interactive affordances.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotchCursorKind {
    Arrow,
    Hand,
    IBeam,
    SizeNS,
    SizeWE,
    SizeNWSE,
    SizeNESW,
    SizeAll,
}

#[inline]
fn cursor_for_resize_axis(axis: crate::app::WidgetResizeAxis) -> NotchCursorKind {
    match axis {
        crate::app::WidgetResizeAxis::Top | crate::app::WidgetResizeAxis::Bottom => {
            NotchCursorKind::SizeNS
        }
        crate::app::WidgetResizeAxis::Left | crate::app::WidgetResizeAxis::Right => {
            NotchCursorKind::SizeWE
        }
        crate::app::WidgetResizeAxis::TopLeft | crate::app::WidgetResizeAxis::BottomRight => {
            NotchCursorKind::SizeNWSE
        }
        crate::app::WidgetResizeAxis::TopRight | crate::app::WidgetResizeAxis::BottomLeft => {
            NotchCursorKind::SizeNESW
        }
    }
}

/// Maps a `UiAction` to its Win32 cursor semantics.
/// `UiAction::NoOp` (non-interactive backdrops/containers) MUST always return `Arrow`.
#[must_use]
pub(crate) fn resolve_cursor_for_action(action: &UiAction) -> NotchCursorKind {
    match action {
        UiAction::NoOp => NotchCursorKind::Arrow,
        UiAction::AiFocusPrompt
        | UiAction::ClipFocusSearch
        | UiAction::NotifInboxFocusReply(_)
        | UiAction::NotifInboxOpenReply(_)
        | UiAction::NotificationStartReply
        | UiAction::PhoneNotifStartReply
        | UiAction::FocusCustomDurationFocus
        | UiAction::NotesFocusTodoInput
        | UiAction::NotesFocusQuickNote
        | UiAction::CalendarFocusField(_)
        | UiAction::ClipboardQrFocusField(_) => NotchCursorKind::IBeam,
        _ => NotchCursorKind::Hand,
    }
}

/// Returns `true` when `(x, y)` lies inside the Widgets tab sticky header bar.
/// Prevents scrolled grid card hit rects / resize handles from stealing header clicks.
#[inline]
pub(crate) fn is_in_widgets_sticky_header(app: &AppState, x: f32, y: f32) -> bool {
    app.lifecycle == NotchLifecycle::Expanded
        && app.active_page == CarouselPage::Widgets
        && app
            .widgets_header_bounds_dip
            .is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
}

/// Resolves the active cursor kind for logical DIP coordinates `(x, y)` on the Notch window.
#[must_use]
pub(crate) fn resolve_cursor_for_point(app: &AppState, x: f32, y: f32) -> NotchCursorKind {
    if let Some(rz) = app.widget_resize {
        return cursor_for_resize_axis(rz.axis);
    }
    if app.widget_drag.is_some_and(|d| d.dragging)
        || app.tray_drag.is_some_and(|d| d.dragging)
    {
        return NotchCursorKind::SizeAll;
    }
    if app.widget_tray_t.value > 0.5 && app.widgets_customize_mode {
        if app
            .widget_tray_card_bounds_dip
            .iter()
            .rev()
            .any(|&(_, l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
        {
            return NotchCursorKind::SizeAll;
        }
        if app
            .widget_tray_bounds_dip
            .is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
        {
            return NotchCursorKind::Arrow;
        }
    }
    if app.notch_resizing
        || (app.lifecycle == NotchLifecycle::Expanded
            && app
                .resize_grip_bounds_dip
                .is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b))
    {
        return NotchCursorKind::SizeNS;
    }
    if app.dragging_scrollbar.is_some()
        || app.scrollbar_tracks.iter().any(|sb| sb.hit_contains(x, y))
    {
        return NotchCursorKind::Hand;
    }
    let in_widgets_hdr = is_in_widgets_sticky_header(app, x, y);
    if app.lifecycle == NotchLifecycle::Expanded
        && app.active_page == CarouselPage::Widgets
        && app.widgets_customize_mode
        && !in_widgets_hdr
    {
        if let Some((_, axis, ..)) = app
            .widget_resize_handles_dip
            .iter()
            .rev()
            .find(|&&(_, _, l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
        {
            return cursor_for_resize_axis(*axis);
        }
        if app
            .widget_slot_bounds_dip
            .iter()
            .rev()
            .any(|&(_, l, t, r, b)| x >= l && x <= r && y >= t && y <= b)
        {
            return NotchCursorKind::SizeAll;
        }
    }
    for t in app.hit_targets.iter().rev() {
        if t.contains(x, y) {
            return resolve_cursor_for_action(&t.action);
        }
    }
    NotchCursorKind::Arrow
}

#[inline]
pub(super) fn is_any_mouse_button_down() -> bool {
    unsafe {
        let bits = GetAsyncKeyState(VK_LBUTTON.0 as i32)
            | GetAsyncKeyState(VK_RBUTTON.0 as i32)
            | GetAsyncKeyState(VK_MBUTTON.0 as i32);
        (bits as u16 & 0x8000) != 0
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::win32::fullscreen::MonitorRect;
    use windows::Win32::Foundation::RECT;

    #[test]
    fn base_notch_hit_test_excludes_outer_stretch_zone_and_corners() {
        let mons = vec![MonitorRect {
            name: "Primary".into(),
            rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            is_primary: true,
        }];
        let mut app = AppState::new(AppConfig::default(), String::new(), mons, 1.0);
        app.lifecycle = NotchLifecycle::Collapsed;
        app.pill_w.snap(240.0);
        app.pill_h.snap(36.0);
        app.bottom_r.snap(16.0);
        app.notch_top_y_dip = 0.0;
        // Simulate active outward bottom stretch bulge
        app.edge_bulge_y.snap(14.0);

        let cx = CANVAS_LOGICAL_W * 0.5;
        // Strictly inside base Notch
        assert!(is_point_inside_base_notch(&app, cx, 18.0, false));
        // 1.5px below unstretched base Notch (inside magnetic stretch zone) -> click-through!
        assert!(!is_point_inside_base_notch(&app, cx, 37.5, false));
        // 1px left of unstretched left wall -> click-through!
        assert!(!is_point_inside_base_notch(&app, cx - 121.0, 18.0, false));
        // Outer bottom-left corner outside radius 16 -> click-through!
        assert!(!is_point_inside_base_notch(&app, cx - 119.5, 35.5, false));
    }
}
