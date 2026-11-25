//! The input wiring of the window app: keys and text, shortcuts, the pointer (selection, mouse
//! reports, wheel), copy and paste, and the focus.

use std::time::Instant;

use dolf_session::SessionError;
use dolf_term::{
    InputModes, KeyEvent, Modifiers, Scroll, Side, encode_focus, encode_mouse, encode_paste,
};
use dolf_ui::{
    CellHit, Command, PastePlan, PointerAction, PointerContext, cell_at, padding_px, plan_paste,
    shortcut,
};
use dolf_window::{KeyInput, Window, WindowEvent, wheel_scroll_lines};
use tracing::debug;

use super::{Terminal, merge, with_session};
use crate::host::{ClipboardRead, clears_selection_after_copy, right_click_accepted};
use dolf_window::Control;

/// Keys typed before the session runs are kept, up to this many.
const MAX_PENDING_KEYS: usize = 4096;
/// Title of the paste dialogs.
const PASTE_TITLE: &str = "Paste";
/// Body of the paste notice when the text exceeds `MAX_PASTE_BYTES`.
const PASTE_TOO_LARGE: &str = "The clipboard text is too large to paste (limit 4 MiB).";

/// The body of the paste confirmation (security rule S8). `lines` of 0 or 1 is a single line
/// that ends with a line break.
fn confirm_body(lines: usize, preview: &str) -> String {
    if lines <= 1 {
        format!(
            "Paste this line? It ends with a line break, so it runs as soon as it is pasted.\n\n{preview}"
        )
    } else {
        format!(
            "Paste {lines} lines? Each one runs as a command as soon as it is pasted.\n\n{preview}"
        )
    }
}

/// The plan for pasting `text` and the bytes the paste writes, both from the same `modes`
/// (security rule S8): what is confirmed, or needs no confirmation because it is bracketed, is
/// exactly what is sent. The bytes are empty unless the plan is `Send` or `Confirm`.
fn prepare_paste(text: &str, modes: InputModes) -> (PastePlan, Vec<u8>) {
    let plan = plan_paste(text, modes.bracketed_paste);
    let bytes = match plan {
        PastePlan::Send | PastePlan::Confirm { .. } => encode_paste(text, modes),
        PastePlan::TooLarge { .. } | PastePlan::Nothing => Vec::new(),
    };
    (plan, bytes)
}

impl Terminal {
    /// A key-down: a shortcut runs first; any other key goes to the session.
    pub(super) fn on_key(&mut self, window: &Window, key: &KeyInput) -> Control {
        let typed = self.metrics.is_some().then(Instant::now);
        let selected = self.with_terminal(|t| t.has_selection()).unwrap_or(false);
        if let Some(command) = shortcut(key, selected) {
            self.keys.consumed();
            return self.run_command(window, command);
        }
        if let Some(key) = self.keys.on_key(key) {
            self.send_key(key, typed);
        }
        self.pending_frame()
    }

    /// A character from the window.
    pub(super) fn on_text(&mut self, ch: char) -> Control {
        let typed = self.metrics.is_some().then(Instant::now);
        if let Some(key) = self.keys.on_text(ch) {
            self.send_key(key, typed);
        }
        self.pending_frame()
    }

    /// Sends `key` to the session (or keeps it until the session starts). A key typed at `typed`
    /// and sent at once is timed for `--metrics-dir`. A key for the session first clears the
    /// selection and brings the view back to the live screen. `false` if the key was dropped.
    pub(super) fn send_key(&mut self, key: KeyEvent, typed: Option<Instant>) -> bool {
        if self.session.is_none() {
            if self.pending_keys.len() < MAX_PENDING_KEYS {
                self.pending_keys.push(key);
                return true;
            }
            debug!("key dropped: the session has not started yet");
            return false;
        }
        self.snap_to_input();
        match with_session(&self.shared, self.session, |s| s.send_key(&key)) {
            Some(Err(SessionError::InputBackpressure)) => {
                debug!("input queue full; key dropped");
                false
            }
            Some(Err(err @ SessionError::Spawn(_))) => {
                debug!(error = %err, "key not sent");
                false
            }
            Some(Ok(())) => {
                if let (Some(metrics), Some(at)) = (self.metrics.as_mut(), typed) {
                    metrics.on_key(at);
                }
                true
            }
            Some(Err(SessionError::Closed)) | None => false,
        }
    }

