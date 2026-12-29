mod launch;
mod list;
mod moves;
mod panes;
mod place;

use dolf_render::CellMetrics;
use dolf_term::GridSize;
use dolf_ui::SplitDir;
use dolf_window::RectPx;

use super::list::Tabs;
use super::*;

fn grid() -> GridSize {
    GridSize::new(80, 24)
}

fn three() -> (Tabs, [TabId; 3]) {
    let mut tabs = Tabs::default();
    let ids = [(); 3].map(|()| tabs.new_tab(grid()).unwrap());
    (tabs, ids)
}

/// The focused pane of the tab `tab`.
fn pane(tabs: &Tabs, tab: TabId) -> PaneId {
    tabs.get(tab).unwrap().focused_pane_id().unwrap()
}

/// Cells of 8 x 16 pixels.
pub(in crate::app) fn cell() -> CellMetrics {
    CellMetrics {
        width_px: 8.0,
        height_px: 16.0,
        baseline_px: 12.0,
        underline_y_px: 13.0,
        underline_h_px: 1.0,
        strike_y_px: 8.0,
    }
}

pub(in crate::app) fn area(w: i32, h: i32) -> RectPx {
    RectPx { x: 0, y: 0, w, h }
}

/// Splits the focused pane of the terminal tab `tab` (no session) and returns the new pane.
pub(crate) fn add_pane(tabs: &mut Tabs, tab: TabId) -> PaneId {
    let id = tabs.next_pane_id();
    let term = tabs.by_id(tab).unwrap().terminal_mut().unwrap();
    // Wide enough for eight halvings of the same pane.
    let space = area(100_000, 4000);
    let halves = (term.focused, id);
    assert_eq!(
        term.split(halves, SplitDir::Right, space, cell(), 96),
        Ok(())
    );
    id
}

/// A tab of two panes side by side in `space`, the second focused: (tabs, tab, left, right).
pub(in crate::app) fn side_by_side(space: RectPx) -> (Tabs, TabId, PaneId, PaneId) {
    let (mut tabs, [a, ..]) = three();
    let first = pane(&tabs, a);
    let second = add_pane(&mut tabs, a);
    assert!(tabs.focus(0, second));
    tabs.by_id(a)
        .unwrap()
        .terminal_mut()
        .unwrap()
        .place(space, 96);
    (tabs, a, first, second)
}
