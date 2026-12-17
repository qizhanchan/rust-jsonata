//! Moment's RFC 2822 parser (configFromRFC2822).

use super::Moment;
use super::calendar::{MAX_DATE_ABS, MINUTE_MILLIS, days_in_month, utc_millis, weekday_of_date};
use super::parse_match::parse_int_digits;
use super::whitespace::is_ws_byte;

pub(crate) enum RfcResult {
    NoMatch,
    Valid(Moment),
    Invalid,
}

fn preprocess_rfc2822(text: &[u8]) -> Vec<u8> {
    let mut stage1 = Vec::with_capacity(text.len());
    let n = text.len();
    let mut i = 0;
    while i < n {
        let Some(&c) = text.get(i) else {
            break;
        };
        if c == b'(' {
            let mut j = i + 1;
            while j < n && !matches!(text.get(j), Some(b'(' | b')')) {
                j += 1;
            }
            if text.get(j) == Some(&b')') {
                stage1.push(b' ');
                i = j + 1;
                continue;
            }
            stage1.push(b'(');
            i += 1;
            continue;
        }
        if c == b'\n' || c == b'\t' {
            stage1.push(b' ');
        } else {
            stage1.push(c);
        }
        i += 1;
    }

    let mut stage2 = Vec::with_capacity(stage1.len());
    let mut i = 0;
    while i < stage1.len() {
        let Some(&c) = stage1.get(i) else {
            break;
        };
        if is_ws_byte(c) {
            let mut j = i;
            while j < stage1.len() && stage1.get(j).is_some_and(|&b| is_ws_byte(b)) {
                j += 1;
            }
            if j - i >= 2 {
                stage2.push(b' ');
            } else {
                stage2.push(c);
            }
            i = j;
            continue;
        }
        stage2.push(c);
        i += 1;
    }

    let mut start = 0;
    while start < stage2.len() && stage2.get(start).is_some_and(|&b| is_ws_byte(b)) {
        start += 1;
    }
    let mut end = stage2.len();
    while end > start && stage2.get(end - 1).is_some_and(|&b| is_ws_byte(b)) {
        end -= 1;
    }
    stage2.get(start..end).unwrap_or(&[]).to_vec()
}

pub(crate) fn short_month_index(name: &[u8]) -> Option<i64> {
    const MONTHS: [&[u8]; 12] = [
        b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct", b"Nov",
        b"Dec",
    ];
    MONTHS.iter().position(|&m| m == name).map(|i| i as i64)
}

pub(crate) fn short_weekday_index(name: &[u8]) -> Option<i64> {
    const DAYS: [&[u8]; 7] = [b"Sun", b"Mon", b"Tue", b"Wed", b"Thu", b"Fri", b"Sat"];
    DAYS.iter().position(|&d| d == name).map(|i| i as i64)
}

fn obs_offset_minutes(z: &[u8]) -> Option<i64> {
    Some(match z {
        b"UT" | b"GMT" => 0,
        b"EDT" => -240,
        b"EST" => -300,
        b"CDT" => -300,
        b"CST" => -360,
        b"MDT" => -360,
        b"MST" => -420,
        b"PDT" => -420,
        b"PST" => -480,
        _ => return None,
    })
}

fn all_digits(b: &[u8], start: usize, end: usize) -> bool {
    if start > end || end > b.len() {
        return false;
    }
    for i in start..end {
        if !matches!(b.get(i), Some(b'0'..=b'9')) {
            return false;
        }
    }
    true
}

fn untruncate_year(s: &[u8]) -> i64 {
    let (value, _) = parse_int_digits(s);
    if value <= 49 {
        2000 + value
    } else if value <= 999 {
        1900 + value
    } else {
        value
    }
}

