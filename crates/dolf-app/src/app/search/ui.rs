//! The search bar in the app: opening and closing it, the searches and their results, and its
//! buttons.

use std::sync::Arc;
use std::time::Instant;

use dolf_term::MatchPoint;
use dolf_ui::{SearchBarLayout, SearchHit};
use dolf_window::{Control, KeyInput, MouseButton, Window, WindowEvent};
use tracing::{debug, warn};

use super::{NEWEST, Reason, SearchBar, SearchWorker, Step};
use crate::app::fields::{FieldId, Focus};
use crate::app::tooltip::TipTarget;
use crate::app::{Terminal, lock, with_session};
use crate::host::chrome_click_accepted;

const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_F3: u16 = 0x72;

/// What a key does in the bar, besides those of its field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarKey {
    Step(Step),
    Close,
}

/// The bar's key of a key-down: `Enter` or `F3` for the next match, with `Shift` for the previous
/// one (held, they go on), and `Esc` to close.
pub(crate) fn bar_key(key: &KeyInput) -> Option<BarKey> {
    let m = key.mods;
    if m.ctrl || m.alt || m.alt_gr {
        return None;
    }
    match key.vk {
        VK_RETURN | VK_F3 if m.shift => Some(BarKey::Step(Step::Newer)),
        VK_RETURN | VK_F3 => Some(BarKey::Step(Step::Older)),
        VK_ESCAPE if !m.shift && !key.repeat => Some(BarKey::Close),
        _ => None,
    }
}

impl Terminal {
    /// `Find` (`Ctrl+Shift+F`): opens the bar of the focused pane, or goes back to it with its
    /// text selected. Nothing in a view, or before the pane's session starts.
    pub(in crate::app) fn open_search(&mut self, window: &Window) -> Control {
        let focused = self.tabs.focused_pane().map(|p| (p.id, p.session));
        let Some((pane, Some(session))) = focused else {
            debug!("search ignored: no session");
            return Control::Idle;
        };
        if self.search.as_ref().is_none_or(|bar| bar.pane != pane) {
            // The first match is the last one the view shows, or the nearest one above it.
            let anchor = self.with_terminal(|t| {
                if t.mouse_modes().alt_screen {
                    // For when the program leaves it.
                    return NEWEST;
                }
                let rows = u64::from(t.size().rows).saturating_sub(1);
                MatchPoint {
                    line: t.first_visible_line().saturating_add(rows),
                    ..NEWEST
                }
            });
            let anchor = anchor.unwrap_or(NEWEST);
            self.search = Some(SearchBar::new(pane, session, anchor));
            debug!(pane = pane.0, "search opened");
            // The pointer over the bar.
            self.relayout(window, self.client);
        }
        if let Some(bar) = self.search.as_mut() {
            bar.field.select_all();
        }
        self.set_focus(Focus::Search);
        self.redraw()
    }

    /// Closes the bar: the search in progress stops, the highlights go and the keys are the
    /// shell's again. The view stays where it is.
    pub(in crate::app) fn close_search(&mut self, window: &Window) -> Control {
        if self.focused_field() == Some(FieldId::Search) {
            self.set_focus(Focus::Content);
        }
        let Some(bar) = self.search.take() else {
            return Control::Idle;
        };
        if let Some(worker) = &self.search_worker {
            worker.cancel();
        }
        debug!(pane = bar.pane.0, "search closed");
        self.relayout(window, self.client);
        self.render_pane(bar.pane);
        self.redraw()
    }

    /// Closes the bar if its pane is no longer the focused one (another tab or pane took the
    /// focus, or it closed).
    pub(in crate::app) fn check_search(&mut self, window: &Window) -> Control {
        let focused = self.tabs.focused_pane().map(|p| p.id);
        match &self.search {
            Some(bar) if Some(bar.pane) != focused => self.close_search(window),
            _ => Control::Idle,
        }
    }

