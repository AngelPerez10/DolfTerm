//! What one line says that it did not say before.

use super::super::text::AccessLine;

/// What a line has to say. Without `Debug`: it is text of the user (S27).
pub(super) enum Piece {
    New(String),
    /// The whole line, in the place of another.
    Replaced(String),
    /// The whole line, which is now the one marked in a menu.
    Marked(String),
    /// The whole line, which is not marked any more.
    Unmarked(String),
    /// The whole line, of which only figures changed: worth saying once it stops.
    Figures(String),
}

/// What the user did since the last time the text was looked at.
#[derive(Debug, Clone, Copy)]
pub(super) struct Hands {
    /// Keys pressed, whatever they do.
    pub(super) keys: u64,
    /// Characters typed that have not appeared yet.
    pub(super) owed: u64,
}

/// Whether the line may be the one where the user types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Typing {
    No,
    /// The program hides the cursor: any line may be.
    Maybe,
    Here,
}

/// Lines and blocks, and the dots of a spinner.
fn is_drawing(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259f}' | '\u{2800}'..='\u{28ff}')
}

/// `text` without the drawings around it; the blanks at its end stay if the next line goes on
/// with it.
pub(super) fn plain(text: &str, wraps: bool) -> String {
    let text = text.replace(is_drawing, " ");
    let text = text.trim_start();
    if wraps { text } else { text.trim_end() }.to_owned()
}

/// The pictures that say how something ended.
fn is_result(c: char) -> bool {
    matches!(
        c,
        '\u{2705}' | '\u{2713}'..='\u{2718}' | '\u{274c}' | '\u{26a0}'
    )
}

fn is_picture(c: char) -> bool {
    is_result(c) || matches!(c, '\u{1f300}'..='\u{1faff}')
}

/// Whether there is something in `text` to be said: a letter, a figure or a picture of its own,
/// but not only marks and drawings.
pub(super) fn says_something(text: &str) -> bool {
    text.chars().any(|c| c.is_alphanumeric() || is_picture(c))
}

/// The marks of the option that is chosen in a menu, and of one that is not.
fn is_mark(c: char) -> bool {
    matches!(
        c,
        '>' | '*'
            | 'x'
            | 'X'
            | '\u{bb}'
            | '\u{203a}'
            | '\u{276f}'
            | '\u{2192}'
            | '\u{25b6}'
            | '\u{25b8}'
            | '\u{25ba}'
            | '\u{25cf}'
            | '\u{25c9}'
            | '\u{25c6}'
            | '\u{25a0}'
            | '\u{25fc}'
            | '\u{2611}'
            | '\u{2612}'
            | '\u{2713}'
            | '\u{2714}'
            | '\u{279c}'
            | '\u{27a4}'
    )
}

fn is_no_mark(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\u{25cb}' | '\u{25ef}' | '\u{25c7}' | '\u{25a1}' | '\u{25fb}' | '\u{2610}'
        )
}

/// The part that is not the same in `old` and in `new`, and the characters around it in `new`.
struct Difference<'a> {
    gone: &'a [char],
    came: &'a [char],
    before: Option<char>,
    after: Option<char>,
}

fn difference<'a>(old: &'a [char], new: &'a [char]) -> Difference<'a> {
    let start = old.iter().zip(new).take_while(|(x, y)| x == y).count();
    let (a, b) = (&old[start..], &new[start..]);
    let ends = a.iter().rev().zip(b.iter().rev());
    let end = ends.take_while(|(x, y)| x == y).count();
    Difference {
        gone: &a[..a.len() - end],
        came: &b[..b.len() - end],
        before: start.checked_sub(1).map(|at| new[at]),
        after: b.get(b.len() - end).copied(),
    }
}

fn is_blank(of: &[char]) -> bool {
    of.iter().all(|c| c.is_whitespace())
}

fn only(of: &[char], what: fn(char) -> bool) -> String {
    of.iter().copied().filter(|&c| what(c)).collect()
}

impl Difference<'_> {
    /// `Some(true)` if only marks of the line came, and `Some(false)` if they went away.
    fn mark(&self) -> Option<bool> {
        // A menu may have two, the one of the cursor and the one of what is chosen, or an arrow.
        const MOST: usize = 3;
        if self.gone.len() != self.came.len() || self.came.len() > MOST {
            return None;
        }
        let marks = |of: &[char]| {
            let all = of.iter().all(|&c| is_mark(c) || is_no_mark(c) || c == '-');
            all.then(|| of.iter().filter(|&&c| is_mark(c)).count())
        };
        let (gone, came) = (marks(self.gone)?, marks(self.came)?);
        (gone != came).then_some(came > gone)
    }

    /// Between brackets, `x` is a mark and not a letter that the user typed.
    fn in_brackets(&self) -> bool {
        matches!(
            (self.before, self.after),
            (Some('['), Some(']')) | (Some('('), Some(')'))
        )
    }
}

/// What `new` says that `old`, the same line before, did not. What the user typed is not said:
/// it is taken from `hands`. The line of the cursor has its blanks up to it, so a blank that is
/// typed is seen too.
pub(super) fn changed(
    old: &AccessLine,
    new: &AccessLine,
    typing: Typing,
    hands: &mut Hands,
) -> Option<Piece> {
    let (a, b): (Vec<char>, Vec<char>) = (old.text.chars().collect(), new.text.chars().collect());
    let d = difference(&a, &b);
    if d.gone.is_empty() && d.came.is_empty() {
        return None;
    }
    let whole = || new.text.clone();
    let mark = d.mark().filter(|_| hands.keys > 0);
    let typed_mark = d.came.iter().all(char::is_ascii) && !d.in_brackets() && hands.owed > 0;
    if let Some(marked) = mark.filter(|&marked| !(marked && typed_mark)) {
        return Some(if marked {
            Piece::Marked(whole())
        } else {
            Piece::Unmarked(whole())
        });
    }

    let count = d.came.len() as u64;
    let echo = match typing {
        Typing::Here => count.min(hands.owed),
        // Nothing says that it is his: only if it can be all of it, and not in the place of
        // something else, as a counter of what he typed does.
        Typing::Maybe if count <= hands.owed && is_blank(d.gone) => count,
        Typing::Maybe | Typing::No => 0,
    };
    let lost = d.gone.iter().filter(|c| !c.is_whitespace()).count() as u64;
    let by_hand = typing != Typing::No && hands.keys > 0;
    if is_blank(d.came) || echo == count {
        hands.owed -= echo;
        // Typed or erased, a character with each key. More at once is another command of the
        // history, or a line that the program cut.
        if lost == 0 || (by_hand && lost <= hands.keys) || is_blank(&b) {
            return None;
        }
    }
    if is_blank(d.gone) {
        hands.owed -= echo;
        // `5` that becomes `53` is another figure and not a new one.
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        if echo == 0 && digit(d.before) && digit(d.came.first().copied()) {
            return figures(&d, whole);
        }
        let echo = usize::try_from(echo).unwrap_or(usize::MAX);
        return Some(Piece::New(d.came[echo..].iter().collect()));
    }
    if typing == Typing::Here && hands.keys > 0 {
        return Some(Piece::Replaced(whole()));
    }
    figures(&d, whole)
}

/// A line of which something was replaced: nothing if that was a drawing.
fn figures(d: &Difference<'_>, whole: impl Fn() -> String) -> Option<Piece> {
    let differ = |what| only(d.gone, what) != only(d.came, what);
    if differ(char::is_alphabetic) || differ(is_result) {
        Some(Piece::Replaced(whole()))
    } else {
        differ(char::is_numeric).then(|| Piece::Figures(whole()))
    }
}
