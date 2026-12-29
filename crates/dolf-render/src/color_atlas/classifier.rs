//! Which texts have a colour glyph.

use std::fmt;

use windows::Win32::Foundation::DWRITE_E_NOCOLOR;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_GLYPH_IMAGE_FORMATS, DWRITE_GLYPH_IMAGE_FORMATS_CFF, DWRITE_GLYPH_IMAGE_FORMATS_COLR,
    DWRITE_GLYPH_IMAGE_FORMATS_JPEG, DWRITE_GLYPH_IMAGE_FORMATS_PNG,
    DWRITE_GLYPH_IMAGE_FORMATS_PREMULTIPLIED_B8G8R8A8, DWRITE_GLYPH_IMAGE_FORMATS_TIFF,
    DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE, IDWriteFactory4, IDWriteFont, IDWriteFontFace,
};
use windows::core::Interface;

use super::glyph_run::OneGlyphRun;
use crate::RenderError;
use crate::atlas::GlyphKey;
use crate::gpu::map_err;
use crate::text::{FontSpec, TextSystem};

/// The family colour glyphs are drawn from.
pub(crate) const COLOR_FONT_FAMILY: &str = "Segoe UI Emoji";

/// Glyph image formats requested from `TranslateColorGlyphRun`: everything Direct2D draws
/// without the SVG and `COLRv1` paint-tree paths.
pub(super) fn wanted_formats() -> DWRITE_GLYPH_IMAGE_FORMATS {
    DWRITE_GLYPH_IMAGE_FORMATS(
        DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE.0
            | DWRITE_GLYPH_IMAGE_FORMATS_CFF.0
            | DWRITE_GLYPH_IMAGE_FORMATS_COLR.0
            | DWRITE_GLYPH_IMAGE_FORMATS_PNG.0
            | DWRITE_GLYPH_IMAGE_FORMATS_JPEG.0
            | DWRITE_GLYPH_IMAGE_FORMATS_TIFF.0
            | DWRITE_GLYPH_IMAGE_FORMATS_PREMULTIPLIED_B8G8R8A8.0,
    )
}

/// Whether a layer of this format is a bitmap (`DrawColorBitmapGlyphRun`) rather than an
/// outline (`DrawGlyphRun`).
pub(super) fn is_bitmap_format(format: DWRITE_GLYPH_IMAGE_FORMATS) -> bool {
    let bitmaps = DWRITE_GLYPH_IMAGE_FORMATS_PNG.0
        | DWRITE_GLYPH_IMAGE_FORMATS_JPEG.0
        | DWRITE_GLYPH_IMAGE_FORMATS_TIFF.0
        | DWRITE_GLYPH_IMAGE_FORMATS_PREMULTIPLIED_B8G8R8A8.0;
    format.0 & bitmaps != 0
}

/// The regular face of `COLOR_FONT_FAMILY`, or `None` if it is not installed.
pub(super) fn color_face(text: &TextSystem) -> Result<Option<IDWriteFontFace>, RenderError> {
    let spec = FontSpec {
        family: COLOR_FONT_FAMILY.to_owned(),
        fallback: COLOR_FONT_FAMILY.to_owned(),
        size_px: 1.0,
    };
    match text.resolve(&spec) {
        // SAFETY: plain factory call on a live font.
        Ok(found) => unsafe { found.font.CreateFontFace() }
            .map(Some)
            .map_err(map_err),
        Err(RenderError::FontUnavailable) => Ok(None),
        Err(err) => Err(err),
    }
}

/// The glyph index of `ch` in `face` (0 if the face lacks it).
pub(super) fn glyph_index(face: &IDWriteFontFace, ch: char) -> windows::core::Result<u16> {
    let code_point = u32::from(ch);
    let mut glyph = 0u16;
    // SAFETY: one code point in, one glyph index out; both point to live locals.
    unsafe { face.GetGlyphIndices(&raw const code_point, 1, &raw mut glyph) }?;
    Ok(glyph)
}

/// Decides which characters are drawn from the colour atlas.
///
/// A character is a colour glyph when its cell is wide or the terminal font lacks it, and
/// `COLOR_FONT_FAMILY` has a colour glyph for it. The terminal font and the colour face are
/// loaded on first use, so a screen the terminal font covers loads neither.
#[derive(Default)]
pub(crate) struct ColorClassifier {
    factory: Option<IDWriteFactory4>,
    primary: Option<IDWriteFont>,
    /// The colour face, once `face_loaded` (`None` then: the family is not installed).
    face: Option<IDWriteFontFace>,
    face_loaded: bool,
}

impl fmt::Debug for ColorClassifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ColorClassifier").finish_non_exhaustive()
    }
}

impl ColorClassifier {
    /// Whether `key` is drawn as a colour glyph with `font` as the terminal font. Failures of
    /// DirectWrite count as "not colour" (the glyph is then drawn in grayscale).
    pub(crate) fn is_colour(&mut self, text: &TextSystem, font: &FontSpec, key: GlyphKey) -> bool {
        match self.classify(text, font, key) {
            Ok(colour) => colour,
            Err(err) => {
                tracing::debug!(error = %err, "colour glyph classification failed");
                false
            }
        }
    }

    fn classify(
        &mut self,
        text: &TextSystem,
        font: &FontSpec,
        key: GlyphKey,
    ) -> Result<bool, RenderError> {
        if !key.wide {
            if self.primary.is_none() {
                self.primary = Some(text.resolve(font)?.font);
            }
            if let Some(primary) = &self.primary {
                // SAFETY: plain query on a live font.
                if unsafe { primary.HasCharacter(u32::from(key.ch)) }
                    .map_err(map_err)?
                    .as_bool()
                {
                    return Ok(false);
                }
            }
        }
        if !self.face_loaded {
            self.face = color_face(text)?;
            self.face_loaded = true;
        }
        let Some(face) = &self.face else {
            return Ok(false);
        };
        let glyph = glyph_index(face, key.ch).map_err(map_err)?;
        if glyph == 0 {
            return Ok(false);
        }
        if self.factory.is_none() {
            self.factory = Some(text.factory().cast().map_err(map_err)?);
        }
        let Some(factory) = &self.factory else {
            return Ok(false);
        };
        match OneGlyphRun::new(face, glyph, font.size_px).colour_layers(factory) {
            Ok(_) => Ok(true),
            Err(err) if err.code() == DWRITE_E_NOCOLOR => Ok(false),
            Err(err) => Err(map_err(err)),
        }
    }
}
