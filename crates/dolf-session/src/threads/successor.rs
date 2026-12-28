//! The program that takes the console over when the first one ends.

use std::time::{Duration, Instant};

use dolf_conpty::SpawnRequest;

/// `STATUS_CONTROL_C_EXIT`: the program ended because of a `Ctrl+C` it does not handle.
const CONTROL_C_EXIT: u32 = 0xC000_013A;

/// Time a successor has to be ready for a `Ctrl+C`.
const SETTLING: Duration = Duration::from_secs(10);

pub(super) struct Successor {
    pub(super) request: SpawnRequest,
    /// When it started for the first time.
    since: Option<Instant>,
}

impl Successor {
    pub(super) fn new(request: SpawnRequest) -> Successor {
        Successor {
            request,
            since: None,
        }
    }

    /// Whether it is to be started now that a program ended with `code`.
    ///
    /// Leaving an agent takes several `Ctrl+C`, or one held down. Those that arrive before a
    /// shell handles them end it, so it is started again until they stop.
    pub(super) fn is_due(&self, code: u32) -> bool {
        self.since
            .is_none_or(|since| code == CONTROL_C_EXIT && since.elapsed() < SETTLING)
    }

    /// Sends it to the user's own folder, when it did not start in its own: that may be gone by now
    /// (a disk that was unplugged), and the screen of the program that ended must not go with it.
    /// `false` if it is in the user's already.
    pub(super) fn go_home(&mut self) -> bool {
        let home = dolf_platform::paths::home_dir();
        let elsewhere = home.is_some() && self.request.cwd != home;
        if elsewhere {
            self.request.cwd = home;
        }
        elsewhere
    }

    pub(super) fn started(&mut self) {
        self.since.get_or_insert_with(Instant::now);
    }
}
