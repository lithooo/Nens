#![allow(unused_imports, dead_code)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D_RECT_F,
};
use windows_core::Interface;
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DeviceContext, ID2D1Factory1, ID2D1LinearGradientBrush, ID2D1RenderTarget,
    ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_WEIGHT_BOLD, DWRITE_HIT_TEST_METRICS,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_READING_DIRECTION_LEFT_TO_RIGHT,
    DWRITE_READING_DIRECTION_RIGHT_TO_LEFT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows_numerics::{Matrix3x2, Vector2};

use crate::app::{
    action_control_id, get_tick_ms, AppState, CarouselPage, FocusedField, HitTarget, HudKind,
    LightboxTarget, LiveActivity, NotchLifecycle, PhoneContinuityBanner, PillContentKey,
    ShelfMode, UiAction, CANVAS_LOGICAL_H, CANVAS_LOGICAL_W,
};
use crate::config::{
    AccentColorMode, AiMode, AlbumArtStyle, FloatingLyricsStyle, FocusSoundKind, MascotExpression,
    MediaBgMode, MediaBgPreset, MotionPreset, NotchShapeMode, RecFormat, RecFps, RecResolution,
    RecTarget,
};
use crate::widgets::phone_drop::{friendly_phone_display_name, PhoneConnectionRoute};
use crate::logger;
use crate::render::geometry::{create_squircle_rect_path, rgba, rgba_f, ElasticNotchDeform};
use crate::render::gpu::GpuRenderer;
use crate::render::markdown::{
    contains_arabic_rtl, parse_inline_styles, parse_markdown_blocks, MdBlock,
};
use crate::util::spring::lerp;
use crate::widgets::clipboard_history::{ClipboardPayload, SmartClipKind};
use crate::widgets::gemini_live::LiveConnectionState;
use crate::widgets::hud_monitors::DeviceKind;
use crate::widgets::lyrics::LyricsState;
use crate::widgets::media_preview::{classify_preview_path, format_time_secs, PreviewKind};
use crate::widgets::prayer::{
    format_gregorian_short, gregorian_to_hijri, localize_city_ar, qibla_bearing, qibla_dir_ar,
    to_arabic_digits, PrayerEntry, PrayerKind,
};
use crate::win32::settings_window::SettingsSection;

use super::*;

// =================================================================================================
// Page 0: Frameless Music Player + Morphing Split Apple Music Synced Lyrics
// =================================================================================================

