#![allow(unused_imports, dead_code)]
use std::collections::{HashMap, HashSet};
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingQrPayload {
    pub pc_name: String,
    #[serde(default)]
    pub pc_mac: String,
    pub lan_ip: String,
    pub tailscale_ip: String,
    pub port: u16,
    pub token: String,
    #[serde(default)]
    pub tunnel_url: String,
}

pub fn build_pairing_qr_payload(cfg: &PhoneDropConfig) -> (String, Option<Vec<Vec<bool>>>) {
    let payload = PairingQrPayload {
        pc_name: detect_pc_name(),
        pc_mac: detect_lan_mac().unwrap_or_default(),
        lan_ip: detect_lan_ip().unwrap_or_default(),
        tailscale_ip: detect_tailscale_ip().unwrap_or_default(),
        port: cfg.listen_port,
        token: cfg.pair_token.clone(),
        tunnel_url: current_cloudflare_tunnel_url(),
    };
    let json = serde_json::to_string(&payload).unwrap_or_default();
    let qr = encode_qr(&json);
    (json, qr)
}

pub(super) fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.is_empty() || ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn looks_like_binary_clipboard_garbage(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if s.contains('\0') {
        return true;
    }
    let trimmed = s.trim_start();
    if trimmed.starts_with("\u{FFFD}PNG")
        || trimmed.starts_with("\u{FFFD}\u{FFFD}\u{FFFD}")
        || trimmed.starts_with("GIF87a")
        || trimmed.starts_with("GIF89a")
        || s.as_bytes().starts_with(b"\x89PNG")
        || s.as_bytes().starts_with(b"\xFF\xD8\xFF")
    {
        return true;
    }
    let mut total = 0usize;
    let mut bad = 0usize;
    for ch in s.chars().take(128) {
        total += 1;
        if ch == '\u{FFFD}' || ((ch as u32) < 0x20 && ch != '\r' && ch != '\n' && ch != '\t') {
            bad += 1;
        }
    }
    total >= 4 && bad * 8 > total
}

pub struct StreamingSha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bytes: u64,
}

impl StreamingSha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    pub fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bytes: 0,
        }
    }

    fn compress(h: &mut [u32; 8], chunk: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(Self::K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.h, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block: &[u8; 64] = data[..64].try_into().unwrap();
            Self::compress(&mut self.h, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_bytes.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            Self::compress(&mut self.h, &block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.h, &block);
        let mut out = [0u8; 32];
        for (i, word) in self.h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    pub fn finalize_hex(self) -> String {
        let digest = self.finalize();
        let mut out = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "{b:02x}");
        }
        out
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = StreamingSha256::new();
    hasher.update(data);
    hasher.finalize_hex()
}

pub fn clipboard_fingerprint_sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = StreamingSha256::new();
    hasher.update(data);
    hasher.finalize()
}

pub fn detect_clipboard_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\xFF\xD8\xFF") {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/png"
    }
}


pub(super) fn generate_short_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(987654321);
    let pid = std::process::id() as u64;
    let mut v = nanos ^ (pid.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    const ALPHA: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut s = String::with_capacity(8);
    for _ in 0..8 {
        v = v.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        s.push(ALPHA[((v >> 32) as usize) % ALPHA.len()] as char);
    }
    s
}

// =================================================================================================
// Standard ISO/IEC 18004 QR Code Encoder (`qrcode` crate)
// =================================================================================================

pub fn encode_qr(text: &str) -> Option<Vec<Vec<bool>>> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::L).ok()?;
    let n = code.width();
    let colors = code.into_colors();
    let mut grid = Vec::with_capacity(n);
    for r in 0..n {
        let mut row = Vec::with_capacity(n);
        for c in 0..n {
            row.push(colors[r * n + c] == qrcode::Color::Dark);
        }
        grid.push(row);
    }
    Some(grid)
}

// =================================================================================================
// Authenticated LAN AES-256-GCM Payload Encryption (Windows CNG BCrypt + SHA-256 key derivation)
// =================================================================================================

