//! Read-only view of the host system (environment, file system, registry) so that
//! resolution and discovery logic can be tested against a fake.

use std::ffi::OsString;
use std::path::Path;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ};
use winreg::types::FromRegValue;

use crate::expand;

/// Registry hive used by [`SystemView`] queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hive {
    /// `HKEY_CURRENT_USER`.
    CurrentUser,
    /// `HKEY_LOCAL_MACHINE`.
    LocalMachine,
}

/// Read-only access to the parts of the system that executable resolution and shell discovery need.
pub trait SystemView {
    /// Value of an environment variable (names are case-insensitive).
    fn env_var(&self, key: &str) -> Option<OsString>;
    /// Whether `path` exists and is a regular file.
    fn is_file(&self, path: &Path) -> bool;
    /// A `REG_SZ` value, or a `REG_EXPAND_SZ` one with its variables expanded.
    fn reg_string(&self, hive: Hive, subkey: &str, value: &str) -> Option<String>;
    /// A `REG_DWORD` value.
    fn reg_dword(&self, hive: Hive, subkey: &str, value: &str) -> Option<u32>;
    /// Names of the direct subkeys of `subkey`.
    fn reg_subkeys(&self, hive: Hive, subkey: &str) -> Vec<String>;
}

/// [`SystemView`] backed by the real process environment, file system and registry.
#[derive(Debug, Default)]
pub struct RealSystem;

fn open(hive: Hive, subkey: &str) -> Option<RegKey> {
    let root = match hive {
        Hive::CurrentUser => HKEY_CURRENT_USER,
        Hive::LocalMachine => HKEY_LOCAL_MACHINE,
    };
    RegKey::predef(root)
        .open_subkey_with_flags(subkey, KEY_READ)
        .ok()
}

impl SystemView for RealSystem {
    fn env_var(&self, key: &str) -> Option<OsString> {
        std::env::var_os(key)
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn reg_string(&self, hive: Hive, subkey: &str, value: &str) -> Option<String> {
        let raw = open(hive, subkey)?.get_raw_value(value).ok()?;
        let text = String::from_reg_value(&raw).ok()?;
        if raw.vtype == REG_EXPAND_SZ {
            return expand::variables(&text);
        }
        Some(text)
    }

    fn reg_dword(&self, hive: Hive, subkey: &str, value: &str) -> Option<u32> {
        open(hive, subkey)?.get_value::<u32, _>(value).ok()
    }

    fn reg_subkeys(&self, hive: Hive, subkey: &str) -> Vec<String> {
        open(hive, subkey).map_or_else(Vec::new, |k| k.enum_keys().filter_map(Result::ok).collect())
    }
}

#[cfg(test)]
pub(crate) use fake::FakeSystem;

#[cfg(test)]
mod fake {
    use std::collections::{HashMap, HashSet};
    use std::ffi::OsString;
    use std::path::Path;

    use super::{Hive, SystemView};

    /// In-memory [`SystemView`]; paths, variable names and registry names compare case-insensitively.
    #[derive(Debug, Default)]
    pub(crate) struct FakeSystem {
        env: HashMap<String, OsString>,
        files: HashSet<String>,
        strings: HashMap<(Hive, String, String), String>,
        dwords: HashMap<(Hive, String, String), u32>,
        subkeys: HashMap<(Hive, String), Vec<String>>,
    }

    fn norm_path(p: &str) -> String {
        p.replace('/', "\\").to_lowercase()
    }

    fn norm_key(k: &str) -> String {
        k.replace('/', "\\").trim_matches('\\').to_lowercase()
    }

    impl FakeSystem {
        pub(crate) fn with_env(mut self, key: &str, value: &str) -> Self {
            self.env.insert(key.to_lowercase(), OsString::from(value));
            self
        }

        pub(crate) fn with_file(mut self, path: &str) -> Self {
            self.files.insert(norm_path(path));
            self
        }

        pub(crate) fn with_reg_string(
            mut self,
            hive: Hive,
            subkey: &str,
            value: &str,
            data: &str,
        ) -> Self {
            self.strings.insert(
                (hive, norm_key(subkey), value.to_lowercase()),
                data.to_owned(),
            );
            self
        }

