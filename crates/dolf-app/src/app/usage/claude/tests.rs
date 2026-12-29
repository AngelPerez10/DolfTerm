use std::path::PathBuf;

use dolf_platform::RealSystem;

use super::*;

fn system32(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap();
    PathBuf::from(root).join("System32").join(name)
}

fn cmd() -> Program {
    Program::new(system32("cmd.exe"), vec!["/d".into(), "/c".into()])
}

/// A program that says it is Claude Code and answers the question with `answer`, a line of `cmd`.
fn pretend(dir: &Path, answer: &str) -> Program {
    let script = dir.join("claude.cmd");
    let text = format!(
        "@echo off\r\nif \"%1\"==\"--version\" (echo 2.1.358 ^(Claude Code^)& exit /b 0)\r\n{answer}\r\n"
    );
    std::fs::write(&script, text).unwrap();
    let args = ["/d".into(), "/c".into(), script.into_os_string()];
    Program::new(system32("cmd.exe"), args.to_vec())
}

const TASK_FAILED: &str = "echo {\"type\":\"result\",\"num_turns\":1,\"is_error\":true}& exit /b 1";

#[test]
fn it_is_asked_from_time_to_time() {
    let claude = Claude::default();
    let now = Instant::now();
    let less = |t: Duration| t.checked_sub(Duration::from_secs(1)).unwrap();
    assert!(claude.take_turn(now));
    assert!(!claude.take_turn(now + less(BETWEEN)));
    assert!(claude.take_turn(now + BETWEEN));
    assert!(!claude.take_turn(now + BETWEEN));
    // Sooner after a failure, but not for ever.
    let mut at = now + BETWEEN;
    for _ in 0..MAX_SOON {
        claude.failed(false);
        assert!(!claude.take_turn(at + less(AFTER_FAILING)));
        at += AFTER_FAILING;
        assert!(claude.take_turn(at));
    }
    claude.failed(false);
    assert!(!claude.take_turn(at + less(BETWEEN)));
    assert!(claude.take_turn(at + BETWEEN));
}

#[test]
fn what_looks_like_a_task_is_not_asked_for_ever() {
    let later = Instant::now() + BETWEEN * 9;
    let claude = Claude::default();
    claude.failed(true);
    claude.failed(false);
    claude.failed(true);
    assert!(claude.take_turn(later));
    claude.failed(true);
    assert!(!claude.take_turn(later + BETWEEN * 9));
}

/// Also if it fails, which is what a task without tools may do; and in the next session.
#[test]
fn a_version_that_took_it_for_a_task_is_not_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let claude = Claude::default();
    assert!(!claude.question(&pretend(dir.path(), TASK_FAILED), dir.path(), &stop));
    assert!(!claude.take_turn(Instant::now() + BETWEEN * 9));
    assert!(takes_it_for_a_task(dir.path(), "2.1.358 (Claude Code)"));
    assert!(!takes_it_for_a_task(dir.path(), "2.1.359 (Claude Code)"));
    // Another session: this would leave a file if it were asked.
    let program = pretend(dir.path(), "echo asked> asked.txt");
    assert!(!Claude::default().question(&program, dir.path(), &stop));
    assert!(!dir.path().join("asked.txt").exists());
}

#[test]
fn only_a_version_that_answers_it_is_asked() {
    for good in ["2.1.273 (Claude Code)", "2.1.358 (Claude Code)", "3.0.0"] {
        assert!(answers_usage(good), "{good}");
    }
    for old in [
        "2.1.272 (Claude Code)",
        "1.9.999",
        "2.1",
        "",
        "claude 2.1.300",
        "2.1.x",
    ] {
        assert!(!answers_usage(old), "{old}");
    }
}

#[test]
fn what_it_writes_is_read_even_if_it_fails() {
    let dir = std::env::temp_dir();
    let stop = AtomicBool::new(false);
    let run = |args: &[&str]| output_of(&cmd(), args, &dir, LIMIT, &stop);
    assert_eq!(run(&["echo", "hello"]), Said::All(b"hello\r\n".to_vec()));
    assert_eq!(run(&["exit", "3"]), Said::All(Vec::new()));
    let nothing = Program::new(dir.join("no such file.exe"), Vec::new());
    assert_eq!(output_of(&nothing, &[], &dir, LIMIT, &stop), Said::Nothing);
}

#[test]
fn it_is_ended_when_it_takes_too_long_and_when_the_window_closes() {
    let ping = Program::new(system32("ping.exe"), Vec::new());
    let args = ["-n", "20", "127.0.0.1"];
    let dir = std::env::temp_dir();
    let short = Duration::from_millis(200);
    for (limit, stop, said) in [(short, false, Said::TooMuch), (LIMIT, true, Said::Nothing)] {
        let started = Instant::now();
        let stop = AtomicBool::new(stop);
        assert_eq!(output_of(&ping, &args, &dir, limit, &stop), said);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}

/// What it leaves running has the pipe: its answer is not lost, nor is anything left behind.
#[test]
fn what_it_left_running_ends_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let program = pretend(dir.path(), "echo hello& start /b ping -n 30 127.0.0.1");
    let started = Instant::now();
    let said = output_of(&program, &["-p"], dir.path(), LIMIT, &stop);
    let Said::All(bytes) = said else {
        panic!("{said:?}")
    };
    assert!(bytes.starts_with(b"hello"));
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// Runs the Claude Code of this computer, with the user's session. By hand:
/// `cargo test -p dolf-app --bins -- --ignored the_installed_one`.
#[test]
#[ignore = "asks the real Claude Code"]
fn the_installed_one_says_its_limits() {
    let dir = tempfile::tempdir().unwrap();
    let claude = Claude::default();
    assert!(claude.ask(&RealSystem, dir.path(), &AtomicBool::new(false)));
    let limits = dolf_usage::claude_plan::limits(dir.path(), super::super::now_seconds());
    assert_eq!(limits.len(), 2);
}