static PEER_AES_GCM_SUPPORTED: AtomicBool = AtomicBool::new(false);
static PEER_AES_GCM_V2_SUPPORTED: AtomicBool = AtomicBool::new(true);
static PEER_STREAM_ENC_SUPPORTED: AtomicBool = AtomicBool::new(false);

pub const STREAM_ENC_HEADER_VALUE: &str = "aes256gcm-chunked";
const CHUNKED_STREAM_MAX_FRAME_BYTES: usize = 512 * 1024;

pub fn set_peer_aes_gcm_supported(v: bool) {
    PEER_AES_GCM_SUPPORTED.store(v, Ordering::Relaxed);
}

pub fn peer_aes_gcm_supported() -> bool {
    PEER_AES_GCM_SUPPORTED.load(Ordering::Relaxed)
}

pub fn set_peer_aes_gcm_v2_supported(v: bool) {
    PEER_AES_GCM_V2_SUPPORTED.store(v, Ordering::Relaxed);
    if v {
        PEER_AES_GCM_SUPPORTED.store(true, Ordering::Relaxed);
    }
}

pub fn peer_aes_gcm_v2_supported() -> bool {
    PEER_AES_GCM_V2_SUPPORTED.load(Ordering::Relaxed)
}

pub fn set_peer_stream_enc_supported(v: bool) {
    PEER_STREAM_ENC_SUPPORTED.store(v, Ordering::Relaxed);
}

pub fn peer_stream_enc_supported() -> bool {
    PEER_STREAM_ENC_SUPPORTED.load(Ordering::Relaxed)
}

pub fn header_requests_chunked_stream_enc(header_block: &str) -> bool {
    for line in header_block.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("x-nens-stream-enc")
                && v.trim().eq_ignore_ascii_case(STREAM_ENC_HEADER_VALUE)
            {
                return true;
            }
        }
    }
    false
}

/// Computes exact total wire byte length for `aes256gcm-chunked` encoding of `plain_len` bytes
/// using fixed `max_chunk_bytes` plaintext chunks plus the 4-byte `0u32` EOF sentinel.
pub fn compute_chunked_aes_gcm_encoded_len(plain_len: u64, max_chunk_bytes: usize) -> u64 {
    let chunk = max_chunk_bytes.max(1) as u64;
    let full_chunks = plain_len / chunk;
    let rem = plain_len % chunk;
    let frame_overhead = 4 + 12 + 16; // u32 BE length + 12B nonce + 16B GCM tag
    let mut total = full_chunks * (chunk + frame_overhead);
    if rem > 0 {
        total += rem + frame_overhead;
    }
    total + 4 // 0u32 EOF sentinel
}

/// Writes one chunked AES-256-GCM frame: `[u32 BE frame_len][12B nonce][ciphertext + 16B tag]`.
pub fn write_chunked_aes_gcm_frame<W: std::io::Write>(
    writer: &mut W,
    key: &[u8; 32],
    plaintext: &[u8],
) -> Result<(), String> {
    if plaintext.is_empty() {
        return Ok(());
    }
    let (nonce, ct) = aes256_gcm_encrypt(key, plaintext)?;
    let frame_len = u32::try_from(12usize + ct.len())
        .map_err(|_| "chunked stream frame too large".to_string())?;
    writer
        .write_all(&frame_len.to_be_bytes())
        .map_err(|e| format!("chunked stream write len failed: {e}"))?;
    writer
        .write_all(&nonce)
        .map_err(|e| format!("chunked stream write nonce failed: {e}"))?;
    writer
        .write_all(&ct)
        .map_err(|e| format!("chunked stream write payload failed: {e}"))?;
    Ok(())
}

