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

use super::*;

pub struct PhoneDropDaemon {
    stop: Arc<AtomicBool>,
    tunnel_enabled: Arc<AtomicBool>,
    listen_port: u16,
    runtime: Arc<Mutex<PhoneDaemonRuntime>>,
    tcp_handle: Option<std::thread::JoinHandle<()>>,
    udp_handle: Option<std::thread::JoinHandle<()>>,
    tunnel_handle: Option<std::thread::JoinHandle<()>>,
    tunnel_child: Arc<Mutex<Option<Child>>>,
}

impl PhoneDropDaemon {
    pub fn start(
        hwnd: HWND,
        cfg: &PhoneDropConfig,
        drop_mailbox: PhoneDropMailbox,
        pair_mailbox: PhonePairMailbox,
        progress: PhoneProgressState,
        continuity_mailbox: PhoneContinuityMailbox,
        remote_status: SharedRemotePcStatus,
    ) -> Result<Self, String> {
        let port = cfg.listen_port.max(1024);
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port))
            .map_err(|e| format!("Failed binding Phone Drop TCP on 0.0.0.0:{port}: {e}"))?;
        let bound_port = listener
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(port);

        let runtime = Arc::new(Mutex::new(PhoneDaemonRuntime {
            pair_token: cfg.pair_token.clone(),
            receive_dir: cfg.effective_receive_dir(),
            paired_device: cfg.paired_device.clone(),
            listen_port: bound_port,
            strict_lan_encryption: cfg.strict_lan_encryption,
            named_tunnel_url: cfg.cloudflare_named_tunnel_url.trim().to_string(),
        }));

        let stop = Arc::new(AtomicBool::new(false));
        let hwnd_raw = hwnd.0 as usize;

        let tcp_stop = Arc::clone(&stop);
        let tcp_rt = Arc::clone(&runtime);
        let tcp_drops = Arc::clone(&drop_mailbox);
        let tcp_pairs = Arc::clone(&pair_mailbox);
        let tcp_prog = Arc::clone(&progress);
        let tcp_cont = Arc::clone(&continuity_mailbox);
        let tcp_rem = Arc::clone(&remote_status);
        let active_conns = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        const MAX_CONCURRENT_TCP_CONNECTIONS: usize = 24;
        let tcp_handle = std::thread::Builder::new()
            .name("MyNotchPhoneDaemonTCP".into())
            .spawn(move || {
                // Blocking accept uses 0.00% CPU while idle; shutdown nudges localhost:port.
                for incoming in listener.incoming() {
                    if tcp_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(mut stream) = incoming {
                        if tcp_stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let cur = active_conns.load(Ordering::Relaxed);
                        if cur >= MAX_CONCURRENT_TCP_CONNECTIONS {
                            use std::io::Write;
                            let _ = stream.write_all(
                                b"HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: 31\r\nConnection: close\r\n\r\n{\"ok\":false,\"error\":\"too_busy\"}",
                            );
                            continue;
                        }
                        active_conns.fetch_add(1, Ordering::Relaxed);
                        let conn_counter = Arc::clone(&active_conns);
                        let rt = Arc::clone(&tcp_rt);
                        let dm = Arc::clone(&tcp_drops);
                        let pm = Arc::clone(&tcp_pairs);
                        let pg = Arc::clone(&tcp_prog);
                        let cm = Arc::clone(&tcp_cont);
                        let rs = Arc::clone(&tcp_rem);
                        let worker_stop = Arc::clone(&tcp_stop);
                        if std::thread::Builder::new()
                            .name("MyNotchPhoneWorker".into())
                            .spawn(move || {
                                struct ConnPermit(Arc<std::sync::atomic::AtomicUsize>);
                                impl Drop for ConnPermit {
                                    fn drop(&mut self) {
                                        self.0.fetch_sub(1, Ordering::Relaxed);
                                    }
                                }
                                let _permit = ConnPermit(conn_counter);
                                handle_daemon_tcp_client(stream, hwnd_raw, rt, dm, pm, pg, cm, rs, worker_stop);
                            })
                            .is_err()
                        {
                            active_conns.fetch_sub(1, Ordering::Relaxed);
                        }
                    }
                }
            })
            .ok();

        let udp_stop = Arc::clone(&stop);
        let udp_rt = Arc::clone(&runtime);
        let udp_handle = std::thread::Builder::new()
            .name("MyNotchPhoneBeaconUDP".into())
            .spawn(move || {
                run_udp_discovery_beacon(bound_port, udp_stop, udp_rt);
            })
            .ok();

        let tunnel_enabled = Arc::new(AtomicBool::new(cfg.cloudflare_tunnel_enabled));
        let tunnel_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let tunnel_handle = if cfg!(not(test)) {
            let t_stop = Arc::clone(&stop);
            let t_enabled = Arc::clone(&tunnel_enabled);
            let t_child = Arc::clone(&tunnel_child);
            let t_rt = Arc::clone(&runtime);
            std::thread::Builder::new()
                .name("MyNotchCloudflared".into())
                .spawn(move || {
                    run_cloudflare_tunnel_supervisor(bound_port, t_stop, t_enabled, t_child, t_rt);
                })
                .ok()
        } else {
            None
        };

        cleanup_stale_chunk_dirs(&cfg.effective_receive_dir());
        let fw_ok = has_inbound_firewall_rule(bound_port);
        logger::event(&format!(
            "[phone-drop] persistent daemon listening on 0.0.0.0:{bound_port} (lan={:?}, tailscale={:?}, firewall_tcp_{bound_port}={fw_ok}, dir={})",
            detect_lan_ip(),
            detect_tailscale_ip(),
            cfg.effective_receive_dir().display()
        ));

        Ok(Self {
            stop,
            tunnel_enabled,
            listen_port: bound_port,
            runtime,
            tcp_handle,
            udp_handle,
            tunnel_handle,
            tunnel_child,
        })
    }

    pub fn listen_port(&self) -> u16 {
        self.listen_port
    }

    pub fn sync_config(&self, cfg: &PhoneDropConfig) {
        let mut token_changed = false;
        let mut tunnel_mode_changed = false;
        let next_named_url = cfg.cloudflare_named_tunnel_url.trim().to_string();
        if let Ok(mut g) = self.runtime.lock() {
            if g.pair_token != cfg.pair_token {
                token_changed = true;
            }
            if g.named_tunnel_url != next_named_url {
                tunnel_mode_changed = true;
            }
            g.pair_token = cfg.pair_token.clone();
            g.receive_dir = cfg.effective_receive_dir();
            g.paired_device = cfg.paired_device.clone();
            g.strict_lan_encryption = cfg.strict_lan_encryption;
            g.named_tunnel_url = next_named_url;
        }
        if token_changed {
            clear_replay_cache();
        }
        let prev = self.tunnel_enabled.swap(cfg.cloudflare_tunnel_enabled, Ordering::SeqCst);
        if prev && !cfg.cloudflare_tunnel_enabled {
            set_cloudflare_tunnel_url("");
            if let Ok(mut g) = self.tunnel_child.lock() {
                if let Some(mut ch) = g.take() {
                    let _ = ch.kill();
                    let _ = ch.wait();
                }
            }
        } else if cfg.cloudflare_tunnel_enabled && (!prev || tunnel_mode_changed) {
            request_cloudflare_tunnel_restart();
        }
    }

    pub fn stop_now(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        set_cloudflare_tunnel_url("");
        if let Ok(mut g) = self.tunnel_child.lock() {
            if let Some(mut ch) = g.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], self.listen_port)),
            Duration::from_millis(120),
        );
        if let Some(h) = self.tcp_handle.take() {
            let _ = h.join();
        }
        if let Some(h) = self.udp_handle.take() {
            let _ = h.join();
        }
        if let Some(h) = self.tunnel_handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PhoneDropDaemon {
    fn drop(&mut self) {
        self.stop_now();
    }
}


#[derive(Debug, Default, Deserialize)]
pub(super) struct PhoneHelloBody {
    #[serde(default)]
    pub(super) token: String,
    #[serde(default)]
    pub(super) phone_name: String,
    #[serde(default)]
    pub(super) lan_ip: String,
    #[serde(default)]
    pub(super) tailscale_ip: String,
    #[serde(default)]
    pub(super) port: Option<u16>,
    #[serde(default)]
    pub(super) battery_pct: Option<u8>,
    #[serde(default)]
    pub(super) charging: Option<bool>,
    #[serde(default)]
    pub(super) plugged_usb: Option<bool>,
}

pub(super) fn push_continuity_event(
    mailbox: &PhoneContinuityMailbox,
    hwnd_raw: usize,
    ev: ContinuityEvent,
) {
    if let Ok(mut g) = mailbox.lock() {
        g.push(ev);
    }
    post_window_msg(hwnd_raw, WM_APP_PHONE_CONTINUITY);
}

pub(super) fn read_request_body_capped(stream: &mut TcpStream, content_len: u64, max_bytes: usize) -> Result<Vec<u8>, String> {
    if content_len as usize > max_bytes {
        return Err(format!("payload too large ({content_len} > {max_bytes})"));
    }
    let mut buf = vec![0u8; content_len as usize];
    if !buf.is_empty() {
        stream.read_exact(&mut buf).map_err(|e| format!("incomplete body: {e}"))?;
    }
    Ok(buf)
}

pub(super) fn read_http_chunked_body_capped(stream: &mut TcpStream, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut reader = HttpChunkedReader::new(stream);
    let mut out = Vec::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("incomplete chunked body: {e}"))?;
        if n == 0 {
            break;
        }
        if out.len() + n > max_bytes {
            return Err(format!("chunked payload too large (>{max_bytes})"));
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

#[derive(Clone)]
pub(super) struct ResponseEncCtx {
    pub key: [u8; 32],
    pub version: EncProtocolVersion,
    pub method: String,
    pub path_only: String,
}

fn is_strict_encryption_exempt(method: &str, path_only: &str) -> bool {
    method == "POST" && path_only == "/pair"
}

pub(super) fn read_request_body_maybe_enc(
    stream: &mut TcpStream,
    content_len: u64,
    max_bytes: usize,
    req_enc: Option<&ParsedEncHeaders>,
    req_aad: Option<&[u8]>,
    enc_key: &[u8; 32],
) -> Result<Vec<u8>, String> {
    read_request_body_maybe_enc_ex(stream, content_len, false, max_bytes, req_enc, req_aad, enc_key)
}

pub(super) fn read_request_body_maybe_enc_ex(
    stream: &mut TcpStream,
    content_len: u64,
    is_chunked: bool,
    max_bytes: usize,
    req_enc: Option<&ParsedEncHeaders>,
    req_aad: Option<&[u8]>,
    enc_key: &[u8; 32],
) -> Result<Vec<u8>, String> {
    let raw = if is_chunked {
        read_http_chunked_body_capped(stream, max_bytes)?
    } else {
        read_request_body_capped(stream, content_len, max_bytes)?
    };
    if let Some(enc) = req_enc {
        if raw.is_empty() {
            Ok(raw)
        } else {
            aes256_gcm_decrypt_with_aad(enc_key, &enc.nonce, &raw, req_aad)
        }
    } else {
        Ok(raw)
    }
}

pub(super) fn query_param(query: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix(&prefix))
        .map(percent_decode)
        .filter(|v| !v.is_empty())
}


