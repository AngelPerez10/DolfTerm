//! Moving the window to a display of another graphics adapter.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use dolf_render::{AdapterId, OtherDrivers};
use tracing::{debug, info};

use super::Terminal;

/// Whether the drivers of the other displays were loaded, once per run: Windows never gives
/// back all the memory of a load (about 10 MB each time on the computer of D119).
#[derive(Debug, Default)]
pub(super) enum OtherDisplays {
    #[default]
    NotAsked,
    /// Dropping it lets the `dolf-drivers` thread release what it loaded, and end.
    Held {
        _release: Sender<()>,
    },
    Released,
}

impl OtherDisplays {
    /// A move ended. If the window `crossed` to another display, Windows keeps its driver by
    /// itself from then on; if it only came near, the drivers wait for the crossing to come.
    pub(super) fn move_ended(&mut self, crossed: bool) {
        if crossed && matches!(self, Self::Held { .. }) {
            *self = Self::Released;
        }
    }
}

impl Terminal {
    /// The window, moved by the user, reached a second display, maybe one of another adapter:
    /// a thread loads the drivers of the others, so the window does not stop halfway while
    /// Windows does it (D119). With one adapter in use nothing is loaded.
    pub(super) fn on_second_display(&mut self) {
        if !matches!(self.other_drivers, OtherDisplays::NotAsked) {
            return;
        }
        let Some(gfx) = self.gfx.as_ref().filter(|gfx| !gfx.gpu.is_warp()) else {
            return;
        };
        let Ok(own) = gfx.gpu.adapter() else {
            return;
        };
        let (release, released) = channel();
        let loader = thread::Builder::new()
            .name("dolf-drivers".into())
            .spawn(move || hold_drivers(own, &released));
        match loader {
            Ok(handle) => {
                self.shared.keep(handle);
                self.other_drivers = OtherDisplays::Held { _release: release };
            }
            Err(err) => debug!(kind = ?err.kind(), "driver thread not started"),
        }
    }
}

/// Loads the drivers and keeps them until the other end of `released` is dropped.
fn hold_drivers(own: AdapterId, released: &Receiver<()>) {
    match OtherDrivers::load(own) {
        Ok(drivers) if drivers.count() == 0 => {}
        Ok(drivers) => {
            info!(
                adapters = drivers.count(),
                "drivers of the other displays loaded"
            );
            // Nothing is ever sent: it returns when the other end is dropped.
            let _ = released.recv();
        }
        Err(err) => debug!(error = %err, "other display drivers not loaded"),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::TryRecvError;

    use super::*;

    #[test]
    fn a_move_that_reached_no_display_leaves_the_load_for_later() {
        let mut displays = OtherDisplays::default();
        displays.move_ended(true);
        assert!(matches!(displays, OtherDisplays::NotAsked));
    }

    #[test]
    fn the_drivers_are_kept_until_the_window_crosses() {
        let (release, released) = channel();
        let mut displays = OtherDisplays::Held { _release: release };
        displays.move_ended(false);
        assert_eq!(released.try_recv(), Err(TryRecvError::Empty));
        displays.move_ended(true);
        assert_eq!(released.try_recv(), Err(TryRecvError::Disconnected));
        displays.move_ended(true);
        assert!(matches!(displays, OtherDisplays::Released));
    }
}