/// Writes the 4-byte `0u32` EOF sentinel for an `aes256gcm-chunked` stream.
pub fn write_chunked_aes_gcm_eof<W: std::io::Write>(writer: &mut W) -> Result<(), String> {
    writer
        .write_all(&0u32.to_be_bytes())
        .map_err(|e| format!("chunked stream write eof failed: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("chunked stream flush eof failed: {e}"))?;
    Ok(())
}

/// Reads and decrypts the next chunked AES-256-GCM frame, returning `Ok(None)` on `0u32` EOF sentinel.
pub fn read_chunked_aes_gcm_frame<R: std::io::Read + ?Sized>(
    reader: &mut R,
    key: &[u8; 32],
) -> Result<Option<Vec<u8>>, String> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .map_err(|e| format!("chunked stream read len failed: {e}"))?;
    let frame_len = u32::from_be_bytes(len_buf) as usize;
    if frame_len == 0 {
        return Ok(None);
    }
    if !(28..=CHUNKED_STREAM_MAX_FRAME_BYTES).contains(&frame_len) {
        return Err(format!("invalid chunked stream frame length: {frame_len}"));
    }
    let mut frame = vec![0u8; frame_len];
    reader
        .read_exact(&mut frame)
        .map_err(|e| format!("chunked stream read frame failed: {e}"))?;
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&frame[..12]);
    let plain = aes256_gcm_decrypt(key, &nonce, &frame[12..])?;
    Ok(Some(plain))
}

pub fn derive_aes256_key_from_token(token: &str) -> [u8; 32] {
    clipboard_fingerprint_sha256(token.as_bytes())
}

pub fn encode_nonce_b64(nonce: &[u8; 12]) -> String {
    crate::util::base64::encode(nonce)
}

pub fn decode_nonce_12(b64: &str) -> Option<[u8; 12]> {
    let bytes = crate::util::base64::decode(b64.trim())?;
    if bytes.len() != 12 {
        return None;
    }
    let mut out = [0u8; 12];
    out.copy_from_slice(&bytes);
    Some(out)
}

pub const REPLAY_WINDOW_SECS: i64 = 30;
const REPLAY_CACHE_TTL: Duration = Duration::from_secs(60);
const REPLAY_CACHE_MAX_ENTRIES: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncProtocolVersion {
    V1,
    V2,
}

#[derive(Debug, Clone)]
pub struct ParsedEncHeaders {
    pub version: EncProtocolVersion,
    pub nonce: [u8; 12],
    pub ts_secs: Option<i64>,
}

pub fn current_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn build_aes_gcm_v2_aad(method: &str, path_only: &str, ts_secs: i64) -> Vec<u8> {
    format!("{} {}|{}", method.to_ascii_uppercase(), path_only, ts_secs).into_bytes()
}

fn replay_cache_map() -> &'static Mutex<HashMap<[u8; 12], Instant>> {
    static CACHE: OnceLock<Mutex<HashMap<[u8; 12], Instant>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(64)))
}

pub fn clear_replay_cache() {
    if let Ok(mut g) = replay_cache_map().lock() {
        g.clear();
    }
}

pub fn validate_and_record_v2_replay(
    nonce: &[u8; 12],
    ts_secs: i64,
    now_secs: i64,
) -> Result<(), &'static str> {
    if (now_secs - ts_secs).abs() > REPLAY_WINDOW_SECS {
        return Err("timestamp_out_of_window");
    }
    let now_inst = Instant::now();
    let mut guard = replay_cache_map().lock().unwrap_or_else(|e| e.into_inner());
    guard.retain(|_, seen| now_inst.saturating_duration_since(*seen) <= REPLAY_CACHE_TTL);
    if guard.contains_key(nonce) {
        return Err("nonce_replayed");
    }
    if guard.len() >= REPLAY_CACHE_MAX_ENTRIES {
        if let Some(oldest_k) = guard.iter().min_by_key(|(_, &t)| t).map(|(k, _)| *k) {
            guard.remove(&oldest_k);
        }
    }
    guard.insert(*nonce, now_inst);
    Ok(())
}

