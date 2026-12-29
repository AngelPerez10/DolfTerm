//! Where a pane goes: its header and its content in its leaf of the tree, the least it may have,
//! and the separators that are dragged down to that.

use dolf_render::CellMetrics;
use dolf_term::GridSize;
use dolf_ui::chrome::theme::PANE_HEADER_H;
use dolf_ui::{MIN_COLS, MIN_ROWS, PaneId, PaneTree, Separator, grid_for, padding_px};
use dolf_window::RectPx;

use super::SEPARATOR_PX;
use super::tab::TerminalTab;

/// The header and the content of a pane whose leaf of the tree is `leaf` (E17). With no room for
/// both the content goes first: a window can be made that small.
pub(crate) fn split_header(leaf: RectPx, dpi: u32) -> (RectPx, RectPx) {
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)] // a few dozen pixels
    let header = (PANE_HEADER_H * dpi as f32 / 96.0).round() as i32;
    let all = leaf.h.max(0);
    let header = header.min(all);
    let content = RectPx {
        y: leaf.y + header,
        h: all - header,
        ..leaf
    };
    (RectPx { h: header, ..leaf }, content)
}

/// The grid of a pane whose leaf is `leaf`: the cells of `cell` inside the padding of its content.
/// `None` if there is none.
pub(crate) fn leaf_grid(leaf: RectPx, cell: CellMetrics, dpi: u32) -> Option<GridSize> {
    let (_, content) = split_header(leaf, dpi);
    let side = |v: i32| u32::try_from(v).unwrap_or(0);
    grid_for((side(content.w), side(content.h)), cell, padding_px(dpi))
}

/// Whether a pane in `leaf` has the least it may after a split: [`MIN_COLS`] x [`MIN_ROWS`].
pub(super) fn has_room(leaf: RectPx, cell: CellMetrics, dpi: u32) -> bool {
    leaf_grid(leaf, cell, dpi).is_some_and(|g| g.cols >= MIN_COLS && g.rows >= MIN_ROWS)
}

/// The cell size in whole pixels, rounded up: what [`PaneTree`] checks its minimum with, which
/// knows neither the header nor the padding.
pub(super) fn whole_cell(cell: CellMetrics) -> (u32, u32) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let px = (
        cell.width_px.ceil().max(1.0) as u32,
        cell.height_px.ceil().max(1.0) as u32,
    );
    px
}

/// The size of `r` in pixels, at least 1 x 1 (a pane always has a grid).
pub(crate) fn rect_size(r: RectPx) -> (u32, u32) {
    let side = |v: i32| u32::try_from(v).unwrap_or(0).max(1);
    (side(r.w), side(r.h))
}

/// The tree of `term` with the separator `sep` (from its layout in `area`) dragged so its line
/// starts at `to_px` (E12): as far towards it as keeps every pane at [`MIN_COLS`] x [`MIN_ROWS`]
/// cells of `cell` (a pane already smaller is not made smaller). `None` when nothing moves: the
/// separator is there already, its split is gone, or the minimum holds it.
pub(crate) fn dragged_tree(
    term: &TerminalTab,
    sep: &Separator,
    to_px: i32,
    area: RectPx,
    cell: CellMetrics,
    dpi: u32,
) -> Option<PaneTree> {
    let grids = |tree: &PaneTree| -> Vec<(PaneId, GridSize)> {
        let panes = tree.layout(area, SEPARATOR_PX).panes.into_iter();
        let grid = |leaf| leaf_grid(leaf, cell, dpi).unwrap_or(GridSize::new(1, 1));
        panes.map(|(id, leaf)| (id, grid(leaf))).collect()
    };
    let before = grids(&term.tree);
    let fits = |tree: &PaneTree| {
        grids(tree).iter().all(|(id, g)| {
            before.iter().find(|(b, _)| b == id).is_none_or(|(_, b)| {
                g.cols >= b.cols.min(MIN_COLS) && g.rows >= b.rows.min(MIN_ROWS)
            })
        })
    };
    // The tree stops the line at the minimum of bare cells; the rest is checked by `fits`.
    let mut tree = term.tree.clone();
    tree.drag_within(sep, to_px, area, whole_cell(cell), fits);
    // Compared by the layout: the same line at another ratio is no move.
    let changed = tree.layout(area, SEPARATOR_PX) != term.tree.layout(area, SEPARATOR_PX);
    changed.then_some(tree)
}
