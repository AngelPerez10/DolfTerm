//! The pointer over the headers of the panes (E17). Nothing of it reaches their applications.

use dolf_ui::{HeaderButton, HeaderPart, PaneId};
use dolf_window::{Control, MouseButton, Window, WindowEvent};
use tracing::debug;

use super::pane_drag::PaneDrag;
use super::pointer::Under;
use crate::app::tooltip::TipTarget;
use crate::app::{Terminal, merge};
use crate::host::chrome_click_accepted;

/// Which header the pointer is over, and what is held of one.
#[derive(Debug, Default)]
pub(in crate::app) struct HeaderPointer {
    hover: Option<(PaneId, HeaderPart)>,
    /// Pressed with the left button, until it is released.
    pressed: Option<(PaneId, HeaderButton)>,
    /// Where the pointer is, in client pixels, while it holds nothing: another header may come
    /// under it without a move.
    at: Option<(i32, i32)>,
    /// The button that acted last, and where, until the pointer is seen away from there. The panes
    /// are others by then: what came under it is not what the next click is for.
    acted: Option<((i32, i32), (PaneId, HeaderButton))>,
    /// The pane whose header is held by its free part, maybe to move it.
    pub(super) drag: Option<PaneDrag>,
}

impl HeaderPointer {
    /// What of the header of the pane `pane` is under the pointer.
    pub(in crate::app) fn over(&self, pane: PaneId) -> Option<HeaderPart> {
        self.hover.filter(|(of, _)| *of == pane).map(|(_, p)| p)
    }

    pub(super) fn is_pressed(&self) -> bool {
        self.pressed.is_some()
    }

    /// `true` if it changed.
    fn set_hover(&mut self, hover: Option<(PaneId, HeaderPart)>) -> bool {
        // Held, only its own button lights up.
        let hover = match (hover, self.pressed) {
            (Some((pane, HeaderPart::Button(b))), Some(held)) if held != (pane, b) => {
                Some((pane, HeaderPart::Free))
            }
            (hover, _) => hover,
        };
        std::mem::replace(&mut self.hover, hover) != hover
    }

    /// The pointer left the client area; a button that is held still is. `true` if it was over a
    /// header.
    pub(in crate::app) fn leave(&mut self) -> bool {
        self.at = None;
        self.hover.take().is_some()
    }

    /// The press was cancelled: its release acts on nothing.
    pub(in crate::app) fn cancel(&mut self) -> bool {
        self.pressed = None;
        self.leave()
    }
}

impl Terminal {
    /// What of the header of the pane `pane` a click at `at` is for. Nothing if it is a button that
    /// came under a pointer that has not moved since it clicked another: a second click on
    /// “Split down” would close the pane.
    fn live_part(&self, pane: PaneId, at: (i32, i32)) -> Option<HeaderPart> {
        let part = self.header_part(pane, at)?;
        match (part, self.header.acted) {
            (HeaderPart::Button(button), Some((from, acted)))
                if acted != (pane, button) && !self.is_far(from, at) =>
            {
                None
            }
            _ => Some(part),
        }
    }

    /// The part of a header `under` the pointer at `at`.
    fn over_header(&self, under: Option<Under>, at: (i32, i32)) -> Option<(PaneId, HeaderPart)> {
        let Some(Under::Header(pane)) = under else {
            return None;
        };
        self.live_part(pane, at).map(|part| (pane, part))
    }

    /// The pointer moved to `at`, over `under`; `free` is whether it holds nothing.
    pub(super) fn header_move(&mut self, under: Option<Under>, at: (i32, i32), free: bool) {
        self.header.at = free.then_some(at);
        if (self.header.acted).is_some_and(|(from, _)| self.is_far(from, at)) {
            self.header.acted = None;
        }
        let hover = self.over_header(under, at);
        self.needs_frame |= self.header.set_hover(hover);
    }

    /// The pointer holds nothing any more, at `at`.
    pub(super) fn header_at(&mut self, at: (i32, i32)) {
        self.header.at = Some(at);
    }

    /// The panes were laid out again under a pointer that may not have moved.
    pub(in crate::app) fn header_relaid(&mut self) {
        let Some(at) = self.header.at else {
            return;
        };
        let hover = self.over_header(self.under(at.0, at.1), at);
        self.needs_frame |= self.header.set_hover(hover);
    }