pub fn header_declares_enc_v2(header_block: &str) -> bool {
    for line in header_block.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("x-nens-enc")
                && v.trim().eq_ignore_ascii_case("aes256gcm-v2")
            {
                return true;
            }
        }
    }
    false
}

/// Parses a Unix seconds timestamp from `X-Nens-Ts` or `X-Nens-Timestamp` header.
pub fn parse_header_timestamp(header_block: &str) -> Option<i64> {
    let mut ts_primary: Option<i64> = None;
    let mut ts_alias: Option<i64> = None;
    for line in header_block.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            if kl == "x-nens-ts" {
                ts_primary = v.trim().parse::<i64>().ok();
            } else if kl == "x-nens-timestamp" {
                ts_alias = v.trim().parse::<i64>().ok();
            }
        }
    }
    ts_primary.or(ts_alias)
}

pub fn parse_enc_headers_v2_from_block(header_block: &str) -> Option<ParsedEncHeaders> {
    let mut version: Option<EncProtocolVersion> = None;
    let mut nonce = None;
    let mut ts_secs: Option<i64> = None;
    for line in header_block.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if kl == "x-nens-enc" {
                if val.eq_ignore_ascii_case("aes256gcm-v2") {
                    version = Some(EncProtocolVersion::V2);
                } else if val.eq_ignore_ascii_case("aes256gcm") {
                    version = Some(EncProtocolVersion::V1);
                }
            } else if kl == "x-nens-nonce" {
                nonce = decode_nonce_12(val);
            } else if kl == "x-nens-ts" || (kl == "x-nens-timestamp" && ts_secs.is_none()) {
                ts_secs = val.parse::<i64>().ok();
            }
        }
    }
    match (version, nonce) {
        (Some(EncProtocolVersion::V2), Some(n)) => Some(ParsedEncHeaders {
            version: EncProtocolVersion::V2,
            nonce: n,
            ts_secs: Some(ts_secs?),
        }),
        (Some(EncProtocolVersion::V1), Some(n)) => Some(ParsedEncHeaders {
            version: EncProtocolVersion::V1,
            nonce: n,
            ts_secs,
        }),
        _ => None,
    }
}

pub fn parse_enc_headers_from_block(header_block: &str) -> Option<[u8; 12]> {
    parse_enc_headers_v2_from_block(header_block)
        .filter(|p| p.version == EncProtocolVersion::V1)
        .map(|p| p.nonce)
}

struct CachedAesGcmAlg(windows::Win32::Security::Cryptography::BCRYPT_ALG_HANDLE);
unsafe impl Send for CachedAesGcmAlg {}
unsafe impl Sync for CachedAesGcmAlg {}

fn cached_aes_gcm_alg(
) -> Result<windows::Win32::Security::Cryptography::BCRYPT_ALG_HANDLE, String> {
    use std::sync::OnceLock;
    use windows::Win32::Security::Cryptography::{
        BCryptOpenAlgorithmProvider, BCryptSetProperty, BCRYPT_AES_ALGORITHM,
        BCRYPT_ALG_HANDLE, BCRYPT_CHAINING_MODE, BCRYPT_CHAIN_MODE_GCM,
        BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
    };

    static ALG: OnceLock<Result<CachedAesGcmAlg, String>> = OnceLock::new();
    let res = ALG.get_or_init(|| unsafe {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        let st_alg = BCryptOpenAlgorithmProvider(
            &mut alg,
            BCRYPT_AES_ALGORITHM,
            None,
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        );
        if st_alg.is_err() {
            return Err(format!("BCryptOpenAlgorithmProvider failed: {:?}", st_alg));
        }
        let mode_bytes: Vec<u8> = BCRYPT_CHAIN_MODE_GCM
            .as_wide()
            .iter()
            .chain(std::iter::once(&0))
            .flat_map(|w| w.to_le_bytes())
            .collect();
        let st_mode = BCryptSetProperty(alg.into(), BCRYPT_CHAINING_MODE, &mode_bytes, 0);
        if st_mode.is_err() {
            let _ = windows::Win32::Security::Cryptography::BCryptCloseAlgorithmProvider(alg, 0);
            return Err(format!("BCryptSetProperty(GCM) failed: {:?}", st_mode));
        }
        Ok(CachedAesGcmAlg(alg))
    });
    match res {
        Ok(h) => Ok(h.0),
        Err(e) => Err(e.clone()),
    }
}

