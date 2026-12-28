//! Where Agent usage gets its data: `dolf_usage` reads the logs Claude Code and Codex leave on
//! this computer (security rule S26) on a `dolf-usage` thread, only when it is asked to:
//!
//! - when the view is opened or becomes the active tab, and with F5;
//! - when an agent in a pane stops working while the view is the active tab.
//!
//! One thread at a time; a request made meanwhile is served when it ends. The thread runs below
//! the normal priority, hands its result to the UI through [`Shared::usage`] and ends: nothing is
//! left at rest. It is detached, since a slow disk must not hold up closing the window, and
//! [`Shared::shutdown`] tells it to stop.
//!
//! Only counts, bytes and milliseconds are logged, never a model, a path or an amount (D24).

mod data;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use dolf_config::Config;
use dolf_platform::paths;
use dolf_ui::views::usage::{UsageData, UsageSource};
use dolf_usage::{LocalClock, Roots, scan};
use dolf_window::{Control, Waker};
use tracing::{info, warn};

use super::agents::Activity;
use super::tabs::Tab;
use super::{Shared, Terminal, lock};
use crate::Options;
use data::{time, view_data};

/// What is read, and where the sums are kept.
#[derive(Clone, Debug)]
pub(crate) struct Logs {
    roots: Roots,
    /// `usage.json`; `None` without a data folder.
    cache: Option<PathBuf>,
}

/// The logs to read: the user's, or those under `home` in the test directory (a test never reads
/// the user's). `None` if the user turned it off, in a measurement run (`--metrics-dir`), which
/// must not depend on them, and with the sample data (`--dev-usage-fixture`).
pub(crate) fn logs(config: &Config, options: &Options) -> Option<Logs> {
    if !config.agent_usage || options.metrics_dir.is_some() {
        return None;
    }
    #[cfg(debug_assertions)]
    if options.dev_usage_fixture {
        return None;
    }
    #[cfg(debug_assertions)]
    if let Some(dir) = options
        .test_host_dir
        .as_ref()
        .or(options.test_state_dir.as_ref())
    {
        return Some(Logs {
            roots: Roots::new(&dir.join("home"), None, None),
            cache: Some(dir.join("usage.json")),
        });
    }
    Some(Logs {
        roots: Roots::new(
            &paths::home_dir()?,
            std::env::var_os("CLAUDE_CONFIG_DIR").as_deref(),
            std::env::var_os("CODEX_HOME").as_deref(),
        ),
        cache: paths::data_dir().map(|dir| dir.join("usage.json")),
    })
}

/// What a reading ended with.
#[derive(Debug)]
pub(crate) struct Reading {
    data: UsageData,
    source: UsageSource,
}

/// The readings of the logs; at most one at a time.
#[derive(Debug, Default)]
pub(crate) struct Reader {
    /// `None`: nothing is ever read.
    logs: Option<Logs>,
    running: bool,
    /// Asked for while one was running.
    again: bool,
}

impl Reader {
    pub(crate) fn new(logs: Option<Logs>) -> Reader {
        Reader {
            logs,
            ..Reader::default()
        }
    }

    /// Where the data of a view just opened stands.
    pub(crate) fn source(&self) -> UsageSource {
        match self.logs {
            Some(_) => UsageSource::Reading,
            None => UsageSource::Off,
        }
    }

    /// Asks for a reading: the logs to read now, or `None` if there are none or one is running.
    fn start(&mut self) -> Option<Logs> {
        let logs = self.logs.as_ref()?;
        if self.running {
            self.again = true;
            return None;
        }
        self.running = true;
        Some(logs.clone())
    }

    /// The reading ended; whether another one was asked for meanwhile.
    fn finish(&mut self) -> bool {
        self.running = false;
        std::mem::take(&mut self.again)
    }
}

/// Reads the logs on a thread of its own.
fn spawn(shared: &Arc<Shared>, waker: &Waker, logs: Logs) {
    let thread_shared = Arc::clone(shared);
    let thread_waker = waker.clone();
    let spawned = thread::Builder::new()
        .name("dolf-usage".into())
        .spawn(move || {
            dolf_platform::time::lower_thread_priority();
            let stop = &thread_shared.usage_stop;
            // The panic hook logs where; the view says that it failed.
            let reading =
                catch_unwind(AssertUnwindSafe(|| read(&logs, stop))).unwrap_or_else(|_| failed());
            if stop.load(Ordering::Relaxed) {
                return;
            }
            *lock(&thread_shared.usage) = Some(reading);
            thread_waker.wake();
        });
    if let Err(err) = spawned {
        warn!(code = err.raw_os_error(), "usage reader not started");
        *lock(&shared.usage) = Some(failed());
        waker.wake();
    }
}

fn failed() -> Reading {
    Reading {
        data: UsageData::default(),
        source: UsageSource::Failed,
    }
}

fn read(logs: &Logs, stop: &AtomicBool) -> Reading {
    let started = Instant::now();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0);
    let mut clock = LocalClock::system(now_ms);
    let Some(usage) = scan(&logs.roots, logs.cache.as_deref(), &mut clock, stop) else {
        return failed();
    };
    info!(
        logs = usage.stats.logs,
        read = usage.stats.read,
        bytes = usage.stats.bytes,
        failed = usage.stats.failed,
        ms = started.elapsed().as_millis(),
        "agent logs read"
    );
    Reading {
        data: view_data(&usage, &mut clock),
        source: UsageSource::Read(time(clock.local(now_ms))),
    }
}

impl Terminal {
    /// Reads the logs again if Agent usage is the active tab. The view keeps what it shows until
    /// the reading ends.
    pub(super) fn refresh_usage(&mut self) {
        if self.tabs.active().and_then(Tab::usage).is_none() {
            return;
        }
        if let Some(logs) = self.usage.start() {
            spawn(&self.shared, &self.waker, logs);
        }
    }

    /// Takes the reading that ended, if any, to the open view.
    pub(super) fn on_usage(&mut self) -> Control {
        let Some(reading) = lock(&self.shared.usage).take() else {
            return Control::Idle;
        };
        if self.usage.finish() {
            self.refresh_usage();
        }
        let active = self.tabs.active().map(|tab| tab.id);
        let Some(tab) = self.tabs.usage_tab_mut() else {
            return Control::Idle;
        };
        let shown = active == Some(tab.id);
        if let Some(view) = tab.usage_mut() {
            view.set_data(reading.data, reading.source);
        }
        if shown { self.redraw() } else { Control::Idle }
    }

    /// How many panes have an agent at work.
    pub(super) fn working(&self) -> usize {
        self.tabs
            .panes()
            .filter(|p| p.agent.activity() == Activity::Working)
            .count()
    }
}

#[cfg(test)]
mod tests;
