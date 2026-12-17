//! Parser error types and stable error codes.

use std::fmt;

/// Stable JSONata parser error code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// Unterminated string literal (`S0101`).
    S0101,
    /// Numeric literal overflows or is invalid (`S0102`).
    S0102,
    /// Illegal string escape sequence (`S0103`).
    S0103,
    /// Malformed `\u` escape (`S0104`).
    S0104,
    /// Unterminated backtick-quoted name (`S0105`).
    S0105,
    /// Unterminated block comment (`S0106`).
    S0106,
    /// Unterminated template string (`S0107`).
    S0107,
    /// Stray unescaped `}` in template text (`S0108`).
    S0108,
    /// Unexpected token after a complete expression (`S0201`).
    S0201,
    /// Unexpected token where another symbol was required (`S0202`).
    S0202,
    /// Unexpected end of input (`S0203`).
    S0203,
    /// Unrecognized operator token (`S0204`).
    S0204,
    /// Unsupported token type (`S0205`).
    S0205,
    /// Unsupported AST node type (`S0206`).
    S0206,
    /// Unexpected end of input expression (`S0207`).
    S0207,
    /// Lambda parameter is not a variable (`S0208`).
    S0208,
    /// Predicate applied to a grouped expression (`S0209`).
    S0209,
    /// Nested group-by clause (`S0210`).
    S0210,
    /// Symbol cannot be used in this prefix/infix position (`S0211`).
    S0211,
    /// Assignment target is not a variable (`S0212`).
    S0212,
    /// Number or literal used as a path step (`S0213`).
    S0213,
    /// Focus/index binding target is not a variable (`S0214`).
    S0214,
    /// Focus binding after a predicate or stage (`S0215`).
    S0215,
    /// Focus binding after order-by (`S0216`).
    S0216,
    /// Parent operator cannot be resolved at this position (`S0217`).
    S0217,
    /// Empty regular expression literal (`S0301`).
    S0301,
    /// Unterminated regular expression literal (`S0302`).
    S0302,
    /// Type parameter applied to an unsupported signature type (`S0401`).
    S0401,
    /// Parameterized type inside a signature choice (`S0402`).
    S0402,
    /// Memory limit exceeded (`U1002`).
    U1002,
    /// Expression nesting or ancestry work too deep (`U1003`).
    U1003,
}

impl ErrorCode {
    /// Returns the four-character error code string (for example `"S0201"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::S0101 => "S0101",
            ErrorCode::S0102 => "S0102",
            ErrorCode::S0103 => "S0103",
            ErrorCode::S0104 => "S0104",
            ErrorCode::S0105 => "S0105",
            ErrorCode::S0106 => "S0106",
            ErrorCode::S0107 => "S0107",
            ErrorCode::S0108 => "S0108",
            ErrorCode::S0201 => "S0201",
            ErrorCode::S0202 => "S0202",
            ErrorCode::S0203 => "S0203",
            ErrorCode::S0204 => "S0204",
            ErrorCode::S0205 => "S0205",
            ErrorCode::S0206 => "S0206",
            ErrorCode::S0207 => "S0207",
            ErrorCode::S0208 => "S0208",
            ErrorCode::S0209 => "S0209",
            ErrorCode::S0210 => "S0210",
            ErrorCode::S0211 => "S0211",
            ErrorCode::S0212 => "S0212",
            ErrorCode::S0213 => "S0213",
            ErrorCode::S0214 => "S0214",
            ErrorCode::S0215 => "S0215",
            ErrorCode::S0216 => "S0216",
            ErrorCode::S0217 => "S0217",
            ErrorCode::S0301 => "S0301",
            ErrorCode::S0302 => "S0302",
            ErrorCode::S0401 => "S0401",
            ErrorCode::S0402 => "S0402",
            ErrorCode::U1002 => "U1002",
            ErrorCode::U1003 => "U1003",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A JSON-like value carried by an error's `token` or `value` field.
///
/// Strings are owned WTF-8 bytes so errors do not borrow the parsed program.
#[derive(Clone, Debug, PartialEq)]
pub enum ErrorValue {
    /// A string, stored as WTF-8 bytes.
    String(Vec<u8>),
    /// A JavaScript-style number (counterpart of the reference's JS number).
    Number(f64),
    /// A boolean.
    Bool(bool),
    /// JSON `null`.
    Null,
    /// A regular expression token (serialized as `{}` by the CLI).
    Regex,
}

impl ErrorValue {
    /// Builds a string value from UTF-8/WTF-8 bytes.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Self {
        ErrorValue::String(bytes.to_vec())
    }
}

/// A parse, signature, or AST-processing error.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    /// Stable error code.
    pub code: ErrorCode,
    /// UTF-16 code unit offset in the source, when the reference reports one.
    pub position: Option<u32>,
    /// Token value associated with the error, when present.
    pub token: Option<ErrorValue>,
    /// Secondary value associated with the error, when present.
    pub value: Option<ErrorValue>,
}

impl Error {
    /// Creates an error with a code and optional position.
    pub(crate) fn new(code: ErrorCode, position: Option<u32>) -> Self {
        Error {
            code,
            position,
            token: None,
            value: None,
        }
    }

    /// Creates an error with code and position.
    pub(crate) fn at(code: ErrorCode, position: u32) -> Self {
        Error::new(code, Some(position))
    }

    /// Adds or replaces the token field.
    pub(crate) fn with_token(mut self, token: ErrorValue) -> Self {
        self.token = Some(token);
        self
    }

    /// Adds or replaces the value field.
    pub(crate) fn with_value(mut self, value: ErrorValue) -> Self {
        self.value = Some(value);
        self
    }

    /// Returns the error code string.
    pub const fn code_str(&self) -> &'static str {
        self.code.as_str()
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code.as_str())?;
        if let Some(token) = &self.token {
            match token {
                ErrorValue::String(bytes) => {
                    write!(f, ": token {bytes:?}")?;
                }
                ErrorValue::Number(n) => write!(f, ": token {n}")?,
                ErrorValue::Bool(b) => write!(f, ": token {b}")?,
                ErrorValue::Null => f.write_str(": token null")?,
                ErrorValue::Regex => f.write_str(": token regex")?,
            }
        }
        if let Some(position) = self.position {
            write!(f, " at position {position}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
