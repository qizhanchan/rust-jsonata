//! Evaluation profiles selecting optional extension behaviour.

/// Selects optional extension behaviour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    /// Standard JSONata semantics.
    #[default]
    Standard,
    /// Decimal arithmetic in `$sum`.
    Decimal,
}
