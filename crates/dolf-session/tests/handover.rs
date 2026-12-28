//! A session whose first program ends and leaves the console to a second one.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use common::{
    HOLD_SCRIPT, cmd, powershell, process_is_alive, program_with, spec, wait_exit, wait_screen,
};
use dolf_platform::console::accept_ctrl_c;
use dolf_session::{
    CLOSE_GRACE, CLOSE_LIMIT, ExitStatus, Program, Session, SessionEvent, SessionId, SessionSpec,
    SessionState,
};
use dolf_term::{GridSize, MouseTracking};

const S10: Duration = Duration::from_secs(10);

/// `cmd` running `first`, and then `then`.
fn handover(first: &[&str], then: Program) -> SessionSpec {
    SessionSpec {
        then: Some(then),
        ..spec(cmd(), first, 80, 24)
    }
}

fn shell() -> Program {
    program_with(cmd(), &["/q", "/k", "echo second-ready"])
}

#[test]
fn the_second_program_takes_over_with_the_screen_as_it_was() {
    let (tx, rx) = mpsc::channel();
    let first = ["/c", "echo first-words& exit 7"];
    let s = Session::spawn(SessionId(1), handover(&first, shell()), tx).unwrap();
    let first_pid = s.pid();
    assert!(wait_screen(&s, |t| t.contains("second-ready"), S10));
    let screen = s.with_terminal(|t| t.screen_text());
    let (one, two) = (screen.find("first-words"), screen.find("second-ready"));
    assert!(one.is_some() && one < two, "{screen}");
    assert_ne!(s.pid(), first_pid);
    // The first one ending is not the end of the session.
    assert_eq!(s.state(), SessionState::Running);
    assert!(!rx.try_iter().any(|e| matches!(e, SessionEvent::Exited(..))));
    // The second one has the keyboard and the size of the grid.
    s.resize(GridSize::new(101, 30)).unwrap();
    s.write(b"mode con & set /a 40+2\r".to_vec()).unwrap();
    assert!(wait_screen(
        &s,
        |t| t.contains("101") && t.contains("42"),
        S10
    ));
    // Its exit is the exit of the session.
    s.write(b"exit 5\r".to_vec()).unwrap();
    let (status, _) = wait_exit(&rx, SessionId(1), S10).unwrap();
    assert_eq!(status, ExitStatus::Exited(5));
    assert_eq!(s.close(), ExitStatus::Exited(5));
}

#[test]
fn closing_while_the_first_program_runs_starts_no_other() {
    let (tx, rx) = mpsc::channel();
    let first = ["/q", "/k", "echo first-ready"];
    let s = Session::spawn(SessionId(2), handover(&first, shell()), tx).unwrap();
    assert!(wait_screen(&s, |t| t.contains("first-ready"), S10));
    let pid = s.pid();
    let t = Instant::now();
    s.begin_close();
    assert!(wait_exit(&rx, SessionId(2), S10).is_some());
    assert_eq!(s.pid(), pid);
    assert!(
        !s.with_terminal(|t| t.screen_text())
            .contains("second-ready")
    );
    s.close();
    assert!(t.elapsed() <= CLOSE_LIMIT, "close took {:?}", t.elapsed());
    assert!(!process_is_alive(pid));
}

/// The killer and the waiter follow the second program: one that ignores the close is
/// terminated, and the session ends within its limit.
#[test]
fn a_second_program_that_ignores_the_close_is_terminated() {
    let (tx, rx) = mpsc::channel();
    let hold = program_with(powershell(), &["-NoProfile", "-Command", HOLD_SCRIPT]);
    let s = Session::spawn(SessionId(3), handover(&["/c", "exit 0"], hold), tx).unwrap();
    assert!(wait_screen(
        &s,
        |t| t.contains("hold-ready"),
        Duration::from_secs(30)
    ));
    let pid = s.pid();
    // Without `close`, whose own fallback would also end it.
    s.begin_close();
    let (status, _) = wait_exit(&rx, SessionId(3), CLOSE_LIMIT).expect("the killer ends it");
    assert_eq!(status, ExitStatus::Killed);
    assert!(!process_is_alive(pid));
}

#[test]
fn a_second_program_that_cannot_start_ends_the_session() {
    let (tx, rx) = mpsc::channel();
    let missing = program_with(cmd().with_file_name("no-such-program.exe"), &[]);
    let spec = handover(&["/c", "echo first-words& exit 7"], missing);
    let s = Session::spawn(SessionId(4), spec, tx).unwrap();
    let (status, _) = wait_exit(&rx, SessionId(4), S10).unwrap();
    assert_eq!(status, ExitStatus::Exited(7));
    assert!(s.with_terminal(|t| t.screen_text()).contains("first-words"));
}

