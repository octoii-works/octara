//! Bridges the focused Octara editor to UIKit responders.

use super::IosWindow;
use crate::os::{ActiveEditorView, PlatformKey, WindowHostEvent, WindowTextInput};
use octara_core::model::interaction::input::{Key, Modifiers};

impl WindowTextInput for IosWindow {
    fn sync_text_input(&mut self, editor: Option<&ActiveEditorView<'_>>) {
        self.refresh_activity();
        let editor = if self.bars.search_is_editing() { None } else { editor };
        self.editor.sync(editor);
    }

    fn focused(&mut self, focused: bool) {
        let active = focused && !self.suspended && self.native_focus();
        self.editor.set_active(active);
        if let Some(back) = &mut self.back {
            back.set_active(active && !self.modals.busy());
        }
    }

    fn is_composing(&self) -> bool {
        self.editor.is_composing()
    }

    fn on_unhandled_key(&mut self, key: &PlatformKey) -> bool {
        if self.bars.search_is_editing() {
            self.forward_key_to_uikit();
            return true;
        }
        if !self.editor.is_focused() {
            return false;
        }
        let native = self.editor.is_composing()
            || key.event.is_some_and(|event| {
                !event.modifiers.intersects(Modifiers::META | Modifiers::CTRL)
                    && (matches!(event.key, Key::Char(_) | Key::Space)
                        || event.key == Key::Backspace && !event.modifiers.contains(Modifiers::ALT))
            });
        if native {
            self.forward_key_to_uikit();
        }
        native
    }

    fn drain_text_input(&mut self, out: &mut Vec<WindowHostEvent>) {
        self.editor.drain(out);
    }

    fn inspect_text_input(&self) -> serde_json::Value {
        self.editor.inspect()
    }
}
