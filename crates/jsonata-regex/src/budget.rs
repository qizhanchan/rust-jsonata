//! Caller-owned step budget shared by all matches of one evaluation.

use crate::error::Error;

/// Default number of matching steps.
///
/// This matches the reference implementation's `DefaultStepBudget`: about one
/// second of backtracking work in release builds, which is far above any
/// practical rule while still bounding hostile patterns.
pub const DEFAULT_STEPS: u64 = 100_000_000;

/// A step counter shared by all matches of one evaluation.
///
/// Every match call decrements the budget. When it is used up, the match fails
/// with error code `U1004`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Budget {
    remaining: u64,
    used: u64,
}

impl Budget {
    /// Creates a budget allowing `steps` matching steps.
    pub const fn new(steps: u64) -> Self {
        Self {
            remaining: steps,
            used: 0,
        }
    }

    /// Creates a budget with the default number of steps ([`DEFAULT_STEPS`]).
    pub const fn with_default() -> Self {
        Self::new(DEFAULT_STEPS)
    }

    /// Remaining steps.
    pub const fn remaining(&self) -> u64 {
        self.remaining
    }

    /// Steps consumed since creation or the last [`Budget::reset`].
    pub const fn steps(&self) -> u64 {
        self.used
    }

    /// Alias for [`Budget::steps`].
    pub const fn used(&self) -> u64 {
        self.used
    }

    /// Resets the remaining and consumed counters.
    pub fn reset(&mut self, steps: u64) {
        self.remaining = steps;
        self.used = 0;
    }

    /// Charges `n` steps, returning `U1004` if they are not available.
    pub(crate) fn charge(&mut self, n: u64) -> Result<(), Error> {
        self.used = self.used.saturating_add(n);
        if n > self.remaining {
            self.remaining = 0;
            return Err(Error::too_expensive());
        }
        self.remaining -= n;
        Ok(())
    }

    /// Charges one step.
    pub(crate) fn charge_one(&mut self) -> Result<(), Error> {
        if self.remaining == 0 {
            self.used = self.used.saturating_add(1);
            return Err(Error::too_expensive());
        }
        self.remaining -= 1;
        self.used = self.used.saturating_add(1);
        Ok(())
    }
}

impl Default for Budget {
    fn default() -> Self {
        Self::with_default()
    }
}
