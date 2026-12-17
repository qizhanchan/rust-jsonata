//! Object construction and hash-index helpers.

use std::hash::BuildHasher;
use std::sync::OnceLock;

use crate::error::Error;
use crate::store::{ENTRY_SIZE, INDEX_SLOT_SIZE, MAX_VALUE_DEPTH, OBJ_REC_SIZE, ObjRec, Store};
use crate::value::{Entry, ObjId, Str, Val};

/// Objects with at most this many members use linear lookup.
pub(crate) const OBJ_LINEAR_MAX: usize = 16;
/// Empty slot marker in the open-addressing index.
pub(crate) const INDEX_EMPTY: u32 = u32::MAX;

static HASH_STATE: OnceLock<foldhash::fast::RandomState> = OnceLock::new();

fn hash_state() -> &'static foldhash::fast::RandomState {
    HASH_STATE.get_or_init(foldhash::fast::RandomState::default)
}

/// Per-process seeded 64-bit hash for object keys.
///
/// One random state is shared by every store and frozen store, so hashes
/// computed before freezing stay comparable after freezing while attackers
/// cannot precompute collisions.
pub(crate) fn hash_bytes(bytes: &[u8]) -> u64 {
    hash_state().hash_one(bytes)
}

/// Index capacity for `n` members: a power of two at least twice `n`, minimum 32.
pub(crate) fn obj_index_cap(n: usize) -> usize {
    let mut c = 32usize;
    let want = n.saturating_mul(2);
    while c < want {
        c = c.saturating_mul(2);
    }
    c
}

/// Inserts the entry at relative position `rel` into a zeroed index slice.
pub(crate) fn insert_index_slice(entries: &[Entry], index: &mut [u32], rel: usize) {
    if index.is_empty() {
        return;
    }
    let Some(entry) = entries.get(rel) else {
        return;
    };
    let mask = index.len() - 1;
    let mut slot = (entry.hash as usize) & mask;
    for _ in 0..index.len() {
        match index.get(slot) {
            Some(&INDEX_EMPTY) | None => {
                if let Some(cell) = index.get_mut(slot) {
                    *cell = rel as u32;
                }
                return;
            }
            Some(_) => slot = (slot + 1) & mask,
        }
    }
}

/// Rebuilds an index slice from `entries`.
pub(crate) fn rebuild_index(entries: &[Entry], index: &mut [u32]) {
    index.fill(INDEX_EMPTY);
    for rel in 0..entries.len() {
        insert_index_slice(entries, index, rel);
    }
}

/// Looks up `key` in `entries`, using `index` when present.
pub(crate) fn lookup_entries(
    store: &Store,
    entries: &[Entry],
    index: Option<&[u32]>,
    hash: u64,
    key: &[u8],
) -> Option<usize> {
    if let Some(index) = index {
        if index.is_empty() {
            return None;
        }
        let mask = index.len() - 1;
        let mut slot = (hash as usize) & mask;
        for _ in 0..index.len() {
            let rel = match index.get(slot) {
                Some(&rel) => rel,
                None => return None,
            };
            if rel == INDEX_EMPTY {
                return None;
            }
            let entry = entries.get(rel as usize)?;
            if entry.hash == hash
                && entry.key.len as usize == key.len()
                && store.bytes(entry.key) == key
            {
                return Some(rel as usize);
            }
            slot = (slot + 1) & mask;
        }
        return None;
    }
    for (i, entry) in entries.iter().enumerate() {
        if entry.key.len as usize == key.len() && store.bytes(entry.key) == key {
            return Some(i);
        }
    }
    None
}

/// Collects object members in insertion order.
///
/// Duplicate keys keep their first position and take the last value.
#[derive(Clone, Debug, Default)]
pub struct ObjBuilder {
    entries: Vec<Entry>,
    index: Vec<u32>,
}

