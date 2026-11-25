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
mod tests {
    use super::*;
    use dolf_term::MouseEncoding;

    fn ctx() -> PointerContext {
        PointerContext {
            modes: MouseModes::default(),
            has_selection: false,
            rows: 24,
        }
    }

    fn at(row: i32, col: u16) -> CellHit {
        CellHit {
            row,
            col,
            side: Side::Left,
        }
    }

    fn none() -> KeyMods {
        KeyMods::default()
    }

    fn left() -> MouseButtons {
        MouseButtons {
            left: true,
            ..MouseButtons::default()
        }
    }

    fn controller() -> PointerController {
        PointerController::new(WheelLines::Lines(3))
    }

    #[test]
    fn left_drag_selects_locally() {
        let mut p = controller();
        let c = ctx();
        assert_eq!(
            p.on_down(MouseButton::Left, at(2, 3), none(), 1, &c),
            vec![PointerAction::StartSelection {
                row: 2,
                col: 3,
                side: Side::Left,
                kind: SelectionKind::Simple
            }]
        );
        assert_eq!(
            p.on_move(at(2, 6), none(), left(), &c),
            vec![PointerAction::ExtendSelection {
                row: 2,
                col: 6,
                side: Side::Left
            }]
        );
        assert_eq!(
            p.on_up(MouseButton::Left, at(2, 6), none(), &c),
            vec![PointerAction::FinishSelection]
        );
    }

    #[test]
    fn plain_click_does_not_finish() {
        let mut p = controller();
        let c = ctx();
        p.on_down(MouseButton::Left, at(0, 0), none(), 1, &c);
        assert_eq!(p.on_up(MouseButton::Left, at(0, 0), none(), &c), Vec::new());
    }

    #[test]
    fn click_clears_an_existing_selection() {
        let mut p = controller();
        let c = PointerContext {
            has_selection: true,
            ..ctx()
        };
        let out = p.on_down(MouseButton::Left, at(1, 1), none(), 1, &c);
        assert_eq!(out[0], PointerAction::ClearSelection);
        assert!(matches!(out[1], PointerAction::StartSelection { .. }));
    }

    #[test]
    fn double_and_triple_click_kinds() {
        let mut p = controller();
        let c = ctx();
        for (clicks, want) in [(2, SelectionKind::Word), (3, SelectionKind::Line)] {
            let out = p.on_down(MouseButton::Left, at(0, 0), none(), clicks, &c);
            assert!(matches!(
                out[0],
                PointerAction::StartSelection { kind, .. } if kind == want
            ));
            assert_eq!(
                p.on_up(MouseButton::Left, at(0, 0), none(), &c),
                vec![PointerAction::FinishSelection]
            );
        }
    }

    #[test]
    fn alt_drag_is_block() {
        let mut p = controller();
        let mods = KeyMods {
            alt: true,
            ..none()
        };
        let out = p.on_down(MouseButton::Left, at(0, 0), mods, 1, &ctx());
        assert!(matches!(
            out[0],
            PointerAction::StartSelection {
                kind: SelectionKind::Block,
                ..
            }
        ));
    }

    #[test]
    fn shift_click_extends() {
        let mut p = controller();
        let c = PointerContext {
            has_selection: true,
            ..ctx()
        };
        let mods = KeyMods {
            shift: true,
            ..none()
        };
        assert_eq!(
            p.on_down(MouseButton::Left, at(4, 5), mods, 1, &c),
            vec![PointerAction::ExtendSelection {
                row: 4,
                col: 5,
                side: Side::Left
            }]
        );
    }

    #[test]
    fn drag_above_the_grid_scrolls_and_extends() {
        let mut p = controller();
        let c = ctx();
        p.on_down(MouseButton::Left, at(2, 3), none(), 1, &c);
        assert_eq!(
            p.on_move(at(-3, 4), none(), left(), &c),
            vec![
                PointerAction::Scroll(Scroll::Lines(3)),
                PointerAction::ExtendSelection {
                    row: 0,
                    col: 4,
                    side: Side::Left
                }
            ]
        );
        assert_eq!(
            p.on_move(at(-40, 4), none(), left(), &c)[0],
            PointerAction::Scroll(Scroll::Lines(5))
        );
        assert_eq!(
            p.on_move(at(25, 4), none(), left(), &c),
            vec![
                PointerAction::Scroll(Scroll::Lines(-2)),
                PointerAction::ExtendSelection {
                    row: 23,
                    col: 4,
                    side: Side::Left
                }
            ]
        );
    }

