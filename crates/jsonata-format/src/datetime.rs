//! Date/time picture analysis and formatting (`$formatDateTime`/`$fromMillis`).

use crate::Error;
use crate::integer::{IntFormat, IntPrimary, analyse_integer_picture, parse_int_runes};
use crate::runes::{index_rune, index_rune_from, is_js_space, sub_clamped};

pub(crate) const NAME_LOWER: u8 = 1;
pub(crate) const NAME_UPPER: u8 = 2;
pub(crate) const NAME_TITLE: u8 = 3;
pub(crate) const DAY_MILLIS: i64 = 86_400_000;
const WEEK_MILLIS: i64 = 604_800_000;
pub(crate) const MAX_DATE_ABS: i64 = 8_640_000_000_000_000;
pub(crate) const MAX_WIDTH_MODIFIER: i64 = 100;
pub(crate) const MAX_MATCH_SIZE: i64 = 1_000_000;

/// Broken-down UTC date/time.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DateParts {
    pub(crate) millis: i64,
    pub(crate) year: i64,
    pub(crate) month: i32,
    pub(crate) day: i32,
    pub(crate) weekday: i32,
    pub(crate) hour: i32,
    pub(crate) minute: i32,
    pub(crate) second: i32,
    pub(crate) ms: i32,
    pub(crate) valid: bool,
}

