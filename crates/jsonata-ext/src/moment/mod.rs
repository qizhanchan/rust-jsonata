//! Moment.js 2.29.4 subset used by JSONata's `$moment` extension.
//!
//! The host time zone is UTC. A `Moment` stores wall-clock milliseconds, the
//! UTC offset in minutes, and whether it is in UTC mode; invalid moments are
//! represented by the `valid == false` value from [`Moment::invalid`].

mod args;
mod calendar;
mod format;
mod format_stream;
mod iso;
mod legacy;
mod parse_format;
mod parse_match;
mod rfc2822;
mod whitespace;

pub use args::{ArgKind, ArgValue};

use calendar::{
    DAY_MILLIS, HOUR_MILLIS, MAX_DATE_ABS, MINUTE_MILLIS, append_pad, civil_from_days, floor_div,
    floor_mod,
};
use parse_match::parse_int_digits;

/// A small copyable moment value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// Wall-clock milliseconds since the epoch (the UTC fields of moment's
    /// underlying `Date` object).
    pub(crate) ms: i64,
    /// UTC offset in minutes east of UTC.
    pub(crate) off: i64,
    /// Moment's `_isUTC` flag.
    pub(crate) utc: bool,
    pub(crate) valid: bool,
}

/// Converts a constructor argument to JavaScript-style milliseconds.
///
/// Implemented for `f64` and `i64`; `f64` arguments may be fractional or NaN
/// and are clipped/truncated like `new Date(ms)`.
pub trait IntoMillis {
    /// Returns the numeric value as an `f64`.
    fn into_millis(self) -> f64;
}

impl IntoMillis for f64 {
    fn into_millis(self) -> f64 {
        self
    }
}

impl IntoMillis for i64 {
    fn into_millis(self) -> f64 {
        self as f64
    }
}

/// Argument accepted by [`Moment::with_utc_offset`]: a numeric offset or an
/// offset string/bytes.
pub trait UtcOffsetArg {
    /// Applies the argument to a moment.
    fn apply_offset(self, moment: Moment, keep_local: bool) -> Moment;
}

impl UtcOffsetArg for f64 {
    fn apply_offset(self, moment: Moment, keep_local: bool) -> Moment {
        moment.with_utc_offset_number(self, keep_local)
    }
}

impl UtcOffsetArg for i64 {
    fn apply_offset(self, moment: Moment, keep_local: bool) -> Moment {
        moment.with_utc_offset_number(self as f64, keep_local)
    }
}

impl UtcOffsetArg for &str {
    fn apply_offset(self, moment: Moment, keep_local: bool) -> Moment {
        moment.with_utc_offset_text(self.as_bytes(), keep_local)
    }
}

impl UtcOffsetArg for String {
    fn apply_offset(self, moment: Moment, keep_local: bool) -> Moment {
        moment.with_utc_offset_text(self.as_bytes(), keep_local)
    }
}

impl UtcOffsetArg for &[u8] {
    fn apply_offset(self, moment: Moment, keep_local: bool) -> Moment {
        moment.with_utc_offset_text(self, keep_local)
    }
}

impl<const N: usize> UtcOffsetArg for &[u8; N] {
    fn apply_offset(self, moment: Moment, keep_local: bool) -> Moment {
        moment.with_utc_offset_text(self.as_slice(), keep_local)
    }
}

impl Moment {
    /// Builds a moment from epoch milliseconds using `new Date(ms)` rules:
    /// NaN and values outside ±8.64e15 are invalid, fractional milliseconds
    /// truncate toward zero.
    pub fn from_millis(ms: impl IntoMillis) -> Self {
        let ms = ms.into_millis();
        let limit = MAX_DATE_ABS as f64;
        if ms.is_nan() || ms > limit || ms < -limit {
            return Self::invalid();
        }
        let value = ms as i64;
        if !(-MAX_DATE_ABS..=MAX_DATE_ABS).contains(&value) {
            return Self::invalid();
        }
        Self::from_valid_wall(value)
    }

