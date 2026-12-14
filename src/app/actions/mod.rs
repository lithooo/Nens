use super::*;

mod ai;
mod media_focus;
mod shelf_phone;

#[cfg(test)]
pub use ai::composite_snip_annotations_onto_bgra;
#[cfg(test)]
pub use media_focus::clamp_lyrics_offset_ms;

impl AppState {
    pub fn execute_action(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        action: UiAction,
    ) -> bool {
        logger::event(&format!("UiAction: {action:?}"));
        let mut wants_focus = false;
        if let Err(rem) = self.exec_media_focus(hwnd, action, &mut wants_focus) {
            if let Err(rem2) = self.exec_shelf_phone(hwnd, rem, &mut wants_focus) {
                self.exec_ai(hwnd, rem2, &mut wants_focus);
            }
        }
        if self.ai_editor.text != self.ai_prompt {
            self.ai_editor.set_text_and_caret(self.ai_prompt.clone(), false);
        }
        wants_focus || self.focused_field != FocusedField::None
    }
}
