//! Date/time parsing (`$parseDateTime`/`$toMillis`): the ISO 8601 default
//! parser and component assembly around the direct matcher.

use std::collections::{BTreeMap, BTreeSet};

use crate::Error;
use crate::datetime::{
    DAY_MILLIS, DTSpec, MAX_MATCH_SIZE, analyse_datetime_picture, date_from_millis,
    format_datetime_with_spec, get_fragment_int, utc_millis_mode,
};
use crate::runes::bytes_to_runes;
use crate::words::word_table;

mod matcher;

use matcher::{MP_NONE, build_m_parts, match_parts, parse_part_value};

fn mask_is_type(mask: i32, t: i32) -> bool {
    (mask & t) == mask && (t & mask) != 0
}

fn bad_iso(text: &[u32]) -> Error {
    Error::with_value("D3110", text.to_vec())
}

fn parse_iso8601_default(text: &[u32]) -> Result<Option<i64>, Error> {
    let n = text.len();
    let is_digit = |c: u32| (u32::from(b'0')..=u32::from(b'9')).contains(&c);
    if n < 4 {
        return Err(bad_iso(text));
    }
    for k in 0..4 {
        if !text.get(k).is_some_and(|&r| is_digit(r)) {
            return Err(bad_iso(text));
        }
    }
    let digit = |i: usize| -> i64 {
        text.get(i)
            .map_or(0, |&r| i64::from(r.saturating_sub(u32::from(b'0'))))
    };
    let year = digit(0) * 1000 + digit(1) * 100 + digit(2) * 10 + digit(3);
    let mut i = 4usize;
    let mut month = 1i64;
    let mut day = 1i64;
    let mut has_month = false;
    let mut has_day = false;
    if i + 3 <= n
        && text.get(i) == Some(&u32::from(b'-'))
        && text
            .get(i + 1)
            .is_some_and(|&r| (u32::from(b'0')..=u32::from(b'1')).contains(&r))
        && text.get(i + 2).is_some_and(|&r| is_digit(r))
    {
        month = digit(i + 1) * 10 + digit(i + 2);
        has_month = true;
        i += 3;
    }
    if i + 3 <= n
        && text.get(i) == Some(&u32::from(b'-'))
        && text
            .get(i + 1)
            .is_some_and(|&r| (u32::from(b'0')..=u32::from(b'3')).contains(&r))
        && text.get(i + 2).is_some_and(|&r| is_digit(r))
    {
        day = digit(i + 1) * 10 + digit(i + 2);
        has_day = true;
        i += 3;
    }
    let mut hour = 0i64;
    let mut minute = 0i64;
    let mut second = 0i64;
    let mut has_time = false;
    if i < n && text.get(i) == Some(&u32::from(b'T')) {
        if i + 9 > n {
            return Err(bad_iso(text));
        }
        let d = |k: usize| text.get(k).copied().unwrap_or(0);
        if !is_digit(d(i + 1))
            || !is_digit(d(i + 2))
            || d(i + 1) > u32::from(b'2')
            || d(i + 3) != u32::from(b':')
            || !is_digit(d(i + 4))
            || !is_digit(d(i + 5))
            || d(i + 4) > u32::from(b'5')
            || d(i + 6) != u32::from(b':')
            || !is_digit(d(i + 7))
            || !is_digit(d(i + 8))
            || d(i + 7) > u32::from(b'5')
        {
            return Err(bad_iso(text));
        }
        hour = digit(i + 1) * 10 + digit(i + 2);
        minute = digit(i + 4) * 10 + digit(i + 5);
        second = digit(i + 7) * 10 + digit(i + 8);
        has_time = true;
        i += 9;
    }
    let mut millis = 0i64;
    let mut has_fraction = false;
    let mut frac_non_zero = false;
    if i < n && text.get(i) == Some(&u32::from(b'.')) {
        i += 1;
        let mut digits = 0usize;
        while i < n && text.get(i).is_some_and(|&r| is_digit(r)) {
            let r = text.get(i).copied().unwrap_or(0);
            if digits < 3 {
                millis = millis * 10 + i64::from(r - u32::from(b'0'));
            }
            if r != u32::from(b'0') {
                frac_non_zero = true;
            }
            digits += 1;
            i += 1;
        }
        if digits == 0 {
            return Err(bad_iso(text));
        }
        while digits < 3 {
            millis *= 10;
            digits += 1;
        }
        has_fraction = true;
    }
    let mut offset_min = 0i64;
    let mut has_offset = false;
    let mut offset_hour = 0i64;
    if i < n {
        let c = text.get(i).copied().unwrap_or(0);
        if c == u32::from(b'Z') {
            i += 1;
        } else if c == u32::from(b'+') || c == u32::from(b'-') {
            let neg = c == u32::from(b'-');
            i += 1;
            if i + 2 > n {
                return Err(bad_iso(text));
            }
            let d0 = text.get(i).copied().unwrap_or(0);
            let d1 = text.get(i + 1).copied().unwrap_or(0);
            if !is_digit(d0) || d0 > u32::from(b'2') || !is_digit(d1) {
                return Err(bad_iso(text));
            }
            offset_hour = i64::from(d0 - u32::from(b'0')) * 10 + i64::from(d1 - u32::from(b'0'));
            i += 2;
            if i < n && text.get(i) == Some(&u32::from(b':')) {
                i += 1;
            }
            if i + 2 > n {
                return Err(bad_iso(text));
            }
            let m0 = text.get(i).copied().unwrap_or(0);
            let m1 = text.get(i + 1).copied().unwrap_or(0);
            if !is_digit(m0) || m0 > u32::from(b'5') || !is_digit(m1) {
                return Err(bad_iso(text));
            }
            let om = i64::from(m0 - u32::from(b'0')) * 10 + i64::from(m1 - u32::from(b'0'));
            i += 2;
            offset_min = offset_hour * 60 + om;
            if neg {
                offset_min = -offset_min;
            }
            has_offset = true;
        } else {
            return Err(bad_iso(text));
        }
    }
    if i != n {
        return Err(bad_iso(text));
    }
    if has_month && !(1..=12).contains(&month) {
        return Err(bad_iso(text));
    }
    if has_day {
        if !has_month {
            return Err(bad_iso(text));
        }
        if !(1..=31).contains(&day) {
            return Err(bad_iso(text));
        }
    }
    if has_time {
        if hour > 24 || (hour == 24 && (minute != 0 || second != 0 || millis != 0 || frac_non_zero))
        {
            return Err(bad_iso(text));
        }
    } else if has_fraction && (has_month || has_day) {
        return Err(bad_iso(text));
    }
    if has_offset {
        if !has_time {
            return Err(bad_iso(text));
        }
        if offset_hour > 23 {
            return Err(bad_iso(text));
        }
    }
    let Some(ms) = utc_millis_mode(year, month - 1, day, hour, minute, second, millis, false)
    else {
        return Err(bad_iso(text));
    };
    let Some(ms) = ms.checked_sub(offset_min * 60_000) else {
        return Err(bad_iso(text));
    };
    Ok(Some(ms))
}

