//! Asks Claude Code how much of the user's plan is spent (security rule S26): its own `/usage`,
//! which it answers itself, with the session the user has in it, without a turn of any model.
//! `DolfTerm` sees no credential and opens no connection.
//!
//! It is asked after a reading of the logs and never on a clock of its own: when the window
//! opens, when an agent ends a turn and when the user goes to see the limits, with
//! [`BETWEEN`] at least from one to the next.

use std::ffi::OsString;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use dolf_platform::SystemView;
use dolf_session::Program;
use dolf_usage::claude_plan::{Answer, keep};
use tracing::{debug, info, warn};

use crate::agent_cli;
use crate::app::lock;

/// Two processes and a request of Claude Code each time: it does not have to be the last minute.
const BETWEEN: Duration = Duration::from_mins(3);
/// It takes about two seconds.
const LIMIT: Duration = Duration::from_secs(30);
/// How often the process is looked at, while there is one.
const LOOK: Duration = Duration::from_millis(50);
const MAX_OUTPUT: u64 = 1024 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The first version whose answer has the numbers apart from the text. An older one could take
/// the command for a task.
const SINCE: [u32; 3] = [2, 1, 273];
/// Without what the user or a project added (hooks, plugins, MCP servers), without tools and
/// without leaving a conversation behind.
const ASK: [&str; 10] = [
    "-p",
    "/usage",
    "--output-format",
    "stream-json",
    "--verbose",
    "--safe-mode",
    "--strict-mcp-config",
    "--no-session-persistence",
    "--tools",
    "",
];

#[derive(Debug, Default)]
pub(super) struct Claude {
    asked: Mutex<Option<Instant>>,
    /// It took the question for a task: not once more.
    never: AtomicBool,
}

impl Claude {
    /// Whether to ask now; then it counts as asked.
    fn take_turn(&self, now: Instant) -> bool {
        if self.never.load(Ordering::Relaxed) {
            return false;
        }
        let mut asked = lock(&self.asked);
        let due = asked.is_none_or(|t| now.saturating_duration_since(t) >= BETWEEN);
        if due {
            *asked = Some(now);
        }
        due
    }

    /// Asks, if it is time and Claude Code is installed, and keeps in `dir` what it says. Whether
    /// there is something new to read. It takes seconds: never on the UI thread.
    pub(super) fn ask(&self, system: &dyn SystemView, dir: &Path, stop: &AtomicBool) -> bool {
        if !self.take_turn(Instant::now()) {
            return false;
        }
        let Some(claude) = agent_cli::installed("claude", system) else {
            return false;
        };
        let run = |args: &[&str]| output_of(&claude, args, dir, LIMIT, stop);
        if !run(&["--version"]).is_some_and(|v| answers_usage(&v)) {
            debug!("this version of Claude Code does not say its limits");
            return false;
        }
        let started = Instant::now();
        let Some(output) = run(&ASK) else {
            debug!("Claude Code did not answer");
            return false;
        };
        match keep(&output, dir, super::now_seconds()) {
            Ok(Answer::Limits) => {
                info!(ms = started.elapsed().as_millis(), "plan limits read");
                true
            }
            Ok(Answer::Nothing) => {
                debug!("Claude Code said no limits");
                false
            }
            Ok(Answer::Task) => {
                self.never.store(true, Ordering::Relaxed);
                warn!("Claude Code took the question for a task; not asked again");
                false
            }
            Err(err) => {
                warn!(code = err.raw_os_error(), "plan limits not saved");
                false
            }
        }
    }
}

/// Whether `version`, as "2.1.358 (Claude Code)", is [`SINCE`] or later.
fn answers_usage(version: &[u8]) -> bool {
    let text = String::from_utf8_lossy(version);
    let number = text.split_whitespace().next().unwrap_or_default();
    let parts: Vec<u32> = number.split('.').map_while(|p| p.parse().ok()).collect();
    parts.len() == SINCE.len() && parts.as_slice() >= SINCE.as_slice()
}

