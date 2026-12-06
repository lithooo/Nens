//! Natural Neural Text-to-Speech Engine (Arabic & English) powered by Gemini Neural TTS API
//! with auto language detection, live 4-band equalizer telemetry, and native WinMM `waveOutOpen` playback.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use serde_json::{json, Value};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{
    waveOutClose, waveOutOpen, waveOutPause, waveOutPrepareHeader, waveOutReset, waveOutRestart,
    waveOutUnprepareHeader, waveOutWrite, HWAVEOUT, MIDI_WAVE_OPEN_TYPE, WAVEFORMATEX, WAVEHDR,
    WAVE_MAPPER,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetThreadPriority, WaitForSingleObject,
    THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::config::TtsVoicePref;
use crate::logger;
use crate::render::markdown::{contains_arabic_rtl, strip_for_tts};
use crate::util::base64;
use crate::widgets::gemini::{
    discovered_tts_models, format_human_gemini_error, is_model_in_cooldown, mark_model_cooldown,
    winhttp_request_with_stop,
};

pub const WM_APP_TTS_EVENT: u32 = 0x8000 + 49;
const CALLBACK_EVENT_FLAG: u32 = 0x0005_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TtsLanguage {
    Arabic,
    English,
}

impl TtsLanguage {
    pub fn label(self) -> &'static str {
        match self {
            TtsLanguage::Arabic => "AR",
            TtsLanguage::English => "EN",
        }
    }
}

pub fn detect_tts_language(text: &str) -> TtsLanguage {
    let mut arabic_chars = 0usize;
    let mut latin_chars = 0usize;
    for c in text.chars() {
        let u = c as u32;
        if matches!(u, 0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF) {
            arabic_chars += 1;
        } else if c.is_ascii_alphabetic() {
            latin_chars += 1;
        }
    }
    if arabic_chars > 0 && (arabic_chars * 4 >= latin_chars || contains_arabic_rtl(text) && arabic_chars >= 6) {
        TtsLanguage::Arabic
    } else {
        TtsLanguage::English
    }
}

#[derive(Debug, Clone, Default)]
pub struct TtsPlaybackState {
    pub turn_idx: Option<usize>,
    pub loading: bool,
    pub playing: bool,
    pub paused: bool,
    pub bars: [f32; 4],
    pub last_error: Option<String>,
}

const TTS_PCM_CACHE_CAP: usize = 16;
type TtsPcmCache = VecDeque<(String, u32, u16, Vec<i16>)>;

static LAST_WORKING_TTS_MODEL: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn lru_cache_get(cache: &Mutex<TtsPcmCache>, key: &str) -> Option<(u32, u16, Vec<i16>)> {
    let mut g = cache.lock().ok()?;
    let idx = g.iter().position(|(k, _, _, _)| k == key)?;
    let entry = g.remove(idx)?;
    let out = (entry.1, entry.2, entry.3.clone());
    g.push_back(entry);
    Some(out)
}

fn lru_cache_put(cache: &Mutex<TtsPcmCache>, key: String, sr: u32, ch: u16, samples: Vec<i16>) {
    if samples.is_empty() {
        return;
    }
    if let Ok(mut g) = cache.lock() {
        if let Some(pos) = g.iter().position(|(k, _, _, _)| k == &key) {
            g.remove(pos);
        }
        while g.len() >= TTS_PCM_CACHE_CAP {
            g.pop_front();
        }
        g.push_back((key, sr, ch, samples));
    }
}

/// Splits English and Arabic prose into natural, latency-balanced sentence chunks so Chunk 0 plays ASAP.
pub(crate) fn split_tts_sentences(text: &str) -> Vec<String> {
    let normalized = text.trim();
    if normalized.is_empty() {
        return Vec::new();
    }

    let mut raw_segs: Vec<String> = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = normalized.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        cur.push(c);
        let is_first_chunk = raw_segs.is_empty();
        let min_len = if is_first_chunk { 24 } else { 42 };
        let max_len = if is_first_chunk { 155 } else { 340 };
        let soft_len = if is_first_chunk { 105 } else { 250 };
        let cur_len = cur.chars().count();

        let is_sentence_end = matches!(c, '.' | '!' | '?' | '؟' | '؛' | '\n');
        let next_is_boundary = i + 1 >= chars.len() || chars[i + 1].is_whitespace();
        let decimal_dot = c == '.'
            && i > 0
            && i + 1 < chars.len()
            && chars[i - 1].is_ascii_digit()
            && chars[i + 1].is_ascii_digit();

        let hit_strong = is_sentence_end && !decimal_dot && next_is_boundary && cur_len >= min_len;
        let hit_clause = cur_len >= soft_len && matches!(c, ',' | '،' | ';' | ':') && next_is_boundary;
        let hit_hard_cap = cur_len >= max_len && c.is_whitespace();

        if hit_strong || hit_clause || hit_hard_cap {
            let trimmed = cur.trim();
            if !trimmed.is_empty() {
                raw_segs.push(trimmed.to_string());
            }
            cur.clear();
        }
        i += 1;
    }
    let tail = cur.trim();
    if !tail.is_empty() {
        if raw_segs.len() >= 2 && tail.chars().count() < 22 {
            if let Some(last) = raw_segs.last_mut() {
                last.push(' ');
                last.push_str(tail);
            }
        } else if raw_segs.len() == 1 && raw_segs[0].chars().count() + tail.chars().count() < 150 {
            raw_segs[0].push(' ');
            raw_segs[0].push_str(tail);
        } else {
            raw_segs.push(tail.to_string());
        }
    }
    if raw_segs.is_empty() {
        vec![normalized.to_string()]
    } else {
        raw_segs
    }
}

