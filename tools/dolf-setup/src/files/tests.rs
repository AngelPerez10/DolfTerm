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

/// The file `dolfterm.exe` with `content`, alone.
fn replace(folder: &Path, content: &[u8]) -> Result<(), (&'static str, io::Error)> {
    replace_all(folder, &[("dolfterm.exe", content)])
}

#[test]
fn a_program_that_runs_is_replaced_and_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("dolfterm.exe");
    let mut running = run_copy(&program);
    assert!(is_running(&program));
    replace(dir.path(), b"new").unwrap();
    assert_eq!(fs::read(&program).unwrap(), b"new");
    assert!(running.try_wait().unwrap().is_none(), "it was stopped");
    assert!(!is_running(&program));
    // What runs stays until a later install finds it closed.
    sweep(dir.path(), "dolfterm.exe");
    let copies = replaced_copies(dir.path(), "dolfterm.exe");
    assert!(copies.len() == 1 && is_running(&copies[0]), "{copies:?}");
    running.kill().unwrap();
    running.wait().unwrap();
    sweep(dir.path(), "dolfterm.exe");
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
    // The user may keep a copy.
    let others = [
        "dolfterm.exe",
        "dolfterm.exe.2026-12-28.old",
        "dolfterm.exe.mine.old",
        "dolfterm.exe.old",
        "dolfterm.exe.tmp-1",
        "dolfterm.exe.txt",
        "dolfterm.old",
        "notes.old",
    ];
    let left = ["dolfterm.exe.12.old", "dolfterm.exe.tmp-34-5"];
    for name in others.iter().chain(&left) {
        fs::write(dir.path().join(name), []).unwrap();
    }
    sweep(dir.path(), "dolfterm.exe");
    assert_eq!(names(dir.path()), others);
}

#[test]
fn all_the_files_change_or_none_does() {
    let dir = tempfile::tempdir().unwrap();
    let read = |name: &str| fs::read(dir.path().join(name)).unwrap();
    let files = |content: &'static [u8]| [("a", content), ("b", content), ("c", content)];
    replace_all(dir.path(), &files(b"1")[1..]).unwrap();
    // The last one cannot change: someone has it.
    let held = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(dir.path().join("c"));
    let (which, err) = replace_all(dir.path(), &files(b"2")).unwrap_err();
    assert_eq!(which, "c");
    assert!(is_in_use(&err), "{err}");
    drop(held);
    assert_eq!(names(dir.path()), ["b", "c"]);
    assert_eq!([read("b"), read("c")], [b"1", b"1"]);
    replace_all(dir.path(), &files(b"2")).unwrap();
    assert_eq!(names(dir.path()), ["a", "b", "c"]);
    assert_eq!([read("a"), read("b"), read("c")], [b"2", b"2", b"2"]);
}

#[test]
fn a_program_is_moved_away_where_it_can_be() {
    let dir = tempfile::tempdir().unwrap();
    let (nowhere, folder) = (dir.path().join("nowhere"), dir.path().join("folder"));
    fs::create_dir(&folder).unwrap();
    let program = dir.path().join("uninstall.exe");
    let mut running = run_copy(&program);
    assert!(move_away(&program, &[&nowhere]).is_err());
    assert!(program.exists());
    let moved = move_away(&program, &[&nowhere, &folder]);
    // It still runs.
    sweep_away(&[&folder]);
    let left = names(&folder);
    running.kill().unwrap();
    running.wait().unwrap();
    moved.unwrap();
    assert!(!program.exists());
    assert_eq!(left.len(), 1);
    fs::write(folder.join("dolfterm-uninstall-notes.exe"), []).unwrap();
    let gone = (0..50).any(|_| {
        thread::sleep(Duration::from_millis(5));
        sweep_away(&[&nowhere, &folder]);
        names(&folder) == ["dolfterm-uninstall-notes.exe"]
    });
    assert!(gone, "{:?}", names(&folder));
}

#[test]
fn a_file_that_cannot_be_written_does_not_run() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dolfterm.exe");
    fs::write(&path, []).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    assert!(!is_running(&path));
    remove(&path).unwrap();
    assert!(!path.exists());
}

#[test]
fn a_lock_is_for_one_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let first = lock(&path).unwrap();
    assert!(is_in_use(&lock(&path).unwrap_err()));
    drop(first);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    drop(lock(&path).unwrap());
}

#[test]
fn removing_what_is_not_there_is_fine() {
    let dir = tempfile::tempdir().unwrap();
    remove(&dir.path().join("nothing")).unwrap();
    assert!(!is_running(&dir.path().join("nothing")));
    assert!(remove(dir.path()).is_err(), "a folder is not removed");
}