pub(crate) fn floor_div64(a: i64, b: i64) -> i64 {
    let q = a / b;
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

pub(crate) fn days_from_civil(y: i64, m: i32, d: i32) -> i64 {
    let yy = if m <= 2 { y - 1 } else { y };
    let era = floor_div64(yy, 400);
    let yoe = yy - era * 400;
    let mp = if m > 2 {
        i64::from(m) - 3
    } else {
        i64::from(m) + 9
    };
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn civil_from_days(z: i64) -> (i64, i32, i32) {
    let zz = z + 719_468;
    let era = floor_div64(zz, 146_097);
    let doe = zz - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as i32;
    let m = if mp < 10 {
        (mp + 3) as i32
    } else {
        (mp - 9) as i32
    };
    if m <= 2 {
        y += 1;
    }
    (y, m, d)
}

pub(crate) fn weekday_from_days(days: i64) -> i32 {
    let mut w = (days + 4) % 7;
    if w < 0 {
        w += 7;
    }
    w as i32
}

/// Breaks JavaScript milliseconds into calendar fields.
pub(crate) fn date_from_millis(ms: i64) -> DateParts {
    let mut dp = DateParts {
        millis: ms,
        ..DateParts::default()
    };
    if !(-MAX_DATE_ABS..=MAX_DATE_ABS).contains(&ms) {
        return dp;
    }
    let days = floor_div64(ms, DAY_MILLIS);
    let tod = ms - days * DAY_MILLIS;
    let (y, m, d) = civil_from_days(days);
    dp.year = y;
    dp.month = m;
    dp.day = d;
    dp.weekday = weekday_from_days(days);
    dp.hour = (tod / 3_600_000) as i32;
    let rem = tod % 3_600_000;
    dp.minute = (rem / 60_000) as i32;
    let rem = rem % 60_000;
    dp.second = (rem / 1000) as i32;
    dp.ms = (rem % 1000) as i32;
    dp.valid = true;
    dp
}

/// Implements JavaScript `Date.UTC`/`MakeDate` normalization, clipped to the
/// JavaScript time-value range.
#[allow(clippy::too_many_arguments)]
pub(crate) fn utc_millis_mode(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    ms: i64,
    map_two_digit: bool,
) -> Option<i64> {
    let mut year = year;
    if map_two_digit && (0..=99).contains(&year) {
        year += 1900;
    }
    if !(-100_000_000..=100_000_000).contains(&year) {
        return None;
    }
    let total_months = year.checked_mul(12)?.checked_add(month)?;
    let y = floor_div64(total_months, 12);
    let m0 = total_months - y * 12;
    if !(-100_000_000..=100_000_000).contains(&y) {
        return None;
    }
    let base_days = days_from_civil(y, m0 as i32 + 1, 1);
    let base_days = base_days.checked_add(day.checked_sub(1)?)?;
    let day_ms = base_days.checked_mul(DAY_MILLIS)?;
    let t1 = hour.checked_mul(3_600_000)?;
    let t2 = minute.checked_mul(60_000)?;
    let t3 = second.checked_mul(1000)?;
    let t = t1.checked_add(t2)?.checked_add(t3)?.checked_add(ms)?;
    let res = day_ms.checked_add(t)?;
    if !(-MAX_DATE_ABS..=MAX_DATE_ABS).contains(&res) {
        return None;
    }
    Some(res)
}

pub(crate) fn utc_millis(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    ms: i64,
) -> Option<i64> {
    utc_millis_mode(year, month, day, hour, minute, second, ms, true)
}

// ---- Picture analysis ----

/// One component or literal of a date/time picture.
#[derive(Clone, Default)]
pub(crate) struct DTPart {
    pub(crate) is_literal: bool,
    pub(crate) literal: Vec<u32>,
    pub(crate) component: u32,
    pub(crate) has_component: bool,
    pub(crate) presentation1: Vec<u32>,
    pub(crate) has_presentation1: bool,
    pub(crate) presentation2: u32,
    pub(crate) has_presentation2: bool,
    pub(crate) ordinal: bool,
    pub(crate) names_case: u8,
    pub(crate) has_integer_format: bool,
    pub(crate) int_fmt: IntFormat,
    pub(crate) has_width: bool,
    pub(crate) width_has_min: bool,
    pub(crate) width_min: i64,
    pub(crate) width_has_max: bool,
    pub(crate) width_max: i64,
    pub(crate) n: i64,
    pub(crate) has_n: bool,
}

/// Analysed date/time picture.
#[derive(Clone, Default)]
pub(crate) struct DTSpec {
    pub(crate) parts: Vec<DTPart>,
}

fn default_presentation(c: u32) -> Option<Vec<u32>> {
    let s: &str = match char::from_u32(c) {
        Some('Y' | 'M' | 'D' | 'd' | 'W' | 'w' | 'X' | 'x' | 'H' | 'h' | 'f') => "1",
        Some('F' | 'P' | 'C' | 'E') => "n",
        Some('m' | 's') => "01",
        Some('Z' | 'z') => "01:01",
        _ => return None,
    };
    Some(s.bytes().map(u32::from).collect())
}

pub(crate) fn runes_equal_str(s: &[u32], lit: &str) -> bool {
    s.len() == lit.len() && s.iter().zip(lit.bytes()).all(|(&r, b)| r == u32::from(b))
}

fn parse_width_runes(wm: &[u32], present: bool) -> Result<(i64, bool), Error> {
    if !present || runes_equal_str(wm, "*") {
        return Ok((0, false));
    }
    let Some(v) = parse_int_runes(wm) else {
        return Ok((0, false));
    };
    if v > MAX_WIDTH_MODIFIER || v > 2_000_000_000 {
        return Err(Error::with_value("D3142", wm.to_vec()));
    }
    Ok((v, true))
}

fn replace_double_brackets(rs: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(rs.len());
    let mut i = 0usize;
    while let Some(&r) = rs.get(i) {
        if r == u32::from(b']') && rs.get(i + 1) == Some(&u32::from(b']')) {
            out.push(u32::from(b']'));
            i += 2;
        } else {
            out.push(r);
            i += 1;
        }
    }
    out
}

fn add_date_literal(spec: &mut DTSpec, picture: &[u32], start: usize, end: usize) -> usize {
    if end <= start {
        return 0;
    }
    let lit = replace_double_brackets(picture.get(start..end).unwrap_or(&[]));
    let n = lit.len();
    spec.parts.push(DTPart {
        is_literal: true,
        literal: lit,
        ..DTPart::default()
    });
    n
}

fn date_cannot_match(min_length: i64, part_count: usize, max_length: usize, has_max: bool) -> bool {
    if !has_max {
        return false;
    }
    if min_length > max_length as i64 {
        return true;
    }
    let product = (part_count as i64).saturating_mul(max_length as i64 + 1);
    product > MAX_MATCH_SIZE
}

/// Analyses a date/time picture string.
///
/// Returns `(spec, cannot_match)`; when `cannot_match` is true the picture
/// cannot possibly match a text of `max_length` code points.
pub(crate) fn analyse_datetime_picture(
    picture: &[u32],
    max_length: usize,
    has_max_length: bool,
) -> Result<(DTSpec, bool), Error> {
    let mut spec = DTSpec::default();
    let mut min_length: i64 = 0;
    let mut start = 0usize;
    let mut pos = 0usize;
    while let Some(&ch) = picture.get(pos) {
        if ch == u32::from(b'[') {
            if picture.get(pos + 1) == Some(&u32::from(b'[')) {
                min_length += add_date_literal(&mut spec, picture, start, pos) as i64;
                spec.parts.push(DTPart {
                    is_literal: true,
                    literal: vec![u32::from(b'[')],
                    ..DTPart::default()
                });
                min_length += 1;
                pos += 2;
                start = pos;
                continue;
            }
            min_length += add_date_literal(&mut spec, picture, start, pos) as i64;
            start = pos;
            let Some(close_idx) = index_rune_from(picture, u32::from(b']'), start) else {
                return Err(Error::code("D3135"));
            };
            let raw_marker = picture.get(start + 1..close_idx).unwrap_or(&[]);
            let marker: Vec<u32> = raw_marker
                .iter()
                .copied()
                .filter(|&r| !is_js_space(r))
                .collect();
            let mut def = DTPart::default();
            if let Some(&first) = marker.first() {
                def.has_component = true;
                def.component = first;
            }
            let comma = marker.iter().rposition(|&r| r == u32::from(b','));
            let pres_mod: Vec<u32>;
            if let Some(comma_idx) = comma {
                let width_mod = marker.get(comma_idx + 1..).unwrap_or(&[]);
                let dash = index_rune(width_mod, u32::from(b'-'));
                let (min_slice, max_slice, has_max_part): (&[u32], &[u32], bool) =
                    if let Some(dash_idx) = dash {
                        let ms = marker.get(comma_idx + 1..).unwrap_or(&[]);
                        let min_end = (comma_idx + 1 + dash_idx).min(marker.len());
                        (
                            marker.get(comma_idx + 1..min_end).unwrap_or(&[]),
                            ms.get(dash_idx + 1..).unwrap_or(&[]),
                            true,
                        )
                    } else {
                        (marker.get(comma_idx + 1..).unwrap_or(&[]), &[], false)
                    };
                let (min_v, min_ok) = parse_width_runes(min_slice, true)?;
                let (max_v, max_ok) = if has_max_part {
                    parse_width_runes(max_slice, true)?
                } else {
                    (0, false)
                };
                def.has_width = true;
                def.width_has_min = min_ok;
                def.width_min = min_v;
                def.width_has_max = max_ok;
                def.width_max = max_v;
                pres_mod = sub_clamped(&marker, 1, comma_idx as i64).to_vec();
            } else {
                pres_mod = sub_clamped(&marker, 1, marker.len() as i64).to_vec();
            }
            match pres_mod.len() {
                0 => {
                    if def.has_component
                        && let Some(dp) = default_presentation(def.component)
                    {
                        def.presentation1 = dp;
                        def.has_presentation1 = true;
                    }
                }
                1 => {
                    def.presentation1 = pres_mod;
                    def.has_presentation1 = true;
                }
                _ => {
                    let last_char = pres_mod.last().copied().unwrap_or(0);
                    if matches!(char::from_u32(last_char), Some('a' | 't' | 'c' | 'o')) {
                        def.has_presentation2 = true;
                        def.presentation2 = last_char;
                        if last_char == u32::from(b'o') {
                            def.ordinal = true;
                        }
                        def.presentation1 =
                            pres_mod.get(..pres_mod.len() - 1).unwrap_or(&[]).to_vec();
                        def.has_presentation1 = true;
                    } else {
                        def.presentation1 = pres_mod;
                        def.has_presentation1 = true;
                    }
                }
            }
            if !def.has_presentation1 {
                let val = if def.has_component {
                    vec![def.component]
                } else {
                    Vec::new()
                };
                return Err(Error::with_value("D3132", val));
            }
            let p1_first = def.presentation1.first().copied().unwrap_or(0);
            if p1_first == u32::from(b'n') {
                def.names_case = NAME_LOWER;
            } else if p1_first == u32::from(b'N') {
                if def.presentation1.get(1) == Some(&u32::from(b'n')) {
                    def.names_case = NAME_TITLE;
                } else {
                    def.names_case = NAME_UPPER;
                }
            } else if def.has_component
                && char::from_u32(def.component).is_some_and(|c| {
                    matches!(
                        c,
                        'Y' | 'M'
                            | 'D'
                            | 'd'
                            | 'F'
                            | 'W'
                            | 'w'
                            | 'X'
                            | 'x'
                            | 'H'
                            | 'h'
                            | 'm'
                            | 's'
                            | 'f'
                    )
                })
            {
                let mut integer_pattern = def.presentation1.clone();
                if def.has_presentation2 {
                    integer_pattern.push(u32::from(b';'));
                    integer_pattern.push(def.presentation2);
                }
                let mut ifmt = analyse_integer_picture(&integer_pattern)?;
                def.has_integer_format = true;
                if def.has_width
                    && def.width_has_min
                    && ifmt.primary == IntPrimary::Decimal
                    && ifmt.mandatory_digits < def.width_min
                {
                    ifmt.mandatory_digits = def.width_min;
                }
                if def.component == u32::from(b'Y') {
                    def.has_n = true;
                    def.n = -1;
                    if def.has_width && def.width_has_max {
                        def.n = def.width_max;
                        ifmt.mandatory_digits = def.n;
                    } else if ifmt.primary == IntPrimary::Decimal {
                        let w = ifmt.mandatory_digits + ifmt.optional_digits;
                        if w >= 2 {
                            def.n = w;
                        }
                    }
                }
                if let Some(prev) = spec.parts.last_mut()
                    && !prev.is_literal
                    && prev.has_integer_format
                    && (ifmt.primary == IntPrimary::Decimal || def.component == u32::from(b'f'))
                {
                    prev.int_fmt.parse_width = prev.int_fmt.mandatory_digits;
                }
                def.int_fmt = ifmt;
            }
            if def.has_component
                && (def.component == u32::from(b'Z') || def.component == u32::from(b'z'))
            {
                let ifmt = analyse_integer_picture(&def.presentation1)?;
                def.has_integer_format = true;
                def.int_fmt = ifmt;
            }
            spec.parts.push(def);
            min_length += 1;
            start = close_idx + 1;
            pos = start;
            continue;
        }
        pos += 1;
    }
    min_length += add_date_literal(&mut spec, picture, start, picture.len()) as i64;
    if date_cannot_match(min_length, spec.parts.len(), max_length, has_max_length) {
        return Ok((DTSpec::default(), true));
    }
    Ok((spec, false))
}

pub(crate) struct FracFormat {
    pub(crate) min_digits: i64,
    pub(crate) max_digits: i64,
}

pub(crate) fn fractional_seconds_format(part: &DTPart) -> Result<FracFormat, Error> {
    let picture = &part.presentation1;
    let mut pat = part.presentation1.clone();
    pat.push(u32::from(b';'));
    let fmtp = analyse_integer_picture(&pat)?;
    let mut min_digits = fmtp.mandatory_digits;
    let mut max_digits = min_digits + fmtp.optional_digits;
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
    } else if picture.len() == 1 {
        max_digits = 3;
    }
    Ok(FracFormat {
        min_digits,
        max_digits,
    })
}

// ---- Date fragments ----

const DAY_NAMES: [&str; 8] = [
    "",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn start_of_first_week(year: i64, month0: i64) -> Option<i64> {
    let jan1 = utc_millis(year, month0, 1, 0, 0, 0, 0)?;
    let days = floor_div64(jan1, DAY_MILLIS);
    let mut day_of_jan1 = weekday_from_days(days);
    if day_of_jan1 == 0 {
        day_of_jan1 = 7;
    }
    if day_of_jan1 > 4 {
        Some(jan1 + i64::from(8 - day_of_jan1) * DAY_MILLIS)
    } else {
        Some(jan1 - i64::from(day_of_jan1 - 1) * DAY_MILLIS)
    }
}

fn delta_weeks(start: i64, end: i64) -> f64 {
    (end - start) as f64 / WEEK_MILLIS as f64 + 1.0
}

fn fragment_day_of_year(dp: &DateParts) -> Option<i64> {
    let today = utc_millis(
        dp.year,
        i64::from(dp.month - 1),
        i64::from(dp.day),
        0,
        0,
        0,
        0,
    )?;
    let first = utc_millis(dp.year, 0, 1, 0, 0, 0, 0)?;
    Some((today - first) / DAY_MILLIS + 1)
}

fn fragment_week_year(dp: &DateParts) -> Option<i64> {
    let this_year = dp.year;
    let start_week1 = start_of_first_week(this_year, 0)?;
    let today = utc_millis(
        dp.year,
        i64::from(dp.month - 1),
        i64::from(dp.day),
        0,
        0,
        0,
        0,
    )?;
    let mut week = delta_weeks(start_week1, today);
    if week > 52.0 {
        if let Some(start_following) = start_of_first_week(this_year + 1, 0)
            && today >= start_following
        {
            week = 1.0;
        }
    } else if week < 1.0 {
        let start_prev = start_of_first_week(this_year - 1, 0)?;
        week = delta_weeks(start_prev, today);
    }
    Some(week.floor() as i64)
}

fn fragment_week_month(dp: &DateParts) -> Option<i64> {
    let this_year = dp.year;
    let this_month = i64::from(dp.month - 1);
    let start_week1 = start_of_first_week(this_year, this_month)?;
    let today = utc_millis(
        dp.year,
        i64::from(dp.month - 1),
        i64::from(dp.day),
        0,
        0,
        0,
        0,
    )?;
    let mut week = delta_weeks(start_week1, today);
    if week > 4.0 {
        let mut next_y = this_year;
        let mut next_m = this_month + 1;
        if next_m == 12 {
            next_y += 1;
            next_m = 0;
        }
        if let Some(start_following) = start_of_first_week(next_y, next_m)
            && today >= start_following
        {
            week = 1.0;
        }
    } else if week < 1.0 {
        let mut prev_y = this_year;
        let mut prev_m = this_month - 1;
        if prev_m < 0 {
            prev_y -= 1;
            prev_m = 11;
        }
        let start_prev = start_of_first_week(prev_y, prev_m)?;
        week = delta_weeks(start_prev, today);
    }
    Some(week.floor() as i64)
}

fn fragment_iso_year(dp: &DateParts) -> i64 {
    let this_year = dp.year;
    let start_iso = start_of_first_week(this_year, 0);
    let end_iso = start_of_first_week(this_year + 1, 0);
    if let Some(s) = start_iso
        && dp.millis < s
    {
        return this_year - 1;
    }
    if let Some(e) = end_iso
        && dp.millis >= e
    {
        return this_year + 1;
    }
    this_year
}

fn fragment_iso_month(dp: &DateParts) -> i64 {
    let this_year = dp.year;
    let this_month = i64::from(dp.month - 1);
    let start_iso = start_of_first_week(this_year, this_month);
    let mut next_y = this_year;
    let mut next_m = this_month + 1;
    if next_m == 12 {
        next_y += 1;
        next_m = 0;
    }
    let end_iso = start_of_first_week(next_y, next_m);
    if let Some(s) = start_iso
        && dp.millis < s
    {
        let prev_m = if this_month == 0 { 11 } else { this_month - 1 };
        return prev_m + 1;
    }
    if let Some(e) = end_iso
        && dp.millis >= e
    {
        return next_m + 1;
    }
    this_month + 1
}

/// Returns `(value, valid)` for a date/time component.
pub(crate) fn get_fragment_valid(dp: &DateParts, component: u32) -> (i64, bool) {
    if !dp.valid {
        if component == u32::from(b'P') {
            return (0, true);
        }
        return (0, false);
    }
    match char::from_u32(component) {
        Some('Y') => (dp.year, true),
        Some('M') => (i64::from(dp.month), true),
        Some('D') => (i64::from(dp.day), true),
        Some('d') => match fragment_day_of_year(dp) {
            Some(v) => (v, true),
            None => (0, false),
        },
        Some('F') => {
            let mut w = dp.weekday;
            if w == 0 {
                w = 7;
            }
            (i64::from(w), true)
        }
        Some('W') => match fragment_week_year(dp) {
            Some(v) => (v, true),
            None => (0, false),
        },
        Some('w') => match fragment_week_month(dp) {
            Some(v) => (v, true),
            None => (0, false),
        },
        Some('X') => (fragment_iso_year(dp), true),
        Some('x') => (fragment_iso_month(dp), true),
        Some('H') => (i64::from(dp.hour), true),
        Some('h') => {
            let mut h = i64::from(dp.hour % 12);
            if h == 0 {
                h = 12;
            }
            (h, true)
        }
        Some('P') => (i64::from(dp.hour >= 12), true),
        Some('m') => (i64::from(dp.minute), true),
        Some('s') => (i64::from(dp.second), true),
        Some('f') => (i64::from(dp.ms), true),
        _ => (0, false),
    }
}

/// Integer form of a fragment, or zero when unavailable.
pub(crate) fn get_fragment_int(dp: &DateParts, component: u32) -> i64 {
    get_fragment_valid(dp, component).0
}

pub(crate) fn month_name(month: i64) -> &'static str {
    if (1..=12).contains(&month) {
        MONTH_NAMES.get((month - 1) as usize).copied().unwrap_or("")
    } else {
        ""
    }
}

pub(crate) fn day_name(day: i64) -> &'static str {
    if (1..=7).contains(&day) {
        DAY_NAMES.get(day as usize).copied().unwrap_or("")
    } else {
        ""
    }
}

mod format;
pub(crate) use format::{format_datetime_with_spec, minutes_format};
