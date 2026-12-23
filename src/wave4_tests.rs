use std::path::{Path, PathBuf};

use crate::app::{
    classify_mascot_context_wave4, resolve_closed_notch_scroll, AppState, CarouselPage,
    ClosedNotchWheelOutcome, MascotContextOverride, ShelfMode,
};
use crate::config::{AiProvider, AppConfig, ClosedNotchScrollAction, UiSoundProfile};
use crate::widgets::gemini::{
    active_ai_provider_config, build_ollama_chat_body, build_openai_chat_body,
    format_local_ai_error, join_ai_endpoint_path, parse_ai_base_url, parse_ollama_ndjson_line,
    parse_ollama_tags_response, parse_openai_models_response, parse_openai_sse_data_line,
    set_active_ai_provider_config, AiTurn, AttachmentKind, ImageAttachment, UniversalAttachment,
};
use crate::widgets::shelf::{
    collect_ready_download_paths, is_duplicate_in_received_dir, is_ignored_partial_download,
    should_auto_shelf_download, ShelfEntry, ShelfStore,
};
use crate::widgets::transform_studio::{
    batch_progress_fraction, binary_search_max_quality_under_target, build_batch_queue,
    calculate_video_target_bitrates, BatchItemStatus, TargetSizePreset, TransformTool,
};
use crate::widgets::ui_sounds::{
    peak_amplitude_for_profile, synthesize_wav_for_profile, UiSoundKind,
};
use crate::win32::fullscreen::{
    enumerate_monitors, evaluate_fullscreen_suppression, is_known_browser_window_class,
    is_known_game_window_class, FullscreenDecision, FullscreenProbe,
};
use crate::win32::transform_window::settings_visibility_for_tool;

#[test]
fn wave4_config_serde_defaults_preserve_legacy_json() {
    let mut val = serde_json::to_value(AppConfig::default()).expect("serialize default AppConfig");
    let obj = val.as_object_mut().expect("AppConfig JSON object");
    for key in [
        "ui_sound_profile",
        "ui_sound_volume",
        "closed_notch_scroll_action",
        "gaming_mode_enabled",
        "downloads_auto_shelf_enabled",
        "downloads_auto_shelf_ttl_mins",
        "ai_provider",
        "local_ai_base_url",
        "local_ai_model",
    ] {
        obj.remove(key);
    }

    let parsed: AppConfig = serde_json::from_value(val).expect("legacy JSON without Wave 4 keys");
    assert_eq!(parsed.ui_sound_profile, UiSoundProfile::SoftMinimal);
    assert!((parsed.ui_sound_volume - 0.75).abs() < 1e-6);
    assert_eq!(
        parsed.closed_notch_scroll_action,
        ClosedNotchScrollAction::Volume
    );
    assert!(parsed.gaming_mode_enabled);
    assert!(parsed.downloads_auto_shelf_enabled);
    assert_eq!(parsed.downloads_auto_shelf_ttl_mins, 5);
    assert_eq!(parsed.ai_provider, AiProvider::GeminiCloud);
    assert!(parsed.local_ai_base_url.is_empty());
    assert!(parsed.local_ai_model.is_empty());

    let mut ollama_cfg = parsed.clone();
    ollama_cfg.ai_provider = AiProvider::OllamaLocal;
    assert_eq!(
        ollama_cfg.effective_local_ai_base_url(),
        "http://127.0.0.1:11434"
    );
    ollama_cfg.local_ai_base_url = "http://127.0.0.1:11435/".into();
    assert_eq!(
        ollama_cfg.effective_local_ai_base_url(),
        "http://127.0.0.1:11435"
    );

    let mut lm_cfg = parsed;
    lm_cfg.ai_provider = AiProvider::LmStudioLocal;
    assert_eq!(
        lm_cfg.effective_local_ai_base_url(),
        "http://127.0.0.1:1234/v1"
    );
}

#[test]
fn wave4_ui_sound_profiles_synthesize_distinct_scaled_wavs() {
    let active_profiles = [
        UiSoundProfile::SoftMinimal,
        UiSoundProfile::GlassTap,
        UiSoundProfile::CrispMechanical,
        UiSoundProfile::ApplePop,
    ];
    let kinds = [
        UiSoundKind::NotchExpand,
        UiSoundKind::TabSwitch,
        UiSoundKind::PhoneFileReceived,
        UiSoundKind::ClipboardSynced,
        UiSoundKind::TimerComplete,
    ];

    for kind in kinds {
        let off_wav = synthesize_wav_for_profile(kind, UiSoundProfile::Off, 1.0);
        assert_eq!(&off_wav[0..4], b"RIFF");
        assert_eq!(&off_wav[8..12], b"WAVE");
        assert_eq!(
            peak_amplitude_for_profile(kind, UiSoundProfile::Off, 1.0),
            0
        );

        let mut profile_wavs = Vec::new();
        for profile in active_profiles {
            let wav = synthesize_wav_for_profile(kind, profile, 0.75);
            assert!(wav.len() > 44);
            // Stereo 48kHz 16-bit PCM = 4 bytes per frame
            assert_eq!((wav.len() - 44) % 4, 0);
            let sample_rate = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]);
            let channels = u16::from_le_bytes([wav[22], wav[23]]);
            let bits_per_sample = u16::from_le_bytes([wav[34], wav[35]]);
            assert_eq!(sample_rate, 48_000);
            assert_eq!(channels, 2);
            assert_eq!(bits_per_sample, 16);

            let p0 = peak_amplitude_for_profile(kind, profile, 0.0);
            let p_nan = peak_amplitude_for_profile(kind, profile, f32::NAN);
            let p25 = peak_amplitude_for_profile(kind, profile, 0.25);
            let p75 = peak_amplitude_for_profile(kind, profile, 0.75);
            let p100 = peak_amplitude_for_profile(kind, profile, 1.0);
            let p_over = peak_amplitude_for_profile(kind, profile, 4.0);
            assert_eq!(p0, 0);
            assert_eq!(p_nan, 0);
            assert!(p25 > 0);
            assert!(p75 > p25);
            assert!(p100 > p75);
            assert_eq!(p_over, p100);
            assert!(p100 < 32_767);

            profile_wavs.push(wav);
        }

        // Every active sound profile must produce a genuinely distinct waveform
        for i in 0..profile_wavs.len() {
            for j in (i + 1)..profile_wavs.len() {
                assert_ne!(profile_wavs[i], profile_wavs[j]);
            }
        }
    }
}

