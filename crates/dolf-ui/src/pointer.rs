//! Mouse state machine: turns pointer events into selection, scroll, report and key actions.

use dolf_term::{
    Key, Modifiers, MouseButton as TermButton, MouseEventKind, MouseModes, MouseReport,
    MouseTracking, Scroll, SelectionKind, Side,
};
use dolf_window::{KeyMods, MouseButton, MouseButtons, WheelLines};

use crate::layout::CellHit;

/// Terminal state the controller needs for each event.
#[derive(Debug, Clone, Copy)]
pub struct PointerContext {
    pub modes: MouseModes,
    pub has_selection: bool,
    pub rows: u16,
}

/// What the app should do in response to a pointer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerAction {
    StartSelection {
        row: u16,
        col: u16,
        side: Side,
        kind: SelectionKind,
    },
    ExtendSelection {
        row: u16,
        col: u16,
        side: Side,
    },
    FinishSelection,
    ClearSelection,
    CopyOrPaste,
    Report(MouseReport),
    Scroll(Scroll),
    Keys {
        key: Key,
        count: u16,
    },
}

const WHEEL_DELTA: i32 = 120;

const MAX_DRAG_SCROLL: i32 = 5;

#[derive(Debug, Clone, Copy)]
struct LocalDrag {
    dragged: bool,
    finish_on_up: bool,
}

/// Pointer state machine.
#[derive(Debug)]
pub struct PointerController {
    wheel: WheelLines,
    drag: Option<LocalDrag>,
    reported: MouseButtons,
    /// Cell and modifiers of the last report sent, where [`PointerController::cancel`] releases
    /// the buttons still reported as held.
    last_report: Option<(u16, u16, Modifiers)>,
    wheel_acc: i32,
}

impl PointerController {
    #[must_use]
    pub fn new(wheel: WheelLines) -> Self {
        Self {
            wheel,
            drag: None,
            reported: MouseButtons::default(),
            last_report: None,
            wheel_acc: 0,
        }
    }

    pub fn set_wheel(&mut self, wheel: WheelLines) {
        self.wheel = wheel;
    }

    /// Forgets any drag and the wheel remainder (capture or focus lost), and releases every
    /// button the application saw pressed: the window drops the real release of a cancelled
    /// press, so without these reports the application would keep the button held.
    ///
    /// The releases (left, middle, right) are at the cell and with the modifiers of the last
    /// report.
    #[must_use = "the releases must be sent to the application"]
    pub fn cancel(&mut self) -> Vec<PointerAction> {
        self.drag = None;
        self.wheel_acc = 0;
        let held = std::mem::take(&mut self.reported);
        let (col, row, mods) = self.last_report.unwrap_or_default();
        [
            (held.left, TermButton::Left),
            (held.middle, TermButton::Middle),
            (held.right, TermButton::Right),
        ]
        .into_iter()
        .filter(|&(on, _)| on)
        .map(|(_, button)| {
            PointerAction::Report(MouseReport {
                button,
                kind: MouseEventKind::Release,
                col,
                row,
                mods,
            })
        })
        .collect()
    }

