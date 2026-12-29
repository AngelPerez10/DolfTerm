//! The keys, the text, the clipboard and the IME of the field that has the focus.
//!
//! A key that goes down in a field is the field's until it is released: neither its repeats nor
//! its release reach the shell, even if it gave the focus back (Esc). A key that went down in the
//! shell is released there.

use dolf_ui::{Command, Composition, FieldKey, shortcut};
use dolf_window::{Control, KeyInput, Window};
use tracing::debug;

use super::{FieldId, Focus};
use crate::app::search::{BarKey, bar_key};
use crate::app::tabs::Tab;
use crate::app::views::NewSessionState;
use crate::app::{Terminal, merge};
use crate::host::ClipboardRead;

const VK_ESCAPE: u16 = 0x1B;
/// Gives the keys to the sidebar's search where text goes nowhere else.
const SEARCH_CHAR: char = '/';

/// Whether `key` is `Esc` alone, pressed and not held.
fn is_escape(key: &KeyInput) -> bool {
    let m = key.mods;
    key.vk == VK_ESCAPE && !key.repeat && !(m.ctrl || m.alt || m.alt_gr || m.shift)
}

impl Terminal {
    /// A key-down while a field has the focus; `None` without one. The field takes its keys
    /// first, then its owner (Enter, Esc), then the shortcuts of the window; any other key does
    /// nothing. None of them reaches a session.
    pub(in crate::app) fn on_field_key(
        &mut self,
        window: &Window,
        key: &KeyInput,
    ) -> Option<Control> {
        let id = self.focused_field()?;
        if key.repeat && !self.held_keys.is_elsewhere(key.vk) {
            // Held since before the field had the focus: the shell saw it go down, and still
            // gets its release.
            self.text_gate.spend();
            return Some(self.pending_frame());
        }
        self.held_keys.elsewhere_down(key.vk);
        let control = self.field_key(window, id, key);
        Some(merge(control, self.pending_frame()))
    }

    fn field_key(&mut self, window: &Window, id: FieldId, key: &KeyInput) -> Control {
        let Some((field, laid)) = self.field_mut(id) else {
            return Control::Idle;
        };
        match field.on_key(key, laid) {
            FieldKey::Moved => return self.redraw(),
            FieldKey::Edited => return self.field_edited(id),
            FieldKey::Copy => return self.copy_field(window, id, false),
            FieldKey::Cut => return self.copy_field(window, id, true),
            FieldKey::Paste => return self.paste_field(window, id),
            FieldKey::Ignored => {}
        }
        match id {
            FieldId::Prompt => return self.on_view_key(window, key),
            FieldId::Search => match bar_key(key) {
                Some(BarKey::Step(step)) => return self.step_search(step),
                Some(BarKey::Close) => return self.close_search(window),
                None => {}
            },
            FieldId::Sidebar if is_escape(key) => return self.leave_filter(),
            FieldId::Sidebar => {}
        }
        let panes = self.tabs.active().map_or(1, |tab| tab.panes().len());
        match shortcut(key, false, panes) {
            // The field's own, handled above: never the terminal's.
            None | Some(Command::Copy | Command::Paste) => Control::Idle,
            Some(command) => {
                self.text_gate.spend();
                self.run_command(window, command)
            }
        }
    }

    /// Esc in the sidebar's search: empties it, or gives the keys back if it is empty.
    fn leave_filter(&mut self) -> Control {
        if !self.fields.sidebar.clear() {
            self.set_focus(Focus::Content);
        }
        self.redraw()
    }

    /// The text of the field `id` changed.
    fn field_edited(&mut self, id: FieldId) -> Control {
        match id {
            FieldId::Search => self.search_edited(),
            FieldId::Prompt => {
                let view = self.tabs.active_mut().and_then(Tab::new_session_mut);
                view.into_iter().for_each(NewSessionState::on_prompt_edited);
                self.redraw()
            }
            FieldId::Sidebar => self.redraw(),
        }
    }

