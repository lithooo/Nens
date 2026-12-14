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

pub(super) static ACTIVE_CLOUDFLARE_URL: OnceLock<Mutex<String>> = OnceLock::new();
static CLOUDFLARE_RESTART_REQ: OnceLock<AtomicBool> = OnceLock::new();

fn cloudflare_restart_cell() -> &'static AtomicBool {
    CLOUDFLARE_RESTART_REQ.get_or_init(|| AtomicBool::new(false))
}

pub fn request_cloudflare_tunnel_restart() {
    cloudflare_restart_cell().store(true, Ordering::Release);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TunnelLaunchMode {
    Named { url: String, token: String },
    Quick { target_url: String },
}

pub(crate) fn resolve_tunnel_launch_mode(
    named_url: &str,
    dpapi_token: Option<&str>,
    port: u16,
) -> TunnelLaunchMode {
    let clean_url = crate::config::normalize_named_tunnel_url(named_url).unwrap_or_default();
    let clean_tok = dpapi_token.map(str::trim).filter(|t| !t.is_empty());
    if !clean_url.is_empty() {
        if let Some(tok) = clean_tok {
            return TunnelLaunchMode::Named {
                url: clean_url,
                token: tok.to_string(),
            };
        }
    }
    TunnelLaunchMode::Quick {
        target_url: format!("http://127.0.0.1:{port}"),
    }
}

pub(super) fn cloudflare_url_cell() -> &'static Mutex<String> {
    ACTIVE_CLOUDFLARE_URL.get_or_init(|| Mutex::new(String::new()))
}

pub fn current_cloudflare_tunnel_url() -> String {
    cloudflare_url_cell()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub(super) fn set_cloudflare_tunnel_url(url: &str) {
    if let Ok(mut g) = cloudflare_url_cell().lock() {
        *g = url.to_string();
    }
}

pub(super) fn resolve_cloudflared_binary() -> Option<PathBuf> {
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local_app).join("MyNotch").join("bin").join("cloudflared.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("cloudflared.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    Some(PathBuf::from("cloudflared"))
}

pub(super) fn extract_trycloudflare_url(line: &str) -> Option<String> {
    let idx = line.find("https://")?;
    let rest = &line[idx..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == ':' || c == '/'))
        .unwrap_or(rest.len());
    let candidate = rest[..end].trim_end_matches('/');
    if candidate.starts_with("https://") && candidate.ends_with(".trycloudflare.com") && candidate.len() <= 90 {
        Some(candidate.to_string())
    } else {
        None
    }
}

pub(super) fn push_pc_network_update(runtime: &Arc<Mutex<PhoneDaemonRuntime>>) {
    let Ok(snap) = runtime.lock().map(|g| g.clone()) else {
        return;
    };
    let Some(dev) = snap.paired_device else {
        return;
    };
    let token = snap.pair_token;
    let port = snap.listen_port;
    let tunnel_url = current_cloudflare_tunnel_url();
    let lan_ip = detect_lan_ip().unwrap_or_default();
    let tailscale_ip = detect_tailscale_ip().unwrap_or_default();
    std::thread::Builder::new()
        .name("MyNotchNetPush".into())
        .spawn(move || {
            let payload = serde_json::json!({
                "pc_name": detect_pc_name(),
                "pc_mac": detect_lan_mac().unwrap_or_default(),
                "lan_ip": lan_ip,
                "tailscale_ip": tailscale_ip,
                "port": port,
                "tunnel_url": tunnel_url,
            })
            .to_string();
            let _ = send_http_to_phone_hybrid(
                &dev,
                &token,
                "POST",
                "/pc-network-update",
                "application/json",
                "",
                payload.as_bytes(),
            );
        })
        .ok();
}

