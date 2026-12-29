//! What a screen reader says of its own accord: what the output of a terminal adds.
//!
//! Neither Narrator nor NVDA reads aloud what appears in a text that they do not know as a
//! terminal, but both say what a program tells them to. From one text to the next, that is:
//!
//! - every line that was not there, wherever the program put it (an agent writes above its input
//!   box and draws the box again, further down);
//! - what a line gained, but for what the user typed, which is said key by key;
//! - a line that was replaced, and the option of a menu that is marked now;
//! - a line of which only the figures change (a clock, a counter), once it stops.
//!
//! The texts are compared when the program stops writing for a moment, and not at every frame:
//! half of a drawing says nothing. And not while the voice must still be busy: what it has not
//! begun cannot be taken back, so a program that writes without end would leave it minutes
//! behind. Meanwhile the output goes on, and what is said then is the end of it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::text::AccessText;
use super::tree::{AccessFocus, AccessId, Tree};
use line::{Hands, plain, says_something};
use step::step;

mod line;
mod pairs;
mod step;

/// Longest text said at once, in characters; and when the voice is behind.
const MAX_SAID_CHARS: usize = 4_000;
const MAX_LATE_CHARS: usize = 400;
/// The program stopped writing: nothing new for this long, or this long since it began.
const QUIET: Duration = Duration::from_millis(60);
const LONGEST: Duration = Duration::from_millis(300);
/// Figures that do not change for this long are the last ones. Longer than a clock, and than
/// what repeats a command every two seconds.
const SETTLED: Duration = Duration::from_millis(2_500);
/// What was typed shows up before this, or never will (a password), and so does what a key does.
const ECHO: Duration = Duration::from_millis(500);
/// How long a character takes to be said, by a fast voice; and the longest wait for it.
const PER_CHAR: Duration = Duration::from_millis(25);
const LONGEST_HOLD: Duration = Duration::from_secs(10);
/// Lines with figures waited for at once.
const MAX_FIGURES: usize = 32;

/// Something to say about a pane.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Spoken {
    pub(super) id: AccessId,
    pub(super) text: String,
    /// It makes what was not said yet old: only the last one of these matters.
    pub(super) only_latest: bool,
}

/// Never the text (D24, S27).
impl std::fmt::Debug for Spoken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spoken")
            .field("id", &self.id)
            .field("len", &self.text.len())
            .field("only_latest", &self.only_latest)
            .finish()
    }
}

/// Follows the pane with the keyboard focus.
#[derive(Debug, Default)]
pub(super) struct Speaker(Option<Listened>);

/// Never the text (D24, S27): it is only in [`AccessText`], whose `Debug` does not show it, and
/// in the figures.
#[derive(Debug)]
struct Listened {
    id: AccessId,
    /// The last text that was compared, and the one that shows.
    heard: Arc<AccessText>,
    shown: Arc<AccessText>,
    /// The last one before a full-screen program took the screen.
    shell: Option<Arc<AccessText>>,
    /// When the first and the last change since `heard` came.
    changed: Option<(Instant, Instant)>,
    /// Characters typed that have not appeared yet, and when the last one was typed.
    owed: u64,
    typed_at: Instant,
    /// Keys pressed since the last lines that changed, and when the last one was.
    keys: u64,
    key_at: Instant,
    /// When something was last said, and when the voice must have ended.
    said_at: Instant,
    busy_until: Instant,
    figures: Vec<Figures>,
}

/// A line of which only the figures change.
struct Figures {
    line: u64,
    text: String,
    since: Instant,
}

impl std::fmt::Debug for Figures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Figures")
            .field("line", &self.line)
            .finish_non_exhaustive()
    }
}

impl Speaker {
    /// The interface as it shows since `now`.
    pub(super) fn see(&mut self, tree: &Tree, now: Instant) {
        let node = tree.focused().filter(|n| n.focus == AccessFocus::Has);
        let Some((id, text)) = node.and_then(|n| Some((n.id, n.text.as_ref()?))) else {
            self.0 = None;
            return;
        };
        match &mut self.0 {
            Some(listened) if listened.id == id => listened.see(text, now),
            // A pane is read when it gets the focus.
            other => *other = Some(Listened::new(id, text, now)),
        }
    }

    /// When there may be something to say; `None` until something else changes.
    pub(super) fn due(&self) -> Option<Instant> {
        self.0.as_ref()?.due()
    }

    /// What to say `now`.
    pub(super) fn speak(&mut self, now: Instant) -> Option<Spoken> {
        let listened = self.0.as_mut()?;
        listened.due().filter(|&due| due <= now)?;
        listened.speak(now)
    }
}

impl Listened {
    fn new(id: AccessId, text: &Arc<AccessText>, now: Instant) -> Listened {
        Listened {
            id,
            heard: Arc::clone(text),
            shown: Arc::clone(text),
            shell: None,
            changed: None,
            owed: 0,
            typed_at: now,
            keys: 0,
            key_at: now,
            said_at: now,
            busy_until: now,
            figures: Vec::new(),
        }
    }

    fn see(&mut self, text: &Arc<AccessText>, now: Instant) {
        if **text == *self.shown {
            return;
        }
        if text.keys != self.shown.keys {
            // A key silences the voice.
            self.busy_until = now;
            self.keys += text.keys.saturating_sub(self.shown.keys);
            self.key_at = now;
        }
        let typed = text.typed.saturating_sub(self.shown.typed);
        if typed > 0 {
            self.owed = self.owed.saturating_add(typed);
            self.typed_at = now;
        }
        self.shown = Arc::clone(text);
        let first = self.changed.map_or(now, |(first, _)| first);
        self.changed = Some((first, now));
    }

