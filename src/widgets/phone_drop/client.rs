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

struct PhoneCandidateRoute {
    addr_str: String,
    timeout: Duration,
    route_label: &'static str,
}

fn phone_candidate_routes(device: &PairedPhoneDevice) -> (Vec<PhoneCandidateRoute>, Vec<String>) {
    let mut routes = Vec::new();
    let mut skipped_notes = Vec::new();
    let port = device.phone_port.max(1024);
    let lan = device.phone_lan_ip.trim();
    if !lan.is_empty() {
        routes.push(PhoneCandidateRoute {
            addr_str: format!("{lan}:{port}"),
            timeout: Duration::from_millis(1200),
            route_label: "Local Wi-Fi",
        });
    }
    let ts = device.phone_tailscale_ip.trim();
    if !ts.is_empty() {
        // Keep loopback tests runnable without a real Tailscale adapter while avoiding 7s dead hangs.
        if ts == "127.0.0.1" || detect_tailscale_ip().is_some() {
            routes.push(PhoneCandidateRoute {
                addr_str: format!("{ts}:{port}"),
                timeout: Duration::from_millis(2200),
                route_label: "Tailscale",
            });
        } else {
            skipped_notes.push(format!("Tailscale ({ts}:{port}): PC Tailscale interface inactive"));
        }
    }
    (routes, skipped_notes)
}

pub fn connect_phone_hybrid(device: &PairedPhoneDevice) -> Result<(TcpStream, &'static str, String), String> {
    let (attempts, mut errs) = phone_candidate_routes(device);
    if attempts.is_empty() && errs.is_empty() {
        return Err("No phone LAN or Tailscale IP saved yet. Open Settings -> Phone Drop to pair.".into());
    }

    for r in attempts {
        match r.addr_str.parse::<SocketAddr>() {
            Ok(sock_addr) => match TcpStream::connect_timeout(&sock_addr, r.timeout) {
                Ok(stream) => return Ok((stream, r.route_label, r.addr_str)),
                Err(e) => errs.push(format!("{} ({}): {e}", r.route_label, r.addr_str)),
            },
            Err(e) => errs.push(format!("{} ({}): invalid addr {e}", r.route_label, r.addr_str)),
        }
    }
    Err(if errs.is_empty() {
        "Paired phone unreachable over Wi-Fi and Tailscale".into()
    } else {
        errs.join(" | ")
    })
}

fn connect_with_route_fallback<T, F>(device: &PairedPhoneDevice, mut op: F) -> Result<T, String>
where
    F: FnMut(TcpStream, &'static str, String) -> Result<T, String>,
{
    let (attempts, mut errs) = phone_candidate_routes(device);
    if attempts.is_empty() && errs.is_empty() {
        return Err("No phone LAN or Tailscale IP saved yet. Open Settings -> Phone Drop to pair.".into());
    }
    for r in attempts {
        match r.addr_str.parse::<SocketAddr>() {
            Ok(sock_addr) => match TcpStream::connect_timeout(&sock_addr, r.timeout) {
                Ok(stream) => match op(stream, r.route_label, r.addr_str.clone()) {
                    Ok(v) => return Ok(v),
                    Err(e) => errs.push(e),
                },
                Err(e) => errs.push(format!("{} ({}): {e}", r.route_label, r.addr_str)),
            },
            Err(e) => errs.push(format!("{} ({}): invalid addr {e}", r.route_label, r.addr_str)),
        }
    }
    Err(if errs.is_empty() {
        "Paired phone unreachable over Wi-Fi and Tailscale".into()
    } else {
        errs.join(" | ")
    })
}

/// Reads an HTTP/1.1 response header block and exact body bytes without waiting for peer TCP FIN
/// when `Content-Length` or `Transfer-Encoding: chunked` is present.
fn read_http_response_exact(stream: &mut TcpStream) -> Result<(String, Vec<u8>), String> {
    let mut hdr_buf = Vec::with_capacity(1024);
    let mut byte = [0u8; 1];
    let mut found_end = false;
    while hdr_buf.len() < 64 * 1024 {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                hdr_buf.push(byte[0]);
                if hdr_buf.ends_with(b"\r\n\r\n") {
                    found_end = true;
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("read response header failed: {e}")),
        }
    }
    if !found_end {
        return Ok((String::from_utf8_lossy(&hdr_buf).into_owned(), Vec::new()));
    }
    let hdr_txt = String::from_utf8_lossy(&hdr_buf[..hdr_buf.len() - 4]).into_owned();
    let mut content_len: Option<usize> = None;
    let mut is_chunked = false;
    for line in hdr_txt.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let vt = v.trim();
            if kl == "content-length" {
                content_len = vt.parse::<usize>().ok();
            } else if kl == "transfer-encoding" && vt.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            }
        }
    }
    const MAX_RESP_BODY: usize = 32 * 1024 * 1024;
    let body = if is_chunked {
        let mut reader = HttpChunkedReader::new(stream);
        let mut out = Vec::new();
        let mut buf = [0u8; 16_384];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if out.len() + n > MAX_RESP_BODY {
                        return Err("response body too large".into());
                    }
                    out.extend_from_slice(&buf[..n]);
                }
                Err(e) => return Err(format!("read chunked response failed: {e}")),
            }
        }
        out
    } else if let Some(len) = content_len {
        if len > MAX_RESP_BODY {
            return Err("response body exceeds limit".into());
        }
        let mut out = vec![0u8; len];
        if len > 0 {
            stream
                .read_exact(&mut out)
                .map_err(|e| format!("read response body failed: {e}"))?;
        }
        out
    } else {
        let mut out = Vec::new();
        let _ = stream.read_to_end(&mut out);
        out
    };
    Ok((hdr_txt, body))
}

