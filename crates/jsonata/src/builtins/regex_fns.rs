//! Regular-expression and matcher built-ins, plus JS string conversion.

use jsonata_value::{ArrFlags, Val, append_number, to_f64};

use crate::compile::Compiled;
use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;
use crate::state::FuncValue;
use crate::util::{bytes_index, utf16_len, utf16_units_to_byte};

use super::arg_at;

impl Interp<'_> {
    pub(crate) fn append_js_string_val(
        &mut self,
        v: Val,
        out: &mut Vec<u8>,
        in_array: bool,
    ) -> Result<(), Fault> {
        self.tick()?;
        match v {
            Val::Undef => {
                if !in_array {
                    out.extend_from_slice(b"undefined");
                }
            }
            Val::Null => {
                if !in_array {
                    out.extend_from_slice(b"null");
                }
            }
            Val::Bool(true) => out.extend_from_slice(b"true"),
            Val::Bool(false) => out.extend_from_slice(b"false"),
            Val::Int(_) | Val::Big(_) => append_number(self.store, v, out),
            Val::Num(f) => {
                if f.is_nan() {
                    out.extend_from_slice(b"NaN");
                } else if f.is_infinite() {
                    out.extend_from_slice(if f < 0.0 {
                        b"-Infinity".as_slice()
                    } else {
                        b"Infinity".as_slice()
                    });
                } else {
                    append_number(self.store, v, out);
                }
            }
            Val::Str(s) => out.extend_from_slice(self.store.bytes(s)),
            Val::Arr(id) => {
                let n = self.store.arr_len_at(id);
                for i in 0..n {
                    if i > 0 {
                        out.push(b',');
                    }
                    let item = self.store.arr_at_id(id, i);
                    self.append_js_string_val(item, out, true)?;
                }
            }
            Val::Obj(_) | Val::Func(_) => out.extend_from_slice(b"[object Object]"),
        }
        Ok(())
    }

    fn regex_text(&mut self, v: Val) -> Result<jsonata_value::Str, Fault> {
        if let Val::Str(s) = v {
            return Ok(s);
        }
        let mut out = self.tmp_bytes();
        out.clear();
        self.append_js_string_val(v, &mut out, false)?;
        self.put_bytes(&out)
    }

    pub(crate) fn apply_regex(
        &mut self,
        prog: &Compiled,
        slot: u32,
        pattern: jsonata_value::Str,
        pos: Option<u32>,
        args: &[Val],
    ) -> Result<Val, Fault> {
        let text_val = arg_at(args, 0);
        let text = self.regex_text(text_val)?;
        let mut from_byte = 0usize;
        let mut base_units = 0usize;
        let from_arg = arg_at(args, 1);
        if from_arg != Val::Undef {
            let units = to_f64(self.store, from_arg) as i64;
            let raw = self.store.bytes(text);
            from_byte = if units <= 0 {
                0
            } else {
                utf16_units_to_byte(raw, units as usize)
            };
            base_units = units.max(0) as usize;
        }
        self.regex_match_from(prog, slot, pattern, pos, text, from_byte, base_units)
    }

    #[allow(clippy::too_many_arguments)]
    fn regex_match_from(
        &mut self,
        prog: &Compiled,
        slot: u32,
        pattern: jsonata_value::Str,
        pos: Option<u32>,
        text: jsonata_value::Str,
        from_byte: usize,
        base_units: usize,
    ) -> Result<Val, Fault> {
        let Some(regex) = prog.regexes.get(slot as usize) else {
            return Err(Fault::new(ErrorCode::S0300));
        };
        self.check_time()?;
        let state = &mut *self.state;
        let raw = self.store.bytes(text);
        let found = regex
            .find_at(raw, from_byte, &mut state.regex_scratch, &mut state.budget)
            .map_err(|err| {
                let code = ErrorCode::parse(err.code()).unwrap_or(ErrorCode::S0300);
                let mut e = Fault::new(code);
                e = e.with_raw_message(err.message().as_bytes().to_vec());
                e
            })?;
        self.check_time()?;
        if !found {
            return Ok(Val::Undef);
        }
        let (start_b, end_b) = self
            .state
            .regex_scratch
            .match_span()
            .unwrap_or((from_byte, from_byte));
        let (start_u, end_u) = {
            let raw = self.store.bytes(text);
            let start_u = base_units + utf16_len(raw, from_byte, start_b);
            let end_u = start_u + utf16_len(raw, start_b, end_b);
            (start_u, end_u)
        };
        let mut slice_buf = self.tmp_bytes();
        slice_buf.clear();
        {
            let raw = self.store.bytes(text);
            slice_buf.extend_from_slice(raw.get(start_b..end_b).unwrap_or(&[]));
        }
        let match_h = self.put_bytes(&slice_buf)?;
        let mut groups = self.tmp_vals();
        groups.clear();
        let ngroups = self.state.regex_scratch.group_count();
        for gi in 1..=ngroups {
            let span = self.state.regex_scratch.group(gi);
            match span {
                Some((s, e)) => {
                    slice_buf.clear();
                    {
                        let raw = self.store.bytes(text);
                        slice_buf.extend_from_slice(raw.get(s..e).unwrap_or(&[]));
                    }
                    let h = self.put_bytes(&slice_buf)?;
                    groups.push(Val::Str(h));
                }
                None => groups.push(Val::Undef),
            }
        }
        let groups_arr = self.put_arr(&groups, ArrFlags::EMPTY)?;
        let next_rec = FuncValue::MatchNext {
            prog_id: prog.id,
            slot,
            pattern,
            text,
            next_from: end_b,
            next_units: end_u,
            pos,
        };
        let next_val = self.new_func(next_rec);
        let mut b = self.take_builder();
        self.tuple_set(&mut b, b"match", Val::Str(match_h))?;
        self.tuple_set(&mut b, b"start", Val::Int(start_u as i64))?;
        self.tuple_set(&mut b, b"end", Val::Int(end_u as i64))?;
        self.tuple_set(&mut b, b"groups", groups_arr)?;
        self.tuple_set(&mut b, b"next", next_val)?;
        self.put_tuple(&b)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_match_next(
        &mut self,
        prog: &Compiled,
        slot: u32,
        pattern: jsonata_value::Str,
        text: jsonata_value::Str,
        next_from: usize,
        next_units: usize,
        pos: Option<u32>,
    ) -> Result<Val, Fault> {
        let raw_len = self.store.bytes(text).len();
        if next_from >= raw_len {
            return Ok(Val::Undef);
        }
        let res = self.regex_match_from(prog, slot, pattern, pos, text, next_from, next_units)?;
        if res != Val::Undef
            && let Some(mv) = self.field_val(res, b"match")
            && let Val::Str(ms) = mv
            && self.store.bytes(ms).is_empty()
        {
            let mut e = Fault::new(ErrorCode::D1004);
            e.position = pos;
            e.value = Some(crate::err::ErrorValue::String(
                self.store.bytes(pattern).to_vec(),
            ));
            return Err(e);
        }
        Ok(res)
    }

    pub(crate) fn evaluate_matcher(
        &mut self,
        matcher: Val,
        str_val: Val,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let args = [str_val];
        let root = self.root;
        let result = self.apply(matcher, &args, input, env, root, None, None)?;
        if result != Val::Undef {
            let mut valid = false;
            if matches!(result, Val::Obj(_)) {
                if let Some(sv) = self.field_val(result, b"start")
                    && matches!(sv, Val::Int(_) | Val::Num(_) | Val::Big(_))
                {
                    valid = true;
                }
                if !valid
                    && let Some(ev) = self.field_val(result, b"end")
                    && matches!(ev, Val::Int(_) | Val::Num(_) | Val::Big(_))
                {
                    valid = true;
                }
                if !valid
                    && let Some(gv) = self.field_val(result, b"groups")
                    && matches!(gv, Val::Arr(_))
                {
                    valid = true;
                }
                if !valid
                    && let Some(nv) = self.field_val(result, b"next")
                    && matches!(nv, Val::Func(_))
                {
                    valid = true;
                }
            }
            if !valid {
                return Err(Fault::new(ErrorCode::T1010));
            }
        }
        Ok(result)
    }

    pub(crate) fn check_output_room(&self, current: usize, extra: usize) -> Result<(), Fault> {
        let used = self.store.used_bytes();
        let limit = self.store.limit();
        if used.saturating_add(current).saturating_add(extra) > limit {
            return Err(self.wrap_store_error(jsonata_value::Error::limit(limit)));
        }
        Ok(())
    }

    pub(crate) fn field_val(&self, obj: Val, key: &[u8]) -> Option<Val> {
        self.store.obj_get(obj, key)
    }

    pub(crate) fn fn_match(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let str_val = arg_at(args, 0);
        if str_val == Val::Undef {
            return Ok(Val::Undef);
        }
        let matcher = arg_at(args, 1);
        let limit_val = arg_at(args, 2);
        let has_limit = limit_val != Val::Undef;
        let limit = if has_limit {
            let l = to_f64(self.store, limit_val);
            if l < 0.0 {
                let mut e = Fault::new(ErrorCode::D3040);
                e.value = self.to_error_value(limit_val);
                e.index = Some(3);
                return Err(e);
            }
            l
        } else {
            f64::INFINITY
        };
        let mut out = self.tmp_vals();
        out.clear();
        if !has_limit || limit > 0.0 {
            let mut count = 0usize;
            let mut matches = self.evaluate_matcher(matcher, str_val, input, env)?;
            while matches != Val::Undef && (!has_limit || (count as f64) < limit) {
                self.tick()?;
                let mut b = self.take_builder();
                let mv = self.field_val(matches, b"match").unwrap_or(Val::Undef);
                self.tuple_set(&mut b, b"match", mv)?;
                let start_v = self.field_val(matches, b"start").unwrap_or(Val::Undef);
                self.tuple_set(&mut b, b"index", start_v)?;
                let gv = self.field_val(matches, b"groups").unwrap_or(Val::Undef);
                self.tuple_set(&mut b, b"groups", gv)?;
                let ov = self.put_tuple(&b)?;
                out.push(ov);
                let next_v = self.field_val(matches, b"next").unwrap_or(Val::Undef);
                if next_v == Val::Undef {
                    break;
                }
                matches = self.evaluate_matcher(next_v, str_val, input, env)?;
                count += 1;
            }
        }
        self.put_seq(&out)
    }

    pub(crate) fn fn_contains(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let str_val = arg_at(args, 0);
        let token = arg_at(args, 1);
        if str_val == Val::Undef || token == Val::Undef {
            return Ok(Val::Undef);
        }
        if let Val::Str(th) = token {
            let hay = match str_val {
                Val::Str(sh) => self.store.bytes(sh),
                _ => &[],
            };
            return Ok(Val::Bool(
                bytes_index(hay, self.store.bytes(th), 0).is_some(),
            ));
        }
        let matches = self.evaluate_matcher(token, str_val, input, env)?;
        Ok(Val::Bool(matches != Val::Undef))
    }
}
