//! Reusable per-session evaluation state and temporary buffer pools.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Instant;

use jsonata_parser::NodeId;
use jsonata_regex::{Budget, Scratch};
use jsonata_value::{ObjBuilder, StoreMark, Str, Val};

use crate::compile::Compiled;
use crate::profile::Profile;
use crate::tables::BuiltinId;

pub(crate) const NO_FRAME: u32 = u32::MAX;
pub(crate) const NO_BINDING: i32 = -1;
pub(crate) const EMPTY: u32 = u32::MAX;

/// One lexical frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub(crate) parent: u32,
    pub(crate) head: i32,
}

/// One variable binding in the pool.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bind {
    pub(crate) sym: u32,
    pub(crate) val: Val,
    pub(crate) next: i32,
}

/// One slot of a partial application.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PartialSlot {
    pub(crate) is_placeholder: bool,
    pub(crate) val: Val,
    pub(crate) sym: u32,
}

/// Function table entry. Functions are immutable handles interpreted by the
/// evaluator.
#[derive(Clone, Copy, Debug)]
pub(crate) enum FuncValue {
    Builtin(BuiltinId),
    Lambda {
        prog_id: u32,
        node: NodeId,
        env: u32,
        input: Val,
        arity: u16,
        thunk: bool,
    },
    PartialLambda {
        prog_id: u32,
        node: NodeId,
        env: u32,
        input: Val,
        off: u32,
        len: u32,
        arity: u16,
    },
    PartialCall {
        func: Val,
        env: u32,
        off: u32,
        len: u32,
        arity: u16,
    },
    Transform {
        prog_id: u32,
        node: NodeId,
        env: u32,
    },
    Regex {
        prog_id: u32,
        slot: u32,
        pattern: Str,
        pos: Option<u32>,
    },
    Compose {
        first: Val,
        second: Val,
        env: u32,
    },
    Wrap {
        func: Val,
        env: u32,
        arity: u16,
    },
    MatchNext {
        prog_id: u32,
        slot: u32,
        pattern: Str,
        text: Str,
        next_from: usize,
        next_units: usize,
        pos: Option<u32>,
    },
    Moment {
        moment: jsonata_ext::moment::Moment,
    },
    MomentMethod {
        moment: jsonata_ext::moment::Moment,
        method: u8,
        arity: u16,
    },
}

impl FuncValue {
    pub(crate) fn arity(&self) -> u16 {
        match self {
            FuncValue::Builtin(id) => u16::from(crate::tables::BUILTINS[id.index()].arity),
            FuncValue::Lambda { arity, .. }
            | FuncValue::PartialLambda { arity, .. }
            | FuncValue::PartialCall { arity, .. }
            | FuncValue::Wrap { arity, .. }
            | FuncValue::MomentMethod { arity, .. } => *arity,
            FuncValue::Transform { .. } | FuncValue::Compose { .. } | FuncValue::Regex { .. } => 1,
            FuncValue::MatchNext { .. } => 0,
            FuncValue::Moment { .. } => 0,
        }
    }
}

/// Reusable temporary vector pool with an interior-mutable free list.
pub(crate) struct Reuse<T> {
    free: RefCell<Vec<Vec<T>>>,
}

impl<T> Reuse<T> {
    pub(crate) const fn new() -> Self {
        Reuse {
            free: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn take(&self) -> BufGuard<'_, T> {
        BufGuard {
            pool: self,
            vec: self.take_vec(),
        }
    }

    pub(crate) fn take_vec(&self) -> Vec<T> {
        let mut free = self.free.borrow_mut();
        free.pop().unwrap_or_default()
    }

    pub(crate) fn put(&self, mut vec: Vec<T>) {
        vec.clear();
        self.free.borrow_mut().push(vec);
    }

    /// Drops all pooled capacities above the configured byte budget.
    pub(crate) fn shrink_bytes(&self, max_bytes: usize) {
        let mut free = self.free.borrow_mut();
        let mut total: usize = free
            .iter()
            .map(|v| v.capacity().saturating_mul(std::mem::size_of::<T>()))
            .sum();
        while total > max_bytes {
            if let Some(v) = free.pop() {
                total = total.saturating_sub(v.capacity().saturating_mul(std::mem::size_of::<T>()));
            } else {
                break;
            }
        }
        if total > max_bytes {
            free.clear();
        }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.free
            .borrow()
            .iter()
            .map(|v| v.capacity().saturating_mul(std::mem::size_of::<T>()))
            .sum()
    }
}

/// Guard that returns its vector to the pool when dropped.
pub(crate) struct BufGuard<'a, T> {
    pool: &'a Reuse<T>,
    vec: Vec<T>,
}