    /// Before input reaches the application (a key or a paste): clears the selection and
    /// scrolls the view back to the live screen, redrawing if either was visible.
    fn snap_to_input(&mut self) {
        let changed = self.with_terminal(|t| {
            let shown = t.has_selection() || t.display_offset() != 0;
            t.clear_selection();
            if t.display_offset() != 0 {
                t.scroll(Scroll::Bottom);
            }
            shown
        });
        if changed == Some(true) {
            self.refresh();
        }
    }

    /// Writes bytes the terminal produced for the application (mouse or focus reports).
    fn write_report(&self, bytes: Vec<u8>) {
        if let Some(Err(err)) = with_session(&self.shared, self.session, |s| s.write(bytes)) {
            debug!(error = %err, "report not sent");
        }
    }

    /// Runs a keyboard shortcut.
    fn run_command(&mut self, window: &Window, command: Command) -> Control {
        match command {
            Command::Copy => self.copy(window, true),
            Command::Paste => self.paste(window),
            Command::Scroll(scroll) => {
                if self.with_terminal(|t| t.scroll(scroll)).is_some() {
                    self.refresh()
                } else {
                    Control::Idle
                }
            }
        }
    }

    /// Copies the selection to the clipboard. An explicit copy (a shortcut or a right-click)
    /// that reached the clipboard, or whose selection holds no text, also clears the selection;
    /// copy-on-select (`explicit == false`) and a failed copy keep it highlighted.
    fn copy(&mut self, window: &Window, explicit: bool) -> Control {
        let text = self
            .with_terminal(|t| {
                if t.has_selection() {
                    t.selection_text()
                } else {
                    None
                }
            })
            .flatten();
        let Some(text) = text else {
            debug!("nothing selected to copy");
            return Control::Idle;
        };
        let copied = !text.is_empty() && self.host.write_clipboard(window, &text);
        debug!(len = text.len(), copied, "selection copied");
        if clears_selection_after_copy(explicit, text.is_empty(), copied)
            && self
                .with_terminal(dolf_term::Terminal::clear_selection)
                .is_some()
        {
            return self.refresh();
        }
        Control::Idle
    }

    /// Pastes the clipboard text (security rule S8): a text with a line break that the
    /// application would not receive as a bracketed paste is confirmed first, and one over
    /// `MAX_PASTE_BYTES` is refused with a notice.
    fn paste(&mut self, window: &Window) -> Control {
        if self.session.is_none() {
            debug!("paste ignored: the session has not started yet");
            return Control::Idle;
        }
        let text = match self.host.read_clipboard(window) {
            ClipboardRead::Text(text) => text,
            ClipboardRead::Empty => {
                debug!("nothing to paste: the clipboard has no text");
                return Control::Idle;
            }
            ClipboardRead::TooLarge => {
                debug!("paste refused: the clipboard text is too large");
                self.host.notify(window, PASTE_TITLE, PASTE_TOO_LARGE);
                return Control::Idle;
            }
            ClipboardRead::Unavailable => {
                debug!("nothing pasted: the clipboard is unavailable");
                return Control::Idle;
            }
        };
        // One read of the modes: the plan (confirm or not) and the bytes come from it, so an
        // application that turns bracketed paste off meanwhile cannot get an unconfirmed
        // multi-line paste.
        let modes = self.with_terminal(|t| t.input_modes()).unwrap_or_default();
        let (plan, bytes) = prepare_paste(&text, modes);
        match plan {
            PastePlan::Send => self.send_paste(bytes),
            PastePlan::Confirm { lines, preview } => {
                let body = confirm_body(lines, &preview);
                if self.host.confirm(window, PASTE_TITLE, &body) {
                    self.send_paste(bytes)
                } else {
                    debug!(lines, "paste cancelled");
                    Control::Idle
                }
            }
            PastePlan::TooLarge { bytes } => {
                debug!(bytes, "paste refused: too large");
                self.host.notify(window, PASTE_TITLE, PASTE_TOO_LARGE);
                Control::Idle
            }
            PastePlan::Nothing => {
                debug!(len = text.len(), "nothing to paste after sanitizing");
                Control::Idle
            }
        }
    }

