//! What a client can do with a node: press it, choose it, open it or write in it. Each only asks
//! (see [`Element::ask`]) and returns at once.

use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState, ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded,
    IExpandCollapseProvider, IExpandCollapseProvider_Impl, IInvokeProvider, IInvokeProvider_Impl,
    IRawElementProviderSimple, ISelectionItemProvider, ISelectionItemProvider_Impl,
    ISelectionProvider, ISelectionProvider_Impl, ITextProvider2, IValueProvider,
    IValueProvider_Impl, UIA_ExpandCollapsePatternId, UIA_InvokePatternId, UIA_PATTERN_ID,
    UIA_SelectionItemPatternId, UIA_SelectionPatternId, UIA_TextPattern2Id, UIA_TextPatternId,
    UIA_ValuePatternId,
};
use windows::core::{BOOL, BSTR, IUnknown, IUnknownImpl, Interface, PCWSTR, Result};

use super::element::{Element, Element_Impl, INVALID_OPERATION};
use super::provider::nothing;
use super::tree::{AccessAction, AccessNode, AccessRole, Tree};
use super::variants::objects;

/// Most UTF-16 units taken from a client that writes in a field; every field holds less.
const MAX_VALUE_UNITS: usize = 16 * 1024;

fn supports(pattern: UIA_PATTERN_ID, n: &AccessNode, tree: &Tree) -> bool {
    #[allow(non_upper_case_globals)] // the names of the API
    match pattern {
        UIA_InvokePatternId => n.press,
        UIA_SelectionItemPatternId => n.selected.is_some(),
        UIA_SelectionPatternId => tree.choices(n.id).next().is_some(),
        UIA_ValuePatternId => n.value.is_some(),
        UIA_ExpandCollapsePatternId => n.expanded.is_some(),
        UIA_TextPatternId | UIA_TextPattern2Id => n.text.is_some(),
        _ => false,
    }
}

impl Element_Impl {
    /// The interface of `pattern`, if the node has it.
    pub(super) fn pattern(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        if !self.with(|n, tree| Ok(supports(pattern, n, tree)))? {
            return nothing();
        }
        #[allow(non_upper_case_globals)] // the names of the API
        match pattern {
            UIA_InvokePatternId => self.to_interface::<IInvokeProvider>().cast(),
            UIA_SelectionItemPatternId => self.to_interface::<ISelectionItemProvider>().cast(),
            UIA_SelectionPatternId => self.to_interface::<ISelectionProvider>().cast(),
            UIA_ValuePatternId => self.to_interface::<IValueProvider>().cast(),
            UIA_ExpandCollapsePatternId => self.to_interface::<IExpandCollapseProvider>().cast(),
            // The second one is the first with more in it.
            UIA_TextPatternId | UIA_TextPattern2Id => self.to_interface::<ITextProvider2>().cast(),
            _ => nothing(),
        }
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        self.ask(AccessAction::Press)
    }
}

impl ISelectionItemProvider_Impl for Element_Impl {
    fn Select(&self) -> Result<()> {
        self.ask(AccessAction::Select)
    }

    /// Only one choice at a time: the same as selecting it.
    fn AddToSelection(&self) -> Result<()> {
        self.ask(AccessAction::Select)
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        Err(INVALID_OPERATION.into())
    }

    fn IsSelected(&self) -> Result<BOOL> {
        self.with(|n, _| Ok((n.selected == Some(true)).into()))
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        self.with(|n, tree| {
            tree.container(n).map_or_else(nothing, |list| {
                Ok(Element::new(&self.shared, list.id).into())
            })
        })
    }
}

impl ISelectionProvider_Impl for Element_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        self.with(|n, tree| {
            let chosen: Vec<IRawElementProviderSimple> = tree
                .choices(n.id)
                .filter(|c| c.selected == Some(true))
                .map(|c| Element::new(&self.shared, c.id).into())
                .collect();
            objects(&chosen)
        })
    }

    fn CanSelectMultiple(&self) -> Result<BOOL> {
        Ok(false.into())
    }

    fn IsSelectionRequired(&self) -> Result<BOOL> {
        self.with(|n, _| Ok((n.role == AccessRole::TabList).into()))
    }
}

impl IValueProvider_Impl for Element_Impl {
    fn SetValue(&self, val: &PCWSTR) -> Result<()> {
        if self.IsReadOnly()?.as_bool() {
            return Err(INVALID_OPERATION.into());
        }
        self.ask(AccessAction::SetValue(read(*val)))
    }

    fn Value(&self) -> Result<BSTR> {
        self.with(|n, _| {
            let text = n.value.as_ref().map_or("", |v| v.text.as_str());
            Ok(BSTR::from(text))
        })
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        self.with(|n, _| Ok((!n.value.as_ref().is_some_and(|v| v.editable)).into()))
    }
}

/// The text a client gave, up to its NUL or the most a field could take.
fn read(text: PCWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    let units: Vec<u16> = (0..MAX_VALUE_UNITS)
        // SAFETY: a NUL-terminated string that UI Automation keeps alive during the call, read
        // one unit at a time and never past its NUL.
        .map(|i| unsafe { *text.0.add(i) })
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

impl IExpandCollapseProvider_Impl for Element_Impl {
    fn Expand(&self) -> Result<()> {
        self.ask(AccessAction::Expand)
    }

    fn Collapse(&self) -> Result<()> {
        self.ask(AccessAction::Collapse)
    }

    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        self.with(|n, _| {
            Ok(if n.expanded == Some(true) {
                ExpandCollapseState_Expanded
            } else {
                ExpandCollapseState_Collapsed
            })
        })
    }
}