pub fn aes256_gcm_encrypt(key: &[u8; 32], plaintext: &[u8]) -> Result<([u8; 12], Vec<u8>), String> {
    aes256_gcm_encrypt_with_aad(key, plaintext, None)
}

pub fn aes256_gcm_encrypt_with_aad(
    key: &[u8; 32],
    plaintext: &[u8],
    aad: Option<&[u8]>,
) -> Result<([u8; 12], Vec<u8>), String> {
    use windows::Win32::Security::Cryptography::{
        BCryptDestroyKey, BCryptEncrypt, BCryptGenRandom, BCryptGenerateSymmetricKey,
        BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
        BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };

    unsafe {
        let mut nonce = [0u8; 12];
        let st_rng = BCryptGenRandom(None, &mut nonce, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
        if st_rng.is_err() {
            return Err(format!("BCryptGenRandom failed: {:?}", st_rng));
        }

        let alg = cached_aes_gcm_alg()?;

        let mut hkey = BCRYPT_KEY_HANDLE::default();
        let st_key = BCryptGenerateSymmetricKey(alg, &mut hkey, None, key, 0);
        if st_key.is_err() {
            return Err(format!("BCryptGenerateSymmetricKey failed: {:?}", st_key));
        }
        struct KeyGuard(BCRYPT_KEY_HANDLE);
        impl Drop for KeyGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = BCryptDestroyKey(self.0);
                }
            }
        }
        let _kg = KeyGuard(hkey);

        let mut tag = [0u8; 16];
        let (pb_auth, cb_auth) = match aad {
            Some(a) if !a.is_empty() => (a.as_ptr() as *mut u8, a.len() as u32),
            _ => (std::ptr::null_mut(), 0),
        };
        let mut auth_info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: nonce.as_mut_ptr(),
            cbNonce: nonce.len() as u32,
            pbAuthData: pb_auth,
            cbAuthData: cb_auth,
            pbTag: tag.as_mut_ptr(),
            cbTag: tag.len() as u32,
            ..Default::default()
        };
        let mut cipher = vec![0u8; plaintext.len()];
        let mut written = 0u32;
        let pt_arg = if plaintext.is_empty() { None } else { Some(plaintext) };
        let ct_arg = if cipher.is_empty() { None } else { Some(cipher.as_mut_slice()) };
        let st_enc = BCryptEncrypt(
            hkey,
            pt_arg,
            Some(&mut auth_info as *mut _ as *mut _),
            None,
            ct_arg,
            &mut written,
            BCRYPT_FLAGS(0),
        );
        if st_enc.is_err() {
            return Err(format!("BCryptEncrypt AES-GCM failed: {:?}", st_enc));
        }
        cipher.truncate(written as usize);
        cipher.extend_from_slice(&tag);
        Ok((nonce, cipher))
    }
}

pub fn aes256_gcm_decrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    ciphertext_and_tag: &[u8],
) -> Result<Vec<u8>, String> {
    aes256_gcm_decrypt_with_aad(key, nonce, ciphertext_and_tag, None)
}

