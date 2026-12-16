//! Real-time Multimodal Gemini Live API Client (`BidiGenerateContent` over native WinHTTP WebSocket):
//! - Full-duplex TLS WebSocket (`WinHttpWebSocket*`, zero external TLS/WS crates).
//! - Live 16kHz mono PCM16 microphone streaming (with Mute toggle).
//! - Live ~1 FPS JPEG screen share of active monitor (`WDA_EXCLUDEFROMCAPTURE` + WIC scaler & JPEG).
//! - Smooth 24kHz mono PCM16 WASAPI/WinMM streaming playback (`THREAD_PRIORITY_ABOVE_NORMAL`) with
//!   instant barge-in interruption (`waveOutReset`), live input/output captions, and amplitude metering.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HGLOBAL, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    GUID_ContainerFormatJpeg, GUID_WICPixelFormat32bppBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant, WICBitmapUseAlpha,
    CLSID_WICImagingFactory,
};
use windows::Win32::Media::Audio::{
    waveInAddBuffer, waveInClose, waveInOpen, waveInPrepareHeader, waveInReset, waveInStart,
    waveInStop, waveInUnprepareHeader, waveOutClose, waveOutOpen, waveOutPrepareHeader,
    waveOutReset, waveOutUnprepareHeader, waveOutWrite, HWAVEIN, HWAVEOUT, MIDI_WAVE_OPEN_TYPE,
    WAVEFORMATEX, WAVEHDR, WAVE_MAPPER,
};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, WinHttpWebSocketClose, WinHttpWebSocketCompleteUpgrade,
    WinHttpWebSocketReceive, WinHttpWebSocketSend, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_FLAG_SECURE, WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WINHTTP_WEB_SOCKET_BINARY_FRAGMENT_BUFFER_TYPE,
    WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE, WINHTTP_WEB_SOCKET_BUFFER_TYPE,
    WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE, WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS,
    WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE, WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, StructuredStorage::CreateStreamOnHGlobal,
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetThreadPriority, WaitForSingleObject,
    THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SetWindowDisplayAffinity, WINDOW_DISPLAY_AFFINITY,
};

use crate::logger;
use crate::util::base64;

pub const WM_APP_LIVE_EVENT: u32 = 0x8000 + 54;

const WDA_NONE_VAL: WINDOW_DISPLAY_AFFINITY = WINDOW_DISPLAY_AFFINITY(0);
const WDA_EXCLUDEFROMCAPTURE_VAL: WINDOW_DISPLAY_AFFINITY = WINDOW_DISPLAY_AFFINITY(0x0000_0011);
const CALLBACK_EVENT_FLAG: u32 = 0x0005_0000;
const MIC_SAMPLE_RATE: u32 = 16_000;
const SPK_SAMPLE_RATE: u32 = 24_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveConnectionState {
    Idle,
    Connecting,
    Listening,
    Speaking,
    Error,
}

impl LiveConnectionState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Ready",
            Self::Connecting => "Connecting...",
            Self::Listening => "Live · Listening",
            Self::Speaking => "Live · Speaking",
            Self::Error => "Error",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LiveUiSnapshot {
    pub active: bool,
    pub conn_state: LiveConnectionState,
    pub model_used: String,
    pub screen_share_on: bool,
    pub mic_muted: bool,
    pub user_transcript: String,
    pub ai_transcript: String,
    pub last_error: Option<String>,
    pub voice_amp: f32,
    pub screen_preview_bgra: Option<(u64, u32, u32, Vec<u8>)>,
    pub frames_sent: u64,
    pub audio_chunks_sent: u64,
}

impl Default for LiveUiSnapshot {
    fn default() -> Self {
        Self {
            active: false,
            conn_state: LiveConnectionState::Idle,
            model_used: String::new(),
            screen_share_on: false,
            mic_muted: false,
            user_transcript: String::new(),
            ai_transcript: String::new(),
            last_error: None,
            voice_amp: 0.0,
            screen_preview_bgra: None,
            frames_sent: 0,
            audio_chunks_sent: 0,
        }
    }
}

/// ~100ms 24 kHz mono pre-buffer before initial playback starts so bursty WS frames never underrun.
pub(crate) const LIVE_PREBUFFER_SAMPLES: usize = (SPK_SAMPLE_RATE as usize * 100) / 1000;
/// 40ms ring slot size at 24 kHz mono = 960 i16 samples (1920 bytes).
pub(crate) const LIVE_SLOT_SAMPLES: usize = (SPK_SAMPLE_RATE as usize * 40) / 1000;
/// Loudspeaker echo suppression thresholds for Gemini Live VAD barge-in gating.
const BARGE_IN_RMS_THRESHOLD: f32 = 0.24;
const BARGE_IN_CONSECUTIVE_CHUNKS: u8 = 2;
const SPEAKER_ECHO_TAIL_MS: u64 = 240;

#[inline]
fn now_tick_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

pub(crate) fn should_forward_mic_chunk(
    rms: f32,
    speaker_busy_or_tail: bool,
    hot_streak: &mut u8,
) -> bool {
    if !speaker_busy_or_tail {
        *hot_streak = 0;
        return true;
    }
    if rms >= BARGE_IN_RMS_THRESHOLD {
        *hot_streak = hot_streak.saturating_add(1);
        if *hot_streak >= BARGE_IN_CONSECUTIVE_CHUNKS {
            return true;
        }
    } else {
        *hot_streak = 0;
    }
    false
}

struct LiveAudioQueue {
    samples: VecDeque<i16>,
    pending_odd_byte: Option<u8>,
    reset_requested: bool,
    prebuffering: bool,
    turn_complete: bool,
    speaker_active: bool,
    speaker_tail_until_ms: u64,
}

impl Default for LiveAudioQueue {
    fn default() -> Self {
        Self {
            samples: VecDeque::with_capacity(LIVE_PREBUFFER_SAMPLES * 4),
            pending_odd_byte: None,
            reset_requested: false,
            prebuffering: true,
            turn_complete: false,
            speaker_active: false,
            speaker_tail_until_ms: 0,
        }
    }
}

impl LiveAudioQueue {
    fn push_pcm_bytes(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        // Soft backlog cap (~8 seconds) so extreme jitter never blows RAM
        const MAX_QUEUE_SAMPLES: usize = SPK_SAMPLE_RATE as usize * 8;
        if self.samples.len() > MAX_QUEUE_SAMPLES {
            let trim = self.samples.len() - MAX_QUEUE_SAMPLES / 2;
            self.samples.drain(..trim);
        }
        let mut idx = 0usize;
        if let Some(prev) = self.pending_odd_byte.take() {
            let s = i16::from_le_bytes([prev, data[0]]);
            self.samples.push_back(s);
            idx = 1;
        }
        while idx + 1 < data.len() {
            let s = i16::from_le_bytes([data[idx], data[idx + 1]]);
            self.samples.push_back(s);
            idx += 2;
        }
        if idx < data.len() {
            self.pending_odd_byte = Some(data[idx]);
        }
        self.turn_complete = false;
    }

    fn mark_turn_complete(&mut self) {
        self.turn_complete = true;
        self.prebuffering = false;
    }

    fn clear_on_interrupt(&mut self) {
        self.samples.clear();
        self.pending_odd_byte = None;
        self.reset_requested = true;
        self.prebuffering = true;
        self.turn_complete = false;
        self.speaker_active = false;
        self.speaker_tail_until_ms = 0;
    }

    fn is_speaker_busy_or_tail(&self, now_ms: u64) -> bool {
        self.speaker_active || !self.samples.is_empty() || now_ms < self.speaker_tail_until_ms
    }

