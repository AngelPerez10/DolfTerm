//! When it speaks, and how much.

use super::*;

const FRAME: Duration = Duration::from_millis(16);

/// A screen of 20 rows after `lines` lines of output.
fn output(lines: u64) -> AccessText {
    let first = lines.saturating_sub(19);
    let rows: Vec<String> = (first..lines).map(|n| format!("output line {n}")).collect();
    let mut rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    rows.push("");
    shown(first, &rows, 0)
}

#[test]
fn a_screen_drawn_in_parts_is_heard_whole() {
    let full = &["one two", "three four", "> box", "ready"];
    // Erased in a frame and drawn in the next one.
    let steps = [shown(0, full, 0), shown(0, &[""], 0), shown(0, full, 0)];
    assert_eq!(timed(&steps, FRAME), []);
    // Cleared, which pushes the rows to the history, and drawn again.
    let steps = [shown(0, full, 0), shown(4, &[""], 0), shown(4, full, 0)];
    assert_eq!(timed(&steps, FRAME), []);
    let changed = &["one two", "three five", "> box", "ready"];
    let steps = [shown(0, full, 0), shown(4, &[""], 0), shown(4, changed, 0)];
    let said = timed(&steps, FRAME);
    assert_eq!(said, [(2, "latest: three five".to_owned())]);
}

#[test]
fn a_program_that_never_stops_is_heard_and_does_not_leave_the_voice_behind() {
    let steps: Vec<_> = (0..3_750).map(|n| output(2 * n)).collect();
    // A minute of it.
    let said = timed(&steps, FRAME);
    assert!(said.len() > 3, "{}", said.len());
    let chars: usize = said.iter().map(|(_, s)| s.chars().count()).sum();
    let minute = 60_000 / PER_CHAR.as_millis();
    let most = usize::try_from(minute).unwrap() + MAX_SAID_CHARS;
    assert!(chars < most, "{chars} characters");
    let (_, last) = said.last().unwrap();
    assert!(last.ends_with("output line 7497"), "{last}");
    assert!(last.chars().count() <= MAX_LATE_CHARS + "latest: ".len());
}

#[test]
fn a_key_is_not_kept_waiting_by_what_was_being_said() {
    let long = "word ".repeat(200);
    let mut steps = vec![shown(0, &["$ "], 0), shown(0, &["$ ", &long, "$ "], 0)];
    steps.push(after(1, shown(0, &["$ ", &long, "$ ls"], 0)));
    let said = timed(&steps, Duration::from_millis(200));
    assert_eq!(said.len(), 2);
    assert_eq!(said[1].1, "ls");
}

#[test]
fn a_long_text_keeps_its_end() {
    let row = "x".repeat(140);
    let mut rows = vec![row.as_str(); 45];
    rows[0] = "$ run";
    rows.push("ERROR: it failed");
    let said = heard(&[shown(0, &["$ run"], 0), shown(0, &rows, 0)]).remove(0);
    assert!(said.ends_with("\nERROR: it failed"));
    assert!(said.chars().count() <= MAX_SAID_CHARS);
    // From the beginning of a line.
    assert_eq!(said.lines().next().unwrap().len(), 140);
}

#[test]
fn a_pane_that_grows_does_not_read_the_history() {
    let rows: Vec<String> = (0..15).map(|n| format!("old line {n}")).collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let steps = [
        shown(10, &rows[10..], 0),
        shown(0, &rows, 0),
        shown(10, &rows[10..], 0),
    ];
    assert_eq!(heard(&steps), ["", ""]);
}

#[test]
fn keys_that_never_show_hide_nothing_for_long() {
    // An agent on the whole screen, with the cursor hidden.
    let row = |s: &str, typed| {
        let mut t = hidden(text(0, &[s, "x"]));
        (t.typed, t.keys) = (typed, typed);
        t
    };
    let steps = [
        row("\u{25cf} I", 0),
        row("\u{25cf} I", 30),
        row("\u{25cf} I read the whole file", 30),
        row("\u{25cf} I read the whole file and found a bug", 30),
    ];
    let said = timed(&steps, Duration::from_secs(3));
    let said: Vec<&str> = said.iter().map(|(_, s)| s.as_str()).collect();
    assert_eq!(
        said,
        [" read the whole file", " and found a bug"].map(str::trim)
    );
    // After a password, in its line.
    let steps = [
        shown(0, &["Password: "], 0),
        shown(0, &["Password: "], 12),
        shown(0, &["Password: wrong"], 12),
    ];
    assert_eq!(timed(&steps, Duration::from_secs(1))[0].1, "wrong");
}

#[test]
fn what_is_typed_and_shows_late_is_not_said() {
    let steps = [
        shown(0, &["$ "], 0),
        shown(0, &["$ "], 2),
        shown(0, &["$ l"], 2),
        shown(0, &["$ ls"], 2),
    ];
    assert_eq!(timed(&steps, Duration::from_millis(100)), []);
}

#[test]
fn what_came_while_the_history_showed_is_said_at_its_end() {
    let shell = shown(0, &["$ run", "one"], 0);
    let mut history = shown(0, &["old"], 0);
    history.live = false;
    let back = shown(0, &["$ run", "one", "ERROR"], 0);
    assert_eq!(heard(&[shell, history, back]), ["", "ERROR"]);
}

