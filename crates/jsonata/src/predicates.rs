//! Predicate filters.

use jsonata_parser::{NodeId, NodeKind};
use jsonata_value::{ArrFlags, Val};

use crate::err::Fault;
use crate::interp::Interp;

impl Interp<'_> {
    pub(crate) fn eval_filter(
        &mut self,
        prog: &crate::compile::Compiled,
        pred_id: NodeId,
        input: Val,
        env: u32,
        chained: bool,
    ) -> Result<Val, Fault> {
        let Some(pred) = prog.program.node(pred_id) else {
            return Ok(input);
        };
        let tuple_in = matches!(input, Val::Arr(_)) && self.flag(input, ArrFlags::TUPLE_STREAM);
        let base_flags = if tuple_in {
            ArrFlags::SEQUENCE | ArrFlags::TUPLE_STREAM
        } else {
            ArrFlags::SEQUENCE
        };
        let numeric_literal = match pred.kind {
            NodeKind::Int(n) => Some(Val::Int(n)),
            NodeKind::Num(f) => Some(Val::Num(f)),
            NodeKind::Big(t) => {
                let bytes = prog.program.text(t).to_vec();
                let s = self.put_bytes(&bytes)?;
                Some(Val::Big(s))
            }
            _ => None,
        };
        if let Some(pred_val) = numeric_literal {
            let in_arr = if matches!(input, Val::Arr(_)) {
                input
            } else {
                let one = [input];
                self.put_arr(&one, ArrFlags::SEQUENCE)?
            };
            let cnt = self.store.arr_len(in_arr) as i64;
            let Some(mut idx) = self.floor_index(pred_val) else {
                return self.put_arr(&[], base_flags);
            };
            if idx < 0 {
                idx += cnt;
            }
            if idx >= 0 && idx < cnt {
                let item = self.store.arr_at(in_arr, idx as usize);
                if item != Val::Undef {
                    if matches!(item, Val::Arr(_)) {
                        return Ok(item);
                    }
                    let one = [item];
                    return self.put_arr(&one, base_flags);
                }
            }
            return self.put_arr(&[], base_flags);
        }
        let in_arr = if matches!(input, Val::Arr(_)) {
            input
        } else {
            let one = [input];
            self.put_arr(&one, ArrFlags::SEQUENCE)?
        };
        let cnt = self.store.arr_len(in_arr);
        let mut results = self.tmp_vals();
        results.clear();
        let mut nums = self.tmp_vals();
        let mut position: i64 = 0;
        let mut same_position = true;
        for index in 0..cnt {
            self.tick()?;
            let item = self.store.arr_at(in_arr, index);
            let mut context = item;
            let mut pe = env;
            if tuple_in {
                context = self.store.obj_get(item, b"@").unwrap_or(Val::Undef);
                pe = self.frame_from_tuple(env, item);
            }
            let rb = self.begin_rollback();
            let res = match self.evaluate(prog, pred_id, context, pe) {
                Ok(v) => v,
                Err(e) => {
                    self.end_rollback(rb, false);
                    return Err(e);
                }
            };
            let isnum = match self.is_numeric(res) {
                Ok(b) => b,
                Err(e) => {
                    self.end_rollback(rb, false);
                    return Err(e);
                }
            };
            nums.clear();
            let mut numeric_array = false;
            if isnum {
                nums.push(res);
                numeric_array = true;
            } else {
                same_position = false;
                if let Val::Arr(id) = res {
                    let acnt = self.store.arr_len_at(id);
                    let mut all_num = true;
                    for j in 0..acnt {
                        let ev = self.store.arr_at_id(id, j);
                        match self.is_numeric(ev) {
                            Ok(true) => nums.push(ev),
                            Ok(false) => {
                                all_num = false;
                                break;
                            }
                            Err(e) => {
                                self.end_rollback(rb, false);
                                return Err(e);
                            }
                        }
                    }
                    if all_num {
                        numeric_array = true;
                    }
                }
            }
            if numeric_array {
                for j in 0..nums.len() {
                    let nv = nums[j];
                    let Some(mut ii) = self.floor_index(nv) else {
                        continue;
                    };
                    if ii < 0 {
                        ii += cnt as i64;
                    }
                    if index > 0 && ii != position {
                        same_position = false;
                    }
                    position = ii;
                    if ii == index as i64 {
                        results.push(item);
                    }
                }
            } else {
                let truth = match self.boolean_value(res) {
                    Ok(b) => b,
                    Err(e) => {
                        self.end_rollback(rb, false);
                        return Err(e);
                    }
                };
                if truth {
                    results.push(item);
                }
            }
            self.end_rollback(rb, true);
        }
        let out = self.put_arr(&results, base_flags)?;
        if chained && same_position && results.len() == 1 && matches!(results[0], Val::Arr(_)) {
            return Ok(results[0]);
        }
        Ok(out)
    }
}
