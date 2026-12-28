//! Puts the last commit, the index and the folder side by side, path by path.

use std::cmp::Ordering;

use gix_hash::ObjectId;

use crate::budget::Budget;
use crate::config::Ignore;
use crate::error::Result;
use crate::folders::{Folders, Found};
use crate::index::{Entry, Index};
use crate::mode;
use crate::reader::Reader;
use crate::tree::{Item, Tree};

/// Paths compared between two looks at the clock.
const CHECK_EVERY: u32 = 64;

/// What there is now at a path that is tracked, or was in the last commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Now {
    /// Nothing, or it is not tracked any more.
    Gone,
    /// What the index says: it did not change since.
    Recorded(Item),
    /// A file that may have changed since it was recorded.
    File {
        mode: u32,
        size: u64,
        here: bool,
    },
    Link,
    /// The folder of a submodule.
    Submodule,
    Unknown,
}

/// A path where not everything is the same.
pub(crate) struct Difference<'a> {
    pub(crate) path: &'a [u8],
    pub(crate) head: Option<Item>,
    /// In a merge conflict, one of its sides.
    pub(crate) index: Option<Item>,
    pub(crate) conflict: bool,
    pub(crate) now: Now,
}

/// Whether to go on after a difference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    More,
    Enough,
}

/// The index and the files on disk: two of the three sides of a comparison.
pub(crate) struct Sides<'a> {
    pub(crate) index: &'a Index,
    pub(crate) folders: &'a mut Folders,
}

