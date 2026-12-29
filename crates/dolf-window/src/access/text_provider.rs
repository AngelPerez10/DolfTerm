//! A terminal pane as a text that can be read: its ranges, its cursor and its selection.

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, ITextProvider_Impl, ITextProvider2_Impl, ITextRangeProvider,
    SupportedTextSelection, SupportedTextSelection_Multiple, UiaPoint,
};
use windows::core::{BOOL, Ref, Result};

use super::element::Element_Impl;
use super::provider::nothing;
use super::range::Range;
use super::shared::NOT_AVAILABLE;
use super::text::{AccessText, Document};
use super::tree::AccessFocus;
use super::variants::objects;

impl Element_Impl {
    /// Runs `f` with what the pane shows now.
    fn with_text<R>(&self, f: impl FnOnce(&AccessText, &Document<'_>) -> Result<R>) -> Result<R> {
        self.with(|n, _| {
            let text = n.text.as_ref().ok_or(NOT_AVAILABLE)?;
            f(text, &Document::new(text))
        })
    }

    fn range(&self, text: &Document<'_>, places: &std::ops::Range<usize>) -> ITextRangeProvider {
        Range::of(&self.shared, self.id, text, places)
    }
}

impl ITextProvider_Impl for Element_Impl {
    /// What is selected, a range for each row of a block, or an empty one where the cursor is.
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        self.with_text(|text, places| {
            let cursor = text.cursor.map(|c| (c, c));
            let ends = match text.selection.as_slice() {
                [] => cursor.as_slice(),
                selected => selected,
            };
            let range = |&ends| self.range(places, &places.places(ends));
            objects(&ends.iter().map(range).collect::<Vec<_>>())
        })
    }

    fn GetVisibleRanges(&self) -> Result<*mut SAFEARRAY> {
        objects(&[self.DocumentRange()?])
    }

    /// There is nothing in a pane but its text.
    fn RangeFromChild(
        &self,
        _childelement: Ref<'_, IRawElementProviderSimple>,
    ) -> Result<ITextRangeProvider> {
        Err(E_INVALIDARG.into())
    }

    fn RangeFromPoint(&self, point: &UiaPoint) -> Result<ITextRangeProvider> {
        let point = self.shared.dips((point.x, point.y))?;
        self.with_text(|_, text| {
            let at = text.at(point);
            Ok(self.range(text, &(at..at)))
        })
    }

    fn DocumentRange(&self) -> Result<ITextRangeProvider> {
        self.with_text(|_, text| Ok(self.range(text, &(0..text.len()))))
    }

    fn SupportedTextSelection(&self) -> Result<SupportedTextSelection> {
        Ok(SupportedTextSelection_Multiple)
    }
}

impl ITextProvider2_Impl for Element_Impl {
    fn RangeFromAnnotation(
        &self,
        _annotationelement: Ref<'_, IRawElementProviderSimple>,
    ) -> Result<ITextRangeProvider> {
        Err(E_INVALIDARG.into())
    }

    /// Where the cursor is, and whether the keys go there.
    fn GetCaretRange(&self, isactive: *mut BOOL) -> Result<ITextRangeProvider> {
        if isactive.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let focused = self.with(|n, _| Ok(n.focus == AccessFocus::Has))?;
        // SAFETY: not null, and UI Automation gives it for the answer.
        unsafe { isactive.write(focused.into()) };
        self.with_text(|text, places| {
            text.cursor.map_or_else(nothing, |cursor| {
                let at = places.place(cursor);
                Ok(self.range(places, &(at..at)))
            })
        })
    }
}