pub struct TtsEngine {
    stop: Option<Arc<AtomicBool>>,
    paused: Arc<AtomicBool>,
    generation: Arc<AtomicU64>,
    pub state: Arc<Mutex<TtsPlaybackState>>,
    cache: Arc<Mutex<TtsPcmCache>>, // Multi-turn 16-entry LRU (key, rate, ch, samples)
}

impl TtsEngine {
    pub fn new() -> Self {
        Self {
            stop: None,
            paused: Arc::new(AtomicBool::new(false)),
            generation: Arc::new(AtomicU64::new(0)),
            state: Arc::new(Mutex::new(TtsPlaybackState::default())),
            cache: Arc::new(Mutex::new(VecDeque::with_capacity(TTS_PCM_CACHE_CAP))),
        }
    }

    pub fn snapshot(&self) -> TtsPlaybackState {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Cancels synthesis or audio playback instantaneously without blocking the UI thread.
    pub fn stop(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::SeqCst);
        }
        self.paused.store(false, Ordering::SeqCst);
        if let Ok(mut g) = self.state.lock() {
            *g = TtsPlaybackState::default();
        }
    }

    pub fn toggle_pause(&mut self) -> bool {
        let next = !self.paused.load(Ordering::SeqCst);
        self.paused.store(next, Ordering::SeqCst);
        if let Ok(mut g) = self.state.lock() {
            g.paused = next;
        }
        logger::event(&format!("[tts] paused={next}"));
        next
    }

    pub fn speak_turn(
        &mut self,
        hwnd: HWND,
        turn_idx: usize,
        raw_text: &str,
        api_key: &str,
        voice_pref: TtsVoicePref,
    ) {
        let current = self.snapshot();
        if current.turn_idx == Some(turn_idx) && (current.playing || current.loading) {
            self.toggle_pause();
            return;
        }

        self.stop();

        let spoken = strip_for_tts(raw_text);
        let trimmed: String = spoken.chars().take(2400).collect();
        if trimmed.trim().is_empty() {
            return;
        }
        if api_key.trim().is_empty() {
            if let Ok(mut g) = self.state.lock() {
                g.last_error = Some("Add Gemini API key in Settings to use Neural Read Aloud.".into());
            }
            logger::warn("[tts] skipped: Gemini API key is empty");
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_TTS_EVENT, WPARAM(0), LPARAM(0));
            }
            return;
        }

        let lang = detect_tts_language(&trimmed);
        let voice_name = voice_pref.gemini_voice().to_string();
        let cache_key = format!("{}|{}", voice_name, trimmed);

        if let Ok(mut g) = self.state.lock() {
            *g = TtsPlaybackState {
                turn_idx: Some(turn_idx),
                loading: true,
                playing: false,
                paused: false,
                bars: [0.22; 4],
                last_error: None,
            };
        }

        let cached_hit = lru_cache_get(&self.cache, &cache_key);

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let paused_bg = self.paused.clone();
        let state_bg = self.state.clone();
        let cache_bg = self.cache.clone();
        let cache_key_bg = cache_key;
        let api_key_owned = api_key.trim().to_string();
        let hwnd_raw = hwnd.0 as usize;
        let gen_counter = self.generation.clone();
        let my_gen = gen_counter.load(Ordering::SeqCst);

        self.stop = Some(stop);

        logger::event(&format!(
            "[tts] starting Neural TTS for turn #{turn_idx} (lang={}, voice={}, chars={}, cached={})",
            lang.label(),
            voice_name,
            trimmed.chars().count(),
            cached_hit.is_some()
        ));

        std::thread::spawn(move || {
            if let Some((sr, ch, pcm)) = cached_hit {
                if stop_bg.load(Ordering::Relaxed) || gen_counter.load(Ordering::SeqCst) != my_gen {
                    return;
                }
                let mut pcm_bytes = Vec::with_capacity(pcm.len() * 2);
                for &s in &pcm {
                    pcm_bytes.extend_from_slice(&s.to_le_bytes());
                }
                let stream = Arc::new((
                    Mutex::new(SharedPcmStream {
                        sample_rate: sr,
                        channels: ch,
                        pcm_bytes,
                        finished: true,
                    }),
                    Condvar::new(),
                ));
                if let Ok(mut g) = state_bg.lock() {
                    g.loading = false;
                    g.playing = true;
                    g.paused = paused_bg.load(Ordering::Relaxed);
                }
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_TTS_EVENT, WPARAM(0), LPARAM(0));
                }
                play_pcm_stream(hwnd_raw, &stream, &stop_bg, &paused_bg, &state_bg);
            } else {
                let segments = split_tts_sentences(&trimmed);
                if segments.is_empty() {
                    return;
                }

                // Synthesize segments in parallel (Chunk 0 first ASAP; Chunk 1+ queued concurrently)
                // while feeding a single persistent HWAVEOUT stream gaplessly.
                let total_segs = segments.len();
                let seg_slots: Arc<Vec<Mutex<Option<Result<(u32, u16, Vec<i16>), String>>>>> =
                    Arc::new((0..total_segs).map(|_| Mutex::new(None)).collect());
                let seg_ready = Arc::new((Mutex::new(0usize), Condvar::new()));

                // Kick off parallel pre-fetch of Chunk 1..N immediately alongside Chunk 0.
                if total_segs > 1 {
                    let api_pref = api_key_owned.clone();
                    let voice_pref_s = voice_name.clone();
                    let stop_pref = stop_bg.clone();
                    let slots_pref = seg_slots.clone();
                    let ready_pref = seg_ready.clone();
                    let segs_tail: Vec<String> = segments[1..].to_vec();
                    std::thread::Builder::new()
                        .name("MyNotchTtsPrefetch".into())
                        .spawn(move || {
                            // Keep up to 2 background requests in flight preserving chunk order cleanly.
                            let mut handles = Vec::with_capacity(segs_tail.len());
                            for (offset, seg_text) in segs_tail.into_iter().enumerate() {
                                let idx = offset + 1;
                                if stop_pref.load(Ordering::Relaxed) {
                                    break;
                                }
                                let ak = api_pref.clone();
                                let vn = voice_pref_s.clone();
                                let st = stop_pref.clone();
                                let sl = slots_pref.clone();
                                let rd = ready_pref.clone();
                                // Slight stagger on idx > 2 avoids saturating concurrent HTTP quota
                                if idx >= 3 {
                                    if let Some(prev_h) = handles.pop() {
                                        let _: Result<(), _> = std::thread::JoinHandle::join(prev_h);
                                    }
                                }
                                if let Ok(h) = std::thread::Builder::new()
                                    .name(format!("MyNotchTtsSeg{idx}"))
                                    .spawn(move || {
                                        let r = if st.load(Ordering::Relaxed) {
                                            Err("Cancelled".into())
                                        } else {
                                            synthesize_gemini_tts_cancellable(&ak, &seg_text, lang, &vn, &st)
                                        };
                                        if let Ok(mut g) = sl[idx].lock() {
                                            *g = Some(r);
                                        }
                                        let (lk, cv) = &*rd;
                                        if let Ok(mut seq) = lk.lock() {
                                            *seq = seq.wrapping_add(1);
                                            cv.notify_all();
                                        }
                                    })
                                {
                                    handles.push(h);
                                }
                            }
                            for h in handles {
                                let _ = h.join();
                            }
                        })
                        .ok();
                }

                // Synthesize Sentence 0 immediately on this coordinator thread.
                let first_res = synthesize_gemini_tts_cancellable(
                    &api_key_owned,
                    &segments[0],
                    lang,
                    &voice_name,
                    &stop_bg,
                );
                if stop_bg.load(Ordering::Relaxed) || gen_counter.load(Ordering::SeqCst) != my_gen {
                    return;
                }

                let (base_sr, base_ch, first_pcm) = match first_res {
                    Ok(v) => v,
                    Err(e) => {
                        logger::error(&format!("[tts] synthesis failed on chunk 0: {e}"));
                        if let Ok(mut g) = state_bg.lock() {
                            g.loading = false;
                            g.playing = false;
                            g.turn_idx = None;
                            g.last_error = Some(e);
                        }
                        unsafe {
                            let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_TTS_EVENT, WPARAM(0), LPARAM(0));
                        }
                        return;
                    }
                };

                let mut full_pcm_cache = first_pcm.clone();
                let mut init_bytes = Vec::with_capacity(first_pcm.len() * 2);
                for &s in &first_pcm {
                    init_bytes.extend_from_slice(&s.to_le_bytes());
                }

                let stream = Arc::new((
                    Mutex::new(SharedPcmStream {
                        sample_rate: base_sr,
                        channels: base_ch,
                        pcm_bytes: init_bytes,
                        finished: total_segs == 1,
                    }),
                    Condvar::new(),
                ));

                // Spawn background assembler that feeds Chunk 1..N into SharedPcmStream as soon as ready.
                let full_pcm_collector = Arc::new(Mutex::new(Some(full_pcm_cache.clone())));
                if total_segs > 1 {
                    let stream_feed = stream.clone();
                    let stop_feed = stop_bg.clone();
                    let slots_feed = seg_slots.clone();
                    let ready_feed = seg_ready.clone();
                    let cache_feed = cache_bg.clone();
                    let cache_key_feed = cache_key_bg.clone();
                    let full_col = full_pcm_collector.clone();
                    std::thread::Builder::new()
                        .name("MyNotchTtsFeed".into())
                        .spawn(move || {
                            let mut all_ok = true;
                            for idx in 1..total_segs {
                                let chunk_res = loop {
                                    if stop_feed.load(Ordering::Relaxed) {
                                        all_ok = false;
                                        break None;
                                    }
                                    if let Ok(mut g) = slots_feed[idx].lock() {
                                        if let Some(res) = g.take() {
                                            break Some(res);
                                        }
                                    }
                                    let (lk, cv) = &*ready_feed;
                                    if let Ok(guard) = lk.lock() {
                                        let _ = cv.wait_timeout(guard, std::time::Duration::from_millis(60));
                                    }
                                };
                                match chunk_res {
                                    Some(Ok((sr_i, ch_i, pcm_i))) => {
                                        let aligned = resample_pcm_to(&pcm_i, sr_i, ch_i, base_sr, base_ch);
                                        if let Ok(mut fc) = full_col.lock() {
                                            if let Some(ref mut vec_all) = *fc {
                                                vec_all.extend_from_slice(&aligned);
                                            }
                                        }
                                        let (lk, cv) = &*stream_feed;
                                        if let Ok(mut st) = lk.lock() {
                                            st.pcm_bytes.reserve(aligned.len() * 2);
                                            for &s in &aligned {
                                                st.pcm_bytes.extend_from_slice(&s.to_le_bytes());
                                            }
                                            cv.notify_all();
                                        }
                                    }
                                    Some(Err(e)) => {
                                        all_ok = false;
                                        logger::warn(&format!("[tts] trailing chunk #{idx} failed: {e}"));
                                        break;
                                    }
                                    None => break,
                                }
                            }
                            let (lk, cv) = &*stream_feed;
                            if let Ok(mut st) = lk.lock() {
                                st.finished = true;
                                cv.notify_all();
                            }
                            if all_ok && !stop_feed.load(Ordering::Relaxed) {
                                if let Ok(mut fc) = full_col.lock() {
                                    if let Some(all_samples) = fc.take() {
                                        lru_cache_put(&cache_feed, cache_key_feed, base_sr, base_ch, all_samples);
                                    }
                                }
                            }
                        })
                        .ok();
                } else if !stop_bg.load(Ordering::Relaxed) {
                    lru_cache_put(&cache_bg, cache_key_bg, base_sr, base_ch, full_pcm_cache.drain(..).collect());
                }

                if let Ok(mut g) = state_bg.lock() {
                    g.loading = false;
                    g.playing = true;
                    g.paused = paused_bg.load(Ordering::Relaxed);
                }
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_TTS_EVENT, WPARAM(0), LPARAM(0));
                }
                play_pcm_stream(hwnd_raw, &stream, &stop_bg, &paused_bg, &state_bg);
            }

            if !stop_bg.load(Ordering::Relaxed) && gen_counter.load(Ordering::SeqCst) == my_gen {
                if let Ok(mut g) = state_bg.lock() {
                    g.loading = false;
                    g.playing = false;
                    g.paused = false;
                    g.turn_idx = None;
                    g.bars = [0.15; 4];
                }
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_TTS_EVENT, WPARAM(0), LPARAM(0));
                }
            }
        });
    }
}

