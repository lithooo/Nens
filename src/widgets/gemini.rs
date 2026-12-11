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
struct ModelHealthEntry {
    unhealthy_until: Option<Instant>,
    reason: ModelHealthReason,
    consecutive_503: u32,
}

static MODEL_HEALTH: OnceLock<Mutex<HashMap<String, ModelHealthEntry>>> = OnceLock::new();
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
pub(crate) fn shared_winhttp_session() -> Option<*mut core::ffi::c_void> {
    let sess = SHARED_WINHTTP_SESSION.get_or_init(|| unsafe {
        let agent = to_wide("MyNotch/1.0");
        let h = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        SharedHttpSession(h)
    });
    if sess.0.is_null() {
        None
    } else {
        Some(sess.0)
    }
}

/// Returns a direct no-proxy WinHTTP session handle for 100% offline localhost AI servers (Ollama / LM Studio).
pub(crate) fn local_winhttp_session() -> Option<*mut core::ffi::c_void> {
    let sess = LOCAL_WINHTTP_SESSION.get_or_init(|| unsafe {
        let agent = to_wide("MyNotchLocal/1.0");
        let h = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        SharedHttpSession(h)
    });
    if sess.0.is_null() {
        None
    } else {
        Some(sess.0)
    }
}

fn clear_sticky_if_matching(key: &str) {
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
/// plain text, structured data, audio, or small videos up to 48 MB).
pub fn load_universal_file(id: u64, path: &Path) -> Result<UniversalAttachment, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Cannot read '{}': {e}", path.display()))?;
    if meta.is_dir() {
        return Err("Folders cannot be attached directly; drop files instead.".into());
    }
    let size = meta.len() as usize;
    if size == 0 {
        return Err("File is empty.".into());
    }
    if size > 48 * 1024 * 1024 {
        return Err("File exceeds 48 MB attachment limit.".into());
    }

    let label = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp") {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let mime = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            _ => "image/png",
        };
        return Ok(UniversalAttachment {
            id,
            label,
            mime_type: mime.to_string(),
            kind: AttachmentKind::Image,
            bytes,
            text_content: String::new(),
            size_bytes: size,
        });
    }

    if ext == "pdf" {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        return Ok(UniversalAttachment {
            id,
            label,
            mime_type: "application/pdf".to_string(),
            kind: AttachmentKind::Document,
            bytes,
            text_content: String::new(),
            size_bytes: size,
        });
    }

    if ext == "docx" {
        let text = extract_docx_text(path)?;
        return Ok(UniversalAttachment {
            id,
            label,
            mime_type: "text/plain".to_string(),
            kind: AttachmentKind::TextCode,
            bytes: Vec::new(),
            text_content: text,
            size_bytes: size,
        });
    }

    if matches!(ext.as_str(), "mp3" | "wav" | "m4a" | "ogg" | "aac" | "flac") {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let mime = match ext.as_str() {
            "mp3" => "audio/mpeg",
            "wav" => "audio/wav",
            "m4a" => "audio/mp4",
            "ogg" => "audio/ogg",
            "aac" => "audio/aac",
            _ => "audio/flac",
        };
        return Ok(UniversalAttachment {
            id,
            label,
            mime_type: mime.to_string(),
            kind: AttachmentKind::Audio,
            bytes,
            text_content: String::new(),
            size_bytes: size,
        });
    }

    if matches!(ext.as_str(), "mp4" | "mov" | "webm" | "avi" | "mkv") {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let mime = match ext.as_str() {
            "webm" => "video/webm",
            "mov" => "video/quicktime",
            _ => "video/mp4",
        };
        return Ok(UniversalAttachment {
            id,
            label,
            mime_type: mime.to_string(),
            kind: AttachmentKind::Video,
            bytes,
            text_content: String::new(),
            size_bytes: size,
        });
    }

    // Known text/code/config extensions OR heuristic UTF-8 text probe for any readable source file
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let bounded_slice = &bytes[..bytes.len().min(512 * 1024)];
    if !bounded_slice.contains(&0) {
        let mut txt = String::from_utf8_lossy(bounded_slice).into_owned();
        if bytes.len() > 512 * 1024 {
            txt.push_str("\n\n[Truncated beyond 512 KB for prompt context]");
        }
        return Ok(UniversalAttachment {
            id,
            label,
            mime_type: "text/plain".to_string(),
            kind: AttachmentKind::TextCode,
            bytes: Vec::new(),
            text_content: txt,
            size_bytes: size,
        });
    }

    Err(format!("Unsupported binary file format '.{ext}'"))
}

fn extract_docx_text(path: &Path) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = Command::new("tar.exe")
        .arg("-xf")
        .arg(path)
        .arg("-O")
        .arg("word/document.xml")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed extracting .docx XML: {e}"))?;

    if !out.status.success() || out.stdout.is_empty() {
        return Err("Could not read text inside .docx archive".into());
    }
    let xml = String::from_utf8_lossy(&out.stdout);
    Ok(strip_docx_xml_tags(&xml))
}

fn strip_docx_xml_tags(xml: &str) -> String {
    let with_breaks = xml
        .replace("</w:p>", "\n")
        .replace("<w:br/>", "\n")
        .replace("<w:tab/>", "\t");
    let mut out = String::with_capacity(with_breaks.len() / 2);
    let mut in_tag = false;
    for ch in with_breaks.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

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
pub fn build_generate_content_body(
    prompt: &str,
    image: Option<&ImageAttachment>,
    audio: Option<&AudioAttachment>,
) -> Value {
    let mut atts = Vec::new();
    if let Some(img) = image {
        atts.push(UniversalAttachment::from_image(1, img.clone()));
    }
    build_generate_content_body_full(&[], prompt, &atts, audio, false, "", &[])
}

pub fn build_generate_content_body_full(
    prior_turns: &[AiTurn],
    prompt: &str,
    attachments: &[UniversalAttachment],
    audio: Option<&AudioAttachment>,
    web_search: bool,
    system_instruction: &str,
    uploaded_uris: &[(usize, String, String)], // (attachment_index, file_uri, mime_type)
) -> Value {
    let mut contents: Vec<Value> = Vec::new();

    // Include up to 4 recent completed turns for conversational context
    let start = prior_turns.len().saturating_sub(4);
    for t in &prior_turns[start..] {
        if let Some(Ok(ans)) = &t.response {
            if !t.prompt.trim().is_empty() && !ans.trim().is_empty() {
                contents.push(json!({
                    "role": "user",
                    "parts": [{ "text": t.prompt.trim() }]
                }));
                contents.push(json!({
                    "role": "model",
                    "parts": [{ "text": ans.trim() }]
                }));
            }
        }
    }

    let mut parts: Vec<Value> = Vec::new();

    for (idx, att) in attachments.iter().enumerate() {
        if let Some((_, uri, mime)) = uploaded_uris.iter().find(|(ai, _, _)| *ai == idx) {
            parts.push(json!({
                "file_data": {
                    "mime_type": mime,
                    "file_uri": uri
                }
            }));
            continue;
        }
        match att.kind {
            AttachmentKind::TextCode => {
                parts.push(json!({
                    "text": format!("--- Attached Content: {} ---\n{}", att.label, att.text_content)
                }));
            }
            AttachmentKind::Image | AttachmentKind::Document | AttachmentKind::Audio | AttachmentKind::Video => {
                if !att.bytes.is_empty() {
                    parts.push(json!({
                        "inline_data": {
                            "mime_type": att.mime_type,
                            "data": base64::encode(&att.bytes)
                        }
                    }));
                }
            }
        }
    }

    if let Some(aud) = audio {
        parts.push(json!({
            "inline_data": {
                "mime_type": "audio/wav",
                "data": base64::encode(&aud.wav_bytes)
            }
        }));
    }

    let final_prompt = if prompt.trim().is_empty() {
        if audio.is_some() && !attachments.is_empty() {
            "Listen to my voice recording and examine the attached file(s), then respond concisely."
        } else if audio.is_some() {
            "Listen to my voice recording and respond helpfully and concisely."
        } else {
            "Analyze the attached file(s) thoroughly and respond clearly."
        }
    } else {
        prompt.trim()
    };

    parts.push(json!({ "text": final_prompt }));
    contents.push(json!({
        "role": "user",
        "parts": parts
    }));

    let mut root = json!({
        "contents": contents,
        "generationConfig": {
            "temperature": 0.7,
            "maxOutputTokens": 4096
        }
    });

    if !system_instruction.trim().is_empty() {
        root["systemInstruction"] = json!({
            "parts": [{ "text": system_instruction.trim() }]
        });
    }

    if web_search {
        root["tools"] = json!([{ "google_search": {} }]);
    }

    root
}

pub fn parse_gemini_response(raw_json: &str) -> Result<String, String> {
    let val: Value =
        serde_json::from_str(raw_json).map_err(|e| format!("Invalid JSON response: {e}"))?;

    if let Some(err) = val.get("error") {
        let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown Gemini API error");
        return Err(format!("Gemini API error ({code}): {msg}"));
    }

    if let Some(cands) = val.get("candidates").and_then(|v| v.as_array()) {
        for cand in cands {
            if let Some(parts) = cand
                .get("content")
                .and_then(|c| c.get("parts"))
                .and_then(|p| p.as_array())
            {
                let mut text = String::new();
                for p in parts {
                    if let Some(t) = p.get("text").and_then(|s| s.as_str()) {
                        text.push_str(t);
                    }
                }
                if !text.is_empty() {
                    return Ok(text);
                }
            }
            if let Some(reason) = cand.get("finishReason").and_then(|r| r.as_str()) {
                if reason != "STOP" && reason != "MAX_TOKENS" {
                    return Err(format!("Response blocked or incomplete ({reason})."));
                }
            }
        }
    }

    Err("Gemini returned an empty response.".to_string())
}

#[derive(Debug, Default)]
pub struct SseLineInfo {
    pub text_delta: Option<String>,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub sources: Vec<(String, String)>,
}

/// Parses a single SSE `data: {...}` JSON payload chunk into extracted delta text, usageMetadata,
/// groundingMetadata web sources, or an API error.
pub fn parse_sse_data_line_rich(json_payload: &str) -> Result<SseLineInfo, String> {
    let trimmed = json_payload.trim();
    if trimmed.is_empty() || trimmed == "[DONE]" {
        return Ok(SseLineInfo::default());
    }
    let val: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => return Ok(SseLineInfo::default()),
    };
    if let Some(err) = val.get("error") {
        let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown Gemini API error");
        return Err(format!("Gemini API error ({code}): {msg}"));
    }

    let mut info = SseLineInfo::default();
    if let Some(um) = val.get("usageMetadata") {
        info.input_tokens = um.get("promptTokenCount").and_then(|v| v.as_u64()).map(|n| n as u32);
        info.output_tokens = um
            .get("candidatesTokenCount")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);
    }

    if let Some(cands) = val.get("candidates").and_then(|v| v.as_array()) {
        let mut text = String::new();
        for cand in cands {
            if let Some(parts) = cand
                .get("content")
                .and_then(|c| c.get("parts"))
                .and_then(|p| p.as_array())
            {
                for p in parts {
                    if let Some(t) = p.get("text").and_then(|s| s.as_str()) {
                        text.push_str(t);
                    }
                }
            }
            if let Some(chunks) = cand
                .get("groundingMetadata")
                .and_then(|g| g.get("groundingChunks"))
                .and_then(|c| c.as_array())
            {
                for chunk in chunks {
                    if let Some(web) = chunk.get("web") {
                        let title = web.get("title").and_then(|s| s.as_str()).unwrap_or("Source");
                        if let Some(uri) = web.get("uri").and_then(|s| s.as_str()) {
                            info.sources.push((title.to_string(), uri.to_string()));
                        }
                    }
                }
            }
        }
        if !text.is_empty() {
            info.text_delta = Some(text);
        }
    }
    Ok(info)
}

