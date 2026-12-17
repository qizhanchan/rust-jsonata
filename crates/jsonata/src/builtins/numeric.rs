//! Numeric built-ins.

use jsonata_value::{Val, add, compare_numbers, div, to_f64};

use crate::bignum::BigUint;
use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;

use super::arg_at;

impl Interp<'_> {
    pub(crate) fn fn_sum(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        if !matches!(v, Val::Arr(_)) {
            let mut e = Fault::new(ErrorCode::T0410);
            e.index = Some(1);
            e.value = self.to_error_value(v);
            return Err(e);
        }
        let mut total = Val::Int(0);
        let cnt = self.store.arr_len(v);
        for i in 0..cnt {
            self.tick()?;
            let item = self.store.arr_at(v, i);
            total = add(self.store, total, item);
        }
        Ok(total)
    }

    pub(crate) fn fn_count(&self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Int(0));
        }
        Ok(Val::Int(self.store.arr_len(v) as i64))
    }

    pub(crate) fn fn_max(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef || self.store.arr_len(v) == 0 {
            return Ok(Val::Undef);
        }
        let cnt = self.store.arr_len(v);
        let mut best = self.store.arr_at(v, 0);
        for i in 1..cnt {
            self.tick()?;
            let item = self.store.arr_at(v, i);
            if self.is_nan(item) || self.is_nan(best) {
                return Ok(Val::Num(f64::NAN));
            }
            if compare_numbers(self.store, item, best) > 0 {
                best = item;
            }
        }
        Ok(best)
    }

    pub(crate) fn fn_min(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef || self.store.arr_len(v) == 0 {
            return Ok(Val::Undef);
        }
        let cnt = self.store.arr_len(v);
        let mut best = self.store.arr_at(v, 0);
        for i in 1..cnt {
            self.tick()?;
            let item = self.store.arr_at(v, i);
            if self.is_nan(item) || self.is_nan(best) {
                return Ok(Val::Num(f64::NAN));
            }
            if compare_numbers(self.store, item, best) < 0 {
                best = item;
            }
        }
        Ok(best)
    }

    pub(crate) fn fn_average(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef || self.store.arr_len(v) == 0 {
            return Ok(Val::Undef);
        }
        let cnt = self.store.arr_len(v);
        let mut total = Val::Int(0);
        for i in 0..cnt {
            self.tick()?;
            let item = self.store.arr_at(v, i);
            total = add(self.store, total, item);
        }
        Ok(div(self.store, total, Val::Int(cnt as i64)))
    }

    fn decimal_number_syntax(bytes: &[u8]) -> bool {
        let n = bytes.len();
        if n == 0 {
            return false;
        }
        let mut i = 0usize;
        if bytes[i] == b'-' {
            i += 1;
            if i >= n {
                return false;
            }
        }
        let mut digits = 0usize;
        while i < n && bytes[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
        if digits == 0 {
            return false;
        }
        if i < n && bytes[i] == b'.' {
            i += 1;
            let mut frac = 0usize;
            while i < n && bytes[i].is_ascii_digit() {
                i += 1;
                frac += 1;
            }
            if frac == 0 {
                return false;
            }
        }
        if i < n && matches!(bytes[i], b'e' | b'E') {
            i += 1;
            if i < n && matches!(bytes[i], b'+' | b'-') {
                i += 1;
            }
            let mut exp = 0usize;
            while i < n && bytes[i].is_ascii_digit() {
                i += 1;
                exp += 1;
            }
            if exp == 0 {
                return false;
            }
        }
        i == n
    }

    fn normalize_decimal_into(input: &[u8], out: &mut Vec<u8>) {
        out.clear();
        let n = input.len();
        let mut i = 0usize;
        if input.first() == Some(&b'-') {
            out.push(b'-');
            i = 1;
        }
        let mut j = i;
        while j < n && input[j] != b'.' && input[j] != b'e' && input[j] != b'E' {
            j += 1;
        }
        let mut k = i;
        while k + 1 < j && input[k] == b'0' {
            k += 1;
        }
        out.extend_from_slice(&input[k..j]);
        out.extend_from_slice(&input[j..]);
    }

    pub(crate) fn fn_number(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let bad = |this: &Self| {
            let mut e = Fault::new(ErrorCode::D3030);
            e.value = this.to_error_value(v);
            e.index = Some(1);
            e
        };
        match v {
            Val::Int(_) | Val::Num(_) | Val::Big(_) => Ok(v),
            Val::Bool(b) => Ok(Val::Int(i64::from(b))),
            Val::Str(s) => {
                let mut raw = self.tmp_bytes();
                raw.clear();
                raw.extend_from_slice(self.store.bytes(s));
                if Self::decimal_number_syntax(&raw) {
                    let mut normalized = self.tmp_bytes();
                    Self::normalize_decimal_into(&raw, &mut normalized);
                    let nv = match jsonata_value::parse_number(self.store, &normalized) {
                        Ok(v) => v,
                        Err(err) => {
                            if err.code == jsonata_value::ErrorCode::Json {
                                return Err(bad(self));
                            }
                            return Err(self.wrap_store_error(err));
                        }
                    };
                    drop(normalized);
                    let f = to_f64(self.store, nv);
                    if f.is_nan() || f.is_infinite() {
                        return Err(bad(self));
                    }
                    return Ok(nv);
                }
                if raw.len() > 2 && raw[0] == b'0' {
                    let (base, _) = match raw[1] {
                        b'x' | b'X' => (16u32, 4),
                        b'o' | b'O' => (8u32, 3),
                        b'b' | b'B' => (2u32, 1),
                        _ => (0, 0),
                    };
                    if base != 0 {
                        let mut valid = true;
                        for &c in raw.get(2..).unwrap_or(&[]) {
                            let ok = match base {
                                16 => c.is_ascii_hexdigit(),
                                8 => (b'0'..=b'7').contains(&c),
                                2 => c == b'0' || c == b'1',
                                _ => false,
                            };
                            if !ok {
                                valid = false;
                                break;
                            }
                        }
                        if valid {
                            let mut acc = BigUint::from_u64(0);
                            for &c in raw.get(2..).unwrap_or(&[]) {
                                let d = match c {
                                    b'0'..=b'9' => u32::from(c - b'0'),
                                    b'a'..=b'f' => u32::from(c - b'a') + 10,
                                    _ => u32::from(c - b'A') + 10,
                                };
                                acc.mul_small(u64::from(base));
                                if d > 0 {
                                    acc = acc.add(&BigUint::from_u64(u64::from(d)));
                                }
                            }
                            if let Some(n) = acc.is_int64() {
                                return Ok(Val::Int(n));
                            }
                            let text = acc.to_decimal();
                            let hs = self.put_bytes(&text)?;
                            return Ok(Val::Big(hs));
                        }
                    }
                }
                Err(bad(self))
            }
            _ => Err(bad(self)),
        }
    }

    pub(crate) fn fn_floor(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        match v {
            Val::Int(_) => Ok(v),
            Val::Big(s) => {
                if crate::value_ops::decimal_text_is_integer(self.store.bytes(s)) {
                    Ok(v)
                } else {
                    let f = to_f64(self.store, v);
                    Ok(jsonata_value::from_f64(f.floor()))
                }
            }
            Val::Num(f) => Ok(jsonata_value::from_f64(f.floor())),
            _ => {
                let f = to_f64(self.store, v);
                Ok(jsonata_value::from_f64(f.floor()))
            }
        }
    }

    pub(crate) fn fn_ceil(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        match v {
            Val::Int(_) => Ok(v),
            Val::Big(s) => {
                if crate::value_ops::decimal_text_is_integer(self.store.bytes(s)) {
                    Ok(v)
                } else {
                    let f = to_f64(self.store, v);
                    Ok(jsonata_value::from_f64(f.ceil()))
                }
            }
            Val::Num(f) => Ok(jsonata_value::from_f64(f.ceil())),
            _ => {
                let f = to_f64(self.store, v);
                Ok(jsonata_value::from_f64(f.ceil()))
            }
        }
    }

    pub(crate) fn fn_abs(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        match v {
            Val::Int(n) => {
                if n == i64::MIN {
                    Ok(jsonata_value::from_f64(-(n as f64)))
                } else if n < 0 {
                    Ok(Val::Int(-n))
                } else {
                    Ok(v)
                }
            }
            Val::Big(s) => {
                let bytes = self.store.bytes(s);
                if bytes.first() == Some(&b'-') {
                    let rest = bytes.get(1..).unwrap_or(&[]).to_vec();
                    let h = self.put_bytes(&rest)?;
                    Ok(Val::Big(h))
                } else {
                    Ok(v)
                }
            }
            Val::Num(f) => {
                if f.is_nan() || f >= 0.0 {
                    Ok(v)
                } else {
                    Ok(jsonata_value::from_f64(-f))
                }
            }
            _ => Ok(v),
        }
    }

    pub(crate) fn fn_sqrt(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        if compare_numbers(self.store, v, Val::Int(0)) < 0 {
            let mut e = Fault::new(ErrorCode::D3060);
            e.value = self.to_error_value(v);
            e.index = Some(1);
            return Err(e);
        }
        let f = to_f64(self.store, v);
        Ok(jsonata_value::from_f64(f.sqrt()))
    }

    pub(crate) fn fn_power(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let a = arg_at(args, 0);
        if a == Val::Undef {
            return Ok(Val::Undef);
        }
        let e = arg_at(args, 1);
        let res = to_f64(self.store, a).powf(to_f64(self.store, e));
        if res.is_nan() || res.is_infinite() {
            let mut err = Fault::new(ErrorCode::D3061);
            err.value = self.to_error_value(a);
            err.index = Some(1);
            return Err(err);
        }
        Ok(jsonata_value::from_f64(res))
    }
}