/// Parses a timestamp using an optional picture.
/// A parsed date/time picture (or the default ISO 8601 format), reusable
/// across formatting and parsing calls.
#[derive(Clone)]
pub struct DateTimePicture {
    spec: DTSpec,
    min_length: usize,
    part_count: usize,
    iso_default: bool,
    mparts: Result<Vec<matcher::MPart>, Error>,
}

impl DateTimePicture {
    /// Analyses a date/time picture. `None` selects the ISO 8601 default.
    pub fn parse(picture: Option<&[u8]>) -> Result<Self, Error> {
        let pic_runes = match picture {
            Some(pic) => bytes_to_runes(pic),
            None => bytes_to_runes(b"[Y0001]-[M01]-[D01]T[H01]:[m01]:[s01].[f001][Z01:01t]"),
        };
        let (spec, _) = analyse_datetime_picture(&pic_runes, 0, false)?;
        let _ = crate::datetime::minutes_format();
        let min_length: usize = spec
            .parts
            .iter()
            .map(|p| if p.is_literal { p.literal.len() } else { 1 })
            .sum();
        let part_count = spec.parts.len();
        let mparts = build_m_parts(&spec);
        Ok(DateTimePicture {
            spec,
            min_length,
            part_count,
            iso_default: picture.is_none(),
            mparts,
        })
    }

