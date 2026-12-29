//! What a line that changes says: the option of a menu, a command of the history, a counter.

use super::*;

/// An agent's menu, with `chosen` marked.
fn menu(chosen: usize) -> AccessText {
    let option = |n: usize, name| {
        let mark = if n == chosen { '\u{276f}' } else { ' ' };
        format!("{mark} {}. {name}", n + 1)
    };
    let rows = [option(0, "Yes"), option(1, "No, and tell it why")];
    hidden(text(0, &["Run it?", &rows[0], &rows[1]]))
}

#[test]
fn the_option_that_is_marked_is_said() {
    let steps = [menu(0), after(1, menu(1)), after(2, menu(0))];
    let said = [
        "latest: \u{276f} 2. No, and tell it why",
        "latest: \u{276f} 1. Yes",
    ];
    assert_eq!(heard(&steps), said);
    let radio = |a, b| hidden(text(0, &[a, b]));
    let steps = [
        radio("(*) npm", "( ) pnpm"),
        after(1, radio("( ) npm", "(*) pnpm")),
    ];
    assert_eq!(heard(&steps), ["latest: (*) pnpm"]);
}

#[test]
fn a_box_that_is_ticked_or_not_is_said() {
    let row = |mark| hidden(text(0, &["Add:", &format!("[{mark}] lint")]));
    // The space that ticks it is a character that never shows.
    let typed = |typed, mut t: AccessText| {
        (t.typed, t.keys) = (typed, typed);
        t
    };
    let steps = [row(' '), typed(1, row('x')), typed(2, row(' '))];
    assert_eq!(heard(&steps), ["latest: [x] lint", "latest: [ ] lint"]);
}

#[test]
fn a_spinner_says_nothing_even_if_it_looks_like_a_mark() {
    let row = |mark| shown(0, &[&format!("{mark} Thinking"), "x"], 0);
    let steps = [
        row('\u{2733}'),
        row('\u{2736}'),
        row('*'),
        row(' '),
        row('*'),
    ];
    assert_eq!(heard(&steps), [""; 4]);
}

#[test]
fn another_command_of_the_history_is_said() {
    let steps = [
        shown(0, &["$ kill 123"], 0),
        after(1, shown(0, &["$ kill 456"], 0)),
        after(2, shown(0, &["$ git status"], 0)),
        after(3, shown(0, &["$ git"], 0)),
        // Erased with a key for each character.
        after(4, shown(0, &["$ gi"], 0)),
        after(5, shown(0, &["$ "], 0)),
    ];
    let said = [
        "latest: $ kill 456",
        "latest: $ git status",
        "latest: $ git",
        "",
        "",
    ];
    assert_eq!(heard(&steps), said);
}

#[test]
fn figures_are_said_when_they_stop() {
    let row = |n: u32| shown(0, &[&format!("tests: {n} failed"), "x"], 0);
    assert_eq!(heard(&[row(0), row(7)]), ["latest: tests: 7 failed"]);
    let steps: Vec<_> = (0..20).map(row).collect();
    let said = timed(&steps, Duration::from_secs(1));
    assert_eq!(said, [(19, "latest: tests: 19 failed".to_owned())]);
    // A figure that grows is not its last digit.
    let row = |n: u32| shown(0, &[&format!("Files: {n}"), "x"], 0);
    let steps: Vec<_> = [5, 53, 532].map(row).into();
    let said = timed(&steps, Duration::from_millis(500));
    assert_eq!(said, [(2, "latest: Files: 532".to_owned())]);
}

#[test]
fn a_status_pushed_down_by_the_output_is_not_said_with_each_line() {
    let step = |n: usize| {
        let mut rows: Vec<String> = (0..n).map(|l| format!("line {l}")).collect();
        rows.push(format!("\u{2733} Thinking\u{2026} ({n}s)"));
        rows.push("> ".into());
        shown(0, &rows.iter().map(String::as_str).collect::<Vec<_>>(), 0)
    };
    let steps: Vec<_> = (1..5).map(step).collect();
    let said = timed(&steps, Duration::from_secs(1));
    let said: Vec<&str> = said.iter().map(|(_, s)| s.as_str()).collect();
    let status = "latest: \u{2733} Thinking\u{2026} (4s)";
    assert_eq!(said, ["line 1", "line 2", "line 3", status]);
    // As cargo does, which also changes what it is building.
    let steps = [
        shown(0, &["Compiling syn", "Building [=> ] 2/30: syn, quote"], 0),
        shown(
            0,
            &[
                "Compiling syn",
                "Compiling serde",
                "Building [==> ] 3/30: serde",
            ],
            0,
        ),
    ];
    let said = timed(&steps, Duration::from_millis(500));
    assert_eq!(said[0].1, "Compiling serde");
}