impl Drop for TtsEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn candidate_tts_models() -> Vec<String> {
    let mut out = Vec::new();
    let sticky = LAST_WORKING_TTS_MODEL.get_or_init(|| Mutex::new(None));
    if let Ok(sg) = sticky.lock() {
        if let Some(ref m) = *sg {
            if !is_model_in_cooldown(m) {
                out.push(m.clone());
            }
        }
    }
    for m in discovered_tts_models() {
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&m)) {
            out.push(m);
        }
    }
    for fallback in [
        "gemini-2.5-flash-preview-tts",
        "gemini-3.8-flash-tts",
        "gemini-3.1-flash-tts",
        "gemini-2.5-flash-tts",
        "gemini-2.5-pro-preview-tts",
    ] {
        if !out.iter().any(|m| m.eq_ignore_ascii_case(fallback)) {
            out.push(fallback.to_string());
        }
    }
    let non_cooled: Vec<String> = out
        .iter()
        .filter(|m| !is_model_in_cooldown(m))
        .cloned()
        .collect();
    if non_cooled.is_empty() {
        out
    } else {
        non_cooled
    }
}

fn build_tts_request_body(spoken_text: &str, voice_name: &str) -> Value {
    // Pass the sanitized prose transcript directly with zero meta-instructions so the TTS model
    // speaks only the reply content and never reads script instructions aloud.
    json!({
        "contents": [{
            "role": "user",
            "parts": [{ "text": spoken_text }]
        }],
        "generationConfig": {
            "responseModalities": ["AUDIO"],
            "speechConfig": {
                "voiceConfig": {
                    "prebuiltVoiceConfig": {
                        "voiceName": voice_name
                    }
                }
            }
        }
    })
}

