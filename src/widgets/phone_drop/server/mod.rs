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
    let mut out = Vec::with_capacity(max_bytes.min(65_536));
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
    out.shrink_to_fit();
    Ok(out)
}

#[derive(Clone)]
pub(super) struct ResponseEncCtx {
    pub key: [u8; 32],
    pub version: EncProtocolVersion,
    pub method: String,
    pub path_only: String,
}

pub(super) fn is_strict_encryption_exempt(method: &str, path_only: &str) -> bool {
    (method == "POST" && path_only == "/pair")
        || (method == "GET" && path_only == "/health")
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


mod daemon_dispatch;
mod legacy_qr_http;
mod ws;
pub(in crate::widgets::phone_drop) use daemon_dispatch::*;
pub use legacy_qr_http::*;
pub use ws::broadcast_ws_event;
pub(in crate::widgets::phone_drop) use ws::handle_websocket_connection;
