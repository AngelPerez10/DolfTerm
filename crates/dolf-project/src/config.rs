//! The few git settings that change what is counted.

use std::collections::{HashMap, HashSet};

use gix_imara_diff::Algorithm;

use crate::error::{Error, Result};

/// What of a submodule does not count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ignore {
    /// Only its untracked files, as `git diff` does.
    Untracked,
    /// Whatever is not another commit.
    Dirty,
    All,
}

/// Whose settings are read: some only mean something in those of the repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    User,
    Repository,
    /// `.gitmodules`: anyone can commit it.
    Modules,
}

#[derive(Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // One per setting of git, and each has its own meaning.
pub(crate) struct Config {
    /// `core.autocrlf`, `true` or `input`: both turn CRLF into LF on the way in. `None` if a file
    /// that is not read could have changed it.
    pub(crate) crlf: Option<bool>,
    pub(crate) file_mode: bool,
    pub(crate) symlinks: bool,
    pub(crate) ignore_case: bool,
    /// `core.sparseCheckout`, without `sparse.expectFilesOutsideOfPatterns`: a file that should
    /// not be on disk counts if it is.
    sparse: bool,
    sparse_with_others: bool,
    pub(crate) bare: bool,
    pub(crate) worktree: Option<String>,
    pub(crate) attributes: Option<String>,
    pub(crate) renames: bool,
    pub(crate) algorithm: Algorithm,
    /// Names of the filters with a program that git would run on the way in.
    filters: HashSet<String>,
    /// There are more settings, in files that are not read or not understood.
    includes: bool,
    pub(crate) submodules: Option<Ignore>,
    /// By the name of the submodule.
    pub(crate) submodule: HashMap<String, Ignore>,
    /// Path of a submodule to its name.
    pub(crate) modules: HashMap<String, String>,
    pub(crate) per_worktree: bool,
    pub(crate) unsupported: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            crlf: Some(false),
            file_mode: true,
            // Unlike in other systems: Git for Windows starts with them off.
            symlinks: false,
            ignore_case: false,
            sparse: false,
            sparse_with_others: false,
            bare: false,
            worktree: None,
            attributes: None,
            renames: true,
            algorithm: Algorithm::Myers,
            filters: HashSet::new(),
            includes: false,
            submodules: None,
            submodule: HashMap::new(),
            modules: HashMap::new(),
            per_worktree: false,
            unsupported: false,
        }
    }
}

impl Config {
    /// Adds the settings of `text`: the last one read is the one that counts. `include.path` is
    /// not followed, since it may lead to the network.
    pub(crate) fn add(&mut self, text: &[u8], source: Source) -> Result<()> {
        parse(text, &mut |setting| self.set(setting, source))
    }

    /// There are settings that are not known, and could be any.
    pub(crate) fn miss(&mut self) {
        self.includes = true;
        self.crlf = None;
    }

    /// What of the submodule at `path` does not count.
    pub(crate) fn ignored(&self, path: &str) -> Ignore {
        let own = self.modules.get(path).and_then(|n| self.submodule.get(n));
        own.copied()
            .or(self.submodules)
            .unwrap_or(Ignore::Untracked)
    }

    /// Whether git may run a program to store a file with the attribute `filter=name`.
    pub(crate) fn has_filter(&self, name: &str) -> bool {
        self.includes || self.filters.contains(name)
    }

    /// Whether the folder is looked at for a file that is recorded as not being there.
    pub(crate) fn looks_for_skipped(&self) -> bool {
        self.sparse && !self.sparse_with_others
    }

    fn set(&mut self, s: &Setting<'_>, source: Source) {
        let value = s.value.unwrap_or("true");
        let own = source == Source::Repository;
        match (s.section, s.key) {
            ("submodule", "ignore") => {
                if let Some(ignore) = ignore(value) {
                    self.submodule.insert(s.subsection.to_owned(), ignore);
                }
            }
            ("submodule", "path") if source == Source::Modules => {
                self.modules
                    .insert(value.to_owned(), s.subsection.to_owned());
            }
            _ if source == Source::Modules => {}
            ("filter", "clean" | "process") if !value.is_empty() => {
                self.filters.insert(s.subsection.to_owned());
            }
            ("include" | "includeif", "path") => self.miss(),
            // `[core "x"]` or `[diff "x"]` are about something else.
            ("core" | "diff" | "sparse", _) if !s.subsection.is_empty() => {}
            ("core", "autocrlf") => {
                self.crlf = Some(value.eq_ignore_ascii_case("input") || truth(value));
            }
            ("core", "sparsecheckout") => self.sparse = truth(value),
            ("sparse", "expectfilesoutsideofpatterns") => self.sparse_with_others = truth(value),
            ("core", "filemode") => self.file_mode = truth(value),
            ("core", "symlinks") => self.symlinks = truth(value),
            ("core", "ignorecase") => self.ignore_case = truth(value),
            ("core", "attributesfile") => self.attributes = Some(value.to_owned()),
            ("core", "bare") if own => self.bare = truth(value),
            ("core", "worktree") if own => self.worktree = Some(value.to_owned()),
            ("core", "repositoryformatversion") if own => {
                self.unsupported |= !matches!(value, "0" | "1");
            }
            ("diff", "renames") => {
                self.renames = truth(value) || matches!(value, "copies" | "copy");
            }
            ("diff", "algorithm") => {
                self.algorithm = match value.to_ascii_lowercase().as_str() {
                    "minimal" => Algorithm::MyersMinimal,
                    // Without an implementation of `patience`, the closest one.
                    "histogram" | "patience" => Algorithm::Histogram,
                    _ => Algorithm::Myers,
                };
            }
            ("diff", "ignoresubmodules") => self.submodules = ignore(value),
            ("extensions", key) if own => match key {
                "worktreeconfig" => self.per_worktree = truth(value),
                "objectformat" => self.unsupported |= value != "sha1",
                "refstorage" => self.unsupported |= value != "files",
                "noop"
                | "preciousobjects"
                | "partialclone"
                | "relativeworktrees"
                | "compatobjectformat"
                | "submodulepathconfig" => {}
                // Git does not touch a repository that says it needs something unknown.
                _ => self.unsupported = true,
            },
            _ => {}
        }
    }
}

