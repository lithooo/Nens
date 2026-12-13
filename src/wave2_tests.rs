use crate::app::{
    parse_custom_duration_mm_ss, CarouselPage, NotchLifecycle, CUSTOM_TIMER_MAX_SECS,
    CUSTOM_TIMER_MIN_SECS,
};
use crate::config::AppConfig;
use crate::render::ui::{effective_media_ambient_glow, is_media_ambient_allowed};
use crate::widgets::transform_studio::TransformTool;
use crate::win32::transform_window::{settings_visibility_for_tool, TransformSettingsVisibility};

#[test]
fn custom_timer_mm_ss_parsing_and_clamping() {
    // Sub-minute values (< 60s) must be preserved accurately without clamping up to 60s.
    assert_eq!(parse_custom_duration_mm_ss("00:30"), Some(30));
    assert_eq!(parse_custom_duration_mm_ss(":45"), Some(45));
    assert_eq!(parse_custom_duration_mm_ss("30s"), Some(30));
    assert_eq!(parse_custom_duration_mm_ss("30S"), Some(30));
    assert_eq!(parse_custom_duration_mm_ss("1s"), Some(CUSTOM_TIMER_MIN_SECS));
    assert_eq!(parse_custom_duration_mm_ss("00:01"), Some(1));

    // Standard MM:SS, minute-suffixed, and bare minute inputs.
    assert_eq!(parse_custom_duration_mm_ss("07:30"), Some(450));
    assert_eq!(parse_custom_duration_mm_ss("12:00"), Some(720));
    assert_eq!(parse_custom_duration_mm_ss(" 05 : 09 "), Some(309));
    assert_eq!(parse_custom_duration_mm_ss("25m"), Some(1500));
    assert_eq!(parse_custom_duration_mm_ss("15"), Some(900));

    // Upper-bound clamping at CUSTOM_TIMER_MAX_SECS (180m = 10800s).
    assert_eq!(
        parse_custom_duration_mm_ss("200:00"),
        Some(CUSTOM_TIMER_MAX_SECS)
    );
    assert_eq!(
        parse_custom_duration_mm_ss("999m"),
        Some(CUSTOM_TIMER_MAX_SECS)
    );
    assert_eq!(
        parse_custom_duration_mm_ss("99999s"),
        Some(CUSTOM_TIMER_MAX_SECS)
    );

    // Invalid, empty, zero, and negative inputs must return None.
    assert_eq!(parse_custom_duration_mm_ss(""), None);
    assert_eq!(parse_custom_duration_mm_ss("   "), None);
    assert_eq!(parse_custom_duration_mm_ss("0"), None);
    assert_eq!(parse_custom_duration_mm_ss("00:00"), None);
    assert_eq!(parse_custom_duration_mm_ss("0s"), None);
    assert_eq!(parse_custom_duration_mm_ss("-5"), None);
    assert_eq!(parse_custom_duration_mm_ss("-01:00"), None);
    assert_eq!(parse_custom_duration_mm_ss("1:2:3"), None);
    assert_eq!(parse_custom_duration_mm_ss("abc"), None);
    assert_eq!(parse_custom_duration_mm_ss("10:xx"), None);
}

#[test]
fn media_ambient_glow_gating_isolates_media_tab_and_toggle() {
    // Non-Media tabs must always get zero ambient glow even when expanded with playing media.
    let non_media_pages = [
        CarouselPage::Focus,
        CarouselPage::Record,
        CarouselPage::Ai,
        CarouselPage::Shelf,
        CarouselPage::Prayer,
        CarouselPage::Mirror,
    ];
    for page in non_media_pages {
        assert!(!is_media_ambient_allowed(
            NotchLifecycle::Expanded,
            page,
            true,
            false
        ));
        assert_eq!(
            effective_media_ambient_glow(
                NotchLifecycle::Expanded,
                page,
                true,
                1.0,
                true,
                1.0,
                false
            ),
            0.0
        );
    }

    // Closed idle/recording/peek states must get zero ambient glow even when active_page is Music.
    for lifecycle in [
        NotchLifecycle::Collapsed,
        NotchLifecycle::Hidden,
        NotchLifecycle::EyesPeek,
    ] {
        assert!(!is_media_ambient_allowed(
            lifecycle,
            CarouselPage::Music,
            true,
            false
        ));
        assert_eq!(
            effective_media_ambient_glow(
                lifecycle,
                CarouselPage::Music,
                true,
                1.0,
                true,
                1.0,
                false
            ),
            0.0
        );
    }

    // Notification/lightbox/onboarding overlays must suppress ambient glow on the Media tab.
    assert!(!is_media_ambient_allowed(
        NotchLifecycle::Expanded,
        CarouselPage::Music,
        true,
        true
    ));
    assert_eq!(
        effective_media_ambient_glow(
            NotchLifecycle::Expanded,
            CarouselPage::Music,
            true,
            1.0,
            true,
            1.0,
            true
        ),
        0.0
    );

    // Config toggle OFF must completely disable Media-tab ambient glow.
    assert!(!is_media_ambient_allowed(
        NotchLifecycle::Expanded,
        CarouselPage::Music,
        false,
        false
    ));
    assert_eq!(
        effective_media_ambient_glow(
            NotchLifecycle::Expanded,
            CarouselPage::Music,
            false,
            1.0,
            true,
            1.0,
            false
        ),
        0.0
    );

    // Config toggle ON + Expanded + Music + no overlay enables glow only with an active session & strength > 0.01.
    assert!(is_media_ambient_allowed(
        NotchLifecycle::Expanded,
        CarouselPage::Music,
        true,
        false
    ));
    assert_eq!(
        effective_media_ambient_glow(
            NotchLifecycle::Expanded,
            CarouselPage::Music,
            true,
            1.0,
            false,
            1.0,
            false
        ),
        0.0
    );
    assert_eq!(
        effective_media_ambient_glow(
            NotchLifecycle::Expanded,
            CarouselPage::Music,
            true,
            0.01,
            true,
            1.0,
            false
        ),
        0.0
    );
    let glow = effective_media_ambient_glow(
        NotchLifecycle::Expanded,
        CarouselPage::Music,
        true,
        0.8,
        true,
        0.5,
        false,
    );
    assert!((glow - 0.4).abs() < 1e-5);

    // Backward compatibility: legacy config JSON without `media_ambient_glow` defaults to true.
    assert!(AppConfig::default().media_ambient_glow);
    let mut legacy_val = serde_json::to_value(AppConfig::default()).expect("serialize default");
    if let Some(obj) = legacy_val.as_object_mut() {
        obj.remove("media_ambient_glow");
    }
    let legacy: AppConfig =
        serde_json::from_value(legacy_val).expect("legacy config without media_ambient_glow parses");
    assert!(legacy.media_ambient_glow);
}

