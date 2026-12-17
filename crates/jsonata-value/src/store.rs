//! The arena that owns all strings, arrays and objects of one evaluation.

use std::sync::Arc;

use crate::error::Error;
use crate::frozen::FrozenStore;
use crate::object::INDEX_EMPTY;
use crate::utf8::cmp_utf16;
use crate::value::{ArrFlags, Entry, Str, Val};

/// Default byte limit (1 GiB).
pub const DEFAULT_LIMIT: usize = 1 << 30;
/// Maximum byte limit (2 GiB - 1; the high bit of offsets marks a frozen base).
pub const MAX_LIMIT: usize = (1 << 31) - 1;
/// Maximum value nesting depth.
pub(crate) const MAX_VALUE_DEPTH: u32 = 1000;
/// High bit of a string offset or record id marking the frozen base store.
pub(crate) const FROZEN_BIT: u32 = 1 << 31;

pub(crate) const VAL_SIZE: u64 = 16;
pub(crate) const ARR_REC_SIZE: u64 = 16;
pub(crate) const ENTRY_SIZE: u64 = 32;
pub(crate) const OBJ_REC_SIZE: u64 = 20;
pub(crate) const INDEX_SLOT_SIZE: u64 = 4;

/// One array record.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ArrRec {
    pub(crate) off: u32,
    pub(crate) len: u32,
    pub(crate) flags: ArrFlags,
    pub(crate) depth: u32,
}

/// One object record.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ObjRec {
    pub(crate) off: u32,
    pub(crate) len: u32,
    pub(crate) depth: u32,
    pub(crate) idx_off: u32,
    pub(crate) idx_len: u32,
}

type ObjView<'a> = (&'a [Entry], Option<&'a [u32]>, ObjRec);

/// Snapshot of all pool capacities and addresses, for allocation checks.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolSnapshot {
    /// Byte pool `(capacity, pointer)`.
    pub bytes: (usize, usize),
    /// Value pool `(capacity, pointer)`.
    pub vals: (usize, usize),
    /// Array record pool `(capacity, pointer)`.
    pub arrs: (usize, usize),
    /// Object entry pool `(capacity, pointer)`.
    pub entries: (usize, usize),
    /// Object record pool `(capacity, pointer)`.
    pub objs: (usize, usize),
    /// Object index pool `(capacity, pointer)`.
    pub index: (usize, usize),
    /// Scratch value stack `(capacity, pointer)`.
    pub scratch_vals: (usize, usize),
    /// Scratch entry stack `(capacity, pointer)`.
    pub scratch_entries: (usize, usize),
    /// Scratch index stack `(capacity, pointer)`.
    pub scratch_idx: (usize, usize),
}

/// Cursors captured by [`Store::mark`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreMark {
    pub(crate) bytes: usize,
    pub(crate) vals: usize,
    pub(crate) arrs: usize,
    pub(crate) entries: usize,
    pub(crate) objs: usize,
    pub(crate) index: usize,
    pub(crate) scratch_vals: usize,
    pub(crate) scratch_entries: usize,
    pub(crate) scratch_idx: usize,
    pub(crate) used: usize,
}

/// Owns all strings, arrays and objects of a JSONata evaluation.
pub struct Store {
    pub(crate) bytes: Vec<u8>,
    pub(crate) vals: Vec<Val>,
    pub(crate) arrs: Vec<ArrRec>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) objs: Vec<ObjRec>,
    pub(crate) index: Vec<u32>,
    pub(crate) scratch_vals: Vec<Val>,
    pub(crate) scratch_entries: Vec<Entry>,
    pub(crate) scratch_idx: Vec<u32>,
    pub(crate) base: Option<Arc<FrozenStore>>,
    pub(crate) limit: usize,
    pub(crate) used: usize,
    poison: bool,
}

impl Store {
    /// Creates an empty store. A limit of zero selects [`DEFAULT_LIMIT`];
    /// limits above [`MAX_LIMIT`] are clamped.
    pub fn new(limit: usize) -> Self {
        let limit = normalize_limit(limit);
        Store {
            bytes: Vec::new(),
            vals: Vec::new(),
            arrs: Vec::new(),
            entries: Vec::new(),
            objs: Vec::new(),
            index: Vec::new(),
            scratch_vals: Vec::new(),
            scratch_entries: Vec::new(),
            scratch_idx: Vec::new(),
            base: None,
            limit,
            used: 0,
            poison: false,
        }
    }

