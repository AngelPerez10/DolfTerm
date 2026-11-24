//! Chunking must not change what the terminal does with a stream (the PTY delivers arbitrary
//! slices), including across the OSC guard's states.
use dolf_term::{GridSize, Terminal, TerminalConfig, TerminalEvent};
use proptest::prelude::*;

type Snapshot = (String, Option<String>, Vec<u8>, Vec<TerminalEvent>);

fn run(chunks: &[&[u8]]) -> Snapshot {
    let mut t = Terminal::new(GridSize::new(20, 5), &TerminalConfig::default());
    for c in chunks {
        t.advance(c);
    }
    (
        t.screen_text(),
        t.title().map(str::to_owned),
        t.take_pty_responses(),
        t.take_events(),
    )
}

fn byte() -> impl Strategy<Value = u8> {
    prop_oneof![
        proptest::sample::select(vec![
            0x1b, b']', 0x07, 0x18, 0x1a, b'\\', b'P', b'_', b'[', b'0', b'1', b'2', b';', b'c',
            b'6', b'n', b'?', b'x', b'a', 0x00, 0x0d, 0x0a, 0x7f, 0x80, 0xc3, 0xff, b' ', b'X',
        ]),
        any::<u8>(),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_500))]

    #[test]
    fn chunking_does_not_change_the_outcome(
        input in proptest::collection::vec(byte(), 0..100),
        cuts in proptest::collection::vec(any::<prop::sample::Index>(), 0..6),
    ) {
        // Cut anywhere, inside UTF-8 sequences and invalid bytes included: the guard hands the
        // parser whole sequences, so the outcome must not depend on the chunking.
        let mut points: Vec<usize> = cuts
            .iter()
            .map(|i| i.index(input.len() + 1))

            .collect();
        points.sort_unstable();
        points.dedup();
        let mut chunks: Vec<&[u8]> = Vec::new();
        let mut start = 0;
        for p in points {
            chunks.push(&input[start..p]);
            start = p;
        }
        chunks.push(&input[start..]);
        prop_assert_eq!(run(&chunks), run(&[&input]));
    }
}

#[test]
fn valid_utf8_split_at_every_offset_matches_whole() {
    let text = "日本ñ🚀 é é\r\nñañ ñoñería x".as_bytes();
    let whole = run(&[text]);
    assert!(whole.0.contains("ñoñería"), "{:?}", whole.0);
    for k in 0..=text.len() {
        let (a, b) = text.split_at(k);
        assert_eq!(run(&[a, b]), whole, "split at {k}");
    }
    let bytewise: Vec<&[u8]> = text.chunks(1).collect();
    assert_eq!(run(&bytewise), whole);
}

fn valid_utf8() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(
        proptest::sample::select(vec![
            "é", "ñ", "日", "🚀", "\u{80}", "\u{9b}", "\u{a0}", "\x1b", "]", "[", "P", "_", "\\",
            "\x07", "\x18", "\x1a", "0", "2", ";", "c", "6", "n", "x", "a", "\r\n", "\x7f", " ",
        ]),
        0..40,
    )
    .prop_map(|v| v.concat().into_bytes())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_500))]

    /// Valid UTF-8 may be cut at ANY byte offset (the PTY delivers arbitrary slices).
    #[test]
    fn valid_utf8_chunking_at_any_offset_does_not_change_the_outcome(
        input in valid_utf8(),
        cuts in proptest::collection::vec(any::<prop::sample::Index>(), 0..8),
    ) {
        let mut points: Vec<usize> = cuts.iter().map(|i| i.index(input.len() + 1)).collect();
        points.sort_unstable();
        points.dedup();
        let mut chunks: Vec<&[u8]> = Vec::new();
        let mut start = 0;
        for p in points {
            chunks.push(&input[start..p]);
            start = p;
        }
        chunks.push(&input[start..]);
        prop_assert_eq!(run(&chunks), run(&[&input]));
    }
}
