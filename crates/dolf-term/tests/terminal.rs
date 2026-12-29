#![allow(clippy::assert_is_empty)]
use dolf_term::{ClipboardPolicy, GridSize, Terminal, TerminalConfig, TerminalEvent};
use proptest::prelude::*;
use std::time::Duration;

fn term(cols: u16, rows: u16) -> Terminal {
    Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default())
}

#[test]
fn osc0_sets_title_and_emits_event() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]0;hello\x07");
    assert_eq!(t.title(), Some("hello"));
    assert_eq!(
        t.take_events(),
        [TerminalEvent::TitleChanged("hello".into())]
    );
    assert!(t.take_events().is_empty());
}
#[test]
fn bell_emits_event() {
    let mut t = term(20, 5);
    t.advance(b"\x07");
    assert_eq!(t.take_events(), [TerminalEvent::Bell]);
}
#[test]
fn primary_device_attributes_are_answered() {
    let mut t = term(20, 5);
    t.advance(b"\x1b[c");
    assert!(t.take_pty_responses().starts_with(b"\x1b[?"));
}
#[test]
fn cursor_position_report_is_answered() {
    let mut t = term(20, 5);
    t.advance(b"ab\r\ncd\x1b[6n");
    assert_eq!(t.take_pty_responses(), b"\x1b[2;3R");
}
#[test]
fn resize_changes_size_and_keeps_text() {
    let mut t = term(20, 5);
    t.advance(b"keep");
    t.resize(GridSize::new(40, 10));
    assert_eq!(t.size(), GridSize::new(40, 10));
    assert_eq!(t.screen_text(), "keep");
}
#[test]
fn unterminated_sync_update_is_flushed_after_deadline() {
    let mut t = term(20, 5);
    t.advance(b"\x1b[?2026hhidden");
    assert_eq!(t.screen_text(), "");
    let d = t.sync_deadline().expect("deadline armed");
    t.flush_expired_sync(d + Duration::from_millis(1));
    assert_eq!(t.screen_text(), "hidden");
    assert!(t.sync_deadline().is_none());
}
#[test]
fn terminal_is_send() {
    fn s<T: Send>() {}
    s::<Terminal>();
}
proptest! { #[test] fn arbitrary_bytes_never_panic(chunks in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..512), 0..32)) {
    let mut t = term(40, 10); for c in &chunks { t.advance(c); } let _ = t.screen_text();
} }

#[test]
fn title_reset_clears_title() {
    let mut t = term(20, 5);
    // Push the (unset) title, set one, pop: the engine resets to the default title.
    t.advance(b"\x1b[22t\x1b]2;x\x07");
    assert_eq!(t.title(), Some("x"));
    assert_eq!(t.take_events(), [TerminalEvent::TitleChanged("x".into())]);
    t.advance(b"\x1b[23t");
    assert_eq!(t.title(), None);
    assert_eq!(t.take_events(), [TerminalEvent::TitleReset]);
}
#[test]
fn osc52_copy_emits_clipboard_store() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]52;c;aGk=\x07");
    assert_eq!(
        t.take_events(),
        [TerminalEvent::ClipboardStore("hi".into())]
    );
}
#[test]
fn osc52_disabled_emits_nothing() {
    let cfg = TerminalConfig {
        clipboard: ClipboardPolicy::Disabled,
        ..TerminalConfig::default()
    };
    let mut t = Terminal::new(GridSize::new(20, 5), &cfg);
    t.advance(b"\x1b]52;c;aGk=\x07");
    assert!(t.take_events().is_empty());
}
#[test]
fn osc52_read_is_never_answered() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]52;c;?\x07");
    assert!(t.take_events().is_empty());
    assert!(t.take_pty_responses().is_empty());
}
#[test]
fn default_background_query_is_answered_from_palette() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]11;?\x07");
    assert_eq!(t.take_pty_responses(), b"\x1b]11;rgb:0000/0000/0000\x07");
}
#[test]
fn overridden_color_is_reported() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]4;1;rgb:ff/80/00\x07\x1b]4;1;?\x07");
    assert_eq!(t.take_pty_responses(), b"\x1b]4;1;rgb:ffff/8080/0000\x07");
}
#[test]
fn text_area_size_query_uses_cell_pixels() {
    let mut t = term(20, 5);
    t.advance(b"\x1b[14t");
    assert_eq!(t.take_pty_responses(), b"\x1b[4;100;200t");
}

#[test]
fn color_query_reply_precedes_following_da1() {
    let mut t = term(20, 5);
    t.advance(b"\x1b]11;?\x07\x1b[c");
    let r = t.take_pty_responses();
    assert!(r.starts_with(b"\x1b]11;rgb:"), "{r:?}");
    let osc_end = r.iter().position(|&b| b == 0x07).expect("OSC terminator");
    assert!(r[osc_end + 1..].starts_with(b"\x1b[?"), "{r:?}");
}

#[test]
fn new_clamps_oversized_grid() {
    let t = term(65535, 65535);
    let s = t.size();
    assert_eq!((s.cols, s.rows), (dolf_term::MAX_COLS, dolf_term::MAX_ROWS));
    assert_eq!((s.cols, s.rows), (1000, 500));
}

#[test]
fn resize_clamps_to_valid_range() {
    let mut t = term(80, 24);
    t.resize(GridSize::new(0, 0));
    assert_eq!((t.size().cols, t.size().rows), (2, 1));
    t.resize(GridSize::new(65535, 65535));
    assert_eq!((t.size().cols, t.size().rows), (1000, 500));
}

#[test]
fn events_are_collapsed_per_batch() {
    let mut t = term(20, 5);
    let mut bytes = vec![0x07; 10_000];
    for i in 0..50 {
        bytes.extend_from_slice(format!("\x1b]2;title-{i}\x07").as_bytes());
    }
    bytes.extend_from_slice(b"\x1b]2;final\x07");
    for _ in 0..5 {
        bytes.extend_from_slice(b"\x1b]52;c;aGk=\x07");
    }
    bytes.extend_from_slice(b"\x1b]52;c;bGFzdA==\x07");
    t.advance(&bytes);
    let events = t.take_events();
    let count = |pred: fn(&TerminalEvent) -> bool| events.iter().filter(|e| pred(e)).count();
    assert!(
        count(|e| *e == TerminalEvent::Bell) <= 1,
        "{} bells",
        count(|e| *e == TerminalEvent::Bell)
    );
    let titles: Vec<_> = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                TerminalEvent::TitleChanged(_) | TerminalEvent::TitleReset
            )
        })
        .collect();
    assert_eq!(titles, [&TerminalEvent::TitleChanged("final".into())]);
    let clips: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, TerminalEvent::ClipboardStore(_)))
        .collect();
    assert!(clips.len() <= 1, "{} clipboard stores", clips.len());
    assert_eq!(
        clips.last(),
        Some(&&TerminalEvent::ClipboardStore("last".into()))
    );
    assert_eq!(t.title(), Some("final"));
}

#[test]
fn collapsed_title_reset_wins_over_earlier_change() {
    let mut t = term(20, 5);
    t.advance(b"\x1b[22t\x1b]2;x\x07\x1b[23t");
    assert_eq!(t.take_events(), [TerminalEvent::TitleReset]);
    assert_eq!(t.title(), None);
}
