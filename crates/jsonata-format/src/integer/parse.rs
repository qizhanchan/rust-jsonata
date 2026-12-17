//! Parsing side of integer pictures.

use jsonata_value::{Store, Val};

use crate::Error;
use crate::runes::{bytes_to_runes, is_js_space};
use crate::words::words_to_number;

use super::{
    IntCase, IntFormat, IntPrimary, analyse_integer_picture, letters_to_decimal, roman_to_decimal,
};

fn parse_js_int_with_store(store: &mut Store, rs: &[u32]) -> Result<Val, Error> {
    let mut i = 0usize;
    while i < rs.len() && rs.get(i).is_some_and(|&r| is_js_space(r)) {
        i += 1;
    }
    let mut neg = false;
    if let Some(&r) = rs.get(i)
        && (r == u32::from(b'+') || r == u32::from(b'-'))
    {
        neg = r == u32::from(b'-');
        i += 1;
    }
    let mut digits: Vec<u8> = Vec::new();
    while let Some(&r) = rs.get(i) {
        if (u32::from(b'0')..=u32::from(b'9')).contains(&r) {
            digits.push((r - u32::from(b'0')) as u8 + b'0');
            i += 1;
        } else {
            break;
        }
    }
    if digits.is_empty() {
        return Ok(Val::Num(f64::NAN));
    }
    let first = digits.iter().position(|&c| c != b'0');
    let sig: Vec<u8> = match first {
        Some(j) => digits.get(j..).unwrap_or(&[]).to_vec(),
        None => vec![b'0'],
    };
    let is_zero = sig.len() == 1 && sig.first() == Some(&b'0');
    let mut text = Vec::with_capacity(sig.len() + 1);
    if neg && !is_zero {
        text.push(b'-');
    }
    text.extend_from_slice(&sig);
    if let Ok(s) = std::str::from_utf8(&text)
        && let Ok(v) = s.parse::<i64>()
    {
        return Ok(Val::Int(v));
    }
    let handle = store.put_bytes(&text).map_err(Error::from_value_error)?;
    Ok(Val::Big(handle))
}

/// Parses decimal digits and skips JavaScript whitespace/sign, optionally
/// hex, clamping overflow to the `i64` range.
pub(crate) fn parse_int_runes(rs: &[u32]) -> Option<i64> {
    fn is_hex(r: u32) -> bool {
        (u32::from(b'0')..=u32::from(b'9')).contains(&r)
            || (u32::from(b'a')..=u32::from(b'f')).contains(&r)
            || (u32::from(b'A')..=u32::from(b'F')).contains(&r)
    }
    fn hex_val(r: u32) -> i64 {
        if (u32::from(b'0')..=u32::from(b'9')).contains(&r) {
            i64::from(r - u32::from(b'0'))
        } else if (u32::from(b'a')..=u32::from(b'f')).contains(&r) {
            i64::from(r - u32::from(b'a')) + 10
        } else {
            i64::from(r - u32::from(b'A')) + 10
        }
    }
    let mut i = 0usize;
    while i < rs.len() && rs.get(i).is_some_and(|&r| is_js_space(r)) {
        i += 1;
    }
    let mut neg = false;
    if let Some(&r) = rs.get(i)
        && (r == u32::from(b'+') || r == u32::from(b'-'))
    {
        neg = r == u32::from(b'-');
        i += 1;
    }
    let start = i;
    let mut v: i64 = 0;
    let mut overflow = false;
    let is_hex_prefix = i + 2 < rs.len()
        && rs.get(i) == Some(&u32::from(b'0'))
        && matches!(rs.get(i + 1), Some(&r) if r == u32::from(b'x') || r == u32::from(b'X'))
        && rs.get(i + 2).is_some_and(|&r| is_hex(r));
    if is_hex_prefix {
        i += 2;
        while i < rs.len() {
            let Some(&r) = rs.get(i) else { break };
            if !is_hex(r) {
                break;
            }
            let d = hex_val(r);
            if v > (i64::MAX - d) / 16 {
                overflow = true;
            } else {
                v = v * 16 + d;
            }
            i += 1;
        }
    } else {
        while i < rs.len() {
            let Some(&r) = rs.get(i) else { break };
            if !(u32::from(b'0')..=u32::from(b'9')).contains(&r) {
                break;
            }
            let d = i64::from(r - u32::from(b'0'));
            if v > (i64::MAX - d) / 10 {
                overflow = true;
            } else {
                v = v * 10 + d;
            }
            i += 1;
        }
    }
    if i == start {
        return None;
    }
    if overflow {
        return Some(if neg { i64::MIN } else { i64::MAX });
    }
    Some(if neg { -v } else { v })
}

