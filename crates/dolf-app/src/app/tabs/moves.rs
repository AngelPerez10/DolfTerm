//! Where a pane that is dragged lands (E17).

use dolf_render::CellMetrics;
use dolf_ui::{FocusDir, PaneId, PaneLayout, PaneTree};
use dolf_window::RectPx;

use super::SEPARATOR_PX;
use super::place::has_room;
use super::tab::TerminalTab;

/// So near an edge of another pane, as a part of its size, the pane goes to that side of it.
const EDGE: f64 = 0.25;

/// What dropping a pane on another one does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Landing {
    /// It goes to this side of that pane, which gives it half of its place.
    Beside(PaneId, FocusDir),
    /// It changes places with that pane.
    Swap(PaneId),
}

/// Where `pane` lands at the client point `p` of `layout`; `None` over itself and over no pane.
pub(super) fn landing(layout: &PaneLayout, pane: PaneId, p: (i32, i32)) -> Option<Landing> {
    let mut panes = layout.panes.iter();
    let &(target, r) = panes.find(|(id, r)| *id != pane && r.contains(p))?;
    let part = |from: i32, size: i32| (f64::from(from) + 0.5) / f64::from(size);
    let (x, y) = (part(p.0 - r.x, r.w), part(p.1 - r.y, r.h));
    let edges = [
        (x, FocusDir::Left),
        (1.0 - x, FocusDir::Right),
        (y, FocusDir::Up),
        (1.0 - y, FocusDir::Down),
    ];
    let (near, side) = edges.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(if near < EDGE {
        Landing::Beside(target, side)
    } else {
        Landing::Swap(target)
    })
}

/// The tree of `term` with `pane` dropped at the client point `p` of `area`, and the place it gets
/// there; `None` if that changes nothing, or if a half would be too small (see [`has_room`]).
pub(crate) fn dropped(
    term: &TerminalTab,
    pane: PaneId,
    p: (i32, i32),
    area: RectPx,
    cell: CellMetrics,
    dpi: u32,
) -> Option<(PaneTree, RectPx)> {
    let before = term.tree.layout(area, SEPARATOR_PX);
    let mut tree = term.tree.clone();
    // The panes that get half of a place; in a swap, each gets a size that the other had.
    let (moved, halves) = match landing(&before, pane, p)? {
        Landing::Beside(target, side) => {
            let moved = tree.move_beside(pane, target, side);
            (moved, Some([pane, target]))
        }
        Landing::Swap(target) => (tree.swap(pane, target), None),
    };
    if !moved {
        return None;
    }
    let after = tree.layout(area, SEPARATOR_PX);
    let is_half = |id: &PaneId| halves.is_some_and(|halves| halves.contains(id));
    let fits = |(id, leaf): &(PaneId, RectPx)| !is_half(id) || has_room(*leaf, cell, dpi);
    if after == before || !after.panes.iter().all(fits) {
        return None;
    }
    let (_, place) = after.panes.into_iter().find(|(id, _)| *id == pane)?;
    Some((tree, place))
}
