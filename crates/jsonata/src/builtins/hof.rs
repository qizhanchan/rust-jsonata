//! Higher-order built-ins and `$sort`.

use jsonata_value::{ArrFlags, Val};

use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;

use super::{arg_at, has_arg};

impl<'a> Interp<'a> {
    fn hof_func_args(&self, func: Val, a1: Val, a2: Val, a3: Val, args: &mut Vec<Val>) {
        args.clear();
        args.push(a1);
        let arity = self.get_arity(func);
        if arity >= 2 {
            args.push(a2);
        }
        if arity >= 3 {
            args.push(a3);
        }
    }

    fn hof_apply(&mut self, func: Val, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let root = self.root;
        self.apply(func, args, input, env, root, None, None)
    }

    pub(crate) fn fn_map(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let arr = arg_at(args, 0);
        if arr == Val::Undef {
            return Ok(Val::Undef);
        }
        let func = arg_at(args, 1);
        let cnt = self.store.arr_len(arr);
        let mut out = self.tmp_vals();
        out.clear();
        let mut fa = self.tmp_vals();
        for i in 0..cnt {
            if i & 0xFFF == 0 {
                self.tick()?;
            }
            let entry = self.store.arr_at(arr, i);
            self.hof_func_args(func, entry, Val::Int(i as i64), arr, &mut fa);
            let res = self.hof_apply(func, &fa, input, env)?;
            if res != Val::Undef {
                out.push(res);
            }
        }
        self.put_seq(&out)
    }

    pub(crate) fn fn_filter(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let arr = arg_at(args, 0);
        if arr == Val::Undef {
            return Ok(Val::Undef);
        }
        let func = arg_at(args, 1);
        let cnt = self.store.arr_len(arr);
        let mut out = self.tmp_vals();
        out.clear();
        let mut fa = self.tmp_vals();
        for i in 0..cnt {
            if i & 0xFFF == 0 {
                self.tick()?;
            }
            let entry = self.store.arr_at(arr, i);
            self.hof_func_args(func, entry, Val::Int(i as i64), arr, &mut fa);
            let rb = self.begin_rollback();
            let res = match self.hof_apply(func, &fa, input, env) {
                Ok(v) => v,
                Err(e) => {
                    self.end_rollback(rb, false);
                    return Err(e);
                }
            };
            let truth = match self.boolean_value(res) {
                Ok(b) => b,
                Err(e) => {
                    self.end_rollback(rb, false);
                    return Err(e);
                }
            };
            self.end_rollback(rb, true);
            if truth {
                out.push(entry);
            }
        }
        self.put_seq(&out)
    }

    pub(crate) fn fn_single(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let arr = arg_at(args, 0);
        if arr == Val::Undef {
            return Ok(Val::Undef);
        }
        let func = arg_at(args, 1);
        let mut found = false;
        let mut result = Val::Undef;
        let cnt = self.store.arr_len(arr);
        let mut fa = self.tmp_vals();
        for i in 0..cnt {
            if i & 0xFFF == 0 {
                self.tick()?;
            }
            let entry = self.store.arr_at(arr, i);
            let mut positive = true;
            if func != Val::Undef {
                self.hof_func_args(func, entry, Val::Int(i as i64), arr, &mut fa);
                let rb = self.begin_rollback();
                let res = match self.hof_apply(func, &fa, input, env) {
                    Ok(v) => v,
                    Err(e) => {
                        self.end_rollback(rb, false);
                        return Err(e);
                    }
                };
                let truth = match self.boolean_value(res) {
                    Ok(b) => b,
                    Err(e) => {
                        self.end_rollback(rb, false);
                        return Err(e);
                    }
                };
                self.end_rollback(rb, true);
                positive = truth;
            }
            if positive {
                if !found {
                    result = entry;
                    found = true;
                } else {
                    let mut e = Fault::new(ErrorCode::D3138);
                    e.index = Some(i as u32);
                    return Err(e);
                }
            }
        }
        if !found {
            return Err(Fault::new(ErrorCode::D3139));
        }
        Ok(result)
    }

    pub(crate) fn fn_reduce(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let seq = arg_at(args, 0);
        if seq == Val::Undef {
            return Ok(Val::Undef);
        }
        let func = arg_at(args, 1);
        let init = arg_at(args, 2);
        let arity = self.get_arity(func);
        if arity < 2 {
            let mut e = Fault::new(ErrorCode::D3050);
            e.index = Some(1);
            return Err(e);
        }
        let cnt = self.store.arr_len(seq);
        let (mut result, mut index) = if init == Val::Undef && cnt > 0 {
            (self.store.arr_at(seq, 0), 1usize)
        } else {
            (init, 0usize)
        };
        while index < cnt {
            self.tick()?;
            let mut fargs = self.tmp_vals();
            fargs.clear();
            fargs.push(result);
            fargs.push(self.store.arr_at(seq, index));
            if arity >= 3 {
                fargs.push(Val::Int(index as i64));
            }
            if arity >= 4 {
                fargs.push(seq);
            }
            result = self.hof_apply(func, &fargs, input, env)?;
            index += 1;
        }
        Ok(result)
    }