impl<T> Deref for BufGuard<'_, T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.vec
    }
}

impl<T> DerefMut for BufGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        &mut self.vec
    }
}

impl<T> Drop for BufGuard<'_, T> {
    fn drop(&mut self) {
        let vec = std::mem::take(&mut self.vec);
        self.pool.put(vec);
    }
}

impl<T: Default> Default for Reuse<T> {
    fn default() -> Self {
        Reuse::new()
    }
}

/// Pool of reusable object builders. Clearing a builder keeps its entry and
/// index capacities, so steady-state object construction is allocation-free.
pub(crate) struct BuilderPool {
    free: RefCell<Vec<ObjBuilder>>,
}

impl BuilderPool {
    pub(crate) const fn new() -> Self {
        BuilderPool {
            free: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn take(&self) -> BuilderGuard<'_> {
        let mut free = self.free.borrow_mut();
        let mut builder = free.pop().unwrap_or_default();
        builder.clear();
        drop(free);
        BuilderGuard {
            pool: self,
            builder,
        }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.free
            .borrow()
            .iter()
            .map(ObjBuilder::retained_bytes)
            .sum()
    }

    pub(crate) fn shrink(&self, max_bytes: usize) {
        let mut free = self.free.borrow_mut();
        let mut total: usize = free.iter().map(ObjBuilder::retained_bytes).sum();
        while total > max_bytes {
            if let Some(b) = free.pop() {
                total = total.saturating_sub(b.retained_bytes());
            } else {
                break;
            }
        }
    }
}

pub(crate) struct BuilderGuard<'a> {
    pool: &'a BuilderPool,
    builder: ObjBuilder,
}

impl Deref for BuilderGuard<'_> {
    type Target = ObjBuilder;
    fn deref(&self) -> &ObjBuilder {
        &self.builder
    }
}

impl DerefMut for BuilderGuard<'_> {
    fn deref_mut(&mut self) -> &mut ObjBuilder {
        &mut self.builder
    }
}

impl Drop for BuilderGuard<'_> {
    fn drop(&mut self) {
        self.builder.clear();
        let b = std::mem::take(&mut self.builder);
        self.pool.free.borrow_mut().push(b);
    }
}

/// Per-session reusable temporary buffers.
pub(crate) struct Pools {
    pub(crate) vals: Reuse<Val>,
    pub(crate) bytes: Reuse<u8>,
    pub(crate) strs: Reuse<Str>,
    pub(crate) keys: Reuse<Str>,
    pub(crate) u32s: Reuse<u32>,
    pub(crate) usizes: Reuse<usize>,
    pub(crate) group_entries: Reuse<crate::group::GroupEntry>,
    pub(crate) str_maps: crate::map::StrMapPool,
    pub(crate) sort_vals: Reuse<Val>,
    pub(crate) builders: BuilderPool,
    pub(crate) formats: crate::format_cache::FormatCache,
    pub(crate) u64_maps: crate::u64map::U64MapPool,
    pub(crate) distinct_nodes: Reuse<(Val, i64)>,
}

impl Pools {
    pub(crate) fn new() -> Self {
        Pools {
            vals: Reuse::new(),
            bytes: Reuse::new(),
            strs: Reuse::new(),
            keys: Reuse::new(),
            u32s: Reuse::new(),
            usizes: Reuse::new(),
            group_entries: Reuse::new(),
            str_maps: crate::map::StrMapPool::new(),
            sort_vals: Reuse::new(),
            builders: BuilderPool::new(),
            formats: crate::format_cache::FormatCache::new(),
            u64_maps: crate::u64map::U64MapPool::new(),
            distinct_nodes: Reuse::new(),
        }
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.vals.retained_bytes()
            + self.bytes.retained_bytes()
            + self.strs.retained_bytes()
            + self.keys.retained_bytes()
            + self.u32s.retained_bytes()
            + self.usizes.retained_bytes()
            + self.group_entries.retained_bytes()
            + self.str_maps.retained_bytes()
            + self.sort_vals.retained_bytes()
            + self.builders.retained_bytes()
            + self.formats.retained_bytes()
            + self.u64_maps.retained_bytes()
            + self.distinct_nodes.retained_bytes()
    }

    pub(crate) fn shrink(&self, max_bytes: usize) {
        let per = max_bytes / 9;
        self.vals.shrink_bytes(per);
        self.bytes.shrink_bytes(per);
        self.strs.shrink_bytes(per);
        self.keys.shrink_bytes(per);
        self.u32s.shrink_bytes(per);
        self.usizes.shrink_bytes(per);
        self.group_entries.shrink_bytes(per);
        self.str_maps.shrink(per);
        self.sort_vals.shrink_bytes(per);
        self.builders.shrink(per);
        self.u64_maps.shrink(per);
        self.distinct_nodes.shrink_bytes(per);
        self.formats.shrink(per);
    }
}