pub(super) fn run_cloudflare_tunnel_supervisor(
    port: u16,
    stop: Arc<AtomicBool>,
    enabled: Arc<AtomicBool>,
    child_slot: Arc<Mutex<Option<Child>>>,
    runtime: Arc<Mutex<PhoneDaemonRuntime>>,
) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    while !stop.load(Ordering::Relaxed) {
        if !enabled.load(Ordering::Relaxed) {
            set_cloudflare_tunnel_url("");
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        let Some(bin) = resolve_cloudflared_binary() else {
            std::thread::sleep(Duration::from_secs(5));
            continue;
        };
        let named_url = runtime
            .lock()
            .map(|g| g.named_tunnel_url.clone())
            .unwrap_or_default();
        let dpapi_token = crate::config::load_dpapi_cf_tunnel_token();
        let launch_mode = resolve_tunnel_launch_mode(&named_url, dpapi_token.as_deref(), port);
        let is_named_mode = matches!(launch_mode, TunnelLaunchMode::Named { .. });

        let spawned = match &launch_mode {
            TunnelLaunchMode::Named { token, .. } => Command::new(&bin)
                .args(["tunnel", "run", "--token", token])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn(),
            TunnelLaunchMode::Quick { target_url } => Command::new(&bin)
                .args([
                    "tunnel",
                    "--url",
                    target_url,
                    "--no-autoupdate",
                    "--protocol",
                    "http2",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn(),
        };

        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                logger::warn(&format!("[cloudflare] spawn failed ({}): {e}", bin.display()));
                std::thread::sleep(Duration::from_secs(8));
                continue;
            }
        };

        if let TunnelLaunchMode::Named { ref url, .. } = launch_mode {
            set_cloudflare_tunnel_url(url);
            push_pc_network_update(&runtime);
            logger::event(&format!("[cloudflare] named tunnel active: {url}"));
        }

        let stderr_pipe = child.stderr.take();
        let stdout_pipe = child.stdout.take();
        if let Ok(mut g) = child_slot.lock() {
            *g = Some(child);
        }

        // Watchdog for Windows network changes: kill stalled cloudflared cleanly so supervisor restarts it
        let child_done = Arc::new(AtomicBool::new(false));
        let watch_done = Arc::clone(&child_done);
        let watch_stop = Arc::clone(&stop);
        let watch_slot = Arc::clone(&child_slot);
        let restart_watcher = std::thread::spawn(move || {
            while !watch_done.load(Ordering::Relaxed) && !watch_stop.load(Ordering::Relaxed) {
                if cloudflare_restart_cell().swap(false, Ordering::AcqRel) {
                    if let Ok(mut g) = watch_slot.lock() {
                        if let Some(mut ch) = g.take() {
                            logger::event("[cloudflare] config/network changed — restarting tunnel");
                            let _ = ch.kill();
                            let _ = ch.wait();
                        }
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(450));
            }
        });

        let stop_out = Arc::clone(&stop);
        let en_out = Arc::clone(&enabled);
        let rt_out = Arc::clone(&runtime);
        let out_thread = stdout_pipe.map(|out| {
            std::thread::spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().map_while(Result::ok) {
                    if stop_out.load(Ordering::Relaxed) || !en_out.load(Ordering::Relaxed) {
                        break;
                    }
                    if !is_named_mode {
                        if let Some(u) = extract_trycloudflare_url(&line) {
                            set_cloudflare_tunnel_url(&u);
                            push_pc_network_update(&rt_out);
                            logger::event(&format!("[cloudflare] tunnel active: {u}"));
                        }
                    }
                }
            })
        });

        if let Some(err) = stderr_pipe {
            let reader = BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                if stop.load(Ordering::Relaxed) || !enabled.load(Ordering::Relaxed) {
                    break;
                }
                if !is_named_mode {
                    if let Some(u) = extract_trycloudflare_url(&line) {
                        set_cloudflare_tunnel_url(&u);
                        push_pc_network_update(&runtime);
                        logger::event(&format!("[cloudflare] tunnel active: {u}"));
                    }
                }
            }
        }

        child_done.store(true, Ordering::Release);
        let _ = restart_watcher.join();
        if let Some(h) = out_thread {
            let _ = h.join();
        }
        if let Ok(mut g) = child_slot.lock() {
            if let Some(mut ch) = g.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
        set_cloudflare_tunnel_url("");
        if !stop.load(Ordering::Relaxed) && enabled.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(4));
        }
    }
}