pub fn aes256_gcm_decrypt_with_aad(
    key: &[u8; 32],
    nonce: &[u8; 12],
    ciphertext_and_tag: &[u8],
    aad: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    use windows::Win32::Security::Cryptography::{
        BCryptDecrypt, BCryptDestroyKey, BCryptGenerateSymmetricKey,
        BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
        BCRYPT_FLAGS, BCRYPT_KEY_HANDLE,
    };

    if ciphertext_and_tag.len() < 16 {
        return Err("Ciphertext too short for AES-GCM tag".into());
    }
    let split = ciphertext_and_tag.len() - 16;
    let ct = &ciphertext_and_tag[..split];
    let mut tag = [0u8; 16];
    tag.copy_from_slice(&ciphertext_and_tag[split..]);
    let mut nonce_mut = *nonce;

    unsafe {
        let alg = cached_aes_gcm_alg()?;

        let mut hkey = BCRYPT_KEY_HANDLE::default();
        let st_key = BCryptGenerateSymmetricKey(alg, &mut hkey, None, key, 0);
        if st_key.is_err() {
            return Err(format!("BCryptGenerateSymmetricKey failed: {:?}", st_key));
        }
        struct KeyGuard(BCRYPT_KEY_HANDLE);
        impl Drop for KeyGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = BCryptDestroyKey(self.0);
                }
            }
        }
        let _kg = KeyGuard(hkey);

        let (pb_auth, cb_auth) = match aad {
            Some(a) if !a.is_empty() => (a.as_ptr() as *mut u8, a.len() as u32),
            _ => (std::ptr::null_mut(), 0),
        };
        let mut auth_info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: nonce_mut.as_mut_ptr(),
            cbNonce: nonce_mut.len() as u32,
            pbAuthData: pb_auth,
            cbAuthData: cb_auth,
            pbTag: tag.as_mut_ptr(),
            cbTag: tag.len() as u32,
            ..Default::default()
        };
        let mut plain = vec![0u8; ct.len()];
        let mut written = 0u32;
        let ct_arg = if ct.is_empty() { None } else { Some(ct) };
        let pt_arg = if plain.is_empty() { None } else { Some(plain.as_mut_slice()) };
        let st_dec = BCryptDecrypt(
            hkey,
            ct_arg,
            Some(&mut auth_info as *mut _ as *mut _),
            None,
            pt_arg,
            &mut written,
            BCRYPT_FLAGS(0),
        );
        if st_dec.is_err() {
            return Err(format!("AES-GCM authentication failed: {:?}", st_dec));
        }
        plain.truncate(written as usize);
        Ok(plain)
    }
}

