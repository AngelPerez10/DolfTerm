//! Sanitising of host-visible strings coming from the (untrusted) VT stream.

/// Maximum number of characters kept from a window title.
pub const MAX_TITLE_CHARS: usize = 256;

/// Characters that reorder or hide text (tab-title spoofing): bidi controls and zero-width marks.
fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{061c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'
    )
}

/// Whether `c` is seen as it is: not a control, nor a character that reorders or hides text.
pub(crate) fn is_plain(c: char) -> bool {
    !c.is_control() && !is_invisible_format(c)
}

/// Strip C0 (U+0000-U+001F), DEL and C1 (U+007F-U+009F) controls plus bidi and zero-width format
/// characters, and truncate to [`MAX_TITLE_CHARS`] characters.
pub(crate) fn sanitize_title(raw: &str) -> String {
    raw.chars()
        .filter(|&c| is_plain(c))
        .take(MAX_TITLE_CHARS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_c0_del_and_c1_controls() {
        assert_eq!(
            sanitize_title("a\x00b\x1bc\x7fd\u{80}e\u{9f}f\ng\th"),
            "abcdefgh"
        );
    }
    #[test]
    fn keeps_printable_unicode_and_boundary_chars() {
        assert_eq!(sanitize_title("é 日本 \u{a0}\u{20}~"), "é 日本 \u{a0} ~");
    }
    #[test]
    fn strips_bidi_and_zero_width_characters() {
        let raw = "a\u{202e}b\u{2066}c\u{2069}d\u{200e}e\u{200f}f\u{061c}g\u{200b}h\u{200d}i\u{2060}j\u{feff}k";
        assert_eq!(sanitize_title(raw), "abcdefghijk");
    }
    #[test]
    fn truncates_by_chars_not_bytes() {
        let s = sanitize_title(&"é".repeat(MAX_TITLE_CHARS + 10));
        assert_eq!(s.chars().count(), MAX_TITLE_CHARS);
    }
    #[test]
    fn controls_do_not_count_towards_the_limit() {
        let raw = format!("{}{}", "\x07".repeat(1000), "x".repeat(MAX_TITLE_CHARS));
        assert_eq!(sanitize_title(&raw).chars().count(), MAX_TITLE_CHARS);
    }
}
