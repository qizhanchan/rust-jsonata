//! Tuple streams used for `@` focus bindings and `#` index bindings.

use jsonata_parser::{NodeId, NodeKind};
use jsonata_value::{ArrFlags, ObjBuilder, Val};

use crate::err::Fault;
use crate::interp::Interp;

impl<'a> Interp<'a> {
    pub(crate) fn tuple_copy(&mut self, src: Val) -> Result<crate::state::BuilderGuard<'a>, Fault> {
        let mut b = self.take_builder();
        if let Val::Obj(id) = src {
            let n = self.store.obj_len_at(id);
            for i in 0..n {
                let Some(e) = self.store.obj_entry(src, i).copied() else {
                    continue;
                };
                b.add_str(self.store, e.key, e.val)
                    .map_err(|err| self.wrap_store_error(err))?;
            }
        }
        Ok(b)
    }

    pub(crate) fn tuple_set(
        &mut self,
        b: &mut crate::state::BuilderGuard<'_>,
        key: &[u8],
        val: Val,
    ) -> Result<(), Fault> {
        let mut key_buf = self.tmp_bytes();
        key_buf.clear();
        key_buf.extend_from_slice(key);
        let h = self.put_bytes(&key_buf)?;
        b.add_str(self.store, h, val)
            .map_err(|err| self.wrap_store_error(err))?;
        Ok(())
    }

    pub(crate) fn tuple_get(&self, v: Val, key: &[u8]) -> Option<Val> {
        self.store.obj_get(v, key)
    }

    pub(crate) fn put_tuple(&mut self, b: &ObjBuilder) -> Result<Val, Fault> {
        self.store
            .put_obj(b)
            .map_err(|err| self.wrap_store_error(err))
    }

    pub(crate) fn make_tuple_one(&mut self, item: Val) -> Result<Val, Fault> {
        let mut b = self.take_builder();
        self.tuple_set(&mut b, b"@", item)?;
        self.put_tuple(&b)
    }

    pub(crate) fn frame_from_tuple(&mut self, parent: u32, tuple: Val) -> u32 {
        let fr = self.new_frame(parent);
        if let Val::Obj(id) = tuple {
            let n = self.store.obj_len_at(id);
            let mut key_buf = self.tmp_bytes();
            for i in 0..n {
                let Some(e) = self.store.obj_entry(tuple, i).copied() else {
                    continue;
                };
                key_buf.clear();
                key_buf.extend_from_slice(self.store.bytes(e.key));
                let sym = self.intern_name(&key_buf);
                self.bind_sym(fr, sym, e.val);
            }
        }
        fr
    }

    pub(crate) fn eval_tuple_step(
        &mut self,
        prog: &crate::compile::Compiled,
        step_id: NodeId,
        input: Val,
        tuple_bindings: Val,
        has_tuple: bool,
        env: u32,
    ) -> Result<Val, Fault> {
        let Some(step) = prog.program.node(step_id) else {
            return Ok(Val::Undef);
        };
        if matches!(step.kind, NodeKind::Sort { .. }) {
            let mut result = if has_tuple {
                self.eval_sort_expr(prog, step_id, tuple_bindings, env)?
            } else {
                let sorted = self.eval_sort_expr(prog, step_id, input, env)?;
                let mut tuples = self.tmp_vals();
                tuples.clear();
                if let Val::Arr(id) = sorted {
                    let cnt = self.store.arr_len_at(id);
                    for ss in 0..cnt {
                        let mut b = self.tuple_copy(Val::Undef)?;
                        let item = self.store.arr_at_id(id, ss);
                        self.tuple_set(&mut b, b"@", item)?;
                        if let Some(index_sym) = prog.program.extras(step_id).and_then(|e| e.index)
                        {
                            let key = prog.program.symbol_bytes(index_sym);
                            self.tuple_set(&mut b, key, Val::Int(ss as i64))?;
                        }
                        let tv = self.put_tuple(&b)?;
                        tuples.push(tv);
                    }
                }
                self.put_arr(&tuples, ArrFlags::SEQUENCE | ArrFlags::TUPLE_STREAM)?
            };
            if let Some(stages) = prog.program.extras(step_id).and_then(|e| e.stages) {
                result = self.eval_stages(prog, stages, result, env)?;
            }
            return Ok(result);
        }
        let mut base_tuples = self.tmp_vals();
        base_tuples.clear();
        if !has_tuple {
            if let Val::Arr(id) = input {
                let cnt = self.store.arr_len_at(id);
                for i in 0..cnt {
                    let item = self.store.arr_at_id(id, i);
                    let tv = self.make_tuple_one(item)?;
                    base_tuples.push(tv);
                }
            }
        } else if let Val::Arr(id) = tuple_bindings {
            let cnt = self.store.arr_len_at(id);
            for i in 0..cnt {
                base_tuples.push(self.store.arr_at_id(id, i));
            }
        }
        let mut out_tuples = self.tmp_vals();
        out_tuples.clear();
        let extras = prog.program.extras(step_id).copied();
        let focus_key = extras
            .and_then(|e| e.focus)
            .map(|sym| prog.program.symbol_bytes(sym))
            .filter(|bytes| !bytes.is_empty());
        let index_key = extras
            .and_then(|e| e.index)
            .map(|sym| prog.program.symbol_bytes(sym));
        let ancestor_label = extras.and_then(|e| e.ancestor).and_then(|slot_id| {
            prog.program
                .slot(slot_id)
                .map(|slot| prog.program.symbol_bytes(slot.label))
        });
        let has_stages = extras.and_then(|e| e.stages).is_some();
        for ee in 0..base_tuples.len() {
            self.tick()?;
            let tup = base_tuples[ee];
            let step_env = self.frame_from_tuple(env, tup);
            let item_at = self.tuple_get(tup, b"@").unwrap_or(Val::Undef);
            let res = self.evaluate(prog, step_id, item_at, step_env)?;
            if res == Val::Undef {
                continue;
            }
            let mut res_list = self.tmp_vals();
            res_list.clear();
            let wrap_single = match res {
                Val::Arr(_) => self.flag(res, ArrFlags::CONS) && !has_stages,
                _ => true,
            };
            if wrap_single {
                res_list.push(res);
            } else if let Val::Arr(id) = res {
                let rcnt = self.store.arr_len_at(id);
                for bb in 0..rcnt {
                    res_list.push(self.store.arr_at_id(id, bb));
                }
            }
            let res_is_tuple_stream =
                matches!(res, Val::Arr(_)) && self.flag(res, ArrFlags::TUPLE_STREAM);
            for bb in 0..res_list.len() {
                let mut b = self.tuple_copy(tup)?;
                let rv = res_list[bb];
                if res_is_tuple_stream {
                    if let Val::Obj(oid) = rv {
                        let ocnt = self.store.obj_len_at(oid);
                        for k in 0..ocnt {
                            let Some(oe) = self.store.obj_entry(rv, k).copied() else {
                                continue;
                            };
                            b.add_str(self.store, oe.key, oe.val)
                                .map_err(|err| self.wrap_store_error(err))?;
                        }
                    }
                } else {
                    if let Some(key) = focus_key {
                        self.tuple_set(&mut b, key, rv)?;
                        let old_at = self.tuple_get(tup, b"@").unwrap_or(Val::Undef);
                        self.tuple_set(&mut b, b"@", old_at)?;
                    } else {
                        self.tuple_set(&mut b, b"@", rv)?;
                    }
                    if let Some(key) = index_key {
                        self.tuple_set(&mut b, key, Val::Int(bb as i64))?;
                    }
                    if let Some(label) = ancestor_label {
                        self.tuple_set(&mut b, label, item_at)?;
                    }
                }
                let nt = self.put_tuple(&b)?;
                out_tuples.push(nt);
            }
        }
        let mut result = self.put_arr(&out_tuples, ArrFlags::SEQUENCE | ArrFlags::TUPLE_STREAM)?;
        if let Some(stages) = extras.and_then(|e| e.stages) {
            result = self.eval_stages(prog, stages, result, env)?;
        }
        Ok(result)
    }
}
