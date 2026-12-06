//! Native-grade multiline Unicode text editor model supporting UTF-8 Arabic + English,
//! selection ranges, word boundaries, clipboard cut/copy/paste, undo/redo, and vertical scroll.

#[derive(Debug, Clone)]
pub struct MultilineEditor {
    pub text: String,
    /// Byte offset into `text` (always a valid UTF-8 char boundary).
    pub caret: usize,
    /// Selection anchor byte offset when a selection is active.
    pub anchor: Option<usize>,
    pub scroll_y: f32,
    pub max_scroll_y: f32,
    pub dragging: bool,
    pub last_rect: (f32, f32, f32, f32),
    pub last_rtl: bool,
    pub max_bytes: usize,
    undo_stack: Vec<(String, usize)>,
    redo_stack: Vec<(String, usize)>,
}

impl Default for MultilineEditor {
    fn default() -> Self {
        Self {
            text: String::new(),
            caret: 0,
            anchor: None,
            scroll_y: 0.0,
            max_scroll_y: 0.0,
            dragging: false,
            last_rect: (0.0, 0.0, 0.0, 0.0),
            last_rtl: false,
            max_bytes: 4000,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }
}

impl MultilineEditor {
    pub fn set_text_and_caret(&mut self, s: impl Into<String>, push_undo: bool) {
        if push_undo {
            self.push_undo_snapshot();
        }
        let raw = s.into().replace("\r\n", "\n").replace('\r', "\n");
        self.text = truncate_utf8_bytes(&raw, self.max_bytes);
        self.caret = self.text.len();
        self.anchor = None;
        self.scroll_y = 0.0;
    }

    pub fn clear(&mut self) {
        if !self.text.is_empty() {
            self.push_undo_snapshot();
        }
        self.text.clear();
        self.caret = 0;
        self.anchor = None;
        self.scroll_y = 0.0;
        self.max_scroll_y = 0.0;
    }

