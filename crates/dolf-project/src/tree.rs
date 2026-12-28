//! Goes through the files of a commit, in the order of the index.

use gix_hash::ObjectId;
use gix_object::{CommitRefIter, Kind, TreeRefIter};

use crate::error::{Error, Result};
use crate::index::MAX_PATH;
use crate::mode;
use crate::objects::{MAX_TREE, Objects};

/// Bytes of the folders on the way to the current file, all of them in memory.
const MAX_HELD: usize = 64 * 1024 * 1024;

/// The folder at the root of `commit`.
pub(crate) fn root(objects: &mut Objects, commit: &ObjectId) -> Result<ObjectId> {
    let data = objects.read(commit, Kind::Commit, MAX_TREE)?;
    CommitRefIter::from_bytes(&data, commit.kind())
        .tree_id()
        .map_err(|_| Error::Damaged)
}

/// Something in a folder of the commit. Its path is in [`Tree::path`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) mode: u32,
    pub(crate) id: ObjectId,
}

struct Level {
    data: Vec<u8>,
    /// Where the next entry starts.
    at: usize,
    /// Length of the path of the folder, with its `/`.
    len: usize,
}

/// The files and folders of a commit. A folder comes before what it has inside, which only
/// comes if it is entered.
#[derive(Default)]
pub(crate) struct Tree {
    levels: Vec<Level>,
    path: Vec<u8>,
    held: usize,
    current: Option<Item>,
}

impl Tree {
    /// The folder `id`; without it, nothing.
    pub(crate) fn new(objects: &mut Objects, id: Option<&ObjectId>) -> Result<Self> {
        let mut tree = Self::default();
        if let Some(id) = id {
            tree.open(objects, id)?;
        }
        tree.advance()?;
        Ok(tree)
    }

    pub(crate) fn current(&self) -> Option<Item> {
        self.current
    }

    /// The path of the current one, without a `/` at the end.
    pub(crate) fn path(&self) -> &[u8] {
        &self.path
    }

    /// Goes into the current folder.
    pub(crate) fn enter(&mut self, objects: &mut Objects) -> Result<()> {
        if let Some(Item { id, .. }) = self.current {
            self.path.push(b'/');
            self.open(objects, &id)?;
        }
        self.advance()
    }

    fn open(&mut self, objects: &mut Objects, id: &ObjectId) -> Result<()> {
        let data = objects.read(id, Kind::Tree, MAX_TREE)?;
        self.held += data.len();
        if self.held > MAX_HELD {
            return Err(Error::TooLong);
        }
        self.levels.push(Level {
            data,
            at: 0,
            len: self.path.len(),
        });
        Ok(())
    }

    /// Moves on to the next one, over what the current folder has inside.
    pub(crate) fn advance(&mut self) -> Result<()> {
        self.current = None;
        while let Some(level) = self.levels.last_mut() {
            self.path.truncate(level.len);
            let rest = level.data.get(level.at..).unwrap_or_default();
            let mut entries = TreeRefIter::from_bytes(rest, gix_hash::Kind::Sha1);
            if let Some(entry) = entries.next() {
                let entry = entry.map_err(|_| Error::Damaged)?;
                let name: &[u8] = entry.filename;
                self.path.extend_from_slice(name);
                if name.is_empty() || name.contains(&b'/') || self.path.len() > MAX_PATH {
                    return Err(Error::Damaged);
                }
                self.current = Some(Item {
                    mode: mode::known(u32::from(entry.mode.value())).ok_or(Error::Damaged)?,
                    id: entry.oid.to_owned(),
                });
                level.at = level.data.len() - entries.remaining_bytes().len();
                return Ok(());
            }
            self.held -= level.data.len();
            self.levels.pop();
        }
        Ok(())
    }
}