fn synthesize_gemini_tts_cancellable(
    api_key: &str,
    spoken_text: &str,
    _lang: TtsLanguage,
    voice_name: &str,
    stop: &AtomicBool,
) -> Result<(u32, u16, Vec<i16>), String> {
    let body = build_tts_request_body(spoken_text, voice_name);
    let body_bytes = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
    let headers = format!(
        "Content-Type: application/json\r\nx-goog-api-key: {}\r\n",
        api_key.trim()
    );

    let mut last_err = String::from("No TTS model available");
    for model in candidate_tts_models() {
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let path = format!("/v1beta/models/{model}:generateContent");
        match winhttp_request_with_stop(
            "POST",
            "generativelanguage.googleapis.com",
            &path,
            &headers,
            &body_bytes,
            Some(stop),
        ) {
            Ok((status, raw_json)) => {
                if status >= 200 && status < 300 {
                    match parse_tts_audio_response(&raw_json) {
                        Ok(parsed) => {
                            let sticky = LAST_WORKING_TTS_MODEL.get_or_init(|| Mutex::new(None));
                            if let Ok(mut sg) = sticky.lock() {
                                *sg = Some(model.clone());
                            }
                            logger::info(&format!(
                                "[tts] synthesized {} samples at {}Hz via {model}",
                                parsed.2.len(),
                                parsed.0
                            ));
                            return Ok(parsed);
                        }
                        Err(e) => last_err = e,
                    }
                } else {
                    last_err = format_human_gemini_error(status, &raw_json);
                    if status == 429 || status == 404 {
                        mark_model_cooldown(&model);
                    }
                    logger::info(&format!("[tts] skipping {model}: HTTP {status}"));
                    if status == 401 || status == 403 {
                        return Err(last_err);
                    }
                }
            }
            Err(e) => {
                if stop.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                last_err = e;
            }
        }
    }
    Err(last_err)
}

