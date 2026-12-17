//! Reusable string-keyed map used by grouping and tuple evaluation.

use jsonata_value::{Store, Str};

use crate::state::EMPTY;

#[derive(Clone, Copy, Debug)]
pub(crate) struct StrMapEntry {
    pub(crate) hash: u64,
    pub(crate) key: Str,
    pub(crate) val: u32,
}

/// Open-addressing map from stored string handles to `u32` values.
///
/// The table owns only its index/entry vectors, which are retained across
/// evaluations; keys live in the evaluation `Store` and are compared through
/// it, so clearing per evaluation does not allocate.
#[derive(Default)]
pub(crate) struct StrMap {
    slots: Vec<u32>,
    used_slots: Vec<u32>,
    entries: Vec<StrMapEntry>,
}

impl StrMap {
    pub(crate) fn clear(&mut self) {
        for &slot in &self.used_slots {
            if let Some(cell) = self.slots.get_mut(slot as usize) {
                *cell = EMPTY;
            }
        }
        self.used_slots.clear();
        self.entries.clear();
    }

    fn ensure(&mut self, store: &Store) {
        let want = (self.entries.len() + 1).saturating_mul(2).max(32);
        if self.slots.len() >= want {
            return;
        }
        let mut cap = self.slots.len().max(32);
        while cap < want {
            cap = cap.saturating_mul(2);
        }
        self.slots.clear();
        self.slots.resize(cap, EMPTY);
        self.used_slots.clear();
        let mask = cap - 1;
        for (i, e) in self.entries.iter().enumerate() {
            let mut slot = (e.hash as usize) & mask;
            while self.slots.get(slot).copied() != Some(EMPTY) {
                slot = (slot + 1) & mask;
            }
            if let Some(cell) = self.slots.get_mut(slot) {
                *cell = i as u32;
            }
            self.used_slots.push(slot as u32);
        }
        let _ = store;
    }

    fn find(&self, store: &Store, hash: u64, key: Str) -> Option<usize> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut slot = (hash as usize) & mask;
        let target = store.bytes(key);
        loop {
            let idx = *self.slots.get(slot)?;
            if idx == EMPTY {
                return None;
            }
            let e = self.entries.get(idx as usize)?;
            if e.hash == hash && e.key.len() == key.len() && store.bytes(e.key) == target {
                return Some(idx as usize);
            }
            slot = (slot + 1) & mask;
        }
    }

    pub(crate) fn get(&self, store: &Store, key: Str, hash: u64) -> Option<u32> {
        self.find(store, hash, key)
            .and_then(|i| self.entries.get(i).map(|e| e.val))
    }

    /// Inserts a key the caller has already checked is absent.
    pub(crate) fn insert_new(&mut self, store: &Store, key: Str, hash: u64, val: u32) {
        self.ensure(store);
        let mask = self.slots.len() - 1;
        let mut slot = (hash as usize) & mask;
        while self.slots.get(slot).copied() != Some(EMPTY) {
            slot = (slot + 1) & mask;
        }
        if let Some(cell) = self.slots.get_mut(slot) {
            *cell = self.entries.len() as u32;
        }
        self.used_slots.push(slot as u32);
        self.entries.push(StrMapEntry { hash, key, val });
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.slots.capacity() * std::mem::size_of::<u32>()
            + self.used_slots.capacity() * std::mem::size_of::<u32>()
            + self.entries.capacity() * std::mem::size_of::<StrMapEntry>()
    }
}

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};

/// Pool of reusable [`StrMap`] objects.
pub(crate) struct StrMapPool {
    free: RefCell<Vec<StrMap>>,
}

impl StrMapPool {
    pub(crate) const fn new() -> Self {
        StrMapPool {
            free: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn take(&self) -> StrMapGuard<'_> {
        let mut free = self.free.borrow_mut();
        let map = free.pop().unwrap_or_default();
        drop(free);
        StrMapGuard { pool: self, map }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.free.borrow().iter().map(StrMap::retained_bytes).sum()
    }

    pub(crate) fn shrink(&self, max_bytes: usize) {
        let mut free = self.free.borrow_mut();
        let mut total: usize = free.iter().map(StrMap::retained_bytes).sum();
        while total > max_bytes {
            if let Some(m) = free.pop() {
                total = total.saturating_sub(m.retained_bytes());
            } else {
                break;
            }
        }
    }
}

/// Guard returning a [`StrMap`] to its pool after clearing it.
pub(crate) struct StrMapGuard<'a> {
    pool: &'a StrMapPool,
    map: StrMap,
}

impl Deref for StrMapGuard<'_> {
    type Target = StrMap;
    fn deref(&self) -> &StrMap {
        &self.map
    }
}

impl DerefMut for StrMapGuard<'_> {
    fn deref_mut(&mut self) -> &mut StrMap {
        &mut self.map
    }
}

impl Drop for StrMapGuard<'_> {
    fn drop(&mut self) {
        self.map.clear();
        let map = std::mem::take(&mut self.map);
        self.pool.free.borrow_mut().push(map);
    }
}
