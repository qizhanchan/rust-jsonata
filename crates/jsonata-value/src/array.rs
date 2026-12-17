//! Array storage, flags and amortized append operations.

use crate::error::Error;
use crate::store::{ARR_REC_SIZE, ArrRec, FROZEN_BIT, MAX_VALUE_DEPTH, Store, VAL_SIZE};
use crate::value::{ArrFlags, ArrId, Str, Val};

impl Store {
    // ---- Arrays ------------------------------------------------------------

    /// Builds an array from `vals` with `flags`.
    pub fn put_arr(&mut self, vals: &[Val], flags: ArrFlags) -> Result<Val, Error> {
        let max_child = vals.iter().fold(0u32, |acc, &v| acc.max(self.depth(v)));
        let depth = max_child.saturating_add(1);
        if depth > MAX_VALUE_DEPTH {
            return Err(Error::depth(None));
        }
        let cost = (vals.len() as u64)
            .saturating_mul(VAL_SIZE)
            .saturating_add(ARR_REC_SIZE);
        self.reserve(cost)?;
        let off = self.vals.len();
        self.vals.extend_from_slice(vals);
        let id = self.arrs.len();
        self.arrs.push(ArrRec {
            off: off as u32,
            len: vals.len() as u32,
            flags,
            depth,
        });
        Ok(Val::Arr(ArrId(id as u32)))
    }

    /// Number of elements of an array value, or zero for other values.
    pub fn arr_len(&self, v: Val) -> usize {
        match v {
            Val::Arr(id) => self.arr_len_at(id),
            _ => 0,
        }
    }

    /// Number of elements of array record `id`.
    pub fn arr_len_at(&self, id: ArrId) -> usize {
        if id.0 & FROZEN_BIT == 0 {
            self.arrs.get(id.0 as usize).map_or(0, |r| r.len as usize)
        } else {
            self.arr_view(id.0).map_or(0, |(s, _)| s.len())
        }
    }

    /// Borrows the elements of an array value, or an empty slice.
    pub fn arr_slice(&self, v: Val) -> &[Val] {
        match v {
            Val::Arr(id) => self.arr_vals(id),
            _ => &[],
        }
    }

    /// Borrows the elements of array record `id`.
    pub fn arr_vals(&self, id: ArrId) -> &[Val] {
        if id.0 & FROZEN_BIT == 0
            && let Some(rec) = self.arrs.get(id.0 as usize)
            && let Some(end) = (rec.off as usize).checked_add(rec.len as usize)
        {
            return self.vals.get(rec.off as usize..end).unwrap_or(&[]);
        }
        self.arr_view(id.0).map_or(&[], |(s, _)| s)
    }

    /// Returns element `i` of an array value, or `Undef` when out of range.
    pub fn arr_at(&self, v: Val, i: usize) -> Val {
        match v {
            Val::Arr(id) => self.arr_at_id(id, i),
            _ => Val::Undef,
        }
    }

    /// Returns element `i` of array record `id`, or `Undef`.
    pub fn arr_at_id(&self, id: ArrId, i: usize) -> Val {
        self.arr_vals(id).get(i).copied().unwrap_or(Val::Undef)
    }

    /// Returns the flags of an array value, or empty flags.
    pub fn arr_flags(&self, v: Val) -> ArrFlags {
        match v {
            Val::Arr(id) => self.arr_flags_at(id),
            _ => ArrFlags::EMPTY,
        }
    }

    /// Returns the flags of array record `id`.
    pub fn arr_flags_at(&self, id: ArrId) -> ArrFlags {
        if id.0 & FROZEN_BIT == 0 {
            self.arrs
                .get(id.0 as usize)
                .map_or(ArrFlags::EMPTY, |r| r.flags)
        } else {
            self.arr_view(id.0)
                .map_or(ArrFlags::EMPTY, |(_, r)| r.flags)
        }
    }

    /// Sets the flags of a local array record.
    ///
    /// Returns `false` for non-arrays and for arrays in a frozen base.
    pub fn set_arr_flags(&mut self, v: Val, flags: ArrFlags) -> bool {
        match v {
            Val::Arr(id) => self.set_arr_flags_at(id, flags),
            _ => false,
        }
    }

    /// Sets the flags of local array record `id`.
    pub fn set_arr_flags_at(&mut self, id: ArrId, flags: ArrFlags) -> bool {
        if id.0 & FROZEN_BIT != 0 {
            return false;
        }
        match self.arrs.get_mut(id.0 as usize) {
            Some(rec) => {
                rec.flags = flags;
                true
            }
            None => false,
        }
    }

