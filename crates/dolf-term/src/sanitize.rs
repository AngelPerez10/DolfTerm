//! Sanitising of host-visible strings coming from the (untrusted) VT stream.

/// Maximum number of characters kept from a window title.
pub const MAX_TITLE_CHARS: usize = 256;

/// Whether `c` reorders or hides text, or ends a line (tab-title spoofing): those of
/// `Default_Ignorable_Code_Point`, but the two that choose how an emoji is drawn (U+FE0E and
/// U+FE0F), and the two separators. It is the same as in `dolf-platform`.
#[must_use]
pub const fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0D}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// Whether `c` is seen as it is: not a control, nor a character that reorders or hides text.
pub(crate) fn is_plain(c: char) -> bool {
    !c.is_control() && !is_hidden(c)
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
    fn strips_whatever_is_not_seen() {
        for hidden in [
            '\u{ad}',
            '\u{34f}',
            '\u{115f}',
            '\u{180e}',
            '\u{2028}',
            '\u{2061}',
            '\u{206a}',
            '\u{3164}',
            '\u{ffa0}',
            '\u{e0041}',
        ] {
            assert_eq!(sanitize_title(&format!("a{hidden}b")), "ab", "{hidden:?}");
        }
        // It chooses the colours of an emoji.
        assert_eq!(sanitize_title("\u{2764}\u{fe0f}"), "\u{2764}\u{fe0f}");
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