#[allow(dead_code)]
fn synthesize_gemini_tts(
    api_key: &str,
    spoken_text: &str,
    lang: TtsLanguage,
    voice_name: &str,
) -> Result<(u32, u16, Vec<i16>), String> {
    let never_stop = AtomicBool::new(false);
    synthesize_gemini_tts_cancellable(api_key, spoken_text, lang, voice_name, &never_stop)
}

pub fn parse_tts_audio_response(raw_json: &str) -> Result<(u32, u16, Vec<i16>), String> {
    let val: Value = serde_json::from_str(raw_json).map_err(|e| format!("TTS JSON: {e}"))?;
    let parts = val["candidates"][0]["content"]["parts"]
        .as_array()
        .ok_or_else(|| "Missing TTS audio parts".to_string())?;
    for p in parts {
        let inline = p.get("inlineData").or_else(|| p.get("inline_data"));
        let Some(idata) = inline else {
            continue;
        };
        let mime = idata["mimeType"]
            .as_str()
            .or_else(|| idata["mime_type"].as_str())
            .unwrap_or("audio/L16;rate=24000");
        let b64 = idata["data"].as_str().unwrap_or("");
        if b64.is_empty() {
            continue;
        }
        let bytes = base64::decode(b64).ok_or_else(|| "Invalid TTS base64 audio".to_string())?;
        if mime.to_ascii_lowercase().contains("wav") || bytes.starts_with(b"RIFF") {
            return decode_wav_pcm(&bytes);
        }
        let rate = parse_rate_from_mime(mime).unwrap_or(24_000);
        let samples: Vec<i16> = bytes
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        if !samples.is_empty() {
            return Ok((rate, 1, samples));
        }
    }
    Err("Gemini response contained no audio payload".into())
}

fn parse_rate_from_mime(mime: &str) -> Option<u32> {
    for part in mime.split(';') {
        let t = part.trim();
        if let Some(v) = t.strip_prefix("rate=") {
            if let Ok(r) = v.trim().parse::<u32>() {
                return Some(r.clamp(8000, 96000));
            }
        }
    }
    None
}

fn decode_wav_pcm(wav: &[u8]) -> Result<(u32, u16, Vec<i16>), String> {
    if wav.len() < 44 || !wav.starts_with(b"RIFF") {
        return Err("Invalid WAV header".into());
    }
    let ch = u16::from_le_bytes([wav[22], wav[23]]).max(1);
    let rate = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]).max(8000);
    let mut pos = 12usize;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let sz = u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        pos += 8;
        if id == b"data" {
            let end = (pos + sz).min(wav.len());
            let samples: Vec<i16> = wav[pos..end]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect();
            return Ok((rate, ch, samples));
        }
        pos = pos.saturating_add(sz);
    }
    Err("No data chunk in WAV".into())
}

struct SharedPcmStream {
    sample_rate: u32,
    channels: u16,
    pcm_bytes: Vec<u8>,
    finished: bool,
}

