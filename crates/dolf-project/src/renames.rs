//! Joins a file that went with one that came, as `git diff` does by default: a renamed file is
//! one change, and only the lines that differ count.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};

use gix_hash::ObjectId;

use crate::budget::Budget;
use crate::changes::{Change, Text};
use crate::error::{Error, Result};
use crate::mode;

/// What two files have in common, over [`WHOLE`].
type Score = u64;
const WHOLE: Score = 60_000;
/// Half of the longest file.
const ENOUGH: Score = WHOLE / 2;
/// Three quarters, if they have the same name and no other file has it.
const ENOUGH_BY_NAME: Score = WHOLE / 4 * 3;
/// Files that went that are kept in mind for each one that came.
const CANDIDATES: usize = 4;
/// Longest piece of a line that is compared at once.
const PIECE: usize = 64;
/// Different pieces of one file.
const MAX_PIECES: usize = 200_000;

/// Joins the files with the same content: first those with the same name, and then in order.
pub(crate) fn pair_same(changed: &mut Vec<Change>) {
    let mut gone: HashMap<ObjectId, Vec<usize>> = HashMap::new();
    for (at, change) in changed.iter().enumerate() {
        if let (Some(old), None) = (change.old, &change.new) {
            gone.entry(old.id).or_default().push(at);
        }
    }
    let mut pairs = Vec::new();
    for (at, change) in changed.iter().enumerate() {
        let (None, Some(new)) = (change.old, &change.new) else {
            continue;
        };
        let Some(same) = gone.get_mut(&new.item.id) else {
            continue;
        };
        let fits = |from: &usize| {
            changed[*from].old.is_some_and(|old| {
                // Only files may change from executable or to it.
                mode::is_file(old.mode) && mode::is_file(new.item.mode) || old.mode == new.item.mode
            })
        };
        let mut fitting = same.iter().enumerate().filter(|(_, from)| fits(from));
        let first = fitting.clone().next();
        let named = fitting.find(|(_, from)| name(&changed[**from].path) == name(&change.path));
        if let Some((place, _)) = named.or(first) {
            pairs.push((same.remove(place), at));
        }
    }
    join(changed, &pairs);
}

/// Joins the files that look alike among `alone`, which has the content of every file that came
/// or went with its place in `changed`. Returns what is left to compare.
pub(crate) fn pair_similar(
    changed: &mut Vec<Change>,
    alone: Vec<(usize, (Text, Text))>,
    budget: &Budget<'_>,
) -> Result<Vec<(Text, Text)>> {
    let hasher = RandomState::new();
    let (mut gone, mut came) = (Vec::new(), Vec::new());
    for (at, (old, new)) in alone {
        budget.check()?;
        let change = &changed[at];
        let (text, item, side) = match (&change.old, &change.new) {
            (Some(old_item), _) => (old, *old_item, &mut gone),
            (None, Some(new_side)) => (new, new_side.item, &mut came),
            (None, None) => continue,
        };
        side.push(File {
            at,
            name: name(&change.path).to_vec(),
            pieces: pieces(&text, &hasher)?,
            text,
            regular: mode::is_file(item.mode),
            pair: None,
        });
    }
    pair_by_name(&mut gone, &mut came);
    pair_by_score(&mut gone, &mut came, budget)?;

    let mut pairs = Vec::new();
    let mut texts = Vec::new();
    for file in &mut came {
        let old = file.pair.map(|from| {
            pairs.push((gone[from].at, file.at));
            std::mem::take(&mut gone[from].text)
        });
        texts.push((old.unwrap_or_default(), std::mem::take(&mut file.text)));
    }
    let left = gone.into_iter().filter(|f| f.pair.is_none());
    texts.extend(left.map(|f| (f.text, Text::default())));
    join(changed, &pairs);
    Ok(texts)
}

/// A file that went or that came.
struct File {
    at: usize,
    name: Vec<u8>,
    text: Text,
    pieces: Vec<(u32, u32)>,
    /// Neither a link nor a submodule: those only match whole.
    regular: bool,
    /// Its place on the other side.
    pair: Option<usize>,
}

fn pair_by_name(gone: &mut [File], came: &mut [File]) {
    let new_names = only_one(came);
    let pairs: Vec<_> = only_one(gone)
        .into_iter()
        .filter_map(|(name, from)| Some((from, *new_names.get(name)?)))
        .filter(|(from, to)| score(&gone[*from], &came[*to]) >= ENOUGH_BY_NAME)
        .collect();
    for (from, to) in pairs {
        gone[from].pair = Some(to);
        came[to].pair = Some(from);
    }
}

