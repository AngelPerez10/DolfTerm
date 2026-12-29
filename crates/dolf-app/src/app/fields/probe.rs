//! The test commands of the fields and the tooltips (debug builds with `--test-host-dir` only),
//! for the end-to-end tests: 13 writes their state and 14 rests the pointer on `+`.

use dolf_ui::ChromeHit;
use dolf_window::Control;

use super::FieldId;
use crate::app::Terminal;
use crate::app::search::SearchBar;
use crate::app::tabs::Tab;
use crate::app::test_host::answer;
use crate::app::tooltip::TipTarget;

impl Terminal {
    pub(in crate::app) fn on_field_test_command(&mut self, code: u32) -> Control {
        match code {
            13 => self.dump_fields(),
            // A posted move does not do: Windows answers it with a `WM_MOUSELEAVE`, since the
            // real pointer is elsewhere.
            14 => {
                self.tooltip_move(None, (0, 0));
                self.tooltip_move(Some(TipTarget::Chrome(ChromeHit::NewTab)), (0, 0));
            }
            _ => {}
        }
        self.pending_frame()
    }

    /// Dispatch a pointer move inside the app. Posting `WM_MOUSEMOVE` to a hidden
    /// test window immediately triggers `WM_MOUSELEAVE` at the physical cursor.
    pub(in crate::app) fn rest_on_footer(
        &mut self,
        window: &dolf_window::Window,
        code: u32,
    ) -> Control {
        let Some(parts) = self.chrome.layout().sidebar_parts else {
            return Control::Idle;
        };
        let at = self.to_px(dolf_render::RectF {
            x: parts.list.x + if code == 16 { 20.0 } else { 53.0 },
            y: parts.footer_y + if code == 18 { 51.0 } else { 21.0 },
            w: 1.0,
            h: 1.0,
        });
        self.on_pointer(
            window,
            &dolf_window::WindowEvent::MouseMove {
                x: at.x,
                y: at.y,
                mods: dolf_window::KeyMods::default(),
                buttons: dolf_window::MouseButtons::default(),
            },
        )
    }

    /// Writes one line of `name=value` pairs to `fields.txt` in the test host's folder: lengths
    /// and counts, never the text (S27).
    fn dump_fields(&self) {
        let Some(dir) = &self.rows_dir else {
            return;
        };
        let focus = match self.focused_field() {
            None => "none",
            Some(FieldId::Search) => "search",
            Some(FieldId::Sidebar) => "sidebar",
            Some(FieldId::Prompt) => "prompt",
        };
        let bar = self.search.as_ref();
        let (current, matches) = bar.map_or((0, 0), |b| b.matches.position());
        let prompt = self.tabs.active().and_then(Tab::new_session);
        let text = format!(
            "focus={focus} search={} pattern={} searching={} current={current} matches={matches} offset={} \
             sidebar={} rows={} prompt={} tip={} access={}\n",
            u8::from(bar.is_some()),
            bar.map_or(0, |b| b.field.text().chars().count()),
            u8::from(bar.is_some_and(SearchBar::is_searching)),
            self.with_terminal(|t| t.display_offset()).unwrap_or(0),
            self.fields.sidebar.text().chars().count(),
            self.chrome_state().sidebar.rows.len(),
            prompt.map_or(0, |v| v.prompt.text().chars().count()),
            u8::from(self.tip().is_some()),
            self.access_builds.get(),
        );
        answer(dir, "fields.txt", &text);
    }
}
