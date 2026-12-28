//! What a program that died leaves behind for the next one in the same terminal.

#![allow(clippy::unwrap_used)]

use dolf_term::{CursorPos, GridSize, MouseTracking, Terminal, TerminalConfig, TerminalEvent};

const LEFT_ON: &[u8] = b"\x1b[?9001h\x1b[?1;1000;1003;1004;1006;2004h\x1b=\x1b[4h\x1b[?25l\
    \x1b]0;agent\x07\x1b[31mwords on the screen";

fn after(program: &[u8]) -> Terminal {
    let mut t = Terminal::new(GridSize::new(40, 5), &TerminalConfig::default());
    t.advance(program);
    let _ = t.take_events();
    t.change_program();
    t
}

#[test]
fn only_the_modes_and_the_title_go() {
    let mut t = after(LEFT_ON);
    let keys = t.input_modes();
    assert!(!keys.bracketed_paste && !keys.app_cursor && !keys.app_keypad);
    let mouse = t.mouse_modes();
    assert_eq!(mouse.tracking, MouseTracking::Off);
    assert!(!mouse.focus_events);
    assert_eq!(t.title().unwrap_or_default(), "");
    let title = |e: &TerminalEvent| {
        matches!(e, TerminalEvent::TitleReset)
            || matches!(e, TerminalEvent::TitleChanged(t) if t.is_empty())
    };
    assert!(t.take_events().iter().any(title));
    // The console asked for this one.
    assert!(t.win32_input_mode());
    assert_eq!(t.screen_text().trim_end(), "words on the screen");
    assert_eq!(t.cursor(), CursorPos { row: 0, col: 19 });
    assert_eq!(t.take_pty_responses(), []);
    // The next one writes after it, with nothing inserted.
    t.advance(b"\rWORDS");
    assert_eq!(t.screen_text().trim_end(), "WORDS on the screen");
}

/// It can die in the middle of anything.
#[test]
fn a_sequence_cut_short_does_not_swallow_the_next_program() {
    for cut in [
        "\x1b",
        "\x1b[",
        "\x1b[?20",
        "\x1b]",
        "\x1b]0;half a title",
        "\x1b]52;c;aGVs",
        "\x1b]9;4;3",
        "\x1bP1$r",
        "\x1b[?2026h",
        "\u{1b}]8;;http://x",
    ] {
        let mut t = after(format!("\x1b[?2004h{cut}").as_bytes());
        assert!(!t.input_modes().bracketed_paste, "{cut:?}");
        t.advance(b"shell>");
        assert_eq!(t.screen_text().trim_end(), "shell>", "{cut:?}");
        assert!(t.sync_deadline().is_none(), "{cut:?}");
    }
}
