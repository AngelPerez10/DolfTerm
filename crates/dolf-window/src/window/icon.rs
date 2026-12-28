//! The window icons, sized for its DPI.

use std::ptr::{self};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, HICON, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SM_CXICON,
    SM_CXSMICON, SYSTEM_METRICS_INDEX, SendMessageW, WM_SETICON,
};
use windows::core::PCWSTR;

use super::state::State;

/// An icon this window loaded and owns; destroyed on drop.
#[derive(Debug)]
struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: an icon loaded with LoadImageW (not shared) that only this value owns. A
        // window still showing it (only if destroying the window failed) just loses it.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// The big (`ICON_BIG`) and small (`ICON_SMALL`) icons set on the window.
#[derive(Debug, Default)]
pub(super) struct Icons {
    big: Option<OwnedIcon>,
    small: Option<OwnedIcon>,
}

/// Loads the icon group `id` of the executable at `size` x `size` pixels.
///
/// `LoadImageW` (user32), not `LoadIconWithScaleDown`: that one exists only in comctl32 v6,
/// which a process gets only with a manifest dependency on it. Without one (the test binaries,
/// and dolfterm.exe today) the import alone keeps the executable from loading
/// (`STATUS_ENTRYPOINT_NOT_FOUND`). `LoadImageW` picks the closest image of the group and
/// scales it; the app's icon carries the exact sizes asked for at 100 % to 200 %.
fn load_icon(id: u16, size: i32) -> windows::core::Result<OwnedIcon> {
    // SAFETY: a null module name returns the handle of the executable; nothing is freed.
    let module = unsafe { GetModuleHandleW(None) }?;
    // MAKEINTRESOURCEW: the id in the low word of a pointer that is never dereferenced as one.
    let name = PCWSTR(ptr::without_provenance(usize::from(id)));
    // SAFETY: an integer resource name of this module. Without LR_SHARED the icon is not
    // shared, so the caller owns it (OwnedIcon destroys it).
    let image = unsafe {
        LoadImageW(
            Some(HINSTANCE(module.0)),
            name,
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
    }?;
    Ok(OwnedIcon(HICON(image.0)))
}

/// Sets the big and small icons from the icon group `id` at `dpi`, destroying the icons they
/// replace. An icon that cannot be loaded keeps the previous one (none at first), and is
/// logged at `debug` with the resource id, the size and the error code only.
pub(super) fn set_icons(state: &State, hwnd: HWND, id: u16, dpi: u32) {
    for (which, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
        let size = system_metric(metric, dpi);
        match load_icon(id, size) {
            Ok(icon) => {
                // SAFETY: a window owned by this thread and an icon that stays alive until it is
                // replaced here or the state is freed. WM_SETICON goes to DefWindowProcW.
                unsafe {
                    SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(which as usize)),
                        Some(LPARAM(icon.0.0 as isize)),
                    )
                };
                let mut icons = state.icons.borrow_mut();
                let slot = if which == ICON_BIG {
                    &mut icons.big
                } else {
                    &mut icons.small
                };
                // The replaced icon is no longer shown: dropping it destroys it.
                *slot = Some(icon);
            }
            Err(e) => tracing::debug!(
                resource = id,
                size,
                code = e.code().0,
                "window icon not loaded"
            ),
        }
    }
}

fn system_metric(metric: SYSTEM_METRICS_INDEX, dpi: u32) -> i32 {
    // SAFETY: plain query.
    unsafe { GetSystemMetricsForDpi(metric, dpi) }
}