    /// Writes an encoded paste (from [`prepare_paste`]) after returning to the live screen.
    fn send_paste(&mut self, bytes: Vec<u8>) -> Control {
        self.snap_to_input();
        let len = bytes.len();
        match with_session(&self.shared, self.session, |s| s.write(bytes)) {
            Some(Ok(())) => debug!(len, "pasted"),
            Some(Err(err)) => debug!(error = %err, len, "paste not sent"),
            None => {}
        }
        self.pending_frame()
    }

    /// What the pointer controller needs to know about the terminal now.
    fn pointer_context(&self) -> PointerContext {
        let (modes, has_selection) = self
            .with_terminal(|t| (t.mouse_modes(), t.has_selection()))
            .unwrap_or_default();
        PointerContext {
            modes,
            has_selection,
            rows: self.pane.grid().rows,
        }
    }

    /// The cell under the client point (`x`, `y`).
    fn hit(&self, x: i32, y: i32) -> CellHit {
        match self.metrics() {
            Some(cell) => cell_at((x, y), cell, padding_px(self.dpi), self.pane.grid()),
            None => CellHit {
                row: 0,
                col: 0,
                side: Side::Left,
            },
        }
    }

    /// Handles a mouse button, move or wheel event.
    pub(super) fn on_pointer(&mut self, window: &Window, event: &WindowEvent) -> Control {
        let ctx = self.pointer_context();
        let actions = match *event {
            WindowEvent::MouseDown {
                button,
                x,
                y,
                mods,
                clicks,
            } => {
                let at = self.hit(x, y);
                self.pointer.on_down(button, at, mods, clicks, &ctx)
            }
            WindowEvent::MouseUp { button, x, y, mods } => {
                let at = self.hit(x, y);
                self.pointer.on_up(button, at, mods, &ctx)
            }
            WindowEvent::MouseMove {
                x,
                y,
                mods,
                buttons,
            } => {
                let at = self.hit(x, y);
                self.pointer.on_move(at, mods, buttons, &ctx)
            }
            WindowEvent::Wheel { x, y, mods, delta } => {
                // Read on every wheel event, so a change of the Windows setting applies at once.
                self.pointer.set_wheel(wheel_scroll_lines());
                let at = self.hit(x, y);
                self.pointer.on_wheel(delta, at, mods, &ctx)
            }
            _ => Vec::new(),
        };
        self.apply_pointer(window, actions)
    }

