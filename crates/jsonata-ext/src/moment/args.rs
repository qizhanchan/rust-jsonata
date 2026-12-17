//! Moment constructor argument handling (`createLocalOrUTC` and friends).
//!
//! The evaluator adapts its value type to [`ArgValue`], so all `$moment`
//! argument semantics live here and are shared with the ext driver.

use super::Moment;
use super::calendar::{DAY_MILLIS, fields_from_wall, utc_millis};
use super::whitespace::v8_white_len;

/// Kind of a JavaScript-like constructor argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    /// JavaScript `undefined`.
    Undefined,
    /// JavaScript `null`.
    Null,
    /// Boolean.
    Bool,
    /// Numeric value (including NaN/Infinity).
    Number,
    /// String bytes (WTF-8/UTF-8).
    String,
    /// Array.
    Array,
    /// Plain object.
    Object,
    /// Function/moment host value.
    Function,
}

/// JavaScript-like value view consumed by [`Moment::from_arg`].
pub trait ArgValue<'a>: Copy {
    /// Returns the value kind.
    fn kind(self) -> ArgKind;
    /// Returns the boolean value for [`ArgKind::Bool`].
    fn as_bool(self) -> bool;
    /// Returns the numeric value for [`ArgKind::Number`].
    fn as_number(self) -> f64;
    /// Appends JavaScript `String(value)` to `out`.
    fn write_js_string(self, out: &mut Vec<u8>);
    /// Borrows the bytes of a string value.
    fn as_str_bytes(self) -> Option<&'a [u8]>;
    /// Number of array elements (0 for non-arrays).
    fn array_len(self) -> usize;
    /// Returns array element `index` (Undefined when out of range).
    fn array_get(self, index: usize) -> Self;
    /// Number of own object properties (0 for non-objects).
    fn object_len(self) -> usize;
    /// Returns the key bytes of own property `index`.
    fn object_key(self, index: usize) -> Option<&'a [u8]>;
    /// Returns the value of own property `index`.
    fn object_val(self, index: usize) -> Self;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Year,
    Month,
    Date,
    Day,
    Hour,
    Minute,
    Second,
    Millisecond,
}

/// A field after `obj && parseInt(obj, 10)`.
#[derive(Clone, Copy, Debug)]
enum Field {
    Nullish,
    FalseLit,
    EmptyStr,
    Num(f64),
}

impl Field {
    fn is_nullish(self) -> bool {
        matches!(self, Field::Nullish)
    }

    fn number(self) -> f64 {
        match self {
            Field::Nullish | Field::FalseLit | Field::EmptyStr => 0.0,
            Field::Num(v) => v,
        }
    }

    fn is_strict_number(self, value: f64) -> bool {
        matches!(self, Field::Num(v) if v == value)
    }
}

fn normalize_unit(key: &[u8]) -> Option<Unit> {
    let unit = match key {
        b"y" | b"year" | b"years" => Some(Unit::Year),
        b"M" | b"month" | b"months" => Some(Unit::Month),
        b"d" | b"day" | b"days" => Some(Unit::Day),
        b"D" | b"date" | b"dates" => Some(Unit::Date),
        b"h" | b"hour" | b"hours" => Some(Unit::Hour),
        b"m" | b"minute" | b"minutes" => Some(Unit::Minute),
        b"s" | b"second" | b"seconds" => Some(Unit::Second),
        b"ms" | b"millisecond" | b"milliseconds" => Some(Unit::Millisecond),
        _ => None,
    };
    if unit.is_some() {
        return unit;
    }
    // `normalizeUnits` falls back to aliases[lowercase].
    if key.eq_ignore_ascii_case(b"y")
        || key.eq_ignore_ascii_case(b"year")
        || key.eq_ignore_ascii_case(b"years")
    {
        return Some(Unit::Year);
    }
    if key.eq_ignore_ascii_case(b"month") || key.eq_ignore_ascii_case(b"months") {
        return Some(Unit::Month);
    }
    if key.eq_ignore_ascii_case(b"day") || key.eq_ignore_ascii_case(b"days") {
        return Some(Unit::Day);
    }
    if key.eq_ignore_ascii_case(b"date") || key.eq_ignore_ascii_case(b"dates") {
        return Some(Unit::Date);
    }
    if key.eq_ignore_ascii_case(b"h")
        || key.eq_ignore_ascii_case(b"hour")
        || key.eq_ignore_ascii_case(b"hours")
    {
        return Some(Unit::Hour);
    }
    if key.eq_ignore_ascii_case(b"minute") || key.eq_ignore_ascii_case(b"minutes") {
        return Some(Unit::Minute);
    }
    if key.eq_ignore_ascii_case(b"s")
        || key.eq_ignore_ascii_case(b"second")
        || key.eq_ignore_ascii_case(b"seconds")
    {
        return Some(Unit::Second);
    }
    if key.eq_ignore_ascii_case(b"ms")
        || key.eq_ignore_ascii_case(b"millisecond")
        || key.eq_ignore_ascii_case(b"milliseconds")
    {
        return Some(Unit::Millisecond);
    }
    None
}