#[test]
fn wave4_closed_notch_scroll_dispatch_covers_all_actions_and_bounds() {
    for action in ClosedNotchScrollAction::ALL {
        assert_eq!(
            resolve_closed_notch_scroll(action, 1.0, false),
            ClosedNotchWheelOutcome::None
        );
        assert_eq!(
            resolve_closed_notch_scroll(action, 0.0, true),
            ClosedNotchWheelOutcome::None
        );
        assert_eq!(
            resolve_closed_notch_scroll(action, f32::NAN, true),
            ClosedNotchWheelOutcome::None
        );
    }

    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::Disabled, -1.0, true),
        ClosedNotchWheelOutcome::None
    );

    match resolve_closed_notch_scroll(ClosedNotchScrollAction::Volume, 1.0, true) {
        ClosedNotchWheelOutcome::AdjustVolume { delta_ratio } => {
            assert!((delta_ratio - 0.04).abs() < 1e-6);
        }
        other => panic!("unexpected Volume up outcome: {other:?}"),
    }
    match resolve_closed_notch_scroll(ClosedNotchScrollAction::Volume, -1.0, true) {
        ClosedNotchWheelOutcome::AdjustVolume { delta_ratio } => {
            assert!((delta_ratio + 0.04).abs() < 1e-6);
        }
        other => panic!("unexpected Volume down outcome: {other:?}"),
    }

    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::Brightness, 1.0, true),
        ClosedNotchWheelOutcome::AdjustBrightness { delta_pct: 5 }
    );
    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::Brightness, -1.0, true),
        ClosedNotchWheelOutcome::AdjustBrightness { delta_pct: -5 }
    );
    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::MediaTrack, 1.0, true),
        ClosedNotchWheelOutcome::MediaNext
    );
    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::MediaTrack, -1.0, true),
        ClosedNotchWheelOutcome::MediaPrev
    );
    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::SwitchTab, 1.0, true),
        ClosedNotchWheelOutcome::SwitchTabPrev
    );
    assert_eq!(
        resolve_closed_notch_scroll(ClosedNotchScrollAction::SwitchTab, -1.0, true),
        ClosedNotchWheelOutcome::SwitchTabNext
    );
}

#[test]
fn wave4_gaming_mode_suppression_and_mascot_context_rules() {
    // 1. Desktop shell never triggers suppression even when monitor-sized.
    let shell_probe = FullscreenProbe {
        quns_d3d_fullscreen: true,
        is_shell: true,
        covers_target_monitor: true,
        exact_monitor_cover: true,
        ..Default::default()
    };
    assert_eq!(
        evaluate_fullscreen_suppression(shell_probe, true, true),
        FullscreenDecision {
            hide_for_fullscreen: false,
            is_game_fullscreen: false,
        }
    );

    // 2. Exclusive Direct3D fullscreen triggers Gaming Mode immediately.
    let d3d_probe = FullscreenProbe {
        quns_d3d_fullscreen: true,
        ..Default::default()
    };
    assert_eq!(
        evaluate_fullscreen_suppression(d3d_probe, true, false),
        FullscreenDecision {
            hide_for_fullscreen: true,
            is_game_fullscreen: true,
        }
    );

    // 3. Borderless game window covering monitor triggers Gaming Mode.
    let borderless_game = FullscreenProbe {
        is_game_class: true,
        has_chrome: false,
        covers_target_monitor: true,
        exact_monitor_cover: true,
        ..Default::default()
    };
    assert_eq!(
        evaluate_fullscreen_suppression(borderless_game, true, false),
        FullscreenDecision {
            hide_for_fullscreen: true,
            is_game_fullscreen: true,
        }
    );

    // 4. Disabling Gaming Mode + hide_in_fullscreen restores visibility on the same borderless game.
    assert_eq!(
        evaluate_fullscreen_suppression(borderless_game, false, false),
        FullscreenDecision {
            hide_for_fullscreen: false,
            is_game_fullscreen: false,
        }
    );

    // 5. Maximized normal desktop browser does not falsely trigger Gaming Mode.
    let maximized_browser = FullscreenProbe {
        is_browser_class: true,
        has_chrome: true,
        is_zoomed: true,
        covers_target_monitor: true,
        exact_monitor_cover: false,
        ..Default::default()
    };
    assert_eq!(
        evaluate_fullscreen_suppression(maximized_browser, true, true),
        FullscreenDecision {
            hide_for_fullscreen: false,
            is_game_fullscreen: false,
        }
    );

    // 6. F11 browser fullscreen hides when hide_in_fullscreen is true without misclassifying as game.
    let f11_browser = FullscreenProbe {
        is_browser_class: true,
        has_chrome: false,
        covers_target_monitor: true,
        exact_monitor_cover: true,
        ..Default::default()
    };
    assert_eq!(
        evaluate_fullscreen_suppression(f11_browser, true, true),
        FullscreenDecision {
            hide_for_fullscreen: true,
            is_game_fullscreen: false,
        }
    );

    assert!(is_known_game_window_class("UnrealWindow"));
    assert!(is_known_game_window_class("UnityWndClass"));
    assert!(is_known_game_window_class("MyCustomGodotGame"));
    assert!(!is_known_game_window_class("Chrome_WidgetWin_1"));
    assert!(is_known_browser_window_class("Chrome_WidgetWin_1"));
    assert!(is_known_browser_window_class("MozillaWindowClass"));

    // 7. Mascot context classifier priority verification (strictly zero headphones).
    assert_eq!(
        classify_mascot_context_wave4(true, true, true, true, true, 2),
        MascotContextOverride::DragTrack
    );
    assert_eq!(
        classify_mascot_context_wave4(false, true, true, true, true, 2),
        MascotContextOverride::TransferJoy
    );
    assert_eq!(
        classify_mascot_context_wave4(false, false, true, true, true, 2),
        MascotContextOverride::LowBatteryAlert
    );
    assert_eq!(
        classify_mascot_context_wave4(false, false, false, true, true, 2),
        MascotContextOverride::PomodoroFocused
    );
    assert_eq!(
        classify_mascot_context_wave4(false, false, false, false, true, 2),
        MascotContextOverride::NotificationPeek
    );
    assert_eq!(
        classify_mascot_context_wave4(false, false, false, false, false, 2),
        MascotContextOverride::LateNightSleepy
    );
    assert_eq!(
        classify_mascot_context_wave4(false, false, false, false, false, 14),
        MascotContextOverride::None
    );
}

