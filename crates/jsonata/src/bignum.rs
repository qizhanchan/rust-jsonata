//! Minimal arbitrary-precision decimal arithmetic for exact numbers.
//!
//! Values are kept as base-10^9 limbs so that exact decimal sums, rounding and
//! base conversion work without a big-integer dependency.

const BASE: u64 = 1_000_000_000;

/// Unsigned arbitrary-precision integer in base 1e9, little-endian.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BigUint {
    pub(crate) limbs: Vec<u32>,
}

impl BigUint {
    pub(crate) fn zero() -> Self {
        BigUint { limbs: Vec::new() }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    pub(crate) fn from_u64(mut v: u64) -> Self {
        let mut limbs = Vec::new();
        while v > 0 {
            limbs.push((v % BASE) as u32);
            v /= BASE;
        }
        BigUint { limbs }
    }

    pub(crate) fn from_decimal(bytes: &[u8]) -> Self {
        let mut start = 0usize;
        while start < bytes.len() && bytes[start] == b'0' {
            start += 1;
        }
        let sig = bytes.get(start..).unwrap_or(&[]);
        let mut limbs = Vec::new();
        let mut end = sig.len();
        while end > 0 {
            let begin = end.saturating_sub(9);
            let mut v = 0u32;
            for &c in sig.get(begin..end).unwrap_or(&[]) {
                if c.is_ascii_digit() {
                    v = v.saturating_mul(10).saturating_add(u32::from(c - b'0'));
                }
            }
            limbs.push(v);
            end = begin;
        }
        let mut out = BigUint { limbs };
        out.trim();
        out
    }

    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    pub(crate) fn to_decimal(&self) -> Vec<u8> {
        if self.is_zero() {
            return b"0".to_vec();
        }
        let mut out = Vec::new();
        let top = self.limbs.len() - 1;
        for i in (0..self.limbs.len()).rev() {
            let limb = self.limbs[i];
            if i == top {
                out.extend_from_slice(limb.to_string().as_bytes());
            } else {
                let s = limb.to_string();
                let pad = 9usize.saturating_sub(s.len());
                out.extend(std::iter::repeat_n(b'0', pad));
                out.extend_from_slice(s.as_bytes());
            }
        }
        out
    }

    pub(crate) fn add(&self, other: &BigUint) -> BigUint {
        let n = self.limbs.len().max(other.limbs.len());
        let mut limbs = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let a = u64::from(self.limbs.get(i).copied().unwrap_or(0));
            let b = u64::from(other.limbs.get(i).copied().unwrap_or(0));
            let s = a + b + carry;
            limbs.push((s % BASE) as u32);
            carry = s / BASE;
        }
        if carry > 0 {
            limbs.push(carry as u32);
        }
        BigUint { limbs }
    }

    /// Subtracts `other` from `self` assuming `self >= other`.
    pub(crate) fn sub(&self, other: &BigUint) -> BigUint {
        let mut limbs = Vec::with_capacity(self.limbs.len());
        let mut borrow = 0i64;
        for i in 0..self.limbs.len() {
            let a = i64::from(self.limbs.get(i).copied().unwrap_or(0));
            let b = i64::from(other.limbs.get(i).copied().unwrap_or(0));
            let mut d = a - b - borrow;
            if d < 0 {
                d += BASE as i64;
                borrow = 1;
            } else {
                borrow = 0;
            }
            limbs.push(d as u32);
        }
        let mut out = BigUint { limbs };
        out.trim();
        out
    }

    pub(crate) fn cmp(&self, other: &BigUint) -> std::cmp::Ordering {
        if self.limbs.len() != other.limbs.len() {
            return self.limbs.len().cmp(&other.limbs.len());
        }
        for i in (0..self.limbs.len()).rev() {
            let a = self.limbs.get(i).copied().unwrap_or(0);
            let b = other.limbs.get(i).copied().unwrap_or(0);
            if a != b {
                return a.cmp(&b);
            }
        }
        std::cmp::Ordering::Equal
    }

    pub(crate) fn mul_small(&mut self, m: u64) {
        if m == 0 || self.is_zero() {
            self.limbs.clear();
            return;
        }
        let mut carry = 0u64;
        for limb in &mut self.limbs {
            let v = u64::from(*limb) * m + carry;
            *limb = (v % BASE) as u32;
            carry = v / BASE;
        }
        while carry > 0 {
            self.limbs.push((carry % BASE) as u32);
            carry /= BASE;
        }
    }

