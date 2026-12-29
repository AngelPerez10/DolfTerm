//! What a pane knows of the project of its folder, and how its header says it.

use std::path::{Component, Path};

use dolf_project::{Language, Project};
use dolf_render::LogoId;
use dolf_ui::{ChangesView, ProjectView};

#[derive(Debug)]
pub(crate) struct PaneProject {
    /// What the last reading said; empty until there is one.
    known: Project,
    /// Something happened since that reading that may have changed it.
    stale: bool,
    /// It is to be read, or was, again only because it was cut.
    again: bool,
}

impl Default for PaneProject {
    fn default() -> PaneProject {
        PaneProject {
            known: Project::default(),
            stale: true,
            again: false,
        }
    }
}

impl PaneProject {
    /// Something may have changed it.
    pub(crate) fn touch(&mut self) {
        self.stale = true;
        self.again = false;
    }

    /// The shell went to `folder`. What is known stays while that is inside of the repository, so
    /// that the header does not blink with every `cd`: if there is another one inside, its reading
    /// says so in a moment.
    pub(crate) fn enter(&mut self, folder: &Path) {
        self.touch();
        let root = self.known.root.as_ref();
        if !root.is_some_and(|root| folder.starts_with(root)) {
            self.known = Project::default();
        }
    }

    pub(super) fn is_stale(&self) -> bool {
        self.stale
    }

    /// A reading of its folder starts: whatever happens from now on may not be in it.
    pub(super) fn reading(&mut self) {
        self.stale = false;
    }

    /// The reading ended with `project`; `true` if it says another thing. One that was `cut` is
    /// repeated once: more would go on for ever where there is never enough time.
    pub(super) fn set(&mut self, project: &Project, cut: bool) -> bool {
        if cut && !self.again {
            self.stale = true;
            self.again = true;
        }
        let changed = self.known != *project;
        if changed {
            self.known = project.clone();
        }
        changed
    }

    #[cfg(debug_assertions)]
    pub(super) fn known(&self) -> &Project {
        &self.known
    }

    /// What the header of a pane in `folder` says.
    pub(super) fn view(&self, folder: String) -> ProjectView {
        let known = &self.known;
        ProjectView {
            folder,
            language: known.language.map(logo),
            branch: known.branch.clone(),
            changes: known.changes.map(|changes| ChangesView {
                files: changes.files,
                lines: changes.lines.map(|lines| (lines.added, lines.removed)),
            }),
        }
    }
}

fn logo(language: Language) -> LogoId {
    match language {
        Language::Rust => LogoId::Rust,
        Language::Go => LogoId::Go,
        Language::Python => LogoId::Python,
        Language::TypeScript => LogoId::TypeScript,
        Language::JavaScript => LogoId::JavaScript,
    }
}

/// `folder` as a header says it: with `~` in the place of `home`, the folder of the user.
pub(super) fn folder_label(folder: &Path, home: Option<&Path>) -> String {
    let same =
        |a: Component<'_>, b: Component<'_>| a.as_os_str().eq_ignore_ascii_case(b.as_os_str());
    let rest = home.and_then(|home| {
        let mut names = folder.components();
        let inside = home
            .components()
            .all(|h| names.next().is_some_and(|n| same(n, h)));
        inside.then_some(names.as_path())
    });
    match rest {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!(r"~\{}", rest.display()),
        None => folder.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use dolf_project::{Changes, Lines};

    use super::*;

    fn project(root: &str) -> Project {
        Project {
            root: Some(PathBuf::from(root)),
            branch: Some("main".to_owned()),
            changes: Some(Changes {
                files: 3,
                lines: Some(Lines {
                    added: 42,
                    removed: 7,
                }),
            }),
            language: Some(Language::Rust),
        }
    }

    #[test]
    fn what_is_known_stays_inside_the_repository() {
        let mut pane = PaneProject::default();
        assert!(pane.is_stale());
        pane.reading();
        assert!(pane.set(&project(r"C:\dev\app"), false));
        assert!(
            !pane.set(&project(r"C:\dev\app"), false),
            "it says the same"
        );
        assert!(!pane.is_stale());

        pane.enter(Path::new(r"C:\dev\app\src"));
        assert!(pane.is_stale());
        assert_eq!(pane.view(String::new()).branch.as_deref(), Some("main"));
        // Its name starts the same, and it is another.
        pane.enter(Path::new(r"C:\dev\app2"));
        assert_eq!(pane.view(String::new()), ProjectView::default());
    }

    #[test]
    fn the_bar_says_what_was_read() {
        let mut pane = PaneProject::default();
        pane.set(&project(r"C:\dev\app"), false);
        let view = pane.view("~".to_owned());
        assert_eq!(view.folder, "~");
        assert_eq!(view.language, Some(LogoId::Rust));
        let lines = Some((42, 7));
        assert_eq!(view.changes, Some(ChangesView { files: 3, lines }));
        // Not all of it could be compared.
        let mut part = project(r"C:\dev\app");
        part.changes = Some(Changes {
            files: 1000,
            lines: None,
        });
        pane.set(&part, false);
        let files = 1000;
        let part = ChangesView { files, lines: None };
        assert_eq!(pane.view(String::new()).changes, Some(part));
    }

    #[test]
    fn the_folder_of_the_user_is_a_tilde() {
        let home = Path::new(r"C:\Users\Someone");
        let label = |folder: &str| folder_label(Path::new(folder), Some(home));
        assert_eq!(label(r"C:\Users\Someone"), "~");
        assert_eq!(label(r"C:\Users\Someone\"), "~");
        assert_eq!(label(r"c:\users\someone\Dev\App"), r"~\Dev\App");
        assert_eq!(
            label(r"C:\Users\Someone else\Dev"),
            r"C:\Users\Someone else\Dev"
        );
        assert_eq!(label(r"C:\Users"), r"C:\Users");
        assert_eq!(label(r"D:\"), r"D:\");
        assert_eq!(folder_label(Path::new(r"C:\Users"), None), r"C:\Users");
    }
}