    /// Copies the selection of the field; a cut also deletes it, once it is on the clipboard.
    fn copy_field(&mut self, window: &Window, id: FieldId, cut: bool) -> Control {
        let text = self
            .field_mut(id)
            .map_or_else(String::new, |(field, _)| field.selected().to_owned());
        if text.is_empty() {
            return Control::Idle;
        }
        let copied = self.host.write_clipboard(window, &text);
        debug!(len = text.len(), copied, cut, "field text copied");
        let deleted = cut
            && copied
            && self
                .field_mut(id)
                .is_some_and(|(field, _)| field.delete_selection());
        if deleted {
            return self.field_edited(id);
        }
        Control::Idle
    }

    fn paste_field(&mut self, window: &Window, id: FieldId) -> Control {
        let ClipboardRead::Text(text) = self.host.read_clipboard(window) else {
            debug!("nothing pasted in the field");
            return Control::Idle;
        };
        debug!(len = text.len(), "pasted in a field");
        self.insert_in_field(id, &text)
    }

    /// Puts `text` in the field in place of the one it holds, as a UI Automation client asks:
    /// cleaned and cut like a paste.
    pub(in crate::app) fn write_field(
        &mut self,
        window: &Window,
        id: FieldId,
        text: &str,
    ) -> Control {
        if self.end_field_composition() {
            window.cancel_composition();
        }
        let changed = self.field_mut(id).is_some_and(|(field, _)| {
            // Cleaned, there may be nothing left of it: then the field is empty.
            let cleared = field.clear();
            field.insert(text) || cleared
        });
        if changed {
            self.field_edited(id)
        } else {
            self.pending_frame()
        }
    }

    /// Puts typed, pasted or confirmed text in the field.
    fn insert_in_field(&mut self, id: FieldId, text: &str) -> Control {
        let changed = self
            .field_mut(id)
            .is_some_and(|(field, _)| field.insert(text));
        if changed {
            self.field_edited(id)
        } else {
            self.pending_frame()
        }
    }

    /// A character: the field's if one has the focus. In a view without a field, `/` goes to the
    /// sidebar's search. `None` if it is no field's.
    pub(in crate::app) fn on_field_text(&mut self, ch: char) -> Option<Control> {
        let Some(id) = self.focused_field() else {
            if ch != SEARCH_CHAR || self.terminal_active() || !self.chrome.sidebar_open {
                return None;
            }
            self.set_focus(Focus::Sidebar);
            return Some(self.redraw());
        };
        if ch.is_control() {
            // Enter, Esc, Backspace, `Ctrl` and a letter: their keys did it already.
            return Some(self.pending_frame());
        }
        Some(self.insert_in_field(id, ch.encode_utf8(&mut [0; 4])))
    }

    /// The IME's provisional text, drawn in the field; `None` if no field has the focus.
    pub(in crate::app) fn on_field_composition(
        &mut self,
        text: &str,
        cursor: usize,
    ) -> Option<Control> {
        let id = self.focused_field()?;
        let (field, _) = self.field_mut(id)?;
        field.set_composition(Some(Composition {
            text: text.to_owned(),
            cursor,
        }));
        // A composition replaces the selection.
        Some(self.field_edited(id))
    }

    /// The text the IME confirmed goes to the field; `None` if no field has the focus.
    pub(in crate::app) fn on_field_commit(&mut self, text: &str) -> Option<Control> {
        let id = self.focused_field()?;
        self.end_field_composition();
        Some(self.insert_in_field(id, text))
    }

    /// Drops the provisional text of the focused field; `true` if there was some.
    pub(in crate::app) fn end_field_composition(&mut self) -> bool {
        let Some(id) = self.focused_field() else {
            return false;
        };
        let had = self.field_mut(id).is_some_and(|(field, _)| {
            let had = field.composition().is_some();
            field.set_composition(None);
            had
        });
        self.needs_frame |= had;
        had
    }

    /// A press outside the prompt in New session gives the keys back to the view, where `/`
    /// goes to the sidebar's search.
    pub(in crate::app) fn leave_prompt(&mut self) {
        if let Some(view) = self.tabs.active_mut().and_then(Tab::new_session_mut) {
            view.prompt.set_composition(None);
            self.needs_frame |= std::mem::take(&mut view.prompt_focused);
        }
    }
}