    /// Returns the invalid date value (`Invalid date` when formatted).
    pub const fn invalid() -> Self {
        Self {
            ms: 0,
            off: 0,
            utc: false,
            valid: false,
        }
    }

    /// Builds a valid local (UTC host) moment for the supplied `now` millis,
    /// returning invalid outside the Date range.
    pub fn now(now_ms: i64) -> Self {
        if !(-MAX_DATE_ABS..=MAX_DATE_ABS).contains(&now_ms) {
            return Self::invalid();
        }
        Self::from_valid_wall(now_ms)
    }

    pub(crate) const fn from_valid_wall(ms: i64) -> Self {
        Self {
            ms,
            off: 0,
            utc: false,
            valid: true,
        }
    }

    /// Parses a date string the way `moment(string)` does under `TZ=UTC`:
    /// ASP.NET JSON, ISO 8601, RFC 2822, then V8's legacy `Date` parser.
    pub fn parse(text: &[u8], now: i64) -> Self {
        if let Some(moment) = parse_aspnet_json(text) {
            return moment;
        }
        if let Some(moment) = iso::parse_iso_date(text, now) {
            return moment;
        }
        match rfc2822::parse_rfc2822(text) {
            rfc2822::RfcResult::Valid(moment) => return moment,
            rfc2822::RfcResult::Invalid => return Self::invalid(),
            rfc2822::RfcResult::NoMatch => {}
        }
        legacy::legacy_date_parse(text)
    }

    /// Parses `text` using a moment format `picture` in non-strict mode.
    pub fn parse_format(text: &[u8], picture: &[u8], now: i64) -> Self {
        parse_format::parse_format(text, picture, now)
    }

    /// Appends the formatted moment to `out`.
    ///
    /// `None` uses moment's default format; `Some(b"")` appends nothing. An
    /// invalid moment appends `Invalid date`. This does not allocate beyond
    /// growing `out`.
    pub fn format(&self, format: Option<&[u8]>, out: &mut Vec<u8>) {
        format::format(self, format, out);
    }

    /// Appends the default `moment.format()` output to `out`.
    pub fn format_default(&self, out: &mut Vec<u8>) {
        format::format_default(self, out);
    }

    /// Returns the moment converted to UTC mode.
    pub fn utc(mut self) -> Self {
        if !self.valid {
            return self;
        }
        if !self.utc {
            self.utc = true;
            self.off = 0;
        } else if self.off != 0 {
            let Some(shift) = self.off.checked_mul(MINUTE_MILLIS) else {
                return Self::invalid();
            };
            let Some(ms) = self.ms.checked_sub(shift) else {
                return Self::invalid();
            };
            self.ms = ms;
            self.off = 0;
        }
        self
    }

    /// Returns the moment converted to local mode (the host local zone is
    /// UTC, so the offset becomes zero).
    pub fn local(mut self) -> Self {
        if !self.valid {
            return self;
        }
        if self.utc {
            let Some(shift) = self.off.checked_mul(MINUTE_MILLIS) else {
                return Self::invalid();
            };
            let Some(ms) = self.ms.checked_sub(shift) else {
                return Self::invalid();
            };
            self.ms = ms;
            self.utc = false;
            self.off = 0;
        }
        self
    }

    /// Returns the current UTC offset in minutes.
    pub fn utc_offset(&self) -> i64 {
        if self.valid { self.off } else { 0 }
    }

    /// Returns a new moment with the numeric `offset` applied (values with
    /// absolute value below 16 are hours, otherwise minutes).
    pub fn with_utc_offset_number(self, offset: f64, keep_local: bool) -> Self {
        if !self.valid {
            return self;
        }
        if offset.is_nan() {
            return Self::invalid();
        }
        let mut value = offset;
        if value.abs() < 16.0 {
            value *= 60.0;
        }
        if !(-1e11..=1e11).contains(&value) {
            return Self::invalid();
        }
        let minutes = value as i64;
        self.set_offset(minutes, keep_local)
    }

