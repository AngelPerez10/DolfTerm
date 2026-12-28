use super::emoji::{BMP_EMOJI_PRESENTATION, wants_colour};

#[test]
fn colour_only_for_emoji_presentation() {
    // Text presentation: the agents' asterisk, braille spinner dots, plain text.
    for s in ["\u{2733} Claude", "\u{2802}", "abc", "\u{2734}", "\u{3030}"] {
        assert!(!wants_colour(s), "{s:?}");
    }
    // Emoji presentation in the BMP, at and between the edges of the ranges.
    for s in [
        "\u{2705}", "\u{2B50}", "\u{26A1}", "\u{231A}", "\u{231B}", "\u{2650}", "\u{2B55}",
    ] {
        assert!(wants_colour(s), "{s:?}");
    }
    assert!(wants_colour("\u{1F600}"));
    assert!(wants_colour("\u{2733}\u{FE0F}"));
}

#[test]
fn emoji_presentation_ranges_are_sorted_and_disjoint() {
    for pair in BMP_EMOJI_PRESENTATION.windows(2) {
        assert!(pair[0].0 <= pair[0].1 && pair[0].1 < pair[1].0, "{pair:?}");
    }
}