/// The names that only one of `files` has, with its place.
fn only_one(files: &[File]) -> HashMap<&[u8], usize> {
    let mut places: HashMap<&[u8], Option<usize>> = HashMap::new();
    for (place, file) in files.iter().enumerate() {
        places
            .entry(&file.name)
            .and_modify(|p| *p = None)
            .or_insert(Some(place));
    }
    let only = places.into_iter();
    only.filter_map(|(name, place)| Some((name, place?)))
        .collect()
}

fn pair_by_score(gone: &mut [File], came: &mut [File], budget: &Budget<'_>) -> Result<()> {
    let mut all = Vec::new();
    for (to, new) in came.iter().enumerate().filter(|(_, f)| f.pair.is_none()) {
        let mut best = Vec::new();
        for (from, old) in gone.iter().enumerate().filter(|(_, f)| f.pair.is_none()) {
            budget.check()?;
            let score = score(old, new);
            if score >= ENOUGH {
                best.push((Reverse((score, old.name == new.name)), to, from));
            }
        }
        best.sort_unstable();
        best.truncate(CANDIDATES);
        all.append(&mut best);
    }
    all.sort_unstable();
    for (_, to, from) in all {
        if came[to].pair.is_none() && gone[from].pair.is_none() {
            came[to].pair = Some(from);
            gone[from].pair = Some(to);
        }
    }
    Ok(())
}

/// How much of the longest of the two is in both.
fn score(old: &File, new: &File) -> Score {
    let (a, b) = (old.text.bytes.len() as u64, new.text.bytes.len() as u64);
    let longest = a.max(b);
    // So different in size that not even all of the shortest would be enough.
    if !old.regular || !new.regular || a.min(b) * WHOLE < longest * ENOUGH {
        return 0;
    }
    in_common(&old.pieces, &new.pieces) * WHOLE / longest.max(1)
}

/// The bytes of the pieces that are in both, which are in order.
fn in_common(mut a: &[(u32, u32)], mut b: &[(u32, u32)]) -> u64 {
    let mut bytes = 0;
    while let (Some((x, in_a)), Some((y, in_b))) = (a.first(), b.first()) {
        if x == y {
            bytes += u64::from(*in_a.min(in_b));
        }
        if x <= y {
            a = &a[1..];
        }
        if y <= x {
            b = &b[1..];
        }
    }
    bytes
}

/// What `text` is made of, in any order: the hash of each piece of a line, and the bytes that
/// all the ones alike add up to.
fn pieces(text: &Text, hasher: &RandomState) -> Result<Vec<(u32, u32)>> {
    let mut all: Vec<(u32, u32)> = Vec::new();
    let mut add = |piece: &[u8]| {
        // A few that collide do not matter.
        #[allow(clippy::cast_possible_truncation)]
        all.push((hash(hasher, piece), piece.len() as u32));
    };
    let mut line_without_cr = Vec::new();
    for line in text.bytes.split_inclusive(|b| *b == b'\n') {
        let line = match line.strip_suffix(b"\r\n") {
            Some(start) if !text.binary => {
                line_without_cr.clear();
                line_without_cr.extend_from_slice(start);
                line_without_cr.push(b'\n');
                &line_without_cr
            }
            _ => line,
        };
        line.chunks(PIECE).for_each(&mut add);
    }
    all.sort_unstable();
    all.dedup_by(|next, kept| {
        let same = next.0 == kept.0;
        if same {
            kept.1 = kept.1.saturating_add(next.1);
        }
        same
    });
    if all.len() > MAX_PIECES {
        return Err(Error::TooLong);
    }
    all.shrink_to_fit();
    Ok(all)
}

#[allow(clippy::cast_possible_truncation)]
fn hash(hasher: &RandomState, piece: &[u8]) -> u32 {
    hasher.hash_one(piece) as u32
}

/// Makes one change of each pair of places of `changed`: one that went and one that came.
fn join(changed: &mut Vec<Change>, pairs: &[(usize, usize)]) {
    for (from, to) in pairs {
        changed[*to].old = changed[*from].old.take();
        changed[*to].old_path = Some(changed[*from].path.clone());
    }
    changed.retain(|c| c.old.is_some() || c.new.is_some());
}

/// The name of the file at `path`.
fn name(path: &[u8]) -> &[u8] {
    path.rsplit(|b| *b == b'/').next().unwrap_or(path)
}
