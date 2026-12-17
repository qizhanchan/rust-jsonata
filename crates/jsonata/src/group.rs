//! Object construction and grouping (`{...}`).

use jsonata_parser::{List, NodeId};
use jsonata_value::{ArrFlags, Str, Val};

use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;

/// One accumulator for a group key.
pub(crate) struct GroupEntry {
    pub(crate) data: Val,
    pub(crate) has_list: bool,
    pub(crate) list: Vec<Val>,
    pub(crate) expr_index: usize,
    pub(crate) key: Str,
}

impl GroupEntry {
    pub(crate) fn new(data: Val, expr_index: usize) -> Self {
        GroupEntry {
            data,
            has_list: false,
            list: Vec::new(),
            expr_index,
            key: Str::default(),
        }
    }
}

pub(crate) fn group_append(
    interp: &mut Interp<'_>,
    ent: &mut GroupEntry,
    item: Val,
) -> Result<(), Fault> {
    if item == Val::Undef {
        return Ok(());
    }
    if ent.data == Val::Undef {
        ent.data = item;
        return Ok(());
    }
    if !ent.has_list {
        let mut list = interp.pools.vals.take_vec();
        list.clear();
        if let Val::Arr(id) = ent.data {
            let cnt = interp.store.arr_len_at(id);
            for i in 0..cnt {
                list.push(interp.store.arr_at_id(id, i));
            }
        } else {
            list.push(ent.data);
        }
        ent.list = list;
        ent.has_list = true;
    }
    if let Val::Arr(id) = item {
        let cnt = interp.store.arr_len_at(id);
        for i in 0..cnt {
            ent.list.push(interp.store.arr_at_id(id, i));
        }
    } else {
        ent.list.push(item);
    }
    Ok(())
}

pub(crate) fn group_data(interp: &mut Interp<'_>, ent: &GroupEntry) -> Result<Val, Fault> {
    if !ent.has_list {
        return Ok(ent.data);
    }
    interp.put_arr(&ent.list, ArrFlags::EMPTY)
}

