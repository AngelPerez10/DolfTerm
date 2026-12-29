//! What the buttons of a header are called, for their tooltips and for assistive technology.

use super::{HeaderButton, HeaderMode, PaneHeader};
use crate::panes::MAX_PANES;

/// Why a pane can not be split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoSplit {
    /// A half would be too small.
    NoRoom,
    /// The tab has all the panes it may.
    PaneLimit,
}

impl PaneHeader {
    /// Whether `button` does something now.
    #[must_use]
    pub fn enabled(&self, button: HeaderButton) -> bool {
        self.no_split(button).is_none()
    }

    fn no_split(&self, button: HeaderButton) -> Option<NoSplit> {
        match button {
            HeaderButton::SplitRight => self.right,
            HeaderButton::SplitDown => self.down,
            HeaderButton::Maximize | HeaderButton::Close => None,
        }
    }

    /// The name of `button`, and why it does nothing or its shortcut, which is only of the pane
    /// with the focus.
    #[must_use]
    pub fn button_name(&self, button: HeaderButton) -> (&'static str, Option<&'static str>) {
        let (name, shortcut) = match button {
            HeaderButton::SplitRight => ("Split right", "Alt+Shift++"),
            HeaderButton::SplitDown => ("Split down", "Alt+Shift+-"),
            HeaderButton::Maximize if self.mode == HeaderMode::Maximized => {
                ("Restore", "Alt+Shift+Enter")
            }
            HeaderButton::Maximize => ("Maximize", "Alt+Shift+Enter"),
            HeaderButton::Close => ("Close pane", "Ctrl+Shift+W"),
        };
        let detail = match self.no_split(button) {
            Some(NoSplit::NoRoom) => Some("No room"),
            Some(NoSplit::PaneLimit) => {
                const { assert!(MAX_PANES == 8) }
                Some("8 panes at most")
            }
            None => self.focused.then_some(shortcut),
        };
        (name, detail)
    }
}
