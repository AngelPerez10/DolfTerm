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
//! The hover redraws only when it changes, and the disabled targets (activity, globe, folder,
//! Waiting) and the search box never count as a hover, so passing over them draws nothing but
//! their tooltip. The Agent usage icon opens or activates the one Agent usage tab.
//!
//! Titles and folder names are drawn, never logged (S17).

mod actions;
mod press;

use dolf_ui::{ChromeHit, ChromeLayout, ChromeState};
use dolf_window::{CaptionButton, ChromeRegions, MouseButton, RectPx};

use crate::agent_cli::FoundAgents;

pub(crate) use actions::agent_logo;
#[cfg(debug_assertions)]
pub(crate) use actions::session_rows;
pub(crate) use press::Routed;
pub(super) use press::action;
use press::{Held, as_hover, press_target};

/// The chrome's own state: its layout for the last client size, what is open, hovered and
/// pressed, and the agents found on `PATH`.
#[derive(Debug)]
pub(crate) struct Chrome {
    layout: ChromeLayout,
    /// Pixels per DIP of the last layout.
    scale: f32,
    /// Where the panes of a terminal tab go, in client pixels, from the last layout.
    terminal_px: RectPx,
    /// The content of the active tab: `terminal_px`, or for a view also the place of the project
    /// bar.
    content_px: RectPx,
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
    /// Only installed agents are offered in New session.
    pub(crate) agents: FoundAgents,
    /// The footer also shows supported plan meters with no active process.
    pub(crate) meter_logos: Vec<dolf_render::LogoId>,
}

impl Chrome {
    pub(crate) fn new() -> Chrome {
        Chrome {
            layout: ChromeLayout::compute((0.0, 0.0), 0, true),
            scale: 1.0,
            terminal_px: RectPx::default(),
            content_px: RectPx::default(),
            sidebar_open: true,
            maximized: false,
            hover: None,
            pressed: None,
            caption_pressed: None,
            terminal: Held::default(),
            agents: FoundAgents::default(),
            meter_logos: Vec::new(),
        }
    }

    /// Lays the chrome out for a client area of `client_px` at `dpi` with `tabs` tabs, the active
    /// one a view if `in_view`; returns the regions the window hit-tests with. The place of the
    /// terminals is the same behind a view: they do not change size.
    pub(crate) fn relayout(
        &mut self,
        client_px: (u32, u32),
        dpi: u32,
        tabs: usize,
        in_view: bool,
    ) -> ChromeRegions {
        #[allow(clippy::cast_precision_loss)]
        let scale = dpi.max(1) as f32 / 96.0;
        #[allow(clippy::cast_precision_loss)]
        let client_dip = (client_px.0 as f32 / scale, client_px.1 as f32 / scale);
        self.scale = scale;
        self.layout = ChromeLayout::compute(client_dip, tabs, self.sidebar_open);
        let regions = self.layout.regions(scale);
        // Clamped to the client area: the DIP round trip may add a pixel.
        let terminal = regions.text_area.unwrap_or_default();
        let right = i32::try_from(client_px.0).unwrap_or(i32::MAX);
        let bottom = i32::try_from(client_px.1).unwrap_or(i32::MAX);
        self.terminal_px = RectPx {
            w: terminal.w.min(right - terminal.x).max(0),
            h: terminal.h.min(bottom - terminal.y).max(0),
            ..terminal
        };
        self.content_px = self.terminal_px;
        if in_view {
            self.content_px.y = regions.caption_h;
            self.content_px.h = (bottom - regions.caption_h).max(0);
        }
        regions
    }

    pub(crate) fn layout(&self) -> &ChromeLayout {
        &self.layout
    }

    /// The size in pixels of [`Chrome::terminal_rect`].
    pub(crate) fn terminal_size(&self) -> (u32, u32) {
        (
            u32::try_from(self.terminal_px.w).unwrap_or(0),
            u32::try_from(self.terminal_px.h).unwrap_or(0),
        )
    }

    /// Where a terminal tab lays out its panes, in client pixels.
    pub(crate) fn terminal_rect(&self) -> RectPx {
        self.terminal_px
    }

    /// The project bar in DIPs, down to the first pixel of the terminal at any scale.
    pub(crate) fn project_bar(&self) -> dolf_render::RectF {
        let bar = self.layout.project_bar;
        let bottom = self.rect_to_dip(self.terminal_px).y;
        dolf_render::RectF {
            h: bottom - bar.y,
            ..bar
        }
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

    /// The top-left corner of [`Chrome::terminal_rect`].
    pub(crate) fn terminal_corner(&self) -> (f32, f32) {
        #[allow(clippy::cast_precision_loss)]
        let origin = (self.terminal_px.x as f32, self.terminal_px.y as f32);
        origin
    }

    /// Whether the client pixel (`x`, `y`) is of the active tab's content, not of the chrome.
    pub(crate) fn in_content(&self, x: i32, y: i32) -> bool {
        self.content_px.contains((x, y))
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

#[cfg(test)]
mod tests;
