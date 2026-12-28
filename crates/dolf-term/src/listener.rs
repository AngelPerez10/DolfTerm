//! `EventListener` bridging alacritty events into an outbox the facade drains.
use crate::osc_guard::{ProgressReport, ShellReport};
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

/// Worst-case size of a formatted colour reply (`ESC ] 4 ; 255 ; rgb:ffff/ffff/ffff ESC \`, 28
/// bytes, rounded up). It is reserved from the response budget when the query arrives so the
/// pending-query queue is bounded by the same cap as the replies themselves.
pub(crate) const COLOR_REPLY_RESERVE: usize = 32;

/// Everything the engine produced that the host must act upon.
///
/// Notifications are collapsed as they arrive, so a flood of BELs, titles or OSC 52 copies
/// between two `take_events` calls holds constant memory: at most one bell, the final title
/// state, the latest clipboard text and the progress and shell reports coalesced into one each.
pub(crate) struct Outbox {
    /// A BEL arrived since the last `take_events`.
    pub(crate) bell: bool,
    /// Final title state since the last `take_events`: a `TitleChanged` or a `TitleReset`.
    pub(crate) title: Option<TerminalEvent>,
    /// Latest OSC 52 copy since the last `take_events`.
    pub(crate) clipboard: Option<String>,
    /// OSC 9;4 progress since the last `take_events`, coalesced.
    pub(crate) progress: Option<ProgressReport>,
    /// What the shell reported since the last `take_events`, coalesced.
    pub(crate) shell: Option<ShellReport>,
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

    /// Drain the collapsed notifications: title state first, then bell, clipboard, progress and
    /// shell.
    pub(crate) fn take_events(&mut self) -> Vec<TerminalEvent> {
        let mut events: Vec<TerminalEvent> = self.title.take().into_iter().collect();
        if std::mem::take(&mut self.bell) {
            events.push(TerminalEvent::Bell);
        }
        if let Some(text) = self.clipboard.take() {
            events.push(TerminalEvent::ClipboardStore(text));
        }
        if let Some(progress) = self.progress.take() {
            events.push(TerminalEvent::Progress(progress));
        }
        events.extend(self.shell.take().map(TerminalEvent::Shell));
        events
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
            bell: false,
            title: None,
            clipboard: None,
            progress: None,
            shell: None,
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
            Event::Title(t) => out.title = Some(TerminalEvent::TitleChanged(sanitize_title(&t))),
            Event::ResetTitle => out.title = Some(TerminalEvent::TitleReset),
            Event::Bell => out.bell = true,
            Event::ClipboardStore(ClipboardType::Clipboard, text) => {
                if self.clipboard != ClipboardPolicy::Disabled {
                    out.clipboard = Some(text);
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
