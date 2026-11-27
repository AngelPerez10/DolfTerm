//! The input wiring of the window app: keys and text (VT or win32-input-mode, chosen per event),
//! shortcuts, the IME composition, the pointer (selection, mouse reports, wheel), copy and
//! paste, and the focus. All of it acts on the active tab.

use std::time::Instant;

use dolf_session::SessionError;
use dolf_term::{
    InputModes, KeyEvent, Modifiers, Scroll, Side, Win32Key, encode_focus, encode_mouse,
    encode_paste, encode_win32_key,
};
use dolf_ui::{
    CellHit, Command, Composition, KeyTranslator, PastePlan, PointerAction, PointerContext,
    Win32KeyTranslator, cell_at, pane_chord, plan_paste, shortcut, tab_chord,
};
use dolf_window::{KeyInput, Window, WindowEvent, wheel_scroll_lines};
use tracing::{debug, info};

use super::agents::InputKind;
use super::chrome::Chrome;
use super::tabs::Tabs;
use super::{Terminal, merge, with_session};
use crate::host::{
    ClipboardRead, chrome_click_accepted, clears_selection_after_copy, right_click_accepted,
};
use dolf_window::Control;

/// Keys typed before the session runs are kept, up to this many.
const MAX_PENDING_KEYS: usize = 4096;
/// Title of the paste dialogs.
const PASTE_TITLE: &str = "Paste";
/// Body of the paste notice when the text exceeds `MAX_PASTE_BYTES`.
const PASTE_TOO_LARGE: &str = "The clipboard text is too large to paste (limit 4 MiB).";

/// The body of the paste confirmation (security rule S8). `lines` of 0 or 1 is a single line
/// that ends with a line break.
fn confirm_body(lines: usize, preview: &str) -> String {
    if lines <= 1 {
        format!(
            "Paste this line? It ends with a line break, so it runs as soon as it is pasted.\n\n{preview}"
        )
    } else {
        format!(
            "Paste {lines} lines? Each one runs as a command as soon as it is pasted.\n\n{preview}"
        )
    }
}

/// The plan for pasting `text` and the bytes the paste writes, both from the same `modes`
/// (security rule S8): what is confirmed, or needs no confirmation because it is bracketed, is
/// exactly what is sent. The bytes are empty unless the plan is `Send` or `Confirm`.
fn prepare_paste(text: &str, modes: InputModes) -> (PastePlan, Vec<u8>) {
    let plan = plan_paste(text, modes.bracketed_paste);
    let bytes = match plan {
        PastePlan::Send | PastePlan::Confirm { .. } => encode_paste(text, modes),
        PastePlan::TooLarge { .. } | PastePlan::Nothing => Vec::new(),
    };
    (plan, bytes)
}

/// What a keyboard event sends to the session, in the keyboard mode of that event.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Encoded {
    /// Key events, encoded by the session with the terminal's input modes.
    Vt(Vec<KeyEvent>),
    /// win32-input-mode key records.
    Win32(Vec<Win32Key>),
}

