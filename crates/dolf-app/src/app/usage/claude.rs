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
use dolf_platform::drives::is_fixed;
use dolf_platform::fsutil::{read_bounded, write_atomic};
use dolf_platform::job::Job;
use dolf_session::Program;
use dolf_usage::claude_plan::{Answer, keep};
use tracing::{debug, info, warn};

use crate::agent_cli;
use crate::app::lock;

/// Two processes and a request of Claude Code each time: it does not have to be the last minute.
const BETWEEN: Duration = Duration::from_mins(3);
/// The same after a failure (the network may not be up yet), this many times.
const AFTER_FAILING: Duration = Duration::from_secs(30);
const MAX_SOON: u32 = 3;
/// After this many answers that look like the ones of a task, it is not asked again.
const MAX_ODD: u32 = 2;
/// The version of Claude Code that took the question for a task.
const TASK: &str = "claude-quota.skip";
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

/// The questions made in this session.
#[derive(Debug, Default)]
struct Turns {
    asked: Option<Instant>,
    /// Without limits, one after another.
    failed: u32,
    /// Of those, the ones that took too long or said too much, as a task does.
    odd: u32,
}

#[derive(Debug, Default)]
pub(super) struct Claude(Mutex<Turns>);

impl Claude {
    /// Whether to ask now; then it counts as asked.
    fn take_turn(&self, now: Instant) -> bool {
        let mut turns = lock(&self.0);
        let wait = if (1..=MAX_SOON).contains(&turns.failed) {
            AFTER_FAILING
        } else {
            BETWEEN
        };
        let due = turns.odd < MAX_ODD
            && turns
                .asked
                .is_none_or(|t| now.saturating_duration_since(t) >= wait);
        if due {
            turns.asked = Some(now);
        }
        due
    }

    /// Asks, if it is time and Claude Code is installed, and keeps in `dir` what it says. Whether
    /// there is something new to read. It takes seconds: never on the UI thread.
    pub(super) fn ask(&self, system: &dyn SystemView, dir: &Path, stop: &AtomicBool) -> bool {
        if !self.take_turn(Instant::now()) {
            return false;
        }
        // It is run without the user asking for it: never from a network folder.
        let claude = agent_cli::installed("claude", system).filter(|c| is_fixed(&c.path));
        claude.is_some_and(|claude| self.question(&claude, dir, stop))
    }

    fn question(&self, claude: &Program, dir: &Path, stop: &AtomicBool) -> bool {
        let run = |args: &[&str]| output_of(claude, args, dir, LIMIT, stop);
        let Said::All(version) = run(&["--version"]) else {
            return self.failed(false);
        };
        let version = String::from_utf8_lossy(&version).trim().to_owned();
        if !answers_usage(&version) || takes_it_for_a_task(dir, &version) {
            debug!("this version of Claude Code does not say its limits");
            return false;
        }
        let started = Instant::now();
        let output = match run(&ASK) {
            Said::All(output) => output,
            Said::TooMuch => return self.failed(true),
            Said::Nothing => return self.failed(false),
        };
        match keep(&output, dir, super::now_seconds()) {
            Ok(Answer::Limits) => {
                info!(ms = started.elapsed().as_millis(), "plan limits read");
                let mut turns = lock(&self.0);
                (turns.failed, turns.odd) = (0, 0);
                true
            }
            Ok(Answer::Nothing) => self.failed(false),
            Ok(Answer::Task) => {
                warn!("Claude Code took the question for a task; not asked again");
                lock(&self.0).odd = MAX_ODD;
                if let Err(err) = write_atomic(&dir.join(TASK), version.as_bytes()) {
                    warn!(code = err.raw_os_error(), "not saved");
                }
                false
            }
            Err(err) => {
                warn!(code = err.raw_os_error(), "plan limits not saved");
                self.failed(false)
            }
        }
    }

    /// Always `false`: there is nothing new.
    fn failed(&self, odd: bool) -> bool {
        let mut turns = lock(&self.0);
        turns.failed = turns.failed.saturating_add(1);
        turns.odd = if odd { turns.odd + 1 } else { 0 };
        debug!(failed = turns.failed, odd, "Claude Code said no limits");
        false
    }
}

/// Whether this very `version` took the question for a task, now or in another session.
fn takes_it_for_a_task(dir: &Path, version: &str) -> bool {
    let kept = read_bounded(&dir.join(TASK), 256).ok().flatten();
    kept.is_some_and(|kept| kept == version)
}

/// Whether `version`, as "2.1.358 (Claude Code)", is [`SINCE`] or later.
fn answers_usage(version: &str) -> bool {
    let number = version.split_whitespace().next().unwrap_or_default();
    let parts: Vec<u32> = number.split('.').map_while(|p| p.parse().ok()).collect();
    parts.len() == SINCE.len() && parts.as_slice() >= SINCE.as_slice()
}

/// What a program said.
#[derive(Debug, PartialEq, Eq)]
enum Said {
    /// It ended, well or not, and this is all of it.
    All(Vec<u8>),
    /// It was too much, or took too long.
    TooMuch,
    /// It could not be run, or the window closed.
    Nothing,
}

/// What `program` writes with `args`, run in `folder` without a window nor anything to read, for
/// `limit` at most and until `stop` is set. Nothing that it started is left, even if this process
/// ends before.
fn output_of(
    program: &Program,
    args: &[&str],
    folder: &Path,
    limit: Duration,
    stop: &AtomicBool,
) -> Said {
    let started = Instant::now();
    let child = Command::new(&program.path)
        .args(&program.args)
        .args(args.iter().map(OsString::from))
        .current_dir(folder)
        // It would update itself in the middle of a question.
        .env("DISABLE_AUTOUPDATER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let Ok(mut child) = child else {
        return Said::Nothing;
    };
    let job = Job::with(&child);
    if job.is_err() && !matches!(child.try_wait(), Ok(Some(_))) {
        // Nothing would end it if this process did.
        let _ = child.kill();
        let _ = child.wait();
        return Said::Nothing;
    }
    let output = read_apart(&mut child);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                // What it left running could keep the pipe open.
                drop(job);
                let read = output.and_then(|o| o.recv_timeout(Duration::from_secs(1)).ok());
                return match read {
                    Some(Some(bytes)) => Said::All(bytes),
                    Some(None) => Said::TooMuch,
                    None => Said::Nothing,
                };
            }
            Ok(None) if stop.load(Ordering::Relaxed) => return Said::Nothing.after(&mut child),
            Ok(None) if started.elapsed() < limit => thread::sleep(LOOK),
            Ok(None) => return Said::TooMuch.after(&mut child),
            Err(_) => return Said::Nothing.after(&mut child),
        }
    }
}

impl Said {
    /// Ends `child` first.
    fn after(self, child: &mut Child) -> Said {
        let _ = child.kill();
        let _ = child.wait();
        self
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
mod tests;
