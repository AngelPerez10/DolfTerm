//! The fonts of the UI: Inter, embedded and loaded into a private collection, and the icon font
//! of the caption buttons from the system collection. One text format per `TextStyle`.

use std::fmt;

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_CLUSTER_METRICS, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_TEXT_METRICS,
    DWRITE_TEXT_RANGE, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteFactory, IDWriteFactory5, IDWriteFontCollection,
    IDWriteInMemoryFontFileLoader, IDWriteTextFormat, IDWriteTextLayout, IDWriteTextLayout1,
    IDWriteTypography,
};
use windows::core::{HSTRING, IUnknown, Interface, w};

use crate::RenderError;
use crate::gpu::{hresult_bits, map_err};
use crate::text::{FontSpec, TextSystem};
use crate::ui::TextStyle;

/// Inter 4 (variable), SIL Open Font License 1.1: see `assets/fonts/Inter-LICENSE.txt`.
static INTER: &[u8] = include_bytes!("../../assets/fonts/InterVariable.ttf");

/// The UI family when Inter cannot be loaded.
const UI_FALLBACK: &str = "Segoe UI Variable Text";
/// The family of the caption glyphs, and its fallback on systems without it.
const GLYPH_FAMILY: &str = "Segoe Fluent Icons";
const GLYPH_FALLBACK: &str = "Segoe MDL2 Assets";

/// Height given to every layout: far more than one line of any style, so nothing is clipped.
const LAYOUT_HEIGHT: f32 = 1024.0;

/// A text layout and its size in DIPs.
#[derive(Clone)]
pub(crate) struct CachedLayout {
    pub(crate) layout: IDWriteTextLayout,
    /// Width of the laid-out text, trailing whitespace included.
    pub(crate) width: f32,
    /// Height of the line.
    pub(crate) height: f32,
}

/// Unregisters the in-memory font file loader of Inter when dropped.
///
/// The loader is registered on the process-wide shared DirectWrite factory, so it must be
/// unregistered once this renderer is done with it (a new `UiRenderer`, for example after a
/// device loss, registers its own). Declared last in `UiFonts`, so the formats and the
/// collection that read the font through it are released first.
struct LoaderRegistration {
    factory: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
}

impl Drop for LoaderRegistration {
    fn drop(&mut self) {
        // SAFETY: the loader was registered on this factory by `load_inter` and is unregistered
        // exactly once, here.
        if let Err(err) = unsafe { self.factory.UnregisterFontFileLoader(&self.loader) } {
            tracing::debug!(
                hresult = hresult_bits(err.code()),
                "font loader unregistration failed"
            );
        }
    }
}

/// The text formats of every `TextStyle` and what they need to create layouts.
///
/// Field order matters: `formats` (which hold the Inter collection) are dropped before
/// `_registration` unregisters the loader the collection reads from.
pub(crate) struct UiFonts {
    factory: IDWriteFactory,
    /// Indexed by `TextStyle::index`.
    formats: Vec<IDWriteTextFormat>,
    /// Tabular figures (`tnum`), applied to every layout.
    typography: IDWriteTypography,
    /// Whether the UI family is the embedded Inter (`false`: the system fallback).
    inter: bool,
    _registration: Option<LoaderRegistration>,
}

impl fmt::Debug for UiFonts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiFonts")
            .field("inter", &self.inter)
            .finish_non_exhaustive()
    }
}