#[test]
fn what_a_full_screen_program_leaves_is_said() {
    let shell = shown(0, &["$ agent", ""], 0);
    let mut agent = shown(0, &["Hello"], 0);
    agent.alternate = true;
    let back = shown(0, &["$ agent", "Go on with agent -r 7", "$ "], 0);
    assert_eq!(
        heard(&[shell, agent, back]),
        ["Hello", "Go on with agent -r 7"]
    );
}

#[test]
fn the_first_text_of_a_session_is_said() {
    let mut none = hidden(text(0, &[]));
    none.columns = 0;
    assert_eq!(heard(&[none, shown(0, &["Welcome"], 0)]), ["Welcome"]);
}

#[test]
fn whatever_shows_it_ends_and_sleeps() {
    let words = [
        "$ ",
        "ok",
        "ok 1",
        "ok 22",
        "[x] a",
        "[ ] a",
        "\u{276f} b",
        "  b",
        "\u{65e5}\u{672c}",
        "",
    ];
    let mut seed = 7_usize;
    let mut next = |most: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % most
    };
    let (mut first, mut keys) = (0, 0);
    let steps: Vec<AccessText> = (0..3_000)
        .map(|_| {
            first += next(3) as u64;
            keys += next(2) as u64;
            let rows: Vec<&str> = (0..next(7)).map(|_| words[next(words.len())]).collect();
            let mut t = shown(first, &rows, keys);
            t.alternate = next(9) == 0;
            t.live = next(9) != 0;
            if next(3) == 0 { hidden(t) } else { t }
        })
        .collect();
    // `timed` goes on until there is nothing due.
    for every in [16, 700] {
        assert_ne!(timed(&steps, Duration::from_millis(every)), []);
    }
}

/// `cls`, and the same text with an empty line at its end.
#[test]
fn a_screen_written_again_after_an_empty_line_is_not_repeated() {
    let rows = ["one two", "three four", "five six", ""];
    let steps = [shown(0, &rows, 0), shown(3, &rows, 0)];
    assert_eq!(heard(&steps), [""]);
    // Something else is new, and what was already in its last line is not.
    let steps = [
        shown(0, &["a", "b", "Copying"], 0),
        shown(2, &["Copying... done", "c"], 0),
    ];
    assert_eq!(heard(&steps), ["... done\nc"]);
}

#[test]
fn the_end_of_a_very_long_line_is_not_lost() {
    let long = format!("{}END", "x".repeat(MAX_SAID_CHARS));
    let said = heard(&[shown(0, &["$"], 0), shown(0, &["$", &long, "done"], 0)]).remove(0);
    assert!(said.contains("END"), "{said}");
    assert!(said.chars().count() <= MAX_SAID_CHARS);
}

/// Figures that stopped do not make it look at a screen that is half drawn.
#[test]
fn half_of_a_drawing_is_not_heard_because_some_figures_stopped() {
    let row = |n, rest: &str| shown(0, &[&format!("tests: {n} failed"), rest], 0);
    let start = Instant::now();
    let mut speaker = Speaker::default();
    speaker.see(&tree(&row(0, "x"), AccessFocus::Has), start);
    speaker.see(&tree(&row(7, "x"), AccessFocus::Has), start);
    let first = speaker.due().unwrap();
    assert!(speaker.speak(first).is_none());
    // The figures stop just after a drawing begins.
    let settled = speaker.due().unwrap();
    let began = settled.checked_sub(Duration::from_millis(1)).unwrap();
    speaker.see(&tree(&row(7, "half"), AccessFocus::Has), began);
    assert_eq!(speaker.due(), Some(began + QUIET));
}

#[test]
fn what_is_typed_in_a_box_is_not_taken_for_the_output_above_it() {
    let row = |out: &str, input: &str, typed| {
        let mut t = hidden(text(0, &[out, input]));
        (t.typed, t.keys) = (typed, typed);
        t
    };
    let steps = [row("Result:", "$", 0), row("Result: ok", "$ ls", 3)];
    assert_eq!(heard(&steps), ["ok"]);
}

/// The program counts what is typed, or has a clock, under the box.
#[test]
fn what_is_typed_over_a_counter_is_not_said() {
    let row = |input: &str, n: u64| {
        let mut t = hidden(text(0, &[input, &format!("{n} chars")]));
        (t.typed, t.keys) = (n, n);
        t
    };
    let steps = [row("$ a", 1), row("$ ab", 2), row("$ abc", 3)];
    assert_eq!(timed(&steps, Duration::from_millis(300)).len(), 1);
    assert_eq!(heard(&steps)[0], "latest: 2 chars");
}

#[test]
fn the_same_line_many_times_is_output_and_not_a_screen() {
    let rows = ["ok", "ok", "ok", ""];
    let steps = [shown(0, &rows, 0), shown(3, &rows, 0)];
    assert_eq!(heard(&steps), ["ok\nok\nok"]);
}

#[test]
fn figures_that_change_as_they_were_to_be_said_are_said_once() {
    let row = |n| shown(0, &[&format!("Items: {n}"), "x"], 0);
    let start = Instant::now();
    let mut speaker = Speaker::default();
    let mut said = Vec::new();
    let see = |speaker: &mut Speaker, n, at| {
        speaker.see(&tree(&row(n), AccessFocus::Has), start + at);
    };
    see(&mut speaker, 0, Duration::ZERO);
    see(&mut speaker, 1, Duration::ZERO);
    assert!(speaker.speak(start + QUIET).is_none());
    see(&mut speaker, 12, SETTLED);
    while let Some(due) = speaker.due() {
        said.extend(speaker.speak(due).map(|s| s.text));
    }
    assert_eq!(said, ["Items: 12"]);
}
