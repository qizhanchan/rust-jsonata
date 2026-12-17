//! XPath integer pictures: formatting and parsing of `$formatInteger` and
//! `$parseInteger`.

use jsonata_value::{Store, Val};

use crate::decimal::{Dec, dec_from_float, dec_from_val};
use crate::rope::Rope;
use crate::runes::{append_rune, bytes_to_runes};
use crate::smallbuf::{CutBuf, MagBuf, RuneBuf};
use crate::words::number_to_words;
use crate::{Error, MAX_FORMAT_CHARS};

const DECIMAL_DIGIT_GROUPS: [u32; 37] = [
    0x30, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10,
];

/// Integer picture primary formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IntPrimary {
    /// Decimal digit pattern.
    Decimal,
    /// Spreadsheet letters.
    Letters,
    /// Roman numerals.
    Roman,
    /// English words.
    Words,
    /// Unsupported numbering sequence.
    Sequence,
}

/// Letter case transformation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IntCase {
    /// Lowercase.
    Lower,
    /// Uppercase.
    Upper,
    /// Title case (words only: keep original capitalization).
    Title,
}

/// One non-regular grouping separator of an integer picture.
#[derive(Clone, Debug)]
pub(crate) struct GroupSep {
    pub(crate) position: i64,
    pub(crate) character: u32,
}

/// Preprocessed integer picture.
#[derive(Clone, Debug)]
pub(crate) struct IntFormat {
    pub(crate) primary: IntPrimary,
    pub(crate) tcase: IntCase,
    pub(crate) ordinal: bool,
    pub(crate) zero_code: u32,
    pub(crate) mandatory_digits: i64,
    pub(crate) optional_digits: i64,
    pub(crate) regular: bool,
    pub(crate) group_pos: i64,
    pub(crate) group_char: u32,
    pub(crate) groups: Vec<GroupSep>,
    pub(crate) token: Vec<u32>,
    pub(crate) parse_width: i64,
}

impl Default for IntFormat {
    fn default() -> Self {
        IntFormat {
            primary: IntPrimary::Decimal,
            tcase: IntCase::Lower,
            ordinal: false,
            zero_code: 0,
            mandatory_digits: 0,
            optional_digits: 0,
            regular: false,
            group_pos: 0,
            group_char: 0,
            groups: Vec::new(),
            token: Vec::new(),
            parse_width: 0,
        }
    }
}

fn digit_group_of(r: u32) -> Option<u32> {
    DECIMAL_DIGIT_GROUPS
        .iter()
        .copied()
        .find(|&g| r >= g && r <= g + 9)
}

fn runes_equal_str(s: &[u32], lit: &str) -> bool {
    s.len() == lit.len() && s.iter().zip(lit.bytes()).all(|(&r, b)| r == u32::from(b))
}

fn gcd_int(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.abs()
}