#[allow(dead_code)]
pub fn parse_sse_data_line(json_payload: &str) -> Result<Option<String>, String> {
    parse_sse_data_line_rich(json_payload).map(|i| i.text_delta)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAiEndpoint {
    pub is_https: bool,
    pub host: String,
    pub port: u16,
    pub base_path: String,
}

/// Parses a local or custom AI base URL (e.g. `http://127.0.0.1:11434` or `http://127.0.0.1:1234/v1`).
pub fn parse_ai_base_url(raw_url: &str, provider: AiProvider) -> Result<ParsedAiEndpoint, String> {
    let trimmed = raw_url.trim();
    let effective = if trimmed.is_empty() {
        provider.default_base_url()
    } else {
        trimmed
    };
    if effective.is_empty() {
        return Err("No base URL configured for AI provider".into());
    }

    let low = effective.to_ascii_lowercase();
    let (is_https, rest) = if low.starts_with("https://") {
        (true, &effective[8..])
    } else if low.starts_with("http://") {
        (false, &effective[7..])
    } else {
        (provider == AiProvider::GeminiCloud, effective)
    };

    let (host_port, raw_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };

    let (host, port) = if let Some(rest_v6) = host_port.strip_prefix('[') {
        let end_br = rest_v6
            .find(']')
            .ok_or_else(|| "Invalid IPv6 host in AI base URL".to_string())?;
        let h = &rest_v6[..end_br];
        let after = &rest_v6[end_br + 1..];
        let p = if let Some(p_str) = after.strip_prefix(':') {
            p_str
                .parse::<u16>()
                .map_err(|_| format!("Invalid port in AI base URL: '{p_str}'"))?
        } else if is_https {
            443
        } else {
            80
        };
        (h.to_string(), p)
    } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
        let p = p_str
            .parse::<u16>()
            .map_err(|_| format!("Invalid port in AI base URL: '{p_str}'"))?;
        (h.trim().to_string(), p)
    } else {
        (host_port.trim().to_string(), if is_https { 443 } else { 80 })
    };

    if host.is_empty() {
        return Err("AI base URL host cannot be empty".into());
    }

    let base_path = raw_path.trim_end_matches('/').to_string();
    Ok(ParsedAiEndpoint {
        is_https,
        host,
        port,
        base_path,
    })
}

/// Joins an endpoint base path (e.g. `"/v1"`) with an API route (`"/v1/chat/completions"`) without duplicating `"/v1"`.
pub fn join_ai_endpoint_path(base_path: &str, suffix: &str) -> String {
    let bp = base_path.trim_end_matches('/');
    let suf = if suffix.starts_with('/') {
        suffix.to_string()
    } else {
        format!("/{suffix}")
    };
    if bp.is_empty() {
        return suf;
    }
    if suf == bp || suf.starts_with(&format!("{bp}/")) {
        suf
    } else {
        format!("{bp}{suf}")
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LocalStreamLine {
    pub text_delta: Option<String>,
    pub done: bool,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
}

fn assemble_local_user_prompt(prompt: &str, attachments: &[UniversalAttachment]) -> (String, Vec<String>) {
    let mut text_parts: Vec<String> = Vec::new();
    let mut image_b64s: Vec<String> = Vec::new();

    for att in attachments {
        match att.kind {
            AttachmentKind::TextCode => {
                text_parts.push(format!(
                    "--- Attached Content: {} ---\n{}",
                    att.label, att.text_content
                ));
            }
            AttachmentKind::Image => {
                if !att.bytes.is_empty() {
                    image_b64s.push(base64::encode(&att.bytes));
                }
            }
            _ => {}
        }
    }

    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        text_parts.push("Analyze the attached content and respond clearly.".to_string());
    } else {
        text_parts.push(trimmed.to_string());
    }
    (text_parts.join("\n\n"), image_b64s)
}

/// Builds an Ollama `/api/chat` JSON payload (supports system instructions, history, images, and streaming NDJSON).
pub fn build_ollama_chat_body(
    model: &str,
    prior_turns: &[AiTurn],
    prompt: &str,
    attachments: &[UniversalAttachment],
    system_instruction: &str,
    stream: bool,
) -> Value {
    let mut messages: Vec<Value> = Vec::new();
    if !system_instruction.trim().is_empty() {
        messages.push(json!({
            "role": "system",
            "content": system_instruction.trim()
        }));
    }
    let start = prior_turns.len().saturating_sub(4);
    for t in &prior_turns[start..] {
        if let Some(Ok(ans)) = &t.response {
            if !t.prompt.trim().is_empty() && !ans.trim().is_empty() {
                messages.push(json!({
                    "role": "user",
                    "content": t.prompt.trim()
                }));
                messages.push(json!({
                    "role": "assistant",
                    "content": ans.trim()
                }));
            }
        }
    }

    let (user_text, image_b64s) = assemble_local_user_prompt(prompt, attachments);
    let mut user_msg = json!({
        "role": "user",
        "content": user_text
    });
    if !image_b64s.is_empty() {
        user_msg["images"] = json!(image_b64s);
    }
    messages.push(user_msg);

    json!({
        "model": model.trim(),
        "messages": messages,
        "stream": stream
    })
}

/// Parses a single Ollama `/api/chat` NDJSON response line.
pub fn parse_ollama_ndjson_line(line: &str) -> Result<LocalStreamLine, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(LocalStreamLine::default());
    }
    let val: Value = serde_json::from_str(trimmed)
        .map_err(|e| format!("Invalid Ollama JSON chunk: {e}"))?;
    if let Some(err) = val.get("error").and_then(|e| e.as_str()) {
        return Err(format!("Ollama error: {err}"));
    }
    let mut info = LocalStreamLine::default();
    if let Some(content) = val
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
    {
        if !content.is_empty() {
            info.text_delta = Some(content.to_string());
        }
    } else if let Some(resp) = val.get("response").and_then(|r| r.as_str()) {
        if !resp.is_empty() {
            info.text_delta = Some(resp.to_string());
        }
    }
    info.done = val.get("done").and_then(|d| d.as_bool()).unwrap_or(false);
    info.input_tokens = val
        .get("prompt_eval_count")
        .and_then(|v| v.as_u64())
        .map(|n| n as u32);
    info.output_tokens = val
        .get("eval_count")
        .and_then(|v| v.as_u64())
        .map(|n| n as u32);
    Ok(info)
}

