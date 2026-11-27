//! The window chrome of the app: the title bar with the tabs and the sidebar that
//! `dolf_ui::chrome` lays out and draws around the terminal pane, and the routing of the pointer
//! between the chrome and the active tab's terminal.
//!
//! Routing ([`Chrome::on_down`] and the other `on_*` methods, pure and tested here):
//! - a press inside the pane goes to the terminal, which owns every event of that button until
//!   it is released, even outside the pane (a selection dragged into the title bar);
//! - outside the pane, and with no terminal drag, the chrome gets the pointer: the element under
//!   it is the hover, and a click acts when the button is released over the element it was
//!   pressed on;
//! - the wheel scrolls the terminal only over the pane.
//!
//! Which pane of a split tab gets the terminal's events, and the separator drags, are decided
//! in `input` (E12). The sidebar has one row per pane: hovering a row and clicking it act on
//! that pane (`ChromeHit::SessionRow` carries the tab and the pane).
//!
//! The hover redraws only when it changes, and the disabled targets (activity, globe, folder)
//! never count as a hover, so passing over them draws nothing. The Agent usage icon opens or
//! activates the one Agent usage tab.
//!
//! Titles and folder names are drawn, never logged (S17).

use std::time::Instant;

use dolf_render::LogoId;
use dolf_ui::{
    AGENTS, ChromeHit, ChromeLayout, ChromeState, PaneId, RowStatus, SessionRow, SidebarView,
    TabKind, TabView, display_title,
};
use dolf_window::{CaptionButton, ChromeRegions, Control, MouseButton, RectPx, Window};
use tracing::debug;

use super::agents::Activity;
use super::tabs::{TabContent, Tabs};
use super::views;
use super::{Terminal, merge};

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
    fn terminal() -> Routed {
        Routed {
            terminal: true,
            ..Routed::default()
        }
    }

    fn redraw(redraw: bool) -> Routed {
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
}

/// The buttons the terminal owns: pressed inside the pane and not yet released.
#[derive(Debug, Clone, Copy, Default)]
struct Held {
    left: bool,
    middle: bool,
    right: bool,
}

impl Held {
    fn slot(&mut self, button: MouseButton) -> &mut bool {
        match button {
            MouseButton::Left => &mut self.left,
            MouseButton::Middle => &mut self.middle,
            MouseButton::Right => &mut self.right,
        }
    }

    fn any(self) -> bool {
        self.left || self.middle || self.right
    }
}

/// The chrome's own state: its layout for the last client size, what is open, hovered and
/// pressed, and the agents found on `PATH`.
#[derive(Debug)]
pub(crate) struct Chrome {
    layout: ChromeLayout,
    /// Pixels per DIP of the last layout.
    scale: f32,
    /// The pane of the last layout, in client pixels (the window's text area).
    pane_px: RectPx,
    pub(crate) sidebar_open: bool,
    pub(crate) maximized: bool,
    /// The element under the pointer, never a disabled one.
    hover: Option<ChromeHit>,
    /// The client element pressed, with its button, until that button is released.
    pressed: Option<(ChromeHit, MouseButton)>,
    /// The caption button the window reports pressed.
    caption_pressed: Option<CaptionButton>,
    /// Buttons the terminal owns.
    terminal: Held,
    /// The agents found on `PATH` (the sidebar footer).
    pub(crate) agents: Vec<LogoId>,
}

/// `hit` as a hover: the disabled targets and the caption buttons (the window reports those)
/// count as nothing.
fn as_hover(hit: Option<ChromeHit>) -> Option<ChromeHit> {
    match hit {
        Some(
            ChromeHit::Activity | ChromeHit::Globe | ChromeHit::Folder | ChromeHit::Caption(_),
        )
        | None => None,
        Some(hit) => Some(hit),
    }
}

/// What releasing `button` over `hit`, pressed there, does.
fn action(hit: ChromeHit, button: MouseButton) -> Option<Action> {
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
        _ => None,
    }
}

/// The element a press of `button` on `hit` holds: the middle button acts on a whole tab.
fn press_target(hit: ChromeHit, button: MouseButton) -> Option<ChromeHit> {
    let target = match (button, hit) {
        (MouseButton::Middle, ChromeHit::TabClose(i)) => ChromeHit::Tab(i),
        _ => hit,
    };
    action(target, button).map(|_| target)
}

