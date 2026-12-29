//! What the window procedure keeps between messages, and the guard of its deliveries.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::sync::Arc;

use windows::Win32::Foundation::HWND;

use super::class::Globals;
use super::geometry::window_dpi;
use super::icon::Icons;
use super::options::WindowOptions;
use crate::access::Access;
use crate::chrome::{CaptionButton, ChromeRegions};
use crate::events::{EventQueue, Utf16Decoder};
use crate::mouse::{ClickCounter, DragTimer};
use crate::run::FrameWait;
use crate::waker::WakeShared;
use crate::{KeyMods, MouseButtons, WindowEvent};

/// Per-window state, shared by the [`Window`] and its window procedure (through
/// `GWLP_USERDATA`). Only touched on the window's thread.
pub(crate) struct State {
    pub(super) events: RefCell<EventQueue>,
    pub(super) utf16: RefCell<Utf16Decoder>,
    pub(super) destroyed: Cell<bool>,
    pub(super) wake: Arc<WakeShared>,
    pub(super) marker: u32,
    /// The registered `"DolfTerm.TestCommand"` (debug builds with
    /// [`WindowOptions::test_commands`] only); `None` otherwise.
    pub(super) test_command: Option<u32>,
    /// The app's driver while `run` is active (see the module docs).
    pub(super) driver: Cell<Option<Driver>>,
    /// Someone holds the only `&mut` to the driver; nested delivery is refused (events queue).
    pub(super) delivering: Cell<bool>,
    /// Nesting depth of modal size/move and menu loops.
    pub(super) modal_depth: Cell<u32>,
    /// The app was told that the window reached a second display in the current move.
    pub(super) second_display: Cell<bool>,
    /// The display the window was on when the current move started.
    pub(super) move_start: Cell<isize>,
    /// A panic caught in a modal tick, waiting for `run` to resume it.
    pub(super) panic: RefCell<Option<Box<dyn Any + Send>>>,
    /// The I-beam cursor shown over the client area (`HCURSOR` bits).
    pub(super) ibeam: isize,
    /// The west-east and north-south resize cursors (`HCURSOR` bits).
    pub(super) size_cursors: (isize, isize),
    /// Buttons pressed in this window and not yet released or cancelled; the window holds the
    /// mouse capture while any is set.
    pub(super) buttons: Cell<MouseButtons>,
    pub(super) clicks: Cell<ClickCounter>,
    pub(super) drag: Cell<DragTimer>,
    /// Client position and modifiers of the last mouse message (repeated by the drag timer).
    pub(super) pointer: Cell<Pointer>,
    /// The last `MouseMove` queued; an identical one from `WM_MOUSEMOVE` is dropped.
    pub(super) last_move: Cell<Option<MoveEvent>>,
    /// The custom title bar (fixed at creation); see [`WindowOptions::custom_frame`].
    pub(super) custom_frame: bool,
    /// The app's title-bar regions (custom frame only).
    pub(super) regions: RefCell<ChromeRegions>,
    /// The DPI of the last `WM_DPICHANGED`, which the frame thickness and minimum size are
    /// computed at; 0 until the first one (then the window's DPI is asked).
    pub(super) dpi: Cell<u32>,
    /// The caption button under the pointer, as last reported.
    pub(super) hover: Cell<Option<CaptionButton>>,
    /// The caption button pressed and not yet released or cleared (S16).
    pub(super) pressed: Cell<Option<CaptionButton>>,
    /// A `TME_NONCLIENT | TME_LEAVE` request is pending (until `WM_NCMOUSELEAVE`).
    pub(super) nc_tracking: Cell<bool>,
    /// A client `TME_LEAVE` request is pending (until `WM_MOUSELEAVE`).
    pub(super) client_tracking: Cell<bool>,
    /// Maximized, as last reported by `Maximized`.
    pub(super) maximized: Cell<bool>,
    /// The icon resource id and the icons loaded from it.
    pub(super) icon_resource: Option<u16>,
    pub(super) icons: RefCell<Icons>,
    /// `Window::cancel_composition` is running: what the IME answers to it is not reported.
    pub(crate) ime_cancelling: Cell<bool>,
    /// What UI Automation clients see of the window, once one asks.
    pub(crate) access: Access,
}

/// The fields of a `MouseMove` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MoveEvent {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) mods: KeyMods,
    pub(super) buttons: MouseButtons,
}

