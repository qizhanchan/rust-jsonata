//! Formatting of date/time components and complete timestamps.

use crate::integer::{
    IntPrimary, analyse_integer_picture, append_int64_with_format, append_nan_int, int64_buf,
    nan_int_buf, parse_int_runes,
};
use std::sync::OnceLock;

use crate::runes::{append_rune, decode_wtf8};
use crate::smallbuf::RuneBuf;
use crate::{Error, MAX_FORMAT_CHARS};

use super::{
    DTPart, DTSpec, DateParts, NAME_LOWER, NAME_UPPER, date_from_millis, day_name,
    get_fragment_valid, month_name,
};

fn append_ascii_case(out: &mut Vec<u8>, text: &str, upper: bool, lower: bool) {
    for b in text.bytes() {
        let c = if upper && b.is_ascii_lowercase() {
            b - 32
        } else if lower && b.is_ascii_uppercase() {
            b + 32
        } else {
            b
        };
        out.push(c);
    }
}

fn append_rune_buf(out: &mut Vec<u8>, buf: &RuneBuf) {
    for &r in buf.as_slice() {
        append_rune(out, r);
    }
}

pub(crate) fn minutes_format() -> &'static crate::integer::IntFormat {
    static FMT: OnceLock<crate::integer::IntFormat> = OnceLock::new();
    FMT.get_or_init(|| {
        analyse_integer_picture(&[u32::from(b'0'), u32::from(b'0')]).unwrap_or_default()
    })
}

