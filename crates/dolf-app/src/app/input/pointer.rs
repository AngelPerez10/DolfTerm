//! Where the pointer is and which pane, or the chrome, it acts on.

use std::time::Instant;

use dolf_term::{KeyEvent, Modifiers, Side, encode_mouse};
use dolf_ui::{
    CellHit, PaneHit, PaneId, PaneTree, PointerAction, PointerContext, Separator, cell_at,
    padding_px,
};
use dolf_window::Control;
use dolf_window::{RectPx, Window, WindowEvent, wheel_scroll_lines};
use tracing::debug;

use crate::app::agents::InputKind;
use crate::app::chrome::Chrome;
use crate::app::tabs::{Tab, TerminalTab};
use crate::app::tooltip::TipTarget;
use crate::app::{Terminal, merge};
use crate::host::{chrome_click_accepted, right_click_accepted};

/// What lies under a point of a terminal tab's pane area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Under {
    /// The content of this pane.
    Pane(PaneId),
    /// Its header.
    Header(PaneId),
    /// Within the grab zone of this separator (of the tab's current layout).
    Separator(Separator),
}

/// The cell of `term`'s pane `pane` under the client point `p`, counted from that pane's first
/// cell (its rectangle's corner plus the padding `pad_px`) in its own grid; clamped to the grid
/// outside it. `None` for a pane `term` does not have.
pub(in crate::app) fn pane_hit(
    term: &TerminalTab,
    pane: PaneId,
    p: (i32, i32),
    cell: dolf_render::CellMetrics,
    pad_px: f32,
) -> Option<CellHit> {
    let pane = term.pane(pane)?;
    #[allow(clippy::cast_precision_loss)]
    let origin = (pane.rect.x as f32 + pad_px, pane.rect.y as f32 + pad_px);
    Some(cell_at(p, cell, origin, pane.screen.grid()))
}

/// What lies under the client point `p` of the terminal tab `term` laid out in `area`; a
/// separator wins within `grab_px` around its line (E12).
pub(in crate::app) fn under_pointer(
    term: &TerminalTab,
    area: RectPx,
    p: (i32, i32),
    grab_px: u32,
) -> Option<Under> {
    let layout = term.layout(area);
    match PaneTree::hit(&layout, p, grab_px)? {
        PaneHit::Pane(id) if term.pane(id)?.header.contains(p) => Some(Under::Header(id)),
        PaneHit::Pane(id) => Some(Under::Pane(id)),
        PaneHit::Separator(i) => layout.separators.get(i).copied().map(Under::Separator),
    }
}

/// The pane of `term` the wheel at `p` scrolls: the pane under the pointer, without moving the
/// focus; over a separator, the focused pane. `None` outside the pane area.
pub(in crate::app) fn wheel_target(
    term: &TerminalTab,
    area: RectPx,
    p: (i32, i32),
    grab_px: u32,
) -> Option<PaneId> {
    match under_pointer(term, area, p, grab_px)? {
        Under::Pane(id) | Under::Header(id) => Some(id),
        Under::Separator(_) => Some(term.focused),
    }
}

impl Terminal {
    /// What the pointer controller of the pane `pane` needs to know about its terminal now.
    fn pointer_context(&self, pane: PaneId) -> PointerContext {
        let (modes, has_selection) = self
            .with_pane_terminal(pane, |t| (t.mouse_modes(), t.has_selection()))
            .unwrap_or_default();
        PointerContext {
            modes,
            has_selection,
            rows: self.pane_grid(pane).rows,
        }
    }

    /// The grid of the active tab's pane `pane`.
    fn pane_grid(&self, pane: PaneId) -> dolf_term::GridSize {
        self.tabs
            .active()
            .and_then(Tab::terminal)
            .and_then(|t| t.pane(pane))
            .map_or(self.spawn_grid, |p| p.screen.grid())
    }

    /// The cell of the pane `pane` under the client point (`x`, `y`), from that pane's first
    /// cell (its rectangle's corner plus the padding) and grid; clamped to the grid outside it.
    fn hit(&self, pane: PaneId, x: i32, y: i32) -> CellHit {
        let term = self.tabs.active().and_then(Tab::terminal);
        let pad = padding_px(self.dpi);
        term.zip(self.metrics())
            .and_then(|(term, cell)| pane_hit(term, pane, (x, y), cell, pad))
            .unwrap_or(CellHit {
                row: 0,
                col: 0,
                side: Side::Left,
            })
    }

