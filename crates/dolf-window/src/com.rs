//! What the uses of COM share.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

/// Keeps COM initialised on this thread while its objects live.
pub(crate) struct ComScope {
    uninit: bool,
}

impl ComScope {
    pub(crate) fn enter() -> windows::core::Result<ComScope> {
        // SAFETY: no reserved pointer; balanced by `CoUninitialize` in `Drop` when it succeeds.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == RPC_E_CHANGED_MODE {
            // The thread is already in another apartment: COM is usable and not ours to undo.
            return Ok(ComScope { uninit: false });
        }
        hr.ok()?;
        // S_FALSE (already initialised in this mode) also needs the balancing call.
        Ok(ComScope { uninit: true })
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.uninit {
            // SAFETY: balances the successful `CoInitializeEx` of `enter` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// `path` in UTF-16 with a NUL at the end, and none before: one inside ends it.
pub(crate) fn wide_path(path: &Path) -> Vec<u16> {
    let units = path.as_os_str().encode_wide().take_while(|&c| c != 0);
    units.chain([0]).collect()
}
