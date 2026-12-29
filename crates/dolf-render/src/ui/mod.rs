//! The UI canvas: a safe immediate-mode drawing surface for the window chrome (title bar, tabs,
//! sidebar), drawn with Direct2D over what the grid renderer left in the target.
//!
//! Every coordinate and size is in DIPs (device-independent pixels, 1/96 inch); the renderer
//! scales them by `dpi / 96`. Text uses Geist (embedded, see `fonts`) or, for the caption
//! glyphs, Segoe Fluent Icons.

mod canvas;
mod fonts;
mod logos;
mod text;

pub use canvas::UiRenderer;

/// A rectangle in DIPs: top-left corner `(x, y)`, width `w` and height `h`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RectF {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl RectF {
    /// Whether `p` lies inside: left and top edges included, right and bottom excluded, so
    /// adjacent rectangles never both contain a point.
    #[must_use]
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h
    }

    /// The rectangle shrunk by `d` on every side (grown if `d` is negative). The size never
    /// goes below zero.
    #[must_use]
    pub fn inset(&self, d: f32) -> RectF {
        RectF {
            x: self.x + d,
            y: self.y + d,
            w: (self.w - 2.0 * d).max(0.0),
            h: (self.h - 2.0 * d).max(0.0),
        }
    }
}

/// An opaque colour as `0xRRGGBB` (the top byte is ignored).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    /// The colour as normalised `(r, g, b)`.
    fn rgb_f32(self) -> (f32, f32, f32) {
        let [_, r, g, b] = self.0.to_be_bytes();
        let channel = |v: u8| f32::from(v) / 255.0;
        (channel(r), channel(g), channel(b))
    }
}

/// The text styles, in DIP size / weight. What stands out does it by its colour first and one step
/// of weight, never with a bold one (E19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextStyle {
    /// Geist 15 / 500.
    Title,
    /// Geist 13 / 400.
    Body,
    /// Geist 13 / 500.
    BodySemi,
    /// Geist 14 / 500.
    BodyMed,
    /// Geist 12 / 400.
    Small,
    /// Geist 12 / 500.
    Label,
    /// Geist 11 / 400.
    Tiny,
    /// Geist 32 / 500, with -0.32 DIP of spacing after each character: the Agent usage KPIs.
    Kpi,
    /// Geist 20 / 500, with -0.2 DIP of spacing after each character: the KPIs of a narrow view.
    KpiSmall,
    /// Segoe Fluent Icons (fallback Segoe MDL2 Assets) 10: caption button glyphs.
    Glyph,
    /// Segoe Fluent Icons (fallback Segoe MDL2 Assets) 16.
    GlyphLarge,
}

impl TextStyle {
    /// Every style, in declaration order (the index of a style in this array is its format).
    pub(crate) const ALL: [TextStyle; 11] = [
        TextStyle::Title,
        TextStyle::Body,
        TextStyle::BodySemi,
        TextStyle::BodyMed,
        TextStyle::Small,
        TextStyle::Label,
        TextStyle::Tiny,
        TextStyle::Kpi,
        TextStyle::KpiSmall,
        TextStyle::Glyph,
        TextStyle::GlyphLarge,
    ];

    /// Index of the style in `ALL`.
    pub(crate) fn index(self) -> usize {
        self as usize
    }

    /// Em size in DIPs.
    pub(crate) fn size(self) -> f32 {
        match self {
            TextStyle::Title => 15.0,
            TextStyle::Body | TextStyle::BodySemi => 13.0,
            TextStyle::BodyMed => 14.0,
            TextStyle::Small | TextStyle::Label => 12.0,
            TextStyle::Tiny => 11.0,
            TextStyle::Kpi => 32.0,
            TextStyle::KpiSmall => 20.0,
            TextStyle::Glyph => 10.0,
            TextStyle::GlyphLarge => 16.0,
        }
    }

    /// OpenType weight (100-900).
    pub(crate) fn weight(self) -> i32 {
        match self {
            TextStyle::Title
            | TextStyle::BodySemi
            | TextStyle::BodyMed
            | TextStyle::Label
            | TextStyle::Kpi
            | TextStyle::KpiSmall => 500,
            TextStyle::Body
            | TextStyle::Small
            | TextStyle::Tiny
            | TextStyle::Glyph
            | TextStyle::GlyphLarge => 400,
        }
    }

    /// Extra spacing after each character, in DIPs (negative: tighter).
    pub(crate) fn tracking(self) -> f32 {
        match self {
            TextStyle::Kpi => -0.32,
            TextStyle::KpiSmall => -0.2,
            _ => 0.0,
        }
    }

    /// Whether the style uses the icon font instead of Geist.
    pub(crate) fn is_glyph(self) -> bool {
        matches!(self, TextStyle::Glyph | TextStyle::GlyphLarge)
    }
}

/// Horizontal alignment of text inside its rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// Left edge.
    Start,
    /// Centred.
    Center,
    /// Right edge.
    End,
}

