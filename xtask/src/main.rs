//! Workspace automation: `cargo xtask ci`.

use std::process::{Command, ExitCode};

use anyhow::{Context, bail};

const CI_STEPS: &[&[&str]] = &[
    &["cargo", "fmt", "--all", "--", "--check"],
    &[
        "cargo",
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ],
    &["cargo", "test", "--workspace"],
    &["cargo", "deny", "check"],
];

fn main() -> anyhow::Result<ExitCode> {
    if std::env::args().nth(1).as_deref() == Some("ci") {
        ci()?;
        Ok(ExitCode::SUCCESS)
    } else {
        eprintln!(
            "usage: cargo xtask <command>

commands:
  ci    run fmt, clippy, test and deny"
        );
        Ok(ExitCode::from(2))
    }
}

fn ci() -> anyhow::Result<()> {
    for step in CI_STEPS {
        let line = step.join(" ");
        println!("==> {line}");
        let status = Command::new(step[0])
            .args(&step[1..])
            .status()
            .with_context(|| format!("failed to launch `{line}`"))?;
        if !status.success() {
            bail!("`{line}` failed with {status}");
        }
    }
    Ok(())
}
