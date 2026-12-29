//! The variables that every session gets, over those that `DolfTerm` was opened with.

use std::ffi::OsString;

use dolf_platform::{Hive, SystemView};

use crate::event::SessionId;

/// Where Windows keeps the variables of the user, and then those of the computer.
const SAVED: [(Hive, &str); 2] = [
    (Hive::CurrentUser, "Environment"),
    (
        Hive::LocalMachine,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
    ),
];
/// What `TERM` says where there is no terminal.
const NO_TERMINAL: &str = "dumb";
/// It, and what goes with it: no colours, and all the text at once instead of in pages.
const OF_THE_TERMINAL: [&str; 5] = ["TERM", "NO_COLOR", "PAGER", "GIT_PAGER", "GH_PAGER"];

/// A variable and its value, or `None` to take it away.
pub(crate) type Change = (OsString, Option<OsString>);

/// What changes for the session `id`.
pub(crate) fn changes(id: SessionId, system: &dyn SystemView) -> Vec<Change> {
    let own = [
        ("TERM_PROGRAM", "DolfTerm".to_owned()),
        ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION").to_owned()),
        ("COLORTERM", "truecolor".to_owned()),
        ("DOLFTERM_SESSION", id.0.to_string()),
    ];
    let own = own.map(|(name, value)| (name.into(), Some(value.into())));
    own.into_iter().chain(of_the_user(system)).collect()
}