    pub fn clamp_indices(&mut self) {
        self.caret = clamp_char_boundary(&self.text, self.caret);
        if let Some(a) = self.anchor {
            let ca = clamp_char_boundary(&self.text, a);
            if ca == self.caret {
                self.anchor = None;
            } else {
                self.anchor = Some(ca);
            }
        }
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let a = clamp_char_boundary(&self.text, self.anchor?);
        let b = clamp_char_boundary(&self.text, self.caret);
        if a == b {
            None
        } else if a < b {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    pub fn selected_text(&self) -> Option<&str> {
        let (s, e) = self.selection_range()?;
        self.text.get(s..e)
    }

    pub fn select_all(&mut self) {
        if self.text.is_empty() {
            self.anchor = None;
            self.caret = 0;
        } else {
            self.anchor = Some(0);
            self.caret = self.text.len();
        }
    }

    fn push_undo_snapshot(&mut self) {
        let snap = (self.text.clone(), self.caret);
        if self.undo_stack.last().is_some_and(|last| last.0 == snap.0) {
            return;
        }
        self.undo_stack.push(snap);
        if self.undo_stack.len() > 80 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn delete_selection_internal(&mut self) -> bool {
        if let Some((s, e)) = self.selection_range() {
            self.text.replace_range(s..e, "");
            self.caret = s;
            self.anchor = None;
            return true;
        }
        self.anchor = None;
        false
    }

    pub fn insert_str(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        self.clamp_indices();
        self.push_undo_snapshot();
        self.delete_selection_internal();
        let norm = s.replace("\r\n", "\n").replace('\r', "\n");
        let avail = self.max_bytes.saturating_sub(self.text.len());
        let clipped = truncate_utf8_bytes(&norm, avail);
        if clipped.is_empty() {
            return;
        }
        self.text.insert_str(self.caret, &clipped);
        self.caret += clipped.len();
        self.anchor = None;
    }

    pub fn insert_newline(&mut self) {
        self.insert_str("\n");
    }

    pub fn backspace(&mut self) {
        self.clamp_indices();
        if self.selection_range().is_some() {
            self.push_undo_snapshot();
            self.delete_selection_internal();
            return;
        }
        if self.caret == 0 {
            return;
        }
        self.push_undo_snapshot();
        let prev = prev_char_boundary(&self.text, self.caret);
        self.text.replace_range(prev..self.caret, "");
        self.caret = prev;
    }

    pub fn delete_forward(&mut self) {
        self.clamp_indices();
        if self.selection_range().is_some() {
            self.push_undo_snapshot();
            self.delete_selection_internal();
            return;
        }
        if self.caret >= self.text.len() {
            return;
        }
        self.push_undo_snapshot();
        let next = next_char_boundary(&self.text, self.caret);
        self.text.replace_range(self.caret..next, "");
    }

    pub fn delete_word_backward(&mut self) {
        self.clamp_indices();
        if self.selection_range().is_some() {
            self.push_undo_snapshot();
            self.delete_selection_internal();
            return;
        }
        if self.caret == 0 {
            return;
        }
        self.push_undo_snapshot();
        let prev = prev_word_boundary(&self.text, self.caret);
        self.text.replace_range(prev..self.caret, "");
        self.caret = prev;
    }

    pub fn delete_word_forward(&mut self) {
        self.clamp_indices();
        if self.selection_range().is_some() {
            self.push_undo_snapshot();
            self.delete_selection_internal();
            return;
        }
        if self.caret >= self.text.len() {
            return;
        }
        self.push_undo_snapshot();
        let next = next_word_boundary(&self.text, self.caret);
        self.text.replace_range(self.caret..next, "");
    }

    pub fn cut_selection(&mut self) -> Option<String> {
        self.clamp_indices();
        let selected = self.selected_text()?.to_string();
        self.push_undo_snapshot();
        self.delete_selection_internal();
        Some(selected)
    }

    pub fn undo(&mut self) -> bool {
        if let Some((prev_txt, prev_caret)) = self.undo_stack.pop() {
            self.redo_stack.push((self.text.clone(), self.caret));
            self.text = prev_txt;
            self.caret = clamp_char_boundary(&self.text, prev_caret);
            self.anchor = None;
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some((next_txt, next_caret)) = self.redo_stack.pop() {
            self.undo_stack.push((self.text.clone(), self.caret));
            self.text = next_txt;
            self.caret = clamp_char_boundary(&self.text, next_caret);
            self.anchor = None;
            true
        } else {
            false
        }
    }

    fn apply_caret_move(&mut self, next_caret: usize, extend_sel: bool) {
        let next = clamp_char_boundary(&self.text, next_caret);
        if extend_sel {
            if self.anchor.is_none() {
                self.anchor = Some(self.caret);
            }
            self.caret = next;
            if self.anchor == Some(self.caret) {
                self.anchor = None;
            }
        } else {
            self.caret = next;
            self.anchor = None;
        }
    }

    pub fn move_left(&mut self, extend_sel: bool) {
        self.clamp_indices();
        if !extend_sel {
            if let Some((s, _)) = self.selection_range() {
                self.caret = s;
                self.anchor = None;
                return;
            }
        }
        let prev = prev_char_boundary(&self.text, self.caret);
        self.apply_caret_move(prev, extend_sel);
    }

    pub fn move_right(&mut self, extend_sel: bool) {
        self.clamp_indices();
        if !extend_sel {
            if let Some((_, e)) = self.selection_range() {
                self.caret = e;
                self.anchor = None;
                return;
            }
        }
        let next = next_char_boundary(&self.text, self.caret);
        self.apply_caret_move(next, extend_sel);
    }

    pub fn move_word_left(&mut self, extend_sel: bool) {
        self.clamp_indices();
        let prev = prev_word_boundary(&self.text, self.caret);
        self.apply_caret_move(prev, extend_sel);
    }

    pub fn move_word_right(&mut self, extend_sel: bool) {
        self.clamp_indices();
        let next = next_word_boundary(&self.text, self.caret);
        self.apply_caret_move(next, extend_sel);
    }

    pub fn move_home(&mut self, extend_sel: bool, full_doc: bool) {
        self.clamp_indices();
        let pos = if full_doc {
            0
        } else {
            self.text[..self.caret]
                .rfind('\n')
                .map(|idx| idx + 1)
                .unwrap_or(0)
        };
        self.apply_caret_move(pos, extend_sel);
    }

    pub fn move_end(&mut self, extend_sel: bool, full_doc: bool) {
        self.clamp_indices();
        let pos = if full_doc {
            self.text.len()
        } else {
            self.text[self.caret..]
                .find('\n')
                .map(|rel| self.caret + rel)
                .unwrap_or(self.text.len())
        };
        self.apply_caret_move(pos, extend_sel);
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll_y = (self.scroll_y + delta).clamp(0.0, self.max_scroll_y.max(0.0));
    }

    pub fn set_caret_from_click(&mut self, byte_pos: usize, extend_sel: bool) {
        self.apply_caret_move(byte_pos, extend_sel);
    }

    pub fn byte_to_utf16(&self, byte_pos: usize) -> u32 {
        let clamped = clamp_char_boundary(&self.text, byte_pos);
        self.text[..clamped].encode_utf16().count() as u32
    }

    pub fn caret_utf16(&self) -> u32 {
        self.byte_to_utf16(self.caret)
    }

    pub fn selection_utf16_range(&self) -> Option<(u32, u32)> {
        let (s, e) = self.selection_range()?;
        let su = self.byte_to_utf16(s);
        let eu = self.byte_to_utf16(e);
        if eu > su {
            Some((su, eu - su))
        } else {
            None
        }
    }
}

pub fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let i = clamp_char_boundary(s, idx);
    if i == 0 {
        return 0;
    }
    let mut p = i - 1;
    while p > 0 && !s.is_char_boundary(p) {
        p -= 1;
    }
    p
}

pub fn next_char_boundary(s: &str, idx: usize) -> usize {
    let i = clamp_char_boundary(s, idx);
    if i >= s.len() {
        return s.len();
    }
    let ch = s[i..].chars().next().unwrap();
    i + ch.len_utf8()
}

pub fn prev_word_boundary(s: &str, idx: usize) -> usize {
    let mut pos = clamp_char_boundary(s, idx);
    while pos > 0 {
        let p = prev_char_boundary(s, pos);
        let ch = s[p..pos].chars().next().unwrap();
        if !ch.is_whitespace() {
            break;
        }
        pos = p;
    }
    while pos > 0 {
        let p = prev_char_boundary(s, pos);
        let ch = s[p..pos].chars().next().unwrap();
        if ch.is_whitespace() {
            break;
        }
        pos = p;
    }
    pos
}

pub fn next_word_boundary(s: &str, idx: usize) -> usize {
    let mut pos = clamp_char_boundary(s, idx);
    while pos < s.len() {
        let ch = s[pos..].chars().next().unwrap();
        if ch.is_whitespace() {
            break;
        }
        pos += ch.len_utf8();
    }
    while pos < s.len() {
        let ch = s[pos..].chars().next().unwrap();
        if !ch.is_whitespace() {
            break;
        }
        pos += ch.len_utf8();
    }
    pos
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_handles_arabic_english_selection_cut_undo_redo_and_words() {
        let mut ed = MultilineEditor::default();
        ed.insert_str("مرحبا Hello World");
        assert_eq!(ed.text, "مرحبا Hello World");

        // Ctrl+Backspace deletes "World"
        ed.delete_word_backward();
        assert_eq!(ed.text, "مرحبا Hello ");

        // Undo restores "World"
        assert!(ed.undo());
        assert_eq!(ed.text, "مرحبا Hello World");

        // Redo deletes "World" again
        assert!(ed.redo());
        assert_eq!(ed.text, "مرحبا Hello ");

        // Select word left and cut
        ed.move_word_left(true);
        let cut = ed.cut_selection().unwrap();
        assert_eq!(cut, "Hello ");
        assert_eq!(ed.text, "مرحبا ");

        // Select All & overwrite
        ed.select_all();
        assert_eq!(ed.selected_text(), Some("مرحبا "));
        ed.insert_newline();
        assert_eq!(ed.text, "\n");
    }
}
