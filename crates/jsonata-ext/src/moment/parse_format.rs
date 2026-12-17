//! Non-strict `moment(string, format)` parser.

use super::Moment;
use super::calendar::{
    DAY_MILLIS, MAX_DATE_ABS, MINUTE_MILLIS, day_of_year_from_weeks, day_of_year_of, days_in_month,
    days_in_year, fields_from_wall, floor_div, floor_mod, utc_millis, week_of_year_of,
};
use super::format_stream::{FormatStream, LOOKAHEAD, line_terminator_len, match_token_len};
use super::parse_match::{
    find_literal, is_digit_at, is_known_format_token, match_parse_token, parse_fraction_ms,
    parse_int_digits, parse_month_name, parse_two_digit_year, parse_unix_float, parse_weekday_name,
    token_parse_kind,
};

const YEAR: usize = 0;
const MONTH: usize = 1;
const DATE: usize = 2;
const HOUR: usize = 3;
const MINUTE: usize = 4;
const SECOND: usize = 5;
const MILLISECOND: usize = 6;

#[derive(Clone, Copy, Debug)]
struct ParseState {
    a: [i64; 7],
    set: [bool; 7],
    empty: bool,
    invalid_month: bool,
    invalid_weekday: bool,
    meridiem_is_pm: bool,
    has_meridiem: bool,
    big_hour: bool,
    array_set: bool,
    era_is_bc: bool,
    has_era: bool,
    has_epoch_ms: bool,
    epoch_ms: i64,
    has_tzm: bool,
    tzm: i64,
    has_week: bool,
    has_iso_year: bool,
    iso_year: i64,
    has_iso_week: bool,
    iso_week: i64,
    has_week_year: bool,
    week_year: i64,
    has_week_num: bool,
    week_num: i64,
    has_iso_weekday: bool,
    iso_weekday: i64,
    has_local_weekday: bool,
    local_weekday: i64,
    has_weekday: bool,
    weekday: i64,
    has_day_of_year: bool,
    day_of_year: i64,
    overflow_day_of_year: bool,
    overflow_weeks: bool,
    overflow_weekday: bool,
    weekday_mismatch: bool,
}

impl ParseState {
    fn new() -> Self {
        Self {
            a: [0; 7],
            set: [false; 7],
            empty: true,
            invalid_month: false,
            invalid_weekday: false,
            meridiem_is_pm: false,
            has_meridiem: false,
            big_hour: false,
            array_set: false,
            era_is_bc: false,
            has_era: false,
            has_epoch_ms: false,
            epoch_ms: 0,
            has_tzm: false,
            tzm: 0,
            has_week: false,
            has_iso_year: false,
            iso_year: 0,
            has_iso_week: false,
            iso_week: 0,
            has_week_year: false,
            week_year: 0,
            has_week_num: false,
            week_num: 0,
            has_iso_weekday: false,
            iso_weekday: 0,
            has_local_weekday: false,
            local_weekday: 0,
            has_weekday: false,
            weekday: 0,
            has_day_of_year: false,
            day_of_year: 0,
            overflow_day_of_year: false,
            overflow_weeks: false,
            overflow_weekday: false,
            weekday_mismatch: false,
        }
    }

    fn set_array(&mut self, index: usize, value: i64) {
        if let Some(slot) = self.a.get_mut(index) {
            *slot = value;
        }
        if let Some(flag) = self.set.get_mut(index) {
            *flag = true;
        }
        self.array_set = true;
    }

    fn is_set(&self, index: usize) -> bool {
        self.set.get(index).copied().unwrap_or(false)
    }

    fn value(&self, index: usize) -> i64 {
        self.a.get(index).copied().unwrap_or(0)
    }
}

fn timezone_minutes_from_string(input: &[u8]) -> i64 {
    if input.is_empty() {
        return 0;
    }
    if input.len() == 1 && (input[0] == b'Z' || input[0] == b'z') {
        return 0;
    }
    let mut sign: i64 = -1;
    let mut index = 0;
    if input[0] == b'+' {
        sign = 1;
        index = 1;
    } else if input[0] == b'-' {
        sign = -1;
        index = 1;
    }
    let mut hours: i64 = 0;
    let mut minutes: i64 = 0;
    if index + 1 < input.len() && is_digit_at(input, index) && is_digit_at(input, index + 1) {
        hours = i64::from(input[index] - b'0') * 10 + i64::from(input[index + 1] - b'0');
        index += 2;
    }
    if index < input.len() && input[index] == b':' {
        index += 1;
    }
    if index + 1 < input.len() && is_digit_at(input, index) && is_digit_at(input, index + 1) {
        minutes = i64::from(input[index] - b'0') * 10 + i64::from(input[index + 1] - b'0');
    }
    let total = hours * 60 + minutes;
    if total == 0 { 0 } else { sign * total }
}

