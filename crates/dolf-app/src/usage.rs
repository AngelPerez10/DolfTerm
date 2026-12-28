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

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use dolf_config::Config;
use dolf_platform::paths;
use dolf_render::LogoId;
use dolf_ui::views::usage::{Provider, UsageData, UsageLimit, UsageRecord, UsageSource};
use dolf_usage::{
    Agent, LocalClock, LocalTime, PlanLimit, Roots, Usage, month_and_day, scan, weekday_of,
};
use dolf_window::{Control, Waker};
use tracing::{info, warn};

use super::agents::Activity;
use super::tabs::Tab;
use super::{Shared, Terminal, lock};
use crate::Options;

/// The agents in the order [`UsageData::agents`] has them, always both: the filter is an index,
/// so it means the same after every reading.
const AGENTS: [(Agent, &str, LogoId); 2] = [
    (Agent::Claude, "Claude Code", LogoId::Claude),
    (Agent::Codex, "Codex CLI", LogoId::OpenAi),
];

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

/// What the view shows of `usage`.
fn view_data(usage: &Usage, clock: &mut LocalClock) -> UsageData {
    let now_ms = clock.now_ms();
    let today = clock.local(now_ms).day;
    let mut models: Vec<(String, Provider)> = Vec::new();
    let mut records = Vec::with_capacity(usage.rows.len());
    for row in &usage.rows {
        // A clock that was ahead: those hours are today's.
        let Ok(days_ago) = u16::try_from(today.saturating_sub(row.day).max(0)) else {
            continue;
        };
        let model = models
            .iter()
            .position(|(m, _)| *m == row.model)
            .unwrap_or_else(|| {
                models.push((row.model.clone(), provider(&row.model)));
                models.len() - 1
            });
        records.push(UsageRecord {
            days_ago,
            weekday: weekday_of(row.day),
            hour: row.hour,
            agent: agent_index(row.agent),
            model,
            input: row.input,
            cached_input: row.cached,
            output: row.output,
            turns: row.turns,
            tasks: row.tasks,
            ms: row.ms,
            cost_nano: row.cost_nano,
            unpriced: row.unpriced,
        });
    }
    UsageData {
        agents: AGENTS
            .iter()
            .map(|&(_, name, logo)| (name.to_owned(), logo))
            .collect(),
        models,
        records,
        limits: usage
            .limits
            .iter()
            .filter_map(|l| view_limit(l, clock))
            .collect(),
    }
}

fn agent_index(agent: Agent) -> usize {
    AGENTS.iter().position(|a| a.0 == agent).unwrap_or(0)
}

/// The company of a model, by the way it names them.
fn provider(model: &str) -> Provider {
    let is = |names: &[&str]| names.iter().any(|n| model.starts_with(n));
    if is(&["claude"]) {
        Provider::Anthropic
    } else if is(&["gpt", "codex", "o1", "o3", "o4"]) {
        Provider::OpenAi
    } else if is(&["gemini"]) {
        Provider::Google
    } else {
        Provider::Other
    }
}

/// `limit` in words; `None` once its window started again, since nobody told what is spent now.
fn view_limit(limit: &PlanLimit, clock: &mut LocalClock) -> Option<UsageLimit> {
    let resets_ms = limit.resets_at.checked_mul(1000)?;
    if resets_ms <= clock.now_ms() {
        return None;
    }
    let window = match limit.window_minutes {
        10_080 => "weekly".to_owned(),
        1440 => "daily".to_owned(),
        m if m % 1440 == 0 => format!("{} days", m / 1440),
        60 => "1 hour".to_owned(),
        m if m % 60 == 0 => format!("{} hours", m / 60),
        m => format!("{m} min"),
    };
    let now = clock.now_ms();
    let (today, at) = (clock.local(now), clock.local(resets_ms));
    Some(UsageLimit {
        agent: agent_index(limit.agent),
        // The plan's main limit goes by the agent's own name.
        window: if limit.id == "codex" {
            window
        } else {
            format!("{} {window}", limit.id)
        },
        used_permille: limit.used_permille,
        resets: if at.day == today.day {
            time(at)
        } else {
            format!("{} {}", date(at.day), time(at))
        },
    })
}

fn time(t: LocalTime) -> String {
    format!("{:02}:{:02}", t.hour, t.minute)
}