    /// ORs flags into a local array value.
    pub fn add_arr_flags(&mut self, v: Val, flags: ArrFlags) -> bool {
        match v {
            Val::Arr(id) => {
                if id.0 & FROZEN_BIT != 0 {
                    return false;
                }
                match self.arrs.get_mut(id.0 as usize) {
                    Some(rec) => {
                        rec.flags |= flags;
                        true
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    fn extend_vals_from(&mut self, frozen: bool, off: usize, len: usize) {
        if len == 0 {
            return;
        }
        let Some(end) = off.checked_add(len) else {
            return;
        };
        if frozen {
            let Self { vals, base, .. } = self;
            if let Some(base) = base.as_deref()
                && let Some(slice) = base.vals.get(off..end)
            {
                vals.extend_from_slice(slice);
            }
        } else if end <= self.vals.len() {
            self.vals.extend_from_within(off..end);
        }
    }

    fn arr_range(&self, raw: u32) -> Option<(bool, usize, usize, u32)> {
        let (frozen, idx) = Self::split_id(raw);
        if frozen {
            let base = self.base.as_deref()?;
            let rec = base.arrs.get(idx)?;
            Some((true, rec.off as usize, rec.len as usize, rec.depth))
        } else {
            let rec = self.arrs.get(idx)?;
            Some((false, rec.off as usize, rec.len as usize, rec.depth))
        }
    }

    /// Builds a new array equal to `prefix` followed by `suffix`.
    ///
    /// When `prefix` is a local array whose element range ends at the end of
    /// the value pool, the suffix is appended in place and the old record is
    /// left intact, so repeated appends are amortized O(1).
    pub fn append_arr_suffix(&mut self, prefix: Val, suffix: &[Val]) -> Result<Val, Error> {
        let raw = match prefix {
            Val::Arr(id) => id.0,
            _ => return self.put_arr(suffix, ArrFlags::EMPTY),
        };
        let Some((frozen, off, old_len, prefix_depth)) = self.arr_range(raw) else {
            return self.put_arr(suffix, ArrFlags::EMPTY);
        };
        let mut depth = if old_len == 0 { 1 } else { prefix_depth };
        for &v in suffix {
            let nd = self.depth(v).saturating_add(1);
            if nd > depth {
                depth = nd;
            }
        }
        if depth > MAX_VALUE_DEPTH {
            return Err(Error::depth(None));
        }
        let at_end = !frozen
            && off
                .checked_add(old_len)
                .is_some_and(|end| end == self.vals.len());
        let total = old_len.saturating_add(suffix.len());
        if at_end {
            let cost = (suffix.len() as u64)
                .saturating_mul(VAL_SIZE)
                .saturating_add(ARR_REC_SIZE);
            self.reserve(cost)?;
            self.vals.extend_from_slice(suffix);
            let id = self.arrs.len();
            self.arrs.push(ArrRec {
                off: off as u32,
                len: total as u32,
                flags: ArrFlags::EMPTY,
                depth,
            });
            return Ok(Val::Arr(ArrId(id as u32)));
        }
        let cost = (total as u64)
            .saturating_mul(VAL_SIZE)
            .saturating_add(ARR_REC_SIZE);
        self.reserve(cost)?;
        let new_off = self.vals.len();
        self.extend_vals_from(frozen, off, old_len);
        self.vals.extend_from_slice(suffix);
        let id = self.arrs.len();
        self.arrs.push(ArrRec {
            off: new_off as u32,
            len: (self.vals.len() - new_off) as u32,
            flags: ArrFlags::EMPTY,
            depth,
        });
        Ok(Val::Arr(ArrId(id as u32)))
    }

    /// Appends `suffix` (an array value or a scalar) to `prefix`.
    ///
    /// Arrays are concatenated; a scalar is appended as one element. When
    /// `prefix` is an array in a frozen base the result is copied locally.
    pub fn append_arr_val(&mut self, prefix: Val, suffix: Val) -> Result<Val, Error> {
        let raw = match prefix {
            Val::Arr(id) => id.0,
            _ => return self.put_arr(&[suffix], ArrFlags::EMPTY),
        };
        let Some((frozen, off, old_len, prefix_depth)) = self.arr_range(raw) else {
            return self.put_arr(&[suffix], ArrFlags::EMPTY);
        };
        let suffix_arr = match suffix {
            Val::Arr(id) => self.arr_range(id.0),
            _ => None,
        };
        let (suffix_len, suffix_is_array) = match suffix {
            Val::Arr(_) => (suffix_arr.as_ref().map_or(0, |r| r.2), true),
            _ => (1, false),
        };
        let mut depth = if old_len == 0 { 1 } else { prefix_depth };
        if suffix_is_array {
            if let Some((_, _, slen, sdepth)) = suffix_arr
                && slen > 0
            {
                depth = depth.max(sdepth);
            }
        } else {
            depth = depth.max(self.depth(suffix).saturating_add(1));
        }
        if depth > MAX_VALUE_DEPTH {
            return Err(Error::depth(None));
        }
        let at_end = !frozen
            && off
                .checked_add(old_len)
                .is_some_and(|end| end == self.vals.len());
        let total = old_len.saturating_add(suffix_len);
        let cost = (if at_end { suffix_len } else { total } as u64)
            .saturating_mul(VAL_SIZE)
            .saturating_add(ARR_REC_SIZE);
        self.reserve(cost)?;
        if at_end {
            if suffix_is_array {
                if let Some((sf, soff, slen, _)) = suffix_arr {
                    if sf == frozen && soff == off && slen == old_len {
                        self.vals.extend_from_within(off..off + old_len);
                    } else {
                        self.extend_vals_from(sf, soff, slen);
                    }
                }
            } else {
                self.vals.push(suffix);
            }
            let id = self.arrs.len();
            self.arrs.push(ArrRec {
                off: off as u32,
                len: (self.vals.len() - off) as u32,
                flags: ArrFlags::EMPTY,
                depth,
            });
            return Ok(Val::Arr(ArrId(id as u32)));
        }
        let new_off = self.vals.len();
        self.extend_vals_from(frozen, off, old_len);
        if suffix_is_array {
            if let Some((sf, soff, slen, _)) = suffix_arr {
                self.extend_vals_from(sf, soff, slen);
            }
        } else {
            self.vals.push(suffix);
        }
        let id = self.arrs.len();
        self.arrs.push(ArrRec {
            off: new_off as u32,
            len: (self.vals.len() - new_off) as u32,
            flags: ArrFlags::EMPTY,
            depth,
        });
        Ok(Val::Arr(ArrId(id as u32)))
    }

    /// Concatenates two stored strings.
    ///
    /// When `a` is local and ends at the end of the byte pool, the result
    /// extends it in place, so repeated concatenation is amortized O(1).
    pub fn concat_str(&mut self, a: Str, b: Str) -> Result<Str, Error> {
        if a.len == 0 {
            return Ok(b);
        }
        if b.len == 0 {
            return Ok(a);
        }
        let a_frozen = a.off & FROZEN_BIT != 0;
        let a_off = (a.off & !FROZEN_BIT) as usize;
        let a_len = a.len as usize;
        let at_end = !a_frozen
            && a_off
                .checked_add(a_len)
                .is_some_and(|end| end == self.bytes.len());
        if at_end {
            self.reserve(b.len as u64)?;
            self.extend_bytes_from_str(b);
            return Ok(Str {
                off: a.off,
                len: (self.bytes.len() - a_off) as u32,
            });
        }
        self.reserve(a.len as u64 + b.len as u64)?;
        let new_off = self.bytes.len();
        self.extend_bytes_from_str(a);
        self.extend_bytes_from_str(b);
        Ok(Str {
            off: new_off as u32,
            len: (self.bytes.len() - new_off) as u32,
        })
    }

    fn extend_bytes_from_str(&mut self, s: Str) {
        if s.len == 0 {
            return;
        }
        let len = s.len as usize;
        let (frozen, off) = (s.off & FROZEN_BIT != 0, (s.off & !FROZEN_BIT) as usize);
        let Some(end) = off.checked_add(len) else {
            return;
        };
        if frozen {
            let Self { bytes, base, .. } = self;
            if let Some(base) = base.as_deref()
                && let Some(slice) = base.bytes.get(off..end)
            {
                bytes.extend_from_slice(slice);
            }
        } else if end <= self.bytes.len() {
            self.bytes.extend_from_within(off..end);
        }
    }

    pub(crate) fn commit_scratch_arr(&mut self, base: usize) -> Result<Val, Error> {
        let start = base.min(self.scratch_vals.len());
        let mut max_child = 0u32;
        for i in start..self.scratch_vals.len() {
            if let Some(&v) = self.scratch_vals.get(i) {
                let d = self.depth(v);
                if d > max_child {
                    max_child = d;
                }
            }
        }
        let depth = max_child.saturating_add(1);
        if depth > MAX_VALUE_DEPTH {
            return Err(Error::depth(None));
        }
        let n = self.scratch_vals.len() - start;
        let scratch_cost = (n as u64).saturating_mul(VAL_SIZE);
        self.release(scratch_cost);
        let cost = scratch_cost.saturating_add(ARR_REC_SIZE);
        self.reserve(cost)?;
        let off = self.vals.len();
        self.vals.extend_from_slice(&self.scratch_vals[start..]);
        let id = self.arrs.len();
        self.arrs.push(ArrRec {
            off: off as u32,
            len: n as u32,
            flags: ArrFlags::EMPTY,
            depth,
        });
        self.scratch_vals.truncate(base);
        Ok(Val::Arr(ArrId(id as u32)))
    }
}
