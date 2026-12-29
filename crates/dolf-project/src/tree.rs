//! Goes through the files of a commit, in the order of the index.

use gix_hash::ObjectId;
use gix_object::{CommitRefIter, Kind, TreeRefIter};

use crate::budget::Budget;
use crate::error::{Error, Result};
use crate::index::MAX_PATH;
use crate::mode;
use crate::objects::{MAX_TREE, Objects};

/// The folder at the root of `commit`.
pub(crate) fn root(
    objects: &mut Objects,
    commit: &ObjectId,
    budget: &Budget<'_>,
) -> Result<ObjectId> {
    let data = objects.read(commit, Kind::Commit, MAX_TREE, budget)?;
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
pub(crate) struct Tree<'a> {
    /// The folders on the way to the current file, all of them in memory.
    levels: Vec<Level>,
    path: Vec<u8>,
    current: Option<Item>,
    budget: &'a Budget<'a>,
}

impl Drop for Tree<'_> {
    fn drop(&mut self) {
        let held = self.levels.iter().map(|l| l.data.len()).sum();
        self.budget.release(held);
    }
}

impl<'a> Tree<'a> {
    /// The folder `id`; without it, nothing.
    pub(crate) fn new(
        objects: &mut Objects,
        id: Option<&ObjectId>,
        budget: &'a Budget<'a>,
    ) -> Result<Self> {
        let mut tree = Self {
            levels: Vec::new(),
            path: Vec::new(),
            current: None,
            budget,
        };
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
        let data = objects.read(id, Kind::Tree, MAX_TREE, self.budget)?;
        self.budget.hold(data.len())?;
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
            self.budget.release(level.data.len());
            self.levels.pop();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::endless;
    use std::fs;
    use std::path::Path;

    /// Stores a folder with one entry as the loose object `id`, and returns its length.
    fn store(place: &Path, id: ObjectId, entry: &[u8], inside: ObjectId) -> usize {
        let data = [entry, b"\0", inside.as_bytes()].concat();
        let object = [format!("tree {}\0", data.len()).as_bytes(), &data].concat();
        // The format of zlib, with a block that is not compressed.
        let len = u16::try_from(object.len()).unwrap();
        let mut packed = vec![0x78, 0x01, 1];
        packed.extend(len.to_le_bytes());
        packed.extend((!len).to_le_bytes());
        packed.extend(&object);
        let (a, b) = object.iter().fold((1_u32, 0_u32), |(a, b), byte| {
            let a = (a + u32::from(*byte)) % 65_521;
            (a, (b + a) % 65_521)
        });
        packed.extend((b << 16 | a).to_be_bytes());
        let hex = id.to_string();
        fs::create_dir_all(place.join(&hex[..2])).unwrap();
        fs::write(place.join(&hex[..2]).join(&hex[2..]), packed).unwrap();
        data.len()
    }

    #[test]
    fn only_the_open_folders_take_memory() {
        let dir = tempfile::tempdir().unwrap();
        let place = dir.path().join("objects");
        let id = |n: u8| ObjectId::from([n; 20]);
        let outer = store(&place, id(1), b"40000 folder", id(2));
        let inner = store(&place, id(2), b"100644 x", id(3));
        let budget = endless();
        let mut objects = Objects::open(dir.path(), &budget).unwrap();
        let whole = budget.memory_left();
        let mut tree = Tree::new(&mut objects, Some(&id(1)), &budget).unwrap();
        assert_eq!(budget.memory_left(), whole - outer);
        tree.enter(&mut objects).unwrap();
        assert_eq!(tree.path(), b"folder/x");
        assert_eq!(budget.memory_left(), whole - outer - inner);
        tree.advance().unwrap();
        assert_eq!(tree.current(), None);
        assert_eq!(budget.memory_left(), whole);
        // One that is left in the middle gives it back too.
        drop(Tree::new(&mut objects, Some(&id(1)), &budget).unwrap());
        assert_eq!(budget.memory_left(), whole);
        budget.hold(whole - outer - inner + 1).unwrap();
        let mut tree = Tree::new(&mut objects, Some(&id(1)), &budget).unwrap();
        assert_eq!(tree.enter(&mut objects), Err(Error::TooLong));
    }
}
