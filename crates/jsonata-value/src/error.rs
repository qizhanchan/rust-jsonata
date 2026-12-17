//! Error type shared by the value layer.

use std::fmt;

/// The error category of a value-layer failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// Invalid JSON syntax (code `D2001`).
    Json,
    /// The store's byte limit would be exceeded (code `U1002`).
    Limit,
    /// A value is nested deeper than the allowed 1000 levels (code `U1003`).
    Depth,
    /// The operation is invalid for the store's current state (code `U1005`).
    State,
}

impl ErrorCode {
    /// Returns the string form of the error code.
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::Json => "D2001",
            ErrorCode::Limit => "U1002",
            ErrorCode::Depth => "U1003",
            ErrorCode::State => "U1005",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A value-layer error.
///
/// `offset` is the byte offset in the JSON input for syntax errors and for
/// depth errors discovered while decoding; it is `None` otherwise. `limit` is
/// the configured byte limit for limit errors and zero for other errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error {
    /// Error category.
    pub code: ErrorCode,
    /// Byte offset in the input, when applicable.
    pub offset: Option<usize>,
    /// Configured byte limit, for limit errors; zero otherwise.
    pub limit: usize,
    /// Short human-readable description.
    pub message: &'static str,
}

impl Error {
    /// Creates a JSON syntax error at `offset`.
    pub const fn json(offset: usize, message: &'static str) -> Self {
        Error {
            code: ErrorCode::Json,
            offset: Some(offset),
            limit: 0,
            message,
        }
    }

    /// Creates a memory limit error for `limit`.
    pub const fn limit(limit: usize) -> Self {
        Error {
            code: ErrorCode::Limit,
            offset: None,
            limit,
            message: "memory limit exceeded",
        }
    }

    /// Creates a depth error, optionally with a JSON input offset.
    pub const fn depth(offset: Option<usize>) -> Self {
        Error {
            code: ErrorCode::Depth,
            offset,
            limit: 0,
            message: "value nesting too deep",
        }
    }

    /// Creates an invalid-state error.
    pub const fn state(message: &'static str) -> Self {
        Error {
            code: ErrorCode::State,
            offset: None,
            limit: 0,
            message,
        }
    }

    /// Returns the error code as a string.
    pub const fn code_str(&self) -> &'static str {
        self.code.as_str()
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code.as_str())?;
        if !self.message.is_empty() {
            f.write_str(": ")?;
            f.write_str(self.message)?;
        }
        if let Some(offset) = self.offset {
            write!(f, " at offset {offset}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
