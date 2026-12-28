//! The tooltips of the window's buttons: their name and shortcut, once the pointer rests on one
//! for [`DELAY`]. The `dolf-deadline` thread wakes the UI for it; with the pointer elsewhere, or
//! the tooltip shown, nothing is pending.

use std::time::{Duration, Instant};

use dolf_render::RectF;
use dolf_ui::{ChromeHit, OnEnter, SearchHit, StatusFilter};
use dolf_window::CaptionButton;

use super::Terminal;
use super::tabs::Tab;

/// How long the pointer rests on a button before its tooltip shows.
const DELAY: Duration = Duration::from_millis(500);

/// A button with a tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TipTarget {
    Chrome(ChromeHit),
    /// A button of the search bar.
    Search(SearchHit),
    /// The button of New session that starts the agent.
    Send,
}

/// The button under the pointer and its tooltip.
#[derive(Debug, Default)]
pub(crate) struct Tooltip {
    target: Option<TipTarget>,
    /// Where the pointer was last, in client pixels.
    at: (i32, i32),
    /// When the tooltip shows, while it is pending.
    due: Option<Instant>,
    shown: bool,
}

impl Tooltip {
    /// The pointer moved to `at`, over `target`: another target starts the wait again, and so
    /// does a move while it is pending. `true` if a tooltip that was shown goes.
    pub(crate) fn on_move(
        &mut self,
        target: Option<TipTarget>,
        at: (i32, i32),
        now: Instant,
    ) -> bool {
        if target == self.target {
            // Windows repeats the last move when what is under the pointer changes.
            if at != self.at && self.due.is_some() {
                self.due = Some(now + DELAY);
            }
            self.at = at;
            return false;
        }
        let gone = self.shown;
        *self = Tooltip {
            target,
            at,
            due: target.map(|_| now + DELAY),
            shown: false,
        };
        gone
    }

    /// A press, a key or the wheel: no tooltip until the pointer goes to another button. `true`
    /// if it was shown.
    pub(crate) fn cancel(&mut self) -> bool {
        self.due = None;
        std::mem::take(&mut self.shown)
    }

    /// The pointer left the client area, or the caption buttons (`caption`): the window reports
    /// these apart, in any order, so each leave only counts for its own buttons. `true` if a
    /// tooltip that was shown goes.
    pub(crate) fn leave(&mut self, caption: bool) -> bool {
        let on_caption = matches!(self.target, Some(TipTarget::Chrome(ChromeHit::Caption(_))));
        on_caption == caption && std::mem::take(self).shown
    }

    /// When the UI must wake to show the tooltip.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.due
    }

    /// Shows the tooltip if it is time; `true` then.
    pub(crate) fn on_clock(&mut self, now: Instant) -> bool {
        if self.due.is_none_or(|at| at > now) {
            return false;
        }
        self.due = None;
        self.shown = true;
        true
    }

    fn shown(&self) -> Option<TipTarget> {
        self.target.filter(|_| self.shown)
    }
}

/// A tooltip to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tip {
    /// The button.
    pub(crate) anchor: RectF,
    pub(crate) name: &'static str,
    /// Its shortcut, or why it does nothing yet.
    pub(crate) detail: Option<&'static str>,
}

/// What the tooltip of a button of the chrome depends on.
#[derive(Debug, Clone, Copy)]
struct ChromeNow {
    sidebar_open: bool,
    /// The active tab, and whether `Ctrl+Shift+W` closes the whole of it.
    active: usize,
    single_pane: bool,
}

/// The name and the detail of a button of the chrome; `None` for what has no tooltip: what says
/// its name already, and the maximize button, where Windows shows the snap layouts.
fn chrome_text(hit: ChromeHit, now: ChromeNow) -> Option<(&'static str, Option<&'static str>)> {
    const LATER: Option<&str> = Some("Not available yet");
    Some(match hit {
        ChromeHit::SidebarToggle if now.sidebar_open => ("Hide sidebar", None),
        ChromeHit::SidebarToggle => ("Show sidebar", None),
        ChromeHit::NewTab => ("New session", Some("Ctrl+Shift+T")),
        ChromeHit::TabClose(tab) => {
            let shortcut = tab == now.active && now.single_pane;
            ("Close tab", shortcut.then_some("Ctrl+Shift+W"))
        }
        ChromeHit::Usage => ("Agent usage", None),
        ChromeHit::Activity => ("Activity", LATER),
        ChromeHit::Globe => ("To be defined", LATER),
        ChromeHit::Folder => ("Choose folder", LATER),
        ChromeHit::Status(StatusFilter::Waiting) => ("Waiting", Some("Available in Phase 4")),
        ChromeHit::Caption(CaptionButton::Minimize) => ("Minimize", None),
        ChromeHit::Caption(CaptionButton::Close) => ("Close", Some("Alt+F4")),
        ChromeHit::Caption(CaptionButton::Maximize)
        | ChromeHit::Status(StatusFilter::All | StatusFilter::Working)
        | ChromeHit::Tab(_)
        | ChromeHit::NewSession
        | ChromeHit::Search
        | ChromeHit::SessionRow { .. } => return None,
    })
}

fn search_text(hit: SearchHit) -> Option<(&'static str, Option<&'static str>)> {
    match hit {
        SearchHit::Next => Some(("Next match", Some("Enter"))),
        SearchHit::Previous => Some(("Previous match", Some("Shift+Enter"))),
        SearchHit::Close => Some(("Close", Some("Esc"))),
        SearchHit::Field | SearchHit::Bar => None,
    }
}