/// Parses Ollama `GET /api/tags` JSON into available model names.
pub fn parse_ollama_tags_response(raw_json: &str) -> Result<Vec<String>, String> {
    let val: Value = serde_json::from_str(raw_json)
        .map_err(|e| format!("Invalid Ollama /api/tags JSON: {e}"))?;
    if let Some(err) = val.get("error").and_then(|e| e.as_str()) {
        return Err(format!("Ollama error: {err}"));
    }
    let mut out = Vec::new();
    if let Some(arr) = val.get("models").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(name) = item
                .get("name")
                .or_else(|| item.get("model"))
                .and_then(|s| s.as_str())
            {
                let clean = name.trim();
                if !clean.is_empty() && !out.iter().any(|x| x == clean) {
                    out.push(clean.to_string());
                }
            }
        }
    }
    if out.is_empty() {
        return Err("No Ollama models found. Run 'ollama pull llama3.2' first.".into());
    }
    Ok(out)
}

/// Builds an OpenAI-compatible (LM Studio) `/v1/chat/completions` JSON payload.
pub fn build_openai_chat_body(
    model: &str,
    prior_turns: &[AiTurn],
    prompt: &str,
    attachments: &[UniversalAttachment],
    system_instruction: &str,
    stream: bool,
) -> Value {
    let mut messages: Vec<Value> = Vec::new();
    if !system_instruction.trim().is_empty() {
        messages.push(json!({
            "role": "system",
            "content": system_instruction.trim()
        }));
    }
    let start = prior_turns.len().saturating_sub(4);
    for t in &prior_turns[start..] {
        if let Some(Ok(ans)) = &t.response {
            if !t.prompt.trim().is_empty() && !ans.trim().is_empty() {
                messages.push(json!({
                    "role": "user",
                    "content": t.prompt.trim()
                }));
                messages.push(json!({
                    "role": "assistant",
                    "content": ans.trim()
                }));
            }
        }
    }

    let (user_text, _) = assemble_local_user_prompt(prompt, attachments);
    let image_atts: Vec<&UniversalAttachment> = attachments
        .iter()
        .filter(|a| a.kind == AttachmentKind::Image && !a.bytes.is_empty())
        .collect();
    if image_atts.is_empty() {
        messages.push(json!({
            "role": "user",
            "content": user_text
        }));
    } else {
        let mut content_arr: Vec<Value> = vec![json!({
            "type": "text",
            "text": user_text
        })];
        for img in image_atts {
            content_arr.push(json!({
                "type": "image_url",
                "image_url": {
                    "url": format!("data:{};base64,{}", img.mime_type, base64::encode(&img.bytes))
                }
            }));
        }
        messages.push(json!({
            "role": "user",
            "content": content_arr
        }));
    }

    json!({
        "model": model.trim(),
        "messages": messages,
        "temperature": 0.7,
        "stream": stream
    })
}

/// Parses a single OpenAI / LM Studio SSE `data: ...` JSON payload.
pub fn parse_openai_sse_data_line(json_payload: &str) -> Result<LocalStreamLine, String> {
    let trimmed = json_payload.trim();
    if trimmed.is_empty() {
        return Ok(LocalStreamLine::default());
    }
    if trimmed == "[DONE]" {
        return Ok(LocalStreamLine {
            done: true,
            ..Default::default()
        });
    }
    let val: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => return Ok(LocalStreamLine::default()),
    };
    if let Some(err) = val.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .or_else(|| err.as_str())
            .unwrap_or("Local AI server error");
        return Err(format!("Local AI error: {msg}"));
    }
    let mut info = LocalStreamLine::default();
    if let Some(usage) = val.get("usage") {
        info.input_tokens = usage.get("prompt_tokens").and_then(|v| v.as_u64()).map(|n| n as u32);
        info.output_tokens = usage
            .get("completion_tokens")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);
    }
    if let Some(choices) = val.get("choices").and_then(|c| c.as_array()) {
        let mut text = String::new();
        for ch in choices {
            if let Some(delta) = ch
                .get("delta")
                .and_then(|d| d.get("content"))
                .and_then(|s| s.as_str())
            {
                text.push_str(delta);
            } else if let Some(msg) = ch
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(|s| s.as_str())
            {
                text.push_str(msg);
            }
            if ch
                .get("finish_reason")
                .and_then(|f| f.as_str())
                .is_some()
            {
                info.done = true;
            }
        }
        if !text.is_empty() {
            info.text_delta = Some(text);
        }
    }
    Ok(info)
}

/// Parses OpenAI / LM Studio `GET /v1/models` JSON into available model IDs.
pub fn parse_openai_models_response(raw_json: &str) -> Result<Vec<String>, String> {
    let val: Value = serde_json::from_str(raw_json)
        .map_err(|e| format!("Invalid /v1/models JSON: {e}"))?;
    if let Some(err) = val.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Failed listing local models");
        return Err(format!("LM Studio error: {msg}"));
    }
    let mut out = Vec::new();
    if let Some(arr) = val.get("data").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|s| s.as_str()) {
                let clean = id.trim();
                if !clean.is_empty() && !out.iter().any(|x| x == clean) {
                    out.push(clean.to_string());
                }
            }
        }
    }
    if out.is_empty() {
        return Err("No loaded models found in LM Studio. Load a model in LM Studio first.".into());
    }
    Ok(out)
}

pub fn format_local_ai_error(
    provider: AiProvider,
    base_url: &str,
    status: u32,
    raw_body: &str,
) -> String {
    if !raw_body.trim().is_empty() {
        if let Ok(val) = serde_json::from_str::<Value>(raw_body) {
            if let Some(msg) = val
                .get("error")
                .and_then(|e| e.get("message").and_then(|m| m.as_str()).or_else(|| e.as_str()))
            {
                return format!("{} error (HTTP {status}): {msg}", provider.label());
            }
        }
    }
    match status {
        0 => match provider {
            AiProvider::OllamaLocal => format!(
                "Could not reach Ollama at {base_url}. Make sure Ollama is running locally."
            ),
            AiProvider::LmStudioLocal => format!(
                "Could not reach LM Studio at {base_url}. Enable the Local Server in LM Studio."
            ),
            AiProvider::GeminiCloud => "Network timeout or connection failure.".into(),
        },
        404 => format!("Local model or endpoint not found at {base_url} (HTTP 404)."),
        _ => format!("{} request failed (HTTP {status}).", provider.label()),
    }
}

/// Computes version-aware descending sort key so newest & most capable models appear at the top:
/// Gemini 4 (`neon`, `carbon`, `hydrogen`, `argon`) -> `gemini-3.8-flash` -> `3.6` -> `3.5` -> `3.1` -> `2.5` -> `2.0`.
fn gemini_model_sort_key(id: &str) -> (std::cmp::Reverse<u32>, std::cmp::Reverse<u32>, u8, u8, String) {
    let low = id.to_ascii_lowercase();
    let rest = low.strip_prefix("gemini-").unwrap_or(&low);

    let mut major: u32 = 0;
    let mut minor: u32 = 0;
    if let Some(first_seg) = rest.split('-').next() {
        let mut dots = first_seg.split('.');
        if let Some(mj) = dots.next().and_then(|s| s.parse::<u32>().ok()) {
            major = mj;
            if let Some(mn) = dots.next().and_then(|s| s.parse::<u32>().ok()) {
                minor = mn;
            }
        }
    }

    let tier: u8 = if low.contains("neon") {
        0
    } else if low.contains("carbon") {
        1
    } else if low.contains("hydrogen") {
        2
    } else if low.contains("argon") {
        3
    } else if low.contains("ultra") {
        4
    } else if low.contains("-pro") {
        5
    } else if low.contains("-lite") {
        7
    } else if low.contains("flash") {
        6
    } else {
        8
    };

    let stability: u8 = if low.contains("-exp") {
        2
    } else if low.contains("-preview") {
        1
    } else {
        0
    };

    (
        std::cmp::Reverse(major),
        std::cmp::Reverse(minor),
        tier,
        stability,
        low,
    )
}

