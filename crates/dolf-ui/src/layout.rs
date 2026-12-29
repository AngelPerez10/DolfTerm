//! Grid layout: how many cells fit in the terminal pane, and which cell is under a point.

use std::ops::RangeInclusive;

use dolf_render::CellMetrics;
use dolf_term::{GridSize, MAX_COLS, MAX_ROWS, MIN_TERM_COLS, Side};

/// Terminal padding in physical pixels: 10 DIP at `dpi`.
#[must_use]
pub fn padding_px(dpi: u32) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let dpi = dpi as f32;
    10.0 * dpi / 96.0
}

/// Cells that fit in the terminal pane `area_px` (its size in physical pixels, not the whole
/// client area) after removing `padding_px` on every side; `None` when the pane is empty on any
/// axis (minimised).
#[must_use]
pub fn grid_for(area_px: (u32, u32), cell: CellMetrics, padding_px: f32) -> Option<GridSize> {
    let (w, h) = area_px;
    if w == 0 || h == 0 {
        return None;
    }
    let cols = cells_along(w, cell.width_px, padding_px, MIN_TERM_COLS..=MAX_COLS);
    let rows = cells_along(h, cell.height_px, padding_px, 1..=MAX_ROWS);
    Some(GridSize {
        cols,
        rows,
        cell_width_px: px_u16(cell.width_px),
        cell_height_px: px_u16(cell.height_px),
    })
}

/// The cell under a pointer position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellHit {
    /// May be negative or `>= rows` when the pointer is outside the grid (captured drag).
    pub row: i32,
    /// Clamped to `0..cols`.
    pub col: u16,
    /// Which half of the cell the point is in.
    pub side: Side,
}

/// Maps a client-area pixel position to the cell under it, for a grid whose top-left cell
/// starts at the client pixel `origin_px` (the pane origin plus the padding).
#[must_use]
pub fn cell_at(
    pos_px: (i32, i32),
    cell: CellMetrics,
    origin_px: (f32, f32),
    grid: GridSize,
) -> CellHit {
    let cw = cell.width_px.max(1.0);
    let ch = cell.height_px.max(1.0);
    #[allow(clippy::cast_precision_loss)]
    let (x, y) = (
        (pos_px.0 as f32 - origin_px.0) / cw,
        (pos_px.1 as f32 - origin_px.1) / ch,
    );
    let cols = grid.cols.max(1);
    let (col, side) = if x.is_nan() || x < 0.0 {
        (0, Side::Left)
    } else if x >= f32::from(cols) {
        (cols - 1, Side::Right)
    } else {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let col = (x.floor() as u16).min(cols - 1);
        let side = if x.fract() > 0.5 {
            Side::Right
        } else {
            Side::Left
        };
        (col, side)
    };
    #[allow(clippy::cast_possible_truncation)]
    let row = if y.is_nan() {
        0
    } else {
        y.floor().clamp(-1.0e9, 1.0e9) as i32
    };
    CellHit { row, col, side }
}

/// `floor((dim - 2 * padding) / cell)` clamped to `limits`.
fn cells_along(dim_px: u32, cell_px: f32, padding_px: f32, limits: RangeInclusive<u16>) -> u16 {
    #[allow(clippy::cast_precision_loss)]
    let usable = dim_px as f32 - 2.0 * padding_px;
    if cell_px.is_nan() || cell_px < 1.0 || usable.is_nan() {
        return *limits.start();
    }
    let (min, max) = limits.into_inner();
    let n = (usable / cell_px)
        .floor()
        .clamp(f32::from(min), f32::from(max));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = n as u16;
    n
}

