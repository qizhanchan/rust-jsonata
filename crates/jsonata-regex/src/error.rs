//! Error type and error codes.

use std::fmt;

/// Error code for an invalid or oversized regular expression.
pub const CODE_SYNTAX: &str = "S0300";
/// Error code returned when a match exhausts its step budget.
pub const CODE_TOO_EXPENSIVE: &str = "U1004";

/// Coarse category of a [`Error`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The pattern or flags are invalid, unsupported, or too large.
    Syntax,
    /// Matching exceeded the caller-provided step budget.
    TooExpensive,
}

/// A regular expression compilation or execution error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error {
    /// The stable error code: `"S0300"` or `"U1004"`.
    pub code: &'static str,
    /// Byte offset in the pattern for syntax errors; zero otherwise.
    pub offset: usize,
    /// Whether this is a syntax or budget error.
    pub kind: ErrorKind,
    /// A short human-readable description without the code prefix.
    pub message: &'static str,
}

impl Error {
    pub(crate) const fn syntax(offset: usize, message: &'static str) -> Self {
        Self {
            code: CODE_SYNTAX,
            offset,
            kind: ErrorKind::Syntax,
            message,
        }
    }

    pub(crate) const fn too_expensive() -> Self {
        Self {
            code: CODE_TOO_EXPENSIVE,
            offset: 0,
            kind: ErrorKind::TooExpensive,
            message: "regular expression is too expensive",
        }
    }

    /// The stable error code: `"S0300"` or `"U1004"`.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Byte offset in the pattern for syntax errors; zero otherwise.
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// Coarse category of the error.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Human-readable description without the code prefix.
    pub fn message(&self) -> &'static str {
        self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)?;
        if self.kind == ErrorKind::Syntax {
            write!(f, " at offset {}", self.offset)?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
