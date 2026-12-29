//! What the worker threads told: session events, agents and the end of a session.

use std::sync::atomic::Ordering;
use std::time::Instant;

use dolf_session::{ExitStatus, Session, SessionEvent};
use dolf_window::{Control, Window};
use tracing::{debug, info, warn};

use super::frame::merge;
use super::shared::{lock, seen, track_event, with_session};
use super::tabs::Tab;
use super::{Terminal, agents};
use crate::host::osc52_accepted;

pub(super) fn exit_kind(status: &ExitStatus) -> &'static str {
    match status {
        ExitStatus::Exited(_) => "exited",
        ExitStatus::Killed => "killed",
        ExitStatus::Failed(_) => "failed",
    }
}

impl Terminal {
    pub(super) fn on_wake(&mut self, window: &Window) -> Control {
        #[cfg(debug_assertions)]
        assert!(
            !self.shared.panic_now.load(Ordering::SeqCst),
            "test panic requested with --test-panic-after-ms"
        );
        let started = std::mem::take(&mut *lock(&self.shared.started));
        let mut control = Control::Idle;
        for (pane, result) in started {
            control = merge(control, self.on_started(window, pane, result));
            if control == Control::Exit {
                return control;
            }
        }
        let agents = lock(&self.shared.agents).take();
        if let Some(agents) = agents {
            // Quota history belongs to the account, not to an open agent tab.
            let logos = self.usage.meters.footer_logos(&agents.on_path);
            let shown =
                self.chrome.sidebar_open || self.tabs.active().and_then(Tab::new_session).is_some();
            let redraw =
                (agents != self.chrome.agents || logos != self.chrome.meter_logos) && shown;
            self.chrome.agents = agents;
            self.chrome.meter_logos = logos;
            self.refresh_meters(Instant::now());
            if redraw {
                control = merge(control, self.redraw());
            }
            if let Some(metrics) = self.metrics.as_mut()
                && let Err(err) = metrics.on_agents(redraw)
            {
                warn!(kind = ?err.kind(), "metrics ready file not written");
            }
        }
        control = merge(control, self.on_branches());
        let usage = self.on_usage();
        control = merge(control, usage);
        control = merge(control, self.on_project());
        let working = self.tabs.working();
        let mut agents_changed = self.on_agent_results(Instant::now());
        if agents_changed || matches!(usage, Control::Redraw) {
            // A new agent or quota can add or remove a reserved strip. Spinner
            // frames and pointer movement do not recalculate the grid.
            self.relayout(window, self.client);
        }
        std::mem::swap(&mut self.inbox, &mut *lock(&self.shared.events));
        while let Some(event) = self.inbox.pop_front() {
            control = merge(control, self.on_session_event(window, event));
            if control == Control::Exit {
                self.inbox.clear();
                return control;
            }
        }
        if self.shared.closed.load(Ordering::SeqCst) {
            return Control::Exit;
        }
        let now = Instant::now();
        control = merge(control, self.on_search_wake(now));
        if self.tooltip.on_clock(now) {
            agents_changed = true;
            if self.tooltip.meter().is_some() {
                self.refresh_meters(now);
            }
        }
        agents_changed |= self.on_agent_clock(now);
        if agents_changed {
            control = merge(control, self.redraw());
        }
        if self.tabs.ended_turn(&working) {
            self.read_usage();
            // It may have changed files.
            self.touch_projects();
        }
        if self.needs_frame {
            control = merge(control, Control::Redraw);
        }
        control
    }

    /// Applies what the `dolf-procs` worker found, for the panes that still exist with their
    /// session (a closed pane's result is dropped; a pane id is never reused, and a pane's
    /// session never changes). True if a row changed.
    fn on_agent_results(&mut self, now: Instant) -> bool {
        let found = std::mem::take(&mut *lock(&self.shared.procs));
        let mut changed = false;
        for (id, agent) in found {
            let Some((tab, term)) = self.tabs.panes_mut().find(|(_, p)| p.id == id) else {
                continue;
            };
            if term.session.is_none() {
                continue;
            }
            let before = seen(&term.agent);
            term.agent.on_agent(agent, now);
            if seen(&term.agent) != before {
                debug!(
                    tab = tab.0,
                    pane = id.0,
                    agent = agent.is_some(),
                    "agent changed"
                );
                changed = true;
            }
        }
        changed
    }

    /// Runs the agent deadlines that came due by `now` (a calm ends in Done; the check after it
    /// asks for one more snapshot) and moves the spinner when its frame is due. True if a row
    /// changed.
    fn on_agent_clock(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for (_, term) in self.tabs.panes_mut() {
            if term.agent.deadline().is_none_or(|at| at > now) {
                continue;
            }
            let before = seen(&term.agent);
            if term.agent.on_deadline(now)
                && let Some(pid) = with_session(&self.shared, term.session, Session::pid)
            {
                self.procs.request(term.id, pid);
            }
            changed |= seen(&term.agent) != before;
        }
        if self.spinner_due(now).is_some_and(|at| at <= now) {
            self.spinner_frames = self.spinner_frames.wrapping_add(1);
            self.spinner_at = now;
            changed = true;
        }
        changed
    }