impl UiFonts {
    /// Loads Inter (or, if that fails, uses `Segoe UI Variable Text`) and the icon font, and
    /// creates one format per style: no wrapping, trimmed at character granularity with "…".
    pub(crate) fn new(text: &TextSystem) -> Result<UiFonts, RenderError> {
        let factory = text.factory().clone();
        let (ui_family, collection, registration) = match load_inter(text) {
            Ok((family, collection, registration)) => {
                (family, Some(collection), Some(registration))
            }
            Err(err) => {
                tracing::warn!(
                    hresult = hresult_bits(err.code()),
                    "embedded UI font unavailable; using the system UI font"
                );
                (HSTRING::from(UI_FALLBACK), None, None)
            }
        };
        let inter = collection.is_some();
        let glyph_spec = FontSpec {
            family: GLYPH_FAMILY.to_owned(),
            fallback: GLYPH_FALLBACK.to_owned(),
            size_px: TextStyle::Glyph.size(),
        };
        // Without either icon font the glyphs fall back to whatever DirectWrite finds.
        let glyph_family = text
            .resolve(&glyph_spec)
            .map_or_else(|_| HSTRING::from(GLYPH_FAMILY), |(family, _)| family);

        let mut formats = Vec::with_capacity(TextStyle::ALL.len());
        for style in TextStyle::ALL {
            let (family, fonts) = if style.is_glyph() {
                (&glyph_family, Some(text.fonts()))
            } else {
                // `None` is the system collection, for the fallback family.
                (&ui_family, collection.as_ref())
            };
            formats.push(create_format(&factory, family, fonts, style)?);
        }
        // SAFETY: plain factory calls; the feature record is passed by value.
        let typography = unsafe {
            let typography = factory.CreateTypography().map_err(map_err)?;
            typography
                .AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                })
                .map_err(map_err)?;
            typography
        };
        tracing::debug!(inter, "UI fonts loaded");
        Ok(UiFonts {
            factory,
            formats,
            typography,
            inter,
            _registration: registration,
        })
    }

    /// Lays out `s` in `style` on one line at most `max_width` DIPs wide (cut with "…").
    pub(crate) fn layout(
        &self,
        s: &str,
        style: TextStyle,
        max_width: f32,
    ) -> windows::core::Result<CachedLayout> {
        let wide: Vec<u16> = s.encode_utf16().collect();
        let range = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: u32::try_from(wide.len()).map_err(|_| {
                windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG)
            })?,
        };
        let format = &self.formats[style.index()];
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `wide` and the format outlive the calls; the range covers exactly the text;
        // the out-pointer refers to a live local.
        let layout = unsafe {
            let layout = self
                .factory
                .CreateTextLayout(&wide, format, max_width, LAYOUT_HEIGHT)?;
            layout.SetTypography(&self.typography, range)?;
            let tracking = style.tracking();
            if tracking.abs() > f32::EPSILON {
                layout
                    .cast::<IDWriteTextLayout1>()?
                    .SetCharacterSpacing(0.0, tracking, 0.0, range)?;
            }
            layout.GetMetrics(&raw mut metrics)?;
            layout
        };
        Ok(CachedLayout {
            layout,
            width: metrics.widthIncludingTrailingWhitespace,
            height: metrics.height,
        })
    }

    /// Where each character of `s` starts in `style`, and last where the text ends (see
    /// `Canvas::text_stops`).
    ///
    /// # Errors
    /// The failure of the DirectWrite call.
    pub(crate) fn stops(
        &self,
        s: &str,
        style: TextStyle,
        max_width: f32,
    ) -> windows::core::Result<Vec<f32>> {
        let mut stops = vec![0.0];
        if s.is_empty() {
            return Ok(stops);
        }
        let layout = self.layout(s, style, max_width)?.layout;
        // A cluster holds at least one UTF-16 unit.
        let mut clusters =
            vec![DWRITE_CLUSTER_METRICS::default(); s.chars().map(char::len_utf16).sum()];
        let mut count = 0;
        // SAFETY: the slice is writable for its length, which the call is told, and the
        // out-pointer refers to a live local.
        unsafe { layout.GetClusterMetrics(Some(&mut clusters), &raw mut count)? };
        clusters.truncate(count as usize);
        let mut chars = s.chars();
        let mut x = 0.0_f32;
        for cluster in &clusters {
            let mut units = usize::from(cluster.length);
            let mut held = 0_u16;
            while units > 0 {
                let Some(ch) = chars.next() else { break };
                units = units.saturating_sub(ch.len_utf16());
                held += 1;
            }
            for i in 1..=held {
                stops.push(x + cluster.width.max(0.0) * f32::from(i) / f32::from(held));
            }
            x += cluster.width.max(0.0);
        }
        // Never fewer than promised, whatever DirectWrite counted.
        stops.resize(s.chars().count() + 1, x);
        Ok(stops)
    }

    /// Whether the UI family is the embedded Inter.
    #[cfg(test)]
    pub(crate) fn is_inter(&self) -> bool {
        self.inter
    }
}

/// Loads the embedded Inter into a private collection: in-memory font file loader, font set
/// builder, collection. Returns the family name (as DirectWrite reads it from the font), the
/// collection and the loader registration.
fn load_inter(
    text: &TextSystem,
) -> windows::core::Result<(HSTRING, IDWriteFontCollection, LoaderRegistration)> {
    let factory: IDWriteFactory5 = text.factory().cast()?;
    let size = u32::try_from(INTER.len())
        .map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG))?;
    // The data is `'static`, so it needs no owner to keep it alive; passing one anyway stops
    // DirectWrite from copying the 0.9 MB font into private memory. The system collection is a
    // live object that does not reference this loader, so no reference cycle is created.
    let owner: IUnknown = text.fonts().cast()?;
    // SAFETY: the loader is registered before use and unregistered by `LoaderRegistration`;
    // `INTER` is `'static` and `size` is its exact length; every other call is a plain
    // factory or query call on live objects.
    unsafe {
        let loader = factory.CreateInMemoryFontFileLoader()?;
        factory.RegisterFontFileLoader(&loader)?;
        let registration = LoaderRegistration {
            factory: factory.clone(),
            loader: loader.clone(),
        };
        let file = loader.CreateInMemoryFontFileReference(
            &factory,
            INTER.as_ptr().cast(),
            size,
            &owner,
        )?;
        let builder = factory.CreateFontSetBuilder()?;
        builder.AddFontFile(&file)?;
        let set = builder.CreateFontSet()?;
        let collection = factory.CreateFontCollectionFromFontSet(&set)?;
        if collection.GetFontFamilyCount() == 0 {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        let names = collection.GetFontFamily(0)?.GetFamilyNames()?;
        let len = names.GetStringLength(0)?;
        let mut buf = vec![0u16; len as usize + 1];
        names.GetString(0, &mut buf)?;
        buf.truncate(len as usize);
        Ok((HSTRING::from_wide(&buf), collection.cast()?, registration))
    }
}