pub fn pick_preferred_default_model(models: &[String]) -> String {
    for preferred in [
        "gemini-3.5-flash-lite",
        "gemini-flash-lite-latest",
        "gemini-3-flash-preview",
        "gemini-3.8-flash",
    ] {
        if let Some(found) = models.iter().find(|m| m.eq_ignore_ascii_case(preferred)) {
            return found.clone();
        }
    }
    models
        .first()
        .cloned()
        .unwrap_or_else(|| "gemini-3.5-flash-lite".to_string())
}

pub fn is_conversational_gemini_model(m: &Value) -> Option<String> {
    let raw_name = m.get("name").and_then(|n| n.as_str())?;
    let methods_ok = m
        .get("supportedGenerationMethods")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().any(|s| s.as_str() == Some("generateContent")))
        .unwrap_or(false);
    if !methods_ok {
        return None;
    }
    let id = raw_name.trim_start_matches("models/");
    if !is_conversational_model_id(id) || is_deprecated_model(id) {
        return None;
    }
    Some(id.to_string())
}

pub fn extract_and_sort_live_models(raw_models: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for m in raw_models {
        let Some(raw_name) = m.get("name").and_then(|n| n.as_str()) else {
            continue;
        };
        let methods_ok = m
            .get("supportedGenerationMethods")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().any(|s| s.as_str() == Some("bidiGenerateContent")))
            .unwrap_or(false);
        let id = raw_name.trim_start_matches("models/");
        if (methods_ok || is_live_model_id(id))
            && is_live_model_id(id)
            && !out.iter().any(|x| x == id)
        {
            out.push(id.to_string());
        }
    }
    out.sort_by(|a, b| {
        // Put dedicated multi-modal Live voice/vision models before generic audio-only previews
        let score = |s: &str| {
            let l = s.to_ascii_lowercase();
            let prio = if l == "gemini-3.8-live" {
                0u8
            } else if l.contains("3.8-live") {
                1
            } else if l.contains("3.1-flash-live") {
                2
            } else if l.contains("native-audio-latest") {
                3
            } else if l.contains("native-audio") {
                4
            } else {
                5
            };
            (prio, gemini_model_sort_key(s))
        };
        score(a).cmp(&score(b))
    });
    out
}

static DISCOVERED_LIVE_MODELS: std::sync::OnceLock<Mutex<Vec<String>>> = std::sync::OnceLock::new();

pub fn discovered_live_models() -> Vec<String> {
    DISCOVERED_LIVE_MODELS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn extract_and_sort_tts_models(raw_models: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for m in raw_models {
        let Some(raw_name) = m.get("name").and_then(|n| n.as_str()) else {
            continue;
        };
        let methods_ok = m
            .get("supportedGenerationMethods")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().any(|s| s.as_str() == Some("generateContent")))
            .unwrap_or(false);
        if !methods_ok {
            continue;
        }
        let id = raw_name.trim_start_matches("models/");
        let low = id.to_ascii_lowercase();
        if low.starts_with("gemini-") && (low.contains("-tts") || low.contains("tts-")) && !out.iter().any(|x| x == id) {
            out.push(id.to_string());
        }
    }
    out.sort_by(|a, b| gemini_model_sort_key(a).cmp(&gemini_model_sort_key(b)));
    out
}

static DISCOVERED_TTS_MODELS: std::sync::OnceLock<Mutex<Vec<String>>> = std::sync::OnceLock::new();