    /// When the spinner's next frame is due: only while a row of the open sidebar is Working
    /// and the window is not minimized.
    pub(super) fn spinner_due(&self, now: Instant) -> Option<Instant> {
        agents::spinner_due(self.working_shown(), self.minimized, self.spinner_at, now)
    }

    /// The phase of the spinner the Working rows draw.
    pub(super) fn spinner_phase(&self) -> u8 {
        agents::spinner_phase(self.spinner_frames)
    }

    /// Routes a session event to its pane by session id. Events of a session whose pane is
    /// gone (closed, or after its `Exited`) are dropped.
    fn on_session_event(&mut self, window: &Window, event: SessionEvent) -> Control {
        let id = match &event {
            SessionEvent::Output(id)
            | SessionEvent::TitleChanged(id, _)
            | SessionEvent::TitleReset(id)
            | SessionEvent::Bell(id)
            | SessionEvent::ClipboardStore(id)
            | SessionEvent::Progress(id, _)
            | SessionEvent::Shell(id)
            | SessionEvent::Exited(id, _) => *id,
        };
        // The focused pane of the active tab: it gets the input, the clipboard and the window
        // title. Every pane of the active tab is visible.
        let active = self.session() == Some(id);
        let shared = &self.shared;
        let Some((tab_id, pane_id)) = self.tabs.by_session(id) else {
            return Control::Idle;
        };
        let visible = self.tabs.active().is_some_and(|t| t.id == tab_id);
        let Some(pane) = self.tabs.pane_mut(tab_id, pane_id) else {
            return Control::Idle;
        };
        let agent_changed = track_event(shared, &self.procs, pane, &event);
        let control = match event {
            SessionEvent::Output(_) if visible => {
                if let Some(bar) = self.search.as_mut().filter(|bar| bar.session == id) {
                    bar.on_change();
                }
                self.render_pane(pane_id);
                if active && let Some(metrics) = self.metrics.as_mut() {
                    metrics.on_output(Instant::now());
                }
                self.redraw()
            }
            SessionEvent::Output(_) => {
                // A background tab: acknowledge (or its session sends no more output events)
                // without rendering, and render it when it is activated.
                let _ = with_session(shared, Some(id), |s| s.with_terminal(|_| ()));
                pane.dirty = true;
                Control::Idle
            }
            SessionEvent::TitleChanged(..) | SessionEvent::TitleReset(_) => {
                // The current title (already sanitised by the terminal); reading it also
                // acknowledges the event.
                let title = with_session(shared, Some(id), |s| {
                    s.with_terminal(|t| t.title().map(str::to_owned))
                })
                .flatten();
                pane.title = title.unwrap_or_default();
                pane.changed_at = Instant::now();
                if active {
                    self.show_title(window);
                }
                // The tab and its sidebar row show it.
                self.redraw()
            }
            SessionEvent::Bell(_) => {
                // Acknowledge so later bells are reported; a background tab keeps a mark.
                let _ = with_session(shared, Some(id), |s| s.with_terminal(|_| ()));
                if !active && !pane.bell {
                    pane.bell = true;
                    return self.redraw();
                }
                Control::Idle
            }
            SessionEvent::ClipboardStore(_) => {
                // OSC 52 (security rule S9): applied only for the active tab while the window
                // has the focus. Taking the text also lets the next copy send a new event.
                let text = with_session(shared, Some(id), Session::take_clipboard).flatten();
                if let Some(text) = text {
                    if active && osc52_accepted(self.focused) {
                        let copied = self.host.write_clipboard(window, &text);
                        debug!(len = text.len(), copied, "application copy applied");
                    } else {
                        debug!(
                            len = text.len(),
                            active,
                            "application copy dropped: tab in the background or window not focused"
                        );
                    }
                }
                Control::Idle
            }
            // Taken by `track_event`.
            SessionEvent::Progress(..) => Control::Idle,
            SessionEvent::Shell(_) => {
                let report = with_session(shared, Some(id), Session::take_shell).flatten();
                if !report.is_some_and(|report| pane.on_shell(report)) {
                    return Control::Idle;
                }
                // Its row in the sidebar goes to the group of the folder.
                self.redraw()
            }
            SessionEvent::Exited(_, status) => {
                let code = match status {
                    ExitStatus::Exited(code) => Some(code),
                    ExitStatus::Killed | ExitStatus::Failed(_) => None,
                };
                info!(
                    session = id.0,
                    kind = exit_kind(&status),
                    code,
                    "session ended"
                );
                // The pane closes with its shell and its sibling takes its place; a tab's last
                // pane closes the tab, as before panes.
                self.close_pane(window, tab_id, pane_id)
            }
        };
        if agent_changed {
            merge(control, self.redraw())
        } else {
            control
        }
    }
}
