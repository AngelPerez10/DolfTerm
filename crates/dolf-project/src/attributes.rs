//! What `.gitattributes` says of a file: how it is stored, and whether it is text.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gix_attributes::glob::pattern::Case;
use gix_attributes::search::{MetadataCollection, Outcome};
use gix_attributes::{Search, StateRef};
use gix_hash::ObjectId;
use gix_object::Kind;

use crate::budget::Budget;
use crate::config::Config;
use crate::error::{Error, Result};
use crate::files::{below, folder, read};
use crate::index::Index;
use crate::mode;
use crate::objects::Objects;
use crate::repo::{Repo, is_file_name};
use crate::user::UserFiles;

mod patterns;
mod rules;

use rules::NAMES;
pub(crate) use rules::{Filter, Rules};

/// Longest file of attributes.
const MAX_ATTRIBUTES: u64 = 512 * 1024;
/// Memory that one byte of attributes may take. The most is a list of short names, all of them
/// different: up to 210 were measured.
const MEMORY_OF_BYTE: usize = 256;
/// Files of attributes that are tracked.
const MAX_TRACKED: usize = 10_000;

/// A folder that was read.
struct Level {
    /// Length of its path in [`Attributes::open`].
    len: usize,
    /// How many of [`Attributes::folders`] there were before its own.
    before: usize,
    /// Its place, if it is on disk. No folder from the root down to it is a link. The error is
    /// that its attributes, or those of a folder above, are not known.
    place: Result<Option<PathBuf>>,
}

pub(crate) struct Attributes {
    config: Config,
    names: MetadataCollection,
    /// The global ones and those of the folders down to `open`: the last one wins. Each one is a
    /// part of a file, to look at the clock between two of them.
    folders: Vec<Search>,
    /// `.git/info/attributes`: it wins over the others.
    info: Vec<Search>,
    /// Path of the last folder, with a `/` at the end.
    open: String,
    levels: Vec<Level>,
    /// The ones that are tracked, by their folder: git uses them if they are not on disk.
    tracked: HashMap<String, ObjectId>,
    /// Folders whose attributes were already taken out of the memory of the reading. It does not
    /// come back when they are left, because their names stay in `names`.
    held: HashSet<String>,
    /// Why those that count for every file are not known.
    failed: Option<Error>,
    found: Outcome,
}

impl Attributes {
    /// Attributes that cannot be known are an error of each file, not of this.
    pub(crate) fn new(
        repo: &Repo,
        config: &Config,
        user: &UserFiles,
        index: &Index,
        objects: &mut Objects,
        budget: &Budget<'_>,
    ) -> Result<Self> {
        let mut names = MetadataCollection::default();
        // `binary`, which git has built in.
        let binary = b"[attr]binary -diff -merge -text";
        let folders = searches(binary, "", &mut names, budget)?;
        let mut this = Self {
            config: config.clone(),
            names,
            folders,
            info: Vec::new(),
            open: String::new(),
            levels: Vec::new(),
            tracked: tracked(index, budget)?,
            held: HashSet::new(),
            failed: None,
            found: Outcome::default(),
        };
        for file in user.attributes(config.attributes.as_deref()) {
            // One of the user that cannot be read changes nothing.
            if let Ok(Some(text)) = read(&file, MAX_ATTRIBUTES) {
                let more = this.for_all(&text, budget)?;
                this.folders.extend(more);
            }
        }
        this.enter(Ok(Some(repo.root.clone())), objects, budget)?;
        if let Some(info) = below(&repo.common, "info", budget)?
            && let Some(text) = read(&info.join("attributes"), MAX_ATTRIBUTES)?
        {
            this.info = this.for_all(&text, budget)?;
        }
        Ok(this)
    }

    /// The rules of the file at `path`, with `/` and from the root.
    pub(crate) fn of(
        &mut self,
        path: &[u8],
        objects: &mut Objects,
        budget: &Budget<'_>,
    ) -> Result<Rules> {
        let path = std::str::from_utf8(path).map_err(|_| Error::Unsupported)?;
        let folder = &path[..path.rfind('/').map_or(0, |at| at + 1)];
        self.go_to(folder, objects, budget)?;
        let last = self.levels.last().and_then(|l| l.place.as_ref().err());
        if let Some(e) = self.failed.or(last.copied()) {
            return Err(e);
        }
        if path.len() > patterns::MAX_PATH {
            return Err(Error::TooLong);
        }
        let case = if self.config.ignore_case {
            Case::Fold
        } else {
            Case::Sensitive
        };
        self.found.initialize_with_selection(&self.names, NAMES);
        for part in self.folders.iter().chain(&self.info).rev() {
            if self.found.is_done() {
                break;
            }
            budget.check()?;
            part.pattern_matching_relative_path(path.into(), case, Some(false), &mut self.found);
        }
        let mut states = [StateRef::Unspecified; NAMES.len()];
        for (state, found) in states.iter_mut().zip(self.found.iter_selected()) {
            *state = found.assignment.state;
        }
        Ok(Rules::new(states, &self.config))
    }

