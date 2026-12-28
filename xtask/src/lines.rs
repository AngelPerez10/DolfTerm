//! No source file grows without end: `cargo xtask ci` refuses one over [`MAX_LINES`] lines. A
//! file that long holds more than one responsibility; its parts, or its tests, go in modules.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

const MAX_LINES: usize = 500;

/// Where the sources of the workspace live.
const ROOTS: &[&str] = &["crates", "tools", "xtask"];

/// Fails if a Rust file under `root` is too long, naming every one that is.
pub(crate) fn check(root: &Path) -> anyhow::Result<()> {
    let mut long = Vec::new();
    for dir in ROOTS {
        collect(&root.join(dir), &mut long)?;
    }
    if long.is_empty() {
        println!("no source file is over {MAX_LINES} lines");
        return Ok(());
    }
    long.sort();
    let list: Vec<String> = long
        .iter()
        .map(|(path, lines)| format!("  {}: {lines}", path.display()))
        .collect();
    bail!(
        "source files over {MAX_LINES} lines; split them into modules:\n{}",
        list.join("\n")
    )
}

/// Adds to `long` the Rust files under `dir` over the limit, with their length.
fn collect(dir: &Path, long: &mut Vec<(PathBuf, usize)>) -> anyhow::Result<()> {
    let entries =
        std::fs::read_dir(dir).with_context(|| format!("cannot list {}", dir.display()))?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            if entry.file_name() != "target" {
                collect(&path, long)?;
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("cannot read {}", path.display()))?;
            let lines = text.lines().count();
            if lines > MAX_LINES {
                long.push((path, lines));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_over_the_limit_is_named_and_one_at_the_limit_is_not() {
        let dir = std::env::temp_dir().join(format!("dolf-xtask-lines-{}", std::process::id()));
        for root in ROOTS {
            std::fs::create_dir_all(dir.join(root).join("src")).unwrap();
        }
        let file = dir.join("crates/src/long.rs");
        std::fs::write(&file, "//\n".repeat(MAX_LINES)).unwrap();
        let at_limit = check(&dir);
        std::fs::write(&file, "//\n".repeat(MAX_LINES + 1)).unwrap();
        // Only Rust sources count.
        std::fs::write(dir.join("crates/src/data.txt"), "x\n".repeat(900)).unwrap();
        let over = check(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(at_limit.is_ok(), "{at_limit:?}");
        let text = over.unwrap_err().to_string();
        assert!(text.contains("long.rs: 501"), "{text}");
        assert!(!text.contains("data.txt"), "{text}");
    }
}
