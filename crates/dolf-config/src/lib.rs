//! Configuration schema, loading, validation and defaults.
#![forbid(unsafe_code)]

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub mod state;

use serde::Deserialize;

/// Scrollback length used when the configuration does not set one.
pub const DEFAULT_SCROLLBACK: u32 = 10_000;
/// Largest accepted `scrollback_lines` value. Must equal `dolf_term::MAX_SCROLLBACK_LINES` (the
/// terminal's own cap); a const assertion in `dolf-probe` enforces it.
pub const MAX_SCROLLBACK: u32 = 100_000;
/// Longest accepted `starting_directory`, in characters.
pub const MAX_STARTING_DIRECTORY_CHARS: usize = 4096;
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
    /// Working directory of new sessions, if set: an absolute path without control or
    /// bidirectional-override characters, at most [`MAX_STARTING_DIRECTORY_CHARS`] long. Whether
    /// it exists is checked when a session starts, not here.
    pub starting_directory: Option<PathBuf>,
    /// Whether Agent usage reads the logs the agents leave on this computer.
    pub agent_usage: bool,
    /// Whether each shell says its folder and when a command ends, with a hook in its prompt.
    pub shell_integration: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scrollback_lines: DEFAULT_SCROLLBACK,
            clipboard: ClipboardSetting::CopyOnly,
            default_shell: None,
            starting_directory: None,
            agent_usage: true,
            shell_integration: true,
        }
    }
}

/// Parser message that may quote configuration content; its `Debug` output is redacted.
///
/// Read it only through [`ConfigError::detail`], for UI display, never for logging.
#[derive(Clone, PartialEq, Eq)]
pub struct ParseDetail(String);

impl std::fmt::Debug for ParseDetail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ParseDetail(<redacted>)")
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
    /// The content is not valid TOML for this schema. The message never contains file content.
    #[error("{}", parse_display(*line, *column))]
    Parse {
        /// 1-based line of the error, when known.
        line: Option<usize>,
        /// 1-based column of the error, when known.
        column: Option<usize>,
        /// Parser message, which may quote file content (redacted in `Debug`).
        detail: ParseDetail,
    },
    /// A value parsed but violates a constraint.
    #[error("invalid configuration: {0}")]
    Invalid(String),
}

fn parse_display(line: Option<usize>, column: Option<usize>) -> String {
    match (line, column) {
        (Some(l), Some(c)) => format!("invalid config at line {l}, column {c}"),
        _ => "invalid config".to_owned(),
    }
}

impl ConfigError {
    /// Parser detail for a [`ConfigError::Parse`] error (it may quote file content).
    ///
    /// For display in the UI only, never log.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Parse { detail, .. } => Some(&detail.0),
            _ => None,
        }
    }

    pub(crate) fn from_toml(err: &toml::de::Error, input: &str) -> Self {
        let (line, column) =
            err.span()
                .and_then(|span| input.get(..span.start))
                .map_or((None, None), |upto| {
                    let line = upto.matches('\n').count() + 1;
                    let column = upto.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
                    (Some(line), Some(column))
                });
        Self::Parse {
            line,
            column,
            detail: ParseDetail(err.message().to_owned()),
        }
    }
}

