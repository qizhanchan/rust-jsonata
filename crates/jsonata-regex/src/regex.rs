//! Compiled regular expression.

use crate::budget::Budget;
use crate::compile::{self, Compiled};
use crate::error::Error;
use crate::matcher;
use crate::parser;
use crate::scratch::Scratch;

/// A compiled JavaScript-semantics regular expression.
///
/// A `Regex` is immutable after construction, and is `Send + Sync`; each
/// thread that matches against it needs its own [`Scratch`].
#[derive(Debug)]
pub struct Regex {
    inner: Compiled,
}

impl Regex {
    /// Compiles `pattern` with ECMAScript flags (`i`, `m`, `s`, `u`, `g`,
    /// `y`; `g` is accepted and ignored because callers loop over matches).
    ///
    /// Invalid, unsupported, or oversized patterns return an [`Error`] with
    /// code `S0300` and a byte offset in the pattern.
    pub fn new(pattern: &[u8], flags: &[u8]) -> Result<Self, Error> {
        let ast = parser::parse_pattern(pattern, flags)?;
        let compiled = compile::compile(ast)?;
        Ok(Self { inner: compiled })
    }

    /// Finds the leftmost match starting at byte offset `from`.
    ///
    /// On success returns `Ok(true)` and exposes the match and groups through
    /// `scratch` ([`Scratch::match_span`], [`Scratch::group`]); on no match
    /// returns `Ok(false)`. If the shared step budget is exhausted the result
    /// is an [`Error`] with code `U1004`.
    ///
    /// A sticky (`y`) regex only attempts a match at exactly `from`.
    pub fn find_at(
        &self,
        text: &[u8],
        from: usize,
        scratch: &mut Scratch,
        budget: &mut Budget,
    ) -> Result<bool, Error> {
        matcher::find_at(&self.inner, text, from, scratch, budget)
    }

    /// Number of capturing groups (not counting group `0`, the whole match).
    pub fn group_count(&self) -> usize {
        self.inner.ngroups
    }

    /// Returns the 1-based capture group index for a named group, if present.
    pub fn group_index(&self, name: &[u8]) -> Option<usize> {
        self.inner.names.get(name).copied()
    }
}
