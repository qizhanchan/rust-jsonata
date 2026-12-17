//! Moment formatting. No allocations are made besides appending to `out`.

use super::Moment;
use super::calendar::{
    DateFields, MONTH_NAMES, MONTH_SHORT, WEEKDAY_MIN, WEEKDAY_NAMES, WEEKDAY_SHORT, append_int,
    append_ordinal, append_pad, day_of_year_of, fields_from_wall, floor_div, week_of_year_of,
};
use super::format_stream::{FormatStream, LOOKAHEAD, line_terminator_len, match_token_len};

const INVALID_TEXT: &[u8] = b"Invalid date";

pub(crate) fn format(m: &Moment, format: Option<&[u8]>, out: &mut Vec<u8>) {
    if !m.valid {
        out.extend_from_slice(INVALID_TEXT);
        return;
    }
    match format {
        None => format_default_valid(m, out),
        Some(picture) => {
            let fields = fields_from_wall(m.ms);
            let mut stream = FormatStream::new(picture);
            format_stream(m, &fields, &mut stream, out);
        }
    }
}

pub(crate) fn format_default(m: &Moment, out: &mut Vec<u8>) {
    if !m.valid {
        out.extend_from_slice(INVALID_TEXT);
        return;
    }
    format_default_valid(m, out);
}

fn format_default_valid(m: &Moment, out: &mut Vec<u8>) {
    let picture: &[u8] = if m.is_utc() {
        b"YYYY-MM-DDTHH:mm:ss[Z]"
    } else {
        b"YYYY-MM-DDTHH:mm:ssZ"
    };
    let fields = fields_from_wall(m.ms);
    let mut stream = FormatStream::new(picture);
    format_stream(m, &fields, &mut stream, out);
}

fn format_stream(
    m: &Moment,
    fields: &DateFields,
    stream: &mut FormatStream<'_>,
    out: &mut Vec<u8>,
) {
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
                stream.copy_after_prefix(1, len - 2, out);
                stream.advance(len);
            } else {
                out.push(b'[');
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
            for &byte in &buf[..len] {
                if byte != b'\\' {
                    out.push(byte);
                }
            }
            stream.advance(len);
            continue;
        }
        let len = match_token_len(&buf[..avail]).max(1);
        format_token(m, fields, &buf[..len], out);
        stream.advance(len);
    }
}

fn append_offset(out: &mut Vec<u8>, offset: i64, colon: bool) {
    if offset < 0 {
        out.push(b'-');
    } else {
        out.push(b'+');
    }
    let abs = offset.unsigned_abs();
    let hours = i64::try_from(abs / 60).unwrap_or(i64::MAX);
    let minutes = i64::try_from(abs % 60).unwrap_or(0);
    append_pad(out, hours, 2, false);
    if colon {
        out.push(b':');
    }
    append_pad(out, minutes, 2, false);
}

