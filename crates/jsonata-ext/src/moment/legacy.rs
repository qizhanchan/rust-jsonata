//! Faithful port of V8's legacy `Date.parse` fallback (under TZ=UTC).

use super::Moment;
use super::calendar::{MAX_DATE_ABS, MINUTE_MILLIS, utc_millis};
use super::whitespace::v8_white_len;

const VT_END: u8 = 0;
const VT_NUMBER: u8 = 1;
const VT_WORD: u8 = 2;
const VT_WHITE: u8 = 3;
const VT_COLON: u8 = 4;
const VT_MINUS: u8 = 5;
const VT_PLUS: u8 = 6;
const VT_DOT: u8 = 7;
const VT_RPAREN: u8 = 8;
const VT_UNKNOWN: u8 = 9;

const VK_GARBAGE: u8 = 0;
const VK_MONTH: u8 = 1;
const VK_AM: u8 = 2;
const VK_PM: u8 = 3;
const VK_ZONE: u8 = 4;
const VK_T: u8 = 5;

#[derive(Clone, Copy)]
struct LToken {
    kind: u8,
    value: i64,
    length: usize,
    start: usize,
    end: usize,
}

impl LToken {
    fn new(kind: u8, start: usize, end: usize) -> Self {
        Self {
            kind,
            value: 0,
            length: 0,
            start,
            end,
        }
    }
}

#[derive(Clone, Copy)]
struct V8Word {
    kind: u8,
    value: i64,
}

#[derive(Default)]
struct V8State {
    day_nums: [i64; 3],
    day_count: usize,
    named_month: i64,
    iso: bool,
    time_vals: [i64; 4],
    time_count: usize,
    has_hour_offset: bool,
    hour_offset: i64,
    zone_sign_set: bool,
    zone_sign: i64,
    zone_hour_set: bool,
    zone_hour: i64,
    zone_minute_set: bool,
    zone_minute: i64,
}

fn v8_tokenize(text: &[u8]) -> Vec<LToken> {
    let mut n = text.len();
    for (index, &byte) in text.iter().enumerate() {
        if byte == 0 {
            n = index;
            break;
        }
    }
    let text = text.get(..n).unwrap_or(&[]);
    let mut toks = Vec::new();
    let mut i = 0usize;
    while i < n {
        if let Some(&c) = text.get(i) {
            if v8_white_len(text, i) > 0 {
                let wl = v8_white_len(text, i);
                toks.push(LToken::new(VT_WHITE, i, i + wl));
                i += wl;
                continue;
            }
            if c.is_ascii_digit() {
                let start = i;
                let mut value: i64 = 0;
                while i < n && text.get(i).is_some_and(|&b| b.is_ascii_digit()) {
                    let digit = i64::from(text.get(i).copied().unwrap_or(0) - b'0');
                    if value < 100_000_000 {
                        value = value * 10 + digit;
                    }
                    i += 1;
                }
                let mut tok = LToken::new(VT_NUMBER, start, i);
                tok.value = value;
                tok.length = i - start;
                toks.push(tok);
                continue;
            }
            match c {
                b':' => {
                    toks.push(LToken::new(VT_COLON, i, i + 1));
                    i += 1;
                    continue;
                }
                b'-' => {
                    toks.push(LToken::new(VT_MINUS, i, i + 1));
                    i += 1;
                    continue;
                }
                b'+' => {
                    toks.push(LToken::new(VT_PLUS, i, i + 1));
                    i += 1;
                    continue;
                }
                b'.' => {
                    toks.push(LToken::new(VT_DOT, i, i + 1));
                    i += 1;
                    continue;
                }
                b')' => {
                    toks.push(LToken::new(VT_RPAREN, i, i + 1));
                    i += 1;
                    continue;
                }
                b'(' => {
                    let mut depth = 1i32;
                    let mut j = i + 1;
                    while j < n && depth > 0 {
                        match text.get(j) {
                            Some(b'(') => depth += 1,
                            Some(b')') => depth -= 1,
                            _ => {}
                        }
                        j += 1;
                    }
                    toks.push(LToken::new(VT_UNKNOWN, i, j));
                    i = j;
                    continue;
                }
                _ => {}
            }
            if c >= b'A' {
                let start = i;
                i += 1;
                while i < n {
                    if v8_white_len(text, i) > 0 {
                        break;
                    }
                    if text.get(i).is_some_and(|&b| b < b'A') {
                        break;
                    }
                    i += 1;
                }
                toks.push(LToken::new(VT_WORD, start, i));
                continue;
            }
            toks.push(LToken::new(VT_UNKNOWN, i, i + 1));
            i += 1;
        } else {
            break;
        }
    }
    toks
}