struct NameEntry {
    off: u32,
    len: u32,
    sym: u32,
    hash: u64,
}

/// Per-evaluation symbol table mapping names to dense global ids.
pub(crate) struct SymbolTable {
    bytes: Vec<u8>,
    entries: Vec<NameEntry>,
    slots: Vec<u32>,
    used_slots: Vec<u32>,
    count: usize,
}

impl SymbolTable {
    fn new() -> Self {
        SymbolTable {
            bytes: Vec::new(),
            entries: Vec::new(),
            slots: Vec::new(),
            used_slots: Vec::new(),
            count: 0,
        }
    }

    fn clear(&mut self) {
        for &slot in &self.used_slots {
            if let Some(cell) = self.slots.get_mut(slot as usize) {
                *cell = EMPTY;
            }
        }
        self.used_slots.clear();
        self.bytes.clear();
        self.entries.clear();
        self.count = 0;
    }

    fn ensure_slots(&mut self, extra: usize) {
        let want = (self.entries.len() + extra).saturating_mul(2).max(64);
        if self.slots.len() >= want {
            return;
        }
        let mut cap = self.slots.len().max(64);
        while cap < want {
            cap = cap.saturating_mul(2);
        }
        self.slots.clear();
        self.slots.resize(cap, EMPTY);
        self.rehash();
    }

    fn rehash(&mut self) {
        let cap = self.slots.len();
        if cap == 0 {
            return;
        }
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
    }

    pub(crate) fn lookup(&self, name: &[u8]) -> Option<u32> {
        if self.entries.is_empty() || self.slots.is_empty() {
            return None;
        }
        let hash = crate::util::hash_bytes(name);
        let mask = self.slots.len() - 1;
        let mut slot = (hash as usize) & mask;
        loop {
            let idx = *self.slots.get(slot)?;
            if idx == EMPTY {
                return None;
            }
            let e = self.entries.get(idx as usize)?;
            if e.hash == hash
                && e.len as usize == name.len()
                && self.bytes.get(e.off as usize..(e.off + e.len) as usize) == Some(name)
            {
                return Some(e.sym);
            }
            slot = (slot + 1) & mask;
        }
    }

    pub(crate) fn intern(&mut self, name: &[u8]) -> u32 {
        if let Some(sym) = self.lookup(name) {
            return sym;
        }
        self.intern_new(name)
    }