#[test]
fn a_picture_is_said_and_a_drawing_is_not() {
    let steps = [
        shown(0, &["$ test"], 0),
        shown(
            0,
            &["$ test", "\u{2705}", "\u{2500}\u{2500}", "\u{274c}", "$ "],
            0,
        ),
    ];
    assert_eq!(heard(&steps), ["\u{2705}\n\u{274c}"]);
}

#[test]
fn other_marks_of_a_menu_are_marks_too() {
    let rows = |a: &str, b: &str| hidden(text(0, &[a, b]));
    for (on, off) in [
        ("\u{bb}", " "),
        ("->", "  "),
        ("\u{279c}", " "),
        ("\u{276f}\u{25c9}", " \u{25ef}"),
    ] {
        let menu = |npm, pnpm| rows(&format!("{npm} npm"), &format!("{pnpm} pnpm"));
        let steps = [menu(on, off), after(1, menu(off, on))];
        let said = heard(&steps).remove(0);
        assert!(
            said.starts_with("latest: ") && said.ends_with(" pnpm"),
            "{on}: {said}"
        );
        assert!(!said.contains('\n'), "{on}: {said}");
    }
}

/// The program sees the key, and draws the menu again a moment later.
#[test]
fn a_menu_that_answers_late_is_said() {
    let steps = [menu(0), after(1, menu(0)), after(1, menu(1))];
    let said = timed(&steps, Duration::from_millis(200));
    let option = "latest: \u{276f} 2. No, and tell it why";
    assert_eq!(said, [(2, option.to_owned())]);
}

#[test]
fn a_test_that_fails_now_is_said() {
    let row = |mark| shown(0, &[&format!("{mark} login"), "x"], 0);
    let steps = [row('\u{2713}'), row('\u{2717}')];
    assert_eq!(heard(&steps), ["latest: \u{2717} login"]);
}

/// Two lines that begin with the same word are not the same status.
#[test]
fn an_error_like_the_one_above_is_said() {
    let steps = [
        shown(0, &["ERROR disk full", "x"], 0),
        shown(0, &["one", "ERROR lost data", "x"], 0),
    ];
    let said = timed(&steps, Duration::from_millis(200));
    assert!(said[0].1.contains("ERROR lost data"), "{said:?}");
    let page = |rows: &[&str]| {
        let mut t = shown(0, rows, 0);
        t.alternate = true;
        t
    };
    let steps = [
        page(&["ERROR 1 disk full", "x"]),
        page(&["one", "ERROR 2 lost data", "x"]),
    ];
    assert!(heard(&steps)[0].contains("ERROR 2 lost data"));
}

#[test]
fn figures_that_stopped_are_said_wherever_the_line_is() {
    let row = |first, n| shown(first, &["Report", &format!("tests: {n} failed"), "x"], 0);
    // Written again under other numbers, with the same figures.
    let steps = [row(0, 0), row(0, 7), row(3, 7)];
    let said = timed(&steps, Duration::from_millis(500));
    assert_eq!(said, [(2, "latest: tests: 7 failed".to_owned())]);
    // The line goes on after them.
    let steps = [
        shown(0, &["tests: 0", "x"], 0),
        shown(0, &["tests: 7", "x"], 0),
        shown(0, &["tests: 7 failed", "x"], 0),
    ];
    let said = timed(&steps, Duration::from_millis(500));
    assert_eq!(said.last().unwrap().1, "latest: tests: 7 failed");
}

/// Each frame of a spinner made of pictures is another picture.
#[test]
fn a_spinner_of_pictures_says_nothing() {
    let row = |mark| shown(0, &[&format!("{mark} Loading"), "x"], 0);
    let steps = ['\u{1f311}', '\u{1f312}', '\u{1f313}', '\u{1f314}'].map(row);
    assert_eq!(heard(&steps), [""; 3]);
}

/// The guide of a block of code, or the edge of a panel, comes and goes with the cursor.
#[test]
fn a_line_drawn_beside_a_text_does_not_mark_it() {
    let rows = |mark| {
        let rows = ["one", "two"].map(|name| format!("{mark} {name}"));
        hidden(text(0, &[&rows[0], &rows[1]]))
    };
    let steps = [rows(' '), after(1, rows('\u{2502}')), after(2, rows(' '))];
    assert_eq!(heard(&steps), ["", ""]);
}

/// Arrows that only move the cursor erased nothing.
#[test]
fn a_command_cut_from_the_one_before_is_said_after_many_keys() {
    let long = shown(0, &["$ git log --oneline --graph"], 0);
    let mut steps = vec![long.clone()];
    steps.extend((1..20).map(|keys| after(keys, long.clone())));
    steps.push(after(20, shown(0, &["$ git log"], 0)));
    for every in [100, 700] {
        let said = timed(&steps, Duration::from_millis(every));
        assert_eq!(said.last().unwrap().1, "latest: $ git log", "{every} ms");
    }
}
