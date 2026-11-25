//! Pure mouse logic of the window procedure: click counting, the drag timer and the wheel
//! setting.

use crate::MouseButton;

/// Period of the drag timer, which repeats the last pointer move while a drag holds the pointer
/// outside the client area (and only then).
pub(crate) const DRAG_TIMER_MS: u32 = 50;

/// `WHEEL_PAGESCROLL`: the wheel setting that scrolls a page per notch.
const WHEEL_PAGESCROLL: u32 = u32::MAX;
/// Lines per wheel notch when the setting cannot be read (the Windows default).
const DEFAULT_WHEEL_LINES: u32 = 3;

/// The system's double-click rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClickRules {
    /// Longest interval between two presses of a multi-click (`GetDoubleClickTime`).
    pub(crate) time_ms: u32,
    /// Size of the rectangle, centred on the previous press, that the next press must fall in
    /// (`SM_CXDOUBLECLK`, `SM_CYDOUBLECLK`).
    pub(crate) dx: i32,
    pub(crate) dy: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LastPress {
    button: MouseButton,
    x: i32,
    y: i32,
    time_ms: u32,
    clicks: u8,
}

/// Counts single, double and triple clicks from button presses (the window class has no
/// `CS_DBLCLKS`, so every press arrives as a `WM_*BUTTONDOWN`).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ClickCounter {
    last: Option<LastPress>,
}

impl ClickCounter {
    /// Records a press at (`x`, `y`) at the message time `now_ms` (a wrapping millisecond tick)
    /// and returns its click count: one more than the previous press if it was the same button,
    /// within `rules.time_ms` and within ±`dx`/2, ±`dy`/2 of it; 1 otherwise and after 3.
    pub(crate) fn on_down(
        &mut self,
        button: MouseButton,
        x: i32,
        y: i32,
        now_ms: u32,
        rules: ClickRules,
    ) -> u8 {
        let follows = self.last.is_some_and(|last| {
            last.button == button
                && last.clicks < 3
                && now_ms.wrapping_sub(last.time_ms) <= rules.time_ms
                && x.abs_diff(last.x) <= rules.dx.unsigned_abs() / 2
                && y.abs_diff(last.y) <= rules.dy.unsigned_abs() / 2
        });
        let clicks = match self.last {
            Some(last) if follows => last.clicks + 1,
            _ => 1,
        };
        self.last = Some(LastPress {
            button,
            x,
            y,
            time_ms: now_ms,
            clicks,
        });
        clicks
    }
}

/// What to do with the drag timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TimerChange {
    Start,
    Stop,
    Keep,
}

/// Tracks whether the drag timer runs: only while the window holds the capture with the pointer
/// outside the client area, so no timer exists at idle.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DragTimer {
    running: bool,
}

impl DragTimer {
    /// The change that makes the timer run exactly when `captured` and not `inside`.
    pub(crate) fn update(&mut self, captured: bool, inside: bool) -> TimerChange {
        let wanted = captured && !inside;
        match (self.running, wanted) {
            (false, true) => {
                self.running = true;
                TimerChange::Start
            }
            (true, false) => {
                self.running = false;
                TimerChange::Stop
            }
            _ => TimerChange::Keep,
        }
    }

    pub(crate) fn running(self) -> bool {
        self.running
    }
}

/// How far one wheel notch (`WHEEL_DELTA`) scrolls, from the user's setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelLines {
    /// This many lines (0 means the user turned wheel scrolling off).
    Lines(u32),
    /// One page.
    Page,
}

impl WheelLines {
    /// Maps the raw `SPI_GETWHEELSCROLLLINES` value (`None` when it could not be read).
    pub(crate) fn from_setting(raw: Option<u32>) -> Self {
        match raw {
            Some(WHEEL_PAGESCROLL) => Self::Page,
            Some(lines) => Self::Lines(lines),
            None => Self::Lines(DEFAULT_WHEEL_LINES),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ClickCounter, ClickRules, DragTimer, TimerChange, WheelLines};
    use crate::MouseButton;

    const RULES: ClickRules = ClickRules {
        time_ms: 500,
        dx: 4,
        dy: 4,
    };

    #[test]
    fn clicks_count_up_to_three_then_wrap() {
        let mut c = ClickCounter::default();
        let counts: Vec<u8> = [0, 100, 200, 300]
            .into_iter()
            .map(|t| c.on_down(MouseButton::Left, 10, 10, t, RULES))
            .collect();
        assert_eq!(counts, [1, 2, 3, 1]);
    }

    #[test]
    fn slow_or_far_click_resets() {
        let mut c = ClickCounter::default();
        assert_eq!(c.on_down(MouseButton::Left, 10, 10, 0, RULES), 1);
        assert_eq!(c.on_down(MouseButton::Left, 10, 10, 600, RULES), 1);

        let mut c = ClickCounter::default();
        assert_eq!(c.on_down(MouseButton::Left, 10, 10, 0, RULES), 1);
        assert_eq!(c.on_down(MouseButton::Left, 20, 10, 100, RULES), 1);
        assert_eq!(c.on_down(MouseButton::Left, 20, 20, 200, RULES), 1);

        // The rectangle is centred on the previous press: ±dx/2, ±dy/2 still counts.
        let mut c = ClickCounter::default();
        assert_eq!(c.on_down(MouseButton::Left, 10, 10, 0, RULES), 1);
        assert_eq!(c.on_down(MouseButton::Left, 12, 8, 100, RULES), 2);
    }

    #[test]
    fn click_time_survives_tick_wraparound() {
        let mut c = ClickCounter::default();
        assert_eq!(c.on_down(MouseButton::Left, 0, 0, u32::MAX - 50, RULES), 1);
        assert_eq!(c.on_down(MouseButton::Left, 0, 0, 50, RULES), 2);
    }

    #[test]
    fn other_button_resets() {
        let mut c = ClickCounter::default();
        assert_eq!(c.on_down(MouseButton::Left, 10, 10, 0, RULES), 1);
        assert_eq!(c.on_down(MouseButton::Right, 10, 10, 50, RULES), 1);
    }

    #[test]
    fn drag_timer_runs_only_while_captured_outside() {
        let mut t = DragTimer::default();
        assert_eq!(t.update(true, false), TimerChange::Start);
        assert_eq!(t.update(true, false), TimerChange::Keep);
        assert_eq!(t.update(true, true), TimerChange::Stop);
        assert_eq!(t.update(true, true), TimerChange::Keep);
        assert_eq!(t.update(true, false), TimerChange::Start);
        assert_eq!(t.update(false, false), TimerChange::Stop);
        assert_eq!(t.update(false, false), TimerChange::Keep);
        assert!(!t.running());
    }

    #[test]
    fn wheel_setting_maps_page_and_failure() {
        assert_eq!(WheelLines::from_setting(Some(3)), WheelLines::Lines(3));
        assert_eq!(WheelLines::from_setting(Some(0)), WheelLines::Lines(0));
        assert_eq!(WheelLines::from_setting(Some(u32::MAX)), WheelLines::Page);
        assert_eq!(WheelLines::from_setting(None), WheelLines::Lines(3));
    }
}