impl Config {
    /// Parses and validates a TOML document. An empty document yields the defaults.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Parse`] for malformed or unknown content and
    /// [`ConfigError::Invalid`] for values that violate a constraint.
    pub fn from_toml_str(s: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(s).map_err(|e| ConfigError::from_toml(&e, s))?;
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
        let file = fs::File::open(path).map_err(io_err)?;
        let size = file.metadata().map_err(io_err)?.len();
        let too_large = || ConfigError::TooLarge {
            path: path.to_path_buf(),
            size,
        };
        if size > MAX_CONFIG_BYTES {
            return Err(too_large());
        }
        // The file may grow after the metadata check: never read more than the limit plus one byte.
        let mut text = String::new();
        file.take(MAX_CONFIG_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(io_err)?;
        if text.len() as u64 > MAX_CONFIG_BYTES {
            return Err(ConfigError::TooLarge {
                path: path.to_path_buf(),
                size: text.len() as u64,
            });
        }
        Self::from_toml_str(&text)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if self.scrollback_lines > MAX_SCROLLBACK {
            return Err(ConfigError::Invalid(format!(
                "scrollback_lines exceeds {MAX_SCROLLBACK}"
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
        if let Some(dir) = &self.starting_directory {
            validate_starting_directory(dir)?;
        }
        Ok(())
    }
}

/// Characters that reorder text and could disguise a path (bidirectional overrides/isolates).
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Checks `dir` as a `starting_directory` (also used for the recent folders of `state.toml` and
/// the folder chosen in New session): valid Unicode, at most
/// [`MAX_STARTING_DIRECTORY_CHARS`] characters, no control or bidirectional characters, and
/// absolute. The messages never contain the path (it is user data).
///
/// # Errors
/// [`ConfigError::Invalid`] naming the rule `dir` breaks.
pub fn validate_starting_directory(dir: &Path) -> Result<(), ConfigError> {
    let invalid = |why: &str| Err(ConfigError::Invalid(format!("starting_directory {why}")));
    let Some(text) = dir.to_str() else {
        return invalid("must be valid Unicode");
    };
    if text.chars().count() > MAX_STARTING_DIRECTORY_CHARS {
        return invalid(&format!(
            "exceeds {MAX_STARTING_DIRECTORY_CHARS} characters"
        ));
    }
    if text.chars().any(|c| c.is_control() || is_bidi_control(c)) {
        return invalid("contains control characters");
    }
    if !dir.is_absolute() {
        return invalid("must be an absolute path");
    }
    Ok(())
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
    fn agent_usage_is_on_unless_turned_off() {
        assert!(Config::default().agent_usage);
        let off = Config::from_toml_str("agent_usage = false").unwrap();
        assert!(!off.agent_usage);
        assert!(Config::from_toml_str("agent_usage = 0").is_err());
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
            Err(ConfigError::Parse { .. })
        ));
    }
    #[test]
    fn unknown_clipboard_mode_is_rejected() {
        assert!(matches!(
            Config::from_toml_str("clipboard = \"copy-and-paste\""),
            Err(ConfigError::Parse { .. })
        ));
    }
    #[test]
    fn parse_error_display_does_not_echo_content() {
        let err = Config::from_toml_str("scrollback_lines = \"secret-value\"").unwrap_err();
        let shown = err.to_string();
        assert!(!shown.contains("secret-value"), "{shown}");
        assert!(shown.contains("line 1"), "{shown}");
    }
    #[test]
    fn parse_error_debug_does_not_echo_content() {
        let err = Config::from_toml_str("scrollback_lines = \"secret-value\"").unwrap_err();
        assert!(!format!("{err:?}").contains("secret-value"), "{err:?}");
        assert!(err.detail().unwrap().contains("secret-value"));
    }
    #[test]
    fn invalid_messages_do_not_echo_values() {
        let err = Config::from_toml_str("scrollback_lines = 123456").unwrap_err();
        assert!(!err.to_string().contains("123456"), "{err}");
    }
    #[test]
    fn empty_default_shell_is_invalid() {
        assert!(matches!(
            Config::from_toml_str("default_shell = \"  \""),
            Err(ConfigError::Invalid(_))
        ));
    }
    #[test]
    fn starting_directory_accepts_an_absolute_path() {
        let c = Config::from_toml_str(r"starting_directory = 'C:\Work\projects'").unwrap();
        assert_eq!(
            c.starting_directory.as_deref(),
            Some(Path::new(r"C:\Work\projects"))
        );
        assert_eq!(Config::default().starting_directory, None);
    }
    #[test]
    fn starting_directory_must_be_absolute() {
        for bad in ["projects", r"..\x", r"\no-drive", "C:relative"] {
            let err = Config::from_toml_str(&format!("starting_directory = '{bad}'")).unwrap_err();
            assert!(matches!(err, ConfigError::Invalid(_)), "{bad}: {err:?}");
        }
    }
    #[test]
    fn starting_directory_rejects_controls_and_empty() {
        // TOML basic strings: `\\` is one backslash, `\u0007` a BEL and `\n` a newline.
        for bad in [
            r#""C:\\a\u0007b""#,
            r#""C:\\a\nb""#,
            r#""C:\\a\u202eb""#,
            "''",
        ] {
            let err = Config::from_toml_str(&format!("starting_directory = {bad}")).unwrap_err();
            assert!(matches!(err, ConfigError::Invalid(_)), "{bad}: {err:?}");
        }
    }
    #[test]
    fn starting_directory_length_is_limited() {
        let ok = format!(r"C:\{}", "a".repeat(MAX_STARTING_DIRECTORY_CHARS - 3));
        assert!(Config::from_toml_str(&format!("starting_directory = '{ok}'")).is_ok());
        let long = format!(r"C:\{}", "a".repeat(MAX_STARTING_DIRECTORY_CHARS - 2));
        let err = Config::from_toml_str(&format!("starting_directory = '{long}'")).unwrap_err();
        assert!(matches!(err, ConfigError::Invalid(_)), "{err:?}");
        assert!(!err.to_string().contains("aaaa"), "{err}");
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
        assert!(matches!(err, Some(ConfigError::Parse { .. })));
    }
}
