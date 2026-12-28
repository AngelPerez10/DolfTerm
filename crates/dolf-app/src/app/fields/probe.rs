//! The test commands of the fields and the tooltips (debug builds with `--test-host-dir` only),
//! for the end-to-end tests: 13 writes their state and 14 rests the pointer on `+`.

use dolf_ui::ChromeHit;
use dolf_window::Control;
use tracing::debug;

use super::FieldId;
use crate::app::Terminal;
use crate::app::tabs::Tab;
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
            "focus={focus} search={} pattern={} current={current} matches={matches} offset={} \
             sidebar={} rows={} prompt={} tip={}\n",
            u8::from(bar.is_some()),
            bar.map_or(0, |b| b.field.text().chars().count()),
            self.with_terminal(|t| t.display_offset()).unwrap_or(0),
            self.fields.sidebar.text().chars().count(),
            self.chrome_state().sidebar.rows.len(),
            prompt.map_or(0, |v| v.prompt.text().chars().count()),
            u8::from(self.tip().is_some()),
        );
        // Written whole, then renamed, so a reader never sees half of it.
        let tmp = dir.join("fields.txt.tmp");
        let written =
            std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, dir.join("fields.txt")));
        if let Err(err) = written {
            debug!(kind = ?err.kind(), "fields not written");
        }
    }
}