    pub(super) fn apply_pointer(
        &mut self,
        window: &Window,
        actions: Vec<PointerAction>,
    ) -> Control {
        let mut changed = false;
        let mut control = Control::Idle;
        for action in actions {
            match action {
                PointerAction::StartSelection {
                    row,
                    col,
                    side,
                    kind,
                } => {
                    changed |= self
                        .with_terminal(|t| {
                            let at = t.viewport_point(row, col);
                            t.start_selection(at, side, kind);
                        })
                        .is_some();
                }
                PointerAction::ExtendSelection { row, col, side } => {
                    changed |= self
                        .with_terminal(|t| {
                            let to = t.viewport_point(row, col);
                            t.update_selection(to, side);
                        })
                        .is_some();
                }
                // Copy-on-select: the selection stays highlighted.
                PointerAction::FinishSelection => {
                    control = merge(control, self.copy(window, false));
                }
                PointerAction::ClearSelection => {
                    changed |= self
                        .with_terminal(dolf_term::Terminal::clear_selection)
                        .is_some();
                }
                // Security rule S11: a real click on an inactive window activates it first, so
                // only a click posted to a background window arrives without the focus.
                PointerAction::CopyOrPaste if !right_click_accepted(self.focused) => {
                    debug!("right-click copy or paste ignored: window not focused");
                }
                PointerAction::CopyOrPaste => {
                    let selected = self.with_terminal(|t| t.has_selection()).unwrap_or(false);
                    let done = if selected {
                        self.copy(window, true)
                    } else {
                        self.paste(window)
                    };
                    control = merge(control, done);
                }
                PointerAction::Report(report) => {
                    let bytes = self
                        .with_terminal(|t| encode_mouse(&report, t.mouse_modes()))
                        .flatten();
                    if let Some(bytes) = bytes {
                        self.write_report(bytes);
                    }
                }
                PointerAction::Scroll(scroll) => {
                    changed |= self.with_terminal(|t| t.scroll(scroll)).is_some();
                }
                PointerAction::Keys { key, count } => {
                    let key = KeyEvent {
                        key,
                        mods: Modifiers::default(),
                        vk: 0,
                        scan: 0,
                    };
                    for _ in 0..count {
                        if !self.send_key(key, None) {
                            break;
                        }
                    }
                }
            }
        }
        if changed {
            control = merge(control, self.refresh());
        }
        merge(control, self.pending_frame())
    }

    pub(super) fn on_focus(&mut self, window: &Window, focused: bool) -> Control {
        self.focused = focused;
        let mut control = Control::Idle;
        if !focused {
            self.keys.reset();
            // The buttons the application saw pressed are released before the focus-out report.
            let releases = self.pointer.cancel();
            control = self.apply_pointer(window, releases);
        }
        let report = self
            .with_terminal(|t| encode_focus(focused, t.mouse_modes()))
            .flatten();
        if let Some(bytes) = report {
            self.write_report(bytes.to_vec());
        }
        merge(control, self.redraw())
    }
}

#[cfg(test)]
mod paste_dialog_tests {
    use super::{confirm_body, prepare_paste};
    use dolf_term::InputModes;
    use dolf_ui::PastePlan;

    #[test]
    fn the_paste_is_encoded_with_the_modes_it_was_planned_with() {
        let bracketed = InputModes {
            bracketed_paste: true,
            ..InputModes::default()
        };
        let (plan, bytes) = prepare_paste("a\nb", bracketed);
        assert_eq!(plan, PastePlan::Send);
        assert_eq!(bytes, b"\x1b[200~a\rb\x1b[201~");
        // Without bracketed paste the same text is confirmed, and sends exactly what was shown.
        let (plan, bytes) = prepare_paste("a\nb", InputModes::default());
        assert!(
            matches!(plan, PastePlan::Confirm { lines: 2, .. }),
            "{plan:?}"
        );
        assert_eq!(bytes, b"a\rb");
        let (plan, bytes) = prepare_paste("\u{1b}", InputModes::default());
        assert_eq!(plan, PastePlan::Nothing);
        assert_eq!(bytes, b"");
    }

    #[test]
    fn a_single_line_is_never_called_zero_lines() {
        let single = "Paste this line? It ends with a line break, so it runs as soon as it is \
                      pasted.\n\ndir";
        assert_eq!(confirm_body(1, "dir"), single);
        assert_eq!(confirm_body(0, "dir"), single);
        assert_eq!(
            confirm_body(2, "a\nb"),
            "Paste 2 lines? Each one runs as a command as soon as it is pasted.\n\na\nb"
        );
    }
}
