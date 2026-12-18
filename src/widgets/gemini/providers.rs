use super::*;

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
pub(super) fn execute_local_ai_stream_http(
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
pub(super) fn execute_gemini_stream_http(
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

