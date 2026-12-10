//! Global AI Voice Dictation (Arabic + English + mixed, into any Windows app)
//! with Gemini multimodal audio transcription and focus-preserving text injection.

use std::sync::{Arc, Mutex};

use serde_json::json;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    VK_CONTROL, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::logger;
use crate::util::{base64, clipboard};
use crate::widgets::gemini::{winhttp_request, AudioAttachment};

pub const WM_APP_DICTATION_DONE: u32 = 0x8000 + 51;

#[derive(Debug, Clone)]
pub struct DictationResult {
    pub text: Result<String, String>,
}

pub type DictationMailbox = Arc<Mutex<Option<DictationResult>>>;

const DICTATION_INSTRUCTION: &str = "Transcribe the spoken audio accurately in its original language (Arabic, English, or mixed Arabic-English). Clean up speech filler, apply natural punctuation, and output ONLY the final ready-to-paste text with zero quotes, labels, or explanation.";

pub fn spawn_dictate_audio(
    hwnd: HWND,
    mailbox: DictationMailbox,
    api_key: String,
    preferred_model: String,
    audio: AudioAttachment,
) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let res = transcribe_wav_via_gemini(&api_key, &preferred_model, &audio.wav_bytes);
        if let Ok(mut g) = mailbox.lock() {
            *g = Some(DictationResult { text: res });
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as _)),
                WM_APP_DICTATION_DONE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn transcribe_wav_via_gemini(
    api_key: &str,
    preferred_model: &str,
    wav_bytes: &[u8],
) -> Result<String, String> {
    if wav_bytes.len() < 4000 {
        return Err("Dictation too short".into());
    }
    transcribe_audio_bytes_via_gemini(api_key, preferred_model, "audio/wav", wav_bytes)
}

fn transcribe_audio_bytes_via_gemini(
    api_key: &str,
    preferred_model: &str,
    mime_type: &str,
    audio_bytes: &[u8],
) -> Result<String, String> {
    if api_key.trim().is_empty() {
        return Err("Configure Gemini API Key in Settings for Voice Transcription".into());
    }
    if audio_bytes.len() < 1024 {
        return Err("Voice audio too short".into());
    }
    let b64 = base64::encode(audio_bytes);
    let body = json!({
        "system_instruction": { "parts": [{ "text": DICTATION_INSTRUCTION }] },
        "contents": [{
            "role": "user",
            "parts": [
                { "text": "Transcribe this audio accurately." },
                { "inline_data": { "mime_type": mime_type, "data": b64 } }
            ]
        }],
        "generationConfig": { "temperature": 0.1 }
    });
    let body_bytes = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
    let headers = format!(
        "Content-Type: application/json\r\nx-goog-api-key: {}\r\n",
        api_key.trim()
    );
    let primary = if preferred_model.trim().is_empty() {
        "gemini-3.5-flash-lite"
    } else {
        preferred_model.trim()
    };
    let mut candidates = vec![primary];
    for fallback in ["gemini-3.5-flash-lite", "gemini-flash-lite-latest"] {
        if !candidates.iter().any(|c| c.eq_ignore_ascii_case(fallback)) {
            candidates.push(fallback);
        }
    }
    let mut last_err = String::new();
    for model in candidates {
        let path = format!("/v1beta/models/{model}:generateContent");
        match winhttp_request(
            "POST",
            "generativelanguage.googleapis.com",
            &path,
            &headers,
            &body_bytes,
        ) {
            Ok((status, raw)) if (200..300).contains(&status) => return parse_dictation_json(&raw),
            Ok((status, _)) => last_err = format!("Transcription HTTP {status}"),
            Err(e) => last_err = e,
        }
    }
    Err(if last_err.is_empty() { "Transcription failed".into() } else { last_err })
}

pub fn parse_dictation_json(raw: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(raw).map_err(|e| format!("JSON: {e}"))?;
    let parts = v["candidates"][0]["content"]["parts"]
        .as_array()
        .ok_or_else(|| "Empty dictation response".to_string())?;
    let mut out = String::new();
    for p in parts {
        if let Some(t) = p["text"].as_str() {
            out.push_str(t);
        }
    }
    let cleaned = out.trim().trim_matches('"').trim().to_string();
    if cleaned.is_empty() {
        Err("No speech detected".into())
    } else {
        Ok(cleaned)
    }
}

/// Injects text at the currently focused caret in ANY Windows application while preserving the
/// user's previous clipboard contents.
pub fn inject_text_into_active_app(hwnd: HWND, text: &str) -> Result<(), String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Nothing to insert".into());
    }
    let prev_clip = clipboard::read_text(hwnd);
    clipboard::write_text(hwnd, trimmed)?;
    send_ctrl_v();
    logger::event(&format!(
        "[dictation] injected {} char(s) into active app via Ctrl+V",
        trimmed.chars().count()
    ));

    if let Some(prev) = prev_clip {
        let hwnd_raw = hwnd.0 as usize;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(220));
            let _ = clipboard::write_text(HWND(hwnd_raw as _), &prev);
        });
    }
    Ok(())
}

pub fn send_ctrl_v() {
    let make_key = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        make_key(VK_CONTROL.0, false),
        make_key(VK_V.0, false),
        make_key(VK_V.0, true),
        make_key(VK_CONTROL.0, true),
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dictation_response_text_cleanly() {
        let raw = r#"{"candidates":[{"content":{"parts":[{"text":"  مرحبا، تم تسجيل الملاحظة.  "}]}}]}"#;
        let out = parse_dictation_json(raw).unwrap();
        assert_eq!(out, "مرحبا، تم تسجيل الملاحظة.");
    }
}