    fn due(&self) -> Option<Instant> {
        // In the history, everything waits: what came meanwhile is said at the end of it.
        if !self.shown.live {
            return None;
        }
        let written = self
            .changed
            .map(|(first, last)| (last + QUIET).min(first + LONGEST));
        let settled = self.figures.iter().map(|f| f.since + SETTLED).min();
        // Figures that stop while something is written wait for it: it may be half of a drawing.
        let due = written.or(settled)?;
        Some(due.max(self.busy_until.min(self.said_at + LONGEST_HOLD)))
    }

    fn speak(&mut self, now: Instant) -> Option<Spoken> {
        let step = self.compare(now);
        let mut out = step.text;
        let only_latest = out.is_empty() || step.replaces || step.missed;
        // Those that changed now did not stop.
        let changed = |f: &Figures| step.figures.iter().any(|&(line, _)| line == f.line);
        self.figures.retain(|f| !changed(f));
        for figures in self.settled(now) {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&figures);
        }
        for (line, text) in step.figures {
            if self.figures.len() < MAX_FIGURES {
                self.figures.push(Figures {
                    line,
                    text,
                    since: now,
                });
            }
        }
        let late = step.missed || self.busy_until > now;
        cut(&mut out, if late { MAX_LATE_CHARS } else { MAX_SAID_CHARS });
        if out.is_empty() {
            return None;
        }
        let chars = u32::try_from(out.chars().count()).unwrap_or(u32::MAX);
        self.busy_until = self.busy_until.max(now) + PER_CHAR * chars;
        self.said_at = now;
        Some(Spoken {
            id: self.id,
            text: out,
            only_latest,
        })
    }

    /// What there is to say from the last text that was compared to the one that shows.
    fn compare(&mut self, now: Instant) -> step::Step {
        if self.changed.take().is_none() {
            return step::Step::default();
        }
        let new = Arc::clone(&self.shown);
        let old = std::mem::replace(&mut self.heard, Arc::clone(&new));
        if now.saturating_duration_since(self.typed_at) > ECHO {
            self.owed = 0;
        }
        let mut keys = new.keys.saturating_sub(old.keys);
        if now.saturating_duration_since(self.key_at) <= ECHO {
            // A program may take a moment to do what the key says. Only one: those that did
            // nothing did not erase anything either.
            keys = keys.max(self.keys.min(1));
        }
        if old.lines != new.lines {
            self.keys = 0;
        }
        let mut hands = Hands {
            keys,
            owed: self.owed,
        };
        let from = match (old.alternate, new.alternate) {
            (false, true) => {
                self.shell = Some(old);
                None
            }
            // The screen that comes back was heard before.
            (true, false) => Some(self.shell.take().unwrap_or_else(|| Arc::clone(&new))),
            _ => Some(old),
        };
        // Another width puts the same text in other lines. Without a line, there was no session.
        let same_width = |old: &Arc<AccessText>| old.columns == new.columns || old.lines.is_empty();
        if !from.as_ref().is_none_or(same_width) {
            return step::Step::default();
        }
        let mut step = step(from.as_deref(), &new, &mut hands);
        let line = |text: &AccessText| text.cursor.map(|c| c.line);
        // After Enter, what did not appear until now never will.
        let entered = from.is_none_or(|from| line(&from) != line(&new));
        self.owed = if entered { 0 } else { hands.owed };
        if new.alternate {
            // A ruler, a clock or a table that a program keeps up to date.
            step.figures.clear();
        }
        step
    }

    /// The lines whose figures stopped, as they are said.
    fn settled(&mut self, now: Instant) -> Vec<String> {
        let shown = Arc::clone(&self.shown);
        self.figures.retain_mut(|f| {
            // The same line, maybe with more text, or the same text written again elsewhere.
            let was = f.text.trim_end();
            let mut lines = shown.lines.iter();
            let same = lines.find(|l| l.number == f.line && l.text.starts_with(was));
            let again = || shown.lines.iter().find(|l| l.text.trim_end() == was);
            let line = same.or_else(again);
            if let Some(line) = line {
                (f.line, f.text) = (line.number, line.text.clone());
            }
            line.is_some()
        });
        let done = |f: &mut Figures| f.since + SETTLED <= now;
        let texts = self.figures.extract_if(.., done);
        texts
            .map(|f| plain(&f.text, false))
            .filter(|text| says_something(text))
            .collect()
    }
}

/// Leaves the last `most` characters of `text`, from the beginning of a line if that does not lose
/// most of them: the end is where the errors and the prompt are.
fn cut(text: &mut String, most: usize) {
    let Some((from, _)) = text.char_indices().rev().nth(most.saturating_sub(1)) else {
        return;
    };
    if from == 0 {
        return;
    }
    let starts_line = text[..from].ends_with('\n');
    let line = text[from..].find('\n').map(|at| from + at + 1);
    let line = line.filter(|line| line - from <= (text.len() - from) / 2);
    let from = if starts_line {
        from
    } else {
        line.unwrap_or(from)
    };
    text.drain(..from);
}

#[cfg(test)]
mod tests;