/// Analyses an integer picture, returning D3131 on mixed digit families.
pub(crate) fn analyse_integer_picture(picture: &[u32]) -> Result<IntFormat, Error> {
    let mut f = IntFormat::default();
    let mut primary: &[u32] = picture;
    let semicolon = picture.iter().rposition(|&r| r == u32::from(b';'));
    if let Some(semi) = semicolon {
        primary = picture.get(..semi).unwrap_or(&[]);
        let modifier = picture.get(semi + 1..).unwrap_or(&[]);
        if modifier.first() == Some(&u32::from(b'o')) {
            f.ordinal = true;
        }
    }
    if runes_equal_str(primary, "A") {
        f.tcase = IntCase::Upper;
        f.primary = IntPrimary::Letters;
    } else if runes_equal_str(primary, "a") {
        f.primary = IntPrimary::Letters;
    } else if runes_equal_str(primary, "I") {
        f.tcase = IntCase::Upper;
        f.primary = IntPrimary::Roman;
    } else if runes_equal_str(primary, "i") {
        f.primary = IntPrimary::Roman;
    } else if runes_equal_str(primary, "W") {
        f.tcase = IntCase::Upper;
        f.primary = IntPrimary::Words;
    } else if runes_equal_str(primary, "Ww") {
        f.tcase = IntCase::Title;
        f.primary = IntPrimary::Words;
    } else if runes_equal_str(primary, "w") {
        f.primary = IntPrimary::Words;
    } else {
        let mut zero_code: Option<u32> = None;
        let mut mandatory = 0i64;
        let mut optional = 0i64;
        let mut group_seps: Vec<GroupSep> = Vec::new();
        let mut separator_position = 0i64;
        for &cp in primary.iter().rev() {
            if let Some(g) = digit_group_of(cp) {
                mandatory += 1;
                separator_position += 1;
                match zero_code {
                    None => zero_code = Some(g),
                    Some(z) if z != g => return Err(Error::code("D3131")),
                    Some(_) => {}
                }
            } else if cp == u32::from(b'#') {
                separator_position += 1;
                optional += 1;
            } else {
                group_seps.push(GroupSep {
                    position: separator_position,
                    character: cp,
                });
            }
        }
        if mandatory > 0 {
            f.primary = IntPrimary::Decimal;
            f.zero_code = zero_code.unwrap_or(0x30);
            f.mandatory_digits = mandatory;
            f.optional_digits = optional;
            let mut regular = 0i64;
            if let Some(first) = group_seps.first() {
                let sep_char = first.character;
                if group_seps.iter().all(|s| s.character == sep_char) {
                    let mut factor = first.position;
                    let mut max_pos = first.position;
                    for s in group_seps.iter().skip(1) {
                        factor = gcd_int(factor, s.position);
                        if s.position > max_pos {
                            max_pos = s.position;
                        }
                    }
                    if factor > 0 && max_pos >= 0 {
                        let mut present = vec![false; max_pos as usize + 1];
                        for s in &group_seps {
                            if s.position >= 0
                                && s.position <= max_pos
                                && let Some(slot) = present.get_mut(s.position as usize)
                            {
                                *slot = true;
                            }
                        }
                        let mut ok = true;
                        for i in 1..=group_seps.len() as i64 {
                            if i > max_pos / factor {
                                ok = false;
                                break;
                            }
                            let Some(pos) = i.checked_mul(factor) else {
                                ok = false;
                                break;
                            };
                            if !present.get(pos as usize).copied().unwrap_or(false) {
                                ok = false;
                                break;
                            }
                        }
                        if ok {
                            regular = factor;
                        }
                    }
                }
            }
            if regular > 0 {
                f.regular = true;
                f.group_pos = regular;
                f.group_char = group_seps.first().map_or(0, |s| s.character);
            } else {
                f.regular = false;
                f.groups = group_seps;
            }
        } else {
            f.primary = IntPrimary::Sequence;
            f.token = primary.to_vec();
        }
    }
    Ok(f)
}