    /// The pane or separator of the active terminal tab under the client point (`x`, `y`).
    pub(super) fn under(&self, x: i32, y: i32) -> Option<Under> {
        let term = self.tabs.active().and_then(Tab::terminal)?;
        under_pointer(term, self.chrome.terminal_rect(), (x, y), self.grab_px())
    }

    /// A pointer event at `at` of what is held: a separator, the header of a pane or one of its
    /// buttons (E17), or a tab (E18). `None` if nothing is, or if it is only a press on a tab.
    fn drag_pointer(
        &mut self,
        window: &Window,
        event: &WindowEvent,
        at: (i32, i32),
    ) -> Option<Control> {
        if self.separator_drag.is_some() {
            Some(self.separator_pointer(window, event, at))
        } else if self.header.drag.is_some() {
            Some(self.pane_drag_pointer(window, event, at))
        } else if self.header.is_pressed() {
            Some(self.header_held(window, event, at))
        } else {
            self.tab_drag_pointer(window, event)
        }
    }

    /// Handles a mouse button, move or wheel event: a drag, or a button held of a header, takes
    /// every event until it ends (see `drag_pointer`); otherwise the chrome decides whether it goes
    /// to the active tab's terminal (see `chrome`), redraws or carries out a click.
    ///
    /// In a terminal tab of several panes (E12), a press on a separator starts its drag, and a
    /// press in another pane than the focused one first focuses it (only with the window
    /// focused, S20); the button then belongs to that pane until it is released. The wheel goes
    /// to the pane under the pointer without moving the focus, and so do the moves with no
    /// button held.
    pub(in crate::app) fn on_pointer(&mut self, window: &Window, event: &WindowEvent) -> Control {
        let (WindowEvent::MouseDown { x, y, .. }
        | WindowEvent::MouseUp { x, y, .. }
        | WindowEvent::MouseMove { x, y, .. }
        | WindowEvent::Wheel { x, y, .. }) = *event
        else {
            return Control::Idle;
        };
        let moved = matches!(event, WindowEvent::MouseMove { .. });
        if !moved {
            self.needs_frame |= self.tooltip.cancel();
        }
        if let Some(control) = self.drag_pointer(window, event, (x, y)) {
            return control;
        }
        let in_field = self.on_field_pointer(window, event, (x, y));
        let in_pane = self.chrome.in_content(x, y);
        // What is under the pointer in the pane area, while no button is held there.
        let free = in_field.is_none() && self.chrome.is_free();
        let under = if in_pane && free {
            self.under(x, y)
        } else {
            None
        };
        if moved {
            self.header_move(under, (x, y), free);
        }
        if let Some(control) = in_field {
            return merge(control, self.pending_frame());
        }
        if let Some(Under::Header(pane)) = under {
            return self.header_pointer(window, event, pane, (x, y));
        }
        let mut control = Control::Idle;
        if let WindowEvent::MouseDown { button, .. } = *event {
            match under {
                Some(Under::Separator(sep)) => {
                    return self.start_separator_drag(window, &sep, button, (x, y));
                }
                Some(Under::Pane(pane)) if Some(pane) != self.focused_pane_id() => {
                    // Security rule S20, as for the chrome: a real click on an inactive window
                    // activates it first, so only a posted one arrives without the focus.
                    if !chrome_click_accepted(self.focused) {
                        debug!("pane click ignored: window not focused");
                        return self.pending_frame();
                    }
                    control = self.switch_pane(window, pane);
                }
                _ => {}
            }
        }
        // The element under the pointer matters only to the chrome: outside the pane and with
        // no terminal drag.
        let hit = if in_pane || self.chrome.terminal_held() {
            None
        } else {
            let state = self.chrome_state();
            self.chrome.hit_at(&state, x, y)
        };
        if moved {
            let in_view = || self.view_tip((x, y)).filter(|_| in_pane);
            let target = hit
                .map(TipTarget::Chrome)
                .or_else(in_view)
                .or_else(|| self.meter_target(x, y));
            self.tooltip_move(target, (x, y));
        }
        let routed = match *event {
            WindowEvent::MouseDown { button, .. } => {
                let routed = self.chrome.on_down(button, in_pane, hit);
                self.press_tab(button, x);
                routed
            }
            WindowEvent::MouseUp { button, .. } => self.chrome.on_up(button, in_pane, hit),
            WindowEvent::MouseMove { .. } => self.chrome.on_move(in_pane, hit),
            _ => Chrome::on_wheel(in_pane),
        };
        if routed.redraw {
            control = merge(control, self.redraw());
        }
        if let Some(action) = routed.action {
            // Security rule S20: only a click posted to a background window arrives without
            // the focus.
            if chrome_click_accepted(self.focused) {
                control = merge(control, self.run_chrome_action(window, action));
            } else {
                debug!("chrome click ignored: window not focused");
            }
        }
        if routed.terminal {
            // The pane's pointer goes to the active tab: one of its terminal's panes, or its
            // view.
            let pane = if self.terminal_active() {
                match self.pointer_pane(event, under, (x, y)) {
                    Some(pane) => self.terminal_pointer(window, event, pane),
                    None => Control::Idle,
                }
            } else {
                self.view_pointer(window, event)
            };
            control = merge(control, pane);
        } else if matches!(event, WindowEvent::MouseMove { .. }) && self.view_pointer_left() {
            // Off the view onto the chrome: the view's hover ends.
            control = merge(control, self.redraw());
        }
        merge(control, self.pending_frame())
    }

