//! Per-user UI state (`state.toml`): the last chosen agent and the recent folders.
//!
//! The file is small, bounded and fully validated; anything invalid is ignored and rewritten on
//! the next save. Nothing here is ever logged (it holds user paths).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{ConfigError, validate_starting_directory};

/// Largest `state.toml` that is read.
pub const MAX_STATE_BYTES: u64 = 65_536;
/// Most recent folders that are kept.
pub const MAX_RECENT_FOLDERS: usize = 10;

/// Persisted UI state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct State {
    /// Last agent chosen in New session; must be one of the known agent names.
    pub last_agent: Option<String>,
    /// Recently used folders, most recent first, at most [`MAX_RECENT_FOLDERS`].
    pub recent_folders: Vec<PathBuf>,
}

impl State {
    /// Parses and validates a `state.toml` document against the known `agents`.
    ///
    /// # Errors
    /// [`ConfigError::Parse`] for malformed or unknown content and [`ConfigError::Invalid`] for an
    /// unknown agent, too many folders or a folder that is not a valid starting directory.
    pub fn from_toml_str(s: &str, agents: &[&str]) -> Result<Self, ConfigError> {
        let state: Self = toml::from_str(s).map_err(|e| ConfigError::from_toml(&e, s))?;
        if let Some(agent) = &state.last_agent
            && !agents.contains(&agent.as_str())
        {
            return Err(ConfigError::Invalid(
                "last_agent is not a known agent".to_owned(),
            ));
        }
        if state.recent_folders.len() > MAX_RECENT_FOLDERS {
            return Err(ConfigError::Invalid(format!(
                "recent_folders has more than {MAX_RECENT_FOLDERS} entries"
            )));
        }
        for folder in &state.recent_folders {
            validate_starting_directory(folder)?;
        }
        Ok(state)
    }

    /// Loads `path`. The flag is true when the file must be rewritten: it existed but was
    /// unreadable, too large, corrupt or invalid, so the defaults were used. A missing file yields
    /// `(default, false)`.
    #[must_use]
    pub fn load(path: &Path, agents: &[&str]) -> (Self, bool) {
        match dolf_platform::fsutil::read_bounded(path, MAX_STATE_BYTES) {
            Ok(None) => (Self::default(), false),
            Ok(Some(text)) => match Self::from_toml_str(&text, agents) {
                Ok(state) => (state, false),
                Err(_) => (Self::default(), true),
            },
            Err(_) => (Self::default(), true),
        }
    }

    /// Writes the state atomically. Callers treat a failure as non-fatal.
    ///
    /// # Errors
    /// Any I/O error from the atomic write (the rename can fail transiently on Windows).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        dolf_platform::fsutil::write_atomic(path, text.as_bytes())
    }

    /// Moves `folder` to the front, dropping any earlier entry equal to it ignoring case (as
    /// Windows paths compare) and keeping at most [`MAX_RECENT_FOLDERS`].
    pub fn remember_folder(&mut self, folder: PathBuf) {
        let key = folder.to_string_lossy().to_lowercase();
        self.recent_folders
            .retain(|p| p.to_string_lossy().to_lowercase() != key);
        self.recent_folders.insert(0, folder);
        self.recent_folders.truncate(MAX_RECENT_FOLDERS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGENTS: &[&str] = &["claude", "codex", "gemini"];

    fn st(last: Option<&str>, folders: &[&str]) -> State {
        State {
            last_agent: last.map(str::to_owned),
            recent_folders: folders.iter().map(PathBuf::from).collect(),
        }
    }

    #[test]
    fn state_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("state.toml");
        let s = st(Some("claude"), &["C:\\dev", "D:\\work\\x y"]);
        s.save(&path).unwrap();
        assert_eq!(State::load(&path, AGENTS), (s, false));
    }

    #[test]
    fn missing_file_yields_default_without_rewrite() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            State::load(&dir.path().join("state.toml"), AGENTS),
            (State::default(), false)
        );
    }

    #[test]
    fn state_rejects_unknown_agent_and_bad_folders() {
        assert!(State::from_toml_str("last_agent = \"rm -rf\"", AGENTS).is_err());
        assert!(State::from_toml_str("recent_folders = [\"relative\\\\dir\"]", AGENTS).is_err());
        assert!(State::from_toml_str("recent_folders = [\"C:\\\\a\u{202e}b\"]", AGENTS).is_err());
        let long = format!("recent_folders = [\"C:\\\\{}\"]", "a".repeat(5000));
        assert!(State::from_toml_str(&long, AGENTS).is_err());
        let many = format!(
            "recent_folders = [{}]",
            (0..11)
                .map(|i| format!("\"C:\\\\d{i}\""))
                .collect::<Vec<_>>()
                .join(",")
        );
        assert!(State::from_toml_str(&many, AGENTS).is_err());
        assert!(State::from_toml_str("last_agent = \"codex\"", AGENTS).is_ok());
    }

    #[test]
    fn state_over_64_kib_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        std::fs::write(&path, vec![b'#'; 70_000]).unwrap();
        assert_eq!(State::load(&path, AGENTS), (State::default(), true));
    }

    #[test]
    fn corrupt_state_is_replaced_on_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        std::fs::write(&path, "garbage = [").unwrap();
        assert_eq!(State::load(&path, AGENTS), (State::default(), true));
        let s = st(Some("gemini"), &["C:\\dev"]);
        s.save(&path).unwrap();
        assert_eq!(State::load(&path, AGENTS), (s, false));
    }

    #[test]
    fn unknown_keys_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        std::fs::write(&path, "x = 1").unwrap();
        assert_eq!(State::load(&path, AGENTS), (State::default(), true));
    }

    #[test]
    fn remember_folder_dedups_and_caps() {
        let mut s = State::default();
        for i in 0..12 {
            s.remember_folder(PathBuf::from(format!("C:\\d{i}")));
        }
        assert_eq!(s.recent_folders.len(), MAX_RECENT_FOLDERS);
        assert_eq!(s.recent_folders[0], PathBuf::from("C:\\d11"));
        s.remember_folder(PathBuf::from("C:\\Dev"));
        s.remember_folder(PathBuf::from("c:\\dEV"));
        let n = s
            .recent_folders
            .iter()
            .filter(|p| p.to_string_lossy().eq_ignore_ascii_case("c:\\dev"))
            .count();
        assert_eq!(n, 1);
        assert_eq!(s.recent_folders[0], PathBuf::from("c:\\dEV"));
        assert_eq!(s.recent_folders.len(), MAX_RECENT_FOLDERS);
    }
}
