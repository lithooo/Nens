//! Lightweight Markdown, LaTeX Math formatter, and Arabic RTL text-block parser for Gemini AI responses.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MdBlock {
    Heading {
        level: u8,
        text: String,
        rtl: bool,
    },
    Bullet {
        text: String,
        rtl: bool,
    },
    Code {
        lang: String,
        code: String,
        block_idx: usize,
    },
    MathBlock {
        expr: String,
    },
    Paragraph {
        text: String,
        rtl: bool,
    },
}

/// Returns true if string contains Arabic / RTL script characters.
pub fn contains_arabic_rtl(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c as u32,
            0x0600..=0x06FF
                | 0x0750..=0x077F
                | 0x08A0..=0x08FF
                | 0xFB50..=0xFDFF
                | 0xFE70..=0xFEFF
        )
    })
}

/// Converts LaTeX math syntax into crisp, readable Unicode mathematical notation.
pub fn format_latex_math(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for pat in ["\\left", "\\right", "\\displaystyle", "\\limits"] {
        s = s.replace(pat, "");
    }
    s = replace_latex_command_arg(&s, "\\frac", |num, den| {
        let n = format_latex_math(num);
        let d = format_latex_math(den);
        match (n.trim(), d.trim()) {
            ("1", "2") => "½".into(),
            ("1", "3") => "⅓".into(),
            ("2", "3") => "⅔".into(),
            ("1", "4") => "¼".into(),
            ("3", "4") => "¾".into(),
            ("1", "5") => "⅕".into(),
            ("1", "8") => "⅛".into(),
            (a, b) => {
                let wrap_a = if a.contains(['+', '-', ' ']) {
                    format!("({a})")
                } else {
                    a.to_string()
                };
                let wrap_b = if b.contains(['+', '-', ' ']) {
                    format!("({b})")
                } else {
                    b.to_string()
                };
                format!("{wrap_a}/{wrap_b}")
            }
        }
    });
    s = replace_single_arg_cmd(&s, "\\sqrt", |inner| {
        let f = format_latex_math(inner);
        if f.chars().count() == 1 {
            format!("√{f}")
        } else {
            format!("√({f})")
        }
    });
    s = replace_single_arg_cmd(&s, "\\mathbb", |inner| {
        match inner.trim() {
            "R" => "ℝ".into(),
            "N" => "ℕ".into(),
            "Z" => "ℤ".into(),
            "Q" => "ℚ".into(),
            "C" => "ℂ".into(),
            "F" => "𝔽".into(),
            "P" => "ℙ".into(),
            other => other.to_string(),
        }
    });
    for (cmd, comb) in [
        ("\\hat", "\u{0302}"),
        ("\\bar", "\u{0304}"),
        ("\\vec", "\u{20D7}"),
        ("\\tilde", "\u{0303}"),
        ("\\dot", "\u{0307}"),
    ] {
        s = replace_single_arg_cmd(&s, cmd, |inner| {
            let t = inner.trim();
            if t.chars().count() == 1 {
                format!("{t}{comb}")
            } else {
                t.to_string()
            }
        });
    }
    for cmd in ["\\text", "\\mathrm", "\\mathbf", "\\mathit", "\\mathcal", "\\operatorname"] {
        s = replace_single_arg_cmd(&s, cmd, |inner| inner.trim().to_string());
    }

    let replacements: [(&str, &str); 47] = [
        ("\\alpha", "α"),
        ("\\beta", "β"),
        ("\\gamma", "γ"),
        ("\\delta", "δ"),
        ("\\epsilon", "ε"),
        ("\\varepsilon", "ε"),
        ("\\zeta", "ζ"),
        ("\\eta", "η"),
        ("\\theta", "θ"),
        ("\\iota", "ι"),
        ("\\kappa", "κ"),
        ("\\lambda", "λ"),
        ("\\mu", "μ"),
        ("\\nu", "ν"),
        ("\\xi", "ξ"),
        ("\\pi", "π"),
        ("\\rho", "ρ"),
        ("\\sigma", "σ"),
        ("\\tau", "τ"),
        ("\\phi", "φ"),
        ("\\varphi", "φ"),
        ("\\chi", "χ"),
        ("\\psi", "ψ"),
        ("\\omega", "ω"),
        ("\\Gamma", "Γ"),
        ("\\Delta", "Δ"),
        ("\\Theta", "Θ"),
        ("\\Lambda", "Λ"),
        ("\\Sigma", "∑"),
        ("\\Phi", "Φ"),
        ("\\Omega", "Ω"),
        ("\\sum", "∑"),
        ("\\prod", "∏"),
        ("\\int", "∫"),
        ("\\partial", "∂"),
        ("\\nabla", "∇"),
        ("\\infty", "∞"),
        ("\\approx", "≈"),
        ("\\equiv", "≡"),
        ("\\neq", "≠"),
        ("\\ne", "≠"),
        ("\\leq", "≤"),
        ("\\le", "≤"),
        ("\\geq", "≥"),
        ("\\ge", "≥"),
        ("\\times", "×"),
        ("\\div", "÷"),
    ];
    for (k, v) in replacements {
        s = s.replace(k, v);
    }
    for (k, v) in [
        ("\\pm", "±"),
        ("\\mp", "∓"),
        ("\\cdot", "·"),
        ("\\Rightarrow", "⇒"),
        ("\\Leftarrow", "⇐"),
        ("\\Leftrightarrow", "⇔"),
        ("\\rightarrow", "→"),
        ("\\to", "→"),
        ("\\leftarrow", "←"),
        ("\\in", "∈"),
        ("\\notin", "∉"),
        ("\\forall", "∀"),
        ("\\exists", "∃"),
        ("\\subset", "⊂"),
        ("\\subseteq", "⊆"),
        ("\\cup", "∪"),
        ("\\cap", "∩"),
        ("\\emptyset", "∅"),
        ("\\degree", "°"),
        ("\\circ", "°"),
        ("\\quad", "  "),
        ("\\;", " "),
        ("\\,", " "),
    ] {
        s = s.replace(k, v);
    }

    s = convert_scripts(&s, true);
    s = convert_scripts(&s, false);
    s = s.replace('{', "").replace('}', "");
    // Normalize whitespace
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read_braced(chars: &[char], idx: usize) -> Option<(String, usize)> {
    let mut pos = idx;
    while pos < chars.len() && chars[pos].is_whitespace() {
        pos += 1;
    }
    if pos >= chars.len() {
        return None;
    }
    if chars[pos] != '{' {
        return Some((chars[pos].to_string(), pos + 1));
    }
    pos += 1;
    let mut depth = 1usize;
    let start = pos;
    while pos < chars.len() && depth > 0 {
        if chars[pos] == '{' {
            depth += 1;
        } else if chars[pos] == '}' {
            depth -= 1;
            if depth == 0 {
                let inner: String = chars[start..pos].iter().collect();
                return Some((inner, pos + 1));
            }
        }
        pos += 1;
    }
    None
}

fn replace_latex_command_arg<F>(input: &str, cmd: &str, mut f: F) -> String
where
    F: FnMut(&str, &str) -> String,
{
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let cmd_chars: Vec<char> = cmd.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&cmd_chars) {
            let after_cmd = i + cmd_chars.len();
            if let Some((arg1, next1)) = read_braced(&chars, after_cmd) {
                if let Some((arg2, next2)) = read_braced(&chars, next1) {
                    out.push_str(&f(&arg1, &arg2));
                    i = next2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn replace_single_arg_cmd<F>(input: &str, cmd: &str, mut f: F) -> String
where
    F: FnMut(&str) -> String,
{
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let cmd_chars: Vec<char> = cmd.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&cmd_chars) {
            let after_cmd = i + cmd_chars.len();
            if let Some((arg1, next1)) = read_braced(&chars, after_cmd) {
                out.push_str(&f(&arg1));
                i = next1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn to_super_char(c: char) -> Option<char> {
    Some(match c {
        '0' => '⁰', '1' => '¹', '2' => '²', '3' => '³', '4' => '⁴',
        '5' => '⁵', '6' => '⁶', '7' => '⁷', '8' => '⁸', '9' => '⁹',
        '+' => '⁺', '-' => '⁻', '=' => '⁼', '(' => '⁽', ')' => '⁾',
        'n' => 'ⁿ', 'i' => 'ⁱ', 'x' => 'ˣ', 'y' => 'ʸ',
        _ => return None,
    })
}

fn to_sub_char(c: char) -> Option<char> {
    Some(match c {
        '0' => '₀', '1' => '₁', '2' => '₂', '3' => '₃', '4' => '₄',
        '5' => '₅', '6' => '₆', '7' => '₇', '8' => '₈', '9' => '₉',
        '+' => '₊', '-' => '₋', '=' => '₌', '(' => '₍', ')' => '₎',
        'a' => 'ₐ', 'e' => 'ₑ', 'o' => 'ₒ', 'x' => 'ₓ', 'h' => 'ₕ',
        'k' => 'ₖ', 'l' => 'ₗ', 'm' => 'ₘ', 'n' => 'ₙ', 'p' => 'ₚ',
        's' => 'ₛ', 't' => 'ₜ', 'i' => 'ᵢ', 'j' => 'ⱼ',
        _ => return None,
    })
}

fn convert_scripts(input: &str, super_mode: bool) -> String {
    let trigger = if super_mode { '^' } else { '_' };
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == trigger && i + 1 < chars.len() {
            if let Some((arg, next)) = read_braced(&chars, i + 1) {
                let clean_arg = arg.trim();
                let mapped: Option<String> = clean_arg
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .map(|c| if super_mode { to_super_char(c) } else { to_sub_char(c) })
                    .collect();
                if let Some(m) = mapped {
                    out.push_str(&m);
                } else if super_mode {
                    out.push_str(&format!("^({clean_arg})"));
                } else {
                    out.push_str(&format!("_{clean_arg}"));
                }
                i = next;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Replaces inline `$...$` and `\(...\)` expressions inside prose with legible math notation.
pub fn format_inline_math_spans(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // Inline \( ... \)
        if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1] == '(' {
            if let Some(rel) = (i + 2..chars.len().saturating_sub(1))
                .find(|&k| chars[k] == '\\' && chars[k + 1] == ')')
            {
                let expr: String = chars[i + 2..rel].iter().collect();
                out.push_str(&format_latex_math(&expr));
                i = rel + 2;
                continue;
            }
        }
        // Inline $ ... $ (ignore $$ which is block math and currency like $10 alone)
        if chars[i] == '$' && (i == 0 || chars[i - 1] != '\\') && chars.get(i + 1) != Some(&'$') {
            if let Some(rel) = chars[i + 1..]
                .iter()
                .position(|&c| c == '$')
                .map(|r| i + 1 + r)
            {
                if rel > i + 1 {
                    let expr: String = chars[i + 1..rel].iter().collect();
                    let is_currency = expr.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',');
                    if !is_currency {
                        out.push_str(&format_latex_math(&expr));
                        i = rel + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    if out.contains("\\frac") || out.contains("\\sqrt") || out.contains("\\alpha") || out.contains("\\times") {
        format_latex_math(&out)
    } else {
        out
    }
}

/// Pre-strips HTML/XML tags, `<script>`/`<style>` blocks, URLs, Markdown links, tables, and
/// JSON/code syntax noise before converting remaining prose to speech.
fn sanitize_raw_tts_text(input: &str) -> String {
    let mut s = input.replace("\r\n", "\n").replace('\r', "\n");

    // 1. Drop <script>...</script> and <style>...</style> blocks case-insensitively.
    for tag in ["script", "style"] {
        let open_pat = format!("<{tag}");
        let close_pat = format!("</{tag}>");
        loop {
            let low = s.to_ascii_lowercase();
            let Some(start) = low.find(&open_pat) else {
                break;
            };
            if let Some(end_rel) = low[start..].find(&close_pat) {
                s.replace_range(start..start + end_rel + close_pat.len(), " ");
            } else {
                s.truncate(start);
                break;
            }
        }
    }

    // 2. Replace Markdown images ![alt](url) and links [label](url) with readable text only.
    let mut link_clean = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let is_img = chars[i] == '!' && i + 1 < chars.len() && chars[i + 1] == '[';
        if chars[i] == '[' || is_img {
            let label_start = if is_img { i + 2 } else { i + 1 };
            if let Some(close_rel) = chars[label_start..].iter().position(|&c| c == ']') {
                let url_open = label_start + close_rel + 1;
                if url_open < chars.len() && chars[url_open] == '(' {
                    if let Some(url_close_rel) = chars[url_open + 1..].iter().position(|&c| c == ')') {
                        let label: String = chars[label_start..label_start + close_rel].iter().collect();
                        link_clean.push_str(label.trim());
                        i = url_open + 1 + url_close_rel + 1;
                        continue;
                    }
                }
            }
        }
        link_clean.push(chars[i]);
        i += 1;
    }

    // 3. Strip residual HTML/XML tags (<tag ...>, </tag>) and convert common entities.
    let mut no_tags = String::with_capacity(link_clean.len());
    let mut in_tag = false;
    for ch in link_clean.chars() {
        if ch == '<' {
            in_tag = true;
            no_tags.push(' ');
        } else if ch == '>' && in_tag {
            in_tag = false;
        } else if !in_tag {
            no_tags.push(ch);
        }
    }
    let decoded = no_tags
        .replace("&amp;", " and ")
        .replace("&nbsp;", " ")
        .replace("&quot;", " ")
        .replace("&#39;", "'")
        .replace("&lt;", " ")
        .replace("&gt;", " ");

    // 4. Remove JSON-like key/value blocks (`{ ... ": ... }`) and bare URLs line-by-line.
    let mut out_lines = Vec::new();
    for raw_line in decoded.lines() {
        let trimmed = raw_line.trim();
        // Drop Markdown table separator rows like `| --- | :--- |`
        if trimmed.starts_with('|')
            && trimmed
                .chars()
                .all(|c| matches!(c, '|' | '-' | ':' | ' '))
        {
            continue;
        }
        // Drop whole-line raw JSON objects / arrays
        if (trimmed.starts_with('{') && trimmed.ends_with('}') && trimmed.contains("\":"))
            || (trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.contains("\":"))
        {
            continue;
        }

        let mut cleaned_words = Vec::new();
        for mut w in raw_line.split_whitespace() {
            // Strip leading conversational meta prefixes that shouldn't be spoken.
            for prefix in ["[SYSTEM]", "[INFO]", "Assistant:", "System:", "Thought:"] {
                if let Some(rest) = w.strip_prefix(prefix) {
                    w = rest;
                }
            }
            let low_w = w.to_ascii_lowercase();
            if low_w.starts_with("http://")
                || low_w.starts_with("https://")
                || low_w.starts_with("www.")
            {
                continue;
            }
            let stripped_pipe = w.trim_matches('|').trim_start_matches('>');
            if !stripped_pipe.is_empty() {
                cleaned_words.push(stripped_pipe);
            }
        }
        if !cleaned_words.is_empty() {
            out_lines.push(cleaned_words.join(" "));
        }
    }
    out_lines.join("\n")
}

/// Cleans Markdown + LaTeX + HTML/code/URLs into natural spoken prose for Arabic/English TTS.
pub fn strip_for_tts(input: &str) -> String {
    let pre_clean = sanitize_raw_tts_text(input);
    let blocks = parse_markdown_blocks(&pre_clean);
    let mut parts = Vec::new();
    for b in blocks {
        match b {
            MdBlock::Heading { text, .. } | MdBlock::Bullet { text, .. } | MdBlock::Paragraph { text, .. } => {
                let math_clean = format_inline_math_spans(&text);
                let (plain, _) = parse_inline_styles(&math_clean);
                let clean = plain
                    .replace("√", " square root of ")
                    .replace('×', " times ")
                    .replace('÷', " divided by ")
                    .replace('≈', " approximately ")
                    .replace('≠', " not equal to ")
                    .replace('≤', " less than or equal to ")
                    .replace('≥', " greater than or equal to ")
                    .replace(['*', '_', '`', '~', '#'], " ");
                let collapsed: String = clean.split_whitespace().collect::<Vec<_>>().join(" ");
                if !collapsed.is_empty() {
                    parts.push(collapsed);
                }
            }
            MdBlock::MathBlock { expr } => {
                let collapsed: String = expr.split_whitespace().collect::<Vec<_>>().join(" ");
                if !collapsed.is_empty() {
                    parts.push(collapsed);
                }
            }
            // Never read raw code fences, scripts, or terminal dumps aloud.
            MdBlock::Code { .. } => {}
        }
    }
    parts.join(". ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parses clean Markdown + Display Math blocks (`$$...$$`, `\[...\]`), `#` headings, bullets,
/// fenced code blocks, and flowing paragraphs.
pub fn parse_markdown_blocks(input: &str) -> Vec<MdBlock> {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut in_math = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();
    let mut math_buf = String::new();
    let mut para_buf = String::new();
    let mut code_idx = 0usize;

    let flush_para = |para_buf: &mut String, blocks: &mut Vec<MdBlock>| {
        let trimmed = para_buf.trim();
        if !trimmed.is_empty() {
            let text = format_inline_math_spans(trimmed);
            let rtl = contains_arabic_rtl(&text);
            blocks.push(MdBlock::Paragraph { text, rtl });
        }
        para_buf.clear();
    };

    for raw_line in normalized.lines() {
        let trimmed = raw_line.trim();
        if let Some(fence_rest) = trimmed.strip_prefix("```") {
            if in_code {
                blocks.push(MdBlock::Code {
                    lang: if code_lang.is_empty() {
                        "code".to_string()
                    } else {
                        code_lang.clone()
                    },
                    code: code_buf.trim_end_matches('\n').to_string(),
                    block_idx: code_idx,
                });
                code_idx += 1;
                code_lang.clear();
                code_buf.clear();
                in_code = false;
            } else {
                flush_para(&mut para_buf, &mut blocks);
                code_lang = fence_rest.trim().to_string();
                code_buf.clear();
                in_code = true;
            }
            continue;
        }

        if in_code {
            if !code_buf.is_empty() {
                code_buf.push('\n');
            }
            code_buf.push_str(raw_line);
            continue;
        }

        // Multi-line or single-line Display Math ($$...$$ or \[...\])
        if in_math {
            if let Some(end_part) = trimmed.strip_suffix("$$").or_else(|| trimmed.strip_suffix("\\]")) {
                if !end_part.trim().is_empty() {
                    math_buf.push(' ');
                    math_buf.push_str(end_part.trim());
                }
                let expr = format_latex_math(&math_buf);
                if !expr.is_empty() {
                    blocks.push(MdBlock::MathBlock { expr });
                }
                math_buf.clear();
                in_math = false;
            } else {
                math_buf.push(' ');
                math_buf.push_str(trimmed);
            }
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("$$") {
            flush_para(&mut para_buf, &mut blocks);
            if let Some(inner) = rest.strip_suffix("$$") {
                let expr = format_latex_math(inner);
                if !expr.is_empty() {
                    blocks.push(MdBlock::MathBlock { expr });
                }
            } else {
                math_buf = rest.trim().to_string();
                in_math = true;
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("\\[") {
            flush_para(&mut para_buf, &mut blocks);
            if let Some(inner) = rest.strip_suffix("\\]") {
                let expr = format_latex_math(inner);
                if !expr.is_empty() {
                    blocks.push(MdBlock::MathBlock { expr });
                }
            } else {
                math_buf = rest.trim().to_string();
                in_math = true;
            }
            continue;
        }

        if trimmed.is_empty() {
            flush_para(&mut para_buf, &mut blocks);
            continue;
        }

        // Heading (# .. ###)
        let hash_count = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=4).contains(&hash_count) && trimmed.as_bytes().get(hash_count) == Some(&b' ') {
            flush_para(&mut para_buf, &mut blocks);
            let htext = format_inline_math_spans(trimmed[hash_count + 1..].trim());
            if !htext.is_empty() {
                let rtl = contains_arabic_rtl(&htext);
                blocks.push(MdBlock::Heading {
                    level: hash_count as u8,
                    text: htext,
                    rtl,
                });
            }
            continue;
        }

        // Bullet (- or * followed by space)
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            flush_para(&mut para_buf, &mut blocks);
            let btext = format_inline_math_spans(rest.trim());
            if !btext.is_empty() {
                let rtl = contains_arabic_rtl(&btext);
                blocks.push(MdBlock::Bullet { text: btext, rtl });
            }
            continue;
        }

        // Numbered list item ("1. ", "2. ", ...)
        if let Some(dot_pos) = trimmed.find(". ") {
            if dot_pos > 0 && dot_pos <= 3 && trimmed[..dot_pos].chars().all(|c| c.is_ascii_digit()) {
                flush_para(&mut para_buf, &mut blocks);
                let num = &trimmed[..dot_pos];
                let rest = format_inline_math_spans(trimmed[dot_pos + 2..].trim());
                let btext = format!("{num}. {rest}");
                let rtl = contains_arabic_rtl(&btext);
                blocks.push(MdBlock::Bullet { text: btext, rtl });
                continue;
            }
        }

        if !para_buf.is_empty() {
            para_buf.push(' ');
        }
        para_buf.push_str(trimmed);
    }

    if in_code && !code_buf.trim().is_empty() {
        blocks.push(MdBlock::Code {
            lang: if code_lang.is_empty() {
                "code".to_string()
            } else {
                code_lang
            },
            code: code_buf.trim_end_matches('\n').to_string(),
            block_idx: code_idx,
        });
    } else if in_math && !math_buf.trim().is_empty() {
        blocks.push(MdBlock::MathBlock {
            expr: format_latex_math(&math_buf),
        });
    } else {
        flush_para(&mut para_buf, &mut blocks);
    }

    blocks
}

/// Strips inline `**bold**` markers and returns `(plain_text, utf16_bold_ranges)` where each tuple
/// is `(start_utf16, length_utf16)` for `IDWriteTextLayout::SetFontWeight`. Also strips backticks cleanly.
pub fn parse_inline_styles(input: &str) -> (String, Vec<(u32, u32)>) {
    let mut out = String::with_capacity(input.len());
    let mut bold_ranges = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    let mut utf16_pos = 0u32;

    while i < chars.len() {
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            // Find closing **
            if let Some(close_rel) = chars[i + 2..]
                .windows(2)
                .position(|w| w[0] == '*' && w[1] == '*')
            {
                let inner_start_utf16 = utf16_pos;
                let mut inner_len_utf16 = 0u32;
                for &ch in &chars[i + 2..i + 2 + close_rel] {
                    if ch == '`' {
                        continue;
                    }
                    out.push(ch);
                    let ulen = ch.len_utf16() as u32;
                    utf16_pos += ulen;
                    inner_len_utf16 += ulen;
                }
                if inner_len_utf16 > 0 {
                    bold_ranges.push((inner_start_utf16, inner_len_utf16));
                }
                i = i + 2 + close_rel + 2;
                continue;
            }
        }
        if chars[i] == '`' {
            // Inline code: keep content cleanly, slightly emphasized
            if let Some(close_rel) = chars[i + 1..].iter().position(|&c| c == '`') {
                if close_rel > 0 {
                    let s_pos = utf16_pos;
                    let mut s_len = 0u32;
                    for &ch in &chars[i + 1..i + 1 + close_rel] {
                        out.push(ch);
                        let ulen = ch.len_utf16() as u32;
                        utf16_pos += ulen;
                        s_len += ulen;
                    }
                    if s_len > 0 {
                        bold_ranges.push((s_pos, s_len));
                    }
                    i = i + 1 + close_rel + 1;
                    continue;
                }
            }
        }
        let ch = chars[i];
        out.push(ch);
        utf16_pos += ch.len_utf16() as u32;
        i += 1;
    }

    (out, bold_ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_lists_code_and_arabic_rtl() {
        let md = "# Summary\n- First **important** point\n```rust\nlet x = 42;\n```\nمرحبا بك في **مصر**";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(blocks.len(), 4);
        assert!(matches!(blocks[0], MdBlock::Heading { level: 1, rtl: false, .. }));
        assert!(matches!(blocks[1], MdBlock::Bullet { rtl: false, .. }));
        match &blocks[2] {
            MdBlock::Code { lang, code, block_idx } => {
                assert_eq!(lang, "rust");
                assert_eq!(code, "let x = 42;");
                assert_eq!(*block_idx, 0);
            }
            _ => panic!("expected code block"),
        }
        match &blocks[3] {
            MdBlock::Paragraph { rtl, .. } => assert!(*rtl),
            _ => panic!("expected arabic paragraph"),
        }
    }

    #[test]
    fn computes_utf16_bold_spans_accurately() {
        let (plain, spans) = parse_inline_styles("Hello **Cairo** and `code`");
        assert_eq!(plain, "Hello Cairo and code");
        assert_eq!(spans, vec![(6, 5), (16, 4)]);
    }

    #[test]
    fn formats_latex_inline_and_display_math_cleanly() {
        let blocks = parse_markdown_blocks(
            "Area is $A = \\pi r^2 + \\frac{1}{2} x_0$ and:\n$$E = \\sqrt{m^2 c^4 + p^2 c^2}$$"
        );
        assert_eq!(blocks.len(), 2);
        match &blocks[0] {
            MdBlock::Paragraph { text, .. } => {
                assert!(text.contains("A = π r² + ½ x₀"), "got: {text}");
            }
            _ => panic!("expected paragraph"),
        }
        match &blocks[1] {
            MdBlock::MathBlock { expr } => {
                assert!(expr.contains("E = √(m² c⁴ + p² c²)"), "got: {expr}");
            }
            _ => panic!("expected math block"),
        }
    }

    #[test]
    fn strip_for_tts_omits_code_html_urls_json_and_preserves_prose() {
        let raw = "\
# Overview
Check [the documentation](https://example.com/docs/v2) or visit https://openai.com for details.
<script>console.log('secret script');</script>
<div class=\"card\"><b>Fast</b> &amp; clean</div>
{\"model\": \"gemini-2.5-flash\", \"temperature\": 0.4}
```rust
fn do_not_read_me() { println!(\"no\"); }
```
| Name | Value |
| --- | --- |
| Speed | Smooth |
مرحبا بك **اليوم**.";

        let spoken = strip_for_tts(raw);
        assert!(!spoken.contains("do_not_read_me"), "code leaked: {spoken}");
        assert!(!spoken.contains("secret script"), "script tag leaked: {spoken}");
        assert!(!spoken.contains("https://"), "url leaked: {spoken}");
        assert!(!spoken.contains("<div"), "html tag leaked: {spoken}");
        assert!(!spoken.contains("temperature"), "json leaked: {spoken}");
        assert!(!spoken.contains("---"), "table divider leaked: {spoken}");
        assert!(spoken.contains("Overview"), "heading missing: {spoken}");
        assert!(spoken.contains("the documentation"), "link label missing: {spoken}");
        assert!(spoken.contains("Fast and clean"), "decoded inline text missing: {spoken}");
        assert!(spoken.contains("مرحبا بك اليوم"), "arabic prose missing: {spoken}");
    }
}