impl ObjBuilder {
    /// Creates an empty builder.
    pub fn new() -> Self {
        ObjBuilder {
            entries: Vec::new(),
            index: Vec::new(),
        }
    }

    /// Creates an empty builder with room for `capacity` members.
    pub fn with_capacity(capacity: usize) -> Self {
        let index_cap = if capacity > OBJ_LINEAR_MAX {
            obj_index_cap(capacity)
        } else {
            0
        };
        ObjBuilder {
            entries: Vec::with_capacity(capacity),
            index: Vec::with_capacity(index_cap),
        }
    }

    /// Clears all members while keeping allocated capacity.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
    }

    /// Bytes of capacity retained by the builder's internal pools.
    #[doc(hidden)]
    pub fn retained_bytes(&self) -> usize {
        self.entries
            .capacity()
            .saturating_mul(std::mem::size_of::<Entry>())
            .saturating_add(
                self.index
                    .capacity()
                    .saturating_mul(std::mem::size_of::<u32>()),
            )
    }

    /// Number of distinct keys.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Reports whether the builder has no members.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Members inserted so far, in insertion order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn find(&self, store: &Store, hash: u64, key: &[u8]) -> Option<usize> {
        let index = if self.index.is_empty() {
            None
        } else {
            Some(self.index.as_slice())
        };
        lookup_entries(store, &self.entries, index, hash, key)
    }

    fn insert_entry(&mut self, store: &Store, mut entry: Entry, known_hash: Option<u64>) {
        let n = self.entries.len() + 1;
        if self.index.is_empty() {
            if n <= OBJ_LINEAR_MAX {
                entry.hash = 0;
                self.entries.push(entry);
                return;
            }
            entry.hash = known_hash.unwrap_or_else(|| hash_bytes(store.bytes(entry.key)));
            for existing in &mut self.entries {
                existing.hash = hash_bytes(store.bytes(existing.key));
            }
            self.entries.push(entry);
            let cap = obj_index_cap(n);
            self.index.clear();
            self.index.resize(cap, INDEX_EMPTY);
            rebuild_index(&self.entries, &mut self.index);
            return;
        }
        entry.hash = known_hash.unwrap_or_else(|| hash_bytes(store.bytes(entry.key)));
        self.entries.push(entry);
        if n.saturating_mul(2) > self.index.len() {
            let new_cap = self.index.len().saturating_mul(2);
            self.index.clear();
            self.index.resize(new_cap, INDEX_EMPTY);
            rebuild_index(&self.entries, &mut self.index);
        } else {
            insert_index_slice(&self.entries, &mut self.index, n - 1);
        }
    }

    /// Adds a member, copying its key bytes into the store.
    pub fn add(&mut self, store: &mut Store, key: &[u8], val: Val) -> Result<(), Error> {
        if self.index.is_empty() {
            if let Some(idx) = self.find(store, 0, key) {
                if let Some(entry) = self.entries.get_mut(idx) {
                    entry.val = val;
                }
                return Ok(());
            }
            let key_str = store.put_bytes(key)?;
            self.insert_entry(
                store,
                Entry {
                    key: key_str,
                    val,
                    hash: 0,
                },
                None,
            );
            return Ok(());
        }
        let hash = hash_bytes(key);
        if let Some(idx) = self.find(store, hash, key) {
            if let Some(entry) = self.entries.get_mut(idx) {
                entry.val = val;
            }
            return Ok(());
        }
        let key_str = store.put_bytes(key)?;
        self.insert_entry(
            store,
            Entry {
                key: key_str,
                val,
                hash,
            },
            Some(hash),
        );
        Ok(())
    }

    /// Adds a member, copying a `&str` key into the store.
    pub fn add_string(&mut self, store: &mut Store, key: &str, val: Val) -> Result<(), Error> {
        self.add(store, key.as_bytes(), val)
    }

    /// Adds a member whose key is known not to be present yet.
    pub fn add_str_unique(&mut self, store: &Store, key: Str, val: Val) {
        self.insert_entry(store, Entry { key, val, hash: 0 }, None);
    }

    /// Adds a member whose key bytes are already stored in `store`.
    ///
    /// On a duplicate the caller's key bytes remain in the store and the
    /// existing entry is updated in place.
    pub fn add_str(&mut self, store: &mut Store, key: Str, val: Val) -> Result<(), Error> {
        if self.index.is_empty() {
            if let Some(idx) = self.find(store, 0, store.bytes(key)) {
                if let Some(entry) = self.entries.get_mut(idx) {
                    entry.val = val;
                }
                return Ok(());
            }
            self.insert_entry(store, Entry { key, val, hash: 0 }, None);
            return Ok(());
        }
        let hash = hash_bytes(store.bytes(key));
        if let Some(idx) = self.find(store, hash, store.bytes(key)) {
            if let Some(entry) = self.entries.get_mut(idx) {
                entry.val = val;
            }
            return Ok(());
        }
        self.insert_entry(store, Entry { key, val, hash }, Some(hash));
        Ok(())
    }
}

