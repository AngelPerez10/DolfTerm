//! Detect submission without keeping the command or any part of the prompt.

use dolf_term::{
    Key, KeyEvent, LEFT_ALT_PRESSED, LEFT_CTRL_PRESSED, Modifiers, RIGHT_ALT_PRESSED,
    RIGHT_CTRL_PRESSED, SHIFT_PRESSED, Win32Key,
};
use dolf_ui::AGENTS;

use super::AgentTrack;

#[derive(Clone, Debug, Default)]
pub(super) struct Turn {
    draft: usize,
    launch: Option<usize>,
    /// It was given a task before in this run. From then on an Enter alone may be another one: it
    /// accepts a permission or repeats a prompt of the history.
    known: bool,
    pub(super) submitted: bool,
}

impl Turn {
    pub(super) fn detected(&mut self, agent: Option<usize>) {
        self.submitted = agent.is_some() && self.launch.take() == agent;
        self.known = self.submitted;
        self.draft = 0;
    }

    fn key(&mut self, key: Key, plain: bool) {
        match key {
            Key::Enter | Key::Char('\r' | '\n') if plain => {
                if std::mem::take(&mut self.draft) != 0 || self.known {
                    self.submitted = true;
                    self.known = true;
                }
            }
            Key::Escape | Key::Char('\u{3}' | '\u{15}' | '\u{1b}') => self.draft = 0,
            Key::Backspace | Key::Char('\u{8}') => self.draft = self.draft.saturating_sub(1),
            Key::Char(ch) if !ch.is_control() && !ch.is_whitespace() => {
                self.draft = self.draft.saturating_add(1);
            }
            _ => {}
        }
    }
}

impl AgentTrack {
    /// New session passed a non-empty prompt directly to this executable. The process
    /// snapshot still has to confirm that the requested agent actually started.
    pub(crate) fn launched_prompt(&mut self, name: &str) {
        self.turn.launch = AGENTS.iter().position(|(n, _)| *n == name);
    }

    /// Only count input successfully sent to an already detected agent. In particular,
    /// entering the command that starts Claude in a shell does not submit a task.
    pub(crate) fn sent_key(&mut self, event: &KeyEvent) {
        if self.agent.is_some() {
            self.turn.key(event.key, event.mods == Modifiers::default());
        }
    }

    pub(crate) fn sent_records(&mut self, records: &[Win32Key]) {
        const HELD: u32 = SHIFT_PRESSED
            | LEFT_CTRL_PRESSED
            | RIGHT_CTRL_PRESSED
            | LEFT_ALT_PRESSED
            | RIGHT_ALT_PRESSED;
        if self.agent.is_none() {
            return;
        }
        for record in records.iter().filter(|record| record.down) {
            let key = match record.vk {
                0x0d => Key::Enter,
                0x1b => Key::Escape,
                0x08 => Key::Backspace,
                _ => Key::Char(
                    char::from_u32(record.unicode.into()).unwrap_or(char::REPLACEMENT_CHARACTER),
                ),
            };
            self.turn.key(key, record.control & HELD == 0);
        }
    }

    pub(crate) fn pasted(&mut self, count: usize) {
        if self.agent.is_some() {
            self.turn.draft = self.turn.draft.saturating_add(count);
        }
    }
}