/// A program that reads the output of others, like an agent or a CI, tells them that there is no
/// terminal, and with it how to write there. If it opens `DolfTerm`, that says nothing of what
/// runs here: those variables are then the ones that the user has in Windows. Without that
/// `TERM`, or if it is of the user, they are taken for what the user wants.
fn of_the_user(system: &dyn SystemView) -> Vec<Change> {
    let saved = |name: &str| {
        let mut places = SAVED.iter();
        let value = places.find_map(|(hive, key)| system.reg_string(*hive, key, name))?;
        // The registry takes a NUL inside, and Windows ends the value there.
        value.split('\0').next().map(OsString::from)
    };
    let of_the_launcher = system
        .env_var("TERM")
        .is_some_and(|term| term.eq_ignore_ascii_case(NO_TERMINAL))
        && saved("TERM").is_none_or(|term| !term.eq_ignore_ascii_case(NO_TERMINAL));
    if !of_the_launcher {
        return Vec::new();
    }
    OF_THE_TERMINAL.map(|n| (n.into(), saved(n))).into()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// The variables of whoever opened it, and those saved for the user and for the computer.
    #[derive(Default)]
    struct Computer {
        opened: &'static [(&'static str, &'static str)],
        user: &'static [(&'static str, &'static str)],
        machine: &'static [(&'static str, &'static str)],
    }

    fn value(all: &[(&str, &str)], name: &str) -> Option<String> {
        let found = all.iter().find(|(n, _)| *n == name);
        found.map(|(_, v)| (*v).to_owned())
    }

    impl SystemView for Computer {
        fn env_var(&self, key: &str) -> Option<OsString> {
            value(self.opened, key).map(OsString::from)
        }
        fn is_file(&self, _: &Path) -> bool {
            false
        }
        fn reg_string(&self, hive: Hive, subkey: &str, name: &str) -> Option<String> {
            match (hive, subkey) {
                (Hive::CurrentUser, "Environment") => value(self.user, name),
                (Hive::LocalMachine, key) if key.ends_with(r"Session Manager\Environment") => {
                    value(self.machine, name)
                }
                _ => None,
            }
        }
        fn reg_dword(&self, _: Hive, _: &str, _: &str) -> Option<u32> {
            None
        }
        fn reg_subkeys(&self, _: Hive, _: &str) -> Vec<String> {
            Vec::new()
        }
    }

    /// What changes of `name`: nothing, taken away (`Some(None)`) or another value.
    #[allow(clippy::option_option)]
    fn change(computer: &Computer, name: &str) -> Option<Option<String>> {
        let all = changes(SessionId(7), computer);
        let found = all.into_iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.map(|v| v.into_string().unwrap()))
    }

    const AGENT: &[(&str, &str)] = &[("TERM", "dumb"), ("NO_COLOR", "1"), ("PAGER", "cat")];
    const OWN: [&str; 4] = [
        "TERM_PROGRAM",
        "TERM_PROGRAM_VERSION",
        "COLORTERM",
        "DOLFTERM_SESSION",
    ];

    fn names(computer: &Computer) -> Vec<OsString> {
        let all = changes(SessionId(7), computer);
        all.into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn every_session_says_which_terminal_it_is_in() {
        for opened in [&[][..], AGENT] {
            let computer = Computer {
                opened,
                ..Computer::default()
            };
            let of = |name| change(&computer, name).flatten();
            assert_eq!(of("TERM_PROGRAM").as_deref(), Some("DolfTerm"));
            assert_eq!(of("COLORTERM").as_deref(), Some("truecolor"));
            assert_eq!(of("DOLFTERM_SESSION").as_deref(), Some("7"));
        }
    }

    #[test]
    fn what_a_launcher_without_a_terminal_says_is_taken_away() {
        let computer = Computer {
            opened: AGENT,
            ..Computer::default()
        };
        for name in ["TERM", "NO_COLOR", "PAGER", "GIT_PAGER", "GH_PAGER"] {
            assert_eq!(change(&computer, name), Some(None), "{name}");
        }
        assert_eq!(names(&computer).len(), OWN.len() + 5);
    }

    #[test]
    fn a_graphical_terminal_does_not_inherit_the_launchers_dumb_display() {
        for opened in [
            &[][..],
            &[("TERM", "")],
            &[("TERM", "dumb")],
            &[("TERM", "DUMB")],
            &[("TERM", "xterm-direct")],
        ] {
            let computer = Computer {
                opened,
                ..Computer::default()
            };
            let launcher = matches!(opened, [("TERM", "dumb" | "DUMB")]);
            let expected = launcher.then_some(None);
            assert_eq!(
                change(&computer, "COLORTERM"),
                Some(Some("truecolor".into()))
            );
            assert_eq!(change(&computer, "TERM"), expected);
            assert_eq!(change(&computer, "NO_COLOR"), expected);
            assert_eq!(change(&computer, "FORCE_COLOR"), None);
        }
        let explicit = Computer {
            opened: AGENT,
            user: &[("TERM", "DUMB"), ("NO_COLOR", "1")],
            ..Computer::default()
        };
        assert_eq!(names(&explicit), OWN);
    }

    #[test]
    fn what_the_user_saved_in_windows_stays() {
        let user = Computer {
            opened: AGENT,
            user: &[("NO_COLOR", "yes"), ("TERM", "xterm"), ("PAGER", "less")],
            machine: &[("NO_COLOR", "no")],
        };
        assert_eq!(change(&user, "NO_COLOR"), Some(Some("yes".into())));
        assert_eq!(change(&user, "TERM"), Some(Some("xterm".into())));
        assert_eq!(change(&user, "PAGER"), Some(Some("less".into())));
        let machine = Computer { user: &[], ..user };
        assert_eq!(change(&machine, "NO_COLOR"), Some(Some("no".into())));
    }

    /// The registry takes any text, and a NUL inside would leave the user without sessions.
    #[test]
    fn a_damaged_value_ends_where_it_would_in_windows() {
        let computer = Computer {
            opened: AGENT,
            user: &[("NO_COLOR", "1\0x")],
            ..Computer::default()
        };
        assert_eq!(change(&computer, "NO_COLOR"), Some(Some("1".into())));
    }

    #[test]
    fn nothing_else_changes_what_was_inherited() {
        let from = |opened| Computer {
            opened,
            ..Computer::default()
        };
        for computer in [
            from(&[]),
            from(&[("NO_COLOR", "1")]),
            from(&[("NO_COLOR", "1"), ("TERM", "xterm-256color")]),
            from(&[("NO_COLOR", "1"), ("TERM", "")]),
            from(&[("NO_COLOR", "1"), ("TERM", "dumber")]),
            // It is the user who says it, not the launcher.
            Computer {
                user: &[("TERM", "dumb")],
                ..from(AGENT)
            },
            Computer {
                machine: &[("TERM", "dumb")],
                ..from(AGENT)
            },
        ] {
            assert_eq!(names(&computer), OWN, "{:?}", computer.opened);
        }
    }
}