    pub(crate) fn intern_new(&mut self, name: &[u8]) -> u32 {
        self.ensure_slots(1);
        let hash = crate::util::hash_bytes(name);
        let off = self.bytes.len();
        let len = name.len();
        self.bytes.extend_from_slice(name);
        let sym = self.count as u32;
        self.count += 1;
        self.entries.push(NameEntry {
            off: off as u32,
            len: len as u32,
            sym,
            hash,
        });
        let mask = self.slots.len().saturating_sub(1);
        let mut slot = (hash as usize) & mask;
        while self.slots.get(slot).copied() != Some(EMPTY) {
            slot = (slot + 1) & mask;
        }
        if let Some(cell) = self.slots.get_mut(slot) {
            *cell = (self.entries.len() - 1) as u32;
        }
        self.used_slots.push(slot as u32);
        sym
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RollbackScope {
    pub(crate) mark: StoreMark,
    pub(crate) frames_len: usize,
    pub(crate) binds_len: usize,
    pub(crate) funcs_len: usize,
    pub(crate) escaped: bool,
}

/// Mutable evaluator state reused across evaluations.
pub(crate) struct State {
    pub(crate) frames: Vec<Frame>,
    pub(crate) binds: Vec<Bind>,
    pub(crate) funcs: Vec<FuncValue>,
    pub(crate) partials: Vec<PartialSlot>,
    pub(crate) eval_progs: Vec<Arc<Compiled>>,
    pub(crate) prog_syms: Vec<Vec<u32>>,
    pub(crate) symbols: SymbolTable,
    pub(crate) builtin_map: Vec<u32>,
    pub(crate) regex_scratch: Scratch,
    pub(crate) budget: Budget,
    pub(crate) exec_env: u32,
    pub(crate) max_depth: usize,
    pub(crate) depth: usize,
    pub(crate) apply_depth: usize,
    pub(crate) start: Instant,
    pub(crate) time_limit_ms: u64,
    pub(crate) now_millis: i64,
    pub(crate) rng: u64,
    pub(crate) steps: u64,
    pub(crate) scopes: Vec<RollbackScope>,
    pub(crate) profile: Profile,
    pub(crate) root_sym_count: u32,
    pub(crate) next_prog_id: u32,
    pub(crate) binding_vals: Vec<Val>,
    pub(crate) literal_vals: Vec<Val>,
}

impl State {
    pub(crate) fn new() -> Self {
        State {
            frames: Vec::new(),
            binds: Vec::new(),
            funcs: Vec::new(),
            partials: Vec::new(),
            eval_progs: Vec::new(),
            prog_syms: Vec::new(),
            symbols: SymbolTable::new(),
            builtin_map: Vec::new(),
            regex_scratch: Scratch::new(),
            budget: Budget::with_default(),
            exec_env: NO_FRAME,
            max_depth: 1000,
            depth: 0,
            apply_depth: 0,
            start: Instant::now(),
            time_limit_ms: 0,
            now_millis: 0,
            rng: 1,
            steps: 0,
            scopes: Vec::new(),
            profile: Profile::Standard,
            root_sym_count: 0,
            next_prog_id: 1,
            binding_vals: Vec::new(),
            literal_vals: Vec::new(),
        }
    }

    pub(crate) fn reset_for_eval(
        &mut self,
        max_depth: usize,
        time_limit_ms: u64,
        now: i64,
        profile: Profile,
    ) {
        self.frames.clear();
        self.binds.clear();
        self.funcs.clear();
        self.partials.clear();
        self.eval_progs.clear();
        self.prog_syms.clear();
        self.symbols.clear();
        self.builtin_map.clear();
        self.scopes.clear();
        self.regex_scratch.clear_match();
        self.budget.reset(jsonata_regex::DEFAULT_STEPS);
        self.max_depth = max_depth;
        self.depth = 0;
        self.apply_depth = 0;
        self.start = Instant::now();
        self.time_limit_ms = time_limit_ms;
        self.now_millis = now;
        self.rng = (now as u64) ^ 0x9E37_79B9_7F4A_7C15;
        if self.rng == 0 {
            self.rng = 0x2545_F491_4F6C_DD1D;
        }
        self.steps = 0;
        self.profile = profile;
        self.root_sym_count = 0;
        self.next_prog_id = 1;
        self.binding_vals.clear();
    }

    pub(crate) fn clear_after_eval(&mut self) {
        self.frames.clear();
        self.binds.clear();
        self.funcs.clear();
        self.partials.clear();
        self.eval_progs.clear();
        self.prog_syms.clear();
        self.scopes.clear();
        self.symbols.clear();
        self.builtin_map.clear();
        self.binding_vals.clear();
        self.regex_scratch.clear_match();
    }

    pub(crate) fn live_bytes(&self) -> usize {
        self.frames.len() * std::mem::size_of::<Frame>()
            + self.binds.len() * std::mem::size_of::<Bind>()
            + self.funcs.len() * std::mem::size_of::<FuncValue>()
            + self.partials.len() * std::mem::size_of::<PartialSlot>()
            + self.scopes.len() * std::mem::size_of::<RollbackScope>()
            + self.binding_vals.len() * std::mem::size_of::<Val>()
            + self.literal_vals.len() * std::mem::size_of::<Val>()
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.frames.capacity() * std::mem::size_of::<Frame>()
            + self.binds.capacity() * std::mem::size_of::<Bind>()
            + self.funcs.capacity() * std::mem::size_of::<FuncValue>()
            + self.partials.capacity() * std::mem::size_of::<PartialSlot>()
            + self.eval_progs.capacity() * std::mem::size_of::<Arc<Compiled>>()
            + self.prog_syms.capacity() * std::mem::size_of::<Vec<u32>>()
            + self.scopes.capacity() * std::mem::size_of::<RollbackScope>()
            + self.binding_vals.capacity() * std::mem::size_of::<Val>()
            + self.literal_vals.capacity() * std::mem::size_of::<Val>()
    }

    pub(crate) fn shrink(&mut self, max_bytes: usize) {
        if self.retained_bytes() <= max_bytes {
            return;
        }
        self.frames.shrink_to_fit();
        self.binds.shrink_to_fit();
        self.funcs.shrink_to_fit();
        self.partials.shrink_to_fit();
        self.eval_progs.shrink_to_fit();
        self.prog_syms.shrink_to_fit();
        self.scopes.shrink_to_fit();
        self.binding_vals.shrink_to_fit();
        self.literal_vals.shrink_to_fit();
    }
}