/// "Sun 4 Jan".
fn date(day: i32) -> String {
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (month, of_month) = month_and_day(day);
    let name = |names: &[&'static str], i: u8| names.get(usize::from(i)).copied().unwrap_or("");
    format!(
        "{} {of_month} {}",
        name(&DAYS, weekday_of(day)),
        name(&MONTHS, month.saturating_sub(1))
    )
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
mod tests {
    use super::*;
    use dolf_usage::Row;

    const NOW: i64 = 1_798_480_436_045; // Monday 2026-12-28, 17:53:56 UTC

    fn clock() -> LocalClock {
        LocalClock::with_offset(NOW, |_| Some(-360))
    }

    fn today() -> i32 {
        i32::try_from(NOW / 86_400_000).unwrap()
    }

    fn row(agent: Agent, model: &str, day: i32) -> Row {
        Row {
            agent,
            model: model.to_owned(),
            day,
            hour: 11,
            input: 100,
            cached: 90,
            output: 5,
            turns: 2,
            tasks: 1,
            ms: 1000,
            cost_nano: 42,
            unpriced: 1,
        }
    }

    #[test]
    fn rows_become_the_records_of_the_view() {
        let usage = Usage {
            rows: vec![
                row(Agent::Claude, "claude-opus-5-6", today()),
                row(Agent::Codex, "gpt-6.3-astra", today() - 9),
                row(Agent::Codex, "claude-opus-5-6", today() + 1),
                row(Agent::Codex, "gpt-6.3-astra", today() - 100_000),
            ],
            ..Usage::default()
        };
        let d = view_data(&usage, &mut clock());
        let names: Vec<&str> = d.agents.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(names, ["Claude Code", "Codex CLI"]);
        assert_eq!(
            d.models,
            [
                ("claude-opus-5-6".to_owned(), Provider::Anthropic),
                ("gpt-6.3-astra".to_owned(), Provider::OpenAi)
            ]
        );
        let got: Vec<_> = d
            .records
            .iter()
            .map(|r| (r.days_ago, r.weekday, r.agent, r.model))
            .collect();
        // The future counts as today; what is too old to say how old is left out.
        assert_eq!(got, [(0, 0, 0, 0), (9, 5, 1, 1), (0, 1, 1, 0)]);
        let r = &d.records[0];
        assert_eq!(
            (r.input, r.cached_input, r.output, r.ms),
            (100, 90, 5, 1000)
        );
        assert_eq!((r.turns, r.tasks, r.cost_nano, r.unpriced), (2, 1, 42, 1));
    }

    #[test]
    fn both_agents_are_listed_without_any_data() {
        assert_eq!(view_data(&Usage::default(), &mut clock()).agents.len(), 2);
    }

    #[test]
    fn limits_are_told_in_local_time_until_they_reset() {
        let limit = |id: &str, window_minutes, resets_at| PlanLimit {
            agent: Agent::Codex,
            id: id.to_owned(),
            window_minutes,
            used_permille: 20,
            resets_at,
            seen_ms: NOW,
        };
        let now = NOW / 1000;
        let shown = |l: PlanLimit| view_limit(&l, &mut clock()).map(|l| (l.window, l.resets));
        let some = |w: &str, r: &str| Some((w.to_owned(), r.to_owned()));
        // 17:53 UTC is 11:53 there.
        let soon = limit("codex", 300, now + 3600);
        assert_eq!(shown(soon), some("5 hours", "12:53"));
        let week = limit("codex", 10_080, now + 6 * 86_400);
        assert_eq!(shown(week), some("weekly", "Sun 3 Jan 11:53"));
        let other = limit("gpt-6.3-astra", 90, now + 60);
        assert_eq!(shown(other), some("gpt-6.3-astra 90 min", "11:54"));
        assert_eq!(shown(limit("codex", 300, now)), None);
        assert_eq!(shown(limit("codex", 300, i64::MAX)), None);
    }

    #[test]
    fn providers_go_by_the_name_of_the_model() {
        for (model, p) in [
            ("claude-haiku-5-5", Provider::Anthropic),
            ("gpt-5.1-codex-max", Provider::OpenAi),
            ("o3", Provider::OpenAi),
            ("gemini-3.8-flash", Provider::Google),
            ("other", Provider::Other),
            ("glm-5", Provider::Other),
        ] {
            assert_eq!(provider(model), p, "{model}");
        }
    }

    #[test]
    fn one_reading_at_a_time_and_none_is_lost() {
        let logs = Logs {
            roots: Roots::default(),
            cache: None,
        };
        let mut r = Reader::new(Some(logs));
        assert_eq!(r.source(), UsageSource::Reading);
        assert!(r.start().is_some());
        assert!(r.start().is_none() && r.start().is_none());
        assert!(r.finish(), "one more was asked for");
        assert!(r.start().is_some());
        assert!(!r.finish());

        let mut off = Reader::new(None);
        assert_eq!(off.source(), UsageSource::Off);
        assert!(off.start().is_none());
    }

    #[test]
    fn the_users_logs_are_left_alone_when_they_must_be() {
        let on = Config::default();
        let off = Config {
            agent_usage: false,
            ..Config::default()
        };
        assert!(logs(&off, &Options::default()).is_none());
        let dir = PathBuf::from(r"C:\t");
        let metrics = Options {
            metrics_dir: Some(dir.clone()),
            ..Options::default()
        };
        assert!(logs(&on, &metrics).is_none());
        let fixture = Options {
            dev_usage_fixture: true,
            ..Options::default()
        };
        assert!(logs(&on, &fixture).is_none());
        let host = Options {
            test_host_dir: Some(dir.clone()),
            ..Options::default()
        };
        let state = Options {
            test_state_dir: Some(dir.clone()),
            ..Options::default()
        };
        for options in [host, state] {
            let logs = logs(&on, &options).unwrap();
            assert_eq!(logs.roots, Roots::new(&dir.join("home"), None, None));
            assert_eq!(logs.cache, Some(dir.join("usage.json")));
        }
    }
}
