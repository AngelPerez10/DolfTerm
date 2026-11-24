//! `EventListener` bridging alacritty events into an outbox the facade drains.
use crate::sanitize::sanitize_title;
use crate::terminal::{ClipboardPolicy, MAX_RESPONSE_BYTES_PER_ADVANCE, TerminalEvent};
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

/// Worst-case size of a formatted colour reply (`ESC ] 4 ; 255 ; rgb:ffff/ffff/ffff ESC \`, 27
/// bytes, rounded up). It is reserved from the response budget when the query arrives so the
/// pending-query queue is bounded by the same cap as the replies themselves.
pub(crate) const COLOR_REPLY_RESERVE: usize = 32;

/// Everything the engine produced that the host must act upon.
pub(crate) struct Outbox {
    pub(crate) events: Vec<TerminalEvent>,
    pub(crate) responses: Vec<u8>,
    pub(crate) pending_colors: Vec<PendingColor>,
    /// Current text-area geometry, used to answer `CSI 14 t` / `CSI 18 t`.
    pub(crate) window: WindowSize,
    /// Response bytes still allowed during the current `advance` / flush.
    pub(crate) budget: usize,
}

impl Outbox {
    /// Start a new `advance`: the response budget is replenished.
    pub(crate) fn begin_advance(&mut self) {
        self.budget = MAX_RESPONSE_BYTES_PER_ADVANCE;
    }

    /// Queue a whole reply for the PTY, or drop it if it does not fit in the budget.
    fn push_reply(&mut self, reply: &[u8]) {
        if reply.len() <= self.budget {
            self.budget -= reply.len();
            self.responses.extend_from_slice(reply);
        }
    }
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
            budget: MAX_RESPONSE_BYTES_PER_ADVANCE,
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
            Event::Title(t) => out
                .events
                .push(TerminalEvent::TitleChanged(sanitize_title(&t))),
            Event::ResetTitle => out.events.push(TerminalEvent::TitleReset),
            Event::Bell => out.events.push(TerminalEvent::Bell),
            Event::ClipboardStore(ClipboardType::Clipboard, text) => {
                if self.clipboard != ClipboardPolicy::Disabled {
                    out.events.push(TerminalEvent::ClipboardStore(text));
                }
            }
            Event::PtyWrite(s) => out.push_reply(s.as_bytes()),
            Event::ColorRequest(index, format) => {
                if out.budget >= COLOR_REPLY_RESERVE {
                    out.budget -= COLOR_REPLY_RESERVE;
                    let offset = out.responses.len();
                    out.pending_colors.push(PendingColor {
                        index,
                        offset,
                        format,
                    });
                }
            }
            Event::TextAreaSizeRequest(format) => {
                let reply = format(out.window);
                out.push_reply(reply.as_bytes());
            }
            // Clipboard reads are never answered (it would leak the clipboard to the PTY);
            // the remaining events carry nothing the facade needs.
            _ => {}
        }
    }
}