    /// Leaves open the folders down to `folder`, which ends in `/` unless it is the root.
    fn go_to(&mut self, folder: &str, objects: &mut Objects, budget: &Budget<'_>) -> Result<()> {
        while self.levels.len() > 1 && !folder.starts_with(self.open.as_str()) {
            if let Some(level) = self.levels.pop() {
                self.folders.truncate(level.before);
            }
            self.open.truncate(self.levels.last().map_or(0, |l| l.len));
        }
        for name in folder[self.open.len()..].split_terminator('/') {
            let place = match self.levels.last().map(|l| &l.place) {
                Some(Err(e)) => Err(*e),
                _ if !is_file_name(name) => Err(Error::Unsupported),
                Some(Ok(Some(above))) => Ok(Some(above.join(name))),
                Some(Ok(None)) | None => Ok(None),
            };
            let before = self.open.len();
            self.open.push_str(name);
            self.open.push('/');
            self.enter(place, objects, budget)
                .inspect_err(|_| self.open.truncate(before))?;
        }
        Ok(())
    }

    /// Reads the folder [`Attributes::open`], that would be at `place`. It only fails if the
    /// reading ends.
    fn enter(
        &mut self,
        place: Result<Option<PathBuf>>,
        objects: &mut Objects,
        budget: &Budget<'_>,
    ) -> Result<()> {
        let before = self.folders.len();
        let place = match place.and_then(|place| self.read_open(place, objects, budget)) {
            Err(e) if e.ends() => return Err(e),
            place => place,
        };
        self.levels.push(Level {
            len: self.open.len(),
            before,
            place,
        });
        Ok(())
    }

    /// Adds the attributes of the folder [`Attributes::open`], and returns its place.
    fn read_open(
        &mut self,
        place: Option<PathBuf>,
        objects: &mut Objects,
        budget: &Budget<'_>,
    ) -> Result<Option<PathBuf>> {
        budget.check()?;
        let place = place.map(folder).transpose()?.flatten();
        let on_disk = match &place {
            Some(place) => read(&place.join(".gitattributes"), MAX_ATTRIBUTES)?,
            None => None,
        };
        let text = match (on_disk, self.tracked.get(&self.open)) {
            (Some(text), _) => text,
            (None, Some(id)) => objects.read(id, Kind::Blob, MAX_ATTRIBUTES, budget)?,
            (None, None) => return Ok(place),
        };
        if !self.held.contains(&self.open) {
            budget.hold(text.len() * MEMORY_OF_BYTE)?;
            self.held.insert(self.open.clone());
        }
        let more = searches(&text, &self.open, &mut self.names, budget)?;
        self.folders.extend(more);
        Ok(place)
    }

    /// Those of `text`, that are not of any folder. If they are not known, no file is.
    fn for_all(&mut self, text: &[u8], budget: &Budget<'_>) -> Result<Vec<Search>> {
        let held = budget.hold(text.len() * MEMORY_OF_BYTE);
        held.and_then(|()| searches(text, "", &mut self.names, budget))
            .or_else(|e| {
                self.failed = Some(e);
                if e.ends() { Err(e) } else { Ok(Vec::new()) }
            })
    }
}

/// The attributes of `folder`, in parts. Only those at the root may define a macro.
fn searches(
    text: &[u8],
    folder: &str,
    names: &mut MetadataCollection,
    budget: &Budget<'_>,
) -> Result<Vec<Search>> {
    // `gix` works out from both paths where the patterns start.
    let root = Path::new("root");
    let source = root.join(folder).join(".gitattributes");
    let macros = folder.is_empty();
    let mut searches = Vec::new();
    for part in patterns::parts(text)? {
        budget.check()?;
        let mut search = Search::default();
        search
            .add_patterns_buffer(&part, source.clone(), Some(root), names, macros)
            .map_err(|_| Error::Damaged)?;
        searches.push(search);
    }
    Ok(searches)
}

/// The files of attributes of `index`, by their folder.
fn tracked(index: &Index, budget: &Budget<'_>) -> Result<HashMap<String, ObjectId>> {
    let mut found = HashMap::new();
    let mut entries = index.entries();
    let mut n = 0;
    while let Some(entry) = entries.next()? {
        n += 1;
        budget.check_some(n)?;
        let folder = entries.path().strip_suffix(b".gitattributes");
        if let Some(folder) = folder.and_then(|f| std::str::from_utf8(f).ok())
            && (folder.is_empty() || folder.ends_with('/'))
            && mode::is_file(entry.mode)
        {
            if found.len() == MAX_TRACKED {
                return Err(Error::TooLong);
            }
            budget.hold(folder.len())?;
            found.insert(folder.to_owned(), entry.id);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
