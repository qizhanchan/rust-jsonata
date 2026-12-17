//! Exact comparison of decimal numbers and doubles.

use crate::f64dec::{ExactDecimal, exact_decimal_abs, write_i64};
use crate::store::Store;
use crate::value::Val;

/// Canonical view of a decimal number: `(-1)^neg * digits * 10^exp`.
///
/// `first` is the byte index of the first non-zero digit in the original
/// text; `len` is the number of significant digits (leading and trailing
/// zeros removed) starting there. A zero value has `len == 0`.
pub(crate) struct DecView<'a> {
    text: &'a [u8],
    first: usize,
    pub(crate) neg: bool,
    pub(crate) exp: i64,
    pub(crate) len: usize,
}

pub(crate) struct DecDigits<'a> {
    text: &'a [u8],
    pos: usize,
    remaining: usize,
}

impl DecDigits<'_> {
    fn next_digit(&mut self) -> u8 {
        if self.remaining == 0 {
            return b'0';
        }
        while self.text.get(self.pos) == Some(&b'.') {
            self.pos += 1;
        }
        let c = self.text.get(self.pos).copied().unwrap_or(b'0');
        self.pos += 1;
        self.remaining -= 1;
        c
    }
}

impl<'a> DecView<'a> {
    pub(crate) fn parse(text: &'a [u8]) -> Option<Self> {
        let n = text.len();
        if n == 0 {
            return None;
        }
        let mut i = 0usize;
        let neg = match text.first() {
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
        if i >= n {
            return None;
        }
        let mut frac: i64 = 0;
        let mut seen_dot = false;
        let mut any_digit = false;
        let mut digit_idx: i64 = 0;
        let mut first_nz_digit: Option<i64> = None;
        let mut last_nz_digit: i64 = 0;
        let mut first_raw = 0usize;
        let mut exp: i64 = 0;
        while i < n {
            let c = match text.get(i) {
                Some(&c) => c,
                None => break,
            };
            if c == b'.' {
                if seen_dot {
                    return None;
                }
                seen_dot = true;
                i += 1;
                if i >= n || !text.get(i).is_some_and(|&d| d.is_ascii_digit()) {
                    return None;
                }
                continue;
            }
            if c == b'e' || c == b'E' {
                break;
            }
            if !c.is_ascii_digit() {
                return None;
            }
            any_digit = true;
            if seen_dot {
                frac += 1;
            }
            if c != b'0' {
                if first_nz_digit.is_none() {
                    first_nz_digit = Some(digit_idx);
                    first_raw = i;
                }
                last_nz_digit = digit_idx;
            }
            digit_idx += 1;
            i += 1;
        }
        if !any_digit {
            return None;
        }
        if i < n && matches!(text.get(i), Some(b'e' | b'E')) {
            i += 1;
            if i >= n {
                return None;
            }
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
            if i >= n || !text.get(i).is_some_and(|&d| d.is_ascii_digit()) {
                return None;
            }
            const MAX_DEC_EXP: i64 = 4_000_000_000_000_000_000;
            let mut mag: i64 = 0;
            while i < n {
                let Some(&c) = text.get(i) else {
                    break;
                };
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
            if i != n {
                return None;
            }
            exp = if eneg { -mag } else { mag };
        } else if i != n {
            return None;
        }
        let Some(first_d) = first_nz_digit else {
            return Some(DecView {
                text,
                first: 0,
                neg: false,
                exp: 0,
                len: 0,
            });
        };
        let len = usize::try_from(last_nz_digit - first_d + 1).ok()?;
        let trailing = digit_idx - 1 - last_nz_digit;
        let final_exp = exp.checked_sub(frac)?.checked_add(trailing)?;
        Some(DecView {
            text,
            first: first_raw,
            neg,
            exp: final_exp,
            len,
        })
    }

    fn digits(&self) -> DecDigits<'_> {
        DecDigits {
            text: self.text,
            pos: self.first,
            remaining: self.len,
        }
    }
}

fn cmp_mag_views(a: &DecView<'_>, b: &DecView<'_>) -> i32 {
    let oa = (a.len as i64).saturating_add(a.exp);
    let ob = (b.len as i64).saturating_add(b.exp);
    if oa < ob {
        return -1;
    }
    if oa > ob {
        return 1;
    }
    let n = a.len.min(b.len);
    let mut ia = a.digits();
    let mut ib = b.digits();
    for _ in 0..n {
        let da = ia.next_digit();
        let db = ib.next_digit();
        if da < db {
            return -1;
        }
        if da > db {
            return 1;
        }
    }
    if a.len < b.len {
        -1
    } else if a.len > b.len {
        1
    } else {
        0
    }
}

pub(crate) fn cmp_dec(a: &DecView<'_>, b: &DecView<'_>) -> i32 {
    let zero_a = a.len == 0;
    let zero_b = b.len == 0;
    if zero_a && zero_b {
        return 0;
    }
    if zero_a {
        return if b.neg { 1 } else { -1 };
    }
    if zero_b {
        return if a.neg { -1 } else { 1 };
    }
    if a.neg != b.neg {
        return if a.neg { -1 } else { 1 };
    }
    let mag = cmp_mag_views(a, b);
    if a.neg { -mag } else { mag }
}

pub(crate) fn dec_digits_equal(a: &DecView<'_>, b: &DecView<'_>) -> bool {
    if a.len != b.len {
        return false;
    }
    let mut ia = a.digits();
    let mut ib = b.digits();
    for _ in 0..a.len {
        if ia.next_digit() != ib.next_digit() {
            return false;
        }
    }
    true
}

fn cmp_dec_exact_mag(a: &DecView<'_>, ex: &ExactDecimal) -> i32 {
    let oa = (a.len as i64).saturating_add(a.exp);
    let ob = (ex.len as i64).saturating_add(ex.exp);
    if oa < ob {
        return -1;
    }
    if oa > ob {
        return 1;
    }
    let n = a.len.min(ex.len);
    let mut ia = a.digits();
    for i in 0..n {
        let da = ia.next_digit();
        let db = ex.digit(i);
        if da < db {
            return -1;
        }
        if da > db {
            return 1;
        }
    }
    if a.len < ex.len {
        -1
    } else if a.len > ex.len {
        1
    } else {
        0
    }
}

fn cmp_int_i64(a: i64, b: i64) -> i32 {
    if a < b {
        -1
    } else if a > b {
        1
    } else {
        0
    }
}

fn cmp_int_num(n: i64, f: f64) -> i32 {
    if f.is_nan() {
        return -1;
    }
    if f == f64::INFINITY {
        return -1;
    }
    if f == f64::NEG_INFINITY {
        return 1;
    }
    const TWO63: f64 = 9_223_372_036_854_775_808.0;
    if f.trunc() == f {
        if f >= TWO63 {
            return -1;
        }
        if f < -TWO63 {
            return 1;
        }
        return cmp_int_i64(n, f as i64);
    }
    let fl = f.floor();
    let i = fl as i64;
    if n <= i { -1 } else { 1 }
}

fn cmp_num_num(a: f64, b: f64) -> i32 {
    if a.is_nan() && b.is_nan() {
        return 0;
    }
    if a.is_nan() {
        return 1;
    }
    if b.is_nan() {
        return -1;
    }
    if a < b {
        -1
    } else if a > b {
        1
    } else {
        0
    }
}

fn cmp_int_big(store: &Store, n: i64, big: crate::value::Str) -> i32 {
    let mut buf = [0u8; 20];
    let len = write_i64(n, &mut buf);
    let Some(iv) = DecView::parse(&buf[..len]) else {
        return 0;
    };
    let Some(bv) = DecView::parse(store.bytes(big)) else {
        return 0;
    };
    cmp_dec(&iv, &bv)
}

fn cmp_big_big(store: &Store, a: crate::value::Str, b: crate::value::Str) -> i32 {
    let Some(av) = DecView::parse(store.bytes(a)) else {
        return 0;
    };
    let Some(bv) = DecView::parse(store.bytes(b)) else {
        return 0;
    };
    cmp_dec(&av, &bv)
}

fn cmp_big_num(store: &Store, big: crate::value::Str, f: f64) -> i32 {
    if f.is_nan() {
        return -1;
    }
    if f == f64::INFINITY {
        return -1;
    }
    if f == f64::NEG_INFINITY {
        return 1;
    }
    let Some(bv) = DecView::parse(store.bytes(big)) else {
        return 0;
    };
    if bv.len == 0 {
        if f > 0.0 {
            return -1;
        }
        if f < 0.0 {
            return 1;
        }
        return 0;
    }
    if f == 0.0 {
        return if bv.neg { -1 } else { 1 };
    }
    if bv.neg && f > 0.0 {
        return -1;
    }
    if !bv.neg && f < 0.0 {
        return 1;
    }
    let af = if f < 0.0 { -f } else { f };
    let Some(ex) = exact_decimal_abs(af) else {
        return 0;
    };
    let mag = cmp_dec_exact_mag(&bv, &ex);
    if bv.neg { -mag } else { mag }
}

/// Compares two numeric values exactly.
///
/// Returns `-1`, `0` or `1`. NaN sorts after positive infinity and compares
/// equal to itself. Non-numbers compare as equal (callers should check type).
pub fn compare_numbers(store: &Store, a: Val, b: Val) -> i32 {
    match (a, b) {
        (Val::Int(x), Val::Int(y)) => cmp_int_i64(x, y),
        (Val::Int(x), Val::Num(y)) => cmp_int_num(x, y),
        (Val::Int(x), Val::Big(y)) => cmp_int_big(store, x, y),
        (Val::Num(x), Val::Int(y)) => -cmp_int_num(y, x),
        (Val::Num(x), Val::Num(y)) => cmp_num_num(x, y),
        (Val::Num(x), Val::Big(y)) => -cmp_big_num(store, y, x),
        (Val::Big(x), Val::Int(y)) => -cmp_int_big(store, y, x),
        (Val::Big(x), Val::Num(y)) => cmp_big_num(store, x, y),
        (Val::Big(x), Val::Big(y)) => cmp_big_big(store, x, y),
        _ => 0,
    }
}