fn v8_peek(toks: &[LToken], pos: usize) -> LToken {
    toks.get(pos).copied().unwrap_or(LToken {
        kind: VT_END,
        value: 0,
        length: 0,
        start: 0,
        end: 0,
    })
}

fn lower_ascii(c: u8) -> u8 {
    if c.is_ascii_uppercase() { c + 32 } else { c }
}

fn v8_word_exact(text: &[u8], tok: LToken, lit: &[u8]) -> bool {
    let Some(slice) = text.get(tok.start..tok.end) else {
        return false;
    };
    if slice.len() != lit.len() {
        return false;
    }
    slice
        .iter()
        .zip(lit.iter())
        .all(|(&a, &b)| lower_ascii(a) == b)
}

fn v8_word_first3(text: &[u8], tok: LToken) -> Option<i64> {
    if tok.end.saturating_sub(tok.start) < 3 {
        return None;
    }
    let mut code: i64 = 0;
    for i in 0..3 {
        let byte = text.get(tok.start + i).copied()?;
        code = code * 256 + i64::from(lower_ascii(byte));
    }
    Some(code)
}

fn code3(s: &[u8; 3]) -> i64 {
    i64::from(s[0]) * 65_536 + i64::from(s[1]) * 256 + i64::from(s[2])
}

fn v8_classify_word(text: &[u8], tok: LToken) -> V8Word {
    if v8_word_exact(text, tok, b"am") {
        return V8Word {
            kind: VK_AM,
            value: 0,
        };
    }
    if v8_word_exact(text, tok, b"pm") {
        return V8Word {
            kind: VK_PM,
            value: 12,
        };
    }
    if v8_word_exact(text, tok, b"t") {
        return V8Word {
            kind: VK_T,
            value: 0,
        };
    }
    if v8_word_exact(text, tok, b"ut")
        || v8_word_exact(text, tok, b"utc")
        || v8_word_exact(text, tok, b"z")
        || v8_word_exact(text, tok, b"gmt")
    {
        return V8Word {
            kind: VK_ZONE,
            value: 0,
        };
    }
    const ZONES: [(&[u8], i64); 8] = [
        (b"cdt", -5),
        (b"cst", -6),
        (b"edt", -4),
        (b"est", -5),
        (b"mdt", -6),
        (b"mst", -7),
        (b"pdt", -7),
        (b"pst", -8),
    ];
    for &(zone, value) in &ZONES {
        if v8_word_exact(text, tok, zone) {
            return V8Word {
                kind: VK_ZONE,
                value,
            };
        }
    }
    if let Some(code) = v8_word_first3(text, tok) {
        const MONTHS: [&[u8; 3]; 12] = [
            b"jan", b"feb", b"mar", b"apr", b"may", b"jun", b"jul", b"aug", b"sep", b"oct", b"nov",
            b"dec",
        ];
        for (index, month) in MONTHS.iter().enumerate() {
            if code == code3(month) {
                return V8Word {
                    kind: VK_MONTH,
                    value: index as i64 + 1,
                };
            }
        }
    }
    V8Word {
        kind: VK_GARBAGE,
        value: 0,
    }
}