pub fn discovered_tts_models() -> Vec<String> {
    DISCOVERED_TTS_MODELS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn filter_and_sort_model_objects(raw_models: &[Value]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for m in raw_models {
        if let Some(id) = is_conversational_gemini_model(m) {
            if !out.iter().any(|existing| existing == &id) {
                out.push(id);
            }
        }
    }
    if out.is_empty() {
        return Err("No compatible Gemini generateContent models found.".into());
    }
    out.sort_by(|a, b| gemini_model_sort_key(a).cmp(&gemini_model_sort_key(b)));
    Ok(out)
}

/// Parses a single `GET /v1beta/models` JSON page into raw model objects + optional `nextPageToken`.
pub fn parse_models_page_json(raw_json: &str) -> Result<(Vec<Value>, Option<String>), String> {
    let val: Value =
        serde_json::from_str(raw_json).map_err(|e| format!("Invalid models page JSON: {e}"))?;
    if let Some(err) = val.get("error") {
        let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Failed listing Gemini models");
        return Err(format!("Gemini API error ({code}): {msg}"));
    }
    let arr = val
        .get("models")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let next_token = val
        .get("nextPageToken")
        .and_then(|t| t.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Ok((arr, next_token))
}

#[cfg(test)]
pub fn parse_models_response(raw_json: &str) -> Result<Vec<String>, String> {
    let (arr, _) = parse_models_page_json(raw_json)?;
    filter_and_sort_model_objects(&arr)
}

pub(crate) fn fetch_all_models_http(api_key: &str) -> Result<Vec<String>, String> {
    let headers = format!("x-goog-api-key: {}\r\n", api_key.trim());
    let mut all_raw: Vec<Value> = Vec::new();
    let mut next_token: Option<String> = None;

    for page_idx in 0..16 {
        let path = match &next_token {
            Some(tok) => format!("/v1beta/models?pageSize=100&pageToken={}", url_encode_simple(tok)),
            None => "/v1beta/models?pageSize=100".to_string(),
        };
        let (_, raw) = winhttp_request("GET", "generativelanguage.googleapis.com", &path, &headers, &[])?;
        let (models, tok) = parse_models_page_json(&raw)?;
        all_raw.extend(models);
        next_token = tok;
        if next_token.is_none() {
            logger::info(&format!(
                "[ai] ListModels fetched {} total raw entries across {} page(s)",
                all_raw.len(),
                page_idx + 1
            ));
            break;
        }
    }

    let sorted = filter_and_sort_model_objects(&all_raw)?;
    let tts_sorted = extract_and_sort_tts_models(&all_raw);
    if !tts_sorted.is_empty() {
        logger::info(&format!("[ai] Discovered Gemini TTS model(s): {tts_sorted:?}"));
        if let Ok(mut g) = DISCOVERED_TTS_MODELS.get_or_init(|| Mutex::new(Vec::new())).lock() {
            *g = tts_sorted;
        }
    }
    let live_sorted = extract_and_sort_live_models(&all_raw);
    if !live_sorted.is_empty() {
        logger::info(&format!("[ai] Discovered Gemini Live model(s): {live_sorted:?}"));
        if let Ok(mut g) = DISCOVERED_LIVE_MODELS.get_or_init(|| Mutex::new(Vec::new())).lock() {
            *g = live_sorted;
        }
    }
    logger::info(&format!(
        "[ai] Filtered & sorted {} Gemini conversational model(s): {:?}",
        sorted.len(),
        sorted
    ));
    Ok(sorted)
}

fn url_encode_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Queries local Ollama (`GET /api/tags`) or LM Studio (`GET /v1/models`) models via native WinHTTP (100% offline).
pub fn fetch_local_models_http(provider: AiProvider, raw_base_url: &str) -> Result<Vec<String>, String> {
    if provider == AiProvider::GeminiCloud {
        return Err("fetch_local_models_http called for GeminiCloud".into());
    }
    let ep = parse_ai_base_url(raw_base_url, provider)?;
    let suffix = match provider {
        AiProvider::OllamaLocal => "/api/tags",
        AiProvider::LmStudioLocal => "/v1/models",
        AiProvider::GeminiCloud => unreachable!(),
    };
    let path = join_ai_endpoint_path(&ep.base_path, suffix);
    let (_status, _ct, bytes) = winhttp_request_bytes_endpoint(
        "GET",
        ep.is_https,
        &ep.host,
        ep.port,
        &path,
        "",
        &[],
        8_000,
        None,
    )
    .map_err(|_| format_local_ai_error(provider, raw_base_url, 0, ""))?;
    let raw = String::from_utf8(bytes).map_err(|e| format!("UTF-8 decode failed: {e}"))?;
    match provider {
        AiProvider::OllamaLocal => parse_ollama_tags_response(&raw),
        AiProvider::LmStudioLocal => parse_openai_models_response(&raw),
        AiProvider::GeminiCloud => unreachable!(),
    }
}

#[allow(clippy::too_many_arguments)]
fn execute_local_ai_stream_http(
    hwnd_raw: usize,
    stream_mailbox: &AiStreamMailbox,
    request_id: u64,
    provider: AiProvider,
    base_url: &str,
    model: &str,
    prior_turns: &[AiTurn],
    prompt: &str,
    attachments: &[UniversalAttachment],
    system_instruction: &str,
) -> (Result<String, String>, String, Option<String>, Option<u32>, Option<u32>, Vec<(String, String)>) {
    let clean_model = if model.trim().is_empty() {
        match provider {
            AiProvider::OllamaLocal => "llama3.2:latest".to_string(),
            AiProvider::LmStudioLocal => "local-model".to_string(),
            AiProvider::GeminiCloud => "gemini-3.5-flash-lite".to_string(),
        }
    } else {
        model.trim().to_string()
    };
    let ep = match parse_ai_base_url(base_url, provider) {
        Ok(e) => e,
        Err(e) => return (Err(e), clean_model, None, None, None, Vec::new()),
    };

    let (suffix, accept_hdr, body_val) = match provider {
        AiProvider::OllamaLocal => (
            "/api/chat",
            "Accept: application/x-ndjson, application/json\r\n",
            build_ollama_chat_body(
                &clean_model,
                prior_turns,
                prompt,
                attachments,
                system_instruction,
                true,
            ),
        ),
        AiProvider::LmStudioLocal => (
            "/v1/chat/completions",
            "Accept: text/event-stream\r\n",
            build_openai_chat_body(
                &clean_model,
                prior_turns,
                prompt,
                attachments,
                system_instruction,
                true,
            ),
        ),
        AiProvider::GeminiCloud => {
            return (
                Err("Invalid provider dispatch".into()),
                clean_model,
                None,
                None,
                None,
                Vec::new(),
            )
        }
    };

    let path = join_ai_endpoint_path(&ep.base_path, suffix);
    let body_bytes = match serde_json::to_vec(&body_val) {
        Ok(b) => b,
        Err(e) => return (Err(e.to_string()), clean_model, None, None, None, Vec::new()),
    };
    let headers_str = format!("Content-Type: application/json\r\n{accept_hdr}");

    let mut full_text = String::new();
    let mut line_buf = String::new();
    let mut raw_error_buf = String::new();
    let mut in_tok: Option<u32> = None;
    let mut out_tok: Option<u32> = None;
    let mut stream_err: Option<String> = None;

    let push_delta = |delta: String, full_text: &mut String| {
        full_text.push_str(&delta);
        if let Ok(mut g) = stream_mailbox.lock() {
            g.push(AiStreamChunk {
                request_id,
                delta,
            });
        }
        unsafe {
            let hwnd = HWND(hwnd_raw as _);
            let _ = PostMessageW(
                Some(hwnd),
                WM_APP_AI_CHUNK,
                WPARAM(request_id as usize),
                LPARAM(0),
            );
        }
    };

    let process_line = |raw_line: &str,
                        full_text: &mut String,
                        in_tok: &mut Option<u32>,
                        out_tok: &mut Option<u32>,
                        stream_err: &mut Option<String>| {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            return;
        }
        let parsed = match provider {
            AiProvider::OllamaLocal => parse_ollama_ndjson_line(trimmed),
            AiProvider::LmStudioLocal => {
                if let Some(data) = trimmed.strip_prefix("data:") {
                    parse_openai_sse_data_line(data)
                } else if trimmed.starts_with('{') {
                    parse_openai_sse_data_line(trimmed)
                } else {
                    Ok(LocalStreamLine::default())
                }
            }
            AiProvider::GeminiCloud => Ok(LocalStreamLine::default()),
        };
        match parsed {
            Ok(info) => {
                if info.input_tokens.is_some() {
                    *in_tok = info.input_tokens;
                }
                if info.output_tokens.is_some() {
                    *out_tok = info.output_tokens;
                }
                if let Some(delta) = info.text_delta {
                    push_delta(delta, full_text);
                }
            }
            Err(e) => {
                if full_text.is_empty() && stream_err.is_none() {
                    *stream_err = Some(e);
                }
            }
        }
    };

    let status = match winhttp_stream_post_endpoint(
        ep.is_https,
        &ep.host,
        ep.port,
        &path,
        &headers_str,
        &body_bytes,
        |chunk_str| {
            if full_text.is_empty() && raw_error_buf.len() < 4096 {
                let take = (4096 - raw_error_buf.len()).min(chunk_str.len());
                raw_error_buf.push_str(&chunk_str[..take]);
            }
            line_buf.push_str(chunk_str);
            while let Some(nl) = line_buf.find('\n') {
                let mut line = line_buf[..nl].to_string();
                line_buf.drain(..=nl);
                if line.ends_with('\r') {
                    line.pop();
                }
                process_line(
                    &line,
                    &mut full_text,
                    &mut in_tok,
                    &mut out_tok,
                    &mut stream_err,
                );
            }
        },
    ) {
        Ok(s) => s,
        Err(_) => {
            return (
                Err(format_local_ai_error(provider, base_url, 0, "")),
                clean_model,
                None,
                None,
                None,
                Vec::new(),
            )
        }
    };

    if !line_buf.trim().is_empty() {
        process_line(
            &line_buf,
            &mut full_text,
            &mut in_tok,
            &mut out_tok,
            &mut stream_err,
        );
    }

    if let Some(err) = stream_err {
        return (Err(err), clean_model, None, in_tok, out_tok, Vec::new());
    }
    if !full_text.trim().is_empty() {
        return (
            Ok(full_text.trim().to_string()),
            clean_model,
            None,
            in_tok,
            out_tok,
            Vec::new(),
        );
    }

    (
        Err(format_local_ai_error(provider, base_url, status, &raw_error_buf)),
        clean_model,
        None,
        in_tok,
        out_tok,
        Vec::new(),
    )
}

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

/// Uploads a binary attachment > 6 MB via Gemini Files API multipart upload (`upload/v1beta/files`)
/// so large PDFs/audio/videos succeed without exceeding JSON inline_data payload sizes.
fn upload_large_file_to_gemini(
    api_key: &str,
    att: &UniversalAttachment,
) -> Result<String, String> {
    let boundary = "----MyNotchGeminiBoundary7f3a9c";
    let mut body: Vec<u8> = Vec::with_capacity(att.bytes.len() + 512);
    let meta_json = json!({
        "file": { "display_name": att.label }
    })
    .to_string();

    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
    body.extend_from_slice(meta_json.as_bytes());
    body.extend_from_slice(b"\r\n");

    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", att.mime_type).as_bytes());
    body.extend_from_slice(&att.bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let headers = format!(
        "X-Goog-Upload-Protocol: multipart\r\nContent-Type: multipart/related; boundary={boundary}\r\nx-goog-api-key: {}\r\n",
        api_key.trim()
    );

    let (status, raw) = winhttp_request(
        "POST",
        "generativelanguage.googleapis.com",
        "/upload/v1beta/files?uploadType=multipart",
        &headers,
        &body,
    )?;
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Gemini Files API parse error (HTTP {status}): {e}"))?;
    if let Some(uri) = val
        .get("file")
        .and_then(|f| f.get("uri"))
        .and_then(|u| u.as_str())
    {
        Ok(uri.to_string())
    } else {
        Err(format!("Gemini Files API failed (HTTP {status}): {raw}"))
    }
}

/// Converts Gemini HTTP codes & JSON errors into clean, actionable messages.
pub fn format_human_gemini_error(status: u32, raw_body: &str) -> String {
    if let Err(parsed) = parse_gemini_response(raw_body) {
        if status == 401 || status == 403 {
            return format!("Invalid or unauthorized Gemini API key (HTTP {status}). Check Settings -> Ask AI.");
        }
        if status == 429 {
            let low = parsed.to_ascii_lowercase();
            if low.contains("plan and billing") || low.contains("limit: 0") {
                return "Gemini quota exhausted for this model tier (HTTP 429). Check plan/billing or switch model.".into();
            }
            return "Gemini rate limit / quota reached (HTTP 429). Wait a moment and retry.".into();
        }
        if status == 404 {
            return format!("Selected Gemini model is unavailable ({parsed}).");
        }
        if (500..600).contains(&status) {
            return format!("Gemini servers are temporarily busy (HTTP {status}). Please retry.");
        }
        return parsed;
    }
    match status {
        0 => "Network timeout or connection failure calling Gemini API.".into(),
        401 | 403 => format!("Invalid or unauthorized Gemini API key (HTTP {status})."),
        404 => "Selected Gemini model was not found (HTTP 404).".into(),
        429 => "Gemini rate limit reached (HTTP 429). Wait a moment and retry.".into(),
        500..=599 => format!("Gemini servers are temporarily unavailable (HTTP {status})."),
        _ => format!("Gemini request failed (HTTP {status})."),
    }
}

#[allow(clippy::too_many_arguments)]
fn attempt_gemini_stream_http(
    hwnd_raw: usize,
    stream_mailbox: &AiStreamMailbox,
    request_id: u64,
    headers_str: &str,
    clean_model: &str,
    body_bytes: &[u8],
) -> (Result<String, String>, u32, Option<u32>, Option<u32>, Vec<(String, String)>) {
    let path_str = format!("/v1beta/models/{clean_model}:streamGenerateContent?alt=sse");
    let mut full_text = String::new();
    let mut line_buf = String::new();
    let mut raw_error_buf = String::new();
    let mut in_tok: Option<u32> = None;
    let mut out_tok: Option<u32> = None;
    let mut sources: Vec<(String, String)> = Vec::new();

    let status = match winhttp_stream_post(
        "generativelanguage.googleapis.com",
        &path_str,
        headers_str,
        body_bytes,
        |chunk_str| {
            // Only capture raw error payload while no streamed answer text has arrived yet.
            if full_text.is_empty() && raw_error_buf.len() < 4096 {
                let take = (4096 - raw_error_buf.len()).min(chunk_str.len());
                raw_error_buf.push_str(&chunk_str[..take]);
            }
            line_buf.push_str(chunk_str);
            while let Some(nl) = line_buf.find('\n') {
                let mut line = line_buf[..nl].to_string();
                line_buf.drain(..=nl);
                if line.ends_with('\r') {
                    line.pop();
                }
                if let Some(data) = line.strip_prefix("data:") {
                    match parse_sse_data_line_rich(data) {
                        Ok(info) => {
                            if info.input_tokens.is_some() {
                                in_tok = info.input_tokens;
                            }
                            if info.output_tokens.is_some() {
                                out_tok = info.output_tokens;
                            }
                            for src in info.sources {
                                if !sources.iter().any(|(_, u)| u == &src.1) {
                                    sources.push(src);
                                }
                            }
                            if let Some(delta) = info.text_delta {
                                full_text.push_str(&delta);
                                if let Ok(mut g) = stream_mailbox.lock() {
                                    g.push(AiStreamChunk {
                                        request_id,
                                        delta,
                                    });
                                }
                                unsafe {
                                    let hwnd = HWND(hwnd_raw as _);
                                    let _ = PostMessageW(
                                        Some(hwnd),
                                        WM_APP_AI_CHUNK,
                                        WPARAM(request_id as usize),
                                        LPARAM(0),
                                    );
                                }
                            }
                        }
                        Err(err_msg) => {
                            if full_text.is_empty() {
                                full_text = format!("__ERR__{err_msg}");
                            }
                        }
                    }
                }
            }
        },
    ) {
        Ok(s) => s,
        Err(e) => return (Err(e), 0, None, None, Vec::new()),
    };

    if let Some(err) = full_text.strip_prefix("__ERR__") {
        return (Err(err.to_string()), status, in_tok, out_tok, sources);
    }

    if !line_buf.trim().is_empty() {
        if let Some(data) = line_buf.trim().strip_prefix("data:") {
            if let Ok(info) = parse_sse_data_line_rich(data) {
                if info.input_tokens.is_some() {
                    in_tok = info.input_tokens;
                }
                if info.output_tokens.is_some() {
                    out_tok = info.output_tokens;
                }
                if let Some(delta) = info.text_delta {
                    full_text.push_str(&delta);
                }
            }
        }
    }

    if !full_text.trim().is_empty() {
        return (Ok(full_text.trim().to_string()), status, in_tok, out_tok, sources);
    }

    (
        Err(format_human_gemini_error(status, &raw_error_buf)),
        status,
        in_tok,
        out_tok,
        sources,
    )
}

/// Builds an ordered list of reliable fast fallback models excluding `primary_model`
/// and specialist non-chat models.
pub fn build_fallback_candidates(primary_model: &str, available_models: &[String]) -> Vec<String> {
    let clean_primary = primary_model.trim().trim_start_matches("models/");
    let mut out = Vec::new();
    let preferred_fast = [
        "gemini-3.5-flash-lite",
        "gemini-flash-lite-latest",
        "gemini-3-flash-preview",
        "gemini-3.8-flash",
    ];
    for p in preferred_fast {
        if !p.eq_ignore_ascii_case(clean_primary)
            && !is_deprecated_model(p)
            && (available_models.is_empty()
                || available_models.iter().any(|m| m.eq_ignore_ascii_case(p)))
            && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(p))
        {
            out.push(p.to_string());
        }
    }
    // Keep remaining verified fast defaults ahead of unverified / slow `/models` aliases so `.take(4)` hits fast HTTP 200 models.
    for safety in preferred_fast {
        if !safety.eq_ignore_ascii_case(clean_primary)
            && !is_deprecated_model(safety)
            && !out.iter().any(|x| x.eq_ignore_ascii_case(safety))
        {
            out.push(safety.to_string());
        }
    }
    for m in available_models {
        let low = m.to_ascii_lowercase();
        if m.eq_ignore_ascii_case(clean_primary)
            || is_deprecated_model(m)
            || out.iter().any(|x| x.eq_ignore_ascii_case(m))
            || low.contains("-pro")
            || low.contains("-tts")
            || low.contains("transcribe")
            || low.contains("robotics")
        {
            continue;
        }
        out.push(m.clone());
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn execute_gemini_stream_http(
    hwnd_raw: usize,
    stream_mailbox: &AiStreamMailbox,
    request_id: u64,
    api_key: &str,
    model: &str,
    prior_turns: &[AiTurn],
    prompt: &str,
    attachments: &[UniversalAttachment],
    audio: Option<&AudioAttachment>,
    web_search: bool,
    system_instruction: &str,
    auto_fallback: bool,
    available_models: &[String],
) -> (Result<String, String>, String, Option<String>, Option<u32>, Option<u32>, Vec<(String, String)>) {
    let original_model = model.trim().trim_start_matches("models/").to_string();
    let (active_model, pre_fallback_from) =
        resolve_preferred_start_model(&original_model, available_models, auto_fallback);
    if let Some(ref orig) = pre_fallback_from {
        logger::info(&format!(
            "[ai] skipping cooled model '{orig}' -> starting directly on fast working model '{active_model}'"
        ));
    }
    if api_key.trim().is_empty() {
        return (
            Err("No Gemini API key configured. Open Settings -> Ask AI to add your key.".into()),
            active_model,
            None,
            None,
            None,
            Vec::new(),
        );
    }

    let mut uploaded_uris: Vec<(usize, String, String)> = Vec::new();
    for (idx, att) in attachments.iter().enumerate() {
        if att.kind != AttachmentKind::TextCode && att.bytes.len() > 6 * 1024 * 1024 {
            match upload_large_file_to_gemini(api_key, att) {
                Ok(uri) => {
                    logger::event(&format!("[ai] uploaded large attachment '{}' via Files API", att.label));
                    uploaded_uris.push((idx, uri, att.mime_type.clone()));
                }
                Err(e) => return (Err(e), active_model, None, None, None, Vec::new()),
            }
        }
    }

    let body = build_generate_content_body_full(
        prior_turns,
        prompt,
        attachments,
        audio,
        web_search,
        system_instruction,
        &uploaded_uris,
    );
    let body_bytes = match serde_json::to_vec(&body) {
        Ok(b) => b,
        Err(e) => return (Err(e.to_string()), active_model, None, None, None, Vec::new()),
    };

    let headers_str = format!(
        "Content-Type: application/json\r\nAccept: text/event-stream\r\nx-goog-api-key: {}\r\n",
        api_key.trim()
    );

    // 1. Try primary (or pre-warmed sticky working) model cleanly with up to 2 retries on 5xx / timeout.
    let (mut last_res, mut last_status, mut last_in, mut last_out, mut last_src) =
        attempt_gemini_stream_http(
            hwnd_raw,
            stream_mailbox,
            request_id,
            &headers_str,
            &active_model,
            &body_bytes,
        );
    if last_res.is_ok() {
        note_model_succeeded(&active_model, pre_fallback_from.is_some());
        return (
            last_res,
            active_model,
            pre_fallback_from,
            last_in,
            last_out,
            last_src,
        );
    }
    if last_status == 429 {
        mark_model_unhealthy(&active_model, ModelHealthReason::QuotaZero429);
    } else if last_status == 404 {
        mark_model_unhealthy(&active_model, ModelHealthReason::NotFound404);
    } else if last_status == 0 || (500..=504).contains(&last_status) {
        let _ = note_model_transient_503(&active_model);
    }

    if !auto_fallback && (last_status == 0 || (500..=504).contains(&last_status)) {
        logger::warn(&format!(
            "[ai] transient failure on '{active_model}' (status={last_status}), quick retry after 300ms..."
        ));
        std::thread::sleep(Duration::from_millis(300));
        (last_res, last_status, last_in, last_out, last_src) = attempt_gemini_stream_http(
            hwnd_raw,
            stream_mailbox,
            request_id,
            &headers_str,
            &active_model,
            &body_bytes,
        );
        if last_res.is_ok() {
            note_model_succeeded(&active_model, pre_fallback_from.is_some());
            return (
                last_res,
                active_model,
                pre_fallback_from,
                last_in,
                last_out,
                last_src,
            );
        }
        if last_status == 429 {
            mark_model_unhealthy(&active_model, ModelHealthReason::QuotaZero429);
        } else if last_status == 404 {
            mark_model_unhealthy(&active_model, ModelHealthReason::NotFound404);
        } else if last_status == 0 || (500..=504).contains(&last_status) {
            let _ = note_model_transient_503(&active_model);
        }
    }

    // 2. Smart automatic fallback on HTTP 429 (quota=0/rate), 404, or persistent 503/timeout.
    let fallback_eligible = last_status == 429
        || last_status == 404
        || last_status == 0
        || (500..=504).contains(&last_status);
    if auto_fallback && fallback_eligible {
        let candidates = build_fallback_candidates(&original_model, available_models);
        for fb in candidates
            .into_iter()
            .filter(|m| !m.eq_ignore_ascii_case(&active_model) && !is_model_in_cooldown(m))
            .take(4)
        {
            logger::warn(&format!(
                "[ai] primary '{active_model}' failed (status={last_status}), falling back to '{fb}'"
            ));
            let (rf, sf, inf, outf, srcf) = attempt_gemini_stream_http(
                hwnd_raw,
                stream_mailbox,
                request_id,
                &headers_str,
                &fb,
                &body_bytes,
            );
            if rf.is_ok() {
                note_model_succeeded(&fb, true);
                return (rf, fb, Some(original_model), inf, outf, srcf);
            }
            if sf == 429 {
                mark_model_unhealthy(&fb, ModelHealthReason::QuotaZero429);
            } else if sf == 404 {
                mark_model_unhealthy(&fb, ModelHealthReason::NotFound404);
            } else if (500..=504).contains(&sf) || sf == 0 {
                let _ = note_model_transient_503(&fb);
            }
            last_res = rf;
            last_status = sf;
            last_in = inf;
            last_out = outf;
            last_src = srcf;
            if last_status == 401 || last_status == 403 {
                break;
            }
        }
    }

    (last_res, active_model, pre_fallback_from, last_in, last_out, last_src)
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn winhttp_request(
    verb: &str,
    host: &str,
    path: &str,
    headers: &str,
    body: &[u8],
) -> Result<(u32, String), String> {
    winhttp_request_with_stop(verb, host, path, headers, body, None)
}

pub(crate) fn winhttp_request_with_stop(
    verb: &str,
    host: &str,
    path: &str,
    headers: &str,
    body: &[u8],
    stop: Option<&AtomicBool>,
) -> Result<(u32, String), String> {
    let (status, _ct, bytes) =
        winhttp_request_bytes_with_stop(verb, host, path, headers, body, 45_000, stop)?;
    String::from_utf8(bytes)
        .map(|s| (status, s))
        .map_err(|e| format!("UTF-8 decode failed: {e}"))
}

#[inline]
fn winhttp_optional_headers(headers_w: &[u16]) -> Option<&[u16]> {
    if headers_w.is_empty() {
        None
    } else {
        Some(headers_w)
    }
}

#[inline]
fn winhttp_optional_body(body: &[u8]) -> Option<*const core::ffi::c_void> {
    if body.is_empty() {
        None
    } else {
        Some(body.as_ptr() as *const _)
    }
}

pub(crate) fn winhttp_request_bytes_with_stop(
    verb: &str,
    host: &str,
    path: &str,
    headers: &str,
    body: &[u8],
    recv_timeout_ms: i32,
    stop: Option<&AtomicBool>,
) -> Result<(u32, String, Vec<u8>), String> {
    winhttp_request_bytes_endpoint(verb, true, host, 443, path, headers, body, recv_timeout_ms, stop)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn winhttp_request_bytes_endpoint(
    verb: &str,
    is_https: bool,
    host: &str,
    port: u16,
    path: &str,
    headers: &str,
    body: &[u8],
    recv_timeout_ms: i32,
    stop: Option<&AtomicBool>,
) -> Result<(u32, String, Vec<u8>), String> {
    if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
        return Err("Cancelled".into());
    }
    unsafe {
        let h_session = if is_https {
            shared_winhttp_session()
        } else {
            local_winhttp_session()
        }
        .ok_or_else(|| "WinHttpOpen failed".to_string())?;
        let host_w = to_wide(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), port, 0);
        if h_connect.is_null() {
            return Err("WinHttpConnect failed".into());
        }
        let verb_w = to_wide(verb);
        let path_w = to_wide(path);
        let flags = if is_https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            return Err("WinHttpOpenRequest failed".into());
        }

        let _ = WinHttpSetTimeouts(h_request, 10_000, 15_000, 15_000, recv_timeout_ms);

        let headers_w: Vec<u16> = headers.encode_utf16().collect();
        let ok = WinHttpSendRequest(
            h_request,
            winhttp_optional_headers(&headers_w),
            winhttp_optional_body(body),
            body.len() as u32,
            body.len() as u32,
            0,
        );

        let result = if ok.is_ok() && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok()
        {
            let mut status: u32 = 0;
            let mut status_sz = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut _ as *mut _),
                &mut status_sz,
                std::ptr::null_mut(),
            );
            let mut ct_buf = [0u16; 128];
            let mut ct_bytes = (ct_buf.len() * std::mem::size_of::<u16>()) as u32;
            let content_type = if WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_CONTENT_TYPE,
                PCWSTR::null(),
                Some(ct_buf.as_mut_ptr() as *mut _),
                &mut ct_bytes,
                std::ptr::null_mut(),
            )
            .is_ok()
            {
                let u16_len = (ct_bytes as usize) / std::mem::size_of::<u16>();
                String::from_utf16_lossy(&ct_buf[..u16_len.min(ct_buf.len())])
                    .trim_end_matches('\0')
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
            } else {
                String::new()
            };

            let mut out = Vec::new();
            let mut cancelled = false;
            loop {
                if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
                    cancelled = true;
                    break;
                }
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let mut chunk = vec![0u8; avail as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(h_request, chunk.as_mut_ptr() as *mut _, avail, &mut read).is_err()
                    || read == 0
                {
                    break;
                }
                out.extend_from_slice(&chunk[..read as usize]);
            }
            if cancelled {
                Err("Cancelled".into())
            } else {
                Ok((status, content_type, out))
            }
        } else {
            let err = windows::Win32::Foundation::GetLastError().0;
            Err(format!("Network request failed (Win32 error {err})"))
        };

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        result
    }
}

