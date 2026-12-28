//! The composition of the input method.

use std::time::Instant;

use dolf_ui::Composition;
use dolf_window::Control;

use super::keyboard::KeyboardEvent;
use crate::app::Terminal;
use crate::app::agents::InputKind;

impl Terminal {
    /// The IME's provisional text changed: it is drawn at the cursor, never sent (S13).
    pub(in crate::app) fn on_ime_composition(&mut self, text: String, cursor: usize) -> Control {
        if let Some(control) = self.on_field_composition(&text, cursor) {
            return control;
        }
        if !self.terminal_active() {
            // A view shows no composition and sends none.
            return self.pending_frame();
        }
        if text.is_empty() {
            return self.end_composition();
        }
        if self
            .tabs
            .focused_pane()
            .is_some_and(|t| t.composition.is_none())
        {
            // Composing is typing: draw it at the live cursor, not over scrolled-back history.
            self.snap_to_input();
        }
        let Some(tab) = self.tabs.focused_pane_mut() else {
            return Control::Idle;
        };
        tab.composition = Some(Composition { text, cursor });
        self.ime_area_due = true;
        self.refresh()
    }

    /// The IME confirmed `text`: it goes to the session by the text path of the current mode,
    /// and the provisional text is gone.
    pub(in crate::app) fn on_ime_commit(&mut self, text: &str) -> Control {
        if let Some(control) = self.on_field_commit(text) {
            return control;
        }
        if !self.terminal_active() {
            return self.pending_frame();
        }
        let typed = self.metrics.is_some().then(Instant::now);
        self.note_input(InputKind::Key);
        let composing = self.clear_composition();
        let (win32, _) = self.keyboard_state();
        let encoded = self.translate(win32, KeyboardEvent::Commit(text));
        self.send_encoded(encoded, typed);
        if composing {
            self.refresh()
        } else {
            self.pending_frame()
        }
    }

    /// The composition ended or was cancelled: the provisional text is removed.
    pub(in crate::app) fn end_composition(&mut self) -> Control {
        self.end_field_composition();
        if self.clear_composition() {
            self.refresh()
        } else {
            self.pending_frame()
        }
    }

    /// Forgets the active tab's composition; `true` if there was one (the frame must be
    /// rendered again).
    pub(in crate::app) fn clear_composition(&mut self) -> bool {
        self.ime_anchor = None;
        self.ime_area_due = false;
        self.tabs
            .focused_pane_mut()
            .is_some_and(|tab| tab.composition.take().is_some())
    }
}
