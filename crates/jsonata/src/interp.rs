//! Per-evaluation interpreter state and low-level helpers.

use std::sync::Arc;
use std::time::SystemTime;

use jsonata_parser::Symbol;
use jsonata_value::{ArrFlags, FuncId, Store, Str, Val};

use crate::compile::Compiled;
use crate::err::{ErrorCode, ErrorPhase, ErrorValue, Fault};
use crate::state::{
    Bind, BufGuard, EMPTY, Frame, FuncValue, NO_BINDING, NO_FRAME, Pools, RollbackScope, State,
};
use crate::tables::BUILTINS;

pub(crate) struct Interp<'a> {
    pub(crate) store: &'a mut Store,
    pub(crate) state: &'a mut State,
    pub(crate) pools: &'a Pools,
    pub(crate) root: &'a Compiled,
    pub(crate) out: &'a mut Vec<u8>,
}

impl<'a> Interp<'a> {
    pub(crate) fn new(
        store: &'a mut Store,
        state: &'a mut State,
        pools: &'a Pools,
        root: &'a Compiled,
        out: &'a mut Vec<u8>,
    ) -> Self {
        Interp {
            store,
            state,
            pools,
            root,
            out,
        }
    }

    // ---- guards and errors -------------------------------------------------

    pub(crate) fn now_millis() -> i64 {
        match SystemTime::now().duration_since(SystemTime::UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
            Err(_) => 0,
        }
    }

    pub(crate) fn err(&self, code: ErrorCode) -> Fault {
        Fault::new(code)
    }

    pub(crate) fn to_error_value(&self, v: Val) -> Option<ErrorValue> {
        match v {
            Val::Undef | Val::Func(_) => None,
            Val::Str(s) => Some(ErrorValue::String(self.store.bytes(s).to_vec())),
            other => {
                let mut buf = Vec::new();
                jsonata_value::encode(self.store, other, &mut buf);
                Some(ErrorValue::Json(buf))
            }
        }
    }

    pub(crate) fn wrap_store_error(&self, err: jsonata_value::Error) -> Fault {
        let mut e = Fault::from_value(err);
        e = e.with_phase(ErrorPhase::Evaluate);
        e.finalize()
    }

    pub(crate) fn check_time(&mut self) -> Result<(), Fault> {
        if self.state.time_limit_ms == 0 {
            return Ok(());
        }
        let elapsed = self.state.start.elapsed().as_millis();
        if elapsed > u128::from(self.state.time_limit_ms) {
            return Err(self
                .err(ErrorCode::D1012)
                .with_value(ErrorValue::Number(self.state.time_limit_ms as f64)));
        }
        Ok(())
    }

    #[inline(always)]
    pub(crate) fn tick(&mut self) -> Result<(), Fault> {
        let steps = self.state.steps.wrapping_add(1);
        self.state.steps = steps;
        if steps & 0xFF == 0 {
            self.tick_slow()?;
        }
        Ok(())
    }

    #[cold]
    fn tick_slow(&mut self) -> Result<(), Fault> {
        self.check_time()?;
        let used = self
            .store
            .used_bytes()
            .saturating_add(self.state.live_bytes());
        if used > self.store.limit() {
            return Err(self.wrap_store_error(jsonata_value::Error::limit(self.store.limit())));
        }
        Ok(())
    }

    #[inline(always)]
    pub(crate) fn guard(&mut self) -> Result<(), Fault> {
        if self.state.depth > self.state.max_depth {
            return Err(self.depth_error());
        }
        self.tick()
    }

    #[cold]
    pub(crate) fn depth_error(&self) -> Fault {
        self.err(ErrorCode::D1011)
            .with_value(ErrorValue::Number(self.state.max_depth as f64))
    }

    // ---- store helpers -----------------------------------------------------

    pub(crate) fn put_arr(&mut self, vals: &[Val], flags: ArrFlags) -> Result<Val, Fault> {
        self.store
            .put_arr(vals, flags)
            .map_err(|e| self.wrap_store_error(e))
    }

    pub(crate) fn put_bytes(&mut self, bytes: &[u8]) -> Result<Str, Fault> {
        self.store
            .put_bytes(bytes)
            .map_err(|e| self.wrap_store_error(e))
    }

    pub(crate) fn put_str(&mut self, text: &str) -> Result<Val, Fault> {
        let s = self.put_bytes(text.as_bytes())?;
        Ok(Val::Str(s))
    }

    pub(crate) fn put_seq(&mut self, vals: &[Val]) -> Result<Val, Fault> {
        self.put_arr(vals, ArrFlags::SEQUENCE)
    }

    pub(crate) fn carr(&self, v: Val) -> bool {
        self.store.arr_flags(v).contains(ArrFlags::SEQUENCE)
    }

