//! What a text says that the one before did not.

use super::super::text::{AccessLine, AccessText};
use super::line::{Hands, Piece, Typing, changed, plain, says_something};
use super::pairs::{in_order, status};

/// What there is to say of a step. Without `Debug`: it is text of the user (S27).
#[derive(Default)]
pub(super) struct Step {
    pub(super) text: String,
    /// Nothing was added: what is said takes the place of something.
    pub(super) replaces: bool,
    /// More than a screen went by: some of it was not seen here.
    pub(super) missed: bool,
    /// The lines of which only figures changed, by their number.
    pub(super) figures: Vec<(u64, String)>,
}

/// The step from `old`, or from nothing, to `new`.
pub(super) fn step(old: Option<&AccessText>, new: &AccessText, hands: &mut Hands) -> Step {
    let Some(top) = new.lines.first().map(|l| l.number) else {
        return Step::default();
    };
    let (before, missed) = old.map_or_else(Default::default, |old| still_there(old, new, top));
    // What was above the first line is older than it, and shows because the pane grew.
    let oldest = old
        .and_then(|old| old.lines.first())
        .map_or(0, |l| l.number);
    let after = &new.lines[new.lines.partition_point(|l| l.number < oldest)..];

    let cursors = [old.map(|old| old.cursor), Some(new.cursor)];
    let typing = |l: &AccessLine| {
        // Where the cursor is, or was before Enter.
        if cursors
            .iter()
            .flatten()
            .flatten()
            .any(|c| c.line == l.number)
        {
            Typing::Here
        } else if new.cursor.is_none() {
            Typing::Maybe
        } else {
            Typing::No
        }
    };
    let mut pairs = pairs(&before, after, !new.alternate);
    if new.cursor.is_none() {
        // Any line may be the one where the user types, and it is one of the last ones.
        pairs.reverse();
    }
    let mut pieces: Vec<Told> = pairs
        .into_iter()
        .filter_map(|(line, from)| {
            let piece = match from {
                Was::Line(old) => changed(old, line, typing(line), hands)?,
                Was::Moved => Piece::Figures(line.text.clone()),
                Was::Nothing => Piece::New(line.text.clone()),
            };
            Some((line.number, line.wraps, piece))
        })
        .collect();
    pieces.sort_by_key(|&(number, _, _)| number);
    let mut step = assemble(pieces);
    step.missed = missed;
    step
}

/// The lines of `old` to compare with, and whether some after them went by unseen.
fn still_there(old: &AccessText, new: &AccessText, top: u64) -> (Vec<AccessLine>, bool) {
    let gone = old.lines.partition_point(|l| l.number < top);
    let full = |l: &AccessLine| !l.text.trim().is_empty();
    let left = &old.lines[gone..];
    if left.iter().any(full) {
        return (left.to_vec(), false);
    }
    let missed = old.lines.last().is_some_and(|l| l.number + 1 < top);
    // The screen was cleared and written again, as `watch` does: the same rows, with new numbers.
    let rows = || old.lines.iter().zip(&new.lines);
    let same = rows().filter(|(a, b)| full(a) && a.text.trim_end() == b.text.trim_end());
    let same: Vec<&str> = same.map(|(a, _)| a.text.trim_end()).collect();
    // Many times the same line is more output, and not a screen.
    let repeats = same.len() > 1 && same.iter().all(|text| *text == same[0]);
    let same = same.len();
    if same == 0 || repeats || same * 2 < old.lines.iter().filter(|l| full(l)).count() {
        return (left.to_vec(), missed);
    }
    let again = old.lines.iter().zip(top..).map(|(l, number)| AccessLine {
        number,
        ..l.clone()
    });
    (again.collect(), false)
}

/// A piece of the line with this number, and whether the next line goes on with it.
type Told = (u64, bool, Piece);

/// What a line was before.
enum Was<'a> {
    Line(&'a AccessLine),
    /// A status that the output pushed down, with other figures.
    Moved,
    Nothing,
}

/// The lines of `after`, in order, and what each one was in `before`.
fn pairs<'a>(
    before: &'a [AccessLine],
    after: &'a [AccessLine],
    scrolls: bool,
) -> Vec<(&'a AccessLine, Was<'a>)> {
    // Down to where the lines are not just the ones there were, maybe with more text.
    let grew = |(a, b): &(&AccessLine, &AccessLine)| {
        a.number == b.number && b.text.starts_with(a.text.trim_end())
    };
    let kept = before.iter().zip(after).take_while(grew).count();
    let mut all: Vec<_> = before
        .iter()
        .zip(after)
        .take(kept)
        .map(|(a, b)| (b, Was::Line(a)))
        .collect();
    let (before, after) = (&before[kept..], &after[kept..]);
    let same = in_order(before, after);
    let mut free = vec![true; before.len()];
    for &old in same.iter().flatten() {
        free[old] = false;
    }
    let statuses: Vec<_> = before.iter().map(status).collect();
    let mut moved = vec![false; after.len()];
    for (j, b) in after.iter().enumerate() {
        // A full-screen program writes each thing in its row.
        let Some(about) = status(b).filter(|_| scrolls && same[j].is_none()) else {
            continue;
        };
        let from = (0..before.len())
            .find(|&i| free[i] && before[i].number < b.number && statuses[i] == Some(about));
        if let Some(i) = from {
            (free[i], moved[j]) = (false, true);
        }
    }
    for (j, b) in after.iter().enumerate() {
        let same_row = || (0..before.len()).find(|&i| free[i] && before[i].number == b.number);
        let from = if moved[j] {
            Was::Moved
        } else {
            let old = same[j].or_else(same_row);
            old.map_or(Was::Nothing, |i| Was::Line(&before[i]))
        };
        all.push((b, from));
    }
    all
}

/// The pieces as one text, a line for each: those that go on in the next one, with it.
fn assemble(pieces: Vec<Told>) -> Step {
    let has = |what: fn(&Piece) -> bool| pieces.iter().any(|(_, _, p)| what(p));
    let adds = has(|p| matches!(p, Piece::New(_)));
    let marked = has(|p| matches!(p, Piece::Marked(_)));
    let mut step = Step {
        replaces: !adds,
        ..Step::default()
    };
    let mut goes_on = false;
    for (number, wraps, piece) in pieces {
        let text = match piece {
            Piece::Figures(text) => {
                step.figures.push((number, text));
                continue;
            }
            // The mark went to another option, which is the one that matters.
            Piece::Unmarked(_) if marked => continue,
            Piece::New(text)
            | Piece::Replaced(text)
            | Piece::Marked(text)
            | Piece::Unmarked(text) => plain(&text, wraps),
        };
        if says_something(&text) {
            if !step.text.is_empty() && !goes_on {
                step.text.push('\n');
            }
            step.text.push_str(&text);
            goes_on = wraps;
        }
    }
    step
}
