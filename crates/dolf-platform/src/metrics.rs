//! Process metrics (private bytes, working set, handle count, CPU time) for leak tests and benchmarks.

use std::time::Duration;

use windows_sys::Win32::Foundation::{FILETIME, GetLastError};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessHandleCount, GetProcessTimes,
};

use crate::PlatformError;

/// Snapshot of resource usage of the current process.
#[derive(Debug, Clone, Copy)]
pub struct ProcessMetrics {
    /// Committed private memory (`PrivateUsage`).
    pub private_bytes: u64,
    /// Resident working set.
    pub working_set: u64,
    /// Number of open kernel handles.
    pub handle_count: u32,
    /// Total CPU time consumed (kernel + user).
    pub cpu_time: Duration,
}

/// Reads the metrics of the current process.
///
/// # Errors
///
/// Returns [`PlatformError::Win32`] naming the Win32 call that failed.
pub fn current_process_metrics() -> Result<ProcessMetrics, PlatformError> {
    // SAFETY: GetCurrentProcess returns a pseudo-handle that is always valid for the calling
    // process and must not be closed.
    let process = unsafe { GetCurrentProcess() };

    // SAFETY: PROCESS_MEMORY_COUNTERS_EX is plain-old-data for which all-zero is a valid value.
    let mut counters: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    #[allow(clippy::cast_possible_truncation)] // the struct is a few dozen bytes
    let cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    counters.cb = cb;
    // SAFETY: `process` is a valid pseudo-handle; the pointer refers to a live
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
    // SAFETY: `process` is a valid pseudo-handle and `handle_count` is a live, writable u32.
    if unsafe { GetProcessHandleCount(process, &raw mut handle_count) } == 0 {
        return Err(last_error("GetProcessHandleCount"));
    }

    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut creation, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: `process` is a valid pseudo-handle and all four pointers refer to live,
    // writable FILETIME values.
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

    // FILETIME durations are expressed in 100 ns units.
    let ticks = filetime_ticks(kernel).saturating_add(filetime_ticks(user));
    let cpu_time = Duration::new(ticks / 10_000_000, (ticks % 10_000_000) as u32 * 100);

    Ok(ProcessMetrics {
        private_bytes: counters.PrivateUsage as u64,
        working_set: counters.WorkingSetSize as u64,
        handle_count,
        cpu_time,
    })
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
