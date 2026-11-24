//! `EventListener` bridging alacritty events into an outbox the facade drains.
use crate::terminal::{ClipboardPolicy, TerminalEvent};
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::term::ClipboardType;
use alacritty_terminal::vte::ansi::Rgb;
use std::sync::{Arc, Mutex, MutexGuard};

/// A colour query that can only be answered once the `Term` palette is visible.
pub(crate) struct PendingColor {
    pub(crate) index: usize,
    /// Length of `Outbox::responses` when the query arrived: where the answer belongs.
    pub(crate) offset: usize,
    pub(crate) format: Arc<dyn Fn(Rgb) -> String + Sync + Send + 'static>,
}

/// Everything the engine produced that the host must act upon.
pub(crate) struct Outbox {
    pub(crate) events: Vec<TerminalEvent>,
    pub(crate) responses: Vec<u8>,
    pub(crate) pending_colors: Vec<PendingColor>,
    /// Current text-area geometry, used to answer `CSI 14 t` / `CSI 18 t`.
    pub(crate) window: WindowSize,
}

/// Listener handed to `Term`; it shares one outbox with the facade.
#[derive(Clone)]
pub(crate) struct EventProxy {
    outbox: Arc<Mutex<Outbox>>,
    clipboard: ClipboardPolicy,
}

impl EventProxy {
    pub(crate) fn new(
        window: WindowSize,
        clipboard: ClipboardPolicy,
    ) -> (EventProxy, Arc<Mutex<Outbox>>) {
        let outbox = Arc::new(Mutex::new(Outbox {
            events: Vec::new(),
            responses: Vec::new(),
            pending_colors: Vec::new(),
            window,
        }));
        (
            EventProxy {
                outbox: Arc::clone(&outbox),
                clipboard,
            },
            outbox,
        )
    }
}

/// Lock the outbox, recovering from poisoning (the data is plain buffers).
pub(crate) fn lock(outbox: &Mutex<Outbox>) -> MutexGuard<'_, Outbox> {
    outbox
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        let mut out = lock(&self.outbox);
        match event {
            Event::Title(t) => out.events.push(TerminalEvent::TitleChanged(t)),
            Event::ResetTitle => out.events.push(TerminalEvent::TitleReset),
            Event::Bell => out.events.push(TerminalEvent::Bell),
            Event::ClipboardStore(ClipboardType::Clipboard, text) => {
                if self.clipboard != ClipboardPolicy::Disabled {
                    out.events.push(TerminalEvent::ClipboardStore(text));
                }
            }
            Event::PtyWrite(s) => out.responses.extend_from_slice(s.as_bytes()),
            Event::ColorRequest(index, format) => {
                let offset = out.responses.len();
                out.pending_colors.push(PendingColor {
                    index,
                    offset,
                    format,
                });
            }
            Event::TextAreaSizeRequest(format) => {
                let reply = format(out.window);
                out.responses.extend_from_slice(reply.as_bytes());
            }
            // Clipboard reads are never answered (it would leak the clipboard to the PTY);
            // the remaining events carry nothing the facade needs.
            _ => {}
        }
    }
}
