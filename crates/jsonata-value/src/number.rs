//! Number parsing, formatting, arithmetic and comparison entry points.

use crate::error::Error;
use crate::f64dec::{StackBuf, format_shortest_exp, round_precision15, write_i64, write_u64};
use crate::number_cmp::{DecView, dec_digits_equal};
use crate::store::Store;
use crate::value::Val;

fn parse_f64_bytes(bytes: &[u8]) -> Option<f64> {
    std::str::from_utf8(bytes).ok()?.parse::<f64>().ok()
}

/// Validates strict JSON number syntax and reports whether it is an integer
/// form (no fraction, no exponent).
fn number_syntax(text: &[u8]) -> Option<bool> {
    let n = text.len();
    if n == 0 {
        return None;
    }
    let mut i = 0usize;
    if text.get(i) == Some(&b'-') {
        i += 1;
        if i >= n {
            return None;
        }
    }
    match text.get(i) {
        Some(&b'0') => i += 1,
        Some(&c) if (b'1'..=b'9').contains(&c) => {
            i += 1;
            while i < n && text.get(i).is_some_and(|&d| d.is_ascii_digit()) {
                i += 1;
            }
        }
        _ => return None,
    }
    let mut has_frac = false;
    let mut has_exp = false;
    if i < n && text.get(i) == Some(&b'.') {
        has_frac = true;
        i += 1;
        if i >= n || !text.get(i).is_some_and(|&d| d.is_ascii_digit()) {
            return None;
        }
        while i < n && text.get(i).is_some_and(|&d| d.is_ascii_digit()) {
            i += 1;
        }
    }
    if i < n && matches!(text.get(i), Some(b'e' | b'E')) {
        has_exp = true;
        i += 1;
        if i < n && matches!(text.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if i >= n || !text.get(i).is_some_and(|&d| d.is_ascii_digit()) {
            return None;
        }
        while i < n && text.get(i).is_some_and(|&d| d.is_ascii_digit()) {
            i += 1;
        }
    }
    if i != n {
        return None;
    }
    Some(!has_frac && !has_exp)
}

fn parse_int64_raw(text: &[u8]) -> Option<i64> {
    let mut i = 0usize;
    let neg = if text.first() == Some(&b'-') {
        i = 1;
        true
    } else {
        false
    };
    let limit: u64 = if neg { 1u64 << 63 } else { i64::MAX as u64 };
    let mut value: u64 = 0;
    while i < text.len() {
        let c = *text.get(i)?;
        if !c.is_ascii_digit() {
            return None;
        }
        let d = u64::from(c - b'0');
        if value > (limit - d) / 10 {
            return None;
        }
        value = value * 10 + d;
        i += 1;
    }
    if neg {
        if value == (1u64 << 63) {
            Some(i64::MIN)
        } else {
            Some(-(value as i64))
        }
    } else {
        Some(value as i64)
    }
}

fn decimal_integer64(text: &[u8]) -> Option<i64> {
    let n = text.len();
    let mut i = 0usize;
    let neg = if text.first() == Some(&b'-') {
        i = 1;
        true
    } else {
        false
    };
    let mut seen_dot = false;
    let mut frac: i64 = 0;
    let mut digit_idx: i64 = 0;
    let mut first_nz: Option<i64> = None;
    let mut last_nz: i64 = 0;
    while i < n {
        let c = *text.get(i)?;
        if c == b'e' || c == b'E' {
            break;
        }
        if c == b'.' {
            seen_dot = true;
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            if c != b'0' {
                if first_nz.is_none() {
                    first_nz = Some(digit_idx);
                }
                last_nz = digit_idx;
            }
            if seen_dot {
                frac += 1;
            }
            digit_idx += 1;
            i += 1;
            continue;
        }
        i += 1;
    }
    let mut exp: i64 = 0;
    if i < n && matches!(text.get(i), Some(b'e' | b'E')) {
        i += 1;
        let eneg = match text.get(i) {
            Some(b'+') => {
                i += 1;
                false
            }
            Some(b'-') => {
                i += 1;
                true
            }
            _ => false,
        };
        const MAX_DEC_EXP: i64 = 4_000_000_000_000_000_000;
        let mut mag: i64 = 0;
        while i < n {
            let c = *text.get(i)?;
            if !c.is_ascii_digit() {
                break;
            }
            let d = i64::from(c - b'0');
            if mag > (MAX_DEC_EXP - d) / 10 {
                mag = MAX_DEC_EXP;
            } else {
                mag = mag * 10 + d;
            }
            i += 1;
        }
        exp = if eneg { -mag } else { mag };
    }
    let Some(first) = first_nz else {
        return Some(0);
    };
    let sig_len = last_nz - first + 1;
    let trailing = digit_idx - 1 - last_nz;
    let power = exp.checked_sub(frac)?.checked_add(trailing)?;
    if power < 0 || sig_len > 19 || power > 18 {
        return None;
    }
    if sig_len + power > 19 {
        return None;
    }
    let mut val: u64 = 0;
    let mut idx: i64 = 0;
    let mut j = if text.first() == Some(&b'-') { 1 } else { 0 };
    while j < n {
        let c = *text.get(j)?;
        if c == b'e' || c == b'E' {
            break;
        }
        if c.is_ascii_digit() {
            if idx >= first && idx <= last_nz {
                val = val.checked_mul(10)?.checked_add(u64::from(c - b'0'))?;
            }
            idx += 1;
        }
        j += 1;
    }
    let limit: u64 = if neg { 1u64 << 63 } else { i64::MAX as u64 };
    let mut p: u64 = 1;
    for _ in 0..power {
        p = p.checked_mul(10)?;
    }
    if p == 0 || val > limit / p {
        return None;
    }
    val = val.checked_mul(p)?;
    if val > limit {
        return None;
    }
    if neg {
        if val == (1u64 << 63) {
            Some(i64::MIN)
        } else {
            Some(-(val as i64))
        }
    } else {
        Some(val as i64)
    }
}

fn is_normal_float(f: f64) -> bool {
    if f == 0.0 || f.is_nan() || f.is_infinite() {
        return false;
    }
    let bits = f.to_bits();
    let exp = (bits >> 52) & 0x7FF;
    exp != 0 && exp != 0x7FF
}

fn decimal_sig_count(text: &[u8]) -> usize {
    let mut first: Option<usize> = None;
    let mut last: usize = 0;
    let mut digit_idx: usize = 0;
    for &c in text {
        if c == b'e' || c == b'E' {
            break;
        }
        if c.is_ascii_digit() {
            if c != b'0' {
                if first.is_none() {
                    first = Some(digit_idx);
                }
                last = digit_idx;
            }
            digit_idx += 1;
        }
    }
    match first {
        Some(first) => last - first + 1,
        None => 0,
    }
}

fn put_big(store: &mut Store, text: &[u8]) -> Result<Val, Error> {
    let s = store.put_bytes(text)?;
    Ok(Val::Big(s))
}

/// Parses a strict JSON-syntax number into `store`.
///
/// Integers within `i64` become `Int`; decimal values that are exactly an
/// `i64` integer become `Int`; values that fit a double without losing their
/// decimal value become `Num`; everything else is stored as `Big` with its
/// original bytes. Invalid syntax returns a JSON error.
pub fn parse_number(store: &mut Store, text: &[u8]) -> Result<Val, Error> {
    let Some(is_int) = number_syntax(text) else {
        return Err(Error::json(0, "invalid number"));
    };
    if is_int {
        if let Some(n) = parse_int64_raw(text) {
            return Ok(Val::Int(n));
        }
        return put_big(store, text);
    }
    parse_number_decimal(store, text)
}

/// Parses a number whose JSON syntax has already been validated.
pub(crate) fn parse_number_valid(store: &mut Store, text: &[u8]) -> Result<Val, Error> {
    let len = text.len();
    let mut i = 0usize;
    let neg = text.first() == Some(&b'-');
    if neg {
        i = 1;
    }
    let limit: u64 = if neg { 1u64 << 63 } else { i64::MAX as u64 };
    let mut value: u64 = 0;
    let mut is_int = true;
    let mut overflow = false;
    while i < len {
        let Some(&c) = text.get(i) else {
            break;
        };
        if c.is_ascii_digit() {
            if !overflow {
                let digit = u64::from(c - b'0');
                match value.checked_mul(10).and_then(|v| v.checked_add(digit)) {
                    Some(v) if v <= limit => value = v,
                    _ => overflow = true,
                }
            }
            i += 1;
            continue;
        }
        if c == b'.' || c == b'e' || c == b'E' {
            is_int = false;
        }
        break;
    }
    if is_int && i == len {
        if overflow {
            return put_big(store, text);
        }
        if neg {
            if value == 1u64 << 63 {
                return Ok(Val::Int(i64::MIN));
            }
            return Ok(Val::Int(-(value as i64)));
        }
        return Ok(Val::Int(value as i64));
    }
    parse_number_decimal(store, text)
}

fn parse_number_decimal(store: &mut Store, text: &[u8]) -> Result<Val, Error> {
    if let Some(n) = decimal_integer64(text) {
        return Ok(Val::Int(n));
    }
    let Some(f) = parse_f64_bytes(text) else {
        return put_big(store, text);
    };
    if !f.is_finite() || f == 0.0 {
        return put_big(store, text);
    }
    if is_normal_float(f) && decimal_sig_count(text) <= 15 {
        return Ok(Val::Num(f));
    }
    let Some(orig) = DecView::parse(text) else {
        return Err(Error::json(0, "invalid number"));
    };
    if let Some(sd) = shortest_digits_abs(f.abs()) {
        let k = sd.len;
        let mut buf = [0u8; 64];
        if k > 0 && k + 24 < buf.len() {
            buf[..k].copy_from_slice(&sd.digits[..k]);
            buf[k] = b'e';
            let q = sd.sci_exp - (k as i64 - 1);
            let elen = write_i64(q, &mut buf[k + 1..]);
            let size = k + 1 + elen;
            if let Some(sv) = DecView::parse(&buf[..size])
                && orig.neg == (f < 0.0)
                && orig.exp == sv.exp
                && dec_digits_equal(&orig, &sv)
            {
                return Ok(Val::Num(f));
            }
        }
    }
    put_big(store, text)
}

fn parse_exp_bytes(bytes: &[u8]) -> i64 {
    let mut i = 0usize;
    let neg = match bytes.first() {
        Some(b'-') => {
            i = 1;
            true
        }
        Some(b'+') => {
            i = 1;
            false
        }
        _ => false,
    };
    let mut value: i64 = 0;
    while let Some(&c) = bytes.get(i) {
        if !c.is_ascii_digit() {
            break;
        }
        value = value.saturating_mul(10).saturating_add(i64::from(c - b'0'));
        i += 1;
    }
    if neg { -value } else { value }
}

fn append_zeros(out: &mut Vec<u8>, count: i64) {
    for _ in 0..count.max(0) {
        out.push(b'0');
    }
}

#[derive(Clone, Copy)]
struct ShortestDigits {
    digits: [u8; 32],
    len: usize,
    sci_exp: i64,
}

/// Formats `f_abs` in shortest round-trip decimal digits, adjusting a tie
/// toward the even last digit as ECMAScript's `Number::toString` does.
fn shortest_digits_abs(f_abs: f64) -> Option<ShortestDigits> {
    let mut buf = StackBuf::<64>::new();
    if !format_shortest_exp(f_abs, &mut buf) {
        return None;
    }
    let text = buf.as_bytes();
    let mut digits = [0u8; 32];
    let mut k = 0usize;
    let mut epos = 0usize;
    while let Some(&c) = text.get(epos) {
        if c == b'e' || c == b'E' {
            break;
        }
        if c != b'.' && k < digits.len() {
            digits[k] = c;
            k += 1;
        }
        epos += 1;
    }
    if k == 0 {
        return None;
    }
    let sci_exp = match text.get(epos.wrapping_add(1)) {
        Some(_) => parse_exp_bytes(text.get(epos + 1..).unwrap_or(&[])),
        None => 0,
    };
    if (digits[k - 1] - b'0') % 2 == 1
        && (k > 1 || digits[0] != b'1')
        && is_decimal_midpoint(f_abs, &digits[..k], sci_exp)
    {
        let mut cand = digits;
        cand[k - 1] -= 1;
        let mut clen = k;
        while clen > 0 && cand[clen - 1] == b'0' {
            clen -= 1;
        }
        if clen > 0 {
            let mut buf = [0u8; 64];
            buf[..clen].copy_from_slice(&cand[..clen]);
            buf[clen] = b'e';
            let q = sci_exp - (clen as i64 - 1);
            let elen = write_i64(q, &mut buf[clen + 1..]);
            let size = clen + 1 + elen;
            if parse_f64_bytes(&buf[..size]).is_some_and(|g| g.to_bits() == f_abs.to_bits()) {
                digits = cand;
                k = clen;
            }
        }
    }
    Some(ShortestDigits {
        digits,
        len: k,
        sci_exp,
    })
}

/// Reports whether `f_abs` is exactly the midpoint between two adjacent
/// shortest-form decimals whose upper digit sequence is `digits` at `sci_exp`.
/// ECMAScript breaks such ties toward the even last digit; Rust's formatter
/// rounds up, so callers decrement an odd last digit when this is true.
fn is_decimal_midpoint(f_abs: f64, digits: &[u8], sci_exp: i64) -> bool {
    if digits.is_empty() {
        return false;
    }
    let mut a: u64 = 0;
    for &d in digits {
        if !d.is_ascii_digit() {
            return false;
        }
        let Some(next) = a
            .checked_mul(10)
            .and_then(|v| v.checked_add(u64::from(d - b'0')))
        else {
            return false;
        };
        a = next;
    }
    if a == 0 {
        return false;
    }
    let Some(two_a) = a.checked_mul(2) else {
        return false;
    };
    let n = two_a - 1;
    let q = sci_exp - (digits.len() as i64 - 1);
    let bits = f_abs.to_bits();
    let exp_field = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (mut mant, e) = if exp_field == 0 {
        (frac, -1074i64)
    } else {
        (frac | (1u64 << 52), i64::from(exp_field - 1023 - 52))
    };
    if mant == 0 {
        return false;
    }
    let tz = mant.trailing_zeros();
    mant >>= tz;
    let f_exp = e + i64::from(tz);
    if q >= 0 {
        let qu = q as u32;
        if qu > 22 {
            return false;
        }
        let mut odd = n;
        for _ in 0..qu {
            let Some(next) = odd.checked_mul(5) else {
                return false;
            };
            odd = next;
            if odd > mant {
                return false;
            }
        }
        odd == mant && f_exp == i64::from(qu) - 1
    } else {
        let p = (-q) as u32;
        if p > 25 {
            return false;
        }
        let mut pow5: u64 = 1;
        for _ in 0..p {
            let Some(next) = pow5.checked_mul(5) else {
                return false;
            };
            pow5 = next;
            if pow5 > n {
                return false;
            }
        }
        if n % pow5 != 0 {
            return false;
        }
        let odd = n / pow5;
        odd == mant && f_exp == -(i64::from(p) + 1)
    }
}

fn append_js_float(out: &mut Vec<u8>, f: f64) {
    if !f.is_finite() {
        out.extend_from_slice(b"null");
        return;
    }
    if f == 0.0 {
        out.push(b'0');
        return;
    }
    if f < 0.0 {
        out.push(b'-');
    }
    let ax = if f < 0.0 { -f } else { f };
    let Some(sd) = shortest_digits_abs(ax) else {
        return;
    };
    let digits = sd.digits;
    let k = sd.len;
    let sci_exp = sd.sci_exp;
    let ki = k as i64;
    let n = sci_exp + 1;
    if ki <= n && n <= 21 {
        out.extend_from_slice(&digits[..k]);
        append_zeros(out, n - ki);
    } else if 0 < n && n <= 21 {
        let split = n as usize;
        if let Some((head, tail)) = digits.get(..split).zip(digits.get(split..k)) {
            out.extend_from_slice(head);
            out.push(b'.');
            out.extend_from_slice(tail);
        }
    } else if -6 < n && n <= 0 {
        out.extend_from_slice(b"0.");
        append_zeros(out, -n);
        out.extend_from_slice(&digits[..k]);
    } else {
        out.push(digits[0]);
        if k > 1 {
            out.push(b'.');
            out.extend_from_slice(&digits[1..k]);
        }
        out.push(b'e');
        if sci_exp >= 0 {
            out.push(b'+');
        } else {
            out.push(b'-');
        }
        let mag = sci_exp.unsigned_abs();
        let mut num = [0u8; 20];
        let len = write_u64(mag, &mut num);
        out.extend_from_slice(&num[..len]);
    }
}

fn append_int(out: &mut Vec<u8>, n: i64) {
    let mut buf = [0u8; 20];
    let len = write_i64(n, &mut buf);
    out.extend_from_slice(&buf[..len]);
}

/// Appends a number's JSON form to `out`.
///
/// `Int` uses decimal, `Num` follows JavaScript `Number.prototype.toString`
/// (NaN and infinities become `null`), and `Big` writes its original text.
pub fn append_number(store: &Store, v: Val, out: &mut Vec<u8>) {
    match v {
        Val::Int(n) => append_int(out, n),
        Val::Num(f) => append_js_float(out, f),
        Val::Big(s) => out.extend_from_slice(store.bytes(s)),
        _ => {}
    }
}

/// Appends the `$string` form of a number: non-integer `Num` values are
/// rounded to 15 significant digits before formatting.
pub fn append_number15(store: &Store, v: Val, out: &mut Vec<u8>) {
    match v {
        Val::Num(f) => {
            let mut g = f;
            if g.is_finite() && g != 0.0 && g.trunc() != g {
                g = round_precision15(g);
            }
            append_js_float(out, g);
        }
        Val::Int(n) => append_int(out, n),
        Val::Big(s) => out.extend_from_slice(store.bytes(s)),
        _ => {}
    }
}

/// Normalises a double: integral values with `|f| <= 2^53` become `Int`,
/// `-0` becomes `Int(0)`, and NaN/infinities stay `Num`.
pub fn from_f64(f: f64) -> Val {
    if f.is_nan() || f.is_infinite() {
        return Val::Num(f);
    }
    if f == 0.0 {
        return Val::Int(0);
    }
    if f.trunc() == f && f.abs() <= 9_007_199_254_740_992.0 {
        return Val::Int(f as i64);
    }
    Val::Num(f)
}

/// Converts a numeric value to `f64` (Big is parsed; non-numbers give NaN).
pub fn to_f64(store: &Store, v: Val) -> f64 {
    match v {
        Val::Int(n) => n as f64,
        Val::Num(f) => f,
        Val::Big(s) => parse_f64_bytes(store.bytes(s)).unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

/// Adds two numbers (Int+Int uses exact int64 arithmetic with float fallback).
pub fn add(store: &Store, a: Val, b: Val) -> Val {
    if let (Val::Int(x), Val::Int(y)) = (a, b) {
        if let Some(z) = x.checked_add(y) {
            return Val::Int(z);
        }
        return from_f64(x as f64 + y as f64);
    }
    if !a.is_number() || !b.is_number() {
        return Val::Undef;
    }
    from_f64(to_f64(store, a) + to_f64(store, b))
}

/// Subtracts `b` from `a`.
pub fn sub(store: &Store, a: Val, b: Val) -> Val {
    if let (Val::Int(x), Val::Int(y)) = (a, b) {
        if let Some(z) = x.checked_sub(y) {
            return Val::Int(z);
        }
        return from_f64(x as f64 - y as f64);
    }
    if !a.is_number() || !b.is_number() {
        return Val::Undef;
    }
    from_f64(to_f64(store, a) - to_f64(store, b))
}

/// Multiplies two numbers.
pub fn mul(store: &Store, a: Val, b: Val) -> Val {
    if let (Val::Int(x), Val::Int(y)) = (a, b) {
        if let Some(z) = x.checked_mul(y) {
            return Val::Int(z);
        }
        return from_f64(x as f64 * y as f64);
    }
    if !a.is_number() || !b.is_number() {
        return Val::Undef;
    }
    from_f64(to_f64(store, a) * to_f64(store, b))
}

/// Divides `a` by `b`; two Ints divide exactly to Int when divisible.
pub fn div(store: &Store, a: Val, b: Val) -> Val {
    if let (Val::Int(x), Val::Int(y)) = (a, b) {
        if y == 0 || (x == i64::MIN && y == -1) {
            return from_f64(x as f64 / y as f64);
        }
        if x % y == 0 {
            return Val::Int(x / y);
        }
        return from_f64(x as f64 / y as f64);
    }
    if !a.is_number() || !b.is_number() {
        return Val::Undef;
    }
    from_f64(to_f64(store, a) / to_f64(store, b))
}

/// Computes the remainder with the dividend's sign, as JavaScript `%`.
pub fn rem(store: &Store, a: Val, b: Val) -> Val {
    if let (Val::Int(x), Val::Int(y)) = (a, b) {
        if y == 0 {
            return Val::Num(f64::NAN);
        }
        if x == i64::MIN && y == -1 {
            return Val::Int(0);
        }
        return Val::Int(x % y);
    }
    if !a.is_number() || !b.is_number() {
        return Val::Undef;
    }
    from_f64(to_f64(store, a) % to_f64(store, b))
}

/// Negates a number.
pub fn neg(store: &Store, a: Val) -> Val {
    match a {
        Val::Int(x) => {
            if x == i64::MIN {
                from_f64(-(x as f64))
            } else {
                Val::Int(-x)
            }
        }
        Val::Num(_) | Val::Big(_) => from_f64(-to_f64(store, a)),
        _ => Val::Undef,
    }
}

pub use crate::number_cmp::compare_numbers;