fn create_format(
    factory: &IDWriteFactory,
    family: &HSTRING,
    fonts: Option<&IDWriteFontCollection>,
    style: TextStyle,
) -> Result<IDWriteTextFormat, RenderError> {
    let trimming = DWRITE_TRIMMING {
        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
        delimiter: 0,
        delimiterCount: 0,
    };
    // SAFETY: `family` and the locale are NUL-terminated strings that outlive the calls; the
    // trimming record is a live local.
    unsafe {
        let format = factory
            .CreateTextFormat(
                family,
                fonts,
                DWRITE_FONT_WEIGHT(style.weight()),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size(),
                w!("en-us"),
            )
            .map_err(map_err)?;
        format
            .SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)
            .map_err(map_err)?;
        let ellipsis = factory
            .CreateEllipsisTrimmingSign(&format)
            .map_err(map_err)?;
        format
            .SetTrimming(&raw const trimming, &ellipsis)
            .map_err(map_err)?;
        Ok(format)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE};

    use super::UiFonts;
    use crate::text::TextSystem;
    use crate::ui::TextStyle;

    fn fonts() -> UiFonts {
        UiFonts::new(&TextSystem::new().unwrap()).unwrap()
    }

    #[test]
    fn inter_is_loaded_from_the_embedded_file() {
        assert!(fonts().is_inter());
    }

    #[test]
    fn figures_are_tabular() {
        let f = fonts();
        let ones = f.layout("1111", TextStyle::Body, 1000.0).unwrap().width;
        let zeros = f.layout("0000", TextStyle::Body, 1000.0).unwrap().width;
        assert!((ones - zeros).abs() < 0.01, "{ones} vs {zeros}");
    }

    /// Checks that `style` adds `per_char` DIPs after each character of `text`.
    fn assert_tracking(style: TextStyle, text: &str, per_char: f32) {
        let f = fonts();
        let tracked = f.layout(text, style, 1000.0).unwrap().width;
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: the same format and typography as `style`, laid out without the tracking;
        // every pointer refers to a live local.
        let plain = unsafe {
            let layout = f
                .factory
                .CreateTextLayout(&wide, &f.formats[style.index()], 1000.0, 100.0)
                .unwrap();
            let range = DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: u32::try_from(wide.len()).unwrap(),
            };
            layout.SetTypography(&f.typography, range).unwrap();
            layout.GetMetrics(&raw mut metrics).unwrap();
            metrics.widthIncludingTrailingWhitespace
        };
        #[expect(clippy::cast_precision_loss, reason = "a short test string")]
        let expected = per_char * wide.len() as f32;
        assert!(
            (tracked - plain - expected).abs() < 0.05,
            "{style:?}: tracked {tracked}, plain {plain}"
        );
    }

    #[test]
    fn label_tracking_adds_spacing_after_each_character() {
        assert_tracking(TextStyle::Label, "SESSIONS", 0.6);
    }

    #[test]
    fn kpi_tracking_tightens_each_character() {
        assert_tracking(TextStyle::Kpi, "61.3M", -0.32);
    }

    #[test]
    fn stops_follow_every_character() {
        let f = fonts();
        assert_eq!(f.stops("", TextStyle::Body, 1000.0).unwrap(), [0.0]);
        // An accent on its own (the same cluster as its letter), a surrogate pair, a space.
        let text = "ae\u{301} \u{1F600}b";
        let stops = f.stops(text, TextStyle::Body, 1000.0).unwrap();
        assert_eq!(stops.len(), text.chars().count() + 1);
        assert!(stops.windows(2).all(|w| w[0] <= w[1]), "{stops:?}");
        let width = f.layout(text, TextStyle::Body, 1000.0).unwrap().width;
        let end = stops.last().unwrap();
        assert!((end - width).abs() < 0.01, "{end} vs {width}");
        // The start of a character is where the text before it ends.
        let before = f
            .layout("ae\u{301}", TextStyle::Body, 1000.0)
            .unwrap()
            .width;
        assert!((stops[3] - before).abs() < 0.5, "{} vs {before}", stops[3]);
    }

    #[test]
    fn text_wider_than_the_layout_is_trimmed() {
        let f = fonts();
        let full = f
            .layout("a very long tab title here", TextStyle::Body, 1000.0)
            .unwrap();
        let cut = f
            .layout("a very long tab title here", TextStyle::Body, 60.0)
            .unwrap();
        assert!(full.width > 60.0, "{}", full.width);
        assert!(cut.width > 0.0 && cut.width <= 60.0, "{}", cut.width);
        assert!((cut.height - full.height).abs() < 0.01);
    }
}
