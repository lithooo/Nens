use super::*;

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

