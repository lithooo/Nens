//! Lightweight RFC 6455 WebSocket support for Nens Companion (LAN, Tailscale, Cloudflare Tunnel).
//! Sends Ping keepalives every 18 seconds to prevent silent NAT/proxy idle drops,
//! answers client Pings with Pongs, and broadcasts real-time clipboard/status events.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::logger;

pub const WS_PING_INTERVAL: Duration = Duration::from_secs(18);
pub const WS_IDLE_DEAD_TIMEOUT: Duration = Duration::from_secs(50);

struct WsClientEntry {
    id: u64,
    tx: SyncSender<String>,
    alive: Arc<AtomicBool>,
}

static WS_NEXT_ID: AtomicU64 = AtomicU64::new(1);
static WS_CLIENTS: OnceLock<Mutex<Vec<WsClientEntry>>> = OnceLock::new();

fn ws_clients() -> &'static Mutex<Vec<WsClientEntry>> {
    WS_CLIENTS.get_or_init(|| Mutex::new(Vec::new()))
}

/// Broadcasts a JSON event envelope (`{"type": event_type, "payload": payload}`) to all
/// live WebSocket Companion clients, pruning disconnected entries automatically.
pub fn broadcast_ws_event(event_type: &str, payload: serde_json::Value) {
    let msg = serde_json::json!({
        "type": event_type,
        "payload": payload,
    })
    .to_string();
    let Ok(mut list) = ws_clients().lock() else {
        return;
    };
    list.retain(|entry| {
        if !entry.alive.load(Ordering::Relaxed) {
            return false;
        }
        match entry.tx.try_send(msg.clone()) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => true, // Keep alive; slow client will catch up
            Err(TrySendError::Disconnected(_)) => false,
        }
    });
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsFrame {
    Text(String),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close,
    Other,
}

/// Encodes an unmasked server-to-client RFC 6455 frame.
pub fn encode_ws_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | (opcode & 0x0F));
    let len = payload.len();
    if len <= 125 {
        out.push(len as u8);
    } else if len <= 65_535 {
        out.push(126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    out
}

/// Attempts to read a single client-to-server RFC 6455 frame.
/// Returns `Ok(None)` on read timeout / WouldBlock so the loop can pump outgoing events & pings.
fn read_ws_frame(stream: &mut TcpStream) -> std::io::Result<Option<WsFrame>> {
    let mut hdr = [0u8; 2];
    match stream.read(&mut hdr) {
        Ok(0) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "ws peer closed",
            ));
        }
        Ok(1) => {
            stream.read_exact(&mut hdr[1..2])?;
        }
        Ok(_) => {}
        Err(ref e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    }

    let opcode = hdr[0] & 0x0F;
    let masked = (hdr[1] & 0x80) != 0;
    let mut payload_len = (hdr[1] & 0x7F) as u64;
    if payload_len == 126 {
        let mut b = [0u8; 2];
        stream.read_exact(&mut b)?;
        payload_len = u16::from_be_bytes(b) as u64;
    } else if payload_len == 127 {
        let mut b = [0u8; 8];
        stream.read_exact(&mut b)?;
        payload_len = u64::from_be_bytes(b);
    }
    if payload_len > 1024 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "ws frame too large",
        ));
    }
    let mask_key = if masked {
        let mut m = [0u8; 4];
        stream.read_exact(&mut m)?;
        Some(m)
    } else {
        None
    };
    let mut data = vec![0u8; payload_len as usize];
    if !data.is_empty() {
        stream.read_exact(&mut data)?;
    }
    if let Some(m) = mask_key {
        for (i, b) in data.iter_mut().enumerate() {
            *b ^= m[i & 3];
        }
    }
    let frame = match opcode {
        0x1 => WsFrame::Text(String::from_utf8_lossy(&data).into_owned()),
        0x8 => WsFrame::Close,
        0x9 => WsFrame::Ping(data),
        0xA => WsFrame::Pong(data),
        _ => WsFrame::Other,
    };
    Ok(Some(frame))
}

