//! Programs that take the whole screen or talk with the user, the real ones of this computer:
//! what they draw, the keys they get, a resize and the screen that comes back. Missing tools are
//! reported as `SKIP:`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::{cmd, program_with, wait_screen};
use dolf_platform::console::accept_ctrl_c;
use dolf_platform::{RealSystem, ShellKind, discover_shells, resolve_executable};
use dolf_session::{Program, Session, SessionId, SessionSpec};
use dolf_term::{GridSize, Key, KeyEvent, Modifiers, TerminalConfig};

const LONG: Duration = Duration::from_secs(20);
const ROWS: u16 = 30;
/// Typed in the shell before a program that takes the screen, to see that it comes back.
const BEFORE: &str = "before-$((6*7))";

fn skip(why: &str) {
    eprintln!("SKIP: {why}");
}

/// A shell in a folder of its own, and what is typed and seen in it.
struct Desk {
    session: Session,
    dir: tempfile::TempDir,
}

impl Desk {
    fn new(program: Program, dir: tempfile::TempDir) -> Desk {
        // Whoever runs the tests may ignore Ctrl+C, and every program would inherit it. The
        // application does this too.
        accept_ctrl_c().unwrap();
        let (tx, _) = mpsc::channel();
        let spec = SessionSpec {
            program,
            then: None,
            cwd: Some(dir.path().to_owned()),
            size: GridSize::new(100, ROWS),
            terminal: TerminalConfig::default(),
        };
        let session = Session::spawn(SessionId(1), spec, tx).unwrap();
        Desk { session, dir }
    }

    /// The Command Prompt, if `tool` is installed.
    fn cmd_with(tool: &str) -> Option<Desk> {
        let Ok(path) = resolve_executable(tool.as_ref(), &RealSystem) else {
            skip(&format!("{tool} not found"));
            return None;
        };
        if path.components().any(|c| c.as_os_str() == "WindowsApps") {
            skip(&format!("{tool} is only a Store alias"));
            return None;
        }
        let mut program = program_with(cmd(), &["/d", "/q"]);
        // Nothing of what is typed goes to the history of whoever runs the tests.
        program.env.push(("NODE_REPL_HISTORY".into(), "".into()));
        Some(Desk::new(program, tempfile::tempdir().unwrap()))
    }

