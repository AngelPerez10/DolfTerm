//! Drawing a frame: the panes, the chrome over them and recovering from a lost device.

use std::time::Instant;

use dolf_render::{Canvas, PaneDraw, RectF, RenderError};
use dolf_ui::chrome::theme::{ACCENT, PANE_SEPARATOR};
use dolf_ui::{PaneHeader, PaneId, draw_pane_header, overlay_composition};
use dolf_window::{Control, Window};
use tracing::{info, warn};

use super::gfx::Gfx;
use super::shared::with_session;
use super::startup::Fatal;
use super::tabs::Tab;
use super::{Terminal, agents, tabs};

/// Graphics recoveries without a successful present before the app gives up.
const MAX_GPU_RECOVERIES: u32 = 3;

/// The box where a pane being moved goes, in DIPs.
const DROP_LINE: f32 = 2.0;
const DROP_RADIUS: f32 = 5.0;

/// Draws one frame with `draw` and presents it with `present`, keeping `token` (the frame
/// already holds the swap chain's frame-latency token, see `Terminal::frame`) up to date.
///
/// Only a successful `Present` is known to give the token back. After a failed one the token
/// stays held, so the next frame is drawn without waiting on a waitable that may never signal
/// (a device loss replaces the swap chain, and `Terminal::recover` resets the token).
pub(super) fn draw_and_present<G, E>(
    token: &mut bool,
    gfx: &mut G,
    draw: impl FnOnce(&mut G) -> Result<(), E>,
    present: impl FnOnce(&mut G) -> Result<(), E>,
) -> Result<(), E> {
    draw(gfx)?;
    let presented = present(gfx);
    if presented.is_ok() {
        *token = false;
    }
    presented
}

/// The result of a frame's UI layer (the chrome over the grid) as the frame's result: a lost
/// device fails the frame, so the app recreates the graphics; any other failure loses only the
/// chrome of this frame, logged by its code, and the grid underneath is still presented.
///
/// Without a grid (`grid_drawn` is false: a view is active, and the UI layer draws the whole
/// target) a failure fails the frame too: nothing of it was drawn, so it is not presented. The
/// window keeps the last frame, `needs_frame` stays set and the next frame draws it again.
pub(super) fn ui_layer_result(
    result: Result<(), RenderError>,
    grid_drawn: bool,
    lost: impl FnOnce(&RenderError) -> bool,
) -> Result<(), RenderError> {
    match result {
        Err(err) if grid_drawn && !lost(&err) => {
            let hresult = match err {
                RenderError::Hresult(code) => Some(code),
                _ => None,
            };
            warn!(
                ?hresult,
                "UI layer not drawn; presenting the grid without it"
            );
            Ok(())
        }
        result => result,
    }
}

/// `Exit` wins over `Redraw`, which wins over `Idle`.
pub(super) fn merge(a: Control, b: Control) -> Control {
    match (a, b) {
        (Control::Exit, _) | (_, Control::Exit) => Control::Exit,
        (Control::Redraw, _) | (_, Control::Redraw) => Control::Redraw,
        (Control::Idle, Control::Idle) => Control::Idle,
    }
}

/// The top-left corner of `r`, in client pixels.
pub(super) fn rect_origin(r: dolf_window::RectPx) -> (f32, f32) {
    #[allow(clippy::cast_precision_loss)]
    let origin = (r.x as f32, r.y as f32);
    origin
}

/// What the grid renderer draws of the terminal tab `term`: every pane that is seen, its first cell at its
/// rectangle's corner plus the padding `pad`, and nothing outside its rectangle. The focused pane
/// draws the block cursor while the window has the focus (`focused`), the others a hollow one.
pub(super) fn pane_draws(term: &tabs::TerminalTab, focused: bool, pad: f32) -> Vec<PaneDraw<'_>> {
    term.visible()
        .map(|p| {
            let (x, y) = rect_origin(p.rect);
            PaneDraw {
                frame: p.screen.frame(),
                origin_px: (x + pad, y + pad),
                clip_px: clip_rect(p.rect),
                focused: focused && p.id == term.focused,
            }
        })
        .collect()
}

/// What the UI layer draws around the panes of a terminal tab.
pub(super) struct OverTerminal {
    /// The lines between the panes, in DIPs.
    separators: Vec<RectF>,
    headers: Vec<PaneHeader>,
    /// Where the pane being moved goes.
    drop_box: Option<RectF>,
}

