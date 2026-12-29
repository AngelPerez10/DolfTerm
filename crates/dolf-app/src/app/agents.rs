//! The agent status of a tab, as a pure state machine fed by the UI thread (spec
//! 2026-11-26, «Decisiones»): which agent of [`AGENTS`] runs in the session and whether it is
//! working or done. Every method takes the current time explicitly, so the tests use synthetic
//! instants; the caller turns [`AgentTrack::deadline`] into a wake-up of the `dolf-deadline`
//! thread.

use std::time::{Duration, Instant};

mod turn;

use dolf_term::ProgressReport;
use dolf_ui::AGENTS;

/// Output within this time after user input (or activating the tab) is echo or a redraw, not
/// the agent working.
pub(crate) const ECHO_WINDOW: Duration = Duration::from_millis(500);

/// Time without output after which an agent without `OSC 9;4` counts as done.
pub(crate) const CALM: Duration = Duration::from_secs(3);

/// Time between two frames of the spinner (about 10 fps).
pub(crate) const SPINNER_FRAME: Duration = Duration::from_millis(100);

/// Frames of one turn of the spinner.
const SPINNER_PHASES: u64 = 8;

/// Executable image names of the agents, by name in [`AGENTS`]. Only the verified ones.
const AGENT_EXES: [(&str, &str); 2] = [("claude.exe", "claude"), ("codex.exe", "codex")];

/// The index in [`AGENTS`] of the agent whose executable is `exe` (a file name, compared
/// without regard to case), if it is one of the known ones.
pub(crate) fn agent_of_exe(exe: &str) -> Option<usize> {
    let (_, name) = AGENT_EXES
        .iter()
        .find(|(file, _)| file.eq_ignore_ascii_case(exe))?;
    AGENTS.iter().position(|(n, _)| n == name)
}

/// What the agent of a tab is doing, as the sidebar shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Activity {
    /// No agent, or nothing to report.
    Idle,
    /// The agent is producing output or reported progress.
    Working,
    /// The agent stopped; shown until the user looks at the tab.
    Done,
    /// The user looked, and the agent has not been put to work since.
    Waiting,
}

/// What the user did to a session. Every kind opens the echo window; only [`InputKind::Key`]
/// and [`InputKind::Paste`] clear [`Activity::Done`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputKind {
    Key,
    Paste,
    Resize,
    Focus,
    /// A mouse report or the wheel sent as arrow keys on the alternate screen: the application
    /// redraws, but the user has not acted on a finished run.
    Pointer,
}

/// The agent status of one tab.
#[derive(Debug, Clone, Default)]
pub(crate) struct AgentTrack {
    /// The agent detected in the session, as an index in [`AGENTS`].
    agent: Option<usize>,
    turn: turn::Turn,
    /// None is Idle.
    activity: Option<Activity>,
    /// An `OSC 9;4` arrived during this run of the agent: from then on only it decides.
    latched: bool,
    /// Output before this instant is ignored (echo of user input).
    quiet_until: Option<Instant>,
    /// When an output-driven Working turns into Done.
    calm_at: Option<Instant>,
    /// When the session has been calm long enough for one more process snapshot (to see whether
    /// the agent is still there). Kept in both modes, latched or not.
    check_at: Option<Instant>,
}

impl AgentTrack {
    /// The session wrote output.
    pub(crate) fn on_output(&mut self, now: Instant) {
        if self.agent.is_none() {
            return;
        }
        // Any output, echo included, postpones the post-calm check.
        self.check_at = Some(now + CALM);
        if !self.turn.submitted || self.latched || self.quiet_until.is_some_and(|q| now < q) {
            return;
        }
        self.activity = Some(Activity::Working);
        self.calm_at = Some(now + CALM);
    }

    /// The user acted on the session (a key, a paste, a resize, a focus change or the pointer).
    pub(crate) fn on_user_input(&mut self, now: Instant, kind: InputKind) {
        // The focus moves once; the rest can go on for as long as the user wants, hiding output.
        self.input(
            now,
            if kind == InputKind::Focus {
                ECHO_WINDOW
            } else {
                CALM
            },
        );
        if matches!(kind, InputKind::Key | InputKind::Paste) {
            self.clear_done();
        }
    }

    /// The tab became the active one.
    pub(crate) fn on_activate(&mut self, now: Instant) {
        self.input(now, ECHO_WINDOW);
        self.clear_done();
    }

    /// Opens the echo window. While output drives Working, the calm ends at least `hold` after the
    /// input: the output it hides is not counted, so the calm must not end in the middle of typing.
    fn input(&mut self, now: Instant, hold: Duration) {
        self.quiet_until = Some(now + ECHO_WINDOW);
        if let Some(at) = &mut self.calm_at {
            *at = (*at).max(now + hold);
        }
    }

