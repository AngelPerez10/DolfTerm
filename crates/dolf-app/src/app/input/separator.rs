//! Dragging the separator between two panes.

use dolf_ui::{PaneId, Separator, SplitDir, padding_px};
use dolf_window::Control;
use dolf_window::{MouseButton, RectPx, ResizeCursor, Window, WindowEvent};
use tracing::debug;

use crate::app::Terminal;
use crate::app::tabs::{SEPARATOR_GRAB_DIP, SEPARATOR_PX, Tab, TabId, TerminalTab, dragged_tree};
use crate::host::chrome_click_accepted;

/// Where a press drags the separator `sep`: its line widened by half of `grab_px` on either
/// side, as [`PaneTree::hit`] finds it.
pub(in crate::app) fn grab_zone(sep: &Separator, grab_px: u32) -> RectPx {
    let half = i32::try_from(grab_px / 2).unwrap_or(0);
    let r = sep.rect;
    match sep.dir {
        SplitDir::Right => RectPx {
            x: r.x - half,
            w: r.w + 2 * half,
            ..r
        },
        SplitDir::Down => RectPx {
            y: r.y - half,
            h: r.h + 2 * half,
            ..r
        },
    }
}

/// The resize cursor of a separator between the halves of a `dir` split.
fn resize_cursor(dir: SplitDir) -> ResizeCursor {
    match dir {
        SplitDir::Right => ResizeCursor::WestEast,
        SplitDir::Down => ResizeCursor::NorthSouth,
    }
}

/// A separator being dragged (E12): it owns every pointer event until its button is released
/// or the press is cancelled.
#[derive(Debug, Clone, Copy)]
pub(in crate::app) struct SeparatorDrag {
    /// The tab whose separator it is; the drag ends if another tab becomes active.
    tab: TabId,
    /// The split it moves ([`Separator::between`]), found again in every new layout.
    between: (PaneId, PaneId),
    dir: SplitDir,
    button: MouseButton,
    /// Where the pointer pressed it, from the start of its line (along the drag).
    offset: i32,
}

impl SeparatorDrag {
    /// The dragged separator in the layout of `term` in `area`, if its split still exists.
    fn find(&self, term: &TerminalTab, area: RectPx) -> Option<Separator> {
        term.tree
            .layout(area, SEPARATOR_PX)
            .separators
            .into_iter()
            .find(|s| s.between == self.between && s.dir == self.dir)
    }
}

impl Terminal {
    /// The separator grab zone at the window's DPI, in pixels (E12: 6 DIP).
    pub(in crate::app) fn grab_px(&self) -> u32 {
        (SEPARATOR_GRAB_DIP * self.dpi).div_ceil(96).max(1)
    }

    /// A press on the separator `sep` of the active tab (E12): with the window focused (S20)
    /// the left button starts its drag, which owns every pointer event until the button is
    /// released or the press is cancelled; any other press there does nothing.
    pub(super) fn start_separator_drag(
        &mut self,
        window: &Window,
        sep: &Separator,
        button: MouseButton,
        at: (i32, i32),
    ) -> Control {
        if !chrome_click_accepted(self.focused) {
            debug!("separator press ignored: window not focused");
            return self.pending_frame();
        }
        let Some(tab) = self.tabs.active().map(|t| t.id) else {
            return self.pending_frame();
        };
        if button != MouseButton::Left {
            return self.pending_frame();
        }
        let (line, along) = match sep.dir {
            SplitDir::Right => (sep.rect.x, at.0),
            SplitDir::Down => (sep.rect.y, at.1),
        };
        self.separator_drag = Some(SeparatorDrag {
            tab,
            between: sep.between,
            dir: sep.dir,
            button,
            offset: along - line,
        });
        debug!(tab = tab.0, "separator drag started");
        // The window shows the drag cursor over the whole client area.
        self.relayout(window, self.client);
        self.pending_frame()
    }

    /// A pointer event during a separator drag: a move drags it, the release of its button ends
    /// it, and anything else does nothing.
    pub(super) fn separator_pointer(
        &mut self,
        window: &Window,
        event: &WindowEvent,
        at: (i32, i32),
    ) -> Control {
        let Some(drag) = self.separator_drag else {
            return Control::Idle;
        };
        match *event {
            WindowEvent::MouseMove { .. } => self.drag_separator(window, drag, at),
            WindowEvent::MouseUp { button, .. } if button == drag.button => {
                self.end_separator_drag(window);
                self.pending_frame()
            }
            _ => self.pending_frame(),
        }
    }

    /// Moves the dragged separator to follow the pointer at `at`, down to the minimum pane
    /// size, and lays the panes out again (each session whose grid changed is resized). A drag
    /// whose separator is gone ends.
    fn drag_separator(&mut self, window: &Window, drag: SeparatorDrag, at: (i32, i32)) -> Control {
        let Some(cell) = self.metrics() else {
            return self.pending_frame();
        };
        let (area, pad) = (self.chrome.terminal_rect(), padding_px(self.dpi));
        let Some(term) = self
            .tabs
            .active_mut()
            .filter(|t| t.id == drag.tab)
            .and_then(Tab::terminal_mut)
        else {
            self.end_separator_drag(window);
            return self.pending_frame();
        };
        let Some(sep) = drag.find(term, area) else {
            self.end_separator_drag(window);
            return self.pending_frame();
        };
        let along = match drag.dir {
            SplitDir::Right => at.0,
            SplitDir::Down => at.1,
        };
        let Some(tree) = dragged_tree(term, &sep, along - drag.offset, area, cell, pad) else {
            return self.pending_frame();
        };
        term.tree = tree;
        self.relayout(window, self.client);
        self.render_visible();
        self.redraw()
    }

    /// Ends the separator drag, if there is one: the window stops showing the drag cursor.
    pub(in crate::app) fn end_separator_drag(&mut self, window: &Window) {
        if self.separator_drag.take().is_some() {
            debug!("separator drag ended");
            self.relayout(window, self.client);
        }
    }

    /// Forgets a separator drag whose tab is no longer active or whose separator is gone (a
    /// pane closed or split meanwhile); the next regions then carry no drag cursor.
    pub(in crate::app) fn check_separator_drag(&mut self) {
        let Some(drag) = self.separator_drag else {
            return;
        };
        let area = self.chrome.terminal_rect();
        let alive = self
            .tabs
            .active()
            .filter(|t| t.id == drag.tab)
            .and_then(Tab::terminal)
            .and_then(|term| drag.find(term, area))
            .is_some();
        if !alive {
            debug!("separator drag ended: its separator is gone");
            self.separator_drag = None;
        }
    }

    /// The resize zones of the active tab's separators and the drag cursor, for the window's
    /// regions.
    pub(in crate::app) fn separator_regions(
        &self,
    ) -> (Vec<(RectPx, ResizeCursor)>, Option<ResizeCursor>) {
        let zones = self
            .tabs
            .active()
            .and_then(Tab::terminal)
            .map_or_else(Vec::new, |term| {
                term.tree
                    .layout(self.chrome.terminal_rect(), SEPARATOR_PX)
                    .separators
                    .iter()
                    .map(|s| (grab_zone(s, self.grab_px()), resize_cursor(s.dir)))
                    .collect()
            });
        (zones, self.separator_drag.map(|d| resize_cursor(d.dir)))
    }
}