impl Chrome {
    pub(crate) fn new() -> Chrome {
        Chrome {
            layout: ChromeLayout::compute((0.0, 0.0), 0, true),
            scale: 1.0,
            pane_px: RectPx::default(),
            sidebar_open: true,
            maximized: false,
            hover: None,
            pressed: None,
            caption_pressed: None,
            terminal: Held::default(),
            agents: Vec::new(),
        }
    }

    /// Lays the chrome out for a client area of `client_px` at `dpi` with `tabs` tabs; returns
    /// the regions the window hit-tests with.
    pub(crate) fn relayout(
        &mut self,
        client_px: (u32, u32),
        dpi: u32,
        tabs: usize,
    ) -> ChromeRegions {
        #[allow(clippy::cast_precision_loss)]
        let scale = dpi.max(1) as f32 / 96.0;
        #[allow(clippy::cast_precision_loss)]
        let client_dip = (client_px.0 as f32 / scale, client_px.1 as f32 / scale);
        self.scale = scale;
        self.layout = ChromeLayout::compute(client_dip, tabs, self.sidebar_open);
        let regions = self.layout.regions(scale);
        // Clamped to the client area: the DIP round trip may add a pixel.
        let pane = regions.text_area.unwrap_or_default();
        let right = i32::try_from(client_px.0).unwrap_or(i32::MAX);
        let bottom = i32::try_from(client_px.1).unwrap_or(i32::MAX);
        self.pane_px = RectPx {
            w: pane.w.min(right - pane.x).max(0),
            h: pane.h.min(bottom - pane.y).max(0),
            ..pane
        };
        regions
    }

    pub(crate) fn layout(&self) -> &ChromeLayout {
        &self.layout
    }

    /// The pane's size in pixels (where the terminal grid goes).
    pub(crate) fn pane_size(&self) -> (u32, u32) {
        (
            u32::try_from(self.pane_px.w).unwrap_or(0),
            u32::try_from(self.pane_px.h).unwrap_or(0),
        )
    }

    /// The pane area in client pixels: where a terminal tab lays out its panes.
    pub(crate) fn pane_rect(&self) -> RectPx {
        self.pane_px
    }

    /// The client pixel rectangle `r` in DIPs.
    pub(crate) fn rect_to_dip(&self, r: RectPx) -> dolf_render::RectF {
        #[allow(clippy::cast_precision_loss)]
        let rect = dolf_render::RectF {
            x: r.x as f32 / self.scale,
            y: r.y as f32 / self.scale,
            w: r.w as f32 / self.scale,
            h: r.h as f32 / self.scale,
        };
        rect
    }

    /// The pane's top-left corner in client pixels.
    pub(crate) fn pane_origin(&self) -> (f32, f32) {
        #[allow(clippy::cast_precision_loss)]
        let origin = (self.pane_px.x as f32, self.pane_px.y as f32);
        origin
    }

    pub(crate) fn in_pane(&self, x: i32, y: i32) -> bool {
        self.pane_px.contains((x, y))
    }

    /// Whether the terminal owns a button (a press inside the pane not yet released).
    pub(crate) fn terminal_held(&self) -> bool {
        self.terminal.any()
    }

    /// Whether no button is held, neither by the terminal nor on the chrome: a press now is
    /// a new one.
    pub(crate) fn is_free(&self) -> bool {
        !self.terminal.any() && self.pressed.is_none()
    }

    /// The client pixel (`x`, `y`) in DIPs.
    pub(crate) fn to_dip(&self, x: i32, y: i32) -> (f32, f32) {
        #[allow(clippy::cast_precision_loss)]
        let p = (x as f32 / self.scale, y as f32 / self.scale);
        p
    }

    /// The element of `state` under the client pixel (`x`, `y`).
    pub(crate) fn hit_at(&self, state: &ChromeState, x: i32, y: i32) -> Option<ChromeHit> {
        #[allow(clippy::cast_precision_loss)]
        let p = (x as f32 / self.scale, y as f32 / self.scale);
        self.layout.hit(state, p)
    }

    /// Sets the hover; `true` if it changed.
    fn set_hover(&mut self, hover: Option<ChromeHit>) -> bool {
        std::mem::replace(&mut self.hover, hover) != hover
    }