    /// Remembers where `r` was reported, for [`PointerController::cancel`].
    fn sent(&mut self, r: MouseReport) -> PointerAction {
        self.last_report = Some((r.col, r.row, r.mods));
        PointerAction::Report(r)
    }

    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn on_down(
        &mut self,
        b: MouseButton,
        at: CellHit,
        mods: KeyMods,
        clicks: u8,
        ctx: &PointerContext,
    ) -> Vec<PointerAction> {
        if reporting(ctx, mods) {
            set_button(&mut self.reported, b, true);
            let r = report(term_button(b), MouseEventKind::Press, at, mods, ctx);
            return vec![self.sent(r)];
        }
        match b {
            MouseButton::Left => self.left_down(at, mods, clicks, ctx),
            MouseButton::Right => vec![PointerAction::CopyOrPaste],
            MouseButton::Middle => Vec::new(),
        }
    }

    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn left_down(
        &mut self,
        at: CellHit,
        mods: KeyMods,
        clicks: u8,
        ctx: &PointerContext,
    ) -> Vec<PointerAction> {
        let (row, col) = (clamp_row(at.row, ctx.rows), at.col);
        let mut out = Vec::new();
        let mut finish_on_up = false;
        if clicks <= 1 && mods.shift && ctx.has_selection {
            out.push(PointerAction::ExtendSelection {
                row,
                col,
                side: at.side,
            });
            finish_on_up = true;
        } else {
            let kind = match clicks {
                0 | 1 => {
                    if ctx.has_selection {
                        out.push(PointerAction::ClearSelection);
                    }
                    if mods.alt {
                        SelectionKind::Block
                    } else {
                        SelectionKind::Simple
                    }
                }
                2 => {
                    finish_on_up = true;
                    SelectionKind::Word
                }
                _ => {
                    finish_on_up = true;
                    SelectionKind::Line
                }
            };
            out.push(PointerAction::StartSelection {
                row,
                col,
                side: at.side,
                kind,
            });
        }
        self.drag = Some(LocalDrag {
            dragged: false,
            finish_on_up,
        });
        out
    }

    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn on_move(
        &mut self,
        at: CellHit,
        mods: KeyMods,
        _buttons: MouseButtons,
        ctx: &PointerContext,
    ) -> Vec<PointerAction> {
        if let Some(drag) = self.drag.as_mut() {
            drag.dragged = true;
            let mut out = Vec::new();
            if at.row < 0 {
                out.push(PointerAction::Scroll(Scroll::Lines(
                    (-at.row).min(MAX_DRAG_SCROLL),
                )));
            } else if at.row >= i32::from(ctx.rows) {
                let past = at.row - i32::from(ctx.rows) + 1;
                out.push(PointerAction::Scroll(Scroll::Lines(
                    -past.min(MAX_DRAG_SCROLL),
                )));
            }
            out.push(PointerAction::ExtendSelection {
                row: clamp_row(at.row, ctx.rows),
                col: at.col,
                side: at.side,
            });
            return out;
        }
        let held = if self.reported.left {
            Some(MouseButton::Left)
        } else if self.reported.middle {
            Some(MouseButton::Middle)
        } else if self.reported.right {
            Some(MouseButton::Right)
        } else {
            None
        };
        let active = held.is_some() || reporting(ctx, mods);
        if !active || (held.is_none() && ctx.modes.tracking != MouseTracking::Motion) {
            return Vec::new();
        }
        let button = held.map_or(TermButton::None, term_button);
        let r = report(button, MouseEventKind::Motion, at, mods, ctx);
        vec![self.sent(r)]
    }

    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn on_up(
        &mut self,
        b: MouseButton,
        at: CellHit,
        mods: KeyMods,
        ctx: &PointerContext,
    ) -> Vec<PointerAction> {
        if b == MouseButton::Left
            && let Some(drag) = self.drag.take()
        {
            return if drag.dragged || drag.finish_on_up {
                vec![PointerAction::FinishSelection]
            } else {
                Vec::new()
            };
        }
        if is_set(self.reported, b) {
            set_button(&mut self.reported, b, false);
            let r = report(term_button(b), MouseEventKind::Release, at, mods, ctx);
            return vec![self.sent(r)];
        }
        Vec::new()
    }

    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn on_wheel(
        &mut self,
        delta: i16,
        at: CellHit,
        mods: KeyMods,
        ctx: &PointerContext,
    ) -> Vec<PointerAction> {
        if mods.ctrl {
            return Vec::new();
        }
        self.wheel_acc += i32::from(delta);
        let notches = self.wheel_acc / WHEEL_DELTA;
        self.wheel_acc %= WHEEL_DELTA;
        if notches == 0 {
            return Vec::new();
        }
        let up = notches > 0;
        let count = notches.unsigned_abs();
        if reporting(ctx, mods) {
            let button = if up {
                TermButton::WheelUp
            } else {
                TermButton::WheelDown
            };
            let r = report(button, MouseEventKind::Press, at, mods, ctx);
            return (0..count).map(|_| self.sent(r)).collect();
        }
        let alt_arrows = ctx.modes.alt_screen && ctx.modes.alternate_scroll;
        match self.wheel {
            WheelLines::Lines(0) => Vec::new(),
            WheelLines::Lines(n) => {
                let lines = count.saturating_mul(n);
                if alt_arrows {
                    vec![PointerAction::Keys {
                        key: if up { Key::Up } else { Key::Down },
                        count: u16::try_from(lines).unwrap_or(u16::MAX),
                    }]
                } else {
                    let lines = i32::try_from(lines).unwrap_or(i32::MAX);
                    vec![PointerAction::Scroll(Scroll::Lines(if up {
                        lines
                    } else {
                        -lines
                    }))]
                }
            }
            WheelLines::Page => {
                if alt_arrows {
                    vec![PointerAction::Keys {
                        key: if up { Key::PageUp } else { Key::PageDown },
                        count: u16::try_from(count).unwrap_or(u16::MAX),
                    }]
                } else {
                    let s = if up { Scroll::PageUp } else { Scroll::PageDown };
                    (0..count).map(|_| PointerAction::Scroll(s)).collect()
                }
            }
        }
    }
}

/// The application gets the pointer when it asked for tracking and Shift is not held.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn reporting(ctx: &PointerContext, mods: KeyMods) -> bool {
    ctx.modes.tracking != MouseTracking::Off && !mods.shift
}

fn set_button(set: &mut MouseButtons, b: MouseButton, on: bool) {
    match b {
        MouseButton::Left => set.left = on,
        MouseButton::Middle => set.middle = on,
        MouseButton::Right => set.right = on,
    }
}

fn is_set(set: MouseButtons, b: MouseButton) -> bool {
    match b {
        MouseButton::Left => set.left,
        MouseButton::Middle => set.middle,
        MouseButton::Right => set.right,
    }
}

fn term_button(b: MouseButton) -> TermButton {
    match b {
        MouseButton::Left => TermButton::Left,
        MouseButton::Middle => TermButton::Middle,
        MouseButton::Right => TermButton::Right,
    }
}

fn clamp_row(row: i32, rows: u16) -> u16 {
    let max = i32::from(rows.max(1)) - 1;
    u16::try_from(row.clamp(0, max)).unwrap_or(0)
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn report(
    button: TermButton,
    kind: MouseEventKind,
    at: CellHit,
    mods: KeyMods,
    ctx: &PointerContext,
) -> MouseReport {
    MouseReport {
        button,
        kind,
        col: at.col,
        row: clamp_row(at.row, ctx.rows),
        mods: Modifiers {
            shift: mods.shift,
            ctrl: mods.ctrl,
            alt: mods.alt,
        },
    }
}

#[cfg(test)]
mod tests;
