//! Exact decimal digit strings used by `$formatNumber`.

use jsonata_value::{Store, Val};

use crate::MAX_FORMAT_CHARS;
use crate::smallbuf::{DecBuf, RuneBuf};

/// Canonical decimal digits: trailing zeros stripped, `digits` is `"0"` for
/// zero. The represented value is `digits * 10^exponent`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Dec {
    pub(crate) digits: DecBuf,
    pub(crate) exponent: i64,
}

/// Result of reading a number as decimal digits.
#[derive(Clone, Debug, Default)]
pub(crate) struct DecVal {
    pub(crate) dec: Dec,
    pub(crate) neg: bool,
    pub(crate) zero: bool,
    pub(crate) nan: bool,
    pub(crate) inf: i8,
    pub(crate) ok: bool,
}

const MAX_EXP: i64 = 4_000_000_000_000_000_000;

/// Parses strict decimal text (`-`, digits, optional `.`, optional `e`).
pub(crate) fn dec_from_ascii(text: &[u8]) -> DecVal {
    let mut out = DecVal::default();
    let n = text.len();
    if n == 0 {
        return out;
    }
    let mut i = 0usize;
    let mut neg = false;
    if let Some(&c) = text.get(i) {
        if c == b'-' {
            neg = true;
            i += 1;
        } else if c == b'+' {
            i += 1;
        }
    }
    let mut digits = DecBuf::new();
    let mut frac: i64 = 0;
    let mut seen_dot = false;
    let mut saw_digit = false;
    while let Some(&c) = text.get(i) {
        if c == b'.' {
            if seen_dot {
                return out;
            }
            seen_dot = true;
            i += 1;
            continue;
        }
        if c == b'e' || c == b'E' {
            break;
        }
        if !c.is_ascii_digit() {
            return out;
        }
        saw_digit = true;
        if seen_dot {
            frac = frac.saturating_add(1);
        }
        if !(c == b'0' && digits.is_empty()) {
            digits.push(c);
        }
        i += 1;
    }
    if !saw_digit {
        return out;
    }
    let mut exp: i64 = 0;
    if matches!(text.get(i), Some(b'e' | b'E')) {
        i += 1;
        if i >= n {
            return out;
        }
        let mut eneg = false;
        match text.get(i) {
            Some(b'+') => i += 1,
            Some(b'-') => {
                eneg = true;
                i += 1;
            }
            _ => {}
        }
        if i >= n {
            return out;
        }
        let mut mag: i64 = 0;
        let mut saw_exp = false;
        while let Some(&c) = text.get(i) {
            if !c.is_ascii_digit() {
                return out;
            }
            saw_exp = true;
            let d = i64::from(c - b'0');
            if mag > (MAX_EXP - d) / 10 {
                mag = MAX_EXP;
            } else {
                mag = mag * 10 + d;
            }
            i += 1;
        }
        if !saw_exp {
            return out;
        }
        exp = if eneg { -mag } else { mag };
    }
    if i != n {
        return out;
    }
    if digits.is_empty() {
        out.dec.digits.push(b'0');
        out.dec.exponent = 0;
        out.zero = true;
        out.neg = false;
        out.ok = true;
        return out;
    }
    let mut trailing: i64 = 0;
    while digits.last() == Some(&b'0') {
        digits.pop();
        trailing += 1;
    }
    if digits.is_empty() {
        out.dec.digits.push(b'0');
        out.dec.exponent = 0;
        out.zero = true;
        out.neg = false;
        out.ok = true;
        return out;
    }
    if exp.abs() > MAX_EXP {
        return out;
    }
    let Some(exponent) = exp.checked_sub(frac).and_then(|v| v.checked_add(trailing)) else {
        return out;
    };
    out.dec.digits = digits;
    out.dec.exponent = exponent;
    out.neg = neg;
    out.ok = true;
    out
}

/// Converts a finite double using its shortest round-trip decimal form, like
/// JavaScript's `Number.prototype.toString`/Go's `FormatFloat`.
pub(crate) fn dec_from_float(f: f64) -> DecVal {
    let mut out = DecVal::default();
    if f.is_nan() {
        out.nan = true;
        out.ok = true;
        return out;
    }
    if f.is_infinite() {
        out.inf = if f > 0.0 { 1 } else { -1 };
        out.neg = f < 0.0;
        out.ok = true;
        return out;
    }
    out.neg = f < 0.0;
    let abs = f.abs();
    if abs == 0.0 {
        out.dec.digits.push(b'0');
        out.zero = true;
        out.ok = true;
        return out;
    }
    let Some((digits, len, sci_exp)) = shortest_digits_abs(abs) else {
        return out;
    };
    if len == 0 {
        return out;
    }
    let Some(exponent) = sci_exp.checked_sub(len as i64 - 1) else {
        return out;
    };
    out.dec.digits = DecBuf::from_slice(digits.get(..len).unwrap_or(&[]));
    out.dec.exponent = exponent;
    out.ok = true;
    out
}

