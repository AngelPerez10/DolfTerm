//! What a text says that the one before did not.

use super::super::text::{AccessLine, AccessText};
use super::line::{Hands, Piece, Typing, changed, plain, says_something};
use super::pairs::{in_order, is_moved};

/// What there is to say of a step.
#[derive(Debug, Default)]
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
    let pieces = pieces(&before, after, typing, hands);
    let mut step = assemble(pieces);
    step.missed = missed;
    step
}

/// The lines of `old` to compare with, and whether some after them went by unseen.
fn still_there(old: &AccessText, new: &AccessText, top: u64) -> (Vec<AccessLine>, bool) {
    let gone = old.lines.partition_point(|l| l.number < top);
    if gone < old.lines.len() {
        return (old.lines[gone..].to_vec(), false);
    }
    let missed = old.lines.last().is_some_and(|l| l.number + 1 < top);
    // The screen was cleared and written again, as `watch` does: the same rows, with new numbers.
    let rows = || old.lines.iter().zip(&new.lines);
    let full = |l: &AccessLine| !l.text.trim().is_empty();
    let same = rows().filter(|(a, b)| full(a) && a.text.trim_end() == b.text.trim_end());
    let same = same.count();
    if same == 0 || same * 2 < old.lines.iter().filter(|l| full(l)).count() {
        return (Vec::new(), missed);
    }
    let again = old.lines.iter().zip(top..).map(|(l, number)| AccessLine {
        number,
        ..l.clone()
    });
    (again.collect(), false)
}

/// A piece of the line with this number, and whether the next line goes on with it.
type Told = (u64, bool, Piece);

fn pieces(
    before: &[AccessLine],
    after: &[AccessLine],
    typing: impl Fn(&AccessLine) -> Typing,
    hands: &mut Hands,
) -> Vec<Told> {
    let mut told = Vec::new();
    let mut tell = |b: &AccessLine, piece: Option<Piece>| {
        told.extend(piece.map(|p| (b.number, b.wraps, p)));
    };
    // Down to where the lines are not just the ones there were, maybe with more text.
    let grew = |(a, b): &(&AccessLine, &AccessLine)| {
        a.number == b.number && b.text.starts_with(a.text.trim_end())
    };
    let kept = before.iter().zip(after).take_while(grew).count();
    for (a, b) in before.iter().zip(after).take(kept) {
        tell(b, changed(a, b, typing(b), hands));
    }
    let (before, after) = (&before[kept..], &after[kept..]);
    let mut pairs = in_order(before, after);
    let mut free = vec![true; before.len()];
    for &old in pairs.iter().flatten() {
        free[old] = false;
    }
    let mut moved = vec![false; after.len()];
    for (j, b) in after
        .iter()
        .enumerate()
        .filter(|&(j, _)| pairs[j].is_none())
        .collect::<Vec<_>>()
    {
        if let Some(i) = (0..before.len()).find(|&i| free[i] && is_moved(&before[i], b)) {
            (free[i], moved[j], pairs[j]) = (false, true, Some(i));
        }
    }
    for (j, b) in after.iter().enumerate() {
        if moved[j] {
            tell(b, Some(Piece::Figures(b.text.clone())));
            continue;
        }
        let same_row = || (0..before.len()).find(|&i| free[i] && before[i].number == b.number);
        let piece = match pairs[j].or_else(same_row) {
            Some(i) => changed(&before[i], b, typing(b), hands),
            None => Some(Piece::New(b.text.clone())),
        };
        tell(b, piece);
    }
    told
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
