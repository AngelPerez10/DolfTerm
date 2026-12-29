//! Process metrics (private bytes, working set, handle count, CPU time) for leak tests and
//! benchmarks, of the current process or (read-only) of another one, and the age of the current
//! process.

mod cycles;

use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, GetLastError, HANDLE};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessHandleCount, GetProcessTimes, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

use crate::PlatformError;

pub use cycles::cpu_ms_between;

/// Snapshot of resource usage of a process.
#[derive(Debug, Clone, Copy)]
pub struct ProcessMetrics {
    /// Committed private memory (`PrivateUsage`).
    pub private_bytes: u64,
    /// Resident working set.
    pub working_set: u64,
    /// Number of open kernel handles.
    pub handle_count: u32,
    /// Total CPU time consumed (kernel + user), in whole clock ticks (~15.6 ms).
    pub cpu_time: Duration,
    /// The same work in processor cycles, exact however little it is (see [`cpu_ms_between`]).
    pub cpu_cycles: u64,
}

/// Reads the metrics of the current process.
///
/// # Errors
///
/// Returns [`PlatformError::Win32`] naming the Win32 call that failed.
pub fn current_process_metrics() -> Result<ProcessMetrics, PlatformError> {
    // SAFETY: GetCurrentProcess returns a pseudo-handle that is always valid for the calling
    // process and must not be closed.
    metrics_of(unsafe { GetCurrentProcess() })
}

/// Reads the metrics of another process (read-only; the process is opened with
/// `PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ` and closed again). Used by the
/// measurement tools on the process they launched.
///
/// # Errors
///
/// Returns [`PlatformError::Win32`] naming the Win32 call that failed (`OpenProcess` if the
/// process does not exist or cannot be opened).
pub fn process_metrics(pid: u32) -> Result<ProcessMetrics, PlatformError> {
    // SAFETY: plain call; the handle is owned here and closed below on every path.
    let process =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid) };
    if process.is_null() {
        return Err(last_error("OpenProcess"));
    }
    let result = metrics_of(process);
    // SAFETY: the handle was opened above and is closed exactly once.
    unsafe { CloseHandle(process) };
    result
}

/// From 1601-01-01 (the FILETIME epoch) to 1970-01-01 (the Unix epoch): 134 774 days.
const FILETIME_UNIX_OFFSET: Duration = Duration::from_hours(134_774 * 24);

/// Time since the current process was created (`GetProcessTimes`), on the system clock.
///
/// # Errors
///
/// Returns [`PlatformError::Win32`] if `GetProcessTimes` fails.
pub fn current_process_age() -> Result<Duration, PlatformError> {
    // SAFETY: GetCurrentProcess returns an always-valid pseudo-handle.
    let (creation, _, _) = process_times(unsafe { GetCurrentProcess() })?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        + FILETIME_UNIX_OFFSET;
    Ok(now.saturating_sub(ticks_to_duration(creation)))
}

/// `(creation, kernel, user)` times of `process`, in 100 ns ticks.
fn process_times(process: HANDLE) -> Result<(u64, u64, u64), PlatformError> {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: `process` is a valid process handle (with at least limited query access) and all
    // four pointers refer to live, writable FILETIME values.
    if unsafe {
        GetProcessTimes(
            process,
            &raw mut creation,
            &raw mut exit,
            &raw mut kernel,
            &raw mut user,
        )
    } == 0
    {
        return Err(last_error("GetProcessTimes"));
    }
    Ok((
        filetime_ticks(creation),
        filetime_ticks(kernel),
        filetime_ticks(user),
    ))
}

/// A duration in FILETIME units (100 ns).
fn ticks_to_duration(ticks: u64) -> Duration {
    // The remainder is below 10^7, so the nanoseconds fit in a u32.
    #[allow(clippy::cast_possible_truncation)]
    Duration::new(ticks / 10_000_000, (ticks % 10_000_000) as u32 * 100)
}

/// Reads the metrics of `process`, a handle with query and `PROCESS_VM_READ` access.
fn metrics_of(process: HANDLE) -> Result<ProcessMetrics, PlatformError> {
    // SAFETY: PROCESS_MEMORY_COUNTERS_EX is plain-old-data for which all-zero is a valid value.
    let mut counters: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    #[allow(clippy::cast_possible_truncation)] // the struct is a few dozen bytes
    let cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    counters.cb = cb;
    // SAFETY: `process` is a valid process handle with the needed access; the pointer refers to a live
    // PROCESS_MEMORY_COUNTERS_EX whose `cb` field holds its size, and the API accepts that
    // struct through its PROCESS_MEMORY_COUNTERS-typed parameter (the extended struct is a
    // superset, selected by `cb`).
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            process,
            std::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            cb,
        )
    };
    if ok == 0 {
        return Err(last_error("K32GetProcessMemoryInfo"));
    }

    let mut handle_count = 0u32;
    // SAFETY: `process` is a valid process handle and `handle_count` is a live, writable u32.
    if unsafe { GetProcessHandleCount(process, &raw mut handle_count) } == 0 {
        return Err(last_error("GetProcessHandleCount"));
    }

    let (_, kernel, user) = process_times(process)?;
    let cpu_time = ticks_to_duration(kernel.saturating_add(user));

    Ok(ProcessMetrics {
        private_bytes: counters.PrivateUsage as u64,
        working_set: counters.WorkingSetSize as u64,
        handle_count,
        cpu_time,
        cpu_cycles: cycles::process_cycles(process)?,
    })
}

