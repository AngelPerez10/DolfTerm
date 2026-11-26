//! What the app needs from the desktop around the terminal: the clipboard, modal dialogs and the
//! folder picker.
//!
//! [`RealHost`] uses the Windows clipboard (opened with the app's window as owner) and message
//! boxes owned by the window. Debug builds can replace it with [`TestHost`]
//! (`--test-host-dir`, security rule S10), which keeps the clipboard and the dialog answers in
//! files, so automatic tests never touch the user's clipboard or show a dialog.
//!
//! Nothing here logs clipboard text, dialog bodies or folder paths; only lengths and error codes.

use std::path::{Path, PathBuf};

use dolf_platform::clipboard::{self, ClipboardError};
use dolf_ui::MAX_PASTE_BYTES;
use dolf_window::Window;
use tracing::debug;

/// The result of reading the clipboard for a paste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClipboardRead {
    Text(String),
    /// No text on the clipboard.
    Empty,
    /// More text than a paste may take.
    TooLarge,
    /// The clipboard could not be read (held by another process, or a system error).
    Unavailable,
}

/// The clipboard and the dialogs, as the app uses them.
///
/// Every method is called from `App::event` on the UI thread.
pub(crate) trait Host: std::fmt::Debug {
    /// Reads the clipboard text; `window` is the clipboard owner.
    fn read_clipboard(&mut self, window: &Window) -> ClipboardRead;
    /// Replaces the clipboard text; `false` if it could not be written.
    fn write_clipboard(&mut self, window: &Window, text: &str) -> bool;
    /// Asks the user (OK/Cancel, Cancel by default); `true` only for OK.
    fn confirm(&mut self, window: &Window, title: &str, body: &str) -> bool;
    /// Informs the user.
    fn notify(&mut self, window: &Window, title: &str, body: &str);
    /// Asks the user for a folder, starting in `initial`; `None` if cancelled. The caller
    /// validates what it gets (S22).
    fn pick_folder(&self, window: &Window, initial: Option<&Path>) -> Option<PathBuf>;
}

/// Security rule S9: an application's OSC 52 copy reaches the clipboard only while the window
/// has the focus, so a background process cannot silently change what the user will paste.
pub(crate) fn osc52_accepted(focused: bool) -> bool {
    focused
}

/// Security rule S11: a right-click copies or pastes only while the window has the focus. A
/// real click on an inactive window activates it before the press arrives, so this refuses
/// only clicks that another process posts to a background window.
pub(crate) fn right_click_accepted(focused: bool) -> bool {
    focused
}

/// Security rule S20: a click on the chrome (open or close a tab, activate one, fold the
/// sidebar) acts only while the window has the focus. As with S11, a real click on an inactive
/// window activates it before the press arrives, so this refuses only clicks that another
/// process posts to a background window.
pub(crate) fn chrome_click_accepted(focused: bool) -> bool {
    focused
}

/// Whether an explicit copy (a shortcut or a right-click) clears the selection: yes once the
/// text is on the clipboard, and also when the selected text is empty (blank cells are trimmed),
/// since nothing can be copied and a kept selection would turn every right-click and `Ctrl+C`
/// into another copy. Only a failed write of non-empty text keeps it, so the user can try again.
/// Copy-on-select always keeps it.
pub(crate) fn clears_selection_after_copy(explicit: bool, empty: bool, copied: bool) -> bool {
    explicit && (copied || empty)
}

/// The Windows clipboard and message boxes owned by the window.
#[derive(Debug, Default)]
pub(crate) struct RealHost;

impl Host for RealHost {
    fn read_clipboard(&mut self, window: &Window) -> ClipboardRead {
        match clipboard::read_text(window.hwnd(), MAX_PASTE_BYTES) {
            Ok(Some(text)) => ClipboardRead::Text(text),
            Ok(None) => ClipboardRead::Empty,
            Err(ClipboardError::TooLarge { units }) => {
                debug!(units, "clipboard text too large");
                ClipboardRead::TooLarge
            }
            Err(err @ (ClipboardError::Busy | ClipboardError::Win32 { .. })) => {
                debug!(error = %err, "clipboard not readable");
                ClipboardRead::Unavailable
            }
        }
    }

    fn write_clipboard(&mut self, window: &Window, text: &str) -> bool {
        match clipboard::write_text(window.hwnd(), text) {
            Ok(()) => true,
            Err(err) => {
                debug!(error = %err, "clipboard not written");
                false
            }
        }
    }

    fn confirm(&mut self, window: &Window, title: &str, body: &str) -> bool {
        window.confirm(title, body)
    }

    fn notify(&mut self, window: &Window, title: &str, body: &str) {
        window.notify(title, body);
    }

    fn pick_folder(&self, window: &Window, initial: Option<&Path>) -> Option<PathBuf> {
        window.pick_folder(initial)
    }
}

/// Debug builds only (`--test-host-dir`): the clipboard and the dialogs are files in `dir`.
///
/// - `clipboard.txt` holds the clipboard text (UTF-8); a missing file is an empty clipboard,
///   an unreadable one (not UTF-8, say) an unavailable clipboard. A copy overwrites it.
/// - `confirm-answer` answers every confirmation: `yes` is OK, anything else (or no file) is
///   Cancel.
/// - `pick-folder.txt` answers every folder picker with the path it holds (trimmed); no file, or
///   an empty one, is a cancelled picker. It is not validated here: the app does that (S22).
/// - Each dialog appends a line to `dialogs.log`: `confirm <lines>` (the line count the paste
///   confirmation names), `notify` or `pick`.
#[cfg(debug_assertions)]
#[derive(Debug)]
pub(crate) struct TestHost {
    dir: std::path::PathBuf,
}