impl Store {
    /// Creates an empty object builder.
    pub fn new_obj(&self) -> ObjBuilder {
        ObjBuilder::new()
    }

    /// Commits a builder as an object value.
    pub fn put_obj(&mut self, builder: &ObjBuilder) -> Result<Val, Error> {
        let entries = builder.entries();
        let max_child = entries
            .iter()
            .fold(0u32, |acc, e| acc.max(self.depth(e.val)));
        let depth = max_child.saturating_add(1);
        if depth > crate::store::MAX_VALUE_DEPTH {
            return Err(Error::depth(None));
        }
        let index_len = builder.index.len();
        let cost = (entries.len() as u64)
            .saturating_mul(32)
            .saturating_add(20)
            .saturating_add((index_len as u64).saturating_mul(4));
        self.reserve(cost)?;
        let off = self.entries.len();
        self.entries.extend_from_slice(entries);
        let (idx_off, idx_len) = if index_len == 0 {
            (0u32, 0u32)
        } else {
            let idx_off = self.index.len();
            self.index.extend_from_slice(&builder.index);
            (idx_off as u32, index_len as u32)
        };
        let id = self.objs.len();
        self.objs.push(crate::store::ObjRec {
            off: off as u32,
            len: entries.len() as u32,
            depth,
            idx_off,
            idx_len,
        });
        Ok(Val::Obj(crate::value::ObjId(id as u32)))
    }
}

impl Store {
    // ---- Objects -----------------------------------------------------------

    /// Number of members of an object value, or zero for other values.
    pub fn obj_len(&self, v: Val) -> usize {
        match v {
            Val::Obj(id) => self.obj_len_at(id),
            _ => 0,
        }
    }

    /// Number of members of object record `id`.
    pub fn obj_len_at(&self, id: ObjId) -> usize {
        if id.0 & crate::store::FROZEN_BIT == 0 {
            self.objs.get(id.0 as usize).map_or(0, |r| r.len as usize)
        } else {
            self.obj_view(id.0).map_or(0, |(e, _, _)| e.len())
        }
    }

    /// Borrows the entries of an object value in insertion order.
    pub fn obj_entries(&self, v: Val) -> &[Entry] {
        match v {
            Val::Obj(id) => self.obj_entries_at(id),
            _ => &[],
        }
    }

    /// Borrows the entries of object record `id` in insertion order.
    pub fn obj_entries_at(&self, id: ObjId) -> &[Entry] {
        self.obj_view(id.0).map_or(&[], |(e, _, _)| e)
    }

    /// Returns member `i` of an object value.
    pub fn obj_entry(&self, v: Val, i: usize) -> Option<&Entry> {
        self.obj_entries(v).get(i)
    }

    /// Returns the key of member `i` of an object value.
    pub fn obj_key(&self, v: Val, i: usize) -> Str {
        self.obj_entry(v, i)
            .map(|e| e.key)
            .unwrap_or(Str { off: 0, len: 0 })
    }