impl MoveEvent {
    pub(super) fn event(self) -> WindowEvent {
        WindowEvent::MouseMove {
            x: self.x,
            y: self.y,
            mods: self.mods,
            buttons: self.buttons,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Pointer {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) mods: KeyMods,
}

/// A type-erased pointer to `run`'s driver plus the monomorphised function that ticks it.
#[derive(Clone, Copy)]
pub(crate) struct Driver {
    pub(crate) data: NonNull<()>,
    /// Delivers queued events and draws a pending frame; `Err` carries a panic of the app,
    /// caught so that it does not unwind through the window procedure.
    ///
    /// # Safety
    /// `data` must be the live driver this function was instantiated for, and the caller must
    /// hold the `delivering` guard.
    pub(crate) tick: unsafe fn(NonNull<()>, FrameWait) -> std::thread::Result<()>,
}

impl State {
    /// The state of a window about to be created with `opts`.
    pub(super) fn new(
        opts: &WindowOptions,
        globals: &Globals,
        test_command: Option<u32>,
        wake: Arc<WakeShared>,
    ) -> State {
        State {
            events: RefCell::new(EventQueue::default()),
            utf16: RefCell::new(Utf16Decoder::default()),
            destroyed: Cell::new(false),
            wake,
            marker: globals.marker,
            test_command,
            driver: Cell::new(None),
            delivering: Cell::new(false),
            modal_depth: Cell::new(0),
            second_display: Cell::new(false),
            move_start: Cell::new(0),
            panic: RefCell::new(None),
            ibeam: globals.ibeam,
            size_cursors: (globals.size_we, globals.size_ns),
            buttons: Cell::new(MouseButtons::default()),
            clicks: Cell::new(ClickCounter::default()),
            drag: Cell::new(DragTimer::default()),
            pointer: Cell::new(Pointer::default()),
            last_move: Cell::new(None),
            custom_frame: opts.custom_frame,
            regions: RefCell::new(ChromeRegions::default()),
            dpi: Cell::new(0),
            hover: Cell::new(None),
            pressed: Cell::new(None),
            nc_tracking: Cell::new(false),
            client_tracking: Cell::new(false),
            maximized: Cell::new(false),
            icon_resource: opts.icon_resource,
            icons: RefCell::new(Icons::default()),
            ime_cancelling: Cell::new(false),
            access: Access::default(),
        }
    }

    pub(super) fn push(&self, event: WindowEvent) {
        self.events.borrow_mut().push(event);
    }

    /// The DPI the custom frame is computed at.
    pub(super) fn frame_dpi(&self, hwnd: HWND) -> u32 {
        match self.dpi.get() {
            0 => window_dpi(hwnd),
            dpi => dpi,
        }
    }

    /// Records the hovered caption button, queuing `CaptionHover` if it changed.
    pub(super) fn set_hover(&self, button: Option<CaptionButton>) {
        if self.hover.replace(button) != button {
            self.push(WindowEvent::CaptionHover(button));
        }
    }

    /// Records the pressed caption button, queuing `CaptionPressed` if it changed.
    pub(super) fn set_pressed(&self, button: Option<CaptionButton>) {
        if self.pressed.replace(button) != button {
            self.push(WindowEvent::CaptionPressed(button));
        }
    }

    pub(crate) fn pop(&self) -> Option<WindowEvent> {
        self.events.borrow_mut().pop()
    }

    pub(crate) fn has_events(&self) -> bool {
        !self.events.borrow().is_empty()
    }

    pub(crate) fn destroyed(&self) -> bool {
        self.destroyed.get()
    }

    /// Registers `driver`, returning the previous registration (for nested `run`s).
    pub(crate) fn set_driver(&self, driver: Option<Driver>) -> Option<Driver> {
        self.driver.replace(driver)
    }

    /// Takes the delivery guard; `None` if someone already holds it.
    pub(crate) fn begin_delivery(&self) -> Option<DeliveryGuard<'_>> {
        if self.delivering.replace(true) {
            None
        } else {
            Some(DeliveryGuard { state: self })
        }
    }

    /// The panic caught in a modal tick, if any; `run` resumes it.
    pub(crate) fn take_panic(&self) -> Option<Box<dyn Any + Send>> {
        self.panic.borrow_mut().take()
    }

    /// Ticks the app from inside a modal loop, unless no loop is running (see [`State::drive`]).
    pub(super) fn drive_modal(&self, patience: FrameWait) {
        if self.modal_depth.get() > 0 {
            self.drive(patience);
        }
    }

    /// Ticks the app from inside the window procedure, unless `run` is not active, the driver is
    /// already in use (then the events stay queued) or an earlier tick panicked (the app is not
    /// called again before `run` resumes that panic).
    pub(super) fn drive(&self, patience: FrameWait) {
        if self.destroyed() || self.panic.borrow().is_some() {
            return;
        }
        let Some(driver) = self.driver.get() else {
            return;
        };
        let Some(_guard) = self.begin_delivery() else {
            return;
        };
        // SAFETY: `run` registered `driver` and clears the registration before the driver goes
        // out of scope; `_guard` makes this the only live `&mut` to it.
        if let Err(payload) = unsafe { (driver.tick)(driver.data, patience) } {
            *self.panic.borrow_mut() = Some(payload);
        }
    }
}

/// Holds `State::delivering`; released on drop (also on unwind).
pub(crate) struct DeliveryGuard<'a> {
    state: &'a State,
}

impl Drop for DeliveryGuard<'_> {
    fn drop(&mut self) {
        self.state.delivering.set(false);
    }
}
