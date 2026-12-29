//! What the pointer finds in a tab of two panes.

use super::pointer::{Under, pane_hit, under_pointer, wheel_target};
use super::separator::grab_zone;
use crate::app::tabs::tests::{area, cell, side_by_side};
use crate::app::tabs::{SEPARATOR_PX, rect_size};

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

#[cfg(debug_assertions)]
#[test]
fn an_agent_meter_is_outside_the_pty_for_clicks_and_the_wheel() {
    use dolf_ui::chrome::sidebar::quota::Meters;
    use dolf_ui::views::usage::{UsageSource, fixture};
    let space = area(1000, 500);
    let (mut tabs, a, left, right) = side_by_side(space);
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    let p = term.pane_mut(left).unwrap();
    let meters = Meters::new(&fixture(), UsageSource::Read("12:00".into()), |_, _| {
        Some(50)
    });
    p.agent.on_agent(Some(0), std::time::Instant::now());
    p.reserve_usage(&meters, 1, false, cell(), 96);
    let strip = p.usage_strip.unwrap().0;
    assert_eq!(
        under_pointer(term, space, (60, strip.y), 6),
        Some(Under::Meter)
    );
    assert_eq!(wheel_target(term, space, (60, strip.y + 20), 6), None);
    assert_eq!(wheel_target(term, space, (60, strip.y - 1), 6), Some(left));
    assert_eq!(
        wheel_target(term, space, (650, strip.y + 20), 6),
        Some(right)
    );
}