    #[test]
    fn right_click_is_copy_or_paste() {
        let mut p = controller();
        let c = ctx();
        assert_eq!(
            p.on_down(MouseButton::Right, at(0, 0), none(), 1, &c),
            vec![PointerAction::CopyOrPaste]
        );
        assert_eq!(
            p.on_up(MouseButton::Right, at(0, 0), none(), &c),
            Vec::new()
        );
        assert_eq!(
            p.on_down(MouseButton::Middle, at(0, 0), none(), 1, &c),
            Vec::new()
        );
    }

    fn mouse_ctx(tracking: MouseTracking) -> PointerContext {
        PointerContext {
            modes: MouseModes {
                tracking,
                encoding: MouseEncoding::Sgr,
                ..MouseModes::default()
            },
            ..ctx()
        }
    }

    #[test]
    fn mouse_mode_reports_and_shift_overrides() {
        let mut p = controller();
        let c = mouse_ctx(MouseTracking::Drag);
        let want = |kind, button| {
            PointerAction::Report(MouseReport {
                button,
                kind,
                col: 3,
                row: 2,
                mods: Modifiers::default(),
            })
        };
        assert_eq!(
            p.on_down(MouseButton::Left, at(2, 3), none(), 1, &c),
            vec![want(MouseEventKind::Press, TermButton::Left)]
        );
        assert_eq!(
            p.on_move(at(2, 3), none(), left(), &c),
            vec![want(MouseEventKind::Motion, TermButton::Left)]
        );
        assert_eq!(
            p.on_up(MouseButton::Left, at(2, 3), none(), &c),
            vec![want(MouseEventKind::Release, TermButton::Left)]
        );
        let shift = KeyMods {
            shift: true,
            ..none()
        };
        let out = p.on_down(MouseButton::Left, at(2, 3), shift, 1, &c);
        assert!(matches!(out[0], PointerAction::StartSelection { .. }));
    }

    #[test]
    fn releasing_one_of_two_reported_buttons_reports_its_release() {
        let mut p = controller();
        let c = mouse_ctx(MouseTracking::Drag);
        let rep = |button, kind| {
            PointerAction::Report(MouseReport {
                button,
                kind,
                col: 1,
                row: 1,
                mods: Modifiers::default(),
            })
        };
        p.on_down(MouseButton::Left, at(1, 1), none(), 1, &c);
        p.on_down(MouseButton::Right, at(1, 1), none(), 1, &c);
        assert_eq!(
            p.on_up(MouseButton::Left, at(1, 1), none(), &c),
            vec![rep(TermButton::Left, MouseEventKind::Release)]
        );
        assert_eq!(
            p.on_up(MouseButton::Right, at(1, 1), none(), &c),
            vec![rep(TermButton::Right, MouseEventKind::Release)]
        );
    }

    #[test]
    fn locally_pressed_button_is_not_reported_in_motion() {
        let mut p = controller();
        let c = mouse_ctx(MouseTracking::Drag);
        let shift = KeyMods {
            shift: true,
            ..none()
        };
        assert_eq!(
            p.on_down(MouseButton::Right, at(1, 1), shift, 1, &c),
            vec![PointerAction::CopyOrPaste]
        );
        let held = MouseButtons {
            right: true,
            ..MouseButtons::default()
        };
        let out = p.on_move(at(1, 2), none(), held, &c);
        assert!(
            !out.iter().any(|a| matches!(
                a,
                PointerAction::Report(MouseReport {
                    button: TermButton::Right,
                    ..
                })
            )),
            "{out:?}"
        );
    }

    #[test]
    fn wheel_scrolls_history_by_notches() {
        let mut p = controller();
        let c = ctx();
        assert_eq!(
            p.on_wheel(120, at(0, 0), none(), &c),
            vec![PointerAction::Scroll(Scroll::Lines(3))]
        );
        assert_eq!(
            p.on_wheel(-240, at(0, 0), none(), &c),
            vec![PointerAction::Scroll(Scroll::Lines(-6))]
        );
        assert_eq!(p.on_wheel(60, at(0, 0), none(), &c), Vec::new());
        assert_eq!(
            p.on_wheel(60, at(0, 0), none(), &c),
            vec![PointerAction::Scroll(Scroll::Lines(3))]
        );
        let ctrl = KeyMods {
            ctrl: true,
            ..none()
        };
        assert_eq!(p.on_wheel(120, at(0, 0), ctrl, &c), Vec::new());
    }