        pub(crate) fn with_reg_dword(
            mut self,
            hive: Hive,
            subkey: &str,
            value: &str,
            data: u32,
        ) -> Self {
            self.dwords
                .insert((hive, norm_key(subkey), value.to_lowercase()), data);
            self
        }

        pub(crate) fn with_subkey(mut self, hive: Hive, parent: &str, child: &str) -> Self {
            self.subkeys
                .entry((hive, norm_key(parent)))
                .or_default()
                .push(child.to_owned());
            self
        }
    }

    impl SystemView for FakeSystem {
        fn env_var(&self, key: &str) -> Option<OsString> {
            self.env.get(&key.to_lowercase()).cloned()
        }

        fn is_file(&self, path: &Path) -> bool {
            self.files.contains(&norm_path(&path.to_string_lossy()))
        }

        fn reg_string(&self, hive: Hive, subkey: &str, value: &str) -> Option<String> {
            self.strings
                .get(&(hive, norm_key(subkey), value.to_lowercase()))
                .cloned()
        }

        fn reg_dword(&self, hive: Hive, subkey: &str, value: &str) -> Option<u32> {
            self.dwords
                .get(&(hive, norm_key(subkey), value.to_lowercase()))
                .copied()
        }

        fn reg_subkeys(&self, hive: Hive, subkey: &str) -> Vec<String> {
            self.subkeys
                .get(&(hive, norm_key(subkey)))
                .cloned()
                .unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_is_case_insensitive() {
        let sys = FakeSystem::default()
            .with_env("Path", r"C:\A")
            .with_file(r"C:\Tools\Git.EXE")
            .with_reg_string(Hive::LocalMachine, r"SOFTWARE\X", "Name", "v")
            .with_reg_dword(Hive::CurrentUser, r"Software\Y", "N", 7)
            .with_subkey(Hive::LocalMachine, r"SOFTWARE\X", "Child");
        assert_eq!(sys.env_var("PATH"), Some(OsString::from(r"C:\A")));
        assert!(sys.is_file(Path::new(r"c:\tools\git.exe")));
        assert!(!sys.is_file(Path::new(r"c:\tools\other.exe")));
        assert_eq!(
            sys.reg_string(Hive::LocalMachine, r"software\x", "NAME")
                .as_deref(),
            Some("v")
        );
        assert_eq!(
            sys.reg_string(Hive::CurrentUser, r"software\x", "name"),
            None
        );
        assert_eq!(
            sys.reg_dword(Hive::CurrentUser, r"SOFTWARE\Y", "n"),
            Some(7)
        );
        assert_eq!(
            sys.reg_subkeys(Hive::LocalMachine, r"software\x"),
            vec!["Child".to_owned()]
        );
    }

    #[test]
    fn real_system_reads_registry() {
        let sys = RealSystem;
        let nt = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        assert!(
            sys.reg_string(Hive::LocalMachine, nt, "CurrentBuildNumber")
                .is_some()
        );
        assert!(
            sys.reg_subkeys(Hive::LocalMachine, r"SOFTWARE\Microsoft")
                .len()
                > 1
        );
        assert!(
            sys.reg_dword(Hive::LocalMachine, nt, "NoSuchValue")
                .is_none()
        );
    }

    /// A key of this test alone, removed at the end.
    struct Own(String);

    impl Drop for Own {
        fn drop(&mut self) {
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.0);
        }
    }

    #[test]
    fn a_value_to_expand_is_read_as_windows_gives_it_to_a_program() {
        use winreg::RegValue;
        use winreg::enums::REG_SZ;
        let own = Own(format!(r"Software\DolfTerm-test-{}", std::process::id()));
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = user.create_subkey(&own.0).unwrap();
        let text = r"%SystemRoot%\less.exe -%no_such_variable%";
        let bytes: Vec<u8> = text
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        for (name, vtype) in [("plain", REG_SZ), ("expand", REG_EXPAND_SZ)] {
            let bytes = bytes.clone().into();
            key.set_raw_value(name, &RegValue { bytes, vtype }).unwrap();
        }
        let read = |name| RealSystem.reg_string(Hive::CurrentUser, &own.0, name);
        assert_eq!(read("plain").as_deref(), Some(text));
        let root = std::env::var("SystemRoot").unwrap();
        let expanded = format!(r"{root}\less.exe -%no_such_variable%");
        assert_eq!(read("expand"), Some(expanded));
        assert_eq!(read("missing"), None);
    }
}