/// A keyboard event that may send keys (shortcuts are handled before).
#[derive(Debug, Clone, Copy)]
pub(super) enum KeyboardEvent<'a> {
    Down(&'a KeyInput),
    Up(&'a KeyInput),
    Text(char),
    /// Text the IME confirmed; it takes the text path of the mode, as if typed.
    Commit(&'a str),
}

/// Both key translators and the keyboard mode of the last event.
///
/// The mode is the terminal's `win32_input_mode()` at each event (only the session's output
/// changes it, security rule S12); when it changes, both translators are reset so that no
/// pending swallow of one mode applies to the other.
#[derive(Debug, Default)]
pub(super) struct Keyboard {
    vt: KeyTranslator,
    win32: Win32KeyTranslator,
    win32_mode: bool,
}

impl Keyboard {
    /// Translates `event` with the translator of the mode `win32`.
    pub(super) fn translate(&mut self, win32: bool, event: KeyboardEvent<'_>) -> Encoded {
        self.set_mode(win32);
        if win32 {
            let t = &mut self.win32;
            Encoded::Win32(match event {
                KeyboardEvent::Down(k) => t.on_key_down(k),
                KeyboardEvent::Up(k) => t.on_key_up(k),
                KeyboardEvent::Text(ch) => t.on_text(ch),
                KeyboardEvent::Commit(text) => {
                    // Committed text is never the character of a key-down already sent, so a
                    // pending drop must not swallow it.
                    t.reset();
                    text.chars().flat_map(|ch| t.on_text(ch)).collect()
                }
            })
        } else {
            let t = &mut self.vt;
            Encoded::Vt(match event {
                KeyboardEvent::Down(k) => t.on_key(k).into_iter().collect(),
                // The VT encodings have no key releases.
                KeyboardEvent::Up(_) => Vec::new(),
                KeyboardEvent::Text(ch) => t.on_text(ch).into_iter().collect(),
                KeyboardEvent::Commit(text) => {
                    t.reset();
                    text.chars().filter_map(|ch| t.on_text(ch)).collect()
                }
            })
        }
    }

    /// Follows the terminal's keyboard mode, resetting both translators when it changes.
    pub(super) fn set_mode(&mut self, win32: bool) {
        if win32 != self.win32_mode {
            info!(win32, "keyboard mode changed");
            self.win32_mode = win32;
            self.vt.reset();
            self.win32.reset();
        }
    }

    /// The current key-down ran a shortcut: neither translator sends its character.
    pub(super) fn consumed(&mut self) {
        self.vt.consumed();
        self.win32.consumed();
    }

    /// Clears what both translators keep pending (on focus loss).
    pub(super) fn reset(&mut self) {
        self.vt.reset();
        self.win32.reset();
    }
}

/// Whether sending `records` first clears the selection and returns to the live screen, as a
/// typed key does: only a key-down that is not a lone modifier or lock key (pressing Ctrl and
/// Shift before Ctrl+Shift+C must keep the selection to copy).
fn snaps_to_input(records: &[Win32Key]) -> bool {
    records.iter().any(|r| {
        r.down
            && !matches!(
                r.vk,
                // SHIFT, CONTROL, MENU, PAUSE, CAPITAL, LWIN, RWIN, NUMLOCK, SCROLL and the
                // left/right SHIFT, CONTROL and MENU keys.
                0x10..=0x14 | 0x5B | 0x5C | 0x90 | 0x91 | 0xA0..=0xA5
            )
    })
}

/// Marks the current key-down as consumed in the keyboard of the active tab of `tabs`. A
/// shortcut calls it before and after its command: a tab command may activate another tab,
/// whose keyboard then gets the shortcut's `WM_CHAR` (0x14 for Ctrl+Shift+T).
pub(super) fn consume_active(tabs: &mut Tabs) {
    if let Some(tab) = tabs.focused_pane_mut() {
        tab.keyboard.consumed();
    }
}

impl Terminal {
    /// The terminal's keyboard mode and whether it has a selection; VT without a session.
    fn keyboard_state(&self) -> (bool, bool) {
        self.with_terminal(|t| (t.win32_input_mode(), t.has_selection()))
            .unwrap_or((false, false))
    }

    /// Translates `event` with the active tab's keyboard; nothing without a tab.
    fn translate(&mut self, win32: bool, event: KeyboardEvent<'_>) -> Encoded {
        match self.tabs.focused_pane_mut() {
            Some(tab) => tab.keyboard.translate(win32, event),
            None => Encoded::Vt(Vec::new()),
        }
    }

    /// Marks the current key-down as consumed in the active tab's keyboard.
    fn consume_key(&mut self) {
        consume_active(&mut self.tabs);
    }

    /// A key-down: a shortcut runs first, in both keyboard modes; any other key goes to the
    /// session.
    pub(super) fn on_key(&mut self, window: &Window, key: &KeyInput) -> Control {
        if !self.terminal_active() {
            return self.on_view_key(window, key);
        }
        if self.view_keys.terminal_down(key) {
            // A key held since a view (Enter that opened this terminal, Esc that went back to
            // it, Ctrl of a Ctrl+Tab): its auto-repeat, and the repeat's character, never reach
            // the shell.
            self.consume_key();
            return self.pending_frame();
        }
        let typed = self.metrics.is_some().then(Instant::now);
        let (win32, selected) = self.keyboard_state();
        if let Some(tab) = self.tabs.focused_pane_mut() {
            tab.keyboard.set_mode(win32);
        }
        let panes = self.tabs.active().map_or(1, |tab| tab.panes().len());
        if let Some(command) = shortcut(key, selected, panes) {
            self.consume_key();
            let control = self.run_command(window, command);
            // A tab command may have activated another tab, which gets the key's `WM_CHAR`.
            self.consume_key();
            return control;
        }
        if chord_consumed(key, panes) {
            // An auto-repeated tab or pane shortcut does nothing (S19) but never reaches the
            // PTY.
            self.consume_key();
            return self.pending_frame();
        }
        self.note_input(InputKind::Key);
        let encoded = self.translate(win32, KeyboardEvent::Down(key));
        self.send_encoded(encoded, typed);
        self.pending_frame()
    }

    /// A key-up: sent only in win32-input-mode.
    pub(super) fn on_key_up(&mut self, key: &KeyInput) -> Control {
        if self.view_key_up(key) {
            return self.pending_frame();
        }
        let (win32, _) = self.keyboard_state();
        let encoded = self.translate(win32, KeyboardEvent::Up(key));
        self.send_encoded(encoded, None);
        self.pending_frame()
    }

    /// A character from the window.
    pub(super) fn on_text(&mut self, ch: char) -> Control {
        if !self.terminal_active() {
            // Text typed in a view goes nowhere (the prompt is not editable yet, E8).
            return self.pending_frame();
        }
        let typed = self.metrics.is_some().then(Instant::now);
        self.note_input(InputKind::Key);
        let (win32, _) = self.keyboard_state();
        let encoded = self.translate(win32, KeyboardEvent::Text(ch));
        self.send_encoded(encoded, typed);
        self.pending_frame()
    }

    /// The IME's provisional text changed: it is drawn at the cursor, never sent (S13).
    pub(super) fn on_ime_composition(&mut self, text: String, cursor: usize) -> Control {
        if !self.terminal_active() {
            // A view shows no composition and sends none.
            return self.pending_frame();
        }
        if text.is_empty() {
            return self.end_composition();
        }
        if self
            .tabs
            .focused_pane()
            .is_some_and(|t| t.composition.is_none())
        {
            // Composing is typing: draw it at the live cursor, not over scrolled-back history.
            self.snap_to_input();
        }
        let Some(tab) = self.tabs.focused_pane_mut() else {
            return Control::Idle;
        };
        tab.composition = Some(Composition { text, cursor });
        self.ime_area_due = true;
        self.refresh()
    }

    /// The IME confirmed `text`: it goes to the session by the text path of the current mode,
    /// and the provisional text is gone.
    pub(super) fn on_ime_commit(&mut self, text: &str) -> Control {
        if !self.terminal_active() {
            return self.pending_frame();
        }
        let typed = self.metrics.is_some().then(Instant::now);
        self.note_input(InputKind::Key);
        let composing = self.clear_composition();
        let (win32, _) = self.keyboard_state();
        let encoded = self.translate(win32, KeyboardEvent::Commit(text));
        self.send_encoded(encoded, typed);
        if composing {
            self.refresh()
        } else {
            self.pending_frame()
        }
    }

    /// The composition ended or was cancelled: the provisional text is removed.
    pub(super) fn end_composition(&mut self) -> Control {
        if self.clear_composition() {
            self.refresh()
        } else {
            self.pending_frame()
        }
    }

    /// Forgets the active tab's composition; `true` if there was one (the frame must be
    /// rendered again).
    pub(super) fn clear_composition(&mut self) -> bool {
        self.ime_anchor = None;
        self.ime_area_due = false;
        self.tabs
            .focused_pane_mut()
            .is_some_and(|tab| tab.composition.take().is_some())
    }

    /// Sends what a keyboard event produced.
    fn send_encoded(&mut self, encoded: Encoded, typed: Option<Instant>) {
        match encoded {
            Encoded::Vt(keys) => {
                for key in keys {
                    if !self.send_key(key, typed) {
                        break;
                    }
                }
            }
            Encoded::Win32(records) => self.send_records(&records, typed),
        }
    }

    /// Writes win32-input-mode key records (`encode_win32_key`) to the session.
    fn send_records(&mut self, records: &[Win32Key], typed: Option<Instant>) {
        if records.is_empty() {
            return;
        }
        // A lone modifier echoes nothing, so only keys that reach the application are timed.
        let input = snaps_to_input(records);
        if input {
            self.snap_to_input();
        }
        let bytes: Vec<u8> = records.iter().flat_map(encode_win32_key).collect();
        match with_session(&self.shared, self.session(), |s| s.write(bytes)) {
            Some(Ok(())) => {
                if let (true, Some(metrics), Some(at)) = (input, self.metrics.as_mut(), typed) {
                    metrics.on_key(at);
                }
            }
            Some(Err(SessionError::InputBackpressure)) => {
                debug!(records = records.len(), "input queue full; keys dropped");
            }
            Some(Err(err)) => debug!(error = %err, "keys not sent"),
            None => debug!("keys dropped: no session"),
        }
    }

    /// Sends `key` to the active tab's session (or keeps it until the session starts). A key
    /// typed at `typed` and sent at once is timed for `--metrics-dir`. A key for the session
    /// first clears the selection and brings the view back to the live screen. `false` if the
    /// key was dropped.
    pub(super) fn send_key(&mut self, key: KeyEvent, typed: Option<Instant>) -> bool {
        let Some(tab) = self.tabs.focused_pane_mut() else {
            return false;
        };
        if tab.session.is_none() {
            if tab.pending_keys.len() < MAX_PENDING_KEYS {
                tab.pending_keys.push(key);
                return true;
            }
            debug!("key dropped: the session has not started yet");
            return false;
        }
        self.snap_to_input();
        match with_session(&self.shared, self.session(), |s| s.send_key(&key)) {
            Some(Err(SessionError::InputBackpressure)) => {
                debug!("input queue full; key dropped");
                false
            }
            Some(Err(err @ SessionError::Spawn(_))) => {
                debug!(error = %err, "key not sent");
                false
            }
            Some(Ok(())) => {
                if let (Some(metrics), Some(at)) = (self.metrics.as_mut(), typed) {
                    metrics.on_key(at);
                }
                true
            }
            Some(Err(SessionError::Closed)) | None => false,
        }
    }

    /// Before input reaches the application (a key or a paste): clears the selection and
    /// scrolls the view back to the live screen, redrawing if either was visible.
    fn snap_to_input(&mut self) {
        let changed = self.with_terminal(|t| {
            let shown = t.has_selection() || t.display_offset() != 0;
            t.clear_selection();
            if t.display_offset() != 0 {
                t.scroll(Scroll::Bottom);
            }
            shown
        });
        if changed == Some(true) {
            self.refresh();
        }
    }

    /// Writes bytes the terminal produced for the application (mouse or focus reports).
    fn write_report(&self, bytes: Vec<u8>) {
        if let Some(Err(err)) = with_session(&self.shared, self.session(), |s| s.write(bytes)) {
            debug!(error = %err, "report not sent");
        }
    }

    /// Runs a keyboard shortcut.
    fn run_command(&mut self, window: &Window, command: Command) -> Control {
        match command {
            Command::Copy => self.copy(window, true),
            Command::Paste => self.paste(window),
            Command::Scroll(scroll) => {
                if self.with_terminal(|t| t.scroll(scroll)).is_some() {
                    self.refresh()
                } else {
                    Control::Idle
                }
            }
            Command::NewTab
            | Command::CloseTab
            | Command::NextTab
            | Command::PrevTab
            | Command::SplitAuto
            | Command::SplitDown
            | Command::SplitRight
            | Command::FocusPane(_) => self.run_tab_command(window, command),
        }
    }

    /// Copies the selection to the clipboard. An explicit copy (a shortcut or a right-click)
    /// that reached the clipboard, or whose selection holds no text, also clears the selection;
    /// copy-on-select (`explicit == false`) and a failed copy keep it highlighted.
    fn copy(&mut self, window: &Window, explicit: bool) -> Control {
        let text = self
            .with_terminal(|t| {
                if t.has_selection() {
                    t.selection_text()
                } else {
                    None
                }
            })
            .flatten();
        let Some(text) = text else {
            debug!("nothing selected to copy");
            return Control::Idle;
        };
        let copied = !text.is_empty() && self.host.write_clipboard(window, &text);
        debug!(len = text.len(), copied, "selection copied");
        if clears_selection_after_copy(explicit, text.is_empty(), copied)
            && self
                .with_terminal(dolf_term::Terminal::clear_selection)
                .is_some()
        {
            return self.refresh();
        }
        Control::Idle
    }

    /// Pastes the clipboard text (security rule S8): a text with a line break that the
    /// application would not receive as a bracketed paste is confirmed first, and one over
    /// `MAX_PASTE_BYTES` is refused with a notice.
    fn paste(&mut self, window: &Window) -> Control {
        if self.session().is_none() {
            debug!("paste ignored: the session has not started yet");
            return Control::Idle;
        }
        let text = match self.host.read_clipboard(window) {
            ClipboardRead::Text(text) => text,
            ClipboardRead::Empty => {
                debug!("nothing to paste: the clipboard has no text");
                return Control::Idle;
            }
            ClipboardRead::TooLarge => {
                debug!("paste refused: the clipboard text is too large");
                self.host.notify(window, PASTE_TITLE, PASTE_TOO_LARGE);
                return Control::Idle;
            }
            ClipboardRead::Unavailable => {
                debug!("nothing pasted: the clipboard is unavailable");
                return Control::Idle;
            }
        };
        // One read of the modes: the plan (confirm or not) and the bytes come from it, so an
        // application that turns bracketed paste off meanwhile cannot get an unconfirmed
        // multi-line paste.
        let modes = self.with_terminal(|t| t.input_modes()).unwrap_or_default();
        let (plan, bytes) = prepare_paste(&text, modes);
        match plan {
            PastePlan::Send => self.send_paste(bytes),
            PastePlan::Confirm { lines, preview } => {
                let body = confirm_body(lines, &preview);
                if self.host.confirm(window, PASTE_TITLE, &body) {
                    self.send_paste(bytes)
                } else {
                    debug!(lines, "paste cancelled");
                    Control::Idle
                }
            }
            PastePlan::TooLarge { bytes } => {
                debug!(bytes, "paste refused: too large");
                self.host.notify(window, PASTE_TITLE, PASTE_TOO_LARGE);
                Control::Idle
            }
            PastePlan::Nothing => {
                debug!(len = text.len(), "nothing to paste after sanitizing");
                Control::Idle
            }
        }
    }

    /// Writes an encoded paste (from [`prepare_paste`]) after returning to the live screen.
    fn send_paste(&mut self, bytes: Vec<u8>) -> Control {
        self.note_input(InputKind::Paste);
        self.snap_to_input();
        let len = bytes.len();
        match with_session(&self.shared, self.session(), |s| s.write(bytes)) {
            Some(Ok(())) => debug!(len, "pasted"),
            Some(Err(err)) => debug!(error = %err, len, "paste not sent"),
            None => {}
        }
        self.pending_frame()
    }

    /// What the pointer controller needs to know about the terminal now.
    fn pointer_context(&self) -> PointerContext {
        let (modes, has_selection) = self
            .with_terminal(|t| (t.mouse_modes(), t.has_selection()))
            .unwrap_or_default();
        PointerContext {
            modes,
            has_selection,
            rows: self.grid().rows,
        }
    }

    /// The active tab's grid.
    fn grid(&self) -> dolf_term::GridSize {
        self.tabs
            .focused_pane()
            .map_or(self.spawn_grid, |tab| tab.screen.grid())
    }

    /// The cell under the client point (`x`, `y`).
    fn hit(&self, x: i32, y: i32) -> CellHit {
        match self.metrics() {
            Some(cell) => cell_at((x, y), cell, self.terminal_origin(), self.grid()),
            None => CellHit {
                row: 0,
                col: 0,
                side: Side::Left,
            },
        }
    }

    /// Handles a mouse button, move or wheel event: the chrome decides whether it goes to the
    /// active tab's terminal (see `chrome`), redraws or carries out a click.
    pub(super) fn on_pointer(&mut self, window: &Window, event: &WindowEvent) -> Control {
        let (WindowEvent::MouseDown { x, y, .. }
        | WindowEvent::MouseUp { x, y, .. }
        | WindowEvent::MouseMove { x, y, .. }
        | WindowEvent::Wheel { x, y, .. }) = *event
        else {
            return Control::Idle;
        };
        let in_pane = self.chrome.in_pane(x, y);
        // The element under the pointer matters only to the chrome: outside the pane and with
        // no terminal drag.
        let hit = if in_pane || self.chrome.terminal_held() {
            None
        } else {
            let state = self.chrome_state();
            self.chrome.hit_at(&state, x, y)
        };
        let routed = match *event {
            WindowEvent::MouseDown { button, .. } => self.chrome.on_down(button, in_pane, hit),
            WindowEvent::MouseUp { button, .. } => self.chrome.on_up(button, in_pane, hit),
            WindowEvent::MouseMove { .. } => self.chrome.on_move(in_pane, hit),
            _ => Chrome::on_wheel(in_pane),
        };
        let mut control = if routed.redraw {
            self.redraw()
        } else {
            Control::Idle
        };
        if let Some(action) = routed.action {
            // Security rule S20: only a click posted to a background window arrives without
            // the focus.
            if chrome_click_accepted(self.focused) {
                control = merge(control, self.run_chrome_action(window, action));
            } else {
                debug!("chrome click ignored: window not focused");
            }
        }
        if routed.terminal {
            // The pane's pointer goes to the active tab: its terminal, or its view.
            let pane = if self.terminal_active() {
                self.terminal_pointer(window, event)
            } else {
                self.view_pointer(window, event)
            };
            control = merge(control, pane);
        } else if matches!(event, WindowEvent::MouseMove { .. }) && self.view_pointer_left() {
            // Off the view onto the chrome: the view's hover ends.
            control = merge(control, self.redraw());
        }
        merge(control, self.pending_frame())
    }

    /// A pointer event of the active tab's terminal.
    fn terminal_pointer(&mut self, window: &Window, event: &WindowEvent) -> Control {
        let ctx = self.pointer_context();
        let at = match *event {
            WindowEvent::MouseDown { x, y, .. }
            | WindowEvent::MouseUp { x, y, .. }
            | WindowEvent::MouseMove { x, y, .. }
            | WindowEvent::Wheel { x, y, .. } => self.hit(x, y),
            _ => return Control::Idle,
        };
        let Some(tab) = self.tabs.focused_pane_mut() else {
            return Control::Idle;
        };
        let pointer = &mut tab.pointer;
        let actions = match *event {
            WindowEvent::MouseDown {
                button,
                mods,
                clicks,
                ..
            } => pointer.on_down(button, at, mods, clicks, &ctx),
            WindowEvent::MouseUp { button, mods, .. } => pointer.on_up(button, at, mods, &ctx),
            WindowEvent::MouseMove { mods, buttons, .. } => {
                pointer.on_move(at, mods, buttons, &ctx)
            }
            WindowEvent::Wheel { mods, delta, .. } => {
                // Read on every wheel event, so a change of the Windows setting applies at once.
                pointer.set_wheel(wheel_scroll_lines());
                pointer.on_wheel(delta, at, mods, &ctx)
            }
            _ => Vec::new(),
        };
        self.apply_pointer(window, actions)
    }

    pub(super) fn apply_pointer(
        &mut self,
        window: &Window,
        actions: Vec<PointerAction>,
    ) -> Control {
        let mut changed = false;
        let mut control = Control::Idle;
        for action in actions {
            match action {
                PointerAction::StartSelection {
                    row,
                    col,
                    side,
                    kind,
                } => {
                    changed |= self
                        .with_terminal(|t| {
                            let at = t.viewport_point(row, col);
                            t.start_selection(at, side, kind);
                        })
                        .is_some();
                }
                PointerAction::ExtendSelection { row, col, side } => {
                    changed |= self
                        .with_terminal(|t| {
                            let to = t.viewport_point(row, col);
                            t.update_selection(to, side);
                        })
                        .is_some();
                }
                // Copy-on-select: the selection stays highlighted.
                PointerAction::FinishSelection => {
                    control = merge(control, self.copy(window, false));
                }
                PointerAction::ClearSelection => {
                    changed |= self
                        .with_terminal(dolf_term::Terminal::clear_selection)
                        .is_some();
                }
                // Security rule S11: a real click on an inactive window activates it first, so
                // only a click posted to a background window arrives without the focus.
                PointerAction::CopyOrPaste if !right_click_accepted(self.focused) => {
                    debug!("right-click copy or paste ignored: window not focused");
                }
                PointerAction::CopyOrPaste => {
                    let selected = self.with_terminal(|t| t.has_selection()).unwrap_or(false);
                    let done = if selected {
                        self.copy(window, true)
                    } else {
                        self.paste(window)
                    };
                    control = merge(control, done);
                }
                PointerAction::Report(report) => {
                    let bytes = self
                        .with_terminal(|t| encode_mouse(&report, t.mouse_modes()))
                        .flatten();
                    if let Some(bytes) = bytes {
                        // The application redraws on a report: that is not the agent working.
                        self.note_input(InputKind::Pointer);
                        self.write_report(bytes);
                    }
                }
                PointerAction::Scroll(scroll) => {
                    changed |= self.with_terminal(|t| t.scroll(scroll)).is_some();
                }
                PointerAction::Keys { key, count } => {
                    let key = KeyEvent {
                        key,
                        mods: Modifiers::default(),
                        vk: 0,
                        scan: 0,
                    };
                    // The wheel on the alternate screen scrolls the application, which redraws.
                    self.note_input(InputKind::Pointer);
                    for _ in 0..count {
                        if !self.send_key(key, None) {
                            break;
                        }
                    }
                }
            }
        }
        if changed {
            control = merge(control, self.refresh());
        }
        merge(control, self.pending_frame())
    }

    pub(super) fn on_focus(&mut self, window: &Window, focused: bool) -> Control {
        self.focused = focused;
        // The application may redraw on a focus report: that output is not the agent working.
        self.note_input(InputKind::Focus);
        let mut control = Control::Idle;
        if !focused {
            if let Some(tab) = self.tabs.focused_pane_mut() {
                tab.keyboard.reset();
            }
            if self.clear_composition() {
                self.refresh();
            }
            // The buttons the application saw pressed are released before the focus-out report.
            let releases = match self.tabs.focused_pane_mut() {
                Some(tab) => tab.pointer.cancel(),
                None => Vec::new(),
            };
            control = self.apply_pointer(window, releases);
        }
        self.focus_report(focused);
        merge(control, self.redraw())
    }

    /// Sends the focused pane's application a focus-in (`focused`) or focus-out report, if it
    /// asked for them (mode 1004).
    pub(super) fn focus_report(&self, focused: bool) {
        let report = self
            .with_terminal(|t| encode_focus(focused, t.mouse_modes()))
            .flatten();
        if let Some(bytes) = report {
            self.write_report(bytes.to_vec());
        }
    }
}

/// Whether a key-down that is no shortcut ([`shortcut`] gave none) is still the UI's, so it never
/// reaches the shell: an auto-repeated tab chord or pane split chord, and an auto-repeated
/// `Alt+arrow` in a tab of `panes > 1` panes (with one pane, `Alt+arrows` belong to the shell).
fn chord_consumed(key: &KeyInput, panes: usize) -> bool {
    tab_chord(key).is_some()
        || pane_chord(key).is_some_and(|c| panes > 1 || !matches!(c, Command::FocusPane(_)))
}

#[cfg(test)]
mod paste_dialog_tests {
    use super::{confirm_body, prepare_paste};
    use dolf_term::InputModes;
    use dolf_ui::PastePlan;

    #[test]
    fn the_paste_is_encoded_with_the_modes_it_was_planned_with() {
        let bracketed = InputModes {
            bracketed_paste: true,
            ..InputModes::default()
        };
        let (plan, bytes) = prepare_paste("a\nb", bracketed);
        assert_eq!(plan, PastePlan::Send);
        assert_eq!(bytes, b"\x1b[200~a\rb\x1b[201~");
        // Without bracketed paste the same text is confirmed, and sends exactly what was shown.
        let (plan, bytes) = prepare_paste("a\nb", InputModes::default());
        assert!(
            matches!(plan, PastePlan::Confirm { lines: 2, .. }),
            "{plan:?}"
        );
        assert_eq!(bytes, b"a\rb");
        let (plan, bytes) = prepare_paste("\u{1b}", InputModes::default());
        assert_eq!(plan, PastePlan::Nothing);
        assert_eq!(bytes, b"");
    }

    #[test]
    fn a_single_line_is_never_called_zero_lines() {
        let single = "Paste this line? It ends with a line break, so it runs as soon as it is \
                      pasted.\n\ndir";
        assert_eq!(confirm_body(1, "dir"), single);
        assert_eq!(confirm_body(0, "dir"), single);
        assert_eq!(
            confirm_body(2, "a\nb"),
            "Paste 2 lines? Each one runs as a command as soon as it is pasted.\n\na\nb"
        );
    }
}

#[cfg(test)]
mod keyboard_tests {
    use super::super::tabs::Tabs;
    use super::{Encoded, Keyboard, KeyboardEvent, consume_active, snaps_to_input};
    use dolf_term::{ENHANCED_KEY, Key, KeyEvent, LEFT_CTRL_PRESSED, Modifiers, Win32Key};
    use dolf_window::{KeyInput, KeyMods};

    fn key(vk: u16, unicode: Option<char>, extended: bool) -> KeyInput {
        KeyInput {
            vk,
            scan: 0x1C,
            mods: KeyMods::default(),
            repeat: false,
            base_char: None,
            extended,
            control: 0,
            unicode,
        }
    }

    fn ctrl_a() -> KeyInput {
        KeyInput {
            vk: 0x41,
            scan: 0x1E,
            mods: KeyMods {
                ctrl: true,
                ..KeyMods::default()
            },
            repeat: false,
            base_char: Some('a'),
            extended: false,
            control: LEFT_CTRL_PRESSED,
            unicode: Some('\u{1}'),
        }
    }

    fn text(ch: char) -> KeyEvent {
        KeyEvent {
            key: Key::Char(ch),
            mods: Modifiers::default(),
            vk: 0,
            scan: 0,
        }
    }

    #[test]
    fn keyboard_mode_is_chosen_per_event() {
        let mut kb = Keyboard::default();
        // Keypad Enter (extended): a plain Enter outside win32-input-mode...
        let enter = key(0x0D, Some('\r'), true);
        let Encoded::Vt(keys) = kb.translate(false, KeyboardEvent::Down(&enter)) else {
            panic!("VT mode must use the VT translator");
        };
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].key, Key::Enter);
        // ...and a record with ENHANCED_KEY in it, decided by the mode of this event.
        let Encoded::Win32(records) = kb.translate(true, KeyboardEvent::Down(&enter)) else {
            panic!("win32 mode must use the win32 translator");
        };
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].vk, 0x0D);
        assert_eq!(records[0].unicode, u16::from(b'\r'));
        assert!(records[0].down);
        assert_ne!(records[0].control & ENHANCED_KEY, 0);
        assert_eq!(
            kb.translate(true, KeyboardEvent::Text('\r')),
            Encoded::Win32(Vec::new())
        );
        let Encoded::Win32(up) = kb.translate(true, KeyboardEvent::Up(&enter)) else {
            panic!("win32 key-up");
        };
        assert_eq!(up.len(), 1);
        assert!(!up[0].down);
        // Key-ups are not sent in VT mode.
        assert_eq!(
            kb.translate(false, KeyboardEvent::Up(&enter)),
            Encoded::Vt(Vec::new())
        );
    }

    #[test]
    fn a_mode_change_resets_both_translators() {
        let mut kb = Keyboard::default();
        // Ctrl+A in VT mode swallows the next character...
        let Encoded::Vt(keys) = kb.translate(false, KeyboardEvent::Down(&ctrl_a())) else {
            panic!("VT");
        };
        assert_eq!(keys.len(), 1);
        // ...unless the mode changed in between, which resets the pending swallow.
        let _ = kb.translate(true, KeyboardEvent::Text('x'));
        assert_eq!(
            kb.translate(false, KeyboardEvent::Text('b')),
            Encoded::Vt(vec![text('b')])
        );
        // Without a mode change the swallow stands.
        let _ = kb.translate(false, KeyboardEvent::Down(&ctrl_a()));
        assert_eq!(
            kb.translate(false, KeyboardEvent::Text('\u{1}')),
            Encoded::Vt(Vec::new())
        );
    }

    #[test]
    fn a_shortcut_is_consumed_in_both_translators() {
        let mut kb = Keyboard::default();
        kb.consumed();
        assert_eq!(
            kb.translate(false, KeyboardEvent::Text('\u{3}')),
            Encoded::Vt(Vec::new())
        );
        let mut kb = Keyboard::default();
        kb.consumed();
        assert_eq!(
            kb.translate(true, KeyboardEvent::Text('\u{3}')),
            Encoded::Win32(Vec::new())
        );
    }

    #[test]
    fn a_tab_shortcut_char_reaches_neither_tab() {
        let grid = dolf_term::GridSize::new(80, 24);
        for win32 in [false, true] {
            let mut tabs = Tabs::default();
            let _ = tabs.new_tab(grid);
            let _ = tabs.new_tab(grid);
            // Ctrl+Shift+T on the first tab: consumed there, then the command activates the
            // second tab, which gets the key's WM_CHAR 0x14.
            consume_active(&mut tabs);
            tabs.next();
            consume_active(&mut tabs);
            let tab = tabs.focused_pane_mut().unwrap();
            let sent = tab.keyboard.translate(win32, KeyboardEvent::Text('\u{14}'));
            let nothing = if win32 {
                Encoded::Win32(Vec::new())
            } else {
                Encoded::Vt(Vec::new())
            };
            assert_eq!(sent, nothing, "win32 = {win32}");
            // Without the second call, the new tab would send it.
            let mut fresh = Keyboard::default();
            assert_ne!(
                fresh.translate(win32, KeyboardEvent::Text('\u{14}')),
                nothing
            );
        }
    }

    #[test]
    fn ime_commit_goes_through_the_text_path() {
        let mut kb = Keyboard::default();
        assert_eq!(
            kb.translate(false, KeyboardEvent::Commit("é")),
            Encoded::Vt(vec![text('é')])
        );
        let Encoded::Win32(records) = kb.translate(true, KeyboardEvent::Commit("é")) else {
            panic!("win32");
        };
        let expected = |down| Win32Key {
            vk: 0,
            scan: 0,
            unicode: 0xE9,
            down,
            repeat: 1,
            control: 0,
        };
        assert_eq!(records, [expected(true), expected(false)]);
        // A commit right after a key that carried its character is still sent whole.
        let _ = kb.translate(true, KeyboardEvent::Down(&key(0x41, Some('a'), false)));
        let Encoded::Win32(records) = kb.translate(true, KeyboardEvent::Commit("é")) else {
            panic!("win32");
        };
        assert_eq!(records.len(), 2);
        let _ = kb.translate(false, KeyboardEvent::Down(&ctrl_a()));
        assert_eq!(
            kb.translate(false, KeyboardEvent::Commit("é")),
            Encoded::Vt(vec![text('é')])
        );
        // Every character of a longer commit is sent.
        let Encoded::Vt(keys) = kb.translate(false, KeyboardEvent::Commit("日本")) else {
            panic!("VT");
        };
        assert_eq!(keys, [text('日'), text('本')]);
    }

    #[test]
    fn single_pane_alt_arrows_reach_the_shell() {
        use dolf_ui::{Command, FocusDir, shortcut};
        let mut left = key(0x25, None, true);
        left.mods.alt = true;
        // One pane: Alt+Left is no shortcut and is not consumed, so it reaches the shell.
        assert_eq!(shortcut(&left, false, 1), None);
        assert!(!super::chord_consumed(&left, 1));
        // Two panes: it moves the focus, and its auto-repeat is consumed too.
        assert_eq!(
            shortcut(&left, false, 2),
            Some(Command::FocusPane(FocusDir::Left))
        );
        left.repeat = true;
        assert_eq!(shortcut(&left, false, 2), None);
        assert!(super::chord_consumed(&left, 2));
        // A split chord is consumed with any number of panes (Alt+Shift+D repeated).
        let mut split = key(0x44, None, false);
        split.mods.alt = true;
        split.mods.shift = true;
        split.repeat = true;
        assert!(super::chord_consumed(&split, 1));
        assert!(super::chord_consumed(&split, 8));
        // Ctrl+Shift+T repeated, as before.
        let mut tab = key(0x54, None, false);
        tab.mods.ctrl = true;
        tab.mods.shift = true;
        tab.repeat = true;
        assert!(super::chord_consumed(&tab, 1));
        assert!(!super::chord_consumed(&key(0x41, Some('a'), false), 2));
    }

    #[test]
    fn only_keys_that_type_return_to_the_live_screen() {
        let record = |vk, unicode, down| Win32Key {
            vk,
            scan: 0,
            unicode,
            down,
            repeat: 1,
            control: 0,
        };
        // Ctrl, Shift or Alt alone (for example before Ctrl+Shift+C) keep the selection.
        for vk in [0x10, 0x11, 0x12, 0xA0, 0xA3, 0x5B, 0x14] {
            assert!(!snaps_to_input(&[record(vk, 0, true)]), "{vk:#x}");
        }
        assert!(!snaps_to_input(&[record(0x41, 0x61, false)]), "a key-up");
        assert!(snaps_to_input(&[record(0x41, 0x61, true)]));
        assert!(snaps_to_input(&[record(0x26, 0, true)]), "an arrow");
        assert!(snaps_to_input(&[
            record(0, 0xE9, true),
            record(0, 0xE9, false)
        ]));
    }
}