fn apply_parse_token(tok: &[u8], kind: u8, input: &[u8], ps: &mut ParseState) {
    match kind {
        1 | 4 | 5 => {
            let (value, _) = parse_int_digits(input);
            ps.set_array(YEAR, value);
        }
        2 => ps.set_array(YEAR, parse_two_digit_year(input)),
        3 => {
            let value = if input.len() == 2 {
                parse_two_digit_year(input)
            } else {
                parse_int_digits(input).0
            };
            ps.set_array(YEAR, value);
        }
        10 => {
            let (value, _) = parse_int_digits(input);
            ps.set_array(MONTH, value - 1);
        }
        11 => match parse_month_name(input) {
            Some(month) => ps.set_array(MONTH, month as i64),
            None => ps.invalid_month = true,
        },
        12 => {
            let (value, _) = parse_int_digits(input);
            ps.set_array(MONTH, (value - 1) * 3);
        }
        14 | 15 => {
            let (value, _) = parse_int_digits(input);
            ps.set_array(DATE, value);
        }
        16 => {
            let (value, _) = parse_int_digits(input);
            ps.day_of_year = value;
            ps.has_day_of_year = true;
        }
        18 => {
            let (value, _) = parse_int_digits(input);
            ps.has_week = true;
            ps.has_weekday = true;
            ps.weekday = value;
        }
        20 => {
            ps.has_week = true;
            match parse_weekday_name(input) {
                Some(weekday) => {
                    ps.has_weekday = true;
                    ps.weekday = weekday as i64;
                }
                None => ps.invalid_weekday = true,
            }
        }
        21 => {
            let (value, _) = parse_int_digits(input);
            ps.has_week = true;
            ps.has_local_weekday = true;
            ps.local_weekday = value;
        }
        22 => {
            let (value, _) = parse_int_digits(input);
            ps.has_week = true;
            ps.has_iso_weekday = true;
            ps.iso_weekday = value;
        }
        23 => {
            let (value, _) = parse_int_digits(input);
            ps.has_week = true;
            ps.has_week_num = true;
            ps.week_num = value;
        }
        25 => {
            let (value, _) = parse_int_digits(input);
            ps.has_week = true;
            ps.has_iso_week = true;
            ps.iso_week = value;
        }
        27 => {
            ps.has_week = true;
            if tok == b"gg" {
                ps.has_week_year = true;
                ps.week_year = parse_two_digit_year(input);
            } else {
                ps.has_iso_year = true;
                ps.iso_year = parse_two_digit_year(input);
            }
        }
        28 => {
            let (value, _) = parse_int_digits(input);
            ps.has_week = true;
            if tok == b"gggg" || tok == b"ggggg" {
                ps.has_week_year = true;
                ps.week_year = value;
            } else {
                ps.has_iso_year = true;
                ps.iso_year = value;
            }
        }
        29 => {
            let mut upper = [0u8; 16];
            let mut len = 0usize;
            for &byte in input {
                if len == upper.len() {
                    break;
                }
                upper[len] = byte.to_ascii_uppercase();
                len += 1;
            }
            let word = &upper[..len];
            if word == b"AD" || word == b"ANNO DOMINI" {
                ps.era_is_bc = false;
                ps.has_era = true;
            } else if word == b"BC" || word == b"BEFORE CHRIST" {
                ps.era_is_bc = true;
                ps.has_era = true;
            }
        }
        30 => {
            ps.has_meridiem = true;
            ps.meridiem_is_pm = matches!(input.first(), Some(b'p' | b'P'));
        }
        31 => {
            let (mut value, _) = parse_int_digits(input);
            match tok {
                b"H" | b"HH" => ps.set_array(HOUR, value),
                b"k" | b"kk" => {
                    if value == 24 {
                        value = 0;
                    }
                    ps.set_array(HOUR, value);
                }
                b"h" | b"hh" => {
                    ps.set_array(HOUR, value);
                    ps.big_hour = true;
                }
                b"m" | b"mm" => ps.set_array(MINUTE, value),
                b"s" | b"ss" => ps.set_array(SECOND, value),
                _ => {}
            }
        }
        32 => ps.set_array(MILLISECOND, parse_fraction_ms(input)),
        33 => {
            ps.has_tzm = true;
            ps.tzm = timezone_minutes_from_string(input);
        }
        34 => {
            ps.epoch_ms = parse_unix_float(input);
            ps.has_epoch_ms = true;
        }
        35 => {
            let (value, _) = parse_int_digits(input);
            ps.epoch_ms = value;
            ps.has_epoch_ms = true;
        }
        36 => {
            let pos = input.len().saturating_sub(2);
            let (hours, _) = parse_int_digits(input.get(..pos).unwrap_or(&[]));
            let (minutes, _) = parse_int_digits(input.get(pos..).unwrap_or(&[]));
            ps.set_array(HOUR, hours);
            ps.set_array(MINUTE, minutes);
            if tok == b"hmm" {
                ps.big_hour = true;
            }
        }
        37 => {
            let pos1 = input.len().saturating_sub(4);
            let pos2 = input.len().saturating_sub(2);
            let (hours, _) = parse_int_digits(input.get(..pos1).unwrap_or(&[]));
            let (minutes, _) = parse_int_digits(input.get(pos1..pos2).unwrap_or(&[]));
            let (seconds, _) = parse_int_digits(input.get(pos2..).unwrap_or(&[]));
            ps.set_array(HOUR, hours);
            ps.set_array(MINUTE, minutes);
            ps.set_array(SECOND, seconds);
            if tok == b"hmmss" {
                ps.big_hour = true;
            }
        }
        _ => {}
    }
}

