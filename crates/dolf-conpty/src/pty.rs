//! Pseudoconsole creation, process launch, pipe I/O and resize.
//!
//! Every Win32 resource is owned by an RAII value from the moment it exists: pipe ends and the
//! process handle by [`OwnedHandle`], the `HPCON` by [`PseudoConsole`] and the attribute list by
//! [`ProcThreadAttributeList`]. Early returns therefore never leak.

use std::ffi::{OsStr, OsString, c_void};
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::marker::PhantomData;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_INVALID_HANDLE, FALSE, HANDLE};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    STARTUPINFOW, UpdateProcThreadAttribute,
};

use crate::process::last_error;
use crate::{ProcessHandle, PtyError, PtySize, build_environment_block};

/// Everything needed to launch a program inside a pseudoconsole.
#[derive(Clone)]
pub struct SpawnRequest {
    /// Absolute path of the executable (`.exe`/`.com`); never searched for.
    pub program: PathBuf,
    /// Arguments after `argv[0]`, quoted for `CommandLineToArgvW`.
    pub args: Vec<OsString>,
    /// Working directory (absolute, existing); `None` inherits the parent's.
    pub cwd: Option<PathBuf>,
    /// Variables that override the inherited environment, or are taken away from it with `None`
    /// (names compare case-insensitively).
    pub env: Vec<(OsString, Option<OsString>)>,
    /// Initial pseudoconsole size.
    pub size: PtySize,
}

impl fmt::Debug for SpawnRequest {
    // Paths, arguments and variables can be the user's text: only how many there are.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpawnRequest")
            .field("args", &self.args.len())
            .field("env", &self.env.len())
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// A pseudoconsole and the process running in it.
///
/// Dropping a `Pty` calls [`Pty::close_console`], with the same blocking caveat.
#[derive(Debug)]
pub struct Pty {
    console: Option<PseudoConsole>,
    process: OwnedHandle,
    pid: u32,
}

/// Output of the pseudoconsole (what the child writes). Reads return `Ok(0)` once the console
/// has been closed.
#[derive(Debug)]
pub struct PtyReader(File);

/// Input of the pseudoconsole (what the child reads).
#[derive(Debug)]
pub struct PtyWriter(File);

impl Pty {
    /// Creates a pseudoconsole of `req.size` and launches `req.program` in it.
    ///
    /// The child gets the parent's environment merged with `req.env`, no inherited handles and
    /// null standard handles, so it talks only to the pseudoconsole even if the parent's stdio
    /// is redirected.
    ///
    /// # Errors
    /// [`PtyError::ProgramNotAbsolute`], [`PtyError::Command`] for any other program or argument
    /// problem, [`PtyError::InvalidCwd`], [`PtyError::InvalidEnv`] and [`PtyError::Win32`] naming
    /// the failing call.
    pub fn spawn(req: &SpawnRequest) -> Result<(Pty, PtyReader, PtyWriter), PtyError> {
        let mut child = Child::new(req)?;
        let (input_read, input_write) = create_pipe()?;
        let (output_read, output_write) = create_pipe()?;
        let console = PseudoConsole::create(req.size, &input_read, &output_write)?;
        // The pseudoconsole keeps its own duplicates of these ends (§5.1). Closing ours now means
        // the reader sees EOF as soon as the console closes, and nothing else holds them.
        drop(input_read);
        drop(output_write);

        let (process, pid) = match launch(&console, &mut child) {
            Ok(launched) => launched,
            Err(err) => {
                // Close our pipe ends before the console: with no reader left, conhost cannot
                // block `ClosePseudoConsole` on a full output pipe.
                drop(output_read);
                drop(input_write);
                drop(console);
                return Err(err);
            }
        };
        let pty = Pty {
            console: Some(console),
            process,
            pid,
        };
        Ok((
            pty,
            PtyReader(File::from(output_read)),
            PtyWriter(File::from(input_write)),
        ))
    }

    /// Launches `req` in the same pseudoconsole, whose screen and size stay as they are
    /// (`req.size` is not used), and makes it the child: [`Pty::pid`] and [`Pty::process`] are
    /// its from then on. For when the previous child has ended.
    ///
    /// # Errors
    /// As [`Pty::spawn`], and [`PtyError::Win32`] (`ERROR_INVALID_HANDLE`) if the console is
    /// already closed. The previous child stays then.
    pub fn relaunch(&mut self, req: &SpawnRequest) -> Result<(), PtyError> {
        let Some(console) = &self.console else {
            return Err(PtyError::Win32 {
                call: "CreateProcessW",
                code: ERROR_INVALID_HANDLE,
            });
        };
        (self.process, self.pid) = launch(console, &mut Child::new(req)?)?;
        Ok(())
    }

    /// Process id of the child.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Resizes the pseudoconsole.
    ///
    /// # Errors
    /// [`PtyError::Win32`] if the console is already closed (`ERROR_INVALID_HANDLE`) or
    /// `ResizePseudoConsole` fails.
    pub fn resize(&self, size: PtySize) -> Result<(), PtyError> {
        match &self.console {
            Some(console) => console.resize(size),
            None => Err(PtyError::Win32 {
                call: "ResizePseudoConsole",
                code: ERROR_INVALID_HANDLE,
            }),
        }
    }

