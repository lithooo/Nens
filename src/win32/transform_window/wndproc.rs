use super::*;

pub fn open_with_files(notch_hwnd: HWND, files: Vec<PathBuf>, presets: Vec<TransformPreset>) {
    {
        let mut g = match bridge().lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        g.notch_hwnd = notch_hwnd.0 as usize;
        if !files.is_empty() {
            g.files = files;
            g.batch_items = build_batch_queue(&g.files);
            g.batch_current = 0;
            g.batch_total = g.files.len();
            let cat = classify_files(&g.files);
            let allowed = TransformTool::for_category(cat);
            if !allowed.contains(&g.opts.tool) {
                g.opts.tool = TransformTool::default_for_category(cat);
            }
            g.status_msg = format!("{} detected · {} ready", cat.label(), g.opts.tool.label());
        }
        if !presets.is_empty() {
            g.presets = presets;
        }
        if g.opts.custom_output_dir.is_none() {
            let (cfg, _) = crate::config::load_config_and_key();
            if !cfg.transform_custom_dir.trim().is_empty() {
                g.opts.custom_output_dir = Some(PathBuf::from(cfg.transform_custom_dir));
            }
        }
        g.save_menu_open = false;
        g.save_menu_t.snap(0.0);
        g.progress = 0.0;
        g.progress_anim.snap(0.0);
        g.busy = false;
        g.ffmpeg_installing = false;
        g.needs_ffmpeg_cta = false;
        g.status_kind = 0;
        g.window_anim.begin_open();
        let existing = HWND(g.hwnd as _);
        if g.hwnd != 0 && !existing.is_invalid() {
            schedule_full_preview_probe(existing, &mut g);
            unsafe {
                let a_u8 = (g.window_anim.alpha() * 255.0).round().clamp(16.0, 255.0) as u8;
                let _ = SetLayeredWindowAttributes(existing, COLORREF(0), a_u8, LWA_ALPHA);
                ensure_studio_timer(existing, &mut g);
                let _ = ShowWindow(existing, SW_SHOW);
                let _ = SetForegroundWindow(existing);
                let _ = InvalidateRect(Some(existing), None, false);
            }
            return;
        }
    }

    unsafe {
        let hinst = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(_) => return,
        };
        let cls_w = w("NensTransformStudioWindow");
        CLASS_REG.get_or_init(|| {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfnWndProc: Some(studio_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let mut pt = POINT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mx, my, mw, mh) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let r = mi.rcWork;
            (r.left, r.top, r.right - r.left, r.bottom - r.top)
        } else {
            (0, 0, 1920, 1080)
        };
        let dpi_est = 1.0f32;
        let ww = (WIN_W_DIP * dpi_est).round() as i32;
        let wh = (WIN_H_DIP * dpi_est).round() as i32;
        let wx = mx + ((mw - ww) / 2).max(20);
        let wy = my + ((mh - wh) / 2).max(20);

        let title_w = w("Nens Transform Studio");
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_APPWINDOW | WS_EX_LAYERED,
            PCWSTR(cls_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_MINIMIZEBOX,
            wx,
            wy,
            ww,
            wh,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            return;
        };
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 20, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);

        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            4,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            4,
        );

        let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
        let adj_w = ((WIN_W_DIP * dpi).round() as i32).min((mw - 24).max(460));
        let adj_h = ((WIN_H_DIP * dpi).round() as i32).min((mh - 28).max(420));
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
            hwnd,
            None,
            mx + ((mw - adj_w) / 2).max(12),
            my + ((mh - adj_h) / 2).max(12),
            adj_w,
            adj_h,
            windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
        );
        let rgn = CreateRoundRectRgn(0, 0, adj_w + 1, adj_h + 1, (48.0 * dpi) as i32, (48.0 * dpi) as i32);
        let _ = SetWindowRgn(hwnd, Some(rgn), true);

        let mut cr = RECT::default();
        let _ = GetClientRect(hwnd, &mut cr);
        let cw = (cr.right - cr.left).max(320) as u32;
        let ch = (cr.bottom - cr.top).max(320) as u32;
        let renderer = StudioRenderer::new(hwnd, cw, ch, dpi).ok();

        if let Ok(mut g) = bridge().lock() {
            g.hwnd = hwnd.0 as usize;
            g.renderer = renderer;
            let mb = g.drop_mailbox.clone();
            let dt: IDropTarget = NotchDropTarget::new(hwnd, mb).into();
            if RegisterDragDrop(hwnd, &dt).is_ok() {
                g._drop_target = Some(dt);
            }
            schedule_full_preview_probe(hwnd, &mut g);
            ensure_studio_timer(hwnd, &mut g);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub(super) unsafe fn upload_bgra_bitmap(dc: &ID2D1DeviceContext, w: u32, h: u32, bgra: &[u8]) -> Option<ID2D1Bitmap> {
    if w == 0 || h == 0 || bgra.len() < (w as usize) * (h as usize) * 4 {
        return None;
    }
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let rt: &ID2D1RenderTarget = dc;
    ID2D1RenderTarget::CreateBitmap(
        rt,
        D2D_SIZE_U { width: w, height: h },
        Some(bgra.as_ptr() as *const _),
        w * 4,
        &props,
    )
    .ok()
}

unsafe fn handle_drag_motion(hwnd: HWND, lx: f32) {
    let mut seek_req: Option<f64> = None;
    if let Ok(mut g) = bridge().lock() {
        let Some(ctrl) = g.drag_ctrl else { return };
        match ctrl {
            DragControl::SplitSlider(r) => {
                let t = ((lx - r.left) / (r.right - r.left).max(1.0)).clamp(0.05, 0.95);
                g.split_ratio = t;
            }
            DragControl::TrimStart(r) => {
                let dur = g.probe_info.as_ref().map(|p| p.duration_secs).unwrap_or(60.0).max(2.0);
                let frac = ((lx - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 0.95);
                let sec = (frac as f64 * dur).round() as u32;
                let max_start = (dur.ceil() as u32).saturating_sub(1);
                g.opts.trim_start_sec = sec.min(max_start);
                if g.opts.trim_end_sec <= g.opts.trim_start_sec {
                    g.opts.trim_end_sec = (g.opts.trim_start_sec + 1).min(dur.ceil().max(1.0) as u32);
                }
                seek_req = Some(g.opts.trim_start_sec as f64);
            }
            DragControl::TrimEnd(r) => {
                let dur = g.probe_info.as_ref().map(|p| p.duration_secs).unwrap_or(60.0).max(2.0);
                let frac = ((lx - r.left) / (r.right - r.left).max(1.0)).clamp(0.05, 1.0);
                let sec = ((frac as f64 * dur).round() as u32).max(g.opts.trim_start_sec + 1);
                g.opts.trim_end_sec = sec.min(dur.ceil().max(1.0) as u32);
                seek_req = Some((g.opts.trim_end_sec as f64 - 0.1).max(0.0));
            }
        }
        if let Some(seek) = seek_req {
            schedule_after_or_seek_preview(hwnd, &mut g, Some(seek));
        }
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
}

unsafe extern "system" fn studio_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE => {
            if let Ok(mut g) = bridge().lock() {
                if !g.window_anim.closing {
                    g.window_anim.begin_close();
                    ensure_studio_timer(hwnd, &mut g);
                }
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = ScreenToClient(hwnd, &mut pt);
            let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
            let lx = pt.x as f32 / dpi;
            let ly = pt.y as f32 / dpi;
            let w_dip = bridge()
                .lock()
                .ok()
                .and_then(|g| g.renderer.as_ref().map(|r| r.w_px as f32 / r.dpi_scale))
                .unwrap_or(WIN_W_DIP);
            if ly < 42.0 && lx < w_dip - 88.0 {
                LRESULT(HTCAPTION as isize)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_TIMER if wparam.0 == TIMER_STUDIO_ANIM => {
            let mut active_anim = false;
            let mut destroy = false;
            let dt = STUDIO_ANIM_INTERVAL_MS as f32 / 1000.0;
            if let Ok(mut g) = bridge().lock() {
                let (win_moving, finished_closing) = g.window_anim.step(dt);
                if finished_closing {
                    destroy = true;
                    g.timer_running = false;
                } else {
                    let a_u8 = (g.window_anim.alpha() * 255.0).round().clamp(4.0, 255.0) as u8;
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), a_u8, LWA_ALPHA);
                    if win_moving || g.window_anim.closing {
                        active_anim = true;
                    }
                }
                g.tool_hl_x.step(dt);
                g.tool_hl_y.step(dt);
                g.tool_hl_w.step(dt);
                g.tool_hl_h.step(dt);
                g.ctrl_slide_y.step(dt);
                g.ctrl_fade.step(dt);
                g.save_menu_t.target = if g.save_menu_open { 1.0 } else { 0.0 };
                g.save_menu_t.step(dt);
                g.progress_anim.target = if g.busy || g.ffmpeg_installing {
                    g.progress.clamp(0.04, 1.0)
                } else {
                    0.0
                };
                g.progress_anim.step(dt);
                for sp in &mut g.tile_hover {
                    sp.step(dt);
                    if !sp.is_settled() {
                        active_anim = true;
                    }
                }
                for (_, sp) in &mut g.odo_digits {
                    sp.step(dt);
                    if !sp.is_settled() {
                        active_anim = true;
                    }
                }
                if g.preview_loading {
                    g.shimmer_phase = (g.shimmer_phase + dt * 1.45) % 1.0;
                    active_anim = true;
                }
                if g.busy
                    || g.ffmpeg_installing
                    || g.drag_ctrl.is_some()
                    || !g.window_anim.is_settled_open()
                    || !g.tool_hl_x.is_settled()
                    || !g.tool_hl_y.is_settled()
                    || !g.tool_hl_w.is_settled()
                    || !g.ctrl_slide_y.is_settled()
                    || !g.ctrl_fade.is_settled()
                    || !g.save_menu_t.is_settled()
                    || !g.progress_anim.is_settled()
                {
                    active_anim = true;
                }
                if !active_anim || destroy {
                    g.timer_running = false;
                }
            }
            if destroy {
                let _ = KillTimer(Some(hwnd), TIMER_STUDIO_ANIM);
                let _ = DestroyWindow(hwnd);
            } else if active_anim {
                let _ = InvalidateRect(Some(hwnd), None, false);
            } else {
                let _ = KillTimer(Some(hwnd), TIMER_STUDIO_ANIM);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            if let Ok(mut g) = bridge().lock() {
                render_studio(&mut g);
            }
            let _ = ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
            let lx = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
            let (is_dragging, hover_changed) = if let Ok(mut g) = bridge().lock() {
                g.hover_pt = (lx, ly);
                let dragging = g.drag_ctrl.is_some();
                let cur_hit = g.hits.iter().rposition(|h| hit((lx, ly), h.r));
                let changed = cur_hit != g.last_hover_hit_idx;
                if changed || dragging {
                    g.last_hover_hit_idx = cur_hit;
                    ensure_studio_timer(hwnd, &mut g);
                }
                (dragging, changed)
            } else {
                (false, false)
            };
            if is_dragging {
                handle_drag_motion(hwnd, lx);
            } else if hover_changed {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let dpi = (GetDpiForWindow(hwnd) as f32 / 96.0).max(1.0);
            let lx = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
            let act_opt = bridge().lock().ok().and_then(|g| {
                g.hits.iter().rev().find_map(|h| {
                    if lx >= h.r.left && lx <= h.r.right && ly >= h.r.top && ly <= h.r.bottom {
                        Some(h.act.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(act) = act_opt {
                if let StudioAct::DragControlStart(ctrl) = act {
                    if let Ok(mut g) = bridge().lock() {
                        g.drag_ctrl = Some(ctrl);
                        ensure_studio_timer(hwnd, &mut g);
                    }
                    let _ = SetCapture(hwnd);
                    handle_drag_motion(hwnd, lx);
                } else {
                    handle_studio_action(hwnd, act);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if let Ok(mut g) = bridge().lock() {
                g.drag_ctrl = None;
            }
            let _ = ReleaseCapture();
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            if let Ok(mut g) = bridge().lock() {
                g.scroll_y = (g.scroll_y - delta * 28.0).clamp(0.0, 120.0);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_FILES_DROPPED => {
            if let Ok(mut g) = bridge().lock() {
                let dropped = g
                    .drop_mailbox
                    .lock()
                    .ok()
                    .map(|mut mb| std::mem::take(&mut mb.paths))
                    .unwrap_or_default();
                for p in dropped {
                    if !g.files.contains(&p) {
                        g.files.push(p);
                    }
                }
                g.opts.pdf_page_order.clear();
                g.batch_items = build_batch_queue(&g.files);
                g.batch_current = 0;
                g.batch_total = g.files.len();
                let cat = classify_files(&g.files);
                let allowed = TransformTool::for_category(cat);
                if !allowed.contains(&g.opts.tool) {
                    g.opts.tool = TransformTool::default_for_category(cat);
                }
                g.status_msg = format!("Loaded {} · {}", g.files.len(), cat.label());
                schedule_full_preview_probe(hwnd, &mut g);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_TRANSFORM_PREVIEW_READY => {
            let mb_snap = preview_mailbox().lock().ok().map(|mut m| {
                (
                    m.gen,
                    m.after_gen,
                    m.orig.take(),
                    m.after.take(),
                    m.is_seek_only,
                    m.seek_frame.take(),
                )
            });
            if let Some((gen, _agen, orig_opt, after_opt, is_seek_only, seek_opt)) = mb_snap {
                if let Ok(mut g) = bridge().lock() {
                    if gen == g.preview_gen {
                        g.preview_loading = false;
                        let mut new_trim_end: Option<u32> = None;
                        if let Some(res) = orig_opt {
                            if res.probe.duration_secs > 1.0 && g.opts.trim_end_sec == 15 {
                                new_trim_end = Some((res.probe.duration_secs.ceil() as u32).max(2));
                            }
                            g.probe_info = Some(res.probe);
                            if classify_files(&g.files) == FileCategory::Image {
                                g.cached_orig_raw = Some((res.width, res.height, res.bgra.clone()));
                            }
                            if let Some(ref mut r) = g.renderer {
                                r.orig_bmp = upload_bgra_bitmap(&r.dc, res.width, res.height, &res.bgra);
                            }
                        }
                        if let Some(te) = new_trim_end {
                            g.opts.trim_end_sec = te;
                        }
                        if is_seek_only {
                            if let Some((sw, sh, sbgra)) = seek_opt {
                                if let Some(ref mut r) = g.renderer {
                                    r.orig_bmp = upload_bgra_bitmap(&r.dc, sw, sh, &sbgra);
                                }
                            }
                        } else if let Some((aw, ah, abgra)) = after_opt {
                            if let Some(ref mut r) = g.renderer {
                                r.after_bmp = upload_bgra_bitmap(&r.dc, aw, ah, &abgra);
                            }
                        }
                    }
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_TRANSFORM_JOB_PROGRESS => {
            let pct = (wparam.0.min(100) as f32) / 100.0;
            let updates: Vec<BatchProgressUpdate> = batch_mailbox()
                .lock()
                .map(|mut q| q.drain(..).collect())
                .unwrap_or_default();
            if let Ok(mut g) = bridge().lock() {
                g.progress = pct;
                for u in updates {
                    g.batch_total = u.total.max(g.batch_items.len());
                    g.batch_current = (u.current_idx + 1).min(g.batch_total.max(1));
                    if let Some(item) = g.batch_items.get_mut(u.current_idx) {
                        item.status = u.item_status;
                        item.detail = u.message.clone();
                    }
                    if !u.message.is_empty() {
                        g.status_msg = format!("[{}/{}] {}", g.batch_current, g.batch_total, u.message);
                    }
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_TRANSFORM_JOB_COMPLETE => {
            let notch_raw = if let Ok(mut g) = bridge().lock() {
                g.busy = false;
                g.progress = 1.0;
                let was_cancelled = g.cancel_flag.load(Ordering::Relaxed);
                if let Some(res) = result_box().lock().ok().and_then(|g| g.as_ref().cloned()) {
                    match &res.outcome {
                        Ok(o) => {
                            g.needs_ffmpeg_cta = false;
                            g.status_kind = 1;
                            g.batch_current = g.batch_total;
                            for item in &mut g.batch_items {
                                if matches!(item.status, BatchItemStatus::Queued | BatchItemStatus::Processing) {
                                    item.status = BatchItemStatus::Done;
                                }
                            }
                            g.status_msg = format!("Done ✓ — {}", o.summary);
                        }
                        Err(e) => {
                            g.needs_ffmpeg_cta = is_needs_ffmpeg_error(e);
                            g.status_kind = 2;
                            for item in &mut g.batch_items {
                                if item.status == BatchItemStatus::Processing {
                                    item.status = if was_cancelled || e.contains("Cancelled") {
                                        BatchItemStatus::Cancelled
                                    } else {
                                        BatchItemStatus::Failed
                                    };
                                } else if item.status == BatchItemStatus::Queued && (was_cancelled || e.contains("Cancelled")) {
                                    item.status = BatchItemStatus::Cancelled;
                                }
                            }
                            g.status_msg = e.replace(NEEDS_FFMPEG_PREFIX, "");
                        }
                    }
                }
                g.notch_hwnd
            } else {
                0
            };
            let notch = HWND(notch_raw as _);
            if !notch.is_invalid() {
                let _ = PostMessageW(Some(notch), WM_APP_TRANSFORM_DONE, WPARAM(0), LPARAM(0));
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_FFMPEG_INSTALL_PROGRESS => {
            let pct = (wparam.0.min(100) as f32) / 100.0;
            if let Ok(mut g) = bridge().lock() {
                g.progress = pct;
                g.status_kind = 0;
                g.status_msg = if pct < 0.84 {
                    format!("Downloading portable FFmpeg... {:.0}%", pct * 100.0)
                } else {
                    "Extracting portable FFmpeg into MyNotch\\bin...".into()
                };
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_APP_FFMPEG_INSTALL_DONE => {
            let ok = wparam.0 == 1;
            if let Ok(mut g) = bridge().lock() {
                g.ffmpeg_installing = false;
                if ok {
                    g.needs_ffmpeg_cta = false;
                    g.status_kind = 1;
                    g.status_msg = "Portable FFmpeg installed ✓ — running job...".into();
                } else {
                    g.status_kind = 2;
                    g.status_msg = "FFmpeg download failed — check connection and retry".into();
                }
            }
            if ok {
                handle_studio_action(hwnd, StudioAct::RunJob);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = ((wparam.0 & 0xFFFF) as f32 / 96.0).max(1.0);
            let sug = *(lparam.0 as *const RECT);
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (mw, mh) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                (mi.rcWork.right - mi.rcWork.left, mi.rcWork.bottom - mi.rcWork.top)
            } else {
                (1920, 1080)
            };
            let nw = (sug.right - sug.left).min((mw - 24).max(460)).max(460);
            let nh = (sug.bottom - sug.top).min((mh - 28).max(420)).max(420);
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                hwnd,
                None,
                sug.left,
                sug.top,
                nw,
                nh,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
            );
            let rgn = CreateRoundRectRgn(0, 0, nw + 1, nh + 1, (48.0 * new_dpi) as i32, (48.0 * new_dpi) as i32);
            let _ = SetWindowRgn(hwnd, Some(rgn), true);
            if let Ok(mut g) = bridge().lock() {
                if let Some(ref mut r) = g.renderer {
                    let _ = r.resize(nw as u32, nh as u32, new_dpi);
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_STUDIO_ANIM);
            let _ = RevokeDragDrop(hwnd);
            if let Ok(mut g) = bridge().lock() {
                g.cancel_flag.store(true, Ordering::Relaxed);
                g.hwnd = 0;
                g.timer_running = false;
                g._drop_target = None;
                g.renderer = None;
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn handle_studio_action(hwnd: HWND, act: StudioAct) {
    match act {
        StudioAct::MinimizeWin => {
            let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
            return;
        }
        StudioAct::CloseWin => {
            if let Ok(mut g) = bridge().lock() {
                if !g.window_anim.closing {
                    g.window_anim.begin_close();
                    unsafe { ensure_studio_timer(hwnd, &mut g); }
                }
            }
            return;
        }
        StudioAct::CancelJob => {
            if let Ok(mut g) = bridge().lock() {
                g.cancel_flag.store(true, Ordering::Relaxed);
                for item in &mut g.batch_items {
                    if item.status == BatchItemStatus::Queued {
                        item.status = BatchItemStatus::Cancelled;
                    }
                }
                g.status_kind = 0;
                g.status_msg = "Cancelling batch job...".into();
                unsafe { ensure_studio_timer(hwnd, &mut g); }
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            return;
        }
        StudioAct::AddFiles => {
            let picked = pick_multiple_files(hwnd);
            if !picked.is_empty() {
                if let Ok(mut g) = bridge().lock() {
                    let was_empty = g.files.is_empty();
                    for p in picked {
                        if !g.files.contains(&p) {
                            g.files.push(p);
                        }
                    }
                    g.opts.pdf_page_order.clear();
                    g.batch_items = build_batch_queue(&g.files);
                    g.batch_current = 0;
                    g.batch_total = g.files.len();
                    let cat = classify_files(&g.files);
                    if !TransformTool::for_category(cat).contains(&g.opts.tool) {
                        g.opts.tool = TransformTool::default_for_category(cat);
                    }
                    if was_empty || g.probe_info.is_none() {
                        schedule_full_preview_probe(hwnd, &mut g);
                    }
                }
            }
        }
        StudioAct::PickCustomFolder => {
            if let Some(folder) = pick_custom_folder(hwnd) {
                let path_str = folder.to_string_lossy().to_string();
                let (mut cfg, _) = crate::config::load_config_and_key();
                cfg.transform_custom_dir = path_str;
                let _ = crate::config::save_config(&cfg);
                if let Ok(mut g) = bridge().lock() {
                    g.opts.custom_output_dir = Some(folder);
                    g.opts.save_target = SaveTarget::CustomFolder;
                    g.custom_dir_dirty = true;
                    g.save_menu_open = false;
                    g.save_menu_t.target = 0.0;
                    g.status_kind = 0;
                    g.status_msg = format!("Output folder: {}", g.opts.display_save_target());
                    unsafe { ensure_studio_timer(hwnd, &mut g); }
                }
            }
        }
        StudioAct::RunSendPhone => {
            if let Ok(mut g) = bridge().lock() {
                if g.busy || g.ffmpeg_installing {
                    return;
                }
                g.opts.save_target = SaveTarget::SendToPhone;
                g.needs_ffmpeg_cta = false;
                g.status_kind = 0;
                g.status_msg = "Preparing phone transfer...".into();
            }
            handle_studio_action(hwnd, StudioAct::RunJob);
            return;
        }
        StudioAct::InstallFfmpeg => {
            {
                let mut g = match bridge().lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                if g.ffmpeg_installing || g.busy {
                    return;
                }
                g.ffmpeg_installing = true;
                g.needs_ffmpeg_cta = false;
                g.status_kind = 0;
                g.progress = 0.04;
                g.status_msg = "Downloading portable FFmpeg...".into();
                unsafe { ensure_studio_timer(hwnd, &mut g); }
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            let studio_raw = hwnd.0 as usize;
            std::thread::spawn(move || {
                let res = install_portable_ffmpeg(|pct, _lbl| unsafe {
                    let h = HWND(studio_raw as _);
                    if !h.is_invalid() {
                        let _ = PostMessageW(
                            Some(h),
                            WM_APP_FFMPEG_INSTALL_PROGRESS,
                            WPARAM((pct.clamp(0.0, 1.0) * 100.0).round() as usize),
                            LPARAM(0),
                        );
                    }
                });
                unsafe {
                    let h = HWND(studio_raw as _);
                    if !h.is_invalid() {
                        let _ = PostMessageW(
                            Some(h),
                            WM_APP_FFMPEG_INSTALL_DONE,
                            WPARAM(if res.is_ok() { 1 } else { 0 }),
                            LPARAM(0),
                        );
                    }
                }
            });
            return;
        }
        StudioAct::RunJob => {
            let (files, opts, presets_opt, custom_dir_opt, cancel_arc) = {
                let mut g = match bridge().lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                if g.busy || g.ffmpeg_installing {
                    return;
                }
                if g.files.is_empty() {
                    g.status_kind = 2;
                    g.status_msg = "Add at least one file first".into();
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    return;
                }
                let cancel_arc = Arc::new(AtomicBool::new(false));
                g.cancel_flag = cancel_arc.clone();
                g.batch_items = build_batch_queue(&g.files);
                g.batch_current = 0;
                g.batch_total = g.files.len();
                if let Ok(mut bq) = batch_mailbox().lock() {
                    bq.clear();
                }
                g.busy = true;
                g.needs_ffmpeg_cta = false;
                g.status_kind = 0;
                g.progress = 0.05;
                g.status_msg = if g.opts.save_target == SaveTarget::SendToPhone {
                    format!("Preparing {} & sending to Phone...", g.opts.tool.label())
                } else if g.files.len() > 1 {
                    format!("Batch 1/{} · {}...", g.files.len(), g.opts.tool.label())
                } else {
                    format!("Running {}...", g.opts.tool.label())
                };
                let po = if g.presets_dirty {
                    g.presets_dirty = false;
                    Some(g.presets.clone())
                } else {
                    None
                };
                let cdo = if g.custom_dir_dirty {
                    g.custom_dir_dirty = false;
                    g.opts.custom_output_dir.as_ref().map(|p| p.to_string_lossy().to_string())
                } else {
                    None
                };
                unsafe { ensure_studio_timer(hwnd, &mut g); }
                (g.files.clone(), g.opts.clone(), po, cdo, cancel_arc)
            };
            let studio_raw = hwnd.0 as usize;
            std::thread::spawn(move || {
                let outcome = execute_transform_job_with_batch(&files, &opts, &cancel_arc, |upd| {
                    let pct = (upd.overall_fraction.clamp(0.0, 1.0) * 100.0).round() as usize;
                    if let Ok(mut bq) = batch_mailbox().lock() {
                        bq.push(upd);
                    }
                    unsafe {
                        let h = HWND(studio_raw as _);
                        if !h.is_invalid() {
                            let _ = PostMessageW(
                                Some(h),
                                WM_APP_TRANSFORM_JOB_PROGRESS,
                                WPARAM(pct),
                                LPARAM(0),
                            );
                        }
                    }
                });
                if let Ok(mut rb) = result_box().lock() {
                    *rb = Some(TransformDoneResult {
                        outcome,
                        updated_presets: presets_opt,
                        updated_custom_dir: custom_dir_opt,
                    });
                }
                unsafe {
                    let h = HWND(studio_raw as _);
                    if !h.is_invalid() {
                        let _ = PostMessageW(Some(h), WM_APP_TRANSFORM_JOB_COMPLETE, WPARAM(0), LPARAM(0));
                    }
                }
            });
        }
        other => {
            if let Ok(mut g) = bridge().lock() {
                let mut need_full_probe = false;
                let mut need_after_refresh = false;
                let mut need_video_seek: Option<f64> = None;

                match other {
                    StudioAct::SelectTool(t) => {
                        if g.opts.tool != t {
                            g.ctrl_slide_y.snap(7.0);
                            g.ctrl_slide_y.target = 0.0;
                            g.ctrl_fade.snap(0.28);
                            g.ctrl_fade.target = 1.0;
                        }
                        g.opts.tool = t;
                        if !matches!(
                            t,
                            TransformTool::Compress | TransformTool::Convert | TransformTool::VideoCompress
                        ) {
                            g.target_size_preset = TargetSizePreset::Off;
                            g.opts.max_target_mb = None;
                        }
                        need_after_refresh = true;
                    }
                    StudioAct::SelectFormat(f) => {
                        g.opts.format = f;
                        need_after_refresh = true;
                    }
                    StudioAct::ToggleSaveMenu => {
                        g.save_menu_open = !g.save_menu_open;
                        g.save_menu_t.target = if g.save_menu_open { 1.0 } else { 0.0 };
                        unsafe { ensure_studio_timer(hwnd, &mut g); }
                    }
                    StudioAct::CloseSaveMenu => {
                        g.save_menu_open = false;
                        g.save_menu_t.target = 0.0;
                        unsafe { ensure_studio_timer(hwnd, &mut g); }
                    }
                    StudioAct::SelectSaveTarget(t) => {
                        g.opts.save_target = t;
                        g.save_menu_open = false;
                        g.save_menu_t.target = 0.0;
                        unsafe { ensure_studio_timer(hwnd, &mut g); }
                    }
                    StudioAct::PickCustomFolder => {}
                    StudioAct::AdjustQuality(d) => {
                        let next = (g.opts.quality as i16 + d).clamp(20, 98) as u8;
                        g.opts.quality = next;
                        need_after_refresh = true;
                    }
                    StudioAct::AdjustResizePct(d) => {
                        let next = (g.opts.resize_pct as i32 + d).clamp(15, 200) as u32;
                        g.opts.resize_pct = next;
                        need_after_refresh = true;
                    }
                    StudioAct::SelectRotate(op) => {
                        g.opts.rotate_op = op;
                        need_after_refresh = true;
                    }
                    StudioAct::AdjustBgTolerance(d) => {
                        let next = (g.opts.bg_tolerance as i16 + d).clamp(12, 95) as u8;
                        g.opts.bg_tolerance = next;
                        need_after_refresh = true;
                    }
                    StudioAct::CycleRenamePrefix => {
                        g.opts.rename_prefix = match g.opts.rename_prefix.as_str() {
                            "nens_" => "export_".into(),
                            "export_" => "clean_".into(),
                            _ => "nens_".into(),
                        };
                    }
                    StudioAct::ApplyPreset(idx) => {
                        if let Some(p) = g.presets.get(idx).cloned() {
                            g.opts.apply_preset(&p);
                            g.status_msg = format!("Applied preset '{}'", p.name);
                            need_after_refresh = true;
                        }
                    }
                    StudioAct::SaveNewPreset => {
                        let n = g.presets.len() + 1;
                        let p = g.opts.to_preset(&format!("Custom #{n}"));
                        g.presets.push(p);
                        if g.presets.len() > 6 {
                            g.presets.remove(2);
                        }
                        g.presets_dirty = true;
                        g.status_msg = "Saved preset to Nens config ✓".into();
                    }
                    StudioAct::RemoveFile(idx) => {
                        if !g.busy && idx < g.files.len() {
                            g.files.remove(idx);
                            g.opts.pdf_page_order.clear();
                            g.opts.pdf_page_order.clear();
                    g.batch_items = build_batch_queue(&g.files);
                            g.batch_current = 0;
                            g.batch_total = g.files.len();
                            let cat = classify_files(&g.files);
                            if !TransformTool::for_category(cat).contains(&g.opts.tool) {
                                g.opts.tool = TransformTool::default_for_category(cat);
                            }
                            if idx == 0 {
                                need_full_probe = true;
                            }
                        }
                    }
                    StudioAct::BatchSwapLeft(idx) => {
                        if !g.busy && idx > 0 && idx < g.files.len() {
                            g.files.swap(idx - 1, idx);
                            g.opts.pdf_page_order.clear();
                            g.opts.pdf_page_order.clear();
                    g.batch_items = build_batch_queue(&g.files);
                            if idx <= 1 {
                                need_full_probe = true;
                            }
                        }
                    }
                    StudioAct::PdfOrderMoveLeft(pos) => {
                        let pc = g.probe_info.as_ref().map(|p| p.page_count.max(1) as usize).unwrap_or_else(|| g.files.len().max(1));
                        if g.opts.pdf_page_order.is_empty() && pc > 1 {
                            g.opts.pdf_page_order = (1..=pc).collect();
                        }
                        if pos > 0 && pos < g.opts.pdf_page_order.len() {
                            g.opts.pdf_page_order.swap(pos - 1, pos);
                        }
                    }
                    StudioAct::PdfOrderMoveRight(pos) => {
                        let pc = g.probe_info.as_ref().map(|p| p.page_count.max(1) as usize).unwrap_or_else(|| g.files.len().max(1));
                        if g.opts.pdf_page_order.is_empty() && pc > 1 {
                            g.opts.pdf_page_order = (1..=pc).collect();
                        }
                        if pos + 1 < g.opts.pdf_page_order.len() {
                            g.opts.pdf_page_order.swap(pos, pos + 1);
                        }
                    }
                    StudioAct::PdfOrderRemove(pos) => {
                        let pc = g.probe_info.as_ref().map(|p| p.page_count.max(1) as usize).unwrap_or_else(|| g.files.len().max(1));
                        if g.opts.pdf_page_order.is_empty() && pc > 1 {
                            g.opts.pdf_page_order = (1..=pc).collect();
                        }
                        if g.opts.pdf_page_order.len() > 1 && pos < g.opts.pdf_page_order.len() {
                            g.opts.pdf_page_order.remove(pos);
                        }
                    }
                    StudioAct::PdfOrderReset => {
                        g.opts.pdf_page_order.clear();
                    }
                    StudioAct::CyclePageRange => {
                        g.opts.page_range = match g.opts.page_range.as_str() {
                            "1-3" => "1".into(),
                            "1" => "1-5".into(),
                            "1-5" => "2-4".into(),
                            _ => "1-3".into(),
                        };
                    }
                    StudioAct::CyclePdfRotateDeg => {
                        g.opts.pdf_rotate_deg = match g.opts.pdf_rotate_deg {
                            90 => 180,
                            180 => 270,
                            _ => 90,
                        };
                    }
                    StudioAct::TogglePdfImgFormat => {
                        g.opts.pdf_img_format = match g.opts.pdf_img_format {
                            ConvertFormat::Png => ConvertFormat::Jpeg,
                            _ => ConvertFormat::Png,
                        };
                    }
                    StudioAct::ToggleVideoFormat => {
                        g.opts.video_format = match g.opts.video_format {
                            VideoTargetFormat::Mp4 => VideoTargetFormat::Gif,
                            VideoTargetFormat::Gif => VideoTargetFormat::Mp4,
                        };
                    }
                    StudioAct::CycleVideoRes => {
                        let cur = VideoResolution::ALL.iter().position(|&v| v == g.opts.video_res).unwrap_or(1);
                        g.opts.video_res = VideoResolution::ALL[(cur + 1) % VideoResolution::ALL.len()];
                    }
                    StudioAct::AdjustTrimStart(d) => {
                        let next = (g.opts.trim_start_sec as i32 + d).max(0) as u32;
                        g.opts.trim_start_sec = next;
                        if g.opts.trim_end_sec <= next {
                            g.opts.trim_end_sec = next + 5;
                        }
                        if classify_files(&g.files) == FileCategory::Video {
                            need_video_seek = Some(g.opts.trim_start_sec as f64);
                        }
                    }
                    StudioAct::AdjustTrimEnd(d) => {
                        let min_end = g.opts.trim_start_sec + 1;
                        g.opts.trim_end_sec = (g.opts.trim_end_sec as i32 + d).max(min_end as i32) as u32;
                        if classify_files(&g.files) == FileCategory::Video {
                            need_video_seek = Some((g.opts.trim_end_sec as f64 - 0.1).max(0.0));
                        }
                    }
                    StudioAct::ToggleAudioFormat => {
                        let cur = AudioTargetFormat::ALL.iter().position(|&v| v == g.opts.audio_format).unwrap_or(0);
                        g.opts.audio_format = AudioTargetFormat::ALL[(cur + 1) % AudioTargetFormat::ALL.len()];
                    }
                    StudioAct::CycleAudioBitrate => {
                        g.opts.audio_bitrate_kbps = match g.opts.audio_bitrate_kbps {
                            96 => 128,
                            128 => 192,
                            192 => 320,
                            _ => 96,
                        };
                    }
                    StudioAct::SetTargetSize(preset) => {
                        g.target_size_preset = preset;
                        g.opts.max_target_mb = preset.target_mb();
                        if let TargetSizePreset::CustomMb(v) = preset {
                            g.custom_target_mb = v.clamp(0.5, 500.0);
                        }
                        g.status_msg = format!("Target Size: {}", preset.label());
                        need_after_refresh = true;
                    }
                    StudioAct::AdjustCustomTargetMb(delta) => {
                        g.custom_target_mb = (g.custom_target_mb + delta).clamp(0.5, 500.0);
                        let preset = TargetSizePreset::CustomMb(g.custom_target_mb);
                        g.target_size_preset = preset;
                        g.opts.max_target_mb = preset.target_mb();
                        g.status_msg = format!("Target Size: {}", preset.label());
                        need_after_refresh = true;
                    }
                    StudioAct::ToggleHoldOriginal => {
                        g.hold_original = !g.hold_original;
                    }
                    StudioAct::AddFiles
                    | StudioAct::RunJob
                    | StudioAct::CancelJob
                    | StudioAct::RunSendPhone
                    | StudioAct::InstallFfmpeg
                    | StudioAct::MinimizeWin
                    | StudioAct::CloseWin
                    | StudioAct::DragControlStart(_) => {}
                }

                unsafe { ensure_studio_timer(hwnd, &mut g); }
                if need_full_probe {
                    schedule_full_preview_probe(hwnd, &mut g);
                } else if let Some(seek) = need_video_seek {
                    schedule_after_or_seek_preview(hwnd, &mut g, Some(seek));
                } else if need_after_refresh && classify_files(&g.files) == FileCategory::Image {
                    schedule_after_or_seek_preview(hwnd, &mut g, None);
                }
            }
        }
    }
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

fn pick_multiple_files(owner: HWND) -> Vec<PathBuf> {
    unsafe {
        let Ok(dlg) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) else {
            return Vec::new();
        };
        let _ = dlg.SetOptions(FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST);
        if dlg.Show(Some(owner)).is_err() {
            return Vec::new();
        }
        let Ok(items) = dlg.GetResults() else {
            return Vec::new();
        };
        let count = items.GetCount().unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..count {
            if let Ok(it) = items.GetItemAt(i) {
                if let Ok(pw) = it.GetDisplayName(SIGDN_FILESYSPATH) {
                    if let Ok(s) = pw.to_string() {
                        out.push(PathBuf::from(s));
                    }
                    CoTaskMemFree(Some(pw.0 as *const _));
                }
            }
        }
        out
    }
}

fn pick_custom_folder(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dlg = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dlg.SetOptions(FOS_PICKFOLDERS | FOS_PATHMUSTEXIST);
        dlg.Show(Some(owner)).ok()?;
        let item = dlg.GetResult().ok()?;
        let pw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = pw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(pw.0 as *const _));
        out
    }
}