impl V8State {
    fn add_day(&mut self, value: i64) -> bool {
        if self.day_count >= 3 {
            return false;
        }
        if let Some(slot) = self.day_nums.get_mut(self.day_count) {
            *slot = value;
        }
        self.day_count += 1;
        true
    }

    fn add_time(&mut self, value: i64) -> bool {
        if self.time_count >= 4 {
            return false;
        }
        if let Some(slot) = self.time_vals.get_mut(self.time_count) {
            *slot = value;
        }
        self.time_count += 1;
        true
    }

    fn time_expects(&self, n: i64) -> bool {
        if n < 0 {
            return false;
        }
        (self.time_count == 1 && n <= 59)
            || (self.time_count == 2 && n <= 59)
            || (self.time_count == 3 && n <= 999)
    }

    fn end_time(&mut self) {
        for k in self.time_count..4 {
            if let Some(slot) = self.time_vals.get_mut(k) {
                *slot = 0;
            }
        }
        self.time_count = 4;
    }

    fn zone_is_zero(&self) -> bool {
        self.zone_hour_set && self.zone_minute_set && self.zone_hour == 0 && self.zone_minute == 0
    }

    fn set_zone_name(&mut self, hours: i64) {
        self.zone_sign_set = true;
        self.zone_hour_set = true;
        self.zone_minute_set = true;
        self.zone_minute = 0;
        if hours < 0 {
            self.zone_sign = -1;
            self.zone_hour = -hours;
        } else {
            self.zone_sign = 1;
            self.zone_hour = hours;
        }
    }

    fn finish(&self) -> Moment {
        let invalid = Moment::invalid();
        if self.day_count < 1 {
            return invalid;
        }
        let mut day_nums = self.day_nums;
        for slot in day_nums.iter_mut().skip(self.day_count) {
            *slot = 1;
        }
        let n0 = day_nums[0];
        let n1 = day_nums[1];
        let n2 = day_nums[2];
        let (mut year, month, day);
        if self.named_month > 0 {
            month = self.named_month;
            if (1..=31).contains(&n0) {
                day = n0;
                year = n1;
            } else {
                year = n0;
                day = n1;
            }
        } else if self.iso || !(1..=31).contains(&n0) {
            year = n0;
            month = n1;
            day = n2;
        } else {
            month = n0;
            day = n1;
            year = n2;
        }
        if !self.iso {
            if (0..=49).contains(&year) {
                year += 2000;
            } else if (50..=99).contains(&year) {
                year += 1900;
            }
        }
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return invalid;
        }
        let mut hour = self.time_vals[0];
        let minute = self.time_vals[1];
        let second = self.time_vals[2];
        let millisecond = self.time_vals[3];
        if self.has_hour_offset {
            if !(0..=12).contains(&hour) {
                return invalid;
            }
            hour = hour % 12 + self.hour_offset;
        }
        if !(0..=24).contains(&hour) {
            return invalid;
        }
        if hour == 24 && (minute != 0 || second != 0 || millisecond != 0) {
            return invalid;
        }
        if !(0..=59).contains(&minute)
            || !(0..=59).contains(&second)
            || !(0..=999).contains(&millisecond)
        {
            return invalid;
        }
        let mut tz_minutes: i64 = 0;
        if self.zone_sign_set {
            let zh = if self.zone_hour_set {
                self.zone_hour
            } else {
                0
            };
            let zm = if self.zone_minute_set {
                self.zone_minute
            } else {
                0
            };
            tz_minutes = self.zone_sign * (zh * 60 + zm);
        }
        let Some(base) = utc_millis(year, month - 1, day, hour, minute, second, millisecond) else {
            return invalid;
        };
        let Some(shift) = tz_minutes.checked_mul(MINUTE_MILLIS) else {
            return invalid;
        };
        let Some(final_ms) = base.checked_sub(shift) else {
            return invalid;
        };
        if !(-MAX_DATE_ABS..=MAX_DATE_ABS).contains(&final_ms) {
            return invalid;
        }
        Moment::from_valid_wall(final_ms)
    }
}