    /// A button went down; `hit` is the element under it (unused inside the pane).
    pub(crate) fn on_down(
        &mut self,
        button: MouseButton,
        in_pane: bool,
        hit: Option<ChromeHit>,
    ) -> Routed {
        if self.terminal.any() || (in_pane && self.pressed.is_none()) {
            *self.terminal.slot(button) = true;
            return Routed::terminal();
        }
        if self.pressed.is_none() && !in_pane {
            self.pressed = hit
                .and_then(|h| press_target(h, button))
                .map(|h| (h, button));
        }
        Routed::default()
    }

    /// A button went up; a click acts if it is released over the element it was pressed on.
    pub(crate) fn on_up(
        &mut self,
        button: MouseButton,
        in_pane: bool,
        hit: Option<ChromeHit>,
    ) -> Routed {
        let held = self.terminal.slot(button);
        if *held {
            *held = false;
            return Routed::terminal();
        }
        match self.pressed {
            Some((target, pressed)) if pressed == button => {
                self.pressed = None;
                let over = if in_pane {
                    None
                } else {
                    hit.and_then(|h| press_target(h, button))
                };
                Routed {
                    action: (over == Some(target))
                        .then(|| action(target, button))
                        .flatten(),
                    ..Routed::default()
                }
            }
            _ => Routed::default(),
        }
    }

    /// The pointer moved; `hit` is the element under it (unused inside the pane).
    pub(crate) fn on_move(&mut self, in_pane: bool, hit: Option<ChromeHit>) -> Routed {
        if self.terminal.any() {
            return Routed::terminal();
        }
        let hover = if in_pane { None } else { as_hover(hit) };
        let redraw = self.set_hover(hover);
        Routed {
            terminal: in_pane && self.pressed.is_none(),
            redraw,
            action: None,
        }
    }

    /// The wheel turned: it scrolls the terminal only over the pane.
    pub(crate) fn on_wheel(in_pane: bool) -> Routed {
        Routed {
            terminal: in_pane,
            ..Routed::default()
        }
    }

    /// The pointer left the client area: the client hover ends (a caption button's stays: the
    /// window reports it).
    pub(crate) fn on_leave(&mut self) -> Routed {
        if matches!(self.hover, Some(ChromeHit::Caption(_))) {
            return Routed::default();
        }
        Routed::redraw(self.set_hover(None))
    }

    /// The terminal's press ended without a release (its tab stopped being active): the
    /// buttons it owned go back to the router.
    pub(crate) fn on_terminal_cancel(&mut self) {
        self.terminal = Held::default();
    }

    /// A tab was removed, so tab indices moved: a press or a hover on a tab or a sidebar row
    /// would now point at its neighbour, so both are forgotten (a release then does nothing,
    /// and the next move finds the hover again). A caption button's hover is the window's and
    /// stays.
    pub(crate) fn on_tab_removed(&mut self) {
        self.pressed = None;
        if !matches!(self.hover, Some(ChromeHit::Caption(_))) {
            self.hover = None;
        }
    }

    /// The window cancelled every held button (capture or focus lost).
    pub(crate) fn on_cancel(&mut self) {
        self.terminal = Held::default();
        self.pressed = None;
    }

    /// The window reports the caption button under the pointer; `true` if the hover changed.
    pub(crate) fn on_caption_hover(&mut self, button: Option<CaptionButton>) -> bool {
        match button {
            Some(b) => self.set_hover(Some(ChromeHit::Caption(b))),
            None if matches!(self.hover, Some(ChromeHit::Caption(_))) => self.set_hover(None),
            None => false,
        }
    }

    /// The window reports the caption button pressed; `true` if it changed.
    pub(crate) fn on_caption_pressed(&mut self, button: Option<CaptionButton>) -> bool {
        std::mem::replace(&mut self.caption_pressed, button) != button
    }

    /// The window was maximized or restored; `true` if it changed.
    pub(crate) fn on_maximized(&mut self, maximized: bool) -> bool {
        std::mem::replace(&mut self.maximized, maximized) != maximized
    }

    fn pressed_hit(&self) -> Option<ChromeHit> {
        self.pressed
            .map(|(hit, _)| hit)
            .or(self.caption_pressed.map(ChromeHit::Caption))
    }
}