fn finish_config(ps: &mut ParseState, now_ms: i64) -> Moment {
    let invalid = Moment::invalid();
    if ps.has_epoch_ms {
        let mut overflow = false;
        if ps.is_set(MONTH) && !(0..=11).contains(&ps.value(MONTH)) {
            overflow = true;
        }
        if !overflow && ps.is_set(DATE) {
            let date = ps.value(DATE);
            if date < 1 {
                overflow = true;
            } else if ps.is_set(YEAR) && ps.is_set(MONTH) {
                let month = i32::try_from(ps.value(MONTH) + 1).unwrap_or(1);
                if date > i64::from(days_in_month(ps.value(YEAR), month)) {
                    overflow = true;
                }
            }
        }
        if !overflow && ps.is_set(HOUR) {
            let hour = ps.value(HOUR);
            if !(0..=24).contains(&hour)
                || (hour == 24
                    && (!ps.is_set(MINUTE)
                        || ps.value(MINUTE) != 0
                        || !ps.is_set(SECOND)
                        || ps.value(SECOND) != 0
                        || !ps.is_set(MILLISECOND)
                        || ps.value(MILLISECOND) != 0))
            {
                overflow = true;
            }
        }
        if !overflow && ps.is_set(MINUTE) && !(0..=59).contains(&ps.value(MINUTE)) {
            overflow = true;
        }
        if !overflow && ps.is_set(SECOND) && !(0..=59).contains(&ps.value(SECOND)) {
            overflow = true;
        }
        if !overflow && ps.is_set(MILLISECOND) && !(0..=999).contains(&ps.value(MILLISECOND)) {
            overflow = true;
        }
        if overflow || ps.epoch_ms < -MAX_DATE_ABS || ps.epoch_ms > MAX_DATE_ABS {
            return invalid;
        }
        return Moment::from_valid_wall(ps.epoch_ms);
    }

    let now_fields = fields_from_wall(now_ms);
    let cur_year = now_fields.year;
    let cur_month = i64::from(now_fields.month - 1);
    let cur_date = i64::from(now_fields.day);

    if ps.has_week && !ps.is_set(DATE) && !ps.is_set(MONTH) {
        let iso = ps.has_iso_year || ps.has_iso_week || ps.has_iso_weekday;
        let (dow, doy) = if iso { (1, 4) } else { (0, 6) };
        let weekday: i64;
        let mut weekday_overflow = false;
        let week_year: i64;
        let week: i64;
        let now_doy = day_of_year_of(&now_fields);
        if iso {
            let cur_week = week_of_year_of(now_fields.year, now_doy, 1, 4);
            week_year = if ps.has_iso_year {
                ps.iso_year
            } else if ps.is_set(YEAR) {
                ps.value(YEAR)
            } else {
                cur_week.1
            };
            week = if ps.has_iso_week { ps.iso_week } else { 1 };
            weekday = if ps.has_iso_weekday {
                ps.iso_weekday
            } else {
                1
            };
            if !(1..=7).contains(&weekday) {
                weekday_overflow = true;
            }
        } else {
            let cur_week = week_of_year_of(now_fields.year, now_doy, 0, 6);
            week_year = if ps.has_week_year {
                ps.week_year
            } else if ps.is_set(YEAR) {
                ps.value(YEAR)
            } else {
                cur_week.1
            };
            week = if ps.has_week_num {
                ps.week_num
            } else {
                cur_week.0
            };
            if ps.has_weekday {
                weekday = ps.weekday;
                if !(0..=6).contains(&weekday) {
                    weekday_overflow = true;
                }
            } else if ps.has_local_weekday {
                weekday = ps.local_weekday + dow;
                if !(0..=6).contains(&ps.local_weekday) {
                    weekday_overflow = true;
                }
            } else {
                weekday = dow;
            }
        }
        if !(-100_000_000..=100_000_000).contains(&week_year) {
            return invalid;
        }
        if week < 1 || week > super::calendar::weeks_in_year(week_year, dow, doy) {
            ps.overflow_weeks = true;
        } else if weekday_overflow {
            ps.overflow_weekday = true;
        } else {
            let (year, day_of_year) = day_of_year_from_weeks(week_year, week, weekday, dow, doy);
            ps.a[YEAR] = year;
            ps.set[YEAR] = true;
            ps.day_of_year = day_of_year;
            ps.has_day_of_year = true;
        }
    }

    if ps.has_day_of_year {
        let mut year_to_use = cur_year;
        if ps.is_set(YEAR) {
            year_to_use = ps.value(YEAR);
        }
        if ps.day_of_year > days_in_year(year_to_use) || ps.day_of_year == 0 {
            ps.overflow_day_of_year = true;
        }
        if let Some(base) = utc_millis(year_to_use, 0, ps.day_of_year, 0, 0, 0, 0) {
            let fields = fields_from_wall(base);
            ps.a[MONTH] = i64::from(fields.month - 1);
            ps.set[MONTH] = true;
            ps.a[DATE] = i64::from(fields.day);
            ps.set[DATE] = true;
        }
    }

    let mut i = 0usize;
    while i < 3 && !ps.is_set(i) {
        ps.a[i] = match i {
            0 => cur_year,
            1 => cur_month,
            _ => cur_date,
        };
        ps.set[i] = true;
        i += 1;
    }
    while i < 7 {
        if !ps.is_set(i) {
            ps.a[i] = if i == 2 { 1 } else { 0 };
            ps.set[i] = true;
        }
        i += 1;
    }

    let month = ps.value(MONTH);
    if !(0..=11).contains(&month) {
        return invalid;
    }
    let month_one_based = i32::try_from(month + 1).unwrap_or(1);
    let max_day = days_in_month(ps.value(YEAR), month_one_based);
    let date = ps.value(DATE);
    if date < 1 || date > i64::from(max_day) {
        return invalid;
    }
    let hour = ps.value(HOUR);
    let minute = ps.value(MINUTE);
    let second = ps.value(SECOND);
    let millisecond = ps.value(MILLISECOND);
    if !(0..=24).contains(&hour) || (hour == 24 && (minute != 0 || second != 0 || millisecond != 0))
    {
        return invalid;
    }
    if !(0..=59).contains(&minute) || !(0..=59).contains(&second) {
        return invalid;
    }
    if !(0..=999).contains(&millisecond) {
        return invalid;
    }
    if ps.overflow_day_of_year || ps.overflow_weeks || ps.overflow_weekday || ps.weekday_mismatch {
        return invalid;
    }
    let Some(base) = utc_millis(
        ps.value(YEAR),
        month,
        date,
        hour,
        minute,
        second,
        millisecond,
    ) else {
        return invalid;
    };
    let expected_weekday = floor_mod(floor_div(base, DAY_MILLIS) + 4, 7);
    if ps.has_week && ps.has_weekday && ps.weekday != expected_weekday {
        return invalid;
    }
    let final_ms = if ps.has_tzm {
        let Some(shift) = ps.tzm.checked_mul(MINUTE_MILLIS) else {
            return invalid;
        };
        let Some(shifted) = base.checked_sub(shift) else {
            return invalid;
        };
        shifted
    } else {
        base
    };
    if final_offset_out_of_range(final_ms) {
        return invalid;
    }
    Moment::from_valid_wall(final_ms)
}

