//! JavaScript-semantics backtracking regular expressions with a step budget.
//!
//! Supported syntax is ECMAScript regular expressions with the `i`, `m`,
//! `s`, `u`, `g`, and `y` flags (`g` is accepted and ignored; callers loop
//! over matches). The regex supports greedy and lazy quantifiers, captures
//! reset on every loop iteration, empty-iteration checks, backreferences
//! (including forward and unmatched groups), lookahead, lookbehind, named
//! groups and named backreferences, character classes and escapes, word
//! boundaries, Annex B leniency without `u`, and strict parsing with `u`.
//!
//! Text is UTF-8/WTF-8 bytes; lone surrogates and invalid bytes are handled
//! without panicking. Without `u`, a non-BMP code point counts as one
//! character (unlike JavaScript's UTF-16 code units). All offsets are byte
//! offsets. Matching uses an explicit stack and a caller-owned [`Budget`]
//! (shared across all matches of one evaluation) so hostile patterns fail
//! with `U1004` rather than running unbounded.
#![forbid(unsafe_code)]

mod budget;
mod compile;
mod error;
mod matcher;
mod meta;
mod parser;
mod regex;
mod scratch;
mod utf8;

pub use budget::{Budget, DEFAULT_STEPS};
pub use error::{CODE_SYNTAX, CODE_TOO_EXPENSIVE, Error, ErrorKind};
pub use regex::Regex;
pub use scratch::Scratch;
