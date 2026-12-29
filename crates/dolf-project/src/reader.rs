//! Finds out what a tracked file is now, as git would store it.

use std::fs::File;
use std::path::PathBuf;

use gix_object::Kind;

use crate::attributes::{Attributes, Filter, Rules};
use crate::budget::Budget;
use crate::checkout::Checkout;
use crate::compare::{Difference, Now};
use crate::config::{Config, Ignore};
use crate::content::{self, Eol, MAX_LFS_POINTER};
use crate::error::{Error, Result};
use crate::files::{below, plain, read, read_start};
use crate::mode;
use crate::objects::Objects;
use crate::repo::Repo;
use crate::tree::Item;
use crate::user::UserFiles;

/// Submodules inside of submodules that are looked into.
const MAX_SUBMODULES: u32 = 3;

pub(crate) struct Reader<'a> {
    pub(crate) root: PathBuf,
    pub(crate) config: Config,
    pub(crate) objects: Objects,
    pub(crate) attributes: Attributes,
    pub(crate) user: &'a UserFiles,
    pub(crate) depth: u32,
}

/// One side of a change: what it is, and where its content is.
pub(crate) struct Side {
    pub(crate) item: Item,
    source: Source,
}

#[derive(PartialEq, Eq)]
enum Source {
    Objects,
    /// The file on disk, with these ends of line.
    Disk(Eol),
    /// What git would write, without a file that has it.
    Text(Vec<u8>),
    /// A submodule with changes of its own over its commit.
    Dirty,
    /// The file on disk, but not how git would write it: only that it is another one.
    Unknown,
}

impl From<Item> for Side {
    fn from(item: Item) -> Self {
        Self {
            item,
            source: Source::Objects,
        }
    }
}

impl Side {
    /// Whether it is `item`, without any change.
    pub(crate) fn is(&self, item: Option<Item>) -> bool {
        Some(self.item) == item && self.source != Source::Dirty
    }

    fn text(mode: u32, text: Vec<u8>) -> Result<Self> {
        let id = content::blob_id(&text)?;
        Ok(Self {
            item: Item { mode, id },
            source: Source::Text(text),
        })
    }
}

