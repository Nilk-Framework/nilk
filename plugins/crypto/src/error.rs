use std::fmt;

/// What can go wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The operating system's random number generator failed. On Android
    /// and iOS this doesn't happen in practice.
    Random(String),
    /// Sealed data didn't open: the key or the associated data is wrong, or
    /// the data was changed, truncated or isn't sealed data at all. Which
    /// one is deliberately not said.
    Decrypt,
    /// A key or other input had the wrong length.
    Length {
        /// The length needed.
        expected: usize,
        /// The length given.
        got: usize,
    },
    /// A string wasn't valid hex.
    Hex,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Random(e) => write!(f, "no random numbers from the system: {e}"),
            Error::Decrypt => {
                f.write_str("the data did not decrypt: wrong key or associated data, or damaged")
            }
            Error::Length { expected, got } => write!(f, "expected {expected} bytes, got {got}"),
            Error::Hex => f.write_str("not valid hex"),
        }
    }
}

impl std::error::Error for Error {}