fn format_date_component(
    part: &DTPart,
    dp: &DateParts,
    offset_hours: i64,
    offset_minutes: i64,
    tz_valid: bool,
    out: &mut Vec<u8>,
) -> Result<usize, Error> {
    let comp = part.component;
    let is_fragment = char::from_u32(comp).is_some_and(|c| {
        matches!(
            c,
            'Y' | 'M' | 'D' | 'd' | 'F' | 'W' | 'w' | 'X' | 'x' | 'H' | 'h' | 'm' | 's'
        )
    });
    if is_fragment {
        let (mut val, valid) = get_fragment_valid(dp, comp);
        if comp == u32::from(b'Y') && valid && part.has_n && part.n != -1 {
            let n = part.n;
            if (0..=18).contains(&n) {
                let mut pow = 1i64;
                for _ in 0..n {
                    pow = pow.saturating_mul(10);
                }
                if pow != 0 {
                    val %= pow;
                }
            }
        }
        if part.names_case != 0 {
            let mut name: &str = "";
            if valid {
                if comp == u32::from(b'M') || comp == u32::from(b'x') {
                    name = month_name(val);
                } else if comp == u32::from(b'F') {
                    name = day_name(val);
                } else {
                    return Err(Error::with_value("D3133", vec![comp]));
                }
            } else if comp != u32::from(b'M') && comp != u32::from(b'x') && comp != u32::from(b'F')
            {
                return Err(Error::with_value("D3133", vec![comp]));
            }
            let shown =
                if part.has_width && part.width_has_max && name.len() as i64 > part.width_max {
                    let cut = part.width_max.max(0) as usize;
                    name.get(..cut).unwrap_or("")
                } else {
                    name
                };
            let upper = part.names_case == NAME_UPPER;
            let lower = part.names_case == NAME_LOWER;
            let start = out.len();
            for b in shown.bytes() {
                let c = if upper && b.is_ascii_lowercase() {
                    b - 32
                } else if lower && b.is_ascii_uppercase() {
                    b + 32
                } else {
                    b
                };
                out.push(c);
            }
            return Ok(out.len() - start);
        }
        if !part.has_integer_format {
            return Err(Error::code("D3131"));
        }
        let start = out.len();
        if !valid {
            append_nan_int(&part.int_fmt, out)?;
        } else {
            append_int64_with_format(val, &part.int_fmt, out)?;
        }
        return Ok(out.len() - start);
    }
    if comp == u32::from(b'f') {
        if part.names_case != 0 {
            return Err(Error::with_value("D3133", vec![comp]));
        }
        if !dp.valid {
            if part.has_integer_format {
                let start = out.len();
                append_nan_int(&part.int_fmt, out)?;
                return Ok(out.len() - start);
            }
            return Err(Error::code("D3131"));
        }
        if !part.has_integer_format || part.int_fmt.primary != IntPrimary::Decimal {
            let start = out.len();
            append_int64_with_format(i64::from(dp.ms), &part.int_fmt, out)?;
            return Ok(out.len() - start);
        }
        // Fractional seconds precision is derived from presentation1 without
        // re-analysing the picture on every call.
        let zero_code = part.int_fmt.zero_code;
        let mut digit_count = 0i64;
        let mut optional_count = 0i64;
        for &ch in &part.presentation1 {
            if ch >= zero_code && ch <= zero_code.saturating_add(9) {
                digit_count += 1;
            } else if ch == u32::from(b'#') {
                optional_count += 1;
            }
        }
        let mut min_digits = digit_count;
        let mut max_digits = min_digits + optional_count;
        if part.has_width {
            if part.width_has_min && part.width_min > min_digits {
                min_digits = part.width_min;
            }
            if min_digits > max_digits {
                max_digits = min_digits;
            }
            if part.width_has_max && part.width_max > max_digits {
                max_digits = part.width_max;
            }
        } else if part.presentation1.len() == 1 {
            max_digits = 3;
        }
        let mut frac_digits = RuneBuf::new();
        let ms = dp.ms;
        frac_digits.push(48 + ((ms / 100) % 10) as u32);
        frac_digits.push(48 + ((ms / 10) % 10) as u32);
        frac_digits.push(48 + (ms % 10) as u32);
        while frac_digits.last() == Some(&48) {
            frac_digits.pop();
        }
        if min_digits > frac_digits.len() as i64 {
            let need = (min_digits - frac_digits.len() as i64).max(0);
            if need > MAX_FORMAT_CHARS as i64 {
                return Err(Error::code("D1001"));
            }
            for _ in 0..need {
                frac_digits.push(48);
            }
        }
        if frac_digits.len() as i64 > max_digits {
            let cap = max_digits.max(0) as usize;
            frac_digits.truncate(cap);
        }
        let mut digits = RuneBuf::new();
        for &d in frac_digits.as_slice() {
            if (48..=57).contains(&d) {
                digits.push(zero_code.wrapping_add(d - 48));
            } else {
                digits.push(d);
            }
        }
        let start = out.len();
        let has_extras = part.presentation1.iter().any(|&ch| {
            ch != u32::from(b'#') && !(ch >= zero_code && ch <= zero_code.saturating_add(9))
        });
        if !has_extras {
            append_rune_buf(out, &digits);
        } else {
            let mut digit_strings: Vec<Vec<u32>> =
                digits.as_slice().iter().map(|&d| vec![d]).collect();
            let mut position = 0usize;
            for &ch in &part.presentation1 {
                let is_digit =
                    ch == u32::from(b'#') || (ch >= zero_code && ch <= zero_code.saturating_add(9));
                if is_digit {
                    position += 1;
                } else if position < digit_strings.len()
                    && let Some(ds) = digit_strings.get_mut(position)
                {
                    ds.insert(0, ch);
                }
            }
            for ds in digit_strings {
                for r in ds {
                    append_rune(out, r);
                }
            }
        }
        return Ok(out.len() - start);
    }
    if comp == u32::from(b'Z') || comp == u32::from(b'z') {
        if !part.has_integer_format {
            return Err(Error::code("D3131"));
        }
        let offset = offset_hours
            .saturating_mul(100)
            .saturating_add(offset_minutes);
        let mut body;
        if part.int_fmt.regular {
            body = if tz_valid {
                int64_buf(offset.abs(), &part.int_fmt)?
            } else {
                nan_int_buf(&part.int_fmt)?
            };
        } else {
            let num_digits = part.int_fmt.mandatory_digits;
            if num_digits == 1 || num_digits == 2 {
                body = if tz_valid {
                    int64_buf(offset_hours.abs(), &part.int_fmt)?
                } else {
                    nan_int_buf(&part.int_fmt)?
                };
                let include_minutes = if tz_valid { offset_minutes != 0 } else { true };
                if include_minutes {
                    let mf = minutes_format();
                    let mv = if tz_valid {
                        int64_buf(offset_minutes.abs(), mf)?
                    } else {
                        nan_int_buf(mf)?
                    };
                    body.push(u32::from(b':'));
                    body.extend_from_slice(mv.as_slice());
                }
            } else if num_digits == 3 || num_digits == 4 {
                body = if tz_valid {
                    int64_buf(offset.abs(), &part.int_fmt)?
                } else {
                    nan_int_buf(&part.int_fmt)?
                };
            } else {
                let val: Vec<u32> = num_digits.to_string().bytes().map(u32::from).collect();
                return Err(Error::with_value("D3134", val));
            }
        }
        let start = out.len();
        if tz_valid
            && offset == 0
            && part.has_presentation2
            && part.presentation2 == u32::from(b't')
        {
            out.push(b'Z');
            return Ok(out.len() - start);
        }
        if comp == u32::from(b'z') {
            out.extend_from_slice(b"GMT");
        }
        out.push(if tz_valid && offset < 0 { b'-' } else { b'+' });
        append_rune_buf(out, &body);
        return Ok(out.len() - start);
    }
    if comp == u32::from(b'P') {
        let start = out.len();
        let text = if dp.valid && dp.hour >= 12 {
            "pm"
        } else {
            "am"
        };
        append_ascii_case(out, text, part.names_case == NAME_UPPER, false);
        return Ok(out.len() - start);
    }
    if comp == u32::from(b'C') || comp == u32::from(b'E') {
        let start = out.len();
        out.extend_from_slice(b"ISO");
        return Ok(out.len() - start);
    }
    let start = out.len();
    out.extend_from_slice(b"undefined");
    Ok(out.len() - start)
}

