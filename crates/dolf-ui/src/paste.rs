//! Paste planning: decides whether clipboard text is sent, confirmed or refused.

use dolf_term::{InputModes, encode_paste};

/// Largest encoded paste that is accepted (4 MiB).
pub const MAX_PASTE_BYTES: usize = 4 * 1024 * 1024;
/// Lines shown in the confirmation preview.
pub const PREVIEW_LINES: usize = 5;
/// Characters kept per preview line.
pub const PREVIEW_CHARS: usize = 80;

/// What to do with text about to be pasted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PastePlan {
    /// Nothing to paste once sanitized.
    Nothing,
    /// Safe to send as is.
    Send,
    /// Ask the user first: the text contains line breaks and the application did not enable
    /// bracketed paste.
    Confirm { lines: usize, preview: String },
    /// The encoded text exceeds [`MAX_PASTE_BYTES`].
    TooLarge { bytes: usize },
}

/// Plans a paste of `text`; `bracketed` is whether the application enabled bracketed paste.
#[must_use]
pub fn plan_paste(text: &str, bracketed: bool) -> PastePlan {
    let encoded = encode_paste(text, InputModes::default());
    if encoded.is_empty() {
        return PastePlan::Nothing;
    }
    if encoded.len() > MAX_PASTE_BYTES {
        return PastePlan::TooLarge {
            bytes: encoded.len(),
        };
    }
    if bracketed || !encoded.contains(&b'\r') {
        return PastePlan::Send;
    }
    let clean = String::from_utf8_lossy(&encoded);
    let mut segments: Vec<&str> = clean.split('\r').collect();
    if segments.last() == Some(&"") {
        segments.pop();
    }
    let mut preview: Vec<String> = segments
        .iter()
        .take(PREVIEW_LINES)
        .map(|l| truncate(l))
        .collect();
    if segments.len() > PREVIEW_LINES {
        preview.push("…".to_owned());
    }
    PastePlan::Confirm {
        lines: segments.len(),
        preview: preview.join("\n"),
    }
}

fn truncate(line: &str) -> String {
    let mut chars = line.chars();
    let mut out: String = chars.by_ref().take(PREVIEW_CHARS).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_paste_single_line_sends() {
        assert_eq!(plan_paste("dir", false), PastePlan::Send);
    }

    #[test]
    fn plan_paste_confirms_a_trailing_newline() {
        assert_eq!(
            plan_paste("dir\n", false),
            PastePlan::Confirm {
                lines: 1,
                preview: "dir".to_owned()
            }
        );
    }

    #[test]
    fn plan_paste_counts_lines() {
        match plan_paste("a\r\nb\nc", false) {
            PastePlan::Confirm { lines, .. } => assert_eq!(lines, 3),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn plan_paste_bracketed_sends() {
        assert_eq!(plan_paste("a\nb", true), PastePlan::Send);
    }

    #[test]
    fn plan_paste_empty_after_sanitizing() {
        assert_eq!(plan_paste("\u{1b}\u{7}", false), PastePlan::Nothing);
        assert_eq!(plan_paste("", false), PastePlan::Nothing);
    }

    #[test]
    fn plan_paste_too_large() {
        let text = "x".repeat(MAX_PASTE_BYTES + 1);
        assert_eq!(
            plan_paste(&text, false),
            PastePlan::TooLarge {
                bytes: MAX_PASTE_BYTES + 1
            }
        );
    }

    #[test]
    fn preview_is_sanitized_and_truncated() {
        let long = format!("{}\u{202E}{}", "a".repeat(50), "b".repeat(50));
        let text = format!("one\n{long}\nthree\nfour\nfive\nsix\nseven");
        let PastePlan::Confirm { lines, preview } = plan_paste(&text, false) else {
            panic!("expected confirm");
        };
        assert_eq!(lines, 7);
        assert!(!preview.contains('\u{202E}'));
        let rows: Vec<&str> = preview.split('\n').collect();
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[1].chars().count(), PREVIEW_CHARS + 1);
        assert!(rows[1].ends_with('…'));
        assert_eq!(rows[5], "…");
    }
}