    /// Returns the value of member `i` of an object value.
    pub fn obj_val(&self, v: Val, i: usize) -> Val {
        self.obj_entry(v, i).map_or(Val::Undef, |e| e.val)
    }

    fn obj_lookup_raw(&self, raw: u32, key: &[u8]) -> Option<Val> {
        let (entries, index, _) = self.obj_view(raw)?;
        if index.is_none() {
            for entry in entries {
                if entry.key.len as usize == key.len() && self.bytes(entry.key) == key {
                    return Some(entry.val);
                }
            }
            return None;
        }
        let hash = hash_bytes(key);
        let rel = lookup_entries(self, entries, index, hash, key)?;
        entries.get(rel).map(|e| e.val)
    }

    /// Looks up `key` in an object value.
    pub fn obj_get(&self, v: Val, key: &[u8]) -> Option<Val> {
        match v {
            Val::Obj(id) => self.obj_lookup_raw(id.0, key),
            _ => None,
        }
    }

    /// Looks up `key` in object record `id`.
    pub fn obj_get_at(&self, id: ObjId, key: &[u8]) -> Option<Val> {
        self.obj_lookup_raw(id.0, key)
    }

    /// Looks up a stored string key in an object value.
    pub fn obj_get_str(&self, v: Val, key: Str) -> Option<Val> {
        match v {
            Val::Obj(id) => self.obj_get_str_at(id, key),
            _ => None,
        }
    }

    /// Looks up a stored string key in object record `id`.
    pub fn obj_get_str_at(&self, id: ObjId, key: Str) -> Option<Val> {
        let key_bytes = self.bytes(key);
        self.obj_lookup_raw(id.0, key_bytes)
    }

    // ---- Decoder scratch stacks -------------------------------------------

    pub(crate) fn scratch_obj_find(
        &self,
        entry_base: usize,
        idx_base: usize,
        hash: u64,
        key: Str,
    ) -> Option<usize> {
        let entries = self.scratch_entries.get(entry_base..)?;
        let index = if self.scratch_idx.len() > idx_base {
            Some(self.scratch_idx.get(idx_base..)?)
        } else {
            None
        };
        lookup_entries(self, entries, index, hash, self.bytes(key))
    }

    pub(crate) fn scratch_obj_add(
        &mut self,
        entry_base: usize,
        idx_base: usize,
        key: Str,
        val: Val,
    ) -> Result<(), Error> {
        let indexed = self.scratch_idx.len() > idx_base;
        if indexed {
            let hash = hash_bytes(self.bytes(key));
            if let Some(rel) = self.scratch_obj_find(entry_base, idx_base, hash, key) {
                if let Some(entry) = self.scratch_entries.get_mut(entry_base + rel) {
                    entry.val = val;
                }
                return Ok(());
            }
            let n = self.scratch_entries.len() - entry_base + 1;
            let old_idx_len = self.scratch_idx.len().saturating_sub(idx_base);
            let grow_to = if n.saturating_mul(2) > old_idx_len {
                Some(old_idx_len.saturating_mul(2).max(OBJ_LINEAR_MAX + 1))
            } else {
                None
            };
            let idx_extra = match grow_to {
                Some(cap) => {
                    (cap.saturating_sub(old_idx_len) as u64).saturating_mul(INDEX_SLOT_SIZE)
                }
                None => 0,
            };
            self.reserve(ENTRY_SIZE.saturating_add(idx_extra))?;
            self.scratch_entries.push(Entry { key, val, hash });
            if let Some(new_cap) = grow_to {
                self.scratch_idx.truncate(idx_base);
                self.scratch_idx.resize(idx_base + new_cap, INDEX_EMPTY);
                self.scratch_rebuild(entry_base, idx_base);
            } else {
                self.scratch_insert(entry_base, idx_base, n - 1);
            }
            return Ok(());
        }
        if let Some(rel) = self.scratch_obj_find(entry_base, idx_base, 0, key) {
            if let Some(entry) = self.scratch_entries.get_mut(entry_base + rel) {
                entry.val = val;
            }
            return Ok(());
        }
        let n = self.scratch_entries.len() - entry_base + 1;
        if n <= OBJ_LINEAR_MAX {
            self.reserve(ENTRY_SIZE)?;
            self.scratch_entries.push(Entry { key, val, hash: 0 });
            return Ok(());
        }
        let cap = obj_index_cap(n);
        self.reserve(ENTRY_SIZE.saturating_add((cap as u64).saturating_mul(INDEX_SLOT_SIZE)))?;
        let key_hash = hash_bytes(self.bytes(key));
        for i in entry_base..self.scratch_entries.len() {
            if let Some(entry_key) = self.scratch_entries.get(i).map(|e| e.key) {
                let hash = hash_bytes(self.bytes(entry_key));
                if let Some(entry) = self.scratch_entries.get_mut(i) {
                    entry.hash = hash;
                }
            }
        }
        self.scratch_entries.push(Entry {
            key,
            val,
            hash: key_hash,
        });
        self.scratch_idx.truncate(idx_base);
        self.scratch_idx.resize(idx_base + cap, INDEX_EMPTY);
        self.scratch_rebuild(entry_base, idx_base);
        Ok(())
    }