/// What `program` writes with `args`, run in `folder` without a window nor anything to read.
/// `None` if it fails, says too much or takes more than `limit`, or if `stop` is set: then it is
/// ended.
fn output_of(
    program: &Program,
    args: &[&str],
    folder: &Path,
    limit: Duration,
    stop: &AtomicBool,
) -> Option<Vec<u8>> {
    let started = Instant::now();
    let mut child = Command::new(&program.path)
        .args(&program.args)
        .args(args.iter().map(OsString::from))
        .current_dir(folder)
        // It would update itself in the middle of a question.
        .env("DISABLE_AUTOUPDATER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let output = read_apart(&mut child);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                // Something it left running could keep the pipe open.
                let output = output?.recv_timeout(Duration::from_secs(1)).ok()?;
                return output.filter(|_| status.success());
            }
            Ok(None) if !stop.load(Ordering::Relaxed) && started.elapsed() < limit => {
                thread::sleep(LOOK);
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Reads what `child` writes on a thread, so that a full pipe does not stop it. It gives `None`
/// if that is more than [`MAX_OUTPUT`].
fn read_apart(child: &mut Child) -> Option<mpsc::Receiver<Option<Vec<u8>>>> {
    let pipe = child.stdout.take()?;
    let (sender, receiver) = mpsc::channel();
    let read = move || {
        let mut bytes = Vec::new();
        let read = pipe.take(MAX_OUTPUT + 1).read_to_end(&mut bytes);
        let whole = read.is_ok() && bytes.len() as u64 <= MAX_OUTPUT;
        // Nobody waits for it once the time is over.
        let _ = sender.send(whole.then_some(bytes));
    };
    let name = "dolf-plan".to_owned();
    thread::Builder::new().name(name).spawn(read).ok()?;
    Some(receiver)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use dolf_platform::RealSystem;

    use super::*;

    fn cmd() -> Program {
        let root = std::env::var_os("SystemRoot").unwrap();
        let path = PathBuf::from(root).join(r"System32\cmd.exe");
        Program::new(path, vec!["/d".into(), "/c".into()])
    }

    #[test]
    fn it_is_asked_from_time_to_time_and_never_after_a_task() {
        let claude = Claude::default();
        let now = Instant::now();
        assert!(claude.take_turn(now));
        assert!(!claude.take_turn(now + BETWEEN.checked_sub(Duration::from_secs(1)).unwrap()));
        assert!(claude.take_turn(now + BETWEEN));
        assert!(!claude.take_turn(now + BETWEEN));
        claude.never.store(true, Ordering::Relaxed);
        assert!(!claude.take_turn(now + BETWEEN * 9));
    }

    #[test]
    fn only_a_version_that_answers_it_is_asked() {
        for good in [
            "2.1.273 (Claude Code)",
            "2.1.358 (Claude Code)\r\n",
            "3.0.0",
        ] {
            assert!(answers_usage(good.as_bytes()), "{good}");
        }
        for old in [
            "2.1.272 (Claude Code)",
            "1.9.999",
            "2.1",
            "",
            "claude 2.1.300",
            "2.1.x",
        ] {
            assert!(!answers_usage(old.as_bytes()), "{old}");
        }
    }

    #[test]
    fn what_it_writes_is_read_unless_it_fails() {
        let dir = std::env::temp_dir();
        let stop = AtomicBool::new(false);
        let run = |args: &[&str]| output_of(&cmd(), args, &dir, LIMIT, &stop);
        let said = run(&["echo", "hello"]).unwrap();
        assert_eq!(String::from_utf8_lossy(&said).trim(), "hello");
        assert_eq!(run(&["exit", "3"]), None);
        let nothing = Program::new(dir.join("no such file.exe"), Vec::new());
        assert_eq!(output_of(&nothing, &[], &dir, LIMIT, &stop), None);
    }

    #[test]
    fn it_is_ended_when_it_takes_too_long_and_when_the_window_closes() {
        let root = std::env::var_os("SystemRoot").unwrap();
        let ping = Program::new(PathBuf::from(root).join(r"System32\ping.exe"), Vec::new());
        let args = ["-n", "20", "127.0.0.1"];
        let dir = std::env::temp_dir();
        for (limit, stop) in [(Duration::from_millis(200), false), (LIMIT, true)] {
            let started = Instant::now();
            let stop = AtomicBool::new(stop);
            assert_eq!(output_of(&ping, &args, &dir, limit, &stop), None);
            assert!(started.elapsed() < Duration::from_secs(10));
        }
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
}
