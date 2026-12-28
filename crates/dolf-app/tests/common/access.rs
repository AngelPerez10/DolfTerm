//! What a screen reader does with a launched app: a real UI Automation client that reads its
//! window, asks its elements for things and hears what changes.

use std::fmt;
use std::thread;
use std::time::{Duration, Instant};

use dolf_uiprobe::{self as ui_probe, AccessClient, AccessElement};

use super::Dolfterm;

/// How long the app may take to show what was asked.
const SHOWN: Duration = Duration::from_secs(5);
/// How long one try may take: without the focus the app ignores it (S20), and the window of
/// another test may take the focus at any moment.
const TRY: Duration = Duration::from_secs(2);

/// The elements of the window, as a dump prints them.
pub(crate) struct Seen(pub(crate) Vec<AccessElement>);

impl fmt::Debug for Seen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|e| write!(f, "\n{e:?}"))
    }
}

impl Seen {
    /// The first element with `tag`.
    pub(crate) fn find(&self, tag: &str) -> Option<&AccessElement> {
        self.0.iter().find(|e| e.tag == tag)
    }

    /// The element with `tag`; panics with what there is if there is none.
    #[track_caller]
    pub(crate) fn one(&self, tag: &str) -> &AccessElement {
        self.find(tag)
            .unwrap_or_else(|| panic!("no {tag} in {self:?}"))
    }

    /// The element with `tag` whose name starts with `name`.
    #[track_caller]
    pub(crate) fn named(&self, tag: &str, name: &str) -> &AccessElement {
        let found = |e: &&AccessElement| e.tag == tag && e.name.starts_with(name);
        self.0
            .iter()
            .find(found)
            .unwrap_or_else(|| panic!("no {tag} {name:?} in {self:?}"))
    }

    pub(crate) fn count(&self, tag: &str) -> usize {
        self.0.iter().filter(|e| e.tag == tag).count()
    }

    /// The names of the elements with `tag`.
    pub(crate) fn names(&self, tag: &str) -> Vec<&str> {
        let tagged = self.0.iter().filter(|e| e.tag == tag);
        tagged.map(|e| e.name.as_str()).collect()
    }

    /// The tag of the element with the keyboard focus, if it is one of the window's.
    pub(crate) fn focused(&self) -> Option<&str> {
        let focused = |e: &&AccessElement| e.is("focused") && !e.tag.is_empty();
        self.0.iter().find(focused).map(|e| e.tag.as_str())
    }
}

/// A client connected to the window of an app.
pub(crate) struct Reader<'a> {
    app: &'a Dolfterm,
    hwnd: isize,
    pub(crate) client: AccessClient,
}

impl<'a> Reader<'a> {
    pub(crate) fn connect(app: &'a Dolfterm, hwnd: isize) -> Reader<'a> {
        let client = AccessClient::connect(hwnd, app.pid).unwrap();
        Reader { app, hwnd, client }
    }

    /// The window now. Reading it fails if an element goes away meanwhile: then it is read again.
    #[track_caller]
    pub(crate) fn seen(&self) -> Seen {
        let deadline = Instant::now() + SHOWN;
        loop {
            match self.client.tree() {
                Ok(elements) => return Seen(elements),
                Err(err) if Instant::now() >= deadline => panic!("the window was not read: {err}"),
                Err(_) => thread::sleep(Duration::from_millis(30)),
            }
        }
    }

    fn within(&self, timeout: Duration, pred: &dyn Fn(&Seen) -> bool) -> Result<Seen, Seen> {
        let deadline = Instant::now() + timeout;
        loop {
            let now = self.seen();
            if pred(&now) {
                return Ok(now);
            }
            if Instant::now() >= deadline {
                return Err(now);
            }
            thread::sleep(Duration::from_millis(30));
        }
    }

    /// Waits until what is seen satisfies `pred` and returns it; panics with `what` otherwise.
    #[track_caller]
    pub(crate) fn wait(&self, what: &str, pred: impl Fn(&Seen) -> bool) -> Seen {
        match self.within(SHOWN, &pred) {
            Ok(seen) => seen,
            Err(seen) => panic!("{what}: {seen:?}"),
        }
    }

    /// Asks for `act` in the focused window until what is seen satisfies `pred`, and returns it.
    /// `act` gets what is seen before each try.
    #[track_caller]
    pub(crate) fn ask(
        &self,
        what: &str,
        act: impl Fn(&AccessClient, &Seen),
        pred: impl Fn(&Seen) -> bool,
    ) -> Seen {
        let mut last = Seen(Vec::new());
        for _ in 0..4 {
            ui_probe::post_focus(self.hwnd, self.app.pid).unwrap();
            act(&self.client, &self.seen());
            match self.within(TRY, &pred) {
                Ok(seen) => return seen,
                Err(seen) => last = seen,
            }
        }
        panic!("{what}: {last:?}");
    }

    /// Waits until what is seen in the focused window satisfies `pred` and returns it.
    #[track_caller]
    pub(crate) fn focused(&self, what: &str, pred: impl Fn(&Seen) -> bool) -> Seen {
        self.ask(what, |_, _| {}, pred)
    }

    /// Presses the element `tag` until what is seen satisfies `pred`.
    #[track_caller]
    pub(crate) fn press(&self, tag: &str, pred: impl Fn(&Seen) -> bool) -> Seen {
        let press = |client: &AccessClient, seen: &Seen| {
            // Gone or disabled since the last try: `pred` says whether that was the aim.
            if let Some(element) = seen.find(tag) {
                let _ = client.press(element);
            }
        };
        self.ask(tag, press, pred)
    }

    /// Writes `text` in the field `tag` until it says so.
    #[track_caller]
    pub(crate) fn write(&self, tag: &str, text: &str) -> Seen {
        let write = |client: &AccessClient, seen: &Seen| {
            client.set_value(seen.one(tag), text).unwrap();
        };
        self.ask(tag, write, |s| {
            s.find(tag).and_then(|e| e.value.as_deref()) == Some(text)
        })
    }
}
