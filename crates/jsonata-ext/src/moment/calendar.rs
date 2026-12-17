//! Proleptic Gregorian calendar and week arithmetic on wall-clock milliseconds.

pub(crate) const DAY_MILLIS: i64 = 86_400_000;
pub(crate) const HOUR_MILLIS: i64 = 3_600_000;
pub(crate) const MINUTE_MILLIS: i64 = 60_000;
pub(crate) const MAX_DATE_ABS: i64 = 8_640_000_000_000_000;

pub(crate) const MONTH_NAMES: [&[u8]; 12] = [
    b"January",
    b"February",
    b"March",
    b"April",
    b"May",
    b"June",
    b"July",
    b"August",
    b"September",
    b"October",
    b"November",
    b"December",
];
pub(crate) const MONTH_SHORT: [&[u8]; 12] = [
    b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct", b"Nov", b"Dec",
];
pub(crate) const WEEKDAY_NAMES: [&[u8]; 7] = [
    b"Sunday",
    b"Monday",
    b"Tuesday",
    b"Wednesday",
    b"Thursday",
    b"Friday",
    b"Saturday",
];
pub(crate) const WEEKDAY_SHORT: [&[u8]; 7] =
    [b"Sun", b"Mon", b"Tue", b"Wed", b"Thu", b"Fri", b"Sat"];
pub(crate) const WEEKDAY_MIN: [&[u8]; 7] = [b"Su", b"Mo", b"Tu", b"We", b"Th", b"Fr", b"Sa"];

pub(crate) fn floor_div(a: i64, b: i64) -> i64 {
    let q = a / b;
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

pub(crate) fn floor_mod(a: i64, b: i64) -> i64 {
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        r + b
    } else {
        r
    }
}

pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let yy = if m <= 2 { y - 1 } else { y };
    let era = floor_div(yy, 400);
    let yoe = yy - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn civil_from_days(z: i64) -> (i64, i32, i32) {
    let zz = z + 719_468;
    let era = floor_div(zz, 146_097);
    let doe = zz - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mut m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    if !(1..=12).contains(&m) {
        m = 1;
    }
    (y, m as i32, d as i32)
}