    pub(crate) fn mul_pow10(&mut self, power: u64) {
        if self.is_zero() {
            return;
        }
        let mut whole = power / 9;
        let rem = power % 9;
        if rem > 0 {
            self.mul_small(10u64.pow(rem as u32));
        }
        if whole > 0 {
            let zeros = usize::try_from(whole).unwrap_or(usize::MAX);
            if zeros > 20_000_000 {
                // Callers check memory before reaching here; guard hard.
                whole = 0;
            }
            let mut limbs = Vec::with_capacity(self.limbs.len().saturating_add(zeros));
            limbs.extend(std::iter::repeat_n(
                0u32,
                usize::try_from(whole).unwrap_or(0),
            ));
            limbs.extend_from_slice(&self.limbs);
            self.limbs = limbs;
        }
    }

    /// Divides by a small base (2..=36), returning remainder.
    pub(crate) fn div_mod_small(&mut self, divisor: u64) -> u32 {
        let mut rem = 0u64;
        for i in (0..self.limbs.len()).rev() {
            let cur = rem * BASE + u64::from(self.limbs[i]);
            let q = cur / divisor;
            rem = cur % divisor;
            self.limbs[i] = q as u32;
        }
        self.trim();
        rem as u32
    }

    pub(crate) fn to_base_string(&self, base: u32) -> Vec<u8> {
        if self.is_zero() {
            return b"0".to_vec();
        }
        let mut copy = self.clone();
        let mut rev = Vec::new();
        while !copy.is_zero() {
            let d = copy.div_mod_small(u64::from(base));
            let c = if d < 10 {
                b'0' + d as u8
            } else {
                b'a' + (d - 10) as u8
            };
            rev.push(c);
        }
        rev.reverse();
        rev
    }

    pub(crate) fn is_int64(&self) -> Option<i64> {
        if self.limbs.len() > 3 {
            return None;
        }
        let mut v: u64 = 0;
        for &limb in self.limbs.iter().rev() {
            v = v.checked_mul(BASE)?.checked_add(u64::from(limb))?;
        }
        i64::try_from(v).ok()
    }
}

/// A signed finite decimal value `(-1)^neg * digits * 10^exp`, with digits
/// normalized (no leading/trailing zeros).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BigDec {
    pub(crate) neg: bool,
    pub(crate) digits: BigUint,
    pub(crate) exp: i64,
}

/// Fast small decimal value: `(-1)^neg * mant * 10^exp`, `mant > 0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SmallDec {
    pub(crate) neg: bool,
    pub(crate) mant: i128,
    pub(crate) exp: i64,
}

/// Exact decimal value including non-finite specials (decimal `$sum`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Decimal {
    Zero,
    NaN,
    Inf(bool),
    Small(SmallDec),
    Finite(BigDec),
}

impl BigDec {
    pub(crate) fn from_parts(neg: bool, digits: BigUint, exp: i64) -> Decimal {
        if digits.is_zero() {
            return Decimal::Zero;
        }
        // Strip trailing zeros to normalize.
        let mut text = digits.to_decimal();
        let mut e = exp;
        let mut end = text.len();
        while end > 1 && text.get(end - 1) == Some(&b'0') {
            end -= 1;
            e += 1;
        }
        text.truncate(end.max(1));
        let digits = BigUint::from_decimal(&text);
        Decimal::Finite(BigDec {
            neg,
            digits,
            exp: e,
        })
    }

    pub(crate) fn to_decimal_bytes(&self) -> Vec<u8> {
        let digits = self.digits.to_decimal();
        let mut out = Vec::new();
        if self.neg {
            out.push(b'-');
        }
        let dl = digits.len() as i64;
        let top = self.exp + dl - 1;
        if !(-6..21).contains(&top) {
            out.push(digits[0]);
            if digits.len() > 1 {
                out.push(b'.');
                out.extend_from_slice(&digits[1..]);
            }
            out.push(b'e');
            if top >= 0 {
                out.push(b'+');
            }
            out.extend_from_slice(top.to_string().as_bytes());
        } else if self.exp >= 0 {
            out.extend_from_slice(&digits);
            out.extend(std::iter::repeat_n(b'0', self.exp.max(0) as usize));
        } else {
            let pos = dl + self.exp;
            if pos > 0 {
                out.extend_from_slice(&digits[..pos as usize]);
                out.push(b'.');
                out.extend_from_slice(&digits[pos as usize..]);
            } else {
                out.extend_from_slice(b"0.");
                out.extend(std::iter::repeat_n(b'0', (-pos).max(0) as usize));
                out.extend_from_slice(&digits);
            }
        }
        out
    }
}

