//! A stand-in for an agent CLI, for the end-to-end tests of the agent status only: the tests
//! copy it to a temporary folder as `claude.exe` and run it inside a session, so the real
//! Claude Code or Codex never runs.
//!
//! It reads nothing of the system (no files, no environment, no console input): only its
//! arguments, a list of steps run in order:
//! - `banner`: prints one line;
//! - `wait:<ms>`: prints nothing for `ms` milliseconds;
//! - `osc:<state>`: prints `ESC ] 9 ; 4 ; <state> BEL` (`OSC 9;4` progress);
//! - `text:<ms>`: prints a line every 100 ms for `ms` milliseconds.
//!
//! It exits after the last step. An unknown step ends it with exit code 2.
#![forbid(unsafe_code)]

use std::io::Write;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

const LINE_EVERY: Duration = Duration::from_millis(100);

fn ms(value: &str) -> Option<Duration> {
    value.parse().ok().map(Duration::from_millis)
}

fn main() -> ExitCode {
    let mut out = std::io::stdout();
    for step in std::env::args().skip(1) {
        let (name, value) = step.split_once(':').unwrap_or((step.as_str(), ""));
        let written = match (name, value) {
            ("banner", "") => writeln!(out, "fake agent ready\r"),
            ("wait", v) => match ms(v) {
                Some(d) => {
                    thread::sleep(d);
                    Ok(())
                }
                None => return ExitCode::from(2),
            },
            ("osc", v) if matches!(v, "0" | "1" | "2" | "3" | "4") => {
                write!(out, "\x1b]9;4;{v}\x07")
            }
            ("text", v) => match ms(v) {
                Some(d) => {
                    let end = Instant::now() + d;
                    let mut n = 0u32;
                    let mut result = Ok(());
                    while Instant::now() < end && result.is_ok() {
                        n += 1;
                        result = writeln!(out, "working {n}\r").and_then(|()| out.flush());
                        thread::sleep(LINE_EVERY);
                    }
                    result
                }
                None => return ExitCode::from(2),
            },
            _ => return ExitCode::from(2),
        };
        if written.and_then(|()| out.flush()).is_err() {
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}
