//! Terminal pane state: grid size, dirty flag and the last frame.

use crate::layout::{grid_for, padding_px};
use dolf_render::CellMetrics;
use dolf_term::{GridSize, RenderFrame};

/// State of one terminal pane. Holds no session and no GPU resources.
#[derive(Debug)]
pub struct TerminalPane {
    grid: GridSize,
    dirty: bool,
    frame: RenderFrame,
}

impl TerminalPane {
    #[must_use]
    pub fn new(grid: GridSize) -> Self {
        Self {
            grid,
            dirty: true,
            frame: RenderFrame::default(),
        }
    }

    #[must_use]
    pub fn grid(&self) -> GridSize {
        self.grid
    }

    /// Recomputes the grid for a new client size/cell/DPI; `Some(new)` only when it changed.
    /// An empty client area (minimised) keeps the current grid and returns `None`.
    pub fn on_layout(
        &mut self,
        client_px: (u32, u32),
        cell: CellMetrics,
        dpi: u32,
    ) -> Option<GridSize> {
        let new = grid_for(client_px, cell, padding_px(dpi))?;
        if new == self.grid {
            return None;
        }
        self.grid = new;
        self.dirty = true;
        Some(new)
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Returns whether a redraw is pending and clears the flag.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn frame_mut(&mut self) -> &mut RenderFrame {
        &mut self.frame
    }

    #[must_use]
    pub fn frame(&self) -> &RenderFrame {
        &self.frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell() -> CellMetrics {
        CellMetrics {
            width_px: 10.0,
            height_px: 20.0,
            baseline_px: 16.0,
            underline_y_px: 17.0,
            underline_h_px: 1.0,
            strike_y_px: 10.0,
        }
    }

    #[test]
    fn layout_reports_only_changes() {
        let mut pane = TerminalPane::new(GridSize::new(80, 24));
        let first = pane.on_layout((1000, 600), cell(), 96);
        assert!(first.is_some());
        assert_eq!(pane.grid(), first.expect("some"));
        assert_eq!(pane.on_layout((1000, 600), cell(), 96), None);
    }

    #[test]
    fn dirty_flag_is_taken_once() {
        let mut pane = TerminalPane::new(GridSize::new(80, 24));
        pane.take_dirty();
        pane.mark_dirty();
        assert!(pane.take_dirty());
        assert!(!pane.take_dirty());
    }
}
