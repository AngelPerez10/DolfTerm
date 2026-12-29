//! A piece of the text of a terminal pane, as a client holds it. It keeps where it begins and
//! ends, and looks at the text as last published on every call: so it reads what its lines say
//! now, and one whose lines are gone is at the nearest place there is.

// What `#[implement]` expands to.
#![allow(clippy::ref_as_ptr, clippy::inline_always)]

use std::cmp::Ordering;
use std::ops::Range as Places;
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, ITextRangeProvider, ITextRangeProvider_Impl,
    TextPatternRangeEndpoint, TextPatternRangeEndpoint_Start, TextUnit, TextUnit_Character,
    TextUnit_Document, TextUnit_Format, TextUnit_Line, TextUnit_Page, TextUnit_Paragraph,
    TextUnit_Word, UIA_TEXTATTRIBUTE_ID, UiaGetReservedNotSupportedValue,
};
use windows::core::{BOOL, BSTR, Interface, Ref, Result, implement};

use super::element::{Element, INVALID_OPERATION};
use super::provider::nothing;
use super::shared::{NOT_AVAILABLE, Shared};
use super::text::{AccessSpot, Document, Unit};
use super::tree::AccessId;
use super::variants::{objects, reals, unknown};

#[implement(ITextRangeProvider)]
pub(super) struct Range {
    shared: Arc<Shared>,
    /// The pane.
    id: AccessId,
    ends: Mutex<(AccessSpot, AccessSpot)>,
}

fn unit(of: TextUnit) -> Result<Unit> {
    #[allow(non_upper_case_globals)] // the names of the API
    Ok(match of {
        TextUnit_Character => Unit::Character,
        TextUnit_Format | TextUnit_Word => Unit::Word,
        TextUnit_Line => Unit::Line,
        TextUnit_Paragraph => Unit::Paragraph,
        TextUnit_Page | TextUnit_Document => Unit::Document,
        _ => return Err(E_INVALIDARG.into()),
    })
}

impl Range {
    /// The part `places` of `text`, which is what the pane `id` shows.
    pub(super) fn of(
        shared: &Arc<Shared>,
        id: AccessId,
        text: &Document<'_>,
        places: &Places<usize>,
    ) -> ITextRangeProvider {
        Range {
            shared: Arc::clone(shared),
            id,
            ends: Mutex::new((text.spot(places.start), text.spot(places.end))),
        }
        .into()
    }