impl OverTerminal {
    pub(super) fn draw(&self, c: &mut dyn Canvas) {
        for &line in &self.separators {
            c.fill_rect(line, PANE_SEPARATOR);
        }
        for header in &self.headers {
            draw_pane_header(c, header);
        }
        if let Some(r) = self.drop_box {
            // The line is inside.
            let line = RectF {
                x: r.x + DROP_LINE / 2.0,
                y: r.y + DROP_LINE / 2.0,
                w: r.w - DROP_LINE,
                h: r.h - DROP_LINE,
            };
            c.stroke_round_rect(line, DROP_RADIUS, DROP_LINE, ACCENT);
        }
    }
}

/// `r` as the renderer's clip rectangle.
fn clip_rect(r: dolf_window::RectPx) -> dolf_render::RectPx {
    dolf_render::RectPx {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    }
}

impl Terminal {
    /// What goes around the panes of the active tab; `None` in a view.
    pub(super) fn over_terminal(&self) -> Option<OverTerminal> {
        let term = self.tabs.active().and_then(Tab::terminal)?;
        let layout = term.layout(self.chrome.terminal_rect());
        let lines = layout.separators.iter();
        Some(OverTerminal {
            separators: lines.map(|s| self.chrome.rect_to_dip(s.rect)).collect(),
            headers: self.pane_headers(),
            drop_box: self.drop_box(),
        })
    }

    pub(super) fn redraw(&mut self) -> Control {
        self.needs_frame = true;
        Control::Redraw
    }

    /// Renders the active tab's focused pane into its frame, with the IME composition (if any)
    /// drawn at the cursor on top.
    pub(super) fn render(&mut self) {
        if let Some(pane) = self.tabs.active().and_then(Tab::focused_pane_id) {
            self.render_pane(pane);
        }
    }

    /// Renders every pane of the active tab that is seen, which then has none of them left with
    /// output it has not shown.
    pub(super) fn render_visible(&mut self) {
        let panes = self
            .tabs
            .active()
            .and_then(Tab::terminal)
            .map_or_else(Vec::new, |t| t.visible().map(|p| p.id).collect());
        for pane in panes {
            self.render_pane(pane);
        }
    }

    /// Renders the pane `pane` of the active tab into its frame; the focused pane gets its IME
    /// composition (if any) drawn at the cursor on top.
    pub(super) fn render_pane(&mut self, pane: PaneId) {
        let Some(term) = self.tabs.active_mut().and_then(Tab::terminal_mut) else {
            return;
        };
        let focused = term.focused == pane;
        let Some(tab) = term.pane_mut(pane) else {
            return;
        };
        tab.dirty = false;
        let frame = tab.screen.frame_mut();
        let search = self.search.as_ref().filter(|bar| bar.pane == pane);
        let live_cursor = with_session(&self.shared, tab.session, |s| {
            s.with_terminal(|t| {
                t.render_into(frame);
                if let Some(bar) = search {
                    bar.highlight(t, frame);
                }
                let at = t.cursor();
                (at.row, at.col)
            })
        });
        if let Some(unread) = &mut tab.unread {
            unread.on_frame(frame, Instant::now());
        }
        if !focused {
            return;
        }
        let (Some(composition), Some(live_cursor)) = (&tab.composition, live_cursor) else {
            return;
        };
        // The shown cursor, or where the hidden one is.
        let at = frame.cursor.map_or(live_cursor, |c| (c.row, c.col));
        overlay_composition(frame, composition, at);
        if self.ime_anchor != Some(at) {
            self.ime_anchor = Some(at);
            self.ime_area_due = true;
        }
    }

    /// Moves the IME windows to the composition's cell, in client pixels.
    pub(super) fn place_ime(&self, window: &Window) {
        let (Some((row, col)), Some(cell)) = (self.ime_anchor, self.metrics()) else {
            return;
        };
        let origin = self.terminal_origin();
        let x = origin.0 + cell.width_px * f32::from(col);
        let y = origin.1 + cell.height_px * f32::from(row);
        // Client coordinates are far inside the `i32` range.
        #[allow(clippy::cast_possible_truncation)]
        let (x, y, h) = (
            x.round() as i32,
            y.round() as i32,
            cell.height_px.round() as i32,
        );
        window.set_ime_area(x, y, h);
    }

    /// `Redraw` while a frame is owed (some handler changed what is shown), else `Idle`.
    pub(super) fn pending_frame(&self) -> Control {
        if self.needs_frame {
            Control::Redraw
        } else {
            Control::Idle
        }
    }

    /// Handles a [`render`](RenderError) failure of the current graphics objects.
    pub(super) fn on_render_error(&mut self, err: &RenderError) {
        let lost = self.gfx.as_ref().is_some_and(|gfx| gfx.is_lost(err));
        if lost {
            warn!("graphics device lost; recreating");
            self.gfx = None;
        } else {
            warn!(error = %err, "render call failed");
        }
    }

