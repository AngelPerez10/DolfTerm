//! A `DWRITE_GLYPH_RUN` of one glyph that owns its font face.

use std::mem::ManuallyDrop;

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_GLYPH_RUN, DWRITE_MEASURING_MODE_NATURAL, IDWriteColorGlyphRunEnumerator1,
    IDWriteFactory4, IDWriteFontFace,
};

use super::classifier::wanted_formats;

/// A one-glyph run that owns a reference to its face (released on drop).
pub(super) struct OneGlyphRun {
    pub(super) run: DWRITE_GLYPH_RUN,
    /// The glyph index `run.glyphIndices` points to; boxed so the pointer survives moves.
    _glyph: Box<u16>,
}

impl OneGlyphRun {
    pub(super) fn new(face: &IDWriteFontFace, glyph: u16, em_px: f32) -> OneGlyphRun {
        let glyph = Box::new(glyph);
        let run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(face.clone())),
            fontEmSize: em_px,
            glyphCount: 1,
            glyphIndices: &raw const *glyph,
            glyphAdvances: std::ptr::null(),
            glyphOffsets: std::ptr::null(),
            isSideways: false.into(),
            bidiLevel: 0,
        };
        OneGlyphRun { run, _glyph: glyph }
    }

    /// The colour layers of the run with its baseline at the origin; `DWRITE_E_NOCOLOR` if the
    /// glyph has none in the wanted formats.
    #[expect(
        clippy::default_trait_access,
        reason = "`windows` does not re-export `windows_numerics::Vector2`, so it cannot be named"
    )]
    pub(super) fn colour_layers(
        &self,
        factory: &IDWriteFactory4,
    ) -> windows::core::Result<IDWriteColorGlyphRunEnumerator1> {
        // SAFETY: the run is fully initialised and outlives the call (its face is held by the
        // run, its glyph index by `_glyph`); no description, transform or palette override.
        unsafe {
            factory.TranslateColorGlyphRun(
                Default::default(),
                &raw const self.run,
                None,
                wanted_formats(),
                DWRITE_MEASURING_MODE_NATURAL,
                None,
                0,
            )
        }
    }
}

impl Drop for OneGlyphRun {
    fn drop(&mut self) {
        // SAFETY: `fontFace` was created with a cloned reference in `new` and is dropped once.
        unsafe { ManuallyDrop::drop(&mut self.run.fontFace) };
    }
}
