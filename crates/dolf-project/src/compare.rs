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
        let mut tree = Tree::new(&mut reader.objects, head)?;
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
                Some(recorded) => self.look(reader, entries.path(), recorded, head),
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
        reader: &Reader<'_>,
        path: &'p [u8],
        entry: &Entry,
        head: Option<Item>,
    ) -> Option<Difference<'p>> {
        let index = Item {
            mode: entry.mode,
            id: entry.id,
        };
        let now = if entry.mode == mode::TREE {
            // A sparse index: nothing of the folder is on disk, and it is only looked into if it
            // is not the one of the commit.
            Now::Unknown
        } else if entry.unwatched {
            Now::Recorded(index)
        } else {
            self.on_disk(reader, path, entry, index)
        };
        let same = head == Some(index);
        if same && (now == Now::Recorded(index) || entry.mode == mode::TREE) {
            return None;
        }
        Some(Difference {
            path,
            head,
            index: Some(index),
            conflict: entry.stage != 0,
            now,
        })
    }

    fn on_disk(&mut self, reader: &Reader<'_>, path: &[u8], entry: &Entry, index: Item) -> Now {
        let submodule = entry.mode == mode::COMMIT;
        match self.folders.find(path) {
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
        }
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
