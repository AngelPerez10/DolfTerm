//! Dragging a tab along the title bar to change the order of the tabs (E18).
//!
//! The tab follows the pointer and the others make room for it as it passes them. A press that
//! does not go far enough is the click it always was.

use dolf_ui::ChromeLayout;
use dolf_window::{Control, MouseButton, Window, WindowEvent};
use tracing::debug;

use crate::app::fields::Focus;
use crate::app::tabs::TabId;
use crate::app::{Terminal, merge};
use crate::host::chrome_click_accepted;

/// A tab that was pressed with the left button, until it is released.
#[derive(Debug, Clone, Copy)]
pub(in crate::app) struct TabDrag {
    tab: TabId,
    /// Its place before the drag, to go back to.
    from: usize,
    /// The client pixel where it was pressed.
    pressed_x: i32,
    /// From its left edge to where it was pressed, in DIPs.
    grab: f32,
    /// Where its left edge is drawn, in DIPs; `None` until the pointer goes far enough.
    x: Option<f32>,
}

impl Terminal {
    /// Where the active tab is drawn while it is dragged, in DIPs.
    pub(in crate::app) fn dragged_tab_x(&self) -> Option<f32> {
        let active = self.tabs.active()?.id;
        let drag = self.tab_drag.as_ref().filter(|drag| drag.tab == active)?;
        drag.x
    }

    /// After a press of `button` at the client pixel `x`: if it holds a tab, it may be the start of
    /// a drag. Alone, a tab has no other place to go.
    pub(super) fn press_tab(&mut self, button: MouseButton, x: i32) {
        self.tab_drag = None;
        // Security rule S20: only a press posted to a background window arrives without the focus.
        if button != MouseButton::Left || !chrome_click_accepted(self.focused) {
            return;
        }
        let Some(index) = self.chrome.pressed_tab().filter(|_| self.tabs.len() > 1) else {
            return;
        };
        let layout = self.chrome.layout();
        let slot = layout.slot_of(index, self.tabs.active_index());
        let rect = slot.and_then(|slot| layout.tabs.get(slot));
        let tab = self.tabs.iter().nth(index);
        if let (Some(rect), Some(tab)) = (rect, tab) {
            self.tab_drag = Some(TabDrag {
                tab: tab.id,
                from: index,
                pressed_x: x,
                grab: self.chrome.to_dip(x, 0).0 - rect.x,
                x: None,
            });
        }
    }

    /// A pointer event with a tab pressed; `None` if it is not of a drag, which then goes where it
    /// always does.
    pub(super) fn tab_drag_pointer(
        &mut self,
        window: &Window,
        event: &WindowEvent,
    ) -> Option<Control> {
        let drag = self.tab_drag?;
        let mut control = Control::Idle;
        match *event {
            WindowEvent::MouseMove { x, .. } => {
                if drag.x.is_none() {
                    if !self.is_drag(x.abs_diff(drag.pressed_x)) {
                        return None;
                    }
                    control = self.start_tab_drag(window, drag);
                }
                self.drag_tab(x);
            }
            WindowEvent::MouseUp {
                button: MouseButton::Left,
                x,
                ..
            } => {
                // Dropped where it is released, wherever the last move was.
                if drag.x.is_some() {
                    self.drag_tab(x);
                }
                self.tab_drag = None;
                drag.x?;
                debug!(tab = drag.tab.0, "tab drag ended");
                self.needs_frame = true;
            }
            _ => {
                drag.x?;
            }
        }
        Some(merge(control, self.pending_frame()))
    }

    /// The pointer went far enough: the press is no click any more. The tab is shown, as a click
    /// does, so that what is moved is what is seen.
    fn start_tab_drag(&mut self, window: &Window, drag: TabDrag) -> Control {
        debug!(tab = drag.tab.0, "tab drag started");
        self.chrome.on_cancel();
        self.set_focus(Focus::Content);
        match self.tabs.index_of(drag.tab) {
            Some(index) => self.show_tab(window, index),
            None => Control::Idle,
        }
    }

    /// Takes the dragged tab to the pointer at the client pixel `x`, and to the place it is over.
    fn drag_tab(&mut self, x: i32) {
        let index = self.tabs.active_index();
        let active = self.tabs.active().map(|tab| tab.id);
        let Some(drag) = self.tab_drag.as_mut().filter(|d| Some(d.tab) == active) else {
            self.cancel_tab_drag();
            return;
        };
        let layout = self.chrome.layout();
        let left = self.chrome.to_dip(x, 0).0 - drag.grab;
        let Some((slot, left)) = layout.slot_near(left) else {
            return;
        };
        self.needs_frame |= drag.x != Some(left);
        drag.x = Some(left);
        if layout.slot_of(index, index) != Some(slot) {
            let index = index_in(layout, slot, drag.from);
            self.needs_frame |= self.tabs.move_tab(drag.tab, index);
        }
        // Its index changes with its place.
        self.chrome.hover_tab(Some(self.tabs.active_index()));
    }

    /// The tabs were laid out again: a drag ends if another tab came to the front.
    pub(in crate::app) fn check_tab_drag(&mut self) {
        let active = self.tabs.active().map(|tab| tab.id);
        let moving = self.tab_drag.filter(|drag| drag.x.is_some());
        if moving.is_some_and(|drag| Some(drag.tab) != active) {
            self.cancel_tab_drag();
        }
    }

    /// Ends the drag of a tab, if there is one, and puts it back where it was; `true` if it was
    /// moving.
    pub(in crate::app) fn cancel_tab_drag(&mut self) -> bool {
        let Some(drag) = self.tab_drag.take().filter(|drag| drag.x.is_some()) else {
            return false;
        };
        debug!(tab = drag.tab.0, "tab drag cancelled");
        self.tabs.move_tab(drag.tab, drag.from);
        self.chrome.hover_tab(None);
        self.needs_frame = true;
        true
    }
}

/// The index of a dragged tab over `slot`, when it was at `from`. With more tabs than slots the
/// active one is in the last, wherever it is: back there, it is back at `from`.
fn index_in(layout: &ChromeLayout, slot: usize, from: usize) -> usize {
    if layout.slot_of(from, from) == Some(slot) {
        from
    } else {
        slot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_where_it_was_a_tab_has_its_own_index_again() {
        // Room for a few of the twelve.
        let layout = ChromeLayout::compute((900.0, 600.0), 12, true);
        let last = layout.tabs.len() - 1;
        assert!((2..11).contains(&last), "{last}");
        // One that is not in its own slot, and those that are.
        assert_eq!(index_in(&layout, last, 10), 10);
        assert_eq!(index_in(&layout, last - 1, 10), last - 1);
        assert_eq!(index_in(&layout, last, 1), last);
        assert_eq!(index_in(&layout, 1, 1), 1);
    }
}
