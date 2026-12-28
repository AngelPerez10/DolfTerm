//! The change of program in a terminal that goes on.

use crate::Terminal;

/// Turns off what a program can leave set and the next one never asked for, and nothing on the
/// screen: `CAN` ends a sequence cut short; then synchronized output, application keys, focus
/// and mouse reports, bracketed paste, insert mode, the shape of the cursor, the style of the
/// text, its character set, the colours and the title.
///
/// The alternate screen stays, because the console (`conhost`) stays in it too. So does
/// `win32-input-mode`, which the console asked for and not the program.
const LEFTOVERS: &[u8] = b"\x18\x1b[?2026l\
    \x1b[?1;9;1000;1002;1003;1004;1005;1006;1015;2004l\x1b[?7;25h\x1b>\x1b[4;20l\
    \x1b[0 q\x1b[m\x1b(B\x0f\
    \x1b]104\x07\x1b]110\x07\x1b]111\x07\x1b]112\x07\x1b]0;\x07";

impl Terminal {
    /// The program in the terminal ended and another one takes over. One that died could not
    /// clean up: with its bracketed paste on, several lines pasted into a shell would run
    /// without asking (S8).
    pub fn change_program(&mut self) {
        self.advance(LEFTOVERS);
    }
}
