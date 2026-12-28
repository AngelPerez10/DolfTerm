//! The events waiting for delivery, and characters that come in two halves.

use super::WindowEvent;
use crate::access::MAX_REQUESTS;

/// Events queued by the window procedure until the app takes them.
#[derive(Debug, Default)]
pub(crate) struct EventQueue {
    events: std::collections::VecDeque<WindowEvent>,
}

impl EventQueue {
    /// Queues `event`. Several undelivered wakes reach the app as one, and a `Resized`,
    /// `MouseMove` or `ImeComposition` that follows another of its kind replaces it (only the
    /// latest matters). While a dialog is open the app takes nothing, and a client that goes on
    /// asking is refused here too (S31).
    pub(crate) fn push(&mut self, event: WindowEvent) {
        let is_request = |event: &WindowEvent| matches!(event, WindowEvent::Access(_));
        if is_request(&event)
            && self.events.iter().filter(|e| is_request(e)).count() >= MAX_REQUESTS
        {
            return;
        }
        if event == WindowEvent::Wake && self.events.contains(&WindowEvent::Wake) {
            return;
        }
        if let Some(last) = self.events.back_mut() {
            let replaces = matches!(
                (&event, &*last),
                (WindowEvent::Resized { .. }, WindowEvent::Resized { .. })
                    | (WindowEvent::MouseMove { .. }, WindowEvent::MouseMove { .. })
                    | (
                        WindowEvent::ImeComposition { .. },
                        WindowEvent::ImeComposition { .. }
                    )
            );
            if replaces {
                *last = event;
                return;
            }
        }
        self.events.push_back(event);
    }

    pub(crate) fn pop(&mut self) -> Option<WindowEvent> {
        self.events.pop_front()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.events.clear();
    }
}

/// Combines UTF-16 code units from consecutive `WM_CHAR` messages into characters.
#[derive(Debug, Default)]
pub(crate) struct Utf16Decoder {
    high: Option<u16>,
}

impl Utf16Decoder {
    /// Feeds one code unit; returns a character once one is complete. Unpaired surrogates are
    /// dropped (a high surrogate followed by a non-surrogate yields only the latter).
    pub(crate) fn push(&mut self, unit: u16) -> Option<char> {
        match unit {
            0xD800..=0xDBFF => {
                self.high = Some(unit);
                None
            }
            0xDC00..=0xDFFF => {
                let high = self.high.take()?;
                char::decode_utf16([high, unit]).next()?.ok()
            }
            _ => {
                self.high = None;
                char::from_u32(u32::from(unit))
            }
        }
    }
}