/// The logos the chrome can draw.
///
/// `Terminal` is the terminal glyph of the prototype, built from primitives; the others are the
/// logos of agents and languages, rasterised on the CPU into an atlas the first time they are
/// drawn at a size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogoId {
    /// Claude Code.
    Claude,
    /// Codex CLI.
    OpenAi,
    /// Gemini CLI.
    Gemini,
    /// Antigravity.
    Antigravity,
    /// Grok.
    Grok,
    /// GitHub Copilot.
    Copilot,
    /// opencode.
    Opencode,
    /// Junie.
    Junie,
    /// The languages of a project.
    Rust,
    Go,
    Python,
    TypeScript,
    JavaScript,
    /// A plain terminal: a rounded rectangle with a `>` prompt.
    Terminal,
}

/// An immediate-mode drawing surface. Everything is in DIPs; nothing is retained between frames
/// except the cached text layouts.
pub trait Canvas {
    /// Fills `r` with `c`; the edges are snapped to device pixels.
    fn fill_rect(&mut self, r: RectF, c: Color);
    /// Fills `r` with rounded corners of `radius`.
    fn fill_round_rect(&mut self, r: RectF, radius: f32, c: Color);
    /// Strokes the inside of `r` with rounded corners: the stroke, `width` DIPs wide (at least
    /// one device pixel), lies entirely within `r`.
    fn stroke_round_rect(&mut self, r: RectF, radius: f32, width: f32, c: Color);
    /// A straight line with flat ends. Horizontal and vertical lines are aligned to the pixel
    /// grid so a 1 DIP line at 96 DPI covers exactly one pixel row or column.
    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, c: Color);
    /// Draws `s` on one line, vertically centred in `r` and aligned horizontally by `align`; if
    /// it is wider than `r`, it is cut with "…" to fit in `r.w` rounded down to whole DIPs.
    /// Returns the width drawn, in DIPs (never more than `r.w`).
    fn text(&mut self, r: RectF, s: &str, style: TextStyle, c: Color, align: Align) -> f32;
    /// The width `s` takes in `style`, untrimmed, rounded up to whole DIPs: `text` in a
    /// rectangle at least that wide draws `s` whole.
    fn measure(&mut self, s: &str, style: TextStyle) -> f32;
    /// Where each character of `s` (one line) starts in `style`, in DIPs from the start of the
    /// text and not rounded, and last where the text ends: always one more than `s` has
    /// characters, never decreasing. The characters of a cluster (an accent, a ligature) share
    /// its width evenly. For a caret and a selection; the text runs left to right in the order
    /// it is stored, whatever its script.
    ///
    /// By default from [`Canvas::measure`], so to whole DIPs; the renderer's canvas asks
    /// DirectWrite.
    fn text_stops(&mut self, s: &str, style: TextStyle) -> Vec<f32> {
        let starts: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
        let mut stops: Vec<f32> = starts
            .into_iter()
            .map(|i| self.measure(&s[..i], style))
            .collect();
        stops.push(self.measure(s, style));
        stops
    }
    /// Draws the logo `id` fitted to the square of `r` (its smaller side), centred and aligned to
    /// device pixels. Monochrome logos and the terminal glyph use the text colour `#ededed`.
    fn logo(&mut self, id: LogoId, r: RectF);
    /// Device pixels per DIP (`dpi / 96`), to align thin lines to pixels.
    fn scale(&self) -> f32;
}

#[cfg(test)]
mod tests {
    use super::{Color, TextStyle};

    #[test]
    fn styles_have_the_sizes_and_weights_of_the_spec() {
        for (i, style) in TextStyle::ALL.iter().enumerate() {
            assert_eq!(style.index(), i);
        }
        assert_eq!(
            (TextStyle::Title.size(), TextStyle::Title.weight()),
            (15.0, 500)
        );
        assert_eq!(
            (TextStyle::Label.size(), TextStyle::Label.weight()),
            (12.0, 500)
        );
        assert!(
            TextStyle::ALL
                .iter()
                .all(|s| matches!(s.weight(), 400 | 500))
        );
        assert_eq!(
            (TextStyle::Kpi.size(), TextStyle::Kpi.weight()),
            (32.0, 500)
        );
        assert!((TextStyle::Kpi.tracking() + 0.32).abs() < f32::EPSILON);
        assert_eq!(TextStyle::Body.tracking(), 0.0);
        assert!(TextStyle::Glyph.is_glyph() && TextStyle::GlyphLarge.is_glyph());
        assert!(!TextStyle::Tiny.is_glyph());
    }

    #[test]
    fn colors_are_opaque_rgb() {
        assert_eq!(Color(0x00ff_8000).rgb_f32(), (1.0, 128.0 / 255.0, 0.0));
        // The top byte is not alpha: it is ignored.
        assert_eq!(Color(0xff00_0000).rgb_f32(), (0.0, 0.0, 0.0));
    }
}
