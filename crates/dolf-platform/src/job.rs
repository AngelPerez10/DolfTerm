//! Processes that must not outlive this one.

use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;
use std::ptr;

use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};

/// Ends the processes in it, and those that they started, when it is dropped and also when this
/// process ends, however it does: Windows closes its only handle.
#[derive(Debug)]
pub struct Job(OwnedHandle);

impl Job {
    /// A job with `child` in it. What `child` had already started is left out.
    ///
    /// # Errors
    /// If Windows refuses it, or `child` ended.
    pub fn with(child: &Child) -> io::Result<Job> {
        // SAFETY: no attributes and no name; the handle, not inherited, is checked below.
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle is valid, was just created and has no other owner.
        let job = Job(unsafe { OwnedHandle::from_raw_handle(handle) });
        // SAFETY: a plain C structure, for which all zeros means no limits.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(io::Error::other)?;
        // SAFETY: the job is open, and `limits` is of the type and size of the class that is set.
        let set = unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&limits).cast(),
                size,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        let process = child.as_raw_handle();
        // SAFETY: both handles are open: `child` keeps its own until it is dropped.
        let assigned = unsafe { AssignProcessToJobObject(job.0.as_raw_handle(), process) };
        if assigned == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn what_is_in_a_job_ends_with_it() {
        let root = std::env::var_os("SystemRoot").unwrap();
        let ping = std::path::Path::new(&root).join(r"System32\ping.exe");
        let mut child = Command::new(ping)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let job = Job::with(&child).unwrap();
        assert!(child.try_wait().unwrap().is_none());
        let started = Instant::now();
        drop(job);
        child.wait().unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
        // One that ended cannot be in any.
        assert!(Job::with(&child).is_err());
    }
}
