//! Commands of the test host (debug builds only).

#[cfg(debug_assertions)]
use std::{fs, path::Path, thread, time::Duration};

use dolf_ui::{Command, FocusDir, SplitDir};
use dolf_window::{Control, Window};
use tracing::debug;

use super::Terminal;
use super::fields::Focus;

/// Writes `text` to `name` in the test host's folder `dir`: whole and then renamed, so a reader
/// never sees half of it. Another program (an antivirus, say) may have the last one open for a
/// moment, so it is tried for a while; the test that waits for it fails if it never works.
#[cfg(debug_assertions)]
pub(super) fn answer(dir: &Path, name: &str, text: &str) {
    let whole = dir.join(format!("{name}.tmp"));
    let write = || fs::write(&whole, text).and_then(|()| fs::rename(&whole, dir.join(name)));
    for _ in 0..50 {
        let Err(err) = write() else {
            return;
        };
        debug!(code = err.raw_os_error(), "answer for a test not written");
        thread::sleep(Duration::from_millis(10));
    }
}

impl Terminal {
    /// Test command 5 (debug builds with `--test-host-dir` only): writes the sidebar rows to
    /// `rows.txt` in the test host's folder, one `tab=<i> logo=<agent index|terminal>
    /// status=<idle|working|done|waiting> pane=<id> focused=<0|1> cols=<n> rows=<n> rect=<x>,<y>,<w>,<h>
    /// drag=<0|1>` line each (the pane's grid and its rectangle in client pixels, and whether a
    /// separator drag is active in the window; no titles or folders).
    #[cfg(debug_assertions)]
    fn dump_rows(&self) {
        use std::fmt::Write as _;
        use std::time::Instant;

        use dolf_ui::{AGENTS, RowStatus};

        use super::chrome;
        use super::tabs::Tab;
        let Some(dir) = &self.rows_dir else {
            return;
        };
        let mut text = String::new();
        for row in chrome::session_rows(&self.tabs, Instant::now(), 0) {
            let logo = AGENTS
                .iter()
                .position(|&(_, logo)| logo == row.logo)
                .map_or_else(|| "terminal".to_owned(), |i| i.to_string());
            let status = match row.status {
                RowStatus::None => "idle",
                RowStatus::Working { .. } => "working",
                RowStatus::Done => "done",
                RowStatus::Waiting => "waiting",
            };
            let pane = self
                .tabs
                .iter()
                .nth(row.tab)
                .and_then(Tab::terminal)
                .and_then(|t| t.pane(row.pane));
            let (grid, r) = pane.map_or((self.spawn_grid, dolf_window::RectPx::default()), |p| {
                (p.screen.grid(), p.rect)
            });
            let _ = writeln!(
                text,
                "tab={} logo={logo} status={status} pane={} focused={} cols={} rows={} rect={},{},{},{} drag={}",
                row.tab,
                row.pane.0,
                u8::from(row.focused),
                grid.cols,
                grid.rows,
                r.x,
                r.y,
                r.w,
                r.h,
                u8::from(self.separator_drag.is_some())
            );
        }
        answer(dir, "rows.txt", &text);
    }

    /// A tab command from a shortcut or the test hook.
    pub(super) fn run_tab_command(&mut self, window: &Window, command: Command) -> Control {
        // The keys go to what the command shows, not to a field over it.
        self.set_focus(Focus::Content);
        match command {
            Command::NewTab => self.open_new_session(window),
            // The focused pane; a tab's last pane closes the tab (E12).
            Command::CloseTab => self.close_focused_pane(window),
            Command::NextTab => self.cycle_tab(window, true),
            Command::PrevTab => self.cycle_tab(window, false),
            Command::SplitAuto => self.split_pane(window, None, None),
            Command::SplitDown => self.split_pane(window, None, Some(SplitDir::Down)),
            Command::SplitRight => self.split_pane(window, None, Some(SplitDir::Right)),
            Command::FocusPane(dir) => self.move_focus(window, dir),
            Command::ToggleMaximize => self.toggle_maximize(window, None),
            Command::Copy | Command::Paste | Command::Scroll(_) | Command::Find => Control::Idle,
        }
    }

    /// `"DolfTerm.TestCommand"` (debug builds with `--test-host-dir` only): wParam 1 =
    /// `NewTab` (the New session view, like `Ctrl+Shift+T`), 2 = `CloseTab`, 3 = `NextTab`,
    /// 4 = `PrevTab`, 5 = write the sidebar rows to the test host's folder (debug builds only,
    /// `Terminal::dump_rows`), 6 = `SplitRight`, 7 = `SplitDown`, 8 to 11 = `FocusPane` left,
    /// right, up and down, 12 = `Find`, 13 and 14 = the text fields' (debug builds only,
    /// `Terminal::on_field_test_command`), 15 = write what is known of the project (debug builds
    /// only, `Terminal::dump_project`), 16 to 18 = rest on either footer logo or leave the row,
    /// 19 = `ToggleMaximize`.
    pub(super) fn on_test_command(&mut self, window: &Window, code: u32) -> Control {
        if !self.test_commands {
            return Control::Idle;
        }
        let command = match code {
            1 => Command::NewTab,
            2 => Command::CloseTab,
            3 => Command::NextTab,
            4 => Command::PrevTab,
            #[cfg(debug_assertions)]
            5 => {
                self.dump_rows();
                return Control::Idle;
            }
            6 => Command::SplitRight,
            7 => Command::SplitDown,
            8 => Command::FocusPane(FocusDir::Left),
            9 => Command::FocusPane(FocusDir::Right),
            10 => Command::FocusPane(FocusDir::Up),
            11 => Command::FocusPane(FocusDir::Down),
            12 => return self.open_search(window),
            19 => Command::ToggleMaximize,
            #[cfg(debug_assertions)]
            15 => {
                self.dump_project();
                return Control::Idle;
            }
            #[cfg(debug_assertions)]
            13 | 14 => return self.on_field_test_command(code),
            #[cfg(debug_assertions)]
            16..=18 => return self.rest_on_footer(window, code),
            _ => {
                debug!(code, "unknown test command ignored");
                return Control::Idle;
            }
        };
        debug!(code, "test command");
        self.run_tab_command(window, command)
    }
}
