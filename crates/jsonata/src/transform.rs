//! Object transformation operator (`|pattern|update,delete|`).

use std::collections::{HashMap, HashSet};

use jsonata_parser::{NO_NODE, NodeId, NodeKind};
use jsonata_value::{ArrFlags, ArrId, ObjId, Str, Val};

use crate::compile::Compiled;
use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;

struct EditOp {
    is_delete: bool,
    key: Str,
    val: Val,
}

struct EditList {
    ops: Vec<EditOp>,
}

struct TransformEdits {
    obj_lists: Vec<EditList>,
    obj_map: HashMap<ObjId, usize>,
    arr_lists: Vec<EditList>,
    arr_map: HashMap<ArrId, usize>,
    any: bool,
}

impl TransformEdits {
    fn new() -> Self {
        TransformEdits {
            obj_lists: Vec::new(),
            obj_map: HashMap::new(),
            arr_lists: Vec::new(),
            arr_map: HashMap::new(),
            any: false,
        }
    }

    fn add_obj(&mut self, handle: ObjId, op: EditOp) {
        let idx = match self.obj_map.get(&handle).copied() {
            Some(i) => i,
            None => {
                let i = self.obj_lists.len();
                self.obj_lists.push(EditList { ops: Vec::new() });
                self.obj_map.insert(handle, i);
                i
            }
        };
        if let Some(list) = self.obj_lists.get_mut(idx) {
            list.ops.push(op);
        }
        self.any = true;
    }

    fn add_arr(&mut self, handle: ArrId, op: EditOp) {
        let idx = match self.arr_map.get(&handle).copied() {
            Some(i) => i,
            None => {
                let i = self.arr_lists.len();
                self.arr_lists.push(EditList { ops: Vec::new() });
                self.arr_map.insert(handle, i);
                i
            }
        };
        if let Some(list) = self.arr_lists.get_mut(idx) {
            list.ops.push(op);
        }
        self.any = true;
    }
}