fn px_u16(v: f32) -> u16 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let v = v.round().clamp(1.0, f32::from(u16::MAX)) as u16;
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TerminalPane;

    pub(crate) fn cell(w: f32, h: f32) -> CellMetrics {
        CellMetrics {
            width_px: w,
            height_px: h,
            baseline_px: h - 4.0,
            underline_y_px: h - 3.0,
            underline_h_px: 1.0,
            strike_y_px: h / 2.0,
        }
    }

    #[test]
    fn cell_at_maps_pixels_to_cells() {
        let g = GridSize::new(80, 24);
        let c = cell(10.0, 20.0);
        let hit = |x, y| cell_at((x, y), c, (10.0, 10.0), g);
        assert_eq!(
            hit(15, 15),
            CellHit {
                row: 0,
                col: 0,
                side: Side::Left
            }
        );
        assert_eq!(
            hit(24, 15),
            CellHit {
                row: 0,
                col: 1,
                side: Side::Left
            }
        );
        assert_eq!(
            hit(29, 15),
            CellHit {
                row: 0,
                col: 1,
                side: Side::Right
            }
        );
    }

    #[test]
    fn cell_at_uses_the_pane_origin() {
        let g = GridSize::new(80, 24);
        let c = cell(10.0, 20.0);
        let origin = (291.0, 54.0);
        assert_eq!(
            cell_at((291, 54), c, origin, g),
            CellHit {
                row: 0,
                col: 0,
                side: Side::Left
            }
        );
        let left = cell_at((290, 54), c, origin, g);
        assert_eq!((left.row, left.col, left.side), (0, 0, Side::Left));
        assert_eq!(cell_at((301, 74), c, origin, g).col, 1);
        assert_eq!(cell_at((301, 74), c, origin, g).row, 1);
        assert_eq!(cell_at((301, 53), c, origin, g).row, -1);
    }

    #[test]
    fn cell_at_outside_the_grid() {
        let g = GridSize::new(80, 24);
        let c = cell(10.0, 20.0);
        assert!(cell_at((15, -30), c, (10.0, 10.0), g).row < 0);
        assert_eq!(cell_at((15, 5000), c, (10.0, 10.0), g).row, 249);
        let far = cell_at((100_000, 15), c, (10.0, 10.0), g);
        assert_eq!((far.col, far.side), (79, Side::Right));
        assert_eq!(cell_at((-50, 15), c, (10.0, 10.0), g).col, 0);
    }

    #[test]
    fn grid_fits_client_minus_padding() {
        let g = grid_for((1600, 1000), cell(10.0, 20.0), 12.5).expect("grid");
        assert_eq!((g.cols, g.rows), (157, 48));
        assert_eq!((g.cell_width_px, g.cell_height_px), (10, 20));
        assert!((padding_px(120) - 12.5).abs() < f32::EPSILON);
        assert!((padding_px(96) - 10.0).abs() < f32::EPSILON);
    }

    #[test]
    fn zero_client_size_keeps_grid() {
        assert_eq!(grid_for((0, 0), cell(10.0, 20.0), 10.0), None);
        assert_eq!(grid_for((800, 0), cell(10.0, 20.0), 10.0), None);
        let mut pane = TerminalPane::new(GridSize::new(80, 24));
        assert_eq!(pane.on_layout((0, 0), cell(10.0, 20.0), 96), None);
        assert_eq!(pane.grid(), GridSize::new(80, 24));
    }

    #[test]
    fn grid_is_clamped_to_limits() {
        let g = grid_for((100_000, 100_000), cell(10.0, 20.0), 0.0).expect("grid");
        assert_eq!((g.cols, g.rows), (MAX_COLS, MAX_ROWS));
        let g = grid_for((5, 5), cell(10.0, 20.0), 10.0).expect("grid");
        assert_eq!((g.cols, g.rows), (2, 1), "room for a wide character");
    }

    #[test]
    fn dpi_change_recomputes_grid() {
        let mut pane = TerminalPane::new(GridSize::new(80, 24));
        let a = pane
            .on_layout((1600, 1000), cell(10.0, 20.0), 96)
            .expect("first");
        let b = pane
            .on_layout((1600, 1000), cell(20.0, 40.0), 192)
            .expect("changed");
        assert!(b.cols < a.cols && b.cols.abs_diff(a.cols / 2) <= 2);
        assert!(b.rows.abs_diff(a.rows / 2) <= 2);
    }
}