    /// Returns an independently owned handle to the child process (a duplicate of ours with only
    /// wait, query and terminate access).
    ///
    /// # Errors
    /// [`PtyError::Win32`] if the handle cannot be duplicated.
    pub fn process(&self) -> Result<ProcessHandle, PtyError> {
        ProcessHandle::duplicate_from(&self.process)
    }

    /// Closes the pseudoconsole (`ClosePseudoConsole`). Idempotent; later calls do nothing.
    ///
    /// After this, [`PtyReader`] reaches EOF once the remaining output is drained.
    ///
    /// **Blocking contract:** `ClosePseudoConsole` waits for conhost to exit, and conhost may wait
    /// on a full output pipe. Keep draining the [`PtyReader`] on another thread while calling
    /// this (or have dropped it); otherwise this call can block indefinitely.
    pub fn close_console(&mut self) {
        drop(self.console.take());
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.close_console();
    }
}

impl Read for PtyReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for PtyWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// Owner of an `HPCON`; `Drop` calls `ClosePseudoConsole` exactly once.
#[derive(Debug)]
struct PseudoConsole(HPCON);

impl PseudoConsole {
    fn create(
        size: PtySize,
        input: &OwnedHandle,
        output: &OwnedHandle,
    ) -> Result<PseudoConsole, PtyError> {
        let mut hpc: HPCON = 0;
        // SAFETY: `input` (pipe read end) and `output` (pipe write end) are valid handles borrowed
        // for the duration of the call; the pseudoconsole duplicates what it keeps, so their
        // later closing by the caller is allowed. `hpc` is a live, writable HPCON. Flags = 0.
        let hr = unsafe {
            CreatePseudoConsole(
                coord(size),
                input.as_raw_handle(),
                output.as_raw_handle(),
                0,
                &raw mut hpc,
            )
        };
        if hr < 0 {
            return Err(PtyError::Win32 {
                call: "CreatePseudoConsole",
                code: hr.cast_unsigned(),
            });
        }
        Ok(PseudoConsole(hpc))
    }

    fn resize(&self, size: PtySize) -> Result<(), PtyError> {
        // SAFETY: `self.0` is a live HPCON (only `Drop` closes it, and that needs ownership).
        let hr = unsafe { ResizePseudoConsole(self.0, coord(size)) };
        if hr < 0 {
            return Err(PtyError::Win32 {
                call: "ResizePseudoConsole",
                code: hr.cast_unsigned(),
            });
        }
        Ok(())
    }
}

impl Drop for PseudoConsole {
    fn drop(&mut self) {
        // SAFETY: `self.0` was returned by a successful CreatePseudoConsole and is closed only
        // here, once, because `Drop` runs once and the value is never copied.
        unsafe { ClosePseudoConsole(self.0) };
    }
}

/// An initialized one-entry attribute list carrying `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`.
///
/// The `'a` borrow of the console guarantees the `HPCON` stays open for as long as the list
/// exists, as `UpdateProcThreadAttribute` requires. `Drop` calls `DeleteProcThreadAttributeList`.
struct ProcThreadAttributeList<'a> {
    /// `usize` elements give the pointer alignment the opaque list needs.
    buf: Box<[usize]>,
    _console: PhantomData<&'a PseudoConsole>,
}

impl<'a> ProcThreadAttributeList<'a> {
    fn with_pseudoconsole(console: &'a PseudoConsole) -> Result<Self, PtyError> {
        let mut size = 0usize;
        // SAFETY: a null list with one attribute is the documented size query; the call writes
        // only `size`, a live usize, and is expected to "fail" with ERROR_INSUFFICIENT_BUFFER.
        let _ = unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &raw mut size) };
        if size == 0 {
            return Err(last_error("InitializeProcThreadAttributeList"));
        }
        let mut buf = vec![0usize; size.div_ceil(size_of::<usize>())].into_boxed_slice();
        // SAFETY: `buf` is a writable, pointer-aligned heap allocation of at least `size` bytes,
        // the size the query above asked for; the heap block never moves while `buf` lives.
        let ok = unsafe {
            InitializeProcThreadAttributeList(buf.as_mut_ptr().cast(), 1, 0, &raw mut size)
        };
        if ok == 0 {
            // Not initialized, so there is nothing to delete; `buf` is simply freed.
            return Err(last_error("InitializeProcThreadAttributeList"));
        }
        // From here on, `list`'s Drop deletes the initialized list on every path.
        let mut list = ProcThreadAttributeList {
            buf,
            _console: PhantomData,
        };
        // SAFETY: `list` holds an initialized list with room for one attribute. For
        // PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE the documented `lpValue` is the HPCON value itself,
        // with `cbSize = size_of::<HPCON>()`; it must stay valid until the list is deleted, which
        // the `'a` borrow of `console` guarantees. No previous value or return size is requested.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                list.as_mut_ptr(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console.0 as *const c_void,
                size_of::<HPCON>(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if ok == 0 {
            return Err(last_error("UpdateProcThreadAttribute"));
        }
        Ok(list)
    }

    fn as_mut_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buf.as_mut_ptr().cast()
    }
}

