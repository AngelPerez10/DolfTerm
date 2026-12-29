//! Which lines of a text are the ones of another, wherever they are now.

use super::super::text::AccessLine;

/// What a line says without its figures and its drawings: the same for a status that goes on.
fn words(line: &AccessLine) -> String {
    let words: String = line.text.chars().filter(|c| c.is_alphabetic()).collect();
    if words.is_empty() {
        line.text.trim_end().to_owned()
    } else {
        words
    }
}

/// The first word of a line, if it is long enough to tell what the line is about.
fn subject(line: &AccessLine) -> Option<&str> {
    let mut words = line.text.split(|c: char| !c.is_alphabetic());
    words.find(|w| !w.is_empty()).filter(|w| w.len() > 2)
}

/// For each line of `new`, the one of `old` that it is, in the same order. The most of them that
/// are equal, and then the most that only have other figures.
pub(super) fn in_order(old: &[AccessLine], new: &[AccessLine]) -> Vec<Option<usize>> {
    const EQUAL: u32 = 1 << 12;
    let (old_words, new_words): (Vec<_>, Vec<_>) = (
        old.iter().map(words).collect(),
        new.iter().map(words).collect(),
    );
    let worth = |i: usize, j: usize| {
        if old[i].text.trim_end() == new[j].text.trim_end() {
            EQUAL
        } else {
            u32::from(old_words[i] == new_words[j])
        }
    };
    let width = new.len() + 1;
    // For each pair, the most from them on.
    let mut best = vec![0_u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            let skip = best[(i + 1) * width + j].max(best[i * width + j + 1]);
            let pair = match worth(i, j) {
                0 => 0,
                worth => worth + best[(i + 1) * width + j + 1],
            };
            best[i * width + j] = pair.max(skip);
        }
    }
    let mut pairs = vec![None; new.len()];
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        let here = best[i * width + j];
        let worth = worth(i, j);
        if worth > 0 && here == worth + best[(i + 1) * width + j + 1] {
            pairs[j] = Some(i);
            (i, j) = (i + 1, j + 1);
        } else if here == best[(i + 1) * width + j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// What a line that keeps figures up to date is about: it is the same status further down, where
/// the output pushed it, even if the rest of it is about something else.
pub(super) fn status(line: &AccessLine) -> Option<&str> {
    subject(line).filter(|_| line.text.contains(char::is_numeric))
}