    /// The pane of the active terminal tab a pointer event the chrome gave the terminal goes to:
    /// the wheel to the pane under the pointer, a move with no button held to the pane under
    /// it (none over a separator), and a press, a release or a move with a button held to the
    /// focused pane, which the press focused and which owns the button until it is released.
    fn pointer_pane(
        &self,
        event: &WindowEvent,
        under: Option<Under>,
        at: (i32, i32),
    ) -> Option<PaneId> {
        match *event {
            WindowEvent::Wheel { .. } => {
                let term = self.tabs.active().and_then(Tab::terminal)?;
                wheel_target(term, self.chrome.terminal_rect(), at, self.grab_px())
                    .or(Some(term.focused))
            }
            WindowEvent::MouseMove { .. } if !self.chrome.terminal_held() => match under {
                Some(Under::Pane(pane)) => Some(pane),
                Some(Under::Header(_) | Under::Separator(_)) => None,
                None => self.focused_pane_id(),
            },
            _ => self.focused_pane_id(),
        }
    }

    /// A pointer event of the active tab's pane `pane`, in that pane's cells.
    fn terminal_pointer(&mut self, window: &Window, event: &WindowEvent, pane: PaneId) -> Control {
        let ctx = self.pointer_context(pane);
        let at = match *event {
            WindowEvent::MouseDown { x, y, .. }
            | WindowEvent::MouseUp { x, y, .. }
            | WindowEvent::MouseMove { x, y, .. }
            | WindowEvent::Wheel { x, y, .. } => self.hit(pane, x, y),
            _ => return Control::Idle,
        };
        let Some(tab) = self
            .tabs
            .active_mut()
            .and_then(Tab::terminal_mut)
            .and_then(|t| t.pane_mut(pane))
        else {
            return Control::Idle;
        };
        let pointer = &mut tab.pointer;
        let actions = match *event {
            WindowEvent::MouseDown {
                button,
                mods,
                clicks,
                ..
            } => pointer.on_down(button, at, mods, clicks, &ctx),
            WindowEvent::MouseUp { button, mods, .. } => pointer.on_up(button, at, mods, &ctx),
            WindowEvent::MouseMove { mods, buttons, .. } => {
                pointer.on_move(at, mods, buttons, &ctx)
            }
            WindowEvent::Wheel { mods, delta, .. } => {
                // Read on every wheel event, so a change of the Windows setting applies at once.
                pointer.set_wheel(wheel_scroll_lines());
                pointer.on_wheel(delta, at, mods, &ctx)
            }
            _ => Vec::new(),
        };
        self.apply_pointer_to(window, pane, actions)
    }

