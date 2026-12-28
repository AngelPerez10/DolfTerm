//! From a press to an action: where it started, where it ended and what that does.

use dolf_ui::{ChromeHit, PaneId, StatusFilter};
use dolf_window::MouseButton;

/// What the chrome makes of a pointer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Routed {
    /// The event goes to the active tab's terminal.
    pub(crate) terminal: bool,
    /// What the chrome shows changed: a frame is due.
    pub(crate) redraw: bool,
    /// A click on the chrome to carry out.
    pub(crate) action: Option<Action>,
}

impl Routed {
    pub(super) fn terminal() -> Routed {
        Routed {
            terminal: true,
            ..Routed::default()
        }
    }

    pub(super) fn redraw(redraw: bool) -> Routed {
        Routed {
            redraw,
            ..Routed::default()
        }
    }
}

/// A click on the chrome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Activate the tab at this index (a tab or a sidebar row) and, if given, focus that pane
    /// of it.
    Activate {
        tab: usize,
        pane: Option<PaneId>,
    },
    /// Close the tab at this index (its close glyph, or a middle click on it).
    Close(usize),
    /// `+` or New session: the New session view (E9).
    NewTab,
    /// The title bar's chart icon: the Agent usage tab (spec §6.3).
    Usage,
    ToggleSidebar,
    /// A segment of the sidebar's status control.
    Filter(StatusFilter),
}

/// The buttons the terminal owns: pressed inside the pane and not yet released.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Held {
    left: bool,
    middle: bool,
    right: bool,
}

impl Held {
    pub(super) fn slot(&mut self, button: MouseButton) -> &mut bool {
        match button {
            MouseButton::Left => &mut self.left,
            MouseButton::Middle => &mut self.middle,
            MouseButton::Right => &mut self.right,
        }
    }

    pub(super) fn any(self) -> bool {
        self.left || self.middle || self.right
    }
}

/// `hit` as a hover: the disabled targets and the caption buttons (the window reports those)
/// count as nothing.
pub(super) fn as_hover(hit: Option<ChromeHit>) -> Option<ChromeHit> {
    match hit {
        Some(
            ChromeHit::Activity
            | ChromeHit::Globe
            | ChromeHit::Folder
            | ChromeHit::Search
            | ChromeHit::Status(StatusFilter::Waiting)
            | ChromeHit::Caption(_),
        )
        | None => None,
        Some(hit) => Some(hit),
    }
}

/// What releasing `button` over `hit`, pressed there, does.
pub(in crate::app) fn action(hit: ChromeHit, button: MouseButton) -> Option<Action> {
    match (button, hit) {
        (MouseButton::Left, ChromeHit::Tab(i)) => Some(Action::Activate { tab: i, pane: None }),
        (MouseButton::Left, ChromeHit::SessionRow { tab, pane }) => Some(Action::Activate {
            tab,
            pane: Some(pane),
        }),
        (MouseButton::Left, ChromeHit::TabClose(i)) | (MouseButton::Middle, ChromeHit::Tab(i)) => {
            Some(Action::Close(i))
        }
        (MouseButton::Left, ChromeHit::NewTab | ChromeHit::NewSession) => Some(Action::NewTab),
        (MouseButton::Left, ChromeHit::SidebarToggle) => Some(Action::ToggleSidebar),
        (MouseButton::Left, ChromeHit::Usage) => Some(Action::Usage),
        (MouseButton::Left, ChromeHit::Status(status)) if status != StatusFilter::Waiting => {
            Some(Action::Filter(status))
        }
        _ => None,
    }
}

/// The element a press of `button` on `hit` holds: the middle button acts on a whole tab.
pub(super) fn press_target(hit: ChromeHit, button: MouseButton) -> Option<ChromeHit> {
    let target = match (button, hit) {
        (MouseButton::Middle, ChromeHit::TabClose(i)) => ChromeHit::Tab(i),
        _ => hit,
    };
    action(target, button).map(|_| target)
}
