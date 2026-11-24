//! Configuration schema, loading, validation and defaults.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Scrollback length used when the configuration does not set one.
pub const DEFAULT_SCROLLBACK: u32 = 10_000;
/// Largest accepted `scrollback_lines` value.
pub const MAX_SCROLLBACK: u32 = 100_000;
/// Largest configuration file that is read; bigger files are rejected unread.
pub const MAX_CONFIG_BYTES: u64 = 1_048_576;

/// Clipboard integration mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClipboardSetting {
    /// No clipboard integration at all.
    Disabled,
    /// Selections may be copied to the clipboard, never read from it.
    CopyOnly,
}

/// Validated user configuration.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Number of scrollback lines kept per session (`0..=MAX_SCROLLBACK`).
    pub scrollback_lines: u32,
    /// Clipboard integration mode.
    pub clipboard: ClipboardSetting,
    /// Name of the shell to launch by default, if set.
    pub default_shell: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scrollback_lines: DEFAULT_SCROLLBACK,
            clipboard: ClipboardSetting::CopyOnly,
            default_shell: None,
        }
    }
}

/// Errors produced while loading or validating the configuration.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file could not be inspected or read.
    #[error("cannot read configuration file {}: {source}", path.display())]
    Io {
        /// File that failed.
        path: PathBuf,
        /// Underlying I/O error.
        source: io::Error,
    },
    /// The file exceeds [`MAX_CONFIG_BYTES`].
    #[error("configuration file {} is too large ({size} bytes)", path.display())]
    TooLarge {
        /// Offending file.
        path: PathBuf,
        /// Size reported by the file system, in bytes.
        size: u64,
    },
    /// The content is not valid TOML for this schema.
    #[error("invalid configuration syntax: {0}")]
    Parse(#[from] toml::de::Error),
    /// A value parsed but violates a constraint.
    #[error("invalid configuration: {0}")]
    Invalid(String),
}

impl Config {
    /// Parses and validates a TOML document. An empty document yields the defaults.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Parse`] for malformed or unknown content and
    /// [`ConfigError::Invalid`] for values that violate a constraint.
    pub fn from_toml_str(s: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(s)?;
        config.validate()?;
        Ok(config)
    }

    /// Loads, parses and validates the file at `path`.
    ///
    /// The size is checked with metadata before the file is read, so oversized
    /// files are never loaded into memory.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Io`] if the file cannot be inspected or read,
    /// [`ConfigError::TooLarge`] if it exceeds [`MAX_CONFIG_BYTES`], and the
    /// parse/validation errors of [`Config::from_toml_str`].
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let io_err = |source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        };
        let size = fs::metadata(path).map_err(io_err)?.len();
        if size > MAX_CONFIG_BYTES {
            return Err(ConfigError::TooLarge {
                path: path.to_path_buf(),
                size,
            });
        }
        let text = fs::read_to_string(path).map_err(io_err)?;
        Self::from_toml_str(&text)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if self.scrollback_lines > MAX_SCROLLBACK {
            return Err(ConfigError::Invalid(format!(
                "scrollback_lines must be at most {MAX_SCROLLBACK}, got {}",
                self.scrollback_lines
            )));
        }
        if self
            .default_shell
            .as_deref()
            .is_some_and(|s| s.trim().is_empty())
        {
            return Err(ConfigError::Invalid(
                "default_shell must not be blank".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Loads the configuration at `path`, falling back to defaults on any failure.
///
/// A missing file yields `(Config::default(), None)`. Any other error yields the
/// defaults together with the error so the caller can report it.
#[must_use]
pub fn load_or_default(path: &Path) -> (Config, Option<ConfigError>) {
    match Config::load(path) {
        Ok(config) => (config, None),
        Err(ConfigError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
            (Config::default(), None)
        }
        Err(err) => (Config::default(), Some(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_document_yields_defaults() {
        assert_eq!(Config::from_toml_str("").unwrap(), Config::default());
    }
    #[test]
    fn parses_all_fields() {
        let c = Config::from_toml_str(
            "scrollback_lines = 500\nclipboard = \"disabled\"\ndefault_shell = \"Git Bash\"",
        )
        .unwrap();
        assert_eq!(c.scrollback_lines, 500);
        assert_eq!(c.clipboard, ClipboardSetting::Disabled);
        assert_eq!(c.default_shell.as_deref(), Some("Git Bash"));
    }
    #[test]
    fn scrollback_zero_is_allowed() {
        assert_eq!(
            Config::from_toml_str("scrollback_lines = 0")
                .unwrap()
                .scrollback_lines,
            0
        );
    }
    #[test]
    fn scrollback_above_max_is_invalid() {
        assert!(matches!(
            Config::from_toml_str("scrollback_lines = 100001"),
            Err(ConfigError::Invalid(_))
        ));
    }
    #[test]
    fn unknown_field_is_rejected() {
        assert!(matches!(
            Config::from_toml_str("colour = 1"),
            Err(ConfigError::Parse(_))
        ));
    }
    #[test]
    fn unknown_clipboard_mode_is_rejected() {
        assert!(matches!(
            Config::from_toml_str("clipboard = \"copy-and-paste\""),
            Err(ConfigError::Parse(_))
        ));
    }
    #[test]
    fn empty_default_shell_is_invalid() {
        assert!(matches!(
            Config::from_toml_str("default_shell = \"  \""),
            Err(ConfigError::Invalid(_))
        ));
    }
    #[test]
    fn oversized_file_is_rejected_without_reading_it_all() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        std::fs::write(&p, vec![b'#'; 1_048_577]).unwrap();
        assert!(matches!(
            Config::load(&p),
            Err(ConfigError::TooLarge {
                size: 1_048_577,
                ..
            })
        ));
    }
    #[test]
    fn missing_file_gives_defaults_without_error() {
        let dir = tempfile::tempdir().unwrap();
        let (c, err) = load_or_default(&dir.path().join("nope.toml"));
        assert_eq!(c, Config::default());
        assert!(err.is_none());
    }
    #[test]
    fn broken_file_gives_defaults_and_error() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        std::fs::write(&p, "scrollback_lines = \"many\"").unwrap();
        let (c, err) = load_or_default(&p);
        assert_eq!(c, Config::default());
        assert!(matches!(err, Some(ConfigError::Parse(_))));
    }
}