    /// Creates an empty store with a shared frozen base.
    pub fn with_base(limit: usize, base: Arc<FrozenStore>) -> Self {
        let mut store = Store::new(limit);
        store.base = Some(base);
        store
    }

    /// Replaces or removes the frozen base store.
    ///
    /// Local pools are reset because they may contain handles into the old
    /// base store.
    pub fn set_base(&mut self, base: Option<Arc<FrozenStore>>) {
        self.reset();
        self.base = base;
    }

    /// Returns the attached frozen base, if any.
    pub fn base(&self) -> Option<&Arc<FrozenStore>> {
        self.base.as_ref()
    }

    /// Returns the configured byte limit.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Changes the byte limit. A limit of zero selects [`DEFAULT_LIMIT`];
    /// limits above [`MAX_LIMIT`] are clamped.
    pub fn set_limit(&mut self, limit: usize) -> Result<(), Error> {
        let limit = normalize_limit(limit);
        if self.used > limit {
            return Err(Error::limit(limit));
        }
        self.limit = limit;
        Ok(())
    }

    /// Bytes currently charged to the local store.
    pub fn used_bytes(&self) -> usize {
        self.used
    }

    /// Accounts `bytes` of memory held outside the store's own buffers.
    pub fn charge(&mut self, bytes: usize) -> Result<(), Error> {
        self.reserve(bytes as u64)
    }

    pub(crate) fn reserve(&mut self, cost: u64) -> Result<(), Error> {
        let limit = self.limit as u64;
        let used = self.used as u64;
        if used > limit || cost > limit - used {
            return Err(Error::limit(self.limit));
        }
        self.used = (used + cost) as usize;
        Ok(())
    }

    pub(crate) fn release(&mut self, cost: u64) {
        self.used = self.used.saturating_sub(cost as usize);
    }

    /// Clears all local contents while retaining pool capacities.
    ///
    /// The attached frozen base, the byte limit and the poison setting are
    /// left untouched.
    pub fn reset(&mut self) {
        self.bytes.clear();
        self.vals.clear();
        self.arrs.clear();
        self.entries.clear();
        self.objs.clear();
        self.index.clear();
        self.scratch_vals.clear();
        self.scratch_entries.clear();
        self.scratch_idx.clear();
        self.used = 0;
    }

    /// Bytes of capacity retained by all local pools (including scratch).
    pub fn retained_bytes(&self) -> usize {
        let mut total = 0usize;
        total = total.saturating_add(self.bytes.capacity());
        total = total.saturating_add(
            self.vals
                .capacity()
                .saturating_mul(std::mem::size_of::<Val>()),
        );
        total = total.saturating_add(
            self.arrs
                .capacity()
                .saturating_mul(std::mem::size_of::<ArrRec>()),
        );
        total = total.saturating_add(
            self.entries
                .capacity()
                .saturating_mul(std::mem::size_of::<Entry>()),
        );
        total = total.saturating_add(
            self.objs
                .capacity()
                .saturating_mul(std::mem::size_of::<ObjRec>()),
        );
        total = total.saturating_add(
            self.index
                .capacity()
                .saturating_mul(std::mem::size_of::<u32>()),
        );
        total = total.saturating_add(
            self.scratch_vals
                .capacity()
                .saturating_mul(std::mem::size_of::<Val>()),
        );
        total = total.saturating_add(
            self.scratch_entries
                .capacity()
                .saturating_mul(std::mem::size_of::<Entry>()),
        );
        total = total.saturating_add(
            self.scratch_idx
                .capacity()
                .saturating_mul(std::mem::size_of::<u32>()),
        );
        total
    }

    /// Frees retained pool capacity so that [`Store::retained_bytes`] is at
    /// most `max_bytes`. Does nothing when it is already below the threshold.
    ///
    /// Call this after [`Store::reset`] to release memory retained by a large
    /// request; live contents are never discarded.
    pub fn shrink(&mut self, max_bytes: usize) {
        if self.retained_bytes() <= max_bytes {
            return;
        }
        fn shrink_vec<T>(v: &mut Vec<T>) {
            if v.is_empty() {
                *v = Vec::new();
            } else {
                v.shrink_to_fit();
            }
        }
        shrink_vec(&mut self.bytes);
        shrink_vec(&mut self.vals);
        shrink_vec(&mut self.arrs);
        shrink_vec(&mut self.entries);
        shrink_vec(&mut self.objs);
        shrink_vec(&mut self.index);
        shrink_vec(&mut self.scratch_vals);
        shrink_vec(&mut self.scratch_entries);
        shrink_vec(&mut self.scratch_idx);
    }

