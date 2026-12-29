//! The characters of a text counted one after another, and the units a client moves by.

use std::ops::Range;

use super::super::tree::AccessRect;
use super::{AccessLine, AccessSpot, AccessText};

/// Longest text a client can look for, in characters.
const MAX_FIND_CHARS: usize = 256;

/// What a client moves by. UI Automation asks for the next larger one where one means nothing
/// here: a format is a word and a page is everything that shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::access) enum Unit {
    Character,
    Word,
    /// A row.
    Line,
    /// A line of the output, in one row or more.
    Paragraph,
    Document,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Word,
    Mark,
    Space,
    LineEnd,
}

/// A text whose characters are counted from 0, each line end as one more. A row that goes on in
/// the next has no line end.
pub(in crate::access) struct Document<'a> {
    text: &'a AccessText,
    /// The place of the first character of each row.
    firsts: Vec<usize>,
    len: usize,
}

impl<'a> Document<'a> {
    pub(in crate::access) fn new(text: &'a AccessText) -> Document<'a> {
        let mut next = 0;
        let mut firsts = Vec::with_capacity(text.lines.len());
        for line in &text.lines {
            firsts.push(next);
            next += line.starts.len() + usize::from(!line.wraps);
        }
        let last = firsts.last().zip(text.lines.last());
        Document {
            text,
            len: last.map_or(0, |(first, line)| first + line.starts.len()),
            firsts,
        }
    }

    pub(in crate::access) fn len(&self) -> usize {
        self.len
    }

    /// The place of `spot`: the nearest one if it is not in the text any more.
    pub(in crate::access) fn place(&self, spot: AccessSpot) -> usize {
        let row = self.text.lines.partition_point(|l| l.number < spot.line);
        let Some(line) = self.text.lines.get(row) else {
            return self.len;
        };
        let chars = if line.number > spot.line {
            0
        } else if spot.col >= line.end {
            line.starts.len()
        } else {
            // Inside of a wide character is before it.
            let after = line.starts.partition_point(|&(_, col)| col <= spot.col);
            after.saturating_sub(1)
        };
        (self.firsts[row] + chars).min(self.len)
    }

    /// The places from the first of `ends` to the second one.
    pub(in crate::access) fn places(&self, ends: (AccessSpot, AccessSpot)) -> Range<usize> {
        let start = self.place(ends.0);
        start..self.place(ends.1).max(start)
    }

    /// The row of `place` and which of its characters it is: the one after its last for its end.
    fn row(&self, place: usize) -> Option<(usize, &AccessLine, usize)> {
        let row = self.firsts.partition_point(|&first| first <= place);
        let row = row.checked_sub(1)?;
        let line = self.text.lines.get(row)?;
        Some((row, line, (place - self.firsts[row]).min(line.starts.len())))
    }

    pub(in crate::access) fn spot(&self, place: usize) -> AccessSpot {
        let Some((_, line, at)) = self.row(place.min(self.len)) else {
            return AccessSpot { line: 0, col: 0 };
        };
        AccessSpot {
            line: line.number,
            col: line.column(at),
        }
    }

    /// The characters of `range` in rows: the row, its line, the characters of it, and whether
    /// its end is in the range too.
    fn rows(
        &self,
        range: &Range<usize>,
    ) -> impl Iterator<Item = (usize, &'a AccessLine, Range<usize>, bool)> {
        let (from, to) = (range.start, range.end.min(self.len));
        let first = self.firsts.partition_point(|&f| f <= from).max(1) - 1;
        let rows = self.text.lines.iter().zip(&self.firsts).enumerate();
        rows.skip(first)
            .take_while(move |(_, (_, start))| **start < to)
            .map(move |(row, (line, &start))| {
                let count = line.starts.len();
                let chars = from.saturating_sub(start).min(count)..(to - start).min(count);
                (row, line, chars, to - start > count && !line.wraps)
            })
    }

    /// The text of `range`, at most `max` UTF-16 units of it, with `\r\n` for the line ends.
    pub(in crate::access) fn text(&self, range: &Range<usize>, max: usize) -> String {
        let mut out = String::new();
        let mut left = max;
        for (_, line, chars, ends) in self.rows(range) {
            let bytes = line.byte(chars.start)..line.byte(chars.end);
            for c in line.text[bytes]
                .chars()
                .chain("\r\n".chars().take(2 * usize::from(ends)))
            {
                let Some(rest) = left.checked_sub(c.len_utf16()) else {
                    return out;
                };
                left = rest;
                out.push(c);
            }
        }
        out
    }

    fn class(&self, place: usize) -> Class {
        let Some((_, line, at)) = self.row(place) else {
            return Class::LineEnd;
        };
        let c = line
            .starts
            .get(at)
            .and_then(|&(byte, _)| line.text[byte..].chars().next());
        match c {
            None => Class::LineEnd,
            Some(c) if c.is_whitespace() => Class::Space,
            Some(c) if c.is_alphanumeric() || c == '_' => Class::Word,
            Some(_) => Class::Mark,
        }
    }

    /// Where each unit begins, in order; never empty. A word goes with the blanks after it.
    fn starts(&self, unit: Unit) -> Vec<usize> {
        let mut starts: Vec<usize> = match unit {
            Unit::Character => (0..self.len).collect(),
            Unit::Word => {
                let mut before = Class::LineEnd;
                (0..self.len)
                    .filter(|&place| {
                        let class = self.class(place);
                        let begins = before == Class::LineEnd
                            || class == Class::LineEnd
                            || (class != Class::Space && class != before);
                        before = class;
                        begins
                    })
                    .collect()
            }
            Unit::Line => self.firsts.clone(),
            Unit::Paragraph => {
                let mut goes_on = false;
                let rows = self.firsts.iter().zip(&self.text.lines);
                rows.filter(|(_, line)| !std::mem::replace(&mut goes_on, line.wraps))
                    .map(|(&first, _)| first)
                    .collect()
            }
            Unit::Document => Vec::new(),
        };
        // Two units cannot begin at once: an empty last line begins where the text ends.
        starts.dedup();
        if starts.is_empty() {
            starts.push(0);
        }
        starts
    }

    /// The unit that holds `place`; the last one, at the end of the text.
    pub(in crate::access) fn enclosing(&self, unit: Unit, place: usize) -> Range<usize> {
        let starts = self.starts(unit);
        let after = starts.partition_point(|&s| s <= place).max(1);
        starts[after - 1]..starts.get(after).copied().unwrap_or(self.len)
    }

    /// `count` units on from `place` (back, if negative): the place where one begins, or the end
    /// of the text, and how many were left behind.
    pub(in crate::access) fn step(&self, unit: Unit, place: usize, count: i32) -> (usize, i32) {
        let mut stops = self.starts(unit);
        if stops.last() != Some(&self.len) {
            stops.push(self.len);
        }
        let wanted = usize::try_from(count.unsigned_abs()).unwrap_or(usize::MAX);
        if count > 0 {
            let after = stops.partition_point(|&s| s <= place);
            let moved = wanted.min(stops.len() - after);
            let to = if moved == 0 {
                place
            } else {
                stops[after + moved - 1]
            };
            (to, signed(moved))
        } else {
            let before = stops.partition_point(|&s| s < place);
            let moved = wanted.min(before);
            let to = if moved == 0 {
                place
            } else {
                stops[before - moved]
            };
            (to, -signed(moved))
        }
    }

    /// `range` moved by `count` units: a place moves as such, and a text becomes the unit that is
    /// that far from the one it begins in.
    pub(in crate::access) fn shift(
        &self,
        unit: Unit,
        range: &Range<usize>,
        count: i32,
    ) -> (Range<usize>, i32) {
        if range.is_empty() {
            let (to, moved) = self.step(unit, range.start, count);
            return (to..to, moved);
        }
        let starts = self.starts(unit);
        let from = starts.partition_point(|&s| s <= range.start).max(1) - 1;
        let wanted = usize::try_from(count.unsigned_abs()).unwrap_or(usize::MAX);
        let to = if count > 0 {
            from.saturating_add(wanted).min(starts.len() - 1)
        } else {
            from.saturating_sub(wanted)
        };
        if to == from {
            return (range.clone(), 0);
        }
        let end = starts.get(to + 1).copied().unwrap_or(self.len);
        (starts[to]..end, signed(to) - signed(from))
    }

    /// Where `wanted` is in `range`: the first time, or the last one if `backward`.
    pub(in crate::access) fn find(
        &self,
        range: &Range<usize>,
        wanted: &str,
        backward: bool,
        any_case: bool,
    ) -> Option<Range<usize>> {
        let same = |c: char| {
            if any_case {
                c.to_lowercase().next().unwrap_or(c)
            } else {
                c
            }
        };
        let wanted: Vec<char> = wanted
            .chars()
            .filter(|&c| c != '\r')
            .take(MAX_FIND_CHARS + 1)
            .map(same)
            .collect();
        if wanted.is_empty() || wanted.len() > MAX_FIND_CHARS {
            return None;
        }
        // Every character, and the place it is in.
        let mut chars: Vec<(char, usize)> = Vec::new();
        for (row, line, in_row, ends) in self.rows(range) {
            let first = self.firsts[row];
            for at in in_row {
                let bytes = line.byte(at)..line.byte(at + 1);
                chars.extend(line.text[bytes].chars().map(|c| (same(c), first + at)));
            }
            if ends {
                chars.push(('\n', first + line.starts.len()));
            }
        }
        let mut windows = chars.windows(wanted.len());
        let here = |w: &&[(char, usize)]| w.iter().map(|(c, _)| c).eq(&wanted);
        let found = if backward {
            windows.rfind(here)
        } else {
            windows.find(here)
        }?;
        Some(found.first()?.1..found.last()?.1 + 1)
    }

    /// Where the characters of `range` are drawn: a rectangle for each row, in DIPs.
    pub(in crate::access) fn rects(&self, range: &Range<usize>) -> Vec<AccessRect> {
        let (w, h) = self.text.cell;
        let (x, y) = self.text.origin;
        self.rows(range)
            .filter(|(_, _, chars, _)| !chars.is_empty())
            .map(|(row, line, chars, _)| {
                let (from, to): (f32, f32) = (
                    line.column(chars.start).into(),
                    line.column(chars.end).into(),
                );
                AccessRect {
                    x: x + from * w,
                    y: y + f32::from(u16::try_from(row).unwrap_or(u16::MAX)) * h,
                    w: (to - from) * w,
                    h,
                }
            })
            .collect()
    }

    /// The place nearest to a point, in DIPs.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // cells, from 0
    pub(in crate::access) fn at(&self, point: (f32, f32)) -> usize {
        let cell = |v: f32, origin: f32, size: f32| ((v - origin) / size).max(0.0) as u16;
        let row = cell(point.1, self.text.origin.1, self.text.cell.1);
        let col = cell(point.0, self.text.origin.0, self.text.cell.0);
        let line = self.text.lines.get(usize::from(row));
        line.map_or(self.len, |line| {
            self.place(AccessSpot {
                line: line.number,
                col,
            })
        })
    }
}

fn signed(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}
