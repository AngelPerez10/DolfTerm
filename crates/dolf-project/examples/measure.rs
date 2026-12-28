//! Reads the project of a folder many times: what it finds, how long it takes and the memory
//! that is not given back. Only numbers.
//!
//! `cargo run --release -p dolf-project --example measure -- <folder> [times]`

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use dolf_project::{Limits, UserFiles, read};

fn private_kib() -> u64 {
    dolf_platform::current_process_metrics().map_or(0, |m| m.private_bytes / 1024)
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let folder = args.next().map_or_else(PathBuf::new, PathBuf::from);
    let times = args.next().and_then(|t| t.to_str()?.parse().ok());
    let home = dolf_platform::paths::home_dir();
    let user = UserFiles::find(&dolf_platform::RealSystem, home.as_deref());
    let before = private_kib();
    let mut took = Vec::new();
    let mut kept = Vec::new();
    for _ in 0..times.unwrap_or(20) {
        // In a thread of its own, as the application does.
        let start = Instant::now();
        let project = std::thread::scope(|scope| {
            let reading =
                scope.spawn(|| read(&folder, &user, &Limits::default(), &AtomicBool::new(false)));
            reading.join().ok().flatten()
        });
        took.push(start.elapsed());
        kept.push(private_kib().saturating_sub(before));
        if took.len() == 1 {
            println!("{project:?}");
        }
    }
    let (first, last) = (took.first().copied(), kept.last().copied());
    println!("kept KiB: first {:?}, last {last:?}", kept.first());
    took.sort_unstable();
    let middle = took.get(took.len() / 2);
    println!(
        "time: first {first:?}, middle {middle:?}, longest {:?}",
        took.last()
    );
}
