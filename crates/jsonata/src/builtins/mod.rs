//! Built-in function dispatch and small shared built-ins.

use jsonata_value::{ArrFlags, Val};

use crate::err::{ErrorCode, ErrorValue, Fault};
use crate::interp::Interp;
use crate::tables::BuiltinId;

pub(crate) mod array;
pub(crate) mod decimal_sum;
pub(crate) mod format_fns;
pub(crate) mod hof;
pub(crate) mod moment_builtin;
pub(crate) mod numeric;
pub(crate) mod numeric_round;
pub(crate) mod regex_fns;
pub(crate) mod regex_replace;
pub(crate) mod string;

pub(crate) fn arg_at(args: &[Val], i: usize) -> Val {
    args.get(i).copied().unwrap_or(Val::Undef)
}

pub(crate) fn has_arg(args: &[Val], i: usize) -> bool {
    args.get(i).is_some_and(|v| *v != Val::Undef)
}

impl Interp<'_> {
    pub(crate) fn call_builtin(
        &mut self,
        id: BuiltinId,
        args: &[Val],
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        self.tick()?;
        match id {
            BuiltinId::Sum => {
                if self.state.profile == crate::profile::Profile::Decimal {
                    self.fn_sum_decimal(args)
                } else {
                    self.fn_sum(args)
                }
            }
            BuiltinId::Count => self.fn_count(args),
            BuiltinId::Max => self.fn_max(args),
            BuiltinId::Min => self.fn_min(args),
            BuiltinId::Average => self.fn_average(args),
            BuiltinId::String => self.fn_string(args),
            BuiltinId::Substring => self.fn_substring(args),
            BuiltinId::SubstringBefore => self.fn_substring_before(args),
            BuiltinId::SubstringAfter => self.fn_substring_after(args),
            BuiltinId::Lowercase => self.fn_lowercase(args),
            BuiltinId::Uppercase => self.fn_uppercase(args),
            BuiltinId::Length => self.fn_length(args),
            BuiltinId::Trim => self.fn_trim(args),
            BuiltinId::Pad => self.fn_pad(args),
            BuiltinId::Match => self.fn_match(args, input, env),
            BuiltinId::Contains => self.fn_contains(args, input, env),
            BuiltinId::Replace => self.fn_replace(args, input, env),
            BuiltinId::Split => self.fn_split(args, input, env),
            BuiltinId::Join => self.fn_join(args),
            BuiltinId::FormatNumber => self.fn_format_number(args),
            BuiltinId::FormatBase => self.fn_format_base(args),
            BuiltinId::FormatInteger => self.fn_format_integer(args),
            BuiltinId::ParseInteger => self.fn_parse_integer(args),
            BuiltinId::Number => self.fn_number(args),
            BuiltinId::Floor => self.fn_floor(args),
            BuiltinId::Ceil => self.fn_ceil(args),
            BuiltinId::Round => self.fn_round(args),
            BuiltinId::Abs => self.fn_abs(args),
            BuiltinId::Sqrt => self.fn_sqrt(args),
            BuiltinId::Power => self.fn_power(args),
            BuiltinId::Random => {
                let r = self.next_random();
                Ok(self.make_num(r))
            }
            BuiltinId::Boolean => self.fn_boolean(args),
            BuiltinId::Not => self.fn_not(args),
            BuiltinId::Map => self.fn_map(args, input, env),
            BuiltinId::Zip => self.fn_zip(args),
            BuiltinId::Filter => self.fn_filter(args, input, env),
            BuiltinId::Single => self.fn_single(args, input, env),
            BuiltinId::Reduce => self.fn_reduce(args, input, env),
            BuiltinId::Sift => self.fn_sift(args, input, env),
            BuiltinId::Keys => self.fn_keys(args),
            BuiltinId::Lookup => self.fn_lookup(args),
            BuiltinId::Append => self.fn_append(args),
            BuiltinId::Exists => Ok(Val::Bool(arg_at(args, 0) != Val::Undef)),
            BuiltinId::Spread => self.fn_spread(args),
            BuiltinId::Merge => self.fn_merge(args),
            BuiltinId::Reverse => self.fn_reverse(args),
            BuiltinId::Each => self.fn_each(args, input, env),
            BuiltinId::Error => self.fn_error(args),
            BuiltinId::Assert => self.fn_assert(args),
            BuiltinId::Type => self.fn_type(args),
            BuiltinId::Sort => self.fn_sort(args, input, env),
            BuiltinId::Shuffle => self.fn_shuffle(args),
            BuiltinId::Distinct => self.fn_distinct(args),
            BuiltinId::Base64Encode => self.fn_base64_encode(args),
            BuiltinId::Base64Decode => self.fn_base64_decode(args),
            BuiltinId::EncodeUrlComponent => self.fn_encode_url_component(args),
            BuiltinId::EncodeUrl => self.fn_encode_url(args),
            BuiltinId::DecodeUrlComponent => self.fn_decode_url_component(args),
            BuiltinId::DecodeUrl => self.fn_decode_url(args),
            BuiltinId::Eval => self.fn_eval(args, input, env),
            BuiltinId::ToMillis => self.fn_to_millis(args),
            BuiltinId::FromMillis => self.fn_from_millis(args),
            BuiltinId::Clone => self.fn_clone(args),
            BuiltinId::Now => self.fn_now(args),
            BuiltinId::Millis => Ok(Val::Int(self.state.now_millis)),
            BuiltinId::Moment => self.fn_moment(args),
            BuiltinId::UnescapeHtml => self.fn_unescape_html(args),
        }
    }

    pub(crate) fn fn_type(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let name = match v {
            Val::Null => "null",
            Val::Str(_) => "string",
            Val::Bool(_) => "boolean",
            Val::Arr(_) => "array",
            Val::Func(_) => {
                if self.is_moment(v) {
                    "object"
                } else {
                    "function"
                }
            }
            Val::Obj(_) => "object",
            Val::Int(_) | Val::Num(_) | Val::Big(_) => "number",
            Val::Undef => return Ok(Val::Undef),
        };
        self.put_str(name)
    }

    pub(crate) fn fn_boolean(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let b = self.boolean_value(v)?;
        Ok(Val::Bool(b))
    }

    pub(crate) fn fn_not(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let b = self.boolean_value(v)?;
        Ok(Val::Bool(!b))
    }

    pub(crate) fn fn_error(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let mut msg = b"$error() function evaluated".to_vec();
        if let Val::Str(s) = arg_at(args, 0) {
            let bytes = self.store.bytes(s);
            if !bytes.is_empty() {
                msg = bytes.to_vec();
            }
        }
        let mut e = Fault::new(ErrorCode::D3137);
        e = e.with_raw_message(msg);
        Err(e)
    }

    pub(crate) fn fn_assert(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let cond = matches!(arg_at(args, 0), Val::Bool(true));
        if !cond {
            let mut msg = b"$assert() statement failed".to_vec();
            if let Val::Str(s) = arg_at(args, 1) {
                let bytes = self.store.bytes(s);
                if !bytes.is_empty() {
                    msg = bytes.to_vec();
                }
            }
            let mut e = Fault::new(ErrorCode::D3141);
            e = e.with_raw_message(msg);
            return Err(e);
        }
        Ok(Val::Undef)
    }

    pub(crate) fn fn_clone(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        self.clone_val(v)
    }

    pub(crate) fn clone_val(&mut self, v: Val) -> Result<Val, Fault> {
        stacker::maybe_grow(64 * 1024, 1024 * 1024, || self.clone_val_inner(v))
    }

    fn clone_val_inner(&mut self, v: Val) -> Result<Val, Fault> {
        self.tick()?;
        match v {
            Val::Arr(id) => {
                let n = self.store.arr_len_at(id);
                let mut vals = self.tmp_vals();
                vals.clear();
                for i in 0..n {
                    if i & 0xFFF == 0 {
                        self.tick()?;
                    }
                    let item = self.store.arr_at_id(id, i);
                    let c = self.clone_val(item)?;
                    vals.push(c);
                }
                self.put_arr(&vals, ArrFlags::EMPTY)
            }
            Val::Obj(id) => {
                let n = self.store.obj_len_at(id);
                let mut b = self.take_builder();
                for i in 0..n {
                    if i & 0xFFF == 0 {
                        self.tick()?;
                    }
                    let Some(e) = self.store.obj_entry(v, i).copied() else {
                        continue;
                    };
                    let c = self.clone_val(e.val)?;
                    b.add_str(self.store, e.key, c)
                        .map_err(|err| self.wrap_store_error(err))?;
                }
                self.store
                    .put_obj(&b)
                    .map_err(|err| self.wrap_store_error(err))
            }
            _ => {
                if let Some(m) = self.moment_of(v) {
                    if !m.is_valid() {
                        return Ok(Val::Null);
                    }
                    let mut iso = self.tmp_bytes();
                    iso.clear();
                    if !m.write_iso_string(&mut iso) {
                        return Ok(Val::Null);
                    }
                    let s = self.put_bytes(&iso)?;
                    return Ok(Val::Str(s));
                }
                Ok(v)
            }
        }
    }

    pub(crate) fn fn_eval(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let expr_val = arg_at(args, 0);
        if expr_val == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(es) = expr_val else {
            return Ok(Val::Undef);
        };
        let mut src = Vec::new();
        src.extend_from_slice(self.store.bytes(es));
        let mut input_for = input;
        let focus = arg_at(args, 1);
        if focus != Val::Undef {
            input_for = focus;
            if matches!(input_for, Val::Arr(_)) && !self.carr(input_for) {
                let one = [input_for];
                input_for = self.put_arr(&one, ArrFlags::SEQUENCE | ArrFlags::OUTER_WRAPPER)?;
            }
        }
        let arc = match self.compile_dynamic(&src) {
            Ok(a) => a,
            Err(err) => {
                if matches!(
                    err.code,
                    ErrorCode::D1011 | ErrorCode::D1012 | ErrorCode::U1002 | ErrorCode::U1003
                ) {
                    return Err(err);
                }
                let message = err.finalize().message();
                let msg_str = self.put_bytes(message.as_bytes())?;
                let mut e = Fault::new(ErrorCode::D3120);
                e.value = Some(ErrorValue::String(self.store.bytes(msg_str).to_vec()));
                return Err(e);
            }
        };
        let root_id = arc.program.root();
        let result = self.evaluate(&arc, root_id, input_for, env);
        match result {
            Ok(v) => Ok(v),
            Err(err) => {
                if matches!(
                    err.code,
                    ErrorCode::D1011 | ErrorCode::D1012 | ErrorCode::U1002 | ErrorCode::U1003
                ) {
                    return Err(err);
                }
                let message = err.finalize().message();
                let msg_str = self.put_bytes(message.as_bytes())?;
                let mut e = Fault::new(ErrorCode::D3121);
                e.value = Some(ErrorValue::String(self.store.bytes(msg_str).to_vec()));
                Err(e)
            }
        }
    }

    pub(crate) fn fn_unescape_html(&mut self, args: &[Val]) -> Result<Val, Fault> {
        self.check_time()?;
        let v = arg_at(args, 0);
        let Val::Str(s) = v else {
            let mut e = Fault::new(ErrorCode::T0410);
            e.index = Some(1);
            e.value = self.to_error_value(v);
            return Err(e);
        };
        let mut out = self.tmp_bytes();
        out.clear();
        let raw = self.store.bytes(s);
        jsonata_ext::htmlentity::decode(raw, &mut out);
        self.check_time()?;
        let h = self.put_bytes(&out)?;
        Ok(Val::Str(h))
    }
}
