use std::process::{Child, Command, Stdio};

use super::*;

/// A copy in `path` of a program of Windows that runs until it is killed.
pub(crate) fn run_copy(path: &Path) -> Child {
    let system = std::env::var_os("SystemRoot").unwrap();
    let ping = PathBuf::from(system).join(r"System32\ping.exe");
    fs::copy(ping, path).unwrap();
    let mut command = Command::new(path);
    command
        .args(["-n", "60", "127.0.0.1"])
        .stdout(Stdio::null());
    command.spawn().unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap();
    let name = |entry: io::Result<fs::DirEntry>| entry.unwrap().file_name();
    let mut names: Vec<String> = entries
        .map(|entry| name(entry).to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_program_that_runs_is_replaced_and_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("dolfterm.exe");
    let mut running = run_copy(&program);
    assert!(is_running(&program));
    replace(&program, b"new").unwrap();
    assert_eq!(fs::read(&program).unwrap(), b"new");
    assert!(running.try_wait().unwrap().is_none(), "it was stopped");
    assert!(!is_running(&program));
    // What runs stays until a later install finds it closed.
    sweep(&program);
    assert_eq!(names(dir.path()).len(), 2);
    running.kill().unwrap();
    running.wait().unwrap();
    sweep(&program);
    // See `remove_empty`.
    let gone = (0..50).any(|_| {
        thread::sleep(Duration::from_millis(5));
        names(dir.path()) == ["dolfterm.exe"]
    });
    assert!(gone, "{:?}", names(dir.path()));
}

#[test]
fn a_folder_is_removed_once_it_is_empty_and_not_before() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("app");
    fs::create_dir(&folder).unwrap();
    let last = folder.join("last");
    fs::write(&last, []).unwrap();
    remove_empty(&folder);
    assert!(last.exists());
    let later = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        fs::remove_file(last).unwrap();
    });
    remove_empty(&folder);
    later.join().unwrap();
    assert!(!folder.exists());
    remove_empty(&folder);
}

#[test]
fn only_what_a_replacement_leaves_is_swept() {
    let dir = tempfile::tempdir().unwrap();
    let others = [
        "dolfterm.exe",
        "dolfterm.exe.txt",
        "dolfterm.old",
        "notes.old",
    ];
    let left = ["dolfterm.exe.12.old", "dolfterm.exe.new"];
    for name in others.iter().chain(&left) {
        fs::write(dir.path().join(name), []).unwrap();
    }
    sweep(&dir.path().join("dolfterm.exe"));
    assert_eq!(names(dir.path()), others);
}

#[test]
fn a_replacement_that_fails_leaves_what_was_there() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dolfterm.exe");
    replace(&path, b"first").unwrap();
    replace(&path, b"second").unwrap();
    assert_eq!(names(dir.path()), ["dolfterm.exe"]);
    // The new one cannot even be written.
    fs::create_dir(dir.path().join("dolfterm.exe.new")).unwrap();
    assert!(replace(&path, b"third").is_err());
    assert_eq!(fs::read(&path).unwrap(), b"second");
}

#[test]
fn removing_what_is_not_there_is_fine() {
    let dir = tempfile::tempdir().unwrap();
    remove(&dir.path().join("nothing")).unwrap();
    assert!(!is_running(&dir.path().join("nothing")));
    assert!(remove(dir.path()).is_err(), "a folder is not removed");
}