    pub(crate) fn flag(&self, v: Val, f: ArrFlags) -> bool {
        self.store.arr_flags(v).contains(f)
    }

    // ---- symbols, frames, bindings, funcs ---------------------------------

    pub(crate) fn ensure_sym_slot(&mut self, sym: u32) {
        let need = sym as usize + 1;
        if self.state.builtin_map.len() < need {
            self.state.builtin_map.resize(need, EMPTY);
        }
    }

    pub(crate) fn intern_name(&mut self, name: &[u8]) -> u32 {
        let sym = self.state.symbols.intern(name);
        self.ensure_sym_slot(sym);
        sym
    }

    pub(crate) fn init_symbols(&mut self, prog: &Compiled) -> Result<(), Fault> {
        let count = prog.program.symbol_count();
        for i in 0..count {
            let bytes = prog.program.symbol_bytes(Symbol(i as u32));
            let sym = self.state.symbols.intern(bytes);
            self.ensure_sym_slot(sym);
        }
        self.state.root_sym_count = count as u32;
        // Builtin functions live at funcs[i] for BuiltinId index i.
        for (index, def) in BUILTINS.iter().enumerate() {
            let id = def.id;
            self.state.funcs.push(FuncValue::Builtin(id));
            let sym = self.state.symbols.intern(def.name.as_bytes());
            self.ensure_sym_slot(sym);
            if let Some(cell) = self.state.builtin_map.get_mut(sym as usize) {
                *cell = index as u32;
            }
        }
        Ok(())
    }

    pub(crate) fn preload_literals(&mut self, prog: &Compiled) -> Result<(), Fault> {
        if prog.literals.is_empty() {
            return Ok(());
        }
        let node_count = prog.program.nodes().len();
        if self.state.literal_vals.len() < node_count {
            self.state.literal_vals.resize(node_count, Val::Undef);
        }
        for literal in &prog.literals {
            let s = self.put_bytes(prog.program.text(literal.text))?;
            let value = if literal.big {
                Val::Big(s)
            } else {
                Val::Str(s)
            };
            if let Some(slot) = self.state.literal_vals.get_mut(literal.node as usize) {
                *slot = value;
            }
        }
        Ok(())
    }

    pub(crate) fn global_sym(&self, prog_id: u32, local: Symbol) -> u32 {
        let li = local.index();
        if prog_id == 0 {
            return local.0;
        }
        let idx = (prog_id - 1) as usize;
        self.state
            .prog_syms
            .get(idx)
            .and_then(|v| v.get(li).copied())
            .unwrap_or(0)
    }

    pub(crate) fn new_frame(&mut self, parent: u32) -> u32 {
        let id = self.state.frames.len() as u32;
        self.state.frames.push(Frame {
            parent,
            head: NO_BINDING,
        });
        id
    }

    pub(crate) fn bind_sym(&mut self, env: u32, sym: u32, v: Val) {
        if (env as usize) >= self.state.frames.len() {
            return;
        }
        let next = self.state.frames[env as usize].head;
        let idx = self.state.binds.len() as i32;
        self.state.binds.push(Bind { sym, val: v, next });
        self.state.frames[env as usize].head = idx;
        self.escape_bind(env);
    }

    pub(crate) fn lookup_sym(&self, env: u32, sym: u32) -> Option<Val> {
        let mut e = env;
        while e != NO_FRAME && (e as usize) < self.state.frames.len() {
            let mut idx = self.state.frames[e as usize].head;
            while idx != NO_BINDING && (idx as usize) < self.state.binds.len() {
                let b = &self.state.binds[idx as usize];
                if b.sym == sym {
                    return Some(b.val);
                }
                idx = b.next;
            }
            e = self.state.frames[e as usize].parent;
        }
        if let Some(&bid) = self.state.builtin_map.get(sym as usize)
            && bid != EMPTY
        {
            return Some(Val::Func(FuncId::new(bid)));
        }
        None
    }

    pub(crate) fn lookup_name(&self, env: u32, name: &[u8]) -> Option<Val> {
        let sym = self.state.symbols.lookup(name)?;
        self.lookup_sym(env, sym)
    }

    pub(crate) fn new_func(&mut self, rec: FuncValue) -> Val {
        self.escape_rollback();
        let idx = self.state.funcs.len() as u32;
        self.state.funcs.push(rec);
        Val::Func(FuncId::new(idx))
    }

    pub(crate) fn func_rec(&self, v: Val) -> Option<&FuncValue> {
        match v {
            Val::Func(id) => self.state.funcs.get(id.get() as usize),
            _ => None,
        }
    }