#[cfg(debug_assertions)]
impl TestHost {
    pub(crate) fn new(dir: std::path::PathBuf) -> TestHost {
        TestHost { dir }
    }

    pub(crate) fn read(&self) -> ClipboardRead {
        match std::fs::read_to_string(self.dir.join("clipboard.txt")) {
            Ok(text) if text.len() > MAX_PASTE_BYTES => ClipboardRead::TooLarge,
            Ok(text) => ClipboardRead::Text(text),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => ClipboardRead::Empty,
            Err(err) => {
                debug!(kind = ?err.kind(), "test clipboard not readable");
                ClipboardRead::Unavailable
            }
        }
    }

    pub(crate) fn write(&self, text: &str) -> bool {
        std::fs::write(self.dir.join("clipboard.txt"), text).is_ok()
    }

    /// Records a confirmation of `body` and answers it from `confirm-answer`.
    pub(crate) fn answer(&self, body: &str) -> bool {
        self.record(&format!("confirm {}", confirm_lines(body)));
        std::fs::read_to_string(self.dir.join("confirm-answer"))
            .is_ok_and(|answer| answer.trim() == "yes")
    }

    /// The folder `pick-folder.txt` names (read bounded), recording the picker.
    pub(crate) fn picked(&self) -> Option<PathBuf> {
        self.record("pick");
        let answer = self.dir.join("pick-folder.txt");
        match dolf_platform::fsutil::read_bounded(&answer, PICK_MAX_BYTES) {
            Ok(Some(text)) => {
                let text = text.trim();
                (!text.is_empty()).then(|| PathBuf::from(text))
            }
            Ok(None) => None,
            Err(err) => {
                debug!(kind = ?err.kind(), "test folder answer not readable");
                None
            }
        }
    }

    /// Appends `line` to `dialogs.log`.
    pub(crate) fn record(&self, line: &str) {
        use std::io::Write;
        let appended = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("dialogs.log"))
            .and_then(|mut log| writeln!(log, "{line}"));
        if let Err(err) = appended {
            debug!(kind = ?err.kind(), "test dialog log not written");
        }
    }
}

/// Largest `pick-folder.txt` the test host reads.
#[cfg(debug_assertions)]
const PICK_MAX_BYTES: u64 = 65_536;

/// The line count a paste confirmation names: 1 for "Paste this line?", `n` for
/// "Paste n lines?", 0 for any other text.
#[cfg(debug_assertions)]
fn confirm_lines(body: &str) -> usize {
    if body.starts_with("Paste this line?") {
        return 1;
    }
    body.strip_prefix("Paste ")
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

#[cfg(debug_assertions)]
impl Host for TestHost {
    fn read_clipboard(&mut self, _window: &Window) -> ClipboardRead {
        self.read()
    }

    fn write_clipboard(&mut self, _window: &Window, text: &str) -> bool {
        self.write(text)
    }

    fn confirm(&mut self, _window: &Window, _title: &str, body: &str) -> bool {
        self.answer(body)
    }

    fn notify(&mut self, _window: &Window, _title: &str, _body: &str) {
        self.record("notify");
    }

    fn pick_folder(&self, _window: &Window, _initial: Option<&Path>) -> Option<PathBuf> {
        self.picked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc52_store_needs_focus() {
        assert!(osc52_accepted(true));
        assert!(!osc52_accepted(false));
    }

    #[test]
    fn right_click_needs_focus() {
        assert!(right_click_accepted(true));
        assert!(!right_click_accepted(false));
        assert!(chrome_click_accepted(true));
        assert!(!chrome_click_accepted(false));
    }

    #[test]
    fn only_a_failed_explicit_copy_of_text_keeps_the_selection() {
        // (explicit, empty, copied): an empty selection is never written.
        assert!(clears_selection_after_copy(true, true, false));
        assert!(!clears_selection_after_copy(true, false, false));
        assert!(clears_selection_after_copy(true, false, true));
        // Copy-on-select never clears.
        assert!(!clears_selection_after_copy(false, true, false));
        assert!(!clears_selection_after_copy(false, false, false));
        assert!(!clears_selection_after_copy(false, false, true));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn test_host_answers_from_files() {
        let dir = tempfile::tempdir().unwrap();
        let host = TestHost::new(dir.path().to_path_buf());
        assert_eq!(host.read(), ClipboardRead::Empty);
        assert!(host.write("copied"));
        assert_eq!(host.read(), ClipboardRead::Text("copied".to_owned()));
        std::fs::write(dir.path().join("clipboard.txt"), [0xFF, 0xFE]).unwrap();
        assert_eq!(host.read(), ClipboardRead::Unavailable);
        // No answer file: Cancel.
        assert!(!host.answer("Paste 2 lines? Each one runs as a command."));
        std::fs::write(dir.path().join("confirm-answer"), "no").unwrap();
        assert!(!host.answer("Paste 3 lines? Each one runs as a command."));
        std::fs::write(dir.path().join("confirm-answer"), "yes\n").unwrap();
        assert!(host.answer("Paste this line? It ends with a line break."));
        host.record("notify");
        // No answer file: a cancelled picker; the answer is trimmed, not validated.
        assert_eq!(host.picked(), None);
        std::fs::write(dir.path().join("pick-folder.txt"), " C:/dev/x \r\n").unwrap();
        assert_eq!(host.picked(), Some(PathBuf::from("C:/dev/x")));
        std::fs::write(dir.path().join("pick-folder.txt"), "relative").unwrap();
        assert_eq!(host.picked(), Some(PathBuf::from("relative")));
        let log = std::fs::read_to_string(dir.path().join("dialogs.log")).unwrap();
        assert_eq!(
            log,
            "confirm 2\nconfirm 3\nconfirm 1\nnotify\npick\npick\npick\n"
        );
    }
}