/// The sidebar's session rows: one per pane of every terminal tab (in the tree's reading
/// order), with the tab's index among all the tabs and the pane (what a click on the row
/// activates), its folder as the group, and the logo and status of the agent running in it
/// (`phase` is the spinner's). Views have no row.
pub(crate) fn session_rows(tabs: &Tabs, now: Instant, phase: u8) -> Vec<SessionRow> {
    tabs.iter()
        .enumerate()
        .filter_map(|(i, tab)| tab.terminal().map(|term| (i, term)))
        .flat_map(|(i, term)| {
            term.tree
                .leaves()
                .into_iter()
                .filter_map(|id| term.pane(id))
                .map(move |pane| SessionRow {
                    tab: i,
                    pane: pane.id,
                    focused: pane.id == term.focused,
                    title: views::pane_label(pane).to_owned(),
                    logo: agent_logo(pane.agent.agent()),
                    group: pane.folder.clone(),
                    age: now.saturating_duration_since(pane.changed_at),
                    status: match pane.agent.activity() {
                        Activity::Idle => RowStatus::None,
                        Activity::Working => RowStatus::Working { phase },
                        Activity::Done => RowStatus::Done,
                    },
                })
        })
        .collect()
}

/// The logo of the agent at `agent` in [`AGENTS`], or the terminal's without one.
fn agent_logo(agent: Option<usize>) -> LogoId {
    agent
        .and_then(|i| AGENTS.get(i))
        .map_or(LogoId::Terminal, |&(_, logo)| logo)
}

impl Terminal {
    /// What the chrome draws now, rebuilt from the tabs (the sidebar ages are measured now, E6).
    pub(super) fn chrome_state(&self) -> ChromeState {
        let tabs = self
            .tabs
            .iter()
            .map(|tab| {
                // The focused pane's agent logo, without its status; its title without the
                // status symbols.
                let agent = tab.focused_pane().and_then(|t| t.agent.agent());
                TabView {
                    title: display_title(views::tab_label(tab), agent.is_some()).to_owned(),
                    logo: agent_logo(agent),
                    bell: tab.bell(),
                    kind: match tab.content {
                        TabContent::Terminal(_) => TabKind::Terminal,
                        TabContent::NewSession(_) => TabKind::NewSession,
                        TabContent::Usage(_) => TabKind::Usage,
                    },
                }
            })
            .collect();
        ChromeState {
            tabs,
            active: self.tabs.active_index(),
            sidebar_open: self.chrome.sidebar_open,
            maximized: self.chrome.maximized,
            focused: self.focused,
            hover: self.chrome.hover,
            pressed: self.chrome.pressed_hit(),
            sidebar: SidebarView {
                rows: session_rows(&self.tabs, Instant::now(), self.spinner_phase()),
                agents: self.chrome.agents.clone(),
            },
            usage_active: self
                .tabs
                .active()
                .is_some_and(|tab| matches!(tab.content, TabContent::Usage(_))),
        }
    }

    /// Carries out a click on the chrome.
    pub(super) fn run_chrome_action(&mut self, window: &Window, action: Action) -> Control {
        debug!(?action, "chrome click");
        match action {
            Action::Activate { tab, pane } => self.show_pane(window, tab, pane),
            Action::Close(index) => self.close_tab_at(window, index),
            Action::NewTab => self.open_new_session(window),
            Action::Usage => self.open_usage(window),
            Action::ToggleSidebar => {
                self.chrome.sidebar_open = !self.chrome.sidebar_open;
                self.relayout(window, self.client);
                // The pane moved: the hover under the pointer is unknown until it moves.
                self.chrome.hover = None;
                merge(self.refresh(), self.redraw())
            }
        }
    }

