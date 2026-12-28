//! The text fields of the window (the search bar, the sidebar's search and New session's prompt):
//! which one gets the keys, and what they do there.
//!
//! - this module has the focus and what belongs to the sidebar's search;
//! - `keys` routes the keys, the text, the clipboard and the IME;
//! - `pointer` routes the presses and the drags;
//! - `frame` gives the frame what it draws of them, and keeps where it was drawn.
//!
//! Without a field the keys go where they always did: the focused pane's session or the view.
//!
//! Security rule S27: what is typed in a field never reaches a session, a file or the log.
//! Clicks go through the focus gate of S20.

mod frame;
mod keys;
mod pointer;
#[cfg(debug_assertions)]
mod probe;

use dolf_ui::{FieldLayout, RowFilter, StatusFilter, TextField};
use dolf_window::{Control, RectPx};

use super::agents::Activity;
use super::input::KeyTarget;
use super::tabs::Tab;
use super::{Terminal, chrome, views};

pub(crate) use frame::{Laid, Overlay};

/// Most characters of the sidebar's search and of the prompt.
const MAX_FILTER_CHARS: usize = 100;
pub(crate) const MAX_PROMPT_CHARS: usize = 4000;

/// What gets the keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Focus {
    /// The active tab: its focused pane, or its view.
    #[default]
    Content,
    /// The search bar.
    Search,
    /// The sidebar's search.
    Sidebar,
}

/// A text field of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldId {
    Search,
    Sidebar,
    /// New session's prompt, in the active tab.
    Prompt,
}

/// The state of the fields that no pane or tab owns.
#[derive(Debug)]
pub(crate) struct Fields {
    focus: Focus,
    /// The text that filters the sidebar, and the field as last drawn.
    sidebar: TextField,
    sidebar_laid: Option<FieldLayout>,
    status: StatusFilter,
    /// The field pressed with the left button, until it is released.
    drag: Option<FieldId>,
    /// Where the IME's windows were put for the field that composes, in client pixels.
    ime_at: Option<(i32, i32, i32)>,
}

impl Default for Fields {
    fn default() -> Fields {
        Fields {
            focus: Focus::Content,
            sidebar: TextField::single_line(MAX_FILTER_CHARS),
            sidebar_laid: None,
            status: StatusFilter::All,
            drag: None,
            ime_at: None,
        }
    }
}

impl Terminal {
    /// The field that gets the keys, if any.
    pub(super) fn focused_field(&self) -> Option<FieldId> {
        match self.fields.focus {
            Focus::Search if self.search.is_some() => Some(FieldId::Search),
            Focus::Sidebar if self.chrome.sidebar_open => Some(FieldId::Sidebar),
            _ => {
                let view = self.tabs.active().and_then(Tab::new_session)?;
                view.prompt_focused.then_some(FieldId::Prompt)
            }
        }
    }

    /// What gets the keys: that field, or the focused pane or the view of the active tab.
    pub(super) fn key_target(&self) -> Option<KeyTarget> {
        let tab = self.tabs.active()?;
        Some(match self.focused_field() {
            Some(FieldId::Search) => KeyTarget::Search(self.search.as_ref()?.pane),
            Some(FieldId::Sidebar) => KeyTarget::Sidebar,
            Some(FieldId::Prompt) => KeyTarget::Prompt(tab.id),
            None => tab
                .focused_pane_id()
                .map_or(KeyTarget::View(tab.id), KeyTarget::Pane),
        })
    }

    /// The field `id` and its layout in the last frame; `None` if it is not there.
    fn field_mut(&mut self, id: FieldId) -> Option<(&mut TextField, Option<&FieldLayout>)> {
        match id {
            FieldId::Search => self
                .search
                .as_mut()
                .map(|bar| (&mut bar.field, bar.laid.as_ref())),
            FieldId::Sidebar => Some((&mut self.fields.sidebar, self.fields.sidebar_laid.as_ref())),
            FieldId::Prompt => self
                .tabs
                .active_mut()
                .and_then(Tab::new_session_mut)
                .map(|view| (&mut view.prompt, view.prompt_laid.as_ref())),
        }
    }

    /// Gives the keys to `focus`. What the IME composes in the field or the pane left is
    /// dropped; in the field, also when the focus stays (another prompt may be shown next).
    pub(super) fn set_focus(&mut self, focus: Focus) {
        self.cancel_field_press();
        self.end_field_composition();
        if self.fields.focus == focus {
            return;
        }
        if self.clear_composition() {
            self.render();
        }
        self.fields.focus = focus;
        self.needs_frame = true;
    }

    /// Whether the pane or the view of the active tab gets the keys (and not a field over it).
    pub(super) fn content_focused(&self) -> bool {
        !matches!(
            self.focused_field(),
            Some(FieldId::Search | FieldId::Sidebar)
        )
    }

    /// Which rows the sidebar shows now.
    pub(super) fn row_filter(&self) -> RowFilter {
        RowFilter::new(self.fields.sidebar.text(), self.fields.status)
    }

    /// A click on a segment of the sidebar's status control.
    pub(super) fn set_status_filter(&mut self, status: StatusFilter) -> Control {
        self.fields.status = status;
        self.redraw()
    }

    /// Whether a row of the sidebar shows a working agent, whose spinner moves.
    pub(super) fn working_shown(&self) -> bool {
        let mut working = self
            .tabs
            .panes()
            .filter(|p| p.agent.activity() == Activity::Working)
            .peekable();
        if !self.chrome.sidebar_open || working.peek().is_none() {
            return false;
        }
        let filter = self.row_filter();
        working.any(|p| {
            let logo = chrome::agent_logo(p.agent.agent());
            filter.shows_working(views::pane_label(p), logo, &p.folder)
        })
    }

    /// The fields and the controls drawn over the panes, for the window's cursor: the fields
    /// outside a terminal, and the bar over one.
    pub(super) fn field_regions(&self, regions: &mut dolf_window::ChromeRegions) {
        if let Some(bar) = self.search_layout() {
            regions.over_text.push(self.to_px(bar.bar));
            regions.text_fields.push(self.to_px(bar.field));
        }
        if self.tabs.active().and_then(Tab::new_session).is_some() {
            let prompt = dolf_ui::NewSessionLayout::prompt_in(self.chrome.layout().pane);
            regions.text_fields.push(self.to_px(prompt));
        }
    }

    /// Pixels per DIP.
    #[allow(clippy::cast_precision_loss)] // a DPI
    pub(super) fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    /// `r` (DIPs) in client pixels.
    fn to_px(&self, r: dolf_render::RectF) -> RectPx {
        #[allow(clippy::cast_possible_truncation)] // far inside the `i32` range
        let px = |v: f32| (v * self.scale()).round() as i32;
        let (x, y) = (px(r.x), px(r.y));
        RectPx {
            x,
            y,
            w: px(r.x + r.w) - x,
            h: px(r.y + r.h) - y,
        }
    }
}
