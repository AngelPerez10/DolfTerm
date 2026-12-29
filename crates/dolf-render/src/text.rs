//! DirectWrite text system: font lookup with fallback and pixel-snapped cell metrics.

use std::fmt;
use std::rc::Rc;

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_METRICS, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_GLYPH_METRICS, DWriteCreateFactory,
    IDWriteFactory, IDWriteFont, IDWriteFontCollection,
};
use windows::core::{BOOL, HSTRING};

use crate::RenderError;
use crate::embedded::{EmbeddedFonts, GRID_FAMILY};
use crate::gpu::{hresult_bits, map_err};

/// Character whose advance defines the cell width (the grid fonts are monospaced).
const WIDTH_REFERENCE: char = '0';

/// A font request: a family, the family used when it is missing, and the em size.
#[derive(Debug, Clone, PartialEq)]
pub struct FontSpec {
    /// Preferred family name, embedded (see `embedded`) or installed.
    pub family: String,
    /// Family used when `family` is neither.
    pub fallback: String,
    /// Em size in physical pixels.
    pub size_px: f32,
}

impl FontSpec {
    /// The terminal font of the spec: `JetBrains Mono` 14 DIP, falling back to Consolas, at `dpi`.
    #[must_use]
    pub fn terminal(dpi: u32) -> FontSpec {
        #[expect(
            clippy::cast_precision_loss,
            reason = "DPI values are tiny compared with the 24-bit mantissa of f32"
        )]
        let dpi = dpi as f32;
        FontSpec {
            family: GRID_FAMILY.to_owned(),
            fallback: "Consolas".to_owned(),
            size_px: 14.0 * dpi / 96.0,
        }
    }
}

/// Size of a grid cell and the vertical positions inside it, in physical pixels.
///
/// Every field is a whole number of pixels: the grid shader requires pixel-snapped values
/// (`shaders/grid.hlsl`, `GridConstants`). Positions are measured from the top of the cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellMetrics {
    /// Cell width (advance of the font's digits).
    pub width_px: f32,
    /// Cell height (line height: ascent + descent + line gap).
    pub height_px: f32,
    /// Baseline, from the top of the cell.
    pub baseline_px: f32,
    /// First underline row, from the top of the cell.
    pub underline_y_px: f32,
    /// Underline thickness (at least 1); also used for strike-through and cursor bars.
    pub underline_h_px: f32,
    /// First strike-through row, from the top of the cell.
    pub strike_y_px: f32,
}

/// The DirectWrite factory, the system font collection and the embedded fonts. Cloning shares
/// them. Whoever keeps something made from a font keeps one too, declared after it: the embedded
/// ones are read through it.
#[derive(Clone)]
pub struct TextSystem {
    factory: IDWriteFactory,
    fonts: IDWriteFontCollection,
    /// `None` if they could not be loaded: the system ones are used instead.
    embedded: Option<Rc<EmbeddedFonts>>,
}

/// A family that was found.
pub(crate) struct Resolved {
    /// Its name and the collection it is in, which `IDWriteTextFormat` needs.
    pub(crate) family: HSTRING,
    pub(crate) fonts: IDWriteFontCollection,
    /// Its regular face.
    pub(crate) font: IDWriteFont,
}

impl fmt::Debug for TextSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextSystem").finish_non_exhaustive()
    }
}

impl TextSystem {
    /// Creates the shared DirectWrite factory and loads the system font collection and the embedded
    /// fonts; without these, a warning is logged and the system ones are used.
    ///
    /// # Errors
    /// `RenderError::Hresult` if DirectWrite fails.
    pub fn new() -> Result<TextSystem, RenderError> {
        // SAFETY: creating the shared factory has no preconditions.
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.map_err(map_err)?;
        let mut fonts = None;
        // SAFETY: the out-pointer refers to a live local.
        unsafe { factory.GetSystemFontCollection(&raw mut fonts, false) }.map_err(map_err)?;
        let fonts = fonts.ok_or(RenderError::Hresult(hresult_bits(
            windows::Win32::Foundation::E_POINTER,
        )))?;
        let embedded = match EmbeddedFonts::load(&factory, &fonts) {
            Ok(embedded) => Some(Rc::new(embedded)),
            Err(err) => {
                tracing::warn!(
                    hresult = hresult_bits(err.code()),
                    "embedded fonts unavailable; using the system fonts"
                );
                None
            }
        };
        Ok(TextSystem {
            factory,
            fonts,
            embedded,
        })
    }