    pub(crate) fn scratch_vals_push(&mut self, v: Val) -> Result<(), Error> {
        self.reserve(VAL_SIZE)?;
        self.scratch_vals.push(v);
        Ok(())
    }

    /// Enables a debug mode in which [`Store::rollback`] overwrites released
    /// storage with recognizable garbage before truncating.
    pub fn set_poison(&mut self, on: bool) {
        self.poison = on;
    }

    /// Returns a snapshot of pool capacities and pointers.
    pub fn pool_snapshot(&self) -> PoolSnapshot {
        fn vs<T>(v: &Vec<T>) -> (usize, usize) {
            (v.capacity(), v.as_ptr() as usize)
        }
        PoolSnapshot {
            bytes: vs(&self.bytes),
            vals: vs(&self.vals),
            arrs: vs(&self.arrs),
            entries: vs(&self.entries),
            objs: vs(&self.objs),
            index: vs(&self.index),
            scratch_vals: vs(&self.scratch_vals),
            scratch_entries: vs(&self.scratch_entries),
            scratch_idx: vs(&self.scratch_idx),
        }
    }

    /// Records the current allocation state.
    pub fn mark(&self) -> StoreMark {
        StoreMark {
            bytes: self.bytes.len(),
            vals: self.vals.len(),
            arrs: self.arrs.len(),
            entries: self.entries.len(),
            objs: self.objs.len(),
            index: self.index.len(),
            scratch_vals: self.scratch_vals.len(),
            scratch_entries: self.scratch_entries.len(),
            scratch_idx: self.scratch_idx.len(),
            used: self.used,
        }
    }

    /// Releases everything allocated since `mark`.
    pub fn rollback(&mut self, mark: StoreMark) {
        let valid = mark.bytes <= self.bytes.len()
            && mark.vals <= self.vals.len()
            && mark.arrs <= self.arrs.len()
            && mark.entries <= self.entries.len()
            && mark.objs <= self.objs.len()
            && mark.index <= self.index.len()
            && mark.scratch_vals <= self.scratch_vals.len()
            && mark.scratch_entries <= self.scratch_entries.len()
            && mark.scratch_idx <= self.scratch_idx.len();
        debug_assert!(valid, "rollback with an invalid mark");
        if !valid {
            return;
        }
        if self.poison {
            self.bytes[mark.bytes..].fill(0xAA);
            let poison_val = Val::Func(crate::value::FuncId::new(u32::MAX));
            self.vals[mark.vals..].fill(poison_val);
            self.arrs[mark.arrs..].fill(ArrRec {
                off: u32::MAX,
                len: u32::MAX,
                flags: ArrFlags(u32::MAX),
                depth: u32::MAX,
            });
            let poison_entry = Entry {
                key: Str {
                    off: u32::MAX,
                    len: u32::MAX,
                },
                val: poison_val,
                hash: u64::MAX,
            };
            self.entries[mark.entries..].fill(poison_entry);
            self.objs[mark.objs..].fill(ObjRec {
                off: u32::MAX,
                len: u32::MAX,
                depth: u32::MAX,
                idx_off: u32::MAX,
                idx_len: u32::MAX,
            });
            self.index[mark.index..].fill(INDEX_EMPTY);
            self.scratch_vals[mark.scratch_vals..].fill(poison_val);
            self.scratch_entries[mark.scratch_entries..].fill(poison_entry);
            self.scratch_idx[mark.scratch_idx..].fill(INDEX_EMPTY);
        }
        self.bytes.truncate(mark.bytes);
        self.vals.truncate(mark.vals);
        self.arrs.truncate(mark.arrs);
        self.entries.truncate(mark.entries);
        self.objs.truncate(mark.objs);
        self.index.truncate(mark.index);
        self.scratch_vals.truncate(mark.scratch_vals);
        self.scratch_entries.truncate(mark.scratch_entries);
        self.scratch_idx.truncate(mark.scratch_idx);
        self.used = mark.used;
    }

    // ---- Byte strings ------------------------------------------------------

    fn append_bytes_raw(&mut self, data: &[u8]) {
        self.bytes.extend_from_slice(data);
    }

    /// Copies `data` into the byte pool and returns its handle.
    pub fn put_bytes(&mut self, data: &[u8]) -> Result<Str, Error> {
        self.reserve(data.len() as u64)?;
        let off = self.bytes.len();
        self.append_bytes_raw(data);
        Ok(Str {
            off: off as u32,
            len: data.len() as u32,
        })
    }

