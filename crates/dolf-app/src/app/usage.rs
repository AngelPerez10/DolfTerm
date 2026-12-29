//! Where Agent usage gets its data: `dolf_usage` reads the logs Claude Code and Codex leave on
//! this computer (security rule S26) on a `dolf-usage` thread, only when it is asked to:
//!
//! - when the view is opened or becomes the active tab, and with F5;
//! - when installed agents are first known, at the end of a turn, or when a
//!   footer tooltip opens with a stale reading.
//!
//! The same thread then asks Claude Code for the limits of the plan, if it is time ([`claude`]).
//!
//! One thread at a time; a request made meanwhile is served when it ends. The thread runs below
//! the normal priority, hands its result to the UI through [`Shared::usage`] and ends: nothing is
//! left at rest. It is detached, since a slow disk must not hold up closing the window, and
//! [`Shared::shutdown`] tells it to stop.
//!
//! Only counts, bytes and milliseconds are logged, never a model, a path or an amount (D24).

mod claude;
mod data;

use dolf_ui::chrome::sidebar::quota::Meters;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dolf_config::Config;
use dolf_platform::{RealSystem, paths};
use dolf_ui::views::usage::{UsageData, UsageSource};
use dolf_usage::{LocalClock, Roots, claude_plan, pace, scan};
use dolf_window::{Control, Waker};
use tracing::{info, warn};

use super::tabs::Tab;
use super::{Shared, Terminal, lock};
use crate::Options;
use claude::Claude;
use data::{time, view_data};

/// Current Unix seconds for expiry, fail closed on an invalid clock.
pub(super) fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(i64::MAX)
}

/// What is read, and where the sums are kept.
#[derive(Clone, Debug)]
pub(crate) struct Logs {
    roots: Roots,
    /// `usage.json`; `None` without a data folder.
    cache: Option<PathBuf>,
    /// Claude Code, to ask it for the limits of the plan. `None` in a test.
    claude: Option<Arc<Claude>>,
}

impl Logs {
    fn folder(&self) -> Option<&Path> {
        self.cache.as_deref().and_then(Path::parent)
    }

    /// Whether Claude Code said the limits of the plan now.
    fn ask_claude(&self, stop: &AtomicBool) -> bool {
        let (Some(claude), Some(dir)) = (&self.claude, self.folder()) else {
            return false;
        };
        let ask = AssertUnwindSafe(|| claude.ask(&RealSystem, dir, stop));
        catch_unwind(ask).unwrap_or(false)
    }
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
            claude: None,
        });
    }
    Some(Logs {
        roots: Roots::from_env(&paths::home_dir()?),
        cache: paths::data_dir().map(|dir| dir.join("usage.json")),
        claude: Some(Arc::default()),
    })
}

/// What a reading ended with.
#[derive(Debug)]
pub(crate) struct Reading {
    data: UsageData,
    source: UsageSource,
    meters: Arc<Meters>,
}

/// The readings of the logs; at most one at a time.
#[derive(Debug, Default)]
pub(crate) struct Reader {
    /// `None`: nothing is ever read.
    logs: Option<Logs>,
    running: bool,
    /// Asked for while one was running.
    again: bool,
    pub(super) meters: Arc<Meters>,
    last_read: Option<Instant>,
}

impl Reader {
    pub(crate) fn new(logs: Option<Logs>) -> Reader {
        let source = if logs.is_some() {
            UsageSource::Reading
        } else {
            UsageSource::Off
        };
        Reader {
            meters: Arc::new(Meters::new(&UsageData::default(), source, |_, _| None)),
            logs,
            ..Reader::default()
        }
    }

    pub(super) fn for_window(config: &Config, options: &Options) -> Self {
        #[cfg(debug_assertions)]
        if options.dev_usage_fixture && config.agent_usage {
            let meters = Meters::new(
                &dolf_ui::views::usage::fixture(),
                UsageSource::Read("Sample data".into()),
                |_, _| Some(i64::MAX),
            );
            let paces = data::sample_paces(now_seconds().saturating_mul(1000));
            let meters = paces
                .into_iter()
                .fold(meters, |m, (logo, pace)| m.with_pace(logo, pace));
            return Self {
                meters: Arc::new(meters),
                ..Self::default()
            };
        }
        Self::new(logs(config, options))
    }

    fn stale(&self, now: Instant) -> bool {
        !self.running
            && self
                .last_read
                .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(15))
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
        self.last_read = Some(Instant::now());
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
            // What is known is on the screen already; this takes seconds.
            if logs.ask_claude(stop) && !stop.load(Ordering::Relaxed) {
                thread_shared.plan_read.store(true, Ordering::Relaxed);
                thread_waker.wake();
            }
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
        meters: Arc::new(Meters::new(
            &UsageData::default(),
            UsageSource::Failed,
            |_, _| None,
        )),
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
    let Some(mut usage) = scan(&logs.roots, logs.cache.as_deref(), &mut clock, stop) else {
        return failed();
    };
    info!(
        logs = usage.stats.logs,
        read = usage.stats.read,
        bytes = usage.stats.bytes,
        failed = usage.stats.failed,
        partial = usage.stats.partial,
        ms = started.elapsed().as_millis(),
        "agent logs read"
    );
    let mut paces = Vec::new();
    if let Some(dir) = logs.folder() {
        let now = now_ms / 1000;
        usage.limits.extend(claude_plan::limits(dir, now));
        paces = pace::record(dir, &usage.limits, now);
    }
    let data = view_data(&usage, &mut clock);
    let stamp = time(clock.local(now_ms));
    let meters = data::meters(&usage, &data, &stamp, paces, &mut clock);
    Reading {
        data,
        source: UsageSource::Read(stamp),
        meters: Arc::new(meters),
    }
}

impl Terminal {
    /// Reads the logs again if Agent usage is the active tab. The view keeps what it shows until
    /// the reading ends.
    pub(super) fn refresh_usage(&mut self) {
        if self.tabs.active().and_then(Tab::usage).is_none() {
            return;
        }
        self.read_usage();
    }

    /// Reuse the same worker and cached totals as Agent usage. A hover is a
    /// single event, not a timer, and moving between icons reuses the reading.
    pub(super) fn refresh_meters(&mut self, now: Instant) {
        if self.usage.stale(now) {
            self.read_usage();
        }
    }

    pub(super) fn read_usage(&mut self) {
        if let Some(logs) = self.usage.start() {
            spawn(&self.shared, &self.waker, logs);
        }
    }

    /// Takes the reading that ended, if any, to the open view.
    pub(super) fn on_usage(&mut self) -> Control {
        if self.shared.plan_read.swap(false, Ordering::Relaxed) {
            self.read_usage();
        }
        let Some(reading) = lock(&self.shared.usage).take() else {
            return Control::Idle;
        };
        self.usage.meters = reading.meters;
        if self.usage.finish() {
            self.read_usage();
        }
        let Some(tab) = self.tabs.usage_tab_mut() else {
            return self.redraw();
        };
        if let Some(view) = tab.usage_mut() {
            view.set_data(reading.data, reading.source);
        }
        self.redraw()
    }
}

#[cfg(test)]
mod tests;
