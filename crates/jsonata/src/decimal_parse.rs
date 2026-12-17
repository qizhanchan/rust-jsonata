//! Parsing of decimal.js-compatible strings for the decimal profile.

use crate::bignum::{BigDec, BigUint, Decimal, parse_small_decimal};

/// Parses decimal.js-compatible numeric strings used by the decimal `$sum`.
pub(crate) fn parse_decimal(raw: &[u8]) -> Option<Decimal> {
    if raw.is_empty() {
        return None;
    }
    let (neg, body) = match raw[0] {
        b'-' => (true, &raw[1..]),
        b'+' => (false, &raw[1..]),
        _ => (false, raw),
    };
    if body.is_empty() {
        return None;
    }
    // Remove underscores that sit between decimal digits, but only allocate
    // when an underscore is actually present (the common case is allocation
    // free).
    let has_underscore = body.contains(&b'_');
    let owned: Vec<u8>;
    let stripped: &[u8] = if has_underscore {
        let mut v = Vec::with_capacity(body.len());
        for (i, &c) in body.iter().enumerate() {
            if c == b'_' {
                let prev_digit = i > 0 && body.get(i - 1).is_some_and(|b| b.is_ascii_digit());
                let next_digit = body.get(i + 1).is_some_and(|b| b.is_ascii_digit());
                if prev_digit && next_digit {
                    continue;
                }
            }
            v.push(c);
        }
        owned = v;
        &owned
    } else {
        body
    };
    let had_underscore = has_underscore;
    if !had_underscore {
        if stripped == b"Infinity" {
            return Some(Decimal::Inf(neg));
        }
        if stripped == b"NaN" {
            return Some(Decimal::NaN);
        }
        let base_prefix = stripped.first() == Some(&b'0')
            && stripped.len() > 1
            && matches!(
                stripped.get(1),
                Some(b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
            );
        if !base_prefix && let Some(d) = parse_small_decimal(neg, stripped) {
            return Some(d);
        }
    }
    if let Some(d) = parse_decimal_body(neg, stripped) {
        return Some(d);
    }
    // Base 0x/0b/0o with optional fraction and p exponent.
    if stripped.len() >= 3 && stripped[0] == b'0' {
        let (base, kbits) = match stripped[1] {
            b'x' | b'X' => (16u32, 4u32),
            b'b' | b'B' => (2u32, 1u32),
            b'o' | b'O' => (8u32, 3u32),
            _ => return None,
        };
        parse_base_decimal(neg, &stripped[2..], base, kbits)
    } else {
        None
    }
}

fn parse_decimal_body(neg: bool, s: &[u8]) -> Option<Decimal> {
    let mut i = 0usize;
    let mut digits = Vec::new();
    let mut frac = 0i64;
    let mut any = false;
    while let Some(&c) = s.get(i) {
        if c.is_ascii_digit() {
            digits.push(c);
            any = true;
            i += 1;
        } else {
            break;
        }
    }
    if s.get(i) == Some(&b'.') {
        i += 1;
        while let Some(&c) = s.get(i) {
            if c.is_ascii_digit() {
                digits.push(c);
                frac += 1;
                any = true;
                i += 1;
            } else {
                break;
            }
        }
    }
    if !any {
        return None;
    }
    let mut exp = 0i64;
    if matches!(s.get(i), Some(b'e' | b'E')) {
        i += 1;
        let mut eneg = false;
        match s.get(i) {
            Some(b'-') => {
                eneg = true;
                i += 1;
            }
            Some(b'+') => i += 1,
            _ => {}
        }
        let start = i;
        let mut mag = 0i64;
        while let Some(&c) = s.get(i) {
            if c.is_ascii_digit() {
                mag = mag.saturating_mul(10).saturating_add(i64::from(c - b'0'));
                i += 1;
            } else {
                break;
            }
        }
        if i == start {
            return None;
        }
        exp = if eneg { -mag } else { mag };
    }
    if i != s.len() {
        return None;
    }
    let e = exp.checked_sub(frac)?;
    Some(BigDec::from_parts(neg, BigUint::from_decimal(&digits), e))
}

fn parse_base_decimal(neg: bool, s: &[u8], base: u32, kbits: u32) -> Option<Decimal> {
    let mut i = 0usize;
    let mut coeff = BigUint::zero();
    let mut frac_digits = 0i64;
    let mut seen_dot = false;
    let mut digit_count = 0usize;
    while let Some(&c) = s.get(i) {
        if c == b'p' || c == b'P' {
            break;
        }
        if c == b'.' {
            if seen_dot {
                return None;
            }
            seen_dot = true;
            i += 1;
            continue;
        }
        let d = match c {
            b'0'..=b'9' => u32::from(c - b'0'),
            b'a'..=b'f' => u32::from(c - b'a') + 10,
            b'A'..=b'F' => u32::from(c - b'A') + 10,
            _ => return None,
        };
        if d >= base {
            return None;
        }
        coeff.mul_small(u64::from(base));
        if d > 0 {
            let add = BigUint::from_u64(u64::from(d));
            coeff = coeff.add(&add);
        }
        digit_count += 1;
        if seen_dot {
            frac_digits += 1;
        }
        i += 1;
    }
    if digit_count == 0 {
        return None;
    }
    let mut p = 0i64;
    if i < s.len() && matches!(s.get(i), Some(b'p' | b'P')) {
        i += 1;
        let mut eneg = false;
        match s.get(i) {
            Some(b'-') => {
                eneg = true;
                i += 1;
            }
            Some(b'+') => i += 1,
            _ => {}
        }
        let start = i;
        let mut mag = 0i64;
        while let Some(&c) = s.get(i) {
            if c.is_ascii_digit() {
                mag = mag.saturating_mul(10).saturating_add(i64::from(c - b'0'));
                i += 1;
            } else {
                return None;
            }
        }
        if i == start {
            return None;
        }
        p = if eneg { -mag } else { mag };
    } else if i != s.len() {
        return None;
    }
    if coeff.is_zero() {
        return Some(Decimal::Zero);
    }
    let exp2 = p.checked_sub(i64::from(kbits) * frac_digits)?;
    let (mut digits, exp10) = if exp2 >= 0 {
        if exp2 > 2_000_000 {
            return None;
        }
        let mut v = coeff;
        for _ in 0..exp2 {
            v.mul_small(2);
        }
        (v, 0i64)
    } else {
        let k = -exp2;
        if k > 2_000_000 {
            return None;
        }
        let mut v = coeff;
        for _ in 0..k {
            v.mul_small(5);
        }
        (v, -k)
    };
    let _ = &mut digits;
    Some(BigDec::from_parts(neg, digits, exp10))
}