impl Interp<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn eval_transform(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        node: &jsonata_parser::Node,
        _pattern: NodeId,
        _update: NodeId,
        _delete: NodeId,
        env: u32,
    ) -> Val {
        let _ = node;
        self.new_func(crate::state::FuncValue::Transform {
            prog_id: prog.id,
            node: node_id,
            env,
        })
    }

    pub(crate) fn apply_transform(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        env: u32,
        obj: Val,
    ) -> Result<Val, Fault> {
        if obj == Val::Undef {
            return Ok(Val::Undef);
        }
        let Some(node) = prog.program.node(node_id) else {
            return Ok(Val::Undef);
        };
        let NodeKind::Transform {
            pattern,
            update,
            delete,
        } = &node.kind
        else {
            return Ok(Val::Undef);
        };
        let pattern = *pattern;
        let update = *update;
        let delete = *delete;
        let clone_sym = self.intern_name(b"clone");
        let Some(clone_func) = self.lookup_sym(self.state.exec_env, clone_sym) else {
            let mut e = Fault::new(ErrorCode::T2013);
            e.position = node.position;
            return Err(e);
        };
        if !self.is_callable(clone_func) {
            let mut e = Fault::new(ErrorCode::T2013);
            e.position = node.position;
            return Err(e);
        }
        let clone_args = [obj];
        let result = self.apply(clone_func, &clone_args, Val::Null, env, prog, None, None)?;
        let matches = self.evaluate(prog, pattern, result, env)?;
        if matches == Val::Undef {
            return Ok(result);
        }
        let mut match_list = self.tmp_vals();
        match_list.clear();
        if let Val::Arr(id) = matches {
            let cnt = self.store.arr_len_at(id);
            for i in 0..cnt {
                match_list.push(self.store.arr_at_id(id, i));
            }
        } else {
            match_list.push(matches);
        }
        let (copy_arrays, copy_objs) = self.collect_objects(result);
        for &matched in match_list.iter() {
            match matched {
                Val::Arr(id) => {
                    if !copy_arrays.contains(&id) {
                        let mut e = Fault::new(ErrorCode::D1014);
                        e.position = node.position;
                        return Err(e);
                    }
                }
                Val::Obj(id) => {
                    if !copy_objs.contains(&id) {
                        let mut e = Fault::new(ErrorCode::D1014);
                        e.position = node.position;
                        return Err(e);
                    }
                }
                Val::Func(_) => {
                    let mut e = Fault::new(ErrorCode::D1014);
                    e.position = node.position;
                    return Err(e);
                }
                _ => {}
            }
        }
        let mut edits = TransformEdits::new();
        for &matched in match_list.iter() {
            self.tick()?;
            let upd = self.evaluate(prog, update, matched, env)?;
            if upd != Val::Undef {
                let Val::Obj(upd_obj) = upd else {
                    let upd_node = prog.program.node(update);
                    let mut e = Fault::new(ErrorCode::T2011);
                    e.position = upd_node.and_then(|n| n.position);
                    if !self.is_callable(upd) {
                        e.value = self.to_error_value(upd);
                    }
                    return Err(e);
                };
                let ucnt = self.store.obj_len_at(upd_obj);
                for k in 0..ucnt {
                    let Some(ue) = self.store.obj_entry(upd, k).copied() else {
                        continue;
                    };
                    match matched {
                        Val::Obj(oi) => edits.add_obj(
                            oi,
                            EditOp {
                                is_delete: false,
                                key: ue.key,
                                val: ue.val,
                            },
                        ),
                        Val::Arr(ai) => edits.add_arr(
                            ai,
                            EditOp {
                                is_delete: false,
                                key: ue.key,
                                val: ue.val,
                            },
                        ),
                        _ => {}
                    }
                }
            }
            if delete.0 != NO_NODE.0 {
                let deletions = self.evaluate(prog, delete, matched, env)?;
                if deletions != Val::Undef {
                    let del_node = prog.program.node(delete);
                    let orig = deletions;
                    let mut del_list = self.tmp_vals();
                    del_list.clear();
                    if let Val::Arr(id) = deletions {
                        let cnt = self.store.arr_len_at(id);
                        for k in 0..cnt {
                            del_list.push(self.store.arr_at_id(id, k));
                        }
                    } else {
                        del_list.push(deletions);
                    }
                    let mut all_strs = true;
                    for &d in del_list.iter() {
                        if !matches!(d, Val::Str(_)) {
                            all_strs = false;
                            break;
                        }
                    }
                    if !all_strs {
                        let mut e = Fault::new(ErrorCode::T2012);
                        e.position = del_node.and_then(|n| n.position);
                        e.value = self.to_error_value(orig);
                        return Err(e);
                    }
                    for &d in del_list.iter() {
                        let Val::Str(key) = d else { continue };
                        match matched {
                            Val::Obj(oi) => edits.add_obj(
                                oi,
                                EditOp {
                                    is_delete: true,
                                    key,
                                    val: Val::Undef,
                                },
                            ),
                            Val::Arr(ai) => edits.add_arr(
                                ai,
                                EditOp {
                                    is_delete: true,
                                    key,
                                    val: Val::Undef,
                                },
                            ),
                            _ => {}
                        }
                    }
                }
            }
        }
        if !edits.any {
            return Ok(result);
        }
        let (rebuilt, _) = self.rebuild_value(result, &edits)?;
        Ok(rebuilt)
    }

    fn collect_objects(&mut self, v: Val) -> (HashSet<ArrId>, HashSet<ObjId>) {
        let mut arrays = HashSet::new();
        let mut objs = HashSet::new();
        let mut pending = self.tmp_vals();
        pending.clear();
        pending.push(v);
        while let Some(item) = pending.pop() {
            match item {
                Val::Arr(id) => {
                    if !arrays.insert(id) {
                        continue;
                    }
                    let cnt = self.store.arr_len_at(id);
                    for i in 0..cnt {
                        pending.push(self.store.arr_at_id(id, i));
                    }
                }
                Val::Obj(id) => {
                    if !objs.insert(id) {
                        continue;
                    }
                    let cnt = self.store.obj_len_at(id);
                    for i in 0..cnt {
                        if let Some(e) = self.store.obj_entry(item, i).copied() {
                            pending.push(e.val);
                        }
                    }
                }
                _ => {}
            }
        }
        (arrays, objs)
    }

    fn rebuild_value(&mut self, v: Val, edits: &TransformEdits) -> Result<(Val, bool), Fault> {
        stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
            self.rebuild_value_inner(v, edits)
        })
    }

    fn rebuild_value_inner(
        &mut self,
        v: Val,
        edits: &TransformEdits,
    ) -> Result<(Val, bool), Fault> {
        self.tick()?;
        match v {
            Val::Obj(handle) => {
                let cnt = self.store.obj_len_at(handle);
                let mut new_vals = Vec::with_capacity(cnt);
                let mut child_changed = false;
                for i in 0..cnt {
                    if i & 0xFFF == 0 {
                        self.tick()?;
                    }
                    let Some(e) = self.store.obj_entry(v, i).copied() else {
                        continue;
                    };
                    let (nv, ch) = self.rebuild_value(e.val, edits)?;
                    new_vals.push(nv);
                    if ch {
                        child_changed = true;
                    }
                }
                let edited_idx = edits.obj_map.get(&handle).copied();
                if edited_idx.is_none() && !child_changed {
                    return Ok((v, false));
                }
                if edited_idx.is_none() {
                    let mut b = self.take_builder();
                    for (i, &nv) in new_vals.iter().enumerate() {
                        let Some(e) = self.store.obj_entry(v, i).copied() else {
                            continue;
                        };
                        b.add_str(self.store, e.key, nv)
                            .map_err(|err| self.wrap_store_error(err))?;
                    }
                    let rv = self
                        .store
                        .put_obj(&b)
                        .map_err(|err| self.wrap_store_error(err))?;
                    return Ok((rv, true));
                }
                let mut keys: Vec<Str> = Vec::new();
                let mut vals: Vec<Val> = Vec::new();
                let mut alive: Vec<bool> = Vec::new();
                for (i, &nv) in new_vals.iter().enumerate() {
                    let Some(e) = self.store.obj_entry(v, i).copied() else {
                        continue;
                    };
                    keys.push(e.key);
                    vals.push(nv);
                    alive.push(true);
                }
                let mut ops_copy: Vec<&EditOp> = Vec::new();
                if let Some(idx) = edited_idx
                    && let Some(list) = edits.obj_lists.get(idx)
                {
                    ops_copy.extend(list.ops.iter());
                }
                for op in ops_copy {
                    let pos = keys.iter().position(|k| self.store.str_equal(*k, op.key));
                    if op.is_delete {
                        if let Some(p) = pos {
                            alive[p] = false;
                        }
                        continue;
                    }
                    let (nv, _) = self.rebuild_value(op.val, edits)?;
                    if let Some(p) = pos {
                        vals[p] = nv;
                    } else {
                        keys.push(op.key);
                        vals.push(nv);
                        alive.push(true);
                    }
                }
                let mut b = self.take_builder();
                for i in 0..keys.len() {
                    if !alive[i] {
                        continue;
                    }
                    b.add_str(self.store, keys[i], vals[i])
                        .map_err(|err| self.wrap_store_error(err))?;
                }
                let rv = self
                    .store
                    .put_obj(&b)
                    .map_err(|err| self.wrap_store_error(err))?;
                Ok((rv, true))
            }
            Val::Arr(handle) => {
                let cnt = self.store.arr_len_at(handle);
                let mut vals: Vec<Val> = Vec::with_capacity(cnt);
                let mut child_changed = false;
                for i in 0..cnt {
                    if i & 0xFFF == 0 {
                        self.tick()?;
                    }
                    let item = self.store.arr_at_id(handle, i);
                    let (nv, ch) = self.rebuild_value(item, edits)?;
                    vals.push(nv);
                    if ch {
                        child_changed = true;
                    }
                }
                let edited_idx = edits.arr_map.get(&handle).copied();
                if edited_idx.is_none() && !child_changed {
                    return Ok((v, false));
                }
                if let Some(idx) = edited_idx {
                    let mut ops_copy = Vec::new();
                    if let Some(list) = edits.arr_lists.get(idx) {
                        for op in &list.ops {
                            ops_copy.push((op.is_delete, op.key, op.val));
                        }
                    }
                    for (is_delete, key, op_val) in ops_copy {
                        let key_bytes = self.store.bytes(key).to_vec();
                        let Some(idx) = parse_array_index(&key_bytes) else {
                            continue;
                        };
                        if is_delete {
                            if idx < vals.len() {
                                vals[idx] = Val::Undef;
                            }
                            continue;
                        }
                        let (nv, _) = self.rebuild_value(op_val, edits)?;
                        while vals.len() <= idx {
                            vals.push(Val::Undef);
                        }
                        vals[idx] = nv;
                    }
                }
                let rv = self
                    .store
                    .put_arr(&vals, ArrFlags::EMPTY)
                    .map_err(|err| self.wrap_store_error(err))?;
                Ok((rv, true))
            }
            _ => Ok((v, false)),
        }
    }
}

fn parse_array_index(key: &[u8]) -> Option<usize> {
    if key.is_empty() || (key.len() > 1 && key[0] == b'0') {
        return None;
    }
    let mut v: u64 = 0;
    for &c in key {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v.checked_mul(10)?.checked_add(u64::from(c - b'0'))?;
        if v > 0xFFFF_FFFE {
            return None;
        }
    }
    usize::try_from(v).ok()
}
