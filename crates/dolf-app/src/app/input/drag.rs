//! What every drag of the pointer shares: when a press becomes one, and what ends them all.

use dolf_window::Window;

use crate::app::Terminal;

/// How far the pointer goes, in DIPs, before a press is a drag, or before it is no longer still.
const DRAG_DIP: f32 = 4.0;

impl Terminal {
    /// Whether a pointer that went `px` pixels away from its press is dragging.
    pub(super) fn is_drag(&self, px: u32) -> bool {
        #[allow(clippy::cast_precision_loss)] // the width of a screen
        let px = px as f32;
        px >= DRAG_DIP * self.scale()
    }

    /// The same for a pointer that went from the client pixel `from` to `to`.
    pub(super) fn is_far(&self, from: (i32, i32), to: (i32, i32)) -> bool {
        self.is_drag(from.0.abs_diff(to.0).max(from.1.abs_diff(to.1)))
    }

    /// The window lost the focus or the pointer: every drag ends, that of a separator where it is
    /// and the others with nothing moved, and a press on a field is forgotten.
    pub(in crate::app) fn end_drags(&mut self, window: &Window) {
        self.end_separator_drag(window);
        self.end_pane_drag(window);
        self.cancel_tab_drag();
        self.cancel_field_press();
    }
}