    fn pop_slot_into(&mut self, out_bytes: &mut Vec<u8>, hw_slots_busy: bool) -> bool {
        if self.prebuffering {
            if self.samples.len() < LIVE_PREBUFFER_SAMPLES && !self.turn_complete {
                return false;
            }
            self.prebuffering = false;
        }
        let avail = self.samples.len();
        let ready = if self.turn_complete {
            avail > 0
        } else if !hw_slots_busy {
            avail >= (LIVE_SLOT_SAMPLES / 2)
        } else {
            avail >= LIVE_SLOT_SAMPLES
        };
        if !ready {
            return false;
        }
        let take = avail.min(LIVE_SLOT_SAMPLES);
        out_bytes.clear();
        for _ in 0..take {
            if let Some(s) = self.samples.pop_front() {
                out_bytes.extend_from_slice(&s.to_le_bytes());
            }
        }
        // Pad short final turn tail cleanly with silence so Windows waveOut never drops sub-5ms words
        if self.turn_complete && self.samples.is_empty() && take < 240 {
            let pad_samples = 240 - take;
            out_bytes.resize(out_bytes.len() + pad_samples * 2, 0);
        }
        self.speaker_active = true;
        true
    }

    fn on_hw_idle(&mut self, now_ms: u64) {
        if self.speaker_active {
            self.speaker_active = false;
            self.speaker_tail_until_ms = now_ms.saturating_add(SPEAKER_ECHO_TAIL_MS);
        }
        self.prebuffering = true;
        self.turn_complete = false;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LiveServerEvent {
    SetupComplete,
    AudioPcm(Vec<u8>),
    InputTranscript(String),
    OutputTranscript(String),
    ModelText(String),
    TurnComplete,
    Interrupted,
    Error(String),
}

struct HandleGuard(*mut core::ffi::c_void);
unsafe impl Send for HandleGuard {}
unsafe impl Sync for HandleGuard {}

pub struct GeminiLiveSession {
    stop: Option<Arc<AtomicBool>>,
    mic_muted: Arc<AtomicBool>,
    screen_share_on: Arc<AtomicBool>,
    screen_rect: Arc<Mutex<RECT>>,
    excluded_hwnd: Arc<Mutex<Option<usize>>>,
    audio_q: Arc<(Mutex<LiveAudioQueue>, Condvar)>,
    pub state: Arc<Mutex<LiveUiSnapshot>>,
    tx_sender: Option<mpsc::Sender<String>>,
    preview_seq: Arc<AtomicU64>,
}

impl GeminiLiveSession {
    pub fn new() -> Self {
        Self {
            stop: None,
            mic_muted: Arc::new(AtomicBool::new(false)),
            screen_share_on: Arc::new(AtomicBool::new(false)),
            screen_rect: Arc::new(Mutex::new(RECT::default())),
            excluded_hwnd: Arc::new(Mutex::new(None)),
            audio_q: Arc::new((Mutex::new(LiveAudioQueue::default()), Condvar::new())),
            state: Arc::new(Mutex::new(LiveUiSnapshot::default())),
            tx_sender: None,
            preview_seq: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn snapshot(&self) -> LiveUiSnapshot {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn is_active(&self) -> bool {
        self.state.lock().map(|g| g.active).unwrap_or(false)
    }

    pub fn update_monitor_rect(&self, mon_rect: RECT) {
        if let Ok(mut g) = self.screen_rect.lock() {
            *g = mon_rect;
        }
    }

    pub fn set_mic_muted(&self, muted: bool) {
        self.mic_muted.store(muted, Ordering::SeqCst);
        if let Ok(mut g) = self.state.lock() {
            g.mic_muted = muted;
        }
        logger::event(&format!("[live] mic_muted={muted}"));
    }

    pub fn toggle_mic_muted(&self) -> bool {
        let next = !self.mic_muted.load(Ordering::SeqCst);
        self.set_mic_muted(next);
        next
    }

    pub fn set_screen_share(&self, hwnd: HWND, enabled: bool) {
        self.screen_share_on.store(enabled, Ordering::SeqCst);
        if enabled && !hwnd.0.is_null() {
            let res = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE_VAL) };
            if res.is_ok() {
                if let Ok(mut eh) = self.excluded_hwnd.lock() {
                    *eh = Some(hwnd.0 as usize);
                }
                logger::event("[live] WDA_EXCLUDEFROMCAPTURE enabled for screen share");
            }
        } else {
            self.restore_display_affinity();
        }
        if let Ok(mut g) = self.state.lock() {
            g.screen_share_on = enabled;
            if !enabled {
                g.screen_preview_bgra = None;
            }
        }
    }

    fn restore_display_affinity(&self) {
        if let Ok(mut eh) = self.excluded_hwnd.lock() {
            if let Some(raw) = eh.take() {
                let h = HWND(raw as _);
                if !h.0.is_null() {
                    let _ = unsafe { SetWindowDisplayAffinity(h, WDA_NONE_VAL) };
                    logger::event("[live] WDA_EXCLUDEFROMCAPTURE restored");
                }
            }
        }
    }

    pub fn start(
        &mut self,
        hwnd: HWND,
        api_key: &str,
        model: &str,
        voice_name: &str,
        mon_rect: RECT,
        initial_screen_share: bool,
    ) {
        self.stop();

        let key = api_key.trim().to_string();
        if key.is_empty() {
            if let Ok(mut g) = self.state.lock() {
                *g = LiveUiSnapshot {
                    active: false,
                    conn_state: LiveConnectionState::Error,
                    last_error: Some("Add your Gemini API key in Settings -> Ask AI first.".into()),
                    ..Default::default()
                };
            }
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_LIVE_EVENT, WPARAM(0), LPARAM(0));
            }
            return;
        }

        let clean_model = model.trim().trim_start_matches("models/").to_string();
        let clean_model = if clean_model.is_empty() {
            "gemini-2.5-flash-native-audio-latest".to_string()
        } else {
            clean_model
        };

        self.update_monitor_rect(mon_rect);
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        self.mic_muted.store(false, Ordering::SeqCst);
        self.set_screen_share(hwnd, initial_screen_share);

        if let Ok(mut g) = self.state.lock() {
            *g = LiveUiSnapshot {
                active: true,
                conn_state: LiveConnectionState::Connecting,
                model_used: clean_model.clone(),
                screen_share_on: initial_screen_share,
                mic_muted: false,
                ..Default::default()
            };
        }

        let (tx, rx) = mpsc::channel::<String>();
        self.tx_sender = Some(tx.clone());

        let hwnd_raw = hwnd.0 as usize;
        let state_ws = self.state.clone();
        let audio_q_ws = self.audio_q.clone();
        let stop_ws = stop.clone();
        let voice_owned = voice_name.to_string();
        let mic_muted = self.mic_muted.clone();
        let screen_on = self.screen_share_on.clone();
        let screen_rect = self.screen_rect.clone();
        let prev_seq = self.preview_seq.clone();

        logger::event(&format!(
            "[live] connecting Gemini Live WebSocket (model={}, voice={}, screen_share={})",
            clean_model, voice_owned, initial_screen_share
        ));

        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_LIVE_EVENT, WPARAM(0), LPARAM(0));
        }

        std::thread::Builder::new()
            .name("MyNotchLiveSession".into())
            .spawn(move || {
                run_live_session_supervisor(
                    hwnd_raw,
                    key,
                    clean_model,
                    voice_owned,
                    stop_ws,
                    mic_muted,
                    screen_on,
                    screen_rect,
                    prev_seq,
                    state_ws,
                    audio_q_ws,
                    tx,
                    rx,
                );
            })
            .ok();
    }

    pub fn stop(&mut self) {
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::SeqCst);
        }
        self.tx_sender = None;
        self.screen_share_on.store(false, Ordering::SeqCst);
        self.restore_display_affinity();
        {
            let (lk, cv) = &*self.audio_q;
            if let Ok(mut q) = lk.lock() {
                q.clear_on_interrupt();
                cv.notify_all();
            }
        }
        if let Ok(mut g) = self.state.lock() {
            if g.active {
                logger::event("[live] Gemini Live session ended cleanly");
            }
            g.active = false;
            g.conn_state = LiveConnectionState::Idle;
            g.voice_amp = 0.0;
            g.screen_preview_bgra = None;
        }
    }
}

