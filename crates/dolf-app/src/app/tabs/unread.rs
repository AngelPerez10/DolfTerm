//! An agent that New session has just launched, which the user has not seen yet.

use std::time::{Duration, Instant};

use dolf_term::RenderFrame;

/// After it shows something, how long an Enter is still of whoever was in a hurry to launch it.
const GLANCE: Duration = Duration::from_millis(500);
/// One that shows nothing for so long gets every key: it may be waiting for them.
const PATIENCE: Duration = Duration::from_secs(15);

/// While it lasts, an Enter is not for the agent: it would accept the first thing that it asks (to
/// trust the folder, say), unread.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Unread {
    launched: Instant,
    /// When there was something to read on the screen.
    shown: Option<Instant>,
}

impl Unread {
    pub(super) fn new(now: Instant) -> Unread {
        Unread {
            launched: now,
            shown: None,
        }
    }

    /// `frame` is what the user sees of it `now`.
    pub(crate) fn on_frame(&mut self, frame: &RenderFrame, now: Instant) {
        if self.shown.is_none() && frame.cells.iter().any(|cell| !cell.ch.is_whitespace()) {
            self.shown = Some(now);
        }
    }

    pub(super) fn lasts(&self, now: Instant) -> bool {
        match self.shown {
            Some(shown) => now.duration_since(shown) < GLANCE,
            None => now.duration_since(self.launched) < PATIENCE,
        }
    }
}

#[cfg(test)]
mod tests {
    use dolf_term::{GridSize, Terminal, TerminalConfig};

    use super::*;

    fn frame(text: &[u8]) -> RenderFrame {
        let mut terminal = Terminal::new(GridSize::new(20, 5), &TerminalConfig::default());
        terminal.advance(text);
        let mut frame = RenderFrame::default();
        terminal.render_into(&mut frame);
        frame
    }

    #[test]
    fn it_lasts_until_the_user_had_the_time_to_see_it() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut unread = Unread::new(start);
        assert!(unread.lasts(start) && unread.lasts(at(14_999)));
        assert!(!unread.lasts(at(15_000)), "a silent one never gets a key");
        // The console prepares its screen before the agent says anything.
        unread.on_frame(&frame(b""), at(100));
        unread.on_frame(&frame(b"\x1b[2J\x1b[H  \r\n"), at(200));
        assert!(unread.lasts(at(3_000)));
        unread.on_frame(&frame(b"Do you trust it?"), at(3_000));
        unread.on_frame(&frame(b"Do you trust it? "), at(3_400));
        assert!(unread.lasts(at(3_499)));
        assert!(!unread.lasts(at(3_500)));
    }
}
