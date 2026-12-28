//! A [`Canvas`] that records what is drawn, to test the chrome without a GPU.
//!
//! Text is measured deterministically: every character is 7 DIP wide at 13 DIP (the `Body`
//! size), scaled by the size of the style, and the total is rounded up to whole DIPs as the
//! real canvas does. `text` returns the measured width capped at the
//! rectangle width rounded down, like the real canvas.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

/// Width of one character at 13 DIP.
const CHAR_W: f32 = 7.0;

/// One drawing call, with its arguments.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    FillRect {
        r: RectF,
        c: Color,
    },
    FillRoundRect {
        r: RectF,
        radius: f32,
        c: Color,
    },
    StrokeRoundRect {
        r: RectF,
        radius: f32,
        width: f32,
        c: Color,
    },
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        c: Color,
    },
    Text {
        r: RectF,
        s: String,
        style: TextStyle,
        c: Color,
        align: Align,
        /// The width `text` returned.
        drawn: f32,
    },
    Logo {
        id: LogoId,
        r: RectF,
    },
}

/// Records every drawing call in [`RecordingCanvas::ops`].
#[derive(Debug, Clone)]
pub struct RecordingCanvas {
    pub ops: Vec<Op>,
    /// How many texts were measured.
    pub measured: usize,
    scale: f32,
}

impl RecordingCanvas {
    /// An empty recording at `scale` device pixels per DIP.
    #[must_use]
    pub fn new(scale: f32) -> Self {
        Self {
            ops: Vec::new(),
            measured: 0,
            scale,
        }
    }

    /// The width of one character in `style`.
    #[must_use]
    pub fn char_width(style: TextStyle) -> f32 {
        CHAR_W * size(style) / 13.0
    }

    /// Every `text` call whose string is `s`.
    pub fn texts_of<'a>(&'a self, s: &'a str) -> impl Iterator<Item = &'a Op> + 'a {
        self.ops
            .iter()
            .filter(move |op| matches!(op, Op::Text { s: t, .. } if t == s))
    }

    /// Whether some `text` call drew `s`.
    #[must_use]
    pub fn has_text(&self, s: &str) -> bool {
        self.texts_of(s).next().is_some()
    }

    /// The rectangles and colours of every fill (plain or rounded).
    pub fn fills(&self) -> impl Iterator<Item = (RectF, Color)> + '_ {
        self.ops.iter().filter_map(|op| match *op {
            Op::FillRect { r, c } | Op::FillRoundRect { r, c, .. } => Some((r, c)),
            _ => None,
        })
    }
}

impl Canvas for RecordingCanvas {
    fn fill_rect(&mut self, r: RectF, c: Color) {
        self.ops.push(Op::FillRect { r, c });
    }

    fn fill_round_rect(&mut self, r: RectF, radius: f32, c: Color) {
        self.ops.push(Op::FillRoundRect { r, radius, c });
    }

    fn stroke_round_rect(&mut self, r: RectF, radius: f32, width: f32, c: Color) {
        self.ops.push(Op::StrokeRoundRect {
            r,
            radius,
            width,
            c,
        });
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, c: Color) {
        self.ops.push(Op::Line { from, to, width, c });
    }

    fn text(&mut self, r: RectF, s: &str, style: TextStyle, c: Color, align: Align) -> f32 {
        let drawn = self.measure(s, style).min(r.w.max(0.0).floor());
        self.ops.push(Op::Text {
            r,
            s: s.to_owned(),
            style,
            c,
            align,
            drawn,
        });
        drawn
    }

    fn measure(&mut self, s: &str, style: TextStyle) -> f32 {
        self.measured += 1;
        #[allow(clippy::cast_precision_loss)]
        let n = s.chars().count() as f32;
        // Rounded up to whole DIPs, like the real canvas.
        (n * Self::char_width(style)).ceil()
    }

    fn text_stops(&mut self, s: &str, style: TextStyle) -> Vec<f32> {
        let mut x = 0.0;
        let mut stops = vec![x];
        for _ in s.chars() {
            x += Self::char_width(style);
            stops.push(x);
        }
        stops
    }

    fn logo(&mut self, id: LogoId, r: RectF) {
        self.ops.push(Op::Logo { id, r });
    }

    fn scale(&self) -> f32 {
        self.scale
    }
}

/// Em size of `style` in DIPs (as in `dolf-render`, where it is private).
fn size(style: TextStyle) -> f32 {
    match style {
        TextStyle::Title => 15.0,
        TextStyle::Body | TextStyle::BodySemi => 13.0,
        TextStyle::BodyMed => 14.0,
        TextStyle::Small => 12.0,
        TextStyle::Label => 11.5,
        TextStyle::Tiny => 11.0,
        TextStyle::Kpi => 32.0,
        TextStyle::KpiSmall => 20.0,
        TextStyle::Glyph => 10.0,
        TextStyle::GlyphLarge => 16.0,
    }
}