pub(crate) fn format_datetime_with_spec(
    spec: &DTSpec,
    millis: i64,
    timezone: Option<&[u8]>,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let base = out.len();
    let mut offset_hours: i64 = 0;
    let mut offset_minutes: i64 = 0;
    let mut tz_valid = true;
    if let Some(tz) = timezone {
        let mut tr = RuneBuf::new();
        let mut i = 0usize;
        while i < tz.len() {
            let (r, size) = decode_wtf8(tz, i);
            let size = if size == 0 { 1 } else { size };
            tr.push(r);
            i += size;
        }
        match parse_int_runes(tr.as_slice()) {
            None => tz_valid = false,
            Some(offset) => {
                offset_minutes = offset % 100;
                offset_hours = (offset.saturating_sub(offset_minutes)) / 100;
                if !(-1_000_000_000..=1_000_000_000).contains(&offset_hours) {
                    tz_valid = false;
                }
            }
        }
    }
    let dp = if tz_valid {
        let h60 = offset_hours.checked_mul(60);
        let total_min = h60.and_then(|v| v.checked_add(offset_minutes));
        let offset_ms = total_min.and_then(|v| v.checked_mul(60_000));
        let adj = offset_ms.and_then(|v| millis.checked_add(v));
        match adj {
            Some(v) => date_from_millis(v),
            None => DateParts::default(),
        }
    } else {
        DateParts::default()
    };
    let mut rune_count = 0usize;
    for part in &spec.parts {
        let before = out.len();
        let added = if part.is_literal {
            for &r in &part.literal {
                append_rune(out, r);
            }
            part.literal.len()
        } else {
            match format_date_component(part, &dp, offset_hours, offset_minutes, tz_valid, out) {
                Ok(_) => out.len() - before,
                Err(e) => {
                    out.truncate(base);
                    return Err(e);
                }
            }
        };
        rune_count = rune_count.saturating_add(added);
        if rune_count > MAX_FORMAT_CHARS {
            out.truncate(base);
            return Err(Error::code("D1001"));
        }
    }
    Ok(())
}