fn u64_decimal_bytes(mut v: u64) -> MagBuf {
    let mut buf = [0u8; 20];
    let mut len = 0usize;
    loop {
        buf[len] = b'0' + (v % 10) as u8;
        len += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    let mut out = MagBuf::new();
    for i in (0..len).rev() {
        out.push(buf[i]);
    }
    out
}

/// Magnitude and canonical decimal digits of an integer-formatted value.
#[derive(Clone, Debug)]
pub(crate) struct IntMag {
    pub(crate) neg: bool,
    pub(crate) digits: MagBuf,
    pub(crate) fits_u64: bool,
    pub(crate) mag: u64,
    pub(crate) words_value: f64,
}

fn trim_leading_zeros(b: &[u8]) -> MagBuf {
    match b.iter().position(|&c| c != b'0') {
        Some(i) => MagBuf::from_slice(b.get(i..).unwrap_or(&[])),
        None => MagBuf::from_slice(b"0"),
    }
}

fn inc_decimal_digits(b: &[u8]) -> MagBuf {
    let mut out = MagBuf::from_slice(b);
    let mut i = out.len();
    while i > 0 {
        i -= 1;
        match out.get_mut(i) {
            Some(c) if *c < b'9' => {
                *c += 1;
                return out;
            }
            Some(c) => *c = b'0',
            None => {}
        }
    }
    let mut nk = MagBuf::new();
    nk.push(b'1');
    nk.extend_from_slice(out.as_slice());
    nk
}

fn int_digits_from_dec(d: &Dec, neg: bool, has_frac: bool) -> Option<MagBuf> {
    if d.digits.first() == Some(&b'0') {
        return Some(MagBuf::from_slice(b"0"));
    }
    let mut dt;
    if d.exponent >= 0 {
        if d.exponent > MAX_FORMAT_CHARS as i64 {
            return None;
        }
        dt = MagBuf::from_slice(d.digits.as_slice());
        for _ in 0..d.exponent {
            dt.push(b'0');
        }
    } else {
        let drop = d.exponent.checked_neg()?;
        let len_d = d.digits.len() as i64;
        if drop >= len_d {
            return Some(MagBuf::from_slice(if neg && has_frac {
                b"1"
            } else {
                b"0"
            }));
        }
        let cut = (len_d - drop) as usize;
        dt = MagBuf::from_slice(d.digits.as_slice().get(..cut).unwrap_or(&[]));
        if neg && has_frac {
            let nonzero = d
                .digits
                .as_slice()
                .get(cut..)
                .is_some_and(|r| r.iter().any(|&c| c != b'0'));
            if nonzero {
                dt = inc_decimal_digits(dt.as_slice());
            }
        }
    }
    Some(trim_leading_zeros(dt.as_slice()))
}

fn parse_u64(digits: &[u8]) -> Option<u64> {
    if digits.is_empty() || digits.len() > 20 {
        return None;
    }
    let mut v: u64 = 0;
    for &c in digits {
        if !c.is_ascii_digit() {
            return None;
        }
        let d = u64::from(c - b'0');
        if v > (u64::MAX - d) / 10 {
            return None;
        }
        v = v * 10 + d;
    }
    Some(v)
}

fn int_mag_from_i64(x: i64) -> IntMag {
    let neg = x < 0;
    let u = x.unsigned_abs();
    let digits = u64_decimal_bytes(u);
    let words_value = (x as f64).abs().floor();
    IntMag {
        neg,
        digits,
        fits_u64: true,
        mag: u,
        words_value,
    }
}

fn integer_magnitude(store: &Store, v: Val) -> Option<IntMag> {
    match v {
        Val::Int(x) => Some(int_mag_from_i64(x)),
        Val::Num(x) => {
            if x.is_nan() || x.is_infinite() {
                return None;
            }
            let f = x.floor();
            let neg = f < 0.0;
            let words_value = f.abs();
            let abs = f.abs();
            let dv = dec_from_float(abs);
            if !dv.ok {
                return None;
            }
            let digits = int_digits_from_dec(&dv.dec, false, false)?;
            let (fits_u64, mag) = match parse_u64(digits.as_slice()) {
                Some(u) => (true, u),
                None => (false, 0),
            };
            Some(IntMag {
                neg,
                digits,
                fits_u64,
                mag,
                words_value,
            })
        }
        Val::Big(s) => {
            let dv = dec_from_val(store, Val::Big(s));
            if !dv.ok {
                return None;
            }
            if dv.zero {
                return Some(IntMag {
                    neg: false,
                    digits: MagBuf::from_slice(b"0"),
                    fits_u64: true,
                    mag: 0,
                    words_value: 0.0,
                });
            }
            let mut has_frac = false;
            if dv.dec.exponent < 0 && (dv.dec.digits.len() as i64) > (-dv.dec.exponent) {
                has_frac = true;
            }
            if dv.neg && dv.dec.exponent < 0 {
                has_frac = true;
            }
            let digits = int_digits_from_dec(&dv.dec, dv.neg, has_frac)?;
            let (fits_u64, mag) = match parse_u64(digits.as_slice()) {
                Some(u) => (true, u),
                None => (false, 0),
            };
            let words_value = jsonata_value::to_f64(store, Val::Big(s)).abs().floor();
            Some(IntMag {
                neg: dv.neg,
                digits,
                fits_u64,
                mag,
                words_value,
            })
        }
        _ => None,
    }
}

fn decimal_to_letters(value: u64, a_char: u32) -> RuneBuf {
    let mut tmp = RuneBuf::new();
    let mut v = value;
    while v > 0 {
        let r = a_char.wrapping_add(((v - 1) % 26) as u32);
        tmp.push(r);
        v = (v - 1) / 26;
    }
    tmp.reverse();
    tmp
}

/// Converts spreadsheet letters to a JavaScript number (f64).
pub(crate) fn letters_to_decimal(rs: &[u32], a_char: u32) -> f64 {
    let mut decimal = 0.0f64;
    let len = rs.len();
    for (i, &code) in rs.iter().enumerate() {
        let idx = len - i - 1;
        let coeff = (code as i64 - a_char as i64 + 1) as f64;
        let power = if idx > 300 {
            f64::INFINITY
        } else {
            26.0f64.powf(idx as f64)
        };
        decimal += coeff * power;
    }
    decimal
}

const ROMAN_NUMERALS: [(u64, &str); 13] = [
    (1000, "m"),
    (900, "cm"),
    (500, "d"),
    (400, "cd"),
    (100, "c"),
    (90, "xc"),
    (50, "l"),
    (40, "xl"),
    (10, "x"),
    (9, "ix"),
    (5, "v"),
    (4, "iv"),
    (1, "i"),
];

const MAX_ROMAN: u64 = 10_000_000;

fn decimal_to_roman(value: u64, upper: bool) -> RuneBuf {
    let mut out = RuneBuf::new();
    let mut v = value;
    for &(num, text) in &ROMAN_NUMERALS {
        let count = v / num;
        if count > 0 {
            for _ in 0..count {
                for b in text.bytes() {
                    let c = if upper && b.is_ascii_lowercase() {
                        b - 32
                    } else {
                        b
                    };
                    out.push(u32::from(c));
                }
            }
            v -= count * num;
        }
    }
    out
}

/// Converts Roman numerals to a JavaScript number (f64), NaN when invalid.
pub(crate) fn roman_to_decimal(rs: &[u32], to_upper: bool) -> f64 {
    let mut decimal = 0.0f64;
    let mut max = 1.0f64;
    for &orig in rs.iter().rev() {
        let mut digit = orig;
        if to_upper && (u32::from(b'a')..=u32::from(b'z')).contains(&digit) {
            digit -= 32;
        }
        let val = match char::from_u32(digit) {
            Some('M') => 1000.0,
            Some('D') => 500.0,
            Some('C') => 100.0,
            Some('L') => 50.0,
            Some('X') => 10.0,
            Some('V') => 5.0,
            Some('I') => 1.0,
            _ => return f64::NAN,
        };
        if val < max {
            decimal -= val;
        } else {
            max = val;
            decimal += val;
        }
    }
    decimal
}

fn decimal_greater_than_max_roman(digits: &[u8]) -> bool {
    let limit = b"10000000";
    if digits.len() != limit.len() {
        return digits.len() > limit.len();
    }
    for (i, &d) in digits.iter().enumerate() {
        if Some(&d) != limit.get(i) {
            return Some(&d) > limit.get(i);
        }
    }
    false
}

fn map_case_words(rs: &mut RuneBuf, tc: IntCase) {
    for r in rs.as_mut_slice() {
        *r = match *r {
            c if tc == IntCase::Upper && (u32::from(b'a')..=u32::from(b'z')).contains(&c) => c - 32,
            c if tc == IntCase::Lower && (u32::from(b'A')..=u32::from(b'Z')).contains(&c) => c + 32,
            c => c,
        };
    }
}

fn ordinal_suffix(last: u32, prev: u32, has_prev: bool) -> &'static str {
    let is = |c: u8| last == u32::from(c);
    if is(b'1') && !(has_prev && prev == u32::from(b'1')) {
        "st"
    } else if is(b'2') && !(has_prev && prev == u32::from(b'1')) {
        "nd"
    } else if is(b'3') && !(has_prev && prev == u32::from(b'1')) {
        "rd"
    } else {
        "th"
    }
}

