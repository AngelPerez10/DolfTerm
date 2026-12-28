//! What `.gitattributes` says of a file: how it is stored, and whether it is text.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gix_attributes::glob::pattern::Case;
use gix_attributes::search::{MetadataCollection, Outcome};
use gix_attributes::{Search, StateRef};
use gix_hash::ObjectId;
use gix_object::Kind;

use crate::config::Config;
use crate::content::Eol;
use crate::error::{Error, Result};
use crate::files::{below, read};
use crate::index::Index;
use crate::mode;
use crate::objects::Objects;
use crate::repo::{Repo, is_file_name};
use crate::user::UserFiles;

/// Bytes of attributes that count at once, with those of the folders above. In memory they take
/// some fifty times more.
const MAX_ATTRIBUTES: u64 = 512 * 1024;
/// Files of attributes that are tracked.
const MAX_TRACKED: usize = 10_000;
/// The attributes that are asked for.
const NAMES: [&str; 7] = [
    "text",
    "crlf",
    "eol",
    "diff",
    "filter",
    "ident",
    "working-tree-encoding",
];

/// Something other than the ends of line that git does to a file before storing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    None,
    /// Git LFS stores a pointer to the content.
    Lfs,
    /// A program, that is never run, or something that is not done here.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rules {
    pub(crate) eol: Eol,
    /// `Some` if the attributes say whether its lines are compared.
    pub(crate) text: Option<bool>,
    pub(crate) filter: Filter,
    /// `$Id$` is written with the id of the file.
    pub(crate) ident: bool,
}

/// A folder that was read.
struct Level {
    /// Length of its path in [`Attributes::open`].
    len: usize,
    /// Of its attributes, if it has any.
    bytes: Option<usize>,
}

pub(crate) struct Attributes {
    root: PathBuf,
    config: Config,
    names: MetadataCollection,
    /// `.git/info/attributes`: it wins over the others.
    info: Search,
    /// The global ones and those of the folders down to `open`.
    folders: Search,
    /// Path of the last folder, with a `/` at the end.
    open: String,
    levels: Vec<Level>,
    /// The ones that are tracked, by their folder: git uses them if they are not on disk.
    tracked: HashMap<String, ObjectId>,
    found: Outcome,
}

impl Attributes {
    pub(crate) fn new(
        repo: &Repo,
        config: &Config,
        user: &UserFiles,
        index: &Index,
        objects: &mut Objects,
    ) -> Result<Self> {
        let mut this = Self {
            root: repo.root.clone(),
            config: config.clone(),
            names: MetadataCollection::default(),
            info: Search::default(),
            folders: Search::default(),
            open: String::new(),
            levels: Vec::new(),
            tracked: tracked(index)?,
            found: Outcome::default(),
        };
        // `binary`, which git has built in.
        this.add_folder(b"[attr]binary -diff -merge -text", "", true)?;
        for file in user.attributes(config.attributes.as_deref()) {
            // One of the user that cannot be read changes nothing.
            if let Ok(Some(text)) = read(&file, MAX_ATTRIBUTES) {
                this.add_folder(&text, "", true)?;
            }
        }
        this.enter("", objects)?;
        if let Some(info) = below(&repo.common, "info")?
            && let Some(text) = read(&info.join("attributes"), MAX_ATTRIBUTES)?
        {
            let names = &mut this.names;
            this.info
                .add_patterns_buffer(&text, "info".into(), None, names, true)
                .map_err(|_| Error::Damaged)?;
        }
        Ok(this)
    }

    /// The rules of the file at `path`, with `/` and from the root.
    pub(crate) fn of(&mut self, path: &[u8], objects: &mut Objects) -> Result<Rules> {
        let path = std::str::from_utf8(path).map_err(|_| Error::Unsupported)?;
        let folder = &path[..path.rfind('/').map_or(0, |at| at + 1)];
        while self.levels.len() > 1 && !folder.starts_with(self.open.as_str()) {
            if self.levels.pop().is_some_and(|l| l.bytes.is_some()) {
                self.folders.pop_pattern_list();
            }
            self.open.truncate(self.levels.last().map_or(0, |l| l.len));
        }
        for name in folder[self.open.len()..].split_terminator('/') {
            self.enter(name, objects)?;
        }
        let case = if self.config.ignore_case {
            Case::Fold
        } else {
            Case::Sensitive
        };
        self.found.initialize_with_selection(&self.names, NAMES);
        for search in [&self.info, &self.folders] {
            if self.found.is_done() {
                break;
            }
            search.pattern_matching_relative_path(path.into(), case, Some(false), &mut self.found);
        }
        Ok(self.rules())
    }