fn parse_int10(bytes: &[u8]) -> f64 {
    let n = bytes.len();
    let mut i = 0usize;
    while i < n {
        let len = v8_white_len(bytes, i);
        if len == 0 {
            break;
        }
        i += len;
    }
    let mut negative = false;
    if let Some(&c) = bytes.get(i) {
        if c == b'-' {
            negative = true;
            i += 1;
        } else if c == b'+' {
            i += 1;
        }
    }
    let start = i;
    let mut acc: u128 = 0;
    let mut wide: Option<f64> = None;
    while let Some(&c) = bytes.get(i) {
        if !c.is_ascii_digit() {
            break;
        }
        let digit = u128::from(c - b'0');
        if let Some(value) = wide.as_mut() {
            *value = *value * 10.0 + digit as f64;
        } else if let Some(next) = acc.checked_mul(10).and_then(|v| v.checked_add(digit)) {
            acc = next;
        } else {
            wide = Some(acc as f64 * 10.0 + digit as f64);
        }
        i += 1;
    }
    if i == start {
        return f64::NAN;
    }
    let mut value = match wide {
        Some(v) => v,
        None => acc as f64,
    };
    if negative {
        value = -value;
    }
    value
}

fn is_truthy<'a, A: ArgValue<'a>>(value: A) -> bool {
    match value.kind() {
        ArgKind::Undefined | ArgKind::Null => false,
        ArgKind::Bool => value.as_bool(),
        ArgKind::Number => {
            let n = value.as_number();
            n != 0.0 && !n.is_nan()
        }
        ArgKind::String => value.as_str_bytes().is_some_and(|b| !b.is_empty()),
        ArgKind::Array | ArgKind::Object | ArgKind::Function => true,
    }
}

fn object_field<'a, A: ArgValue<'a>>(value: A, buf: &mut Vec<u8>) -> Field {
    if !is_truthy(value) {
        return match value.kind() {
            ArgKind::Undefined | ArgKind::Null => Field::Nullish,
            ArgKind::Bool => Field::FalseLit,
            ArgKind::String => Field::EmptyStr,
            ArgKind::Number => Field::Num(value.as_number()),
            ArgKind::Array | ArgKind::Object | ArgKind::Function => Field::Num(f64::NAN),
        };
    }
    buf.clear();
    value.write_js_string(buf);
    Field::Num(parse_int10(buf))
}

fn js_lt(a: f64, b: f64) -> bool {
    !a.is_nan() && !b.is_nan() && a < b
}

fn js_gt(a: f64, b: f64) -> bool {
    !a.is_nan() && !b.is_nan() && a > b
}

fn js_mod(n: f64, x: f64) -> f64 {
    ((n % x) + x) % x
}

fn is_leap_year_js(year: f64) -> bool {
    (year % 4.0 == 0.0 && year % 100.0 != 0.0) || year % 400.0 == 0.0
}

