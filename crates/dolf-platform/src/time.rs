//! The local time zone (with daylight saving) and the priority of the calling thread.

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows_sys::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx,
};

/// Seconds between 1601-01-01 (`FILETIME`) and 1970-01-01 (Unix).
const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
const TICKS_PER_SEC: i64 = 10_000_000;

/// Minutes to add to UTC to get the user's local time at `unix_secs`, with the daylight saving
/// rules of that year. `None` for an instant Windows cannot convert.
#[must_use]
pub fn utc_offset_minutes(unix_secs: i64) -> Option<i32> {
    let ticks = unix_secs
        .checked_add(EPOCH_DIFF_SECS)?
        .checked_mul(TICKS_PER_SEC)
        .and_then(|t| u64::try_from(t).ok())?;
    #[allow(clippy::cast_possible_truncation)]
    let utc_file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = empty_system_time();
    let mut local = empty_system_time();
    let mut local_file = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: every pointer is to a live, properly aligned local of the documented type; a null
    // time zone selects the current one. Nothing is kept by the calls, and each result is
    // checked before the next call reads what the previous one wrote.
    let ok = unsafe {
        FileTimeToSystemTime(&raw const utc_file, &raw mut utc) != 0
            && SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &raw const utc, &raw mut local)
                != 0
            && SystemTimeToFileTime(&raw const local, &raw mut local_file) != 0
    };
    if !ok {
        return None;
    }
    let local_ticks =
        (u64::from(local_file.dwHighDateTime) << 32) | u64::from(local_file.dwLowDateTime);
    let diff = i64::try_from(local_ticks).ok()? - i64::try_from(ticks).ok()?;
    // Both sides were cut to milliseconds at most, so round to the nearest minute.
    let minutes = (diff + 30 * TICKS_PER_SEC).div_euclid(60 * TICKS_PER_SEC);
    i32::try_from(minutes).ok()
}

const fn empty_system_time() -> SYSTEMTIME {
    SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    }
}

/// Lowers the calling thread below the normal priority, for background work that must never
/// compete with the UI or a session. If Windows refuses, the thread goes on as it was.
pub fn lower_thread_priority() {
    // SAFETY: `GetCurrentThread` returns a pseudo-handle that is always valid for the calling
    // thread and needs no closing.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-01-15 12:00 UTC and 2026-07-15 12:00 UTC.
    const WINTER: i64 = 1_768_478_400;
    const SUMMER: i64 = 1_784_116_800;

    #[test]
    fn offset_is_a_real_time_zone_offset() {
        for at in [WINTER, SUMMER, 0] {
            let offset = utc_offset_minutes(at).unwrap();
            assert!((-12 * 60..=14 * 60).contains(&offset), "{offset}");
            assert_eq!(offset % 15, 0, "offsets are multiples of 15 minutes");
        }
    }

    #[test]
    fn offset_ignores_the_seconds_within_the_minute() {
        let base = utc_offset_minutes(WINTER).unwrap();
        for s in [1, 29, 30, 31, 59] {
            assert_eq!(utc_offset_minutes(WINTER + s), Some(base));
        }
    }

    #[test]
    fn impossible_instants_are_none() {
        assert_eq!(utc_offset_minutes(i64::MAX), None);
        assert_eq!(utc_offset_minutes(i64::MIN), None);
        assert_eq!(utc_offset_minutes(-EPOCH_DIFF_SECS - 1), None);
    }

    #[test]
    fn a_thread_lowers_its_own_priority() {
        use windows_sys::Win32::System::Threading::GetThreadPriority;
        // SAFETY: the pseudo-handle of the calling thread is always valid.
        let current = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let before = current();
        std::thread::spawn(move || {
            lower_thread_priority();
            assert_eq!(current(), THREAD_PRIORITY_BELOW_NORMAL);
        })
        .join()
        .unwrap();
        assert_eq!(current(), before);
    }
}