fn is_transient_http_or_socket_error(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    low.contains("timed out")
        || low.contains("timeout")
        || low.contains("reset")
        || low.contains("aborted")
        || low.contains("broken pipe")
        || low.contains("10054")
        || low.contains("10053")
        || low.contains("10060")
        || low.contains("unexpected eof")
        || low.contains("http 403")
        || low.contains("http 409")
        || low.contains(" 403 ")
        || low.contains(" 409 ")
}

/// Streams a single local file cleanly in 64KB chunks directly to the paired phone.
pub fn send_file_to_phone_hybrid(
    device: &PairedPhoneDevice,
    token: &str,
    path: &Path,
    mut on_chunk: impl FnMut(u64, u64, &str),
) -> Result<(u64, &'static str), String> {
    let meta = fs::metadata(path).map_err(|e| format!("Cannot read file {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let total_size = meta.len();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file.bin");

    let key = derive_aes256_key_from_token(token);
    let try_chunked = peer_stream_enc_supported();
    match send_file_to_phone_once(device, token, &key, path, file_name, total_size, try_chunked, &mut on_chunk) {
        Ok(ok) => Ok(ok),
        Err(e) if try_chunked && e.contains(" 400 ") => {
            set_peer_stream_enc_supported(false);
            send_file_to_phone_once(device, token, &key, path, file_name, total_size, false, &mut on_chunk)
        }
        Err(e) if !try_chunked && e.contains("HTTP/1.1 426") => {
            set_peer_stream_enc_supported(true);
            send_file_to_phone_once(device, token, &key, path, file_name, total_size, true, &mut on_chunk)
        }
        Err(ref e) if is_transient_http_or_socket_error(e) => {
            std::thread::sleep(Duration::from_millis(250));
            send_file_to_phone_once(device, token, &key, path, file_name, total_size, try_chunked, &mut on_chunk)
        }
        Err(e) => Err(e),
    }
}

fn send_file_to_phone_once<F>(
    device: &PairedPhoneDevice,
    token: &str,
    key: &[u8; 32],
    path: &Path,
    file_name: &str,
    total_size: u64,
    use_chunked_enc: bool,
    on_chunk: &mut F,
) -> Result<(u64, &'static str), String>
where
    F: FnMut(u64, u64, &'static str),
{
    connect_with_route_fallback(device, |mut stream, route_label, host_hdr| {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(45)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(45)));

    let encoded_name = percent_encode_component(file_name);
    let pc_name_enc = percent_encode_component(&detect_pc_name());
    let mut enc_hdrs = String::new();
    let len_hdr = if use_chunked_enc {
        let ts = current_unix_secs();
        let aad = build_aes_gcm_v2_aad("POST", "/upload", ts);
        if let Ok((nonce, _)) = aes256_gcm_encrypt_with_aad(key, b"", Some(&aad)) {
            enc_hdrs = format!(
                "X-Nens-Stream-Enc: {STREAM_ENC_HEADER_VALUE}\r\n\
                 X-Nens-Enc: aes256gcm-v2\r\n\
                 X-Nens-Nonce: {}\r\n\
                 X-Nens-Ts: {ts}\r\n",
                encode_nonce_b64(&nonce)
            );
        } else {
            enc_hdrs = format!("X-Nens-Stream-Enc: {STREAM_ENC_HEADER_VALUE}\r\n");
        }
        String::new()
    } else {
        format!("Content-Length: {total_size}\r\n")
    };

    let hdr = format!(
        "POST /upload?name={encoded_name} HTTP/1.1\r\n\
         Host: {host_hdr}\r\n\
         Authorization: Bearer {token}\r\n\
         X-File-Name: {encoded_name}\r\n\
         X-File-Size: {total_size}\r\n\
         X-Pc-Name: {pc_name_enc}\r\n\
         Content-Type: application/octet-stream\r\n\
         {len_hdr}{enc_hdrs}Connection: close\r\n\r\n"
    );
    stream
        .write_all(hdr.as_bytes())
        .map_err(|e| format!("Failed sending HTTP header ({route_label}): {e}"))?;

    let f = File::open(path).map_err(|e| format!("Failed opening file: {e}"))?;
    let mut reader = BufReader::with_capacity(65_536, f);
    let mut buf = [0u8; 65_536];
    let mut sent = 0u64;
    let mut last_cb = Instant::now();
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Disk read error: {e}"))?;
        if n == 0 {
            break;
        }
        if use_chunked_enc {
            write_chunked_aes_gcm_frame(&mut stream, key, &buf[..n])
                .map_err(|e| format!("Encrypted upload chunk failed ({route_label}): {e}"))?;
        } else {
            stream
                .write_all(&buf[..n])
                .map_err(|e| format!("Upload write failed ({route_label}): {e}"))?;
        }
        sent += n as u64;
        if last_cb.elapsed() >= Duration::from_millis(65) || sent == total_size {
            last_cb = Instant::now();
            on_chunk(sent, total_size, route_label);
        }
    }
    if use_chunked_enc {
        write_chunked_aes_gcm_eof(&mut stream)
            .map_err(|e| format!("Encrypted upload EOF failed ({route_label}): {e}"))?;
    }
    let _ = stream.flush();

    let (hdr_txt, _body) = read_http_response_exact(&mut stream)
        .map_err(|e| format!("Upload response error ({route_label}): {e}"))?;
    let status_line = hdr_txt.lines().next().unwrap_or("no response").to_string();
    let status_ok = status_line.contains(" 200 ") || status_line.contains(" 201 ");
    if !status_ok {
        return Err(format!("Phone rejected upload ({route_label}): {status_line}"));
    }
    Ok((sent, route_label))
    })
}