fn normalize_small(neg: bool, mut mant: i128, mut exp: i64) -> Decimal {
    if mant == 0 {
        return Decimal::Zero;
    }
    while mant % 10 == 0 {
        mant /= 10;
        exp += 1;
    }
    Decimal::Small(SmallDec { neg, mant, exp })
}

pub(crate) fn parse_small_decimal(neg: bool, s: &[u8]) -> Option<Decimal> {
    let mut i = 0usize;
    let mut mant: i128 = 0;
    let mut sig_digits = 0usize;
    let mut frac = 0i64;
    let mut seen_dot = false;
    let mut any = false;
    while i < s.len() {
        let c = s[i];
        if c == b'.' {
            if seen_dot {
                return None;
            }
            seen_dot = true;
            i += 1;
            continue;
        }
        if c == b'e' || c == b'E' {
            break;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        any = true;
        if mant != 0 || c != b'0' {
            if sig_digits >= 37 {
                return None;
            }
            let d = i128::from(c - b'0');
            mant = mant.checked_mul(10)?.checked_add(d)?;
            sig_digits += 1;
        }
        if seen_dot {
            frac += 1;
        }
        i += 1;
    }
    if !any {
        return None;
    }
    let mut exp = 0i64;
    if i < s.len() && matches!(s.get(i), Some(b'e' | b'E')) {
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
        while i < s.len() {
            let c = s[i];
            if !c.is_ascii_digit() {
                return None;
            }
            if mag > 4_000_000_000_000_000_000 {
                mag = 4_000_000_000_000_000_000;
            } else {
                mag = mag.saturating_mul(10).saturating_add(i64::from(c - b'0'));
            }
            i += 1;
        }
        if i == start {
            return None;
        }
        exp = if eneg { -mag } else { mag };
    }
    if i != s.len() {
        return None;
    }
    if mant == 0 {
        return Some(Decimal::Zero);
    }
    let e = exp.checked_sub(frac)?;
    Some(normalize_small(neg, mant, e))
}

const POW10_I128: [i128; 39] = [
    1,
    10,
    100,
    1_000,
    10_000,
    100_000,
    1_000_000,
    10_000_000,
    100_000_000,
    1_000_000_000,
    10_000_000_000,
    100_000_000_000,
    1_000_000_000_000,
    10_000_000_000_000,
    100_000_000_000_000,
    1_000_000_000_000_000,
    10_000_000_000_000_000,
    100_000_000_000_000_000,
    1_000_000_000_000_000_000,
    10_000_000_000_000_000_000,
    100_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000,
    100_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000_000,
    100_000_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000_000_000,
    100_000_000_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000_000_000_000,
    100_000_000_000_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000_000_000_000,
    10_000_000_000_000_000_000_000_000_000_000_000,
    100_000_000_000_000_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000_000_000_000_000,
    1_000_000_000_000_000_000_000_000_000_000_000_000,
];

fn add_small(a: SmallDec, b: SmallDec) -> Option<Decimal> {
    let min_exp = a.exp.min(b.exp);
    let da = a.exp - min_exp;
    let db = b.exp - min_exp;
    if da >= POW10_I128.len() as i64 || db >= POW10_I128.len() as i64 {
        return None;
    }
    let sa = if a.neg { -a.mant } else { a.mant };
    let sb = if b.neg { -b.mant } else { b.mant };
    let va = sa.checked_mul(POW10_I128[da as usize])?;
    let vb = sb.checked_mul(POW10_I128[db as usize])?;
    let sum = va.checked_add(vb)?;
    if sum == 0 {
        return Some(Decimal::Zero);
    }
    let neg = sum < 0;
    let abs = if neg { sum.checked_neg()? } else { sum };
    Some(normalize_small(neg, abs, min_exp))
}

fn small_to_big(s: SmallDec) -> BigDec {
    let text = s.mant.to_string();
    BigDec {
        neg: s.neg,
        digits: BigUint::from_decimal(text.as_bytes()),
        exp: s.exp,
    }
}

/// Adds two decimal values (decimal `$sum`).
pub(crate) fn decimal_add(acc: Decimal, op: Decimal) -> Option<Decimal> {
    match (acc, op) {
        (Decimal::NaN, _) | (_, Decimal::NaN) => Some(Decimal::NaN),
        (Decimal::Inf(a), Decimal::Inf(b)) => {
            if a == b {
                Some(Decimal::Inf(a))
            } else {
                Some(Decimal::NaN)
            }
        }
        (Decimal::Inf(a), _) => Some(Decimal::Inf(a)),
        (_, Decimal::Inf(b)) => Some(Decimal::Inf(b)),
        (Decimal::Zero, other) => Some(other),
        (other, Decimal::Zero) => Some(other),
        (Decimal::Small(a), Decimal::Small(b)) => match add_small(a, b) {
            Some(d) => Some(d),
            None => add_finite(small_to_big(a), small_to_big(b)),
        },
        (Decimal::Small(a), Decimal::Finite(b)) => add_finite(small_to_big(a), b),
        (Decimal::Finite(a), Decimal::Small(b)) => add_finite(a, small_to_big(b)),
        (Decimal::Finite(a), Decimal::Finite(b)) => add_finite(a, b),
    }
}

fn add_finite(a: BigDec, b: BigDec) -> Option<Decimal> {
    if a.exp >= b.exp {
        let shift = a.exp.checked_sub(b.exp)?;
        if shift > 2_000_000 {
            return None;
        }
        let mut hi = a.digits.clone();
        hi.mul_pow10(shift as u64);
        if a.neg == b.neg {
            Some(BigDec::from_parts(a.neg, hi.add(&b.digits), b.exp))
        } else {
            match hi.cmp(&b.digits) {
                std::cmp::Ordering::Equal => Some(Decimal::Zero),
                std::cmp::Ordering::Greater => {
                    Some(BigDec::from_parts(a.neg, hi.sub(&b.digits), b.exp))
                }
                std::cmp::Ordering::Less => {
                    Some(BigDec::from_parts(b.neg, b.digits.sub(&hi), b.exp))
                }
            }
        }
    } else {
        add_finite(b, a)
    }
}

impl Decimal {
    /// Appends the number's decimal representation without heap allocation
    /// for small values.
    pub(crate) fn to_decimal_into(&self, out: &mut Vec<u8>) {
        match self {
            Decimal::Zero => out.push(b'0'),
            Decimal::Small(d) => {
                let mut buf = [0u8; 40];
                let mut n = d.mant as u128;
                let mut pos = buf.len();
                while n > 0 {
                    pos -= 1;
                    buf[pos] = b'0' + (n % 10) as u8;
                    n /= 10;
                }
                let digits = &buf[pos..];
                if d.neg {
                    out.push(b'-');
                }
                let dl = digits.len() as i64;
                let top = d.exp + dl - 1;
                if !(-6..21).contains(&top) {
                    out.push(digits[0]);
                    if digits.len() > 1 {
                        out.push(b'.');
                        out.extend_from_slice(&digits[1..]);
                    }
                    out.push(b'e');
                    if top >= 0 {
                        out.push(b'+');
                    }
                    out.extend_from_slice(top.to_string().as_bytes());
                } else if d.exp >= 0 {
                    out.extend_from_slice(digits);
                    out.extend(std::iter::repeat_n(b'0', d.exp.max(0) as usize));
                } else {
                    let pos = dl + d.exp;
                    if pos > 0 {
                        out.extend_from_slice(&digits[..pos as usize]);
                        out.push(b'.');
                        out.extend_from_slice(&digits[pos as usize..]);
                    } else {
                        out.extend_from_slice(b"0.");
                        out.extend(std::iter::repeat_n(b'0', (-pos).max(0) as usize));
                        out.extend_from_slice(digits);
                    }
                }
            }
            Decimal::Finite(d) => out.extend_from_slice(&d.to_decimal_bytes()),
            Decimal::NaN => out.extend_from_slice(b"NaN"),
            Decimal::Inf(neg) => {
                out.extend_from_slice(if *neg { b"-Infinity" } else { b"Infinity" })
            }
        }
    }
}