fn days_in_month_js(year: f64, month: f64) -> f64 {
    if year.is_nan() || month.is_nan() {
        return f64::NAN;
    }
    let mod_month = js_mod(month, 12.0);
    let year = year + (month - mod_month) / 12.0;
    if mod_month == 1.0 {
        if is_leap_year_js(year) { 29.0 } else { 28.0 }
    } else {
        31.0 - ((mod_month % 7.0) % 2.0)
    }
}

fn config_from_fields(mut fields: [Field; 7], now_ms: i64) -> Moment {
    let now_fields = fields_from_wall(now_ms);
    let current = [
        Field::Num(now_fields.year as f64),
        Field::Num(f64::from(now_fields.month - 1)),
        Field::Num(f64::from(now_fields.day)),
    ];
    let mut i = 0usize;
    while i < 3 && fields.get(i).is_some_and(|f| f.is_nullish()) {
        if let Some(slot) = fields.get_mut(i) {
            *slot = current.get(i).copied().unwrap_or(Field::Num(0.0));
        }
        i += 1;
    }
    while i < 7 {
        if fields.get(i).is_some_and(|f| f.is_nullish()) {
            let default = if i == 2 { 1.0 } else { 0.0 };
            if let Some(slot) = fields.get_mut(i) {
                *slot = Field::Num(default);
            }
        }
        i += 1;
    }
    let year_f = fields.first().map_or(0.0, |f| f.number());
    let month_f = fields.get(1).map_or(0.0, |f| f.number());
    let date_f = fields.get(2).map_or(0.0, |f| f.number());
    let hour_f = fields.get(3).map_or(0.0, |f| f.number());
    let minute_f = fields.get(4).map_or(0.0, |f| f.number());
    let second_f = fields.get(5).map_or(0.0, |f| f.number());
    let ms_f = fields.get(6).map_or(0.0, |f| f.number());

    if js_lt(month_f, 0.0) || js_gt(month_f, 11.0) {
        return Moment::invalid();
    }
    let max_day = days_in_month_js(year_f, month_f);
    if js_lt(date_f, 1.0) || js_gt(date_f, max_day) {
        return Moment::invalid();
    }
    let hour_field = fields.get(3).copied().unwrap_or(Field::Num(0.0));
    let hour_is_24 = hour_field.is_strict_number(24.0);
    let minute_is_zero = fields.get(4).is_some_and(|f| f.is_strict_number(0.0));
    let second_is_zero = fields.get(5).is_some_and(|f| f.is_strict_number(0.0));
    let ms_is_zero = fields.get(6).is_some_and(|f| f.is_strict_number(0.0));
    if js_lt(hour_f, 0.0)
        || js_gt(hour_f, 24.0)
        || (hour_is_24 && (!minute_is_zero || !second_is_zero || !ms_is_zero))
    {
        return Moment::invalid();
    }
    if js_lt(minute_f, 0.0) || js_gt(minute_f, 59.0) {
        return Moment::invalid();
    }
    if js_lt(second_f, 0.0) || js_gt(second_f, 59.0) {
        return Moment::invalid();
    }
    if js_lt(ms_f, 0.0) || js_gt(ms_f, 999.0) {
        return Moment::invalid();
    }
    if !(-100_000_000.0..=100_000_000.0).contains(&year_f)
        || !month_f.is_finite()
        || !date_f.is_finite()
        || !hour_f.is_finite()
        || !minute_f.is_finite()
        || !second_f.is_finite()
        || !ms_f.is_finite()
    {
        return Moment::invalid();
    }
    let next_day = hour_is_24;
    let hour_value = if next_day { 0.0 } else { hour_f };
    let Some(base) = utc_millis(
        year_f.trunc() as i64,
        month_f.trunc() as i64,
        date_f.trunc() as i64,
        hour_value.trunc() as i64,
        minute_f.trunc() as i64,
        second_f.trunc() as i64,
        ms_f.trunc() as i64,
    ) else {
        return Moment::invalid();
    };
    let final_ms = if next_day {
        match base.checked_add(DAY_MILLIS) {
            Some(v)
                if (-super::calendar::MAX_DATE_ABS..=super::calendar::MAX_DATE_ABS)
                    .contains(&v) =>
            {
                v
            }
            _ => return Moment::invalid(),
        }
    } else {
        base
    };
    Moment::from_valid_wall(final_ms)
}

