//! Grid layout: how many cells fit in the client area.

use dolf_render::CellMetrics;
use dolf_term::{GridSize, MAX_COLS, MAX_ROWS};

/// Terminal padding in physical pixels: 10 DIP at `dpi`.
#[must_use]
pub fn padding_px(dpi: u32) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let dpi = dpi as f32;
    10.0 * dpi / 96.0
}

/// Cells that fit in `client_px` after removing `padding_px` on every side; `None` when the
/// client area is empty on any axis (minimised).
#[must_use]
pub fn grid_for(client_px: (u32, u32), cell: CellMetrics, padding_px: f32) -> Option<GridSize> {
    let (w, h) = client_px;
    if w == 0 || h == 0 {
        return None;
    }
    let cols = cells_along(w, cell.width_px, padding_px, MAX_COLS);
    let rows = cells_along(h, cell.height_px, padding_px, MAX_ROWS);
    Some(GridSize {
        cols,
        rows,
        cell_width_px: px_u16(cell.width_px),
        cell_height_px: px_u16(cell.height_px),
    })
}

/// `floor((dim - 2 * padding) / cell)` clamped to `1..=max`.
fn cells_along(dim_px: u32, cell_px: f32, padding_px: f32, max: u16) -> u16 {
    #[allow(clippy::cast_precision_loss)]
    let usable = dim_px as f32 - 2.0 * padding_px;
    if cell_px.is_nan() || cell_px < 1.0 || usable.is_nan() {
        return 1;
    }
    let n = (usable / cell_px).floor().clamp(1.0, f32::from(max));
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
        assert_eq!((g.cols, g.rows), (1, 1));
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
