use std::path::Path;
use std::sync::mpsc;

use dolf_term::{GridSize, Progress, ProgressReport, Terminal, TerminalConfig};

use super::shared::Shared;
use crate::event::{SessionEvent, SessionId};

#[test]
fn progress_flood_coalesces_to_one_event() {
    let (tx, rx) = mpsc::channel();
    let terminal = Terminal::new(GridSize::new(80, 24), &TerminalConfig::default());
    let shared = Shared::new(SessionId(1), terminal, tx);
    for i in 0..1000u32 {
        let osc = format!("\x1b]9;4;1;{}\x07", i % 101);
        let events = {
            let mut t = shared.terminal();
            t.advance(osc.as_bytes());
            t.take_events()
        };
        shared.publish(events);
    }
    let seen: Vec<SessionEvent> = rx.try_iter().collect();
    assert_eq!(
        seen,
        [SessionEvent::Progress(SessionId(1), Progress::Normal(0))]
    );
    // The last OSC carried 999 % 101 = 90.
    assert_eq!(
        shared.take_progress(),
        Some(ProgressReport {
            last: Progress::Normal(90),
            worked: true
        })
    );
    assert_eq!(shared.take_progress(), None);
    // Once taken, the next progress sends a new event.
    let events = {
        let mut t = shared.terminal();
        t.advance(b"\x1b]9;4;0\x07");
        t.take_events()
    };
    shared.publish(events);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [SessionEvent::Progress(SessionId(1), Progress::Clear)]
    );
}

#[test]
fn a_run_that_ends_before_it_is_taken_is_reported_as_worked() {
    let (tx, rx) = mpsc::channel();
    let terminal = Terminal::new(GridSize::new(80, 24), &TerminalConfig::default());
    let shared = Shared::new(SessionId(1), terminal, tx);
    // Two batches before the application takes the slot: Working, then the end.
    for osc in [&b"\x1b]9;4;3\x07"[..], b"\x1b]9;4;0\x07"] {
        let events = {
            let mut t = shared.terminal();
            t.advance(osc);
            t.take_events()
        };
        shared.publish(events);
    }
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [SessionEvent::Progress(
            SessionId(1),
            Progress::Indeterminate
        )]
    );
    assert_eq!(
        shared.take_progress(),
        Some(ProgressReport {
            last: Progress::Clear,
            worked: true
        })
    );
}

#[test]
fn what_the_shell_reports_waits_to_be_taken() {
    let (tx, rx) = mpsc::channel();
    let terminal = Terminal::new(GridSize::new(80, 24), &TerminalConfig::default());
    let shared = Shared::new(SessionId(1), terminal, tx);
    let report = |osc: &[u8]| {
        let events = {
            let mut t = shared.terminal();
            t.advance(osc);
            t.take_events()
        };
        shared.publish(events);
    };
    report(b"\x1b]133;D\x07\x1b]9;9;C:\\one\x07");
    report(b"\x1b]9;9;C:\\two\x07");
    let event = SessionEvent::Shell(SessionId(1));
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        std::slice::from_ref(&event)
    );
    let taken = shared.take_shell().expect("a report");
    assert_eq!(taken.folder.as_deref(), Some(Path::new(r"C:\two")));
    assert!(taken.prompt);
    assert_eq!(shared.take_shell(), None);
    report(b"\x1b]9;9;C:\\three\x07");
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [event]);
}