#[test]
fn wave4_downloads_watcher_filtering_dedup_and_5m_expiry() {
    let temp_root = std::env::temp_dir().join(format!(
        "mynotch_wave4_dl_test_{}",
        std::process::id()
    ));
    let recv_dir = temp_root.join("MyNotch").join("Received");
    let _ = std::fs::remove_dir_all(&temp_root);
    std::fs::create_dir_all(&recv_dir).expect("create temp received dir");
    std::fs::write(recv_dir.join("already_synced.jpg"), b"img").expect("seed received file");

    // Partial/temp/system files ignored
    for ignored in [
        "movie.mp4.crdownload",
        "installer.tmp",
        "archive.part",
        "opera.opdownload",
        "safari.download",
        "chunk.partial",
        ".hidden_dotfile",
        "~$Report.docx",
        "desktop.ini",
        "Thumbs.db",
        ".DS_Store",
    ] {
        assert!(
            is_ignored_partial_download(&temp_root.join(ignored)),
            "expected ignored: {ignored}"
        );
    }

    // Completed files allowed
    for allowed in ["notes.pdf", "clip.mp4", "photo.webp", "bundle.zip"] {
        assert!(
            !is_ignored_partial_download(&temp_root.join(allowed)),
            "expected allowed: {allowed}"
        );
    }

    // Duplicates inside Received dir or matching filename in Received dir are rejected
    assert!(is_duplicate_in_received_dir(
        &recv_dir.join("inside.png"),
        &recv_dir
    ));
    assert!(is_duplicate_in_received_dir(
        &temp_root.join("already_synced.jpg"),
        &recv_dir
    ));
    assert!(!should_auto_shelf_download(
        &temp_root.join("already_synced.jpg"),
        &recv_dir
    ));
    assert!(!should_auto_shelf_download(
        &temp_root.join("pending.crdownload"),
        &recv_dir
    ));

    let candidates = vec![
        temp_root.join("pending.crdownload"),
        temp_root.join("already_synced.jpg"),
        recv_dir.join("inside.png"),
        temp_root.join("Report.PDF"),
        temp_root.join("report.pdf"),
        temp_root.join("Photo.png"),
    ];
    let ready = collect_ready_download_paths(&candidates, &recv_dir);
    assert_eq!(ready.len(), 2);
    assert_eq!(ready[0], temp_root.join("Report.PDF"));
    assert_eq!(ready[1], temp_root.join("Photo.png"));

    // 5-minute TTL pruning: preserves pinned downloads, <5m downloads, and non-download manual entries
    let now = 1_750_000_000u64;
    let mut store = ShelfStore {
        items: vec![
            ShelfEntry::from_download_with_meta(temp_root.join("expired.pdf"), now - 300, false),
            ShelfEntry::from_download_with_meta(temp_root.join("pinned_old.pdf"), now - 3600, true),
            ShelfEntry::from_download_with_meta(temp_root.join("fresh.pdf"), now - 299, false),
            ShelfEntry::from_path_with_meta(PathBuf::from(r"C:\manual\keep.txt"), now - 3600, false),
        ],
    };
    let removed = store.prune_expired_downloads_in_memory(5, now);
    assert_eq!(removed, 1);
    assert_eq!(store.items.len(), 3);
    assert!(store.items.iter().all(|e| e.name != "expired.pdf"));
    assert!(store.items.iter().any(|e| e.name == "pinned_old.pdf" && e.pinned));
    assert!(store.items.iter().any(|e| e.name == "fresh.pdf"));
    assert!(store.items.iter().any(|e| e.name == "keep.txt"));

    let _ = std::fs::remove_dir_all(&temp_root);
}

#[test]
fn wave4_transform_studio_batch_queue_and_target_size_math() {
    let files = vec![
        PathBuf::from("photo_1.png"),
        PathBuf::from("photo_2.jpg"),
        PathBuf::from("photo_3.webp"),
        PathBuf::from("photo_4.png"),
    ];
    let queue = build_batch_queue(&files);
    assert_eq!(queue.len(), 4);
    assert_eq!(queue[0].name, "photo_1.png");
    assert!(queue.iter().all(|q| q.status == BatchItemStatus::Queued));

    assert_eq!(batch_progress_fraction(&[]), 0.0);
    let statuses = [
        BatchItemStatus::Done,
        BatchItemStatus::Processing,
        BatchItemStatus::Queued,
        BatchItemStatus::Queued,
    ];
    let frac = batch_progress_fraction(&statuses);
    assert!((frac - (1.45 / 4.0)).abs() < 1e-5);
    assert_eq!(
        batch_progress_fraction(&[BatchItemStatus::Done, BatchItemStatus::Cancelled]),
        1.0
    );

    // Target size presets & byte conversions
    assert_eq!(TargetSizePreset::Off.target_mb(), None);
    assert_eq!(TargetSizePreset::Off.target_bytes(), None);
    assert_eq!(TargetSizePreset::Under8Mb.target_mb(), Some(8.0));
    assert_eq!(
        TargetSizePreset::Under8Mb.target_bytes(),
        Some(8 * 1_048_576)
    );
    assert_eq!(
        TargetSizePreset::Under25Mb.target_bytes(),
        Some(25 * 1_048_576)
    );
    assert_eq!(TargetSizePreset::CustomMb(0.05).target_mb(), Some(0.2));
    assert_eq!(TargetSizePreset::CustomMb(9999.0).target_mb(), Some(4096.0));

    // Video bitrate estimator math (5% container overhead reservation + audio tiers)
    let target_8mb = TargetSizePreset::Under8Mb.target_bytes().unwrap();
    let plan_10s = calculate_video_target_bitrates(target_8mb, 10.0, true);
    // 8 MiB * 8 * 0.95 / 10 / 1000 = 6375 kbps
    assert_eq!(plan_10s.total_kbps, 6375);
    assert_eq!(plan_10s.audio_kbps, 128);
    assert_eq!(plan_10s.video_kbps, 6247);
    assert!(plan_10s.fits_target);

    let plan_muted = calculate_video_target_bitrates(target_8mb, 10.0, false);
    assert_eq!(plan_muted.audio_kbps, 0);
    assert_eq!(plan_muted.video_kbps, 6375);

    // Very long duration exceeding target budget at minimum bitrates flags fits_target = false
    let plan_too_long = calculate_video_target_bitrates(target_8mb, 1000.0, true);
    assert!(!plan_too_long.fits_target);
    assert_eq!(plan_too_long.video_kbps, 120);

    // Binary search quality estimator
    let q_exact = binary_search_max_quality_under_target(10, 95, 500_000, |q| (q as usize) * 8_000);
    assert_eq!(q_exact, Some(62)); // 62 * 8000 = 496_000 <= 500_000; 63 * 8000 = 504_000
    assert_eq!(
        binary_search_max_quality_under_target(10, 95, 1_000, |q| (q as usize) * 8_000),
        None
    );
    assert_eq!(
        binary_search_max_quality_under_target(95, 10, 500_000, |_| 100),
        None
    );
    assert_eq!(
        binary_search_max_quality_under_target(10, 95, 1_000_000, |q| (q as usize) * 8_000),
        Some(95)
    );

    // Target size visibility context-awareness
    assert!(settings_visibility_for_tool(TransformTool::Compress).show_target_size);
    assert!(settings_visibility_for_tool(TransformTool::VideoCompress).show_target_size);
    assert!(!settings_visibility_for_tool(TransformTool::CombinePdf).show_target_size);
    assert!(!settings_visibility_for_tool(TransformTool::Zip).show_target_size);
}