fn push_ascii_rune(out: &mut RuneBuf, text: &str) {
    for b in text.bytes() {
        out.push(u32::from(b));
    }
}

fn apply_regular_group_runes(src: &[u32], step: i64, sep: u32) -> Result<RuneBuf, Error> {
    if step <= 0 || src.len() < 2 {
        return Ok(RuneBuf::from_slice(src));
    }
    let n = src.len();
    let step = step as usize;
    let extra = (n - 1) / step;
    let total = n.checked_add(extra).ok_or_else(|| Error::code("D1001"))?;
    if total > MAX_FORMAT_CHARS {
        return Err(Error::code("D1001"));
    }
    let mut out = RuneBuf::new();
    for (i, &ch) in src.iter().enumerate() {
        if i > 0 && (n - i).is_multiple_of(step) {
            out.push(sep);
        }
        out.push(ch);
    }
    Ok(out)
}

/// Applies non-regular grouping separators. `positions` and `chars` are in
/// insertion order (the reverse of the picture scan).
fn apply_non_regular_group_runes(
    src: &[u32],
    positions: &[i64],
    chars: &[u32],
) -> Result<RuneBuf, Error> {
    let n = src.len() as i64;
    let mut cuts = CutBuf::new();
    let mut valid = true;
    for (j, &pos) in positions.iter().enumerate() {
        let cur_len = n + j as i64;
        let cut = cur_len - pos;
        if cut < cuts.len() as i64 || cut > cur_len {
            valid = false;
            break;
        }
        if let Some(&last) = cuts.last()
            && cut <= last
        {
            valid = false;
            break;
        }
        cuts.push(cut);
    }
    if valid {
        let mut out = RuneBuf::new();
        let orig_len = src.len();
        let mut orig_idx = 0usize;
        for (j, &cut) in cuts.as_slice().iter().enumerate() {
            let target = cut - j as i64;
            if target < orig_idx as i64 || target > orig_len as i64 {
                valid = false;
                break;
            }
            let target = target as usize;
            if target > orig_idx {
                out.extend_from_slice(src.get(orig_idx..target).unwrap_or(&[]));
                orig_idx = target;
            }
            out.push(chars.get(j).copied().unwrap_or(0));
            if out.len() > MAX_FORMAT_CHARS {
                return Err(Error::code("D1001"));
            }
        }
        if valid {
            if orig_idx < orig_len {
                out.extend_from_slice(src.get(orig_idx..).unwrap_or(&[]));
            }
            if out.len() > MAX_FORMAT_CHARS {
                return Err(Error::code("D1001"));
            }
            return Ok(out);
        }
    }
    let mut rope = Rope::new(src);
    for (j, &pos) in positions.iter().enumerate() {
        let ch = chars.get(j).copied().unwrap_or(0);
        let l = rope.len() as i64;
        let cut = l - pos;
        if cut >= 0 {
            rope.insert_slice(cut.min(l), &[ch]);
        } else {
            let start = (l + cut).max(0);
            rope.prepend_with_drop(start, &[ch]);
        }
        if rope.len() > MAX_FORMAT_CHARS {
            return Err(Error::code("D1001"));
        }
    }
    Ok(RuneBuf::from_vec(rope.flatten()))
}

