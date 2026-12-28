//! The lines of a field's text: where every character falls, where a long line wraps and how far
//! a field of one line scrolls.

use std::ops::Range;

use dolf_render::{Canvas, TextStyle};
use unicode_segmentation::UnicodeSegmentation;

/// One drawn line of the shown text.
#[derive(Clone, PartialEq)]
pub(super) struct Line {
    /// Its bytes in the shown text, without the line break.
    pub(super) range: Range<usize>,
    /// It was wrapped: the next line continues it without a line break.
    pub(super) wrapped: bool,
    /// Every grapheme boundary of the line (at least one) and its distance from the line's
    /// left edge, in DIPs.
    pub(super) stops: Vec<(usize, f32)>,
}

impl Line {
    /// Distance of the boundary `at` from the line's left edge (its end's, past it).
    pub(super) fn x(&self, at: usize) -> f32 {
        self.stops
            .iter()
            .find(|(i, _)| *i >= at)
            .or(self.stops.last())
            .map_or(0.0, |&(_, x)| x)
    }

    /// The last caret position of the line: a wrapped line's end is the next line's start, so
    /// its last one is before its last character.
    pub(super) fn end(&self) -> usize {
        let back = usize::from(self.wrapped && self.stops.len() > 1);
        self.stops
            .iter()
            .rev()
            .nth(back)
            .map_or(self.range.end, |&(i, _)| i)
    }

    /// The caret position nearest to `x`.
    pub(super) fn nearest(&self, x: f32) -> usize {
        let end = self.end();
        self.stops
            .iter()
            .take_while(|(i, _)| *i <= end)
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map_or(self.range.start, |&(i, _)| i)
    }
}

/// The boundaries of the graphemes of `line` (which starts at byte `offset`) and where the
/// canvas puts them.
fn grapheme_stops(
    c: &mut dyn Canvas,
    line: &str,
    offset: usize,
    style: TextStyle,
) -> Vec<(usize, f32)> {
    let xs = if line.is_empty() {
        vec![0.0]
    } else {
        c.text_stops(line, style)
    };
    let mut stops = Vec::with_capacity(xs.len());
    stops.push((offset, 0.0));
    let mut chars = 0;
    for (i, g) in line.grapheme_indices(true) {
        chars += g.chars().count();
        let x = xs.get(chars).or(xs.last()).copied().unwrap_or(0.0);
        stops.push((offset + i + g.len(), x));
    }
    stops
}

/// The hard line with the boundaries `stops` as lines at most `width` wide, broken after a space
/// where there is one (the spaces at a break may reach past the width), else between two
/// graphemes.
fn wrap(shown: &str, stops: &[(usize, f32)], width: f32) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = 0;
    let line = |from: usize, to: usize, wrapped: bool| {
        let (first, x0) = stops[from];
        Line {
            range: first..stops[to].0,
            wrapped,
            stops: stops[from..=to].iter().map(|&(i, x)| (i, x - x0)).collect(),
        }
    };
    let last = stops.len() - 1;
    let mut after_space = None;
    let mut k = 1;
    while k <= last {
        let space = shown
            .get(stops[k - 1].0..stops[k].0)
            .is_some_and(|g| g.chars().all(char::is_whitespace));
        if !space && stops[k].1 - stops[start].1 > width && k > start + 1 {
            let at = after_space.unwrap_or(k - 1);
            lines.push(line(start, at, true));
            start = at;
            after_space = None;
            k = start + 1;
            continue;
        }
        if space {
            after_space = Some(k);
        }
        k += 1;
    }
    lines.push(line(start, last, false));
    lines
}

/// Every line of `shown`; wrapped to `width` in a field of several lines.
pub(super) fn break_lines(
    c: &mut dyn Canvas,
    shown: &str,
    style: TextStyle,
    width: Option<f32>,
) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut offset = 0;
    for hard in shown.split('\n') {
        let stops = grapheme_stops(c, hard, offset, style);
        lines.extend(wrap(shown, &stops, width.unwrap_or(f32::INFINITY)));
        offset += hard.len() + 1;
    }
    lines
}

/// The first drawn byte of a field of one line `width` wide: as in the last frame (`before`)
/// while the caret stays in sight and no room is wasted at the right.
pub(super) fn scroll_to(line: &Line, caret: usize, before: usize, width: f32) -> usize {
    let total = line.stops.last().map_or(0.0, |s| s.1);
    if total <= width {
        return 0;
    }
    // The first boundary from which everything up to `x` fits.
    let fits = |x: f32| {
        line.stops
            .iter()
            .find(|s| x - s.1 <= width)
            .map_or(0, |s| s.0)
    };
    let first = before.min(caret).max(fits(line.x(caret))).min(fits(total));
    // `before` is from another text: only a boundary of this one is drawn from.
    line.stops.iter().find(|s| s.0 >= first).map_or(0, |s| s.0)
}