    /// The pixel-snapped cell metrics of `font` (its `fallback` family if `family` is missing).
    ///
    /// # Errors
    /// `RenderError::FontUnavailable` if there is neither family, or if the resolved font has
    /// no glyph for the width reference character (`0`);
    /// `RenderError::Hresult(E_INVALIDARG)` if `size_px` is not a positive finite number;
    /// `RenderError::Hresult` if DirectWrite fails.
    pub fn cell_metrics(&self, font: &FontSpec) -> Result<CellMetrics, RenderError> {
        let dw_font = self.resolve(font)?.font;
        let mut fm = DWRITE_FONT_METRICS::default();
        // SAFETY: the out-pointer refers to a live local.
        unsafe { dw_font.GetMetrics(&raw mut fm) };
        // SAFETY: plain factory call on a live font.
        let face = unsafe { dw_font.CreateFontFace() }.map_err(map_err)?;
        let code_point = u32::from(WIDTH_REFERENCE);
        let mut glyph = 0u16;
        // SAFETY: one code point in, one glyph index out; both point to live locals.
        unsafe { face.GetGlyphIndices(&raw const code_point, 1, &raw mut glyph) }
            .map_err(map_err)?;
        let glyph = reference_glyph(glyph)?;
        let mut gm = DWRITE_GLYPH_METRICS::default();
        // SAFETY: one glyph index in, one metrics record out; both point to live locals.
        unsafe { face.GetDesignGlyphMetrics(&raw const glyph, 1, &raw mut gm, false) }
            .map_err(map_err)?;
        Ok(snap_metrics(&fm, gm.advanceWidth, font.size_px))
    }

    /// Whether the family resolved for `font` (`family`, else `fallback`) has a glyph for `ch`
    /// itself, without system font fallback.
    ///
    /// # Errors
    /// As `cell_metrics`.
    pub fn has_glyph(&self, font: &FontSpec, ch: char) -> Result<bool, RenderError> {
        let dw_font = self.resolve(font)?.font;
        // SAFETY: plain query on a live font.
        let has = unsafe { dw_font.HasCharacter(u32::from(ch)) }.map_err(map_err)?;
        Ok(has.as_bool())
    }

    /// Finds the family to use for `font` (`family`, else `fallback`), each among the embedded
    /// fonts first and then among the installed ones.
    pub(crate) fn resolve(&self, font: &FontSpec) -> Result<Resolved, RenderError> {
        if !(font.size_px.is_finite() && font.size_px > 0.0) {
            return Err(RenderError::Hresult(hresult_bits(E_INVALIDARG)));
        }
        let embedded = self.embedded.as_deref().map(EmbeddedFonts::collection);
        for name in [&font.family, &font.fallback] {
            let family = HSTRING::from(name.as_str());
            for fonts in embedded.into_iter().chain([&self.fonts]) {
                if let Some(font) = regular_face(fonts, &family)? {
                    return Ok(Resolved {
                        family,
                        fonts: fonts.clone(),
                        font,
                    });
                }
            }
        }
        Err(RenderError::FontUnavailable)
    }

    pub(crate) fn factory(&self) -> &IDWriteFactory {
        &self.factory
    }
}

/// The regular face of `family` in `fonts`; `None` if it is not there.
fn regular_face(
    fonts: &IDWriteFontCollection,
    family: &HSTRING,
) -> Result<Option<IDWriteFont>, RenderError> {
    let mut index = 0u32;
    let mut exists = BOOL(0);
    // SAFETY: `family` is a NUL-terminated string that outlives the call; the out-pointers refer to
    // live locals.
    unsafe { fonts.FindFamilyName(family, &raw mut index, &raw mut exists) }.map_err(map_err)?;
    if !exists.as_bool() {
        return Ok(None);
    }
    // SAFETY: `index` was just returned by `FindFamilyName` on this collection.
    let font = unsafe {
        fonts.GetFontFamily(index).and_then(|family| {
            family.GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )
        })
    };
    font.map(Some).map_err(map_err)
}

/// The glyph index of `WIDTH_REFERENCE` in the resolved font. Index 0 is `.notdef`: the font
/// lacks the character, so its advance cannot define the cell width.
fn reference_glyph(index: u16) -> Result<u16, RenderError> {
    if index == 0 {
        Err(RenderError::FontUnavailable)
    } else {
        Ok(index)
    }
}