    /// Applies pointer actions of the focused pane of the active tab.
    pub(in crate::app) fn apply_pointer(
        &mut self,
        window: &Window,
        actions: Vec<PointerAction>,
    ) -> Control {
        match self.focused_pane_id() {
            Some(pane) => self.apply_pointer_to(window, pane, actions),
            None => self.pending_frame(),
        }
    }

    /// Applies pointer actions of the active tab's pane `pane` to its terminal. Copy and paste
    /// act only for the focused pane (a press focuses its pane first, so only the wheel and
    /// the hover reach another one).
    fn apply_pointer_to(
        &mut self,
        window: &Window,
        pane: PaneId,
        actions: Vec<PointerAction>,
    ) -> Control {
        let focused = self.focused_pane_id() == Some(pane);
        let mut changed = false;
        let mut control = Control::Idle;
        for action in actions {
            match action {
                PointerAction::StartSelection {
                    row,
                    col,
                    side,
                    kind,
                } => {
                    changed |= self
                        .with_pane_terminal(pane, |t| {
                            let at = t.viewport_point(row, col);
                            t.start_selection(at, side, kind);
                        })
                        .is_some();
                }
                PointerAction::ExtendSelection { row, col, side } => {
                    changed |= self
                        .with_pane_terminal(pane, |t| {
                            let to = t.viewport_point(row, col);
                            t.update_selection(to, side);
                        })
                        .is_some();
                }
                PointerAction::FinishSelection | PointerAction::CopyOrPaste if !focused => {
                    debug!("copy or paste of an unfocused pane ignored");
                }
                // Copy-on-select: the selection stays highlighted.
                PointerAction::FinishSelection => {
                    control = merge(control, self.copy(window, false));
                }
                PointerAction::ClearSelection => {
                    changed |= self
                        .with_pane_terminal(pane, dolf_term::Terminal::clear_selection)
                        .is_some();
                }
                // Security rule S11: a real click on an inactive window activates it first, so
                // only a click posted to a background window arrives without the focus.
                PointerAction::CopyOrPaste if !right_click_accepted(self.focused) => {
                    debug!("right-click copy or paste ignored: window not focused");
                }
                PointerAction::CopyOrPaste => {
                    let selected = self.with_terminal(|t| t.has_selection()).unwrap_or(false);
                    let done = if selected {
                        self.copy(window, true)
                    } else {
                        self.paste(window)
                    };
                    control = merge(control, done);
                }
                PointerAction::Report(report) => {
                    let bytes = self
                        .with_pane_terminal(pane, |t| encode_mouse(&report, t.mouse_modes()))
                        .flatten();
                    if let Some(bytes) = bytes {
                        // The application redraws on a report: that is not the agent working.
                        self.note_pane_input(pane, InputKind::Pointer);
                        self.write_report_to(pane, bytes);
                    }
                }
                PointerAction::Scroll(scroll) => {
                    changed |= self
                        .with_pane_terminal(pane, |t| t.scroll(scroll))
                        .is_some();
                }
                PointerAction::Keys { key, count } => {
                    let key = KeyEvent {
                        key,
                        mods: Modifiers::default(),
                        vk: 0,
                        scan: 0,
                    };
                    // The wheel on the alternate screen scrolls the application, which redraws.
                    self.note_pane_input(pane, InputKind::Pointer);
                    for _ in 0..count {
                        let sent = if focused {
                            self.send_key(key, None)
                        } else {
                            self.send_pane_key(pane, key)
                        };
                        if !sent {
                            break;
                        }
                    }
                }
            }
        }
        if changed {
            if focused {
                control = merge(control, self.refresh());
            } else {
                self.render_pane(pane);
                control = merge(control, self.redraw());
            }
        }
        merge(control, self.pending_frame())
    }

    /// The user acted on the active tab's pane `pane` with the pointer (`kind`), as
    /// [`Terminal::note_input`] for the focused pane.
    fn note_pane_input(&mut self, pane: PaneId, kind: InputKind) {
        let Some(p) = self
            .tabs
            .active_mut()
            .and_then(Tab::terminal_mut)
            .and_then(|t| t.pane_mut(pane))
        else {
            return;
        };
        let before = (p.agent.agent(), p.agent.activity());
        p.agent.on_user_input(Instant::now(), kind);
        if (p.agent.agent(), p.agent.activity()) != before {
            self.needs_frame = true;
        }
    }
}