fn ignore(value: &str) -> Option<Ignore> {
    match value {
        "all" => Some(Ignore::All),
        "dirty" => Some(Ignore::Dirty),
        "untracked" | "none" => Some(Ignore::Untracked),
        _ => None,
    }
}

fn truth(value: &str) -> bool {
    ["true", "yes", "on"]
        .iter()
        .any(|t| value.eq_ignore_ascii_case(t))
        || value.parse::<i64>().is_ok_and(|n| n != 0)
}

/// One line of a file of settings.
struct Setting<'a> {
    /// In lower case.
    section: &'a str,
    subsection: &'a str,
    /// In lower case.
    key: &'a str,
    /// `None` if the line is only the key.
    value: Option<&'a str>,
}

fn parse(text: &[u8], each: &mut dyn FnMut(&Setting<'_>)) -> Result<()> {
    // Git reads bytes: one in the name of the user has nothing to do with what is looked for.
    let text = String::from_utf8_lossy(text);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut section = String::new();
    let mut subsection = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let mut line = line.trim();
        if let Some(rest) = line.strip_prefix('[') {
            line = header(rest, &mut section, &mut subsection)?.trim();
        }
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        let end = line
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(line.len());
        let (key, rest) = line.split_at(end);
        let rest = rest.trim_start();
        if key.is_empty() || section.is_empty() {
            return Err(Error::Damaged);
        }
        let value = match rest.strip_prefix('=') {
            Some(first) => Some(value(first, &mut lines)?),
            None if rest.is_empty() || rest.starts_with(['#', ';']) => None,
            None => return Err(Error::Damaged),
        };
        each(&Setting {
            section: &section,
            subsection: &subsection,
            key: &key.to_ascii_lowercase(),
            value: value.as_deref(),
        });
    }
    Ok(())
}

/// Reads what follows the `[` of a section, and returns what follows its `]`.
fn header<'a>(rest: &'a str, section: &mut String, subsection: &mut String) -> Result<&'a str> {
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.'))
        .ok_or(Error::Damaged)?;
    let (name, rest) = rest.split_at(end);
    let (name, old_style) = name.split_once('.').unwrap_or((name, ""));
    *section = name.to_ascii_lowercase();
    *subsection = old_style.to_ascii_lowercase();
    let rest = rest.trim_start();
    if let Some(after) = rest.strip_prefix(']') {
        return Ok(after);
    }
    subsection.clear();
    let mut chars = rest.strip_prefix('"').ok_or(Error::Damaged)?.chars();
    loop {
        match chars.next().ok_or(Error::Damaged)? {
            '"' => break,
            '\\' => subsection.push(chars.next().ok_or(Error::Damaged)?),
            c => subsection.push(c),
        }
    }
    let rest = chars.as_str().trim_start();
    rest.strip_prefix(']').ok_or(Error::Damaged)
}

/// The value that starts at `first`, which a `\` at the end of the line carries on to the next.
fn value(first: &str, lines: &mut std::str::Lines<'_>) -> Result<String> {
    let mut value = String::new();
    // Up to where the spaces at the end do not count.
    let mut kept = 0;
    let mut quoted = false;
    let mut chars = first.trim_start().chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                kept = value.len();
            }
            '\\' => {
                match chars.next() {
                    None => chars = lines.next().ok_or(Error::Damaged)?.chars(),
                    Some('n') => value.push('\n'),
                    Some('t') => value.push('\t'),
                    Some('b') => value.push('\u{8}'),
                    Some(c @ ('"' | '\\')) => value.push(c),
                    Some(_) => return Err(Error::Damaged),
                }
                kept = value.len();
            }
            '#' | ';' if !quoted => break,
            c => {
                value.push(c);
                if quoted || !c.is_whitespace() {
                    kept = value.len();
                }
            }
        }
    }
    if quoted {
        return Err(Error::Damaged);
    }
    value.truncate(kept);
    Ok(value)
}

#[cfg(test)]
mod tests;