impl Interp<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn eval_group(
        &mut self,
        prog: &crate::compile::Compiled,
        node_id: NodeId,
        pairs_list: List,
        pos: Option<u32>,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let _ = node_id;
        let pairs = prog.program.pair_list(pairs_list);
        let reduce = matches!(input, Val::Arr(_)) && self.flag(input, ArrFlags::TUPLE_STREAM);
        let (arr_id, count) = match input {
            Val::Arr(id) => (Some(id), self.store.arr_len_at(id)),
            _ => (None, 1),
        };
        let count = if count == 0 && !reduce { 1 } else { count };
        let mut entries = self.pools.group_entries.take();
        entries.clear();
        let mut map = self.pools.str_maps.take();
        map.clear();
        let use_map = count > 1 || pairs.len() > 16;
        let has_pos = pos.is_some();
        let result = (|| -> Result<Val, Fault> {
            for item_index in 0..count {
                self.tick()?;
                let item = match arr_id {
                    Some(id) if item_index < self.store.arr_len_at(id) => {
                        self.store.arr_at_id(id, item_index)
                    }
                    Some(_) => Val::Undef,
                    None => input,
                };
                let mut item_env = env;
                let mut item_ctx = item;
                if reduce {
                    item_ctx = self.store.obj_get(item, b"@").unwrap_or(Val::Undef);
                    item_env = self.frame_from_tuple(env, item);
                }
                for (pair_index, pair) in pairs.iter().enumerate() {
                    let kv = self.evaluate(prog, pair.key, item_ctx, item_env)?;
                    if kv == Val::Undef {
                        continue;
                    }
                    let Val::Str(key_str) = kv else {
                        let mut e = Fault::new(ErrorCode::T1003);
                        if has_pos {
                            e.position = pos;
                        }
                        e.value = self.to_error_value(kv);
                        return Err(e);
                    };
                    let key_bytes = self.store.bytes(key_str);
                    if key_bytes == b"_jsonata_lambda" || key_bytes == b"_jsonata_function" {
                        let mut e = Fault::new(ErrorCode::D1013);
                        if has_pos {
                            e.position = pos;
                        }
                        e.value = self.to_error_value(kv);
                        return Err(e);
                    }
                    let existing = if use_map {
                        let hash = crate::util::hash_bytes(key_bytes);
                        map.get(self.store, key_str, hash).map(|idx| idx as usize)
                    } else {
                        entries
                            .iter()
                            .position(|e| self.store.bytes(e.key) == key_bytes)
                    };
                    if let Some(idx) = existing {
                        let ent = match entries.get_mut(idx) {
                            Some(e) => e,
                            None => continue,
                        };
                        if ent.expr_index != pair_index {
                            let mut e = Fault::new(ErrorCode::D1009);
                            if has_pos {
                                e.position = pos;
                            }
                            e.value = self.to_error_value(kv);
                            return Err(e);
                        }
                        group_append(self, ent, item)?;
                    } else {
                        let idx = entries.len() as u32;
                        let mut ent = GroupEntry::new(item, pair_index);
                        ent.key = key_str;
                        entries.push(ent);
                        if use_map {
                            let hash = crate::util::hash_bytes(key_bytes);
                            map.insert_new(self.store, key_str, hash, idx);
                        }
                    }
                }
            }
            let mut result = self.take_builder();
            for oi in 0..entries.len() {
                self.tick()?;
                let Some(ent) = entries.get(oi) else {
                    continue;
                };
                let key = ent.key;
                let pair_index = ent.expr_index;
                let mut ctx = group_data(self, ent)?;
                let mut genv = env;
                if reduce {
                    let (c, e) = self.reduce_tuple_stream(ctx, env)?;
                    ctx = c;
                    genv = e;
                }
                let val = self.evaluate(prog, pairs[pair_index].value, ctx, genv)?;
                if val == Val::Undef {
                    continue;
                }
                result.add_str_unique(self.store, key, val);
            }
            self.store
                .put_obj(&result)
                .map_err(|err| self.wrap_store_error(err))
        })();
        for ent in entries.iter_mut() {
            if ent.has_list {
                let list = std::mem::take(&mut ent.list);
                self.pools.vals.put(list);
            }
        }
        result
    }

    pub(crate) fn eval_object(
        &mut self,
        prog: &crate::compile::Compiled,
        pairs: List,
        pos: Option<u32>,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        self.eval_group(prog, NodeId(u32::MAX), pairs, pos, input, env)
    }

    pub(crate) fn reduce_tuple_stream(&mut self, data: Val, env: u32) -> Result<(Val, u32), Fault> {
        let mut entries = self.pools.group_entries.take();
        entries.clear();
        let mut map = self.pools.str_maps.take();
        map.clear();
        let result = (|| -> Result<(Val, u32), Fault> {
            let add = |this: &mut Self,
                       key: Str,
                       val: Val,
                       entries: &mut Vec<GroupEntry>,
                       map: &mut crate::map::StrMap|
             -> Result<(), Fault> {
                if val == Val::Undef {
                    return Ok(());
                }
                let hash = crate::util::hash_bytes(this.store.bytes(key));
                if let Some(idx) = map.get(this.store, key, hash) {
                    if let Some(ent) = entries.get_mut(idx as usize) {
                        group_append(this, ent, val)?;
                    }
                    return Ok(());
                }
                let idx = entries.len() as u32;
                let mut ent = GroupEntry::new(val, 0);
                ent.key = key;
                entries.push(ent);
                map.insert_new(this.store, key, hash, idx);
                Ok(())
            };
            match data {
                Val::Arr(id) => {
                    let cnt = self.store.arr_len_at(id);
                    for i in 0..cnt {
                        let tup = self.store.arr_at_id(id, i);
                        if let Val::Obj(oid) = tup {
                            let nc = self.store.obj_len_at(oid);
                            for k in 0..nc {
                                let Some(e) = self.store.obj_entry(tup, k).copied() else {
                                    continue;
                                };
                                add(self, e.key, e.val, &mut entries, &mut map)?;
                            }
                        }
                    }
                }
                Val::Obj(id) => {
                    let nc = self.store.obj_len_at(id);
                    for k in 0..nc {
                        let Some(e) = self.store.obj_entry(data, k).copied() else {
                            continue;
                        };
                        add(self, e.key, e.val, &mut entries, &mut map)?;
                    }
                }
                _ => {}
            }
            let mut context = Val::Undef;
            let frame = self.new_frame(env);
            let mut key_buf = self.tmp_bytes();
            for i in 0..entries.len() {
                let Some(ent) = entries.get(i) else {
                    continue;
                };
                let key = ent.key;
                let dv = group_data(self, ent)?;
                let is_at = {
                    let kb = self.store.bytes(key);
                    kb == b"@"
                };
                if is_at {
                    context = dv;
                } else {
                    key_buf.clear();
                    key_buf.extend_from_slice(self.store.bytes(key));
                    let sym = self.intern_name(&key_buf);
                    self.bind_sym(frame, sym, dv);
                }
            }
            Ok((context, frame))
        })();
        for ent in entries.iter_mut() {
            if ent.has_list {
                let list = std::mem::take(&mut ent.list);
                self.pools.vals.put(list);
            }
        }
        result
    }
}