pub(crate) fn format_int_mag_signed_buf(m: &IntMag, f: &IntFormat) -> Result<RuneBuf, Error> {
    let mut formatted: RuneBuf;
    match f.primary {
        IntPrimary::Letters => {
            if !m.fits_u64 {
                return Err(Error::code("D1001"));
            }
            let a_char = if f.tcase == IntCase::Upper {
                u32::from(b'A')
            } else {
                u32::from(b'a')
            };
            formatted = decimal_to_letters(m.mag, a_char);
        }
        IntPrimary::Roman => {
            let over = if m.fits_u64 {
                m.mag > MAX_ROMAN
            } else {
                decimal_greater_than_max_roman(m.digits.as_slice())
            };
            if over {
                formatted = RuneBuf::new();
                for &c in m.digits.as_slice() {
                    formatted.push(u32::from(c));
                }
            } else {
                formatted = decimal_to_roman(m.mag, f.tcase == IntCase::Upper);
            }
        }
        IntPrimary::Words => {
            if !m.words_value.is_finite() {
                return Err(Error::code("D1001"));
            }
            formatted = number_to_words(m.words_value, f.ordinal);
            if matches!(f.tcase, IntCase::Upper | IntCase::Lower) {
                map_case_words(&mut formatted, f.tcase);
            }
        }
        IntPrimary::Decimal => {
            if m.digits.len() > MAX_FORMAT_CHARS {
                return Err(Error::code("D1001"));
            }
            if f.mandatory_digits > MAX_FORMAT_CHARS as i64 {
                return Err(Error::code("D1001"));
            }
            formatted = RuneBuf::new();
            let pad_length = f.mandatory_digits - m.digits.len() as i64;
            if pad_length > 0 {
                for _ in 0..pad_length {
                    formatted.push(u32::from(b'0'));
                }
            }
            for &c in m.digits.as_slice() {
                formatted.push(u32::from(c));
            }
            if formatted.len() > MAX_FORMAT_CHARS {
                return Err(Error::code("D1001"));
            }
            if f.zero_code != u32::from(b'0') {
                for c in formatted.as_mut_slice() {
                    *c = c.wrapping_add(f.zero_code).wrapping_sub(u32::from(b'0'));
                }
            }
            if f.regular {
                formatted =
                    apply_regular_group_runes(formatted.as_slice(), f.group_pos, f.group_char)?;
            } else if !f.groups.is_empty() {
                let mut positions = CutBuf::new();
                let mut chars = RuneBuf::new();
                for g in f.groups.iter().rev() {
                    positions.push(g.position);
                    chars.push(g.character);
                }
                formatted = apply_non_regular_group_runes(
                    formatted.as_slice(),
                    positions.as_slice(),
                    chars.as_slice(),
                )?;
            }
            if f.ordinal {
                let n = formatted.len();
                let last = formatted.last().copied().unwrap_or(0);
                let prev = if n > 1 {
                    formatted.get(n - 2).copied().unwrap_or(0)
                } else {
                    0
                };
                let suf = ordinal_suffix(last, prev, n > 1);
                push_ascii_rune(&mut formatted, suf);
            }
        }
        IntPrimary::Sequence => {
            return Err(Error::with_value("D3130", f.token.clone()));
        }
    }
    if formatted.len() + usize::from(m.neg) > MAX_FORMAT_CHARS {
        return Err(Error::code("D1001"));
    }
    if m.neg {
        let mut out = RuneBuf::new();
        out.push(u32::from(b'-'));
        out.extend_from_slice(formatted.as_slice());
        Ok(out)
    } else {
        Ok(formatted)
    }
}

