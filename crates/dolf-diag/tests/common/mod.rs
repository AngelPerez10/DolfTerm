#![allow(clippy::unwrap_used)]

use std::path::Path;

/// Concatenates every `dolfterm*.log` file in `dir`.
pub(crate) fn read_logs(dir: &Path) -> String {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension().is_some_and(|e| e.eq_ignore_ascii_case("log"))
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("dolfterm"))
        })
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}