pub(in crate::widgets::phone_drop) fn handle_websocket_connection(
    mut stream: TcpStream,
    sec_ws_key: &str,
    stop: Arc<AtomicBool>,
) {
    let accept = super::super::crypto::compute_websocket_accept_key(sec_ws_key);
    let handshake = format!(
        "HTTP/1.1 101 Switching Protocols\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if stream.write_all(handshake.as_bytes()).is_err() || stream.flush().is_err() {
        return;
    }

    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let hello = serde_json::json!({
        "type": "hello",
        "ok": true,
        "server": "Nens",
        "version": crate::widgets::update_checker::RUNNING_APP_VERSION,
        "ping_interval_secs": WS_PING_INTERVAL.as_secs(),
    })
    .to_string();
    if stream.write_all(&encode_ws_frame(0x1, hello.as_bytes())).is_err() {
        return;
    }
    let _ = stream.flush();

    let (tx, rx) = mpsc::sync_channel::<String>(64);
    let alive = Arc::new(AtomicBool::new(true));
    let client_id = WS_NEXT_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut list) = ws_clients().lock() {
        list.push(WsClientEntry {
            id: client_id,
            tx,
            alive: Arc::clone(&alive),
        });
    }
    logger::event(&format!("[phone-ws] client #{client_id} connected"));

    let mut last_ping_sent = Instant::now();
    let mut last_rx_activity = Instant::now();

    loop {
        if stop.load(Ordering::Relaxed) {
            let _ = stream.write_all(&encode_ws_frame(0x8, &[]));
            break;
        }

        // 1. Drain outbound broadcasts
        while let Ok(msg) = rx.try_recv() {
            if stream.write_all(&encode_ws_frame(0x1, msg.as_bytes())).is_err() {
                alive.store(false, Ordering::Relaxed);
                break;
            }
            let _ = stream.flush();
        }
        if !alive.load(Ordering::Relaxed) {
            break;
        }

        // 2. Periodic Ping keepalive (18s) for LAN/Tailscale/Cloudflare idle-timeout resilience
        if last_ping_sent.elapsed() >= WS_PING_INTERVAL {
            if stream.write_all(&encode_ws_frame(0x9, b"nens")).is_err() {
                break;
            }
            let _ = stream.flush();
            last_ping_sent = Instant::now();
        }
        if last_rx_activity.elapsed() >= WS_IDLE_DEAD_TIMEOUT {
            logger::event(&format!("[phone-ws] client #{client_id} timed out (no pong/rx)"));
            break;
        }

        // 3. Non-blocking-ish read (250ms timeout)
        match read_ws_frame(&mut stream) {
            Ok(Some(WsFrame::Ping(data))) => {
                last_rx_activity = Instant::now();
                if stream.write_all(&encode_ws_frame(0xA, &data)).is_err() {
                    break;
                }
                let _ = stream.flush();
            }
            Ok(Some(WsFrame::Pong(_))) => {
                last_rx_activity = Instant::now();
            }
            Ok(Some(WsFrame::Text(txt))) => {
                last_rx_activity = Instant::now();
                if txt.trim() == "ping" || txt.contains("\"type\":\"ping\"") {
                    let pong = serde_json::json!({
                        "type": "pong",
                        "ok": true,
                        "version": crate::widgets::update_checker::RUNNING_APP_VERSION,
                    })
                    .to_string();
                    if stream.write_all(&encode_ws_frame(0x1, pong.as_bytes())).is_err() {
                        break;
                    }
                    let _ = stream.flush();
                }
            }
            Ok(Some(WsFrame::Close)) => {
                let _ = stream.write_all(&encode_ws_frame(0x8, &[]));
                let _ = stream.flush();
                break;
            }
            Ok(Some(WsFrame::Other)) | Ok(None) => {}
            Err(_) => break,
        }
    }

    alive.store(false, Ordering::Relaxed);
    if let Ok(mut list) = ws_clients().lock() {
        list.retain(|e| e.id != client_id);
    }
    logger::event(&format!("[phone-ws] client #{client_id} disconnected"));
}