fn format_token(m: &Moment, f: &DateFields, tok: &[u8], out: &mut Vec<u8>) {
    match tok {
        b"M" => append_int(out, i64::from(f.month)),
        b"Mo" => append_ordinal(out, i64::from(f.month)),
        b"MM" => append_pad(out, i64::from(f.month), 2, false),
        b"MMM" => {
            if let Some(name) = usize::try_from(f.month - 1)
                .ok()
                .and_then(|i| MONTH_SHORT.get(i))
            {
                out.extend_from_slice(name);
            }
        }
        b"MMMM" => {
            if let Some(name) = usize::try_from(f.month - 1)
                .ok()
                .and_then(|i| MONTH_NAMES.get(i))
            {
                out.extend_from_slice(name);
            }
        }
        b"Q" => append_int(out, i64::from((f.month - 1) / 3 + 1)),
        b"Qo" => append_ordinal(out, i64::from((f.month - 1) / 3 + 1)),
        b"D" => append_int(out, i64::from(f.day)),
        b"Do" => append_ordinal(out, i64::from(f.day)),
        b"DD" => append_pad(out, i64::from(f.day), 2, false),
        b"DDD" => append_int(out, day_of_year_of(f)),
        b"DDDo" => append_ordinal(out, day_of_year_of(f)),
        b"DDDD" => append_pad(out, day_of_year_of(f), 3, false),
        b"d" => append_int(out, i64::from(f.weekday)),
        b"do" => append_ordinal(out, i64::from(f.weekday)),
        b"dd" => {
            if let Some(name) = usize::try_from(f.weekday)
                .ok()
                .and_then(|i| WEEKDAY_MIN.get(i))
            {
                out.extend_from_slice(name);
            }
        }
        b"ddd" => {
            if let Some(name) = usize::try_from(f.weekday)
                .ok()
                .and_then(|i| WEEKDAY_SHORT.get(i))
            {
                out.extend_from_slice(name);
            }
        }
        b"dddd" => {
            if let Some(name) = usize::try_from(f.weekday)
                .ok()
                .and_then(|i| WEEKDAY_NAMES.get(i))
            {
                out.extend_from_slice(name);
            }
        }
        b"e" => append_int(out, i64::from(f.weekday)),
        b"E" => {
            let weekday = if f.weekday == 0 { 7 } else { f.weekday };
            append_int(out, i64::from(weekday));
        }
        b"w" => {
            let (week, _) = week_of_year_of(f.year, day_of_year_of(f), 0, 6);
            append_int(out, week);
        }
        b"wo" => {
            let (week, _) = week_of_year_of(f.year, day_of_year_of(f), 0, 6);
            append_ordinal(out, week);
        }
        b"ww" => {
            let (week, _) = week_of_year_of(f.year, day_of_year_of(f), 0, 6);
            append_pad(out, week, 2, false);
        }
        b"W" => {
            let (week, _) = week_of_year_of(f.year, day_of_year_of(f), 1, 4);
            append_int(out, week);
        }
        b"Wo" => {
            let (week, _) = week_of_year_of(f.year, day_of_year_of(f), 1, 4);
            append_ordinal(out, week);
        }
        b"WW" => {
            let (week, _) = week_of_year_of(f.year, day_of_year_of(f), 1, 4);
            append_pad(out, week, 2, false);
        }
        b"Y" => {
            if f.year <= 9999 {
                append_pad(out, f.year, 4, false);
            } else {
                out.push(b'+');
                append_int(out, f.year);
            }
        }
        b"YY" => append_pad(out, f.year % 100, 2, false),
        b"YYYY" => append_pad(out, f.year, 4, false),
        b"YYYYY" => append_pad(out, f.year, 5, false),
        b"YYYYYY" => append_pad(out, f.year, 6, true),
        b"y" | b"yy" | b"yyy" | b"yyyy" => {
            let ey = if f.year <= 0 { 1 - f.year } else { f.year };
            append_pad(out, ey, tok.len(), false);
        }
        b"yo" => {
            let ey = if f.year <= 0 { 1 - f.year } else { f.year };
            append_ordinal(out, ey);
        }
        b"gg" => {
            let (_, year) = week_of_year_of(f.year, day_of_year_of(f), 0, 6);
            append_pad(out, year % 100, 2, false);
        }
        b"gggg" => {
            let (_, year) = week_of_year_of(f.year, day_of_year_of(f), 0, 6);
            append_pad(out, year, 4, false);
        }
        b"ggggg" => {
            let (_, year) = week_of_year_of(f.year, day_of_year_of(f), 0, 6);
            append_pad(out, year, 5, false);
        }
        b"GG" => {
            let (_, year) = week_of_year_of(f.year, day_of_year_of(f), 1, 4);
            append_pad(out, year % 100, 2, false);
        }
        b"GGGG" => {
            let (_, year) = week_of_year_of(f.year, day_of_year_of(f), 1, 4);
            append_pad(out, year, 4, false);
        }
        b"GGGGG" => {
            let (_, year) = week_of_year_of(f.year, day_of_year_of(f), 1, 4);
            append_pad(out, year, 5, false);
        }
        b"N" | b"NN" | b"NNN" | b"NNNNN" => {
            out.extend_from_slice(if f.year > 0 { b"AD" } else { b"BC" });
        }
        b"NNNN" => {
            out.extend_from_slice(if f.year > 0 {
                b"Anno Domini"
            } else {
                b"Before Christ"
            });
        }
        b"A" => out.extend_from_slice(if f.hour > 11 { b"PM" } else { b"AM" }),
        b"a" => out.extend_from_slice(if f.hour > 11 { b"pm" } else { b"am" }),
        b"H" => append_int(out, i64::from(f.hour)),
        b"HH" => append_pad(out, i64::from(f.hour), 2, false),
        b"h" => {
            let mut hour = f.hour % 12;
            if hour == 0 {
                hour = 12;
            }
            append_int(out, i64::from(hour));
        }
        b"hh" => {
            let mut hour = f.hour % 12;
            if hour == 0 {
                hour = 12;
            }
            append_pad(out, i64::from(hour), 2, false);
        }
        b"k" => {
            let hour = if f.hour == 0 { 24 } else { f.hour };
            append_int(out, i64::from(hour));
        }
        b"kk" => {
            let hour = if f.hour == 0 { 24 } else { f.hour };
            append_pad(out, i64::from(hour), 2, false);
        }
        b"hmm" | b"Hmm" | b"hmmss" | b"Hmmss" => {
            let hour = if tok.starts_with(b"h") {
                let mut h = f.hour % 12;
                if h == 0 {
                    h = 12;
                }
                h
            } else {
                f.hour
            };
            append_int(out, i64::from(hour));
            append_pad(out, i64::from(f.minute), 2, false);
            if tok.len() == 5 {
                append_pad(out, i64::from(f.second), 2, false);
            }
        }
        b"m" => append_int(out, i64::from(f.minute)),
        b"mm" => append_pad(out, i64::from(f.minute), 2, false),
        b"s" => append_int(out, i64::from(f.second)),
        b"ss" => append_pad(out, i64::from(f.second), 2, false),
        b"S" => append_int(out, i64::from(f.millisecond / 100)),
        b"SS" => append_pad(out, i64::from(f.millisecond / 10), 2, false),
        b"SSS" => append_pad(out, i64::from(f.millisecond), 3, false),
        b"SSSS" => append_pad(out, i64::from(f.millisecond) * 10, 4, false),
        b"SSSSS" => append_pad(out, i64::from(f.millisecond) * 100, 5, false),
        b"SSSSSS" => append_pad(out, i64::from(f.millisecond) * 1000, 6, false),
        b"SSSSSSS" => append_pad(out, i64::from(f.millisecond) * 10_000, 7, false),
        b"SSSSSSSS" => append_pad(out, i64::from(f.millisecond) * 100_000, 8, false),
        b"SSSSSSSSS" => append_pad(out, i64::from(f.millisecond) * 1_000_000, 9, false),
        b"z" => {
            if m.utc {
                out.extend_from_slice(b"UTC");
            }
        }
        b"zz" => {
            if m.utc {
                out.extend_from_slice(b"Coordinated Universal Time");
            }
        }
        b"Z" => append_offset(out, m.off, true),
        b"ZZ" => append_offset(out, m.off, false),
        b"X" => append_int(out, floor_div(m.instant(), 1000)),
        b"x" => append_int(out, m.instant()),
        _ => out.extend_from_slice(tok),
    }
}