fn assert_no_media_or_image_controls(vis: TransformSettingsVisibility) {
    assert!(!vis.show_quality);
    assert!(!vis.show_resize_scale);
    assert!(!vis.show_rotate_ops);
    assert!(!vis.show_bg_tolerance);
    assert!(!vis.show_pdf_page_range);
    assert!(!vis.show_pdf_rotate_deg);
    assert!(!vis.show_pdf_img_format);
    assert!(!vis.show_trim_range);
    assert!(!vis.show_image_formats);
    assert!(!vis.show_video_format);
    assert!(!vis.show_video_resolution);
    assert!(!vis.show_audio_format);
    assert!(!vis.show_audio_bitrate);
    assert!(!vis.show_presets);
}

#[test]
fn transform_studio_context_aware_settings_visibility() {
    // CombinePdf, Zip, and StripMeta must hide all irrelevant image/video/audio/preset controls.
    for tool in [
        TransformTool::CombinePdf,
        TransformTool::Zip,
        TransformTool::StripMeta,
    ] {
        let vis = settings_visibility_for_tool(tool);
        assert_no_media_or_image_controls(vis);
        assert!(!vis.show_rename_prefix);
        assert!(vis.show_save_target);
    }

    // Rename shows only rename prefix + save target, hiding all image/video/audio/pdf controls.
    let rename_vis = settings_visibility_for_tool(TransformTool::Rename);
    assert_no_media_or_image_controls(rename_vis);
    assert!(rename_vis.show_rename_prefix);
    assert!(rename_vis.show_save_target);

    // Image Convert shows image formats, quality, presets, and save target (no video/audio/rename).
    let convert_vis = settings_visibility_for_tool(TransformTool::Convert);
    assert!(convert_vis.show_image_formats);
    assert!(convert_vis.show_quality);
    assert!(convert_vis.show_presets);
    assert!(convert_vis.show_save_target);
    assert!(!convert_vis.show_video_format);
    assert!(!convert_vis.show_video_resolution);
    assert!(!convert_vis.show_audio_format);
    assert!(!convert_vis.show_rename_prefix);

    // VideoResize shows video resolution + save target, hiding image formats & presets.
    let vresize_vis = settings_visibility_for_tool(TransformTool::VideoResize);
    assert!(vresize_vis.show_video_resolution);
    assert!(vresize_vis.show_save_target);
    assert!(!vresize_vis.show_image_formats);
    assert!(!vresize_vis.show_presets);
    assert!(!vresize_vis.show_video_format);

    // VideoTrim shows trim range + save target, hiding image formats & video resolution.
    let vtrim_vis = settings_visibility_for_tool(TransformTool::VideoTrim);
    assert!(vtrim_vis.show_trim_range);
    assert!(vtrim_vis.show_save_target);
    assert!(!vtrim_vis.show_image_formats);
    assert!(!vtrim_vis.show_video_resolution);
    assert!(!vtrim_vis.show_video_format);

    // Quick destination tools have no extra settings controls.
    for tool in [TransformTool::SendToPhone, TransformTool::AddToShelf] {
        let vis = settings_visibility_for_tool(tool);
        assert_no_media_or_image_controls(vis);
        assert!(!vis.show_rename_prefix);
        assert!(!vis.show_save_target);
    }
}

#[path = "wave4_tests.rs"]
mod wave4_tests;

#[path = "wave5_tests.rs"]
mod wave5_tests;

#[path = "wave7_tests.rs"]
mod wave7_tests;
