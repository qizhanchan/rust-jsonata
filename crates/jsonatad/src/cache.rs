//! Small LRU cache of lazily recompiled old rule versions.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// Default number of compiled old versions kept in memory.
pub const DEFAULT_CACHE_CAPACITY: usize = 64;

struct CacheEntry<R> {
    rule: Arc<R>,
    used: u64,
}

struct CacheInner<R> {
    entries: HashMap<(Arc<str>, u64), CacheEntry<R>>,
    tick: u64,
}

/// Thread-safe LRU cache keyed by `(rule name, version)`.
///
/// Version numbers are never reused for a rule, so a cache entry can never
/// become stale for a later rule incarnation.
pub struct CompiledCache<R> {
    inner: Mutex<CacheInner<R>>,
    capacity: usize,
}

impl<R> CompiledCache<R> {
    /// Creates a cache holding at most `capacity` compiled rules.
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(CacheInner {
                entries: HashMap::new(),
                tick: 0,
            }),
            capacity,
        }
    }

    fn lock(&self) -> MutexGuard<'_, CacheInner<R>> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Looks up a compiled rule, refreshing its recency.
    pub fn get(&self, name: &str, version: u64) -> Option<Arc<R>> {
        let mut guard = self.lock();
        guard.tick = guard.tick.wrapping_add(1);
        let tick = guard.tick;
        let key = (Arc::<str>::from(name), version);
        let entry = guard.entries.get_mut(&key)?;
        entry.used = tick;
        Some(entry.rule.clone())
    }

    /// Inserts or replaces a compiled rule, evicting the least recently used
    /// entry when the cache is full.
    pub fn insert(&self, name: &str, version: u64, rule: Arc<R>) {
        if self.capacity == 0 {
            return;
        }
        let mut guard = self.lock();
        guard.tick = guard.tick.wrapping_add(1);
        let tick = guard.tick;
        let key = (Arc::<str>::from(name), version);
        if let Some(entry) = guard.entries.get_mut(&key) {
            entry.rule = rule;
            entry.used = tick;
            return;
        }
        if guard.entries.len() >= self.capacity {
            let oldest = guard
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                guard.entries.remove(&oldest);
            }
        }
        guard.entries.insert(key, CacheEntry { rule, used: tick });
    }

    /// Removes every cached version of `name`.
    pub fn remove_rule(&self, name: &str) {
        let mut guard = self.lock();
        guard
            .entries
            .retain(|(key_name, _), _| key_name.as_ref() != name);
    }

    /// Number of cached entries (for tests and diagnostics).
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lock().entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_least_recently_used() {
        let cache = CompiledCache::new(2);
        cache.insert("a", 1, Arc::new(1u32));
        cache.insert("b", 1, Arc::new(2u32));
        assert_eq!(*cache.get("a", 1).unwrap(), 1);
        cache.insert("c", 1, Arc::new(3u32));
        assert!(cache.get("b", 1).is_none());
        assert_eq!(*cache.get("a", 1).unwrap(), 1);
        assert_eq!(*cache.get("c", 1).unwrap(), 3);
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn versions_and_rule_names_are_distinct_keys() {
        let cache = CompiledCache::new(8);
        cache.insert("Order", 1, Arc::new(1u32));
        cache.insert("order", 1, Arc::new(2u32));
        cache.insert("Order", 2, Arc::new(3u32));
        assert_eq!(*cache.get("Order", 1).unwrap(), 1);
        assert_eq!(*cache.get("order", 1).unwrap(), 2);
        assert_eq!(*cache.get("Order", 2).unwrap(), 3);
        cache.remove_rule("Order");
        assert!(cache.get("Order", 1).is_none());
        assert!(cache.get("Order", 2).is_none());
        assert_eq!(*cache.get("order", 1).unwrap(), 2);
    }

    #[test]
    fn zero_capacity_stores_nothing() {
        let cache = CompiledCache::<u32>::new(0);
        cache.insert("a", 1, Arc::new(1));
        assert!(cache.get("a", 1).is_none());
    }
}