pub(crate) fn append_int_mag_signed(
    m: &IntMag,
    f: &IntFormat,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let buf = format_int_mag_signed_buf(m, f)?;
    for &r in buf.as_slice() {
        append_rune(out, r);
    }
    Ok(())
}

/// Formats an `i64` using an analysed integer picture into a rune buffer.
pub(crate) fn int64_buf(x: i64, f: &IntFormat) -> Result<RuneBuf, Error> {
    let m = int_mag_from_i64(x);
    format_int_mag_signed_buf(&m, f)
}

/// Formats an `i64` using an analysed integer picture into `out`.
pub(crate) fn append_int64_with_format(
    x: i64,
    f: &IntFormat,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let buf = int64_buf(x, f)?;
    for &r in buf.as_slice() {
        append_rune(out, r);
    }
    Ok(())
}

/// Formats NaN for a date component into a rune buffer.
pub(crate) fn nan_int_buf(f: &IntFormat) -> Result<RuneBuf, Error> {
    let mut buf = RuneBuf::new();
    match f.primary {
        IntPrimary::Sequence => return Err(Error::with_value("D3130", f.token.clone())),
        IntPrimary::Decimal => {
            push_ascii_rune(&mut buf, "NaN");
            let pad_length = f.mandatory_digits - buf.len() as i64;
            if pad_length > 0 {
                let total = buf
                    .len()
                    .checked_add(pad_length as usize)
                    .ok_or_else(|| Error::code("D1001"))?;
                if total > MAX_FORMAT_CHARS {
                    return Err(Error::code("D1001"));
                }
                let mut padded = RuneBuf::new();
                for _ in 0..pad_length {
                    padded.push(u32::from(b'0'));
                }
                padded.extend_from_slice(buf.as_slice());
                buf = padded;
            }
            if f.zero_code != u32::from(b'0') {
                for c in buf.as_mut_slice() {
                    *c = c.wrapping_add(f.zero_code).wrapping_sub(u32::from(b'0'));
                }
            }
            if f.regular {
                buf = apply_regular_group_runes(buf.as_slice(), f.group_pos, f.group_char)?;
            } else if !f.groups.is_empty() {
                let mut positions = CutBuf::new();
                let mut chars = RuneBuf::new();
                for g in f.groups.iter().rev() {
                    positions.push(g.position);
                    chars.push(g.character);
                }
                buf = apply_non_regular_group_runes(
                    buf.as_slice(),
                    positions.as_slice(),
                    chars.as_slice(),
                )?;
            }
            if f.ordinal {
                let n = buf.len();
                let last = buf.last().copied().unwrap_or(0);
                let prev = if n > 1 {
                    buf.get(n - 2).copied().unwrap_or(0)
                } else {
                    0
                };
                let suf = ordinal_suffix(last, prev, n > 1);
                push_ascii_rune(&mut buf, suf);
            }
        }
        _ => {}
    }
    Ok(buf)
}

