//! The tooltips of the window's buttons: their name and shortcut, once the pointer rests on one
//! for [`DELAY`]; and the limits of an agent, sooner. The `dolf-deadline` thread wakes the UI for it; with the pointer elsewhere, or
//! the tooltip shown, nothing is pending.

use std::time::{Duration, Instant};

use dolf_render::{LogoId, RectF};
use dolf_ui::chrome::sidebar::quota::meter_at;
use dolf_ui::{
    ChromeHit, ChromeNow, HeaderButton, OnEnter, PaneId, START, SearchHit, chrome_name,
    header_button, search_name,
};
use dolf_window::CaptionButton;

use super::Terminal;
use super::tabs::Tab;

/// How long the pointer rests on a button before its tooltip shows.
const DELAY: Duration = Duration::from_millis(500);
/// The limits of an agent are what the user goes to its logo for: only a pointer that crosses it
/// on its way does not open them.
const METER_DELAY: Duration = Duration::from_millis(80);

/// A button with a tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TipTarget {
    Chrome(ChromeHit),
    Meter(LogoId),
    /// A button of the search bar.
    Search(SearchHit),
    /// The button of New session that starts the agent.
    Send,
    /// A button of the header of that pane.
    Header(PaneId, HeaderButton),
}

impl TipTarget {
    fn is_meter(self) -> bool {
        matches!(self, TipTarget::Meter(_))
    }

    fn delay(self) -> Duration {
        if self.is_meter() { METER_DELAY } else { DELAY }
    }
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
    /// does a move while the name of a button is pending. From the limits of an agent to those
    /// of the next one there is no wait. `true` if what is shown changes.
    pub(crate) fn on_move(
        &mut self,
        target: Option<TipTarget>,
        at: (i32, i32),
        now: Instant,
    ) -> bool {
        if target == self.target {
            // Windows repeats the last move when what is under the pointer changes.
            if at != self.at && self.due.is_some() && !target.is_some_and(TipTarget::is_meter) {
                self.due = Some(now + DELAY);
            }
            self.at = at;
            return false;
        }
        let was_shown = self.shown;
        let next = self.meter().is_some() && target.is_some_and(TipTarget::is_meter);
        *self = Tooltip {
            target,
            at,
            due: target.filter(|_| !next).map(|t| now + t.delay()),
            shown: next,
        };
        was_shown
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

    pub(super) fn meter(&self) -> Option<LogoId> {
        match self.shown() {
            Some(TipTarget::Meter(logo)) => Some(logo),
            _ => None,
        }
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
    /// Its shortcut.
    pub(crate) detail: Option<&'static str>,
}

/// Whether `hit` has a tooltip: what says its name already has none, nor the maximize button,
/// where Windows shows the snap layouts.
fn has_tooltip(hit: ChromeHit) -> bool {
    !matches!(
        hit,
        ChromeHit::Caption(CaptionButton::Maximize) | ChromeHit::Status(_) | ChromeHit::NewSession
    )
}

impl Terminal {
    /// The pointer moved to `at`, over `target`; only a focused window shows tooltips.
    pub(super) fn tooltip_move(&mut self, target: Option<TipTarget>, at: (i32, i32)) {
        let target = target.filter(|t| self.focused && (t.is_meter() || self.tip_of(*t).is_some()));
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

    /// Whether `Ctrl+Shift+W` closes the whole active tab.
    pub(super) fn single_pane(&self) -> bool {
        self.tabs.active().is_none_or(|t| t.panes().len() <= 1)
    }

    pub(super) fn meter_target(&self, x: i32, y: i32) -> Option<TipTarget> {
        if !self.chrome.is_free() || !self.chrome.sidebar_open {
            return None;
        }
        meter_at(
            self.chrome.layout(),
            &self.chrome.meter_logos,
            self.chrome.to_dip(x, y),
        )
        .map(TipTarget::Meter)
    }

    /// The tooltip of `target`, if it has one and is on the screen.
    fn tip_of(&self, target: TipTarget) -> Option<Tip> {
        let (anchor, (name, detail)) = match target {
            TipTarget::Meter(_) => return None,
            TipTarget::Chrome(hit) => {
                let now = ChromeNow {
                    sidebar_open: self.chrome.sidebar_open,
                    maximized: self.chrome.maximized,
                    active: self.tabs.active_index(),
                    single_pane: self.single_pane(),
                };
                let anchor = self.chrome.layout().button_rect(hit, now.active);
                (anchor?, chrome_name(hit, now).filter(|_| has_tooltip(hit))?)
            }
            TipTarget::Search(hit) => {
                let (name, shortcut) = search_name(hit)?;
                (self.search_layout()?.rect_of(hit), (name, Some(shortcut)))
            }
            TipTarget::Send => {
                let view = self.tabs.active().and_then(Tab::new_session)?;
                let (layout, model) = view.drawn.as_ref()?;
                let enter = model.on_enter() == OnEnter::StartAgent;
                (layout.send, (START, enter.then_some("Enter")))
            }
            TipTarget::Header(pane, button) => {
                let header = self.header_of(pane)?;
                let anchor = header_button(header.rect, header.mode, button)?;
                (anchor, header.button_name(button))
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
    use dolf_ui::StatusFilter;

    use super::*;

    const PLUS: Option<TipTarget> = Some(TipTarget::Chrome(ChromeHit::NewTab));
    const USAGE: Option<TipTarget> = Some(TipTarget::Chrome(ChromeHit::Usage));

    #[test]
    fn usage_popover_changes_agent_and_closes_without_an_idle_deadline() {
        let mut t = Tooltip::default();
        let now = Instant::now();
        t.on_move(Some(TipTarget::Meter(LogoId::Claude)), (30, 250), now);
        assert_eq!(t.meter(), None);
        // It is quick, and moving on the logo does not put it off.
        t.on_move(
            Some(TipTarget::Meter(LogoId::Claude)),
            (31, 252),
            now + METER_DELAY / 2,
        );
        assert_eq!(t.due(), Some(now + METER_DELAY));
        assert!(!t.on_clock(now + METER_DELAY / 2));
        assert!(t.on_clock(now + METER_DELAY));
        assert_eq!(t.meter(), Some(LogoId::Claude));
        assert_eq!(t.due(), None);
        assert!(t.on_move(
            Some(TipTarget::Meter(LogoId::OpenAi)),
            (63, 250),
            now + DELAY
        ));
        assert_eq!(
            t.meter(),
            Some(LogoId::OpenAi),
            "no wait between two agents"
        );
        assert_eq!(t.due(), None);
        // A button after it waits as always.
        let later = now + DELAY;
        assert!(t.on_move(PLUS, (90, 20), later) && t.shown().is_none());
        assert_eq!(t.due(), Some(later + DELAY));
        t.on_move(Some(TipTarget::Meter(LogoId::OpenAi)), (63, 250), later);
        assert!(t.on_clock(later + METER_DELAY));
        assert!(t.leave(false));
        assert_eq!(t.meter(), None);
        assert_eq!(t.due(), None);
    }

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

    /// Maximize shows the snap layouts of Windows, and the segments say their name already.
    #[test]
    fn some_buttons_have_a_name_and_no_tooltip() {
        for hit in [
            ChromeHit::Caption(CaptionButton::Maximize),
            ChromeHit::Status(StatusFilter::All),
            ChromeHit::Status(StatusFilter::Waiting),
        ] {
            assert!(chrome_name(hit, ChromeNow::default()).is_some());
            assert!(!has_tooltip(hit));
        }
        assert!(has_tooltip(ChromeHit::Folder));
        assert!(has_tooltip(ChromeHit::NewTab));
    }
}