    /// Returns a new moment with the last offset string in `text` applied
    /// (for example `+08:00`, `-0500`, or `Z`). If none is found, returns
    /// `self` unchanged.
    pub fn with_utc_offset_text(self, text: &[u8], keep_local: bool) -> Self {
        if !self.valid {
            return self;
        }
        let Some(parsed) = offset_from_string(text) else {
            return self;
        };
        self.set_offset(parsed, keep_local)
    }

    /// Returns a new moment with either a numeric or textual offset applied.
    pub fn with_utc_offset(self, offset: impl UtcOffsetArg, keep_local: bool) -> Self {
        offset.apply_offset(self, keep_local)
    }

    fn set_offset(mut self, new_offset: i64, keep_local: bool) -> Self {
        if !self.valid {
            return self;
        }
        if !(-100_000_000_000..=100_000_000_000).contains(&new_offset) {
            return Self::invalid();
        }
        let old = self.off;
        self.utc = true;
        self.off = new_offset;
        if old != new_offset && !keep_local {
            let Some(delta_minutes) = new_offset.checked_sub(old) else {
                return Self::invalid();
            };
            let Some(delta) = delta_minutes.checked_mul(MINUTE_MILLIS) else {
                return Self::invalid();
            };
            let Some(ms) = self.ms.checked_add(delta) else {
                return Self::invalid();
            };
            self.ms = ms;
        }
        self
    }

    /// Whether the moment is valid.
    pub fn is_valid(&self) -> bool {
        self.valid
    }

    /// The actual instant in milliseconds since the epoch (0 for invalid).
    pub(crate) fn instant(&self) -> i64 {
        if !self.valid {
            return 0;
        }
        self.off
            .checked_mul(MINUTE_MILLIS)
            .and_then(|shift| self.ms.checked_sub(shift))
            .unwrap_or(0)
    }

    pub(crate) fn is_utc(&self) -> bool {
        self.utc && self.off == 0
    }

    /// Moment's `valueOf()`: epoch milliseconds (0 for invalid moments).
    pub fn value_of(&self) -> i64 {
        self.instant()
    }

    /// Moment's `unix()`: whole seconds since the epoch, floored (0 for
    /// invalid moments).
    pub fn unix(&self) -> i64 {
        if !self.valid {
            return 0;
        }
        floor_div(self.instant(), 1000)
    }

    /// Appends the `Date.toISOString()` equivalent to `out`; returns `false`
    /// for an invalid moment and appends nothing.
    pub fn write_iso_string(&self, out: &mut Vec<u8>) -> bool {
        if !self.valid {
            return false;
        }
        let instant = self.instant();
        let days = floor_div(instant, DAY_MILLIS);
        let tod = floor_mod(instant, DAY_MILLIS);
        let (year, month, day) = civil_from_days(days);
        let hour = tod / HOUR_MILLIS;
        let rem = tod % HOUR_MILLIS;
        let minute = rem / MINUTE_MILLIS;
        let rem = rem % MINUTE_MILLIS;
        let second = rem / 1000;
        let millisecond = rem % 1000;
        if (0..=9999).contains(&year) {
            append_pad(out, year, 4, false);
        } else {
            append_pad(out, year, 6, true);
        }
        out.push(b'-');
        append_pad(out, i64::from(month), 2, false);
        out.push(b'-');
        append_pad(out, i64::from(day), 2, false);
        out.push(b'T');
        append_pad(out, hour, 2, false);
        out.push(b':');
        append_pad(out, minute, 2, false);
        out.push(b':');
        append_pad(out, second, 2, false);
        out.push(b'.');
        append_pad(out, millisecond, 3, false);
        out.push(b'Z');
        true
    }

    /// Returns the `Date.toISOString()` equivalent, or `None` if invalid.
    pub fn to_iso_string(&self) -> Option<String> {
        let mut bytes = Vec::with_capacity(28);
        if !self.write_iso_string(&mut bytes) {
            return None;
        }
        String::from_utf8(bytes).ok()
    }
}

