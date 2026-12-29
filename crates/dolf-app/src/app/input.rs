//! The input wiring of the window app: keys and text (VT or win32-input-mode, chosen per event),
//! shortcuts, the IME composition, the pointer (selection, mouse reports, wheel, the panes'
//! separators and headers), copy and paste, and the focus. All of it acts on the active tab: the keys on
//! its focused pane, the pointer on the pane under it (E12).

mod clipboard;
mod drag;
mod header;
mod held;
mod ime;
mod keyboard;
mod pane_drag;
mod pointer;
mod separator;
mod tab_drag;
mod text_gate;
mod typing;

use dolf_session::SessionId;
use dolf_term::{MouseModes, encode_focus};
use dolf_ui::PaneId;
use dolf_window::Control;
use dolf_window::Window;
use tracing::debug;

use super::agents::InputKind;
use super::tabs::Tab;
use super::{Terminal, merge, with_session};

pub(super) use header::HeaderPointer;
pub(super) use held::HeldKeys;
pub(super) use keyboard::Keyboard;
#[cfg(test)]
pub(super) use keyboard::{Encoded, KeyboardEvent};
pub(super) use separator::SeparatorDrag;
pub(super) use tab_drag::TabDrag;
pub(super) use text_gate::{KeyTarget, TextGate};

/// The focus report (mode 1004) a pane gets when the focus moves between panes: a focus-in
/// (`gained`) or focus-out, only while the window has the focus (`window_focused`) and the
/// pane's application asked for them (`modes`).
pub(super) fn switch_report(
    window_focused: bool,
    gained: bool,
    modes: MouseModes,
) -> Option<&'static [u8]> {
    if window_focused {
        encode_focus(gained, modes)
    } else {
        None
    }
}

impl Terminal {
    /// Writes bytes the terminal produced for the application (mouse or focus reports).
    fn write_report(&self, bytes: Vec<u8>) {
        if let Some(Err(err)) = with_session(&self.shared, self.session(), |s| s.write(bytes)) {
            debug!(error = %err, "report not sent");
        }
    }

    /// The focused pane of the active tab (never for a view).
    fn focused_pane_id(&self) -> Option<PaneId> {
        self.tabs.active().and_then(Tab::focused_pane_id)
    }

    /// The session of the active tab's pane `pane`, once started.
    fn pane_session(&self, pane: PaneId) -> Option<SessionId> {
        self.tabs
            .active()
            .and_then(Tab::terminal)
            .and_then(|t| t.pane(pane))
            .and_then(|p| p.session)
    }

    /// Runs `f` on the terminal of the active tab's pane `pane`, if it has a session.
    fn with_pane_terminal<R>(
        &self,
        pane: PaneId,
        f: impl FnOnce(&mut dolf_term::Terminal) -> R,
    ) -> Option<R> {
        with_session(&self.shared, self.pane_session(pane), |s| {
            s.with_terminal(f)
        })
    }

    /// Writes a mouse report to the session of the active tab's pane `pane`.
    fn write_report_to(&self, pane: PaneId, bytes: Vec<u8>) {
        let written = with_session(&self.shared, self.pane_session(pane), |s| s.write(bytes));
        if let Some(Err(err)) = written {
            debug!(error = %err, "report not sent");
        }
    }

    pub(super) fn on_focus(&mut self, window: &Window, focused: bool) -> Control {
        self.focused = focused;
        // The application may redraw on a focus report: that output is not the agent working.
        self.note_input(InputKind::Focus);
        let mut control = Control::Idle;
        if focused {
            // The user may come from an editor.
            self.touch_projects();
        } else {
            // The window reports a cancel with buttons held; a drag never outlives the focus.
            self.end_drags(window);
            self.end_field_composition();
            self.tooltip.cancel();
            // The keys held now are released elsewhere.
            self.text_gate.key_up();
            if let Some(tab) = self.tabs.focused_pane_mut() {
                tab.keyboard.reset();
            }
            if self.clear_composition() {
                self.refresh();
            }
            // The buttons the application saw pressed are released before the focus-out report.
            let releases = match self.tabs.focused_pane_mut() {
                Some(tab) => tab.pointer.cancel(),
                None => Vec::new(),
            };
            control = self.apply_pointer(window, releases);
        }
        self.focus_report(focused);
        merge(control, self.redraw())
    }

    /// The focus moved between panes: the focused pane gets a focus-in (`gained`) or a
    /// focus-out report (see [`switch_report`]).
    pub(super) fn pane_switch_report(&self, gained: bool) {
        let window_focused = self.focused;
        let report = self
            .with_terminal(|t| switch_report(window_focused, gained, t.mouse_modes()))
            .flatten();
        if let Some(bytes) = report {
            self.write_report(bytes.to_vec());
        }
    }

    /// Sends the focused pane's application a focus-in (`focused`) or focus-out report, if it
    /// asked for them (mode 1004).
    pub(super) fn focus_report(&self, focused: bool) {
        let report = self
            .with_terminal(|t| encode_focus(focused, t.mouse_modes()))
            .flatten();
        if let Some(bytes) = report {
            self.write_report(bytes.to_vec());
        }
    }
}

#[cfg(test)]
mod tests;