    fn scratch_rebuild(&mut self, entry_base: usize, idx_base: usize) {
        let Self {
            scratch_entries,
            scratch_idx,
            ..
        } = self;
        let entries = &scratch_entries[entry_base..];
        let index = &mut scratch_idx[idx_base..];
        rebuild_index(entries, index);
    }

    fn scratch_insert(&mut self, entry_base: usize, idx_base: usize, rel: usize) {
        let Self {
            scratch_entries,
            scratch_idx,
            ..
        } = self;
        let entries = &scratch_entries[entry_base..];
        let index = &mut scratch_idx[idx_base..];
        insert_index_slice(entries, index, rel);
    }

    pub(crate) fn commit_scratch_obj(
        &mut self,
        entry_base: usize,
        idx_base: usize,
    ) -> Result<Val, Error> {
        let start = entry_base.min(self.scratch_entries.len());
        let mut max_child = 0u32;
        for i in start..self.scratch_entries.len() {
            if let Some(e) = self.scratch_entries.get(i) {
                let d = self.depth(e.val);
                if d > max_child {
                    max_child = d;
                }
            }
        }
        let depth = max_child.saturating_add(1);
        if depth > MAX_VALUE_DEPTH {
            return Err(Error::depth(None));
        }
        let n = self.scratch_entries.len() - start;
        let idx_start = idx_base.min(self.scratch_idx.len());
        let idx_len = self.scratch_idx.len() - idx_start;
        let scratch_cost = (n as u64)
            .saturating_mul(ENTRY_SIZE)
            .saturating_add((idx_len as u64).saturating_mul(INDEX_SLOT_SIZE));
        self.release(scratch_cost);
        let cost = scratch_cost.saturating_add(OBJ_REC_SIZE);
        self.reserve(cost)?;
        let off = self.entries.len();
        self.entries
            .extend_from_slice(&self.scratch_entries[start..]);
        let idx_off = self.index.len();
        if idx_len > 0 {
            self.index.extend_from_slice(&self.scratch_idx[idx_start..]);
        }
        let id = self.objs.len();
        self.objs.push(ObjRec {
            off: off as u32,
            len: n as u32,
            depth,
            idx_off: if idx_len > 0 { idx_off as u32 } else { 0 },
            idx_len: idx_len as u32,
        });
        self.scratch_entries.truncate(entry_base);
        self.scratch_idx.truncate(idx_base);
        Ok(Val::Obj(ObjId(id as u32)))
    }
}