pub fn spawn_send_files_to_phone(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    paths: Vec<PathBuf>,
    progress: PhoneProgressState,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchPhoneSend".into())
        .spawn(move || {
            let valid_paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
            if valid_paths.is_empty() {
                update_progress(
                    &progress,
                    hwnd_raw,
                    PhoneTransferProgress {
                        active: false,
                        finished: true,
                        success: false,
                        sending: true,
                        error: Some("No readable files selected".into()),
                        updated_tick_ms: now_tick_u64(),
                        ..Default::default()
                    },
                );
                return;
            }
            let total_all: u64 = valid_paths
                .iter()
                .filter_map(|p| fs::metadata(p).ok().map(|m| m.len()))
                .sum();
            let total_files = valid_paths.len();
            let mut sent_before: u64 = 0;
            let mut last_route = String::from("Local Wi-Fi");
            let mut last_name = String::new();

            for (idx, path) in valid_paths.iter().enumerate() {
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_string();
                last_name = fname.clone();
                update_progress(
                    &progress,
                    hwnd_raw,
                    PhoneTransferProgress {
                        active: true,
                        finished: false,
                        success: false,
                        sending: true,
                        file_name: fname.clone(),
                        phone_name: device.phone_name.clone(),
                        file_idx: idx,
                        total_files,
                        bytes_done: sent_before,
                        total_bytes: total_all,
                        via_route: last_route.clone(),
                        error: None,
                        updated_tick_ms: now_tick_u64(),
                    },
                );

                match send_file_to_phone_hybrid(&device, &token, path, |done, _ftot, route| {
                    last_route = route.to_string();
                    if let Ok(mut pg) = progress.lock() {
                        pg.bytes_done = sent_before + done;
                        pg.via_route = route.to_string();
                        pg.updated_tick_ms = now_tick_u64();
                    }
                    post_window_msg(hwnd_raw, WM_APP_PHONE_PROGRESS);
                }) {
                    Ok((written, route)) => {
                        sent_before += written;
                        last_route = route.to_string();
                        logger::event(&format!(
                            "[phone-drop] sent '{}' ({written} bytes via {route}) -> '{}'",
                            fname, device.phone_name
                        ));
                    }
                    Err(e) => {
                        logger::error(&format!("[phone-drop] failed sending '{}': {e}", fname));
                        update_progress(
                            &progress,
                            hwnd_raw,
                            PhoneTransferProgress {
                                active: false,
                                finished: true,
                                success: false,
                                sending: true,
                                file_name: fname,
                                phone_name: device.phone_name.clone(),
                                file_idx: idx,
                                total_files,
                                bytes_done: sent_before,
                                total_bytes: total_all,
                                via_route: last_route,
                                error: Some(e),
                                updated_tick_ms: now_tick_u64(),
                            },
                        );
                        return;
                    }
                }
            }

            update_progress(
                &progress,
                hwnd_raw,
                PhoneTransferProgress {
                    active: false,
                    finished: true,
                    success: true,
                    sending: true,
                    file_name: last_name,
                    phone_name: device.phone_name,
                    file_idx: total_files.saturating_sub(1),
                    total_files,
                    bytes_done: total_all,
                    total_bytes: total_all,
                    via_route: last_route,
                    error: None,
                    updated_tick_ms: now_tick_u64(),
                },
            );
        })
        .ok();
}

/// Asynchronous lightweight reachability + battery probe (`GET /ping`) to paired Android phone.
pub fn spawn_probe_phone_status(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    pair_mailbox: PhonePairMailbox,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchPhoneProbe".into())
        .spawn(move || {
            let mut updated_dev = device.clone();
            let mut bat = None;
            let mut chg = None;
            let mut usb_plugged = None;
            let route = match send_http_to_phone_hybrid(
                &device,
                &token,
                "GET",
                "/ping",
                "application/json",
                "",
                &[],
            ) {
                Ok((_, body, route_label)) => {
                    if let Ok(v) = serde_json::from_str::<PhoneHelloBody>(&body) {
                        if !v.phone_name.trim().is_empty() {
                            updated_dev.phone_name = v.phone_name.trim().to_string();
                        }
                        if !v.lan_ip.trim().is_empty() {
                            updated_dev.phone_lan_ip = v.lan_ip.trim().to_string();
                        }
                        if !v.tailscale_ip.trim().is_empty() {
                            updated_dev.phone_tailscale_ip = v.tailscale_ip.trim().to_string();
                        }
                        bat = v.battery_pct;
                        chg = v.charging;
                        usb_plugged = v.plugged_usb;
                    }
                    if route_label == "Tailscale" {
                        PhoneConnectionRoute::Tailscale
                    } else {
                        PhoneConnectionRoute::LocalWifi
                    }
                }
                Err(_) => PhoneConnectionRoute::Offline,
            };
            if let Ok(mut g) = pair_mailbox.lock() {
                *g = Some(PhonePairUpdate {
                    device: updated_dev,
                    battery_pct: bat,
                    charging: chg,
                    plugged_usb: usb_plugged,
                    via_route: route,
                    is_new_pair: false,
                });
            }
            post_window_msg(hwnd_raw, WM_APP_PHONE_PAIR_UPDATE);
        })
        .ok();
}


pub fn friendly_phone_display_name(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return "Phone".to_string();
    }
    t.to_string()
}

