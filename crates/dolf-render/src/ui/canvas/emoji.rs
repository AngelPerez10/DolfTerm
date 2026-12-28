//! Which texts ask for colour glyphs.

use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_DRAW_TEXT_OPTIONS_NONE,
};

/// How `s` is drawn: with colour fonts only when it holds an emoji-presentation character (any
/// character from U+1F000 up, or one of [`BMP_EMOJI_PRESENTATION`]) or the emoji variation
/// selector U+FE0F. Otherwise symbols such as U+2733 that also have a colour glyph in Segoe UI
/// Emoji (agent titles use them) are drawn in the text colour, like the rest of the string.
pub(super) fn text_options(s: &str) -> D2D1_DRAW_TEXT_OPTIONS {
    if wants_colour(s) {
        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT
    } else {
        D2D1_DRAW_TEXT_OPTIONS_NONE
    }
}

pub(super) fn wants_colour(s: &str) -> bool {
    s.chars().any(|ch| {
        ch >= '\u{1F000}' || ch == '\u{FE0F}' || {
            let c = u32::from(ch);
            BMP_EMOJI_PRESENTATION
                .binary_search_by(|&(lo, hi)| {
                    if hi < c {
                        std::cmp::Ordering::Less
                    } else if lo > c {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .is_ok()
        }
    })
}

/// The characters below U+1F000 with `Emoji_Presentation=Yes` (Unicode `emoji-data.txt`), as
/// sorted inclusive ranges: they show as emoji without U+FE0F (U+2705, U+2B50, U+26A1, ...).
pub(super) const BMP_EMOJI_PRESENTATION: [(u32, u32); 33] = [
    (0x231A, 0x231B),
    (0x23E9, 0x23EC),
    (0x23F0, 0x23F0),
    (0x23F3, 0x23F3),
    (0x25FD, 0x25FE),
    (0x2614, 0x2615),
    (0x2648, 0x2653),
    (0x267F, 0x267F),
    (0x2693, 0x2693),
    (0x26A1, 0x26A1),
    (0x26AA, 0x26AB),
    (0x26BD, 0x26BE),
    (0x26C4, 0x26C5),
    (0x26CE, 0x26CE),
    (0x26D4, 0x26D4),
    (0x26EA, 0x26EA),
    (0x26F2, 0x26F3),
    (0x26F5, 0x26F5),
    (0x26FA, 0x26FA),
    (0x26FD, 0x26FD),
    (0x2705, 0x2705),
    (0x270A, 0x270B),
    (0x2728, 0x2728),
    (0x274C, 0x274C),
    (0x274E, 0x274E),
    (0x2753, 0x2755),
    (0x2757, 0x2757),
    (0x2795, 0x2797),
    (0x27B0, 0x27B0),
    (0x27BF, 0x27BF),
    (0x2B1B, 0x2B1C),
    (0x2B50, 0x2B50),
    (0x2B55, 0x2B55),
];