fn final_offset_out_of_range(ms: i64) -> bool {
    !(-MAX_DATE_ABS..=MAX_DATE_ABS).contains(&ms)
}

pub(crate) fn parse_format(text: &[u8], picture: &[u8], now_ms: i64) -> Moment {
    let mut ps = ParseState::new();
    let mut rem = text;
    let mut stream = FormatStream::new(picture);
    let mut literal_buf: Vec<u8> = Vec::new();

    loop {
        let mut buf = [0u8; LOOKAHEAD];
        let avail = stream.fill_lookahead(&mut buf);
        if avail == 0 {
            break;
        }
        let terminator = line_terminator_len(&buf[..avail]);
        if terminator > 0 {
            stream.advance(terminator);
            continue;
        }
        if buf[0] == b'[' {
            let len = stream.bracket_token_len();
            if len >= 2 {
                literal_buf.clear();
                stream.collect_without_backslash(1, len - 2, &mut literal_buf);
                if let Some((start, lit_len)) = find_literal(rem, &literal_buf)
                    && lit_len > 0
                {
                    rem = rem.get(start + lit_len..).unwrap_or(&[]);
                }
                stream.advance(len);
            } else {
                // Unmatched `[` is an ordinary literal token `[`.
                if let Some((start, lit_len)) = find_literal(rem, b"[")
                    && lit_len > 0
                {
                    rem = rem.get(start + lit_len..).unwrap_or(&[]);
                }
                stream.advance(1);
            }
            continue;
        }
        if buf[0] == b'\\' {
            if line_terminator_len(&buf[1..avail]) > 0 {
                stream.advance(1);
                continue;
            }
            let len = if avail >= 2 {
                1 + match_token_len(&buf[1..avail])
            } else {
                1
            };
            let mut literal = [0u8; LOOKAHEAD];
            let mut literal_len = 0usize;
            for &byte in &buf[..len] {
                if byte != b'\\' {
                    if let Some(slot) = literal.get_mut(literal_len) {
                        *slot = byte;
                    }
                    literal_len += 1;
                }
            }
            let literal_len = literal_len.min(literal.len());
            if let Some((start, lit_len)) = find_literal(rem, &literal[..literal_len])
                && lit_len > 0
            {
                rem = rem.get(start + lit_len..).unwrap_or(&[]);
            }
            stream.advance(len);
            continue;
        }
        let len = match_token_len(&buf[..avail]).max(1);
        let tok = &buf[..len];
        let kind = token_parse_kind(tok);
        if kind == 0 {
            if let Some((start, lit_len)) = find_literal(rem, tok)
                && lit_len > 0
            {
                rem = rem.get(start + lit_len..).unwrap_or(&[]);
                if is_known_format_token(tok) {
                    ps.empty = false;
                }
            }
            stream.advance(len);
            continue;
        }
        let matched = match_parse_token(tok, kind, rem);
        if let Some((start, match_len)) = matched {
            let input = rem.get(start..start + match_len).unwrap_or(&[]);
            if kind == 38 {
                rem = rem.get(start + match_len..).unwrap_or(&[]);
                stream.advance(len);
                continue;
            }
            if !input.is_empty() {
                ps.empty = false;
            }
            rem = rem.get(start + match_len..).unwrap_or(&[]);
            apply_parse_token(tok, kind, input, &mut ps);
        }
        stream.advance(len);
    }

    if ps.empty || ps.invalid_month || ps.invalid_weekday {
        return Moment::invalid();
    }
    if ps.has_meridiem {
        if ps.is_set(HOUR) && ps.value(HOUR) <= 12 && ps.big_hour && ps.value(HOUR) > 0 {
            ps.big_hour = false;
        }
        if ps.is_set(HOUR) {
            let mut hour = ps.value(HOUR);
            if ps.meridiem_is_pm && hour < 12 {
                hour += 12;
            }
            if !ps.meridiem_is_pm && hour == 12 {
                hour = 0;
            }
            ps.a[HOUR] = hour;
        }
        if !ps.array_set {
            return Moment::invalid();
        }
    }
    if ps.has_era {
        if !ps.is_set(YEAR) {
            ps.a[YEAR] = if ps.era_is_bc { 0 } else { 1 };
        } else if ps.era_is_bc {
            ps.a[YEAR] = 1 - ps.value(YEAR);
        }
        ps.set[YEAR] = true;
    }
    finish_config(&mut ps, now_ms)
}
