use super::super::text::tests::text;
use super::super::text::{AccessSpot, AccessText};
use super::super::tree::{AccessNode, AccessRole};
use super::*;

mod menus;
mod pace;

fn tree(text: &AccessText, focus: AccessFocus) -> Tree {
    Tree::new(vec![AccessNode {
        focus,
        text: Some(std::sync::Arc::new(text.clone())),
        ..AccessNode::new(AccessId(1), AccessRole::Terminal, "terminal", "shell")
    }])
}

/// `rows` from the number `first`, with the cursor after the last one, over a blank, and after
/// `typed` keys.
fn shown(first: u64, rows: &[&str], typed: u64) -> AccessText {
    let mut rows: Vec<String> = rows.iter().map(|&row| row.to_owned()).collect();
    if let Some(last) = rows.last_mut() {
        last.push(' ');
    }
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let mut t = text(first, &rows);
    t.cursor = t.lines.last().map(|l| AccessSpot {
        line: l.number,
        col: l.end - 1,
    });
    (t.typed, t.keys) = (typed, typed);
    t
}

/// The same, after `keys` that type nothing: an arrow, Enter.
fn after(keys: u64, mut t: AccessText) -> AccessText {
    t.keys += keys;
    t
}

/// The same, with the cursor hidden.
fn hidden(mut t: AccessText) -> AccessText {
    t.cursor = None;
    t
}

fn put(said: Spoken) -> String {
    if said.only_latest {
        format!("latest: {}", said.text)
    } else {
        said.text
    }
}

/// What is said when each of `steps` shows `every` so long: at the end, all that is left. Each
/// time with the step that showed then.
fn timed(steps: &[AccessText], every: Duration) -> Vec<(usize, String)> {
    let start = Instant::now();
    let mut speaker = Speaker::default();
    let mut said = Vec::new();
    for (n, t) in steps.iter().enumerate() {
        let now = start + every * u32::try_from(n).unwrap();
        speaker.see(&tree(t, AccessFocus::Has), now);
        while let Some(due) = speaker.due() {
            if due > now + every && n + 1 < steps.len() {
                break;
            }
            said.extend(speaker.speak(due.max(now)).map(|s| (n, put(s))));
        }
    }
    said
}

/// What is said while the screen goes through `steps`, slowly: all that each one has to say.
fn heard(steps: &[AccessText]) -> Vec<String> {
    let mut all = vec![String::new(); steps.len() - 1];
    for (n, said) in timed(steps, Duration::from_secs(1_000)) {
        let step = &mut all[n - 1];
        if !step.is_empty() {
            step.push_str(" | ");
        }
        step.push_str(&said);
    }
    all
}

#[test]
fn the_output_is_said_and_what_is_typed_is_not() {
    let steps = [
        shown(0, &["C:\\> "], 0),
        shown(0, &["C:\\> d"], 1),
        shown(0, &["C:\\> dir"], 3),
        // Enter, and the output with the prompt again.
        shown(0, &["C:\\> dir", "one.txt", "", "C:\\> "], 3),
        // The last key shows up with the output.
        shown(0, &["C:\\> dir", "one.txt", "", "C:\\> x"], 4),
        shown(0, &["C:\\> dir", "one.txt", "", "C:\\> xy", "not found"], 5),
    ];
    let said = ["", "", "one.txt\nC:\\>", "", "not found"];
    assert_eq!(heard(&steps), said);
}

#[test]
fn a_line_says_what_it_gains() {
    let steps = [
        shown(0, &["Copying"], 0),
        shown(0, &["Copying... done"], 0),
        // A question, with no line after it.
        shown(0, &["Copying... done", "Again? (y/n) "], 0),
        // The rest of a name that Tab completes, after a letter of the user.
        shown(0, &["Copying... done", "Again? (y/n) yes"], 1),
    ];
    // Its first character makes up for the letter.
    let said = ["... done", "Again? (y/n)", "es"];
    assert_eq!(heard(&steps), said);
}

#[test]
fn what_was_typed_and_never_showed_does_not_hide_what_comes_later() {
    let steps = [
        shown(0, &["Password: "], 0),
        shown(0, &["Password: "], 12),
        shown(0, &["Password: ", "Welcome"], 12),
        shown(0, &["Password: ", "Welcome back"], 12),
    ];
    assert_eq!(heard(&steps), ["", "Welcome", "back"]);
}