#[test]
fn wave4_local_ai_ollama_and_lmstudio_request_and_stream_parsing() {
    // URL parsing & path joining
    let ep_ollama = parse_ai_base_url("", AiProvider::OllamaLocal).expect("default ollama url");
    assert!(!ep_ollama.is_https);
    assert_eq!(ep_ollama.host, "127.0.0.1");
    assert_eq!(ep_ollama.port, 11434);
    assert_eq!(ep_ollama.base_path, "");
    assert_eq!(
        join_ai_endpoint_path(&ep_ollama.base_path, "/api/chat"),
        "/api/chat"
    );

    let ep_lm = parse_ai_base_url("", AiProvider::LmStudioLocal).expect("default lm studio url");
    assert!(!ep_lm.is_https);
    assert_eq!(ep_lm.host, "127.0.0.1");
    assert_eq!(ep_lm.port, 1234);
    assert_eq!(ep_lm.base_path, "/v1");
    // Must not duplicate `/v1`
    assert_eq!(
        join_ai_endpoint_path(&ep_lm.base_path, "/v1/chat/completions"),
        "/v1/chat/completions"
    );
    assert_eq!(
        join_ai_endpoint_path("/proxy", "/v1/models"),
        "/proxy/v1/models"
    );
    assert!(parse_ai_base_url("http://127.0.0.1:badport", AiProvider::OllamaLocal).is_err());

    let prev = active_ai_provider_config();
    set_active_ai_provider_config(
        AiProvider::OllamaLocal,
        "http://127.0.0.1:11434".into(),
        "llama3.2".into(),
    );
    let cur = active_ai_provider_config();
    assert_eq!(cur.provider, AiProvider::OllamaLocal);
    assert_eq!(cur.local_model, "llama3.2");
    set_active_ai_provider_config(prev.provider, prev.base_url, prev.local_model);

    // Ollama request payload + NDJSON stream + /api/tags parsing
    let turns = vec![AiTurn {
        prompt: "Hi".into(),
        attachment_labels: vec![],
        has_image: false,
        has_voice: false,
        response: Some(Ok("Hello!".into())),
        model_used: "llama3.2".into(),
        fallback_from: None,
        web_grounded: false,
        latency_ms: None,
        input_tokens: None,
        output_tokens: None,
        sources: vec![],
    }];
    let atts = vec![UniversalAttachment {
        id: 1,
        label: "snip.png".into(),
        mime_type: "image/png".into(),
        kind: AttachmentKind::Image,
        bytes: vec![1, 2, 3, 4],
        text_content: String::new(),
        size_bytes: 4,
    }];
    let ollama_body = build_ollama_chat_body(
        "llama3.2",
        &turns,
        "What is in this image?",
        &atts,
        "Be concise.",
        true,
    );
    assert_eq!(ollama_body["model"], "llama3.2");
    assert_eq!(ollama_body["stream"], true);
    let msgs = ollama_body["messages"].as_array().expect("messages array");
    assert_eq!(msgs.len(), 4); // system + user + assistant + user
    assert!(msgs[3]["images"].as_array().is_some_and(|a| a.len() == 1));

    let ol_chunk = parse_ollama_ndjson_line(
        r#"{"model":"llama3.2","message":{"role":"assistant","content":"Hel"},"done":false}"#,
    )
    .expect("ollama delta");
    assert_eq!(ol_chunk.text_delta.as_deref(), Some("Hel"));
    assert!(!ol_chunk.done);

    let ol_done = parse_ollama_ndjson_line(
        r#"{"model":"llama3.2","message":{"role":"assistant","content":"lo"},"done":true,"prompt_eval_count":18,"eval_count":9}"#,
    )
    .expect("ollama final");
    assert_eq!(ol_done.text_delta.as_deref(), Some("lo"));
    assert!(ol_done.done);
    assert_eq!(ol_done.input_tokens, Some(18));
    assert_eq!(ol_done.output_tokens, Some(9));
    assert!(parse_ollama_ndjson_line(r#"{"error":"model not found"}"#).is_err());

    let tags = parse_ollama_tags_response(
        r#"{"models":[{"name":"llama3.2:latest"},{"name":"qwen2.5:7b"},{"name":"llama3.2:latest"}]}"#,
    )
    .expect("ollama tags");
    assert_eq!(tags, vec!["llama3.2:latest", "qwen2.5:7b"]);
    assert!(parse_ollama_tags_response(r#"{"models":[]}"#).is_err());

    // LM Studio / OpenAI request payload + SSE stream + /v1/models parsing
    let img_att = UniversalAttachment::from_image(
        2,
        ImageAttachment {
            bytes: vec![9, 8, 7],
            mime_type: "image/png".into(),
            label: "cap.png".into(),
            width: 2,
            height: 2,
        },
    );
    let openai_body = build_openai_chat_body(
        "qwen2.5-vl-7b",
        &turns,
        "Describe",
        &[img_att],
        "System",
        true,
    );
    assert_eq!(openai_body["model"], "qwen2.5-vl-7b");
    let oa_msgs = openai_body["messages"].as_array().expect("openai messages");
    assert_eq!(oa_msgs.len(), 4);
    assert_eq!(oa_msgs[3]["content"][1]["type"], "image_url");

    let oa_chunk = parse_openai_sse_data_line(
        r#"{"choices":[{"delta":{"content":"World"},"finish_reason":null}]}"#,
    )
    .expect("openai sse chunk");
    assert_eq!(oa_chunk.text_delta.as_deref(), Some("World"));
    assert!(!oa_chunk.done);

    let oa_usage = parse_openai_sse_data_line(
        r#"{"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":22,"completion_tokens":14}}"#,
    )
    .expect("openai finish");
    assert!(oa_usage.done);
    assert_eq!(oa_usage.input_tokens, Some(22));
    assert_eq!(oa_usage.output_tokens, Some(14));
    assert!(parse_openai_sse_data_line("[DONE]").expect("[DONE]").done);

    let oa_models = parse_openai_models_response(
        r#"{"data":[{"id":"qwen2.5-7b-instruct"},{"id":"deepseek-r1-distill"}]}"#,
    )
    .expect("openai models");
    assert_eq!(oa_models, vec!["qwen2.5-7b-instruct", "deepseek-r1-distill"]);
    assert!(parse_openai_models_response(r#"{"data":[]}"#).is_err());

    let err_msg = format_local_ai_error(AiProvider::OllamaLocal, "http://127.0.0.1:11434", 0, "");
    assert!(err_msg.contains("Ollama"));
}

#[test]
fn wave4_monitor_enumeration_never_panics() {
    let _monitors = enumerate_monitors();
    let p = Path::new("C:\\nonexistent_wave4_check.png");
    assert!(!is_ignored_partial_download(p));
}

#[cfg(test)]
mod visual_wave4 {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
    };
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyWindow, DispatchMessageW, FindWindowW, GetWindowRect, PeekMessageW, ShowWindow,
        TranslateMessage, MSG, PM_REMOVE, SW_SHOWNA,
    };

    #[link(name = "user32")]
    extern "system" {
        fn PrintWindow(hwnd: HWND, hdc_blt: HDC, n_flags: u32) -> i32;
    }

    fn pump_messages(ms: u64) {
        let start = Instant::now();
        let mut msg = MSG::default();
        while start.elapsed() < Duration::from_millis(ms) {
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn capture_hwnd_png(hwnd: HWND, w: i32, h: i32, out_path: PathBuf) {
        let raw = hwnd.0 as usize;
        let handle = std::thread::spawn(move || unsafe {
            let h_win = HWND(raw as _);
            let hdc = CreateCompatibleDC(None);
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .expect("CreateDIBSection failed");
            if !bits.is_null() {
                let slice = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
                slice.fill(0xFF000000);
            }
            let old = SelectObject(hdc, hbmp.into());
            let ok = PrintWindow(h_win, hdc, 2);
            assert!(ok != 0, "PrintWindow failed");
            SelectObject(hdc, old);
            let _ = DeleteDC(hdc);

            let png = crate::util::clipboard::encode_hbitmap_to_png(hbmp)
                .expect("encode_hbitmap_to_png failed");
            let _ = DeleteObject(hbmp.into());
            std::fs::write(&out_path, &png.bytes).expect("write PNG failed");
            println!(
                "Saved {} ({w}x{h}, {} bytes)",
                out_path.display(),
                png.bytes.len()
            );
        });
        while !handle.is_finished() {
            pump_messages(10);
        }
        handle.join().expect("capture thread panicked");
    }

    fn make_test_bmp_bytes() -> Vec<u8> {
        let w: u32 = 64;
        let h: u32 = 64;
        let pixel_bytes = w * h * 4;
        let file_size = 54 + pixel_bytes;
        let mut bmp = vec![0u8; file_size as usize];
        bmp[0] = b'B';
        bmp[1] = b'M';
        bmp[2..6].copy_from_slice(&file_size.to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&w.to_le_bytes());
        bmp[22..26].copy_from_slice(&(h as i32).to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&32u16.to_le_bytes());
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = 54 + (y * w as usize + x) * 4;
                bmp[i] = 220;
                bmp[i + 1] = (90 + y * 2).min(255) as u8;
                bmp[i + 2] = (35 + x * 3).min(255) as u8;
                bmp[i + 3] = 255;
            }
        }
        bmp
    }

    #[test]
    #[ignore]
    fn visual_wave4_showcase() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let shot_dir = std::env::var_os("NENS_VISUAL_SHOT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("nens_visual_wave4"));
        let _ = std::fs::create_dir_all(&shot_dir);

        let mut cfg = AppConfig::default();
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.daily_glance_enabled = false;
        cfg.lyrics_mode = false;
        cfg.mascot_eyes_enabled = true;
        cfg.mascot_context_aware_enabled = true;
        cfg.gaming_mode_enabled = true;
        cfg.downloads_auto_shelf_enabled = true;
        cfg.downloads_auto_shelf_ttl_mins = 5;
        cfg.ai_provider = AiProvider::OllamaLocal;
        cfg.local_ai_base_url = "http://127.0.0.1:11434".into();
        cfg.local_ai_model = "llama3.2:latest".into();

        let monitors = enumerate_monitors();
        let app = AppState::new(cfg, String::new(), monitors, 1.0);
        let ctx = crate::win32::window::register_and_create_window(app).expect("window init");
        let hwnd = ctx.borrow().hwnd;
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNA);
        }

        let settle = |steps: usize| {
            for _ in 0..steps {
                let mut g = ctx.borrow_mut();
                let _ = g.app.step_frame();
                g.sync_window_geometry();
                let gr = &mut *g;
                crate::render::ui::render_app(&mut gr.gpu, &mut gr.app);
                drop(g);
                pump_messages(12);
            }
        };

        // 1. Closed Notch with TransferJoy Mascot Eyes + Left Focus Side Island
        {
            let mut g = ctx.borrow_mut();
            let now = crate::app::get_tick_ms();
            g.app.pinned = false;
            g.app.media.has_session = false;
            g.app.media.is_playing = false;
            g.app.rec_state.active = false;
            g.app.mascot_transfer_joy_until_ms = now + 5000;
            g.app.focus_timer_running = true;
            g.app.focus_timer_rem_secs = 24.0 * 60.0 + 18.0;
            g.app.wake_collapsed();
            g.app.visibility_t.snap(1.0);
            g.app.side_focus.vis_t.snap(1.0);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
            g.sync_window_geometry();
        }
        settle(16);
        capture_hwnd_png(
            hwnd,
            1120,
            540,
            shot_dir.join("wave4_01_collapsed_mascot_side_islands.png"),
        );

        // 2. Expanded Music Tab (Pure #000000 OLED + Media-Only Ambient Glow + Vector Controls)
        {
            let mut g = ctx.borrow_mut();
            g.app.mascot_transfer_joy_until_ms = 0;
            g.app.focus_timer_running = false;
            g.app.rec_state.active = false;
            g.app.side_focus.vis_t.snap(0.0);
            g.app.side_rec.vis_t.snap(0.0);
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
            g.app.media.app_id = "Spotify.exe".into();
            g.app.media.title = "Midnight City".into();
            g.app.media.artist = "M83".into();
            g.app.media.album = "Hurry Up, We're Dreaming".into();
            g.app.media.duration_ms = 243_000;
            g.app.media.position_ms = 84_000;
            g.app.media.artwork_revision = 1;
            g.app.media.thumbnail_bytes = make_test_bmp_bytes();
            g.app.spectrum = [0.68, 0.90, 0.56, 0.82, 0.44];
            g.app.pinned = true;
            g.app.expand_page(CarouselPage::Music);
            g.app.expand_t.snap(1.0);
            g.app.page_pos.snap(0.0);
            g.sync_window_geometry();
        }
        settle(28);
        capture_hwnd_png(
            hwnd,
            1120,
            540,
            shot_dir.join("wave4_02_expanded_music_oled.png"),
        );

        // 3. Expanded Ask AI Tab with Local Ollama Provider
        {
            let mut g = ctx.borrow_mut();
            g.app.ai_history.clear();
            g.app.ai_history.push_back(AiTurn {
                prompt: "Summarize Wave 4 local AI routing".into(),
                attachment_labels: vec![],
                has_image: false,
                has_voice: false,
                response: Some(Ok(
                    "Running 100% offline via **Ollama** (`llama3.2:latest`) over WinHTTP NDJSON.".into(),
                )),
                model_used: "llama3.2:latest".into(),
                fallback_from: None,
                web_grounded: false,
                latency_ms: Some(185),
                input_tokens: Some(18),
                output_tokens: Some(26),
                sources: vec![],
            });
            g.app.expand_page(CarouselPage::Ai);
            g.app.page_pos.snap(CarouselPage::Ai as usize as f32);
            g.sync_window_geometry();
        }
        settle(22);
        capture_hwnd_png(
            hwnd,
            1120,
            540,
            shot_dir.join("wave4_03_expanded_ai_ollama.png"),
        );

        // 4. Expanded Shelf Tab with Downloads Auto-Shelf & Pinned Entry
        let temp_dl_dir = std::env::temp_dir().join(format!(
            "mynotch_wave4_vis_shelf_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&temp_dl_dir);
        let dl_file = temp_dl_dir.join("Wave4_Release_Notes.pdf");
        let pin_file = temp_dl_dir.join("Design_Spec.png");
        let pin_file_2 = temp_dl_dir.join("Cover_Art.png");
        let _ = std::fs::write(&dl_file, b"%PDF-1.4\nWave4");
        let _ = std::fs::write(&pin_file, make_test_bmp_bytes());
        let _ = std::fs::write(&pin_file_2, make_test_bmp_bytes());
        {
            let mut g = ctx.borrow_mut();
            let now_s = crate::widgets::shelf::current_epoch_secs();
            g.app.shelf.items = vec![
                ShelfEntry::from_download_with_meta(dl_file.clone(), now_s, false),
                ShelfEntry::from_path_with_meta(pin_file.clone(), now_s, true),
            ];
            g.app.shelf_mode = ShelfMode::Files;
            g.app.expand_page(CarouselPage::Shelf);
            g.app.page_pos.snap(CarouselPage::Shelf as usize as f32);
            g.sync_window_geometry();
        }
        settle(22);
        capture_hwnd_png(
            hwnd,
            1120,
            540,
            shot_dir.join("wave4_04_expanded_shelf_downloads.png"),
        );

        // 5. Settings Studio (General Wave 4 Sound Profile + Display Gaming Mode & Scroll + AI Local Provider)
        {
            let g = ctx.borrow();
            crate::win32::settings_window::open_or_focus(
                hwnd,
                &g.app.config,
                &g.app.api_key,
                &g.app.monitors,
                crate::win32::settings_window::SettingsSection::General,
            );
        }
        pump_messages(110);
        if let Some(shwnd) = crate::win32::settings_window::active_settings_hwnd() {
            crate::win32::settings_window::set_scroll_for_capture(640.0);
            pump_messages(70);
            let mut wr = windows::Win32::Foundation::RECT::default();
            unsafe {
                let _ = GetWindowRect(shwnd, &mut wr);
            }
            let sw = (wr.right - wr.left).max(880);
            let sh = (wr.bottom - wr.top).max(610);
            capture_hwnd_png(
                shwnd,
                sw,
                sh,
                shot_dir.join("wave4_05_settings_gaming_scroll.png"),
            );

            {
                let g = ctx.borrow();
                crate::win32::settings_window::open_or_focus(
                    hwnd,
                    &g.app.config,
                    &g.app.api_key,
                    &g.app.monitors,
                    crate::win32::settings_window::SettingsSection::Productivity,
                );
            }
            pump_messages(90);
            crate::win32::settings_window::set_scroll_for_capture(250.0);
            pump_messages(70);
            capture_hwnd_png(
                shwnd,
                sw,
                sh,
                shot_dir.join("wave4_08_settings_downloads_shelf.png"),
            );

            {
                let g = ctx.borrow();
                crate::win32::settings_window::open_or_focus(
                    hwnd,
                    &g.app.config,
                    &g.app.api_key,
                    &g.app.monitors,
                    crate::win32::settings_window::SettingsSection::AiPhoneMascot,
                );
            }
            pump_messages(90);
            capture_hwnd_png(
                shwnd,
                sw,
                sh,
                shot_dir.join("wave4_06_settings_local_ai.png"),
            );
            unsafe {
                let _ = DestroyWindow(shwnd);
            }
            pump_messages(20);
        }

        // 6. Transform Studio Batch Queue + Target Size Controls (Images -> Compress)
        crate::win32::transform_window::open_with_files(
            hwnd,
            vec![pin_file.clone(), pin_file_2.clone()],
            Vec::new(),
        );
        pump_messages(140);
        let cls_w: Vec<u16> = "NensTransformStudioWindow\0".encode_utf16().collect();
        if let Ok(thwnd) = unsafe { FindWindowW(PCWSTR(cls_w.as_ptr()), PCWSTR::null()) } {
            if !thwnd.is_invalid() {
                let mut tr = windows::Win32::Foundation::RECT::default();
                unsafe {
                    let _ = GetWindowRect(thwnd, &mut tr);
                }
                let tw = (tr.right - tr.left).max(620);
                let th = (tr.bottom - tr.top).max(616);
                capture_hwnd_png(
                    thwnd,
                    tw,
                    th,
                    shot_dir.join("wave4_07_transform_batch_target_size.png"),
                );
                unsafe {
                    let _ = DestroyWindow(thwnd);
                }
                pump_messages(20);
            }
        }

        let _ = std::fs::remove_dir_all(&temp_dl_dir);
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        pump_messages(20);
        drop(ctx);
        crate::win32::window::clear_tls_context();
        unsafe {
            OleUninitialize();
        }
    }

    fn capture_hwnd_cropped_bgra(hwnd: HWND, win_w: i32, win_h: i32, cx: i32, cy: i32, cw: i32, ch: i32) -> Vec<u8> {
        let raw = hwnd.0 as usize;
        let handle = std::thread::spawn(move || unsafe {
            let h_win = HWND(raw as _);
            let hdc = CreateCompatibleDC(None);
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: win_w,
                biHeight: -win_h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .expect("CreateDIBSection failed");
            if !bits.is_null() {
                let slice = std::slice::from_raw_parts_mut(bits as *mut u32, (win_w * win_h) as usize);
                slice.fill(0xFF0E1118);
            }
            let old = SelectObject(hdc, hbmp.into());
            let ok = PrintWindow(h_win, hdc, 2);
            assert!(ok != 0, "PrintWindow failed");
            SelectObject(hdc, old);
            let _ = DeleteDC(hdc);

            let mut out = vec![0u8; (cw * ch * 4) as usize];
            if !bits.is_null() {
                let src = std::slice::from_raw_parts(bits as *const u8, (win_w * win_h * 4) as usize);
                for row in 0..ch {
                    let sy = (cy + row).clamp(0, win_h - 1) as usize;
                    let sx = cx.clamp(0, win_w - 1) as usize;
                    let copy_w = (cw as usize).min((win_w as usize).saturating_sub(sx));
                    let s_off = (sy * win_w as usize + sx) * 4;
                    let d_off = row as usize * cw as usize * 4;
                    out[d_off..d_off + copy_w * 4].copy_from_slice(&src[s_off..s_off + copy_w * 4]);
                }
            }
            let _ = DeleteObject(hbmp.into());
            out
        });
        while !handle.is_finished() {
            pump_messages(10);
        }
        handle.join().expect("capture thread panicked")
    }

    fn save_bgra_frames_as_gif(path: &PathBuf, w: usize, h: usize, delay_cs: u16, frames: &[Vec<u8>]) {
        let pal = crate::widgets::screen_recorder::build_232_palette();
        let mut buf = Vec::with_capacity(frames.len() * w * h / 4);
        crate::widgets::screen_recorder::write_gif_header(&mut buf, w as u16, h as u16, &pal)
            .expect("gif header");
        let mut indexed = vec![0u8; w * h];
        for frame in frames {
            crate::widgets::screen_recorder::quantize_bgra_to_232(frame, w, h, 1, w, h, &mut indexed);
            crate::widgets::screen_recorder::write_gif_frame(&mut buf, w as u16, h as u16, delay_cs, &indexed)
                .expect("gif frame");
        }
        buf.push(0x3B);
        std::fs::write(path, &buf).expect("write gif");
        println!("Saved GIF {} ({w}x{h}, {} frames, {} KB)", path.display(), frames.len(), buf.len() / 1024);
    }

    #[test]
    #[ignore]
    fn visual_v1_0_0_gif_showcase() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }

        let media_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs").join("media");
        let _ = std::fs::create_dir_all(&media_dir);
        let tmp_dir = std::env::temp_dir().join(format!("nens_gif_demo_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let recv_dir = tmp_dir.join("Received");
        let _ = std::fs::create_dir_all(&recv_dir);

        // Create sample multi-type files for Shelf -> Phone showcase
        let img_file = recv_dir.join("Vacation_Sunset.png");
        let mut bgra = vec![0u8; 256 * 256 * 4];
        for y in 0..256usize {
            for x in 0..256usize {
                let i = (y * 256 + x) * 4;
                bgra[i] = (230usize.saturating_sub(y / 2)) as u8;
                bgra[i + 1] = ((x + y) / 3).min(220) as u8;
                bgra[i + 2] = (90 + x / 2).min(255) as u8;
                bgra[i + 3] = 255;
            }
        }
        if let Ok(png) = crate::win32::ocr::bgra_to_png_bytes(256, 256, &bgra) {
            let _ = std::fs::write(&img_file, png);
        }
        let pdf_file = recv_dir.join("Quarterly_Report.pdf");
        let _ = std::fs::write(&pdf_file, b"%PDF-1.4\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF");
        let vid_file = recv_dir.join("Demo_Clip.mp4");
        let _ = std::fs::write(&vid_file, b"mp4");
        let aud_file = recv_dir.join("Voice_Beat.mp3");
        let _ = std::fs::write(&aud_file, b"mp3");

        let mut cfg = AppConfig::default();
        cfg.scale_auto = false;
        cfg.notch_scale = 1.0;
        cfg.daily_glance_enabled = false;
        cfg.lyrics_mode = true;
        cfg.media_ambient_glow = true;
        cfg.phone_drop.receive_dir = recv_dir.to_string_lossy().into_owned();
        cfg.phone_drop.pair_token = "demo_token".into();
        cfg.phone_drop.paired_device = Some(crate::config::PairedPhoneDevice {
            phone_name: "Pixel 9 Pro".into(),
            phone_lan_ip: "127.0.0.1".into(),
            phone_tailscale_ip: String::new(),
            phone_port: 47821,
            paired_at_epoch: 1700000000,
        });

        let monitors = enumerate_monitors();
        let app = AppState::new(cfg, String::new(), monitors, 1.0);
        let ctx = crate::win32::window::register_and_create_window(app).expect("window init");
        let hwnd = ctx.borrow().hwnd;
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNA);
        }

        let cw = 760i32;
        let ch = 360i32;
        let cx = (1120 - cw) / 2;
        let cy = 0i32;

        let step_and_render = |steps: usize| {
            for _ in 0..steps {
                let mut g = ctx.borrow_mut();
                let _ = g.app.step_frame();
                g.sync_window_geometry();
                let gr = &mut *g;
                crate::render::ui::render_app(&mut gr.gpu, &mut gr.app);
                drop(g);
                pump_messages(16);
            }
        };

        // 1. Media + Synced Lyrics Split View
        {
            let mut g = ctx.borrow_mut();
            g.app.media.has_session = true;
            g.app.media.is_playing = true;
            g.app.media.app_id = "Spotify.exe".into();
            g.app.media.title = "Blinding Lights".into();
            g.app.media.artist = "The Weeknd".into();
            g.app.media.album = "After Hours".into();
            g.app.media.duration_ms = 200_000;
            g.app.media.position_ms = 52_000;
            g.app.media.artwork_revision = 1;
            g.app.media.thumbnail_bytes = make_test_bmp_bytes();
            g.app.current_lyrics = crate::widgets::lyrics::TrackLyrics {
                key: crate::widgets::lyrics::make_track_key("Blinding Lights", "The Weeknd"),
                state: crate::widgets::lyrics::LyricsState::Synced,
                lines: vec![
                    crate::widgets::lyrics::LrcLine { time_ms: 46_000, text: "I've been tryna call".into() },
                    crate::widgets::lyrics::LrcLine { time_ms: 50_000, text: "I've been on my own for long enough".into() },
                    crate::widgets::lyrics::LrcLine { time_ms: 54_000, text: "Maybe you can show me how to love, maybe".into() },
                    crate::widgets::lyrics::LrcLine { time_ms: 59_000, text: "I'm going through withdrawals".into() },
                ],
                plain_lines: Vec::new(),
            };
            g.app.pinned = true;
            g.app.expand_page(CarouselPage::Music);
            g.app.expand_t.snap(1.0);
            g.app.visibility_t.snap(1.0);
            g.app.recompute_targets();
            let pw = g.app.pill_w.target;
            let ph = g.app.pill_h.target;
            g.app.pill_w.snap(pw);
            g.app.pill_h.snap(ph);
        }
        step_and_render(24);
        let mut frames = Vec::new();
        for i in 0..18 {
            {
                let mut g = ctx.borrow_mut();
                let t = i as f32 * 0.35;
                g.app.media.position_ms = 50_500 + (i as i64) * 320;
                g.app.spectrum = [
                    0.35 + 0.55 * (t).sin().abs(),
                    0.45 + 0.50 * (t + 0.9).sin().abs(),
                    0.30 + 0.65 * (t + 1.8).sin().abs(),
                    0.40 + 0.52 * (t + 2.7).sin().abs(),
                    0.28 + 0.58 * (t + 3.4).sin().abs(),
                ];
            }
            step_and_render(2);
            frames.push(capture_hwnd_cropped_bgra(hwnd, 1120, 540, cx, cy, cw, ch));
        }
        save_bgra_frames_as_gif(&media_dir.join("showcase_media_lyrics.gif"), cw as usize, ch as usize, 7, &frames);

        // 2. Shelf -> Files & Phone Sub-Tab Switch
        {
            use crate::app::UiAction;
            let mut g = ctx.borrow_mut();
            g.app.shelf.add_paths(vec![img_file.clone(), pdf_file.clone(), vid_file.clone(), aud_file.clone()]);
            g.app.refresh_phone_received_files();
            g.app.execute_action(hwnd, UiAction::SelectPage(CarouselPage::Shelf));
            g.app.execute_action(hwnd, UiAction::SetShelfMode(crate::app::ShelfMode::Files));
        }
        step_and_render(24);
        frames.clear();
        for i in 0..18 {
            if i == 5 {
                let mut g = ctx.borrow_mut();
                g.app.execute_action(hwnd, crate::app::UiAction::SetShelfMode(crate::app::ShelfMode::Phone));
            } else if i == 12 {
                let mut g = ctx.borrow_mut();
                g.app.execute_action(hwnd, crate::app::UiAction::SetShelfFileFilter(crate::app::ShelfFileFilter::Images));
            }
            step_and_render(2);
            frames.push(capture_hwnd_cropped_bgra(hwnd, 1120, 540, cx, cy, cw, ch));
        }
        save_bgra_frames_as_gif(&media_dir.join("showcase_shelf_phone.gif"), cw as usize, ch as usize, 8, &frames);

        // 3. Widgets Bento (Weather, Clock, System Vitals, Quick Actions)
        {
            let mut g = ctx.borrow_mut();
            g.app.local_weather = Some(crate::widgets::hud_monitors::LocalWeatherSnapshot {
                temp_c: 24.0,
                label: "Clear Sky".into(),
                ..Default::default()
            });
            g.app.system_vitals = crate::widgets::hud_monitors::SystemVitals {
                cpu_pct: 18,
                ram_pct: 42,
                gpu_pct: Some(12),
                battery_pct: Some(86),
                charging: true,
            };
            g.app.system_stats = Some(crate::widgets::hud_monitors::SystemStats {
                cpu_tenths: 14,
                ram_mb: 34,
                proc_gpu_tenths: 11,
                net_down_bps: 0,
                net_up_bps: 0,
            });
            g.app.tele_ram_anim = 34.0;
            g.app.execute_action(hwnd, crate::app::UiAction::SelectPage(CarouselPage::Widgets));
        }
        step_and_render(26);
        frames.clear();
        for _ in 0..14 {
            step_and_render(3);
            frames.push(capture_hwnd_cropped_bgra(hwnd, 1120, 540, cx, cy, cw, ch));
        }
        save_bgra_frames_as_gif(&media_dir.join("showcase_widgets.gif"), cw as usize, ch as usize, 10, &frames);

        // 4. Ask AI (Markdown + Code block)
        {
            let mut g = ctx.borrow_mut();
            g.app.ai_history.clear();
            g.app.ai_history.push_back(crate::widgets::gemini::AiTurn {
                prompt: "Summarize this Rust async pattern concisely".into(),
                attachment_labels: Vec::new(),
                has_image: false,
                has_voice: false,
                response: Some(Ok("Use **`std::sync::mpsc::sync_channel`** with a background worker and `PostMessageW` to keep the **60 FPS Direct2D UI thread** completely lock-free:\n```rust\nlet (tx, rx) = sync_channel(64);\ntx.try_send(event);\n```".into())),
                model_used: "gemini-3.5-flash-lite".into(),
                fallback_from: None,
                web_grounded: false,
                latency_ms: Some(420),
                input_tokens: Some(48),
                output_tokens: Some(64),
                sources: Vec::new(),
            });
            g.app.execute_action(hwnd, crate::app::UiAction::SelectPage(CarouselPage::Ai));
        }
        step_and_render(26);
        frames.clear();
        for _ in 0..12 {
            step_and_render(2);
            frames.push(capture_hwnd_cropped_bgra(hwnd, 1120, 540, cx, cy, cw, ch));
        }
        save_bgra_frames_as_gif(&media_dir.join("showcase_ask_ai.gif"), cw as usize, ch as usize, 10, &frames);

        // 5. Screen & GIF Recorder + OLED Audio Output Dropdown
        {
            let mut g = ctx.borrow_mut();
            g.app.execute_action(hwnd, crate::app::UiAction::SelectPage(CarouselPage::Record));
        }
        step_and_render(24);
        frames.clear();
        for i in 0..16 {
            if i == 4 {
                let mut g = ctx.borrow_mut();
                g.app.execute_action(hwnd, crate::app::UiAction::RecorderToggleOutputMenu);
            }
            step_and_render(2);
            frames.push(capture_hwnd_cropped_bgra(hwnd, 1120, 540, cx, cy, cw, ch));
        }
        save_bgra_frames_as_gif(&media_dir.join("showcase_recorder.gif"), cw as usize, ch as usize, 8, &frames);

        // 6. Celestial Prayer Arc
        {
            let mut g = ctx.borrow_mut();
            g.app.execute_action(hwnd, crate::app::UiAction::SelectPage(CarouselPage::Prayer));
        }
        step_and_render(26);
        frames.clear();
        for _ in 0..14 {
            step_and_render(2);
            frames.push(capture_hwnd_cropped_bgra(hwnd, 1120, 540, cx, cy, cw, ch));
        }
        save_bgra_frames_as_gif(&media_dir.join("showcase_prayer.gif"), cw as usize, ch as usize, 9, &frames);

        let _ = std::fs::remove_dir_all(&tmp_dir);
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        pump_messages(20);
        drop(ctx);
        crate::win32::window::clear_tls_context();
        unsafe {
            OleUninitialize();
        }
    }
}