fn winhttp_stream_post<F: FnMut(&str)>(
    host: &str,
    path: &str,
    headers: &str,
    body: &[u8],
    on_chunk: F,
) -> Result<u32, String> {
    winhttp_stream_post_endpoint(true, host, 443, path, headers, body, on_chunk)
}

fn winhttp_stream_post_endpoint<F: FnMut(&str)>(
    is_https: bool,
    host: &str,
    port: u16,
    path: &str,
    headers: &str,
    body: &[u8],
    mut on_chunk: F,
) -> Result<u32, String> {
    unsafe {
        let h_session = if is_https {
            shared_winhttp_session()
        } else {
            local_winhttp_session()
        }
        .ok_or_else(|| "WinHttpOpen failed".to_string())?;

        let host_w = to_wide(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), port, 0);
        if h_connect.is_null() {
            return Err("WinHttpConnect failed".into());
        }

        let verb_w = to_wide("POST");
        let path_w = to_wide(path);
        let flags = if is_https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            return Err("WinHttpOpenRequest failed".into());
        }

        // Tight <= 6s connect & first-byte timeout for cloud fallback; longer warmup window for local LLMs.
        if is_https {
            let _ = WinHttpSetTimeouts(h_request, 3_000, 5_000, 6_000, 6_000);
        } else {
            let _ = WinHttpSetTimeouts(h_request, 3_000, 5_000, 15_000, 45_000);
        }

        let headers_w: Vec<u16> = headers.encode_utf16().collect();
        let ok = WinHttpSendRequest(
            h_request,
            winhttp_optional_headers(&headers_w),
            winhttp_optional_body(body),
            body.len() as u32,
            body.len() as u32,
            0,
        );

        let result = if ok.is_ok() && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok()
        {
            let mut status: u32 = 0;
            let mut status_sz = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut _ as *mut _),
                &mut status_sz,
                std::ptr::null_mut(),
            );
            let mut pending_bytes: Vec<u8> = Vec::new();
            let mut got_first_byte = false;
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let to_read = avail.min(16384);
                let mut chunk = vec![0u8; to_read as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(h_request, chunk.as_mut_ptr() as *mut _, to_read, &mut read)
                    .is_err()
                    || read == 0
                {
                    break;
                }
                if !got_first_byte {
                    got_first_byte = true;
                    let _ = WinHttpSetTimeouts(h_request, 3_000, 5_000, 6_000, 30_000);
                }
                pending_bytes.extend_from_slice(&chunk[..read as usize]);
                let valid_len = match std::str::from_utf8(&pending_bytes) {
                    Ok(valid) => {
                        on_chunk(valid);
                        pending_bytes.len()
                    }
                    Err(e) => {
                        let up_to = e.valid_up_to();
                        if up_to > 0 {
                            if let Ok(valid) = std::str::from_utf8(&pending_bytes[..up_to]) {
                                on_chunk(valid);
                            }
                        }
                        up_to
                    }
                };
                if valid_len > 0 {
                    pending_bytes.drain(..valid_len);
                }
            }
            if !pending_bytes.is_empty() {
                let lossy = String::from_utf8_lossy(&pending_bytes);
                on_chunk(&lossy);
            }
            Ok(status)
        } else {
            let err = windows::Win32::Foundation::GetLastError().0;
            Err(format!("Network request failed (Win32 error {err})"))
        };

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        result
    }
}

