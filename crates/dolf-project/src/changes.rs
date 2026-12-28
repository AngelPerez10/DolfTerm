//! Counts what changed since the last commit.

use std::path::Path;

use crate::budget::Budget;
use crate::checkout::Checkout;
use crate::compare::{Next, Now};
use crate::error::{Error, Result};
use crate::reader::{Reader, Side};
use crate::tree::Item;
use crate::user::UserFiles;
use crate::{Changes, Limits, Lines, content, lines, renames};

/// A file that is not as in the last commit.
pub(crate) struct Change {
    pub(crate) path: Vec<u8>,
    /// Another one if it was renamed.
    pub(crate) old_path: Option<Vec<u8>>,
    pub(crate) old: Option<Item>,
    pub(crate) new: Option<Side>,
}

/// The content of a side that is compared.
#[derive(Default)]
pub(crate) struct Text {
    pub(crate) bytes: Vec<u8>,
    pub(crate) binary: bool,
}

/// What changed in the repository at `root`.
pub(crate) fn read(
    root: &Path,
    user: &UserFiles,
    limits: &Limits,
    budget: &Budget<'_>,
) -> Result<Changes> {
    let mut checkout = match Checkout::open(root, user, 0, budget) {
        // It is a repository that can be read, but not in this time.
        Err(Error::Late) => {
            return Ok(Changes {
                files: 0,
                lines: None,
            });
        }
        opened => opened?,
    };
    let max = usize::try_from(limits.files).unwrap_or(usize::MAX);
    let mut changed: Vec<Change> = Vec::new();
    // Those that are only counted.
    let mut others = 0;
    let mut unsure = false;
    let compared = checkout.compare(budget, &mut |reader, d| {
        match reader.now(d, budget) {
            Ok(new) => {
                let same = match &new {
                    Some(new) => new.is(d.head),
                    None => d.head.is_none(),
                };
                if same {
                    return Ok(Next::More);
                }
                if changed.len() == max {
                    others += 1;
                } else {
                    changed.push(Change {
                        path: d.path.to_vec(),
                        old_path: None,
                        old: d.head,
                        new,
                    });
                }
            }
            Err(e) if e.ends() => return Err(e),
            Err(_) => {
                unsure = true;
                // It is there, and it was not.
                if d.head.is_none() && matches!(d.now, Now::File { .. } | Now::Link) {
                    others += 1;
                }
            }
        }
        Ok(Next::More)
    });
    let reader = &mut checkout.reader;
    if reader.config.renames {
        renames::pair_same(&mut changed);
    }
    let lines = match compared {
        Ok(()) if unsure || others > 0 => None,
        Ok(()) => count(&mut changed, reader, budget)
            .map(Some)
            .or_else(partial)?,
        Err(e) => partial(e)?,
    };
    let files = u32::try_from(changed.len()).unwrap_or(u32::MAX);
    Ok(Changes {
        files: files.saturating_add(others),
        lines,
    })
}

/// Only a cancelled reading has no result: any other leaves the number of files.
fn partial(error: Error) -> Result<Option<Lines>> {
    match error {
        Error::Cancelled => Err(error),
        _ => Ok(None),
    }
}

/// Counts the lines of `changed`, joining first the files that were renamed and edited.
fn count(changed: &mut Vec<Change>, reader: &mut Reader<'_>, budget: &Budget<'_>) -> Result<Lines> {
    let mut total = Lines::default();
    let mut add = |(added, removed): (u32, u32)| {
        total.added = total.added.saturating_add(added);
        total.removed = total.removed.saturating_add(removed);
    };
    let may_rename = reader.config.renames
        && changed.iter().any(|c| c.old.is_none())
        && changed.iter().any(|c| c.new.is_none());
    let algorithm = reader.config.algorithm;
    let mut alone = Vec::new();
    for (at, change) in changed.iter().enumerate() {
        if may_rename && (change.old.is_none() || change.new.is_none()) {
            alone.push((at, texts(change, reader, budget)?));
            continue;
        }
        if !is_same_content(change)
            && let Some((old, new)) = compared(change, reader, budget)?
        {
            add(lines::count(&old.bytes, &new.bytes, algorithm)?);
        }
    }
    for (old, new) in renames::pair_similar(changed, alone, budget)? {
        budget.check()?;
        if !old.binary && !new.binary {
            add(lines::count(&old.bytes, &new.bytes, algorithm)?);
        }
    }
    Ok(total)
}

fn is_same_content(change: &Change) -> bool {
    match (&change.old, &change.new) {
        (Some(old), Some(new)) => old.id == new.item.id,
        _ => false,
    }
}

/// Both sides of `change`, or `None` if one is binary and so has no lines.
fn compared(
    change: &Change,
    reader: &mut Reader<'_>,
    budget: &Budget<'_>,
) -> Result<Option<(Text, Text)>> {
    if let Some(new) = &change.new
        && reader.rules(&change.path, budget)?.text.is_none()
        && reader.starts_binary(&change.path, new, budget)
    {
        return Ok(None);
    }
    let (old, new) = texts(change, reader, budget)?;
    Ok((!old.binary && !new.binary).then_some((old, new)))
}

/// Both sides of `change`; what is not there is empty.
fn texts(change: &Change, reader: &mut Reader<'_>, budget: &Budget<'_>) -> Result<(Text, Text)> {
    let old_path = change.old_path.as_ref().unwrap_or(&change.path);
    let old = change.old.map(Side::from);
    let old = old
        .map(|s| text(old_path, &s, reader, budget))
        .transpose()?;
    let new = change.new.as_ref();
    let new = new
        .map(|s| text(&change.path, s, reader, budget))
        .transpose()?;
    Ok((old.unwrap_or_default(), new.unwrap_or_default()))
}

fn text(path: &[u8], side: &Side, reader: &mut Reader<'_>, budget: &Budget<'_>) -> Result<Text> {
    let bytes = reader.content(path, side, budget)?;
    let says = reader.rules(path, budget)?.text;
    Ok(Text {
        binary: !says.unwrap_or_else(|| !content::is_binary(&bytes)),
        bytes,
    })
}
