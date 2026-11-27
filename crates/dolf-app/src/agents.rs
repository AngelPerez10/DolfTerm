//! The agent status of a tab, as a pure state machine fed by the UI thread (spec
//! 2026-11-26, «Decisiones»): which agent of [`AGENTS`] runs in the session and whether it is
//! working or done. Every method takes the current time explicitly, so the tests use synthetic
//! instants; the caller turns [`AgentTrack::deadline`] into a wake-up of the `dolf-deadline`
//! thread.

use std::time::{Duration, Instant};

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
    /// Working or Done; None is Idle.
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
        if self.latched || self.quiet_until.is_some_and(|q| now < q) {
            return;
        }
        self.activity = Some(Activity::Working);
        self.calm_at = Some(now + CALM);
    }

    /// The user acted on the session (a key, a paste, a resize, a focus change or the pointer).
    pub(crate) fn on_user_input(&mut self, now: Instant, kind: InputKind) {
        self.input(now);
        if matches!(kind, InputKind::Key | InputKind::Paste) {
            self.clear_done();
        }
    }

    /// The tab became the active one.
    pub(crate) fn on_activate(&mut self, now: Instant) {
        self.input(now);
        self.clear_done();
    }

    /// Opens the echo window. While output drives Working, the calm also runs from the input:
    /// the output it hides is not counted, so the calm must not end in the middle of typing.
    fn input(&mut self, now: Instant) {
        self.quiet_until = Some(now + ECHO_WINDOW);
        if let Some(at) = &mut self.calm_at {
            *at = (*at).max(now + CALM);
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
        self.latched = true;
        self.calm_at = None;
        if p.worked {
            self.activity = Some(Activity::Working);
        }
        if !p.last.is_working() && self.activity == Some(Activity::Working) {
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
            self.activity = None;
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
mod tests {
    use std::time::{Duration, Instant};

    use dolf_term::{Progress, ProgressReport};

    use super::*;

    const CLAUDE: Option<usize> = Some(0);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// A track with an agent that went Working at `t0` and Done after the calm.
    fn done_at(t0: Instant) -> AgentTrack {
        let mut a = AgentTrack::default();
        a.on_agent(CLAUDE, t0);
        a.on_output(t0);
        a.on_deadline(t0 + CALM);
        assert_eq!(a.activity(), Activity::Done);
        a
    }

    #[test]
    fn output_then_calm_is_working_then_done() {
        let t0 = Instant::now();
        let mut a = AgentTrack::default();
        a.on_agent(CLAUDE, t0);
        assert_eq!(a.agent(), CLAUDE);
        assert_eq!(a.activity(), Activity::Idle);
        assert_eq!(a.deadline(), None);
        a.on_output(t0);
        assert_eq!(a.activity(), Activity::Working);
        assert_eq!(a.deadline(), Some(t0 + Duration::from_secs(3)));
        // More output pushes the calm back.
        a.on_output(t0 + ms(1000));
        assert_eq!(a.deadline(), Some(t0 + ms(4000)));
        a.on_deadline(t0 + ms(3500));
        assert_eq!(a.activity(), Activity::Working);
        a.on_deadline(t0 + ms(4000));
        assert_eq!(a.activity(), Activity::Done);
        assert_eq!(a.deadline(), None);
    }

    #[test]
    fn echo_after_input_is_not_activity() {
        let t0 = Instant::now();
        let mut a = done_at(t0);
        let t = t0 + ms(10_000);
        a.on_user_input(t, InputKind::Resize);
        a.on_output(t + ms(200));
        assert_eq!(a.activity(), Activity::Done);
        a.on_output(t + ms(600));
        assert_eq!(a.activity(), Activity::Working);
        // Focus and activation open the same window.
        let mut b = done_at(t0);
        b.on_user_input(t, InputKind::Focus);
        b.on_output(t + ms(499));
        assert_eq!(b.activity(), Activity::Done);
        b.on_activate(t);
        b.on_output(t + ms(300));
        assert_eq!(b.activity(), Activity::Idle);
    }

    #[test]
    fn key_or_activation_clears_done() {
        let t0 = Instant::now();
        let mut a = done_at(t0);
        a.on_user_input(t0 + ms(5000), InputKind::Key);
        assert_eq!(a.activity(), Activity::Idle);
        let mut a = done_at(t0);
        a.on_user_input(t0 + ms(5000), InputKind::Paste);
        assert_eq!(a.activity(), Activity::Idle);
        let mut a = done_at(t0);
        a.on_activate(t0 + ms(5000));
        assert_eq!(a.activity(), Activity::Idle);
        let mut a = done_at(t0);
        a.on_user_input(t0 + ms(5000), InputKind::Resize);
        a.on_user_input(t0 + ms(5000), InputKind::Focus);
        assert_eq!(a.activity(), Activity::Done);
        // A key while Working does not stop it.
        let mut w = AgentTrack::default();
        w.on_agent(CLAUDE, t0);
        w.on_output(t0);
        w.on_user_input(t0 + ms(100), InputKind::Key);
        assert_eq!(w.activity(), Activity::Working);
    }

    #[test]
    fn pointer_input_opens_the_echo_window_and_keeps_done() {
        let t0 = Instant::now();
        let mut a = done_at(t0);
        let t = t0 + ms(10_000);
        // A mouse report or a wheel turned into arrow keys makes a full-screen TUI redraw.
        a.on_user_input(t, InputKind::Pointer);
        assert_eq!(a.activity(), Activity::Done);
        a.on_output(t + ms(300));
        assert_eq!(a.activity(), Activity::Done);
        a.on_output(t + ms(600));
        assert_eq!(a.activity(), Activity::Working);
    }

    #[test]
    fn osc_latch_overrides_output_until_the_agent_changes() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut a = AgentTrack::default();
        a.on_agent(CLAUDE, t0);
        a.on_output(t0);
        a.on_progress(Progress::Indeterminate, t0 + ms(100));
        assert_eq!(a.activity(), Activity::Working);
        // The OSC decides: no calm to Done (only the post-calm check of the output at t0),
        // output and calm change nothing.
        assert_eq!(a.deadline(), Some(t0 + CALM));
        assert_eq!(a.snapshot_check_at(), Some(t0 + CALM));
        for n in 1..=10 {
            a.on_output(t0 + s(n));
        }
        a.on_deadline(t0 + s(20));
        assert_eq!(a.activity(), Activity::Working);
        a.on_progress(Progress::Clear, t0 + s(21));
        assert_eq!(a.activity(), Activity::Done);
        // Output does not bring Working back while latched.
        a.on_output(t0 + s(22));
        assert_eq!(a.activity(), Activity::Done);
        a.on_progress(Progress::Normal(40), t0 + s(23));
        assert_eq!(a.activity(), Activity::Working);
        // The same agent detected again keeps the latch.
        a.on_agent(CLAUDE, t0 + s(24));
        a.on_progress(Progress::Warning(50), t0 + s(24));
        assert_eq!(a.activity(), Activity::Working);
        // Only the check of the output at 22 s is pending.
        assert_eq!(a.deadline(), Some(t0 + s(22) + CALM));
        a.on_agent(None, t0 + s(25));
        assert_eq!(a.activity(), Activity::Idle);
        assert_eq!(a.agent(), None);
        // A new run without OSC: output rules again.
        let t1 = t0 + s(30);
        a.on_agent(CLAUDE, t1);
        a.on_output(t1);
        assert_eq!(a.activity(), Activity::Working);
        assert_eq!(a.deadline(), Some(t1 + CALM));
        a.on_deadline(t1 + CALM);
        assert_eq!(a.activity(), Activity::Done);
        // Switching to another agent also resets the latch.
        let mut b = AgentTrack::default();
        b.on_agent(CLAUDE, t0);
        b.on_progress(Progress::Indeterminate, t0);
        b.on_agent(Some(1), t0 + ms(10));
        assert_eq!(b.activity(), Activity::Idle);
        b.on_output(t0 + ms(20));
        assert_eq!(b.activity(), Activity::Working);
        assert_eq!(b.deadline(), Some(t0 + ms(20) + CALM));
    }

    #[test]
    fn typing_while_working_never_shows_done() {
        let t0 = Instant::now();
        let mut a = AgentTrack::default();
        a.on_agent(CLAUDE, t0);
        a.on_output(t0);
        // A key every 300 ms for 6 s; the agent's output in between falls in the echo window.
        let mut t = t0;
        for _ in 0..20 {
            t += ms(300);
            a.on_user_input(t, InputKind::Key);
            a.on_output(t + ms(100));
            a.on_deadline(t + ms(299));
            assert_eq!(a.activity(), Activity::Working);
        }
        // Typing stops: Done 3 s after the last key.
        assert_eq!(a.deadline(), Some(t + CALM));
        a.on_deadline(t + ms(2999));
        assert_eq!(a.activity(), Activity::Working);
        a.on_deadline(t + CALM);
        assert_eq!(a.activity(), Activity::Done);
        // Input after Done does not schedule a calm again.
        a.on_user_input(t + s(10), InputKind::Resize);
        a.on_deadline(t + s(20));
        assert_eq!(a.activity(), Activity::Done);
    }

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn calm_check_runs_in_both_modes_and_once() {
        let t0 = Instant::now();
        // Latched: no calm to Done, but a check 3 s after the last output.
        let mut a = AgentTrack::default();
        a.on_agent(CLAUDE, t0);
        assert_eq!(a.snapshot_check_at(), None);
        a.on_progress(Progress::Indeterminate, t0);
        assert_eq!(a.deadline(), None);
        a.on_output(t0 + s(1));
        a.on_output(t0 + s(2));
        assert_eq!(a.snapshot_check_at(), Some(t0 + s(2) + CALM));
        assert_eq!(a.deadline(), Some(t0 + s(5)));
        assert!(!a.on_deadline(t0 + s(4)));
        assert!(a.on_deadline(t0 + s(5)));
        // Once: the check is consumed, the latched state is unchanged.
        assert_eq!(a.deadline(), None);
        assert!(!a.on_deadline(t0 + s(60)));
        assert_eq!(a.activity(), Activity::Working);
        // Echo output also postpones the check.
        a.on_user_input(t0 + s(10), InputKind::Key);
        a.on_output(t0 + s(10) + ms(100));
        assert_eq!(a.snapshot_check_at(), Some(t0 + s(10) + ms(100) + CALM));
        // The agent going away drops it.
        a.on_agent(None, t0 + s(11));
        assert_eq!(a.deadline(), None);
        // Output mode: the check comes due with the calm.
        let mut b = AgentTrack::default();
        b.on_agent(CLAUDE, t0);
        b.on_output(t0);
        assert_eq!(b.snapshot_check_at(), Some(t0 + CALM));
        assert!(b.on_deadline(t0 + CALM));
        assert_eq!(b.activity(), Activity::Done);
        assert_eq!(b.deadline(), None);
    }

    #[test]
    fn error_state_counts_as_done() {
        let t0 = Instant::now();
        let mut a = AgentTrack::default();
        a.on_agent(CLAUDE, t0);
        a.on_progress(Progress::Normal(10), t0);
        a.on_progress(Progress::Error(30), t0 + ms(10));
        assert_eq!(a.activity(), Activity::Done);
    }

    #[test]
    fn a_run_coalesced_into_one_report_still_ends_in_done() {
        let t0 = Instant::now();
        let mut a = AgentTrack::default();
        a.on_agent(CLAUDE, t0);
        // `9;4;3` and `9;4;0` arrived before the UI took the slot.
        a.on_progress(
            ProgressReport {
                last: Progress::Clear,
                worked: true,
            },
            t0,
        );
        assert_eq!(a.activity(), Activity::Done);
        // A report that ends in Working stays Working.
        let mut b = AgentTrack::default();
        b.on_agent(CLAUDE, t0);
        b.on_progress(
            ProgressReport {
                last: Progress::Indeterminate,
                worked: true,
            },
            t0,
        );
        assert_eq!(b.activity(), Activity::Working);
        // A reset alone still shows nothing.
        let mut c = AgentTrack::default();
        c.on_agent(CLAUDE, t0);
        c.on_progress(Progress::Clear, t0);
        assert_eq!(c.activity(), Activity::Idle);
    }

    #[test]
    fn no_agent_means_idle_whatever_happens() {
        let t0 = Instant::now();
        let mut a = AgentTrack::default();
        a.on_output(t0);
        a.on_progress(Progress::Indeterminate, t0);
        a.on_progress(Progress::Clear, t0 + ms(10));
        a.on_deadline(t0 + Duration::from_secs(10));
        a.on_activate(t0);
        assert_eq!(a.activity(), Activity::Idle);
        assert_eq!(a.deadline(), None);
        // An OSC from the shell before the agent does not latch its run.
        a.on_agent(CLAUDE, t0 + ms(20));
        a.on_output(t0 + Duration::from_secs(20));
        assert_eq!(a.activity(), Activity::Working);
        assert!(a.deadline().is_some());
    }

    #[test]
    fn agent_names_match_case_insensitively() {
        let claude = AGENTS.iter().position(|(n, _)| *n == "claude");
        let codex = AGENTS.iter().position(|(n, _)| *n == "codex");
        assert!(claude.is_some() && codex.is_some());
        assert_eq!(agent_of_exe("CLAUDE.EXE"), claude);
        assert_eq!(agent_of_exe("claude.exe"), claude);
        assert_eq!(agent_of_exe("Codex.Exe"), codex);
        assert_eq!(agent_of_exe("codex.exe"), codex);
        assert_eq!(agent_of_exe("node.exe"), None);
        assert_eq!(agent_of_exe("gemini.exe"), None);
        assert_eq!(agent_of_exe("claude"), None);
        assert_eq!(agent_of_exe("claude.exe.exe"), None);
        assert_eq!(agent_of_exe(""), None);
    }

    #[test]
    fn spinner_frames_stop_when_minimized_or_nothing_works() {
        let last = Instant::now();
        assert_eq!(spinner_due(false, false, last, last), None);
        assert_eq!(spinner_due(false, true, last, last), None);
        assert_eq!(spinner_due(true, true, last, last + ms(50)), None);
        assert_eq!(
            spinner_due(true, false, last, last + ms(50)),
            Some(last + ms(100))
        );
        // Overdue: due now, never in the past.
        assert_eq!(
            spinner_due(true, false, last, last + ms(250)),
            Some(last + ms(250))
        );
        assert_eq!(SPINNER_FRAME, ms(100));
        assert_eq!(spinner_phase(0), 0);
        assert_eq!(spinner_phase(7), 7);
        assert_eq!(spinner_phase(8), 0);
        assert_eq!(spinner_phase(u64::MAX), 7);
    }

    #[test]
    fn idle_app_without_agents_schedules_nothing() {
        let t0 = Instant::now();
        // Tabs whose sessions write, get keys and progress, without an agent.
        let mut tracks = vec![AgentTrack::default(); 3];
        for (i, a) in tracks.iter_mut().enumerate() {
            let at = t0 + ms(100 * i as u64);
            a.on_output(at);
            a.on_user_input(at, InputKind::Key);
            a.on_progress(Progress::Indeterminate, at);
            a.on_activate(at);
        }
        let working = tracks.iter().any(|a| a.activity() == Activity::Working);
        assert!(!working);
        let spinner = spinner_due(working, false, t0, t0 + s(1));
        assert_eq!(next_deadline(&tracks, spinner), None);
        assert_eq!(next_deadline(&[], None), None);
        // With an agent at work: its calm, and the spinner's next frame if it is sooner.
        tracks[1].on_agent(CLAUDE, t0);
        tracks[1].on_output(t0 + s(1));
        assert_eq!(next_deadline(&tracks, None), Some(t0 + s(1) + CALM));
        let frame = spinner_due(true, false, t0 + s(1), t0 + s(1));
        assert_eq!(
            next_deadline(&tracks, frame),
            Some(t0 + s(1) + SPINNER_FRAME)
        );
    }
}