pub fn send_http_binary_to_phone_hybrid(
    device: &PairedPhoneDevice,
    token: &str,
    method: &str,
    path_and_query: &str,
) -> Result<(u16, Vec<u8>, &'static str), String> {
    let initial_mode = if peer_aes_gcm_v2_supported() {
        Some(EncProtocolVersion::V2)
    } else if peer_aes_gcm_supported() {
        Some(EncProtocolVersion::V1)
    } else {
        None
    };
    match send_http_binary_with_mode(device, token, method, path_and_query, initial_mode) {
        Ok(res) => Ok(res),
        Err(ref err) if initial_mode == Some(EncProtocolVersion::V2) && err.contains("HTTP 400") => {
            set_peer_aes_gcm_v2_supported(false);
            let fallback = if peer_aes_gcm_supported() {
                Some(EncProtocolVersion::V1)
            } else {
                None
            };
            send_http_binary_with_mode(device, token, method, path_and_query, fallback)
        }
        Err(ref err) if initial_mode != Some(EncProtocolVersion::V2) && err.contains("HTTP 426") => {
            set_peer_aes_gcm_v2_supported(true);
            send_http_binary_with_mode(device, token, method, path_and_query, Some(EncProtocolVersion::V2))
        }
        Err(e) => Err(e),
    }
}

fn send_http_binary_with_mode(
    device: &PairedPhoneDevice,
    token: &str,
    method: &str,
    path_and_query: &str,
    mode: Option<EncProtocolVersion>,
) -> Result<(u16, Vec<u8>, &'static str), String> {
    connect_with_route_fallback(device, |mut stream, route_label, host_hdr| {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(12)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(8)));
    let key = derive_aes256_key_from_token(token);
    let path_only = path_and_query.split_once('?').map(|(p, _)| p).unwrap_or(path_and_query);
    let enc_hdr = match mode {
        Some(EncProtocolVersion::V2) => {
            let ts = current_unix_secs();
            let aad = build_aes_gcm_v2_aad(method, path_only, ts);
            match aes256_gcm_encrypt_with_aad(&key, b"", Some(&aad)) {
                Ok((nonce, _)) => format!(
                    "X-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {}\r\nX-Nens-Ts: {ts}\r\n",
                    encode_nonce_b64(&nonce)
                ),
                Err(_) => String::new(),
            }
        }
        Some(EncProtocolVersion::V1) => "X-Nens-Enc: aes256gcm\r\n".to_string(),
        None => String::new(),
    };
    let hdr = format!(
        "{method} {path_and_query} HTTP/1.1\r\n\
         Host: {host_hdr}\r\n\
         Authorization: Bearer {token}\r\n\
         {enc_hdr}Connection: close\r\n\r\n"
    );
    stream
        .write_all(hdr.as_bytes())
        .map_err(|e| format!("Send header failed ({route_label}): {e}"))?;
    let _ = stream.flush();
    let (hdr_txt, mut body) = read_http_response_exact(&mut stream)
        .map_err(|e| format!("Malformed HTTP response from phone via {route_label}: {e}"))?;
    let status_line = hdr_txt.lines().next().unwrap_or("");
    let code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    if let Some(parsed) = parse_enc_headers_v2_from_block(&hdr_txt) {
        let aad = (parsed.version == EncProtocolVersion::V2)
            .then(|| build_aes_gcm_v2_aad(method, path_only, parsed.ts_secs.unwrap_or(0)));
        body = aes256_gcm_decrypt_with_aad(&key, &parsed.nonce, &body, aad.as_deref())
            .map_err(|e| format!("Decrypt binary response failed ({route_label}): {e}"))?;
        set_peer_aes_gcm_supported(true);
        if parsed.version == EncProtocolVersion::V2 {
            set_peer_aes_gcm_v2_supported(true);
        }
    }
    if !(200..300).contains(&code) {
        return Err(format!("Phone HTTP {code} via {route_label}"));
    }
    Ok((code, body, route_label))
    })
}

pub fn phone_gallery_cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("MyNotch").join("phone_gallery_cache");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn spawn_fetch_phone_gallery(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    mailbox: PhoneGalleryMailbox,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchPhoneGallery".into())
        .spawn(move || {
            let res = fetch_phone_gallery_blocking(&device, &token);
            if let Ok(mut g) = mailbox.lock() {
                *g = Some(res);
            }
            post_window_msg(hwnd_raw, WM_APP_PHONE_GALLERY_READY);
        })
        .ok();
}

pub(super) fn fetch_phone_gallery_blocking(device: &PairedPhoneDevice, token: &str) -> PhoneGalleryFetchResult {
    let (_, resp_body, _) = match send_http_to_phone_hybrid(
        device,
        token,
        "GET",
        "/recent-photos?limit=12",
        "application/json",
        "",
        &[],
    ) {
        Ok(v) => v,
        Err(e) => {
            return PhoneGalleryFetchResult {
                items: Err(e),
                permission_granted: true,
            };
        }
    };
    let parsed: serde_json::Value = match serde_json::from_str(&resp_body) {
        Ok(v) => v,
        Err(e) => {
            return PhoneGalleryFetchResult {
                items: Err(format!("Invalid gallery JSON: {e}")),
                permission_granted: true,
            };
        }
    };
    let perm = parsed
        .get("permission_granted")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let arr = parsed
        .get("photos")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut items = Vec::with_capacity(arr.len());
    for entry in arr.into_iter().take(12) {
        let id = entry.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        if id == 0 {
            continue;
        }
        let name = entry
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("photo.jpg")
            .to_string();
        let mime = entry
            .get("mime")
            .and_then(|v| v.as_str())
            .unwrap_or("image/jpeg")
            .to_string();
        let size_bytes = entry.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let date_sec = entry.get("date").and_then(|v| v.as_u64()).unwrap_or(0);
        let thumb_bytes = send_http_binary_to_phone_hybrid(
            device,
            token,
            "GET",
            &format!("/photo-thumb?id={id}&size=240"),
        )
        .map(|(_, b, _)| b)
        .unwrap_or_default();
        items.push(PhoneGalleryItem {
            id,
            name,
            mime,
            size_bytes,
            date_sec,
            thumb_bytes,
        });
    }
    PhoneGalleryFetchResult {
        items: Ok(items),
        permission_granted: perm,
    }
}

