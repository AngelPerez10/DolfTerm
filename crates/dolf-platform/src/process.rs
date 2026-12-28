//! Process snapshot and descendant lookup, used to see which agent runs under a tab's shell.
//!
//! Privacy: of other processes only the image name, PID, parent PID and creation time are read
//! (never command line, environment or memory), and `OpenProcess` asks only for
//! `PROCESS_QUERY_LIMITED_INFORMATION`.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fmt;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_NO_MORE_FILES, FILETIME, GetLastError, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::PlatformError;

/// Most nodes [`find_in_tree`] visits before giving up.
const MAX_VISITED: usize = 4096;

/// One process of a Toolhelp snapshot.
#[derive(Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    /// Process id.
    pub pid: u32,
    /// Id of the parent process (may be stale if the parent exited and the id was reused).
    pub parent_pid: u32,
    /// File name of the executable (no directory).
    pub exe: String,
}

impl fmt::Debug for ProcessEntry {
    // The image name is deliberately omitted so that logs never carry process names.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProcessEntry")
            .field("pid", &self.pid)
            .field("parent_pid", &self.parent_pid)
            .finish_non_exhaustive()
    }
}

/// Every process in the system (a Toolhelp snapshot).
///
/// # Errors
/// [`PlatformError::Win32`] if the snapshot cannot be taken or walking it fails for any reason
/// other than its end (a partial list would make every tab lose its agent).
pub fn snapshot_processes() -> Result<Vec<ProcessEntry>, PlatformError> {
    // SAFETY: plain call; the returned handle is closed below on every path.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(last_error("CreateToolhelp32Snapshot"));
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(u32::MAX),
        ..PROCESSENTRY32W::default()
    };
    let mut out = Vec::new();
    // SAFETY: `snapshot` is a valid process snapshot and `entry` a live PROCESSENTRY32W whose
    // dwSize is set, as both calls require.
    let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) } != 0;
    let mut call = "Process32FirstW";
    while more {
        let len = entry
            .szExeFile
            .iter()
            .position(|&u| u == 0)
            .unwrap_or(entry.szExeFile.len());
        out.push(ProcessEntry {
            pid: entry.th32ProcessID,
            parent_pid: entry.th32ParentProcessID,
            exe: OsString::from_wide(&entry.szExeFile[..len])
                .to_string_lossy()
                .into_owned(),
        });
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot, &raw mut entry) } != 0;
        call = "Process32NextW";
    }
    // Read before `CloseHandle` can overwrite it.
    // SAFETY: GetLastError has no preconditions; it reads the calling thread's error slot.
    let code = unsafe { GetLastError() };
    // SAFETY: the snapshot handle is owned here and closed once.
    unsafe { CloseHandle(snapshot) };
    end_of_walk(call, code)?;
    Ok(out)
}

/// How a walk of a snapshot ended, from the Win32 `code` of the failed `call`: only
/// `ERROR_NO_MORE_FILES` is the end of the list.
fn end_of_walk(call: &'static str, code: u32) -> Result<(), PlatformError> {
    if code == ERROR_NO_MORE_FILES {
        Ok(())
    } else {
        Err(PlatformError::Win32 { call, code })
    }
}