    /// The bar in the focused pane, in DIPs.
    pub(in crate::app) fn search_layout(&self) -> Option<SearchBarLayout> {
        let bar = self.search.as_ref()?;
        let pane = self.tabs.focused_pane().filter(|p| p.id == bar.pane)?;
        Some(SearchBarLayout::compute(self.chrome.rect_to_dip(pane.rect)))
    }

    /// The text of the bar changed: its new pattern is searched at once.
    pub(in crate::app) fn search_edited(&mut self) -> Control {
        let Some(bar) = self.search.as_mut() else {
            return Control::Idle;
        };
        let pane = bar.pane;
        if bar.edited() {
            self.start_search(Reason::Pattern);
        } else if bar.pattern().is_none()
            && let Some(worker) = &self.search_worker
        {
            worker.cancel();
        }
        self.render_pane(pane);
        self.redraw()
    }

    /// Asks the worker for the bar's pattern; the first search starts the worker.
    fn start_search(&mut self, reason: Reason) {
        if self.search_worker.is_none() {
            self.search_worker = self.spawn_search_worker();
        }
        let Some(bar) = self.search.as_mut() else {
            return;
        };
        let worker = self.search_worker.as_ref();
        let pattern = bar.pattern().cloned();
        let asked = worker.zip(pattern).and_then(|(w, p)| w.ask(bar.session, p));
        if let Some(generation) = asked {
            bar.begin(generation, reason, Instant::now());
        } else {
            warn!("search not started");
            bar.give_up();
            self.search_worker = None;
        }
    }

    fn spawn_search_worker(&self) -> Option<SearchWorker> {
        let (searched, found_by) = (Arc::clone(&self.shared), Arc::clone(&self.shared));
        let waker = self.waker.clone();
        let spawned = SearchWorker::spawn(
            move |session, scan| {
                let step = |s: &dolf_session::Session| s.read_terminal(|t| t.search_step(scan));
                with_session(&searched, Some(session), step).is_some()
            },
            move |found| {
                *lock(&found_by.found) = Some(found);
                waker.wake();
            },
        );
        match spawned {
            Ok((worker, thread)) => {
                self.shared.keep(thread);
                Some(worker)
            }
            Err(err) => {
                warn!(code = err.raw_os_error(), "search thread not started");
                None
            }
        }
    }

    /// On a wake: takes the result of a search, and starts the next one if it is due.
    pub(in crate::app) fn on_search_wake(&mut self, now: Instant) -> Control {
        let found = lock(&self.shared.found).take();
        let mut control = Control::Idle;
        if let (Some(found), Some(bar)) = (found, self.search.as_mut()) {
            let pane = bar.pane;
            if let Some(reason) = bar.on_found(found) {
                debug!(matches = bar.matches.position().1, ?reason, "search done");
                if reason == Reason::Pattern {
                    self.show_current();
                }
                self.render_pane(pane);
                control = self.redraw();
            }
        }
        if self.search_due(now).is_some_and(|at| at <= now) {
            self.start_search(Reason::Output);
        }
        control
    }

    /// When the bar searches again for new output; never while the window is minimized.
    pub(in crate::app) fn search_due(&self, now: Instant) -> Option<Instant> {
        let bar = self.search.as_ref().filter(|_| !self.minimized)?;
        bar.due(now)
    }

    /// Goes to the next or the previous match.
    pub(in crate::app) fn step_search(&mut self, step: Step) -> Control {
        let Some(bar) = self.search.as_mut() else {
            return Control::Idle;
        };
        let pane = bar.pane;
        if bar.matches.step(step).is_none() {
            return self.pending_frame();
        }
        self.show_current();
        self.render_pane(pane);
        self.redraw()
    }

