//! The provider of the window: the root of the tree. What the window itself is (its name, its
//! place, its focus) comes from the provider Windows has for every window.

// What `#[implement]` expands to.
#![allow(clippy::ref_as_ptr, clippy::inline_always)]

use std::sync::Arc;

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderFragment, IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple,
    IRawElementProviderSimple_Impl, NavigateDirection, NavigateDirection_FirstChild,
    NavigateDirection_LastChild, ProviderOptions, ProviderOptions_RefuseNonClientSupport,
    ProviderOptions_ServerSideProvider, UIA_PATTERN_ID, UIA_PROPERTY_ID, UiaHostProviderFromHwnd,
    UiaRect,
};
use windows::core::{Error, IUnknown, IUnknownImpl, Result, implement};

use super::element::Element;
use super::shared::Shared;

/// How the providers are called: from the threads of UI Automation (without `UseComThreading`,
/// which would make every call wait for the window's thread). The window draws its own caption
/// buttons, so the ones Windows would describe for it are refused.
pub(super) fn options() -> ProviderOptions {
    ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_RefuseNonClientSupport.0)
}

/// `NULL` with `S_OK`: there is nothing in that direction, or no such pattern.
pub(super) fn nothing<T>() -> Result<T> {
    Err(Error::empty())
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot
)]
pub(super) struct Root {
    shared: Arc<Shared>,
}

impl Root {
    pub(super) fn new(shared: &Arc<Shared>) -> Root {
        Root {
            shared: Arc::clone(shared),
        }
    }
}

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, _pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        nothing()
    }

    /// Empty: UI Automation asks the window's own provider.
    fn GetPropertyValue(&self, _property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(VARIANT::default())
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        let hwnd = self.shared.window()?;
        // SAFETY: a stale handle only makes the call fail.
        unsafe { UiaHostProviderFromHwnd(hwnd) }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    /// Only to its children: the window's own provider knows what is around it.
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        self.shared.window()?;
        let snapshot = self.shared.snapshot();
        let mut children = snapshot.tree.children(None);
        #[allow(non_upper_case_globals)] // the names of the API
        let child = match direction {
            NavigateDirection_FirstChild => children.next(),
            NavigateDirection_LastChild => children.next_back(),
            _ => None,
        };
        child.map_or_else(nothing, |n| Ok(Element::new(&self.shared, n.id).into()))
    }

    /// None: UI Automation makes it from the window.
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    /// Empty: the window's own provider knows it.
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(UiaRect::default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    /// UI Automation gave the focus to the window already.
    fn SetFocus(&self) -> Result<()> {
        self.shared.window().map(|_| ())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    #[allow(clippy::cast_possible_truncation)] // screen coordinates
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let hwnd = self.shared.window()?;
        let mut p = POINT {
            x: x as i32,
            y: y as i32,
        };
        // SAFETY: valid in/out pointer; a stale handle only makes the call fail.
        if !unsafe { ScreenToClient(hwnd, &raw mut p) }.as_bool() {
            return nothing();
        }
        let snapshot = self.shared.snapshot();
        let dip = |v: i32| (f64::from(v) / snapshot.scale) as f32;
        match snapshot.tree.at((dip(p.x), dip(p.y))) {
            Some(n) => Ok(Element::new(&self.shared, n.id).into()),
            None => Ok(self.to_interface()),
        }
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        self.shared.window()?;
        let snapshot = self.shared.snapshot();
        let focused = snapshot.tree.focused();
        focused.map_or_else(nothing, |n| Ok(Element::new(&self.shared, n.id).into()))
    }
}
