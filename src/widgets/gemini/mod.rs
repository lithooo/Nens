//! Native WinHTTP Gemini API client supporting streaming SSE responses, full paginated model
//! discovery (newest-first), Google Search grounding, Personas, universal multimodal attachments,
//! usage/latency metadata, Files API uploads, and persisted chat history.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_CONTENT_TYPE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::config::{
    ai_history_file_path, is_conversational_model_id, is_deprecated_model, is_live_model_id,
    AiProvider, OcrLanguageMode,
};
use crate::logger;
use crate::util::base64;

const MODEL_COOLDOWN_429_DURATION: Duration = Duration::from_secs(900);
const MODEL_COOLDOWN_503_DURATION: Duration = Duration::from_secs(300);
const MODEL_COOLDOWN_404_DURATION: Duration = Duration::from_secs(1200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelHealthReason {
    QuotaZero429,
    Unavailable503,
    NotFound404,
}

#[derive(Debug, Clone)]
pub(super) struct ModelHealthEntry {
    unhealthy_until: Option<Instant>,
    reason: ModelHealthReason,
    consecutive_503: u32,
}

pub(super) static MODEL_HEALTH: OnceLock<Mutex<HashMap<String, ModelHealthEntry>>> = OnceLock::new();
static STICKY_WORKING_MODEL: OnceLock<Mutex<Option<String>>> = OnceLock::new();

struct SharedHttpSession(*mut core::ffi::c_void);
unsafe impl Send for SharedHttpSession {}
unsafe impl Sync for SharedHttpSession {}

static SHARED_WINHTTP_SESSION: OnceLock<SharedHttpSession> = OnceLock::new();
static LOCAL_WINHTTP_SESSION: OnceLock<SharedHttpSession> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct RuntimeAiProviderConfig {
    pub provider: AiProvider,
    pub base_url: String,
    pub local_model: String,
}

impl Default for RuntimeAiProviderConfig {
    fn default() -> Self {
        Self {
            provider: AiProvider::GeminiCloud,
            base_url: String::new(),
            local_model: String::new(),
        }
    }
}

static ACTIVE_AI_PROVIDER_CFG: OnceLock<Mutex<RuntimeAiProviderConfig>> = OnceLock::new();

fn active_provider_cell() -> &'static Mutex<RuntimeAiProviderConfig> {
    ACTIVE_AI_PROVIDER_CFG.get_or_init(|| {
        #[cfg(not(test))]
        {
            let (cfg, _) = crate::config::load_config_and_key();
            Mutex::new(RuntimeAiProviderConfig {
                provider: cfg.ai_provider,
                base_url: cfg.effective_local_ai_base_url(),
                local_model: cfg.local_ai_model,
            })
        }
        #[cfg(test)]
        {
            Mutex::new(RuntimeAiProviderConfig::default())
        }
    })
}

pub fn set_active_ai_provider_config(provider: AiProvider, base_url: String, local_model: String) {
    let slot = active_provider_cell();
    if let Ok(mut g) = slot.lock() {
        g.provider = provider;
        g.base_url = base_url;
        g.local_model = local_model;
    }
}

pub fn active_ai_provider_config() -> RuntimeAiProviderConfig {
    active_provider_cell()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// Returns a process-wide persistent WinHTTP session handle so AI & TTS share Keep-Alive sockets and TLS state.
pub(super) fn clear_sticky_if_matching(key: &str) {
    let sticky = STICKY_WORKING_MODEL.get_or_init(|| Mutex::new(None));
    if let Ok(mut sg) = sticky.lock() {
        if sg
            .as_deref()
            .is_some_and(|s| s.trim_start_matches("models/").eq_ignore_ascii_case(key))
        {
            *sg = None;
        }
    }
}

pub fn mark_model_unhealthy(model: &str, reason: ModelHealthReason) {
    let key = model.trim().trim_start_matches("models/").to_ascii_lowercase();
    if key.is_empty() {
        return;
    }
    let dur = match reason {
        ModelHealthReason::QuotaZero429 => MODEL_COOLDOWN_429_DURATION,
        ModelHealthReason::Unavailable503 => MODEL_COOLDOWN_503_DURATION,
        ModelHealthReason::NotFound404 => MODEL_COOLDOWN_404_DURATION,
    };
    let map = MODEL_HEALTH.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut g) = map.lock() {
        g.insert(
            key.clone(),
            ModelHealthEntry {
                unhealthy_until: Some(Instant::now() + dur),
                reason,
                consecutive_503: 0,
            },
        );
    }
    clear_sticky_if_matching(&key);
}