impl Drop for ProcThreadAttributeList<'_> {
    fn drop(&mut self) {
        // SAFETY: the list was initialized by InitializeProcThreadAttributeList (a value of this
        // type only exists after that succeeded), is deleted only here, once, and `buf` is still
        // allocated (it is freed after this body runs).
        unsafe { DeleteProcThreadAttributeList(self.as_mut_ptr()) };
    }
}

/// What `CreateProcessW` is given: a request checked and turned into its buffers, each
/// NUL-terminated.
struct Child {
    application: Vec<u16>,
    command_line: Vec<u16>,
    environment: Vec<u16>,
    cwd: Option<Vec<u16>>,
}

impl Child {
    fn new(req: &SpawnRequest) -> Result<Child, PtyError> {
        if !req.program.is_absolute() {
            return Err(PtyError::ProgramNotAbsolute);
        }
        Ok(Child {
            // It rejects NUL characters in the program path.
            command_line: dolf_platform::build_command_line(&req.program, &req.args)?,
            application: wide_nul(req.program.as_os_str()),
            cwd: req.cwd.as_deref().map(cwd_wide).transpose()?,
            environment: build_environment_block(std::env::vars_os(), &req.env)?,
        })
    }
}

/// Builds the attribute list for `console` and launches the process; the list is deleted when
/// this function returns, after `CreateProcessW`.
fn launch(console: &PseudoConsole, child: &mut Child) -> Result<(OwnedHandle, u32), PtyError> {
    let mut attributes = ProcThreadAttributeList::with_pseudoconsole(console)?;
    let mut startup = STARTUPINFOEXW::default();
    #[allow(clippy::cast_possible_truncation)] // the struct is about a hundred bytes
    let cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.cb = cb;
    // STARTF_USESTDHANDLES with all three handles null (as zeroed by `default`): the child must
    // not receive the parent's (possibly redirected) stdio and bypass the pseudoconsole (§5.1).
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.lpAttributeList = attributes.as_mut_ptr();
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: the buffers of `child` are NUL-terminated UTF-16 (`Child::new`; the environment
    // block is double-NUL terminated, matching CREATE_UNICODE_ENVIRONMENT) and live across the
    // call; `command_line` is a mutable NUL-terminated buffer, as CreateProcessW may
    // write to it. The startup pointer is derived from the whole STARTUPINFOEXW (so it covers the
    // extension selected by EXTENDED_STARTUPINFO_PRESENT and `cb`), whose attribute list is
    // initialized and outlives the call. Null security attributes, `bInheritHandles = FALSE`;
    // `info` is a live, writable PROCESS_INFORMATION.
    let ok = unsafe {
        CreateProcessW(
            child.application.as_ptr(),
            child.command_line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            FALSE,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            child.environment.as_ptr().cast(),
            child.cwd.as_ref().map_or(ptr::null(), Vec::as_ptr),
            (&raw const startup).cast::<STARTUPINFOW>(),
            &raw mut info,
        )
    };
    if ok == 0 {
        return Err(last_error("CreateProcessW"));
    }
    // SAFETY: on success CreateProcessW returns two new, valid handles that nothing else owns;
    // each is wrapped exactly once, transferring ownership (the thread handle is closed at once).
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(info.hProcess),
            OwnedHandle::from_raw_handle(info.hThread),
        )
    };
    drop(thread);
    Ok((process, info.dwProcessId))
}

/// Creates an anonymous pipe whose ends are not inheritable; returns `(read, write)`.
fn create_pipe() -> Result<(OwnedHandle, OwnedHandle), PtyError> {
    let mut read: HANDLE = ptr::null_mut();
    let mut write: HANDLE = ptr::null_mut();
    // SAFETY: both out-pointers refer to live, writable HANDLEs; null security attributes make
    // the handles non-inheritable and size 0 selects the default buffer size.
    if unsafe { CreatePipe(&raw mut read, &raw mut write, ptr::null(), 0) } == 0 {
        return Err(last_error("CreatePipe"));
    }
    // SAFETY: on success both handles are new and valid and owned by nothing else; each is
    // wrapped exactly once, transferring ownership.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}

fn coord(size: PtySize) -> COORD {
    // `PtySize` guarantees both dimensions are in 1..=i16::MAX, so these never saturate.
    COORD {
        X: i16::try_from(size.cols()).unwrap_or(i16::MAX),
        Y: i16::try_from(size.rows()).unwrap_or(i16::MAX),
    }
}

fn wide_nul(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn cwd_wide(dir: &Path) -> Result<Vec<u16>, PtyError> {
    let wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    if wide.contains(&0) || !dir.is_absolute() || !dir.is_dir() {
        return Err(PtyError::InvalidCwd);
    }
    Ok(wide_nul(dir.as_os_str()))
}