    #[test]
    fn wheel_in_alt_screen_sends_arrows() {
        let mut p = controller();
        let c = PointerContext {
            modes: MouseModes {
                alt_screen: true,
                alternate_scroll: true,
                ..MouseModes::default()
            },
            ..ctx()
        };
        assert_eq!(
            p.on_wheel(120, at(0, 0), none(), &c),
            vec![PointerAction::Keys {
                key: Key::Up,
                count: 3
            }]
        );
    }

    #[test]
    fn wheel_with_mouse_mode_reports() {
        let mut p = controller();
        let c = mouse_ctx(MouseTracking::Click);
        assert_eq!(
            p.on_wheel(120, at(1, 2), none(), &c),
            vec![PointerAction::Report(MouseReport {
                button: TermButton::WheelUp,
                kind: MouseEventKind::Press,
                col: 2,
                row: 1,
                mods: Modifiers::default()
            })]
        );
    }

    #[test]
    fn wheel_page_setting_pages() {
        let mut p = PointerController::new(WheelLines::Page);
        assert_eq!(
            p.on_wheel(120, at(0, 0), none(), &ctx()),
            vec![PointerAction::Scroll(Scroll::PageUp)]
        );
    }

    #[test]
    fn cancel_forgets_the_drag() {
        let mut p = controller();
        let c = ctx();
        p.on_down(MouseButton::Left, at(0, 0), none(), 1, &c);
        assert_eq!(p.cancel(), Vec::new());
        assert_eq!(p.on_move(at(0, 5), none(), left(), &c), Vec::new());
        assert_eq!(p.on_up(MouseButton::Left, at(0, 5), none(), &c), Vec::new());
    }

    #[test]
    fn cancel_releases_reported_buttons() {
        let mut p = controller();
        let c = mouse_ctx(MouseTracking::Drag);
        // Column 2, row 3.
        p.on_down(MouseButton::Left, at(3, 2), none(), 1, &c);
        assert_eq!(
            p.cancel(),
            vec![PointerAction::Report(MouseReport {
                button: TermButton::Left,
                kind: MouseEventKind::Release,
                col: 2,
                row: 3,
                mods: Modifiers::default(),
            })]
        );
        assert_eq!(p.cancel(), Vec::new());
        // The real release that follows is no longer reported.
        assert_eq!(p.on_up(MouseButton::Left, at(3, 2), none(), &c), Vec::new());
    }

    #[test]
    fn cancel_releases_every_held_button_at_the_last_report() {
        let mut p = controller();
        let c = mouse_ctx(MouseTracking::Drag);
        let ctrl = KeyMods {
            ctrl: true,
            ..none()
        };
        p.on_down(MouseButton::Right, at(1, 1), none(), 1, &c);
        p.on_down(MouseButton::Left, at(1, 1), none(), 1, &c);
        p.on_move(at(4, 7), ctrl, left(), &c);
        let release = |button| {
            PointerAction::Report(MouseReport {
                button,
                kind: MouseEventKind::Release,
                col: 7,
                row: 4,
                mods: Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                },
            })
        };
        assert_eq!(
            p.cancel(),
            vec![release(TermButton::Left), release(TermButton::Right)]
        );
    }

    #[test]
    fn cancel_without_reported_buttons_reports_nothing() {
        let mut p = controller();
        let c = mouse_ctx(MouseTracking::Motion);
        assert_eq!(p.cancel(), Vec::new());
        // Motion and wheel reports hold no button.
        p.on_move(at(1, 1), none(), MouseButtons::default(), &c);
        p.on_wheel(120, at(1, 1), none(), &c);
        assert_eq!(p.cancel(), Vec::new());
        // A press whose release was already reported is not released again.
        p.on_down(MouseButton::Middle, at(1, 1), none(), 1, &c);
        p.on_up(MouseButton::Middle, at(1, 1), none(), &c);
        assert_eq!(p.cancel(), Vec::new());
    }
}