fn parse_aspnet_json(text: &[u8]) -> Option<Moment> {
    let mut i = 0usize;
    if text.first() == Some(&b'/') {
        i += 1;
    }
    let date = text.get(i..i + 4)?;
    if !date.eq_ignore_ascii_case(b"date") || text.get(i + 4) != Some(&b'(') {
        return None;
    }
    let mut j = i + 5;
    let mut negative = false;
    if text.get(j) == Some(&b'-') {
        negative = true;
        j += 1;
    }
    let start = j;
    while text.get(j).is_some_and(|b| b.is_ascii_digit()) {
        j += 1;
    }
    if j == start {
        return None;
    }
    let slice = text.get(start..j)?;
    let (mut value, _) = parse_int_digits(slice);
    if negative {
        value = -value;
    }
    if !(-MAX_DATE_ABS..=MAX_DATE_ABS).contains(&value) {
        return Some(Moment::invalid());
    }
    Some(Moment::from_valid_wall(value))
}

fn offset_from_string(text: &[u8]) -> Option<i64> {
    let n = text.len();
    let mut last_start: Option<usize> = None;
    let mut last_end = 0usize;
    let mut i = 0usize;
    while i < n {
        let Some(&c) = text.get(i) else {
            break;
        };
        if c == b'Z' || c == b'z' {
            last_start = Some(i);
            last_end = i + 1;
            i += 1;
            continue;
        }
        if c == b'+' || c == b'-' {
            let j = i + 1;
            if j + 1 < n
                && text.get(j).is_some_and(|b| b.is_ascii_digit())
                && text.get(j + 1).is_some_and(|b| b.is_ascii_digit())
            {
                let mut k = j + 2;
                if k + 2 < n
                    && text.get(k) == Some(&b':')
                    && text.get(k + 1).is_some_and(|b| b.is_ascii_digit())
                    && text.get(k + 2).is_some_and(|b| b.is_ascii_digit())
                {
                    k += 3;
                } else if k + 1 < n
                    && text.get(k).is_some_and(|b| b.is_ascii_digit())
                    && text.get(k + 1).is_some_and(|b| b.is_ascii_digit())
                {
                    k += 2;
                }
                last_start = Some(i);
                last_end = k;
                i = k;
                continue;
            }
        }
        i += 1;
    }
    let start = last_start?;
    let chunk = text.get(start..last_end)?;
    if chunk.len() == 1 && (chunk.first() == Some(&b'Z') || chunk.first() == Some(&b'z')) {
        return Some(0);
    }
    let mut sign = 1i64;
    let mut idx = 0usize;
    if chunk.first() == Some(&b'+') {
        idx = 1;
    } else if chunk.first() == Some(&b'-') {
        sign = -1;
        idx = 1;
    }
    let mut hours = 0i64;
    let mut minutes = 0i64;
    if idx + 1 < chunk.len()
        && chunk.get(idx).is_some_and(|b| b.is_ascii_digit())
        && chunk.get(idx + 1).is_some_and(|b| b.is_ascii_digit())
    {
        let a = i64::from(*chunk.get(idx).unwrap_or(&0) - b'0');
        let b = i64::from(*chunk.get(idx + 1).unwrap_or(&0) - b'0');
        hours = a * 10 + b;
        idx += 2;
    }
    if chunk.get(idx) == Some(&b':') {
        idx += 1;
    }
    if idx + 1 < chunk.len()
        && chunk.get(idx).is_some_and(|b| b.is_ascii_digit())
        && chunk.get(idx + 1).is_some_and(|b| b.is_ascii_digit())
    {
        let a = i64::from(*chunk.get(idx).unwrap_or(&0) - b'0');
        let b = i64::from(*chunk.get(idx + 1).unwrap_or(&0) - b'0');
        minutes = a * 10 + b;
    }
    let total = hours * 60 + minutes;
    if total == 0 {
        Some(0)
    } else {
        Some(sign * total)
    }
}