pub(super) unsafe fn draw_page_music(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    interactive: bool,
) {
    let lm = app.lyrics_morph_t.value.clamp(0.0, 1.0);
    let left_col_w = lerp(w, w * 0.46, lm);
    let (acc_r, acc_g, acc_b) = harmonized_accent(app);

    // Media AlbumArtStyle::BlurredHeader — strictly gated to Media tab (never leaks into other tabs)
    if app.config.album_art_style == AlbumArtStyle::BlurredHeader
        && !app.is_ultra_battery_saver()
        && is_media_ambient_allowed(
            app.lifecycle,
            app.active_page,
            true,
            app.webcam_overlay_open
                || app.notif_inbox_open
                || app.onboarding_active
                || app.lightbox_target.is_some(),
        )
    {
        if let Some(bmp) = &gpu.media_art_bmp {
            let hdr_r = rect(x - 16.0, y - 38.0, x + w + 16.0, y + h * 0.64);
            dc.PushAxisAlignedClip(&hdr_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            ID2D1RenderTarget::DrawBitmap(
                dc,
                bmp,
                Some(&hdr_r),
                (0.20 * fade).clamp(0.0, 1.0),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            if let Some(fade_br) = create_vertical_gradient(
                dc,
                hdr_r.top,
                hdr_r.bottom,
                rgba(0, 0, 0, 0.25 * fade),
                rgba(0, 0, 0, 0.98 * fade),
            ) {
                dc.FillRectangle(&hdr_r, &fade_br);
            }
            dc.PopAxisAlignedClip();
        }
    }

    if !app.media.has_session && lm < 0.25 {
        let art_sz = (h - 32.0).clamp(92.0, 128.0);
        let art_x = x + 14.0;
        let art_y = y + (h - art_sz) * 0.5;
        let art_r = rect(art_x, art_y, art_x + art_sz, art_y + art_sz);
        fill_rounded(dc, art_r, 14.0, rgba(255, 255, 255, 0.05 * fade));
        draw_vector_note(dc, art_r, rgba(255, 255, 255, 0.42 * fade));

        let info_x = art_x + art_sz + 18.0;
        let info_w = (x + w - 10.0 - info_x).max(120.0);
        let (headline, subline) = if app.media_unavailable {
            (
                "Media Unavailable",
                "Windows Media Transport disconnected — start or restart your player to reconnect.",
            )
        } else {
            (
                "Nothing Playing",
                "Start audio in any app to see album artwork, ambient glow & synced lyrics.",
            )
        };
        draw_text_aligned(
            dc,
            &gpu.styles.title,
            headline,
            rect(info_x, art_y + 12.0, info_x + info_w, art_y + 36.0),
            rgba(255, 255, 255, if app.media_unavailable { 0.86 } else { 0.90 } * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        draw_text_aligned(
            dc,
            &gpu.styles.small,
            subline,
            rect(info_x, art_y + 40.0, info_x + info_w, art_y + 78.0),
            rgba(255, 255, 255, 0.52 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            false,
        );
        draw_transport_buttons(dc, app, cx, sc, info_x + 56.0, art_y + art_sz - 34.0, false, fade * 0.65, interactive);
        draw_lyrics_icon_button(dc, app, cx, sc, x + w - 26.0, art_y + art_sz - 16.0, acc_r, acc_g, acc_b, fade, interactive);
        return;
    }

    // Locked-Y Media Column: every vertical coordinate stays 100% invariant (`delta_y == 0`)
    // across `lm = 0.0 -> 1.0`; only horizontal `x` and `width` spring smoothly.
    let art_base_sz = (h * 0.44).clamp(68.0, 88.0);
    let art_base_x = lerp(x + 14.0, x + 8.0, lm);
    let art_base_y = y + (h - 154.0).max(8.0) * 0.36;

    // Living Album Art: spring-scales smoothly down (~0.92) when paused & pulses soft ambient glow when playing
    let art_s = app.art_scale.value.clamp(0.85, 1.05);
    let art_sz = art_base_sz * art_s;
    let art_x = art_base_x + (art_base_sz - art_sz) * 0.5;
    let art_y = art_base_y + (art_base_sz - art_sz) * 0.5;
    let art_r = rect(art_x, art_y, art_x + art_sz, art_y + art_sz);

    let beat_env = if app.config.media_ambient_glow
        && app.config.beat_reactive_glow_enabled
        && app.media.is_playing
    {
        app.beat_glow_env.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if app.config.media_ambient_glow {
        let rhythm = if app.media.is_playing {
            0.24 + 0.06 * (app.phase_radians * 0.8).sin() as f32 + beat_env * 0.24
        } else {
            0.07
        };
        paint_radial_glow(
            dc,
            art_x + art_sz * 0.5,
            art_y + art_sz * 0.5,
            art_sz * (0.78 + beat_env * 0.22),
            art_sz * (0.78 + beat_env * 0.22),
            rgba_f(acc_r, acc_g, acc_b, rhythm * fade),
        );
    }

    let art_dim = if app.media.is_playing { fade } else { fade * 0.84 };
    let art_rad = 12.0;
    app.last_expanded_art_rect = Some((art_x, art_y, art_sz, art_sz, art_rad));
    let morphing_music_art = app.expand_t.value > 0.02
        && app.expand_t.value < 0.98
        && app.active_page == CarouselPage::Music
        && gpu.media_art_bmp.is_some();
    let xf = app.art_crossfade_t.value.clamp(0.0, 1.0);
    if !morphing_music_art {
        if app.config.album_art_style == AlbumArtStyle::SpinningVinyl {
            let vcx = art_x + art_sz * 0.5;
            let vcy = art_y + art_sz * 0.5;
            let vr = art_sz * 0.5;
            fill_rounded(dc, art_r, vr, rgba(14, 14, 18, art_dim));
            if let Ok(disc_geom) = gpu.d2d_factory.CreateEllipseGeometry(&D2D1_ELLIPSE {
                point: Vector2::new(vcx, vcy),
                radiusX: vr,
                radiusY: vr,
            }) {
                let mut v_layer = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: art_r,
                    geometricMask: std::mem::ManuallyDrop::new(Some(disc_geom.into())),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: art_dim,
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                let mut saved_tx = Matrix3x2::identity();
                dc.GetTransform(&mut saved_tx);
                dc.PushLayer(&v_layer, None);
                std::mem::ManuallyDrop::drop(&mut v_layer.geometricMask);
                let rot_tx = Matrix3x2::translation(-vcx, -vcy)
                    * Matrix3x2::rotation(app.vinyl_angle_rad)
                    * Matrix3x2::translation(vcx, vcy)
                    * saved_tx;
                dc.SetTransform(&rot_tx);
                if xf < 0.99 {
                    if let Some(prev_bmp) = &gpu.prev_media_art_bmp {
                        draw_rounded_bitmap(dc, prev_bmp, art_r, vr, 1.0 - xf);
                    }
                }
                if let Some(bmp) = &gpu.media_art_bmp {
                    draw_rounded_bitmap(
                        dc,
                        bmp,
                        art_r,
                        vr,
                        if gpu.prev_media_art_bmp.is_some() { xf } else { 1.0 },
                    );
                } else {
                    draw_vector_note(dc, art_r, rgba_f(acc_r, acc_g, acc_b, 0.72));
                }
                dc.SetTransform(&saved_tx);
                dc.PopLayer();
            }
            // Subtle vinyl grooves & center spindle hole
            if let Some(gr_br) = solid_brush(dc, rgba(0, 0, 0, 0.34 * art_dim)) {
                for gr_f in [0.84_f32, 0.66, 0.46] {
                    dc.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new(vcx, vcy),
                            radiusX: vr * gr_f,
                            radiusY: vr * gr_f,
                        },
                        &*gr_br,
                        0.9,
                        None,
                    );
                }
            }
            let sp_r = (vr * 0.20).clamp(6.0, 9.5);
            fill_rounded(
                dc,
                rect(vcx - sp_r, vcy - sp_r, vcx + sp_r, vcy + sp_r),
                sp_r,
                rgba(10, 10, 12, 0.96 * art_dim),
            );
            stroke_rounded(
                dc,
                rect(vcx - sp_r, vcy - sp_r, vcx + sp_r, vcy + sp_r),
                sp_r,
                rgba(255, 255, 255, 0.24 * art_dim),
                1.0,
            );
            let hole_r = (sp_r * 0.38).max(2.2);
            fill_rounded(
                dc,
                rect(vcx - hole_r, vcy - hole_r, vcx + hole_r, vcy + hole_r),
                hole_r,
                rgba(0, 0, 0, 0.98 * art_dim),
            );
        } else {
            if xf < 0.99 {
                if let Some(prev_bmp) = &gpu.prev_media_art_bmp {
                    draw_rounded_bitmap(dc, prev_bmp, art_r, art_rad, art_dim * (1.0 - xf));
                }
            }
            if let Some(bmp) = &gpu.media_art_bmp {
                draw_rounded_bitmap(dc, bmp, art_r, art_rad, art_dim * if gpu.prev_media_art_bmp.is_some() { xf } else { 1.0 });
            } else {
                fill_rounded(dc, art_r, art_rad, rgba(255, 255, 255, 0.08 * art_dim));
                draw_vector_note(dc, art_r, rgba_f(acc_r, acc_g, acc_b, 0.72 * art_dim));
            }
        }
    }
    if interactive && app.lightbox_target.is_none() {
        push_hit(app, cx, sc, art_r.left, art_r.top, art_sz, art_sz, UiAction::MediaFocusApp);
    }

    // Source App Badge (e.g., Spotify, Chrome, Edge, VLC) — click switches active source when 2+ sessions run
    let app_label = pretty_media_source(&app.media.app_id);
    if !app_label.is_empty() {
        let multi_src = app.media.sessions.len() > 1;
        let badge_txt = if multi_src {
            format!("{app_label} ⇄")
        } else {
            app_label.clone()
        };
        let badge_w = (badge_txt.chars().count() as f32 * 5.8 + 14.0).clamp(38.0, art_sz + 24.0);
        let badge_h = 15.0;
        let bx = (art_r.right - badge_w + 4.0).max(art_r.left - 2.0);
        let by = art_r.bottom - badge_h + 2.0;
        let br = rect(bx, by, bx + badge_w, by + badge_h);
        fill_rounded(dc, br, 7.5, rgba(16, 16, 18, 0.86 * fade));
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            &badge_txt,
            br,
            rgba(255, 255, 255, 0.94 * fade),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            true,
        );
        if interactive && app.lightbox_target.is_none() {
            push_hit(app, cx, sc, br.left, br.top, badge_w, badge_h, UiAction::MediaCycleSource);
        }
    }

    let title_x = lerp(art_base_x + art_base_sz + 18.0, art_base_x + art_base_sz + 12.0, lm);
    let title_y = art_base_y + 6.0;
    let title_right = x + left_col_w - 8.0;
    let title = if app.media.has_session && !app.media.title.is_empty() {
        app.media.title.clone()
    } else {
        "No Active Track".to_string()
    };
    let marquee_on = !app.is_ultra_battery_saver();
    let container_moving = !app.pill_w.is_settled()
        || !app.expand_t.is_settled()
        || !app.page_transition_t.is_settled();
    let ctx_key = 0x5000_u64
        .wrapping_add(app.media.artwork_revision)
        .wrapping_mul(31)
        .wrapping_add(u64::from(app.media.is_playing));
    let title_dst = rect(title_x, title_y, title_right.max(title_x + 40.0), title_y + 24.0);
    let title_hov = cursor_in_logical_rect(app.cursor_pos, app.notch_top_y_dip, cx, sc, title_dst);
    let mut trk = std::mem::take(&mut app.expanded_media_marquee);
    draw_text_marquee_tracked(
        gpu,
        dc,
        if lm > 0.5 { &gpu.styles.bold } else { &gpu.styles.title },
        &mut trk,
        &title,
        ctx_key,
        title_dst,
        rgba(255, 255, 255, 0.96 * fade),
        get_tick_ms(),
        container_moving,
        marquee_on,
        app.config.marquee_speed_px_s,
        title_hov,
    );
    app.expanded_media_marquee = trk;

    let sub = if app.media.artist.is_empty() {
        app_label.clone()
    } else {
        app.media.artist.clone()
    };
    let show_media_vis = app.config.visualizer_enabled && app.media.has_session;
    let sub_right = if show_media_vis {
        (title_right - 46.0).max(title_x + 40.0)
    } else {
        title_right.max(title_x + 40.0)
    };
    draw_text_aligned(
        dc,
        if lm > 0.5 { &gpu.styles.small } else { &gpu.styles.body },
        &sub,
        rect(title_x, title_y + 24.0, sub_right, title_y + 44.0),
        rgba(255, 255, 255, 0.58 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    if show_media_vis {
        let vis_r = rect(
            (title_right - 40.0).max(title_x + 42.0),
            title_y + 25.0,
            title_right,
            title_y + 43.0,
        );
        let vis_static = app.is_ultra_battery_saver()
            || app.config.motion_preset == MotionPreset::ReducedMotion;
        draw_visualizer_styled(
            dc,
            &app.spectrum,
            vis_r,
            app.media.is_playing,
            app.config.visualizer_style,
            app.phase_radians as f32,
            vis_static,
            rgba_f(acc_r, acc_g, acc_b, fade),
            fade,
        );
    }

    // Exact Clean Minimalist Seekbar: Full-width slim pill, NO circular thumb knob, elapsed left & remaining right
    let sb_left_edge = lerp(title_x, x + 8.0, lm);
    let sb_right_edge = x + left_col_w - 8.0;
    let seek_y = art_base_y + art_base_sz + 16.0;

    let dur_ms = app.media.duration_ms.max(0);
    let ratio = if let Some(prev) = app.seek_preview_ratio {
        prev
    } else if dur_ms > 0 {
        (app.media.live_position_ms() as f32 / dur_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let elapsed_ms = (dur_ms as f32 * ratio) as i64;
    let rem_ms = (dur_ms - elapsed_ms).max(0);

    let sb_x = sb_left_edge;
    let sb_w = (sb_right_edge - sb_left_edge).max(80.0);

    let seek_id = action_control_id(&UiAction::MediaSeekRatio(0.0));
    let (seek_hov, _) = app.control_anim(seek_id);
    let seek_active = seek_hov.max(if app.dragging_seek { 1.0 } else { 0.0 });
    let bar_h = lerp(3.8, 6.0, seek_active);
    let seek_rb = app.seek_rubber_band;
    let bar_l = sb_x + seek_rb.min(0.0) * 14.0;
    let bar_r = sb_x + sb_w + seek_rb.max(0.0) * 14.0;

    fill_rounded(
        dc,
        rect(bar_l, seek_y - bar_h * 0.5, bar_r, seek_y + bar_h * 0.5),
        bar_h * 0.5,
        rgba(255, 255, 255, lerp(0.16, 0.24, seek_active) * fade),
    );
    let fill_w = (sb_w * ratio + seek_rb * 10.0).clamp(4.0, (bar_r - bar_l).max(4.0));
    fill_rounded(
        dc,
        rect(bar_l, seek_y - bar_h * 0.5, bar_l + fill_w, seek_y + bar_h * 0.5),
        bar_h * 0.5,
        rgba(255, 255, 255, lerp(0.86, 1.0, seek_active) * fade),
    );
    if seek_active > 0.05 && dur_ms > 0 {
        paint_radial_glow(dc, bar_l + fill_w, seek_y, 10.0, 7.0, rgba(255, 255, 255, 0.32 * seek_active * fade));
    }
    if dur_ms > 0 {
        if let Some(hfrac) = app.media_scrub_hover_frac {
            let hx = sb_x + hfrac.clamp(0.0, 1.0) * sb_w;
            let tip_x = hx.clamp(sb_x + 22.0, sb_x + sb_w - 22.0);
            let tip_r = rect(tip_x - 21.0, seek_y - 25.0, tip_x + 21.0, seek_y - 7.0);
            fill_rounded(dc, tip_r, 8.5, rgba(16, 16, 20, 0.96 * fade));
            stroke_rounded(dc, tip_r, 8.5, rgba(255, 255, 255, 0.16 * fade), 0.9);
            let tip_ms = (dur_ms as f64 * hfrac.clamp(0.0, 1.0) as f64).round() as i64;
            draw_text_tabular(
                gpu,
                dc,
                &gpu.styles.caption,
                &format_mmss(tip_ms),
                tip_r,
                rgba(248, 250, 252, 0.98 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        }
    }

    draw_text_tabular(
        gpu,
        dc,
        &gpu.styles.caption,
        &format_mmss(elapsed_ms),
        rect(sb_x, seek_y + 5.0, sb_x + 54.0, seek_y + 21.0),
        rgba(255, 255, 255, 0.58 * fade),
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
    );
    draw_text_tabular(
        gpu,
        dc,
        &gpu.styles.caption,
        &if dur_ms > 0 { format!("-{}", format_mmss(rem_ms)) } else { "--:--".into() },
        rect(sb_x + sb_w - 58.0, seek_y + 5.0, sb_x + sb_w, seek_y + 21.0),
        rgba(255, 255, 255, 0.58 * fade),
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
    );

    if dur_ms > 0 && interactive {
        push_hit_special(app, cx, sc, sb_x - 4.0, seek_y - 10.0, sb_w + 8.0, 22.0, UiAction::MediaSeekRatio(ratio), None, false, true);
    }

    // Subtle Borderless Mini Video Controls (-10s / +10s & 1x / 1.5x / 2x) when active media is browser/YouTube/video
    if app.media.has_session && app.media.is_video && sb_w >= 195.0 {
        let vy = seek_y + 5.0;
        let vh = 16.0;
        let chips: [(&str, f32, UiAction, bool); 5] = [
            ("-10s", 30.0, UiAction::MediaSeekDeltaMs(-10_000), false),
            ("1x", 22.0, UiAction::MediaSetSpeed(100), (app.media.playback_rate - 1.0).abs() < 0.15),
            ("1.5x", 29.0, UiAction::MediaSetSpeed(150), (app.media.playback_rate - 1.5).abs() < 0.15),
            ("2x", 22.0, UiAction::MediaSetSpeed(200), (app.media.playback_rate - 2.0).abs() < 0.15),
            ("+10s", 31.0, UiAction::MediaSeekDeltaMs(10_000), false),
        ];
        let total_cw: f32 = chips.iter().map(|c| c.1).sum::<f32>() + 12.0;
        let mut vx = sb_x + (sb_w - total_cw) * 0.5;
        for (lbl, cw, act, active_spd) in chips {
            let (ch, _) = app.control_anim(action_control_id(&act));
            let cr = rect(vx, vy, vx + cw, vy + vh);
            if active_spd || ch > 0.04 {
                fill_rounded(
                    dc,
                    cr,
                    8.0,
                    if active_spd {
                        rgba_f(acc_r, acc_g, acc_b, 0.28 * fade)
                    } else {
                        rgba(255, 255, 255, 0.11 * ch * fade)
                    },
                );
            }
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                lbl,
                cr,
                rgba(255, 255, 255, if active_spd { 0.98 } else { lerp(0.56, 0.94, ch) } * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive {
                push_hit(app, cx, sc, cr.left, cr.top, cw, vh, act);
            }
            vx += cw + 3.0;
        }
    }

    // Symmetrical Borderless Control Row:
    // In narrow Lyrics Split View (lm > 0.15) or narrow columns, inline Volume crossfades out
    // the transport + Lyrics buttons cleanly and expands across the entire row width (zero overlap).
    let row_cy = seek_y + 34.0;
    let row_left = sb_x;
    let row_right = (sb_x + sb_w).min(x + left_col_w);
    let vp_c = app.vol_popover_t.value.clamp(0.0, 1.0);
    let narrow_crossfade = lm > 0.15 || (row_right - row_left) < 285.0;
    let ctrl_fade = if narrow_crossfade {
        (1.0 - vp_c * 1.55).clamp(0.0, 1.0) * fade
    } else {
        fade
    };
    let max_vol_w = if narrow_crossfade {
        (row_right - row_left).clamp(150.0, 238.0)
    } else {
        (row_right - row_left - 156.0).clamp(112.0, 160.0)
    };
    let avail_right = row_right - if narrow_crossfade { 0.0 } else { vp_c * (max_vol_w + 8.0) };
    let lyr_cx = row_left + 12.0;
    let row_mid = if narrow_crossfade {
        (row_left + row_right) * 0.5
    } else {
        lerp((row_left + row_right) * 0.5, (lyr_cx + avail_right) * 0.5 + 8.0, vp_c)
    };

    if ctrl_fade > 0.02 {
        let ctrl_hits = interactive && (!narrow_crossfade || ctrl_fade > 0.30 * fade);
        draw_lyrics_icon_button(dc, app, cx, sc, lyr_cx, row_cy, acc_r, acc_g, acc_b, ctrl_fade, ctrl_hits);
        draw_transport_buttons(dc, app, cx, sc, row_mid, row_cy - 17.0, app.media.is_playing, ctrl_fade, ctrl_hits);
    }

    let spk_cx = row_right - 14.0;
    if vp_c < 0.28 && (row_right - row_left) >= 220.0 {
        let app_a = ((1.0 - vp_c * 3.5).clamp(0.0, 1.0)) * ctrl_fade;
        if app_a > 0.03 {
            let apps_r = rect(spk_cx - 56.0, row_cy - 10.0, spk_cx - 18.0, row_cy + 10.0);
            let apps_id = action_control_id(&UiAction::ToggleAppVolumeDrawer);
            let (ah, ap) = app.control_anim(apps_id);
            fill_rounded(
                dc,
                apps_r,
                10.0,
                if app.app_volume_drawer_open {
                    rgba_f(acc_r, acc_g, acc_b, 0.34 * app_a)
                } else {
                    rgba(26, 26, 30, lerp(0.92, 1.0, ah) * app_a)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "Apps",
                apps_r,
                rgba(240, 240, 248, (0.92 - ap * 0.12) * app_a),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive {
                push_hit(app, cx, sc, apps_r.left, apps_r.top, 38.0, 20.0, UiAction::ToggleAppVolumeDrawer);
            }

            if (row_right - row_left) >= 268.0 {
                let out_r = rect(spk_cx - 106.0, row_cy - 10.0, spk_cx - 60.0, row_cy + 10.0);
                let out_id = action_control_id(&UiAction::ToggleAudioOutputPopover);
                let (oh, _) = app.control_anim(out_id);
                fill_rounded(
                    dc,
                    out_r,
                    10.0,
                    if app.audio_output_popover_open {
                        rgba_f(acc_r, acc_g, acc_b, 0.34 * app_a)
                    } else {
                        rgba(26, 26, 30, lerp(0.92, 1.0, oh) * app_a)
                    },
                );
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    "Output",
                    out_r,
                    rgba(240, 240, 248, 0.92 * app_a),
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    true,
                );
                if interactive {
                    push_hit(app, cx, sc, out_r.left, out_r.top, 46.0, 20.0, UiAction::ToggleAudioOutputPopover);
                }
            }
        }
    }
    draw_music_volume_trigger_and_popover(
        gpu,
        dc,
        app,
        cx,
        sc,
        spk_cx,
        row_cy,
        row_left,
        row_right,
        narrow_crossfade,
        fade,
        interactive,
    );

    // 2. Right Column: Nusa / Apple Music-Style Synced Lyrics expanding smoothly on the right
    if lm > 0.08 {
        let lyr_alpha = ((lm - 0.08) / 0.92).clamp(0.0, 1.0) * fade;
        let rx = lerp(x + w * 0.62, x + left_col_w + 16.0, lm) + (1.0 - lm) * 16.0;
        let rw = (x + w - rx - 4.0).max(80.0);
        if let Ok(div) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.06 * lyr_alpha), None) {
            dc.DrawLine(Vector2::new(rx - 9.0, y + 12.0), Vector2::new(rx - 9.0, y + h - 12.0), &div, 1.0, None);
        }
        draw_music_lyrics_pane(gpu, dc, app, cx, sc, rx, y, rw, h, lyr_alpha, acc_r, acc_g, acc_b, interactive && lm > 0.68);
    }

    // 3. Spring-Animated Frameless Per-App Volume Mixer Drawer (WASAPI ISimpleAudioVolume + Live IAudioMeterInformation VU)
    let mix_t = app.app_mixer_t.value.clamp(0.0, 1.0);
    if mix_t > 0.015 {
        let m_a = mix_t * fade;
        let m_scale = lerp(0.92, 1.0, mix_t);
        let m_slide = lerp(8.0, 0.0, mix_t);
        let dr = rect(x + 6.0, y + 6.0, x + w - 6.0, y + h - 6.0);
        let base_tx = notch_base_tx(app, cx, sc);
        let drawer_tx = scale_around_point((dr.left + dr.right) * 0.5, (dr.top + dr.bottom) * 0.5, m_scale)
            * Matrix3x2::translation(0.0, m_slide)
            * base_tx;
        dc.SetTransform(&drawer_tx);
        if interactive && app.app_volume_drawer_open {
            app.app_mixer_bounds_dip = Some(scale_bounds_dip(app.notch_top_y_dip, cx, sc, dr.left, dr.top, dr.right, dr.bottom));
        }

        fill_rounded(dc, dr, 16.0, rgba(0, 0, 0, 0.99 * m_a));
        if let Ok(spec) = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.07 * m_a), None) {
            dc.DrawLine(Vector2::new(dr.left + 20.0, dr.top + 0.5), Vector2::new(dr.right - 20.0, dr.top + 0.5), &spec, 1.0, None);
        }

        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            "Per-App Volume Mixer",
            rect(dr.left + 14.0, dr.top + 8.0, dr.right - 98.0, dr.top + 30.0),
            rgba(248, 250, 252, 0.96 * m_a),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        let ref_r = rect(dr.right - 88.0, dr.top + 8.0, dr.right - 36.0, dr.top + 28.0);
        fill_rounded(dc, ref_r, 9.0, rgba(26, 26, 29, m_a));
        draw_text_aligned(dc, &gpu.styles.caption, "Refresh", ref_r, rgba(165, 180, 252, 0.95 * m_a), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        let cls_r = rect(dr.right - 30.0, dr.top + 8.0, dr.right - 10.0, dr.top + 28.0);
        fill_rounded(dc, cls_r, 9.0, rgba(26, 26, 29, m_a));
        draw_vector_close_x(dc, (cls_r.left + cls_r.right) * 0.5, (cls_r.top + cls_r.bottom) * 0.5, rgba(226, 232, 240, 0.94 * m_a));
        if interactive && mix_t > 0.55 {
            push_hit(app, cx, sc, dr.left, dr.top, dr.right - dr.left, dr.bottom - dr.top, UiAction::RefreshAppVolumes);
            push_hit(app, cx, sc, ref_r.left, ref_r.top, 52.0, 20.0, UiAction::RefreshAppVolumes);
            push_hit(app, cx, sc, cls_r.left, cls_r.top, 20.0, 20.0, UiAction::ToggleAppVolumeDrawer);
        }

        let sessions = app.app_audio_sessions.clone();
        let list_vp = rect(dr.left + 8.0, dr.top + 34.0, dr.right - 8.0, dr.bottom - 6.0);
        if sessions.is_empty() {
            app.app_mixer_max_scroll = 0.0;
            draw_text_aligned(
                dc,
                &gpu.styles.small,
                "No active Windows playback apps right now",
                rect(dr.left + 16.0, dr.top + 48.0, dr.right - 16.0, dr.bottom - 14.0),
                rgba(148, 163, 184, 0.85 * m_a),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        } else {
            let row_h = 35.0_f32;
            let row_step = 40.0_f32;
            let total_h = sessions.len() as f32 * row_step;
            let vp_h = (list_vp.bottom - list_vp.top).max(40.0);
            app.app_mixer_max_scroll = (total_h - vp_h).max(0.0);
            app.app_mixer_scroll = app.app_mixer_scroll.clamp(0.0, app.app_mixer_max_scroll);

            dc.PushAxisAlignedClip(&list_vp, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            for (si, ses) in sessions.iter().enumerate() {
                let ry = list_vp.top + 2.0 + si as f32 * row_step - app.app_mixer_scroll;
                if ry + row_h < list_vp.top || ry > list_vp.bottom {
                    continue;
                }
                let row_r = rect(dr.left + 12.0, ry, dr.right - 12.0, ry + row_h);
                fill_rounded(dc, row_r, 12.0, rgba(20, 20, 24, 0.96 * m_a));
                stroke_rounded(dc, row_r, 12.0, rgba(255, 255, 255, 0.08 * m_a), 0.5);
                draw_text_aligned(
                    dc,
                    &gpu.styles.small,
                    &ses.display_name,
                    rect(row_r.left + 10.0, row_r.top + 3.0, row_r.left + 132.0, row_r.top + 22.0),
                    rgba(244, 244, 248, 0.95 * m_a),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                // Live WASAPI IAudioMeterInformation VU peak meter strip beneath app name
                let vu_w = 114.0_f32;
                let vu_x = row_r.left + 10.0;
                let vu_y = row_r.bottom - 8.5;
                fill_rounded(dc, rect(vu_x, vu_y, vu_x + vu_w, vu_y + 3.0), 1.5, rgba(255, 255, 255, 0.08 * m_a));
                let peak = if ses.muted { 0.0 } else { ses.peak_level.clamp(0.0, 1.0) };
                if peak > 0.015 {
                    let pf = (vu_w * peak.powf(0.65)).max(4.0);
                    let vu_col = if peak > 0.82 {
                        rgba(251, 191, 36, 0.92 * m_a)
                    } else if peak > 0.45 {
                        rgba(52, 211, 153, 0.90 * m_a)
                    } else {
                        rgba(56, 189, 248, 0.88 * m_a)
                    };
                    fill_rounded(dc, rect(vu_x, vu_y, vu_x + pf, vu_y + 3.0), 1.5, vu_col);
                }

                let mute_cx = row_r.left + 148.0;
                let mute_cy = (row_r.top + row_r.bottom) * 0.5;
                draw_vector_speaker(
                    dc,
                    mute_cx,
                    mute_cy,
                    ses.muted,
                    if ses.muted { rgba(248, 113, 113, m_a) } else { rgba(226, 232, 240, 0.92 * m_a) },
                );
                if interactive && mix_t > 0.55 {
                    push_hit(app, cx, sc, mute_cx - 12.0, row_r.top + 3.0, 24.0, row_h - 6.0, UiAction::ToggleAppMute(ses.pid));
                }

                let bar_x = row_r.left + 172.0;
                let bar_w = (row_r.right - bar_x - 46.0).max(60.0);
                let frac = if ses.muted { 0.0 } else { (ses.volume_pct as f32 / 100.0).clamp(0.0, 1.0) };
                draw_oled_slider(
                    dc,
                    bar_x,
                    bar_w,
                    mute_cy,
                    frac,
                    0.0,
                    false,
                    ses.muted,
                    m_a,
                    Some((acc_r, acc_g, acc_b)),
                    0.0,
                );
                draw_text_tabular(
                    gpu,
                    dc,
                    &gpu.styles.caption,
                    &format!("{}%", if ses.muted { 0 } else { ses.volume_pct }),
                    rect(bar_x + bar_w + 4.0, row_r.top, row_r.right - 8.0, row_r.bottom),
                    rgba(203, 213, 225, 0.9 * m_a),
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    true,
                );
                if interactive && mix_t > 0.55 {
                    push_hit_app_vol(app, cx, sc, bar_x - 2.0, row_r.top, bar_w + 4.0, row_h, ses.pid);
                }
            }
            if app.app_mixer_max_scroll > 1.0 {
                draw_vertical_edge_fades(
                    dc,
                    list_vp.left,
                    list_vp.top,
                    list_vp.right - list_vp.left,
                    vp_h,
                    12.0,
                    (0, 0, 0),
                    m_a,
                    app.app_mixer_scroll > 2.0,
                    app.app_mixer_scroll < app.app_mixer_max_scroll - 2.0,
                );
                draw_oled_scrollbar(
                    dc,
                    app,
                    cx,
                    sc,
                    OledScrollId::AppMixer,
                    dr.right - 4.0,
                    list_vp.top + 2.0,
                    list_vp.bottom - 2.0,
                    app.app_mixer_scroll,
                    app.app_mixer_max_scroll,
                    vp_h,
                    m_a,
                    Some((acc_r, acc_g, acc_b)),
                );
            }
            dc.PopAxisAlignedClip();
        }
        dc.SetTransform(&base_tx);
    } else {
        app.app_mixer_bounds_dip = None;
    }

    // 4. Spring-Animated Quick Audio Output Device Switcher Popover
    let out_t = app.audio_output_t.value.clamp(0.0, 1.0);
    if out_t > 0.015 {
        let o_a = out_t * fade;
        let o_scale = lerp(0.95, 1.0, out_t);
        let o_slide = lerp(6.0, 0.0, out_t);
        let devs = app.audio_output_devices.clone();
        let rows_n = devs.len().clamp(1, 5);
        let pop_w = (w * 0.58).clamp(240.0, 340.0);
        let pop_h = 38.0 + rows_n as f32 * 28.0 + 8.0;
        let pop_r = rect(
            (x + w - pop_w - 8.0).max(x + 8.0),
            (y + h - pop_h - 32.0).max(y + 6.0),
            x + w - 8.0,
            (y + h - 32.0).max(y + 44.0),
        );
        let base_tx = notch_base_tx(app, cx, sc);
        let pop_tx = scale_around_point(pop_r.right - 28.0, pop_r.bottom, o_scale)
            * Matrix3x2::translation(0.0, o_slide)
            * base_tx;
        dc.SetTransform(&pop_tx);
        fill_rounded(dc, rect(pop_r.left - 3.0, pop_r.top + 3.0, pop_r.right + 3.0, pop_r.bottom + 7.0), 17.0, rgba(0, 0, 0, 0.50 * o_a));
        fill_rounded(dc, pop_r, 15.0, rgba(18, 18, 20, 0.98 * o_a));
        stroke_rounded(dc, pop_r, 15.0, rgba(255, 255, 255, 0.10 * o_a), 1.0);

        draw_text_aligned(
            dc,
            &gpu.styles.bold,
            "Audio Output",
            rect(pop_r.left + 12.0, pop_r.top + 8.0, pop_r.right - 72.0, pop_r.top + 28.0),
            rgba(248, 250, 252, 0.96 * o_a),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
        let cls_r = rect(pop_r.right - 28.0, pop_r.top + 8.0, pop_r.right - 8.0, pop_r.top + 26.0);
        fill_rounded(dc, cls_r, 8.0, rgba(26, 26, 29, o_a));
        draw_vector_close_x(dc, (cls_r.left + cls_r.right) * 0.5, (cls_r.top + cls_r.bottom) * 0.5, rgba(226, 232, 240, 0.92 * o_a));
        if interactive && out_t > 0.55 {
            push_hit(app, cx, sc, pop_r.left, pop_r.top, pop_r.right - pop_r.left, pop_r.bottom - pop_r.top, UiAction::RefreshAudioOutputs);
            push_hit(app, cx, sc, cls_r.left, cls_r.top, 20.0, 18.0, UiAction::ToggleAudioOutputPopover);
        }

        if devs.is_empty() {
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                "No active output devices",
                rect(pop_r.left + 12.0, pop_r.top + 34.0, pop_r.right - 12.0, pop_r.bottom - 8.0),
                rgba(148, 163, 184, 0.85 * o_a),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
        } else {
            for (di, dev) in devs.iter().take(5).enumerate() {
                let ry = pop_r.top + 34.0 + di as f32 * 28.0;
                let rr = rect(pop_r.left + 10.0, ry, pop_r.right - 10.0, ry + 24.0);
                fill_rounded(
                    dc,
                    rr,
                    9.0,
                    if dev.is_default {
                        rgba_f(acc_r, acc_g, acc_b, 0.24 * o_a)
                    } else {
                        rgba(26, 26, 29, 0.94 * o_a)
                    },
                );
                if dev.is_default {
                    fill_rounded(
                        dc,
                        rect(rr.left + 8.0, ry + 9.0, rr.left + 14.0, ry + 15.0),
                        3.0,
                        rgba(52, 211, 153, o_a),
                    );
                }
                draw_text_aligned(
                    dc,
                    &gpu.styles.caption,
                    &dev.name,
                    rect(rr.left + if dev.is_default { 20.0 } else { 10.0 }, ry, rr.right - 22.0, ry + 24.0),
                    rgba(244, 244, 248, if dev.is_default { 0.98 } else { 0.84 } * o_a),
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    true,
                );
                if dev.is_default {
                    draw_text_aligned(
                        dc,
                        &gpu.styles.caption,
                        "✓",
                        rect(rr.right - 22.0, ry, rr.right - 6.0, ry + 24.0),
                        rgba(52, 211, 153, o_a),
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                        true,
                    );
                }
                if interactive && out_t > 0.55 {
                    push_hit(app, cx, sc, rr.left, rr.top, rr.right - rr.left, 24.0, UiAction::SelectAudioOutput(dev.id.clone()));
                }
            }
        }
        dc.SetTransform(&base_tx);
    }
}

pub(super) unsafe fn draw_music_volume_trigger_and_popover(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    spk_cx: f32,
    row_cy: f32,
    pop_left_edge: f32,
    pop_right_edge: f32,
    full_row_morph: bool,
    fade: f32,
    interactive: bool,
) {
    let vp_t = app.vol_popover_t.value.clamp(0.0, 1.15);
    let vp_c = vp_t.clamp(0.0, 1.0);
    let spk_id = action_control_id(&UiAction::ToggleVolumePopover);
    let (s_hov, s_prs) = app.control_anim(spk_id);

    // Speaker icon at rest smoothly shrinks/morphs into the inline Volume bar
    let spk_rest_a = (1.0 - vp_c * 1.6).clamp(0.0, 1.0) * fade;
    if spk_rest_a > 0.02 {
        let prs_sc = lerp(1.0, 0.94, s_prs);
        dc.SetTransform(&(scale_around_point(spk_cx, row_cy, prs_sc) * notch_base_tx(app, cx, sc)));
        draw_vector_speaker(
            dc,
            spk_cx,
            row_cy,
            app.volume.muted,
            rgba(255, 255, 255, lerp(0.72, 0.98, s_hov) * spk_rest_a),
        );
        dc.SetTransform(&notch_base_tx(app, cx, sc));
        if interactive {
            push_hit(app, cx, sc, spk_cx - 14.0, row_cy - 14.0, 28.0, 28.0, UiAction::ToggleVolumePopover);
        }
    }

    // Inline Apple-Style Morphing Capsule: in narrow Lyrics Split View fills full row width cleanly!
    if vp_t > 0.02 {
        let rb = app.vol_rubber_band;
        let avail_w = (pop_right_edge - pop_left_edge).max(112.0);
        let max_w = if full_row_morph {
            avail_w.clamp(140.0, 250.0)
        } else {
            (avail_w - 150.0).clamp(112.0, 162.0)
        };
        let cur_w = lerp(28.0, max_w, vp_t) + rb.abs() * 12.0;
        let cap_r_x = pop_right_edge + rb.max(0.0) * 10.0;
        let cap_l_x = (cap_r_x - cur_w + rb.min(0.0) * 10.0).max(pop_left_edge - 4.0);
        let actual_w = (cap_r_x - cap_l_x).max(28.0);
        let cap_h = 28.0;
        let cap_rect = rect(cap_l_x, row_cy - cap_h * 0.5, cap_r_x, row_cy + cap_h * 0.5);

        app.vol_popover_bounds_dip = Some(scale_bounds_dip(
            app.notch_top_y_dip,
            cx,
            sc,
            cap_l_x - 8.0,
            row_cy - 18.0,
            cap_r_x + 8.0,
            row_cy + 18.0,
        ));

        // Sleek pure-OLED #141418 morphing volume capsule with crisp 0.5px hairline rim
        let sh_r = rect(cap_rect.left - 1.5, cap_rect.top + 2.0, cap_rect.right + 1.5, cap_rect.bottom + 5.0);
        fill_rounded(dc, sh_r, 16.0, rgba(0, 0, 0, 0.34 * vp_c * fade));
        let cap_col = rgba(20, 20, 24, 0.96 * vp_c * fade);
        fill_rounded(dc, cap_rect, 14.0, cap_col);
        stroke_rounded(dc, cap_rect, 14.0, rgba(255, 255, 255, 0.14 * vp_c * fade), 0.5);

        let pmute_x = cap_l_x + 16.0;
        draw_vector_speaker(
            dc,
            pmute_x,
            row_cy,
            app.volume.muted,
            if app.volume.muted { rgba(248, 113, 113, vp_c * fade) } else { rgba(255, 255, 255, 0.90 * vp_c * fade) },
        );
        if interactive && vp_c > 0.4 {
            push_hit(app, cx, sc, cap_l_x + 2.0, row_cy - 13.0, 26.0, 26.0, UiAction::ToggleMute);
        }

        let vx = cap_l_x + 32.0;
        let vw = (actual_w - 68.0).max(20.0);
        if vw > 24.0 {
            draw_oled_slider(
                dc,
                vx,
                vw,
                row_cy,
                app.volume_bar_t.value,
                if app.vol_popover_hover { 0.85 } else { 0.0 },
                app.dragging_volume,
                app.volume.muted,
                vp_c * fade,
                None,
                rb,
            );
            let pct_txt: String = if app.volume.muted {
                "0%".into()
            } else {
                format!("{}%", (app.volume.level * 100.0).round() as u32)
            };
            draw_per_digit_odometer(
                gpu,
                dc,
                app,
                104,
                &gpu.styles.caption,
                &pct_txt,
                rect(vx + vw + 4.0, row_cy - 11.0, cap_r_x - 8.0, row_cy + 11.0),
                rgba(255, 255, 255, 0.78 * vp_c * fade),
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            );
            if interactive && vp_c > 0.45 {
                push_hit_special(
                    app,
                    cx,
                    sc,
                    vx - 3.0,
                    row_cy - 14.0,
                    vw + 6.0,
                    28.0,
                    UiAction::SetVolumeRatio(app.volume.level),
                    None,
                    true,
                    false,
                );
            }
        }
    }
}

pub(super) fn pretty_media_source(app_id: &str) -> String {
    let low = app_id.trim().to_ascii_lowercase();
    if low.is_empty() {
        return String::new();
    }
    if low.contains("spotify") {
        return "Spotify".into();
    }
    if low.contains("chrome") {
        return "Chrome".into();
    }
    if low.contains("msedge") || low.contains("edge") {
        return "Edge".into();
    }
    if low.contains("firefox") {
        return "Firefox".into();
    }
    if low.contains("vlc") {
        return "VLC".into();
    }
    if low.contains("applemusic") || low.contains("itunes") {
        return "Apple Music".into();
    }
    if low.contains("foobar") {
        return "foobar2000".into();
    }
    if low.contains("zune") || low.contains("mediaplayer") {
        return "Media Player".into();
    }
    let clean = app_id
        .rsplit('\\')
        .next()
        .unwrap_or(app_id)
        .split('!')
        .next()
        .unwrap_or(app_id)
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE");
    let short: String = clean.chars().take(12).collect();
    let mut cs = short.chars();
    match cs.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), cs.as_str()),
        None => String::new(),
    }
}

pub(super) unsafe fn draw_lyrics_icon_button(
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    bx: f32,
    by: f32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    fade: f32,
    interactive: bool,
) {
    let lid = action_control_id(&UiAction::ToggleLyricsMode);
    let (hov, prs) = app.control_anim(lid);
    let active = app.config.lyrics_mode;

    if active {
        paint_radial_glow(dc, bx, by, 15.0, 15.0, rgba_f(acc_r, acc_g, acc_b, 0.28 * fade));
    } else if hov > 0.02 {
        paint_radial_glow(dc, bx, by, 14.0, 14.0, rgba(255, 255, 255, 0.14 * hov * fade));
    }

    let glyph_col = if active {
        rgba_f(acc_r, acc_g, acc_b, 0.98 * fade)
    } else {
        rgba(255, 255, 255, lerp(0.72, 0.98, hov) * fade)
    };
    dc.SetTransform(&(scale_around_point(bx, by, button_tactile_scale_bounce(app, lid, hov, prs)) * notch_base_tx(app, cx, sc)));
    draw_vector_lyrics_quote(dc, bx, by, glyph_col);
    dc.SetTransform(&notch_base_tx(app, cx, sc));

    if interactive {
        push_hit(app, cx, sc, bx - 14.0, by - 14.0, 28.0, 28.0, UiAction::ToggleLyricsMode);
    }
}

pub(super) unsafe fn draw_music_lyrics_pane(
    gpu: &GpuRenderer,
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx: f32,
    sc: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fade: f32,
    acc_r: f32,
    acc_g: f32,
    acc_b: f32,
    interactive: bool,
) {
    let is_synced = matches!(app.current_lyrics.state, LyricsState::Synced);
    if is_synced && app.media.has_session {
        let off_secs = app.lyrics_offset_ms as f32 / 1000.0;
        let off_lbl = format!("{off_secs:+.2}s");
        let sy = y + 1.0;
        let chips: [(usize, &str, f32, UiAction); 3] = [
            (2, "+0.25s", 42.0, UiAction::LyricsOffsetDeltaMs(250)),
            (1, &off_lbl, 46.0, UiAction::LyricsOffsetReset),
            (0, "-0.25s", 42.0, UiAction::LyricsOffsetDeltaMs(-250)),
        ];
        let mut rx = x + w - 4.0;
        for (chip_idx, lbl, cw, act) in chips {
            let l = rx - cw;
            let cr = rect(l, sy, rx, sy + 17.0);
            let active_off = chip_idx == 1 && app.lyrics_offset_ms != 0;
            fill_rounded(
                dc,
                cr,
                8.5,
                if active_off {
                    rgba_f(acc_r, acc_g, acc_b, 0.28 * fade)
                } else {
                    rgba(26, 26, 29, 0.88 * fade)
                },
            );
            draw_text_aligned(
                dc,
                &gpu.styles.caption,
                lbl,
                cr,
                rgba(228, 228, 231, 0.90 * fade),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            );
            if interactive {
                push_hit(app, cx, sc, cr.left, cr.top, cw, 17.0, act);
            }
            rx = l - 4.0;
        }
        draw_text_aligned(
            dc,
            &gpu.styles.caption,
            "Sync",
            rect(x + 4.0, sy, rx, sy + 17.0),
            rgba(255, 255, 255, 0.42 * fade),
            DWRITE_TEXT_ALIGNMENT_LEADING,
            true,
        );
    }
    let vp = if is_synced && app.media.has_session {
        rect(x, y + 21.0, x + w, y + h - 4.0)
    } else {
        rect(x, y + 4.0, x + w, y + h - 4.0)
    };
    if !app.media.has_session {
        draw_text_aligned(dc, &gpu.styles.body, "Play audio to sync live lyrics", vp, rgba(255, 255, 255, 0.45 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
        app.lyrics_max_scroll = 0.0;
        return;
    }

    match app.current_lyrics.state {
        LyricsState::Idle => {
            draw_text_aligned(dc, &gpu.styles.body, "Finding synced lyrics...", vp, rgba(255, 255, 255, 0.48 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, true);
            app.lyrics_max_scroll = 0.0;
        }
        LyricsState::Loading => {
            let vw = (vp.right - vp.left - 36.0).max(80.0);
            let sy0 = vp.top + ((vp.bottom - vp.top) * 0.25).max(12.0);
            for (i, wf) in [0.82_f32, 0.68, 0.90, 0.56, 0.72].iter().enumerate() {
                let sy = sy0 + i as f32 * 22.0;
                if sy + 12.0 > vp.bottom - 8.0 {
                    break;
                }
                let sw = (vw * *wf).max(40.0);
                draw_oled_shimmer_rect(
                    dc,
                    rect(vp.left + 18.0, sy, vp.left + 18.0 + sw, sy + 12.0),
                    6.0,
                    app.phase_radians as f32 + i as f32 * 0.35,
                    fade,
                );
            }
            app.lyrics_max_scroll = 0.0;
        }
        LyricsState::NotFound => {
            draw_text_aligned(dc, &gpu.styles.body, "No synced lyrics available for this track.", vp, rgba(255, 255, 255, 0.42 * fade), DWRITE_TEXT_ALIGNMENT_CENTER, false);
            app.lyrics_max_scroll = 0.0;
        }
        LyricsState::Synced => {
            let max_text_w_ltr = ((vp.right - vp.left - 20.0) / 1.08).max(80.0);
            let max_text_w_rtl = ((vp.right - vp.left - 36.0) / 1.08).max(80.0);
            let vp_h = (vp.bottom - vp.top).max(40.0);
            let lines_snap = app.current_lyrics.lines.clone();
            let mut row_heights = Vec::with_capacity(lines_snap.len());
            let mut y_starts = Vec::with_capacity(lines_snap.len());
            let mut acc_y = 0.0_f32;
            for line in &lines_snap {
                y_starts.push(acc_y);
                let measure_w = if contains_arabic_rtl(&line.text) {
                    max_text_w_rtl
                } else {
                    max_text_w_ltr
                };
                let mh = measure_wrapped_height(gpu, &gpu.styles.lyric_active, &line.text, measure_w);
                let rh = (mh * 1.08 + 8.0).clamp(26.0, 72.0);
                row_heights.push(rh);
                acc_y += rh;
            }
            app.lyrics_max_scroll = acc_y.max(0.0);

            // Dead-center active wrapped lyric row vertically (1-line or 2-line) across entire song
            if get_tick_ms() >= app.lyrics_manual_until {
                if let Some(aidx) = app.lyric_active_idx {
                    if let (Some(&sy), Some(&sh)) = (y_starts.get(aidx), row_heights.get(aidx)) {
                        let target_scroll = sy + sh * 0.5;
                        app.lyrics_scroll.set_target(target_scroll);
                    }
                }
            }

            let scroll = app.lyrics_scroll.value;
            let center_origin_y = vp.top + vp_h * 0.5;
            let cur_idx = app.lyric_active_idx;
            let prev_idx = app.lyric_prev_idx;
            let t = app.lyric_line_t.value.clamp(0.0, 1.0);
            let cursor_log_x = cx + (app.cursor_pos.0 - cx) / sc;
            let cursor_log_y = (app.cursor_pos.1 - app.notch_top_y_dip) / sc;

            let mask_brush = create_vertical_fade_mask(dc, vp.top, vp.bottom, 0.16);
            let mut layer_params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: vp,
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(mask_brush.map(|b| b.into())),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&layer_params, None);
            std::mem::ManuallyDrop::drop(&mut layer_params.opacityBrush);

            let base_tx = notch_base_tx(app, cx, sc);
            for (i, line) in lines_snap.iter().enumerate() {
                let rh = row_heights[i];
                let ly = center_origin_y + y_starts[i] - scroll;
                if ly + rh < vp.top - 14.0 || ly > vp.bottom + 14.0 {
                    continue;
                }

                let row_hovered = interactive
                    && cursor_log_x >= vp.left
                    && cursor_log_x <= vp.right
                    && cursor_log_y >= ly.max(vp.top)
                    && cursor_log_y <= (ly + rh).min(vp.bottom);

                if row_hovered {
                    fill_rounded(
                        dc,
                        rect(vp.left - 2.0, ly + 1.0, vp.right - 2.0, ly + rh - 2.0),
                        8.0,
                        rgba(255, 255, 255, 0.08 * fade),
                    );
                }

                let active_amt = if cur_idx == Some(i) {
                    t
                } else if prev_idx == Some(i) {
                    1.0 - t
                } else {
                    0.0
                };

                let is_past = cur_idx.is_some_and(|c| i < c);
                let base_alpha = if row_hovered {
                    0.82
                } else if is_past {
                    0.30
                } else {
                    0.50
                };
                let alpha = lerp(base_alpha, 0.99, active_amt) * fade;
                let col = rgba_f(
                    lerp(0.86, lerp(1.0, acc_r, 0.22), active_amt),
                    lerp(0.87, lerp(1.0, acc_g, 0.22), active_amt),
                    lerp(0.90, lerp(1.0, acc_b, 0.22), active_amt),
                    alpha,
                );

                let is_active_karaoke = cur_idx == Some(i) && !app.is_ultra_battery_saver();
                let line_scale = 1.0 + 0.075 * active_amt;
                let is_rtl = contains_arabic_rtl(&line.text);
                let anchor_y = ly + rh * 0.5;
                if is_active_karaoke {
                    let prog = crate::widgets::lyrics::compute_lyric_line_progress(
                        &lines_snap,
                        i,
                        (app.media.live_position_ms() + app.lyrics_offset_ms).max(0),
                    );
                    let dim_col = rgba_f(col.r, col.g, col.b, alpha * 0.42);
                    let span_rect = if is_rtl {
                        let (rtl_left, anchor_x) = padded_rtl_lyric_span(vp.left, vp.right, line_scale);
                        dc.SetTransform(&(scale_around_point(anchor_x, anchor_y, line_scale) * base_tx));
                        rect(rtl_left, ly + 2.0, anchor_x, ly + rh)
                    } else {
                        let anchor_x = vp.left + 2.0;
                        dc.SetTransform(&(scale_around_point(anchor_x, anchor_y, line_scale) * base_tx));
                        let scaled_right = vp.left + 2.0 + ((vp.right - vp.left - 18.0) / line_scale);
                        rect(vp.left + 2.0, ly + 2.0, scaled_right, ly + rh)
                    };
                    draw_wrapped_text_rtl(dc, &gpu.styles.lyric_active, &line.text, span_rect, dim_col, is_rtl);
                    let span_w = (span_rect.right - span_rect.left).max(1.0);
                    let meas_w = measure_single_line_w_bidi(&gpu.dwrite, &gpu.styles.lyric_active, &line.text, rh, is_rtl).min(span_w);
                    let feather = (meas_w * 0.16).clamp(10.0, 26.0);
                    let (kx0, kx1) = if is_rtl {
                        let front = span_rect.right - prog * (meas_w + feather);
                        (front + feather, front)
                    } else {
                        let front = span_rect.left + prog * (meas_w + feather);
                        (front - feather, front)
                    };
                    if let Some(kmask) = create_horizontal_alpha_mask(dc, &[(0.0, 1.0), (1.0, 0.0)], kx0, kx1) {
                        let mut klp = D2D1_LAYER_PARAMETERS1 {
                            contentBounds: span_rect,
                            geometricMask: std::mem::ManuallyDrop::new(None),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: Matrix3x2::identity(),
                            opacity: 1.0,
                            opacityBrush: std::mem::ManuallyDrop::new(Some(kmask.into())),
                            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                        };
                        dc.PushLayer(&klp, None);
                        std::mem::ManuallyDrop::drop(&mut klp.opacityBrush);
                        draw_wrapped_text_rtl(dc, &gpu.styles.lyric_active, &line.text, span_rect, col, is_rtl);
                        dc.PopLayer();
                    } else {
                        draw_wrapped_text_rtl(dc, &gpu.styles.lyric_active, &line.text, span_rect, col, is_rtl);
                    }
                } else if is_rtl {
                    let (rtl_left, anchor_x) = padded_rtl_lyric_span(vp.left, vp.right, line_scale);
                    dc.SetTransform(&(scale_around_point(anchor_x, anchor_y, line_scale) * base_tx));
                    draw_wrapped_text_rtl(
                        dc,
                        &gpu.styles.lyric_active,
                        &line.text,
                        rect(rtl_left, ly + 2.0, anchor_x, ly + rh),
                        col,
                        true,
                    );
                } else {
                    let anchor_x = vp.left + 2.0;
                    dc.SetTransform(&(scale_around_point(anchor_x, anchor_y, line_scale) * base_tx));
                    let scaled_right = vp.left + 2.0 + ((vp.right - vp.left - 18.0) / line_scale);
                    draw_wrapped_text_rtl(
                        dc,
                        &gpu.styles.lyric_active,
                        &line.text,
                        rect(vp.left + 2.0, ly + 2.0, scaled_right, ly + rh),
                        col,
                        false,
                    );
                }

                if interactive && ly + rh > vp.top + 4.0 && ly < vp.bottom - 4.0 {
                    let hit_t = ly.max(vp.top);
                    let hit_b = (ly + rh).min(vp.bottom);
                    if hit_b - hit_t >= 8.0 {
                        push_hit(
                            app,
                            cx,
                            sc,
                            vp.left,
                            hit_t,
                            vp.right - vp.left - 4.0,
                            hit_b - hit_t,
                            UiAction::MediaSeekMs(line.time_ms),
                        );
                    }
                }
            }
            dc.SetTransform(&base_tx);
            dc.PopLayer();
        }
        LyricsState::Plain => {
            let max_text_w_ltr = (vp.right - vp.left - 12.0).max(80.0);
            let max_text_w_rtl = (vp.right - vp.left - 36.0).max(80.0);
            let lines_snap = app.current_lyrics.plain_lines.clone();
            let mut acc_y = 8.0_f32;
            let mut y_starts = Vec::with_capacity(lines_snap.len());
            let mut row_heights = Vec::with_capacity(lines_snap.len());
            for line in &lines_snap {
                y_starts.push(acc_y);
                let measure_w = if contains_arabic_rtl(line) {
                    max_text_w_rtl
                } else {
                    max_text_w_ltr
                };
                let mh = measure_wrapped_height(gpu, &gpu.styles.body, line, measure_w);
                let rh = (mh + 4.0).clamp(22.0, 44.0);
                row_heights.push(rh);
                acc_y += rh;
            }
            app.lyrics_max_scroll = (acc_y - (vp.bottom - vp.top)).max(0.0);
            let scroll = app.lyrics_scroll.value;

            let mask_brush = create_vertical_fade_mask(dc, vp.top, vp.bottom, 0.14);
            let mut layer_params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: vp,
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(mask_brush.map(|b| b.into())),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&layer_params, None);
            std::mem::ManuallyDrop::drop(&mut layer_params.opacityBrush);
            for (i, line) in lines_snap.iter().enumerate() {
                let rh = row_heights[i];
                let ly = vp.top + y_starts[i] - scroll;
                if ly + rh < vp.top - 10.0 || ly > vp.bottom + 10.0 {
                    continue;
                }
                let is_rtl = contains_arabic_rtl(line);
                let line_rect = if is_rtl {
                    rect(vp.left + 18.0, ly, vp.right - 18.0, ly + rh)
                } else {
                    rect(vp.left, ly, vp.right - 6.0, ly + rh)
                };
                draw_wrapped_text_rtl(
                    dc,
                    &gpu.styles.body,
                    line,
                    line_rect,
                    rgba(255, 255, 255, 0.78 * fade),
                    is_rtl,
                );
            }
            dc.PopLayer();
        }
    }
}

pub(super) unsafe fn draw_transport_buttons(
    dc: &ID2D1DeviceContext,
    app: &mut AppState,
    cx_scale: f32,
    sc: f32,
    center_x: f32,
    y: f32,
    playing: bool,
    fade: f32,
    interactive: bool,
) {
    let base_tx = notch_base_tx(app, cx_scale, sc);
    let btns = [
        (center_x - 52.0, 0u8, UiAction::MediaPrev),
        (center_x - 17.0, 1u8, UiAction::MediaPlayPause),
        (center_x + 22.0, 2u8, UiAction::MediaNext),
    ];
    for (bx, kind, act) in btns {
        let primary = kind == 1;
        let bw = if primary { 34.0 } else { 30.0 };
        let bh = if primary { 34.0 } else { 30.0 };
        let by = if primary { y } else { y + 2.0 };
        let ic_x = bx + bw * 0.5;
        let ic_y = by + bh * 0.5;

        let id = action_control_id(&act);
        let (hov, prs) = app.control_anim(id);
        // Lock transport button coordinates so hover never shifts/jumps any button;
        // omit Play/Pause glow halo and keep crisp click-only recoil + directional skip chevrons.
        let t_scale = lerp(1.0, 0.93, prs) * if primary { 1.16 } else { 1.0 };

        dc.SetTransform(&(scale_around_point(ic_x, ic_y, t_scale) * base_tx));

        let fg = rgba(255, 255, 255, lerp(if primary { 0.94 } else { 0.82 }, 1.0, hov) * fade);

        match kind {
            0 => {
                let kx = app.media_prev_kick.value.clamp(-6.0, 6.0);
                draw_vector_prev(dc, ic_x + kx, ic_y, fg);
                let skip_a = (kx.abs() / 3.2).clamp(0.0, 0.78) * fade;
                if skip_a > 0.04 {
                    draw_vector_chevron(dc, ic_x - 10.5 + kx * 1.4, ic_y, true, rgba(255, 255, 255, skip_a));
                }
            }
            1 => {
                let morph_t = if app.play_pause_t.is_settled() {
                    if playing { 1.0 } else { 0.0 }
                } else {
                    app.play_pause_t.value
                };
                draw_vector_play_pause_morph(dc, ic_x, ic_y, morph_t, fg);
            }
            _ => {
                let kx = app.media_next_kick.value.clamp(-6.0, 6.0);
                draw_vector_next(dc, ic_x + kx, ic_y, fg);
                let skip_a = (kx.abs() / 3.2).clamp(0.0, 0.78) * fade;
                if skip_a > 0.04 {
                    draw_vector_chevron(dc, ic_x + 10.5 + kx * 1.4, ic_y, false, rgba(255, 255, 255, skip_a));
                }
            }
        }
        if interactive {
            push_hit(app, cx_scale, sc, bx - 2.0, by - 2.0, bw + 4.0, bh + 4.0, act);
        }
    }
    dc.SetTransform(&base_tx);
}


#[inline]
pub(super) fn padded_rtl_lyric_span(vp_left: f32, vp_right: f32, line_scale: f32) -> (f32, f32) {
    let pad_x = 18.0_f32;
    let anchor_x = vp_right - pad_x;
    let safe_w = (vp_right - vp_left - pad_x * 2.0).max(80.0);
    let rtl_left = anchor_x - (safe_w / line_scale.max(1.0));
    (rtl_left, anchor_x)
}