pub(crate) fn is_leap_year(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub(crate) fn days_in_month(y: i64, month: i32) -> u32 {
    match month {
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub(crate) fn days_in_year(y: i64) -> i64 {
    if is_leap_year(y) { 366 } else { 365 }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DateFields {
    pub(crate) year: i64,
    pub(crate) month: i32,
    pub(crate) day: i32,
    pub(crate) weekday: i32,
    pub(crate) hour: i32,
    pub(crate) minute: i32,
    pub(crate) second: i32,
    pub(crate) millisecond: i32,
}

pub(crate) fn fields_from_wall(wall: i64) -> DateFields {
    let days = floor_div(wall, DAY_MILLIS);
    let tod = floor_mod(wall, DAY_MILLIS);
    let (year, month, day) = civil_from_days(days);
    let weekday = floor_mod(days + 4, 7);
    let hour = tod / HOUR_MILLIS;
    let rem = tod % HOUR_MILLIS;
    let minute = rem / MINUTE_MILLIS;
    let rem = rem % MINUTE_MILLIS;
    let second = rem / 1000;
    let millisecond = rem % 1000;
    DateFields {
        year,
        month,
        day,
        weekday: weekday as i32,
        hour: hour as i32,
        minute: minute as i32,
        second: second as i32,
        millisecond: millisecond as i32,
    }
}

/// Builds epoch milliseconds for calendar fields, normalizing month overflow
/// the way `Date.UTC` does. Returns `None` outside the JavaScript Date range
/// or when intermediate arithmetic would overflow.
pub(crate) fn utc_millis(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    millisecond: i64,
) -> Option<i64> {
    if !(-100_000_000..=100_000_000).contains(&year) {
        return None;
    }
    let total_months = year.checked_mul(12)?.checked_add(month)?;
    let y = floor_div(total_months, 12);
    let m0 = total_months - y * 12;
    if !(-100_000_000..=100_000_000).contains(&y) {
        return None;
    }
    let base_days = days_from_civil(y, m0 + 1, 1);
    let days = base_days.checked_add(day.checked_sub(1)?)?;
    let t = hour
        .checked_mul(HOUR_MILLIS)?
        .checked_add(minute.checked_mul(MINUTE_MILLIS)?)?
        .checked_add(second.checked_mul(1000)?)?
        .checked_add(millisecond)?;
    let result = days.checked_mul(DAY_MILLIS)?.checked_add(t)?;
    if !(-MAX_DATE_ABS..=MAX_DATE_ABS).contains(&result) {
        return None;
    }
    Some(result)
}

pub(crate) fn weekday_of_date(y: i64, month: i32, day: i32) -> i32 {
    let days = days_from_civil(y, i64::from(month), i64::from(day));
    floor_mod(days + 4, 7) as i32
}

pub(crate) fn day_of_year_of(fields: &DateFields) -> i64 {
    days_from_civil(fields.year, i64::from(fields.month), i64::from(fields.day))
        - days_from_civil(fields.year, 1, 1)
        + 1
}

pub(crate) fn first_week_offset(year: i64, dow: i64, doy: i64) -> i64 {
    let fwd = 7 + dow - doy;
    let wd = weekday_of_date(year, 1, fwd as i32);
    let fwdlw = floor_mod(7 + i64::from(wd) - dow, 7);
    -fwdlw + fwd - 1
}

pub(crate) fn weeks_in_year(year: i64, dow: i64, doy: i64) -> i64 {
    let week_offset = first_week_offset(year, dow, doy);
    let week_offset_next = first_week_offset(year + 1, dow, doy);
    (days_in_year(year) - week_offset + week_offset_next) / 7
}

pub(crate) fn week_of_year_of(year: i64, day_of_year: i64, dow: i64, doy_param: i64) -> (i64, i64) {
    let week_offset = first_week_offset(year, dow, doy_param);
    let week = floor_div(day_of_year - week_offset - 1, 7) + 1;
    if week < 1 {
        let previous_year = year - 1;
        (
            week + weeks_in_year(previous_year, dow, doy_param),
            previous_year,
        )
    } else {
        let weeks = weeks_in_year(year, dow, doy_param);
        if week > weeks {
            (week - weeks, year + 1)
        } else {
            (week, year)
        }
    }
}

pub(crate) fn day_of_year_from_weeks(
    year: i64,
    week: i64,
    weekday: i64,
    dow: i64,
    doy: i64,
) -> (i64, i64) {
    let local_weekday = floor_mod(7 + weekday - dow, 7);
    let week_offset = first_week_offset(year, dow, doy);
    let day_of_year = 7 * (week - 1) + local_weekday + week_offset + 1;
    if day_of_year <= 0 {
        (year - 1, days_in_year(year - 1) + day_of_year)
    } else if day_of_year > days_in_year(year) {
        (year + 1, day_of_year - days_in_year(year))
    } else {
        (year, day_of_year)
    }
}

pub(crate) fn append_int(out: &mut Vec<u8>, value: i64) {
    append_pad(out, value, 0, false);
}

pub(crate) fn append_pad(out: &mut Vec<u8>, number: i64, width: usize, force_sign: bool) {
    let negative = number < 0;
    let mut abs = number.unsigned_abs();
    let mut digits = [0u8; 24];
    let mut pos = digits.len();
    if abs == 0 {
        pos -= 1;
        digits[pos] = b'0';
    } else {
        while abs > 0 {
            pos -= 1;
            digits[pos] = b'0' + (abs % 10) as u8;
            abs /= 10;
        }
    }
    let digit_count = digits.len() - pos;
    if negative {
        out.push(b'-');
    } else if force_sign {
        out.push(b'+');
    }
    for _ in digit_count..width {
        out.push(b'0');
    }
    out.extend_from_slice(&digits[pos..]);
}

pub(crate) fn append_ordinal(out: &mut Vec<u8>, number: i64) {
    append_int(out, number);
    let last = number.rem_euclid(10);
    let tens = number.rem_euclid(100) / 10;
    let suffix: &[u8] = if tens == 1 {
        b"th"
    } else if last == 1 {
        b"st"
    } else if last == 2 {
        b"nd"
    } else if last == 3 {
        b"rd"
    } else {
        b"th"
    };
    out.extend_from_slice(suffix);
}