fn v8_ms_from_digits(tok: LToken) -> i64 {
    if tok.length == 1 {
        return tok.value * 100;
    }
    if tok.length == 2 {
        return tok.value * 10;
    }
    if tok.length > 3 {
        let mut len = tok.length;
        if len > 9 {
            len = 9;
        }
        let shift = len - 3;
        let mut pow: i64 = 1;
        for _ in 0..shift {
            pow *= 10;
        }
        return tok.value / pow;
    }
    tok.value
}

fn parse_strict_iso(toks: &[LToken], text: &[u8], start: usize, st: &mut V8State) -> (usize, bool) {
    let mut pos = start;
    let t = v8_peek(toks, pos);
    if t.kind != VT_NUMBER || t.length != 2 || !(0..=24).contains(&t.value) {
        return (pos, false);
    }
    let hour = t.value;
    pos += 1;
    if v8_peek(toks, pos).kind != VT_COLON {
        return (pos, false);
    }
    pos += 1;
    let t = v8_peek(toks, pos);
    if t.kind != VT_NUMBER || t.length != 2 || !(0..=59).contains(&t.value) {
        return (pos, false);
    }
    let minute = t.value;
    pos += 1;
    let mut second = 0i64;
    let mut ms = 0i64;
    if v8_peek(toks, pos).kind == VT_COLON {
        pos += 1;
        let t = v8_peek(toks, pos);
        if t.kind != VT_NUMBER || t.length != 2 || !(0..=59).contains(&t.value) {
            return (pos, false);
        }
        second = t.value;
        pos += 1;
        if v8_peek(toks, pos).kind == VT_DOT {
            pos += 1;
            let t = v8_peek(toks, pos);
            if t.kind != VT_NUMBER {
                return (pos, false);
            }
            ms = v8_ms_from_digits(t);
            pos += 1;
        }
    }
    let mut next = v8_peek(toks, pos);
    if next.kind == VT_WORD {
        let word = v8_classify_word(text, next);
        if word.kind == VK_ZONE && v8_word_exact(text, next, b"z") {
            st.set_zone_name(0);
            pos += 1;
            next = v8_peek(toks, pos);
        }
    } else if next.kind == VT_PLUS || next.kind == VT_MINUS {
        let sign = if next.kind == VT_MINUS { -1 } else { 1 };
        pos += 1;
        let n1 = v8_peek(toks, pos);
        if n1.kind != VT_NUMBER {
            return (pos, false);
        }
        pos += 1;
        if v8_peek(toks, pos).kind == VT_COLON {
            pos += 1;
            let n2 = v8_peek(toks, pos);
            if n1.value > 999_999_999 || n2.kind != VT_NUMBER || n1.length != 2 || n2.length != 2 {
                return (pos, false);
            }
            pos += 1;
            if !(0..=23).contains(&n1.value) || !(0..=59).contains(&n2.value) {
                return (pos, false);
            }
            st.zone_sign_set = true;
            st.zone_sign = sign;
            st.zone_hour_set = true;
            st.zone_hour = n1.value;
            st.zone_minute_set = true;
            st.zone_minute = n2.value;
        } else {
            if n1.length != 4 {
                return (pos, false);
            }
            let h = n1.value / 100;
            let m = n1.value % 100;
            if !(0..=23).contains(&h) || !(0..=59).contains(&m) {
                return (pos, false);
            }
            st.zone_sign_set = true;
            st.zone_sign = sign;
            st.zone_hour_set = true;
            st.zone_hour = h;
            st.zone_minute_set = true;
            st.zone_minute = m;
        }
        next = v8_peek(toks, pos);
    }
    if next.kind != VT_END {
        return (pos, false);
    }
    if hour == 24 && (minute != 0 || second != 0 || ms != 0) {
        return (pos, false);
    }
    st.time_vals = [hour, minute, second, ms];
    st.time_count = 4;
    (pos, true)
}

