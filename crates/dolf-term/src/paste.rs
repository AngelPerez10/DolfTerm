//! Paste encoding: sanitizes pasted text and wraps it in bracketed-paste markers when the application asked for them.

use crate::input::InputModes;

const BRACKETED_PASTE_START: &[u8] = b"\x1b[200~";
const BRACKETED_PASTE_END: &[u8] = b"\x1b[201~";

/// Encodes pasted text for the PTY.
///
/// Line endings become `\r` (a lone `\r` is kept as is), control characters other than
/// `\t` and `\r` are removed, and so are the bidi override/isolate controls that enable
/// command spoofing. When `modes.bracketed_paste` is set, the result is wrapped in the
/// bracketed-paste markers. Because ESC is removed, pasted text can never close the
/// bracketed paste early.
#[must_use]
pub fn encode_paste(text: &str, modes: InputModes) -> Vec<u8> {
    let mut body = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                body.push('\r');
            }
            '\n' => body.push('\r'),
            c if is_stripped(c) => {}
            c => body.push(c),
        }
    }

    let mut out = Vec::with_capacity(body.len() + BRACKETED_PASTE_START.len() * 2);
    if modes.bracketed_paste {
        out.extend_from_slice(BRACKETED_PASTE_START);
        out.extend_from_slice(body.as_bytes());
        out.extend_from_slice(BRACKETED_PASTE_END);
    } else {
        out.extend_from_slice(body.as_bytes());
    }
    out
}

/// Characters removed from pasted text. `\t`, `\r` and `\n` are not in this set: the first is
/// kept, the other two are handled as line endings before this check.
fn is_stripped(c: char) -> bool {
    matches!(
        c,
        '\u{0000}'..='\u{0008}'
            | '\u{000B}'
            | '\u{000C}'
            | '\u{000E}'..='\u{001F}'
            | '\u{007F}'..='\u{009F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}
