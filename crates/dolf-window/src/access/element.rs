//! The provider of a node: what it is and what is around it. It holds only the node's id and
//! looks it up in the last snapshot, so a client that keeps it sees the node as it is now, or
//! that it is gone.

// What `#[implement]` expands to.
#![allow(clippy::ref_as_ptr, clippy::inline_always)]

use std::sync::Arc;

use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IExpandCollapseProvider, IInvokeProvider, IRawElementProviderFragment,
    IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot, IRawElementProviderSimple,
    IRawElementProviderSimple_Impl, ISelectionItemProvider, ISelectionProvider, ITextProvider2,
    IValueProvider, NavigateDirection, NavigateDirection_FirstChild, NavigateDirection_LastChild,
    NavigateDirection_NextSibling, NavigateDirection_Parent, NavigateDirection_PreviousSibling,
    ProviderOptions, UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID,
    UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId, UIA_DocumentControlTypeId,
    UIA_E_ELEMENTNOTENABLED, UIA_E_INVALIDOPERATION, UIA_EditControlTypeId, UIA_GroupControlTypeId,
    UIA_HasKeyboardFocusPropertyId, UIA_HelpTextPropertyId, UIA_IsEnabledPropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId, UIA_ListControlTypeId,
    UIA_ListItemControlTypeId, UIA_LocalizedControlTypePropertyId, UIA_NamePropertyId,
    UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_PositionInSetPropertyId, UIA_RadioButtonControlTypeId,
    UIA_SizeOfSetPropertyId, UIA_TabControlTypeId, UIA_TabItemControlTypeId, UIA_TextControlTypeId,
    UiaAppendRuntimeId, UiaRect,
};
use windows::core::{HRESULT, IUnknown, Result, implement};

use super::provider::{Root, nothing, options};
use super::shared::Shared;
use super::tree::{
    AccessAction, AccessFocus, AccessId, AccessNode, AccessRequest, AccessRole, Tree,
};
use super::variants::numbers;

const NOT_ENABLED: HRESULT = HRESULT(UIA_E_ELEMENTNOTENABLED.cast_signed());
pub(super) const INVALID_OPERATION: HRESULT = HRESULT(UIA_E_INVALIDOPERATION.cast_signed());

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    ISelectionItemProvider,
    ISelectionProvider,
    IValueProvider,
    IExpandCollapseProvider,
    ITextProvider2
)]
pub(super) struct Element {
    pub(super) shared: Arc<Shared>,
    pub(super) id: AccessId,
}

impl Element {
    pub(super) fn new(shared: &Arc<Shared>, id: AccessId) -> Element {
        Element {
            shared: Arc::clone(shared),
            id,
        }
    }

    /// Runs `f` with the node as it is now, and the tree it is in.
    pub(super) fn with<R>(&self, f: impl FnOnce(&AccessNode, &Tree) -> Result<R>) -> Result<R> {
        let snapshot = self.shared.snapshot();
        let node = snapshot.node(self.id)?;
        f(node, &snapshot.tree)
    }

    /// Asks the app for `action`, if the node is enabled.
    pub(super) fn ask(&self, action: AccessAction) -> Result<()> {
        if !self.with(|n, _| Ok(n.enabled))? {
            return Err(NOT_ENABLED.into());
        }
        self.shared.request(AccessRequest {
            id: self.id,
            action,
        })
    }
}

fn control_type(role: AccessRole) -> UIA_CONTROLTYPE_ID {
    match role {
        AccessRole::Group => UIA_GroupControlTypeId,
        AccessRole::Button => UIA_ButtonControlTypeId,
        AccessRole::TabList => UIA_TabControlTypeId,
        AccessRole::Tab => UIA_TabItemControlTypeId,
        AccessRole::List => UIA_ListControlTypeId,
        AccessRole::ListItem => UIA_ListItemControlTypeId,
        AccessRole::Radio => UIA_RadioButtonControlTypeId,
        AccessRole::Edit => UIA_EditControlTypeId,
        AccessRole::ComboBox => UIA_ComboBoxControlTypeId,
        AccessRole::Text => UIA_TextControlTypeId,
        AccessRole::Terminal => UIA_DocumentControlTypeId,
    }
}

fn number(n: usize) -> VARIANT {
    i32::try_from(n).unwrap_or(i32::MAX).into()
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        self.pattern(pattern)
    }

    #[allow(non_upper_case_globals)] // the names of the API
    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        self.with(|n, tree| {
            let position = || tree.position(n);
            Ok(match property {
                UIA_ControlTypePropertyId => control_type(n.role).0.into(),
                UIA_LocalizedControlTypePropertyId if n.role == AccessRole::Terminal => {
                    "terminal".into()
                }
                UIA_NamePropertyId => n.name.as_str().into(),
                UIA_AutomationIdPropertyId => n.tag.into(),
                UIA_HelpTextPropertyId if !n.help.is_empty() => n.help.into(),
                UIA_IsEnabledPropertyId => n.enabled.into(),
                UIA_IsOffscreenPropertyId => (n.rect.is_empty() || self.shared.minimized()).into(),
                UIA_IsKeyboardFocusablePropertyId => (n.focus != AccessFocus::Never).into(),
                UIA_HasKeyboardFocusPropertyId => (n.focus == AccessFocus::Has).into(),
                UIA_PositionInSetPropertyId => {
                    position().map_or_else(VARIANT::default, |(at, _)| number(at))
                }
                UIA_SizeOfSetPropertyId => {
                    position().map_or_else(VARIANT::default, |(_, of)| number(of))
                }
                _ => VARIANT::default(),
            })
        })
    }

    /// None: the node is in no window of its own.
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        nothing()
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        self.with(|n, tree| {
            #[allow(non_upper_case_globals)] // the names of the API
            let to = match direction {
                NavigateDirection_Parent => match n.parent {
                    Some(parent) => tree.get(parent),
                    None => return Ok(Root::new(&self.shared).into()),
                },
                NavigateDirection_NextSibling => tree.sibling(n, true),
                NavigateDirection_PreviousSibling => tree.sibling(n, false),
                NavigateDirection_FirstChild => tree.children(Some(n.id)).next(),
                NavigateDirection_LastChild => tree.children(Some(n.id)).next_back(),
                _ => None,
            };
            to.map_or_else(nothing, |n| Ok(Element::new(&self.shared, n.id).into()))
        })
    }

    #[allow(clippy::cast_possible_truncation)] // the two halves of the id
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let id = self.id.0.cast_signed();
        numbers(&[
            UiaAppendRuntimeId.cast_signed(),
            (id >> 32) as i32,
            id as i32,
        ])
    }

    /// In screen pixels; empty for what is not on the screen.
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let rect = self.with(|n, _| Ok(n.rect))?;
        let shown = self.shared.on_screen(self.id, &[rect])?;
        Ok(shown.first().copied().unwrap_or_default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        if self.with(|n, _| Ok(n.focus == AccessFocus::Never))? {
            return Err(INVALID_OPERATION.into());
        }
        self.ask(AccessAction::Focus)
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        self.shared.window()?;
        Ok(Root::new(&self.shared).into())
    }
}
