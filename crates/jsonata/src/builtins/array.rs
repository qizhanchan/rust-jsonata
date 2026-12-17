//! Array and object built-ins.

use jsonata_value::{ArrFlags, Val};

use crate::err::Fault;
use crate::interp::Interp;
use crate::map::StrMap;
use crate::util::hash_bytes;

use super::arg_at;

impl Interp<'_> {
    fn collect_keys(
        &mut self,
        v: Val,
        order: &mut Vec<jsonata_value::Str>,
        map: &mut StrMap,
    ) -> Result<(), Fault> {
        self.tick()?;
        match v {
            Val::Obj(id) => {
                let cnt = self.store.obj_len_at(id);
                for i in 0..cnt {
                    let Some(e) = self.store.obj_entry(v, i).copied() else {
                        continue;
                    };
                    let hash = hash_bytes(self.store.bytes(e.key));
                    if map.get(self.store, e.key, hash).is_none() {
                        let idx = order.len() as u32;
                        order.push(e.key);
                        map.insert_new(self.store, e.key, hash, idx);
                    }
                }
            }
            Val::Arr(id) => {
                let cnt = self.store.arr_len_at(id);
                for i in 0..cnt {
                    let item = self.store.arr_at_id(id, i);
                    self.collect_keys(item, order, map)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn fn_keys(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        let mut order = self.tmp_strs();
        order.clear();
        let mut map = self.pools.str_maps.take();
        map.clear();
        self.collect_keys(v, &mut order, &mut map)?;
        let mut out = self.tmp_vals();
        out.clear();
        if matches!(v, Val::Arr(_) | Val::Obj(_)) {
            for &key in order.iter() {
                out.push(Val::Str(key));
            }
        }
        self.put_seq(&out)
    }

    pub(crate) fn fn_lookup(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let input = arg_at(args, 0);
        if input == Val::Undef {
            return Ok(Val::Undef);
        }
        let key_val = arg_at(args, 1);
        let Val::Str(key) = key_val else {
            if matches!(input, Val::Arr(_)) {
                return self.put_seq(&[]);
            }
            return Ok(Val::Undef);
        };
        let mut key_buf = self.tmp_bytes();
        key_buf.clear();
        key_buf.extend_from_slice(self.store.bytes(key));
        Ok(self.lookup_value(input, &key_buf))
    }

    pub(crate) fn fn_append(&mut self, args: &[Val]) -> Result<Val, Fault> {
        self.append_val(arg_at(args, 0), arg_at(args, 1))
    }

    fn spread_into(&mut self, v: Val, out: &mut Vec<Val>) -> Result<(), Fault> {
        self.tick()?;
        match v {
            Val::Arr(id) => {
                let cnt = self.store.arr_len_at(id);
                for i in 0..cnt {
                    let item = self.store.arr_at_id(id, i);
                    self.spread_into(item, out)?;
                }
            }
            Val::Obj(_) => {
                let cnt = self.store.obj_len(v);
                for i in 0..cnt {
                    let Some(e) = self.store.obj_entry(v, i).copied() else {
                        continue;
                    };
                    let mut b = self.take_builder();
                    b.add_str(self.store, e.key, e.val)
                        .map_err(|err| self.wrap_store_error(err))?;
                    let ov = self
                        .store
                        .put_obj(&b)
                        .map_err(|err| self.wrap_store_error(err))?;
                    out.push(ov);
                }
            }
            _ => out.push(v),
        }
        Ok(())
    }

    pub(crate) fn fn_spread(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if let Val::Arr(_) = v {
            let cnt = self.store.arr_len(v);
            let mut out = self.tmp_vals();
            out.clear();
            self.spread_into(v, &mut out)?;
            if out.is_empty() && cnt == 0 {
                return self.put_seq(&out);
            }
            return self.put_arr(&out, ArrFlags::EMPTY);
        }
        if matches!(v, Val::Obj(_)) {
            let mut out = self.tmp_vals();
            out.clear();
            self.spread_into(v, &mut out)?;
            return self.put_seq(&out);
        }
        Ok(v)
    }

    pub(crate) fn fn_merge(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let mut b = self.take_builder();
        let mut last_moment = Val::Undef;
        if let Val::Arr(id) = v {
            let cnt = self.store.arr_len_at(id);
            for i in 0..cnt {
                self.tick()?;
                let ev = self.store.arr_at_id(id, i);
                if self.is_moment(ev) {
                    last_moment = ev;
                    continue;
                }
                if !matches!(ev, Val::Obj(_)) {
                    continue;
                }
                let ocnt = self.store.obj_len(ev);
                for j in 0..ocnt {
                    if j & 0xFFF == 0 {
                        self.tick()?;
                    }
                    let Some(e) = self.store.obj_entry(ev, j).copied() else {
                        continue;
                    };
                    b.add_str(self.store, e.key, e.val)
                        .map_err(|err| self.wrap_store_error(err))?;
                }
            }
        } else if matches!(v, Val::Obj(_)) {
            let ocnt = self.store.obj_len(v);
            for j in 0..ocnt {
                if j & 0xFFF == 0 {
                    self.tick()?;
                }
                let Some(e) = self.store.obj_entry(v, j).copied() else {
                    continue;
                };
                b.add_str(self.store, e.key, e.val)
                    .map_err(|err| self.wrap_store_error(err))?;
            }
        }
        if last_moment != Val::Undef {
            return Ok(last_moment);
        }
        self.store
            .put_obj(&b)
            .map_err(|err| self.wrap_store_error(err))
    }

    pub(crate) fn fn_reverse(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Arr(id) = v else {
            return Ok(v);
        };
        let cnt = self.store.arr_len_at(id);
        if cnt <= 1 {
            return Ok(v);
        }
        let mut out = self.tmp_vals();
        out.clear();
        for i in (0..cnt).rev() {
            if i & 0xFFF == 0 {
                self.tick()?;
            }
            out.push(self.store.arr_at_id(id, i));
        }
        self.put_arr(&out, ArrFlags::EMPTY)
    }

    fn hash_val(&self, v: Val) -> u64 {
        use crate::util::hash_mix;
        match v {
            Val::Undef => 1,
            Val::Null => 2,
            Val::Bool(true) => 4,
            Val::Bool(false) => 3,
            Val::Int(n) => hash_mix(5, n as u64),
            Val::Num(f) => {
                if f.trunc() == f && f.abs() <= 9_007_199_254_740_992.0 {
                    hash_mix(5, f as i64 as u64)
                } else {
                    hash_mix(6, f.to_bits())
                }
            }
            Val::Big(s) => hash_mix(7, hash_bytes(self.store.bytes(s))),
            Val::Str(s) => hash_mix(8, hash_bytes(self.store.bytes(s))),
            Val::Arr(id) => {
                let mut h = 9u64;
                let cnt = self.store.arr_len_at(id);
                for i in 0..cnt {
                    h = hash_mix(h, self.hash_val(self.store.arr_at_id(id, i)));
                }
                h
            }
            Val::Obj(id) => {
                let mut h = 10u64;
                let cnt = self.store.obj_len_at(id);
                for i in 0..cnt {
                    let Some(e) = self.store.obj_entry(v, i).copied() else {
                        continue;
                    };
                    let kh = hash_bytes(self.store.bytes(e.key));
                    let vh = self.hash_val(e.val);
                    h ^= hash_mix(kh, vh);
                }
                h
            }
            Val::Func(_) => {
                if let Some(m) = self.moment_of(v) {
                    if !m.is_valid() {
                        return hash_mix(12, 1);
                    }
                    let h = hash_mix(12, m.value_of() as u64);
                    hash_mix(h, m.utc_offset() as u64)
                } else if let Some(crate::state::FuncValue::MomentMethod { method, .. }) =
                    self.func_rec(v)
                {
                    hash_mix(13, u64::from(*method))
                } else {
                    hash_mix(11, 0)
                }
            }
        }
    }

    pub(crate) fn fn_distinct(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Arr(id) = v else {
            return Ok(v);
        };
        let cnt = self.store.arr_len_at(id);
        if cnt <= 1 {
            return Ok(v);
        }
        let mut heads = self.pools.u64_maps.take();
        let mut nodes = self.pools.distinct_nodes.take();
        nodes.clear();
        let mut out = self.tmp_vals();
        out.clear();
        for i in 0..cnt {
            if i & 0x3FF == 0 {
                self.tick()?;
            }
            let item = self.store.arr_at_id(id, i);
            let h = self.hash_val(item);
            let mut found = false;
            let mut idx = heads.get(h).unwrap_or(-1);
            while idx >= 0 {
                let (nv, next) = nodes[idx as usize];
                if self.val_equal(nv, item) {
                    found = true;
                    break;
                }
                idx = next;
            }
            if found {
                continue;
            }
            let ni = nodes.len() as i64;
            let old_head = heads.get(h).unwrap_or(-1);
            nodes.push((item, old_head));
            heads.insert(h, ni);
            out.push(item);
        }
        let flags = if self.carr(v) {
            ArrFlags::SEQUENCE
        } else {
            ArrFlags::EMPTY
        };
        self.put_arr(&out, flags)
    }

    pub(crate) fn fn_shuffle(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let arr = arg_at(args, 0);
        if arr == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Arr(id) = arr else {
            return Ok(arr);
        };
        let cnt = self.store.arr_len_at(id);
        if cnt <= 1 {
            return Ok(arr);
        }
        let mut result = self.tmp_vals();
        result.clear();
        result.resize(cnt, Val::Undef);
        for i in 0..cnt {
            if i & 0xFFF == 0 {
                self.tick()?;
            }
            let r = self.next_random();
            let mut j = (r * (i as f64 + 1.0)).floor() as isize;
            if j < 0 {
                j = 0;
            }
            if j as usize > i {
                j = i as isize;
            }
            let j = j as usize;
            if i != j {
                result[i] = result[j];
            }
            result[j] = self.store.arr_at_id(id, i);
        }
        self.put_arr(&result, ArrFlags::EMPTY)
    }
}