    /// Git Bash without the settings of the user, if it is installed with `tool`.
    fn bash_with(tool: &str) -> Option<Desk> {
        let found = discover_shells(&RealSystem);
        let Some(bash) = found.into_iter().find(|p| p.kind == ShellKind::GitBash) else {
            skip("Git Bash not found");
            return None;
        };
        // `<Git>\bin\bash.exe`, and its programs in `<Git>\usr\bin`.
        let tools = bash.program.ancestors().nth(2)?.join(r"usr\bin");
        if !tools.join(tool).with_extension("exe").is_file() {
            skip(&format!("Git Bash without {tool}"));
            return None;
        }
        let mut program = program_with(bash.program, &["--noprofile", "--norc", "-i"]);
        let path: PathBuf = std::env::var_os("PATH").unwrap().into();
        let path = format!("{};{}", tools.display(), path.display());
        program.env = [
            ("PATH", path.as_str()),
            ("HISTFILE", "/dev/null"),
            ("LESSHISTFILE", "-"),
            ("PS1", "ready> "),
            ("LANG", "C.UTF-8"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ]
        .map(|(name, value)| (name.into(), value.into()))
        .into();
        let desk = Desk::new(program, tempfile::tempdir().unwrap());
        desk.see("the prompt", |s| s.contains("ready>"));
        desk.line(&format!("echo {BEFORE}"));
        desk.see("the text before", |s| s.contains("before-42"));
        Some(desk)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn text(&self, text: &str) {
        self.session.write(text.into()).unwrap();
    }

    fn line(&self, text: &str) {
        self.text(&format!("{text}\r"));
    }

    fn key(&self, key: Key) {
        self.press(key, false);
    }

    fn ctrl(&self, letter: char) {
        self.press(Key::Char(letter), true);
    }

    fn press(&self, key: Key, ctrl: bool) {
        let mods = Modifiers {
            ctrl,
            ..Modifiers::default()
        };
        let event = KeyEvent {
            key,
            mods,
            vk: 0,
            scan: 0,
        };
        self.session.send_key(&event).unwrap();
    }

    fn screen(&self) -> String {
        self.session.with_terminal(|t| t.screen_text())
    }

    #[track_caller]
    fn see(&self, what: &str, is_there: impl Fn(&str) -> bool) {
        let seen = wait_screen(&self.session, is_there, LONG);
        assert!(seen, "{what} was not seen:\n{}", self.screen());
    }

    /// The cursor is right after `text`, which starts its row.
    #[track_caller]
    fn see_cursor_after(&self, text: &str) {
        let deadline = Instant::now() + LONG;
        let col = || self.session.with_terminal(|t| usize::from(t.cursor().col));
        while col() != text.len() {
            let on_time = Instant::now() < deadline;
            assert!(
                on_time,
                "the cursor is not after {text}:\n{}",
                self.screen()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The program ended: the Command Prompt asks again, and does what it is told.
    #[track_caller]
    fn see_cmd_again(&self) {
        let folder = self.dir.path().file_name().unwrap().to_str().unwrap();
        let prompt = format!("{folder}>");
        // Not before: a program that is still closing would read the next line.
        self.see("the prompt again", |s| s.trim_end().ends_with(&prompt));
        self.line("echo out-%PROMPT:~0,0%again");
        self.see("the shell again", |s| rows(s, "out-again") == 1);
    }

    /// The program ended: the shell is as it was, with nothing of the program.
    #[track_caller]
    fn see_shell_again(&self, of_the_program: &str) {
        self.see("the shell again", |s| {
            s.contains("before-42")
                && !s.contains(of_the_program)
                && s.trim_end().ends_with("ready>")
        });
    }
}

/// Rows of the screen where `vim` says that the file has nothing.
fn empty_rows(screen: &str) -> usize {
    screen.lines().filter(|l| l.trim_end() == "~").count()
}

#[test]
fn vim_edits_a_file() {
    let Some(desk) = Desk::bash_with("vim") else {
        return;
    };
    desk.line("vim --clean note.txt");
    // All but the first row, which is the file, and the last one.
    let all = usize::from(ROWS) - 2;
    desk.see("the empty file", |s| empty_rows(s) == all);
    desk.text("ihello \u{f1}and\u{fa} \u{65e5}\u{672c}");
    desk.see("what was typed", |s| {
        s.lines()
            .any(|l| l.trim_end() == "hello \u{f1}and\u{fa} \u{65e5}\u{672c}")
    });
    // The cursor keys, inside of what was typed.
    desk.key(Key::Home);
    desk.text("1 ");
    desk.key(Key::Down);
    desk.key(Key::End);
    desk.text(" 2");
    desk.see("that it is writing", |s| s.contains("-- INSERT --"));
    desk.key(Key::Escape);
    desk.see("that it is not", |s| !s.contains("-- INSERT --"));
    desk.session.resize(GridSize::new(80, ROWS + 10)).unwrap();
    // Now and then `vim` leaves the new size for the next key, and takes an arrow that comes then
    // for an Escape and two letters. The same was seen with only the console of Windows between.
    std::thread::sleep(Duration::from_millis(500));
    desk.text("h");
    desk.see("the new size", |s| empty_rows(s) == all + 10);
    desk.line(":wq");
    desk.see_shell_again("~");
    let saved = fs::read_to_string(desk.file("note.txt")).unwrap();
    assert_eq!(
        saved.trim_end(),
        "1 hello \u{f1}and\u{fa} \u{65e5}\u{672c} 2"
    );
}

#[test]
fn nano_edits_a_file() {
    let Some(desk) = Desk::bash_with("nano") else {
        return;
    };
    desk.line("nano --ignorercfiles note.txt");
    desk.see("its help", |s| s.contains("^X"));
    desk.text("one");
    desk.key(Key::Enter);
    desk.text("twoo");
    desk.key(Key::Backspace);
    desk.see("what was typed", |s| {
        s.lines().any(|l| l.trim_end() == "two")
    });
    desk.ctrl('o');
    desk.see("the question", |s| s.contains("note.txt"));
    desk.key(Key::Enter);
    desk.see("that it was written", |s| s.contains("Wrote 2 lines"));
    desk.ctrl('x');
    desk.see_shell_again("^X");
    let saved = fs::read_to_string(desk.file("note.txt")).unwrap();
    assert_eq!(saved.lines().collect::<Vec<_>>(), ["one", "two"]);
}

#[test]
fn less_goes_over_a_long_file() {
    let Some(desk) = Desk::bash_with("less") else {
        return;
    };
    let text: Vec<_> = (1..=500).map(|n| format!("row {n}\n")).collect();
    fs::write(desk.file("long.txt"), text.concat()).unwrap();
    let first = |wanted: &'static str| {
        move |s: &str| s.lines().next().is_some_and(|l| l.trim_end() == wanted)
    };
    desk.line("less long.txt");
    desk.see("the start", first("row 1"));
    desk.key(Key::PageDown);
    desk.see("the second page", first("row 30"));
    desk.key(Key::Down);
    desk.see("a row more", first("row 31"));
    desk.key(Key::PageUp);
    desk.see("the page before", first("row 2"));
    desk.text("G");
    desk.see("the end", |s| s.contains("row 500"));
    desk.line("?row 250");
    desk.see("what was looked for", first("row 250"));
    desk.text("q");
    desk.see_shell_again("row ");
}

/// Runs the real git, away from the settings of whoever runs the tests.
fn git(folder: &Path, args: &[&str]) -> bool {
    let mut git = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            git.env_remove(name);
        }
    }
    git.current_dir(folder)
        .args(["-c", "user.name=Test", "-c", "user.email=t@example.invalid"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", folder.join("none"))
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn git_shows_its_history_in_pages() {
    let Some(desk) = Desk::bash_with("less") else {
        return;
    };
    let folder = desk.dir.path();
    if !git(folder, &["init", "-q", "-b", "main"]) {
        return skip("git not found");
    }
    for n in 1..=40 {
        let message = format!("change {n}.");
        assert!(git(
            folder,
            &["commit", "-q", "--allow-empty", "-m", &message]
        ));
    }
    desk.line("unset PAGER GIT_PAGER; git log --oneline");
    // It waits with the newest at the top.
    desk.see("the first page", |s| {
        s.contains("change 40.") && !s.contains("change 5.") && s.trim_end().ends_with(':')
    });
    desk.text("G");
    desk.see("the end", |s| s.contains("change 1."));
    desk.text("q");
    // Git asks `less` to leave the history there.
    desk.see("the prompt", |s| s.trim_end().ends_with("ready>"));
}

/// How many rows are exactly `text`.
fn rows(screen: &str, text: &str) -> usize {
    screen.lines().filter(|l| l.trim_end() == text).count()
}

#[test]
fn python_talks_with_the_user() {
    let Some(desk) = Desk::cmd_with("python") else {
        return;
    };
    desk.line("python -I -q");
    desk.see("its prompt", |s| s.trim_end().ends_with(">>>"));
    desk.line("6*7");
    desk.see("the answer", |s| rows(s, "42") == 1);
    // The line before, which the console keeps, with a change.
    desk.key(Key::Up);
    desk.see("the line again", |s| s.trim_end().ends_with(">>> 6*7"));
    desk.key(Key::Backspace);
    desk.line("8");
    desk.see("the other answer", |s| rows(s, "48") == 1);
    desk.line("while True: pass");
    desk.key(Key::Enter);
    std::thread::sleep(Duration::from_millis(500));
    desk.ctrl('c');
    desk.see("that it was interrupted", |s| {
        s.contains("KeyboardInterrupt") && s.trim_end().ends_with(">>>")
    });
    desk.line("exit()");
    desk.see_cmd_again();
}

#[test]
fn node_talks_with_the_user() {
    let Some(desk) = Desk::cmd_with("node") else {
        return;
    };
    desk.line("node");
    desk.see("its prompt", |s| {
        s.trim_end().ends_with('>') && s.contains("Node.js")
    });
    desk.line("6*7");
    desk.see("the answer", |s| rows(s, "42") == 1);
    desk.key(Key::Up);
    desk.see("the line again", |s| s.matches("> 6*7").count() == 2);
    desk.key(Key::Left);
    desk.text("1");
    desk.key(Key::Enter);
    desk.see("the other answer", |s| rows(s, "102") == 1);
    // Completes the name. A Tab that comes with the text would be pasted.
    desk.text("process.versi");
    desk.see("what was typed", |s| s.contains("> process.versi"));
    std::thread::sleep(Duration::from_millis(300));
    desk.key(Key::Tab);
    // Node shows the rest of the name in grey before the Tab: only the cursor tells them apart.
    desk.see_cursor_after("> process.version");
    desk.ctrl('c');
    desk.line(".exit");
    desk.see_cmd_again();
}

#[test]
fn a_running_program_is_interrupted() {
    let Some(desk) = Desk::cmd_with("ping") else {
        return;
    };
    desk.line("ping -t 127.0.0.1");
    desk.see("its answers", |s| s.matches("127.0.0.1").count() > 3);
    desk.ctrl('c');
    desk.see_cmd_again();
}
