//! OSC 9;4 (`ConEmu` / Windows Terminal progress): parsing, validation and per-batch coalescing.

use dolf_term::{GridSize, Progress, ProgressReport, Terminal, TerminalConfig, TerminalEvent};

fn term() -> Terminal {
    Terminal::new(GridSize::new(20, 5), &TerminalConfig::default())
}

fn reports(t: &mut Terminal) -> Vec<ProgressReport> {
    t.take_events()
        .into_iter()
        .filter_map(|e| match e {
            TerminalEvent::Progress(p) => Some(p),
            _ => None,
        })
        .collect()
}

/// The latest progress of each report.
fn progress_events(t: &mut Terminal) -> Vec<Progress> {
    reports(t).into_iter().map(|r| r.last).collect()
}

#[test]
fn osc_9_4_states_are_parsed() {
    let cases: [(&[u8], Progress); 7] = [
        (b"\x1b]9;4;1;50\x07", Progress::Normal(50)),
        (b"\x1b]9;4;3\x07", Progress::Indeterminate),
        (b"\x1b]9;4;0\x07", Progress::Clear),
        (b"\x1b]9;4;2;10\x1b\\", Progress::Error(10)),
        (b"\x1b]9;4;4;100\x07", Progress::Warning(100)),
        (b"\x1b]9;4;1\x07", Progress::Normal(0)),
        (b"\x1b]9;4;3;0\x1b\\", Progress::Indeterminate),
    ];
    for (input, expected) in cases {
        let mut t = term();
        t.advance(input);
        assert_eq!(progress_events(&mut t), [expected], "{input:?}");
        assert_eq!(t.screen_text(), "", "{input:?}");
    }
}

#[test]
fn invalid_osc_9_4_is_dropped() {
    for input in [
        &b"\x1b]9;4;5;1\x07"[..],
        b"\x1b]9;4;1;101\x07",
        b"\x1b]9;4;1;x\x07",
        b"\x1b]9;4;1;2;3\x07",
        b"\x1b]9;5;1\x07",
        b"\x1b]9;4\x07",
        b"\x1b]9;4;\x07",
        b"\x1b]9;4;x\x07",
        b"\x1b]9;4;1;-1\x07",
        b"\x1b]9;4;1;50\x18",
        b"\x1b]9;4;1;50\x1a",
    ] {
        let mut t = term();
        t.advance(b"ab");
        t.advance(input);
        assert_eq!(progress_events(&mut t), [], "{input:?}");
        assert_eq!(t.screen_text(), "ab", "{input:?}");
        assert_eq!(t.cursor().col, 2, "{input:?}");
    }
}

#[test]
fn last_progress_of_a_batch_wins() {
    let mut t = term();
    t.advance(b"\x1b]9;4;1;10\x07\x1b]9;4;1;20\x07\x1b]9;4;0\x07");
    assert_eq!(progress_events(&mut t), [Progress::Clear]);
    assert_eq!(progress_events(&mut t), []);
}

#[test]
fn a_run_that_ends_in_the_same_batch_is_reported_as_worked() {
    let worked = |last| ProgressReport { last, worked: true };
    let mut t = term();
    // In one read.
    t.advance(b"\x1b]9;4;3\x07\x1b]9;4;0\x07");
    assert_eq!(reports(&mut t), [worked(Progress::Clear)]);
    // In two reads of one batch.
    t.advance(b"\x1b]9;4;1;5\x07");
    t.advance(b"\x1b]9;4;2;5\x1b\\");
    assert_eq!(reports(&mut t), [worked(Progress::Error(5))]);
    // A reset on its own did no work.
    t.advance(b"\x1b]9;4;0\x07");
    assert_eq!(
        reports(&mut t),
        [ProgressReport {
            last: Progress::Clear,
            worked: false
        }]
    );
}

#[test]
fn osc_9_4_split_across_reads_is_parsed() {
    let mut t = term();
    t.advance(b"\x1b]9;");
    t.advance(b"4;1;5");
    t.advance(b"0\x1b");
    assert_eq!(progress_events(&mut t), []);
    t.advance(b"\\x");
    assert_eq!(progress_events(&mut t), [Progress::Normal(50)]);
    assert_eq!(t.screen_text(), "x");
}

#[test]
fn osc_9_4_after_an_escape_already_delivered_is_parsed() {
    // ESC then a C0 byte: the guard delivers the ESC (the parser stays in Escape), so the OSC
    // is buffered from its `]` alone.
    let mut t = term();
    t.advance(b"ab\x1b\x05]9;4;1;50\x07cd");
    assert_eq!(progress_events(&mut t), [Progress::Normal(50)]);
    assert_eq!(t.screen_text(), "abcd");
}

#[test]
fn osc_9_4_does_not_disturb_an_interrupted_sequence() {
    // `ESC ]` aborts a half CSI in the parser; dropping the OSC must not let the CSI resume.
    let mut t = term();
    t.advance(b"abc\x1b[2\x1b]9;4;1;5\x07J");
    assert_eq!(progress_events(&mut t), [Progress::Normal(5)]);
    assert_eq!(t.screen_text(), "abcJ");
}

#[test]
fn long_osc_9_4_is_dropped() {
    let mut t = term();
    let mut input = b"\x1b]9;4;1;".to_vec();
    input.extend(std::iter::repeat_n(b'0', 100));
    input.extend(b"5\x07ok");
    t.advance(&input);
    assert_eq!(progress_events(&mut t), []);
    assert_eq!(t.screen_text(), "ok");
}
