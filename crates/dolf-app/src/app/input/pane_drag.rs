//! Dragging a pane by its header to another place of its tab (E17). Its session goes on: it only
//! changes place and size.

use dolf_render::RectF;
use dolf_ui::{PaneId, PaneTree};
use dolf_window::{Control, MouseButton, RectPx, Window, WindowEvent};
use tracing::debug;

use crate::app::Terminal;
use crate::app::tabs::{Tab, TabId, TerminalTab, dropped};

/// A pane whose header was pressed: it owns every pointer event until the button is released or
/// the press is cancelled.
#[derive(Debug, Clone, Copy)]
pub(in crate::app) struct PaneDrag {
    /// The tab whose pane it is; the drag ends if another tab becomes active.
    tab: TabId,
    pane: PaneId,
    /// Where it was pressed, in client pixels.
    from: (i32, i32),
    /// Where the pointer is.
    at: (i32, i32),
    /// The pointer went far enough: until then it is only a press.
    moving: bool,
    /// The place it gets if it is dropped now.
    place: Option<RectPx>,
}

impl PaneDrag {
    /// Whether it can still be moved within `term`.
    fn is_alive(&self, tab: TabId, term: &TerminalTab) -> bool {
        self.tab == tab && !term.is_maximized() && term.panes.len() > 1 && {
            term.pane(self.pane).is_some()
        }
    }
}

impl Terminal {
    /// The pane being moved, if there is one.
    pub(in crate::app) fn moving_pane(&self) -> Option<PaneId> {
        let drag = self.header.drag.as_ref()?;
        drag.moving.then_some(drag.pane)
    }

    /// Where the pane being moved goes if it is dropped now, in DIPs.
    pub(in crate::app) fn drop_box(&self) -> Option<RectF> {
        let place = self.header.drag.as_ref()?.place?;
        Some(self.chrome.rect_to_dip(place))
    }

    /// The header of the pane `pane` of the active tab was pressed at `at`, with the window
    /// focused (S20). Alone, or over the others, a pane has no other place to go.
    pub(super) fn press_header(&mut self, pane: PaneId, at: (i32, i32)) {
        let Some(tab) = self.tabs.active() else {
            return;
        };
        let drag = PaneDrag {
            tab: tab.id,
            pane,
            from: at,
            at,
            moving: false,
            place: None,
        };
        let alive = tab
            .terminal()
            .is_some_and(|term| drag.is_alive(tab.id, term));
        self.header.drag = alive.then_some(drag);
    }

    /// A pointer event while a header is pressed.
    pub(super) fn pane_drag_pointer(
        &mut self,
        window: &Window,
        event: &WindowEvent,
        at: (i32, i32),
    ) -> Control {
        match *event {
            WindowEvent::MouseMove { .. } => {
                let pressed = self.header.drag.filter(|drag| !drag.moving);
                let started = pressed.is_some_and(|drag| self.is_far(drag.from, at));
                if let Some(drag) = self.header.drag.as_mut() {
                    drag.at = at;
                    drag.moving |= started;
                }
                if started {
                    debug!("pane drag started");
                    // The window shows the arrow over the terminals meanwhile.
                    self.relayout(window, self.client);
                    self.needs_frame = true;
                } else {
                    self.aim_pane_drag();
                }
            }
            WindowEvent::MouseUp {
                button: MouseButton::Left,
                ..
            } => {
                let moved = self.moving_pane().is_some();
                if moved
                    && let Some((tree, _)) = self.landed(at)
                    && let Some(term) = self.tabs.active_mut().and_then(Tab::terminal_mut)
                {
                    debug!("pane moved");
                    term.tree = tree;
                }
                self.end_pane_drag(window);
                if moved {
                    self.render_visible();
                }
            }
            _ => {}
        }
        self.pending_frame()
    }

    /// The tree with the pressed pane dropped at `at`, and its place there.
    fn landed(&self, at: (i32, i32)) -> Option<(PaneTree, RectPx)> {
        let drag = self.header.drag.as_ref()?;
        let tab = self.tabs.active()?;
        let term = tab.terminal().filter(|term| drag.is_alive(tab.id, term))?;
        let (area, cell) = (self.chrome.terminal_rect(), self.metrics()?);
        dropped(term, drag.pane, at, area, cell, self.dpi)
    }

    /// Finds again where the pane being moved would go.
    fn aim_pane_drag(&mut self) {
        let Some(drag) = self.header.drag.filter(|drag| drag.moving) else {
            return;
        };
        let place = self.landed(drag.at).map(|(_, place)| place);
        if place != drag.place {
            self.header.drag = Some(PaneDrag { place, ..drag });
            self.needs_frame = true;
        }
    }

    /// Ends the drag, if there is one, with the pane where it is; `true` if it was moving.
    pub(in crate::app) fn end_pane_drag(&mut self, window: &Window) -> bool {
        let Some(drag) = self.header.drag.take().filter(|drag| drag.moving) else {
            return false;
        };
        debug!("pane drag ended");
        self.header_at(drag.at);
        self.relayout(window, self.client);
        self.needs_frame = true;
        true
    }

    /// The panes were laid out again: forgets a drag whose tab is no longer active or whose pane is
    /// gone, and finds where one that goes on would land now.
    pub(in crate::app) fn check_pane_drag(&mut self) {
        let Some(drag) = self.header.drag else {
            return;
        };
        let tab = self.tabs.active();
        let term = tab.and_then(|tab| tab.terminal().map(|term| (tab.id, term)));
        if term.is_some_and(|(tab, term)| drag.is_alive(tab, term)) {
            self.aim_pane_drag();
        } else {
            debug!("pane drag ended: its pane is gone");
            self.header.drag = None;
            self.header_at(drag.at);
            self.needs_frame = true;
        }
    }
}
