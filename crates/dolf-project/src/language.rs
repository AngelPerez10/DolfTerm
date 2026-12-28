//! The language of a project, by the file that describes it.

use std::path::Path;

use crate::Language;
use crate::files::plain;

/// In one folder, the first that is there wins. A `package.json` is also in projects of other
/// languages, for their tools, so those come before it; and a `Cargo.toml` next to a
/// `pyproject.toml` is a Python module written in Rust.
const MANIFESTS: [(&str, Language); 6] = [
    ("Cargo.toml", Language::Rust),
    ("go.mod", Language::Go),
    ("pyproject.toml", Language::Python),
    ("requirements.txt", Language::Python),
    ("tsconfig.json", Language::TypeScript),
    ("package.json", Language::JavaScript),
];

/// The language of the nearest folder with a manifest, from `dir` up to `root`. Without a
/// repository there is no telling where the project ends: only `dir` is looked at.
pub(crate) fn language_of(dir: &Path, root: Option<&Path>) -> Option<Language> {
    let last = root.unwrap_or(dir);
    let folders = dir.ancestors().take_while(|f| f.starts_with(last));
    folders.into_iter().find_map(|folder| {
        let is_there = |name| matches!(plain(&folder.join(name)), Ok(Some(m)) if m.is_file());
        let found = MANIFESTS.iter().find(|(name, _)| is_there(*name));
        found.map(|(_, language)| *language)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_nearest_manifest_wins_and_then_the_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let deep = root.join("web/src");
        fs::create_dir_all(&deep).unwrap();
        let of = |d: &Path| language_of(d, Some(root));
        let write = |file: &str| fs::write(root.join(file), "").unwrap();
        assert_eq!(of(&deep), None);
        write("package.json");
        assert_eq!(of(&deep), Some(Language::JavaScript));
        write("tsconfig.json");
        assert_eq!(of(&deep), Some(Language::TypeScript));
        write("requirements.txt");
        assert_eq!(of(&deep), Some(Language::Python));
        write("go.mod");
        assert_eq!(of(&deep), Some(Language::Go));
        write("pyproject.toml");
        write("Cargo.toml");
        assert_eq!(of(&deep), Some(Language::Rust));
        write("web/package.json");
        assert_eq!(of(&deep), Some(Language::JavaScript));
        assert_eq!(of(root), Some(Language::Rust));
        // A folder with that name says nothing.
        fs::create_dir(deep.join("go.mod")).unwrap();
        assert_eq!(of(&deep), Some(Language::JavaScript));
    }

    #[test]
    fn nothing_above_the_repository_counts() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("repo/src");
        fs::create_dir_all(&inner).unwrap();
        fs::write(dir.path().join("go.mod"), "").unwrap();
        assert_eq!(language_of(&inner, Some(&dir.path().join("repo"))), None);
        assert_eq!(language_of(&inner, None), None);
        assert_eq!(language_of(dir.path(), None), Some(Language::Go));
    }
}