pub fn mark_model_cooldown(model: &str) {
    mark_model_unhealthy(model, ModelHealthReason::QuotaZero429);
}

/// Records a transient HTTP 503 failure; returns `true` once repeated 503s trip temporary cooldown.
pub fn note_model_transient_503(model: &str) -> bool {
    let key = model.trim().trim_start_matches("models/").to_ascii_lowercase();
    if key.is_empty() {
        return false;
    }
    let map = MODEL_HEALTH.get_or_init(|| Mutex::new(HashMap::new()));
    let mut tripped = false;
    if let Ok(mut g) = map.lock() {
        let entry = g.entry(key.clone()).or_insert(ModelHealthEntry {
            unhealthy_until: None,
            reason: ModelHealthReason::Unavailable503,
            consecutive_503: 0,
        });
        entry.consecutive_503 = entry.consecutive_503.saturating_add(1);
        if entry.consecutive_503 >= 2 {
            entry.unhealthy_until = Some(Instant::now() + MODEL_COOLDOWN_503_DURATION);
            entry.reason = ModelHealthReason::Unavailable503;
            tripped = true;
        }
    }
    if tripped {
        clear_sticky_if_matching(&key);
    }
    tripped
}

pub fn model_health_badge(model: &str) -> Option<&'static str> {
    let key = model.trim().trim_start_matches("models/").to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    let map = MODEL_HEALTH.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut g) = map.lock() {
        if let Some(entry) = g.get(&key) {
            if let Some(until) = entry.unhealthy_until {
                if Instant::now() < until {
                    return Some(match entry.reason {
                        ModelHealthReason::QuotaZero429 => "Quota 0",
                        ModelHealthReason::Unavailable503 => "Busy 503",
                        ModelHealthReason::NotFound404 => "404",
                    });
                }
                g.remove(&key);
            }
        }
    }
    None
}

pub fn is_model_in_cooldown(model: &str) -> bool {
    model_health_badge(model).is_some()
}

/// Clears cooldown memory when the user explicitly selects a model in the UI or Settings.
pub fn invalidate_model_cooldown(model: &str) {
    let key = model.trim().trim_start_matches("models/").to_ascii_lowercase();
    if let Some(map) = MODEL_HEALTH.get() {
        if let Ok(mut g) = map.lock() {
            if key.is_empty() {
                g.clear();
            } else {
                g.remove(&key);
            }
        }
    }
    if let Some(sticky) = STICKY_WORKING_MODEL.get() {
        if let Ok(mut sg) = sticky.lock() {
            *sg = None;
        }
    }
}

pub fn note_model_succeeded(model: &str, was_fallback: bool) {
    let cleaned = model.trim().trim_start_matches("models/").to_string();
    if cleaned.is_empty() {
        return;
    }
    if let Some(map) = MODEL_HEALTH.get() {
        if let Ok(mut g) = map.lock() {
            g.remove(&cleaned.to_ascii_lowercase());
        }
    }
    let sticky = STICKY_WORKING_MODEL.get_or_init(|| Mutex::new(None));
    if let Ok(mut sg) = sticky.lock() {
        if was_fallback || sg.is_none() {
            *sg = Some(cleaned);
        }
    }
}

pub fn resolve_preferred_start_model(
    requested: &str,
    available_models: &[String],
    auto_fallback: bool,
) -> (String, Option<String>) {
    let clean_req = requested.trim().trim_start_matches("models/").to_string();
    if !auto_fallback || (!is_model_in_cooldown(&clean_req) && !is_deprecated_model(&clean_req)) {
        return (clean_req, None);
    }
    let sticky = STICKY_WORKING_MODEL.get_or_init(|| Mutex::new(None));
    if let Ok(sg) = sticky.lock() {
        if let Some(ref fast_model) = *sg {
            if !fast_model.eq_ignore_ascii_case(&clean_req) && !is_model_in_cooldown(fast_model) {
                return (fast_model.clone(), Some(clean_req));
            }
        }
    }
    for fb in build_fallback_candidates(&clean_req, available_models) {
        if !is_model_in_cooldown(&fb) {
            return (fb, Some(clean_req));
        }
    }
    (clean_req, None)
}