fn remove_grouping_runes(digits: &[u32], f: &IntFormat) -> Vec<u32> {
    let mut seps: Vec<u32> = Vec::new();
    if f.regular {
        seps.push(f.group_char);
    } else {
        let mut seen = std::collections::HashSet::new();
        for g in &f.groups {
            if seen.insert(g.character) {
                seps.push(g.character);
            }
        }
    }
    if seps.is_empty() {
        return digits.to_vec();
    }
    if seps.len() <= 8 {
        digits
            .iter()
            .copied()
            .filter(|r| !seps.contains(r))
            .collect()
    } else {
        let set: std::collections::HashSet<u32> = seps.into_iter().collect();
        digits
            .iter()
            .copied()
            .filter(|r| !set.contains(r))
            .collect()
    }
}

/// Maps digits of `zero_code`'s family to ASCII digits and leaves the rest.
pub(crate) fn to_ascii_digits_runes(rs: &[u32], zero_code: u32) -> Vec<u32> {
    rs.iter()
        .map(|&r| {
            if r >= zero_code && r <= zero_code.saturating_add(9) {
                wrap_digit(r - zero_code)
            } else {
                r
            }
        })
        .collect()
}

fn wrap_digit(offset: u32) -> u32 {
    u32::from(b'0').wrapping_add(offset)
}

/// Parses an integer according to an XPath integer picture.
pub(crate) fn parse_integer(store: &mut Store, text: &[u8], picture: &[u8]) -> Result<Val, Error> {
    let pic = bytes_to_runes(picture);
    let f = analyse_integer_picture(&pic)?;
    parse_integer_with_format(store, text, &f)
}

pub(super) fn parse_integer_with_format(
    store: &mut Store,
    text: &[u8],
    f: &IntFormat,
) -> Result<Val, Error> {
    let val_runes = bytes_to_runes(text);
    match f.primary {
        IntPrimary::Sequence => Err(Error::with_value("D3130", f.token.clone())),
        IntPrimary::Letters => {
            let a_char = if f.tcase == IntCase::Upper {
                u32::from(b'A')
            } else {
                u32::from(b'a')
            };
            let d = letters_to_decimal(&val_runes, a_char);
            Ok(jsonata_value::from_f64(d))
        }
        IntPrimary::Roman => {
            let d = roman_to_decimal(&val_runes, f.tcase != IntCase::Upper);
            Ok(jsonata_value::from_f64(d))
        }
        IntPrimary::Words => {
            let lower = canonicalize_lower(&val_runes);
            let d = words_to_number(&lower);
            Ok(jsonata_value::from_f64(d))
        }
        IntPrimary::Decimal => {
            let digits: &[u32] = if f.ordinal {
                let len = val_runes.len();
                if len >= 2 {
                    val_runes.get(..len - 2).unwrap_or(&[])
                } else {
                    &[]
                }
            } else {
                &val_runes
            };
            let removed = remove_grouping_runes(digits, f);
            let ascii = if f.zero_code != u32::from(b'0') {
                to_ascii_digits_runes(&removed, f.zero_code)
            } else {
                removed
            };
            parse_js_int_with_store(store, &ascii)
        }
    }
}

fn canonicalize_lower(rs: &[u32]) -> Vec<u32> {
    rs.iter()
        .map(|&r| {
            if (u32::from(b'A')..=u32::from(b'Z')).contains(&r) {
                r + 32
            } else {
                r
            }
        })
        .collect()
}