pub(crate) fn parse_rfc2822(text: &[u8]) -> RfcResult {
    let norm = preprocess_rfc2822(text);
    let n = norm.len();
    let mut i = 0usize;

    let mut weekday: i64 = -1;
    if n >= 3
        && let Some(wd) = short_weekday_index(&norm[0..3])
    {
        let mut j = 3;
        if norm.get(j) == Some(&b',') {
            j += 1;
        }
        if j < n && norm.get(j).is_some_and(|&b| is_ws_byte(b)) {
            weekday = wd;
            i = j + 1;
        }
    }

    let day_start = i;
    while i < n && i - day_start < 2 && norm.get(i).is_some_and(|&b| b.is_ascii_digit()) {
        i += 1;
    }
    if i == day_start {
        return RfcResult::NoMatch;
    }
    let Some(day_slice) = norm.get(day_start..i) else {
        return RfcResult::NoMatch;
    };
    let day = parse_int_digits(day_slice).0;
    if i >= n || !norm.get(i).is_some_and(|&b| is_ws_byte(b)) {
        return RfcResult::NoMatch;
    }
    i += 1;

    if i + 3 > n {
        return RfcResult::NoMatch;
    }
    let Some(month) = norm.get(i..i + 3).and_then(short_month_index) else {
        return RfcResult::NoMatch;
    };
    i += 3;
    if i >= n || !norm.get(i).is_some_and(|&b| is_ws_byte(b)) {
        return RfcResult::NoMatch;
    }
    i += 1;

    let year_start = i;
    while i < n && i - year_start < 4 && norm.get(i).is_some_and(|&b| b.is_ascii_digit()) {
        i += 1;
    }
    let year_len = i - year_start;
    if !(2..=4).contains(&year_len) {
        return RfcResult::NoMatch;
    }
    if i < n && norm.get(i).is_some_and(|&b| b.is_ascii_digit()) {
        return RfcResult::NoMatch;
    }
    let Some(year_slice) = norm.get(year_start..i) else {
        return RfcResult::NoMatch;
    };
    let year = untruncate_year(year_slice);
    if i >= n || !norm.get(i).is_some_and(|&b| is_ws_byte(b)) {
        return RfcResult::NoMatch;
    }
    i += 1;

    if i + 5 > n
        || !all_digits(&norm, i, i + 2)
        || norm.get(i + 2) != Some(&b':')
        || !all_digits(&norm, i + 3, i + 5)
    {
        return RfcResult::NoMatch;
    }
    let Some(hour_slice) = norm.get(i..i + 2) else {
        return RfcResult::NoMatch;
    };
    let Some(minute_slice) = norm.get(i + 3..i + 5) else {
        return RfcResult::NoMatch;
    };
    let hour = parse_int_digits(hour_slice).0;
    let minute = parse_int_digits(minute_slice).0;
    i += 5;
    let mut second = 0i64;
    if norm.get(i) == Some(&b':') {
        if i + 3 > n || !all_digits(&norm, i + 1, i + 3) {
            return RfcResult::NoMatch;
        }
        let Some(second_slice) = norm.get(i + 1..i + 3) else {
            return RfcResult::NoMatch;
        };
        second = parse_int_digits(second_slice).0;
        i += 3;
    }
    if i >= n || !norm.get(i).is_some_and(|&b| is_ws_byte(b)) {
        return RfcResult::NoMatch;
    }
    i += 1;
    if i >= n {
        return RfcResult::NoMatch;
    }

    let mut tzm: i64 = 0;
    if i + 2 <= n && norm.get(i) == Some(&b'U') && norm.get(i + 1) == Some(&b'T') {
        i += 2;
    } else if i + 3 <= n
        && norm.get(i) == Some(&b'G')
        && norm.get(i + 1) == Some(&b'M')
        && norm.get(i + 2) == Some(&b'T')
    {
        i += 3;
    } else if i < n && matches!(norm.get(i), Some(b'Z' | b'z')) {
        i += 1;
    } else if i + 4 < n && matches!(norm.get(i), Some(b'+' | b'-')) {
        if !all_digits(&norm, i + 1, i + 5) {
            return RfcResult::NoMatch;
        }
        let sign = if norm.get(i) == Some(&b'-') { -1 } else { 1 };
        let Some(num_slice) = norm.get(i + 1..i + 5) else {
            return RfcResult::NoMatch;
        };
        let hm = parse_int_digits(num_slice).0;
        let m = hm % 100;
        let h = (hm - m) / 100;
        tzm = sign * (h * 60 + m);
        i += 5;
    } else if i + 3 <= n {
        let Some(z) = norm.get(i..i + 3) else {
            return RfcResult::NoMatch;
        };
        let Some(value) = obs_offset_minutes(z) else {
            return RfcResult::NoMatch;
        };
        tzm = value;
        i += 3;
    } else {
        return RfcResult::NoMatch;
    }
    if i != n {
        return RfcResult::NoMatch;
    }

    let month_one_based = month + 1;
    let max_day = i64::from(days_in_month(
        year,
        i32::try_from(month_one_based).unwrap_or(1),
    ));
    if day < 1 || day > max_day {
        return RfcResult::Invalid;
    }
    if !(0..=23).contains(&hour) {
        return RfcResult::Invalid;
    }
    if !(0..=59).contains(&minute) || !(0..=59).contains(&second) {
        return RfcResult::Invalid;
    }
    if weekday >= 0 {
        let actual = i64::from(weekday_of_date(
            year,
            i32::try_from(month_one_based).unwrap_or(1),
            i32::try_from(day).unwrap_or(1),
        ));
        if actual != weekday {
            return RfcResult::Invalid;
        }
    }
    let Some(base) = utc_millis(year, month, day, hour, minute, second, 0) else {
        return RfcResult::Invalid;
    };
    let Some(shift) = tzm.checked_mul(MINUTE_MILLIS) else {
        return RfcResult::Invalid;
    };
    let Some(final_ms) = base.checked_sub(shift) else {
        return RfcResult::Invalid;
    };
    if !(-MAX_DATE_ABS..=MAX_DATE_ABS).contains(&final_ms) {
        return RfcResult::Invalid;
    }
    RfcResult::Valid(Moment::from_valid_wall(final_ms))
}