    pub(crate) fn fn_each(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let obj = arg_at(args, 0);
        if !matches!(obj, Val::Obj(_)) {
            return self.put_seq(&[]);
        }
        let func = arg_at(args, 1);
        let cnt = self.store.obj_len(obj);
        let mut out = self.tmp_vals();
        out.clear();
        let mut fa = self.tmp_vals();
        for i in 0..cnt {
            if i & 0xFFF == 0 {
                self.tick()?;
            }
            let Some(e) = self.store.obj_entry(obj, i).copied() else {
                continue;
            };
            self.hof_func_args(func, e.val, Val::Str(e.key), obj, &mut fa);
            let res = self.hof_apply(func, &fa, input, env)?;
            if res != Val::Undef {
                out.push(res);
            }
        }
        self.put_seq(&out)
    }

    pub(crate) fn fn_sift(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let obj = arg_at(args, 0);
        if !matches!(obj, Val::Obj(_)) {
            return Ok(Val::Undef);
        }
        let func = arg_at(args, 1);
        let cnt = self.store.obj_len(obj);
        let mut b = self.take_builder();
        let mut fa = self.tmp_vals();
        for i in 0..cnt {
            if i & 0xFFF == 0 {
                self.tick()?;
            }
            let Some(e) = self.store.obj_entry(obj, i).copied() else {
                continue;
            };
            if func == Val::Undef {
                continue;
            }
            self.hof_func_args(func, e.val, Val::Str(e.key), obj, &mut fa);
            let rb = self.begin_rollback();
            let res = match self.hof_apply(func, &fa, input, env) {
                Ok(v) => v,
                Err(err) => {
                    self.end_rollback(rb, false);
                    return Err(err);
                }
            };
            let truth = match self.boolean_value(res) {
                Ok(v) => v,
                Err(err) => {
                    self.end_rollback(rb, false);
                    return Err(err);
                }
            };
            self.end_rollback(rb, true);
            if truth {
                b.add_str(self.store, e.key, e.val)
                    .map_err(|err| self.wrap_store_error(err))?;
            }
        }
        if b.is_empty() {
            return Ok(Val::Undef);
        }
        self.store
            .put_obj(&b)
            .map_err(|err| self.wrap_store_error(err))
    }

    pub(crate) fn fn_zip(&mut self, args: &[Val]) -> Result<Val, Fault> {
        if args.is_empty() {
            return Err(Fault::new(ErrorCode::T0410));
        }
        let mut min_len = usize::MAX;
        for &arg in args {
            let l = self.store.arr_len(arg);
            if l < min_len {
                min_len = l;
            }
        }
        if min_len == usize::MAX {
            min_len = 0;
        }
        let mut result = self.tmp_vals();
        result.clear();
        let mut tuple = self.tmp_vals();
        for i in 0..min_len {
            if i & 0xFFF == 0 {
                self.tick()?;
            }
            tuple.clear();
            for &arg in args {
                tuple.push(self.store.arr_at(arg, i));
            }
            let tv = self.put_arr(&tuple, ArrFlags::EMPTY)?;
            result.push(tv);
        }
        self.put_arr(&result, ArrFlags::EMPTY)
    }

    fn comparator_result(&mut self, comp: Val, a: Val, b: Val, env: u32) -> Result<bool, Fault> {
        let args = [a, b];
        let rb = self.begin_rollback();
        let res = match self.hof_apply(comp, &args, Val::Undef, env) {
            Ok(v) => v,
            Err(e) => {
                self.end_rollback(rb, false);
                return Err(e);
            }
        };
        let truth = match self.js_truthy(res) {
            Ok(v) => v,
            Err(e) => {
                self.end_rollback(rb, false);
                return Err(e);
            }
        };
        self.end_rollback(rb, true);
        Ok(truth)
    }

    pub(crate) fn fn_sort(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let _ = input;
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
        let comp = arg_at(args, 1);
        let mut items = self.tmp_vals();
        items.clear();
        for i in 0..cnt {
            items.push(self.store.arr_at_id(id, i));
        }
        let sorted = if comp != Val::Undef {
            let items_ref: &[Val] = &items;
            self.merge_sort_with(
                |this, a, b| this.comparator_result(comp, a, b, env),
                items_ref,
            )?
        } else {
            let num_ok = self.is_array_of_numbers(arr)?;
            if !num_ok {
                if !self.is_array_of_strings(arr) {
                    let mut e = Fault::new(ErrorCode::D3070);
                    e.index = Some(1);
                    return Err(e);
                }
                self.merge_sort_default(&items, true)?
            } else {
                self.merge_sort_default(&items, false)?
            }
        };
        let _ = has_arg(args, 1);
        self.put_arr(&sorted, ArrFlags::EMPTY)
    }
}