fn v8_parse_legacy(toks: &[LToken], text: &[u8], start_pos: usize, st: &mut V8State) -> Moment {
    let invalid = Moment::invalid();
    let mut read_number = st.day_count > 0 || st.named_month > 0;
    let mut pos = start_pos;
    let nt = toks.len();
    while pos < nt {
        let Some(&tok) = toks.get(pos) else {
            break;
        };
        pos += 1;
        match tok.kind {
            VT_NUMBER => {
                read_number = true;
                let n = tok.value;
                if v8_peek(toks, pos).kind == VT_COLON {
                    pos += 1;
                    if v8_peek(toks, pos).kind == VT_COLON {
                        pos += 1;
                        if st.time_count != 0 {
                            return invalid;
                        }
                        if !st.add_time(n) || !st.add_time(0) {
                            return invalid;
                        }
                    } else {
                        if st.time_count >= 4 {
                            return invalid;
                        }
                        if !st.add_time(n) {
                            return invalid;
                        }
                        if v8_peek(toks, pos).kind == VT_DOT {
                            pos += 1;
                        }
                    }
                    continue;
                }
                let mut dot_follows = false;
                if v8_peek(toks, pos).kind == VT_DOT {
                    pos += 1;
                    dot_follows = true;
                }
                if dot_follows && st.time_expects(n) {
                    if !st.add_time(n) {
                        return invalid;
                    }
                    let m_tok = v8_peek(toks, pos);
                    if m_tok.kind != VT_NUMBER {
                        return invalid;
                    }
                    pos += 1;
                    let ms_val = v8_ms_from_digits(m_tok);
                    if st.time_count < 4 {
                        st.add_time(ms_val);
                    }
                    st.end_time();
                    continue;
                }
                if st.zone_hour_set && !st.zone_minute_set && (0..=59).contains(&n) {
                    st.zone_minute = n;
                    st.zone_minute_set = true;
                    continue;
                }
                if st.time_expects(n) {
                    if !st.add_time(n) {
                        return invalid;
                    }
                    st.end_time();
                    let next = v8_peek(toks, pos);
                    let mut allowed = matches!(next.kind, VT_END | VT_WHITE | VT_PLUS | VT_MINUS);
                    if !allowed && next.kind == VT_WORD && v8_word_exact(text, next, b"z") {
                        allowed = true;
                    }
                    if !allowed {
                        return invalid;
                    }
                    continue;
                }
                if !st.add_day(n) {
                    return invalid;
                }
                if v8_peek(toks, pos).kind == VT_MINUS {
                    pos += 1;
                }
            }
            VT_WORD => {
                let w = v8_classify_word(text, tok);
                if w.kind == VK_AM || w.kind == VK_PM {
                    if st.time_count > 0 {
                        st.has_hour_offset = true;
                        st.hour_offset = w.value;
                        continue;
                    }
                } else if w.kind == VK_MONTH {
                    st.named_month = w.value;
                    if v8_peek(toks, pos).kind == VT_MINUS {
                        pos += 1;
                    }
                    continue;
                } else if w.kind == VK_ZONE && read_number {
                    st.set_zone_name(w.value);
                    continue;
                }
                if read_number {
                    return invalid;
                }
                if v8_peek(toks, pos).kind == VT_NUMBER {
                    return invalid;
                }
            }
            VT_PLUS | VT_MINUS => {
                if st.zone_is_zero() || st.time_count > 0 {
                    let sign = if tok.kind == VT_MINUS { -1 } else { 1 };
                    st.zone_sign_set = true;
                    st.zone_sign = sign;
                    let mut number: i64 = 0;
                    let mut length = 0usize;
                    if v8_peek(toks, pos).kind == VT_NUMBER
                        && let Some(&num) = toks.get(pos)
                    {
                        pos += 1;
                        number = num.value;
                        length = num.length;
                    }
                    read_number = true;
                    if v8_peek(toks, pos).kind == VT_COLON {
                        st.zone_hour = number;
                        st.zone_hour_set = true;
                        st.zone_minute_set = false;
                    } else if length == 1 || length == 2 {
                        st.zone_hour = number;
                        st.zone_hour_set = true;
                        st.zone_minute = 0;
                        st.zone_minute_set = true;
                    } else if length == 3 || length == 4 {
                        st.zone_hour = number / 100;
                        st.zone_hour_set = true;
                        st.zone_minute = number % 100;
                        st.zone_minute_set = true;
                    } else {
                        return invalid;
                    }
                } else if read_number {
                    return invalid;
                }
            }
            VT_RPAREN if read_number => {
                return invalid;
            }
            _ => {}
        }
    }
    st.finish()
}