    /// Formats `millis` according to this picture, appending to `out`.
    pub fn format(
        &self,
        millis: i64,
        timezone: Option<&[u8]>,
        out: &mut Vec<u8>,
    ) -> Result<(), Error> {
        format_datetime_with_spec(&self.spec, millis, timezone, out)
    }

    /// Parses `text` according to this picture.
    pub fn parse_text(&self, text: &[u8], now_millis: i64) -> Result<Option<i64>, Error> {
        let text_runes = bytes_to_runes(text);
        if self.iso_default {
            return parse_iso8601_default(&text_runes);
        }
        if self.min_length as i64 > text_runes.len() as i64 {
            return Ok(None);
        }
        let product = (self.part_count as i64).saturating_mul(text_runes.len() as i64 + 1);
        if product > MAX_MATCH_SIZE {
            return Ok(None);
        }
        let mparts = match &self.mparts {
            Ok(v) => v,
            Err(e) => return Err(e.clone()),
        };
        let wt = word_table();
        let Some(spans) = match_parts(mparts, wt, &text_runes) else {
            return Ok(None);
        };
        let mut components: BTreeMap<u32, i64> = BTreeMap::new();
        let mut nan_comps: BTreeSet<u32> = BTreeSet::new();
        let mut comp_keys: BTreeSet<u32> = BTreeSet::new();
        for (i, mp) in mparts.iter().enumerate() {
            if mp.parse_kind == MP_NONE {
                continue;
            }
            let Some(sp) = spans.get(i) else { continue };
            if sp.start > sp.end || sp.end > text_runes.len() {
                continue;
            }
            let value = text_runes.get(sp.start..sp.end).unwrap_or(&[]);
            let (val, status) = parse_part_value(mp, value);
            comp_keys.insert(mp.component);
            if status == 1 {
                components.insert(mp.component, val);
            } else if status == 2 {
                nan_comps.insert(mp.component);
                components.remove(&mp.component);
            } else {
                components.remove(&mp.component);
            }
        }
        if comp_keys.is_empty() {
            return Ok(None);
        }
        let date_order = [
            u32::from(b'Y'),
            u32::from(b'X'),
            u32::from(b'M'),
            u32::from(b'x'),
            u32::from(b'W'),
            u32::from(b'w'),
            u32::from(b'd'),
            u32::from(b'D'),
        ];
        let mut mask = 0i32;
        for &c in &date_order {
            mask <<= 1;
            if let Some(&v) = components.get(&c)
                && v != 0
                && !nan_comps.contains(&c)
            {
                mask += 1;
            }
        }
        let dm_a = 161;
        let dm_b = 130;
        let dm_c = 84;
        let dm_d = 72;
        let date_a = mask_is_type(mask, dm_a);
        let date_b = !date_a && mask_is_type(mask, dm_b);
        let date_c = mask_is_type(mask, dm_c);
        let date_d = !date_c && mask_is_type(mask, dm_d);
        mask = 0;
        let time_order = [
            u32::from(b'P'),
            u32::from(b'H'),
            u32::from(b'h'),
            u32::from(b'm'),
            u32::from(b's'),
            u32::from(b'f'),
        ];
        for &c in &time_order {
            mask <<= 1;
            if let Some(&v) = components.get(&c)
                && v != 0
                && !nan_comps.contains(&c)
            {
                mask += 1;
            }
        }
        let tm_a = 23;
        let tm_b = 47;
        let time_a = mask_is_type(mask, tm_a);
        let time_b = !time_a && mask_is_type(mask, tm_b);

        let mut comps: Vec<u32> = Vec::new();
        let date_comps: &[u8] = if date_b {
            b"Yd"
        } else if date_c {
            b"XxwF"
        } else if date_d {
            b"XWF"
        } else {
            b"YMD"
        };
        comps.extend(date_comps.iter().map(|&b| u32::from(b)));
        let time_comps: &[u8] = if time_b { b"Phmsf" } else { b"Hmsf" };
        comps.extend(time_comps.iter().map(|&b| u32::from(b)));
        let mut now_date = date_from_millis(now_millis);
        if !now_date.valid {
            now_date = date_from_millis(0);
        }
        let mut start_specified = false;
        let mut end_specified = false;
        for &part in &comps {
            let present = components.contains_key(&part) || nan_comps.contains(&part);
            if !present {
                if start_specified {
                    let dv = if part == u32::from(b'M')
                        || part == u32::from(b'D')
                        || part == u32::from(b'd')
                    {
                        1
                    } else {
                        0
                    };
                    components.insert(part, dv);
                    end_specified = true;
                } else if part == u32::from(b'P') {
                    components.insert(part, 0);
                } else {
                    components.insert(part, get_fragment_int(&now_date, part));
                }
            } else {
                start_specified = true;
                if end_specified {
                    return Err(Error::code("D3136"));
                }
            }
        }
        let nan_y = nan_comps.contains(&u32::from(b'Y'));
        let nan_m = nan_comps.contains(&u32::from(b'M'));
        let nan_d = nan_comps.contains(&u32::from(b'D'));
        let nan_h_cap = nan_comps.contains(&u32::from(b'H'));
        let nan_h = nan_comps.contains(&u32::from(b'h'));
        let nan_mn = nan_comps.contains(&u32::from(b'm'));
        let nan_s = nan_comps.contains(&u32::from(b's'));
        let nan_f = nan_comps.contains(&u32::from(b'f'));
        let nan_doy = nan_comps.contains(&u32::from(b'd'));
        let mut month = components.get(&u32::from(b'M')).copied().unwrap_or(0);
        if !nan_m && month > 0 {
            month -= 1;
        } else {
            month = 0;
        }
        let year = components.get(&u32::from(b'Y')).copied().unwrap_or(0);
        let mut day = components.get(&u32::from(b'D')).copied().unwrap_or(0);
        if date_b {
            if nan_y || nan_doy {
                return Ok(None);
            }
            let Some(first_jan) = crate::datetime::utc_millis(year, 0, 1, 0, 0, 0, 0) else {
                return Ok(None);
            };
            let doy = components.get(&u32::from(b'd')).copied().unwrap_or(0);
            let Some(d_offset) = doy.checked_sub(1).and_then(|v| v.checked_mul(DAY_MILLIS)) else {
                return Ok(None);
            };
            let Some(derived_ms) = first_jan.checked_add(d_offset) else {
                return Ok(None);
            };
            let dd = date_from_millis(derived_ms);
            if !dd.valid {
                return Ok(None);
            }
            month = i64::from(dd.month - 1);
            day = i64::from(dd.day);
        } else if nan_y || nan_d {
            return Ok(None);
        }
        if date_c || date_d {
            return Err(Error::code("D3136"));
        }
        if nan_mn || nan_s || nan_f {
            return Ok(None);
        }
        let mut hour = components.get(&u32::from(b'H')).copied().unwrap_or(0);
        if time_b {
            if nan_h {
                return Ok(None);
            }
            let h = components.get(&u32::from(b'h')).copied().unwrap_or(0);
            hour = if h == 12 { 0 } else { h };
            if let Some(&pv) = components.get(&u32::from(b'P'))
                && !nan_comps.contains(&u32::from(b'P'))
                && pv == 1
            {
                let Some(next) = hour.checked_add(12) else {
                    return Ok(None);
                };
                hour = next;
            }
        } else if nan_h_cap {
            return Ok(None);
        }
        let minute = components.get(&u32::from(b'm')).copied().unwrap_or(0);
        let second = components.get(&u32::from(b's')).copied().unwrap_or(0);
        let milli = components.get(&u32::from(b'f')).copied().unwrap_or(0);
        let Some(ms) = crate::datetime::utc_millis(year, month, day, hour, minute, second, milli)
        else {
            return Ok(None);
        };
        let mut tz = 0i64;
        if let Some(&zv) = components.get(&u32::from(b'Z'))
            && !nan_comps.contains(&u32::from(b'Z'))
            && zv != 0
        {
            tz = zv;
        } else if let Some(&zv) = components.get(&u32::from(b'z'))
            && !nan_comps.contains(&u32::from(b'z'))
            && zv != 0
        {
            tz = zv;
        }
        let ms = if tz != 0 {
            let Some(off) = tz.checked_mul(60_000) else {
                return Ok(None);
            };
            let Some(ms2) = ms.checked_sub(off) else {
                return Ok(None);
            };
            ms2
        } else {
            ms
        };
        Ok(Some(ms))
    }
}
