//! The boundary between the HTTP service and the JSONata engine.
//!
//! Everything in this crate depends only on the small [`Engine`] trait and the
//! plain data types in this module, so a test engine (or an embedded engine)
//! can be plugged in without touching the HTTP, storage, or worker code.

use std::sync::Arc;
use std::time::Duration;

/// Limits applied to one evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Wall-clock limit for a single evaluation.
    pub time: Duration,
    /// Memory byte limit for a single evaluation.
    pub memory: usize,
}

/// Which stage produced an [`EngineError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorPhase {
    /// An expression failed to compile (HTTP 400).
    Compile,
    /// The input or bindings JSON could not be decoded (HTTP 400).
    Input,
    /// Evaluation failed or hit a runtime limit (HTTP 422).
    Evaluate,
}

/// An error reported by the engine, ready to be put on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineError {
    /// Machine-readable JSONata error code.
    pub code: String,
    /// Human-readable message.
    pub message: String,
    /// Optional source position (UTF-16 code units).
    pub position: Option<i64>,
    /// Optional token at the error position.
    pub token: Option<String>,
    /// Stage that reported the error.
    pub phase: ErrorPhase,
}

impl EngineError {
    /// Convenience constructor for an expression compile error.
    pub fn compile(
        code: impl Into<String>,
        message: impl Into<String>,
        position: Option<i64>,
        token: Option<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            position,
            token,
            phase: ErrorPhase::Compile,
        }
    }

    /// Convenience constructor for an invalid input/bindings error.
    pub fn input(
        code: impl Into<String>,
        message: impl Into<String>,
        position: Option<i64>,
        token: Option<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            position,
            token,
            phase: ErrorPhase::Input,
        }
    }

    /// Convenience constructor for an evaluation error.
    pub fn evaluation(
        code: impl Into<String>,
        message: impl Into<String>,
        position: Option<i64>,
        token: Option<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            position,
            token,
            phase: ErrorPhase::Evaluate,
        }
    }
}

/// The engine boundary used by the service.
///
/// Compilation returns a shareable compiled rule; evaluations run in a
/// per-worker [`Session`](Engine::Session) and never share mutable engine
/// state across threads. Implementations may assume the server serialises all
/// calls to a given session on one worker thread.
pub trait Engine: Send + Sync + 'static {
    /// Compiles, immutable, shareable rule representation.
    type Rule: Send + Sync + 'static;
    /// Per-worker mutable evaluation state.
    type Session: 'static;

    /// Compiles one expression.
    fn compile(&self, expression: &[u8]) -> Result<Arc<Self::Rule>, EngineError>;

    /// Creates a fresh session for a worker thread.
    fn new_session(&self) -> Self::Session;

    /// Evaluates a compiled rule in `session`.
    ///
    /// `input` and `bindings` are raw JSON bytes. Empty `input` means the
    /// input value is `undefined`; `bindings`, when present, is a JSON object.
    /// `Ok(None)` means the result is undefined. Otherwise the returned bytes
    /// borrow the session's output buffer.
    fn evaluate<'a>(
        &self,
        session: &'a mut Self::Session,
        rule: &Self::Rule,
        input: &[u8],
        bindings: Option<&[u8]>,
        limits: Limits,
    ) -> Result<Option<&'a [u8]>, EngineError>;
}
