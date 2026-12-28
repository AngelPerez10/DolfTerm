//! What the buttons of the chrome are called, for their tooltips and for assistive technology.

use dolf_window::CaptionButton;

use super::filter::label;
use super::{ChromeHit, StatusFilter};

/// What the name of a button depends on.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChromeNow {
    pub sidebar_open: bool,
    pub maximized: bool,
    /// The active tab, and whether `Ctrl+Shift+W` closes the whole of it.
    pub active: usize,
    pub single_pane: bool,
}

/// The name of a button of the chrome and its shortcut, or why it does nothing yet; `None` for
/// what is not one of them.
#[must_use]
pub fn chrome_name(hit: ChromeHit, now: ChromeNow) -> Option<(&'static str, Option<&'static str>)> {
    const LATER: Option<&str> = Some("Not available yet");
    Some(match hit {
        ChromeHit::SidebarToggle if now.sidebar_open => ("Hide sidebar", None),
        ChromeHit::SidebarToggle => ("Show sidebar", None),
        ChromeHit::NewTab | ChromeHit::NewSession => ("New session", Some("Ctrl+Shift+T")),
        ChromeHit::TabClose(tab) => {
            let shortcut = tab == now.active && now.single_pane;
            ("Close tab", shortcut.then_some("Ctrl+Shift+W"))
        }
        ChromeHit::Usage => ("Agent usage", None),
        ChromeHit::Activity => ("Activity", LATER),
        ChromeHit::Globe => ("To be defined", LATER),
        ChromeHit::Folder => ("Choose folder", LATER),
        ChromeHit::Status(status) => {
            let later = status == StatusFilter::Waiting;
            (label(status), later.then_some("Available in Phase 4"))
        }
        ChromeHit::Caption(CaptionButton::Minimize) => ("Minimize", None),
        ChromeHit::Caption(CaptionButton::Maximize) if now.maximized => ("Restore", None),
        ChromeHit::Caption(CaptionButton::Maximize) => ("Maximize", None),
        ChromeHit::Caption(CaptionButton::Close) => ("Close", Some("Alt+F4")),
        ChromeHit::Tab(_) | ChromeHit::Search | ChromeHit::SessionRow { .. } => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_say_their_name_and_shortcut() {
        let now = ChromeNow {
            sidebar_open: true,
            maximized: false,
            active: 1,
            single_pane: true,
        };
        let text = |hit| chrome_name(hit, now);
        assert_eq!(
            text(ChromeHit::NewTab),
            Some(("New session", Some("Ctrl+Shift+T")))
        );
        // The shortcut closes the active tab, and only its focused pane if it has several.
        assert_eq!(
            text(ChromeHit::TabClose(1)),
            Some(("Close tab", Some("Ctrl+Shift+W")))
        );
        assert_eq!(text(ChromeHit::TabClose(0)), Some(("Close tab", None)));
        let split = ChromeNow {
            single_pane: false,
            ..now
        };
        assert_eq!(
            chrome_name(ChromeHit::TabClose(1), split),
            Some(("Close tab", None))
        );
        assert_eq!(text(ChromeHit::SidebarToggle), Some(("Hide sidebar", None)));
        assert_eq!(text(ChromeHit::Tab(0)), None);
        let maximize = ChromeHit::Caption(CaptionButton::Maximize);
        assert_eq!(text(maximize), Some(("Maximize", None)));
        let big = ChromeNow {
            maximized: true,
            ..now
        };
        assert_eq!(chrome_name(maximize, big), Some(("Restore", None)));
    }
}
