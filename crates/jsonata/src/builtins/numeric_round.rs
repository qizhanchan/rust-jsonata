//! Rounding and base formatting built-ins.

use jsonata_value::{Val, append_number, to_f64};

use crate::bignum::BigUint;
use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;

use super::{arg_at, has_arg};

impl Interp<'_> {
    pub(crate) fn fn_round(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let has_prec = has_arg(args, 1);
        let raw_prec = if has_prec {
            to_f64(self.store, arg_at(args, 1))
        } else {
            0.0
        };
        if has_prec && raw_prec.is_finite() && raw_prec.fract() != 0.0 {
            return Ok(Val::Num(f64::NAN));
        }
        let prec_f = if has_prec {
            let mut f = raw_prec;
            if f.is_nan() {
                f = 0.0;
            } else if f < 0.0 {
                f = f.ceil();
            } else {
                f = f.floor();
            }
            f
        } else {
            0.0
        };
        let prec_truthy = has_prec && !prec_f.is_nan() && prec_f != 0.0;
        if !prec_truthy {
            match v {
                Val::Int(_) => return Ok(v),
                Val::Big(s) if crate::value_ops::decimal_text_is_integer(self.store.bytes(s)) => {
                    return Ok(v);
                }
                _ => {}
            }
            let f = to_f64(self.store, v);
            if f.is_nan() || f.is_infinite() {
                return Ok(jsonata_value::from_f64(f));
            }
            let mut r = (f + 0.5).floor();
            let diff = r - f;
            if diff.abs() == 0.5 && (r % 2.0).abs() == 1.0 {
                r -= 1.0;
            }
            if r == 0.0 {
                return Ok(Val::Int(0));
            }
            return Ok(jsonata_value::from_f64(r));
        }
        if !prec_f.is_nan() && !prec_f.is_infinite() {
            let is_int = matches!(v, Val::Int(_))
                || matches!(v, Val::Big(s) if crate::value_ops::decimal_text_is_integer(self.store.bytes(s)));
            if is_int {
                if prec_f > 10000.0 {
                    return Ok(v);
                }
                if prec_f < -10000.0 {
                    return Ok(Val::Int(0));
                }
                return self.exact_round_int(v, prec_f as i64);
            }
        }
        if prec_f.is_infinite() {
            if prec_f > 0.0 {
                let f = to_f64(self.store, v);
                if f == 0.0 {
                    return Ok(Val::Int(0));
                }
                return Ok(v);
            }
            return Ok(Val::Int(0));
        }
        if prec_f > 100000.0 {
            let f = to_f64(self.store, v);
            if f == 0.0 {
                return Ok(Val::Int(0));
            }
            if f.is_nan() || f.is_infinite() {
                return Ok(jsonata_value::from_f64(f));
            }
            // Shifting a non-zero double by a huge positive exponent
            // overflows to Infinity; the reference shifts the string back and
            // produces NaN, which encodes as null.
            return Ok(Val::Num(f64::NAN));
        }
        if prec_f < -100000.0 {
            return Ok(Val::Int(0));
        }
        let arg = to_f64(self.store, v);
        if arg.is_nan() || arg.is_infinite() {
            return Ok(jsonata_value::from_f64(arg));
        }
        let prec_i = prec_f as i64;
        let shifted = self.shift_exponent(jsonata_value::from_f64(arg), prec_i);
        if shifted.is_nan() || shifted.is_infinite() {
            return Ok(Val::Num(f64::NAN));
        }
        let mut r = (shifted + 0.5).floor();
        let diff = r - shifted;
        if diff.abs() == 0.5 && (r % 2.0).abs() == 1.0 {
            r -= 1.0;
        }
        let res = self.shift_exponent(jsonata_value::from_f64(r), -prec_i);
        if res == 0.0 {
            return Ok(Val::Int(0));
        }
        let _ = prec_f;
        Ok(jsonata_value::from_f64(res))
    }

    fn shift_exponent(&mut self, v: Val, delta: i64) -> f64 {
        let mut mant = self.tmp_bytes();
        mant.clear();
        append_number(self.store, v, &mut mant);
        let epos = mant.iter().position(|&c| c == b'e' || c == b'E');
        let (mant_end, exp_val) = match epos {
            Some(pos) => {
                let mut exp_val: i64 = 0;
                let mut neg = false;
                let mut i = pos + 1;
                if let Some(&c) = mant.get(i) {
                    if c == b'-' {
                        neg = true;
                        i += 1;
                    } else if c == b'+' {
                        i += 1;
                    }
                }
                while let Some(&c) = mant.get(i) {
                    if c.is_ascii_digit() {
                        exp_val = exp_val
                            .saturating_mul(10)
                            .saturating_add(i64::from(c - b'0'));
                    }
                    i += 1;
                }
                (pos, if neg { -exp_val } else { exp_val })
            }
            None => (mant.len(), 0),
        };
        let exp = exp_val.saturating_add(delta);
        let mut combined = self.tmp_bytes();
        combined.clear();
        combined.extend_from_slice(mant.get(..mant_end).unwrap_or(&[]));
        combined.push(b'e');
        let mut num = [0u8; 24];
        let mut n = exp.unsigned_abs();
        let mut pos = num.len();
        loop {
            pos -= 1;
            num[pos] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        if exp < 0 {
            pos -= 1;
            num[pos] = b'-';
        } else {
            // Positive exponents are accepted with or without a sign.
        }
        combined.extend_from_slice(&num[pos..]);
        std::str::from_utf8(&combined)
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(f64::NAN)
    }

    fn exact_round_int(&mut self, v: Val, p: i64) -> Result<Val, Fault> {
        if p >= 0 {
            return Ok(v);
        }
        let (neg, digits) = match v {
            Val::Int(n) => {
                if n == 0 {
                    return Ok(Val::Int(0));
                }
                (n < 0, n.unsigned_abs().to_string().into_bytes())
            }
            Val::Big(s) => {
                let text = self.store.bytes(s).to_vec();
                match integer_digits(&text) {
                    Some((neg, digits)) => (neg, digits),
                    None => return Ok(v),
                }
            }
            _ => return Ok(v),
        };
        let div = (-p) as usize;
        if div > digits.len() + 2 || div > 10000 {
            return Ok(Val::Int(0));
        }
        let split = digits.len().saturating_sub(div);
        let mut q: Vec<u8> = digits.get(..split).unwrap_or(&[]).to_vec();
        let mut rem: Vec<u8> = Vec::with_capacity(div);
        if split == 0 {
            rem.extend(std::iter::repeat_n(b'0', div.saturating_sub(digits.len())));
            rem.extend_from_slice(&digits);
        } else {
            rem.extend_from_slice(digits.get(split..).unwrap_or(&[]));
        }
        let mut round_up = false;
        if let Some(&first) = rem.first() {
            if first > b'5' {
                round_up = true;
            } else if first == b'5' {
                let all_zero = rem.iter().skip(1).all(|&c| c == b'0');
                if !all_zero {
                    round_up = true;
                } else {
                    let last = q.last().copied().unwrap_or(b'0');
                    round_up = last.is_ascii_digit() && (last - b'0') % 2 == 1;
                }
            }
        }
        if round_up {
            increment_digits(&mut q);
        }
        if q.is_empty() || q.iter().all(|&c| c == b'0') {
            return Ok(Val::Int(0));
        }
        while q.first() == Some(&b'0') {
            q.remove(0);
        }
        q.extend(std::iter::repeat_n(b'0', div));
        if let Ok(text) = std::str::from_utf8(&q)
            && let Ok(n) = text.parse::<i64>()
        {
            if neg {
                if n == 0 {
                    return Ok(Val::Int(0));
                }
                if n == i64::MIN {
                    return Ok(Val::Big(self.put_bytes(format!("-{n}").as_bytes())?));
                }
                return Ok(Val::Int(-n));
            }
            return Ok(Val::Int(n));
        }
        let mut out = Vec::with_capacity(q.len() + 1);
        if neg {
            out.push(b'-');
        }
        out.extend_from_slice(&q);
        let h = self.put_bytes(&out)?;
        Ok(Val::Big(h))
    }

    pub(crate) fn fn_format_base(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let rounded = self.fn_round(&[v])?;
        let mut radix = Val::Int(10);
        if has_arg(args, 1) {
            radix = self.fn_round(&[arg_at(args, 1)])?;
        }
        let r_f = to_f64(self.store, radix);
        if r_f.is_nan() || !(2.0..=36.0).contains(&r_f) {
            let mut e = Fault::new(ErrorCode::D3100);
            e.value = self.to_error_value(radix);
            return Err(e);
        }
        let base = r_f as u32;
        let (neg, mut big): (bool, BigUint) = match rounded {
            Val::Int(n) => {
                if n < 0 {
                    (
                        true,
                        BigUint::from_decimal(n.unsigned_abs().to_string().as_bytes()),
                    )
                } else {
                    (false, BigUint::from_decimal(n.to_string().as_bytes()))
                }
            }
            Val::Big(s) => {
                let text = self.store.bytes(s).to_vec();
                match integer_digits(&text) {
                    Some((neg, digits)) => (neg, BigUint::from_decimal(&digits)),
                    None => {
                        let mut e = Fault::new(ErrorCode::D3100);
                        e.value = self.to_error_value(radix);
                        return Err(e);
                    }
                }
            }
            Val::Num(f) => {
                if f.is_nan() {
                    return self.put_str("NaN");
                }
                if f.is_infinite() {
                    return self.put_str(if f < 0.0 { "-Infinity" } else { "Infinity" });
                }
                if f == 0.0 {
                    return self.put_str("0");
                }
                let truncated = f.trunc();
                let (neg, b) = f64_to_biguint(truncated);
                (neg, b)
            }
            _ => {
                let mut e = Fault::new(ErrorCode::D3100);
                e.value = self.to_error_value(radix);
                return Err(e);
            }
        };
        let _ = &mut big;
        let mut out = Vec::new();
        let is_num = matches!(rounded, Val::Num(_));
        if is_num && base == 10 {
            append_number(self.store, rounded, &mut out);
        } else {
            let digits = big.to_base_string(base);
            if neg {
                out.push(b'-');
            }
            out.extend_from_slice(&digits);
        }
        let len = out.len();
        let limit = self.store.limit();
        if self.store.used_bytes().saturating_add(len) > limit {
            return Err(Fault::new(ErrorCode::U1002));
        }
        let h = self.put_bytes(&out)?;
        Ok(Val::Str(h))
    }
}

