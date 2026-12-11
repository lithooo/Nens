use std::fs;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::HWND;

use crate::app::AppState;
use crate::config::{
    generate_pairing_token_256, has_dpapi_cf_tunnel_token, load_dpapi_cf_tunnel_token,
    normalize_named_tunnel_url, save_config, save_dpapi_cf_tunnel_token, AppConfig,
    PhoneDropConfig, PairedPhoneDevice,
};
use crate::widgets::phone_drop::notes::{
    doc_to_response, load_notes_doc_at, merge_notes_docs, save_notes_doc_at, NoteChecklistItem,
    NotesDocument, NotesIncomingPayload,
};
use crate::widgets::phone_drop::{
    cancel_shutdown_timer, current_shutdown_target_epoch_ms, schedule_shutdown_timer,
    send_http_to_phone_hybrid, PhoneContinuityMailbox, PhoneDropDaemon, PhoneDropMailbox,
    PhonePairMailbox, PhoneProgressState, RemotePcStatusSnapshot, SharedRemotePcStatus,
};
use crate::win32::fullscreen::MonitorRect;

fn w5_test_monitors() -> Vec<MonitorRect> {
    vec![MonitorRect {
        name: "Primary".into(),
        rect: windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        is_primary: true,
    }]
}

#[test]
fn wave5_notes_lww_merge_persistence_and_tombstone_pruning() {
    let dir = std::env::temp_dir().join(format!("mynotch_w5_notes_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("notes.json");

    let mut doc = NotesDocument {
        quick_note: "Newer local scratchpad".into(),
        quick_note_updated_at: 5_000,
        updated_at: 5_000,
        items: vec![
            NoteChecklistItem {
                id: "keep_newer".into(),
                text: "Keep me".into(),
                checked: true,
                updated_at: 6_000,
                deleted: false,
            },
            NoteChecklistItem {
                id: "stale_tombstone".into(),
                text: String::new(),
                checked: false,
                updated_at: 100,
                deleted: true,
            },
        ],
    };

    // Older incoming quick_note (ts=2000 < 5000) and older delete tombstone (ts=4000 < 6000) MUST NOT win.
    let now_ms = 40 * 24 * 3600 * 1000u64;
    merge_notes_docs(
        &mut doc,
        NotesIncomingPayload {
            quick_note: Some("Stale remote note".into()),
            quick_note_updated_at: Some(2_000),
            items: Some(vec![NoteChecklistItem {
                id: "remote_new".into(),
                text: "  Synced from Android  ".into(),
                checked: false,
                updated_at: now_ms,
                deleted: false,
            }]),
            deleted_ids: Some(vec!["keep_newer".into()]),
            updated_at: Some(4_000),
        },
        now_ms,
    );

    assert_eq!(doc.quick_note, "Newer local scratchpad");
    assert!(doc
        .items
        .iter()
        .any(|i| i.id == "keep_newer" && !i.deleted && i.checked));
    assert!(doc
        .items
        .iter()
        .any(|i| i.id == "remote_new" && i.text == "Synced from Android" && !i.deleted));
    assert!(
        !doc.items.iter().any(|i| i.id == "stale_tombstone"),
        "tombstone older than 30 days should be pruned"
    );

    save_notes_doc_at(&path, &doc).expect("save notes");
    let reloaded = load_notes_doc_at(&path);
    assert_eq!(reloaded, doc);

    let resp = doc_to_response(&reloaded);
    assert!(resp.ok);
    assert_eq!(resp.items.len(), 2);
    assert!(resp.deleted_ids.is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn wave5_focus_sync_payload_sync_state_and_dnd_roundtrip() {
    let mut app = AppState::new(AppConfig::default(), String::new(), w5_test_monitors(), 1.0);
    app.apply_remote_focus_action(serde_json::json!({
        "action": "sync_state",
        "mode": "pomodoro",
        "timer_running": true,
        "paused": false,
        "remaining_secs": 1140,
        "total_secs": 1500,
        "deep_focus": true,
        "preset": "cafe"
    }));
    let snap = app.build_remote_focus_snapshot();
    assert_eq!(snap.mode, "pomodoro");
    assert!(snap.timer_running);
    assert!(!snap.paused);
    assert!(snap.deep_focus);
    assert_eq!(snap.total_secs, 1500);
    assert!(snap.remaining_secs <= 1500);

    app.apply_remote_focus_action(serde_json::json!({
        "action": "toggle_dnd"
    }));
    let snap2 = app.build_remote_focus_snapshot();
    assert!(!snap2.deep_focus);
}

#[test]
fn wave5_named_tunnel_dpapi_and_config_fallback() {
    let mut legacy_json = serde_json::to_value(AppConfig::default()).unwrap();
    if let Some(pd) = legacy_json
        .get_mut("phone_drop")
        .and_then(|v| v.as_object_mut())
    {
        pd.remove("cloudflare_named_tunnel_url");
    }
    let parsed: AppConfig =
        serde_json::from_value(legacy_json).expect("legacy JSON without cloudflare_named_tunnel_url");
    assert_eq!(parsed.phone_drop.cloudflare_named_tunnel_url, "");

    assert_eq!(
        normalize_named_tunnel_url("  https://nens.example.org/  "),
        Ok("https://nens.example.org".to_string())
    );
    assert!(normalize_named_tunnel_url("http://nens.example.org").is_err());
    assert!(normalize_named_tunnel_url("https://localhost").is_err());
    assert!(normalize_named_tunnel_url("https://bad host.com").is_err());

    // DPAPI save/load/clear in isolated test app_data_dir and verify save_config never stores plaintext token.
    let dummy_cf_token = "TEST_DUMMY_CF_TUNNEL_TOKEN_12345";
    save_dpapi_cf_tunnel_token(dummy_cf_token).expect("DPAPI protect cf token");
    assert!(has_dpapi_cf_tunnel_token());
    assert_eq!(load_dpapi_cf_tunnel_token().as_deref(), Some(dummy_cf_token));

    save_config(&parsed).expect("save sanitized config");
    let cfg_text = fs::read_to_string(crate::config::config_file_path()).expect("read test config.json");
    assert!(
        !cfg_text.contains(dummy_cf_token),
        "plaintext cf tunnel token must never be written to config.json"
    );

    save_dpapi_cf_tunnel_token("").expect("clear DPAPI cf token");
    assert!(!has_dpapi_cf_tunnel_token());
    assert_eq!(load_dpapi_cf_tunnel_token(), None);
}

#[test]
fn wave5_http_contracts_focus_notes_stats_shutdown_and_files() {
    let rt = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let recv_dir = std::env::temp_dir().join(format!("mynotch_w5_http_{rt}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&recv_dir);
    fs::create_dir_all(&recv_dir).unwrap();

    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let eph_port = probe.local_addr().unwrap().port();
    drop(probe);

    let token = generate_pairing_token_256();
    let mut cfg = PhoneDropConfig::default();
    cfg.listen_port = eph_port;
    cfg.pair_token = token.clone();
    cfg.receive_dir = recv_dir.to_string_lossy().into_owned();
    cfg.strict_lan_encryption = true;

    let dm: PhoneDropMailbox = Arc::new(Mutex::new(Vec::new()));
    let pm: PhonePairMailbox = Arc::new(Mutex::new(None));
    let prog = PhoneProgressState::default();
    let cm: PhoneContinuityMailbox = Arc::new(Mutex::new(Vec::new()));
    let rs: SharedRemotePcStatus = Arc::new(Mutex::new(RemotePcStatusSnapshot::default()));
    let mut daemon = PhoneDropDaemon::start(
        HWND(std::ptr::null_mut()),
        &cfg,
        dm,
        pm,
        prog,
        cm,
        rs,
    )
    .expect("daemon start");
    let port = daemon.listen_port();
    let dev = PairedPhoneDevice {
        phone_name: "Verify Phone".into(),
        phone_lan_ip: "127.0.0.1".into(),
        phone_tailscale_ip: String::new(),
        phone_port: port,
        paired_at_epoch: 1,
    };

    // 1. System stats endpoint contract
    let (st_stats, body_stats, _) = send_http_to_phone_hybrid(
        &dev,
        &token,
        "GET",
        "/remote/system-stats",
        "application/json",
        "",
        &[],
    )
    .expect("GET /remote/system-stats");
    assert_eq!(st_stats, 200);
    let stats_json: serde_json::Value = serde_json::from_str(&body_stats).unwrap();
    assert_eq!(stats_json["ok"], true);
    assert!(stats_json["cpu_pct"].as_f64().is_some());
    assert!(stats_json["gpu_pct"].as_f64().is_some());
    assert!(stats_json["ram_used_gb"].as_f64().is_some());
    assert!(stats_json["ram_total_gb"].as_f64().is_some());
    assert!(stats_json["ram_pct"].as_f64().is_some());
    assert!(stats_json["sampled_at_ms"].as_u64().is_some());

    // 2. Focus status + action endpoint contract
    let (st_fget, body_fget, _) = send_http_to_phone_hybrid(
        &dev,
        &token,
        "GET",
        "/remote/focus/status",
        "application/json",
        "",
        &[],
    )
    .expect("GET /remote/focus/status");
    assert_eq!(st_fget, 200);
    let fget_json: serde_json::Value = serde_json::from_str(&body_fget).unwrap();
    assert_eq!(fget_json["ok"], true);
    assert!(fget_json["focus"].is_object());

    // 3. Notes GET/POST LWW merge over encrypted HTTP
    let ts_note = 1_760_000_000_000u64;
    let notes_req = serde_json::json!({
        "quick_note": "Wave 5 HTTP Note",
        "quick_note_updated_at": ts_note,
        "items": [
            {
                "id": "w5_http_item_1",
                "text": "Verify Wave 5 release",
                "checked": false,
                "updated_at": ts_note,
                "deleted": false
            }
        ],
        "deleted_ids": [],
        "updated_at": ts_note
    })
    .to_string();
    let (st_npost, body_npost, _) = send_http_to_phone_hybrid(
        &dev,
        &token,
        "POST",
        "/remote/notes",
        "application/json",
        "",
        notes_req.as_bytes(),
    )
    .expect("POST /remote/notes");
    assert_eq!(st_npost, 200);
    let npost_json: serde_json::Value = serde_json::from_str(&body_npost).unwrap();
    assert_eq!(npost_json["ok"], true);
    assert_eq!(npost_json["quick_note"], "Wave 5 HTTP Note");

    let (st_nget, body_nget, _) = send_http_to_phone_hybrid(
        &dev,
        &token,
        "GET",
        "/remote/notes",
        "application/json",
        "",
        &[],
    )
    .expect("GET /remote/notes");
    assert_eq!(st_nget, 200);
    assert!(body_nget.contains("w5_http_item_1"));

    // 4. Shutdown timer bounds + /remote/status reflection + cancel
    assert!(schedule_shutdown_timer(0).is_err());
    assert!(schedule_shutdown_timer(481).is_err());
    assert!(send_http_to_phone_hybrid(
        &dev,
        &token,
        "POST",
        "/remote/power/shutdown-timer",
        "application/json",
        "",
        br#"{"minutes":0}"#,
    )
    .is_err());
    assert!(send_http_to_phone_hybrid(
        &dev,
        &token,
        "POST",
        "/remote/power/shutdown-timer",
        "application/json",
        "",
        br#"{"minutes":481}"#,
    )
    .is_err());

    let (st_shut, body_shut, _) = send_http_to_phone_hybrid(
        &dev,
        &token,
        "POST",
        "/remote/power/shutdown-timer",
        "application/json",
        "",
        br#"{"minutes":30}"#,
    )
    .expect("schedule 30m shutdown timer");
    assert_eq!(st_shut, 200);
    let shut_json: serde_json::Value = serde_json::from_str(&body_shut).unwrap();
    assert_eq!(shut_json["ok"], true);
    assert_eq!(shut_json["minutes"], 30);
    assert_eq!(shut_json["seconds"], 1800);
    assert!(shut_json["shutdown_target_epoch_ms"].as_u64().is_some());
    assert!(current_shutdown_target_epoch_ms().is_some());

    let (st_rs, body_rs, _) = send_http_to_phone_hybrid(
        &dev,
        &token,
        "GET",
        "/remote/status",
        "application/json",
        "",
        &[],
    )
    .expect("GET /remote/status");
    assert_eq!(st_rs, 200);
    let rs_json: serde_json::Value = serde_json::from_str(&body_rs).unwrap();
    assert!(rs_json["shutdown_target_epoch_ms"].as_u64().is_some());

    let (st_can, body_can, _) = send_http_to_phone_hybrid(
        &dev,
        &token,
        "POST",
        "/remote/power/shutdown-timer",
        "application/json",
        "",
        br#"{"cancel":true}"#,
    )
    .expect("cancel shutdown timer");
    assert_eq!(st_can, 200);
    let can_json: serde_json::Value = serde_json::from_str(&body_can).unwrap();
    assert_eq!(can_json["ok"], true);
    assert_eq!(can_json["cancelled"], true);
    assert!(can_json["shutdown_target_epoch_ms"].is_null());
    assert!(current_shutdown_target_epoch_ms().is_none());
    let _ = cancel_shutdown_timer();

    // 5. Sandboxed PC file management HTTP security rejections (traversal, invalid root, reserved names)
    for (ep, payload) in [
        ("/remote/files/mkdir", br#"{"root":"system32","path":"","name":"test"}"#.as_slice()),
        ("/remote/files/mkdir", br#"{"root":"downloads","path":"../AppData","name":"test"}"#.as_slice()),
        ("/remote/files/mkdir", br#"{"root":"downloads","path":"","name":"CON"}"#.as_slice()),
        ("/remote/files/mkdir", br#"{"root":"downloads","path":"","name":"LPT9.txt"}"#.as_slice()),
        ("/remote/files/rename", br#"{"root":"downloads","path":"../secret.txt","new_name":"pwn.txt"}"#.as_slice()),
        ("/remote/files/rename", br#"{"root":"downloads","path":"sample.txt","new_name":"AUX.txt"}"#.as_slice()),
        ("/remote/files/delete", br#"{"root":"downloads","path":""}"#.as_slice()),
        ("/remote/files/delete", br#"{"root":"desktop","path":"../../Windows/System32"}"#.as_slice()),
        ("/remote/files/open", br#"{"root":"downloads","path":"../AppData/Roaming"}"#.as_slice()),
    ] {
        let res = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            ep,
            "application/json",
            "",
            payload,
        );
        assert!(res.is_err(), "endpoint {ep} must reject unsafe payload");
    }

    daemon.stop_now();
    let _ = fs::remove_dir_all(&recv_dir);
}
