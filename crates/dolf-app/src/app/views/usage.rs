//! The state of the Agent usage tab.

use dolf_render::RectF;
use dolf_ui::views::usage::{
    Range, UsageData, UsageHit, UsageLayout, UsageSource, UsageSummary, UsageViewState,
    clamp_scroll, view_summary,
};
use dolf_window::{Control, MouseButton, WheelLines, Window, WindowEvent, wheel_scroll_lines};
use tracing::{debug, info};

use super::keys::view_escape_of;
use crate::app::tabs::{Tab, TabContent, TabId, Tabs};
use crate::app::{Terminal, merge};
use crate::host::chrome_click_accepted;

/// The label of the Agent usage tab.
pub(crate) const USAGE_TITLE: &str = "Agent usage";

/// DIPs one wheel line scrolls Agent usage.
const USAGE_LINE_DIP: f32 = 20.0;

/// `WHEEL_DELTA`: one notch of the wheel.
const WHEEL_NOTCH: f32 = 120.0;

/// The state of the Agent usage tab: its data, what the view shows besides it, and the summary
/// drawn, kept until the data, the range or the agent filter change.
#[derive(Debug)]
pub(crate) struct UsageState {
    pub(crate) data: UsageData,
    pub(crate) view: UsageViewState,
    /// `view_summary(&data, &view)`, computed again only when one of the two changes.
    pub(crate) summary: UsageSummary,
    /// How many times the summary was computed (a count, for the log and the tests).
    pub(crate) summaries: u64,
}

/// A click on Agent usage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UsageAction {
    Range(Range),
    /// Filter by this agent (index into `UsageData::agents`), or clear the filter if it is the
    /// one already chosen.
    Agent(usize),
    /// "esc": close the tab.
    Close,
}

pub(crate) fn usage_action(hit: UsageHit) -> Option<UsageAction> {
    match hit {
        UsageHit::Range(range) => Some(UsageAction::Range(range)),
        UsageHit::Agent(i) => Some(UsageAction::Agent(i)),
        UsageHit::Esc => Some(UsageAction::Close),
        // A model row only shows its tooltip.
        UsageHit::Model(_) => None,
    }
}

impl UsageState {
    /// The unfiltered week. A plan window can outlive every recorded turn.
    pub(crate) fn new(data: UsageData, source: UsageSource) -> UsageState {
        let view = UsageViewState {
            range: Range::Days7,
            agent: None,
            hover: None,
            pressed: None,
            scroll: 0.0,
            empty: data.records.is_empty() && data.limits.is_empty(),
            source,
        };
        UsageState {
            summary: view_summary(&data, &view),
            data,
            view,
            summaries: 1,
        }
    }

    /// Shows `data` instead, with the same range, filter and scroll. A reading that failed
    /// (`UsageSource::Failed`) leaves the data there was.
    pub(crate) fn set_data(&mut self, data: UsageData, source: UsageSource) {
        if source == UsageSource::Failed && !self.view.empty {
            return;
        }
        self.view.source = source;
        self.view.empty = data.records.is_empty() && data.limits.is_empty();
        self.data = data;
        // They are indexes into the old data.
        self.forget_pointer();
        self.summarise();
    }

    /// Computes the summary again (after a change of data, range or filter).
    fn summarise(&mut self) {
        self.summary = view_summary(&self.data, &self.view);
        self.summaries += 1;
        debug!(count = self.summaries, "usage summary computed");
    }

    /// The layout in `pane` (DIPs), with the scroll first clamped to the content (a resize or a
    /// filter may have shortened it).
    pub(crate) fn layout(&mut self, pane: RectF) -> UsageLayout {
        let lay = UsageLayout::compute(pane, &self.summary, &self.view);
        let scroll = clamp_scroll(self.view.scroll, lay.content_h, pane.h);
        if scroll.to_bits() == self.view.scroll.to_bits() {
            return lay;
        }
        self.view.scroll = scroll;
        UsageLayout::compute(pane, &self.summary, &self.view)
    }

    /// The pointer moved over `hit`; `true` if the hover changed (a model's tooltip shows).
    pub(crate) fn on_move(&mut self, hit: Option<UsageHit>) -> bool {
        std::mem::replace(&mut self.view.hover, hit) != hit
    }

    /// The left button went down on `hit`; `true` if what is shown changed.
    pub(crate) fn on_down(&mut self, hit: Option<UsageHit>) -> bool {
        let pressed = hit.filter(|h| usage_action(*h).is_some());
        std::mem::replace(&mut self.view.pressed, pressed) != pressed
    }

    /// The left button went up on `hit`: whether what is shown changed, and the click's action
    /// when it is released over the element it was pressed on.
    pub(crate) fn on_up(&mut self, hit: Option<UsageHit>) -> (bool, Option<UsageAction>) {
        let Some(pressed) = self.view.pressed.take() else {
            return (false, None);
        };
        let action = (hit == Some(pressed))
            .then(|| usage_action(pressed))
            .flatten();
        (true, action)
    }

    /// Carries out a range or agent click; `true` if the view changed. `Close` is the owner's.
    pub(crate) fn apply(&mut self, action: UsageAction) -> bool {
        match action {
            UsageAction::Range(range) if range != self.view.range => self.view.range = range,
            UsageAction::Agent(i) if i < self.data.agents.len() => {
                self.view.agent = if self.view.agent == Some(i) {
                    None
                } else {
                    Some(i)
                };
            }
            UsageAction::Range(_) | UsageAction::Agent(_) | UsageAction::Close => return false,
        }
        self.summarise();
        true
    }