pub(crate) fn legacy_date_parse(text: &[u8]) -> Moment {
    let toks = v8_tokenize(text);
    let mut st = V8State::default();
    let mut pos = 0usize;
    let tok = v8_peek(&toks, pos);
    if tok.kind == VT_PLUS || tok.kind == VT_MINUS {
        let sign = if tok.kind == VT_MINUS { -1 } else { 1 };
        let next = v8_peek(&toks, pos + 1);
        if !(next.kind == VT_NUMBER && next.length == 6) {
            return v8_parse_legacy(&toks, text, pos, &mut st);
        }
        if sign == -1 && next.value == 0 {
            let mut toks2 = Vec::with_capacity(toks.len().saturating_sub(1));
            toks2.push(tok);
            for k in pos + 2..toks.len() {
                if let Some(&t) = toks.get(k) {
                    toks2.push(t);
                }
            }
            return v8_parse_legacy(&toks2, text, 0, &mut st);
        }
        if !st.add_day(sign * next.value) {
            return Moment::invalid();
        }
        pos += 2;
    } else if tok.kind == VT_NUMBER && tok.length == 4 {
        if !st.add_day(tok.value) {
            return Moment::invalid();
        }
        pos += 1;
    } else {
        return v8_parse_legacy(&toks, text, pos, &mut st);
    }

    if v8_peek(&toks, pos).kind == VT_MINUS {
        pos += 1;
        let mt = v8_peek(&toks, pos);
        if mt.kind == VT_NUMBER && mt.length == 2 && (1..=12).contains(&mt.value) {
            if !st.add_day(mt.value) {
                return Moment::invalid();
            }
            pos += 1;
        } else {
            return v8_parse_legacy(&toks, text, pos, &mut st);
        }
    }
    if v8_peek(&toks, pos).kind == VT_MINUS {
        pos += 1;
        let dt = v8_peek(&toks, pos);
        if dt.kind == VT_NUMBER && dt.length == 2 && (1..=31).contains(&dt.value) {
            if !st.add_day(dt.value) {
                return Moment::invalid();
            }
            pos += 1;
        } else {
            return v8_parse_legacy(&toks, text, pos, &mut st);
        }
    }
    let next = v8_peek(&toks, pos);
    if next.kind == VT_WORD && v8_classify_word(text, next).kind == VK_T {
        pos += 1;
        let (_, ok) = parse_strict_iso(&toks, text, pos, &mut st);
        if !ok {
            return Moment::invalid();
        }
        st.iso = true;
        if !st.zone_sign_set && st.time_count == 0 {
            st.set_zone_name(0);
        }
        return st.finish();
    }
    if next.kind == VT_END {
        if !st.zone_sign_set && st.time_count == 0 {
            st.set_zone_name(0);
        }
        st.iso = true;
        return st.finish();
    }
    v8_parse_legacy(&toks, text, pos, &mut st)
}
