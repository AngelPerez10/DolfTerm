//! Copying and pasting.

use dolf_term::{InputModes, encode_paste};
use dolf_ui::{PastePlan, plan_paste};
use dolf_window::Control;
use dolf_window::Window;
use tracing::debug;

use crate::app::agents::InputKind;
use crate::app::{Terminal, with_session};
use crate::host::{ClipboardRead, clears_selection_after_copy};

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
    /// Copies the selection to the clipboard. An explicit copy (a shortcut or a right-click)
    /// that reached the clipboard, or whose selection holds no text, also clears the selection;
    /// copy-on-select (`explicit == false`) and a failed copy keep it highlighted.
    pub(super) fn copy(&mut self, window: &Window, explicit: bool) -> Control {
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
    pub(super) fn paste(&mut self, window: &Window) -> Control {
        if self.session().is_none() {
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
            PastePlan::Send => self.send_paste(bytes, &text),
            PastePlan::Confirm { lines, preview } => {
                let body = confirm_body(lines, &preview);
                if self.host.confirm(window, PASTE_TITLE, &body) {
                    self.send_paste(bytes, &text)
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
    fn send_paste(&mut self, bytes: Vec<u8>, text: &str) -> Control {
        self.note_input(InputKind::Paste);
        self.snap_to_input();
        let len = bytes.len();
        match with_session(&self.shared, self.session(), |s| s.write(bytes)) {
            Some(Ok(())) => {
                if let Some(pane) = self.tabs.focused_pane_mut() {
                    pane.agent.pasted(text.trim().chars().count());
                }
                debug!(len, "pasted");
            }
            Some(Err(err)) => debug!(error = %err, len, "paste not sent"),
            None => {}
        }
        self.pending_frame()
    }
}

#[cfg(test)]
mod tests {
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
