//! The run loop: no work at idle, frames paced by the app's waitable.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::panic::AssertUnwindSafe;
use std::ptr::NonNull;

use windows::Win32::Foundation::{HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, QUEUE_STATUS_FLAGS, TranslateMessage, WM_QUIT,
};

use crate::window::{Driver, State};
use crate::{Control, Window, WindowError, WindowEvent};

const INFINITE: u32 = u32::MAX;
/// Longest wait for the frame waitable after a new size inside a modal loop, which must keep
/// pumping; on timeout the frame stays pending for the next modal tick.
const RESIZE_FRAME_WAIT_MS: u32 = 50;

/// What a modal tick does when the frame waitable is not signalled yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameWait {
    /// Waits a short bound: a new size without its frame shows nothing in the new area.
    Bounded,
    /// Leaves the frame for the next tick. The window's thread also moves the window: waiting
    /// here for every piece of text that arrives makes the move stutter (D119).
    None,
}

impl FrameWait {
    fn ms(self) -> u32 {
        match self {
            Self::Bounded => RESIZE_FRAME_WAIT_MS,
            Self::None => 0,
        }
    }
}

/// The application driven by [`run`].
pub trait App {
    /// Handles one window event.
    fn event(&mut self, window: &Window, event: WindowEvent) -> Control;
    /// Draws a frame; called after an `event` or `frame` returned [`Control::Redraw`], once the
    /// waitable (if any) is signalled.
    fn frame(&mut self, window: &Window) -> Control;
    /// A waitable handle (e.g. a swap chain's frame-latency waitable) that paces frames, or
    /// `None` to draw without waiting.
    fn frame_waitable(&self) -> Option<isize>;
}

/// Runs the message loop of `window` until the app returns [`Control::Exit`] (the window is
/// then destroyed), the window is destroyed, or the thread receives `WM_QUIT`.
///
/// At idle the thread blocks in `MsgWaitForMultipleObjectsEx(QS_ALLINPUT)`, which also wakes
/// for messages sent from other threads; with a frame pending it waits on the app's waitable
/// and the queue together. It never blocks while events are queued. During modal size/move and
/// menu loops the window procedure drives the app synchronously (see `window.rs`); a panic of
/// the app there unwinds out of `run` like any other panic of the app. Must be
/// called on the thread that created `window` (guaranteed: `Window` is not `Send`).
///
/// # Errors
/// `Win32` when waiting fails (e.g. the waitable handle is invalid).
pub fn run(window: &Window, app: &mut impl App) -> Result<(), WindowError> {
    let mut driver = Loop {
        window,
        app,
        redraw: false,
        stopped: false,
    };
    let registration = Registration::new(window.state(), &mut driver);
    let result = drive(window, &registration);
    drop(registration);
    result
}

