use std::time::{Duration, Instant};

use dolf_term::{Progress, ProgressReport};

use super::*;

const CLAUDE: Option<usize> = Some(0);

fn send(a: &mut AgentTrack, key: dolf_term::Key) {
    a.sent_key(&dolf_term::KeyEvent {
        key,
        mods: dolf_term::Modifiers::default(),
        vk: 0,
        scan: 0,
    });
}

fn submit(a: &mut AgentTrack) {
    send(a, dolf_term::Key::Char('x'));
    send(a, dolf_term::Key::Enter);
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A track with an agent that went Working at `t0` and Done after the calm.
fn done_at(t0: Instant) -> AgentTrack {
    let mut a = AgentTrack::default();
    a.on_agent(CLAUDE, t0);
    submit(&mut a);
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
    submit(&mut a);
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
    a.on_output(t + ms(550));
    assert_eq!(a.activity(), Activity::Done);
    submit(&mut a);
    a.on_output(t + ms(600));
    assert_eq!(a.activity(), Activity::Working);
    // Focus and activation open the same window.
    let mut b = done_at(t0);
    b.on_user_input(t, InputKind::Focus);
    b.on_output(t + ms(499));
    assert_eq!(b.activity(), Activity::Done);
    b.on_activate(t);
    b.on_output(t + ms(300));
    assert_eq!(b.activity(), Activity::Waiting);
}

#[test]
fn key_or_activation_turns_done_into_waiting() {
    let t0 = Instant::now();
    let mut a = done_at(t0);
    a.on_user_input(t0 + ms(5000), InputKind::Key);
    assert_eq!(a.activity(), Activity::Waiting);
    let mut a = done_at(t0);
    a.on_user_input(t0 + ms(5000), InputKind::Paste);
    assert_eq!(a.activity(), Activity::Waiting);
    let mut a = done_at(t0);
    a.on_activate(t0 + ms(5000));
    assert_eq!(a.activity(), Activity::Waiting);
    let mut a = done_at(t0);
    a.on_user_input(t0 + ms(5000), InputKind::Resize);
    a.on_user_input(t0 + ms(5000), InputKind::Focus);
    assert_eq!(a.activity(), Activity::Done);
    // A key while Working does not stop it.
    let mut w = AgentTrack::default();
    w.on_agent(CLAUDE, t0);
    submit(&mut w);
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
    a.on_output(t + ms(550));
    assert_eq!(a.activity(), Activity::Done);
    submit(&mut a);
    a.on_output(t + ms(600));
    assert_eq!(a.activity(), Activity::Working);
}

#[test]
fn osc_latch_overrides_output_until_the_agent_changes() {
    let t0 = Instant::now();
    let s = Duration::from_secs;
    let mut a = AgentTrack::default();
    a.on_agent(CLAUDE, t0);
    submit(&mut a);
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
    submit(&mut a);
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
    submit(&mut b);
    b.on_output(t0 + ms(20));
    assert_eq!(b.activity(), Activity::Working);
    assert_eq!(b.deadline(), Some(t0 + ms(20) + CALM));
}

#[test]
fn typing_while_working_never_shows_done() {
    let t0 = Instant::now();
    let mut a = AgentTrack::default();
    a.on_agent(CLAUDE, t0);
    submit(&mut a);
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

/// Going from one window or one tab to another does not hold an agent that stopped in Working.
#[test]
fn the_focus_does_not_postpone_done() {
    let t0 = Instant::now();
    let mut a = AgentTrack::default();
    a.on_agent(CLAUDE, t0);
    submit(&mut a);
    a.on_output(t0);
    assert_eq!(a.activity(), Activity::Working);
    for t in [ms(800), ms(1600), ms(2400)] {
        a.on_user_input(t0 + t, InputKind::Focus);
        a.on_activate(t0 + t);
    }
    assert_eq!(a.deadline(), Some(t0 + CALM));
    // The output of the echo window is not seen: the calm does not end in the middle of it.
    a.on_user_input(t0 + ms(2900), InputKind::Focus);
    a.on_deadline(t0 + CALM);
    assert_eq!(a.activity(), Activity::Working);
    a.on_deadline(t0 + ms(2900) + ECHO_WINDOW);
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
    submit(&mut b);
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
    submit(&mut a);
    a.on_output(t0);
    a.on_progress(Progress::Indeterminate, t0);
    a.on_progress(Progress::Clear, t0 + ms(10));
    a.on_deadline(t0 + Duration::from_secs(10));
    a.on_activate(t0);
    assert_eq!(a.activity(), Activity::Idle);
    assert_eq!(a.deadline(), None);
    // An OSC from the shell before the agent does not latch its run.
    a.on_agent(CLAUDE, t0 + ms(20));
    submit(&mut a);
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
    submit(&mut tracks[1]);
    tracks[1].on_output(t0 + s(1));
    assert_eq!(next_deadline(&tracks, None), Some(t0 + s(1) + CALM));
    let frame = spinner_due(true, false, t0 + s(1), t0 + s(1));
    assert_eq!(
        next_deadline(&tracks, frame),
        Some(t0 + s(1) + SPINNER_FRAME)
    );
}

mod turns;