pub fn download_phone_photo_cached(
    device: &PairedPhoneDevice,
    token: &str,
    photo_id: u64,
    file_name: &str,
) -> Result<PathBuf, String> {
    let clean = sanitize_upload_name(file_name);
    let path = phone_gallery_cache_dir().join(format!("{photo_id}_{clean}"));
    if path.exists() && fs::metadata(&path).map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(path);
    }
    let (_, bytes, _) = send_http_binary_to_phone_hybrid(
        device,
        token,
        "GET",
        &format!("/photo-full?id={photo_id}"),
    )?;
    if bytes.is_empty() {
        return Err("Phone returned empty photo".into());
    }
    fs::write(&path, bytes).map_err(|e| format!("Cache write failed: {e}"))?;
    let dir = phone_gallery_cache_dir();
    let _ = crate::widgets::shelf::prune_cache_dir(&dir, 36, 40 * 1024 * 1024);
    Ok(path)
}

pub fn spawn_download_phone_photo(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    photo_id: u64,
    file_name: String,
    action: PhonePhotoAction,
    mailbox: PhonePhotoMailbox,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchPhonePhotoDl".into())
        .spawn(move || {
            let result = download_phone_photo_cached(&device, &token, photo_id, &file_name);
            if let Ok(mut g) = mailbox.lock() {
                *g = Some(PhonePhotoDownloadResult { action, result });
            }
            post_window_msg(hwnd_raw, WM_APP_PHONE_PHOTO_READY);
        })
        .ok();
}

pub fn spawn_reply_phone_notification(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    reply_key: String,
    reply_text: String,
    mailbox: PhoneReplyMailbox,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("MyNotchPhoneReply".into())
        .spawn(move || {
            let body = serde_json::json!({
                "reply_key": reply_key,
                "text": reply_text,
            })
            .to_string();
            let result = match send_http_to_phone_hybrid(
                &device,
                &token,
                "POST",
                "/reply-notification",
                "application/json",
                "",
                body.as_bytes(),
            ) {
                Ok((_, _, route)) => Ok(route.to_string()),
                Err(e) => Err(e),
            };
            if let Ok(mut g) = mailbox.lock() {
                *g = Some(PhoneReplyResult { result });
            }
            post_window_msg(hwnd_raw, WM_APP_PHONE_REPLY_DONE);
        })
        .ok();
}

pub fn spawn_dismiss_phone_notification(
    device: PairedPhoneDevice,
    token: String,
    sbn_key: String,
) {
    if sbn_key.trim().is_empty() {
        return;
    }
    std::thread::Builder::new()
        .name("MyNotchPhoneDismiss".into())
        .spawn(move || {
            let body = serde_json::json!({
                "sbn_key": sbn_key,
            })
            .to_string();
            let _ = send_http_to_phone_hybrid(
                &device,
                &token,
                "POST",
                "/dismiss-notification",
                "application/json",
                "",
                body.as_bytes(),
            );
        })
        .ok();
}

pub fn send_http_to_phone_hybrid(
    device: &PairedPhoneDevice,
    token: &str,
    method: &str,
    path_and_query: &str,
    content_type: &str,
    extra_headers: &str,
    body: &[u8],
) -> Result<(u16, String, &'static str), String> {
    let initial_mode = if peer_aes_gcm_v2_supported() {
        Some(EncProtocolVersion::V2)
    } else if peer_aes_gcm_supported() {
        Some(EncProtocolVersion::V1)
    } else {
        None
    };
    match send_http_to_phone_with_mode(
        device,
        token,
        method,
        path_and_query,
        content_type,
        extra_headers,
        body,
        initial_mode,
    ) {
        Ok(ok) => Ok(ok),
        Err(ref err)
            if initial_mode == Some(EncProtocolVersion::V2)
                && (err.contains("HTTP 400") || err.contains("invalid_enc_v2_headers")) =>
        {
            set_peer_aes_gcm_v2_supported(false);
            let fallback = if peer_aes_gcm_supported() {
                Some(EncProtocolVersion::V1)
            } else {
                None
            };
            send_http_to_phone_with_mode(
                device,
                token,
                method,
                path_and_query,
                content_type,
                extra_headers,
                body,
                fallback,
            )
        }
        Err(ref err) if initial_mode != Some(EncProtocolVersion::V2) && err.contains("HTTP 426") => {
            set_peer_aes_gcm_v2_supported(true);
            send_http_to_phone_with_mode(
                device,
                token,
                method,
                path_and_query,
                content_type,
                extra_headers,
                body,
                Some(EncProtocolVersion::V2),
            )
        }
        Err(ref err) if is_transient_http_or_socket_error(err) => {
            std::thread::sleep(Duration::from_millis(180));
            send_http_to_phone_with_mode(
                device,
                token,
                method,
                path_and_query,
                content_type,
                extra_headers,
                body,
                initial_mode,
            )
        }
        Err(e) => Err(e),
    }
}