#[allow(dead_code)]
fn _unused_pwstr_check(_: PWSTR) {}

#[allow(clippy::too_many_arguments)]
pub fn extract_text_via_gemini_vision(
    api_key: &str,
    png_bytes: &[u8],
    lang_mode: OcrLanguageMode,
) -> Result<String, String> {
    extract_text_via_gemini_vision_with_mime(api_key, png_bytes, "image/png", lang_mode)
}

/// High-accuracy Gemini Vision OCR extraction accepting PNG, JPEG, or WebP image bytes.
pub fn extract_text_via_gemini_vision_with_mime(
    api_key: &str,
    img_bytes: &[u8],
    mime_type: &str,
    lang_mode: OcrLanguageMode,
) -> Result<String, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("No Gemini API key configured for Vision OCR.".into());
    }
    if img_bytes.is_empty() {
        return Err("Empty OCR screenshot".into());
    }
    let instruction = match lang_mode {
        OcrLanguageMode::Auto => {
            "Extract all text verbatim from this screenshot, preserving Arabic and English accurately with no commentary."
        }
        OcrLanguageMode::English => {
            "Extract all text verbatim from this screenshot, preserving English text, code, numbers, and punctuation accurately with no commentary."
        }
        OcrLanguageMode::Arabic => {
            "Extract all text verbatim from this screenshot, preserving Arabic script and numbers accurately with no commentary."
        }
    };
    let body = json!({
        "contents": [{
            "role": "user",
            "parts": [
                {
                    "inline_data": {
                        "mime_type": mime_type,
                        "data": base64::encode(img_bytes),
                    }
                },
                { "text": instruction }
            ]
        }],
        "generationConfig": {
            "temperature": 0.0
        }
    });
    let body_bytes = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
    let headers = format!("Content-Type: application/json\r\nx-goog-api-key: {key}\r\n");

    let mut last_err = String::from("Vision OCR request failed");
    for model in [
        "gemini-3.5-flash-lite",
        "gemini-flash-lite-latest",
        "gemini-3-flash-preview",
        "gemini-3.8-flash",
    ] {
        if is_model_in_cooldown(model) {
            continue;
        }
        let path = format!("/v1beta/models/{model}:generateContent");
        match winhttp_request("POST", "generativelanguage.googleapis.com", &path, &headers, &body_bytes) {
            Ok((status, raw)) if (200..300).contains(&status) => {
                let parsed = parse_gemini_response(&raw)?;
                note_model_succeeded(model, false);
                let clean = parsed.trim().to_string();
                if clean.is_empty() {
                    last_err = "Vision OCR found no text in region".into();
                } else {
                    logger::event(&format!(
                        "[ocr] Gemini Vision OCR succeeded via {model} ({} chars)",
                        clean.chars().count()
                    ));
                    return Ok(clean);
                }
            }
            Ok((status, raw)) => {
                #[cfg(test)]
                eprintln!("[ocr-vision] {model} HTTP {status}: {}", raw.chars().take(180).collect::<String>());
                if status == 429 || status == 404 {
                    mark_model_cooldown(model);
                }
                last_err = format_human_gemini_error(status, &raw);
                if status == 401 || status == 403 {
                    return Err(last_err);
                }
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

pub const WM_APP_TRANSLATE_DONE: u32 = 0x8000 + 73;

#[derive(Debug, Clone)]
pub struct TranslateResult {
    pub source: String,
    pub translated: String,
    pub direction: String,
    pub error: Option<String>,
}

static TRANSLATE_MAILBOX: OnceLock<Mutex<Option<TranslateResult>>> = OnceLock::new();

pub fn take_translate_result() -> Option<TranslateResult> {
    TRANSLATE_MAILBOX
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()?
        .take()
}

pub fn detect_ar_en_direction(text: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    let mut arabic_chars = 0usize;
    let mut latin_chars = 0usize;
    for ch in text.chars() {
        let code = ch as u32;
        if (0x0600..=0x06FF).contains(&code)
            || (0x0750..=0x077F).contains(&code)
            || (0xFB50..=0xFDFF).contains(&code)
            || (0xFE70..=0xFEFF).contains(&code)
        {
            arabic_chars += 1;
        } else if ch.is_ascii_alphabetic() {
            latin_chars += 1;
        }
    }
    let total = arabic_chars + latin_chars;
    if total > 0 && arabic_chars * 5 >= total {
        ("AR -> EN", "ar", "en", "English")
    } else {
        ("EN -> AR", "en", "ar", "Arabic")
    }
}

fn percent_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push_str("%20"),
            v => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{v:02X}");
            }
        }
    }
    out
}

