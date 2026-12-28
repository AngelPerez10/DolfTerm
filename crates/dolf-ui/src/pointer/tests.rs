use dolf_term::MouseEncoding;

use super::*;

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