    /// Recreates the graphics objects after a loss. Sessions are untouched.
    pub(super) fn recover(&mut self, window: &Window) -> Control {
        let size = window.client_size_px();
        if self.minimized || size.0 == 0 || size.1 == 0 {
            // Retried on the next resize (the swap chain cannot have a zero size).
            return Control::Idle;
        }
        self.recoveries += 1;
        match Gfx::new(window.hwnd(), size, &self.text, self.dpi) {
            Ok(gfx) => {
                info!(
                    attempt = self.recoveries,
                    warp = gfx.gpu.is_warp(),
                    "graphics recreated"
                );
                self.gfx = Some(gfx);
                // A new swap chain starts with its frame token available.
                self.frame_token = false;
                self.relayout(window, size);
                self.redraw()
            }
            Err(err) if self.recoveries >= MAX_GPU_RECOVERIES => {
                warn!(error = %err, "graphics recreation failed; giving up");
                self.fatal = Some(Fatal::Graphics(err));
                Control::Exit
            }
            Err(err) => {
                warn!(error = %err, attempt = self.recoveries, "graphics recreation failed");
                self.redraw()
            }
        }
    }

    /// Gives the `dolf-deadline` thread the next deadline (an agent's, the search bar's, the
    /// tooltip's or a project's), if it changed. After a wake the thread may have fired the one it
    /// had, so a pending one is given again.
    pub(super) fn sync_deadline(&mut self, woke: bool) {
        let now = Instant::now();
        let agents =
            agents::next_deadline(self.tabs.panes().map(|t| &t.agent), self.spinner_due(now));
        let next = [
            agents,
            self.search_due(now),
            self.tooltip.due(),
            self.projects.due(),
        ]
        .into_iter()
        .flatten()
        .min();
        if next != self.deadline_set || (woke && next.is_some()) {
            self.deadlines.set(next);
            self.deadline_set = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RenderError, draw_and_present, ui_layer_result};

    #[test]
    fn a_failed_ui_layer_still_presents_the_grid_unless_the_device_is_lost() {
        assert!(ui_layer_result(Ok(()), true, |_| unreachable!()).is_ok());
        // Not a device loss: the frame goes on, so the grid is presented.
        assert!(ui_layer_result(Err(RenderError::Hresult(0x8007_000E)), true, |_| false).is_ok());
        assert!(ui_layer_result(Err(RenderError::FontUnavailable), true, |_| false).is_ok());
        // A device loss still fails the frame, so the graphics are recreated.
        for grid in [true, false] {
            assert!(matches!(
                ui_layer_result(Err(RenderError::DeviceLost), grid, |_| true),
                Err(RenderError::DeviceLost)
            ));
            assert!(matches!(
                ui_layer_result(Err(RenderError::Hresult(0x887A_0005)), grid, |_| true),
                Err(RenderError::Hresult(0x887A_0005))
            ));
        }
    }

    #[test]
    fn a_failed_ui_layer_over_a_view_presents_nothing() {
        // A view has no grid: the back buffer holds nothing of this frame, so it is not
        // presented (the window keeps the last frame, and the next one draws again).
        assert!(ui_layer_result(Ok(()), false, |_| unreachable!()).is_ok());
        assert!(matches!(
            ui_layer_result(Err(RenderError::Hresult(0x8007_000E)), false, |_| false),
            Err(RenderError::Hresult(0x8007_000E))
        ));
        assert!(matches!(
            ui_layer_result(Err(RenderError::FontUnavailable), false, |_| false),
            Err(RenderError::FontUnavailable)
        ));
    }

    #[test]
    fn a_presented_frame_gives_the_token_back() {
        let mut token = true;
        let r: Result<(), ()> = draw_and_present(&mut token, &mut (), |()| Ok(()), |()| Ok(()));
        assert_eq!(r, Ok(()));
        assert!(!token);
    }

    #[test]
    fn a_failed_draw_keeps_the_token() {
        let mut token = true;
        let mut presented = false;
        let r = draw_and_present(
            &mut token,
            &mut presented,
            |_| Err("draw"),
            |p| {
                *p = true;
                Ok(())
            },
        );
        assert_eq!(r, Err("draw"));
        assert!(!presented);
        assert!(token, "nothing was presented, so the token is still held");
    }

    #[test]
    fn a_failed_present_keeps_the_token() {
        // A Present that fails (and is not a device loss, so the swap chain is kept) may not
        // have given the token back; the next frame must not wait for a signal that may never
        // come.
        let mut token = true;
        let r = draw_and_present(&mut token, &mut (), |()| Ok(()), |()| Err("present"));
        assert_eq!(r, Err("present"));
        assert!(token, "the next frame would wait on the waitable");
    }
}
