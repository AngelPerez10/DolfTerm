//! What the pointer finds in a tab of two panes, and which keys type something.

use dolf_term::{Key, KeyEvent, Modifiers, Win32Key};

use super::keyboard::Encoded;
use super::pointer::{Under, pane_hit, under_pointer, wheel_target};
use super::separator::grab_zone;
use super::typing::{pressed_keys, typed_chars};
use crate::app::tabs::tests::{area, cell, side_by_side};
use crate::app::tabs::{SEPARATOR_PX, rect_size};

#[test]
fn only_what_shows_counts_as_typed() {
    let record = |unicode, down, repeat| Win32Key {
        vk: 0,
        scan: 0,
        unicode,
        down,
        repeat,
        control: 0,
    };
    let win32 = |records: &[Win32Key]| typed_chars(&Encoded::Win32(records.to_vec()));
    assert_eq!(win32(&[record(0x61, true, 1), record(0x61, false, 1)]), 1);
    assert_eq!(win32(&[record(0x61, true, 3)]), 3);
    // Enter, Backspace as Delete, an arrow and Ctrl+C.
    for unicode in [0x0d, 0x7f, 0, 3] {
        assert_eq!(win32(&[record(unicode, true, 1)]), 0, "{unicode}");
    }
    // A face is one character in two units.
    assert_eq!(
        win32(&[record(0xd83d, true, 1), record(0xde00, true, 1)]),
        1
    );
    let key = |key, ctrl| KeyEvent {
        key,
        mods: Modifiers {
            ctrl,
            ..Modifiers::default()
        },
        vk: 0,
        scan: 0,
    };
    let keys = vec![
        key(Key::Char('a'), false),
        key(Key::Char('c'), true),
        key(Key::Enter, false),
    ];
    let keys = Encoded::Vt(keys);
    assert_eq!((typed_chars(&keys), pressed_keys(&keys)), (1, 3));
    // Shift alone presses nothing; Enter held down, as many times as it repeats.
    let mut shift = record(0, true, 1);
    shift.vk = 0x10;
    let pressed = [shift, record(0x0d, true, 4), record(0x0d, false, 1)];
    assert_eq!(pressed_keys(&Encoded::Win32(pressed.to_vec())), 4);
}

#[test]
fn a_press_finds_the_pane_or_the_separator_under_it() {
    let space = area(800, 600);
    let (tabs, a, left, right) = side_by_side(space);
    let term = tabs.get(a).unwrap().terminal().unwrap();
    let sep = term.tree.layout(space, SEPARATOR_PX).separators[0];
    let x = sep.rect.x;
    // The grab zone of 6 px: 3 px either side of the 1 px line.
    for p in [x - 3, x, x + 3] {
        assert_eq!(
            under_pointer(term, space, (p, 300), 6),
            Some(Under::Separator(sep)),
            "{p}"
        );
    }
    assert_eq!(
        under_pointer(term, space, (x - 4, 300), 6),
        Some(Under::Pane(left))
    );
    assert_eq!(
        under_pointer(term, space, (x + 4, 300), 6),
        Some(Under::Pane(right))
    );
    assert_eq!(under_pointer(term, space, (900, 300), 6), None);
    // The top of each pane is its header, and the separator goes on between them.
    for (pane, x) in [(left, x - 4), (right, x + 4)] {
        let under = |y| under_pointer(term, space, (x, y), 6);
        assert_eq!(under(0), Some(Under::Header(pane)));
        assert_eq!(under(31), Some(Under::Header(pane)));
        assert_eq!(under(32), Some(Under::Pane(pane)));
    }
    let over_line = under_pointer(term, space, (x, 10), 6);
    assert_eq!(over_line, Some(Under::Separator(sep)));
}

/// What is behind the maximized pane is under no pointer, nor are the separators.
#[test]
fn a_maximized_pane_is_all_there_is() {
    let space = area(800, 600);
    let (mut tabs, a, left, _) = side_by_side(space);
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    let line = term.layout(space).separators[0].rect.x;
    term.focus(left);
    term.set_maximized(true);
    term.place(space, 96);
    for x in [5, line, 790] {
        assert_eq!(
            under_pointer(term, space, (x, 300), 6),
            Some(Under::Pane(left))
        );
        assert_eq!(
            under_pointer(term, space, (x, 5), 6),
            Some(Under::Header(left))
        );
    }
}

