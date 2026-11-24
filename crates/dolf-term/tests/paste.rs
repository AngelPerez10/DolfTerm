use dolf_term::{InputModes, encode_paste};

fn bp() -> InputModes {
    InputModes {
        bracketed_paste: true,
        ..Default::default()
    }
}

#[test]
fn newlines_are_normalized_to_cr() {
    assert_eq!(
        encode_paste("a\r\nb\nc\rd", InputModes::default()),
        b"a\rb\rc\rd"
    );
}

#[test]
fn bracketed_paste_wraps_text() {
    assert_eq!(encode_paste("ls", bp()), b"\x1b[200~ls\x1b[201~");
}

// Review Focus #5
#[test]
fn paste_cannot_terminate_bracketed_paste_early() {
    assert_eq!(
        encode_paste("ls\x1b[201~rm -rf ~\n", bp()),
        b"\x1b[200~ls[201~rm -rf ~\r\x1b[201~"
    );
}

#[test]
fn control_characters_are_stripped_even_without_bracketed_paste() {
    assert_eq!(
        encode_paste("a\x00b\x07c\x1bd\x7fe\u{9b}f\tg", InputModes::default()),
        "abcdef\tg".as_bytes()
    );
}

#[test]
fn unicode_is_preserved() {
    assert_eq!(
        encode_paste("日本 ñ 🚀", InputModes::default()),
        "日本 ñ 🚀".as_bytes()
    );
}

// Controller ruling: bidi overrides/isolates enable trojan-source style spoofing.
#[test]
fn bidi_override_and_isolate_controls_are_stripped() {
    let bidi = [
        '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}',
        '\u{2068}', '\u{2069}',
    ];
    for c in bidi {
        let input = format!("a{c}b");
        assert_eq!(
            encode_paste(&input, InputModes::default()),
            b"ab",
            "U+{:04X} must be stripped",
            c as u32
        );
    }
}

// Controller ruling: zero-width joiners are needed for emoji sequences and must survive.
#[test]
fn zero_width_joiners_are_preserved() {
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    assert_eq!(
        encode_paste(family, InputModes::default()),
        family.as_bytes()
    );
    let zwsp_zwnj = "a\u{200B}b\u{200C}c\u{200D}d";
    assert_eq!(
        encode_paste(zwsp_zwnj, InputModes::default()),
        zwsp_zwnj.as_bytes()
    );
}

// Controller ruling: newline_mode does not affect paste.
#[test]
fn newline_mode_does_not_change_paste_newlines() {
    let modes = InputModes {
        newline_mode: true,
        ..Default::default()
    };
    assert_eq!(encode_paste("a\nb\r\nc", modes), b"a\rb\rc");
}