/// Creation time of process `pid` as a FILETIME in 100 ns ticks, or `None` if it cannot be
/// opened (exited, or access denied). Opens with `PROCESS_QUERY_LIMITED_INFORMATION` only.
#[must_use]
pub fn process_creation_time(pid: u32) -> Option<u64> {
    // SAFETY: plain call; the handle is closed below on every path.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: `process` is a valid handle with limited query access and all four pointers
    // refer to live, writable FILETIME values.
    let ok = unsafe {
        GetProcessTimes(
            process,
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    };
    // SAFETY: the handle was opened above and is closed exactly once.
    unsafe { CloseHandle(process) };
    (ok != 0)
        .then(|| (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

/// The `matches` result of `root_pid` or else of its nearest descendant, if any.
///
/// Breadth-first by `parent_pid`; within a level, in the order of `entries`. A child counts only
/// if `created(child) >= created(parent)` with both known: otherwise its `parent_pid` is a
/// reused id and the branch is cut. At most 4096 nodes are visited and cycles are harmless.
pub fn find_in_tree<F: Fn(u32) -> Option<u64>>(
    entries: &[ProcessEntry],
    root_pid: u32,
    created: F,
    matches: impl Fn(&str) -> Option<usize>,
) -> Option<usize> {
    let mut children: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, p) in entries.iter().enumerate() {
        children.entry(p.parent_pid).or_default().push(i);
    }
    let root = entries.iter().find(|p| p.pid == root_pid);
    if let Some(found) = root.and_then(|p| matches(&p.exe)) {
        return Some(found);
    }
    let mut seen: HashSet<u32> = HashSet::from([root_pid]);
    let mut level: Vec<(usize, u64)> = Vec::new();
    // (pid, creation time) of the nodes whose children form the next level.
    let mut frontier: Vec<(u32, u64)> = vec![(root_pid, created(root_pid)?)];
    let mut visited = 0usize;
    while !frontier.is_empty() {
        level.clear();
        for &(parent, parent_time) in &frontier {
            for &i in children.get(&parent).map_or(&[][..], Vec::as_slice) {
                let pid = entries[i].pid;
                if seen.contains(&pid) {
                    continue;
                }
                if let Some(t) = created(pid)
                    && t >= parent_time
                {
                    seen.insert(pid);
                    level.push((i, t));
                }
            }
        }
        level.sort_unstable_by_key(|&(i, _)| i);
        frontier.clear();
        for &(i, t) in &level {
            visited += 1;
            if visited > MAX_VISITED {
                return None;
            }
            if let Some(found) = matches(&entries[i].exe) {
                return Some(found);
            }
            frontier.push((entries[i].pid, t));
        }
    }
    None
}

fn last_error(call: &'static str) -> PlatformError {
    // SAFETY: GetLastError has no preconditions; it reads the calling thread's error slot.
    let code = unsafe { GetLastError() };
    PlatformError::Win32 { call, code }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_BAD_LENGTH};

    fn e(pid: u32, parent_pid: u32, exe: &str) -> ProcessEntry {
        ProcessEntry {
            pid,
            parent_pid,
            exe: exe.to_owned(),
        }
    }

    fn agent(name: &str) -> Option<usize> {
        match name {
            "claude.exe" => Some(0),
            "codex.exe" => Some(1),
            _ => None,
        }
    }

    #[test]
    fn finds_the_nearest_matching_descendant() {
        let entries = [
            e(10, 1, "pwsh.exe"),
            e(11, 10, "node.exe"),
            e(13, 12, "codex.exe"),
            e(12, 11, "claude.exe"),
        ];
        let found = find_in_tree(&entries, 10, |pid| Some(u64::from(pid)), agent);
        assert_eq!(found, Some(0));
    }

    /// An agent that is the program of its session, over one that it runs itself.
    #[test]
    fn the_root_counts_too() {
        let entries = [e(10, 1, "claude.exe"), e(11, 10, "codex.exe")];
        let found = find_in_tree(&entries, 10, |pid| Some(u64::from(pid)), agent);
        assert_eq!(found, Some(0));
        assert_eq!(find_in_tree(&entries, 9, |_| Some(1), agent), None);
    }

    #[test]
    fn reused_pid_is_not_a_descendant() {
        let entries = [e(10, 1, "pwsh.exe"), e(12, 10, "claude.exe")];
        let created = |pid: u32| Some(if pid == 12 { 5 } else { 100 });
        assert_eq!(find_in_tree(&entries, 10, created, agent), None);
    }

    #[test]
    fn cycles_and_huge_trees_terminate() {
        let cycle = [e(1, 2, "a.exe"), e(2, 1, "b.exe")];
        assert_eq!(find_in_tree(&cycle, 1, |_| Some(7), agent), None);

        let chain: Vec<ProcessEntry> = (1..=10_000).map(|p| e(p + 1, p, "x.exe")).collect();
        let visited = Cell::new(0usize);
        let counting = |_: &str| {
            visited.set(visited.get() + 1);
            None
        };
        assert_eq!(
            find_in_tree(&chain, 1, |pid| Some(u64::from(pid)), counting),
            None
        );
        assert!(visited.get() <= 4096, "visited {}", visited.get());
    }

    #[test]
    fn missing_creation_time_cuts_the_branch() {
        let entries = [
            e(10, 1, "pwsh.exe"),
            e(11, 10, "node.exe"),
            e(12, 11, "claude.exe"),
        ];
        let created = |pid: u32| {
            if pid == 11 {
                None
            } else {
                Some(u64::from(pid))
            }
        };
        assert_eq!(find_in_tree(&entries, 10, created, agent), None);
    }

    #[test]
    fn debug_hides_exe_names() {
        let text = format!("{:?}", e(1, 2, "claude.exe"));
        assert!(!text.contains("claude.exe"), "{text}");
        assert!(text.contains('1'));
    }

    #[test]
    fn only_no_more_files_ends_the_walk() {
        assert!(end_of_walk("Process32NextW", ERROR_NO_MORE_FILES).is_ok());
        for code in [ERROR_ACCESS_DENIED, ERROR_BAD_LENGTH, 0] {
            assert!(
                matches!(
                    end_of_walk("Process32NextW", code),
                    Err(PlatformError::Win32 { call: "Process32NextW", code: c }) if c == code
                ),
                "{code}"
            );
        }
    }

    #[test]
    fn real_snapshot_contains_this_process() {
        let me = std::process::id();
        let entries = snapshot_processes().expect("snapshot");
        assert!(entries.iter().any(|p| p.pid == me));
        assert!(process_creation_time(me).is_some());
    }
}