impl Drop for GeminiLiveSession {
    fn drop(&mut self) {
        self.stop();
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn build_live_setup_json(model: &str, voice_name: &str) -> String {
    let model_ref = if model.starts_with("models/") {
        model.to_string()
    } else {
        format!("models/{model}")
    };
    json!({
        "setup": {
            "model": model_ref,
            "generationConfig": {
                "responseModalities": ["AUDIO"],
                "speechConfig": {
                    "voiceConfig": {
                        "prebuiltVoiceConfig": {
                            "voiceName": voice_name
                        }
                    }
                }
            },
            "systemInstruction": {
                "parts": [{
                    "text": "You are Nens Live, an ultra-helpful real-time bilingual (Arabic and English) AI companion. Keep spoken answers concise, clear, and conversational, and directly describe or act on screen frames when visible."
                }]
            },
            "inputAudioTranscription": {},
            "outputAudioTranscription": {}
        }
    })
    .to_string()
}

pub(crate) fn build_live_audio_chunk_json(pcm_le_bytes: &[u8]) -> String {
    json!({
        "realtimeInput": {
            "audio": {
                "mimeType": "audio/pcm;rate=16000",
                "data": base64::encode(pcm_le_bytes)
            }
        }
    })
    .to_string()
}

pub(crate) fn build_live_video_frame_json(jpeg_bytes: &[u8]) -> String {
    json!({
        "realtimeInput": {
            "video": {
                "mimeType": "image/jpeg",
                "data": base64::encode(jpeg_bytes)
            }
        }
    })
    .to_string()
}

pub(crate) fn parse_live_server_message(raw_json: &str) -> Vec<LiveServerEvent> {
    let mut events = Vec::new();
    let Ok(val) = serde_json::from_str::<Value>(raw_json) else {
        return events;
    };

    if let Some(err) = val.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Gemini Live API error")
            .to_string();
        events.push(LiveServerEvent::Error(msg));
        return events;
    }

    if val.get("setupComplete").is_some() {
        events.push(LiveServerEvent::SetupComplete);
    }

    if let Some(sc) = val.get("serverContent") {
        if sc.get("interrupted").and_then(|b| b.as_bool()) == Some(true) {
            events.push(LiveServerEvent::Interrupted);
        }
        if let Some(it) = sc
            .get("inputTranscription")
            .and_then(|o| o.get("text"))
            .and_then(|t| t.as_str())
        {
            if !it.is_empty() {
                events.push(LiveServerEvent::InputTranscript(it.to_string()));
            }
        }
        if let Some(ot) = sc
            .get("outputTranscription")
            .and_then(|o| o.get("text"))
            .and_then(|t| t.as_str())
        {
            if !ot.is_empty() {
                events.push(LiveServerEvent::OutputTranscript(ot.to_string()));
            }
        }
        if let Some(parts) = sc
            .get("modelTurn")
            .and_then(|mt| mt.get("parts"))
            .and_then(|p| p.as_array())
        {
            for p in parts {
                if let Some(inline) = p.get("inlineData").or_else(|| p.get("inline_data")) {
                    let mime = inline
                        .get("mimeType")
                        .or_else(|| inline.get("mime_type"))
                        .and_then(|m| m.as_str())
                        .unwrap_or("");
                    if mime.to_ascii_lowercase().starts_with("audio/") {
                        if let Some(b64) = inline.get("data").and_then(|d| d.as_str()) {
                            if let Some(pcm) = base64::decode(b64) {
                                if !pcm.is_empty() {
                                    events.push(LiveServerEvent::AudioPcm(pcm));
                                }
                            }
                        }
                    }
                } else if let Some(txt) = p.get("text").and_then(|t| t.as_str()) {
                    if !txt.trim().is_empty() {
                        events.push(LiveServerEvent::ModelText(txt.to_string()));
                    }
                }
            }
        }
        if sc.get("turnComplete").and_then(|b| b.as_bool()) == Some(true) {
            events.push(LiveServerEvent::TurnComplete);
        }
    }

    events
}

fn notify_ui(hwnd_raw: usize) {
    unsafe {
        let h = HWND(hwnd_raw as _);
        if !h.is_invalid() {
            let _ = PostMessageW(Some(h), WM_APP_LIVE_EVENT, WPARAM(0), LPARAM(0));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_live_session_supervisor(
    hwnd_raw: usize,
    api_key: String,
    model: String,
    voice_name: String,
    stop: Arc<AtomicBool>,
    mic_muted: Arc<AtomicBool>,
    screen_on: Arc<AtomicBool>,
    screen_rect: Arc<Mutex<RECT>>,
    prev_seq: Arc<AtomicU64>,
    state: Arc<Mutex<LiveUiSnapshot>>,
    audio_q: Arc<(Mutex<LiveAudioQueue>, Condvar)>,
    tx: mpsc::Sender<String>,
    rx: mpsc::Receiver<String>,
) {
    // 1. Perform TLS WinHTTP WebSocket upgrade to BidiGenerateContent
    let path = format!(
        "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent?key={}",
        api_key.trim()
    );

    let (h_session, h_connect, h_ws) = match open_winhttp_websocket(&path) {
        Ok(handles) => handles,
        Err(err) => {
            logger::error(&format!("[live] WebSocket connect failed: {err}"));
            if let Ok(mut g) = state.lock() {
                g.active = false;
                g.conn_state = LiveConnectionState::Error;
                g.last_error = Some(err);
            }
            notify_ui(hwnd_raw);
            return;
        }
    };

    if stop.load(Ordering::Relaxed) {
        unsafe {
            let _ = WinHttpWebSocketClose(h_ws.0, WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS.0 as u16, None, 0);
            let _ = WinHttpCloseHandle(h_ws.0);
            let _ = WinHttpCloseHandle(h_connect.0);
            let _ = WinHttpCloseHandle(h_session.0);
        }
        return;
    }

    // Send initial setup handshake message first
    let setup_msg = build_live_setup_json(&model, &voice_name);
    if let Err(err) = ws_send_utf8(h_ws.0, &setup_msg) {
        logger::error(&format!("[live] setup frame send failed: {err}"));
        if let Ok(mut g) = state.lock() {
            g.active = false;
            g.conn_state = LiveConnectionState::Error;
            g.last_error = Some(err);
        }
        notify_ui(hwnd_raw);
        unsafe {
            let _ = WinHttpCloseHandle(h_ws.0);
            let _ = WinHttpCloseHandle(h_connect.0);
            let _ = WinHttpCloseHandle(h_session.0);
        }
        return;
    }

    let ws_shared = Arc::new(h_ws);
    let stop_rx = stop.clone();
    let ws_rx = ws_shared.clone();
    let state_rx = state.clone();
    let audio_q_rx = audio_q.clone();

    // 2. Spawn 24kHz pre-buffered audio player thread
    let stop_spk = stop.clone();
    let state_spk = state.clone();
    let audio_q_spk = audio_q.clone();
    let spk_handle = std::thread::Builder::new()
        .name("MyNotchLiveSpk".into())
        .spawn(move || run_live_speaker_player(hwnd_raw, &stop_spk, &audio_q_spk, &state_spk))
        .ok();

    // 3. Spawn RX WebSocket frame loop (handles UTF-8 & Binary JSON fragments from Gemini)
    let rx_handle = std::thread::Builder::new()
        .name("MyNotchLiveRx".into())
        .spawn(move || {
            let mut msg_buf: Vec<u8> = Vec::with_capacity(65_536);
            let mut frag = vec![0u8; 32_768];
            while !stop_rx.load(Ordering::Relaxed) {
                let mut bytes_read: u32 = 0;
                let mut buf_type = WINHTTP_WEB_SOCKET_BUFFER_TYPE::default();
                let err_code = unsafe {
                    WinHttpWebSocketReceive(
                        ws_rx.0,
                        frag.as_mut_ptr() as *mut _,
                        frag.len() as u32,
                        &mut bytes_read,
                        &mut buf_type,
                    )
                };
                if err_code != 0 {
                    if !stop_rx.load(Ordering::Relaxed) {
                        let msg = format!("Live connection closed (Win32 error {err_code})");
                        logger::warn(&format!("[live] {msg}"));
                        if let Ok(mut g) = state_rx.lock() {
                            if g.active {
                                g.conn_state = LiveConnectionState::Error;
                                g.last_error = Some(msg);
                                g.active = false;
                            }
                        }
                        notify_ui(hwnd_raw);
                    }
                    stop_rx.store(true, Ordering::SeqCst);
                    break;
                }

                if buf_type == WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE {
                    if !stop_rx.load(Ordering::Relaxed) {
                        logger::info("[live] server closed Live WebSocket cleanly");
                        if let Ok(mut g) = state_rx.lock() {
                            g.active = false;
                            if g.conn_state != LiveConnectionState::Error {
                                g.conn_state = LiveConnectionState::Idle;
                            }
                        }
                        notify_ui(hwnd_raw);
                    }
                    stop_rx.store(true, Ordering::SeqCst);
                    break;
                }

                if bytes_read > 0 {
                    msg_buf.extend_from_slice(&frag[..bytes_read as usize]);
                }

                let is_complete = buf_type == WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE
                    || buf_type == WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE;
                let is_frag = buf_type == WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE
                    || buf_type == WINHTTP_WEB_SOCKET_BINARY_FRAGMENT_BUFFER_TYPE;

                if is_complete && !msg_buf.is_empty() {
                    if let Ok(text) = std::str::from_utf8(&msg_buf) {
                        handle_server_json_text(hwnd_raw, text, &state_rx, &audio_q_rx);
                    }
                    msg_buf.clear();
                } else if !is_frag && !is_complete {
                    msg_buf.clear();
                }
            }
        })
        .ok();

    // 4. Spawn continuous 16kHz mono mic streamer
    let stop_mic = stop.clone();
    let tx_mic = tx.clone();
    let state_mic = state.clone();
    let audio_q_mic = audio_q.clone();
    let mic_handle = std::thread::Builder::new()
        .name("MyNotchLiveMic".into())
        .spawn(move || {
            run_live_mic_streamer(hwnd_raw, &stop_mic, &mic_muted, &tx_mic, &state_mic, &audio_q_mic)
        })
        .ok();

    // 5. Spawn ~1 FPS JPEG screen share streamer
    let stop_scr = stop.clone();
    let tx_scr = tx;
    let state_scr = state.clone();
    let scr_handle = std::thread::Builder::new()
        .name("MyNotchLiveScreen".into())
        .spawn(move || {
            run_live_screen_streamer(
                hwnd_raw,
                &stop_scr,
                &screen_on,
                &screen_rect,
                &prev_seq,
                &tx_scr,
                &state_scr,
            )
        })
        .ok();

    // 6. Dedicated TX pump serializing WebSocket sends cleanly until stop
    while !stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(Duration::from_millis(60)) {
            Ok(payload) => {
                if let Err(err) = ws_send_utf8(ws_shared.0, &payload) {
                    if !stop.load(Ordering::Relaxed) {
                        logger::warn(&format!("[live] send failed: {err}"));
                    }
                    stop.store(true, Ordering::SeqCst);
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    stop.store(true, Ordering::SeqCst);
    {
        let (_lk, cv) = &*audio_q;
        cv.notify_all();
    }
    unsafe {
        let _ = WinHttpWebSocketClose(
            ws_shared.0,
            WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS.0 as u16,
            None,
            0,
        );
        let _ = WinHttpCloseHandle(ws_shared.0);
        let _ = WinHttpCloseHandle(h_connect.0);
        let _ = WinHttpCloseHandle(h_session.0);
    }

    if let Some(h) = mic_handle {
        let _ = h.join();
    }
    if let Some(h) = scr_handle {
        let _ = h.join();
    }
    if let Some(h) = spk_handle {
        let _ = h.join();
    }
    if let Some(h) = rx_handle {
        let _ = h.join();
    }
}

fn handle_server_json_text(
    hwnd_raw: usize,
    raw_json: &str,
    state: &Mutex<LiveUiSnapshot>,
    audio_q: &(Mutex<LiveAudioQueue>, Condvar),
) {
    let events = parse_live_server_message(raw_json);
    if events.is_empty() {
        return;
    }
    let mut dirty_ui = false;
    for ev in events {
        match ev {
            LiveServerEvent::SetupComplete => {
                logger::event("[live] Gemini Live session handshake complete (Listening)");
                if let Ok(mut g) = state.lock() {
                    if g.active {
                        g.conn_state = LiveConnectionState::Listening;
                        g.last_error = None;
                    }
                }
                dirty_ui = true;
            }
            LiveServerEvent::AudioPcm(pcm) => {
                if let Ok(mut g) = state.lock() {
                    if g.active {
                        g.conn_state = LiveConnectionState::Speaking;
                    }
                }
                if let Ok(mut q) = audio_q.0.lock() {
                    q.push_pcm_bytes(&pcm);
                    audio_q.1.notify_all();
                }
                dirty_ui = true;
            }
            LiveServerEvent::InputTranscript(txt) => {
                if let Ok(mut g) = state.lock() {
                    append_transcript(&mut g.user_transcript, &txt, 240);
                }
                dirty_ui = true;
            }
            LiveServerEvent::OutputTranscript(txt) | LiveServerEvent::ModelText(txt) => {
                if let Ok(mut g) = state.lock() {
                    append_transcript(&mut g.ai_transcript, &txt, 480);
                }
                dirty_ui = true;
            }
            LiveServerEvent::Interrupted => {
                if let Ok(mut q) = audio_q.0.lock() {
                    q.clear_on_interrupt();
                    audio_q.1.notify_all();
                }
                if let Ok(mut g) = state.lock() {
                    if g.active {
                        g.conn_state = LiveConnectionState::Listening;
                        g.voice_amp = 0.08;
                    }
                }
                dirty_ui = true;
            }
            LiveServerEvent::TurnComplete => {
                if let Ok(mut q) = audio_q.0.lock() {
                    q.mark_turn_complete();
                    audio_q.1.notify_all();
                }
                if let Ok(mut g) = state.lock() {
                    if g.active && g.conn_state == LiveConnectionState::Speaking {
                        let empty_q = audio_q
                            .0
                            .lock()
                            .map(|q| q.samples.is_empty() && !q.speaker_active)
                            .unwrap_or(true);
                        if empty_q {
                            g.conn_state = LiveConnectionState::Listening;
                        }
                    }
                }
                dirty_ui = true;
            }
            LiveServerEvent::Error(err) => {
                logger::error(&format!("[live] server error: {err}"));
                if let Ok(mut g) = state.lock() {
                    g.active = false;
                    g.conn_state = LiveConnectionState::Error;
                    g.last_error = Some(err);
                }
                dirty_ui = true;
            }
        }
    }
    if dirty_ui {
        notify_ui(hwnd_raw);
    }
}

fn append_transcript(dst: &mut String, piece: &str, max_chars: usize) {
    if !dst.is_empty() && !dst.ends_with(' ') && !piece.starts_with(' ') {
        // Gemini transcription fragments already often include leading spaces; join naturally
    }
    dst.push_str(piece);
    let len = dst.chars().count();
    if len > max_chars {
        let drop_cnt = len - max_chars;
        if let Some((idx, _)) = dst.char_indices().nth(drop_cnt) {
            *dst = dst[idx..].to_string();
        }
    }
}

fn open_winhttp_websocket(path: &str) -> Result<(HandleGuard, HandleGuard, HandleGuard), String> {
    unsafe {
        let agent = to_wide("MyNotchLive/1.0");
        let h_sess = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_sess.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let host_w = to_wide("generativelanguage.googleapis.com");
        let h_conn = WinHttpConnect(h_sess, PCWSTR(host_w.as_ptr()), 443, 0);
        if h_conn.is_null() {
            let _ = WinHttpCloseHandle(h_sess);
            return Err("WinHttpConnect failed".into());
        }
        let verb_w = to_wide("GET");
        let path_w = to_wide(path);
        let h_req = WinHttpOpenRequest(
            h_conn,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_req.is_null() {
            let _ = WinHttpCloseHandle(h_conn);
            let _ = WinHttpCloseHandle(h_sess);
            return Err("WinHttpOpenRequest failed".into());
        }

        let _ = WinHttpSetTimeouts(h_req, 10_000, 15_000, 20_000, 30_000);
        WinHttpSetOption(Some(h_req), WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, None)
            .map_err(|e| format!("WebSocket upgrade option failed: {e}"))?;

        if let Err(e) = WinHttpSendRequest(h_req, None, None, 0, 0, 0) {
            let _ = WinHttpCloseHandle(h_req);
            let _ = WinHttpCloseHandle(h_conn);
            let _ = WinHttpCloseHandle(h_sess);
            return Err(format!("WebSocket handshake request failed: {e}"));
        }
        if let Err(e) = WinHttpReceiveResponse(h_req, std::ptr::null_mut()) {
            let _ = WinHttpCloseHandle(h_req);
            let _ = WinHttpCloseHandle(h_conn);
            let _ = WinHttpCloseHandle(h_sess);
            return Err(format!("WebSocket handshake response failed: {e}"));
        }

        let mut status: u32 = 0;
        let mut status_sz = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            h_req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut _ as *mut _),
            &mut status_sz,
            std::ptr::null_mut(),
        );
        if status != 101 {
            let mut body = Vec::new();
            let mut tmp = [0u8; 2048];
            let mut rd = 0u32;
            while body.len() < 4096
                && WinHttpReadData(h_req, tmp.as_mut_ptr() as *mut _, tmp.len() as u32, &mut rd)
                    .is_ok()
                && rd > 0
            {
                body.extend_from_slice(&tmp[..rd as usize]);
            }
            let _ = WinHttpCloseHandle(h_req);
            let _ = WinHttpCloseHandle(h_conn);
            let _ = WinHttpCloseHandle(h_sess);
            let detail = String::from_utf8_lossy(&body);
            return Err(crate::widgets::gemini::format_human_gemini_error(
                status,
                detail.as_ref(),
            ));
        }

        let h_ws = WinHttpWebSocketCompleteUpgrade(h_req, Some(0));
        let _ = WinHttpCloseHandle(h_req);
        if h_ws.is_null() {
            let err = windows::Win32::Foundation::GetLastError().0;
            let _ = WinHttpCloseHandle(h_conn);
            let _ = WinHttpCloseHandle(h_sess);
            return Err(format!("WinHttpWebSocketCompleteUpgrade failed ({err})"));
        }

        Ok((HandleGuard(h_sess), HandleGuard(h_conn), HandleGuard(h_ws)))
    }
}

fn ws_send_utf8(h_ws: *mut core::ffi::c_void, msg: &str) -> Result<(), String> {
    let bytes = msg.as_bytes();
    let code = unsafe {
        WinHttpWebSocketSend(
            h_ws,
            WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
            if bytes.is_empty() { None } else { Some(bytes) },
        )
    };
    if code == 0 {
        Ok(())
    } else {
        Err(format!("WinHttpWebSocketSend error {code}"))
    }
}

fn run_live_mic_streamer(
    hwnd_raw: usize,
    stop: &AtomicBool,
    mic_muted: &AtomicBool,
    tx: &mpsc::Sender<String>,
    state: &Mutex<LiveUiSnapshot>,
    audio_q: &(Mutex<LiveAudioQueue>, Condvar),
) {
    unsafe {
        let Ok(event) = CreateEventW(None, false, false, None) else {
            return;
        };
        let wfx = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: 1,
            nSamplesPerSec: MIC_SAMPLE_RATE,
            nAvgBytesPerSec: MIC_SAMPLE_RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut hwi = HWAVEIN::default();
        if waveInOpen(
            Some(&mut hwi),
            WAVE_MAPPER,
            &wfx,
            Some(event.0 as usize),
            Some(0),
            MIDI_WAVE_OPEN_TYPE(CALLBACK_EVENT_FLAG),
        ) != 0
        {
            let _ = CloseHandle(event);
            logger::warn("[live] could not open microphone for Live mode");
            return;
        }

        // 4 rolling buffers x 60ms = 1920 bytes each (~16 msgs/sec when unmuted)
        const BUF_BYTES: usize = (MIC_SAMPLE_RATE as usize * 60 / 1000) * 2;
        const NUM_BUFS: usize = 4;
        let mut backing = vec![vec![0u8; BUF_BYTES]; NUM_BUFS];
        let mut hdrs = vec![WAVEHDR::default(); NUM_BUFS];
        let hdr_sz = std::mem::size_of::<WAVEHDR>() as u32;

        for i in 0..NUM_BUFS {
            hdrs[i].lpData = windows::core::PSTR(backing[i].as_mut_ptr());
            hdrs[i].dwBufferLength = BUF_BYTES as u32;
            if waveInPrepareHeader(hwi, &mut hdrs[i], hdr_sz) == 0 {
                let _ = waveInAddBuffer(hwi, &mut hdrs[i], hdr_sz);
            }
        }
        let _ = waveInStart(hwi);
        let mut last_amp_tick = Instant::now();
        let mut hot_barge_streak = 0u8;

        while !stop.load(Ordering::Relaxed) {
            let _ = WaitForSingleObject(event, 45);
            for hdr in &mut hdrs {
                if (hdr.dwFlags & 0x1) != 0 {
                    let recorded = hdr.dwBytesRecorded as usize;
                    if recorded > 0 && recorded <= hdr.dwBufferLength as usize && !stop.load(Ordering::Relaxed)
                    {
                        let slice = std::slice::from_raw_parts(hdr.lpData.0, recorded);
                        if !mic_muted.load(Ordering::Relaxed) {
                            let rms = compute_pcm_rms(slice);
                            let now_ms = now_tick_ms();
                            let (speaker_busy, spk_empty) = audio_q
                                .0
                                .lock()
                                .map(|q| (q.is_speaker_busy_or_tail(now_ms), q.samples.is_empty()))
                                .unwrap_or((false, true));
                            if should_forward_mic_chunk(rms, speaker_busy, &mut hot_barge_streak) {
                                let _ = tx.send(build_live_audio_chunk_json(slice));
                                if let Ok(mut g) = state.lock() {
                                    g.audio_chunks_sent += 1;
                                    if g.conn_state != LiveConnectionState::Speaking {
                                        g.voice_amp = g.voice_amp * 0.55 + rms * 0.45;
                                    }
                                }
                            } else if let Ok(mut g) = state.lock() {
                                if g.conn_state != LiveConnectionState::Speaking {
                                    g.voice_amp *= 0.72;
                                }
                            }
                            // Only gently post meter ticks when speaker isn't actively driving meter
                            if spk_empty && last_amp_tick.elapsed().as_millis() >= 65 {
                                last_amp_tick = Instant::now();
                                notify_ui(hwnd_raw);
                            }
                        } else if last_amp_tick.elapsed().as_millis() >= 120 {
                            hot_barge_streak = 0;
                            last_amp_tick = Instant::now();
                            if let Ok(mut g) = state.lock() {
                                if g.conn_state != LiveConnectionState::Speaking {
                                    g.voice_amp *= 0.6;
                                }
                            }
                        }
                    }
                    hdr.dwFlags &= !0x1;
                    if !stop.load(Ordering::Relaxed) {
                        let _ = waveInAddBuffer(hwi, hdr, hdr_sz);
                    }
                }
            }
        }

        let _ = waveInStop(hwi);
        let _ = waveInReset(hwi);
        for hdr in &mut hdrs {
            let _ = waveInUnprepareHeader(hwi, hdr, hdr_sz);
        }
        let _ = waveInClose(hwi);
        let _ = CloseHandle(event);
    }
}

fn run_live_speaker_player(
    hwnd_raw: usize,
    stop: &AtomicBool,
    audio_q: &(Mutex<LiveAudioQueue>, Condvar),
    state: &Mutex<LiveUiSnapshot>,
) {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
        let Ok(event) = CreateEventW(None, false, false, None) else {
            return;
        };
        let wfx = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: 1,
            nSamplesPerSec: SPK_SAMPLE_RATE,
            nAvgBytesPerSec: SPK_SAMPLE_RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut hwo = HWAVEOUT::default();
        if waveOutOpen(
            Some(&mut hwo),
            WAVE_MAPPER,
            &wfx,
            Some(event.0 as usize),
            Some(0),
            MIDI_WAVE_OPEN_TYPE(CALLBACK_EVENT_FLAG),
        ) != 0
        {
            let _ = CloseHandle(event);
            return;
        }

        // 6 x 40ms slots (~240ms hardware ring fed from 100ms sample-aligned pre-buffered ring buffer)
        const RING_SLOTS: usize = 6;
        const WHDR_DONE_BIT: u32 = 0x0000_0001;
        const SLOT_BYTES: usize = LIVE_SLOT_SAMPLES * 2;
        let hdr_sz = std::mem::size_of::<WAVEHDR>() as u32;

        struct Slot {
            buf: Vec<u8>,
            hdr: Box<WAVEHDR>,
            active: bool,
        }
        let mut slots: Vec<Slot> = (0..RING_SLOTS)
            .map(|_| Slot {
                buf: Vec::with_capacity(SLOT_BYTES),
                hdr: Box::new(WAVEHDR::default()),
                active: false,
            })
            .collect();

        let mut cur_rms = 0.0_f32;
        let mut last_emit = Instant::now();

        while !stop.load(Ordering::Relaxed) {
            // 1. Handle immediate barge-in hardware flush if requested
            let mut need_reset = false;
            if let Ok(mut q) = audio_q.0.lock() {
                if q.reset_requested {
                    q.reset_requested = false;
                    need_reset = true;
                }
            }
            if need_reset {
                let _ = waveOutReset(hwo);
                for slot in &mut slots {
                    if slot.active {
                        let _ = waveOutUnprepareHeader(hwo, slot.hdr.as_mut(), hdr_sz);
                        slot.active = false;
                    }
                }
                cur_rms = 0.0;
            }

            // 2. Reclaim finished slots first so hw_slots_busy reflects true in-flight hardware buffers
            let mut any_hw_busy = false;
            for slot in &mut slots {
                if slot.active && (slot.hdr.dwFlags & WHDR_DONE_BIT) != 0 {
                    let _ = waveOutUnprepareHeader(hwo, slot.hdr.as_mut(), hdr_sz);
                    slot.active = false;
                }
                if slot.active {
                    any_hw_busy = true;
                }
            }

            // 3. Feed empty ring slots from pre-buffered sample-aligned deque
            let mut any_active = false;
            for slot in &mut slots {
                if !slot.active {
                    let popped = if let Ok(mut q) = audio_q.0.lock() {
                        q.pop_slot_into(&mut slot.buf, any_hw_busy)
                    } else {
                        false
                    };
                    if popped && !slot.buf.is_empty() {
                        let rms = compute_pcm_rms(&slot.buf);
                        cur_rms = cur_rms * 0.40 + rms * 0.60;
                        *slot.hdr = WAVEHDR {
                            lpData: windows::core::PSTR(slot.buf.as_mut_ptr()),
                            dwBufferLength: slot.buf.len() as u32,
                            ..Default::default()
                        };
                        if waveOutPrepareHeader(hwo, slot.hdr.as_mut(), hdr_sz) == 0
                            && waveOutWrite(hwo, slot.hdr.as_mut(), hdr_sz) == 0
                        {
                            slot.active = true;
                            any_hw_busy = true;
                        }
                    }
                }
                if slot.active {
                    any_active = true;
                }
            }

            if any_active && last_emit.elapsed().as_millis() >= 48 {
                last_emit = Instant::now();
                if let Ok(mut g) = state.lock() {
                    if g.active {
                        g.conn_state = LiveConnectionState::Speaking;
                        g.voice_amp = cur_rms;
                    }
                }
                notify_ui(hwnd_raw);
            } else if !any_active {
                let q_empty = audio_q
                    .0
                    .lock()
                    .map(|mut q| {
                        if q.samples.is_empty() {
                            q.on_hw_idle(now_tick_ms());
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(true);
                if q_empty {
                    let changed = state
                        .lock()
                        .map(|mut g| {
                            if g.active && g.conn_state == LiveConnectionState::Speaking {
                                g.conn_state = LiveConnectionState::Listening;
                                g.voice_amp = 0.08;
                                true
                            } else {
                                false
                            }
                        })
                        .unwrap_or(false);
                    if changed {
                        notify_ui(hwnd_raw);
                    }
                    if let Ok(g) = audio_q.0.lock() {
                        if g.samples.is_empty() && !g.reset_requested && !stop.load(Ordering::Relaxed) {
                            let _ = audio_q.1.wait_timeout(g, Duration::from_millis(60));
                        }
                    }
                    continue;
                }
            }

            let _ = WaitForSingleObject(event, 20);
        }

        let _ = waveOutReset(hwo);
        for slot in &mut slots {
            if slot.active {
                let _ = waveOutUnprepareHeader(hwo, slot.hdr.as_mut(), hdr_sz);
                slot.active = false;
            }
        }
        let _ = waveOutClose(hwo);
        let _ = CloseHandle(event);
    }
}

fn run_live_screen_streamer(
    hwnd_raw: usize,
    stop: &AtomicBool,
    screen_on: &AtomicBool,
    screen_rect: &Mutex<RECT>,
    prev_seq: &AtomicU64,
    tx: &mpsc::Sender<String>,
    state: &Mutex<LiveUiSnapshot>,
) {
    while !stop.load(Ordering::Relaxed) {
        if screen_on.load(Ordering::Relaxed) {
            let rect = screen_rect.lock().map(|r| *r).unwrap_or_default();
            if let Ok((jpeg, thumb_w, thumb_h, thumb_bgra)) = capture_monitor_jpeg_and_thumb(rect) {
                let _ = tx.send(build_live_video_frame_json(&jpeg));
                let seq = prev_seq.fetch_add(1, Ordering::Relaxed) + 1;
                if let Ok(mut g) = state.lock() {
                    g.frames_sent += 1;
                    g.screen_preview_bgra = Some((seq, thumb_w, thumb_h, thumb_bgra));
                }
                notify_ui(hwnd_raw);
            }
        }
        // Sleep ~1000ms in short slices so End Live responds in <50ms
        for _ in 0..20 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn encode_wic_bitmap_to_jpeg_and_thumb(
    factory: &IWICImagingFactory,
    wic_bmp: &windows::Win32::Graphics::Imaging::IWICBitmapSource,
) -> windows::core::Result<(Vec<u8>, u32, u32, Vec<u8>)> {
    unsafe {
        let (mut w, mut h) = (0u32, 0u32);
        wic_bmp.GetSize(&mut w, &mut h)?;

        // Scale to <= 1024px wide JPEG for crisp lightweight 1 FPS Live streaming
        let max_dim = w.max(h).max(1) as f32;
        let scale = (1024.0 / max_dim).min(1.0);
        let dst_w = ((w as f32 * scale).round() as u32).max(1);
        let dst_h = ((h as f32 * scale).round() as u32).max(1);
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(wic_bmp, dst_w, dst_h, WICBitmapInterpolationModeFant)?;

        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(dst_w, dst_h)?;
        let src: IWICBitmapSource = scaler.cast()?;
        frame.WriteSource(&src, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;

        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        let sz = stat.cbSize as usize;
        let mut jpeg = vec![0u8; sz];
        let mut rd = 0u32;
        let _ = stream.Read(jpeg.as_mut_ptr() as *mut _, sz as u32, Some(&mut rd));
        jpeg.truncate(rd as usize);

        // Also grab a crisp 160px wide preview thumbnail in BGRA for the notch Live card
        let tw = 160u32;
        let th = ((dst_h as f32 / dst_w as f32) * tw as f32).round().clamp(54.0, 108.0) as u32;
        let t_scaler = factory.CreateBitmapScaler()?;
        t_scaler.Initialize(wic_bmp, tw, th, WICBitmapInterpolationModeFant)?;
        let conv = factory.CreateFormatConverter()?;
        conv.Initialize(
            &t_scaler,
            &GUID_WICPixelFormat32bppBGRA,
            windows::Win32::Graphics::Imaging::WICBitmapDitherTypeNone,
            None,
            0.0,
            windows::Win32::Graphics::Imaging::WICBitmapPaletteTypeCustom,
        )?;
        let mut tbuf = vec![0u8; (tw * th * 4) as usize];
        conv.CopyPixels(std::ptr::null(), tw * 4, &mut tbuf)?;
        for px in tbuf.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Ok((jpeg, tw, th, tbuf))
    }
}

fn capture_monitor_jpeg_and_thumb(mon_rect: RECT) -> Result<(Vec<u8>, u32, u32, Vec<u8>), String> {
    let mw = (mon_rect.right - mon_rect.left).max(640);
    let mh = (mon_rect.bottom - mon_rect.top).max(360);
    unsafe {
        let did_com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let hdc_screen = GetDC(None);
        if hdc_screen.is_invalid() {
            if did_com {
                CoUninitialize();
            }
            return Err("No active desktop DC (locked or headless session)".into());
        }
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let bmp = CreateCompatibleBitmap(hdc_screen, mw, mh);
        if hdc_mem.is_invalid() || bmp.is_invalid() {
            if !bmp.is_invalid() {
                let _ = DeleteObject(bmp.into());
            }
            if !hdc_mem.is_invalid() {
                let _ = DeleteDC(hdc_mem);
            }
            let _ = ReleaseDC(None, hdc_screen);
            if did_com {
                CoUninitialize();
            }
            return Err("Screen compatible bitmap allocation failed".into());
        }
        let old = SelectObject(hdc_mem, bmp.into());
        let blt_ok = BitBlt(hdc_mem, 0, 0, mw, mh, Some(hdc_screen), mon_rect.left, mon_rect.top, SRCCOPY).is_ok();
        let blt_err = if blt_ok { 0 } else { windows::Win32::Foundation::GetLastError().0 };
        SelectObject(hdc_mem, old);
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);

        if !blt_ok {
            let _ = DeleteObject(bmp.into());
            if did_com {
                CoUninitialize();
            }
            return Err(format!("BitBlt screen capture failed (win32 err {blt_err})"));
        }

        let res = (|| -> windows::core::Result<(Vec<u8>, u32, u32, Vec<u8>)> {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let wic_bmp =
                factory.CreateBitmapFromHBITMAP(bmp, windows::Win32::Graphics::Gdi::HPALETTE::default(), WICBitmapUseAlpha)?;
            let src: IWICBitmapSource = wic_bmp.cast()?;
            encode_wic_bitmap_to_jpeg_and_thumb(&factory, &src)
        })();

        let _ = DeleteObject(bmp.into());
        if did_com {
            CoUninitialize();
        }
        res.map_err(|e| format!("Screen JPEG encode failed: {e}"))
    }
}

fn compute_pcm_rms(pcm_le: &[u8]) -> f32 {
    if pcm_le.len() < 2 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    let mut cnt = 0usize;
    for c in pcm_le.chunks_exact(2) {
        let s = i16::from_le_bytes([c[0], c[1]]) as f64 / 32768.0;
        sum += s * s;
        cnt += 1;
    }
    if cnt == 0 {
        return 0.0;
    }
    ((sum / cnt as f64).sqrt() * 4.2).clamp(0.0, 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_live_setup_and_media_payloads() {
        let setup = build_live_setup_json("gemini-3.8-live", "Aoede");
        let v: Value = serde_json::from_str(&setup).unwrap();
        assert_eq!(v["setup"]["model"], "models/gemini-3.8-live");
        assert_eq!(v["setup"]["generationConfig"]["responseModalities"][0], "AUDIO");
        assert!(v["setup"]["inputAudioTranscription"].is_object());
        assert!(v["setup"]["outputAudioTranscription"].is_object());

        let aud = build_live_audio_chunk_json(&[0, 1, 2, 3]);
        let va: Value = serde_json::from_str(&aud).unwrap();
        assert_eq!(va["realtimeInput"]["audio"]["mimeType"], "audio/pcm;rate=16000");

        let vid = build_live_video_frame_json(&[0xFF, 0xD8, 0xFF]);
        let vv: Value = serde_json::from_str(&vid).unwrap();
        assert_eq!(vv["realtimeInput"]["video"]["mimeType"], "image/jpeg");
    }

    #[test]
    fn parses_live_setup_audio_transcript_and_interruption() {
        let b64 = base64::encode(&[10u8, 0, 20, 0]);
        let s_setup = r#"{"setupComplete":{}}"#;
        assert_eq!(parse_live_server_message(s_setup), vec![LiveServerEvent::SetupComplete]);

        let s_turn = json!({
            "serverContent": {
                "interrupted": false,
                "inputTranscription": { "text": "What is on my screen?" },
                "outputTranscription": { "text": "I see VS Code open." },
                "modelTurn": {
                    "parts": [
                        { "inlineData": { "mimeType": "audio/pcm;rate=24000", "data": b64 } }
                    ]
                },
                "turnComplete": true
            }
        })
        .to_string();
        let evs = parse_live_server_message(&s_turn);
        assert!(evs.contains(&LiveServerEvent::InputTranscript("What is on my screen?".into())));
        assert!(evs.contains(&LiveServerEvent::OutputTranscript("I see VS Code open.".into())));
        assert!(evs.contains(&LiveServerEvent::AudioPcm(vec![10, 0, 20, 0])));
        assert!(evs.contains(&LiveServerEvent::TurnComplete));

        let s_int = r#"{"serverContent":{"interrupted":true}}"#;
        assert_eq!(parse_live_server_message(s_int), vec![LiveServerEvent::Interrupted]);
    }

    #[test]
    fn live_audio_queue_clears_cleanly_on_interrupt() {
        let mut q = LiveAudioQueue::default();
        q.push_pcm_bytes(&vec![42u8; 4096]);
        assert_eq!(q.samples.len(), 2048);
        q.clear_on_interrupt();
        assert!(q.samples.is_empty());
        assert!(q.reset_requested);
    }

    #[test]
    fn live_audio_queue_prebuffers_and_flushes_turn_tail() {
        let mut q = LiveAudioQueue::default();
        let mut out = Vec::new();
        // Push 50ms (1200 samples = 2400 bytes) -> still prebuffering until 100ms
        q.push_pcm_bytes(&vec![1u8; 2400]);
        assert!(!q.pop_slot_into(&mut out, false));

        // Push another 60ms (1440 samples = 2880 bytes -> total 2640 > 2400 samples) -> starts playing 40ms slot
        q.push_pcm_bytes(&vec![2u8; 2880]);
        assert!(q.pop_slot_into(&mut out, false));
        assert_eq!(out.len(), LIVE_SLOT_SAMPLES * 2);

        // Drain full slots, leave short <40ms tail -> held until TurnComplete, then flushed with pad
        let _ = q.pop_slot_into(&mut out, true);
        let rem = q.samples.len();
        assert!(rem > 0 && rem < LIVE_SLOT_SAMPLES);
        q.mark_turn_complete();
        assert!(q.pop_slot_into(&mut out, true));
        assert!(out.len() >= rem * 2);
        assert!(q.samples.is_empty());
    }

    #[test]
    fn live_mic_vad_gates_speaker_echo_until_barge_in() {
        let mut streak = 0u8;
        // Normal speaker echo below barge-in threshold is suppressed while speaker is active
        assert!(!should_forward_mic_chunk(0.14, true, &mut streak));
        assert!(!should_forward_mic_chunk(0.18, true, &mut streak));
        // Single loud transient shouldn't trigger barge-in
        assert!(!should_forward_mic_chunk(0.30, true, &mut streak));
        // Two consecutive loud chunks confirm true user barge-in
        assert!(should_forward_mic_chunk(0.30, true, &mut streak));
        // Once speaker stops, normal soft voice forwards immediately
        assert!(should_forward_mic_chunk(0.05, false, &mut streak));
        assert_eq!(streak, 0);
    }

    #[test]
    #[ignore = "hits live Gemini Vision OCR, Image Generation, and Live WebSocket APIs using DPAPI key"]
    fn live_gemini_vision_ocr_image_gen_and_live_ws_smoke() {
        let (cfg, key) = crate::config::load_config_and_key();
        assert!(!key.trim().is_empty(), "DPAPI Gemini key must be configured");

        // 1. Render dark-mode crisp text using GDI onto DIB -> test Offline WinRT OCR + Gemini Vision OCR
        let w = 360i32;
        let h = 90i32;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        unsafe {
            use windows::Win32::Graphics::Gdi::*;
            let hdc_scr = GetDC(None);
            let hdc = CreateCompatibleDC(Some(hdc_scr));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let hbm = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old = SelectObject(hdc, hbm.into());
            let bg = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00201C18));
            let rc = RECT { left: 0, top: 0, right: w, bottom: h };
            FillRect(hdc, &rc, bg);
            let _ = DeleteObject(bg.into());
            let font_w = to_wide("Segoe UI");
            let hf = CreateFontW(
                30,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                FONT_CHARSET(0),
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                FONT_QUALITY(5),
                0,
                PCWSTR(font_w.as_ptr()),
            );
            let oldf = SelectObject(hdc, hf.into());
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, windows::Win32::Foundation::COLORREF(0x00F5F5F5));
            let mut msg_w: Vec<u16> = "Hello MyNotch 2026".encode_utf16().collect();
            let mut tr = rc;
            DrawTextW(hdc, &mut msg_w, &mut tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            let _ = GdiFlush();
            std::ptr::copy_nonoverlapping(bits as *const u8, bgra.as_mut_ptr(), bgra.len());
            SelectObject(hdc, oldf);
            let _ = DeleteObject(hf.into());
            SelectObject(hdc, old);
            let _ = DeleteObject(hbm.into());
            let _ = DeleteDC(hdc);
            let _ = ReleaseDC(None, hdc_scr);
        }

        // Test Offline preprocessed OCR on dark-mode crop
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(
                windows::Win32::System::WinRT::RO_INIT_MULTITHREADED,
            );
        }
        let offline_txt = crate::win32::ocr::recognize_bgra_offline_with_lang(
            w as u32,
            h as u32,
            &bgra,
            crate::config::OcrLanguageMode::English,
        )
        .expect("Offline preprocessed dark-mode OCR failed");
        println!("Offline Dark-Mode OCR: {offline_txt:?}");
        assert!(offline_txt.contains("Hello") || offline_txt.contains("2026"));

        // Test Gemini Vision OCR on PNG
        let png = crate::win32::ocr::bgra_to_png_bytes(w as u32, h as u32, &bgra).unwrap();
        let vis_res = crate::widgets::gemini::extract_text_via_gemini_vision(
            &key,
            &png,
            crate::config::OcrLanguageMode::Auto,
        );
        match &vis_res {
            Ok(vis_txt) => {
                println!("Gemini Vision OCR: {vis_txt:?}");
                assert!(vis_txt.contains("Hello") && vis_txt.contains("2026"));
            }
            Err(e) => println!("Gemini Vision OCR error: {e}"),
        }

        // 2. Live Gemini Model Discovery smoke test
        let chat_models = crate::widgets::gemini::fetch_all_models_http(&key).unwrap_or_default();
        println!("Discovered Chat models (top 6): {:?}", &chat_models[..chat_models.len().min(6)]);
        let disc_live = crate::widgets::gemini::discovered_live_models();
        println!("Discovered Live models: {disc_live:?}");

        // 3. WIC JPEG + preview thumbnail encoding + Screen capture check + Live Gemini WebSocket handshake (`setupComplete` + realtime frame)
        let synth_jpeg = unsafe {
            let did_com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let mem_bmp = factory
                .CreateBitmapFromMemory(
                    w as u32,
                    h as u32,
                    &GUID_WICPixelFormat32bppBGRA,
                    (w * 4) as u32,
                    &bgra,
                )
                .unwrap();
            let src: IWICBitmapSource = mem_bmp.cast().unwrap();
            let (j, tw, th, tbgra) = encode_wic_bitmap_to_jpeg_and_thumb(&factory, &src).unwrap();
            if did_com {
                CoUninitialize();
            }
            assert!(j.starts_with(&[0xFF, 0xD8]) && tbgra.len() == (tw * th * 4) as usize);
            println!("WIC JPEG + Live thumb verified: {} bytes JPEG, {}x{} BGRA thumb", j.len(), tw, th);
            j
        };
        match capture_monitor_jpeg_and_thumb(RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        }) {
            Ok((jpeg, tw, th, tbgra)) => {
                println!(
                    "Captured live monitor JPEG: {} bytes, preview {}x{} ({} bgra bytes)",
                    jpeg.len(),
                    tw,
                    th,
                    tbgra.len()
                );
                assert!(jpeg.starts_with(&[0xFF, 0xD8]) && tbgra.len() == (tw * th * 4) as usize);
            }
            Err(e) => {
                println!("Screen JPEG capture note (expected if desktop locked/headless): {e}");
            }
        }

        let live_model = disc_live
            .into_iter()
            .chain(cfg.effective_live_models())
            .next()
            .unwrap_or_else(|| "gemini-3.8-live".into());
        let ws_path = format!(
            "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent?key={}",
            key.trim()
        );
        let (hs, hc, hw) = open_winhttp_websocket(&ws_path).expect("Live WebSocket upgrade failed");
        let setup_json = build_live_setup_json(&live_model, "Aoede");
        ws_send_utf8(hw.0, &setup_json).expect("Live setup send failed");

        let mut buf = vec![0u8; 32_768];
        let mut rd = 0u32;
        let mut bt = WINHTTP_WEB_SOCKET_BUFFER_TYPE::default();
        let rc_ws = unsafe { WinHttpWebSocketReceive(hw.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut rd, &mut bt) };
        assert_eq!(rc_ws, 0, "WinHttpWebSocketReceive failed: {rc_ws}");
        let resp_str = std::str::from_utf8(&buf[..rd as usize]).unwrap_or("");
        println!("Gemini Live WS setup response ({live_model}, {bt:?}): {resp_str}");
        let evs = parse_live_server_message(resp_str);
        assert!(evs.contains(&LiveServerEvent::SetupComplete), "expected setupComplete, got: {evs:?}");

        let frame_msg = build_live_video_frame_json(&synth_jpeg);
        ws_send_utf8(hw.0, &frame_msg).expect("Live realtimeInput image frame send failed");

        unsafe {
            let _ = WinHttpWebSocketClose(hw.0, WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS.0 as u16, None, 0);
            let _ = WinHttpCloseHandle(hw.0);
            let _ = WinHttpCloseHandle(hc.0);
            let _ = WinHttpCloseHandle(hs.0);
        }
        vis_res.expect("Gemini Vision OCR failed");
    }
}
