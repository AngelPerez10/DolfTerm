//! Hostile VT streams: bounded memory, OSC 52 policy, capped responses, sanitised titles.
#![allow(clippy::assert_is_empty)]
use dolf_term::{
    ClipboardPolicy, GridSize, MAX_RESPONSE_BYTES_PER_ADVANCE, Terminal, TerminalConfig,
    TerminalEvent,
};

fn term(cols: u16, rows: u16) -> Terminal {
    Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default())
}

fn with_policy(clipboard: ClipboardPolicy) -> Terminal {
    Terminal::new(
        GridSize::new(20, 5),
        &TerminalConfig {
            clipboard,
            ..Default::default()
        },
    )
}

#[test]
fn huge_osc_does_not_change_title_and_text_still_prints() {
    let mut t = term(20, 5);
    let mut s = b"\x1b]0;".to_vec();
    s.extend(std::iter::repeat_n(b'x', 70_000));
    s.extend(b"\x07after");
    t.advance(&s);
    assert_eq!(t.title(), None);
    assert_eq!(t.screen_text(), "after");
}
#[test]
fn osc52_copy_is_emitted_with_copy_only_policy() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(
        t.take_events(),
        [TerminalEvent::ClipboardStore("hello".into())]
    );
}
#[test]
fn osc52_copy_is_ignored_when_disabled() {
    let mut t = with_policy(ClipboardPolicy::Disabled);
    t.advance(b"\x1b]52;c;aGVsbG8=\x07");
    assert!(t.take_events().is_empty());
}
#[test]
fn osc52_clipboard_read_is_never_answered() {
    for policy in [ClipboardPolicy::Disabled, ClipboardPolicy::CopyOnly] {
        let mut t = with_policy(policy);
        t.advance(b"\x1b]52;c;?\x07");
        assert!(t.take_pty_responses().is_empty());
        assert!(t.take_events().is_empty());
    }
}
#[test]
fn response_flood_is_capped_per_advance() {
    let mut t = term(20, 5);
    t.advance(&b"\x1b[c".repeat(10_000));
    assert!(t.take_pty_responses().len() <= MAX_RESPONSE_BYTES_PER_ADVANCE);
}
#[test]
fn color_query_flood_is_capped_per_advance() {
    let mut t = term(20, 5);
    t.advance(&b"\x1b]11;?\x07".repeat(10_000));
    let r = t.take_pty_responses();
    assert!(!r.is_empty() && r.len() <= MAX_RESPONSE_BYTES_PER_ADVANCE);
    // Every reply is whole.
    assert!(
        r.split_inclusive(|b| *b == 7)
            .all(|c| c.starts_with(b"\x1b]11;rgb:") && c.ends_with(b"\x07"))
    );
}
#[test]
fn mixed_response_flood_is_capped_and_replies_are_never_cut() {
    let mut t = term(20, 5);
    let unit = b"\x1b]10;?\x07\x1b[c\x1b[14t\x1b[6n\x1b]4;1;?\x07";
    t.advance(&unit.repeat(5_000));
    let r = t.take_pty_responses();
    assert!(r.len() <= MAX_RESPONSE_BYTES_PER_ADVANCE);
    // The stream is a whole number of replies: it must end with the end of a reply.
    assert!(r.ends_with(b"\x07") || r.ends_with(b"R") || r.ends_with(b"c") || r.ends_with(b"t"));
}
#[test]
fn cap_is_per_advance_not_lifetime() {
    let mut t = term(20, 5);
    t.advance(&b"\x1b[c".repeat(10_000));
    let _ = t.take_pty_responses();
    t.advance(b"\x1b[6n");
    assert_eq!(t.take_pty_responses(), b"\x1b[1;1R");
}
#[test]
fn interleaved_color_queries_keep_order() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]11;?\x07\x1b[c\x1b]10;?\x07\x1b[6n");
    let r = String::from_utf8(t.take_pty_responses()).unwrap();
    let p11 = r.find("\x1b]11;rgb:").unwrap();
    let pda = r.find("\x1b[?").unwrap();
    let p10 = r.find("\x1b]10;rgb:").unwrap();
    let pcpr = r.find("\x1b[1;1R").unwrap();
    assert!(p11 < pda && pda < p10 && p10 < pcpr, "{r:?}");
}
#[test]
fn title_is_sanitized_and_truncated() {
    let mut t = term(20, 5);
    let long: String = "é".repeat(300);
    t.advance(format!("\x1b]2;a\u{9b}b{long}\x07").as_bytes());
    let title = t.title().unwrap();
    assert!(title.starts_with("ab"));
    assert_eq!(title.chars().count(), 256);
}
#[test]
fn title_event_is_sanitized_too() {
    let mut t = term(20, 5);
    t.advance("\x1b]2;a\u{9b}b\u{85}c\x07".as_bytes());
    assert_eq!(t.take_events(), [TerminalEvent::TitleChanged("abc".into())]);
}
#[test]
fn widest_color_reply_fits_the_reserved_budget() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]4;255;?\x1b\\");
    let r = t.take_pty_responses();
    assert!(r.starts_with(b"\x1b]4;255;rgb:"), "{r:?}");
}
