//! `$moment` host object and bound methods.

use jsonata_ext::moment::{ArgKind, ArgValue, Moment};
use jsonata_value::{Store, Val, append_number, to_f64};

use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;
use crate::state::FuncValue;

use super::arg_at;

pub(crate) fn method_by_name(key: &[u8]) -> Option<u8> {
    match key {
        b"format" => Some(0),
        b"utc" => Some(1),
        b"utcOffset" => Some(2),
        b"isValid" => Some(3),
        b"local" => Some(4),
        b"clone" => Some(5),
        b"unix" => Some(6),
        b"valueOf" => Some(7),
        b"toISOString" => Some(8),
        _ => None,
    }
}

pub(crate) fn method_arity(id: u8) -> u16 {
    match id {
        0 | 1 => 1,
        2 => 3,
        4 => 1,
        _ => 0,
    }
}

#[derive(Clone, Copy)]
struct ValArg<'a> {
    store: &'a Store,
    val: Val,
}

fn append_js_string(store: &Store, v: Val, out: &mut Vec<u8>, in_array: bool) {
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
        Val::Int(_) | Val::Big(_) => append_number(store, v, out),
        Val::Num(f) => {
            if f.is_nan() {
                out.extend_from_slice(b"NaN");
            } else if f.is_infinite() {
                if f < 0.0 {
                    out.extend_from_slice(b"-Infinity");
                } else {
                    out.extend_from_slice(b"Infinity");
                }
            } else {
                append_number(store, v, out);
            }
        }
        Val::Str(s) => out.extend_from_slice(store.bytes(s)),
        Val::Arr(id) => {
            let n = store.arr_len_at(id);
            for i in 0..n {
                if i > 0 {
                    out.push(b',');
                }
                append_js_string(store, store.arr_at_id(id, i), out, true);
            }
        }
        Val::Obj(_) | Val::Func(_) => out.extend_from_slice(b"[object Object]"),
    }
}

impl<'a> ArgValue<'a> for ValArg<'a> {
    fn kind(self) -> ArgKind {
        match self.val {
            Val::Undef => ArgKind::Undefined,
            Val::Null => ArgKind::Null,
            Val::Bool(_) => ArgKind::Bool,
            Val::Int(_) | Val::Num(_) | Val::Big(_) => ArgKind::Number,
            Val::Str(_) => ArgKind::String,
            Val::Arr(_) => ArgKind::Array,
            Val::Obj(_) => ArgKind::Object,
            Val::Func(_) => ArgKind::Function,
        }
    }

    fn as_bool(self) -> bool {
        matches!(self.val, Val::Bool(true))
    }

    fn as_number(self) -> f64 {
        to_f64(self.store, self.val)
    }

    fn write_js_string(self, out: &mut Vec<u8>) {
        append_js_string(self.store, self.val, out, false);
    }

    fn as_str_bytes(self) -> Option<&'a [u8]> {
        match self.val {
            Val::Str(s) => {
                let store: &'a Store = self.store;
                Some(store.bytes(s))
            }
            _ => None,
        }
    }

    fn array_len(self) -> usize {
        self.store.arr_len(self.val)
    }

    fn array_get(self, index: usize) -> Self {
        ValArg {
            store: self.store,
            val: self.store.arr_at(self.val, index),
        }
    }

    fn object_len(self) -> usize {
        self.store.obj_len(self.val)
    }

    fn object_key(self, index: usize) -> Option<&'a [u8]> {
        let store: &'a Store = self.store;
        let entry = store.obj_entry(self.val, index)?;
        Some(store.bytes(entry.key))
    }

    fn object_val(self, index: usize) -> Self {
        ValArg {
            store: self.store,
            val: self
                .store
                .obj_entry(self.val, index)
                .map_or(Val::Undef, |e| e.val),
        }
    }
}