pub const WM_APP_AI_DONE: u32 = 0x8000 + 21;
pub const WM_APP_AI_CHUNK: u32 = 0x8000 + 39;
pub const WM_APP_MODELS_DONE: u32 = 0x8000 + 40;

mod serde_b64 {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &Vec<u8>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&crate::util::base64::encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let b64 = String::deserialize(d)?;
        crate::util::base64::decode(&b64)
            .ok_or_else(|| serde::de::Error::custom("invalid base64 bytes"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageAttachment {
    #[serde(with = "serde_b64")]
    pub bytes: Vec<u8>,
    pub mime_type: String,
    pub label: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct AudioAttachment {
    pub wav_bytes: Vec<u8>,
    pub duration_secs: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    Image,
    Audio,
    Document,
    TextCode,
    Video,
}

impl AttachmentKind {
    pub fn short_tag(self) -> &'static str {
        match self {
            AttachmentKind::Image => "IMG",
            AttachmentKind::Audio => "AUD",
            AttachmentKind::Document => "PDF",
            AttachmentKind::TextCode => "DOC",
            AttachmentKind::Video => "VID",
        }
    }
}

#[derive(Debug, Clone)]
pub struct UniversalAttachment {
    pub id: u64,
    pub label: String,
    pub mime_type: String,
    pub kind: AttachmentKind,
    pub bytes: Vec<u8>,
    pub text_content: String,
    pub size_bytes: usize,
}

impl UniversalAttachment {
    pub fn from_image(id: u64, img: ImageAttachment) -> Self {
        let sz = img.bytes.len();
        Self {
            id,
            label: img.label,
            mime_type: img.mime_type,
            kind: AttachmentKind::Image,
            bytes: img.bytes,
            text_content: String::new(),
            size_bytes: sz,
        }
    }

    pub fn from_clipboard_text(id: u64, text: String) -> Self {
        let len = text.chars().count();
        Self {
            id,
            label: format!("Clipboard ({len} chars)"),
            mime_type: "text/plain".to_string(),
            kind: AttachmentKind::TextCode,
            bytes: Vec::new(),
            text_content: text,
            size_bytes: len,
        }
    }

    pub fn formatted_size(&self) -> String {
        let b = self.size_bytes as f64;
        if b < 1024.0 {
            format!("{} B", self.size_bytes)
        } else if b < 1024.0 * 1024.0 {
            format!("{:.1} KB", b / 1024.0)
        } else {
            format!("{:.1} MB", b / (1024.0 * 1024.0))
        }
    }
}

/// Loads ANY supported file from disk into a `UniversalAttachment` (images, PDFs, DOCX, source code,
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiTurn {
    pub prompt: String,
    #[serde(default)]
    pub attachment_labels: Vec<String>,
    #[serde(default)]
    pub has_image: bool,
    #[serde(default)]
    pub has_voice: bool,
    pub response: Option<Result<String, String>>,
    #[serde(default)]
    pub model_used: String,
    #[serde(default)]
    pub fallback_from: Option<String>,
    #[serde(default)]
    pub web_grounded: bool,
    #[serde(default)]
    pub latency_ms: Option<u64>,
    #[serde(default)]
    pub input_tokens: Option<u32>,
    #[serde(default)]
    pub output_tokens: Option<u32>,
    #[serde(default)]
    pub sources: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedAiChat {
    pub id: u64,
    pub title: String,
    pub timestamp_label: String,
    pub turns: Vec<AiTurn>,
}

pub fn load_saved_ai_chats() -> Vec<SavedAiChat> {
    let path = ai_history_file_path();
    fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<SavedAiChat>>(&s).ok())
        .unwrap_or_default()
}

pub fn save_saved_ai_chats(chats: &[SavedAiChat]) {
    let trimmed: Vec<SavedAiChat> = chats.iter().take(10).cloned().collect();
    if let Ok(json) = serde_json::to_string_pretty(&trimmed) {
        let _ = fs::write(ai_history_file_path(), json);
    }
}

pub fn make_chat_title(turns: &[AiTurn]) -> String {
    if let Some(first) = turns.first() {
        let t = first.prompt.trim();
        if !t.is_empty() {
            let mut chars = t.chars();
            let s: String = chars.by_ref().take(34).collect();
            return if chars.next().is_some() {
                format!("{s}...")
            } else {
                s
            };
        }
        if let Some(lbl) = first.attachment_labels.first() {
            return lbl.chars().take(30).collect();
        }
        if first.has_image && first.has_voice {
            return "Voice + Image query".to_string();
        }
        if first.has_image {
            return "Image analysis".to_string();
        }
        if first.has_voice {
            return "Voice note".to_string();
        }
    }
    "New Chat".to_string()
}

#[derive(Debug, Clone)]
pub struct AiStreamChunk {
    pub request_id: u64,
    pub delta: String,
}

#[derive(Debug, Clone)]
pub struct AiCompletion {
    pub request_id: u64,
    pub result: Result<String, String>,
    pub model_used: String,
    pub fallback_from: Option<String>,
    pub web_grounded: bool,
    pub latency_ms: u64,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub sources: Vec<(String, String)>,
}

pub type AiMailbox = Arc<Mutex<Vec<AiCompletion>>>;
pub type AiStreamMailbox = Arc<Mutex<Vec<AiStreamChunk>>>;
pub type AiModelsMailbox = Arc<Mutex<Vec<Result<Vec<String>, String>>>>;

#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
pub fn spawn_gemini_request(
    hwnd_raw: usize,
    mailbox: AiMailbox,
    stream_mailbox: AiStreamMailbox,
    request_id: u64,
    api_key: String,
    model: String,
    prior_turns: Vec<AiTurn>,
    prompt: String,
    attachments: Vec<UniversalAttachment>,
    audio: Option<AudioAttachment>,
    web_search: bool,
    system_instruction: String,
    auto_fallback: bool,
    available_models: Vec<String>,
) {
    let runtime = active_ai_provider_config();
    spawn_ai_request_for_provider(
        hwnd_raw,
        mailbox,
        stream_mailbox,
        request_id,
        runtime.provider,
        runtime.base_url,
        runtime.local_model,
        api_key,
        model,
        prior_turns,
        prompt,
        attachments,
        audio,
        web_search,
        system_instruction,
        auto_fallback,
        available_models,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_ai_request_for_provider(
    hwnd_raw: usize,
    mailbox: AiMailbox,
    stream_mailbox: AiStreamMailbox,
    request_id: u64,
    provider: AiProvider,
    local_base_url: String,
    local_model: String,
    api_key: String,
    model: String,
    prior_turns: Vec<AiTurn>,
    prompt: String,
    attachments: Vec<UniversalAttachment>,
    audio: Option<AudioAttachment>,
    web_search: bool,
    system_instruction: String,
    auto_fallback: bool,
    available_models: Vec<String>,
) {
    std::thread::spawn(move || {
        let start = Instant::now();
        let (result, used_model, fallback_from, input_tokens, output_tokens, sources) =
            if provider == AiProvider::GeminiCloud {
                execute_gemini_stream_http(
                    hwnd_raw,
                    &stream_mailbox,
                    request_id,
                    &api_key,
                    &model,
                    &prior_turns,
                    &prompt,
                    &attachments,
                    audio.as_ref(),
                    web_search,
                    &system_instruction,
                    auto_fallback,
                    &available_models,
                )
            } else {
                let eff_url = if local_base_url.trim().is_empty() {
                    provider.default_base_url().to_string()
                } else {
                    local_base_url
                };
                let eff_model = if !local_model.trim().is_empty() {
                    local_model
                } else if !model.trim().is_empty() && !model.starts_with("gemini-") {
                    model
                } else {
                    String::new()
                };
                execute_local_ai_stream_http(
                    hwnd_raw,
                    &stream_mailbox,
                    request_id,
                    provider,
                    &eff_url,
                    &eff_model,
                    &prior_turns,
                    &prompt,
                    &attachments,
                    &system_instruction,
                )
            };
        let latency_ms = start.elapsed().as_millis() as u64;
        if let Ok(mut guard) = mailbox.lock() {
            guard.push(AiCompletion {
                request_id,
                result,
                model_used: used_model,
                fallback_from,
                web_grounded: provider == AiProvider::GeminiCloud && web_search,
                latency_ms,
                input_tokens,
                output_tokens,
                sources,
            });
        }
        unsafe {
            let hwnd = HWND(hwnd_raw as _);
            let _ = PostMessageW(Some(hwnd), WM_APP_AI_DONE, WPARAM(request_id as usize), LPARAM(0));
        }
    });
}

pub fn spawn_fetch_models(hwnd_raw: usize, mailbox: AiModelsMailbox, api_key: String) {
    let runtime = active_ai_provider_config();
    spawn_fetch_models_for_provider(
        hwnd_raw,
        mailbox,
        runtime.provider,
        api_key,
        runtime.base_url,
    );
}

pub fn spawn_fetch_models_for_provider(
    hwnd_raw: usize,
    mailbox: AiModelsMailbox,
    provider: AiProvider,
    api_key: String,
    local_base_url: String,
) {
    std::thread::spawn(move || {
        let result = match provider {
            AiProvider::GeminiCloud => {
                if api_key.trim().is_empty() {
                    Err("No Gemini API key configured. Add your API key first to query live models.".into())
                } else {
                    fetch_all_models_http(&api_key)
                }
            }
            AiProvider::OllamaLocal | AiProvider::LmStudioLocal => {
                fetch_local_models_http(provider, &local_base_url)
            }
        };
        if let Ok(mut guard) = mailbox.lock() {
            guard.push(result);
        }
        unsafe {
            let hwnd = HWND(hwnd_raw as _);
            let _ = PostMessageW(Some(hwnd), WM_APP_MODELS_DONE, WPARAM(0), LPARAM(0));
        }
    });
}


mod attachments;
mod providers;
mod vision_translate;
mod winhttp;
pub use attachments::*;
pub use providers::*;
pub use vision_translate::*;
pub(crate) use winhttp::*;

#[cfg(test)]
mod tests {
    use super::*;

    static GEMINI_MODEL_HEALTH_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn lock_and_reset_model_health() -> std::sync::MutexGuard<'static, ()> {
        let guard = GEMINI_MODEL_HEALTH_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(map) = MODEL_HEALTH.get() {
            if let Ok(mut g) = map.lock() {
                g.clear();
            }
        }
        if let Some(sticky) = STICKY_WORKING_MODEL.get() {
            if let Ok(mut sg) = sticky.lock() {
                *sg = None;
            }
        }
        guard
    }

    #[test]
    fn builds_multimodal_payload_with_search_and_persona() {
        let prior = vec![AiTurn {
            prompt: "Hi".into(),
            attachment_labels: vec![],
            has_image: false,
            has_voice: false,
            response: Some(Ok("Hello!".into())),
            model_used: "gemini-4-neon".into(),
            fallback_from: None,
            web_grounded: false,
            latency_ms: Some(420),
            input_tokens: Some(10),
            output_tokens: Some(5),
            sources: vec![],
        }];
        let atts = vec![
            UniversalAttachment::from_image(
                1,
                ImageAttachment {
                    bytes: vec![1, 2, 3],
                    mime_type: "image/png".into(),
                    label: "clip.png".into(),
                    width: 10,
                    height: 10,
                },
            ),
            UniversalAttachment {
                id: 2,
                label: "main.rs".into(),
                mime_type: "text/plain".into(),
                kind: AttachmentKind::TextCode,
                bytes: vec![],
                text_content: "fn main() {}".into(),
                size_bytes: 12,
            },
        ];
        let body = build_generate_content_body_full(
            &prior,
            "Explain",
            &atts,
            None,
            true,
            "Be concise.",
            &[],
        );
        assert_eq!(body["tools"][0]["google_search"], json!({}));
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "Be concise.");
        let contents = body["contents"].as_array().unwrap();
        assert_eq!(contents.len(), 3);
        let parts = contents[2]["parts"].as_array().unwrap();
        assert_eq!(parts[0]["inline_data"]["mime_type"], "image/png");
        assert!(parts[1]["text"].as_str().unwrap().contains("fn main()"));
        assert_eq!(parts[2]["text"], "Explain");
    }

    #[test]
    fn parses_text_usage_and_error_responses() {
        let ok_json = r#"{"candidates":[{"content":{"parts":[{"text":"Hello Cairo!"}]}}]}"#;
        assert_eq!(parse_gemini_response(ok_json).unwrap(), "Hello Cairo!");

        let err_json = r#"{"error":{"code":401,"message":"API key not valid."}}"#;
        assert!(parse_gemini_response(err_json).unwrap_err().contains("401"));

        let sse_chunk = r#"{"candidates":[{"content":{"parts":[{"text":"Delta "}]},"groundingMetadata":{"groundingChunks":[{"web":{"title":"Docs","uri":"https://example.com"}}]}}],"usageMetadata":{"promptTokenCount":55,"candidatesTokenCount":120}}"#;
        let rich = parse_sse_data_line_rich(sse_chunk).unwrap();
        assert_eq!(rich.text_delta, Some("Delta ".into()));
        assert_eq!(rich.input_tokens, Some(55));
        assert_eq!(rich.output_tokens, Some(120));
        assert_eq!(rich.sources.len(), 1);
    }

    #[test]
    fn loads_universal_code_and_formats_size() {
        let tmp = std::env::temp_dir().join("mynotch_test_universal_sample.rs");
        let _ = fs::write(&tmp, b"pub fn hello_notch() -> i32 { 42 }\n");
        let att = load_universal_file(11, &tmp).expect("load_universal_file");
        let _ = fs::remove_file(&tmp);
        assert_eq!(att.kind, AttachmentKind::TextCode);
        assert_eq!(att.kind.short_tag(), "DOC");
        assert!(att.text_content.contains("hello_notch"));
        assert!(att.formatted_size().ends_with("B"));
    }

    #[test]
    fn sorts_models_newest_first_excluding_image_and_tts() {
        let _guard = lock_and_reset_model_health();
        let models_json = r#"{"models":[
            {"name":"models/gemini-3.5-flash-lite","supportedGenerationMethods":["generateContent"]},
            {"name":"models/gemini-2.5-flash-image","supportedGenerationMethods":["generateContent"]},
            {"name":"models/gemini-2.5-flash-tts","supportedGenerationMethods":["generateContent"]},
            {"name":"models/gemini-2.5-computer-use-preview-10-2025","supportedGenerationMethods":["generateContent"]},
            {"name":"models/gemini-2.5-flash","supportedGenerationMethods":["generateContent"]},
            {"name":"models/gemini-flash-lite-latest","supportedGenerationMethods":["generateContent"]},
            {"name":"models/gemini-3-flash-preview","supportedGenerationMethods":["generateContent"]},
            {"name":"models/gemini-3.8-flash","supportedGenerationMethods":["generateContent"]},
            {"name":"models/text-embedding-004","supportedGenerationMethods":["embedContent"]}
        ]}"#;
        let listed = parse_models_response(models_json).unwrap();
        assert_eq!(
            listed,
            vec![
                "gemini-3.8-flash",
                "gemini-3.5-flash-lite",
                "gemini-3-flash-preview",
                "gemini-flash-lite-latest",
            ]
        );

        let page1 = r#"{"models":[{"name":"models/gemini-3.8-flash","supportedGenerationMethods":["generateContent"]}],"nextPageToken":"tok_p2"}"#;
        let page2 = r#"{"models":[{"name":"models/gemini-3.5-flash-lite","supportedGenerationMethods":["generateContent"]}]}"#;
        let (mut p1, tok1) = parse_models_page_json(page1).unwrap();
        assert_eq!(tok1.as_deref(), Some("tok_p2"));
        let (p2, tok2) = parse_models_page_json(page2).unwrap();
        assert_eq!(tok2, None);
        p1.extend(p2);
        let merged = filter_and_sort_model_objects(&p1).unwrap();
        assert_eq!(merged, vec!["gemini-3.8-flash", "gemini-3.5-flash-lite"]);

        let fbs = build_fallback_candidates("gemini-3.5-flash-lite", &vec![
            "gemini-3.5-flash-lite".into(),
            "gemini-flash-lite-latest".into(),
            "gemini-3-flash-preview".into(),
            "gemini-3.8-flash".into(),
        ]);
        assert!(!fbs.iter().any(|m| m == "gemini-3.5-flash-lite"));
        assert_eq!(fbs.first().map(|s| s.as_str()), Some("gemini-flash-lite-latest"));
        assert!(fbs.iter().any(|m| m == "gemini-3-flash-preview"));
        assert!(fbs.iter().any(|m| m == "gemini-3.8-flash"));

        let (skip_retired, retired_orig) = resolve_preferred_start_model("gemini-2.5-flash", &listed, true);
        assert_eq!(skip_retired, "gemini-3.5-flash-lite");
        assert_eq!(retired_orig.as_deref(), Some("gemini-2.5-flash"));
    }

    #[test]
    fn model_cooldown_skips_rate_limited_model_and_clears_on_explicit_select() {
        let _guard = lock_and_reset_model_health();
        let primary = "gemini-test-rate-limited-v9";
        let fallback = "gemini-3.5-flash-lite";
        invalidate_model_cooldown(primary);
        assert!(!is_model_in_cooldown(primary));

        mark_model_cooldown(primary);
        assert!(is_model_in_cooldown(primary));
        note_model_succeeded(fallback, true);

        let avail = vec![primary.to_string(), fallback.to_string()];
        let (chosen, switched_from) = resolve_preferred_start_model(primary, &avail, true);
        assert_eq!(chosen, fallback);
        assert_eq!(switched_from.as_deref(), Some(primary));

        // Explicit user re-selection clears cooldown immediately
        invalidate_model_cooldown(primary);
        assert!(!is_model_in_cooldown(primary));
        let (chosen_after, sw_after) = resolve_preferred_start_model(primary, &avail, true);
        assert_eq!(chosen_after, primary);
        assert!(sw_after.is_none());
    }

    #[test]
    fn filters_chat_live_and_tts_models_cleanly() {
        let raw = vec![
            json!({"name": "models/gemini-3.5-flash-lite", "supportedGenerationMethods": ["generateContent"]}),
            json!({"name": "models/gemini-2.5-flash", "supportedGenerationMethods": ["generateContent"]}),
            json!({"name": "models/gemini-4-neon", "supportedGenerationMethods": ["generateContent"]}),
            json!({"name": "models/gemini-2.5-flash-native-audio-latest", "supportedGenerationMethods": ["bidiGenerateContent"]}),
            json!({"name": "models/gemini-2.5-flash-tts", "supportedGenerationMethods": ["generateContent"]}),
        ];
        let chat = filter_and_sort_model_objects(&raw).unwrap();
        assert_eq!(chat, vec!["gemini-3.5-flash-lite"]);

        let live = extract_and_sort_live_models(&raw);
        assert!(live.contains(&"gemini-2.5-flash-native-audio-latest".to_string()));
        assert!(!live.iter().any(|m| m.contains("image") || m.contains("neon")));
    }

    #[test]
    fn model_health_badges_track_quota_429_and_repeated_503() {
        let _guard = lock_and_reset_model_health();
        let m429 = "gemini-test-quota429";
        let m503 = "gemini-test-busy503";
        invalidate_model_cooldown(m429);
        invalidate_model_cooldown(m503);

        mark_model_cooldown(m429);
        assert_eq!(model_health_badge(m429), Some("Quota 0"));

        // First transient 503 does not yet trip cooldown; second consecutive 503 does.
        assert!(!note_model_transient_503(m503));
        assert_eq!(model_health_badge(m503), None);
        assert!(note_model_transient_503(m503));
        assert_eq!(model_health_badge(m503), Some("Busy 503"));

        note_model_succeeded(m503, false);
        assert_eq!(model_health_badge(m503), None);
    }

    #[test]
    fn detect_ar_en_direction_classifies_arabic_and_english() {
        let (dir_ar, sl_ar, tl_ar, _) = detect_ar_en_direction("مرحبا بكم في تطبيق نينس");
        assert_eq!((dir_ar, sl_ar, tl_ar), ("AR -> EN", "ar", "en"));
        let (dir_en, sl_en, tl_en, _) = detect_ar_en_direction("Hello world from Nens");
        assert_eq!((dir_en, sl_en, tl_en), ("EN -> AR", "en", "ar"));
    }

    #[test]
    fn winhttp_optional_headers_and_body_return_none_when_empty() {
        assert!(winhttp_optional_headers(&[]).is_none());
        let non_empty_hdr = [b'X' as u16, b':' as u16];
        assert_eq!(winhttp_optional_headers(&non_empty_hdr), Some(&non_empty_hdr[..]));

        assert!(winhttp_optional_body(&[]).is_none());
        let payload = b"{\"ok\":true}";
        assert!(winhttp_optional_body(payload).is_some());
    }

    #[test]
    fn local_ai_base_url_and_endpoint_joining_work() {
        let ollama = parse_ai_base_url("", AiProvider::OllamaLocal).unwrap();
        assert!(!ollama.is_https);
        assert_eq!(ollama.host, "127.0.0.1");
        assert_eq!(ollama.port, 11434);
        assert_eq!(ollama.base_path, "");
        assert_eq!(join_ai_endpoint_path(&ollama.base_path, "/api/tags"), "/api/tags");

        let lms = parse_ai_base_url("http://127.0.0.1:1234/v1/", AiProvider::LmStudioLocal).unwrap();
        assert!(!lms.is_https);
        assert_eq!(lms.host, "127.0.0.1");
        assert_eq!(lms.port, 1234);
        assert_eq!(lms.base_path, "/v1");
        assert_eq!(join_ai_endpoint_path(&lms.base_path, "/v1/models"), "/v1/models");
        assert_eq!(
            join_ai_endpoint_path(&lms.base_path, "/v1/chat/completions"),
            "/v1/chat/completions"
        );
    }

    #[test]
    fn ollama_and_lmstudio_request_and_stream_parsers_work() {
        let ollama_body = build_ollama_chat_body(
            "llama3.2:latest",
            &[],
            "Hello local",
            &[],
            "Be brief.",
            true,
        );
        assert_eq!(ollama_body["model"], "llama3.2:latest");
        assert_eq!(ollama_body["stream"], true);
        assert_eq!(ollama_body["messages"][0]["role"], "system");
        assert_eq!(ollama_body["messages"][1]["content"], "Hello local");

        let ol_chunk = r#"{"message":{"role":"assistant","content":"Hi "},"done":false}"#;
        let ol_parsed = parse_ollama_ndjson_line(ol_chunk).unwrap();
        assert_eq!(ol_parsed.text_delta.as_deref(), Some("Hi "));
        assert!(!ol_parsed.done);

        let ol_done = r#"{"done":true,"prompt_eval_count":14,"eval_count":28}"#;
        let ol_done_p = parse_ollama_ndjson_line(ol_done).unwrap();
        assert!(ol_done_p.done);
        assert_eq!(ol_done_p.input_tokens, Some(14));
        assert_eq!(ol_done_p.output_tokens, Some(28));

        let tags_json = r#"{"models":[{"name":"llama3.2:latest"},{"name":"qwen2.5:7b"}]}"#;
        assert_eq!(
            parse_ollama_tags_response(tags_json).unwrap(),
            vec!["llama3.2:latest", "qwen2.5:7b"]
        );

        let lms_body = build_openai_chat_body("qwen2.5-7b", &[], "Ping", &[], "", true);
        assert_eq!(lms_body["model"], "qwen2.5-7b");
        assert_eq!(lms_body["messages"][0]["content"], "Ping");

        let sse = r#"{"choices":[{"delta":{"content":"Pong"},"finish_reason":null}]}"#;
        let sse_p = parse_openai_sse_data_line(sse).unwrap();
        assert_eq!(sse_p.text_delta.as_deref(), Some("Pong"));
        assert!(!sse_p.done);
        assert!(parse_openai_sse_data_line("[DONE]").unwrap().done);

        let models_json = r#"{"data":[{"id":"qwen2.5-7b-instruct"},{"id":"mistral-7b"}]}"#;
        assert_eq!(
            parse_openai_models_response(models_json).unwrap(),
            vec!["qwen2.5-7b-instruct", "mistral-7b"]
        );
    }
}
