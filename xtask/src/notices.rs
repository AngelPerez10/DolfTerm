//! The licences of what the program contains: whoever gets the executable gets them too.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, ensure};
use serde::Deserialize;

/// The programs that are distributed.
const PROGRAMS: [&str; 2] = ["dolf-app", "dolf-setup"];

/// What is inside besides libraries.
const ASSETS: [(&str, &str); 3] = [
    (
        "The Geist typeface",
        "crates/dolf-render/assets/fonts/Geist-LICENSE.txt",
    ),
    (
        "The JetBrains Mono typeface",
        "crates/dolf-render/assets/fonts/JetBrainsMono-LICENSE.txt",
    ),
    ("The logos", "crates/dolf-render/assets/logos/NOTICE.txt"),
];

const RULE: &str =
    "--------------------------------------------------------------------------------";

/// The part of `cargo metadata` that is read.
#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    license: Option<String>,
    repository: Option<String>,
    manifest_path: std::path::PathBuf,
    /// Nothing for the crates of this workspace.
    source: Option<String>,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dep>,
}

#[derive(Deserialize)]
struct Dep {
    pkg: String,
    dep_kinds: Vec<DepKind>,
}

#[derive(Deserialize)]
struct DepKind {
    /// Nothing for a normal dependency; else `build` or `dev`.
    kind: Option<String>,
}

/// The notices of the programs, from the sources that Cargo built them with.
pub(crate) fn collect() -> anyhow::Result<String> {
    let mut text = String::from(
        "DolfTerm contains the work of others, under these licences.\n\nLibraries\n\n",
    );
    let metadata = metadata()?;
    text.push_str(
        "  The Rust standard library: MIT OR Apache-2.0. https://github.com/rust-lang/rust\n",
    );
    let packages = linked(&metadata);
    ensure!(!packages.is_empty(), "no dependency was found");
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for package in &packages {
        let name = format!("{} {}", package.name, package.version);
        let license = package.license.as_deref().unwrap_or("see below");
        let from = package.repository.as_deref().unwrap_or("crates.io");
        writeln!(text, "  {name}: {license}. {from}")?;
        let folder = package.manifest_path.parent().context("no folder")?;
        for license in license_texts(folder)? {
            texts.entry(license).or_default().push(name.clone());
        }
    }
    for (what, path) in ASSETS {
        let license = std::fs::read_to_string(path).with_context(|| path.to_owned())?;
        write!(text, "\n{RULE}\n{what}\n{RULE}\n\n{}\n", license.trim())?;
    }
    // The ones that more libraries share first.
    let mut texts: Vec<(String, Vec<String>)> = texts.into_iter().collect();
    texts.sort_by(|(_, a), (_, b)| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    for (license, names) in texts {
        write!(
            text,
            "\n{RULE}\n{}\n{RULE}\n\n{license}\n",
            names.join(", ")
        )?;
    }
    Ok(text)
}

fn metadata() -> anyhow::Result<Metadata> {
    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(["--filter-platform", "x86_64-pc-windows-msvc"])
        .output()
        .context("failed to launch `cargo metadata`")?;
    ensure!(
        output.status.success(),
        "`cargo metadata` failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).context("unexpected `cargo metadata`")
}

/// The packages of others that the programs contain, by name: what only builds or tests them is
/// not inside.
fn linked(metadata: &Metadata) -> Vec<&Package> {
    let nodes: HashMap<&str, &Node> = metadata.resolve.nodes.iter().map(|n| (&*n.id, n)).collect();
    let is_program = |p: &&Package| p.source.is_none() && PROGRAMS.contains(&&*p.name);
    let programs = metadata.packages.iter().filter(is_program);
    let mut pending: Vec<&str> = programs.map(|p| &*p.id).collect();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let deps = nodes.get(id).into_iter().flat_map(|node| &node.deps);
        let normal = deps.filter(|dep| dep.dep_kinds.iter().any(|kind| kind.kind.is_none()));
        pending.extend(normal.map(|dep| &*dep.pkg));
    }
    let others = metadata.packages.iter();
    let mut others: Vec<&Package> = others
        .filter(|p| p.source.is_some() && seen.contains(&*p.id))
        .collect();
    others.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    others
}

/// The texts of the licence files in `folder`.
fn license_texts(folder: &Path) -> anyhow::Result<Vec<String>> {
    let mut texts = Vec::new();
    let entries = std::fs::read_dir(folder).with_context(|| folder.display().to_string())?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_uppercase();
        let is_license = ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"]
            .iter()
            .any(|start| name.starts_with(start));
        if is_license && entry.file_type()?.is_file() {
            let bytes = std::fs::read(entry.path())?;
            let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
            texts.push(text.trim().to_owned());
        }
    }
    Ok(texts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_inside_the_programs_is_named() {
        let package = |name: &str, own: bool| {
            let source = if own { "null" } else { r#""registry""# };
            format!(
                r#"{{"id":"{name}","name":"{name}","version":"1.0.0","license":"MIT",
                "repository":null,"manifest_path":"{name}/Cargo.toml","source":{source}}}"#
            )
        };
        let packages = [
            package("dolf-app", true),
            package("dolf-ui", true),
            package("inside", false),
            package("deeper", false),
            package("builds", false),
            package("tests", false),
            package("elsewhere", false),
        ];
        let json = format!(
            r#"{{"packages":[{}],"resolve":{{"nodes":[
            {{"id":"dolf-app","deps":[
                {{"pkg":"dolf-ui","dep_kinds":[{{"kind":null}}]}},
                {{"pkg":"builds","dep_kinds":[{{"kind":"build"}}]}},
                {{"pkg":"tests","dep_kinds":[{{"kind":"dev"}}]}}]}},
            {{"id":"dolf-ui","deps":[{{"pkg":"inside","dep_kinds":[{{"kind":"dev"}},{{"kind":null}}]}}]}},
            {{"id":"inside","deps":[
                {{"pkg":"deeper","dep_kinds":[{{"kind":null}}]}},
                {{"pkg":"dolf-app","dep_kinds":[{{"kind":null}}]}}]}}]}}}}"#,
            packages.join(",")
        );
        let metadata: Metadata = serde_json::from_str(&json).unwrap();
        let names: Vec<&str> = linked(&metadata).iter().map(|p| &*p.name).collect();
        assert_eq!(names, ["deeper", "inside"]);
    }

    #[test]
    fn licence_files_are_found_by_name() {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [
            ("LICENSE-MIT", " mit\r\nyes "),
            ("License.txt", "other"),
            ("README.md", "no"),
            ("src.rs", "no"),
        ] {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let mut texts = license_texts(dir.path()).unwrap();
        texts.sort();
        assert_eq!(texts, ["mit\nyes", "other"]);
    }
}