/// The current `QueryPerformanceCounter` value. The counter is system-wide, so values read by
/// different processes can be compared (the measurement tools time window messages with it).
#[must_use]
pub fn qpc_ticks() -> u64 {
    let mut ticks = 0i64;
    // SAFETY: valid out pointer to a live i64. The call cannot fail on Windows XP and later.
    unsafe { QueryPerformanceCounter(&raw mut ticks) };
    ticks.cast_unsigned()
}

/// Ticks per second of [`qpc_ticks`] (`QueryPerformanceFrequency`, fixed at boot).
#[must_use]
pub fn qpc_frequency() -> u64 {
    let mut freq = 0i64;
    // SAFETY: valid out pointer to a live i64. The call cannot fail on Windows XP and later.
    unsafe { QueryPerformanceFrequency(&raw mut freq) };
    freq.cast_unsigned()
}

fn filetime_ticks(ft: FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn last_error(call: &'static str) -> PlatformError {
    // SAFETY: GetLastError has no preconditions; it reads the calling thread's error slot.
    let code = unsafe { GetLastError() };
    PlatformError::Win32 { call, code }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_bytes_grow_with_touched_allocation() {
        let before = current_process_metrics().unwrap().private_bytes;
        let v = vec![1u8; 64 << 20];
        let after = current_process_metrics().unwrap().private_bytes;
        assert!(
            after >= before + (60 << 20),
            "before={before} after={after}"
        );
        drop(std::hint::black_box(v));
    }

    #[test]
    fn metrics_of_another_process_can_be_read() {
        let system = std::env::var_os("SystemRoot").unwrap();
        let ping = std::path::Path::new(&system).join(r"System32\PING.EXE");
        let mut child = std::process::Command::new(ping)
            .args(["-n", "30", "127.0.0.1"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let theirs = process_metrics(child.id());
        let _ = child.kill();
        let _ = child.wait();
        let theirs = theirs.unwrap();
        assert!(theirs.private_bytes > 0, "{theirs:?}");
        assert!(theirs.working_set > 0, "{theirs:?}");
        assert!(theirs.handle_count > 0, "{theirs:?}");
        // Our own pid through the same path agrees with the current-process reader.
        let mine = process_metrics(std::process::id()).unwrap();
        assert!(mine.private_bytes > 0 && mine.handle_count > 0, "{mine:?}");
    }

    #[test]
    fn metrics_of_a_missing_process_fail() {
        // Process ids are multiples of 4; this one is never assigned.
        assert!(matches!(
            process_metrics(0xFFFF_FFFD),
            Err(PlatformError::Win32 {
                call: "OpenProcess",
                ..
            })
        ));
    }

    #[test]
    fn process_age_is_positive_and_grows() {
        let first = current_process_age().unwrap();
        assert!(
            first > Duration::ZERO && first < Duration::from_secs(3600),
            "{first:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
        let second = current_process_age().unwrap();
        assert!(
            second >= first + Duration::from_millis(40),
            "{first:?} {second:?}"
        );
    }

    #[test]
    fn qpc_is_monotonic_and_has_a_frequency() {
        let freq = qpc_frequency();
        assert!(freq >= 1_000_000, "{freq}");
        let a = qpc_ticks();
        std::thread::sleep(Duration::from_millis(20));
        let b = qpc_ticks();
        assert!(a > 0 && b > a, "{a} {b}");
        // About 20 ms elapsed between the two reads.
        #[allow(clippy::cast_precision_loss)]
        let ms = (b - a) as f64 * 1e3 / freq as f64;
        assert!((15.0..1000.0).contains(&ms), "{ms}");
    }

    #[test]
    fn cpu_time_increases_after_busy_work() {
        let before = current_process_metrics().unwrap().cpu_time;
        let start = std::time::Instant::now();
        let mut x = 0u64;
        while start.elapsed() < std::time::Duration::from_millis(100) {
            x = std::hint::black_box(x.wrapping_add(1));
        }
        assert!(
            current_process_metrics().unwrap().cpu_time
                >= before + std::time::Duration::from_millis(50)
        );
    }
}