fn emit_udp_announce_broadcast(sock: &UdpSocket, port: u16, runtime: &Arc<Mutex<PhoneDaemonRuntime>>) {
    let actual_port = runtime.lock().map(|g| g.listen_port).unwrap_or(port);
    let lan_ip = detect_lan_ip().unwrap_or_default();
    let json = serde_json::json!({
        "pc_name": detect_pc_name(),
        "pc_mac": detect_lan_mac().unwrap_or_default(),
        "lan_ip": lan_ip,
        "tailscale_ip": detect_tailscale_ip().unwrap_or_default(),
        "port": actual_port,
        "tunnel_url": current_cloudflare_tunnel_url(),
        "enc_v2_supported": true,
        "stream_enc_supported": true,
    })
    .to_string();
    let msg = format!("MYNOTCH_ANNOUNCE {json}");
    let _ = sock.send_to(msg.as_bytes(), SocketAddrV4::new(Ipv4Addr::BROADCAST, port));
    if let Ok(ip) = lan_ip.parse::<Ipv4Addr>() {
        let oct = ip.octets();
        let directed = Ipv4Addr::new(oct[0], oct[1], oct[2], 255);
        if directed != Ipv4Addr::BROADCAST {
            let _ = sock.send_to(msg.as_bytes(), SocketAddrV4::new(directed, port));
        }
    }
}

pub(super) fn run_udp_discovery_beacon(port: u16, stop: Arc<AtomicBool>, runtime: Arc<Mutex<PhoneDaemonRuntime>>) {
    let Ok(sock) = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port)) else {
        return;
    };
    let _ = sock.set_broadcast(true);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));

    let mut last_lan_ip = detect_lan_ip().unwrap_or_default();
    let mut last_ip_check = Instant::now();
    emit_udp_announce_broadcast(&sock, port, &runtime);

    let mut buf = [0u8; 512];
    while !stop.load(Ordering::Relaxed) {
        if last_ip_check.elapsed() >= Duration::from_secs(5) {
            last_ip_check = Instant::now();
            let cur_ip = detect_lan_ip().unwrap_or_default();
            if cur_ip != last_lan_ip {
                last_lan_ip = cur_ip;
                request_cloudflare_tunnel_restart();
                emit_udp_announce_broadcast(&sock, port, &runtime);
                push_pc_network_update(&runtime);
            }
        }
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                let msg = std::str::from_utf8(&buf[..n]).unwrap_or("").trim();
                if msg.starts_with("MYNOTCH_DISCOVER") {
                    let actual_port = runtime.lock().map(|g| g.listen_port).unwrap_or(port);
                    let reply = serde_json::json!({
                        "pc_name": detect_pc_name(),
                        "pc_mac": detect_lan_mac().unwrap_or_default(),
                        "lan_ip": detect_lan_ip().unwrap_or_default(),
                        "tailscale_ip": detect_tailscale_ip().unwrap_or_default(),
                        "port": actual_port,
                        "tunnel_url": current_cloudflare_tunnel_url(),
                        "enc_v2_supported": true,
                        "stream_enc_supported": true,
                    })
                    .to_string();
                    let _ = sock.send_to(reply.as_bytes(), src);
                }
            }
            Err(ref e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
}


pub(super) fn classify_peer_route(peer_ip: IpAddr, paired_tailscale_ip: &str) -> PhoneConnectionRoute {
    match peer_ip {
        IpAddr::V4(v4) if is_tailscale_ipv4(v4) => PhoneConnectionRoute::Tailscale,
        IpAddr::V4(v4) if !paired_tailscale_ip.is_empty() && v4.to_string() == paired_tailscale_ip => {
            PhoneConnectionRoute::Tailscale
        }
        _ => PhoneConnectionRoute::LocalWifi,
    }
}


pub fn has_inbound_firewall_rule(port: u16) -> bool {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let port_s = port.to_string();
        for rule_name in ["name=Nens Phone Drop", "name=MyNotch Phone Drop"] {
            let Ok(out) = Command::new("netsh")
                .args(["advfirewall", "firewall", "show", "rule", rule_name])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
            else {
                continue;
            };
            if out.status.success() {
                let txt = String::from_utf8_lossy(&out.stdout);
                if txt.contains("Enabled:") && txt.contains("Yes") && txt.contains(&port_s) {
                    return true;
                }
            }
        }
        false
    }
    #[cfg(not(windows))]
    {
        let _ = port;
        true
    }
}

