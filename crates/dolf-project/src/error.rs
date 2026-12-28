/// Why something could not be read. It never says what: a path, a branch or a line of a file
/// would end in the log (D24).
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Error {
    #[error("a file could not be read")]
    Io,
    #[error("a link, or something that is only in the cloud")]
    Elsewhere,
    #[error("longer than what is read")]
    TooLong,
    #[error("damaged data")]
    Damaged,
    #[error("a kind of repository or of file that is not supported")]
    Unsupported,
    #[error("an object is not in this computer")]
    Missing,
    #[error("out of time")]
    Late,
    #[error("cancelled")]
    Cancelled,
}

pub(crate) type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    /// Whether nothing else is to be tried: the reading itself ends.
    pub(crate) fn ends(self) -> bool {
        matches!(self, Error::Late | Error::Cancelled)
    }
}