    pub(crate) fn is_callable(&self, v: Val) -> bool {
        matches!(
            self.func_rec(v),
            Some(f) if !matches!(f, FuncValue::Moment { .. })
        )
    }

    pub(crate) fn is_moment(&self, v: Val) -> bool {
        matches!(self.func_rec(v), Some(FuncValue::Moment { .. }))
    }

    pub(crate) fn moment_of(&self, v: Val) -> Option<jsonata_ext::moment::Moment> {
        match self.func_rec(v) {
            Some(FuncValue::Moment { moment }) => Some(*moment),
            _ => None,
        }
    }

    pub(crate) fn get_arity(&self, v: Val) -> u16 {
        self.func_rec(v).map_or(0, FuncValue::arity)
    }

    // ---- rollback scopes ---------------------------------------------------

    pub(crate) fn begin_rollback(&mut self) -> usize {
        let scope = RollbackScope {
            mark: self.store.mark(),
            frames_len: self.state.frames.len(),
            binds_len: self.state.binds.len(),
            funcs_len: self.state.funcs.len(),
            escaped: false,
        };
        self.state.scopes.push(scope);
        self.state.scopes.len() - 1
    }

    pub(crate) fn escape_rollback(&mut self) {
        for scope in &mut self.state.scopes {
            scope.escaped = true;
        }
    }

    pub(crate) fn escape_bind(&mut self, env: u32) {
        for scope in &mut self.state.scopes {
            if (env as usize) < scope.frames_len {
                scope.escaped = true;
            }
        }
    }

    pub(crate) fn end_rollback(&mut self, idx: usize, do_rollback: bool) {
        let Some(scope) = self.state.scopes.get(idx).copied() else {
            return;
        };
        self.state.scopes.truncate(idx);
        if do_rollback && !scope.escaped {
            self.store.rollback(scope.mark);
            self.state.frames.truncate(scope.frames_len);
            self.state.binds.truncate(scope.binds_len);
            self.state.funcs.truncate(scope.funcs_len);
        }
    }

    // ---- temporary buffers -------------------------------------------------

    pub(crate) fn tmp_vals(&self) -> BufGuard<'a, Val> {
        let pools = self.pools;
        pools.vals.take()
    }

    pub(crate) fn tmp_bytes(&self) -> BufGuard<'a, u8> {
        let pools = self.pools;
        pools.bytes.take()
    }

    pub(crate) fn tmp_strs(&self) -> BufGuard<'a, Str> {
        let pools = self.pools;
        pools.strs.take()
    }

    pub(crate) fn take_builder(&self) -> crate::state::BuilderGuard<'a> {
        let pools = self.pools;
        pools.builders.take()
    }

    // ---- misc value helpers ------------------------------------------------

    pub(crate) fn next_random(&mut self) -> f64 {
        let mut x = self.state.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state.rng = x;
        let v = x.wrapping_mul(2_685_821_657_736_338_717);
        ((v >> 11) as f64) / 9_007_199_254_740_992.0
    }

    pub(crate) fn make_num(&self, f: f64) -> Val {
        jsonata_value::from_f64(f)
    }

    pub(crate) fn compile_dynamic(&mut self, src: &[u8]) -> Result<Arc<Compiled>, Fault> {
        self.check_time()?;
        if self.state.depth >= self.state.max_depth {
            return Err(self
                .err(ErrorCode::D1011)
                .with_value(ErrorValue::Number(self.state.max_depth as f64)));
        }
        let program = jsonata_parser::parse(src).map_err(Fault::from_parser)?;
        let mut compiled = Compiled::new(program, 0)?;
        let cost = compiled.estimate_bytes();
        self.store
            .charge(cost)
            .map_err(|e| self.wrap_store_error(e))?;
        // Map the dynamic program's symbols into the global symbol table.
        let count = compiled.program.symbol_count();
        let mut syms = Vec::with_capacity(count);
        for i in 0..count {
            let bytes = compiled.program.symbol_bytes(Symbol(i as u32)).to_vec();
            let sym = self.intern_name(&bytes);
            syms.push(sym);
        }
        let prog_id = self.state.next_prog_id;
        self.state.next_prog_id = self.state.next_prog_id.saturating_add(1);
        compiled.id = prog_id;
        self.escape_rollback();
        let arc = Arc::new(compiled);
        self.state.eval_progs.push(Arc::clone(&arc));
        self.state.prog_syms.push(syms);
        Ok(arc)
    }

    pub(crate) fn ensure_depth_increment(&mut self) {
        self.state.depth = self.state.depth.saturating_add(1);
    }

    pub(crate) fn depth_decrement(&mut self) {
        self.state.depth = self.state.depth.saturating_sub(1);
    }
}