pub fn launch_add_firewall_rule(port: u16) -> Result<(), String> {
    #[cfg(windows)]
    {
        let args = format!(
            "/c netsh advfirewall firewall delete rule name=\"MyNotch Phone Drop\" >nul 2>&1 & \
             netsh advfirewall firewall delete rule name=\"MyNotch Phone Drop UDP\" >nul 2>&1 & \
             netsh advfirewall firewall delete rule name=\"Nens Phone Drop\" >nul 2>&1 & \
             netsh advfirewall firewall delete rule name=\"Nens Phone Drop UDP\" >nul 2>&1 & \
             netsh advfirewall firewall add rule name=\"Nens Phone Drop\" dir=in action=allow profile=domain,private,public protocol=TCP localport={port} & \
             netsh advfirewall firewall add rule name=\"Nens Phone Drop UDP\" dir=in action=allow profile=domain,private,public protocol=UDP localport={port}"
        );
        let op = HSTRING::from("runas");
        let file = HSTRING::from("cmd.exe");
        let params = HSTRING::from(args.as_str());
        let rc = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR(params.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (rc.0 as isize) <= 32 {
            return Err("Firewall elevation cancelled or denied".into());
        }
        logger::event(&format!("[phone-drop] requested Windows Firewall allow rule for port {port}"));
    }
    Ok(())
}


// =================================================================================================
// Network Adapter Enumeration (Wi-Fi/Ethernet LAN + Tailscale CGNAT 100.64.0.0/10)
// =================================================================================================

pub fn detect_pc_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Nens-PC".into())
}

pub(crate) fn is_virtual_or_vpn_adapter_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const BLOCKED: &[&str] = &[
        "vethernet",
        "hyper-v",
        "wsl",
        "virtualbox",
        "vmware",
        "vbox",
        "docker",
        "wireguard",
        "zerotier",
        "tailscale",
        "openvpn",
        "nordlynx",
        "proton",
        "cloudflare",
        "hamachi",
        "radmin",
        "loopback",
        "npcap",
        "bluetooth",
        "teredo",
        "6to4",
        "isatap",
        "pseudo",
        "tap-",
        "wintun",
        "tunnel",
        "vpn",
    ];
    BLOCKED.iter().any(|pat| lower.contains(pat))
}

pub(crate) fn is_tailscale_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

pub(super) fn is_usable_lan_ipv4(ip: Ipv4Addr) -> bool {
    if ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
    {
        return false;
    }
    let o = ip.octets();
    if is_tailscale_ipv4(ip) {
        return false;
    }
    if o[0] == 198 && (o[1] == 18 || o[1] == 19) {
        return false;
    }
    true
}

pub(super) fn score_lan_candidate(ip: Ipv4Addr, if_type: u32, friendly: &str, has_gateway: bool) -> i32 {
    let mut score = 0i32;
    if has_gateway {
        score += 35;
    }
    match if_type {
        71 => score += 45,
        6 => score += 35,
        _ => score += 5,
    }
    let lower = friendly.to_ascii_lowercase();
    if lower.contains("wi-fi") || lower.contains("wifi") || lower.contains("wlan") {
        score += 12;
    } else if lower.contains("ethernet") {
        score += 6;
    }
    let o = ip.octets();
    if o[0] == 192 && o[1] == 168 {
        score += 50;
    } else if o[0] == 10 {
        score += 40;
    } else if o[0] == 172 && (16..=31).contains(&o[1]) {
        score += 22;
    } else {
        score += 5;
    }
    score
}

pub(super) unsafe fn pwstr_to_string(p: windows_core::PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *p.0.add(len) != 0 && len < 512 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len))
}

pub(super) fn format_mac_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 6 {
        return None;
    }
    let six = &bytes[..6];
    if six.iter().all(|&b| b == 0) {
        return None;
    }
    Some(format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        six[0], six[1], six[2], six[3], six[4], six[5]
    ))
}

