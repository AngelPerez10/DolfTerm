//! CPU time counted in processor cycles. `GetProcessTimes` counts whole clock ticks (~15.6 ms):
//! it charges one for a few microseconds of work, or nothing for several milliseconds, so it
//! cannot tell whether an idle process does nothing.

use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::GetCurrentThread;
use windows_sys::Win32::System::WindowsProgramming::{QueryProcessCycleTime, QueryThreadCycleTime};

use super::last_error;
use crate::PlatformError;

/// How long each round of [`cycles_per_ms`] works.
const ROUND: Duration = Duration::from_millis(20);
const ROUNDS: u32 = 5;

/// Cycles that all the threads of `process` have used, a handle with limited query access.
pub(super) fn process_cycles(process: HANDLE) -> Result<u64, PlatformError> {
    let mut cycles = 0u64;
    // SAFETY: `process` is a valid process handle and the pointer refers to a live u64.
    if unsafe { QueryProcessCycleTime(process, &raw mut cycles) } == 0 {
        return Err(last_error("QueryProcessCycleTime"));
    }
    Ok(cycles)
}

fn thread_cycles() -> Result<u64, PlatformError> {
    let mut cycles = 0u64;
    // SAFETY: GetCurrentThread returns a pseudo-handle that is always valid here, and the pointer
    // refers to a live u64.
    if unsafe { QueryThreadCycleTime(GetCurrentThread(), &raw mut cycles) } == 0 {
        return Err(last_error("QueryThreadCycleTime"));
    }
    Ok(cycles)
}

/// Milliseconds of work between two readings of [`super::ProcessMetrics::cpu_cycles`]. It keeps
/// this thread busy for about 100 ms, to find out how many cycles one has.
///
/// # Errors
///
/// Returns [`PlatformError::Win32`] naming the Win32 call that failed.
pub fn cpu_ms_between(before: u64, after: u64) -> Result<f64, PlatformError> {
    #[allow(clippy::cast_precision_loss)] // far below 2^52
    let used = after.saturating_sub(before) as f64;
    Ok(used / cycles_per_ms()?)
}

/// Cycles in a millisecond of work: those of the round that was interrupted the least.
fn cycles_per_ms() -> Result<f64, PlatformError> {
    let mut best = 0.0f64;
    for _ in 0..ROUNDS {
        let (start, before) = (Instant::now(), thread_cycles()?);
        while start.elapsed() < ROUND {
            std::hint::spin_loop();
        }
        let used = thread_cycles()?.saturating_sub(before);
        #[allow(clippy::cast_precision_loss)] // far below 2^52
        let rate = used as f64 / (start.elapsed().as_secs_f64() * 1e3);
        best = best.max(rate);
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::current_process_metrics;

    /// The clock of a processor that runs Windows 11 is between 1 and 10 GHz.
    #[test]
    fn a_millisecond_has_a_believable_number_of_cycles() {
        let rate = cycles_per_ms().unwrap();
        assert!((0.5e6..1.0e7).contains(&rate), "{rate}");
    }

    /// Far less than a clock tick, which `cpu_time` may not see.
    #[test]
    fn a_little_work_is_counted() {
        let before = current_process_metrics().unwrap().cpu_cycles;
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1) {
            std::hint::spin_loop();
        }
        assert!(current_process_metrics().unwrap().cpu_cycles > before);
    }
}
