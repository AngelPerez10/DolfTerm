//! A stand-in for an agent started from New session, for the end-to-end tests only: they copy it
//! as `claude.exe` to the one folder of agents on the `PATH` of the app, so the real one never
//! runs.
//!
//! It writes where it runs and each of its arguments to `asked.txt`, next to itself, says that it
//! is ready (after two seconds, if there is a `slow.txt` beside it) and ends with the next line of
//! its input.
#![forbid(unsafe_code)]

use std::fmt::Write;
use std::io;

fn main() -> io::Result<()> {
    let mut said = format!("{}\n", std::env::current_dir()?.display());
    for arg in std::env::args().skip(1) {
        let _ = writeln!(said, "{arg:?}");
    }
    let own = std::env::current_exe()?;
    let part = own.with_file_name("asked.part");
    std::fs::write(&part, said)?;
    std::fs::rename(&part, own.with_file_name("asked.txt"))?;
    if own.with_file_name("slow.txt").exists() {
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    println!("fake agent ready");
    io::stdin().read_line(&mut String::new())?;
    Ok(())
}
