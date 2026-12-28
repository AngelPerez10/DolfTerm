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

    /// Gets it ready to start: if its folder is gone by now (a disk that was unplugged), it goes to
    /// the user's own. The screen of the program that ended must not go with it.
    pub(super) fn find_folder(&mut self) {
        if self.request.cwd.as_ref().is_some_and(|dir| !dir.is_dir()) {
            self.request.cwd = dolf_platform::paths::home_dir();
        }
    }

    pub(super) fn started(&mut self) {
        self.since.get_or_insert_with(Instant::now);
    }
}
