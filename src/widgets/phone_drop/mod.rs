//! Bidirectional PC <-> Android Phone File Drop (LAN Wi-Fi + Tailscale Hybrid Routing):
//! 1) Standard ISO/IEC 18004 QR Code generator (`qrcode` crate) for One-Time Pairing & legacy fallback.
//! 2) Persistent background authenticated HTTP/1.1 + UDP receiver (`0.0.0.0:<port>`) streaming multi-GB files
//!    into `%USERPROFILE%\Downloads\MyNotch\Received\` with zero full-file RAM buffering.
//! 3) Smart Hybrid Sender: probes Phone LAN IP (400ms timeout) first, automatically falling back to
//!    Tailscale (`100.x.y.z`) when away from home or on 4G/5G.
//! 4) Native Windows Share Sheet (`IDataTransferManagerInterop`) & Bluetooth (`fsquirt.exe`).

#![allow(unused_imports, dead_code)]

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::widgets::media::MediaSessionItem;

use serde::{Deserialize, Serialize};
use windows::ApplicationModel::DataTransfer::{
    DataRequestedEventArgs, DataTransferManager,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, HWND, LPARAM, NO_ERROR, WPARAM};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::WinRT::{
    RoInitialize, RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY, VK_BACK, VK_CONTROL,
    VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F5, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{IDataTransferManagerInterop, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, PostMessageW, SetCursorPos, SetForegroundWindow, HWND_BROADCAST,
    SC_MONITORPOWER, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SW_SHOWNORMAL, WM_SYSCOMMAND,
};
use windows_collections::IIterable;
use windows_core::{Interface, HSTRING, PCWSTR};

use crate::config::{PairedPhoneDevice, PhoneDropConfig};
use crate::logger;

mod client;
mod crypto;
mod discovery;
pub mod notes;
mod routes_files;
mod routes_remote;
mod server;

pub use client::{
    connect_phone_hybrid, download_phone_photo_cached, friendly_phone_display_name,
    launch_bluetooth_send, launch_windows_share, phone_gallery_cache_dir, send_file_to_phone_hybrid,
    send_http_binary_to_phone_hybrid, send_http_to_phone_hybrid, spawn_download_phone_photo,
    spawn_fetch_phone_gallery, spawn_open_url_on_phone, spawn_probe_phone_status,
    spawn_reply_phone_notification, spawn_dismiss_phone_notification,
    spawn_request_continuity_camera, spawn_ring_phone,
    spawn_send_clipboard_image_to_phone, spawn_send_clipboard_text_to_phone,
    spawn_send_files_to_phone, spawn_send_pc_event_to_phone, spawn_sync_focus_dnd,
    spawn_sync_focus_state, spawn_sync_notes_to_phone,
};
pub use crypto::{
    build_pairing_qr_payload, clear_replay_cache, clipboard_fingerprint_sha256,
    detect_clipboard_image_mime, encode_qr, looks_like_binary_clipboard_garbage,
    peer_stream_enc_supported, read_chunked_aes_gcm_frame, set_peer_aes_gcm_supported,
    set_peer_aes_gcm_v2_supported, set_peer_stream_enc_supported, write_chunked_aes_gcm_eof,
    write_chunked_aes_gcm_frame, PairingQrPayload, STREAM_ENC_HEADER_VALUE,
};
pub use discovery::{
    current_cloudflare_tunnel_url, detect_lan_ip, detect_lan_mac, detect_pc_name,
    detect_tailscale_ip, has_inbound_firewall_rule, launch_add_firewall_rule,
    request_cloudflare_tunnel_restart,
};
pub(crate) use discovery::{is_tailscale_ipv4, is_virtual_or_vpn_adapter_name};
pub use routes_files::format_human_bytes;
pub use routes_remote::{
    cancel_shutdown_timer, current_shutdown_target_epoch_ms, extract_first_http_url,
    is_safe_http_url, lock_workstation, open_url_in_default_browser, schedule_shutdown_timer,
    sleep_workstation, turn_off_monitor,
};
pub(crate) use routes_remote::{clear_file_thumb_cache, extract_file_thumbnail_jpeg};
pub use server::{broadcast_ws_event, PhoneDropDaemon, PhoneDropServer};
pub use crypto::compute_websocket_accept_key;
pub use routes_files::{
    enumerate_logical_drives, enumerate_quick_access_shortcuts, is_restricted_system_folder,
    LogicalDriveInfo, QuickAccessShortcut,
};
#[cfg(test)]
pub(crate) use routes_files::{resolve_sandboxed_pc_root, sanitize_sandboxed_rel_path};

use client::*;
use crypto::*;
use discovery::*;
use routes_files::*;
use routes_remote::*;
use server::*;

pub const WM_APP_PHONE_DROP_FILE: u32 = 0x8000 + 52;
pub const WM_APP_PHONE_PAIR_UPDATE: u32 = 0x8000 + 56;
pub const WM_APP_PHONE_PROGRESS: u32 = 0x8000 + 57;
pub const WM_APP_PHONE_CONTINUITY: u32 = 0x8000 + 61;
pub const WM_APP_PHONE_GALLERY_READY: u32 = 0x8000 + 62;
pub const WM_APP_PHONE_PHOTO_READY: u32 = 0x8000 + 63;
pub const WM_APP_PHONE_REPLY_DONE: u32 = 0x8000 + 64;

#[derive(Debug, Clone)]
pub struct ReceivedPhoneFile {
    pub path: PathBuf,
    pub file_name: String,
    pub phone_name: String,
    pub size_bytes: u64,
    pub via_route: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemoteClipboardItem {
    pub id: u64,
    pub kind: String,
    pub preview: String,
    pub text: String,
    pub pinned: bool,
    pub timestamp_secs: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemoteFocusSoundChannel {
    pub id: String,
    pub label: String,
    pub active: bool,
    pub volume_pct: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemoteFocusMixPreset {
    pub name: String,
    pub active: [bool; 9],
    pub volumes: [f32; 9],
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemoteFocusSnapshot {
    pub playing: bool,
    pub master_volume_pct: u32,
    pub deep_focus: bool,
    pub timer_running: bool,
    #[serde(default)]
    pub paused: bool,
    pub is_break: bool,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub preset: String,
    #[serde(default)]
    pub preset_label: String,
    pub remaining_secs: u32,
    pub total_secs: u32,
    #[serde(default)]
    pub updated_at_ms: u64,
    pub channels: Vec<RemoteFocusSoundChannel>,
    pub mixes: Vec<RemoteFocusMixPreset>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemoteBatteryHealthSnapshot {
    pub percent: u8,
    pub is_charging: bool,
    pub on_ac: bool,
    pub has_battery: bool,
    pub watts: Option<f32>,
    pub remaining_minutes: Option<u32>,
    pub alert_80_enabled: bool,
    pub alert_20_enabled: bool,
    pub active_alert: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemoteFocusGuardSnapshot {
    pub enabled: bool,
    pub mute_notifications: bool,
    pub focus_active: bool,
    pub snoozed: bool,
    pub active_nudge: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemoteRecorderSnapshot {
    pub active: bool,
    pub paused: bool,
    pub elapsed_secs: u64,
    pub format: String,
    pub gif_mode: bool,
    pub include_nens: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemoteLiveTickerItemSnapshot {
    pub symbol: String,
    pub primary: String,
    pub secondary: String,
    pub is_live: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemoteLiveTickerSnapshot {
    pub enabled: bool,
    pub mode: String,
    pub mode_label: String,
    pub summary: String,
    pub updated_at_epoch: u64,
    pub items: Vec<RemoteLiveTickerItemSnapshot>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemoteClipboardLatestSnapshot {
    pub id: u64,
    pub kind: String,
    pub preview: String,
    pub text: String,
    pub has_image: bool,
    pub image_width: u32,
    pub image_height: u32,
    pub can_undo: bool,
    pub timestamp_secs: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RemotePcStatusSnapshot {
    pub pc_name: String,
    pub track_title: String,
    pub track_artist: String,
    pub is_playing: bool,
    pub has_media: bool,
    pub volume_pct: u32,
    pub muted: bool,
    pub ambient_rgb: [u8; 3],
    pub sessions: Vec<MediaSessionItem>,
    pub tunnel_url: String,
    pub battery_pct: u8,
    pub battery_charging: bool,
    pub has_battery: bool,
    pub focus_dnd: bool,
    #[serde(default)]
    pub shutdown_target_epoch_ms: Option<u64>,
    #[serde(default)]
    pub clipboard_items: Vec<RemoteClipboardItem>,
    #[serde(default)]
    pub focus: RemoteFocusSnapshot,
    #[serde(default)]
    pub album_art_bytes: Vec<u8>,
    #[serde(default)]
    pub album_art_mime: String,
    #[serde(default)]
    pub brightness_pct: Option<u8>,
    #[serde(default)]
    pub battery_health: RemoteBatteryHealthSnapshot,
    #[serde(default)]
    pub focus_guard: RemoteFocusGuardSnapshot,
    #[serde(default)]
    pub recorder: RemoteRecorderSnapshot,
    #[serde(default)]
    pub live_ticker: RemoteLiveTickerSnapshot,
    #[serde(default)]
    pub clipboard_latest: RemoteClipboardLatestSnapshot,
    #[serde(skip)]
    pub latest_clipboard_image: Option<(u64, Vec<u8>, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifThreadMsg {
    pub sender: String,
    pub text: String,
    pub ts_ms: u64,
    pub is_self: bool,
}

#[derive(Debug, Clone)]
pub enum ContinuityEvent {
    ClipboardText {
        text: String,
        phone_name: String,
        via_route: String,
        pin: bool,
    },
    ClipboardImage {
        file_name: String,
        bytes: Vec<u8>,
        phone_name: String,
        via_route: String,
    },
    OpenUrl {
        url: String,
        phone_name: String,
        via_route: String,
    },
    ContinuityPhoto {
        path: PathBuf,
        file_name: String,
        phone_name: String,
        via_route: String,
        target_ai: bool,
    },
    TransformFiles {
        paths: Vec<PathBuf>,
        phone_name: String,
        via_route: String,
    },
    PhoneNotification {
        phone_name: String,
        app_name: String,
        title: String,
        body: String,
        is_call: bool,
        can_reply: bool,
        reply_key: String,
        sbn_key: String,
        group_key: String,
        messages: Vec<NotifThreadMsg>,
        image_path: Option<PathBuf>,
        audio_path: Option<PathBuf>,
        is_voice_note: bool,
        voice_note_secs: Option<u16>,
        via_route: String,
    },
    RemoteMedia {
        action: String,
        session_id: String,
        seek_ms: i64,
    },
    RemoteVolume {
        volume_pct: Option<u32>,
        toggle_mute: bool,
    },
    RemoteBrightness {
        brightness_pct: u8,
    },
    RemoteLockPc,
    RemoteSleepPc,
    RemoteMonitorOff,
    RemoteFocusAction(serde_json::Value),
    RemoteFocusGuardAction(serde_json::Value),
    RemoteRecorderAction(serde_json::Value),
    RemoteTickerAction(serde_json::Value),
    RemoteClipboardUndo,
    RemoteWebcamFrame {
        jpeg: Vec<u8>,
    },
    StatusToast {
        title: String,
        subtitle: String,
        is_error: bool,
    },
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PhoneGalleryItem {
    pub id: u64,
    pub name: String,
    pub mime: String,
    pub size_bytes: u64,
    pub date_sec: u64,
    pub thumb_bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PhoneGalleryFetchResult {
    pub items: Result<Vec<PhoneGalleryItem>, String>,
    pub permission_granted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhonePhotoAction {
    QuickLook,
    DownloadCopy,
    SendToAi,
}

#[derive(Debug, Clone)]
pub struct PhonePhotoDownloadResult {
    pub action: PhonePhotoAction,
    pub result: Result<PathBuf, String>,
}

#[derive(Debug, Clone)]
pub struct PhoneReplyResult {
    pub result: Result<String, String>,
}

pub type PhoneGalleryMailbox = Arc<Mutex<Option<PhoneGalleryFetchResult>>>;
pub type PhonePhotoMailbox = Arc<Mutex<Option<PhonePhotoDownloadResult>>>;
pub type PhoneReplyMailbox = Arc<Mutex<Option<PhoneReplyResult>>>;

pub type PhoneDropMailbox = Arc<Mutex<Vec<ReceivedPhoneFile>>>;
pub type PhonePairMailbox = Arc<Mutex<Option<PhonePairUpdate>>>;
pub type PhoneContinuityMailbox = Arc<Mutex<Vec<ContinuityEvent>>>;
pub type SharedRemotePcStatus = Arc<Mutex<RemotePcStatusSnapshot>>;

#[derive(Debug, Clone)]
pub struct PhonePairUpdate {
    pub device: PairedPhoneDevice,
    pub battery_pct: Option<u8>,
    pub charging: Option<bool>,
    pub plugged_usb: Option<bool>,
    pub via_route: PhoneConnectionRoute,
    pub is_new_pair: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneConnectionRoute {
    Unpaired,
    Offline,
    LocalWifi,
    Tailscale,
}

impl PhoneConnectionRoute {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unpaired => "Not Paired",
            Self::Offline => "Offline",
            Self::LocalWifi => "Connected · Local Wi-Fi",
            Self::Tailscale => "Connected · Remote (Tailscale)",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PhoneTransferProgress {
    pub active: bool,
    pub finished: bool,
    pub success: bool,
    pub sending: bool,
    pub file_name: String,
    pub phone_name: String,
    pub file_idx: usize,
    pub total_files: usize,
    pub bytes_done: u64,
    pub total_bytes: u64,
    pub via_route: String,
    pub error: Option<String>,
    pub updated_tick_ms: u64,
}

impl PhoneTransferProgress {
    pub fn pct(&self) -> u32 {
        if self.total_bytes == 0 {
            if self.finished && self.success {
                100
            } else {
                0
            }
        } else {
            ((self.bytes_done as f64 / self.total_bytes as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u32
        }
    }

    pub fn pill_text(&self) -> String {
        if self.active {
            let verb = if self.sending { "Sending to Phone" } else { "Receiving from Phone" };
            if self.total_files > 1 {
                format!("{verb} ({}/{}) · {}%", self.file_idx + 1, self.total_files, self.pct())
            } else {
                format!("{verb} · {}%", self.pct())
            }
        } else if self.finished && self.success {
            let target = if self.phone_name.trim().is_empty() {
                "Phone"
            } else {
                self.phone_name.trim()
            };
            if self.sending {
                if self.total_files > 1 {
                    format!("Sent {} files to {target} ✓", self.total_files)
                } else {
                    format!("Sent to {target} ✓")
                }
            } else {
                format!("Received from {target}: {}", self.file_name)
            }
        } else if let Some(ref e) = self.error {
            format!("Phone Drop failed: {e}")
        } else {
            "Phone Drop".into()
        }
    }
}

pub type PhoneProgressState = Arc<Mutex<PhoneTransferProgress>>;


#[derive(Debug, Clone)]
pub struct PhoneDaemonRuntime {
    pub pair_token: String,
    pub receive_dir: PathBuf,
    pub paired_device: Option<PairedPhoneDevice>,
    pub listen_port: u16,
    pub strict_lan_encryption: bool,
    pub named_tunnel_url: String,
}

static PENDING_FOCUS_ACTIONS: OnceLock<Mutex<Vec<serde_json::Value>>> = OnceLock::new();

pub(crate) fn queue_pending_focus_action(v: serde_json::Value) {
    let slot = PENDING_FOCUS_ACTIONS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut g) = slot.lock() {
        g.push(v);
    }
}

pub fn take_pending_focus_actions() -> Vec<serde_json::Value> {
    let slot = PENDING_FOCUS_ACTIONS.get_or_init(|| Mutex::new(Vec::new()));
    slot.lock()
        .map(|mut g| g.drain(..).collect())
        .unwrap_or_default()
}

pub(crate) fn pending_focus_actions_len() -> usize {
    let slot = PENDING_FOCUS_ACTIONS.get_or_init(|| Mutex::new(Vec::new()));
    slot.lock().map(|g| g.len()).unwrap_or(0)
}


// =================================================================================================
// Utilities
// =================================================================================================

fn post_window_msg(hwnd_raw: usize, msg: u32) {
    if hwnd_raw != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd_raw as _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

fn update_progress(progress: &PhoneProgressState, hwnd_raw: usize, val: PhoneTransferProgress) {
    if let Ok(mut g) = progress.lock() {
        *g = val;
    }
    post_window_msg(hwnd_raw, WM_APP_PHONE_PROGRESS);
}

fn now_tick_u64() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_qr_matrix_with_valid_finders_for_lan_url() {
        let m = encode_qr("http://192.168.1.42:54321/d/A7K9M2P4").expect("QR encoding failed");
        let n = m.len();
        assert_eq!(n, 29);
        assert_eq!(m[0].len(), n);
        assert!(m[0][0] && m[3][3] && m[6][6] && !m[1][1]);
        assert!(m[0][n - 1] && m[3][n - 4] && !m[1][n - 2]);
        assert!(m[n - 1][0] && m[n - 4][3] && !m[n - 2][1]);

        let cfg = PhoneDropConfig {
            pair_token: crate::config::generate_pairing_token_256(),
            listen_port: 47821,
            receive_dir: String::new(),
            paired_device: None,
            ..Default::default()
        };
        let (pair_json, pair_qr) = build_pairing_qr_payload(&cfg);
        assert!(pair_json.contains("\"token\""));
        assert!(pair_json.contains("47821"));
        assert!(pair_qr.is_some());
    }

    #[test]
    fn filters_virtual_vpn_and_prefers_real_wifi_lan_ip() {
        assert!(is_virtual_or_vpn_adapter_name("vEthernet (WSL (Hyper-V firewall))"));
        assert!(is_virtual_or_vpn_adapter_name("VMware Virtual Ethernet Adapter for VMnet8"));
        assert!(is_virtual_or_vpn_adapter_name("Tailscale Tunnel"));
        assert!(is_virtual_or_vpn_adapter_name("WireGuard Tunnel"));
        assert!(!is_virtual_or_vpn_adapter_name("Wi-Fi"));
        assert!(!is_virtual_or_vpn_adapter_name("Ethernet"));

        assert!(!is_usable_lan_ipv4(Ipv4Addr::new(127, 0, 0, 1)));
        assert!(!is_usable_lan_ipv4(Ipv4Addr::new(169, 254, 10, 4)));
        assert!(!is_usable_lan_ipv4(Ipv4Addr::new(100, 100, 12, 3)));
        assert!(is_tailscale_ipv4(Ipv4Addr::new(100, 94, 172, 96)));
        assert!(is_tailscale_ipv4(Ipv4Addr::new(100, 100, 97, 4)));
        assert!(is_usable_lan_ipv4(Ipv4Addr::new(192, 168, 1, 25)));

        let wifi_score = score_lan_candidate(Ipv4Addr::new(192, 168, 1, 25), 71, "Wi-Fi", true);
        let eth_score = score_lan_candidate(Ipv4Addr::new(172, 24, 0, 1), 6, "Ethernet", false);
        assert!(wifi_score > eth_score);
    }

    #[test]
    fn bidirectional_authenticated_transfer_and_lan_to_tailscale_fallback() {
        let token = crate::config::generate_pairing_token_256();
        let recv_dir = std::env::temp_dir().join(format!("mynotch_pd_recv_{}", std::process::id()));
        let _ = fs::remove_dir_all(&recv_dir);
        fs::create_dir_all(&recv_dir).unwrap();

        // Bind daemon on an ephemeral OS port (passing port >= 1024)
        let probe_sock = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        let cfg = PhoneDropConfig {
            pair_token: token.clone(),
            listen_port: port,
            receive_dir: recv_dir.to_string_lossy().into_owned(),
            paired_device: None,
            ..Default::default()
        };
        let mb: PhoneDropMailbox = Arc::new(Mutex::new(Vec::new()));
        let pm: PhonePairMailbox = Arc::new(Mutex::new(None));
        let pg: PhoneProgressState = Arc::new(Mutex::new(PhoneTransferProgress::default()));
        let cm: PhoneContinuityMailbox = Arc::new(Mutex::new(Vec::new()));
        let rs: SharedRemotePcStatus = Arc::new(Mutex::new(RemotePcStatusSnapshot::default()));

        let mut daemon = PhoneDropDaemon::start(
            HWND(std::ptr::null_mut()),
            &cfg,
            mb.clone(),
            pm.clone(),
            pg.clone(),
            cm.clone(),
            rs.clone(),
        )
        .expect("start daemon");

        // 1. Reject unauthenticated request
        let mut bad = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        write!(bad, "POST /upload?name=evil.txt HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer wrongtoken\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        let mut bad_resp = String::new();
        let _ = bad.read_to_string(&mut bad_resp);
        assert!(bad_resp.contains("401"), "expected 401, got: {bad_resp:?}");

        // 2. Phone -> PC pairing + streaming 16MB upload test (low RAM streaming!)
        let mut pair_req = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        let pair_body = format!(
            r#"{{"token":"{token}","phone_name":"Demo Phone","lan_ip":"127.0.0.1","tailscale_ip":"100.64.0.2","port":{port},"battery_pct":84}}"#
        );
        write!(
            pair_req,
            "POST /pair HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{pair_body}",
            pair_body.len()
        )
        .unwrap();
        let mut pair_resp = String::new();
        pair_req.read_to_string(&mut pair_resp).unwrap();
        assert!(pair_resp.contains("200 OK"));
        let upd = pm.lock().unwrap().take().expect("pair update queued");
        assert_eq!(upd.device.phone_name, "Demo Phone");
        assert_eq!(upd.battery_pct, Some(84));

        // Simulate PC -> Phone with dead/unreachable LAN IP so it MUST fall back to tailscale_ip (`127.0.0.1` stand-in)
        let big_src = recv_dir.join("big_video_test.bin");
        let payload_len = 8 * 1024 * 1024usize;
        {
            let mut f = File::create(&big_src).unwrap();
            let block = vec![0xA5u8; 65_536];
            for _ in 0..(payload_len / block.len()) {
                f.write_all(&block).unwrap();
            }
        }
        let simulated_phone = PairedPhoneDevice {
            phone_name: "Demo Phone".into(),
            // TEST-NET-2 non-routable blackhole port on localhost-unreachable address? Use unused localhost port for instant ECONNREFUSED fallback!
            phone_lan_ip: "127.0.0.1".into(),
            phone_tailscale_ip: "127.0.0.1".into(),
            phone_port: port,
            paired_at_epoch: 1,
        };
        // First test direct hybrid upload into our daemon receiver
        let mut seen_progress = 0u64;
        let (sent_bytes, route_used) = send_file_to_phone_hybrid(
            &simulated_phone,
            &token,
            &big_src,
            |done, _tot, _r| seen_progress = done,
        )
        .expect("hybrid send succeeded");
        assert_eq!(sent_bytes as usize, payload_len);
        assert_eq!(seen_progress as usize, payload_len);
        assert_eq!(route_used, "Local Wi-Fi");

        // Now test LAN -> Tailscale automatic fallback: bind a Tailscale-route receiver on loopback port2 while LAN points to an unbound port
        let free_probe = TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_port = free_probe.local_addr().unwrap().port();
        drop(free_probe);
        // Set phone_port = closed_port? Wait: both share phone_port in prod; simulate dead LAN IP ("192.0.2.99") -> Tailscale ("127.0.0.1")!
        let fallback_phone = PairedPhoneDevice {
            phone_name: "Demo Phone".into(),
            phone_lan_ip: format!("192.0.2.{}", (closed_port % 250).max(1)),
            phone_tailscale_ip: "127.0.0.1".into(),
            phone_port: port,
            paired_at_epoch: 1,
        };
        let (fb_bytes, fb_route) = send_file_to_phone_hybrid(
            &fallback_phone,
            &token,
            &big_src,
            |_, _, _| {},
        )
        .expect("Tailscale fallback send succeeded");
        assert_eq!(fb_bytes as usize, payload_len);
        assert_eq!(fb_route, "Tailscale");

        let received = mb.lock().unwrap();
        assert_eq!(received.len(), 2);
        assert!(received[0].path.exists());
        assert_eq!(fs::metadata(&received[0].path).unwrap().len() as usize, payload_len);
        assert!(received[1].path.exists());
        assert_ne!(received[0].path, received[1].path); // auto-suffixed without clobbering!
        drop(received);

        daemon.stop_now();
        let _ = fs::remove_dir_all(&recv_dir);
    }

    #[test]
    fn phone_drop_http_serves_page_and_file_download() {
        let tmp = std::env::temp_dir().join("mynotch_phone_drop_test.txt");
        fs::write(&tmp, b"Hello Phone Drop!").unwrap();
        let mb: PhoneDropMailbox = Arc::new(Mutex::new(Vec::new()));
        let mut srv = PhoneDropServer::start(HWND(std::ptr::null_mut()), tmp.clone(), mb.clone())
            .expect("PhoneDropServer failed");
        assert_eq!(srv.file_path, tmp);

        let without_scheme = srv.url.trim_start_matches("http://");
        let (addr, path) = without_scheme.split_once('/').unwrap();
        let path_part = path.to_string();
        let req_addr = if addr.starts_with("127.") {
            addr.to_string()
        } else {
            let port = addr.split(':').nth(1).unwrap();
            format!("127.0.0.1:{port}")
        };

        let mut stream = TcpStream::connect(&req_addr).expect("TCP connect failed");
        write!(stream, "GET /{path_part} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.contains("200 OK"));
        assert!(resp.contains("mynotch_phone_drop_test.txt"));

        let tok = path_part.trim_start_matches("d/");
        let mut dl = TcpStream::connect(&req_addr).expect("TCP dl connect failed");
        write!(dl, "GET /file/{tok} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut dl_resp = String::new();
        dl.read_to_string(&mut dl_resp).unwrap();
        assert!(dl_resp.contains("Hello Phone Drop!"));

        let payload = b"UploadedFromPhone123";
        let mut up = TcpStream::connect(&req_addr).expect("TCP up connect failed");
        write!(
            up,
            "POST /raw/{tok}?name=test_phone_upload.txt HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        )
        .unwrap();
        up.write_all(payload).unwrap();
        let mut up_resp = String::new();
        up.read_to_string(&mut up_resp).unwrap();
        assert!(up_resp.contains("200 OK"));
        let uploaded = mb.lock().unwrap().pop().expect("Uploaded path in mailbox");
        assert_eq!(fs::read(&uploaded.path).unwrap(), payload);
        let _ = fs::remove_file(&uploaded.path);

        srv.stop_now();
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn continuity_endpoints_clipboard_url_camera_notif_and_remote_work_over_hybrid() {
        let token = crate::config::generate_pairing_token_256();
        let recv_dir = std::env::temp_dir().join(format!("mynotch_cont_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&recv_dir);
        fs::create_dir_all(&recv_dir).unwrap();

        let probe_sock = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        let cfg = PhoneDropConfig {
            pair_token: token.clone(),
            listen_port: port,
            receive_dir: recv_dir.to_string_lossy().into_owned(),
            paired_device: None,
            ..Default::default()
        };
        let mb: PhoneDropMailbox = Arc::new(Mutex::new(Vec::new()));
        let pm: PhonePairMailbox = Arc::new(Mutex::new(None));
        let pg: PhoneProgressState = Arc::new(Mutex::new(PhoneTransferProgress::default()));
        let cm: PhoneContinuityMailbox = Arc::new(Mutex::new(Vec::new()));
        let rs: SharedRemotePcStatus = Arc::new(Mutex::new(RemotePcStatusSnapshot {
            pc_name: "DESKTOP-TEST".into(),
            track_title: "Midnight City".into(),
            track_artist: "M83".into(),
            is_playing: true,
            has_media: true,
            volume_pct: 64,
            muted: false,
            ambient_rgb: [99, 102, 241],
            ..Default::default()
        }));

        let mut daemon = PhoneDropDaemon::start(
            HWND(std::ptr::null_mut()),
            &cfg,
            mb,
            pm.clone(),
            pg,
            cm.clone(),
            rs,
        )
        .expect("start continuity daemon");

        let dev = PairedPhoneDevice {
            phone_name: "Demo Phone".into(),
            phone_lan_ip: "127.0.0.1".into(),
            phone_tailscale_ip: "127.0.0.1".into(),
            phone_port: port,
            paired_at_epoch: 1,
        };

        // 1. Clipboard text + image
        let (st, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/clipboard",
            "application/json",
            "",
            br#"{"text":"Hello Continuity","phone_name":"Demo Phone"}"#,
        )
        .unwrap();
        assert_eq!(st, 200);

        let (st_img, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/clipboard?type=image&name=clip.png",
            "image/png",
            "",
            b"\x89PNGFAKECLIP",
        )
        .unwrap();
        assert_eq!(st_img, 200);

        // 2. Open URL
        let (st_url, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/open-url",
            "application/json",
            "",
            br#"{"url":"https://github.com","phone_name":"Demo Phone"}"#,
        )
        .unwrap();
        assert_eq!(st_url, 200);
        assert!(send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/open-url",
            "application/json",
            "",
            br#"{"url":"file:///C:/evil.exe"}"#,
        )
        .is_err());

        // 3. Phone Notification & Call
        let (st_notif, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/phone-notification",
            "application/json",
            "",
            br#"{"phone_name":"Demo Phone","app_name":"WhatsApp","title":"Contact","body":"On my way","is_call":false}"#,
        )
        .unwrap();
        assert_eq!(st_notif, 200);

        // 4. Continuity Camera callback -> AI target
        let (st_cam, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/upload?name=photo.jpg&continuity_target=ai",
            "application/octet-stream",
            "",
            b"\xFF\xD8\xFFFAKEJPEG",
        )
        .unwrap();
        assert_eq!(st_cam, 200);

        // 5. Remote PC Status & Actions + Keep-Alive Trackpad
        let (st_rem, rem_json, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "GET",
            "/remote/status",
            "application/json",
            "",
            &[],
        )
        .unwrap();
        assert_eq!(st_rem, 200);
        assert!(rem_json.contains("Midnight City"));
        assert!(rem_json.contains("64"));

        let (st_act, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/remote/action",
            "application/json",
            "",
            br#"{"action":"volume","volume":82}"#,
        )
        .unwrap();
        assert_eq!(st_act, 200);

        let (st_lock, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/remote/action",
            "application/json",
            "",
            br#"{"action":"lock"}"#,
        )
        .unwrap();
        assert_eq!(st_lock, 200);

        let (st_inp, _, _) = send_http_to_phone_hybrid(
            &dev,
            &token,
            "POST",
            "/remote/input",
            "application/json",
            "",
            br#"{"type":"move","dx":0,"dy":0}"#,
        )
        .unwrap();
        assert_eq!(st_inp, 200);

        let events = cm.lock().unwrap();
        assert_eq!(events.len(), 7);
        assert!(matches!(&events[0], ContinuityEvent::ClipboardText { text, .. } if text == "Hello Continuity"));
        assert!(matches!(&events[1], ContinuityEvent::ClipboardImage { bytes, .. } if bytes == b"\x89PNGFAKECLIP"));
        assert!(matches!(&events[2], ContinuityEvent::OpenUrl { url, .. } if url == "https://github.com"));
        assert!(matches!(&events[3], ContinuityEvent::PhoneNotification { app_name, .. } if app_name == "WhatsApp"));
        assert!(matches!(&events[4], ContinuityEvent::ContinuityPhoto { target_ai: true, .. }));
        assert!(matches!(&events[5], ContinuityEvent::RemoteVolume { .. }));
        assert!(matches!(&events[6], ContinuityEvent::RemoteLockPc));
        drop(events);

        daemon.stop_now();
        let _ = fs::remove_dir_all(&recv_dir);
    }

    #[test]
    fn binary_clipboard_guard_and_sha256_fingerprint_work() {
        assert!(looks_like_binary_clipboard_garbage("\u{FFFD}PNG\r\n\x1a\n"));
        assert!(looks_like_binary_clipboard_garbage("PNG\u{0000}IHDR"));
        assert!(!looks_like_binary_clipboard_garbage("Hello World — مرحبا https://example.com"));
        let abc = clipboard_fingerprint_sha256(b"abc");
        assert_eq!(abc[0], 0xba);
        assert_eq!(abc[1], 0x78);
        assert_eq!(abc[31], 0xad);
    }

    #[test]
    fn direct_touch_monitor_normalization_varies_across_coordinates_and_monitors() {
        let mons = crate::widgets::screen_stream::enumerate_monitors();
        assert!(!mons.is_empty());
        let (px0_a, py0_a, ax0_a, ay0_a) = map_monitor_norm_to_virtual(0, 0.20, 0.25).unwrap();
        let (px0_b, py0_b, ax0_b, ay0_b) = map_monitor_norm_to_virtual(0, 0.80, 0.75).unwrap();
        assert_ne!(px0_a, px0_b);
        assert_ne!(py0_a, py0_b);
        assert_ne!(ax0_a, ax0_b);
        assert_ne!(ay0_a, ay0_b);
        let m0 = &mons[0];
        assert!((px0_a - (m0.x + ((0.20 * (m0.width - 1) as f64).round() as i32))).abs() <= 1);
        assert!((py0_b - (m0.y + ((0.75 * (m0.height - 1) as f64).round() as i32))).abs() <= 1);
        if mons.len() > 1 {
            let (px1, py1, ax1, ay1) = map_monitor_norm_to_virtual(1, 0.25, 0.50).unwrap();
            assert_ne!((px1, py1), (px0_a, py0_a));
            assert_ne!((ax1, ay1), (ax0_a, ay0_a));
        }
    }

    #[test]
    fn sandboxed_pc_file_browser_rejects_traversal_and_invalid_roots() {
        assert!(resolve_sandboxed_pc_path("system32", "").is_err());
        assert!(resolve_sandboxed_pc_path("downloads", "../AppData").is_err());
        assert!(resolve_sandboxed_pc_path("desktop", "..\\Windows\\System32").is_err());
        assert!(resolve_sandboxed_pc_path("downloads", "C:\\Windows").is_err());
        assert!(resolve_sandboxed_pc_path("downloads", "/etc/passwd").is_err());
        assert!(resolve_sandboxed_pc_path("downloads", "foo\0bar").is_err());

        let base = std::env::temp_dir().join("mynotch_sandbox_browser_test");
        let sub = base.join("docs");
        let _ = fs::create_dir_all(&sub);
        let sample = sub.join("hello.txt");
        let _ = fs::write(&sample, b"nens");
        assert!(resolve_sandboxed_in_dir(&base, "").is_ok());
        assert!(resolve_sandboxed_in_dir(&base, "docs/hello.txt").is_ok());
        assert!(resolve_sandboxed_in_dir(&base, "../other").is_err());
        assert!(resolve_sandboxed_in_dir(&base, "docs/../../Windows").is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn remote_keyboard_unicode_and_shortcut_combos_parse_cleanly() {
        assert_eq!(parse_virtual_key("esc"), Some(VK_ESCAPE));
        assert_eq!(parse_virtual_key("escape"), Some(VK_ESCAPE));
        assert_eq!(parse_virtual_key("Tab"), Some(VK_TAB));
        assert_eq!(parse_virtual_key("enter"), Some(VK_RETURN));
        assert_eq!(parse_virtual_key("backspace"), Some(VK_BACK));
        assert_eq!(parse_virtual_key("win"), Some(VK_LWIN));
        assert_eq!(parse_virtual_key("up"), Some(VK_UP));
        assert_eq!(parse_virtual_key("c"), Some(VIRTUAL_KEY(b'C' as u16)));

        let (mods, key) = parse_key_combo("alt+tab").expect("alt+tab");
        assert_eq!(mods, vec![VK_MENU]);
        assert_eq!(key, VK_TAB);

        let (mods2, key2) = parse_key_combo("Ctrl+Shift+Z").expect("ctrl+shift+z");
        assert_eq!(mods2, vec![VK_CONTROL, VK_SHIFT]);
        assert_eq!(key2, VIRTUAL_KEY(b'Z' as u16));

        // Mixed English + Arabic + surrogate emoji UTF-16 encoding
        let units = encode_unicode_units("Hi مرحبا 😊\n");
        let decoded = String::from_utf16(&units).expect("valid utf16");
        assert_eq!(decoded, "Hi مرحبا 😊\r");
    }

    #[test]
    fn remote_brightness_shutdown_restart_routing_and_mac_format_work() {
        assert_eq!(
            resolve_remote_action_name("/remote/brightness", &serde_json::json!({"brightness": 65})),
            "brightness"
        );
        assert_eq!(
            resolve_remote_action_name("/remote/action", &serde_json::json!({"action": "SHUTDOWN"})),
            "shutdown"
        );
        assert_eq!(
            resolve_remote_action_name("/remote/action", &serde_json::json!({"action": "Restart"})),
            "restart"
        );
        assert_eq!(
            parse_brightness_value(&serde_json::json!({"brightness": 140})),
            Some(100)
        );
        assert_eq!(
            parse_brightness_value(&serde_json::json!({"level": 42})),
            Some(42)
        );

        assert_eq!(
            format_mac_bytes(&[0xC0, 0xB8, 0x83, 0x81, 0x9D, 0x0E]).as_deref(),
            Some("C0:B8:83:81:9D:0E")
        );
        assert_eq!(format_mac_bytes(&[0, 0, 0, 0, 0, 0]), None);
        if let Some(mac) = detect_lan_mac() {
            assert_eq!(mac.len(), 17);
            assert_eq!(mac.matches(':').count(), 5);
        }

        // Verify full HTTP route parsing/auth/response for shutdown, restart, and brightness safely under #[cfg(test)]
        let rt = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let recv_dir = std::env::temp_dir().join(format!("mynotch_power_br_{rt}"));
        let _ = fs::create_dir_all(&recv_dir);
        let probe_sock = TcpListener::bind("127.0.0.1:0").unwrap();
        let eph_port = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        let mut cfg = PhoneDropConfig::default();
        cfg.listen_port = eph_port;
        cfg.pair_token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into();
        cfg.receive_dir = recv_dir.to_string_lossy().to_string();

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
        let (st_sd, body_sd, _) = send_http_to_phone_hybrid(
            &dev,
            &cfg.pair_token,
            "POST",
            "/remote/action",
            "application/json",
            "",
            br#"{"action":"shutdown"}"#,
        )
        .unwrap();
        assert_eq!(st_sd, 200);
        assert!(body_sd.contains("\"action\":\"shutdown\"") || body_sd.contains("\"ok\":true"));

        let (st_rs, body_rs, _) = send_http_to_phone_hybrid(
            &dev,
            &cfg.pair_token,
            "POST",
            "/remote/action",
            "application/json",
            "",
            br#"{"action":"restart"}"#,
        )
        .unwrap();
        assert_eq!(st_rs, 200);
        assert!(body_rs.contains("\"action\":\"restart\"") || body_rs.contains("\"ok\":true"));

        let target_br = crate::widgets::hud_monitors::query_display_brightness().unwrap_or(80);
        let payload = format!(r#"{{"action":"brightness","brightness":{target_br}}}"#);
        let (st_br, body_br, _) = send_http_to_phone_hybrid(
            &dev,
            &cfg.pair_token,
            "POST",
            "/remote/brightness",
            "application/json",
            "",
            payload.as_bytes(),
        )
        .unwrap();
        assert_eq!(st_br, 200);
        let br_json: serde_json::Value =
            serde_json::from_str(&body_br).expect("valid brightness JSON response");
        if br_json["ok"].as_bool() == Some(true) {
            assert_eq!(br_json["supported"].as_bool(), Some(true));
            assert!(br_json["brightness_pct"].as_u64().is_some());
        } else {
            // Physical LCD/DDC writes may be unsupported or denied in headless CI/sandbox.
            assert_eq!(br_json["ok"].as_bool(), Some(false));
            assert_eq!(br_json["supported"].as_bool(), Some(false));
            assert!(br_json["error"]
                .as_str()
                .is_some_and(|msg| !msg.trim().is_empty()));
        }

        daemon.stop_now();
        let _ = fs::remove_dir_all(&recv_dir);
    }

    #[test]
    fn aes256_gcm_v2_aad_replay_and_strict_lan_encryption_work() {
        let rt = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let recv_dir = std::env::temp_dir().join(format!("mynotch_sec_v2_{rt}"));
        let _ = fs::create_dir_all(&recv_dir);
        let probe_sock = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        let token = crate::config::generate_pairing_token_256();
        let key = derive_aes256_key_from_token(&token);
        let mut cfg = PhoneDropConfig::default();
        cfg.listen_port = port;
        cfg.pair_token = token.clone();
        cfg.receive_dir = recv_dir.to_string_lossy().to_string();
        cfg.strict_lan_encryption = false;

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

        fn raw_http(port: u16, hdr: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
            let mut s = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], port))).unwrap();
            s.write_all(hdr.as_bytes()).unwrap();
            if !body.is_empty() {
                s.write_all(body).unwrap();
            }
            let _ = s.flush();
            let mut raw = Vec::new();
            let _ = s.read_to_end(&mut raw);
            let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
            let hdr_txt = String::from_utf8_lossy(&raw[..split]).into_owned();
            let code = hdr_txt
                .lines()
                .next()
                .unwrap_or("")
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(0);
            (code, hdr_txt, raw[split + 4..].to_vec())
        }

        // 1. Valid AES-GCM-v2 GET /ping roundtrip + AAD response decryption
        let now_ts = current_unix_secs();
        let ping_aad = build_aes_gcm_v2_aad("GET", "/ping", now_ts);
        let (nonce1, _empty_ct) = aes256_gcm_encrypt_with_aad(&key, b"", Some(&ping_aad)).unwrap();
        let b64_n1 = encode_nonce_b64(&nonce1);
        let req_v2_ping = format!(
            "GET /ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nX-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {b64_n1}\r\nX-Nens-Ts: {now_ts}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let (st1, rh1, rb1) = raw_http(port, &req_v2_ping, b"");
        assert_eq!(st1, 200);
        let parsed1 = parse_enc_headers_v2_from_block(&rh1).expect("v2 resp headers");
        assert_eq!(parsed1.version, EncProtocolVersion::V2);
        let resp_aad1 = build_aes_gcm_v2_aad("GET", "/ping", parsed1.ts_secs.unwrap());
        let plain1 = aes256_gcm_decrypt_with_aad(&key, &parsed1.nonce, &rb1, Some(&resp_aad1))
            .expect("decrypt v2 resp");
        let txt1 = String::from_utf8_lossy(&plain1);
        assert!(txt1.contains("\"ok\":true"));
        assert!(txt1.contains("\"enc_v2_supported\":true"));

        // 2. Duplicate v2 nonce -> 409 Conflict
        let (st_dup, _, _) = raw_http(port, &req_v2_ping, b"");
        assert_eq!(st_dup, 409);

        // 3. Stale timestamp (> 30s skew) -> 403 Forbidden
        let stale_ts = now_ts - 45;
        let nonce_stale = [3u8; 12];
        let req_stale = format!(
            "GET /ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nX-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {}\r\nX-Nens-Ts: {stale_ts}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            encode_nonce_b64(&nonce_stale)
        );
        let (st_stale, _, _) = raw_http(port, &req_stale, b"");
        assert_eq!(st_stale, 403);

        // 4. Wrong-path AAD on POST /remote/action -> 400 Bad Request
        let wrong_aad = build_aes_gcm_v2_aad("POST", "/remote/brightness", now_ts);
        let (nonce_bad, ct_bad) =
            aes256_gcm_encrypt_with_aad(&key, br#"{"action":"play_pause"}"#, Some(&wrong_aad)).unwrap();
        let req_bad_aad = format!(
            "POST /remote/action HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nX-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {}\r\nX-Nens-Ts: {now_ts}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            encode_nonce_b64(&nonce_bad),
            ct_bad.len()
        );
        let (st_bad, _, _) = raw_http(port, &req_bad_aad, &ct_bad);
        assert_eq!(st_bad, 400);

        // 5. Enable strict_lan_encryption: unencrypted GET /ping -> 426, POST /pair -> 200, v2 GET /ping -> 200
        cfg.strict_lan_encryption = true;
        daemon.sync_config(&cfg);

        let req_plain_ping = format!(
            "GET /ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let (st_426, _, _) = raw_http(port, &req_plain_ping, b"");
        assert_eq!(st_426, 426);

        let pair_body = br#"{"phone_name":"StrictTestPhone"}"#;
        let req_plain_pair = format!(
            "POST /pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            pair_body.len()
        );
        let (st_pair, _, _) = raw_http(port, &req_plain_pair, pair_body);
        assert_eq!(st_pair, 200);

        let (nonce2, _) = aes256_gcm_encrypt_with_aad(&key, b"", Some(&ping_aad)).unwrap();
        let req_v2_ok = format!(
            "GET /ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nX-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {}\r\nX-Nens-Ts: {now_ts}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            encode_nonce_b64(&nonce2)
        );
        let (st_v2_ok, _, _) = raw_http(port, &req_v2_ok, b"");
        assert_eq!(st_v2_ok, 200);

        daemon.stop_now();
        let _ = fs::remove_dir_all(&recv_dir);
    }

    #[test]
    fn chunked_aes_gcm_upload_and_file_download_work_under_strict_mode() {
        use std::io::{Read, Write};
        use std::net::TcpStream;

        let recv_dir = std::env::temp_dir().join(format!("nens_test_chunked_{}", std::process::id()));
        let _ = fs::remove_dir_all(&recv_dir);
        fs::create_dir_all(&recv_dir).unwrap();

        let token = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210".to_string();
        let mut cfg = crate::config::PhoneDropConfig {
            listen_port: 0,
            pair_token: token.clone(),
            receive_dir: recv_dir.to_string_lossy().into_owned(),
            strict_lan_encryption: true,
            ..Default::default()
        };
        let mailbox: PhoneDropMailbox = Arc::new(Mutex::new(Vec::new()));
        let pair_mailbox: PhonePairMailbox = Arc::new(Mutex::new(None));
        let progress: PhoneProgressState = Arc::new(Mutex::new(PhoneTransferProgress::default()));
        let cont_mb: PhoneContinuityMailbox = Arc::new(Mutex::new(Vec::new()));
        let remote_st: SharedRemotePcStatus = Arc::new(Mutex::new(RemotePcStatusSnapshot::default()));

        let mut daemon = PhoneDropDaemon::start(
            HWND::default(),
            &cfg,
            mailbox,
            pair_mailbox,
            progress,
            cont_mb,
            remote_st,
        )
        .expect("start daemon");
        cfg.listen_port = daemon.listen_port();
        let port = daemon.listen_port();
        let key = derive_aes256_key_from_token(&token);

        let raw_http = |req_hdr: &str, body: &[u8]| -> (u16, String, Vec<u8>) {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            stream.write_all(req_hdr.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
            let _ = stream.flush();
            let mut raw = Vec::new();
            let _ = stream.read_to_end(&mut raw);
            let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(raw.len());
            let hdr_txt = String::from_utf8_lossy(&raw[..split]).into_owned();
            let status = hdr_txt
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(0);
            let resp_body = if split + 4 <= raw.len() { raw[split + 4..].to_vec() } else { Vec::new() };
            (status, hdr_txt, resp_body)
        };

        // 1. Plain upload & plain download under strict mode -> 426
        let req_plain_up = format!(
            "POST /upload?name=plain.bin HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: 4\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(raw_http(&req_plain_up, b"test").0, 426);

        let req_plain_dl = format!(
            "GET /remote/file?root=downloads&path=missing.bin HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(raw_http(&req_plain_dl, b"").0, 426);

        // 2. Chunked AES-256-GCM upload (>70KB split into two frames) succeeds under strict mode
        let mut payload = vec![0x3Au8; 70_000];
        payload.extend_from_slice(b"-end-of-stream-payload");
        let mut framed = Vec::new();
        write_chunked_aes_gcm_frame(&mut framed, &key, &payload[..40_000]).unwrap();
        write_chunked_aes_gcm_frame(&mut framed, &key, &payload[40_000..]).unwrap();
        write_chunked_aes_gcm_eof(&mut framed).unwrap();

        let req_chunked_up = format!(
            "POST /upload?name=streamed.bin HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nX-Nens-Stream-Enc: {STREAM_ENC_HEADER_VALUE}\r\nConnection: close\r\n\r\n"
        );
        let (st_up, _, _) = raw_http(&req_chunked_up, &framed);
        assert_eq!(st_up, 200);
        let saved = fs::read(recv_dir.join("streamed.bin")).expect("saved file readable");
        assert_eq!(saved, payload);

        // 3. Chunked AES-256-GCM file download from sandboxed downloads root decrypts cleanly
        if let Ok((_, dl_root)) = resolve_sandboxed_pc_root("downloads") {
            let fname = format!("_nens_test_dl_{}.bin", std::process::id());
            let test_path = dl_root.join(&fname);
            struct RemoveGuard(PathBuf);
            impl Drop for RemoveGuard {
                fn drop(&mut self) {
                    let _ = fs::remove_file(&self.0);
                }
            }
            if fs::write(&test_path, &payload).is_ok() {
                let _rm = RemoveGuard(test_path);
                let req_dl = format!(
                    "GET /remote/file?root=downloads&path={fname} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nX-Nens-Stream-Enc: {STREAM_ENC_HEADER_VALUE}\r\nConnection: close\r\n\r\n"
                );
                let (st_dl, hdr_dl, body_dl) = raw_http(&req_dl, b"");
                assert_eq!(st_dl, 200);
                assert!(header_requests_chunked_stream_enc(&hdr_dl));
                let mut cur = std::io::Cursor::new(&body_dl);
                let mut rebuilt = Vec::new();
                while let Some(chunk) = read_chunked_aes_gcm_frame(&mut cur, &key).expect("decode dl chunk") {
                    rebuilt.extend_from_slice(&chunk);
                }
                assert_eq!(rebuilt, payload);
            }
        }

        daemon.stop_now();
        let _ = fs::remove_dir_all(&recv_dir);
    }

    #[test]
    fn rich_phone_notification_parses_thread_image_and_voice_note() {
        use std::io::{Read, Write};
        use std::net::TcpStream;

        let recv_dir = std::env::temp_dir().join(format!("nens_test_rich_notif_{}", std::process::id()));
        let _ = fs::remove_dir_all(&recv_dir);
        fs::create_dir_all(&recv_dir).unwrap();

        let token = "11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff".to_string();
        let test_port = TcpListener::bind("127.0.0.1:0")
            .expect("probe free port")
            .local_addr()
            .unwrap()
            .port()
            .max(1025);
        let cfg = crate::config::PhoneDropConfig {
            listen_port: test_port,
            pair_token: token.clone(),
            receive_dir: recv_dir.to_string_lossy().into_owned(),
            strict_lan_encryption: false,
            ..Default::default()
        };
        let mailbox: PhoneDropMailbox = Arc::new(Mutex::new(Vec::new()));
        let pair_mailbox: PhonePairMailbox = Arc::new(Mutex::new(None));
        let progress: PhoneProgressState = Arc::new(Mutex::new(PhoneTransferProgress::default()));
        let cont_mb: PhoneContinuityMailbox = Arc::new(Mutex::new(Vec::new()));
        let remote_st: SharedRemotePcStatus = Arc::new(Mutex::new(RemotePcStatusSnapshot::default()));

        let mut daemon = PhoneDropDaemon::start(
            HWND::default(),
            &cfg,
            mailbox,
            pair_mailbox,
            progress,
            cont_mb.clone(),
            remote_st,
        )
        .expect("start daemon");
        let port = daemon.listen_port();

        let fake_jpg = b"\xFF\xD8\xFF\xE0JFIF_TEST_THUMBNAIL";
        let fake_ogg = b"OggS_TEST_VOICE_NOTE";
        let payload = serde_json::json!({
            "phone_name": "Pixel 9",
            "app_name": "WhatsApp",
            "title": "Design Team",
            "body": "Alex: Voice message (0:14)",
            "is_call": false,
            "can_reply": true,
            "reply_key": "wa_rk_42",
            "sbn_key": "0|com.whatsapp|101|tag|1001",
            "group_key": "wa_thread_design",
            "messages": [
                { "sender": "Maya", "text": "Mockups ready?", "ts": 1700000001000u64 },
                { "sender": "Alex", "text": "Uploading now", "ts": 1700000002000u64 }
            ],
            "image_b64": crate::util::base64::encode(fake_jpg),
            "audio_b64": crate::util::base64::encode(fake_ogg),
            "audio_mime": "audio/ogg; codecs=opus",
            "is_voice_note": true,
            "voice_note_secs": 14
        })
        .to_string();

        let req = format!(
            "POST /phone-notification HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        stream.write_all(req.as_bytes()).unwrap();
        stream.write_all(payload.as_bytes()).unwrap();
        let _ = stream.flush();
        let mut raw = Vec::new();
        let _ = stream.read_to_end(&mut raw);
        let resp = String::from_utf8_lossy(&raw);
        assert!(resp.contains("200 OK"), "unexpected response: {resp}");

        let events = cont_mb.lock().unwrap();
        assert_eq!(events.len(), 1);
        match &events[0] {
            ContinuityEvent::PhoneNotification {
                phone_name,
                app_name,
                title,
                can_reply,
                reply_key,
                sbn_key,
                group_key,
                messages,
                image_path,
                audio_path,
                is_voice_note,
                voice_note_secs,
                ..
            } => {
                assert_eq!(phone_name, "Pixel 9");
                assert_eq!(app_name, "WhatsApp");
                assert_eq!(title, "Design Team");
                assert!(*can_reply);
                assert_eq!(reply_key, "wa_rk_42");
                assert_eq!(sbn_key, "0|com.whatsapp|101|tag|1001");
                assert_eq!(group_key, "wa_thread_design");
                assert_eq!(messages.len(), 2);
                assert_eq!(messages[0].sender, "Maya");
                assert_eq!(messages[1].text, "Uploading now");
                assert!(*is_voice_note);
                assert_eq!(*voice_note_secs, Some(14));
                let ip = image_path.as_ref().expect("image file saved");
                assert_eq!(fs::read(ip).unwrap(), fake_jpg);
                let _ = fs::remove_file(ip);
                let ap = audio_path.as_ref().expect("audio file saved");
                assert_eq!(ap.extension().and_then(|s| s.to_str()), Some("ogg"));
                assert_eq!(fs::read(ap).unwrap(), fake_ogg);
                let _ = fs::remove_file(ap);
            }
            other => panic!("unexpected continuity event: {other:?}"),
        }

        drop(events);
        daemon.stop_now();
        let _ = fs::remove_dir_all(&recv_dir);
    }

    #[test]
    fn aes256gcm_chunked_roundtrip_and_http_chunked_unwrap_work() {
        let key = derive_aes256_key_from_token("test_chunked_roundtrip_token_64chars_0123456789abcdef0123456789ab");
        let mut plain = Vec::with_capacity(140_000);
        for i in 0..140_000usize {
            plain.push(((i * 31 + 7) & 0xFF) as u8);
        }
        assert_eq!(
            compute_chunked_aes_gcm_encoded_len(plain.len() as u64, 65_536),
            (65_536 + 32) * 2 + ((140_000 - 131_072) + 32) + 4
        );

        let mut binary_stream = Vec::new();
        for ch in plain.chunks(65_536) {
            write_chunked_aes_gcm_frame(&mut binary_stream, &key, ch).unwrap();
        }
        write_chunked_aes_gcm_eof(&mut binary_stream).unwrap();
        assert_eq!(
            binary_stream.len() as u64,
            compute_chunked_aes_gcm_encoded_len(plain.len() as u64, 65_536)
        );

        // Simulate Cloudflare Transfer-Encoding: chunked wrapping of binary_stream
        let mut http_wrapped = Vec::new();
        for piece in binary_stream.chunks(7493) {
            let hdr = format!("{:x}\r\n", piece.len());
            http_wrapped.extend_from_slice(hdr.as_bytes());
            http_wrapped.extend_from_slice(piece);
            http_wrapped.extend_from_slice(b"\r\n");
        }
        http_wrapped.extend_from_slice(b"0\r\n\r\n");

        let mut dechunker = routes_files::HttpChunkedReader::new(std::io::Cursor::new(&http_wrapped));
        let mut recovered = Vec::new();
        while let Some(frame) = read_chunked_aes_gcm_frame(&mut dechunker, &key).expect("decode frame") {
            recovered.extend_from_slice(&frame);
        }
        assert_eq!(recovered, plain);
    }

    #[test]
    fn early_timestamp_validation_and_4mb_chunked_upload_assembly_work() {
        use std::io::{Read, Write};
        use std::net::TcpStream;

        let recv_dir = std::env::temp_dir().join(format!("nens_test_4mb_chunks_{}", std::process::id()));
        let _ = fs::remove_dir_all(&recv_dir);
        fs::create_dir_all(&recv_dir).unwrap();

        let token = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".to_string();
        let test_port = TcpListener::bind("127.0.0.1:0")
            .expect("probe free port")
            .local_addr()
            .unwrap()
            .port()
            .max(1025);
        let cfg = crate::config::PhoneDropConfig {
            listen_port: test_port,
            pair_token: token.clone(),
            receive_dir: recv_dir.to_string_lossy().into_owned(),
            strict_lan_encryption: true,
            ..Default::default()
        };
        let mailbox: PhoneDropMailbox = Arc::new(Mutex::new(Vec::new()));
        let pair_mailbox: PhonePairMailbox = Arc::new(Mutex::new(None));
        let progress: PhoneProgressState = Arc::new(Mutex::new(PhoneTransferProgress::default()));
        let cont_mb: PhoneContinuityMailbox = Arc::new(Mutex::new(Vec::new()));
        let remote_st: SharedRemotePcStatus = Arc::new(Mutex::new(RemotePcStatusSnapshot::default()));

        let mut daemon = PhoneDropDaemon::start(
            HWND::default(),
            &cfg,
            mailbox.clone(),
            pair_mailbox,
            progress,
            cont_mb,
            remote_st,
        )
        .expect("start daemon");
        let port = daemon.listen_port();
        let key = derive_aes256_key_from_token(&token);

        let raw_http = |req_hdr: &str, body: &[u8]| -> (u16, String, Vec<u8>) {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            stream.write_all(req_hdr.as_bytes()).unwrap();
            if !body.is_empty() {
                stream.write_all(body).unwrap();
            }
            let _ = stream.flush();
            let mut raw = Vec::new();
            let _ = stream.read_to_end(&mut raw);
            let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(raw.len());
            let hdr_txt = String::from_utf8_lossy(&raw[..split]).into_owned();
            let status = hdr_txt
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(0);
            let resp_body = if split + 4 <= raw.len() { raw[split + 4..].to_vec() } else { Vec::new() };
            (status, hdr_txt, resp_body)
        };

        // 1. Early timestamp validation: stale X-Nens-Timestamp on a 100 MB header MUST reject with 403 immediately
        // without waiting to read the 100 MB body!
        let stale_ts = current_unix_secs() - 120;
        let nonce_stale = [0x44u8; 12];
        let req_stale = format!(
            "POST /upload?name=huge.bin HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nX-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {}\r\nX-Nens-Timestamp: {stale_ts}\r\nExpect: 100-continue\r\nContent-Length: 104857600\r\nConnection: close\r\n\r\n",
            encode_nonce_b64(&nonce_stale)
        );
        let (st_stale, _, body_stale) = raw_http(&req_stale, b"");
        assert_eq!(st_stale, 403);
        assert!(String::from_utf8_lossy(&body_stale).contains("timestamp_out_of_window"));

        // 2. 4 MB chunked resumable upload assembly (2 chunks: 4 MiB + 128 KiB) with SHA-256 verification
        let chunk0_len = 4 * 1024 * 1024;
        let chunk1_len = 128 * 1024;
        let mut full_data = vec![0u8; chunk0_len + chunk1_len];
        for (i, b) in full_data.iter_mut().enumerate() {
            *b = ((i.wrapping_mul(17) ^ (i >> 8)) & 0xFF) as u8;
        }
        let full_sha = sha256_hex(&full_data);
        let upload_id = "upl_test_4mb_001";

        for (idx, chunk) in [(&full_data[..chunk0_len]), (&full_data[chunk0_len..])].into_iter().enumerate() {
            let chunk_sha = sha256_hex(chunk);
            let ts = current_unix_secs();
            let aad = build_aes_gcm_v2_aad("POST", "/upload/chunk", ts);
            let (nonce, ct) = aes256_gcm_encrypt_with_aad(&key, chunk, Some(&aad)).unwrap();
            let req = format!(
                "POST /upload/chunk?upload_id={upload_id}&chunk_index={idx}&total_chunks=2&filename=big_video.mp4&sha256={chunk_sha} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nX-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {}\r\nX-Nens-Ts: {ts}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                encode_nonce_b64(&nonce),
                ct.len()
            );
            let (st, rh, rb) = raw_http(&req, &ct);
            assert_eq!(st, 200, "chunk {idx} failed: {rh}");
            let parsed = parse_enc_headers_v2_from_block(&rh).unwrap();
            let ra = build_aes_gcm_v2_aad("POST", "/upload/chunk", parsed.ts_secs.unwrap());
            let rp = aes256_gcm_decrypt_with_aad(&key, &parsed.nonce, &rb, Some(&ra)).unwrap();
            assert!(String::from_utf8_lossy(&rp).contains("\"ok\":true"));
        }

        // Complete assembly + full-file SHA-256 check
        let complete_json = serde_json::json!({
            "upload_id": upload_id,
            "total_chunks": 2,
            "filename": "big_video.mp4",
            "sha256": full_sha,
            "phone_name": "TestPhone",
        })
        .to_string();
        let ts_c = current_unix_secs();
        let aad_c = build_aes_gcm_v2_aad("POST", "/upload/complete", ts_c);
        let (nonce_c, ct_c) = aes256_gcm_encrypt_with_aad(&key, complete_json.as_bytes(), Some(&aad_c)).unwrap();
        let req_c = format!(
            "POST /upload/complete HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nX-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {}\r\nX-Nens-Ts: {ts_c}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            encode_nonce_b64(&nonce_c),
            ct_c.len()
        );
        let (st_c, rh_c, rb_c) = raw_http(&req_c, &ct_c);
        assert_eq!(st_c, 200, "complete failed: {rh_c}");
        let parsed_c = parse_enc_headers_v2_from_block(&rh_c).unwrap();
        let ra_c = build_aes_gcm_v2_aad("POST", "/upload/complete", parsed_c.ts_secs.unwrap());
        let rp_c = aes256_gcm_decrypt_with_aad(&key, &parsed_c.nonce, &rb_c, Some(&ra_c)).unwrap();
        let v_c: serde_json::Value = serde_json::from_slice(&rp_c).unwrap();
        assert_eq!(v_c["ok"], true);
        assert_eq!(v_c["saved_as"], "big_video.mp4");
        assert_eq!(v_c["bytes"], (chunk0_len + chunk1_len) as u64);
        assert_eq!(v_c["sha256"], full_sha);

        let assembled_bytes = fs::read(recv_dir.join("big_video.mp4")).expect("assembled file exists");
        assert_eq!(assembled_bytes.len(), full_data.len());
        assert_eq!(sha256_hex(&assembled_bytes), full_sha);

        daemon.stop_now();
        let _ = fs::remove_dir_all(&recv_dir);
    }

    #[test]
    fn wave5_sandboxed_file_ops_enforce_root_traversal_reserved_and_symlink_guards() {
        let base = std::env::temp_dir().join(format!("mynotch_wave5_fs_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let root = base.join("sandbox");
        let outside = base.join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), b"secret").unwrap();

        // mkdir valid + duplicate conflict + reserved Win32 rejection
        let (rel_dir, name) = routes_files::mkdir_in_dir(&root, "", "Projects").expect("mkdir Projects");
        assert_eq!(rel_dir, "Projects");
        assert_eq!(name, "Projects");
        assert!(root.join("Projects").is_dir());

        let dup = routes_files::mkdir_in_dir(&root, "", "Projects").unwrap_err();
        assert_eq!(dup.status_code(), 409);

        for bad_name in ["CON", "nul.txt", "COM1", "LPT9.md", "bad/name", "a:b", ".."] {
            assert!(
                routes_files::mkdir_in_dir(&root, "", bad_name).is_err(),
                "reserved/bad name {bad_name} must fail"
            );
        }

        // create file -> rename valid -> rename traversal/reserved rejected
        fs::write(root.join("Projects/draft.txt"), b"hello").unwrap();
        let (old_rel, new_rel, new_name) =
            routes_files::rename_in_dir(&root, "Projects/draft.txt", "final.txt").expect("rename");
        assert_eq!(old_rel, "Projects/draft.txt");
        assert_eq!(new_rel, "Projects/final.txt");
        assert_eq!(new_name, "final.txt");
        assert!(root.join("Projects/final.txt").is_file());

        assert_eq!(
            routes_files::rename_in_dir(&root, "Projects/final.txt", "AUX.txt")
                .unwrap_err()
                .status_code(),
            400
        );
        assert_eq!(
            routes_files::rename_in_dir(&root, "../outside/secret.txt", "pwn.txt")
                .unwrap_err()
                .status_code(),
            403
        );

        // open validates existence and rejects traversal
        assert_eq!(
            routes_files::open_in_dir(&root, "Projects/final.txt").expect("open valid"),
            "Projects/final.txt"
        );
        assert_eq!(
            routes_files::open_in_dir(&root, "Projects/missing.txt")
                .unwrap_err()
                .status_code(),
            404
        );

        // delete rejects root, traversal, missing (never permanently deletes root)
        assert_eq!(
            routes_files::delete_in_dir(&root, "").unwrap_err().status_code(),
            400
        );
        assert_eq!(
            routes_files::delete_in_dir(&root, "../outside/secret.txt")
                .unwrap_err()
                .status_code(),
            403
        );
        assert_eq!(
            routes_files::delete_in_dir(&root, "Projects/missing.txt")
                .unwrap_err()
                .status_code(),
            404
        );

        // If OS allows symlink creation without admin, verify symlink escape is rejected cleanly
        if std::os::windows::fs::symlink_file(outside.join("secret.txt"), root.join("link.txt")).is_ok() {
            let sym_err = routes_files::resolve_sandboxed_in_dir(&root, "link.txt").unwrap_err();
            assert!(sym_err.to_ascii_lowercase().contains("symlink"));
            assert_eq!(
                routes_files::open_in_dir(&root, "link.txt").unwrap_err().status_code(),
                403
            );
            assert_eq!(
                routes_files::delete_in_dir(&root, "link.txt").unwrap_err().status_code(),
                403
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn wave5_notes_lww_merge_preserves_latest_edit_and_tombstones() {
        let mut local = notes::NotesDocument {
            quick_note: "Local note".to_string(),
            quick_note_updated_at: 1000,
            updated_at: 1000,
            items: vec![
                notes::NoteChecklistItem {
                    id: "a".to_string(),
                    text: "Buy milk".to_string(),
                    checked: false,
                    updated_at: 1000,
                    deleted: false,
                },
                notes::NoteChecklistItem {
                    id: "b".to_string(),
                    text: "Old item".to_string(),
                    checked: false,
                    updated_at: 900,
                    deleted: false,
                },
            ],
        };
        let incoming = notes::NotesIncomingPayload {
            quick_note: Some("Phone updated note".to_string()),
            quick_note_updated_at: Some(2000),
            updated_at: Some(2000),
            items: Some(vec![notes::NoteChecklistItem {
                id: "a".to_string(),
                text: "Buy milk & coffee".to_string(),
                checked: true,
                updated_at: 1500,
                deleted: false,
            }]),
            deleted_ids: Some(vec!["b".to_string()]),
        };

        notes::merge_notes_docs(&mut local, incoming, 2500);
        assert_eq!(local.quick_note, "Phone updated note");
        assert_eq!(local.quick_note_updated_at, 2000);
        let item_a = local.items.iter().find(|i| i.id == "a").expect("item a present");
        assert!(item_a.checked);
        assert_eq!(item_a.text, "Buy milk & coffee");
        assert!(!local.items.iter().any(|i| i.id == "b" && !i.deleted), "item b deleted by incoming delete_id");
    }

    #[test]
    fn wave5_named_tunnel_config_normalization_and_mode_resolution() {
        assert_eq!(
            crate::config::normalize_named_tunnel_url("https://notch.example.com/"),
            Ok("https://notch.example.com".to_string())
        );
        assert_eq!(
            crate::config::normalize_named_tunnel_url("   "),
            Ok(String::new())
        );
        assert!(crate::config::normalize_named_tunnel_url("notch.example.com").is_err());
        assert!(crate::config::normalize_named_tunnel_url("http://insecure.local").is_err());

        assert_eq!(
            discovery::resolve_tunnel_launch_mode("https://notch.example.com", Some("tok123"), 47821),
            discovery::TunnelLaunchMode::Named {
                url: "https://notch.example.com".to_string(),
                token: "tok123".to_string(),
            }
        );
        assert_eq!(
            discovery::resolve_tunnel_launch_mode("https://notch.example.com", None, 47821),
            discovery::TunnelLaunchMode::Quick {
                target_url: "http://127.0.0.1:47821".to_string(),
            }
        );
        assert_eq!(
            discovery::resolve_tunnel_launch_mode("", Some("tok123"), 47821),
            discovery::TunnelLaunchMode::Quick {
                target_url: "http://127.0.0.1:47821".to_string(),
            }
        );

        let val = serde_json::json!({"listen_port": 47821});
        let parsed: PhoneDropConfig = serde_json::from_value(val).unwrap();
        assert_eq!(parsed.cloudflare_named_tunnel_url, "");
    }

    #[test]
    fn wave5_shutdown_timer_rejects_out_of_range_minutes() {
        assert!(routes_remote::schedule_shutdown_timer(0).is_err());
        assert!(routes_remote::schedule_shutdown_timer(481).is_err());
    }

    #[test]
    fn wave6b_screen_health_reports_h264_supported() {
        let recv_dir = std::env::temp_dir().join(format!("nens_test_h264_health_{}", std::process::id()));
        let _ = fs::create_dir_all(&recv_dir);
        let test_port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let tok = "wave6b_health_token_64chars_0123456789abcdef0123456789abcdef0123";
        let cfg = PhoneDropConfig {
            listen_port: test_port,
            pair_token: tok.to_string(),
            receive_dir: recv_dir.to_string_lossy().to_string(),
            ..Default::default()
        };
        let drop_mb = Arc::new(Mutex::new(Vec::new()));
        let pair_mb = Arc::new(Mutex::new(None));
        let prog = Arc::new(Mutex::new(PhoneTransferProgress::default()));
        let cont_mb = Arc::new(Mutex::new(Vec::new()));
        let rem_st = Arc::new(Mutex::new(RemotePcStatusSnapshot::default()));
        let mut daemon = PhoneDropDaemon::start(HWND::default(), &cfg, drop_mb, pair_mb, prog, cont_mb, rem_st)
            .expect("daemon start");

        let mut s = TcpStream::connect(format!("127.0.0.1:{test_port}")).expect("connect");
        let req = format!(
            "GET /remote/screen/health HTTP/1.1\r\nHost: 127.0.0.1:{test_port}\r\nAuthorization: Bearer {tok}\r\nConnection: close\r\n\r\n"
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        s.read_to_string(&mut raw).unwrap();
        assert!(raw.contains("200 OK"), "unexpected response: {raw}");
        let body = raw.split("\r\n\r\n").nth(1).unwrap_or("");
        let v: serde_json::Value = serde_json::from_str(body).expect("valid json");
        assert_eq!(v.get("h264_supported").and_then(|x| x.as_bool()), Some(true));

        daemon.stop_now();
        let _ = fs::remove_dir_all(&recv_dir);
    }
}