impl Reader<'_> {
    /// What the attributes say of the file at `path`.
    pub(crate) fn rules(&mut self, path: &[u8], budget: &Budget<'_>) -> Result<Rules> {
        self.attributes.of(path, &mut self.objects, budget)
    }

    /// What there is now at the path of `d`, or `None` if nothing. The error is that it cannot
    /// be known.
    pub(crate) fn now(&mut self, d: &Difference<'_>, budget: &Budget<'_>) -> Result<Option<Side>> {
        match d.now {
            Now::Gone => Ok(None),
            Now::Recorded(item) => Ok(Some(item.into())),
            Now::File { mode, size, here } => {
                budget.check()?;
                if !here {
                    return Err(Error::Elsewhere);
                }
                self.file(d, mode, size, budget).map(Some)
            }
            Now::Link => self.link(d.path, budget).map(Some),
            Now::Submodule => self.submodule(d, budget).map(Some),
            Now::Unknown => Err(Error::Elsewhere),
        }
    }

    /// The content of `side`, which is at `path`, taken out of `budget`.
    pub(crate) fn content(
        &mut self,
        path: &[u8],
        side: &Side,
        budget: &Budget<'_>,
    ) -> Result<Vec<u8>> {
        budget.check()?;
        let bytes = match &side.source {
            Source::Text(text) => text.clone(),
            Source::Objects if side.item.mode == mode::COMMIT => {
                format!("Subproject commit {}\n", side.item.id).into_bytes()
            }
            Source::Dirty => format!("Subproject commit {}-dirty\n", side.item.id).into_bytes(),
            Source::Unknown => return Err(Error::Unsupported),
            Source::Objects => {
                self.objects
                    .read(&side.item.id, Kind::Blob, budget.bytes_left(), budget)?
            }
            Source::Disk(eol) => {
                let bytes = self.on_disk(path, budget.bytes_left(), budget)?;
                content::to_stored(bytes, *eol)
            }
        };
        budget.spend(bytes.len() as u64)?;
        Ok(bytes)
    }

    /// Whether the start of the file `side` is enough to know that it is binary.
    pub(crate) fn starts_binary(&self, path: &[u8], side: &Side, budget: &Budget<'_>) -> bool {
        matches!(side.source, Source::Disk(_))
            && self
                .path_of(path, budget)
                .and_then(|p| read_start(&p, content::BINARY_LOOK))
                .is_ok_and(|start| content::is_binary(&start))
    }

    fn path_of(&self, path: &[u8], budget: &Budget<'_>) -> Result<PathBuf> {
        let path = std::str::from_utf8(path).map_err(|_| Error::Unsupported)?;
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let folder = match folder {
            "" => self.root.clone(),
            _ => below(&self.root, folder, budget)?.ok_or(Error::Io)?,
        };
        Ok(folder.join(name))
    }

    fn on_disk(&self, path: &[u8], max: u64, budget: &Budget<'_>) -> Result<Vec<u8>> {
        read(&self.path_of(path, budget)?, max)?.ok_or(Error::Io)
    }

    fn file(
        &mut self,
        d: &Difference<'_>,
        mode: u32,
        size: u64,
        budget: &Budget<'_>,
    ) -> Result<Side> {
        let rules = self.rules(d.path, budget)?;
        match rules.filter {
            Filter::None => {}
            Filter::Lfs => return self.lfs_file(d, mode, size, budget),
            Filter::Other => return Err(Error::Unsupported),
        }
        self.unfiltered(d, mode, size, rules, budget)
    }

    fn unfiltered(
        &mut self,
        d: &Difference<'_>,
        mode: u32,
        size: u64,
        rules: Rules,
        budget: &Budget<'_>,
    ) -> Result<Side> {
        if size > content::MAX_WHOLE {
            let path = self.path_of(d.path, budget)?;
            let as_is = match rules.eol {
                Eol::Keep => true,
                Eol::Text => false,
                Eol::Auto | Eol::Unknown => {
                    content::is_binary(&read_start(&path, content::BINARY_LOOK)?)
                }
            };
            if !as_is || rules.ident {
                return Err(Error::TooLong);
            }
            let file = File::open(path).map_err(|_| Error::Io)?;
            let id = content::stream_id(file, size, || budget.check())?;
            return Ok(Side {
                item: Item { mode, id },
                source: Source::Disk(Eol::Keep),
            });
        }
        let bytes = self.on_disk(d.path, content::MAX_WHOLE, budget)?;
        if rules.ident && bytes.windows(3).any(|w| w == b"$Id") {
            return Err(Error::Unsupported);
        }
        let before = if d.conflict { d.head } else { d.index };
        let objects = &mut self.objects;
        let eol = content::settle(&bytes, rules.eol, || match before {
            Some(item) if mode::is_file(item.mode) => {
                let stored = objects.read(&item.id, Kind::Blob, content::MAX_WHOLE, budget)?;
                Ok(content::has_text_crlf(&stored))
            }
            _ => Ok(false),
        })?;
        if eol == Eol::Unknown {
            return either(d, mode, bytes);
        }
        let id = content::blob_id(&content::to_stored(bytes, eol))?;
        Ok(Side {
            item: Item { mode, id },
            source: Source::Disk(eol),
        })
    }

    /// A file that Git LFS stores as a pointer to its content. Its program is not run, but the
    /// pointer of a content of another size is another one.
    fn lfs_file(
        &mut self,
        d: &Difference<'_>,
        mode: u32,
        size: u64,
        budget: &Budget<'_>,
    ) -> Result<Side> {
        if size <= MAX_LFS_POINTER {
            let bytes = self.on_disk(d.path, MAX_LFS_POINTER, budget)?;
            // Not downloaded: the file is the pointer itself.
            if size == 0 || content::lfs_size(&bytes).is_some() {
                return Side::text(mode, bytes);
            }
        }
        // Without another pointer to compare with, only its program knows this one.
        let before = d.head.ok_or(Error::Unsupported)?;
        let before = self
            .objects
            .read(&before.id, Kind::Blob, MAX_LFS_POINTER, budget)?;
        let before = content::lfs_size(&before).ok_or(Error::Unsupported)?;
        if before == size {
            return Err(Error::Unsupported);
        }
        Side::text(mode, content::lfs_pointer(size))
    }

    fn link(&self, path: &[u8], budget: &Budget<'_>) -> Result<Side> {
        let target = std::fs::read_link(self.path_of(path, budget)?).map_err(|_| Error::Io)?;
        let target = target.to_str().ok_or(Error::Unsupported)?;
        Side::text(mode::LINK, target.replace('\\', "/").into_bytes())
    }

    /// The commit that a submodule is on, and whether it has changes of its own.
    fn submodule(&mut self, d: &Difference<'_>, budget: &Budget<'_>) -> Result<Side> {
        budget.check()?;
        let recorded = d.index.ok_or(Error::Damaged)?;
        let path = std::str::from_utf8(d.path).map_err(|_| Error::Unsupported)?;
        let folder = below(&self.root, path, budget)?.ok_or(Error::Io)?;
        if plain(&folder.join(".git"))?.is_none() {
            // Not downloaded.
            return Ok(recorded.into());
        }
        let Some(commit) = Repo::open(&folder, budget)?.head(budget)? else {
            return Ok(recorded.into());
        };
        let now = Item {
            mode: mode::COMMIT,
            id: commit,
        };
        if commit != recorded.id || self.config.ignored(path) != Ignore::Untracked {
            return Ok(now.into());
        }
        if self.depth == MAX_SUBMODULES {
            return Err(Error::TooLong);
        }
        let free = budget.memory_left();
        let dirty = Checkout::open(&folder, self.user, self.depth + 1, budget)
            .and_then(|mut inside| inside.is_dirty(budget));
        // What it held went away with it.
        budget.release(free.saturating_sub(budget.memory_left()));
        let dirty = dirty?;
        Ok(Side {
            item: now,
            source: if dirty {
                Source::Dirty
            } else {
                Source::Objects
            },
        })
    }
}

/// The file with content `bytes` when it is not known whether git would change its ends of line.
/// At least it is another one if neither content is there already.
fn either(d: &Difference<'_>, mode: u32, bytes: Vec<u8>) -> Result<Side> {
    let id = content::blob_id(&bytes)?;
    let changed = content::blob_id(&content::to_stored(bytes, Eol::Text))?;
    let is_there = |item: &Item| item.id == id || item.id == changed;
    if d.head.iter().chain(&d.index).any(is_there) {
        return Err(Error::Unsupported);
    }
    Ok(Side {
        item: Item { mode, id },
        source: Source::Unknown,
    })
}