    /// The session reported `OSC 9;4` progress. Ignored without an agent (it is the shell's).
    ///
    /// States 1, 3 and 4 are Working. States 0 and 2 end a Working run as Done; they do not
    /// turn Idle into Done, so a reset sent at start-up (or after Done was seen) shows nothing.
    /// A report that coalesced a working state and then an end (both arrived before the UI took
    /// them) is that run: Working, then Done.
    pub(crate) fn on_progress(&mut self, p: impl Into<ProgressReport>, _now: Instant) {
        if self.agent.is_none() {
            return;
        }
        let p = p.into();
        // A startup reset is not evidence of progress support. It must not silence
        // later output from a submitted turn.
        if !p.worked && self.activity != Some(Activity::Working) {
            return;
        }
        self.latched = true;
        self.calm_at = None;
        if p.worked {
            self.activity = Some(Activity::Working);
        }
        if !p.last.is_working() && self.activity == Some(Activity::Working) {
            self.turn.submitted = false;
            self.activity = Some(Activity::Done);
        }
    }

    /// The process snapshot found `agent` (or none) in the session. A different agent, or none,
    /// starts a new run: Idle, with the `OSC 9;4` latch reset.
    pub(crate) fn on_agent(&mut self, agent: Option<usize>, _now: Instant) {
        if agent == self.agent {
            return;
        }
        self.agent = agent;
        self.turn.detected(agent);
        self.activity = None;
        self.latched = false;
        self.calm_at = None;
        self.check_at = None;
    }

    /// The next instant at which [`AgentTrack::on_deadline`] must run, if any: the earlier of
    /// the calm and the post-calm check. None without an agent.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        match (self.calm_at, self.check_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// When one more process snapshot is due because the session went calm ([`CALM`] after the
    /// last output while an agent is detected, latched or not), so an agent that died silently
    /// is cleared. Part of [`AgentTrack::deadline`]; on its own only the tests look at it.
    #[cfg(test)]
    pub(crate) fn snapshot_check_at(&self) -> Option<Instant> {
        self.check_at
    }

    /// The deadline (or a later instant) arrived. Returns whether the post-calm check came due:
    /// the caller then requests a process snapshot for the tab.
    pub(crate) fn on_deadline(&mut self, now: Instant) -> bool {
        if self.calm_at.is_some_and(|at| now >= at) {
            self.calm_at = None;
            self.turn.submitted = false;
            self.activity = Some(Activity::Done);
        }
        let check = self.check_at.is_some_and(|at| now >= at);
        if check {
            self.check_at = None;
        }
        check
    }

    /// The agent detected in the session, as an index in [`AGENTS`].
    pub(crate) fn agent(&self) -> Option<usize> {
        self.agent
    }

    /// What the agent is doing; always [`Activity::Idle`] without an agent.
    pub(crate) fn activity(&self) -> Activity {
        match (self.agent, self.activity) {
            (Some(_), Some(a)) => a,
            _ => Activity::Idle,
        }
    }

    fn clear_done(&mut self) {
        if self.activity == Some(Activity::Done) {
            self.activity = Some(Activity::Waiting);
        }
    }
}

/// When the next spinner frame is due: [`SPINNER_FRAME`] after the `last` one, or `now` if that
/// is already past. None while no visible row is Working or the window is minimized, so no
/// frame is ever scheduled at rest.
pub(crate) fn spinner_due(
    any_working_visible: bool,
    minimized: bool,
    last: Instant,
    now: Instant,
) -> Option<Instant> {
    (any_working_visible && !minimized).then(|| (last + SPINNER_FRAME).max(now))
}

/// The one deadline the `dolf-deadline` thread waits for: the earliest of the `tracks`'
/// deadlines and the `spinner`'s next frame. None when nothing is pending (no agent, no frame),
/// so an app without agents never wakes.
pub(crate) fn next_deadline<'a>(
    tracks: impl IntoIterator<Item = &'a AgentTrack>,
    spinner: Option<Instant>,
) -> Option<Instant> {
    tracks
        .into_iter()
        .filter_map(AgentTrack::deadline)
        .chain(spinner)
        .min()
}

/// The phase (0-7) of the spinner after `frames` frames.
pub(crate) fn spinner_phase(frames: u64) -> u8 {
    // Always below 8, so the conversion never fails.
    u8::try_from(frames % SPINNER_PHASES).unwrap_or(0)
}

#[cfg(test)]
mod tests;
