//! What a session gets of the variables that whoever opened `DolfTerm` had.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use common::{cmd, program_with, spec, wait_exit};
use dolf_platform::{Hive, RealSystem, SystemView};
use dolf_session::{Session, SessionId};

const INNER_MARKER: &str = "DOLFTERM_TEST_LAUNCHED";
/// Those that say how to write where there is no terminal.
const NAMES: [&str; 5] = ["NO_COLOR", "TERM", "PAGER", "GIT_PAGER", "GH_PAGER"];
/// Without a value, `cmd` leaves the name as it is.
const ECHO: &str = "echo {%NO_COLOR%}{%TERM%}{%PAGER%}{%GIT_PAGER%}{%GH_PAGER%}\
    {%COLORTERM%}{%PATHEXT%}{%TERM_PROGRAM%}";

/// Run only by `launched_with`, in a process with the variables of a launcher.
#[test]
#[ignore = "launched by the other tests"]
fn inner_prints_what_a_session_gets() {
    if std::env::var_os(INNER_MARKER).is_none() {
        return;
    }
    let (tx, rx) = mpsc::channel();
    let mut spec = spec(cmd(), &["/d", "/c", ECHO], 160, 10);
    let mut then = program_with(cmd(), &["/d", "/c", ECHO]);
    then.env = vec![("term_program".into(), "Own".into())];
    spec.then = Some(then);
    let session = Session::spawn(SessionId(1), spec, tx).unwrap();
    wait_exit(&rx, SessionId(1), Duration::from_secs(10)).unwrap();
    // On a line of its own: the harness may have written the name of the test.
    println!("\n{}", session.with_terminal(|t| t.screen_text()));
}

/// What a program gets if `DolfTerm` was opened with `own` as the only ones about the terminal.
/// The one that follows it in the session gets the same, but for a variable of its own.
fn launched_with(own: &[(&str, &str)]) -> String {
    let mut inner = Command::new(std::env::current_exe().unwrap());
    inner
        .args(["--exact", "inner_prints_what_a_session_gets"])
        .args(["--ignored", "--nocapture"])
        .env(INNER_MARKER, "1")
        .env("PATHEXT", ".KEPT");
    for name in NAMES.iter().chain(&["COLORTERM"]) {
        inner.env_remove(name);
    }
    let out = inner.envs(own.iter().copied()).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    let lines = text.lines().map(str::trim_end);
    let lines: Vec<_> = lines.filter(|l| l.starts_with('{')).collect();
    let [first, then] = lines[..] else {
        panic!("two programs were to say theirs: {text}");
    };
    let first = first.strip_suffix("{DolfTerm}").unwrap();
    assert_eq!(then.strip_suffix("{Own}"), Some(first));
    first.to_owned()
}

/// The variables that a program opened from Windows would have: whoever runs the tests may have
/// some.
fn saved() -> Vec<(&'static str, String)> {
    let machine = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    let of = |name| {
        let user = RealSystem.reg_string(Hive::CurrentUser, "Environment", name);
        user.or_else(|| RealSystem.reg_string(Hive::LocalMachine, machine, name))
    };
    NAMES.iter().filter_map(|n| Some((*n, of(n)?))).collect()
}

/// An agent that opens it gives it the variables of a command whose output it reads: every
/// program would believe that there is no terminal, and `Claude Code` had no colours.
#[test]
fn a_launcher_without_a_terminal_changes_nothing() {
    let saved = saved();
    let saved: Vec<_> = saved.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let agent = [
        ("NO_COLOR", "1"),
        ("TERM", "dumb"),
        ("COLORTERM", ""),
        ("PAGER", "cat"),
        ("GIT_PAGER", "cat"),
        ("GH_PAGER", "cat"),
    ];
    assert_eq!(launched_with(&agent), launched_with(&saved));
}

#[test]
fn a_user_who_turned_colours_off_does_not_get_them() {
    let rest = "{less}{%GIT_PAGER%}{%GH_PAGER%}{truecolor}{.KEPT}";
    let own = [("NO_COLOR", "1"), ("PAGER", "less")];
    assert_eq!(launched_with(&own), format!("{{1}}{{%TERM%}}{rest}"));
    let own = [own[0], own[1], ("TERM", "xterm-256color")];
    assert_eq!(
        launched_with(&own),
        format!("{{1}}{{xterm-256color}}{rest}")
    );
}