/// Converts design-unit metrics to whole-pixel cell metrics at an em size of `size_px`.
///
/// Baseline and line height are rounded the way Windows Terminal does (baseline at
/// `round(ascent + gap / 2)`, height at `round(baseline + descent + gap / 2)`), so glyphs keep
/// their natural position; underline and strike-through are clamped inside the cell.
fn snap_metrics(fm: &DWRITE_FONT_METRICS, advance: u32, size_px: f32) -> CellMetrics {
    let scale = size_px / f32::from(fm.designUnitsPerEm.max(1));
    #[expect(
        clippy::cast_precision_loss,
        reason = "glyph advances in design units are far below 2^24"
    )]
    let width = (advance as f32 * scale).round().max(1.0);
    let ascent = f32::from(fm.ascent) * scale;
    let descent = f32::from(fm.descent) * scale;
    let half_gap = f32::from(fm.lineGap) * scale / 2.0;
    let baseline = (ascent + half_gap).round().max(1.0);
    let height = (baseline + descent + half_gap).round().max(baseline + 1.0);

    let bar = (f32::from(fm.underlineThickness) * scale).round().max(1.0);
    // Positions are offsets above the baseline of the top of each stroke (OpenType convention).
    let underline_y = (baseline - f32::from(fm.underlinePosition) * scale)
        .round()
        .clamp(baseline, (height - bar).max(baseline));
    let strike_y = (baseline - f32::from(fm.strikethroughPosition) * scale)
        .round()
        .clamp(0.0, baseline - 1.0);
    // A cell too short for the bar below the baseline: shrink the bar to fit.
    let bar = bar.min(height - underline_y).max(1.0);
    CellMetrics {
        width_px: width,
        height_px: height,
        baseline_px: baseline,
        underline_y_px: underline_y,
        underline_h_px: bar,
        strike_y_px: strike_y,
    }
}

#[cfg(test)]
mod tests {
    use super::{reference_glyph, snap_metrics};
    use crate::RenderError;
    use windows::Win32::Graphics::DirectWrite::DWRITE_FONT_METRICS;

    fn cascadia_like() -> DWRITE_FONT_METRICS {
        DWRITE_FONT_METRICS {
            designUnitsPerEm: 2048,
            ascent: 1900,
            descent: 480,
            lineGap: 0,
            capHeight: 1420,
            xHeight: 1060,
            underlinePosition: -350,
            underlineThickness: 100,
            strikethroughPosition: 530,
            strikethroughThickness: 100,
        }
    }

    #[test]
    fn a_font_without_the_width_reference_glyph_is_unavailable() {
        // Glyph index 0 is .notdef: the font has no '0', so its advance says nothing.
        assert!(matches!(
            reference_glyph(0),
            Err(RenderError::FontUnavailable)
        ));
        assert!(matches!(reference_glyph(19), Ok(19)));
    }

    #[test]
    fn metrics_are_snapped_to_whole_pixels() {
        let m = snap_metrics(&cascadia_like(), 1200, 14.0);
        // 1200 / 2048 * 14 = 8.2; ascent 12.99; descent 3.28.
        assert_eq!(m.width_px, 8.0);
        assert_eq!(m.baseline_px, 13.0);
        assert_eq!(m.height_px, 16.0);
        assert_eq!(m.underline_h_px, 1.0);
        assert_eq!(m.underline_y_px, 15.0);
        assert_eq!(m.strike_y_px, 9.0);
    }

    #[test]
    fn underline_is_clamped_inside_the_cell() {
        let fm = DWRITE_FONT_METRICS {
            underlinePosition: -2000,
            underlineThickness: 400,
            strikethroughPosition: 5000,
            ..cascadia_like()
        };
        let m = snap_metrics(&fm, 1200, 14.0);
        assert!(m.underline_y_px + m.underline_h_px <= m.height_px, "{m:?}");
        assert!(m.underline_y_px >= m.baseline_px, "{m:?}");
        assert!(m.strike_y_px >= 0.0, "{m:?}");
    }

    #[test]
    fn degenerate_fonts_still_give_a_usable_cell() {
        let fm = DWRITE_FONT_METRICS {
            designUnitsPerEm: 0,
            ascent: 0,
            descent: 0,
            ..cascadia_like()
        };
        let m = snap_metrics(&fm, 0, 14.0);
        assert!(m.width_px >= 1.0 && m.height_px > m.baseline_px, "{m:?}");
        assert!(m.underline_y_px + m.underline_h_px <= m.height_px, "{m:?}");
    }
}