/// Closing while the first program is ending or the second one has just started: whatever wins,
/// the session ends once and leaves no process.
///
/// It ends on its own, without the killer (which takes [`CLOSE_GRACE`]), except when the close
/// comes before the program is attached to its console: Windows then loses it, as it does with
/// a session of only one program. So one or two may be slow, never most of them.
#[test]
fn closing_during_the_handover_leaves_nothing_behind() {
    let mut slow = Vec::new();
    let mut close_after = |when: &str, wait: &dyn Fn(&Session)| {
        let (tx, rx) = mpsc::channel();
        let s = Session::spawn(SessionId(5), handover(&["/c", "exit 0"], shell()), tx).unwrap();
        wait(&s);
        let t = Instant::now();
        s.begin_close();
        let mut pids = vec![s.pid()];
        while !matches!(s.state(), SessionState::Exited(_)) && t.elapsed() < CLOSE_LIMIT {
            pids.push(s.pid());
            thread::sleep(Duration::from_millis(5));
        }
        s.close();
        let took = t.elapsed();
        assert!(took < CLOSE_LIMIT, "{when}: took {took:?}");
        if took >= CLOSE_GRACE {
            slow.push(when.to_owned());
        }
        let ends = rx
            .try_iter()
            .filter(|e| matches!(e, SessionEvent::Exited(..)));
        assert_eq!(ends.count(), 1, "{when}");
        pids.dedup();
        for pid in pids {
            assert!(!process_is_alive(pid), "{when}: {pid} is alive");
        }
    };
    close_after("second just started", &|s| {
        let (first, limit) = (s.pid(), Instant::now() + S10);
        while s.pid() == first {
            assert!(Instant::now() < limit, "no handover");
            thread::yield_now();
        }
    });
    for delay in [0, 10, 20, 30, 40, 60, 80, 120] {
        close_after(&format!("after {delay} ms"), &|_| {
            thread::sleep(Duration::from_millis(delay));
        });
    }
    assert!(slow.len() <= 2, "only the killer ended them: {slow:?}");
}

/// A program that dies without cleaning up leaves its modes on, and the second one never asked
/// for them: with bracketed paste on, pasting several lines into `cmd` would run them unasked.
#[test]
fn the_modes_of_the_first_program_end_with_it() {
    let (tx, _rx) = mpsc::channel();
    let script = "$e=[char]27; [Console]::Write(\"$e[?2004h$e[?1002h$e[?1006h\"); \
        Start-Sleep -Milliseconds 700; exit 1";
    let spec = SessionSpec {
        then: Some(shell()),
        ..common::spec(powershell(), &["-NoProfile", "-Command", script], 80, 24)
    };
    let s = Session::spawn(SessionId(6), spec, tx).unwrap();
    let modes = |s: &Session| {
        s.with_terminal(|t| {
            let mouse = t.mouse_modes().tracking != MouseTracking::Off;
            (t.input_modes().bracketed_paste, mouse)
        })
    };
    let limit = Instant::now() + Duration::from_secs(20);
    while !modes(&s).0 {
        assert!(Instant::now() < limit, "{:?}", modes(&s));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(wait_screen(&s, |t| t.contains("second-ready"), S10));
    assert_eq!(modes(&s), (false, false));
    // The console asked for this one, not the program.
    assert!(s.with_terminal(|t| t.win32_input_mode()));
}

/// Leaving an agent takes several `Ctrl+C`: those that arrive while the shell starts must not
/// end it, and the tab with it.
#[test]
fn a_late_ctrl_c_does_not_end_the_second_program() {
    accept_ctrl_c().unwrap();
    let (tx, _rx) = mpsc::channel();
    // Not interactive, it reads the console without `PSReadLine` and so without a history.
    let quiet = ["-NoProfile", "-NoLogo", "-NonInteractive"];
    let shell = program_with(powershell(), &quiet);
    let s = Session::spawn(SessionId(7), handover(&["/c", "exit 0"], shell), tx).unwrap();
    let mut pids = vec![s.pid()];
    let limit = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < limit {
        let _ = s.write(vec![0x03]);
        pids.push(s.pid());
        thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(s.state(), SessionState::Running);
    pids.dedup();
    assert!(pids.len() > 2, "no Ctrl+C arrived in time to end a shell");
    // The last ones may still be on their way and end one more shell, and what was typed goes
    // with it: ask until there is an answer.
    let answer = |t: &str| t.lines().any(|line| line.trim() == "42");
    let answered = (0..20).any(|_| {
        s.write(b"40+2\r".to_vec()).unwrap();
        wait_screen(&s, answer, Duration::from_secs(1))
    });
    assert!(answered, "the shell does not answer: {:?}", s.state());
}

#[test]
fn a_program_says_nothing_of_its_arguments_when_printed() {
    let secret = program_with(cmd(), &["fix the login of ACME"]);
    assert_eq!(format!("{secret:?}"), "Program { args: 1, .. }");
    let whole = format!("{:?}", handover(&["/c", "ACME"], secret));
    assert!(!whole.contains("ACME"), "{whole}");
}

/// An agent can work for hours in a disk that is unplugged meanwhile: the screen with what it did
/// must not go with the folder.
#[test]
fn a_folder_that_is_gone_does_not_end_the_session() {
    let parent = tempfile::tempdir().unwrap();
    let folder = parent.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    let (tx, rx) = mpsc::channel();
    // A program holds the folder it is in: it leaves before it removes it.
    let remove = format!("cd ..& rd {}& echo first-words", folder.display());
    let spec = SessionSpec {
        cwd: Some(folder.clone()),
        ..handover(&["/c", &remove], shell())
    };
    let s = Session::spawn(SessionId(1), spec, tx).unwrap();
    assert!(wait_screen(&s, |t| t.contains("second-ready"), S10));
    assert!(!folder.exists(), "the folder is still there");
    assert!(s.with_terminal(|t| t.screen_text()).contains("first-words"));
    assert!(!rx.try_iter().any(|e| matches!(e, SessionEvent::Exited(..))));
    s.write(b"exit 5\r".to_vec()).unwrap();
    let (status, _) = wait_exit(&rx, SessionId(1), S10).unwrap();
    assert_eq!(status, ExitStatus::Exited(5));
}