    /// The wheel turned by `delta` over the view in `pane`: `lines` lines of 20 DIP per notch
    /// (a page for `WheelLines::Page`), in proportion to the delta, so the partial notches of a
    /// high-resolution wheel add up. `true` if the scroll changed.
    pub(crate) fn on_wheel(&mut self, delta: i16, lines: WheelLines, pane: RectF) -> bool {
        let per_notch = match lines {
            WheelLines::Lines(n) => {
                #[allow(clippy::cast_precision_loss)]
                let n = n.min(1000) as f32;
                n * USAGE_LINE_DIP
            }
            WheelLines::Page => pane.h.max(0.0),
        };
        let before = self.view.scroll;
        // Up (a positive delta) scrolls towards the top.
        self.view.scroll -= f32::from(delta) / WHEEL_NOTCH * per_notch;
        let _ = self.layout(pane);
        self.view.scroll.to_bits() != before.to_bits()
    }

    /// Forgets the hover and the press; `true` if either was shown.
    pub(crate) fn forget_pointer(&mut self) -> bool {
        let shown = self.view.hover.is_some() || self.view.pressed.is_some();
        self.view.hover = None;
        self.view.pressed = None;
        shown
    }
}

/// Agent usage's sample data: only in a debug build launched with `--dev-usage-fixture` (S24);
/// a release build does not even compile it.
#[cfg(debug_assertions)]
pub(super) fn sample_usage() -> UsageState {
    UsageState::new(
        dolf_ui::views::usage::fixture(),
        UsageSource::Read("14:05".to_owned()),
    )
}

/// The Agent usage tab: the open one if there is one (there is never more than one), else a new
/// one at the end with `state()` (not activated). `None` when the tab limit is reached.
pub(crate) fn usage_tab(tabs: &mut Tabs, state: impl FnOnce() -> UsageState) -> Option<TabId> {
    if let Some(tab) = tabs.iter().find(|tab| tab.usage().is_some()) {
        return Some(tab.id);
    }
    tabs.new_view(TabContent::Usage(Box::new(state())))
}

impl Terminal {
    /// A pointer event in Agent usage's pane at `p` (DIPs): hover (a model's tooltip), press,
    /// click (range, agent filter, esc) and the wheel. Clicks need the focus (S20); the hover
    /// and the wheel do not. A hover redraws only when it changes.
    pub(super) fn usage_pointer(
        &mut self,
        window: &Window,
        event: &WindowEvent,
        p: (f32, f32),
    ) -> Control {
        let pane = self.chrome.layout().pane;
        let focused = chrome_click_accepted(self.focused);
        let Some(usage) = self.tabs.active_mut().and_then(Tab::usage_mut) else {
            return Control::Idle;
        };
        let hit = usage.layout(pane).hit(p);
        let (redraw, action) = match *event {
            WindowEvent::MouseMove { .. } => (usage.on_move(hit), None),
            WindowEvent::MouseDown {
                button: MouseButton::Left,
                ..
            } => (usage.on_down(hit), None),
            WindowEvent::MouseUp {
                button: MouseButton::Left,
                ..
            } => usage.on_up(hit),
            // The wheel is exempt from the S20 focus gate, like the hover: it only moves the
            // scroll offset and runs nothing, and Windows 11 scrolls inactive windows.
            WindowEvent::Wheel { delta, mods, .. } if !mods.ctrl => {
                // Read on every wheel event, so a change of the Windows setting applies at once.
                let scrolled = usage.on_wheel(delta, wheel_scroll_lines(), pane);
                // What is under the pointer moved with the content.
                let hover = usage.layout(pane).hit(p);
                (usage.on_move(hover) || scrolled, None)
            }
            _ => (false, None),
        };
        let control = if redraw { self.redraw() } else { Control::Idle };
        let Some(action) = action else {
            return control;
        };
        if !focused {
            debug!("view click ignored: window not focused");
            return control;
        }
        merge(control, self.run_usage_action(window, action))
    }

    /// Carries out a click on Agent usage (already through the focus gate).
    pub(in crate::app) fn run_usage_action(
        &mut self,
        window: &Window,
        action: UsageAction,
    ) -> Control {
        debug!(?action, "usage click");
        if action == UsageAction::Close {
            let escape = view_escape_of(None, self.tabs.len());
            return self.apply_escape(window, escape);
        }
        let usage = self.tabs.active_mut().and_then(Tab::usage_mut);
        if usage.is_some_and(|usage| usage.apply(action)) {
            return self.redraw();
        }
        Control::Idle
    }

    /// The title bar's Agent usage icon: activates the Agent usage tab, opening it first if
    /// there is none (S20 was checked by the chrome).
    pub(in crate::app) fn open_usage(&mut self, window: &Window) -> Control {
        let existed = self.tabs.iter().any(|tab| tab.usage().is_some());
        #[cfg(debug_assertions)]
        let fixture = self.usage_fixture;
        let source = self.usage.source();
        // The state is built only for a new tab, never when the icon activates the open one.
        let state = || {
            #[cfg(debug_assertions)]
            if fixture {
                return sample_usage();
            }
            UsageState::new(UsageData::default(), source)
        };
        let Some(id) = usage_tab(&mut self.tabs, state) else {
            debug!(
                max = crate::app::tabs::MAX_TABS,
                "agent usage ignored: the tab limit is reached"
            );
            return Control::Idle;
        };
        if !existed {
            info!(
                tab = id.0,
                tabs = self.tabs.len(),
                "agent usage view opened"
            );
        }
        match self.tabs.index_of(id) {
            // The icon of the view already shown reads the logs again.
            Some(index) if index == self.tabs.active_index() => {
                self.refresh_usage();
                Control::Idle
            }
            Some(index) => self.show_tab(window, index),
            None => Control::Idle,
        }
    }
}