    fn ends(&self) -> (AccessSpot, AccessSpot) {
        *self.ends.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `f` with the text as it is now and the places of the range in it.
    fn with<R>(&self, f: impl FnOnce(&Document<'_>, Places<usize>) -> Result<R>) -> Result<R> {
        let snapshot = self.shared.snapshot();
        let shown = snapshot.node(self.id)?.text.as_ref();
        let text = Document::new(shown.ok_or(NOT_AVAILABLE)?);
        f(&text, text.places(self.ends()))
    }

    /// As [`Range::with`], and the range becomes the one `f` returns.
    fn change<R>(
        &self,
        f: impl FnOnce(&Document<'_>, Places<usize>) -> Result<(Places<usize>, R)>,
    ) -> Result<R> {
        self.with(|text, places| {
            let (now, result) = f(text, places)?;
            let ends = (text.spot(now.start), text.spot(now.end));
            *self.ends.lock().unwrap_or_else(PoisonError::into_inner) = ends;
            Ok(result)
        })
    }

    /// The place in `text` of an end of `other`, which must be a range of the same pane.
    fn end_of(
        &self,
        text: &Document<'_>,
        other: &Ref<'_, ITextRangeProvider>,
        end: TextPatternRangeEndpoint,
    ) -> Result<usize> {
        let other = other.ok()?.cast_object_ref::<Range>()?;
        if other.id != self.id || !Arc::ptr_eq(&other.shared, &self.shared) {
            return Err(E_INVALIDARG.into());
        }
        let places = text.places(other.ends());
        Ok(if end == TextPatternRangeEndpoint_Start {
            places.start
        } else {
            places.end
        })
    }
}

/// The range with one of its ends at `to`: the other one goes with it if it is on the wrong side.
fn with_end(places: &Places<usize>, end: TextPatternRangeEndpoint, to: usize) -> Places<usize> {
    if end == TextPatternRangeEndpoint_Start {
        to..places.end.max(to)
    } else {
        places.start.min(to)..to
    }
}

impl ITextRangeProvider_Impl for Range_Impl {
    fn Clone(&self) -> Result<ITextRangeProvider> {
        Ok(Range {
            shared: Arc::clone(&self.shared),
            id: self.id,
            ends: Mutex::new(self.ends()),
        }
        .into())
    }

    fn Compare(&self, range: Ref<'_, ITextRangeProvider>) -> Result<BOOL> {
        let other = range.ok()?.cast_object_ref::<Range>()?;
        let same = other.id == self.id && Arc::ptr_eq(&other.shared, &self.shared);
        Ok((same && other.ends() == self.ends()).into())
    }

    fn CompareEndpoints(
        &self,
        endpoint: TextPatternRangeEndpoint,
        targetrange: Ref<'_, ITextRangeProvider>,
        targetendpoint: TextPatternRangeEndpoint,
    ) -> Result<i32> {
        self.with(|text, places| {
            let mine = if endpoint == TextPatternRangeEndpoint_Start {
                places.start
            } else {
                places.end
            };
            Ok(
                match mine.cmp(&self.end_of(text, &targetrange, targetendpoint)?) {
                    Ordering::Less => -1,
                    Ordering::Equal => 0,
                    Ordering::Greater => 1,
                },
            )
        })
    }

    fn ExpandToEnclosingUnit(&self, of: TextUnit) -> Result<()> {
        let unit = unit(of)?;
        self.change(|text, places| Ok((text.enclosing(unit, places.start), ())))
    }

    /// Nothing: the text has no attributes.
    fn FindAttribute(
        &self,
        _attributeid: UIA_TEXTATTRIBUTE_ID,
        _val: &VARIANT,
        _backward: BOOL,
    ) -> Result<ITextRangeProvider> {
        nothing()
    }

    fn FindText(
        &self,
        wanted: &BSTR,
        backward: BOOL,
        any_case: BOOL,
    ) -> Result<ITextRangeProvider> {
        self.with(|text, places| {
            let wanted = String::from_utf16_lossy(wanted);
            text.find(&places, &wanted, backward.as_bool(), any_case.as_bool())
                .map_or_else(nothing, |found| {
                    Ok(Range::of(&self.shared, self.id, text, &found))
                })
        })
    }

    fn GetAttributeValue(&self, _attributeid: UIA_TEXTATTRIBUTE_ID) -> Result<VARIANT> {
        // SAFETY: no arguments.
        Ok(unknown(unsafe { UiaGetReservedNotSupportedValue() }?))
    }

    /// In screen pixels: the left, top, width and height of each row.
    fn GetBoundingRectangles(&self) -> Result<*mut SAFEARRAY> {
        let rects = self.with(|text, places| Ok(text.rects(&places)))?;
        let rects = self.shared.on_screen(self.id, &rects)?;
        let sides: Vec<f64> = rects
            .iter()
            .flat_map(|r| [r.left, r.top, r.width, r.height])
            .collect();
        reals(&sides)
    }

    fn GetEnclosingElement(&self) -> Result<IRawElementProviderSimple> {
        Ok(Element::new(&self.shared, self.id).into())
    }

    fn GetText(&self, maxlength: i32) -> Result<BSTR> {
        // -1: all of it.
        let max = usize::try_from(maxlength).unwrap_or(usize::MAX);
        self.with(|text, places| Ok(BSTR::from(text.text(&places, max))))
    }

    fn Move(&self, of: TextUnit, count: i32) -> Result<i32> {
        let unit = unit(of)?;
        self.change(|text, places| Ok(text.shift(unit, &places, count)))
    }

    fn MoveEndpointByUnit(
        &self,
        endpoint: TextPatternRangeEndpoint,
        of: TextUnit,
        count: i32,
    ) -> Result<i32> {
        let unit = unit(of)?;
        self.change(|text, places| {
            let from = if endpoint == TextPatternRangeEndpoint_Start {
                places.start
            } else {
                places.end
            };
            let (to, moved) = text.step(unit, from, count);
            Ok((with_end(&places, endpoint, to), moved))
        })
    }

    fn MoveEndpointByRange(
        &self,
        endpoint: TextPatternRangeEndpoint,
        targetrange: Ref<'_, ITextRangeProvider>,
        targetendpoint: TextPatternRangeEndpoint,
    ) -> Result<()> {
        self.change(|text, places| {
            let to = self.end_of(text, &targetrange, targetendpoint)?;
            Ok((with_end(&places, endpoint, to), ()))
        })
    }

    /// Refused, as the two below: the selection is the one the user makes.
    fn Select(&self) -> Result<()> {
        Err(INVALID_OPERATION.into())
    }

    fn AddToSelection(&self) -> Result<()> {
        Err(INVALID_OPERATION.into())
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        Err(INVALID_OPERATION.into())
    }

    /// It is in view: there is no more text than what shows.
    fn ScrollIntoView(&self, _aligntotop: BOOL) -> Result<()> {
        self.with(|_, _| Ok(()))
    }

    fn GetChildren(&self) -> Result<*mut SAFEARRAY> {
        objects::<IRawElementProviderSimple>(&[])
    }
}