impl Sides<'_> {
    /// Calls `each` with every path that may not be the same in the commit whose folder is
    /// `head`, in the index and on disk.
    pub(crate) fn compare<'u>(
        &mut self,
        reader: &mut Reader<'u>,
        head: Option<&ObjectId>,
        budget: &Budget<'_>,
        each: &mut dyn FnMut(&mut Reader<'u>, &Difference<'_>) -> Result<Next>,
    ) -> Result<()> {
        let mut tree = Tree::new(&mut reader.objects, head, budget)?;
        let mut entries = self.index.entries();
        let mut entry = entries.next()?;
        for n in 0_u32.. {
            if n % CHECK_EVERY == 0 {
                budget.check()?;
            }
            let order = match (&entry, tree.current()) {
                (None, None) => break,
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), Some(item)) => order(entries.path(), tree.path(), item.mode),
            };
            let head = tree.current().filter(|_| order != Ordering::Less);
            if let Some(item) = head
                && item.mode == mode::TREE
                && order == Ordering::Greater
            {
                budget.check()?;
                tree.enter(&mut reader.objects)?;
                continue;
            }
            let recorded = entry.as_ref().filter(|_| order != Ordering::Greater);
            let difference = match recorded {
                Some(recorded) => self.look(reader, entries.path(), recorded, head, budget)?,
                None => Some(Difference {
                    path: tree.path(),
                    head,
                    index: None,
                    conflict: false,
                    now: Now::Gone,
                }),
            };
            if let Some(difference) = difference
                && !is_ignored(reader, &difference)
                && each(reader, &difference)? == Next::Enough
            {
                break;
            }
            if recorded.is_some() {
                let conflict = recorded.is_some_and(|e| e.stage != 0);
                let path = conflict.then(|| entries.path().to_vec());
                entry = entries.next()?;
                // The other sides of the same conflict.
                while path.is_some() && entry.is_some() && path.as_deref() == Some(entries.path()) {
                    entry = entries.next()?;
                }
            }
            if head.is_some() {
                tree.advance()?;
            }
        }
        Ok(())
    }

    /// Compares a tracked path, or returns `None` if everything is the same.
    fn look<'p>(
        &mut self,
        reader: &mut Reader<'_>,
        path: &'p [u8],
        entry: &Entry,
        head: Option<Item>,
        budget: &Budget<'_>,
    ) -> Result<Option<Difference<'p>>> {
        let index = Item {
            mode: entry.mode,
            id: entry.id,
        };
        // Like git, that forgets that a file should not be there if it is.
        let looks = !entry.skipped || reader.config.looks_for_skipped();
        let now = if entry.mode == mode::TREE {
            // A folder of a sparse index, that should not be on disk. It is not looked into if it
            // is not the one of the commit or something of it is there.
            if head == Some(index) && !(looks && self.has_some(reader, path, entry, budget)?) {
                Now::Recorded(index)
            } else {
                Now::Unknown
            }
        } else if entry.unwatched
            || !looks
            || entry.skipped && self.folders.find(path, budget)? == Found::Nothing
        {
            Now::Recorded(index)
        } else {
            self.on_disk(reader, path, entry, index, budget)?
        };
        if head == Some(index) && now == Now::Recorded(index) {
            return Ok(None);
        }
        Ok(Some(Difference {
            path,
            head,
            index: Some(index),
            conflict: entry.stage != 0,
            now,
        }))
    }

    /// Whether something of `folder`, whose path is `path` with a `/` at the end, is on disk. If
    /// it cannot be known, it may be.
    fn has_some(
        &mut self,
        reader: &mut Reader<'_>,
        path: &[u8],
        folder: &Entry,
        budget: &Budget<'_>,
    ) -> Result<bool> {
        // As it should be. Its content may not even be in this computer.
        if self.folders.find(&path[..path.len() - 1], budget)? == Found::Nothing {
            return Ok(false);
        }
        self.has_some_of(reader, path, &folder.id, budget)
            .or_else(|e| if e.ends() { Err(e) } else { Ok(true) })
    }

    fn has_some_of(
        &mut self,
        reader: &mut Reader<'_>,
        path: &[u8],
        id: &ObjectId,
        budget: &Budget<'_>,
    ) -> Result<bool> {
        let mut tree = Tree::new(&mut reader.objects, Some(id), budget)?;
        while let Some(item) = tree.current() {
            budget.check()?;
            let inside = [path, tree.path()].concat();
            match self.folders.find(&inside, budget)? {
                Found::Nothing => tree.advance()?,
                Found::Folder if item.mode == mode::TREE => tree.enter(&mut reader.objects)?,
                _ => return Ok(true),
            }
        }
        Ok(false)
    }

    fn on_disk(
        &mut self,
        reader: &Reader<'_>,
        path: &[u8],
        entry: &Entry,
        index: Item,
        budget: &Budget<'_>,
    ) -> Result<Now> {
        let submodule = entry.mode == mode::COMMIT;
        Ok(match self.folders.find(path, budget)? {
            Found::Folder if submodule => Now::Submodule,
            Found::Nothing | Found::Folder => Now::Gone,
            Found::Unknown => Now::Unknown,
            Found::Link | Found::File { .. } if submodule => Now::Unknown,
            Found::Link => Now::Link,
            Found::File {
                size,
                modified,
                here,
            } => {
                let mode = mode_of(reader, entry.mode);
                if entry.stage == 0 && self.index.is_as_recorded(entry, size, modified) {
                    Now::Recorded(Item { mode, ..index })
                } else {
                    Now::File { mode, size, here }
                }
            }
        })
    }
}

/// The mode of a file that was recorded with `mode`, as Git for Windows sees it: nothing is
/// executable there, which only counts if the repository says that modes do.
fn mode_of(reader: &Reader<'_>, recorded: u32) -> u32 {
    match recorded {
        mode::EXECUTABLE if reader.config.file_mode => mode::FILE,
        mode::LINK if reader.config.symlinks => mode::FILE,
        _ => recorded,
    }
}

/// Whether it is a submodule that the settings leave out.
fn is_ignored(reader: &Reader<'_>, d: &Difference<'_>) -> bool {
    d.index.or(d.head).is_some_and(|i| i.mode == mode::COMMIT)
        && std::str::from_utf8(d.path).is_ok_and(|p| reader.config.ignored(p) == Ignore::All)
}

/// Which of the two comes first, or `Equal` if they are the same path.
fn order(tracked: &[u8], other: &[u8], other_mode: u32) -> Ordering {
    // Git orders a folder as if it ended in `/`. Only a folder of a sparse index has it written.
    let slash: &[u8] = if other_mode == mode::TREE { b"/" } else { b"" };
    tracked.iter().cmp(other.iter().chain(slash))
}
