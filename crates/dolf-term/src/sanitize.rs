//! Sanitising of host-visible strings coming from the (untrusted) VT stream.

/// Maximum number of characters kept from a window title.
pub const MAX_TITLE_CHARS: usize = 256;

/// Strip C0 (U+0000-U+001F), DEL and C1 (U+007F-U+009F) controls and truncate to
/// [`MAX_TITLE_CHARS`] characters.
pub(crate) fn sanitize_title(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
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
