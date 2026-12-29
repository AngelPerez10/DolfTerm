//! The pointer over the text fields: a press puts the caret and gives them the keys, and a drag
//! selects.

use dolf_ui::NewSessionHit;
use dolf_window::{Control, MouseButton, Window, WindowEvent};
use tracing::debug;

use super::{FieldId, Focus};
use crate::app::Terminal;
use crate::app::tabs::Tab;
use crate::host::chrome_click_accepted;

impl Terminal {
    /// A pointer event at `at` (client pixels), before the chrome and the panes: `None` if it is
    /// neither a field's nor the search bar's.
    pub(in crate::app) fn on_field_pointer(
        &mut self,
        window: &Window,
        event: &WindowEvent,
        at: (i32, i32),
    ) -> Option<Control> {
        let p = self.chrome.to_dip(at.0, at.1);
        if let Some(id) = self.fields.drag {
            return Some(self.drag_field(event, id, p));
        }
        // A button held by a pane or by the chrome keeps every event.
        if !self.chrome.is_free() {
            return None;
        }
        if let Some(control) = self.search_pointer(window, event, p) {
            return Some(control);
        }
        let WindowEvent::MouseDown {
            button,
            mods,
            clicks,
            ..
        } = *event
        else {
            return None;
        };
        let id = self.field_at(p).filter(|_| button == MouseButton::Left);
        // Security rule S20: only a click posted to a background window arrives without the
        // focus.
        if !chrome_click_accepted(self.focused) {
            return id.map(|_| {
                debug!("field click ignored: window not focused");
                self.pending_frame()
            });
        }
        let Some(id) = id else {
            if self.chrome.in_content(at.0, at.1) {
                self.press_content(p);
            }
            return None;
        };
        self.focus_field(id);
        self.press_field(id, p, clicks, mods.shift);
        Some(self.redraw())
    }

    /// Gives the keys to the field `id`.
    pub(in crate::app) fn focus_field(&mut self, id: FieldId) {
        match id {
            FieldId::Sidebar => self.set_focus(Focus::Sidebar),
            FieldId::Search => self.set_focus(Focus::Search),
            FieldId::Prompt => {
                self.set_focus(Focus::Content);
                if let Some(view) = self.tabs.active_mut().and_then(Tab::new_session_mut) {
                    self.needs_frame |= !std::mem::replace(&mut view.prompt_focused, true);
                }
            }
        }
    }

    /// A press in the pane area, on no field: the keys are the pane's or the view's again. The
    /// free space of New session also takes them from the prompt.
    fn press_content(&mut self, p: (f32, f32)) {
        let view = self.tabs.active().and_then(Tab::new_session);
        if !self.press_view(view.and_then(|view| view.hit(p))) {
            return;
        }
        let view = self.tabs.active().and_then(Tab::new_session);
        if view.is_some_and(|v| v.menu.is_none() && v.hit(p).is_none()) {
            self.leave_prompt();
        }
    }

    /// Gives the keys to the content for a press on `hit` of New session. Not if it is the button
    /// that sends the prompt while the input method composes: what it has would be lost, and the
    /// rest sent.
    pub(in crate::app) fn press_view(&mut self, hit: Option<NewSessionHit>) -> bool {
        let view = self.tabs.active().and_then(Tab::new_session);
        let taken = !view.is_some_and(|view| view.is_composing_on(hit));
        if taken {
            self.set_focus(Focus::Content);
        }
        taken
    }

    /// The sidebar's search or the prompt under `p` (the bar's field is `search_pointer`'s).
    /// With a menu open, a press on the prompt only closes the menu.
    fn field_at(&self, p: (f32, f32)) -> Option<FieldId> {
        let parts = self.chrome.layout().sidebar_parts;
        if parts.is_some_and(|parts| parts.search.contains(p)) {
            return Some(FieldId::Sidebar);
        }
        let view = self.tabs.active().and_then(Tab::new_session)?;
        let on_prompt = view.menu.is_none() && view.hit(p) == Some(NewSessionHit::Prompt);
        on_prompt.then_some(FieldId::Prompt)
    }

    /// The left button went down on the field `id` at `p`: the caret goes there.
    pub(in crate::app) fn press_field(
        &mut self,
        id: FieldId,
        p: (f32, f32),
        clicks: u8,
        shift: bool,
    ) {
        if let Some((field, Some(laid))) = self.field_mut(id) {
            field.on_down(p, clicks, shift, laid);
            self.fields.drag = Some(id);
        }
    }

    /// An event while the left button is held since a press in the field `id`: it selects, even
    /// outside the field, until the button is released.
    fn drag_field(&mut self, event: &WindowEvent, id: FieldId, p: (f32, f32)) -> Control {
        match *event {
            WindowEvent::MouseMove { .. } => {
                let moved = self
                    .field_mut(id)
                    .is_some_and(|(field, laid)| laid.is_some_and(|laid| field.on_drag(p, laid)));
                self.needs_frame |= moved;
            }
            WindowEvent::MouseUp {
                button: MouseButton::Left,
                ..
            } => self.cancel_field_press(),
            _ => {}
        }
        self.pending_frame()
    }

    /// The press on a field or on a button of the search bar ended, or was cancelled.
    pub(in crate::app) fn cancel_field_press(&mut self) {
        if let Some(id) = self.fields.drag.take()
            && let Some((field, _)) = self.field_mut(id)
        {
            field.end_drag();
        }
        if let Some(bar) = self.search.as_mut() {
            self.needs_frame |= bar.pressed.take().is_some();
        }
    }

    /// The pointer left the window: nothing of the search bar is under it.
    pub(in crate::app) fn leave_bar(&mut self) {
        if let Some(bar) = self.search.as_mut() {
            self.needs_frame |= bar.hover.take().is_some();
        }
    }
}