impl Interp<'_> {
    pub(crate) fn fn_moment(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let input = arg_at(args, 0);
        if let Some(m) = self.moment_of(input) {
            return Ok(self.new_func(FuncValue::Moment { moment: m }));
        }
        let format_val = if args.len() > 1 {
            Some(arg_at(args, 1))
        } else {
            None
        };
        let moment = {
            let store: &Store = &*self.store;
            let arg = ValArg { store, val: input };
            let format = format_val.map(|val| ValArg { store, val });
            Moment::from_arg(arg, format, self.state.now_millis)
        };
        Ok(self.new_func(FuncValue::Moment { moment }))
    }

    fn moment_format_is_default(&self, v: Val) -> bool {
        match v {
            Val::Undef | Val::Null => true,
            Val::Bool(b) => !b,
            Val::Int(n) => n == 0,
            Val::Num(f) => f == 0.0 || f.is_nan(),
            Val::Str(s) => s.is_empty(),
            Val::Big(_) => {
                let f = to_f64(self.store, v);
                f == 0.0 || f.is_nan()
            }
            _ => false,
        }
    }

    fn moment_offset_number(&self, v: Val) -> (f64, bool) {
        match v {
            Val::Undef | Val::Null => (0.0, false),
            Val::Bool(b) => (if b { 1.0 } else { 0.0 }, true),
            Val::Int(n) => (n as f64, true),
            Val::Num(f) => (f, true),
            Val::Big(_) => (to_f64(self.store, v), true),
            Val::Str(_) => (0.0, false),
            Val::Arr(id) => {
                let n = self.store.arr_len_at(id);
                if n == 0 {
                    (0.0, true)
                } else if n == 1 {
                    let item = self.store.arr_at_id(id, 0);
                    self.moment_offset_number(item)
                } else {
                    (f64::NAN, true)
                }
            }
            _ => (f64::NAN, true),
        }
    }

    pub(crate) fn apply_moment_method(
        &mut self,
        m: Moment,
        method: u8,
        args: &[Val],
    ) -> Result<Val, Fault> {
        match method {
            0 => {
                let arg = arg_at(args, 0);
                if !m.is_valid() {
                    let mut out = self.tmp_bytes();
                    out.clear();
                    m.format_default(&mut out);
                    return self.put_bytes(&out).map(Val::Str);
                }
                if self.moment_format_is_default(arg) {
                    let mut out = self.tmp_bytes();
                    out.clear();
                    m.format_default(&mut out);
                    return self.put_bytes(&out).map(Val::Str);
                }
                if let Val::Str(s) = arg {
                    let mut pic = self.tmp_bytes();
                    pic.clear();
                    pic.extend_from_slice(self.store.bytes(s));
                    let mut out = self.tmp_bytes();
                    out.clear();
                    m.format(Some(&pic), &mut out);
                    return self.put_bytes(&out).map(Val::Str);
                }
                let mut e = Fault::new(ErrorCode::T0410);
                e.value = self.to_error_value(arg);
                e.index = Some(1);
                Err(e)
            }
            1 => Ok(self.new_func(FuncValue::Moment { moment: m.utc() })),
            2 => {
                let arg = arg_at(args, 0);
                if args.is_empty() || arg == Val::Undef || arg == Val::Null {
                    if !m.is_valid() {
                        return Ok(Val::Num(f64::NAN));
                    }
                    return Ok(Val::Int(m.utc_offset()));
                }
                let mut keep = false;
                if args.len() > 1 && args[1] != Val::Undef {
                    keep = self.js_truthy(args[1])?;
                }
                if let Val::Str(s) = arg {
                    let mut text = self.tmp_bytes();
                    text.clear();
                    text.extend_from_slice(self.store.bytes(s));
                    return Ok(self.new_func(FuncValue::Moment {
                        moment: m.with_utc_offset_text(&text, keep),
                    }));
                }
                let (num, ok) = self.moment_offset_number(arg);
                if !ok || num.is_nan() {
                    return Ok(self.new_func(FuncValue::Moment {
                        moment: m.with_utc_offset_number(0.0, keep),
                    }));
                }
                if num.is_infinite() || !(-1e11..=1e11).contains(&num) {
                    return Ok(self.new_func(FuncValue::Moment {
                        moment: Moment::invalid(),
                    }));
                }
                Ok(self.new_func(FuncValue::Moment {
                    moment: m.with_utc_offset_number(num, keep),
                }))
            }
            3 => Ok(Val::Bool(m.is_valid())),
            4 => Ok(self.new_func(FuncValue::Moment { moment: m.local() })),
            5 => Ok(self.new_func(FuncValue::Moment { moment: m })),
            6 => {
                if !m.is_valid() {
                    Ok(Val::Num(f64::NAN))
                } else {
                    Ok(Val::Int(m.unix()))
                }
            }
            7 => {
                if !m.is_valid() {
                    Ok(Val::Num(f64::NAN))
                } else {
                    Ok(Val::Int(m.value_of()))
                }
            }
            8 => {
                if !m.is_valid() {
                    return Ok(Val::Null);
                }
                let mut iso = Vec::new();
                if !m.write_iso_string(&mut iso) {
                    return Ok(Val::Null);
                }
                self.put_bytes(&iso).map(Val::Str)
            }
            _ => Err(Fault::new(ErrorCode::T1006)),
        }
    }
}