fn config_from_object<'a, A: ArgValue<'a>>(input: A, now_ms: i64) -> Moment {
    let mut fields = [Field::Nullish; 7];
    let mut date_field: Option<Field> = None;
    let mut day_field: Option<Field> = None;
    let mut buf = Vec::new();
    for index in 0..input.object_len() {
        let Some(key) = input.object_key(index) else {
            continue;
        };
        let Some(unit) = normalize_unit(key) else {
            continue;
        };
        let value = object_field(input.object_val(index), &mut buf);
        match unit {
            Unit::Year => fields[0] = value,
            Unit::Month => fields[1] = value,
            Unit::Date => date_field = Some(value),
            Unit::Day => day_field = Some(value),
            Unit::Hour => fields[3] = value,
            Unit::Minute => fields[4] = value,
            Unit::Second => fields[5] = value,
            Unit::Millisecond => fields[6] = value,
        }
    }
    fields[2] = day_field.or(date_field).unwrap_or(Field::Nullish);
    config_from_fields(fields, now_ms)
}

fn config_from_array<'a, A: ArgValue<'a>>(input: A, now_ms: i64) -> Moment {
    let mut fields = [Field::Nullish; 7];
    let mut buf = Vec::new();
    let len = input.array_len().min(7);
    for (index, slot) in fields.iter_mut().enumerate().take(len) {
        let value = input.array_get(index);
        buf.clear();
        value.write_js_string(&mut buf);
        *slot = Field::Num(parse_int10(&buf));
    }
    config_from_fields(fields, now_ms)
}

impl Moment {
    /// Implements `moment(input, format)` argument handling without depending
    /// on the evaluator's value representation.
    pub fn from_arg<'a, A: ArgValue<'a>>(input: A, format: Option<A>, now_ms: i64) -> Self {
        let normalized = match input.kind() {
            ArgKind::Undefined => None,
            ArgKind::Object if input.object_len() == 0 => None,
            ArgKind::Array if input.array_len() == 0 => None,
            _ => Some(input),
        };
        if let Some(value) = normalized
            && value.kind() == ArgKind::Null
        {
            return Self::invalid();
        }
        if let Some(value) = normalized
            && format.is_none()
            && value.kind() == ArgKind::String
            && value.as_str_bytes().is_some_and(|b| b.is_empty())
        {
            return Self::invalid();
        }
        let mut format_bytes: Option<&'a [u8]> = None;
        if let Some(fmt) = format {
            match fmt.kind() {
                ArgKind::String => {
                    if let Some(bytes) = fmt.as_str_bytes()
                        && !bytes.is_empty()
                    {
                        format_bytes = Some(bytes);
                    }
                }
                ArgKind::Bool => {
                    // createLocalOrUTC treats booleans as the strict flag and
                    // leaves the format undefined; strict parsing is not
                    // distinguished by the evaluator's non-strict parser.
                }
                _ => {}
            }
        }
        if let Some(picture) = format_bytes {
            let mut text = Vec::new();
            match normalized {
                None => text.extend_from_slice(b"undefined"),
                Some(value) => {
                    if let Some(bytes) = value.as_str_bytes() {
                        text.extend_from_slice(bytes);
                    } else {
                        value.write_js_string(&mut text);
                    }
                }
            }
            return Self::parse_format(&text, picture, now_ms);
        }
        let Some(input) = normalized else {
            return Self::now(now_ms);
        };
        match input.kind() {
            ArgKind::Undefined => Self::now(now_ms),
            ArgKind::Null => Self::invalid(),
            ArgKind::Bool | ArgKind::Function => Self::invalid(),
            ArgKind::Number => Self::from_millis(input.as_number()),
            ArgKind::String => {
                let bytes = input.as_str_bytes().unwrap_or(&[]);
                if bytes.is_empty() {
                    return Self::invalid();
                }
                Self::parse(bytes, now_ms)
            }
            ArgKind::Array => config_from_array(input, now_ms),
            ArgKind::Object => config_from_object(input, now_ms),
        }
    }
}