fn translate_via_gemini(api_key: &str, text: &str, target_lang_name: &str) -> Result<String, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("No API key".into());
    }
    let prompt = format!(
        "Translate the following text to {target_lang_name} naturally and accurately. Return ONLY the translated text with no quotes, markdown, or commentary:\n\n{text}"
    );
    let body = json!({
        "contents": [{
            "role": "user",
            "parts": [{ "text": prompt }]
        }],
        "generationConfig": {
            "temperature": 0.1
        }
    });
    let body_bytes = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
    let headers = format!("Content-Type: application/json\r\nx-goog-api-key: {key}\r\n");

    let mut last_err = String::from("Gemini translation failed");
    for model in [
        "gemini-3.5-flash-lite",
        "gemini-flash-lite-latest",
        "gemini-3-flash-preview",
        "gemini-3.8-flash",
    ] {
        if is_model_in_cooldown(model) {
            continue;
        }
        let path = format!("/v1beta/models/{model}:generateContent");
        match winhttp_request("POST", "generativelanguage.googleapis.com", &path, &headers, &body_bytes) {
            Ok((status, raw)) if (200..300).contains(&status) => {
                let parsed = parse_gemini_response(&raw)?;
                note_model_succeeded(model, false);
                let clean = parsed.trim().to_string();
                if !clean.is_empty() {
                    return Ok(clean);
                }
            }
            Ok((status, raw)) => {
                if status == 429 || status == 404 {
                    mark_model_cooldown(model);
                }
                last_err = format_human_gemini_error(status, &raw);
            }
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn translate_via_public_endpoint(text: &str, sl: &str, tl: &str) -> Result<String, String> {
    let enc = percent_encode_query(text);
    let path = format!("/translate_a/single?client=gtx&sl={sl}&tl={tl}&dt=t&q={enc}");
    let (status, raw) = winhttp_request("GET", "translate.googleapis.com", &path, "", &[])?;
    if !(200..300).contains(&status) {
        return Err(format!("Translator HTTP {status}"));
    }
    let val: Value = serde_json::from_str(&raw).map_err(|e| format!("Invalid translator JSON: {e}"))?;
    let mut joined = String::new();
    if let Some(arr) = val.get(0).and_then(|v| v.as_array()) {
        for seg in arr {
            if let Some(part) = seg.get(0).and_then(|s| s.as_str()) {
                joined.push_str(part);
            }
        }
    }
    let clean = joined.trim().to_string();
    if clean.is_empty() {
        Err("Empty translation response".into())
    } else {
        Ok(clean)
    }
}

pub fn spawn_instant_translate(hwnd: HWND, text: String, api_key: String) {
    let hwnd_raw = hwnd.0 as usize;
    let clipped: String = text.trim().chars().take(1800).collect();
    std::thread::Builder::new()
        .name("MyNotchTranslator".into())
        .spawn(move || {
            let (direction, sl, tl, target_name) = detect_ar_en_direction(&clipped);
            let res = if !api_key.trim().is_empty() {
                translate_via_gemini(&api_key, &clipped, target_name)
                    .or_else(|_| translate_via_public_endpoint(&clipped, sl, tl))
            } else {
                translate_via_public_endpoint(&clipped, sl, tl)
            };

            let item = match res {
                Ok(translated) => TranslateResult {
                    source: clipped,
                    translated,
                    direction: direction.to_string(),
                    error: None,
                },
                Err(e) => TranslateResult {
                    source: clipped,
                    translated: String::new(),
                    direction: direction.to_string(),
                    error: Some(e),
                },
            };

            if let Ok(mut slot) = TRANSLATE_MAILBOX.get_or_init(|| Mutex::new(None)).lock() {
                *slot = Some(item);
            }
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as _)),
                    WM_APP_TRANSLATE_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        })
        .ok();
}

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
