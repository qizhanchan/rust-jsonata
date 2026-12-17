//! Moment's configFromISO: ISO 8601 date/time detection and format selection.

use super::Moment;
use super::parse_format::parse_format;
use super::whitespace::v8_white_len;

#[derive(Clone, Copy, Debug, Default)]
struct IsoCaps {
    date_start: usize,
    date_end: usize,
    has_time: bool,
    sep: u8,
    time_start: usize,
    time_end: usize,
    has_tz: bool,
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

fn iso_match_time(text: &[u8], pos: usize, extended: bool) -> Option<usize> {
    let n = text.len();
    if pos + 2 > n || !all_digits(text, pos, pos + 2) {
        return None;
    }
    let mut p = pos + 2;
    if extended {
        if p < n && text.get(p) == Some(&b':') {
            if p + 3 > n || !all_digits(text, p + 1, p + 3) {
                return None;
            }
            p += 3;
            if p < n && text.get(p) == Some(&b':') {
                if p + 3 > n || !all_digits(text, p + 1, p + 3) {
                    return None;
                }
                p += 3;
                if p < n && matches!(text.get(p), Some(b'.' | b',')) {
                    let mut j = p + 1;
                    if j >= n || !matches!(text.get(j), Some(b'0'..=b'9')) {
                        return None;
                    }
                    while j < n && matches!(text.get(j), Some(b'0'..=b'9')) {
                        j += 1;
                    }
                    p = j;
                }
            }
        }
        return Some(p);
    }
    // Basic time: HH[mm[ss[.sss]]].
    if p + 2 <= n && all_digits(text, p, p + 2) {
        p += 2;
        if p + 2 <= n && all_digits(text, p, p + 2) {
            p += 2;
            if p < n && matches!(text.get(p), Some(b'.' | b',')) {
                let mut j = p + 1;
                if j >= n || !matches!(text.get(j), Some(b'0'..=b'9')) {
                    return None;
                }
                while j < n && matches!(text.get(j), Some(b'0'..=b'9')) {
                    j += 1;
                }
                p = j;
            }
        }
    }
    Some(p)
}

fn iso_match_tz_full(text: &[u8], pos: usize) -> bool {
    let n = text.len();
    if pos >= n {
        return true;
    }
    match text.get(pos) {
        Some(b'+' | b'-') => {
            let rem = n - pos;
            if rem == 3 && all_digits(text, pos + 1, pos + 3) {
                return true;
            }
            if rem == 5 && all_digits(text, pos + 1, pos + 5) {
                return true;
            }
            if rem == 6
                && all_digits(text, pos + 1, pos + 3)
                && text.get(pos + 3) == Some(&b':')
                && all_digits(text, pos + 4, pos + 6)
            {
                return true;
            }
            false
        }
        _ => {
            let mut j = pos;
            while j < n - 1 {
                let wl = v8_white_len(text, j);
                if wl == 0 {
                    break;
                }
                j += wl;
            }
            j == n - 1 && text.get(j) == Some(&b'Z')
        }
    }
}

fn iso_rest_matches(text: &[u8], tail_end: usize, extended: bool) -> Option<IsoCaps> {
    let n = text.len();
    let mut caps = IsoCaps::default();
    if tail_end == n {
        return Some(caps);
    }
    if tail_end < n && matches!(text.get(tail_end), Some(b'T' | b' ')) {
        let sep = text.get(tail_end).copied().unwrap_or(b' ');
        let t_start = tail_end + 1;
        let t_end = iso_match_time(text, t_start, extended)?;
        if t_end == n {
            caps.has_time = true;
            caps.sep = sep;
            caps.time_start = t_start;
            caps.time_end = t_end;
            return Some(caps);
        }
        if iso_match_tz_full(text, t_end) {
            caps.has_time = true;
            caps.sep = sep;
            caps.time_start = t_start;
            caps.time_end = t_end;
            caps.has_tz = true;
            return Some(caps);
        }
    }
    None
}

fn iso_match_outer(text: &[u8], extended: bool) -> Option<IsoCaps> {
    let n = text.len();
    let mut i = 0;
    while i < n {
        let wl = v8_white_len(text, i);
        if wl == 0 {
            break;
        }
        i += wl;
    }
    let date_start = i;
    if matches!(text.get(i), Some(b'+' | b'-')) {
        if i + 7 > n || !all_digits(text, i + 1, i + 7) {
            return None;
        }
        i += 7;
    } else {
        if i + 4 > n || !all_digits(text, i, i + 4) {
            return None;
        }
        i += 4;
    }

    if extended {
        if text.get(i) != Some(&b'-') {
            return None;
        }
        i += 1;
        let tail = i;
        // Try alternatives in the same order as moment's extended ISO regex.
        if tail + 5 <= n
            && all_digits(text, tail, tail + 2)
            && text.get(tail + 2) == Some(&b'-')
            && all_digits(text, tail + 3, tail + 5)
            && let Some(mut caps) = iso_rest_matches(text, tail + 5, true)
        {
            caps.date_start = date_start;
            caps.date_end = tail + 5;
            return Some(caps);
        }
        if tail + 5 <= n
            && text.get(tail) == Some(&b'W')
            && all_digits(text, tail + 1, tail + 3)
            && text.get(tail + 3) == Some(&b'-')
            && matches!(text.get(tail + 4), Some(b'0'..=b'9'))
            && let Some(mut caps) = iso_rest_matches(text, tail + 5, true)
        {
            caps.date_start = date_start;
            caps.date_end = tail + 5;
            return Some(caps);
        }
        if tail + 3 <= n
            && text.get(tail) == Some(&b'W')
            && all_digits(text, tail + 1, tail + 3)
            && let Some(mut caps) = iso_rest_matches(text, tail + 3, true)
        {
            caps.date_start = date_start;
            caps.date_end = tail + 3;
            return Some(caps);
        }
        if tail + 3 <= n
            && all_digits(text, tail, tail + 3)
            && let Some(mut caps) = iso_rest_matches(text, tail + 3, true)
        {
            caps.date_start = date_start;
            caps.date_end = tail + 3;
            return Some(caps);
        }
        if tail + 2 <= n
            && all_digits(text, tail, tail + 2)
            && let Some(mut caps) = iso_rest_matches(text, tail + 2, true)
        {
            caps.date_start = date_start;
            caps.date_end = tail + 2;
            return Some(caps);
        }
        return None;
    }

    let tail = i;
    if tail + 4 <= n
        && all_digits(text, tail, tail + 4)
        && let Some(mut caps) = iso_rest_matches(text, tail + 4, false)
    {
        caps.date_start = date_start;
        caps.date_end = tail + 4;
        return Some(caps);
    }
    if tail + 4 <= n
        && text.get(tail) == Some(&b'W')
        && all_digits(text, tail + 1, tail + 4)
        && let Some(mut caps) = iso_rest_matches(text, tail + 4, false)
    {
        caps.date_start = date_start;
        caps.date_end = tail + 4;
        return Some(caps);
    }
    if tail + 3 <= n
        && text.get(tail) == Some(&b'W')
        && all_digits(text, tail + 1, tail + 3)
        && let Some(mut caps) = iso_rest_matches(text, tail + 3, false)
    {
        caps.date_start = date_start;
        caps.date_end = tail + 3;
        return Some(caps);
    }
    if tail + 3 <= n
        && all_digits(text, tail, tail + 3)
        && let Some(mut caps) = iso_rest_matches(text, tail + 3, false)
    {
        caps.date_start = date_start;
        caps.date_end = tail + 3;
        return Some(caps);
    }
    if tail + 2 <= n
        && all_digits(text, tail, tail + 2)
        && let Some(mut caps) = iso_rest_matches(text, tail + 2, false)
    {
        caps.date_start = date_start;
        caps.date_end = tail + 2;
        return Some(caps);
    }
    if let Some(mut caps) = iso_rest_matches(text, tail, false) {
        caps.date_start = date_start;
        caps.date_end = tail;
        return Some(caps);
    }
    None
}

fn iso_pat_at(pat: &[u8], b: &[u8], pos: usize) -> bool {
    if pos + pat.len() > b.len() {
        return false;
    }
    for (k, &pc) in pat.iter().enumerate() {
        let Some(&c) = b.get(pos + k) else {
            return false;
        };
        if pc == b'd' {
            if !c.is_ascii_digit() {
                return false;
            }
        } else if pc == b'S' {
            if c != b'+' && c != b'-' {
                return false;
            }
        } else if c != pc {
            return false;
        }
    }
    true
}

fn iso_pat_exists(pat: &[u8], b: &[u8]) -> bool {
    if pat.len() > b.len() {
        return false;
    }
    for i in 0..=b.len() - pat.len() {
        if iso_pat_at(pat, b, i) {
            return true;
        }
    }
    false
}

pub(crate) fn parse_iso_date(text: &[u8], now_ms: i64) -> Option<Moment> {
    let caps = if let Some(caps) = iso_match_outer(text, true) {
        caps
    } else {
        iso_match_outer(text, false)?
    };
    let date_part = text.get(caps.date_start..caps.date_end)?;

    const PATTERNS: [&[u8]; 13] = [
        b"Sdddddd-dd-dd",
        b"dddd-dd-dd",
        b"dddd-Wdd-d",
        b"dddd-Wdd",
        b"dddd-ddd",
        b"dddd-dd",
        b"Sdddddddddd",
        b"dddddddd",
        b"ddddWddd",
        b"ddddWdd",
        b"ddddddd",
        b"dddddd",
        b"dddd",
    ];
    const NAMES: [&[u8]; 13] = [
        b"YYYYYY-MM-DD",
        b"YYYY-MM-DD",
        b"GGGG-[W]WW-E",
        b"GGGG-[W]WW",
        b"YYYY-DDD",
        b"YYYY-MM",
        b"YYYYYYMMDD",
        b"YYYYMMDD",
        b"GGGG[W]WWE",
        b"GGGG[W]WW",
        b"YYYYDDD",
        b"YYYYMM",
        b"YYYY",
    ];
    const ALLOW_TIME: [bool; 13] = [
        true, true, true, false, true, false, true, true, true, false, true, false, false,
    ];
    let mut date_fmt: Option<&[u8]> = None;
    let mut allow = false;
    for index in 0..PATTERNS.len() {
        if iso_pat_exists(PATTERNS[index], date_part) {
            date_fmt = Some(NAMES[index]);
            allow = ALLOW_TIME[index];
            break;
        }
    }
    let date_fmt = date_fmt?;

    let mut time_fmt: &[u8] = b"";
    if caps.has_time {
        let tp = text.get(caps.time_start..caps.time_end).unwrap_or(&[]);
        let has_colon = tp.contains(&b':');
        if has_colon {
            let has_dot = tp.contains(&b'.');
            let has_comma = tp.contains(&b',');
            let colons = tp.iter().filter(|&&c| c == b':').count();
            time_fmt = if has_dot {
                b"HH:mm:ss.SSSS"
            } else if has_comma {
                b"HH:mm:ss,SSSS"
            } else if colons >= 2 {
                b"HH:mm:ss"
            } else {
                b"HH:mm"
            };
        } else {
            let has_dot = tp.contains(&b'.');
            let has_comma = tp.contains(&b',');
            time_fmt = if has_dot {
                b"HHmmss.SSSS"
            } else if has_comma {
                b"HHmmss,SSSS"
            } else if tp.len() >= 6 {
                b"HHmmss"
            } else if tp.len() >= 4 {
                b"HHmm"
            } else {
                b"HH"
            };
        }
        if !allow {
            return None;
        }
    }

    let mut picture = [0u8; 64];
    let mut len = 0usize;
    let mut push = |bytes: &[u8]| -> bool {
        if len + bytes.len() > picture.len() {
            return false;
        }
        picture[len..len + bytes.len()].copy_from_slice(bytes);
        len += bytes.len();
        true
    };
    if !push(date_fmt) {
        return None;
    }
    if caps.has_time && (!push(&[caps.sep]) || !push(time_fmt)) {
        return None;
    }
    if caps.has_tz && !push(b"Z") {
        return None;
    }
    Some(parse_format(text, &picture[..len], now_ms))
}