pub(super) fn scan_ipv4_adapters() -> (Option<String>, Option<String>, Option<String>) {
    let mut best_lan: Option<(i32, String, Option<String>)> = None;
    let mut best_ts: Option<(i32, String)> = None;
    let mut seen_ips: HashSet<Ipv4Addr> = HashSet::new();

    unsafe {
        let flags =
            GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut buf_len = 16_384u32;
        let mut buf: Vec<u8> = vec![0u8; buf_len as usize];
        for _ in 0..3 {
            let ret = GetAdaptersAddresses(
                AF_INET.0 as u32,
                flags,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut buf_len,
            );
            if ret == NO_ERROR.0 {
                let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
                while !cur.is_null() {
                    let ad = &*cur;
                    if ad.OperStatus == IfOperStatusUp && ad.IfType != 24 {
                        let friendly = pwstr_to_string(ad.FriendlyName);
                        let desc = pwstr_to_string(ad.Description);
                        let ts_named = friendly.to_ascii_lowercase().contains("tailscale")
                            || desc.to_ascii_lowercase().contains("tailscale");
                        let vpn_other = is_virtual_or_vpn_adapter_name(&friendly)
                            || is_virtual_or_vpn_adapter_name(&desc);
                        let has_gw = !ad.FirstGatewayAddress.is_null();
                        let mac_len = (ad.PhysicalAddressLength as usize).min(ad.PhysicalAddress.len());
                        let mac_opt = format_mac_bytes(&ad.PhysicalAddress[..mac_len]);

                        let mut ua = ad.FirstUnicastAddress;
                        while !ua.is_null() {
                            let ua_ref = &*ua;
                            let sa = ua_ref.Address.lpSockaddr;
                            if !sa.is_null() && (*sa).sa_family == AF_INET {
                                let sa_in = &*(sa as *const SOCKADDR_IN);
                                let bytes = sa_in.sin_addr.S_un.S_addr.to_ne_bytes();
                                let ipv4 = Ipv4Addr::from(bytes);
                                if seen_ips.insert(ipv4) {
                                    if is_tailscale_ipv4(ipv4) {
                                        let sc = if ts_named { 100 } else { 40 };
                                        if best_ts.as_ref().map_or(true, |(b, _)| sc > *b) {
                                            best_ts = Some((sc, ipv4.to_string()));
                                        }
                                    } else if ad.IfType != 131
                                        && !vpn_other
                                        && is_usable_lan_ipv4(ipv4)
                                    {
                                        let sc = score_lan_candidate(
                                            ipv4,
                                            ad.IfType,
                                            &friendly,
                                            has_gw,
                                        );
                                        if best_lan.as_ref().map_or(true, |(b, _, _)| sc > *b) {
                                            best_lan = Some((sc, ipv4.to_string(), mac_opt.clone()));
                                        }
                                    }
                                }
                            }
                            ua = ua_ref.Next;
                        }
                    }
                    cur = ad.Next;
                }
                break;
            } else if ret == ERROR_BUFFER_OVERFLOW.0 && buf_len <= 1024 * 1024 {
                buf.resize(buf_len as usize, 0);
            } else {
                break;
            }
        }
    }

    let lan_mac = best_lan.as_ref().and_then(|(_, _, m)| m.clone());
    let lan = best_lan.map(|(_, ip, _)| ip).or_else(|| {
        let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
        sock.connect("8.8.8.8:80").ok()?;
        match sock.local_addr().ok()?.ip() {
            IpAddr::V4(v4) if is_usable_lan_ipv4(v4) => Some(v4.to_string()),
            _ => None,
        }
    });
    let ts = best_ts.map(|(_, ip)| ip);
    (lan, ts, lan_mac)
}

pub fn detect_lan_ip() -> Option<String> {
    scan_ipv4_adapters().0
}

pub fn detect_tailscale_ip() -> Option<String> {
    scan_ipv4_adapters().1
}

pub fn detect_lan_mac() -> Option<String> {
    scan_ipv4_adapters().2
}

