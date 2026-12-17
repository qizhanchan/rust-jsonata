//! Open-addressing u64 hash map pool used by `$distinct`.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};

use crate::state::EMPTY;

/// Open-addressing hash map from u64 hashes to linked-list heads used by
/// `$distinct`. Clearing touches only occupied slots.
#[derive(Default)]
pub(crate) struct U64Map {
    slots: Vec<u32>,
    used_slots: Vec<u32>,
    entries: Vec<(u64, i64)>,
}

impl U64Map {
    fn hash(k: u64) -> u64 {
        let mut x = k.wrapping_add(0x9E37_79B9_7F4A_7C15);
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^ (x >> 31)
    }

    pub(crate) fn clear(&mut self) {
        for &slot in &self.used_slots {
            if let Some(cell) = self.slots.get_mut(slot as usize) {
                *cell = EMPTY;
            }
        }
        self.used_slots.clear();
        self.entries.clear();
    }

    fn rebuild(&mut self) {
        self.used_slots.clear();
        if self.slots.is_empty() {
            return;
        }
        let mask = self.slots.len() - 1;
        for (i, &(k, _)) in self.entries.iter().enumerate() {
            let mut slot = (Self::hash(k) as usize) & mask;
            while self.slots.get(slot).copied() != Some(EMPTY) {
                slot = (slot + 1) & mask;
            }
            if let Some(cell) = self.slots.get_mut(slot) {
                *cell = i as u32;
            }
            self.used_slots.push(slot as u32);
        }
    }

    fn ensure(&mut self) {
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
        self.rebuild();
    }

    fn find(&self, k: u64) -> Option<usize> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let h = Self::hash(k);
        let mut slot = (h as usize) & mask;
        loop {
            let idx = *self.slots.get(slot)?;
            if idx == EMPTY {
                return None;
            }
            if self
                .entries
                .get(idx as usize)
                .is_some_and(|&(ek, _)| ek == k)
            {
                return Some(idx as usize);
            }
            slot = (slot + 1) & mask;
        }
    }

    pub(crate) fn get(&self, k: u64) -> Option<i64> {
        self.find(k)
            .and_then(|i| self.entries.get(i).map(|&(_, v)| v))
    }

    pub(crate) fn insert(&mut self, k: u64, v: i64) {
        if let Some(i) = self.find(k) {
            if let Some(e) = self.entries.get_mut(i) {
                e.1 = v;
            }
            return;
        }
        self.ensure();
        let mask = self.slots.len() - 1;
        let h = Self::hash(k);
        let mut slot = (h as usize) & mask;
        while self.slots.get(slot).copied() != Some(EMPTY) {
            slot = (slot + 1) & mask;
        }
        if let Some(cell) = self.slots.get_mut(slot) {
            *cell = self.entries.len() as u32;
        }
        self.used_slots.push(slot as u32);
        self.entries.push((k, v));
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.slots.capacity() * std::mem::size_of::<u32>()
            + self.used_slots.capacity() * std::mem::size_of::<u32>()
            + self.entries.capacity() * std::mem::size_of::<(u64, i64)>()
    }
}

/// Pool of reusable [`U64Map`] objects.
pub(crate) struct U64MapPool {
    free: RefCell<Vec<U64Map>>,
}

impl U64MapPool {
    pub(crate) const fn new() -> Self {
        U64MapPool {
            free: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn take(&self) -> U64MapGuard<'_> {
        let mut free = self.free.borrow_mut();
        let mut map = free.pop().unwrap_or_default();
        map.clear();
        drop(free);
        U64MapGuard { pool: self, map }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.free.borrow().iter().map(U64Map::retained_bytes).sum()
    }

    pub(crate) fn shrink(&self, max_bytes: usize) {
        let mut free = self.free.borrow_mut();
        let mut total: usize = free.iter().map(U64Map::retained_bytes).sum();
        while total > max_bytes {
            if let Some(m) = free.pop() {
                total = total.saturating_sub(m.retained_bytes());
            } else {
                break;
            }
        }
    }
}

pub(crate) struct U64MapGuard<'a> {
    pool: &'a U64MapPool,
    map: U64Map,
}

impl Deref for U64MapGuard<'_> {
    type Target = U64Map;
    fn deref(&self) -> &U64Map {
        &self.map
    }
}

impl DerefMut for U64MapGuard<'_> {
    fn deref_mut(&mut self) -> &mut U64Map {
        &mut self.map
    }
}

impl Drop for U64MapGuard<'_> {
    fn drop(&mut self) {
        self.map.clear();
        let map = std::mem::take(&mut self.map);
        self.pool.free.borrow_mut().push(map);
    }
}