fn send_http_to_phone_with_mode(
    device: &PairedPhoneDevice,
    token: &str,
    method: &str,
    path_and_query: &str,
    content_type: &str,
    extra_headers: &str,
    body: &[u8],
    mode: Option<EncProtocolVersion>,
) -> Result<(u16, String, &'static str), String> {
    connect_with_route_fallback(device, |mut stream, route_label, host_hdr| {
    let is_large = body.len() > 256 * 1024;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(if is_large { 30 } else { 10 })));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(if is_large { 35 } else { 15 })));
    let key = derive_aes256_key_from_token(token);
    let path_only = path_and_query.split_once('?').map(|(p, _)| p).unwrap_or(path_and_query);
    let (wire_ct_owned, enc_hdrs, send_ct): (Option<Vec<u8>>, String, &str) = match mode {
        Some(EncProtocolVersion::V2) => {
            let ts = current_unix_secs();
            let aad = build_aes_gcm_v2_aad(method, path_only, ts);
            match aes256_gcm_encrypt_with_aad(&key, body, Some(&aad)) {
                Ok((nonce, ct)) => (
                    if body.is_empty() { None } else { Some(ct) },
                    format!(
                        "X-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {}\r\nX-Nens-Ts: {ts}\r\n",
                        encode_nonce_b64(&nonce)
                    ),
                    if body.is_empty() { content_type } else { "application/octet-stream" },
                ),
                Err(_) => (None, String::new(), content_type),
            }
        }
        Some(EncProtocolVersion::V1) if !body.is_empty() => match aes256_gcm_encrypt(&key, body) {
            Ok((nonce, ct)) => (
                Some(ct),
                format!("X-Nens-Enc: aes256gcm\r\nX-Nens-Nonce: {}\r\n", encode_nonce_b64(&nonce)),
                "application/octet-stream",
            ),
            Err(_) => (None, String::new(), content_type),
        },
        _ => (None, String::new(), content_type),
    };
    let wire_body = wire_ct_owned.as_deref().unwrap_or(body);
    let hdr = format!(
        "{method} {path_and_query} HTTP/1.1\r\n\
         Host: {host_hdr}\r\n\
         Authorization: Bearer {token}\r\n\
         X-Pc-Name: {}\r\n\
         Content-Type: {send_ct}\r\n\
         Content-Length: {}\r\n\
         {enc_hdrs}{extra_headers}Connection: close\r\n\r\n",
        percent_encode_component(&detect_pc_name()),
        wire_body.len()
    );
    stream
        .write_all(hdr.as_bytes())
        .map_err(|e| format!("Send header failed ({route_label}): {e}"))?;
    if !wire_body.is_empty() {
        stream
            .write_all(wire_body)
            .map_err(|e| format!("Send body failed ({route_label}): {e}"))?;
    }
    let _ = stream.flush();
    let (hdr_txt, body_vec) = read_http_response_exact(&mut stream)
        .map_err(|e| format!("Read response failed ({route_label}): {e}"))?;
    let body_slice = body_vec.as_slice();
    let status_line = hdr_txt.lines().next().unwrap_or("");
    let code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let resp_body = if let Some(parsed) = parse_enc_headers_v2_from_block(&hdr_txt) {
        let aad = (parsed.version == EncProtocolVersion::V2)
            .then(|| build_aes_gcm_v2_aad(method, path_only, parsed.ts_secs.unwrap_or(0)));
        let plain = aes256_gcm_decrypt_with_aad(&key, &parsed.nonce, body_slice, aad.as_deref())
            .map_err(|e| format!("Decrypt response failed ({route_label}): {e}"))?;
        set_peer_aes_gcm_supported(true);
        if parsed.version == EncProtocolVersion::V2 {
            set_peer_aes_gcm_v2_supported(true);
        }
        String::from_utf8_lossy(&plain).into_owned()
    } else {
        String::from_utf8_lossy(body_slice).into_owned()
    };
    if resp_body.contains("\"enc_supported\":true") {
        set_peer_aes_gcm_supported(true);
    }
    if resp_body.contains("\"enc_v2_supported\":true") {
        set_peer_aes_gcm_v2_supported(true);
    }
    if resp_body.contains("\"stream_enc_supported\":true") {
        set_peer_stream_enc_supported(true);
    }
    if !(200..300).contains(&code) {
        return Err(format!("Phone HTTP {code} via {route_label}"));
    }
    Ok((code, resp_body, route_label))
    })
}

pub(super) fn spawn_phone_continuity_action(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    continuity_mailbox: PhoneContinuityMailbox,
    thread_name: &str,
    method: &'static str,
    path_and_query: String,
    content_type: &'static str,
    extra_headers: String,
    body: Vec<u8>,
    ok_title: String,
    err_prefix: &'static str,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::Builder::new()
        .name(thread_name.into())
        .spawn(move || {
            let ev = match send_http_to_phone_hybrid(
                &device,
                &token,
                method,
                &path_and_query,
                content_type,
                &extra_headers,
                &body,
            ) {
                Ok((_, _, route)) => {
                    logger::event(&format!("[continuity] {ok_title} via {route}"));
                    ContinuityEvent::StatusToast {
                        title: ok_title,
                        subtitle: format!("via {route}"),
                        is_error: false,
                    }
                }
                Err(e) => {
                    logger::warn(&format!("[continuity] {err_prefix}: {e}"));
                    ContinuityEvent::StatusToast {
                        title: err_prefix.to_string(),
                        subtitle: e,
                        is_error: true,
                    }
                }
            };
            push_continuity_event(&continuity_mailbox, hwnd_raw, ev);
        })
        .ok();
}

