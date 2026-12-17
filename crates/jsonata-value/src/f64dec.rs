//! Exact decimal expansions of doubles and `toPrecision(15)` emulation.
//!
//! Rust's standard library has no arbitrary-precision integer type, so the
//! few exact comparisons/roundings needed by the number semantics use a small
//! fixed-size decimal conversion of the binary value here.

use std::fmt::{self, Write as _};

/// A fixed-size stack buffer usable with `core::fmt::Write`.
pub(crate) struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    pub(crate) fn new() -> Self {
        StackBuf {
            buf: [0u8; N],
            len: 0,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.len = 0;
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

impl<const N: usize> fmt::Write for StackBuf<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len.checked_add(s.len()).ok_or(fmt::Error)?;
        if end > N {
            return Err(fmt::Error);
        }
        self.buf[self.len..end].copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// Formats an `f64` in shortest round-trip exponential form into `buf`.
pub(crate) fn format_shortest_exp(f: f64, buf: &mut StackBuf<64>) -> bool {
    buf.clear();
    write!(buf, "{f:e}").is_ok()
}

fn parse_f64_bytes(bytes: &[u8]) -> Option<f64> {
    std::str::from_utf8(bytes).ok()?.parse::<f64>().ok()
}

/// Writes the decimal representation of a non-negative `u64` into `buf`.
pub(crate) fn write_u64(mut value: u64, buf: &mut [u8]) -> usize {
    let mut tmp = [0u8; 20];
    let mut n = 0usize;
    loop {
        tmp[n] = b'0' + (value % 10) as u8;
        n += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    for i in 0..n {
        buf[i] = tmp[n - 1 - i];
    }
    n
}

/// Writes the decimal representation of an `i64` into `buf` (at least 20 bytes).
pub(crate) fn write_i64(value: i64, buf: &mut [u8]) -> usize {
    if value < 0 {
        buf[0] = b'-';
        let mag = value.unsigned_abs();
        1 + write_u64(mag, &mut buf[1..])
    } else {
        write_u64(value as u64, buf)
    }
}

#[derive(Clone, Copy)]
struct Big {
    words: [u64; 48],
    len: usize,
}

impl Big {
    fn from_u64(value: u64) -> Self {
        let mut words = [0u64; 48];
        words[0] = value;
        Big {
            words,
            len: if value == 0 { 0 } else { 1 },
        }
    }

    fn mul_small(&mut self, m: u64) {
        let mut carry: u128 = 0;
        for i in 0..self.len {
            let word = self.words[i];
            let prod = u128::from(word) * u128::from(m) + carry;
            self.words[i] = prod as u64;
            carry = prod >> 64;
        }
        if carry != 0 && self.len < self.words.len() {
            self.words[self.len] = carry as u64;
            self.len += 1;
        }
    }

    fn shl_bits(&mut self, bits: u32) {
        if self.len == 0 || bits == 0 {
            return;
        }
        let word_shift = (bits / 64) as usize;
        let bit_shift = bits % 64;
        let mut temp = [0u64; 48];
        for i in 0..self.len {
            let value = self.words[i];
            let dest = i + word_shift;
            if dest < temp.len() {
                temp[dest] |= value << bit_shift;
            }
            if bit_shift > 0 && dest + 1 < temp.len() {
                temp[dest + 1] |= value >> (64 - bit_shift);
            }
        }
        self.words = temp;
        let mut new_len = (self.len + word_shift).min(self.words.len());
        if bit_shift > 0 && new_len < self.words.len() {
            // The high word may be zero; normalise below.
            new_len += 1;
        }
        while new_len > 0 && self.words[new_len - 1] == 0 {
            new_len -= 1;
        }
        self.len = new_len;
    }

    fn div_rem_small(&mut self, divisor: u64) -> u64 {
        let d = u128::from(divisor);
        let mut rem: u128 = 0;
        for i in (0..self.len).rev() {
            let cur = (rem << 64) | u128::from(self.words[i]);
            self.words[i] = (cur / d) as u64;
            rem = cur % d;
        }
        while self.len > 0 && self.words[self.len - 1] == 0 {
            self.len -= 1;
        }
        rem as u64
    }

    fn is_zero(&self) -> bool {
        self.len == 0
    }
}

/// Canonical exact decimal for a positive finite double:
/// value = digits[..len] (ASCII, most significant first) * 10^exp.
#[derive(Clone, Copy)]
pub(crate) struct ExactDecimal {
    pub(crate) digits: [u8; 800],
    pub(crate) len: usize,
    pub(crate) exp: i64,
}

impl ExactDecimal {
    pub(crate) fn digit(&self, i: usize) -> u8 {
        self.digits.get(i).copied().unwrap_or(b'0')
    }
}

/// Computes the exact canonical decimal expansion of a positive finite
/// non-zero double.
pub(crate) fn exact_decimal_abs(f: f64) -> Option<ExactDecimal> {
    if !f.is_finite() || f <= 0.0 {
        return None;
    }
    let bits = f.to_bits();
    let exp_field = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (mantissa, exp2) = if exp_field == 0 {
        if frac == 0 {
            return None;
        }
        (frac, -1074i32)
    } else {
        (frac | (1u64 << 52), exp_field - 1023 - 52)
    };
    let mut big = Big::from_u64(mantissa);
    let initial_exp: i64 = if exp2 >= 0 {
        big.shl_bits(exp2 as u32);
        0
    } else {
        let k = (-exp2) as u32;
        for _ in 0..k {
            big.mul_small(5);
        }
        -i64::from(k)
    };
    if big.is_zero() {
        return None;
    }
    let mut lsd = [0u8; 800];
    let mut n = 0usize;
    while !big.is_zero() && n < lsd.len() {
        let rem = big.div_rem_small(10);
        lsd[n] = rem as u8;
        n += 1;
    }
    if n == 0 {
        return None;
    }
    let mut digits = [b'0'; 800];
    for i in 0..n {
        digits[i] = b'0' + lsd[n - 1 - i];
    }
    let mut len = n;
    let mut trailing = 0i64;
    while len > 0 && digits[len - 1] == b'0' {
        len -= 1;
        trailing += 1;
    }
    Some(ExactDecimal {
        digits,
        len,
        exp: initial_exp + trailing,
    })
}

fn shortest_digits_info(bytes: &[u8]) -> (usize, u8) {
    let mut count = 0usize;
    let mut last = 0u8;
    for &c in bytes {
        if c == b'e' || c == b'E' {
            break;
        }
        if c.is_ascii_digit() {
            count += 1;
            last = c;
        }
    }
    (count, last)
}

/// Exact oracle: round a positive finite double to 15 significant decimal
/// digits, ties away from zero, and parse back to double.
fn round_precision15_exact(x: f64) -> f64 {
    let negative = x < 0.0;
    let ax = if negative { -x } else { x };
    if ax == 0.0 || !ax.is_finite() {
        return x;
    }
    let Some(dec) = exact_decimal_abs(ax) else {
        return x;
    };
    if dec.len <= 15 {
        return x;
    }
    let mut rounded: u64 = 0;
    for i in 0..15 {
        rounded = rounded * 10 + u64::from(dec.digit(i) - b'0');
    }
    if dec.digit(15) >= b'5' {
        rounded += 1;
    }
    let exp = dec.exp + (dec.len as i64 - 15);
    let mut buf = [0u8; 48];
    let mut n = write_u64(rounded, &mut buf);
    if n >= buf.len() {
        return x;
    }
    buf[n] = b'e';
    n += 1;
    n += write_i64(exp, &mut buf[n..]);
    let Some(g) = parse_f64_bytes(&buf[..n]) else {
        return x;
    };
    if negative { -g } else { g }
}

/// `Number(x.toPrecision(15))` for finite non-zero `x`.
pub(crate) fn round_precision15(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let mut shortest = StackBuf::<64>::new();
    if !format_shortest_exp(x, &mut shortest) {
        return x;
    }
    let (nd, last) = shortest_digits_info(shortest.as_bytes());
    if nd <= 15 {
        return x;
    }
    if nd == 16 && last == b'5' {
        return round_precision15_exact(x);
    }
    let mut fixed = StackBuf::<64>::new();
    if write!(fixed, "{x:.14e}").is_err() {
        return x;
    }
    parse_f64_bytes(fixed.as_bytes()).unwrap_or(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_decimal_small_cases() {
        let d = exact_decimal_abs(0.5).unwrap();
        assert_eq!(&d.digits[..d.len], b"5");
        assert_eq!(d.exp, -1);
        let d = exact_decimal_abs(1.0).unwrap();
        assert_eq!(&d.digits[..d.len], b"1");
        assert_eq!(d.exp, 0);
        let d = exact_decimal_abs(5e-324).unwrap();
        assert!(d.len > 700);
        assert_eq!(d.exp, -1074);
    }

    #[test]
    fn round_precision_matches_oracle() {
        let mut state: u64 = 0x1234_5678_9abc_def0;
        let mut tested = 0usize;
        while tested < 5000 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let f = f64::from_bits(state);
            if !f.is_finite() || f == 0.0 {
                continue;
            }
            let want = round_precision15_exact(f);
            let got = round_precision15(f);
            assert_eq!(got.to_bits(), want.to_bits(), "f={f:?}");
            tested += 1;
        }
    }
}
