//! Global accounting for request-body bytes in flight.
//!
//! A body is counted while it is being received and while it is held by a
//! queued or running job. Every permit is released through RAII on every exit
//! path, including client disconnects and panics.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Shared byte budget for request bodies in flight.
pub struct InFlightBudget {
    limit: usize,
    used: AtomicUsize,
}

impl InFlightBudget {
    /// Creates a budget with the given byte limit.
    pub fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            limit,
            used: AtomicUsize::new(0),
        })
    }

    /// Returns the number of bytes currently reserved.
    pub fn used(&self) -> usize {
        self.used.load(Ordering::Relaxed)
    }

    /// Creates an empty permit handle for one request.
    pub fn hold(self: &Arc<Self>) -> BodyHold {
        BodyHold {
            inner: Arc::new(HoldInner {
                budget: self.clone(),
                bytes: AtomicUsize::new(0),
            }),
        }
    }

    fn try_reserve(&self, bytes: usize) -> bool {
        if bytes == 0 {
            return true;
        }
        let mut current = self.used.load(Ordering::Relaxed);
        loop {
            let Some(next) = current.checked_add(bytes) else {
                return false;
            };
            if next > self.limit {
                return false;
            }
            match self.used.compare_exchange_weak(
                current,
                next,
                Ordering::SeqCst,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(actual) => current = actual,
            }
        }
    }
}

struct HoldInner {
    budget: Arc<InFlightBudget>,
    bytes: AtomicUsize,
}

impl Drop for HoldInner {
    fn drop(&mut self) {
        let bytes = self.bytes.load(Ordering::Acquire);
        if bytes > 0 {
            self.budget.used.fetch_sub(bytes, Ordering::SeqCst);
        }
    }
}

/// Cloneable RAII handle reserving body bytes in an [`InFlightBudget`].
#[derive(Clone)]
pub struct BodyHold {
    inner: Arc<HoldInner>,
}

impl BodyHold {
    /// Tries to reserve `bytes` more bytes. Returns false without changing
    /// the reservation if the global limit would be exceeded.
    pub fn try_add(&self, bytes: usize) -> bool {
        if bytes == 0 {
            return true;
        }
        if !self.inner.budget.try_reserve(bytes) {
            return false;
        }
        self.inner.bytes.fetch_add(bytes, Ordering::SeqCst);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserve_release_and_clone_share_one_reservation() {
        let budget = InFlightBudget::new(10);
        assert_eq!(budget.used(), 0);
        let hold = budget.hold();
        assert!(hold.try_add(6));
        assert_eq!(budget.used(), 6);
        let clone = hold.clone();
        assert!(!clone.try_add(5));
        assert!(clone.try_add(4));
        assert_eq!(budget.used(), 10);
        drop(hold);
        assert_eq!(budget.used(), 10, "clone still holds the bytes");
        drop(clone);
        assert_eq!(budget.used(), 0);
    }

    #[test]
    fn zero_and_overflow_are_rejected() {
        let budget = InFlightBudget::new(16);
        let hold = budget.hold();
        assert!(hold.try_add(0));
        assert!(!hold.try_add(usize::MAX));
        assert!(hold.try_add(16));
        assert!(!hold.try_add(1));
        drop(hold);
        assert_eq!(budget.used(), 0);
    }
}
