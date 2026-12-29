//! Security rule S4: the test-only `dolf-uiprobe` crate is never linked into `dolfterm.exe`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

/// `cargo tree -p dolf-app` over the given edge kinds, one package per line.
fn tree(edges: &str) -> String {
    let out = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--locked",
            "--offline",
            "-p",
            "dolf-app",
            "-e",
            edges,
            "--prefix",
            "none",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cargo tree failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn uiprobe_is_not_a_normal_dependency() {
    let normal = tree("normal");
    assert!(normal.contains("dolf-platform"), "{normal}");
    assert!(
        !normal.contains("dolf-uiprobe"),
        "dolf-uiprobe is a normal dependency of dolf-app:\n{normal}"
    );
    // The check can see the crate where it belongs: among the dev-dependencies.
    assert!(tree("dev").contains("dolf-uiprobe"));
}

/// The engine and the platform do not depend on each other, and both keep the list of what is
/// never shown in a title, a folder or a branch.
#[test]
fn both_lists_of_hidden_characters_are_the_same() {
    for c in '\0'..=char::MAX {
        assert_eq!(dolf_term::is_hidden(c), dolf_platform::git::is_hidden(c));
    }
}
