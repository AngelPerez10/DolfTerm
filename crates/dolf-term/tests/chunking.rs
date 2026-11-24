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
        // `vte` itself mis-handles a boundary inside a UTF-8 sequence (independent of the guard),
        // so cut only after ASCII bytes.
        let mut points: Vec<usize> = cuts
            .iter()
            .map(|i| i.index(input.len() + 1))
            .filter(|&p| p == 0 || p == input.len() || input[p - 1] < 0x80)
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
