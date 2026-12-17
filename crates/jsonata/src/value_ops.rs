//! Value predicates, truthiness, equality and append helpers.

use jsonata_value::{ArrFlags, Val, compare_numbers, equal};

use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;
use crate::state::FuncValue;

impl Interp<'_> {
    pub(crate) fn is_numeric(&self, v: Val) -> Result<bool, Fault> {
        match v {
            Val::Int(_) => Ok(true),
            Val::Num(f) => {
                if f.is_nan() {
                    Ok(false)
                } else if f.is_infinite() {
                    Err(self.err(ErrorCode::D1001)).map_err(|mut e| {
                        e.value = self.to_error_value(v);
                        e
                    })
                } else {
                    Ok(true)
                }
            }
            Val::Big(_) => Ok(true),
            _ => Ok(false),
        }
    }

    pub(crate) fn is_nan(&self, v: Val) -> bool {
        matches!(v, Val::Num(f) if f.is_nan())
    }

    /// Effective boolean value used by `$boolean`, conditions and predicates.
    pub(crate) fn boolean_value(&mut self, v: Val) -> Result<bool, Fault> {
        match v {
            Val::Undef | Val::Null => Ok(false),
            Val::Bool(b) => Ok(b),
            Val::Str(s) => Ok(!s.is_empty()),
            Val::Int(n) => Ok(n != 0),
            Val::Num(f) => {
                if f.is_nan() {
                    Ok(false)
                } else if f.is_infinite() {
                    let mut e = self.err(ErrorCode::D1001);
                    e.value = self.to_error_value(v);
                    Err(e)
                } else {
                    Ok(f != 0.0)
                }
            }
            Val::Big(s) => Ok(!decimal_is_zero(self.store.bytes(s))),
            Val::Arr(id) => {
                let n = self.store.arr_len_at(id);
                if n == 1 {
                    let only = self.store.arr_at_id(id, 0);
                    return self.boolean_value(only);
                }
                for i in 0..n {
                    let item = self.store.arr_at_id(id, i);
                    if self.boolean_value(item)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Val::Obj(id) => Ok(self.store.obj_len_at(id) > 0),
            Val::Func(_) => Ok(self.is_moment(v)),
        }
    }

    /// JavaScript truthiness used by higher-order functions and comparators.
    pub(crate) fn js_truthy(&mut self, v: Val) -> Result<bool, Fault> {
        match v {
            Val::Undef | Val::Null => Ok(false),
            Val::Bool(b) => Ok(b),
            Val::Str(s) => Ok(!s.is_empty()),
            Val::Int(n) => Ok(n != 0),
            Val::Num(f) => Ok(f != 0.0 && !f.is_nan()),
            Val::Big(s) => Ok(!decimal_is_zero(self.store.bytes(s))),
            _ => Ok(true),
        }
    }

    pub(crate) fn strict_equal(&self, a: Val, b: Val) -> bool {
        match (a, b) {
            (Val::Undef, Val::Undef) => true,
            (Val::Null, Val::Null) => true,
            (Val::Bool(x), Val::Bool(y)) => x == y,
            (Val::Str(x), Val::Str(y)) => self.store.str_equal(x, y),
            (Val::Int(_) | Val::Num(_) | Val::Big(_), Val::Int(_) | Val::Num(_) | Val::Big(_)) => {
                if self.is_nan(a) || self.is_nan(b) {
                    false
                } else {
                    compare_numbers(self.store, a, b) == 0
                }
            }
            (Val::Arr(x), Val::Arr(y)) => x == y,
            (Val::Obj(x), Val::Obj(y)) => x == y,
            (Val::Func(x), Val::Func(y)) => {
                if x == y {
                    return true;
                }
                match (
                    self.state.funcs.get(x.get() as usize),
                    self.state.funcs.get(y.get() as usize),
                ) {
                    (
                        Some(FuncValue::MomentMethod { method: ma, .. }),
                        Some(FuncValue::MomentMethod { method: mb, .. }),
                    ) => ma == mb,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    pub(crate) fn val_equal(&self, a: Val, b: Val) -> bool {
        match (a, b) {
            (Val::Arr(x), Val::Arr(y)) => {
                let left = self.store.arr_vals(x);
                let right = self.store.arr_vals(y);
                if left.len() != right.len() {
                    return false;
                }
                left.iter()
                    .zip(right.iter())
                    .all(|(&l, &r)| self.val_equal(l, r))
            }
            (Val::Obj(x), Val::Obj(y)) => {
                let left = self.store.obj_entries_at(x);
                let right = self.store.obj_entries_at(y);
                if left.len() != right.len() {
                    return false;
                }
                for e in left {
                    let Some(other) = self.store.obj_get_str_at(y, e.key) else {
                        return false;
                    };
                    if !self.val_equal(e.val, other) {
                        return false;
                    }
                }
                true
            }
            (Val::Func(_), Val::Func(_)) => {
                if let (Some(am), Some(bm)) = (self.moment_of(a), self.moment_of(b)) {
                    return self.moment_equal(am, bm);
                }
                match (self.func_rec(a), self.func_rec(b)) {
                    (
                        Some(FuncValue::MomentMethod { method: ma, .. }),
                        Some(FuncValue::MomentMethod { method: mb, .. }),
                    ) => ma == mb,
                    _ => equal(self.store, a, b),
                }
            }
            _ => equal(self.store, a, b),
        }
    }

    pub(crate) fn moment_equal(
        &self,
        a: jsonata_ext::moment::Moment,
        b: jsonata_ext::moment::Moment,
    ) -> bool {
        if a.is_valid() != b.is_valid() {
            return false;
        }
        if !a.is_valid() {
            return true;
        }
        if a.value_of() != b.value_of() {
            return false;
        }
        let mut az = Vec::new();
        let mut bz = Vec::new();
        a.format(Some(b"z"), &mut az);
        b.format(Some(b"z"), &mut bz);
        if az != bz {
            return false;
        }
        az.clear();
        bz.clear();
        a.format(Some(b"ZZ"), &mut az);
        b.format(Some(b"ZZ"), &mut bz);
        az == bz
    }

    pub(crate) fn append_val(&mut self, a: Val, b: Val) -> Result<Val, Fault> {
        if a == Val::Undef {
            return Ok(b);
        }
        if b == Val::Undef {
            return Ok(a);
        }
        if matches!(a, Val::Arr(_)) {
            return self
                .store
                .append_arr_val(a, b)
                .map_err(|e| self.wrap_store_error(e));
        }
        let mut list = self.tmp_vals();
        list.push(a);
        if let Val::Arr(id) = b {
            list.extend_from_slice(self.store.arr_vals(id));
        } else {
            list.push(b);
        }
        self.put_arr(&list, ArrFlags::EMPTY)
    }

    pub(crate) fn is_array_of_strings(&self, v: Val) -> bool {
        let Val::Arr(id) = v else {
            return false;
        };
        self.store
            .arr_vals(id)
            .iter()
            .all(|v| matches!(v, Val::Str(_)))
    }

    pub(crate) fn is_array_of_numbers(&self, v: Val) -> Result<bool, Fault> {
        let Val::Arr(id) = v else {
            return Ok(false);
        };
        let n = self.store.arr_len_at(id);
        for i in 0..n {
            let item = self.store.arr_at_id(id, i);
            if !self.is_numeric(item)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

pub(crate) fn decimal_is_zero(bytes: &[u8]) -> bool {
    let mut i = 0usize;
    let mut neg = false;
    if bytes.first() == Some(&b'-') {
        neg = true;
        i = 1;
    }
    let _ = neg;
    let mut all_zero = true;
    let mut exp_neg = false;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'e' || c == b'E' {
            i += 1;
            if bytes.get(i) == Some(&b'-') {
                exp_neg = true;
            }
            break;
        }
        if c.is_ascii_digit() && c != b'0' {
            all_zero = false;
        }
        i += 1;
    }
    let _ = exp_neg;
    all_zero
}

pub(crate) fn decimal_text_is_integer(bytes: &[u8]) -> bool {
    let mut i = 0usize;
    if matches!(bytes.first(), Some(b'-' | b'+')) {
        i = 1;
    }
    let mut digits_after_dot = 0i64;
    let mut exp = 0i64;
    let mut exp_neg = false;
    let mut dot = false;
    let mut frac_nonzero_after = Vec::new();
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            b'.' => dot = true,
            b'e' | b'E' => {
                i += 1;
                if bytes.get(i) == Some(&b'-') {
                    exp_neg = true;
                    i += 1;
                } else if bytes.get(i) == Some(&b'+') {
                    i += 1;
                }
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    exp = exp
                        .saturating_mul(10)
                        .saturating_add(i64::from(bytes[i] - b'0'));
                    i += 1;
                }
                break;
            }
            d if d.is_ascii_digit() => {
                if dot {
                    digits_after_dot += 1;
                    frac_nonzero_after.push(d != b'0');
                }
            }
            _ => return false,
        }
        i += 1;
    }
    let effective = if exp_neg { -exp } else { exp };
    if effective >= digits_after_dot {
        return true;
    }
    for (idx, &nz) in frac_nonzero_after.iter().enumerate() {
        if (idx as i64) + 1 > effective && nz {
            return false;
        }
    }
    true
}