    /// Closes the tab at `index`; the last one closes the window.
    fn close_tab_at(&mut self, window: &Window, index: usize) -> Control {
        let Some(id) = self.tabs.iter().nth(index).map(|tab| tab.id) else {
            return Control::Idle;
        };
        if self.tabs.len() <= 1 {
            return self.on_close();
        }
        self.remove_tab(window, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: MouseButton = MouseButton::Left;
    const MIDDLE: MouseButton = MouseButton::Middle;

    #[test]
    fn a_press_in_the_pane_owns_the_button_until_released() {
        let mut c = Chrome::new();
        assert!(c.on_down(LEFT, true, None).terminal);
        // Dragged into the title bar: still the terminal's, and no hover.
        let moved = c.on_move(false, Some(ChromeHit::Tab(0)));
        assert!(moved.terminal && !moved.redraw);
        // Released over a tab: the drag ends, no click on the tab.
        let up = c.on_up(LEFT, false, Some(ChromeHit::Tab(0)));
        assert_eq!(up, Routed::terminal());
        // Now the chrome gets the pointer again.
        let moved = c.on_move(false, Some(ChromeHit::Tab(0)));
        assert!(!moved.terminal && moved.redraw);
    }

    #[test]
    fn a_click_acts_on_release_over_the_same_element() {
        let mut c = Chrome::new();
        assert_eq!(
            c.on_down(LEFT, false, Some(ChromeHit::Tab(1))),
            Routed::default()
        );
        assert_eq!(
            c.on_up(LEFT, false, Some(ChromeHit::Tab(1))).action,
            Some(Action::Activate { tab: 1, pane: None })
        );
        // Released elsewhere: nothing.
        c.on_down(LEFT, false, Some(ChromeHit::NewTab));
        assert_eq!(c.on_up(LEFT, false, Some(ChromeHit::Tab(0))).action, None);
        c.on_down(LEFT, false, Some(ChromeHit::NewTab));
        assert_eq!(c.on_up(LEFT, true, None).action, None);
        // A release without a press does nothing.
        assert_eq!(c.on_up(LEFT, false, Some(ChromeHit::NewTab)).action, None);
    }

    #[test]
    fn every_element_has_its_action() {
        let cases = [
            (
                LEFT,
                ChromeHit::Tab(2),
                Some(Action::Activate { tab: 2, pane: None }),
            ),
            (LEFT, ChromeHit::TabClose(2), Some(Action::Close(2))),
            (MIDDLE, ChromeHit::Tab(3), Some(Action::Close(3))),
            (MIDDLE, ChromeHit::TabClose(3), Some(Action::Close(3))),
            (LEFT, ChromeHit::NewTab, Some(Action::NewTab)),
            (LEFT, ChromeHit::NewSession, Some(Action::NewTab)),
            (LEFT, ChromeHit::SidebarToggle, Some(Action::ToggleSidebar)),
            (
                LEFT,
                ChromeHit::SessionRow {
                    tab: 4,
                    pane: PaneId(7),
                },
                Some(Action::Activate {
                    tab: 4,
                    pane: Some(PaneId(7)),
                }),
            ),
            (LEFT, ChromeHit::Usage, Some(Action::Usage)),
            (MIDDLE, ChromeHit::Usage, None),
            (LEFT, ChromeHit::Activity, None),
            (LEFT, ChromeHit::Globe, None),
            (LEFT, ChromeHit::Folder, None),
            (LEFT, ChromeHit::Caption(CaptionButton::Close), None),
            (MIDDLE, ChromeHit::NewTab, None),
            (MouseButton::Right, ChromeHit::Tab(0), None),
        ];
        for (button, hit, want) in cases {
            let mut c = Chrome::new();
            c.on_down(button, false, Some(hit));
            assert_eq!(c.on_up(button, false, Some(hit)).action, want, "{hit:?}");
        }
    }

    #[test]
    fn each_row_of_a_tab_is_its_own_hover() {
        let mut c = Chrome::new();
        let row = |pane| ChromeHit::SessionRow {
            tab: 0,
            pane: PaneId(pane),
        };
        assert!(c.on_move(false, Some(row(1))).redraw);
        assert!(!c.on_move(false, Some(row(1))).redraw);
        // The next row of the same tab is another hover.
        assert!(c.on_move(false, Some(row(2))).redraw);
        // A press and release on it activates the tab and focuses that pane.
        c.on_down(LEFT, false, Some(row(2)));
        assert_eq!(
            c.on_up(LEFT, false, Some(row(2))).action,
            Some(Action::Activate {
                tab: 0,
                pane: Some(PaneId(2))
            })
        );
        // Released over the other row of the tab: nothing.
        c.on_down(LEFT, false, Some(row(2)));
        assert_eq!(c.on_up(LEFT, false, Some(row(1))).action, None);
    }

    #[test]
    fn a_new_press_needs_every_button_free() {
        let mut c = Chrome::new();
        assert!(c.is_free());
        c.on_down(LEFT, true, None);
        assert!(!c.is_free());
        c.on_up(LEFT, true, None);
        assert!(c.is_free());
        c.on_down(LEFT, false, Some(ChromeHit::NewTab));
        assert!(!c.is_free());
        c.on_cancel();
        assert!(c.is_free());
    }

    #[test]
    fn hover_redraws_only_when_it_changes() {
        let mut c = Chrome::new();
        assert!(c.on_move(false, Some(ChromeHit::Tab(0))).redraw);
        for _ in 0..20 {
            assert!(!c.on_move(false, Some(ChromeHit::Tab(0))).redraw);
        }
        assert!(c.on_move(false, Some(ChromeHit::TabClose(0))).redraw);
        // Into the pane: the hover ends and the terminal gets the move.
        let moved = c.on_move(true, None);
        assert!(moved.redraw && moved.terminal);
        assert!(!c.on_move(true, None).redraw);
    }

    #[test]
    fn disabled_targets_are_no_hover() {
        let mut c = Chrome::new();
        for hit in [ChromeHit::Activity, ChromeHit::Globe, ChromeHit::Folder] {
            assert!(!c.on_move(false, Some(hit)).redraw, "{hit:?}");
        }
        assert!(c.on_move(false, Some(ChromeHit::NewTab)).redraw);
        // Off the button onto a disabled one: the hover ends once.
        assert!(c.on_move(false, Some(ChromeHit::Globe)).redraw);
        assert!(!c.on_move(false, Some(ChromeHit::Activity)).redraw);
        // The Agent usage icon is enabled: it hovers.
        assert!(c.on_move(false, Some(ChromeHit::Usage)).redraw);
        assert!(!c.on_move(false, Some(ChromeHit::Usage)).redraw);
    }

    #[test]
    fn leaving_the_client_area_ends_the_client_hover_only() {
        let mut c = Chrome::new();
        c.on_move(false, Some(ChromeHit::Tab(0)));
        assert!(c.on_leave().redraw);
        assert!(!c.on_leave().redraw);
        assert!(c.on_caption_hover(Some(CaptionButton::Close)));
        assert!(!c.on_leave().redraw, "the window owns the caption hover");
        assert!(!c.on_caption_hover(Some(CaptionButton::Close)));
        assert!(c.on_caption_hover(None));
        // A caption `None` does not end a client hover.
        c.on_move(false, Some(ChromeHit::NewTab));
        assert!(!c.on_caption_hover(None));
        assert!(!c.on_move(false, Some(ChromeHit::NewTab)).redraw);
    }

    #[test]
    fn a_removed_tab_forgets_the_press_on_its_index() {
        let mut c = Chrome::new();
        // Pressed on tab 2's close glyph; tab 1 closes before the release, so index 2 is now
        // the neighbour.
        c.on_move(false, Some(ChromeHit::TabClose(2)));
        c.on_down(LEFT, false, Some(ChromeHit::TabClose(2)));
        c.on_tab_removed();
        assert_eq!(
            c.on_up(LEFT, false, Some(ChromeHit::TabClose(2))).action,
            None
        );
        assert_eq!(c.hover, None);
        // The next move finds the hover again.
        assert!(c.on_move(false, Some(ChromeHit::Tab(2))).redraw);
        // A caption hover is the window's and stays.
        c.on_caption_hover(Some(CaptionButton::Close));
        c.on_tab_removed();
        assert_eq!(c.hover, Some(ChromeHit::Caption(CaptionButton::Close)));
    }

    #[test]
    fn a_terminal_cancel_returns_the_buttons_to_the_router() {
        let mut c = Chrome::new();
        assert!(c.on_down(LEFT, true, None).terminal);
        // The tab is left (another one activated) with the button still down.
        c.on_terminal_cancel();
        assert!(!c.terminal_held());
        // The stale release goes nowhere, and moves over the chrome hover again.
        assert_eq!(
            c.on_up(LEFT, false, Some(ChromeHit::NewTab)),
            Routed::default()
        );
        assert!(c.on_move(false, Some(ChromeHit::NewTab)).redraw);
    }

    #[test]
    fn sidebar_rows_only_for_terminal_tabs() {
        use super::super::tabs::{TabContent, Tabs};
        use super::super::views::NewSessionState;
        let grid = dolf_term::GridSize::new(80, 24);
        let mut tabs = Tabs::default();
        let _ = tabs.new_tab(grid);
        let _ = tabs.new_view(TabContent::NewSession(NewSessionState::new(
            std::path::PathBuf::from(r"C:\dev"),
        )));
        let _ = tabs.new_tab(grid);
        let rows = session_rows(&tabs, Instant::now(), 0);
        let indices: Vec<usize> = rows.iter().map(|r| r.tab).collect();
        assert_eq!(indices, [0, 2]);
    }

    #[test]
    fn rows_carry_their_pane() {
        use super::super::tabs::Tabs;
        use super::super::tabs::tests::add_pane;
        let grid = dolf_term::GridSize::new(80, 24);
        let mut tabs = Tabs::default();
        let a = tabs.new_tab(grid).unwrap();
        let b = tabs.new_tab(grid).unwrap();
        let first = tabs.get(a).unwrap().focused_pane_id().unwrap();
        let second = add_pane(&mut tabs, a);
        let other = tabs.get(b).unwrap().focused_pane_id().unwrap();
        let rows = session_rows(&tabs, Instant::now(), 0);
        let keys: Vec<_> = rows.iter().map(|r| (r.tab, r.pane)).collect();
        assert_eq!(keys, [(0, first), (0, second), (1, other)]);
    }

    #[test]
    fn rows_show_the_agent_logo_and_status() {
        use super::super::agents::{AgentTrack, CALM};
        use super::super::tabs::Tabs;
        fn track(tabs: &mut Tabs, id: super::super::tabs::TabId) -> &mut AgentTrack {
            &mut tabs.by_id(id).unwrap().focused_pane_mut().unwrap().agent
        }
        let grid = dolf_term::GridSize::new(80, 24);
        let t0 = Instant::now();
        let mut tabs = Tabs::default();
        let ids: Vec<_> = (0..3).filter_map(|_| tabs.new_tab(grid)).collect();
        let claude = dolf_ui::AGENTS.iter().position(|(n, _)| *n == "claude");
        let codex = dolf_ui::AGENTS.iter().position(|(n, _)| *n == "codex");
        // Tab 1: Claude working; tab 2: Codex done; tab 0: no agent.
        track(&mut tabs, ids[1]).on_agent(claude, t0);
        track(&mut tabs, ids[1]).on_output(t0);
        track(&mut tabs, ids[2]).on_agent(codex, t0);
        track(&mut tabs, ids[2]).on_output(t0);
        track(&mut tabs, ids[2]).on_deadline(t0 + CALM);
        let rows = session_rows(&tabs, t0, 5);
        assert_eq!(rows[0].logo, LogoId::Terminal);
        assert_eq!(rows[0].status, RowStatus::None);
        assert_eq!(rows[1].logo, LogoId::Claude);
        assert_eq!(rows[1].status, RowStatus::Working { phase: 5 });
        assert_eq!(rows[2].logo, LogoId::OpenAi);
        assert_eq!(rows[2].status, RowStatus::Done);
    }

    #[test]
    fn the_wheel_scrolls_only_over_the_pane() {
        assert!(Chrome::on_wheel(true).terminal);
        assert!(!Chrome::on_wheel(false).terminal);
    }

    #[test]
    fn a_cancel_forgets_every_press() {
        let mut c = Chrome::new();
        c.on_down(LEFT, true, None);
        c.on_cancel();
        assert!(!c.terminal_held());
        assert_eq!(c.on_up(LEFT, true, None), Routed::default());
        c.on_down(LEFT, false, Some(ChromeHit::NewTab));
        c.on_cancel();
        assert_eq!(c.on_up(LEFT, false, Some(ChromeHit::NewTab)).action, None);
    }

    #[test]
    fn a_press_in_the_pane_during_a_chrome_press_does_nothing() {
        let mut c = Chrome::new();
        c.on_down(LEFT, false, Some(ChromeHit::Tab(0)));
        assert_eq!(c.on_down(MouseButton::Right, true, None), Routed::default());
        assert!(!c.terminal_held());
        // Moving over the pane while the chrome press lasts does not reach the terminal.
        assert!(!c.on_move(true, None).terminal);
    }

    #[test]
    fn the_pane_comes_from_the_layout() {
        let mut c = Chrome::new();
        let regions = c.relayout((1920, 1200), 144, 1);
        // 281 DIP x 1.5, 44 DIP x 1.5.
        assert_eq!(c.pane_origin(), (422.0, 66.0));
        assert_eq!(c.pane_size(), (1920 - 422, 1200 - 66));
        assert_eq!(regions.text_area, Some(c.pane_px));
        assert!(c.in_pane(422, 66) && !c.in_pane(421, 66) && !c.in_pane(500, 65));
        c.sidebar_open = false;
        c.relayout((1920, 1200), 144, 1);
        assert_eq!(c.pane_origin(), (0.0, 66.0));
    }
}