fn resample_pcm_to(
    samples: &[i16],
    src_sr: u32,
    src_ch: u16,
    dst_sr: u32,
    dst_ch: u16,
) -> Vec<i16> {
    if samples.is_empty() || (src_sr == dst_sr && src_ch == dst_ch) {
        return samples.to_vec();
    }
    let sc = src_ch.max(1) as usize;
    let dc = dst_ch.max(1) as usize;
    let src_frames = samples.len() / sc;
    if src_frames == 0 {
        return Vec::new();
    }
    let ratio = dst_sr.max(8_000) as f64 / src_sr.max(8_000) as f64;
    let dst_frames = ((src_frames as f64) * ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(dst_frames * dc);
    for df in 0..dst_frames {
        let pos = (df as f64) / ratio;
        let i0 = (pos.floor() as usize).min(src_frames - 1);
        let i1 = (i0 + 1).min(src_frames - 1);
        let frac = pos - (i0 as f64);
        for c in 0..dc {
            let src_c = c.min(sc - 1);
            let s0 = samples[i0 * sc + src_c] as f64;
            let s1 = samples[i1 * sc + src_c] as f64;
            let val = (s0 + (s1 - s0) * frac).round().clamp(-32768.0, 32767.0) as i16;
            out.push(val);
        }
    }
    out
}

fn play_pcm_stream(
    hwnd_raw: usize,
    stream: &Arc<(Mutex<SharedPcmStream>, Condvar)>,
    stop: &AtomicBool,
    paused: &AtomicBool,
    state: &Mutex<TtsPlaybackState>,
) {
    let (sample_rate, channels) = {
        let Ok(st) = stream.0.lock() else {
            return;
        };
        if st.pcm_bytes.is_empty() && st.finished {
            return;
        }
        (st.sample_rate, st.channels)
    };

    unsafe {
        // Elevate audio pump priority cleanly to prevent OS scheduler preemption underruns.
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);

        let Ok(event) = CreateEventW(None, false, false, None) else {
            return;
        };
        let wfx = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: channels,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: sample_rate * (channels as u32) * 2,
            nBlockAlign: channels * 2,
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

        const RING_SLOTS: usize = 4;
        const WHDR_DONE_BIT: u32 = 0x0000_0001;
        let frame_samples = ((sample_rate as usize) * (channels as usize) * 180 / 1000).max(2048);
        let frame_bytes = frame_samples * 2;
        let hdr_sz = std::mem::size_of::<WAVEHDR>() as u32;

        struct RingSlot {
            buf: Vec<u8>,
            hdr: Box<WAVEHDR>,
            active: bool,
            start_sample: usize,
            sample_count: usize,
        }

        let mut slots: Vec<RingSlot> = (0..RING_SLOTS)
            .map(|_| RingSlot {
                buf: Vec::with_capacity(frame_bytes),
                hdr: Box::new(WAVEHDR::default()),
                active: false,
                start_sample: 0,
                sample_count: 0,
            })
            .collect();

        let mut next_byte = 0usize;

        let pull_next_slice = |offset: usize, dst: &mut Vec<u8>| -> (bool, bool) {
            if let Ok(st) = stream.0.lock() {
                let avail = st.pcm_bytes.len();
                let aligned_avail = avail & !1usize;
                if offset < aligned_avail {
                    let end = (offset + frame_bytes).min(aligned_avail);
                    dst.clear();
                    dst.extend_from_slice(&st.pcm_bytes[offset..end]);
                    return (true, st.finished);
                }
                return (false, st.finished);
            }
            (false, true)
        };

        // Pre-fill available Chunk 0 frames (up to 4 x 180ms = 720ms) immediately before starting pump.
        for slot in &mut slots {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let (got, _) = pull_next_slice(next_byte, &mut slot.buf);
            if !got {
                break;
            }
            let len_b = slot.buf.len();
            slot.start_sample = next_byte / 2;
            slot.sample_count = len_b / 2;
            *slot.hdr = WAVEHDR {
                lpData: windows::core::PSTR(slot.buf.as_mut_ptr()),
                dwBufferLength: len_b as u32,
                ..Default::default()
            };
            if waveOutPrepareHeader(hwo, slot.hdr.as_mut(), hdr_sz) == 0
                && waveOutWrite(hwo, slot.hdr.as_mut(), hdr_sz) == 0
            {
                slot.active = true;
            }
            next_byte += len_b;
        }

        let mut was_paused = false;
        let mut last_bar_emit = std::time::Instant::now();
        let mut cur_rms = 0.25_f32;
        let mut cur_sample_cursor = 0usize;

        while !stop.load(Ordering::Relaxed) {
            let is_p = paused.load(Ordering::Relaxed);
            if is_p != was_paused {
                was_paused = is_p;
                if is_p {
                    let _ = waveOutPause(hwo);
                    if let Ok(mut g) = state.lock() {
                        g.bars = [0.14; 4];
                    }
                    let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_TTS_EVENT, WPARAM(0), LPARAM(0));
                } else {
                    let _ = waveOutRestart(hwo);
                }
            }
            if is_p {
                std::thread::sleep(std::time::Duration::from_millis(40));
                continue;
            }

            let mut any_active = false;
            let mut stream_finished = false;
            for slot in &mut slots {
                if !slot.active {
                    let (got, fin) = pull_next_slice(next_byte, &mut slot.buf);
                    stream_finished |= fin;
                    if got && !stop.load(Ordering::Relaxed) {
                        let len_b = slot.buf.len();
                        slot.start_sample = next_byte / 2;
                        slot.sample_count = len_b / 2;
                        *slot.hdr = WAVEHDR {
                            lpData: windows::core::PSTR(slot.buf.as_mut_ptr()),
                            dwBufferLength: len_b as u32,
                            ..Default::default()
                        };
                        if waveOutPrepareHeader(hwo, slot.hdr.as_mut(), hdr_sz) == 0
                            && waveOutWrite(hwo, slot.hdr.as_mut(), hdr_sz) == 0
                        {
                            slot.active = true;
                        }
                        next_byte += len_b;
                    }
                } else if (slot.hdr.dwFlags & WHDR_DONE_BIT) != 0 {
                    let _ = waveOutUnprepareHeader(hwo, slot.hdr.as_mut(), hdr_sz);
                    slot.active = false;
                    cur_sample_cursor = slot.start_sample + slot.sample_count;

                    if !stop.load(Ordering::Relaxed) {
                        let (got, fin) = pull_next_slice(next_byte, &mut slot.buf);
                        stream_finished |= fin;
                        if got {
                            let len_b = slot.buf.len();
                            slot.start_sample = next_byte / 2;
                            slot.sample_count = len_b / 2;
                            *slot.hdr = WAVEHDR {
                                lpData: windows::core::PSTR(slot.buf.as_mut_ptr()),
                                dwBufferLength: len_b as u32,
                                ..Default::default()
                            };
                            if waveOutPrepareHeader(hwo, slot.hdr.as_mut(), hdr_sz) == 0
                                && waveOutWrite(hwo, slot.hdr.as_mut(), hdr_sz) == 0
                            {
                                slot.active = true;
                            }
                            next_byte += len_b;
                        }
                    }
                }
                if slot.active {
                    any_active = true;
                }
            }

            let (avail_bytes, fin_now) = stream
                .0
                .lock()
                .map(|st| (st.pcm_bytes.len() & !1usize, st.finished))
                .unwrap_or((next_byte, true));
            stream_finished |= fin_now;

            if !any_active && next_byte >= avail_bytes {
                if stream_finished {
                    break;
                }
                // Wait briefly for next prefetched sentence chunk to arrive cleanly.
                let (lk, cv) = &**stream;
                if let Ok(g) = lk.lock() {
                    if (g.pcm_bytes.len() & !1usize) <= next_byte && !g.finished {
                        let _ = cv.wait_timeout(g, std::time::Duration::from_millis(32));
                    }
                }
                continue;
            }

            if last_bar_emit.elapsed().as_millis() >= 45 {
                last_bar_emit = std::time::Instant::now();
                if let Ok(st) = stream.0.lock() {
                    let total_samples = st.pcm_bytes.len() / 2;
                    if total_samples > 0 {
                        let win_start = cur_sample_cursor.min(total_samples - 1);
                        let win_end = (win_start + 512).min(total_samples);
                        let b0 = win_start * 2;
                        let b1 = win_end * 2;
                        if b1 > b0 {
                            let mut e = 0.0_f64;
                            let mut cnt = 0usize;
                            for ch_b in st.pcm_bytes[b0..b1].chunks_exact(2) {
                                let f = i16::from_le_bytes([ch_b[0], ch_b[1]]) as f64 / 32768.0;
                                e += f * f;
                                cnt += 1;
                            }
                            if cnt > 0 {
                                let target_rms =
                                    ((e / cnt as f64).sqrt() * 3.8).clamp(0.12, 1.0) as f32;
                                cur_rms = cur_rms * 0.45 + target_rms * 0.55;
                            }
                        }
                    }
                }
                if let Ok(mut g) = state.lock() {
                    let phase = (cur_sample_cursor as f32) * 0.0022;
                    g.bars = [
                        (cur_rms * (0.72 + 0.28 * phase.sin().abs())).clamp(0.15, 1.0),
                        (cur_rms * (0.85 + 0.15 * (phase + 1.1).cos().abs())).clamp(0.18, 1.0),
                        (cur_rms * (0.78 + 0.22 * (phase + 2.2).sin().abs())).clamp(0.15, 1.0),
                        (cur_rms * (0.65 + 0.35 * (phase + 3.0).cos().abs())).clamp(0.12, 1.0),
                    ];
                }
                let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_TTS_EVENT, WPARAM(0), LPARAM(0));
            }

            let _ = WaitForSingleObject(event, 24);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_arabic_and_english_text_accurately() {
        assert_eq!(detect_tts_language("مرحبا بك في تطبيق ماي نوتش اليوم"), TtsLanguage::Arabic);
        assert_eq!(detect_tts_language("The time complexity of binary search is O(log n)."), TtsLanguage::English);
    }

    #[test]
    fn parses_gemini_tts_l16_audio_payload() {
        // 4 samples little endian: [100, -100, 200, -200]
        let pcm_bytes: Vec<u8> = [100i16, -100, 200, -200]
            .into_iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        let b64 = base64::encode(&pcm_bytes);
        let j = serde_json::json!({
            "candidates": [{
                "content": {
                    "parts": [{
                        "inlineData": {
                            "mimeType": "audio/L16;codec=pcm;rate=24000",
                            "data": b64
                        }
                    }]
                }
            }]
        })
        .to_string();
        let (sr, ch, samples) = parse_tts_audio_response(&j).unwrap();
        assert_eq!(sr, 24_000);
        assert_eq!(ch, 1);
        assert_eq!(samples, vec![100, -100, 200, -200]);
    }

    #[test]
    fn tts_stop_is_non_blocking_and_request_has_no_script_prefix() {
        let body = build_tts_request_body("Hello world", "Aoede");
        let sent = body["contents"][0]["parts"][0]["text"].as_str().unwrap();
        assert_eq!(sent, "Hello world");
        assert!(!sent.contains("Read the following"), "must not include meta script: {sent}");

        let mut engine = TtsEngine::new();
        let active_stop = Arc::new(AtomicBool::new(false));
        engine.stop = Some(active_stop.clone());
        let start = std::time::Instant::now();
        engine.stop();
        assert!(start.elapsed().as_millis() < 25, "stop() must never block UI");
        assert!(active_stop.load(Ordering::Relaxed));
        assert!(engine.snapshot().turn_idx.is_none());
    }

    #[test]
    #[ignore = "hits live Gemini TTS API using DPAPI key"]
    fn live_gemini_tts_arabic_and_english_smoke() {
        let (_cfg, key) = crate::config::load_config_and_key();
        assert!(!key.trim().is_empty(), "No DPAPI API key configured");
        let models = candidate_tts_models();
        println!("Candidate TTS models: {:?}", models);

        let en = synthesize_gemini_tts(&key, "Hello from MyNotch Neural TTS.", TtsLanguage::English, "Aoede")
            .expect("English Gemini TTS failed");
        println!("English TTS: {}Hz, {}ch, {} samples", en.0, en.1, en.2.len());
        assert!(en.0 >= 16_000 && en.2.len() > 4_000);

        let ar = synthesize_gemini_tts(&key, "السلام عليكم ورحمة الله وبركاته.", TtsLanguage::Arabic, "Kore")
            .expect("Arabic Gemini TTS failed");
        println!("Arabic TTS: {}Hz, {}ch, {} samples", ar.0, ar.1, ar.2.len());
        assert!(ar.0 >= 16_000 && ar.2.len() > 4_000);
    }

    #[test]
    fn splits_english_and_arabic_tts_sentences_balanced() {
        let en = "First quick sentence here! Now here is the detailed second sentence explaining how it works with precision. And finally a closing remark.";
        let segs_en = split_tts_sentences(en);
        assert!(segs_en.len() >= 2, "got: {segs_en:?}");
        assert!(segs_en[0].chars().count() <= 165);
        assert!(segs_en[0].contains("First quick sentence"));

        let ar = "مرحباً بك في مساعد الذكاء الاصطناعي! هذه الجملة الثانية تشرح التفاصيل بدقة ووضوح تام لجميع المستخدمين. شكراً لتجربتك.";
        let segs_ar = split_tts_sentences(ar);
        assert!(segs_ar.len() >= 2, "got arabic: {segs_ar:?}");
        assert!(segs_ar[0].contains("مرحباً"));

        // Ensure decimal numbers don't split mid-number
        let dec = "Version 3.14 is fast enough to read cleanly in one smooth sentence.";
        let segs_dec = split_tts_sentences(dec);
        assert_eq!(segs_dec.len(), 1);
    }

    #[test]
    fn lru_pcm_cache_evicts_oldest_at_capacity_and_promotes_hit() {
        let cache = Mutex::new(VecDeque::with_capacity(TTS_PCM_CACHE_CAP));
        for i in 0..TTS_PCM_CACHE_CAP {
            lru_cache_put(&cache, format!("k{i}"), 24_000, 1, vec![i as i16 + 1; 8]);
        }
        // Promote k0 via hit, then insert one more key -> k1 should be evicted, k0 retained
        assert!(lru_cache_get(&cache, "k0").is_some());
        lru_cache_put(&cache, "k_new".into(), 24_000, 1, vec![99; 8]);
        assert!(lru_cache_get(&cache, "k0").is_some());
        assert!(lru_cache_get(&cache, "k1").is_none());
        assert!(lru_cache_get(&cache, "k_new").is_some());
    }
}