    /// Reads the attributes of the folder `name` of the last one, or of the root if empty.
    fn enter(&mut self, name: &str, objects: &mut Objects) -> Result<()> {
        if !name.is_empty() {
            if !is_file_name(name) {
                return Err(Error::Unsupported);
            }
            self.open.push_str(name);
            self.open.push('/');
        }
        let bytes = self.read_open(objects).inspect_err(|_| {
            // It is tried again with the next file.
            self.open.truncate(self.levels.last().map_or(0, |l| l.len));
        })?;
        let len = self.open.len();
        self.levels.push(Level { len, bytes });
        Ok(())
    }

    /// Adds the attributes of the folder [`Attributes::open`], and says how many bytes they are.
    fn read_open(&mut self, objects: &mut Objects) -> Result<Option<usize>> {
        let open = self.open.clone();
        let folder = match open.trim_end_matches('/') {
            "" => Some(self.root.clone()),
            folder => below(&self.root, folder)?,
        };
        let on_disk = match folder {
            Some(folder) => read(&folder.join(".gitattributes"), MAX_ATTRIBUTES)?,
            None => None,
        };
        let text = match (on_disk, self.tracked.get(&open)) {
            (Some(text), _) => text,
            (None, Some(id)) => objects.read(id, Kind::Blob, MAX_ATTRIBUTES)?,
            (None, None) => return Ok(None),
        };
        let held: usize = self.levels.iter().filter_map(|l| l.bytes).sum();
        if (held + text.len()) as u64 > MAX_ATTRIBUTES {
            return Err(Error::TooLong);
        }
        // Only the one at the root may define a macro.
        self.add_folder(&text, &open, open.is_empty())?;
        Ok(Some(text.len()))
    }

    fn add_folder(&mut self, text: &[u8], folder: &str, macros: bool) -> Result<()> {
        // `gix` works out from both paths where the patterns start.
        let root = Path::new("root");
        let source = root.join(folder).join(".gitattributes");
        self.folders
            .add_patterns_buffer(text, source, Some(root), &mut self.names, macros)
            .map_err(|_| Error::Damaged)
    }

    fn rules(&self) -> Rules {
        let mut states = [StateRef::Unspecified; NAMES.len()];
        for (state, found) in states.iter_mut().zip(self.found.iter_selected()) {
            *state = found.assignment.state;
        }
        let [text, crlf, eol, diff, filter, ident, encoding] = states;
        Rules {
            eol: self.eol(text, crlf, eol),
            text: match diff {
                StateRef::Set => Some(true),
                StateRef::Unset => Some(false),
                _ => None,
            },
            filter: match (self.filter(value(filter)), value(encoding)) {
                (_, Some(encoding)) if !encoding.eq_ignore_ascii_case(b"utf-8") => Filter::Other,
                (filter, _) => filter,
            },
            ident: ident == StateRef::Set,
        }
    }

    fn filter(&self, name: Option<&[u8]>) -> Filter {
        let Some(name) = name.and_then(|n| std::str::from_utf8(n).ok()) else {
            return Filter::None;
        };
        // One without a program does nothing.
        match name {
            _ if !self.config.has_filter(name) => Filter::None,
            "lfs" => Filter::Lfs,
            _ => Filter::Other,
        }
    }

    /// Whether git turns CRLF into LF. `crlf` is the old name of `text`.
    fn eol(&self, text: StateRef<'_>, crlf: StateRef<'_>, eol: StateRef<'_>) -> Eol {
        let own = |state| match state {
            StateRef::Set => Some(Eol::Text),
            StateRef::Unset => Some(Eol::Keep),
            _ => match value(state) {
                Some(b"auto") => Some(Eol::Auto),
                Some(b"input") => Some(Eol::Text),
                _ => None,
            },
        };
        let says_eol = matches!(value(eol), Some(b"lf" | b"crlf"));
        match own(text).or_else(|| own(crlf)) {
            Some(own) => own,
            None if says_eol => Eol::Text,
            None if self.config.crlf => Eol::Auto,
            None => Eol::Keep,
        }
    }
}

/// The files of attributes of `index`, by their folder.
fn tracked(index: &Index) -> Result<HashMap<String, ObjectId>> {
    let mut found = HashMap::new();
    let mut entries = index.entries();
    while let Some(entry) = entries.next()? {
        let folder = entries.path().strip_suffix(b".gitattributes");
        if let Some(folder) = folder.and_then(|f| std::str::from_utf8(f).ok())
            && (folder.is_empty() || folder.ends_with('/'))
            && mode::is_file(entry.mode)
        {
            if found.len() == MAX_TRACKED {
                return Err(Error::TooLong);
            }
            found.insert(folder.to_owned(), entry.id);
        }
    }
    Ok(found)
}

fn value(state: StateRef<'_>) -> Option<&[u8]> {
    match state {
        StateRef::Value(value) => Some(value.as_bstr()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
