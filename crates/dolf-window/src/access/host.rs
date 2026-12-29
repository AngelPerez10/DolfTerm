//! The window's side: it answers `WM_GETOBJECT`, publishes what the app describes, delivers what
//! the clients ask and lets go of UI Automation when it closes.

use std::cell::RefCell;
use std::sync::Arc;

use tracing::debug;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, UiaDisconnectProvider, UiaReturnRawElementProvider, UiaRootObjectId,
};

use super::events::{self, Told};
use super::provider::Root;
use super::shared::Shared;
use super::spoken::Speaker;
use super::teller::Teller;
use super::tree::{AccessAction, AccessNode, AccessRequest};

pub(crate) use super::shared::{MAX_REQUESTS, WM_ACCESS};

/// The accessibility of a window: nothing until a UI Automation client asks for it.
#[derive(Debug, Default)]
pub(crate) struct Access {
    state: RefCell<Stage>,
}

#[derive(Debug, Default)]
enum Stage {
    /// No client asked yet.
    #[default]
    Idle,
    Active {
        shared: Arc<Shared>,
        /// The provider the clients got, kept to disconnect it.
        root: IRawElementProviderSimple,
        teller: Teller,
    },
    /// The window is closing: nothing is answered any more.
    Closed,
}

/// Whether a `WM_GETOBJECT` with this `lParam` asks for the UI Automation provider. The object id
/// is its low 32 bits.
pub(crate) fn asks_provider(lparam: LPARAM) -> bool {
    #[allow(clippy::cast_possible_truncation)]
    let object = lparam.0 as i32;
    object == UiaRootObjectId
}

impl Access {
    /// Gets ready for a client; `true` the first time, when the app is to be asked to describe
    /// itself.
    pub(crate) fn start(&self, hwnd: HWND) -> bool {
        let mut state = self.state.borrow_mut();
        if !matches!(*state, Stage::Idle) {
            return false;
        }
        let shared = Arc::new(Shared::new(hwnd));
        let root = Root::new(&shared).into();
        let theirs = Arc::clone(&shared);
        let mut told = Told {
            now: shared.snapshot(),
            speaker: Speaker::default(),
        };
        let teller = Teller::start(move |news| events::tell(&theirs, &mut told, news));
        *state = Stage::Active {
            shared,
            root,
            teller,
        };
        debug!("accessibility client connected");
        true
    }

    /// The answer to the `WM_GETOBJECT` of a client; `None` while closing.
    pub(crate) fn answer(&self, hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        // Cloned: UI Automation calls the provider back, and nothing may be borrowed then.
        let root = match &*self.state.borrow() {
            Stage::Active { root, .. } => root.clone(),
            Stage::Idle | Stage::Closed => return None,
        };
        // SAFETY: the message's own arguments, as the documentation asks, and a live provider.
        Some(unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &root) })
    }

    /// Whether a client asked for the interface.
    pub(crate) fn active(&self) -> bool {
        matches!(*self.state.borrow(), Stage::Active { .. })
    }

    /// Publishes the interface, drawn at `dpi`, and has the clients that listen told what changed.
    pub(crate) fn publish(&self, nodes: Vec<AccessNode>, dpi: u32) {
        if let Stage::Active { shared, teller, .. } = &*self.state.borrow()
            && let Some(now) = shared.publish(nodes, f64::from(dpi) / 96.0)
        {
            teller.changed(now);
        }
    }

    /// The requests that wait, for the app.
    pub(crate) fn requests(&self) -> Vec<AccessRequest> {
        let Stage::Active { shared, teller, .. } = &*self.state.borrow() else {
            return Vec::new();
        };
        let requests = shared.take_requests();
        for request in requests.iter().filter(|r| r.action == AccessAction::Press) {
            teller.pressed(request.id);
        }
        requests
    }

    /// Before the window is destroyed: the clients that still hold a provider get "not available"
    /// from now on, and UI Automation forgets the window.
    pub(crate) fn close(&self, hwnd: HWND) {
        let Stage::Active { shared, root, .. } = self.state.replace(Stage::Closed) else {
            return;
        };
        // While the provider still answers: UI Automation asks it which one it is.
        // SAFETY: the provider the window gave; a `WM_GETOBJECT` that arrives meanwhile does not
        // get it again (`Closed`). It fails, harmlessly, inside a message sent by another thread.
        if let Err(err) = unsafe { UiaDisconnectProvider(&root) } {
            debug!(
                code = err.code().0,
                "accessibility provider not disconnected"
            );
        }
        shared.close();
        // SAFETY: the arguments the documentation gives for a window that goes away.
        unsafe {
            UiaReturnRawElementProvider(
                hwnd,
                WPARAM(0),
                LPARAM(0),
                None::<&IRawElementProviderSimple>,
            )
        };
    }
}