fn drive<A: App>(window: &Window, reg: &Registration<'_, A>) -> Result<(), WindowError> {
    loop {
        // 1. Dispatch everything queued, delivering what each message produced. PeekMessageW
        //    dispatches pending sent messages before it reports an empty queue, so deliver once
        //    more after the last call.
        loop {
            // Also after DispatchMessageW, which is where modal loops run.
            resume_modal_panic(window);
            if reg.with(Loop::deliver) {
                return Ok(());
            }
            let mut msg = MSG::default();
            // SAFETY: valid out pointer; a null window filter takes every message of the thread.
            let got = unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool();
            // PeekMessageW itself dispatches the messages sent from other threads.
            resume_modal_panic(window);
            if !got {
                if reg.with(Loop::deliver) {
                    return Ok(());
                }
                break;
            }
            if msg.message == WM_QUIT {
                window.close();
                return Ok(());
            }
            // SAFETY: `msg` was just filled by PeekMessageW. TranslateMessage's result only
            // says whether a character message was generated.
            unsafe {
                let _ = TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
        if window.state().has_events() {
            continue; // never block with undelivered events
        }
        // 2. Wait for input, or draw.
        let (redraw, waitable) = reg.with(|l| (l.redraw, l.app.frame_waitable()));
        if !redraw {
            wait(&[], INFINITE, QS_ALLINPUT)?;
            continue;
        }
        let ready = match waitable {
            None => true,
            Some(h) => wait(&[HANDLE(h as *mut c_void)], INFINITE, QS_ALLINPUT)? == WAIT_OBJECT_0,
        };
        if ready && reg.with(Loop::frame) {
            return Ok(());
        }
    }
}

/// Resumes a panic that a modal tick caught inside the window procedure (see `window.rs`).
fn resume_modal_panic(window: &Window) {
    if let Some(payload) = window.state().take_panic() {
        std::panic::resume_unwind(payload);
    }
}

/// `MsgWaitForMultipleObjectsEx` with `MWMO_INPUTAVAILABLE` (also returns for queued input that
/// was already seen). Returns `WAIT_OBJECT_0 + i` for handle `i`, `+ len` for input, or
/// `WAIT_TIMEOUT`.
fn wait(handles: &[HANDLE], ms: u32, mask: QUEUE_STATUS_FLAGS) -> Result<WAIT_EVENT, WindowError> {
    let slice = (!handles.is_empty()).then_some(handles);
    // SAFETY: the slice outlives the call; an invalid handle only makes it fail.
    let r = unsafe { MsgWaitForMultipleObjectsEx(slice, ms, mask, MWMO_INPUTAVAILABLE) };
    if r.0 == u32::MAX {
        return Err(WindowError::last_error("MsgWaitForMultipleObjectsEx"));
    }
    Ok(r)
}

/// The state `run` shares with the window procedure's modal ticks.
struct Loop<'a, A: App> {
    window: &'a Window,
    app: &'a mut A,
    /// A frame was requested and not yet drawn.
    redraw: bool,
    /// The app returned `Exit` or the window is gone; nothing more is delivered.
    stopped: bool,
}

impl<A: App> Loop<'_, A> {
    /// Hands the queued events to the app. Returns `true` once the loop must stop.
    fn deliver(&mut self) -> bool {
        while !self.stopped {
            if self.window.state().destroyed() {
                self.stopped = true;
                break;
            }
            let Some(event) = self.window.state().pop() else {
                break;
            };
            let control = self.app.event(self.window, event);
            self.apply(control);
        }
        self.stopped
    }

    /// Draws the pending frame. Returns `true` once the loop must stop.
    fn frame(&mut self) -> bool {
        if !self.stopped {
            self.redraw = false;
            let control = self.app.frame(self.window);
            self.apply(control);
        }
        self.stopped
    }

    fn apply(&mut self, control: Control) {
        match control {
            Control::Idle => {}
            Control::Redraw => self.redraw = true,
            Control::Exit => {
                self.stopped = true;
                self.window.close();
            }
        }
    }

    /// One synchronous step inside a modal loop: deliver, then draw if a frame is due and the
    /// waitable (if any) signals within `patience`.
    fn modal_tick(&mut self, patience: FrameWait) {
        if self.deliver() || !self.redraw {
            return;
        }
        let ready = match self.app.frame_waitable() {
            None => true,
            Some(h) => matches!(
                wait(
                    &[HANDLE(h as *mut c_void)],
                    patience.ms(),
                    QUEUE_STATUS_FLAGS(0)
                ),
                Ok(r) if r == WAIT_OBJECT_0
            ),
        };
        if ready {
            self.frame();
        }
    }
}

/// Monomorphised entry point stored in [`Driver::tick`]. A panic of the app is caught and
/// returned, because it must not unwind through the window procedure. Neither the loop nor the
/// app is called again after that (the window procedure stops ticking and `run` resumes the
/// panic), so their half-updated state is never observed.
///
/// # Safety
/// `data` must point to a live `Loop<'_, A>` and the caller must hold the delivery guard, so
/// this is the only `&mut` to it.
unsafe fn tick<A: App>(data: NonNull<()>, patience: FrameWait) -> std::thread::Result<()> {
    // SAFETY: guaranteed by the caller (see above).
    let l = unsafe { data.cast::<Loop<'_, A>>().as_mut() };
    std::panic::catch_unwind(AssertUnwindSafe(|| l.modal_tick(patience)))
}

/// Registers a `Loop` with the window for the duration of `run`. After registration the loop
/// is reached only through `ptr` (never through the original `&mut`), and only under the
/// delivery guard, so `run` and the window procedure never hold overlapping `&mut`s. Dropping
/// it (also on unwind) restores the previous registration before the loop goes away.
struct Registration<'a, A: App> {
    state: &'a State,
    ptr: NonNull<Loop<'a, A>>,
    previous: Option<Driver>,
    _loop: PhantomData<&'a mut Loop<'a, A>>,
}

impl<'a, A: App> Registration<'a, A> {
    fn new(state: &'a State, driver: &'a mut Loop<'a, A>) -> Self {
        let ptr = NonNull::from(driver);
        let previous = state.set_driver(Some(Driver {
            data: ptr.cast(),
            tick: tick::<A>,
        }));
        Self {
            state,
            ptr,
            previous,
            _loop: PhantomData,
        }
    }

    /// Runs `f` with exclusive access to the loop.
    fn with<R>(&self, f: impl FnOnce(&mut Loop<'a, A>) -> R) -> R {
        // `run` calls this only between messages, never from inside the window procedure, so
        // the guard is free, unless the app called `run` again from inside an event. In that
        // case the outer run holds the guard, and this nested run is the only user of its own
        // loop. Either way the window procedure sees `delivering` set and does not tick.
        let guard = self.state.begin_delivery();
        // SAFETY: `ptr` comes from the `&mut` given to `new`, which is not used otherwise, and
        // the loop outlives `self`. While `delivering` is set (by `guard`, or by an outer run),
        // the window procedure does not tick and `with` is not re-entered for this loop, so
        // this is the only live `&mut`.
        let result = f(unsafe { &mut *self.ptr.as_ptr() });
        drop(guard);
        result
    }
}

impl<A: App> Drop for Registration<'_, A> {
    fn drop(&mut self) {
        self.state.set_driver(self.previous);
    }
}
