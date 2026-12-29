//! What a frame draws of the fields and over the panes (the search bar and the tooltip), and
//! where it drew them, kept for the pointer and the IME.

use std::sync::Arc;

use dolf_render::{Canvas, LogoId, RectF};
use dolf_ui::chrome::sidebar::quota::PaneUsage;
use dolf_ui::chrome::sidebar::quota::{Meters, draw_meters};
use dolf_ui::{
    ChromeLayout, ChromeState, FieldLayout, FieldView, SearchBarLayout, SearchBarView, TextField,
    draw_search_bar, draw_sidebar, draw_title_bar, draw_tooltip,
};
use dolf_window::Window;

use super::{FieldId, Fields};
use crate::app::Terminal;
use crate::app::search::SearchBar;
use crate::app::tabs::Tab;
use crate::app::tooltip::Tip;

/// What is drawn over the panes and which field shows its caret, taken before the frame.
#[derive(Debug)]
pub(crate) struct Overlay {
    /// The focused pane shows the cursor of a focused one: the window has the focus, and no field
    /// over the pane does.
    pub(crate) pane_focused: bool,
    /// The field with the focus, while the window has it too.
    focused: Option<FieldId>,
    /// The bar's place and its count.
    bar: Option<(SearchBarLayout, String)>,
    tip: Option<Tip>,
    meters: Arc<Meters>,
    meter_hover: Option<LogoId>,
    strips: Vec<(RectF, PaneUsage)>,
    now: i64,
}

/// The fields as a frame drew them.
#[derive(Debug, Default)]
pub(crate) struct Laid {
    pub(crate) search: Option<FieldLayout>,
    pub(crate) sidebar: Option<FieldLayout>,
    pub(crate) prompt: Option<FieldLayout>,
}

impl Overlay {
    /// The field `id` as the frame draws it.
    pub(crate) fn view<'a>(
        &self,
        id: FieldId,
        field: &'a TextField,
        last: Option<&'a FieldLayout>,
    ) -> FieldView<'a> {
        FieldView {
            field,
            last,
            focused: self.focused == Some(id),
        }
    }

    /// Draws what goes over the panes or the view: the search bar, the chrome and the tooltip.
    /// The fields drawn are kept in `laid`.
    pub(crate) fn draw(
        &self,
        c: &mut dyn Canvas,
        layout: &ChromeLayout,
        state: &ChromeState,
        fields: &Fields,
        search: Option<&SearchBar>,
        laid: &mut Laid,
    ) {
        for &(area, kind) in &self.strips {
            kind.draw(c, area, &self.meters, self.now);
        }
        laid.search = self
            .bar(search)
            .map(|(layout, view)| draw_search_bar(c, layout, &view));
        draw_title_bar(c, layout, state);
        if state.sidebar_open {
            laid.sidebar = draw_sidebar(c, layout, state, &self.sidebar_search(fields));
            draw_meters(
                c,
                layout,
                &state.sidebar.agents,
                &self.meters,
                self.meter_hover,
                self.now,
            );
        }
        if let Some(tip) = &self.tip {
            draw_tooltip(c, layout.client, tip.anchor, tip.name, tip.detail);
        }
    }

    /// The search bar as the frame draws it, if it is open.
    pub(crate) fn bar<'a>(
        &'a self,
        search: Option<&'a SearchBar>,
    ) -> Option<(&'a SearchBarLayout, SearchBarView<'a>)> {
        let ((layout, count), bar) = self.bar.as_ref().zip(search)?;
        let view = SearchBarView {
            field: self.view(FieldId::Search, &bar.field, bar.laid.as_ref()),
            count,
            found: bar.matches.position().1 > 0,
            hover: bar.hover,
            pressed: bar.pressed,
        };
        Some((layout, view))
    }

    /// The search box of the sidebar as the frame draws it.
    pub(crate) fn sidebar_search<'a>(&self, fields: &'a Fields) -> FieldView<'a> {
        let last = fields.sidebar_laid.as_ref();
        self.view(FieldId::Sidebar, &fields.sidebar, last)
    }
}

impl Terminal {
    pub(in crate::app) fn overlay(&self) -> Overlay {
        let count = |bar: &SearchBar| bar.matches.label();
        Overlay {
            pane_focused: self.focused && self.content_focused(),
            focused: self.focused_field().filter(|_| self.focused),
            bar: self.search_layout().zip(self.search.as_ref().map(count)),
            tip: self.tip(),
            meters: Arc::clone(&self.usage.meters),
            meter_hover: self.tooltip.meter(),
            now: crate::app::usage::now_seconds(),
            strips: self
                .tabs
                .active()
                .into_iter()
                .flat_map(Tab::panes)
                .filter_map(|p| {
                    p.usage_strip
                        .map(|(r, kind)| (self.chrome.rect_to_dip(r), kind))
                })
                .collect(),
        }
    }

    /// Keeps where the frame drew the fields, and moves the IME's windows to the caret of the one
    /// that composes.
    pub(in crate::app) fn keep_laid(&mut self, window: &Window, laid: Laid) {
        if let Some(bar) = self.search.as_mut() {
            bar.laid = laid.search;
        }
        self.fields.sidebar_laid = laid.sidebar;
        if let Some(view) = self.tabs.active_mut().and_then(Tab::new_session_mut) {
            view.prompt_laid = laid.prompt;
        }
        let composing = self
            .focused_field()
            .and_then(|id| self.field_mut(id))
            .and_then(|(field, laid)| field.composition().and(laid))
            .map(FieldLayout::caret_rect);
        let at = composing.map(|caret| {
            let r = self.to_px(caret);
            (r.x, r.y, r.h)
        });
        if let Some((x, y, h)) = at
            && self.fields.ime_at != at
        {
            window.set_ime_area(x, y, h);
        }
        self.fields.ime_at = at;
    }
}