fn integer_digits(text: &[u8]) -> Option<(bool, Vec<u8>)> {
    let mut i = 0usize;
    let mut neg = false;
    if text.first() == Some(&b'-') {
        neg = true;
        i = 1;
    } else if text.first() == Some(&b'+') {
        i = 1;
    }
    let mut digits = Vec::new();
    let mut frac = 0i64;
    let mut dot = false;
    while i < text.len() {
        let c = text[i];
        match c {
            b'.' => {
                if dot {
                    return None;
                }
                dot = true;
                i += 1;
            }
            b'e' | b'E' => break,
            d if d.is_ascii_digit() => {
                digits.push(d);
                if dot {
                    frac += 1;
                }
                i += 1;
            }
            _ => return None,
        }
    }
    let mut exp = 0i64;
    if i < text.len() && matches!(text.get(i), Some(b'e' | b'E')) {
        i += 1;
        let mut eneg = false;
        if text.get(i) == Some(&b'-') {
            eneg = true;
            i += 1;
        } else if text.get(i) == Some(&b'+') {
            i += 1;
        }
        let start = i;
        let mut mag = 0i64;
        while i < text.len() && text[i].is_ascii_digit() {
            mag = mag
                .saturating_mul(10)
                .saturating_add(i64::from(text[i] - b'0'));
            i += 1;
        }
        if i == start {
            return None;
        }
        exp = if eneg { -mag } else { mag };
    }
    if i != text.len() {
        return None;
    }
    let mut first = 0usize;
    while first < digits.len() && digits[first] == b'0' {
        first += 1;
    }
    let mut sig = digits.get(first..)?.to_vec();
    let net = exp - frac;
    if net < 0 {
        let cut = (-net) as usize;
        if cut > sig.len() {
            return Some((false, b"0".to_vec()));
        }
        for &c in sig.get(sig.len() - cut..).unwrap_or(&[]) {
            if c != b'0' {
                return None;
            }
        }
        sig.truncate(sig.len() - cut);
        if sig.is_empty() {
            return Some((false, b"0".to_vec()));
        }
    } else if net > 0 {
        if net > 2_000_000 {
            return None;
        }
        sig.extend(std::iter::repeat_n(b'0', net as usize));
    }
    Some((neg, sig))
}

fn increment_digits(q: &mut Vec<u8>) {
    let mut i = q.len();
    loop {
        if i == 0 {
            q.insert(0, b'1');
            return;
        }
        i -= 1;
        if q[i] < b'9' {
            q[i] += 1;
            return;
        }
        q[i] = b'0';
    }
}

fn f64_to_biguint(f: f64) -> (bool, BigUint) {
    if f == 0.0 {
        return (false, BigUint::from_u64(0));
    }
    let neg = f < 0.0;
    let bits = f.abs().to_bits();
    let exp_field = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (mant, exp) = if exp_field == 0 {
        (frac, -1074i64)
    } else {
        (frac | (1u64 << 52), i64::from(exp_field - 1023 - 52))
    };
    let mut b = BigUint::from_u64(mant);
    if exp >= 0 {
        let mut left = exp;
        while left > 0 {
            let step = left.min(30);
            b.mul_small(1u64 << step);
            left -= step;
        }
    } else {
        let mut right = -exp;
        while right > 0 {
            let step = right.min(30) as u32;
            let div = 1u64 << step;
            // The value is integral; divide out powers of two exactly.
            let rem = b.div_mod_small(div);
            let _ = rem;
            right -= i64::from(step);
        }
    }
    (neg, b)
}