    /// A pointer event over the header of the pane `pane`, with no button held: a press gives that
    /// pane the focus and may start its drag, or holds one of its buttons, which acts when it is
    /// released. The other buttons of the mouse and the wheel do nothing.
    pub(super) fn header_pointer(
        &mut self,
        window: &Window,
        event: &WindowEvent,
        pane: PaneId,
        at: (i32, i32),
    ) -> Control {
        let part = self.live_part(pane, at);
        match *event {
            WindowEvent::MouseMove { .. } => {
                self.needs_frame |= self.chrome.on_move(true, None).redraw;
                let tip = match part {
                    Some(HeaderPart::Button(button)) => Some(TipTarget::Header(pane, button)),
                    _ => None,
                };
                self.tooltip_move(tip, at);
            }
            WindowEvent::MouseDown {
                button: MouseButton::Left,
                ..
            } => {
                // Security rule S20: only a click posted to a background window arrives without
                // the focus.
                if !chrome_click_accepted(self.focused) {
                    debug!("pane header click ignored: window not focused");
                    return self.pending_frame();
                }
                match part {
                    Some(HeaderPart::Button(button)) => {
                        self.header.pressed = Some((pane, button));
                    }
                    Some(HeaderPart::Free) => {
                        let control = self.switch_pane(window, pane);
                        self.press_header(pane, at);
                        return merge(control, self.pending_frame());
                    }
                    None => debug!("pane header click ignored: the pointer has not moved"),
                }
            }
            _ => {}
        }
        self.pending_frame()
    }

    /// A pointer event while a button of a header is held: it acts if it is released over it.
    pub(super) fn header_held(
        &mut self,
        window: &Window,
        event: &WindowEvent,
        at: (i32, i32),
    ) -> Control {
        let hover = self.over_header(self.under(at.0, at.1), at);
        self.needs_frame |= self.header.set_hover(hover);
        if let WindowEvent::MouseUp {
            button: MouseButton::Left,
            ..
        } = event
            && let Some((pane, button)) = self.header.pressed.take()
        {
            self.header.at = Some(at);
            self.needs_frame |= self.header.set_hover(hover);
            if hover == Some((pane, HeaderPart::Button(button))) {
                // Security rule S20, as when it was pressed.
                if chrome_click_accepted(self.focused) {
                    self.header.acted = Some((at, (pane, button)));
                    return self.run_header_button(window, pane, button);
                }
                debug!("pane header click ignored: window not focused");
            }
        }
        self.pending_frame()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLOSE: HeaderPart = HeaderPart::Button(HeaderButton::Close);
    const SPLIT: HeaderPart = HeaderPart::Button(HeaderButton::SplitRight);

    #[test]
    fn it_redraws_only_when_the_hover_changes() {
        let (a, b) = (PaneId(1), PaneId(2));
        let mut p = HeaderPointer::default();
        assert!(!p.set_hover(None));
        assert!(p.set_hover(Some((a, CLOSE))));
        for _ in 0..20 {
            assert!(!p.set_hover(Some((a, CLOSE))));
        }
        assert_eq!((p.over(a), p.over(b)), (Some(CLOSE), None));
        assert!(p.set_hover(Some((b, CLOSE))));
        assert!(p.leave() && !p.leave());
    }

    #[test]
    fn a_held_button_is_the_only_one_that_lights_up() {
        let (a, b) = (PaneId(1), PaneId(2));
        let mut p = HeaderPointer {
            pressed: Some((a, HeaderButton::Close)),
            ..HeaderPointer::default()
        };
        p.set_hover(Some((a, CLOSE)));
        assert_eq!(p.over(a), Some(CLOSE));
        // Its header still shows its buttons.
        p.set_hover(Some((a, SPLIT)));
        assert_eq!(p.over(a), Some(HeaderPart::Free));
        // The same button of another pane is another one.
        p.set_hover(Some((b, CLOSE)));
        assert_eq!(p.over(b), Some(HeaderPart::Free));
        // Out of the window it is still held, until the capture is lost.
        assert!(p.leave() && p.is_pressed());
        assert!(!p.cancel() && !p.is_pressed());
    }
}
