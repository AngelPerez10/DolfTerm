//! A repository, open to compare its files with its last commit.

use std::path::Path;

use gix_hash::ObjectId;

use crate::attributes::Attributes;
use crate::budget::Budget;
use crate::compare::{Difference, Next, Sides};
use crate::config::{Config, Source};
use crate::error::{Error, Result};
use crate::files::read;
use crate::folders::Folders;
use crate::index::Index;
use crate::objects::Objects;
use crate::reader::Reader;
use crate::repo::Repo;
use crate::tree;
use crate::user::{MAX_SETTINGS, UserFiles};

pub(crate) struct Checkout<'a> {
    pub(crate) reader: Reader<'a>,
    index: Index,
    folders: Folders,
    /// The folder of the last commit.
    head: Option<ObjectId>,
}

impl<'a> Checkout<'a> {
    /// `depth` is how many submodules this one is inside of.
    pub(crate) fn open(
        root: &Path,
        user: &'a UserFiles,
        depth: u32,
        budget: &Budget<'_>,
    ) -> Result<Self> {
        budget.check()?;
        let repo = Repo::open(root, budget)?;
        let config = settings(&repo, user)?;
        let mut objects = Objects::open(&repo.common, budget)?;
        let head = match repo.head(budget)? {
            Some(commit) => Some(tree::root(&mut objects, &commit, budget)?),
            None => None,
        };
        let index = Index::open(&repo, budget)?;
        let attributes = Attributes::new(&repo, &config, user, &index, &mut objects, budget)?;
        Ok(Self {
            folders: Folders::new(&repo.root, index.len(), budget)?,
            reader: Reader {
                root: repo.root,
                config,
                objects,
                attributes,
                user,
                depth,
            },
            index,
            head,
        })
    }

    /// Calls `each` with every path that may not be as in the last commit.
    pub(crate) fn compare(
        &mut self,
        budget: &Budget<'_>,
        each: &mut dyn FnMut(&mut Reader<'a>, &Difference<'_>) -> Result<Next>,
    ) -> Result<()> {
        let mut sides = Sides {
            index: &self.index,
            folders: &mut self.folders,
        };
        sides.compare(&mut self.reader, self.head.as_ref(), budget, each)
    }

    /// Whether some tracked file is not as in the last commit, or is staged.
    pub(crate) fn is_dirty(&mut self, budget: &Budget<'_>) -> Result<bool> {
        let mut dirty = false;
        self.compare(budget, &mut |reader, d| {
            dirty = d.head != d.index
                || d.conflict
                || !reader.now(d, budget)?.is_some_and(|now| now.is(d.index));
            Ok(if dirty { Next::Enough } else { Next::More })
        })?;
        Ok(dirty)
    }
}

/// The settings that count for `repo`.
fn settings(repo: &Repo, user: &UserFiles) -> Result<Config> {
    let mut config = user.config();
    // Git does not need it to be right.
    if let Ok(Some(modules)) = read(&repo.root.join(".gitmodules"), MAX_SETTINGS) {
        let _ = config.add(&modules, Source::Modules);
    }
    if let Some(own) = read(&repo.common.join("config"), MAX_SETTINGS)? {
        config.add(&own, Source::Repository)?;
    }
    if config.per_worktree {
        if let Some(own) = read(&repo.own.join("config.worktree"), MAX_SETTINGS)? {
            config.add(&own, Source::Repository)?;
        }
    } else if repo.own != repo.common {
        // A linked worktree: these two are about the main one.
        config.bare = false;
        config.worktree = None;
    }
    let elsewhere = config.worktree.as_ref().is_some_and(|w| {
        let folder = std::path::absolute(repo.own.join(w));
        !folder.is_ok_and(|f| is_same_folder(&f, &repo.root))
    });
    if config.unsupported || config.bare || elsewhere {
        return Err(Error::Unsupported);
    }
    Ok(config)
}

fn is_same_folder(a: &Path, b: &Path) -> bool {
    let mut both = a.components().zip(b.components());
    a.components().count() == b.components().count()
        && both.all(|(a, b)| a.as_os_str().eq_ignore_ascii_case(b.as_os_str()))
}
