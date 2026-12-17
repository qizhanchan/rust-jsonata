//! Immutable stores that can be shared as bases across threads.

use crate::error::Error;
use crate::store::{ArrRec, FROZEN_BIT, ObjRec, Store};
use crate::value::{ArrId, Entry, ObjId, Str, Val};

/// An immutable, shareable value store produced by [`Store::freeze`].
///
/// All handles stored inside a `FrozenStore` are self-tagged with the top bit,
/// so reading a value through a [`Store`] that has this frozen store as its
/// base resolves every nested string, array and object without copying.
#[derive(Debug)]
pub struct FrozenStore {
    pub(crate) bytes: Vec<u8>,
    pub(crate) vals: Vec<Val>,
    pub(crate) arrs: Vec<ArrRec>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) objs: Vec<ObjRec>,
    pub(crate) index: Vec<u32>,
    pub(crate) used: usize,
}

impl FrozenStore {
    /// Bytes originally charged to the store when it was frozen.
    pub fn used_bytes(&self) -> usize {
        self.used
    }
}

fn tag_str(s: Str) -> Str {
    Str {
        off: s.off | FROZEN_BIT,
        len: s.len,
    }
}

fn tag_val(v: Val) -> Val {
    match v {
        Val::Str(s) => Val::Str(tag_str(s)),
        Val::Big(s) => Val::Big(tag_str(s)),
        Val::Arr(ArrId(raw)) => Val::Arr(ArrId(raw | FROZEN_BIT)),
        Val::Obj(ObjId(raw)) => Val::Obj(ObjId(raw | FROZEN_BIT)),
        other => other,
    }
}

impl Store {
    /// Freezes the store into an immutable, `Send + Sync` base store.
    ///
    /// Every handle in `roots` is rewritten in place to refer to the frozen
    /// store. A store that already has a frozen base is refused because its
    /// handles could not be distinguished from handles into the new base.
    pub fn freeze(mut self, roots: &mut [Val]) -> Result<FrozenStore, Error> {
        if self.base.is_some() {
            return Err(Error::state("cannot freeze a store with a frozen base"));
        }
        for v in &mut self.vals {
            *v = tag_val(*v);
        }
        for e in &mut self.entries {
            e.key = tag_str(e.key);
            e.val = tag_val(e.val);
        }
        for root in roots.iter_mut() {
            *root = tag_val(*root);
        }
        Ok(FrozenStore {
            bytes: self.bytes,
            vals: self.vals,
            arrs: self.arrs,
            entries: self.entries,
            objs: self.objs,
            index: self.index,
            used: self.used,
        })
    }
}