impl Terminal {
    /// The pointer moved to `at`, over `target`; only a focused window shows tooltips.
    pub(super) fn tooltip_move(&mut self, target: Option<TipTarget>, at: (i32, i32)) {
        let target = target.filter(|t| self.focused && self.tip_of(*t).is_some());
        self.needs_frame |= self.tooltip.on_move(target, at, Instant::now());
    }

    /// The window reports the caption button under the pointer (without its moves).
    pub(super) fn tooltip_caption(&mut self, button: Option<CaptionButton>) {
        match button {
            Some(button) => {
                let target = TipTarget::Chrome(ChromeHit::Caption(button));
                self.tooltip_move(Some(target), (0, 0));
            }
            None => self.tooltip_leave(true),
        }
    }

    /// The pointer left the client area, or the caption buttons.
    pub(super) fn tooltip_leave(&mut self, caption: bool) {
        self.needs_frame |= self.tooltip.leave(caption);
    }

    /// The tooltip on the screen, if there is one.
    pub(super) fn tip(&self) -> Option<Tip> {
        self.tooltip.shown().and_then(|target| self.tip_of(target))
    }

    /// The tooltip of `target`, if it has one and is on the screen.
    fn tip_of(&self, target: TipTarget) -> Option<Tip> {
        let (anchor, (name, detail)) = match target {
            TipTarget::Chrome(hit) => {
                let now = ChromeNow {
                    sidebar_open: self.chrome.sidebar_open,
                    active: self.tabs.active_index(),
                    single_pane: self.tabs.active().is_none_or(|t| t.panes().len() <= 1),
                };
                let anchor = self.chrome.layout().button_rect(hit, now.active);
                (anchor?, chrome_text(hit, now)?)
            }
            TipTarget::Search(hit) => (self.search_layout()?.rect_of(hit), search_text(hit)?),
            TipTarget::Send => {
                let view = self.tabs.active().and_then(Tab::new_session)?;
                let (layout, model) = view.drawn.as_ref()?;
                let enter = model.on_enter() == OnEnter::StartAgent;
                (layout.send, ("Start agent", enter.then_some("Enter")))
            }
        };
        Some(Tip {
            anchor,
            name,
            detail,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLUS: Option<TipTarget> = Some(TipTarget::Chrome(ChromeHit::NewTab));
    const USAGE: Option<TipTarget> = Some(TipTarget::Chrome(ChromeHit::Usage));

    #[test]
    fn it_shows_once_after_the_pointer_rests() {
        let mut t = Tooltip::default();
        let start = Instant::now();
        assert_eq!(t.due(), None, "nothing is pending at rest");
        assert!(!t.on_move(PLUS, (1, 1), start));
        assert_eq!(t.due(), Some(start + DELAY));
        // A move starts the wait again; the same place does not.
        let later = start + Duration::from_millis(300);
        t.on_move(PLUS, (2, 1), later);
        t.on_move(PLUS, (2, 1), later + Duration::from_millis(100));
        assert_eq!(t.due(), Some(later + DELAY));
        assert!(!t.on_clock(start + DELAY) && t.shown().is_none());
        assert!(t.on_clock(later + DELAY));
        assert_eq!((t.shown(), t.due()), (PLUS, None), "nothing pending");
        // Shown, it stays while the pointer moves on the button, and goes once.
        assert!(!t.on_move(PLUS, (3, 3), later + DELAY));
        assert_eq!((t.shown(), t.due()), (PLUS, None));
        assert!(t.on_move(None, (9, 9), later + DELAY));
        assert_eq!((t.shown(), t.due()), (None, None));
    }

    #[test]
    fn a_press_hides_it_until_the_pointer_changes_of_button() {
        let mut t = Tooltip::default();
        let now = Instant::now();
        t.on_move(PLUS, (1, 1), now);
        assert!(!t.cancel(), "it was only pending");
        assert_eq!(t.due(), None);
        t.on_move(PLUS, (2, 2), now);
        assert_eq!(t.due(), None);
        t.on_move(USAGE, (50, 2), now);
        assert!(t.on_clock(now + DELAY));
        assert!(t.cancel() && t.shown().is_none());
    }

    #[test]
    fn leaving_the_client_area_keeps_a_caption_button() {
        let minimize = Some(TipTarget::Chrome(ChromeHit::Caption(
            CaptionButton::Minimize,
        )));
        let now = Instant::now();
        // The window reports its caption buttons apart, in either order with the leave.
        let mut t = Tooltip::default();
        t.on_move(minimize, (0, 0), now);
        t.leave(false);
        assert_eq!(t.due(), Some(now + DELAY));
        t.leave(true);
        assert_eq!(t.due(), None);
        t.on_move(PLUS, (1, 1), now);
        t.leave(true);
        assert_eq!(t.due(), Some(now + DELAY));
        t.on_clock(now + DELAY);
        assert!(t.leave(false) && t.shown().is_none());
    }

    #[test]
    fn the_buttons_say_their_name_and_shortcut() {
        let now = ChromeNow {
            sidebar_open: true,
            active: 1,
            single_pane: true,
        };
        let text = |hit| chrome_text(hit, now);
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
            chrome_text(ChromeHit::TabClose(1), split),
            Some(("Close tab", None))
        );
        assert_eq!(text(ChromeHit::SidebarToggle), Some(("Hide sidebar", None)));
        assert_eq!(text(ChromeHit::Tab(0)), None);
        assert_eq!(text(ChromeHit::Caption(CaptionButton::Maximize)), None);
        assert_eq!(
            search_text(SearchHit::Previous),
            Some(("Previous match", Some("Shift+Enter")))
        );
    }
}