    /// Scrolls the pane searched so that the current match is on the screen and not under the
    /// bar. Never another one: in the wake that brings the matches, the pane may have ended and
    /// its sibling have the focus.
    fn show_current(&self) {
        let Some((session, current)) = self.search.as_ref().and_then(SearchBar::current) else {
            return;
        };
        let covered = self.rows_under_bar();
        with_session(&self.shared, Some(session), |s| {
            s.with_terminal(|t| t.show_match(current, covered))
        });
    }

    /// How many rows of the pane the bar covers, whole or in part.
    fn rows_under_bar(&self) -> u16 {
        let (Some(l), Some(cell)) = (self.search_layout(), self.metrics()) else {
            return 0;
        };
        let bottom = (l.bar.y + l.bar.h) * self.scale();
        let rows = (bottom - self.terminal_origin().1) / cell.height_px;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        // A few rows; a float cast saturates.
        let rows = rows.ceil().max(0.0) as u16;
        rows
    }

    /// A pointer event at `p` (DIPs) with no button held elsewhere: `None` if it is not the
    /// bar's. The wheel over the bar scrolls the pane under it.
    pub(in crate::app) fn search_pointer(
        &mut self,
        window: &Window,
        event: &WindowEvent,
        p: (f32, f32),
    ) -> Option<Control> {
        let hit = self.search_layout()?.hit(p);
        match *event {
            WindowEvent::MouseMove { x, y, .. } => self.move_over_bar(hit, (x, y)),
            WindowEvent::MouseDown {
                button,
                mods,
                clicks,
                ..
            } => {
                let hit = hit?;
                // Security rule S20: only a click posted to a background window arrives without
                // the focus.
                if button != MouseButton::Left || !chrome_click_accepted(self.focused) {
                    return Some(self.pending_frame());
                }
                self.set_focus(Focus::Search);
                match hit {
                    SearchHit::Field => {
                        self.press_field(FieldId::Search, p, clicks, mods.shift);
                    }
                    SearchHit::Bar => {}
                    SearchHit::Next | SearchHit::Previous | SearchHit::Close => {
                        if let Some(bar) = self.search.as_mut() {
                            bar.pressed = Some(hit);
                        }
                    }
                }
                Some(self.redraw())
            }
            WindowEvent::MouseUp { button, .. } => {
                let bar = self.search.as_mut()?;
                let pressed = bar.pressed.take_if(|_| button == MouseButton::Left);
                match (pressed, hit) {
                    (Some(pressed), Some(hit)) if pressed == hit => {
                        Some(self.click_bar(window, hit))
                    }
                    (Some(_), _) => Some(self.redraw()),
                    (None, Some(_)) => Some(self.pending_frame()),
                    (None, None) => None,
                }
            }
            _ => None,
        }
    }

    /// The pointer moved to `at`, over `hit` of the bar: its buttons light up, and nothing under
    /// it does. Off the bar, `None`, unless one of its buttons is held.
    fn move_over_bar(&mut self, hit: Option<SearchHit>, at: (i32, i32)) -> Option<Control> {
        let button = hit.filter(|h| !matches!(h, SearchHit::Field | SearchHit::Bar));
        let bar = self.search.as_mut()?;
        self.needs_frame |= std::mem::replace(&mut bar.hover, button) != button;
        if hit.is_none() && bar.pressed.is_none() {
            return None;
        }
        self.needs_frame |= self.chrome.on_move(true, None).redraw;
        self.needs_frame |= self.view_pointer_left();
        self.tooltip_move(button.map(TipTarget::Search), at);
        Some(self.pending_frame())
    }

    /// Carries out a click on a button of the bar.
    pub(in crate::app) fn click_bar(&mut self, window: &Window, hit: SearchHit) -> Control {
        match hit {
            SearchHit::Next => {
                self.step_search(Step::Older);
            }
            SearchHit::Previous => {
                self.step_search(Step::Newer);
            }
            SearchHit::Close => return self.close_search(window),
            SearchHit::Field | SearchHit::Bar => {}
        }
        self.redraw()
    }
}
