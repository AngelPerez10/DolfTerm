//! Links on the way to a path: symbolic links, junctions and mount points. They are read, never
//! opened, because one may lead to `\\server\share`.

use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf, Prefix};

use crate::git::is_on_drive;

/// Folders and links looked at for one path.
const MAX_STEPS: usize = 512;

/// Where `path` really is, without any link, or `None` if one leads out of the drives of this
/// computer, something cannot be read or there are too many folders.
///
/// A drive letter may still be one of the network, if the user mapped it.
#[must_use]
pub fn resolve(path: &Path) -> Option<PathBuf> {
    let mut left = MAX_STEPS;
    let mut whole = std::path::absolute(path).ok()?;
    'link: loop {
        if !is_on_drive(&whole) && volume(&whole).is_none() {
            return None;
        }
        let mut components = whole.components();
        let mut real: PathBuf = components.by_ref().take(2).collect();
        while let Some(component) = components.next() {
            left = left.checked_sub(1)?;
            let Component::Normal(name) = component else {
                return None;
            };
            let next = real.join(name);
            if std::fs::symlink_metadata(&next).ok()?.is_symlink() {
                let target = real.join(std::fs::read_link(&next).ok()?);
                whole = std::path::absolute(target.join(components.as_path())).ok()?;
                continue 'link;
            }
            real = next;
        }
        return Some(real);
    }
}

/// Whether neither `path`, which is absolute, nor any folder on the way to it is a link. What is
/// also on the way to `known` is not looked at: whoever asks is already there. Past the first
/// thing that does not exist there is nothing to look at.
#[must_use]
pub fn is_free_of_links(path: &Path, known: &Path) -> bool {
    let mut way: Vec<_> = path
        .ancestors()
        .take_while(|a| !known.starts_with(a))
        .take(MAX_STEPS + 1)
        .collect();
    if way.len() > MAX_STEPS {
        return false;
    }
    // From the root: looking at what is below a link follows it.
    while let Some(next) = way.pop() {
        match std::fs::symlink_metadata(next) {
            Ok(meta) if meta.is_symlink() => return false,
            Ok(_) => {}
            Err(e) => return matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory),
        }
    }
    true
}

/// The root of the volume of `path`, if it is named by its id as in a mount point:
/// `\\?\Volume{..}\`.
pub(crate) fn volume(path: &Path) -> Option<PathBuf> {
    let mut components = path.components();
    let (Some(Component::Prefix(prefix)), Some(Component::RootDir)) =
        (components.next(), components.next())
    else {
        return None;
    };
    let Prefix::Verbatim(name) = prefix.kind() else {
        return None;
    };
    let is_volume = name.to_str()?.starts_with("Volume{");
    is_volume.then(|| path.components().take(2).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn junction(at: &Path, to: &Path) {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([at, to])
            .output()
            .unwrap();
        assert!(made.status.success(), "mklink /J failed");
    }

    /// The same folder, whatever the names on the way to it.
    fn is_same(a: &Path, b: &Path) -> bool {
        fs::canonicalize(a).unwrap() == fs::canonicalize(b).unwrap()
    }

    #[test]
    fn a_link_to_another_folder_of_a_drive_is_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        fs::create_dir_all(real.join("a/b")).unwrap();
        let link = dir.path().join("link");
        junction(&link, &real);
        junction(&dir.path().join("again"), &link);
        for from in ["real", "link", "again", "link/a/.."] {
            let found = resolve(&dir.path().join(from).join("a/b")).unwrap();
            assert!(is_same(&found, &real.join("a/b")), "{from}");
            assert!(is_free_of_links(&found, Path::new("")), "{from}");
        }
        assert_eq!(resolve(&link.join("missing")), None);
        // One that leads to itself.
        let round = dir.path().join("round");
        fs::create_dir(&round).unwrap();
        fs::remove_dir(&round).unwrap();
        junction(&round, &round);
        assert_eq!(resolve(&round.join("x")), None);
    }

    #[test]
    fn what_is_not_of_a_drive_is_nowhere() {
        // The last ones do exist and can be opened.
        let here = std::env::temp_dir();
        let here = here.to_str().unwrap();
        for path in [
            r"\\server.invalid\share".to_owned(),
            r"\\?\UNC\server.invalid\share".to_owned(),
            r"\\.\pipe\x".to_owned(),
            format!(r"\\.\{here}"),
            format!(r"\\?\GLOBALROOT\GLOBAL??\{here}"),
        ] {
            assert_eq!(resolve(Path::new(&path)), None, "{path}");
        }
    }

    #[test]
    fn a_link_is_seen_wherever_it_is_unless_one_is_already_past_it() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        fs::create_dir_all(real.join("a/b")).unwrap();
        let link = dir.path().join("link");
        junction(&link, &real);
        let nowhere = Path::new("");
        assert!(is_free_of_links(&real.join("a/b"), &real));
        assert!(!is_free_of_links(&link.join("a/b"), &real));
        assert!(!is_free_of_links(&link, &real));
        assert!(!is_free_of_links(&link, nowhere));
        assert!(!is_free_of_links(&link.join("missing/x"), nowhere));
        assert!(is_free_of_links(&link.join("a/b"), &link.join("a")));
        assert!(is_free_of_links(&link.join("missing/x"), &link));
        let deep = real.join("x/".repeat(MAX_STEPS + 1));
        assert!(!is_free_of_links(&deep, &real), "too many folders");
    }

    #[test]
    fn a_volume_is_named_by_its_id() {
        let root = r"\\?\Volume{0b1c}\";
        let of = |path: &str| volume(Path::new(path));
        assert_eq!(of(&format!("{root}a\\b")), Some(PathBuf::from(root)));
        for other in [r"C:\a", r"\\?\C:\a", r"\\?\pipe\x", r"\\server\share\x"] {
            assert_eq!(of(other), None, "{other}");
        }
    }
}