/// Appends NaN formatted with integer-picture rules to `out`.
pub(crate) fn append_nan_int(f: &IntFormat, out: &mut Vec<u8>) -> Result<(), Error> {
    let buf = nan_int_buf(f)?;
    for &r in buf.as_slice() {
        append_rune(out, r);
    }
    Ok(())
}

/// A parsed integer picture, reusable across formatting and parsing calls.
#[derive(Clone, Debug)]
pub struct IntegerPicture {
    format: IntFormat,
}

impl IntegerPicture {
    /// Analyses an integer picture.
    pub fn parse(picture: &[u8]) -> Result<Self, Error> {
        let pic = bytes_to_runes(picture);
        Ok(IntegerPicture {
            format: analyse_integer_picture(&pic)?,
        })
    }

    /// Formats `value` according to this picture, appending to `out`.
    pub fn format(&self, store: &Store, value: Val, out: &mut Vec<u8>) -> Result<(), Error> {
        if value.is_undef() {
            return Ok(());
        }
        let m = integer_magnitude(store, value).ok_or_else(|| Error::code("D1001"))?;
        let start = out.len();
        if let Err(e) = append_int_mag_signed(&m, &self.format, out) {
            out.truncate(start);
            return Err(e);
        }
        Ok(())
    }

    /// Parses `text` according to this picture.
    pub fn parse_text(&self, store: &mut Store, text: &[u8]) -> Result<Val, Error> {
        parse::parse_integer_with_format(store, text, &self.format)
    }
}

/// Parses an integer picture and formats `value` into WTF-8 bytes.
pub(crate) fn format_integer(
    store: &Store,
    value: Val,
    picture: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let parsed = IntegerPicture::parse(picture)?;
    parsed.format(store, value, out)
}

mod parse;
pub(crate) use parse::{parse_int_runes, parse_integer};
