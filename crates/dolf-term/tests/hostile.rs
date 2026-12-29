//! Hostile VT streams: bounded memory, OSC 52 policy, capped responses, sanitised titles.
#![allow(clippy::assert_is_empty)]
use dolf_term::{
    ClipboardPolicy, GridSize, MAX_RESPONSE_BYTES_PER_ADVANCE, Scroll, Terminal, TerminalConfig,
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
    // Every ESC starts a reply that is complete (ends with its final byte): none was cut.
    let replies: Vec<&[u8]> = r.split(|b| *b == 0x1b).skip(1).collect();
    assert!(replies.len() > 10);
    for reply in replies {
        // An OSC reply ends with BEL; a CSI reply with its final byte (R, c or t).
        let ok = if reply.first() == Some(&b']') {
            reply.last() == Some(&7)
        } else {
            reply.first() == Some(&b'[') && matches!(reply.last(), Some(b'R' | b'c' | b't'))
        };
        assert!(ok, "cut or malformed reply {reply:?}");
    }
}
#[test]
fn escape_prefixed_bytes_cannot_hide_an_osc() {
    // vte stays in Escape for these bytes, so `ESC <byte> ]` still opens an OSC there.
    for byte in [0x00u8, 0x0d, 0x7f, 0xc3] {
        for prefix in [&b"\x1b"[..], b"\x1b]0;a\x1b", b"\x1b\x1b"] {
            let mut t = term(20, 5);
            let mut s = prefix.to_vec();
            s.extend([byte, b']']);
            s.extend(b"0;");
            s.extend(std::iter::repeat_n(b'x', 200_000));
            s.extend(b"\x07after");
            t.advance(&s);
            // Only the short, legitimate title of the second prefix may be set.
            assert!(
                matches!(t.title(), None | Some("a")),
                "byte {byte:#x} prefix {prefix:?}"
            );
            assert!(t.screen_text().ends_with("after"), "byte {byte:#x}");
        }
    }
}
#[test]
fn discarded_osc_does_not_strand_the_parser_in_a_previous_state() {
    let big = |head: &[u8], tail: &[u8]| {
        let mut s = head.to_vec();
        s.extend(b"\x1b]0;");
        s.extend(std::iter::repeat_n(b'x', 70_000));
        s.extend(tail);
        s
    };
    for head in [&b"\x1bPq"[..], b"\x1b_apc", b"\x1b\x1b"] {
        let mut t = term(20, 5);
        t.advance(&big(head, b"\x07after"));
        assert_eq!(t.screen_text(), "after", "{head:?}");
    }
    // Half a CSI before the dropped OSC must not combine with what follows (ESC [ 2 J).
    let mut t = term(20, 5);
    t.advance(b"keep");
    t.advance(&big(b"\x1b[2", b"\x07Jafter"));
    assert_eq!(t.screen_text(), "keepJafter");
}
#[test]
fn title_stack_cannot_be_amplified() {
    // `vte` ignores some C0 bytes inside an OSC, so a padded head is still a title.
    let heads: [&[u8]; 6] = [
        b"2;",
        b"2\x01;",
        b"\x012;",
        b"0\x1f;",
        b"\x00\x002\x00;",
        b"1\x08;",
    ];
    for head in heads {
        let mut t = term(20, 5);
        t.advance(b"\x1b]2;real\x07");
        let mut s = b"\x1b]".to_vec();
        s.extend(head);
        s.extend(std::iter::repeat_n(b'x', 65_000));
        s.extend(b"\x07");
        s.extend(b"\x1b[22t".repeat(4_096));
        t.advance(&s);
        assert_eq!(t.title(), Some("real"), "head {head:?}");
    }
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

/// Deleting lines below the first row moves the view of the engine up, with nothing more in the
/// history: seen from the top of it, the view ended above the oldest line.
#[test]
fn a_view_at_the_top_of_the_history_stays_in_it() {
    let mut t = term(20, 6);
    for n in 0..10 {
        t.advance(format!("line {n}\r\n").as_bytes());
    }
    t.scroll(Scroll::Lines(1_000));
    assert_eq!(t.display_offset(), t.scrollback_len());
    t.advance(b"\x1b[3;1H\x1b[M\x1b[M\x1b[M");
    assert_eq!(t.display_offset(), t.scrollback_len());
    assert_eq!(t.first_visible_line(), 0);
    assert_eq!(t.page().lines[0].text, "line 0");
}

/// The engine never ends laying out again in one column a character that needs two.
#[test]
fn a_terminal_always_has_room_for_a_wide_character() {
    for start in [80, 1] {
        let mut t = term(start, 24);
        t.resize(GridSize::new(1, 24));
        assert_eq!(t.size().cols, 2, "one column would hang here");
        t.resize(GridSize::new(start, 24));
        t.advance("hola 漢 mundo 😀\r\n".repeat(40).as_bytes());
        for cols in [1, 0, 3, 1, 80] {
            t.resize(GridSize::new(cols, 24));
        }
        assert!(t.screen_text().contains('漢'));
    }
}

/// The end of the time of a synchronized update runs what it held, as any other output.
#[test]
fn a_view_stays_in_the_history_when_an_update_expires() {
    let mut t = term(20, 5);
    t.advance(b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8");
    t.scroll(Scroll::Lines(1_000));
    t.advance(b"\x1b[?2026h\x1b[3;1H\x1b[M\x1b[M");
    let end = t.sync_deadline().expect("an open update");
    t.flush_expired_sync(end);
    assert_eq!(t.display_offset(), t.scrollback_len());
    assert_eq!(t.page().lines[0].text, "1");
}

/// A character takes any number of marks over it, and the page is copied in every frame.
#[test]
fn a_page_has_a_few_marks_of_each_character() {
    let mut t = term(20, 5);
    t.advance(format!("e\u{301}x{}", "\u{301}".repeat(100_000)).as_bytes());
    let text = &t.page().lines[0].text;
    assert!(text.starts_with("e\u{301}x\u{301}"));
    assert!(text.chars().count() < 50, "{}", text.chars().count());
}