#[test]
fn the_resize_zone_is_the_grab_zone() {
    let space = area(800, 600);
    let (tabs, a, ..) = side_by_side(space);
    let term = tabs.get(a).unwrap().terminal().unwrap();
    let sep = term.tree.layout(space, SEPARATOR_PX).separators[0];
    // 6 DIP at 100 %, 125 % and 150 %.
    for grab in [6, 8, 9] {
        let zone = grab_zone(&sep, grab);
        for x in sep.rect.x - 6..=sep.rect.x + 6 {
            let on = matches!(
                under_pointer(term, space, (x, 300), grab),
                Some(Under::Separator(_))
            );
            assert_eq!(zone.contains((x, 300)), on, "grab {grab}, x {x}");
        }
    }
}

#[test]
fn wheel_scrolls_the_pane_under_the_pointer() {
    use dolf_term::Side;
    use dolf_ui::{CellHit, PointerAction, PointerContext};
    use dolf_window::KeyMods;
    let space = area(800, 600);
    let (mut tabs, a, left, right) = side_by_side(space);
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    // Over the left pane, which has no focus: the wheel is the left pane's.
    let target = wheel_target(term, space, (200, 300), 6);
    assert_eq!(target, Some(left));
    let ctx = PointerContext {
        modes: dolf_term::MouseModes::default(),
        has_selection: false,
        rows: 24,
    };
    let at = CellHit {
        row: 5,
        col: 5,
        side: Side::Left,
    };
    let pointer = &mut term.pane_mut(left).unwrap().pointer;
    let actions = pointer.on_wheel(120, at, KeyMods::default(), &ctx);
    assert!(
        matches!(actions.as_slice(), [PointerAction::Scroll(_)]),
        "{actions:?}"
    );
    assert_eq!(term.focused, right, "the wheel moves no focus");
    // Over the right pane, and over the separator, the focused pane's.
    assert_eq!(wheel_target(term, space, (700, 300), 6), Some(right));
    let sep = term.tree.layout(space, SEPARATOR_PX).separators[0].rect;
    assert_eq!(wheel_target(term, space, (sep.x, 300), 6), Some(right));
}

#[test]
fn mouse_reports_count_the_cells_of_their_own_pane() {
    use dolf_term::{MouseModes, MouseTracking};
    use dolf_ui::{PointerAction, PointerContext};
    use dolf_window::{KeyMods, MouseButton};
    let space = area(800, 600);
    let (mut tabs, a, left, right) = side_by_side(space);
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    for id in [left, right] {
        let pane = term.pane_mut(id).unwrap();
        let _ = pane.screen.on_layout(rect_size(pane.rect), cell(), 96);
    }
    let r = term.pane(right).unwrap().rect;
    assert!(r.x > 300, "{r:?}");
    // Column 3, row 2 of the right pane: from its own corner plus the 10 px padding.
    let p = (r.x + 10 + 3 * 8 + 1, r.y + 10 + 2 * 16 + 1);
    let at = pane_hit(term, right, p, cell(), 10.0).unwrap();
    assert_eq!((at.row, at.col), (2, 3));
    // The same point, held by the left pane (a press that went on over the right one), is
    // clamped to the left pane's last column.
    let cols = term.pane(left).unwrap().screen.grid().cols;
    let held = pane_hit(term, left, p, cell(), 10.0).unwrap();
    assert_eq!((held.row, held.col), (2, cols - 1));
    let reporting = PointerContext {
        modes: MouseModes {
            tracking: MouseTracking::Click,
            ..MouseModes::default()
        },
        has_selection: false,
        rows: 24,
    };
    let pointer = &mut term.pane_mut(right).unwrap().pointer;
    let pressed = pointer.on_down(MouseButton::Left, at, KeyMods::default(), 1, &reporting);
    let [PointerAction::Report(report)] = pressed.as_slice() else {
        panic!("{pressed:?}");
    };
    assert_eq!((report.row, report.col), (2, 3));
}
