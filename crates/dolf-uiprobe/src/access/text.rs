//! The text of an element, read as a screen reader does: by units, from its cursor and by place.

use dolf_platform::PlatformError;
use windows::Win32::Foundation::POINT;
use windows::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetUBound};
use windows::Win32::UI::Accessibility::{
    IUIAutomationTextPattern2, IUIAutomationTextRange, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit, TextUnit_Character, TextUnit_Document, TextUnit_Line,
    TextUnit_Paragraph, TextUnit_Word, UIA_TextPattern2Id,
};
use windows::core::{BOOL, BSTR, Result};

use super::{AccessClient, AccessElement, failed};

/// Most units read from one text: a text that never ends fails a test instead of stopping it.
const MAX_UNITS: usize = 20_000;

/// What to read a text by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextBy {
    Character,
    Word,
    Line,
    Paragraph,
    All,
}

impl TextBy {
    fn unit(self) -> TextUnit {
        match self {
            TextBy::Character => TextUnit_Character,
            TextBy::Word => TextUnit_Word,
            TextBy::Line => TextUnit_Line,
            TextBy::Paragraph => TextUnit_Paragraph,
            TextBy::All => TextUnit_Document,
        }
    }
}

/// Where the cursor of a text is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextCursor {
    /// What its line says before it, and from it on.
    pub before: String,
    pub after: String,
    /// The keys go there.
    pub active: bool,
}

/// A text that was found.
#[derive(Debug, Clone, PartialEq)]
pub struct TextFound {
    pub text: String,
    /// The left, top, width and height of each of its rows, in screen pixels.
    pub rects: Vec<[f64; 4]>,
}

fn pattern(of: &AccessElement) -> Result<IUIAutomationTextPattern2> {
    // SAFETY: a live element and the interface of the pattern it is asked for.
    unsafe { of.element.GetCurrentPatternAs(UIA_TextPattern2Id) }
}

fn text_of(range: &IUIAutomationTextRange) -> Result<String> {
    // SAFETY: a live range; -1 asks for all of its text.
    unsafe { range.GetText(-1) }.map(|text| text.to_string())
}

fn units(of: &AccessElement, by: TextBy) -> Result<Vec<String>> {
    // SAFETY: live objects of the pattern.
    unsafe {
        let range = pattern(of)?.DocumentRange()?;
        range.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &range,
            TextPatternRangeEndpoint_Start,
        )?;
        range.ExpandToEnclosingUnit(by.unit())?;
        let mut all = vec![text_of(&range)?];
        while all.len() < MAX_UNITS && range.Move(by.unit(), 1)? == 1 {
            all.push(text_of(&range)?);
        }
        Ok(all)
    }
}

fn cursor(of: &AccessElement) -> Result<TextCursor> {
    let mut active = BOOL::default();
    // SAFETY: live objects of the pattern, and a valid pointer for the answer.
    unsafe {
        let at = pattern(of)?.GetCaretRange(&raw mut active)?;
        let line = at.Clone()?;
        line.ExpandToEnclosingUnit(TextUnit_Line)?;
        let after = line.Clone()?;
        after.MoveEndpointByRange(
            TextPatternRangeEndpoint_Start,
            &at,
            TextPatternRangeEndpoint_Start,
        )?;
        line.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &at,
            TextPatternRangeEndpoint_Start,
        )?;
        Ok(TextCursor {
            before: text_of(&line)?,
            after: text_of(&after)?,
            active: active.as_bool(),
        })
    }
}

fn rects(of: &IUIAutomationTextRange) -> Result<Vec<[f64; 4]>> {
    // SAFETY: a live range; the array is of `VT_R8`, as documented, is read inside its bounds
    // and is freed once.
    unsafe {
        let array = of.GetBoundingRectangles()?;
        let read = SafeArrayGetUBound(array, 1).and_then(|last| {
            (0..=last)
                .map(|i| {
                    let mut side = 0.0_f64;
                    SafeArrayGetElement(array, &raw const i, (&raw mut side).cast())?;
                    Ok(side)
                })
                .collect::<Result<Vec<f64>>>()
        });
        let _ = SafeArrayDestroy(array);
        Ok(read?.as_chunks().0.to_vec())
    }
}

fn found(of: &AccessElement, wanted: &str) -> Result<TextFound> {
    // SAFETY: live objects of the pattern; the text outlives the call.
    unsafe {
        let range = pattern(of)?
            .DocumentRange()?
            .FindText(&BSTR::from(wanted), false, true)?;
        Ok(TextFound {
            text: text_of(&range)?,
            rects: rects(&range)?,
        })
    }
}

fn word_at(of: &AccessElement, (x, y): (i32, i32)) -> Result<String> {
    // SAFETY: live objects of the pattern.
    unsafe {
        let range = pattern(of)?.RangeFromPoint(POINT { x, y })?;
        range.ExpandToEnclosingUnit(TextUnit_Word)?;
        text_of(&range)
    }
}

fn selected(of: &AccessElement) -> Result<Vec<String>> {
    // SAFETY: live objects of the pattern; every index is below the length.
    unsafe {
        let ranges = pattern(of)?.GetSelection()?;
        (0..ranges.Length()?)
            .map(|i| text_of(&ranges.GetElement(i)?))
            .collect()
    }
}

type Read<T> = std::result::Result<T, PlatformError>;

impl AccessClient {
    /// The text of the element from its start to its end, by units one after another.
    ///
    /// # Errors
    /// [`PlatformError::Win32`] if it has no text or is gone, as in the others.
    pub fn text(&self, of: &AccessElement, by: TextBy) -> Read<Vec<String>> {
        units(of, by).map_err(failed("TextUnit"))
    }

    /// The line where the cursor is.
    ///
    /// # Errors
    /// As [`AccessClient::text`]; also if the cursor is not in view.
    pub fn cursor(&self, of: &AccessElement) -> Read<TextCursor> {
        cursor(of).map_err(failed("GetCaretRange"))
    }

    /// The first time that the element says `wanted`, in any case.
    ///
    /// # Errors
    /// As [`AccessClient::text`]; also if it does not say it.
    pub fn find_text(&self, of: &AccessElement, wanted: &str) -> Read<TextFound> {
        found(of, wanted).map_err(failed("FindText"))
    }

    /// The word at `(x, y)` in screen pixels.
    ///
    /// # Errors
    /// As [`AccessClient::text`].
    pub fn word_at(&self, of: &AccessElement, x: i32, y: i32) -> Read<String> {
        word_at(of, (x, y)).map_err(failed("RangeFromPoint"))
    }

    /// The selected text, in as many pieces as it has; an empty one at the cursor without a
    /// selection.
    ///
    /// # Errors
    /// As [`AccessClient::text`].
    pub fn selected(&self, of: &AccessElement) -> Read<Vec<String>> {
        selected(of).map_err(failed("GetSelection"))
    }
}