#[test]
fn erasing_and_typing_in_the_middle_say_nothing() {
    let steps = [
        shown(0, &["> one two"], 0),
        after(1, shown(0, &["> one tw"], 0)),
        after(1, shown(0, &["> one, tw"], 1)),
        // In the box of an agent, a letter takes the place of a blank.
        shown(0, &["\u{2502} a   \u{2502}"], 1),
        shown(0, &["\u{2502} ab  \u{2502}"], 2),
    ];
    let said = heard(&steps);
    assert_eq!(said[..2], ["", ""]);
    assert_eq!(said[3], "");
}

#[test]
fn lines_that_scroll_are_said_once_even_if_they_repeat() {
    let steps = [
        shown(0, &["$ run", "ok", "ok", "$ "], 0),
        shown(3, &["$ run", "ok", "ok", "$ "], 3),
    ];
    assert_eq!(heard(&steps), ["ok\nok"]);
}

#[test]
fn what_an_agent_writes_above_its_box_is_said_without_the_box() {
    let (top, bottom) = (
        "\u{256d}\u{2500}\u{2500}\u{256e}",
        "\u{2570}\u{2500}\u{2500}\u{256f}",
    );
    let input = "\u{2502} > Ask \u{2502}";
    let steps = [
        shown(0, &["Hello", top, input, bottom, "ready"], 0),
        shown(
            0,
            &[
                "Hello",
                "I read it.",
                "Two bugs.",
                top,
                input,
                bottom,
                "ready",
            ],
            0,
        ),
    ];
    assert_eq!(heard(&steps), ["I read it.\nTwo bugs."]);
}

#[test]
fn of_a_status_that_is_replaced_only_the_last_one_counts() {
    let steps = [
        shown(0, &["\u{280b} Reading 10%", "x"], 0),
        shown(0, &["\u{2819} Reading 20%", "x"], 0),
        shown(0, &["\u{2839} Writing 5%", "x"], 0),
        shown(0, &["Done", "x"], 0),
    ];
    assert_eq!(
        heard(&steps),
        ["latest: Reading 20%", "latest: Writing 5%", "latest: Done"]
    );
}

#[test]
fn a_long_line_is_said_in_one_piece() {
    let steps = [
        shown(0, &["$ "], 0),
        shown(0, &["$ ", "one long >", "line", "two"], 0),
    ];
    assert_eq!(heard(&steps), ["one long line\ntwo"]);
}

#[test]
fn when_lines_went_by_unseen_only_the_latest_matter() {
    let steps = [shown(0, &["a", "b"], 0), shown(50, &["c", "d"], 0)];
    assert_eq!(heard(&steps), ["latest: c\nd"]);
    let long = "word ".repeat(1_000);
    let steps = [shown(0, &["a"], 0), shown(0, &["a", &long], 0)];
    let said = heard(&steps).remove(0);
    assert_eq!(said.chars().count(), MAX_SAID_CHARS);
}

#[test]
fn what_is_not_new_is_not_said() {
    let shell = shown(0, &["$ vim", ""], 0);
    let mut vim = shown(0, &["the file", "~"], 0);
    vim.alternate = true;
    // A program that takes the screen says it; the one that comes back, no.
    let steps = [shell.clone(), vim, shell.clone()];
    assert_eq!(heard(&steps), ["the file", ""]);
    // The history, there and back.
    let mut history = shown(0, &["old", "$ vim"], 0);
    history.live = false;
    assert_eq!(heard(&[shell.clone(), history, shell.clone()]), ["", ""]);
    // Another size wraps the lines again.
    let mut narrow = shown(0, &["$ >", "vim", ""], 0);
    narrow.columns = 2;
    assert_eq!(heard(&[shell, narrow]), [""]);
    // Drawings have nothing to say.
    let steps = [
        shown(0, &["a"], 0),
        shown(0, &["a", "\u{2500}\u{2500}", "---"], 0),
    ];
    assert_eq!(heard(&steps), [""]);
}

#[test]
fn only_the_pane_with_the_focus_speaks() {
    let (old, new) = (shown(0, &["a"], 0), shown(0, &["a", "b"], 0));
    let mut speaker = Speaker::default();
    let now = Instant::now();
    for t in [&old, &new] {
        speaker.see(&tree(t, AccessFocus::Can), now);
        assert_eq!(speaker.due(), None);
    }
    // A pane is read when it gets the focus.
    speaker.see(&tree(&new, AccessFocus::Has), now);
    assert_eq!(speaker.due(), None);
}
