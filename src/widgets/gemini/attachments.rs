use super::*;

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

