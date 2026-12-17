#![forbid(unsafe_code)]
//! `$formatNumber`, `$formatInteger`, `$formatDateTime` and their parsing
//! counterparts (`$parseInteger`, `$parseDateTime`).
//!
//! The functions implement the XPath 3.1 F&O picture-string rules as JSONata
//! defines them. Strings are handled as WTF-8 bytes because input may contain
//! lone surrogates; output is appended to the caller's buffer.

mod datetime;
mod datetime_parse;
mod decimal;
mod integer;
mod number;
mod rope;
mod runes;
mod smallbuf;
mod words;

use std::fmt;

pub use datetime_parse::DateTimePicture;
pub use integer::IntegerPicture;
pub use number::{NumberOptions, NumberPicture};
use runes::runes_to_bytes;

use jsonata_value::{Store, Val};

/// The maximum size of an expanded number or date/time result.
pub(crate) const MAX_FORMAT_CHARS: usize = 2_000_000;

/// A formatting or parsing error.
///
/// `code` is the JSONata error code such as `D3080` or `D3110`; `value` holds
/// the offending token when the reference includes one, otherwise it is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// JSONata error code.
    pub code: &'static str,
    /// Offending value text (WTF-8 bytes), or empty.
    pub value: Vec<u8>,
}

impl Error {
    pub(crate) fn code(code: &'static str) -> Self {
        Error {
            code,
            value: Vec::new(),
        }
    }

    pub(crate) fn with_value(code: &'static str, value: Vec<u32>) -> Self {
        Error {
            code,
            value: runes_to_bytes(&value),
        }
    }

    pub(crate) fn from_value_error(err: jsonata_value::Error) -> Self {
        Error {
            code: err.code_str(),
            value: Vec::new(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code)?;
        if !self.value.is_empty() {
            f.write_str(": ")?;
            f.write_str(&String::from_utf8_lossy(&self.value))?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}

/// Formats `value` with an XPath number picture.
///
/// This parses `picture` on every call. Callers that format repeatedly with
/// the same picture should cache a [`NumberPicture`].
pub fn format_number(
    store: &Store,
    value: Val,
    picture: &[u8],
    options: &NumberOptions,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let parsed = NumberPicture::parse(picture, options)?;
    parsed.format(store, value, out)
}

/// Formats a number as an integer using an XPath integer picture.
pub fn format_integer(
    store: &Store,
    value: Val,
    picture: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    integer::format_integer(store, value, picture, out)
}

/// Parses an integer from text using an XPath integer picture.
pub fn parse_integer(store: &mut Store, text: &[u8], picture: &[u8]) -> Result<Val, Error> {
    integer::parse_integer(store, text, picture)
}

/// Formats milliseconds since the Unix epoch.
///
/// `picture` of `None` selects the ISO 8601 default format; `timezone` is an
/// optional numeric offset such as `+0530`.
pub fn format_datetime(
    millis: i64,
    picture: Option<&[u8]>,
    timezone: Option<&[u8]>,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let parsed = DateTimePicture::parse(picture)?;
    parsed.format(millis, timezone, out)
}

/// Parses a timestamp into milliseconds since the Unix epoch.
///
/// `picture` of `None` selects the ISO 8601 default syntax. Missing date
/// components come from `now_millis`. `Ok(None)` means the text does not match
/// the picture (JSONata undefined). A timestamp without a timezone offset is
/// read as UTC.
pub fn parse_datetime(
    text: &[u8],
    picture: Option<&[u8]>,
    now_millis: i64,
) -> Result<Option<i64>, Error> {
    let parsed = DateTimePicture::parse(picture)?;
    parsed.parse_text(text, now_millis)
}