    /// Copies a UTF-8 `&str` into the byte pool.
    pub fn put_str(&mut self, text: &str) -> Result<Str, Error> {
        self.put_bytes(text.as_bytes())
    }

    /// Appends `data` while charging it, used by the JSON string scanner.
    pub(crate) fn append_bytes_charged(&mut self, data: &[u8]) -> Result<(), Error> {
        self.reserve(data.len() as u64)?;
        self.append_bytes_raw(data);
        Ok(())
    }

    /// Returns the bytes of a stored string.
    pub fn bytes(&self, s: Str) -> &[u8] {
        let len = s.len as usize;
        if s.off & FROZEN_BIT != 0 {
            let off = (s.off & !FROZEN_BIT) as usize;
            let Some(base) = self.base.as_deref() else {
                return &[];
            };
            let Some(end) = off.checked_add(len) else {
                return &[];
            };
            return base.bytes.get(off..end).unwrap_or(&[]);
        }
        let off = s.off as usize;
        let Some(end) = off.checked_add(len) else {
            return &[];
        };
        self.bytes.get(off..end).unwrap_or(&[])
    }

    /// Reports whether two stored strings have equal bytes.
    pub fn str_equal(&self, a: Str, b: Str) -> bool {
        if a.len != b.len {
            return false;
        }
        if a.off == b.off {
            return true;
        }
        self.bytes(a) == self.bytes(b)
    }

    /// Compares two stored strings by UTF-16 code unit order.
    pub fn str_compare(&self, a: Str, b: Str) -> i32 {
        cmp_utf16(self.bytes(a), self.bytes(b))
    }

    // ---- Depth -------------------------------------------------------------

    pub(crate) fn split_id(raw: u32) -> (bool, usize) {
        (raw & FROZEN_BIT != 0, (raw & !FROZEN_BIT) as usize)
    }

    pub(crate) fn arr_view(&self, raw: u32) -> Option<(&[Val], ArrRec)> {
        let (frozen, idx) = Self::split_id(raw);
        if frozen {
            let base = self.base.as_deref()?;
            let rec = *base.arrs.get(idx)?;
            let off = rec.off as usize;
            let end = off.checked_add(rec.len as usize)?;
            let slice = base.vals.get(off..end)?;
            Some((slice, rec))
        } else {
            let rec = *self.arrs.get(idx)?;
            let off = rec.off as usize;
            let end = off.checked_add(rec.len as usize)?;
            let slice = self.vals.get(off..end)?;
            Some((slice, rec))
        }
    }

    pub(crate) fn obj_view(&self, raw: u32) -> Option<ObjView<'_>> {
        let (frozen, idx) = Self::split_id(raw);
        if frozen {
            let base = self.base.as_deref()?;
            let rec = *base.objs.get(idx)?;
            let off = rec.off as usize;
            let end = off.checked_add(rec.len as usize)?;
            let entries = base.entries.get(off..end)?;
            let index = if rec.idx_len != 0 {
                let ioff = rec.idx_off as usize;
                let iend = ioff.checked_add(rec.idx_len as usize)?;
                Some(base.index.get(ioff..iend)?)
            } else {
                None
            };
            Some((entries, index, rec))
        } else {
            let rec = *self.objs.get(idx)?;
            let off = rec.off as usize;
            let end = off.checked_add(rec.len as usize)?;
            let entries = self.entries.get(off..end)?;
            let index = if rec.idx_len != 0 {
                let ioff = rec.idx_off as usize;
                let iend = ioff.checked_add(rec.idx_len as usize)?;
                Some(self.index.get(ioff..iend)?)
            } else {
                None
            };
            Some((entries, index, rec))
        }
    }

    /// Returns the precomputed nesting depth of a value (0 for scalars).
    #[inline]
    pub fn depth(&self, v: Val) -> u32 {
        match v {
            Val::Arr(id) if id.0 & FROZEN_BIT == 0 => {
                self.arrs.get(id.0 as usize).map_or(0, |r| r.depth)
            }
            Val::Arr(id) => self.arr_view(id.0).map_or(0, |(_, r)| r.depth),
            Val::Obj(id) if id.0 & FROZEN_BIT == 0 => {
                self.objs.get(id.0 as usize).map_or(0, |r| r.depth)
            }
            Val::Obj(id) => self.obj_view(id.0).map_or(0, |(_, _, r)| r.depth),
            _ => 0,
        }
    }
}

fn normalize_limit(limit: usize) -> usize {
    if limit == 0 {
        DEFAULT_LIMIT
    } else if limit > MAX_LIMIT {
        MAX_LIMIT
    } else {
        limit
    }
}