/// Reads any JSONata numeric value as exact decimal digits.
pub(crate) fn dec_from_val(store: &Store, v: Val) -> DecVal {
    let mut out = DecVal::default();
    match v {
        Val::Int(x) => {
            out.neg = x < 0;
            let mut buf = [0u8; 20];
            let mut n = x.unsigned_abs();
            let mut len = 0usize;
            loop {
                buf[len] = b'0' + (n % 10) as u8;
                len += 1;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
            let mut digits = DecBuf::new();
            let mut trailing = 0i64;
            let mut leading = true;
            for i in (0..len).rev() {
                let c = buf[i];
                if leading && c == b'0' && len > 1 {
                    continue;
                }
                leading = false;
                digits.push(c);
            }
            if x == 0 {
                digits.clear();
                digits.push(b'0');
                out.zero = true;
            } else {
                let mut end = digits.len();
                while end > 0 && digits.get(end - 1) == Some(&b'0') {
                    end -= 1;
                    trailing += 1;
                }
                if end == 0 {
                    digits.clear();
                    digits.push(b'0');
                    out.zero = true;
                } else {
                    let shrunk = DecBuf::from_slice(digits.as_slice().get(..end).unwrap_or(&[]));
                    digits = shrunk;
                }
            }
            out.dec.digits = digits;
            out.dec.exponent = trailing;
            out.ok = true;
            out
        }
        Val::Num(x) => dec_from_float(x),
        Val::Big(s) => {
            let text = store.bytes(s);
            let dv = dec_from_ascii(text);
            if !dv.ok {
                return out;
            }
            out.dec = dv.dec;
            out.neg = dv.neg;
            out.zero = dv.zero;
            out.ok = true;
            out
        }
        _ => out,
    }
}

/// Shifts a decimal's exponent by `power`, refusing unreasonable exponents.
pub(crate) fn dec_scale(d: &Dec, power: i64) -> Option<Dec> {
    if power > 0 {
        if d.exponent > 1_000_000_000_000_000_000i64.checked_sub(power)? {
            return None;
        }
    } else if power < 0 && d.exponent < -1_000_000_000_000_000_000i64.checked_sub(power)? {
        return None;
    }
    let exponent = d.exponent.checked_add(power)?;
    Some(Dec {
        digits: d.digits.clone(),
        exponent,
    })
}

/// Rounds decimal digits half-to-even to `dp` fractional places.
///
/// Returns `None` when the expansion would be unreasonably large.
pub(crate) fn round_dec(d: &Dec, dp: i64) -> Option<Dec> {
    if !(0..=2_000_000_000).contains(&dp) {
        return None;
    }
    let drop = (-d.exponent).checked_sub(dp)?;
    if drop <= 0 {
        return Some(d.clone());
    }
    let len_d = d.digits.len() as i64;
    let mut kept = DecBuf::new();
    if drop > len_d {
        kept.push(b'0');
        return Some(Dec {
            digits: kept,
            exponent: -dp,
        });
    }
    let keep_len = (len_d - drop) as usize;
    kept = DecBuf::from_slice(d.digits.as_slice().get(..keep_len)?);
    let dropped = d.digits.as_slice().get(keep_len..)?;
    let last_kept = kept.last().copied().unwrap_or(0);
    let mut round_up = false;
    if let Some(&first) = dropped.first() {
        if first > b'5' {
            round_up = true;
        } else if first == b'5' {
            let rest_non_zero = dropped
                .get(1..)
                .is_some_and(|r| r.iter().any(|&c| c != b'0'));
            let odd = last_kept.is_ascii_digit() && (last_kept - b'0') % 2 == 1;
            if rest_non_zero || odd {
                round_up = true;
            }
        }
    }
    if round_up {
        let mut i = kept.len();
        while i > 0 && kept.get(i - 1) == Some(&b'9') {
            i -= 1;
        }
        if i == 0 {
            let mut nk = DecBuf::new();
            nk.push(b'1');
            for _ in 0..kept.len() {
                nk.push(b'0');
            }
            kept = nk;
        } else if let Some(slot) = kept.get_mut(i - 1) {
            *slot += 1;
            for k in i..kept.len() {
                if let Some(s) = kept.get_mut(k) {
                    *s = b'0';
                }
            }
        }
    }
    let start = kept
        .as_slice()
        .iter()
        .position(|&c| c != b'0')
        .unwrap_or(kept.len());
    if start > 0 {
        kept = DecBuf::from_slice(kept.as_slice().get(start..).unwrap_or(&[]));
    }
    if kept.is_empty() {
        kept.push(b'0');
    }
    Some(Dec {
        digits: kept,
        exponent: -dp,
    })
}

/// Appends the decimal number with exactly `dp` fractional digits as ASCII
/// runes to `out`.
pub(crate) fn dec_to_string(d: &Dec, dp: i64, out: &mut RuneBuf) -> bool {
    if !(0..=2_000_000_000).contains(&dp) {
        return false;
    }
    let digits = d.digits.as_slice();
    let len = digits.len() as i64;
    if len == 0 {
        return false;
    }
    if d.exponent >= 0 {
        if d.exponent > MAX_FORMAT_CHARS as i64 {
            return false;
        }
    } else {
        let Some(neg_exp) = d.exponent.checked_neg() else {
            return false;
        };
        if neg_exp > 16 && neg_exp > MAX_FORMAT_CHARS as i64 + len {
            return false;
        }
    }
    let (clean_int_zero, int_slice, int_trailing_zeros): (bool, &[u8], i64) = if d.exponent >= 0 {
        if digits.first() == Some(&b'0') {
            (true, &[], 0)
        } else {
            (false, digits, d.exponent)
        }
    } else {
        let neg_exp = -d.exponent;
        if neg_exp >= len {
            (true, &[], 0)
        } else {
            let cut = (len - neg_exp) as usize;
            let head = digits.get(..cut).unwrap_or(&[]);
            let start = head.iter().position(|&c| c != b'0').unwrap_or(head.len());
            let clean = head.get(start..).unwrap_or(&[]);
            if clean.is_empty() {
                (true, &[], 0)
            } else {
                (false, clean, 0)
            }
        }
    };
    let clean_int_len = if clean_int_zero {
        1i64
    } else {
        int_slice.len() as i64 + int_trailing_zeros
    };
    let frac_base_len = if d.exponent >= 0 { 0 } else { -d.exponent };
    let frac_out_len = frac_base_len.max(dp);
    if frac_out_len > MAX_FORMAT_CHARS as i64 {
        return false;
    }
    let total = clean_int_len + frac_out_len + i64::from(dp > 0);
    if total > MAX_FORMAT_CHARS as i64 {
        return false;
    }
    if clean_int_zero {
        out.push(u32::from(b'0'));
    } else {
        for &c in int_slice {
            out.push(u32::from(c));
        }
        for _ in 0..int_trailing_zeros {
            out.push(u32::from(b'0'));
        }
    }
    if dp > 0 {
        out.push(u32::from(b'.'));
    }
    if frac_out_len > 0 {
        if d.exponent >= 0 {
            for _ in 0..frac_out_len {
                out.push(u32::from(b'0'));
            }
        } else {
            let neg_exp = -d.exponent;
            if neg_exp >= len {
                for _ in 0..(neg_exp - len) {
                    out.push(u32::from(b'0'));
                }
                for &c in digits {
                    out.push(u32::from(c));
                }
            } else {
                let cut = (len - neg_exp) as usize;
                for &c in digits.get(cut..).unwrap_or(&[]) {
                    out.push(u32::from(c));
                }
            }
            for _ in neg_exp..frac_out_len {
                out.push(u32::from(b'0'));
            }
        }
    }
    true
}

struct StackText<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> std::fmt::Write for StackText<N> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let end = self.len.checked_add(s.len()).ok_or(std::fmt::Error)?;
        if end > N {
            return Err(std::fmt::Error);
        }
        self.buf[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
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

/// Reports whether `f_abs` is exactly the midpoint between two adjacent
/// shortest-form decimals whose upper digit sequence is `digits` at `sci_exp`.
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

/// Shortest round-trip decimal digits, breaking exact ties toward an even last
/// digit as ECMAScript and Go do (Rust's formatter rounds up).
fn shortest_digits_abs(f_abs: f64) -> Option<([u8; 32], usize, i64)> {
    use std::fmt::Write as _;
    let mut buf = StackText::<64> {
        buf: [0u8; 64],
        len: 0,
    };
    write!(buf, "{f_abs:e}").ok()?;
    let text = buf.buf.get(..buf.len)?;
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
    let sci_exp = if epos + 1 < text.len() {
        parse_exp_bytes(text.get(epos + 1..).unwrap_or(&[]))
    } else {
        0
    };
    if (digits[k - 1] - b'0') % 2 == 1
        && (k > 1 || digits[0] != b'1')
        && is_decimal_midpoint(f_abs, digits.get(..k)?, sci_exp)
    {
        let mut cand = digits;
        cand[k - 1] -= 1;
        let mut clen = k;
        while clen > 0 && cand[clen - 1] == b'0' {
            clen -= 1;
        }
        if clen > 0 {
            let mut check = StackText::<64> {
                buf: [0u8; 64],
                len: 0,
            };
            let _ = write!(
                check,
                "{}e{}",
                std::str::from_utf8(&cand[..clen]).ok()?,
                sci_exp - (clen as i64 - 1)
            );
            if let Ok(s) = std::str::from_utf8(check.buf.get(..check.len).unwrap_or(&[]))
                && let Ok(g) = s.parse::<f64>()
                && g.to_bits() == f_abs.to_bits()
            {
                digits = cand;
                k = clen;
            }
        }
    }
    Some((digits, k, sci_exp))
}