pub fn spawn_send_clipboard_text_to_phone(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    text: String,
    continuity_mailbox: PhoneContinuityMailbox,
    quiet_toast: bool,
) {
    let payload = serde_json::json!({
        "text": text,
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    if quiet_toast {
        std::thread::Builder::new()
            .name("MyNotchClipAutoSync".into())
            .spawn(move || {
                match send_http_to_phone_hybrid(
                    &device,
                    &token,
                    "POST",
                    "/clipboard",
                    "application/json",
                    "",
                    &payload,
                ) {
                    Ok((_, _, route)) => {
                        logger::event(&format!("[continuity] auto-synced clipboard text via {route}"));
                    }
                    Err(e) => {
                        logger::warn(&format!("[continuity] auto-sync clipboard text failed: {e}"));
                    }
                }
            })
            .ok();
        return;
    }
    let phone = device.phone_name.clone();
    spawn_phone_continuity_action(
        hwnd,
        device,
        token,
        continuity_mailbox,
        "MyNotchClipSend",
        "POST",
        "/clipboard".into(),
        "application/json",
        String::new(),
        payload,
        format!("Sent clipboard to {phone}"),
        "Clipboard sync failed",
    );
}


pub fn spawn_send_clipboard_image_to_phone(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    file_name: String,
    bytes: Vec<u8>,
    continuity_mailbox: PhoneContinuityMailbox,
    quiet_toast: bool,
) {
    let enc_name = percent_encode_component(&file_name);
    let path = format!("/clipboard?type=image&name={enc_name}");
    let mime = detect_clipboard_image_mime(&bytes);
    let extra = "X-Clipboard-Type: image\r\n".to_string();
    if quiet_toast {
        std::thread::Builder::new()
            .name("MyNotchClipImgAutoSync".into())
            .spawn(move || {
                match send_http_to_phone_hybrid(
                    &device,
                    &token,
                    "POST",
                    &path,
                    mime,
                    &extra,
                    &bytes,
                ) {
                    Ok((_, _, route)) => {
                        logger::event(&format!("[continuity] auto-synced clipboard image via {route}"));
                    }
                    Err(e) => {
                        logger::warn(&format!("[continuity] auto-sync clipboard image failed: {e}"));
                    }
                }
            })
            .ok();
        return;
    }
    let phone = device.phone_name.clone();
    spawn_phone_continuity_action(
        hwnd,
        device,
        token,
        continuity_mailbox,
        "MyNotchClipImgSend",
        "POST",
        path,
        mime,
        extra,
        bytes,
        format!("Sent image to {phone}"),
        "Image sync failed",
    );
}

pub fn spawn_open_url_on_phone(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    url: String,
    continuity_mailbox: PhoneContinuityMailbox,
) {
    let payload = serde_json::json!({
        "url": url,
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    let phone = device.phone_name.clone();
    spawn_phone_continuity_action(
        hwnd,
        device,
        token,
        continuity_mailbox,
        "MyNotchUrlHandoff",
        "POST",
        "/open-url".into(),
        "application/json",
        String::new(),
        payload,
        format!("Opened link on {phone}"),
        "Link handoff failed",
    );
}

pub fn spawn_request_continuity_camera(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    target_ai: bool,
    continuity_mailbox: PhoneContinuityMailbox,
) {
    let target = if target_ai { "ai" } else { "shelf" };
    let payload = serde_json::json!({
        "target": target,
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    let phone = device.phone_name.clone();
    spawn_phone_continuity_action(
        hwnd,
        device,
        token,
        continuity_mailbox,
        "MyNotchContCamera",
        "POST",
        "/continuity-camera".into(),
        "application/json",
        String::new(),
        payload,
        format!("Camera opened on {phone}"),
        "Continuity Camera failed",
    );
}

pub fn spawn_ring_phone(
    hwnd: HWND,
    device: PairedPhoneDevice,
    token: String,
    continuity_mailbox: PhoneContinuityMailbox,
) {
    let payload = serde_json::json!({
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    let phone = device.phone_name.clone();
    spawn_phone_continuity_action(
        hwnd,
        device,
        token,
        continuity_mailbox,
        "MyNotchRingPhone",
        "POST",
        "/ring".into(),
        "application/json",
        String::new(),
        payload,
        format!("Ringing {phone} (Find My Phone)"),
        "Find My Phone failed",
    );
}

pub fn spawn_sync_focus_dnd(
    device: PairedPhoneDevice,
    token: String,
    active: bool,
) {
    let payload = serde_json::json!({
        "active": active,
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    std::thread::Builder::new()
        .name("MyNotchFocusDndSync".into())
        .spawn(move || {
            let _ = send_http_to_phone_hybrid(
                &device,
                &token,
                "POST",
                "/dnd",
                "application/json",
                "",
                &payload,
            );
        })
        .ok();
}

pub fn spawn_sync_focus_state(
    device: PairedPhoneDevice,
    token: String,
    focus: RemoteFocusSnapshot,
    sync_dnd: Option<bool>,
) {
    let payload = serde_json::json!({
        "focus": focus,
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    std::thread::Builder::new()
        .name("MyNotchFocusStateSync".into())
        .spawn(move || {
            let _ = send_http_to_phone_hybrid(
                &device,
                &token,
                "POST",
                "/focus-sync",
                "application/json",
                "",
                &payload,
            );
            if let Some(dnd_active) = sync_dnd {
                let dnd_payload = serde_json::json!({
                    "active": dnd_active,
                    "pc_name": detect_pc_name(),
                })
                .to_string()
                .into_bytes();
                let _ = send_http_to_phone_hybrid(
                    &device,
                    &token,
                    "POST",
                    "/dnd",
                    "application/json",
                    "",
                    &dnd_payload,
                );
            }
        })
        .ok();
}

pub fn spawn_sync_notes_to_phone(
    device: PairedPhoneDevice,
    token: String,
    notes: super::notes::NotesResponsePayload,
) {
    let payload = serde_json::to_vec(&notes).unwrap_or_default();
    if payload.is_empty() {
        return;
    }
    std::thread::Builder::new()
        .name("MyNotchNotesSync".into())
        .spawn(move || {
            let _ = send_http_to_phone_hybrid(
                &device,
                &token,
                "POST",
                "/notes-sync",
                "application/json",
                "",
                &payload,
            );
        })
        .ok();
}

/// Sends a lightweight PC task/completion event (`transform`, `recording`, `focus`)
/// to Android `POST /pc-event` for clean mirror notifications.
pub fn spawn_send_pc_event_to_phone(
    device: PairedPhoneDevice,
    token: String,
    kind: &str,
    title: &str,
    body: &str,
) {
    let payload = serde_json::json!({
        "kind": kind,
        "title": title,
        "body": body,
        "pc_name": detect_pc_name(),
    })
    .to_string()
    .into_bytes();
    std::thread::Builder::new()
        .name("MyNotchPcEventSync".into())
        .spawn(move || {
            let _ = send_http_to_phone_hybrid(
                &device,
                &token,
                "POST",
                "/pc-event",
                "application/json",
                "",
                &payload,
            );
        })
        .ok();
}


pub fn launch_bluetooth_send(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("Selected file no longer exists on disk".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("fsquirt.exe")
            .arg("-send")
            .arg(path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Could not open Windows Bluetooth transfer: {e}"))?;
        logger::event(&format!(
            "[phone-drop] launched fsquirt.exe Bluetooth transfer for '{}'",
            path.display()
        ));
    }
    #[cfg(not(windows))]
    {
        return Err("Bluetooth send is only supported on Windows".into());
    }
    #[allow(unreachable_code)]
    Ok(())
}

pub(super) static LAST_SHARE_TOKEN: OnceLock<Mutex<Option<(isize, i64)>>> = OnceLock::new();

/// Invokes the native Windows Share dialog (`IDataTransferManagerInterop`) for the selected Shelf file.
pub fn launch_windows_share(hwnd: HWND, path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("Selected file no longer exists on disk".into());
    }
    if hwnd.0.is_null() {
        return Err("Window handle is invalid for Windows Share".into());
    }

    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw_str = canonical.to_string_lossy();
    let clean_path = raw_str
        .strip_prefix(r"\\?\")
        .unwrap_or(&raw_str)
        .to_string();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Shared File")
        .to_string();

    unsafe {
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
    }

    if !DataTransferManager::IsSupported().unwrap_or(false) {
        return Err("Windows Share Sheet is not supported in this session".into());
    }

    let interop: IDataTransferManagerInterop =
        windows_core::factory::<DataTransferManager, IDataTransferManagerInterop>()
            .map_err(|e| format!("DataTransferManager interop unavailable: {e}"))?;
    let dtm: DataTransferManager = unsafe { interop.GetForWindow(hwnd) }
        .map_err(|e| format!("GetForWindow failed for Share UI: {e}"))?;

    let token_slot = LAST_SHARE_TOKEN.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = token_slot.lock() {
        if let Some((prev_hwnd, prev_tok)) = guard.take() {
            if prev_hwnd == hwnd.0 as isize {
                let _ = dtm.RemoveDataRequested(prev_tok);
            }
        }
    }

    let path_for_handler = clean_path.clone();
    let name_for_handler = file_name.clone();
    let handler = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(
        move |_sender, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let request = args.Request()?;
            let deferral = request.GetDeferral()?;
            let p_str = path_for_handler.clone();
            let f_name = name_for_handler.clone();
            std::thread::Builder::new()
                .name("MyNotchWinShare".to_string())
                .spawn(move || {
                    unsafe {
                        let _ = RoInitialize(RO_INIT_MULTITHREADED);
                    }
                    let res = (|| -> windows_core::Result<()> {
                        let storage_file =
                            StorageFile::GetFileFromPathAsync(&HSTRING::from(p_str.as_str()))?
                                .join()?;
                        let item: IStorageItem = storage_file.cast()?;
                        let iterable = IIterable::<IStorageItem>::from(vec![Some(item)]);

                        let data = request.Data()?;
                        let props = data.Properties()?;
                        props.SetTitle(&HSTRING::from(f_name.as_str()))?;
                        props.SetDescription(&HSTRING::from("Shared from Nens Shelf"))?;
                        data.SetStorageItems(&iterable, true)?;
                        Ok(())
                    })();
                    if let Err(e) = res {
                        logger::error(&format!(
                            "[windows-share] failed preparing storage item: {e}"
                        ));
                    }
                    let _ = deferral.Complete();
                })
                .ok();
            Ok(())
        },
    );

    let tok = dtm
        .DataRequested(&handler)
        .map_err(|e| format!("Registering DataRequested failed: {e}"))?;
    if let Ok(mut guard) = token_slot.lock() {
        *guard = Some((hwnd.0 as isize, tok));
    }

    unsafe {
        let _ = SetForegroundWindow(hwnd);
        interop
            .ShowShareUIForWindow(hwnd)
            .map_err(|e| format!("ShowShareUIForWindow failed: {e}"))?;
    }
    logger::event(&format!(
        "[windows-share] opened Windows Share Sheet for '{}'",
        file_name
    ));
    Ok(())
}