/// Pure-Rust RFC 3174 SHA-1 digest used exclusively for RFC 6455 WebSocket `Sec-WebSocket-Accept`.
pub fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in padded.chunks_exact(64) {
        for i in 0..16 {
            let j = i * 4;
            w[i] = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDCu32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

/// Computes the RFC 6455 `Sec-WebSocket-Accept` handshake response header value.
pub fn compute_websocket_accept_key(client_key: &str) -> String {
    const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    let mut input = String::with_capacity(client_key.len() + WS_GUID.len());
    input.push_str(client_key.trim());
    input.push_str(WS_GUID);
    let digest = sha1_digest(input.as_bytes());
    crate::util::base64::encode(&digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes256_gcm_roundtrip_and_tamper_detection() {
        let key = derive_aes256_key_from_token("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
        let msg = b"{\"ok\":true,\"hello\":\"nens_aes_gcm\"}";
        let (nonce, mut ct) = aes256_gcm_encrypt(&key, msg).expect("encrypt");
        let b64 = encode_nonce_b64(&nonce);
        let decoded_nonce = decode_nonce_12(&b64).expect("nonce decode");
        assert_eq!(nonce, decoded_nonce);

        let dec = aes256_gcm_decrypt(&key, &decoded_nonce, &ct).expect("decrypt");
        assert_eq!(dec, msg);

        ct[0] ^= 0xFF;
        assert!(aes256_gcm_decrypt(&key, &decoded_nonce, &ct).is_err());

        let (e_nonce, e_ct) = aes256_gcm_encrypt(&key, b"").expect("empty encrypt");
        let e_dec = aes256_gcm_decrypt(&key, &e_nonce, &e_ct).expect("empty decrypt");
        assert!(e_dec.is_empty());
    }

    #[test]
    fn aes256_gcm_v2_aad_roundtrip_and_tamper_detection() {
        let key = derive_aes256_key_from_token("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
        let ts = 1_750_000_000;
        let aad = build_aes_gcm_v2_aad("POST", "/remote/action", ts);
        let msg = br#"{"action":"play_pause"}"#;
        let (nonce, ct) = aes256_gcm_encrypt_with_aad(&key, msg, Some(&aad)).expect("encrypt v2");
        let dec = aes256_gcm_decrypt_with_aad(&key, &nonce, &ct, Some(&aad)).expect("decrypt v2");
        assert_eq!(dec, msg);

        // Wrong method/path/timestamp AAD must fail authentication
        let bad_path_aad = build_aes_gcm_v2_aad("POST", "/remote/shutdown", ts);
        assert!(aes256_gcm_decrypt_with_aad(&key, &nonce, &ct, Some(&bad_path_aad)).is_err());
        let bad_ts_aad = build_aes_gcm_v2_aad("POST", "/remote/action", ts + 1);
        assert!(aes256_gcm_decrypt_with_aad(&key, &nonce, &ct, Some(&bad_ts_aad)).is_err());
        assert!(aes256_gcm_decrypt_with_aad(&key, &nonce, &ct, None).is_err());

        // Header parser accepts v2 cleanly
        let hdr = format!(
            "GET /ping HTTP/1.1\r\nX-Nens-Enc: aes256gcm-v2\r\nX-Nens-Nonce: {}\r\nX-Nens-Ts: {ts}\r\n\r\n",
            encode_nonce_b64(&nonce)
        );
        let parsed = parse_enc_headers_v2_from_block(&hdr).expect("parse v2");
        assert_eq!(parsed.version, EncProtocolVersion::V2);
        assert_eq!(parsed.ts_secs, Some(ts));
        assert_eq!(parsed.nonce, nonce);
    }

    #[test]
    fn nonce_replay_cache_enforces_window_and_uniqueness() {
        let now = 2_000_000_000;
        let n1 = [0xA7, 0x5B, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA];
        assert!(validate_and_record_v2_replay(&n1, now - 10, now).is_ok());
        assert_eq!(
            validate_and_record_v2_replay(&n1, now - 10, now),
            Err("nonce_replayed")
        );

        let n2 = [8u8; 12];
        assert_eq!(
            validate_and_record_v2_replay(&n2, now - 35, now),
            Err("timestamp_out_of_window")
        );
        assert_eq!(
            validate_and_record_v2_replay(&n2, now + 35, now),
            Err("timestamp_out_of_window")
        );
    }

    #[test]
    fn chunked_aes_gcm_stream_roundtrip_and_tamper_detection() {
        let key = derive_aes256_key_from_token("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
        let chunk_a = vec![0x42u8; 70_000];
        let chunk_b = b"tail-segment-my-notch-stream".to_vec();

        let mut wire = Vec::new();
        write_chunked_aes_gcm_frame(&mut wire, &key, &chunk_a).expect("write frame 1");
        write_chunked_aes_gcm_frame(&mut wire, &key, &chunk_b).expect("write frame 2");
        write_chunked_aes_gcm_eof(&mut wire).expect("write eof");

        let mut cursor = std::io::Cursor::new(&wire);
        let dec_a = read_chunked_aes_gcm_frame(&mut cursor, &key)
            .expect("read frame 1")
            .expect("frame 1 present");
        let dec_b = read_chunked_aes_gcm_frame(&mut cursor, &key)
            .expect("read frame 2")
            .expect("frame 2 present");
        let eof = read_chunked_aes_gcm_frame(&mut cursor, &key).expect("read eof");
        assert_eq!(dec_a, chunk_a);
        assert_eq!(dec_b, chunk_b);
        assert!(eof.is_none());

        // Tamper bit inside first ciphertext frame must fail GCM tag verification
        let mut tampered = wire.clone();
        tampered[20] ^= 0x55;
        let mut t_cur = std::io::Cursor::new(&tampered);
        assert!(read_chunked_aes_gcm_frame(&mut t_cur, &key).is_err());
    }
}