pub(super) fn handle_daemon_tcp_client(
    mut stream: TcpStream,
    hwnd_raw: usize,
    runtime: Arc<Mutex<PhoneDaemonRuntime>>,
    drop_mailbox: PhoneDropMailbox,
    pair_mailbox: PhonePairMailbox,
    progress: PhoneProgressState,
    continuity_mailbox: PhoneContinuityMailbox,
    remote_status: SharedRemotePcStatus,
    stop: Arc<AtomicBool>,
) {
    let peer_addr = stream.peer_addr().ok();
    let peer_ip = peer_addr.map(|a| a.ip()).unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    loop {
        let mut hdr_buf = Vec::with_capacity(2048);
        let mut byte = [0u8; 1];
        let mut found_end = false;
        while hdr_buf.len() < 32_768 {
            match stream.read(&mut byte) {
                Ok(0) => break,
                Ok(_) => {
                    hdr_buf.push(byte[0]);
                    if hdr_buf.ends_with(b"\r\n\r\n") {
                        found_end = true;
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        if !found_end {
            return;
        }

        let hdr_str = String::from_utf8_lossy(&hdr_buf);
        let mut lines = hdr_str.lines();
        let req_line = lines.next().unwrap_or("");
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let target = parts.next().unwrap_or("");
        let (path_only, query) = target.split_once('?').unwrap_or((target, ""));

        let mut content_len: u64 = 0;
        let mut content_type = String::new();
        let mut auth_bearer = String::new();
        let mut hdr_file_name = String::new();
        let mut hdr_file_size: Option<u64> = None;
        let mut hdr_phone_name = String::new();
        let mut hdr_battery_pct: Option<u8> = None;
        let mut hdr_charging: Option<bool> = None;
        let mut hdr_continuity_target = String::new();
        let mut hdr_clip_type = String::new();
        let mut hdr_upload_id = String::new();
        let mut hdr_chunk_index: Option<usize> = None;
        let mut hdr_total_chunks: Option<usize> = None;
        let mut hdr_chunk_sha256 = String::new();
        let mut expect_100 = false;
        let mut is_chunked = false;
        let mut keep_alive = false;

        for l in lines {
            if let Some((k, v)) = l.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                match key.as_str() {
                    "content-length" => content_len = val.parse::<u64>().unwrap_or(0),
                    "content-type" => content_type = val.to_ascii_lowercase(),
                    "authorization" => {
                        if let Some(tok) = val.strip_prefix("Bearer ").or_else(|| val.strip_prefix("bearer ")) {
                            auth_bearer = tok.trim().to_string();
                        }
                    }
                    "x-file-name" => hdr_file_name = percent_decode(val),
                    "x-file-size" => hdr_file_size = val.parse::<u64>().ok(),
                    "x-phone-name" => hdr_phone_name = percent_decode(val),
                    "x-battery-pct" => hdr_battery_pct = val.parse::<u8>().ok().filter(|&b| b <= 100),
                    "x-battery-charging" => {
                        hdr_charging = Some(val == "1" || val.eq_ignore_ascii_case("true"));
                    }
                    "x-continuity-target" => hdr_continuity_target = val.to_ascii_lowercase(),
                    "x-clipboard-type" => hdr_clip_type = val.to_ascii_lowercase(),
                    "x-upload-id" => hdr_upload_id = val.to_string(),
                    "x-chunk-index" => hdr_chunk_index = val.parse::<usize>().ok(),
                    "x-total-chunks" => hdr_total_chunks = val.parse::<usize>().ok(),
                    "x-chunk-sha256" => hdr_chunk_sha256 = val.to_string(),
                    "expect" => expect_100 = val.eq_ignore_ascii_case("100-continue"),
                    "transfer-encoding" => {
                        is_chunked = val.to_ascii_lowercase().contains("chunked");
                    }
                    "connection" => {
                        keep_alive = val.eq_ignore_ascii_case("keep-alive");
                    }
                    _ => {}
                }
            }
        }

        let rt_snap = match runtime.lock() {
            Ok(g) => g.clone(),
            Err(_) => return,
        };
        let req_stream_enc = header_requests_chunked_stream_enc(&hdr_str);
        if req_stream_enc {
            set_peer_stream_enc_supported(true);
        }
        let req_enc = parse_enc_headers_v2_from_block(&hdr_str);
        if req_enc.is_none() && header_declares_enc_v2(&hdr_str) {
            let _ = write_json_response(
                &mut stream,
                400,
                r#"{"ok":false,"error":"invalid_enc_v2_headers"}"#,
            );
            return;
        }
        let mut req_aad: Option<Vec<u8>> = None;
        if let Some(ref parsed) = req_enc {
            if parsed.version == EncProtocolVersion::V2 {
                let ts_secs = parsed.ts_secs.unwrap_or(0);
                if let Err(reason) = validate_and_record_v2_replay(
                    &parsed.nonce,
                    ts_secs,
                    current_unix_secs(),
                ) {
                    let (status, msg) = if reason == "nonce_replayed" {
                        (409, r#"{"ok":false,"error":"nonce_replayed"}"#)
                    } else {
                        (403, r#"{"ok":false,"error":"timestamp_out_of_window"}"#)
                    };
                    let _ = write_json_response(&mut stream, status, msg);
                    return;
                }
                req_aad = Some(build_aes_gcm_v2_aad(method, path_only, ts_secs));
                set_peer_aes_gcm_v2_supported(true);
            } else {
                set_peer_aes_gcm_supported(true);
            }
        } else if let Some(ts_secs) = parse_header_timestamp(&hdr_str) {
            if (current_unix_secs() - ts_secs).abs() > REPLAY_WINDOW_SECS {
                let _ = write_json_response(
                    &mut stream,
                    403,
                    r#"{"ok":false,"error":"timestamp_out_of_window"}"#,
                );
                return;
            }
        }
        let enc_key = derive_aes256_key_from_token(&rt_snap.pair_token);
        let resp_enc_ctx = req_enc.as_ref().map(|parsed| ResponseEncCtx {
            key: enc_key,
            version: parsed.version,
            method: method.to_ascii_uppercase(),
            path_only: path_only.to_string(),
        });
        let resp_enc: Option<&ResponseEncCtx> = resp_enc_ctx.as_ref();

        let is_streaming_route = (method == "POST"
            && (path_only == "/upload" || path_only == "/upload/chunk"))
            || (method == "GET"
                && (path_only == "/remote/file"
                    || path_only == "/pc-files/download"
                    || path_only == "/remote/screen"
                    || path_only == "/remote/screen/h264"
                    || path_only == "/api/screen/stream"
                    || path_only == "/remote/audio/stream"));
        let has_req_encryption = req_enc.is_some() || (is_streaming_route && req_stream_enc);
        if rt_snap.strict_lan_encryption
            && !has_req_encryption
            && !is_strict_encryption_exempt(method, path_only)
        {
            let _ = write_json_response(
                &mut stream,
                426,
                r#"{"ok":false,"error":"encryption_required","required":"aes256gcm"}"#,
            );
            return;
        }
        let stream_enc_key = if req_stream_enc || rt_snap.strict_lan_encryption {
            Some(enc_key)
        } else {
            None
        };

        if method == "POST" && path_only == "/remote/input" {
            if !constant_time_eq(&auth_bearer, &rt_snap.pair_token) {
                let _ = write_json_response(&mut stream, 401, r#"{"ok":false,"error":"unauthorized"}"#);
                return;
            }
            let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 16 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
                let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid input"}"#);
                return;
            };
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) {
                dispatch_remote_trackpad_input(&v);
            }
            if keep_alive {
                if write_json_keepalive_enc(&mut stream, 200, r#"{"ok":true}"#, resp_enc).is_err() {
                    return;
                }
                continue;
            } else {
                let _ = write_json_response_enc(&mut stream, 200, r#"{"ok":true}"#, resp_enc);
                return;
            }
        }

    if method == "POST" && (path_only == "/pair" || path_only == "/ping") {
        let Ok(body_bytes) = read_request_body_maybe_enc(&mut stream, content_len, 64 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"incomplete body"}"#);
            return;
        };
        let body: PhoneHelloBody = if body_bytes.is_empty() {
            PhoneHelloBody::default()
        } else {
            serde_json::from_slice(&body_bytes).unwrap_or_default()
        };
        let candidate_tok = if !auth_bearer.is_empty() {
            auth_bearer.as_str()
        } else {
            body.token.as_str()
        };
        if !constant_time_eq(candidate_tok, &rt_snap.pair_token) {
            logger::warn(&format!("[phone-drop] rejected unauthenticated {path_only} from {peer_ip}"));
            let _ = write_json_response(&mut stream, 401, r#"{"ok":false,"error":"unauthorized"}"#);
            return;
        }

        let prev = rt_snap.paired_device.clone();
        let phone_name = if !body.phone_name.trim().is_empty() {
            body.phone_name.trim().to_string()
        } else {
            prev.as_ref().map(|d| d.phone_name.clone()).unwrap_or_else(|| "Android Phone".into())
        };
        let mut phone_lan_ip = if !body.lan_ip.trim().is_empty() {
            body.lan_ip.trim().to_string()
        } else {
            prev.as_ref().map(|d| d.phone_lan_ip.clone()).unwrap_or_default()
        };
        let mut phone_ts_ip = if !body.tailscale_ip.trim().is_empty() {
            body.tailscale_ip.trim().to_string()
        } else {
            prev.as_ref().map(|d| d.phone_tailscale_ip.clone()).unwrap_or_default()
        };
        if let IpAddr::V4(v4) = peer_ip {
            if is_tailscale_ipv4(v4) {
                phone_ts_ip = v4.to_string();
            } else if is_usable_lan_ipv4(v4) && phone_lan_ip.is_empty() {
                phone_lan_ip = v4.to_string();
            }
        }
        let phone_port = body
            .port
            .filter(|&p| p >= 1024)
            .or_else(|| prev.as_ref().map(|d| d.phone_port))
            .unwrap_or(rt_snap.listen_port);
        let now_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let dev = PairedPhoneDevice {
            phone_name: phone_name.clone(),
            phone_lan_ip,
            phone_tailscale_ip: phone_ts_ip.clone(),
            phone_port,
            paired_at_epoch: prev.map(|p| p.paired_at_epoch).filter(|&t| t > 0).unwrap_or(now_epoch),
        };
        if let Ok(mut g) = runtime.lock() {
            g.paired_device = Some(dev.clone());
        }
        let via_route = classify_peer_route(peer_ip, &phone_ts_ip);
        if let Ok(mut pm) = pair_mailbox.lock() {
            *pm = Some(PhonePairUpdate {
                device: dev,
                battery_pct: body.battery_pct,
                charging: body.charging,
                plugged_usb: body.plugged_usb,
                via_route,
                is_new_pair: path_only == "/pair",
            });
        }
        post_window_msg(hwnd_raw, WM_APP_PHONE_PAIR_UPDATE);
        logger::event(&format!(
            "[phone-drop] {path_only} ok from '{}' ({peer_ip}, route={:?}, bat={:?}, chg={:?})",
            phone_name, via_route, body.battery_pct, body.charging
        ));
        let resp = serde_json::json!({
            "ok": true,
            "pc_name": detect_pc_name(),
            "pc_mac": detect_lan_mac().unwrap_or_default(),
            "lan_ip": detect_lan_ip().unwrap_or_default(),
            "tailscale_ip": detect_tailscale_ip().unwrap_or_default(),
            "port": rt_snap.listen_port,
            "tunnel_url": current_cloudflare_tunnel_url(),
            "enc_supported": true,
            "enc_v2_supported": true,
            "stream_enc_supported": true,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }


    if !constant_time_eq(&auth_bearer, &rt_snap.pair_token) {
        logger::warn(&format!("[phone-drop] rejected unauthorized request {method} {path_only} from {peer_ip}"));
        let _ = write_json_response(&mut stream, 401, r#"{"ok":false,"error":"unauthorized"}"#);
        return;
    }


    if method == "GET" && path_only == "/ping" {
        let resp = serde_json::json!({
            "ok": true,
            "pc_name": detect_pc_name(),
            "pc_mac": detect_lan_mac().unwrap_or_default(),
            "lan_ip": detect_lan_ip().unwrap_or_default(),
            "tailscale_ip": detect_tailscale_ip().unwrap_or_default(),
            "port": rt_snap.listen_port,
            "tunnel_url": current_cloudflare_tunnel_url(),
            "enc_supported": true,
            "enc_v2_supported": true,
            "stream_enc_supported": true,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }


    if method == "POST" && path_only == "/upload" {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
        if expect_100 {
            let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
            let _ = stream.flush();
        }
        let q_name = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("name="))
            .map(percent_decode)
            .unwrap_or_default();
        let raw_name = if !q_name.trim().is_empty() {
            q_name
        } else if !hdr_file_name.trim().is_empty() {
            hdr_file_name
        } else {
            "phone_upload.bin".into()
        };
        let clean_name = sanitize_upload_name(&raw_name);
        let phone_name = if !hdr_phone_name.trim().is_empty() {
            hdr_phone_name
        } else {
            rt_snap
                .paired_device
                .as_ref()
                .map(|d| d.phone_name.clone())
                .unwrap_or_else(|| "Phone".into())
        };
        let ts_ip = rt_snap
            .paired_device
            .as_ref()
            .map(|d| d.phone_tailscale_ip.as_str())
            .unwrap_or("");
        let via_route = match classify_peer_route(peer_ip, ts_ip) {
            PhoneConnectionRoute::Tailscale => "Tailscale",
            _ => "Local Wi-Fi",
        };
        if let Some(bat) = hdr_battery_pct {
            if let Some(dev) = rt_snap.paired_device.clone() {
                if let Ok(mut pm) = pair_mailbox.lock() {
                    *pm = Some(PhonePairUpdate {
                        device: dev,
                        battery_pct: Some(bat),
                        charging: hdr_charging,
                        plugged_usb: None,
                        via_route: classify_peer_route(peer_ip, ts_ip),
                        is_new_pair: false,
                    });
                }
                post_window_msg(hwnd_raw, WM_APP_PHONE_PAIR_UPDATE);
            }
        }
        let continuity_target = query_param(query, "continuity_target")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_else(|| hdr_continuity_target.clone());

        let _ = fs::create_dir_all(&rt_snap.receive_dir);
        let dst_path = unique_receive_path(&rt_snap.receive_dir, &clean_name);
        let saved_name = dst_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&clean_name)
            .to_string();

        update_progress(
            &progress,
            hwnd_raw,
            PhoneTransferProgress {
                active: true,
                finished: false,
                success: false,
                sending: false,
                file_name: saved_name.clone(),
                phone_name: phone_name.clone(),
                file_idx: 0,
                total_files: 1,
                bytes_done: 0,
                total_bytes: hdr_file_size.unwrap_or(content_len),
                via_route: via_route.into(),
                error: None,
                updated_tick_ms: now_tick_u64(),
            },
        );

        let stream_res = if req_stream_enc {
            if is_chunked {
                let mut dechunked = HttpChunkedReader::new(&mut stream);
                stream_chunked_aes_gcm_body_to_file(&mut dechunked, &dst_path, &enc_key, &progress, hwnd_raw)
            } else {
                stream_chunked_aes_gcm_body_to_file(&mut stream, &dst_path, &enc_key, &progress, hwnd_raw)
            }
        } else if req_enc.is_some() && content_len <= 64 * 1024 * 1024 {
            match read_request_body_maybe_enc_ex(
                &mut stream,
                content_len,
                is_chunked,
                64 * 1024 * 1024,
                req_enc.as_ref(),
                req_aad.as_deref(),
                &enc_key,
            ) {
                Ok(plain) => match fs::write(&dst_path, &plain) {
                    Ok(()) => Ok(plain.len() as u64),
                    Err(e) => Err(format!("write encrypted upload failed: {e}")),
                },
                Err(e) => Err(e),
            }
        } else if is_chunked {
            stream_chunked_body_to_file(&mut stream, &dst_path, &progress, hwnd_raw)
        } else {
            stream_fixed_body_to_file(&mut stream, &dst_path, content_len, &progress, hwnd_raw)
        };

        match stream_res {
            Ok(written) => {
                update_progress(
                    &progress,
                    hwnd_raw,
                    PhoneTransferProgress {
                        active: false,
                        finished: true,
                        success: true,
                        sending: false,
                        file_name: saved_name.clone(),
                        phone_name: phone_name.clone(),
                        file_idx: 0,
                        total_files: 1,
                        bytes_done: written,
                        total_bytes: written,
                        via_route: via_route.into(),
                        error: None,
                        updated_tick_ms: now_tick_u64(),
                    },
                );
                if continuity_target == "transform" {
                    push_continuity_event(
                        &continuity_mailbox,
                        hwnd_raw,
                        ContinuityEvent::TransformFiles {
                            paths: vec![dst_path.clone()],
                            phone_name: phone_name.clone(),
                            via_route: via_route.into(),
                        },
                    );
                } else if continuity_target == "ai" || continuity_target == "shelf" {
                    push_continuity_event(
                        &continuity_mailbox,
                        hwnd_raw,
                        ContinuityEvent::ContinuityPhoto {
                            path: dst_path.clone(),
                            file_name: saved_name.clone(),
                            phone_name: phone_name.clone(),
                            via_route: via_route.into(),
                            target_ai: continuity_target == "ai",
                        },
                    );
                } else {
                    if let Ok(mut g) = drop_mailbox.lock() {
                        g.push(ReceivedPhoneFile {
                            path: dst_path.clone(),
                            file_name: saved_name.clone(),
                            phone_name: phone_name.clone(),
                            size_bytes: written,
                            via_route: via_route.into(),
                        });
                    }
                    post_window_msg(hwnd_raw, WM_APP_PHONE_DROP_FILE);
                }
                logger::event(&format!(
                    "[phone-drop] received '{}' ({} bytes via {via_route}) from '{}' -> {}",
                    saved_name,
                    written,
                    phone_name,
                    dst_path.display()
                ));
                let body = serde_json::json!({
                    "ok": true,
                    "saved_as": saved_name,
                    "bytes": written,
                    "via": via_route,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &body, resp_enc);
            }
            Err(e) => {
                let _ = fs::remove_file(&dst_path);
                update_progress(
                    &progress,
                    hwnd_raw,
                    PhoneTransferProgress {
                        active: false,
                        finished: true,
                        success: false,
                        sending: false,
                        file_name: saved_name,
                        phone_name,
                        file_idx: 0,
                        total_files: 1,
                        bytes_done: 0,
                        total_bytes: content_len,
                        via_route: via_route.into(),
                        error: Some(e.clone()),
                        updated_tick_ms: now_tick_u64(),
                    },
                );
                logger::error(&format!("[phone-drop] upload failed: {e}"));
                let _ = write_json_response(&mut stream, 500, r#"{"ok":false,"error":"write failed"}"#);
            }
        }
        return;
    }

    if method == "POST" && path_only == "/upload/chunk" {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
        let upload_id = query_param(query, "upload_id")
            .unwrap_or_else(|| hdr_upload_id.trim().to_string());
        let chunk_index = query_param(query, "chunk_index")
            .and_then(|s| s.parse::<usize>().ok())
            .or(hdr_chunk_index);
        let total_chunks = query_param(query, "total_chunks")
            .and_then(|s| s.parse::<usize>().ok())
            .or(hdr_total_chunks);
        let filename_raw = query_param(query, "filename")
            .or_else(|| query_param(query, "name"))
            .unwrap_or_else(|| {
                if !hdr_file_name.trim().is_empty() {
                    hdr_file_name.clone()
                } else {
                    "phone_upload.bin".to_string()
                }
            });
        let clean_name = sanitize_upload_name(&filename_raw);
        let expected_sha = query_param(query, "sha256")
            .unwrap_or_else(|| hdr_chunk_sha256.trim().to_string());
        let total_file_bytes = query_param(query, "total_size")
            .and_then(|s| s.parse::<u64>().ok())
            .or(hdr_file_size)
            .unwrap_or(0);

        let (Some(c_idx), Some(c_tot)) = (chunk_index, total_chunks) else {
            let _ = write_json_response_enc(
                &mut stream,
                400,
                r#"{"ok":false,"error":"missing chunk_index or total_chunks"}"#,
                resp_enc,
            );
            return;
        };
        if sanitize_upload_id(&upload_id).is_err() || c_tot == 0 || c_idx >= c_tot {
            let _ = write_json_response_enc(
                &mut stream,
                400,
                r#"{"ok":false,"error":"invalid upload_id or chunk bounds"}"#,
                resp_enc,
            );
            return;
        }
        if expect_100 {
            let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
            let _ = stream.flush();
        }

        const MAX_CHUNK_BODY: usize = 8 * 1024 * 1024 + 65_536;
        let chunk_plain_res: Result<Vec<u8>, String> = if req_stream_enc {
            let mut plain = Vec::new();
            let mut http_chunked;
            let reader: &mut dyn Read = if is_chunked {
                http_chunked = HttpChunkedReader::new(&mut stream);
                &mut http_chunked
            } else {
                &mut stream
            };
            let mut read_err: Option<String> = None;
            loop {
                match read_chunked_aes_gcm_frame(reader, &enc_key) {
                    Ok(Some(p)) => {
                        if plain.len() + p.len() > MAX_CHUNK_BODY {
                            read_err = Some("chunk payload too large".into());
                            break;
                        }
                        plain.extend_from_slice(&p);
                    }
                    Ok(None) => break,
                    Err(e) => {
                        read_err = Some(e);
                        break;
                    }
                }
            }
            match read_err {
                Some(e) => Err(e),
                None => Ok(plain),
            }
        } else {
            read_request_body_maybe_enc_ex(
                &mut stream,
                content_len,
                is_chunked,
                MAX_CHUNK_BODY,
                req_enc.as_ref(),
                req_aad.as_deref(),
                &enc_key,
            )
        };

        let plain_bytes = match chunk_plain_res {
            Ok(b) => b,
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response_enc(&mut stream, 400, &err, resp_enc);
                return;
            }
        };

        match store_upload_chunk(
            &rt_snap.receive_dir,
            &upload_id,
            c_idx,
            c_tot,
            Some(&expected_sha),
            &plain_bytes,
        ) {
            Ok(actual_sha) => {
                let ts_ip = rt_snap
                    .paired_device
                    .as_ref()
                    .map(|d| d.phone_tailscale_ip.as_str())
                    .unwrap_or("");
                let via_route = match classify_peer_route(peer_ip, ts_ip) {
                    PhoneConnectionRoute::Tailscale => "Tailscale",
                    _ => "Local Wi-Fi",
                };
                let phone_name = if !hdr_phone_name.trim().is_empty() {
                    hdr_phone_name
                } else {
                    rt_snap
                        .paired_device
                        .as_ref()
                        .map(|d| d.phone_name.clone())
                        .unwrap_or_else(|| "Phone".into())
                };
                let approx_done = ((c_idx + 1) as u64)
                    .saturating_mul(plain_bytes.len().max(1) as u64)
                    .min(total_file_bytes.max(1));
                update_progress(
                    &progress,
                    hwnd_raw,
                    PhoneTransferProgress {
                        active: true,
                        finished: false,
                        success: false,
                        sending: false,
                        file_name: clean_name,
                        phone_name,
                        file_idx: 0,
                        total_files: 1,
                        bytes_done: approx_done,
                        total_bytes: total_file_bytes,
                        via_route: via_route.into(),
                        error: None,
                        updated_tick_ms: now_tick_u64(),
                    },
                );
                let resp = serde_json::json!({
                    "ok": true,
                    "upload_id": upload_id,
                    "chunk_index": c_idx,
                    "received_bytes": plain_bytes.len(),
                    "sha256": actual_sha,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response_enc(&mut stream, 400, &err, resp_enc);
            }
        }
        return;
    }

    if method == "POST" && path_only == "/upload/complete" {
        let Ok(body) = read_request_body_maybe_enc_ex(
            &mut stream,
            content_len,
            is_chunked,
            64 * 1024,
            req_enc.as_ref(),
            req_aad.as_deref(),
            &enc_key,
        ) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid complete payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let upload_id = v.get("upload_id").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let total_chunks = v.get("total_chunks").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
        let filename_raw = v.get("filename").and_then(|x| x.as_str()).unwrap_or("phone_upload.bin");
        let clean_name = sanitize_upload_name(filename_raw);
        let expected_sha = v.get("sha256").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let phone_name = v
            .get("phone_name")
            .and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .or_else(|| rt_snap.paired_device.as_ref().map(|d| d.phone_name.clone()))
            .unwrap_or_else(|| "Phone".into());
        let continuity_target = v
            .get("continuity_target")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let ts_ip = rt_snap
            .paired_device
            .as_ref()
            .map(|d| d.phone_tailscale_ip.as_str())
            .unwrap_or("");
        let via_route = match classify_peer_route(peer_ip, ts_ip) {
            PhoneConnectionRoute::Tailscale => "Tailscale",
            _ => "Local Wi-Fi",
        };

        match assemble_upload_chunks(
            &rt_snap.receive_dir,
            &upload_id,
            total_chunks,
            &clean_name,
            Some(&expected_sha),
        ) {
            Ok((dst_path, written, actual_sha)) => {
                let saved_name = dst_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&clean_name)
                    .to_string();
                update_progress(
                    &progress,
                    hwnd_raw,
                    PhoneTransferProgress {
                        active: false,
                        finished: true,
                        success: true,
                        sending: false,
                        file_name: saved_name.clone(),
                        phone_name: phone_name.clone(),
                        file_idx: 0,
                        total_files: 1,
                        bytes_done: written,
                        total_bytes: written,
                        via_route: via_route.into(),
                        error: None,
                        updated_tick_ms: now_tick_u64(),
                    },
                );
                if continuity_target == "transform" {
                    push_continuity_event(
                        &continuity_mailbox,
                        hwnd_raw,
                        ContinuityEvent::TransformFiles {
                            paths: vec![dst_path.clone()],
                            phone_name: phone_name.clone(),
                            via_route: via_route.into(),
                        },
                    );
                } else if continuity_target == "ai" || continuity_target == "shelf" {
                    push_continuity_event(
                        &continuity_mailbox,
                        hwnd_raw,
                        ContinuityEvent::ContinuityPhoto {
                            path: dst_path.clone(),
                            file_name: saved_name.clone(),
                            phone_name: phone_name.clone(),
                            via_route: via_route.into(),
                            target_ai: continuity_target == "ai",
                        },
                    );
                } else {
                    if let Ok(mut g) = drop_mailbox.lock() {
                        g.push(ReceivedPhoneFile {
                            path: dst_path.clone(),
                            file_name: saved_name.clone(),
                            phone_name: phone_name.clone(),
                            size_bytes: written,
                            via_route: via_route.into(),
                        });
                    }
                    post_window_msg(hwnd_raw, WM_APP_PHONE_DROP_FILE);
                }
                logger::event(&format!(
                    "[phone-drop] assembled chunked upload '{}' ({} bytes, {total_chunks} chunks via {via_route}) from '{}' -> {}",
                    saved_name,
                    written,
                    phone_name,
                    dst_path.display()
                ));
                let resp = serde_json::json!({
                    "ok": true,
                    "saved_as": saved_name,
                    "bytes": written,
                    "via": via_route,
                    "sha256": actual_sha,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(missing) => {
                let err = if missing.as_slice() == [usize::MAX] {
                    r#"{"ok":false,"error":"file_sha256_mismatch"}"#.to_string()
                } else if !missing.is_empty() {
                    serde_json::json!({"ok": false, "error": "missing_chunks", "missing": missing}).to_string()
                } else {
                    r#"{"ok":false,"error":"assemble_failed"}"#.to_string()
                };
                let _ = write_json_response_enc(&mut stream, 400, &err, resp_enc);
            }
        }
        return;
    }


    let default_phone_name = rt_snap
        .paired_device
        .as_ref()
        .map(|d| d.phone_name.clone())
        .unwrap_or_else(|| "Phone".into());
    let ts_ip_route = rt_snap
        .paired_device
        .as_ref()
        .map(|d| d.phone_tailscale_ip.as_str())
        .unwrap_or("");
    let via_route_str = match classify_peer_route(peer_ip, ts_ip_route) {
        PhoneConnectionRoute::Tailscale => "Tailscale",
        _ => "Local Wi-Fi",
    }
    .to_string();

    if method == "POST" && path_only == "/clipboard" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 16 * 1024 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid clipboard body"}"#, resp_enc);
            return;
        };
        let kind_q = query_param(query, "type").unwrap_or_default().to_ascii_lowercase();
        let is_image = kind_q == "image"
            || hdr_clip_type == "image"
            || content_type.starts_with("image/")
            || body.starts_with(b"\x89PNG\r\n\x1a\n")
            || body.starts_with(b"\xFF\xD8\xFF")
            || body.starts_with(b"GIF87a")
            || body.starts_with(b"GIF89a");
        let phone_name = if !hdr_phone_name.trim().is_empty() {
            hdr_phone_name
        } else {
            default_phone_name
        };
        if is_image {
            let file_name = query_param(query, "name")
                .or_else(|| (!hdr_file_name.is_empty()).then_some(hdr_file_name))
                .unwrap_or_else(|| "phone_clipboard.png".to_string());
            push_continuity_event(
                &continuity_mailbox,
                hwnd_raw,
                ContinuityEvent::ClipboardImage {
                    file_name: sanitize_upload_name(&file_name),
                    bytes: body,
                    phone_name,
                    via_route: via_route_str,
                },
            );
            let _ = write_json_response_enc(&mut stream, 200, r#"{"ok":true,"kind":"image"}"#, resp_enc);
        } else {
            let (text, pname, pin) = if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) {
                (
                    v.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    v.get("phone_name")
                        .and_then(|x| x.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(&phone_name)
                        .to_string(),
                    v.get("pin").and_then(|x| x.as_bool()).unwrap_or(false),
                )
            } else {
                (String::from_utf8_lossy(&body).into_owned(), phone_name, false)
            };
            if looks_like_binary_clipboard_garbage(&text) {
                logger::warn("[continuity] rejected binary/corrupted PNG payload posted as clipboard text");
                let _ = write_json_response_enc(
                    &mut stream,
                    400,
                    r#"{"ok":false,"error":"binary data rejected as text"}"#,
                    resp_enc,
                );
                return;
            }
            push_continuity_event(
                &continuity_mailbox,
                hwnd_raw,
                ContinuityEvent::ClipboardText {
                    text,
                    phone_name: pname,
                    via_route: via_route_str,
                    pin,
                },
            );
            let _ = write_json_response_enc(&mut stream, 200, r#"{"ok":true,"kind":"text"}"#, resp_enc);
        }
        return;
    }


    if method == "POST" && path_only == "/open-url" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 64 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid url payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let url = v.get("url").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        if !is_safe_http_url(&url) {
            let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid url"}"#);
            return;
        }
        let pname = v
            .get("phone_name")
            .and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&default_phone_name)
            .to_string();
        push_continuity_event(
            &continuity_mailbox,
            hwnd_raw,
            ContinuityEvent::OpenUrl {
                url,
                phone_name: pname,
                via_route: via_route_str,
            },
        );
        let _ = write_json_response_enc(&mut stream, 200, r#"{"ok":true}"#, resp_enc);
        return;
    }


    if method == "POST" && path_only == "/phone-notification" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 2 * 1024 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid notification payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let pname = v
            .get("phone_name")
            .and_then(|x| x.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&default_phone_name)
            .to_string();
        let app_name = v.get("app_name").and_then(|x| x.as_str()).unwrap_or("Phone").trim().to_string();
        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let msg_body = v.get("body").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let is_call = v.get("is_call").and_then(|x| x.as_bool()).unwrap_or(false);
        let can_reply = v.get("can_reply").and_then(|x| x.as_bool()).unwrap_or(false);
        let reply_key = v.get("reply_key").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let sbn_key = v.get("sbn_key").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let group_key = v.get("group_key").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let is_voice_note = v.get("is_voice_note").and_then(|x| x.as_bool()).unwrap_or(false);
        let voice_note_secs = v
            .get("voice_note_secs")
            .and_then(|x| x.as_u64())
            .map(|n| n.min(u16::MAX as u64) as u16);

        let messages: Vec<NotifThreadMsg> = v
            .get("messages")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .take(8)
                    .filter_map(|item| {
                        let text = item.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
                        if text.is_empty() {
                            return None;
                        }
                        Some(NotifThreadMsg {
                            sender: item.get("sender").and_then(|s| s.as_str()).unwrap_or("").trim().to_string(),
                            text: text.to_string(),
                            ts_ms: item.get("ts").and_then(|t| t.as_u64()).unwrap_or(0),
                            is_self: false,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let save_notif_media_b64 = |b64: &str, prefix: &str, ext: &str| -> Option<PathBuf> {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NOTIF_MEDIA_SEQ: AtomicU64 = AtomicU64::new(1);
            let raw = crate::util::base64::decode(b64)?;
            if raw.is_empty() || raw.len() > 1_500_000 {
                return None;
            }
            let dir = crate::logger::log_dir().join("notif_media_cache");
            let _ = fs::create_dir_all(&dir);
            if let Ok(rd) = fs::read_dir(&dir) {
                let mut existing: Vec<(std::time::SystemTime, PathBuf)> = rd
                    .flatten()
                    .filter_map(|e| {
                        let p = e.path();
                        let mod_t = e.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
                        Some((mod_t, p))
                    })
                    .collect();
                if existing.len() >= 28 {
                    existing.sort_by_key(|(t, _)| *t);
                    for (_, old_p) in existing.iter().take(existing.len() - 24) {
                        let _ = fs::remove_file(old_p);
                    }
                }
            }
            let detected_ext = if prefix == "img" {
                if raw.starts_with(b"GIF8") {
                    "gif"
                } else if raw.len() >= 12 && &raw[..4] == b"RIFF" && &raw[8..12] == b"WEBP" {
                    "webp"
                } else if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
                    "png"
                } else {
                    ext
                }
            } else {
                ext
            };
            let seq = NOTIF_MEDIA_SEQ.fetch_add(1, Ordering::Relaxed);
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
            let dst = dir.join(format!("{prefix}_{stamp}_{seq}.{detected_ext}"));
            fs::write(&dst, &raw).ok()?;
            Some(dst)
        };

        let image_path = v
            .get("image_b64")
            .and_then(|x| x.as_str())
            .and_then(|b64| save_notif_media_b64(b64, "img", "jpg"));
        let audio_ext = match v.get("audio_mime").and_then(|x| x.as_str()).unwrap_or("") {
            m if m.contains("mp4") || m.contains("m4a") || m.contains("aac") => "m4a",
            m if m.contains("mpeg") || m.contains("mp3") => "mp3",
            m if m.contains("wav") => "wav",
            _ => "ogg",
        };
        let audio_path = v
            .get("audio_b64")
            .and_then(|x| x.as_str())
            .and_then(|b64| save_notif_media_b64(b64, "voice", audio_ext));

        push_continuity_event(
            &continuity_mailbox,
            hwnd_raw,
            ContinuityEvent::PhoneNotification {
                phone_name: pname,
                app_name,
                title,
                body: msg_body,
                is_call,
                can_reply,
                reply_key,
                sbn_key,
                group_key,
                messages,
                image_path,
                audio_path,
                is_voice_note,
                voice_note_secs,
                via_route: via_route_str,
            },
        );
        let _ = write_json_response_enc(&mut stream, 200, r#"{"ok":true}"#, resp_enc);
        return;
    }


    if method == "GET" && path_only == "/remote/status" {
        let snap = remote_status.lock().map(|g| g.clone()).unwrap_or_default();
        let tunnel_url = current_cloudflare_tunnel_url();
        let bat = crate::widgets::audio_power::query_battery_state();
        let (b_pct, b_chg, b_has) = if bat.has_battery {
            (bat.percent, bat.charging, true)
        } else {
            (snap.battery_pct, snap.battery_charging, snap.has_battery)
        };
        let brightness_pct =
            crate::widgets::hud_monitors::query_display_brightness().or(snap.brightness_pct);
        let resp = serde_json::json!({
            "ok": true,
            "pc_name": if snap.pc_name.is_empty() { detect_pc_name() } else { snap.pc_name },
            "pc_mac": detect_lan_mac().unwrap_or_default(),
            "track_title": snap.track_title,
            "track_artist": snap.track_artist,
            "is_playing": snap.is_playing,
            "has_media": snap.has_media,
            "volume_pct": snap.volume_pct,
            "muted": snap.muted,
            "brightness_pct": brightness_pct,
            "brightness_supported": brightness_pct.is_some(),
            "ambient_rgb": snap.ambient_rgb,
            "sessions": snap.sessions,
            "lan_ip": detect_lan_ip().unwrap_or_default(),
            "tailscale_ip": detect_tailscale_ip().unwrap_or_default(),
            "port": rt_snap.listen_port,
            "tunnel_url": tunnel_url,
            "battery_pct": b_pct,
            "battery_charging": b_chg,
            "has_battery": b_has,
            "focus_dnd": snap.focus_dnd,
            "focus": snap.focus,
            "shutdown_target_epoch_ms": current_shutdown_target_epoch_ms().or(snap.shutdown_target_epoch_ms),
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }


    if method == "GET" && path_only == "/remote/files" {
        let root_name = query_param(query, "root").unwrap_or_else(|| "downloads".into());
        let rel_path = query_param(query, "path").unwrap_or_default();
        match list_sandboxed_pc_dir(&root_name, &rel_path) {
            Ok((norm_root, norm_rel, entries)) => {
                let resp = serde_json::json!({
                    "ok": true,
                    "root": norm_root,
                    "path": norm_rel,
                    "entries": entries,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response_enc(&mut stream, 400, &err, resp_enc);
            }
        }
        return;
    }


    if method == "GET" && (path_only == "/remote/file" || path_only == "/pc-files/download") {
        let root_name = query_param(query, "root").unwrap_or_else(|| "downloads".into());
        let rel_path = query_param(query, "path").unwrap_or_default();
        if rel_path.trim().is_empty() {
            let _ = write_json_response(&mut stream, 400, r#"{"ok":false,"error":"missing path"}"#);
            return;
        }
        match resolve_sandboxed_pc_path(&root_name, &rel_path) {
            Ok(target_path) => {
                stream_file_download(&mut stream, &target_path, stream_enc_key.as_ref());
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response(&mut stream, 403, &err);
            }
        }
        return;
    }


    if method == "GET" && path_only == "/remote/sessions" {
        let sessions = remote_status
            .lock()
            .map(|g| g.sessions.clone())
            .unwrap_or_default();
        let resp = serde_json::json!({
            "ok": true,
            "sessions": sessions,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }


    if method == "GET" && path_only == "/remote/screenshot" {
        let mon_idx = query_param(query, "monitor")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let quality = query_param(query, "q")
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(85);
        let max_w = query_param(query, "w")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1920);
        match crate::widgets::screen_stream::capture_monitor_screenshot_jpeg(mon_idx, quality, max_w) {
            Ok(jpg) => {
                let _ = write_binary_response_enc(&mut stream, 200, "image/jpeg", &jpg, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response_enc(&mut stream, 500, &err, resp_enc);
            }
        }
        return;
    }


    if method == "GET" && path_only == "/remote/monitors" {
        let mons = crate::widgets::screen_stream::enumerate_monitors();
        let resp = serde_json::json!({
            "ok": true,
            "monitors": mons,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }


    if method == "GET" && path_only == "/remote/screen/health" {
        let (ok, backend, mons) = crate::widgets::screen_stream::probe_dxgi_health();
        let active = crate::widgets::screen_stream::active_stream_count();
        let resp = serde_json::json!({
            "ok": ok,
            "backend": backend,
            "monitors": mons,
            "active_streams": active,
            "h264_supported": true,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }


    if method == "GET" && path_only == "/remote/screen/h264" {
        let mon_idx = query_param(&query, "monitor")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let max_fps = query_param(&query, "max_fps")
            .or_else(|| query_param(&query, "fps"))
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(60);
        let max_w = query_param(&query, "w")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1440);
        let bitrate = query_param(&query, "bitrate")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(4_500_000);
        crate::widgets::screen_stream::stream_monitor_h264(
            &mut stream,
            mon_idx,
            max_fps,
            max_w,
            bitrate,
            stream_enc_key,
        );
        return;
    }


    if method == "GET" && (path_only == "/remote/screen" || path_only == "/api/screen/stream") {
        let mon_idx = query_param(&query, "monitor")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let fps = query_param(&query, "fps")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(15);
        let quality = query_param(&query, "q")
            .or_else(|| query_param(&query, "quality"))
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(65);
        let max_w = query_param(&query, "w")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(960);
        crate::widgets::screen_stream::stream_monitor_mjpeg(
            &mut stream,
            mon_idx,
            fps,
            quality,
            max_w,
            stream_enc_key,
        );
        return;
    }


    if method == "POST"
        && (path_only == "/remote/action"
            || path_only == "/remote/volume"
            || path_only == "/remote/mute"
            || path_only == "/remote/media"
            || path_only == "/remote/brightness")
    {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 16 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid remote action"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let action = resolve_remote_action_name(path_only, &v);
        let session_id = v
            .get("session_id")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let seek_ms = v
            .get("seek_ms")
            .or_else(|| v.get("position_ms"))
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
        match action.as_str() {
            "play" | "pause" | "play_pause" | "next" | "prev" | "seek" => {
                push_continuity_event(
                    &continuity_mailbox,
                    hwnd_raw,
                    ContinuityEvent::RemoteMedia {
                        action,
                        session_id,
                        seek_ms,
                    },
                );
                let _ = write_json_response_enc(&mut stream, 200, r#"{"ok":true}"#, resp_enc);
            }
            "volume" => {
                let vol = v.get("volume").and_then(|x| x.as_u64()).unwrap_or(50).min(100) as u32;
                let applied = crate::widgets::audio_power::set_default_endpoint_volume_mt(
                    Some(vol as f32 / 100.0),
                    false,
                );
                let (actual_pct, actual_muted) = match applied {
                    Ok(st) => ((st.level.clamp(0.0, 1.0) * 100.0).round() as u32, st.muted),
                    Err(_) => (vol, false),
                };
                if let Ok(mut g) = remote_status.lock() {
                    g.volume_pct = actual_pct;
                    g.muted = actual_muted;
                }
                push_continuity_event(
                    &continuity_mailbox,
                    hwnd_raw,
                    ContinuityEvent::RemoteVolume {
                        volume_pct: Some(actual_pct),
                        toggle_mute: false,
                    },
                );
                let resp = serde_json::json!({
                    "ok": true,
                    "volume_pct": actual_pct,
                    "muted": actual_muted,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            "mute" => {
                let applied =
                    crate::widgets::audio_power::set_default_endpoint_volume_mt(None, true);
                let (actual_pct, actual_muted) = match applied {
                    Ok(st) => ((st.level.clamp(0.0, 1.0) * 100.0).round() as u32, st.muted),
                    Err(_) => (50, true),
                };
                if let Ok(mut g) = remote_status.lock() {
                    g.volume_pct = actual_pct;
                    g.muted = actual_muted;
                }
                push_continuity_event(
                    &continuity_mailbox,
                    hwnd_raw,
                    ContinuityEvent::RemoteVolume {
                        volume_pct: Some(actual_pct),
                        toggle_mute: false,
                    },
                );
                let resp = serde_json::json!({
                    "ok": true,
                    "volume_pct": actual_pct,
                    "muted": actual_muted,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            "brightness" => {
                let target_pct = parse_brightness_value(&v).unwrap_or(80);
                match crate::widgets::hud_monitors::set_display_brightness(target_pct) {
                    Ok(actual_pct) => {
                        if let Ok(mut g) = remote_status.lock() {
                            g.brightness_pct = Some(actual_pct);
                        }
                        push_continuity_event(
                            &continuity_mailbox,
                            hwnd_raw,
                            ContinuityEvent::RemoteBrightness {
                                brightness_pct: actual_pct,
                            },
                        );
                        let resp = serde_json::json!({
                            "ok": true,
                            "supported": true,
                            "brightness_pct": actual_pct,
                        })
                        .to_string();
                        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
                    }
                    Err(e) => {
                        let resp = serde_json::json!({
                            "ok": false,
                            "supported": false,
                            "error": e,
                        })
                        .to_string();
                        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
                    }
                }
            }
            "lock" => {
                push_continuity_event(&continuity_mailbox, hwnd_raw, ContinuityEvent::RemoteLockPc);
                let _ = write_json_response_enc(&mut stream, 200, r#"{"ok":true}"#, resp_enc);
            }
            "sleep" => {
                push_continuity_event(&continuity_mailbox, hwnd_raw, ContinuityEvent::RemoteSleepPc);
                let _ = write_json_response_enc(&mut stream, 200, r#"{"ok":true}"#, resp_enc);
            }
            "monitor_off" => {
                push_continuity_event(&continuity_mailbox, hwnd_raw, ContinuityEvent::RemoteMonitorOff);
                let _ = write_json_response_enc(&mut stream, 200, r#"{"ok":true}"#, resp_enc);
            }
            "shutdown" => {
                let _ = write_json_response_enc(
                    &mut stream,
                    200,
                    r#"{"ok":true,"action":"shutdown"}"#,
                    resp_enc,
                );
                schedule_delayed_power_action(false);
            }
            "restart" => {
                let _ = write_json_response_enc(
                    &mut stream,
                    200,
                    r#"{"ok":true,"action":"restart"}"#,
                    resp_enc,
                );
                schedule_delayed_power_action(true);
            }
            _ => {
                let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"unknown remote action"}"#, resp_enc);
            }
        }
        return;
    }


    if method == "GET" && path_only == "/remote/app-volumes" {
        let apps = crate::widgets::audio_power::enumerate_app_audio_sessions();
        let resp = serde_json::json!({
            "ok": true,
            "apps": apps,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }


    if method == "POST" && path_only == "/remote/app-volume" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 16 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid app-volume payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let pid = v.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        if pid == 0 {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"missing pid"}"#, resp_enc);
            return;
        }
        let vol_opt = v
            .get("volume_pct")
            .or_else(|| v.get("volume"))
            .and_then(|x| x.as_u64())
            .map(|x| x.min(100) as u32);
        let muted_opt = v.get("muted").and_then(|x| x.as_bool());
        match crate::widgets::audio_power::set_app_audio_volume(pid, vol_opt, muted_opt) {
            Ok((final_vol, final_mute)) => {
                let resp = serde_json::json!({
                    "ok": true,
                    "pid": pid,
                    "volume_pct": final_vol,
                    "muted": final_mute,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response_enc(&mut stream, 404, &err, resp_enc);
            }
        }
        return;
    }


    if method == "GET" && path_only == "/remote/audio-outputs" {
        let outputs = crate::widgets::audio_power::enumerate_audio_outputs();
        let resp = serde_json::json!({
            "ok": true,
            "outputs": outputs,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }


    if method == "POST" && path_only == "/remote/audio-output" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 16 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid audio-output payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("").trim();
        if id.is_empty() {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"missing id"}"#, resp_enc);
            return;
        }
        match crate::widgets::audio_power::set_default_audio_output(id) {
            Ok(()) => {
                let resp = serde_json::json!({
                    "ok": true,
                    "active_id": id,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response_enc(&mut stream, 500, &err, resp_enc);
            }
        }
        return;
    }


    if method == "GET" && path_only == "/remote/focus/status" {
        let focus = remote_status
            .lock()
            .map(|g| g.focus.clone())
            .unwrap_or_default();
        let resp = serde_json::json!({
            "ok": true,
            "focus": focus,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }


    if method == "POST" && path_only == "/remote/focus/action" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 32 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid focus action"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        queue_pending_focus_action(v);
        post_window_msg(hwnd_raw, WM_APP_PHONE_CONTINUITY);
        if hwnd_raw != 0 {
            for _ in 0..12 {
                if pending_focus_actions_len() == 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let focus = remote_status
            .lock()
            .map(|g| g.focus.clone())
            .unwrap_or_default();
        let resp = serde_json::json!({
            "ok": true,
            "focus": focus,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }

    if method == "GET" && path_only == "/remote/notes" {
        let payload = super::notes::get_notes_response();
        let resp = serde_json::to_string(&payload).unwrap_or_else(|_| r#"{"ok":false,"error":"serialize failed"}"#.into());
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }

    if method == "POST" && path_only == "/remote/notes" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 512 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid notes payload"}"#, resp_enc);
            return;
        };
        let Ok(incoming) = serde_json::from_slice::<super::notes::NotesIncomingPayload>(&body) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"malformed notes json"}"#, resp_enc);
            return;
        };
        match super::notes::merge_and_save_notes(incoming) {
            Ok(merged) => {
                post_window_msg(hwnd_raw, WM_APP_PHONE_CONTINUITY);
                let resp = serde_json::to_string(&merged).unwrap_or_else(|_| r#"{"ok":true}"#.into());
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response_enc(&mut stream, 500, &err, resp_enc);
            }
        }
        return;
    }

    if method == "GET" && path_only == "/remote/system-stats" {
        let st = crate::widgets::hud_monitors::sample_live_system_stats();
        let resp = serde_json::json!({
            "ok": true,
            "cpu_pct": st.cpu_pct,
            "gpu_pct": st.gpu_pct,
            "ram_used_gb": st.ram_used_gb,
            "ram_total_gb": st.ram_total_gb,
            "ram_pct": st.ram_pct,
            "cpu_temp_c": st.cpu_temp_c,
            "gpu_temp_c": st.gpu_temp_c,
            "sampled_at_ms": st.sampled_at_ms,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }

    if method == "POST" && path_only == "/remote/files/mkdir" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 16 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid mkdir payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let root = v.get("root").and_then(|x| x.as_str()).unwrap_or("downloads");
        let rel_path = v.get("path").and_then(|x| x.as_str()).unwrap_or("");
        let name = v
            .get("name")
            .or_else(|| v.get("folder_name"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        match create_sandboxed_pc_dir(root, rel_path, name) {
            Ok((norm_root, new_rel, valid_name)) => {
                let resp = serde_json::json!({
                    "ok": true,
                    "root": norm_root,
                    "path": new_rel,
                    "name": valid_name,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e.message()}).to_string();
                let _ = write_json_response_enc(&mut stream, e.status_code(), &err, resp_enc);
            }
        }
        return;
    }

    if method == "POST" && path_only == "/remote/files/rename" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 16 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid rename payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let root = v.get("root").and_then(|x| x.as_str()).unwrap_or("downloads");
        let rel_path = v.get("path").and_then(|x| x.as_str()).unwrap_or("");
        let new_name = v
            .get("new_name")
            .or_else(|| v.get("name"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        match rename_sandboxed_pc_entry(root, rel_path, new_name) {
            Ok((norm_root, old_rel, new_rel, valid_new)) => {
                let resp = serde_json::json!({
                    "ok": true,
                    "root": norm_root,
                    "old_path": old_rel,
                    "path": new_rel,
                    "name": valid_new,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e.message()}).to_string();
                let _ = write_json_response_enc(&mut stream, e.status_code(), &err, resp_enc);
            }
        }
        return;
    }

    if method == "POST" && path_only == "/remote/files/delete" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 64 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid delete payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let root = v.get("root").and_then(|x| x.as_str()).unwrap_or("downloads");
        if let Some(arr) = v.get("paths").and_then(|x| x.as_array()) {
            let mut deleted = Vec::new();
            let mut norm_root_out = root.to_string();
            for item in arr.iter().take(64) {
                if let Some(p) = item.as_str() {
                    match delete_sandboxed_pc_entry(root, p) {
                        Ok((nr, np)) => {
                            norm_root_out = nr;
                            deleted.push(np);
                        }
                        Err(e) => {
                            let err = serde_json::json!({"ok": false, "error": e.message()}).to_string();
                            let _ = write_json_response_enc(&mut stream, e.status_code(), &err, resp_enc);
                            return;
                        }
                    }
                }
            }
            let resp = serde_json::json!({
                "ok": true,
                "root": norm_root_out,
                "deleted": deleted,
                "recycled": true,
            })
            .to_string();
            let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            return;
        }
        let rel_path = v.get("path").and_then(|x| x.as_str()).unwrap_or("");
        match delete_sandboxed_pc_entry(root, rel_path) {
            Ok((norm_root, norm_rel)) => {
                let resp = serde_json::json!({
                    "ok": true,
                    "root": norm_root,
                    "path": norm_rel,
                    "recycled": true,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e.message()}).to_string();
                let _ = write_json_response_enc(&mut stream, e.status_code(), &err, resp_enc);
            }
        }
        return;
    }

    if method == "POST" && path_only == "/remote/files/zip" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 64 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid zip payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let root = v.get("root").and_then(|x| x.as_str()).unwrap_or("downloads");
        let paths: Vec<String> = v
            .get("paths")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        match zip_sandboxed_pc_entries(root, &paths) {
            Ok((norm_root, zip_rel, bytes)) => {
                let resp = serde_json::json!({
                    "ok": true,
                    "root": norm_root,
                    "path": zip_rel,
                    "bytes": bytes,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e.message()}).to_string();
                let _ = write_json_response_enc(&mut stream, e.status_code(), &err, resp_enc);
            }
        }
        return;
    }

    if method == "POST" && path_only == "/remote/files/open" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 16 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid open payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let root = v.get("root").and_then(|x| x.as_str()).unwrap_or("downloads");
        let rel_path = v.get("path").and_then(|x| x.as_str()).unwrap_or("");
        match open_sandboxed_pc_entry(root, rel_path) {
            Ok((norm_root, norm_rel)) => {
                let resp = serde_json::json!({
                    "ok": true,
                    "root": norm_root,
                    "path": norm_rel,
                })
                .to_string();
                let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
            }
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e.message()}).to_string();
                let _ = write_json_response_enc(&mut stream, e.status_code(), &err, resp_enc);
            }
        }
        return;
    }

    if method == "POST" && path_only == "/remote/power/shutdown-timer" {
        let Ok(body) = read_request_body_maybe_enc(&mut stream, content_len, 16 * 1024, req_enc.as_ref(), req_aad.as_deref(), &enc_key) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid shutdown-timer payload"}"#, resp_enc);
            return;
        };
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let is_cancel = v.get("cancel").and_then(|x| x.as_bool()).unwrap_or(false)
            || v.get("action")
                .and_then(|x| x.as_str())
                .is_some_and(|a| a.eq_ignore_ascii_case("cancel"));
        if is_cancel {
            match cancel_shutdown_timer() {
                Ok(()) => {
                    if let Ok(mut g) = remote_status.lock() {
                        g.shutdown_target_epoch_ms = None;
                    }
                    post_window_msg(hwnd_raw, WM_APP_PHONE_CONTINUITY);
                    let resp = serde_json::json!({
                        "ok": true,
                        "cancelled": true,
                        "shutdown_target_epoch_ms": serde_json::Value::Null,
                    })
                    .to_string();
                    let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
                }
                Err(e) => {
                    let err = serde_json::json!({"ok": false, "error": e}).to_string();
                    let _ = write_json_response_enc(&mut stream, 500, &err, resp_enc);
                }
            }
        } else {
            let mins_u64 = v.get("minutes").and_then(|x| x.as_u64()).unwrap_or(0);
            let Ok(mins) = u32::try_from(mins_u64) else {
                let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"minutes must be between 1 and 480"}"#, resp_enc);
                return;
            };
            match schedule_shutdown_timer(mins) {
                Ok((secs, target_ms)) => {
                    if let Ok(mut g) = remote_status.lock() {
                        g.shutdown_target_epoch_ms = Some(target_ms);
                    }
                    post_window_msg(hwnd_raw, WM_APP_PHONE_CONTINUITY);
                    let resp = serde_json::json!({
                        "ok": true,
                        "minutes": mins,
                        "seconds": secs,
                        "shutdown_target_epoch_ms": target_ms,
                    })
                    .to_string();
                    let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
                }
                Err(e) => {
                    let status = if e.contains("between 1 and 480") { 400 } else { 500 };
                    let err = serde_json::json!({"ok": false, "error": e}).to_string();
                    let _ = write_json_response_enc(&mut stream, status, &err, resp_enc);
                }
            }
        }
        return;
    }


    if method == "GET" && path_only == "/remote/clipboard-history" {
        let items = remote_status
            .lock()
            .map(|g| g.clipboard_items.clone())
            .unwrap_or_default();
        let resp = serde_json::json!({
            "ok": true,
            "items": items,
        })
        .to_string();
        let _ = write_json_response_enc(&mut stream, 200, &resp, resp_enc);
        return;
    }


    if method == "GET" && path_only == "/remote/album-art" {
        let (bytes, mime) = remote_status
            .lock()
            .map(|g| (g.album_art_bytes.clone(), g.album_art_mime.clone()))
            .unwrap_or_default();
        if bytes.is_empty() {
            let _ = write_json_response_enc(&mut stream, 404, r#"{"ok":false,"error":"no album art"}"#, resp_enc);
        } else {
            let ct = if mime.trim().is_empty() { "image/jpeg" } else { mime.as_str() };
            let _ = write_binary_response_enc(&mut stream, 200, ct, &bytes, resp_enc);
        }
        return;
    }


    if method == "GET" && path_only == "/remote/file-thumb" {
        let root_name = query_param(query, "root").unwrap_or_else(|| "downloads".into());
        let rel_path = query_param(query, "path").unwrap_or_default();
        let max_dim = query_param(query, "size")
            .or_else(|| query_param(query, "w"))
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(160);
        if rel_path.trim().is_empty() {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"missing path"}"#, resp_enc);
            return;
        }
        match resolve_sandboxed_pc_path(&root_name, &rel_path) {
            Ok(target_path) => match extract_file_thumbnail_jpeg(&target_path, max_dim) {
                Ok(jpg) => {
                    let _ = write_binary_response_enc(&mut stream, 200, "image/jpeg", &jpg, resp_enc);
                }
                Err(e) => {
                    let err = serde_json::json!({"ok": false, "error": e}).to_string();
                    let _ = write_json_response_enc(&mut stream, 404, &err, resp_enc);
                }
            },
            Err(e) => {
                let err = serde_json::json!({"ok": false, "error": e}).to_string();
                let _ = write_json_response_enc(&mut stream, 403, &err, resp_enc);
            }
        }
        return;
    }


    if method == "GET" && path_only == "/remote/audio/stream" {
        let codec = query_param(query, "codec")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let use_adpcm_48k = codec == "adpcm48" || codec == "adpcm" || codec == "opus";
        stream_loopback_audio(&mut stream, Arc::clone(&stop), stream_enc_key, use_adpcm_48k);
        return;
    }


    if method == "POST" && path_only == "/remote/webcam-frame" {
        let Ok(body) = read_request_body_maybe_enc(
            &mut stream,
            content_len,
            4 * 1024 * 1024,
            req_enc.as_ref(),
            req_aad.as_deref(),
            &enc_key,
        ) else {
            let _ = write_json_response_enc(&mut stream, 400, r#"{"ok":false,"error":"invalid webcam frame"}"#, resp_enc);
            return;
        };
        if !body.is_empty() {
            push_continuity_event(
                &continuity_mailbox,
                hwnd_raw,
                ContinuityEvent::RemoteWebcamFrame { jpeg: body },
            );
        }
        let _ = write_json_response_enc(&mut stream, 200, r#"{"ok":true}"#, resp_enc);
        return;
    }


    let _ = write_json_response_enc(&mut stream, 404, r#"{"ok":false,"error":"not found"}"#, resp_enc);
    break;
    }
}

pub(super) fn write_json_keepalive_enc(
    stream: &mut TcpStream,
    status: u16,
    json_body: &str,
    enc_ctx: Option<&ResponseEncCtx>,
) -> std::io::Result<()> {
    if let Some(ctx) = enc_ctx {
        match ctx.version {
            EncProtocolVersion::V2 => {
                let ts = current_unix_secs();
                let aad = build_aes_gcm_v2_aad(&ctx.method, &ctx.path_only, ts);
                if let Ok((nonce, ct)) =
                    aes256_gcm_encrypt_with_aad(&ctx.key, json_body.as_bytes(), Some(&aad))
                {
                    let reason = if status == 200 { "OK" } else { "Error" };
                    let b64_nonce = encode_nonce_b64(&nonce);
                    let hdr = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/octet-stream\r\nX-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {b64_nonce}\r\nX-Nens-Ts: {ts}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                        ct.len()
                    );
                    stream.write_all(hdr.as_bytes())?;
                    stream.write_all(&ct)?;
                    return stream.flush();
                }
            }
            EncProtocolVersion::V1 => {
                if let Ok((nonce, ct)) = aes256_gcm_encrypt(&ctx.key, json_body.as_bytes()) {
                    let reason = if status == 200 { "OK" } else { "Error" };
                    let b64_nonce = encode_nonce_b64(&nonce);
                    let hdr = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/octet-stream\r\nX-Nens-Enc: aes256gcm\r\nX-Nens-Nonce: {b64_nonce}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                        ct.len()
                    );
                    stream.write_all(hdr.as_bytes())?;
                    stream.write_all(&ct)?;
                    return stream.flush();
                }
            }
        }
    }
    write_json_keepalive(stream, status, json_body)
}

pub(super) fn write_json_response_enc(
    stream: &mut TcpStream,
    status: u16,
    json_body: &str,
    enc_ctx: Option<&ResponseEncCtx>,
) -> std::io::Result<()> {
    write_binary_response_enc(stream, status, "application/json", json_body.as_bytes(), enc_ctx)
}

pub(super) fn write_binary_response_enc(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    enc_ctx: Option<&ResponseEncCtx>,
) -> std::io::Result<()> {
    if let Some(ctx) = enc_ctx {
        let reason = match status {
            200 => "OK",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            409 => "Conflict",
            426 => "Upgrade Required",
            _ => "Internal Server Error",
        };
        match ctx.version {
            EncProtocolVersion::V2 => {
                let ts = current_unix_secs();
                let aad = build_aes_gcm_v2_aad(&ctx.method, &ctx.path_only, ts);
                if let Ok((nonce, ct)) = aes256_gcm_encrypt_with_aad(&ctx.key, body, Some(&aad)) {
                    let b64_nonce = encode_nonce_b64(&nonce);
                    let hdr = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/octet-stream\r\nX-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {b64_nonce}\r\nX-Nens-Ts: {ts}\r\nX-Nens-Orig-Content-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        ct.len()
                    );
                    stream.write_all(hdr.as_bytes())?;
                    stream.write_all(&ct)?;
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                    return Ok(());
                }
            }
            EncProtocolVersion::V1 => {
                if let Ok((nonce, ct)) = aes256_gcm_encrypt(&ctx.key, body) {
                    let b64_nonce = encode_nonce_b64(&nonce);
                    let hdr = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/octet-stream\r\nX-Nens-Enc: aes256gcm\r\nX-Nens-Nonce: {b64_nonce}\r\nX-Nens-Orig-Content-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        ct.len()
                    );
                    stream.write_all(hdr.as_bytes())?;
                    stream.write_all(&ct)?;
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                    return Ok(());
                }
            }
        }
    }
    write_binary_response(stream, status, content_type, body)
}

pub(super) fn write_json_keepalive(stream: &mut TcpStream, status: u16, json_body: &str) -> std::io::Result<()> {
    let reason = if status == 200 { "OK" } else { "Error" };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{json_body}",
        json_body.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()
}


pub(super) fn write_json_response(stream: &mut TcpStream, status: u16, json_body: &str) -> std::io::Result<()> {
    write_binary_response(stream, status, "application/json", json_body.as_bytes())
}

pub(super) fn write_binary_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        426 => "Upgrade Required",
        _ => "Internal Server Error",
    };
    let hdr = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(hdr.as_bytes())?;
    stream.write_all(body)?;
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
    Ok(())
}

/// Connects via Smart Hybrid Routing:
/// 1) `phone_lan_ip:phone_port` (400ms fast local Wi-Fi probe),
/// 2) `phone_tailscale_ip:phone_port` (7000ms remote Tailscale fallback).

// =================================================================================================
// Legacy E2E Temporary QR Server + Windows Share / Bluetooth (Preserved as secondary fallback)
// =================================================================================================

pub struct PhoneDropServer {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    pub url: String,
    pub qr_matrix: Vec<Vec<bool>>,
    #[allow(dead_code)]
    pub file_path: PathBuf,
    pub file_name: String,
}

impl PhoneDropServer {
    #[cfg(test)]
    pub fn start(
        hwnd: HWND,
        file_path: PathBuf,
        mailbox: PhoneDropMailbox,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind("0.0.0.0:0")
            .map_err(|e| format!("Failed binding LAN server: {e}"))?;
        let _ = listener.set_nonblocking(true);
        let port = listener
            .local_addr()
            .map_err(|e| format!("local_addr failed: {e}"))?
            .port();
        let ip = detect_lan_ip().unwrap_or_else(|| "127.0.0.1".to_string());
        let token = generate_short_token();
        let url = format!("http://{ip}:{port}/d/{token}");
        let qr_matrix = encode_qr(&url).ok_or_else(|| "URL too long for QR".to_string())?;
        let file_name = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let fp_bg = file_path.clone();
        let fn_bg = file_name.clone();
        let tok_bg = token.clone();
        let hwnd_raw = hwnd.0 as usize;

        logger::event(&format!(
            "[phone-drop] started LAN HTTP server at {} for '{}'",
            url, fn_bg
        ));

        let handle = std::thread::Builder::new()
            .name("MyNotchPhoneDrop".to_string())
            .spawn(move || {
                let started = Instant::now();
                let timeout = Duration::from_secs(300);
                while !stop_bg.load(Ordering::Relaxed) && started.elapsed() < timeout {
                    match listener.accept() {
                        Ok((stream, _addr)) => {
                            let fp = fp_bg.clone();
                            let fnm = fn_bg.clone();
                            let tok = tok_bg.clone();
                            let mb = mailbox.clone();
                            std::thread::spawn(move || {
                                handle_http_client(stream, hwnd_raw, &tok, &fp, &fnm, &mb);
                            });
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(45));
                        }
                        Err(_) => break,
                    }
                }
                logger::info("[phone-drop] LAN HTTP server stopped");
            })
            .ok();

        Ok(Self {
            stop,
            handle,
            url,
            qr_matrix,
            file_path,
            file_name,
        })
    }

    pub fn stop_now(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PhoneDropServer {
    fn drop(&mut self) {
        self.stop_now();
    }
}


pub(super) fn handle_http_client(
    mut stream: TcpStream,
    hwnd_raw: usize,
    token: &str,
    file_path: &Path,
    file_name: &str,
    mailbox: &PhoneDropMailbox,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut hdr_buf = Vec::with_capacity(2048);
    let mut byte = [0u8; 1];
    let mut found_end = false;
    while hdr_buf.len() < 16_384 {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                hdr_buf.push(byte[0]);
                if hdr_buf.ends_with(b"\r\n\r\n") {
                    found_end = true;
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if !found_end {
        return;
    }


    let hdr_str = String::from_utf8_lossy(&hdr_buf);
    let mut lines = hdr_str.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    let mut content_len = 0usize;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }

    let (path_only, query) = target.split_once('?').unwrap_or((target, ""));

    if method == "GET" && path_only == format!("/d/{token}") {
        let size_str = fs::metadata(file_path)
            .map(|m| format_human_bytes(m.len()))
            .unwrap_or_else(|_| "Ready".into());
        let escaped_name = html_escape(file_name);
        let html = format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Nens Drop</title>
<style>
body{{margin:0;min-height:100vh;background:#0c0c0e;color:#f5f5f7;font-family:-apple-system,BlinkMacSystemFont,"SF Pro Display",sans-serif;display:flex;align-items:center;justify-content:center;padding:24px}}
.card{{width:100%;max-width:420px;background:rgba(255,255,255,0.06);border:1px solid rgba(255,255,255,0.12);border-radius:26px;padding:28px;backdrop-filter:blur(24px);box-shadow:0 24px 60px rgba(0,0,0,0.6)}}
h1{{margin:0 0 6px;font-size:20px;font-weight:600}}
.meta{{color:rgba(255,255,255,0.6);font-size:14px;margin-bottom:22px;word-break:break-all}}
.btn{{display:block;text-align:center;background:#fff;color:#0c0c0e;text-decoration:none;font-weight:600;padding:14px 18px;border-radius:16px;font-size:15px}}
.sep{{height:1px;background:rgba(255,255,255,0.1);margin:24px 0}}
.upbtn{{display:block;width:100%;background:rgba(255,255,255,0.12);color:#fff;border:1px solid rgba(255,255,255,0.16);border-radius:16px;padding:14px;font-size:15px;font-weight:500;cursor:pointer}}
#st{{margin-top:12px;font-size:13px;color:rgba(167,243,208,0.9);min-height:18px}}
</style></head><body><div class="card">
<h1>{escaped_name}</h1>
<div class="meta">{size_str} · Nens LAN Drop</div>
<a class="btn" href="/file/{token}" download>Download to Phone</a>
<div class="sep"></div>
<h1 style="font-size:17px">Send File to PC Shelf</h1>
<div class="meta">Upload photos, PDFs, or videos directly into Nens</div>
<input id="fi" type="file" multiple style="display:none">
<button class="upbtn" onclick="document.getElementById('fi').click()">Choose Files from Phone</button>
<div id="st"></div>
</div><script>
pub(super) const fi=document.getElementById('fi'),st=document.getElementById('st');
fi.onchange=async()=>{{
  for(const f of fi.files){{
    st.textContent='Sending '+f.name+'...';
    const r=await fetch('/raw/{token}?name='+encodeURIComponent(f.name),{{method:'POST',body:f}});
    st.textContent=r.ok?('Sent '+f.name+' to Shelf ✓'):'Upload failed';
  }}
}};
</script></body></html>"#
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(resp.as_bytes());
    } else if method == "GET" && path_only == format!("/file/{token}") {
        if let (Ok(mut f), Ok(meta)) = (File::open(file_path), fs::metadata(file_path)) {
            let safe_fn = file_name.replace(['"', '\\', '\r', '\n'], "_");
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{safe_fn}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                meta.len()
            );
            if stream.write_all(hdr.as_bytes()).is_ok() {
                let mut buf = [0u8; 65_536];
                while let Ok(n) = f.read(&mut buf) {
                    if n == 0 || stream.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
            logger::event(&format!("[phone-drop] served '{}' to phone over LAN", file_name));
        } else {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    } else if method == "POST" && path_only == format!("/raw/{token}") && content_len <= 256 * 1024 * 1024 {
        let raw_name = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("name="))
            .unwrap_or("phone_upload.bin");
        let clean_name = sanitize_upload_name(&percent_decode(raw_name));
        let dst_path = unique_receive_path(&drops_dir(), &clean_name);
        if let Ok(mut out) = File::create(&dst_path) {
            let mut rem = content_len;
            let mut buf = [0u8; 32_768];
            let mut ok = true;
            while rem > 0 {
                let to_read = rem.min(buf.len());
                match stream.read(&mut buf[..to_read]) {
                    Ok(0) => {
                        ok = false;
                        break;
                    }
                    Ok(n) => {
                        if out.write_all(&buf[..n]).is_err() {
                            ok = false;
                            break;
                        }
                        rem -= n;
                    }
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let _ = out.flush();
                if let Ok(mut g) = mailbox.lock() {
                    g.push(ReceivedPhoneFile {
                        path: dst_path.clone(),
                        file_name: clean_name,
                        phone_name: "Phone".into(),
                        size_bytes: content_len as u64,
                        via_route: "Local Wi-Fi".into(),
                    });
                }
                post_window_msg(hwnd_raw, WM_APP_PHONE_DROP_FILE);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK");
                return;
            }
        }
        let _ = stream.write_all(b"HTTP/1.1 500 Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    } else {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
}

